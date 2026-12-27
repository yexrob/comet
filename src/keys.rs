//! The keys a phone's keyboard lacks, over the line to type in.

use std::{rc::Rc, time::Duration};

use comet_term::{Key, Mods};
use nsh_base::{MenuButtonItem, input};
use nsh_core::{
    GlassEffect, Haptic, HapticImpact, ScrollbarSetting, TouchEvent, TouchPhase,
    element::{AdaptiveColor, ElementRef, PanActivation, PanEvent, Spring, TouchClaim},
    prelude::*,
};

use crate::{pane::Open, ui::*, words::t};

/// A modifier is on for one key, or stays until it is tapped again.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Hold {
    #[default]
    Off,
    Once,
    Locked,
}

#[derive(Clone, Copy)]
pub struct Modifiers([(Signal<Hold>, Mods); 3]);

impl Modifiers {
    pub fn new() -> Self {
        Self([Mods::CTRL, Mods::ALT, Mods::SHIFT].map(|m| (signal(Hold::Off), m)))
    }

    pub fn any(&self) -> bool {
        self.0.iter().any(|(hold, _)| hold.get_untracked() != Hold::Off)
    }

    /// What is held now. Those for one key are let go.
    pub fn take(&self) -> Mods {
        let mut all = Mods::empty();
        for (hold, one) in &self.0 {
            match hold.get_untracked() {
                Hold::Off => continue,
                Hold::Once => hold.set(Hold::Off),
                Hold::Locked => {}
            }
            all |= *one;
        }
        all
    }
}

/// What a letter sends with modifiers held, as terminals have always done.
pub fn letter(c: char, mods: Mods) -> Vec<u8> {
    let c = if mods.contains(Mods::SHIFT) { c.to_ascii_uppercase() } else { c };
    let mut out = Vec::new();
    if mods.contains(Mods::ALT) {
        out.push(0x1b);
    }
    match c {
        ' ' | '@' if mods.contains(Mods::CTRL) => out.push(0),
        'a'..='z' | 'A'..='Z' | '['..='_' if mods.contains(Mods::CTRL) => out.push(c as u8 & 0x1f),
        c => out.extend(c.to_string().bytes()),
    }
    out
}

/// What was copied here goes to the program as pasted.
pub fn paste(open: &Open) {
    let (open, copied) = (open.clone(), clipboard_text());
    spawn(async move {
        let text = copied.await;
        open.bytes(open.term.encode_paste(&text));
    });
}

/// What the bar's buttons do beyond sending a key.
#[derive(Clone)]
pub struct Deeds {
    pub overview: Rc<dyn Fn()>,
    pub split: Rc<dyn Fn()>,
    pub hide: Rc<dyn Fn()>,
}

/// How high the card for a message is.
const CARD: f32 = 112.0;
/// The gap between it and the keys.
const GAP: f32 = 7.0;
/// What the bar takes over the keyboard.
pub const HEIGHT: f32 = 58.0;

/// The keys of the bar, in their order.
pub const ALL: [&str; 18] = ["esc", "⌃", "⌥", "⇧", "⇥", "^C", "|", "~", "/", "-", "_", "$", "&", "*", "⇞", "⇟", "↖", "↘"];

/// The bar. Pulled up, it brings a card to write a message in.
pub fn keys(open: Signal<Option<Open>>, held: Modifiers, writing: Signal<bool>, field: ElementRef, deeds: Deeds) -> impl IntoElement {
    let send = move |act: &dyn Fn(&Open)| {
        if let Some(open) = open.get_untracked() {
            act(&open);
        }
    };
    let press = Rc::new(move |key: Key| {
        tick();
        send(&|open| open.key(key, held.take()));
    });
    let plain = |face: &'static str, label: &'static str, key: Key| {
        let press = press.clone();
        cap(face, move || t!(label)).on_press(move || press(key))
    };
    let modifier = |at: usize, face: &'static str, label: &'static str| {
        let hold = held.0[at].0;
        cap(face, move || t!(label))
            .bg(move || if hold.get() == Hold::Off { rgba(0) } else { rgba(0x0A5CFF33) })
            // Locked: a line under the key.
            .child(when(move || hold.get() == Hold::Locked, || {
                view().absolute().bottom(px(5.0)).w(px(14.0)).h(px(2.0)).rounded(px(1.0)).bg(BLUE)
            }))
            .on_press(move || {
                buzz();
                hold.set(match hold.get_untracked() {
                    Hold::Off => Hold::Once,
                    Hold::Once => Hold::Locked,
                    Hold::Locked => Hold::Off,
                });
            })
    };
    let sign_key = |c: &'static str| {
        cap(c, c).on_press(move || {
            tick();
            let c = c.chars().next().expect("a sign is one character");
            send(&|open| open.bytes(letter(c, held.take())));
        })
    };
    let row = view()
        .flex_row()
        .px(px(4.0))
        .child({
            let without = crate::prefs::now().without;
            ALL.iter().filter(|key| !without.contains(**key)).map(|key| match *key {
                "esc" => plain("esc", "keys.esc", Key::Escape),
                "⌃" => modifier(0, "⌃", "keys.control"),
                "⌥" => modifier(1, "⌥", "keys.option"),
                "⇧" => modifier(2, "⇧", "keys.shift"),
                "^C" => cap("^C", "Ctrl+C").on_press(move || {
                    tick();
                    send(&|open| open.bytes(vec![0x03]));
                }),
                "⇥" => plain("⇥", "keys.tab", Key::Tab),
                "⇞" => plain("⇞", "keys.page_up", Key::PageUp),
                "⇟" => plain("⇟", "keys.page_down", Key::PageDown),
                "↖" => plain("↖", "keys.line_start", Key::Home),
                "↘" => plain("↘", "keys.line_end", Key::End),
                c => sign_key(c),
            }).collect::<Vec<_>>()
        });

    // How far the card is out, as a pull upward: 0 to -CARD.
    let pulled = animated_value(0.0);
    let draft = signal(String::new());
    let paper = element_ref();
    let to = {
        let (paper, field) = (paper.clone(), field.clone());
        Rc::new(move |out: bool, speed: f32| {
            let end = if out { -CARD } else { 0.0 };
            pulled.spring(end, Spring { velocity: Some(speed), ..spring(0.38, 0.82) });
            if out != writing.get_untracked() {
                writing.set(out);
                if out { paper.focus() } else { field.focus() }
            }
        })
    };
    // The keyboard went, and the card with it.
    effect(move || {
        if !writing.get() {
            pulled.spring(0.0, spring(0.38, 0.9));
        }
    });
    let go = {
        let to = to.clone();
        move || {
            let line = draft.get_untracked();
            if !line.trim().is_empty() {
                draft.set(String::new());
                tick();
                send(&|open| open.say(&line));
                to(false, 0.0);
            }
        }
    };
    let empty = move || draft.with(|d| d.trim().is_empty());
    let card = view()
        .h(px(CARD))
        .mb(px(GAP))
        .overflow_hidden()
        .rounded(px(26.0))
        .pointer_events(move || if writing.get() { PointerEvents::Auto } else { PointerEvents::None })
        .child(
            view()
                .size_full()
                .rounded(px(26.0))
                .p(px(8.0))
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular)
                .bind_translate_y(&pulled.interpolate(&[-CARD, 0.0], &[0.0, CARD]))
                .bind_opacity(&pulled.interpolate(&[-50.0, 0.0], &[1.0, 0.0]))
                .child(view().self_center().w(px(36.0)).h(px(5.0)).rounded(px(3.0)).bg(INK3).opacity(0.5))
                .child(
                    input()
                        .element_ref(&paper)
                        .value(move || draft.get())
                        .on_change(move |text: &str| draft.set(text.to_owned()))
                        .on_blur(move || writing.set(false))
                        .multiline(true)
                        .auto_capitalize(AutoCapitalize::None)
                        .placeholder(|| t!("keys.message"))
                        .placeholder_color(quiet_ink)
                        .label(|| t!("keys.write"))
                        .flex_1()
                        .mt(px(3.0))
                        .mb(px(40.0))
                        .px(px(10.0))
                        .text_size(px(16.5))
                        .text_color(INK),
                )
                .child(
                    view()
                        .absolute()
                        .right(px(8.0))
                        .bottom(px(8.0))
                        .size(px(36.0))
                        .rounded(px(18.0))
                        .items_center()
                        .justify_center()
                        .bg(BLUE)
                        .opacity(move || if empty() { 0.35_f32 } else { 1.0 })
                        .role(AccessibilityRole::Button)
                        .label(|| t!("keys.send"))
                        .hit_slop(EdgeInsets::all(px(5.0)))
                        .on_press(go)
                        .child(image(SEND).size(px(18.0)).tint_color(WHITE)),
                )
                .child(view().absolute().left(px(8.0)).bottom(px(8.0)).child({
                    let to = to.clone();
                    // To choose something puts the card away; then it is back.
                    let carry = crate::carry::Carry {
                        draft,
                        sent: None,
                        going: signal(Vec::new()),
                        computer: Rc::new(move || open.with_untracked(|o| o.as_ref().map(|o| o.computer.clone()))),
                        after: Rc::new(move || to(true, 0.0)),
                    };
                    crate::chat::attach(carry, 36.0, true, None)
                })),
        );

    let group = || {
        view()
            .flex_row()
            .h(px(42.0))
            .rounded(px(21.0))
            .backdrop_blur(px(20.0))
            .glass_effect(GlassEffect::Regular)
    };
    let tool = |src: ImageAsset, label: &'static str| {
        view()
            .w(px(42.0))
            .h(px(42.0))
            .items_center()
            .justify_center()
            .active(|s| s.opacity(0.45))
            .role(AccessibilityRole::Button)
            .label(move || t!(label))
            .child(icon(src, 21.0, INK))
    };
    let (toggled, hide) = (to.clone(), deeds.hide.clone());
    let menu = menu(21.0)
        .items(|| vec![
            MenuButtonItem::new("paste", t!("common.paste")).icon("doc.on.clipboard"),
            MenuButtonItem::new("clear", t!("keys.clear")).icon("eraser"),
            MenuButtonItem::section(
                "",
                [
                    MenuButtonItem::new("overview", t!("common.overview")).icon("square.grid.2x2"),
                    MenuButtonItem::new("split", t!("common.new_split")).icon("rectangle.split.2x1"),
                ],
            ),
        ])
        .accessibility_label(|| Some(t!("keys.commands").into()))
        .on_select(move |what: &SharedString| match &**what {
            "paste" => send(&|open| paste(open)),
            // What programs take for "draw the screen anew".
            "clear" => send(&|open| open.bytes(vec![0x0c])),
            "overview" => (deeds.overview)(),
            _ => (deeds.split)(),
        })
        .child(tool(COMMAND, "keys.commands"));
    let line = view()
        .flex_row()
        .gap(px(GAP))
        .child(group().child(menu).child(tool(COMPOSE, "keys.write").on_press(move || {
            tick();
            toggled(!writing.get_untracked(), 0.0);
        })))
        .child(
            group().flex_1().child(fades(
                scroll()
                    .horizontal()
                    .scrollbar(ScrollbarSetting::Hidden)
                    .keyboard_taps(KeyboardTaps::Always)
                    .child(row),
            )),
        )
        .child(group().child(stick(press, INK)).child(tool(KEYBOARD, "keys.hide").on_press(move || {
            tick();
            hide();
        })));
    view()
        .px(px(8.0))
        .pb(px(8.0))
        .pointer_events(PointerEvents::BoxNone)
        .child(card)
        .child(
            line.pan_activation(PanActivation::vertical(px(8.0), px(14.0)))
                .pan_values(None, Some(&pulled))
                .on_pan_end(move |e: &PanEvent| {
                    let at = e.value_y.unwrap_or(e.translation.y.0) + e.velocity_y * 0.15;
                    to(at < -CARD / 2.0, e.velocity_y);
                }),
        )
}

pub fn tick() {
    if crate::prefs::now().haptic {
        haptic(Haptic::Impact(HapticImpact::Light));
    }
}

fn cap(face: &'static str, label: impl IntoReactive<SharedString>) -> View {
    view()
        .w(|| px(wide()))
        .h(px(36.0))
        .my(px(3.0))
        .rounded(px(18.0))
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(label)
        .active(|s| s.opacity(0.45))
        .child(sign(face, if face.len() > 1 && face.is_ascii() { 15.0 } else { 18.0 }).text_color(INK))
}

/// How wide a key is, so that the last one in sight shows in part: there are
/// more behind it.
fn wide() -> f32 {
    // What the two groups beside, the gaps and the margins leave.
    let room = room() - 2.0 * 84.0 - 2.0 * GAP - 16.0 - 4.0;
    room / ((room / 39.0 - 0.68).floor().max(1.0) + 0.68)
}

/// A key's sign. The font draws ⌃ at the top of its line.
pub fn sign(face: &'static str, size: f32) -> Text {
    let low = if face == "⌃" { size * 0.24 } else { 0.0 };
    text(face).text_size(px(size)).translate_y(px(low))
}

/// Keys go out of sight softly at the end of their row.
pub fn fades(row: impl IntoElement) -> View {
    view()
        .flex_1()
        .rounded(px(21.0))
        .overflow_hidden()
        .mask_linear(
            deg(90.0),
            [(black(), percentage(0.0)), (black(), percentage(0.84)), (transparent_black(), percentage(1.0))],
        )
        .child(row)
}

/// How far the finger goes for a direction.
const REACH: f32 = 12.0;

/// Arrow keys: pull it one way for one press, hold it there for more.
pub fn stick(press: Rc<impl Fn(Key) + 'static>, ink: AdaptiveColor) -> impl IntoElement {
    let origin = stored((0.0_f32, 0.0_f32));
    // The key held, and which pull this is: an older one repeats no more.
    let pull = stored((None::<Key>, 0_u32));
    // The farther, the faster it repeats.
    let far = stored(0.0_f32);
    let knob = signal((0.0_f32, 0.0_f32));
    let touch = move |e: &TouchEvent| {
        let Some(point) = e.points.first() else { return };
        let at = (point.page.x.0, point.page.y.0);
        match e.phase {
            TouchPhase::Start => origin.with(|o| *o = at),
            TouchPhase::Move => {
                let from = origin.get();
                let (dx, dy) = (at.0 - from.0, at.1 - from.1);
                knob.set((dx.clamp(-9.0, 9.0), dy.clamp(-9.0, 9.0)));
                far.with(|far| *far = ((dx.hypot(dy) - 20.0) / 60.0).clamp(0.0, 1.0));
                let next = (dx.abs().max(dy.abs()) >= REACH).then(|| match (dx.abs() > dy.abs(), dx > 0.0, dy > 0.0) {
                    (true, true, _) => Key::ArrowRight,
                    (true, false, _) => Key::ArrowLeft,
                    (false, _, true) => Key::ArrowDown,
                    (false, _, false) => Key::ArrowUp,
                });
                let mine = pull.with(|(key, turn)| {
                    (*key != next).then(|| {
                        *key = next;
                        *turn += 1;
                        *turn
                    })
                });
                if let (Some(key), Some(mine)) = (next, mine) {
                    press(key);
                    let press = press.clone();
                    spawn(async move {
                        let prefs = crate::prefs::now();
                        let across = matches!(key, Key::ArrowLeft | Key::ArrowRight);
                        let pace = if across { prefs.slides } else { prefs.steps } as f32 * 10.0;
                        timer(Duration::from_millis(u64::from(prefs.wait) * 10)).await;
                        while pull.get().1 == mine {
                            press(key);
                            timer(Duration::from_millis((pace * (1.0 - 0.75 * far.get())).max(16.0) as u64)).await;
                        }
                    });
                }
            }
            _ => {
                knob.set((0.0, 0.0));
                pull.with(|(key, turn)| {
                    *key = None;
                    *turn += 1;
                });
            }
        }
    };
    view()
        .size(px(42.0))
        .items_center()
        .justify_center()
        .accessible(true)
        .label(|| t!("keys.arrows"))
        .claim_touches(TouchClaim::on_start())
        .on_touch(touch)
        .child(
            image(STICK)
                .size(px(23.0))
                .tint_color(ink)
                .translate_x(move || px(knob.get().0))
                .translate_y(move || px(knob.get().1)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_with_modifiers() {
        assert_eq!(letter('c', Mods::CTRL), [3]);
        assert_eq!(letter('r', Mods::CTRL | Mods::SHIFT), [0x12]);
        assert_eq!(letter('b', Mods::ALT), b"\x1bb");
        assert_eq!(letter('x', Mods::SHIFT), b"X");
        assert_eq!(letter('中', Mods::CTRL), "中".as_bytes());
    }
}
