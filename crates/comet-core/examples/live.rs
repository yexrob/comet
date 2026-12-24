//! Runs every backend against a real computer, in sessions it makes and
//! removes itself.
//!
//! `cargo run -p comet-core --example live -- <address> <port> <user> <key file>`

use std::time::Duration;

use comet_core::{
    PaneRef, Source,
    host::{Host, Phase},
    pane::{PaneEvent, PaneInput, PaneLink},
    ssh::{Auth, Target},
};
use tokio::time::{Instant, timeout};

async fn until(link: &mut PaneLink, what: &str, text: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut seen = Vec::new();
    let start = Instant::now();
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, link.events.recv()).await {
        match event {
            PaneEvent::Data(data) | PaneEvent::Snapshot(data) => seen.extend(data),
            PaneEvent::Resize { cols, rows } => print!("[{cols}x{rows}] "),
            PaneEvent::Closed if text.is_empty() => {
                println!("  ok    {what}");
                return true;
            }
            _ => {}
        }
        if !text.is_empty() && String::from_utf8_lossy(&seen).contains(text) {
            println!("  ok    {what} in {:?}", start.elapsed());
            return true;
        }
    }
    let tail = &seen[seen.len().saturating_sub(500)..];
    println!("  FAIL  {what}: … {:?}", String::from_utf8_lossy(tail));
    false
}

#[tokio::main]
async fn main() {
    env_logger::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [address, port, user, key] = &args[..] else {
        panic!("usage: live <address> <port> <user> <key file>")
    };
    let host = Host::connect(Target {
        address: address.clone(),
        port: port.parse().unwrap(),
        user: user.clone(),
        auth: Auth::Key(std::fs::read_to_string(key).unwrap()),
        trusted: None,
    });
    let mut state = host.state();
    loop {
        let now = state.borrow_and_update().clone();
        match now.phase {
            Phase::Confirm { fingerprint, .. } => {
                println!("host key {fingerprint}");
                host.answer(true);
            }
            Phase::Failed(fault) => panic!("{fault}"),
            Phase::Online if now.sessions.is_some() && now.latency.is_some() => {
                println!("{:?} latency {:?}", now.offer, now.latency.unwrap());
                for s in now.sessions.unwrap() {
                    println!("{} {} tabs {}", s.source.name(), s.id, s.tabs.len());
                }
                break;
            }
            _ => {}
        }
        timeout(Duration::from_secs(20), state.changed()).await.expect("connects").unwrap();
    }

    let mut good = true;
    for source in [Source::Rex, Source::Tmux, Source::Herdr] {
        println!("{}", source.name());
        let made: PaneRef = match host.new_session(source, "comet-live", None).await {
            Ok(made) => made,
            Err(fault) => {
                println!("  skipped: {fault}");
                continue;
            }
        };
        let mut link = host.open(made.clone(), 60, 20);
        // The arithmetic is the shell's, so the echo of what is typed does
        // not count as its answer.
        link.input.send(PaneInput::Bytes(b"echo a$(math 40+2 2>/dev/null || echo 42)b\r".to_vec())).unwrap();
        good &= until(&mut link, "types and reads", "a42b").await;
        link.input.send(PaneInput::Resize { cols: 48, rows: 18 }).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        link.input.send(PaneInput::Bytes(b"stty size | tr ' ' x\r".to_vec())).unwrap();
        good &= until(&mut link, "resizes", "18x48").await;
        drop(link);
        let split = host.split(&made, true).await;
        let tab = host.new_tab(source, &made.session, None).await.expect("a new tab");
        // Reading again takes a moment.
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut found = false;
        while !found && Instant::now() < deadline {
            let sessions = state.borrow_and_update().sessions.clone().unwrap_or_default();
            found = sessions.iter().any(|s| {
                s.id == made.session && s.tabs.len() == 2 && s.tabs.iter().any(|t| t.panes.len() == 2)
            });
            let _ = timeout(Duration::from_secs(1), state.changed()).await;
        }
        println!("  {}  split {split:?} and new tab listed", if found { "ok  " } else { "FAIL" });
        good &= found;
        if let Ok(beside) = &split {
            let done = host.launch(beside, "echo $((40+2))nd").await;
            tokio::time::sleep(Duration::from_millis(700)).await;
            let shows = host.peek(beside).await.map(|p| String::from_utf8_lossy(&p.data).contains("42nd")).unwrap_or(false);
            println!("  {}  starts a program in the new pane, {done:?}", if shows { "ok  " } else { "FAIL" });
            good &= shows;
        }
        // A split pane opens alone, at the phone's size.
        let mut link = host.open(made.clone(), 50, 22);
        tokio::time::sleep(Duration::from_millis(600)).await;
        link.input.send(PaneInput::Bytes(b"stty size | tr ' ' x\r".to_vec())).unwrap();
        good &= until(&mut link, "opens a split pane at full size", "22x50").await;
        link.input.send(PaneInput::Bytes(b"exit\r".to_vec())).unwrap();
        good &= until(&mut link, "notices the end", "").await;
        // A name with what a shell or tmux would take for its own.
        for name in ["it's #1 名字", ""] {
            let done = host.rename_tab(source, &tab.session, &tab.tab, name).await;
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut held = None;
            while Instant::now() < deadline {
                let sessions = state.borrow_and_update().sessions.clone().unwrap_or_default();
                let found = sessions.iter().flat_map(|s| &s.tabs).find(|t| t.id == tab.tab);
                held = found.map(|t| (t.named, t.called().to_owned()));
                if held.as_ref().is_some_and(|(named, now)| *named != name.is_empty() && (name.is_empty() || now == name)) {
                    break;
                }
                held = None;
                let _ = timeout(Duration::from_secs(1), state.changed()).await;
            }
            println!("  {}  names a tab {name:?}: {done:?} {held:?}", if held.is_some() { "ok  " } else { "FAIL" });
            good &= held.is_some();
        }
        host.close_tab(source, &tab.session, &tab.tab).await.expect("closes a tab");
        let renamed = host.rename_session(source, &made.session, "comet-renamed").await;
        let closed = host.close_session(source, &made.session).await;
        println!("  {}  renames {renamed:?} and ends {closed:?} the session", if renamed.is_ok() && closed.is_ok() { "ok  " } else { "FAIL" });
        good &= renamed.is_ok() && closed.is_ok();
    }
    println!("{}", if good { "all good" } else { "something failed" });
    std::process::exit(i32::from(!good));
}
