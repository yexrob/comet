//! The client in the same app, at this computer's own shell.

use std::{sync::Arc, time::Duration};

use comet_core::host::{Door, Host, Phase};
use tokio::time::timeout;

#[tokio::test(flavor = "multi_thread")]
async fn this_computer_needs_no_network() {
    let host = Host::connect(Door(Arc::new(|| Box::new(comet_host::shell::here()))));
    let mut state = host.state();
    let online = timeout(Duration::from_secs(15), state.wait_for(|s| s.phase == Phase::Online)).await.expect("in time").unwrap().clone();
    assert!(!online.offer.home.is_empty(), "the shell answers");
    assert!(host.is_here());
    let file = std::env::temp_dir().join(format!("comet-here-{}", std::process::id()));
    let much = vec![b'x'; 3 << 20];
    std::fs::write(&file, &much).unwrap();
    let read = host.read_file(file.to_str().unwrap(), 4 << 20).await;
    std::fs::remove_file(&file).unwrap();
    assert!(read.unwrap() == much, "more than the pipe holds at once");
}
