//! Comet: the computer's terminals, agents and what they made, on a phone.

mod artifact;
mod beside;
mod board;
mod calls;
mod card;
mod chat;
mod desk;
mod home;
mod how;
mod keychain;
mod keys;
mod lock;
mod message;
mod naming;
mod overview;
mod palette;
mod pane;
mod photo;
mod carry;
mod prefs;
mod room;
mod scan;
mod settings;
mod spread;
mod store;
mod tailnet;
mod typist;
mod usage;
mod ui;
mod words;

use nsh_base::{nav_page, nav_stack};
use nsh_core::{
    keymap::When, element::{KeyOptions, on_key_with},
    desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes},
    element::desktop::{current_window, window as app_window}, platform::Lifecycle, prelude::*};

use crate::words::t;

#[native_module("comet/native")]
fn native(registry: &mut Registry) {
    #[cfg(feature = "app")]
    registry.register::<App>();
    registry.assets(assets!());
}

/// The whole app.
#[component]
pub fn App() -> impl IntoElement {
    prefs::speak();
    #[cfg(debug_assertions)]
    if std::env::var_os("COMET_MAC_CLIENT").is_some() {
        ui::be_mac();
        begin();
        return mac_window().id("main").content(client);
    }
    begin();
    app_window().id("main").content(client)
}

/// While tests run (`COMET_UNSEEN`) the window waits at a corner of the
/// display with one point of it left, not in the way of who works at this Mac.
/// Beyond every display the system would stop drawing it.
#[cfg(debug_assertions)]
pub fn unseen() {
    let Ok(at) = std::env::var("COMET_UNSEEN") else { return };
    let at: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
    let [x, y] = at[..] else { return };
    let here = current_window();
    spawn(async move {
        for wait in [0, 50, 200, 600] {
            timer(std::time::Duration::from_millis(wait)).await;
            here.set_bounds(nsh_core::desktop::WindowFrame { x: Some(px(x)), y: Some(px(y)), ..Default::default() });
        }
    });
}

/// The window on a Mac: the pages reach its top edge.
pub fn mac_window() -> nsh_core::element::desktop::Window {
    let mut look = WindowAttributes::default();
    look.title_bar = Some({
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar
    });
    look.min_size = Some(Some(size(px(390.0), px(560.0))));
    app_window().title("Comet").default_size(size(px(1120.0), px(740.0))).attributes(look)
}

/// Speaks as chosen in the client's settings, before there is a client.
pub fn speak() {
    // After the first frame, as in `begin`.
    spawn(async { prefs::load() });
    prefs::speak();
}

/// Opens the client in a Mac app of another kind, once.
///
/// `own` is the key this Mac shows to others, `door` leads to its own shell.
pub fn begin_on_mac(own: Option<String>, door: Option<fn() -> tokio::io::DuplexStream>) {
    ui::be_mac();
    if let Some(door) = door {
        let _ = store::DOOR.set(comet_core::host::Door(std::sync::Arc::new(move || Box::new(door()))));
    }
    store::OWN.with(|o| *o.borrow_mut() = own);
    begin();
}

/// A link that was opened: whether it pairs, and the client is to show it.
pub fn opened(link: &str) -> bool {
    let invite = comet_link::invite::Invite::from_link(link);
    let ours = invite.is_some();
    if ours {
        global::<home::Asked>().set(home::Asked(invite));
    }
    ours
}

/// Reads what is kept; it connects to nothing yet. Once, by an owner that lives as long as
/// the app.
pub fn begin() {
    // After the first frame: it fills signals this component reads.
    spawn(async {
        prefs::load();
        lock::start();
        store::start();
    });
    prefs::follow();
    tailnet::follow();
}

/// All that is in the window.
pub fn client() -> impl IntoElement {
    #[cfg(debug_assertions)]
    unseen();
    let whole = view().flex_1().child(pages()).child(notices()).child(cover()).child(lock::cover());
    if !ui::on_mac() {
        return whole;
    }
    let here = current_window();
    let measure = move |b: &Bounds<Points>| {
        let new = ui::Frame(b.size, here.title_bar().top.0);
        let frame = global::<ui::Frame>();
        if frame.get_untracked() != new {
            frame.set(new);
        }
    };
    whole.on_layout(measure).child(
        // Beside the list, buttons are nearer to the edge.
        view()
            .absolute()
            .top_0()
            .left_0()
            .h(px(40.0))
            .w(|| if ui::lead() > 0.0 { Length::from(px(ui::LEAD)) } else { percentage(1.0).into() })
            .window_drag(true)
            .child(when(|| ui::lead() > 0.0, || {
                view().absolute().inset_0().bg_linear_to_b().gradient_from(ui::GROUND).gradient_via(ui::GROUND).gradient_via_position(Percentage(0.75)).gradient_to(ui::clear())
            })),
    )
    .child(when(ui::sided, aside))
}

/// Puts the list at the side away and brings it back: at the end of its top,
/// or next to the window's buttons.
fn aside() -> impl IntoElement {
    let shut = || prefs::with(|p| p.alone);
    let turn = || prefs::change(|p| p.alone = !p.alone);
    // As in the system's own apps.
    on_key_with("cmd+ctrl+s", KeyOptions { when: When::Always, ..KeyOptions::default() }, move |_| turn());
    view()
        .absolute()
        .top(|| px((global::<ui::Frame>().with(|f| f.1).max(28.0) - 28.0) / 2.0))
        .left(move || px(if shut() { 80.0 } else { ui::LEAD - 42.0 }))
        .w(px(34.0))
        .h(px(28.0))
        .rounded(px(8.0))
        .items_center()
        .justify_center()
        .active(|s| s.bg(ui::PRESSED))
        .role(AccessibilityRole::Button)
        .label(move || t!(if shut() { "app.list.show" } else { "app.list.hide" }))
        .on_press(turn)
        .child(ui::icon(ui::SIDEBAR, 19.0, ui::INK2))
}

/// Lies over everything while the system shows the app among others.
fn cover() -> impl IntoElement {
    let away = || lifecycle() != Lifecycle::Active && !cfg!(target_os = "macos");
    when(move || away() && prefs::with(|p| p.cover), || {
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .bg(ui::GROUND)
            .child(text("Comet").text_size(px(28.0)).font_weight(FontWeight::BOLD).text_color(ui::INK3))
    })
}

/// What happened, for a moment, under the title it is not to hide.
fn notices() -> impl IntoElement {
    let shown = signal(None::<store::Notice>);
    let y = animated_value(-190.0);
    effect(move || {
        let new = global::<store::Notice>().get();
        if new.turn == 0 {
            return;
        }
        spawn(async move {
            let (turn, held) = (new.turn, new.act.is_some());
            shown.set(Some(new));
            y.spring(0.0, ui::spring(0.5, 0.72));
            timer(std::time::Duration::from_millis(if held { 4800 } else { 3200 })).await;
            if global::<store::Notice>().with_untracked(|n| n.turn == turn) {
                y.spring(-190.0, ui::spring(0.4, 1.0));
            }
        });
    });
    view().absolute().top_0().left_0().right_0().pt(move || px(ui::top_edge())).px(px(16.0)).items_center().pointer_events(PointerEvents::BoxNone).child(
        view()
            .mt(px(56.0))
            .max_w(percentage(1.0))
            .min_h(px(50.0))
            .px(px(20.0))
            .py(px(12.0))
            .rounded(px(25.0))
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .backdrop_blur(px(20.0))
            .glass_effect(nsh_core::GlassEffect::Regular)
            .bind_translate_y(&y)
            .child(
                text(move || shown.with(|s| s.as_ref().map(|s| s.line.clone()).unwrap_or_default()))
                    .number_of_lines(2)
                    .flex_shrink(1.0)
                    .text_size(px(15.0))
                    .text_color(ui::INK),
            )
            .child(dynamic(move || {
                let act = shown.with(|s| s.as_ref().and_then(|s| s.act.clone()))?;
                Some(
                    view()
                        .px(px(8.0))
                        .py(px(6.0))
                        .my(px(-6.0))
                        .mr(px(-8.0))
                        .active(|s| s.opacity(0.45))
                        .role(AccessibilityRole::Button)
                        .on_press(move || {
                            ui::buzz();
                            (act.run)();
                            y.spring(-190.0, ui::spring(0.4, 1.0));
                        })
                        .child(
                            text(move || t!(act.label))
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::BLUE),
                        ),
                )
            })),
    )
}

/// The list alone, with what is opened over it; or, where there is room, at
/// the side of it.
fn pages() -> impl IntoElement {
    let split = computed(|| ui::sided());
    when(move || split.get(), || {
        view()
            .flex_1()
            .flex_row()
            .bg(ui::GROUND)
            .child(
                // It stays as it is while it is away: its sheets are still
                // asked for.
                view()
                    .w(|| px(if ui::lead() > 0.0 { ui::LEAD } else { 0.0 }))
                    .overflow_hidden()
                    .child(nav_stack().w(px(ui::LEAD)).flex_1().bg(ui::GROUND).text_color(ui::INK).child(home::home())),
            )
            .child(view().w(|| px(if ui::lead() > 0.0 { 1.0 } else { 0.0 })).bg(ui::LINE))
            .child(view().flex_1().child(stack(nothing())))
    })
    .otherwise(|| stack(home::home()))
}

/// At the side of the list while nothing is open.
fn nothing() -> NavPage {
    nav_page().header_visible(false).child(
        view().flex_1().items_center().justify_center().bg(ui::PAGE).child(ui::handle()).child(
            when(|| store::computers().is_empty(), || view().max_w(px(480.0)).child(home::empty(global::<Option<card::Card>>())))
                .otherwise(|| text(|| t!(if home::at_rest() { "common.none_connected" } else { "app.choose" })).text_size(px(17.0)).text_color(ui::INK3)),
        ),
    )
}

fn stack(first: NavPage) -> impl IntoElement {
        nav_stack()
            .flex_1()
            .bg(ui::GROUND)
            .text_color(ui::INK)
            .child(first)
            .child(each(
                store::routes,
                |(id, _): &(u32, store::Route)| *id,
                |route, depth| {
                    // What a page reads as it is made, as the window's size, is
                    // no reason to make it anew.
                    let page = untracked(|| match route.get_untracked().1 {
                        store::Route::Pane { computer, at } => pane::page(computer, at),
                        store::Route::Desk { computer } => desk::page(computer),
                        store::Route::Look { computer } => desk::look(&computer),
                    });
                    page.header_visible(false)
                        .on_dismiss(move || store::truncate(depth.get_untracked()))
                },
            ))
}
