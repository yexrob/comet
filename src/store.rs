//! The computers and what is open. Pages read and change them here.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, LazyLock},
    time::Duration,
};

use comet_core::{
    AgentState, Fault, Session,
    PaneRef, Source,
    artifact::{Artifact, Place},
    host::{Host, HostState, Paired, Phase, Way},
    ssh::{Auth, Target},
};
use comet_link::{identity::Identity, invite::Invite, wire::Peer};
use nsh_core::{
    platform::{Lifecycle, NetworkKind},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

use crate::{prefs, words::t};

/// The network runs beside the interface, never on its thread.
static NETWORK: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("threads for the network")
});

/// Runs `work` on the network's threads; await the answer in a task here.
pub async fn network<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Option<T> {
    NETWORK.spawn(work).await.ok()
}

/// Runs `work` here, where it can start tasks of the network's.
pub fn on_network<T>(work: impl FnOnce() -> T) -> T {
    let _here = NETWORK.enter();
    work()
}

thread_local! {
    /// The key other devices know this very computer by, where it lets them in.
    pub static OWN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// What a phone calls itself. The system does not tell its own name.
fn device() -> String {
    if cfg!(target_os = "ios") {
        return "iPhone".into();
    }
    // What the person calls this Mac.
    let said = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output();
    let said = said.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    if said.is_empty() { "Mac".into() } else { said }
}

/// A computer as it is saved. The secret is in the keychain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub user: String,
    pub trusted: Option<String>,
    /// `laptop`, `desktop`, `studio` or `server`.
    #[serde(default)]
    pub icon: String,
    /// It runs Comet: where it is and the key it shows. All goes through
    /// that, and nothing above but the name and the icon counts.
    #[serde(default)]
    pub peer: Option<Peer>,
}

impl Computer {
    pub fn icon(&self) -> String {
        if self.icon.is_empty() { "laptop".to_owned() } else { self.icon.clone() }
    }

    /// This Mac is saved without a name until the person gives it one.
    pub fn shown_name(&self) -> String {
        if is_here(&self.id) && (self.name.is_empty() || self.name == MINE) { t!("common.this_mac") } else { self.name.clone() }
    }
}

#[derive(Clone)]
pub struct Live {
    pub computer: Computer,
    pub host: Host,
    pub state: HostState,
}

impl Live {
    /// Its own name, where the person gave it none.
    pub fn shown_name(&self) -> String {
        let own = self.state.offer.hostname.trim_end_matches(".local");
        if !is_here(&self.computer.id) && self.computer.name == self.computer.address && !own.is_empty() {
            own.to_owned()
        } else {
            self.computer.shown_name()
        }
    }

    /// Where a session can be made.
    pub fn sources(&self) -> Vec<Source> {
        let offer = &self.state.offer;
        [
            (offer.rex.is_some(), Source::Rex),
            (offer.tmux.is_some(), Source::Tmux),
            (offer.herdr.is_some(), Source::Herdr),
        ]
        .into_iter()
        .filter_map(|(on, source)| on.then_some(source))
        .collect()
    }
}

impl PartialEq for Live {
    fn eq(&self, other: &Self) -> bool {
        self.computer == other.computer && self.state == other.state
    }
}

/// The id of the Mac that Comet itself runs on.
pub const HERE: &str = "here";

/// The way to its shell, where there is one: on a Mac, in Comet's own app.
pub static DOOR: std::sync::OnceLock<comet_core::host::Door> = std::sync::OnceLock::new();

pub fn is_here(id: &str) -> bool {
    id == HERE
}

/// A page over the list.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// A tab, at one of its panes.
    Pane { computer: String, at: PaneRef },
    /// The computer's screen: what there is to look at there.
    Desk { computer: String },
    /// One of its windows, or its whole desktop, over that.
    Look { computer: String },
}

/// Something an agent made that is open: one more pane of the tab it came
/// from, which only the phone knows of.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// Unlike any pane's.
    pub id: String,
    pub computer: String,
    /// The pane it was opened from.
    pub from: PaneRef,
    pub artifact: Artifact,
    pub how: How,
}

/// How something that was made is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum How {
    /// Over the page, until it is swiped away.
    #[default]
    Pop,
    /// In the upper part of the screen, with the tab below it.
    Half,
    /// As one more pane of the tab.
    Page,
}

/// Which window or pane was asked to come to the front, and the how manieth
/// such wish it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wish(pub u32, pub String);

pub fn wish(id: &str) {
    global::<Wish>().update(|w| *w = Wish(w.0 + 1, id.to_owned()));
}

/// Opens it for the pane it came from. What is open as a pane comes to the
/// front instead.
pub fn open_window(computer: &str, from: &PaneRef, artifact: Artifact, how: How) {
    let mut id = String::new();
    store().update(|s| {
        let same = |w: &&Window| {
            w.computer == computer && w.from.session == from.session && w.from.tab == from.tab && w.artifact.place == artifact.place
        };
        if let Some(open) = s.windows.iter().find(same) {
            id.clone_from(&open.id);
            return;
        }
        s.next += 1;
        id = format!("made:{}", s.next);
        s.windows.push(Window { id: id.clone(), computer: computer.to_owned(), from: from.clone(), artifact, how });
    });
    let how = window_of_now(&id).filter(|w| w.how == How::Page).map_or(how, |_| How::Page);
    set_how(&id, how);
}

fn window_of_now(id: &str) -> Option<Window> {
    store().with_untracked(|s| s.windows.iter().find(|w| w.id == id).cloned())
}

/// Shows it another way. There is room for one over the page, and for one
/// above the tab.
pub fn set_how(id: &str, how: How) {
    let Some(this) = window_of_now(id) else { return };
    store().update(|s| {
        s.windows.retain(|w| w.id == id || how == How::Page || w.how != how || !w.is_of(&this.computer, &this.from));
        if let Some(window) = s.windows.iter_mut().find(|w| w.id == id) {
            window.how = how;
        }
    });
    if how == How::Page {
        wish(id);
    }
}

impl Window {
    fn is_of(&self, computer: &str, at: &PaneRef) -> bool {
        self.computer == computer && self.from.source == at.source && self.from.session == at.session && self.from.tab == at.tab
    }
}

/// The one of this tab that is shown so.
pub fn shown_as(computer: &str, at: &PaneRef, how: How) -> Option<String> {
    store().with(|s| s.windows.iter().find(|w| w.how == how && w.is_of(computer, at)).map(|w| w.id.clone()))
}

fn tab_of(at: &PaneRef) -> PaneRef {
    PaneRef { pane: String::new(), ..at.clone() }
}

/// Remembers whether a tab had the keyboard.
pub fn typed(at: &PaneRef, on: bool) {
    let at = tab_of(at);
    if store().with_untracked(|s| s.typed.contains(&at)) != on {
        store().update(|s| {
            if on { s.typed.insert(at) } else { s.typed.remove(&at) };
        });
    }
}

pub fn was_typed(at: &PaneRef) -> bool {
    store().with_untracked(|s| s.typed.contains(&tab_of(at)))
}

pub fn close_window(id: &str) {
    store().update(|s| s.windows.retain(|w| w.id != id));
}

pub fn window_of(id: &str) -> Option<Window> {
    store().with(|s| s.windows.iter().find(|w| w.id == id).cloned())
}

/// Those that are panes of the tab this pane is in.
pub fn windows(computer: &str, at: &PaneRef) -> Vec<Window> {
    let here = |w: &&Window| w.how == How::Page && w.is_of(computer, at);
    store().with(|s| s.windows.iter().filter(here).cloned().collect())
}

#[derive(Clone, Default)]
struct Store {
    computers: Vec<Live>,
    routes: Vec<(u32, Route)>,
    next: u32,
    /// Panes shown as a terminal although they have a chat.
    terminals: HashMap<String, bool>,
    /// What pages say they are called.
    titles: HashMap<Place, String>,
    windows: Vec<Window>,
    /// Tabs whose keyboard was open.
    typed: std::collections::HashSet<PaneRef>,
    gone: HashMap<String, Vec<Gone>>,
}

fn store() -> Signal<Store> {
    global::<Store>()
}

pub fn computers() -> Vec<Live> {
    store().with(|s| s.computers.clone())
}

pub fn ids() -> Vec<String> {
    store().with(|s| s.computers.iter().map(|c| c.computer.id.clone()).collect())
}

pub fn computer(id: &str) -> Option<Computer> {
    store().with_untracked(|s| s.computers.iter().find(|c| c.computer.id == id).map(|c| c.computer.clone()))
}

/// Does something on a computer and reads its sessions again. The answer, or
/// that it failed, goes to `then`.
fn ask<T: Send + 'static, F: Future<Output = comet_core::Result<T>> + Send + 'static>(
    id: &str,
    work: impl FnOnce(Host) -> F,
    then: impl FnOnce(T) + 'static,
) {
    let Some(host) = host(id) else { return };
    let done = network(work(host.clone()));
    owned(async move {
        match done.await {
            Some(Ok(answer)) => then(answer),
            Some(Err(fault)) => notice(t!("store.failed", why = fault)),
            None => {}
        }
        host.refresh();
    });
}

pub fn new_session(id: &str, source: Source) {
    let computer = id.to_owned();
    make_session(id, source, None, move |at| push(Route::Pane { computer, at }));
}

/// Makes a session and hands over its pane. It starts in the folder of
/// `from`, the pane the person is at.
pub fn make_session(id: &str, source: Source, from: Option<PaneRef>, then: impl FnOnce(PaneRef) + 'static) {
    let taken: Vec<String> = live_now(id)
        .and_then(|l| l.state.sessions)
        .into_iter()
        .flatten()
        .map(|s| s.name)
        .collect();
    let name = (1..).map(|n| format!("session-{n}")).find(|n| !taken.contains(n)).expect("numbers do not end");
    ask(id, |host| async move { host.new_session(source, &name, from.as_ref()).await }, then);
}

pub fn new_tab(id: &str, source: Source, session: &str) {
    let computer = id.to_owned();
    make_tab(id, source, session, None, move |at| push(Route::Pane { computer, at }));
}

/// Without `from` it starts where the session's tab in front is.
pub fn make_tab(id: &str, source: Source, session: &str, from: Option<PaneRef>, then: impl FnOnce(PaneRef) + 'static) {
    let session = session.to_owned();
    let from = from.or_else(|| {
        let sessions = live_now(id)?.state.sessions?;
        let of = sessions.iter().find(|s| s.source == source && s.id == session)?;
        let tab = of.tabs.iter().find(|t| t.id == of.active_tab).or(of.tabs.first())?;
        Some(crate::overview::ref_of(of, tab))
    });
    ask(id, |host| async move { host.new_tab(source, &session, from.as_ref()).await }, then);
}

/// Puts a pane beside this one: a shell, or `program` in it.
pub fn split(id: &str, at: &PaneRef, program: Option<&'static str>) {
    let at = at.clone();
    let work = |host: Host| async move {
        let made = host.split(&at, false).await?;
        match program {
            Some(program) => {
                BEGUN.lock().unwrap().insert(made.pane.clone());
                host.launch(&made, program).await
            }
            None => Ok(()),
        }
    };
    ask(id, work, |()| {});
}

/// How long a close can be taken back.
const REGRET: Duration = Duration::from_millis(5000);

/// What is no longer shown, and ends soon: a tab, or one pane of it.
#[derive(Debug, Clone, PartialEq)]
struct Gone {
    turn: u32,
    at: PaneRef,
    whole: bool,
}

/// Takes what is being closed out of what the computer lists.
fn trim(state: &mut HostState, gone: &[Gone]) {
    let Some(sessions) = state.sessions.as_mut().filter(|_| !gone.is_empty()) else { return };
    for session in sessions.iter_mut() {
        let mine: Vec<_> = gone.iter().filter(|g| g.at.source == session.source && g.at.session == session.id).collect();
        session.tabs.retain(|tab| !mine.iter().any(|g| g.whole && g.at.tab == tab.id));
        for tab in &mut session.tabs {
            tab.panes.retain(|pane| !mine.iter().any(|g| !g.whole && g.at.tab == tab.id && g.at.pane == pane.id));
        }
    }
    sessions.retain(|s| !s.tabs.is_empty());
}

/// Calls a tab so. Without a name, it is called by itself again.
pub fn name_tab(id: &str, at: &PaneRef, name: &str) {
    let (at, name) = (at.clone(), name.to_owned());
    ask(id, move |host| async move { host.rename_tab(at.source, &at.session, &at.tab, &name).await }, |()| {});
}

pub fn close_pane(id: &str, at: &PaneRef) {
    close(id, at, false);
}

pub fn close_tab(id: &str, at: &PaneRef) {
    close(id, at, true);
}

/// Hides it now and ends it once nobody took that back: what ran there
/// cannot be brought back.
fn close(id: &str, at: &PaneRef, whole: bool) {
    let (id, at) = (id.to_owned(), at.clone());
    let turn = global::<Notice>().with_untracked(|n| n.turn) + 1;
    let gone = Gone { turn, at: at.clone(), whole };
    store().update(|s| s.gone.entry(id.clone()).or_default().push(gone.clone()));
    show_again(&id);
    let back = {
        let id = id.clone();
        move || {
            store().update(|s| {
                if let Some(all) = s.gone.get_mut(&id) {
                    all.retain(|g| g.turn != turn);
                }
            });
            show_again(&id);
        }
    };
    let line = t!(if whole { "store.closed.tab" } else { "store.closed.split" });
    offer(line, "common.undo", back.clone());
    owned(async move {
        timer(REGRET).await;
        if !store().with_untracked(|s| s.gone.get(&id).is_some_and(|all| all.contains(&gone))) {
            return;
        }
        let Some(host) = host(&id) else { return back() };
        let done = network(async move {
            match whole {
                true => host.close_tab(at.source, &at.session, &at.tab).await,
                false => host.close_pane(&at).await,
            }
        })
        .await;
        if !matches!(done, Some(Ok(()))) {
            notice(t!("store.still_open"));
            return back();
        }
        // The list without it is on its way.
        timer(Duration::from_millis(3000)).await;
        back();
    });
}

/// Shows what the computer said last, less what is being closed.
fn show_again(id: &str) {
    store().update(|s| {
        let gone = s.gone.get(id).cloned().unwrap_or_default();
        if let Some(live) = s.computers.iter_mut().find(|c| c.computer.id == id) {
            let mut state = live.host.state().borrow().clone();
            trim(&mut state, &gone);
            live.state = state;
        }
    });
}

pub fn live_now(id: &str) -> Option<Live> {
    store().with_untracked(|s| s.computers.iter().find(|c| c.computer.id == id).cloned())
}

/// Whether everything goes through Comet on the computer.
pub fn is_paired(id: &str) -> bool {
    host(id).is_some_and(|h| h.is_paired() || h.is_here())
}

/// How long an echo from a computer takes.
pub fn late(id: &str) -> std::time::Duration {
    live_now(id).and_then(|l| l.state.latency).unwrap_or_default()
}

/// Says something at the top for a moment.
pub fn notice(line: impl Into<String>) {
    let line = line.into();
    global::<Notice>().update(|n| *n = Notice { turn: n.turn + 1, line, act: None });
}

/// The same, with a button.
pub fn offer(line: impl Into<String>, label: &'static str, run: impl Fn() + 'static) {
    let (line, act) = (line.into(), Some(Act { label, run: Rc::new(run) }));
    global::<Notice>().update(|n| *n = Notice { turn: n.turn + 1, line, act });
}

/// Names a tab among all computers.
pub fn tab_key(computer: &str, source: Source, session: &str, tab: &str) -> String {
    format!("{computer}/{}/{session}/{tab}", source.name())
}

/// Which report says that an agent in a tab is done, or could not go on.
/// One that waits for an answer goes on waiting when it was looked at.
fn over(tab: &comet_core::Tab) -> Option<String> {
    let all: Vec<&str> = tab
        .panes
        .iter()
        .filter_map(|p| p.agent.as_ref())
        .filter(|a| matches!(a.state, AgentState::Done | AgentState::Error))
        .map(|a| a.stamp.as_str())
        .collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// Whether an agent in a tab came to an end nobody has looked at.
pub fn is_news(computer: &str, session: &Session, tab: &comet_core::Tab) -> bool {
    over(tab).is_some() && prefs::with(|p| !p.seen.contains_key(&tab_key(computer, session.source, &session.id, &tab.id)))
}

/// What was looked at, after a computer told how its tabs are. `first` when
/// they were not followed until now: an agent may have ended once more.
fn looked_at(seen: &mut BTreeMap<String, String>, computer: &str, sessions: &[Session], front: Option<&str>, first: bool) {
    let mut there = BTreeMap::new();
    for session in sessions {
        for tab in &session.tabs {
            let key = tab_key(computer, session.source, &session.id, &tab.id);
            let Some(stamp) = over(tab) else { continue };
            let same = seen.get(&key).is_some_and(|old| !first || *old == stamp);
            if same || front == Some(key.as_str()) {
                there.insert(key, stamp);
            }
        }
    }
    let mine = format!("{computer}/");
    seen.retain(|key, _| !key.starts_with(&mine));
    seen.append(&mut there);
}

thread_local! {
    /// The tab the person looks at.
    static FRONT: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// Says which tab the person looks at now.
pub fn look_at(tab: Option<(&str, &PaneRef)>) {
    let now = tab.map(|(computer, at)| (computer.to_owned(), tab_key(computer, at.source, &at.session, &at.tab)));
    FRONT.set(now.clone());
    if let Some((computer, _)) = now
        && let Some(sessions) = live_now(&computer).and_then(|l| l.state.sessions)
    {
        look_over(&computer, &sessions, false);
    }
}

fn look_over(computer: &str, sessions: &[Session], first: bool) {
    let front = FRONT.with_borrow(|f| f.as_ref().map(|f| f.1.clone()));
    let old = prefs::with_now(|p| p.seen.clone());
    let mut new = old.clone();
    looked_at(&mut new, computer, sessions, front.as_deref(), first);
    if new != old {
        prefs::change(|p| p.seen = new);
    }
}

/// Says that an agent waits or is done, unless it is what one looks at.
fn tell(id: &str, old: &HostState, new: &HostState) {
    let (Some(old), Some(new)) = (&old.sessions, &new.sessions) else { return };
    let (asks, done) = prefs::with_now(|p| (p.asks, p.done));
    for session in new {
        for (tab, pane) in session.panes() {
            let Some(agent) = &pane.agent else { continue };
            let before = old
                .iter()
                .filter(|s| s.source == session.source && s.id == session.id)
                .flat_map(Session::panes)
                .find(|(t, p)| t.id == tab.id && p.id == pane.id)
                .and_then(|(_, p)| p.agent.as_ref())
                .map(|a| a.state);
            let what = match agent.state {
                AgentState::Blocked if asks && before != Some(AgentState::Blocked) => "store.asks",
                AgentState::Done if done && before == Some(AgentState::Working) => "store.done",
                _ => continue,
            };
            let at = PaneRef {
                source: session.source,
                session: session.id.clone(),
                tab: tab.id.clone(),
                pane: pane.id.clone(),
            };
            let here = |c: &String, a: &PaneRef| c.as_str() == id && a.session == at.session && a.tab == at.tab;
            let front = match store().with_untracked(|s| s.routes.last().map(|r| r.1.clone())) {
                Some(Route::Pane { computer, at }) => {
                    here(&computer, &at) || prefs::now().last.is_some_and(|(c, a)| here(&c, &a))
                }
                _ => false,
            };
            if !front {
                let name = if pane.title.is_empty() { agent.name.clone() } else { pane.title.clone() };
                let id = id.to_owned();
                offer(t!(what, name = name), "common.view", move || {
                    push(Route::Pane { computer: id.clone(), at: at.clone() });
                });
            }
        }
    }
}

/// What can be done about a notice.
#[derive(Clone)]
pub struct Act {
    pub label: &'static str,
    pub run: Rc<dyn Fn()>,
}

#[derive(Clone, Default)]
pub struct Notice {
    pub turn: u32,
    pub line: String,
    pub act: Option<Act>,
}

impl PartialEq for Notice {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

pub fn host(id: &str) -> Option<Host> {
    store().with_untracked(|s| s.computers.iter().find(|c| c.computer.id == id).map(|c| c.host.clone()))
}

pub fn live(id: &str) -> Option<Live> {
    store().with(|s| s.computers.iter().find(|c| c.computer.id == id).cloned())
}

pub fn routes() -> Vec<(u32, Route)> {
    store().with(|s| s.routes.clone())
}

/// The same, for whoever does not follow them.
pub fn routes_now() -> Vec<(u32, Route)> {
    store().with_untracked(|s| s.routes.clone())
}

pub fn push(route: Route) {
    let aside = untracked(crate::ui::sided);
    store().update(|s| {
        // A second tap before the page is in opens nothing more.
        if s.routes.last().is_none_or(|(_, last)| *last != route) {
            // Beside the list, one takes the place of the other.
            if aside {
                s.routes.clear();
            }
            s.next += 1;
            s.routes.push((s.next, route));
        }
    });
}

/// Opens a page that belongs to the one below it.
pub fn push_over(route: Route) {
    store().update(|s| {
        if s.routes.last().is_some_and(|(_, last)| *last != route) {
            s.next += 1;
            s.routes.push((s.next, route));
        }
    });
}

/// Closes a computer's screen, whatever is looked at there.
pub fn leave_desk(computer: &str) {
    store().update(|s| {
        let is_desk = |route: &Route| matches!(route, Route::Desk { computer: on } | Route::Look { computer: on } if on == computer);
        while s.routes.last().is_some_and(|(_, last)| is_desk(last)) {
            s.routes.pop();
        }
    });
}

pub fn pop() {
    store().update(|s| drop(s.routes.pop()));
}

pub fn truncate(depth: usize) {
    store().update(|s| s.routes.truncate(depth));
}

pub fn title(place: &Place) -> Option<String> {
    store().with(|s| s.titles.get(place).cloned())
}

pub fn set_title(place: &Place, title: &str) {
    let title: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
    if !title.is_empty() && untracked(|| self::title(place)).as_deref() != Some(&*title) {
        store().update(|s| drop(s.titles.insert(place.clone(), title)));
    }
}

/// Panes in which an agent was started from here. It has no conversation to
/// wait for, and may first ask something in the terminal.
static BEGUN: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

pub fn just_begun(at: &PaneRef) -> bool {
    BEGUN.lock().unwrap().contains(&at.pane)
}

pub fn prefers_terminal(at: &PaneRef) -> bool {
    store().with(|s| s.terminals.contains_key(&at.pane))
}

pub fn prefer_terminal(at: &PaneRef, on: bool) {
    store().update(|s| {
        if on {
            s.terminals.insert(at.pane.clone(), true);
        } else {
            s.terminals.remove(&at.pane);
        }
    });
}

fn file() -> Option<std::path::PathBuf> {
    nsh_core::data_dir().map(|dir| dir.join("computers.json"))
}

fn save() {
    let list: Vec<Computer> = store().with_untracked(|s| s.computers.iter().map(|c| c.computer.clone()).collect());
    let Some(file) = file() else { return };
    let written = serde_json::to_vec_pretty(&list).map_err(std::io::Error::from).and_then(|text| {
        // Whole or not at all: a phone may stop the app at any time.
        let part = file.with_extension("part");
        std::fs::create_dir_all(file.parent().expect("a file is in a folder"))?;
        std::fs::write(&part, text)?;
        std::fs::rename(&part, &file)
    });
    if let Err(error) = written {
        log::error!("computers were not saved: {error}");
    }
}

thread_local! {
    /// The whole app's owner. What follows a computer belongs to it: a task
    /// made under the form that added the computer would end with the form.
    static APP: Cell<Option<Owner>> = const { Cell::new(None) };
}

/// Runs for as long as the app, not as what asked for it is shown.
/// Makes what lives as long as the app.
pub fn rooted<T>(make: impl FnOnce() -> T) -> T {
    match APP.get() {
        Some(app) => app.run(make),
        None => make(),
    }
}

/// Runs what may block, away from the main thread.
pub async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    NETWORK.spawn_blocking(work).await.ok()
}

/// There may be a new way to those that were not found.
pub fn look_again() {
    let lost = store().with_untracked(|s| {
        s.computers.iter().filter(|c| c.state.phase != Phase::Online).map(|c| c.computer.id.clone()).collect::<Vec<_>>()
    });
    lost.iter().for_each(|id| retry(id));
}

pub fn owned(task: impl Future<Output = ()> + 'static) {
    match APP.get() {
        Some(app) => drop(app.run(|| spawn(task))),
        None => drop(spawn(task)),
    }
}

/// What this Mac was saved as when the app spoke Chinese only.
const MINE: &str = "\u{8fd9}\u{53f0} Mac";

fn this_mac() -> Computer {
    Computer {
        id: HERE.into(),
        name: String::new(),
        address: String::new(),
        port: 0,
        user: String::new(),
        trusted: None,
        icon: String::new(),
        peer: None,
    }
}

/// Connects to the saved computers. Call once, from the root.
pub fn start() {
    APP.set(Some(Owner::current()));
    stay_in_touch();
    #[cfg(debug_assertions)]
    if std::env::var_os("COMET_DEMO_PAIR").is_some() {
        return;
    }
    #[cfg(debug_assertions)]
    if let Ok(demo) = std::env::var("COMET_DEMO") {
        // `address port user keyfile`: a computer for trying things out,
        // neither saved nor asked about.
        let words: Vec<&str> = demo.split(' ').collect();
        if let [address, port, user, key] = words[..] {
            let computer = Computer {
                id: "demo".into(),
                name: "Mac Studio".into(),
                address: address.into(),
                port: port.parse().unwrap_or(22),
                user: user.into(),
                trusted: None,
                peer: None,
                icon: "studio".into(),
            };
            let key = std::fs::read_to_string(key).unwrap_or_default();
            if let Ok(how) = std::env::var("COMET_DEMO_REST") {
                // As saved ones are: there, and not connected.
                *DEMO_AUTH.lock().unwrap() = Some(Auth::Key(key));
                rest(computer.clone());
                if how == "one" {
                    return;
                }
                return rest(Computer { id: "demo-2".into(), name: "MacBook Air".into(), icon: String::new(), ..computer });
            }
            if std::env::var_os("COMET_DEMO_HERE").is_some() {
                connect(Computer { id: HERE.into(), name: String::new(), icon: String::new(), ..computer.clone() }, Some(Auth::Key(key.clone())));
            }
            connect(computer, Some(Auth::Key(key)));
        }
        return;
    }
    let saved = file().and_then(|file| std::fs::read(file).ok());
    let mut saved: Vec<Computer> = saved.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    // This Mac comes first. Only its name and its picture are kept.
    let own = saved.iter().position(|c| is_here(&c.id)).map(|at| saved.remove(at));
    if DOOR.get().is_some() {
        rest(own.unwrap_or_else(this_mac));
    }
    saved.into_iter().for_each(rest);
}

/// Back in front, awake, or on another network: the connections are looked at
/// now. Each would find out by itself, but only after seconds.
fn stay_in_touch() {
    let seen = stored(None);
    effect(move || {
        let now = (nsh_core::element::network().kind, wake_count(), lifecycle() == Lifecycle::Background);
        let before = seen.with(|s| s.replace(now));
        if before.is_none_or(|before| before == now) || now.0 == NetworkKind::None || now.2 {
            return;
        }
        spawn(async {
            let on = store().with_untracked(|s| s.computers.iter().map(|c| (c.computer.id.clone(), c.state.phase.clone())).collect::<Vec<_>>());
            for (id, phase) in on {
                match phase {
                    // Nothing was wrong with it but the way.
                    Phase::Failed(Fault::Unreachable(_) | Fault::Lost) | Phase::Online | Phase::Reconnecting(_) | Phase::Connecting => retry(&id),
                    Phase::Failed(_) | Phase::Confirm { .. } | Phase::Off => {}
                }
            }
        });
    });
}

#[cfg(debug_assertions)]
static DEMO_AUTH: std::sync::Mutex<Option<Auth>> = std::sync::Mutex::new(None);

fn secret_of(id: &str) -> Option<Auth> {
    #[cfg(debug_assertions)]
    if let Some(auth) = DEMO_AUTH.lock().unwrap().clone() {
        return Some(auth);
    }
    crate::keychain::read(id)
}

/// Puts a computer in the list. It is connected to when the person chooses
/// it, and stays so from then on.
fn rest(computer: Computer) {
    let host = Host::off();
    let state = host.state().borrow().clone();
    store().update(|s| s.computers.push(Live { computer, host, state }));
}

/// Puts the page of a computer in front.
fn turn_to(id: &str) {
    prefs::change(|p| p.page = Some(id.to_owned()));
}

/// Connects to a computer the person chose. `false`: its password is not
/// there any more.
pub fn join(id: &str) -> bool {
    turn_to(id);
    again(id);
    let on = live_now(id).is_some_and(|l| l.state.phase != Phase::Off);
    if on {
        let id = id.to_owned();
        owned(async move { crate::pane::resume(&id).await });
    }
    on
}

/// Adds a computer, or changes the one with its id. Without `auth` the saved
/// secret stays.
pub fn put(computer: Computer, auth: Option<Auth>) -> Result<(), String> {
    let auth = match auth {
        Some(auth) => {
            crate::keychain::write(&computer.id, &auth)?;
            auth
        }
        None => crate::keychain::read(&computer.id).ok_or_else(|| t!("store.no_password"))?,
    };
    let id = computer.id.clone();
    connect(computer, Some(auth));
    turn_to(&id);
    save();
    Ok(())
}

/// Gets to know the computer whose code was scanned. Gives its id, and
/// whether it is a new one.
pub fn pair(invite: Invite) -> Result<(String, bool), String> {
    if OWN.with(|o| o.borrow().as_ref() == Some(&invite.peer.key)) {
        return Err(t!("store.own_link"));
    }
    let known = store().with_untracked(|s| {
        s.computers.iter().find(|c| c.computer.peer.as_ref().is_some_and(|p| p.key == invite.peer.key)).map(|c| c.computer.clone())
    });
    let (peer, new) = (Some(invite.peer), known.is_none());
    let computer = match known {
        Some(old) => Computer { peer, ..old },
        None => Computer {
            id: format!("{:x}", std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos()),
            name: invite.name,
            address: String::new(),
            port: 0,
            user: String::new(),
            trusted: None,
            icon: String::new(),
            peer,
        },
    };
    let id = computer.id.clone();
    identity().map_err(|why| t!("common.keychain_full", why = why))?;
    link(computer, None, Some(invite.secret));
    turn_to(&id);
    save();
    Ok((id, new))
}

fn identity() -> Result<Identity, String> {
    #[cfg(debug_assertions)]
    if std::env::var_os("COMET_DEMO_PAIR").is_some() {
        // Trying things out leaves nothing in the keychain.
        thread_local!(static ONE: Identity = Identity::new());
        return Ok(ONE.with(Identity::clone));
    }
    crate::keychain::identity()
}

/// Changes how a computer is shown.
pub fn dress(id: &str, name: String, icon: String) {
    store().update(|s| {
        if let Some(live) = s.computers.iter_mut().find(|c| c.computer.id == id) {
            live.computer.name = name;
            live.computer.icon = icon;
        }
    });
    save();
}

/// Connects anew, whatever the connection's state.
pub fn again(id: &str) {
    let Some(computer) = computer(id) else { return };
    let auth = secret_of(id);
    if auth.is_some() || computer.peer.is_some() || is_here(id) {
        connect(computer, auth);
    }
}

pub fn remove(id: &str) {
    store().update(|s| s.computers.retain(|c| c.computer.id != id));
    crate::keychain::remove(id);
    crate::desk::forget(id);
    prefs::change(|p| {
        p.met.remove(id);
    });
    save();
}

/// Connects again after a failure that ended the tries.
pub fn retry(id: &str) {
    let Some(live) = store().with_untracked(|s| s.computers.iter().find(|c| c.computer.id == id).cloned()) else {
        return;
    };
    if matches!(live.state.phase, Phase::Failed(_)) {
        again(id);
    } else {
        live.host.check();
    }
}

fn connect(computer: Computer, auth: Option<Auth>) {
    link(computer, auth, None);
}

/// `secret` is from the code of a computer that does not know this phone.
fn link(computer: Computer, auth: Option<Auth>, secret: Option<String>) {
    let door = DOOR.get().filter(|_| is_here(&computer.id));
    let way: Way = match (computer.peer.clone(), auth) {
        _ if let Some(door) = door => door.clone().into(),
        (Some(peer), _) => match identity() {
            Ok(identity) => Paired { peer, identity, device: device(), secret }.into(),
            Err(why) => return log::error!("no key to show to paired computers: {why}"),
        },
        (None, Some(auth)) => Target {
            address: computer.address.clone(),
            port: computer.port,
            user: computer.user.clone(),
            auth,
            trusted: computer.trusted.clone(),
        }
        .into(),
        (None, None) => return,
    };
    let host = {
        let _on = NETWORK.enter();
        Host::connect(way)
    };
    let id = computer.id.clone();
    let mut states = host.state();
    let live = Live { computer, host, state: HostState::default() };
    store().update(|s| match s.computers.iter_mut().find(|c| c.computer.id == id) {
        Some(old) => *old = live,
        None => s.computers.push(live),
    });
    let task = async move {
        while states.changed().await.is_ok() {
            let mut state = states.borrow_and_update().clone();
            let trusted = state.fingerprint.clone().filter(|_| state.phase == Phase::Online);
            let met = state.peer.clone();
            let mut learned = false;
            let mut before = None;
            let now = state.clone();
            store().update(|s| {
                trim(&mut state, s.gone.get(&id).map(Vec::as_slice).unwrap_or_default());
                if let Some(live) = s.computers.iter_mut().find(|c| c.computer.id == id) {
                    learned = trusted.is_some() && live.computer.trusted != trusted;
                    if learned {
                        live.computer.trusted = trusted;
                    }
                    if met.is_some() && live.computer.peer != met {
                        live.computer.peer = met;
                        learned = true;
                    }
                    before = Some(std::mem::replace(&mut live.state, state));
                }
            });
            if let Some(before) = before {
                tell(&id, &before, &now);
                // As it comes, and as it goes: that is when it was last there.
                if (before.phase == Phase::Online) != (now.phase == Phase::Online) {
                    prefs::change(|p| {
                        p.met.insert(id.clone(), prefs::clock());
                    });
                }
                if let (Phase::Online, Some(sessions)) = (&now.phase, &now.sessions) {
                    look_over(&id, sessions, before.phase != Phase::Online || before.sessions.is_none());
                    let far = now.offer.route == comet_core::Route::Relay;
                    crate::room::read_ahead(&id, is_paired(&id), far, sessions);
                }
            }
            if learned && id != "demo" {
                save();
            }
        }
    };
    owned(task);
}

/// What an artifact page needs, kept while the page is.
#[derive(Clone)]
pub enum Shown {
    Loading,
    Failed(SharedString),
    Address(String, Option<Arc<comet_core::host::Forward>>),
    Bytes(Arc<Vec<u8>>),
}

pub fn host_is_online(id: &str) -> bool {
    live_now(id).is_some_and(|l| l.state.phase == comet_core::host::Phase::Online)
}

#[cfg(test)]
mod tests {
    use comet_core::{Pane, Session, Tab};

    use super::*;

    #[test]
    fn what_is_closed_is_not_listed() {
        let pane = |id: &str| Pane { id: id.into(), rect: [0.0, 0.0, 1.0, 1.0], title: String::new(), command: String::new(), cwd: String::new(), agent: None };
        let tab = |id: &str, panes: &[&str]| Tab { id: id.into(), title: String::new(), named: false, panes: panes.iter().map(|p| pane(p)).collect(), focused: String::new() };
        let session = |id: &str, tabs: Vec<Tab>| Session { id: id.into(), source: Source::Tmux, name: id.into(), tabs, active_tab: String::new() };
        let mut state = HostState {
            sessions: Some(vec![session("a", vec![tab("1", &["p", "q"]), tab("2", &["r"])]), session("b", vec![tab("1", &["p"])])]),
            ..Default::default()
        };
        let gone = |session: &str, tab: &str, pane: &str, whole| Gone {
            turn: 1,
            at: PaneRef { source: Source::Tmux, session: session.into(), tab: tab.into(), pane: pane.into() },
            whole,
        };
        trim(&mut state, &[gone("a", "1", "q", false), gone("a", "2", "r", true), gone("b", "1", "p", true)]);
        let left = state.sessions.unwrap();
        assert_eq!(left.len(), 1, "a session without tabs is gone too");
        assert_eq!(left[0].tabs.len(), 1);
        assert_eq!(left[0].tabs[0].panes.iter().map(|p| &*p.id).collect::<Vec<_>>(), ["p"]);
    }

    #[test]
    fn an_end_is_news_until_it_was_looked_at() {
        let with = |state, stamp: &str| {
            let agent = comet_core::Agent { name: "Claude Code".into(), state, message: None, stamp: stamp.into() };
            let pane = Pane { id: "p".into(), rect: [0.0, 0.0, 1.0, 1.0], title: String::new(), command: String::new(), cwd: String::new(), agent: Some(agent) };
            let tab = Tab { id: "1".into(), title: String::new(), named: false, panes: vec![pane], focused: String::new() };
            [Session { id: "a".into(), source: Source::Rex, name: "a".into(), tabs: vec![tab], active_tab: String::new() }]
        };
        let key = tab_key("m", Source::Rex, "a", "1");
        let mut seen = BTreeMap::from([("other/Rex/a/1".to_owned(), String::new())]);
        let mut hear = |state, stamp, front: bool, first| {
            looked_at(&mut seen, "m", &with(state, stamp), front.then_some(key.as_str()), first);
            seen.contains_key(&key)
        };
        assert!(!hear(AgentState::Done, "1", false, true));
        assert!(hear(AgentState::Done, "1", true, false));
        // The same end, told once more after it was left.
        assert!(hear(AgentState::Done, "2", false, false));
        assert!(hear(AgentState::Done, "2", false, true));
        // It worked again, seen or not while the phone was away.
        assert!(!hear(AgentState::Done, "3", false, true));
        assert!(hear(AgentState::Done, "3", true, false));
        assert!(!hear(AgentState::Working, "4", false, false));
        assert!(!hear(AgentState::Done, "5", false, false));
        assert!(seen.contains_key("other/Rex/a/1"), "other computers are left alone");
    }

    #[test]
    fn this_mac_is_called_so_until_it_has_a_name() {
        let shown = |name: &str| {
            let mut state = HostState::default();
            state.offer.hostname = "studio.local".into();
            Live { computer: Computer { name: name.into(), ..this_mac() }, host: Host::off(), state }.shown_name()
        };
        assert_eq!([shown(""), shown("这台 Mac"), shown("Studio")], ["这台 Mac", "这台 Mac", "Studio"]);
        crate::words::tests::speaking("en", || assert_eq!([shown(""), shown("这台 Mac")], ["This Mac", "This Mac"]));
    }
}
