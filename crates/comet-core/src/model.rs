//! One shape for the sessions of every multiplexer.

use serde::{Deserialize, Serialize};

/// The program that keeps a session alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Source {
    Rex,
    Tmux,
    Herdr,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Rex => "Rex",
            Source::Tmux => "tmux",
            Source::Herdr => "herdr",
        }
    }
}

/// What a coding agent is doing. Ordered by how much it needs the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AgentState {
    Blocked,
    Error,
    Done,
    Working,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub name: String,
    pub state: AgentState,
    /// One line of the agent's own about it.
    pub message: Option<String>,
    /// Tells this report from the one before, where the source can.
    pub stamp: String,
}

/// Names a pane on one computer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PaneRef {
    pub source: Source,
    /// The session's id.
    pub session: String,
    pub tab: String,
    pub pane: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    pub id: String,
    pub title: String,
    /// The foreground program, when known.
    pub command: String,
    pub cwd: String,
    /// `[x, y, width, height]` as fractions of the tab.
    pub rect: [f32; 4],
    pub agent: Option<Agent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: String,
    pub title: String,
    /// A person called it so.
    pub named: bool,
    pub panes: Vec<Pane>,
    /// The focused pane's id.
    pub focused: String,
}

impl Tab {
    /// What to call it: the name a person gave it, else what the pane in
    /// front says.
    pub fn called(&self) -> &str {
        let pane = self.panes.iter().find(|p| p.id == self.focused).or(self.panes.first());
        match pane {
            Some(pane) if !self.named && !pane.title.is_empty() => &pane.title,
            _ => &self.title,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub source: Source,
    pub name: String,
    pub tabs: Vec<Tab>,
    pub active_tab: String,
}

impl Session {
    pub fn panes(&self) -> impl Iterator<Item = (&Tab, &Pane)> {
        self.tabs
            .iter()
            .flat_map(|tab| tab.panes.iter().map(move |pane| (tab, pane)))
    }

    /// The state that most needs the person among its agents.
    pub fn agent_state(&self) -> Option<AgentState> {
        self.panes()
            .filter_map(|(_, pane)| pane.agent.as_ref().map(|a| a.state))
            .min()
    }
}

/// How packets reach the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Route {
    /// Not known, or not through a mesh.
    #[default]
    Unknown,
    /// The same local network.
    Lan,
    /// Tailscale, peer to peer.
    Direct,
    /// Tailscale, through a relay.
    Relay,
}

/// What a computer offers, found when connecting.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Offer {
    /// `Darwin` or `Linux`.
    pub os: String,
    pub hostname: String,
    pub home: String,
    pub rex: Option<RexAt>,
    pub tmux: Option<String>,
    pub herdr: Option<String>,
    /// Where `mosh-server` is.
    pub mosh: Option<String>,
    /// Whether something answers on the screen sharing port.
    pub screen: bool,
    pub route: Route,
}

/// Where a Rex server can be reached on the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RexAt {
    /// The `rex` program, when found.
    pub program: Option<String>,
    pub socket: String,
}

/// The agents that can be started from here: what they are called, and what
/// a shell knows them by. One more line is one more in every menu.
pub const AGENTS: &[(&str, &str)] = &[("Claude Code", "claude"), ("Codex", "codex")];

/// Programs known to be coding agents, for multiplexers that do not say.
pub fn agent_name(command: &str) -> Option<&'static str> {
    let base = command.rsplit('/').next().unwrap_or(command);
    Some(match base.trim_start_matches('-') {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "gemini" => "Gemini",
        "cursor-agent" => "Cursor",
        "copilot" => "Copilot",
        "amp" => "Amp",
        "droid" => "Droid",
        "aider" => "Aider",
        "goose" => "Goose",
        "kimi" => "Kimi",
        "qwen" => "Qwen Code",
        "crush" => "Crush",
        "pi" => "Pi",
        _ => return None,
    })
}
