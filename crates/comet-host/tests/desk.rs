//! A made-up screen, all the way to decoded pictures.
#![cfg(target_os = "macos")]

use std::{
    ptr::NonNull,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use comet_host::{
    desk::{Answer, Blind, Eyes, Hands, Looking, Meter, News, Pasteboard, Spot, Take, View, What, show},
    keeper::{Desk, Keeper},
};
use comet_link::{
    identity::Identity,
    link::Link,
    screen::{Seen, Viewer},
    shards::Part,
    wire::{App, Area, Button, DeskAsk, DeskDoes, DeskSays, Field, Hello, How, Item, Look, VERSION, Why, Window},
};
use comet_video::{Decoder, Image};
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use tokio::{
    sync::{Notify, mpsc},
    time::timeout,
};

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

fn ask() -> DeskAsk {
    DeskAsk { longest: 2560, fps: 60, ..DeskAsk::default() }
}

/// Gets brighter thirty times, and then stays as it is.
struct Dawn;
struct Stop(Arc<AtomicBool>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn view(display: u32, held: Box<dyn Send>) -> View {
    View { size: SIZE, points: (320.0, 200.0), display, displays: vec![], window: None, news: None, held }
}

impl Eyes for Dawn {
    fn look(&self, _: &str, ask: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
        let display = ask.display.unwrap_or(1);
        let over = Arc::new(AtomicBool::new(false));
        let ends = over.clone();
        std::thread::spawn(move || {
            for n in 0..30_u8 {
                if ends.load(Ordering::Relaxed) {
                    return;
                }
                take(grey(20 + n * 5 + display as u8 * 20), None, 1.0);
                std::thread::sleep(Duration::from_millis(16));
            }
        });
        Box::pin(async move { Ok(view(display, Box::new(Stop(over)))) })
    }

    fn shape(&self, _: u32) -> u64 {
        0
    }

    fn field(&self) -> Field {
        MESSAGE
    }
}

/// What has the keyboard there.
const MESSAGE: Field = Field { id: 4, secret: false, writes: true, caret: None };

struct Notes(Arc<Mutex<Vec<String>>>);
impl Hands for Notes {
    fn show(&mut self, spot: Spot) {
        self.0.lock().unwrap().push(match spot {
            Spot::Display(display) => format!("show {display}"),
            Spot::Window(place) => format!("window at {} {}", place.x, place.y),
        });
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
    let (viewer, mut sees) = Viewer::open(&road, &ask()).await.unwrap();
    let (out, mut decoded) = tokio::sync::mpsc::unbounded_channel();
    let mut decoder = Decoder::new(move |id, image| drop(out.send((id, image))));
    viewer.point(3.0, 4.0);
    viewer.act(DeskDoes::Press { x: 3.0, y: 4.0, button: Button::Left, down: true, clicks: 1 });
    viewer.tap(7, (5.0, 6.0), Button::Right, 1, None);
    let text = |n, field, stale| DeskDoes::Type { run: 1, n, field, stale, gone: 1, text: "ab".into() };
    // Said twice, as after a cut.
    viewer.act(text(1, 4, false));
    viewer.act(text(1, 4, true));
    // Another field had the keyboard when this was typed, and this went on
    // from there.
    viewer.act(text(2, 3, true));
    viewer.act(text(3, 4, false));

    let (mut size, mut said) = (None, Vec::new());
    // The brightness each of the two displays ends with.
    for last in [20 + 29 * 5 + 20, 20 + 29 * 5 + 40] {
        let mut now = 0;
        let seeing = async {
            while u32::abs_diff(now, last) > 3 {
                tokio::select! {
                    Some(seen) = sees.recv() => match seen {
                        Seen::Picture(picture) => decoder.decode(&picture.data, picture.id).unwrap(),
                        Seen::Says(DeskSays::Screen { width, height, wide, .. }) => size = Some((width, height, wide)),
                        Seen::Says(DeskSays::Cursor { .. } | DeskSays::Pointer { .. } | DeskSays::Clipboard(_)) => {}
                        Seen::Says(what) => said.push(what),
                        Seen::Health(_) | Seen::Quiet(_) => {}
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
    // What became of the tap and the text.
    assert!(said.contains(&DeskSays::Did { tap: 7, how: How::Done }), "{said:?}");
    assert!(said.contains(&DeskSays::Field(MESSAGE)), "{said:?}");
    let typed: Vec<_> = said.iter().filter_map(|what| if let DeskSays::Typed { n, how } = what { Some((*n, *how)) } else { None }).collect();
    assert_eq!(typed, [(1, How::Done), (1, How::Done), (2, How::Elsewhere), (3, How::Elsewhere)]);
    assert_eq!(keeper.state().borrow().watching.as_ref(), Some(&keeper.state().borrow().phones[0].key));
    // The page is left, the connection stays: nobody sees the screen.
    drop(viewer);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(keeper.state().borrow().watching, None);
    assert_eq!(keeper.state().borrow().here.len(), 1);
    assert_eq!(notes.lock().unwrap().last().unwrap(), "let go");
    // Ended by who sits there: told, and over.
    let (_viewer, mut sees) = Viewer::open(&road, &ask()).await.unwrap();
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
    for wanted in ["Press", "Tap", "Type"] {
        assert_eq!(notes.iter().filter(|n| n.starts_with(wanted)).count(), 1, "{wanted}: {notes:?}");
    }
    assert_eq!(notes.last().unwrap(), "let go");
}

/// A large screen full of what cannot be made small, that then stands still:
/// the encoder leaves pictures out, and nothing new comes to make up for it.
struct Storm;
const LARGE: (u32, u32) = (2560, 1440);

impl Eyes for Storm {
    fn look(&self, _: &str, _: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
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
                take(Image(pages[turn % 6].0.clone()), None, 1.0);
                std::thread::sleep(Duration::from_millis(16));
            }
            std::thread::sleep(Duration::from_millis(500));
            take(filled(LARGE, |_| 200), None, 1.0);
        });
        Box::pin(async move { Ok(View { size: LARGE, points: (1280.0, 720.0), ..view(1, Box::new(())) }) })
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
    let (viewer, mut sees) = Viewer::open(&road, &ask()).await.unwrap();
    let mut now = 0;
    let seen = timeout(Duration::from_secs(8), see(&viewer, &mut sees, |image| {
        now = level(image);
        u8::abs_diff(now, 200) <= 3
    }))
    .await;
    let _ = std::fs::remove_dir_all(folder);
    assert!(seen.is_ok(), "it stands still at {now}");
}

/// macOS says that it records, and no picture comes until it is mended.
#[derive(Default)]
struct Mute(AtomicBool, AtomicU32);

impl Eyes for Mute {
    fn look(&self, _: &str, _: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
        self.1.fetch_add(1, Ordering::Relaxed);
        if self.0.load(Ordering::Relaxed) {
            take(grey(120), None, 1.0);
        }
        Box::pin(async move { Ok(view(1, Box::new(()))) })
    }

    fn shape(&self, _: u32) -> u64 {
        0
    }

    fn mend(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_without_a_picture_is_said_and_mended() {
    let eyes = Arc::new(Mute::default());
    let desk: Desk = {
        let eyes = eyes.clone();
        Arc::new(move |link, ask, pipe| {
            let notes = Box::new(Notes(Arc::default()));
            Box::pin(show(link, ask, pipe, eyes.clone(), notes, Arc::new(Pasteboard::default()), Arc::default()))
        })
    };
    let folder = std::env::temp_dir().join(format!("comet-host-mute-{}", std::process::id()));
    let keeper = Keeper::open(&folder.join("host.json"), "Study", Some(desk)).unwrap();
    let invite = keeper.invite();
    let hello = Hello { version: VERSION, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = Link::connect(&invite.peer, &Identity::new(), &hello).await.unwrap();
    let (viewer, mut sees) = Viewer::open(&road, &ask()).await.unwrap();
    let mut why = Vec::new();
    let told = timeout(Duration::from_secs(20), async {
        while why.last() != Some(&Why::Stuck) {
            if let Some(Seen::Says(DeskSays::Stopped(what))) = sees.recv().await {
                why.push(what);
            }
        }
    });
    assert!(told.await.is_ok(), "nothing says so: {why:?}");
    // An older phone knows only the first.
    assert_eq!(why, [Why::Failed, Why::Stuck]);
    assert_eq!(eyes.1.load(Ordering::Relaxed), 2, "it was tried once more");
    viewer.act(DeskDoes::Mend);
    let seen = timeout(Duration::from_secs(20), see(&viewer, &mut sees, |image| u8::abs_diff(level(image), 120) <= 3)).await;
    let _ = std::fs::remove_dir_all(folder);
    assert!(seen.is_ok(), "no picture after it was mended");
}

/// Decodes as the phone does, until one picture is enough.
async fn see(viewer: &Viewer, sees: &mut mpsc::UnboundedReceiver<Seen>, mut enough: impl FnMut(&Image) -> bool) {
    let (out, mut decoded) = mpsc::unbounded_channel();
    let mut decoders = [out.clone(), out].map(|out| Decoder::new(move |id, image| drop(out.send((id, image)))));
    loop {
        tokio::select! {
            Some(seen) = sees.recv() => if let Seen::Picture(picture) = seen
                && decoders[usize::from(picture.small)].decode(&picture.data, picture.id).is_err() {
                viewer.lost();
            },
            Some((id, image)) = decoded.recv() => match image {
                Some(image) => {
                    viewer.has(id);
                    if enough(&image) {
                        return;
                    }
                }
                None => viewer.lost(),
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_narrow_way_gets_small_pictures_while_much_moves() {
    let desk: Desk = Arc::new(move |link, ask, pipe| {
        let notes = Box::new(Notes(Arc::default()));
        Box::pin(show(link, ask, pipe, Arc::new(Storm), notes, Arc::new(Pasteboard::default()), Arc::default()))
    });
    let folder = std::env::temp_dir().join(format!("comet-host-narrow-{}", std::process::id()));
    let keeper = Keeper::open(&folder.join("host.json"), "Study", Some(desk)).unwrap();
    let invite = keeper.invite();
    let hello = Hello { version: VERSION, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = Link::connect(&invite.peer, &Identity::new(), &hello).await.unwrap();
    // The phone knows how little there was the last time.
    let ask = DeskAsk { start: Some(2_000_000), ..ask() };
    let (viewer, mut sees) = Viewer::open(&road, &ask).await.unwrap();
    let mut sizes = Vec::new();
    let seen = timeout(Duration::from_secs(8), see(&viewer, &mut sees, |image| {
        let size = (CVPixelBufferGetWidth(&image.0) as u32, CVPixelBufferGetHeight(&image.0) as u32);
        if sizes.last() != Some(&size) {
            sizes.push(size);
        }
        size == LARGE && u8::abs_diff(level(image), 200) <= 3
    }))
    .await;
    let _ = std::fs::remove_dir_all(folder);
    assert_eq!(sizes.first(), Some(&(1280, 720)), "half as wide");
    assert!(seen.is_ok(), "it never gets sharp: {sizes:?}");
}

/// Two windows. The first opens the second when it is tapped.
#[derive(Default)]
struct Rooms {
    did: Arc<Mutex<Vec<String>>>,
    news: Mutex<Option<mpsc::UnboundedSender<News>>>,
    closed: Mutex<Vec<u32>>,
    locked: AtomicBool,
}

const FIRST: Area = Area { x: 100.0, y: 50.0, wide: 320.0, high: 200.0 };
const SECOND: Area = Area { x: 700.0, ..FIRST };

fn window(id: u32) -> Window {
    let place = if id == 1 { FIRST } else { SECOND };
    Window { id, app: "/Letters.app".into(), name: "Letters".into(), title: format!("Letter {id}"), place }
}

impl Rooms {
    fn note(&self, what: String) {
        self.did.lock().unwrap().push(what);
    }

    fn open(&self) -> Vec<Window> {
        [1, 2].into_iter().filter(|id| !self.closed.lock().unwrap().contains(id)).map(window).collect()
    }
}

impl Eyes for Rooms {
    fn look(&self, _: &str, ask: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
        let Look::Window { id, room } = ask.look else { panic!("only windows are asked for") };
        self.note(format!("looks at {id} {}", if room.is_some() { "in its shape" } else { "as it is" }));
        if !self.open().iter().any(|window| window.id == id) {
            return Box::pin(async { Err(Blind::Gone) });
        }
        let (tell, news) = mpsc::unbounded_channel();
        *self.news.lock().unwrap() = Some(tell);
        let part = Part { x: 0.0, y: -20.0, wide: 320.0, high: 220.0, dots: id as f32 };
        take(grey(id as u8 * 80), Some(part), 1.0);
        let window = window(id);
        Box::pin(async move { Ok(View { window: Some(window), news: Some(news), ..view(1, Box::new(())) }) })
    }

    fn shape(&self, _: u32) -> u64 {
        0
    }

    fn field(&self) -> Field {
        Field { caret: Some(Area { x: 710.0, y: 60.0, wide: 1.0, high: 16.0 }), ..MESSAGE }
    }

    fn windows(&self) -> Vec<Window> {
        self.open()
    }

    fn locked(&self) -> bool {
        self.locked.load(Ordering::Relaxed)
    }

    fn apps(&self) -> Vec<App> {
        vec![App { id: "/Letters.app".into(), name: "Letters".into(), open: true, dock: true }]
    }

    fn thumb(&self, window: Option<u32>, most: (u32, u32)) -> Answer<Vec<u8>> {
        Box::pin(std::future::ready(vec![window.unwrap_or(0) as u8, most.0 as u8, most.1 as u8]))
    }

    fn menus(&self, window: u32) -> Vec<Item> {
        vec![Item { title: format!("File {window}"), ..Item::default() }]
    }

    fn pick(&self, window: u32, path: &[u32], title: &str) -> bool {
        self.note(format!("picks {title} at {path:?} of {window}"));
        true
    }

    fn close(&self, window: u32) {
        self.closed.lock().unwrap().push(window);
        self.news.lock().unwrap().as_ref().unwrap().send(News::Gone).unwrap();
    }

    fn front(&self, window: u32) {
        self.note(format!("front {window}"));
    }

    fn leave(&self, _: &str, sure: bool) {
        self.note(format!("leaves {sure}"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_is_chosen_followed_and_closed() {
    let (rooms, notes) = (Arc::new(Rooms::default()), Arc::new(Mutex::new(Vec::new())));
    let meter = Arc::new(Meter::default());
    let desk: Desk = {
        let (rooms, notes, meter) = (rooms.clone(), notes.clone(), meter.clone());
        Arc::new(move |link, ask, pipe| {
            let hands = Box::new(Notes(notes.clone()));
            Box::pin(show(link, ask, pipe, rooms.clone(), hands, Arc::new(Pasteboard::default()), meter.clone()))
        })
    };
    let folder = std::env::temp_dir().join(format!("comet-host-rooms-{}", std::process::id()));
    let keeper = Keeper::open(&folder.join("host.json"), "Study", Some(desk)).unwrap();
    let invite = keeper.invite();
    let hello = Hello { version: VERSION, device: "Phone".into(), secret: Some(invite.secret) };
    let (road, _) = Link::connect(&invite.peer, &Identity::new(), &hello).await.unwrap();
    let ask = DeskAsk { look: Look::Choose, ..ask() };
    let (viewer, mut sees) = Viewer::open(&road, &ask).await.unwrap();
    /// Waits for something to be said or seen.
    async fn hears<T>(sees: &mut mpsc::UnboundedReceiver<Seen>, mut what: impl FnMut(&Seen) -> Option<T>) -> T {
        let hearing = async {
            loop {
                if let Some(found) = what(&sees.recv().await.expect("the way is open")) {
                    return found;
                }
            }
        };
        timeout(Duration::from_secs(5), hearing).await.expect("it is said")
    }
    let shown = |seen: &Seen| match seen {
        Seen::Says(DeskSays::Screen { window, wide, .. }) => Some((window.as_ref().map(|window| window.id), *wide)),
        _ => None,
    };

    // Nothing is shown, but told what there is.
    let mut said = Vec::new();
    hears(&mut sees, |seen| {
        assert!(!matches!(seen, Seen::Picture(_)), "nobody chose anything yet");
        if let Seen::Says(what) = seen {
            said.push(what.clone());
        }
        matches!(seen, Seen::Says(DeskSays::Apps(_))).then_some(())
    })
    .await;
    assert!(said.contains(&DeskSays::Locked(false)) && said.contains(&DeskSays::Windows(vec![window(1), window(2)])), "{said:?}");
    viewer.act(DeskDoes::Thumb { window: Some(2), wide: 30, high: 20 });
    let thumb = DeskSays::Thumb { window: Some(2), picture: vec![2, 30, 20] };
    hears(&mut sees, |seen| (*seen == Seen::Says(thumb.clone())).then_some(())).await;
    assert_eq!(meter.what(), What::Windows);

    // A window of a locked computer gets no other shape: it waits.
    rooms.locked.store(true, Ordering::Relaxed);
    viewer.act(DeskDoes::Look { n: 1, look: Look::Window { id: 1, room: Some((320.0, 500.0)) } });
    hears(&mut sees, |seen| (*seen == Seen::Says(DeskSays::Locked(true))).then_some(())).await;
    assert!(!rooms.did.lock().unwrap().iter().any(|what| what.starts_with("looks")));
    rooms.locked.store(false, Ordering::Relaxed);

    // One window: the pictures say which part of it they are.
    assert_eq!(hears(&mut sees, shown).await, (Some(1), 320.0));
    let mut last = 0;
    let part = |seen: &Seen| {
        let Seen::Picture(picture) = seen else { return None };
        last = picture.id;
        Some(picture.part.map(|part| (part.y, part.dots)))
    };
    assert_eq!(hears(&mut sees, part).await, Some((-20.0, 1.0)));
    assert_eq!(meter.what(), What::Window("Letters".into()));
    let did = |seen: &Seen| if let Seen::Says(DeskSays::Did { tap, how }) = seen { Some((*tap, *how)) } else { None };
    viewer.tap(1, (5.0, 6.0), Button::Left, 1, Some(last));
    assert_eq!(hears(&mut sees, did).await, (1, How::Done));
    viewer.act(DeskDoes::Menus { window: 1 });
    let menus = |seen: &Seen| if let Seen::Says(DeskSays::Menus { window, menus }) = seen { Some((*window, menus[0].title.clone())) } else { None };
    assert_eq!(hears(&mut sees, menus).await, (1, "File 1".into()));
    viewer.act(DeskDoes::Pick { window: 1, path: vec![0, 3], title: "New".into() });

    // It moves, and then opens another one, which is followed.
    let tell = |news| rooms.news.lock().unwrap().as_ref().unwrap().send(news).unwrap();
    tell(News::Moved(Area { x: 130.0, ..FIRST }));
    tell(News::Instead { id: 2, fit: false });
    assert_eq!(hears(&mut sees, shown).await, (Some(2), 320.0));
    // Where the next letter goes, from the corner of that window.
    let caret = |seen: &Seen| if let Seen::Says(DeskSays::Field(field)) = seen { field.caret.map(|at| (at.x, at.y)) } else { None };
    assert_eq!(hears(&mut sees, caret).await, (10.0, 10.0));
    // What was meant for the first one does not reach this one.
    viewer.tap(2, (5.0, 6.0), Button::Left, 1, Some(last));
    assert_eq!(hears(&mut sees, did).await, (2, How::Late));
    // Closed: back to where it came from. That one too: back to choosing.
    viewer.act(DeskDoes::Close { window: 2 });
    assert_eq!(hears(&mut sees, shown).await, (Some(1), 320.0));
    viewer.act(DeskDoes::Close { window: 1 });
    let gone = |seen: &Seen| if let Seen::Says(DeskSays::Gone { window }) = seen { Some(*window) } else { None };
    assert_eq!(hears(&mut sees, gone).await, 1);
    let left = |seen: &Seen| if let Seen::Says(DeskSays::Windows(windows)) = seen { Some(windows.len()) } else { None };
    while hears(&mut sees, left).await > 0 {}
    // One that is not there any more.
    viewer.act(DeskDoes::Look { n: 2, look: Look::Window { id: 2, room: None } });
    assert_eq!(hears(&mut sees, gone).await, 2);
    drop(viewer);
    tokio::time::sleep(Duration::from_millis(300)).await;
    road.close();
    let _ = std::fs::remove_dir_all(folder);

    let did = rooms.did.lock().unwrap();
    let looks: Vec<_> = did.iter().filter(|what| what.starts_with("look") || what.starts_with("leave")).map(String::as_str).collect();
    let expected = [
        "leaves true",
        "looks at 1 in its shape",
        "looks at 2 as it is",
        "looks at 1 in its shape",
        "leaves true",
        "looks at 2 as it is",
        "leaves true",
        // The way is closed, for all one knows it was cut.
        "leaves false",
    ];
    assert_eq!(looks, expected);
    assert!(did.contains(&"front 1".into()) && did.contains(&"picks New at [0, 3] of 1".into()), "{did:?}");
    let notes = notes.lock().unwrap();
    for wanted in ["window at 100 50", "window at 130 50", "window at 700 50"] {
        assert!(notes.iter().any(|n| n == wanted), "{wanted}: {notes:?}");
    }
}
