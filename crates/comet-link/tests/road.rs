//! Both ends over a road that is long, loses datagrams, and is narrow.

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use comet_link::{
    Fault,
    identity::{Identity, secret},
    link::{Asked, Door, Link},
    screen::{Caster, Heard, Seen, Viewer},
    wire::{Button, DeskAsk, DeskDoes, DeskSays, Hello, Peer, VERSION, Welcome},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UdpSocket,
    sync::mpsc,
    time::{Instant, sleep, sleep_until, timeout},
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

/// Stands between the two. Returns the port the phone is to use.
async fn stand_between(computer: u16, road: Road) -> u16 {
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let far = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    far.connect(("127.0.0.1", computer)).await.unwrap();
    let port = near.local_addr().unwrap().port();
    let phone = Arc::new(std::sync::Mutex::new(None::<SocketAddr>));
    let dice = Arc::new(AtomicU32::new(7));
    let falls = move |road: Road| {
        // The same losses each time.
        let n = dice.try_update(Ordering::Relaxed, Ordering::Relaxed, |x| Some(x.wrapping_mul(1_103_515_245).wrapping_add(12_345))).unwrap();
        (n >> 16) % 1000 < road.lost
    };
    let line = |to: Arc<UdpSocket>, phone: Option<Arc<std::sync::Mutex<Option<SocketAddr>>>>| {
        let (send, mut wait) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
        tokio::spawn(async move {
            while let Some((at, what)) = wait.recv().await {
                sleep_until(at).await;
                match &phone {
                    None => drop(to.send(&what).await),
                    Some(phone) => {
                        let at = *phone.lock().unwrap();
                        if let Some(at) = at {
                            let _ = to.send_to(&what, at).await;
                        }
                    }
                }
            }
        });
        send
    };
    let (up, down) = (line(far.clone(), None), line(near.clone(), Some(phone.clone())));
    let drops = falls.clone();
    tokio::spawn(async move {
        let mut buf = vec![0; 2048];
        while let Ok((n, from)) = near.recv_from(&mut buf).await {
            *phone.lock().unwrap() = Some(from);
            if !drops(road) {
                let _ = up.send((Instant::now() + road.delay, buf[..n].to_vec()));
            }
        }
    });
    tokio::spawn(async move {
        let mut buf = vec![0; 2048];
        let mut free = Instant::now();
        while let Ok(n) = far.recv(&mut buf).await {
            let now = Instant::now();
            free = free.max(now);
            if falls(road) || free - now > Duration::from_millis(300) {
                continue;
            }
            free += Duration::from_secs_f64(n as f64 * 8.0 / road.fits);
            let _ = down.send((free + road.delay, buf[..n].to_vec()));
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
    let (computer, phone) = (Identity::new(), Identity::new());
    let door = Door::open(computer.clone(), 0).unwrap();
    let port = stand_between(door.port(), road).await;
    let at = peer(&computer.name(), port);
    let known = phone.name();
    let guest = tokio::spawn(async move {
        let link = door.next().await.unwrap().greet(|key, _| welcome((key != known).then_some("who?"))).await.unwrap().0;
        // The door stays open for as long as the connection is used.
        std::mem::forget(door);
        link
    });
    let (mine, _) = Link::connect(&at, &phone, &hello(None)).await.unwrap();
    (guest.await.unwrap(), mine)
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
    tokio::spawn(async move {
        while let Ok(Asked::Shell(pipe)) = computer.asked().await {
            let (mut from, mut to) = tokio::io::split(pipe);
            tokio::spawn(async move { tokio::io::copy(&mut from, &mut to).await });
        }
    });
    let mut pipe = phone.shell().await.unwrap();
    for _ in 0..3 {
        pipe.write_all(b"ls\n").await.unwrap();
        let mut back = [0; 3];
        timeout(Duration::from_secs(5), pipe.read_exact(&mut back)).await.unwrap().unwrap();
        assert_eq!(&back, b"ls\n");
        phone.rebind().unwrap();
    }
}

struct Went {
    shown: u32,
    /// Between the screen and the phone having all of a picture, in ms.
    median: f64,
    late: f64,
    longest_wait: f64,
    rate: u32,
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
        let (caster, mut heard) = Caster::new(computer, pipe);
        told.store((Instant::now() - start).as_micros() as u64 - u64::from(caster.clock()), Ordering::Relaxed);
        caster.say(DeskSays::Pointer { x: 1.0, y: 2.0 });
        let (mut rate, mut has, mut fresh, mut hand) = (8_000_000_u32, None, true, Vec::new());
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
            caster.show(Bytes::from(vec![7; size.max(20)]), key, fresh && !key, caster.clock());
            fresh = false;
        }
        (caster.health(), hand)
    });
    let ask = DeskAsk { longest: 2560, fps: 60, display: None };
    let (viewer, mut sees) = Viewer::open(&phone, &ask).await.unwrap();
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
