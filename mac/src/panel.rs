//! The panel under the icon: one card that turns into what matters now
//! (`design/site/mac.html`).

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::STANDARD};
use comet_host::{
    desk::{
        What,
        errand::{Errands, Failed, Fault},
    },
    keeper::Phone,
};
use nsh_base::input;
use nsh_core::{
    GlassEffect,
    element::{
        AdaptiveColor,
        desktop::{launch_at_login, set_launch_at_login},
    },
    prelude::*,
};

use crate::here::{Here, browse};

pub const WIDE: f32 = 324.0;

const INK: AdaptiveColor = AdaptiveColor::rgb(0x1B1B1E, 0xF5F5F7);
const INK2: AdaptiveColor = AdaptiveColor::rgb(0x55575D, 0xB4B4BB);
const BLUE: AdaptiveColor = AdaptiveColor::rgb(0x0A5CFF, 0x1F7BFF);
const GREEN: AdaptiveColor = AdaptiveColor::rgb(0x1E9A44, 0x33C058);
const RED: AdaptiveColor = AdaptiveColor::rgb(0xC4321F, 0xFF7A6B);
fn soft() -> AdaptiveColor {
    AdaptiveColor::new(rgba(0x787C8C2E), rgba(0xFFFFFF1F))
}

const FACE: ImageAsset = asset!("tray.svg");
const GLOBE: ImageAsset = asset!("icons/globe.svg");
const DESKTOP: ImageAsset = asset!("icons/desktop.svg");
const CURSOR: ImageAsset = asset!("icons/cursor.svg");
const LAPTOP: ImageAsset = asset!("icons/laptop.svg");
const SCREENS: ImageAsset = asset!("icons/screens.svg");
const NEXT: ImageAsset = asset!("icons/next.svg");
const PHONE: ImageAsset = asset!("icons/phone.svg");
const ADD: ImageAsset = asset!("icons/plusc.svg");
const CHECK: ImageAsset = asset!("icons/check.svg");
const CLOSE: ImageAsset = asset!("icons/x.svg");

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    Broken(String),
    Setup,
    Pair,
    Ready,
    /// The key of the phone that sees the screen.
    Watched(String),
}

pub fn panel(here: Here, connect: impl Fn() + Copy + 'static) -> impl IntoElement {
    // Asked for by hand: a code for one more phone, or on without a screen.
    let (more, skipped) = (signal(false), signal(false));
    let stage = computed(move || {
        if let Some(why) = here.broken.get() {
            return Stage::Broken(why);
        }
        let (watching, none) = here.state.with(|s| (s.watching.clone(), s.phones.is_empty()));
        match watching {
            Some(key) => Stage::Watched(key),
            None if !(here.may_see.get() && here.may_touch.get()) && !skipped.get() => Stage::Setup,
            None if none || more.get() => Stage::Pair,
            None => Stage::Ready,
        }
    });
    // A phone came in with the code that was asked for.
    let known = stored(here.state.with_untracked(|s| s.phones.len()));
    effect(move || {
        let now = here.state.with(|s| s.phones.len());
        if now > known.with(|k| std::mem::replace(k, now)) {
            more.set(false);
        }
    });
    view()
        .w(px(WIDE))
        .rounded(px(26.0))
        .overflow_hidden()
        .backdrop_blur(px(24.0))
        .glass_effect(GlassEffect::Regular)
        .bg(AdaptiveColor::new(rgba(0xFAFBFDB8), rgba(0x2A2C33A8)))
        .p(px(18.0))
        .child(dynamic(move || {
            let enter = motion().entering(
                MotionSpec::new(KeyframeTiming::new(240.0).easing(Easing::EaseOut))
                    .values(MotionChannel::Opacity, [0.0, 1.0])
                    .values(MotionChannel::TranslateY, [6.0, 0.0]),
            );
            view().bind_motion(&enter).child(match stage.get() {
                Stage::Broken(why) => broken(why).into_element(),
                Stage::Setup => setup(here, move || skipped.set(true)).into_element(),
                Stage::Pair => pair(here, more, connect).into_element(),
                Stage::Ready => ready(here, more, skipped, connect).into_element(),
                Stage::Watched(key) => watched(here, key).into_element(),
            })
        }))
}

fn head(title: &'static str, line: impl IntoReactive<SharedString>, end: Option<AnyElement>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(11.0))
        .child(
            view()
                .size(px(34.0))
                .rounded(px(10.0))
                .items_center()
                .justify_center()
                .bg(BLUE)
                .child(image(FACE).size(px(27.0)).tint_color(white())),
        )
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(text(move || t!(title)).text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).text_color(INK))
                .child(text(line).text_size(px(12.5)).line_height(px(17.0)).text_color(INK2)),
        )
        .child(end)
}

/// Lines in a card, a hair between them.
fn list(lines: impl IntoIterator<Item = AnyElement>) -> View {
    let mut card = view()
        .mt(px(13.0))
        .px(px(13.0))
        .rounded(px(16.0))
        .bg(AdaptiveColor::new(rgba(0xFFFFFF99), rgba(0xFFFFFF14)));
    for (n, line) in lines.into_iter().enumerate() {
        if n > 0 {
            card = card.child(view().h(px(1.0)).bg(soft()));
        }
        card = card.child(line);
    }
    card
}

fn line(icon: Option<ImageAsset>, name: impl IntoReactive<SharedString>, under: Option<AnyElement>, end: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(11.0))
        .min_h(px(46.0))
        .py(px(8.0))
        .child(icon.map(|i| image(i).size(px(18.0)).tint_color(INK2)))
        .child(
            view()
                .flex_1()
                .gap(px(1.0))
                .child(text(name).number_of_lines(1).text_size(px(13.5)).text_color(INK))
                .child(under),
        )
        .child(end)
}

fn small(line: impl IntoReactive<SharedString>) -> AnyElement {
    text(line).text_size(px(12.0)).line_height(px(16.0)).text_color(INK2).into_element()
}

fn button(label: &'static str, main: bool, press: impl Fn() + 'static) -> View {
    view()
        .h(px(28.0))
        .px(px(13.0))
        .rounded(px(14.0))
        .items_center()
        .justify_center()
        .bg(if main { BLUE } else { soft() })
        .active(|s| s.opacity(0.7))
        .role(AccessibilityRole::Button)
        .label(move || t!(label))
        .on_press(press)
        .child(
            text(move || t!(label))
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if main { AdaptiveColor::rgb(0xFFFFFF, 0xFFFFFF) } else { INK }),
        )
}

fn switch(name: &'static str, on: impl Fn() -> bool + Copy + 'static, flip: impl Fn() + 'static) -> impl IntoElement {
    view()
        .w(px(46.0))
        .h(px(20.0))
        .rounded(px(10.0))
        .role(AccessibilityRole::Switch)
        .label(move || t!(name))
        .on_press(flip)
        .bg(move || if on() { AdaptiveColor::rgb(0x33C058, 0x33C058) } else { AdaptiveColor::new(rgba(0x787C8C5C), rgba(0xFFFFFF38)) })
        .transition_colors()
        .duration(250.0)
        .child(
            view()
                .absolute()
                .left(px(2.0))
                .top(px(2.0))
                .w(px(27.0))
                .h(px(16.0))
                .rounded(px(8.0))
                .bg(white())
                .shadow_sm()
                .translate_x(move || px(if on() { 15.0 } else { 0.0 }))
                .transition_transform()
                .duration(300.0)
                .ease_out(),
        )
}

fn broken(why: String) -> impl IntoElement {
    view()
        .child(head("panel.broken", || t!("panel.cut_off"), None))
        .child(text(why).mt(px(12.0)).text_size(px(12.5)).line_height(px(18.0)).text_color(RED))
}

fn setup(here: Here, skip: impl Fn() + 'static) -> impl IntoElement {
    let step = move |icon, name: &'static str, why: &'static str, ok: Signal<bool>, label: &'static str, ask: fn(Here)| {
        line(
            Some(icon),
            move || t!(name),
            Some(small(move || t!(why))),
            dynamic(move || match ok.get() {
                true => image(CHECK).size(px(18.0)).tint_color(GREEN).into_element(),
                false => button(label, true, move || ask(here)).into_element(),
            }),
        )
        .into_element()
    };
    let left = move || 2 - u8::from(here.may_see.get()) - u8::from(here.may_touch.get());
    view()
        .child(head("panel.setup", move || t!(if left() == 1 { "panel.steps.one" } else { "panel.steps.more" }, n = left()), None))
        .child(list([
            step(DESKTOP, "panel.see", "panel.see.why", here.may_see, "common.allow", Here::ask_to_see),
            step(CURSOR, "panel.touch", "panel.touch.why", here.may_touch, "common.allow", Here::ask_to_touch),
        ]))
        .child(abroad(here))
        .child(
            view().mt(px(12.0)).items_center().child(button("panel.later", false, skip)),
        )
}

/// Away from home the phone needs a network of its own to this computer.
fn abroad(here: Here) -> impl IntoElement {
    list([line(
        Some(GLOBE),
        "Tailscale",
        Some(small(move || t!(if here.abroad.get() { "panel.abroad" } else { "panel.at_home" }))),
        dynamic(move || match here.abroad.get() {
            true => image(CHECK).size(px(18.0)).tint_color(GREEN).into_element(),
            false => button("panel.get", false, || browse("https://tailscale.com/download/mac")).into_element(),
        }),
    )
    .into_element()])
}

fn pair(here: Here, more: Signal<bool>, connect: impl Fn() + Copy + 'static) -> impl IntoElement {
    let code = signal(here.invite());
    let (over, copied) = (signal(false), signal(false));
    let made = stored(Instant::now());
    // Another turn makes a new code.
    let turn = signal(0u32);
    effect(move || {
        turn.get();
        let left = code.with_untracked(|c| c.as_ref().map(|c| c.1)).unwrap_or_default();
        // A copy of it may be used while the panel is closed.
        let since = Instant::now();
        made.with(|m| *m = since);
        spawn(async move {
            timer(left).await;
            over.set(true);
        });
    });
    cleanup(move || here.end_invite());
    let again = move || {
        code.set(here.invite());
        over.set(false);
        copied.set(false);
        turn.update(|t| *t += 1);
    };
    let first = here.state.with_untracked(|s| s.phones.is_empty());
    let back = (!first).then(|| {
        view()
            .size(px(28.0))
            .rounded(px(14.0))
            .items_center()
            .justify_center()
            .bg(soft())
            .role(AccessibilityRole::Button)
            .label(|| t!("common.back"))
            .on_press(move || more.set(false))
            .child(image(CLOSE).size(px(13.0)).tint_color(INK))
            .into_element()
    });
    view()
        .child(head("panel.pair", || t!("panel.pair.how"), back))
        .child(
            view().mt(px(16.0)).mb(px(12.0)).self_center().size(px(196.0)).rounded(px(24.0)).bg(white()).p(px(14.0)).child(
                dynamic(move || {
                    if over.get() {
                        return view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap(px(12.0))
                            .child(text(|| t!("panel.code.over")).text_size(px(13.5)).text_color(rgb(0x1B1B1E)))
                            .child(button("panel.code.new", true, again))
                            .into_element();
                    }
                    let picture = code.with(|c| c.as_ref().and_then(|(c, _)| drawn(c)));
                    image(picture.unwrap_or_default()).label(|| t!("panel.code")).size(px(168.0)).into_element()
                }),
            ),
        )
        .child(
            text(|| t!("panel.code.time"))
                .text_center()
                .text_size(px(12.5))
                .text_color(INK2),
        )
        .child(when(move || !over.get(), move || {
            list([line(
                Some(LAPTOP),
                || t!("panel.link"),
                Some(small(move || t!(if copied.get() { "panel.link.copied" } else { "panel.link.how" }))),
                dynamic(move || {
                    button(if copied.get() { "panel.link.again" } else { "panel.link.copy" }, !copied.get(), move || {
                        if let Some((link, left)) = code.get_untracked() {
                            here.give(&link, left.saturating_sub(made.get().elapsed()));
                            copied.set(true);
                        }
                    })
                }),
            )
            .into_element()])
        }))
        .child(first.then(|| outward(connect)))
}

/// The other way round: a window with the terminals of this Mac, and of others.
fn outward(connect: impl Fn() + 'static) -> View {
    list([line(Some(SCREENS), || t!("panel.window"), None, image(NEXT).size(px(13.0)).tint_color(INK2))
        .role(AccessibilityRole::Button)
        .label(|| t!("panel.window"))
        .active(|s| s.opacity(0.5))
        .on_press(connect)
        .into_element()])
}

/// The code as a picture, sharp at any size.
fn drawn(link: &str) -> Option<String> {
    let code = qrcode::QrCode::with_error_correction_level(link, qrcode::EcLevel::M).ok()?;
    let wide = code.width();
    let mut path = String::new();
    for (n, dark) in code.to_colors().iter().enumerate() {
        if *dark == qrcode::Color::Dark {
            path += &format!("M{} {}h1v1h-1z", n % wide, n / wide);
        }
    }
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {wide} {wide}" shape-rendering="crispEdges"><path d="{path}" fill="#111"/></svg>"##
    );
    Some(format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)))
}

fn ready(here: Here, more: Signal<bool>, skipped: Signal<bool>, connect: impl Fn() + Copy + 'static) -> impl IntoElement {
    let paused = move || here.state.with(|s| s.paused);
    let at_login = signal(false);
    spawn(async move { at_login.set(launch_at_login().await) });
    let phones = move || here.state.with(|s| s.phones.clone());
    let line_of = move |phone: Phone| {
        let (sure, over) = (signal(false), signal(false));
        let key = phone.key.clone();
        let is_here = {
            let key = key.clone();
            move || here.state.with(|s| s.here.contains(&key))
        };
        let end = {
            let (key, is_here) = (key.clone(), is_here.clone());
            dynamic(move || {
                let key = key.clone();
                if sure.get() {
                    return button("panel.unpair.sure", true, move || here.forget(&key)).bg(RED).into_element();
                }
                let told = if is_here() { way(here, &key) } else { String::new() };
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(small(told))
                    // Only while pointed at: a cross beside the connection
                    // would read as closing that.
                    .child(
                        view()
                            .size(px(24.0))
                            .rounded(px(12.0))
                            .items_center()
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label(|| t!("panel.unpair"))
                            .opacity(move || if over.get() { 1.0_f32 } else { 0.0 })
                            .active(|s| s.opacity(0.5))
                            .on_press(move || {
                                sure.set(true);
                                spawn(async move {
                                    timer(Duration::from_secs(4)).await;
                                    sure.set(false);
                                });
                            })
                            .child(image(CLOSE).size(px(12.0)).tint_color(INK2)),
                    )
                    .into_element()
            })
        };
        let seen = phone.seen;
        line(Some(if phone.name.contains("Phone") { PHONE } else { LAPTOP }), phone.name, Some(small(move || if is_here() { t!("common.connected") } else { ago(seen) })), end)
            .on_mouse_enter(move |_: &MouseEvent| over.set(true))
            .on_mouse_leave(move |_: &MouseEvent| over.set(false))
    };
    let missing = move || !(here.may_see.get() && here.may_touch.get());
    view()
        .child(dynamic(move || {
            let count = here.state.with(|s| s.phones.len());
            let (title, line) = match paused() {
                true => ("panel.paused", t!("panel.cut_off")),
                false => ("panel.ready", t!(if count == 1 { "panel.paired.one" } else { "panel.paired.more" }, n = count)),
            };
            head(title, line, Some(switch("panel.open", move || !paused(), move || {
                here.pause(!here.state.with_untracked(|s| s.paused));
            }).into_element()))
        }))
        .child(when(missing, move || {
            list([line(
                Some(DESKTOP),
                || t!("panel.no_control"),
                Some(small(|| t!("panel.no_control.why"))),
                button("panel.no_control.go", true, move || skipped.set(false)),
            )
            .into_element()])
        }))
        .child(list([
            view().child(each(phones, |p: &Phone| p.key.clone(), move |phone, _| line_of(phone.get_untracked()))).into_element(),
            line(Some(ADD), || t!("panel.pair"), None, view())
                .role(AccessibilityRole::Button)
                .label(|| t!("panel.pair"))
                .active(|s| s.opacity(0.5))
                .on_press(move || more.set(true))
                .into_element(),
        ]))
        .child(outward(connect))
        .child(when(move || !here.abroad.get(), move || abroad(here)))
        .child(list([
            line(None, || t!("panel.at_login"), None, switch("panel.at_login", move || at_login.get(), move || {
                let on = !at_login.get_untracked();
                spawn(async move {
                    if let Err(error) = set_launch_at_login(on).await {
                        log::warn!("login item: {error}");
                    }
                    at_login.set(launch_at_login().await);
                });
            }))
            .into_element(),
            line(None, || t!("panel.awake"), None, switch("panel.awake", move || here.awake.get(), move || {
                here.stay_awake(!here.awake.get_untracked());
            }))
            .into_element(),
            errands(here).into_element(),
        ]))
}

/// What is run before windows are moved for a phone, and after: two lines to
/// write, behind one that opens.
fn errands(here: Here) -> impl IntoElement {
    let open = signal(false);
    let (before, after) = here.errands.with_untracked(|now| (signal(now.before.clone()), signal(now.after.clone())));
    let written = move || Errands { before: before.get().trim().to_owned(), after: after.get().trim().to_owned() };
    let is_new = computed(move || written() != here.errands.get());
    let save = move || {
        if is_new.get_untracked() {
            here.runs(untracked(written));
        }
    };
    let under = move || match here.failed.get() {
        Some(failed) => why(&failed),
        None => t!("panel.commands.why").into(),
    };
    let field = move |name: &'static str, like: &'static str, value: Signal<String>| {
        view().mt(px(8.0)).gap(px(4.0)).child(small(move || t!(name))).child(
            input()
                .value(move || value.get())
                .on_change(move |text: &str| value.set(text.to_owned()))
                .on_submit(move |_: &str| save())
                .placeholder(move || t!("panel.commands.like", line = like))
                .placeholder_color(|| if dark() { INK2.dark } else { INK2.light })
                .label(move || t!(name))
                // It makes other quotes and dashes of what is typed.
                .auto_correct(false)
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .bg(soft())
                .text_size(px(12.5))
                .text_color(INK),
        )
    };
    view()
        .child(
            line(
                None,
                || t!("panel.commands"),
                Some(
                    text(under)
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(move || if here.failed.with(Option::is_some) { RED } else { INK2 })
                        .into_element(),
                ),
                image(NEXT).size(px(13.0)).tint_color(INK2).rotate(move || deg(if open.get() { 90.0 } else { 0.0 })),
            )
            .role(AccessibilityRole::Button)
            .label(|| t!("panel.commands"))
            .active(|s| s.opacity(0.5))
            .on_press(move || open.update(|open| *open = !*open)),
        )
        .child(when(move || open.get(), move || {
            view()
                .pb(px(12.0))
                .child(field("panel.commands.before", "aerospace enable off", before))
                .child(field("panel.commands.after", "aerospace enable on", after))
                .child(when(move || is_new.get(), move || {
                    view().mt(px(10.0)).flex_row().justify_end().child(button("common.save", true, save))
                }))
        }))
}

fn why(failed: &Failed) -> SharedString {
    let which = if failed.after { t!("panel.commands.after") } else { t!("panel.commands.before") };
    match &failed.why {
        Fault::Slow => t!("panel.commands.slow", which = which),
        Fault::Ended(code, said) => t!("panel.commands.ended", which = which, code = code, said = said),
        Fault::NoStart(why) => t!("panel.commands.ended", which = which, code = "–", said = why),
    }
    .into()
}

fn way(here: Here, key: &str) -> String {
    here.flow.get();
    here.way(key).map_or(String::new(), |(late, _)| format!("{} ms", late.as_millis().max(1)))
}

fn ago(seen: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let past = match now.saturating_sub(seen) {
        0..60 => t!("common.just_now"),
        s @ 60..3600 => t!("common.minutes_ago", n = s / 60),
        s @ 3600..86400 => t!("common.hours_ago", n = s / 3600),
        s => t!(if s / 86400 == 1 { "common.days_ago.one" } else { "common.days_ago.more" }, n = s / 86400),
    };
    t!("common.last_connected", ago = past)
}

fn watched(here: Here, key: String) -> impl IntoElement {
    let name = here.state.with_untracked(|s| s.phones.iter().find(|p| p.key == key).map(|p| p.name.clone())).unwrap_or_default();
    let flow = here.flow;
    let told = move |f: fn(crate::here::Flow) -> String| {
        text(move || f(flow.get())).text_size(px(13.0)).text_color(INK2).tabular_nums()
    };
    view()
        .child(head(
            "panel.watched",
            move || {
                let late = flow.get().late.as_millis();
                if late == 0 { name.clone() } else { format!("{name} · {late} ms") }
            },
            None,
        ))
        .child(list([
            line(None, || t!("panel.sees"), None, told(|f| match f.what {
                What::Opening => t!("panel.sees.opening"),
                What::Windows => t!("panel.sees.windows"),
                What::Display => t!("panel.sees.display"),
                What::Window(name) => name,
                What::Phone => t!("panel.sees.phone"),
            }))
            .into_element(),
            line(None, || t!("panel.picture"), None, told(|f| match f.size {
                (0, _) => "–".into(),
                (w, h) => t!("panel.picture.size", w = w, h = h, fps = f.fps),
            }))
            .into_element(),
            line(None, || t!("panel.rate"), None, told(|f| format!("{:.1} Mbps", f.mbps))).into_element(),
        ]))
        .child(button("common.end_control", false, move || here.end()).h(px(34.0)).rounded(px(17.0)).mt(px(13.0)))
}
