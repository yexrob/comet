//! An agent's conversation in one shape, whatever agent it is. Reading comes
//! from what the agent itself records. Writing goes to its terminal, so the
//! chat and the terminal stay two views of one session.

pub mod ask;
pub mod calls;
pub mod claude;
pub mod codex;
mod feed;
pub mod form;
pub mod menu;
pub mod open;
mod pic;
pub mod usage;

use std::sync::Arc;

use crate::artifact::Artifact;
pub(crate) use feed::{Kept, follow};
pub use pic::Pic;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Talk {
    /// The name an agent of the open format gives itself.
    pub agent: Option<String>,
    /// What it says it waits for. Others are read off their screen.
    pub ask: Option<ask::Ask>,
    pub title: Option<String>,
    pub mood: Mood,
    /// Oldest first. An item keeps its id while it grows.
    pub items: Vec<Arc<Item>>,
    /// In the order they last came up.
    pub artifacts: Vec<Artifact>,
    /// Whether what came before the first item was left out.
    pub cut: bool,
    /// The agent is there and has no conversation yet: it may still ask
    /// something in its terminal, which is the one place to answer.
    pub unsaid: bool,
    pub now: Now,
    pub how: How,
    /// The folder its agent keeps its things in, when it is not the usual
    /// one: then it is of another account, too.
    pub home: Option<String>,
    /// The folder it works in.
    pub cwd: Option<String>,
}

/// How the agent works, as far as its record says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct How {
    /// As its maker writes it.
    pub model: Option<String>,
    /// How long it thinks: `low`, `medium`, `high`, `xhigh`, `max`.
    pub effort: Option<String>,
    pub leave: Option<Leave>,
    /// How long the conversation is, in tokens, and how long it can be.
    pub used: Option<u64>,
    pub room: Option<u64>,
}

/// What it may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Ask,
    /// Changes files, and asks for the rest.
    Edits,
    Plan,
    /// Asks where it sees a risk.
    Auto,
    Read,
    All,
}

/// When what goes on began, in milliseconds since 1970 by this phone's clock.
/// `None` where the record does not say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    /// The person's last words.
    pub turn: Option<u64>,
    /// The last thing the agent did, or was told.
    pub last: Option<u64>,
    /// What goes on beside the conversation, the oldest first.
    pub beside: Vec<Beside>,
}

/// A command or another agent in the background.
#[derive(Debug, Clone, PartialEq)]
pub struct Beside {
    /// Of the call, and of the task it started.
    pub ids: [String; 2],
    pub act: Act,
    pub what: String,
    pub since: Option<u64>,
    /// Where it writes what it does, on the computer.
    pub file: Option<String>,
}

/// How far something in the background is.
#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    /// Another agent: its own conversation.
    Agent(Talk),
    /// The end of what a command printed.
    Printed(String),
}

impl Beside {
    /// A script that prints the computer's clock and the end of the file.
    pub(crate) fn look(&self) -> Option<String> {
        let file = crate::host::quote(self.file.as_deref()?);
        let end = match self.act {
            Act::Delegate => format!("{}tail -c 400000 {file} | only\n", claude::ONLY),
            _ => format!("tail -c 12000 {file}\n"),
        };
        Some(format!("date +%s; [ -f {file} ] || exit 0\n{end}"))
    }

    pub(crate) fn seen(&self, out: &[u8]) -> Side {
        let out = String::from_utf8_lossy(out);
        let (clock, rest) = out.split_once('\n').unwrap_or((&out, ""));
        match self.act {
            Act::Delegate => Side::Agent(claude::side(rest, clock.trim().parse().ok())),
            _ => Side::Printed(plain(rest)),
        }
    }
}

/// What a terminal would show of a program's output, without its colors. A
/// line that was written over is there as it was last.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => while chars.next().is_some_and(|c| c != '\u{7}' && c != '\u{1b}') {},
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => out.truncate(out.rfind('\n').map_or(0, |at| at + 1)),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod side {
    use super::*;

    #[test]
    fn output_is_read_as_a_terminal_shows_it() {
        assert_eq!(plain("\u{1b}[32mok\u{1b}[0m\r\n10%\r55%\r100%\nend\n\n"), "ok\n100%\nend");
        assert_eq!(plain("\u{1b}]0;title\u{7}x"), "x");
    }

    #[test]
    fn another_agent_is_read_from_its_own_record() {
        let beside = Beside { ids: Default::default(), act: Act::Delegate, what: String::new(), since: None, file: Some("/a b".into()) };
        assert!(beside.look().unwrap().contains("'/a b'"));
        let line = r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"tool_use","id":"a","name":"Read","input":{"file_path":"/w/x.rs"}}]}}"#;
        let Side::Agent(talk) = beside.seen(format!("12\nhalf a line\n{line}\n").as_bytes()) else { panic!() };
        assert!(matches!(&talk.items[0].body, Body::Work(steps) if steps[0].outcome == Outcome::Running));
        assert_eq!(talk.mood, Mood::Working);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Idle,
    Working,
    /// It waits for an answer in its terminal.
    Waiting,
    /// The program ended.
    Gone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: u64,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// What the person said. `queued`: the agent has not read it yet.
    User { text: String, images: Vec<Pic>, queued: bool },
    /// What the agent said, in Markdown.
    Say(String),
    /// What it did between two things it said.
    Work(Vec<Step>),
    Question { questions: Vec<Question>, answers: Option<Vec<(String, String)>> },
    /// What its program answered to a command, which no model said.
    Told(String),
    /// A command its program does not know.
    Unknown(String),
    Compacted,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Read,
    Search,
    Edit,
    Create,
    Run,
    Web,
    Delegate,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub act: Act,
    /// The tool's own name, for acts that have no better one.
    pub tool: String,
    /// A path, a command, a query.
    pub what: String,
    /// The agent's words about it.
    pub why: Option<String>,
    pub outcome: Outcome,
    /// The end of what it printed.
    pub output: String,
    /// The old and new text of an edit.
    pub change: Option<(String, String)>,
    /// When it began, as in [`Now`].
    pub since: Option<u64>,
    /// What it looked at, or took a picture of.
    pub images: Vec<Pic>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub header: String,
    pub text: String,
    pub many: bool,
    /// Labels and what they mean.
    pub options: Vec<(String, String)>,
}
