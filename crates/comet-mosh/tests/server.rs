//! Against the real `mosh-server`, over a way that loses packets and then
//! changes. Skipped where it is not installed.

use std::{
    net::SocketAddr,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use comet_mosh::{End, Hear, Key, Say, run};
use ghostty_vt::{Terminal, TerminalOptions, fmt::Format, selection::FormatOptions, snapshot::Decoder};
use tokio::{
    net::UdpSocket,
    process::Command,
    sync::{Notify, mpsc},
    time::timeout,
};

async fn server(program: &[&str]) -> Option<(u16, Key)> {
    let found = ["/opt/homebrew/bin/mosh-server", "/usr/local/bin/mosh-server", "/usr/bin/mosh-server"];
    let mosh = found.into_iter().find(|p| std::path::Path::new(p).exists())?;
    let out = Command::new(mosh)
        .args(["new", "-i", "127.0.0.1", "-c", "256", "-l", "LANG=en_US.UTF-8", "--"])
        .args(program)
        .env("LANG", "en_US.UTF-8")
        .env("MOSH_SERVER_NETWORK_TMOUT", "60")
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text.lines().find_map(|l| l.strip_prefix("MOSH CONNECT ")).expect(&text).to_owned();
    let (port, key) = line.split_once(' ').unwrap();
    Some((port.parse().unwrap(), Key::parse(key).unwrap()))
}

/// A way to the server that loses every fifth packet each way.
async fn way(port: u16) -> SocketAddr {
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let at = near.local_addr().unwrap();
    tokio::spawn(async move {
        let count = Arc::new(AtomicU32::new(0));
        let lost = |count: &AtomicU32| count.fetch_add(1, Ordering::Relaxed) % 5 == 3;
        let mut buf = vec![0; 2048];
        let mut from: Option<(SocketAddr, Arc<UdpSocket>)> = None;
        loop {
            let (n, who) = near.recv_from(&mut buf).await.unwrap();
            // A new address of the phone is a new one for the server too.
            if from.as_ref().is_none_or(|(old, _)| *old != who) {
                let far = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                far.connect(("127.0.0.1", port)).await.unwrap();
                from = Some((who, far.clone()));
                let (near, count) = (near.clone(), count.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0; 2048];
                    while let Ok(n) = far.recv(&mut buf).await {
                        if !lost(&count) {
                            let _ = near.send_to(&buf[..n], who).await;
                        }
                    }
                });
            }
            if !lost(&count) {
                let _ = from.as_ref().unwrap().1.send(&buf[..n]).await;
            }
        }
    });
    at
}

/// What the phone would show.
struct Phone(Terminal, mpsc::Receiver<Hear>);

impl Phone {
    fn text(&self) -> String {
        let options = FormatOptions::new().with_emit_format(Format::Plain).with_unwrap(false).with_trim(true);
        // An empty screen has nothing to select.
        let Some(all) = self.0.select_all().unwrap() else { return String::new() };
        let Some(bytes) = self.0.format_selection_alloc(options.with_selection(&all)).unwrap() else { return String::new() };
        String::from_utf8_lossy(&bytes).into_owned()
    }

    async fn until(&mut self, what: &str) {
        let seen = async {
            while !self.text().contains(what) {
                match self.1.recv().await.expect("it goes on") {
                    Hear::Data(bytes) => self.0.vt_write(&bytes),
                    Hear::Snapshot(whole) => self.0 = Decoder::from_slice(&whole).decode().unwrap(),
                    Hear::Resize { cols, rows } => self.0.resize(cols, rows, 8, 16).unwrap(),
                    Hear::Here(_) => {}
                }
            }
        };
        let came = timeout(Duration::from_secs(15), seen).await;
        assert!(came.is_ok(), "never came: {what}; there is:\n{}", self.text());
    }
}

fn phone(hears: mpsc::Receiver<Hear>) -> Phone {
    Phone(Terminal::new(TerminalOptions { cols: 80, rows: 24, ..Default::default() }).unwrap(), hears)
}

#[tokio::test]
async fn types_through_losses_and_a_change_of_network() {
    let Some((port, key)) = server(&["/bin/sh", "-c", "PS1='ready> ' exec /bin/sh"]).await else { return };
    let to = way(port).await;
    let (say, says) = mpsc::unbounded_channel();
    let (hear, hears) = mpsc::channel(64);
    let moved = Arc::new(Notify::new());
    let running = tokio::spawn(run(to, key, says, hear, moved.clone()));
    let test = async {
        let mut phone = phone(hears);
        say.send(Say::Resize { cols: 60, rows: 20 }).unwrap();
        phone.until("ready>").await;
        for c in "echo $((40+2)) 好的".bytes() {
            say.send(Say::Bytes(vec![c])).unwrap();
            tokio::time::sleep(Duration::from_millis(8)).await;
        }
        say.send(Say::Bytes(b"\r".to_vec())).unwrap();
        phone.until("42 好的").await;
        say.send(Say::Bytes(b"stty size\r".to_vec())).unwrap();
        phone.until("20 60").await;
        moved.notify_one();
        say.send(Say::Bytes(b"seq 1 3000; echo moved=$((1+1))\r".to_vec())).unwrap();
        phone.until("moved=2").await;
        say.send(Say::Bytes(b"exit\r".to_vec())).unwrap();
        while phone.1.recv().await.is_some() {}
    };
    tokio::task::LocalSet::new().run_until(test).await;
    let end = timeout(Duration::from_secs(5), running).await.expect("it ends").unwrap().unwrap();
    assert_eq!(end, End::Over);
}

#[tokio::test]
async fn leaving_ends_the_server() {
    let Some((port, key)) = server(&["/bin/cat"]).await else { return };
    let (say, says) = mpsc::unbounded_channel();
    let (hear, mut hears) = mpsc::channel(64);
    let running = tokio::spawn(run(([127, 0, 0, 1], port).into(), key, says, hear, Arc::default()));
    assert!(hears.recv().await.is_some());
    drop(say);
    assert_eq!(running.await.unwrap().unwrap(), End::Released);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The port is free: nobody sits there any more.
    UdpSocket::bind(("127.0.0.1", port)).await.expect("the server is gone");
}

#[tokio::test]
async fn a_blocked_way_is_noticed() {
    let nobody = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let (_say, says) = mpsc::unbounded_channel();
    let (hear, _hears) = mpsc::channel(64);
    let key = Key::parse("zr0jtuYVKJnfJHP/XOOsbQ").unwrap();
    assert_eq!(run(nobody.local_addr().unwrap(), key, says, hear, Arc::default()).await.unwrap(), End::Unreachable);
}
