//! Looks at one window as a phone would, and says what comes of it: numbers
//! only, no title and no name. Without a window it says how many there are to
//! choose from. Two numbers with a comma are put on a display of the phone's
//! own, if they are the front ones: nothing else moves then.
//!
//! `window <number> [<wide>x<high>|own] [seconds] [file.pgm]`
//! `window <number>,<number> [<wide>x<high>] [seconds] [file.pgm] [quits]`

#[cfg(target_os = "macos")]
mod window {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    use comet_host::desk::{Blind, Eyes, News, Screen, Take};
    use comet_link::{
        shards::Part,
        wire::{DeskAsk, Item, Look},
    };
    use comet_video::Image;
    use objc2_core_video::{
        CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };

    fn count(items: &[Item]) -> usize {
        items.iter().map(|item| 1 + count(&item.items)).sum()
    }

    /// Only its light: that is enough to see whether all is in place.
    fn save(image: &Image, to: &str) {
        let (wide, high) = (CVPixelBufferGetWidth(&image.0), CVPixelBufferGetHeight(&image.0));
        let mut out = format!("P5 {wide} {high} 255\n").into_bytes();
        // SAFETY: locked while it is read, each row within what it takes.
        unsafe {
            CVPixelBufferLockBaseAddress(&image.0, CVPixelBufferLockFlags::ReadOnly);
            let (from, step) = (CVPixelBufferGetBaseAddressOfPlane(&image.0, 0).cast::<u8>(), CVPixelBufferGetBytesPerRowOfPlane(&image.0, 0));
            for y in 0..high {
                out.extend_from_slice(std::slice::from_raw_parts(from.add(y * step), wide));
            }
            CVPixelBufferUnlockBaseAddress(&image.0, CVPixelBufferLockFlags::ReadOnly);
        }
        std::fs::File::create(to).and_then(|mut file| file.write_all(&out)).expect("a file");
    }

    async fn all(eyes: &Screen) {
        let timed = |what: &str, since: Instant, n: usize| println!("{what}: {n} in {:.1} ms", since.elapsed().as_secs_f64() * 1000.0);
        for _ in 0..2 {
            let since = Instant::now();
            let windows = eyes.windows();
            timed("windows", since, windows.len());
            let since = Instant::now();
            let apps = eyes.apps();
            timed("applications", since, apps.len());
            println!("  open {}, in the Dock {}, named {}", apps.iter().filter(|a| a.open).count(), apps.iter().filter(|a| a.dock).count(), apps.iter().filter(|a| !a.name.is_empty()).count());
            let known = windows.iter().filter(|w| apps.iter().any(|a| a.id == w.app && a.open)).count();
            println!("  windows of a known application: {known}, with a title: {}", windows.iter().filter(|w| !w.title.is_empty()).count());
            let since = Instant::now();
            let icons: Vec<_> = apps.iter().take(12).map(|app| eyes.icon(&app.id, 128).len()).collect();
            timed("icons", since, icons.iter().filter(|bytes| **bytes > 0).count());
            println!("  bytes {icons:?}");
            for window in windows.iter().take(4).map(|w| Some(w.id)).chain([None]) {
                let since = Instant::now();
                timed("thumb, bytes", since, eyes.thumb(window, (354, 236)).await.len());
            }
        }
        println!("locked: {}", eyes.locked());
    }

    /// The front one fills the display, then the other one, and so on. With
    /// `quits` this program ends in the middle of it.
    async fn filled(eyes: &Screen, two: [u32; 2], size: (f64, f64), seconds: f64, file: Option<String>, quits: bool) {
        let front: Vec<_> = eyes.windows().iter().take(2).map(|window| window.id).collect();
        if front.len() < 2 || !front.iter().all(|id| two.contains(id)) {
            return println!("others are in front");
        }
        let start = Instant::now();
        let ms = move || start.elapsed().as_millis();
        let last: Arc<Mutex<(u32, Option<Image>)>> = Arc::default();
        let take: Take = {
            let last = last.clone();
            Arc::new(move |image, _, _| {
                let mut last = last.lock().unwrap();
                if last.0 == 0 {
                    println!("{} ms: a picture", ms());
                }
                *last = (last.0 + 1, Some(image));
            })
        };
        let ask = DeskAsk { longest: 5120, fps: 60, look: Look::Phone { size, under: 139.0, split: false }, ..DeskAsk::default() };
        println!("{} ms: {:?}", ms(), ask.look);
        let mut view = match eyes.look("trial", &ask, take, Arc::default()).await {
            Ok(view) => view,
            Err(blind) => {
                let why = if let Blind::For(why) = blind { Some(why) } else { None };
                println!("{} ms: nothing to see, {why:?}", ms());
                return eyes.leave("trial", true);
            }
        };
        println!("{} ms: {}x{} pixels, {:?} points, display {}", ms(), view.size.0, view.size.1, view.points, view.display);
        let mut news = view.news.take().expect("news");
        let places = |what: &str| {
            for window in eyes.windows().iter().filter(|window| two.contains(&window.id)) {
                println!("  {} {what} {:?}", window.id, window.place);
            }
        };
        for (round, brings) in [None, Some(front[1]), Some(front[0]), Some(front[1])].into_iter().enumerate() {
            if let Some(id) = brings {
                let since = Instant::now();
                eyes.bring("trial", id);
                println!("{} ms: {id} brought in {} ms", ms(), since.elapsed().as_millis());
            }
            let until = tokio::time::Instant::now() + Duration::from_secs_f64(seconds / 4.0);
            loop {
                tokio::select! {
                    () = tokio::time::sleep_until(until) => break,
                    Some(what) = news.recv() => println!("{} ms: {what:?}", ms()),
                }
            }
            places("is at");
            let last = last.lock().unwrap();
            println!("{} pictures", last.0);
            if let (Some(file), Some(image)) = (&file, &last.1) {
                save(image, &file.replace(".pgm", &format!("-{round}.pgm")));
            }
        }
        if quits {
            let since = Instant::now();
            comet_host::desk::restore();
            println!("{} ms: ends, which took {} ms", ms(), since.elapsed().as_millis());
            std::process::exit(0);
        }
        println!("{} ms: leaves", ms());
        eyes.leave("trial", true);
        tokio::time::sleep(Duration::from_millis(5000)).await;
        places("is back at");
    }

    #[tokio::main]
    pub async fn main() {
        comet_host::desk::hold();
        env_logger::init();
        let mut args = std::env::args().skip(1);
        let eyes = Screen;
        let first = args.next();
        if let Some((one, other)) = first.as_ref().and_then(|two| two.split_once(',')) {
            let two = [one, other].map(|id| id.parse().expect("a number"));
            let size = args.next().and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))));
            let seconds = args.next().and_then(|n| n.parse().ok()).unwrap_or(9.0);
            let file = args.next();
            return filled(&eyes, two, size.unwrap_or((540.0, 1104.0)), seconds, file, args.next().is_some()).await;
        }
        let Some(id) = first.and_then(|id| id.parse().ok()) else { return all(&eyes).await };
        let room = args.next().and_then(|room| {
            let (wide, high) = room.split_once('x')?;
            Some((wide.parse().ok()?, high.parse().ok()?))
        });
        let seconds = args.next().and_then(|n| n.parse().ok()).unwrap_or(5.0);
        let file = args.next();
        let start = Instant::now();
        let ms = move || start.elapsed().as_millis();
        let mut ask = DeskAsk { longest: 2560, fps: 60, look: Look::Window { id, room }, ..DeskAsk::default() };
        let until = tokio::time::Instant::now() + Duration::from_secs_f64(seconds);
        let mut round = 0;
        'looks: loop {
            let last: Arc<Mutex<(u32, Option<Image>, Option<Part>)>> = Arc::default();
            let take: Take = {
                let last = last.clone();
                Arc::new(move |image, part, _| {
                    let mut last = last.lock().unwrap();
                    if last.0 == 0 || last.2 != part {
                        println!("{} ms: picture {} shows {part:?}", ms(), last.0);
                    }
                    *last = (last.0 + 1, Some(image), part);
                })
            };
            println!("{} ms: {:?}", ms(), ask.look);
            let view = eyes.look("trial", &ask, take, Arc::default()).await;
            let mut view = match view {
                Ok(view) => view,
                Err(Blind::Gone) => break println!("{} ms: there is no such window", ms()),
                Err(Blind::For(why)) => break println!("{why:?}"),
            };
            let window = view.window.clone().expect("a window");
            println!("{} ms: {}x{} pixels, {:?} points at {} {}, display {}", ms(), view.size.0, view.size.1, view.points, window.place.x, window.place.y, view.display);
            let since = Instant::now();
            println!("menus: {} lines in {} ms", count(&eyes.menus(window.id)), since.elapsed().as_millis());
            let mut news = view.news.take().expect("news");
            loop {
                tokio::select! {
                    () = tokio::time::sleep_until(until) => {}
                    Some(what) = news.recv() => {
                        println!("{} ms: {what:?}", ms());
                        match what {
                            News::Moved(_) | News::Holds(_) => continue,
                            News::Again => {}
                            News::Instead { id, fit } => ask.look = Look::Window { id, room: room.filter(|_| fit) },
                            News::Gone => break 'looks,
                        }
                    }
                }
                break;
            }
            let last = last.lock().unwrap();
            println!("{} pictures", last.0);
            if let (Some(file), Some(image)) = (&file, &last.1) {
                save(image, &file.replace(".pgm", &format!("-{round}.pgm")));
            }
            round += 1;
            if tokio::time::Instant::now() >= until {
                break;
            }
        }
        eyes.leave("trial", true);
        // Whoever puts windows in order has a say in that too.
        tokio::time::sleep(Duration::from_millis(3000)).await;
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    window::main();
}
