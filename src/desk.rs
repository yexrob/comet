//! The computer's screen. [`page`] says what there is to look at, [`look`]
//! shows it: one window by itself, or the whole desktop. There one finger
//! moves the pointer or touches what is there. The keys a phone lacks lie in
//! a row over the edge.

mod choose;
mod full;
mod one;

use std::{
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

use comet_core::{
    host::{Host, ScreenLink, ScreenStatus},
    rfb::{ScreenAuth, ScreenInput, keysym},
    ssh::Auth,
};
use comet_screen::{
    Glass, Place,
    drafts::{Draft, Waits},
    fingers::{Act, Fingers},
    film::{self, FilmLink, News},
    render::Painter,
    scroll::Fling,
};
use comet_link::wire::{DeskDoes, Display, Look, Why};
use comet_term::Key;
use nsh_base::{MenuButtonItem, input, nav_page};
use nsh_core::{
    EllipsizeMode, GlassEffect, ScrollbarSetting, TouchEvent, TouchPhase,
    element::{AdaptiveColor, ClaimRequest, ElementRef, NavPage, SignalEquals, TouchClaim, cleanup, signal_with, untracked},
    prelude::*,
};
use nsh_gpu::GpuViewExt;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use choose::{Choice, title};
use full::Full;
use one::One;

use crate::{
    home, keychain,
    keys::{fades, sign, stick, tick},
    store,
    typist::{Typed, typist},
    ui::*,
    words::t,
};

const GRAY: AdaptiveColor = AdaptiveColor::rgb(0xB9BCC6, 0xB9BCC6);
const LIT: AdaptiveColor = AdaptiveColor::rgb(0x0A5CFF, 0x0A5CFF);

/// A finger that comes down this close to the edge wants to go back.
const EDGE: f32 = 22.0;
/// How long a finger rests before it takes hold.
const HOLD: Duration = Duration::from_millis(380);
/// Points of two fingers' way for one notch of the wheel.
const NOTCH: f32 = 14.0;
/// How much larger the picture is when it does not show whole.
const NEAR: f32 = 2.7;
/// Typed text that is there sooner than this is not shown on its way: nobody
/// could read it.
const SOON: Duration = Duration::from_millis(110);
/// It is shown for so much longer, as the next letter may follow at once.
const LINGERS: Duration = Duration::from_millis(250);

/// Sign, name, keysym. A Mac takes Meta for Option and Super for Command.
const MODS: [(&str, &str, u32); 4] =
    [("⌘", "Command", 0xffeb), ("⌥", "Option", 0xffe7), ("⌃", "Control", 0xffe3), ("⇧", "Shift", 0xffe1)];

/// What a key of the row shows, what it does with the modifiers held, and
/// its keysym; 0 turns to the other page of keys.
type Cap = (&'static str, &'static str, u32);

const ESC: u32 = 0xff1b;
const TAB: u32 = 0xff09;
const BACKSPACE: u32 = 0xff08;
const ENTER: u32 = 0xff0d;
const LEFT: u32 = 0xff51;
const UP: u32 = 0xff52;
const RIGHT: u32 = 0xff53;
const DOWN_KEY: u32 = 0xff54;
const F1: u32 = 0xffbe;

const PLAIN: &[Cap] = &[
    ("esc", "", ESC), ("tab", "", TAB), ("⌫", "", BACKSPACE), ("F1–12", "", 0), ("home", "", 0xff50), ("end", "", 0xff57),
    ("desk.key.page_up", "", 0xff55), ("desk.key.page_down", "", 0xff56),
];
const FUNCTIONS: &[Cap] = &[
    ("‹", "", 0), ("F1", "", F1), ("F2", "", F1 + 1), ("F3", "", F1 + 2), ("F4", "", F1 + 3), ("F5", "", F1 + 4),
    ("F6", "", F1 + 5), ("F7", "", F1 + 6), ("F8", "", F1 + 7), ("F9", "", F1 + 8), ("F10", "", F1 + 9),
    ("F11", "", F1 + 10), ("F12", "", F1 + 11),
];

/// The keys that matter with these modifiers held, in the order of [`MODS`].
fn caps(held: [bool; 4], functions: bool) -> &'static [Cap] {
    match held {
        [true, false, false, false] => &[
            ("⇥", "desk.do.switch", TAB), ("desk.key.space", "common.search", 0x20), ("C", "common.copy", 0x63),
            ("V", "common.paste", 0x76), ("Z", "common.undo", 0x7a), ("A", "desk.do.all", 0x61),
            ("S", "desk.do.save", 0x73), ("W", "desk.do.close", 0x77), ("Q", "desk.do.quit", 0x71),
        ],
        [false, false, true, false] => &[
            ("↑", "desk.do.windows", UP), ("←", "desk.do.left", LEFT), ("→", "desk.do.right", RIGHT),
            ("C", "desk.do.interrupt", 0x63), ("desk.key.space", "desk.do.input", 0x20),
        ],
        [false, true, false, false] => &[
            ("←", "desk.do.word_before", LEFT), ("→", "desk.do.word_after", RIGHT), ("⌫", "desk.do.word_gone", BACKSPACE),
        ],
        [true, false, false, true] => &[
            ("3", "desk.do.capture", 0x33), ("4", "desk.do.capture_area", 0x34), ("5", "desk.do.capture_app", 0x35),
            ("Z", "desk.do.redo", 0x7a), ("T", "desk.do.reopen", 0x74),
        ],
        [true, true, false, false] => &[("esc", "desk.do.force_quit", ESC), ("D", "desk.do.dock", 0x64)],
        [true, false, true, false] => &[
            ("Q", "desk.do.lock", 0x71), ("F", "desk.do.full", 0x66), ("desk.key.space", "desk.do.emoji", 0x20),
        ],
        [false, false, false, true] => &[("⇥", "desk.do.before", TAB), ("⏎", "desk.do.line", ENTER)],
        _ if functions => FUNCTIONS,
        _ => PLAIN,
    }
}

/// The sign on a key, or its word.
fn face_of(face: &str) -> String {
    if face.contains('.') { t!(face) } else { face.to_owned() }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Hold {
    #[default]
    Off,
    Once,
    Locked,
}

/// What the buttons take on either side of a lying picture.
const SIDE: f32 = 64.0;

/// What the pictures come through.
enum Wire {
    Shared(ScreenLink),
    Film(FilmLink),
}

impl Wire {
    fn input(&self) -> &UnboundedSender<ScreenInput> {
        match self {
            Self::Shared(link) => &link.input,
            Self::Film(link) => &link.input,
        }
    }
}

/// One is there as long as its page is, whatever is looked at.
#[derive(Clone)]
struct Desk {
    computer: String,
    name: String,
    user: String,
    /// How it is reached now.
    route: Memo<String>,
    auth: Signal<Option<ScreenAuth>>,
    shows: Signal<Shows>,
    /// Goes up when it is to connect anew.
    turn: Signal<u32>,
    choice: Choice,
    /// What there is to choose from.
    list: ElementRef,
    one: One,
    full: Full,
    glass: Glass,
    link: Stored<Option<Rc<Wire>>>,
    /// The connection its pictures come over.
    host: Stored<Option<Host>>,
    /// It is a paired computer's.
    film: bool,
    /// Its displays, and the one that shows.
    displays: Signal<(u32, Vec<Display>)>,
    /// When a finger last moved the pointer.
    moved: Stored<Option<Instant>>,
    held: Signal<[Hold; 4]>,
    /// The picture is larger than the phone.
    near: Signal<bool>,
    /// Fingers touch what is there, rather than move the pointer.
    direct: Signal<bool>,
    /// What was just pressed, for the eye.
    said: Signal<(u32, String)>,
    /// How much of the bottom the keyboard and the row over it take.
    below: Signal<f32>,
    /// The picture is of then: nothing comes any more.
    cut: Signal<Option<Instant>>,
    /// Goes up with all that was tried meanwhile, and not done.
    tried: Signal<u32>,
    /// What was typed and is not there yet.
    draft: Signal<Draft>,
    /// What still scrolls there by itself.
    flung: Stored<Option<Fling>>,
}

impl Desk {
    /// Reads which displays there are.
    fn count(&self) {
        let film = self.link.with(|l| match l.as_deref() {
            Some(Wire::Film(link)) => Some(link.film.clone()),
            _ => None,
        });
        if let Some(film) = film {
            let now = film.lock().map(|f| (f.shot.display, f.displays.clone())).unwrap_or_default();
            if self.displays.with_untracked(|d| *d != now) {
                self.displays.set(now);
            }
        }
    }

    /// Where a paired computer last said its pointer is.
    fn pointed(&self) -> Option<(f32, f32)> {
        self.link.with(|l| match l.as_deref() {
            Some(Wire::Film(link)) => link.film.lock().unwrap().pointer,
            _ => None,
        })
    }

    fn send(&self, input: ScreenInput) {
        self.link.with(|link| {
            if let Some(link) = link {
                drop(link.input().send(input));
            }
        });
    }

    /// Whether the picture stands still. Nothing is done then: what it shows
    /// may not be there any more.
    fn stuck(&self) -> bool {
        let stuck = self.cut.with_untracked(Option::is_some);
        if stuck {
            self.tried.update(|n| *n += 1);
            buzz();
        }
        stuck
    }

    fn mods(&self, down: bool) {
        let held = self.held.get_untracked();
        for (hold, (.., sym)) in held.iter().zip(MODS) {
            if *hold != Hold::Off {
                self.send(ScreenInput::Key { down, sym });
            }
        }
    }

    /// Modifiers that were for one key are done.
    fn used(&self) {
        self.held.update(|held| {
            for hold in held {
                if *hold == Hold::Once {
                    *hold = Hold::Off;
                }
            }
        });
    }

    fn any(&self) -> bool {
        self.held.with_untracked(|h| h.iter().any(|h| *h != Hold::Off))
    }

    fn signs(&self) -> String {
        self.held.with_untracked(|h| h.iter().zip(MODS).filter(|(h, _)| **h != Hold::Off).map(|(_, m)| m.0).collect())
    }

    fn say(&self, line: String) {
        self.said.update(|s| *s = (s.0 + 1, line));
    }

    fn press(&self, sym: u32) {
        if self.stuck() {
            return;
        }
        self.mods(true);
        // With Shift held a Mac still wants the capital itself.
        let shifted = self.held.with_untracked(|h| h[3] != Hold::Off) && (0x61..=0x7a).contains(&sym);
        let sym = if shifted { sym - 0x20 } else { sym };
        self.send(ScreenInput::Key { down: true, sym });
        self.send(ScreenInput::Key { down: false, sym });
        self.mods(false);
        self.used();
    }

    /// Modifiers of a real keyboard, in the order of [`MODS`].
    fn hold(&self, held: [bool; 4], down: bool) {
        for (_, (.., sym)) in held.iter().zip(MODS).filter(|(on, _)| **on) {
            self.send(ScreenInput::Key { down, sym });
        }
    }

    fn stroke(&self, stroke: crate::board::Stroke) {
        if self.stuck() {
            return;
        }
        let sym = match stroke.key {
            "up" => UP,
            "down" => DOWN_KEY,
            "left" => LEFT,
            "right" => RIGHT,
            "home" => 0xff50,
            "end" => 0xff57,
            "pageup" => 0xff55,
            "pagedown" => 0xff56,
            "escape" => ESC,
            "tab" => TAB,
            "delete" => 0xffff,
            "enter" => ENTER,
            "backspace" => BACKSPACE,
            "space" => 0x20,
            letter => {
                let letter = letter.chars().next().unwrap_or(' ');
                keysym(if stroke.shift { letter.to_ascii_uppercase() } else { letter })
            }
        };
        let held = [stroke.cmd, stroke.alt, stroke.ctrl, stroke.shift];
        let desk = self.clone();
        let press = move || {
            desk.hold(held, true);
            desk.send(ScreenInput::Key { down: true, sym });
            desk.send(ScreenInput::Key { down: false, sym });
            desk.hold(held, false);
        };
        if self.film && held == [true, false, false, false] && stroke.key == "v" {
            // It pastes what was copied here.
            let (desk, copied) = (self.clone(), clipboard_text());
            spawn(async move {
                let text = copied.await.to_string();
                if !text.is_empty() {
                    desk.send(ScreenInput::Clipboard(text));
                }
                press();
            });
            return;
        }
        press();
    }

    fn pointer(&self, buttons: u8) {
        let (x, y) = self.glass.pointer();
        self.send(ScreenInput::Pointer { x: x.floor() as i32, y: y.floor() as i32, buttons });
    }

    fn click(&self, button: u8) {
        if self.stuck() {
            return;
        }
        if self.any() {
            self.say(t!("desk.click", keys = self.signs()));
        }
        self.mods(true);
        let (x, y) = self.glass.pointer();
        self.send(ScreenInput::Tap { x: x.floor() as i32, y: y.floor() as i32, button });
        self.mods(false);
        self.used();
        tick();
    }

    /// The computer pastes it itself: any letter arrives whole.
    fn pastes(&self) {
        let (desk, copied) = (self.clone(), clipboard_text());
        spawn(async move {
            let text = copied.await.to_string();
            if text.is_empty() {
                return store::notice(t!("desk.no_text", device = device()));
            }
            desk.send(ScreenInput::Clipboard(text));
            desk.held.set([Hold::Once, Hold::Off, Hold::Off, Hold::Off]);
            desk.press(keysym('v'));
        });
    }

    fn locks(&self) {
        if self.choice.can.get_untracked() == Some(true) {
            self.send(ScreenInput::Ask(DeskDoes::Lock));
        } else {
            self.held.set([Hold::Once, Hold::Off, Hold::Once, Hold::Off]);
            self.press(0x71);
        }
        store::notice(t!("desk.locking"));
    }

    /// The room for the picture: from under the title to over the buttons.
    fn free(&self) -> (f32, f32, f32, f32) {
        if flat() {
            // Lying, the buttons stand at its sides.
            let low = win().height.0 - self.below.get_untracked();
            return (sides() + SIDE, room() - 2.0 * SIDE, 0.0, low);
        }
        if on_mac() {
            return (0.0, win().width.0, top_edge() + 58.0, win().height.0 - 8.0);
        }
        let low = self.below.get_untracked().max(safe_area().bottom.0 + 62.0);
        (0.0, win().width.0, top_edge() + 58.0, win().height.0 - low)
    }

    /// A scale that shows all of it.
    fn whole(&self, size: (f32, f32)) -> f32 {
        let (_, wide, top, bottom) = self.free();
        ((wide - 8.0) / size.0).min((bottom - top) / size.1).max(0.01)
    }

    /// Where the picture lies at this scale, with the pointer in the middle
    /// as far as its edges allow.
    fn around(&self, size: (f32, f32), scale: f32) -> Place {
        let (left, wide, top, bottom) = self.free();
        let (w, h) = (size.0 * scale, size.1 * scale);
        let (px, py) = self.glass.pointer();
        let x = if w <= wide { (wide - w) / 2.0 } else { (wide / 2.0 - px * scale).clamp(wide - w, 0.0) };
        let x = left + x;
        let room = bottom - top;
        let y = if h <= room { top + (room - h) / 2.0 } else { (top + room / 2.0 - py * scale).clamp(bottom - h, top) };
        Place { x, y, scale }
    }

    fn fit(&self, near: bool) {
        let Some(size) = self.glass.size() else { return };
        self.near.set(near);
        let scale = self.whole(size) * if near { NEAR } else { 1.0 };
        self.glass.aim(self.around(size, scale), false);
    }

    /// Keeps the picture around the pointer, at the size it has.
    fn follow(&self) {
        if let Some(size) = self.glass.size() {
            self.glass.aim(self.around(size, self.glass.place().scale), false);
        }
    }

    fn move_to(&self, x: f32, y: f32, buttons: u8) {
        let Some(all) = self.glass.extent() else { return };
        self.glass.point(x.clamp(all.x, all.x + all.wide - 1.0), y.clamp(all.y, all.y + all.high - 1.0));
        self.moved.with(|m| *m = Some(Instant::now()));
        self.pointer(buttons);
        self.finds();
    }

    /// The pixel under a point of the view.
    fn under(&self, at: (f32, f32)) -> (f32, f32) {
        let place = self.glass.place();
        ((at.0 - place.x) / place.scale, (at.1 - place.y) / place.scale)
    }

    /// Whether there is something at that pixel.
    fn is_on(&self, (x, y): (f32, f32)) -> bool {
        self.glass.extent().is_some_and(|all| x >= all.x && y >= all.y && x < all.x + all.wide && y < all.y + all.high)
    }

    /// `took` is how long the finger was on its way, in milliseconds.
    fn act(&self, act: Act, holding: bool, took: f64, wheel: Stored<(f32, f32)>) {
        let Some(size) = self.glass.size() else { return };
        let buttons = u8::from(holding);
        match act {
            Act::Move { at, .. } if self.direct.get_untracked() && holding => {
                let (x, y) = self.under(at);
                self.move_to(x, y, buttons);
            }
            Act::Move { by, .. } if self.direct.get_untracked() => self.push(size, by),
            Act::Move { by, .. } => {
                let (x, y) = self.glass.pointer();
                let scale = self.glass.place().scale;
                let quick = reach(by.0.hypot(by.1), took);
                self.move_to(x + by.0 / scale * quick, y + by.1 / scale * quick, buttons);
                if self.near.get_untracked() {
                    self.follow();
                }
            }
            Act::Tap { fingers, at } => {
                if self.direct.get_untracked() {
                    let (x, y) = self.under(at);
                    if !self.is_on((x, y)) {
                        return;
                    }
                    self.move_to(x, y, 0);
                }
                if self.film && self.cut.with_untracked(Option::is_none) {
                    self.one.taps(None);
                }
                self.click(if fingers > 1 { 4 } else { 1 });
            }
            Act::Scroll { by } if self.film => {
                let far = self.farther();
                self.send(ScreenInput::Wheel { dx: by.0 * far, dy: by.1 * far });
            }
            Act::Fling { speed } if self.film => {
                let far = self.farther();
                let (dx, dy) = (speed.0 * far, speed.1 * far);
                self.flung.with(|f| *f = Some(Fling::new((dx.into(), dy.into()), Instant::now())));
                self.send(ScreenInput::Fling { dx, dy });
            }
            Act::Fling { .. } => {}
            Act::Scroll { by } => {
                let (across, down) = wheel.with(|w| {
                    *w = (w.0 + by.0, w.1 + by.1);
                    let notches = ((w.0 / NOTCH) as i32, (w.1 / NOTCH) as i32);
                    *w = (w.0 - notches.0 as f32 * NOTCH, w.1 - notches.1 as f32 * NOTCH);
                    notches
                });
                // The content goes with the fingers.
                for (count, back, on) in [(down, 8, 16), (across, 32, 64)] {
                    for _ in 0..count.unsigned_abs().min(12) {
                        self.pointer(if count > 0 { back } else { on });
                        self.pointer(0);
                    }
                }
            }
            Act::Zoom { by, at } => {
                let whole = self.whole(size);
                let old = self.glass.place();
                let scale = (old.scale * by).clamp(whole, whole * 7.0);
                let near = scale > whole * 1.02;
                if near != self.near.get_untracked() {
                    self.near.set(near);
                }
                let k = scale / old.scale;
                let to = Place { x: at.0 - (at.0 - old.x) * k, y: at.1 - (at.1 - old.y) * k, scale };
                self.glass.aim(self.inside(size, to), true);
            }
            Act::Release => self.pointer(0),
        }
    }

    /// Scrolling goes farther than the fingers, as the whole screen is small
    /// here.
    fn farther(&self) -> f32 {
        if self.near.get_untracked() { 1.6 } else { 2.6 }
    }

    /// Moves the picture itself.
    fn push(&self, size: (f32, f32), by: (f32, f32)) {
        let old = self.glass.place();
        self.glass.aim(self.inside(size, Place { x: old.x + by.0, y: old.y + by.1, ..old }), true);
    }

    /// Its edges stay at the edges of the room.
    fn inside(&self, size: (f32, f32), to: Place) -> Place {
        let (left, wide, top, bottom) = self.free();
        let (w, h) = (size.0 * to.scale, size.1 * to.scale);
        let x = left + if w <= wide { (wide - w) / 2.0 } else { (to.x - left).clamp(wide - w, 0.0) };
        let y = if h <= bottom - top { top + (bottom - top - h) / 2.0 } else { to.y.clamp(bottom - h, top) };
        Place { x, y, scale: to.scale }
    }
}

/// How far the pointer goes for a finger that went `far` points in `took`
/// milliseconds: a careful one hits what is small, a quick one crosses the
/// screen.
fn reach(far: f32, took: f64) -> f32 {
    let speed = far / (took as f32).clamp(4.0, 50.0);
    0.3 + 1.7 * (speed / 0.9).min(1.0)
}

#[derive(Debug, Clone, PartialEq)]
enum Shows {
    /// The sign-in is not known; the line says what was wrong with the last.
    Wants(Option<&'static str>),
    Connecting,
    Live,
    Away,
    Closed(&'static str),
    /// A paired computer cannot show it, and goes on trying.
    Stopped(Why),
}

fn secret_id(computer: &str) -> String {
    format!("screen-{computer}")
}

pub fn forget(computer: &str) {
    keychain::remove(&secret_id(computer));
}

/// What opens the screen: a password given for it, else the one the
/// computer itself is reached with.
fn known(computer: &str, user: &str) -> Option<ScreenAuth> {
    if computer == "demo" {
        return None;
    }
    let password = match keychain::read(&secret_id(computer)).or_else(|| keychain::read(computer))? {
        Auth::Password(password) => password,
        Auth::Key(_) => return None,
    };
    Some(ScreenAuth { user: user.to_owned(), password })
}

fn port() -> u16 {
    #[cfg(debug_assertions)]
    if let Some(port) = std::env::var("COMET_DEMO_SCREEN").ok().and_then(|p| p.parse().ok()) {
        return port;
    }
    // A demo without a screen of its own must not reach the real one.
    if cfg!(debug_assertions) && std::env::var_os("COMET_DEMO").is_some() { 9 } else { 5900 }
}

thread_local! {
    /// The desks that are open: what is looked at is a page of its own.
    static OPEN: std::cell::RefCell<Vec<Desk>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Desk {
    fn new(computer: String) -> Self {
        let live = store::live_now(&computer);
        let user = live.as_ref().map(|l| l.computer.user.clone()).unwrap_or_default();
        let film = store::host(&computer).is_some_and(|h| h.is_paired());
        // A paired computer knows this phone already.
        let start = if film { Some(ScreenAuth::default()) } else { known(&computer, &user) };
        let auth = signal_with(start, SignalEquals::Never);
        let id = computer.clone();
        Self {
            name: live.as_ref().map(|l| l.shown_name()).unwrap_or_default(),
            route: computed(move || store::live(&id).map(|l| home::route(&l)).unwrap_or_default()),
            shows: signal(if auth.with_untracked(Option::is_some) { Shows::Connecting } else { Shows::Wants(None) }),
            turn: signal(0),
            choice: Choice::new(&computer, film),
            list: element_ref(),
            one: One::new(),
            full: Full::new(),
            glass: Glass::default(),
            link: stored(None),
            host: stored(None),
            displays: signal((0, Vec::new())),
            moved: stored(None),
            held: signal([Hold::Off; 4]),
            near: signal(false),
            direct: signal(false),
            said: signal((0, String::new())),
            below: signal(0.0),
            cut: signal(None),
            tried: signal(0),
            draft: signal(Draft::default()),
            flung: stored(None),
            computer,
            user,
            auth,
            film,
        }
    }

    fn live(&self) -> bool {
        self.shows.with_untracked(|s| *s == Shows::Live)
    }

    /// What shows is made for the phone, or is about to: a finger touches
    /// what lies under it. On the whole desktop it moves the pointer.
    fn is_one(&self) -> bool {
        matches!(self.choice.look.get(), Look::Window { .. } | Look::Phone { .. })
    }

    /// Opens the way to it, and goes on doing so.
    fn connect(&self) {
        let Some(auth) = self.auth.get_untracked() else { return };
        let Some(host) = store::host(&self.computer) else {
            return self.shows.set(Shows::Closed("common.computer_away"));
        };
        self.shows.set(Shows::Connecting);
        self.cut.set(None);
        self.draft.set(Draft::default());
        self.one.forgets();
        self.host.with(|h| *h = Some(host.clone()));
        let (tell, mut told) = unbounded_channel();
        let resized = tell.clone();
        let glass = self.glass.clone();
        let seen = Mutex::new(None);
        let frame = move || {
            let size = glass.size();
            if size != std::mem::replace(&mut *seen.lock().unwrap(), size) {
                drop(resized.send(None));
            }
            glass.wake();
        };
        // Kept by one of the two that follow.
        let frame = std::sync::Arc::new(frame);
        if self.film {
            let look = self.choice.look.get_untracked();
            let link = store::on_network(|| film::watch(host, look, move |news| {
                if news == News::Frame { frame() } else { drop(tell.send(Some(news))) }
            }));
            self.glass.show_film(link.film.clone());
            self.link.with(|l| *l = Some(Rc::new(Wire::Film(link))));
        } else {
            let link = store::on_network(|| host.screen(
                port(),
                auth.clone(),
                move |status| drop(tell.send(Some(News::Status(status)))),
                move || frame(),
            ));
            self.glass.show(link.screen.clone());
            self.link.with(|l| *l = Some(Rc::new(Wire::Shared(link))));
        }
        let desk = self.clone();
        spawn(async move {
            while let Some(news) = told.recv().await {
                match news {
                    Some(news) => desk.hears(news, &auth),
                    None => desk.resized(),
                }
            }
        });
    }

    /// A new size: the pointer starts where the computer has it, or in the
    /// middle.
    fn resized(&self) {
        self.count();
        // A window is fitted into its room by itself.
        if untracked(|| self.is_one()) {
            return;
        }
        if let Some((w, h)) = self.glass.size() {
            let (x, y) = self.pointed().unwrap_or((w * 0.5, h * 0.5));
            self.glass.point(x, y);
            self.near.set(false);
            self.glass.aim(self.around((w, h), self.whole((w, h))), true);
        }
    }

    fn hears(&self, news: News, auth: &ScreenAuth) {
        let (shows, cut) = (self.shows, self.cut);
        match news {
            News::Frame => {}
            // The finger knows better while it moves.
            News::Pointer(x, y) => {
                if self.moved.get().is_none_or(|at| at.elapsed() > Duration::from_millis(300)) {
                    self.glass.point(x, y);
                }
            }
            // The list shows what else there is.
            News::Stopped(Why::NoPhone) => {
                store::notice(t!("desk.fill.not"));
                if self.is_open() {
                    self.closes();
                }
            }
            News::Stopped(why) => {
                shows.set(Shows::Stopped(why));
                cut.set(None);
            }
            News::Quiet(since) if self.live() => cut.set(Some(since)),
            News::Quiet(_) => {}
            News::Hit => self.answered(true),
            News::Missed => {
                self.answered(false);
                store::notice(t!("desk.missed"));
            }
            News::Draft(draft) => self.draft.set(draft),
            News::Chooses(can) => self.chooses(can),
            News::Window(window) => self.turned(window),
            News::Says(what) => self.told(what),
            News::Status(status) => match status {
                // The last picture stays until there is a new one.
                ScreenStatus::Connecting if cut.with_untracked(Option::is_some) => {}
                ScreenStatus::Connecting => shows.set(Shows::Connecting),
                ScreenStatus::Live => {
                    shows.set(Shows::Live);
                    cut.set(None);
                    self.count();
                    if self.computer != "demo" && !self.film {
                        drop(keychain::write(&secret_id(&self.computer), &Auth::Password(auth.password.clone())));
                    }
                }
                // Copied there while it was in use from here.
                ScreenStatus::Clipboard(text) if self.film => drop(set_clipboard_text(text)),
                ScreenStatus::Clipboard(_) => {}
                ScreenStatus::Stalled if self.film && self.live() => {
                    cut.update(|cut| {
                        cut.get_or_insert_with(Instant::now);
                    });
                }
                ScreenStatus::Stalled => shows.set(Shows::Away),
                ScreenStatus::Failed(comet_core::Fault::AuthRefused) => {
                    shows.set(Shows::Wants(Some("desk.refused")));
                    cut.set(None);
                }
                ScreenStatus::Failed(fault) => {
                    log::info!("screen: {fault}");
                    shows.set(Shows::Closed("desk.off"));
                    cut.set(None);
                }
            },
        }
    }
}

/// What there is to look at at a computer. One that does not let one choose
/// shows its screen here.
pub fn page(computer: String) -> NavPage {
    let desk = Desk::new(computer);
    {
        let desk = desk.clone();
        effect(move || {
            desk.turn.get();
            desk.auth.with(|_| {});
            untracked(|| desk.connect());
        });
    }
    OPEN.with_borrow_mut(|open| open.push(desk.clone()));
    cleanup({
        let turn = desk.turn;
        move || OPEN.with_borrow_mut(|open| open.retain(|desk| desk.turn != turn))
    });
    // What was looked at was left.
    {
        let desk = desk.clone();
        effect(move || {
            if matches!(store::routes().last(), Some((_, store::Route::Desk { computer })) if *computer == desk.computer) {
                untracked(|| desk.leaves());
            }
        });
    }
    let can = desk.choice.can;
    let chosen = desk.clone();
    nav_page().child(
        when(move || can.get() != Some(false), move || choose::page(&chosen)).otherwise(move || screen(&desk)),
    )
}

/// What was chosen there, over it.
pub fn look(computer: &str) -> NavPage {
    let Some(desk) = OPEN.with_borrow(|open| open.iter().rev().find(|desk| desk.computer == computer).cloned()) else {
        return nav_page();
    };
    let (from, rests) = (desk.choice.from, desk.choice.rests);
    nav_page()
        // iOS closes a page that grew out of something when a finger pulls it
        // down, or two pinch it. Here fingers do that to scroll and to zoom:
        // so while it is open it did not grow out of anything.
        .ios_zoom_transition(move || if rests.get() { None } else { from.get() })
        .on_transition_end(move |closing: &bool| {
            if !closing {
                rests.set(true);
            }
        })
        .child(screen(&desk))
}

/// The picture with all that is over it.
fn screen(desk: &Desk) -> impl IntoElement + use<> {
    let shows = desk.shows;
    let field = element_ref();
    let typing = signal(false);
    let on_row = signal(false);
    let row_shown = animated_value(0.0);
    effect(move || {
        row_shown.spring(if on_row.get() || typing.get() { 1.0 } else { 0.0 }, spring(0.4, 0.8));
    });
    // Turned, the phone has other room, and so it has for something else.
    {
        let desk = desk.clone();
        effect(move || {
            let _ = (win(), safe_area());
            let one = desk.is_one();
            untracked(|| {
                if one {
                    desk.refit(true);
                } else if let Some(size) = desk.glass.size() {
                    let scale = desk.whole(size) * if desk.near.get_untracked() { NEAR } else { 1.0 };
                    desk.glass.aim(desk.around(size, scale), true);
                }
            });
        });
    }
    // The keyboard takes room: the picture makes way.
    {
        let desk = desk.clone();
        effect(move || {
            let (keyboard, row) = (keyboard_height().0, on_row.get());
            desk.below.set(if keyboard > 0.0 { keyboard + 62.0 } else { 0.0 });
            untracked(|| {
                if desk.is_one() {
                    desk.gives_way(keyboard, row);
                } else if desk.glass.size().is_some() {
                    desk.follow();
                }
            });
        });
    }
    // Something to write in was touched.
    {
        let (field, raise) = (field.clone(), desk.one.raise);
        effect(move || {
            if raise.get() > 0 && !typing.get_untracked() {
                field.focus();
            }
        });
    }
    // When the page was last clicked: that takes the keyboard from the field.
    let clicked = stored(None::<Instant>);
    let typed = {
        let desk = desk.clone();
        {
            let desk = desk.clone();
            crate::board::board(true, move || shows.with(|s| *s == Shows::Live), move |stroke| desk.stroke(stroke));
        }
        if on_mac() {
            let field = field.clone();
            effect(move || {
                if shows.with(|s| *s == Shows::Live) {
                    let field = field.clone();
                    spawn(async move { field.focus() });
                }
            });
        }
        typist(field.clone(), typing, "desk.typed", None, move || {
            on_mac() && clicked.get().is_some_and(|at| at.elapsed() < Duration::from_millis(400))
        }, {
            let desk = desk.clone();
            move || desk.any()
        }, move |typed| match typed {
            // Text waits for a connection if it has to; with ⌘ held they are
            // keys.
            Typed::Enter if !desk.any() => desk.send(ScreenInput::Type { gone: 0, text: "\n".into() }),
            Typed::Text(gone, text) if !desk.any() => desk.send(ScreenInput::Type { gone: gone as u32, text }),
            Typed::Enter => desk.press(ENTER),
            Typed::Text(gone, new) => {
                for _ in 0..gone {
                    desk.press(BACKSPACE);
                }
                for c in new.chars() {
                    if desk.any() {
                        desk.say(format!("{}{}", desk.signs(), c.to_uppercase()));
                    }
                    desk.press(keysym(c));
                }
            }
        })
    };
    let locked = desk.choice.locked;
    let live_now = move || shows.with(|s| *s == Shows::Live) && !locked.get();
    let glass = desk.glass.clone();
    let look = desk.choice.look;
    // Whoever leaves takes it along as it is.
    let kind = signal(look.get_untracked());
    effect(move || {
        let now = look.get();
        if now != Look::Choose {
            kind.set(now);
        }
    });
    let one = computed(move || matches!(kind.get(), Look::Window { .. }));
    let filled = computed(move || matches!(kind.get(), Look::Phone { .. }));
    let (barred, headed, carded) = (desk.clone(), desk.clone(), desk.clone());
    view()
        .flex_1()
        .bg(rgb(0x090A0D))
        .on_touch(move |e: &TouchEvent| {
            if e.phase == TouchPhase::Start {
                clicked.with(|at| *at = Some(Instant::now()));
            }
        })
        .child(
            if on_mac() { mouse(desk) } else { fingers(desk) }
                .absolute()
                .inset_0()
                .label(|| t!("desk.screen"))
                .child(gpu_view().renderer(move || Painter::new(glass.clone())).flex_1()),
        )
        .child(one::rings(desk))
        .child(shade(desk.cut))
        .child(typed)
        .child(choose::locked(desk))
        .child(stage().pointer_events(PointerEvents::BoxNone).child(dynamic(move || {
            if filled.get() {
                // It has it all in one strip below, while there is that.
                let headed = headed.clone();
                when(move || !live_now(), move || full::head(&headed)).into_element()
            } else if one.get() {
                one::head(&headed).into_element()
            } else {
                top_bar(&headed).into_element()
            }
        })))
        .child(hud(desk))
        .child(dynamic(move || state_card(&carded)))
        .child(when(move || live_now() && !on_mac(), move || {
            let (desk, field) = (barred.clone(), field.clone());
            dynamic(move || {
                let desk = desk.clone();
                let keys = Keys { field: field.clone(), typing, on_row, row_shown };
                if filled.get() {
                    full::controls(desk, keys, flat()).into_element()
                } else if one.get() {
                    one::controls(desk, keys, flat()).into_element()
                } else {
                    controls(desk, keys, flat()).into_element()
                }
            })
        }))
        .child(caption(desk))
        .child(standing(desk, shows))
}

/// Takes the mouse of a Mac: the computer's pointer is where this one is.
fn mouse(desk: &Desk) -> View {
    let wheel = stored((0.0_f32, 0.0_f32));
    // The button went down on the picture, with these modifiers.
    let ours = stored(None::<[bool; 4]>);
    let (hovered, scrolled, aside, desk) = (desk.clone(), desk.clone(), desk.clone(), desk.clone());
    let look = desk.choice.look;
    view()
        // The computer's own is drawn on the whole desktop.
        .cursor(move || if matches!(look.get(), Look::Window { .. }) { Cursor::Default } else { Cursor::None })
        .claim_touches(TouchClaim::on_start())
        .on_mouse_move(move |e: &MouseEvent| {
            if e.pressed_button.is_none() {
                let (x, y) = hovered.under((e.position.x.0, e.position.y.0));
                hovered.move_to(x, y, 0);
            }
        })
        .on_touch(move |e: &TouchEvent| {
            let Some(point) = e.points.first() else { return };
            let (x, y) = desk.under((point.location.x.0, point.location.y.0));
            match e.phase {
                TouchPhase::Start => {
                    if desk.is_on((x, y)) && !desk.stuck() {
                        let mods = [e.modifiers.cmd, e.modifiers.alt, e.modifiers.ctrl, e.modifiers.shift];
                        ours.with(|o| *o = Some(mods));
                        desk.hold(mods, true);
                        desk.move_to(x, y, 1);
                    }
                }
                _ if ours.get().is_none() => {}
                TouchPhase::Move => desk.move_to(x, y, 1),
                _ => {
                    desk.move_to(x, y, 0);
                    if let Some(mods) = ours.with(Option::take) {
                        desk.hold(mods, false);
                    }
                }
            }
        })
        .on_aux_click(move |e: &AuxClickEvent| {
            let (x, y) = aside.under((e.position.x.0, e.position.y.0));
            if !aside.is_on((x, y)) || aside.stuck() {
                return;
            }
            let button = if e.button == AuxClickButton::Right { 4 } else { 2 };
            aside.move_to(x, y, button);
            aside.move_to(x, y, 0);
        })
        .on_wheel(move |e: &WheelEvent| {
            let by = wheeled(e);
            if scrolled.film {
                scrolled.send(ScreenInput::Wheel { dx: by.0, dy: by.1 });
            } else {
                scrolled.act(Act::Scroll { by }, false, 0.0, wheel);
            }
        })
}

/// Takes the touches. The edge is left to the way back.
fn fingers(desk: &Desk) -> View {
    let state = Rc::new(std::cell::RefCell::new(Fingers::default()));
    let holding = stored(false);
    let wheel = stored((0.0_f32, 0.0_f32));
    let ours = stored(false);
    // What the fingers came down on is a window by itself.
    let one = stored(false);
    let last = stored(0.0_f64);
    let desk = desk.clone();
    // Whoever claims a touch keeps the system from going back with it.
    let claim = TouchClaim::on_start().ask(|ask: &ClaimRequest| {
        if ask.event.page.x.0 > EDGE {
            ask.claim();
        }
    });
    view().claim_touches(claim).on_touch(move |e: &TouchEvent| {
        let at: Vec<_> = e.points.iter().map(|p| (p.page.x.0, p.page.y.0)).collect();
        let act = match e.phase {
            TouchPhase::Start => {
                let mut caught = false;
                // Two fingers may come in one event, as they may leave in one.
                if e.points.iter().all(|p| p.changed) {
                    ours.with(|o| *o = at.iter().all(|(x, _)| *x > EDGE));
                    wheel.with(|w| *w = (0.0, 0.0));
                    one.with(|o| *o = untracked(|| desk.is_one()));
                    desk.one.begins();
                    *state.borrow_mut() = if one.get() { Fingers::on_page() } else { Fingers::default() };
                    // Any finger stops what still scrolls.
                    if let Some(flung) = desk.flung.with(Option::take) {
                        desk.send(ScreenInput::Halt);
                        caught = flung.catches(Instant::now());
                    }
                }
                if at.len() == 1 {
                    let (rests, desk, since) = (state.clone(), desk.clone(), e.timestamp);
                    if ours.get() {
                        spawn(async move {
                            timer(HOLD).await;
                            let Some(at) = rests.borrow_mut().hold(since) else { return };
                            if desk.stuck() {
                                return;
                            }
                            buzz();
                            holding.with(|h| *h = true);
                            if one.get() {
                                desk.grips(at);
                            } else if desk.direct.get_untracked() {
                                let (x, y) = desk.under(at);
                                desk.move_to(x, y, 1);
                            } else {
                                desk.pointer(1);
                            }
                        });
                    }
                }
                let act = state.borrow_mut().touch(&at, e.timestamp);
                if caught {
                    state.borrow_mut().caught();
                }
                act
            }
            TouchPhase::Move => state.borrow_mut().touch(&at, e.timestamp),
            TouchPhase::End => {
                let stay: Vec<_> = e.points.iter().filter(|p| !p.changed).map(|p| (p.page.x.0, p.page.y.0)).collect();
                state.borrow_mut().lift(&stay, e.timestamp)
            }
            _ => state.borrow_mut().cancel(),
        };
        let took = e.timestamp - last.with(|l| std::mem::replace(l, e.timestamp));
        if let (Some(act), true) = (act, ours.get()) {
            if act == Act::Release {
                holding.with(|h| *h = false);
            }
            if one.get() {
                let count = at.len().max(1) as f32;
                let middle = at.iter().fold((0.0, 0.0), |sum, at| (sum.0 + at.0 / count, sum.1 + at.1 / count));
                return desk.touches(act, (!at.is_empty()).then_some(middle));
            }
            desk.act(act, holding.get(), took, wheel);
        }
    })
}

/// A round button of glass for a dark picture.
fn knob(src: ImageAsset, label: &'static str, size: f32, lit: impl Fn() -> bool + 'static) -> View {
    knob_of(icon(src, 20.0, WHITE), label, size, lit)
}

fn knob_of(face: impl IntoElement, label: &'static str, size: f32, lit: impl Fn() -> bool + 'static) -> View {
    view()
        .size(px(size))
        .rounded(px(size / 2.0))
        .items_center()
        .justify_center()
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular.interactive())
        .bg(move || if lit() { LIT } else { AdaptiveColor::new(rgba(0x464B5A99), rgba(0x464B5A99)) })
        .role(AccessibilityRole::Button)
        .label(move || t!(label))
        .child(face)
}

fn top_bar(desk: &Desk) -> impl IntoElement + use<> {
    let (name, route) = (desk.name.clone(), desk.route.clone());
    let (whole, desk) = (desk.clone(), desk.clone());
    let (film, displays, choice) = (desk.film, desk.displays, desk.choice);
    let menu = menu(22.5)
        .items(move || {
            let mut items = Vec::new();
            if let Some(window) = choice.under.get().and_then(|id| choice.of(id)) {
                items.push(MenuButtonItem::new(format!("window {}", window.id), t!("desk.only", name = title(&window))).icon("macwindow"));
            }
            items.extend([
                if film {
                    MenuButtonItem::new("paste", t!("desk.paste", device = device())).icon("doc.on.clipboard")
                } else {
                    MenuButtonItem::new("type", t!("desk.type", device = device())).icon("doc.on.clipboard")
                },
                MenuButtonItem::new("lock", t!("desk.lock")).icon("lock"),
            ]);
            let (shown, all) = displays.get();
            if all.len() > 1 {
                let one = |(at, d): (usize, Display)| {
                    let name = if d.built_in { t!("desk.display.own") } else { t!("desk.display", n = at + 1) };
                    MenuButtonItem::new(format!("display {}", d.id), name).checked(d.id == shown)
                };
                items.push(MenuButtonItem::section(t!("desk.displays"), all.into_iter().enumerate().map(one)).single_selection(true));
            }
            let again = MenuButtonItem::new("again", t!("common.reconnect")).icon("arrow.clockwise");
            let password = (!film).then(|| MenuButtonItem::new("password", t!("desk.password.other")).icon("key"));
            items.push(MenuButtonItem::section("", password.into_iter().chain([again])));
            items
        })
        .accessibility_label(|| Some(t!("common.more").into()))
        .on_select(move |what: &SharedString| match &**what {
            "paste" | "lock" if desk.stuck() => {}
            "type" => {
                let (desk, copied) = (desk.clone(), clipboard_text());
                spawn(async move {
                    for c in copied.await.chars().take(4000) {
                        desk.press(keysym(c));
                    }
                });
            }
            "paste" => desk.pastes(),
            "lock" => desk.locks(),
            other if let Some(id) = other.strip_prefix("display ").and_then(|id| id.parse().ok()) => {
                desk.send(ScreenInput::Show(id));
            }
            other if let Some(id) = other.strip_prefix("window ").and_then(|id| id.parse().ok()) => desk.opens(id),
            "password" => {
                forget(&desk.computer);
                store::pop();
                store::notice(t!("desk.password.gone"));
            }
            _ => store::again(&desk.computer),
        })
        .child(knob(DOTS, "common.more", 45.0, || false));
    let title = view()
        .flex_1()
        .items_center()
        .opacity(|| if flat() { 0.0_f32 } else { 1.0 })
        .pointer_events(PointerEvents::None)
        .child(text(name).number_of_lines(1).text_size(px(16.0)).font_weight(FontWeight::SEMIBOLD).text_color(WHITE))
        .child(text(move || route.get()).number_of_lines(1).text_size(px(13.0)).text_color(GRAY));
    bar(&whole, choice.can.get_untracked() == Some(true), title, menu)
}

/// Over the upper edge: the way out, `title` and `menu`. There may be a page
/// below to go back to.
fn bar(desk: &Desk, below: bool, title: impl IntoElement, menu: impl IntoElement) -> View {
    let desk = desk.clone();
    let out = if below { knob(BACK, "common.back", 45.0, || false) } else { knob(CLOSE, "common.end_control", 45.0, || false) };
    view()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .pointer_events(PointerEvents::BoxNone)
        .pt(move || px(top_edge()))
        .child(when(|| !flat(), || {
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .bg_linear_to_b()
                .gradient_from(rgba(0x090A0DDB))
                .gradient_via(rgba(0x090A0D99))
                .gradient_via_position(Percentage(0.6))
                .gradient_to(rgba(0x090A0D00))
        }))
        .child(handle())
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(48.0))
                .px(move || px(if flat() { 6.0 } else { 16.0 }))
                .pointer_events(PointerEvents::BoxNone)
                .child(out.on_press(move || desk.closes()))
                .child(title)
                .child(menu),
        )
}

fn leave_button(computer: String) -> View {
    view()
        .h(px(44.0))
        .px(px(20.0))
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .on_press(move || store::leave_desk(&computer))
        .child(text(|| t!("desk.leave")).text_size(px(16.0)).text_color(GRAY))
}

/// The main button of a card that is dark whatever the phone's look is.
fn go_button(label: &'static str, ready: impl Fn() -> bool + Copy + 'static, press: impl Fn() + 'static) -> View {
    view()
        .w_full()
        .h(px(54.0))
        .mt(px(10.0))
        .rounded(px(27.0))
        .items_center()
        .justify_center()
        .bg(move || if ready() { LIT } else { AdaptiveColor::rgb(0x39393D, 0x39393D) })
        .active(|s| s.opacity(0.8))
        .role(AccessibilityRole::Button)
        .on_press(press)
        .child(
            text(move || t!(label))
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || if ready() { WHITE } else { GRAY }),
        )
}

/// Darkens a picture that stands still.
fn shade(cut: Signal<Option<Instant>>) -> impl IntoElement {
    let dark = animated_value(0.0);
    effect(move || {
        dark.timing(if cut.with(Option::is_some) { 1.0 } else { 0.0 }, 220.0, Easing::EaseOut);
    });
    view().absolute().inset_0().pointer_events(PointerEvents::None).bg(rgba(0x090A0D8C)).bind_opacity(&dark)
}

/// Over a picture that stands still: since when, and what is done about it.
/// It shakes when something is tried that cannot be done now.
fn standing(desk: &Desk, shows: Signal<Shows>) -> impl IntoElement {
    let (cut, tried, host) = (desk.cut, desk.tried, desk.host);
    let (light, aside) = (animated_value(0.0), animated_value(0.0));
    let there = signal(false);
    // For how many seconds; none when it moves again.
    let seconds = signal(None::<u64>);
    effect(move || {
        let Some(since) = cut.get() else {
            if there.get_untracked() {
                seconds.set(None);
                let back = shows.with_untracked(|s| *s == Shows::Live);
                spawn(async move {
                    timer(Duration::from_millis(if back { 900 } else { 0 })).await;
                    light.timing(0.0, 180.0, Easing::EaseIn);
                    timer(Duration::from_millis(180)).await;
                    there.set(false);
                });
            }
            return;
        };
        there.set(true);
        light.spring(1.0, spring(0.42, 0.8));
        // Ends with this run: a later one has its own.
        spawn(async move {
            loop {
                seconds.set(Some(since.elapsed().as_secs()));
                timer(Duration::from_millis(250)).await;
            }
        });
    });
    effect(move || {
        if tried.get() > 0 {
            aside.set(-9.0);
            aside.spring(0.0, spring(0.2, 0.22));
        }
    });
    let still = move || seconds.with(Option::is_some);
    let since = move || {
        let seconds = seconds.get().unwrap_or_default();
        let ago = if seconds < 60 { t!("desk.seconds_ago", n = seconds) } else { home::ago(seconds) };
        t!("desk.stuck.since", ago = ago)
    };
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone)
        .pb_keyboard()
        .child(when(move || there.get(), move || {
            view()
                .flex_row()
                .items_center()
                .h(px(62.0))
                .pl(px(22.0))
                .pr(move || px(if still() { 10.0 } else { 22.0 }))
                .gap(px(14.0))
                .rounded(px(31.0))
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular)
                .bg(rgba(0x464B5AB8))
                .bind_opacity(&light)
                .bind_scale(&light.interpolate(&[0.0, 1.0], &[0.84, 1.0]))
                .bind_translate_x(&aside)
                .child(
                    view()
                        .child(
                            text(move || if still() { t!("desk.stuck") } else { t!("desk.back") })
                                .text_size(px(15.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(WHITE),
                        )
                        .child(when(still, move || text(since).text_size(px(13.0)).text_color(GRAY))),
                )
                .child(when(still, move || {
                    view()
                        .h(px(42.0))
                        .min_w(px(64.0))
                        .px(px(17.0))
                        .rounded(px(21.0))
                        .items_center()
                        .justify_center()
                        .bg(rgba(0xFFFFFF2B))
                        .active(|s| s.opacity(0.6))
                        .role(AccessibilityRole::Button)
                        .on_press(move || {
                            buzz();
                            host.with(|h| if let Some(host) = h { host.check() });
                        })
                        .child(text(|| t!("common.try_again")).text_size(px(15.0)).font_weight(FontWeight::MEDIUM).text_color(WHITE))
                }))
        }))
}

/// What was typed and is not there yet, over the keys. When what it was typed
/// for is gone, it goes where the cursor is now, or nowhere.
fn caption(desk: &Desk) -> impl IntoElement {
    let (draft, desk) = (desk.draft, desk.clone());
    let light = animated_value(0.0);
    let (there, seen) = (signal(false), signal(Draft::default()));
    let since = stored(None::<Instant>);
    effect(move || {
        let now = draft.get();
        let gone = now.text.is_empty();
        let wait = match now.waits {
            _ if gone => {
                since.with(|s| *s = None);
                LINGERS
            }
            Waits::Word if !there.get_untracked() => {
                SOON.saturating_sub(since.with(|s| *s.get_or_insert_with(Instant::now)).elapsed())
            }
            _ => Duration::ZERO,
        };
        spawn(async move {
            if !wait.is_zero() {
                timer(wait).await;
            }
            if !gone {
                seen.set(now);
                there.set(true);
                light.spring(1.0, spring(0.36, 0.8));
            } else if there.get_untracked() {
                light.timing(0.0, 160.0, Easing::EaseIn);
                timer(Duration::from_millis(160)).await;
                there.set(false);
            }
        });
    });
    let waits = move || seen.with(|d| d.waits);
    let knob = |src: ImageAsset, label: &'static str, color: AdaptiveColor| {
        view()
            .size(px(38.0))
            .rounded(px(19.0))
            .items_center()
            .justify_center()
            .bg(color)
            .active(|s| s.opacity(0.6))
            .role(AccessibilityRole::Button)
            .label(move || t!(label))
            .child(icon(src, 17.0, WHITE))
    };
    view()
        .absolute()
        .left_0()
        .right_0()
        // Over the row of keys, and what is still being composed.
        .bottom(move || {
            let safe = safe_area().bottom.0;
            px(match () {
                () if on_mac() => 24.0,
                () if keyboard_height() > px(0.0) => 104.0,
                () if flat() => safe.max(8.0) + 54.0,
                () => safe + 116.0,
            })
        })
        .mb_keyboard()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(when(move || there.get(), move || {
            let (sends, drops) = (desk.clone(), desk.clone());
            view()
                .flex_row()
                .items_center()
                .h(move || px(if waits() == Waits::Word { 42.0 } else { 56.0 }))
                .max_w(move || win().width - px(32.0))
                .pl(px(20.0))
                .pr(move || px(if waits() == Waits::Place { 9.0 } else { 20.0 }))
                .gap(px(8.0))
                .rounded(px(28.0))
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular)
                .bg(rgba(0x3E4250CC))
                .bind_opacity(&light)
                .bind_scale(&light.interpolate(&[0.0, 1.0], &[0.8, 1.0]))
                .child(
                    view()
                        .flex_shrink(1.0)
                        .child(
                            text(move || seen.with(|d| d.text.clone()))
                                .number_of_lines(1)
                                .text_overflow(EllipsizeMode::Head)
                                .text_size(px(17.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(WHITE),
                        )
                        .child(when(move || waits() != Waits::Word, move || {
                            text(move || if waits() == Waits::Place { t!("desk.draft.place") } else { t!("desk.draft.later") })
                                .number_of_lines(1)
                                .text_size(px(13.0))
                                .text_color(GRAY)
                        })),
                )
                .child(when(move || waits() == Waits::Place, move || {
                    let (sends, drops) = (sends.clone(), drops.clone());
                    view()
                        .flex_row()
                        .gap(px(6.0))
                        .child(knob(CLOSE, "desk.draft.drop", AdaptiveColor::new(rgba(0xFFFFFF2B), rgba(0xFFFFFF2B))).on_press(move || {
                            buzz();
                            drops.send(ScreenInput::Kept { goes: false });
                        }))
                        .child(knob(SEND, "common.send", LIT).on_press(move || {
                            if !sends.stuck() {
                                buzz();
                                sends.send(ScreenInput::Kept { goes: true });
                            }
                        }))
                }))
        }))
}

/// What was pressed, for a moment, or as long as a modifier is held.
fn hud(desk: &Desk) -> impl IntoElement {
    let (said, held) = (desk.said, desk.held);
    let light = animated_value(0.0);
    let line = signal(String::new());
    effect(move || {
        let (turn, last) = said.get();
        let signs: String = held.with(|h| h.iter().zip(MODS).filter(|(h, _)| **h != Hold::Off).map(|(_, m)| m.0).collect());
        if !signs.is_empty() {
            line.set(signs);
            light.spring(1.0, spring(0.36, 0.8));
        } else if turn > 0 && !last.is_empty() {
            line.set(last);
            light.spring(1.0, spring(0.36, 0.8));
            // Ends with this run: a later one has its own.
            spawn(async move {
                timer(Duration::from_millis(900)).await;
                light.timing(0.0, 180.0, Easing::EaseIn);
            });
        } else {
            light.timing(0.0, 180.0, Easing::EaseIn);
        }
    });
    view()
        .absolute()
        .left_0()
        .right_0()
        .top(move || px(top_edge() + if flat() { 8.0 } else { 60.0 }))
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(
            view()
                .h(px(46.0))
                .min_w(px(58.0))
                .px(px(20.0))
                .rounded(px(23.0))
                .items_center()
                .justify_center()
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular)
                .bg(rgba(0x3E4250BD))
                .bind_opacity(&light)
                .bind_scale(&light.interpolate(&[0.0, 1.0], &[0.7, 1.0]))
                .child(
                    text(move || line.get())
                        .text_size(px(21.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(WHITE),
                ),
        )
}

/// What the keyboard and the row over it are shown by.
#[derive(Clone)]
struct Keys {
    field: ElementRef,
    typing: Signal<bool>,
    on_row: Signal<bool>,
    row_shown: AnimatedValue,
}

impl Keys {
    fn turn(&self) {
        tick();
        if self.typing.get_untracked() { dismiss_keyboard() } else { self.field.focus() }
    }

    /// The buttons below are behind the keyboard.
    fn covers(&self) -> bool {
        self.typing.get() || keyboard_height() > px(0.0)
    }

    fn command(&self) -> View {
        let on_row = self.on_row;
        knob(COMMAND, "desk.shortcuts", 48.0, move || on_row.get()).on_press(move || {
            buzz();
            on_row.update(|on| *on = !*on);
        })
    }

    fn keyboard(&self) -> View {
        let keys = self.clone();
        knob(KEYBOARD, "common.keyboard", 48.0, || false).on_press(move || keys.turn())
    }
}

fn controls(desk: Desk, keys: Keys, flat: bool) -> impl IntoElement + use<> {
    let (direct, near) = (desk.direct, desk.near);
    let slide = animated_value(0.0);
    effect(move || {
        slide.spring(if direct.get() { 1.0 } else { 0.0 }, spring(0.42, 0.82));
    });
    let way = |src: ImageAsset, label: &'static str, on: bool| {
        view()
            .w(px(52.0))
            .h(px(42.0))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(move || t!(label))
            .on_press(move || {
                buzz();
                direct.set(on);
            })
            .child(icon(src, 20.0, WHITE))
    };
    let zoom = desk.clone();
    let (covers, seen) = (keys.clone(), keys.clone());
    let edge = if flat { 5.0 } else { 28.0 };
    // Beside a lying picture they stand, in a line under a standing one.
    let line = move || if flat { view().flex_col().items_center() } else { view().flex_row() };
    let over = if flat { AnimationOutput::Numbers(vec![0.0, 42.0]) } else { AnimationOutput::Numbers(vec![0.0, 52.0]) };
    let drop = slide.interpolate_with(&[0.0, 1.0], over, Interpolation::default());
    let lit = view().absolute().left(px(3.0)).top(px(3.0)).w(px(52.0)).h(px(42.0)).rounded(px(21.0)).bg(rgba(0xFFFFFF33));
    let lit = if flat { lit.bind_translate_y(&drop) } else { lit.bind_translate_x(&drop) };
    stage()
        .pointer_events(PointerEvents::BoxNone)
        .child(
            view()
                .absolute()
                .left(px(edge))
                .right(px(edge))
                .bottom(px((safe_area().bottom.0 - 3.0).max(12.0)))
                .flex_row()
                .items_end()
                .justify_between()
                .pointer_events(move || if covers.covers() { PointerEvents::None } else { PointerEvents::BoxNone })
                .opacity(move || if seen.covers() { 0.0_f32 } else { 1.0 })
                .transition_opacity()
                .duration(180.0)
                .child(
                    line()
                        .p(px(3.0))
                        .rounded(px(24.0))
                        .backdrop_blur(px(20.0))
                        .glass_effect(GlassEffect::Regular)
                        .bg(rgba(0x464B5A99))
                        .child(lit)
                        .child(way(CURSOR, "desk.trackpad", false))
                        .child(way(HAND, "desk.touch", true)),
                )
                .child(
                    line()
                        .gap(px(12.0))
                        .child(keys.command())
                        .child(knob_of(
                            dynamic(move || icon(if near.get() { SHRINK } else { ZOOM }, 20.0, WHITE)),
                            "desk.zoom",
                            48.0,
                            || false,
                        ).on_press(move || {
                            buzz();
                            zoom.fit(!near.get_untracked());
                        }))
                        .child(keys.keyboard()),
                ),
        )
        .child(row(desk, keys, flat))
}

/// The keys a phone lacks. With a modifier held the middle turns to what is
/// most done with it.
fn row(desk: Desk, keys: Keys, flat: bool) -> impl IntoElement + use<> {
    let Keys { typing, on_row, row_shown: shown, .. } = keys;
    let held = desk.held;
    let functions = signal(false);
    let tapped = stored([None::<std::time::Instant>; 4]);
    let on = move || on_row.get() || typing.get();
    effect(move || {
        if !on() {
            held.set([Hold::Off; 4]);
            functions.set(false);
        }
    });
    let group = || {
        view()
            .flex_row()
            .h(px(46.0))
            .rounded(px(23.0))
            .backdrop_blur(px(20.0))
            .glass_effect(GlassEffect::Regular)
            .bg(rgba(0x3E4250BD))
    };
    let mods = group().px(px(4.0)).child((0..4).map(|at| {
        let hold = computed(move || held.with(|h| h[at]));
        view()
            .w(px(38.0))
            .h(px(46.0))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(MODS[at].1)
            .on_press(move || {
                let quick = tapped.with(|t| {
                    t[at].replace(std::time::Instant::now()).is_some_and(|t| t.elapsed() < Duration::from_millis(350))
                });
                let next = match (held.with_untracked(|h| h[at]), quick) {
                    (Hold::Off, _) => Hold::Once,
                    // Twice, quickly: it stays.
                    (Hold::Once, true) => Hold::Locked,
                    _ => Hold::Off,
                };
                if next == Hold::Locked { buzz() } else { tick() }
                functions.set(false);
                held.update(|h| h[at] = next);
            })
            .child(when(move || hold.get() != Hold::Off, || {
                view().absolute().top(px(4.0)).bottom(px(4.0)).left(px(1.0)).right(px(1.0)).rounded(px(16.0)).bg(LIT)
            }))
            .child(when(move || hold.get() == Hold::Locked, || {
                view().absolute().bottom(px(8.0)).w(px(12.0)).h(px(2.0)).rounded(px(1.0)).bg(WHITE)
            }))
            .child(
                sign(MODS[at].0, 17.0)
                    .text_color(WHITE),
            )
    }).collect::<Vec<_>>());
    let which = computed(move || caps(held.get().map(|h| h != Hold::Off), functions.get()));
    let pressing = desk.clone();
    let middle = group().flex_1().child(fades(
        scroll()
            .horizontal()
            .scrollbar(ScrollbarSetting::Hidden)
            .keyboard_taps(KeyboardTaps::Always)
            .child(view().flex_row().pl(px(4.0)).pr(px(20.0)).child(dynamic(move || {
                which
                    .get()
                    .iter()
                    .enumerate()
                    .map(|(at, (face, does, sym))| {
                        let desk = pressing.clone();
                        // They come in one after the other.
                        let come = animated_value(0.0);
                        spawn(async move {
                            timer(Duration::from_millis(22 * at.min(5) as u64)).await;
                            come.spring(1.0, spring(0.3, 0.8));
                        });
                        view()
                            .min_w(px(if does.is_empty() { 40.0 } else { 48.0 }))
                            .h(px(46.0))
                            .px(px(8.0))
                            .items_center()
                            .justify_center()
                            .active(|s| s.opacity(0.45))
                            .role(AccessibilityRole::Button)
                            .label(move || if does.is_empty() { face_of(face) } else { t!("desk.key.does", does = t!(does), key = face_of(face)) })
                            .on_press(move || {
                                tick();
                                if *sym == 0 {
                                    return functions.update(|f| *f = !*f);
                                }
                                desk.say(format!("{}{}", desk.signs(), face_of(face)));
                                desk.press(*sym);
                            })
                            .child(
                                view()
                                    .items_center()
                                    .bind_opacity(&come)
                                    .bind_translate_y(&come.interpolate(&[0.0, 1.0], &[10.0, 0.0]))
                                    .child(
                                        text(move || face_of(face))
                                            .number_of_lines(1)
                                            .text_size(px(if does.is_empty() { 15.0 } else { 16.0 }))
                                            .text_color(WHITE),
                                    )
                                    .child((!does.is_empty()).then(|| {
                                        text(move || t!(does))
                                            .number_of_lines(1)
                                            .text_size(px(10.5))
                                            .text_color(AdaptiveColor::rgb(0xD3D5DC, 0xD3D5DC))
                                    })),
                            )
                    })
                    .collect::<Vec<_>>()
            }))),
    ));
    let arrows = desk.clone();
    let turn = Rc::new(move |key: Key| {
        let (sign, sym) = match key {
            Key::ArrowUp => ("↑", UP),
            Key::ArrowDown => ("↓", DOWN_KEY),
            Key::ArrowLeft => ("←", LEFT),
            _ => ("→", RIGHT),
        };
        tick();
        if arrows.any() {
            arrows.say(format!("{}{sign}", arrows.signs()));
        }
        arrows.press(sym);
    });
    view()
        .absolute()
        .left(px(if flat { SIDE + 4.0 } else { 8.0 }))
        .right(px(if flat { SIDE + 4.0 } else { 8.0 }))
        .bottom(move || px(if keyboard_height() > px(0.0) { 8.0 } else if flat { safe_area().bottom.0.max(8.0) } else { safe_area().bottom.0 + 60.0 }))
        .mb_keyboard()
        .flex_row()
        .gap(px(7.0))
        .pointer_events(move || if on() { PointerEvents::BoxNone } else { PointerEvents::None })
        .bind_opacity(&shown.interpolate(&[0.0, 0.2, 0.9], &[0.0, 0.0, 1.0]))
        .bind_translate_y(&shown.interpolate(&[0.0, 1.0], &[70.0, 0.0]))
        .bind_scale(&shown.interpolate(&[0.0, 1.0], &[0.92, 1.0]))
        .child(mods)
        .child(middle)
        .child(group().items_center().child(stick(turn, WHITE)).child(when(
            // Under the row there is one already, unless the keyboard is.
            move || typing.get() && held.with(|h| h.iter().all(|h| *h == Hold::Off)),
            move || {
                let keys = keys.clone();
                view()
                    .w(px(40.0))
                    .h(px(46.0))
                    .items_center()
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .label(|| t!("common.system_keyboard"))
                    .on_press(move || keys.turn())
                    .child(icon(KEYBOARD, 20.0, WHITE))
            },
        )))
}

/// Where there is no picture: what to do about it.
fn state_card(desk: &Desk) -> AnyElement {
    let (shows, auth, turn) = (desk.shows, desk.auth, desk.turn);
    let slab = || {
        view()
            .mx(px(20.0))
            .w_full()
            .max_w(px(350.0))
            .p(px(22.0))
            .rounded(px(34.0))
            .bg(rgb(0x1C1D22))
            .items_center()
            .gap(px(8.0))
    };
    let title = |line: &'static str| {
        text(move || t!(line)).text_center().text_size(px(19.0)).font_weight(FontWeight::SEMIBOLD).text_color(WHITE)
    };
    let hint = |line: &'static str| {
        text(move || t!(line)).text_center().text_size(px(15.0)).line_height(px(22.0)).text_color(GRAY)
    };
    let inside = match shows.get() {
        Shows::Live => return view().pointer_events(PointerEvents::None).into_element(),
        Shows::Connecting => title("desk.opening").into_element(),
        Shows::Away => title("desk.lost").into_element(),
        Shows::Stopped(Why::Ended) => slab()
            .child(title("desk.ended"))
            .child(go_button("common.reconnect", || true, move || turn.update(|t| *t += 1)))
            .child(leave_button(desk.computer.clone()))
            .into_element(),
        Shows::Stopped(Why::Stuck) => {
            let desk = desk.clone();
            slab()
                .child(title("desk.no_recording"))
                .child(hint("desk.no_recording.how"))
                .child(go_button("desk.no_recording.mend", || true, move || {
                    shows.set(Shows::Connecting);
                    desk.send(ScreenInput::Ask(DeskDoes::Mend));
                }))
                .into_element()
        }
        Shows::Stopped(why) => {
            let (what, how) = match why {
                Why::MayNotSee => ("desk.not_allowed", "desk.not_allowed.how"),
                Why::Paused => ("common.paused", "desk.paused.how"),
                Why::NoDisplay => ("desk.no_display", "desk.no_display.how"),
                Why::Failed | Why::Ended | Why::NoPhone | Why::Stuck => ("desk.no_picture", "desk.no_picture.how"),
            };
            slab().child(title(what)).child(hint(how)).into_element()
        }
        Shows::Closed(why) => slab()
            .child(title(why))
            .child(hint("desk.off.how"))
            .child(go_button("common.try_again", || true, move || turn.update(|t| *t += 1)))
            .into_element(),
        Shows::Wants(wrong) => {
            let (name, word) = (signal(desk.user.clone()), signal(String::new()));
            let ready = move || word.with(|w| !w.is_empty());
            let go = move || {
                if ready() {
                    auth.set(Some(ScreenAuth { user: name.get_untracked().trim().to_owned(), password: word.get_untracked() }));
                }
            };
            let line = |value: Signal<String>, label: &'static str| {
                input()
                    .value(move || value.get())
                    .on_change(move |t: &str| value.set(t.to_owned()))
                    .auto_capitalize(AutoCapitalize::None)
                    .auto_correct(false)
                    .placeholder(move || t!(label))
                    .label(move || t!(label))
                    .w_full()
                    .h(px(50.0))
                    .px(px(18.0))
                    .rounded(px(25.0))
                    .bg(rgb(0x2C2D33))
                    .text_size(px(16.5))
                    .text_color(WHITE)
            };
            slab()
                .child(title("desk.sign_in"))
                .child(hint("desk.sign_in.how"))
                .child(line(name, "common.user").mt(px(10.0)))
                .child(line(word, "desk.sign_in.password").masked(true).on_submit(move |_: &str| go()))
                .child(wrong.map(|w| text(move || t!(w)).text_size(px(14.0)).text_color(rgb(0xFF7A6B))))
                .child(go_button("desk.sign_in.go", ready, go))
                .into_element()
        }
    };
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone)
        .pb_keyboard()
        .child(inside)
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_careful_finger_is_exact_and_a_quick_one_goes_far() {
        // The same at 60 and at 120 events a second.
        assert!((reach(0.5, 16.7) - reach(0.25, 8.35)).abs() < 0.001);
        assert!(reach(0.5, 16.7) < 0.4);
        assert!(reach(20.0, 16.7) > 1.9);
        // The first after a rest is no leap.
        assert!(reach(1.0, 2000.0) < 0.4);
    }

    #[test]
    fn keys_follow_the_modifiers() {
        assert_eq!(caps([false; 4], false)[0].0, "esc");
        assert_eq!(caps([false; 4], true).len(), 13);
        assert!(caps([true, false, false, false], true).iter().any(|c| t!(c.1) == "复制"));
        // One nobody uses keeps the plain keys.
        assert_eq!(caps([true, true, true, true], false), PLAIN);
    }
}
