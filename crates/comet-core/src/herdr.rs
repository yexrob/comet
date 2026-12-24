//! herdr, through the JSON its own command line speaks.

use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    time::timeout,
};

use crate::{
    Agent, AgentState, Fault, Pane, PaneRef, Result, Session, Source, Tab, agent_name,
    pane::{Ended, PaneEnd, PaneEvent, PaneInput, Picture},
    ssh::Ssh,
};

#[derive(Clone)]
pub struct Herdr {
    ssh: Ssh,
    program: String,
}

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// A workspace of one of herdr's named servers: `server/workspace`.
fn split_id(session: &str) -> (&str, &str) {
    session.rsplit_once('/').unwrap_or(("default", session))
}

fn start_in(cwd: Option<&str>) -> String {
    cwd.map(|cwd| format!(" --cwd {}", quote(cwd))).unwrap_or_default()
}

impl Herdr {
    pub fn new(ssh: &Ssh, program: &str) -> Self {
        Self {
            ssh: ssh.clone(),
            program: quote(program),
        }
    }

    pub async fn sessions(&self) -> Result<Vec<Session>> {
        let servers = self.servers().await?;
        if servers.is_empty() {
            return Ok(Vec::new());
        }
        // One round trip for all of them: each snapshot is one line.
        let script: String = servers
            .iter()
            .map(|name| {
                format!(
                    "{} --session {} api snapshot 2>/dev/null | tr -d '\\n'; echo\n",
                    self.program,
                    quote(name)
                )
            })
            .collect();
        let snapshots = self.ssh.script(&script).await?;
        Ok(servers
            .iter()
            .zip(snapshots.lines())
            .flat_map(|(server, line)| {
                sessions(server, &serde_json::from_str(line).unwrap_or_default())
            })
            .collect())
    }

    async fn servers(&self) -> Result<Vec<String>> {
        let list = self
            .ssh
            .script(&format!("{} session list --json 2>/dev/null; exit 0\n", self.program))
            .await?;
        Ok(running(&list))
    }

    async fn run(&self, server: &str, arguments: &str) -> Result<Value> {
        let out = self
            .ssh
            .script(&format!(
                "{} --session {} {arguments} 2>&1\nexit 0\n",
                self.program,
                quote(server)
            ))
            .await?;
        let answer: Value = serde_json::from_str(out.trim()).unwrap_or_default();
        match answer["error"]["message"].as_str() {
            Some(message) => Err(Fault::Remote(format!("herdr: {message}"))),
            None => Ok(answer),
        }
    }

    pub async fn new_session(&self, name: &str, cwd: Option<&str>) -> Result<PaneRef> {
        let servers = self.servers().await?;
        let server = match servers.first() {
            Some(first) => servers.iter().find(|s| *s == "default").unwrap_or(first),
            None => {
                self.start().await?;
                "default"
            }
        };
        let made = self
            .run(server, &format!("workspace create --label {}{}", quote(name), start_in(cwd)))
            .await?;
        reference(server, &made["result"]["root_pane"])
    }

    /// herdr keeps running after its last window closes, but nobody may have
    /// opened it since the computer started.
    async fn start(&self) -> Result<()> {
        let program = &self.program;
        let script = format!(
            "nohup {program} server >/dev/null 2>&1 </dev/null &\n\
             for i in 1 2 3 4 5 6 7 8 9 10; do\n\
             sleep 0.3; {program} api snapshot >/dev/null 2>&1 && exit 0\ndone\n"
        );
        self.ssh.script(&script).await.map(drop)
    }

    pub async fn new_tab(&self, session: &str, cwd: Option<&str>) -> Result<PaneRef> {
        let (server, workspace) = split_id(session);
        let made = self
            .run(server, &format!("tab create --workspace {}{}", quote(workspace), start_in(cwd)))
            .await?;
        reference(server, &made["result"]["root_pane"])
    }

    pub async fn split(&self, at: &PaneRef, below: bool, cwd: Option<&str>) -> Result<PaneRef> {
        let way = if below { "down" } else { "right" };
        let (server, _) = split_id(&at.session);
        let made =
            self.run(server, &format!("pane split {} --direction {way}{}", quote(&at.pane), start_in(cwd))).await?;
        reference(server, &made["result"]["pane"])
    }

    /// The pane's terminal device, or a process in it.
    pub async fn seat(&self, at: &PaneRef) -> Result<String> {
        let (server, _) = split_id(&at.session);
        let answer = self
            .run(server, &format!("pane process-info --pane {}", quote(&at.pane)))
            .await?;
        let info = &answer["result"]["process_info"];
        info["tty"]
            .as_str()
            .map(str::to_owned)
            .or(info["shell_pid"].as_u64().map(|pid| pid.to_string()))
            .ok_or_else(|| Fault::Remote("nothing runs in this pane".into()))
    }

    pub async fn close_pane(&self, at: &PaneRef) -> Result<()> {
        let (server, _) = split_id(&at.session);
        self.run(server, &format!("pane close {}", quote(&at.pane)))
            .await
            .map(drop)
    }

    pub async fn close_tab(&self, session: &str, tab: &str) -> Result<()> {
        let (server, _) = split_id(session);
        self.run(server, &format!("tab close {}", quote(tab)))
            .await
            .map(drop)
    }

    pub async fn close_session(&self, session: &str) -> Result<()> {
        let (server, workspace) = split_id(session);
        self.run(server, &format!("workspace close {}", quote(workspace)))
            .await
            .map(drop)
    }

    /// Without a name, it is called by itself again.
    pub async fn rename_tab(&self, session: &str, tab: &str, name: &str) -> Result<()> {
        let (server, _) = split_id(session);
        let name = if name.is_empty() {
            let known = self.run(server, &format!("tab get {}", quote(tab))).await?;
            let number = &known["result"]["tab"]["number"];
            number.as_u64().ok_or_else(|| Fault::Remote("herdr: this tab has no number".into()))?.to_string()
        } else {
            name.to_owned()
        };
        self.run(server, &format!("tab rename {} {}", quote(tab), quote(&name))).await.map(drop)
    }

    pub async fn rename_session(&self, session: &str, name: &str) -> Result<()> {
        let (server, workspace) = split_id(session);
        self.run(server, &format!("workspace rename {} {}", quote(workspace), quote(name)))
            .await
            .map(drop)
    }

    pub async fn write(&self, at: &PaneRef, data: &[u8]) -> Result<()> {
        let (server, _) = split_id(&at.session);
        let text = String::from_utf8_lossy(data);
        self.run(server, &format!("pane send-text {} {}", quote(&at.pane), quote(&text)))
            .await
            .map(drop)
    }

    /// What the pane shows now, without opening it.
    pub async fn peek(&self, at: &PaneRef) -> Result<Picture> {
        let (server, _) = split_id(&at.session);
        let screen = self
            .ssh
            .script(&format!(
                "{} --session {} pane read {} --source visible --format ansi 2>/dev/null\nexit 0\n",
                self.program,
                quote(server),
                quote(&at.pane)
            ))
            .await?;
        Ok(Picture::of(&screen))
    }

    pub async fn serve(&self, at: &PaneRef, end: &mut PaneEnd) -> Ended {
        match self.stream(at, end).await {
            Ok(ended) => ended,
            Err(Fault::Remote(message)) => {
                log::warn!("the herdr pane ended: {message}");
                Ended::Lost
            }
            Err(_) => Ended::Lost,
        }
    }

    async fn stream(&self, at: &PaneRef, end: &mut PaneEnd) -> Result<Ended> {
        let (server, _) = split_id(&at.session);
        let pipe = self
            .ssh
            .spawn(&format!(
                "{} --session {} terminal session control {} --takeover --cols {} --rows {}",
                self.program,
                quote(server),
                quote(&at.pane),
                end.cols,
                end.rows
            ))
            .await?;
        let (read, mut write) = tokio::io::split(pipe);
        let mut lines = BufReader::with_capacity(64 << 10, read);
        let mut line = Vec::new();
        let mut size = (0, 0);
        loop {
            tokio::select! {
                read = lines.read_until(b'\n', &mut line) => {
                    if read? == 0 {
                        return Ok(Ended::Lost);
                    }
                    let message = parse(&line);
                    line.clear();
                    match message {
                        Some(Heard::Frame(frame)) => {
                            for event in frame.events(&mut size) {
                                if end.events.send(event).await.is_err() {
                                    release(&mut write).await;
                                    return Ok(Ended::Released);
                                }
                            }
                        }
                        Some(Heard::Closed) => return Ok(Ended::Closed),
                        None => {}
                    }
                }
                input = end.input.recv() => {
                    let command = match input {
                        None => {
                            release(&mut write).await;
                            return Ok(Ended::Released);
                        }
                        Some(PaneInput::Bytes(bytes)) => {
                            json!({"type": "terminal.input", "bytes": BASE64_STANDARD.encode(bytes)})
                        }
                        Some(PaneInput::Resize { cols, rows }) => {
                            (end.cols, end.rows) = (cols, rows);
                            json!({"type": "terminal.resize", "cols": cols, "rows": rows})
                        }
                        Some(PaneInput::Scroll(0)) => continue,
                        Some(PaneInput::Scroll(lines)) => json!({
                            "type": "terminal.scroll",
                            "direction": if lines < 0 { "up" } else { "down" },
                            "lines": lines.unsigned_abs(),
                        }),
                    };
                    write.write_all(format!("{command}\n").as_bytes()).await?;
                }
            }
        }
    }
}

async fn release<W: tokio::io::AsyncWrite + Unpin>(write: &mut W) {
    let release = write.write_all(b"{\"type\":\"terminal.release\"}\n");
    let _ = timeout(Duration::from_secs(2), release).await;
    let _ = write.flush().await;
}

fn reference(server: &str, pane: &Value) -> Result<PaneRef> {
    let id = |key: &str| pane[key].as_str().unwrap_or_default().to_owned();
    if id("pane_id").is_empty() {
        return Err(Fault::Remote("herdr did not name the new pane".into()));
    }
    Ok(PaneRef {
        source: Source::Herdr,
        session: format!("{server}/{}", id("workspace_id")),
        tab: id("tab_id"),
        pane: id("pane_id"),
    })
}

enum Heard {
    Frame(Frame),
    Closed,
}

#[derive(serde::Deserialize)]
struct Frame {
    bytes: String,
    full: bool,
    width: u16,
    height: u16,
}

fn parse(line: &[u8]) -> Option<Heard> {
    let message: Value = serde_json::from_slice(line).ok()?;
    match message["type"].as_str()? {
        "terminal.frame" => serde_json::from_value(message).ok().map(Heard::Frame),
        "terminal.closed" => Some(Heard::Closed),
        _ => None,
    }
}

impl Frame {
    fn events(self, size: &mut (u16, u16)) -> Vec<PaneEvent> {
        let mut events = Vec::with_capacity(3);
        // herdr draws whole screens, so an old one must not show through.
        if self.full {
            events.push(PaneEvent::Reset);
        }
        if self.full || *size != (self.width, self.height) {
            *size = (self.width, self.height);
            events.push(PaneEvent::Resize {
                cols: self.width,
                rows: self.height,
            });
        }
        events.push(PaneEvent::Data(
            BASE64_STANDARD.decode(self.bytes).unwrap_or_default(),
        ));
        events
    }
}

/// The names of the servers that run.
fn running(list: &str) -> Vec<String> {
    let list: Value = serde_json::from_str(list).unwrap_or_default();
    let sessions = list["sessions"].as_array().cloned().unwrap_or_default();
    sessions
        .iter()
        .filter(|s| s["running"] == true)
        .filter_map(|s| s["name"].as_str().map(str::to_owned))
        .collect()
}

fn sessions(server: &str, answer: &Value) -> Vec<Session> {
    let snapshot = &answer["result"]["snapshot"];
    let list = |key: &str| snapshot[key].as_array().cloned().unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let (panes, tabs, layouts) = (list("panes"), list("tabs"), list("layouts"));

    list("workspaces")
        .iter()
        .map(|workspace| {
            let id = &workspace["workspace_id"];
            let tabs = tabs
                .iter()
                .filter(|t| t["workspace_id"] == *id)
                .map(|tab| {
                    let layout = layouts.iter().find(|l| l["tab_id"] == tab["tab_id"]);
                    let panes: Vec<Pane> = panes
                        .iter()
                        .filter(|p| p["tab_id"] == tab["tab_id"])
                        .map(|p| pane(p, layout))
                        .collect();
                    let focused = layout
                        .map(|l| text(&l["focused_pane_id"]))
                        .or(panes.first().map(|p| p.id.clone()))
                        .unwrap_or_default();
                    // Without a name of its own, a tab is called its number.
                    let label = text(&tab["label"]);
                    let named = label != tab["number"].to_string();
                    let title = if !named {
                        let pane = panes.iter().find(|p| p.id == focused);
                        pane.map_or(label, |p| p.title.clone())
                    } else {
                        label
                    };
                    Tab {
                        id: text(&tab["tab_id"]),
                        title,
                        named,
                        panes,
                        focused,
                    }
                })
                .collect();
            Session {
                id: format!("{server}/{}", text(id)),
                source: Source::Herdr,
                name: text(&workspace["label"]),
                tabs,
                active_tab: text(&workspace["active_tab_id"]),
            }
        })
        .collect()
}

fn pane(pane: &Value, layout: Option<&Value>) -> Pane {
    let text = |key: &str| {
        pane[key]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let cwd = text("foreground_cwd").or(text("cwd")).unwrap_or_default();
    let agent = text("agent").map(|agent| Agent {
        name: text("display_agent")
            .or(agent_name(&agent).map(str::to_owned))
            .unwrap_or(agent),
        state: match pane["agent_status"].as_str() {
            Some("blocked") => AgentState::Blocked,
            Some("working") => AgentState::Working,
            Some("done") => AgentState::Done,
            _ => AgentState::Idle,
        },
        message: text("title"),
        stamp: String::new(),
    });
    let rect = layout.and_then(|layout| {
        let panes = layout["panes"].as_array()?;
        let rect = &panes.iter().find(|p| p["pane_id"] == pane["pane_id"])?["rect"];
        let number = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
        let (w, h) = (
            number(&layout["area"]["width"]).max(1.0),
            number(&layout["area"]["height"]).max(1.0),
        );
        Some([
            (number(&rect["x"]) - number(&layout["area"]["x"])) / w,
            (number(&rect["y"]) - number(&layout["area"]["y"])) / h,
            number(&rect["width"]) / w,
            number(&rect["height"]) / h,
        ])
    });
    let folder = cwd.rsplit('/').next().unwrap_or_default().to_owned();
    Pane {
        id: text("pane_id").unwrap_or_default(),
        title: text("label")
            .or(text("title"))
            .or(text("terminal_title_stripped"))
            .unwrap_or(folder),
        command: text("agent").unwrap_or_default(),
        cwd,
        rect: rect.unwrap_or([0.0, 0.0, 1.0, 1.0]),
        agent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_snapshot() {
        // Printed by herdr 0.9.5.
        let answer = serde_json::from_str(include_str!("../tests/herdr-snapshot.json")).unwrap();
        let sessions = sessions("default", &answer);
        assert_eq!(sessions.len(), 1);
        let session = &sessions[0];
        assert_eq!((session.id.as_str(), session.name.as_str()), ("default/w1", "demo"));
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.tabs[0].panes[1].rect, [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(session.tabs[1].title, "two");
        assert_eq!(session.agent_state(), Some(AgentState::Blocked));
        assert_eq!(session.tabs[0].panes[0].agent.as_ref().unwrap().name, "Claude Code");
    }

    #[test]
    fn a_full_frame_starts_over() {
        let line = br#"{"type":"terminal.frame","bytes":"aGk=","encoding":"ansi","full":true,"seq":1,"width":50,"height":12}"#;
        let Some(Heard::Frame(frame)) = parse(line) else { panic!() };
        let events = frame.events(&mut (0, 0));
        assert_eq!(
            events,
            [
                PaneEvent::Reset,
                PaneEvent::Resize { cols: 50, rows: 12 },
                PaneEvent::Data(b"hi".to_vec())
            ]
        );
    }
}
