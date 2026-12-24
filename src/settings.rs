//! What can be chosen about the app, in a sheet with pages.

use comet_core::host::Phase;
use nsh_base::{MenuButtonItem, SheetEvent, input, menu_button, sheet};
use comet_term::{Term, TermOptions, Theme, render::Painter};
use nsh_core::{element::AdaptiveColor, prelude::*};
use nsh_gpu::GpuViewExt;

use crate::{
    store::How,
    card::{self, Card},
    keychain, keys, lock, pane,
    prefs::{self, Cursor, Look, Prefs},
    store,
    ui::*,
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

    pub fn name(self) -> &'static str {
        match self {
            Page::General => "通用",
            Page::Computers => "电脑",
            Page::Look => "外观",
            Page::Theme => "终端主题",
            Page::Terminal => "终端",
            Page::Keyboard => "键盘",
            Page::Alerts => "提醒",
            Page::Safety => "隐私与安全",
            Page::About => "关于",
        }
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
            Page::Look => look_name(prefs::with(|p| p.look)).to_owned(),
            Page::Theme => theme_name(prefs::with(|p| p.theme)).to_owned(),
            Page::Alerts => "打开 App 时".into(),
            Page::About => env!("CARGO_PKG_VERSION").into(),
            _ => String::new(),
        }
    }
}

fn look_name(look: Look) -> &'static str {
    match look {
        Look::Auto => "自动",
        Look::Light => "浅色",
        Look::Dark => "深色",
    }
}

fn theme_name(theme: Look) -> &'static str {
    match theme {
        Look::Auto => "跟随外观",
        Look::Light => "纸白",
        Look::Dark => "石墨",
    }
}

/// The name of the group below it.
fn head(name: &'static str) -> impl IntoElement {
    text(name)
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
            .label(format!("{name}{what}"))
            .on_press(move || {
                buzz();
                prefs::change(|p| step(p, by));
            })
            .child(text(sign).text_size(px(20.0)))
    };
    row(line.then_some(18.0))
        .child(words(name))
        .child(text(shown).mr(px(12.0)).text_size(px(16.0)).text_color(INK3))
        .child(
            view()
                .flex_row()
                .rounded(px(17.0))
                .bg(FIELD)
                .child(button(-1, "−", "减小"))
                .child(view().w(px(1.0)).h(px(18.0)).self_center().bg(SHEET_LINE))
                .child(button(1, "+", "增大")),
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
        all.iter().find(|(v, _)| *v == now).map_or("", |(_, n)| *n)
    };
    row(line.then_some(18.0))
        .child(words(name))
        .child(
            menu_button()
                .items(move || {
                    let now = prefs::with(now);
                    all.iter().map(|(v, n)| MenuButtonItem::new(*n, *n).checked(*v == now)).collect::<Vec<_>>()
                })
                .accessibility_label(name)
                .on_select(move |what: &SharedString| {
                    if let Some((v, _)) = all.iter().find(|(_, n)| *n == &**what) {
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
        "\x1b[34m~/storefront\x1b[0m \x1b[35mmain\x1b[0m $ pnpm test\r\n\x1b[32m✓\x1b[0m 12 passed \x1b[2m(1.24s)\x1b[0m\r\n\
         \x1b[38;2;232;226;150m这行颜色很浅\x1b[0m \x1b[33mwarning\x1b[0m\r\n\x1b[34m~/storefront\x1b[0m $ "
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
        .label(look_name(look))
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
            text(look_name(look))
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
            .label(format!("按键 {key}"))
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
    let word = |t: &'static str, c| text(t).text_color(ink(c));
    let (plain, green, red, purple) = (colors.foreground, colors.ansi[2], colors.ansi[1], colors.ansi[5]);
    let row = || text("").font_family("Menlo").text_size(px(10.5)).line_height(px(16.5)).number_of_lines(1);
    let on = move || prefs::with(|p| p.theme == theme);
    view()
        .flex_1()
        .role(AccessibilityRole::Button)
        .label(theme_name(theme))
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
                        .child(row().child(word("位于分支 ", plain)).child(word("main", purple)))
                        .child(row().child(word("  + 58 ", green)).child(word("- 3", red)))
                        .child(row().child(word("✓ 12 passed", green))),
                ),
        )
        .child(text(theme_name(theme)).mt(px(5.0)).ml(px(6.0)).text_size(px(14.0)))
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
    let title = move || page.get().map_or("设置", Page::name);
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
                            let word = asked.with(|a| a.trim().to_owned());
                            let groups: Vec<_> = Page::ALL
                                .iter()
                                .filter_map(|pages| {
                                    let rows: Vec<_> = pages
                                        .iter()
                                        .filter(|p| p.name().contains(&word))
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
                                    .child(text("没有这项设置").text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD))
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
                                    .placeholder("搜索设置")
                                    .placeholder_color(quiet_ink)
                                    .label("搜索设置")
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
                    round(BACK, "返回", move || back(None))
                        .absolute()
                        .top(px(16.0))
                        .left(px(16.0))
                        .size(px(45.0))
                        .pointer_events(move || if page.get().is_some() { PointerEvents::Auto } else { PointerEvents::None })
                        .bind_opacity(&near)
                        .bind_scale(&near.interpolate(&[0.0, 1.0], &[0.6, 1.0])),
                )
                .child(round(CLOSE, "关闭", move || open.set(false)).absolute().top(px(16.0)).right(px(16.0)).size(px(45.0))),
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

fn words(line: impl Into<SharedString>) -> impl IntoElement {
    text(line.into()).flex_1().text_size(px(16.0))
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
        .child(words(page.name()))
        .child(text(page.value()).text_size(px(16.0)).text_color(INK3))
        .child(view().ml(px(8.0)).child(icon(NEXT, 14.0, CHEVRON)))
}

fn value(name: &'static str, is: impl Into<SharedString>, line: bool) -> impl IntoElement {
    row(line.then_some(18.0)).child(words(name)).child(text(is.into()).text_size(px(16.0)).text_color(INK3))
}

fn foot(line: &'static str) -> impl IntoElement {
    text(line).px(px(18.0)).mt(px(-16.0)).mb(px(26.0)).text_size(px(13.0)).line_height(px(19.5)).text_color(INK2)
}

fn switch(name: &'static str, on: impl Fn() -> bool + Copy + 'static, flip: impl Fn() + 'static) -> impl IntoElement {
    row(None)
        .role(AccessibilityRole::Switch)
        .label(name)
        .on_press(move || {
            flip();
            buzz();
        })
        .child(words(name))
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
                switch("触感反馈", || prefs::with(|p| p.haptic), || prefs::change(|p| p.haptic = !p.haptic)).into_element(),
                line(),
                switch("连接后回到上次的标签", || prefs::with(|p| p.resume), || prefs::change(|p| p.resume = !p.resume)).into_element(),
            ]))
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
                                Some(Phase::Online) => ("已连接", GREEN),
                                Some(Phase::Failed(_)) => ("没有连上", RED),
                                Some(Phase::Confirm { .. }) => ("待核对", INK2),
                                Some(Phase::Off) => ("未连接", INK2),
                                Some(_) => ("正在连接", INK2),
                                None => ("", INK2),
                            };
                            text(word).mx(px(8.0)).text_size(px(14.0)).text_color(ink)
                        }))
                        .child(icon(NEXT, 14.0, CHEVRON))
                })))
                .child(group(
                    row(None)
                        .role(AccessibilityRole::Button)
                        .active(|s| s.bg(PRESSED))
                        .on_press(move || edit(Card::New))
                        .child(text("添加电脑").text_size(px(16.0)).text_color(BLUE)),
                ))
                .child(group(
                    row(None)
                        .role(AccessibilityRole::Button)
                        .active(|s| s.bg(PRESSED))
                        .on_press(|| match keychain::phone_key().map(|key| comet_core::ssh::public_key(&key)) {
                            Ok(Some(line)) => {
                                drop(set_clipboard_text(line));
                                store::notice("已复制公钥");
                            }
                            _ => store::notice("钥匙串打不开"),
                        })
                        .child(words("SSH 公钥"))
                        .child(text("复制").text_size(px(16.0)).text_color(BLUE)),
                ))
                .child(foot("加到电脑的 ~/.ssh/authorized_keys，就能不用密码登录。"))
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
                    .child(words("跟随外观"))
                    .child(when(|| prefs::with(|p| p.theme == Look::Auto), || icon(CHECK, 20.0, BLUE))),
            ))
            .into_element(),
        Page::Keyboard => {
            let shown = |hundredths: u32| format!("{:.2} 秒", hundredths as f32 / 100.0);
            let moved = |v: u32, by: i32, step: i32, most: u32| (v as i32 + by * step).clamp(step, most as i32) as u32;
            view()
                .child(head("系统键盘"))
                .child(group(switch("回到终端时重新打开", || prefs::with(|p| p.keeps), || prefs::change(|p| p.keeps = !p.keeps))))
                .child(foot("离开时键盘开着的标签，再进去键盘还开着。"))
                .child(head("摇杆"))
                .child(group([
                    stepper("连发延迟", false, move || shown(prefs::with(|p| p.wait)), move |p, by| p.wait = moved(p.wait, by, 5, 100)),
                    stepper("上下间隔", true, move || shown(prefs::with(|p| p.steps)), move |p, by| p.steps = moved(p.steps, by, 1, 50)),
                    stepper("左右间隔", true, move || shown(prefs::with(|p| p.slides)), move |p, by| p.slides = moved(p.slides, by, 1, 50)),
                ]))
                .child(foot("拖得越远，连发越快。"))
                .child(head("按键条"))
                .child(group([
                    switch("显示按键条", || prefs::with(|p| p.keys), || prefs::change(|p| p.keys = !p.keys)).into_element(),
                    line(),
                    caps().into_element(),
                ]))
                .child(foot("点一下隐藏用不到的键。按键条往上拖可以打开写消息的面板。"))
                .into_element()
        }
        Page::Alerts => view()
            .child(group([
                switch("需要批准时", || prefs::with(|p| p.asks), || prefs::change(|p| p.asks = !p.asks)).into_element(),
                line(),
                switch("任务完成时", || prefs::with(|p| p.done), || prefs::change(|p| p.done = !p.done)).into_element(),
            ]))
            .child(foot("电脑上没有安装 Comet 的服务，所以提醒只在 App 打开时出现。"))
            .into_element(),
        Page::Terminal => view()
            .child(head("文字"))
            .child(group([
                choice("字体", false, &[(false, "JetBrains Mono"), (true, "Menlo")], |p| p.menlo, |p, v| p.menlo = v),
                stepper("字号", true, || prefs::with(|p| p.font.to_string()), |p, by| p.font = (p.font + by as f32).clamp(9.0, 20.0)),
                stepper(
                    "行高",
                    true,
                    || prefs::with(|p| format!("+{}%", p.spacing)),
                    |p, by| p.spacing = (p.spacing as i32 + by * 5).clamp(0, 50) as u32,
                ),
                sample(),
            ]))
            .child(group(switch("增强文字对比度", || prefs::with(|p| p.contrast), || prefs::change(|p| p.contrast = !p.contrast))))
            .child(foot("文字颜色和背景太接近时，自动调深或调亮。"))
            .child(head("光标"))
            .child(group([
                choice(
                    "样式",
                    false,
                    &[(Cursor::Program, "由程序决定"), (Cursor::Block, "方块"), (Cursor::Bar, "竖线"), (Cursor::Underline, "下划线")],
                    |p| p.cursor,
                    |p, v| p.cursor = v,
                ),
                line(),
                switch("闪烁", || prefs::with(|p| p.blinks), || prefs::change(|p| p.blinks = !p.blinks)).into_element(),
                line(),
                switch("平滑移动", || prefs::with(|p| p.glide), || prefs::change(|p| p.glide = !p.glide)).into_element(),
            ]))
            .child(head("图片、网页和文件"))
            .child(group([
                choice(
                    "点开时",
                    false,
                    &[(How::Pop, "弹出"), (How::Half, "上下分屏"), (How::Page, "独立窗口")],
                    |p| p.opens,
                    |p, v| p.opens = v,
                ),
                line(),
                switch("打开外部网页前先询问", || prefs::with(|p| p.wary), || prefs::change(|p| p.wary = !p.wary)).into_element(),
            ]))
            .child(foot("打开后还能随时换成另外两种。"))
            .into_element(),
        Page::About => view()
            .child(group([
                value("版本", env!("CARGO_PKG_VERSION"), false).into_element(),
                value("许可证", "AGPL-3.0", true).into_element(),
            ]))
            .child(head("用到的开源项目"))
            .child(group([
                value("nsh", "界面", false).into_element(),
                value("Ghostty", "终端", true).into_element(),
                value("russh", "SSH", true).into_element(),
                value("JetBrains Mono", "字体 · OFL 1.1", true).into_element(),
                value("Nerd Fonts", "图标字体", true).into_element(),
            ]))
            .into_element(),
        Page::Safety => view()
            .child(group([
                switch("打开 App 时需要面容 ID", || prefs::with(|p| p.locked), lock::toggle).into_element(),
                line(),
                switch("切换 App 时隐藏内容", || prefs::with(|p| p.cover), || prefs::change(|p| p.cover = !p.cover)).into_element(),
            ]))
            .child(group([
                value("密码和密钥", "只在这台 iPhone", false).into_element(),
                value("电脑上的服务", "不需要安装", true).into_element(),
            ]))
            .child(foot("密码和密钥保存在这台 iPhone 的钥匙串里。Comet 直接连你的电脑，不经过我们的服务器。"))
            .into_element(),
    }
}
