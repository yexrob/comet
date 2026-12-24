//! A phone and a computer that runs Comet, both in here.

use std::{sync::Arc, time::Duration};

use comet_core::{
    Fault,
    host::{Host, HostState, Paired, Phase},
};
use comet_host::keeper::Keeper;
use comet_link::identity::Identity;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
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
    let _ = Arc::new(road);
}
