//! tmux, through its control mode: `tmux -C` speaks lines of text on
//! standard input and output, so it needs no terminal of its own.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use comet_mosh::{End, Hear, Key, Say};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{Notify, mpsc, watch},
};

use crate::{
    Agent, AgentState, Fault, Pane, PaneRef, Result, Session, Source, Tab, agent_name,
    pane::{Ended, PaneEnd, PaneEvent, PaneInput, Picture},
    ssh::Ssh,
};

/// Sessions that only carry a pane to a phone.
const ROAMING: &str = "comet-roams-";
/// After this long without an answer the pane is opened anew.
const SILENT: Duration = Duration::from_secs(60);

/// Rows of history fetched when a pane opens.
const HISTORY: u32 = 3000;

#[derive(Clone)]
pub struct Tmux {
    ssh: Ssh,
    program: String,
    /// `mosh-server`, until it turns out that no UDP gets through.
    mosh: Arc<Mutex<Option<String>>>,
}

/// tmux names windows itself. That a person named one from here is kept in
/// `@comet-name`, and no longer holds once it is called something else.
const LIST: &str = "#{session_id}\t#{session_name}\t#{window_id}\t#{window_name}\t#{window_active}\t\
#{pane_id}\t#{pane_active}\t#{pane_left}\t#{pane_top}\t#{pane_width}\t#{pane_height}\t\
#{window_width}\t#{window_height}\t#{pane_current_command}\t#{pane_current_path}\t#{window_bell_flag}\t#{window_layout}\t\
#{&&:#{!=:#{@comet-name},},#{==:#{@comet-name},#{window_name}}}\t\
#{?#{==:#{pane_title},#{host}},,#{pane_title}}";

fn start_in(cwd: Option<&str>) -> String {
    // A format is read in it.
    cwd.map(|cwd| format!(" -c {}", quote(&cwd.replace('#', "##")))).unwrap_or_default()
}

impl Tmux {
    pub fn new(ssh: &Ssh, program: &str, mosh: Option<&str>) -> Self {
        Self {
            ssh: ssh.clone(),
            // Without a language set, as over SSH, tmux would print `_` for
            // tabs and for every letter outside ASCII.
            program: format!("{} -u", quote(program)),
            mosh: Arc::new(Mutex::new(mosh.map(str::to_owned))),
        }
    }

    pub async fn sessions(&self) -> Result<Vec<Session>> {
        // With no server running, there are no sessions: not a failure.
        let list = format!("{} list-panes -a -F {} 2>/dev/null; exit 0\n", self.program, quote(LIST));
        Ok(sessions(&self.ssh.script(&list).await?))
    }

    async fn run(&self, arguments: &str) -> Result<String> {
        let out = self
            .ssh
            .script(&format!("{} {arguments} 2>&1 || echo comet-failed\n", self.program))
            .await?;
        match out.trim_end().strip_suffix("comet-failed") {
            Some(why) => Err(Fault::Remote(format!("tmux: {}", why.trim()))),
            None => Ok(out.trim_end().to_owned()),
        }
    }

    /// The pane's terminal device.
    pub async fn seat(&self, at: &PaneRef) -> Result<String> {
        self.run(&format!("display-message -p -t {} '#{{pane_tty}}'", quote(&at.pane))).await
    }

    async fn make(&self, arguments: &str) -> Result<PaneRef> {
        let made = self
            .run(&format!("{arguments} -P -F '#{{session_id}} #{{window_id}} #{{pane_id}}'"))
            .await?;
        let mut words = made.split(' ').map(str::to_owned);
        let mut next = || words.next().unwrap_or_default();
        Ok(PaneRef {
            source: Source::Tmux,
            session: next(),
            tab: next(),
            pane: next(),
        })
    }

    pub async fn new_session(&self, name: &str, cwd: Option<&str>) -> Result<PaneRef> {
        self.make(&format!("new-session -d -s {}{}", quote(name), start_in(cwd))).await
    }

    pub async fn new_tab(&self, session: &str, cwd: Option<&str>) -> Result<PaneRef> {
        self.make(&format!("new-window -t {}{}", quote(session), start_in(cwd))).await
    }

    pub async fn split(&self, at: &PaneRef, below: bool, cwd: Option<&str>) -> Result<PaneRef> {
        let way = if below { "-v" } else { "-h" };
        let made = self.make(&format!("split-window {way} -t {}{}", quote(&at.pane), start_in(cwd))).await?;
        // The session may be another that has the same windows.
        Ok(PaneRef { pane: made.pane, ..at.clone() })
    }

    pub async fn close_pane(&self, at: &PaneRef) -> Result<()> {
        self.run(&format!("kill-pane -t {}", quote(&at.pane)))
            .await
            .map(drop)
    }

    pub async fn close_tab(&self, tab: &str) -> Result<()> {
        self.run(&format!("kill-window -t {}", quote(tab)))
            .await
            .map(drop)
    }

    pub async fn close_session(&self, session: &str) -> Result<()> {
        // A phone's own session over the same windows would keep them.
        let roams = format!(
            "g=$({tmux} display-message -p -t {session} '#{{session_group}}') && [ -n \"$g\" ] && \
             {tmux} list-sessions -F '#{{session_group}} #{{session_name}}' | while read -r group name; do\n\
             case \"$group $name\" in \"$g {ROAMING}\"*) {tmux} kill-session -t \"$name\" ;; esac; done\nexit 0\n",
            tmux = self.program,
            session = quote(session),
        );
        self.ssh.script(&roams).await?;
        self.run(&format!("kill-session -t {}", quote(session))).await.map(drop)
    }

    /// Without a name, it is called by itself again.
    pub async fn rename_tab(&self, tab: &str, name: &str) -> Result<()> {
        let tab = quote(tab);
        let words = if name.is_empty() {
            format!("set-option -wu -t {tab} @comet-name \\; set-option -wu -t {tab} automatic-rename")
        } else {
            // A `#` starts a format.
            let name = quote(&name.replace('#', "##"));
            format!("rename-window -t {tab} {name} \\; set-option -wF -t {tab} @comet-name '#{{window_name}}'")
        };
        self.run(&words).await.map(drop)
    }

    pub async fn rename_session(&self, session: &str, name: &str) -> Result<()> {
        self.run(&format!("rename-session -t {} {}", quote(session), quote(name)))
            .await
            .map(drop)
    }

    pub async fn write(&self, at: &PaneRef, data: &[u8]) -> Result<()> {
        self.run(&send_keys(&at.pane, data)).await.map(drop)
    }

    /// What the pane shows now, without opening it.
    pub async fn peek(&self, at: &PaneRef) -> Result<Picture> {
        let pane = quote(&at.pane);
        let out = self
            .run(&format!(
                "display-message -p -t {pane} '#{{pane_width}} #{{pane_height}}' \\; capture-pane -p -e -N -t {pane}"
            ))
            .await?;
        let (size, screen) = out.split_once('\n').unwrap_or((&out, ""));
        let (cols, rows) = size.split_once(' ').unwrap_or_default();
        Ok(Picture::new(cols.parse().unwrap_or(80), rows.parse().unwrap_or(24), screen))
    }

    pub async fn serve(&self, at: &PaneRef, end: &mut PaneEnd, moved: &mut watch::Receiver<u64>) -> Ended {
        let mosh = self.mosh.lock().unwrap().clone();
        if let Some(mosh) = mosh {
            match self.roam(&mosh, at, end, moved).await {
                Ok(Some(ended)) => return ended,
                Err(Fault::Lost) => return Ended::Lost,
                // The way that always works.
                Ok(None) => log::info!("mosh: no answer over UDP"),
                Err(fault) => log::warn!("mosh: {fault}"),
            }
            *self.mosh.lock().unwrap() = None;
        }
        match self.stream(at, end).await {
            Ok(ended) => ended,
            Err(Fault::Remote(message)) => {
                log::warn!("the tmux pane ended: {message}");
                Ended::Closed
            }
            Err(_) => Ended::Lost,
        }
    }

    /// Serves the pane through Mosh, which lives on while the phone sleeps or
    /// changes its network. `None` when nothing comes back.
    async fn roam(
        &self,
        mosh: &str,
        at: &PaneRef,
        end: &mut PaneEnd,
        moved: &mut watch::Receiver<u64>,
    ) -> Result<Option<Ended>> {
        // A session of its own over the same windows: which one it shows,
        // and how, is nobody else's matter. It goes with its client.
        let name = format!("{ROAMING}{:x}", std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos());
        let (tmux, pane) = (&self.program, quote(&at.pane));
        let script = format!(
            "z=$({tmux} display-message -p -t {pane} '#{{&&:#{{!=:#{{window_panes}},1}},#{{==:#{{window_zoomed_flag}},0}}}}') || exit 0\n\
             echo \"zoom $z\"\n\
             [ \"$z\" = 1 ] && {tmux} resize-pane -Z -t {pane}\n\
             MOSH_SERVER_NETWORK_TMOUT=21600 {mosh} new -s -c 256 -l LANG=en_US.UTF-8 -l LC_ALL=en_US.UTF-8 -- \
             {tmux} new-session -t {session} -s {name} \\; set-option destroy-unattached on \\; set-option status off \\; \
             set-option prefix None \\; set-option prefix2 None \\; set-option mouse on \\; \
             select-window -t {name}:{tab} \\; select-pane -t {pane} </dev/null 2>&1\n\
             exit 0\n",
            mosh = quote(mosh),
            session = quote(&at.session),
            tab = quote(&at.tab),
        );
        let out = self.ssh.script(&script).await?;
        let word = |start: &str| out.lines().find_map(|l| l.strip_prefix(start));
        let Some(zoomed) = word("zoom ").map(|z| z == "1") else { return Ok(Some(Ended::Closed)) };
        let made = word("MOSH CONNECT ").and_then(|l| l.trim().split_once(' '));
        let Some((port, key)) = made.and_then(|(port, key)| Some((port.parse().ok()?, Key::parse(key)?))) else {
            return Err(Fault::Remote("mosh-server did not start".into()));
        };
        let (say, says) = mpsc::unbounded_channel();
        let (hear, mut hears) = mpsc::channel(64);
        let again = Arc::new(Notify::new());
        let _ = say.send(Say::Resize { cols: end.cols, rows: end.rows });
        let running = tokio::spawn(comet_mosh::run((self.ssh.peer, port).into(), key, says, hear, again.clone()));
        let mut first = true;
        let mut say = Some(say);
        let mut silent = None;
        loop {
            tokio::select! {
                // The server may be gone, and could not say so.
                () = tokio::time::sleep_until(silent.unwrap_or_else(tokio::time::Instant::now)), if silent.is_some() => {
                    return Ok(Some(Ended::Lost));
                }
                heard = hears.recv() => {
                    let Some(heard) = heard else { break };
                    if std::mem::take(&mut first) {
                        // Mosh draws on an empty terminal of its own size.
                        let _ = end.events.send(PaneEvent::Reset).await;
                        let _ = end.events.send(PaneEvent::Resize { cols: 80, rows: 24 }).await;
                    }
                    if let Hear::Here(here) = heard {
                        silent = (!here).then(|| tokio::time::Instant::now() + SILENT);
                    }
                    let event = match heard {
                        Hear::Data(bytes) => PaneEvent::Data(bytes),
                        Hear::Snapshot(whole) => PaneEvent::Snapshot(whole),
                        Hear::Resize { cols, rows } => PaneEvent::Resize { cols, rows },
                        Hear::Here(true) => PaneEvent::Data(Vec::new()),
                        Hear::Here(false) => PaneEvent::Stalled,
                    };
                    if end.events.send(event).await.is_err() {
                        say = None;
                    }
                }
                input = end.input.recv(), if say.is_some() => {
                    let what = match input {
                        Some(PaneInput::Bytes(bytes)) => Say::Bytes(bytes),
                        Some(PaneInput::Resize { cols, rows }) => {
                            (end.cols, end.rows) = (cols, rows);
                            Say::Resize { cols, rows }
                        }
                        Some(PaneInput::Scroll(_)) => continue,
                        None => {
                            say = None;
                            continue;
                        }
                    };
                    let _ = say.as_ref().expect("checked").send(what);
                }
                changed = moved.changed() => {
                    // The host was let go: so is this pane.
                    match changed {
                        Ok(()) => again.notify_one(),
                        Err(_) => say = None,
                    }
                }
            }
            if say.is_none() {
                break;
            }
        }
        // It says goodbye by itself, and nobody listens.
        drop((say, hears));
        let ended = running.await.map_err(|_| Fault::Lost)??;
        if zoomed {
            let back = format!("if-shell -F -t {pane} '#{{window_zoomed_flag}}' 'resize-pane -Z -t {pane}'", pane = at.pane);
            let _ = tokio::time::timeout(Duration::from_secs(2), self.run(&back)).await;
        }
        Ok(match ended {
            End::Released => Some(Ended::Released),
            End::Unreachable => None,
            End::Over if self.exists(&at.pane).await => Some(Ended::Lost),
            End::Over => Some(Ended::Closed),
        })
    }

    async fn stream(&self, at: &PaneRef, end: &mut PaneEnd) -> Result<Ended> {
        let pane = at.pane.as_str();
        let pipe = self
            .ssh
            .spawn(&format!("/bin/sh -c {} sh {} {}", quote(ATTACH), self.program, quote(&at.session)))
            .await?;
        let (read, mut write) = tokio::io::split(pipe);
        let mut lines = BufReader::with_capacity(64 << 10, read);

        let mut control = Control::new(pane);
        // The window follows this client's size, and the pane fills it while
        // it is open here. `resize-pane -Z` toggles, so it asks first.
        let open = format!(
            "select-window -t {tab}\nselect-pane -t {pane}\nrefresh-client -C {cols}x{rows}\n\
             if-shell -F -t {pane} '#{{&&:#{{!=:#{{window_panes}},1}},#{{==:#{{window_zoomed_flag}},0}}}}' \
             'resize-pane -Z -t {pane}'\n",
            tab = at.tab,
            cols = end.cols,
            rows = end.rows,
        );
        write.write_all(open.as_bytes()).await?;
        write.write_all(capture(pane).as_bytes()).await?;

        let mut line = Vec::new();
        loop {
            tokio::select! {
                read = lines.read_until(b'\n', &mut line) => {
                    if read? == 0 {
                        return Ok(Ended::Lost);
                    }
                    let taken = control.line(line.strip_suffix(b"\n").unwrap_or(&line));
                    line.clear();
                    match taken {
                        Taken::Nothing => {}
                        Taken::Events(events) => for event in events {
                            if end.events.send(event).await.is_err() {
                                leave(&mut write, &control, pane).await;
                                return Ok(Ended::Released);
                            }
                        },
                        // The server says why it let the client go only in
                        // words. A pane that still exists is served again.
                        Taken::Exit => return Ok(if self.exists(pane).await { Ended::Lost } else { Ended::Closed }),
                        // Asked in this stream, not beside it: what the pane
                        // printed before it ended comes before the answer.
                        Taken::Check => {
                            let ask = format!("list-panes -a -F '{PANES}#{{pane_id}} #{{pane_width}} #{{pane_height}}'\n");
                            write.write_all(ask.as_bytes()).await?;
                        }
                        Taken::Resized => write.write_all(capture(pane).as_bytes()).await?,
                        Taken::Gone => return Ok(Ended::Closed),
                    }
                }
                input = end.input.recv() => match input {
                    None => {
                        leave(&mut write, &control, pane).await;
                        return Ok(Ended::Released);
                    }
                    Some(PaneInput::Bytes(bytes)) => {
                        for chunk in bytes.chunks(512) {
                            write.write_all(format!("{}\n", send_keys(pane, chunk)).as_bytes()).await?;
                        }
                    }
                    Some(PaneInput::Resize { cols, rows }) => {
                        (end.cols, end.rows) = (cols, rows);
                        write.write_all(format!("refresh-client -C {cols}x{rows}\n{}", capture(pane)).as_bytes()).await?;
                    }
                    Some(PaneInput::Scroll(_)) => {}
                },
            }
        }
    }

    async fn exists(&self, pane: &str) -> bool {
        self.run(&format!("display-message -p -t {} '#{{pane_id}}'", quote(pane)))
            .await
            .is_ok_and(|id| id == pane)
    }
}

/// Runs tmux's client and ends it when the connection does. By itself it stays
/// forever when the phone goes away while tmux has something to tell it: the
/// window then keeps the phone's size, and the server cannot be stopped.
const ATTACH: &str = r#"
d=$(mktemp -d) && mkfifo "$d/in" || exit 1
exec 3<&0
{
  exec 4>"$d/in"
  rm -r "$d"
  cat <&3 >&4
  exec 4>&-
  sleep 1
  kill $$
} >/dev/null 2>&1 &
exec "$1" "$2" -C attach-session -t "$3" <"$d/in" 3<&-
"#;

/// Leaves the window as it was found.
async fn leave<W: tokio::io::AsyncWrite + Unpin>(write: &mut W, control: &Control, pane: &str) {
    let unzoom = if control.zoomed {
        format!("resize-pane -Z -t {pane}\n")
    } else {
        String::new()
    };
    let _ = write.write_all(format!("{unzoom}detach-client\n").as_bytes()).await;
    let _ = write.flush().await;
}

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn send_keys(pane: &str, bytes: &[u8]) -> String {
    let mut line = format!("send-keys -t '{pane}' -H");
    for byte in bytes {
        line.push_str(&format!(" {byte:02x}"));
    }
    line
}

/// The commands that read a pane whole. tmux runs them with nothing in
/// between, so the output before their answers is in them, and the output
/// after is not.
fn capture(pane: &str) -> String {
    format!(
        "display-message -p -t {pane} '{FACTS}#{{pane_width}} #{{pane_height}} #{{cursor_x}} #{{cursor_y}} \
         #{{alternate_on}} #{{cursor_flag}} #{{keypad_cursor_flag}} #{{mouse_standard_flag}} \
         #{{mouse_button_flag}} #{{mouse_any_flag}} #{{mouse_sgr_flag}} #{{window_zoomed_flag}} \
         #{{window_panes}} #{{bracket_paste_flag}}'\n\
         capture-pane -p -e -S -{HISTORY} -E -1 -t {pane}\ncapture-pane -p -e -N -t {pane}\n"
    )
}

/// Marks the first of those answers. Answers cannot be counted instead: a
/// command like `if-shell` answers once or twice.
const FACTS: &str = "comet-facts ";
/// Marks each line of the list of panes.
const PANES: &str = "comet-pane ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply {
    Other,
    History,
    Screen,
}

enum Taken {
    Nothing,
    Events(Vec<PaneEvent>),
    Exit,
    /// The layout changed: the pane may be gone.
    Check,
    /// The pane is not as large as when it was read. tmux resizes panes a
    /// little after it answers, and others may resize them at any time.
    Resized,
    Gone,
}

/// Reads control mode's lines.
struct Control {
    pane: Vec<u8>,
    /// What the next answer is.
    next: Reply,
    /// The answer being read, if one is.
    reading: Option<(Vec<u8>, Vec<Vec<u8>>)>,
    facts: Facts,
    history: Vec<Vec<u8>>,
    shown: bool,
    /// Whether opening the pane zoomed it.
    zoomed: bool,
}

#[derive(Default, Clone)]
struct Facts(Vec<u16>);

impl Facts {
    fn at(&self, i: usize) -> u16 {
        self.0.get(i).copied().unwrap_or(0)
    }
}

impl Control {
    fn new(pane: &str) -> Self {
        Self {
            pane: pane.as_bytes().to_vec(),
            next: Reply::Other,
            reading: None,
            facts: Facts::default(),
            history: Vec::new(),
            shown: false,
            zoomed: false,
        }
    }

    fn line(&mut self, line: &[u8]) -> Taken {
        if let Some((guard, _)) = &self.reading {
            // An answer ends with the numbers it began with, so a screen
            // that shows "%end" does not end it.
            let ends = [&b"%end "[..], b"%error "]
                .iter()
                .any(|word| line.strip_prefix(*word) == Some(guard.as_slice()));
            if ends {
                let (_, lines) = self.reading.take().unwrap();
                return self.answer(lines);
            }
            self.reading.as_mut().unwrap().1.push(line.to_vec());
            return Taken::Nothing;
        }
        if let Some(guard) = line.strip_prefix(b"%begin ") {
            self.reading = Some((guard.to_vec(), Vec::new()));
            return Taken::Nothing;
        }
        if let Some(rest) = line.strip_prefix(b"%output ") {
            // Output before the first screen is part of that screen.
            if self.shown
                && let Some(data) = rest.strip_prefix(self.pane.as_slice())
                && let Some(data) = data.strip_prefix(b" ")
            {
                return Taken::Events(vec![PaneEvent::Data(unescape(data))]);
            }
            return Taken::Nothing;
        }
        if line.starts_with(b"%exit") {
            return Taken::Exit;
        }
        if line.starts_with(b"%layout-change") || line.starts_with(b"%window-close") {
            return Taken::Check;
        }
        Taken::Nothing
    }

    fn answer(&mut self, lines: Vec<Vec<u8>>) -> Taken {
        match std::mem::replace(&mut self.next, Reply::Other) {
            Reply::Other => {
                let first = lines.first().map(|l| String::from_utf8_lossy(l));
                if let Some(facts) = first.as_deref().and_then(|l| l.strip_prefix(FACTS)) {
                    self.facts = Facts(facts.split(' ').map(|n| n.parse().unwrap_or(0)).collect());
                    self.zoomed = self.facts.at(11) == 1 && self.facts.at(12) > 1;
                    self.next = Reply::History;
                }
                let panes: Vec<&[u8]> = lines
                    .iter()
                    .filter_map(|l| l.strip_prefix(PANES.as_bytes()))
                    .collect();
                if panes.is_empty() {
                    return Taken::Nothing;
                }
                let size = panes.iter().find_map(|l| l.strip_prefix(self.pane.as_slice())?.strip_prefix(b" "));
                let Some(size) = size else { return Taken::Gone };
                let size = String::from_utf8_lossy(size);
                let read = format!("{} {}", self.facts.at(0), self.facts.at(1));
                if self.shown && size != read { Taken::Resized } else { Taken::Nothing }
            }
            Reply::History => {
                self.history = lines;
                self.next = Reply::Screen;
                Taken::Nothing
            }
            Reply::Screen => {
                self.shown = true;
                Taken::Events(self.screen(&lines))
            }
        }
    }

    fn screen(&mut self, lines: &[Vec<u8>]) -> Vec<PaneEvent> {
        let facts = &self.facts;
        let mut out = Vec::new();
        for line in std::mem::take(&mut self.history) {
            out.extend(line);
            out.extend(b"\x1b[0m\r\n");
        }
        if facts.at(4) == 1 {
            out.extend(b"\x1b[?1049h\x1b[H");
        }
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                out.extend(b"\r\n");
            }
            out.extend(line);
            out.extend(b"\x1b[0m");
        }
        for (i, mode) in [(6, 1), (7, 1000), (8, 1002), (9, 1003), (10, 1006), (13, 2004)] {
            if facts.at(i) == 1 {
                out.extend(format!("\x1b[?{mode}h").bytes());
            }
        }
        if facts.at(5) == 0 {
            out.extend(b"\x1b[?25l");
        }
        out.extend(format!("\x1b[{};{}H", facts.at(3) + 1, facts.at(2) + 1).bytes());
        vec![
            PaneEvent::Reset,
            PaneEvent::Resize {
                cols: facts.at(0).max(1),
                rows: facts.at(1).max(1),
            },
            PaneEvent::Data(out),
        ]
    }
}

/// Control mode writes control characters and backslashes as `\ooo`.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut at = 0;
    while at < data.len() {
        let octal = data.get(at + 1..at + 4).filter(|digits| {
            data[at] == b'\\' && digits.iter().all(|d| (b'0'..=b'7').contains(d))
        });
        if let Some(digits) = octal {
            let value = digits
                .iter()
                .fold(0_u16, |value, digit| value * 8 + u16::from(digit - b'0'));
            out.push(value as u8);
            at += 4;
        } else {
            out.push(data[at]);
            at += 1;
        }
    }
    out
}

fn sessions(list: &str) -> Vec<Session> {
    let mut sessions: Vec<Session> = Vec::new();
    for line in list.lines() {
        let fields: Vec<&str> = line.splitn(19, '\t').collect();
        let [session_id, session_name, window_id, window_name, window_active, pane_id, pane_active, left, top, width, height, window_width, window_height, command, cwd, bell, layout, named, title] =
            fields[..]
        else {
            continue;
        };
        if !session_id.starts_with('$') || session_name.starts_with(ROAMING) {
            continue;
        }
        if sessions.last().is_none_or(|s| s.id != session_id) {
            sessions.push(Session {
                id: session_id.into(),
                source: Source::Tmux,
                name: session_name.into(),
                tabs: Vec::new(),
                active_tab: String::new(),
            });
        }
        let session = sessions.last_mut().expect("one was just added");
        if session.tabs.last().is_none_or(|t| t.id != window_id) {
            session.tabs.push(Tab {
                id: window_id.into(),
                title: window_name.into(),
                named: named == "1",
                panes: Vec::new(),
                focused: pane_id.into(),
            });
        }
        if window_active == "1" {
            session.active_tab = window_id.into();
        }
        let tab = session.tabs.last_mut().expect("one was just added");
        if pane_active == "1" {
            tab.focused = pane_id.into();
        }
        let number = |text: &str| text.parse::<f32>().unwrap_or(0.0);
        let (w, h) = (number(window_width).max(1.0), number(window_height).max(1.0));
        let (title, working) = marked(title);
        tab.panes.push(Pane {
            id: pane_id.into(),
            title: if title.is_empty() { command } else { title }.into(),
            command: command.into(),
            cwd: cwd.into(),
            // A zoomed pane says it fills the window. The layout knows better.
            rect: placed(layout, pane_id)
                .unwrap_or([number(left) / w, number(top) / h, number(width) / w, number(height) / h]),
            // tmux knows nothing of agents. A bell is how they call.
            agent: agent_name(command).map(|name| Agent {
                name: name.into(),
                state: match () {
                    () if working => AgentState::Working,
                    () if bell == "1" => AgentState::Blocked,
                    () => AgentState::Idle,
                },
                message: None,
                stamp: String::new(),
            }),
        });
    }
    sessions
}

/// Where a pane lies in a layout such as
/// `045e,51x44,0,0{26x44,0,0,1,24x44,27,0,2}`: size, place and number.
fn placed(layout: &str, pane: &str) -> Option<[f32; 4]> {
    let pane = pane.strip_prefix('%')?;
    let (_, layout) = layout.split_once(',')?;
    let size = |text: &str| {
        let (w, h) = text.split_once('x')?;
        Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
    };
    let (all_w, all_h) = size(layout.split(',').next()?)?;
    let words: Vec<&str> = layout.split([',', '{', '}', '[', ']']).filter(|w| !w.is_empty()).collect();
    words.windows(4).find_map(|cell| {
        let (w, h) = size(cell[0])?;
        // A split has cells after its place, not a number.
        let mine = cell[3] == pane;
        mine.then_some([cell[1].parse::<f32>().ok()? / all_w, cell[2].parse::<f32>().ok()? / all_h, w / all_w, h / all_h])
    })
}

/// Claude Code starts its title with a mark: a star, or while it works a
/// spinner drawn in Braille. The title without it, and whether it works.
fn marked(title: &str) -> (&str, bool) {
    let mut chars = title.chars();
    match (chars.next(), chars.next()) {
        (Some('\u{2801}'..='\u{28ff}'), Some(' ')) => (chars.as_str(), true),
        (Some('✳'), Some(' ')) => (chars.as_str(), false),
        _ => (title, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_output() {
        assert_eq!(unescape(br"a\033[1m\134\015\012\x"), b"a\x1b[1m\\\r\n\\x");
    }

    #[test]
    fn a_screen_showing_end_does_not_end_the_answer() {
        let mut control = Control::new("%1");
        let mut events = Vec::new();
        for line in [
            "%begin 1 1 0", "%end 1 1 0", "%output %1 lost in the first screen",
            "%begin 1 2 1", "comet-facts 10 2 3 1 0 1 0 0 0 0 0 0 1 1", "%end 1 2 1",
            "%begin 1 3 1", "old", "%end 1 3 1",
            "%begin 1 4 1", "%end 9 9 9", "$ x", "%end 1 4 1",
            "%output %2 other", r"%output %1 hi\015",
        ] {
            if let Taken::Events(more) = control.line(line.as_bytes()) {
                events.extend(more);
            }
        }
        assert_eq!(events[0], PaneEvent::Reset);
        assert_eq!(events[1], PaneEvent::Resize { cols: 10, rows: 2 });
        let PaneEvent::Data(screen) = &events[2] else { panic!() };
        assert_eq!(
            String::from_utf8_lossy(screen),
            "old\x1b[0m\r\n%end 9 9 9\x1b[0m\r\n$ x\x1b[0m\x1b[?2004h\x1b[2;4H"
        );
        assert_eq!(events[3..], [PaneEvent::Data(b"hi\r".to_vec())]);
    }

    #[test]
    fn a_title_tells_whether_an_agent_works() {
        assert_eq!(marked("⠐ Fix the build"), ("Fix the build", true));
        assert_eq!(marked("✳ Fix the build"), ("Fix the build", false));
        assert_eq!(marked("~/src"), ("~/src", false));
    }

    #[test]
    fn groups_panes() {
        let row = |window: &str, active: &str, pane: &str, left: &str| {
            let named = u8::from(window == "@2");
            format!("$1\twork\t{window}\tedit\t{active}\t{pane}\t1\t{left}\t0\t50\t20\t100\t20\tclaude\t/src\t1\tx,100x20,0,0{{50x20,0,0,2,49x20,50,0,3}}\t{named}\tmy title\n")
        };
        let list = row("@1", "0", "%1", "0") + &row("@2", "1", "%2", "0") + &row("@2", "1", "%3", "50");
        let sessions = sessions(&list);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].active_tab, "@2");
        // What a person called it goes before what runs in it.
        assert_eq!(sessions[0].tabs.iter().map(Tab::called).collect::<Vec<_>>(), ["my title", "edit"]);
        assert_eq!(sessions[0].tabs[1].panes[1].rect, [0.5, 0.0, 0.49, 1.0]);
        assert_eq!(sessions[0].agent_state(), Some(AgentState::Blocked));
    }
}
