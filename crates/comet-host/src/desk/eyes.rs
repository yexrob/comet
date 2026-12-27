//! Looks at a display with ScreenCaptureKit.

use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

use block2::RcBlock;
use comet_link::wire::{App, DeskAsk, Display, Field, Item, Look, Why, Window};
use comet_link::shards::Part;
use comet_video::Image;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayIsAsleep, CGDisplayIsBuiltin, CGDisplayMode, CGMainDisplayID, CGPreflightScreenCaptureAccess,
    CGRectMakeWithDictionaryRepresentation, CGRequestScreenCaptureAccess, kCGColorSpaceSRGB,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput,
    SCStreamOutputType,
};
use tokio::sync::{Notify, oneshot};

use super::{Answer, Eyes, Looking, Take, View, change::Change, field, fit, full, menus, own, small, stage, windows};

/// Whether macOS lets this app see the screen.
pub fn may_see() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Asks the person, or opens the settings where they can say so.
pub fn ask_to_see() -> bool {
    CGRequestScreenCaptureAccess()
}

/// Until the system knows that what records is gone.
const MENDS: Duration = Duration::from_millis(500);
/// How long a program that was told to end may take.
const ENDS: Duration = Duration::from_secs(1);

/// Ends these programs, and whether they are gone. What records takes no
/// notice of the kind word when it is stuck.
fn ends(all: &[libc::pid_t]) -> bool {
    // Nothing is sent to them.
    let is_there = |pid: libc::pid_t| unsafe { libc::kill(pid, 0) == 0 };
    for word in [libc::SIGTERM, libc::SIGKILL] {
        for &pid in all.iter().filter(|pid| is_there(**pid)) {
            // One that has gone since is no harm.
            unsafe { libc::kill(pid, word) };
        }
        let by = Instant::now() + ENDS;
        while Instant::now() < by {
            if !all.iter().any(|pid| is_there(*pid)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    false
}

/// What records for this person.
fn recorders() -> Vec<libc::pid_t> {
    let me = unsafe { libc::getuid() }.to_string();
    let found = std::process::Command::new("/usr/bin/pgrep").args(["-U", &me, "-x", "replayd"]).output();
    let said = found.map(|f| String::from_utf8_lossy(&f.stdout).into_owned()).unwrap_or_default();
    said.lines().filter_map(|l| l.trim().parse().ok()).filter(|pid| *pid > 1).collect()
}

/// The displays of this Mac.
pub struct Screen;

impl Eyes for Screen {
    fn look(&self, phone: &str, ask: &DeskAsk, take: Take, ended: Arc<Notify>) -> Looking {
        let (phone, ask) = (phone.to_owned(), ask.clone());
        match ask.look {
            Look::Window { id, room } => {
                fit::looks(&phone);
                Box::pin(stage::look(phone, id, room, ask, take, ended))
            }
            Look::Phone { size, under, .. } => {
                fit::looks(&phone);
                Box::pin(full::look(phone, full::Shape { size, under }, ask, take, ended))
            }
            _ => Box::pin(async move { Ok(look(ask, take, ended).await?) }),
        }
    }

    fn shape(&self, display: u32) -> u64 {
        let bounds = CGDisplayBounds(display);
        let (wide, high) = pixels(display);
        [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height, f64::from(wide), f64::from(high)]
            .iter()
            .fold(7, |sum: u64, n| sum.wrapping_mul(1_000_003) ^ n.to_bits())
    }

    fn rests(&self, display: u32) -> bool {
        CGDisplayIsAsleep(display) || windows::locked()
    }

    fn mend(&self) {
        // The system starts it again when somebody wants to record.
        let old = recorders();
        if ends(&old) {
            log::warn!("eyes: what records was ended, to start anew: {old:?}");
            std::thread::sleep(MENDS);
        } else {
            log::error!("eyes: what records does not end: {old:?}");
        }
    }

    fn field(&self) -> Field {
        field::now()
    }

    fn windows(&self) -> Vec<Window> {
        let mut all = windows::open();
        // Behind one that fills the phone's display they are on no screen.
        for id in full::here() {
            if !all.iter().any(|window| window.id == id)
                && let Some(pane) = windows::pane(id)
            {
                all.push(windows::window(&pane));
            }
        }
        all
    }

    fn apps(&self) -> Vec<App> {
        windows::apps()
    }

    fn locked(&self) -> bool {
        windows::locked()
    }

    fn thumb(&self, window: Option<u32>, most: (u32, u32)) -> Answer<Vec<u8>> {
        Box::pin(async move {
            // The picture of a locked screen is not worth a look.
            if !may_see() || windows::locked() { Vec::new() } else { small::thumb(window, most).await }
        })
    }

    fn icon(&self, app: &str, side: u32) -> Vec<u8> {
        small::icon(app, side)
    }

    fn open(&self, app: &str) {
        windows::launch(app);
    }

    fn close(&self, window: u32) {
        windows::close(window);
    }

    fn bring(&self, phone: &str, window: u32) {
        full::bring(phone, window);
    }

    fn bring_app(&self, phone: &str, app: &str) {
        full::wants(phone, app);
        windows::launch(app);
    }

    fn menus(&self, window: u32) -> Vec<Item> {
        menus::read(window)
    }

    fn pick(&self, window: u32, path: &[u32], title: &str) -> bool {
        menus::pick(window, path, title)
    }

    fn front(&self, window: u32) {
        fit::front(window);
    }

    fn leave(&self, phone: &str, sure: bool) {
        fit::leaves(phone.to_owned(), sure);
    }
}

/// Where a point of the whole desktop is on this display.
pub fn inside(display: u32, x: f64, y: f64) -> Option<(f64, f64)> {
    let bounds = CGDisplayBounds(display);
    let (x, y) = (x - bounds.origin.x, y - bounds.origin.y);
    ((0.0..bounds.size.width).contains(&x) && (0.0..bounds.size.height).contains(&y)).then_some((x, y))
}

pub(super) fn pixels(display: u32) -> (u32, u32) {
    let mode = CGDisplayCopyDisplayMode(display);
    (CGDisplayMode::pixel_width(mode.as_deref()) as u32, CGDisplayMode::pixel_height(mode.as_deref()) as u32)
}

/// Fits `longest`, and is even, as the encoder wants.
pub(super) fn fitted((wide, high): (u32, u32), longest: u32) -> (u32, u32) {
    let scale = (f64::from(longest) / f64::from(wide.max(high).max(1))).min(1.0);
    let fit = |n: u32| ((f64::from(n) * scale / 2.0).round() as u32 * 2).max(2);
    (fit(wide), fit(high))
}

/// Lets a system object cross threads: these may be used from any.
pub(super) struct Any<T>(pub T);
unsafe impl<T> Send for Any<T> {}
unsafe impl<T> Sync for Any<T> {}

/// For the answer of a block, which could be called again for all one knows.
pub(super) fn once<T: Send + 'static>() -> (impl Fn(T) + Send + Sync + 'static, oneshot::Receiver<T>) {
    let (send, answer) = oneshot::channel();
    let send = Mutex::new(Some(send));
    let tell = move |what| {
        if let Some(send) = send.lock().unwrap().take() {
            let _ = send.send(what);
        }
    };
    (tell, answer)
}

/// All that can be recorded: displays, programs, and their windows. It is
/// quicker with only those that are on the screen.
pub(super) async fn content(on_screen: bool) -> Option<Any<Retained<SCShareableContent>>> {
    let content = {
        let (send, content) = once();
        let got = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
            // SAFETY: a valid object or null, says the system.
            send(unsafe { Retained::retain(content) }.map(Any));
        });
        // SAFETY: the block takes what the method gives.
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(false, on_screen, &got);
        }
        content
    };
    content.await.ok().flatten()
}

async fn look(ask: DeskAsk, take: Take, ended: Arc<Notify>) -> Result<View, Why> {
    if !may_see() {
        return Err(Why::MayNotSee);
    }
    let content = content(false).await.ok_or(Why::MayNotSee)?;
    let (started, view) = start(content, &ask, take, ended)?;
    match started.await {
        Ok(true) => Ok(view),
        _ => Err(Why::Failed),
    }
}

pub(super) fn start(content: Any<Retained<SCShareableContent>>, ask: &DeskAsk, take: Take, ended: Arc<Notify>) -> Result<(oneshot::Receiver<bool>, View), Why> {
    // SAFETY: plain calls on objects that are alive.
    let (id, filter) = unsafe {
        let displays: Vec<Retained<SCDisplay>> = content.0.displays().to_vec();
        let wanted = ask.display.unwrap_or_else(|| CGMainDisplayID());
        let display = displays.iter().find(|d| d.displayID() == wanted).or(displays.first()).ok_or(Why::NoDisplay)?;
        (display.displayID(), SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), display, &NSArray::new()))
    };
    let bounds = CGDisplayBounds(id);
    let size = fitted(pixels(id), ask.longest);
    let (held, started) = stream(&filter, &config(size, ask.fps), take, None, ended)?;
    Ok((started, View {
        size,
        points: (bounds.size.width, bounds.size.height),
        display: id,
        displays: displays(&content),
        window: None,
        news: None,
        held: Box::new(held),
    }))
}

/// How all pictures are taken, whatever they show.
pub(super) fn config(size: (u32, u32), fps: u32) -> Retained<SCStreamConfiguration> {
    // SAFETY: plain values.
    unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(size.0 as usize);
        config.setHeight(size.1 as usize);
        config.setScalesToFit(true);
        config.setMinimumFrameInterval(CMTime::new(1, fps as i32));
        config.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        config.setColorMatrix(objc2_core_graphics::kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
        config.setColorSpaceName(kCGColorSpaceSRGB);
        // The phone draws the pointer itself, where the finger already is.
        config.setShowsCursor(false);
        config.setQueueDepth(6);
        config
    }
}

/// Starts to record, and tells when it did. With `spots` each picture says
/// which part of a window it shows.
pub(super) fn stream(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
    take: Take,
    spots: Option<Arc<stage::Spots>>,
    ended: Arc<Notify>,
) -> Result<(Held, oneshot::Receiver<bool>), Why> {
    // SAFETY: plain calls on objects that are alive; the output and its queue
    // are kept by the stream and by `Held`.
    unsafe {
        let output = Output::new(Taking { take, spots, ended, change: Mutex::default() });
        let stream =
            SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), filter, config, Some(ProtocolObject::from_ref(&*output)));
        let queue = DispatchQueue::new("comet.eyes", None);
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*output), SCStreamOutputType::Screen, Some(&queue))
            .map_err(|error| {
                log::error!("eyes: {error}");
                Why::Failed
            })?;
        let (send, started) = once();
        let begun = RcBlock::new(move |error: *mut NSError| {
            if let Some(error) = error.as_ref() {
                log::error!("eyes: {error}");
            }
            send(error.is_null());
        });
        stream.startCaptureWithCompletionHandler(Some(&begun));
        Ok((Held { stream: Arc::new(Any(stream)), output: Arc::new(Any((output, queue))) }, started))
    }
}

pub(super) fn displays(content: &Any<Retained<SCShareableContent>>) -> Vec<Display> {
    // SAFETY: plain calls on objects that are alive.
    let ids: Vec<u32> = unsafe { content.0.displays().to_vec().iter().map(|display| display.displayID()).collect() };
    ids.into_iter()
        .filter(|id| !own::is_own(*id))
        .enumerate()
        .map(|(n, id)| {
            let (built_in, at) = (CGDisplayIsBuiltin(id), CGDisplayBounds(id).origin);
            let name = if built_in { "内建显示器".into() } else { format!("显示器 {}", n + 1) };
            Display { id, name, built_in, at: (at.x, at.y) }
        })
        .collect()
}

pub(super) struct Held {
    pub stream: Arc<Any<Retained<SCStream>>>,
    /// Where the pictures go, and in what order.
    output: Arc<Any<(Retained<Output>, DispatchRetained<DispatchQueue>)>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        // All of it stays until the system says that it has stopped: it is
        // not to clean up after something that is gone.
        let kept = Mutex::new(Some((self.stream.clone(), self.output.clone())));
        let stopped = RcBlock::new(move |_: *mut NSError| drop(kept.lock().unwrap().take()));
        // SAFETY: stopping twice only gives an error, which nobody hears.
        unsafe { self.stream.0.stopCaptureWithCompletionHandler(Some(&stopped)) };
    }
}

/// What the system says of a picture.
type Info = CFDictionary<CFString, CFType>;

pub(super) fn info(sample: &CMSampleBuffer) -> Option<CFRetained<Info>> {
    // SAFETY: an array of dictionaries whose keys are strings, says the
    // system.
    unsafe { CFRetained::cast_unchecked::<CFArray<Info>>(sample.sample_attachments_array(false)?).get(0) }
}

pub(super) fn get(info: &Info, key: &'static NSString) -> Option<CFRetained<CFType>> {
    // SAFETY: NSString and CFString are the same.
    info.get(unsafe { &*(&raw const *key).cast::<CFString>() })
}

pub(super) fn rect(from: CFRetained<CFType>) -> Option<CGRect> {
    let (mut rect, from) = (CGRect::default(), from.downcast::<CFDictionary>().ok()?);
    // SAFETY: a dictionary, and room for what it says.
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&*from), &mut rect) }.then_some(rect)
}

struct Taking {
    take: Take,
    spots: Option<Arc<stage::Spots>>,
    ended: Arc<Notify>,
    /// And what the last one showed.
    change: Mutex<(Change, Option<Part>)>,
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
                let image = Image(image);
                let part = self.ivars().spots.as_ref().and_then(|spots| spots.part(sample, &image));
                let every = self.ivars().spots.as_ref().is_some_and(|spots| spots.every.load(Ordering::Acquire));
                let mut change = self.ivars().change.lock().unwrap();
                let moved = change.0.of(&image);
                if moved.is_some() || change.1 != part || every {
                    change.1 = part;
                    drop(change);
                    (self.ivars().take)(image, part, moved.unwrap_or(0.0));
                }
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

    #[test]
    fn a_program_that_does_not_listen_is_ended() {
        use std::io::Read;
        let mut deaf = std::process::Command::new("/bin/sh")
            .args(["-c", "trap '' TERM; echo on; while :; do /bin/sleep 0.2; done"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // It does not listen from here on.
        deaf.stdout.take().unwrap().read_exact(&mut [0; 3]).unwrap();
        let pid = deaf.id() as libc::pid_t;
        // Until somebody asks how it ended it would seem to be there.
        let end = std::thread::spawn(move || deaf.wait().unwrap());
        assert!(super::ends(&[pid]));
        assert!(!end.join().unwrap().success());
    }
}
