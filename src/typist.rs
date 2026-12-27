//! The field that has the keyboard where no field is seen: each change of
//! its text is told as what was deleted and what was typed.

use std::{rc::Rc, time::Duration};

use nsh_base::input;
use nsh_core::{
    GlassEffect,
    element::{ElementRef, SignalEquals, signal_with},
    prelude::*,
};

use crate::{keys, words::t};

/// What it holds when nothing was typed: something to delete, so that the
/// keyboard's delete key keeps working.
const SEED: &str = "........";

pub enum Typed {
    /// So many characters deleted, then these typed.
    Text(usize, String),
    Enter,
}

/// What an input method composes, told apart from what is typed. A Mac tells
/// of the text that was chosen first, and then that the composition is over.
#[derive(Default)]
struct Ear {
    composes: bool,
    waits: Option<String>,
}

impl Ear {
    /// The field's text changed: gives what is typed by now.
    fn text(&mut self, now: &str) -> Option<String> {
        if self.composes {
            self.waits = Some(now.to_owned());
            return None;
        }
        Some(now.to_owned())
    }

    /// A composition began or goes on: what the field held of it is not meant.
    fn composes(&mut self) {
        self.composes = true;
        self.waits = None;
    }

    /// It is over: gives what came of it.
    fn ends(&mut self) -> Option<String> {
        self.composes = false;
        self.waits.take()
    }
}

/// Where the cursor is, from the left and the top, and how high a line is.
pub type Caret = Rc<dyn Fn() -> Option<(f32, f32, f32)>>;

/// `caret`: on a Mac, what is composed is written there. `keep` says whether to take the keyboard back when it is lost, `held`
/// whether a modifier waits for a letter.
pub fn typist(
    field: ElementRef,
    typing: Signal<bool>,
    label: &'static str,
    caret: Option<Caret>,
    keep: impl Fn() -> bool + 'static,
    held: impl Fn() -> bool + 'static,
    out: impl Fn(Typed) + 'static,
) -> impl IntoElement {
    let back = field.clone();
    let shown = signal_with(SEED.to_owned(), SignalEquals::Never);
    let last = stored(SEED.to_owned());
    let forming = signal(String::new());
    let out = Rc::new(out);
    let (entered, early) = (out.clone(), out.clone());
    // A letter taken from an input method before it was done with it.
    let taken = stored(String::new());
    let whole = field.clone();
    let keep = Rc::new(keep);
    // What the field held before it was emptied, which it may not have heard
    // of yet.
    let before = stored(String::new());
    let ear = stored(Ear::default());
    // The field lies there: input methods put their window next to it.
    let place = signal(None::<(f32, f32, f32)>);
    if let Some(caret) = caret.filter(|_| crate::ui::on_mac()) {
        effect(move || {
            if !typing.get() {
                return;
            }
            let caret = caret.clone();
            spawn(async move {
                loop {
                    let now = caret();
                    if now != place.get_untracked() && forming.with_untracked(String::is_empty) {
                        place.set(now);
                    }
                    timer(Duration::from_millis(150)).await;
                }
            });
        });
    }
    let typed = Rc::new(move |now: &str| {
        let full = before.with(std::mem::take);
        if !full.is_empty() && now.starts_with(&full) {
            last.with(|l| *l = full);
        }
        let (gone, new) = last.with(|last| {
            let change = change(last, now);
            now.clone_into(last);
            change
        });
        // The value follows, or to empty it later would be no change.
        shown.set(now.to_owned());
        // It may still come as text, and was sent.
        let was = taken.with(std::mem::take);
        if (gone > 0 || !new.is_empty()) && !(gone == 0 && new == was) {
            out(Typed::Text(gone, new));
        }
        if now.len() < SEED.len() || now.len() > 400 {
            // Once the field has shown this one, so that it sees the next.
            spawn(async move {
                last.with(|l| {
                    if l.len() > SEED.len() {
                        before.with(|b| b.clone_from(l));
                    }
                    SEED.clone_into(l);
                });
                shown.set(SEED.to_owned());
            });
        }
    });
    let ended = typed.clone();
    let changed = move |now: &str| {
        // What is still being composed is not typed yet.
        if let Some(now) = ear.with(|e| e.text(now)) {
            typed(&now);
        }
    };
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .child(
            // At the top: nothing has to move for the keyboard to clear it.
            input()
                .element_ref(&field)
                .value(move || shown.get())
                .on_change(changed)
                .on_composition_change(move |e: &Composition| {
                    if !e.composing {
                        forming.set(String::new());
                        if let Some(now) = ear.with(Ear::ends) {
                            ended(&now);
                        }
                        return;
                    }
                    if !e.text.is_empty() && taken.with(|t| *t == e.text) {
                        return;
                    }
                    // Control and a letter is a key, not the start of a word
                    // in pinyin: it would wait there for the rest.
                    let first = forming.with_untracked(String::is_empty);
                    if let (true, true, Some(letter)) = (first, held(), e.text.chars().next()) {
                        taken.with(|t| t.clone_from(&e.text));
                        early(Typed::Text(0, letter.to_string()));
                        return whole.commit_composition();
                    }
                    ear.with(Ear::composes);
                    forming.set(e.text.clone());
                })
                // The line stays in the field: what comes next is told from it.
                .on_submit(move |_: &str| entered(Typed::Enter))
                .on_focus(move || typing.set(true))
                .on_blur(move || {
                    forming.set(String::new());
                    let (field, keep) = (back.clone(), keep.clone());
                    spawn(async move {
                        // On a Mac a click on a key takes the focus.
                        timer(Duration::from_millis(20)).await;
                        if keep() {
                            field.focus();
                        } else {
                            typing.set(false);
                        }
                    });
                })
                .submit_behavior(SubmitBehavior::Submit)
                .auto_capitalize(AutoCapitalize::None)
                .auto_correct(false)
                .label(move || t!(label))
                .absolute()
                .top(move || px(place.get().map_or(crate::ui::top_edge() + 60.0, |p| p.1)))
                .left(move || px(place.get().map_or(20.0, |p| p.0)))
                .w(px(60.0))
                .h(move || px(place.get().map_or(20.0, |p| p.2)))
                .text_color(transparent_black())
                .caret_color(transparent_black())
                .opacity(0.011),
        )
        .child(dynamic(move || {
            let forming = forming.get();
            (!forming.is_empty()).then(|| {
                if let Some((x, y, high)) = place.get() {
                    // In the line itself, as in any terminal of a Mac.
                    return view()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .h(px(high))
                        .justify_center()
                        .bg(crate::ui::PAGE)
                        .border_b(px(1.0))
                        .border_color(crate::ui::INK)
                        .child(text(forming).font_family("Menlo").text_size(px(high * 0.72)).text_color(crate::ui::INK));
                }
                view()
                    .absolute()
                    .left(px(12.0))
                    .bottom(px(keys::HEIGHT + 4.0))
                    .mb_keyboard()
                    .h(px(36.0))
                    .px(px(14.0))
                    .justify_center()
                    .rounded(px(18.0))
                    .backdrop_blur(px(20.0))
                    .glass_effect(GlassEffect::Regular)
                    .child(text(forming).font_family("Menlo").text_size(px(15.0)))
            })
        }))
}

/// How `now` came of `last`: characters deleted from its end, then typed.
fn change(last: &str, now: &str) -> (usize, String) {
    let same: usize = last.chars().zip(now.chars()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    (last[same..].chars().count(), now[same..].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_is_typed_at_once() {
        // A Mac: the pinyin is never in the text, and the end comes last.
        let mut ear = Ear::default();
        assert_eq!(ear.text("..a"), Some("..a".into()));
        ear.composes();
        ear.composes();
        assert_eq!(ear.text("..a你"), None);
        assert_eq!(ear.ends(), Some("..a你".into()));
        // The pinyin is in the text on the way, and then given up.
        ear.composes();
        assert_eq!(ear.text("..a你ni"), None);
        ear.composes();
        assert_eq!(ear.ends(), None);
        // The end comes first.
        ear.composes();
        assert_eq!(ear.ends(), None);
        assert_eq!(ear.text("..a你好"), Some("..a你好".into()));
    }

    #[test]
    fn what_was_typed() {
        assert_eq!(change("....", "....a"), (0, "a".into()));
        assert_eq!(change("....ab", "....a"), (1, String::new()));
        assert_eq!(change("....", "..."), (1, String::new()));
        assert_eq!(change("....teh", "....the "), (2, "he ".into()));
        assert_eq!(change("....", "....你好"), (0, "你好".into()));
    }
}
