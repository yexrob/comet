//! Serves a file of a computer to this machine and prints its address.
//!
//! `cargo run -p comet-core --example serve -- <address> <port> <user> <key file> <file>`

use comet_core::{
    host::{Host, Phase},
    ssh::{Auth, Target},
};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [address, port, user, key, file] = &args[..] else {
        panic!("usage: serve <address> <port> <user> <key file> <file>")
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
        let phase = state.borrow_and_update().phase.clone();
        match phase {
            Phase::Confirm { .. } => host.answer(true),
            Phase::Failed(fault) => panic!("{fault}"),
            Phase::Online => break,
            _ => {}
        }
        state.changed().await.unwrap();
    }
    let (_open, address) = host.serve(file).await.unwrap();
    println!("{address}");
    std::future::pending::<()>().await;
}
