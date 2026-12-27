//! Looks at one window. The display it is on is recorded, only where the
//! window is and without all other programs: so its menus and sheets are to
//! be seen too, and nothing that lies over it. Recording the window itself
//! would leave out what is not part of it, and macOS would put a mark on it.

use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use block2::RcBlock;
use comet_link::{
    shards::Part,
    wire::{Area, DeskAsk, Why},
};
use comet_video::Image;
use objc2::{AllocAnyThread, rc::Retained};
use objc2_core_foundation::{CFNumber, CGPoint, CGRect, CGSize};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_foundation::{NSArray, NSError, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCRunningApplication, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamFrameInfoContentRect,
    SCStreamFrameInfoScaleFactor, SCStreamFrameInfoScreenRect,
};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc},
};

use super::{
    Blind, News, Take, View,
    eyes::{self, Any, content, fitted, pixels},
    fit, full,
    windows::{self, Pane},
};

/// How often the window is looked after.
const PACE: Duration = Duration::from_millis(40);
/// A window that is gone for so long does not come back: another desktop
/// slides in faster.
const GONE: Duration = Duration::from_millis(600);
/// A size that stays for so long is no longer being changed.
const STAYS: Duration = Duration::from_millis(150);
/// A menu belongs to a window if it is no further from it than this.
const TOUCH: f64 = 12.0;
/// The first picture has to show the window where it is now, if one comes that
/// does within this.
const FIRST: Duration = Duration::from_millis(500);

/// What was recorded lately: which part of the desktop, and where the window
/// was then.
#[derive(Default)]
pub struct Spots {
    all: Mutex<VecDeque<(Area, (f64, f64))>>,
    /// Pictures that look like the last one are to be had too.
    pub every: AtomicBool,
}

impl Spots {
    /// The window is somewhere else now: what is recorded until that is known
    /// shows another part of it.
    fn moved(&self, window: &Area) {
        self.all.lock().unwrap().iter_mut().for_each(|(_, at)| *at = (window.x, window.y));
    }

    fn push(&self, area: Area, window: &Area) {
        let mut spots = self.all.lock().unwrap();
        spots.push_back((area, (window.x, window.y)));
        if spots.len() > 16 {
            spots.pop_front();
        }
    }

    /// What of the window a picture shows. The picture itself says which part
    /// of the desktop that is: it is taken before anybody here knows.
    pub fn part(&self, sample: &CMSampleBuffer, image: &Image) -> Option<Part> {
        let info = eyes::info(sample)?;
        let get = |key: &'static NSString| eyes::get(&info, key);
        let rect = |key| eyes::rect(get(key)?);
        // SAFETY: names that never change.
        let (shows, lies, scale) = unsafe { (SCStreamFrameInfoScreenRect, SCStreamFrameInfoContentRect, SCStreamFrameInfoScaleFactor) };
        let shows = rect(shows).map(|r| Area { x: r.origin.x, y: r.origin.y, wide: r.size.width, high: r.size.height });
        let scale = get(scale).and_then(|n| n.downcast_ref::<CFNumber>()?.as_f64()).unwrap_or(1.0);
        let lies = rect(lies).map(|r| r.size.width * scale);
        self.of(shows, lies, (CVPixelBufferGetWidth(&image.0), CVPixelBufferGetHeight(&image.0)))
    }

    fn of(&self, shows: Option<Area>, lies: Option<f64>, picture: (usize, usize)) -> Option<Part> {
        let spots = self.all.lock().unwrap();
        let spot = spots.iter().rev().find(|(area, _)| shows.is_some_and(|shows| windows::near(&shows, area))).or(spots.back())?;
        let (area, (x, y)) = *spot;
        // It is as big as it can be in the picture.
        let fits = (picture.0 as f64 / area.wide).min(picture.1 as f64 / area.high);
        let dots = lies.map(|wide| wide / area.wide).filter(|dots| *dots > 0.0).unwrap_or(fits);
        Some(Part { dots: dots as f32, ..part(&area, &Area { x, y, ..area }) })
    }
}

/// What of a window is recorded here, in its own points.
fn part(area: &Area, window: &Area) -> Part {
    Part { x: (area.x - window.x) as f32, y: (area.y - window.y) as f32, wide: area.wide as f32, high: area.high as f32, dots: 1.0 }
}

/// Keeps what is recorded to itself while the window may still get another
/// shape: nobody is to see it on its way there.
struct Gate {
    take: Take,
    spots: Arc<Spots>,
    state: Mutex<State>,
}

enum State {
    /// The last picture so far.
    Shut(Option<(Image, Option<Part>)>),
    /// How large the first one has to be, and what it has to show.
    Wants((u32, u32), Part, Instant),
    Open,
}

impl Gate {
    fn new(take: Take, spots: Arc<Spots>) -> Self {
        spots.every.store(true, Ordering::Release);
        Self { take, spots, state: Mutex::new(State::Shut(None)) }
    }

    /// The window rests. What was recorded before counts if that did not
    /// change since.
    fn opens(&self, size: (u32, u32), shows: Part, counts: bool) {
        let before = std::mem::replace(&mut *self.state.lock().unwrap(), State::Wants(size, shows, Instant::now()));
        if let State::Shut(Some((image, part))) = before
            && counts
        {
            self.takes(image, part, 1.0);
        }
    }

    fn takes(&self, image: Image, part: Option<Part>, mut moved: f32) {
        let mut state = self.state.lock().unwrap();
        match &mut *state {
            State::Open => {}
            State::Shut(last) => {
                *last = Some((image, part));
                return;
            }
            State::Wants(size, shows, since) => {
                let is_size = (CVPixelBufferGetWidth(&image.0), CVPixelBufferGetHeight(&image.0)) == (size.0 as usize, size.1 as usize);
                let near = |part: Part| {
                    let sides = [(part.x, shows.x), (part.y, shows.y), (part.wide, shows.wide), (part.high, shows.high)];
                    sides.iter().all(|(a, b)| (a - b).abs() < 1.5)
                };
                if !is_size || (!part.is_some_and(near) && since.elapsed() < FIRST) {
                    return;
                }
                log::debug!("stage: the first picture came {:?} after the window rested", since.elapsed());
                *state = State::Open;
                self.spots.every.store(false, Ordering::Release);
                moved = 1.0;
            }
        }
        drop(state);
        (self.take)(image, part, moved);
    }
}

fn touches(a: &Area, b: &Area) -> bool {
    let near = Area { x: a.x - TOUCH, y: a.y - TOUCH, wide: a.wide + 2.0 * TOUCH, high: a.high + 2.0 * TOUCH };
    fit::shared(&near, b) > 0.0
}

fn union(a: &Area, b: &Area) -> Area {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.wide).max(b.x + b.wide), (a.y + a.high).max(b.y + b.high));
    Area { x, y, wide: right - x, high: bottom - y }
}

fn within(a: &Area, all: &Area) -> Area {
    let (x, y) = (a.x.max(all.x), a.y.max(all.y));
    let (right, bottom) = ((a.x + a.wide).min(all.x + all.wide), (a.y + a.high).min(all.y + all.high));
    Area { x, y, wide: (right - x).max(0.0), high: (bottom - y).max(0.0) }
}

/// The window with all that hangs on it: menus, sheets, lists. `above` is
/// what lies over it.
fn reach(window: &Pane, above: &[Pane], display: &Area) -> Area {
    // Some programs lay a pane of glass over everything.
    let glass = |place: &Area| place.wide > display.wide * 0.9 && place.high > display.high * 0.9;
    let mut rest: Vec<&Pane> = above
        .iter()
        .filter(|other| other.id != window.id && other.pid == window.pid && other.alpha > 0.0 && !glass(&other.place))
        .collect();
    let mut all = vec![window.place];
    // What opens from a menu hangs on that.
    while let Some(n) = rest.iter().position(|other| all.iter().any(|one| touches(one, &other.place))) {
        all.push(rest.remove(n).place);
    }
    let reach = all.iter().skip(1).fold(window.place, |sum, one| union(&sum, one));
    // A shadow or an edge is not worth making everything smaller.
    let more = Area { x: window.place.x - 2.0, y: window.place.y - 2.0, wide: window.place.wide + 4.0, high: window.place.high + 4.0 };
    let reach = if windows::near(&union(&more, &reach), &more) { window.place } else { reach };
    within(&reach, display)
}

/// The filter that shows one program on a display, and the numbers of those
/// that it leaves out.
fn alone(content: &Any<Retained<SCShareableContent>>, display: u32, pid: i32) -> Option<(Any<Retained<SCContentFilter>>, HashSet<i32>)> {
    // SAFETY: plain calls on objects that are alive.
    unsafe {
        let displays: Vec<Retained<SCDisplay>> = content.0.displays().to_vec();
        let display = displays.iter().find(|one| one.displayID() == display)?;
        let others: Vec<Retained<SCRunningApplication>> =
            content.0.applications().to_vec().into_iter().filter(|program| program.processID() != pid).collect();
        let numbers = others.iter().map(|program| program.processID()).collect();
        let others = NSArray::from_retained_slice(&others);
        let filter = SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
            SCContentFilter::alloc(),
            display,
            &others,
            &NSArray::new(),
        );
        Some((Any(filter), numbers))
    }
}

pub async fn look(phone: String, id: u32, room: Option<(f64, f64)>, ask: DeskAsk, take: Take, ended: Arc<Notify>) -> Result<View, Blind> {
    if !eyes::may_see() {
        return Err(Why::MayNotSee.into());
    }
    let since = Instant::now();
    let shaped = tokio::task::spawn_blocking(move || {
        // It may be on the display that the phone had of its own until now.
        if full::has(&phone) {
            fit::restore(&phone);
        }
        fit::fit(&phone, id, room)
    });
    let (mut pane, wish) = shaped.await.ok().flatten().ok_or(Blind::Gone)?;
    let has_shape = since.elapsed();
    // To begin takes a while: meanwhile the window comes to rest.
    let mut resting = tokio::task::spawn_blocking(move || fit::rests(id, wish));
    let mut rested = None;
    if !fit::is_seen(&pane.place) {
        rested = Some((&mut resting).await.ok().flatten().ok_or(Blind::Gone)?);
    }
    pane = rested.clone().unwrap_or(pane);
    let content = content(true).await.ok_or(Why::MayNotSee)?;
    let is_listed = since.elapsed();
    let (display, bounds) = fit::display(&pane.place);
    let (filter, left_out) = alone(&content, display, pane.pid).ok_or(Why::NoDisplay)?;
    let scale = f64::from(pixels(display).0) / bounds.wide.max(1.0);
    let sized = |pane: &Pane| fitted(((pane.place.wide * scale) as u32, (pane.place.high * scale) as u32), ask.longest);
    let (mut area, spots) = (reach(&pane, &windows::above(id), &bounds), Arc::new(Spots::default()));
    if !fit::is_seen(&area) {
        return Err(Blind::Gone);
    }
    spots.push(area, &pane.place);
    let mut asked = Asked { size: sized(&pane), fps: ask.fps, display: bounds };
    let gate = Arc::new(Gate::new(take, spots.clone()));
    let through: Take = {
        let gate = gate.clone();
        Arc::new(move |image, part, moved| gate.takes(image, part, moved))
    };
    let (recorded, started) = eyes::stream(&filter.0, &asked.config(&area), through, Some(spots.clone()), ended)?;
    if !matches!(started.await, Ok(true)) {
        return Err(Why::Failed.into());
    }
    let has_begun = since.elapsed();
    let now = match rested {
        Some(pane) => pane,
        None => resting.await.ok().flatten().ok_or(Blind::Gone)?,
    };
    let mut is_same = true;
    // If it went to another display, that is found out in a moment.
    if fit::display(&now.place).0 == display {
        let (then, was) = (std::mem::replace(&mut area, reach(&now, &windows::above(id), &bounds)), pane.place);
        (asked.size, pane) = (sized(&now), now);
        is_same = windows::near(&then, &area) && windows::near(&was, &pane.place);
        if !is_same {
            spots.moved(&pane.place);
            spots.push(area, &pane.place);
        }
    }
    gate.opens(asked.size, part(&area, &pane.place), is_same);
    if !is_same && !asked.changes(&recorded.stream, &area).await {
        return Err(Why::Failed.into());
    }
    log::debug!(
        "stage: in shape after {has_shape:?}, listed after {is_listed:?}, begun after {has_begun:?}, rested after {:?}, as it was: {is_same}",
        since.elapsed()
    );
    let (tell, news) = mpsc::unbounded_channel();
    let (stay, stop) = channel::<()>();
    let mut watch = Watch {
        id,
        pid: pane.pid,
        display,
        points: (pane.place.wide, pane.place.high),
        place: pane.place,
        area,
        asked,
        stream: recorded.stream.clone(),
        spots,
        left_out: Arc::new(Mutex::new(left_out)),
        busy: Arc::default(),
        lists: Arc::default(),
        tell,
        handle: Handle::current(),
        there: HashSet::new(),
        over: HashSet::new(),
        sized: None,
        gone: None,
    };
    // Those without a window on the screen may open one.
    watch.list(false, Vec::new());
    std::thread::Builder::new()
        .name("comet.window".into())
        .spawn(move || {
            watch.begin();
            while let Err(RecvTimeoutError::Timeout) = stop.recv_timeout(PACE) {
                if !watch.look() {
                    return;
                }
            }
        })
        .map_err(|_| Why::Failed)?;
    Ok(View {
        size: asked.size,
        points: (pane.place.wide, pane.place.high),
        display,
        displays: eyes::displays(&content),
        window: Some(windows::window(&pane)),
        news: Some(news),
        held: Box::new(Held { _recorded: recorded, _stay: stay }),
    })
}

struct Held {
    _recorded: eyes::Held,
    /// The window is looked after until this is gone.
    _stay: Sender<()>,
}

/// What stays the same however the window changes.
#[derive(Clone, Copy)]
struct Asked {
    size: (u32, u32),
    fps: u32,
    display: Area,
}

impl Asked {
    fn config(&self, area: &Area) -> Retained<SCStreamConfiguration> {
        let config = eyes::config(self.size, self.fps);
        // SAFETY: plain values. It counts from the corner of the display.
        unsafe {
            config.setSourceRect(CGRect::new(
                CGPoint::new(area.x - self.display.x, area.y - self.display.y),
                CGSize::new(area.wide, area.high),
            ));
            config.setIgnoreShadowsDisplay(true);
        }
        config
    }

    /// Has another part of the display be recorded, or in another size. False
    /// if that cannot be.
    async fn changes(&self, stream: &Any<Retained<SCStream>>, area: &Area) -> bool {
        let changed = {
            let (send, changed) = eyes::once();
            let done = RcBlock::new(move |error: *mut NSError| {
                // SAFETY: an error or null.
                if let Some(error) = unsafe { error.as_ref() } {
                    log::warn!("stage: {error}");
                }
                send(error.is_null());
            });
            // SAFETY: plain calls on objects that are alive.
            unsafe { stream.0.updateConfiguration_completionHandler(&self.config(area), Some(&done)) };
            changed
        };
        changed.await == Ok(true)
    }
}

struct Watch {
    id: u32,
    pid: i32,
    display: u32,
    /// The size that the pictures were made for.
    points: (f64, f64),
    place: Area,
    area: Area,
    asked: Asked,
    stream: Arc<Any<Retained<SCStream>>>,
    spots: Arc<Spots>,
    /// Programs that are not in the picture.
    left_out: Arc<Mutex<HashSet<i32>>>,
    /// The stream is being changed, or programs are being listed.
    busy: Arc<AtomicBool>,
    lists: Arc<AtomicBool>,
    tell: mpsc::UnboundedSender<News>,
    handle: Handle,
    /// Windows of the same program that were there at the start.
    there: HashSet<u32>,
    /// Those of them that lie over this one, and are not new.
    over: HashSet<u32>,
    /// Another size, and since when.
    sized: Option<(Area, Instant)>,
    gone: Option<Instant>,
}

impl Watch {
    fn begin(&mut self) {
        self.there.extend(windows::on_screen().iter().filter(|pane| pane.pid == self.pid).map(|pane| pane.id));
        self.over.extend(windows::above(self.id).iter().filter(|pane| pane.pid == self.pid).map(|pane| pane.id));
    }

    /// Once around. False when there is nothing left to look after.
    fn look(&mut self) -> bool {
        let mut above = windows::above(self.id);
        let Some(window) = above.iter().position(|pane| pane.id == self.id).map(|n| above.remove(n)).filter(|pane| pane.on_screen) else {
            return self.is_gone();
        };
        self.gone = None;
        if let Some((id, fit)) = self.other(&window, &above) {
            let _ = self.tell.send(News::Instead { id, fit });
            return false;
        }
        if (window.place.x, window.place.y) != (self.place.x, self.place.y) {
            if fit::display(&window.place).0 != self.display {
                let _ = self.tell.send(News::Again);
                return false;
            }
            let _ = self.tell.send(News::Moved(window.place));
        }
        self.place = window.place;
        fit::asks(self.id, &window.place, &self.asked.display);
        if self.has_new_size(&window.place) {
            fit::changed(self.id, &window.place);
            let _ = self.tell.send(News::Again);
            return false;
        }
        let area = reach(&window, &above, &self.asked.display);
        if area != self.area && fit::is_seen(&area) && !self.busy.swap(true, Ordering::AcqRel) {
            self.area = area;
            self.aim(&window.place);
        }
        self.leave_out(&above);
        true
    }

    fn is_gone(&mut self) -> bool {
        let since = *self.gone.get_or_insert_with(Instant::now);
        // What closes itself to open another is followed.
        let new = |pane: &Pane| pane.pid == self.pid && pane.is_window() && !self.there.contains(&pane.id);
        if let Some(next) = windows::on_screen().iter().find(|pane| new(pane)) {
            let _ = self.tell.send(News::Instead { id: next.id, fit: is_standard(next) });
            return false;
        }
        if since.elapsed() < GONE {
            return true;
        }
        let _ = self.tell.send(News::Gone);
        false
    }

    /// Another window of the same program that came to the front, and
    /// whether it is one that may have the shape of the phone.
    fn other(&mut self, window: &Pane, above: &[Pane]) -> Option<(u32, bool)> {
        // One that was behind it since is new when it comes to the front.
        self.over.retain(|id| above.iter().any(|pane| pane.id == *id));
        for pane in above.iter().filter(|pane| pane.pid == self.pid && pane.is_window()) {
            if !self.over.insert(pane.id) {
                continue;
            }
            if is_standard(pane) {
                return Some((pane.id, true));
            }
            if !touches(&window.place, &pane.place) {
                return Some((pane.id, false));
            }
        }
        None
    }

    fn has_new_size(&mut self, place: &Area) -> bool {
        if (place.wide - self.points.0).abs() < 0.6 && (place.high - self.points.1).abs() < 0.6 {
            self.sized = None;
            return false;
        }
        match &self.sized {
            Some((last, since)) if (last.wide, last.high) == (place.wide, place.high) => since.elapsed() >= STAYS,
            _ => {
                self.sized = Some((*place, Instant::now()));
                false
            }
        }
    }

    /// Records another part of the display.
    fn aim(&self, window: &Area) {
        self.spots.push(self.area, window);
        let config = self.asked.config(&self.area);
        let busy = self.busy.clone();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: an error or null.
            if let Some(error) = unsafe { error.as_ref() } {
                log::warn!("stage: {error}");
            }
            busy.store(false, Ordering::Release);
        });
        // SAFETY: plain calls on objects that are alive.
        unsafe { self.stream.0.updateConfiguration_completionHandler(&config, Some(&done)) };
    }

    /// A program that was started since is not to be seen either.
    fn leave_out(&self, above: &[Pane]) {
        let new: Vec<i32> = {
            let left_out = self.left_out.lock().unwrap();
            let new = |pane: &&Pane| pane.pid != self.pid && !left_out.contains(&pane.pid) && fit::shared(&pane.place, &self.area) > 0.0;
            above.iter().filter(new).map(|pane| pane.pid).collect()
        };
        if !new.is_empty() {
            self.list(true, new);
        }
    }

    /// Lists the programs anew, because of some.
    fn list(&self, on_screen: bool, new: Vec<i32>) {
        if self.lists.swap(true, Ordering::AcqRel) {
            return;
        }
        let (stream, left_out, lists) = (self.stream.clone(), self.left_out.clone(), self.lists.clone());
        let (display, pid) = (self.display, self.pid);
        self.handle.spawn(async move {
            if let Some((filter, numbers)) = content(on_screen).await.and_then(|content| alone(&content, display, pid)) {
                // SAFETY: plain calls on objects that are alive.
                unsafe { stream.0.updateContentFilter_completionHandler(&filter.0, None) };
                // What cannot be left out is not tried again and again.
                left_out.lock().unwrap().extend(numbers.into_iter().chain(new));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            lists.store(false, Ordering::Release);
        });
    }
}

/// Whether a person would call it a window of its own, and not a question or
/// a panel of another.
pub fn is_standard(pane: &Pane) -> bool {
    windows::element(pane).and_then(|window| window.text("AXSubrole")).is_some_and(|kind| kind == "AXStandardWindow")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: Area = Area { x: 0.0, y: 0.0, wide: 1920.0, high: 1080.0 };

    fn pane(id: u32, pid: i32, x: f64, y: f64, wide: f64, high: f64) -> Pane {
        Pane { id, pid, layer: 0, alpha: 1.0, place: Area { x, y, wide, high }, title: String::new(), on_screen: true }
    }

    #[test]
    fn what_hangs_on_a_window_is_seen_too() {
        let window = pane(1, 7, 1420.0, 30.0, 500.0, 851.0);
        let reach = |above: &[Pane]| reach(&window, above, &DISPLAY);
        assert_eq!(reach(&[]), window.place);
        // A menu inside, a pane of glass, one of another program, a panel at
        // the other side of the display.
        let others = [
            pane(2, 7, 1500.0, 100.0, 200.0, 300.0),
            pane(3, 7, 0.0, 0.0, 1920.0, 1080.0),
            pane(4, 8, 1300.0, 100.0, 300.0, 300.0),
            pane(5, 7, 100.0, 100.0, 300.0, 300.0),
        ];
        assert_eq!(reach(&others), window.place);
        // A menu that sticks out, and what opened from it, whichever is said
        // first; below the display is nothing.
        let menus = [pane(6, 7, 1000.0, 400.0, 220.0, 300.0), pane(7, 7, 1222.0, 380.0, 220.0, 800.0)];
        assert_eq!(reach(&menus), Area { x: 1000.0, y: 30.0, wide: 920.0, high: 1050.0 });
        assert_eq!(reach(&[pane(8, 7, 1419.0, 29.0, 502.0, 853.0)]), window.place);
    }

    fn picture(wide: usize, high: usize) -> Image {
        let mut made = std::ptr::null_mut();
        // SAFETY: a plain buffer, and room for where it is.
        unsafe {
            let format = objc2_core_video::kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
            assert_eq!(objc2_core_video::CVPixelBufferCreate(None, wide, high, format, None, std::ptr::NonNull::from(&mut made)), 0);
            Image(objc2_core_foundation::CFRetained::from_raw(std::ptr::NonNull::new(made).expect("a picture")))
        }
    }

    #[test]
    fn nobody_sees_a_window_on_its_way() {
        let seen: Arc<Mutex<Vec<(usize, f32)>>> = Arc::default();
        let gate = || {
            let (seen, spots) = (seen.clone(), Arc::new(Spots::default()));
            let take: Take = Arc::new(move |image, part, moved| {
                assert!(part.is_some());
                seen.lock().unwrap().push((CVPixelBufferGetWidth(&image.0), moved));
            });
            Gate::new(take, spots)
        };
        let took = || std::mem::take(&mut *seen.lock().unwrap());
        let shows = |x: f32, wide: f32| Part { x, y: 0.0, wide, high: 80.0, dots: 2.0 };

        // It stays as it was: the last one before that is what there is.
        let one = gate();
        one.takes(picture(100, 160), Some(shows(0.0, 50.0)), 1.0);
        one.takes(picture(100, 160), Some(shows(0.0, 50.0)), 0.2);
        assert_eq!(took(), []);
        assert!(one.spots.every.load(Ordering::Acquire));
        one.opens((100, 160), shows(0.0, 50.0), true);
        assert_eq!(took(), [(100, 1.0)]);
        assert!(!one.spots.every.load(Ordering::Acquire));
        one.takes(picture(100, 160), Some(shows(-20.0, 70.0)), 0.3);
        assert_eq!(took(), [(100, 0.3)], "a menu opens");

        // It got another size, and then it is recorded where it was before.
        let one = gate();
        one.takes(picture(100, 160), Some(shows(0.0, 50.0)), 1.0);
        one.opens((60, 160), shows(0.0, 30.0), false);
        one.takes(picture(100, 160), Some(shows(0.0, 50.0)), 0.5);
        one.takes(picture(60, 160), Some(shows(-40.0, 30.0)), 0.5);
        assert_eq!(took(), []);
        one.takes(picture(60, 160), Some(shows(0.0, 30.0)), 0.0);
        assert_eq!(took(), [(60, 1.0)]);
    }

    #[test]
    fn a_picture_shows_what_was_asked_for_when_it_was_taken() {
        let spots = Spots::default();
        assert_eq!(spots.of(None, None, (1000, 1702)), None);
        let window = Area { x: 1420.0, y: 30.0, wide: 500.0, high: 851.0 };
        spots.push(window, &window);
        let more = Area { x: 1220.0, wide: 700.0, ..window };
        spots.push(more, &window);
        let part = |shows, lies| spots.of(shows, lies, (1000, 1702)).unwrap();
        assert_eq!(part(Some(window), Some(1000.0)), Part { x: 0.0, y: 0.0, wide: 500.0, high: 851.0, dots: 2.0 });
        assert_eq!(part(Some(more), Some(1000.0)), Part { x: -200.0, y: 0.0, wide: 700.0, high: 851.0, dots: 1000.0 / 700.0 });
        // One that says nothing is as new as it can be, and as big.
        assert_eq!(part(None, None), part(Some(more), Some(1000.0)));
    }
}
