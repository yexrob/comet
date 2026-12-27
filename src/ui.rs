//! Colors, icons and the few controls every page uses (`design/DESIGN.md`).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use nsh_base::{MenuButtonElement, menu_button};
use nsh_core::{
    GlassEffect, Haptic,
    element::{AdaptiveColor, LayoutTransition, Spring},
    prelude::*,
};

use crate::words::t;

pub const GROUND: AdaptiveColor = AdaptiveColor::rgb(0xE8EAEE, 0x000000);
/// Behind a conversation.
pub const PAGE: AdaptiveColor = AdaptiveColor::rgb(0xFCFCFD, 0x0B0E14);
pub const CARD: AdaptiveColor = AdaptiveColor::rgb(0xFAFBFD, 0x1C1C1E);
/// A sheet over a page, and a card in it.
pub const SHEET: AdaptiveColor = AdaptiveColor::rgb(0xE8EAEE, 0x1C1C1E);
pub const SHEET_CARD: AdaptiveColor = AdaptiveColor::rgb(0xFAFBFD, 0x2C2C2E);
pub const SHEET_LINE: AdaptiveColor = AdaptiveColor::rgb(0xE0E2E7, 0x3D3D41);
pub const PRESSED: AdaptiveColor = AdaptiveColor::rgb(0xDCDEE3, 0x303034);
pub const INK: AdaptiveColor = AdaptiveColor::rgb(0x1B1B1E, 0xF5F5F7);
pub const INK2: AdaptiveColor = AdaptiveColor::rgb(0x5C5E64, 0xA0A0A7);
pub const INK3: AdaptiveColor = AdaptiveColor::rgb(0x6B6D73, 0x8A8A91);
pub const LINE: AdaptiveColor = AdaptiveColor::rgb(0xE0E2E7, 0x303034);
pub const BLUE: AdaptiveColor = AdaptiveColor::rgb(0x0A5CFF, 0x1F7BFF);
pub const MINE: AdaptiveColor = AdaptiveColor::rgb(0xDDE7FD, 0x16305C);
/// Behind a small label.
pub const FILL: AdaptiveColor = AdaptiveColor::rgb(0xE6E7EB, 0x39393D);
pub const WHITE: AdaptiveColor = AdaptiveColor::rgb(0xFFFFFF, 0xFFFFFF);
/// Behind a control in a sheet.
pub const FIELD: AdaptiveColor = AdaptiveColor::rgb(0xDADCE2, 0x48484C);
pub const CHEVRON: AdaptiveColor = AdaptiveColor::rgb(0xA3A5AB, 0x6D6D74);
pub const WELL: AdaptiveColor = AdaptiveColor::rgb(0xF1F2F5, 0x181B22);
pub const GREEN: AdaptiveColor = AdaptiveColor::rgb(0x137A3E, 0x5CC98A);
/// The words of an action that is not the main one.
pub const TINTED: AdaptiveColor = AdaptiveColor::rgb(0x004FE0, 0x7DB0FF);
/// Behind the chosen one of a few, on glass.
pub const MARK: AdaptiveColor = AdaptiveColor::rgb(0xD3D5DA, 0x48484C);
pub const RED: AdaptiveColor = AdaptiveColor::rgb(0xC4321F, 0xFF7A6B);

macro_rules! icons {
    ($($name:ident $file:literal)*) => {
        $(pub const $name: ImageAsset = asset!($file);)*
    };
}

icons! {
    BACK "icons/left.svg"
    NEXT "icons/right.svg"
    DOWN "icons/down.svg"
    SEND "icons/up.svg"
    PLUS "icons/plus.svg"
    CLOSE "icons/x.svg"
    TERMINAL "icons/shell.svg"
    CHAT "icons/chat.svg"
    SEARCH "icons/search.svg"
    EYE "icons/eye.svg"
    EDIT "icons/compose.svg"
    PEN "icons/pencil.svg"
    RELOAD "icons/reload.svg"
    GLOBE "icons/globe.svg"
    FILES "icons/files.svg"
    FILE "icons/file.svg"
    FOLDER "icons/folder.svg"
    IMAGE "icons/image.svg"
    TABLE "icons/table.svg"
    CODE "icons/code.svg"
    LINK "icons/link.svg"
    LAPTOP "icons/laptop.svg"
    DOTS "icons/dots.svg"
    DESKTOP "icons/desktop.svg"
    SERVER "icons/server.svg"
    STUDIO "icons/studio.svg"
    ADD "icons/plusc.svg"
    LINES "icons/lines.svg"
    GEAR "icons/gear.svg"
    CHECK "icons/check.svg"
    CURSOR "icons/cursor.svg"
    HAND "icons/hand.svg"
    ZOOM "icons/zoom.svg"
    SHRINK "icons/shrink.svg"
    STOP "icons/stop.svg"
    AGENT "icons/agent.svg"
    LOCK "icons/lock.svg"
    INFO "icons/info.svg"
    GRID "icons/grid.svg"
    BELL "icons/bell.svg"
    COMMAND "icons/cmd.svg"
    COMPOSE "icons/compose.svg"
    KEYBOARD "icons/keyboard.svg"
    STICK "icons/stick.svg"
    HALVES "icons/halves.svg"
    WINDOW "icons/window.svg"
    UPDOWN "icons/updown.svg"
    CLAUDE "icons/claude.svg"
    CODEX "icons/codex.svg"
    GEMINI "icons/gemini.svg"
    PROMPT "icons/prompt.svg"
    SIDEBAR "icons/sidebar.svg"
    LEAVE_ASK "icons/leave-ask.svg"
    LEAVE_PLAN "icons/leave-plan.svg"
    LEAVE_AUTO "icons/leave-auto.svg"
    LEAVE_ALL "icons/leave-all.svg"
    SQUEEZE "icons/squeeze.svg"
    STAR "icons/star.svg"
    SAID "icons/said.svg"
    COPY "icons/copy.svg"
    QUOTE "icons/quote.svg"
    SELECT "icons/select.svg"
    COMET_TURN "brand/comet-turn.svg"
    COMET_FACE "brand/comet-face.svg"
}

/// The one main action of a page. `ready` says whether it can be done yet.
/// `label` is the key of its words, as in all that follows.
pub fn main_button(label: &'static str, ready: impl Fn() -> bool + Copy + 'static, press: impl Fn() + 'static) -> View {
    let off = AdaptiveColor::rgb(0xE2E3E7, 0x39393D);
    view()
        .h(px(54.0))
        .px(px(28.0))
        .rounded(px(27.0))
        .items_center()
        .justify_center()
        .bg(move || if ready() { BLUE } else { off })
        .active(|s| s.opacity(0.8))
        .role(AccessibilityRole::Button)
        .label(move || t!(label))
        .on_press(press)
        .child(
            text(move || t!(label))
                .text_color(move || if ready() { AdaptiveColor::rgb(0xFFFFFF, 0xFFFFFF) } else { INK2 })
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
}

pub fn icon(src: ImageAsset, size: f32, color: AdaptiveColor) -> impl IntoElement {
    image(src).size(px(size)).tint_color(color)
}

/// A round button of glass, floating over content.
pub fn round(src: ImageAsset, label: &'static str, press: impl Fn() + 'static) -> View {
    view()
        .size(px(48.0))
        .rounded(px(24.0))
        .items_center()
        .justify_center()
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular.interactive())
        .role(AccessibilityRole::Button)
        .label(move || t!(label))
        .on_press(press)
        .child(icon(src, 20.0, INK))
}

/// The page's color, clear: a fade to plain transparent goes through gray.
pub fn clear() -> AdaptiveColor {
    AdaptiveColor::new(rgba(0xFCFCFD00), rgba(0x0B0E1400))
}

/// How tall the bar is, below the safe area.
pub const BAR: f32 = 62.0;

/// A spring that takes about `response` seconds. `damping` 1 does not
/// overshoot. The same two numbers the design's springs are given in.
pub fn spring(response: f32, damping: f32) -> Spring {
    let turn = std::f32::consts::TAU / response;
    Spring { stiffness: turn * turn, damping: 2.0 * damping * turn, ..Spring::default() }
}

pub fn moves(response: f32, damping: f32) -> LayoutTransition {
    LayoutTransition::spring(spring(response, damping))
}

/// A tick under the finger, unless the person does not want them.
pub fn buzz() {
    if crate::prefs::now().haptic {
        haptic(Haptic::Selection);
    }
}

/// The mark of a program: an agent's own, or a shell's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Face {
    pub glyph: Glyph,
    /// More panes lie behind it.
    pub many: bool,
    /// Something here has not been seen.
    pub fresh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Glyph {
    Claude,
    Codex,
    Gemini,
    /// An agent without a mark of its own here.
    Agent,
    #[default]
    Shell,
    /// What an agent made, by its kind.
    Page,
    Link,
    Picture,
    Table,
    Code,
    File,
}

impl Glyph {
    pub fn of(agent: Option<&str>) -> Self {
        match agent {
            None => Self::Shell,
            Some(name) if name.starts_with("Claude") => Self::Claude,
            Some("Codex") => Self::Codex,
            Some("Gemini") => Self::Gemini,
            Some(_) => Self::Agent,
        }
    }

    pub fn icon(self) -> ImageAsset {
        match self {
            Self::Claude => CLAUDE,
            Self::Codex => CODEX,
            Self::Gemini => GEMINI,
            Self::Agent => CHAT,
            Self::Shell => PROMPT,
            Self::Page => GLOBE,
            Self::Link => LINK,
            Self::Picture => IMAGE,
            Self::Table => TABLE,
            Self::Code => CODE,
            Self::File => FILES,
        }
    }
}

impl Glyph {
    /// What lies behind the mark of something made.
    pub fn color(self) -> u32 {
        match self {
            Self::Link => 0x5B61D6,
            Self::Page => 0x0A84FF,
            Self::Picture | Self::Table => 0x1F9D63,
            Self::Code => 0x5F636D,
            _ => 0xD9731A,
        }
    }
}

pub fn badge(face: Face, behind: AdaptiveColor) -> View {
    let (top, bottom, ink) = match face.glyph {
        Glyph::Claude => (0xEC7248, 0xD9562C, 0xFFFFFF),
        Glyph::Codex => (0xFFFFFF, 0xF0F1F3, 0x17181A),
        Glyph::Gemini | Glyph::Agent => (0xFFFFFF, 0xF0F1F3, 0x3B7CF0),
        Glyph::Shell => (0x34373B, 0x141618, 0x5FDC80),
        made => (made.color(), made.color(), 0xFFFFFF),
    };
    view()
        .w(px(32.0))
        .h(px(28.0))
        // The edge of a second one, behind.
        .child(face.many.then(|| {
            view()
                .absolute()
                .top(px(-4.0))
                .left(px(2.0))
                .right(px(2.0))
                .h(px(14.0))
                .rounded(px(7.0))
                .bg(AdaptiveColor::rgb(0x2B2E32, 0x5A5E66))
        }))
        .child(
            view()
                .absolute()
                .inset(px(-1.5))
                .rounded(px(10.0))
                .bg(behind),
        )
        .child(
            view()
                .size_full()
                .rounded(px(8.5))
                .items_center()
                .justify_center()
                .bg_linear_to_b()
                .gradient_from(rgb(top))
                .gradient_to(rgb(bottom))
                .border(px(0.7))
                .border_color(rgba(0x3C405033))
                .child(image(face.glyph.icon()).size(px(20.0)).tint_color(rgb(ink))),
        )
        .child(face.fresh.then(|| {
            view()
                .absolute()
                .right(px(-6.0))
                .top(px(-6.0))
                .size(px(13.0))
                .rounded(px(6.5))
                .border(px(2.0))
                .border_color(behind)
                .bg(BLUE)
        }))
}

/// Three dots that light up in turn: something runs.
pub fn busy() -> impl IntoElement {
    view()
        .flex_row()
        .gap(px(3.0))
        .ml(px(10.0))
        .accessible(true)
        .label(|| t!("common.running"))
        .child(
            (0..3)
                .map(|at| {
                    let light = animated_value(0.25);
                    light.keyframes(
                        [Keyframe::at(0.0, 0.25), Keyframe::at(0.25, 1.0), Keyframe::at(0.6, 0.25), Keyframe::at(1.0, 0.25)],
                        KeyframeTiming::new(1200.0).delay(at as f32 * 200.0).infinite(),
                    );
                    view().size(px(4.5)).rounded(px(2.3)).bg(INK2).bind_opacity(&light)
                })
                .collect::<Vec<_>>(),
        )
}

/// The comet of the app's icon, after its own tail: something is on its way.
/// Drawn by `design/icon/build.py`. The body turns, and the face turns back
/// as much, so it stays upright on its way round.
pub fn comet(size: f32, on: AdaptiveColor) -> impl IntoElement {
    let (turn, back) = (animated_value(0.0), animated_value(0.0));
    if !reduce_motion() {
        let round = || KeyframeTiming::new(1200.0).easing(Easing::Linear).infinite();
        turn.keyframes([Keyframe::at(0.0, 0.0), Keyframe::at(1.0, 360.0)], round());
        back.keyframes([Keyframe::at(0.0, 0.0), Keyframe::at(1.0, -360.0)], round());
    }
    let face = size * 0.4;
    view().size(px(size)).bind_rotate(&turn).child(image(COMET_TURN).absolute().inset_0().size(px(size)).tint_color(BLUE)).child(
        view()
            .absolute()
            .left(px(size * 0.73 - face / 2.0))
            .top(px(size * 0.5 - face / 2.0))
            .size(px(face))
            .bind_rotate(&back)
            .child(image(COMET_FACE).size(px(face)).tint_color(on)),
    )
}

/// A line that is not done: a light goes over its words, again and again.
/// It lies on [`PAGE`], whose color dims them.
pub fn shimmer(line: impl Fn() -> String + 'static) -> View {
    const SPOT: f32 = 80.0;
    let words = view().overflow_hidden().child(
        text(line).number_of_lines(1).text_size(px(15.5)).line_height(px(22.0)).font_weight(FontWeight::MEDIUM).text_color(INK),
    );
    if reduce_motion() {
        return words;
    }
    let dim = || AdaptiveColor::new(rgba(0xFCFCFD73), rgba(0x0B0E1473));
    let wide = untracked(|| win().width.0).ceil();
    let way = wide + 2.0 * SPOT;
    let at = animated_value(-way);
    let round = KeyframeTiming::new(2400.0).easing(Easing::Linear).infinite();
    at.keyframes([Keyframe::at(0.0, -way), Keyframe::at(1.0, 0.0)], round);
    // Dim, a gap where the words shine, and dim again.
    words.child(
        view()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(2.0 * way - 2.0 * SPOT))
            .flex_row()
            .pointer_events(PointerEvents::None)
            .bind_translate_x(&at)
            .child(view().w(px(wide)).bg(dim()))
            .child(view().w(px(SPOT)).bg_linear_to_r().gradient_from(dim()).gradient_to(clear()))
            .child(view().w(px(SPOT)).bg_linear_to_r().gradient_from(clear()).gradient_to(dim()))
            .child(view().w(px(wide)).bg(dim())),
    )
}

/// Over and under a line one types in, 46 points in all. An iPhone puts the
/// words at the top of their box of 24, not in its middle.
pub const OVER: f32 = if cfg!(target_os = "ios") { 13.5 } else { 11.0 };
pub const UNDER: f32 = 22.0 - OVER;

/// The comet and what it is on its way to, in the middle. It comes a moment
/// later: most things are there before. `more` gives the key of what is said
/// when it takes long.
pub fn on_the_way(line: impl Fn() -> String + 'static, more: impl Fn() -> &'static str + 'static, on: AdaptiveColor) -> View {
    let light = animated_value(0.0);
    let long = signal(false);
    spawn(async move {
        timer(std::time::Duration::from_millis(180)).await;
        light.timing(1.0, 260.0, Easing::EaseOut);
        timer(std::time::Duration::from_secs(4)).await;
        long.set(true);
    });
    view()
        .items_center()
        .gap(px(20.0))
        .px(px(32.0))
        .bind_opacity(&light)
        .child(comet(92.0, on))
        .child(text(line).text_center().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD))
        .child(
            // Its room is there from the start: nothing jumps.
            text(move || if long.get() { t!(more()) } else { " ".into() })
                .mt(px(-10.0))
                .text_center()
                .text_size(px(15.0))
                .line_height(px(22.0))
                .text_color(INK2),
        )
}

/// `line` is the key of its words.
pub fn tag(line: &'static str) -> impl IntoElement {
    view()
        .ml(px(8.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(12.0))
        .bg(AdaptiveColor::new(rgba(0x0A5CFF21), rgba(0x2B7CFF3D)))
        .child(
            text(move || t!(line))
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(AdaptiveColor::rgb(0x0A5CFF, 0x7DB0FF)),
        )
}

/// What opens a menu of the system. The menu grows out of its own outline,
/// not out of that of the glass it lies on: without corners it would be a
/// square on its way, however round it looks at rest.
pub fn menu(round: f32) -> MenuButtonElement {
    menu_button().rounded(px(round))
}

/// A small round button in a header: no glass, the finger's area is 44.
pub fn quiet(src: ImageAsset, size: f32) -> View {
    view()
        .size(px(44.0))
        .rounded(px(22.0))
        .items_center()
        .justify_center()
        .active(|s| s.bg(PRESSED))
        .child(icon(src, size, INK2))
}

/// What lies under the controls at the top of a page dissolves.
/// `words`: what goes under it is to be read, so none of it shows behind
/// the title.
pub fn veil(height: f32, words: bool) -> impl IntoElement {
    view()
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .h(px(height))
        .pointer_events(PointerEvents::None)
        .child(view().absolute().inset_0().backdrop_blur(px(4.0)).mask_linear(
            deg(0.0),
            [(transparent_black(), percentage(0.0)), (black(), percentage(0.7))],
        ))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_b()
                .gradient_from(PAGE)
                .gradient_via(if words { PAGE } else { AdaptiveColor::new(rgba(0xFCFCFDD8), rgba(0x0B0E14D8)) })
                .gradient_via_position(Percentage(if words { 0.74 } else { 0.55 }))
                .gradient_to(clear()),
        )
}

/// What lies under the controls at the bottom dissolves toward the edge.
pub fn dissolve(height: f32) -> impl IntoElement {
    let clear = || transparent_black();
    let layer = |blur: f32, from: f32, to: f32| {
        view()
            .absolute()
            .inset_0()
            .backdrop_blur(px(blur))
            .mask_linear(deg(180.0), [(clear(), percentage(from)), (black(), percentage(to))])
    };
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height))
        .pointer_events(PointerEvents::None)
        .child(layer(1.5, 0.0, 0.4))
        .child(layer(5.0, 0.3, 0.75))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_b()
                .gradient_from(AdaptiveColor::new(rgba(0xE8EAEE00), rgba(0x00000000)))
                .gradient_to(AdaptiveColor::new(rgba(0xE8EAEEC8), rgba(0x000000C8))),
        )
}

/// INK2 for where a color has to be one of the two.
pub fn quiet_ink() -> Hsla {
    if dark() { rgb(0xA8ABB4).into() } else { rgb(0x5C5E64).into() }
}

/// What the notch and the round corners take on either side of a phone that
/// lies on its side.
pub fn sides() -> f32 {
    let safe = safe_area();
    safe.left.0.max(safe.right.0)
}

/// How wide what is shown can be.
pub fn room() -> f32 {
    win().width.0 - 2.0 * sides()
}

/// How wide the list at the side is.
pub const LEAD: f32 = 300.0;

static MAC: AtomicBool = AtomicBool::new(false);

/// From here on it is a window on a Mac, with a real keyboard and a mouse.
pub fn be_mac() {
    MAC.store(true, Relaxed);
}

pub fn on_mac() -> bool {
    MAC.load(Relaxed)
}

/// What this device is called where it speaks of itself.
pub fn device() -> String {
    t!(if on_mac() { "common.device.mac" } else { "common.device.phone" })
}

/// How far a wheel moves what lies under it, right and down, as a finger
/// would. The event tells how far the view goes over it: the other way.
pub fn wheeled(e: &WheelEvent) -> (f32, f32) {
    match e.delta {
        WheelDelta::Points(by) => (-by.x.0, -by.y.0),
        WheelDelta::Lines(by) => (-by.x * 40.0, -by.y * 40.0),
    }
}

/// The window on a Mac: its size, and what its buttons take at the top. The
/// framework knows only the size of an app's first window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame(pub Size<Points>, pub f32);

impl Default for Frame {
    fn default() -> Self {
        Self(size(px(1120.0), px(740.0)), 28.0)
    }
}

fn frame() -> Size<Points> {
    if on_mac() { global::<Frame>().with(|f| f.0) } else { window() }
}

/// What the list takes at the left of a wide window.
pub fn lead() -> f32 {
    if sided() && !crate::prefs::with(|p| p.alone) { LEAD + 1.0 } else { 0.0 }
}

/// Whether the list has its place at the side, put away or not.
pub fn sided() -> bool {
    on_mac() && frame().width.0 >= 860.0
}

/// The room a page has.
pub fn win() -> Size<Points> {
    let whole = frame();
    size(whole.width - px(lead()), whole.height)
}

/// The phone lies on its side: there is little height.
pub fn flat() -> bool {
    let size = win();
    size.width > size.height && size.height.0 < 500.0
}

/// As [`top_edge`], of the list, whose top left a Mac's window buttons take.
pub fn list_edge() -> f32 {
    if on_mac() { global::<Frame>().with(|f| f.1).max(28.0) + 6.0 } else { top_edge() }
}

/// On a Mac a page is wider than words are read well.
pub fn column(inside: impl IntoElement) -> AnyElement {
    if !on_mac() {
        return inside.into_element();
    }
    view().w_full().items_center().child(view().w_full().max_w(px(720.0)).child(inside)).into_element()
}

/// How wide a high sheet is.
pub fn sheet_room() -> f32 {
    if on_mac() { 540.0 } else { room() }
}

/// What the status bar takes, or a little air where there is none.
pub fn top_edge() -> f32 {
    if on_mac() {
        // The window's buttons lie over the list, not over what is beside it.
        return if lead() > 0.0 { 10.0 } else { list_edge() };
    }
    safe_area().top.0.max(if flat() { 8.0 } else { 0.0 })
}

/// Holds a page between the two sides. Its color goes under them.
pub fn stage() -> View {
    view().absolute().top_0().bottom_0().left(move || px(sides())).right(move || px(sides()))
}

/// In a stage, what fills the whole screen.
pub fn bleed() -> View {
    view().absolute().top_0().bottom_0().left(move || px(-sides())).right(move || px(-sides()))
}

/// What a Mac's window is moved by, at the top of a page.
pub fn handle() -> Option<View> {
    on_mac().then(|| view().absolute().top_0().left_0().right_0().h(px(58.0)).window_drag(true))
}

/// Holds a card in the middle of a Mac's window.
pub fn middle(card: impl IntoElement) -> View {
    view()
        .w_full()
        .h(|| px(frame().height.0))
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(card)
}

/// A sheet as high as the screen allows.
pub fn tall(inside: impl IntoElement) -> View {
    if on_mac() {
        return middle(
            view()
                .w(px(sheet_room()))
                .h(|| px((frame().height.0 - 80.0).min(680.0)))
                .rounded(px(26.0))
                .overflow_hidden()
                .bg(SHEET)
                .child(inside),
        );
    }
    view()
        .h(move || win().height - px(top_edge() + 1.0))
        .rounded_t(px(38.0))
        .overflow_hidden()
        .bg(SHEET)
        .child(inside)
}

#[cfg(test)]
mod tests {
    use nsh_core::{Points, prelude::*};

    #[test]
    fn a_wheel_moves_as_a_finger_does() {
        let turn = |y: f32| {
            let at = point(Points(0.0), Points(0.0));
            super::wheeled(&WheelEvent::new(at, at, WheelDelta::Points(point(Points(0.0), Points(y))), Default::default())).1
        };
        // The view goes down: what is in it goes up.
        assert_eq!((turn(30.0), turn(-30.0)), (-30.0, 30.0));
    }
}
