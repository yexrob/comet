//! Reads the code on a computer's screen with the camera.

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    Link(String),
    /// The person said no to the camera.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    NotAllowed,
    /// Closed, or there is no camera.
    Nothing,
}

/// Whether there is a camera to hold before the code.
pub fn can() -> bool {
    !crate::ui::on_mac()
}

#[cfg(not(target_os = "ios"))]
pub async fn scan() -> Scan {
    #[cfg(debug_assertions)]
    if let Ok(link) = std::env::var("COMET_DEMO_PAIR") {
        return Scan::Link(link);
    }
    Scan::Nothing
}

#[cfg(target_os = "ios")]
pub use ios::scan;

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::{Cell, RefCell};

    use block2::RcBlock;
    use dispatch2::DispatchQueue;
    use nsh_core::prelude::*;
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{Bool, ProtocolObject},
        sel,
    };
    use objc2_av_foundation::{
        AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureMetadataOutput,
        AVCaptureMetadataOutputObjectsDelegate, AVCaptureOutput, AVCaptureSession, AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspectFill,
        AVMediaTypeVideo, AVMetadataMachineReadableCodeObject, AVMetadataObject, AVMetadataObjectTypeQRCode,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
    use objc2_ui_kit::{
        NSTextAlignment, UIButton, UIButtonType, UIColor, UIControlEvents, UIControlState, UIFont, UILabel, UIModalPresentationStyle,
        UIView, UIViewAutoresizing, UIViewController,
    };
    use tokio::sync::oneshot;

    use super::Scan;
    use crate::words::t;

    pub async fn scan() -> Scan {
        if !allowed().await {
            return Scan::NotAllowed;
        }
        let words = Words {
            title: t!("scan.title"),
            hint: t!("scan.hint"),
            wrong: t!("common.not_a_code"),
            cancel: t!("common.cancel"),
        };
        let (tell, told) = oneshot::channel();
        run_on_main_thread(move || {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let Some(over) = nsh_platform_ios::presenting_controller(mtm) else { return };
            let Some(session) = session() else { return };
            let page = Page::new(mtm, session, tell, words);
            page.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
            over.presentViewController_animated_completion(&page, true, None);
        });
        let scan = told.await.unwrap_or(Scan::Nothing);
        // Here, not where the camera calls: that is outside the app's turn,
        // where nsh's own functions panic.
        if matches!(scan, Scan::Link(_)) {
            haptic(Haptic::Impact(nsh_core::HapticImpact::Medium));
        }
        scan
    }

    async fn allowed() -> bool {
        // SAFETY: the media type is the system's own; the block is called once.
        unsafe {
            let Some(video) = AVMediaTypeVideo else { return false };
            match AVCaptureDevice::authorizationStatusForMediaType(video) {
                AVAuthorizationStatus::Authorized => return true,
                AVAuthorizationStatus::NotDetermined => {}
                _ => return false,
            }
            let answer = {
                let (tell, told) = oneshot::channel();
                let tell = std::sync::Mutex::new(Some(tell));
                let block = RcBlock::new(move |yes: Bool| {
                    if let Some(tell) = tell.lock().unwrap().take() {
                        let _ = tell.send(yes.as_bool());
                    }
                });
                AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &block);
                told
            };
            answer.await.unwrap_or(false)
        }
    }

    fn session() -> Option<Retained<AVCaptureSession>> {
        // SAFETY: plain calls on new objects.
        unsafe {
            let camera = AVCaptureDevice::defaultDeviceWithMediaType(AVMediaTypeVideo?)?;
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&camera).ok()?;
            let session = AVCaptureSession::new();
            session.canAddInput(&input).then(|| session.addInput(&input))?;
            Some(session)
        }
    }

    /// What the page says: `t!` does not work on its thread.
    struct Words {
        title: String,
        hint: String,
        wrong: String,
        cancel: String,
    }

    struct Holds {
        session: Retained<AVCaptureSession>,
        preview: RefCell<Option<Retained<AVCaptureVideoPreviewLayer>>>,
        tell: Cell<Option<oneshot::Sender<Scan>>>,
        hint: RefCell<Option<Retained<UILabel>>>,
        words: Words,
    }

    define_class!(
        // SAFETY: the methods taken over call what they take over.
        #[unsafe(super(UIViewController))]
        #[thread_kind = MainThreadOnly]
        #[name = "CometScan"]
        #[ivars = Holds]
        struct Page;

        impl Page {
            #[unsafe(method(viewDidLoad))]
            fn loaded(&self) {
                let _: () = unsafe { msg_send![super(self), viewDidLoad] };
                self.build();
            }

            #[unsafe(method(viewDidLayoutSubviews))]
            fn laid_out(&self) {
                let _: () = unsafe { msg_send![super(self), viewDidLayoutSubviews] };
                if let (Some(preview), Some(view)) = (&*self.ivars().preview.borrow(), self.view()) {
                    preview.setFrame(view.bounds());
                }
            }

            #[unsafe(method(viewDidDisappear:))]
            fn gone(&self, animated: Bool) {
                let _: () = unsafe { msg_send![super(self), viewDidDisappear: animated] };
                self.stop();
                self.answer(Scan::Nothing);
            }

            #[unsafe(method(shut))]
            fn shut(&self) {
                self.dismissViewControllerAnimated_completion(true, None);
            }
        }

        unsafe impl NSObjectProtocol for Page {}

        unsafe impl AVCaptureMetadataOutputObjectsDelegate for Page {
            #[unsafe(method(captureOutput:didOutputMetadataObjects:fromConnection:))]
            fn found(&self, _: &AVCaptureOutput, objects: &NSArray<AVMetadataObject>, _: &AVCaptureConnection) {
                for object in objects.iter() {
                    let Ok(code) = object.downcast::<AVMetadataMachineReadableCodeObject>() else { continue };
                    let Some(text) = (unsafe { code.stringValue() }) else { continue };
                    let text = text.to_string();
                    if !text.starts_with("comet://pair?") {
                        if let Some(hint) = &*self.ivars().hint.borrow() {
                            hint.setText(Some(&NSString::from_str(&self.ivars().words.wrong)));
                        }
                        continue;
                    }
                    self.stop();
                    self.answer(Scan::Link(text));
                    self.dismissViewControllerAnimated_completion(true, None);
                    return;
                }
            }
        }
    );

    /// A session may be started and stopped from any thread, and takes long.
    struct Any(Retained<AVCaptureSession>);
    unsafe impl Send for Any {}

    impl Page {
        fn new(mtm: MainThreadMarker, session: Retained<AVCaptureSession>, tell: oneshot::Sender<Scan>, words: Words) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(Holds {
                session,
                preview: RefCell::default(),
                tell: Cell::new(Some(tell)),
                hint: RefCell::default(),
                words,
            });
            // SAFETY: the controller's own start.
            unsafe { msg_send![super(this), init] }
        }

        fn answer(&self, what: Scan) {
            if let Some(tell) = self.ivars().tell.take() {
                let _ = tell.send(what);
            }
        }

        fn run(&self, on: bool) {
            let session = Any(self.ivars().session.clone());
            std::thread::spawn(move || {
                let session = session;
                // SAFETY: starting and stopping may be done from any thread.
                unsafe { if on { session.0.startRunning() } else { session.0.stopRunning() } }
            });
        }

        fn stop(&self) {
            self.run(false);
        }

        fn build(&self) {
            let mtm = self.mtm();
            let Some(view) = self.view() else { return };
            let session = &self.ivars().session;
            view.setBackgroundColor(Some(&UIColor::blackColor()));
            // SAFETY: the layer and the output live as long as the session,
            // and the session as long as this page.
            unsafe {
                let output = AVCaptureMetadataOutput::new();
                if session.canAddOutput(&output) {
                    session.addOutput(&output);
                    output.setMetadataObjectsDelegate_queue(Some(ProtocolObject::from_ref(self)), Some(DispatchQueue::main()));
                    output.setMetadataObjectTypes(Some(&NSArray::from_slice(&[AVMetadataObjectTypeQRCode])));
                }
                let preview = AVCaptureVideoPreviewLayer::layerWithSession(session);
                if let Some(fill) = AVLayerVideoGravityResizeAspectFill {
                    preview.setVideoGravity(fill);
                }
                view.layer().addSublayer(&preview);
                *self.ivars().preview.borrow_mut() = Some(preview);
            }
            let bounds = view.bounds();
            let all = UIViewAutoresizing::FlexibleWidth;
            let label = |text: &str, y: f64, size: f64, bold: bool| {
                let frame = CGRect::new(CGPoint { x: 24.0, y }, CGSize { width: bounds.size.width - 48.0, height: 30.0 });
                let label = UILabel::initWithFrame(UILabel::alloc(mtm), frame);
                label.setText(Some(&NSString::from_str(text)));
                label.setTextAlignment(NSTextAlignment::Center);
                // SAFETY: a color and a font of the system, set before it shows.
                unsafe { label.setTextColor(Some(&UIColor::whiteColor())) };
                let font = if bold { UIFont::boldSystemFontOfSize(size) } else { UIFont::systemFontOfSize(size) };
                unsafe { label.setFont(Some(&font)) };
                label.setAutoresizingMask(all);
                view.addSubview(&label);
                label
            };
            let words = &self.ivars().words;
            label(&words.title, 34.0, 20.0, true);
            let hint = label(&words.hint, 66.0, 14.0, false);
            *self.ivars().hint.borrow_mut() = Some(hint);
            // A frame to aim with.
            let side = (bounds.size.width * 0.66).min(300.0);
            let at = CGPoint { x: (bounds.size.width - side) / 2.0, y: (bounds.size.height - side) * 0.42 };
            let frame = UIView::initWithFrame(UIView::alloc(mtm), CGRect::new(at, CGSize { width: side, height: side }));
            frame.setUserInteractionEnabled(false);
            let layer = frame.layer();
            layer.setCornerRadius(34.0);
            layer.setBorderWidth(3.0);
            // SAFETY: the layer keeps the color.
            unsafe { layer.setBorderColor(Some(&UIColor::whiteColor().CGColor())) };
            frame.setAutoresizingMask(
                UIViewAutoresizing::FlexibleLeftMargin
                    | UIViewAutoresizing::FlexibleRightMargin
                    | UIViewAutoresizing::FlexibleTopMargin
                    | UIViewAutoresizing::FlexibleBottomMargin,
            );
            view.addSubview(&frame);
            let shut = UIButton::buttonWithType(UIButtonType::System, mtm);
            shut.setTitle_forState(Some(&NSString::from_str(&words.cancel)), UIControlState::Normal);
            shut.setTitleColor_forState(Some(&UIColor::whiteColor()), UIControlState::Normal);
            shut.setFrame(CGRect::new(
                CGPoint { x: (bounds.size.width - 120.0) / 2.0, y: bounds.size.height - 110.0 },
                CGSize { width: 120.0, height: 48.0 },
            ));
            shut.setAutoresizingMask(
                UIViewAutoresizing::FlexibleTopMargin | UIViewAutoresizing::FlexibleLeftMargin | UIViewAutoresizing::FlexibleRightMargin,
            );
            // SAFETY: the page has this method and outlives its button.
            unsafe { shut.addTarget_action_forControlEvents(Some(self), sel!(shut), UIControlEvents::TouchUpInside) };
            view.addSubview(&shut);
            self.run(true);
        }
    }
}
