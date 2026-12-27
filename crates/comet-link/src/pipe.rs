//! A stream of bytes both ways that a lost packet holds up only shortly.
//!
//! A stream finds out about a loss by what comes after it. After a key or a
//! tap nothing does, and it takes a round trip and more. So what was written
//! last is said again in datagrams, a few milliseconds later, and whichever
//! is there first counts.

use std::{
    collections::{HashMap, VecDeque},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker, ready},
    time::{Duration, Instant},
};

use bytes::{Buf, BufMut, Bytes, BytesMut};
use quinn::{Connection, RecvStream, SendStream, VarInt};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::{Notify, mpsc},
    task::AbortHandle,
    time::sleep_until,
};

/// The kind of these datagrams; those of a screen have others.
const COPY: u8 = 10;
const HEAD: usize = 17;
/// How long after the last time it is said again. Losses come in runs.
const WAITS: [Duration; 3] = [Duration::from_millis(8), Duration::from_millis(16), Duration::from_millis(36)];
/// Of more than this only the end is said again. It fits into a datagram.
const MOST: usize = 1_000;
/// With so many bytes since the last time there is always something that
/// comes after a loss and tells of it.
const MUCH: u64 = 4_000;
/// With so many bytes still waiting here a copy would only wait with them.
const BUSY: usize = 8_000;
/// How much a pipe takes ahead of what the way carries. What is written waits
/// behind all that was taken before, also the echo of a key behind a file.
const AHEAD: u64 = 64 << 10;
/// How often that is measured.
const LOOKS: Duration = Duration::from_millis(50);
/// What datagrams may wait here at all.
pub(crate) const ROOM: usize = 4 << 20;

/// How many bytes of datagrams wait to go out.
pub(crate) fn waiting(connection: &Connection) -> usize {
    ROOM.saturating_sub(connection.datagram_send_buffer_space())
}

/// The end of what was written.
#[derive(Default)]
struct Tail {
    bytes: VecDeque<u8>,
    /// Where in the stream that ends.
    end: u64,
    /// Where each write began, and how often it was said again.
    writes: VecDeque<(u64, usize)>,
    /// Where the end was the last time.
    said: u64,
}

impl Tail {
    fn wrote(&mut self, bytes: &[u8]) {
        self.writes.push_back((self.end, 0));
        self.end += bytes.len() as u64;
        self.bytes.extend(&bytes[bytes.len().saturating_sub(MOST)..]);
        self.bytes.drain(..self.bytes.len().saturating_sub(MOST));
        let kept = self.end - self.bytes.len() as u64;
        while self.writes.get(1).is_some_and(|(at, _)| *at <= kept) {
            self.writes.pop_front();
        }
    }

    /// What is due to be said again, and where in the stream it is.
    fn again(&mut self) -> Option<(u64, Vec<u8>)> {
        let since = self.end - std::mem::replace(&mut self.said, self.end);
        if since > MUCH {
            return None;
        }
        let kept = self.end - self.bytes.len() as u64;
        let at = self.writes.front()?.0.max(kept);
        self.writes.iter_mut().for_each(|(_, times)| *times += 1);
        self.writes.retain(|(_, times)| *times < WAITS.len());
        Some((at, self.bytes.iter().skip((at - kept) as usize).copied().collect()))
    }
}

/// What copies brought of a stream.
#[derive(Default)]
struct Inbox {
    /// So much of it is known to whoever reads.
    given: u64,
    parts: VecDeque<(u64, Bytes)>,
    waker: Option<Waker>,
}

impl Inbox {
    /// More than this did not come in one piece for a long time.
    const PARTS: usize = 64;

    fn hear(&mut self, at: u64, bytes: Bytes) -> Option<Waker> {
        if at.saturating_add(bytes.len() as u64) <= self.given {
            return None;
        }
        if self.parts.len() == Self::PARTS {
            self.parts.pop_front();
        }
        self.parts.push_back((at, bytes));
        if at <= self.given { self.waker.take() } else { None }
    }

    /// What follows on what is `given`.
    fn next(&mut self, given: u64) -> Option<Bytes> {
        self.given = given;
        let end = |(at, bytes): &(u64, Bytes)| at.saturating_add(bytes.len() as u64);
        self.parts.retain(|part| end(part) > given);
        let (at, bytes) = self.parts.iter().filter(|(at, _)| *at <= given).max_by_key(|part| end(part))?;
        Some(bytes.slice((given - at) as usize..))
    }
}

/// Datagrams of a screen, with when they came.
pub(crate) type Pieces = mpsc::Receiver<(Instant, Bytes)>;

#[derive(Default)]
struct Screen {
    to: Option<mpsc::Sender<(Instant, Bytes)>>,
    /// The first ones overtake the word that there is a screen.
    early: VecDeque<(Instant, Bytes)>,
}

/// Hands out what comes in datagrams. There is one reader for all of a
/// connection's: two would take each other's.
#[derive(Default)]
pub(crate) struct Post {
    pipes: Mutex<HashMap<u64, Arc<Mutex<Inbox>>>>,
    screen: Mutex<Screen>,
}

impl Post {
    /// So many wait for a screen that does not keep up. They are pictures of
    /// a while ago by then.
    const KEPT: usize = 4_096;
    const EARLY: usize = 64;

    /// Reads for as long as the connection lasts.
    pub(crate) async fn sort(self: Arc<Self>, connection: Connection) {
        while let Ok(mut datagram) = connection.read_datagram().await {
            let now = Instant::now();
            if datagram.first() != Some(&COPY) {
                self.screen(now, datagram);
                continue;
            }
            if datagram.len() <= HEAD {
                continue;
            }
            datagram.advance(1);
            let (stream, at) = (datagram.get_u64(), datagram.get_u64());
            let inbox = self.pipes.lock().unwrap().get(&stream).cloned();
            let waker = inbox.and_then(|inbox| inbox.lock().unwrap().hear(at, datagram));
            if let Some(waker) = waker {
                waker.wake();
            }
        }
        self.screen.lock().unwrap().to = None;
    }

    fn screen(&self, now: Instant, datagram: Bytes) {
        let mut screen = self.screen.lock().unwrap();
        let left = match &screen.to {
            Some(to) => match to.try_send((now, datagram)) {
                Err(mpsc::error::TrySendError::Closed(left)) => left,
                _ => return,
            },
            None => (now, datagram),
        };
        screen.to = None;
        if screen.early.len() == Self::EARLY {
            screen.early.pop_front();
        }
        screen.early.push_back(left);
    }

    /// From now on they are for whoever has this.
    pub(crate) fn pieces(&self) -> Pieces {
        let (to, pieces) = mpsc::channel(Self::KEPT);
        let mut screen = self.screen.lock().unwrap();
        for early in screen.early.drain(..) {
            let _ = to.try_send(early);
        }
        screen.to = Some(to);
        pieces
    }
}

/// A stream of bytes both ways.
pub struct Pipe {
    send: SendStream,
    recv: RecvStream,
    /// How much the stream itself brought, and how much is known to whoever
    /// reads: with copies that may be more.
    came: u64,
    given: u64,
    connection: Connection,
    looked: Option<Instant>,
    twice: Option<Twice>,
}

struct Twice {
    post: Arc<Post>,
    stream: u64,
    inbox: Arc<Mutex<Inbox>>,
    tail: Arc<(Mutex<Tail>, Notify)>,
    task: AbortHandle,
}

impl Drop for Twice {
    fn drop(&mut self) {
        self.task.abort();
        self.post.pipes.lock().unwrap().remove(&self.stream);
    }
}

impl Pipe {
    /// `twice` with an end that knows of copies.
    pub(crate) fn new((send, recv): (SendStream, RecvStream), connection: &Connection, twice: Option<&Arc<Post>>) -> Self {
        let twice = twice.map(|post| {
            let stream = VarInt::from(send.id()).into_inner();
            let inbox = Arc::<Mutex<Inbox>>::default();
            post.pipes.lock().unwrap().insert(stream, inbox.clone());
            let tail = Arc::<(Mutex<Tail>, Notify)>::default();
            let task = tokio::spawn(say_again(connection.clone(), stream, tail.clone())).abort_handle();
            Twice { post: post.clone(), stream, inbox, tail, task }
        });
        Self { send, recv, came: 0, given: 0, connection: connection.clone(), looked: None, twice }
    }

    /// Lets the connection take as much as is on its way at once, and as much
    /// again, so that it never runs dry.
    fn measure(&mut self) {
        if self.looked.is_none_or(|at| at.elapsed() > LOOKS) {
            self.looked = Some(Instant::now());
            self.connection.set_send_window((self.connection.stats().path.cwnd * 2).max(AHEAD));
        }
    }
}

async fn say_again(connection: Connection, stream: u64, tail: Arc<(Mutex<Tail>, Notify)>) {
    let (tail, news) = &*tail;
    // How often it was said since the last write, and when it is due again.
    let (mut step, mut due) = (WAITS.len(), Instant::now());
    loop {
        tokio::select! {
            biased;
            () = sleep_until(due.into()), if step < WAITS.len() => {
                step += 1;
                due = Instant::now() + WAITS.get(step).copied().unwrap_or_default();
                if waiting(&connection) > BUSY {
                    continue;
                }
                let Some((at, bytes)) = tail.lock().unwrap().again() else { continue };
                let mut out = BytesMut::with_capacity(HEAD + bytes.len());
                out.put_u8(COPY);
                out.put_u64(stream);
                out.put_u64(at);
                out.put_slice(&bytes);
                let _ = connection.send_datagram(out.freeze());
            }
            () = news.notified() => {
                let soon = Instant::now() + WAITS[0];
                due = if step < WAITS.len() { due.min(soon) } else { soon };
                step = 0;
            }
        }
    }
}

impl AsyncRead for Pipe {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let Self { recv, came, given, twice, .. } = &mut *self;
        if let Some(twice) = twice {
            let mut inbox = twice.inbox.lock().unwrap();
            if let Some(bytes) = inbox.next(*given) {
                let part = &bytes[..bytes.len().min(buf.remaining())];
                buf.put_slice(part);
                *given += part.len() as u64;
                return Poll::Ready(Ok(()));
            }
            inbox.waker = Some(cx.waker().clone());
        }
        // The stream brings again what a copy brought.
        while *came < *given {
            let mut known = [0; 2_048];
            let most = known.len().min((*given - *came) as usize);
            let mut known = ReadBuf::new(&mut known[..most]);
            ready!(AsyncRead::poll_read(Pin::new(&mut *recv), cx, &mut known))?;
            if known.filled().is_empty() {
                return Poll::Ready(Ok(()));
            }
            *came += known.filled().len() as u64;
        }
        let before = buf.filled().len();
        ready!(AsyncRead::poll_read(Pin::new(recv), cx, buf))?;
        let more = (buf.filled().len() - before) as u64;
        *came += more;
        *given += more;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Pipe {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        self.measure();
        let wrote = ready!(AsyncWrite::poll_write(Pin::new(&mut self.send), cx, buf))?;
        if let Some(Twice { tail, .. }) = &self.twice
            && wrote > 0
        {
            tail.0.lock().unwrap().wrote(&buf[..wrote]);
            tail.1.notify_one();
        }
        Poll::Ready(Ok(wrote))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        AsyncWrite::poll_flush(Pin::new(&mut self.send), cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        AsyncWrite::poll_shutdown(Pin::new(&mut self.send), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_last_is_said_again_a_few_times() {
        let mut tail = Tail::default();
        assert_eq!(tail.again(), None);
        tail.wrote(b"a");
        assert_eq!(tail.again(), Some((0, b"a".to_vec())));
        tail.wrote(b"bc");
        // The one before goes with it: it may be the one that is missing.
        assert_eq!(tail.again(), Some((0, b"abc".to_vec())));
        assert_eq!(tail.again(), Some((0, b"abc".to_vec())));
        assert_eq!(tail.again(), Some((1, b"bc".to_vec())));
        assert_eq!(tail.again(), None);
    }

    #[test]
    fn of_much_only_the_end_is_said_again_and_only_when_it_is_over() {
        let mut tail = Tail::default();
        let much: Vec<u8> = (0..10_000).map(|i| i as u8).collect();
        for part in much.chunks(700) {
            tail.wrote(part);
        }
        assert_eq!(tail.again(), None, "it goes on");
        assert_eq!(tail.again(), Some((9_000, much[9_000..].to_vec())));
        tail.wrote(&much);
        tail.wrote(b"$ ");
        assert_eq!(tail.again(), None);
        let (at, bytes) = tail.again().unwrap();
        assert_eq!((at + bytes.len() as u64, bytes.len()), (20_002, 1_000));
        assert!(bytes.ends_with(b"$ "));
    }

    #[test]
    fn copies_fill_what_is_missing() {
        let part = |at: u64, bytes: &'static [u8]| (at, Bytes::from_static(bytes));
        let mut inbox = Inbox::default();
        assert_eq!(inbox.next(0), None);
        for (at, bytes) in [part(4, b"efg"), part(0, b"ab"), part(0, b"abc")] {
            inbox.hear(at, bytes);
        }
        assert_eq!(inbox.next(0).as_deref(), Some(&b"abc"[..]), "the longest");
        assert_eq!(inbox.next(1).as_deref(), Some(&b"bc"[..]));
        assert_eq!(inbox.next(3), None, "d is missing");
        // The stream brought that and a little more.
        assert_eq!(inbox.next(5).as_deref(), Some(&b"fg"[..]));
        assert_eq!(inbox.next(7), None);
        assert!(inbox.parts.is_empty());
        inbox.hear(2, Bytes::from_static(b"cde"));
        assert!(inbox.parts.is_empty(), "it is known");
        // Nonsense is of no use and takes no room.
        for at in 0..1_000 {
            inbox.hear(u64::MAX - at, Bytes::from_static(b"zz"));
        }
        assert_eq!((inbox.next(7), inbox.parts.len()), (None, Inbox::PARTS));
    }
}
