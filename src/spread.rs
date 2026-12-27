//! The windows of one tab side by side, each where it lies in the tab. The
//! panes themselves shrink into place and one grows back.

use comet_core::{Pane, PaneRef};
use nsh_core::{GlassEffect, element::AdaptiveColor, prelude::*};

use crate::{overview, store, ui::*, words::t};

const SIDE: f32 = 20.0;
const GAP: f32 = 16.0;
/// Under each: its mark and its name.
const CAPTION: f32 = 32.0;

#[derive(Clone, Copy)]
pub struct Spread {
    pub on: Signal<bool>,
    /// It is there and not on its way out.
    pub taps: Signal<bool>,
    /// 0 the pane in front is all there is, 1 they lie side by side.
    pub far: AnimatedValue,
    /// Which was in front when it began.
    from: Signal<usize>,
}

/// Where a pane lies: its middle, and how large it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    x: f32,
    y: f32,
    size: f32,
}

/// Puts panes the shape of the screen where they are in the tab.
/// `room` is left, top, width and height of what there is for them.
fn spots(rects: &[[f32; 4]], (wide, high): (f32, f32), room: [f32; 4]) -> Vec<Spot> {
    rects
        .iter()
        .map(|[x, y, w, h]| {
            let (w, h) = (w * room[2], h * room[3]);
            let size = ((w - GAP) / wide).min((h - GAP - CAPTION) / high).clamp(0.08, 0.7);
            Spot { x: room[0] + x * room[2] + w / 2.0, y: room[1] + y * room[3] + (h - CAPTION) / 2.0, size }
        })
        .collect()
}

fn here(panes: &[Pane]) -> Vec<Spot> {
    let (wide, high) = (room(), win().height.0);
    let (top, bottom) = (top_edge() + 66.0, safe_area().bottom.0.max(16.0) + 58.0);
    let rects: Vec<_> = panes.iter().map(|p| p.rect).collect();
    spots(&rects, (wide, high), [SIDE - GAP / 2.0, top, wide - 2.0 * SIDE + GAP, high - top - bottom])
}

impl Spread {
    pub fn new() -> Self {
        Self { on: signal(false), taps: signal(false), far: animated_value(0.0), from: signal(0) }
    }

    pub fn enter(self, front: usize) {
        buzz();
        dismiss_keyboard();
        self.from.set(front);
        self.on.set(true);
        self.taps.set(true);
        spawn(async move {
            // What it needs is made first, so that it does not come midway.
            timer(std::time::Duration::from_millis(30)).await;
            self.far.spring(1.0, spring(0.46, 0.88));
        });
    }

    pub fn leave(self) {
        // On its way out it is not seen any more, but would take the taps.
        self.taps.set(false);
        // What was tapped may be made anew any moment, and with it would end
        // what waits here: this would lie unseen over the tab for good.
        store::owned(async move {
            if self.far.spring(0.0, spring(0.42, 0.92)).await {
                self.on.set(false);
            }
        });
    }

    /// Wraps a pane, which lies in the track of panes `at` screens along.
    /// `still` names it when it is a terminal whose picture may be old.
    pub fn shrinks(
        self,
        panes: Memo<Vec<Pane>>,
        at: ReadSignal<usize>,
        front: Signal<usize>,
        still: impl Fn() -> Option<(String, PaneRef)> + 'static,
        inside: AnyElement,
    ) -> View {
        let (dx, dy, less) = (animated_value(0.0), animated_value(0.0), animated_value(0.0));
        effect(move || {
            let (at, front) = (at.get(), front.get());
            let Some(spot) = panes.with(|p| here(p).get(at).copied()) else { return };
            let (wide, high) = (room(), win().height.0);
            // The track lies so that the one in front is on the screen.
            dx.set(spot.x - wide / 2.0 - (at as f32 - front as f32) * wide);
            dy.set(spot.y - high / 2.0);
            less.set(spot.size - 1.0);
        });
        let far = self.far;
        view()
            .z_index(move || i32::from(front.get() == at.get()))
            .overflow_hidden()
            .bg(PAGE)
            .rounded(move || px(if self.on.get() { 48.0 } else { 0.0 }))
            .bind_translate_x(&far.mul(&dx))
            .bind_translate_y(&far.mul(&dy))
            .bind_scale(&far.mul(&less).interpolate(&[-1.0, 0.0], &[0.0, 1.0]))
            .child(inside)
            // On the dark ground a dark window needs an edge. It shrinks with it.
            .child(when(move || self.on.get(), || {
                view().absolute().inset_0().rounded(px(48.0)).border(px(2.5)).border_color(rgba(0xFFFFFF2E))
            }))
            .child(dynamic(move || {
                let old = self.on.get() && self.from.get() != at.get();
                let (computer, at) = old.then(|| untracked(&still)).flatten()?;
                Some(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(PAGE)
                        .px(px(8.0))
                        .pt(px(top_edge() + 62.0))
                        .pb(px(40.0))
                        .child(overview::still(computer, at)),
                )
            }))
    }

    /// The names under them, and the taps.
    pub fn over(
        self,
        title: Memo<String>,
        panes: Memo<Vec<Pane>>,
        front: Signal<usize>,
        name: impl Fn(&Pane) -> (Face, String) + Clone + 'static,
        choose: impl Fn(usize) + Copy + 'static,
        tabs: std::rc::Rc<dyn Fn()>,
    ) -> impl IntoElement {
        let far = self.far;
        when(move || self.on.get(), move || {
            let (name, tabs) = (name.clone(), tabs.clone());
            let cards = dynamic(move || {
                let (wide, high) = (room(), win().height.0);
                panes.with(|panes| {
                    here(panes)
                        .into_iter()
                        .zip(panes)
                        .enumerate()
                        .map(|(at, (spot, pane))| {
                            let (face, line) = name(pane);
                            let (w, h) = (wide * spot.size, high * spot.size);
                            // A name may be wider than its narrow window.
                            let long = (w + 24.0).max(130.0).min(pane.rect[2] * (wide - 2.0 * SIDE + GAP) - 6.0);
                            view()
                                .absolute()
                                .left(px(spot.x - long / 2.0))
                                .top(px(spot.y - h / 2.0))
                                .w(px(long))
                                .h(px(h + CAPTION))
                                .items_center()
                                .role(AccessibilityRole::Button)
                                .label({
                                    let line = line.clone();
                                    move || t!("spread.window", name = line)
                                })
                                .on_press(move || choose(at))
                                .child(
                                    view()
                                        .w(px(w + 9.0))
                                        .h(px(h + 9.0))
                                        .mt(px(-4.5))
                                        .rounded(px(48.0 * spot.size + 4.5))
                                        .border(px(2.5))
                                        .border_color(move || if front.get() == at { white() } else { transparent_white() }),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(4.0))
                                        .h(px(CAPTION - 5.0))
                                        .child(view().w(px(24.0)).h(px(21.0)).child(
                                            view().absolute().left(px(-4.0)).top(px(-3.5)).scale(0.7).child(badge(
                                                face,
                                                AdaptiveColor::rgb(overview::BACK_COLOR, overview::BACK_COLOR),
                                            )),
                                        ))
                                        .child(
                                            text(line)
                                                .flex_shrink(1.0)
                                                .number_of_lines(1)
                                                .text_size(px(13.5))
                                                .text_color(white()),
                                        ),
                                )
                        })
                        .collect::<Vec<_>>()
                })
            });
            let dark = |src: ImageAsset, label: &'static str| {
                view()
                    .size(px(45.0))
                    .rounded(px(22.5))
                    .items_center()
                    .justify_center()
                    .backdrop_blur(px(20.0))
                    .glass_effect(GlassEffect::Regular.interactive())
                    .bg(rgba(0xFFFFFF24))
                    .role(AccessibilityRole::Button)
                    .label(move || t!(label))
                    .child(image(src).size(px(19.0)).tint_color(white()))
            };
            view()
                .absolute()
                .inset_0()
                .bind_opacity(&far.interpolate(&[0.7, 1.0], &[0.0, 1.0]))
                .pointer_events(move || if self.taps.get() { PointerEvents::Auto } else { PointerEvents::None })
                // Beside them: back to the one there was.
                .child(view().absolute().inset_0().on_press(move || self.leave()))
                .child(cards)
                .child(
                    view()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .pt(move || px(top_edge()))
                        .pointer_events(move || if self.taps.get() { PointerEvents::BoxNone } else { PointerEvents::None })
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .h(px(48.0))
                                .px(px(16.0))
                                .pointer_events(move || if self.taps.get() { PointerEvents::BoxNone } else { PointerEvents::None })
                                .child(dark(CLOSE, "spread.close").on_press(move || self.leave()))
                                .child(
                                    text(move || title.get())
                                        .flex_1()
                                        .text_center()
                                        .number_of_lines(1)
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(white()),
                                )
                                .child(view().w(px(45.0))),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(safe_area().bottom.0.max(16.0)))
                        .items_center()
                        .pointer_events(move || if self.taps.get() { PointerEvents::BoxNone } else { PointerEvents::None })
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(9.0))
                                .h(px(46.0))
                                .px(px(18.0))
                                .rounded(px(23.0))
                                .backdrop_blur(px(20.0))
                                .glass_effect(GlassEffect::Regular.interactive())
                                .bg(rgba(0xFFFFFF24))
                                .role(AccessibilityRole::Button)
                                .on_press(move || {
                                    let tabs = tabs.clone();
                                    self.taps.set(false);
                                    store::owned(async move {
                                        if self.far.spring(0.0, spring(0.28, 1.0)).await {
                                            self.on.set(false);
                                            tabs();
                                        }
                                    });
                                })
                                .child(image(GRID).size(px(18.0)).tint_color(white()))
                                .child(
                                    text(|| t!("common.all_tabs")).text_size(px(16.0)).font_weight(FontWeight::MEDIUM).text_color(white()),
                                ),
                        ),
                )
        })
    }
}

/// What the panes lie on.
pub fn ground(spread: Spread) -> impl IntoElement {
    bleed()
        .pointer_events(PointerEvents::None)
        .bg(rgb(overview::BACK_COLOR))
        .bind_opacity(&spread.far.interpolate(&[0.0, 0.15], &[0.0, 1.0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_lie_where_they_are_in_the_tab() {
        let rects = [[0.0, 0.0, 1.0, 0.5], [0.0, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]];
        let all = spots(&rects, (390.0, 844.0), [12.0, 100.0, 366.0, 640.0]);
        assert_eq!(all[0].x, 195.0);
        assert!(all[1].x < all[0].x && all[2].x > all[0].x);
        assert!(all[1].y > all[0].y && all[1].y == all[2].y);
        for (spot, rect) in all.iter().zip(rects) {
            assert!(390.0 * spot.size <= rect[2] * 366.0 && 844.0 * spot.size + CAPTION <= rect[3] * 640.0);
        }
    }
}
