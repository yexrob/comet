//! One showing of the screen: the picture in datagrams, all else in order in
//! a stream. A finger that moves goes in datagrams too: each says all there
//! is to know, so that a lost one holds nothing up.

use std::{
    collections::VecDeque,
    net::IpAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tokio::{
    io::{ReadHalf, WriteHalf},
    sync::{Notify, mpsc},
    task::AbortHandle,
    time::sleep,
};

use crate::{
    Result,
    link::{Link, Pipe, Showing},
    pipe::{Pieces, waiting},
    rate::{FINGER, Rate, Report},
    shards::{Cut, HEAD, Head, Join, Part, Picture, Wants},
    wire::{self, Button, Dated, DeskAsk, DeskDoes, DeskSays, How},
};

const REPORT: u8 = 2;
const HAVE: u8 = 3;
const PIECES: u8 = 4;
const FRESH: u8 = 5;
const MOVE: u8 = 6;
const BEAT: u8 = 7;
const SCROLL: u8 = 8;
const HERE: u8 = 9;
/// 10 is taken by the pipes.
const LAST: u8 = 11;

/// The computer gives a sign of life this often: a screen that stands still
/// sends nothing else.
const BEATS: Duration = Duration::from_millis(250);
/// While no other picture follows, the last one is told of again after so
/// long each.
const ENDS: [Duration; 2] = [Duration::from_millis(8), Duration::from_millis(16)];
/// What is asked for because something got lost may get lost itself: that
/// and the answer go out twice, this far apart.
const TWICE: Duration = Duration::from_millis(6);
/// The answer only when it is no more pieces than these.
const FEW: usize = 4;
/// None for so long, and the way is cut.
pub const QUIET: Duration = Duration::from_secs(1);
/// A press that comes this much later than the way is long, in ms, was meant
/// for a screen that may be another by now.
const LATE: i64 = 1_000;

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

#[derive(Default)]
struct Out {
    seq: u32,
    /// What may have to be sent again.
    sent: VecDeque<(u32, Cut, Instant)>,
    rate: Rate,
    moved: u32,
    /// The last of what the phone did that came in order.
    heard: u32,
    /// The last word on scrolling: its number, and all until then.
    scrolled: (u32, (f64, f64)),
    late: Late,
    /// Pressed too late, so that their release is not done either.
    refused: Vec<Held>,
    /// The last numbers of what the phone asked for.
    asked: VecDeque<u32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Button(Button),
    Key(u32),
}

impl Out {
    /// Whether this was not asked before.
    fn is_new(&mut self, ask: u32) -> bool {
        let new = !self.asked.contains(&ask);
        if new {
            self.asked.push_back(ask);
            self.asked.drain(..self.asked.len().saturating_sub(64));
        }
        new
    }

    /// Pieces of a picture as they go out again; all of them when none is
    /// named.
    fn again(&mut self, frame: u32, pieces: &[u16], now: u32) -> Vec<Bytes> {
        let Self { seq, sent, .. } = self;
        let Some((_, cut, _)) = sent.iter().find(|(id, ..)| *id == frame) else { return Vec::new() };
        let mut piece = |index: usize| {
            let datagram = cut.datagram(index, *seq, now, true)?;
            *seq = seq.wrapping_add(1);
            Some(datagram)
        };
        match pieces {
            [] => (0..cut.len()).filter_map(&mut piece).collect(),
            some => some.iter().filter_map(|index| piece(usize::from(*index))).collect(),
        }
    }

    fn scroll(&mut self, number: u32, x: f64, y: f64, all: (f64, f64)) -> Option<Heard> {
        let (last, had) = self.scrolled;
        // One that was overtaken is of no use.
        if number == last || number.wrapping_sub(last) > u32::MAX / 2 || !(all.0 + all.1).is_finite() {
            return None;
        }
        self.scrolled = (number, all);
        Some(Heard::Does(DeskDoes::Scroll { x, y, dx: all.0 - had.0, dy: all.1 - had.1 }))
    }

    /// What a message of the phone comes to: something to do, or an answer.
    /// `at` is the phone's clock, of one that dates them.
    fn does(&mut self, at: Option<u32>, what: DeskDoes) -> (Option<Heard>, Option<DeskSays>) {
        let late = at.is_some_and(|at| self.late.by(ticks(), at) > LATE);
        let held = match what {
            DeskDoes::Press { button, down, .. } => Some((Held::Button(button), down)),
            DeskDoes::Key { keysym, down } => Some((Held::Key(keysym), down)),
            _ => None,
        };
        if let Some((held, down)) = held {
            let refused = self.refused.contains(&held);
            self.refused.retain(|other| *other != held);
            if down && late {
                self.refused.push(held);
            }
            if if down { late } else { refused } {
                return (None, None);
            }
        }
        let what = match what {
            DeskDoes::Tap { tap, .. } if late => return (None, Some(DeskSays::Did { tap, how: How::Late })),
            DeskDoes::Scrolled { number, x, y, dx, dy } => self.scroll(number, x, y, (dx, dy)),
            // Whoever types it knows where it was to go.
            DeskDoes::Type { run, n, field, stale, gone, text } => {
                Some(Heard::Does(DeskDoes::Type { run, n, field, stale: stale || late, gone, text }))
            }
            what => Some(Heard::Does(what)),
        };
        (what, None)
    }
}

/// The computer's side.
pub struct Caster {
    link: Link,
    showing: u16,
    out: Arc<Mutex<Out>>,
    says: mpsc::UnboundedSender<DeskSays>,
    start: Instant,
    next: AtomicU32,
    shown: Arc<Notify>,
    tasks: Vec<AbortHandle>,
    _shows: Showing,
}

impl Caster {
    pub fn new(link: Link, pipe: Pipe, ask: &DeskAsk) -> (Self, mpsc::UnboundedReceiver<Heard>) {
        let (start, showing) = (Instant::now(), ask.showing);
        let (heard, hears) = mpsc::unbounded_channel();
        let (says, saying) = mpsc::unbounded_channel();
        let rate = Rate::from(ask.start);
        link.allowed.store(u64::from(rate.bits()) * 5 / 4, Ordering::Relaxed);
        let out = Arc::new(Mutex::new(Out { rate, ..Out::default() }));
        let (pieces, shown) = (link.post.pieces(), Arc::new(Notify::new()));
        let (from, to) = tokio::io::split(pipe);
        let mut tasks = vec![
            tokio::spawn(say(to, saying)).abort_handle(),
            tokio::spawn({
                let (link, out, says) = (link.clone(), out.clone(), says.clone());
                // The connection outlives a showing: that is over with its
                // stream, whatever else goes on between the two. One task
                // hears both, so that they are handed on in the order they
                // are looked at.
                async move {
                    tokio::select! {
                        () = hear_stream(from, link.speaks, out.clone(), says, heard.clone()) => {}
                        () = hear_datagrams(link, showing, pieces, out, heard, start) => {}
                    }
                }
            })
            .abort_handle(),
        ];
        if link.speaks >= 2 {
            tasks.push(tokio::spawn(beat(link.clone(), showing, out.clone())).abort_handle());
            tasks.push(tokio::spawn(end(link.clone(), showing, out.clone(), shown.clone(), start)).abort_handle());
        }
        let _shows = link.socket.shows();
        (Self { link, showing, out, says, start, next: AtomicU32::new(0), shown, tasks, _shows }, hears)
    }

    /// Whether the phone hears what became of what it did, and more of the
    /// kind. An older one does not.
    pub fn answers(&self) -> bool {
        self.link.speaks >= 2
    }

    /// An older phone is not told what it does not know.
    pub fn say(&self, what: DeskSays) {
        if what.since() <= self.link.speaks {
            let _ = self.says.send(what);
        }
    }

    /// Bits per second for the picture, as [`Heard::Rate`] will say.
    pub fn bits(&self) -> u32 {
        self.out.lock().unwrap().rate.picture()
    }

    /// The clock that pictures are dated with, in µs.
    pub fn clock(&self) -> u32 {
        self.start.elapsed().as_micros() as u32
    }

    /// Whether what was sent is on its way. A picture that would only wait
    /// here is better not encoded: a newer one comes.
    pub fn is_free(&self) -> bool {
        let rate = self.out.lock().unwrap().rate.bits() as usize / 8;
        // About a picture at 60 a second.
        waiting(&self.link.connection) < (rate / 60).max(6_000)
    }

    pub fn health(&self) -> Health {
        let out = self.out.lock().unwrap();
        Health { rate: out.rate.bits(), loss: out.rate.loss as f32, rtt: self.link.rtt() }
    }

    /// Whether the phone can look at one window, and choose it.
    pub fn chooses(&self) -> bool {
        self.link.speaks >= 3
    }

    /// The number the next picture gets.
    pub fn next(&self) -> u32 {
        self.next.load(Ordering::Relaxed)
    }

    /// Sends a picture and says which number it got. `part` only when it is of
    /// a window, and `small` only to a phone that [`chooses`](Self::chooses).
    pub fn show(&self, data: Bytes, key: bool, fresh: bool, at: u32, part: Option<Part>, small: bool) -> Option<u32> {
        let room = self.link.connection.max_datagram_size()?.min(1400).checked_sub(HEAD)?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut out = self.out.lock().unwrap();
        // A start is worth more care: all that follows hangs on it.
        let share = out.rate.share().or((key || fresh).then_some(20));
        let cut = Cut::new(&Picture { id, key, fresh, at, part, small, data }, room, share).of(self.showing);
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
        self.shown.notify_one();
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

async fn hear_stream(
    mut from: ReadHalf<Pipe>,
    speaks: u32,
    out: Arc<Mutex<Out>>,
    says: mpsc::UnboundedSender<DeskSays>,
    heard: mpsc::UnboundedSender<Heard>,
) {
    let hear = |dated: Option<(u32, u32)>, does| {
        let (what, answer) = {
            let mut out = out.lock().unwrap();
            out.heard = dated.map_or(0, |(n, _)| n);
            out.does(dated.map(|(_, at)| at), does)
        };
        if let Some(answer) = answer {
            let _ = says.send(answer);
        }
        what.is_none_or(|what| heard.send(what).is_ok())
    };
    if speaks >= 2 {
        wire::take_all(&mut from, |Dated { n, at, does }| hear(Some((n, at)), does)).await;
    } else {
        wire::take_all(&mut from, |does| hear(None, does)).await;
    }
}

/// Says that it is still there, and how the way does.
async fn beat(link: Link, showing: u16, out: Arc<Mutex<Out>>) {
    let mut tick = tokio::time::interval(BEATS);
    loop {
        tick.tick().await;
        let (rate, loss) = {
            let out = out.lock().unwrap();
            (out.rate.bits(), (out.rate.loss * 10_000.0) as u32)
        };
        send(&link, showing, BEAT, &[rate, loss]);
    }
}

/// Says after a picture that this was all of it. When its end got lost, or
/// all of it, only the next one would tell otherwise: on a screen that stands
/// still there may be none for long.
async fn end(link: Link, showing: u16, out: Arc<Mutex<Out>>, shown: Arc<Notify>, start: Instant) {
    let mut step = ENDS.len();
    loop {
        let wait = ENDS.get(step).copied();
        let again = tokio::select! {
            biased;
            () = shown.notified() => false,
            () = sleep(wait.unwrap_or_default()), if wait.is_some() => true,
        };
        step = if again { step + 1 } else { 0 };
        let mut out = out.lock().unwrap();
        let Some((id, cut, _)) = out.sent.back() else { continue };
        let id = *id;
        // A small one is itself the quickest way to say so. It is what typing
        // shows. More of them must not take all the room there is.
        let room = step == ENDS.len() || cut.size() < out.rate.bits() as usize / 960;
        if again && room && cut.count() <= 2 {
            for datagram in out.again(id, &[], start.elapsed().as_micros() as u32) {
                let _ = link.connection.send_datagram(datagram);
            }
        }
        send(&link, showing, LAST, &[id]);
    }
}

/// The start of a datagram. From version 2 on it says which showing it is of.
fn begin(link: &Link, showing: u16, kind: u8, more: usize) -> BytesMut {
    let mut out = BytesMut::with_capacity(3 + more);
    out.put_u8(kind);
    if link.speaks >= 2 {
        out.put_u16(showing);
    }
    out
}

/// What kind of datagram it is. None that is of another showing.
fn kind_of(link: &Link, showing: u16, datagram: &mut Bytes) -> Option<u8> {
    let kind = datagram.has_remaining().then(|| datagram.get_u8())?;
    let ours = link.speaks < 2 || (datagram.remaining() >= 2 && datagram.get_u16() == showing);
    ours.then_some(kind)
}

fn send(link: &Link, showing: u16, kind: u8, numbers: &[u32]) {
    let mut out = begin(link, showing, kind, numbers.len() * 4);
    numbers.iter().for_each(|n| out.put_u32(*n));
    let _ = link.connection.send_datagram(out.freeze());
}

async fn hear_datagrams(
    link: Link,
    showing: u16,
    mut pieces: Pieces,
    out: Arc<Mutex<Out>>,
    heard: mpsc::UnboundedSender<Heard>,
    start: Instant,
) {
    let mut told = 0;
    let numbered = link.speaks >= 2;
    let resend = move |link: &Link, out: &Mutex<Out>, frame, pieces: &[u16]| {
        let again = out.lock().unwrap().again(frame, pieces, start.elapsed().as_micros() as u32);
        let count = again.len();
        for datagram in again {
            let _ = link.connection.send_datagram(datagram);
        }
        count
    };
    while let Some((_, mut datagram)) = pieces.recv().await {
        let Some(kind) = kind_of(&link, showing, &mut datagram) else { continue };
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
                let bits = out.rate.picture();
                if bits.abs_diff(told) <= told / 25 {
                    continue;
                }
                told = bits;
                Heard::Rate(bits)
            }
            HAVE if left >= 4 => Heard::Has(datagram.get_u32()),
            FRESH if numbered && left >= 4 && !out.lock().unwrap().is_new(datagram.get_u32()) => continue,
            FRESH => Heard::Fresh,
            PIECES if left >= if numbered { 8 } else { 4 } => {
                if numbered && !out.lock().unwrap().is_new(datagram.get_u32()) {
                    continue;
                }
                let frame = datagram.get_u32();
                let pieces: Vec<u16> = (0..datagram.remaining() / 2).map(|_| datagram.get_u16()).collect();
                if (1..=FEW).contains(&resend(&link, &out, frame, &pieces)) && numbered {
                    let (link, out) = (link.clone(), out.clone());
                    tokio::spawn(async move {
                        sleep(TWICE).await;
                        resend(&link, &out, frame, &pieces);
                    });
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
            SCROLL if left >= 40 => {
                let (number, after) = (datagram.get_u32(), datagram.get_u32());
                let [x, y, dx, dy] = std::array::from_fn(|_| datagram.get_f64());
                let mut out = out.lock().unwrap();
                // It overtook a tap, which would hit something else now. The
                // next one says all of it again.
                if after != out.heard && after.wrapping_sub(out.heard) < u32::MAX / 2 {
                    continue;
                }
                let Some(scroll) = out.scroll(number, x, y, (dx, dy)) else { continue };
                scroll
            }
            HERE if left >= 4 => {
                out.lock().unwrap().late.hears(ticks(), datagram.get_u32());
                continue;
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
    /// How the way does, a few times a second. An older computer never says.
    Health(Health),
    /// Nothing comes any more, not even a sign of life; or it does again.
    Quiet(bool),
}

/// The phone's side.
pub struct Viewer {
    link: Link,
    showing: u16,
    does: mpsc::UnboundedSender<Dated>,
    /// The number of the last of those.
    done: AtomicU32,
    moves: AtomicU32,
    wheel: Mutex<Wheel>,
    /// When something was done last, by [`ticks`].
    acted: Arc<AtomicU64>,
    tasks: Vec<AbortHandle>,
    _shows: Showing,
}

/// All that was scrolled in this showing.
#[derive(Clone, Copy, Default)]
struct Wheel {
    number: u32,
    at: (f64, f64),
    all: (f64, f64),
    /// Only datagrams said so.
    loose: bool,
}

/// What a way carried of late, so that the next showing need not find out
/// again.
struct Way {
    computer: String,
    at: IpAddr,
    rate: u32,
    /// By [`ticks`].
    when: u64,
}

static WAYS: Mutex<Vec<Way>> = Mutex::new(Vec::new());
/// Later than this, in ms, it may be any other way.
const KEEPS: u64 = 600_000;

impl Way {
    fn note(link: &Link, rate: u32) {
        let (at, when) = (link.remote().ip(), ticks());
        let mut ways = WAYS.lock().unwrap();
        ways.retain(|way| (way.at != at || way.computer != link.key) && when - way.when < KEEPS);
        ways.push(Self { computer: link.key.clone(), at, rate, when });
    }

    fn known(link: &Link) -> Option<u32> {
        let (at, now) = (link.remote().ip(), ticks());
        let ways = WAYS.lock().unwrap();
        ways.iter().find(|way| way.at == at && way.computer == link.key && now - way.when < KEEPS).map(|way| way.rate)
    }
}

impl Viewer {
    pub async fn open(link: &Link, ask: &DeskAsk) -> Result<(Self, mpsc::UnboundedReceiver<Seen>)> {
        static SHOWINGS: AtomicU16 = AtomicU16::new(1);
        let showing = SHOWINGS.fetch_add(1, Ordering::Relaxed);
        let (pieces, acted) = (link.post.pieces(), Arc::new(AtomicU64::new(0)));
        let mut pipe = link.stream(wire::DESK).await?;
        wire::put(&mut pipe, &DeskAsk { showing, start: Way::known(link).or(ask.start), ..ask.clone() }).await?;
        let (mut from, to) = tokio::io::split(pipe);
        let (seen, sees) = mpsc::unbounded_channel();
        let (does, doing) = mpsc::unbounded_channel();
        let tasks = vec![
            tokio::spawn(do_all(to, doing, link.speaks >= 2)).abort_handle(),
            tokio::spawn({
                let (link, acted) = (link.clone(), acted.clone());
                async move {
                    tokio::select! {
                        () = wire::take_all(&mut from, |what| seen.send(Seen::Says(what)).is_ok()) => {}
                        () = watch(link, showing, pieces, acted, seen.clone()) => {}
                    }
                }
            })
            .abort_handle(),
        ];
        link.allowed.store(FINGER, Ordering::Relaxed);
        let (done, moves, wheel, _shows) = (AtomicU32::new(0), AtomicU32::new(0), Mutex::default(), link.socket.shows());
        Ok((Self { link: link.clone(), showing, does, done, moves, wheel, acted, tasks, _shows }, sees))
    }

    fn acts(&self) {
        self.acted.store(ticks(), Ordering::Relaxed);
    }

    pub fn act(&self, what: DeskDoes) {
        self.settle();
        self.put(what);
    }

    fn put(&self, does: DeskDoes) {
        self.acts();
        if does.since() <= self.link.speaks {
            // What only says again how far it was scrolled is not waited for.
            let one = u32::from(!matches!(does, DeskDoes::Scrolled { .. }));
            let n = self.done.fetch_add(one, Ordering::Relaxed).wrapping_add(one);
            let _ = self.does.send(Dated { n, at: ticks() as u32, does });
        }
    }

    /// Whether the computer says what became of what was done here. An older
    /// one does not.
    pub fn answers(&self) -> bool {
        self.link.speaks >= 2
    }

    /// Whether one window can be looked at, and chosen.
    pub fn chooses(&self) -> bool {
        self.link.speaks >= 3
    }

    /// A press and its release, on the picture with the number `seen`.
    pub fn tap(&self, tap: u32, (x, y): (f64, f64), button: Button, clicks: u32, seen: Option<u32>) {
        if self.answers() {
            return self.act(DeskDoes::Tap { tap, x, y, button, clicks, seen });
        }
        for down in [true, false] {
            self.act(DeskDoes::Press { x, y, button, down, clicks });
        }
    }

    /// Moves what is at a place by so much, in points.
    pub fn scroll(&self, (x, y): (f64, f64), dx: f64, dy: f64) {
        if self.link.speaks < 2 {
            return self.put(DeskDoes::Scroll { x, y, dx, dy });
        }
        self.acts();
        let mut wheel = self.wheel.lock().unwrap();
        let all = (wheel.all.0 + dx, wheel.all.1 + dy);
        *wheel = Wheel { number: wheel.number.wrapping_add(1), at: (x, y), all, loose: true };
        let mut out = begin(&self.link, self.showing, SCROLL, 40);
        out.put_u32(wheel.number);
        out.put_u32(self.done.load(Ordering::Relaxed));
        [x, y, all.0, all.1].into_iter().for_each(|n| out.put_f64(n));
        let _ = self.link.connection.send_datagram(out.freeze());
    }

    /// Says all scrolling so far once more, in order: when it is over, as no
    /// later datagram makes up for a lost one, and before anything else.
    pub fn settle(&self) {
        let wheel = {
            let mut wheel = self.wheel.lock().unwrap();
            let was = *wheel;
            wheel.loose = false;
            was
        };
        if let Wheel { number, at: (x, y), all: (dx, dy), loose: true } = wheel {
            self.put(DeskDoes::Scrolled { number, x, y, dx, dy });
        }
    }

    /// The pointer goes the quick way: only where it is last matters.
    pub fn point(&self, x: f64, y: f64) {
        self.acts();
        let mut out = begin(&self.link, self.showing, MOVE, 20);
        out.put_u32(self.moves.fetch_add(1, Ordering::Relaxed).wrapping_add(1));
        out.put_f64(x);
        out.put_f64(y);
        let _ = self.link.connection.send_datagram(out.freeze());
    }

    /// Tells the computer that a picture could be decoded.
    pub fn has(&self, id: u32) {
        send(&self.link, self.showing, HAVE, &[id]);
    }

    /// The decoder gave up: it needs one it can start from.
    pub fn lost(&self) {
        send(&self.link, self.showing, FRESH, &[]);
    }

    pub fn rtt(&self) -> Duration {
        self.link.rtt()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.tasks.iter().for_each(AbortHandle::abort);
        self.link.allowed.store(0, Ordering::Relaxed);
    }
}

async fn do_all(mut to: WriteHalf<Pipe>, mut doing: mpsc::UnboundedReceiver<Dated>, dated: bool) {
    while let Some(what) = doing.recv().await {
        let went = if dated { wire::put(&mut to, &what).await } else { wire::put(&mut to, &what.does).await };
        if went.is_err() {
            return;
        }
    }
}

/// A clock in ms that goes on while the device sleeps.
fn ticks() -> u64 {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: it writes the one struct it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut at) };
    at.tv_sec as u64 * 1000 + at.tv_nsec as u64 / 1_000_000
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
        took - self.least().unwrap_or(took)
    }

    fn least(&self) -> Option<i64> {
        self.least.front().map(|(_, took)| *took)
    }
}

/// How late a message of the phone is, against its quickest datagram of
/// late: those are never sent twice. In ms of the two clocks.
#[derive(Default)]
struct Late {
    /// By how much the clocks differ, more or less.
    apart: Option<u32>,
    road: Road,
}

impl Late {
    fn took(&self, now: u64, sent: u32) -> Option<i64> {
        Some(i64::from((now as u32).wrapping_sub(sent).wrapping_sub(self.apart?) as i32))
    }

    fn hears(&mut self, now: u64, sent: u32) {
        self.apart.get_or_insert((now as u32).wrapping_sub(sent));
        if let Some(took) = self.took(now, sent) {
            self.road.queue(now * 1000, took * 1000);
        }
    }

    fn by(&self, now: u64, sent: u32) -> i64 {
        self.took(now, sent).zip(self.road.least()).map_or(0, |(took, least)| took - least / 1000)
    }
}

async fn watch(link: Link, showing: u16, mut pieces: Pieces, acted: Arc<AtomicU64>, seen: mpsc::UnboundedSender<Seen>) {
    let start = Instant::now();
    let clock = || start.elapsed().as_micros() as u64;
    let mut join = Join::default();
    let mut road = Road::default();
    let mut report = Report::default();
    let mut queues: Vec<i64> = Vec::new();
    // The sender's clock runs over every 71 minutes: it is followed.
    let mut far: Option<(u32, i64)> = None;
    let mut since = 0;
    // Whether it gives signs of life, and when the last one came.
    let alive = link.speaks >= 2;
    let mut heard = None;
    let mut quiet = false;
    // When the last silence was over, and what was done against it.
    let mut back = 0;
    let (mut here, mut moved) = (None, None);
    // What was asked for, to be asked once more, and how often there was
    // something to ask for.
    let mut asked: VecDeque<(u64, Bytes)> = VecDeque::new();
    let mut asks = 0_u32;
    let mut tick = tokio::time::interval(Duration::from_millis(4));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            datagram = pieces.recv() => {
                let Some((came, mut datagram)) = datagram else { return };
                let now = came.saturating_duration_since(start).as_micros() as u64;
                let head = Head::read(&datagram).filter(|head| !alive || head.showing == showing);
                let mut health = None;
                if head.is_none() {
                    match kind_of(&link, showing, &mut datagram) {
                        Some(BEAT) if alive && datagram.remaining() >= 8 => {
                            let (rate, loss) = (datagram.get_u32(), datagram.get_u32() as f32 / 10_000.0);
                            health = Some(Health { rate, loss, rtt: link.rtt() });
                        }
                        Some(LAST) if alive && datagram.remaining() >= 4 => join.over(datagram.get_u32(), now),
                        _ => continue,
                    }
                }
                heard = Some(now);
                if std::mem::take(&mut quiet) {
                    back = now;
                    join.restart();
                    if seen.send(Seen::Quiet(false)).is_err() {
                        return;
                    }
                }
                if let Some(health) = health {
                    Way::note(&link, health.rate);
                    if seen.send(Seen::Health(health)).is_err() {
                        return;
                    }
                }
                let Some(head) = head else { continue };
                let sent = match far {
                    Some((last, whole)) => whole + i64::from(head.sent.wrapping_sub(last) as i32),
                    None => i64::from(head.sent),
                };
                far = Some((head.sent, sent));
                let queue = road.queue(now, now as i64 - sent);
                // One that a cut held up says nothing about the way as it is.
                if queue <= (now - back) as i64 {
                    queues.push(queue);
                }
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
                // Only a way that was there can be cut. What waits here is
                // only late to be looked at.
                if alive && !quiet && pieces.is_empty() && heard.is_some_and(|at| now - at > QUIET.as_micros() as u64) {
                    quiet = true;
                    if seen.send(Seen::Quiet(true)).is_err() {
                        return;
                    }
                }
                // From another socket the computer sees another way: it goes
                // on at once with that, where on the old one it would wait
                // for answers that never come.
                if quiet && moved.is_none_or(|at| now.saturating_sub(at) > 3_000_000) {
                    moved = Some(now);
                    let _ = link.rebind();
                }
                // The first one that gets through brings the computer to the
                // new socket. And a phone's radio sleeps soon after it sent
                // something: until what was done shows on the screen it is
                // kept awake, or that would have to wait for it.
                let idle = ticks().saturating_sub(acted.load(Ordering::Relaxed));
                let pause = if (15..500).contains(&idle) {
                    20_000
                } else if quiet {
                    200_000
                } else {
                    1_000_000
                };
                if alive && here.is_none_or(|at| now.saturating_sub(at) >= pause) {
                    here = Some(now);
                    send(&link, showing, HERE, &[ticks() as u32]);
                }
                while let Some((_, ask)) = asked.pop_front_if(|(due, _)| *due <= now) {
                    let _ = link.connection.send_datagram(ask);
                }
                for wants in join.wants(now, link.rtt().as_micros() as u64) {
                    let (kind, pieces) = match &wants {
                        Wants::Fresh => (FRESH, &[][..]),
                        Wants::Pieces(_, pieces) => (PIECES, &pieces[..]),
                    };
                    let mut out = begin(&link, showing, kind, 8 + pieces.len() * 2);
                    if alive {
                        asks = asks.wrapping_add(1);
                        out.put_u32(asks);
                    }
                    if let Wants::Pieces(frame, _) = wants {
                        out.put_u32(frame);
                    }
                    pieces.iter().for_each(|p| out.put_u16(*p));
                    let ask = out.freeze();
                    let _ = link.connection.send_datagram(ask.clone());
                    if alive {
                        asked.push_back((now + TWICE.as_micros() as u64, ask));
                    }
                }
                if now - since >= 40_000 && !queues.is_empty() {
                    report.time = now as u32;
                    queues.sort_unstable();
                    report.queue = queues[queues.len() / 2].clamp(0, 10_000_000) as u32;
                    send(&link, showing, REPORT, &[report.top, report.came, report.bytes, report.time, report.queue]);
                    queues.clear();
                    since = now;
                }
            }
        }
    }
}
