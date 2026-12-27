//! Adding a computer, or changing one: one card that turns into its next
//! step where it is.

use std::rc::Rc;

use comet_core::{host::Phase, ssh::Auth};
use comet_link::invite::Invite;
use nsh_base::{SheetEvent, input, sheet};
use nsh_core::{GlassEffect, Haptic, HapticImpact, element::ElementRef, prelude::*};

use crate::{
    home, keychain,
    scan::{Scan, scan},
    store::{self, Computer},
    ui::*,
    words::t,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Card {
    New,
    /// A computer whose code was scanned outside of this app.
    Pair(Invite),
    Edit(Computer),
    /// A saved computer that waits to be recognized.
    Link(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Scan its code, or go on by hand.
    Scan,
    /// The link came from outside: is it meant?
    Pair,
    Form,
    Link,
    Trust,
    Done,
}

pub const PICTURES: [&str; 4] = ["desktop", "laptop", "studio", "server"];

pub fn picture(name: &str) -> ImageAsset {
    match name {
        "desktop" => DESKTOP,
        "studio" => STUDIO,
        "server" => SERVER,
        _ => LAPTOP,
    }
}

/// What was typed. It outlives a step back.
#[derive(Clone, Copy)]
struct Draft {
    address: Signal<String>,
    user: Signal<String>,
    secret: Signal<String>,
    by_key: Signal<bool>,
    name: Signal<String>,
    icon: Signal<String>,
    failed: Signal<Option<String>>,
}

pub fn sheet_of(card: Signal<Option<Card>>) -> impl IntoElement {
    // The computer this card made, until it is known to work.
    let made = signal(None::<String>);
    let leave = move || {
        if let Some(id) = made.get_untracked() {
            made.set(None);
            if store::live_now(&id).is_some_and(|l| l.state.phase != Phase::Online) {
                store::remove(&id);
            }
        }
        card.set(None);
    };
    sheet()
        .open(move || Some(card.with(Option::is_some)))
        .on_open_change(move |e: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = e {
                leave();
            }
        })
        .close_on_swipe(true)
        .backdrop_class("bg-black/30")
        .child(dynamic(move || card.get().map(|c| body(c, card, made, leave))))
}

fn body(card: Card, shown: Signal<Option<Card>>, made: Signal<Option<String>>, leave: impl Fn() + Copy + 'static) -> impl IntoElement {
    let old = match &card {
        Card::Edit(old) => Some(old.clone()),
        _ => None,
    };
    let text_of = |get: fn(&Computer) -> String| signal(old.as_ref().map(get).unwrap_or_default());
    let draft = Draft {
        address: text_of(|c| if c.port == 22 { c.address.clone() } else { format!("{}:{}", c.address, c.port) }),
        user: text_of(|c| c.user.clone()),
        secret: signal(String::new()),
        by_key: signal(false),
        name: signal(untracked(|| old.as_ref().map(Computer::shown_name).unwrap_or_default())),
        icon: signal(old.as_ref().map(Computer::icon).unwrap_or_else(|| "laptop".to_owned())),
        failed: signal(None),
    };
    // The computer being connected to.
    let linked = signal(match &card {
        Card::Link(id) => Some(id.clone()),
        _ => None,
    });
    let answered = signal(false);
    let by_hand = signal(false);
    let invite = match &card {
        Card::Pair(invite) => Some(invite.clone()),
        _ => None,
    };
    let first = match &card {
        Card::New => Stage::Scan,
        Card::Pair(_) => Stage::Pair,
        _ => Stage::Form,
    };
    let stage = signal(if linked.with_untracked(Option::is_some) { Stage::Link } else { first });
    let frame = element_ref();
    let go = {
        let frame = frame.clone();
        move |next: Stage| {
            if stage.get_untracked() != next {
                frame.animate_layout(moves(0.4, 0.8));
                stage.set(next);
            }
        }
    };
    let next = computed(move || {
        let Some(id) = linked.get() else { return if by_hand.get() { Stage::Form } else { first } };
        match store::live(&id).map(|l| (l.state.phase, l.state.sessions.is_some())) {
            Some((Phase::Confirm { .. }, _)) if !answered.get() => Stage::Trust,
            Some((Phase::Online, true)) => Stage::Done,
            _ => Stage::Link,
        }
    });
    let is_new = matches!(card, Card::New | Card::Pair(_));
    {
        let go = go.clone();
        effect(move || {
            let (next, go) = (next.get(), go.clone());
            spawn(async move {
                if next == Stage::Done && !is_new {
                    return leave();
                }
                if next == Stage::Done {
                    haptic(Haptic::Impact(HapticImpact::Medium));
                    let own = linked.with_untracked(|id| id.as_ref().and_then(|id| store::live_now(id)));
                    if let Some(own) = own {
                        draft.name.set(own.shown_name());
                        draft.icon.set(guess(&own.state.offer.os, &own.shown_name()).to_owned());
                    }
                }
                go(next);
            });
        });
    }
    // Back to what was typed; what did not work is not kept.
    let back = move || {
        if let Some(id) = made.get_untracked() {
            store::remove(&id);
            made.set(None);
        }
        if !is_new {
            return leave();
        }
        answered.set(false);
        linked.set(None);
    };
    let old = std::rc::Rc::new(old);
    let around = if on_mac() { middle(view()) } else { view().px(px(8.0)).pb(px(8.0)).items_center() };
    around.child(
        view()
            .element_ref(&frame)
            .w_full()
            .max_w(px(520.0))
            .max_h(move || win().height - keyboard_height() - px(top_edge() + 8.0))
            .rounded(px(42.0))
            .overflow_hidden()
            .bg(SHEET)
            .child(dynamic(move || {
                let enter = motion().entering(
                    MotionSpec::new(KeyframeTiming::new(300.0).easing(Easing::Bezier(0.2, 0.8, 0.2, 1.0)))
                        .values(MotionChannel::Opacity, [0.0, 1.0])
                        .values(MotionChannel::TranslateY, [14.0, 0.0]),
                );
                let paired = move |invite: Invite| match store::pair(invite) {
                    Ok((id, new)) => {
                        // One that was known stays, whatever comes of this.
                        if new {
                            made.set(Some(id.clone()));
                        }
                        draft.failed.set(None);
                        linked.set(Some(id));
                    }
                    Err(why) => draft.failed.set(Some(why)),
                };
                let inside = match stage.get() {
                    Stage::Scan => scan_first(draft.failed, paired, move |i| shown.set(Some(Card::Pair(i))), move || by_hand.set(true), leave).into_element(),
                    Stage::Pair => meant(invite.clone(), draft.failed, paired, leave).into_element(),
                    Stage::Form if let Some(paired) = (*old).clone().filter(|c| c.peer.is_some() || store::is_here(&c.id)) => {
                        paired_form(paired, draft, leave).into_element()
                    }
                    Stage::Form => form(draft, (*old).clone(), frame.clone(), move |id, new| {
                        if new {
                            made.set(Some(id.clone()));
                        }
                        answered.set(false);
                        linked.set(Some(id));
                    }, leave)
                    .into_element(),
                    Stage::Link => link(linked, draft, answered, back).into_element(),
                    Stage::Trust => trust(linked, answered, back).into_element(),
                    Stage::Done => done(linked, draft, move || {
                        made.set(None);
                        leave();
                    })
                    .into_element(),
                };
                let turned = stage.get() == Stage::Form && is_new;
                let back = turned.then(|| {
                    view()
                        .absolute()
                        .top(px(18.0))
                        .left(px(18.0))
                        .size(px(44.0))
                        .rounded(px(22.0))
                        .items_center()
                        .justify_center()
                        .bg(SHEET_CARD)
                        .active(|s| s.opacity(0.6))
                        .role(AccessibilityRole::Button)
                        .label(|| t!("card.back"))
                        .on_press(move || {
                            dismiss_keyboard();
                            by_hand.set(false);
                        })
                        .child(icon(BACK, 20.0, INK))
                });
                view().px(px(20.0)).pt(px(30.0)).pb(px(20.0)).bind_motion(&enter).child(inside).child(back)
            })),
    )
}

fn guess(os: &str, name: &str) -> &'static str {
    let name = name.to_lowercase();
    match () {
        () if name.contains("book") => "laptop",
        () if name.contains("studio") => "studio",
        () if os == "Linux" => "server",
        () => "desktop",
    }
}

fn heading(title: &'static str, line: impl IntoReactive<SharedString>) -> impl IntoElement {
    view()
        .items_center()
        .pb(px(22.0))
        .child(text(move || t!(title)).text_size(px(21.0)).font_weight(FontWeight::SEMIBOLD))
        .child(
            text(line)
                .mt(px(10.0))
                .max_w(px(290.0))
                .text_center()
                .text_size(px(15.0))
                .line_height(px(21.5))
                .text_color(INK2),
        )
}

/// The other choice: a glass button as wide as the main one. `label` is the
/// key of its words.
pub fn plain_button(label: &'static str, press: impl Fn() + 'static) -> View {
    view()
        .h(px(54.0))
        .mt(px(10.0))
        .rounded(px(27.0))
        .items_center()
        .justify_center()
        .glass_effect(GlassEffect::Regular.interactive())
        .bg(SHEET_CARD)
        .role(AccessibilityRole::Button)
        .on_press(press)
        .child(text(move || t!(label)).text_size(px(17.0)).font_weight(FontWeight::MEDIUM))
}

fn label(of: &'static str) -> impl IntoElement {
    text(move || t!(of)).px(px(14.0)).mt(px(15.0)).mb(px(7.0)).text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD)
}

fn field(name: &'static str, hint: &'static str, value: Signal<String>, secret: bool, keyboard: KeyboardType) -> impl IntoElement {
    input()
        .masked(secret)
        .keyboard_type(keyboard)
        .value(move || value.get())
        .on_change(move |text: &str| value.set(text.to_owned()))
        .placeholder(move || t!(hint))
        .placeholder_color(quiet_ink)
        .label(move || t!(name))
        .auto_capitalize(AutoCapitalize::None)
        .auto_correct(false)
        .h(px(50.0))
        .rounded(px(25.0))
        .bg(SHEET_CARD)
        .px(px(18.0))
        .text_size(px(16.5))
        .text_color(INK)
}

/// Two choices with a slab that slides under the one taken.
fn choice(names: [&'static str; 2], second: Signal<bool>, frame: ElementRef) -> impl IntoElement {
    let slab = element_ref();
    let half = move |at: bool| {
        let (slab, frame) = (slab.clone(), frame.clone());
        view()
            .flex_1()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .on_press(move || {
                if second.get_untracked() != at {
                    buzz();
                    let _ = &slab;
                    frame.animate_layout(moves(0.42, 0.78));
                    second.set(at);
                }
            })
            .child(text(move || t!(names[usize::from(at)])).text_size(px(15.0)))
    };
    view()
        .flex_row()
        .h(px(40.0))
        .rounded(px(20.0))
        .p(px(3.0))
        .bg(FIELD)
        .child(
            view()
                .absolute()
                .top(px(3.0))
                .bottom(px(3.0))
                .left(move || percentage(if second.get() { 0.5 } else { 0.01 }))
                .w(percentage(0.49))
                .rounded(px(17.0))
                .bg(AdaptiveColor::rgb(0xFCFCFD, 0x6E6E74))
                .shadow_sm(),
        )
        .child(half(false))
        .child(half(true))
}

/// The way in for a computer that runs Comet; the others are below it.
fn scan_first(
    failed: Signal<Option<String>>,
    paired: impl Fn(Invite) + Copy + 'static,
    pasted: impl Fn(Invite) + Copy + 'static,
    by_hand: impl Fn() + 'static,
    leave: impl Fn() + 'static,
) -> impl IntoElement {
    let paste = move || {
        spawn(async move {
            match Invite::from_link(&clipboard_text().await) {
                Some(invite) => pasted(invite),
                None => failed.set(Some(t!("card.no_link"))),
            }
        });
    };
    let press = move || {
        spawn(async move {
            match scan().await {
                Scan::Link(link) => match Invite::from_link(&link) {
                    Some(invite) => paired(invite),
                    None => failed.set(Some(t!("common.not_a_code"))),
                },
                Scan::NotAllowed => failed.set(Some(t!("card.no_camera"))),
                Scan::Nothing => {}
            }
        });
    };
    let scans = crate::scan::can();
    let other = |label: &'static str, press: Rc<dyn Fn()>| {
        view()
            .h(px(48.0))
            .items_center()
            .justify_center()
            .active(|s| s.opacity(0.5))
            .role(AccessibilityRole::Button)
            .on_press(move || press())
            .child(text(move || t!(label)).text_size(px(16.0)).text_color(BLUE))
    };
    let step = |n: &'static str, line: &'static str| {
        view()
            .flex_row()
            .gap(px(12.0))
            .child(
                view()
                    .size(px(24.0))
                    .rounded(px(12.0))
                    .items_center()
                    .justify_center()
                    .bg(FIELD)
                    .child(text(n).text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(text(move || t!(line)).flex_1().text_size(px(16.0)).line_height(px(24.0)))
    };
    view()
        .child(heading("common.add_computer", || t!("card.hint")))
        .child(
            view()
                .gap(px(13.0))
                .px(px(10.0))
                .pt(px(4.0))
                .pb(px(24.0))
                .child(step("1", if scans { "card.scan.1" } else { "card.paste.1" }))
                .child(step("2", if scans { "card.scan.2" } else { "card.paste.2" }))
                .child(step("3", if scans { "card.scan.3" } else { "card.paste.3" })),
        )
        .child(dynamic(move || {
            failed.get().map(|why| text(why).text_center().pb(px(14.0)).text_color(RED).text_size(px(15.0)))
        }))
        .child(if scans {
            main_button("card.scan", || true, press).into_element()
        } else {
            main_button("card.paste", || true, paste).into_element()
        })
        .child(scans.then(|| other("card.paste", Rc::new(paste)).mt(px(6.0))))
        .child(other("card.by_ssh", Rc::new(by_hand)).mt(px(if scans { -6.0 } else { 6.0 })))
        // A phone swipes it away.
        .child(on_mac().then(|| plain_button("common.cancel", leave)))
}

/// Any page could hold such a link, so nothing is done before a yes.
fn meant(
    invite: Option<Invite>,
    failed: Signal<Option<String>>,
    paired: impl Fn(Invite) + Copy + 'static,
    leave: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let name = invite.as_ref().map(|i| i.name.clone()).unwrap_or_default();
    view()
        .child(text(|| t!("card.pair")).text_center().text_size(px(16.0)).text_color(INK2))
        // What is to be recognized.
        .child(text(name).text_center().mt(px(8.0)).mb(px(12.0)).text_size(px(24.0)).font_weight(FontWeight::SEMIBOLD))
        .child(
            text(|| t!(if on_mac() { "card.pair.link" } else { "card.pair.code" }))
                .text_center()
                .pb(px(22.0))
                .text_size(px(15.0))
                .text_color(INK2),
        )
        .child(dynamic(move || {
            failed.get().map(|why| text(why).text_center().pb(px(14.0)).text_color(RED).text_size(px(15.0)))
        }))
        .child(main_button("common.pair", || true, move || {
            if let Some(invite) = invite.clone() {
                paired(invite);
            }
        }))
        .child(plain_button("common.cancel", leave))
}

/// What can be changed of a paired computer.
fn paired_form(old: Computer, draft: Draft, leave: impl Fn() + Copy + 'static) -> impl IntoElement {
    let (id, gone_id) = (old.id.clone(), old.id.clone());
    let mine = store::is_here(&id);
    let line = move || t!(if mine { "card.mine" } else { "card.paired" });
    let shown = untracked(|| old.shown_name());
    let save = move || {
        let named = draft.name.get_untracked().trim().to_owned();
        store::dress(&id, if named.is_empty() || named == shown { old.name.clone() } else { named }, draft.icon.get_untracked());
        dismiss_keyboard();
        leave();
    };
    view()
        .child(heading("common.edit_computer", line))
        .child(label("common.name"))
        .child(field("common.name", "card.name.hint", draft.name, false, KeyboardType::Default))
        .child(pictures(draft.icon).mt(px(14.0)))
        .child(main_button("common.save", || true, save).mt(px(22.0)))
        .child((!mine).then(|| gone(gone_id, signal(false), leave)))
}

fn form(
    draft: Draft,
    old: Option<Computer>,
    frame: ElementRef,
    connect: impl Fn(String, bool) + 'static,
    leave: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let is_old = old.is_some();
    let Draft { address, user, secret, by_key, failed, .. } = draft;
    let ready = move || {
        let filled = |f: Signal<String>| f.with(|t| !t.trim().is_empty());
        filled(address) && filled(user) && (is_old || by_key.get() || filled(secret))
    };
    let removed = old.as_ref().map(|c| c.id.clone());
    let sure = signal(false);
    let save = move || {
        if !ready() {
            return;
        }
        let whole = address.get_untracked().trim().to_owned();
        let (place, port) = match whole.rsplit_once(':') {
            Some((place, port)) if !place.contains(':') => (place.to_owned(), port.parse().ok()),
            _ => (whole.clone(), Some(22)),
        };
        let Some(port) = port else {
            return failed.set(Some(t!("card.bad_port")));
        };
        let text = secret.get_untracked();
        // Left empty, the saved one stays.
        let auth = match () {
            () if by_key.get_untracked() => match keychain::phone_key() {
                Ok(key) => Some(Auth::Key(key)),
                Err(why) => return failed.set(Some(t!("common.keychain_full", why = why))),
            },
            () if text.is_empty() => None,
            () if text.contains("PRIVATE KEY-----") => Some(Auth::Key(text)),
            () => Some(Auth::Password(text)),
        };
        // Another address is another computer to recognize.
        let trusted = old.as_ref().filter(|c| c.address == place && c.port == port).and_then(|c| c.trusted.clone());
        let named = draft.name.get_untracked().trim().to_owned();
        let id = match &old {
            Some(old) => old.id.clone(),
            None => format!("{:x}", std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos()),
        };
        let computer = Computer {
            id: id.clone(),
            name: if named.is_empty() { place.clone() } else { named },
            address: place,
            port,
            user: user.get_untracked().trim().to_owned(),
            trusted,
            icon: draft.icon.get_untracked(),
            peer: old.as_ref().and_then(|c| c.peer.clone()),
        };
        dismiss_keyboard();
        match store::put(computer, auth) {
            Ok(()) => {
                failed.set(None);
                connect(id, !is_old);
            }
            Err(why) => failed.set(Some(t!("common.keychain_full", why = why))),
        }
    };
    view()
        .child(heading(
            if is_old { "common.edit_computer" } else { "card.ssh" },
            || t!("card.ssh.hint"),
        ))
        .child(is_old.then(|| {
            view()
                .child(label("common.name"))
                .child(field("common.name", "card.name.hint", draft.name, false, KeyboardType::Default))
                .child(pictures(draft.icon).mt(px(14.0)))
        }))
        .child(label("card.address"))
        .child(field("card.address", "card.address.hint", address, false, KeyboardType::Url))
        .child(label("common.user"))
        .child(field("common.user", "card.user.hint", user, false, KeyboardType::Default))
        .child(label("card.sign_in"))
        .child(choice(["card.by_password", "card.by_key"], by_key, frame))
        .child(view().h(px(10.0)))
        .child(
            when(move || by_key.get(), phone_key).otherwise(move || {
                let hint = if is_old { "card.password.old" } else { "card.password.hint" };
                field("card.password", hint, secret, true, KeyboardType::Default)
            }),
        )
        .child(dynamic(move || {
            failed.get().map(|why| text(why).px(px(14.0)).pt(px(10.0)).text_color(RED).text_size(px(15.0)))
        }))
        .child(main_button(if is_old { "common.save" } else { "common.connect" }, ready, save).mt(px(22.0)))
        .child(removed.map(|id| gone(id, sure, leave)))
}

fn gone(id: String, sure: Signal<bool>, leave: impl Fn() + Copy + 'static) -> impl IntoElement {
            view()
                .min_h(px(44.0))
                .mt(px(8.0))
                .items_center()
                .justify_center()
                .role(AccessibilityRole::Button)
                .active(|s| s.opacity(0.45))
                .on_press(move || {
                    if sure.get_untracked() {
                        leave();
                        store::remove(&id);
                    } else {
                        sure.set(true);
                    }
                })
                .child(
                    text(move || t!(if sure.get() { "card.remove.sure" } else { "card.remove" }))
                        .text_size(px(17.0))
                        .text_color(RED),
                )
}

/// How the computer comes to know this phone's key.
fn phone_key() -> AnyElement {
    let copied = signal(false);
    let line = match keychain::phone_key().map(|key| comet_core::ssh::public_key(&key)) {
        Ok(Some(line)) => line,
        _ => return text(|| t!("card.key.none")).px(px(14.0)).text_color(RED).into_element(),
    };
    let command = format!("mkdir -p ~/.ssh && echo '{line}' >> ~/.ssh/authorized_keys");
    view()
        .rounded(px(22.0))
        .bg(SHEET_CARD)
        .pl(px(18.0))
        .pr(px(6.0))
        .py(px(6.0))
        .flex_row()
        .items_center()
        .child(
            text(|| t!("card.key.how"))
                .flex_1()
                .py(px(8.0))
                .text_size(px(14.0))
                .line_height(px(20.0))
                .text_color(INK2),
        )
        .child(dynamic(move || {
            let command = command.clone();
            home::small(if copied.get() { "card.key.copied" } else { "card.key.copy" }, move || {
                let _ = set_clipboard_text(command.clone());
                buzz();
                copied.set(true);
            })
        }))
        .into_element()
}

fn link(
    linked: Signal<Option<String>>,
    draft: Draft,
    answered: Signal<bool>,
    back: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let live = computed(move || linked.get().and_then(|id| store::live(&id)));
    let fault = computed(move || {
        live.with(|l| match l.as_ref().map(|l| &l.state.phase) {
            Some(Phase::Failed(fault)) => Some(home::why(fault)),
            _ => None,
        })
    });
    // How many steps are behind.
    let at = computed(move || {
        live.with(|l| match l.as_ref().map(|l| &l.state.phase) {
            Some(Phase::Online) => 2,
            Some(Phase::Confirm { .. }) => 1,
            _ => usize::from(answered.get()),
        })
    });
    let step = move |n: usize, name: &'static str| {
        view()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .child(dynamic(move || {
                let (at, stuck) = (at.get(), fault.with(Option::is_some));
                let round = view().size(px(22.0)).rounded(px(11.0)).items_center().justify_center();
                match () {
                    () if at > n => round.bg(rgb(0x2FB457)).child(image(CHECK).size(px(13.0)).tint_color(white())),
                    () if at == n && stuck => round.bg(RED).child(image(CLOSE).size(px(11.0)).tint_color(white())),
                    () if at == n => round.border(px(2.0)).border_color(BLUE).border_r_color(rgba(0)).animate_spin(),
                    () => round.border(px(2.0)).border_color(SHEET_LINE),
                }
            }))
            .child(text(move || t!(name)).text_size(px(16.5)).text_color(move || if at.get() >= n { INK } else { INK3 }))
    };
    let paired = live.with_untracked(|l| l.as_ref().is_some_and(|l| l.computer.peer.is_some()));
    let place = if paired { live.with_untracked(|l| l.as_ref().map(|l| l.computer.shown_name()).unwrap_or_default()) } else { draft.address.get_untracked() };
    let place = if place.is_empty() {
        live.with_untracked(|l| l.as_ref().map(|l| l.computer.address.clone()).unwrap_or_default())
    } else {
        place
    };
    view()
        .child(when(move || fault.with(Option::is_none), || view().items_center().pt(px(22.0)).child(comet(76.0, SHEET))))
        .child(dynamic(move || heading(if fault.with(Option::is_some) { "common.not_reached" } else { "common.connecting" }, place.clone())))
        .child(
            view()
                .gap(px(18.0))
                .px(px(24.0))
                .pt(px(6.0))
                .pb(px(24.0))
                .child(step(0, "card.finding"))
                .child(step(1, "card.checking"))
                .child(step(2, "card.reading")),
        )
        .child(dynamic(move || {
            fault.get().map(|why| {
                text(why).text_center().pb(px(14.0)).text_size(px(15.0)).line_height(px(21.0)).text_color(RED)
            })
        }))
        .child(when(move || fault.with(Option::is_some), move || {
            main_button(if paired { "common.back" } else { "card.back_to_edit" }, || true, back)
        })
        .otherwise(move || plain_button("common.cancel", back)))
}

fn trust(linked: Signal<Option<String>>, answered: Signal<bool>, back: impl Fn() + Copy + 'static) -> impl IntoElement {
    let live = linked.get_untracked().and_then(|id| store::live_now(&id));
    let (algorithm, print) = match live.as_ref().map(|l| &l.state.phase) {
        Some(Phase::Confirm { algorithm, fingerprint }) => (algorithm.clone(), fingerprint.clone()),
        _ => Default::default(),
    };
    let kind = ["ed25519", "ecdsa", "rsa"].into_iter().find(|kind| algorithm.contains(kind)).unwrap_or("*");
    let command = format!("ssh-keygen -lf /etc/ssh/ssh_host_{kind}_key.pub");
    let (yes, no) = (live.clone(), live);
    view()
        .child(heading("card.trust", || t!("card.trust.how")))
        .child(
            view()
                .rounded(px(22.0))
                .bg(SHEET_CARD)
                .px(px(18.0))
                .py(px(15.0))
                .mb(px(8.0))
                .gap(px(8.0))
                .child(text(command).font_family("Menlo").text_size(px(12.0)).line_height(px(18.0)).text_color(INK2).select_text())
                .child(text(print).font_family("Menlo").text_size(px(14.0)).line_height(px(23.0)).select_text()),
        )
        .child(plain_button("common.cancel", move || {
            if let Some(live) = &no {
                live.host.answer(false);
            }
            back();
        }))
        .child(
            main_button("card.trust.yes", || true, move || {
                if let Some(live) = &yes {
                    live.host.answer(true);
                }
                answered.set(true);
            })
            .mt(px(10.0)),
        )
}

fn pictures(chosen: Signal<String>) -> View {
    view().flex_row().justify_center().gap(px(12.0)).child(
        PICTURES
            .map(|name| {
                let on = move || chosen.with(|c| c == name);
                view()
                    .size(px(56.0))
                    .rounded(px(20.0))
                    .items_center()
                    .justify_center()
                    .bg(move || if on() { BLUE } else { SHEET_CARD })
                    .role(AccessibilityRole::Button)
                    .label(name)
                    .on_press(move || {
                        buzz();
                        chosen.set(name.to_owned());
                    })
                    .child(image(picture(name)).size(px(27.0)).tint_color(move || if on() { WHITE } else { INK2 }))
            })
            .into_iter()
            .collect::<Vec<_>>(),
    )
}

fn done(linked: Signal<Option<String>>, draft: Draft, finish: impl Fn() + 'static) -> impl IntoElement {
    let id = linked.get_untracked().unwrap_or_default();
    let found = store::live_now(&id).map(|l| l.sources()).unwrap_or_default();
    let names: Vec<_> = found.iter().map(|s| s.name()).collect();
    let line = move || match names[..] {
        [] => t!("card.none_found"),
        [one] => t!("card.found", names = one),
        [a, b] => t!("card.found", names = t!("card.two", a = a, b = b)),
        [a, b, c, ..] => t!("card.found", names = t!("card.three", a = a, b = b, c = c)),
    };
    view()
        .child(heading("common.connected", line))
        .child(pictures(draft.icon).mb(px(14.0)))
        .child(field("common.name", "common.name", draft.name, false, KeyboardType::Default))
        .child(
            main_button("card.done", || true, move || {
                let name = draft.name.get_untracked().trim().to_owned();
                let own = store::computer(&id).map(|c| c.address).unwrap_or_default();
                store::dress(&id, if name.is_empty() { own } else { name }, draft.icon.get_untracked());
                finish();
            })
            .mt(px(16.0)),
        )
}
