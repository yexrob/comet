//! One computer: connects, keeps the connection alive through sleep and
//! network changes, and opens panes and the screen that survive both.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use comet_link::{
    identity::Identity,
    link::Link as Road,
    wire::{Hello, Peer, VERSION, Welcome},
};
use tokio::{
    sync::{Notify, mpsc, watch},
    task::AbortHandle,
    time::{Instant, sleep, timeout},
};

use crate::{
    Fault, Offer, PaneRef, Result, Session, Source,
    chat::{self, Talk},
    herdr::Herdr,
    pane::{Ended, PaneEvent, PaneLink, pane, Picture},
    probe,
    rex::Rex,
    rfb::{self, Screen, ScreenAuth, ScreenEvent, ScreenInput},
    ssh::{Ssh, Target, UnknownKey},
    tmux::Tmux,
};

/// How often sessions of a multiplexer that does not tell are read again.
const POLL: Duration = Duration::from_secs(3);
const PING: Duration = Duration::from_secs(5);
/// How long a paired computer may take to answer before it is looked for at
/// all its addresses, the old way still open; and how long when the phone
/// woke or is on another network.
const DOUBT: Duration = Duration::from_millis(2_500);
const DOUBT_SOON: Duration = Duration::from_secs(1);
/// With so many bytes that came meanwhile there is no doubt.
const MUCH: u64 = 10_000;

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Phase {
    #[default]
    Connecting,
    /// Waits for [`Host::answer`].
    Confirm {
        algorithm: String,
        fingerprint: String,
    },
    Online,
    Reconnecting(Fault),
    /// Trying again would not help until something changes.
    Failed(Fault),
    /// Nobody asked for it yet.
    Off,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostState {
    pub phase: Phase,
    pub offer: Offer,
    /// `None` until read once.
    pub sessions: Option<Vec<Session>>,
    pub latency: Option<Duration>,
    /// The fingerprint in use, to trust from now on.
    pub fingerprint: Option<String>,
    /// Where a paired computer is to be found from now on. Set once it knows
    /// this phone.
    pub peer: Option<Peer>,
}

#[derive(Clone)]
pub(crate) struct Link {
    pub(crate) ssh: Ssh,
    /// What it all goes through, with a paired computer.
    road: Option<Road>,
    rex: Option<Rex>,
    tmux: Option<Tmux>,
    herdr: Option<Herdr>,
}

/// A computer that runs Comet itself.
#[derive(Debug, Clone)]
pub struct Paired {
    pub peer: Peer,
    /// The phone's own key.
    pub identity: Identity,
    /// What the phone calls itself.
    pub device: String,
    /// From the code, the first time.
    pub secret: Option<String>,
}

/// A way to a paired computer, and what it said first.
type Greeted = (Road, Welcome);

impl Paired {
    async fn look_for(&self) -> comet_link::Result<Greeted> {
        let hello = Hello { version: VERSION, device: self.device.clone(), secret: self.secret.clone() };
        Road::connect(&self.peer, &self.identity, &hello).await
    }

    /// Until it is there, or says no.
    async fn find(&self) -> Result<Greeted> {
        loop {
            match self.look_for().await {
                Err(comet_link::Fault::Unreachable(_) | comet_link::Fault::Lost) => sleep(Duration::from_millis(500)).await,
                found => return found.map_err(Fault::from),
            }
        }
    }
}

/// How to get to a computer.
#[derive(Debug, Clone)]
pub enum Way {
    Ssh(Target),
    Paired(Paired),
    /// This computer itself.
    Here(Door),
}

/// Opens a pipe to the shell of the computer this runs on. No network is
/// between, and nobody has to sign in.
#[derive(Clone)]
pub struct Door(pub Arc<dyn Fn() -> crate::ssh::BoxPipe + Send + Sync>);

impl std::fmt::Debug for Door {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Door")
    }
}

impl From<Door> for Way {
    fn from(door: Door) -> Self {
        Self::Here(door)
    }
}

impl From<Target> for Way {
    fn from(target: Target) -> Self {
        Self::Ssh(target)
    }
}

impl From<Paired> for Way {
    fn from(paired: Paired) -> Self {
        Self::Paired(paired)
    }
}

struct Inner {
    way: Way,
    state: watch::Sender<HostState>,
    link: watch::Sender<Option<Link>>,
    /// The way to a paired computer. The screen needs no more, and does not
    /// wait for the rest.
    road: watch::Sender<Option<Road>>,
    answer: Mutex<Option<tokio::sync::oneshot::Sender<bool>>>,
    /// Something may have changed: look now instead of at the next poll.
    wake: Arc<Notify>,
    /// Check that the connection still lives.
    check: Arc<Notify>,
    /// Counts the times the phone may be on another network.
    moved: watch::Sender<u64>,
    task: Mutex<Option<AbortHandle>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

/// A handle to a computer. The connection closes with the last one.
#[derive(Clone)]
pub struct Host(Arc<Inner>);

/// The screen, while it is open.
pub struct ScreenLink {
    pub screen: Arc<Mutex<Screen>>,
    pub input: mpsc::UnboundedSender<ScreenInput>,
    task: AbortHandle,
}

impl Drop for ScreenLink {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenStatus {
    Connecting,
    Live,
    Clipboard(String),
    /// It will try again by itself.
    Stalled,
    Failed(Fault),
}

impl Host {
    /// Starts connecting. Needs a Tokio runtime.
    pub fn connect(way: impl Into<Way>) -> Self {
        let host = Self::new(way.into(), HostState::default());
        // The task holds no strong handle while it waits, so that dropping
        // the last `Host` ends it.
        let task = tokio::spawn(run(Arc::downgrade(&host.0)));
        *host.0.task.lock().unwrap() = Some(task.abort_handle());
        host
    }

    /// A computer that is only known: nothing is sent to it, ever.
    pub fn off() -> Self {
        let nowhere = Door(Arc::new(|| Box::new(tokio::io::duplex(1).0)));
        Self::new(Way::Here(nowhere), HostState { phase: Phase::Off, ..HostState::default() })
    }

    fn new(way: Way, state: HostState) -> Self {
        Self(Arc::new(Inner {
            way,
            state: watch::Sender::new(state),
            link: watch::Sender::default(),
            road: watch::Sender::default(),
            answer: Mutex::default(),
            wake: Arc::default(),
            check: Arc::default(),
            moved: watch::Sender::default(),
            task: Mutex::default(),
        }))
    }

    pub fn state(&self) -> watch::Receiver<HostState> {
        self.0.state.subscribe()
    }

    /// Whether to trust the new host key.
    pub fn answer(&self, trust: bool) {
        if let Some(answer) = self.0.answer.lock().unwrap().take() {
            let _ = answer.send(trust);
        }
    }

    /// Checks at once whether the connection lives. For when the phone wakes
    /// or its network changes: waiting for a timeout would show a dead
    /// terminal for many seconds.
    pub fn check(&self) {
        self.0.check.notify_one();
        self.0.moved.send_modify(|n| *n += 1);
    }

    /// Reads the sessions again soon.
    pub fn refresh(&self) {
        self.0.wake.notify_one();
    }

    fn link(&self) -> Result<Link> {
        self.0.link.borrow().clone().ok_or(Fault::Lost)
    }

    /// Opens a pane. It reconnects by itself; [`PaneEvent::Stalled`] says so.
    pub fn open(&self, at: PaneRef, cols: u16, rows: u16) -> PaneLink {
        let (near, mut end) = pane(cols, rows);
        let mut links = self.0.link.subscribe();
        let mut moved = self.0.moved.subscribe();
        let states = self.0.state.subscribe();
        tokio::spawn(async move {
            loop {
                let link = links.borrow_and_update().clone();
                let Some(link) = link else {
                    tokio::select! {
                        changed = links.changed() => if changed.is_err() { return },
                        () = end.events.closed() => return,
                    }
                    continue;
                };
                let ended = match (at.source, &link.rex, &link.tmux, &link.herdr) {
                    (Source::Rex, Some(rex), ..) => rex.serve(&at, &mut end).await,
                    (Source::Tmux, _, Some(tmux), _) => tokio::select! {
                        ended = tmux.serve(&at, &mut end, &mut moved) => ended,
                        // Over Mosh its neighbor would show in its place.
                        () = gone(states.clone(), &at) => Ended::Closed,
                    },
                    (Source::Herdr, .., Some(herdr)) => herdr.serve(&at, &mut end).await,
                    // The multiplexer did not come back with the connection.
                    _ => Ended::Closed,
                };
                match ended {
                    Ended::Released => return,
                    Ended::Closed => {
                        let _ = end.events.send(PaneEvent::Closed).await;
                        return;
                    }
                    Ended::Lost => {
                        if end.events.send(PaneEvent::Stalled).await.is_err() {
                            return;
                        }
                        // The connection may still live, with only this
                        // stream gone. Either way, not in a tight loop.
                        drop(link);
                        let _ = timeout(Duration::from_millis(700), links.changed()).await;
                    }
                }
            }
        });
        near
    }

    /// Follows the conversation of the agent in a pane, for as long as the
    /// receiver lives. Fails when the agent there keeps none we can read.
    pub async fn chat(&self, at: &PaneRef) -> Result<watch::Receiver<Talk>> {
        let mut links = self.0.link.subscribe();
        let link = links.borrow_and_update().clone().ok_or(Fault::Lost)?;
        // What is asked over a connection that is gone has no answer, and
        // that takes long to tell.
        let seat = tokio::select! {
            seat = find_seat(&link, at) => seat?,
            _ = links.changed() => return Err(Fault::Lost),
        };
        let (talk, mut shown) = watch::channel(Talk::default());
        let at = at.clone();
        let (failed, failure) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let follow = async {
                let mut first = Some((link, seat, failed));
                let mut kept = chat::Kept::default();
                loop {
                    let (link, seat, failed) = match first.take() {
                        Some((link, seat, failed)) => (link, Some(seat), Some(failed)),
                        None => {
                            let Ok(link) = links.wait_for(Option::is_some).await.map(|l| l.clone()) else { return };
                            (link.expect("waited for one"), None, None)
                        }
                    };
                    let ended = tokio::select! {
                        ended = async {
                            let seat = match seat {
                                Some(seat) => seat,
                                // Not known yet, right after connecting.
                                None => find_seat(&link, &at).await.map_err(|_| Fault::Lost)?,
                            };
                            chat::follow(&link.ssh, &seat, &talk, &mut kept).await
                        } => ended,
                        // It goes on over the next one.
                        _ = links.changed() => continue,
                    };
                    match ended {
                        Ok(()) => return,
                        Err(Fault::Remote(why)) if failed.is_some() => {
                            let _ = failed.expect("checked").send(Fault::Remote(why));
                            return;
                        }
                        Err(fault) => log::info!("conversation: {fault}"),
                    }
                    drop(link);
                    sleep(Duration::from_secs(1)).await;
                }
            };
            tokio::select! {
                () = follow => {}
                () = talk.closed() => {}
            }
        });
        tokio::select! {
            // The reason first: the task ends right after giving it.
            biased;
            Ok(fault) = failure => Err(fault),
            changed = shown.changed() => changed.map(|()| shown).map_err(|_| Fault::Lost),
        }
    }

    /// A port on this phone that shows the site at one of the computer's, for
    /// as long as the returned handle lives. Only this phone can reach it.
    /// `refused` is what the page says when the site refuses without a word.
    pub async fn forward(&self, port: u16, refused: String) -> Result<Forward> {
        let links = self.0.link.subscribe();
        let dial: crate::proxy::Dial = Arc::new(move || {
            let link = links.borrow().clone();
            Box::pin(async move {
                let ssh = link.ok_or(Fault::Lost)?.ssh;
                match ssh.tcp(port).await {
                    // Some listen only there.
                    Err(_) => ssh.tcp_at("::1", port).await,
                    open => open,
                }
            })
        });
        crate::proxy::proxy(port, refused, dial).await
    }

    /// An address on this phone that shows a file of the computer and what lies
    /// beside it, for as long as the handle lives.
    pub async fn serve(&self, file: &str) -> Result<(Forward, String)> {
        crate::serve::serve(self.0.link.subscribe(), file).await
    }

    /// Reads a file on the computer. One larger than `most` is refused, not
    /// cut: half a picture is no picture.
    pub async fn read_file(&self, path: &str, most: u64) -> Result<Vec<u8>> {
        let ssh = self.link()?.ssh;
        let name = match path.strip_prefix("~/") {
            Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
            None => quote(path),
        };
        let script = format!(
            "f={name}\n[ -f \"$f\" ] || {{ echo missing; exit; }}\n\
             size=$(wc -c < \"$f\" | tr -d ' ')\n[ -n \"$size\" ] || {{ echo missing; exit; }}\n\
             [ \"$size\" -gt {most} ] && {{ echo \"large $size\"; exit; }}\n\
             echo \"ok $size\"; exec head -c \"$size\" \"$f\"\n"
        );
        let out = ssh.script_bytes(&script).await?;
        let line = out.iter().position(|b| *b == b'\n').ok_or(Fault::Lost)?;
        let (head, body) = (String::from_utf8_lossy(&out[..line]), &out[line + 1..]);
        match head.split_once(' ') {
            Some(("ok", size)) if size.parse() == Ok(body.len()) => Ok(body.to_vec()),
            Some(("ok", _)) => Err(Fault::Lost),
            Some(("large", _)) => Err(Fault::Remote("the file is too large to show".into())),
            _ => Err(Fault::Remote("the file is not there or cannot be read".into())),
        }
    }

    /// The bytes of a picture in a conversation.
    pub async fn picture(&self, pic: &chat::Pic, most: u64) -> Result<Vec<u8>> {
        use base64::Engine;
        let gone = || Fault::Remote("the picture is not there".into());
        if let chat::Pic::File(path) = pic {
            return self.read_file(path, most).await;
        }
        let ssh = self.link()?.ssh;
        let out = ssh.script_bytes(&(pic.find().ok_or_else(gone)? + "find\n")).await?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(out.trim_ascii()).map_err(|_| gone())?;
        if bytes.is_empty() { Err(gone()) } else { Ok(bytes) }
    }

    /// How far something in the background is.
    pub async fn beside(&self, beside: &chat::Beside) -> Result<chat::Side> {
        let ssh = self.link()?.ssh;
        let script = beside.look().ok_or_else(|| Fault::Remote("it keeps no record".into()))?;
        Ok(beside.seen(&ssh.script_bytes(&script).await?))
    }

    /// How much of its plan an agent on this computer has used; `None` when
    /// it has no such limits.
    pub async fn usage(&self, plan: chat::usage::Plan, home: Option<&str>) -> Result<Option<chat::usage::Usage>> {
        let ssh = self.link()?.ssh;
        plan.read(&ssh.script(&plan.script(home)).await?)
    }

    /// The commands and skills an agent knows in a folder, besides those only
    /// its terminal has.
    pub async fn calls(&self, plan: chat::usage::Plan, home: Option<&str>, cwd: &str) -> Result<Vec<chat::calls::Call>> {
        let ssh = self.link()?.ssh;
        chat::calls::read(plan, &ssh.script(&chat::calls::script(plan, home, cwd)).await?)
    }

    /// The files in a folder; with `like`, those that have its letters in
    /// that order. Whether there are more of them.
    pub async fn paths(&self, cwd: &str, like: Option<&str>) -> Result<(Vec<String>, bool)> {
        let ssh = self.link()?.ssh;
        chat::calls::read_paths(&ssh.script_bytes(&chat::calls::paths_script(cwd, like)).await?)
    }

    /// Where a picture is a file, made one if it is none.
    pub async fn picture_file(&self, pic: &chat::Pic) -> Result<String> {
        let gone = || Fault::Remote("the picture is not there".into());
        if let chat::Pic::File(path) | chat::Pic::Other(path) = pic {
            return Ok(path.clone());
        }
        let ssh = self.link()?.ssh;
        let script = pic.find().ok_or_else(gone)?
            + "d=$(mktemp -d \"${TMPDIR:-/tmp}/comet.XXXXXX\") || exit 1\nf=${d%/}/picture.png\n\
               find | (base64 -d 2>/dev/null || base64 -D) > \"$f\"\n[ -s \"$f\" ] && echo \"$f\"\n";
        let out = ssh.script(&script).await?;
        Some(out.trim().to_owned()).filter(|path| path.starts_with('/')).ok_or_else(gone)
    }

    /// Puts a file in a new folder on the computer that only its user can
    /// read, and says where.
    pub async fn put_file(&self, name: &str, bytes: &[u8]) -> Result<String> {
        let ssh = self.link()?.ssh;
        let script = put_script(name, bytes);
        let out = ssh.script(&script).await?;
        match out.trim_end().split_once(' ') {
            Some((size, path)) if size.parse() == Ok(bytes.len()) => Ok(path.to_owned()),
            _ => Err(Fault::Remote("the file did not arrive".into())),
        }
    }

    /// The connection to a paired computer, once there is one. `None` when
    /// this host is let go.
    pub async fn road(&self) -> Option<Road> {
        let mut roads = self.0.road.subscribe();
        loop {
            if let Some(road) = roads.borrow_and_update().clone().filter(|r| !r.is_closed()) {
                return Some(road);
            }
            roads.changed().await.ok()?;
        }
    }

    pub fn is_paired(&self) -> bool {
        matches!(self.0.way, Way::Paired(_))
    }

    pub fn is_here(&self) -> bool {
        matches!(self.0.way, Way::Here(_))
    }

    /// Opens the screen and reports how it goes to `status`.
    pub fn screen(
        &self,
        port: u16,
        auth: ScreenAuth,
        status: impl Fn(ScreenStatus) + Send + Sync + 'static,
        frame: impl Fn() + Send + Sync + 'static,
    ) -> ScreenLink {
        let screen = Arc::new(Mutex::new(Screen::default()));
        let (input, mut inputs) = mpsc::unbounded_channel();
        let mut links = self.0.link.subscribe();
        let shown = screen.clone();
        let (status, frame) = (Arc::new(status), Arc::new(frame));
        let task = tokio::spawn(async move {
            loop {
                let link = links.borrow_and_update().clone();
                let Some(link) = link else {
                    if links.changed().await.is_err() {
                        return;
                    }
                    continue;
                };
                status(ScreenStatus::Connecting);
                let (forward, forwarded) = mpsc::unbounded_channel();
                let result = match link.ssh.tcp(port).await {
                    Ok(pipe) => {
                        let (status, frame) = (status.clone(), frame.clone());
                        let live = std::sync::atomic::AtomicBool::new(false);
                        let serving = rfb::serve(pipe, &auth, shown.clone(), forwarded, move |event| {
                            match event {
                                ScreenEvent::Frame => {
                                    if !live.swap(true, std::sync::atomic::Ordering::Relaxed) {
                                        status(ScreenStatus::Live);
                                    }
                                    frame();
                                }
                                ScreenEvent::Clipboard(text) => status(ScreenStatus::Clipboard(text)),
                            }
                        });
                        tokio::pin!(serving);
                        loop {
                            tokio::select! {
                                result = &mut serving => break result,
                                Some(input) = inputs.recv() => { let _ = forward.send(input); }
                            }
                        }
                    }
                    Err(fault) => Err(fault),
                };
                match result {
                    Err(fault @ Fault::AuthRefused) => return status(ScreenStatus::Failed(fault)),
                    // The connection stands and the screen still says no.
                    Err(fault) if !link.ssh.is_closed() && shown.lock().unwrap().updates == 0 => {
                        return status(ScreenStatus::Failed(fault));
                    }
                    _ => status(ScreenStatus::Stalled),
                }
                drop(link);
                let _ = timeout(Duration::from_secs(1), links.changed()).await;
            }
        });
        ScreenLink {
            screen,
            input,
            task: task.abort_handle(),
        }
    }

    /// Where a new shell starts that is made from this pane: in its folder.
    fn folder(&self, from: Option<&PaneRef>) -> Option<String> {
        let from = from?;
        let state = self.0.state.borrow();
        let session = state.sessions.iter().flatten().find(|s| s.source == from.source && s.id == from.session)?;
        let tab = session.tabs.iter().find(|t| t.id == from.tab);
        let pane = tab.and_then(|t| t.panes.iter().find(|p| p.id == from.pane).or(t.panes.first()));
        // A folder that was deleted stays in the name some systems give it.
        pane.map(|p| p.cwd.clone()).filter(|cwd| cwd.starts_with('/') && !cwd.ends_with(" (deleted)"))
    }

    /// `from` is the pane the person is at.
    pub async fn new_session(&self, source: Source, name: &str, from: Option<&PaneRef>) -> Result<PaneRef> {
        let link = self.link()?;
        let cwd = self.folder(from);
        let cwd = cwd.as_deref();
        let made = match (source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.new_session(name, cwd).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.new_session(name, cwd).await,
            (Source::Herdr, .., Some(herdr)) => herdr.new_session(name, cwd).await,
            _ => Err(missing(source)),
        };
        self.refresh();
        made
    }

    pub async fn new_tab(&self, source: Source, session: &str, from: Option<&PaneRef>) -> Result<PaneRef> {
        let link = self.link()?;
        let cwd = self.folder(from);
        let cwd = cwd.as_deref();
        let made = match (source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.new_tab(session, cwd).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.new_tab(session, cwd).await,
            (Source::Herdr, .., Some(herdr)) => herdr.new_tab(session, cwd).await,
            _ => Err(missing(source)),
        };
        self.refresh();
        made
    }

    /// Puts a pane beside this one, with a shell.
    pub async fn split(&self, at: &PaneRef, below: bool) -> Result<PaneRef> {
        let link = self.link()?;
        let cwd = self.folder(Some(at));
        let cwd = cwd.as_deref();
        let done = match (at.source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.split(at, below, cwd).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.split(at, below, cwd).await,
            (Source::Herdr, .., Some(herdr)) => herdr.split(at, below, cwd).await,
            _ => Err(missing(at.source)),
        };
        self.refresh();
        done
    }

    /// Starts a program in the shell of a pane just made, as if typed there:
    /// so it has all the shell sets up, and the shell is there when it ends.
    pub async fn launch(&self, at: &PaneRef, program: &str) -> Result<()> {
        // What is typed before the shell reads its line may get lost. Its
        // prompt is there when what shows is something, and stays the same.
        let mut before = Vec::new();
        for _ in 0..25 {
            sleep(Duration::from_millis(200)).await;
            let Ok(now) = self.peek(at).await else { continue };
            if now.rows > 0 && now.data == before {
                break;
            }
            before = now.data;
        }
        self.write(at, format!("{program}\r").as_bytes()).await
    }

    pub async fn close_pane(&self, at: &PaneRef) -> Result<()> {
        let link = self.link()?;
        let done = match (at.source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.close_pane(at).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.close_pane(at).await,
            (Source::Herdr, .., Some(herdr)) => herdr.close_pane(at).await,
            _ => Err(missing(at.source)),
        };
        self.refresh();
        done
    }

    pub async fn close_tab(&self, source: Source, session: &str, tab: &str) -> Result<()> {
        let link = self.link()?;
        let done = match (source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.close_tab(session, tab).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.close_tab(tab).await,
            (Source::Herdr, .., Some(herdr)) => herdr.close_tab(session, tab).await,
            _ => Err(missing(source)),
        };
        self.refresh();
        done
    }

    pub async fn close_session(&self, source: Source, session: &str) -> Result<()> {
        let link = self.link()?;
        let done = match (source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.close_session(session).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.close_session(session).await,
            (Source::Herdr, .., Some(herdr)) => herdr.close_session(session).await,
            _ => Err(missing(source)),
        };
        self.refresh();
        done
    }

    /// Names a tab. Without a name, it is called by itself again.
    pub async fn rename_tab(&self, source: Source, session: &str, tab: &str, name: &str) -> Result<()> {
        let name: String = name.chars().filter(|c| !c.is_control()).take(100).collect();
        let link = self.link()?;
        let done = match (source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.rename_tab(session, tab, name.trim()).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.rename_tab(tab, name.trim()).await,
            (Source::Herdr, .., Some(herdr)) => herdr.rename_tab(session, tab, name.trim()).await,
            _ => Err(missing(source)),
        };
        self.refresh();
        done
    }

    pub async fn rename_session(&self, source: Source, session: &str, name: &str) -> Result<()> {
        let link = self.link()?;
        let done = match (source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.rename_session(session, name).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.rename_session(session, name).await,
            (Source::Herdr, .., Some(herdr)) => herdr.rename_session(session, name).await,
            _ => Err(missing(source)),
        };
        self.refresh();
        done
    }

    /// What a pane shows, for a small picture of it.
    pub async fn peek(&self, at: &PaneRef) -> Result<Picture> {
        let link = self.link()?;
        match (at.source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.peek(at).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.peek(at).await,
            (Source::Herdr, .., Some(herdr)) => herdr.peek(at).await,
            _ => Err(missing(at.source)),
        }
    }

    /// Types into a pane that is not open, as when answering an agent from
    /// the list.
    pub async fn write(&self, at: &PaneRef, data: &[u8]) -> Result<()> {
        let link = self.link()?;
        match (at.source, &link.rex, &link.tmux, &link.herdr) {
            (Source::Rex, Some(rex), ..) => rex.write(at, data).await,
            (Source::Tmux, _, Some(tmux), _) => tmux.write(at, data).await,
            (Source::Herdr, .., Some(herdr)) => herdr.write(at, data).await,
            _ => Err(missing(at.source)),
        }
    }
}

/// A forwarded port. Dropping it closes it.
#[derive(Debug)]
pub struct Forward {
    pub port: u16,
    pub(crate) task: AbortHandle,
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

async fn find_seat(link: &Link, at: &PaneRef) -> Result<String> {
    match (at.source, &link.rex, &link.tmux, &link.herdr) {
        (Source::Rex, Some(rex), ..) => rex.seat(at).await,
        (Source::Tmux, _, Some(tmux), _) => tmux.seat(at).await,
        (Source::Herdr, .., Some(herdr)) => herdr.seat(at).await,
        _ => Err(missing(at.source)),
    }
}

/// Waits until a pane that was listed is not any more.
async fn gone(mut states: watch::Receiver<HostState>, at: &PaneRef) {
    let mut seen = false;
    loop {
        let listed = states.borrow_and_update().sessions.as_ref().map(|all| {
            let here = all.iter().filter(|s| s.source == at.source);
            here.flat_map(|s| &s.tabs).flat_map(|t| &t.panes).any(|p| p.id == at.pane)
        });
        match listed {
            Some(true) => seen = true,
            Some(false) if seen => return,
            _ => {}
        }
        if states.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

fn missing(source: Source) -> Fault {
    Fault::Remote(format!("{} is not running on this computer", source.name()))
}

async fn run(weak: std::sync::Weak<Inner>) {
    let mut wait = Duration::ZERO;
    // It lets this phone in, or did when it was last there.
    let mut known = weak.upgrade().is_some_and(|i| matches!(&i.way, Way::Paired(Paired { secret: None, .. })));
    let mut trusted = None;
    let mut met = None;
    let mut found = None;
    loop {
        let Some(inner) = weak.upgrade() else { return };
        let mut way = inner.way.clone();
        let check = inner.check.clone();
        match &mut way {
            Way::Ssh(target) => target.trusted = target.trusted.take().or_else(|| trusted.clone()),
            Way::Paired(paired) => {
                if let Some(met) = &met {
                    // The code was good once.
                    paired.secret = None;
                    paired.peer = Peer::clone(met);
                }
            }
            Way::Here(_) => {}
        }
        drop(inner);

        // On another network nothing answers what was asked over the old one.
        let again = matches!(&way, Way::Paired(paired) if paired.secret.is_none()) && found.is_none();
        let connected = tokio::select! {
            connected = connect(&weak, &way, &mut met, found.take()) => connected,
            () = check.notified(), if again => continue,
        };
        let fault = match connected {
            Ok((link, fingerprint)) => {
                known = true;
                trusted = fingerprint;
                let since = Instant::now();
                let fault;
                (fault, found) = watch_over(&weak, &link, &way, met.as_ref()).await;
                // Not in a tight loop with one that ends again and again.
                wait = if since.elapsed() > Duration::from_secs(5) { Duration::ZERO } else { Duration::from_millis(500) };
                if let Some(inner) = weak.upgrade() {
                    inner.link.send_replace(None);
                    inner.road.send_if_modified(|road| road.take().is_some());
                }
                link.ssh.close().await;
                if let Some(road) = &link.road {
                    road.close();
                }
                fault
            }
            Err(fault) => fault,
        };
        let Some(inner) = weak.upgrade() else { return };
        let retry = known
            && !matches!(
                fault,
                Fault::AuthRefused | Fault::Unpaired | Fault::HostKeyChanged(_) | Fault::HostKeyRejected | Fault::BadKey(_)
            );
        log::info!("connection ended: {fault}");
        inner.state.send_modify(|state| {
            state.latency = None;
            state.phase = if retry {
                Phase::Reconnecting(fault)
            } else {
                Phase::Failed(fault)
            };
        });
        if !retry {
            return;
        }
        drop(inner);
        if found.is_none() && !wait.is_zero() {
            let _ = timeout(wait, check.notified()).await;
        }
        // A try for a paired one takes its time, and says little.
        let most = if matches!(way, Way::Paired(_)) { 2 } else { 8 };
        wait = (wait * 2).clamp(Duration::from_millis(500), Duration::from_secs(most));
    }
}

async fn connect(
    weak: &std::sync::Weak<Inner>,
    way: &Way,
    met: &mut Option<Peer>,
    found: Option<Greeted>,
) -> Result<(Link, Option<String>)> {
    let (road, ssh, fingerprint) = match way {
        Way::Ssh(target) => {
            let (ssh, fingerprint) = sign_in(weak, target).await?;
            (None, ssh, fingerprint)
        }
        Way::Paired(paired) => {
            let (road, welcome) = match found {
                Some(found) => found,
                None => paired.look_for().await?,
            };
            *met = Some(paired.peer.met(&welcome));
            // It counts from here: the code is used up, whatever comes next.
            let inner = weak.upgrade().ok_or(Fault::Lost)?;
            inner.state.send_modify(|s| s.peer = met.clone());
            inner.road.send_replace(Some(road.clone()));
            drop(inner);
            let ssh = Ssh::over(&road).await?;
            (Some(road), ssh, None)
        }
        Way::Here(door) => {
            let pipe = async { Ok(door.0()) };
            (None, Ssh::inside(pipe, std::net::Ipv4Addr::LOCALHOST.into()).await?, None)
        }
    };
    // Neither needs what helps on a bad network, nor the system's own screen.
    let ours = road.is_some() || matches!(way, Way::Here(_));
    let offer = probe::probe(&ssh, ours).await?;
    let rex = match &offer.rex {
        Some(at) => match timeout(Duration::from_secs(10), Rex::connect(&ssh, at)).await {
            Ok(Ok(rex)) => Some(rex),
            Ok(Err(fault)) => {
                log::warn!("Rex: {fault}");
                None
            }
            Err(_) => None,
        },
        None => None,
    };
    let link = Link {
        rex,
        tmux: offer.tmux.as_deref().map(|p| Tmux::new(&ssh, p, offer.mosh.as_deref().filter(|_| !ours))),
        herdr: offer.herdr.as_deref().map(|p| Herdr::new(&ssh, p)),
        ssh,
        road,
    };
    let inner = weak.upgrade().ok_or(Fault::Lost)?;
    inner.state.send_modify(|state| {
        state.phase = Phase::Online;
        state.offer = offer;
        state.fingerprint = fingerprint.clone();
    });
    inner.link.send_replace(Some(link.clone()));
    Ok((link, fingerprint))
}

async fn sign_in(weak: &std::sync::Weak<Inner>, target: &Target) -> Result<(Ssh, Option<String>)> {
    let (ask, mut asked) = mpsc::unbounded_channel::<UnknownKey>();
    let mut fingerprint = target.trusted.clone();
    let connecting = Ssh::connect(target, ask);
    tokio::pin!(connecting);
    let ssh = loop {
        tokio::select! {
            ssh = &mut connecting => break ssh?,
            Some(key) = asked.recv() => {
                let inner = weak.upgrade().ok_or(Fault::Lost)?;
                fingerprint = Some(key.fingerprint.clone());
                *inner.answer.lock().unwrap() = Some(key.accept);
                inner.state.send_modify(|state| state.phase = Phase::Confirm {
                    algorithm: key.algorithm,
                    fingerprint: key.fingerprint,
                });
            }
        }
    };
    Ok((ssh, fingerprint))
}

/// Keeps the state up to date until the connection ends. Says why it did, and
/// gives the new way when there is one already.
async fn watch_over(weak: &std::sync::Weak<Inner>, link: &Link, way: &Way, met: Option<&Peer>) -> (Fault, Option<Greeted>) {
    let paired = match way {
        Way::Paired(paired) => Some(Paired { secret: None, peer: met.unwrap_or(&paired.peer).clone(), ..paired.clone() }),
        _ => None,
    };
    let reading = async {
        loop {
            let start = Instant::now();
            match read_sessions(link).await {
                Ok(sessions) => {
                    let Some(inner) = weak.upgrade() else { return Fault::Lost };
                    inner.state.send_if_modified(|state| {
                        let changed = state.sessions.as_ref() != Some(&sessions);
                        state.sessions = Some(sessions);
                        changed
                    });
                }
                Err(Fault::Lost) => return Fault::Lost,
                Err(fault) => log::warn!("reading sessions: {fault}"),
            }
            if link.rex.as_ref().is_some_and(Rex::is_closed) {
                // Rex restarted, perhaps for an update: start over with it.
                return Fault::Lost;
            }
            // Changes come in bursts. One reading covers them.
            tokio::time::sleep_until(start + Duration::from_millis(250)).await;
            // Only the signal is kept: holding the host would keep it alive.
            let Some(wake) = weak.upgrade().map(|inner| inner.wake.clone()) else {
                return Fault::Lost;
            };
            tokio::select! {
                () = async {
                    match &link.rex {
                        Some(rex) => rex.changed().await,
                        None => std::future::pending().await,
                    }
                } => {}
                () = wake.notified() => {}
                () = sleep(POLL) => {}
            }
        }
    };
    let pinging = async {
        // The phone woke or is on another network.
        let mut moved = false;
        loop {
            let answer = async {
                loop {
                    let since = Instant::now();
                    match link.ssh.ping().await {
                        Err(_) if paired.is_some() && since.elapsed() > Duration::from_secs(5) => {}
                        answer => return answer,
                    }
                }
            };
            tokio::pin!(answer);
            let most = match (&paired, moved) {
                (Some(_), false) => DOUBT,
                (Some(_), true) => DOUBT_SOON,
                (None, false) => Duration::from_secs(8),
                (None, true) => Duration::from_secs(3),
            };
            let first = loop {
                let heard = link.road.as_ref().map(Road::heard);
                match timeout(most, &mut answer).await {
                    // The answer waits behind much that is on its way.
                    Err(_) if heard.is_some_and(|had| link.road.as_ref().is_some_and(|r| r.heard() > had + MUCH)) => {}
                    first => break first,
                }
            };
            let answer = match (first, &paired, &link.road) {
                (Ok(answer), ..) => answer,
                (Err(_), Some(paired), Some(road)) => {
                    // It is looked for everywhere, and the old way is tried
                    // on: what is open there goes on if that is the first.
                    let say = |phase| weak.upgrade().map(|inner| inner.state.send_modify(|state| state.phase = phase));
                    let _ = say(Phase::Reconnecting(Fault::Lost));
                    let knock = async {
                        loop {
                            let _ = road.rebind();
                            sleep(Duration::from_secs(1)).await;
                        }
                    };
                    tokio::select! {
                        biased;
                        answer = &mut answer => {
                            if answer.is_ok() {
                                let _ = say(Phase::Online);
                            }
                            answer
                        }
                        found = paired.find() => return match found {
                            Ok(found) => (Fault::Lost, Some(found)),
                            Err(fault) => (fault, None),
                        },
                        () = knock => return (Fault::Lost, None),
                    }
                }
                _ => Err(Fault::Lost),
            };
            let Ok(latency) = answer else { return (Fault::Lost, None) };
            let Some(inner) = weak.upgrade() else { return (Fault::Lost, None) };
            inner.state.send_modify(|state| state.latency = Some(latency));
            let check = inner.check.clone();
            drop(inner);
            moved = timeout(PING, check.notified()).await.is_ok();
            if moved && let Some(road) = &link.road {
                // Its old socket may lead nowhere.
                let _ = road.rebind();
            }
        }
    };
    tokio::select! {
        fault = reading => (fault, None),
        ended = pinging => ended,
    }
}

async fn read_sessions(link: &Link) -> Result<Vec<Session>> {
    let (rex, tmux, herdr) = tokio::join!(
        async {
            match &link.rex {
                Some(rex) => rex.sessions().await,
                None => Ok(Vec::new()),
            }
        },
        async {
            match &link.tmux {
                Some(tmux) => tmux.sessions().await,
                None => Ok(Vec::new()),
            }
        },
        async {
            match &link.herdr {
                Some(herdr) => herdr.sessions().await,
                None => Ok(Vec::new()),
            }
        },
    );
    let mut all = rex?;
    all.extend(tmux?);
    all.extend(herdr?);
    Ok(all)
}

/// Writes `bytes` to a new file, then says its size and where it is.
fn put_script(name: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    // Letters of any language; nothing a shell or a path could mean.
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' })
        .collect();
    let name = match name.trim_start_matches(['.', '-']) {
        "" => "file",
        name => name,
    };
    let text = base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut script = format!(
        "d=$(mktemp -d \"${{TMPDIR:-/tmp}}/comet.XXXXXX\") || exit 1\nf=\"${{d%/}}/\"{}\n\
         (base64 -d 2>/dev/null || base64 -D) > \"$f\" <<'COMET_END'\n",
        quote(name)
    );
    for line in text.as_bytes().chunks(4000) {
        script.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
        script.push('\n');
    }
    script.push_str("COMET_END\necho \"$(wc -c < \"$f\" | tr -d ' ') $f\"\n");
    script
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_arrives_whole() {
        use std::{io::Write, process::{Command, Stdio}};
        let bytes: Vec<u8> = (0..20_000_u32).map(|n| (n * 7 % 251) as u8).collect();
        for name in ["图 1's.png", "../../.ssh/config", "-rf", ""] {
            let mut sh = Command::new("sh").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            sh.stdin.take().unwrap().write_all(put_script(name, &bytes).as_bytes()).unwrap();
            let out = String::from_utf8(sh.wait_with_output().unwrap().stdout).unwrap();
            let (size, path) = out.trim_end().split_once(' ').unwrap();
            assert_eq!(size, "20000");
            let path = std::path::Path::new(path);
            assert!(!path.to_str().unwrap().contains([' ', '\'']) && !path.to_str().unwrap().contains(".."), "{path:?}");
            assert_eq!(std::fs::read(path).unwrap(), bytes);
            std::fs::remove_file(path).unwrap();
            std::fs::remove_dir(path.parent().unwrap()).unwrap();
        }
    }
}
