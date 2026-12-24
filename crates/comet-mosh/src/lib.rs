//! A client for `mosh-server`, written from its protocol: both sides hold
//! numbered states and send what leads from one to another. A packet that is
//! lost needs no second try, as the next one leads there as well, and the
//! server answers wherever the last good packet came from.

mod seal;
mod screen;
mod wire;

use std::{
    collections::VecDeque,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use tokio::{
    net::UdpSocket,
    sync::{Notify, mpsc},
    time::{Instant, sleep_until},
};

pub use seal::Key;
use screen::Screens;
use wire::{Fragments, Instruction};

/// What the person does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Say {
    Bytes(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

/// What the terminal shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hear {
    /// Output that follows what came before.
    Data(Vec<u8>),
    /// All of the screen, in Ghostty's snapshot format.
    Snapshot(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    /// Whether the computer answers. Told when it changes.
    Here(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The program on the computer has ended.
    Over,
    /// `say` or `hear` was let go.
    Released,
    /// Nothing ever came back: the way is blocked for UDP.
    Unreachable,
}

/// The number of the last state of all.
const LAST: u64 = u64::MAX;
const ALIVE: Duration = Duration::from_secs(3);
/// Without a word for this long, the computer seems gone.
const GONE: Duration = Duration::from_millis(6500);
/// Then another port may find a way that has closed.
const HOP: Duration = Duration::from_secs(10);
/// How long the first answer may take.
const FIRST: Duration = Duration::from_secs(4);

/// Runs until the program ends or the person leaves. `moved` tells that the
/// phone is on another network.
pub async fn run(
    to: SocketAddr,
    key: Key,
    mut say: mpsc::UnboundedReceiver<Say>,
    hear: mpsc::Sender<Hear>,
    moved: Arc<Notify>,
) -> io::Result<End> {
    let mut socket = open(to).await?;
    let mut talk = Talk::new(key);
    let start = Instant::now();
    let (mut hopped, mut here) = (start, false);
    let mut buf = vec![0; 2048];
    // Something for the server to answer.
    talk.due = Some(start);
    loop {
        let now = Instant::now();
        if talk.due.is_some_and(|due| due <= now) {
            for packet in talk.send(now) {
                // No network now: the next one is as good.
                let _ = socket.send(&packet).await;
            }
        }
        if talk.heard.is_none() && now - start > FIRST {
            return Ok(End::Unreachable);
        }
        let quiet = now - talk.heard.unwrap_or(start);
        if here != (quiet < GONE && talk.heard.is_some()) {
            here = !here;
            if hear.send(Hear::Here(here)).await.is_err() {
                return Ok(leave(&mut talk, &socket).await);
            }
        }
        if talk.heard.is_some() && quiet > GONE && now - hopped > HOP {
            hopped = now;
            if let Ok(new) = open(to).await {
                socket = new;
            }
        }
        let wake = [talk.due, Some(now + Duration::from_secs(1))].into_iter().flatten().min().expect("one is there");
        tokio::select! {
            got = socket.recv(&mut buf) => {
                // An error is one of the way, told by a router: it may pass.
                let Ok(n) = got else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let (news, over) = talk.take(&mut buf[..n], Instant::now());
                for news in news {
                    if hear.send(news).await.is_err() {
                        return Ok(leave(&mut talk, &socket).await);
                    }
                }
                if over {
                    for packet in talk.send(Instant::now()) {
                        let _ = socket.send(&packet).await;
                    }
                    return Ok(End::Over);
                }
            }
            said = say.recv() => match said {
                Some(first) => {
                    talk.say(first);
                    while let Ok(more) = say.try_recv() {
                        talk.say(more);
                    }
                    talk.due = Some(Instant::now());
                }
                None => return Ok(leave(&mut talk, &socket).await),
            },
            () = hear.closed() => return Ok(leave(&mut talk, &socket).await),
            () = moved.notified() => {
                if let Ok(new) = open(to).await {
                    socket = new;
                }
                talk.due = Some(Instant::now());
            }
            () = sleep_until(wake) => {}
        }
    }
}

async fn open(to: SocketAddr) -> io::Result<UdpSocket> {
    let any: IpAddr = if to.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any, 0)).await?;
    socket.connect(to).await?;
    Ok(socket)
}

/// Tells the server that nobody is here any more. It would wait for good.
async fn leave(talk: &mut Talk, socket: &UdpSocket) -> End {
    let mut buf = vec![0; 2048];
    for _ in 0..5 {
        for packet in talk.farewell(Instant::now()) {
            let _ = socket.send(&packet).await;
        }
        let answer = async {
            while let Ok(n) = socket.recv(&mut buf).await {
                if talk.is_farewell_heard(&mut buf[..n]) {
                    return;
                }
            }
        };
        if tokio::time::timeout(Duration::from_millis(250), answer).await.is_ok() {
            break;
        }
    }
    End::Released
}

/// Both ends' states, and what is still to be told.
struct Talk {
    key: Key,
    sent: u64,
    start: Instant,
    /// What the person did after the last state the server says it has.
    told: VecDeque<Say>,
    /// That state, and the newest one: each act makes one more.
    known: u64,
    mine: u64,
    /// The newest state a packet has led to.
    last_sent: u64,
    screens: Screens,
    parts: Fragments,
    turn: u64,
    /// The last time the server told, and when that was.
    stamp: Option<(u16, Instant)>,
    /// How long the way is, there and back.
    way: Duration,
    heard: Option<Instant>,
    due: Option<Instant>,
    /// The server has something it was not told is here.
    owes: bool,
}

impl Talk {
    fn new(key: Key) -> Self {
        Self {
            key,
            sent: 0,
            start: Instant::now(),
            told: VecDeque::new(),
            known: 0,
            mine: 0,
            last_sent: 0,
            screens: Screens::default(),
            parts: Fragments::default(),
            turn: 0,
            stamp: None,
            way: Duration::from_millis(500),
            heard: None,
            due: None,
            owes: false,
        }
    }

    fn say(&mut self, what: Say) {
        self.mine += 1;
        self.told.push_back(what);
    }

    fn stamps(&mut self, now: Instant) -> (u16, u16) {
        let time = |at: Instant| (at - self.start).as_millis() as u16;
        let reply = match self.stamp.take() {
            Some((stamp, at)) if now - at < Duration::from_secs(1) => stamp.wrapping_add((now - at).as_millis() as u16),
            _ => u16::MAX,
        };
        (time(now), reply)
    }

    fn pack(&mut self, instruction: &Instruction, now: Instant) -> Vec<Vec<u8>> {
        self.turn += 1;
        let parts = wire::split(self.turn, instruction);
        parts
            .iter()
            .map(|part| {
                let (stamp, reply) = self.stamps(now);
                let mut plain = Vec::with_capacity(part.len() + 4);
                plain.extend(stamp.to_be_bytes());
                plain.extend(reply.to_be_bytes());
                plain.extend(part);
                self.sent += 1;
                self.key.seal(self.sent - 1, &plain)
            })
            .collect()
    }

    /// Everything the server may not have yet, in one step.
    fn send(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let instruction = Instruction {
            old: self.known,
            new: self.mine,
            ack: self.screens.newest(),
            throwaway: self.known,
            diff: wire::acts(&self.told),
        };
        self.last_sent = self.mine;
        self.owes = false;
        // Again if it is not heard of; else only to say that we live.
        let again = (self.way * 2).clamp(Duration::from_millis(60), Duration::from_secs(1));
        self.due = Some(now + if self.known < self.mine { again } else { ALIVE });
        self.pack(&instruction, now)
    }

    fn farewell(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let instruction = Instruction {
            old: self.known,
            new: LAST,
            ack: self.screens.newest(),
            throwaway: self.known,
            diff: Vec::new(),
        };
        self.pack(&instruction, now)
    }

    fn open(&mut self, packet: &mut [u8], now: Instant) -> Option<Instruction> {
        let plain = self.key.open(packet)?;
        let (head, part) = plain.split_at_checked(4)?;
        let number = |at: usize| u16::from_be_bytes([head[at], head[at + 1]]);
        self.stamp = Some((number(0), now));
        if number(2) != u16::MAX {
            let way = Duration::from_millis(((now - self.start).as_millis() as u16).wrapping_sub(number(2)).into());
            if way < Duration::from_secs(5) {
                self.way = if self.heard.is_none() { way } else { (self.way * 7 + way) / 8 };
            }
        }
        self.heard = Some(now);
        self.parts.add(part)
    }

    fn is_farewell_heard(&mut self, packet: &mut [u8]) -> bool {
        self.open(packet, Instant::now()).is_some_and(|i| i.ack == LAST)
    }

    /// What a packet brings, and whether it was the last.
    fn take(&mut self, packet: &mut [u8], now: Instant) -> (Vec<Hear>, bool) {
        let Some(instruction) = self.open(packet, now) else { return (Vec::new(), false) };
        if instruction.ack > self.known && instruction.ack <= self.mine {
            for _ in self.known..instruction.ack {
                self.told.pop_front();
            }
            self.known = instruction.ack;
            if self.known == self.mine {
                self.due = Some(now + ALIVE);
            }
        }
        let before = self.screens.newest();
        let news = self.screens.take(&instruction);
        if self.screens.newest() != before && !self.owes {
            // Soon, with whatever else there is to say by then.
            self.owes = true;
            let soon = now + Duration::from_millis(20);
            self.due = Some(self.due.map_or(soon, |due| due.min(soon)));
        }
        (news, instruction.new == LAST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_all_that_was_not_heard_of() {
        let mut talk = Talk::new(Key::parse("zr0jtuYVKJnfJHP/XOOsbQ").unwrap());
        let now = Instant::now();
        talk.say(Say::Bytes(b"a".to_vec()));
        talk.send(now);
        talk.say(Say::Bytes(b"b".to_vec()));
        talk.send(now);
        assert_eq!((talk.known, talk.mine, talk.told.len()), (0, 2, 2));
        assert!(talk.due.unwrap() < now + ALIVE);
    }
}
