//! A made-up screen, all the way to decoded pictures.
#![cfg(target_os = "macos")]

use std::{
    ptr::NonNull,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use comet_host::{
    desk::{Eyes, Hands, Looking, Meter, Pasteboard, Take, View, show},
    keeper::{Desk, Keeper},
};
use comet_link::{
    identity::Identity,
    link::Link,
    screen::{Seen, Viewer},
    wire::{Button, DeskAsk, DeskDoes, DeskSays, Hello, VERSION, Why},
};
use comet_video::{Decoder, Image};
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use tokio::{sync::Notify, time::timeout};

const SIZE: (u32, u32) = (640, 400);

fn grey(level: u8) -> Image {
    filled(SIZE, |_| level)
}

/// `light` is the brightness of each point.
fn filled(size: (u32, u32), light: impl Fn(usize) -> u8) -> Image {
    let mut made = std::ptr::null_mut();
    // SAFETY: new, and locked while it is written.
    unsafe {
        let format = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
        assert_eq!(CVPixelBufferCreate(None, size.0 as usize, size.1 as usize, format, None, NonNull::from(&mut made)), 0);
        let image = CFRetained::from_raw(NonNull::new(made).unwrap());
        CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags(0));
        for plane in 0..2 {
            let size = CVPixelBufferGetBytesPerRowOfPlane(&image, plane) * size.1 as usize / (plane + 1);
            let to = std::slice::from_raw_parts_mut(CVPixelBufferGetBaseAddressOfPlane(&image, plane).cast::<u8>(), size);
            to.iter_mut().enumerate().for_each(|(n, p)| *p = if plane == 0 { light(n) } else { 128 });
        }
        CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags(0));
        Image(image)
    }
}

fn level(image: &Image) -> u8 {
    // SAFETY: locked for reading while it is read.
    unsafe {
        CVPixelBufferLockBaseAddress(&image.0, CVPixelBufferLockFlags::ReadOnly);
        let y = *CVPixelBufferGetBaseAddressOfPlane(&image.0, 0).cast::<u8>().add(1000);
        CVPixelBufferUnlockBaseAddress(&image.0, CVPixelBufferLockFlags::ReadOnly);
        y
    }
}

/// Gets brighter thirty times, and then stays as it is.
struct Dawn;
struct Stop(Arc<AtomicBool>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Eyes for Dawn {
    fn look(&self, ask: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
        let display = ask.display.unwrap_or(1);
        let over = Arc::new(AtomicBool::new(false));
        let ends = over.clone();
        std::thread::spawn(move || {
            for n in 0..30_u8 {
                if ends.load(Ordering::Relaxed) {
                    return;
                }
                take(grey(20 + n * 5 + display as u8 * 20));
                std::thread::sleep(Duration::from_millis(16));
            }
        });
        Box::pin(async move { Ok(View { size: SIZE, points: (320.0, 200.0), display, displays: vec![], held: Box::new(Stop(over)) }) })
    }

    fn shape(&self, _: u32) -> u64 {
        0
    }
}

struct Notes(Arc<Mutex<Vec<String>>>);
impl Hands for Notes {
    fn show(&mut self, display: u32) {
        self.0.lock().unwrap().push(format!("show {display}"));
    }
    fn point(&mut self, x: f64, y: f64) {
        self.0.lock().unwrap().push(format!("point {x} {y}"));
    }
    fn does(&mut self, what: &DeskDoes) {
        self.0.lock().unwrap().push(format!("{what:?}"));
    }
    fn let_go(&mut self) {
        self.0.lock().unwrap().push("let go".into());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screen_is_seen_and_touched() {
    let notes = Arc::new(Mutex::new(Vec::new()));
    let meter = Arc::new(Meter::default());
    let desk: Desk = {
        let (notes, meter) = (notes.clone(), meter.clone());
        Arc::new(move |link, ask, pipe| {
            Box::pin(show(link, ask, pipe, Arc::new(Dawn), Box::new(Notes(notes.clone())), Arc::new(Pasteboard::default()), meter.clone()))
        })
    };
    let folder = std::env::temp_dir().join(format!("comet-host-desk-{}", std::process::id()));
    let keeper = Keeper::open(&folder.join("host.json"), "Study", Some(desk)).unwrap();
    let invite = keeper.invite();
    let hello = Hello { version: VERSION, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = Link::connect(&invite.peer, &Identity::new(), &hello).await.unwrap();
    let (viewer, mut sees) = Viewer::open(&road, &DeskAsk { longest: 2560, fps: 60, display: None }).await.unwrap();
    let (out, mut decoded) = tokio::sync::mpsc::unbounded_channel();
    let mut decoder = Decoder::new(move |id, image| drop(out.send((id, image))));
    viewer.point(3.0, 4.0);
    viewer.act(DeskDoes::Press { x: 3.0, y: 4.0, button: Button::Left, down: true, clicks: 1 });

    let mut size = None;
    // The brightness each of the two displays ends with.
    for last in [20 + 29 * 5 + 20, 20 + 29 * 5 + 40] {
        let mut now = 0;
        let seeing = async {
            while u32::abs_diff(now, last) > 3 {
                tokio::select! {
                    Some(seen) = sees.recv() => match seen {
                        Seen::Picture(picture) => decoder.decode(&picture.data, picture.id).unwrap(),
                        Seen::Says(DeskSays::Screen { width, height, wide, .. }) => size = Some((width, height, wide)),
                        Seen::Says(_) => {}
                    },
                    Some((id, image)) = decoded.recv() => {
                        now = u32::from(level(&image.expect("it decodes")));
                        viewer.has(id);
                    }
                }
            }
        };
        timeout(Duration::from_secs(8), seeing).await.unwrap_or_else(|_| panic!("the last one arrives"));
        viewer.act(DeskDoes::Show { display: 2 });
    }
    assert_eq!(size, Some((640, 400, 320.0)));
    assert_eq!(keeper.state().borrow().watching.as_ref(), Some(&keeper.state().borrow().phones[0].key));
    // The page is left, the connection stays: nobody sees the screen.
    drop(viewer);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(keeper.state().borrow().watching, None);
    assert_eq!(keeper.state().borrow().here.len(), 1);
    assert_eq!(notes.lock().unwrap().last().unwrap(), "let go");
    // Ended by who sits there: told, and over.
    let (_viewer, mut sees) = Viewer::open(&road, &DeskAsk { longest: 2560, fps: 60, display: None }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(keeper.state().borrow().watching.is_some());
    meter.end();
    let told = timeout(Duration::from_secs(3), async {
        let mut told = false;
        while let Some(seen) = sees.recv().await {
            told |= seen == Seen::Says(DeskSays::Stopped(Why::Ended));
        }
        told
    });
    assert!(told.await.expect("it ends"));
    assert_eq!(keeper.state().borrow().watching, None);
    assert!(!road.is_closed());
    road.close();
    let notes = notes.lock().unwrap();
    for wanted in ["show 1", "show 2", "point 3 4"] {
        assert!(notes.iter().any(|n| n == wanted), "{wanted}: {notes:?}");
    }
    assert!(notes.iter().any(|n| n.starts_with("Press")));
    assert_eq!(notes.last().unwrap(), "let go");
}

/// A large screen full of what cannot be made small, that then stands still:
/// the encoder leaves pictures out, and nothing new comes to make up for it.
struct Storm;
const LARGE: (u32, u32) = (2560, 1440);

impl Eyes for Storm {
    fn look(&self, _: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
        std::thread::spawn(move || {
            // As a page full of text that scrolls: blocks of eight points.
            let pages: Vec<_> = (0..6_usize)
                .map(|turn| {
                    filled(LARGE, |n| {
                        let (x, y) = (n % LARGE.0 as usize / 8, n / LARGE.0 as usize / 8);
                        ((x * 7 + (y + turn * 5) * 131 + turn).wrapping_mul(2_654_435_761) >> 11) as u8
                    })
                })
                .collect();
            for turn in 0..60 {
                take(Image(pages[turn % 6].0.clone()));
                std::thread::sleep(Duration::from_millis(16));
            }
            std::thread::sleep(Duration::from_millis(500));
            take(filled(LARGE, |_| 200));
        });
        Box::pin(async move { Ok(View { size: LARGE, points: (1280.0, 720.0), display: 1, displays: vec![], held: Box::new(()) }) })
    }

    fn shape(&self, _: u32) -> u64 {
        0
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screen_goes_on_after_pictures_were_left_out() {
    let desk: Desk = Arc::new(move |link, ask, pipe| {
        let notes = Box::new(Notes(Arc::default()));
        Box::pin(show(link, ask, pipe, Arc::new(Storm), notes, Arc::new(Pasteboard::default()), Arc::default()))
    });
    let folder = std::env::temp_dir().join(format!("comet-host-storm-{}", std::process::id()));
    let keeper = Keeper::open(&folder.join("host.json"), "Study", Some(desk)).unwrap();
    let invite = keeper.invite();
    let hello = Hello { version: VERSION, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = Link::connect(&invite.peer, &Identity::new(), &hello).await.unwrap();
    let (viewer, mut sees) = Viewer::open(&road, &DeskAsk { longest: 2560, fps: 60, display: None }).await.unwrap();
    let (out, mut decoded) = tokio::sync::mpsc::unbounded_channel();
    let mut decoder = Decoder::new(move |id, image| drop(out.send((id, image))));
    let mut now = 0;
    let seeing = async {
        while u8::abs_diff(now, 200) > 3 {
            tokio::select! {
                Some(seen) = sees.recv() => if let Seen::Picture(picture) = seen
                    && decoder.decode(&picture.data, picture.id).is_err() {
                    viewer.lost();
                },
                Some((id, image)) = decoded.recv() => match image {
                    Some(image) => {
                        now = level(&image);
                        viewer.has(id);
                    }
                    None => viewer.lost(),
                }
            }
        }
    };
    let seen = timeout(Duration::from_secs(8), seeing).await;
    let _ = std::fs::remove_dir_all(folder);
    assert!(seen.is_ok(), "it stands still at {now}");
}
