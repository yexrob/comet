//! Looks at a display with ScreenCaptureKit.

use std::sync::{Arc, Mutex};

use block2::RcBlock;
use comet_link::wire::{DeskAsk, Display, Why};
use comet_video::Image;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayIsBuiltin, CGDisplayMode, CGMainDisplayID, CGPreflightScreenCaptureAccess,
    CGRequestScreenCaptureAccess, kCGColorSpaceSRGB,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput, SCStreamOutputType,
};
use tokio::sync::{Notify, oneshot};

use super::{Eyes, Looking, Take, View};

/// Whether macOS lets this app see the screen.
pub fn may_see() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Asks the person, or opens the settings where they can say so.
pub fn ask_to_see() -> bool {
    CGRequestScreenCaptureAccess()
}

/// The displays of this Mac.
pub struct Screen;

impl Eyes for Screen {
    fn look(&self, ask: &DeskAsk, take: Take, ended: Arc<Notify>) -> Looking {
        Box::pin(look(ask.clone(), take, ended))
    }

    fn shape(&self, display: u32) -> u64 {
        let bounds = CGDisplayBounds(display);
        let (wide, high) = pixels(display);
        [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height, f64::from(wide), f64::from(high)]
            .iter()
            .fold(7, |sum: u64, n| sum.wrapping_mul(1_000_003) ^ n.to_bits())
    }
}

/// Where a point of the whole desktop is on this display.
pub fn inside(display: u32, x: f64, y: f64) -> Option<(f64, f64)> {
    let bounds = CGDisplayBounds(display);
    let (x, y) = (x - bounds.origin.x, y - bounds.origin.y);
    ((0.0..bounds.size.width).contains(&x) && (0.0..bounds.size.height).contains(&y)).then_some((x, y))
}

fn pixels(display: u32) -> (u32, u32) {
    let mode = CGDisplayCopyDisplayMode(display);
    (CGDisplayMode::pixel_width(mode.as_deref()) as u32, CGDisplayMode::pixel_height(mode.as_deref()) as u32)
}

/// Fits `longest`, and is even, as the encoder wants.
fn fitted((wide, high): (u32, u32), longest: u32) -> (u32, u32) {
    let scale = (f64::from(longest) / f64::from(wide.max(high).max(1))).min(1.0);
    let fit = |n: u32| ((f64::from(n) * scale / 2.0).round() as u32 * 2).max(2);
    (fit(wide), fit(high))
}

/// Lets a system object cross threads: these may be used from any.
struct Any<T>(T);
unsafe impl<T> Send for Any<T> {}
unsafe impl<T> Sync for Any<T> {}

async fn look(ask: DeskAsk, take: Take, ended: Arc<Notify>) -> Result<View, Why> {
    if !may_see() {
        return Err(Why::MayNotSee);
    }
    let content = {
        let (send, content) = oneshot::channel();
        let send = Mutex::new(Some(send));
        let got = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
            // SAFETY: a valid object or null, says the system.
            let content = unsafe { Retained::retain(content) }.map(Any);
            if let Some(send) = send.lock().unwrap().take() {
                let _ = send.send(content);
            }
        });
        // SAFETY: the block takes what the method gives.
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&got) };
        content
    };
    let content = content.await.ok().flatten().ok_or(Why::MayNotSee)?;
    let (started, view) = start(content, &ask, take, ended)?;
    match started.await {
        Ok(true) => Ok(view),
        _ => Err(Why::Failed),
    }
}

fn start(content: Any<Retained<SCShareableContent>>, ask: &DeskAsk, take: Take, ended: Arc<Notify>) -> Result<(oneshot::Receiver<bool>, View), Why> {
    // SAFETY: plain calls on objects that are alive; the output and its queue
    // are kept by the stream and by `Held`.
    unsafe {
        let displays: Vec<Retained<SCDisplay>> = content.0.displays().to_vec();
        let wanted = ask.display.unwrap_or_else(|| CGMainDisplayID());
        let display = displays.iter().find(|d| d.displayID() == wanted).or(displays.first()).ok_or(Why::NoDisplay)?;
        let id = display.displayID();
        let bounds = CGDisplayBounds(id);
        let size = fitted(pixels(id), ask.longest);
        let filter = SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), display, &NSArray::new());
        let config = SCStreamConfiguration::new();
        config.setWidth(size.0 as usize);
        config.setHeight(size.1 as usize);
        config.setScalesToFit(true);
        config.setMinimumFrameInterval(CMTime::new(1, ask.fps as i32));
        config.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        config.setColorMatrix(objc2_core_graphics::kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
        config.setColorSpaceName(kCGColorSpaceSRGB);
        // The phone draws the pointer itself, where the finger already is.
        config.setShowsCursor(false);
        config.setQueueDepth(6);
        let output = Output::new(Taking { take, ended });
        let stream =
            SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, Some(ProtocolObject::from_ref(&*output)));
        let queue = DispatchQueue::new("comet.eyes", None);
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*output), SCStreamOutputType::Screen, Some(&queue))
            .map_err(|error| {
                log::error!("eyes: {error}");
                Why::Failed
            })?;
        let (send, started) = oneshot::channel();
        let send = Mutex::new(Some(send));
        let begun = RcBlock::new(move |error: *mut NSError| {
            if let Some(error) = error.as_ref() {
                log::error!("eyes: {error}");
            }
            if let Some(send) = send.lock().unwrap().take() {
                let _ = send.send(error.is_null());
            }
        });
        stream.startCaptureWithCompletionHandler(Some(&begun));
        let displays = displays
            .iter()
            .enumerate()
            .map(|(n, d)| Display {
                id: d.displayID(),
                name: if CGDisplayIsBuiltin(d.displayID()) { "内建显示器".into() } else { format!("显示器 {}", n + 1) },
            })
            .collect();
        let held = Box::new(Any(Held { stream, _output: output, _queue: queue }));
        Ok((started, View { size, points: (bounds.size.width, bounds.size.height), display: id, displays, held }))
    }
}

struct Held {
    stream: Retained<SCStream>,
    _output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: stopping twice only gives an error, which nobody hears.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

struct Taking {
    take: Take,
    ended: Arc<Notify>,
}

define_class!(
    // SAFETY: NSObject has no rules for those that build on it.
    #[unsafe(super(NSObject))]
    #[name = "CometEyes"]
    #[ivars = Taking]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            // Those that say that nothing changed have no picture.
            if kind == SCStreamOutputType::Screen
                && let Some(image) = unsafe { sample.image_buffer() }
            {
                (self.ivars().take)(Image(image));
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, error: &NSError) {
            log::warn!("eyes: {error}");
            self.ivars().ended.notify_one();
        }
    }
);

impl Output {
    fn new(taking: Taking) -> Retained<Self> {
        let this = Self::alloc().set_ivars(taking);
        // SAFETY: NSObject's own start.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pictures_fit_and_are_even() {
        assert_eq!(super::fitted((5120, 2880), 2560), (2560, 1440));
        assert_eq!(super::fitted((3456, 2234), 2560), (2560, 1654));
        assert_eq!(super::fitted((1470, 956), 2560), (1470, 956));
    }
}
