//! The phone as a display of the computer: it has the phone's shape, the
//! windows that are used come onto it, and one strip along the lower edge has
//! all there is to do.

use comet_link::wire::{App, DeskDoes};

use super::{
    choose::{Sight, face, hops, others},
    one::emblem,
    *,
};

/// How wide the display is, in points of the computer: with larger letters,
/// or with more on it. macOS makes none with sharp letters under 528.
const LARGE: f32 = 540.0;
const MORE: f32 = 585.0;
/// The strip, and what is free over it.
const HIGH: f32 = 58.0;
const OVER: f32 = 18.0;
/// A window's icon in it, and what is between two.
const CELL: f32 = 46.0;
const BETWEEN: f32 = 2.0;
/// The computer brings a window to the front in much less.
const BRINGS: Duration = Duration::from_secs(3);

/// How the phone is filled.
#[derive(Clone, Copy)]
pub struct Full {
    /// The windows on the phone's display, the front one first.
    pub holds: Signal<Vec<u32>>,
    /// The one that was asked for, until it is in front.
    mine: Signal<Option<u32>>,
    more: Signal<bool>,
}

impl Full {
    pub fn new() -> Self {
        Self { holds: signal(Vec::new()), mine: signal(None), more: signal(false) }
    }

    /// The window in front, or about to be.
    pub fn front(&self) -> Option<u32> {
        self.mine.get().or_else(|| self.holds.with(|holds| holds.first().copied()))
    }
}

/// The display for a room of this size, of which the strip and what is below
/// it take the lower `under`: its size, and how much of that is covered.
fn asks((wide, high): (f32, f32), under: f32, more: bool) -> ((f64, f64), f64) {
    let across = wide.max(if more { MORE } else { LARGE }).round();
    let scale = across / wide.max(1.0);
    ((f64::from(across), f64::from((high * scale).round())), f64::from((under * scale).round()))
}

/// How far the strip is from the lower edge.
fn foot() -> f32 {
    (safe_area().bottom.0 - 6.0).max(8.0)
}

impl Desk {
    /// The phone is a display of its own there.
    pub(super) fn is_full(&self) -> bool {
        matches!(self.choice.look.get(), Look::Phone { .. })
    }

    /// What the computer is asked for to fill the phone.
    pub(super) fn filled(&self) -> Look {
        let full = self.full;
        untracked(|| {
            let (w, h) = (win().width.0, win().height.0);
            // As it is when the phone stands: it is turned back soon.
            let room = if flat() { (h, w - sides()) } else { (w, h - top_edge()) };
            let (size, under) = asks(room, foot() + HIGH + OVER, full.more.get());
            Look::Phone { size, under, split: false }
        })
    }

    /// The windows on the phone's display are these now.
    pub(super) fn holds(&self, holds: Vec<u32>) {
        let (choice, full) = (self.choice, self.full);
        let front = holds.first().copied();
        let new = full.holds.with_untracked(|was| was.first().copied()) != front;
        full.holds.set(holds);
        if full.mine.get_untracked() == front {
            full.mine.set(None);
        }
        let opened = choice.opening.with_untracked(|app| app.clone());
        let has = |app: String| full.holds.with_untracked(|holds| holds.iter().any(|id| choice.of(*id).is_some_and(|w| w.app == app)));
        if opened.is_some_and(has) {
            choice.opening.set(None);
        }
        if new {
            self.menus();
        }
    }

    /// Brings a window to the front of the phone's display.
    fn brings(&self, id: u32) {
        let mine = self.full.mine;
        if untracked(|| self.full.front()) == Some(id) || !self.is_there() {
            return;
        }
        buzz();
        mine.set(Some(id));
        self.send(ScreenInput::Ask(DeskDoes::Bring { window: id }));
        // If nothing came of it, what shows is what counts.
        spawn(async move {
            timer(BRINGS).await;
            if mine.get_untracked() == Some(id) {
                mine.set(None);
            }
        });
    }

    /// Goes on in another shape.
    fn letters(&self, more: bool) {
        if self.full.more.get_untracked() != more && self.is_there() {
            self.full.more.set(more);
            self.goes(Sight::Phone);
        }
    }
}

/// The way out while there is no picture, and so no strip.
pub fn head(desk: &Desk) -> impl IntoElement + use<> {
    let (name, route, turn) = (desk.name.clone(), desk.route.clone(), desk.turn);
    let title = view()
        .flex_1()
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(text(name).number_of_lines(1).text_size(px(16.0)).font_weight(FontWeight::SEMIBOLD).text_color(WHITE))
        .child(text(move || route.get()).number_of_lines(1).text_size(px(13.0)).text_color(GRAY));
    let menu = menu(22.5)
        .items(|| vec![MenuButtonItem::new("again", t!("common.reconnect")).icon("arrow.clockwise")])
        .accessibility_label(|| Some(t!("common.more").into()))
        .on_select(move |_: &SharedString| turn.update(|turn| *turn += 1))
        .child(knob(DOTS, "common.more", 45.0, || false));
    bar(desk, true, title, menu)
}

/// A place to touch in the strip.
fn button(src: ImageAsset, label: &'static str, flat: bool, long: f32) -> View {
    let (wide, high) = if flat { (48.0, long) } else { (long, 48.0) };
    view()
        .w(px(wide))
        .h(px(high))
        .rounded(px(22.0))
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.5))
        .role(AccessibilityRole::Button)
        .label(move || t!(label))
        .child(icon(src, 21.0, WHITE))
}

/// The strip along the lower edge, or at the side of a phone that lies: the
/// way out, all windows, and what one types with.
pub fn controls(desk: Desk, keys: Keys, flat: bool) -> impl IntoElement + use<> {
    let (covers, seen, typing, out) = (keys.clone(), keys.clone(), keys.clone(), desk.clone());
    let strip = view()
        .absolute()
        .p(px(5.0))
        .rounded(px(HIGH / 2.0))
        .items_center()
        .overflow_hidden()
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular)
        .bg(rgba(0x34374499))
        .pointer_events(move || if covers.covers() { PointerEvents::None } else { PointerEvents::Auto })
        .opacity(move || if seen.covers() { 0.0_f32 } else { 1.0 })
        .transition_opacity()
        .duration(180.0);
    let strip = if flat {
        strip.flex_col().left(px((sides() - 4.0).max(6.0))).top(px(8.0)).bottom(px(safe_area().bottom.0.max(8.0))).w(px(HIGH))
    } else {
        strip.flex_row().left(px(12.0)).right(px(12.0)).bottom(px(foot())).h(px(HIGH))
    };
    let line = view().bg(rgba(0xFFFFFF3D)).m(px(3.0));
    let line = if flat { line.h(px(1.0)).w(px(28.0)) } else { line.w(px(1.0)).h(px(28.0)) };
    stage()
        .pointer_events(PointerEvents::BoxNone)
        .child(
            strip
                .child(button(BACK, "common.back", flat, 38.0).on_press(move || {
                    buzz();
                    out.closes();
                }))
                .child(reel(&desk, flat))
                .child(line)
                .child(button(KEYBOARD, "common.keyboard", flat, 44.0).on_press(move || typing.turn()))
                .child(more(&desk, keys.on_row, flat)),
        )
        .child(row(desk, keys, flat))
}

/// All windows of the computer. Those on the phone's display have a dot.
fn reel(desk: &Desk, flat: bool) -> View {
    let (choice, full) = (desk.choice, desk.full);
    let track = element_ref();
    let first = stored(true);
    {
        let track = track.clone();
        effect(move || {
            let Some(front) = full.front() else { return };
            let Some(at) = choice.order.with(|all| all.iter().position(|id| *id == front)) else { return };
            // In sight, with its neighbours at both sides.
            let long = untracked(|| if flat { win().height.0 - 174.0 } else { win().width.0 - 174.0 });
            let start = (at as f32 * (CELL + BETWEEN) + 8.0 - (long - CELL) / 2.0).max(0.0);
            let (track, glides) = (track.clone(), !first.with(|first| std::mem::replace(first, false)));
            spawn(async move { track.scroll_to_offset(px(start), glides) });
        });
    }
    // What is about to open goes behind the others, and that is where to look.
    {
        let track = track.clone();
        effect(move || {
            if choice.opening.with(Option::is_some) {
                let end = choice.order.with_untracked(Vec::len) as f32 * (CELL + BETWEEN);
                let track = track.clone();
                spawn(async move { track.scroll_to_offset(px(end), true) });
            }
        });
    }
    let (cells, plus) = (desk.clone(), desk.clone());
    let cells = view()
        .items_center()
        .gap(px(BETWEEN))
        .child(each(move || choice.order.get(), |id| *id, move |id, _| cell(&cells, id.get_untracked())))
        .child(dynamic(move || choice.opening.get().map(|app| coming(choice, app))))
        .child(adds(&plus));
    let list = scroll().element_ref(&track).scrollbar(ScrollbarSetting::Hidden);
    if flat {
        view().flex_1().w(px(48.0)).overflow_hidden().child(list.flex_1().child(cells.flex_col().py(px(8.0))))
    } else {
        fades(list.horizontal().h(px(50.0)).child(cells.flex_row().pl(px(8.0)).pr(px(26.0)))).rounded(px(15.0))
    }
}

fn cell(desk: &Desk, id: u32) -> View {
    let (choice, full, desk) = (desk.choice, desk.full, desk.clone());
    let lit = computed(move || full.front() == Some(id));
    let here = computed(move || full.holds.with(|holds| holds.contains(&id)));
    view()
        .w(px(CELL))
        .h(px(50.0))
        .rounded(px(15.0))
        .items_center()
        .justify_center()
        .bg(move || if lit.get() { rgba(0xFFFFFF2B) } else { rgba(0xFFFFFF00) })
        .active(|s| s.opacity(0.6))
        .role(AccessibilityRole::Button)
        .label(move || choice.of(id).as_ref().map(title).unwrap_or_default())
        .on_press(move || desk.brings(id))
        .child(emblem(choice, id, 34.0, choice.order))
        .child(when(move || here.get(), || {
            view().absolute().left(px(CELL / 2.0 - 2.0)).bottom(px(1.5)).size(px(4.0)).rounded(px(2.0)).bg(WHITE)
        }))
}

/// An application that is about to have a window here.
fn coming(choice: Choice, app: String) -> View {
    let high = animated_value(0.0);
    hops(high, || true, -9.0);
    let name = choice.called(&app);
    view()
        .w(px(CELL))
        .h(px(50.0))
        .items_center()
        .justify_center()
        .child(view().bind_translate_y(&high).child(face(choice, app, name, 34.0)))
}

/// Opens an application that has no window yet.
fn adds(desk: &Desk) -> impl IntoElement + use<> {
    let (choice, desk) = (desk.choice, desk.clone());
    let apps = move || choice.apps.with(|apps| choice.windows.with(|windows| others(apps, windows, false)));
    menu(22.0)
        .items(move || {
            let line = |app: App| MenuButtonItem::new(app.id, app.name);
            vec![MenuButtonItem::section(t!("desk.app.open"), apps().into_iter().map(line).collect::<Vec<_>>())]
        })
        .accessibility_label(|| Some(t!("desk.app.open").into()))
        .on_select(move |what: &SharedString| {
            if let Some(app) = choice.apps.with_untracked(|apps| apps.iter().find(|app| *app.id == **what).cloned()) {
                desk.launches(&app);
            }
        })
        .child(button(PLUS, "desk.app.open", false, CELL))
}

fn more(desk: &Desk, on_row: Signal<bool>, flat: bool) -> impl IntoElement + use<> {
    let (choice, full, desk) = (desk.choice, desk.full, desk.clone());
    menu(22.0)
        .items(move || {
            let mut items = Vec::new();
            items.extend(one::menu_of(choice, full.front()));
            items.push(MenuButtonItem::section(
                "",
                [
                    MenuButtonItem::new("keys", t!("desk.shortcuts")).icon("command").checked(on_row.get()),
                    MenuButtonItem::new("paste", t!("desk.paste", device = device())).icon("doc.on.clipboard"),
                ],
            ));
            let more = full.more.get();
            let sizes = [
                MenuButtonItem::new("large", t!("desk.text.large")).checked(!more),
                MenuButtonItem::new("small", t!("desk.text.more")).checked(more),
            ];
            items.push(MenuButtonItem::section(t!("desk.text"), sizes).single_selection(true));
            items
        })
        .accessibility_label(|| Some(t!("common.more").into()))
        .on_select(move |what: &SharedString| match &**what {
            "keys" => on_row.update(|on| *on = !*on),
            "large" | "small" => desk.letters(&**what == "small"),
            _ if desk.stuck() => {}
            "paste" => desk.pastes(),
            other => {
                if let Some(path) = other.strip_prefix("pick ") {
                    desk.picks(path);
                }
            }
        })
        .child(button(DOTS, "common.more", flat, 44.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_has_the_shape_of_the_phone() {
        // An iPhone 13 Pro without its upper edge: two sizes, and the second
        // has a pixel for each of the phone's.
        assert_eq!(asks((390.0, 797.0), 104.0, false), ((540.0, 1104.0), 144.0));
        assert_eq!(asks((390.0, 797.0), 104.0, true), ((585.0, 1196.0), 156.0));
        // One that is wider than that is as it is.
        assert_eq!(asks((744.0, 1100.0), 92.0, false), ((744.0, 1100.0), 92.0));
    }
}
