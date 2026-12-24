//! The client at this computer's own shell: makes a tmux session of its own,
//! types into it, and removes it. Give it a `HOME` of its own.

use std::{sync::Arc, time::Duration};

use comet_core::{
    Source,
    host::{Door, Host, Phase},
    pane::{PaneEvent, PaneInput},
};
use tokio::time::{Instant, timeout};

#[tokio::main]
async fn main() {
    let start = Instant::now();
    let host = Host::connect(Door(Arc::new(|| Box::new(comet_host::shell::here()))));
    let mut state = host.state();
    let online = |s: &comet_core::host::HostState| s.phase == Phase::Online && s.sessions.is_some();
    let now = timeout(Duration::from_secs(15), state.wait_for(online)).await.expect("in time").unwrap().clone();
    println!("online in {:?}, tmux {}, {} sessions", start.elapsed(), now.offer.tmux.is_some(), now.sessions.unwrap().len());
    let at = host.new_session(Source::Tmux, "comet-here", None).await.expect("a session");
    let mut link = host.open(at.clone(), 60, 20);
    tokio::time::sleep(Duration::from_millis(600)).await;
    let typed = Instant::now();
    link.input.send(PaneInput::Bytes(b"echo $((40+2))nd\r".to_vec())).unwrap();
    let mut seen = Vec::new();
    let found = timeout(Duration::from_secs(8), async {
        while let Some(event) = link.events.recv().await {
            if let PaneEvent::Data(data) | PaneEvent::Snapshot(data) = event {
                seen.extend(data);
                if String::from_utf8_lossy(&seen).contains("42nd") {
                    return true;
                }
            }
        }
        false
    })
    .await;
    println!("{} types and reads, {:?}", if found == Ok(true) { "ok" } else { "FAIL" }, typed.elapsed());
    host.close_session(Source::Tmux, &at.session).await.expect("removed");
}
