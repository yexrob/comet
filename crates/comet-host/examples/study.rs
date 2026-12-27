//! A computer to try the phone with, whose screen is made up: nobody's
//! desktop is shown and nothing is clicked. The link to pair with is written
//! to the file named by the first argument.
//!
//! The shell is real. Give it a `HOME` of its own.

#[cfg(target_os = "macos")]
mod study {
    use std::{
        ptr::NonNull,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    use comet_host::{
        desk::{Answer, Blind, Eyes, Hands, Looking, Meter, News, Spot, Take, View, show},
        keeper::{Desk, Keeper},
    };
    use comet_link::{
        shards::Part,
        wire::{App, Area, DeskAsk, DeskDoes, Display, Field, Item, Look, Window},
    };
    use comet_video::Image;
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace};
    use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
        kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    };
    use objc2_foundation::NSDictionary;
    use tokio::sync::{Notify, mpsc};

    const SIZE: (usize, usize) = (2560, 1600);

    fn wave(v: f32) -> f32 {
        v.sin() * 0.5 + 0.5
    }

    /// A desktop: a wall of soft colors, a bar, and a window that drifts.
    fn color(x: f32, y: f32, time: f32) -> [f32; 3] {
        let window = (0.16 + 0.02 * time.sin(), 0.2, 0.68, 0.62);
        let (wx, wy) = (x - window.0, y - window.1);
        if (0.0..window.2).contains(&wx) && (0.0..window.3).contains(&wy) {
            if wy < 0.045 {
                let dot = |n: f32, c: [f32; 3]| {
                    (((wx - 0.014 - n * 0.013) * 1.6).hypot(wy - 0.0225) < 0.0075).then_some(c)
                };
                return dot(0.0, [1.0, 0.37, 0.34])
                    .or_else(|| dot(1.0, [1.0, 0.74, 0.18]))
                    .or_else(|| dot(2.0, [0.16, 0.79, 0.25]))
                    .unwrap_or([0.93, 0.93, 0.95]);
            }
            let row = ((wy - 0.075) / 0.04).floor();
            let inside = (wy - 0.075).rem_euclid(0.04) < 0.014 && (0.0..13.0).contains(&row);
            let long = 0.18 + 0.38 * wave(row * 2.3);
            if inside && wx > 0.03 && wx < 0.03 + long {
                return if row % 4.0 == 0.0 { [0.04, 0.36, 1.0] } else { [0.72, 0.73, 0.77] };
            }
            return [0.99, 0.99, 1.0];
        }
        if y < 0.024 {
            return [0.86, 0.9, 0.97];
        }
        let t = (x * 0.6 + y * 0.8).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        [mix(0.18, 0.86), mix(0.4, 0.58), mix(0.72, 0.62)]
    }

    /// A window of its own: a bar with three buttons, lines of text, and a
    /// field to write in at the bottom. `x` and `y` are in points.
    fn sheet(id: u32, (x, y): (f32, f32), (wide, high): (f32, f32)) -> [f32; 3] {
        let tint = tint(id);
        // A menu that sticks out at the left.
        if x < 0.0 || y > high {
            return [0.97, 0.97, 0.98];
        }
        if y < 40.0 {
            let dot = |n: f32, c: [f32; 3]| ((x - 20.0 - n * 20.0).hypot(y - 20.0) < 6.0).then_some(c);
            let dots = dot(0.0, [1.0, 0.37, 0.34]).or_else(|| dot(1.0, [1.0, 0.74, 0.18])).or_else(|| dot(2.0, [0.16, 0.79, 0.25]));
            return dots.unwrap_or(tint);
        }
        if y > high - 48.0 {
            let inside = (12.0..wide - 12.0).contains(&x) && (high - 40.0..high - 8.0).contains(&y);
            return if inside { [1.0, 1.0, 1.0] } else { [0.93, 0.93, 0.95] };
        }
        let row = ((y - 64.0) / 26.0).floor();
        let long = 60.0 + (wide - 120.0) * wave(row * 2.3 + id as f32);
        if row >= 0.0 && (y - 64.0).rem_euclid(26.0) < 9.0 && (24.0..long).contains(&x) {
            return if row % 5.0 == 0.0 { tint } else { [0.72, 0.73, 0.77] };
        }
        [0.99, 0.99, 1.0]
    }

    fn tint(id: u32) -> [f32; 3] {
        [[0.36, 0.55, 0.95], [0.95, 0.62, 0.3], [0.4, 0.72, 0.5], [0.72, 0.5, 0.88]][id as usize % 4]
    }

    /// As a file: JPEG, or PNG for an icon.
    fn picture((w, h): (usize, usize), jpeg: bool, color: impl Fn(usize, usize) -> [f32; 3]) -> Vec<u8> {
        // SAFETY: it makes its own room for three times eight bits a pixel,
        // and each row is within what it says a row takes.
        unsafe {
            let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(), std::ptr::null_mut(), w as isize, h as isize, 8, 3, false, false, NSDeviceRGBColorSpace, 0, 24,
            )
            .expect("a picture");
            let (data, step) = (rep.bitmapData(), rep.bytesPerRow() as usize);
            for y in 0..h {
                for x in 0..w {
                    for (n, v) in color(x, y).into_iter().enumerate() {
                        *data.add(y * step + x * 3 + n) = (v * 255.0) as u8;
                    }
                }
            }
            let kind = if jpeg { NSBitmapImageFileType::JPEG } else { NSBitmapImageFileType::PNG };
            rep.representationUsingType_properties(kind, &NSDictionary::new()).expect("a file").to_vec()
        }
    }

    fn draw((w, h): (usize, usize), color: impl Fn(f32, f32) -> [f32; 3]) -> Image {
        let mut made = std::ptr::null_mut();
        // SAFETY: a new buffer, locked while it is written, each row within
        // what the buffer says a row takes.
        unsafe {
            let none = CFDictionary::<CFString, CFType>::empty();
            let how = CFDictionary::<CFString, CFType>::from_slices(&[kCVPixelBufferIOSurfacePropertiesKey], &[none.as_ref()]);
            let format = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
            assert_eq!(CVPixelBufferCreate(None, w, h, format, Some(how.as_opaque()), NonNull::from(&mut made)), 0);
            let image = CFRetained::from_raw(NonNull::new(made).expect("made"));
            CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags(0));
            let plane = |n| (CVPixelBufferGetBaseAddressOfPlane(&image, n).cast::<u8>(), CVPixelBufferGetBytesPerRowOfPlane(&image, n));
            let ((light, step), (tint, steps)) = (plane(0), plane(1));
            // Four pixels of one color are plenty for a wall.
            for y in (0..h).step_by(2) {
                for x in (0..w).step_by(2) {
                    let [r, g, b] = color(x as f32 / w as f32, y as f32 / h as f32);
                    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        *light.add((y + dy) * step + x + dx) = byte(luma);
                    }
                    *tint.add(y / 2 * steps + x) = byte((b - luma) / 1.8556 + 0.502);
                    *tint.add(y / 2 * steps + x + 1) = byte((r - luma) / 1.5748 + 0.502);
                }
            }
            CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags(0));
            Image(image)
        }
    }

    /// A window that is open here.
    #[derive(Clone)]
    struct Open {
        window: Window,
        /// As the person has it.
        own: (f64, f64),
        /// It gets no narrower.
        least: f64,
    }

    struct Room {
        /// The front one first.
        open: Vec<Open>,
        news: Option<mpsc::UnboundedSender<News>>,
        locked: Option<Instant>,
        /// A menu sticks out of the window that is looked at.
        menu: Arc<AtomicBool>,
        /// The windows on the phone's display, the front one first.
        phone: Option<Vec<u32>>,
        /// What records gives no picture.
        stuck: bool,
    }

    const APPS: [(&str, bool); 5] = [("Letters", true), ("Maps", true), ("Music", true), ("Numbers", false), ("Weather", false)];

    fn path(app: &str) -> String {
        format!("/Applications/{app}.app")
    }

    fn open(id: u32, app: &str, title: &str, own: (f64, f64), least: f64) -> Open {
        let place = Area { x: 40.0 * f64::from(id % 10), y: 60.0, wide: own.0, high: own.1 };
        Open { window: Window { id, app: path(app), name: app.into(), title: title.into(), place }, own, least }
    }

    impl Default for Room {
        fn default() -> Self {
            let open = vec![
                open(11, "Letters", "To the harbour", (900.0, 640.0), 380.0),
                open(12, "Maps", "Old town", (1000.0, 700.0), 640.0),
                open(13, "Letters", "Inbox", (760.0, 720.0), 380.0),
            ];
            Self { open, news: None, locked: None, menu: Arc::default(), phone: None, stuck: false }
        }
    }

    impl Room {
        fn tell(&self, news: News) {
            let _ = self.news.as_ref().map(|to| to.send(news));
        }

        /// Opens one more, which is then in front.
        fn more(&mut self, app: &str, title: &str) -> u32 {
            let id = 20 + self.open.iter().map(|one| one.window.id).max().unwrap_or(0) % 20 + 1;
            self.open.insert(0, open(id, app, title, (820.0, 600.0), 380.0));
            id
        }

        /// Has that one in front on the phone's display.
        fn brings(&mut self, id: u32) {
            let Some(order) = &mut self.phone else { return };
            order.retain(|other| *other != id);
            order.insert(0, id);
            let order = order.clone();
            self.tell(News::Holds(order));
        }
    }

    #[derive(Clone, Default)]
    struct Wall(Arc<Mutex<Room>>);
    struct Stop(Arc<AtomicBool>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    impl Wall {
        fn window(&self, id: u32, shape: Option<(f64, f64)>, take: Take) -> Result<View, Blind> {
            let mut room = self.0.lock().unwrap();
            let at = room.open.iter().position(|one| one.window.id == id).ok_or(Blind::Gone)?;
            let mut one = room.open.remove(at);
            let (wide, high) = shape.map_or(one.own, |(wide, high)| {
                let real = wide.max(one.least);
                (real, (high * real / wide).min(870.0))
            });
            (one.window.place.wide, one.window.place.high) = (wide, high);
            room.open.insert(0, one.clone());
            let (tell, news) = mpsc::unbounded_channel();
            room.news = Some(tell);
            let (menu, over) = (room.menu.clone(), Arc::new(AtomicBool::new(false)));
            let (ends, even) = (over.clone(), |n: f64| (n as usize) * 2);
            let size = (even(wide), even(high));
            std::thread::spawn(move || {
                while !ends.load(Ordering::Relaxed) {
                    let out = if menu.load(Ordering::Relaxed) { 160.0 } else { 0.0 };
                    let dots = 2.0 * wide / (wide + out);
                    let shown = (wide + out, high);
                    let part = Part { x: -out as f32, y: 0.0, wide: shown.0 as f32, high: shown.1 as f32, dots: dots as f32 };
                    let picture = draw(size, |x, y| {
                        let at = (x as f64 * size.0 as f64 / dots, y as f64 * size.1 as f64 / dots);
                        if at.0 > shown.0 || at.1 > shown.1 { [0.0; 3] } else { sheet(id, ((at.0 - out) as f32, at.1 as f32), (wide as f32, high as f32)) }
                    });
                    take(picture, Some(part), 0.0);
                    std::thread::sleep(Duration::from_millis(60));
                }
            });
            Ok(View {
                size: (size.0 as u32, size.1 as u32),
                points: (wide, high),
                display: 1,
                displays: displays(),
                window: Some(one.window),
                news: Some(news),
                held: Box::new(Stop(over)),
            })
        }
    }

    impl Wall {
        /// A display of the phone's own, that ends over what the phone draws:
        /// the front window fills it.
        fn phone(&self, (wide, high): (f64, f64), under: f64, take: Take) -> View {
            let high = high - under;
            let mut room = self.0.lock().unwrap();
            let first = || room.open.iter().take(1).map(|one| one.window.id).collect::<Vec<_>>();
            let order = room.phone.clone().unwrap_or_else(first);
            println!("a display of {wide} by {high}, over {under}");
            room.phone = Some(order.clone());
            let (tell, news) = mpsc::unbounded_channel();
            let _ = tell.send(News::Holds(order));
            room.news = Some(tell);
            let over = Arc::new(AtomicBool::new(false));
            let (ends, room) = (over.clone(), self.0.clone());
            std::thread::spawn(move || {
                let (w, h) = (wide as f32, high as f32);
                while !ends.load(Ordering::Relaxed) {
                    let front = room.lock().unwrap().phone.as_ref().and_then(|order| order.first().copied());
                    let picture = draw((w as usize * 2, h as usize * 2), |x, y| {
                        front.map_or_else(|| color(x, y, 0.0), |id| sheet(id, (x * w, y * h), (w, h)))
                    });
                    take(picture, None, 0.0);
                    std::thread::sleep(Duration::from_millis(60));
                }
            });
            View {
                size: (wide as u32 * 2, high as u32 * 2),
                points: (wide, high),
                display: 7,
                displays: displays(),
                window: None,
                news: Some(news),
                held: Box::new(Stop(over)),
            }
        }
    }

    fn displays() -> Vec<Display> {
        [(1, "Studio Display"), (2, "内建显示器")].map(|(id, name)| Display { id, name: name.into(), built_in: id == 2, at: (0.0, 0.0) }).to_vec()
    }

    impl Eyes for Wall {
        fn windows(&self) -> Vec<Window> {
            self.0.lock().unwrap().open.iter().map(|one| one.window.clone()).collect()
        }

        fn apps(&self) -> Vec<App> {
            let room = self.0.lock().unwrap();
            let runs = |app: &str| room.open.iter().any(|one| one.window.app == path(app));
            APPS.iter().map(|(app, dock)| App { id: path(app), name: (*app).into(), open: runs(app), dock: *dock }).collect()
        }

        fn locked(&self) -> bool {
            self.0.lock().unwrap().locked.is_some_and(|until| Instant::now() < until)
        }

        fn thumb(&self, window: Option<u32>, most: (u32, u32)) -> Answer<Vec<u8>> {
            let own = self.0.lock().unwrap().open.iter().find(|one| Some(one.window.id) == window).map(|one| one.own);
            Box::pin(async move {
                let (id, (wide, high)) = match (window, own) {
                    (None, _) => (None, (1280.0, 800.0)),
                    (Some(id), Some(own)) => (Some(id), own),
                    _ => return Vec::new(),
                };
                let scale = (f64::from(most.0) / wide).min(f64::from(most.1) / high);
                let size = ((wide * scale) as usize, (high * scale) as usize);
                picture(size, true, |x, y| {
                    let (x, y) = (x as f64 / scale, y as f64 / scale);
                    match id {
                        Some(id) => sheet(id, (x as f32, y as f32), (wide as f32, high as f32)),
                        None => color((x / wide) as f32, (y / high) as f32, 0.0),
                    }
                })
            })
        }

        fn icon(&self, app: &str, side: u32) -> Vec<u8> {
            let n = APPS.iter().position(|(name, _)| path(name) == app).unwrap_or(0) as u32;
            let (side, half) = (side as usize, side as f32 / 2.0);
            picture((side, side), false, |x, y| {
                if (x as f32 - half).hypot(y as f32 - half) < half * 0.45 { [1.0; 3] } else { tint(n) }
            })
        }

        fn open(&self, app: &str) {
            let Some((app, _)) = APPS.iter().find(|(name, _)| path(name) == app) else { return };
            let room = self.0.clone();
            // It takes a moment, as they do.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                let mut room = room.lock().unwrap();
                match room.open.iter().position(|one| one.window.app == path(app)) {
                    Some(at) => {
                        let one = room.open.remove(at);
                        room.open.insert(0, one);
                    }
                    None => drop(room.more(app, app)),
                }
            });
        }

        fn close(&self, window: u32) {
            let mut room = self.0.lock().unwrap();
            room.open.retain(|one| one.window.id != window);
            room.tell(News::Gone);
        }

        fn bring(&self, _: &str, window: u32) {
            self.0.lock().unwrap().brings(window);
        }

        fn bring_app(&self, _: &str, app: &str) {
            self.open(app);
            let (room, app) = (self.0.clone(), app.to_owned());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1000));
                let mut room = room.lock().unwrap();
                let id = room.open.iter().find(|one| one.window.app == app).map(|one| one.window.id);
                id.into_iter().for_each(|id| room.brings(id));
            });
        }

        fn menus(&self, _: u32) -> Vec<Item> {
            let item = |title: &str, keys: &str| Item { title: title.into(), keys: keys.into(), ..Item::default() };
            let line = Item::default();
            let recent = Item { items: vec![item("To the harbour", ""), item("Old town", "")], ..item("Open Recent", "") };
            vec![
                Item { items: vec![item("New", "⌘N"), recent, line, item("Close", "⌘W")], ..item("File", "") },
                Item { items: vec![Item { dim: true, ..item("Undo", "⌘Z") }, item("Paste", "⌘V")], ..item("Edit", "") },
                Item { items: vec![Item { checked: true, ..item("Show Sidebar", "⌥⌘S") }], ..item("View", "") },
            ]
        }

        fn pick(&self, window: u32, path: &[u32], title: &str) -> bool {
            println!("picks {title} at {path:?} of {window}");
            if title == "New" {
                let mut room = self.0.lock().unwrap();
                let id = room.more("Letters", "Untitled");
                if room.phone.is_some() {
                    room.brings(id);
                } else {
                    room.tell(News::Instead { id, fit: true });
                }
            }
            true
        }

        fn field(&self) -> Field {
            // Some programs do not say what has the keyboard.
            if self.0.lock().unwrap().news.is_none() {
                return Field::default();
            }
            // The one at the bottom of each window.
            Field { id: 1, secret: false, writes: true, caret: Some(Area { x: 60.0, y: 60.0, wide: 1.0, high: 16.0 }) }
        }

        fn leave(&self, _: &str, sure: bool) {
            println!("leaves {sure}");
            if sure {
                self.0.lock().unwrap().phone = None;
            }
        }

        fn mend(&self) {
            println!("mends");
            self.0.lock().unwrap().stuck = false;
        }

        fn look(&self, _: &str, ask: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
            let stuck = self.0.lock().unwrap().stuck;
            let take = if stuck { Arc::new(|_, _, _| {}) } else { take };
            if let Look::Window { id, room } = ask.look {
                let view = self.window(id, room, take);
                return Box::pin(std::future::ready(view));
            }
            if let Look::Phone { size, under, .. } = ask.look {
                return Box::pin(std::future::ready(Ok(self.phone(size, under, take))));
            }
            self.0.lock().unwrap().news = None;
            let display = ask.display.unwrap_or(1);
            let over = Arc::new(AtomicBool::new(false));
            let ends = over.clone();
            std::thread::spawn(move || {
                let mut n = 0.0;
                while !ends.load(Ordering::Relaxed) {
                    take(draw(SIZE, |x, y| color(x, y, n * 0.05)), None, 1.0);
                    n += 1.0;
                    std::thread::sleep(Duration::from_millis(30));
                }
            });
            Box::pin(async move {
                let (size, points, held) = ((2560, 1600), (1280.0, 800.0), Box::new(Stop(over)));
                Ok(View { size, points, display, displays: displays(), window: None, news: None, held })
            })
        }

        fn shape(&self, _: u32) -> u64 {
            0
        }
    }

    /// Everything here stands still for a while, as if the way were cut.
    fn stand_still(seconds: u32) {
        let me = std::process::id();
        // What was just typed is still answered.
        let line = format!("sleep 0.3; kill -STOP {me}; sleep {seconds}; kill -CONT {me}");
        std::process::Command::new("/bin/sh").args(["-c", &line]).spawn().expect("a shell");
    }

    /// Says what it was told, and does nothing. An `e` is as if the person
    /// there had ended it. A `z` cuts the way for a moment, and an `y` for so
    /// long that the phone gives this connection up. A `q` locks it for two
    /// seconds, an `m` opens or closes a menu that sticks out. After a `b` no
    /// picture comes until what records is started anew.
    struct Says(Arc<Meter>, Wall);
    impl Hands for Says {
        fn show(&mut self, spot: Spot) {
            match spot {
                Spot::Display(display) => println!("show {display}"),
                Spot::Window(place) => println!("show a window of {:.0} by {:.0}", place.wide, place.high),
            }
        }
        fn point(&mut self, x: f64, y: f64) {
            println!("point {x:.0} {y:.0}");
        }
        fn does(&mut self, what: &DeskDoes) {
            println!("{what:?}");
            let typed = match what {
                DeskDoes::Type { text, .. } => text,
                // From an older phone.
                DeskDoes::Key { keysym: 0x65, down: true } => "e",
                _ => "",
            };
            if typed.contains('e') {
                self.0.end();
            }
            let room = &self.1.0;
            if typed.contains('q') {
                room.lock().unwrap().locked = Some(Instant::now() + Duration::from_secs(2));
            }
            if typed.contains('m') {
                room.lock().unwrap().menu.fetch_xor(true, Ordering::Relaxed);
            }
            if typed.contains('b') {
                let mut room = room.lock().unwrap();
                room.stuck = true;
                room.tell(News::Again);
            }
            if typed.contains('z') {
                stand_still(3);
            }
            if typed.contains('y') {
                stand_still(10);
            }
        }
        fn let_go(&mut self) {
            println!("let go");
        }
    }

    #[tokio::main]
    pub async fn main() {
        env_logger::init();
        let to = std::path::PathBuf::from(std::env::args().nth(1).expect("the file for the link"));
        let wall = Wall::default();
        let desk: Desk = Arc::new(move |link, ask, pipe| {
            // The person's own clipboard is not for a phone that is a test.
            let meter = Arc::new(Meter::default());
            let says = Box::new(Says(meter.clone(), wall.clone()));
            Box::pin(show(link, ask, pipe, Arc::new(wall.clone()), says, Arc::default(), meter))
        });
        let keeper = Keeper::open(&to.with_extension("json"), "Mac Studio", Some(desk)).expect("a door");
        let mut states = keeper.state();
        tokio::spawn(async move {
            let mut seen = false;
            while states.changed().await.is_ok() {
                let now = states.borrow_and_update().watching.is_some();
                if now != seen {
                    println!("{}", if now { "watched" } else { "watched no longer" });
                    seen = now;
                }
            }
        });
        loop {
            // A code is good once, and there may be several tests.
            std::fs::write(&to, keeper.invite().to_link()).expect("the link is written");
            let before = keeper.state().borrow().phones.len();
            let mut state = keeper.state();
            while state.borrow_and_update().phones.len() == before {
                state.changed().await.expect("the keeper lives");
            }
        }
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    study::main();
}
