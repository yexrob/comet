//! A computer that is only on a tailnet, for an app that is there by itself.

use std::sync::atomic::{AtomicU16, Ordering};

use comet_link::{
    identity::Identity,
    link::{Door, Link, set_detour},
    wire::{Hello, Peer, VERSION, Welcome},
};

static NEAR: AtomicU16 = AtomicU16::new(0);

#[tokio::test(flavor = "multi_thread")]
async fn it_is_reached_by_a_port_of_the_phone() {
    let computer = Identity::new();
    let door = Door::open(computer.clone(), 0).unwrap();
    NEAR.store(door.port(), Ordering::Relaxed);
    set_detour(|to, port| (to.to_string() == "100.127.255.254" && port == 9).then(|| NEAR.load(Ordering::Relaxed)));
    tokio::spawn(async move {
        let guest = door.next().await.unwrap();
        let welcome = |_: &str, _: &Hello| Welcome { version: VERSION, name: "Mac".into(), user: "me".into(), addresses: vec![], host: None, refused: None };
        let _held = guest.greet(welcome).await.unwrap();
        std::future::pending::<()>().await;
    });
    let peer = Peer { key: computer.name(), addresses: vec!["100.127.255.254".parse().unwrap()], host: None, port: 9 };
    let hello = Hello { version: VERSION, device: "Phone".into(), secret: None };
    let (link, _) = Link::connect(&peer, &Identity::new(), &hello).await.unwrap();
    assert!(link.remote().ip().is_loopback());
}
