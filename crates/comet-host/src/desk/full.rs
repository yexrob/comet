//! Fills the phone: it has a display of its own here, and the windows that it
//! uses are brought onto that, one after the other. Each fills it, as a
//! window fills a screen: so nobody who puts windows in order takes it back,
//! and to go from one to the other takes no time. When the phone is done with
//! it they are again where they were, and the display is gone.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        mpsc::{RecvTimeoutError, channel},
    },
    thread::sleep,
    time::{Duration, Instant},
};

use comet_link::wire::{Area, DeskAsk, Why};
use objc2::rc::Retained;
use objc2_screen_capture_kit::SCShareableContent;
use tokio::sync::{Notify, mpsc};

use super::{
    Blind, News, Take, View,
    eyes::{self, Any},
    fit,
    own::{self, Own},
    stage,
    windows::{self, Pane},
};

/// What is free around a window that does not fill the display.
const EDGE: f64 = 10.0;
/// A new display gets its menu bar a moment later.
const BAR: Duration = Duration::from_millis(600);
/// And what records it hears of it a moment later too.
const HEARD: Duration = Duration::from_secs(3);
const PACE: Duration = Duration::from_millis(60);
/// A window that is gone for so long was closed or put away.
const GONE: Duration = Duration::from_millis(400);
/// How often a new window is asked what it is, one round after the other: it
/// does not know at once.
const ASKS: u8 = 12;
/// After this the one that was asked for is in front, and what is there
/// instead was chosen by somebody.
const SLIDES: Duration = Duration::from_millis(1200);
/// An application that has no window by then will not get one here.
const WANTED: Duration = Duration::from_secs(12);
/// More than these are not kept there: the one that was used longest ago
/// goes back.
const MOST: usize = 8;

/// What the phone wants, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub size: (f64, f64),
    /// So much at the lower edge is behind what the phone draws.
    pub under: f64,
}

struct Full {
    phone: String,
    own: Own,
    shape: Shape,
    /// How high the menu bar is.
    bar: f64,
    /// The windows on it, the front one first.
    order: Vec<u32>,
    /// Those that were open before, and need no look.
    there: HashSet<u32>,
    /// New ones, and how often each was asked.
    new: HashMap<u32, u8>,
    /// Since when one of them is not to be seen.
    away: HashMap<u32, Instant>,
    /// An application whose window is to come here.
    wanted: Option<(String, Instant)>,
    /// When the front one was put there.
    laid: Instant,
}

static ALL: Mutex<Vec<Full>> = Mutex::new(Vec::new());
/// The windows on all of them. Whoever asks for these does not have to wait
/// until one is moved.
static HERE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn notes(all: &[Full]) {
    *HERE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = all.iter().flat_map(|full| full.order.iter().copied()).collect();
}

/// The windows on the phones' displays.
pub fn here() -> Vec<u32> {
    HERE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// Does it with what this phone has, if it has something. Nothing else moves
/// a window meanwhile.
fn with<T>(phone: &str, what: impl FnOnce(&mut Full) -> T) -> Option<T> {
    let _moves = fit::moves();
    let mut all = ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let done = all.iter_mut().find(|full| full.phone == phone).map(what);
    notes(&all);
    done
}

/// Where a window goes that does not fill the display: below the menu bar.
fn spot(place: &Area, bar: f64) -> Area {
    let high = (place.high - bar - EDGE).max(200.0);
    Area { x: place.x + EDGE, y: place.y + bar + EDGE, wide: place.wide - 2.0 * EDGE, high }
}

impl Full {
    fn brings(&self, id: u32) {
        fit::bring(&self.phone, id, &spot(&self.own.place, self.bar), (self.own.id, self.own.place));
    }

    /// Has the front window there, and in front.
    fn lay(&mut self) {
        let Some(&front) = self.order.first() else { return };
        self.brings(front);
        fit::raise(front);
        self.laid = Instant::now();
    }

    /// Waits for the menu bar.
    fn measures(&mut self) {
        let until = Instant::now() + BAR;
        self.bar = 0.0;
        while self.bar == 0.0 && Instant::now() < until {
            sleep(Duration::from_millis(30));
            self.bar = windows::bar(&windows::on_screen(), &self.own.place);
        }
    }

    fn is_on(&self, pane: &Pane) -> bool {
        let area = pane.place.wide * pane.place.high;
        fit::shared(&pane.place, &self.own.place) > area / 2.0
    }

    /// Has this window in front.
    fn fronts(&mut self, id: u32) {
        let was = self.order.iter().position(|other| *other == id);
        match was {
            Some(at) => _ = self.order.remove(at),
            None => _ = self.there.insert(id),
        }
        self.order.insert(0, id);
        if self.order.len() > MOST
            && let Some(last) = self.order.pop()
        {
            fit::release(last);
        }
        self.lay();
    }

    /// Whether one that is on no screen is still here, behind the front one:
    /// where a window fills the display nothing else is to be seen.
    fn is_behind(&self, id: u32) -> bool {
        let covered = || self.order.first().is_some_and(|front| *front != id && fit::is_full(*front));
        covered() && !fit::fills_one(id) && windows::pane(id).is_some()
    }

    /// Looks after the windows.
    fn look(&mut self) {
        // Nothing can be asked or moved while this Mac is locked.
        if windows::locked() {
            return;
        }
        let panes = windows::on_screen();
        // There is none while a window fills the display.
        let bar = windows::bar(&panes, &self.own.place);
        if bar > 0.0 && bar != self.bar {
            self.bar = bar;
            self.lay();
        }
        let is_there = |id: u32| panes.iter().any(|pane| pane.id == id);
        // Closed or put away; or somebody took it to another display. One
        // that is beside all displays is still here: whoever puts windows in
        // order may have them there.
        let own = self.own.id;
        let (mut left, mut taken) = (Vec::new(), Vec::new());
        for id in self.order.clone() {
            match panes.iter().find(|pane| pane.id == id) {
                Some(pane) if !fit::elsewhere(&pane.place, own) => _ = self.away.remove(&id),
                pane => {
                    if self.away.entry(id).or_insert_with(Instant::now).elapsed() < GONE {
                        continue;
                    }
                    // On its way to the front or back it may pass over another
                    // display.
                    if fit::is_full(id) || pane.is_none() && self.is_behind(id) {
                        // It is asked again, but not at each round.
                        self.away.insert(id, Instant::now());
                        continue;
                    }
                    left.push(id);
                    taken.extend(pane.map(|pane| pane.id));
                }
            }
        }
        // That it was brought here is not to be undone by a program.
        let again: Vec<_> = taken.iter().copied().filter(|id| fit::is_taken(*id)).collect();
        if !again.is_empty() {
            self.away.clear();
            again.into_iter().for_each(|id| self.brings(id));
            return self.lay();
        }
        // One that is beside the display would not be given it.
        if let Some(pane) = panes.iter().find(|pane| self.order.first() == Some(&pane.id)) {
            fit::asks(pane.id, &pane.place, &self.own.place);
        }
        if !left.is_empty() {
            self.order.retain(|id| !left.contains(id));
            left.iter().for_each(|id| _ = self.away.remove(id));
            taken.into_iter().for_each(fit::forget);
            return self.lay();
        }
        if let Some(id) = self.comes(&panes) {
            return self.fronts(id);
        }
        self.new.retain(|id, _| is_there(*id));
        // Somebody there, or a program, may bring another one to the front.
        let front = panes.iter().map(|pane| pane.id).find(|id| self.order.contains(id));
        if let Some(front) = front.filter(|front| self.order.first() != Some(front) && self.laid.elapsed() > SLIDES) {
            self.fronts(front);
        }
    }

    /// A window that is to come here: one of an application that was asked
    /// for, or a new one of those that are here.
    fn comes(&mut self, panes: &[Pane]) -> Option<u32> {
        if self.wanted.as_ref().is_some_and(|(_, since)| since.elapsed() > WANTED) {
            self.wanted = None;
        }
        let me = std::process::id() as i32;
        let pids: HashSet<i32> = panes.iter().filter(|pane| self.order.contains(&pane.id)).map(|pane| pane.pid).collect();
        for pane in panes.iter().filter(|pane| pane.is_window() && pane.pid != me && !self.order.contains(&pane.id)) {
            let wanted = self.wanted.as_ref().is_some_and(|(app, _)| windows::app(pane.pid).as_ref() == Some(app));
            if !wanted && (self.there.contains(&pane.id) || !(pids.contains(&pane.pid) || self.is_on(pane))) {
                continue;
            }
            let asked = self.new.entry(pane.id).or_default();
            *asked += 1;
            // Not at each round: a program that starts has other things to do.
            if !asked.is_multiple_of(3) {
                continue;
            }
            if stage::is_standard(pane) {
                if wanted {
                    self.wanted = None;
                }
                self.new.remove(&pane.id);
                return Some(pane.id);
            }
            if *asked >= ASKS {
                self.there.insert(pane.id);
            }
        }
        None
    }
}

/// The window that comes at first: the front one.
fn first() -> Option<u32> {
    let me = std::process::id() as i32;
    windows::on_screen()
        .into_iter()
        .filter(|pane| pane.is_window() && pane.pid != me)
        .filter(|pane| {
            // Of one that a program put aside there is only an edge.
            let (_, display) = fit::display(&pane.place);
            fit::shared(&pane.place, &display) > pane.place.wide * pane.place.high / 4.0
        })
        .take(6)
        .find(stage::is_standard)
        .map(|pane| pane.id)
}

/// Has a display of this shape, with windows on it. Blocks for a few seconds
/// when it is new.
fn begin(phone: &str, shape: Shape) -> Option<(u32, Vec<u32>)> {
    let _moves = fit::moves();
    let mut all = ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let was = all.iter().position(|full| full.phone == phone);
    if let Some(full) = was.map(|at| &all[at])
        && full.shape == shape
        && full.own.is_there()
    {
        return Some((full.own.id, full.order.clone()));
    }
    fit::begins(phone);
    // One of another size, or one that is no more. Its windows have to leave
    // before it is gone, and the front one comes to the new one.
    let front = was.and_then(|at| {
        let full = all.remove(at);
        let back = fit::returns(phone);
        let front = full.order.first().copied();
        drop(full);
        fit::sizes(&back);
        front
    });
    let order = front.or_else(first).into_iter().collect();
    let there = windows::on_screen().iter().map(|pane| pane.id).collect();
    let serial = (1..).find(|serial| all.iter().all(|full| full.own.serial != *serial))?;
    let own = own::make(shape.size, shape.under, serial)?;
    let mut full = Full {
        phone: phone.to_owned(),
        own,
        shape,
        bar: 0.0,
        order,
        there,
        new: HashMap::new(),
        away: HashMap::new(),
        wanted: None,
        laid: Instant::now(),
    };
    full.measures();
    full.lay();
    let made = (full.own.id, full.order.clone());
    all.push(full);
    notes(&all);
    Some(made)
}

/// Whether this phone has a display here.
pub fn has(phone: &str) -> bool {
    ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().any(|full| full.phone == phone)
}

/// Brings a window onto the phone's display, and to its front.
pub fn bring(phone: &str, id: u32) {
    if with(phone, |full| full.fronts(id)).is_none() {
        fit::front(id);
    }
}

/// The window of this application comes there, once it has one.
pub fn wants(phone: &str, app: &str) {
    with(phone, |full| {
        let is_of = |id: u32| windows::pane(id).and_then(|pane| windows::app(pane.pid)).as_deref() == Some(app);
        match full.order.iter().copied().find(|id| is_of(*id)) {
            Some(id) => full.fronts(id),
            None => full.wanted = Some((app.to_owned(), Instant::now())),
        }
    });
}

/// Takes the displays away: of this phone, or all. Their windows went back
/// before.
pub fn ends(phone: Option<&str>) {
    let mut all = ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match phone {
        Some(phone) => all.retain(|full| full.phone != phone),
        // This program ends, and did not wait for the windows.
        None => all.drain(..).for_each(|full| full.own.lets_go()),
    }
    notes(&all);
}

/// What can be recorded, once this display is a part of it.
async fn heard_of(display: u32) -> Option<Any<Retained<SCShareableContent>>> {
    let until = Instant::now() + HEARD;
    loop {
        let content = eyes::content(false).await?;
        // SAFETY: plain calls on objects that are alive.
        if unsafe { content.0.displays().iter().any(|one| one.displayID() == display) } {
            return Some(content);
        }
        if Instant::now() > until {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
}

pub async fn look(phone: String, shape: Shape, ask: DeskAsk, take: Take, ended: Arc<Notify>) -> Result<View, Blind> {
    if !eyes::may_see() {
        return Err(Why::MayNotSee.into());
    }
    let made = {
        let phone = phone.clone();
        tokio::task::spawn_blocking(move || begin(&phone, shape)).await
    };
    let (display, order) = made.ok().flatten().ok_or(Why::NoPhone)?;
    let content = heard_of(display).await.ok_or(Why::NoPhone)?;
    let ask = DeskAsk { display: Some(display), ..ask };
    let (started, mut view) = eyes::start(content, &ask, take, ended)?;
    if !matches!(started.await, Ok(true)) {
        return Err(Why::Failed.into());
    }
    let (tell, news) = mpsc::unbounded_channel();
    let _ = tell.send(News::Holds(order.clone()));
    let mut told = order;
    let (stay, stop) = channel::<()>();
    std::thread::Builder::new()
        .name("comet.full".into())
        .spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = stop.recv_timeout(PACE) {
                let looks = |full: &mut Full| {
                    full.look();
                    full.order.clone()
                };
                let Some(order) = with(&phone, looks) else { return };
                // Also what the phone itself asked for.
                if order != told {
                    told.clone_from(&order);
                    let _ = tell.send(News::Holds(order));
                }
            }
        })
        .map_err(|_| Why::Failed)?;
    view.news = Some(news);
    view.held = Box::new((view.held, stay));
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_does_not_fill_it_is_below_the_menu_bar() {
        let place = Area { x: 1920.0, y: 1080.0, wide: 540.0, high: 965.0 };
        assert_eq!(spot(&place, 30.0), Area { x: 1930.0, y: 1120.0, wide: 520.0, high: 925.0 });
    }
}
