//! How the agent works at the moment: its model, how long it thinks, what it
//! may do without asking, and how long the conversation is. A row under the
//! line one types in says it in short; pressed, it unfolds upwards, and some
//! of it can be changed there.

use std::{cell::{Cell, RefCell}, f32::consts::PI, rc::Rc, time::Duration};

use comet_core::{
    chat::{
        How, Leave, Mood,
        ask::ask,
        menu::{Menu, Row, given, is_sure, is_sure_of_all, leave_named, menu, stands},
    },
    pane::PaneInput,
};
use comet_term::{Key, Mods, Term};
use tokio::sync::mpsc::UnboundedSender;

use nsh_core::{
    ScrollbarSetting,
    canvas::LineCap,
    element::{AdaptiveColor, ElementRef},
    prelude::*,
};

use comet_screen::nebula::{GAP, INSET, LAST, Nebula, OUT, ROW, TRACK};
use nsh_base::{SliderValue, slider};
use nsh_gpu::GpuViewExt;

use crate::{
    pane::{self, Open},
    store,
    ui::*,
    words::t,
};

const WARN: AdaptiveColor = AdaptiveColor::rgb(0xA34B00, 0xFFAB57);
/// The most it can think, and what that costs.
const MOST: AdaptiveColor = AdaptiveColor::rgb(0x7A4DF0, 0x8E6BFF);
const MOST_INK: AdaptiveColor = AdaptiveColor::rgb(0x6A3BE4, 0xA98DFF);
const UNLIT: AdaptiveColor = AdaptiveColor::rgb(0xC3C5CC, 0x50525A);

/// The name one knows a model by: `claude-opus-5-6` is Opus 5.6.
fn model(id: &str) -> String {
    let id = id.split('[').next().unwrap_or(id);
    if let Some(rest) = id.strip_prefix("claude-") {
        let is_number = |w: &&str| w.bytes().all(|b| b.is_ascii_digit());
        // A number of eight digits is the day it came out.
        let (numbers, words): (Vec<&str>, Vec<&str>) = rest.split('-').filter(|w| w.len() < 8 || !is_number(w)).partition(is_number);
        let words: Vec<String> = words.iter().map(|w| w[..1].to_uppercase() + &w[1..]).collect();
        return format!("{} {}", words.join(" "), numbers.join(".")).trim().to_owned();
    }
    if let Some(rest) = id.strip_prefix("gpt-") {
        // The mark before it says that it is Codex.
        let parts: Vec<String> = rest
            .split('-')
            .filter(|w| *w != "codex")
            .map(|w| if w.starts_with(|c: char| c.is_ascii_alphabetic()) && !["mini", "nano"].contains(&w) { w[..1].to_uppercase() + &w[1..] } else { w.to_owned() })
            .collect();
        return format!("GPT-{}", parts.join(" "));
    }
    id.to_owned()
}

/// How many of five bars are lit, and the key of the word for it.
fn effort(id: &str) -> Option<(usize, &'static str)> {
    Some(match id {
        "none" => (0, "how.level.none"),
        "minimal" => (1, "how.level.minimal"),
        "low" => (1, "how.level.low"),
        "medium" => (2, "how.level.medium"),
        "high" => (3, "how.level.high"),
        "xhigh" => (4, "how.level.xhigh"),
        "max" => (5, "how.level.max"),
        _ => return None,
    })
}

/// Its sign, and the keys of its name in one word, in full, and of what it
/// means.
fn leave(of: Leave) -> (ImageAsset, &'static str, &'static str, &'static str) {
    match of {
        Leave::Ask => (LEAVE_ASK, "how.ask", "how.ask.full", "how.ask.means"),
        Leave::Edits => (PEN, "how.edits", "how.edits.full", "how.edits.means"),
        Leave::Plan => (LEAVE_PLAN, "how.plan", "how.plan.full", "how.plan.means"),
        Leave::Auto => (LEAVE_AUTO, "how.auto", "how.auto.full", "how.auto.means"),
        Leave::Read => (EYE, "how.read", "how.read", "how.read.means"),
        Leave::All => (LEAVE_ALL, "how.all", "how.all", "how.all.means"),
    }
}

/// What it means for this agent.
fn means(of: Leave, is_codex: bool) -> &'static str {
    match of {
        Leave::Edits if is_codex => "how.edits.codex",
        Leave::Read if is_codex => "how.read.codex",
        Leave::Auto => "how.auto.model",
        _ => leave(of).3,
    }
}

/// Whether Claude Code, on its way from one to another, asks less than in
/// either, or could have come to a question that the same keys say yes to.
/// `all`: it may have that one, too.
fn is_risky(now: Leave, to: Leave, all: bool) -> bool {
    use Leave::*;
    const ROUND: [Leave; 5] = [Ask, Edits, Plan, All, Auto];
    let Some(at) = ROUND.iter().position(|l| *l == now) else { return true };
    let through = ROUND.iter().cycle().skip(at + 1).take_while(|l| **l != to).any(|l| *l == All);
    through && all && now != All || matches!((now, to), (Ask | Plan, Ask | Plan) | (Edits, Ask))
}

/// 308127 is 308K.
fn short(tokens: u64) -> String {
    match tokens {
        0..1000 => tokens.to_string(),
        1000..999_500 => format!("{}K", (tokens + 500) / 1000),
        _ => format!("{:.1}M", tokens as f64 / 1e6),
    }
}

fn share(how: &How) -> Option<f32> {
    let (used, room) = (how.used?, how.room.filter(|r| *r > 0)?);
    Some((used as f32 / room as f32).clamp(0.0, 1.0))
}

fn bars(lit: usize, size: f32) -> View {
    view().flex_row().items_end().gap(px(1.6 * size)).h(px(12.0 * size)).child(
        (0..5)
            .map(|at| {
                view()
                    .w(px(2.6 * size))
                    .h(px((4.0 + 2.0 * at as f32) * size))
                    .rounded(px(1.3 * size))
                    .bg(if at < lit { INK } else { UNLIT })
            })
            .collect::<Vec<_>>(),
    )
}

fn ring(share: f32) -> impl IntoElement {
    let ink = if share > 0.8 { WARN } else { INK2 };
    canvas(move || {
        let painter = Painter::new().line_cap(LineCap::Round).line_width(2.6);
        let painter = painter.stroke_color(color(UNLIT)).begin_path().arc(10.0, 10.0, 7.6, 0.0, 2.0 * PI).stroke();
        if share < 0.01 {
            return painter;
        }
        painter.stroke_color(color(ink)).begin_path().arc(10.0, 10.0, 7.6, -PI / 2.0, -PI / 2.0 + share * 2.0 * PI).stroke()
    })
    .size(px(20.0))
}

fn mark(open: &Open, size: f32) -> impl IntoElement + use<> {
    let glyph = Glyph::of(Some(&pane::agent_of(open)));
    let ink = if glyph == Glyph::Claude { AdaptiveColor::rgb(0xD9562C, 0xEC7248) } else { INK };
    icon(glyph.icon(), size, ink)
}

/// The row in short; a tap unfolds the rest. `tight`: two buttons follow it.
pub fn row(ways: &Ways, tight: Rc<dyn Fn() -> bool>) -> impl IntoElement + use<> {
    let (ways, open, how, level) = (ways.clone(), ways.open.clone(), ways.how, ways.level);
    let words = |line: String, ink: AdaptiveColor| text(line).number_of_lines(1).text_size(px(14.5)).text_color(ink);
    let tight = computed(move || tight());
    dynamic(move || {
        let how = how.get();
        if how == How::default() {
            return view().flex_1();
        }
        let level = level.get().as_deref().and_then(effort);
        let of = how.leave.map(leave);
        let ink = if how.leave == Some(Leave::All) { WARN } else { INK };
        if ways.shown.get() {
            let ways = ways.clone();
            return view()
                .flex_1()
                .flex_row()
                .items_center()
                .h(px(44.0))
                .gap(px(6.0))
                .role(AccessibilityRole::Button)
                .label(|| t!("how.hide"))
                .active(|s| s.opacity(0.5))
                .on_press(move || ways.turn(false))
                .child(icon(DOWN, 15.0, INK2))
                .child(words(t!("how.hide"), INK2).font_weight(FontWeight::MEDIUM));
        }
        let mut said: Vec<String> = how.model.iter().map(|m| model(m)).collect();
        said.extend(level.map(|(_, word)| t!("how.short.level", level = t!(word))));
        said.extend(of.map(|o| t!(o.2)));
        said.extend(how.used.map(|n| t!("how.short.context", used = short(n))));
        // On a narrow phone the two buttons leave room for the words alone;
        // what unfolds has the rest.
        let roomy = !tight.get() || win().width.0 >= 390.0;
        view()
            .flex_1()
            .flex_row()
            .items_center()
            .h(px(44.0))
            .gap(px(12.0))
            .role(AccessibilityRole::Button)
            .label(t!("how.short", all = said.join(&*t!("how.short.comma"))))
            .active(|s| s.opacity(0.5))
            .on_press({
                let ways = ways.clone();
                move || ways.turn(!ways.shown.get_untracked())
            })
            .child(how.model.as_deref().map(|id| {
                view()
                    .flex_row()
                    .items_center()
                    .flex_shrink(1.0)
                    .gap(px(5.0))
                    .child(mark(&open, 18.0))
                    .child(words(model(id), INK).flex_shrink(1.0).font_weight(FontWeight::SEMIBOLD))
                    .child(level.filter(|_| roomy).map(|(lit, _)| bars(lit, 1.0).flex_shrink(0.0).ml(px(2.0))))
            }))
            .child(of.map(|(sign, word, ..)| {
                view()
                    .flex_row()
                    .items_center()
                    .flex_shrink(0.0)
                    .gap(px(4.0))
                    .child(roomy.then(|| icon(sign, 18.0, ink)))
                    .child(words(t!(word), ink).font_weight(FontWeight::MEDIUM))
            }))
            // The gap before it is enough.
            .child(view().flex_1().ml(px(-12.0)))
            .child((!tight.get()).then_some(()).and_then(|()| {
                let sign = match share(&how) {
                    Some(part) => ring(part).into_element(),
                    None => text(short(how.used?)).text_size(px(13.0)).text_color(INK2).tabular_nums().into_element(),
                };
                Some(view().flex_shrink(0.0).child(sign))
            }))
    })
}

type Wire = Option<UnboundedSender<PaneInput>>;

/// The row and what unfolds over it, for one conversation.
#[derive(Clone)]
pub struct Ways {
    open: Open,
    how: Memo<How>,
    mood: Memo<Mood>,
    pub shown: Signal<bool>,
    /// Asked once more before the conversation is made short.
    sure: Signal<bool>,
    /// What is on its way: what was pressed.
    doing: Signal<Option<&'static str>>,
    /// The level it is to have, and the one it had when that was asked for:
    /// shown until its own record says something else.
    aim: Signal<Option<(usize, Option<String>)>>,
    level: Memo<Option<String>>,
    /// The models of Claude Code are shown, to choose one.
    picking: Signal<bool>,
    /// What it may do is shown, to choose of that.
    granting: Signal<bool>,
    /// Asked once more before Codex may do everything.
    all: Signal<bool>,
    /// What its record says that it may do.
    told: Memo<Option<Leave>>,
    /// What is filled of the track, and the knob on it.
    track: ElementRef,
    knob: ElementRef,
    /// The list that is open on the screen of an agent.
    menu: Signal<Option<Menu>>,
    /// Where keys for that list go, and whether the page is still there: for
    /// when it has gone, and its signals with it.
    listing: Rc<RefCell<Wire>>,
    alive: Rc<Cell<bool>>,
    /// Around all that grows.
    pub frame: ElementRef,
}

impl Ways {
    pub fn new(open: &Open, mood: Memo<Mood>) -> Self {
        let talk = open.talk;
        let told = computed(move || talk.with(|t| t.as_ref().and_then(|t| t.how.leave)));
        let (seen, granted) = (open.room.stands, open.room.granted);
        // Not followed: all of this would be made anew with it.
        let codex = Glyph::of(Some(&untracked(|| pane::agent_of(open)))) == Glyph::Codex;
        let how = computed(move || {
            let how = talk.with(|t| t.as_ref().map(|t| t.how.clone()).unwrap_or_default());
            // The screen knows it before the record does.
            let leave = match (seen.get(), granted.get()) {
                (Some(may), _) if !codex => Some(may),
                (_, Some((may, was))) if was == how.leave => Some(may),
                _ => how.leave,
            };
            How { leave, ..how }
        });
        let aim = signal(None::<(usize, Option<String>)>);
        let ways = Self {
            open: open.clone(),
            how,
            aim,
            level: computed(move || {
                let now = how.with(|h| h.effort.clone());
                match aim.get() {
                    Some((at, was)) if was == now => Some(EFFORTS[at].to_owned()),
                    _ => now,
                }
            }),
            picking: signal(false),
            granting: signal(false),
            all: signal(false),
            told,
            track: element_ref(),
            knob: element_ref(),
            mood,
            shown: signal(false),
            sure: signal(false),
            doing: signal(None),
            menu: signal(None),
            listing: Rc::default(),
            alive: Rc::new(Cell::new(true)),
            frame: element_ref(),
        };
        // A list left open would take the next words for a choice.
        let left = ways.clone();
        cleanup(move || {
            left.alive.set(false);
            if let Some(wire) = left.listing.take() {
                put_away(left.open.term.clone(), wire);
            }
        });
        ways
    }

    fn have(&self, menu: Option<Menu>) {
        *self.listing.borrow_mut() = menu.as_ref().and_then(|_| self.open.input.get_untracked());
        self.menu.set(menu);
    }

    /// Closes the list, there and here.
    fn close(&self) {
        if let Some(wire) = self.listing.take() {
            put_away(self.open.term.clone(), wire);
        }
        self.have(None);
    }

    fn grow(&self) {
        self.frame.animate_layout(moves(0.38, 0.88));
    }

    pub fn turn(&self, on: bool) {
        if self.shown.get_untracked() == on {
            return;
        }
        buzz();
        if on {
            dismiss_keyboard();
        }
        self.grow();
        self.shown.set(on);
        self.sure.set(false);
        self.picking.set(false);
        self.granting.set(false);
        self.all.set(false);
        if self.menu.with_untracked(Option::is_some) {
            self.close();
        }
    }

    /// Unfolds, at the models if there are any to choose.
    pub fn show(&self, models: bool) {
        self.turn(true);
        if models {
            self.models();
        }
    }

    /// Shows what it may be allowed.
    pub fn leaves(&self) {
        self.turn(true);
        if self.doing.with_untracked(Option::is_none) {
            buzz();
            self.grow();
            self.all.set(false);
            self.granting.set(true);
        }
    }

    /// Has the agent work by another of them.
    fn grant(&self, to: Leave) {
        let now = self.how.with_untracked(|h| h.leave);
        let is_codex = Glyph::of(Some(&pane::agent_of(&self.open))) == Glyph::Codex;
        let back = || {
            self.grow();
            self.granting.set(false);
            self.all.set(false);
        };
        if now == Some(to) {
            return back();
        }
        let has_all = self.open.room.withheld.with_untracked(|w| !w.contains(&Leave::All));
        let waits = match now {
            // Codex goes to a plan, or from it, only between its turns.
            _ if is_codex => to == Leave::Plan || now == Some(Leave::Plan),
            Some(now) => is_risky(now, to, has_all),
            None => true,
        };
        if waits && self.mood.get_untracked() != Mood::Idle {
            return store::notice(t!("how.waits.this"));
        }
        if !self.hears() {
            return;
        }
        let Some(wire) = self.open.input.get_untracked() else { return };
        // Codex asks that, too, and is answered for the person.
        if is_codex && to == Leave::All && !self.all.get_untracked() {
            self.grow();
            return self.all.set(true);
        }
        buzz();
        back();
        self.doing.set(Some("leave"));
        let ways = self.clone();
        store::owned(async move {
            let open = &ways.open;
            let done = if is_codex { leave_codex(open, &wire, to).await } else { leave_claude(&open.term, &wire, to).await };
            if done.is_err() && is_codex {
                put_away(open.term.clone(), wire);
            }
            if !ways.alive.get() {
                return;
            }
            ways.doing.set(None);
            match done {
                Ok(()) if is_codex => open.room.granted.set(Some((to, ways.told.get_untracked()))),
                Ok(()) => open.room.stands.set(Some(to)),
                // It may have gone half of the way.
                Err(None) => match stands(&open.term.screen_text()).filter(|l| !is_codex && Some(*l) != now) {
                    Some(l) => store::notice(t!("how.missed.now", name = t!(leave(l).2))),
                    None => store::notice(t!("how.missed")),
                },
                Err(Some(why)) => {
                    if !is_codex {
                        open.room.withheld.update(|w| {
                            if !w.contains(&to) {
                                w.push(to);
                            }
                        });
                    }
                    store::notice(why);
                }
            }
        });
    }

    /// Whether its agent would take words now. Says why not.
    fn hears(&self) -> bool {
        let asks = self.open.ask.with_untracked(Option::is_some)
            || self.open.talk.with_untracked(|t| t.as_ref().is_some_and(|t| crate::chat::pending(t).is_some()));
        let why = match () {
            () if self.doing.with_untracked(Option::is_some) => return false,
            () if self.open.input.with_untracked(Option::is_none) => "common.not_yet",
            () if asks => "how.answer",
            () => return true,
        };
        store::notice(t!(why));
        false
    }

    /// Types a command of Claude Code that sets something, and sees to it
    /// that it is done.
    fn set(&self, word: &'static str, command: String, done: &'static str, there: impl Fn(&How) -> bool + 'static) {
        if self.how.with_untracked(|h| there(h)) || !self.hears() {
            self.aim.set(None);
            return;
        }
        buzz();
        self.doing.set(Some(word));
        let (ways, how) = (self.clone(), self.how);
        let count = move |screen: &str, words: &[&str]| words.iter().map(|w| screen.matches(w).count()).sum::<usize>();
        const FAILED: [&str; 4] = ["Unable to validate", "Kept model as", "Couldn't set", "Not applied"];
        let old = self.open.term.screen_text();
        let (was, failed) = (count(&old, &[done]), count(&old, &FAILED));
        let wire = self.open.input.get_untracked();
        self.open.say(&command);
        store::owned(async move {
            let (mut well, mut sure) = (false, false);
            for _ in 0..80 {
                timer(Duration::from_millis(125)).await;
                let screen = ways.open.term.screen_text();
                if is_sure(&screen) {
                    if !sure {
                        sure = true;
                        let _ = wire.as_ref().map(|w| w.send(PaneInput::Bytes(b"\r".to_vec())));
                    }
                    continue;
                }
                if ways.alive.get() && how.with_untracked(|h| there(h)) || count(&screen, &[done]) > was {
                    well = true;
                    break;
                }
                if count(&screen, &FAILED) > failed {
                    break;
                }
            }
            if !ways.alive.get() {
                return;
            }
            ways.doing.set(None);
            if !well {
                ways.miss(t!("how.missed"));
            }
        });
    }

    /// It has not the level that was asked for.
    fn miss(&self, why: impl Into<String>) {
        self.glide(0.32, 0.82);
        self.aim.set(None);
        store::notice(why.into());
    }

    /// The knob is at another level, the finger still on it.
    fn slide(&self, at: usize) {
        buzz();
        self.glide(0.26, 0.86);
        let now = self.how.with_untracked(|h| h.effort.clone());
        self.aim.set(Some((at.min(EFFORTS.len() - 1), now)));
    }

    /// The finger let go of it there.
    fn drop_at(&self, at: usize) {
        let id = EFFORTS[at.min(EFFORTS.len() - 1)];
        if Glyph::of(Some(&pane::agent_of(&self.open))) == Glyph::Claude {
            return self.set("level", format!("/effort {id}"), "Set effort level to", move |h| h.effort.as_deref() == Some(id));
        }
        if self.how.with_untracked(|h| h.effort.as_deref() == Some(id)) {
            return self.aim.set(None);
        }
        if self.mood.get_untracked() != Mood::Idle {
            return self.miss(t!("how.waits"));
        }
        let wire = self.open.input.get_untracked();
        let (true, Some(wire)) = (self.hears(), wire) else { return self.aim.set(None) };
        self.doing.set(Some("level"));
        self.open.say("/model");
        let ways = self.clone();
        store::owned(async move {
            let term = ways.open.term.clone();
            let done = level_of_codex(&term, &wire, id).await;
            if done.is_err() {
                put_away(term, wire);
            }
            if !ways.alive.get() {
                return;
            }
            ways.doing.set(None);
            if let Err(why) = done {
                ways.miss(why);
            }
        });
    }

    fn glide(&self, response: f32, damping: f32) {
        self.track.animate_layout(moves(response, damping));
        self.knob.animate_layout(moves(response, damping));
    }

    /// Shows the models there are.
    fn models(&self) {
        match Glyph::of(Some(&pane::agent_of(&self.open))) {
            Glyph::Claude if self.doing.with_untracked(Option::is_none) => {
                buzz();
                self.grow();
                self.picking.set(true);
            }
            Glyph::Codex => self.list(),
            _ => {}
        }
    }

    /// Opens a list on the screen of Codex and has it here.
    fn list(&self) {
        if self.mood.get_untracked() != Mood::Idle {
            return store::notice(t!("how.waits"));
        }
        if self.hears() {
            self.open.say("/model");
            self.follow("list", true);
        }
    }

    /// Takes a row of it; there may be another list after that.
    fn take(&self, row: &Row) {
        if self.doing.with_untracked(Option::is_some) {
            return;
        }
        // What is on the screen now has to be what was pressed.
        let there = menu(&self.open.term.screen_text());
        if there.is_none() || there != self.menu.get_untracked() {
            self.grow();
            self.have(there);
            return store::notice(t!("how.list_changed"));
        }
        self.open.bytes(row.number.to_string().into_bytes());
        self.follow("row", false);
    }

    /// Waits until the screen has another list than now, or none.
    fn follow(&self, word: &'static str, first: bool) {
        buzz();
        self.doing.set(Some(word));
        let (ways, was) = (self.clone(), self.menu.get_untracked());
        store::owned(async move {
            let now = other(&ways.open.term, &was).await;
            if !ways.alive.get() {
                return;
            }
            ways.doing.set(None);
            if first && now.is_none() || !first && now == was {
                store::notice(t!("how.missed"));
            }
            if !ways.shown.get_untracked() {
                ways.have(now);
                return ways.close();
            }
            ways.grow();
            ways.have(now);
        });
    }

    fn shorten(&self) {
        if self.mood.get_untracked() != Mood::Idle {
            store::notice(t!("how.compact.waits"));
        } else if self.hears() {
            self.open.say("/compact");
            self.turn(false);
        }
    }

    /// Whether words would go into a list and not to the agent. One that was
    /// left open, by whomever, is shown.
    pub fn is_busy(&self) -> bool {
        let there = menu(&self.open.term.screen_text());
        if there.is_some() && self.listing.borrow().is_none() {
            self.turn(true);
            self.have(there);
        }
        self.doing.with_untracked(Option::is_some) || self.menu.with_untracked(Option::is_some)
    }
}

/// The list on the screen once it is another than this one, or none.
async fn other(term: &Term, was: &Option<Menu>) -> Option<Menu> {
    for _ in 0..50 {
        timer(Duration::from_millis(100)).await;
        if menu(&term.screen_text()) != *was {
            // It may be drawn in more than one go.
            timer(Duration::from_millis(120)).await;
            return menu(&term.screen_text());
        }
    }
    was.clone()
}

/// Goes through the lists of Codex, open or about to be, to a level of the
/// model it has. Says why it could not.
async fn level_of_codex(term: &Term, wire: &UnboundedSender<PaneInput>, id: &str) -> Result<(), String> {
    const LOST: &str = "how.missed";
    let press = |row: &Row| wire.send(PaneInput::Bytes(row.number.to_string().into_bytes())).map_err(|_| t!(LOST));
    let models = other(term, &None).await;
    press(models.as_ref().and_then(|m| m.rows.iter().find(|r| r.current)).ok_or_else(|| t!(LOST))?)?;
    let mut levels = other(term, &models).await;
    // The highest ones are behind another row.
    for _ in 0..2 {
        let rows = levels.as_ref().filter(|m| m.title.contains("Reasoning")).map(|m| &m.rows[..]).ok_or_else(|| t!(LOST))?;
        if let Some(row) = rows.iter().find(|r| level_named(&r.name) == Some(id)) {
            press(row)?;
            return if other(term, &levels).await == levels { Err(t!(LOST)) } else { Ok(()) };
        }
        let Some(more) = rows.iter().find(|r| r.name.starts_with("More reasoning")) else { break };
        press(more)?;
        levels = other(term, &levels).await;
    }
    Err(t!("how.level.missing", level = effort(id).map(|e| t!(e.1)).unwrap_or_default()))
}

/// The level by the name it has in the lists of Codex.
fn level_named(name: &str) -> Option<&'static str> {
    Some(match name {
        "Low" => "low",
        "Medium" => "medium",
        "High" => "high",
        "Extra high" => "xhigh",
        "Max" => "max",
        _ => return None,
    })
}

/// Until the screen says this of what the agent may do.
async fn until(term: &Term, there: impl Fn(Option<Leave>) -> bool) -> Option<Option<Leave>> {
    for _ in 0..40 {
        timer(Duration::from_millis(80)).await;
        let now = stands(&term.screen_text());
        if there(now) {
            return Some(now);
        }
    }
    None
}

/// Shift and Tab take Claude Code from one to the next; which there are
/// depends on how it was started. Says why it could not, if that is known.
async fn leave_claude(term: &Term, wire: &UnboundedSender<PaneInput>, to: Leave) -> Result<(), Option<String>> {
    let first = stands(&term.screen_text()).ok_or(None)?;
    let mut now = first;
    for _ in 0..6 {
        let screen = term.screen_text();
        // Where it asks, the same keys say yes.
        if ask(&screen).is_some() || stands(&screen) != Some(now) {
            return Err(None);
        }
        let _ = wire.send(PaneInput::Bytes(term.encode_key(Key::Tab, Mods::SHIFT, None)));
        now = until(term, |l| l.is_some_and(|l| l != now)).await.flatten().ok_or(None)?;
        if now == to {
            return Ok(());
        }
        if now == first {
            return Err(Some(match to {
                Leave::All => t!("how.all.restart"),
                _ => t!("how.missing", name = t!(leave(to).2)),
            }));
        }
    }
    Err(None)
}

/// Codex has a list for it, and Shift and Tab to plan.
async fn leave_codex(open: &Open, wire: &UnboundedSender<PaneInput>, to: Leave) -> Result<(), Option<String>> {
    let term = &open.term;
    let plans = stands(&term.screen_text()) == Some(Leave::Plan);
    if plans != (to == Leave::Plan) {
        let _ = wire.send(PaneInput::Bytes(term.encode_key(Key::Tab, Mods::SHIFT, None)));
        until(term, |l| (l == Some(Leave::Plan)) != plans).await.ok_or(None)?;
    }
    if to == Leave::Plan {
        return Ok(());
    }
    let press = |row: &Row| wire.send(PaneInput::Bytes(row.number.to_string().into_bytes())).map_err(|_| None);
    open.say("/permissions");
    let list = other(term, &None).await;
    let rows = list.as_ref().filter(|m| m.title.ends_with("Permissions")).map(|m| &m.rows[..]).ok_or(None)?;
    let row = rows.iter().find(|r| leave_named(&r.name) == Some(to)).ok_or_else(|| Some(t!("how.missing.codex", name = t!(leave(to).2))))?;
    press(row)?;
    // Only its own word for it counts, or that it was so before.
    let mut sure = false;
    for _ in 0..50 {
        timer(Duration::from_millis(100)).await;
        let screen = term.screen_text();
        if is_sure_of_all(&screen) {
            if to == Leave::All && !sure {
                sure = true;
                let _ = wire.send(PaneInput::Bytes(b"1".to_vec()));
            }
        } else if menu(&screen).is_none() && (row.current || given(&screen) == Some(to)) {
            return Ok(());
        }
    }
    Err(None)
}

/// Closes the lists of an agent, one after the other. The page may be gone by
/// then.
fn put_away(term: Term, wire: UnboundedSender<PaneInput>) {
    store::owned(async move {
        for _ in 0..4 {
            let screen = term.screen_text();
            if menu(&screen).is_none() && !is_sure_of_all(&screen) {
                return;
            }
            let escape = term.encode_key(Key::Escape, Mods::empty(), None);
            if wire.send(PaneInput::Bytes(escape)).is_err() {
                return;
            }
            timer(Duration::from_millis(350)).await;
        }
    });
}

const MODELS: [(&str, &str); 4] = [("opus", "Opus"), ("fable", "Fable"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// How long it thinks, by a knob on a track full of stars, and the model it has.
/// The last step is a round of its own; there the track goes on to it.
fn power(ways: &Ways) -> impl IntoElement + use<> {
    let (level, doing, how) = (ways.level, ways.doing, ways.how);
    let last = EFFORTS.len() - 1;
    // Codex takes no command while it works.
    let (mood, codex) = (ways.mood, Glyph::of(Some(&pane::agent_of(&ways.open))) == Glyph::Codex);
    let waits = computed(move || codex && mood.get() != Mood::Idle);
    let at = computed(move || level.get().and_then(|l| EFFORTS.iter().position(|e| *e == l)).unwrap_or(0));
    let most = computed(move || at.get() == last);
    let word = move || effort(EFFORTS[at.get()]).map(|e| t!(e.1)).unwrap_or_default();
    let part = move || (at.get() as f32 / (last - 1) as f32).min(1.0);
    // Where the track ends, and the steps on it.
    let rest = LAST + GAP;
    let ends = move || px(if most.get() { 0.0 } else { rest });
    let (moved, let_go, to) = (ways.clone(), ways.clone(), ways.clone());
    let place = |v: &SliderValue| v.end().round() as usize;
    let dots = (0..last)
        .map(|dot| {
            view().size(px(5.0)).rounded(px(2.5)).opacity(move || if dot == at.get() || at.get() >= 3 { 0.0_f32 } else { 1.0 }).bg(move || {
                if dot < at.get() { AdaptiveColor::new(rgba(0xFFFFFF73), rgba(0xFFFFFF73)) } else { AdaptiveColor::rgb(0x7C7C82, 0x9A9AA0) }
            })
        })
        .collect::<Vec<_>>();
    let layer = || view().absolute().top(px(0.0)).left(px(0.0)).bottom(px(0.0)).flex_row().items_center().pointer_events(PointerEvents::None);
    let head = view()
        .items_center()
        .justify_center()
        .min_h(px(52.0))
        .active(|s| s.opacity(0.5))
        .role(AccessibilityRole::Button)
        .label(|| t!("common.change_model"))
        .on_press(move || to.models())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(text(|| t!("how.thinking")).text_size(px(15.0)).text_color(INK2))
                .child(
                    text(word)
                        .text_size(px(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || if most.get() { MOST_INK } else { TINTED }),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .mt(px(2.0))
                .child(mark(&ways.open, 13.0))
                .child(
                    text(move || {
                        let name = how.with(|h| h.model.as_deref().map(model)).unwrap_or_default();
                        match at.get() {
                            _ if doing.get().is_some() => t!("how.changing"),
                            _ if waits.get() => t!("how.model.waits", name = name),
                            4 => t!("how.model.most", name = name),
                            3 => t!("how.model.high", name = name),
                            _ => name,
                        }
                    })
                    .number_of_lines(1)
                    .text_size(px(13.5))
                    .text_color(INK2),
                )
                .child(icon(NEXT, 11.0, INK3)),
        );
    let track = view()
        .h(px(ROW))
        .mx(px(4.0))
        .mt(px(18.0))
        .mb(px(12.0))
        // What is seen; the knob one drags is over it and has no looks.
        .child(
            layer().right(px(0.0)).element_ref(&ways.track).child(
                view()
                    .absolute()
                    .left(px(0.0))
                    .style_with(move |s| s.right(ends()))
                    .h(px(TRACK))
                    .top(px((ROW - TRACK) / 2.0))
                    .rounded(px(TRACK / 2.0))
                    .bg(AdaptiveColor::new(rgba(0x1B1B1E14), rgba(0xFFFFFF1C)))
                    .flex_row()
                    .child(
                        view()
                            .h(px(TRACK))
                            .w(px(INSET))
                            .style_with(move |s| s.flex_grow(part()))
                            .rounded(px(TRACK / 2.0))
                            .bg(move || if most.get() { AdaptiveColor::rgb(0x5A28C0, 0x5A28C0) } else { BLUE }),
                    )
                    .child(view().w(px(INSET)).style_with(move |s| s.flex_grow(1.0 - part()))),
            ),
        )
        .child(
            gpu_view()
                .renderer(Nebula::default)
                .prop("at", move || serde_json::Value::from(at.get()))
                .prop("still", serde_json::Value::from(reduce_motion()))
                .absolute()
                .left(px(-OUT))
                .right(px(-OUT))
                .top(px(-OUT))
                .h(px(ROW + 2.0 * OUT))
                .pointer_events(PointerEvents::None),
        )
        .child(layer().right(px(rest)).px(px(INSET - 2.5)).justify_between().child(dots))
        .child(
            layer().right(px(0.0)).child(
                view()
                    .absolute()
                    .right(px(0.0))
                    .top(px((ROW - LAST) / 2.0))
                    .size(px(LAST))
                    .rounded(px(LAST / 2.0))
                    .items_center()
                    .justify_center()
                    .bg(AdaptiveColor::rgb(0xFFFFFF, 0x46464B))
                    .shadow_sm()
                    .opacity(move || if most.get() { 0.0_f32 } else { 1.0 })
                    .child(icon(STAR, 19.0, INK2)),
            ),
        )
        .child(
            layer()
                .element_ref(&ways.knob)
                .style_with(move |s| s.right(if most.get() { px((LAST - ROW) / 2.0) } else { px(rest) }))
                .child(view().w(px(INSET - ROW / 2.0)).style_with(move |s| s.flex_grow(part())))
                .child(
                    view()
                        .size(px(ROW))
                        .flex_shrink(0.0)
                        .rounded(px(ROW / 2.0))
                        .items_center()
                        .justify_center()
                        .bg(AdaptiveColor::rgb(0xFFFFFF, 0xFFFFFF))
                        .shadow_sm()
                        .child(when(move || most.get(), || icon(STAR, 21.0, MOST))),
                )
                .child(view().style_with(move |s| s.w(px(if most.get() { 0.0 } else { INSET - ROW / 2.0 })).flex_grow(1.0 - part()))),
        )
        .child(
            slider()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .min(0.0)
                .max(last as f64)
                .value(move || Some(SliderValue::Single(at.get() as f64)))
                .disabled(move || doing.get().is_some() || waits.get())
                .accessibility_label(move || Some(SharedString::from(t!("how.level.now", level = word()))))
                .track_class("h-[44px] justify-center pl-[26px] pr-[19px]")
                .indicator_class("h-[44px]")
                .thumb_class("size-[44px] rounded-full border-2 border-transparent focus-visible:border-[#0A5CFF]")
                .on_change(move |v: &SliderValue| moved.slide(place(v)))
                .on_change_end(move |v: &SliderValue| let_go.drop_at(place(v))),
        );
    view().child(head).child(track)
}

/// The models of Claude Code.
fn models(ways: &Ways) -> impl IntoElement + use<> {
    let how = ways.how.get();
    let now = how.model.as_deref().map(|m| model(m).to_lowercase()).unwrap_or_default();
    let rows: Vec<_> = MODELS
        .into_iter()
        .map(|(id, word)| {
            let (to, current) = (ways.clone(), now.contains(id));
            choice("how.model", word.to_owned(), current, move || {
                to.grow();
                to.picking.set(false);
                to.set(id, format!("/model {id}"), "Set model to", move |h| h.model.as_deref().is_some_and(|m| model(m).to_lowercase().contains(id)));
            })
        })
        .collect();
    let long = how.used.is_some_and(|n| n > 50_000);
    view().child(rows).child(
        text(move || t!(if long { "how.model.lasts.long" } else { "how.model.lasts" }))
            .px(px(4.0))
            .mt(px(4.0))
            .mb(px(6.0))
            .text_size(px(12.5))
            .line_height(px(18.0))
            .text_color(INK2),
    )
}

/// What it may be allowed, the most careful first.
fn grants(ways: &Ways) -> impl IntoElement + use<> {
    use Leave::*;
    let is_codex = Glyph::of(Some(&pane::agent_of(&ways.open))) == Glyph::Codex;
    let (all, how, withheld) = (ways.all, ways.how, ways.open.room.withheld);
    let some: &[Leave] = if is_codex { &[Read, Plan, Edits, Auto, All] } else { &[Plan, Ask, Edits, Auto, All] };
    let ways = ways.clone();
    let rows = move |ways: &Ways| -> Vec<View> { some
        .iter()
        .map(|&of| {
            let to = ways.clone();
            let (sign, _, name, _) = leave(of);
            let current = how.with_untracked(|h| h.leave) == Some(of);
            let not = !current && withheld.with_untracked(|w| w.contains(&of));
            view()
                .flex_row()
                .items_center()
                .min_h(px(56.0))
                .px(px(4.0))
                .opacity(if not { 0.45_f32 } else { 1.0 })
                .active(|s| s.opacity(0.5))
                .role(AccessibilityRole::Button)
                .label(move || t!(if current { "how.choice.on" } else { "how.choice" }, of = t!("how.permissions"), name = t!(name)))
                .on_press(move || to.grant(of))
                .child(view().w(px(24.0)).items_center().child(icon(sign, 20.0, if of == All { WARN } else { INK })))
                .child(
                    view()
                        .flex_1()
                        .ml(px(9.0))
                        .child(text(move || t!(name)).text_size(px(15.5)).font_weight(if current { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }))
                        .child(text(move || t!(if not { "how.missing.this" } else { means(of, is_codex) })).mt(px(1.0)).text_size(px(13.0)).text_color(INK2)),
                )
                .child(current.then(|| icon(CHECK, 17.0, BLUE)))
        })
        .collect() };
    // The question takes their place: under them it might not be seen.
    dynamic(move || {
        if !all.get() {
            return view().child(rows(&ways)).into_element();
        }
        let (no, yes) = (ways.clone(), ways.clone());
        view()
            .pt(px(4.0))
            .child(again("how.all.sure", "how.all.yes", move || yes.grant(All), move || {
                no.grow();
                no.all.set(false);
            }))
            .into_element()
    })
}

/// One of a list. `of` is the key of what they are.
fn choice(of: &'static str, name: String, current: bool, press: impl Fn() + 'static) -> View {
    view()
        .flex_row()
        .items_center()
        .min_h(px(46.0))
        .px(px(4.0))
        .active(|s| s.opacity(0.5))
        .role(AccessibilityRole::Button)
        .label({
            let name = name.clone();
            move || t!(if current { "how.choice.on" } else { "how.choice" }, of = t!(of), name = name)
        })
        .on_press(press)
        .child(text(name).flex_1().text_size(px(15.5)).font_weight(if current { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }))
        .child(current.then(|| icon(CHECK, 17.0, BLUE)))
}

/// A sign, what it is and means, and something at the end.
fn line(sign: impl IntoElement, words: String, end: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .min_h(px(44.0))
        .px(px(4.0))
        .child(view().w(px(24.0)).items_center().child(sign))
        .child(text(words).flex_1().ml(px(9.0)).text_size(px(14.5)).line_height(px(20.0)))
        .child(end)
}

/// What unfolds between the words and what was said.
pub fn panel(ways: &Ways) -> impl IntoElement + use<> {
    let ways = ways.clone();
    dynamic(move || {
        if !ways.shown.get() {
            return None;
        }
        let of_list = ways.menu.with(Option::is_some) || ways.picking.get() || ways.granting.get() && !ways.all.get();
        let title = ways.menu.with(|m| match m.as_ref().map(|m| &*m.title) {
            Some(t) if t.contains("Reasoning") => "how.level.choose",
            Some(t) if t.ends_with("Permissions") => "how.permissions.choose",
            None if ways.granting.get() => "how.permissions.choose",
            _ => "how.model.choose",
        });
        // A phone on its side has little room.
        let high = {
            let long = ways.menu;
            move || {
                let room = win().height.0 - top_edge() - safe_area().bottom.0 - 210.0;
                if long.with(Option::is_some) { room.min(46.0 * 7.5) } else { room }.max(120.0)
            }
        };
        let inner = ways.clone();
        let body = dynamic(move || match inner.menu.get() {
            Some(menu) => listed(&inner, menu).into_element(),
            None if inner.picking.get() => models(&inner).into_element(),
            None if inner.granting.get() => grants(&inner).into_element(),
            None => settings(&inner).into_element(),
        });
        Some(
            view()
                .pt(px(6.0))
                .child(of_list.then(|| top(&ways, title)))
                .child(
                    scroll()
                        .max_h(move || px(high()))
                        .scrollbar(ScrollbarSetting::Hidden)
                        .child(view().px(px(14.0)).pb(px(6.0)).child(body)),
                )
                // Under it one types.
                .child(view().mx(px(18.0)).h(px(1.0)).bg(AdaptiveColor::new(rgba(0x1B1B1E1F), rgba(0xFFFFFF24)))),
        )
    })
}

fn settings(ways: &Ways) -> impl IntoElement + use<> {
    let (ways, level, how) = (ways.clone(), ways.level, ways.how);
    // The knob stays while the conversation gets longer under the finger.
    let knows = computed(move || level.get().is_some_and(|l| EFFORTS.contains(&&*l)));
    let knob = ways.clone();
    let has = computed(move || how.with(|h| h.model.is_some()));
    view()
        .child(dynamic(move || has.get().then(|| if knows.get() { power(&knob).into_element() } else { only(&knob).into_element() })))
        .child(rest(&ways))
}

/// The model where nothing is known of levels: not every one has them.
fn only(ways: &Ways) -> impl IntoElement + use<> {
    let (doing, how, to) = (ways.doing, ways.how, ways.clone());
    let can = matches!(Glyph::of(Some(&pane::agent_of(&ways.open))), Glyph::Claude | Glyph::Codex);
    let end = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            text(move || if doing.get().is_some() { t!("how.changing") } else { how.with(|h| h.model.as_deref().map(model)).unwrap_or_default() })
                .text_size(px(14.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(INK2),
        )
        .child(can.then(|| icon(NEXT, 13.0, INK3)));
    line(mark(&ways.open, 20.0), t!("how.model"), end)
        .when(can, |v| v.active(|s| s.opacity(0.5)).role(AccessibilityRole::Button).label(|| t!("common.change_model")).on_press(move || to.models()))
}

/// What it may do without asking, and how long the conversation is.
fn rest(ways: &Ways) -> impl IntoElement + use<> {
    let ways = ways.clone();
    dynamic(move || {
        let how = ways.how.get();
        let can = matches!(Glyph::of(Some(&pane::agent_of(&ways.open))), Glyph::Claude | Glyph::Codex);
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(of) = how.leave {
            let (sign, _, name, means) = leave(of);
            let ink = if of == Leave::All { WARN } else { INK };
            let (doing, to) = (ways.doing, ways.clone());
            let end = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(text(move || if doing.get() == Some("leave") { t!("how.changing") } else if can { String::new() } else { t!(means) }).text_size(px(13.0)).text_color(INK2))
                .child(can.then(|| icon(NEXT, 13.0, INK3)));
            rows.push(
                line(icon(sign, 20.0, ink), t!("how.permissions.now", name = t!(name)), end)
                    .when(can, |v| v.active(|s| s.opacity(0.5)).role(AccessibilityRole::Button).label(move || t!("how.permissions.change", name = t!(name))).on_press(move || to.leaves()))
                    .into_element(),
            );
        }
        if let Some(used) = how.used {
            let (sign, words) = match (share(&how), how.room) {
                (Some(part), Some(room)) => (ring(part).into_element(), t!("how.context.of", used = short(used), room = short(room), part = (part * 100.0).round())),
                _ => (icon(SAID, 20.0, INK2).into_element(), t!("how.context", used = short(used))),
            };
            rows.push(shortened(&ways, sign, words).into_element());
        }
        view().child(rows)
    })
}

/// How long the conversation is, and to make it short.
fn shortened(ways: &Ways, sign: AnyElement, words: String) -> impl IntoElement + use<> {
    let ways = ways.clone();
    let sure = ways.sure;
    let ask = ways.clone();
    let press = view()
        .h(px(44.0))
        .px(px(4.0))
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .active(|s| s.opacity(0.5))
        .role(AccessibilityRole::Button)
        .label(|| t!("how.compact"))
        .on_press(move || {
            ask.grow();
            sure.set(!sure.get_untracked());
        })
        .child(icon(SQUEEZE, 17.0, TINTED))
        .child(text(|| t!("how.compact.short")).text_size(px(14.5)).text_color(TINTED));
    view().child(line(sign, words, press)).child(when(move || sure.get(), move || {
        let (no, yes) = (ways.clone(), ways.clone());
        again("how.compact.sure", "how.compact.yes", move || yes.shorten(), move || {
            no.grow();
            sure.set(false);
        })
    }))
}

/// Asks once more.
fn again(words: &'static str, label: &'static str, yes: impl Fn() + 'static, no: impl Fn() + 'static) -> impl IntoElement {
    // The second of two quick taps on what was here before is no answer.
    let since = std::time::Instant::now();
    let half = |label: &'static str, ink: AdaptiveColor, act: Rc<dyn Fn()>| {
        view()
            .flex_1()
            .h(px(44.0))
            .rounded(px(14.0))
            .items_center()
            .justify_center()
            .bg(AdaptiveColor::new(rgba(0x1B1B1E14), rgba(0xFFFFFF14)))
            .active(|s| s.opacity(0.5))
            .role(AccessibilityRole::Button)
            .label(move || t!(label))
            .on_press(move || {
                if since.elapsed() > Duration::from_millis(400) {
                    act();
                }
            })
            .child(text(move || t!(label)).text_size(px(15.0)).font_weight(FontWeight::MEDIUM).text_color(ink))
    };
    view()
        .px(px(4.0))
        .pb(px(8.0))
        .child(text(move || t!(words)).mb(px(10.0)).text_size(px(14.5)).line_height(px(20.0)))
        .child(view().flex_row().gap(px(8.0)).child(half(label, RED, Rc::new(yes))).child(half("common.cancel", INK, Rc::new(no))))
}

/// The list an agent has open on its screen.
fn top(ways: &Ways, title: &'static str) -> impl IntoElement + use<> {
    let back = ways.clone();
    view()
        .flex_row()
        .items_center()
        .h(px(44.0))
        .px(px(14.0))
        .child(
            text(move || t!(title)).flex_1().px(px(4.0)).text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            view()
                .h(px(44.0))
                .px(px(4.0))
                .justify_center()
                .active(|s| s.opacity(0.5))
                .role(AccessibilityRole::Button)
                .label(|| t!("common.cancel"))
                .on_press(move || {
                    back.grow();
                    back.picking.set(false);
                    back.granting.set(false);
                    back.all.set(false);
                    back.close();
                })
                .child(text(|| t!("common.cancel")).text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(TINTED)),
        )
}

fn listed(ways: &Ways, menu: Menu) -> impl IntoElement + use<> {
    let levels = menu.title.contains("Reasoning");
    let doing = ways.doing;
    let leaves = menu.title.ends_with("Permissions");
    let title = if levels { "how.level" } else if leaves { "how.permissions" } else { "how.model" };
    let all = ways.clone();
    let rows: Vec<_> = menu
        .rows
        .into_iter()
        .map(|row| {
            let to = ways.clone();
            let name = match level_named(&row.name).and_then(effort) {
                Some((_, word)) => t!(word),
                None if row.name.starts_with("More reasoning") => t!("how.level.higher"),
                None if leaves => leave_named(&row.name).map_or(row.name.clone(), |l| t!(leave(l).2)),
                None => row.name.clone(),
            };
            choice(title, name, row.current, move || to.take(&row))
        })
        .collect();
    view()
        .opacity(move || if doing.get().is_some() { 0.5_f32 } else { 1.0 })
        .child(rows)
        // Only the first ones are on its screen.
        .child((!levels && !leaves).then(|| {
            view()
                .min_h(px(46.0))
                .px(px(4.0))
                .justify_center()
                .active(|s| s.opacity(0.5))
                .role(AccessibilityRole::Button)
                .on_press(move || {
                    // The list stays open there.
                    all.have(None);
                    all.shown.set(false);
                    store::prefer_terminal(&all.open.at, true);
                })
                .child(text(|| t!("how.model.terminal")).text_size(px(15.0)).text_color(TINTED))
        }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_model_has_a_name() {
        let named = ["claude-opus-5-6", "claude-sonnet-4-5-20250929", "claude-3-5-haiku-20241022", "claude-opus-5-6[1m]", "gpt-5.4-codex", "gpt-5.4-mini", "gpt-6.2-sol", "o9"]
            .map(super::model);
        assert_eq!(named, ["Opus 5.6", "Sonnet 4.5", "Haiku 3.5", "Opus 5.6", "GPT-5.4", "GPT-5.4 mini", "GPT-6.2 Sol", "o9"]);
    }

    #[test]
    fn at_work_it_goes_through_nothing_that_asks_less() {
        use comet_core::chat::Leave::*;
        let risky = |now, to| super::is_risky(now, to, true);
        assert!(risky(Edits, Auto) && risky(Ask, Auto) && risky(Plan, Edits));
        assert!(risky(Ask, Plan) && risky(Plan, Ask) && risky(Edits, Ask));
        assert!(!risky(Ask, Edits) && !risky(Edits, Plan) && !risky(Ask, All));
        assert!(!risky(Auto, Ask) && !risky(Auto, Plan) && !risky(All, Ask));
        // Where there is none that allows everything.
        assert!(!super::is_risky(Ask, Auto, false) && super::is_risky(Edits, Ask, false));
    }

    #[test]
    fn a_length_is_short() {
        assert_eq!([999, 1499, 308_127, 999_700].map(super::short), ["999", "1K", "308K", "1.0M"]);
    }
}
