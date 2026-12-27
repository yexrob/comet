//! All tabs of a computer as small pictures. The terminal shrinks into its
//! own and grows out of the one taken.

use std::rc::Rc;

use comet_core::{PaneRef, Session, Tab, host::Phase};
use comet_term::{Term, TermOptions, render::Painter};
use nsh_base::MenuButtonItem;
use nsh_core::{
    GlassEffect, ScrollbarSetting,
    element::{AdaptiveColor, ScrollEvent, SignalEquals, signal_with, untracked},
    prelude::*,
};
use nsh_gpu::GpuViewExt;

use crate::{
    pane::{Here, tab_at, theme},
    prefs,
    store::{self, network},
    ui::*,
    words::t,
};

const SIDE: f32 = 18.0;
const GAP: f32 = 14.0;
const HIGH: f32 = 212.0;
/// From one row of pictures to the next.
const ROW: f32 = HIGH + 31.0 + 18.0;
pub const BACK_COLOR: u32 = 0x0C0D10;
const FAINT: u32 = 0xAEB1BA;

thread_local! {
    /// How far the page of tabs in front is scrolled.
    static SCROLLED: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

fn width() -> f32 {
    (room() - 2.0 * SIDE - GAP) / 2.0
}

fn top() -> f32 {
    top_edge() + 72.0
}

/// A tab at the pane that has its focus.
pub fn ref_of(session: &Session, tab: &Tab) -> PaneRef {
    let pane = tab.panes.iter().find(|p| p.id == tab.focused).or(tab.panes.first());
    PaneRef {
        source: session.source,
        session: session.id.clone(),
        tab: tab.id.clone(),
        pane: pane.map(|p| p.id.clone()).unwrap_or_default(),
    }
}

/// On its way out it is not seen any more, but would take the taps.
#[derive(Clone, Copy, Default, PartialEq)]
struct Leaving(bool);

fn taken(over: Signal<bool>) -> bool {
    over.get() && !global::<Leaving>().get().0
}

pub fn enter(over: Signal<bool>, far: AnimatedValue) {
    buzz();
    over.set(true);
    global::<Leaving>().set(Leaving(false));
    // What was tapped may be gone the next moment.
    store::owned(async move {
        // The grid is made first, so that it does not come in the middle.
        timer(std::time::Duration::from_millis(30)).await;
        far.spring(1.0, spring(0.46, 0.88));
    });
}

fn leave(over: Signal<bool>, far: AnimatedValue) {
    global::<Leaving>().set(Leaving(true));
    // What was tapped to leave may be gone before the terminal is back.
    store::owned(async move {
        if far.spring(0.0, spring(0.42, 0.92)).await {
            over.set(false);
        }
    });
}

/// Wraps the terminal: it goes to where its picture is in the grid.
pub fn shrinks(far: AnimatedValue, over: Signal<bool>, here: Signal<Here>) -> View {
    let less = animated_value(untracked(|| width() / room()) - 1.0);
    let spot = animated_value(0.0);
    let line = animated_value(0.0);
    effect(move || {
        // Measured anew each time it opens.
        let _ = over.get();
        let high = win().height.0;
        let size = width() / room();
        less.set(size - 1.0);
        let at = here.with(tab_at).and_then(|(s, t)| s.tabs.iter().position(|x| x.id == t.id)).unwrap_or(0);
        // Its picture lacks what lies beside the notch.
        spot.set(sides() * (1.0 - size) + SIDE + (at % 2) as f32 * (width() + GAP));
        // The end of the terminal is what its picture shows.
        line.set(top() + (at / 2) as f32 * ROW - SCROLLED.get() + HIGH - high * size);
    });
    view()
        .absolute()
        .inset_0()
        .origin_top_left()
        .overflow_hidden()
        .rounded(move || px(if over.get() { 44.0 } else { 0.0 }))
        .pointer_events(move || if taken(over) { PointerEvents::None } else { PointerEvents::Auto })
        .bind_translate_x(&far.mul(&spot))
        .bind_translate_y(&far.mul(&line))
        .bind_scale(&far.mul(&less).interpolate(&[-1.0, 0.0], &[0.0, 1.0]))
        .bind_opacity(&far.interpolate(&[0.0, 0.7, 1.0], &[1.0, 1.0, 0.0]))
}

pub fn overview(here: Signal<Here>, over: Signal<bool>, far: AnimatedValue, to: Rc<dyn Fn(Here)>) -> impl IntoElement {
    when(move || over.get(), move || {
        let to = to.clone();
        let on = computed(move || here.with(|h| h.0.clone()));
        view()
            .absolute()
            .inset_0()
            .pointer_events(move || if taken(over) { PointerEvents::Auto } else { PointerEvents::None })
            .child(bleed().bg(rgb(BACK_COLOR)))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bind_opacity(&far.interpolate(&[0.0, 0.62], &[0.0, 1.0]))
                    .bind_scale(&far.interpolate(&[0.0, 1.0], &[0.93, 1.0]))
                    .child(dynamic(move || {
                        pages(on.get(), here, over, far, to.clone())
                    })),
            )
    })
}

fn pages(computer: String, here: Signal<Here>, over: Signal<bool>, far: AnimatedValue, to: Rc<dyn Fn(Here)>) -> impl IntoElement {
    let wide = room();
    let live = {
        let computer = computer.clone();
        computed(move || store::live(&computer))
    };
    let sessions = computed(move || live.with(|l| l.as_ref().and_then(|l| l.state.sessions.clone()).unwrap_or_default()));
    let keys = computed(move || sessions.with(|s| s.iter().map(|s| (s.source.name(), s.id.clone())).collect::<Vec<_>>()));
    let front = signal(
        here.with_untracked(|(_, at)| sessions.with_untracked(|s| s.iter().position(|s| s.source == at.source && s.id == at.session)))
            .unwrap_or(0),
    );
    let track = element_ref();
    {
        let track = track.clone();
        let start = front.get_untracked() as f32 * wide;
        spawn(async move { track.scroll_to_offset(px(start), false) });
    }
    let title = computed(move || {
        let at = front.get();
        sessions.with(|s| s.get(at).map(|s| s.name.clone()).unwrap_or_default())
    });
    let count = computed(move || sessions.with(Vec::len));
    let grid = {
        let (computer, to) = (computer.clone(), to.clone());
        move |key: ReadSignal<(&'static str, String)>, _: ReadSignal<usize>| {
            let (source, id) = key.get_untracked();
            let session = computed(move || sessions.with(|s| s.iter().find(|s| s.source.name() == source && s.id == id).cloned()));
            let tabs = computed(move || session.with(|s| s.as_ref().map(|s| s.tabs.clone()).unwrap_or_default()));
            let (computer, to) = (computer.clone(), to.clone());
            let (new_on, new_to) = (computer.clone(), to.clone());
            view().w(px(wide)).h_full().child(
                scroll()
                    .flex_1()
                    .on_scroll(move |e: &ScrollEvent| SCROLLED.set(e.offset.y.0))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap_x(px(GAP))
                            .gap_y(px(18.0))
                            .px(px(SIDE))
                            .pt(px(top()))
                            .pb(px(safe_area().bottom.0 + 80.0))
                            .child(each(
                                move || tabs.get(),
                                |t: &Tab| t.id.clone(),
                                move |tab, _| {
                                    let to = to.clone();
                                    let on = computer.clone();
                                    let at = computed(move || session.with(|s| s.as_ref().map(|s| tab.with(|t| ref_of(s, t)))));
                                    let mine = {
                                        let on = on.clone();
                                        computed(move || {
                                            here.with(|(c, h)| *c == on && at.with(|a| a.as_ref().is_some_and(|a| a.session == h.session && a.tab == h.tab)))
                                        })
                                    };
                                    let press = {
                                        let on = on.clone();
                                        move || {
                                            if let Some(at) = at.get_untracked() {
                                                buzz();
                                                to((on.clone(), at));
                                                leave(over, far);
                                            }
                                        }
                                    };
                                    shot(on, tab, at, mine, press)
                                },
                            ))
                            .child(
                                frame()
                                    .role(AccessibilityRole::Button)
                                    .label(|| t!("common.new_tab"))
                                    .on_press(move || {
                                        let Some((source, id)) = session.with_untracked(|s| s.as_ref().map(|s| (s.source, s.id.clone()))) else { return };
                                        let (on, to) = (new_on.clone(), new_to.clone());
                                        let from = here.with_untracked(|(on, at)| (*on == new_on && at.source == source && at.session == id).then(|| at.clone()));
                                        store::make_tab(&new_on, source, &id, from, move |at| {
                                            to((on, at));
                                            leave(over, far);
                                        });
                                    })
                                    .child(
                                        view()
                                            .h(px(HIGH))
                                            .rounded(px(28.0))
                                            .items_center()
                                            .justify_center()
                                            .bg(rgb(0x1B1D22))
                                            .child(image(PLUS).size(px(28.0)).tint_color(rgb(FAINT))),
                                    )
                                    .child(caption(None, || t!("common.new_tab"))),
                            ),
                    ),
            )
        }
    };
    let round = |src: ImageAsset, label: &'static str| {
        view()
            .size(px(45.0))
            .rounded(px(22.5))
            .items_center()
            .justify_center()
            .backdrop_blur(px(20.0))
            .glass_effect(GlassEffect::Regular.interactive())
            .role(AccessibilityRole::Button)
            .label(move || t!(label))
            .child(image(src).size(px(21.0)).tint_color(white()))
    };
    let made = {
        let (computer, to) = (computer.clone(), to.clone());
        move || {
            let Some(from) = sessions.with_untracked(|s| {
                let front = s.get(front.get_untracked())?;
                let tab = front.tabs.iter().find(|t| t.id == front.active_tab).or(front.tabs.first());
                let there = here.with_untracked(|(on, at)| (*on == computer && at.source == front.source && at.session == front.id).then(|| at.clone()));
                there.or(tab.map(|t| ref_of(front, t)))
            }) else {
                return;
            };
            let (on, to) = (computer.clone(), to.clone());
            store::make_session(&computer, from.source, Some(from.clone()), move |at| {
                to((on, at));
                leave(over, far);
            });
        }
    };
    view()
        .absolute()
        .inset_0()
        .child(
            scroll()
                .element_ref(&track)
                .horizontal()
                .paging(true)
                .scrollbar(ScrollbarSetting::Hidden)
                .absolute()
                .inset_0()
                .on_scroll(move |e: &ScrollEvent| {
                    let at = (e.offset.x.0 / wide).round().max(0.0) as usize;
                    if at != front.get_untracked() {
                        front.set(at);
                    }
                })
                .child(view().flex_row().h_full().child(each(move || keys.get(), |k| k.clone(), grid))),
        )
        .child(
            view().absolute().top_0().left_0().right_0().pt(move || px(top_edge())).pointer_events(PointerEvents::BoxNone).child(
                view()
                    .flex_row()
                    .items_center()
                    .h(px(48.0))
                    .px(px(16.0))
                    .child(round(CLOSE, "overview.close").on_press(move || leave(over, far)))
                    .child(
                        view()
                            .flex_1()
                            .items_center()
                            .child(text(move || title.get()).text_size(px(16.5)).font_weight(FontWeight::SEMIBOLD).text_color(white()))
                            .child(dynamic(move || {
                                (count.get() > 1).then(|| {
                                    view().flex_row().gap(px(6.0)).mt(px(6.0)).child(
                                        (0..count.get())
                                            .map(|at| {
                                                view()
                                                    .size(px(6.0))
                                                    .rounded(px(3.0))
                                                    .bg(white())
                                                    .opacity(move || if front.get() == at { 1.0 } else { 0.3_f32 })
                                                    .transition_opacity()
                                                    .duration(200.0)
                                            })
                                            .collect::<Vec<_>>(),
                                    )
                                })
                            })),
                    )
                    .child(
                        menu(22.5)
                            .items(|| vec![MenuButtonItem::new("new", t!("common.new_session")).icon("plus.rectangle.on.rectangle")])
                            .accessibility_label(|| Some(t!("common.more").into()))
                            .on_select(move |_: &SharedString| made())
                            .child(round(DOTS, "common.more")),
                    ),
            ),
        )
        .child(switcher(computer, live, to))
}

/// Which computer; another one at a tap.
fn switcher(computer: String, live: Memo<Option<store::Live>>, to: Rc<dyn Fn(Here)>) -> impl IntoElement {
    let items = move || {
        store::computers()
            .iter()
            .filter(|l| l.state.phase == Phase::Online)
            .map(|l| MenuButtonItem::new(l.computer.id.clone(), l.shown_name()).checked(l.computer.id == computer))
            .collect::<Vec<_>>()
    };
    let name = computed(move || live.with(|l| l.as_ref().map(|l| l.shown_name()).unwrap_or_default()));
    let face = computed(move || live.with(|l| l.as_ref().map(|l| l.computer.icon()).unwrap_or_default()));
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(safe_area().bottom.0.max(16.0)))
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(
            menu(23.0)
                .items(items)
                .accessibility_label(|| Some(t!("common.switch_computer").into()))
                .on_select(move |id: &SharedString| {
                    let first = store::live_now(id).and_then(|l| {
                        let sessions = l.state.sessions?;
                        let session = sessions.iter().find(|s| !s.tabs.is_empty())?;
                        Some(ref_of(session, &session.tabs[0]))
                    });
                    if let Some(at) = first {
                        to((id.to_string(), at));
                    }
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .h(px(46.0))
                        .px(px(18.0))
                        .rounded(px(23.0))
                        .backdrop_blur(px(20.0))
                        .glass_effect(GlassEffect::Regular.interactive())
                        .child(dynamic(move || {
                            image(crate::card::picture(&face.get())).size(px(19.0)).tint_color(white())
                        }))
                        .child(text(move || name.get()).text_size(px(16.0)).font_weight(FontWeight::MEDIUM).text_color(white()))
                        .child(image(UPDOWN).size(px(14.0)).tint_color(rgb(FAINT))),
                ),
        )
}

fn frame() -> View {
    view().w(px(width())).active(|s| s.scale(0.97)).transition_transform().duration(200.0)
}

fn caption(face: Option<Face>, title: impl IntoReactive<SharedString>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h(px(31.0))
        .pt(px(10.0))
        .px(px(6.0))
        .child(face.map(|face| {
            view().w(px(24.0)).h(px(21.0)).child(
                view().absolute().left(px(-4.0)).top(px(-3.5)).scale(0.75).child(badge(face, AdaptiveColor::rgb(BACK_COLOR, BACK_COLOR))),
            )
        }))
        .child(text(title).flex_1().number_of_lines(1).text_size(px(14.0)).text_color(white()))
}

/// The last picture of a pane, without opening it.
pub fn still(computer: String, at: PaneRef) -> impl IntoElement {
    let term = Term::new(TermOptions {
        theme: untracked(theme),
        font_size: 12.0,
        remote_history: false,
        fit: true,
        out: Box::new(|_| {}),
    });
    term.set_style(prefs::now().style());
    let there = signal_with(false, SignalEquals::Never);
    let filled = term.clone();
    spawn(async move {
        let Some(host) = store::host(&computer) else { return };
        let picture = network(async move { host.peek(&at).await }).await;
        if let Some(Err(fault)) = &picture {
            log::warn!("no picture of a pane: {fault}");
        }
        if let Some(Ok(picture)) = picture {
            filled.resize(picture.cols, picture.rows);
            filled.write(&picture.data);
            there.set(true);
        }
    });
    let light = animated_value(0.0);
    effect(move || {
        if there.get() {
            light.timing(1.0, 220.0, Easing::EaseOut);
        }
    });
    gpu_view().renderer(move || Painter::new(term.clone())).flex_1().bind_opacity(&light)
}

fn shot(
    computer: String,
    tab: ReadSignal<Tab>,
    at: Memo<Option<PaneRef>>,
    mine: Memo<bool>,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let label = computed(move || {
        tab.with(|t| {
            let agent = t.panes.iter().find_map(|p| p.agent.as_ref());
            (
                t.called().to_owned(),
                Glyph::of(agent.map(|a| a.name.as_str())),
            )
        })
    });
    frame()
        .role(AccessibilityRole::Button)
        .label(move || label.get().0)
        .on_press(press)
        .child(
            view()
                .h(px(HIGH))
                .child(when(move || mine.get(), || {
                    view().absolute().inset(px(-5.5)).rounded(px(33.5)).border(px(2.5)).border_color(white())
                }))
                .child(
                    view()
                        .size_full()
                        .rounded(px(28.0))
                        .overflow_hidden()
                        .bg(PAGE)
                        .border(px(1.0))
                        .border_color(rgba(0xFFFFFF1F))
                        .px(px(10.0))
                        .py(px(12.0))
                        .child(at.get_untracked().map(|at| still(computer, at))),
                ),
        )
        .child(dynamic(move || {
            let (title, glyph) = label.get();
            caption(Some(Face { glyph, many: false, fresh: false }), title)
        }))
}
