//! Giving a tab a name of one's own.

use comet_core::PaneRef;
use nsh_base::{SheetEvent, input, sheet};
use nsh_core::prelude::*;

use crate::{
    card::plain_button,
    store,
    ui::*,
    words::t,
};

/// The tab that is being named, and what it is called now.
#[derive(Debug, Clone, PartialEq)]
pub struct Naming {
    pub computer: String,
    pub at: PaneRef,
    pub now: String,
    /// A person named it, so that can be taken back.
    pub own: bool,
}

pub fn sheet_of() -> impl IntoElement {
    let naming = global::<Option<Naming>>();
    let leave = move || {
        dismiss_keyboard();
        naming.set(None);
    };
    sheet()
        .open(move || Some(naming.with(Option::is_some)))
        .on_open_change(move |e: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = e {
                leave();
            }
        })
        .close_on_swipe(true)
        .backdrop_class("bg-black/30")
        .child(dynamic(move || naming.get().map(|n| body(n, leave))))
}

fn body(naming: Naming, leave: impl Fn() + Copy + 'static) -> impl IntoElement {
    let name = signal(naming.now.clone());
    let own = naming.own;
    let naming = std::rc::Rc::new(naming);
    let save = {
        let naming = naming.clone();
        move || {
            let new = name.get_untracked().trim().to_owned();
            if new.is_empty() {
                return;
            }
            if new != naming.now {
                store::name_tab(&naming.computer, &naming.at, &new);
            }
            leave();
        }
    };
    let ready = move || name.with(|n| !n.trim().is_empty());
    let around = if on_mac() { middle(view()) } else { view().px(px(8.0)).pb(px(8.0)).items_center() };
    around.child(
        view()
            .w_full()
            .max_w(px(520.0))
            .rounded(px(42.0))
            .overflow_hidden()
            .bg(SHEET)
            .px(px(20.0))
            .pt(px(28.0))
            .pb(px(20.0))
            .child(text(|| t!("naming.title")).text_center().mb(px(20.0)).text_size(px(21.0)).font_weight(FontWeight::SEMIBOLD))
            .child(
                input()
                    .auto_focus(true)
                    .value(move || name.get())
                    .on_change(move |text: &str| name.set(text.to_owned()))
                    .on_submit({
                        let save = save.clone();
                        move |_: &str| save()
                    })
                    .return_key_type(ReturnKeyType::Done)
                    .placeholder(|| t!("common.name"))
                    .placeholder_color(quiet_ink)
                    .label(|| t!("naming.name"))
                    .max_length(100)
                    .h(px(50.0))
                    .rounded(px(25.0))
                    .bg(SHEET_CARD)
                    .px(px(18.0))
                    .text_size(px(16.5))
                    .text_color(INK),
            )
            .child(main_button("common.save", ready, save).mt(px(18.0)))
            .child(own.then(|| {
                plain_button("naming.auto", move || {
                    store::name_tab(&naming.computer, &naming.at, "");
                    leave();
                })
            }))
            // A phone swipes it away.
            .child(on_mac().then(|| plain_button("common.cancel", leave))),
    )
}
