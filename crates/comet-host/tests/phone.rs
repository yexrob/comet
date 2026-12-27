//! A phone and a computer that runs Comet, both in here.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use comet_core::{
    Fault,
    host::{Host, HostState, Paired, Phase},
};
use comet_host::keeper::Keeper;
use comet_link::{identity::Identity, wire::Peer};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UdpSocket,
    sync::watch,
    time::{Instant, timeout},
};

fn file(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("comet-host-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder.join("host.json")
}

async fn until(host: &Host, fine: impl Fn(&HostState) -> bool) -> HostState {
    let mut state = host.state();
    timeout(Duration::from_secs(15), async { state.wait_for(|s| fine(s)).await.unwrap().clone() }).await.expect("in time")
}

fn failed(s: &HostState) -> bool {
    matches!(s.phase, Phase::Failed(_))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_lets_a_phone_in_once_and_then_it_is_known() {
    let file = file("pair");
    let keeper = Keeper::open(&file, "Study", None).unwrap();
    let invite = keeper.invite();
    let phone = Paired {
        peer: invite.peer.clone(),
        identity: Identity::new(),
        device: "Phone".into(),
        secret: Some(invite.secret.clone()),
    };
    let host = Host::connect(phone.clone());
    let online = until(&host, |s| s.phase == Phase::Online).await;
    assert!(!online.offer.home.is_empty(), "the shell answers");
    assert_eq!(online.peer.as_ref().map(|p| &p.key), Some(&invite.peer.key));
    let mut seen = keeper.state();
    assert_eq!(seen.borrow_and_update().phones[0].name, "Phone");
    assert_eq!(seen.borrow().here.len(), 1);

    // The same code again, from someone else.
    let other = Host::connect(Paired { identity: Identity::new(), ..phone.clone() });
    assert_eq!(until(&other, failed).await.phase, Phase::Failed(Fault::Unpaired));

    // Known after a restart of both, without a code.
    drop(host);
    timeout(Duration::from_secs(5), seen.wait_for(|s| s.here.is_empty())).await.expect("it notices").unwrap();
    drop((keeper, seen));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let keeper = Keeper::open(&file, "Study", None).unwrap();
    let again = Paired { peer: keeper.invite().peer, secret: None, ..phone };
    let host = Host::connect(again.clone());
    until(&host, |s| s.phase == Phase::Online).await;

    // Paused: it waits. Forgotten: it is over.
    keeper.pause(true);
    until(&host, |s| s.phase == Phase::Reconnecting(Fault::Paused)).await;
    keeper.pause(false);
    until(&host, |s| s.phase == Phase::Online).await;
    keeper.forget(&again.identity.name());
    until(&host, |s| s.phase == Phase::Failed(Fault::Unpaired)).await;
}

/// One of the ways to the computer, for one phone, until it is cut.
fn way(near: UdpSocket, computer: u16) -> watch::Sender<bool> {
    let (cut, is_cut) = watch::channel(false);
    let near = Arc::new(near);
    tokio::spawn(async move {
        // Each socket of the phone is another one here too.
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
                    let (back, near, is_cut) = (out.clone(), near.clone(), is_cut.clone());
                    tokio::spawn(async move {
                        let mut buf = vec![0; 2048];
                        while let Ok(n) = back.recv(&mut buf).await {
                            if !*is_cut.borrow() {
                                let _ = near.send_to(&buf[..n], from).await;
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
    cut
}

#[tokio::test(flavor = "multi_thread")]
async fn away_from_home_it_is_soon_found_at_its_other_address() {
    let keeper = Keeper::open(&file("away"), "Study", None).unwrap();
    let invite = keeper.invite();
    // Both on one port, as they are to a phone.
    let home = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = home.local_addr().unwrap().port();
    let afar = UdpSocket::bind(("::1", port)).await.unwrap();
    let (home, afar) = (way(home, invite.peer.port), way(afar, invite.peer.port));
    let addresses = vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()];
    let host = Host::connect(Paired {
        peer: Peer { addresses: addresses.clone(), host: None, port, ..invite.peer },
        identity: Identity::new(),
        device: "Phone".into(),
        secret: Some(invite.secret),
    });
    let online = until(&host, |s| s.phase == Phase::Online).await;
    let known = online.peer.unwrap().addresses;
    assert!(addresses.iter().all(|a| known.contains(a)), "where it was before is kept");

    // Gone for a moment: what is open goes on.
    let mut seen = keeper.state();
    let road = host.road().await.unwrap();
    home.send_replace(true);
    afar.send_replace(true);
    host.check();
    until(&host, |s| s.phase == Phase::Reconnecting(Fault::Lost)).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(!road.is_closed());
    home.send_replace(false);
    let since = Instant::now();
    until(&host, |s| s.phase == Phase::Online).await;
    assert!(since.elapsed() < Duration::from_secs(3), "{:?}", since.elapsed());

    // The phone leaves the home network, and says so.
    home.send_replace(true);
    afar.send_replace(false);
    let since = Instant::now();
    host.check();
    until(&host, |s| s.phase == Phase::Reconnecting(Fault::Lost)).await;
    let road = loop {
        let road = host.road().await.unwrap();
        if road.remote().is_ipv6() {
            break road;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let shown = since.elapsed();
    until(&host, |s| s.phase == Phase::Online).await;
    assert!(shown < Duration::from_millis(2_500), "the screen may go on after {shown:?}, the rest after {:?}", since.elapsed());
    assert!(!road.is_closed() && !seen.borrow_and_update().here.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_is_known_is_waited_for() {
    let file = file("late");
    let keeper = Keeper::open(&file, "Study", None).unwrap();
    let invite = keeper.invite();
    let identity = Identity::new();
    let phone = Paired { peer: invite.peer, identity, device: "Phone".into(), secret: Some(invite.secret) };
    let host = Host::connect(phone.clone());
    until(&host, |s| s.phase == Phase::Online).await;
    drop((host, keeper));
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Not there when the app starts, as while its network is not up yet.
    let host = Host::connect(Paired { secret: None, ..phone });
    until(&host, |s| matches!(s.phase, Phase::Reconnecting(_))).await;
    let _keeper = Keeper::open(&file, "Study", None).unwrap();
    until(&host, |s| s.phase == Phase::Online).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_shell_does_what_sshd_does() {
    let keeper = Keeper::open(&file("shell"), "Study", None).unwrap();
    let invite = keeper.invite();
    let hello = comet_link::wire::Hello { version: 1, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = comet_link::link::Link::connect(&invite.peer, &Identity::new(), &hello).await.unwrap();
    let ssh = comet_core::ssh::Ssh::over(&road).await.unwrap();

    assert_eq!(ssh.script("cat <<X\n$((6*7)) ${SSH_CONNECTION##* }\nX\necho no >&2").await.unwrap(), "42 22\n");
    // Much output, all of it, while another command goes on.
    let (big, small) = tokio::join!(ssh.script_bytes("head -c 5000000 /dev/zero"), ssh.script("echo hi"));
    assert_eq!((big.unwrap().len(), &small.unwrap()[..]), (5_000_000, "hi\n"));
    // A program that is talked to, and that ends when nobody listens.
    let mut cat = ssh.spawn("cat").await.unwrap();
    cat.write_all(b"there and back").await.unwrap();
    let mut back = [0; 14];
    cat.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"there and back");

    // Ports of the computer's own.
    let near = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = near.local_addr().unwrap().port();
    tokio::spawn(async move { near.accept().await.unwrap().0.write_all(b"web").await });
    let mut web = String::new();
    ssh.tcp(port).await.unwrap().read_to_string(&mut web).await.unwrap();
    assert_eq!(web, "web");
    assert!(ssh.tcp(1).await.is_err());
    // Some listen only at the newer address.
    let near = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
    let port = near.local_addr().unwrap().port();
    tokio::spawn(async move { near.accept().await.unwrap().0.write_all(b"six").await });
    let mut six = String::new();
    ssh.tcp_at("::1", port).await.unwrap().read_to_string(&mut six).await.unwrap();
    assert_eq!(six, "six");
    let _ = Arc::new(road);
}

/// How many programs have this among their words.
fn running(mark: &str) -> usize {
    let found = std::process::Command::new("pgrep").args(["-f", mark]).output().unwrap().stdout;
    found.split(|b| *b == b'\n').filter(|line| !line.is_empty()).count()
}

async fn all_end(mark: &str, within: u64) {
    let ended = async {
        while running(mark) > 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    let in_time = timeout(Duration::from_secs(within), ended).await;
    assert!(in_time.is_ok(), "{} still run", running(mark));
}

// Each reconnection starts what follows the conversations again. What was left
// of the ones before once took all the files the app may open.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_is_gone_leaves_nothing_running() {
    let keeper = Keeper::open(&file("gone"), "Study", None).unwrap();
    let invite = keeper.invite();
    let near = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = near.local_addr().unwrap().port();
    let cut = way(near, invite.peer.port);
    let peer = Peer { addresses: vec!["127.0.0.1".parse().unwrap()], host: None, port, ..invite.peer };
    let hello = comet_link::wire::Hello { version: 1, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = comet_link::link::Link::connect(&peer, &Identity::new(), &hello).await.unwrap();
    let ssh = comet_core::ssh::Ssh::over(&road).await.unwrap();

    // Says something now and then, and notices only by that.
    let mark = format!("comet-gone-{}", std::process::id());
    let follow = format!("/bin/sh -c 'while echo H; do sleep 0.3; done # {mark}'");
    let begin = async || {
        let mut all = Vec::new();
        for _ in 0..3 {
            let mut one = ssh.spawn(&follow).await.unwrap();
            one.read_exact(&mut [0; 2]).await.unwrap();
            all.push(one);
        }
        assert!(running(&mark) >= 3);
        all
    };
    // The phone lets go of them, and goes on.
    drop(begin().await);
    all_end(&mark, 5).await;
    // The phone is gone without a word.
    let _held = begin().await;
    cut.send_replace(true);
    all_end(&mark, 60).await;
}
