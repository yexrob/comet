//! Keeps the door: who may come in, and who is in.

use std::{
    collections::HashMap,
    io::Write,
    net::IpAddr,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use comet_link::{
    Fault, Result,
    identity::{Identity, secret},
    invite::Invite,
    link::{Asked, Door, Link, Pipe},
    wire::{DeskAsk, Hello, Peer, VERSION, Welcome},
};
use serde::{Deserialize, Serialize};
use tokio::{sync::watch, task::AbortHandle};

/// Where the door is, unless something else is there.
pub const PORT: u16 = 47_147;
/// How long a code on the screen is good.
pub const GOOD_FOR: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    pub key: String,
    pub name: String,
    /// Seconds since 1970.
    pub seen: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    identity: String,
    port: u16,
    phones: Vec<Phone>,
}

/// What there is to show.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub phones: Vec<Phone>,
    /// The keys of those connected.
    pub here: Vec<String>,
    /// Who sees the screen.
    pub watching: Option<String>,
    pub paused: bool,
}

/// Shows the screen to a phone, for as long as the future runs.
pub type Desk = Arc<dyn Fn(Link, DeskAsk, Pipe) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

struct Inner {
    file: PathBuf,
    identity: Identity,
    name: String,
    port: u16,
    state: watch::Sender<State>,
    /// The code on the screen.
    code: Mutex<Option<(String, Instant)>>,
    links: Mutex<HashMap<String, Vec<Link>>>,
    desk: Option<Desk>,
    task: Mutex<Option<AbortHandle>>,
}

/// It stops with the last clone.
#[derive(Clone)]
pub struct Keeper(Arc<Inner>);

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

impl Keeper {
    /// Needs a Tokio runtime. `file` keeps the key and the phones.
    pub fn open(file: &Path, name: &str, desk: Option<Desk>) -> Result<Self> {
        let broken = |e: std::io::Error| Fault::Protocol(format!("{}: {e}", file.display()));
        let mut saved: Saved = match std::fs::read(file) {
            // Starting anew would lock out every phone without a word.
            Ok(text) => serde_json::from_slice(&text).map_err(|e| broken(e.into()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Saved { port: PORT, ..Saved::default() },
            Err(error) => return Err(broken(error)),
        };
        let identity = match &saved.identity[..] {
            "" => Identity::new(),
            text => Identity::load(text)?,
        };
        let door = Door::open(identity.clone(), saved.port).or_else(|_| Door::open(identity.clone(), 0))?;
        saved.port = door.port();
        let inner = Arc::new(Inner {
            file: file.to_owned(),
            identity,
            name: name.to_owned(),
            port: door.port(),
            state: watch::Sender::new(State { phones: saved.phones, ..State::default() }),
            code: Mutex::default(),
            links: Mutex::default(),
            desk,
            task: Mutex::default(),
        });
        inner.save()?;
        let weak = Arc::downgrade(&inner);
        let task = tokio::spawn(async move {
            while let Some(guest) = door.next().await {
                let Some(inner) = weak.upgrade() else { break };
                let weak = weak.clone();
                tokio::spawn(async move {
                    let greeted = guest.greet(|key, hello| inner.judge(key, hello)).await;
                    drop(inner);
                    match greeted {
                        Ok((link, _)) => look_after(&weak, link).await,
                        Err(fault) => log::info!("keeper: turned away: {fault}"),
                    }
                });
            }
        });
        *inner.task.lock().unwrap() = Some(task.abort_handle());
        Ok(Self(inner))
    }

    pub fn state(&self) -> watch::Receiver<State> {
        self.0.state.subscribe()
    }

    /// A new code to scan. The one before it is worth nothing now.
    pub fn invite(&self) -> Invite {
        let secret = secret();
        *self.0.code.lock().unwrap() = Some((secret.clone(), Instant::now()));
        Invite { peer: self.0.peer(), name: self.0.name.clone(), secret }
    }

    /// What other devices know this computer by.
    pub fn key(&self) -> String {
        self.0.peer().key
    }

    pub fn end_invite(&self) {
        *self.0.code.lock().unwrap() = None;
    }

    pub fn forget(&self, key: &str) {
        self.0.state.send_modify(|s| s.phones.retain(|p| p.key != key));
        self.disconnect(key);
        self.0.keep();
    }

    pub fn disconnect(&self, key: &str) {
        for link in self.0.links.lock().unwrap().remove(key).unwrap_or_default() {
            link.close();
        }
    }

    /// Nobody gets in, and those inside leave.
    pub fn pause(&self, paused: bool) {
        self.0.state.send_modify(|s| s.paused = paused);
        if paused {
            for link in self.0.links.lock().unwrap().drain().flat_map(|(_, l)| l) {
                link.close();
            }
        }
    }

    /// How long the way to a phone is, and where it is.
    pub fn way(&self, key: &str) -> Option<(Duration, IpAddr)> {
        let links = self.0.links.lock().unwrap();
        let link = links.get(key)?.last()?;
        Some((link.rtt(), link.remote().ip().to_canonical()))
    }
}

impl Inner {
    fn peer(&self) -> Peer {
        Peer { key: self.identity.name(), addresses: addresses(), host: host(), port: self.port }
    }

    fn judge(&self, key: &str, hello: &Hello) -> Welcome {
        let peer = self.peer();
        let mut welcome = Welcome {
            version: VERSION,
            name: self.name.clone(),
            user: std::env::var("USER").unwrap_or_default(),
            addresses: peer.addresses,
            host: peer.host,
            refused: None,
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
        let name: String = hello.device.chars().filter(|c| !c.is_control()).take(60).collect();
        let mut refuse = |why: &str| welcome.refused = Some(why.into());
        if self.state.borrow().paused {
            refuse("paused");
        } else if let Some(secret) = &hello.secret {
            // Good once, whoever comes with it.
            let mut code = self.code.lock().unwrap();
            if code.as_ref().is_some_and(|(is, since)| is == secret && since.elapsed() < GOOD_FOR) {
                *code = None;
                self.state.send_modify(|s| {
                    s.phones.retain(|p| p.key != key);
                    s.phones.push(Phone { key: key.into(), name, seen: now });
                });
            } else {
                refuse("code");
            }
        } else if !self.state.send_if_modified(|s| {
            s.phones.iter_mut().find(|p| p.key == key).map(|p| (p.seen, p.name) = (now, name.clone())).is_some()
        }) {
            refuse("unknown");
        }
        if welcome.refused.is_none() {
            self.keep();
        }
        welcome
    }

    fn keep(&self) {
        if let Err(fault) = self.save() {
            log::error!("keeper: {fault}");
        }
    }

    fn save(&self) -> Result<()> {
        let saved =
            Saved { identity: self.identity.save(), port: self.port, phones: self.state.borrow().phones.clone() };
        let write = || {
            if let Some(folder) = self.file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            // Whole or not at all, and nobody else's to read.
            let new = self.file.with_extension("new");
            let _ = std::fs::remove_file(&new);
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
            file.write_all(&serde_json::to_vec_pretty(&saved)?)?;
            file.sync_all()?;
            std::fs::rename(&new, &self.file)
        };
        write().map_err(|e| Fault::Protocol(format!("saving: {e}")))
    }
}

async fn look_after(weak: &std::sync::Weak<Inner>, link: Link) {
    let key = link.key.clone();
    let desk = {
        let Some(inner) = weak.upgrade() else { return };
        if inner.state.borrow().paused {
            return link.close();
        }
        inner.links.lock().unwrap().entry(key.clone()).or_default().push(link.clone());
        inner.state.send_modify(|s| {
            if !s.here.contains(&key) {
                s.here.push(key.clone());
            }
        });
        inner.desk.clone()
    };
    let mut screen: Option<AbortHandle> = None;
    while let Ok(asked) = link.asked().await {
        match asked {
            Asked::Shell(pipe) => drop(tokio::spawn(crate::shell::serve(pipe, link.remote()))),
            Asked::Desk(ask, pipe) => {
                let Some(desk) = &desk else { continue };
                // One at a time: a phone that asks again has lost the last.
                if let Some(old) = screen.take() {
                    old.abort();
                }
                let (showing, weak, key) = (desk(link.clone(), ask, pipe), weak.clone(), key.clone());
                screen = Some(
                    tokio::spawn(async move {
                        let _seen = Seen::new(&weak, key);
                        showing.await;
                    })
                    .abort_handle(),
                );
            }
        }
    }
    if let Some(screen) = screen {
        screen.abort();
    }
    let Some(inner) = weak.upgrade() else { return };
    let left = {
        let mut links = inner.links.lock().unwrap();
        let mine = links.entry(key.clone()).or_default();
        mine.retain(|l| !l.is_closed());
        let left = mine.is_empty();
        if left {
            links.remove(&key);
        }
        left
    };
    if left {
        inner.state.send_modify(|s| s.here.retain(|k| *k != key));
    }
}

/// While it lives, someone sees the screen.
struct Seen(std::sync::Weak<Inner>, String);

impl Seen {
    fn new(weak: &std::sync::Weak<Inner>, key: String) -> Self {
        if let Some(inner) = weak.upgrade() {
            inner.state.send_modify(|s| s.watching = Some(key.clone()));
        }
        Self(weak.clone(), key)
    }
}

impl Drop for Seen {
    fn drop(&mut self) {
        if let Some(inner) = self.0.upgrade() {
            inner.state.send_if_modified(|s| s.watching.take_if(|k| *k == self.1).is_some());
        }
    }
}

/// `name.local`, for when the router gave this computer another address.
fn host() -> Option<String> {
    let mut name = [0_u8; 256];
    // SAFETY: the buffer is as long as is said, and its last byte stays zero.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } != 0 {
        return None;
    }
    let name = std::ffi::CStr::from_bytes_until_nul(&name).ok()?.to_str().ok()?;
    let first = name.split('.').next().filter(|n| !n.is_empty())?;
    Some(format!("{first}.local"))
}

/// Where a phone may find this computer: the home network first, then
/// Tailscale.
///
/// The networks this computer makes itself come last, and there may be many:
/// most are for virtual machines. A phone is on one only where this computer
/// is its hotspot.
pub fn addresses() -> Vec<IpAddr> {
    let mut found = Vec::new();
    let mut list = std::ptr::null_mut();
    // SAFETY: the list is freed once, after the last use.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return Vec::new();
        }
        let mut at = list;
        while let Some(entry) = at.as_ref() {
            at = entry.ifa_next;
            let up = entry.ifa_flags & (libc::IFF_UP | libc::IFF_RUNNING) as u32 == (libc::IFF_UP | libc::IFF_RUNNING) as u32;
            let Some(address) = entry.ifa_addr.as_ref().filter(|_| up) else { continue };
            let name = std::ffi::CStr::from_ptr(entry.ifa_name).to_bytes();
            let made = name.starts_with(b"bridge") && name != b"bridge0" || name.starts_with(b"vmenet");
            match i32::from(address.sa_family) {
                libc::AF_INET => {
                    let v4 = &*entry.ifa_addr.cast::<libc::sockaddr_in>();
                    found.push((made, IpAddr::from(u32::from_be(v4.sin_addr.s_addr).to_be_bytes())));
                }
                libc::AF_INET6 => {
                    let v6 = &*entry.ifa_addr.cast::<libc::sockaddr_in6>();
                    found.push((made, IpAddr::from(v6.sin6_addr.s6_addr)));
                }
                _ => {}
            }
        }
        libc::freeifaddrs(list);
    }
    in_order(found)
}

/// `true` for one on a network this computer made.
fn in_order(found: Vec<(bool, IpAddr)>) -> Vec<IpAddr> {
    let mut ranked: Vec<(bool, u8, IpAddr)> = found.into_iter().filter_map(|(made, a)| Some((made, rank(a)?, a))).collect();
    ranked.sort();
    ranked.dedup();
    ranked.into_iter().map(|(.., a)| a).take(8).collect()
}

/// `None` for those of no use to a phone.
fn rank(address: IpAddr) -> Option<u8> {
    match address {
        IpAddr::V4(a) if a.is_loopback() || a.is_link_local() || a.is_unspecified() => None,
        // For tests of devices; proxies on this computer use it for themselves.
        IpAddr::V4(a) if a.octets()[0] == 198 && a.octets()[1] & 0xfe == 18 => None,
        IpAddr::V4(a) if a.is_private() => Some(0),
        // Tailscale's.
        IpAddr::V4(a) if a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64 => Some(1),
        IpAddr::V4(_) => Some(2),
        IpAddr::V6(a) if a.is_unique_local() => Some(3),
        IpAddr::V6(a) if a.is_loopback() || a.is_unicast_link_local() || a.is_unspecified() || a.is_multicast() => None,
        IpAddr::V6(_) => Some(4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_comes_before_far_away_and_useless_ones_are_left_out() {
        let of = |a: &str| rank(a.parse().unwrap());
        assert!(of("192.168.1.4") < of("100.100.1.2") && of("100.100.1.2") < of("fd7a:115c:a1e0::1"));
        assert!(of("127.0.0.1").is_none() && of("169.254.3.4").is_none() && of("fe80::1").is_none());
        assert!(of("198.18.0.1").is_none());
    }

    #[test]
    fn many_virtual_machines_do_not_hide_the_way_from_afar() {
        let made = (0..12).map(|n| (true, IpAddr::from([192, 168, 100 + n, 1])));
        let own = ["100.100.1.2", "192.168.200.4", "fd7a:115c:a1e0::1"].map(|a| (false, a.parse().unwrap()));
        let shown = in_order(made.chain(own).collect());
        let first: Vec<String> = shown.iter().take(4).map(ToString::to_string).collect();
        assert_eq!(first, ["192.168.200.4", "100.100.1.2", "fd7a:115c:a1e0::1", "192.168.100.1"]);
        assert_eq!(shown.len(), 8);
    }
}
