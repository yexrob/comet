//! The conversations on a phone, over a slow line that comes and goes.

use std::{
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

use comet_core::{
    chat::{Body, Talk},
    host::{Host, Paired, Phase},
    model::PaneRef,
};
use comet_host::keeper::Keeper;
use comet_link::{identity::Identity, wire::Peer};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
    time::{Instant, sleep, sleep_until, timeout},
};

const CHATS: usize = 8;

/// It has said a megabyte, and goes on counting.
const AGENT: &str = r#"mkdir -p "$HOME/.comet/chats"
f=$HOME/.comet/chats/$$.jsonl
{
  echo '{"type":"hello","agent":"Try"}'
  head -c 330000 /dev/urandom | od -An -tx1 | tr -d '\n' | fold -w 4000 | sed 's/.*/{"type":"user","text":"&"}/'
  echo
} | grep . > "$f"
n=0
while :; do n=$((n + 1)); echo "{\"type\":\"user\",\"text\":\"$n\"}" >> "$f"; sleep 0.2; done
"#;

/// A computer with only a tmux of its own, not that of whoever runs this.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let home = Self(PathBuf::from(format!("/tmp/comet-chat-{}", std::process::id())));
        let tools = home.0.join("tools");
        comet_host::spare::put(&tools);
        std::fs::rename(tools.join("tmux"), tools.join("real")).unwrap();
        let own = format!("#!/bin/sh\nexec '{0}/real' -S '{0}/s' \"$@\"\n", tools.display());
        std::fs::write(tools.join("tmux"), own).unwrap();
        std::fs::set_permissions(tools.join("tmux"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(home.0.join("agent.sh"), AGENT).unwrap();
        // Before one that is installed, whatever the login shell is.
        std::fs::create_dir_all(home.0.join(".config/fish")).unwrap();
        std::fs::write(home.0.join(".config/fish/config.fish"), format!("set -gx PATH '{}' $PATH\n", tools.display())).unwrap();
        let path = format!("PATH='{}':\"$PATH\"; export PATH\n", tools.display());
        for file in [".zshenv", ".bash_profile"] {
            std::fs::write(home.0.join(file), &path).unwrap();
        }
        home
    }

    fn tmux(&self, arguments: &[&str]) {
        assert!(Command::new(self.0.join("tools/tmux")).args(arguments).status().unwrap().success());
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What an agent counted.
fn numbers(talk: &Talk) -> Vec<u64> {
    let number = |body: &Body| match body {
        Body::User { text, .. } if text.len() < 9 => text.parse().ok(),
        _ => None,
    };
    talk.items.iter().filter_map(|item| number(&item.body)).collect()
}

fn said(talk: &Talk) -> u64 {
    numbers(talk).last().copied().unwrap_or(0)
}

/// How many commands of phones run here.
fn commands() -> usize {
    let mine = std::process::id().to_string();
    let all = Command::new("ps").args(["-axo", "ppid=,args="]).output().unwrap().stdout;
    String::from_utf8_lossy(&all).lines().filter(|l| l.trim_start().split(' ').next() == Some(&mine) && l.contains("seat=")).count()
}

struct Way {
    cut: watch::Sender<bool>,
    /// The bytes that came to the phone.
    came: Arc<AtomicU64>,
}

/// Leads to the computer. To the phone go so many bytes in a second, and what
/// is too much for the queue is lost.
fn way(near: UdpSocket, computer: u16, rate: u64) -> Way {
    let (cut, is_cut) = watch::channel(false);
    let came = Arc::new(AtomicU64::new(0));
    let near = Arc::new(near);
    let (queue, mut queued) = mpsc::channel::<(SocketAddr, Vec<u8>)>(200);
    let (to, count) = (near.clone(), came.clone());
    tokio::spawn(async move {
        let mut next = Instant::now();
        while let Some((at, packet)) = queued.recv().await {
            next = next.max(Instant::now()) + Duration::from_nanos(packet.len() as u64 * 1_000_000_000 / rate);
            sleep_until(next).await;
            count.fetch_add(packet.len() as u64, Relaxed);
            let _ = to.send_to(&packet, at).await;
        }
    });
    tokio::spawn(async move {
        let mut far: Vec<(SocketAddr, Arc<UdpSocket>)> = Vec::new();
        let mut buf = vec![0; 2048];
        while let Ok((n, from)) = near.recv_from(&mut buf).await {
            if *is_cut.borrow() {
                continue;
            }
            let at = match far.iter().position(|(at, _)| *at == from) {
                Some(at) => at,
                None => {
                    let out = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                    out.connect(("127.0.0.1", computer)).await.unwrap();
                    let (back, queue, is_cut) = (out.clone(), queue.clone(), is_cut.clone());
                    tokio::spawn(async move {
                        let mut buf = vec![0; 2048];
                        while let Ok(n) = back.recv(&mut buf).await {
                            if !*is_cut.borrow() {
                                let _ = queue.try_send((from, buf[..n].to_vec()));
                            }
                        }
                    });
                    far.push((from, out));
                    far.len() - 1
                }
            };
            let _ = far[at].1.send(&buf[..n]).await;
        }
    });
    Way { cut, came }
}

#[test]
fn a_conversation_goes_on_where_it_was_after_a_break() {
    let home = Home::new();
    // SAFETY: nothing else runs yet.
    unsafe { std::env::set_var("HOME", &home.0) };
    let agent = format!("sh '{}'", home.0.join("agent.sh").display());
    home.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "one", &agent]);
    for _ in 1..CHATS {
        home.tmux(&["new-window", "-t", "one", &agent]);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let keeper = Keeper::open(&home.0.join("host.json"), "Study", None).unwrap();
        let invite = keeper.invite();
        let near = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = near.local_addr().unwrap().port();
        let way = way(near, invite.peer.port, 700_000);
        let host = Host::connect(Paired {
            peer: Peer { addresses: vec!["127.0.0.1".parse().unwrap()], host: None, port, ..invite.peer },
            identity: Identity::new(),
            device: "Phone".into(),
            secret: Some(invite.secret),
        });
        let mut state = host.state();
        let online = timeout(Duration::from_secs(20), state.wait_for(|s| s.phase == Phase::Online && s.sessions.is_some()));
        let sessions = online.await.expect("in time").unwrap().sessions.clone().unwrap();
        let places: Vec<PaneRef> = sessions
            .iter()
            .flat_map(|s| {
                s.panes().map(|(tab, pane)| PaneRef {
                    source: s.source,
                    session: s.id.clone(),
                    tab: tab.id.clone(),
                    pane: pane.id.clone(),
                })
            })
            .collect();
        assert_eq!(places.len(), CHATS);
        // All that has to come fills the line, and that is no break.
        let mut phases = host.state();
        let broke = Arc::new(AtomicU64::new(0));
        let breaks = broke.clone();
        tokio::spawn(async move {
            while phases.changed().await.is_ok() {
                breaks.fetch_add(u64::from(phases.borrow_and_update().phase != Phase::Online), Relaxed);
            }
        });
        let chats = places.iter().map(|at| async { timeout(Duration::from_secs(40), host.chat(at)).await.expect("in time").expect("a conversation") });
        let mut talks = futures_util::future::join_all(chats).await;
        assert_eq!(broke.load(Relaxed), 0, "breaks");
        let items: Vec<usize> = talks.iter().map(|t| t.borrow().items.len()).collect();
        assert!(items.iter().all(|n| *n > 200), "{items:?}");

        for away in [700, 6_000] {
            let before: Vec<u64> = talks.iter().map(|t| said(&t.borrow())).collect();
            way.cut.send_replace(true);
            sleep(Duration::from_millis(away)).await;
            way.cut.send_replace(false);
            host.check();
            let had = way.came.load(Relaxed);
            // More than was said before the break, and in it.
            // What it gives keeps others from writing, so it is let go at once.
            let on = talks
                .iter_mut()
                .zip(before)
                .map(|(talk, before)| async move { talk.wait_for(move |t| said(t) > before + away / 200).await.is_ok() });
            let on = timeout(Duration::from_secs(10), futures_util::future::join_all(on)).await;
            assert!(on.expect("in time").iter().all(|on| *on));
            let came = way.came.load(Relaxed) - had;
            assert!(came < 300_000, "{came} bytes came after {away} ms");
            // Nothing is there twice, and nothing is missing.
            for talk in &talks {
                let numbers = numbers(&talk.borrow());
                assert!(numbers.windows(2).all(|n| n[1] == n[0] + 1), "{numbers:?}");
            }
        }

        // The phone looks at none of them now: nothing goes on for it.
        assert!(commands() > 0);
        drop(talks);
        let end = Instant::now() + Duration::from_secs(15);
        while commands() > 0 {
            assert!(Instant::now() < end, "{} commands are left", commands());
            sleep(Duration::from_millis(200)).await;
        }
    });
}
