//! The client in the same app, at this computer's own shell.

use std::{sync::Arc, time::Duration};

use comet_core::{
    Source,
    host::{Door, Host, Phase},
};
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

/// On a computer with neither Rex, tmux nor herdr. `tmux/try.sh` makes this one
/// look like that.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "run it with tmux/try.sh"]
async fn the_tmux_that_comes_along_keeps_a_terminal() {
    let folder = std::env::temp_dir().join(format!("comet tools {}", std::process::id()));
    comet_host::spare::put(&folder);
    let host = Host::connect(Door(Arc::new(|| Box::new(comet_host::shell::here()))));
    let mut state = host.state();
    let online = timeout(Duration::from_secs(15), state.wait_for(|s| s.phase == Phase::Online)).await.expect("in time").unwrap().clone();
    assert_eq!(online.offer.tmux.as_deref(), folder.join("tmux").to_str());
    let at = host.new_session(Source::Tmux, "comet-try", None).await.expect("a session");
    host.write(&at, "printf 'It %s: 你好\\n' works; echo $TERM\r".as_bytes()).await.unwrap();
    let mut shown = String::new();
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        shown = String::from_utf8_lossy(&host.peek(&at).await.unwrap().data).into_owned();
        if shown.contains("It works: 你好") && shown.contains("tmux-256color") {
            break;
        }
    }
    let closed = host.close_session(Source::Tmux, "comet-try").await;
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(shown.contains("It works: 你好") && shown.contains("tmux-256color"), "{shown}");
    closed.unwrap();
}
