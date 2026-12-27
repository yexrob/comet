//! What a message can name while it is written: `/` the commands of the
//! agent, `@` the files of the folder it works in, and `$` the skills of
//! Codex. They unfold over the line one types in and narrow with each
//! letter. One that is chosen goes into the message; nothing is sent by it.

use std::{collections::HashSet, sync::Arc, time::Duration};

use comet_core::{
    Fault,
    chat::{Act, Body, Mood, Talk, calls::{Call, fit}, usage::Plan},
};
use nsh_core::{
    element::{AdaptiveColor, Composition, ElementRef, KeyOptions, KeyboardTaps, Selection, on_key_with},
    keymap::When,
    prelude::*,
};

use crate::{
    how,
    pane::{self, Open},
    store::{self, network},
    ui::*,
    usage::Shelf,
    words::t,
};

/// Where one sees what a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum To {
    /// In the conversation.
    Talk,
    /// In a list or a page of its terminal, unless there are words after it.
    Look,
    /// There, in any case.
    Terminal,
    /// Comet has something for it: the models, or how long it thinks.
    Models,
    Levels,
    /// What it may do.
    Leaves,
}

use To::{Leaves, Levels, Look, Models, Terminal};
const TALK: To = To::Talk;

/// Of the commands an agent comes with: what one does. The first few
/// come before the person's own; the models have a button of their own.
type Known = (&'static str, &'static str, To);
const FIRST: usize = 3;

const CLAUDE: [Known; 42] = [
    ("compact", "calls.compact", TALK),
    ("context", "calls.context", TALK),
    ("clear", "calls.clear", TALK),
    ("model", "common.change_model", Models),
    ("effort", "calls.effort", Levels),
    ("resume", "calls.resume", Terminal),
    ("rewind", "calls.rewind", Terminal),
    ("btw", "calls.btw", Terminal),
    ("plan", "calls.plan", TALK),
    ("init", "calls.init", TALK),
    ("code-review", "calls.code_review", TALK),
    ("security-review", "calls.security_review", TALK),
    ("simplify", "calls.simplify", TALK),
    ("verify", "calls.verify", TALK),
    ("run", "calls.run", TALK),
    ("debug", "calls.debug", TALK),
    ("diff", "calls.diff", Look),
    ("goal", "calls.goal", TALK),
    ("loop", "calls.loop", TALK),
    ("batch", "calls.batch", TALK),
    ("deep-research", "calls.deep_research", TALK),
    ("recap", "calls.recap", TALK),
    ("rename", "calls.rename", TALK),
    ("branch", "calls.branch", TALK),
    ("fork", "calls.fork", TALK),
    ("subtask", "calls.subtask", TALK),
    ("tasks", "calls.tasks", Look),
    ("fast", "calls.fast", TALK),
    ("usage", "calls.usage", Look),
    ("status", "calls.status", Look),
    ("permissions", "calls.permissions", Look),
    ("mcp", "calls.mcp", Look),
    ("memory", "calls.memory", Look),
    ("skills", "calls.skills", Look),
    ("agents", "", Look),
    ("hooks", "calls.hooks", Look),
    ("plugin", "calls.plugin", Look),
    ("add-dir", "calls.add_dir", Terminal),
    ("config", "calls.config", Look),
    ("export", "calls.export", Look),
    ("doctor", "calls.doctor", TALK),
    ("help", "calls.help", Look),
];

const CODEX: [Known; 23] = [
    ("compact", "calls.compact", TALK),
    ("review", "calls.code_review", Look),
    ("status", "calls.codex.status", Look),
    ("model", "common.change_model", Models),
    ("plan", "calls.plan", TALK),
    ("diff", "calls.diff", Look),
    ("init", "calls.codex.init", TALK),
    ("goal", "calls.goal", Look),
    ("permissions", "calls.codex.permissions", Leaves),
    ("approve", "calls.approve", Look),
    ("recap", "calls.codex.recap", Terminal),
    ("rename", "calls.rename", Terminal),
    ("skills", "calls.skills", Look),
    ("mcp", "calls.codex.mcp", Terminal),
    ("plugins", "calls.plugins", Look),
    ("memories", "calls.memories", Look),
    ("hooks", "calls.hooks", Look),
    ("experimental", "calls.experimental", Look),
    ("warnings", "calls.warnings", Look),
    ("export", "calls.export", Terminal),
    ("config", "calls.config", Look),
    ("statusline", "calls.statusline", Look),
    ("theme", "calls.theme", Look),
];

/// These lead to another conversation, which Comet cannot follow there: they
/// are not offered, and one that is typed is seen in the terminal.
const AWAY: [&str; 12] = ["new", "clear", "resume", "fork", "side", "btw", "agents", "archive", "delete", "worktree", "quit", "exit"];
/// No use from here, or none at all.
const LEFT_OUT: [&str; 6] = ["agents", "heapdump", "workflow-launch-exec", "auto-mode-setup", "color", "focus"];

fn known(plan: Plan) -> &'static [Known] {
    if plan == Plan::Claude { &CLAUDE } else { &CODEX }
}

/// What a line leads to that starts with a command. `None`: it is no command
/// of the agent's own.
fn leads(plan: Plan, line: &str) -> Option<To> {
    let (name, words) = line.strip_prefix('/')?.split_once(char::is_whitespace).unwrap_or((line.strip_prefix('/')?, ""));
    if plan == Plan::Codex && AWAY.contains(&name) {
        return Some(Terminal);
    }
    let to = known(plan).iter().find(|(n, ..)| *n == name)?.2;
    Some(if to != Terminal && !words.trim().is_empty() { TALK } else { to })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Call,
    Skill,
    File,
}

/// The word at the caret, when it names something: `text[start..end]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Typed {
    sign: Sign,
    start: usize,
    end: usize,
    /// Without its sign.
    word: String,
}

/// `composing`: what an input method holds at the caret.
fn word(text: &str, caret: usize, composing: &str, plan: Plan) -> Option<Typed> {
    let caret = (0..=caret.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    // The letters of a syllable are held apart from the next one.
    let held: String = composing.chars().filter(|c| !matches!(c, ' ' | '\'' | '’')).collect();
    let before = &text[..caret];
    let typed = |sign, start: usize, word: &str| {
        let rest = &text[caret..];
        // Chinese goes on without a space, and what is behind a sign that was
        // just typed is of no name yet.
        let goes = |c: char| c.is_ascii() && !c.is_whitespace();
        let end = if word.is_empty() { caret } else { caret + rest.find(|c| !goes(c)).unwrap_or(rest.len()) };
        Some(Typed { sign, start, end, word: format!("{word}{held}") })
    };
    // Chinese keyboards have other signs on those keys.
    if let Some(name) = before.strip_prefix(['/', '、', '／'])
        && !name.contains(char::is_whitespace)
    {
        return typed(Sign::Call, 0, name);
    }
    let (at, sign) = before.char_indices().rev().find(|(_, c)| matches!(c, '@' | '＠') || *c == '$' && plan == Plan::Codex)?;
    // `someone@example.com` names nobody.
    if before[..at].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')) {
        return None;
    }
    let name = &before[at + sign.len_utf8()..];
    if sign == '$' {
        return if name.contains(char::is_whitespace) { None } else { typed(Sign::Skill, at, name) };
    }
    // Quotes hold spaces, up to the second one.
    let (name, open) = name.strip_prefix('"').map_or((name, false), |name| (name, true));
    if name.contains('"') || name.contains('\n') || !open && name.contains(char::is_whitespace) {
        return None;
    }
    typed(Sign::File, at, name)
}

/// `text` with the word replaced, and where the caret is after that.
fn put(text: &str, at: &Typed, new: &str) -> (String, usize) {
    let (before, after) = (&text[..at.start], &text[at.end..]);
    // The agents only see a name that stands by itself.
    let gap = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
    // A folder may be gone into.
    let goes_on = new.ends_with('/') || new.is_empty();
    let space = if goes_on || after.starts_with(char::is_whitespace) { "" } else { " " };
    let caret = before.len() + gap.len() + new.len() + if goes_on { 0 } else { 1 };
    (format!("{before}{gap}{new}{space}{after}"), caret)
}

fn named(path: &str) -> String {
    match (path.contains(char::is_whitespace), path.ends_with('/')) {
        (false, _) => format!("@{path}"),
        (true, true) => format!("@\"{path}"),
        (true, false) => format!("@\"{path}\""),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Row {
    Head(&'static str),
    Call { name: String, about: String, skill: bool, away: bool },
    Path(String),
    Note(&'static str),
}

impl Row {
    fn high(&self) -> f32 {
        match self {
            Self::Head(_) => 30.0,
            _ => 44.0,
        }
    }

    fn is_choice(&self) -> bool {
        matches!(self, Self::Call { .. } | Self::Path(_))
    }
}

/// The commands that answer to `typed`, in groups while nothing is.
fn calls(plan: Plan, own: &[Call], typed: &str, only_skills: bool) -> Vec<Row> {
    let row = |c: &Call| Row::Call { name: c.name.clone(), about: c.about.clone(), skill: c.skill, away: false };
    let is_own = |name: &str| own.iter().any(|c| c.name == name && c.own);
    let built = |(name, about, to): &Known| Row::Call { name: (*name).into(), about: t!(about), skill: false, away: matches!(to, Look | Terminal) };
    let built_in: Vec<Row> = match only_skills {
        true => Vec::new(),
        false => known(plan).iter().filter(|k| !LEFT_OUT.contains(&k.0) && !is_own(k.0)).map(built).collect(),
    };
    let mine: Vec<Row> = own.iter().filter(|c| c.own).map(row).collect();
    let rest: Vec<Row> = own
        .iter()
        .filter(|c| !c.own && !LEFT_OUT.contains(&&*c.name) && !known(plan).iter().any(|k| k.0 == c.name))
        .map(row)
        .collect();
    if typed.is_empty() {
        let mut built_in = built_in.into_iter();
        let first: Vec<Row> = built_in.by_ref().take(FIRST).collect();
        let groups = [("calls.common", first), ("calls.own", mine), ("common.more", built_in.chain(rest).collect())];
        let some = groups.into_iter().filter(|(_, rows)| !rows.is_empty());
        return some.flat_map(|(head, rows)| std::iter::once(Row::Head(head)).chain(rows)).collect();
    }
    // Two letters are in nearly every word, and in every explanation.
    let few = typed.chars().count() < 3 && typed.is_ascii();
    let mut all: Vec<(u32, Row)> = [mine, built_in, rest]
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let Row::Call { name, about, .. } = &r else { return None };
            // Of two that fit alike, the one that is needed more often.
            let named = fit(typed, name).map(|how| how / 1000).filter(|class| !few || *class < 4);
            // What it does may be all one knows of it.
            let told = || (!few && about.to_lowercase().contains(&typed.to_lowercase())).then_some(9);
            Some((named.or_else(told)?, r))
        })
        .collect();
    all.sort_by_key(|(how, _)| *how);
    all.into_iter().map(|(_, r)| r).collect()
}

/// The files the conversation was about, the latest first.
fn recent(talk: &Talk, cwd: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let steps = talk.items.iter().rev().filter_map(|i| if let Body::Work(steps) = &i.body { Some(steps.iter().rev()) } else { None });
    let files = steps.flatten().filter(|s| matches!(s.act, Act::Read | Act::Edit | Act::Create));
    files
        .filter_map(|s| {
            let path = s.what.strip_prefix(cwd).and_then(|p| p.strip_prefix('/')).unwrap_or(&s.what);
            (!path.is_empty() && !path.starts_with(['/', '~']) && !path.contains('\n')).then(|| path.to_owned())
        })
        .filter(|p| seen.insert(p.clone()))
        .take(5)
        .collect()
}

/// How many files are shown: one types on rather than looks through more.
const SHOWN: usize = 50;

fn files(all: &[String], recent: &[String], typed: &str) -> Vec<Row> {
    let rows = |paths: Vec<String>| paths.into_iter().map(Row::Path).collect::<Vec<_>>();
    if typed.is_empty() {
        // The folders one starts from.
        let is_top = |p: &&String| !p.trim_end_matches('/').contains('/');
        let (folders, single): (Vec<&String>, Vec<&String>) = all.iter().filter(is_top).partition(|p| p.ends_with('/'));
        let top: Vec<String> = folders.into_iter().chain(single).take(SHOWN).cloned().collect();
        let mut out = Vec::new();
        if !recent.is_empty() {
            out.push(Row::Head("calls.recent"));
            out.extend(rows(recent.to_vec()));
            out.push(Row::Head("calls.project"));
        }
        out.extend(rows(top));
        return out;
    }
    // A folder one has gone into is no more to be chosen.
    let mut found: Vec<(u32, &String)> = all.iter().filter(|p| *p != typed).filter_map(|p| Some((fit(typed, p)?, p))).collect();
    found.sort();
    rows(found.into_iter().take(SHOWN).map(|(_, p)| p.clone()).collect())
}

/// Files, and the folders they are in.
fn with_folders(files: Vec<String>) -> Vec<String> {
    let mut folders = std::collections::BTreeSet::new();
    for file in &files {
        for (at, _) in file.match_indices('/') {
            // The rest of its folders came with another file.
            folders.insert(&file[..=at]);
        }
    }
    let folders: Vec<String> = folders.into_iter().filter(|f| !files.iter().any(|p| p == f)).map(str::to_owned).collect();
    folders.into_iter().chain(files).collect()
}

/// Whose commands: the computer, the agent, where it keeps its things, and
/// the folder it works in.
type Whose = (String, Plan, Option<String>, String);
/// A folder, and on which computer.
type Where = (String, String);

#[derive(Clone, PartialEq)]
struct Of<T> {
    all: Option<Arc<Vec<T>>>,
    /// There are more than those.
    more: bool,
    failed: bool,
    busy: bool,
    /// When it was read last.
    tried: Option<std::time::Instant>,
}

impl<T> Default for Of<T> {
    fn default() -> Self {
        Self { all: None, more: false, failed: false, busy: false, tried: None }
    }
}

/// What was read, for as long as the app runs.
#[derive(Clone, Default)]
struct Read {
    calls: Vec<(Whose, Of<Call>)>,
    paths: Vec<(Where, Of<String>)>,
}

fn entry<K: PartialEq + Clone, T>(all: &mut Vec<(K, Of<T>)>, key: &K) -> usize {
    all.iter().position(|(k, _)| k == key).unwrap_or_else(|| {
        // Few are gone back to.
        if all.len() > 11 {
            all.remove(0);
        }
        all.push((key.clone(), Of::default()));
        all.len() - 1
    })
}

fn is_due<T>(of: Option<&Of<T>>, rest: Duration) -> bool {
    of.is_none_or(|of| !of.busy && of.tried.is_none_or(|at| at.elapsed() > if of.failed { Duration::from_secs(3) } else { rest }))
}

async fn read_calls(whose: Whose) {
    let due = global::<Read>().with_untracked(|r| is_due(r.calls.iter().find(|(k, _)| *k == whose).map(|(_, of)| of), Duration::from_secs(120)));
    let Some(host) = store::host(&whose.0).filter(|_| due) else { return };
    let change = |how: &dyn Fn(&mut Of<Call>)| {
        global::<Read>().update(|r| {
            let at = entry(&mut r.calls, &whose);
            how(&mut r.calls[at].1);
        });
    };
    change(&|of| of.busy = true);
    let (_, plan, home, cwd) = whose.clone();
    let new = network(async move { host.calls(plan, home.as_deref(), &cwd).await }).await;
    change(&|of| {
        of.busy = false;
        match &new {
            Some(Ok(all)) => (of.all, of.failed, of.tried) = (Some(Arc::new(all.clone())), false, Some(std::time::Instant::now())),
            Some(Err(Fault::Lost)) | None => {}
            Some(Err(_)) => (of.failed, of.tried) = (true, Some(std::time::Instant::now())),
        }
    });
}

async fn read_paths(at: Where) {
    let due = global::<Read>().with_untracked(|r| is_due(r.paths.iter().find(|(k, _)| *k == at).map(|(_, of)| of), Duration::from_secs(8)));
    let Some(host) = store::host(&at.0).filter(|_| due) else { return };
    let change = |how: &dyn Fn(&mut Of<String>)| {
        global::<Read>().update(|r| {
            let n = entry(&mut r.paths, &at);
            how(&mut r.paths[n].1);
        });
    };
    change(&|of| of.busy = true);
    let cwd = at.1.clone();
    let new = network(async move { host.paths(&cwd, None).await.map(|(all, more)| (Arc::new(with_folders(all)), more)) }).await;
    change(&|of| {
        of.busy = false;
        match &new {
            Some(Ok((all, more))) => (of.all, of.more, of.failed, of.tried) = (Some(all.clone()), *more, false, Some(std::time::Instant::now())),
            Some(Err(Fault::Lost)) | None => {}
            Some(Err(_)) => (of.failed, of.tried) = (true, Some(std::time::Instant::now())),
        }
    });
}

/// About how much of it shows at once.
const HIGH: f32 = 212.0;

/// Where there are more, one of them is cut in half: that says so.
fn high(rows: &[Row]) -> f32 {
    let mut high = 0.0;
    for row in rows {
        if high + row.high() > HIGH && matches!(row, Row::Head(_)) {
            return high;
        }
        if high + row.high() > HIGH + 22.0 {
            return high + 22.0;
        }
        high += row.high();
    }
    high
}

/// What is offered for one line one types in.
#[derive(Clone)]
pub struct Offers {
    open: Open,
    ways: how::Ways,
    mood: Memo<Mood>,
    plan: Memo<Option<Plan>>,
    draft: Signal<String>,
    pub field: ElementRef,
    list: ElementRef,
    /// The caret, and the text it was in.
    caret: Signal<(String, usize)>,
    composing: Signal<String>,
    /// Put away for the word that starts there.
    shut: Signal<Option<usize>>,
    word: Memo<Option<Typed>>,
    rows: Memo<Arc<Vec<Row>>>,
    /// What the agent told of itself.
    own: Memo<Arc<Vec<Call>>>,
    /// The words the last command takes, before there are any.
    takes: Memo<Option<String>>,
    /// The row Return takes, for the word it was moved to.
    mark: Signal<(String, usize)>,
    at: Memo<usize>,
}

impl Offers {
    /// `answers`: the line goes to a question of the agent.
    pub fn new(open: &Open, ways: &how::Ways, answers: Memo<bool>, mood: Memo<Mood>) -> Self {
        let (whole, talk, draft) = (open.clone(), open.talk, open.room.draft);
        let plan = computed(move || Shelf::plan(&pane::agent_of(&whole)));
        let (caret, composing, shut) = (signal((String::new(), 0)), signal(String::new()), signal(None::<usize>));
        let unfolded = ways.shown;
        let word = computed(move || {
            let plan = plan.get().filter(|_| !answers.get() && !unfolded.get())?;
            let at = draft.with(|d| {
                // It is at the end of what was put there.
                let caret = caret.with(|(text, at)| if text == d { *at } else { d.len() });
                composing.with(|c| word(d, caret, c, plan))
            })?;
            (shut.get() != Some(at.start)).then_some(at)
        });
        let whose = {
            let computer = open.computer.clone();
            computed(move || {
                let (home, cwd) = talk.with(|t| t.as_ref().map(|t| (t.home.clone(), t.cwd.clone())))?;
                Some((computer.clone(), plan.get()?, home, cwd?))
            })
        };
        let sign = computed(move || word.with(|w| w.as_ref().map(|w| w.sign)));
        effect(move || {
            let (sign, whose) = (sign.get(), whose.get());
            store::owned(async move {
                match (sign, whose) {
                    (Some(Sign::File), Some((computer, _, _, cwd))) => read_paths((computer, cwd)).await,
                    (Some(_), Some(whose)) => read_calls(whose).await,
                    _ => {}
                }
            });
        });
        let own = computed(move || {
            let whose = whose.get()?;
            global::<Read>().with(|r| r.calls.iter().find(|(k, _)| *k == whose).map(|(_, of)| of.clone()))
        });
        let paths = computed(move || {
            let (computer, _, _, cwd) = whose.get()?;
            global::<Read>().with(|r| r.paths.iter().find(|((c, w), _)| *c == computer && *w == cwd).map(|(_, of)| of.clone()))
        });
        // Where not all of them are here, the computer looks for the rest.
        let far = signal(Arc::new(Vec::<String>::new()));
        effect(move || {
            let some = |w: &Typed| w.sign == Sign::File && w.word.trim_end_matches('/').len() > 1;
            let wanted = word.with(|w| w.as_ref().filter(|w| some(w)).map(|w| w.word.clone()));
            let (Some(wanted), true, Some((computer, _, _, cwd))) = (wanted, paths.with(|p| p.as_ref().is_some_and(|p| p.more)), whose.get()) else { return };
            spawn(async move {
                timer(Duration::from_millis(160)).await;
                let Some(host) = store::host(&computer) else { return };
                if let Some(Ok((all, _))) = network(async move { host.paths(&cwd, Some(&wanted)).await }).await {
                    far.set(Arc::new(with_folders(all)));
                }
            });
        });
        let rows = computed(move || {
            let Some(at) = word.get() else { return Arc::default() };
            let mut rows = match at.sign {
                Sign::Call | Sign::Skill => {
                    let of = own.get().unwrap_or_default();
                    let all = of.all.clone().unwrap_or_default();
                    let mut rows = calls(plan.get().unwrap_or(Plan::Claude), &all, &at.word, at.sign == Sign::Skill);
                    if at.word.is_empty() {
                        rows.extend((of.busy && of.all.is_none()).then_some(Row::Note("calls.own.reading")));
                        rows.extend(of.failed.then_some(Row::Note("calls.own.failed")));
                    }
                    rows
                }
                Sign::File => {
                    let of = paths.get().unwrap_or_default();
                    let mut all: Vec<String> = of.all.as_deref().cloned().unwrap_or_default();
                    if of.more {
                        let seen: HashSet<String> = all.iter().cloned().collect();
                        far.with(|far| all.extend(far.iter().filter(|p| !seen.contains(*p)).cloned()));
                    }
                    let recent = talk.with(|t| t.as_ref().and_then(|t| Some(recent(t, t.cwd.as_deref()?)))).unwrap_or_default();
                    let mut rows = files(&all, &recent, &at.word);
                    if of.all.is_none() {
                        rows.push(Row::Note(if of.failed { "calls.files.failed" } else { "calls.files.reading" }));
                    }
                    rows
                }
            };
            // Heads with nothing under them say nothing.
            if !rows.iter().any(|r| !matches!(r, Row::Head(_))) {
                rows.clear();
            }
            Arc::new(rows)
        });
        let takes = computed(move || {
            let line = draft.with(|d| d.strip_prefix('/').and_then(|d| d.strip_suffix(' ')).map(str::to_owned))?;
            let own = own.get()?.all?;
            (plan.get().is_some() && !answers.get() && !unfolded.get()).then_some(())?;
            own.iter().find(|c| c.name == line && !c.takes.is_empty()).map(|c| c.takes.clone())
        });
        let own = computed(move || own.with(|of| of.as_ref().and_then(|of| of.all.clone())).unwrap_or_default());
        let mark = signal((String::new(), 0));
        let at = computed(move || {
            let typed = word.with(|w| w.as_ref().map(|w| w.word.clone())).unwrap_or_default();
            rows.with(|rows| {
                let moved = mark.with(|(for_word, at)| (*for_word == typed).then_some(*at));
                moved.filter(|at| rows.get(*at).is_some_and(Row::is_choice)).or_else(|| rows.iter().position(Row::is_choice)).unwrap_or(0)
            })
        });
        let offers = Self {
            open: open.clone(),
            ways: ways.clone(),
            mood,
            plan,
            draft,
            field: element_ref(),
            list: element_ref(),
            caret,
            composing,
            shut,
            word,
            rows,
            own,
            takes,
            mark,
            at,
        };
        offers.keys();
        let (high, frame) = (offers.high(), ways.frame.clone());
        let first = stored(true);
        effect(move || {
            high.get();
            if !first.with(|f| std::mem::replace(f, false)) {
                frame.animate_layout(moves(0.3, 0.92));
            }
        });
        offers
    }

    fn high(&self) -> Memo<i32> {
        let (rows, takes) = (self.rows, self.takes);
        computed(move || match rows.with(|r| high(r)) {
            0.0 => if takes.with(Option::is_some) { 36 } else { 0 },
            all => all as i32,
        })
    }

    fn keys(&self) {
        if !on_mac() {
            return;
        }
        let rows = self.rows;
        let shown = computed(move || rows.with(|r| !r.is_empty()));
        let this = self.clone();
        effect(move || {
            if !shown.get() {
                return;
            }
            let bind = |key: &str, run: fn(&Offers)| {
                let this = this.clone();
                on_key_with(key, KeyOptions { when: When::Always, repeat: true, ..KeyOptions::default() }, move |_| run(&this));
            };
            bind("up", |o| o.step(-1));
            bind("down", |o| o.step(1));
            bind("tab", |o| o.take(o.at.get_untracked()));
            bind("escape", |o| o.shut.set(o.word.with_untracked(|w| w.as_ref().map(|w| w.start))));
        });
    }

    fn step(&self, by: isize) {
        let now = self.at.get_untracked();
        let next = self.rows.with_untracked(|rows| {
            let all: Vec<usize> = (0..rows.len()).filter(|n| rows[*n].is_choice()).collect();
            let at = all.iter().position(|n| *n == now)?;
            all.get((at as isize + by).rem_euclid(all.len() as isize) as usize).copied()
        });
        let Some(next) = next else { return };
        let word = self.word.with_untracked(|w| w.as_ref().map(|w| w.word.clone())).unwrap_or_default();
        self.mark.set((word, next));
        self.list.scroll_to_index(next as u32, percentage(50.0), px(0.0), false);
    }

    pub fn typed(&self, text: &str) {
        let old = self.draft.get_untracked();
        // All behind the caret stayed as it was.
        let same = text.bytes().rev().zip(old.bytes().rev()).take_while(|(a, b)| a == b).count();
        let caret = if text.len() >= old.len() { text.len() - same.min(old.len()) } else { text.len() - same.min(text.len()) };
        self.caret.set((text.to_owned(), caret));
        self.draft.set(text.to_owned());
        let plan = self.plan.get_untracked().unwrap_or(Plan::Claude);
        if self.shut.get_untracked().is_some() && word(text, caret, "", plan).is_none() {
            self.shut.set(None);
        }
    }

    pub fn moved(&self, at: &Selection) {
        let text = self.draft.get_untracked();
        let mut units = 0;
        let caret = text.char_indices().find(|(_, c)| {
            let here = units >= at.end as usize;
            units += c.len_utf16();
            here
        });
        let caret = caret.map_or(text.len(), |(n, _)| n);
        self.caret.set((text, caret));
    }

    pub fn composes(&self, now: &Composition) {
        self.composing.set(if now.composing { now.text.clone() } else { String::new() });
    }

    /// Return was pressed: whether that chose something. Where there is no
    /// mark to see, it sends.
    pub fn enter(&self) -> bool {
        let at = self.at.get_untracked();
        let Some(row) = self.rows.with_untracked(|r| r.get(at).cloned()).filter(|r| on_mac() && r.is_choice()) else { return false };
        let word = self.word.with_untracked(|w| w.as_ref().map(|w| w.word.clone())).unwrap_or_default();
        // It is all there already: a command, or a folder nothing was looked
        // for in.
        let moved = self.mark.with_untracked(|(for_word, _)| *for_word == word);
        if matches!(&row, Row::Call { name, skill: false, .. } if *name == word) || word.ends_with('/') && !moved {
            return false;
        }
        self.take(at);
        true
    }

    fn take(&self, at: usize) {
        let Some(row) = self.rows.with_untracked(|r| r.get(at).cloned()) else { return };
        buzz();
        let new = match &row {
            Row::Call { name, skill, .. } => {
                let line = format!("/{name}");
                if !skill && self.plan.get_untracked().and_then(|p| leads(p, &line)).is_some_and(|to| self.unfolds(to)) {
                    return;
                }
                format!("{}{name}", if *skill { '$' } else { '/' })
            }
            Row::Path(path) => named(path),
            _ => return,
        };
        if self.composing.with_untracked(String::is_empty) {
            return self.put(&new);
        }
        // What the input method holds becomes text first.
        self.field.commit_composition();
        let this = self.clone();
        store::owned(async move {
            timer(Duration::from_millis(50)).await;
            this.composing.set(String::new());
            this.put(&new);
        });
    }

    fn put(&self, new: &str) {
        let Some(at) = self.word.get_untracked() else { return };
        let (text, caret) = put(&self.draft.get_untracked(), &at, new);
        self.set(text, caret);
    }

    pub fn set(&self, text: String, caret: usize) {
        let behind = caret < text.len();
        let units = text[..caret.min(text.len())].encode_utf16().count() as u32;
        self.caret.set((text.clone(), caret.min(text.len())));
        self.draft.set(text);
        let field = self.field.clone();
        store::owned(async move {
            timer(Duration::from_millis(30)).await;
            field.focus();
            if behind {
                field.set_selection(units, units);
            }
        });
    }

    /// What Comet has a place of its own for.
    fn unfolds(&self, to: To) -> bool {
        if !matches!(to, Models | Levels | Leaves) {
            return false;
        }
        self.draft.set(String::new());
        match to {
            Leaves => self.ways.leaves(),
            _ => self.ways.show(to == Models),
        }
        true
    }

    /// As if the sign had been typed: a command starts the line, a file is
    /// named where the caret is.
    pub fn begin(&self, sign: char) {
        let old = self.draft.get_untracked();
        let at = match sign {
            '/' => 0,
            _ => self.caret.with_untracked(|(text, at)| if *text == old { *at } else { old.len() }),
        };
        let (before, after) = old.split_at(at);
        let gap = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
        let text = format!("{before}{gap}{sign}{after}");
        self.set(text, at + gap.len() + 1);
    }

    /// The line with the sign the agents know, if it is a command.
    pub fn proper(&self, line: &str) -> String {
        let Some(rest) = line.trim_start().strip_prefix(['、', '／']) else { return line.to_owned() };
        let name = rest.split_whitespace().next().unwrap_or_default();
        let is_one = self.plan.get_untracked().is_some_and(|p| known(p).iter().any(|k| k.0 == name)) || self.own.with_untracked(|own| own.iter().any(|c| c.name == name));
        if is_one { format!("/{rest}") } else { line.to_owned() }
    }

    /// Sees to a line that is a command before it is sent: whether it is not
    /// to be sent as it is.
    pub fn stops(&self, line: &str) -> bool {
        let line = line.trim();
        let Some((plan, to)) = self.plan.get_untracked().and_then(|p| Some((p, leads(p, line)?))) else { return false };
        // The line is an answer then.
        if self.open.ask.with_untracked(Option::is_some) || self.open.talk.with_untracked(|t| t.as_ref().is_some_and(|t| crate::chat::pending(t).is_some())) {
            return false;
        }
        match to {
            Models | Levels | Leaves => return self.unfolds(to),
            To::Talk if plan == Plan::Codex && self.mood.get_untracked() != Mood::Idle => {
                store::notice(t!("calls.busy"));
                return true;
            }
            To::Talk => return false,
            Look | Terminal => {}
        }
        if self.open.input.with_untracked(Option::is_none) {
            store::notice(t!("common.not_yet"));
            return true;
        }
        self.draft.set(String::new());
        dismiss_keyboard();
        self.open.say(line);
        store::prefer_terminal(&self.open.at, true);
        store::notice(t!("calls.in_terminal"));
        true
    }
}

pub fn panel(offers: &Offers) -> impl IntoElement + use<> {
    let (offers, high) = (offers.clone(), offers.high());
    let (rows, takes) = (offers.rows, offers.takes);
    let shown = computed(move || rows.with(|r| !r.is_empty()));
    // A phone on its side has little room over the keyboard.
    let room = move || (win().height.0 - keyboard_height().0 - top_edge() - 190.0).max(88.0);
    dynamic(move || {
        if !shown.get() {
            let words = takes.get()?;
            let words = text(move || t!("calls.takes", words = words)).number_of_lines(1).text_size(px(13.5)).text_color(INK2);
            return Some(view().h(px(36.0)).justify_end().px(px(18.0)).child(words));
        }
        let each = offers.clone();
        let all = list(
            move || rows.with(|r| r.len()),
            move |at| {
                let (offers, n) = (each.clone(), at.index());
                let row = computed(move || rows.with(|r| r.get(n).cloned()));
                dynamic(move || row.get().map(|row| one(&offers, n, row)))
            },
        )
        .estimated_item_size(px(44.0))
        // It is chosen from while one types.
        .keyboard_taps(KeyboardTaps::Always)
        .scrollbar(false)
        .element_ref(&offers.list)
        .h(move || px((high.get() as f32).min(room())));
        let line = view().mx(px(18.0)).h(px(1.0)).bg(AdaptiveColor::new(rgba(0x1B1B1E1F), rgba(0xFFFFFF24)));
        Some(view().pt(px(6.0)).child(all).child(line))
    })
}

fn one(offers: &Offers, n: usize, row: Row) -> AnyElement {
    let small = |words: &str| text(words.to_owned()).number_of_lines(1).text_size(px(14.0)).text_color(INK2);
    let (sign, name, about, label, away) = match row {
        Row::Head(words) => {
            let words = text(move || t!(words)).text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(INK2);
            return view().h(px(30.0)).justify_end().pb(px(4.0)).px(px(18.0)).child(words).into_element();
        }
        Row::Note(words) => return view().h(px(44.0)).justify_center().px(px(18.0)).child(small(&t!(words))).into_element(),
        Row::Call { name, about, skill, away } => {
            let name = format!("{}{name}", if skill { '$' } else { '/' });
            let label = t!(if away { "calls.row.away" } else { "calls.row" }, name = name, about = about);
            (None, name, about, label, away)
        }
        Row::Path(path) => {
            let whole = path.trim_end_matches('/');
            let (folder, name) = whole.rsplit_once('/').unwrap_or(("", whole));
            let sign = if path.ends_with('/') { FOLDER } else { FILE };
            (Some(sign), name.to_owned(), folder.to_owned(), t!("calls.path", path = path), false)
        }
    };
    let (this, at, is_path) = (offers.clone(), offers.at, sign.is_some());
    let marked = move || on_mac() && at.get() == n;
    view()
        .h(px(44.0))
        .px(px(6.0))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .px(px(12.0))
                .rounded(px(13.0))
                .bg(move || if marked() { MARK } else { clear() })
                .active(|s| s.opacity(0.5))
                .role(AccessibilityRole::Button)
                .label(label)
                .on_press(move || this.take(n))
                .child(sign.map(|s| icon(s, 18.0, INK2)))
                .child(
                    text(name)
                        .number_of_lines(1)
                        .text_size(px(15.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(INK)
                        // A path is known by its end, a command by its name.
                        .flex_shrink(if is_path { 1.0 } else { 0.0 }),
                )
                .child(small(&about).flex_1())
                .child(away.then(|| icon(TERMINAL, 15.0, INK3))),
        )
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::tests::speaking;

    fn at(text: &str) -> Option<(Sign, String)> {
        word(text, text.len(), "", Plan::Codex).map(|t| (t.sign, t.word))
    }

    #[test]
    fn the_word_at_the_caret() {
        let some = |sign, word: &str| Some((sign, word.to_owned()));
        assert_eq!(at("/com"), some(Sign::Call, "com"));
        assert_eq!(at("、"), some(Sign::Call, ""));
        assert_eq!(at("看 /com"), None);
        assert_eq!(at("/compact 只留"), None);
        assert_eq!(at("看一下@src/ma"), some(Sign::File, "src/ma"));
        assert_eq!(at("/review @src"), some(Sign::File, "src"));
        assert_eq!(at("me@example.com"), None);
        assert_eq!(at("看 @src/main.rs 吧"), None);
        assert_eq!(at("看 @\"my file"), some(Sign::File, "my file"));
        assert_eq!(at("看 @\"my file\" 吧"), None);
        assert_eq!(at("用 $ti"), some(Sign::Skill, "ti"));
        assert_eq!(word("用 $ti", 7, "", Plan::Claude), None);
        // The caret in the middle; an input method holds the rest.
        let typed = word("看 @src 吧", "看 @src".len(), "", Plan::Claude).unwrap();
        assert_eq!((typed.start, typed.end), (4, 8));
        assert_eq!(word("/", 1, "com pa'", Plan::Claude).unwrap().word, "compa");
    }

    #[test]
    fn a_name_is_put_where_the_word_was() {
        let puts = |text: &str, caret: usize, new: &str| put(text, &word(text, caret, "", Plan::Claude).unwrap(), new);
        assert_eq!(puts("/com", 4, "/compact"), ("/compact ".into(), 9));
        assert_eq!(puts("看@ma", 6, &named("src/main.rs")), ("看 @src/main.rs ".into(), 17));
        assert_eq!(puts("看 @ma 吧", 7, &named("a b/c.rs")), ("看 @\"a b/c.rs\" 吧".into(), 16));
        // What follows without a space is not of the name.
        assert_eq!(puts("看一下@有没有问题", 10, &named("a.rs")), ("看一下 @a.rs 有没有问题".into(), 16));
        assert_eq!(puts("看一下@ma有没有问题", 12, &named("a.rs")), ("看一下 @a.rs 有没有问题".into(), 16));
        assert_eq!(puts("/fix it", 1, "/goal"), ("/goal fix it".into(), 6));
        assert_eq!(puts("@s", 2, &named("src/")), ("@src/".into(), 5));
        // One can go on into a folder with a space in its name.
        let (text, caret) = puts("@a", 2, &named("a b/"));
        assert_eq!(word(&text, caret, "", Plan::Claude).unwrap().word, "a b/");
    }

    #[test]
    fn where_a_command_leads() {
        assert_eq!(leads(Plan::Claude, "/compact 只留结论"), Some(TALK));
        assert_eq!(leads(Plan::Claude, "/status"), Some(Look));
        assert_eq!(leads(Plan::Claude, "/config theme=dark"), Some(TALK));
        assert_eq!(leads(Plan::Claude, "/btw 几点了"), Some(Terminal));
        assert_eq!(leads(Plan::Claude, "/model"), Some(Models));
        assert_eq!(leads(Plan::Claude, "/Users/me/a.txt 看看"), None);
        assert_eq!(leads(Plan::Codex, "/new"), Some(Terminal));
        assert_eq!(leads(Plan::Claude, "/clear"), Some(TALK));
    }

    #[test]
    fn what_is_offered() {
        let call = |name: &str, own| Call { name: name.into(), about: "x".into(), takes: String::new(), own, skill: false };
        let own = [call("ship", true), call("compact", false), call("dataviz", false), call("review", true)];
        let names = |rows: Vec<Row>| -> Vec<String> {
            let name = |r| match r {
                Row::Head(h) => format!("# {}", t!(h)),
                Row::Call { name, .. } | Row::Path(name) => name,
                Row::Note(n) => t!(n),
            };
            rows.into_iter().map(name).collect()
        };
        let all = names(calls(Plan::Claude, &own, "", false));
        assert_eq!(&all[..2], ["# 常用", "compact"]);
        assert_eq!(all.iter().filter(|n| *n == "compact").count(), 1);
        let mine = all.iter().position(|n| n == "# 我的命令和技能").unwrap();
        assert_eq!(&all[mine + 1..mine + 4], ["ship", "review", "# 更多"]);
        assert!(all.contains(&"dataviz".into()));
        assert_eq!(names(calls(Plan::Claude, &own, "comp", false))[0], "compact");
        let rows = calls(Plan::Claude, &own, "", false);
        // The last one that shows is cut in half.
        assert_eq!(high(&rows), 30.0 + 3.0 * 44.0 + 30.0 + 22.0);
        assert_eq!(high(&rows[..3]), 118.0);
        let few = names(calls(Plan::Claude, &own, "co", false));
        assert_eq!(few, ["compact", "context", "code-review", "config"]);
        // By what it does, too.
        assert_eq!(names(calls(Plan::Claude, &own, "压缩", false)), ["compact"]);
        assert_eq!(speaking("en", || names(calls(Plan::Claude, &own, "Free up", false))), ["compact"]);
        let paths = with_folders(vec!["README.md".into(), "src/a/b.rs".into(), "src/c.rs".into()]);
        assert_eq!(names(files(&paths, &["src/c.rs".into()], "")), ["# 这次对话", "src/c.rs", "# 项目", "src/", "README.md"]);
        assert_eq!(names(files(&paths, &[], "src/")), ["src/a/", "src/c.rs", "src/a/b.rs"]);
    }
}
