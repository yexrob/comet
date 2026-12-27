//! What runs in the background of a conversation: commands, and agents that
//! work for this one. A card tells how far each is; a tap shows all of it.

use std::{collections::HashSet, time::Duration};

use comet_core::chat::{Act, Beside, Side, Talk};
use nsh_base::{SheetEvent, sheet};
use nsh_core::prelude::*;

use crate::{
    chat, message,
    pane::Open,
    store::{self, network},
    ui::*,
    words::t,
};

/// How many are listed before the others are only counted.
const MOST: usize = 3;

/// Reads how far one is, again and again, while the owner lives.
fn followed(computer: String, one: Beside, every: u64) -> Signal<Option<Side>> {
    let side = signal(None);
    if one.file.is_some() {
        spawn(async move {
            loop {
                if let Some(host) = store::host(&computer) {
                    let one = one.clone();
                    if let Some(Ok(new)) = network(async move { host.beside(&one).await }).await
                        && side.with_untracked(|old| old.as_ref() != Some(&new))
                    {
                        side.set(Some(new));
                    }
                }
                timer(Duration::from_millis(every)).await;
            }
        });
    }
    side
}

pub fn card(open: &Open, all: &[Beside], now: Signal<u64>) -> impl IntoElement + use<> {
    let whole = signal(all.len() <= MOST);
    let more = all.len().saturating_sub(MOST);
    let (open, all) = (open.clone(), all.to_vec());
    let count = all.len();
    view()
        .rounded(px(20.0))
        .bg(WELL)
        .px(px(14.0))
        .pt(px(11.0))
        .pb(px(5.0))
        .child(
            text(move || t!("beside.running", n = count))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(INK2),
        )
        .child(dynamic(move || {
            let most = if whole.get() { all.len() } else { MOST };
            view().child(all.iter().rev().take(most).map(|one| line(&open, one, now)).collect::<Vec<_>>())
        }))
        .child(when(move || !whole.get(), move || {
            view()
                .min_h(px(44.0))
                .justify_center()
                .active(|s| s.opacity(0.5))
                .role(AccessibilityRole::Button)
                .on_press(move || whole.set(true))
                .child(text(move || t!("beside.others", n = more)).text_size(px(15.0)).text_color(BLUE))
        }))
}

fn line(open: &Open, one: &Beside, now: Signal<u64>) -> impl IntoElement + use<> {
    let since = one.since;
    // Another agent says what it does; a command its last line.
    let side = followed(open.computer.clone(), one.clone(), 3000);
    let step = computed(move || {
        side.with(|s| match s {
            Some(Side::Agent(talk)) => chat::headline(talk),
            Some(Side::Printed(text)) => text.lines().last().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()),
            None => None,
        })
    });
    let (to, this, what) = (open.side, one.clone(), one.what.clone());
    view()
        .flex_row()
        .items_center()
        .gap(px(11.0))
        .min_h(px(52.0))
        .role(AccessibilityRole::Button)
        .label(move || t!("beside.view", what = what))
        .active(|s| s.opacity(0.5))
        .on_press(move || to.set(Some(this.clone())))
        .child(icon(sign(one.act), 18.0, INK2))
        .child(
            view()
                .flex_1()
                .child(text(one.what.clone()).number_of_lines(1).text_size(px(15.0)))
                .child(dynamic(move || {
                    step.get().map(|l| text(l).mt(px(1.0)).number_of_lines(1).text_size(px(13.0)).text_color(INK2))
                })),
        )
        .child(
            text(move || since.map(|at| chat::span(at, now.get())).unwrap_or_default())
                .text_size(px(13.0))
                .text_color(INK2)
                .tabular_nums(),
        )
        .child(icon(NEXT, 13.0, INK3))
}

fn sign(act: Act) -> ImageAsset {
    match act {
        Act::Delegate => AGENT,
        act => chat::sign(act),
    }
}

pub fn sheet_of(current: Signal<Option<Open>>) -> impl IntoElement {
    let on = computed(move || current.with(|c| c.as_ref().is_some_and(|c| c.side.with(Option::is_some))));
    let close = move || {
        if let Some(open) = current.get_untracked() {
            open.side.set(None);
        }
    };
    sheet()
        .open(move || Some(on.get()))
        .on_open_change(move |e: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = e {
                close();
            }
        })
        .close_on_swipe(true)
        .backdrop_class("bg-black/30")
        .child(dynamic(move || {
            let open = on.get().then(|| current.get_untracked()).flatten()?;
            let one = open.side.get_untracked()?;
            Some(tall(inside(open, one, close)))
        }))
}

fn inside(open: Open, one: Beside, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    let side = followed(open.computer.clone(), one.clone(), 1000);
    let now = chat::ticking();
    let (talk, ids, since) = (open.talk, one.ids.clone(), one.since);
    let goes = computed(move || talk.with(|t| t.as_ref().is_some_and(|t| t.now.beside.iter().any(|b| b.ids == ids))));
    // How long it took stays when it ends.
    let took = stored(None::<u64>);
    let state = move || {
        let until = if goes.get() { now.get() } else { took.get().unwrap_or_else(|| now.get_untracked()) };
        took.with(|t| *t = Some(until));
        let time = since.map(|at| chat::span(at, until)).unwrap_or_default();
        t!(if goes.get() { "beside.goes" } else { "beside.ended" }, time = time)
    };
    let kept = one.file.is_some();
    let what = one.what.clone();
    stage()
        .overflow_hidden()
        .bg(PAGE)
        .child(match one.act {
            Act::Delegate => conversation(open, side, goes).into_element(),
            _ => printed(side).into_element(),
        })
        .child(when(move || side.with(Option::is_none), move || {
            view().absolute().inset_0().items_center().justify_center().child(if kept {
                comet(64.0, PAGE).into_element()
            } else {
                text(|| t!("beside.no_record")).text_size(px(16.0)).text_color(INK2).into_element()
            })
        }))
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(92.0))
                .items_center()
                .pt(px(16.0))
                .px(px(72.0))
                .bg_linear_to_b()
                .gradient_from(PAGE)
                .gradient_via(PAGE)
                .gradient_via_position(Percentage(0.75))
                .gradient_to(clear())
                .child(text(what).number_of_lines(1).text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD))
                .child(text(state).mt(px(2.0)).text_size(px(13.0)).text_color(INK2).tabular_nums())
                .child(round(CLOSE, "common.close", close).absolute().top(px(16.0)).right(px(16.0)).size(px(45.0))),
        )
}

/// Another agent's work, as its own conversation. It is only watched.
fn conversation(open: Open, side: Signal<Option<Side>>, goes: Memo<bool>) -> impl IntoElement {
    let talk = computed(move || {
        let goes = goes.get();
        side.with(|s| match s {
            Some(Side::Agent(talk)) if goes => Some(talk.clone()),
            Some(Side::Agent(talk)) => Some(Talk { mood: Default::default(), ..talk.clone() }),
            _ => None,
        })
    });
    let items = computed(move || talk.with(|t| t.as_ref().map(chat::settled).unwrap_or_default()));
    let made = computed(move || talk.with(|t| t.as_ref().map(|t| t.artifacts.clone()).unwrap_or_default()));
    let unfolded = signal(HashSet::new());
    let now = chat::ticking();
    let line = computed(move || talk.with(|t| t.as_ref().and_then(chat::headline)).unwrap_or_default());
    // A short one begins at the top, a long one shows its end.
    let long = computed(move || items.with(|i| i.len() > 5));
    dynamic(move || {
        let (open, whole) = (open.clone(), open.clone());
        let from = if long.get() { ListAlignment::Bottom } else { ListAlignment::Top };
        list(
            move || items.with(Vec::len),
            move |at| {
                let open = open.clone();
                let item = computed(move || items.with(|i| i.get(at.index()).cloned()));
                let ends = computed(move || items.with(|i| message::ending(i, at.index(), goes.get())));
                let own = open.clone();
                view()
                    .child(dynamic(move || item.get().map(|item| chat::body(&open, item, unfolded, made))))
                    .child(dynamic(move || ends.get().map(|said| message::deeds(&own, said, false))))
            },
        )
        .keys(move || items.with(|i| i.iter().map(|i| i.id).collect::<Vec<_>>()))
        .header(view().h(px(100.0)))
        .footer(view().px(px(18.0)).pt(px(4.0)).pb(px(safe_area().bottom.0 + 28.0)).child(when(
            move || goes.get() && side.with(Option::is_some),
            move || chat::at_work(&whole, talk, line, now, unfolded),
        )))
        .alignment(from)
        .estimated_item_size(px(90.0))
        .row_gap(px(20.0))
        .flex_1()
    })
}

/// The end of what a command printed, the last line in sight.
fn printed(side: Signal<Option<Side>>) -> impl IntoElement {
    let lines = computed(move || {
        side.with(|s| match s {
            Some(Side::Printed(text)) if text.is_empty() => vec![t!("beside.no_output")],
            Some(Side::Printed(text)) => text.lines().map(str::to_owned).collect(),
            _ => Vec::new(),
        })
    });
    let long = computed(move || lines.with(|l| l.len() > 24));
    dynamic(move || {
        let from = if long.get() { ListAlignment::Bottom } else { ListAlignment::Top };
        list(
            move || lines.with(Vec::len),
            move |at| {
                let line = computed(move || lines.with(|l| l.get(at.index()).cloned().unwrap_or_default()));
                view().px(px(18.0)).child(dynamic(move || chat::mono(&line.get(), 12, INK)))
            },
        )
        .header(view().h(px(100.0)))
        .footer(view().h(px(safe_area().bottom.0 + 28.0)))
        .alignment(from)
        .estimated_item_size(px(20.0))
        .flex_1()
    })
}
