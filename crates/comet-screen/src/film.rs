//! The screen of a paired computer: pictures come in over the connection to
//! it, the chip decodes them, and the renderer shows them where they lie.

use std::{
    collections::VecDeque,
    pin::pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use comet_core::{
    host::{Host, ScreenStatus},
    rfb::ScreenInput,
};
use comet_link::{
    screen::{QUIET, Seen, Viewer},
    shards::Part,
    wire::{DeskAsk, DeskDoes, DeskSays, Display, Look, Why, Window},
};
use comet_video::{Decoder, Image};
use tokio::{
    sync::mpsc,
    task::AbortHandle,
    time::{MissedTickBehavior, interval, sleep},
};

use crate::{
    drafts::Draft,
    hand::{Hand, Out},
    looks::Looks,
    room::Extent,
    still::Still,
};

/// The most pixels asked for. Enough to read text when it is near.
const LONGEST: u32 = 2560;
/// How often scrolling goes on by itself. A frame of any screen has as much
/// of it as the next.
const BEAT: Duration = Duration::from_millis(8);

/// What there is to draw.
#[derive(Clone)]
pub enum Picture {
    Film(Image),
    /// A small one, until there is a better one.
    Still(Arc<Still>),
}

/// What shows, and how it looked last.
#[derive(Clone, Default)]
pub struct Shot {
    /// A display is measured in the pixels of its picture. A window is in
    /// points: its picture shows more or less of it at different times.
    pub width: u32,
    pub height: u32,
    /// The same in points.
    pub points: (f64, f64),
    pub display: u32,
    /// It is the display that the phone has of its own.
    pub own: bool,
    pub window: Option<Window>,
    pub picture: Option<Picture>,
    /// What of the window the picture shows; all of it if it does not say.
    pub part: Option<Part>,
}

impl Shot {
    pub fn of(window: Window, points: (f64, f64)) -> Self {
        let (width, height) = (points.0.round().max(1.0) as u32, points.1.round().max(1.0) as u32);
        Self { width, height, points, window: Some(window), ..Self::default() }
    }

    /// The display that the phone has of its own, before there is a picture.
    pub fn own((wide, high): (f64, f64)) -> Self {
        let (width, height) = ((2.0 * wide).max(1.0) as u32, (2.0 * high).max(1.0) as u32);
        Self { width, height, points: (wide, high), own: true, ..Self::default() }
    }

    /// Whether both are of the same window or display.
    pub fn is_same(&self, other: &Self) -> bool {
        let id = |shot: &Self| shot.window.as_ref().map(|window| window.id);
        // That of the phone may have been made anew.
        let same = self.own == other.own && (self.own || self.display == other.display);
        id(self) == id(other) && (self.window.is_some() || same)
    }

    /// Whether it is a whole desktop, which one looks around in with a
    /// pointer. Everything else fits the phone.
    pub fn is_desktop(&self) -> bool {
        self.window.is_none() && !self.own
    }

    /// All there is to see, with what sticks out of the window.
    pub fn extent(&self) -> Extent {
        let whole = Extent { x: 0.0, y: 0.0, wide: self.width as f32, high: self.height as f32 };
        match self.part {
            Some(Part { x, y, wide, high, .. }) => whole.with(Extent { x, y, wide, high }),
            None => whole,
        }
    }

    /// The points that a pixel takes.
    fn scale(&self) -> (f64, f64) {
        (self.points.0 / f64::from(self.width.max(1)), self.points.1 / f64::from(self.height.max(1)))
    }
}

#[derive(Default)]
pub struct Film {
    pub shot: Shot,
    /// Goes up with each picture.
    pub count: u64,
    /// Goes up when something else shows, and where that comes from: the
    /// left with −1, the right with 1.
    pub turn: u64,
    pub side: i8,
    /// Where the computer last said its pointer is, in pixels of the picture.
    pub pointer: Option<(f32, f32)>,
    pub cursor: Option<Arrow>,
    /// Goes up with each look of the pointer.
    pub looks: u64,
    pub displays: Vec<Display>,
}

/// The pointer: straight RGBA, `size` and `hot` in points of the display.
pub struct Arrow {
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
    /// The picture is of then: nothing comes any more. When it does again,
    /// the status is [`ScreenStatus::Live`] once more.
    Quiet(Instant),
    /// A tap was done; or it was not, or nobody knows whether it was.
    Hit,
    Missed,
    /// Whether one can choose what to look at. An older computer only shows
    /// its display.
    Chooses(bool),
    /// Another window shows, or none.
    Window(Option<Window>),
    /// Something else that the computer says: what there is to choose from.
    Says(DeskSays),
    /// What is typed and not there yet has changed.
    Draft(Draft),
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
pub fn watch(host: Host, look: Look, tell: impl Fn(News) + Send + Sync + 'static) -> FilmLink {
    let film = Arc::new(Mutex::new(Film::default()));
    let (input, mut inputs) = mpsc::unbounded_channel();
    let mut stage =
        Stage { host: host.clone(), film: film.clone(), hand: Hand::default(), looks: Looks::new(look), window: None, tell };
    let task = tokio::spawn(async move {
        while let Some(road) = stage.meanwhile(host.road(), &mut inputs).await {
            (stage.tell)(News::Status(ScreenStatus::Connecting));
            let (display, look) = (stage.hand.display, stage.looks.look());
            let ask = DeskAsk { longest: LONGEST, fps: 60, display, look, ..DeskAsk::default() };
            match stage.meanwhile(Viewer::open(&road, &ask), &mut inputs).await {
                Ok((viewer, sees)) => {
                    tokio::select! {
                        // Somebody there did not want it: not again by itself.
                        ended = stage.play(viewer, sees, &mut inputs, look) => if ended { return },
                        () = road.closed() => {}
                    }
                    stage.hand.closes();
                }
                Err(fault) => log::info!("film: {fault}"),
            }
            (stage.tell)(News::Status(ScreenStatus::Stalled));
            if !road.is_closed() {
                stage.meanwhile(sleep(Duration::from_millis(400)), &mut inputs).await;
            }
        }
    });
    FilmLink { film, input, task: task.abort_handle() }
}

/// All that lasts longer than a connection.
struct Stage<T> {
    host: Host,
    film: Arc<Mutex<Film>>,
    hand: Hand,
    looks: Looks,
    /// The window that shows, as the page was told.
    window: Option<Window>,
    tell: T,
}

impl<T: Fn(News) + Send + Sync + 'static> Stage<T> {
    /// Waits without a picture, and hears what is done meanwhile.
    async fn meanwhile<W>(&mut self, wait: impl Future<Output = W>, inputs: &mut mpsc::UnboundedReceiver<ScreenInput>) -> W {
        let mut wait = pin!(wait);
        loop {
            self.hand.news.drain(..).for_each(&self.tell);
            tokio::select! {
                got = &mut wait => return got,
                Some(input) = inputs.recv() => match input {
                    ScreenInput::Look(look, side) => _ = self.turns(look, side),
                    input => self.does(input),
                },
            }
        }
    }

    fn does(&mut self, input: ScreenInput) {
        let scale = self.film.lock().unwrap().shot.scale();
        self.hand.does(input, scale, Instant::now());
    }

    /// Something else is to show; what is known of it does at once. Says the
    /// how manieth wish this is.
    fn turns(&mut self, look: Look, side: i8) -> u32 {
        self.hand.closes();
        let n = self.looks.turns(look, side, &self.film);
        self.shows();
        n
    }

    /// There may be something else to see.
    fn shows(&mut self) {
        let window = self.film.lock().unwrap().shot.window.clone();
        if self.window != window {
            self.window.clone_from(&window);
            (self.tell)(News::Window(window));
        }
        (self.tell)(News::Frame);
    }

    /// Whether somebody there ended it. `asked` is what it begins with.
    async fn play(
        &mut self,
        viewer: Viewer,
        mut sees: mpsc::UnboundedReceiver<Seen>,
        inputs: &mut mpsc::UnboundedReceiver<ScreenInput>,
        asked: Look,
    ) -> bool {
        let (out, mut decoded) = mpsc::unbounded_channel();
        // Smaller ones come while much moves, and build only on each other:
        // with a decoder for each kind neither has to start over.
        let mut decoders = [out.clone(), out].map(|out| Decoder::new(move |id, image| drop(out.send((id, image)))));
        let mut last = None::<u32>;
        // What those that are being decoded show.
        let mut parts = VecDeque::new();
        let mut beat = interval(BEAT);
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // What is shown is of now; and nothing comes any more.
        let (mut live, mut quiet) = (false, false);
        self.hand.anew(viewer.answers());
        self.looks.anew(viewer.chooses());
        (self.tell)(News::Chooses(viewer.chooses()));
        // Something else was wished for while it was on its way.
        let look = self.looks.look();
        if viewer.chooses() && look != asked {
            let n = self.turns(look, 0);
            self.hand.out.push(Out::Does(DeskDoes::Look { n, look }));
        }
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
            for out in self.hand.out.drain(..) {
                match out {
                    Out::Point((x, y)) => viewer.point(x, y),
                    Out::Does(what) => viewer.act(what),
                    Out::Tap { tap, at, button, clicks } => viewer.tap(tap, at, button, clicks, self.looks.id),
                    Out::Scroll { at, by } => viewer.scroll(at, by.0, by.1),
                    Out::Settle => viewer.settle(),
                }
            }
            self.hand.news.drain(..).for_each(&self.tell);
            // Whether a picture came to show.
            let mut shown = false;
            tokio::select! {
                biased;
                Some(input) = inputs.recv() => match input {
                    ScreenInput::Look(look, side) if viewer.chooses() => {
                        let n = self.turns(look, side);
                        self.hand.out.push(Out::Does(DeskDoes::Look { n, look }));
                        live = look == Look::Choose && !quiet;
                        if live {
                            (self.tell)(News::Status(ScreenStatus::Live));
                        }
                    }
                    input => self.does(input),
                },
                _ = beat.tick(), if self.hand.busy() => self.hand.tick(Instant::now()),
                Some((id, image)) = decoded.recv() => match image {
                    // One decoder may be done with an old one late.
                    Some(_) if last.is_some_and(|last| id.wrapping_sub(last) > u32::MAX / 2) => viewer.has(id),
                    Some(image) => {
                        viewer.has(id);
                        last = Some(id);
                        let mut part = None;
                        while let Some((of, what)) = parts.pop_front() {
                            if of == id {
                                part = what;
                                break;
                            }
                        }
                        shown = self.looks.has(id, Picture::Film(image), part, &self.film);
                    }
                    None => {
                        // The app was away, and the chip has forgotten.
                        decoders.iter_mut().for_each(Decoder::reset);
                        lost(&viewer);
                    }
                },
                seen = sees.recv() => match seen {
                    None => return false,
                    Some(Seen::Picture(picture)) => {
                        parts.push_back((picture.id, picture.part));
                        if let Err(trouble) = decoders[usize::from(picture.small)].decode(&picture.data, picture.id) {
                            log::info!("film: {trouble}");
                            decoders.iter_mut().for_each(Decoder::reset);
                            lost(&viewer);
                        }
                    }
                    Some(Seen::Says(what)) => {
                        self.hand.hears(&what);
                        let ended = what == DeskSays::Stopped(Why::Ended);
                        if matches!(what, DeskSays::Stopped(_)) {
                            live = false;
                            self.hand.closes();
                        }
                        // While one chooses there is no picture to wait for.
                        let lists = matches!(what, DeskSays::Windows(_)) && self.looks.is_choosing() && !quiet;
                        shown = self.says(what);
                        if ended {
                            return true;
                        }
                        if lists && !std::mem::replace(&mut live, true) {
                            (self.tell)(News::Status(ScreenStatus::Live));
                        }
                    }
                    Some(Seen::Quiet(on)) => {
                        quiet = on;
                        live = !on && self.looks.is_choosing();
                        if on {
                            // It may be gone for good: another is looked for.
                            self.host.check();
                            self.hand.closes();
                            (self.tell)(News::Quiet(Instant::now() - QUIET));
                        } else if live {
                            (self.tell)(News::Status(ScreenStatus::Live));
                        }
                    }
                    Some(Seen::Health(_)) => {}
                },
            }
            if shown {
                if !quiet && !std::mem::replace(&mut live, true) {
                    self.hand.opens();
                    (self.tell)(News::Status(ScreenStatus::Live));
                }
                self.shows();
            }
        }
    }

    /// True if a picture came to show.
    fn says(&mut self, what: DeskSays) -> bool {
        match what {
            DeskSays::Screen { width, height, wide, high, display, displays, window, n, first } => {
                let points = (wide.max(1.0), high.max(1.0));
                let shape = match window {
                    Some(window) => Shot::of(window, points),
                    None => Shot { width, height, points, display, ..Shot::default() },
                };
                {
                    let mut film = self.film.lock().unwrap();
                    if film.shot.display != display {
                        film.pointer = None;
                    }
                    film.displays = displays;
                }
                return self.looks.becomes(shape, n, first, &self.film);
            }
            DeskSays::Cursor { width, height, size, hot, pixels } => {
                let small = (1..=512).contains(&width) && (1..=512).contains(&height);
                if small && pixels.len() == (width * height * 4) as usize {
                    let (size, hot) = ((size.0 as f32, size.1 as f32), (hot.0 as f32, hot.1 as f32));
                    let mut film = self.film.lock().unwrap();
                    film.cursor = Some(Arrow { width, height, size, hot, pixels });
                    film.looks += 1;
                    drop(film);
                    (self.tell)(News::Frame);
                }
            }
            DeskSays::Pointer { x, y } => {
                let mut film = self.film.lock().unwrap();
                let scale = self.looks.shape().unwrap_or(&film.shot).scale();
                let at = ((x / scale.0) as f32, (y / scale.1) as f32);
                film.pointer = Some(at);
                drop(film);
                (self.tell)(News::Pointer(at.0, at.1));
            }
            DeskSays::Clipboard(text) => (self.tell)(News::Status(ScreenStatus::Clipboard(text))),
            DeskSays::Stopped(why) => (self.tell)(News::Stopped(why)),
            // The hand's.
            DeskSays::Did { .. } | DeskSays::Typed { .. } => {}
            what => {
                match &what {
                    DeskSays::Windows(windows) => self.looks.open(windows),
                    DeskSays::Thumb { window: Some(window), picture } => self.looks.small(*window, picture),
                    _ => {}
                }
                (self.tell)(News::Says(what));
            }
        }
        false
    }
}
