//! The screen of a paired computer: pictures come in over the connection to
//! it, the chip decodes them, and the renderer shows them where they lie.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use comet_core::{
    host::{Host, ScreenStatus},
    rfb::ScreenInput,
};
use comet_link::{
    screen::{Seen, Viewer},
    wire::{Button, DeskAsk, DeskDoes, DeskSays, Display, Why},
};
use comet_video::{Decoder, Image};
use tokio::{sync::mpsc, task::AbortHandle, time::sleep};

/// The most pixels asked for. Enough to read text when it is near.
const LONGEST: u32 = 2560;

#[derive(Default)]
pub struct Film {
    /// Of the picture, in pixels.
    pub width: u32,
    pub height: u32,
    /// Of the display, in points.
    pub points: (f64, f64),
    pub image: Option<Image>,
    /// Goes up with each picture.
    pub count: u64,
    /// Where the computer last said its pointer is, in pixels of the picture.
    pub pointer: Option<(f32, f32)>,
    pub cursor: Option<Look>,
    /// Goes up with each look of the pointer.
    pub looks: u64,
    pub display: u32,
    pub displays: Vec<Display>,
}

/// The pointer: straight RGBA, `size` and `hot` in points of the display.
pub struct Look {
    pub width: u32,
    pub height: u32,
    pub size: (f32, f32),
    pub hot: (f32, f32),
    pub pixels: Vec<u8>,
}

/// What the page is told.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Status(ScreenStatus),
    /// A picture is there to be shown.
    Frame,
    /// The computer moved its pointer. In pixels of the picture.
    Pointer(f32, f32),
    /// It cannot show its screen until somebody does something there.
    Stopped(Why),
}

/// It stops when dropped.
pub struct FilmLink {
    pub film: Arc<Mutex<Film>>,
    pub input: mpsc::UnboundedSender<ScreenInput>,
    task: AbortHandle,
}

impl Drop for FilmLink {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Needs a Tokio runtime.
pub fn watch(host: Host, tell: impl Fn(News) + Send + Sync + 'static) -> FilmLink {
    let film = Arc::new(Mutex::new(Film::default()));
    let (input, mut inputs) = mpsc::unbounded_channel();
    let shown = film.clone();
    let task = tokio::spawn(async move {
        let mut wanted = None;
        while let Some(road) = host.road().await {
            tell(News::Status(ScreenStatus::Connecting));
            let ask = DeskAsk { longest: LONGEST, fps: 60, display: wanted };
            match Viewer::open(&road, &ask).await {
                Ok((viewer, sees)) => {
                    tokio::select! {
                        // Somebody there did not want it: not again by itself.
                        ended = play(viewer, sees, &shown, &mut inputs, &mut wanted, &tell) => if ended { return },
                        () = road.closed() => {}
                    }
                }
                Err(fault) => log::info!("film: {fault}"),
            }
            tell(News::Status(ScreenStatus::Stalled));
            sleep(Duration::from_millis(400)).await;
        }
    });
    FilmLink { film, input, task: task.abort_handle() }
}

async fn play(
    viewer: Viewer,
    mut sees: mpsc::UnboundedReceiver<Seen>,
    film: &Mutex<Film>,
    inputs: &mut mpsc::UnboundedReceiver<ScreenInput>,
    wanted: &mut Option<u32>,
    tell: &(impl Fn(News) + Send + Sync + 'static),
) -> bool {
    let (out, mut decoded) = mpsc::unbounded_channel();
    let mut decoder = Decoder::new(move |id, image| drop(out.send((id, image))));
    let mut mouse = Mouse::default();
    let mut live = false;
    let mut asked = None::<Instant>;
    // Asking twice while the answer is on its way gets nothing twice.
    let mut lost = |viewer: &Viewer| {
        let wait = (viewer.rtt() * 3 / 2).max(Duration::from_millis(50));
        if asked.is_none_or(|at| at.elapsed() > wait) {
            asked = Some(Instant::now());
            viewer.lost();
        }
    };
    loop {
        tokio::select! {
            biased;
            Some(input) = inputs.recv() => {
                let points = {
                    let film = film.lock().unwrap();
                    (film.points.0 / f64::from(film.width.max(1)), film.points.1 / f64::from(film.height.max(1)))
                };
                match input {
                    ScreenInput::Pointer { x, y, buttons } => {
                        mouse.goes(&viewer, f64::from(x) * points.0, f64::from(y) * points.1, buttons);
                    }
                    ScreenInput::Wheel { dx, dy } => {
                        let (x, y) = mouse.at;
                        viewer.act(DeskDoes::Scroll { x, y, dx: f64::from(dx), dy: f64::from(dy) });
                    }
                    ScreenInput::Key { down, sym } => viewer.act(DeskDoes::Key { keysym: sym, down }),
                    ScreenInput::Clipboard(text) => viewer.act(DeskDoes::Clipboard(text)),
                    ScreenInput::Show(display) => {
                        *wanted = Some(display);
                        viewer.act(DeskDoes::Show { display });
                    }
                }
            }
            Some((id, image)) = decoded.recv() => match image {
                Some(image) => {
                    viewer.has(id);
                    {
                        let mut film = film.lock().unwrap();
                        film.image = Some(image);
                        film.count += 1;
                    }
                    if !std::mem::replace(&mut live, true) {
                        tell(News::Status(ScreenStatus::Live));
                    }
                    tell(News::Frame);
                }
                None => {
                    // The app was away, and the chip has forgotten.
                    decoder.reset();
                    lost(&viewer);
                }
            },
            seen = sees.recv() => match seen {
                None => return false,
                Some(Seen::Picture(picture)) => {
                    if let Err(trouble) = decoder.decode(&picture.data, picture.id) {
                        log::info!("film: {trouble}");
                        decoder.reset();
                        lost(&viewer);
                    }
                }
                Some(Seen::Says(what)) => {
                    // Scrolling happens where the pointer is, whoever moved it.
                    if let DeskSays::Pointer { x, y } = what {
                        mouse.at = (x, y);
                    }
                    let ended = what == DeskSays::Stopped(Why::Ended);
                    says(what, film, tell);
                    if ended {
                        return true;
                    }
                }
            },
        }
    }
}

fn says(what: DeskSays, film: &Mutex<Film>, tell: &impl Fn(News)) {
    let mut film = film.lock().unwrap();
    match what {
        DeskSays::Screen { width, height, wide, high, display, displays } => {
            (film.width, film.height, film.points) = (width, height, (wide.max(1.0), high.max(1.0)));
            (film.display, film.displays) = (display, displays);
            // The last one has another shape.
            film.image = None;
            film.pointer = None;
        }
        DeskSays::Cursor { width, height, size, hot, pixels } => {
            let small = (1..=512).contains(&width) && (1..=512).contains(&height);
            if small && pixels.len() == (width * height * 4) as usize {
                let (size, hot) = ((size.0 as f32, size.1 as f32), (hot.0 as f32, hot.1 as f32));
                film.cursor = Some(Look { width, height, size, hot, pixels });
                film.looks += 1;
                drop(film);
                tell(News::Frame);
            }
        }
        DeskSays::Pointer { x, y } => {
            let at = (x * f64::from(film.width) / film.points.0, y * f64::from(film.height) / film.points.1);
            let at = (at.0 as f32, at.1 as f32);
            film.pointer = Some(at);
            drop(film);
            tell(News::Pointer(at.0, at.1));
        }
        DeskSays::Clipboard(text) => {
            drop(film);
            tell(News::Status(ScreenStatus::Clipboard(text)));
        }
        DeskSays::Stopped(why) => {
            drop(film);
            tell(News::Stopped(why));
        }
    }
}

/// Turns where the pointer is and what is held into presses, and counts them.
#[derive(Default)]
struct Mouse {
    at: (f64, f64),
    held: u8,
    last: Option<(u8, Instant, (f64, f64))>,
    clicks: u32,
}

impl Mouse {
    fn goes(&mut self, viewer: &Viewer, x: f64, y: f64, buttons: u8) {
        if (x, y) != self.at {
            self.at = (x, y);
            viewer.point(x, y);
        }
        for (bit, button, down) in self.changes(buttons) {
            if down {
                self.count(bit, Instant::now());
            }
            viewer.act(DeskDoes::Press { x, y, button, down, clicks: self.clicks.max(1) });
        }
    }

    fn changes(&mut self, buttons: u8) -> Vec<(u8, Button, bool)> {
        let before = std::mem::replace(&mut self.held, buttons);
        [(1, Button::Left), (2, Button::Middle), (4, Button::Right)]
            .into_iter()
            .filter(|(bit, _)| (before ^ buttons) & bit != 0)
            .map(|(bit, button)| (bit, button, buttons & bit != 0))
            .collect()
    }

    /// A finger is less exact than a mouse, and slower.
    fn count(&mut self, bit: u8, now: Instant) {
        let again = self.last.is_some_and(|(last, at, (x, y))| {
            last == bit && now - at < Duration::from_millis(450) && (x - self.at.0).hypot(y - self.at.1) < 12.0
        });
        self.clicks = if again { self.clicks % 3 + 1 } else { 1 };
        self.last = Some((bit, now, self.at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_taps_at_one_place_count_up() {
        let mut mouse = Mouse::default();
        let start = Instant::now();
        let mut tap = |mouse: &mut Mouse, at: (f64, f64), ms: u64| {
            mouse.at = at;
            mouse.count(1, start + Duration::from_millis(ms));
            mouse.clicks
        };
        assert_eq!(tap(&mut mouse, (5.0, 5.0), 0), 1);
        assert_eq!(tap(&mut mouse, (8.0, 5.0), 200), 2);
        assert_eq!(tap(&mut mouse, (8.0, 5.0), 400), 3);
        assert_eq!(tap(&mut mouse, (80.0, 5.0), 500), 1);
        assert_eq!(tap(&mut mouse, (80.0, 5.0), 1500), 1);
        assert_eq!(mouse.changes(1), [(1, Button::Left, true)]);
        assert_eq!(mouse.changes(4), [(1, Button::Left, false), (4, Button::Right, true)]);
    }
}
