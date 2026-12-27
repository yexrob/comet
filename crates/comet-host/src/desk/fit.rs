//! Brings a window to the front, and gives it the shape of the phone for as
//! long as that looks at it. Then it is again as it was.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::{Duration, Instant},
};

use comet_link::wire::Area;
use objc2_app_kit::NSApplicationActivationOptions;
use objc2_core_graphics::{CGDisplayBounds, CGGetActiveDisplayList, CGMainDisplayID};

use super::{
    ax::Element,
    errand, full,
    windows::{self, Pane},
};

/// A phone that was cut off may be back in a moment, and finds its windows as
/// they were.
const BACK: Duration = Duration::from_secs(20);
const EDGE: f64 = 24.0;
/// Whoever changes a window by more than this wants it that way.
const SAME: f64 = 8.0;
/// A program that puts all windows in order may do so to this one, a moment
/// after it got its shape.
const ORDER: Duration = Duration::from_secs(2);
/// It gets to one that was just opened within this.
const NEW: Duration = Duration::from_secs(6);
/// So long macOS takes to have a window no longer fill the screen.
const FILLS: Duration = Duration::from_millis(900);
/// A program that did not answer may do so a moment later.
const AGAIN: Duration = Duration::from_millis(400);
/// So long a window takes at most into the Dock, or out of it.
const DOCK: Duration = Duration::from_millis(1500);
/// What a program that puts windows in order has not moved for so long is where
/// it wants it.
const STILL: Duration = Duration::from_millis(350);
/// It gets to a new one within this.
const ORDERS: Duration = Duration::from_millis(2500);
/// One that is asked to fill a display does so within this, also if another
/// one is just on its way.
const COMES: Duration = Duration::from_millis(2000);
/// So long it is given to begin, before it is asked again.
const BEGINS: Duration = Duration::from_millis(150);
/// It is back when it stood still for so long: at the end of its way macOS
/// may put it somewhere else once more.
const RESTS: Duration = Duration::from_millis(450);
const LEAVES: Duration = Duration::from_millis(2500);
/// A program takes a new size within this.
const SHRINKS: Duration = Duration::from_millis(250);
/// It says something to a new shape within this.
const ANSWERS: Duration = Duration::from_millis(550);
/// A window that stood still for so long has arrived, and this is how long
/// that is waited for at most.
const STANDS: Duration = Duration::from_millis(110);
const WAITS: Duration = Duration::from_millis(1800);
/// How often a window that it took back is brought again.
const TRIES: u8 = 3;

/// A window that was given another shape.
pub struct Shaped {
    phone: String,
    id: u32,
    was: Area,
    given: Area,
    room: (f64, f64),
    /// What it was asked to be.
    size: (f64, f64),
    at: Instant,
    /// It is on the phone's own display, and has to leave that in any case.
    /// `Some(true)` if it filled the screen before.
    own: Option<bool>,
    /// It went there by way of the Dock: another program puts it in order.
    kept: bool,
    /// How often that one took it back.
    tries: u8,
    /// Another program had a say in its shape here, and has one again when it
    /// goes back.
    minded: bool,
    /// Where it is now, and since when.
    still: Option<(Area, Instant)>,
    /// The other one was asked for the size too.
    asked: bool,
    /// It fills the phone's own display. This is what to ask then: a program
    /// tells only of the one that is in front there.
    fills: Option<Element>,
}

/// What a window was just asked to be.
#[derive(Clone, Copy)]
pub struct Wish {
    /// Where that left it.
    given: Area,
    size: (f64, f64),
    /// It is this phone's for now, and not only back as it was.
    shaped: bool,
}

/// Whether there is a program here that puts all windows in order, and takes
/// those back that are moved to another display. It is known once a window
/// was.
static KEEPER: Mutex<Option<bool>> = Mutex::new(None);

pub fn keeper() -> Option<bool> {
    *KEEPER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Default)]
struct All {
    shaped: Vec<Shaped>,
    /// How often each phone looked at something.
    looks: HashMap<String, u64>,
}

static ALL: Mutex<Option<All>> = Mutex::new(None);

/// Windows are given their places by one at a time.
pub fn moves() -> MutexGuard<'static, ()> {
    static MOVES: Mutex<()> = Mutex::new(());
    MOVES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn all<T>(what: impl FnOnce(&mut All) -> T) -> T {
    // Whoever panicked here left nothing half done that matters.
    what(ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_or_insert_default())
}

/// So much of one is on the other, in square points.
pub fn shared(a: &Area, b: &Area) -> f64 {
    let wide = (a.x + a.wide).min(b.x + b.wide) - a.x.max(b.x);
    let high = (a.y + a.high).min(b.y + b.high) - a.y.max(b.y);
    wide.max(0.0) * high.max(0.0)
}

fn place(display: u32) -> Area {
    let bounds = CGDisplayBounds(display);
    Area { x: bounds.origin.x, y: bounds.origin.y, wide: bounds.size.width, high: bounds.size.height }
}

/// The display that most of this is on, if it is on one.
fn on(of: &Area) -> Option<(u32, Area)> {
    let (mut ids, mut count) = ([0_u32; 32], 0);
    // SAFETY: room for as many as said.
    unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    let all = ids[..(count as usize).min(ids.len())].iter().map(|id| (*id, place(*id)));
    all.max_by(|(_, a), (_, b)| shared(of, a).total_cmp(&shared(of, b))).filter(|(_, area)| shared(of, area) > 0.0)
}

/// The display that most of this is on, and its place on the desktop.
pub fn display(of: &Area) -> (u32, Area) {
    on(of).unwrap_or_else(|| {
        let main = CGMainDisplayID();
        (main, place(main))
    })
}

/// Of a window that some program put aside there is only an edge left on the
/// display. That is nothing to look at.
pub fn is_seen(of: &Area) -> bool {
    let (_, display) = display(of);
    let wide = (of.x + of.wide).min(display.x + display.wide) - of.x.max(display.x);
    let high = (of.y + of.high).min(display.y + display.high) - of.y.max(display.y);
    wide >= EDGE && high >= EDGE
}

/// Whether it is on a display, and that is another one than this.
pub fn elsewhere(of: &Area, display: u32) -> bool {
    on(of).is_some_and(|(id, _)| id != display)
}

/// The one that was made to fill a phone's display.
fn filling(id: u32) -> Option<Element> {
    all(|all| all.shaped.iter().find(|one| one.id == id)?.fills.clone())
}

/// Whether it was made to do that, whatever became of it.
pub fn fills_one(id: u32) -> bool {
    filling(id).is_some()
}

/// Whether it was made to fill a phone's display, and does so still, or may.
pub fn is_full(id: u32) -> bool {
    filling(id).is_some_and(|window| window.flag("AXFullScreen").unwrap_or_else(|| !window.is_gone()))
}

/// Whether what is done at its place, or typed, gets to this window.
fn is_front(pane: &Pane) -> bool {
    let covers = |other: &Pane| other.layer == 0 && other.pid != pane.pid && other.alpha > 0.0 && shared(&other.place, &pane.place) > 1.0;
    pane.on_screen && windows::front() == Some(pane.pid) && !windows::above(pane.id).iter().any(covers)
}

/// Makes sure of that. Blocks until it is so, but not for long.
pub fn front(id: u32) {
    // One that does not want to is not asked at every touch.
    static ASKED: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
    let Some(pane) = windows::pane(id) else { return };
    if is_front(&pane) || ASKED.lock().unwrap().is_some_and(|(asked, at)| asked == id && at.elapsed() < Duration::from_secs(2)) {
        return;
    }
    raise(id);
    *ASKED.lock().unwrap() = Some((id, Instant::now()));
}

pub fn raise(id: u32) -> Option<Pane> {
    let since = Instant::now();
    let pane = windows::pane(id)?;
    let program = Element::program(pane.pid);
    if let Some(program) = program.as_ref().filter(|program| program.flag("AXHidden") == Some(true)) {
        program.put("AXHidden", false);
    }
    if let Some(window) = filling(id).or_else(|| windows::element(&pane)) {
        if window.flag("AXMinimized") == Some(true) {
            window.put("AXMinimized", false);
        }
        window.put("AXMain", true);
        window.does("AXRaise");
    }
    if let Some(program) = program {
        program.put("AXFrontmost", true);
    }
    let fronts = |most: u64| {
        let until = Instant::now() + Duration::from_millis(most);
        loop {
            if windows::pane(id).is_none_or(|pane| is_front(&pane)) {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            sleep(Duration::from_millis(10));
        }
    };
    // Only if that was not enough: macOS takes a second to answer this for a
    // program that is in front already.
    if !fronts(100)
        && let Some(program) = windows::running(pane.pid)
    {
        program.activateWithOptions(NSApplicationActivationOptions(0));
        fronts(200);
    }
    log::debug!("fit: {id} raised after {:?}", since.elapsed());
    windows::pane(id)
}

/// Waits until it stands still.
fn settled(id: u32, most: Duration) -> Option<Pane> {
    let until = Instant::now() + most;
    let (mut last, mut same) = (windows::pane(id)?, 0);
    while same < 4 && Instant::now() < until {
        sleep(Duration::from_millis(14));
        let now = windows::pane(id)?;
        same = if windows::near(&now.place, &last.place) { same + 1 } else { 0 };
        last = now;
    }
    Some(last)
}

/// Gives a window this size where it stands: whoever puts windows in order
/// puts one back that is moved, but takes over a new size. It is only moved
/// if it would grow no further than to the edge of the display, or to the
/// Dock.
fn resizes(window: &Element, from: &Area, (wide, high): (f64, f64)) -> Option<Area> {
    let (_, display) = display(from);
    let x = from.x.min(display.x + display.wide - wide).max(display.x);
    let y = from.y.min(display.y + display.high - high).max(display.y);
    if (x - from.x).abs() + (y - from.y).abs() > 1.0 {
        window.move_to(x, y);
    }
    window.resize(wide, high);
    let place = window.place()?;
    // There is room above it, which is worth a move if it is not a little.
    if place.high > high - 2.0 * EDGE || y < display.y + EDGE {
        return Some(place);
    }
    window.move_to(place.x, display.y);
    window.resize(wide, high);
    let higher = window.place()?;
    if higher.high < place.high + 1.0 {
        window.move_to(place.x, place.y);
    }
    window.place()
}

/// Brings it to the front, in this shape or in its own, and says what it was
/// asked to be if that is new: see [`rests`]. Nothing when there is no such
/// window.
pub fn fit(phone: &str, id: u32, room: Option<(f64, f64)>) -> Option<(Pane, Option<Wish>)> {
    let _moves = moves();
    begins(phone);
    raise(id)?;
    let pane = settled(id, Duration::from_millis(400))?;
    let Some(room) = room else {
        let mine = all(|all| all.shaped.extract_if(.., |one| one.id == id && one.phone == phone).next());
        return match mine {
            Some(mut mine) => {
                put_back(&mut mine);
                let (pane, size) = (windows::pane(id)?, (mine.was.wide, mine.was.high));
                let wish = Wish { given: pane.place, size, shaped: false };
                // If not, somebody else changed it.
                let is_back = (pane.place.wide - size.0).abs() < SAME;
                Some((pane, is_back.then_some(wish)))
            }
            None => Some((pane, None)),
        };
    };
    let known = all(|all| {
        let one = all.shaped.iter().find(|one| one.id == id)?;
        let lost = (one.size.0 - pane.place.wide).abs() > SAME && one.at.elapsed() < NEW && one.own.is_none();
        Some((one.was, one.room == room, lost.then_some(one.tries)))
    });
    let (was, tries) = match known {
        // It was just opened, and whoever puts windows in order got to it only
        // now. That is where it is to go back to then.
        Some((_, true, Some(tries))) if tries < TRIES => (pane.place, tries + 1),
        Some((_, true, _)) => return Some((pane, None)),
        Some((was, false, _)) => (was, 0),
        None => (pane.place, 0),
    };
    let Some(window) = windows::element(&pane) else { return Some((pane, None)) };
    if window.flag("AXFullScreen") == Some(true) || !window.may_set("AXSize") {
        return Some((pane, None));
    }
    let (wide, high) = (room.0.clamp(200.0, 4000.0), room.1.clamp(200.0, 4000.0));
    let _at_once = Element::at_once(pane.pid);
    let mut size = (wide, high);
    let mut given = resizes(&window, &pane.place, size)?;
    // One that does not get so narrow is wider, and as much higher.
    if given.wide > wide + 1.0 {
        size = (given.wide, high * given.wide / wide);
        given = resizes(&window, &given, size)?;
    }
    let one = Shaped {
        phone: phone.to_owned(),
        id,
        was,
        given,
        room,
        size,
        at: Instant::now(),
        own: None,
        kept: false,
        tries,
        minded: false,
        still: None,
        asked: false,
        fills: None,
    };
    all(|all| {
        all.shaped.retain(|one| one.id != id);
        all.shaped.push(one);
    });
    Some((Pane { place: given, ..pane }, Some(Wish { given, size, shaped: true })))
}

/// Waits until it rests. A program that puts windows in order has its say to
/// a new shape a moment later; and if it was just about to bring this one to
/// the front, the shape is gone then and has to be asked for again. Blocks for
/// up to two seconds; nothing when there is no such window.
pub fn rests(id: u32, wish: Option<Wish>) -> Option<Pane> {
    let begun = Instant::now();
    let (mut wish, mut pane, mut minded, mut tries) = (wish, windows::pane(id)?, false, 0);
    let (mut asked, mut since) = (begun, begun);
    // Where somebody else wants it, if that is not only another place.
    let mut theirs = None;
    while begun.elapsed() < WAITS {
        sleep(Duration::from_millis(15));
        let now = windows::pane(id)?;
        if !windows::near(&now.place, &pane.place) {
            since = Instant::now();
        }
        pane = now;
        if since.elapsed() < STANDS || !is_seen(&pane.place) {
            continue;
        }
        let Some(wish) = &mut wish else { break };
        if windows::near(&pane.place, &wish.given) {
            if asked.elapsed() < ANSWERS {
                continue;
            }
            break;
        }
        minded = true;
        if (pane.place.wide - wish.size.0).abs() < SAME || tries == TRIES {
            break;
        }
        tries += 1;
        theirs = Some(pane.place);
        let Some(window) = windows::element(&pane) else { break };
        let _at_once = Element::at_once(pane.pid);
        wish.given = resizes(&window, &pane.place, wish.size).unwrap_or(pane.place);
        (asked, since) = (Instant::now(), Instant::now());
    }
    if let Some(wish) = wish.filter(|wish| wish.shaped) {
        // A menu that opens near the right edge of a display opens to the
        // left: there it does not stick out of the window.
        let (_, display) = display(&pane.place);
        let x = display.x + display.wide - pane.place.wide;
        if !minded
            && (x - pane.place.x).abs() > 1.0
            && let Some(window) = windows::element(&pane)
        {
            let _at_once = Element::at_once(pane.pid);
            window.move_to(x, pane.place.y);
            pane.place = window.place().unwrap_or(pane.place);
        }
        all(|all| {
            if let Some(one) = all.shaped.iter_mut().find(|one| one.id == id && one.own.is_none()) {
                (one.given, one.minded, one.asked) = (pane.place, minded, minded);
                one.was = theirs.unwrap_or(one.was);
            }
        });
        let (took, place, size) = (begun.elapsed(), pane.place, wish.size);
        log::debug!("fit: {id} rests after {took:?}, minded: {minded}, asked again {tries} times, {place:?} for {size:?}");
    }
    Some(pane)
}

/// Waits until it is to be seen, or no more.
fn shows(id: u32, shown: bool) -> bool {
    let until = Instant::now() + DOCK;
    while windows::pane(id).is_some_and(|pane| pane.on_screen) != shown {
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(15));
    }
    true
}

/// Moves it while it is in the Dock. Whoever puts all windows in order would
/// take back one that is only moved to another display; but one that comes out
/// of the Dock is a new one, and belongs where it comes out.
fn by_dock(id: u32, window: &Element, to: &Area) -> bool {
    if !window.may_set("AXMinimized") {
        return false;
    }
    let since = Instant::now();
    window.put("AXMinimized", true);
    let is_in = shows(id, false);
    let took = since.elapsed();
    // Not before it is there: whoever has windows in order looks once.
    let until = Instant::now() + DOCK;
    loop {
        window.move_to(to.x, to.y);
        if window.place().is_some_and(|place| (place.x - to.x).abs() + (place.y - to.y).abs() < SAME) || Instant::now() > until {
            break;
        }
        sleep(Duration::from_millis(50));
    }
    window.resize(to.wide, to.high);
    window.put("AXMinimized", false);
    let is_out = shows(id, true);
    log::debug!("fit: {id} into the Dock: {is_in} after {took:?}, and out: {is_out} after {:?}", since.elapsed());
    is_in && is_out
}

/// Whether it gets as narrow as this, as far as that can be told: where
/// somebody else gives it its size back at once, it may. It keeps the place
/// and the size it has.
fn shrinks(window: &Element, to: &Area) -> bool {
    let Some(was) = window.place() else { return false };
    if was.wide <= to.wide + 1.0 {
        return true;
    }
    let since = Instant::now();
    // One that sticks out on the left, as those do that somebody put aside,
    // gets no narrower than what keeps an edge of it to be seen.
    let edge = display(&was).1.x;
    let (mut least, mut asks) = (was.wide, 0);
    while least > to.wide + 1.0 && since.elapsed() < SHRINKS {
        // Between two asks it is looked at a few times.
        if asks % 5 == 0 {
            if was.x < edge {
                window.move_to(edge, was.y);
            }
            window.resize(to.wide, to.high);
        }
        asks += 1;
        least = window.place().map_or(least, |place| place.wide.min(least));
        sleep(Duration::from_millis(15));
    }
    window.resize(was.wide, was.high);
    if was.x < edge {
        window.move_to(was.x, was.y);
    }
    log::debug!("fit: asked for {}, it went from {} to {least} in {:?}", to.wide, was.wide, since.elapsed());
    least <= to.wide + 1.0 || least > was.wide - 1.0
}

/// Has it fill this display. Nobody who puts windows in order takes one back
/// that does. It has to be the front one of its program, and as long as
/// another one is on its way it does not even begin: so it is asked again.
/// One that does not get so narrow would be black there.
fn fills(id: u32, window: &Element, display: &Area) -> bool {
    if !windows::apart() || !window.may_set("AXFullScreen") || !shrinks(window, display) {
        log::debug!("fit: {id} is not one to fill the display");
        return false;
    }
    let since = Instant::now();
    let is_on = || window.place().is_some_and(|place| shared(&place, display) > 1.0);
    let is_full = || window.flag("AXFullScreen") == Some(true);
    let is_narrow = || window.place().is_some_and(|place| place.wide <= display.wide + 1.0);
    raise(id);
    let mut tries = 0;
    while since.elapsed() < COMES {
        tries += 1;
        // Another display is not this one.
        let other = is_full() && !is_on();
        if !other && !is_on() {
            window.move_to(display.x, display.y);
        }
        window.put("AXFullScreen", !other);
        if within(BEGINS, || is_full() && is_on()) {
            log::debug!("fit: {id} fills the display after {:?}, {tries} tries", since.elapsed());
            if within(SHRINKS, is_narrow) {
                return true;
            }
            break;
        }
    }
    log::info!("fit: a window does not fill the display");
    // It takes no other orders before, and this one only when it has arrived.
    let since = Instant::now();
    while is_full() && since.elapsed() < COMES {
        window.put("AXFullScreen", false);
        within(2 * BEGINS, || !is_full());
    }
    sleep(FILLS);
    false
}

fn within(most: Duration, is: impl Fn() -> bool) -> bool {
    let until = Instant::now() + most;
    while !is() {
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(15));
    }
    true
}

/// Has it fill that no more, and be where it was. Whoever puts windows in
/// order does so with this one too, and has the last word. False if it is not
/// done.
fn empties(one: &Shaped, window: &Element) -> bool {
    let since = Instant::now();
    let (mut asked, mut good): (Option<Instant>, Option<Instant>) = (None, None);
    while since.elapsed() < LEAVES {
        match window.flag("AXFullScreen") {
            None if window.is_gone() => return true,
            None => {}
            Some(true) => {
                good = None;
                if asked.is_none_or(|asked| asked.elapsed() > 2 * BEGINS) {
                    window.put("AXFullScreen", false);
                    asked = Some(Instant::now());
                }
            }
            Some(false) => {
                let place = window.place().unwrap_or(one.given);
                if windows::near(&place, &one.was) || shared(&place, &one.given) < 1.0 {
                    if good.get_or_insert_with(Instant::now).elapsed() > RESTS {
                        log::debug!("fit: {} is back at {place:?} after {:?}", one.id, since.elapsed());
                        if one.own == Some(true) {
                            window.put("AXFullScreen", true);
                        }
                        return true;
                    }
                } else {
                    good = None;
                    window.move_to(one.was.x, one.was.y);
                    window.resize(one.was.wide, one.was.high);
                }
            }
        }
        sleep(Duration::from_millis(30));
    }
    false
}

/// A program that is busy, perhaps with another window on its way to the Dock,
/// answers a little later.
fn answers(pane: &Pane) -> Option<Element> {
    let until = Instant::now() + DOCK;
    loop {
        let window = windows::element(pane);
        if window.is_some() || Instant::now() > until {
            return window;
        }
        sleep(Duration::from_millis(80));
    }
}

/// Whether it was brought there and a program that puts windows in order took
/// it back. Then it has to be brought another way.
pub fn is_taken(id: u32) -> bool {
    let known = keeper() == Some(true);
    let taken = all(|all| {
        let one = all.shaped.iter_mut().find(|one| one.id == id && one.tries < TRIES);
        // One that filled the display was not taken: somebody had it leave.
        let one = one.filter(|one| one.fills.is_none());
        one.filter(|one| (known && !one.kept) || one.at.elapsed() < ORDER).map(|one| one.tries += 1).is_some()
    });
    if taken && !known {
        log::info!("fit: another program here puts the windows in order");
        *KEEPER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(true);
    }
    taken
}

/// Asks once more for the size that a window was to have, if a program that
/// puts windows in order gave it another one meanwhile. What that makes of it
/// is as it is.
pub fn asks(id: u32, place: &Area, display: &Area) {
    let room = all(|all| {
        let mine = |one: &&mut Shaped| one.id == id && !one.asked && (one.kept || one.own.is_none() && one.at.elapsed() < ORDER);
        let one = all.shaped.iter_mut().find(mine)?;
        let (_, since) = one.still.take_if(|(was, _)| windows::near(was, place)).unwrap_or((*place, Instant::now()));
        one.still = Some((*place, since));
        one.asked = since.elapsed() > STILL;
        (one.asked && (one.size.0 - place.wide).abs() > SAME).then_some(one.size)
    });
    let Some((wide, high)) = room else { return };
    if let Some(pane) = windows::pane(id)
        && let Some(window) = windows::element(&pane)
    {
        let _at_once = Element::at_once(pane.pid);
        // It would grow no further than to the edge of the display.
        let most = display.x + display.wide - wide;
        if place.x > most {
            window.move_to(most, place.y);
        }
        let done = window.resize(wide, high);
        log::debug!("fit: {id} asked for {wide} by {high}: {done}, {:?}", window.place());
    }
}

/// Has a window fill the phone's own display. One that cannot is put there,
/// and sticks out at the right if it does not get so narrow.
pub fn bring(phone: &str, id: u32, spot: &Area, own: (u32, Area)) {
    let (own_id, display) = own;
    let Some(pane) = windows::pane(id) else { return };
    let known = all(|all| all.shaped.iter().find(|one| one.id == id).map(|one| (one.was, one.own, one.kept, one.tries, one.fills.clone())));
    let is_away = elsewhere(&pane.place, own_id);
    let tries = known.as_ref().map_or(0, |(_, own, _, tries, _)| if own.is_some() { *tries } else { 0 });
    let cannot = known.as_ref().is_some_and(|(_, own, .., fills)| own.is_some() && fills.is_none());
    // Its place there is not for this program to say.
    if known.as_ref().is_some_and(|(_, _, kept, ..)| *kept) && !is_away {
        return;
    }
    let filled = known.as_ref().and_then(|(.., fills)| fills.clone());
    if !is_away && filled.as_ref().is_some_and(|window| window.flag("AXFullScreen") == Some(true)) {
        return;
    }
    let Some(window) = filled.or_else(|| answers(&pane)) else { return };
    let (was, own) = match known {
        Some((was, own, ..)) => (was, own),
        None => {
            if window.flag("AXMinimized") == Some(true) {
                window.put("AXMinimized", false);
            }
            let filled = window.flag("AXFullScreen") == Some(true);
            if filled {
                window.put("AXFullScreen", false);
                sleep(FILLS);
            }
            let Some(pane) = settled(id, Duration::from_millis(400)) else { return };
            (pane.place, Some(filled))
        }
    };
    // One that could not before is not asked again.
    let filled = !cannot && fills(id, &window, &display);
    let is_away = || windows::pane(id).is_some_and(|pane| elsewhere(&pane.place, own_id));
    let kept = !filled && is_away() && keeper() == Some(true) && by_dock(id, &window, spot);
    let _at_once = (!filled && !kept).then(|| Element::at_once(pane.pid));
    if !filled && !kept {
        window.move_to(spot.x, spot.y);
        window.resize(spot.wide, spot.high);
    }
    let mut place = window.place().unwrap_or(*spot);
    if !filled && !kept && place.wide > spot.wide + 1.0 {
        let middle = display.x + (display.wide - place.wide) / 2.0;
        window.move_to(middle.max(display.x), spot.y);
        place = window.place().unwrap_or(place);
    }
    let one = Shaped {
        phone: phone.to_owned(),
        id,
        was,
        given: place,
        room: (spot.wide, spot.high),
        size: (spot.wide, spot.high),
        at: Instant::now(),
        own: own.or(Some(false)),
        kept,
        tries,
        minded: false,
        still: None,
        asked: false,
        fills: filled.then(|| window.clone()),
    };
    log::debug!("fit: {id} brought to {spot:?}, is at {:?}, fills it: {filled}, by the Dock: {kept}", one.given);
    all(|all| {
        all.shaped.retain(|one| one.id != id);
        all.shaped.push(one);
    });
}

/// It goes back to where it was.
pub fn release(id: u32) {
    if let Some(mut one) = all(|all| all.shaped.extract_if(.., |one| one.id == id).next()) {
        if put_back(&mut one) {
            sizes(&[one]);
        } else {
            // It gets another chance when the phone leaves.
            all(|all| all.shaped.push(one));
        }
    }
}

/// Somebody else has it now, or it is closed.
pub fn forget(id: u32) {
    let was = all(|all| all.shaped.extract_if(.., |one| one.id == id).next());
    // It never got there: then only its size is another one.
    if let Some(mut one) = was.filter(|one| one.fills.is_none() && !one.kept && keeper() == Some(true)) {
        put_back(&mut one);
    }
}

/// Somebody gave it another size than it got here.
pub fn changed(id: u32, place: &Area) {
    all(|all| {
        if let Some(one) = all.shaped.iter_mut().find(|one| one.id == id && one.at.elapsed() < ORDER) {
            (one.given, one.minded) = (*place, true);
        }
    });
}

/// False if the program does not answer.
fn put_back(one: &mut Shaped) -> bool {
    let Some(pane) = windows::pane(one.id) else { return true };
    if one.own.is_none() && (pane.place.wide - one.given.wide).abs() > SAME {
        // Whoever did that is not to be asked either.
        one.minded = false;
        return true;
    }
    if let Some(window) = &one.fills {
        return empties(one, window);
    }
    let Some(window) = windows::element(&pane) else { return false };
    let (_, display) = display(&one.was);
    if one.kept {
        // Whoever keeps the windows in order says where.
        by_dock(one.id, &window, &Area { x: display.x, y: display.y, ..one.was });
        return true;
    }
    let _at_once = Element::at_once(pane.pid);
    if one.minded {
        resizes(&window, &pane.place, (one.was.wide, one.was.high));
        return true;
    }
    window.move_to(one.was.x, one.was.y);
    window.resize(one.was.wide, one.was.high);
    // Beyond the edge of the display it does not grow.
    if window.place().is_none_or(|place| !windows::near(&place, &one.was)) {
        window.move_to(display.x, display.y);
        window.resize(one.was.wide, one.was.high);
        window.move_to(one.was.x, one.was.y);
    }
    if one.own == Some(true) {
        window.put("AXFullScreen", true);
    }
    true
}

/// What went back by way of the Dock gets its size when it has its place, and
/// what somebody else has a say in gets it if that was not heard.
pub fn sizes(ones: &[Shaped]) {
    let kept = || ones.iter().filter(|one| one.kept || one.minded);
    let places = || kept().map(|one| windows::pane(one.id).map(|pane| pane.place)).collect::<Vec<_>>();
    let until = Instant::now() + ORDERS;
    let (mut were, mut since) = (places(), Instant::now());
    while !were.is_empty() && since.elapsed() < 2 * STILL && Instant::now() < until {
        sleep(Duration::from_millis(30));
        let are = places();
        if are != were {
            (were, since) = (are, Instant::now());
        }
    }
    for one in kept() {
        let place = windows::pane(one.id).filter(|pane| (pane.place.wide - one.was.wide).abs() > SAME);
        if let Some(pane) = place
            && let Some(window) = answers(&pane)
        {
            let _at_once = Element::at_once(pane.pid);
            if one.kept {
                window.resize(one.was.wide, one.was.high);
            } else {
                resizes(&window, &pane.place, (one.was.wide, one.was.high));
            }
        }
        if one.own == Some(true)
            && let Some(window) = windows::pane(one.id).and_then(|pane| answers(&pane))
        {
            window.put("AXFullScreen", true);
        }
    }
}

/// A phone looks at something: what waited for it to stay away does so in
/// vain.
pub fn looks(phone: &str) -> u64 {
    all(|all| {
        let looks = all.looks.entry(phone.to_owned()).or_default();
        *looks += 1;
        *looks
    })
}

/// A phone is about to have windows here.
pub fn begins(phone: &str) {
    if errand::begins(phone) {
        // Whoever puts them in order may have been told to wait.
        *KEEPER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// Gives all windows their shape back that they had before this phone, and
/// takes the display away that it had.
pub fn restore(phone: &str) {
    let _moves = moves();
    restores(phone);
}

fn restores(phone: &str) {
    let back = returns(phone);
    full::ends(Some(phone));
    sizes(&back);
}

/// The windows leave the phone's display, or are again as they were. To be
/// called by whoever moves windows; those that did are the answer.
pub fn returns(phone: &str) -> Vec<Shaped> {
    let mut mine: Vec<_> = all(|all| all.shaped.extract_if(.., |one| one.phone == phone).collect());
    // From left to right, as they were.
    mine.sort_by(|a, b| a.was.x.total_cmp(&b.was.x));
    let mut back = Vec::new();
    for round in 0..3 {
        if round > 0 {
            sleep(AGAIN);
        }
        back.extend(mine.extract_if(.., |one| put_back(one)));
        if mine.is_empty() {
            break;
        }
    }
    back
}

/// The same for all phones, before this program ends.
pub fn restore_all() {
    let _moves = moves();
    let mut shaped = all(|all| std::mem::take(&mut all.shaped));
    for one in &mut shaped {
        // There is no time to wait for it: the display lingers for that.
        if let Some(window) = &one.fills {
            window.put("AXFullScreen", false);
            window.move_to(one.was.x, one.was.y);
        } else {
            put_back(one);
        }
    }
    full::ends(None);
    errand::quits();
}

/// The phone looks at no window any more. If it is not sure to be gone, it
/// has a while to come back.
pub fn leaves(phone: String, sure: bool) {
    let looks = looks(&phone);
    std::thread::spawn(move || {
        if !all(|all| all.shaped.iter().any(|one| one.phone == phone)) && !full::has(&phone) && !errand::has(&phone) {
            return;
        }
        if !sure {
            sleep(BACK);
        }
        // No window can be moved until somebody unlocks this Mac.
        let mut waited = !sure;
        while windows::locked() {
            waited = true;
            sleep(Duration::from_millis(500));
        }
        if !waited || all(|all| all.looks.get(&phone) == Some(&looks)) {
            let _moves = moves();
            restores(&phone);
            errand::ends(&phone);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_two_places_share() {
        let a = Area { x: 0.0, y: 0.0, wide: 100.0, high: 50.0 };
        assert_eq!(shared(&a, &Area { x: 90.0, y: 40.0, wide: 100.0, high: 100.0 }), 100.0);
        assert_eq!(shared(&a, &Area { x: 100.0, y: 0.0, wide: 10.0, high: 10.0 }), 0.0);
        assert_eq!(shared(&a, &Area { x: -10.0, y: 60.0, wide: 10.0, high: 10.0 }), 0.0);
    }
}
