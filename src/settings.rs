//! What can be chosen about the app, in a sheet with pages.

use comet_core::host::Phase;
use nsh_base::{MenuButtonItem, SheetEvent, input, sheet};
use comet_term::{Term, TermOptions, Theme, render::Painter};
use nsh_core::{element::{AdaptiveColor, IntoReactive}, prelude::*};
use nsh_gpu::GpuViewExt;

use crate::{
    store::How,
    card::{self, Card},
    keychain, keys, lock, pane,
    prefs::{self, Cursor, Language, Look, Prefs},
    store, tailnet,
    ui::*,
    words::t,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Computers,
    Look,
    Theme,
    Terminal,
    Keyboard,
    Alerts,
    Safety,
    About,
}

impl Page {
    pub const ALL: [&'static [Page]; 5] = [
        &[Page::General, Page::Computers],
        &[Page::Look, Page::Theme],
        &[Page::Terminal, Page::Keyboard, Page::Alerts],
        &[Page::Safety],
        &[Page::About],
    ];

    pub fn name(self) -> String {
        t!(match self {
            Page::General => "settings.general",
            Page::Computers => "settings.computers",
            Page::Look => "common.looks",
            Page::Theme => "common.terminal_theme",
            Page::Terminal => "common.terminal",
            Page::Keyboard => "common.keyboard",
            Page::Alerts => "settings.alerts",
            Page::Safety => "settings.safety",
            Page::About => "settings.about",
        })
    }

    fn face(self) -> (ImageAsset, u32, u32) {
        match self {
            Page::General => (GEAR, 0x8C9099, 0x8C9099),
            Page::Computers => (LAPTOP, 0xC05CFF, 0x8A35F0),
            Page::Look => (EYE, 0x4B9BFF, 0x1C62F5),
            Page::Theme => (PEN, 0xFF8A4C, 0xF0457A),
            Page::Terminal => (PROMPT, 0x34373B, 0x1D2023),
            Page::Keyboard => (KEYBOARD, 0x8C9099, 0x8C9099),
            Page::Alerts => (BELL, 0xFF5C55, 0xEA2F3B),
            Page::Safety => (LOCK, 0x3FCF6B, 0x1FA84B),
            Page::About => (INFO, 0x5AA9FF, 0x2A6BF0),
        }
    }

    fn value(self) -> String {
        match self {
            Page::Computers => store::ids().len().to_string(),
            Page::Look => look_name(prefs::with(|p| p.look)),
            Page::Theme => theme_name(prefs::with(|p| p.theme)),
            Page::Alerts => t!("settings.alerts.when"),
            Page::About => env!("CARGO_PKG_VERSION").into(),
            _ => String::new(),
        }
    }
}

fn look_name(look: Look) -> String {
    t!(match look {
        Look::Auto => "settings.look.auto",
        Look::Light => "common.light",
        Look::Dark => "common.dark",
    })
}

fn theme_name(theme: Look) -> String {
    t!(match theme {
        Look::Auto => "settings.theme.auto",
        Look::Light => "settings.theme.paper",
        Look::Dark => "settings.theme.graphite",
    })
}

/// The name of the group below it.
fn head(name: &'static str) -> impl IntoElement {
    text(move || t!(name))
        .ml(px(18.0))
        .mb(px(8.0))
        .text_size(px(14.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(INK2)
}

/// A number with a button on either side.
fn stepper(
    name: &'static str,
    line: bool,
    shown: impl Fn() -> String + 'static,
    step: impl Fn(&mut Prefs, i32) + Copy + 'static,
) -> AnyElement {
    let button = move |by: i32, sign: &'static str, what: &'static str| {
        view()
            .w(px(48.0))
            .h(px(34.0))
            .items_center()
            .justify_center()
            .hit_slop(EdgeInsets { top: px(6.0), bottom: px(6.0), left: px(0.0), right: px(0.0) })
            .active(|s| s.opacity(0.4))
            .role(AccessibilityRole::Button)
            .label(move || t!(what, name = t!(name)))
            .on_press(move || {
                buzz();
                prefs::change(|p| step(p, by));
            })
            .child(text(sign).text_size(px(20.0)))
    };
    row(line.then_some(18.0))
        .child(words(move || t!(name)))
        .child(text(shown).mr(px(12.0)).text_size(px(16.0)).text_color(INK3))
        .child(
            view()
                .flex_row()
                .rounded(px(17.0))
                .bg(FIELD)
                .child(button(-1, "−", "settings.less"))
                .child(view().w(px(1.0)).h(px(18.0)).self_center().bg(SHEET_LINE))
                .child(button(1, "+", "settings.greater")),
        )
        .into_element()
}

/// One of a few, chosen from a menu.
fn choice<T: Copy + PartialEq + 'static>(
    name: &'static str,
    line: bool,
    all: &'static [(T, &'static str)],
    now: impl Fn(&Prefs) -> T + Copy + 'static,
    set: impl Fn(&mut Prefs, T) + Copy + 'static,
) -> AnyElement {
    let shown = move || {
        let now = prefs::with(now);
        all.iter().find(|(v, _)| *v == now).map(|(_, name)| t!(name)).unwrap_or_default()
    };
    row(line.then_some(18.0))
        .child(words(move || t!(name)))
        .child(
            menu(8.0)
                .items(move || {
                    let now = prefs::with(now);
                    all.iter().map(|(v, name)| MenuButtonItem::new(*name, t!(name)).checked(*v == now)).collect::<Vec<_>>()
                })
                .accessibility_label(move || Some(t!(name).into()))
                .on_select(move |what: &SharedString| {
                    if let Some((v, _)) = all.iter().find(|(_, name)| *name == &**what) {
                        prefs::change(|p| set(p, *v));
                    }
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .py(px(6.0))
                        .child(text(shown).text_size(px(16.0)).text_color(BLUE))
                        .child(icon(UPDOWN, 13.0, BLUE)),
                ),
        )
        .into_element()
}

/// A terminal as it looks with what is chosen here.
fn sample() -> AnyElement {
    let term = Term::new(TermOptions {
        theme: untracked(pane::theme),
        font_size: prefs::now().font,
        remote_history: false,
        fit: false,
        out: Box::new(|_| {}),
    });
    term.resize(80, 4);
    term.write(
        format!(
            "\x1b[34m~/storefront\x1b[0m \x1b[35mmain\x1b[0m $ pnpm test\r\n\x1b[32m✓\x1b[0m 12 passed \x1b[2m(1.24s)\x1b[0m\r\n\
             \x1b[38;2;232;226;150m{}\x1b[0m \x1b[33mwarning\x1b[0m\r\n\x1b[34m~/storefront\x1b[0m $ ",
            t!("settings.sample.pale")
        )
        .as_bytes(),
    );
    let (drawn, looks) = (term.clone(), term.clone());
    effect(move || {
        looks.set_theme(pane::theme());
        looks.set_font_size(prefs::with(|p| p.font));
        looks.set_style(prefs::with(Prefs::style));
    });
    let blinking = term;
    effect(move || {
        let term = blinking.clone();
        if !prefs::with(|p| p.blinks) {
            return term.blink(false);
        }
        let left = term.clone();
        cleanup(move || left.blink(false));
        spawn(async move {
            loop {
                timer(std::time::Duration::from_millis(600)).await;
                term.blink(true);
                timer(std::time::Duration::from_millis(500)).await;
                term.blink(false);
            }
        });
    });
    let high = || prefs::with(|p| (p.font * 17.0 / 12.0 * (1.0 + p.spacing as f32 / 100.0)).ceil() * 4.0 + 4.0);
    view()
        .m(px(10.0))
        .px(px(6.0))
        .py(px(10.0))
        .rounded(px(16.0))
        .overflow_hidden()
        .bg(PAGE)
        .child(
            view().h(move || px(high())).child(gpu_view().renderer(move || Painter::new(drawn.clone())).flex_1()),
        )
        .into_element()
}

/// The app in one of its looks, as a small phone.
fn phone(look: Look) -> impl IntoElement {
    let on = move || prefs::with(|p| p.look == look);
    let half = |dark: bool| {
        let (ground, card, ink) = if dark { (0x000000, 0x1C1C1E, 0x55555C) } else { (0xE8EAEE, 0xFCFCFD, 0xC3C6CE) };
        let bar = move |w: f32, h: f32| view().w(px(w)).h(px(h)).rounded(px(h / 2.0)).bg(rgb(ink));
        view()
            .w(px(58.0))
            .h(px(112.0))
            .bg(rgb(ground))
            .p(px(7.0))
            .gap(px(6.0))
            .child(view().flex_row().justify_between().mt(px(8.0)).child(bar(18.0, 5.0)).child(bar(5.0, 5.0)))
            .child([3, 2].map(|rows| {
                view()
                    .rounded(px(7.0))
                    .bg(rgb(card))
                    .p(px(6.0))
                    .gap(px(6.0))
                    .child((0..rows).map(|at| bar(if at % 2 == 0 { 30.0 } else { 22.0 }, 4.0)).collect::<Vec<_>>())
            }))
    };
    let screen = match look {
        Look::Light => half(false).into_element(),
        Look::Dark => half(true).into_element(),
        Look::Auto => view()
            .child(half(false))
            // The other half of the same screen, dark.
            .child(
                view().absolute().top_0().bottom_0().right_0().w(px(29.0)).overflow_hidden().child(
                    view().absolute().top_0().right_0().child(half(true)),
                ),
            )
            .into_element(),
    };
    view()
        .flex_1()
        .items_center()
        .role(AccessibilityRole::Button)
        .label(move || look_name(look))
        .on_press(move || {
            buzz();
            prefs::change(|p| p.look = look);
        })
        .child(
            view()
                .p(px(3.0))
                .rounded(px(20.0))
                .border(px(2.5))
                .border_color(move || if on() { BLUE } else { AdaptiveColor::new(rgba(0), rgba(0)) })
                .child(
                    view().rounded(px(14.0)).overflow_hidden().border(px(1.0)).border_color(LINE).child(screen),
                ),
        )
        .child(
            text(move || look_name(look))
                .mt(px(6.0))
                .text_size(px(14.0))
                .text_color(move || if on() { INK } else { INK2 }),
        )
}

/// The keys of the bar over the keyboard: a tap leaves one out.
fn caps() -> impl IntoElement {
    // Six to a line, from edge to edge of the rows above.
    let wide = ((sheet_room() - 32.0 - 36.0 - 5.0 * 8.0) / 6.0).floor();
    view().px(px(18.0)).py(px(14.0)).flex_row().flex_wrap().gap(px(8.0)).child(keys::ALL.map(|key| {
        let on = move || prefs::with(|p| !p.without.contains(key));
        view()
            .w(px(wide))
            .h(px(44.0))
            .rounded(px(14.0))
            .items_center()
            .justify_center()
            .bg(move || if on() { FIELD } else { clear() })
            .border(px(1.0))
            .border_color(move || if on() { clear() } else { SHEET_LINE })
            .role(AccessibilityRole::Switch)
            .label(move || t!("settings.keys.key", key = key))
            .on_press(move || {
                buzz();
                prefs::change(|p| {
                    if !p.without.remove(key) {
                        p.without.insert(key.to_owned());
                    }
                });
            })
            .child(
                keys::sign(key, 17.0)
                    .text_color(INK)
                    .opacity(move || if on() { 1.0_f32 } else { 0.35 }),
            )
    }))
}

fn line() -> AnyElement {
    view().h(px(1.0)).mx(px(18.0)).bg(SHEET_LINE).into_element()
}

/// A terminal in its colors, to choose it by.
fn swatch(theme: Look) -> impl IntoElement {
    let colors = if theme == Look::Dark { Theme::GRAPHITE } else { Theme::PAPER };
    let ink = |c: comet_term::Rgb| rgb(u32::from(c.0) << 16 | u32::from(c.1) << 8 | u32::from(c.2));
    let word = |line: &'static str, c| text(line).text_color(ink(c));
    let (plain, green, red, purple) = (colors.foreground, colors.ansi[2], colors.ansi[1], colors.ansi[5]);
    let row = || text("").font_family("Menlo").text_size(px(10.5)).line_height(px(16.5)).number_of_lines(1);
    let on = move || prefs::with(|p| p.theme == theme);
    view()
        .flex_1()
        .role(AccessibilityRole::Button)
        .label(move || theme_name(theme))
        .on_press(move || {
            buzz();
            prefs::change(|p| p.theme = theme);
        })
        .child(
            view()
                .p(px(2.5))
                .rounded(px(25.0))
                .border(px(2.5))
                .border_color(move || if on() { BLUE } else { AdaptiveColor::new(rgba(0), rgba(0)) })
                .child(
                    view()
                        .h(px(104.0))
                        .rounded(px(20.0))
                        .px(px(14.0))
                        .py(px(13.0))
                        .bg(ink(colors.background))
                        .child(row().child(word("❯", green)).child(word(" git status", plain)))
                        .child(row().child(text(|| format!("{} ", t!("settings.sample.branch"))).text_color(ink(plain))).child(word("main", purple)))
                        .child(row().child(word("  + 58 ", green)).child(word("- 3", red)))
                        .child(row().child(word("✓ 12 passed", green))),
                ),
        )
        .child(text(move || theme_name(theme)).mt(px(5.0)).ml(px(6.0)).text_size(px(14.0)))
}

/// `page` is the one it opens at, and stays as the phone is turned.
pub fn sheet_of(open: Signal<bool>, page: Signal<Option<Page>>, card: Signal<Option<Card>>) -> impl IntoElement {
    effect(move || {
        if !open.get() {
            spawn(async move { page.set(None) });
        }
    });
    sheet()
        .open(move || Some(open.get()))
        .on_open_change(move |e: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = e {
                open.set(false);
            }
        })
        .close_on_swipe(true)
        .backdrop_class("bg-black/30")
        .child(dynamic(move || open.get().then(|| tall(body(open, card, page)))))
}

fn body(open: Signal<bool>, card: Signal<Option<Card>>, page: Signal<Option<Page>>) -> impl IntoElement {
    let wide = sheet_room();
    // How far the second page is from its place.
    let away = animated_value(if page.get_untracked().is_some() { 0.0 } else { wide });
    let asked = signal(String::new());
    let to = move |next: Page| {
        page.set(Some(next));
        away.spring(0.0, spring(0.4, 0.95));
    };
    let back = move |speed: Option<f32>| {
        spawn(async move {
            if away.spring(wide, Spring { velocity: speed, ..spring(0.36, 1.0) }).await {
                page.set(None);
            }
        });
    };
    let near = away.interpolate(&[0.0, wide], &[1.0, 0.0]);
    let title = move || page.get().map_or_else(|| t!("common.settings"), Page::name);
    stage()
        .overflow_hidden()
        .child(
            view()
                .absolute()
                .inset_0()
                .bind_translate_x(&away.interpolate(&[0.0, wide], &[-wide * 0.28, 0.0]))
                .child(
                    scroll().flex_1().keyboard_dismiss_mode(KeyboardDismissMode::OnDrag).child(
                        view().pt(px(96.0)).pb(px(120.0)).px(px(16.0)).child(dynamic(move || {
                            let word = asked.with(|a| a.trim().to_lowercase());
                            let groups: Vec<_> = Page::ALL
                                .iter()
                                .filter_map(|pages| {
                                    let rows: Vec<_> = pages
                                        .iter()
                                        .filter(|p| p.name().to_lowercase().contains(&word))
                                        .enumerate()
                                        .map(|(at, p)| entry(*p, at > 0, to))
                                        .collect();
                                    (!rows.is_empty()).then(|| group(rows))
                                })
                                .collect();
                            if groups.is_empty() {
                                view()
                                    .items_center()
                                    .pt(px(80.0))
                                    .child(text(|| t!("settings.none")).text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD))
                                    .into_element()
                            } else {
                                view().child(groups).into_element()
                            }
                        })),
                    ),
                )
                .child(
                    view().absolute().inset_0().pointer_events(PointerEvents::BoxNone).justify_end().child(
                        view()
                            .mx(px(28.0))
                            .mb(px((safe_area().bottom.0 - 3.0).max(14.0)))
                            .h(px(48.0))
                            .rounded(px(24.0))
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(17.0))
                            .backdrop_blur(px(20.0))
                            .glass_effect(nsh_core::GlassEffect::Regular)
                            .child(icon(SEARCH, 19.0, INK2))
                            .child(
                                input()
                                    .value(move || asked.get())
                                    .on_change(move |t: &str| asked.set(t.to_owned()))
                                    .placeholder(|| t!("settings.search"))
                                    .placeholder_color(quiet_ink)
                                    .label(|| t!("settings.search"))
                                    .flex_1()
                                    .h(px(48.0))
                                    .text_size(px(17.0))
                                    .text_color(INK),
                            ),
                    ),
                ),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .bg(SHEET)
                .bind_translate_x(&away)
                .pan_activation(PanActivation::default().direction(PanDirection::Right))
                .pan_values(Some(&away), None)
                .on_pan_end(move |e: &PanEvent| {
                    if e.translation.x.0 + e.velocity_x * 0.2 > wide * 0.4 {
                        back(Some(e.velocity_x));
                    } else {
                        away.spring(0.0, Spring { velocity: Some(e.velocity_x), ..spring(0.36, 0.95) });
                    }
                })
                .child(scroll().flex_1().child(
                    view()
                        .pt(px(96.0))
                        .pb(px(60.0))
                        .px(px(16.0))
                        .child(dynamic(move || page.get().map(|p| inside(p, open, card)))),
                )),
        )
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(92.0))
                .pointer_events(PointerEvents::BoxNone)
                .bg_linear_to_b()
                .gradient_from(SHEET)
                .gradient_via(SHEET)
                .gradient_via_position(Percentage(0.62))
                .gradient_to(nsh_core::element::AdaptiveColor::new(rgba(0xE8EAEE00), rgba(0x1C1C1E00)))
                .child(
                    view()
                        .absolute()
                        .top(px(8.0))
                        .left_0()
                        .right_0()
                        .items_center()
                        .pointer_events(PointerEvents::None)
                        .child(view().w(px(36.0)).h(px(5.0)).rounded(px(2.5)).bg(INK3).opacity(if on_mac() { 0.0 } else { 0.45 })),
                )
                .child(
                    view()
                        .h(px(78.0))
                        .items_center()
                        .justify_center()
                        .pointer_events(PointerEvents::None)
                        .child(text(title).text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD)),
                )
                .child(
                    round(BACK, "common.back", move || back(None))
                        .absolute()
                        .top(px(16.0))
                        .left(px(16.0))
                        .size(px(45.0))
                        .pointer_events(move || if page.get().is_some() { PointerEvents::Auto } else { PointerEvents::None })
                        .bind_opacity(&near)
                        .bind_scale(&near.interpolate(&[0.0, 1.0], &[0.6, 1.0])),
                )
                .child(round(CLOSE, "common.close", move || open.set(false)).absolute().top(px(16.0)).right(px(16.0)).size(px(45.0))),
        )
}

pub fn group(rows: impl IntoElements) -> impl IntoElement {
    view().mb(px(26.0)).rounded(px(26.0)).overflow_hidden().bg(SHEET_CARD).child(rows.into_elements())
}

/// A row; `inset` is where its line above starts, when it has one.
pub fn row(inset: Option<f32>) -> View {
    view()
        .flex_row()
        .items_center()
        .min_h(px(50.0))
        .px(px(18.0))
        .child(inset.map(|at| view().absolute().top_0().left(px(at)).right(px(18.0)).h(px(1.0)).bg(SHEET_LINE)))
}

fn words(line: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(line).flex_1().text_size(px(16.0))
}

pub fn square(src: ImageAsset, from: u32, to: u32) -> impl IntoElement {
    view()
        .size(px(28.0))
        .mr(px(16.0))
        .rounded(px(7.5))
        .items_center()
        .justify_center()
        .bg_linear_to_b()
        .gradient_from(rgb(from))
        .gradient_to(rgb(to))
        .child(image(src).size(px(18.0)).tint_color(white()))
}

fn entry(page: Page, line: bool, to: impl Fn(Page) + 'static) -> impl IntoElement {
    let (src, a, b) = page.face();
    row(line.then_some(62.0))
        .role(AccessibilityRole::Button)
        .active(|s| s.bg(PRESSED))
        .on_press(move || to(page))
        .child(square(src, a, b))
        .child(words(move || page.name()))
        .child(text(move || page.value()).text_size(px(16.0)).text_color(INK3))
        .child(view().ml(px(8.0)).child(icon(NEXT, 14.0, CHEVRON)))
}

fn value(name: impl IntoReactive<SharedString>, is: impl IntoReactive<SharedString>, line: bool) -> impl IntoElement {
    row(line.then_some(18.0)).child(words(name)).child(text(is).text_size(px(16.0)).text_color(INK3))
}

fn tailnet_group() -> impl IntoElement {
    let shown = global::<tailnet::Shown>();
    let on = || prefs::with(|p| p.tailnet);
    let login = move || shown.with(|s| s.state.login.clone());
    let state = move || shown.with(|s| {
        t!(match &*s.way {
            _ if !s.state.is_on() && !s.state.login.is_empty() => "settings.tailnet.login",
            _ if !s.state.is_on() => "settings.tailnet.starting",
            "direct" => "settings.tailnet.direct",
            "relay" => "settings.tailnet.relay",
            _ => "settings.tailnet.on",
        })
    });
    let takes = move || shown.with(|s| s.takes.map_or(String::new(), |(memory, share)| format!("{} MB · {share}%", memory >> 20)));
    view()
        .child(head("settings.tailnet"))
        .child(
            view()
                .mb(px(26.0))
                .rounded(px(26.0))
                .overflow_hidden()
                .bg(SHEET_CARD)
                .child(switch("settings.tailnet.use", on, || prefs::change(|p| p.tailnet = !p.tailnet)))
                .child(when(on, move || {
                    view()
                        .child(value(|| t!("settings.tailnet.state"), state, true))
                        .child(value(|| t!("settings.tailnet.takes"), takes, true))
                        .child(when(move || !login().is_empty(), move || {
                            row(Some(18.0))
                                .role(AccessibilityRole::Button)
                                .active(|s| s.bg(PRESSED))
                                .on_press(move || drop(open_url(shown.with_untracked(|s| s.state.login.clone()))))
                                .child(text(|| t!("settings.tailnet.open")).text_size(px(16.0)).text_color(BLUE))
                        }))
                })),
        )
        .child(foot("settings.tailnet.foot"))
}

fn foot(line: &'static str) -> impl IntoElement {
    text(move || t!(line)).px(px(18.0)).mt(px(-16.0)).mb(px(26.0)).text_size(px(13.0)).line_height(px(19.5)).text_color(INK2)
}

fn switch(name: &'static str, on: impl Fn() -> bool + Copy + 'static, flip: impl Fn() + 'static) -> impl IntoElement {
    row(None)
        .role(AccessibilityRole::Switch)
        .label(move || t!(name))
        .on_press(move || {
            flip();
            buzz();
        })
        .child(words(move || t!(name)))
        .child(
            view()
                .w(px(64.0))
                .h(px(28.0))
                .rounded(px(14.0))
                .bg(move || if on() { nsh_core::element::AdaptiveColor::rgb(0x33C058, 0x33C058) } else { FIELD })
                .transition_colors()
                .duration(250.0)
                .child(
                    view()
                        .absolute()
                        .left(px(2.0))
                        .top(px(2.0))
                        .w(px(38.0))
                        .h(px(24.0))
                        .rounded(px(12.0))
                        .bg(white())
                        .shadow_sm()
                        .translate_x(move || px(if on() { 22.0 } else { 0.0 }))
                        .transition_transform()
                        .duration(300.0)
                        .ease_out(),
                ),
        )
}

fn inside(page: Page, open: Signal<bool>, card: Signal<Option<Card>>) -> AnyElement {
    match page {
        Page::General => view()
            .child(group([
                choice(
                    "settings.language",
                    false,
                    &[(Language::Auto, "common.as_system"), (Language::Chinese, "settings.language.zh"), (Language::English, "settings.language.en")],
                    |p| p.language,
                    |p, v| p.language = v,
                ),
                line(),
                switch("common.haptic", || prefs::with(|p| p.haptic), || prefs::change(|p| p.haptic = !p.haptic)).into_element(),
                line(),
                switch("settings.resume", || prefs::with(|p| p.resume), || prefs::change(|p| p.resume = !p.resume)).into_element(),
            ]))
            .child(tailnet::BUILT.then(tailnet_group))
            .into_element(),
        Page::Computers => {
            let edit = move |c: Card| {
                open.set(false);
                spawn(async move {
                    // One sheet leaves before the next comes.
                    timer(std::time::Duration::from_millis(260)).await;
                    card.set(Some(c));
                });
            };
            view()
                .child(group(each(store::ids, |id: &String| id.clone(), move |id, at| {
                    let id = id.get_untracked();
                    let live = store::live(&id);
                    let seen = id.clone();
                    let (name, place, face) = live
                        .map(|l| (l.shown_name(), l.computer.address.clone(), l.computer.icon()))
                        .unwrap_or_default();
                    row((at.get_untracked() > 0).then_some(62.0))
                        .min_h(px(58.0))
                        .role(AccessibilityRole::Button)
                        .active(|s| s.bg(PRESSED))
                        .on_press(move || {
                            if let Some(c) = store::computer(&id) {
                                edit(Card::Edit(c));
                            }
                        })
                        .child(square(card::picture(&face), 0x8C9099, 0x8C9099))
                        .child(
                            view()
                                .flex_1()
                                .child(text(name).number_of_lines(1).text_size(px(16.0)))
                                .child(text(place).number_of_lines(1).text_size(px(13.0)).text_color(INK2)),
                        )
                        .child(dynamic(move || {
                            let phase = store::live(&seen).map(|l| l.state.phase);
                            let (word, ink) = match phase {
                                Some(Phase::Online) => ("common.connected", GREEN),
                                Some(Phase::Failed(_)) => ("common.not_reached", RED),
                                Some(Phase::Confirm { .. }) => ("settings.unverified", INK2),
                                Some(Phase::Off) => ("settings.off", INK2),
                                Some(_) => ("common.connecting", INK2),
                                None => return None,
                            };
                            Some(text(move || t!(word)).mx(px(8.0)).text_size(px(14.0)).text_color(ink))
                        }))
                        .child(icon(NEXT, 14.0, CHEVRON))
                })))
                .child(group(
                    row(None)
                        .role(AccessibilityRole::Button)
                        .active(|s| s.bg(PRESSED))
                        .on_press(move || edit(Card::New))
                        .child(text(|| t!("common.add_computer")).text_size(px(16.0)).text_color(BLUE)),
                ))
                .child(group(
                    row(None)
                        .role(AccessibilityRole::Button)
                        .active(|s| s.bg(PRESSED))
                        .on_press(|| match keychain::phone_key().map(|key| comet_core::ssh::public_key(&key)) {
                            Ok(Some(line)) => {
                                drop(set_clipboard_text(line));
                                store::notice(t!("settings.public_key.copied"));
                            }
                            _ => store::notice(t!("settings.no_keychain")),
                        })
                        .child(words(|| t!("settings.public_key")))
                        .child(text(|| t!("common.copy")).text_size(px(16.0)).text_color(BLUE)),
                ))
                .child(foot("settings.public_key.foot"))
                .into_element()
        }
        Page::Look => group(
            view()
                .flex_row()
                .px(px(8.0))
                .pt(px(16.0))
                .pb(px(14.0))
                .child([Look::Auto, Look::Light, Look::Dark].map(phone)),
        )
        .into_element(),
        Page::Theme => view()
            .child(
                view()
                    .flex_row()
                    .gap(px(10.0))
                    .mb(px(26.0))
                    .child(swatch(Look::Light))
                    .child(swatch(Look::Dark)),
            )
            .child(group(
                row(None)
                    .role(AccessibilityRole::Button)
                    .active(|s| s.bg(PRESSED))
                    .on_press(|| {
                        buzz();
                        prefs::change(|p| p.theme = Look::Auto);
                    })
                    .child(words(|| t!("settings.theme.auto")))
                    .child(when(|| prefs::with(|p| p.theme == Look::Auto), || icon(CHECK, 20.0, BLUE))),
            ))
            .into_element(),
        Page::Keyboard => {
            let shown = |hundredths: u32| t!("settings.seconds", n = format!("{:.2}", hundredths as f32 / 100.0));
            let moved = |v: u32, by: i32, step: i32, most: u32| (v as i32 + by * step).clamp(step, most as i32) as u32;
            view()
                .child(head("common.system_keyboard"))
                .child(group(switch("settings.keyboard.keeps", || prefs::with(|p| p.keeps), || prefs::change(|p| p.keeps = !p.keeps))))
                .child(foot("settings.keyboard.keeps.foot"))
                .child(head("settings.stick"))
                .child(group([
                    stepper("settings.stick.wait", false, move || shown(prefs::with(|p| p.wait)), move |p, by| p.wait = moved(p.wait, by, 5, 100)),
                    stepper("settings.stick.steps", true, move || shown(prefs::with(|p| p.steps)), move |p, by| p.steps = moved(p.steps, by, 1, 50)),
                    stepper("settings.stick.slides", true, move || shown(prefs::with(|p| p.slides)), move |p, by| p.slides = moved(p.slides, by, 1, 50)),
                ]))
                .child(foot("settings.stick.foot"))
                .child(head("settings.keys"))
                .child(group([
                    switch("settings.keys.shown", || prefs::with(|p| p.keys), || prefs::change(|p| p.keys = !p.keys)).into_element(),
                    line(),
                    caps().into_element(),
                ]))
                .child(foot("settings.keys.foot"))
                .into_element()
        }
        Page::Alerts => view()
            .child(group([
                switch("settings.alerts.asks", || prefs::with(|p| p.asks), || prefs::change(|p| p.asks = !p.asks)).into_element(),
                line(),
                switch("settings.alerts.done", || prefs::with(|p| p.done), || prefs::change(|p| p.done = !p.done)).into_element(),
            ]))
            .child(foot("settings.alerts.foot"))
            .into_element(),
        Page::Terminal => view()
            .child(head("settings.text"))
            .child(group([
                choice("settings.font", false, &[(false, "settings.font.jetbrains"), (true, "settings.font.menlo")], |p| p.menlo, |p, v| p.menlo = v),
                stepper("settings.font_size", true, || prefs::with(|p| p.font.to_string()), |p, by| p.font = (p.font + by as f32).clamp(9.0, 20.0)),
                stepper(
                    "settings.line_height",
                    true,
                    || prefs::with(|p| format!("+{}%", p.spacing)),
                    |p, by| p.spacing = (p.spacing as i32 + by * 5).clamp(0, 50) as u32,
                ),
                sample(),
            ]))
            .child(group(switch("settings.contrast", || prefs::with(|p| p.contrast), || prefs::change(|p| p.contrast = !p.contrast))))
            .child(foot("settings.contrast.foot"))
            .child(head("settings.cursor"))
            .child(group([
                choice(
                    "settings.cursor.style",
                    false,
                    &[
                        (Cursor::Program, "settings.cursor.program"),
                        (Cursor::Block, "settings.cursor.block"),
                        (Cursor::Bar, "settings.cursor.bar"),
                        (Cursor::Underline, "settings.cursor.underline"),
                    ],
                    |p| p.cursor,
                    |p, v| p.cursor = v,
                ),
                line(),
                switch("settings.cursor.blink", || prefs::with(|p| p.blinks), || prefs::change(|p| p.blinks = !p.blinks)).into_element(),
                line(),
                switch("settings.cursor.glide", || prefs::with(|p| p.glide), || prefs::change(|p| p.glide = !p.glide)).into_element(),
            ]))
            .child(head("settings.opened"))
            .child(group([
                choice(
                    "settings.opened.as",
                    false,
                    &[(How::Pop, "settings.opened.pop"), (How::Half, "common.split_view"), (How::Page, "common.own_window")],
                    |p| p.opens,
                    |p, v| p.opens = v,
                ),
                line(),
                switch("settings.opened.wary", || prefs::with(|p| p.wary), || prefs::change(|p| p.wary = !p.wary)).into_element(),
            ]))
            .child(foot("settings.opened.foot"))
            .into_element(),
        Page::About => view()
            .child(group([
                value(|| t!("settings.version"), env!("CARGO_PKG_VERSION"), false).into_element(),
                value(|| t!("settings.license"), "AGPL-3.0", true).into_element(),
            ]))
            .child(head("settings.projects"))
            .child(group([
                value("nsh", || t!("settings.projects.interface"), false).into_element(),
                value("Ghostty", || t!("common.terminal"), true).into_element(),
                value("russh", "SSH", true).into_element(),
                value("JetBrains Mono", || t!("settings.projects.font"), true).into_element(),
                value("Nerd Fonts", || t!("settings.projects.icons"), true).into_element(),
            ]))
            .into_element(),
        Page::Safety => view()
            .child(group([
                switch("settings.locked", || prefs::with(|p| p.locked), lock::toggle).into_element(),
                line(),
                switch("settings.cover", || prefs::with(|p| p.cover), || prefs::change(|p| p.cover = !p.cover)).into_element(),
            ]))
            .child(group([
                value(|| t!("settings.secrets"), || t!("settings.secrets.here"), false).into_element(),
                value(|| t!("settings.service"), || t!("settings.service.none"), true).into_element(),
            ]))
            .child(foot("settings.safety.foot"))
            .into_element(),
    }
}
