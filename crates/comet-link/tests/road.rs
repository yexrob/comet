//! Both ends over a road that is long, loses datagrams, and is narrow.

use std::{
    cell::Cell,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use comet_link::{
    Fault,
    identity::{Identity, secret},
    link::{Asked, Door, Link, Pipe},
    screen::{Caster, Heard, Seen, Viewer},
    shards::Part,
    wire::{Area, Button, DeskAsk, DeskDoes, DeskSays, Hello, How, Look, Peer, VERSION, Welcome, Window},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UdpSocket,
    sync::mpsc,
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};

/// How the road is, each way.
#[derive(Clone, Copy)]
struct Road {
    delay: Duration,
    /// Of a thousand.
    lost: u32,
    /// Bits per second towards the phone; longer queues than 300 ms are cut.
    fits: f64,
}

/// So many of the phone's sockets, the first ones first, get nothing through
/// any more, either way: all of them when the way is cut.
type Gone = Arc<AtomicUsize>;
const CUT: usize = usize::MAX;

type Line = mpsc::UnboundedSender<(Instant, Vec<u8>)>;

/// Hands on what it is given when its time has come.
fn line(to: Arc<UdpSocket>, at: SocketAddr) -> Line {
    let (send, mut wait) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    tokio::spawn(async move {
        while let Some((due, what)) = wait.recv().await {
            sleep_until(due).await;
            let _ = to.send_to(&what, at).await;
        }
    });
    send
}

/// Stands between the two. Returns the port the phone is to use.
async fn stand_between(computer: u16, road: Road, gone: Gone) -> u16 {
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let port = near.local_addr().unwrap().port();
    let dice = Arc::new(AtomicU32::new(7));
    let falls = move || {
        // The same losses each time.
        let n = dice.try_update(Ordering::Relaxed, Ordering::Relaxed, |x| Some(x.wrapping_mul(1_103_515_245).wrapping_add(12_345))).unwrap();
        (n >> 16) % 1000 < road.lost
    };
    let there: SocketAddr = ([127, 0, 0, 1], computer).into();
    tokio::spawn(async move {
        // Each of its sockets is another address to the computer, as it is
        // behind a router.
        let mut phones: Vec<(SocketAddr, Line)> = Vec::new();
        let mut buf = vec![0; 2048];
        while let Ok((n, from)) = near.recv_from(&mut buf).await {
            let index = phones.iter().position(|(at, _)| *at == from).unwrap_or(phones.len());
            if index == phones.len() {
                let far = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                phones.push((from, line(far.clone(), there)));
                let (down, falls, gone) = (line(near.clone(), from), falls.clone(), gone.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0; 2048];
                    let mut free = Instant::now();
                    while let Ok(n) = far.recv(&mut buf).await {
                        let now = Instant::now();
                        free = free.max(now);
                        if index < gone.load(Ordering::Relaxed) || falls() || free - now > Duration::from_millis(300) {
                            continue;
                        }
                        free += Duration::from_secs_f64(n as f64 * 8.0 / road.fits);
                        let _ = down.send((free + road.delay, buf[..n].to_vec()));
                    }
                });
            }
            if index >= gone.load(Ordering::Relaxed) && !falls() {
                let _ = phones[index].1.send((Instant::now() + road.delay, buf[..n].to_vec()));
            }
        }
    });
    port
}

fn welcome(refused: Option<&str>) -> Welcome {
    Welcome { version: VERSION, name: "Mac".into(), user: "me".into(), addresses: vec![], host: None, refused: refused.map(Into::into) }
}

fn hello(secret: Option<String>) -> Hello {
    Hello { version: VERSION, device: "phone".into(), secret }
}

fn peer(door_key: &str, port: u16) -> Peer {
    Peer { key: door_key.into(), addresses: vec!["127.0.0.1".parse().unwrap()], host: None, port }
}

async fn pair(road: Road) -> (Link, Link) {
    let (computer, phone, _) = pair_with(road).await;
    (computer, phone)
}

async fn pair_with(road: Road) -> (Link, Link, Gone) {
    let (computer, phone) = (Identity::new(), Identity::new());
    let door = Door::open(computer.clone(), 0).unwrap();
    let gone = Gone::default();
    let port = stand_between(door.port(), road, gone.clone()).await;
    let at = peer(&computer.name(), port);
    let known = phone.name();
    let guest = tokio::spawn(async move {
        let link = door.next().await.unwrap().greet(|key, _| welcome((key != known).then_some("who?"))).await.unwrap().0;
        // The door stays open for as long as the connection is used.
        std::mem::forget(door);
        link
    });
    let (mine, _) = Link::connect(&at, &phone, &hello(None)).await.unwrap();
    (guest.await.unwrap(), mine, gone)
}

/// A computer whose shell says back all it hears.
fn echo(computer: Link) {
    tokio::spawn(async move {
        while let Ok(Asked::Shell(pipe)) = computer.asked().await {
            let (mut from, mut to) = tokio::io::split(pipe);
            tokio::spawn(async move { tokio::io::copy(&mut from, &mut to).await });
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_one_with_the_secret_gets_in_and_only_to_the_right_computer() {
    let (computer, phone) = (Identity::new(), Identity::new());
    let door = Door::open(computer.clone(), 0).unwrap();
    let port = door.port();
    let word = secret();
    let told = word.clone();
    tokio::spawn(async move {
        let mut inside = Vec::new();
        while let Some(guest) = door.next().await {
            let fine = |h: &Hello| h.secret.as_deref() == Some(&told[..]);
            inside.extend(guest.greet(|_, hello| welcome((!fine(hello)).then_some("the code is old"))).await);
        }
    });
    let at = peer(&computer.name(), port);
    let saved = Identity::load(&phone.save()).unwrap();
    assert_eq!(saved.name(), phone.name());
    let refused = Link::connect(&at, &phone, &hello(Some("wrong".into()))).await.err();
    assert_eq!(refused, Some(Fault::Refused("the code is old".into())));
    assert!(Link::connect(&at, &saved, &hello(Some(word.clone()))).await.is_ok());
    // Another computer at the same address never hears the secret.
    let other = peer(&Identity::new().name(), port);
    assert!(matches!(Link::connect(&other, &phone, &hello(Some(word))).await.err(), Some(Fault::Unreachable(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_outlives_a_change_of_networks() {
    let road = Road { delay: Duration::from_millis(10), lost: 0, fits: 50e6 };
    let (computer, phone) = pair(road).await;
    echo(computer);
    let mut pipe = phone.shell().await.unwrap();
    for _ in 0..3 {
        pipe.write_all(b"ls\n").await.unwrap();
        let mut back = [0; 3];
        timeout(Duration::from_secs(5), pipe.read_exact(&mut back)).await.unwrap().unwrap();
        assert_eq!(&back, b"ls\n");
        phone.rebind().unwrap();
    }
}

/// Says something while the road is gone for a moment, and gives how long
/// the answer took.
async fn say_into_a_hole(pipe: &mut Pipe, gone: &Gone) -> Duration {
    sleep(Duration::from_millis(100)).await;
    gone.store(CUT, Ordering::Relaxed);
    let said = Instant::now();
    pipe.write_all(b"x").await.unwrap();
    sleep(Duration::from_millis(4)).await;
    gone.store(0, Ordering::Relaxed);
    let answer = timeout(Duration::from_secs(20), pipe.read_u8()).await.unwrap().unwrap();
    assert_eq!(answer, b'x');
    said.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_is_lost_does_not_wait_for_the_road() {
    let road = Road { delay: Duration::from_millis(200), lost: 0, fits: 50e6 };
    let (computer, phone, gone) = pair_with(road).await;
    echo(computer);
    let mut pipe = phone.shell().await.unwrap();
    for _ in 0..3 {
        pipe.write_all(b"ls").await.unwrap();
        pipe.read_exact(&mut [0; 2]).await.unwrap();
    }
    let mut took = Duration::MAX;
    for _ in 0..3 {
        took = took.min(say_into_a_hole(&mut pipe, &gone).await);
    }
    // There and back is 400 ms. A stream alone knows of a loss after so long
    // at the earliest, and is at 800 then.
    assert!(took < Duration::from_millis(600), "{took:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_road_changes_nothing_of_what_is_said() {
    let (computer, phone) = pair(Road { delay: Duration::from_millis(5), lost: 100, fits: 50e6 }).await;
    echo(computer);
    let (mut from, mut to) = tokio::io::split(phone.shell().await.unwrap());
    // Single keys, lines, and more at once than one datagram takes.
    let sizes: Vec<usize> = (0..120).map(|i| [1, 2, 60, 700, 1_100, 5_000][i % 6]).collect();
    let all: Vec<u8> = (0..sizes.iter().sum::<usize>()).map(|i| (i * 7 + i / 251) as u8).collect();
    let said = all.clone();
    tokio::spawn(async move {
        let mut at = 0;
        for (i, size) in sizes.into_iter().enumerate() {
            to.write_all(&said[at..at + size]).await.unwrap();
            at += size;
            sleep(Duration::from_millis([0, 1, 12, 30][i % 4])).await;
        }
        to.shutdown().await.unwrap();
    });
    let mut back = Vec::new();
    timeout(Duration::from_secs(60), from.read_to_end(&mut back)).await.expect("it goes on").unwrap();
    assert!(back == all, "{} of {} bytes, the first {} are right", back.len(), all.len(), back.iter().zip(&all).take_while(|(a, b)| a == b).count());
}

struct Went {
    shown: u32,
    /// Between the screen and the phone having all of a picture, in ms.
    median: f64,
    late: f64,
    longest_wait: f64,
    rate: u32,
}

fn ask() -> DeskAsk {
    DeskAsk { longest: 2560, fps: 60, ..DeskAsk::default() }
}

/// Shows a screen that changes all the time, as an encoder would at the rate
/// it is told, and measures what arrives.
async fn show(road: Road, seconds: u64) -> Went {
    let (computer, phone) = pair(road).await;
    let start = Instant::now();
    let zero = Arc::new(AtomicU64::new(0));
    let (told, end) = (zero.clone(), start + Duration::from_secs(seconds));
    let host = tokio::spawn(async move {
        let Asked::Desk(ask, pipe) = computer.asked().await.unwrap() else { panic!("not the screen") };
        assert_eq!(ask.fps, 60);
        let (caster, mut heard) = Caster::new(computer, pipe, &ask);
        told.store((Instant::now() - start).as_micros() as u64 - u64::from(caster.clock()), Ordering::Relaxed);
        caster.say(DeskSays::Pointer { x: 1.0, y: 2.0 });
        let (mut rate, mut has, mut fresh, mut hand) = (caster.bits(), None, true, Vec::new());
        let mut tick = tokio::time::interval(Duration::from_micros(16_667));
        while Instant::now() < end {
            tick.tick().await;
            while let Ok(news) = heard.try_recv() {
                match news {
                    Heard::Rate(bits) => rate = bits,
                    Heard::Has(id) => has = Some(id),
                    Heard::Fresh => fresh = true,
                    other => hand.push(other),
                }
            }
            if !caster.is_free() {
                continue;
            }
            let size = (rate / 8 / 60) as usize * if fresh && has.is_none() { 4 } else { 1 };
            let key = fresh && has.is_none();
            caster.show(Bytes::from(vec![7; size.max(20)]), key, fresh && !key, caster.clock(), None, false);
            fresh = false;
        }
        (caster.health(), hand)
    });
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    viewer.act(DeskDoes::Press { x: 3.0, y: 4.0, button: Button::Left, down: true, clicks: 1 });
    viewer.point(5.0, 6.0);
    let (mut took, mut waits, mut last, mut said) = (Vec::new(), 0.0_f64, None::<Instant>, false);
    while let Ok(Some(seen)) = tokio::time::timeout_at(end, sees.recv()).await {
        match seen {
            Seen::Picture(picture) => {
                viewer.has(picture.id);
                let now = Instant::now();
                // The first second finds the rate.
                if now - start > Duration::from_secs(3) {
                    took.push(((now - start).as_micros() as f64 - (zero.load(Ordering::Relaxed) + u64::from(picture.at)) as f64) / 1000.0);
                    waits = waits.max(last.map_or(0.0, |l| (now - l).as_secs_f64() * 1000.0));
                }
                last = Some(now);
            }
            Seen::Says(what) => said |= what == DeskSays::Pointer { x: 1.0, y: 2.0 },
            Seen::Health(_) | Seen::Quiet(_) => {}
        }
    }
    let (health, hand) = host.await.unwrap();
    assert!(said);
    assert!(hand.contains(&Heard::Pointer { x: 5.0, y: 6.0 }) || road.lost > 0);
    assert!(hand.iter().any(|h| matches!(h, Heard::Does(DeskDoes::Press { .. }))));
    took.sort_by(f64::total_cmp);
    sleep(Duration::from_millis(1)).await;
    let went = Went {
        shown: took.len() as u32,
        median: took[took.len() / 2],
        late: took[took.len() * 95 / 100],
        longest_wait: waits,
        rate: health.rate,
    };
    println!(
        "delay {:?} lost {}‰ fits {:.0} Mbps: {} pictures, median {:.0} ms, 95% {:.0} ms, longest wait {:.0} ms, rate {:.1} Mbps, loss {:.3}",
        road.delay, road.lost, road.fits / 1e6, went.shown, went.median, went.late, went.longest_wait, f64::from(went.rate) / 1e6, health.loss
    );
    went
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_road_adds_next_to_nothing() {
    let went = show(Road { delay: Duration::from_millis(3), lost: 0, fits: 100e6 }, 8).await;
    assert!(went.shown > 270, "{}", went.shown);
    assert!(went.median < 20.0 && went.late < 40.0, "{} {}", went.median, went.late);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_road_that_loses_some_still_moves() {
    let went = show(Road { delay: Duration::from_millis(40), lost: 30, fits: 20e6 }, 10).await;
    assert!(went.shown > 300, "{}", went.shown);
    assert!(went.median < 85.0 && went.late < 200.0, "{} {}", went.median, went.late);
    assert!(went.longest_wait < 450.0, "{}", went.longest_wait);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_narrow_road_gets_no_long_queue() {
    let went = show(Road { delay: Duration::from_millis(30), lost: 5, fits: 3e6 }, 10).await;
    assert!(went.median < 95.0 && went.late < 220.0, "{} {}", went.median, went.late);
    assert!((1_200_000..4_000_000).contains(&went.rate), "{}", went.rate);
}

enum Event {
    /// A showing, and the rate that it begins with.
    Starts(u32),
    Heard(Heard),
}

/// A computer whose screen changes all the time, and which does what it is
/// told.
fn screen(computer: Link) -> mpsc::UnboundedReceiver<Event> {
    let (tell, told) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok(Asked::Desk(ask, pipe)) = computer.asked().await {
            let (caster, mut heard) = Caster::new(computer.clone(), pipe, &ask);
            let (mut rate, mut has, mut fresh) = (caster.bits(), false, true);
            let _ = tell.send(Event::Starts(rate));
            let mut tick = tokio::time::interval(Duration::from_micros(16_667));
            loop {
                tokio::select! {
                    news = heard.recv() => match news {
                        None => break,
                        Some(Heard::Rate(bits)) => rate = bits,
                        Some(Heard::Has(_)) => has = true,
                        Some(Heard::Fresh) => fresh = true,
                        Some(news) => {
                            if let Heard::Does(DeskDoes::Tap { tap, .. }) = news {
                                caster.say(DeskSays::Did { tap, how: How::Done });
                            }
                            let _ = tell.send(Event::Heard(news));
                        }
                    },
                    _ = tick.tick() => if caster.is_free() {
                        let picture = Bytes::from(vec![7; (rate / 8 / 60) as usize]);
                        caster.show(picture, !has, has && fresh, caster.clock(), None, false);
                        fresh = false;
                    }
                }
            }
        }
    });
    told
}

/// Waits for what `is` is looking for, and gives how long that took.
async fn until(sees: &mut mpsc::UnboundedReceiver<Seen>, viewer: &Viewer, mut is: impl FnMut(&Seen) -> bool) -> Duration {
    let start = Instant::now();
    loop {
        let seen = timeout_at(start + Duration::from_secs(20), sees.recv()).await.expect("it comes").expect("the way is there");
        if let Seen::Picture(picture) = &seen {
            viewer.has(picture.id);
        }
        if is(&seen) {
            return start.elapsed();
        }
    }
}

fn is_picture(seen: &Seen) -> bool {
    matches!(seen, Seen::Picture(_))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_is_told_soon_and_over_soon() {
    let (computer, phone, gone) = pair_with(Road { delay: Duration::from_millis(20), lost: 0, fits: 20e6 }).await;
    let mut does = screen(computer);
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    for _ in 0..60 {
        until(&mut sees, &viewer, is_picture).await;
    }
    gone.store(CUT, Ordering::Relaxed);
    let took = until(&mut sees, &viewer, |seen| *seen == Seen::Quiet(true)).await;
    assert!((900..2_500).contains(&took.as_millis()), "told after {took:?}");
    // It is meant for what the screen shows now.
    viewer.tap(1, (10.0, 20.0), Button::Left, 1, None);
    sleep(Duration::from_secs(3)).await;
    gone.store(0, Ordering::Relaxed);
    // What became of it may be known before there is a picture, or after.
    let how = Cell::new(None);
    let heard = |seen: &Seen| {
        if let Seen::Says(DeskSays::Did { tap: 1, how: became }) = seen {
            how.set(Some(*became));
        }
        how.get().is_some()
    };
    let took = until(&mut sees, &viewer, |seen| {
        heard(seen);
        *seen == Seen::Quiet(false)
    })
    .await;
    let took = took
        + until(&mut sees, &viewer, |seen| {
            heard(seen);
            is_picture(seen)
        })
        .await;
    assert!(took < Duration::from_millis(1_500), "back after {took:?}");
    if how.get().is_none() {
        until(&mut sees, &viewer, heard).await;
    }
    assert_eq!(how.get(), Some(How::Late));
    viewer.tap(2, (30.0, 40.0), Button::Left, 1, None);
    until(&mut sees, &viewer, |seen| *seen == Seen::Says(DeskSays::Did { tap: 2, how: How::Done })).await;
    let mut taps = Vec::new();
    while let Ok(event) = does.try_recv() {
        if let Event::Heard(Heard::Does(DeskDoes::Tap { tap, .. })) = event {
            taps.push(tap);
        }
    }
    assert_eq!(taps, [2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_network_goes_on_by_itself() {
    let (computer, phone, gone) = pair_with(Road { delay: Duration::from_millis(20), lost: 0, fits: 20e6 }).await;
    let _does = screen(computer);
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    for _ in 0..60 {
        until(&mut sees, &viewer, is_picture).await;
    }
    // The address it had is of no use any more, and never will be.
    gone.store(1, Ordering::Relaxed);
    let took = until(&mut sees, &viewer, |seen| *seen == Seen::Quiet(false)).await;
    let took = took + until(&mut sees, &viewer, is_picture).await;
    assert!(took < Duration::from_millis(3_500), "{took:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_that_nothing_follows_is_missed() {
    let (computer, phone, gone) = pair_with(Road { delay: Duration::from_millis(100), lost: 0, fits: 50e6 }).await;
    let host = tokio::spawn(async move {
        let Asked::Desk(ask, pipe) = computer.asked().await.unwrap() else { panic!("not the screen") };
        let (caster, mut heard) = Caster::new(computer, pipe, &ask);
        caster.show(Bytes::from(vec![1; 5_000]), true, false, caster.clock(), None, false);
        while !matches!(heard.recv().await, Some(Heard::Has(0))) {}
        // One letter, and then a whole page. After each the screen stands
        // still, and all of it is lost.
        for (id, size) in [(1, 300), (2, 60_000)] {
            sleep(Duration::from_millis(300)).await;
            gone.store(CUT, Ordering::Relaxed);
            caster.show(Bytes::from(vec![2; size]), false, false, caster.clock(), None, false);
            sleep(Duration::from_millis(5)).await;
            gone.store(0, Ordering::Relaxed);
            loop {
                match heard.recv().await {
                    Some(Heard::Has(has)) if has == id => break,
                    Some(Heard::Fresh) => panic!("{id} was given up"),
                    None => return,
                    _ => {}
                }
            }
        }
    });
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    for id in 0..3 {
        until(&mut sees, &viewer, |seen| matches!(seen, Seen::Picture(picture) if picture.id == id)).await;
    }
    timeout(Duration::from_secs(5), host).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn scrolling_adds_up_whatever_is_lost() {
    for lost in [0, 300] {
        let (computer, phone, gone) = pair_with(Road { delay: Duration::from_millis(10), lost, fits: 20e6 }).await;
        let mut does = screen(computer);
        let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
        until(&mut sees, &viewer, is_picture).await;
        for round in 1..=3 {
            for step in 0..40 {
                viewer.scroll((50.0, 60.0), 0.25, -f64::from(step));
                sleep(Duration::from_millis(3)).await;
            }
            // Lost the first time. What is scrolled next is there before it.
            gone.store(CUT, Ordering::Relaxed);
            viewer.tap(round, (50.0, 60.0), Button::Left, 1, None);
            sleep(Duration::from_millis(4)).await;
            gone.store(0, Ordering::Relaxed);
        }
        let (mut all, mut taps, mut steps) = ((0.0, 0.0), 0, 0);
        while taps < 3 {
            match timeout(Duration::from_secs(20), does.recv()).await.unwrap().unwrap() {
                Event::Heard(Heard::Does(DeskDoes::Scroll { dx, dy, .. })) => {
                    all = (all.0 + dx, all.1 + dy);
                    steps += 1;
                }
                Event::Heard(Heard::Does(DeskDoes::Tap { tap, .. })) => {
                    taps += 1;
                    assert_eq!(tap, taps);
                    // All until then is done, and nothing of what comes later.
                    assert_eq!(all, (f64::from(tap) * 10.0, f64::from(tap) * -780.0));
                }
                _ => {}
            }
        }
        // It moves all the time, and not only when it is over.
        assert!(steps > 30, "{steps} of 120, {lost} lost");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_showing_knows_the_road_and_nothing_else() {
    let (computer, phone) = pair(Road { delay: Duration::from_millis(30), lost: 0, fits: 3e6 }).await;
    let mut does = screen(computer);
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        until(&mut sees, &viewer, is_picture).await;
    }
    viewer.point(1.0, 1.0);
    drop(viewer);
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    until(&mut sees, &viewer, is_picture).await;
    viewer.point(2.0, 2.0);
    let (mut starts, mut last) = (Vec::new(), Vec::new());
    while last.last() != Some(&2.0) {
        match timeout(Duration::from_secs(20), does.recv()).await.unwrap().unwrap() {
            Event::Starts(rate) => {
                starts.push(rate);
                last.clear();
            }
            Event::Heard(Heard::Pointer { x, .. }) => last.push(x),
            Event::Heard(_) => {}
        }
    }
    assert_eq!(last, [2.0]);
    assert!(starts.len() == 2 && starts[0] > 7_000_000 && starts[1] < 5_000_000, "{starts:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_is_chosen_and_its_pictures_say_what_they_show() {
    let (computer, phone) = pair(Road { delay: Duration::from_millis(10), lost: 50, fits: 20e6 }).await;
    let place = Area { x: 100.0, y: 60.0, wide: 500.0, high: 851.0 };
    let window = Window { id: 7, app: "/A.app".into(), name: "A".into(), title: "One".into(), place };
    let part = Part { x: -20.0, y: 0.0, wide: 520.0, high: 851.0, dots: 2.0 };
    let (there, small) = (window.clone(), vec![9; 40_000]);
    let (look, picture) = (Look::Window { id: 7, room: Some((500.0, 851.0)) }, small.clone());
    let host = tokio::spawn(async move {
        let Asked::Desk(ask, pipe) = computer.asked().await.unwrap() else { panic!("not the screen") };
        assert_eq!(ask.look, Look::Choose);
        let (caster, mut heard) = Caster::new(computer, pipe, &ask);
        assert!(caster.chooses());
        caster.say(DeskSays::Windows(vec![there.clone()]));
        while let Some(event) = heard.recv().await {
            match event {
                Heard::Does(DeskDoes::Thumb { window, .. }) => caster.say(DeskSays::Thumb { window, picture: picture.clone() }),
                Heard::Does(DeskDoes::Look { n, look: to }) => {
                    assert_eq!((n, to), (1, look));
                    caster.show(Bytes::from(vec![7; 5_000]), true, false, caster.clock(), Some(part), false);
                }
                Heard::Has(_) => return,
                _ => {}
            }
        }
    });
    let (viewer, mut sees) = Viewer::open(&phone, &DeskAsk { look: Look::Choose, ..ask() }).await.unwrap();
    until(&mut sees, &viewer, |seen| *seen == Seen::Says(DeskSays::Windows(vec![window.clone()]))).await;
    viewer.act(DeskDoes::Thumb { window: Some(7), wide: 400, high: 300 });
    let thumb = DeskSays::Thumb { window: Some(7), picture: small };
    until(&mut sees, &viewer, |seen| *seen == Seen::Says(thumb.clone())).await;
    viewer.act(DeskDoes::Look { n: 1, look });
    until(&mut sees, &viewer, |seen| matches!(seen, Seen::Picture(picture) if picture.part == Some(part) && picture.data.len() == 5_000)).await;
    timeout(Duration::from_secs(5), host).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_phone_is_not_told_of_windows() {
    let (mut computer, phone) = pair(Road { delay: Duration::from_millis(5), lost: 0, fits: 20e6 }).await;
    computer.speaks = 2;
    tokio::spawn(async move {
        let Asked::Desk(ask, pipe) = computer.asked().await.unwrap() else { panic!("not the screen") };
        let (caster, mut heard) = Caster::new(computer, pipe, &ask);
        caster.say(DeskSays::Windows(Vec::new()));
        caster.say(DeskSays::Locked(caster.chooses()));
        caster.say(DeskSays::Pointer { x: 1.0, y: 2.0 });
        while heard.recv().await.is_some() {}
    });
    let (viewer, mut sees) = Viewer::open(&phone, &ask()).await.unwrap();
    let mut said = Vec::new();
    until(&mut sees, &viewer, |seen| {
        let Seen::Says(what) = seen else { return false };
        said.push(what.clone());
        matches!(what, DeskSays::Pointer { .. })
    })
    .await;
    assert_eq!(said, [DeskSays::Pointer { x: 1.0, y: 2.0 }]);
}
