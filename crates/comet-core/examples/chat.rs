//! Finds the conversations open on a computer and prints how much of each
//! was read, never what they say. Changes nothing.
//!
//! `cargo run -p comet-core --example chat -- <address> <port> <user> <key file>`

use std::time::Duration;

use comet_core::{
    PaneRef,
    chat::{Body, Outcome},
    host::{Host, Phase},
    ssh::{Auth, Target},
};
use tokio::time::{Instant, timeout};

#[tokio::main]
async fn main() {
    env_logger::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [address, port, user, key] = &args[..] else {
        panic!("usage: chat <address> <port> <user> <key file>")
    };
    let host = Host::connect(Target {
        address: address.clone(),
        port: port.parse().unwrap(),
        user: user.clone(),
        auth: Auth::Key(std::fs::read_to_string(key).unwrap()),
        trusted: None,
    });
    let mut state = host.state();
    let sessions = loop {
        let now = state.borrow_and_update().clone();
        match now.phase {
            Phase::Confirm { .. } => host.answer(true),
            Phase::Failed(fault) => panic!("{fault}"),
            Phase::Online if now.sessions.is_some() => break now.sessions.unwrap(),
            _ => {}
        }
        timeout(Duration::from_secs(20), state.changed()).await.expect("connects").unwrap();
    };
    for session in &sessions {
        for (tab, pane) in session.panes() {
            let at = PaneRef {
                source: session.source,
                session: session.id.clone(),
                tab: tab.id.clone(),
                pane: pane.id.clone(),
            };
            let start = Instant::now();
            print!("{} {:<12} ", session.source.name(), pane.command);
            let mut talk = match host.chat(&at).await {
                Ok(talk) => talk,
                Err(fault) => {
                    println!("{fault}");
                    continue;
                }
            };
            let filled = timeout(Duration::from_secs(8), talk.wait_for(|t| !t.items.is_empty())).await.is_ok();
            let took = start.elapsed();
            let talk = talk.borrow().clone();
            let count = |test: fn(&Body) -> bool| talk.items.iter().filter(|i| test(&i.body)).count();
            let open: usize = talk
                .items
                .iter()
                .filter_map(|i| match &i.body {
                    Body::Work(steps) => Some(steps.iter().filter(|s| s.outcome == Outcome::Running).count()),
                    _ => None,
                })
                .sum();
            println!(
                "{:?} filled {filled} in {took:?}: {} said, {} answered, {} work ({open} open), {} artifacts, title {}, cut {}",
                talk.mood,
                count(|b| matches!(b, Body::User { .. })),
                count(|b| matches!(b, Body::Say(_))),
                count(|b| matches!(b, Body::Work(_))),
                talk.artifacts.len(),
                talk.title.is_some(),
                talk.cut,
            );
        }
    }
}
