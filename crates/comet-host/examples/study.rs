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
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    use comet_host::{
        desk::{Eyes, Hands, Looking, Meter, Take, View, show},
        keeper::{Desk, Keeper},
    };
    use comet_link::wire::{DeskAsk, DeskDoes, Display};
    use comet_video::Image;
    use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
        kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    };
    use tokio::sync::Notify;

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

    fn draw(time: f32) -> Image {
        let mut made = std::ptr::null_mut();
        let (w, h) = SIZE;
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
                    let [r, g, b] = color(x as f32 / w as f32, y as f32 / h as f32, time);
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

    struct Wall;
    struct Stop(Arc<AtomicBool>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    impl Eyes for Wall {
        fn look(&self, ask: &DeskAsk, take: Take, _: Arc<Notify>) -> Looking {
            let display = ask.display.unwrap_or(1);
            let over = Arc::new(AtomicBool::new(false));
            let ends = over.clone();
            std::thread::spawn(move || {
                let mut n = 0.0;
                while !ends.load(Ordering::Relaxed) {
                    take(draw(n * 0.05));
                    n += 1.0;
                    std::thread::sleep(Duration::from_millis(30));
                }
            });
            let displays = [(1, "Studio Display"), (2, "内建显示器")].map(|(id, name)| Display { id, name: name.into() }).to_vec();
            Box::pin(async move {
                Ok(View { size: (2560, 1600), points: (1280.0, 800.0), display, displays, held: Box::new(Stop(over)) })
            })
        }

        fn shape(&self, _: u32) -> u64 {
            0
        }
    }

    /// Says what it was told, and does nothing. An `e` is as if the person
    /// there had ended it.
    struct Says(Arc<Meter>);
    impl Hands for Says {
        fn show(&mut self, display: u32) {
            println!("show {display}");
        }
        fn point(&mut self, x: f64, y: f64) {
            println!("point {x:.0} {y:.0}");
        }
        fn does(&mut self, what: &DeskDoes) {
            println!("{what:?}");
            if matches!(what, DeskDoes::Key { keysym: 0x65, down: true }) {
                self.0.end();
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
        let desk: Desk = Arc::new(|link, ask, pipe| {
            // The person's own clipboard is not for a phone that is a test.
            let meter = Arc::new(Meter::default());
            Box::pin(show(link, ask, pipe, Arc::new(Wall), Box::new(Says(meter.clone())), Arc::default(), meter))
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
