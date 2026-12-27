//! How much of its plan the agent in front has used: a mark of two rings in
//! the header, the outer one for five hours and the inner one for seven
//! days, and a card that says it in full.

use std::{f32::consts::PI, time::Duration};

use comet_core::{
    Fault,
    chat::usage::{Plan, Span, Usage},
};
use nsh_core::{
    canvas::LineCap,
    GlassEffect,
    element::{AdaptiveColor, AnimatedValue, ElementRef},
    prelude::*,
};

use crate::{
    store::{self, network},
    ui::*,
    words::t,
};

const WARN: AdaptiveColor = AdaptiveColor::rgb(0xA34B00, 0xFFAB57);
/// How wide the card is: up to the button to go back, on a small phone.
const WIDE: f32 = 301.0;
/// How far the middle of the mark is from the card's corner.
const MARK: [f32; 2] = [112.5, 22.5];

/// The computer, the agent, and the folder it keeps its things in, if not in
/// the usual one.
pub type Account = (String, Plan, Option<String>);

#[derive(Debug, Clone, PartialEq)]
struct Reading {
    of: Account,
    busy: bool,
    /// How many tries in a row failed.
    failed: u32,
    /// When it was tried last.
    tried: u64,
    /// `Some(None)`: it has no limits to tell of.
    usage: Option<Option<Usage>>,
}

/// One for each computer and agent, as the limits are the account's.
#[derive(Clone, Default)]
struct Readings(Vec<Reading>);

fn reading(of: &Account) -> Option<Reading> {
    global::<Readings>().with(|all| all.0.iter().find(|r| r.of == *of).cloned())
}

fn change(of: &Account, how: impl FnOnce(&mut Reading)) {
    global::<Readings>().update(|all| {
        let at = all.0.iter().position(|r| r.of == *of).unwrap_or_else(|| {
            all.0.push(Reading { of: of.clone(), busy: false, failed: 0, tried: 0, usage: None });
            all.0.len() - 1
        });
        how(&mut all.0[at]);
    });
}

/// Reads it, unless that was done less than `rest` ago; after a failure
/// sooner. `asked`: by hand.
fn read(of: &Account, rest: Duration, asked: bool) {
    let old = untracked(|| reading(of));
    if let Some(old) = &old {
        let soon = Duration::from_secs(15 << (2 * old.failed.saturating_sub(1)).min(8));
        let rest = if old.failed > 0 { rest.min(soon) } else { rest };
        if old.busy || now().saturating_sub(old.tried) < rest.as_millis() as u64 {
            return;
        }
    }
    let Some(host) = store::host(&of.0) else { return };
    change(of, |r| r.busy = true);
    let of = of.clone();
    // It is there for the next page, too.
    store::owned(async move {
        let (_, plan, home) = of.clone();
        let new = network(async move { host.usage(plan, home.as_deref()).await }).await;
        let failed = !matches!(new, Some(Ok(_)));
        change(&of, |r| {
            r.busy = false;
            match new {
                Some(Ok(usage)) => (r.failed, r.tried, r.usage) = (0, now(), Some(usage)),
                // There is no connection now: that says nothing of it.
                Some(Err(Fault::Lost)) | None => {}
                Some(Err(_)) => (r.failed, r.tried) = (r.failed + 1, now()),
            }
        });
        if failed && asked {
            store::notice(t!("usage.missed"));
        }
    });
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

/// Of a tab: whose limits, and whether the card is open.
#[derive(Clone, Copy)]
pub struct Shelf {
    of: Memo<Option<Account>>,
    open: Signal<bool>,
    /// 0 the mark, 1 the card.
    pub far: AnimatedValue,
    /// The mark and the card, for a screen reader.
    seen: Stored<[ElementRef; 2]>,
}

impl Shelf {
    pub fn new(of: Memo<Option<Account>>) -> Self {
        let shelf = Self { of, open: signal(false), far: animated_value(0.0), seen: stored([element_ref(), element_ref()]) };
        // Another agent in front has another card.
        effect(move || {
            of.with(|_| ());
            untracked(|| shelf.close());
        });
        shelf
    }

    pub fn plan(name: &str) -> Option<Plan> {
        match Glyph::of(Some(name)) {
            Glyph::Claude => Some(Plan::Claude),
            Glyph::Codex => Some(Plan::Codex),
            _ => None,
        }
    }

    pub fn is_there(self) -> bool {
        self.of.with(Option::is_some)
    }

    /// What is under the card is not to be read out.
    pub fn covers(self) -> bool {
        self.open.get() && self.is_there()
    }

    fn enter(self) {
        buzz();
        dismiss_keyboard();
        if let Some(of) = self.of.get_untracked() {
            read(&of, Duration::from_secs(20), false);
        }
        self.open.set(true);
        self.far.spring(1.0, spring(0.42, 0.8));
        store::owned(async move {
            timer(Duration::from_millis(350)).await;
            self.seen.get()[1].set_accessibility_focus();
        });
    }

    fn close(self) {
        if !self.open.get_untracked() {
            return;
        }
        store::owned(async move {
            if self.far.spring(0.0, spring(0.28, 1.0)).await {
                self.open.set(false);
                self.seen.get()[0].set_accessibility_focus();
            }
        });
    }
}

/// A limit that started over since it was read: what is used of the new one
/// is not known yet.
fn is_over(span: &Span, now: u64) -> bool {
    span.resets.is_some_and(|at| at <= now)
}

fn fresh(span: Span, now: u64) -> Span {
    if is_over(&span, now) { Span { used: 0.0, ..span } } else { span }
}

fn tone(used: f32) -> Option<AdaptiveColor> {
    match used {
        u if u >= 100.0 => Some(RED),
        u if u >= 80.0 => Some(WARN),
        _ => None,
    }
}

fn percent(used: f32) -> i64 {
    // What is not used up does not say so.
    if used < 100.0 { (used.round() as i64).min(99) } else { used.round() as i64 }
}

/// The button in the header.
pub fn mark(shelf: Shelf) -> impl IntoElement {
    // While it is on screen it is kept up to date. Codex notes it by itself;
    // Claude Code has to be started for it.
    let clock = signal(now());
    spawn(async move {
        loop {
            if let Some(of) = shelf.of.get_untracked() {
                let now = now();
                clock.set(now);
                let old = untracked(|| reading(&of)).and_then(|r| Some((r.tried, r.usage??)));
                // One started over since: there is something new to know.
                let over = old.is_some_and(|(tried, usage)| {
                    [usage.five, usage.week].iter().flatten().any(|s| is_over(s, now) && s.resets.is_some_and(|at| tried < at + 60_000))
                });
                let rest = match of.1 {
                    _ if over => 20,
                    Plan::Claude => 300,
                    Plan::Codex => 180,
                };
                read(&of, Duration::from_secs(rest), false);
            }
            timer(Duration::from_secs(3)).await;
        }
    });
    let found = computed(move || shelf.of.get().and_then(|of| reading(&of)));
    let spans = computed(move || {
        let usage = found.with(|r| r.as_ref()?.usage.clone())??;
        let now = clock.get();
        Some([usage.five.map(|s| fresh(s, now)), usage.week.map(|s| fresh(s, now))])
    });
    // Known not to be there, not only on its way.
    let missing = computed(move || found.with(|r| r.as_ref().is_some_and(|r| r.usage == Some(None) || r.usage.is_none() && r.failed > 0)));
    let ends = [animated_value(0.0), animated_value(0.0)];
    effect(move || {
        for (end, span) in ends.iter().zip(spans.get().unwrap_or_default()) {
            end.spring(span.map_or(0.0, |s| s.used.clamp(0.0, 100.0) / 100.0), spring(0.7, 1.0));
        }
    });
    view()
        .size(px(45.0))
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(move || match spans.get() {
            Some([Some(five), Some(week)]) => t!("usage.mark.both", five = percent(five.used), week = percent(week.used)),
            Some([Some(five), None]) => t!("usage.mark.five", five = percent(five.used)),
            Some([None, Some(week)]) => t!("usage.mark.week", week = percent(week.used)),
            Some([None, None]) => t!("usage.mark"),
            None if missing.get() => t!("usage.mark.failed"),
            None => t!("usage.mark.reading"),
        })
        .element_ref(&shelf.seen.get()[0])
        .active(|s| s.opacity(0.5))
        .on_press(move || shelf.enter())
        .child(
            canvas(move || {
                let painter = Painter::new().line_cap(LineCap::Round);
                if missing.get() {
                    // Dashes and a mark, not rings that say nothing was used.
                    let ink = color(INK2);
                    let mut painter = painter.stroke_color(ink).line_width(2.0);
                    for at in 0..8 {
                        let from = at as f32 * PI / 4.0;
                        painter = painter.begin_path().arc(13.0, 13.0, 10.0, from, from + 0.36).stroke();
                    }
                    return painter
                        .line_width(2.3)
                        .begin_path()
                        .move_to(13.0, 8.4)
                        .line_to(13.0, 13.8)
                        .stroke()
                        .begin_path()
                        .move_to(13.0, 17.4)
                        .line_to(13.0, 17.5)
                        .stroke();
                }
                let mut painter = painter.line_width(3.0);
                let known = spans.get();
                for ((radius, end), span) in [11.0, 6.2].into_iter().zip(&ends).zip(known.unwrap_or_default()) {
                    // A limit the plan does not have has no ring.
                    if known.is_some() && span.is_none() {
                        continue;
                    }
                    painter = painter.stroke_color(color(track())).begin_path().arc(13.0, 13.0, radius, 0.0, 2.0 * PI).stroke();
                    if span.is_some_and(|s| s.used >= 0.5) {
                        let to = end.interpolate(&[0.0, 1.0], &[-PI / 2.0, PI * 1.5]);
                        painter = painter
                            .stroke_color(color(span.and_then(|s| tone(s.used)).unwrap_or(INK)))
                            .begin_path()
                            .arc(13.0, 13.0, radius, -PI / 2.0, &to)
                            .stroke();
                    }
                }
                painter
            })
            .size(px(26.0))
            // Not read yet is not nothing used.
            .opacity(move || if spans.with(Option::is_some) || missing.get() { 1.0_f32 } else { 0.45 }),
        )
}

fn track() -> AdaptiveColor {
    AdaptiveColor::new(rgba(0x1B1B1E26), rgba(0xF5F5F733))
}

/// Which of the two rings a limit is.
fn key(outer: bool, on: AdaptiveColor) -> impl IntoElement {
    canvas(move || {
        let ring = |painter: Painter, radius: f32, lit: bool| {
            painter.stroke_color(color(if lit { on } else { track() })).begin_path().arc(9.0, 9.0, radius, 0.0, 2.0 * PI).stroke()
        };
        ring(ring(Painter::new().line_width(2.5), 7.6, outer), 3.7, !outer)
    })
    .size(px(18.0))
}

/// `2 小时 14 分钟`, `1 天 18 小时`.
fn left(millis: u64) -> String {
    let minutes = millis.div_ceil(60_000).max(1);
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => t!("usage.left.m", m = m),
        (0, h, m) => t!("usage.left.h", h = h, m = m),
        (d, h, _) => t!("usage.left.d", d = d, h = h),
    }
}

/// `今天 16:40`, `周五 9:00`, by the clock on the wall, which may have only
/// `twelve` hours: `今天 下午 4:40`. `east`: how far that is from Greenwich,
/// in seconds.
fn wall(at: u64, now: u64, east: i64, twelve: bool) -> String {
    let local = |t: u64| t as i64 / 1000 + east;
    let (day, today) = (local(at).div_euclid(86_400), local(now).div_euclid(86_400));
    let minutes = local(at).rem_euclid(86_400) / 60;
    let name = match day - today {
        0 => "usage.today",
        1 => "usage.tomorrow",
        // 1970 began on a Thursday.
        _ => ["usage.day.4", "usage.day.5", "usage.day.6", "usage.day.0", "usage.day.1", "usage.day.2", "usage.day.3"][day.rem_euclid(7) as usize],
    };
    let (hour, minute) = (minutes / 60, minutes % 60);
    let time = match twelve {
        true => t!(if hour < 12 { "usage.am" } else { "usage.pm" }, time = format!("{}:{minute:02}", (hour + 11) % 12 + 1)),
        false => format!("{hour}:{minute:02}"),
    };
    t!("usage.at", day = t!(name), time = time)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn east(at: u64) -> i64 {
    use objc2_foundation::{NSDate, NSTimeZone};
    let date = NSDate::dateWithTimeIntervalSince1970(at as f64 / 1000.0);
    NSTimeZone::localTimeZone().secondsFromGMTForDate(&date) as i64
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn east(_: u64) -> i64 {
    0
}

fn row(name: &'static str, outer: bool, span: Span, clock: u64) -> impl IntoElement {
    let on = tone(span.used);
    let used = percent(span.used);
    let (when, at) = match span.resets {
        Some(at) if at <= clock => (t!("usage.over"), String::new()),
        Some(at) => (t!("usage.resets", time = left(at.saturating_sub(clock))), wall(at, clock, east(at), locale_settings().hour_cycle.twelve_hour())),
        None if span.used <= 0.0 => (t!("usage.not_begun"), String::new()),
        None => (t!("usage.unknown"), String::new()),
    };
    let label = t!(if at.is_empty() { "usage.row" } else { "usage.row.at" }, name = t!(name), used = used, when = when, at = at);
    view()
        .gap(px(8.0))
        .accessible(true)
        .label(label)
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(28.0))
                .child(key(outer, on.unwrap_or(INK)))
                .child(
                    text(move || t!(name))
                        .flex_1()
                        .ml(px(7.0))
                        .text_size(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(on.unwrap_or(INK)),
                )
                .child(text(|| t!("usage.used")).text_size(px(15.0)).text_color(INK2).mt(px(10.0)))
                .child(
                    text(used.to_string())
                        .ml(px(5.0))
                        .text_size(px(28.0))
                        .line_height(px(28.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(on.unwrap_or(INK)),
                )
                .child(text("%").ml(px(1.0)).text_size(px(15.0)).text_color(INK2).mt(px(10.0))),
        )
        .child(
            view().h(px(8.0)).rounded(px(4.0)).overflow_hidden().bg(track()).child(
                view()
                    .h(px(8.0))
                    .rounded(px(4.0))
                    .w(relative(span.used.clamp(0.0, 100.0) / 100.0))
                    .bg(on.unwrap_or(BLUE)),
            ),
        )
        .child(
            view()
                .flex_row()
                .justify_between()
                .child(text(when).text_size(px(14.0)).tabular_nums())
                .child(text(at).text_size(px(14.0)).tabular_nums().text_color(INK2)),
        )
}

/// Instead of the limits: why there are none.
fn words(title: &'static str, more: &'static str) -> View {
    view()
        .pt(px(8.0))
        .gap(px(3.0))
        .child(text(move || t!(title)).text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD))
        .child(text(move || t!(more)).text_size(px(15.0)).line_height(px(21.0)).text_color(INK2))
}

/// The card, over everything of its tab. It grows out of the mark.
pub fn card(shelf: Shelf) -> impl IntoElement {
    when(move || shelf.open.get() && shelf.is_there(), move || {
        let clock = signal(now());
        spawn(async move {
            loop {
                timer(Duration::from_secs(10)).await;
                clock.set(now());
            }
        });
        let found = computed(move || shelf.of.get().and_then(|of| reading(&of)));
        let busy = computed(move || found.with(|r| r.as_ref().is_none_or(|r| r.busy)));
        let again = move || {
            if let Some(of) = shelf.of.get_untracked() {
                buzz();
                read(&of, Duration::ZERO, true);
            }
        };
        let turn = animated_value(0.0);
        effect(move || {
            if busy.get() && !reduce_motion() {
                turn.keyframes(
                    [Keyframe::at(0.0, 0.0), Keyframe::at(1.0, 360.0)],
                    KeyframeTiming::new(900.0).easing(Easing::Linear).infinite(),
                );
            } else {
                turn.set(0.0);
            }
        });
        let high = signal(250.0_f32);
        let far = shelf.far;
        let small = 0.35;
        let held = 1.0 - small;
        let width = move || (win().width.0 - 89.0).min(WIDE);
        let name = move || shelf.of.with(|of| of.as_ref().map(|of| of.1)).map_or("", |p| if p == Plan::Claude { "Claude Code" } else { "Codex" });
        let head = view()
            .flex_row()
            .items_center()
            .h(px(32.0))
            .child(text(move || t!("usage.title", name = name())).text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD))
            // Codex says it only as it works.
            .child(
                text(move || {
                    let seen = found.with(|r| Some((r.as_ref()?.usage.as_ref()?.as_ref()?.seen, r.as_ref()?.failed > 0)));
                    match seen.map(|(s, failed)| (clock.get().saturating_sub(s) / 60_000, failed)) {
                        Some((_, true)) => t!("usage.old"),
                        Some((m @ 10.., _)) => t!("usage.ago", ago = crate::home::ago(m * 60)),
                        _ => String::new(),
                    }
                })
                .flex_1()
                .ml(px(8.0))
                .number_of_lines(1)
                .text_size(px(13.0))
                .text_color(INK2),
            )
            .child(
                view()
                    .size(px(44.0))
                    .mr(px(-12.0))
                    .items_center()
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .label(|| t!("usage.refresh"))
                    .active(|s| s.opacity(0.5))
                    .on_press(again)
                    .child(view().bind_rotate(&turn).child(icon(RELOAD, 18.0, INK2))),
            );
        let body = dynamic(move || {
            let clock = clock.get();
            let now = found.get();
            match now.as_ref().map(|r| (&r.usage, r.failed > 0)) {
                Some((Some(Some(usage)), _)) => {
                    let rows = [("usage.five", true, usage.five), ("usage.week", false, usage.week)];
                    view().gap(px(20.0)).pt(px(12.0)).children(
                        rows.into_iter().filter_map(|(name, outer, span)| Some(row(name, outer, fresh(span?, clock), clock).into_element())),
                    )
                }
                Some((Some(None), _)) => match shelf.of.with(|of| of.as_ref().map(|of| of.1)) {
                    Some(Plan::Codex) => words("usage.none", "usage.none.codex"),
                    _ => words("usage.none", "usage.none.claude"),
                },
                Some((None, true)) if !busy.get() => {
                    words("usage.failed", "usage.failed.why").child(
                        view()
                            .mt(px(14.0))
                            .h(px(44.0))
                            .rounded(px(22.0))
                            .items_center()
                            .justify_center()
                            .bg(track())
                            .role(AccessibilityRole::Button)
                            .label(|| t!("common.try_again"))
                            .active(|s| s.opacity(0.5))
                            .on_press(again)
                            .child(text(|| t!("common.try_again")).text_size(px(16.0)).font_weight(FontWeight::MEDIUM)),
                    )
                }
                _ => words("usage.reading", "usage.reading.first"),
            }
        });
        view()
            .absolute()
            .inset_0()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0000001A))
                    .bind_opacity(&far.interpolate(&[0.0, 1.0], &[0.0, 1.0]))
                    .role(AccessibilityRole::Button)
                    .label(|| t!("usage.close"))
                    .on_press(move || shelf.close()),
            )
            .child(
                view()
                    .element_ref(&shelf.seen.get()[1])
                    .absolute()
                    .top(move || px(top_edge() + 1.0))
                    .right(px(16.0))
                    .w(move || px(width()))
                    .rounded(px(30.0))
                    .px(px(20.0))
                    .pt(px(13.0))
                    .pb(px(18.0))
                    .on_layout(move |b: &Bounds<Points>| {
                        let new = b.size.height.0;
                        if (high.get_untracked() - new).abs() > 0.5 {
                            high.set(new);
                        }
                    })
                    .backdrop_blur(px(30.0))
                    .glass_effect(GlassEffect::Regular)
                    .bg(AdaptiveColor::new(rgba(0xF7F8FACC), rgba(0x28292ED9)))
                    .bind_opacity(&far.interpolate(&[0.0, 0.45], &[0.0, 1.0]))
                    // It grows out of the mark, not of its own middle.
                    .bind_translate_x(&far.interpolate(&[0.0, 1.0], &[held * (WIDE / 2.0 - MARK[0]), 0.0]))
                    .bind_translate_y(&far.interpolate(&[0.0, 1.0], &[-held * (high.get_untracked() / 2.0 - MARK[1]), 0.0]))
                    .bind_scale(&far.interpolate(&[0.0, 1.0], &[small, 1.0]))
                    .child(head)
                    .child(body),
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::tests::speaking;

    #[test]
    fn times_read_as_a_person_says_them() {
        assert_eq!(left(134 * 60_000), "2 小时 14 分钟");
        assert_eq!(left(59_000), "1 分钟");
        assert_eq!(left((42 * 60 + 34) * 60_000), "1 天 18 小时");
        // 2026-12-23 06:26 in Greenwich, a Wednesday; eight hours east.
        let now = 1_798_007_160_000;
        assert_eq!(wall(now + 134 * 60_000, now, 28_800, false), "今天 16:40");
        assert_eq!(wall(now + 24 * 3_600_000, now, 28_800, false), "明天 14:26");
        assert_eq!(wall(now + 2 * 86_400_000, now, 28_800, false), "周五 14:26");
        assert_eq!(wall(now + 134 * 60_000, now, 28_800, true), "今天 下午 4:40");
        speaking("en", || {
            assert_eq!(left(134 * 60_000), "2h 14m");
            assert_eq!(wall(now + 2 * 86_400_000, now, 28_800, false), "Fri 14:26");
            // Noon and midnight are twelve, not nought.
            let hour = |h: u64| wall(now + (h * 60 - 26) * 60_000, now, 28_800, true);
            assert_eq!([hour(8), hour(10), hour(11), hour(22)], ["Today 10:00 PM", "Tomorrow 12:00 AM", "Tomorrow 1:00 AM", "Tomorrow 12:00 PM"]);
        });
    }

    #[test]
    fn almost_used_up_is_not_used_up() {
        assert_eq!((percent(99.7), percent(100.0), percent(41.6)), (99, 100, 42));
        assert_eq!(fresh(Span { used: 90.0, resets: Some(5) }, 6), Span { used: 0.0, resets: Some(5) });
        assert_eq!(fresh(Span { used: 90.0, resets: Some(7) }, 6).used, 90.0);
    }
}
