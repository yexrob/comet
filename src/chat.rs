//! An agent's conversation.

use std::{collections::HashSet, rc::Rc, sync::Arc};

use comet_core::{
    artifact::{Artifact, Place},
    host::Phase,
    chat::{Act, ask::Ask, form::Pick, Body, Item, Mood, Outcome, Pic, Question, Step, Talk},
};
use comet_term::{Key, Mods};
use nsh_base::{MenuButtonItem, TextViewClasses, TextViewLinkPressEvent, input, menu_button, text_view};
use nsh_core::{
    GlassEffect,
    element::{AdaptiveColor, Composition, ScrollEvent, Selection, ViewableItems},
    geometry::DevicePixels,
    picker::{FilePickRequest, PickRequest, PickedFile},
    prelude::*,
};

use crate::{
    artifact, beside, calls,
    carry::{Carry, LARGEST, MOST, READ},
    how, photo,
    pane::{self, Open},
    store,
    ui::*,
};

pub fn chat(open: Open) -> impl IntoElement {
    let talk = open.talk;
    let unfolded = open.room.unfolded;
    let place = open.room.place;
    // What runs now stands at the end, with its time, and not twice.
    let waits = open.room.waits;
    let items = computed(move || {
        let mut items = talk.with(|t| t.as_ref().map(settled).unwrap_or_default());
        items.extend(talk.with(|t| t.as_ref().map(|t| waits.with(|w| unread(t, w))).unwrap_or_default()));
        items
    });
    let wants = computed(move || talk.with(|t| t.as_ref().is_some_and(|t| pending(t).is_some())));
    let screen_asks = open.ask;
    // A question of its own may look like one for leave.
    let asks = computed(move || if wants.get() { None } else { screen_asks.get() });
    let artifacts = computed(move || talk.with(|t| t.as_ref().map(|t| t.artifacts.clone()).unwrap_or_default()));
    let mood = computed(move || talk.with(|t| t.as_ref().map(|t| t.mood).unwrap_or_default()));
    let cut = computed(move || talk.with(|t| t.as_ref().is_some_and(|t| t.cut)));
    let list_ref = element_ref();
    let far = signal(false);
    let whole = open.clone();
    let rows = {
        let whole = whole.clone();
        list(
            move || items.with(Vec::len),
            move |at| {
                let whole = whole.clone();
                let item = computed(move || items.with(|i| i.get(at.index()).cloned()));
                dynamic(move || item.get().map(|item| column(body(&whole, item, unfolded, artifacts))))
            },
        )
    };
    let answering = open.clone();
    let top = stored(0_usize);
    // Where it was when it was left, which is not always the end.
    let left_at = place.get().and_then(|id| items.with_untracked(|i| i.iter().position(|i| i.id == id)));
    let rows = match left_at {
        Some(at) => rows.initial_scroll_index(at),
        None => rows,
    };
    if let Some(at) = left_at {
        // Its top belongs under the title, not behind it.
        let list = list_ref.clone();
        spawn(async move {
            match at {
                0 => list.scroll_to_offset(px(0.0), false),
                _ => list.scroll_to_index(at as u32, percentage(0.0), px(top_edge() + BAR + 8.0), false),
            }
        });
    }
    let rows = rows
        .on_viewable_items_change(move |e: &ViewableItems| {
            if let Some((first, _)) = e.viewable {
                top.with(|t| *t = first);
                if place.get().is_some() {
                    let id = items.with_untracked(|i| i.get(first).map(|i| i.id));
                    place.with(|p| *p = id);
                }
            }
        })
        .keys(move || items.with(|i| i.iter().map(|i| i.id).collect::<Vec<_>>()))
        .header({
            view().pt(|| px(top_edge() + BAR + 18.0)).pb(px(4.0)).child(when(
                move || cut.get(),
                || text("更早的内容在终端里").text_center().text_size(px(13.0)).text_color(INK3),
            ))
        })
        .footer({
            {
                view()
                    .pb(|| px(safe_area().bottom.0 + 38.0 + 72.0 + TOOLS))
                    .gap_3()
                    .child(column(doing(&whole)))
                    .child(dynamic(move || match mood.get() {
                        Mood::Waiting if asks.with(Option::is_none) && !wants.get() => Some(column(note("在等你回答，切到终端选择", BLUE))),
                        _ => None,
                    }))
                    .child(dynamic(move || {
                        let answering = answering.clone();
                        asks.get().map(move |ask| column(asked_card(ask, answering)))
                    }))
            }
        })
        .alignment(ListAlignment::Bottom)
        .estimated_item_size(px(90.0))
        .row_gap(px(20.0))
        .keyboard_dismiss_mode(KeyboardDismissMode::Interactive)
        .element_ref(&list_ref)
        .on_scroll(move |e: &ScrollEvent| {
            let left = e.content_size.height.0 - e.offset.y.0 - e.size.height.0;
            let away = left > 160.0;
            let id = away.then(|| items.with_untracked(|i| i.get(top.get()).map(|i| i.id))).flatten();
            place.with(|p| *p = id);
            if far.get_untracked() != away {
                far.set(away);
            }
        })
        .flex_1();
    let carry = {
        let computer = open.computer.clone();
        Carry {
            draft: open.room.draft,
            sent: Some(open.room.sent),
            going: open.room.going,
            computer: Rc::new(move || Some(computer.clone())),
            after: Rc::new(|| {}),
        }
    };
    let who = open.clone();
    let hint = computed(move || match asks.with(Option::is_some) {
        _ if wants.get() => {
            let asked = talk.with(|t| t.as_ref().and_then(pending).map(|(id, q)| (id, q.to_vec())));
            match asked {
                Some((id, questions)) if questions.len() > 1 => {
                    let at = aimed(&picked(&who, id, questions.len()));
                    let q = &questions[at];
                    format!("自己回答：{}", if q.header.is_empty() { &q.text } else { &q.header })
                }
                _ => "或者写下自己的回答".to_owned(),
            }
        }
        true => "拒绝，并说明怎么改".to_owned(),
        false => format!("发给 {}", pane::agent_of(&who)),
    });
    let halted = open.clone();
    let ways = how::Ways::new(&whole, mood);
    // Answers are no messages: nothing is offered for them.
    let offers = calls::Offers::new(&whole, &ways, computed(move || wants.get() || asks.with(Option::is_some)), mood);
    let linked = open.clone();
    // Whether it can go now; else it stays where it was written.
    let can = Arc::new(move |has_files: bool| {
        if linked.input.with_untracked(Option::is_none) {
            store::notice("还没连上，稍后再试");
            return false;
        }
        if has_files && wants.get_untracked() {
            store::notice("回答里不能带图片和文件，先去掉再发");
            return false;
        }
        true
    });
    let send = Arc::new(move |pictures: Vec<String>, line: String| {
        // An agent that asks reads keys: Esc says no, then it takes words.
        if wants.get_untracked() {
            if !line.trim().is_empty() {
                write_own(&open, &line);
            }
        } else if asks.with_untracked(Option::is_some) {
            open.reply(false);
            let open = open.clone();
            store::owned(async move {
                timer(std::time::Duration::from_millis(350)).await;
                open.say_with(&pictures, &line);
            });
        } else {
            let busy = mood.get_untracked() == Mood::Working;
            match Glyph::of(Some(&untracked(|| pane::agent_of(&open)))) {
                Glyph::Codex if busy && !line.starts_with('/') => {
                    let said = line.trim().to_owned();
                    let before = open.talk.with_untracked(|t| t.as_ref().map_or(0, |t| times_said(t, &said)));
                    open.room.waits.update(|w| w.push((said, pictures.clone(), before)));
                }
                _ => open.room.waits.update(Vec::clear),
            }
            open.say_with(&pictures, &line);
            if busy && Glyph::of(Some(&untracked(|| pane::agent_of(&open)))) == Glyph::Claude {
                open.steer();
            }
        }
    });
    let works = computed(move || mood.get() == Mood::Working);
    let stop = move || match halted.input.with_untracked(Option::is_some) {
        true => halted.key(Key::Escape, Mods::empty()),
        false => store::notice("还没连上，稍后再试"),
    };
    let shown = animated_value(0.0);
    effect(move || {
        shown.spring(if far.get() { 1.0 } else { 0.0 }, spring(0.36, 0.8));
    });
    let last = list_ref.clone();
    let (shown_ways, fold) = (ways.shown, ways.clone());
    // The line to type in floats over the conversation, which fades out
    // under it.
    view().flex_1().pb_keyboard().child(
        view().flex_1().child(rows)
        // A press beside it folds it up.
        .child(when(move || shown_ways.get(), {
            let ways = fold.clone();
            move || {
                let ways = ways.clone();
                view().absolute().inset_0().role(AccessibilityRole::Button).label("收起运行方式").on_press(move || ways.turn(false))
            }
        }))
        .child(
            view()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .pointer_events(PointerEvents::BoxNone)
                .bg_linear_to_t()
                .gradient_from(PAGE)
                .gradient_via(PAGE)
                .gradient_via_position(Percentage(0.3))
                .gradient_to(clear())
                .pt(px(16.0))
                .child(column(composer(hint, carry, can, send, works, stop, ways, offers))),
        )

        .child(
            view()
                .absolute()
                .right(px(14.0))
                .bottom(move || px(if keyboard_height() > px(0.0) { 66.0 + TOOLS } else { safe_area().bottom.0 + 96.0 + TOOLS }))
                .bind_opacity(&shown)
                .bind_scale(&shown.interpolate(&[0.0, 1.0], &[0.6, 1.0]))
                .pointer_events(move || if far.get() { PointerEvents::Auto } else { PointerEvents::None })
                .size(px(44.0))
                .rounded(px(22.0))
                .items_center()
                .justify_center()
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular.interactive())
                .role(AccessibilityRole::Button)
                .label("回到最新")
                .on_press(move || last.scroll_to_end(true))
                .child(icon(DOWN, 18.0, INK)),
        ),
    )
}

/// While a conversation is read for the first time.
pub fn loading(open: Open) -> impl IntoElement {
    let light = animated_value(0.0);
    let long = signal(false);
    spawn(async move {
        // Most are there before one could read this.
        timer(std::time::Duration::from_millis(220)).await;
        light.timing(1.0, 220.0, Easing::EaseOut);
        timer(std::time::Duration::from_secs(8)).await;
        long.set(true);
    });
    let computer = open.computer.clone();
    let line = move || match () {
        () if store::live(&computer).is_none_or(|l| l.state.phase != Phase::Online) => "正在连接电脑…",
        () if long.get() => "对话比较长，还在读取…",
        () => "正在读取对话…",
    };
    view().absolute().inset_0().bg(PAGE).items_center().justify_center().gap(px(16.0)).bind_opacity(&light)
        .child(comet(76.0, PAGE))
        .child(text(line).text_size(px(16.0)).text_color(INK2))
        .child(
            view()
                .mt(px(10.0))
                .h(px(46.0))
                .px(px(22.0))
                .rounded(px(23.0))
                .items_center()
                .justify_center()
                .backdrop_blur(px(20.0))
                .glass_effect(GlassEffect::Regular.interactive())
                .role(AccessibilityRole::Button)
                .on_press(move || {
                    buzz();
                    store::prefer_terminal(&open.at, true);
                    open.room.stop();
                })
                .child(text("取消，看终端").text_size(px(16.0)).font_weight(FontWeight::MEDIUM)),
        )
}

/// What the row under the line one types in adds to its height.
const TOOLS: f32 = 42.0;

fn composer(
    hint: Memo<String>,
    carry: Carry,
    can: Arc<dyn Fn(bool) -> bool>,
    send: Arc<dyn Fn(Vec<String>, String)>,
    works: Memo<bool>,
    stop: impl Fn() + 'static,
    // How the agent works.
    ways: how::Ways,
    offers: calls::Offers,
) -> impl IntoElement {
    let (draft, going, sent) = (carry.draft, carry.going, carry.sent.expect("a conversation has a place for files"));
    // A second Esc means something else to some agents, so there is one.
    let stopping = signal(false);
    let halt = Rc::new(move || {
        if stopping.get_untracked() {
            return;
        }
        buzz();
        stopping.set(true);
        stop();
        spawn(async move {
            for _ in 0..50 {
                timer(std::time::Duration::from_millis(100)).await;
                if !works.get_untracked() {
                    break;
                }
            }
            stopping.set(false);
        });
    });
    let (busy, before, starts) = (ways.clone(), offers.clone(), offers.clone());
    let go = move || {
        let line = before.proper(&draft.get_untracked());
        // Its words would be taken for a choice.
        if busy.is_busy() {
            return store::notice("先选完，或者收起再发");
        }
        // The message would go without them.
        if let Some(late) = going.with_untracked(|all| all.first().cloned()) {
            return store::notice(if late.failed { "有一个没传上去，点它重传，或去掉再发" } else { "还在传，传完再发" });
        }
        busy.turn(false);
        if sent.with_untracked(Vec::is_empty) && before.stops(&line) {
            return;
        }
        let pictures: Vec<String> = sent.with_untracked(|all| all.iter().map(|s| s.path.clone()).collect());
        if (!line.trim().is_empty() || !pictures.is_empty()) && can(!pictures.is_empty()) {
            draft.set(String::new());
            sent.set(Vec::new());
            send(pictures, line);
        }
    };
    let pressed = go.clone();
    let empty = move || draft.with(|d| d.trim().is_empty()) && sent.with(Vec::is_empty) && going.with(Vec::is_empty);
    let words = view().flex_row().child(
            input()
                .value(move || draft.get())
                .element_ref(&offers.field)
                .on_change({
                    let offers = offers.clone();
                    move |text: &str| offers.typed(text)
                })
                .on_selection_change({
                    let offers = offers.clone();
                    move |at: &Selection| offers.moved(at)
                })
                .on_composition_change({
                    let offers = offers.clone();
                    move |c: &Composition| offers.composes(c)
                })
                // A picture goes along; words go in as ever.
                .paste_behavior(PasteBehavior::Report)
                .paste_max_size(READ)
                .on_paste({
                    let (carry, field) = (carry.clone(), offers.field.clone());
                    move |pasted: &PasteEvent| carry.paste(&field, pasted)
                })
                .on_submit({
                    let offers = offers.clone();
                    move |_: &str| if !offers.enter() { go() }
                })
                .multiline(true)
                .submit_behavior(SubmitBehavior::Submit)
                .return_key_type(ReturnKeyType::Send)
                .auto_capitalize(AutoCapitalize::None)
                .placeholder(move || hint.get())
                .placeholder_color(quiet_ink)
                .label("发消息")
                .flex_1()
                // A line of Chinese is higher than the system's font says, and
                // would sit low: its box is made as high, from the top.
                .self_start()
                .line_height(px(24.0))
                .max_h(px(134.0))
                .px(px(18.0))
                .pt(px(OVER))
                .pb(px(UNDER - 6.0))
                .text_size(px(17.0))
                .text_color(INK),
        );
    // Half a finger apart: one of them stops the agent.
    let button = || view().w(px(44.0)).h(px(44.0)).items_center().justify_center();
    let row = view()
        .flex_row()
        .items_center()
        .h(px(48.0))
        .pl(px(3.0))
        .pr(px(3.0))
        .child(attach(carry.clone(), 44.0, false, Some(Rc::new(move |sign| starts.begin(sign)))))
        .child(how::row(&ways, Rc::new(move || works.get() && !empty())))
        .child(view().w(px(4.0)))
        .child(when(move || works.get(), move || {
            let halt = halt.clone();
            button()
                .role(AccessibilityRole::Button)
                .label("停止")
                .on_press(move || halt())
                .child(
                    view()
                        .size(px(36.0))
                        .rounded(px(18.0))
                        .items_center()
                        .justify_center()
                        .bg(INK)
                        .opacity(move || if stopping.get() { 0.4_f32 } else { 1.0 })
                        .child(image(STOP).size(px(16.0)).tint_color(PAGE)),
                )
        }))
        // With nothing to send, stopping is all there is to do.
        .child(when(move || !works.get() || !empty(), move || {
            button().role(AccessibilityRole::Button).label("发送").on_press(pressed.clone()).child(
                view()
                    .size(px(36.0))
                    .rounded(px(18.0))
                    .items_center()
                    .justify_center()
                    .bg(move || if empty() { FIELD } else { BLUE })
                    // Not until all are there.
                    .opacity(move || if going.with(Vec::is_empty) { 1.0_f32 } else { 0.4 })
                    .child(image(SEND).size(px(18.0)).tint_color(move || if empty() { INK2 } else { WHITE })),
            )
        }));
    let slab = view()
        .element_ref(&ways.frame)
        .flex_1()
        .rounded(px(25.0))
        .overflow_hidden()
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular)
        .child(how::panel(&ways))
        .child(calls::panel(&offers))
        .child(photo::waiting(&carry))
        .child(words)
        .child(row);
    view()
        .flex_row()
        .mx(px(12.0))
        .mt(px(6.0))
        // Over the row of panes, or over the keyboard.
        .mb(move || px(if keyboard_height() > px(0.0) { 8.0 } else { (safe_area().bottom.0 + 38.0).max(50.0) }))
        .child(slab)
}

/// Adds what is picked to a message.
pub fn attach(
    carry: Carry,
    size: f32,
    // On glass of its own.
    alone: bool,
    // Where names are offered: begins one.
    begin: Option<Rc<dyn Fn(char)>>,
) -> impl IntoElement {
    let draft = carry.draft;
    let is_sending = {
        let carry = carry.clone();
        computed(move || carry.is_going())
    };
    menu_button()
        .items(vec![
            MenuButtonItem::new("photo", "照片").icon("photo"),
            MenuButtonItem::new("file", "文件").icon("doc"),
            MenuButtonItem::section("", match begin {
                Some(_) => vec![MenuButtonItem::new("slash", "斜杠命令").icon("command"), MenuButtonItem::new("name", "提到文件").icon("at")],
                None => vec![MenuButtonItem::new("slash", "斜杠命令").icon("command")],
            }),
        ])
        .accessibility_label("添加")
        .on_select(move |what: &SharedString| match &**what {
            #[cfg(debug_assertions)]
            "photo" | "file" if std::env::var_os("COMET_DEMO_PICK").is_some() => {
                let picked = pretended(&**what == "photo");
                carry.put(std::future::ready(picked));
            }
            "photo" => {
                let mut ask = PickRequest::new(true, MOST as u32);
                // More than any agent looks at.
                ask.max_dimension = Some(DevicePixels(2048));
                carry.put(pick_images(ask));
            }
            "file" => carry.put(pick_files(FilePickRequest::new(true, MOST as u32).max_size(LARGEST))),
            what => match &begin {
                Some(begin) => begin(if what == "name" { '@' } else { '/' }),
                None => draft.set("/".into()),
            },
        })
        .child(
            view()
                .size(px(size))
                .rounded(px(size / 2.0))
                .items_center()
                .justify_center()
                .hit_slop(EdgeInsets::all(px((46.0 - size).max(0.0) / 2.0)))
                .when(alone, |v| v.backdrop_blur(px(20.0)).glass_effect(GlassEffect::Regular.interactive()))
                .child(dynamic(move || match is_sending.get() {
                    true => busy().into_element(),
                    false => icon(PLUS, 20.0, INK).into_element(),
                })),
        )
}

/// What the agent waits for, as part of the conversation.
/// What a test picks: the pictures of a folder, or a file that is none. The
/// system's own panel is not for tests.
#[cfg(debug_assertions)]
fn pretended(pictures: bool) -> Vec<PickedFile> {
    let folder = std::env::var("COMET_DEMO_PICK").unwrap_or_default();
    let read = |name: &str| std::fs::read(format!("{folder}/{name}")).unwrap_or_default();
    match pictures {
        true => ["before.png", "after.png"].map(|n| PickedFile::new(n, "image/png", read(n).into())).to_vec(),
        false => vec![PickedFile::new("报价单.pdf", "application/pdf", read("chart.png").into())],
    }
}

fn asked_card(ask: Ask, open: Open) -> impl IntoElement {
    let who = pane::agent_of(&open);
    let line = pane::title_of(&ask, &who);
    let (yes, no) = (open.clone(), open);
    view().mx(px(18.0)).rounded(px(26.0)).bg(WELL).p(px(16.0)).child(pane::asked(line, ask.what)).child(
        view()
            .flex_row()
            .gap(px(8.0))
            .child(
                pane::answer("拒绝", false, move || {
                    buzz();
                    no.reply(false);
                })
                .flex_1(),
            )
            .child(
                pane::answer("允许一次", true, move || {
                    buzz();
                    yes.reply(true);
                })
                .flex_1(),
            ),
    )
}

/// The steps that run now: those since the person's last words, while the
/// agent works.
fn running(talk: &Talk) -> Vec<&Step> {
    if talk.mood != Mood::Working {
        return Vec::new();
    }
    let since = talk.items.iter().rev().take_while(|i| !matches!(i.body, Body::User { queued: false, .. }));
    let mut steps: Vec<&Step> = since
        .filter_map(|i| match &i.body {
            Body::Work(steps) => Some(steps.iter().rev().filter(|s| s.outcome == Outcome::Running)),
            _ => None,
        })
        .flatten()
        .collect();
    steps.reverse();
    steps
}

/// The run of steps the agent is in: nothing was said since. It is one with
/// the line that tells what goes on.
fn current(talk: &Talk) -> Option<(u64, &[Step])> {
    let last = talk.items.iter().rev().find(|i| !matches!(i.body, Body::User { queued: true, .. }))?;
    match &last.body {
        Body::Work(steps) if talk.mood == Mood::Working => Some((last.id, steps)),
        _ => None,
    }
}

/// The conversation without the steps that run now.
pub fn settled(talk: &Talk) -> Vec<Arc<Item>> {
    let current = current(talk).map(|(id, _)| id);
    if current.is_none() && running(talk).is_empty() {
        return talk.items.clone();
    }
    let turn = talk.items.iter().rposition(|i| matches!(i.body, Body::User { queued: false, .. })).unwrap_or(0);
    let done = |(at, item): (usize, &Arc<Item>)| {
        if Some(item.id) == current {
            return None;
        }
        let Body::Work(steps) = &item.body else { return Some(item.clone()) };
        if at < turn || steps.iter().all(|s| s.outcome != Outcome::Running) {
            return Some(item.clone());
        }
        let left: Vec<Step> = steps.iter().filter(|s| s.outcome != Outcome::Running).cloned().collect();
        (!left.is_empty()).then(|| Arc::new(Item { body: Body::Work(left), ..(**item).clone() }))
    };
    talk.items.iter().enumerate().filter_map(done).collect()
}

fn times_said(talk: &Talk, said: &str) -> usize {
    talk.items.iter().filter(|i| matches!(&i.body, Body::User { text, queued: false, .. } if text.trim() == said)).count()
}

/// What its record does not have yet, while it works.
fn unread(talk: &Talk, waits: &[(String, Vec<String>, usize)]) -> Vec<Arc<Item>> {
    if talk.mood != Mood::Working {
        return Vec::new();
    }
    let left = waits.iter().enumerate().filter(|(_, (said, _, before))| times_said(talk, said) <= *before);
    left.map(|(n, (said, pictures, _))| {
        let images = pictures.iter().map(|p| Pic::File(p.clone())).collect();
        Arc::new(Item { id: u64::MAX - 1 - n as u64, body: Body::User { text: said.clone(), images, queued: true } })
    })
    .collect()
}

/// What the agent does at this moment, in a line.
pub fn headline(talk: &Talk) -> Option<String> {
    if talk.mood != Mood::Working {
        return None;
    }
    let steps = running(talk);
    Some(match steps.as_slice() {
        [] => "正在思考".to_owned(),
        [one] => describe(one),
        [.., last] => format!("{}，同时还有 {} 项", describe(last), steps.len() - 1),
    })
}

/// How long something has gone on.
pub fn span(since: u64, now: u64) -> String {
    let all = now.saturating_sub(since) / 1000;
    match (all / 3600, all / 60 % 60, all % 60) {
        (0, 0, s) => format!("{s} 秒"),
        (0, m, s) => format!("{m} 分 {s} 秒"),
        (h, m, _) => format!("{h} 小时 {m} 分"),
    }
}

/// How long this step has taken.
fn lasts(talk: &Talk, now: u64) -> Option<String> {
    running(talk).last().map_or(talk.now.last, |s| s.since).map(|at| span(at, now))
}

/// The whole turn: how long, and how many steps.
fn turn(talk: &Talk, now: u64) -> String {
    let since = talk.items.iter().rev().take_while(|i| !matches!(i.body, Body::User { queued: false, .. }));
    let count: usize = since.map(|i| if let Body::Work(steps) = &i.body { steps.len() } else { 0 }).sum();
    let mut parts = Vec::new();
    parts.extend(talk.now.turn.map(|at| format!("本轮 {}", span(at, now))));
    if count > 0 {
        let shown = current(talk).map_or(0, |(_, steps)| steps.len());
        parts.push(match shown {
            n if n > 0 && n < count => format!("共 {count} 步，这是最近 {n} 步"),
            _ => format!("共 {count} 步"),
        });
    }
    parts.join(" · ")
}

fn clock() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_millis() as u64)
}

/// What goes on: the step that runs, for how long, and what runs beside it.
fn doing(open: &Open) -> impl IntoElement + use<> {
    let (talk, open) = (open.talk, open.clone());
    let works = computed(move || talk.with(|t| t.as_ref().is_some_and(|t| t.mood == Mood::Working)));
    let beside = computed(move || talk.with(|t| t.as_ref().map(|t| t.now.beside.clone()).unwrap_or_default()));
    let some = computed(move || works.get() || beside.with(|b| !b.is_empty()));
    when(move || some.get(), move || {
        let now = ticking();
        let (open, whole) = (open.clone(), open.clone());
        view()
            .px(px(18.0))
            .gap(px(14.0))
            .child(when(move || works.get(), move || {
                at_work(&whole, computed(move || talk.get()), now, whole.room.unfolded)
            }))
            .child(dynamic(move || {
                let all = beside.get();
                (!all.is_empty()).then(|| beside::card(&open, &all, now))
            }))
    })
}

/// The time, every second, for as long as the owner lives.
pub fn ticking() -> Signal<u64> {
    let now = signal(clock());
    spawn(async move {
        loop {
            timer(std::time::Duration::from_secs(1)).await;
            now.set(clock());
        }
    });
    now
}

/// The step that runs and for how long, in one line. A tap unfolds the turn:
/// how long it takes and each step since the agent last spoke.
pub fn at_work(
    open: &Open,
    talk: Memo<Option<Talk>>,
    now: Signal<u64>,
    unfolded: Signal<HashSet<u64>>,
) -> impl IntoElement + use<> {
    let open = open.clone();
    let line = computed(move || talk.with(|t| t.as_ref().and_then(headline)).unwrap_or_default());
    // Open for the whole turn, which starts with what the person said.
    let begun = |t: &Talk| t.items.iter().rev().find(|i| matches!(i.body, Body::User { queued: false, .. })).map(|i| i.id);
    let id = computed(move || talk.with(|t| t.as_ref().and_then(begun)).unwrap_or(u64::MAX));
    let shown = computed(move || unfolded.with(|u| u.contains(&id.get())));
    let steps = computed(move || {
        let steps = || talk.with(|t| t.as_ref().and_then(|t| current(t).map(|(_, s)| s.to_vec())));
        shown.get().then(steps).flatten().unwrap_or_default()
    });
    let row = view()
        .flex_row()
        .items_center()
        // As high as a finger wants it, and no more room than its words.
        .h(px(44.0))
        .my(px(-6.0))
        .gap(px(8.0))
        .role(AccessibilityRole::Button)
        .label(move || format!("{}，{}", line.get(), if shown.get() { "收起" } else { "展开这一轮" }))
        .active(|s| s.opacity(0.5))
        .on_press(move || {
            let id = id.get_untracked();
            unfolded.update(|u| {
                if !u.remove(&id) {
                    u.insert(id);
                }
            });
        })
        .child(comet(22.0, PAGE))
        .child(shimmer(move || line.get()).flex_shrink(1.0))
        .child(
            text(move || talk.with(|t| t.as_ref().and_then(|t| lasts(t, now.get()))).unwrap_or_default())
                .number_of_lines(1)
                .flex_shrink(0.0)
                .text_size(px(14.0))
                .text_color(INK2)
                .tabular_nums(),
        )
        .child(view().flex_1())
        .child(dynamic(move || icon(if shown.get() { DOWN } else { NEXT }, 14.0, INK3)));
    view().child(row).child(when(move || shown.get(), move || {
        let open = open.clone();
        view()
            .gap(px(8.0))
            .pt(px(4.0))
            .child(
                text(move || talk.with(|t| t.as_ref().map(|t| turn(t, now.get())).unwrap_or_default()))
                    .text_size(px(13.5))
                    .line_height(px(19.0))
                    .text_color(INK2)
                    .tabular_nums(),
            )
            .child(dynamic(move || {
                let steps = steps.get();
                let all = || steps.iter().map(|step| detail(&open, step)).collect::<Vec<_>>();
                (!steps.is_empty()).then(|| view().rounded(px(20.0)).bg(WELL).py(px(8.0)).child(all()))
            }))
    }))
}

pub fn sign(act: Act) -> ImageAsset {
    match act {
        Act::Read => EYE,
        Act::Search => SEARCH,
        Act::Edit => PEN,
        Act::Create => EDIT,
        Act::Run => TERMINAL,
        Act::Web => GLOBE,
        _ => CODE,
    }
}

fn note(line: &'static str, color: nsh_core::element::AdaptiveColor) -> impl IntoElement {
    text(line).px(px(18.0)).text_size(px(15.0)).text_color(color)
}

/// Under words that the agent has not read yet.
fn waiting(open: &Open, id: u64) -> impl IntoElement + use<> {
    let glyph = Glyph::of(Some(&pane::agent_of(open)));
    let word = match glyph {
        Glyph::Claude => Some("立即送达"),
        // It has no way to go on with a command and listen.
        Glyph::Codex => Some("打断并送达"),
        _ => None,
    };
    // One key sends all that waits for Codex.
    let waits = open.room.waits;
    let is_last = computed(move || glyph != Glyph::Codex || waits.with(Vec::len) as u64 == u64::MAX - id);
    let open = open.clone();
    // A second Esc would stop what the first one began.
    let pressed = signal(false);
    let press = move || {
        if pressed.get_untracked() {
            return;
        }
        if open.input.with_untracked(Option::is_none) {
            return store::notice("还没连上，稍后再试");
        }
        buzz();
        pressed.set(true);
        if glyph == Glyph::Claude { open.steer() } else { open.key(Key::Escape, Mods::empty()) }
        spawn(async move {
            timer(std::time::Duration::from_secs(5)).await;
            pressed.set(false);
        });
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(text(if glyph == Glyph::Codex { "这一步做完就读" } else { "还没读到" }).text_size(px(13.0)).text_color(INK2))
        .child(when(move || is_last.get() && word.is_some(), move || {
            let (word, press) = (word.unwrap_or_default(), press.clone());
            view()
                .opacity(move || if pressed.get() { 0.4_f32 } else { 1.0 })
                .hit_slop(EdgeInsets::all(px(12.0)))
                .active(|s| s.opacity(0.5))
                .role(AccessibilityRole::Button)
                .label(word)
                .on_press(press)
                .child(text(word).text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(TINTED))
        }))
}

pub fn body(open: &Open, item: Arc<Item>, unfolded: Signal<HashSet<u64>>, made: Memo<Vec<Artifact>>) -> AnyElement {
    match &item.body {
        Body::User { text: said, images, queued } => {
            view()
                .items_end()
                .pl(px(70.0))
                .pr(px(18.0))
                .gap(px(6.0))
                .child((!images.is_empty()).then(|| photo::photos(open, images, true)))
                .child((!said.is_empty()).then(|| {
                    view()
                        .bg(MINE)
                        .rounded(px(22.0))
                        .px(px(16.0))
                        .py(px(11.0))
                        .child(text(said.clone()).text_size(px(16.0)).line_height(px(23.0)).select_text())
                }))
                .child(queued.then(|| waiting(open, item.id)))
                .into_element()
        }
        Body::Say(said) => {
            let (said, pictures) = pictured(said, &made.get());
            let shown = (!pictures.is_empty()).then(|| photo::photos(open, &pictures, false));
            let open = open.clone();
            let words = text_view()
                .markdown(linked(&said, &made.get()))
                .selectable(true)
                .classes(TextViewClasses {
                    link: Some("text-[#0A5CFF] dark:text-[#4C94FF]".into()),
                    ..TextViewClasses::default()
                })
                .on_link_press(move |e: &TextViewLinkPressEvent| {
                    let known = made.with_untracked(|all| {
                        let name = e.url.strip_prefix(MADE).unwrap_or(&e.url);
                        all.iter().rev().find(|a| is_named(a, name.trim_start_matches("./"))).cloned()
                    });
                    if let Some(artifact) = known.or_else(|| Artifact::parse(&e.url, "")) {
                        artifact::show(&open, artifact);
                    }
                })
                .px(px(18.0))
                .text_size(px(16.5))
                .line_height(px(25.5))
                .text_color(INK);
            view().gap(px(10.0)).child(words).child(shown.map(|s| view().px(px(18.0)).child(s))).into_element()
        }
        Body::Work(steps) => work(open, item.id, steps.clone(), unfolded).into_element(),
        Body::Question { questions, answers } => question(open, item.id, questions, answers.as_deref()),
        // What a program says is no speech, and may be long.
        Body::Told(said) => view()
            .mx(px(18.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(16.0))
            .bg(WELL)
            .child(text(said.clone()).number_of_lines(24).select_text().text_size(px(14.5)).line_height(px(21.0)).text_color(INK2))
            .into_element(),
        Body::Compacted => note("较早的对话已压缩", INK3).into_element(),
        Body::Interrupted => note("已中断", INK3).into_element(),
    }
}

/// Marks a link to something the agent made.
const MADE: &str = "comet-made:";

fn is_named(artifact: &Artifact, name: &str) -> bool {
    match &artifact.place {
        Place::File(path) => path == name || path.strip_suffix(name).is_some_and(|rest| rest.ends_with('/')),
        _ => false,
    }
}

/// Takes the pictures on the computer that an answer shows, `![…](a.png)`,
/// out of its words. The words around them stay.
fn pictured(said: &str, made: &[Artifact]) -> (String, Vec<Pic>) {
    let (mut out, mut pics) = (String::with_capacity(said.len()), Vec::new());
    let mut fenced = false;
    for line in said.split_inclusive('\n') {
        fenced ^= line.trim_start().starts_with("```");
        let mut rest = line;
        while let Some(at) = rest.find("![").filter(|_| !fenced) {
            let end = rest[at..].find("](").and_then(|m| Some((at + m + 2, at + m + rest[at + m..].find(')')?)));
            let Some((from, to)) = end else { break };
            let name = rest[from..to].trim_start_matches("file://").trim_start_matches("./");
            let known = made.iter().rev().find(|a| is_named(a, name)).and_then(|a| match &a.place {
                Place::File(path) => Some(path.clone()),
                _ => None,
            });
            match known.or_else(|| name.starts_with('/').then(|| name.to_owned())) {
                Some(path) => {
                    out.push_str(&rest[..at]);
                    pics.push(Pic::File(path));
                }
                None => out.push_str(&rest[..=to]),
            }
            rest = &rest[to + 1..];
        }
        out.push_str(rest);
    }
    (out, pics)
}

/// Makes `code` that names something the agent made a link to it.
fn linked(said: &str, made: &[Artifact]) -> String {
    let mut out = String::with_capacity(said.len());
    let mut fenced = false;
    for line in said.split_inclusive('\n') {
        let fence = line.trim_start().starts_with("```");
        fenced ^= fence;
        // An odd number of marks is not plain code; a link has its own.
        if fenced || fence || line.matches('`').count() % 2 == 1 || line.contains("](") {
            out.push_str(line);
            continue;
        }
        for (at, part) in line.split('`').enumerate() {
            if at % 2 == 0 {
                out.push_str(part);
            } else if !part.contains(char::is_whitespace) && made.iter().any(|a| is_named(a, part.trim_start_matches("./"))) {
                out.push_str(&format!("[`{part}`]({MADE}{part})"));
            } else {
                out.push_str(&format!("`{part}`"));
            }
        }
    }
    out
}

/// What a run of steps came to, in a line.
pub fn summary(steps: &[Step]) -> String {
    let count = |test: &dyn Fn(&Step) -> bool| steps.iter().filter(|s| test(s)).count();
    if let Some(step) = steps.iter().rev().find(|s| s.outcome == Outcome::Running) {
        return format!("正在{}", describe(step));
    }
    if let [step] = steps {
        return describe(step);
    }
    let mut files: Vec<&str> = steps
        .iter()
        .filter(|s| matches!(s.act, Act::Edit | Act::Create) && s.outcome == Outcome::Done)
        .map(|s| s.what.as_str())
        .collect();
    files.sort_unstable();
    files.dedup();
    let mut parts = Vec::new();
    for (n, what) in [
        (files.len(), "改了 # 个文件"),
        (count(&|s| s.act == Act::Run), "运行了 # 条命令"),
        (count(&|s| matches!(s.act, Act::Read | Act::Search)), "查看了 # 处"),
        (count(&|s| s.act == Act::Web), "上网查了 # 次"),
        (count(&|s| s.act == Act::Delegate), "分派了 # 个任务"),
    ] {
        if n > 0 {
            parts.push(what.replace('#', &n.to_string()));
        }
    }
    if parts.is_empty() {
        parts.push(format!("用了 {} 次工具", steps.len()));
    }
    // Two say enough; the rest is a tap away.
    parts.truncate(2);
    parts.join("，")
}

fn describe(step: &Step) -> String {
    let file = || step.what.rsplit('/').next().unwrap_or_default().to_owned();
    match step.act {
        Act::Read => format!("读取 {}", file()),
        Act::Search => format!("搜索 {}", step.what),
        Act::Edit => format!("修改 {}", file()),
        Act::Create => format!("新建 {}", file()),
        Act::Run => match &step.why {
            Some(why) => format!("运行：{why}"),
            None => format!("运行 {}", step.what),
        },
        Act::Web => format!("查网页 {}", step.what),
        Act::Delegate => format!("分派：{}", step.what),
        Act::Other => format!("使用 {}", step.tool),
    }
}

fn work(open: &Open, id: u64, steps: Vec<Step>, unfolded: Signal<HashSet<u64>>) -> impl IntoElement + use<> {
    let open = open.clone();
    let failed = steps.last().is_some_and(|s| s.outcome == Outcome::Failed);
    let line = summary(&steps);
    let shown = computed(move || unfolded.with(|u| u.contains(&id)));
    view()
        .px(px(18.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .min_h(px(44.0))
                // The touch area is tall, the gap around it is not.
                .my(px(-10.0))
                .gap_2()
                .role(AccessibilityRole::Button)
                .active(|s| s.opacity(0.5))
                .on_press(move || {
                    unfolded.update(|u| {
                        if !u.remove(&id) {
                            u.insert(id);
                        }
                    });
                })
                .child(
                    text(line)
                        .flex_1()
                        .number_of_lines(2)
                        .text_size(px(15.0))
                        .text_color(INK2),
                )
                .child(failed.then(|| text("有失败").text_size(px(13.0)).text_color(RED)))
                .child(dynamic(move || icon(if shown.get() { DOWN } else { NEXT }, 14.0, INK3))),
        )
        .child(when(move || shown.get(), move || {
            view()
                .rounded(px(20.0))
                .bg(WELL)
                .py(px(8.0))
                .child(steps.iter().map(|step| detail(&open, step)).collect::<Vec<_>>())
        }))
}

fn detail(open: &Open, step: &Step) -> impl IntoElement + use<> {
    let src = sign(step.act);
    let color = if step.outcome == Outcome::Failed { RED } else { INK2 };
    let command = (step.act == Act::Run && step.why.is_some()).then(|| mono(&step.what, 6, INK));
    let output = (!step.output.is_empty()).then(|| mono(last_lines(&step.output, 12), 12, color));
    let change = step.change.as_ref().map(|(old, new)| {
        let side = |text: &str, sign: &str, color| {
            let lines: Vec<String> = text.lines().take(12).map(|l| format!("{sign} {l}")).collect();
            mono(&lines.join("\n"), 12, color)
        };
        view().gap_1().child(side(old, "−", RED)).child(side(new, "+", GREEN))
    });
    view()
        .flex_row()
        .gap_3()
        .px(px(14.0))
        .py(px(7.0))
        .child(view().pt(px(2.0)).child(icon(src, 17.0, color)))
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(text(describe(step)).number_of_lines(2).text_size(px(15.0)))
                .child(command)
                .child(change)
                .child(output)
                .child((!step.images.is_empty()).then(|| view().py(px(4.0)).child(photo::photos(open, &step.images, false)))),
        )
}

fn last_lines(text: &str, most: usize) -> &str {
    let start = text.rmatch_indices('\n').nth(most - 1).map_or(0, |(at, _)| at + 1);
    &text[start..]
}

pub fn mono(line: &str, most: u32, color: nsh_core::element::AdaptiveColor) -> impl IntoElement + use<> {
    text(line.to_owned())
        .font_family("Menlo")
        .number_of_lines(most)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(color)
        .select_text()
}

/// What its agent asks and waits for, by the item that asks.
pub fn pending(talk: &Talk) -> Option<(u64, &[Question])> {
    let last = talk.items.iter().rev().find_map(|item| match &item.body {
        Body::Question { questions, answers } => Some((item.id, &questions[..], answers.is_none())),
        _ => None,
    });
    last.filter(|(.., open)| *open && talk.mood != Mood::Idle).map(|(id, questions, _)| (id, questions))
}

/// What is chosen for each question of an item.
fn picked(open: &Open, id: u64, count: usize) -> Vec<Pick> {
    let mut picks = open.room.picks.with(|(of, picks)| if *of == id { picks.clone() } else { Vec::new() });
    picks.resize_with(count, Pick::default);
    picks
}

/// The question that words typed below would answer: the first that has no
/// answer yet, or the last.
fn aimed(picks: &[Pick]) -> usize {
    picks.iter().position(Pick::is_empty).unwrap_or(picks.len().saturating_sub(1))
}

/// One question with one answer needs no second press.
fn is_short(questions: &[Question]) -> bool {
    matches!(questions, [one] if !one.many)
}

/// Types what was chosen into the agent's own list.
fn give(open: &Open, id: u64, questions: Vec<Question>) {
    let giving = open.room.giving;
    if giving.get_untracked() {
        return;
    }
    if open.input.with_untracked(Option::is_none) {
        return store::notice("还没连上，稍后再试");
    }
    let picks = untracked(|| picked(open, id, questions.len()));
    giving.set(true);
    let open = open.clone();
    store::owned(async move {
        if open.give(&questions, &picks).await {
            // Its record follows a moment later.
            for _ in 0..80 {
                if open.talk.with_untracked(|t| t.as_ref().and_then(pending).is_none_or(|(now, _)| now != id)) {
                    break;
                }
                timer(std::time::Duration::from_millis(100)).await;
            }
        } else {
            store::notice("没能替你选好，切到终端看看");
        }
        giving.set(false);
    });
}

/// Words typed below answer the first question that has no answer yet.
fn write_own(open: &Open, line: &str) {
    let Some((id, questions)) = open.talk.with_untracked(|t| t.as_ref().and_then(pending).map(|(id, q)| (id, q.to_vec()))) else {
        return;
    };
    let mut picks = untracked(|| picked(open, id, questions.len()));
    let at = aimed(&picks);
    if !questions[at].many {
        picks[at].chosen.clear();
    }
    // It is one line there.
    picks[at].own = line.split_whitespace().collect::<Vec<_>>().join(" ");
    open.room.picks.set((id, picks));
    if is_short(&questions) {
        give(open, id, questions);
    }
}

fn question(open: &Open, id: u64, questions: &[Question], answers: Option<&[(String, String)]>) -> AnyElement {
    let Some(answers) = answers else {
        let (open, questions) = (open.clone(), questions.to_vec());
        let live = computed({
            let talk = open.talk;
            move || talk.with(|t| t.as_ref().and_then(pending).is_some_and(|(now, _)| now == id))
        });
        return dynamic(move || choices(&open, id, &questions, live.get())).into_element();
    };
    let cards = questions.iter().map(|q| {
        let answer = answers.iter().find(|(asked, _)| *asked == q.text).map(|(_, a)| a.clone());
        view()
            .rounded(px(22.0))
            .bg(WELL)
            .p(px(16.0))
            .gap_1()
            .child(text(q.text.clone()).text_size(px(15.0)).text_color(INK2))
            .child(match answer {
                Some(answer) => text(answer).text_size(px(16.0)).text_color(INK),
                None => text("没有回答").text_size(px(16.0)).text_color(INK2),
            })
    });
    view().px(px(16.0)).gap_3().child(cards.collect::<Vec<_>>()).into_element()
}

/// Questions that wait, with their answers to choose from.
fn choices(open: &Open, id: u64, questions: &[Question], live: bool) -> impl IntoElement + use<> {
    let count = questions.len();
    let short = is_short(questions);
    let giving = open.room.giving;
    let cards = questions.iter().enumerate().map(|(at, q)| {
        let many = q.many;
        let corner = px(if many { 7.0 } else { 11.0 });
        let rows = q.options.iter().enumerate().map(|(n, (label, about))| {
            let chosen = {
                let open = open.clone();
                computed(move || picked(&open, id, count)[at].chosen.contains(&n))
            };
            let press = {
                let (open, questions) = (open.clone(), questions.to_vec());
                move || {
                    if !live || giving.get_untracked() {
                        return;
                    }
                    buzz();
                    let mut picks = untracked(|| picked(&open, id, count));
                    let pick = &mut picks[at];
                    if !many {
                        *pick = Pick { chosen: vec![n], own: String::new() };
                    } else if let Some(there) = pick.chosen.iter().position(|c| *c == n) {
                        pick.chosen.remove(there);
                    } else {
                        pick.chosen.push(n);
                    }
                    open.room.picks.set((id, picks));
                    if short {
                        give(&open, id, questions.clone());
                    }
                }
            };
            view()
                .flex_row()
                .gap(px(12.0))
                .py(px(9.0))
                .min_h(px(44.0))
                .items_center()
                .role(if many { AccessibilityRole::Checkbox } else { AccessibilityRole::Button })
                .label(label.clone())
                .mx(px(-8.0))
                .px(px(8.0))
                .rounded(px(14.0))
                .bg(move || if chosen.get() { AdaptiveColor::new(rgba(0x0A5CFF17), rgba(0x4C94FF26)) } else { clear() })
                .active(|s| s.opacity(0.6))
                .on_press(press)
                .child((live && !short).then(|| {
                    view()
                        .size(px(22.0))
                        .rounded(corner)
                        .border_1()
                        .border_color(move || if chosen.get() { BLUE } else { INK3 })
                        .bg(move || if chosen.get() { BLUE } else { clear() })
                        .items_center()
                        .justify_center()
                        .child(when(move || chosen.get(), || icon(CHECK, 13.0, WHITE)))
                }))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(text(label.clone()).text_size(px(16.0)).font_weight(FontWeight::MEDIUM))
                        .child((!about.is_empty()).then(|| text(about.clone()).text_size(px(14.0)).line_height(px(19.0)).text_color(INK2))),
                )
                .child((live && short).then(|| icon(NEXT, 14.0, INK3)))
        });
        let own = {
            let open = open.clone();
            dynamic(move || {
                let own = picked(&open, id, count)[at].own.clone();
                let open = open.clone();
                (!own.is_empty()).then(|| {
                    view()
                        .flex_row()
                        .gap(px(12.0))
                        .py(px(9.0))
                        .min_h(px(44.0))
                        .items_center()
                        .role(AccessibilityRole::Button)
                        .label(format!("去掉自己写的：{own}"))
                        .on_press(move || {
                            if !giving.get_untracked() {
                                let mut picks = untracked(|| picked(&open, id, count));
                                picks[at].own.clear();
                                open.room.picks.set((id, picks));
                            }
                        })
                        .child(view().size(px(22.0)).rounded(corner).bg(BLUE).items_center().justify_center().child(icon(CHECK, 13.0, WHITE)))
                        .child(text(own).flex_1().text_size(px(16.0)).font_weight(FontWeight::MEDIUM))
                })
            })
        };
        view()
            .rounded(px(22.0))
            .bg(WELL)
            .px(px(16.0))
            .pt(px(16.0))
            .pb(px(8.0))
            .child(text(q.text.clone()).text_size(px(17.0)).line_height(px(23.0)).font_weight(FontWeight::SEMIBOLD))
            .child((live && (many || short)).then(|| text(if many { "可多选" } else { "点一下就发送" }).pt(px(3.0)).text_size(px(13.0)).text_color(INK2)))
            .child(view().pt(px(4.0)).child(rows.collect::<Vec<_>>()).child(own))
    });
    let left = {
        let open = open.clone();
        computed(move || picked(&open, id, count).iter().filter(|p| p.is_empty()).count())
    };
    let draft = open.room.draft;
    let unsent = computed(move || draft.with(|d| !d.trim().is_empty()));
    let all = computed(move || left.get() == 0 && !unsent.get());
    let send = {
        let (open, questions) = (open.clone(), questions.to_vec());
        move || {
            if all.get_untracked() {
                buzz();
                give(&open, id, questions.clone());
            }
        }
    };
    let skip = {
        let open = open.clone();
        move || {
            if !giving.get_untracked() {
                buzz();
                open.key(Key::Escape, Mods::empty());
            }
        }
    };
    let buttons = live.then(|| {
        dynamic(move || {
            let (send, skip) = (send.clone(), skip.clone());
            match giving.get() {
                true => text("正在提交…").text_center().py(px(12.0)).text_size(px(15.0)).text_color(INK2).into_element(),
                false => view()
                    .flex_row()
                    .gap(px(8.0))
                    .justify_center()
                    .child(
                        view()
                            .h(px(44.0))
                            .px(px(20.0))
                            .items_center()
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .active(|s| s.opacity(0.6))
                            .on_press(skip)
                            .child(text("不回答").text_size(px(16.0)).text_color(INK2)),
                    )
                    .child((!short).then(|| {
                        let line = move || match left.get() {
                            0 if unsent.get() => "先发送下面写的".to_owned(),
                            0 => "提交".to_owned(),
                            left => format!("还差 {left} 题"),
                        };
                        view()
                            .flex_1()
                            .h(px(44.0))
                            .rounded(px(22.0))
                            .items_center()
                            .justify_center()
                            .bg(move || if all.get() { BLUE } else { AdaptiveColor::new(rgba(0x1B1B1E17), rgba(0xF5F5F71F)) })
                            .role(AccessibilityRole::Button)
                            .active(|s| s.opacity(0.8))
                            .on_press(send)
                            .child(text(line).font_weight(FontWeight::MEDIUM).text_size(px(16.0)).text_color(move || if all.get() { WHITE } else { INK2 }))
                    }))
                    .into_element(),
            }
        })
    });
    view().px(px(16.0)).gap_3().child(cards.collect::<Vec<_>>()).child(buttons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(act: Act, what: &str, outcome: Outcome) -> Step {
        Step {
            act,
            tool: "T".into(),
            what: what.into(),
            why: None,
            outcome,
            output: String::new(),
            change: None,
            since: None,
            images: Vec::new(),
        }
    }

    #[test]
    fn a_picture_in_an_answer_is_shown_not_written() {
        let made = [Artifact::file("/w/out/a.png", "")];
        let (words, pics) = pictured("好了：\n![新按钮](a.png)\n![b](https://x.y/b.png)\n```\n![a](a.png)\n```", &made);
        assert_eq!(words, "好了：\n\n![b](https://x.y/b.png)\n```\n![a](a.png)\n```");
        assert_eq!(pics, [Pic::File("/w/out/a.png".into())]);
    }

    #[test]
    fn code_that_names_a_result_is_a_link() {
        let made = [Artifact::file("/w/out/r.html", "")];
        assert_eq!(linked("看 `r.html` 和 `x.rs`\n", &made), "看 [`r.html`](comet-made:r.html) 和 `x.rs`\n");
        for same in ["```\n`r.html`\n```", "[`r.html`](a)", "`r.html"] {
            assert_eq!(linked(same, &made), same);
        }
    }

    #[test]
    fn a_summary_counts_files_once_and_says_what_runs() {
        let mut steps = vec![
            step(Act::Edit, "/a/b.rs", Outcome::Done),
            step(Act::Edit, "/a/b.rs", Outcome::Done),
            step(Act::Run, "cargo test", Outcome::Done),
            step(Act::Read, "/a/c.rs", Outcome::Done),
        ];
        assert_eq!(summary(&steps), "改了 1 个文件，运行了 1 条命令");
        steps.push(step(Act::Read, "/a/d.rs", Outcome::Running));
        assert_eq!(summary(&steps), "正在读取 d.rs");
    }

    #[test]
    fn what_runs_now_is_told_once() {
        let item = |id, body| Arc::new(Item { id, body });
        let said = |id| item(id, Body::User { text: "x".into(), images: Vec::new(), queued: false });
        let mut talk = Talk {
            mood: Mood::Working,
            items: vec![
                // Interrupted: it is over, whatever the record says.
                item(1, Body::Work(vec![step(Act::Read, "/a/old.rs", Outcome::Running)])),
                said(2),
                item(3, Body::Work(vec![step(Act::Read, "/a/b.rs", Outcome::Done), step(Act::Run, "make", Outcome::Running)])),
            ],
            ..Talk::default()
        };
        assert_eq!(headline(&talk).as_deref(), Some("运行 make"));
        let left = settled(&talk);
        // The run it is in stands with the line that lives, whole.
        assert_eq!(left.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(current(&talk).map(|(id, steps)| (id, steps.len())), Some((3, 2)));
        // Once it speaks, that run is told, but for what still runs.
        talk.items.push(item(4, Body::Say("y".into())));
        let left = settled(&talk);
        assert_eq!(left.len(), 4);
        assert!(matches!(&left[2].body, Body::Work(steps) if steps.len() == 1));
        assert_eq!(current(&talk), None);
        talk.items.pop();
        talk.now.turn = Some(1_000);
        assert_eq!(turn(&talk, 66_000), "本轮 1 分 5 秒 · 共 2 步");
        talk.items.pop();
        assert_eq!(headline(&talk).as_deref(), Some("正在思考"));
        talk.mood = Mood::Idle;
        assert_eq!(headline(&talk), None);
    }

    #[test]
    fn long_output_keeps_its_end() {
        assert_eq!(last_lines("1\n2\n3", 2), "2\n3");
        assert_eq!(last_lines("1", 2), "1");
    }
}
