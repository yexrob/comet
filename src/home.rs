//! The list of computers and what runs on them.

use std::rc::Rc;

use comet_core::{
    AgentState, PaneRef, Session, Source, Tab,
    host::Phase,
    model,
};
use nsh_base::{MenuButtonItem, context_menu, input, nav_page};
use nsh_core::{
    GlassEffect, ScrollbarSetting,
    element::{AdaptiveColor, ElementRef, NavPage, Owner, ScrollEvent},
    platform::{CellularData, NetworkKind},
    prelude::*,
};

use crate::{
    card::{self, Card},
    naming::{self, Naming},
    palette,
    prefs, settings,
    store::{self, Live, Route},
    ui::*,
    words::{count, t},
};

/// A tab as a row of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    key: String,
    at: PaneRef,
    computer: String,
    session: String,
    pub title: String,
    /// After a shell's name.
    pub path: String,
    face: Face,
    state: Option<AgentState>,
    /// What the agent says it does.
    message: Option<String>,
    /// It is about one agent of a tab that has more panes.
    alone: bool,
    /// A person gave it its title.
    named: bool,
}

/// A titled card of rows.
#[derive(Debug, Clone, PartialEq)]
struct Section {
    key: String,
    name: String,
    source: Option<Source>,
    /// The session's id, where tabs can be added.
    session: String,
    computer: String,
    rows: Vec<Row>,
}

fn sections(live: &Live, asked: &str, only: Option<Source>) -> Vec<Section> {
    let asked = asked.trim().to_lowercase();
    let home = live.state.offer.home.as_str();
    let whose = live.computer.shown_name();
    let all = live.state.sessions.iter().flatten().filter(|s| only.is_none_or(|o| o == s.source));
    all.filter_map(|session| {
        let key = format!("{}/{}/{}", live.computer.id, session.source.name(), session.id);
        let rows: Vec<Row> = session
            .tabs
            .iter()
            .map(|tab| row_of(live, home, session, tab))
            .filter(|r| {
                asked.is_empty()
                    || [&r.title, &r.path, &session.name, &whose]
                        .iter()
                        .any(|word| word.to_lowercase().contains(&asked))
            })
            .collect();
        (!rows.is_empty()).then(|| Section {
            key,
            name: session.name.clone(),
            source: Some(session.source),
            session: session.id.clone(),
            computer: live.computer.id.clone(),
            rows,
        })
    })
    .collect()
}

pub fn row_of(live: &Live, home: &str, session: &Session, tab: &Tab) -> Row {
    let pane = tab.panes.iter().find(|p| p.id == tab.focused).or(tab.panes.first());
    // An agent in any pane is what the tab is about.
    let agent = tab.panes.iter().filter_map(|p| p.agent.as_ref()).min_by_key(|a| a.state);
    let cwd = pane.map(|p| p.cwd.as_str()).unwrap_or_default();
    let path = match cwd.strip_prefix(home) {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => cwd.to_owned(),
    };
    let title = tab.called().to_owned();
    let state = agent.map(|a| a.state);
    Row {
        key: store::tab_key(&live.computer.id, session.source, &session.id, &tab.id),
        at: PaneRef {
            source: session.source,
            session: session.id.clone(),
            tab: tab.id.clone(),
            pane: pane.map(|p| p.id.clone()).unwrap_or_default(),
        },
        computer: live.computer.id.clone(),
        session: session.name.clone(),
        path: if agent.is_some() || path == title { String::new() } else { path },
        title,
        face: Face {
            glyph: Glyph::of(agent.map(|a| a.name.as_str())),
            many: tab.panes.len() > 1,
            fresh: state == Some(AgentState::Blocked) || store::is_news(&live.computer.id, session, tab),
        },
        state,
        message: agent.and_then(|a| a.message.clone()).filter(|m| !m.trim().is_empty()),
        alone: false,
        named: tab.named,
    }
}

/// Each agent of a computer: a tab may have several, side by side.
fn agents(live: &Live, asked: &str, only: Option<Source>) -> Vec<Row> {
    let asked = asked.trim().to_lowercase();
    let home = live.state.offer.home.as_str();
    let whose = live.computer.shown_name();
    let mut rows = Vec::new();
    for session in live.state.sessions.iter().flatten().filter(|s| only.is_none_or(|o| o == s.source)) {
        for tab in &session.tabs {
            for pane in tab.panes.iter().filter(|p| p.agent.is_some()) {
                // The name of the tab is not that of one of several.
                let named = tab.named && tab.panes.len() == 1;
                let one = Tab { panes: vec![pane.clone()], focused: pane.id.clone(), named, ..tab.clone() };
                let mut row = row_of(live, home, session, &one);
                row.key = format!("{}/{}", row.key, pane.id);
                row.alone = tab.panes.len() > 1;
                row.face.many = row.alone;
                // Its conversation may know that it works before the source does.
                if row.state == Some(AgentState::Idle) && crate::room::doing(&row.computer, &row.at, row.alone).is_some() {
                    row.state = Some(AgentState::Working);
                }
                let words = [&row.title, &row.session, &whose];
                if asked.is_empty() || words.iter().any(|w| w.to_lowercase().contains(&asked)) {
                    rows.push(row);
                }
            }
        }
    }
    rows
}

/// The list by what the agents need, whichever computer they are on.
fn activity(asked: &str, only: Option<Source>) -> Vec<Section> {
    let rows: Vec<Row> = {
        let all = store::computers();
        let several = all.len() > 1;
        let of = |live: &Live| {
            let (name, mut rows) = (live.shown_name(), agents(live, asked, only));
            if several {
                rows.iter_mut().for_each(|r| r.session = format!("{name} · {}", r.session));
            }
            rows
        };
        all.iter().flat_map(of).collect()
    };
    [
        ("home.needs_you", vec![AgentState::Blocked, AgentState::Error]),
        ("common.running", vec![AgentState::Working]),
        ("home.done", vec![AgentState::Done]),
        ("home.idle", vec![AgentState::Idle]),
    ]
    .into_iter()
    .filter_map(|(name, states)| {
        let rows: Vec<Row> = rows.iter().filter(|r| r.state.is_some_and(|s| states.contains(&s))).cloned().collect();
        (!rows.is_empty()).then(|| Section {
            key: format!("agents/{name}"),
            name: t!(name),
            source: None,
            session: String::new(),
            computer: String::new(),
            rows,
        })
    })
    .collect()
}

pub fn home() -> NavPage {
    let card = global::<Option<Card>>();
    let setting = signal(false);
    // Whether the list is by what the agents need.
    let by_need = signal(false);
    let asked = signal(String::new());
    let shade = animated_value(1.0);
    let turn = {
        move || {
            buzz();
            spawn(async move {
                shade.timing(0.0, 130.0, Easing::EaseIn).await;
                by_need.set(!by_need.get_untracked());
                shade.timing(1.0, 200.0, Easing::EaseOut);
            });
        }
    };
    let some = computed(|| !store::computers().is_empty());
    let searches = computed(move || !asked.with(|a| a.trim().is_empty()));
    // The phone's own camera opens the app with what it read.
    if !on_mac() {
        spawn(async move {
            loop {
                crate::opened(&next_url_scheme_open().await);
            }
        });
    }
    effect(move || {
        let asked = global::<Asked>();
        if let Some(invite) = asked.with(|a| a.0.clone()) {
            spawn(async move {
                asked.set(Asked(None));
                store::truncate(0);
                setting.set(false);
                card.set(Some(Card::Pair(invite)));
            });
        }
    });
    let page = signal(None);
    let palette = palette::Palette::new();
    let commands = palette::Home { card, setting, page, needs: Rc::new(turn.clone()) };
    nav_page().header_visible(false).child(
        view()
            .flex_1()
            .bg(GROUND)
            .child(palette::hint(palette))
            .child(stage().child(dynamic(move || {
                let needy = by_need.get();
                if !needy && !searches.get() {
                    return pages(card, palette, shade).into_element();
                }
                // What is on all computers, one under the other.
                rolling(palette, view().px(px(16.0)).bind_opacity(&shade).child(if needy {
                    needs(asked).into_element()
                } else {
                    each(store::ids, |id: &String| id.clone(), move |id, _| computer(id.get_untracked(), card, asked)).into_element()
                }))
                .into_element()
            })))
            .child(when(move || !some.get() && !sided(), move || stage().child(empty(card))))
            .child(when(move || some.get(), || dissolve(if on_mac() { 104.0 } else { 146.0 })))
            .child(when(move || some.get(), move || bar_of(card, setting, by_need, asked, turn.clone(), palette)))
            .child(card::sheet_of(card))
            .child(naming::sheet_of())
            .child(settings::sheet_of(setting, page, card))
            .child(palette::over(palette, commands)),
    )
}

/// The row that is pushed aside, for what can be done with it: one at a time.
#[derive(Clone, Default, PartialEq)]
struct Aside(Option<String>);

/// How far a row goes, and its two buttons.
const ASIDE: f32 = 132.0;
const DEED: f32 = 46.0;

/// The computer a link asks to pair with.
#[derive(Clone, Default)]
pub struct Asked(pub Option<comet_link::invite::Invite>);

/// A list that goes up and down, and that shows the palette when pulled.
fn rolling(palette: palette::Palette, inside: View) -> impl IntoElement {
    let (list, aside) = (element_ref(), global::<Aside>());
    let own = list.clone();
    scroll()
        .element_ref(&list)
        .flex_1()
        .on_scroll(move |e: &ScrollEvent| palette.scrolled(e, &own))
        .on_scroll_drag_start(move |_: &Point<Points>| {
            palette.hold();
            aside.set(Aside(None));
        })
        .on_scroll_drag_end(move |_: &Point<Points>| palette.let_go())
        .keyboard_dismiss_mode(KeyboardDismissMode::OnDrag)
        .child(view().pt(move || px(list_edge())).pb(px(134.0)).child(view().h(px(4.0))).child(inside))
}

/// Which computer is in front: its place in the list.
fn front() -> usize {
    let page = prefs::with(|p| p.page.clone());
    store::ids().iter().position(|id| Some(id) == page.as_ref()).unwrap_or(0)
}

/// How wide the list is.
fn breadth() -> f32 {
    if sided() { LEAD } else { room() }
}

/// Each computer has a page of its own; a swipe goes to the next.
fn pages(card: Signal<Option<Card>>, palette: palette::Palette, shade: AnimatedValue) -> impl IntoElement {
    let track = element_ref();
    let (at, wide) = (computed(front), computed(breadth));
    // Where the pages are, and the one they are on their way to by themselves.
    let (x, aim) = (stored(0.0_f32), stored(None::<usize>));
    let begun = stored(false);
    effect({
        let track = track.clone();
        move || {
            let (at, wide) = (at.get(), wide.get());
            let first = !begun.with(|b| std::mem::replace(b, true));
            let slides = !first && !reduce_motion();
            // The finger brought it here. At first it may still lie where the
            // pages were left when they last were shown.
            if !first && aim.get().is_none() && (x.get() / wide).round() as usize == at {
                return;
            }
            aim.with(|a| *a = Some(at));
            let track = track.clone();
            spawn(async move {
                let from = x.get();
                track.scroll_to_offset(px(at as f32 * wide), slides);
                // A page that is only just there may not be reached yet.
                timer(std::time::Duration::from_millis(120)).await;
                if aim.get() == Some(at) && x.get() == from {
                    track.scroll_to_offset(px(at as f32 * wide), false);
                }
                timer(std::time::Duration::from_millis(480)).await;
                aim.with(|a| {
                    if *a == Some(at) {
                        *a = None;
                    }
                });
            });
        }
    });
    let aside = global::<Aside>();
    scroll()
        .element_ref(&track)
        .horizontal()
        .paging(true)
        .scrollbar(ScrollbarSetting::Hidden)
        .scrollable(move || store::ids().len() > 1)
        .flex_1()
        .bind_opacity(&shade)
        .on_scroll_drag_start(move |_: &Point<Points>| {
            aim.with(|a| *a = None);
            aside.set(Aside(None));
        })
        .on_scroll(move |e: &ScrollEvent| {
            x.with(|x| *x = e.offset.x.0);
            let now = (e.offset.x.0 / untracked(breadth)).round().max(0.0) as usize;
            match aim.get() {
                Some(to) if to != now => return,
                _ => aim.with(|a| *a = None),
            }
            if now != at.get_untracked() {
                let id = untracked(store::ids).get(now).cloned();
                if id.is_some() {
                    buzz();
                    prefs::change(|p| p.page = id);
                }
            }
        })
        .child(view().flex_row().h_full().child(each(
            store::ids,
            |id: &String| id.clone(),
            move |id, _| {
                let id = id.get_untracked();
                view().w(move || px(wide.get())).h_full().child(rolling(palette, view().px(px(16.0)).child(page_of(id, card))))
            },
        )))
}

/// What a computer has, or what stands in the way of that.
fn page_of(id: String, card: Signal<Option<Card>>) -> impl IntoElement {
    let of = id.clone();
    let live = computed(move || store::live(&of));
    let bare = computed(move || live.with(|l| l.as_ref().is_some_and(|l| l.state.sessions.is_none())));
    let nothing = signal(String::new());
    when(move || bare.get(), {
        let id = id.clone();
        move || {
            view()
                // In the middle between the top and the bar.
                .min_h(move || px((win().height.0 - list_edge() - 138.0).max(260.0)))
                .justify_center()
                .child(alone(id.clone(), live, card))
                .child(view().absolute().top_0().right_0().child(host_menu(id.clone(), live, card)))
        }
    })
    .otherwise(move || {
        let enter = motion().entering(MotionPreset::FadeInUp);
        view().bind_motion(&enter).child(computer(id.clone(), card, nothing))
    })
}

pub fn empty(card: Signal<Option<Card>>) -> impl IntoElement {
    view()
        .items_center()
        .gap_2()
        .pt(move || px(if sided() { 0.0 } else if flat() { 40.0 } else { 210.0 }))
        .px(px(24.0))
        .child(icon(LAPTOP, 56.0, INK3))
        .child(text(|| t!("home.empty")).text_size(px(20.0)).font_weight(FontWeight::SEMIBOLD))
        .child(
            text(|| t!("home.empty.hint"))
                .text_center()
                .text_size(px(17.0))
                .line_height(px(24.0))
                .text_color(INK2),
        )
        .child(main_button("common.add_computer", || true, move || card.set(Some(Card::New))).mt(px(18.0)))
}

fn none(title: &'static str, hint: &'static str) -> impl IntoElement {
    view()
        .items_center()
        .gap(px(6.0))
        .pt(px(90.0))
        .px(px(24.0))
        .child(text(move || t!(title)).text_center().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD))
        .child(text(move || t!(hint)).text_center().text_size(px(16.0)).line_height(px(24.0)).text_color(INK2))
}

fn needs(asked: Signal<String>) -> impl IntoElement {
    let all = computed(move || activity(&asked.get(), prefs::with(|p| p.only)));
    view()
        .child(each(move || all.get(), |s: &Section| s.key.clone(), |s, _| section(s, true)))
        .child(when(
            move || all.with(Vec::is_empty),
            || match store::computers().iter().all(|c| c.state.phase == Phase::Off) {
                true => none("common.none_connected", "home.none_connected.hint"),
                false => none("home.no_agents", "home.no_agents.hint"),
            },
        ))
}

/// How packets reach the computer, and how long they take.
pub fn route(live: &Live) -> String {
    if live.state.phase != Phase::Online || store::is_here(&live.computer.id) {
        return String::new();
    }
    let way = match live.state.offer.route {
        model::Route::Lan => t!("home.route.lan"),
        model::Route::Direct => t!("home.route.direct"),
        model::Route::Relay => t!("home.route.relay"),
        model::Route::Unknown => String::new(),
    };
    let time = live.state.latency.map(|t| format!("{} ms", t.as_millis().max(1)));
    match (way.as_str(), time) {
        ("", None) => String::new(),
        ("", Some(time)) => time,
        (way, None) => way.to_owned(),
        (way, Some(time)) => format!("{way} · {time}"),
    }
}

/// One line about a connection, when it needs one.
pub fn status(live: &Live) -> Option<String> {
    let state = &live.state;
    match &state.phase {
        Phase::Connecting => Some(t!("home.connecting")),
        Phase::Confirm { .. } => Some(t!("home.first_time")),
        Phase::Reconnecting(fault) => Some(t!("home.again", why = why(fault))),
        Phase::Failed(fault) => Some(why(fault)),
        Phase::Online if live.sources().is_empty() => Some(t!("home.no_source")),
        Phase::Online if state.sessions.as_ref().is_some_and(Vec::is_empty) => Some(t!("home.no_sessions")),
        Phase::Online | Phase::Off => None,
    }
}

/// Connects to a computer that was chosen, or asks for what is missing.
pub fn join(id: &str, card: Signal<Option<Card>>) {
    buzz();
    if !store::join(id) {
        card.set(store::computer(id).map(Card::Edit));
    }
}

/// Whether the phone keeps Comet from the only network there is. Where the
/// system asks for this, Comet may have been given Wi-Fi alone.
fn is_barred() -> bool {
    let now = network();
    now.cellular_data == CellularData::Restricted && !matches!(now.kind, NetworkKind::Wifi | NetworkKind::Wired)
}

pub fn why(fault: &comet_core::Fault) -> String {
    use comet_core::Fault::*;
    match fault {
        Unreachable(_) | Lost if is_barred() => t!("home.why.barred"),
        Unreachable(_) => t!("home.why.unreachable"),
        AuthRefused => t!("home.why.refused"),
        BadKey(_) => t!("home.why.bad_key"),
        HostKeyChanged(_) => t!("home.why.changed"),
        HostKeyRejected => t!("home.why.untrusted"),
        Unpaired => t!("home.why.unpaired"),
        Paused => t!("common.paused"),
        Lost => t!("home.why.lost"),
        Remote(text) => text.clone(),
    }
}

/// What to do about it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Help {
    Join,
    Check,
    Edit,
    Scan,
    Retry,
    /// The phone's own settings.
    Allow,
}

impl Help {
    fn word(self) -> &'static str {
        match self {
            Self::Join => "common.connect",
            Self::Check => "home.help.check",
            Self::Edit => "home.help.edit",
            Self::Scan => "common.pair",
            Self::Retry => "common.try_again",
            Self::Allow => "home.help.allow",
        }
    }

    fn act(self, id: &str, card: Signal<Option<Card>>) {
        match self {
            Self::Join => join(id, card),
            Self::Check => card.set(Some(Card::Link(id.to_owned()))),
            Self::Scan => card.set(Some(Card::New)),
            Self::Edit => card.set(store::computer(id).map(Card::Edit)),
            Self::Retry => store::retry(id),
            Self::Allow => drop(nsh_core::mobile::open_app_settings()),
        }
    }
}

fn help(phase: &Phase) -> Option<Help> {
    use comet_core::Fault::{AuthRefused, BadKey, Lost, Unpaired, Unreachable};
    match phase {
        Phase::Failed(Unreachable(_) | Lost) | Phase::Reconnecting(_) if is_barred() => Some(Help::Allow),
        Phase::Off => Some(Help::Join),
        Phase::Confirm { .. } => Some(Help::Check),
        // The same details fail again; others may not.
        Phase::Failed(AuthRefused | BadKey(_)) => Some(Help::Edit),
        Phase::Failed(Unpaired) => Some(Help::Scan),
        Phase::Failed(_) | Phase::Reconnecting(_) => Some(Help::Retry),
        _ => None,
    }
}

fn computer(id: String, card: Signal<Option<Card>>, asked: Signal<String>) -> impl IntoElement {
    let live = {
        let id = id.clone();
        computed(move || store::live(&id))
    };
    let of = move |f: fn(&Live) -> String| computed(move || live.with(|l| l.as_ref().map(f).unwrap_or_default()));
    let (name, way) = (of(|l| l.shown_name()), of(route));
    let face = computed(move || live.with(|l| l.as_ref().map(|l| l.computer.icon()).unwrap_or_default()));
    let line = computed(move || live.with(|l| l.as_ref().and_then(status)));
    let going = computed(move || {
        live.with(|l| l.as_ref().is_some_and(|l| matches!(l.state.phase, Phase::Connecting | Phase::Reconnecting(_))))
    });
    let act = computed(move || live.with(|l| l.as_ref().and_then(|l| help(&l.state.phase))));
    let shown = computed(move || {
        let (word, only) = (asked.get(), prefs::with(|p| p.only));
        live.with(|l| l.as_ref().map(|l| sections(l, &word, only)).unwrap_or_default())
    });
    // Its screen is what is open beside the list.
    let screen = {
        let id = id.clone();
        computed(move || {
            let open = store::routes().pop();
            sided() && matches!(open, Some((_, Route::Desk { computer } | Route::Look { computer })) if computer == id)
        })
    };
    // While searching, a computer without a match is not in the way.
    let away = computed(move || !asked.with(|a| a.trim().is_empty()) && shown.with(Vec::is_empty));
    when(move || !away.get(), move || {
        let id = id.clone();
        let helped = id.clone();
        view()
            .pb(px(22.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .h(px(44.0))
                    .pl(px(16.0))
                    .rounded(px(22.0))
                    .bg(move || if screen.get() { MINE } else { AdaptiveColor::new(rgba(0), rgba(0)) })
                    .child(dynamic(move || icon(card::picture(&face.get()), 25.0, INK2)))
                    .child(
                        text(move || name.get())
                            .ml(px(16.0))
                            .flex_1()
                            .number_of_lines(1)
                            .text_size(px(16.5))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(text(move || way.get()).ml(px(8.0)).text_size(px(12.5)).text_color(INK3).tabular_nums())
                    .child(host_menu(id, live, card)),
            )
            .child(dynamic(move || {
                let helped = helped.clone();
                line.get().map(|line| {
                    view()
                        .flex_row()
                        .items_center()
                        .min_h(px(44.0))
                        .pl(px(57.0))
                        .pr(px(6.0))
                        .child(going.get().then(|| view().mr(px(10.0)).child(comet(22.0, GROUND))))
                        .child(text(line).flex_1().text_color(INK2).text_size(px(15.0)))
                        .child(act.get().map(|act| {
                            small(act.word(), move || act.act(&helped, card))
                        }))
                })
            }))
            .child(each(move || shown.get(), |s: &Section| s.key.clone(), |s, _| section(s, false)))
    })
}

/// Whether there are computers, and nothing of any is there to show.
pub fn at_rest() -> bool {
    let all = store::computers();
    !all.is_empty() && all.iter().all(|l| l.state.sessions.is_none())
}

/// What is said of a computer that has nothing to show: what goes on, or
/// when it was last connected.
fn about(live: &Live) -> String {
    if let Some(line) = status(live) {
        return line;
    }
    if live.state.phase == Phase::Online {
        return t!("home.reading");
    }
    let of = &live.computer;
    match prefs::with(|p| p.met.get(&of.id).copied()) {
        Some(then) => t!("common.last_connected", ago = ago(prefs::clock().saturating_sub(then))),
        None if store::is_here(&of.id) => t!("home.here"),
        None if of.peer.is_some() => t!("home.paired"),
        None => format!("{}@{}", of.user, of.address),
    }
}

pub fn ago(seconds: u64) -> String {
    match seconds / 60 {
        0 => t!("common.just_now"),
        m @ 1..60 => t!("common.minutes_ago", n = m),
        m @ 60..1440 => t!("common.hours_ago", n = m / 60),
        m => count("common.days_ago", (m / 1440) as usize),
    }
}

/// The comet at rest. Only what is drawn takes room: x 44 to 92 and y 27 to
/// 69 of its 100.
fn still(size: f32) -> impl IntoElement {
    let face = size * 0.4;
    view().w(px(size * 0.48)).h(px(size * 0.42)).child(
        view()
            .absolute()
            .left(px(size * -0.44))
            .top(px(size * -0.27))
            .size(px(size))
            .child(image(COMET_TURN).size(px(size)).tint_color(BLUE))
            .child(
                image(COMET_FACE)
                    .absolute()
                    .left(px(size * 0.73 - face / 2.0))
                    .top(px((size - face) / 2.0))
                    .size(px(face))
                    .tint_color(GROUND),
            ),
    )
}

/// A computer that shows nothing yet: its name, how it is, and what to do
/// about it.
fn alone(id: String, live: Memo<Option<Live>>, card: Signal<Option<Card>>) -> impl IntoElement {
    let of = move |f: fn(&Live) -> String| computed(move || live.with(|l| l.as_ref().map(f).unwrap_or_default()));
    let (name, line) = (of(|l| l.shown_name()), of(about));
    let act = computed(move || live.with(|l| l.as_ref().and_then(|l| help(&l.state.phase))));
    when(move || act.with(Option::is_none), move || {
        on_the_way(
            move || match live.with(|l| l.as_ref().is_some_and(|l| l.state.phase == Phase::Online)) {
                true => t!("home.reading"),
                false => t!("common.connecting_to", name = name.get()),
            },
            || "common.slow",
            GROUND,
        )
    })
    .otherwise(move || {
        let id = id.clone();
        view()
            .items_center()
            .py(px(16.0))
            .child(when(|| !flat(), || still(150.0)))
            .child(
                text(move || name.get())
                    .mt(px(22.0))
                    .text_center()
                    .number_of_lines(2)
                    .text_size(px(24.0))
                    .line_height(px(30.0))
                    .font_weight(FontWeight::BOLD),
            )
            .child(text(move || line.get()).mt(px(6.0)).text_center().text_size(px(15.0)).line_height(px(21.0)).text_color(INK2))
            .child(dynamic(move || {
                let id = id.clone();
                act.get().map(|act| {
                    main_button(act.word(), || true, move || act.act(&id, card)).mt(px(28.0)).w(move || px((breadth() - 64.0).min(280.0)))
                })
            }))
            .child(another(card))
    })
}

fn another(card: Signal<Option<Card>>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(44.0))
        .px(px(14.0))
        .mt(px(14.0))
        .active(|s| s.opacity(0.45))
        .role(AccessibilityRole::Button)
        .label(|| t!("common.add_computer"))
        .on_press(move || card.set(Some(Card::New)))
        .child(icon(PLUS, 17.0, TINTED))
        .child(text(|| t!("common.add_computer")).text_size(px(16.0)).font_weight(FontWeight::MEDIUM).text_color(TINTED))
}

/// What can be done with a computer.
fn host_items(id: &str, live: Memo<Option<Live>>) -> Memo<Vec<MenuButtonItem>> {
    let mine = store::is_here(id);
    computed(move || {
        let off = live.with(|l| l.as_ref().is_some_and(|l| l.state.phase == Phase::Off));
        let from: Vec<Source> = live.with(|l| l.as_ref().map(Live::sources).unwrap_or_default());
        let add = |s: &Source, label: String| MenuButtonItem::new(format!("new:{}", s.name()), label).icon("plus.rectangle.on.rectangle");
        let new = match from.as_slice() {
            [] => MenuButtonItem::new("new", t!("common.new_session")).icon("plus.rectangle.on.rectangle").disabled(true),
            [one] => add(one, t!("common.new_session")),
            many => MenuButtonItem::submenu(t!("common.new_session"), many.iter().map(|s| MenuButtonItem::new(format!("new:{}", s.name()), s.name())))
                .icon("plus.rectangle.on.rectangle"),
        };
        vec![
            new,
            MenuButtonItem::section(
                "",
                // Its own screen is in front of the person already.
                (!mine).then(|| MenuButtonItem::new("desk", t!("common.remote_desktop")).icon("desktopcomputer")).into_iter().chain([
                    MenuButtonItem::new("edit", t!("common.edit_computer")).icon("pencil"),
                    MenuButtonItem::new("again", t!(if off { "common.connect" } else { "common.reconnect" })).icon("arrow.clockwise"),
                ]),
            ),
        ]
    })
}

fn host_chosen(what: &str, id: &str, live: Memo<Option<Live>>, card: Signal<Option<Card>>) {
    let off = || live.with_untracked(|l| l.as_ref().is_some_and(|l| l.state.phase == Phase::Off));
    match what {
        "edit" => card.set(store::computer(id).map(Card::Edit)),
        "desk" => {
            if off() {
                store::again(id);
            }
            store::push(store::Route::Desk { computer: id.to_owned() });
        }
        "again" if off() => join(id, card),
        "again" => store::again(id),
        other => {
            let from = live.with_untracked(|l| {
                l.as_ref()?.sources().into_iter().find(|s| other.strip_prefix("new:") == Some(s.name()))
            });
            if let Some(from) = from {
                store::new_session(id, from);
            }
        }
    }
}

fn host_menu(id: String, live: Memo<Option<Live>>, card: Signal<Option<Card>>) -> impl IntoElement {
    let items = host_items(&id, live);
    menu(22.0)
        .items(move || items.get())
        .accessibility_label(|| Some(t!("home.menu").into()))
        .on_select(move |what: &SharedString| host_chosen(what, &id, live, card))
        .child(quiet(DOTS, 19.0))
}

/// `label` is the key of its words.
pub fn small(label: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    view()
        .min_h(px(44.0))
        .px(px(10.0))
        .justify_center()
        .active(|s| s.opacity(0.45))
        .role(AccessibilityRole::Button)
        .on_press(press)
        .child(text(move || t!(label)).text_color(BLUE).text_size(px(15.0)).font_weight(FontWeight::MEDIUM))
}

fn section(of: ReadSignal<Section>, big: bool) -> impl IntoElement {
    let first = of.get_untracked();
    let key = first.key.clone();
    let shut = {
        let key = key.clone();
        computed(move || prefs::with(|p| p.shut.contains(&key)))
    };
    let body = element_ref();
    let fold = {
        let body = body.clone();
        move || {
            buzz();
            body.animate_layout(moves(0.42, 0.9));
            prefs::change(|p| {
                if !p.shut.remove(&key) {
                    p.shut.insert(key.clone());
                }
            });
        }
    };
    let add = first.source.map(|source| {
        let (computer, session, name) = (first.computer.clone(), first.session.clone(), first.name.clone());
        quiet(ADD, 17.0).role(AccessibilityRole::Button).label(move || t!("home.new_tab_in", name = name)).on_press(move || {
            store::new_tab(&computer, source, &session);
        })
    });
    view()
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(44.0))
                .pl(px(16.0))
                .child(
                    text(move || of.with(|s| s.name.clone()))
                        .number_of_lines(1)
                        .flex_shrink(1.0)
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(INK2),
                )
                .child(
                    // By need there is no source to tell, but how many there
                    // are, also when they are folded away.
                    text(move || match first.source {
                        Some(source) => source.name().to_owned(),
                        None => of.with(|s| s.rows.len().to_string()),
                    })
                        .flex_1()
                        .ml(px(6.0))
                        .text_size(px(13.0))
                        .text_color(INK3),
                )
                .child(add)
                .child(
                    quiet(DOWN, 15.0)
                        .role(AccessibilityRole::Button)
                        .label(move || t!(if shut.get() { "home.unfold" } else { "home.fold" }))
                        .on_press(fold)
                        .rotate(move || deg(if shut.get() { -90.0 } else { 0.0 }))
                        .transition_transform()
                        .duration(300.0)
                        .ease_out(),
                ),
        )
        .child(
            view()
                .element_ref(&body)
                .mb(px(6.0))
                .rounded(px(26.0))
                .overflow_hidden()
                .bg(CARD)
                .style_with(move |s| if shut.get() { s.h(px(0.0)).opacity(0.0) } else { s.opacity(1.0) })
                .transition_opacity()
                .duration(200.0)
                .child(each(
                    move || of.with(|s| s.rows.clone()),
                    |r: &Row| r.key.clone(),
                    move |row, at| line(row, at, big),
                )),
        )
}

fn line(row: ReadSignal<Row>, at: ReadSignal<usize>, big: bool) -> impl IntoElement {
    let at_ref = move || row.with_untracked(|r| (r.computer.clone(), r.at.clone()));
    let naming = global::<Option<Naming>>();
    let face = computed(move || row.with(|r| r.face));
    let now = computed(move || row.with(|r| crate::room::doing(&r.computer, &r.at, r.alone)));
    // It is what is open beside the list.
    let open = computed(move || {
        sided() && matches!(store::routes().last(), Some((_, Route::Pane { computer, at }))
            if row.with(|r| r.computer == *computer && r.at.pane == at.pane))
    });
    // A source may not know that it works; its conversation does.
    let state = computed(move || match row.with(|r| r.state) {
        Some(AgentState::Idle) if now.with(Option::is_some) => Some(AgentState::Working),
        state => state,
    });
    let path = computed(move || row.with(|r| r.path.clone()));
    // What it does now, from its conversation; else what the computer says.
    let message = computed(move || {
        let works = state.get() == Some(AgentState::Working);
        now.get().filter(|_| works).or_else(|| row.with(|r| r.message.clone()).filter(|_| works || big))
    });
    let title = text(move || row.with(|r| r.title.clone())).number_of_lines(1).text_size(px(16.0));
    let words = if big {
        view()
            .flex_1()
            .py(px(9.0))
            .child(title)
            .child(
                text(move || row.with(|r| r.session.clone()))
                    .number_of_lines(1)
                    .mt(px(1.0))
                    .text_size(px(13.0))
                    .text_color(INK2),
            )
            .child(dynamic(move || message.get().map(run)))
    } else {
        let name = view()
            .flex_row()
            .items_center()
            .child(title.flex_shrink(1.0))
            .child(dynamic(move || {
                let path = path.get();
                (!path.is_empty()).then(|| {
                    text(path)
                        .ml(px(5.0))
                        .flex_shrink(3.0)
                        .number_of_lines(1)
                        .text_size(px(16.0))
                        .text_color(INK3)
                })
            }));
        view().flex_1().py(px(11.0)).child(name).child(dynamic(move || {
            message.get().map(|line| text(line).mt(px(2.0)).number_of_lines(1).text_size(px(13.0)).text_color(INK2))
        }))
    };
    let key = row.with_untracked(|r| r.key.clone());
    let alone = row.with_untracked(|r| r.alone);
    let aside = global::<Aside>();
    let pulled = animated_value(0.0);
    // Several agents of a tab are closed each, but the tab has one name.
    let far = if alone { ASIDE - DEED - 16.0 } else { ASIDE };
    // Whether it is not where it belongs, also on its way.
    let out = signal(false);
    let turns = stored(0_u32);
    let to = {
        let (pulled, owner) = (pulled.clone(), Owner::current());
        move |open: bool, speed: f32| {
            pulled.spring(if open { -far } else { 0.0 }, Spring { velocity: Some(speed), ..spring(0.36, 0.86) });
            let mine = turns.with(|t| {
                *t += 1;
                *t
            });
            if !open {
                owner.run(|| spawn(async move {
                    timer(std::time::Duration::from_millis(420)).await;
                    // One that was taken up again has not arrived.
                    if turns.get() == mine {
                        out.set(false);
                    }
                }));
            }
        }
    };
    // Another one was pushed, or the list is scrolled.
    let mine = {
        let key = key.clone();
        computed(move || aside.with(|a| a.0.as_ref() == Some(&key)))
    };
    effect({
        let to = to.clone();
        move || {
            if !mine.get() && out.get_untracked() {
                to(false, 0.0);
            }
        }
    });
    let rename = move || {
        aside.set(Aside(None));
        naming.set(Some(row.with_untracked(|r| Naming {
            computer: r.computer.clone(),
            at: r.at.clone(),
            now: r.title.clone(),
            own: r.named,
        })));
    };
    let close = move || {
        aside.set(Aside(None));
        let (computer, at) = at_ref();
        if alone { store::close_pane(&computer, &at) } else { store::close_tab(&computer, &at) }
    };
    let content = view()
        .flex_row()
        .items_center()
        .min_h(px(52.0))
        .pl(px(18.0))
        .pr(px(14.0))
        .bg(move || if open.get() { MINE } else { CARD })
        .role(AccessibilityRole::Button)
        .active(|s| s.bg(PRESSED))
        // A card of its own while it is aside.
        .rounded(move || px(if out.get() { 26.0 } else { 0.0 }))
        .on_press(move || {
            if out.get_untracked() {
                return aside.set(Aside(None));
            }
            let (computer, at) = at_ref();
            store::push(Route::Pane { computer, at });
        })
        .child(when(move || at.get() > 0 && !out.get(), || {
            view().absolute().top_0().left(px(62.0)).right(px(18.0)).h(px(1.0)).bg(LINE)
        }))
        .child(dynamic(move || badge(face.get(), CARD)))
        .child(words.ml(px(12.0)))
        .child(dynamic(move || match state.get() {
            Some(AgentState::Working) => Some(busy().into_element()),
            Some(AgentState::Blocked) => Some(tag("common.needs_approval").into_element()),
            Some(AgentState::Error) => Some(tag("home.error").into_element()),
            _ => None,
        }))
        // Beside the list there is nowhere further to go.
        .child(when(|| !sided(), || view().ml(px(8.0)).child(icon(NEXT, 14.0, CHEVRON))));
    let items = move || {
        let mut items = vec![MenuButtonItem::new("split", t!("common.new_split")).icon("rectangle.split.2x1")];
        if !alone {
            items.push(MenuButtonItem::new("name", t!("home.rename")).icon("pencil"));
        }
        items.push(MenuButtonItem::new("close", t!(if alone { "common.close_split" } else { "common.close_tab" })).icon("trash").destructive(true));
        items
    };
    let menu = context_menu()
        .items(items)
        .on_select(move |what: &SharedString| match &**what {
            "split" => {
                let (computer, at) = at_ref();
                store::split(&computer, &at, None);
                store::push(Route::Pane { computer, at });
            }
            "name" => rename(),
            _ => close(),
        })
        .trigger(content);
    // Each comes out as the row makes room for it.
    let deed = {
        let pulled = pulled.clone();
        move |src: ImageAsset, label: String, from: f32, press: Rc<dyn Fn()>| {
            let seen = pulled.interpolate(&[-from - 44.0, -from], &[1.0, 0.0]);
            view()
                .size(px(DEED))
                .rounded(px(DEED / 2.0))
                .items_center()
                .justify_center()
                .bg(CARD)
                .active(|s| s.bg(PRESSED))
                .role(AccessibilityRole::Button)
                .label(label)
                .on_press(move || press())
                .bind_opacity(&seen)
                .bind_scale(&pulled.interpolate(&[-from - 44.0, -from], &[1.0, 0.6]))
                .child(icon(src, 19.0, INK2))
        }
    };
    let deeds = when(move || out.get(), move || {
        let title = row.with_untracked(|r| r.title.clone());
        view()
            .absolute()
            .inset_0()
            // The page, seen where the row was.
            .bg(GROUND)
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(16.0))
            .child((!alone).then(|| deed(PEN, t!("home.rename_it", name = title), 62.0, Rc::new(rename))))
            .child(deed(CLOSE, t!("home.close_it", name = title), 6.0, Rc::new(close)))
    });
    view()
        .child(deeds)
        .child(
            view()
                .bind_translate_x(&pulled.interpolate(&[-far - 200.0, -far, 0.0, 200.0], &[-far - 40.0, -far, 0.0, 0.0]))
                // A mouse has the menu.
                .pan_enabled(move || !on_mac() && store::ids().len() < 2)
                .pan_activation(PanActivation::horizontal(px(10.0), px(10.0)))
                .pan_values(Some(&pulled), None)
                .on_pan_start(move |_: &PanEvent| {
                    turns.with(|t| *t += 1);
                    out.set(true);
                    aside.set(Aside(Some(key.clone())));
                })
                .on_pan_end(move |e: &PanEvent| {
                    let at = e.value_x.unwrap_or(e.translation.x.0) + e.velocity_x * 0.15;
                    let open = !e.cancelled && at < -far / 2.0;
                    if open {
                        to(true, e.velocity_x);
                    } else {
                        aside.set(Aside(None));
                        to(false, e.velocity_x);
                    }
                })
                .child(menu),
        )
}

/// What an agent does now. A long line goes by, a short one stays.
fn run(message: String) -> impl IntoElement {
    let (room, long) = (signal(0.0_f32), signal(0.0_f32));
    let x = animated_value(0.0);
    let slides = computed(move || room.get() > 0.0 && long.get() > room.get() + 1.0);
    effect(move || {
        if slides.get() {
            let way = long.get_untracked() + 28.0;
            x.keyframes(
                [Keyframe::new(0.0), Keyframe::new(-way)],
                KeyframeTiming::new(way * 32.0).delay(1500.0).easing(Easing::Linear).infinite(),
            );
        }
    });
    let again = message.clone();
    let words = |line: String| text(line).number_of_lines(1).flex_shrink(0.0).text_size(px(13.0)).text_color(INK2);
    view()
        .self_start()
        .max_w(percentage(1.0))
        .mt(px(7.0))
        .px(px(10.0))
        .py(px(3.0))
        .rounded(px(12.0))
        .overflow_hidden()
        .bg(FILL)
        .on_layout(move |b: &Bounds<Points>| room.set(b.size.width.0 - 20.0))
        .child(
            view()
                .flex_row()
                .gap(px(28.0))
                .bind_translate_x(&x)
                .child(words(message).on_layout(move |b: &Bounds<Points>| long.set(b.size.width.0)))
                .child(when(move || slides.get(), move || words(again.clone()))),
        )
}

/// Settings, search with the filter, and the eye. The search field grows out
/// of its button and rides on the keyboard.
fn bar_of(
    card: Signal<Option<Card>>,
    setting: Signal<bool>,
    by_need: Signal<bool>,
    asked: Signal<String>,
    turn: impl Fn() + Clone + 'static,
    palette: palette::Palette,
) -> impl IntoElement {
    let searching = signal(false);
    // Beside a page there is less room.
    let edge = || if sided() { 16.0 } else { 28.0 };
    let back = {
        let turn = turn.clone();
        Rc::new(move || {
            if by_need.get_untracked() {
                turn();
            }
        }) as Rc<dyn Fn()>
    };
    let row = element_ref();
    let field: ElementRef = element_ref();
    let search = {
        let (row, field) = (row.clone(), field.clone());
        Rc::new(move |on: bool| {
            row.animate_layout(moves(0.44, 0.84));
            searching.set(on);
            if on {
                field.focus();
            } else {
                asked.set(String::new());
                dismiss_keyboard();
            }
        })
    };
    let fresh = computed(|| {
        store::computers().iter().any(|live| {
            live.state.sessions.iter().flatten().any(|s| {
                let waits = s.panes().any(|(_, p)| p.agent.as_ref().is_some_and(|a| a.state == AgentState::Blocked));
                waits || s.tabs.iter().any(|t| store::is_news(&live.computer.id, s, t))
            })
        })
    });
    let find = search.clone();
    let on = move || searching.get();
    let fade = |shown: bool, el: View| -> View {
        el.opacity(move || if on() == shown { 1.0_f32 } else { 0.0 })
            .pointer_events(move || if on() == shown { PointerEvents::Auto } else { PointerEvents::None })
            .transition_opacity()
            .duration(180.0)
    };
    let capsule = view()
        .absolute()
        .top_0()
        .h(px(48.0))
        .rounded(px(24.0))
        .overflow_hidden()
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular.interactive())
        .right(move || px(if on() { 74.0 } else { edge() + 48.0 + if sided() { 8.0 } else { 12.0 } }))
        .w(move || {
            // On a wide window the list is only its side.
            let whole = if sided() { LEAD } else { room() };
            px(if on() { whole - 90.0 } else { 97.0 })
        })
        .child(
            fade(
                false,
                view()
                    .absolute()
                    .top_0()
                    .right_0()
                    .flex_row()
                    .child(
                        view()
                            .w(px(48.5))
                            .h(px(48.0))
                            .items_center()
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label(|| t!("common.search"))
                            .on_press(move || find(true))
                            .child(icon(SEARCH, 21.0, INK)),
                    )
                    .child(filter(card, palette)),
            ),
        )
        .child(
            fade(true, view().absolute().inset_0().flex_row().items_center().gap(px(10.0)).px(px(16.0)))
                .child(icon(SEARCH, 19.0, INK2))
                .child(
                    input()
                        .element_ref(&field)
                        .value(move || asked.get())
                        .on_change(move |text: &str| asked.set(text.to_owned()))
                        .placeholder(|| t!("common.search"))
                        .placeholder_color(quiet_ink)
                        .label(|| t!("home.search"))
                        .return_key_type(ReturnKeyType::Search)
                        .auto_capitalize(AutoCapitalize::None)
                        .auto_correct(false)
                        .flex_1()
                        .h(px(48.0))
                        .text_size(px(17.0))
                        .text_color(INK),
                ),
        );
    let eye = view()
        .absolute()
        .top_0()
        .right(move || px(if on() { 16.0 } else { edge() }))
        .size(px(48.0))
        .rounded(px(24.0))
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular.interactive())
        .role(AccessibilityRole::Button)
        .label(move || t!(if on() { "home.search.close" } else { "home.activity" }))
        .on_press(move || if searching.get_untracked() { search(false) } else { turn() })
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(px(24.0))
                .bg(BLUE)
                .opacity(move || if by_need.get() && !on() { 1.0_f32 } else { 0.0 })
                .transition_opacity()
                .duration(130.0),
        )
        .child(fade(
            false,
            view().absolute().inset_0().items_center().justify_center().child(
                image(EYE).size(px(23.0)).tint_color(move || if by_need.get() { AdaptiveColor::rgb(0xFFFFFF, 0xFFFFFF) } else { INK }),
            ),
        ))
        .child(fade(true, view().absolute().inset_0().items_center().justify_center().child(icon(CLOSE, 19.0, INK))))
        .child(when(move || fresh.get() && !by_need.get() && !on(), || {
            view().absolute().right(px(11.0)).top(px(10.0)).size(px(8.0)).rounded(px(4.0)).bg(BLUE)
        }));
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::BoxNone)
        .pb_keyboard()
        .justify_end()
        .child(
            view()
                .element_ref(&row)
                .h(px(48.0))
                .mb(move || if keyboard_height() > px(0.0) { px(10.0_f32) } else { px((safe_area().bottom.0 - 3.0).max(14.0)) })
                .pointer_events(PointerEvents::BoxNone)
                .child(
                    fade(false, round(GEAR, "common.settings", move || setting.set(true)).absolute().top_0().left(move || px(edge()))),
                )
                .child(
                    fade(
                        false,
                        // Between the settings and the search.
                        view()
                            .absolute()
                            .top_0()
                            .left(move || px(edge() + 48.0))
                            .right(move || px(edge() + 48.0 + 97.0 + if sided() { 8.0 } else { 12.0 }))
                            .items_center()
                            .pointer_events(PointerEvents::BoxNone)
                            .child(switcher(by_need, card, back)),
                    ),
                )
                .child(capsule)
                .child(eye),
        )
}

/// The computers, the one in front marked: a tap goes to another. Where there
/// is no room for all, the one in front with a menu of them.
fn switcher(by_need: Signal<bool>, card: Signal<Option<Card>>, back: Rc<dyn Fn()>) -> impl IntoElement {
    const ONE: f32 = 44.0;
    let count = computed(|| store::ids().len());
    let fits = computed(move || {
        let free = breadth() - if sided() { 249.0 } else { 285.0 };
        count.get() as f32 * ONE + 4.0 <= free
    });
    let at = computed(front);
    let glass = || view().h(px(48.0)).rounded(px(24.0)).backdrop_blur(px(20.0)).glass_effect(GlassEffect::Regular.interactive());
    // One that is not connected is dim, unless it is in front.
    let sign = move |id: String| {
        let own = id.clone();
        let chosen = computed(move || store::ids().get(at.get()) == Some(&own));
        let live = computed(move || store::live(&id));
        let face = computed(move || live.with(|l| l.as_ref().map(|l| l.computer.icon()).unwrap_or_default()));
        view()
            .opacity(move || if chosen.get() || live.with(|l| l.as_ref().is_some_and(|l| l.state.sessions.is_some())) { 1.0_f32 } else { 0.45 })
            .child(dynamic(move || icon(card::picture(&face.get()), 21.0, INK)))
    };
    let go = {
        let back = back.clone();
        Rc::new(move |id: &str| {
            buzz();
            back();
            let id = id.to_owned();
            prefs::change(|p| p.page = Some(id));
        }) as Rc<dyn Fn(&str)>
    };
    dynamic(move || {
        if count.get() < 2 {
            return None;
        }
        let go = go.clone();
        if fits.get() {
            let mark = view()
                .absolute()
                .top(px(4.0))
                .left(px(4.0))
                .w(px(ONE - 4.0))
                .h(px(40.0))
                .rounded(px(20.0))
                .bg(MARK)
                .opacity(move || if by_need.get() { 0.0_f32 } else { 1.0 })
                .translate_x(move || px(at.get() as f32 * ONE))
                .transition_transform()
                .duration(260.0)
                .ease_out();
            let all = each(store::ids, |id: &String| id.clone(), move |id, _| {
                let (id, go) = (id.get_untracked(), go.clone());
                let named = id.clone();
                let name = computed(move || store::live(&named).map(|l| l.shown_name()).unwrap_or_default());
                let sign = sign(id.clone());
                view()
                    .w(px(ONE))
                    .h(px(48.0))
                    .items_center()
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .label(move || t!("home.computer", name = name.get()))
                    .on_press(move || go(&id))
                    .child(sign)
            });
            return Some(glass().w(move || px(count.get() as f32 * ONE + 4.0)).child(mark).child(view().flex_row().px(px(2.0)).child(all)).into_element());
        }
        let items = move || {
            let now = at.get();
            let mut all: Vec<MenuButtonItem> = store::computers()
                .iter()
                .enumerate()
                .map(|(n, l)| MenuButtonItem::new(format!("to:{}", l.computer.id), l.shown_name()).checked(n == now))
                .collect();
            all.push(MenuButtonItem::section("", [MenuButtonItem::new("add", t!("common.add_computer")).icon("plus.circle")]));
            all
        };
        let dots = move || {
            (0..count.get().min(6))
                .map(|n| view().size(px(3.5)).rounded(px(1.75)).bg(INK).opacity(move || if at.get().min(5) == n { 0.9_f32 } else { 0.25 }))
                .collect::<Vec<_>>()
        };
        let shown = computed(move || store::ids().get(at.get()).cloned().unwrap_or_default());
        Some(
            menu(24.0)
                .items(items)
                .accessibility_label(|| Some(t!("common.switch_computer").into()))
                .on_select(move |what: &SharedString| match what.strip_prefix("to:") {
                    Some(id) => go(id),
                    None => card.set(Some(Card::New)),
                })
                .child(
                    glass()
                        .w(px(48.0))
                        .items_center()
                        .justify_center()
                        .gap(px(3.0))
                        .child(dynamic(move || sign(shown.get())))
                        .child(dynamic(move || view().flex_row().gap(px(3.0)).child(dots()))),
                )
                .into_element(),
        )
    })
}

fn filter(card: Signal<Option<Card>>, palette: palette::Palette) -> impl IntoElement {
    let items = || {
        let only = prefs::with(|p| p.only);
        let one = |id: &'static str, label: &'static str, on: bool| MenuButtonItem::new(id, label).checked(on);
        vec![
            MenuButtonItem::new("all-commands", t!("home.commands")).icon("command"),
            MenuButtonItem::new("add", t!("common.add_computer")).icon("plus.circle"),
            MenuButtonItem::section(
                t!("home.only"),
                [
                    MenuButtonItem::new("all", t!("home.only.all")).checked(only.is_none()),
                    one("Rex", "Rex", only == Some(Source::Rex)),
                    one("tmux", "tmux", only == Some(Source::Tmux)),
                    one("herdr", "herdr", only == Some(Source::Herdr)),
                ],
            )
            .single_selection(true),
        ]
    };
    menu(24.0)
        .items(items)
        .accessibility_label(|| Some(t!("home.filter").into()))
        .on_select(move |what: &SharedString| {
            let only = match &**what {
                "all-commands" => return palette.show(),
                "add" => return card.set(Some(Card::New)),
                "Rex" => Some(Source::Rex),
                "tmux" => Some(Source::Tmux),
                "herdr" => Some(Source::Herdr),
                _ => None,
            };
            prefs::change(|p| p.only = only);
        })
        .child(
            view().w(px(48.5)).h(px(48.0)).items_center().justify_center().child(
                image(LINES).size(px(21.0)).tint_color(|| if prefs::with(|p| p.only.is_some()) { BLUE } else { INK }),
            ),
        )
}

#[cfg(test)]
mod tests {
    #[test]
    fn how_long_ago() {
        let said = [0, 61, 7200, 90000, 200000].map(super::ago);
        assert_eq!(said, ["刚刚", "1 分钟前", "2 小时前", "1 天前", "2 天前"]);
    }
}
