//! Everything there is to do, in one list with a search. The list of
//! computers pulled down opens it.

use std::rc::Rc;

use comet_core::{Source, host::Phase};
use nsh_base::input;
use nsh_core::{GlassEffect, element::{AdaptiveColor, ElementRef, ScrollEvent, untracked}, prelude::*};

use crate::{
    card::Card,
    home,
    overview::ref_of,
    prefs::{self, Look, Prefs},
    settings::Page,
    store::{self, Route},
    ui::*,
    words::t,
};

/// How far the list is pulled for it to open.
const FAR: f32 = 64.0;

/// The commands of the page below.
#[derive(Clone)]
pub struct Home {
    pub card: Signal<Option<Card>>,
    pub setting: Signal<bool>,
    pub page: Signal<Option<Page>>,
    pub needs: Rc<dyn Fn()>,
}

#[derive(Clone, Copy)]
pub struct Palette {
    open: Signal<bool>,
    /// How far the list is pulled, and whether that is enough.
    pull: AnimatedValue,
    armed: Signal<bool>,
    /// A finger is on the list; and how often it scrolled.
    held: Stored<bool>,
    turns: Stored<u32>,
    /// How open it is.
    out: AnimatedValue,
    level: Signal<Level>,
    asked: Signal<String>,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Level {
    #[default]
    Top,
    Tabs,
    Screens,
    Sessions,
    Themes,
}

impl Palette {
    pub fn new() -> Self {
        Self {
            open: signal(false),
            pull: animated_value(0.0),
            armed: signal(false),
            held: stored(false),
            turns: stored(0),
            out: animated_value(0.0),
            level: signal(Level::Top),
            asked: signal(String::new()),
        }
    }

    pub fn hold(self) {
        self.held.with(|h| *h = true);
    }

    pub fn scrolled(self, e: &ScrollEvent, list: &ElementRef) {
        let pulled = (-e.offset.y.0).max(0.0);
        let turn = self.turns.with(|t| {
            *t = t.wrapping_add(1);
            *t
        });
        if pulled > 1.0 {
            // The system brings it back, but not always when what is in it
            // changes meanwhile.
            let list = list.clone();
            spawn(async move {
                timer(std::time::Duration::from_millis(400)).await;
                if self.turns.get() == turn && !self.held.get() {
                    list.scroll_to_offset(px(0.0), true);
                }
            });
        }
        self.pull.set(pulled);
        // A little back is still meant.
        let enough = pulled > if self.armed.get_untracked() { FAR - 14.0 } else { FAR };
        if enough != self.armed.get_untracked() {
            if enough {
                buzz();
            }
            self.armed.set(enough);
        }
    }

    pub fn let_go(self) {
        self.held.with(|h| *h = false);
        if self.armed.get_untracked() {
            self.show();
        }
    }

    pub fn show(self) {
        self.level.set(Level::Top);
        self.asked.set(String::new());
        self.open.set(true);
        self.out.spring(1.0, spring(0.38, 0.84));
    }

    fn hide(self) {
        dismiss_keyboard();
        store::owned(async move {
            self.out.spring(0.0, spring(0.26, 1.0)).await;
            self.open.set(false);
        });
    }
}

#[derive(Clone, PartialEq)]
enum Mark {
    Plain,
    More,
    On(bool),
}

#[derive(Clone)]
struct Item {
    /// The key of its heading, or nothing.
    group: &'static str,
    name: String,
    /// To the right, quieter.
    hint: String,
    mark: Mark,
    /// What else it is found by.
    words: &'static str,
    run: Rc<dyn Fn(Palette)>,
}

fn item(group: &'static str, name: impl Into<String>, words: &'static str, run: impl Fn() + 'static) -> Item {
    let run = move |palette: Palette| {
        palette.hide();
        run();
    };
    Item { group, name: name.into(), hint: String::new(), mark: Mark::Plain, words, run: Rc::new(run) }
}

fn more(name: &'static str, words: &'static str, to: Level) -> Item {
    let run = move |palette: Palette| {
        palette.asked.set(String::new());
        palette.level.set(to);
    };
    Item { group: "", name: t!(name), hint: String::new(), mark: Mark::More, words, run: Rc::new(run) }
}

/// Stays open, to see it change.
fn switch(group: &'static str, name: &'static str, words: &'static str, on: bool, set: impl Fn(&mut Prefs) + 'static) -> Item {
    let run = move |_: Palette| {
        buzz();
        prefs::change(&set);
    };
    Item { group, name: t!(name), hint: String::new(), mark: Mark::On(on), words, run: Rc::new(run) }
}

fn looks(group: &'static str, now: Look, set: impl Fn(&mut Prefs, Look) + Copy + 'static) -> Vec<Item> {
    [("common.as_system", "system auto", Look::Auto), ("common.light", "light", Look::Light), ("common.dark", "dark", Look::Dark)]
        .map(|(name, words, look)| switch(group, name, words, now == look, move |p| set(p, look)))
        .into()
}

fn commands(home: &Home) -> Vec<Item> {
    let computers = store::computers();
    let mut all = Vec::new();
    if computers.iter().any(|c| c.state.sessions.iter().flatten().next().is_some()) {
        all.push(more("palette.go_to_tab", "go tab session", Level::Tabs));
    }
    if computers.iter().any(|c| c.state.phase == Phase::Online && !store::is_here(&c.computer.id)) {
        all.push(more("palette.open_screen", "screen desktop remote", Level::Screens));
    }
    if computers.iter().any(|c| c.state.phase == Phase::Online) {
        all.push(more("palette.new_session", "new session", Level::Sessions));
    }
    for live in computers.iter().filter(|c| c.state.phase == Phase::Off) {
        let (id, card) = (live.computer.id.clone(), home.card);
        all.push(item("", t!("palette.connect", name = live.shown_name()), "connect computer host", move || home::join(&id, card)));
    }
    let (card, setting, page, needs) = (home.card, home.setting, home.page, home.needs.clone());
    all.push(item("", t!("palette.activity"), "activity", move || needs()));
    all.push(item("", t!("common.add_computer"), "add computer host", move || card.set(Some(Card::New))));
    all.push(item("", t!("palette.refresh"), "refresh reload", || {
        for computer in store::computers() {
            store::retry(&computer.computer.id);
            computer.host.refresh();
        }
    }));
    let prefs = prefs::with(Prefs::clone);
    all.extend(looks("common.looks", prefs.look, |p, look| p.look = look));
    all.push(Item { group: "common.terminal", ..more("palette.theme", "theme color", Level::Themes) });
    all.push(switch("common.terminal", "palette.contrast", "contrast", prefs.contrast, |p| p.contrast = !p.contrast));
    all.push(switch("common.terminal", "palette.glide", "cursor smooth glide", prefs.glide, |p| p.glide = !p.glide));
    all.push(switch("common.terminal", "palette.blink", "cursor blink", prefs.blinks, |p| p.blinks = !p.blinks));
    all.push(switch("common.keyboard", "palette.keys", "key bar", prefs.keys, |p| p.keys = !p.keys));
    all.push(switch("common.keyboard", "palette.keeps", "keep keyboard", prefs.keeps, |p| p.keeps = !p.keeps));
    all.push(switch("common.keyboard", "common.haptic", "haptic feedback", prefs.haptic, |p| p.haptic = !p.haptic));
    all.push(item("common.settings", t!("common.settings"), "settings", move || setting.set(true)));
    for to in Page::ALL.iter().copied().flatten().copied() {
        all.push(item("common.settings", t!("palette.setting", name = to.name()), "settings", move || {
            page.set(Some(to));
            setting.set(true);
        }));
    }
    all
}

fn tabs() -> Vec<Item> {
    let computers = store::computers();
    let many = computers.len() > 1;
    let mut all = Vec::new();
    for live in &computers {
        for session in live.state.sessions.iter().flatten() {
            for tab in &session.tabs {
                let at = ref_of(session, tab);
                let shown = home::row_of(live, &live.state.offer.home, session, tab);
                let name = format!("{} {}", shown.title, shown.path);
                let computer = live.computer.id.clone();
                let mut row = item("palette.tabs", name.trim(), "", move || store::push(Route::Pane { computer: computer.clone(), at: at.clone() }));
                row.hint = if many { format!("{} · {}", live.shown_name(), session.name) } else { session.name.clone() };
                all.push(row);
            }
        }
    }
    all
}

fn list(home: &Home, level: Level, asked: &str) -> Vec<Item> {
    let online = || store::computers().into_iter().filter(|c| c.state.phase == Phase::Online);
    let all = match level {
        Level::Top if asked.is_empty() => commands(home),
        // Whoever types looks for a place more often than for a command.
        Level::Top => tabs().into_iter().chain(commands(home)).collect(),
        Level::Tabs => tabs(),
        Level::Screens => online()
            .filter(|c| !store::is_here(&c.computer.id))
            .map(|live| {
                let id = live.computer.id.clone();
                item("palette.screens", live.shown_name(), "", move || store::push(Route::Desk { computer: id.clone() }))
            })
            .collect(),
        Level::Sessions => online()
            .flat_map(|live| {
                let offer = &live.state.offer;
                let has = [
                    (Source::Rex, offer.rex.is_some()),
                    (Source::Tmux, offer.tmux.is_some()),
                    (Source::Herdr, offer.herdr.is_some()),
                ];
                has.into_iter().filter(|(_, has)| *has).map(move |(source, _)| {
                    let id = live.computer.id.clone();
                    let mut row = item("common.new_session", source.name(), "", move || store::new_session(&id, source));
                    row.hint = live.shown_name();
                    row
                })
            })
            .collect(),
        Level::Themes => looks("common.terminal_theme", prefs::with(|p| p.theme), |p, look| p.theme = look),
    };
    let words: Vec<String> = asked.to_lowercase().split_whitespace().map(str::to_owned).collect();
    all.into_iter().filter(|i| fits(&words, &format!("{} {} {} {}", i.name, i.hint, i.words, heading(i.group)))).collect()
}

fn heading(group: &str) -> String {
    if group.is_empty() { String::new() } else { t!(group) }
}

/// All that was typed is in it, in any order.
fn fits(words: &[String], text: &str) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|word| text.contains(word))
}

/// What comes out behind the list as it is pulled.
pub fn hint(palette: Palette) -> impl IntoElement {
    let Palette { pull, armed, open, .. } = palette;
    view()
        .absolute()
        .left_0()
        .right_0()
        .top(move || px(list_edge() + 6.0))
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(
            view()
                .w(px(92.0))
                .h(px(36.0))
                .rounded(px(18.0))
                .overflow_hidden()
                .items_center()
                .justify_center()
                .glass_effect(GlassEffect::Regular)
                .bind_opacity(&pull.interpolate(&[14.0, 46.0], &[0.0, 1.0]))
                .bind_scale(&pull.interpolate(&[14.0, FAR, 150.0], &[0.7, 1.0, 1.06]))
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(BLUE)
                        .opacity(move || if armed.get() || open.get() { 1.0_f32 } else { 0.0 })
                        .transition_opacity()
                        .duration(140.0),
                )
                .child(image(COMMAND).size(px(19.0)).tint_color(move || if armed.get() || open.get() { WHITE } else { BLUE })),
        )
}

pub fn over(palette: Palette, home: Home) -> impl IntoElement {
    when(move || palette.open.get(), move || panel(palette, home.clone()))
}

fn panel(palette: Palette, home: Home) -> impl IntoElement {
    let Palette { out, level, asked, .. } = palette;
    let field: ElementRef = element_ref();
    {
        let field = field.clone();
        spawn(async move { field.focus() });
    }
    let first = home.clone();
    let row = move |item: Item, chosen: bool| {
        let run = item.run.clone();
        view()
            .flex_row()
            .items_center()
            .min_h(px(44.0))
            .mx(px(8.0))
            .px(px(12.0))
            .rounded(px(22.0))
            .when(chosen, |v| v.bg(AdaptiveColor::new(rgba(0x0A5CFF2E), rgba(0x2B7CFF4D))))
            .active(|s| s.bg(PRESSED))
            .role(AccessibilityRole::Button)
            .label(match item.mark {
                Mark::On(true) => t!("palette.chosen", name = item.name),
                _ => item.name.clone(),
            })
            .on_press(move || run(palette))
            .child(text(item.name).number_of_lines(1).flex_1().text_size(px(16.0)))
            .child(text(item.hint).number_of_lines(1).max_w(px(150.0)).ml(px(8.0)).text_size(px(13.5)).text_color(INK3))
            .child(match item.mark {
                Mark::More => icon(NEXT, 14.0, INK3).into_element(),
                Mark::On(true) => icon(CHECK, 17.0, BLUE).into_element(),
                _ => view().into_element(),
            })
    };
    let rows = dynamic(move || {
        let found = list(&home, level.get(), asked.with(|a| a.clone()).trim());
        let mut out: Vec<AnyElement> = Vec::new();
        if found.is_empty() {
            out.push(text(|| t!("palette.none")).mx(px(20.0)).my(px(18.0)).text_size(px(15.0)).text_color(INK2).into_element());
        }
        let mut group = "";
        for (at, item) in found.into_iter().enumerate() {
            if item.group != group {
                group = item.group;
                out.push(
                    text(move || heading(group))
                        .ml(px(20.0))
                        .mt(px(if at == 0 { 4.0 } else { 14.0 }))
                        .mb(px(4.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(INK2)
                        .into_element(),
                );
            }
            out.push(row(item, at == 0).into_element());
        }
        out
    });
    let back = move || {
        asked.set(String::new());
        level.set(Level::Top);
    };
    let bar = view()
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .px(px(12.0))
        .pt(px(12.0))
        .pb(px(8.0))
        .child(
            view()
                .flex_1()
                .h(px(42.0))
                .rounded(px(21.0))
                .bg(FIELD)
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .px(px(13.0))
                .child(
                    when(move || level.get() != Level::Top, move || {
                        view()
                            .role(AccessibilityRole::Button)
                            .label(|| t!("palette.back"))
                            .hit_slop(EdgeInsets { top: px(12.0), bottom: px(12.0), left: px(12.0), right: px(8.0) })
                            .on_press(back)
                            .child(icon(BACK, 17.0, BLUE))
                    })
                    .otherwise(|| icon(SEARCH, 17.0, INK2)),
                )
                .child(
                    input()
                        .element_ref(&field)
                        .value(move || asked.get())
                        .on_change(move |t: &str| asked.set(t.to_owned()))
                        .on_submit(move |_: &str| {
                            let now = asked.get_untracked();
                            if let Some(item) = untracked(|| list(&first, level.get(), now.trim())).into_iter().next() {
                                (item.run)(palette);
                            }
                        })
                        .placeholder(move || t!(match level.get() {
                            Level::Top => "palette.search",
                            Level::Tabs => "palette.search.tabs",
                            Level::Screens => "palette.search.computers",
                            Level::Sessions => "palette.search.sessions",
                            Level::Themes => "palette.search.themes",
                        }))
                        .placeholder_color(quiet_ink)
                        .label(|| t!("palette.search.commands"))
                        .return_key_type(ReturnKeyType::Go)
                        .auto_capitalize(AutoCapitalize::None)
                        .auto_correct(false)
                        .flex_1()
                        .h(px(42.0))
                        .text_size(px(16.5))
                        .text_color(INK),
                ),
        )
        .child(
            view()
                .size(px(42.0))
                .rounded(px(21.0))
                .bg(FIELD)
                .items_center()
                .justify_center()
                .active(|s| s.opacity(0.6))
                .role(AccessibilityRole::Button)
                .label(|| t!("palette.close"))
                .on_press(move || palette.hide())
                .child(icon(CLOSE, 17.0, INK)),
        );
    view()
        .absolute()
        .inset_0()
        .child(
            view()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000047))
                .bind_opacity(&out)
                .on_press(move || palette.hide()),
        )
        .child(
            view()
                .absolute()
                .left(move || px(sides() + 8.0))
                .right(move || px(sides() + 8.0))
                .top(move || px(list_edge()))
                .bottom(move || px((keyboard_height().0 + 8.0).max(safe_area().bottom.0 + 8.0)))
                .rounded(px(30.0))
                .overflow_hidden()
                .bg(SHEET)
                .bind_opacity(&out.interpolate(&[0.0, 0.5], &[0.0, 1.0]))
                .bind_translate_y(&out.interpolate(&[0.0, 1.0], &[-26.0, 0.0]))
                .bind_scale(&out.interpolate(&[0.0, 1.0], &[0.94, 1.0]))
                .child(bar)
                .child(
                    scroll()
                        .flex_1()
                        .child(view().pb(px(12.0)).child(rows)),
                ),
        )
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_typed_is_found_in_any_order() {
        let words = |t: &str| t.split(' ').map(str::to_owned).collect::<Vec<_>>();
        assert!(super::fits(&words("study cat"), "cat Study · work"));
        assert!(super::fits(&[], "anything"));
        assert!(!super::fits(&words("study dog"), "cat Study"));
    }
}
