//! What can be done with a message of a conversation: small signs under it.
//! All an agent says and does until the person speaks again is one message.

use std::sync::Arc;

use comet_core::chat::{Body, Item};
use nsh_base::{SheetEvent, TextViewClasses, sheet, text_view, text_view::Parser};
use nsh_core::{GlassEffect, element::TextSelectionEvent, prelude::*};

use crate::{pane::Open, store, ui::*, words::t};

/// One message, with its words as they were written.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// `pictured`: pictures went with it.
    Mine { words: String, pictured: bool },
    /// `last` is what the agent said last: what it came to.
    Its { words: String, last: String },
}

/// The message whose words are chosen from, on a page of its own.
#[derive(Clone)]
pub struct Reading {
    words: String,
    /// Where a part of it can be answered.
    open: Option<Open>,
}

/// The message that ends with the item at `at`. None ends while the agent
/// goes on with it.
pub fn ending(items: &[Arc<Item>], at: usize, goes: bool) -> Option<Said> {
    let is_mine = |item: &Arc<Item>| matches!(item.body, Body::User { .. });
    let item = items.get(at)?;
    if let Body::User { text, images, queued } = &item.body {
        return (!queued && !text.is_empty()).then(|| Said::Mine { words: text.clone(), pictured: !images.is_empty() });
    }
    if items.get(at + 1).is_some_and(|next| !is_mine(next)) {
        return None;
    }
    let is_last = !items[at + 1..].iter().any(|i| matches!(i.body, Body::User { queued: false, .. }));
    if goes && is_last {
        return None;
    }
    let from = items[..at].iter().rposition(is_mine).map_or(0, |n| n + 1);
    let says: Vec<&str> = items[from..=at].iter().filter_map(|i| if let Body::Say(said) = &i.body { Some(said.trim()) } else { None }).collect();
    let last = (*says.last()?).to_owned();
    Some(Said::Its { words: says.join("\n\n"), last })
}

/// Without the marks of Markdown.
fn plain(words: &str) -> String {
    Parser::new().markdown(words).plain_text()
}

/// In a conversation that is only watched (`talks` is false) nothing can be
/// answered.
pub fn deeds(open: &Open, said: Said, talks: bool) -> impl IntoElement + use<> {
    let row = view().flex_row().mt(px(4.0)).mb(px(-6.0)).mx(px(9.0));
    match said {
        Said::Mine { words, pictured } => {
            let (again, open) = (words.clone(), open.clone());
            row.justify_end().child(copies(move || words.clone())).child(talks.then(|| {
                sign(COMPOSE, "message.again", move || {
                    put(&open, &again);
                    if pictured {
                        store::notice(t!("message.no_pictures"));
                    }
                })
            }))
        }
        Said::Its { words, last } => {
            let (whole, open, own) = (words.clone(), open.clone(), open.clone());
            row.child(copies(move || plain(&whole)))
                .child(talks.then(|| sign(QUOTE, "message.quote", move || put(&open, &quoted(&short(&plain(&last)))))))
                .child(sign(SELECT, "message.select", move || {
                    dismiss_keyboard();
                    global::<Option<Reading>>().set(Some(Reading { words: words.clone(), open: talks.then(|| own.clone()) }));
                }))
        }
    }
}

fn button(label: &'static str, press: impl Fn() + 'static) -> View {
    view()
        .w(px(35.0))
        .h(px(30.0))
        .hit_slop(EdgeInsets { top: px(6.0), bottom: px(8.0), left: px(0.0), right: px(0.0) })
        .items_center()
        .justify_center()
        .rounded(px(9.0))
        .active(|s| s.bg(PRESSED))
        .role(AccessibilityRole::Button)
        .label(move || t!(label))
        .on_press(press)
}

fn sign(src: ImageAsset, label: &'static str, press: impl Fn() + 'static) -> View {
    button(label, press).child(icon(src, 17.0, INK2))
}

/// Shows for a moment that it did.
fn copies(words: impl Fn() -> String + 'static) -> View {
    let done = signal(false);
    button("common.copy", move || {
        drop(set_clipboard_text(words()));
        buzz();
        done.set(true);
        spawn(async move {
            timer(std::time::Duration::from_millis(1600)).await;
            let _ = done.try_set(false);
        });
    })
    .child(dynamic(move || if done.get() { icon(CHECK, 17.0, GREEN) } else { icon(COPY, 17.0, INK2) }))
}

/// Under what is typed already, which is kept.
fn put(open: &Open, words: &str) {
    open.room.puts.set(Some(under(&open.room.draft.get_untracked(), words)));
}

fn under(draft: &str, words: &str) -> String {
    let draft = draft.trim_end();
    if draft.is_empty() { words.to_owned() } else { format!("{draft}\n\n{words}") }
}

/// As Markdown quotes, with room for the answer under it.
fn quoted(words: &str) -> String {
    let lines = words.trim().lines().map(|l| if l.trim().is_empty() { ">".to_owned() } else { format!("> {}", l.trim_end()) });
    lines.collect::<Vec<_>>().join("\n") + "\n\n"
}

/// How much of a whole message is quoted: the agent has all of it.
const LINES: usize = 4;
const LETTERS: usize = 160;

fn short(words: &str) -> String {
    let lines: Vec<&str> = words.lines().filter(|l| !l.trim().is_empty()).collect();
    let some = lines[..lines.len().min(LINES)].join("\n");
    let cut: String = some.chars().take(LETTERS).collect();
    if cut.len() < some.len() || lines.len() > LINES { format!("{}…", cut.trim_end()) } else { cut }
}

/// The quote a message begins with, and what is said to it.
pub fn answered(words: &str) -> Option<(String, String)> {
    let count = words.lines().take_while(|l| *l == ">" || l.starts_with("> ")).count();
    let quote: Vec<&str> = words.lines().take(count).map(|l| l[1..].trim_start()).collect();
    let rest = words.lines().skip(count).collect::<Vec<_>>().join("\n").trim().to_owned();
    (count > 0 && !rest.is_empty()).then(|| (quote.join("\n"), rest))
}

pub fn sheet_of() -> impl IntoElement {
    let reading = global::<Option<Reading>>();
    let close = move || reading.set(None);
    // The page may go while it is open.
    cleanup(close);
    sheet()
        .open(move || Some(reading.with(Option::is_some)))
        .on_open_change(move |e: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = e {
                close();
            }
        })
        .close_on_swipe(true)
        .backdrop_class("bg-black/30")
        .child(dynamic(move || reading.get().map(|r| tall(page(r, close)))))
}

fn page(Reading { words, open }: Reading, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    let part = signal(String::new());
    let words = text_view()
        .markdown(words)
        .selectable(true)
        .classes(TextViewClasses { link: Some("text-[#0A5CFF] dark:text-[#4C94FF]".into()), ..TextViewClasses::default() })
        .text_size(px(17.0))
        .line_height(px(26.0))
        .text_color(INK);
    stage()
        .overflow_hidden()
        .bg(PAGE)
        .child(
            scroll().flex_1().child(
                view()
                    .test_id("message words")
                    .selectable(true)
                    .on_text_selection_change(move |e: &TextSelectionEvent| part.set(e.text.clone()))
                    .px(px(20.0))
                    .pt(px(84.0))
                    .pb(px(safe_area().bottom.0 + 96.0))
                    .child(words),
            ),
        )
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(80.0))
                .items_center()
                .pt(px(26.0))
                .bg_linear_to_b()
                .gradient_from(PAGE)
                .gradient_via(PAGE)
                .gradient_via_position(Percentage(0.75))
                .gradient_to(clear())
                .child(text(|| t!("message.select")).text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD))
                .child(round(CLOSE, "common.close", close).absolute().top(px(16.0)).right(px(16.0)).size(px(45.0))),
        )
        .child(open.map(|open| {
            when(move || part.with(|p| !p.trim().is_empty()), move || {
                let open = open.clone();
                view().absolute().left_0().right_0().bottom(px(safe_area().bottom.0.max(16.0) + 8.0)).items_center().pointer_events(PointerEvents::BoxNone).child(
                    view()
                        .h(px(48.0))
                        .px(px(24.0))
                        .rounded(px(24.0))
                        .items_center()
                        .justify_center()
                        .backdrop_blur(px(20.0))
                        .glass_effect(GlassEffect::Regular.interactive())
                        .role(AccessibilityRole::Button)
                        .label(|| t!("message.quote_part"))
                        .on_press(move || {
                            buzz();
                            put(&open, &quoted(&part.get_untracked()));
                            close();
                        })
                        .child(text(|| t!("message.quote_part")).text_size(px(16.0)).font_weight(FontWeight::MEDIUM)),
                )
            })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_leaves_room_for_the_answer() {
        assert_eq!(quoted("one\n\ntwo \n"), "> one\n>\n> two\n\n");
        assert_eq!(under("", "> a\n\n"), "> a\n\n");
        assert_eq!(under("typed \n", "> a\n\n"), "typed\n\n> a\n\n");
    }

    #[test]
    fn of_a_long_message_only_the_beginning_is_quoted() {
        assert_eq!(short("one\n\ntwo"), "one\ntwo");
        assert_eq!(short("1\n2\n3\n4\n5"), "1\n2\n3\n4…");
        assert_eq!(short(&"长".repeat(200)), format!("{}…", "长".repeat(LETTERS)));
    }

    #[test]
    fn a_quote_is_known_when_it_was_answered() {
        assert_eq!(answered("> one\n>\n> two\n\nyes\nindeed"), Some(("one\n\ntwo".into(), "yes\nindeed".into())));
        assert_eq!(answered("> alone"), None);
        assert_eq!(answered("a > b"), None);
        assert_eq!(answered(">5 is much\nyes"), None);
    }

    #[test]
    fn copied_words_have_no_marks() {
        assert_eq!(plain("**Done**: `a.rs`\n\n- one\n- two"), "Done: a.rs\n\none\ntwo");
    }

    #[test]
    fn all_an_agent_says_is_one_message() {
        let user = |text: &str, queued| Body::User { text: text.into(), images: Vec::new(), queued };
        let say = |text: &str| Body::Say(text.into());
        let all = [user("go", false), say("first"), Body::Work(Vec::new()), say("then"), user("more", false), say("on it"), user("wait", true)];
        let items: Vec<_> = all.into_iter().enumerate().map(|(n, body)| Arc::new(Item { id: n as u64, body })).collect();
        let ends = |goes| (0..items.len()).filter(|&n| ending(&items, n, goes).is_some()).collect::<Vec<_>>();
        // Not while it goes on, nor for words it has not read.
        assert_eq!(ends(true), [0, 3, 4]);
        assert_eq!(ends(false), [0, 3, 4, 5]);
        assert_eq!(ending(&items, 3, true), Some(Said::Its { words: "first\n\nthen".into(), last: "then".into() }));
        // It only worked.
        assert_eq!(ending(&items[..3][2..], 0, false), None);
    }
}
