//! Rex: its server API (`rex.control.v1` and `rex.data.terminal.v1`, which
//! every Rex server documents at `/llms.txt`), over the server's own socket.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt, future::join_all, stream::SplitSink};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

use crate::{
    Agent, AgentState, Fault, Pane, PaneRef, Result, RexAt, Session, Source, Tab, agent_name,
    pane::{Ended, PaneEnd, PaneEvent, PaneInput, Picture},
    ssh::{BoxPipe, Ssh},
};

const CONTROL: &str = "rex.control.v1";
const TERMINAL: &str = "rex.data.terminal.v1";
/// The revision this code was written against.
const REVISION: u32 = 31;
const CREATOR: &str = "com.superlogical.terminal";
const SHELL: &str = "com.superlogical.terminal.shell";

type Socket = WebSocketStream<BoxPipe>;
type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value>>>>>;

/// The control connection to one Rex server.
#[derive(Clone)]
pub struct Rex {
    ssh: Ssh,
    at: RexAt,
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next: Arc<AtomicU64>,
    known: Arc<Mutex<Known>>,
    changed: Arc<Notify>,
    closed: watch::Receiver<bool>,
}

/// What was learned about blocks, so that a change reads only its block.
#[derive(Default)]
struct Known {
    attached: HashSet<String>,
    blocks: HashMap<String, Block>,
    stale: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
struct Block {
    title: String,
    command: String,
    cwd: String,
    agent: Option<Agent>,
}

async fn open(ssh: &Ssh, at: &RexAt, path: &str, protocol: &'static str) -> Result<Socket> {
    let pipe = match (ssh.unix(&at.socket).await, &at.program) {
        (Ok(pipe), _) => pipe,
        // An SSH server may refuse to forward sockets. Rex has a command for
        // that case.
        (Err(_), Some(program)) => {
            let program = program.replace('\'', r"'\''");
            ssh.spawn(&format!("'{program}' __internal dial-stdio"))
                .await?
        }
        (Err(error), None) => return Err(error),
    };
    let mut request = format!("ws://localhost{path}")
        .into_client_request()
        .map_err(web)?;
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(protocol),
    );
    let (socket, _) = client_async(request, pipe).await.map_err(web)?;
    Ok(socket)
}

fn web(error: tokio_tungstenite::tungstenite::Error) -> Fault {
    use tokio_tungstenite::tungstenite::Error;
    match error {
        Error::ConnectionClosed | Error::AlreadyClosed | Error::Io(_) => Fault::Lost,
        other => Fault::Remote(format!("Rex: {other}")),
    }
}

/// A new shell. Rex starts it at home when the folder is gone.
fn shell_in(cwd: Option<&str>) -> Value {
    match cwd {
        Some(cwd) => json!({"block": {"flavor": SHELL, "options": {"cwd": cwd}}}),
        None => json!({"block": {"flavor": SHELL}}),
    }
}

impl Rex {
    pub async fn connect(ssh: &Ssh, at: &RexAt) -> Result<Self> {
        let mut socket = open(ssh, at, "/api/control", CONTROL).await?;
        let hello = json!({
            "type": "hello",
            "api_revision": REVISION,
            "client": {"kind": "app", "platform": "ios", "name": "Comet",
                       "version": env!("CARGO_PKG_VERSION")},
        });
        socket
            .send(Message::text(hello.to_string()))
            .await
            .map_err(web)?;
        let welcome = loop {
            match socket.next().await.ok_or(Fault::Lost)?.map_err(web)? {
                Message::Text(text) => break parse(&text),
                Message::Close(frame) => {
                    let why = frame.map(|f| f.reason.to_string()).unwrap_or_default();
                    return Err(Fault::Remote(format!("Rex: {why}")));
                }
                _ => {}
            }
        };
        if welcome["type"] != "welcome" || welcome["protocol"] != CONTROL {
            return Err(Fault::Remote("Rex: unexpected answer".into()));
        }

        let (out, mut outgoing) = mpsc::unbounded_channel::<Message>();
        let (sink, mut stream) = socket.split();
        let (close, closed) = watch::channel(false);
        let rex = Self {
            ssh: ssh.clone(),
            at: at.clone(),
            out,
            pending: Pending::default(),
            next: Arc::default(),
            known: Arc::default(),
            changed: Arc::default(),
            closed,
        };
        let (pending, known, changed) =
            (rex.pending.clone(), rex.known.clone(), rex.changed.clone());
        tokio::spawn(async move {
            let mut sink: SplitSink<Socket, Message> = sink;
            loop {
                tokio::select! {
                    message = outgoing.recv() => match message {
                        Some(message) => if sink.send(message).await.is_err() { break },
                        // The last handle is gone. A close frame ends the
                        // client at once, which frees the panes it owned.
                        None => { let _ = sink.close().await; break }
                    },
                    message = stream.next() => match message {
                        Some(Ok(Message::Text(text))) => receive(&text, &pending, &known, &changed),
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => break,
                    },
                }
            }
            let _ = close.send(true);
            pending.lock().unwrap().clear();
            changed.notify_one();
        });
        rex.call(
            "session.bootstrap",
            json!({"event_scope": "all", "attach_session_ids": []}),
        )
            .await?;
        Ok(rex)
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Resolves when the sessions may have changed.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    async fn call(&self, method: &str, payload: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed).to_string();
        let (sender, answer) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), sender);
        let request = json!({"type": "request", "id": id, "method": method, "payload": payload});
        self.out
            .send(Message::text(request.to_string()))
            .map_err(|_| Fault::Lost)?;
        match tokio::time::timeout(Duration::from_secs(15), answer).await {
            Ok(answer) => answer.map_err(|_| Fault::Lost)?,
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(Fault::Remote(format!("Rex did not answer {method}")))
            }
        }
    }

    async fn terminal(&self, session: &str, block: &str, method: &str, args: Value) -> Result<Value> {
        self.call(
            &format!("{CREATOR}.{method}"),
            json!({"session_id": session, "block_id": block, "args": args}),
        )
        .await
    }

    /// A process in the pane's terminal.
    pub async fn seat(&self, at: &PaneRef) -> Result<String> {
        let process = self.terminal(&at.session, &at.pane, "process", json!({})).await?;
        match process["foreground"]["pid"].as_u64() {
            Some(pid) => Ok(pid.to_string()),
            None => Err(Fault::Remote("nothing runs in this pane".into())),
        }
    }

    pub async fn sessions(&self) -> Result<Vec<Session>> {
        let list = self.call("session.list", json!({})).await?;
        let ids: Vec<String> = array(&list["sessions"])
            .filter_map(|s| s["session_id"].as_str().map(str::to_owned))
            .collect();
        let views = join_all(ids.iter().map(|id| self.view(id))).await;
        let mut sessions = Vec::new();
        for view in views {
            match view {
                Ok(view) => sessions.push(view),
                Err(Fault::Lost) => return Err(Fault::Lost),
                // It ended while it was read.
                Err(error) => log::debug!("a Rex session was skipped: {error}"),
            }
        }
        Ok(sessions)
    }

    async fn view(&self, id: &str) -> Result<Session> {
        let attached = self.known.lock().unwrap().attached.contains(id);
        if !attached {
            self.call("session.attach", json!({"session_id": id})).await?;
            self.known.lock().unwrap().attached.insert(id.to_owned());
        }
        let view = self.call("session.view", json!({"session_id": id})).await?;
        let blocks: Vec<&str> = array(&view["windows"])
            .flat_map(|w| array(&w["layers"]))
            .flat_map(|l| array(&l["blocks"]))
            .filter(|b| b["creator_name"] == CREATOR)
            .filter_map(|b| b["block_id"].as_str())
            .collect();
        join_all(blocks.iter().map(|block| self.learn(id, block))).await;
        let known = self.known.lock().unwrap();
        Ok(session(&view, &known.blocks))
    }

    async fn learn(&self, session: &str, block: &str) {
        {
            let mut known = self.known.lock().unwrap();
            let stale = known.stale.remove(block);
            if known.blocks.contains_key(block) && !stale {
                return;
            }
        }
        let (title, process, status) = tokio::join!(
            self.terminal(session, block, "title", json!({})),
            self.terminal(session, block, "process", json!({})),
            self.terminal(session, block, "program_status", json!({})),
        );
        let foreground = process.map(|p| p["foreground"].clone()).unwrap_or_default();
        let command = foreground["script"]
            .as_str()
            .or(foreground["argv0"].as_str().filter(|a| !a.contains(' ')))
            .or(foreground["name"].as_str())
            .map(base_name)
            .unwrap_or_default();
        let agent = agent(&status.unwrap_or_default()["records"], &command);
        let learned = Block {
            title: text(&title.unwrap_or_default()["title"]),
            cwd: text(&foreground["cwd"]),
            command,
            agent,
        };
        self.known
            .lock()
            .unwrap()
            .blocks
            .insert(block.to_owned(), learned);
    }

    /// Streams a pane until it ends or is let go.
    /// What the pane shows now, without opening it.
    pub async fn peek(&self, at: &PaneRef) -> Result<Picture> {
        // It gives the whole history, oldest first: the end is what shows.
        const MOST: u64 = 48 << 10;
        let ask = |method, args| self.terminal(&at.session, &at.pane, method, args);
        let all = ask("format", json!({"format": "vt", "max_bytes": MOST})).await?;
        let Some(id) = all["id"].as_u64() else {
            return Ok(Picture::of(all["content"].as_str().unwrap_or_default()));
        };
        let from = all["total"].as_u64().unwrap_or_default().saturating_sub(MOST);
        let end = ask("blob_read", json!({"id": id, "offset": from, "max_bytes": MOST})).await?;
        let end = end["data"].as_str().unwrap_or_default();
        Ok(Picture::of(end.split_once('\n').map_or(end, |(_, whole)| whole)))
    }

    pub async fn serve(&self, at: &PaneRef, end: &mut PaneEnd) -> Ended {
        let ended = self.stream(at, end).await;
        // Let go of the size: the pane goes back to whoever had it.
        let _ = self
            .call(
                "session.disown_block",
                json!({"session_id": at.session, "block_ids": [at.pane]}),
            )
            .await;
        match ended {
            Ok(ended) => ended,
            Err(Fault::Remote(message)) => {
                log::warn!("the Rex pane ended: {message}");
                Ended::Closed
            }
            Err(_) => Ended::Lost,
        }
    }

    async fn stream(&self, at: &PaneRef, end: &mut PaneEnd) -> Result<Ended> {
        let (session, block) = (at.session.as_str(), at.pane.as_str());
        if !self.known.lock().unwrap().attached.contains(session) {
            self.call("session.attach", json!({"session_id": session}))
                .await?;
            self.known
                .lock()
                .unwrap()
                .attached
                .insert(session.to_owned());
        }
        self.call(
            "session.own_block",
            json!({"session_id": session, "block_ids": [block], "mode": "take"}),
        )
        .await?;
        self.resize(session, block, end.cols, end.rows).await?;
        let ticket = self
            .call(
                "data.connect",
                json!({"session_id": session, "block_id": block, "data_ref_id": "terminal",
                       "subprotocol": TERMINAL}),
            )
            .await?;
        let ticket = BASE64_URL_SAFE_NO_PAD
            .decode(ticket["ticket"].as_str().unwrap_or_default())
            .map_err(|e| Fault::Remote(e.to_string()))?;
        let mut data = open(&self.ssh, &self.at, "/api/data", TERMINAL).await?;
        data.send(Message::binary([&[0x01], ticket.as_slice()].concat()))
            .await
            .map_err(web)?;
        let nonce = loop {
            match data.next().await.ok_or(Fault::Lost)?.map_err(web)? {
                Message::Binary(b) if b.len() == 32 && b[0] == 0x81 => {
                    break u64::from_le_bytes(b[24..32].try_into().unwrap());
                }
                Message::Binary(b) => {
                    return Err(Fault::Remote(format!("Rex refused the stream: {b:02x?}")));
                }
                Message::Close(_) => return Err(Fault::Lost),
                _ => {}
            }
        };

        let mut splitter = Splitter::new(nonce);
        let mut typed = Vec::new();
        loop {
            tokio::select! {
                message = data.next() => match message {
                    Some(Ok(Message::Binary(bytes))) => {
                        for event in splitter.push(&bytes) {
                            if end.events.send(event).await.is_err() {
                                let _ = data.close(None).await;
                                return Ok(Ended::Released);
                            }
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let code = frame.map_or(1000, |f| u16::from(f.code));
                        return Ok(if matches!(code, 1000 | 4000) { Ended::Closed } else { Ended::Lost });
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => return Ok(Ended::Lost),
                },
                input = end.input.recv() => {
                    let Some(mut input) = input else {
                        let _ = data.close(None).await;
                        return Ok(Ended::Released);
                    };
                    // Keys typed while the last write was on its way go
                    // together: block calls are not ordered, so each write
                    // waits for the one before.
                    loop {
                        match input {
                            PaneInput::Bytes(bytes) => typed.extend(bytes),
                            PaneInput::Resize { cols, rows } => {
                                (end.cols, end.rows) = (cols, rows);
                                self.resize(session, block, cols, rows).await?;
                            }
                            PaneInput::Scroll(_) => {}
                        }
                        match end.input.try_recv() {
                            Ok(more) => input = more,
                            Err(_) => break,
                        }
                    }
                    for chunk in utf8_chunks(&std::mem::take(&mut typed), 16 << 10) {
                        self.terminal(session, block, "write", json!({"data": chunk})).await?;
                    }
                }
            }
        }
    }

    async fn resize(&self, session: &str, block: &str, cols: u16, rows: u16) -> Result<()> {
        self.terminal(session, block, "resize", json!({"columns": cols, "rows": rows}))
            .await
            .map(drop)
    }

    pub async fn new_session(&self, name: &str, cwd: Option<&str>) -> Result<PaneRef> {
        let made = self
            .call(
                "session.create",
                json!({"label": name, "initial_windows": [{"layout": shell_in(cwd)}]}),
            )
            .await?;
        let window = &made["initial_windows"][0];
        Ok(reference(&made["session_id"], &window["window_id"], &window["block_ids"][0]))
    }

    pub async fn new_tab(&self, session: &str, cwd: Option<&str>) -> Result<PaneRef> {
        let made = self
            .call(
                "session.new_window",
                json!({"session_id": session, "layout": shell_in(cwd)}),
            )
            .await?;
        Ok(reference(&json!(session), &made["window_id"], &made["block_ids"][0]))
    }

    pub async fn focus(&self, at: &PaneRef) -> Result<()> {
        self.call(
            "session.focus_block",
            json!({"session_id": at.session, "block_id": at.pane}),
        )
        .await
        .map(drop)
    }

    pub async fn split(&self, at: &PaneRef, below: bool, cwd: Option<&str>) -> Result<PaneRef> {
        let direction = if below { "vertical" } else { "horizontal" };
        let made = self.call(
            "session.new_split",
            json!({"session_id": at.session, "anchor_id": at.pane, "direction": direction, "side": "after",
                   "layout": shell_in(cwd)}),
        )
        .await?;
        let pane = made["block_ids"][0].as_str().ok_or_else(|| Fault::Remote("Rex did not name the new pane".into()))?;
        Ok(PaneRef { pane: pane.to_owned(), ..at.clone() })
    }

    pub async fn close_pane(&self, at: &PaneRef) -> Result<()> {
        self.call(
            "block.close",
            json!({"session_id": at.session, "block_id": at.pane, "undoable": true}),
        )
        .await
        .map(drop)
    }

    pub async fn close_tab(&self, session: &str, tab: &str) -> Result<()> {
        self.call(
            "session.close_window",
            json!({"session_id": session, "window_id": tab, "undoable": true}),
        )
        .await
        .map(drop)
    }

    pub async fn close_session(&self, session: &str) -> Result<()> {
        self.call("session.destroy", json!({"session_id": session}))
            .await
            .map(drop)
    }

    /// Without a name, it is called by itself again.
    pub async fn rename_tab(&self, session: &str, tab: &str, name: &str) -> Result<()> {
        self.call("session.set_window_label", json!({"session_id": session, "window_id": tab, "label": name}))
            .await
            .map(drop)
    }

    pub async fn rename_session(&self, session: &str, name: &str) -> Result<()> {
        self.call("session.set_label", json!({"session_id": session, "label": name}))
            .await
            .map(drop)
    }

    /// Types into a pane without opening it.
    pub async fn write(&self, at: &PaneRef, data: &[u8]) -> Result<()> {
        for chunk in utf8_chunks(data, 16 << 10) {
            self.terminal(&at.session, &at.pane, "write", json!({"data": chunk}))
                .await?;
        }
        Ok(())
    }
}

fn reference(session: &Value, tab: &Value, pane: &Value) -> PaneRef {
    PaneRef {
        source: Source::Rex,
        session: text(session),
        tab: text(tab),
        pane: text(pane),
    }
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_default()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn array(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn base_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.trim_start_matches('-');
    name.strip_suffix(".js").unwrap_or(name).to_owned()
}

fn receive(message: &str, pending: &Pending, known: &Mutex<Known>, changed: &Notify) {
    let mut message = parse(message);
    match message["type"].as_str() {
        Some("response") => {
            let waiting = pending
                .lock()
                .unwrap()
                .remove(message["id"].as_str().unwrap_or_default());
            if let Some(waiting) = waiting {
                let _ = waiting.send(match message.get("error") {
                    Some(error) => Err(Fault::Remote(text(&error["message"]))),
                    None => Ok(message["payload"].take()),
                });
            }
        }
        Some("event") => {
            let event = &message["payload"];
            let changes = match event["type"].as_str() {
                Some("session_created" | "session_moved") => true,
                Some("session_destroyed") => {
                    let id = text(&event["payload"]["session_id"]);
                    known.lock().unwrap().attached.remove(&id);
                    true
                }
                Some("session_event") => {
                    let event = &event["payload"]["event"];
                    let block = event["payload"]["block_id"].as_str().unwrap_or_default();
                    match event["type"].as_str() {
                        Some("session_view_changed" | "session_label_changed") => true,
                        Some("block_closed") => {
                            known.lock().unwrap().blocks.remove(block);
                            true
                        }
                        Some("block_event") => {
                            let name = event["payload"]["name"].as_str().unwrap_or_default();
                            let about = ["title", "process", "program_status", "pwd"];
                            let relevant = about.iter().any(|a| name.starts_with(a));
                            if relevant {
                                known.lock().unwrap().stale.insert(block.to_owned());
                            }
                            relevant
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            if changes {
                changed.notify_one();
            }
        }
        _ => {}
    }
}

fn session(view: &Value, blocks: &HashMap<String, Block>) -> Session {
    let tabs = array(&view["windows"])
        .map(|window| {
            let mut panes = Vec::new();
            for layer in array(&window["layers"]) {
                place(&layer["layout"], blocks, &mut panes);
            }
            // Only terminals can be shown.
            panes.retain(|p: &Pane| blocks.contains_key(&p.id));
            let focused = window["focused_block_id"]
                .as_str()
                .filter(|id| panes.iter().any(|p| p.id == *id))
                .map(str::to_owned)
                .or(panes.first().map(|p| p.id.clone()))
                .unwrap_or_default();
            let label = text(&window["label"]);
            // Rex names a tab after its id until a person does.
            let named = !label.is_empty() && !label.starts_with("Window ");
            let title = if !named {
                panes
                    .iter()
                    .find(|p| p.id == focused)
                    .map(|p| p.title.clone())
                    .unwrap_or(label)
            } else {
                label
            };
            Tab {
                id: text(&window["window_id"]),
                title,
                named,
                panes,
                focused,
            }
        })
        .filter(|tab| !tab.panes.is_empty())
        .collect();
    Session {
        id: text(&view["session_id"]),
        source: Source::Rex,
        name: text(&view["label"]),
        tabs,
        active_tab: text(&view["active_window_id"]),
    }
}

fn place(node: &Value, blocks: &HashMap<String, Block>, panes: &mut Vec<Pane>) {
    if let Some(split) = node.get("split").filter(|s| s.is_object()) {
        place(&split["before"], blocks, panes);
        place(&split["after"], blocks, panes);
    } else if let Some(id) = node["block_id"].as_str() {
        let block = blocks.get(id).cloned().unwrap_or_default();
        let at = |i: usize| node["rect"][i].as_f64().unwrap_or(0.0) as f32;
        panes.push(Pane {
            id: id.to_owned(),
            title: if block.title.is_empty() {
                block.command.clone()
            } else {
                block.title
            },
            command: block.command,
            cwd: block.cwd,
            rect: [at(0), at(1), at(2), at(3)],
            agent: block.agent,
        });
    }
}

/// The agent in a pane: from what programs report, else from the program's
/// name.
fn agent(records: &Value, command: &str) -> Option<Agent> {
    let state = |record: &Value| match record["state"].as_str() {
        Some("blocked") => AgentState::Blocked,
        Some("error") => AgentState::Error,
        Some("done") => AgentState::Done,
        Some("working") => AgentState::Working,
        _ => AgentState::Idle,
    };
    let known = agent_name(command);
    let Some(record) = array(records).min_by_key(|r| state(r)) else {
        return known.map(|name| Agent {
            name: name.to_owned(),
            state: AgentState::Idle,
            message: None,
            stamp: String::new(),
        });
    };
    let app = record["effective_app"].as_str().or(record["app"].as_str());
    let name = app.and_then(agent_name).or(known).or(app)?;
    Some(Agent {
        name: name.to_owned(),
        state: state(record),
        message: record["msg"]
            .as_str()
            .or(record["title"].as_str())
            .map(str::to_owned),
        stamp: record["updated_at"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Cuts `bytes` in pieces of valid UTF-8 of at most `max` bytes. JSON cannot
/// carry anything else, and nothing typed is anything else.
fn utf8_chunks(bytes: &[u8], max: usize) -> Vec<String> {
    let all = String::from_utf8_lossy(bytes);
    let mut rest = all.as_ref();
    let mut chunks = Vec::new();
    while !rest.is_empty() {
        let cut = rest.floor_char_boundary(max.min(rest.len()));
        chunks.push(rest[..cut].to_owned());
        rest = &rest[cut..];
    }
    chunks
}

/// Takes Rex's own messages out of a terminal stream: `ESC _ rex1;<nonce>;`,
/// JSON, `ESC \`. The first one also marks where the snapshot ends.
struct Splitter {
    marker: Vec<u8>,
    held: Vec<u8>,
    /// Where the next marker can begin in `held`: what is before was looked
    /// at.
    from: usize,
    in_snapshot: bool,
}

/// Rex's messages are short. Past this, what looked like one is output.
const LONGEST: usize = 64 << 10;

impl Splitter {
    fn new(nonce: u64) -> Self {
        Self {
            marker: format!("\x1b_rex1;{nonce};").into_bytes(),
            held: Vec::new(),
            from: 0,
            in_snapshot: true,
        }
    }

    fn push(&mut self, bytes: &[u8]) -> Vec<PaneEvent> {
        let mut events = Vec::new();
        self.held.extend_from_slice(bytes);
        loop {
            let found = find(&self.held[self.from..], &self.marker);
            let Some(start) = found.map(|i| i + self.from) else {
                let cut = self.held.len() - partial(&self.held, &self.marker);
                if self.in_snapshot {
                    self.from = cut;
                } else {
                    self.output(cut, &mut events);
                }
                return events;
            };
            self.from = start;
            let body = start + self.marker.len();
            let Some(length) = find(&self.held[body..], b"\x1b\\") else {
                if self.held.len() - body > LONGEST {
                    self.output(body, &mut events);
                    continue;
                }
                // Send what is before it; the rest has not arrived.
                if !self.in_snapshot {
                    self.output(start, &mut events);
                }
                return events;
            };
            let message: Value =
                serde_json::from_slice(&self.held[body..body + length]).unwrap_or_default();
            if self.in_snapshot {
                self.in_snapshot = false;
                events.push(PaneEvent::Snapshot(self.held.drain(..start).collect()));
                self.held.drain(..self.marker.len() + length + 2);
            } else {
                self.output(start, &mut events);
                self.held.drain(..self.marker.len() + length + 2);
            }
            self.from = 0;
            match message["type"].as_str() {
                Some("resize") => {
                    let size = |key: &str| message[key].as_u64().unwrap_or(0) as u16;
                    if size("cols") > 0 && size("rows") > 0 {
                        events.push(PaneEvent::Resize {
                            cols: size("cols"),
                            rows: size("rows"),
                        });
                    }
                }
                // The theme on the phone is the phone's.
                _ => {}
            }
        }
    }

    fn output(&mut self, to: usize, events: &mut Vec<PaneEvent>) {
        if to > 0 {
            events.push(PaneEvent::Data(self.held.drain(..to).collect()));
        }
        self.from = 0;
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let first = needle[0];
    let mut from = 0;
    while let Some(at) = haystack[from..].iter().position(|b| *b == first) {
        let at = from + at;
        if haystack[at..].starts_with(needle) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// How many bytes at the end of `held` could begin `marker`.
fn partial(held: &[u8], marker: &[u8]) -> usize {
    (1..marker.len().min(held.len() + 1))
        .rev()
        .find(|n| held.ends_with(&marker[..*n]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESIZE: &str = "\x1b_rex1;7;{\"type\":\"resize\",\"cols\":50,\"rows\":20}\x1b\\";

    fn feed(chunks: &[&[u8]]) -> Vec<PaneEvent> {
        let mut splitter = Splitter::new(7);
        let mut events: Vec<PaneEvent> = Vec::new();
        for event in chunks.iter().flat_map(|c| splitter.push(c)) {
            match (events.last_mut(), event) {
                (Some(PaneEvent::Data(last)), PaneEvent::Data(more)) => last.extend(more),
                (_, event) => events.push(event),
            }
        }
        events
    }

    #[test]
    fn splits_a_stream_however_it_is_cut() {
        let stream = format!("SNAP{RESIZE}ab\x1b[31mc\x1b_rex1;8;{{}}\x1b\\d{RESIZE}e\x1b_r!");
        let resize = PaneEvent::Resize { cols: 50, rows: 20 };
        let expected = vec![
            PaneEvent::Snapshot(b"SNAP".to_vec()),
            resize.clone(),
            // Another nonce is a program's imitation, and stays.
            PaneEvent::Data(b"ab\x1b[31mc\x1b_rex1;8;{}\x1b\\d".to_vec()),
            resize,
            PaneEvent::Data(b"e\x1b_r!".to_vec()),
        ];
        let bytes = stream.as_bytes();
        assert_eq!(feed(&[bytes]), expected);
        for size in 1..bytes.len() {
            let chunks: Vec<&[u8]> = bytes.chunks(size).collect();
            assert_eq!(feed(&chunks), expected, "in chunks of {size}");
        }
    }

    #[test]
    fn the_agent_that_needs_someone_comes_first() {
        let records = json!([
            {"state": "working", "app": "claude", "effective_app": "claude"},
            {"id": "a", "state": "blocked", "effective_app": "claude", "msg": "Run tests?"},
        ]);
        let agent = agent(&records, "node").unwrap();
        assert_eq!(agent.state, AgentState::Blocked);
        assert_eq!(agent.name, "Claude Code");
        assert_eq!(agent.message.as_deref(), Some("Run tests?"));
        assert_eq!(super::agent(&json!([]), "fish"), None);
    }

    #[test]
    fn typed_text_is_cut_between_characters() {
        let chunks = utf8_chunks("a你好".as_bytes(), 4);
        assert_eq!(chunks, ["a你", "好"]);
    }
}
