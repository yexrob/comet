//! Conversations. They belong to the app, not to a page: one that was left
//! and is opened again is there at once, where it was.

use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use comet_core::{
    AgentState, Fault, PaneRef, Session,
    chat::{Leave, Mood, Talk, form::Pick},
};
use comet_term::{Out, Term};
use nsh_core::prelude::*;
use tokio::sync::{mpsc::UnboundedSender, watch};

use crate::store::{self, network};

/// How many are kept that no page shows.
const KEPT: usize = 24;
/// How many of those are followed. An SSH server gives one connection ten
/// programs at once; Comet's own has no such limit.
const FOLLOWED: usize = 2;
/// How many are read once ahead where that few are followed.
const AHEAD_FEW: usize = 4;
const FOLLOWED_PAIRED: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Load {
    /// Not known yet whether there is one, or it is being read.
    Looking,
    Here,
    /// Its agent has not begun one: the terminal is there until it does.
    Unsaid,
    /// The program there keeps none that can be read.
    None,
    /// The person did not want to wait.
    Stopped,
}

#[derive(Clone)]
pub struct Room {
    computer: String,
    at: PaneRef,
    pub talk: Signal<Option<Talk>>,
    pub load: Signal<Load>,
    /// What was typed and not sent.
    pub draft: Signal<String>,
    /// What the line to type in is to hold instead, its end in sight.
    pub puts: Signal<Option<String>>,
    /// Pictures that go with it.
    pub sent: Signal<Vec<crate::photo::Sent>>,
    /// Those that are not on the computer yet.
    pub going: Signal<Vec<crate::carry::Going>>,
    /// What was said to an agent at work whose record has it only once it
    /// was read, with how often the same was said before.
    pub waits: Signal<Vec<(String, Vec<String>, usize)>>,
    /// What its agent says on its screen that it may do.
    pub stands: Signal<Option<Leave>>,
    /// It makes its conversation shorter, and reads nothing until then.
    pub compacts: Signal<bool>,
    /// Its words are being sent at once: not twice at a time.
    pub steers: Stored<bool>,
    /// What it was told that it may do, and what its record said then: that
    /// says it only once there is another message.
    pub granted: Signal<Option<(Leave, Option<Leave>)>>,
    /// What it could not be given: it was not started for that.
    pub withheld: Signal<Vec<Leave>>,
    pub unfolded: Signal<HashSet<u64>>,
    /// What was chosen of what its agent asks, by the item that asks.
    pub picks: Signal<(u64, Vec<Pick>)>,
    /// Those are being typed there.
    pub giving: Signal<bool>,
    /// The item at the top, unless the end is shown.
    pub place: Stored<Option<u64>>,
    /// Its terminal as it was last seen, and who hears of its size.
    screen: Stored<Option<(Term, Arc<Mutex<UnboundedSender<Out>>>)>>,
    /// Whether the terminal shows anything of the pane yet.
    pub drawn: Signal<bool>,
    /// It is not read while no page shows it.
    asleep: Stored<bool>,
    /// How many pages show it.
    users: Stored<u32>,
    /// A change ends the reading.
    turn: watch::Sender<u32>,
}

thread_local! {
    /// The one entered last is last.
    static ROOMS: RefCell<Vec<Room>> = const { RefCell::new(Vec::new()) };
}

/// Changes when a conversation is added or goes.
#[derive(Clone, Default)]
struct Turnover(u32);

fn turned_over() {
    store::owned(async { global::<Turnover>().update(|t| t.0 += 1) });
}

/// What the agent in a tab does at this moment, if its conversation is read;
/// with `alone`, only the one in that very pane.
pub fn doing(computer: &str, at: &PaneRef, alone: bool) -> Option<String> {
    global::<Turnover>().with(|_| ());
    let mine = |r: &&Room| {
        r.computer == computer && r.at.source == at.source && r.at.session == at.session && r.at.tab == at.tab && (!alone || r.at.pane == at.pane) && !r.asleep.get()
    };
    let rooms: Vec<Room> = ROOMS.with_borrow(|all| all.iter().rev().filter(mine).cloned().collect());
    rooms.iter().find_map(|r| r.talk.with(|t| t.as_ref().and_then(crate::chat::headline)))
}

/// The conversation in a pane, for as long as the owner lives.
pub fn enter(computer: &str, at: &PaneRef) -> Room {
    let room = room(computer, at);
    room.users.with(|u| *u += 1);
    if room.asleep.with(|a| std::mem::replace(a, false)) {
        // What was read stays until there is more.
        if room.talk.with_untracked(Option::is_none) {
            room.load.set(Load::Looking);
        }
        room.follow();
    }
    let left = room.clone();
    cleanup(move || {
        left.users.with(|u| *u -= 1);
        tidy();
    });
    room
}

fn room(computer: &str, at: &PaneRef) -> Room {
    let old = ROOMS.with_borrow_mut(|all| {
        let found = all.iter().position(|r| r.computer == computer && r.at == *at)?;
        Some(all.remove(found))
    });
    let room = old.unwrap_or_else(|| {
        let room = store::rooted(|| Room {
            computer: computer.to_owned(),
            at: at.clone(),
            talk: signal(None),
            load: signal(Load::Looking),
            draft: signal(String::new()),
            puts: signal(None),
            sent: signal(Vec::new()),
            going: signal(Vec::new()),
            waits: signal(Vec::new()),
            stands: signal(None),
            compacts: signal(false),
            steers: stored(false),
            granted: signal(None),
            withheld: signal(Vec::new()),
            unfolded: signal(HashSet::new()),
            picks: signal((0, Vec::new())),
            giving: signal(false),
            place: stored(None),
            screen: stored(None),
            drawn: signal(false),
            asleep: stored(false),
            users: stored(0),
            turn: watch::Sender::new(0),
        });
        room.follow();
        turned_over();
        room
    });
    ROOMS.with_borrow_mut(|all| all.push(room.clone()));
    room
}

fn is_known(computer: &str, at: &PaneRef) -> bool {
    ROOMS.with_borrow(|all| all.iter().any(|r| r.computer == computer && r.at == *at))
}

thread_local! {
    /// The computers whose conversations are being read ahead, and what was
    /// tried there.
    static AHEAD: RefCell<Vec<(String, Vec<PaneRef>, bool)>> = const { RefCell::new(Vec::new()) };
}

/// Reads the conversations of a computer's agents before they are opened,
/// one after the other, those that need the person first.
pub fn read_ahead(computer: &str, paired: bool, far: bool, sessions: &[Session]) {
    let most = match (far, paired) {
        // A relay is slow, and the first reading of each is long.
        (true, _) => 2,
        (_, true) => FOLLOWED_PAIRED,
        _ => AHEAD_FEW,
    };
    let mut wanted: Vec<(AgentState, PaneRef)> = Vec::new();
    for session in sessions {
        for (tab, pane) in session.panes() {
            if let Some(agent) = &pane.agent {
                let at = PaneRef {
                    source: session.source,
                    session: session.id.clone(),
                    tab: tab.id.clone(),
                    pane: pane.id.clone(),
                };
                wanted.push((agent.state, at));
            }
        }
    }
    wanted.sort_by_key(|(state, _)| *state);
    wanted.truncate(most);
    let begin = AHEAD.with_borrow_mut(|all| {
        let at = all.iter().position(|a| a.0 == computer).unwrap_or_else(|| {
            all.push((computer.to_owned(), Vec::new(), false));
            all.len() - 1
        });
        let (_, tried, busy) = &mut all[at];
        wanted.retain(|(_, at)| !tried.contains(at) && !is_known(computer, at));
        if *busy || wanted.is_empty() {
            return false;
        }
        tried.extend(wanted.iter().map(|(_, at)| at.clone()));
        *busy = true;
        true
    });
    if !begin {
        return;
    }
    let computer = computer.to_owned();
    store::owned(async move {
        for (_, at) in wanted {
            if is_known(&computer, &at) {
                continue;
            }
            let room = room(&computer, &at);
            for _ in 0..60 {
                timer(Duration::from_millis(250)).await;
                if room.load.get_untracked() != Load::Looking {
                    break;
                }
            }
            tidy();
        }
        AHEAD.with_borrow_mut(|all| all.iter_mut().filter(|a| a.0 == computer).for_each(|a| a.2 = false));
    });
}

/// Ends those no page shows that hold nothing, and the oldest. Of the others
/// only the latest go on being read.
fn tidy() {
    ROOMS.with_borrow_mut(|all| {
        let (mut kept, mut followed) = (0, 0);
        // The latest is last.
        let mut goes: Vec<bool> = all
            .iter()
            .rev()
            .map(|room| {
                if room.users.get() > 0 {
                    return false;
                }
                let talks = room.talk.with_untracked(Option::is_some);
                // Read ahead, and not there yet.
                let looking = matches!(room.load.get_untracked(), Load::Looking | Load::Unsaid) && !room.asleep.get();
                let empty = !talks
                    && !looking
                    && room.screen.with(|s| s.is_none())
                    && room.draft.with_untracked(String::is_empty)
                    && room.sent.with_untracked(Vec::is_empty)
                    && room.going.with_untracked(Vec::is_empty);
                kept += usize::from(!empty);
                if empty || kept > KEPT {
                    return true;
                }
                let most = if store::is_paired(&room.computer) { FOLLOWED_PAIRED } else { FOLLOWED };
                followed += usize::from(talks || looking);
                if !(talks || looking) || followed > most {
                    room.asleep.with(|a| *a = true);
                    room.end();
                }
                false
            })
            .collect();
        goes.reverse();
        let mut goes = goes.into_iter();
        all.retain(|room| {
            let goes = goes.next().unwrap_or(false);
            if goes {
                room.end();
            }
            !goes
        });
    });
}

impl Room {
    /// The terminal of this pane, with what it last showed. A second page
    /// of the same pane makes one of its own.
    pub fn terminal(&self, sizes: UnboundedSender<Out>, make: impl FnOnce(Box<dyn Fn(Out) + Send + Sync>) -> Term) -> Term {
        if self.users.get() > 1 {
            return make(Box::new(move |out| drop(sizes.send(out))));
        }
        if let Some((term, to)) = self.screen.get() {
            *to.lock().unwrap() = sizes;
            return term;
        }
        let to = Arc::new(Mutex::new(sizes));
        let heard = to.clone();
        let term = make(Box::new(move |out| drop(heard.lock().unwrap().send(out))));
        self.screen.with(|s| *s = Some((term.clone(), to)));
        term
    }

    fn end(&self) {
        self.turn.send_modify(|t| *t += 1);
    }

    /// Stops reading; the terminal is there meanwhile.
    pub fn stop(&self) {
        self.end();
        self.load.set(Load::Stopped);
    }

    /// Reads on after a stop.
    pub fn again(&self) {
        self.load.set(Load::Looking);
        self.follow();
    }

    fn follow(&self) {
        self.end();
        let mut stop = self.turn.subscribe();
        let room = self.clone();
        store::owned(async move {
            tokio::select! {
                () = room.read() => {}
                _ = stop.changed() => {}
            }
        });
    }

    async fn read(&self) {
        let mut failed = 0;
        loop {
            // Shows how a long one loads, in tests.
            #[cfg(debug_assertions)]
            if let Some(wait) = std::env::var("COMET_DEMO_SLOW").ok().and_then(|w| w.parse().ok()) {
                timer(Duration::from_millis(wait)).await;
            }
            let Some(host) = store::host(&self.computer) else {
                timer(Duration::from_secs(1)).await;
                continue;
            };
            let (at, mut stop) = (self.at.clone(), self.turn.subscribe());
            let found = network(async move {
                tokio::select! {
                    talk = host.chat(&at) => Some(talk),
                    // So that it is not read to the end for nobody.
                    _ = stop.changed() => None,
                }
            });
            match found.await.flatten() {
                Some(Ok(mut talk)) => loop {
                    let now = talk.borrow_and_update().clone();
                    let gone = now.mood == Mood::Gone;
                    let load = match () {
                        () if gone => Load::None,
                        () if now.unsaid => Load::Unsaid,
                        () => Load::Here,
                    };
                    // Its record has caught up with what it was told.
                    if self.granted.with_untracked(|g| g.is_some_and(|(_, was)| was != now.how.leave)) {
                        self.granted.set(None);
                    }
                    self.talk.set((load == Load::Here).then_some(now));
                    if self.load.get_untracked() != load {
                        self.load.set(load);
                    }
                    if gone || talk.changed().await.is_err() {
                        break;
                    }
                },
                // Right after connecting it may not be known yet.
                Some(Err(Fault::Remote(_))) => {
                    failed += 1;
                    if failed > 1 && self.load.get_untracked() == Load::Looking {
                        self.load.set(Load::None);
                    }
                }
                _ => {}
            }
            // An agent may be started later in a pane that is open.
            let soon = self.load.get_untracked() == Load::Looking;
            timer(Duration::from_secs(if soon { 1 } else { 4 })).await;
        }
    }
}
