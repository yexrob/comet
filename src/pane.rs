//! A tab: its panes side by side, each its agent's conversation or its
//! terminal. Both are the same live session, so going from one to the other
//! changes nothing there.

use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use comet_core::{
    AGENTS, AgentState, Pane, PaneRef, Session, Tab,
    chat::{
        Body, Question, Talk,
        ask::{Ask, ask},
        menu,
        form::{self, Pick, Press, Shown},
    },
    host::Phase,
    pane::{PaneEvent, PaneInput},
};
use comet_term::{Key, Mods, Out, Term, TermOptions, Theme, Touched, render::Painter};
use nsh_base::{MenuButtonItem, nav_page};
use nsh_core::{
    GlassEffect, TouchEvent, TouchPhase,
    element::{AdaptiveColor, ElementRef, NavPage, Owner, PanActivation, PanEvent, SignalEquals, Spring, signal_with, untracked},
    prelude::*,
};
use nsh_gpu::GpuViewExt;
use tokio::sync::{
    Mutex,
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    watch,
};

use crate::{
    artifact::{self, Sight}, chat, keys, overview, prefs,
    room::{self, Load, Room},
    spread::{self, Spread},
    store::{self, Route, network},
    typist::{Typed, typist},
    usage::{self, Shelf},
    ui::*,
    words::t,
};

/// One pane of a tab that is on screen.
#[derive(Clone)]
pub struct Open {
    pub computer: String,
    pub at: PaneRef,
    pub talk: Signal<Option<Talk>>,
    pub room: Room,
    pub input: Signal<Option<UnboundedSender<PaneInput>>>,
    pub stalled: Signal<bool>,
    /// What its agent waits for.
    pub ask: Signal<Option<Ask>>,
    /// The list of what the agent made is open.
    pub files: Signal<bool>,
    /// What of the work in the background is looked at.
    pub side: Signal<Option<comet_core::chat::Beside>>,
    pub term: Term,
}

impl Open {
    /// Types a line and Return. As a paste where the program knows of
    /// pastes, so that a line break inside does not send half of it.
    pub fn say(&self, line: &str) {
        // Codex offers names for a last word like that, and Return would
        // choose one of them instead of sending.
        let named = line.split_whitespace().next_back().is_some_and(|w| w.starts_with(['@', '$']) || w.contains("@\"") || line.ends_with('"'));
        let line = if named && self.is_codex() { &format!("{} ", line.trim_end()) } else { line };
        let mut bytes = self.term.encode_paste(line);
        bytes.push(b'\r');
        self.bytes(bytes);
    }

    fn is_codex(&self) -> bool {
        Glyph::of(Some(&untracked(|| agent_of(self)))) == Glyph::Codex
    }

    /// Has Claude Code read at once what waits for it: a command that runs
    /// goes on in the background, a thought starts over with the words. It
    /// says on its screen when there is something to do that for. The
    /// person is told if that did not work.
    pub fn steer(&self) {
        if self.room.steers.with(|s| std::mem::replace(s, true)) {
            return;
        }
        let open = self.clone();
        store::owned(async move {
            let done = open.steered().await;
            open.room.steers.try_with(|s| *s = false);
            // Its page was left.
            if open.input.try_get().is_none() {
                return;
            }
            let waits = |t: &Talk| t.items.iter().any(|i| matches!(i.body, Body::User { queued: true, .. }));
            if !done && open.room.talk.with_untracked(|t| t.as_ref().is_some_and(waits)) {
                store::notice(t!("chat.queued.stuck"));
            }
        });
    }

    async fn steered(&self) -> bool {
        // The keys may get lost, or come before it listens.
        for _ in 0..3 {
            let mut shown = false;
            for _ in 0..40 {
                timer(Duration::from_millis(120)).await;
                if self.input.try_get().is_none() {
                    return false;
                }
                let screen = self.term.screen_text();
                // It reads them by itself when it is done with that.
                if menu::compacts(&screen) {
                    return true;
                }
                shown = menu::can_send_now(&screen);
                if shown {
                    break;
                }
            }
            if !shown {
                return false;
            }
            self.bytes(vec![0x18, 0x13]);
            for _ in 0..25 {
                timer(Duration::from_millis(120)).await;
                if !menu::can_send_now(&self.term.screen_text()) {
                    return true;
                }
            }
        }
        false
    }

    /// The same, with pictures. Each path is a paste of its own: agents
    /// know one of those for a picture, and need a moment to read it.
    pub fn say_with(&self, pictures: &[String], line: &str) {
        if pictures.is_empty() {
            return self.say(line);
        }
        for path in pictures {
            let mut bytes = self.term.encode_paste(path);
            bytes.push(b' ');
            self.bytes(bytes);
        }
        let (open, line) = (self.clone(), line.to_owned());
        store::owned(async move {
            timer(Duration::from_millis(600)).await;
            if line.is_empty() { open.bytes(b"\r".to_vec()) } else { open.say(&line) }
        });
    }

    pub fn key(&self, key: Key, mods: Mods) {
        self.bytes(self.term.encode_key(key, mods, None));
    }

    pub fn bytes(&self, bytes: Vec<u8>) {
        self.input.with_untracked(|input| {
            if let Some(input) = input {
                self.term.foresee(&bytes, store::late(&self.computer));
                let _ = input.send(PaneInput::Bytes(bytes));
            }
        });
    }

    /// Types the answers into the list on the agent's screen. Each key waits
    /// for the screen to follow the one before; whether all went well.
    pub async fn give(&self, questions: &[Question], picks: &[Pick]) -> bool {
        let look = || form::shown(&self.term.screen_text(), questions);
        // It may not be drawn yet.
        let mut now = look();
        for _ in 0..30 {
            if now.is_some() {
                break;
            }
            timer(Duration::from_millis(100)).await;
            now = look();
        }
        let mut settled = 0;
        for _ in 0..80 {
            let Some(shown) = now.clone() else { return false };
            let Some(press) = form::next(&shown, questions, picks, &mut settled) else { return false };
            let last = shown == Shown::Review || (questions.len() == 1 && settled == 1);
            let bytes = match press {
                Press::Up => self.term.encode_key(Key::ArrowUp, Mods::empty(), None),
                Press::Down => self.term.encode_key(Key::ArrowDown, Mods::empty(), None),
                Press::Left => self.term.encode_key(Key::ArrowLeft, Mods::empty(), None),
                Press::Right => self.term.encode_key(Key::ArrowRight, Mods::empty(), None),
                Press::Enter => b"\r".to_vec(),
                Press::Clear => vec![0x15],
                Press::Digit(n) => n.to_string().into_bytes(),
                Press::Words(words) => self.term.encode_paste(&words),
            };
            // Not guessed ahead: what is read here is what is there.
            let sent = self.input.with_untracked(|i| i.as_ref().is_some_and(|i| i.send(PaneInput::Bytes(bytes)).is_ok()));
            if !sent {
                return false;
            }
            let mut moved = false;
            for _ in 0..100 {
                timer(Duration::from_millis(50)).await;
                let then = look();
                // Between two of its pictures there may be none.
                if then != now && (then.is_some() || last) {
                    now = then;
                    moved = true;
                    break;
                }
            }
            if !moved {
                return false;
            }
            if last && now.is_none() {
                return true;
            }
        }
        false
    }

    /// Answers what the agent asked, once.
    pub fn reply(&self, yes: bool) {
        if let Some(ask) = self.ask.get_untracked() {
            self.ask.set(None);
            self.bytes(if yes { ask.allow } else { ask.deny });
        }
    }

    pub fn chatting(&self) -> bool {
        self.talk.with(Option::is_some) && !store::prefers_terminal(&self.at)
    }
}

impl Open {
    /// Its conversation is being read for the first time.
    pub fn waiting(&self) -> bool {
        self.room.load.get() == Load::Looking
            && self.talk.with(Option::is_none)
            && !store::prefers_terminal(&self.at)
            && !store::just_begun(&self.at)
            && self.agent().is_some()
    }

    fn agent(&self) -> Option<String> {
        let (_, tab) = tab_at(&(self.computer.clone(), self.at.clone()))?;
        Some(tab.panes.into_iter().find(|p| p.id == self.at.pane)?.agent?.name)
    }

    /// Whether there is a conversation to go to, or one was not waited for.
    fn talks(&self) -> bool {
        self.talk.with(Option::is_some) || self.waiting() || self.room.load.get() == Load::Stopped
    }
}

/// Where a page is: a computer's tab, at a pane.
pub type Here = (String, PaneRef);

/// The session and the tab a place is in, as the list knows them.
pub fn tab_at((computer, at): &Here) -> Option<(Session, Tab)> {
    let sessions = store::live(computer)?.state.sessions?;
    let session = sessions.into_iter().find(|s| s.source == at.source && s.id == at.session)?;
    let tab = session.tabs.iter().find(|t| t.id == at.tab)?.clone();
    Some((session, tab))
}

/// Opens the tab that was open when the app was last used, once its computer
/// was chosen, if it answers soon and nothing else was opened meanwhile.
pub async fn resume(computer: &str) {
    let Some(last) = prefs::now().last.filter(|last| prefs::now().resume && last.0 == computer) else { return };
    for _ in 0..40 {
        if !store::routes().is_empty() {
            return;
        }
        if tab_at(&last).is_some() {
            return store::push(Route::Pane { computer: last.0, at: last.1 });
        }
        timer(Duration::from_millis(100)).await;
    }
}

pub fn page(computer: String, at: PaneRef) -> NavPage {
    let here = signal((computer, at));
    let kept = |now: Option<Here>| {
        if prefs::now().last != now {
            prefs::change(|p| p.last = now);
        }
    };
    effect(move || {
        let now = here.get();
        untracked(|| store::look_at(Some((&now.0, &now.1))));
        // A computer that is not saved is not there next time.
        if now.0 != "demo" {
            untracked(|| kept(Some(now)));
        }
    });
    cleanup(move || {
        kept(None);
        store::look_at(None);
    });
    // The overview: 0 the terminal is there, 1 it has shrunk into the grid.
    let far = animated_value(0.0);
    let over = signal(false);
    let shade = animated_value(1.0);
    let to = Rc::new(move |next: Here| {
        if here.with_untracked(|h| h.0 == next.0 && h.1.tab == next.1.tab) {
            return;
        }
        spawn(async move {
            if over.get_untracked() {
                here.set(next);
                return;
            }
            shade.timing(0.0, 90.0, Easing::EaseIn).await;
            here.set(next);
            shade.timing(1.0, 180.0, Easing::EaseOut);
        });
    });
    // Only another tab is another page; its panes come and go inside.
    let tab = computed(move || {
        here.with(|(computer, at)| (computer.clone(), at.source, at.session.clone(), at.tab.clone()))
    });
    // A page an agent made is there, and is swiped itself.
    let swiped = signal(false);
    nav_page().pop_on_swipe(move || !swiped.get() || over.get()).child(
        view().flex_1().bg(PAGE).overflow_hidden().child(stage().child(overview::overview(here, over, far, to.clone()))).child(
            overview::shrinks(far, over, here).child(
                view().flex_1().bg(PAGE).child(stage().bind_opacity(&shade).child(dynamic(move || {
                    drop(tab.get());
                    tab_view(here.get_untracked(), over, far, to.clone(), swiped)
                }))),
            ),
        ),
    )
}

/// How a pane is named: a program's title, or a shell and where it is.
#[derive(Debug, Clone, PartialEq, Default)]
struct Name {
    title: String,
    path: String,
    face: Face,
}

/// The panes of a tab with the windows below them.
fn beside(mut panes: Vec<Pane>, windows: &[store::Window]) -> Vec<Pane> {
    if windows.is_empty() {
        return panes;
    }
    for pane in &mut panes {
        pane.rect[1] /= 2.0;
        pane.rect[3] /= 2.0;
    }
    let wide = 1.0 / windows.len() as f32;
    panes.extend(windows.iter().enumerate().map(|(at, window)| Pane {
        id: window.id.clone(),
        rect: [at as f32 * wide, 0.5, wide, 0.5],
        title: String::new(),
        command: String::new(),
        cwd: String::new(),
        agent: None,
    }));
    panes
}

fn glyph_of(pane: &Pane) -> Glyph {
    match store::window_of(&pane.id) {
        Some(window) => artifact::glyph(&window.artifact),
        None => Glyph::of(pane.agent.as_ref().map(|a| a.name.as_str())),
    }
}

fn name_of(pane: &Pane, home: &str, many: bool) -> Name {
    if let Some(window) = store::window_of(&pane.id) {
        let face = Face { glyph: artifact::glyph(&window.artifact), many, fresh: false };
        return Name { title: artifact::names(&window.artifact).0, path: String::new(), face };
    }
    let agent = pane.agent.as_ref();
    let path = match pane.cwd.strip_prefix(home) {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => pane.cwd.clone(),
    };
    Name {
        title: if pane.title.is_empty() { pane.command.clone() } else { pane.title.clone() },
        path: if agent.is_some() { String::new() } else { path },
        face: Face { glyph: Glyph::of(agent.map(|a| a.name.as_str())), many, fresh: false },
    }
}

/// A page, in what the header and the marks follow.
const PAGES: f32 = 1000.0;
const PILL: f32 = 34.0;

/// How far the row of marks is from the edge below, and how high.
fn pill_edge() -> f32 {
    (safe_area().bottom.0 - 6.0).max(12.0)
}
const PILL_HIGH: f32 = 30.0;

/// What a page leaves free below for that row.
fn pill_room() -> f32 {
    pill_edge() + PILL_HIGH + 10.0
}

fn tab_view(here: Here, over: Signal<bool>, far: AnimatedValue, to: Rc<dyn Fn(Here)>, swiped: Signal<bool>) -> impl IntoElement {
    let owner = Owner::current();
    // Changes as the phone is turned.
    let wide = || untracked(room);
    let (computer, start) = here.clone();
    let place = here.clone();
    let known = {
        let here = here.clone();
        computed(move || tab_at(&here))
    };
    let panes = {
        let start = start.pane.clone();
        computed(move || {
            known.with(|k| match k {
                Some((_, tab)) => tab.panes.clone(),
                // Just made: the list has not heard of it yet.
                None => vec![Pane { id: start.clone(), rect: [0.0, 0.0, 1.0, 1.0], title: String::new(), command: String::new(), cwd: String::new(), agent: None }],
            })
        })
    };
    let panes = {
        let here = place.clone();
        computed(move || beside(panes.get(), &store::windows(&here.0, &here.1)))
    };
    let ids = computed(move || panes.with(|p| p.iter().map(|p| p.id.clone()).collect::<Vec<_>>()));
    // Once it was there and then is not, it was closed.
    let was = stored(false);
    effect(move || {
        let there = known.with(Option::is_some);
        if there {
            was.with(|w| *w = true);
        } else if was.get() && store::host_is_online(&here.0) {
            spawn(async move {
                if !over.get_untracked() {
                    store::pop();
                }
            });
        }
    });

    // The pane in front. The others keep their last picture and let go of
    // the pane itself: a multiplexer gives one window one size.
    let first = ids.with_untracked(|ids| ids.iter().position(|id| *id == start.pane)).unwrap_or(0);
    let front = signal(first);
    let (focus, focused) = watch::channel(start.pane.clone());
    let turn = Arc::new(Mutex::new(()));
    let opened = stored(Vec::<(String, Open)>::new());
    let open_of = {
        let (computer, start) = (computer.clone(), start.clone());
        Rc::new(move |id: &str| {
            if let Some(open) = opened.with(|all| all.iter().find(|(i, _)| i == id).map(|(_, o)| o.clone())) {
                return open;
            }
            let at = PaneRef { pane: id.to_owned(), ..start.clone() };
            let open = owner.run(|| start_pane(computer.clone(), at, focused.clone(), turn.clone()));
            opened.with(|all| all.push((id.to_owned(), open.clone())));
            open
        })
    };
    let owner = Owner::current();
    let sights = stored(Vec::<(String, Sight)>::new());
    let sight_of = {
        let open_of = open_of.clone();
        Rc::new(move |id: &str| {
            if let Some(sight) = sights.with(|all| all.iter().find(|(i, _)| i == id).map(|(_, s)| s.clone())) {
                return Some(sight);
            }
            let window = untracked(|| store::window_of(id))?;
            // Its agent may be gone.
            let from = ids.with_untracked(|ids| ids.contains(&window.from.pane)).then(|| open_of(&window.from.pane));
            let sight = owner.run(|| Sight::new(window.id, window.computer, window.artifact, from));
            sights.with(|all| all.push((id.to_owned(), sight.clone())));
            Some(sight)
        })
    };
    // What lies over the page, and what is above it.
    let popped = {
        let (computer, at) = place.clone();
        computed(move || store::shown_as(&computer, &at, store::How::Pop))
    };
    let halved = {
        let (computer, at) = place.clone();
        computed(move || store::shown_as(&computer, &at, store::How::Half))
    };
    let gone = move || {
        sights.with(|all| {
            all.retain(|(id, sight)| {
                let stays = untracked(|| store::window_of(id)).is_some();
                if !stays {
                    sight.stop();
                }
                stays
            });
        });
    };
    effect(move || {
        popped.with(|_| ());
        halved.with(|_| ());
        gone();
    });
    // The terminal in front, none while a window is; and the last there was.
    let current = signal_with(None::<Open>, SignalEquals::Never);
    let base = signal_with(None::<Open>, SignalEquals::Never);
    let sight = signal_with(None::<Sight>, SignalEquals::Never);
    let writing = signal(false);
    let typing = signal(false);
    {
        let (open_of, sight_of) = (open_of.clone(), sight_of.clone());
        effect(move || {
            let at = front.get();
            let Some(id) = ids.with(|ids| ids.get(at.min(ids.len().saturating_sub(1))).cloned()) else { return };
            if let Some(window) = untracked(|| store::window_of(&id)) {
                // The pane it came from stays joined, to take a note.
                let from = window.from.pane;
                if ids.with(|ids| ids.contains(&from)) {
                    focus.send_if_modified(|now| std::mem::replace(now, from.clone()) != from);
                }
                let sight_of = sight_of.clone();
                spawn(async move {
                    writing.set(false);
                    if typing.get_untracked() {
                        dismiss_keyboard();
                    }
                    sight.set(sight_of(&id));
                    current.set(None);
                });
                return;
            }
            focus.send_if_modified(|now| {
                let new = *now != id;
                now.clone_from(&id);
                new
            });
            let open_of = open_of.clone();
            spawn(async move {
                let open = open_of(&id);
                if let Some(old) = sight.get_untracked() {
                    old.rest();
                    sight.set(None);
                }
                base.set(Some(open.clone()));
                current.set(Some(open));
            });
        });
    }

    let field = element_ref();
    // The cursor blinks where one types, and nowhere else.
    effect(move || {
        let Some(open) = current.get() else { return };
        if !prefs::with(|p| p.blinks) || !typing.get() {
            return open.term.blink(false);
        }
        let left = open.term.clone();
        cleanup(move || left.blink(false));
        spawn(async move {
            loop {
                timer(Duration::from_millis(600)).await;
                open.term.blink(true);
                timer(Duration::from_millis(500)).await;
                open.term.blink(false);
            }
        });
    });
    // It had the keyboard when it was left: once it is here, it has it again.
    {
        let (at, field) = (start.clone(), field.clone());
        effect(move || {
            if typing.get() {
                store::typed(&at, true);
            }
        });
        let at = start.clone();
        if on_mac() || prefs::now().keeps && store::was_typed(&at) {
            spawn(async move {
                timer(Duration::from_millis(520)).await;
                if current.get_untracked().is_some_and(|open| !open.chatting()) {
                    field.focus();
                }
            });
        }
    }
    // A real keyboard types into what is in front.
    if on_mac() {
        let field = field.clone();
        effect(move || {
            let types = current.with(|c| c.as_ref().is_some_and(|c| !c.chatting())) && !writing.get();
            if types {
                let field = field.clone();
                spawn(async move { field.focus() });
            }
        });
    }
    let spread = Spread::new();
    // The panes' track, in points: 0 at the first, -wide at the second.
    let pulled = animated_value(-(first as f32) * wide());
    // The same in pages, whatever their width: PAGES to each.
    let share = animated_value(PAGES / wide());
    effect(move || {
        let wide = room();
        share.set(PAGES / wide);
        pulled.set(-(front.get_untracked() as f32) * wide);
    });
    let paged = pulled.mul(&share);
    let glance = animated_value(0.0);
    let glances = stored(0_u32);
    let root = Owner::current();
    let peek = move || {
        let mine = glances.with(|g| {
            *g += 1;
            *g
        });
        if ids.with_untracked(Vec::len) < 2 {
            return;
        }
        // It outlives what asked for it.
        root.run(|| spawn(async move {
            glance.timing(1.0, 160.0, Easing::EaseOut);
            timer(Duration::from_millis(1200)).await;
            if glances.get() == mine {
                glance.timing(0.0, 450.0, Easing::EaseIn);
            }
        }));
    };
    // When a finger last came to the bar of keys.
    let on_bar = stored(None::<Instant>);
    let go = move |at: usize, speed: f32| {
        if at != front.get_untracked() {
            buzz();
            front.set(at);
        }
        pulled.spring(-(at as f32) * wide(), Spring { velocity: Some(speed), ..spring(0.38, 0.9) });
        peek();
    };
    // A pane that was made comes to the front; one that closed gives way, and
    // the one in front stays there whatever comes or goes beside it.
    let listed = stored(ids.get_untracked());
    effect(move || {
        let now = ids.get();
        let before = listed.with(|l| std::mem::replace(l, now.clone()));
        if now.is_empty() || now == before {
            return;
        }
        gone();
        let front = front.get_untracked();
        let new = now.iter().position(|id| !before.contains(id)).filter(|_| was.get());
        let same = before.get(front).and_then(|id| now.iter().position(|i| i == id));
        let next = new.or(same).unwrap_or(front.min(now.len() - 1));
        if next != front {
            spawn(async move { go(next, 0.0) });
        }
    });
    let wishes = global::<store::Wish>();
    let heard = stored(wishes.with_untracked(|w| w.0));
    effect(move || {
        let store::Wish(turn, id) = wishes.get();
        if heard.with(|h| std::mem::replace(h, turn)) != turn {
            if let Some(at) = ids.with_untracked(|ids| ids.iter().position(|i| *i == id)) {
                spawn(async move { go(at, 0.0) });
            }
        }
    });

    let beside = {
        let computer = computer.clone();
        Rc::new(move |program: Option<&'static str>| {
            if let Some(open) = base.get_untracked() {
                buzz();
                store::split(&computer, &open.at, program);
            }
        })
    };
    let split = {
        let beside = beside.clone();
        Rc::new(move || beside(None))
    };
    let overview = Rc::new(move || {
        dismiss_keyboard();
        overview::enter(over, far);
    });
    let left = start.clone();
    let hide = Rc::new(move || {
        store::typed(&left, false);
        on_bar.with(|at| *at = None);
        writing.set(false);
        dismiss_keyboard();
    });

    let track = {
        let shown_as = place.clone();
        let (open_of, sight_of) = (open_of.clone(), sight_of.clone());
        let shown = pulled.interpolate_with(
            &[-30000.0, 0.0, 1000.0],
            AnimationOutput::Numbers(vec![-30000.0, 0.0, 300.0]),
            Interpolation::default(),
        );
        let track = view().absolute().inset_0().bind_translate_x(&shown).child(each(
            move || ids.get(),
            |id: &String| id.clone(),
            move |id, at| {
                let id = id.get_untracked();
                let inside = match sight_of(&id) {
                    Some(sight) => sight.body(store::How::Page).into_element(),
                    None => pane_view(open_of(&id), typing, writing, field.clone()),
                };
                let old = shown_as.clone();
                // A conversation is up to date, and so is a window.
                let still = move || {
                    let (computer, at) = &old;
                    let known = opened.with(|all| all.iter().find(|(i, _)| *i == id).map(|(_, o)| o.clone()))?;
                    (!known.chatting()).then(|| (computer.clone(), PaneRef { pane: id.clone(), ..at.clone() }))
                };
                spread
                    .shrinks(panes, at, front, still, inside)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(move || px(room()))
                    .left(move || px(at.get() as f32 * room()))
                    .child(when(move || at.get() > 0 && !spread.on.get() && sides() == 0.0, || {
                        view().absolute().top_0().bottom_0().left_0().w(px(1.0)).bg(LINE)
                    }))
            },
        ));
        // The next one is not to be seen beside the notch.
        view().absolute().inset_0().overflow_hidden().child(track)
    };
    // Its swipes are its own; the marks below go to the others.
    let is_swiped = |id: String| store::window_of(&id).is_some_and(|w| artifact::is_swiped(&w.artifact));
    let alone = computed(move || ids.with(|ids| ids.get(front.get()).cloned()).is_some_and(is_swiped));
    effect(move || {
        let now = alone.get() || halved.get().is_some_and(is_swiped);
        swiped.set(now);
    });
    let pager = view()
        .flex_1()
        .pan_enabled(move || !spread.taps.get() && !alone.get())
        .pan_activation(PanActivation::horizontal(px(12.0), px(12.0)))
        .pan_values(Some(&pulled), None)
        .on_pan_start(move |_: &PanEvent| peek())
        .on_pan_end(move |e: &PanEvent| {
            let (at, last) = (front.get_untracked(), ids.with_untracked(Vec::len).saturating_sub(1));
            let way = e.translation.x.0 + e.velocity_x * 0.16;
            // Before the first pane is the list.
            let wide = wide();
            if at == 0 && way > wide * 0.5 {
                pulled.spring(0.0, spring(0.38, 1.0));
                return store::pop();
            }
            let next = match () {
                () if way < -wide * 0.5 => (at + 1).min(last),
                () if way > wide * 0.5 => at.saturating_sub(1),
                () => at,
            };
            go(next, e.velocity_x);
        })
        .child(spread::ground(spread))
        .child(track);

    // A real keyboard takes no room, and has the keys the row adds.
    let keyboard = move || typing.get() && !on_mac() || writing.get();
    // The row can be turned off; the card to write in comes from it.
    let row = move || keyboard() && prefs::with(|p| p.keys);
    let covered = move || keyboard() || keyboard_height() > px(0.0);
    let deeds = keys::Deeds { overview: overview.clone(), split: split.clone(), hide: hide.clone() };
    let held = keys::Modifiers::new();
    let bar_shown = animated_value(0.0);
    effect(move || {
        let on = row();
        bar_shown.spring(if on { 1.0 } else { 0.0 }, spring(0.4, 0.95));
    });

    let session = computed(move || known.with(|k| k.as_ref().map(|(s, _)| s.name.clone()).unwrap_or_default()));
    // One alone has nothing to lie beside: then it is about the tabs.
    let aside = {
        let overview = overview.clone();
        Rc::new(move || {
            if ids.with_untracked(Vec::len) > 1 { spread.enter(front.get_untracked()) } else { overview() }
        })
    };
    let choose = move |at: usize| {
        buzz();
        if at != front.get_untracked() {
            // Nothing moves yet: each is where it was, from another side.
            pulled.set(-(at as f32) * wide());
            front.set(at);
        }
        spread.leave();
    };
    let named = {
        let home = store::live_now(&computer).map(|l| l.state.offer.home.clone()).unwrap_or_default();
        move |pane: &Pane| {
            let name = name_of(pane, &home, false);
            (name.face, name.title)
        }
    };
    let covering = computed(move || {
        let words = current.with(|c| c.clone()).is_some_and(|c| c.chatting());
        sight.with(Option::is_none).then_some(words)
    });
    let shelf = Shelf::new(computed({
        let computer = computer.clone();
        move || {
            // An artifact in front has no plan.
            let id = sight.with(Option::is_none).then(|| current.with(|c| c.as_ref().map(|c| c.at.pane.clone())))??;
            let plan = panes.with(|p| p.iter().find(|p| p.id == id).and_then(|p| Shelf::plan(&p.agent.as_ref()?.name)))?;
            // It may be of another account: that is known with its words.
            let home = current.with(|c| {
                let c = c.as_ref()?;
                let looking = c.talk.with(Option::is_none) && c.room.load.get() == Load::Looking;
                (!looking).then(|| c.talk.with(|t| t.as_ref()?.home.clone()))
            })?;
            Some((computer.clone(), plan, home))
        }
    }));
    let chrome = view()
        .absolute()
        .inset_0()
        .pointer_events(move || if spread.taps.get() { PointerEvents::None } else { PointerEvents::BoxNone })
        .bind_opacity(&spread.far.interpolate(&[0.0, 0.4], &[1.0, 0.0]))
        // A page starts below the header, and needs none.
        .child(dynamic(move || {
            let words = covering.get()?;
            Some(veil(top_edge() + 66.0, words))
        }))
        .child(lost(computer.clone(), current))
        .child(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::BoxNone)
                .pb_keyboard()
                .justify_end()
                .child(typed(field.clone(), typing, writing, held, current, on_bar))
                .child(ask_card(current, keyboard, writing))
                .child(
                    view()
                        .pointer_events(move || if row() { PointerEvents::BoxNone } else { PointerEvents::None })
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .mb_keyboard()
                        .bind_translate_y(&bar_shown.interpolate(&[0.0, 1.0], &[110.0, 0.0]))
                        .bind_opacity(&bar_shown.interpolate(&[0.0, 0.5], &[0.0, 1.0]))
                        .on_touch(move |e: &TouchEvent| {
                            if e.phase == TouchPhase::Start {
                                on_bar.with(|at| *at = Some(Instant::now()));
                            }
                        })
                        .child(keys::keys(current, held, writing, field, deeds)),
                ),
        )
        .child(pill(panes, front, paged.clone(), PAGES, covered, go, beside, base, aside, sight))
        .child(map(panes, paged.clone(), PAGES, glance))
        .child(header(&place, known, panes, paged, PAGES, current, base, sight, to, overview.clone(), split, hide, shelf));
    // Seen from above, the tab has the whole screen again.
    let noting = move || {
        let picking = halved.get().and_then(|id| sights.with(|all| all.iter().find(|(i, _)| *i == id).map(|(_, s)| s.picking)));
        picking.is_some_and(|p| p.get())
    };
    // Someone types into the tab.
    let below = move || keyboard_height() > px(0.0) && !noting();
    let parted = computed(move || {
        // On its side, a phone has no room for both and a keyboard.
        halved.with(Option::is_some) && !spread.on.get() && !over.get() && !(flat() && below())
    });
    // Under a keyboard there is less left for what is typed into.
    let (share, tight) = (signal(0.46_f32), signal(0.32_f32));
    let cut = move || {
        let high = win().height.0;
        let share = if below() { share.get().min(tight.get()) } else { share.get() };
        (high * share).max(top_edge() + 130.0).round()
    };
    let upper = element_ref();
    let moved = {
        let upper = upper.clone();
        move |by: f32| {
            let Some(id) = halved.get_untracked() else { return };
            let high = untracked(win).height.0;
            let to = (untracked(cut) + by) / high;
            match () {
                () if to < 0.17 => {
                    let Some(window) = untracked(|| store::window_of(&id)) else { return };
                    store::close_window(&id);
                    store::offer(t!("pane.artifact_closed"), "common.undo", move || {
                        store::open_window(&window.computer, &window.from, window.artifact.clone(), store::How::Half);
                    });
                }
                () if to > 0.82 => {
                    if let Some(sight) = sights.with(|all| all.iter().find(|(i, _)| *i == id).map(|(_, s)| s.clone())) {
                        sight.turn(store::How::Page);
                    }
                }
                () if untracked(below) => tight.set(to.clamp(0.22, 0.45)),
                () => {
                    // The tab is there at once, under the part that comes or
                    // goes: a terminal that is stretched looks broken.
                    upper.animate_layout(moves(0.36, 0.95));
                    share.set(to.clamp(0.28, 0.7));
                }
            }
        }
    };
    let moved = Rc::new(moved);
    let popping: Rc<dyn Fn(&str) -> Option<Sight>> = Rc::new({
        let sight_of = sight_of.clone();
        move |id: &str| sight_of(id)
    });
    let above = sight_of.clone();
    let top = move || view()
        .element_ref(&upper)
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(move || px(cut()))
        .opacity(move || if parted.get() { 1.0_f32 } else { 0.0 })
        .pointer_events(move || if parted.get() { PointerEvents::Auto } else { PointerEvents::None })
        .child(dynamic({
            let (sight_of, moved) = (above.clone(), moved.clone());
            move || {
                let sight = sight_of(&halved.get()?)?;
                let moved = moved.clone();
                Some(artifact::half(sight, move |by| moved(by)))
            }
        }));
    let tab = view()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        // What the tab leaves free for the clock lies under the upper part.
        .top(move || px(if parted.get() { cut() - top_edge() } else { 0.0 }));
    view()
        .flex_1()
        .on_touch(move |e: &TouchEvent| {
            // A click takes the keyboard from the field; what is in front
            // gets it back.
            if on_mac() && e.phase == TouchPhase::Start {
                on_bar.with(|at| *at = Some(Instant::now()));
            }
        })
        .child(tab.child(pager.accessibility_elements_hidden(move || shelf.covers())).child(chrome.accessibility_elements_hidden(move || shelf.covers())).child(spread.over(session, panes, front, named, choose, overview)).child(usage::card(shelf)))
        .child(when(move || halved.with(Option::is_some), top))
        .child(artifact::pop(popped, popping))
        .child(artifact::files(base))
        .child(crate::beside::sheet_of(base))
        .child(crate::message::sheet_of())
}

/// Back, what is open, and what can be done with it.
#[allow(clippy::too_many_arguments)]
fn header(
    here: &Here,
    known: Memo<Option<(Session, Tab)>>,
    panes: Memo<Vec<Pane>>,
    pulled: AnimatedNode,
    wide: f32,
    current: Signal<Option<Open>>,
    base: Signal<Option<Open>>,
    sight: Signal<Option<Sight>>,
    to: Rc<dyn Fn(Here)>,
    overview: Rc<dyn Fn()>,
    split: Rc<dyn Fn()>,
    hide: Rc<dyn Fn()>,
    shelf: Shelf,
) -> impl IntoElement {
    let home = store::live_now(&here.0).map(|l| l.state.offer.home.clone()).unwrap_or_default();
    let names = computed(move || {
        let talk = current.with(|c| c.as_ref().map(|c| (c.at.pane.clone(), c.talk)));
        panes.with(|panes| {
            panes
                .iter()
                .map(|pane| {
                    let mut name = name_of(pane, &home, panes.len() > 1);
                    // The conversation knows its title best.
                    if let Some((_, talk)) = talk.as_ref().filter(|(id, _)| *id == pane.id) {
                        if let Some(title) = talk.with(|t| t.as_ref().and_then(|t| t.title.clone())) {
                            name.title = title;
                        }
                    }
                    // Unless a person called it something.
                    let own = known.with(|k| {
                        let (_, tab) = k.as_ref()?;
                        (tab.named && tab.panes.len() == 1 && tab.panes[0].id == pane.id).then(|| tab.title.clone())
                    });
                    name.title = own.unwrap_or(name.title.clone());
                    name
                })
                .collect::<Vec<_>>()
        })
    });
    // Each name lies where its pane does, a line of 21 to a screen's width.
    let place = move |at: usize, step: f32| {
        let mid = -(at as f32) * wide;
        (
            pulled.interpolate(&[mid - wide, mid, mid + wide], &[-step, 0.0, step]),
            pulled.interpolate(&[mid - wide * 0.8, mid - wide * 0.15, mid + wide * 0.15, mid + wide * 0.8], &[0.0, 1.0, 1.0, 0.0]),
        )
    };
    let session = computed(move || known.with(|k| k.as_ref().map(|(s, _)| s.name.clone()).unwrap_or_default()));
    let count = computed(move || panes.with(Vec::len));
    let icons = dynamic(move || {
        (0..count.get())
            .map(|at| {
                let (_, light) = place(at, 0.0);
                let face = computed(move || names.with(|n| n.get(at).map(|n| n.face).unwrap_or_default()));
                view()
                    .absolute()
                    .inset_0()
                    .bind_opacity(&light)
                    .bind_scale(&light.interpolate(&[0.0, 1.0], &[0.75, 1.0]))
                    .child(dynamic(move || badge(face.get(), PAGE)))
            })
            .collect::<Vec<_>>()
    });
    let reel = dynamic(move || {
        (0..count.get())
            .map(|at| {
                let (y, light) = place(at, 21.0);
                let name = computed(move || names.with(|n| n.get(at).cloned().unwrap_or_default()));
                view()
                    .absolute()
                    .inset_0()
                    .flex_row()
                    .bind_translate_y(&y)
                    .bind_opacity(&light)
                    .child(
                        text(move || name.get().title)
                            .number_of_lines(1)
                            .flex_shrink(1.0)
                            .text_size(px(15.5))
                            .line_height(px(21.0))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        text(move || name.get().path)
                            .number_of_lines(1)
                            .flex_shrink(2.0)
                            .ml(px(5.0))
                            .text_size(px(15.5))
                            .line_height(px(21.0))
                            .text_color(INK3),
                    )
            })
            .collect::<Vec<_>>()
    });
    let title = view()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(11.0))
        .h(px(46.0))
        .child(view().w(px(32.0)).h(px(28.0)).child(icons))
        .child(
            view().flex_1().child(view().h(px(21.0)).overflow_hidden().child(reel)).child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        text(move || session.get())
                            .number_of_lines(1)
                            .flex_shrink(1.0)
                            .text_size(px(13.0))
                            .line_height(px(17.0))
                            .text_color(INK2),
                    )
                    .child(icon(DOWN, 11.0, INK2)),
            ),
        );
    let tabs = move || {
        known.with(|k| {
            let Some((session, tab)) = k else { return Vec::new() };
            let rows = session.tabs.iter().map(|t| {
                MenuButtonItem::new(format!("tab:{}", t.id), t.called().to_owned()).checked(t.id == tab.id)
            });
            vec![
                MenuButtonItem::section(session.name.clone(), rows),
                MenuButtonItem::section(
                    "",
                    [
                        MenuButtonItem::new("new", t!("common.new_tab")).icon("plus.circle"),
                        MenuButtonItem::new("all", t!("common.all_tabs")).icon("square.grid.2x2"),
                    ],
                ),
            ]
        })
    };
    let (over, computer) = (overview.clone(), here.0.clone());
    let titled = menu(12.0).items(tabs).accessibility_label(|| Some(t!("pane.switch_tab").into())).flex_1().on_select(move |what: &SharedString| {
        match &**what {
            "all" => over(),
            "new" => {
                let Some((session, _)) = known.get_untracked() else { return };
                let (to, on) = (to.clone(), computer.clone());
                store::make_tab(&computer, session.source, &session.id, base.get_untracked().map(|open| open.at), move |at| to((on, at)));
            }
            tab => {
                let found = known.with_untracked(|k| {
                    let (session, _) = k.as_ref()?;
                    let tab = session.tabs.iter().find(|t| Some(t.id.as_str()) == tab.strip_prefix("tab:"))?;
                    Some(overview::ref_of(session, tab))
                });
                if let Some(at) = found {
                    to((computer.clone(), at));
                }
            }
        }
    });
    // The second button: the conversation, or a note on what was made.
    let talks = computed(move || match sight.get() {
        Some(sight) => sight.can_note(),
        None => current.with(|c| c.clone()).is_some_and(|c| c.talks()),
    });
    let picking = move || sight.with(|s| s.clone()).is_some_and(|s| s.picking.get());
    let chatting = computed(move || current.with(|c| c.clone()).is_some_and(|c| c.chatting() || c.waiting()));
    let acts = element_ref();
    let grown = acts.clone();
    let count = move || 1 + usize::from(talks.get()) + usize::from(shelf.is_there());
    let wideness = signal(untracked(count));
    effect(move || {
        let on = count();
        let acts = grown.clone();
        spawn(async move {
            if wideness.get_untracked() != on {
                acts.animate_layout(moves(0.45, 0.9));
                wideness.set(on);
            }
        });
    });
    let computer = here.0.clone();
    let terminals = computed(move || panes.with(|p| p.iter().filter(|p| store::window_of(&p.id).is_none()).count()));
    let mine = store::is_here(&here.0);
    let more = move || {
        if let Some(sight) = sight.get() {
            let mut items = sight.items();
            items.push(MenuButtonItem::section(
                "",
                [
                    MenuButtonItem::new("files", t!("common.all_artifacts")).icon("folder"),
                    MenuButtonItem::new("overview", t!("common.overview")).icon("square.grid.2x2"),
                ],
            ));
            items.push(MenuButtonItem::section("", [MenuButtonItem::new("shut", t!("common.close_artifact")).icon("xmark")]));
            return items;
        }
        let last = terminals.get() < 2;
        let name = t!(if last { "common.close_tab" } else { "common.close_split" });
        let mut items = vec![
            MenuButtonItem::new("files", t!("common.all_artifacts")).icon("folder"),
            MenuButtonItem::new("overview", t!("common.overview")).icon("square.grid.2x2"),
            MenuButtonItem::new("split", t!("common.new_split")).icon("rectangle.split.2x1"),
        ];
        if !mine {
            items.push(MenuButtonItem::new("desk", t!("common.remote_desktop")).icon("desktopcomputer"));
        }
        items.push(MenuButtonItem::section(
            "",
            [
                MenuButtonItem::new("again", t!("common.reconnect")).icon("arrow.clockwise"),
                MenuButtonItem::new("close", name).icon("trash").destructive(true),
            ],
        ));
        items
    };
    // The card takes their place.
    let away = shelf.far.interpolate(&[0.0, 0.4], &[1.0, 0.0]);
    let act = |src: ImageAsset| view().size(px(45.0)).items_center().justify_center().child(icon(src, 21.0, INK));
    view()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .pt(move || px(top_edge()))
        .pointer_events(PointerEvents::BoxNone)
        .child(handle())
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(48.0))
                .gap(px(12.0))
                .px(px(16.0))
                .child(when(|| !sided(), || round(BACK, "common.back", store::pop).size(px(45.0))))
                .child(titled.child(title).bind_opacity(&away))
                .child(
                    view()
                        .element_ref(&acts)
                        .bind_opacity(&away)
                        .flex_row()
                        .justify_end()
                        .h(px(45.0))
                        .rounded(px(22.5))
                        .backdrop_blur(px(20.0))
                        .glass_effect(GlassEffect::Regular.interactive())
                        .w(move || px(45.0 * wideness.get() as f32))
                        .child(when(move || shelf.is_there(), move || usage::mark(shelf)))
                        .child(when(move || talks.get(), move || {
                            let hide = hide.clone();
                            view()
                                .size(px(45.0))
                                .items_center()
                                .justify_center()
                                .role(AccessibilityRole::Button)
                                .label(move || t!(match () {
                                    () if sight.with(Option::is_some) => "common.annotate",
                                    () if chatting.get() => "pane.show.terminal",
                                    () => "pane.show.chat",
                                }))
                                .rounded(px(22.5))
                                .bg(move || if picking() { BLUE } else { clear() })
                                .on_press(move || {
                                    buzz();
                                    if let Some(sight) = sight.get_untracked() {
                                        return sight.pick(!sight.picking.get_untracked());
                                    }
                                    hide();
                                    if let Some(open) = current.get_untracked() {
                                        let away = chatting.get_untracked();
                                        store::prefer_terminal(&open.at, away);
                                        if !away && open.room.load.get_untracked() == Load::Stopped {
                                            open.room.again();
                                        }
                                    }
                                })
                                .child(dynamic(move || {
                                    let pop = motion().entering(MotionPreset::FadeIn);
                                    let src = match () {
                                        () if sight.with(Option::is_some) => PEN,
                                        () if chatting.get() => TERMINAL,
                                        () => CHAT,
                                    };
                                    view().bind_motion(&pop).child(icon(src, 21.0, if picking() { WHITE } else { INK }))
                                }))
                        }))
                        .child(
                            menu(22.5)
                                .items(more)
                                .accessibility_label(|| Some(t!("common.more").into()))
                                .on_select(move |what: &SharedString| match &**what {
                                    own if sight.get_untracked().is_some_and(|s| s.chosen(own)) => {}
                                    "shut" => {
                                        if let Some(sight) = sight.get_untracked() {
                                            store::close_window(&sight.id);
                                        }
                                    }
                                    "overview" => overview(),
                                    "files" => {
                                        if let Some(open) = base.get_untracked() {
                                            dismiss_keyboard();
                                            open.files.set(true);
                                        }
                                    }
                                    "split" => split(),
                                    "desk" => {
                                        dismiss_keyboard();
                                        store::push(Route::Desk { computer: computer.clone() });
                                    }
                                    "again" => store::again(&computer),
                                    _ => {
                                        let Some(open) = current.get_untracked() else { return };
                                        if terminals.get_untracked() > 1 {
                                            store::close_pane(&computer, &open.at);
                                        } else {
                                            store::close_tab(&computer, &open.at);
                                            store::pop();
                                        }
                                    }
                                })
                                .child(act(DOTS)),
                        ),
                ),
        )
}

/// What the row of marks lies on. A page has its own colors, mostly white:
/// clear glass over it leaves the light marks of the dark look unseen.
fn under(sight: Signal<Option<Sight>>) -> AdaptiveColor {
    AdaptiveColor::new(rgba(0), if sight.with(Option::is_some) { rgba(0x1C1F26E0) } else { rgba(0) })
}

/// The panes as a row of marks, with a drop that follows the finger.
fn pill(
    panes: Memo<Vec<Pane>>,
    front: Signal<usize>,
    pulled: AnimatedNode,
    wide: f32,
    covered: impl Fn() -> bool + Copy + 'static,
    go: impl Fn(usize, f32) + Copy + 'static,
    start: Rc<dyn Fn(Option<&'static str>)>,
    base: Signal<Option<Open>>,
    aside: Rc<dyn Fn()>,
    sight: Signal<Option<Sight>>,
) -> impl IntoElement {
    let small = |src: ImageAsset| {
        view()
            .w(px(34.0))
            .h(px(30.0))
            .rounded(px(15.0))
            .items_center()
            .justify_center()
            .hit_slop(EdgeInsets::all(px(8.0)))
            .backdrop_blur(px(20.0))
            .glass_effect(GlassEffect::Regular.interactive())
            .bg(move || under(sight))
            .child(icon(src, 14.0, INK))
    };
    let faces = computed(move || {
        panes.with(|p| {
            p.iter()
                .map(|p| (p.id.clone(), glyph_of(p), p.agent.as_ref().is_some_and(|a| a.state == AgentState::Blocked)))
                .collect::<Vec<_>>()
        })
    });
    // In between two marks the drop is long and low.
    let steps: Vec<f32> = (0..=40).map(|half| (half as f32 / 2.0 - 20.0) * wide).collect();
    let along = |middle: f32| -> Vec<f32> { (0..=40).map(|half| if half % 2 == 1 { middle } else { 1.0 }).collect() };
    let blob = view()
        .absolute()
        .left(px(2.0))
        .top(px(2.0))
        .w(px(PILL))
        .h(px(26.0))
        .rounded(px(13.0))
        .bg(AdaptiveColor::new(rgba(0x1B1B1E26), rgba(0xF5F5F72E)))
        .bind_translate_x(&pulled.interpolate(&[-20.0 * wide, 0.0], &[20.0 * PILL, 0.0]))
        .bind_transform(nsh_core::TransformKind::ScaleX, &pulled.interpolate(&steps, &along(1.32)))
        .bind_transform(nsh_core::TransformKind::ScaleY, &pulled.interpolate(&steps, &along(0.87)));
    let light = animated_value(1.0);
    effect(move || {
        light.timing(if covered() { 0.0 } else { 1.0 }, 160.0, Easing::EaseOut);
    });
    let marks = element_ref();
    let shown = signal(faces.get_untracked());
    let grown = marks.clone();
    effect(move || {
        let new = faces.get();
        let marks = grown.clone();
        spawn(async move {
            if shown.with_untracked(|s| s.len() != new.len()) {
                // Past its end, the drop would lie off the middle.
                marks.animate_layout(moves(0.4, 1.0));
            }
            shown.set(new);
        });
    });
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .pb(px(pill_edge()))
        .flex_row()
        .justify_center()
        .gap(px(8.0))
        .pointer_events(move || if covered() { PointerEvents::None } else { PointerEvents::BoxNone })
        .bind_opacity(&light)
        .bind_scale(&light.interpolate(&[0.0, 1.0], &[0.7, 1.0]))
        .child(small(GRID).role(AccessibilityRole::Button).label(|| t!("pane.windows")).on_press(move || aside()))
        .child(
            view()
                .element_ref(&marks)
                .flex_row()
                .p(px(2.0))
                .h(px(PILL_HIGH))
                .rounded(px(15.0))
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular)
                .bg(move || under(sight))
                .w(move || px(shown.with(Vec::len) as f32 * PILL + 4.0))
                .child(blob)
                .child(each(
                    move || shown.get(),
                    |(id, ..): &(String, Glyph, bool)| id.clone(),
                    move |of, at| {
                        view()
                            .w(px(PILL))
                            .h(px(26.0))
                            .items_center()
                            .justify_center()
                            .hit_slop(EdgeInsets::all(px(9.0)))
                            .role(AccessibilityRole::Button)
                            .label(move || match of.get().1 {
                                Glyph::Page | Glyph::Link | Glyph::Picture | Glyph::Table | Glyph::Code | Glyph::File => {
                                    t!("pane.split.artifact", n = at.get() + 1)
                                }
                                _ => t!("pane.split", n = at.get() + 1),
                            })
                            .on_press(move || go(at.get_untracked(), 0.0))
                            .child(
                                // An agent may start in it later.
                                dynamic(move || {
                                    image(of.with(|of| of.1.icon()))
                                        .size(px(15.0))
                                        .tint_color(move || if front.get() == at.get() { INK } else { INK2 })
                                }),
                            )
                            // It waits for an answer, and another is in front.
                            .child(when(move || of.get().2 && front.get() != at.get(), || {
                                view().absolute().top(px(3.0)).right(px(5.0)).size(px(7.0)).rounded(px(3.5)).bg(BLUE)
                            }))
                    },
                )),
        )
        .child(
            menu(15.0)
                .items(additions)
                .accessibility_label(|| Some(t!("common.add").into()))
                .on_select(move |what: &SharedString| match &**what {
                    "files" => {
                        if let Some(open) = base.get_untracked() {
                            open.files.set(true);
                        }
                    }
                    "shell" => start(None),
                    agent => start(AGENTS.iter().map(|(_, program)| *program).find(|program| *program == agent)),
                })
                .child(small(PLUS)),
        )
}

/// What can be put beside the panes of a tab: a shell, an agent in one, or
/// something an agent made.
fn additions() -> Vec<MenuButtonItem> {
    let agents = AGENTS.iter().map(|(name, program)| {
        let sign = match Glyph::of(Some(name)) {
            Glyph::Claude => "asterisk",
            Glyph::Codex => "hexagon",
            _ => "sparkles",
        };
        MenuButtonItem::new(*program, *name).icon(sign)
    });
    vec![
        MenuButtonItem::section(t!("common.new_split"), std::iter::once(MenuButtonItem::new("shell", t!("common.terminal")).icon("terminal")).chain(agents)),
        MenuButtonItem::section("", [MenuButtonItem::new("files", t!("pane.open_artifact")).icon("doc.richtext")]),
    ]
}

/// Where the pane in front lies in its tab. It shows while panes change.
fn map(panes: Memo<Vec<Pane>>, pulled: AnimatedNode, wide: f32, glance: AnimatedValue) -> impl IntoElement {
    const W: f32 = 65.0;
    const H: f32 = 39.0;
    let rects = computed(move || panes.with(|p| p.iter().map(|p| p.rect).collect::<Vec<_>>()));
    let cell = |[x, y, w, h]: [f32; 4]| {
        view()
            .absolute()
            .left(px(6.0 + x * W))
            .top(px(6.0 + y * H))
            .w(px((w * W - 1.5).max(2.0)))
            .h(px((h * H - 1.5).max(2.0)))
            .rounded(px(5.0))
    };
    view()
        .absolute()
        .right(px(16.0))
        .top(|| px(top_edge() + 60.0))
        .w(px(76.0))
        .h(px(50.0))
        .rounded(px(13.0))
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular)
        .pointer_events(PointerEvents::None)
        .bind_opacity(&glance)
        .child(dynamic(move || {
            let all = rects.get();
            let grey = all.iter().map(|r| cell(*r).bg(AdaptiveColor::new(rgba(0x1B1B1E3D), rgba(0xF5F5F73D))).into_element());
            // The blue one of a pane comes in as its pane does.
            let blue = all.iter().enumerate().map(|(at, r)| {
                let mid = -(at as f32) * wide;
                cell(*r).bg(BLUE).bind_opacity(&pulled.interpolate(&[mid - wide, mid, mid + wide], &[0.0, 1.0, 0.0])).into_element()
            });
            grey.chain(blue).collect::<Vec<_>>()
        }))
}

/// What the agent waits for, with the two answers.
fn ask_card(
    current: Signal<Option<Open>>,
    keyboard: impl Fn() -> bool + Copy + 'static,
    writing: Signal<bool>,
) -> impl IntoElement {
    let wanted = computed(move || {
        let open = current.with(|c| c.clone())?;
        // In the conversation it is part of it.
        (!open.chatting()).then(|| open.ask.get()).flatten()
    });
    let who = move || current.with_untracked(|c| c.as_ref().map(agent_of)).unwrap_or_default();
    let reply = move |yes: bool| {
        if let Some(open) = current.get_untracked() {
            buzz();
            open.reply(yes);
        }
    };
    view()
        .mx(px(12.0))
        .mb(move || {
            px(match (writing.get(), keyboard()) {
                (true, _) => keys::HEIGHT + 122.0,
                (_, true) => keys::HEIGHT + 4.0,
                _ => pill_room() + 4.0,
            })
        })
        .transition_all()
        .duration(260.0)
        .child(dynamic(move || {
            wanted.get().map(|ask| {
                let enter = motion().entering(MotionPreset::FadeInUp);
                let line = title_of(&ask, &who());
                let slim = writing.get();
                let body = view()
                    .rounded(px(30.0))
                    .backdrop_blur(px(20.0))
                    .glass_effect(GlassEffect::Regular)
                    .bind_motion(&enter);
                let what = if ask.what.is_empty() { ask.question.clone() } else { ask.what.clone() };
                if slim {
                    body.flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .p(px(8.0))
                        .pl(px(16.0))
                        .child(text(what).flex_1().number_of_lines(1).font_family("Menlo").text_size(px(13.0)))
                        .child(answer("common.deny", false, move || reply(false)).px(px(14.0)))
                        .child(answer("common.allow", true, move || reply(true)).px(px(14.0)))
                } else {
                    body.px(px(14.0)).pt(px(16.0)).pb(px(14.0)).child(asked(line, ask.what)).child(
                        view()
                            .flex_row()
                            .gap(px(8.0))
                            .child(answer("common.deny", false, move || reply(false)).flex_1())
                            .child(answer("common.allow_once", true, move || reply(true)).flex_1()),
                    )
                }
            })
        }))
}

/// The agent in a pane, by name.
pub fn agent_of(open: &Open) -> String {
    if let Some(name) = open.talk.with(|t| t.as_ref()?.agent.clone()) {
        return name;
    }
    let here = (open.computer.clone(), open.at.clone());
    tab_at(&here)
        .and_then(|(_, tab)| tab.panes.into_iter().find(|p| p.id == open.at.pane)?.agent)
        .map_or_else(|| t!("pane.it"), |agent| agent.name)
}

pub fn title_of(ask: &Ask, who: &str) -> String {
    let question = ask.question.to_lowercase();
    // Without a name, at the beginning of a line.
    let who = if who == t!("pane.it") { t!("pane.it.first") } else { who.to_owned() };
    match () {
        () if ask.what.is_empty() => ask.question.clone(),
        () if question.contains("edit") || question.contains("create") || question.contains("write") => {
            t!("pane.wants.edit", who = who)
        }
        () if question.contains("fetch") => t!("pane.wants.page", who = who),
        () => t!("pane.wants.run", who = who),
    }
}

pub fn asked(line: String, what: String) -> impl IntoElement {
    view()
        .px(px(6.0))
        .pb(px(12.0))
        .gap(px(8.0))
        // What is allowed weighs more than who asks.
        .child(text(line).text_size(px(if what.is_empty() { 16.0 } else { 14.0 })).font_weight(FontWeight::MEDIUM).text_color(
            if what.is_empty() { INK } else { INK2 },
        ))
        .child((!what.is_empty()).then(|| {
            text(what)
                .number_of_lines(12)
                .font_family("Menlo")
                .text_size(px(15.0))
                .line_height(px(21.0))
                .text_color(INK)
        }))
}

pub fn answer(label: &'static str, main: bool, press: impl Fn() + 'static) -> View {
    let quiet = AdaptiveColor::new(rgba(0x1B1B1E17), rgba(0xF5F5F71F));
    view()
        .h(px(44.0))
        .rounded(px(22.0))
        .items_center()
        .justify_center()
        .bg(if main { BLUE } else { quiet })
        .active(|s| s.scale(1.04))
        .transition_transform()
        .duration(200.0)
        .role(AccessibilityRole::Button)
        .on_press(press)
        .child(text(move || t!(label)).font_weight(FontWeight::MEDIUM).text_size(px(16.0)).text_color(if main { WHITE } else { INK }))
}

/// Over a terminal whose computer is away.
fn lost(computer: String, current: Signal<Option<Open>>) -> impl IntoElement {
    let live = {
        let computer = computer.clone();
        computed(move || store::live(&computer))
    };
    let given_up = signal(false);
    let away = signal(false);
    let cut = computed(move || {
        let stalled = current.with(|c| c.clone()).is_some_and(|c| c.stalled.get());
        stalled || live.with(|l| l.as_ref().is_some_and(|l| l.state.phase != Phase::Online))
    });
    let failed = computed(move || live.with(|l| l.as_ref().is_some_and(|l| matches!(l.state.phase, Phase::Failed(_)))));
    effect(move || {
        let cut = cut.get();
        spawn(async move {
            // A short gap is not worth a word.
            if cut {
                timer(Duration::from_millis(700)).await;
                away.set(true);
            } else {
                away.set(false);
                given_up.set(false);
            }
        });
    });
    let shown = move || away.get() && cut.get();
    let shine = animated_value(1.0);
    shine.keyframes(
        [Keyframe::at(0.0, 0.45), Keyframe::at(0.5, 1.0), Keyframe::at(1.0, 0.45)],
        KeyframeTiming::new(1600.0).infinite(),
    );
    when(shown, move || {
        let enter = motion().entering(MotionPreset::FadeIn);
        let computer = computer.clone();
        let name = live.with_untracked(|l| l.as_ref().map(|l| l.shown_name()).unwrap_or_default());
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .px(px(16.0))
            .bg(AdaptiveColor::new(rgba(0xFCFCFD9E), rgba(0x0B0E149E)))
            .bind_motion(&enter)
            .child(dynamic(move || {
                let off = given_up.get() || failed.get();
                let (name, computer) = (name.clone(), computer.clone());
                let line = t!(if off { "pane.disconnected" } else { "pane.reconnecting" }, name = name);
                let line = text(line).number_of_lines(1).flex_shrink(1.0).text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD);
                view()
                    .max_w(percentage(1.0))
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .h(px(56.0))
                    .pl(px(20.0))
                    .pr(px(8.0))
                    .rounded(px(28.0))
                    .backdrop_blur(px(20.0))
                    .glass_effect(GlassEffect::Regular)
                    .child(if off { line } else { line.bind_opacity(&shine) })
                    .child(answer(if off { "common.try_again" } else { "common.cancel" }, false, move || {
                        buzz();
                        given_up.set(!off);
                        if off {
                            store::again(&computer);
                        }
                    })
                    .h(px(40.0))
                    .px(px(16.0)))
            }))
    })
}

/// A key of a real keyboard goes as terminals have it.
fn stroked(open: &Open, stroke: crate::board::Stroke) {
    if stroke.cmd {
        // As other terminals on a Mac do; the rest is not for the hidden field.
        match stroke.key {
            "v" => keys::paste(open),
            "left" => open.bytes(vec![0x01]),
            "right" => open.bytes(vec![0x05]),
            "backspace" => open.bytes(vec![0x15]),
            _ => {}
        }
        return;
    }
    let mut mods = Mods::empty();
    for (on, one) in [(stroke.ctrl, Mods::CTRL), (stroke.alt, Mods::ALT), (stroke.shift, Mods::SHIFT)] {
        mods.set(one, on);
    }
    let key = match stroke.key {
        "up" => Key::ArrowUp,
        "down" => Key::ArrowDown,
        "left" => Key::ArrowLeft,
        "right" => Key::ArrowRight,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "escape" => Key::Escape,
        "tab" => Key::Tab,
        "delete" => Key::Delete,
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        letter => {
            let letter = if letter == "space" { ' ' } else { letter.chars().next().unwrap_or(' ') };
            return open.bytes(keys::letter(letter, mods));
        }
    };
    open.key(key, mods);
}

/// Letters typed go to the terminal in front.
fn typed(
    field: ElementRef,
    typing: Signal<bool>,
    writing: Signal<bool>,
    held: keys::Modifiers,
    current: Signal<Option<Open>>,
    on_bar: Stored<Option<Instant>>,
) -> impl IntoElement {
    let keep = move || {
        on_bar.get().is_some_and(|at| at.elapsed() < Duration::from_millis(400))
            && !writing.get_untracked()
            && current.with_untracked(|c| c.as_ref().is_some_and(|c| !c.chatting()))
    };
    crate::board::board(true, move || typing.get() && !writing.get(), move |stroke| {
        if let Some(open) = current.get_untracked() {
            stroked(&open, stroke);
        }
    });
    let caret = move || {
        let (x, y, high) = current.with_untracked(|c| c.as_ref().and_then(|c| c.term.caret()))?;
        // As far in as the picture is.
        Some((x + 8.0, y, high))
    };
    typist(field, typing, "pane.typed", Some(Rc::new(caret)), keep, move || held.any(), move |typed| {
        let Some(open) = current.get_untracked() else { return };
        match typed {
            Typed::Enter => open.key(Key::Enter, held.take()),
            Typed::Text(gone, new) => {
                let mut out = vec![0x7f; gone];
                let mut letters = new.chars();
                match (letters.next(), letters.next()) {
                    (Some(c), None) if gone == 0 && held.any() => out.extend(keys::letter(c, held.take())),
                    _ => out.extend(new.bytes()),
                }
                open.bytes(out);
            }
        }
    })
}

fn start_pane(computer: String, at: PaneRef, focus: watch::Receiver<String>, turn: Arc<Mutex<()>>) -> Open {
    let (sizes, sized) = unbounded_channel();
    let room = room::enter(&computer, &at);
    let term = room.terminal(sizes, |out| terminal(&at, out));
    dress(&term);
    let open = Open {
        talk: room.talk,
        room,
        input: signal_with(None, SignalEquals::Never),
        stalled: signal(false),
        ask: signal(None),
        files: signal(false),
        side: signal(None),
        term,
        computer,
        at,
    };
    // An agent of the open format says itself what it waits for.
    let (says, asks) = (open.talk, open.ask);
    let said = computed(move || says.with(|t| t.as_ref().filter(|t| t.agent.is_some()).map(|t| t.ask.clone())));
    effect(move || {
        if let Some(ask) = said.get() {
            asks.set(ask);
        }
    });
    connect(&open, sized, focus, turn);
    open
}

pub fn theme() -> Theme {
    if dark() { Theme::GRAPHITE } else { Theme::PAPER }
}

fn terminal(at: &PaneRef, out: Box<dyn Fn(Out) + Send + Sync>) -> Term {
    Term::new(TermOptions {
        theme: untracked(theme),
        font_size: prefs::now().font,
        remote_history: at.source != comet_core::Source::Rex,
        fit: false,
        out,
    })
}

/// Has a terminal look as the person likes, while a page shows it.
fn dress(term: &Term) {
    let dressed = term.clone();
    effect(move || dressed.set_theme(theme()));
    let sized = term.clone();
    effect(move || {
        sized.set_font_size(prefs::with(|p| p.font));
        sized.set_style(prefs::with(prefs::Prefs::style));
    });
}

/// Joins the terminal to the pane while it is in front.
fn connect(
    open: &Open,
    mut sized: UnboundedReceiver<Out>,
    mut focus: watch::Receiver<String>,
    turn: Arc<Mutex<()>>,
) {
    let (computer, at) = (open.computer.clone(), open.at.clone());
    let (input, stalled, asks, says) = (open.input, open.stalled, open.ask, open.talk);
    let (stands, compacts) = (open.room.stands, open.room.compacts);
    let (term, drawn) = (open.term.clone(), open.room.drawn);
    spawn(async move {
        // Until the view says better, a phone's.
        let mut size = (46, 40);
        let mut shortened = Instant::now();
        loop {
            while *focus.borrow_and_update() != at.pane {
                if focus.changed().await.is_err() {
                    return;
                }
            }
            // The pane before this one has to be let go first: closing it
            // puts the window back as it was.
            let _mine = turn.lock().await;
            if *focus.borrow() != at.pane {
                continue;
            }
            while let Ok(out) = sized.try_recv() {
                if let Out::Grid(grid) = out {
                    size = (grid.cols, grid.rows);
                }
            }
            let Some(host) = store::host(&computer) else { return };
            let place = at.clone();
            let Some(mut link) = network(async move { host.open(place, size.0, size.1) }).await else { return };
            input.set(Some(link.input.clone()));
            let mut looked = Instant::now();
            let mut dirty = false;
            loop {
                tokio::select! {
                    event = link.events.recv() => {
                        let Some(event) = event else { break };
                        if stalled.get_untracked() != (event == PaneEvent::Stalled) {
                            stalled.set(event == PaneEvent::Stalled);
                        }
                        dirty = true;
                        if matches!(event, PaneEvent::Snapshot(_) | PaneEvent::Data(_)) && !drawn.get_untracked() {
                            drawn.set(true);
                        }
                        match event {
                            PaneEvent::Snapshot(snapshot) => drop(term.restore(&snapshot)),
                            PaneEvent::Resize { cols, rows } => term.resize(cols, rows),
                            PaneEvent::Reset => term.reset(),
                            PaneEvent::Data(data) => term.write(&data),
                            PaneEvent::Stalled => {}
                            PaneEvent::Closed => {
                                input.set(None);
                                if let Some(host) = store::host(&computer) {
                                    host.refresh();
                                }
                                return;
                            }
                        }
                    }
                    Some(out) = sized.recv() => {
                        let _ = link.input.send(match out {
                            Out::Bytes(bytes) => PaneInput::Bytes(bytes),
                            Out::Scroll(rows) => PaneInput::Scroll(rows),
                            Out::Grid(grid) => {
                                size = (grid.cols, grid.rows);
                                PaneInput::Resize { cols: grid.cols, rows: grid.rows }
                            }
                        });
                    }
                    changed = focus.changed() => {
                        if changed.is_err() || *focus.borrow_and_update() != at.pane {
                            break;
                        }
                    }
                    () = timer(Duration::from_millis(150)), if dirty => looked -= Duration::from_secs(1),
                }
                // What the agent asks stands on its screen.
                if dirty && looked.elapsed() > Duration::from_millis(400) {
                    (dirty, looked) = (false, Instant::now());
                    // Some say so themselves.
                    if says.with_untracked(|t| t.as_ref().is_some_and(|t| t.agent.is_some())) {
                        continue;
                    }
                    let screen = term.screen_text();
                    // A list over it does not change what it may do.
                    let may = menu::stands(&screen);
                    if may.is_some() && stands.get_untracked() != may {
                        stands.set(may);
                    }
                    // Its record has what waited a moment after its screen
                    // says that it is done: until then nothing is offered.
                    let shorter = menu::compacts(&screen);
                    if shorter {
                        shortened = Instant::now();
                    }
                    if shorter != compacts.get_untracked() {
                        if shorter || shortened.elapsed() > Duration::from_secs(2) {
                            compacts.set(shorter);
                        } else {
                            dirty = true;
                        }
                    }
                    let now = ask(&screen);
                    if asks.with_untracked(|a| *a != now) {
                        asks.set(now);
                    }
                }
            }
            input.set(None);
            drop(link.input);
            // Until the far end has let go, but not forever.
            tokio::select! {
                () = async { while link.events.recv().await.is_some() {} } => {}
                () = timer(Duration::from_millis(1500)) => {}
            }
        }
    });
}

/// A pane's conversation, or its terminal.
fn pane_view(open: Open, typing: Signal<bool>, writing: Signal<bool>, field: ElementRef) -> AnyElement {
    let asked = open.clone();
    // 0 the terminal, 1 its conversation is on its way, 2 it is there.
    let face = computed(move || if asked.chatting() { 2 } else { u8::from(asked.waiting()) });
    // Was it there when the page came, it comes with it.
    let there = stored(untracked(|| face.get()) == 2);
    dynamic(move || match face.get() {
        0 => surface(open.clone(), typing, writing, field.clone()).into_element(),
        1 => chat::loading(open.clone()).into_element(),
        _ => {
            let page = view().absolute().inset_0().child(chat::chat(open.clone()));
            if there.with(|t| std::mem::replace(t, false)) {
                return page.into_element();
            }
            page.bind_motion(&motion().entering(MotionPreset::FadeInUp)).into_element()
        }
    })
    .into_element()
}

/// How far a finger goes, in points, before it no longer taps.
const SLIP: f32 = 8.0;

fn surface(open: Open, typing: Signal<bool>, writing: Signal<bool>, field: ElementRef) -> impl IntoElement {
    let term = open.term.clone();
    let drawn = term.clone();
    // The finger: where it is, when, and how fast.
    let finger = stored((0.0_f32, 0.0_f64, 0.0_f32));
    // Where it came down, and whether it went from there: lifting it is then
    // no tap, though the platform may say so.
    let landed = stored((0.0_f32, 0.0_f32, false));
    let (dragged, flung, tapped, inset, scrolled) = (term.clone(), term.clone(), term.clone(), term.clone(), term.clone());
    let whole = open.clone();
    let (asks, stalled) = (open.ask, open.stalled);
    effect(move || {
        let below = match (writing.get(), typing.get()) {
            (true, _) => keys::HEIGHT + 119.0,
            (_, true) if !on_mac() => keys::HEIGHT,
            _ => pill_room(),
        };
        let card = if asks.with(Option::is_some) && !writing.get() { 150.0 } else { 0.0 };
        inset.set_insets(top_edge() + 62.0, below + card);
    });
    let (shown, computer) = (open.room.drawn, open.computer.clone());
    let sized = open.term.clone();
    let screen = view().absolute().inset_0().pb_keyboard().child(
        view()
            .flex_1()
            // Until it draws again, its last picture is stretched to fit.
            .on_layout(move |_: &Bounds<Points>| {
                let term = sized.clone();
                spawn(async move {
                    for wait in [16, 120] {
                        timer(Duration::from_millis(wait)).await;
                        term.redraw();
                    }
                });
            })
            .px(px(8.0))
            .label(|| t!("pane.screen"))
            .on_touch(move |e: &TouchEvent| {
                let Some(point) = e.points.first() else { return };
                let y = point.page.y.0;
                match e.phase {
                    TouchPhase::Start => {
                        finger.with(|f| *f = (y, e.timestamp, 0.0));
                        landed.with(|l| *l = (point.page.x.0, y, e.points.len() > 1));
                        dragged.touch();
                    }
                    TouchPhase::Move => {
                        landed.with(|l| l.2 |= (point.page.x.0 - l.0).hypot(y - l.1) > SLIP);
                        let dy = finger.with(|f| {
                            let (dy, dt) = (y - f.0, (e.timestamp - f.1).max(1.0));
                            *f = (y, e.timestamp, dy / dt as f32 * 1000.0);
                            dy
                        });
                        dragged.drag(dy, point.location.x.0 - 8.0, point.location.y.0);
                    }
                    _ => {
                        // A finger that rested before it left throws nothing.
                        let (_, at, speed) = finger.get();
                        flung.fling(if e.timestamp - at < 60.0 { speed } else { 0.0 });
                    }
                }
            })
            .on_wheel(move |e: &WheelEvent| {
                scrolled.drag(crate::ui::wheeled(e).1, e.position.x.0 - 8.0, e.position.y.0);
            })
            .on_press(move |e: &PressEvent| {
                if landed.get().2 {
                    return;
                }
                let touched = tapped.tap(e.position.x.0 - 8.0, e.position.y.0);
                if let Touched::Link(link) = touched {
                    if let Some(artifact) = comet_core::artifact::Artifact::parse(&link, "") {
                        let away = matches!(artifact.place, comet_core::artifact::Place::Url(_));
                        if away && prefs::now().wary {
                            let whole = whole.clone();
                            store::offer(link, "common.open", move || artifact::show(&whole, artifact.clone()));
                        } else {
                            artifact::show(&whole, artifact);
                        }
                    }
                } else if on_mac() && !writing.get_untracked() {
                    field.focus();
                } else if typing.get_untracked() || writing.get_untracked() {
                    store::typed(&whole.at, false);
                    dismiss_keyboard();
                // A click on something the program shows is not meant to type.
                } else if !stalled.get_untracked() && touched != (Touched::Click { typing: false }) {
                    field.focus();
                }
            })
            .child(
                gpu_view()
                    .renderer(move || Painter::new(drawn.clone()))
                    .prop("glide", || serde_json::Value::from(prefs::with(|p| u8::from(p.glide))))
                    .flex_1(),
            ),
    );
    // Until the pane shows anything.
    let coming = dynamic(move || {
        let computer = computer.clone();
        (!shown.get()).then(|| {
            let line = move || match store::live(&computer) {
                Some(live) if live.state.phase == Phase::Online => t!("pane.opening"),
                Some(live) => t!("common.connecting_to", name = live.shown_name()),
                None => String::new(),
            };
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::None)
                .child(on_the_way(line, || "common.slow", PAGE))
        })
    });
    view().absolute().inset_0().child(screen).child(coming)
}
