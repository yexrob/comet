//! One showing of the screen: the picture in datagrams, all else in order in
//! a stream.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tokio::{
    io::{ReadHalf, WriteHalf},
    sync::mpsc,
    task::AbortHandle,
};

use crate::{
    Result,
    link::{Link, Pipe},
    rate::{Rate, Report},
    shards::{Cut, HEAD, Head, Join, Picture, Wants},
    wire::{self, DeskAsk, DeskDoes, DeskSays},
};

const REPORT: u8 = 2;
const HAVE: u8 = 3;
const PIECES: u8 = 4;
const FRESH: u8 = 5;
const MOVE: u8 = 6;

/// What the encoder has to know, and what a hand on the phone does.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The phone could decode this picture: later ones may build on it.
    Has(u32),
    /// Pictures were lost: the next may build only on what the phone has.
    Fresh,
    /// Bits per second for the picture.
    Rate(u32),
    Pointer { x: f64, y: f64 },
    Does(DeskDoes),
}

/// Numbers for whoever wonders how it goes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Health {
    pub rate: u32,
    pub loss: f32,
    pub rtt: Duration,
}

struct Out {
    seq: u32,
    /// What may have to be sent again.
    sent: VecDeque<(u32, Cut, Instant)>,
    rate: Rate,
    moved: u32,
}

/// The computer's side.
pub struct Caster {
    link: Link,
    out: Arc<Mutex<Out>>,
    says: mpsc::UnboundedSender<DeskSays>,
    start: Instant,
    next: AtomicU32,
    tasks: Vec<AbortHandle>,
}

impl Caster {
    pub fn new(link: Link, pipe: Pipe) -> (Self, mpsc::UnboundedReceiver<Heard>) {
        let start = Instant::now();
        let (heard, hears) = mpsc::unbounded_channel();
        let (says, saying) = mpsc::unbounded_channel();
        let out = Arc::new(Mutex::new(Out { seq: 0, sent: VecDeque::new(), rate: Rate::default(), moved: 0 }));
        let (from, to) = tokio::io::split(pipe);
        link.allowed.store(u64::from(Rate::default().bits()) * 5 / 4, Ordering::Relaxed);
        let tasks = vec![
            tokio::spawn(say(to, saying)).abort_handle(),
            tokio::spawn({
                let (link, out) = (link.clone(), out.clone());
                // The connection outlives a showing: that is over with its
                // stream, whatever else goes on between the two.
                async move {
                    tokio::select! {
                        () = hear_stream(from, heard.clone(), Heard::Does) => {}
                        () = hear_datagrams(link, out, heard, start) => {}
                    }
                }
            })
            .abort_handle(),
        ];
        (Self { link, out, says, start, next: AtomicU32::new(0), tasks }, hears)
    }

    pub fn say(&self, what: DeskSays) {
        let _ = self.says.send(what);
    }

    /// The clock that pictures are dated with, in µs.
    pub fn clock(&self) -> u32 {
        self.start.elapsed().as_micros() as u32
    }

    /// Whether what was sent is on its way. A picture that would only wait
    /// here is better not encoded: a newer one comes.
    pub fn is_free(&self) -> bool {
        let waiting = (4_usize << 20).saturating_sub(self.link.connection.datagram_send_buffer_space());
        let rate = self.out.lock().unwrap().rate.bits() as usize / 8;
        // About a picture at 60 a second.
        waiting < (rate / 60).max(6_000)
    }

    pub fn health(&self) -> Health {
        let out = self.out.lock().unwrap();
        Health { rate: out.rate.bits(), loss: out.rate.loss as f32, rtt: self.link.rtt() }
    }

    /// Sends a picture and says which number it got.
    pub fn show(&self, data: Bytes, key: bool, fresh: bool, at: u32) -> Option<u32> {
        let room = self.link.connection.max_datagram_size()?.min(1400).checked_sub(HEAD)?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut out = self.out.lock().unwrap();
        // A start is worth more care: all that follows hangs on it.
        let share = out.rate.share().or((key || fresh).then_some(20));
        let cut = Cut::new(&Picture { id, key, fresh, at, data }, room, share);
        for index in 0..cut.len() {
            let datagram = cut.datagram(index, out.seq, self.clock(), false)?;
            out.seq = out.seq.wrapping_add(1);
            if self.link.connection.send_datagram(datagram).is_err() {
                return None;
            }
        }
        out.sent.push_back((id, cut, Instant::now()));
        while out.sent.front().is_some_and(|(_, _, at)| at.elapsed() > Duration::from_secs(1)) {
            out.sent.pop_front();
        }
        Some(id)
    }

    pub async fn closed(&self) {
        self.link.closed().await;
    }
}

impl Drop for Caster {
    fn drop(&mut self) {
        self.tasks.iter().for_each(AbortHandle::abort);
        self.link.allowed.store(0, Ordering::Relaxed);
    }
}

async fn say<T: serde::Serialize>(mut to: WriteHalf<Pipe>, mut saying: mpsc::UnboundedReceiver<T>) {
    while let Some(what) = saying.recv().await {
        if wire::put(&mut to, &what).await.is_err() {
            return;
        }
    }
}

async fn hear_stream<T: serde::de::DeserializeOwned, H>(
    mut from: ReadHalf<Pipe>,
    heard: mpsc::UnboundedSender<H>,
    make: impl Fn(T) -> H,
) {
    while let Ok(what) = wire::take(&mut from).await {
        if heard.send(make(what)).is_err() {
            return;
        }
    }
}

async fn hear_datagrams(link: Link, out: Arc<Mutex<Out>>, heard: mpsc::UnboundedSender<Heard>, start: Instant) {
    let mut told = 0;
    while let Ok(mut datagram) = link.connection.read_datagram().await {
        if datagram.is_empty() {
            continue;
        }
        let kind = datagram.get_u8();
        let left = datagram.remaining();
        let news = match kind {
            REPORT if left >= 20 => {
                let report = Report {
                    top: datagram.get_u32(),
                    came: datagram.get_u32(),
                    bytes: datagram.get_u32(),
                    time: datagram.get_u32(),
                    queue: datagram.get_u32(),
                };
                let mut out = out.lock().unwrap();
                out.rate.hear(&report, start.elapsed().as_micros() as u64);
                let rate = out.rate.bits();
                link.allowed.store(u64::from(rate) * 5 / 4, Ordering::Relaxed);
                // Parity and heads take their part of it.
                let part = match out.rate.share() {
                    None => 0.92,
                    Some(share) => 0.92 * share as f64 / (share + 1) as f64,
                };
                let bits = (f64::from(rate) * part) as u32;
                if bits.abs_diff(told) <= told / 25 {
                    continue;
                }
                told = bits;
                Heard::Rate(bits)
            }
            HAVE if left >= 4 => Heard::Has(datagram.get_u32()),
            FRESH => Heard::Fresh,
            PIECES if left >= 4 => {
                let frame = datagram.get_u32();
                let mut out = out.lock().unwrap();
                let Out { seq, sent, .. } = &mut *out;
                let now = start.elapsed().as_micros() as u32;
                if let Some((_, cut, _)) = sent.iter().find(|(id, ..)| *id == frame) {
                    let mut again = |index: usize| {
                        if let Some(datagram) = cut.datagram(index, *seq, now, true) {
                            *seq = seq.wrapping_add(1);
                            let _ = link.connection.send_datagram(datagram);
                        }
                    };
                    match datagram.remaining() {
                        0 => (0..cut.len()).for_each(&mut again),
                        n => (0..n / 2).for_each(|_| again(usize::from(datagram.get_u16()))),
                    }
                }
                continue;
            }
            MOVE if left >= 20 => {
                let number = datagram.get_u32();
                let mut out = out.lock().unwrap();
                // One that was overtaken is of no use.
                if number.wrapping_sub(out.moved) > u32::MAX / 2 {
                    continue;
                }
                out.moved = number;
                Heard::Pointer { x: datagram.get_f64(), y: datagram.get_f64() }
            }
            _ => continue,
        };
        if heard.send(news).is_err() {
            return;
        }
    }
}

/// What the phone gets to see.
#[derive(Debug, Clone, PartialEq)]
pub enum Seen {
    Picture(Picture),
    Says(DeskSays),
}

/// The phone's side.
pub struct Viewer {
    link: Link,
    does: mpsc::UnboundedSender<DeskDoes>,
    moves: AtomicU32,
    tasks: Vec<AbortHandle>,
}

impl Viewer {
    pub async fn open(link: &Link, ask: &DeskAsk) -> Result<(Self, mpsc::UnboundedReceiver<Seen>)> {
        let mut pipe = link.stream(wire::DESK).await?;
        wire::put(&mut pipe, ask).await?;
        let (from, to) = tokio::io::split(pipe);
        let (seen, sees) = mpsc::unbounded_channel();
        let (does, doing) = mpsc::unbounded_channel();
        let tasks = vec![
            tokio::spawn(say(to, doing)).abort_handle(),
            tokio::spawn({
                let link = link.clone();
                async move {
                    tokio::select! {
                        () = hear_stream(from, seen.clone(), Seen::Says) => {}
                        () = watch(link, seen) => {}
                    }
                }
            })
            .abort_handle(),
        ];
        Ok((Self { link: link.clone(), does, moves: AtomicU32::new(0), tasks }, sees))
    }

    pub fn act(&self, what: DeskDoes) {
        let _ = self.does.send(what);
    }

    /// The pointer goes the quick way: only where it is last matters.
    pub fn point(&self, x: f64, y: f64) {
        let mut out = BytesMut::with_capacity(21);
        out.put_u8(MOVE);
        out.put_u32(self.moves.fetch_add(1, Ordering::Relaxed).wrapping_add(1));
        out.put_f64(x);
        out.put_f64(y);
        let _ = self.link.connection.send_datagram(out.freeze());
    }

    /// Tells the computer that a picture could be decoded.
    pub fn has(&self, id: u32) {
        send(&self.link, HAVE, &[id]);
    }

    /// The decoder gave up: it needs one it can start from.
    pub fn lost(&self) {
        send(&self.link, FRESH, &[]);
    }

    pub fn rtt(&self) -> Duration {
        self.link.rtt()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.tasks.iter().for_each(AbortHandle::abort);
    }
}

fn send(link: &Link, kind: u8, numbers: &[u32]) {
    let mut out = BytesMut::with_capacity(1 + numbers.len() * 4);
    out.put_u8(kind);
    numbers.iter().for_each(|n| out.put_u32(*n));
    let _ = link.connection.send_datagram(out.freeze());
}

/// The quickest way through of late, to tell a queue from a long road. The
/// two clocks differ by some amount that does not matter.
#[derive(Default)]
struct Road {
    least: VecDeque<(u64, i64)>,
}

impl Road {
    /// How much longer than the quickest this one took.
    fn queue(&mut self, now: u64, took: i64) -> i64 {
        while self.least.back().is_some_and(|(_, t)| *t >= took) {
            self.least.pop_back();
        }
        self.least.push_back((now, took));
        while self.least.front().is_some_and(|(at, _)| now.saturating_sub(*at) > 10_000_000) {
            self.least.pop_front();
        }
        took - self.least.front().map_or(took, |(_, t)| *t)
    }
}

async fn watch(link: Link, seen: mpsc::UnboundedSender<Seen>) {
    let start = Instant::now();
    let clock = || start.elapsed().as_micros() as u64;
    let mut join = Join::default();
    let mut road = Road::default();
    let mut report = Report::default();
    let mut queues: Vec<i64> = Vec::new();
    // The sender's clock runs over every 71 minutes: it is followed.
    let mut far: Option<(u32, i64)> = None;
    let mut since = 0;
    let mut tick = tokio::time::interval(Duration::from_millis(4));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            datagram = link.connection.read_datagram() => {
                let Ok(datagram) = datagram else { return };
                let now = clock();
                let Some(head) = Head::read(&datagram) else { continue };
                let sent = match far {
                    Some((last, whole)) => whole + i64::from(head.sent.wrapping_sub(last) as i32),
                    None => i64::from(head.sent),
                };
                far = Some((head.sent, sent));
                queues.push(road.queue(now, now as i64 - sent));
                if report.came == 0 || head.seq.wrapping_sub(report.top) < u32::MAX / 2 {
                    report.top = head.seq;
                }
                report.came = report.came.wrapping_add(1);
                report.bytes = report.bytes.wrapping_add(datagram.len() as u32 + 40);
                for picture in join.take(&datagram, now) {
                    if seen.send(Seen::Picture(picture)).is_err() {
                        return;
                    }
                }
            }
            _ = tick.tick() => {
                let now = clock();
                for wants in join.wants(now, link.rtt().as_micros() as u64) {
                    match wants {
                        Wants::Fresh => send(&link, FRESH, &[]),
                        Wants::Pieces(frame, pieces) => {
                            let mut out = BytesMut::with_capacity(5 + pieces.len() * 2);
                            out.put_u8(PIECES);
                            out.put_u32(frame);
                            pieces.iter().for_each(|p| out.put_u16(*p));
                            let _ = link.connection.send_datagram(out.freeze());
                        }
                    }
                }
                if now - since >= 40_000 && !queues.is_empty() {
                    report.time = now as u32;
                    queues.sort_unstable();
                    report.queue = queues[queues.len() / 2].clamp(0, 10_000_000) as u32;
                    send(&link, REPORT, &[report.top, report.came, report.bytes, report.time, report.queue]);
                    queues.clear();
                    since = now;
                }
            }
        }
    }
}
