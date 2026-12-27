//! What goes on at this computer, as signals the panel reads.

use std::{
    path::PathBuf,
    process::Command,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use comet_host::{
    desk::{
        self, Awake, Meter, What,
        errand::{self, Errands, Failed},
    },
    keeper::{self, Desk, Keeper, State},
};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

/// A folder to try things out in: nothing of the person's is read, shown or
/// asked for. Never in a release.
pub static DEMO: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| cfg!(debug_assertions).then(|| std::env::var_os("COMET_MAC_DEMO").map(PathBuf::from))?);

static NETWORK: LazyLock<Runtime> = LazyLock::new(|| Runtime::new().expect("a runtime starts"));

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Choices {
    awake: bool,
    paused: bool,
    /// What is run before windows are moved, and once they are back.
    before: String,
    after: String,
}

impl Default for Choices {
    fn default() -> Self {
        Self { awake: true, paused: false, before: String::new(), after: String::new() }
    }
}

/// What the phone sees, and how the way to it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Flow {
    pub what: What,
    pub size: (u32, u32),
    pub late: Duration,
    pub fps: u32,
    pub mbps: f32,
}

#[derive(Clone, Copy)]
pub struct Here {
    pub state: Signal<State>,
    pub may_see: Signal<bool>,
    pub may_touch: Signal<bool>,
    /// It has an address phones reach from anywhere.
    pub abroad: Signal<bool>,
    pub flow: Signal<Flow>,
    pub awake: Signal<bool>,
    pub errands: Signal<Errands>,
    pub failed: Signal<Option<Failed>>,
    /// Why nobody can get in.
    pub broken: Signal<Option<String>>,
    keeper: Stored<Option<Keeper>>,
    meter: Stored<Arc<Meter>>,
    /// A link that was copied, and when it was made: it stays good while the
    /// panel is closed.
    given: Stored<Option<(String, Instant)>>,
}

fn folder() -> PathBuf {
    DEMO.clone().or_else(nsh_core::data_dir).unwrap_or_else(std::env::temp_dir)
}

fn chosen() -> Choices {
    std::fs::read(folder().join("choices.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

fn choose(f: impl FnOnce(&mut Choices)) {
    let mut choices = chosen();
    f(&mut choices);
    let written = std::fs::create_dir_all(folder())
        .and_then(|()| std::fs::write(folder().join("choices.json"), serde_json::to_vec(&choices).unwrap_or_default()));
    if let Err(error) = written {
        log::error!("choices were not saved: {error}");
    }
}

/// What the person calls this computer.
fn name() -> String {
    if DEMO.is_some() {
        return "Mac Studio".into();
    }
    let said = Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output();
    let said = said.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    if said.is_empty() { "Mac".into() } else { said }
}

impl Here {
    pub fn start() -> Self {
        let (meter, paste) = (Arc::new(Meter::default()), Arc::new(desk::Pasteboard::default()));
        let screen: Desk = {
            let meter = meter.clone();
            Arc::new(move |link, ask, pipe| {
                let (meter, paste) = (meter.clone(), paste.clone());
                if DEMO.is_some() {
                    return Box::pin(demo::screen(meter, pipe));
                }
                Box::pin(desk::show(link, ask, pipe, Arc::new(desk::Screen), Box::new(desk::Mac::default()), paste, meter))
            })
        };
        if DEMO.is_none() {
            comet_host::spare::put(&folder().join("tools"));
        }
        let choices = chosen();
        let errands = Errands { before: choices.before.clone(), after: choices.after.clone() };
        // Before a phone can be here.
        errand::start(&folder(), errands.clone());
        let opened = {
            let _on = NETWORK.enter();
            Keeper::open(&folder().join("host.json"), &name(), Some(screen))
        };
        let (keeper, broken) = match opened {
            Ok(keeper) => (Some(keeper), None),
            Err(fault) => (None, Some(fault.to_string())),
        };
        if let Some(keeper) = keeper.as_ref().filter(|_| choices.paused) {
            keeper.pause(true);
        }
        let this = Self {
            state: signal(keeper.as_ref().map(|k| k.state().borrow().clone()).unwrap_or_default()),
            may_see: signal(false),
            may_touch: signal(false),
            abroad: signal(false),
            flow: signal(Flow::default()),
            awake: signal(choices.awake),
            errands: signal(errands),
            failed: signal(None),
            broken: signal(broken),
            keeper: stored(keeper.clone()),
            meter: stored(meter.clone()),
            given: stored(None),
        };
        this.look();
        if let Some(keeper) = keeper {
            this.follow(keeper, meter);
        }
        let up = stored(None::<Awake>);
        effect(move || {
            let on = this.awake.get() && this.state.with(|s| !s.here.is_empty());
            up.with(|up| {
                if on != up.is_some() {
                    *up = (on && DEMO.is_none()).then(Awake::up);
                }
            });
        });
        this
    }

    fn follow(self, keeper: Keeper, meter: Arc<Meter>) {
        let mut states = keeper.state();
        spawn(async move {
            while states.changed().await.is_ok() {
                let new = states.borrow_and_update().clone();
                if new.phones.len() > self.state.with_untracked(|s| s.phones.len()) {
                    // It was for one device.
                    self.given.with(|g| *g = None);
                }
                self.state.set(new);
            }
        });
        spawn(async move {
            let mut last = meter.sent();
            loop {
                timer(Duration::from_secs(1)).await;
                self.look();
                let now = meter.sent();
                let who = self.state.with_untracked(|s| s.watching.clone());
                let flow = who.map_or(Flow::default(), |who| Flow {
                    what: meter.what(),
                    size: meter.size(),
                    late: keeper.way(&who).map_or(Duration::ZERO, |w| w.0),
                    fps: (now.0 - last.0) as u32,
                    mbps: (now.1 - last.1) as f32 * 8.0 / 1e6,
                });
                last = now;
                if self.flow.get_untracked() != flow {
                    self.flow.set(flow);
                }
            }
        });
    }

    /// What the system allows may change behind our back.
    fn look(self) {
        let put = |to: Signal<bool>, now: bool| {
            if to.get_untracked() != now {
                to.set(now);
            }
        };
        put(self.abroad, keeper::addresses().iter().any(|a| matches!(a, std::net::IpAddr::V4(a) if a.octets()[0] == 100 && a.octets()[1] & 0xC0 == 64)));
        let failed = errand::failed();
        if self.failed.with_untracked(|known| *known != failed) {
            self.failed.set(failed);
        }
        if DEMO.is_none() {
            put(self.may_see, desk::may_see());
            put(self.may_touch, desk::may_touch());
        }
    }

    pub fn ask_to_see(self) {
        if DEMO.is_some() {
            return self.may_see.set(true);
        }
        // The system asks once; after that only its settings help.
        if !desk::ask_to_see() {
            browse("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
        }
    }

    pub fn ask_to_touch(self) {
        if DEMO.is_some() {
            return self.may_touch.set(true);
        }
        if !desk::ask_to_touch() {
            browse("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
        }
    }

    /// The link a phone scans or a Mac is given, and how long it is good. The
    /// one before it stops working, unless it was copied and is still good.
    pub fn invite(self) -> Option<(String, Duration)> {
        let left = |at: Instant| keeper::GOOD_FOR.saturating_sub(at.elapsed());
        if let Some((link, at)) = self.given.get().filter(|(_, at)| left(*at) > Duration::from_secs(20)) {
            return Some((link, left(at)));
        }
        self.given.with(|g| *g = None);
        let invite = self.keeper.with(|k| k.as_ref().map(Keeper::invite))?;
        if DEMO.is_some() {
            demo::phone(invite.clone());
        }
        Some((invite.to_link(), keeper::GOOD_FOR))
    }

    /// Copies the link, to be pasted on another Mac.
    pub fn give(self, link: &str, left: Duration) {
        let _ = set_clipboard_text(link.to_owned());
        let made = Instant::now().checked_sub(keeper::GOOD_FOR.saturating_sub(left)).unwrap_or_else(Instant::now);
        self.given.with(|g| *g = Some((link.to_owned(), made)));
    }

    /// What other devices know this Mac by.
    pub fn key(self) -> Option<String> {
        self.keeper.with(|k| k.as_ref().map(Keeper::key))
    }

    pub fn end_invite(self) {
        if self.given.get().is_some() {
            return;
        }
        self.keeper.with(|k| k.as_ref().map(Keeper::end_invite));
    }

    pub fn pause(self, paused: bool) {
        self.keeper.with(|k| k.as_ref().map(|k| k.pause(paused)));
        choose(|c| c.paused = paused);
    }

    pub fn forget(self, key: &str) {
        self.keeper.with(|k| k.as_ref().map(|k| k.forget(key)));
    }

    /// Nobody sees the screen any longer. What else a phone does goes on.
    pub fn end(self) {
        self.meter.with(|m| m.end());
    }

    pub fn way(self, key: &str) -> Option<(Duration, std::net::IpAddr)> {
        self.keeper.with(|k| k.as_ref().and_then(|k| k.way(key)))
    }

    pub fn runs(self, errands: Errands) {
        errand::set(errands.clone());
        choose(|c| (c.before, c.after) = (errands.before.clone(), errands.after.clone()));
        self.errands.set(errands);
        self.failed.set(None);
    }

    pub fn stay_awake(self, on: bool) {
        self.awake.set(on);
        choose(|c| c.awake = on);
    }
}

pub fn browse(what: &str) {
    if let Err(error) = Command::new("/usr/bin/open").arg(what).spawn() {
        log::error!("{what} was not opened: {error}");
    }
}

/// A phone and a screen that are not there.
mod demo {
    use std::{sync::Arc, time::Duration};

    use comet_host::desk::{Meter, What};
    use comet_link::{
        identity::Identity,
        invite::Invite,
        link::{Link, Pipe},
        screen::Viewer,
        wire::{DeskAsk, Hello, VERSION},
    };
    use tokio::time::sleep;

    /// Scans the code, and looks at the screen a while later.
    pub fn phone(invite: Invite) {
        super::NETWORK.spawn(async move {
            sleep(Duration::from_millis(2500)).await;
            let hello = Hello { version: VERSION, device: "我的 iPhone".into(), secret: Some(invite.secret) };
            let Ok((link, _)) = Link::connect(&invite.peer, &Identity::new(), &hello).await else { return };
            sleep(Duration::from_secs(3)).await;
            let ask = DeskAsk { longest: 2560, fps: 60, ..DeskAsk::default() };
            let Ok(_seen) = Viewer::open(&link, &ask).await else { return };
            link.closed().await;
        });
    }

    pub async fn screen(meter: Arc<Meter>, _pipe: Pipe) {
        meter.shows((2560, 1600));
        meter.sees(What::Display);
        let show = async {
            loop {
                meter.add(12_900);
                sleep(Duration::from_micros(16_000)).await;
            }
        };
        tokio::select! {
            () = meter.ended() => {}
            () = show => {}
        }
    }
}
