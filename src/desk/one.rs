//! One window by itself. It is fitted into the room between the title and
//! the buttons, a finger touches what it shows, and the others that were
//! looked at are one tap away.

use comet_link::wire::{Area, DeskDoes, Field, Item, Window};
use comet_screen::room::{Extent, Room};

use super::{
    choose::{Sight, face},
    *,
};

/// A program that is narrower than this hides half of what it is for.
const NARROWEST: f32 = 500.0;
/// The title takes this from the upper edge of the safe area, the buttons
/// that from the lower one.
const HEAD: f32 = 58.0;
const FOOT: f32 = 62.0;
/// The row of keys, with what is free under and over it.
const ROW: f32 = 114.0;
/// A tap that was not answered by now is shown to be on its way.
const LATE: Duration = Duration::from_millis(250);
/// What gets the keyboard so soon after a tap was meant by it.
const MEANT: Duration = Duration::from_millis(1200);
/// A menu bar is asked for again when it is older than this.
const OLD: Duration = Duration::from_secs(10);
/// A finger that holds drags only once it went this far.
const DRAGS: f32 = 6.0;
/// A window's mark in the dock, and how many of them show at once.
const MARK: f32 = 44.0;
const MARKS: f32 = 3.5;

type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Ring {
    id: u32,
    /// Where the finger was; nowhere if nobody is to see it.
    at: Option<Point>,
    missed: bool,
}

/// How a window is held.
#[derive(Clone, Copy)]
pub struct One {
    /// Goes up when something to write in was touched.
    pub raise: Signal<u32>,
    /// Taps without an answer, in their order.
    rings: Signal<Vec<Ring>>,
    count: Stored<u32>,
    room: Stored<Room>,
    /// The last tap: when, and where in the window.
    tapped: Stored<Option<(Instant, Point)>>,
    /// Whether the keyboard writes there, and where.
    writes: Stored<(bool, Option<Area>)>,
    /// Where a finger took hold, and whether it drags since.
    grip: Stored<Option<(Point, bool)>>,
    /// What the finger on the glass scrolls there, rather than the window
    /// here.
    scrolls: Stored<bool>,
    asked: Stored<Option<Instant>>,
}

impl One {
    pub fn new() -> Self {
        Self {
            raise: signal(0),
            rings: signal(Vec::new()),
            count: stored(0),
            room: stored(Room::new(0.0, 0.0, 1.0, 1.0)),
            tapped: stored(None),
            writes: stored((false, None)),
            grip: stored(None),
            scrolls: stored(false),
            asked: stored(None),
        }
    }

    /// Another window shows: what was known is of the one before. Its taps
    /// are still answered, one after the other.
    pub fn anew(&self) {
        self.rings.update(|all| all.iter_mut().for_each(|ring| ring.at = None));
        self.tapped.with(|at| *at = None);
        self.writes.with(|at| *at = (false, None));
        self.grip.with(|at| *at = None);
        self.room.with(|room| (room.zoom, room.mid) = (1.0, None));
    }

    /// A new connection answers nothing of the one before.
    pub fn forgets(&self) {
        self.rings.set(Vec::new());
    }

    /// Fingers come down.
    pub fn begins(&self) {
        self.scrolls.with(|on| *on = false);
    }

    /// A tap is on its way.
    pub fn taps(&self, at: Option<Point>) {
        let id = self.count.with(|n| {
            *n += 1;
            *n
        });
        self.rings.update(|all| all.push(Ring { id, at, missed: false }));
    }

    fn drops(&self, id: u32) {
        self.rings.update(|all| all.retain(|ring| ring.id != id));
    }
}

/// How large a window is asked to be for a room of this size: as large as it
/// may be with letters that can be read, in the shape of the room.
fn asks((wide, high): (f32, f32)) -> (f64, f64) {
    let at_least = wide.max(NARROWEST);
    (f64::from(at_least.round()), f64::from((at_least * high / wide.max(1.0)).round()))
}

impl Desk {
    /// Where the window goes, with nothing over its lower part.
    fn place(&self) -> Room {
        let (w, h) = (win().width.0, win().height.0);
        if flat() {
            return Room::new(sides() + SIDE, 0.0, room() - 2.0 * SIDE, h);
        }
        if self.is_full() {
            // The computer may end its display over the strip.
            return Room { hangs: true, ..Room::new(0.0, top_edge(), w, h - top_edge()) };
        }
        let top = top_edge() + HEAD;
        if on_mac() {
            return Room::new(8.0, top, w - 16.0, h - top - 8.0);
        }
        Room::new(6.0, top, w - 12.0, h - top - safe_area().bottom.0 - FOOT)
    }

    /// The size a window is to have to be looked at here; none if it keeps
    /// its own.
    pub(super) fn room_of(&self, id: u32) -> Option<(f64, f64)> {
        if on_mac() || self.choice.own.with_untracked(|own| own.contains(&id)) {
            return None;
        }
        untracked(|| {
            if flat() {
                // As it is when the phone stands: it is turned back soon.
                let (short, long) = (win().height.0, win().width.0);
                return Some(asks((short - 12.0, long - 2.0 * (HEAD + FOOT))));
            }
            let room = self.place();
            Some(asks((room.wide, room.high)))
        })
    }

    /// Fits the window into the room there is.
    pub(super) fn refit(&self, now: bool) {
        let place = untracked(|| self.place());
        let room = self.one.room.with(|room| {
            *room = Room { low: room.low, zoom: room.zoom, mid: room.mid, ..place };
            *room
        });
        self.glass.fit(room, now);
    }

    /// The keyboard or the row of keys covers its lower part. It keeps its
    /// size, and what is written in stays in sight.
    pub(super) fn gives_way(&self, keyboard: f32, row: bool) {
        let bottom = safe_area().bottom.0;
        let free = if flat() || untracked(|| self.is_full()) { 0.0 } else { bottom + FOOT };
        let covered = match (keyboard > 0.0, row) {
            (true, _) => keyboard + FOOT,
            (_, true) => bottom + ROW,
            _ => 0.0,
        };
        let low = (covered - free).max(0.0);
        if self.one.room.with(|room| std::mem::replace(&mut room.low, low)) == low {
            return;
        }
        if low > 0.0 {
            let caret = self.one.writes.with(|writes| writes.1).map(|at| middle_of(&at));
            if let Some(mid) = caret.or_else(|| self.one.tapped.with(|tap| tap.map(|(_, at)| at))) {
                self.one.room.with(|room| room.mid = Some(mid));
            }
        }
        self.refit(false);
    }

    /// Something else has the keyboard there, or it is written elsewhere.
    pub(super) fn writes(&self, field: Field) {
        if !untracked(|| self.is_one()) {
            return;
        }
        self.one.writes.with(|writes| *writes = (field.writes, field.caret));
        let meant = self.one.tapped.with(|tap| tap.is_some_and(|(at, _)| at.elapsed() < MEANT));
        if field.writes && meant {
            self.raises();
        }
        // The line that is written in must not go behind the keyboard.
        let Some(caret) = field.caret.filter(|_| self.one.room.with(|room| room.low > 0.0 || room.zoom > 1.0)) else { return };
        let hidden = self.one.room.with(|room| {
            let place = self.glass.place();
            let (x, y) = middle_of(&caret);
            let (x, y) = (place.x + x * place.scale, place.y + y * place.scale);
            let edge = 14.0;
            let sees = x > room.x + edge && x < room.x + room.wide - edge && y > room.y + edge && y < room.y + room.high - room.low - edge;
            if !sees {
                room.mid = Some(middle_of(&caret));
            }
            !sees
        });
        if hidden {
            self.refit(false);
        }
    }

    fn raises(&self) {
        // A Mac has its keyboard at hand.
        if !on_mac() {
            self.one.raise.update(|n| *n += 1);
        }
    }

    /// The oldest tap got there, or did not.
    pub(super) fn answered(&self, hit: bool) {
        let one = self.one;
        let Some(ring) = one.rings.with_untracked(|all| all.iter().find(|ring| !ring.missed).copied()) else { return };
        if hit || ring.at.is_none() {
            one.drops(ring.id);
        } else {
            one.rings.update(|all| all.iter_mut().filter(|other| other.id == ring.id).for_each(|ring| ring.missed = true));
        }
        // What has the keyboard already says nothing new when it is touched.
        let (writes, caret) = one.writes.get();
        let near = |at: Point| caret.is_some_and(|caret| (middle_of(&caret).1 - at.1).abs() < (caret.high as f32).max(18.0));
        if hit && writes && untracked(|| self.is_one()) && one.tapped.with(|tap| tap.is_some_and(|(_, at)| near(at))) {
            self.raises();
        }
    }

    /// A finger rests on the window. If it moves on it drags what is there,
    /// if it does not it is a right click.
    pub(super) fn grips(&self, at: Point) {
        self.one.grip.with(|grip| *grip = Some((at, false)));
    }

    /// `at` is the middle of the fingers.
    pub(super) fn touches(&self, act: Act, at: Option<Point>) {
        let one = self.one;
        let Some(seen) = self.glass.extent() else { return };
        match act {
            Act::Tap { fingers, at } => {
                let (x, y) = self.under(at);
                if !self.is_on((x, y)) {
                    return;
                }
                if self.cut.with_untracked(Option::is_none) {
                    self.glass.point(x, y);
                    one.tapped.with(|tap| *tap = Some((Instant::now(), (x, y))));
                    one.taps(Some(at));
                }
                self.click(if fingers > 1 { 4 } else { 1 });
                if one.asked.get().is_some_and(|asked| asked.elapsed() > OLD) {
                    self.menus();
                }
            }
            Act::Scroll { by } => self.scrolls(by, at, seen),
            Act::Fling { speed } if one.scrolls.get() => {
                let far = 1.0 / self.glass.place().scale;
                let (dx, dy) = (speed.0 * far, speed.1 * far);
                self.flung.with(|f| *f = Some(Fling::new((dx.into(), dy.into()), Instant::now())));
                self.send(ScreenInput::Fling { dx, dy });
            }
            Act::Fling { .. } => {}
            Act::Zoom { by, at } => {
                let room = one.room.with(|room| {
                    room.spread(by, at, seen);
                    *room
                });
                self.glass.fit(room, true);
            }
            Act::Move { at, .. } => {
                let Some((from, drags)) = one.grip.get() else { return };
                if !drags {
                    if (at.0 - from.0).hypot(at.1 - from.1) < DRAGS {
                        return;
                    }
                    one.grip.with(|grip| *grip = Some((from, true)));
                    let (x, y) = self.under(from);
                    self.move_to(x, y, 0);
                    self.move_to(x, y, 1);
                }
                let (x, y) = self.under(at);
                self.move_to(x, y, 1);
            }
            Act::Release => match one.grip.with(Option::take) {
                Some((_, true)) => self.pointer(0),
                Some((at, false)) => {
                    let (x, y) = self.under(at);
                    if self.is_on((x, y)) && !self.stuck() {
                        self.glass.point(x, y);
                        one.taps(Some(at));
                        self.click(4);
                    }
                }
                None => {}
            },
        }
    }

    /// The window itself moves first if it is larger than its room; the rest
    /// is for what it shows, which goes exactly as far as the finger.
    fn scrolls(&self, by: Point, at: Option<Point>, seen: Extent) {
        let one = self.one;
        let (rest, room) = one.room.with(|room| {
            let rest = if room.is_loose(seen) { room.push(by, seen) } else { by };
            (rest, *room)
        });
        if rest != by {
            self.glass.fit(room, true);
        }
        if rest.0.abs() < 0.01 && rest.1.abs() < 0.01 {
            return;
        }
        if !one.scrolls.with(|on| std::mem::replace(on, true))
            && let Some(at) = at
        {
            let (x, y) = self.under(at);
            self.move_to(x, y, 0);
        }
        let far = 1.0 / self.glass.place().scale;
        self.send(ScreenInput::Wheel { dx: rest.0 * far, dy: rest.1 * far });
    }

    /// The window is as the phone, or as it was on the computer.
    fn sizes(&self, own: bool) {
        let choice = self.choice;
        let Look::Window { id, .. } = choice.look.get_untracked() else { return };
        if choice.own.with_untracked(|all| all.contains(&id)) == own {
            return;
        }
        choice.own.update(|all| _ = if own { all.insert(id) } else { all.remove(&id) });
        self.one.room.with(|room| (room.zoom, room.mid) = (1.0, None));
        self.goes(Sight::Window(id));
    }

    /// Asks for the menu bar of the window that shows.
    pub(super) fn menus(&self) {
        let window = match self.choice.look.get_untracked() {
            Look::Window { id, .. } => Some(id),
            Look::Phone { .. } => self.full.holds.with_untracked(|holds| holds.first().copied()),
            _ => None,
        };
        if let Some(window) = window {
            self.one.asked.with(|asked| *asked = Some(Instant::now()));
            self.send(ScreenInput::Ask(DeskDoes::Menus { window }));
        }
    }

    /// Chooses what lies there in the menu bar.
    pub(super) fn picks(&self, path: &str) {
        let Some((window, menus)) = self.choice.menus.get_untracked() else { return };
        let path: Vec<u32> = path.split('.').filter_map(|at| at.parse().ok()).collect();
        let Some(title) = named(&menus, &path) else { return };
        self.send(ScreenInput::Ask(DeskDoes::Pick { window, path, title }));
        // What is checked or grey may be another one now.
        let desk = self.clone();
        spawn(async move {
            timer(Duration::from_millis(700)).await;
            desk.menus();
        });
    }
}

fn middle_of(area: &Area) -> Point {
    ((area.x + area.wide / 2.0) as f32, (area.y + area.high / 2.0) as f32)
}

/// What is written there in the menus.
fn named(items: &[Item], path: &[u32]) -> Option<String> {
    let (at, more) = path.split_first()?;
    let item = items.get(usize::try_from(*at).ok()?)?;
    if more.is_empty() { Some(item.title.clone()) } else { named(&item.items, more) }
}

/// A menu of the computer as one of the phone: its lines part it into groups.
fn listed(items: &[Item], path: &str) -> Vec<MenuButtonItem> {
    let mut groups = vec![Vec::new()];
    for (at, item) in items.iter().enumerate() {
        if item.title.is_empty() {
            groups.push(Vec::new());
            continue;
        }
        let path = if path.is_empty() { at.to_string() } else { format!("{path}.{at}") };
        let line = if item.items.is_empty() {
            let line = MenuButtonItem::new(format!("pick {path}"), item.title.clone()).checked(item.checked);
            if item.keys.is_empty() { line } else { line.subtitle(item.keys.clone()) }
        } else {
            MenuButtonItem::submenu(item.title.clone(), listed(&item.items, &path))
        };
        if let Some(group) = groups.last_mut() {
            group.push(line.disabled(item.dim));
        }
    }
    groups.retain(|group| !group.is_empty());
    if groups.len() < 2 {
        return groups.pop().unwrap_or_default();
    }
    groups.into_iter().map(|group| MenuButtonItem::section("", group)).collect()
}

/// The menu bar of that window, if it is known.
pub fn menu_of(choice: Choice, window: Option<u32>) -> Option<MenuButtonItem> {
    let window = choice.of(window?)?;
    choice.menus.with(|menus| {
        let (_, menus) = menus.as_ref().filter(|(of, menus)| *of == window.id && !menus.is_empty())?;
        Some(MenuButtonItem::submenu(t!("desk.menus", name = window.name), listed(menus, "")).icon("menubar.rectangle"))
    })
}

/// Taps that are on their way for longer than one waits without a thought.
pub fn rings(desk: &Desk) -> impl IntoElement + use<> {
    let one = desk.one;
    stage().pointer_events(PointerEvents::None).child(each(
        move || one.rings.with(|all| all.iter().filter(|ring| ring.at.is_some()).copied().collect::<Vec<_>>()),
        |ring| ring.id,
        move |ring, _| {
            let Ring { id, at, .. } = ring.get_untracked();
            let (x, y) = at.unwrap_or_default();
            let (light, size, shake) = (animated_value(0.0), animated_value(0.7), animated_value(0.0));
            spawn(async move {
                timer(LATE).await;
                light.timing(1.0, 160.0, Easing::EaseOut);
                size.spring(1.0, spring(0.35, 0.7));
            });
            effect(move || {
                if !ring.with(|ring| ring.missed) {
                    return;
                }
                spawn(async move {
                    light.timing(1.0, 80.0, Easing::EaseOut);
                    for to in [-7.0, 6.0, -4.0, 0.0] {
                        shake.timing(to, 60.0, Easing::EaseInOut).await;
                    }
                    light.timing(0.0, 260.0, Easing::EaseIn).await;
                    one.drops(id);
                });
            });
            let color = move || if ring.with(|ring| ring.missed) { rgb(0xFF6961) } else { rgb(0xFFFFFF) };
            view()
                .absolute()
                .left(px(x - 18.0))
                .top(px(y - 18.0))
                .size(px(36.0))
                .rounded(px(18.0))
                .border(px(2.5))
                .border_color(color)
                .bg(rgba(0x0000002E))
                .bind_opacity(&light)
                .bind_scale(&size)
                .bind_translate_x(&shake)
        },
    ))
}

/// The window that is looked at, or about to be.
fn wished(choice: Choice) -> Option<Window> {
    match choice.look.get() {
        Look::Window { id, .. } => choice.of(id).or_else(|| choice.window.get().filter(|window| window.id == id)),
        _ => None,
    }
}

/// Over the upper edge: its name, which leads to the other windows, and what
/// can be done with it.
pub fn head(desk: &Desk) -> impl IntoElement + use<> {
    let (choice, route, cut) = (desk.choice, desk.route, desk.cut);
    let window = computed(move || wished(choice));
    let name = move || window.with(|window| window.as_ref().map(title).unwrap_or_default());
    let to = desk.clone();
    let windows = move || {
        let now = window.with(|window| window.as_ref().map(|window| window.id));
        let rows = choice.order.get().into_iter().filter_map(|id| choice.of(id)).map(|window| {
            let line = MenuButtonItem::new(window.id.to_string(), title(&window)).checked(now == Some(window.id));
            if title(&window) == window.name { line } else { line.subtitle(window.name.clone()) }
        });
        vec![MenuButtonItem::section(t!("desk.switch"), rows.collect::<Vec<_>>()).single_selection(true)]
    };
    let titled = menu(12.0)
        .items(windows)
        .accessibility_label(|| Some(t!("desk.switch").into()))
        .flex_1()
        .on_select(move |what: &SharedString| {
            if let Ok(id) = what.parse() {
                to.opens(id);
            }
        })
        .child(
            view()
                .flex_1()
                .h(px(48.0))
                .px(px(10.0))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(9.0))
                .opacity(|| if flat() { 0.0_f32 } else { 1.0 })
                .child(dynamic(move || {
                    let (app, name) =
                        window.with(|window| window.as_ref().map(|window| (window.app.clone(), window.name.clone()))).unwrap_or_default();
                    face(choice, app, name, 30.0)
                }))
                .child(
                    view()
                        .flex_shrink(1.0)
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    text(name)
                                        .flex_shrink(1.0)
                                        .number_of_lines(1)
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(WHITE),
                                )
                                .child(icon(DOWN, 12.0, GRAY)),
                        )
                        .child(
                            text(move || if cut.with(Option::is_some) { t!("desk.lost") } else { route.get() })
                                .number_of_lines(1)
                                .text_size(px(13.0))
                                .text_color(GRAY),
                        ),
                ),
        );
    let (whole, desk) = (desk, desk.clone());
    let menu = menu(22.5)
        .items(move || {
            let Some(window) = window.get() else { return Vec::new() };
            let mut items = Vec::new();
            items.extend(menu_of(choice, Some(window.id)));
            if !on_mac() {
                let own = choice.own.with(|own| own.contains(&window.id));
                items.push(
                    MenuButtonItem::section(
                        t!("desk.size"),
                        [
                            MenuButtonItem::new("fit", t!("desk.size.phone")).icon("iphone").checked(!own),
                            MenuButtonItem::new("own", t!("desk.size.own")).icon("macwindow").checked(own),
                        ],
                    )
                    .single_selection(true),
                );
            }
            items.push(MenuButtonItem::section(
                "",
                [
                    MenuButtonItem::new("paste", t!("desk.paste", device = device())).icon("doc.on.clipboard"),
                    MenuButtonItem::new("close", t!("desk.window.close")).icon("xmark").destructive(true),
                ],
            ));
            items
        })
        .accessibility_label(|| Some(t!("common.more").into()))
        .on_select(move |what: &SharedString| {
            if desk.stuck() {
                return;
            }
            match &**what {
                "fit" => desk.sizes(false),
                "own" => desk.sizes(true),
                "paste" => desk.pastes(),
                "close" => {
                    if let Look::Window { id: window, .. } = desk.choice.look.get_untracked() {
                        desk.send(ScreenInput::Ask(DeskDoes::Close { window }));
                    }
                }
                other => {
                    if let Some(path) = other.strip_prefix("pick ") {
                        desk.picks(path);
                    }
                }
            }
        })
        .child(knob(DOTS, "common.more", 45.0, || false));
    bar(whole, true, titled, menu)
}

/// Along the lower edge, or at the sides of a phone that lies: the windows
/// that were looked at, a way to more of them, and what one types with.
pub fn controls(desk: Desk, keys: Keys, flat: bool) -> impl IntoElement + use<> {
    let (covers, seen, out) = (keys.clone(), keys.clone(), desk.clone());
    let line = move || if flat { view().flex_col().items_center() } else { view().flex_row() };
    let edge = if flat { 5.0 } else { 16.0 };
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
                .child(dock(&desk, flat))
                .child(
                    line()
                        .gap(px(10.0))
                        .child(knob(PLUS, "desk.window.other", 48.0, || false).on_press(move || {
                            buzz();
                            out.closes();
                        }))
                        .child(keys.command())
                        .child(keys.keyboard()),
                ),
        )
        .child(row(desk, keys, flat))
}

fn dock(desk: &Desk, flat: bool) -> impl IntoElement + use<> {
    let choice = desk.choice;
    let track = element_ref();
    let slide = animated_value(0.0);
    let at = computed(move || match choice.look.get() {
        Look::Window { id, .. } => choice.visited.with(|all| all.iter().position(|other| *other == id)),
        _ => None,
    });
    let first = stored(true);
    {
        let track = track.clone();
        effect(move || {
            let Some(at) = at.get() else { return };
            let to = at as f32 * MARK;
            if first.with(|first| std::mem::replace(first, false)) {
                slide.set(to);
            } else {
                slide.spring(to, spring(0.42, 0.82));
            }
            // The one that shows is in sight, with some of its neighbours.
            let start = (to - MARK * (MARKS - 1.0) / 2.0).max(0.0);
            let track = track.clone();
            spawn(async move { track.scroll_to_offset(px(start), true) });
        });
    }
    let long = move || px(choice.visited.with(Vec::len).max(1) as f32 * MARK);
    let shown = move || px((choice.visited.with(Vec::len).max(1) as f32).min(MARKS) * MARK);
    let desk = desk.clone();
    let lit = view().absolute().w(px(MARK)).h(px(42.0)).rounded(px(21.0)).bg(rgba(0xFFFFFF33));
    let marks = view()
        .child(if flat { lit.bind_translate_y(&slide) } else { lit.bind_translate_x(&slide) })
        .child(each(move || choice.visited.get(), |id| *id, move |id, _| mark(&desk, id.get_untracked())));
    let marks = if flat { marks.flex_col().h(long) } else { marks.flex_row().w(long) };
    let list = scroll().element_ref(&track).scrollbar(ScrollbarSetting::Hidden);
    let list = if flat { list.w(px(MARK)).h(shown) } else { list.horizontal().h(px(42.0)).w(shown) };
    view()
        .p(px(3.0))
        .rounded(px(24.0))
        .overflow_hidden()
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular)
        .bg(rgba(0x464B5A99))
        .child(list.child(marks))
}

fn mark(desk: &Desk, id: u32) -> View {
    let (choice, desk) = (desk.choice, desk.clone());
    view()
        .w(px(MARK))
        .h(px(42.0))
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.6))
        .role(AccessibilityRole::Button)
        .label(move || choice.of(id).as_ref().map(title).unwrap_or_default())
        .on_press(move || desk.opens(id))
        .child(emblem(choice, id, 28.0, choice.visited))
}

/// The icon of a window's application, with the first letter of its title if
/// `among` these are others of the same.
pub fn emblem(choice: Choice, id: u32, size: f32, among: Signal<Vec<u32>>) -> View {
    let window = computed(move || choice.of(id));
    let name = move || window.with(|window| window.as_ref().map(title).unwrap_or_default());
    let twins = computed(move || {
        let Some(app) = window.with(|window| window.as_ref().map(|window| window.app.clone())) else { return false };
        among.with(|all| all.iter().filter_map(|id| choice.of(*id)).filter(|window| window.app == app).count() > 1)
    });
    let of = window.with_untracked(|window| window.as_ref().map(|window| (window.app.clone(), window.name.clone()))).unwrap_or_default();
    view()
        .size(px(size))
        .child(face(choice, of.0, of.1, size))
        .child(when(move || twins.get(), move || {
            view()
                .absolute()
                .right(px(-4.0))
                .bottom(px(-4.0))
                .h(px(15.0))
                .min_w(px(15.0))
                .px(px(3.0))
                .rounded(px(7.5))
                .items_center()
                .justify_center()
                .bg(rgb(0x3A3D47))
                .child(
                    text(move || name().chars().take(1).flat_map(char::to_uppercase).collect::<String>())
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(WHITE),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, items: Vec<Item>) -> Item {
        Item { title: title.into(), items, ..Item::default() }
    }

    #[test]
    fn a_window_gets_the_shape_of_the_phone() {
        // Narrow phones ask for more than they have, and show it smaller.
        assert_eq!(asks((378.0, 643.0)), (500.0, 851.0));
        assert_eq!(asks((700.0, 900.0)), (700.0, 900.0));
    }

    #[test]
    fn a_line_of_a_menu_is_found_by_its_way() {
        let menus = [
            item("File", vec![item("New", vec![]), item("", vec![]), item("Open Recent", vec![item("Notes", vec![])])]),
            item("Edit", vec![]),
        ];
        assert_eq!(named(&menus, &[0, 0]).as_deref(), Some("New"));
        assert_eq!(named(&menus, &[0, 2, 0]).as_deref(), Some("Notes"));
        assert_eq!(named(&menus, &[0, 3]), None);
        assert_eq!(named(&menus, &[]), None);
        // Two groups in "File", and two menus side by side.
        assert_eq!(listed(&menus, "").len(), 2);
        assert_eq!(listed(&menus[0].items, "0").len(), 2);
    }
}
