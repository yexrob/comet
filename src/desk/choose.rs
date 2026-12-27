//! What there is to look at at a computer: the windows that are open there,
//! its other applications, and the whole desktop.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

use comet_link::wire::{App, DeskDoes, DeskSays, Item, Window};
use nsh_core::element::KeyboardDismissMode;

use super::*;

const GROUND: u32 = 0x0C0D10;
/// The sides of the page, and what is between two windows.
const SIDES: f32 = 18.0;
const GAP: f32 = 14.0;
const TILE: f32 = 58.0;
/// So many small pictures are on their way at once: a slow connection has
/// other things to carry too.
const AT_ONCE: usize = 3;
const ICON: u32 = 128;
/// By then an application has a window, or it will not have one.
const OPENS: Duration = Duration::from_secs(9);
const BROUGHT: Duration = Duration::from_secs(3);
/// What a page takes to grow out of its picture.
const GROWN: Duration = Duration::from_millis(700);
/// And needs this to hear that it is to go back.
const SHRINKS: Duration = Duration::from_millis(20);

thread_local! {
    /// Icons stay as they are: by computer and application.
    static ICONS: RefCell<BTreeMap<(String, String), SharedString>> = const { RefCell::new(BTreeMap::new()) };
}

/// What the page over the list shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sight {
    Window(u32),
    /// The phone, as a display of its own.
    Phone,
    Whole,
}

#[derive(Clone, PartialEq)]
enum Small {
    Icon(String),
    /// Of a window, or of everything.
    Thumb(Option<u32>),
}

#[derive(Default)]
struct Asks {
    waits: VecDeque<Small>,
    sent: Vec<Small>,
}

/// What the computer says there is, and what of it is looked at.
#[derive(Clone, Copy)]
pub struct Choice {
    /// Whether the computer lets one choose. An older one only shows its
    /// screen; nobody knows before it has answered.
    pub can: Signal<Option<bool>>,
    /// What is wished for, and the window that shows.
    pub look: Signal<Look>,
    pub window: Signal<Option<Window>>,
    pub windows: Signal<Vec<Window>>,
    pub apps: Signal<Vec<App>>,
    icons: Signal<BTreeMap<String, SharedString>>,
    thumbs: Signal<BTreeMap<Option<u32>, SharedString>>,
    asks: Stored<Asks>,
    pub menus: Signal<Option<(u32, Vec<Item>)>>,
    pub locked: Signal<bool>,
    /// The windows that were looked at, in the order they were first.
    pub visited: Signal<Vec<u32>>,
    /// All of them: what was looked at last is first, and the rest stays
    /// where it is while somebody looks for something.
    pub order: Signal<Vec<u32>>,
    /// What was looked at last.
    last: Signal<Option<Sight>>,
    /// The application that is about to have a window.
    pub opening: Signal<Option<String>>,
    /// Windows that keep the size they have on the computer.
    pub own: Signal<BTreeSet<u32>>,
    /// What the page of a window grows out of, and goes back into.
    pub from: Signal<Option<Arc<str>>>,
    /// That page has come in and stays.
    pub rests: Signal<bool>,
    /// The window under the pointer, on the whole desktop.
    pub under: Signal<Option<u32>>,
    asked: Signal<String>,
    all: Signal<bool>,
}

impl Choice {
    pub fn new(computer: &str, film: bool) -> Self {
        let icons = ICONS.with_borrow(|all| {
            all.iter().filter(|((on, _), _)| on == computer).map(|((_, app), icon)| (app.clone(), icon.clone())).collect()
        });
        Self {
            can: signal((!film).then_some(false)),
            look: signal(if film { Look::Choose } else { Look::Whole }),
            window: signal(None),
            windows: signal(Vec::new()),
            apps: signal(Vec::new()),
            icons: signal(icons),
            thumbs: signal(BTreeMap::new()),
            asks: stored(Asks::default()),
            menus: signal(None),
            locked: signal(false),
            visited: signal(Vec::new()),
            order: signal(Vec::new()),
            last: signal(None),
            opening: signal(None),
            own: signal(BTreeSet::new()),
            from: signal(None),
            rests: signal(false),
            under: signal(None),
            asked: signal(String::new()),
            all: signal(false),
        }
    }

    /// The window with this number, if it is still open.
    pub fn of(&self, id: u32) -> Option<Window> {
        self.windows.with(|all| all.iter().find(|window| window.id == id).cloned())
    }

    pub fn icon(&self, app: &str) -> Option<SharedString> {
        self.icons.with(|all| all.get(app).filter(|icon| !icon.is_empty()).cloned())
    }

    /// The name of an application.
    pub fn called(&self, app: &str) -> String {
        self.apps.with_untracked(|all| all.iter().find(|other| other.id == app).map(|app| app.name.clone())).unwrap_or_default()
    }

    fn is_choosing(&self) -> bool {
        self.look.with_untracked(|look| *look == Look::Choose)
    }
}

/// What a window is called: by its application, if it has no title.
pub fn title(window: &Window) -> String {
    let title = window.title.trim();
    if title.is_empty() { window.name.clone() } else { title.to_owned() }
}

fn key(what: Sight) -> Arc<str> {
    match what {
        Sight::Window(id) => format!("desk:window:{id}").into(),
        Sight::Phone => "desk:phone".into(),
        Sight::Whole => "desk:whole".into(),
    }
}

/// Puts new windows behind those that were there, and drops the closed ones.
fn ordered(order: &[u32], windows: &[Window]) -> Vec<u32> {
    let mut now: Vec<_> = order.iter().copied().filter(|id| windows.iter().any(|window| window.id == *id)).collect();
    now.extend(windows.iter().map(|window| window.id).filter(|id| !order.contains(id)));
    now
}

/// Applications without a window here: those at hand, or all of them.
pub fn others(apps: &[App], windows: &[Window], all: bool) -> Vec<App> {
    apps.iter().filter(|app| (all || app.dock || app.open) && !windows.iter().any(|window| window.app == app.id)).cloned().collect()
}

fn hears(word: &str, lines: &[&str]) -> bool {
    word.is_empty() || lines.iter().any(|line| line.to_lowercase().contains(word))
}

impl Desk {
    /// Something came that belongs to the choice.
    pub(super) fn told(&self, what: DeskSays) {
        let choice = self.choice;
        match what {
            DeskSays::Windows(windows) => {
                choice.order.set(choice.order.with_untracked(|order| ordered(order, &windows)));
                choice.visited.update(|all| all.retain(|id| windows.iter().any(|window| window.id == *id)));
                let opened = choice.opening.get_untracked();
                let opened = opened.and_then(|app| windows.iter().find(|window| window.app == app).map(|window| (window.id, app)));
                choice.windows.set(windows);
                self.finds();
                self.lacks(false);
                if let Some((window, app)) = opened {
                    choice.opening.set(None);
                    if choice.is_choosing() {
                        self.enters(Sight::Window(window), format!("desk:app:{app}").into());
                    }
                }
            }
            DeskSays::Apps(apps) => {
                choice.apps.set(apps);
                self.lacks(false);
            }
            DeskSays::Icon { app, picture } => {
                // An empty one is not asked for again.
                let icon = if picture.is_empty() { "".into() } else { crate::photo::address(&picture) };
                ICONS.with_borrow_mut(|all| all.insert((self.computer.clone(), app.clone()), icon.clone()));
                choice.icons.update(|all| _ = all.insert(app.clone(), icon));
                self.has(&Small::Icon(app));
            }
            DeskSays::Thumb { window, picture } => {
                if !picture.is_empty() {
                    choice.thumbs.update(|all| _ = all.insert(window, crate::photo::address(&picture)));
                }
                self.has(&Small::Thumb(window));
            }
            DeskSays::Menus { window, menus } => choice.menus.set(Some((window, menus))),
            DeskSays::Gone { window } => self.gone(window),
            DeskSays::Locked(on) => {
                if choice.locked.get_untracked() != on {
                    choice.locked.set(on);
                    if on {
                        dismiss_keyboard();
                    } else {
                        self.lacks(true);
                    }
                }
            }
            DeskSays::Field(field) => self.writes(field),
            DeskSays::Holds(holds) => self.holds(holds),
            _ => {}
        }
    }

    /// The computer is there, and lets one choose or not.
    pub(super) fn chooses(&self, can: bool) {
        let choice = self.choice;
        choice.asks.with(|asks| *asks = Asks::default());
        choice.can.set(Some(can));
        if !can {
            // An older Comet: there is only its screen, on the page below.
            choice.look.set(Look::Whole);
            if self.is_open() {
                self.closes();
            }
        } else if self.is_open() {
            self.menus();
        } else {
            self.leaves();
        }
        self.lacks(true);
    }

    /// The page of a window, or of everything, is on top.
    pub(super) fn is_open(&self) -> bool {
        matches!(store::routes_now().last(), Some((_, store::Route::Look { computer })) if *computer == self.computer)
    }

    /// Another window shows, or everything. The computer goes on by itself
    /// when a window opens another one.
    pub(super) fn turned(&self, window: Option<Window>) {
        let choice = self.choice;
        let id = window.as_ref().map(|window| window.id);
        if let (Some(id), Look::Window { id: wished, room }) = (id, choice.look.get_untracked())
            && id != wished
        {
            choice.look.set(Look::Window { id, room });
        }
        let new = choice.window.with_untracked(|was| was.as_ref().map(|was| was.id)) != id;
        choice.window.set(window);
        if !new || choice.is_choosing() {
            return;
        }
        self.one.anew();
        if let Some(id) = id {
            choice.last.set(Some(Sight::Window(id)));
            if !choice.visited.with_untracked(|all| all.contains(&id)) {
                choice.visited.update(|all| all.push(id));
            }
            self.refit(true);
            self.menus();
        }
        let desk = self.clone();
        spawn(async move {
            timer(GROWN).await;
            if desk.is_open() {
                desk.settles();
            }
        });
    }

    /// Below the page the list gets ready for whoever comes back: what was
    /// looked at last is where it starts.
    fn settles(&self) {
        let choice = self.choice;
        let Some(last) = choice.last.get_untracked() else { return };
        choice.asked.set(String::new());
        choice.from.set(Some(key(last)));
        if let Sight::Window(id) = last {
            choice.order.update(|all| {
                if let Some(at) = all.iter().position(|other| *other == id) {
                    all[..=at].rotate_right(1);
                }
            });
        }
        self.list.scroll_to_offset(px(0.0), false);
    }

    /// Nothing is looked at any more: the windows get their sizes back.
    pub(super) fn leaves(&self) {
        let choice = self.choice;
        if choice.is_choosing() || choice.can.get_untracked() != Some(true) {
            return;
        }
        self.settles();
        choice.look.set(Look::Choose);
        choice.menus.set(None);
        choice.opening.set(None);
        self.below.set(0.0);
        self.send(ScreenInput::Look(Look::Choose, 0));
        self.lacks(true);
    }

    /// Closes the page of what is looked at, or the desk if there is none.
    /// It has to know a moment before what it goes back into.
    pub(super) fn closes(&self) {
        let rests = self.choice.rests;
        if !self.is_open() || !rests.get_untracked() {
            return store::pop();
        }
        rests.set(false);
        let desk = self.clone();
        spawn(async move {
            timer(SHRINKS).await;
            if desk.is_open() {
                store::pop();
            }
        });
    }

    /// Opens the page of that, out of what has this key.
    fn enters(&self, what: Sight, from: Arc<str>) {
        if !self.is_there() {
            return;
        }
        buzz();
        dismiss_keyboard();
        self.choice.opening.set(None);
        self.choice.from.set(Some(from));
        self.choice.rests.set(false);
        self.goes(what);
        store::push_over(store::Route::Look { computer: self.computer.clone() });
    }

    /// Looks at that next.
    pub(super) fn goes(&self, what: Sight) {
        let choice = self.choice;
        let look = match what {
            Sight::Window(id) => Look::Window { id, room: self.room_of(id) },
            Sight::Phone => self.filled(),
            Sight::Whole => Look::Whole,
        };
        // It comes from where it lies in the dock.
        let side = choice.visited.with_untracked(|all| {
            let at = |id: u32| all.iter().position(|other| *other == id).unwrap_or(all.len());
            match (choice.look.get_untracked(), what) {
                (Look::Window { id, .. }, Sight::Window(to)) if id != to => if at(to) > at(id) { 1 } else { -1 },
                _ => 0,
            }
        });
        choice.look.set(look);
        choice.last.set(Some(what));
        match what {
            Sight::Window(_) => {}
            Sight::Phone => {
                self.one.anew();
                self.refit(true);
            }
            Sight::Whole => choice.menus.set(None),
        }
        self.send(ScreenInput::Look(look, side));
    }

    /// Goes on to another window, on the page that is open.
    pub(super) fn opens(&self, id: u32) {
        if matches!(self.choice.look.get_untracked(), Look::Window { id: now, .. } if now == id) || !self.is_there() {
            return;
        }
        buzz();
        self.goes(Sight::Window(id));
    }

    /// Whether it can be asked for something new; says so if not.
    pub(super) fn is_there(&self) -> bool {
        let there = self.live() && self.cut.with_untracked(Option::is_none);
        if !there {
            store::notice(t!("desk.later"));
        }
        there
    }

    /// Opens an application, and its window once it has one.
    pub(super) fn launches(&self, app: &App) {
        let opening = self.choice.opening;
        if opening.with_untracked(|now| now.as_ref() == Some(&app.id)) || !self.is_there() {
            return;
        }
        buzz();
        dismiss_keyboard();
        opening.set(Some(app.id.clone()));
        self.send(ScreenInput::Ask(DeskDoes::Open { app: app.id.clone() }));
        let app = app.clone();
        // Its window has to be brought to the phone's display too.
        let wait = if untracked(|| self.is_full()) { OPENS + BROUGHT } else { OPENS };
        spawn(async move {
            timer(wait).await;
            if opening.with_untracked(|now| now.as_ref() == Some(&app.id)) {
                opening.set(None);
                store::notice(t!("desk.no_window", name = app.name));
            }
        });
    }

    fn gone(&self, window: u32) {
        let choice = self.choice;
        let name = choice.window.with_untracked(|now| now.as_ref().filter(|now| now.id == window).map(title));
        choice.visited.update(|all| all.retain(|id| *id != window));
        choice.own.update(|all| _ = all.remove(&window));
        if !matches!(choice.look.get_untracked(), Look::Window { id, .. } if id == window) {
            return;
        }
        store::notice(name.map_or_else(|| t!("desk.closed"), |name| t!("desk.closed.name", name = name)));
        choice.order.update(|all| all.retain(|id| *id != window));
        if self.is_open() {
            self.closes();
        }
    }

    /// Which window the pointer is over.
    pub(super) fn finds(&self) {
        let choice = self.choice;
        if choice.look.get_untracked() != Look::Whole || choice.can.get_untracked() != Some(true) {
            return choice.under.set(None);
        }
        let at = self.link.with(|link| {
            let Wire::Film(link) = &**link.as_ref()? else { return None };
            let film = link.film.lock().ok()?;
            let (x, y) = self.glass.pointer();
            let shot = &film.shot;
            let corner = film.displays.iter().find(|display| display.id == shot.display)?.at;
            let scale = (shot.points.0 / f64::from(shot.width.max(1)), shot.points.1 / f64::from(shot.height.max(1)));
            Some((corner.0 + f64::from(x) * scale.0, corner.1 + f64::from(y) * scale.1))
        });
        choice.under.set(at.and_then(|(x, y)| {
            choice.windows.with_untracked(|all| {
                let holds = |window: &&Window| {
                    let place = window.place;
                    x >= place.x && y >= place.y && x < place.x + place.wide && y < place.y + place.high
                };
                all.iter().find(holds).map(|window| window.id)
            })
        }));
    }

    /// Asks for the small pictures that are not here; `anew` for those of the
    /// windows too, which have changed since.
    fn lacks(&self, anew: bool) {
        let choice = self.choice;
        if choice.can.get_untracked() != Some(true) {
            return;
        }
        let looks = choice.is_choosing() && !choice.locked.get_untracked();
        let word = choice.asked.with_untracked(|asked| asked.trim().to_lowercase());
        let all = choice.all.get_untracked() || !word.is_empty();
        let mut wants = Vec::new();
        if looks {
            wants.push(Small::Thumb(None));
        }
        choice.windows.with_untracked(|windows| {
            choice.order.with_untracked(|order| {
                for window in order.iter().filter_map(|id| windows.iter().find(|window| window.id == *id)) {
                    wants.push(Small::Icon(window.app.clone()));
                    if looks {
                        wants.push(Small::Thumb(Some(window.id)));
                    }
                }
            });
            if choice.is_choosing() {
                let apps = choice.apps.with_untracked(|apps| others(apps, windows, all));
                wants.extend(apps.into_iter().filter(|app| hears(&word, &[&app.name])).map(|app| Small::Icon(app.id)));
            }
        });
        wants.retain(|small| match small {
            Small::Icon(app) => choice.icons.with_untracked(|all| !all.contains_key(app)),
            Small::Thumb(window) => anew || choice.thumbs.with_untracked(|all| !all.contains_key(window)),
        });
        choice.asks.with(|asks| {
            // What is wanted now counts, not what was before.
            asks.waits.clear();
            for small in wants {
                if !asks.waits.contains(&small) && !asks.sent.contains(&small) {
                    asks.waits.push_back(small);
                }
            }
        });
        self.asks();
    }

    fn has(&self, small: &Small) {
        self.choice.asks.with(|asks| asks.sent.retain(|sent| sent != small));
        self.asks();
    }

    fn asks(&self) {
        let next: Vec<_> = self.choice.asks.with(|asks| {
            let free = AT_ONCE.saturating_sub(asks.sent.len()).min(asks.waits.len());
            let next: Vec<_> = asks.waits.drain(..free).collect();
            asks.sent.extend(next.iter().cloned());
            next
        });
        for small in next {
            self.send(ScreenInput::Ask(match small {
                Small::Icon(app) => DeskDoes::Icon { app, side: ICON },
                Small::Thumb(window) => {
                    let (wide, high) = untracked(|| if window.is_some() { (wide(), high()) } else { (78.0, 72.0) });
                    DeskDoes::Thumb { window, wide: (wide * 3.0) as u32, high: (high * 3.0) as u32 }
                }
            }));
        }
    }
}

/// How wide a window's picture may be here, and how high.
fn wide() -> f32 {
    let free = room() - 2.0 * SIDES;
    let columns = ((free + GAP) / (170.0 + GAP)).floor().max(2.0);
    ((free - GAP * (columns - 1.0)) / columns).floor()
}

fn high() -> f32 {
    (wide() * 118.0 / 170.0).round()
}

/// An application's icon; its first letter until there is one.
pub fn face(choice: Choice, app: String, name: String, size: f32) -> impl IntoElement {
    let icon = computed(move || choice.icon(&app));
    let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    view()
        .size(px(size))
        .child(when(move || icon.with(Option::is_none), move || {
            view()
                .absolute()
                .inset_0()
                .m(px(size * 0.08))
                .rounded(px(size * 0.2))
                .bg(rgb(0x2C2D33))
                .items_center()
                .justify_center()
                .child(text(letter.clone()).text_size(px(size * 0.42)).font_weight(FontWeight::SEMIBOLD).text_color(GRAY))
        }))
        .child(when(move || icon.with(Option::is_some), move || {
            image(move || icon.get().unwrap_or_default()).object_fit(ResizeMode::Contain).absolute().inset_0().size_full()
        }))
}

/// A small picture, over a dark ground until it is there.
fn thumb(choice: Choice, what: Sight, size: impl Fn() -> (f32, f32) + Copy + 'static, round: f32) -> View {
    let of = move || match what {
        Sight::Window(id) => Some(Some(id)),
        // What is likely to be on it.
        Sight::Phone => choice.order.with(|all| all.first().copied()).map(Some),
        Sight::Whole => Some(None),
    };
    let picture = computed(move || of().and_then(|of| choice.thumbs.with(|all| all.get(&of).cloned())));
    let last = move || choice.last.get() == Some(what);
    let rim = round + 5.0;
    view()
        .w(move || px(size().0))
        .h(move || px(size().1))
        .child(when(last, move || {
            view()
                .absolute()
                .top(px(-5.0))
                .bottom(px(-5.0))
                .left(px(-5.0))
                .right(px(-5.0))
                .rounded(px(rim))
                .border(px(2.5))
                .border_color(WHITE)
        }))
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(px(round))
                .overflow_hidden()
                .bg(rgb(0x1B1D23))
                .shared_element(Some(key(what)))
                .child(when(move || picture.with(Option::is_some), move || {
                    image(move || picture.get().unwrap_or_default()).object_fit(ResizeMode::Cover).absolute().inset_0().size_full()
                }))
                .child(view().absolute().inset_0().rounded(px(round)).border(px(0.5)).border_color(rgba(0xFFFFFF2E))),
        )
}

/// The whole desktop, and before it the phone as a display of its own. A Mac
/// has a display already.
fn wholes(desk: &Desk) -> View {
    let choice = desk.choice;
    // As the display is, as far as that is known.
    let size = move || {
        let shape = desk_shape(choice);
        let scale = (if on_mac() { 78.0 } else { 66.0 } / shape.0).min(56.0 / shape.1);
        (shape.0 * scale, shape.1 * scale)
    };
    view()
        .flex_row()
        .gap(px(10.0))
        .child((!on_mac()).then(|| large(desk, Sight::Phone, "desk.fill", "desk.fill.how", || (36.0, 62.0), 8.0)))
        .child(large(desk, Sight::Whole, "desk.whole", "desk.whole.how", size, 6.0))
}

fn large(
    desk: &Desk,
    what: Sight,
    name: &'static str,
    how: &'static str,
    size: impl Fn() -> (f32, f32) + Copy + 'static,
    round: f32,
) -> View {
    let (choice, desk) = (desk.choice, desk.clone());
    let line = |line: &'static str, size: f32| text(move || t!(line)).number_of_lines(2).text_size(px(size));
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .h(px(84.0))
        .px(px(11.0))
        .rounded(px(22.0))
        .bg(rgb(0x1D1F26))
        .active(|s| s.opacity(0.7))
        .role(AccessibilityRole::Button)
        .label(move || t!(name))
        .on_press(move || desk.enters(what, key(what)))
        .child(thumb(choice, what, size, round))
        .child(
            view()
                .flex_1()
                .child(line(name, 15.0).font_weight(FontWeight::SEMIBOLD).text_color(WHITE))
                .child(line(how, 12.5).text_color(GRAY)),
        )
}

/// How the desktop is shaped, by the windows that lie on it.
fn desk_shape(choice: Choice) -> (f32, f32) {
    let far = choice.windows.with(|all| {
        all.iter().fold((0.0_f64, 0.0_f64), |far, window| {
            let place = window.place;
            (far.0.max(place.x + place.wide), far.1.max(place.y + place.high))
        })
    });
    if far.0 < 640.0 || far.0 < far.1 { (16.0, 10.0) } else { (16.0, (16.0 * far.1 / far.0).clamp(7.0, 12.0) as f32) }
}

fn card(desk: &Desk, id: u32) -> View {
    let (choice, desk) = (desk.choice, desk.clone());
    let window = computed(move || choice.of(id));
    let name = move || window.with(|window| window.as_ref().map(title).unwrap_or_default());
    let app = move || window.with(|window| window.as_ref().map(|window| window.name.clone()).unwrap_or_default());
    let size = move || {
        let (w, h) = window.with(|window| window.as_ref().map_or((16.0, 10.0), |window| (window.place.wide as f32, window.place.high as f32)));
        let scale = (wide() / w.max(1.0)).min(high() / h.max(1.0));
        ((w * scale).max(20.0), (h * scale).max(20.0))
    };
    let of = window.with_untracked(|window| window.as_ref().map(|window| (window.app.clone(), window.name.clone()))).unwrap_or_default();
    view()
        .w(move || px(wide()))
        .gap(px(10.0))
        .active(|s| s.opacity(0.7))
        .role(AccessibilityRole::Button)
        .label(name)
        .on_press(move || desk.enters(Sight::Window(id), key(Sight::Window(id))))
        .child(view().h(move || px(high())).items_center().justify_center().child(thumb(choice, Sight::Window(id), size, 11.0)))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(face(choice, of.0, of.1, 26.0))
                .child(
                    view()
                        .flex_1()
                        .child(text(name).number_of_lines(1).text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(WHITE))
                        .child(when(move || name() != app(), move || {
                            text(app).number_of_lines(1).text_size(px(12.5)).text_color(GRAY)
                        })),
                ),
        )
}

/// Hops as long as that is so.
pub fn hops(high: AnimatedValue, on: impl Fn() -> bool + 'static, top: f32) {
    effect(move || {
        if !on() {
            high.spring(0.0, spring(0.3, 0.9));
            return;
        }
        // Ends with this run.
        spawn(async move {
            loop {
                high.timing(top, 260.0, Easing::EaseOut).await;
                high.timing(0.0, 240.0, Easing::EaseIn).await;
                timer(Duration::from_millis(90)).await;
            }
        });
    });
}

/// An application without a window. It hops until it has one.
fn tile(desk: &Desk, app: App) -> View {
    let (choice, desk) = (desk.choice, desk.clone());
    let high = animated_value(0.0);
    let hops = {
        let id = app.id.clone();
        computed(move || choice.opening.with(|now| now.as_ref() == Some(&id)))
    };
    self::hops(high, move || hops.get(), -15.0);
    let cell = || {
        let free = room() - 2.0 * SIDES;
        px(free / (free / 88.5).floor().max(4.0))
    };
    let (name, key) = (app.name.clone(), format!("desk:app:{}", app.id));
    view()
        .w(cell)
        .items_center()
        .gap(px(6.0))
        .active(|s| s.opacity(0.7))
        .role(AccessibilityRole::Button)
        .label(name.clone())
        .child(
            view()
                .bind_translate_y(&high)
                .shared_element(Some(Arc::from(key)))
                .child(face(choice, app.id.clone(), app.name.clone(), TILE)),
        )
        .child(text(name).number_of_lines(1).text_center().px(px(4.0)).text_size(px(12.5)).text_color(WHITE))
        .on_press(move || desk.launches(&app))
}

/// A line over a part of the list, with what may be at its end.
fn heading(line: &'static str) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(20.0))
        .mt(px(28.0))
        .mb(px(12.0))
        .child(text(move || t!(line)).text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(GRAY))
}

pub fn page(desk: &Desk) -> impl IntoElement + use<> {
    let choice = desk.choice;
    let (asked, all) = (choice.asked, choice.all);
    let shows = desk.shows;
    let there = move || shows.with(|shows| *shows == Shows::Live);
    let word = computed(move || asked.with(|asked| asked.trim().to_lowercase()));
    let windows = computed(move || {
        let word = word.get();
        choice.windows.with(|all| {
            let open = |id: &u32| all.iter().any(|window| window.id == *id && hears(&word, &[&window.title, &window.name]));
            choice.order.with(|order| order.iter().copied().filter(open).collect::<Vec<_>>())
        })
    });
    let apps = computed(move || {
        let word = word.get();
        let mut apps = choice.apps.with(|apps| choice.windows.with(|windows| others(apps, windows, all.get() || !word.is_empty())));
        apps.retain(|app| hears(&word, &[&app.name]));
        apps
    });
    let searches = computed(move || word.with(|word| !word.is_empty()));
    // What is asked for depends on what shows.
    {
        let desk = desk.clone();
        effect(move || {
            let _ = (word.get(), all.get());
            untracked(|| desk.lacks(false));
        });
    }
    let (first, row, cell, opens, carded) = (desk.clone(), desk.clone(), desk.clone(), desk.clone(), desk.clone());
    let list = view()
        .px(px(SIDES))
        .pt(move || px(top_edge() + 64.0))
        .pb(move || px(safe_area().bottom.0 + 84.0))
        .child(when(move || !searches.get(), move || wholes(&first)))
        .child(when(move || windows.with(|all| !all.is_empty()), || heading("desk.windows")))
        .child(view().flex_row().flex_wrap().gap_x(px(GAP)).gap_y(px(20.0)).child(each(
            move || windows.get(),
            |id| *id,
            move |id, _| card(&row, id.get_untracked()),
        )))
        .child(when(move || apps.with(|all| !all.is_empty()) || !searches.get(), move || {
            heading("desk.apps").child(when(move || !searches.get(), move || {
                view()
                    .h(px(36.0))
                    .px(px(8.0))
                    .mr(px(-8.0))
                    .justify_center()
                    .active(|s| s.opacity(0.6))
                    .role(AccessibilityRole::Button)
                    .on_press(move || {
                        buzz();
                        all.update(|all| *all = !*all);
                    })
                    .child(
                        text(move || t!(if all.get() { "desk.apps.fewer" } else { "desk.apps.all" }))
                            .text_size(px(14.0))
                            .text_color(rgb(0x7DB0FF)),
                    )
            }))
        }))
        .child(view().flex_row().flex_wrap().gap_y(px(18.0)).child(each(
            move || apps.get(),
            |app| app.id.clone(),
            move |app, _| tile(&cell, app.get_untracked()),
        )))
        .child(when(move || searches.get() && windows.with(Vec::is_empty) && apps.with(Vec::is_empty), move || {
            text(move || t!("desk.nothing", word = asked.with(|asked| asked.trim().to_owned())))
                .mt(px(60.0))
                .text_center()
                .text_size(px(15.0))
                .text_color(GRAY)
        }));
    // Return opens the first that is found.
    let go = move || {
        if !searches.get_untracked() {
            return dismiss_keyboard();
        }
        if let Some(id) = windows.with_untracked(|all| all.first().copied()) {
            opens.enters(Sight::Window(id), key(Sight::Window(id)));
        } else if let Some(app) = apps.with_untracked(|all| all.first().cloned()) {
            opens.launches(&app);
        }
    };
    let (track, listed) = (desk.list.clone(), Rc::new(std::cell::Cell::new(Some(list))));
    view()
        .flex_1()
        .bg(rgb(GROUND))
        .child(
            stage()
                .opacity(move || if there() { 1.0_f32 } else { 0.0 })
                .pointer_events(move || if there() { PointerEvents::Auto } else { PointerEvents::None })
                .child(
                    scroll()
                        .element_ref(&track)
                        .flex_1()
                        .scrollbar(ScrollbarSetting::Hidden)
                        .keyboard_dismiss_mode(KeyboardDismissMode::OnDrag)
                        .child(listed.take()),
                ),
        )
        .child(dynamic(move || state_card(&carded)))
        .child(when(there, move || search(asked, go.clone())))
        .child(locked(desk))
        .child(stage().pointer_events(PointerEvents::BoxNone).child(head(desk)))
}

fn head(desk: &Desk) -> impl IntoElement + use<> {
    let (name, route, cut, locked) = (desk.name.clone(), desk.route.clone(), desk.cut, desk.choice.locked);
    let (whole, desk) = (desk, desk.clone());
    let title = view()
        .flex_1()
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(text(name).number_of_lines(1).text_size(px(16.0)).font_weight(FontWeight::SEMIBOLD).text_color(WHITE))
        .child(
            text(move || if cut.with(Option::is_some) { t!("desk.lost") } else { route.get() })
                .number_of_lines(1)
                .text_size(px(13.0))
                .text_color(GRAY),
        );
    let menu = menu(22.5)
        .items(move || {
            vec![
                MenuButtonItem::new("lock", t!("desk.lock")).icon("lock").disabled(locked.get()),
                MenuButtonItem::section("", [MenuButtonItem::new("again", t!("common.reconnect")).icon("arrow.clockwise")]),
            ]
        })
        .accessibility_label(|| Some(t!("common.more").into()))
        .on_select(move |what: &SharedString| match &**what {
            "lock" => desk.locks(),
            _ => desk.turn.update(|turn| *turn += 1),
        })
        .child(knob(DOTS, "common.more", 45.0, || false));
    bar(whole, false, title, menu)
}

/// The field at the lower edge. It is as wide as there is room for while
/// somebody writes in it.
fn search(asked: Signal<String>, go: impl Fn() + Clone + 'static) -> impl IntoElement {
    let field = element_ref();
    let capsule = element_ref();
    let on = signal(false);
    let turn = {
        let capsule = capsule.clone();
        move |now: bool| {
            if on.get_untracked() != now {
                capsule.animate_layout(moves(0.36, 0.86));
                on.set(now);
            }
        }
    };
    let (focused, left) = (turn.clone(), turn);
    let wide = move || {
        let whole = (room() - 2.0 * SIDES).min(560.0);
        if on.get() || asked.with(|asked| !asked.is_empty()) { whole } else { whole.min(224.0) }
    };
    stage().pointer_events(PointerEvents::BoxNone).child(
        view()
            .absolute()
            .left_0()
            .right_0()
            .bottom(|| px(if keyboard_height() > px(0.0) { 10.0 } else { safe_area().bottom.0.max(14.0) }))
            .mb_keyboard()
            .items_center()
            .pointer_events(PointerEvents::BoxNone)
            .child(
                view()
                    .element_ref(&capsule)
                    .w(move || px(wide()))
                    .h(px(46.0))
                    .rounded(px(23.0))
                    .overflow_hidden()
                    .flex_row()
                    .items_center()
                    .gap(px(9.0))
                    .pl(px(15.0))
                    .backdrop_blur(px(20.0))
                    .glass_effect(GlassEffect::Regular.interactive())
                    .bg(rgba(0x464B5A99))
                    .child(icon(SEARCH, 18.0, GRAY))
                    .child(
                        input()
                            .element_ref(&field)
                            .value(move || asked.get())
                            .on_change(move |text: &str| asked.set(text.to_owned()))
                            .on_focus(move || focused(true))
                            .on_blur(move || left(false))
                            .on_submit(move |_: &str| go())
                            .placeholder(|| t!("desk.find"))
                            .placeholder_color(rgb(0xB9BCC6))
                            .label(|| t!("desk.find"))
                            .return_key_type(ReturnKeyType::Go)
                            .auto_capitalize(AutoCapitalize::None)
                            .auto_correct(false)
                            .flex_1()
                            .h(px(46.0))
                            .text_size(px(16.0))
                            .text_color(WHITE),
                    )
                    .child(when(move || asked.with(|asked| !asked.is_empty()), move || {
                        view()
                            .size(px(46.0))
                            .items_center()
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label(|| t!("desk.find.clear"))
                            .on_press(move || asked.set(String::new()))
                            .child(icon(CLOSE, 15.0, GRAY))
                    })),
            ),
    )
}

/// Over everything but the way out while the computer is locked: nobody can
/// see or do anything there from here.
pub fn locked(desk: &Desk) -> impl IntoElement + use<> {
    let (locked, computer) = (desk.choice.locked, desk.computer.clone());
    when(move || locked.get(), move || {
        let computer = computer.clone();
        view()
            .absolute()
            .inset_0()
            .bg(rgba(0x0C0D10EB))
            .items_center()
            .justify_center()
            .px(px(40.0))
            .child(icon(LOCK, 34.0, WHITE))
            .child(
                text(|| t!("desk.locked"))
                    .mt(px(14.0))
                    .text_center()
                    .text_size(px(19.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(WHITE),
            )
            .child(
                text(|| t!("desk.locked.how"))
                    .mt(px(6.0))
                    .max_w(px(330.0))
                    .text_center()
                    .text_size(px(15.0))
                    .line_height(px(22.0))
                    .text_color(GRAY),
            )
            .child(
                view()
                    .mt(px(20.0))
                    .h(px(46.0))
                    .px(px(24.0))
                    .rounded(px(23.0))
                    .items_center()
                    .justify_center()
                    .bg(rgba(0xFFFFFF2B))
                    .active(|s| s.opacity(0.6))
                    .role(AccessibilityRole::Button)
                    .on_press(move || {
                        buzz();
                        store::leave_desk(&computer);
                    })
                    .child(text(|| t!("desk.locked.go")).text_size(px(16.0)).font_weight(FontWeight::MEDIUM).text_color(WHITE)),
            )
    })
}

#[cfg(test)]
mod tests {
    use comet_link::wire::Area;

    use super::*;

    fn window(id: u32, app: &str, title: &str) -> Window {
        Window { id, app: format!("/{app}"), name: app.into(), title: title.into(), place: Area { x: 0.0, y: 0.0, wide: 800.0, high: 600.0 } }
    }

    fn app(name: &str, dock: bool, open: bool) -> App {
        App { id: format!("/{name}"), name: name.into(), open, dock }
    }

    #[test]
    fn windows_stay_where_they_are_while_one_looks() {
        let open = [window(3, "Maps", ""), window(1, "Letters", ""), window(4, "Letters", "")];
        assert_eq!(ordered(&[], &open), [3, 1, 4]);
        // Two is closed, and four is new; that three came to the front moves nothing.
        assert_eq!(ordered(&[1, 2, 3], &open), [1, 3, 4]);
    }

    #[test]
    fn other_applications_have_no_window() {
        let windows = [window(1, "Letters", "Inbox")];
        let apps = [app("Letters", true, true), app("Maps", true, false), app("Music", false, true), app("Chess", false, false)];
        let names = |all| others(&apps, &windows, all).into_iter().map(|app| app.name).collect::<Vec<_>>();
        assert_eq!(names(false), ["Maps", "Music"]);
        assert_eq!(names(true), ["Maps", "Music", "Chess"]);
    }

    #[test]
    fn a_word_is_looked_for_in_title_and_name() {
        assert!(hears("", &["Inbox"]));
        assert!(hears("box", &["Inbox", "Letters"]));
        assert!(hears("lett", &["Inbox", "Letters"]));
        assert!(!hears("maps", &["Inbox", "Letters"]));
        assert_eq!(title(&window(1, "Letters", " ")), "Letters");
    }
}
