//! Shows the screen to a phone and does what the phone's fingers say.

mod around;
mod ax;
mod change;
pub mod errand;
mod eyes;
mod field;
mod fit;
mod full;
mod hands;
mod menus;
mod own;
mod size;
mod small;
mod stage;
mod typing;
mod windows;

use std::{
    collections::VecDeque,
    pin::{Pin, pin},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use comet_link::{
    link::{Link, Pipe},
    screen::{Caster, Heard},
    shards::Part,
    wire::{App, Area, DeskAsk, DeskDoes, DeskSays, Display, Field, How, Item, Look, Why, Window},
};
use comet_video::{Encoder, Image, Need, Trouble};
use tokio::{
    sync::{Notify, Semaphore, mpsc},
    time::{Instant, sleep_until},
};

pub use around::{Glance, Pasteboard};
pub use eyes::{Screen, ask_to_see, may_see};
/// Gives all windows their own shape back, before this program ends.
pub use fit::restore_all as restore;
pub use hands::{Mac, ask_to_touch, may_touch};
pub use own::hold;
use size::{Sizes, Step};

/// A display or a window while it is being looked at. It stops when dropped.
pub struct View {
    /// Of the pictures, in pixels.
    pub size: (u32, u32),
    /// Of the display or the window, in points.
    pub points: (f64, f64),
    pub display: u32,
    pub displays: Vec<Display>,
    pub window: Option<Window>,
    /// What happens to the window, or on the phone's display.
    pub news: Option<mpsc::UnboundedReceiver<News>>,
    pub held: Box<dyn Send>,
}

/// What happens to a window that is looked at.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// It has another place on the desktop.
    Moved(Area),
    /// It has another size, or is on another display.
    Again,
    /// Its program opened another one, which may have the shape of the phone
    /// if `fit` says so.
    Instead { id: u32, fit: bool },
    /// It was closed, or put away.
    Gone,
    /// These are on the phone's own display now, the front one first.
    Holds(Vec<u32>),
}

/// Why something cannot be looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blind {
    For(Why),
    /// There is no such window.
    Gone,
}

impl From<Why> for Blind {
    fn from(why: Why) -> Self {
        Self::For(why)
    }
}

/// From where the phone counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Display(u32),
    /// The place of a window on the desktop.
    Window(Area),
}

/// Gets each picture, which part of a window it shows, and how much of it is
/// another than before, from 0 to 1.
pub type Take = Arc<dyn Fn(Image, Option<Part>, f32) + Send + Sync>;
pub type Answer<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type Looking = Answer<Result<View, Blind>>;

/// Something that can be looked at. All but `look`, `shape` and `leave` may
/// take a while.
pub trait Eyes: Send + Sync {
    /// `take` gets each picture that differs from the last. `ended` is told
    /// when there will be no more.
    fn look(&self, phone: &str, ask: &DeskAsk, take: Take, ended: Arc<Notify>) -> Looking;
    /// Changes when a display does, so that it has to be looked at anew.
    fn shape(&self, display: u32) -> u64;
    /// Whether it is no wonder that no picture comes: the display sleeps, or
    /// the computer is locked.
    fn rests(&self, _display: u32) -> bool {
        false
    }
    /// Starts anew what records for the system.
    fn mend(&self) {}
    /// What has the keyboard.
    fn field(&self) -> Field {
        Field::default()
    }
    /// The open windows, the front one first.
    fn windows(&self) -> Vec<Window> {
        Vec::new()
    }
    fn apps(&self) -> Vec<App> {
        Vec::new()
    }
    fn locked(&self) -> bool {
        false
    }
    /// A small picture of a window or of the main display: JPEG.
    fn thumb(&self, _window: Option<u32>, _most: (u32, u32)) -> Answer<Vec<u8>> {
        Box::pin(std::future::ready(Vec::new()))
    }
    /// The picture of an application: PNG.
    fn icon(&self, _app: &str, _side: u32) -> Vec<u8> {
        Vec::new()
    }
    fn open(&self, _app: &str) {}
    fn close(&self, _window: u32) {}
    /// Has this window on the display that the phone has of its own, and in
    /// front there.
    fn bring(&self, _phone: &str, _window: u32) {}
    /// Opens an application, and has its window there.
    fn bring_app(&self, _phone: &str, _app: &str) {}
    /// The menu bar that a window has when it is in front.
    fn menus(&self, _window: u32) -> Vec<Item> {
        Vec::new()
    }
    fn pick(&self, _window: u32, _path: &[u32], _title: &str) -> bool {
        false
    }
    /// Sees to it that what the hands do gets to this window.
    fn front(&self, _window: u32) {}
    /// The phone looks at no window any more, nor at a display of its own. If
    /// it is not `sure` it may be back in a moment.
    fn leave(&self, _phone: &str, _sure: bool) {}
}

/// Something that does what it is told.
pub trait Hands: Send {
    fn show(&mut self, spot: Spot);
    fn point(&mut self, x: f64, y: f64);
    fn does(&mut self, what: &DeskDoes);
    fn let_go(&mut self);
}

/// Pictures the encoder works on at once. More would only wait.
const AT_ONCE: u32 = 2;
/// A picture that nothing followed gets better a few times: text shows it.
const POLISH: [u64; 4] = [50, 100, 200, 400];
/// A recording begins with a picture, also of what stands still. When what
/// records for the system is out of order none comes, and nothing says so.
const FIRST: Duration = Duration::from_millis(2500);

struct Eye {
    /// The last picture with what it shows, and when it was taken.
    last: Mutex<(Option<(Image, Option<Part>)>, u32)>,
    /// How much moved since somebody asked.
    moved: Mutex<f32>,
    news: Notify,
}

#[derive(Default)]
struct Sent {
    /// Pictures the phone may have, whether they are small, and what their
    /// encoder calls them.
    tokens: Mutex<VecDeque<(u32, bool, i64)>>,
    busy: AtomicU32,
    done: Notify,
}

/// Pictures of one size. Small ones have their own encoder: so each goes on
/// from what the phone has of its kind, however often they take turns.
struct Layer {
    encoder: Encoder,
    /// Pixels here for one of the whole picture.
    scale: f32,
    /// What the next one builds on.
    need: Need,
    /// Of those that are being encoded.
    asked: Arc<Mutex<VecDeque<(Need, Option<Part>)>>>,
    /// What one that the encoder left out was to build on.
    again: Arc<Mutex<Option<Need>>>,
}

impl Layer {
    fn new(whole: (u32, u32), step: Step, sent: &Arc<Sent>, caster: &Arc<Caster>, meter: &Arc<Meter>) -> Result<Self, Trouble> {
        let small = step.scale < 1.0;
        let size = if small { eyes::fitted(whole, (f64::from(whole.0.max(whole.1)) * step.scale) as u32) } else { whole };
        let asked = Arc::new(Mutex::new(VecDeque::<(Need, Option<Part>)>::new()));
        let again = Arc::new(Mutex::new(None));
        let (caster, sent, meter, asks, left) = (caster.clone(), sent.clone(), meter.clone(), asked.clone(), again.clone());
        let encoder = Encoder::new(size.0, size.1, step.fps, move |picture| {
            let (need, part) = asks.lock().unwrap().pop_front().unwrap_or((Need::Next, None));
            if let Some(picture) = picture {
                if picture.key {
                    *left.lock().unwrap() = None;
                }
                meter.add(picture.data.len());
                let id = caster.show(picture.data, picture.key, picture.fresh, picture.at, part, small);
                if let (Some(id), Some(token)) = (id, picture.token) {
                    let mut tokens = sent.tokens.lock().unwrap();
                    tokens.push_back((id, small, token));
                    if tokens.len() > 240 {
                        tokens.pop_front();
                    }
                }
            } else {
                let mut left = left.lock().unwrap();
                *left = (*left).max(Some(need));
            }
            // Its place is free again, or nothing would ever follow.
            sent.busy.fetch_sub(1, Ordering::Relaxed);
            sent.done.notify_one();
        })?;
        Ok(Self { encoder, scale: size.0 as f32 / whole.0.max(1) as f32, need: Need::Key, asked, again })
    }

    fn encode(&mut self, image: &Image, part: Option<Part>, at: u32) -> Result<(), Trouble> {
        let part = part.map(|part| Part { dots: part.dots * self.scale, ..part });
        let need = std::mem::replace(&mut self.need, Need::Next);
        self.asked.lock().unwrap().push_back((need, part));
        self.encoder.encode(image, need, at)
    }

    /// Whether the last one was left out: another has to take its place.
    fn left_out(&mut self) -> bool {
        let left = self.again.lock().unwrap().take();
        self.need = self.need.max(left.unwrap_or(Need::Next));
        left.is_some()
    }
}

/// What goes out, for the person at the computer to see.
#[derive(Default)]
pub struct Meter {
    wide: AtomicU32,
    high: AtomicU32,
    frames: AtomicU64,
    bytes: AtomicU64,
    what: Mutex<What>,
    end: Notify,
}

/// What a phone sees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum What {
    /// Nothing yet.
    #[default]
    Opening,
    /// Small pictures of the open windows.
    Windows,
    Display,
    /// One window, of the application with this name.
    Window(String),
    /// A display of its own.
    Phone,
}

impl Meter {
    pub fn what(&self) -> What {
        self.what.lock().unwrap().clone()
    }

    pub fn sees(&self, what: What) {
        *self.what.lock().unwrap() = what;
    }

    pub fn size(&self) -> (u32, u32) {
        (self.wide.load(Ordering::Relaxed), self.high.load(Ordering::Relaxed))
    }

    /// Pictures and bytes since the start.
    pub fn sent(&self) -> (u64, u64) {
        (self.frames.load(Ordering::Relaxed), self.bytes.load(Ordering::Relaxed))
    }

    pub fn shows(&self, (wide, high): (u32, u32)) {
        self.wide.store(wide, Ordering::Relaxed);
        self.high.store(high, Ordering::Relaxed);
    }

    /// Whoever sees the screen sees it no longer.
    pub fn end(&self) {
        self.end.notify_waiters();
    }

    pub async fn ended(&self) {
        self.end.notified().await;
    }

    pub fn add(&self, bytes: usize) {
        self.frames.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

pub async fn show(
    link: Link,
    mut ask: DeskAsk,
    pipe: Pipe,
    eyes: Arc<dyn Eyes>,
    mut hands: Box<dyn Hands>,
    paste: Arc<Pasteboard>,
    meter: Arc<Meter>,
) {
    let phone = link.key.clone();
    let (caster, mut heard) = Caster::new(link, pipe, &ask);
    let mut rate = caster.bits();
    let caster = Arc::new(caster);
    ask.fps = ask.fps.clamp(10, 120);
    ask.longest = ask.longest.clamp(640, 5120);
    let _awake = Awake::lit();
    meter.sees(What::Opening);
    let (told, mut tells) = mpsc::unbounded_channel();
    let _around = around::watch(told, paste.clone());
    let ended = meter.ended();
    let mut known = Known::default();
    // It ended because somebody here said so.
    let mut sure = false;
    tokio::select! {
        biased;
        () = ended => {
            sure = true;
            caster.say(DeskSays::Stopped(Why::Ended));
            // It has to get there before the way closes.
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        () = async {
            // What was looked at before a window opened another one.
            let mut back: Vec<Look> = Vec::new();
            let mut was = Look::Whole;
            // So many times no picture came.
            let mut blank = 0;
            loop {
                let own = |look: &Look| matches!(look, Look::Phone { .. });
                if !matches!(ask.look, Look::Window { .. }) {
                    back.clear();
                }
                if matches!(ask.look, Look::Whole | Look::Choose) {
                    // Whoever has a look at what else there is may go back,
                    // and making a display takes a while.
                    eyes.leave(&phone, !(own(&was) && ask.look == Look::Choose));
                }
                was = ask.look;
                // A locked Mac makes no display, and gives no window another
                // shape.
                let shapes = matches!(ask.look, Look::Window { .. } | Look::Phone { .. });
                let waits = shapes && aside(&eyes, |eyes| eyes.locked()).await == Some(true);
                let after = if waits || ask.look == Look::Choose {
                    meter.sees(if waits { What::Opening } else { What::Windows });
                    meter.shows((0, 0));
                    choose(&caster, &mut heard, &eyes, &mut *hands, &paste, &mut tells, &mut known, waits).await
                } else {
                    one(&phone, &caster, &mut heard, &ask, &eyes, &mut *hands, &paste, &meter, &mut tells, &mut rate, &mut known).await
                };
                blank = if matches!(after, After::Blank) { blank + 1 } else { 0 };
                let after = match after {
                    // Once may be chance.
                    After::Blank if blank == 1 => After::Again,
                    After::Blank => {
                        log::error!("desk: macOS records, and no picture comes");
                        if blank == 2 {
                            // An older phone knows only this.
                            caster.say(DeskSays::Stopped(Why::Failed));
                        }
                        After::Stopped(Why::Stuck)
                    }
                    after => after,
                };
                match after {
                    After::Gone => break,
                    After::Show(display) => (ask.display, ask.look) = (Some(display), Look::Whole),
                    After::Look(n, look) => {
                        back.clear();
                        (known.n, ask.look) = (n, look);
                    }
                    After::Instead { id, fit } => {
                        let room = match ask.look {
                            Look::Window { room, .. } => room,
                            _ => None,
                        };
                        back.push(ask.look);
                        // Whoever opens so many has them closed all at once.
                        if back.len() > 8 {
                            back.remove(0);
                        }
                        ask.look = Look::Window { id, room: room.filter(|_| fit) };
                    }
                    After::Closed => {
                        let Look::Window { id, .. } = ask.look else { continue };
                        ask.look = back.pop().unwrap_or_else(|| {
                            caster.say(DeskSays::Gone { window: id });
                            Look::Choose
                        });
                    }
                    After::Again | After::Blank => {}
                    After::Stopped(why) => {
                        caster.say(DeskSays::Stopped(why));
                        // The person may do something about it, or look at
                        // something else.
                        let wait = Instant::now() + Duration::from_secs(2);
                        loop {
                            tokio::select! {
                                () = sleep_until(wait) => break,
                                what = heard.recv() => match what {
                                    None => return,
                                    Some(Heard::Does(DeskDoes::Look { n, look })) => {
                                        back.clear();
                                        (known.n, ask.look) = (n, look);
                                        break;
                                    }
                                    Some(Heard::Does(DeskDoes::Mend)) if blank > 0 => {
                                        aside(&eyes, |eyes| eyes.mend()).await;
                                        blank = 0;
                                        break;
                                    }
                                    Some(_) => {}
                                },
                            }
                        }
                    }
                }
                hands.let_go();
            }
        } => {}
    }
    hands.let_go();
    eyes.leave(&phone, sure);
}

enum After {
    /// The phone is.
    Gone,
    Show(u32),
    /// It asked to look at something else, for the so manieth time.
    Look(u32, Look),
    Instead { id: u32, fit: bool },
    /// The window is no more.
    Closed,
    Again,
    /// No picture came.
    Blank,
    Stopped(Why),
}

/// What the phone was told already.
#[derive(Default)]
struct Known {
    windows: Option<Vec<Window>>,
    apps: Option<Vec<App>>,
    locked: Option<bool>,
    /// The number of the look that it asked for last.
    n: u32,
}

/// Until nobody has to unlock the computer.
async fn unlocked(eyes: &Arc<dyn Eyes>) {
    while aside(eyes, |eyes| eyes.locked()).await == Some(true) {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Something that takes a while, done aside.
async fn aside<T: Send + 'static>(eyes: &Arc<dyn Eyes>, what: impl FnOnce(&dyn Eyes) -> T + Send + 'static) -> Option<T> {
    let eyes = eyes.clone();
    tokio::task::spawn_blocking(move || what(&*eyes)).await.ok()
}

/// Tells what there is to choose from whenever that changes, and whether the
/// computer is locked. `often` for someone who is choosing.
async fn tell(eyes: &Arc<dyn Eyes>, caster: &Caster, known: &mut Known, often: bool) {
    if !caster.chooses() {
        return std::future::pending().await;
    }
    fn news<T: PartialEq + Clone>(known: &mut Option<T>, now: Option<T>) -> Option<T> {
        let now = now.filter(|now| known.as_ref() != Some(now))?;
        *known = Some(now.clone());
        Some(now)
    }
    let mut round = 0_u32;
    loop {
        if let Some(locked) = news(&mut known.locked, aside(eyes, |eyes| eyes.locked()).await) {
            caster.say(DeskSays::Locked(locked));
        }
        if (often || round.is_multiple_of(2))
            && let Some(windows) = news(&mut known.windows, aside(eyes, |eyes| eyes.windows()).await)
        {
            caster.say(DeskSays::Windows(windows));
        }
        if round.is_multiple_of(4)
            && let Some(apps) = news(&mut known.apps, aside(eyes, |eyes| eyes.apps()).await)
        {
            caster.say(DeskSays::Apps(apps));
        }
        round = round.wrapping_add(1);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// What is asked for while the pictures go on.
struct Aside {
    eyes: Arc<dyn Eyes>,
    caster: Arc<Caster>,
    /// The phone, if a display of its own shows: windows open there.
    own: Option<String>,
    /// So many at a time.
    lines: Arc<Semaphore>,
}

impl Aside {
    fn new(eyes: &Arc<dyn Eyes>, caster: &Arc<Caster>, own: Option<&str>) -> Self {
        Self { eyes: eyes.clone(), caster: caster.clone(), own: own.map(str::to_owned), lines: Arc::new(Semaphore::new(3)) }
    }

    /// Does it, if it is one of those, and answers once that is known.
    fn does(&self, what: DeskDoes) {
        let (eyes, lines, own) = (self.eyes.clone(), self.lines.clone(), self.own.clone());
        // The way must close when the phone is gone, whatever is still asked.
        let caster = Arc::downgrade(&self.caster);
        tokio::spawn(async move {
            let _line = lines.acquire().await;
            if caster.strong_count() == 0 {
                return;
            }
            let answer = match what {
                DeskDoes::Thumb { window, wide, high } => {
                    Some(DeskSays::Thumb { window, picture: eyes.thumb(window, (wide, high)).await })
                }
                DeskDoes::Icon { app, side } => {
                    let picture = aside(&eyes, { let app = app.clone(); move |eyes| eyes.icon(&app, side) }).await;
                    Some(DeskSays::Icon { app, picture: picture.unwrap_or_default() })
                }
                DeskDoes::Open { app } => {
                    let opens = aside(&eyes, move |eyes| match own {
                        Some(phone) => eyes.bring_app(&phone, &app),
                        None => eyes.open(&app),
                    });
                    opens.await.and(None)
                }
                DeskDoes::Bring { window } => {
                    let brings = aside(&eyes, move |eyes| match own {
                        Some(phone) => eyes.bring(&phone, window),
                        None => eyes.front(window),
                    });
                    brings.await.and(None)
                }
                DeskDoes::Close { window } => aside(&eyes, move |eyes| eyes.close(window)).await.and(None),
                DeskDoes::Menus { window } => {
                    aside(&eyes, move |eyes| eyes.menus(window)).await.map(|menus| DeskSays::Menus { window, menus })
                }
                DeskDoes::Pick { window, path, title } => {
                    let picked = aside(&eyes, move |eyes| {
                        eyes.front(window);
                        eyes.pick(window, &path, &title)
                    });
                    if picked.await == Some(false) {
                        log::info!("desk: what was chosen from a menu is not there any more");
                    }
                    None
                }
                _ => None,
            };
            if let (Some(answer), Some(caster)) = (answer, caster.upgrade()) {
                caster.say(answer);
            }
        });
    }
}

/// Shows no picture, only what there is to choose from. Or it only `waits`
/// until the computer is not locked any more.
#[expect(clippy::too_many_arguments)]
async fn choose(
    caster: &Arc<Caster>,
    heard: &mut mpsc::UnboundedReceiver<Heard>,
    eyes: &Arc<dyn Eyes>,
    hands: &mut dyn Hands,
    paste: &Pasteboard,
    tells: &mut mpsc::UnboundedReceiver<Glance>,
    known: &mut Known,
    waits: bool,
) -> After {
    let aside = Aside::new(eyes, caster, None);
    let mut telling = pin!(tell(eyes, caster, known, true));
    let mut waiting = pin!(unlocked(eyes));
    loop {
        tokio::select! {
            biased;
            what = heard.recv() => match what {
                None => return After::Gone,
                Some(Heard::Does(DeskDoes::Look { n, look })) if waits || look != Look::Choose => return After::Look(n, look),
                Some(Heard::Does(DeskDoes::Show { display })) => return After::Show(display),
                Some(Heard::Does(DeskDoes::Clipboard(text))) => paste.put(text),
                Some(Heard::Does(what @ DeskDoes::Lock)) => hands.does(&what),
                // Something that was typed on the way out. It goes nowhere.
                Some(Heard::Does(DeskDoes::Type { n, .. })) => caster.say(DeskSays::Typed { n, how: How::Elsewhere }),
                Some(Heard::Does(what)) => aside.does(what),
                Some(_) => {}
            },
            () = &mut telling => {}
            () = &mut waiting, if waits => return After::Again,
            Some(glance) = tells.recv() => if let Glance::Clipboard(text) = glance {
                caster.say(DeskSays::Clipboard(text));
            },
        }
    }
}

async fn field_now(eyes: &Arc<dyn Eyes>) -> Field {
    let eyes = eyes.clone();
    tokio::task::spawn_blocking(move || eyes.field()).await.unwrap_or_default()
}

/// Tells what has the keyboard whenever that changes: text that waited for
/// the way is only for the field it was meant for.
async fn focus(eyes: &Arc<dyn Eyes>, caster: &Caster, tapped: &Notify, spot: &Mutex<Spot>) {
    if !caster.answers() {
        return std::future::pending().await;
    }
    let mut told = None;
    loop {
        let mut now = field_now(eyes).await;
        let spot = *spot.lock().unwrap();
        now.caret = now.caret.and_then(|at| match spot {
            Spot::Display(display) => eyes::inside(display, at.x, at.y).map(|(x, y)| Area { x, y, ..at }),
            Spot::Window(place) => Some(Area { x: at.x - place.x, y: at.y - place.y, ..at }),
        });
        if told.replace(now) != Some(now) {
            caster.say(DeskSays::Field(now));
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(300)) => {}
            // Its program has to hear of the tap first.
            () = tapped.notified() => tokio::time::sleep(Duration::from_millis(60)).await,
        }
    }
}

#[expect(clippy::too_many_arguments)]
async fn one(
    phone: &str,
    caster: &Arc<Caster>,
    heard: &mut mpsc::UnboundedReceiver<Heard>,
    ask: &DeskAsk,
    eyes: &Arc<dyn Eyes>,
    hands: &mut dyn Hands,
    paste: &Pasteboard,
    meter: &Arc<Meter>,
    tells: &mut mpsc::UnboundedReceiver<Glance>,
    rate: &mut u32,
    known: &mut Known,
) -> After {
    let eye = Arc::new(Eye { last: Mutex::new((None, 0)), moved: Mutex::new(0.0), news: Notify::new() });
    let take: Take = {
        // The system may hold on to this when the phone is long gone.
        let (eye, caster) = (eye.clone(), Arc::downgrade(caster));
        Arc::new(move |image, part, moved| {
            let Some(caster) = caster.upgrade() else { return };
            *eye.last.lock().unwrap() = (Some((image, part)), caster.clock());
            let mut most = eye.moved.lock().unwrap();
            *most = most.max(moved);
            drop(most);
            eye.news.notify_one();
        })
    };
    let ended = Arc::new(Notify::new());
    let mut view = match eyes.look(phone, ask, take, ended.clone()).await {
        Ok(view) => view,
        Err(Blind::For(why)) => return After::Stopped(why),
        Err(Blind::Gone) => return After::Closed,
    };
    let shape = eyes.shape(view.display);
    meter.shows(view.size);
    let own = matches!(ask.look, Look::Phone { .. });
    meter.sees(match &view.window {
        Some(window) => What::Window(window.name.clone()),
        None if own => What::Phone,
        None => What::Display,
    });
    // What is done there is meant for this one: on the phone's own display
    // for the one in front.
    let mut window = view.window.as_ref().map(|window| window.id);
    let spot = Mutex::new(view.window.as_ref().map_or(Spot::Display(view.display), |window| Spot::Window(window.place)));
    hands.show(*spot.lock().unwrap());
    let sent = Arc::new(Sent::default());
    let layer = |step: Step| Layer::new(view.size, step, &sent, caster, meter);
    let mut whole = match layer(Step { scale: 1.0, fps: ask.fps }) {
        Ok(whole) => whole,
        Err(trouble) => {
            log::error!("desk: {trouble}");
            return After::Stopped(Why::Failed);
        }
    };
    whole.encoder.set_rate(*rate);
    // Those that go out while much moves, if the way is narrow.
    let mut small: Option<(Step, Layer)> = None;
    let mut is_small = false;
    let mut sizes = Sizes::new(*rate);
    let first = caster.next();
    caster.say(DeskSays::Screen {
        width: view.size.0,
        height: view.size.1,
        wide: view.points.0,
        high: view.points.1,
        display: view.display,
        displays: view.displays.clone(),
        window: view.window.clone(),
        n: known.n,
        first,
    });
    around::again();

    // How often the phone asked to start over without getting anywhere.
    let mut in_vain = 0;
    let mut pending = false;
    let mut polished = POLISH.len();
    let mut next = Instant::now();
    let mut not_before = Instant::now();
    let mut look = tokio::time::interval(Duration::from_millis(500));
    let tapped = Notify::new();
    let mut focusing = pin!(focus(eyes, caster, &tapped, &spot));
    let mut telling = pin!(tell(eyes, caster, known, false));
    let aside = Aside::new(eyes, caster, own.then_some(phone));
    let mut in_front = Instant::now();
    let mut first_by = Some(Instant::now() + FIRST);
    loop {
        // A picture waits here until the way is free, and is then the newest.
        let now = Instant::now();
        let step = Some(sizes.step(now)).filter(|step| step.scale < 1.0 && caster.chooses());
        // Two encoders are not equally quick: one follows the other only when
        // that is done, or an old picture would come last.
        let turns = is_small != step.is_some();
        let anew = step.filter(|step| small.as_ref().is_none_or(|(made, _)| made != step));
        let free = sent.busy.load(Ordering::Relaxed) < if turns || anew.is_some() { 1 } else { AT_ONCE };
        if pending && free && caster.is_free() && now >= not_before {
            let (image, at) = eye.last.lock().unwrap().clone();
            if let Some((image, part)) = image {
                // Polishing takes no time that counts as the way's.
                let at = if polished > 0 { caster.clock() } else { at };
                if let Some(step) = anew {
                    match layer(step) {
                        Ok(made) => {
                            made.encoder.set_rate(*rate);
                            // What the one before called its pictures says
                            // nothing to this one.
                            sent.tokens.lock().unwrap().retain(|(_, small, _)| !small);
                            small = Some((step, made));
                        }
                        Err(trouble) => {
                            log::warn!("desk: {trouble}");
                            return After::Again;
                        }
                    }
                }
                let to = match &mut small {
                    Some((_, small)) if step.is_some() => small,
                    _ => &mut whole,
                };
                if turns {
                    // Of its last ones the phone may have missed some.
                    to.need = to.need.max(Need::Fresh);
                    is_small = step.is_some();
                }
                sent.busy.fetch_add(1, Ordering::Relaxed);
                if let Err(trouble) = to.encode(&image, part, at) {
                    // After sleep the chip starts anew.
                    log::warn!("desk: {trouble}");
                    return After::Again;
                }
                if let Some(step) = step {
                    not_before = now + Duration::from_secs(1) / step.fps * 9 / 10;
                }
                pending = false;
                next = Instant::now() + Duration::from_millis(POLISH.get(polished).copied().unwrap_or(3_600_000));
            }
        }
        tokio::select! {
            biased;
            what = heard.recv() => match what {
                None => return After::Gone,
                Some(Heard::Has(id)) => {
                    let mut tokens = sent.tokens.lock().unwrap();
                    in_vain = 0;
                    while let Some(&(first, was_small, token)) = tokens.front().filter(|(first, ..)| id.wrapping_sub(*first) < u32::MAX / 2) {
                        if first == id {
                            match &mut small {
                                Some((_, small)) if was_small => small.encoder.has(token),
                                _ if was_small => {}
                                _ => whole.encoder.has(token),
                            }
                        }
                        tokens.pop_front();
                    }
                }
                Some(Heard::Fresh) => {
                    in_vain += 1;
                    let need = if in_vain > 3 { Need::Key } else { Need::Fresh };
                    // The other kind has none either then.
                    for to in small.iter_mut().map(|(_, small)| small).chain([&mut whole]) {
                        to.need = to.need.max(need);
                    }
                    pending = true;
                }
                Some(Heard::Rate(bits)) => {
                    *rate = bits;
                    whole.encoder.set_rate(bits);
                    if let Some((_, small)) = &small {
                        small.encoder.set_rate(bits);
                    }
                    sizes.carries(bits, Instant::now());
                }
                Some(Heard::Pointer { x, y }) => hands.point(x, y),
                Some(Heard::Does(DeskDoes::Show { display })) => return After::Show(display),
                Some(Heard::Does(DeskDoes::Look { n, look })) => return After::Look(n, look),
                Some(Heard::Does(DeskDoes::Clipboard(text))) => paste.put(text),
                Some(Heard::Does(DeskDoes::Mend)) => {
                    // Not while it works: others may record, too.
                    if first_by.is_some() && eye.last.lock().unwrap().0.is_none() {
                        self::aside(eyes, |eyes| eyes.mend()).await;
                        return After::Again;
                    }
                }
                Some(Heard::Does(what)) => match what {
                    // Another window came up while the finger was on its way.
                    DeskDoes::Tap { tap, seen: Some(seen), .. } if seen.wrapping_sub(first) > u32::MAX / 2 => {
                        caster.say(DeskSays::Did { tap, how: How::Late });
                    }
                    DeskDoes::Tap { tap, .. } => {
                        front(eyes, window, &mut in_front, true).await;
                        hands.does(&what);
                        tapped.notify_one();
                        caster.say(DeskSays::Did { tap, how: How::Done });
                    }
                    DeskDoes::Open { .. } | DeskDoes::Close { .. } | DeskDoes::Thumb { .. } | DeskDoes::Icon { .. } => aside.does(what),
                    DeskDoes::Menus { .. } | DeskDoes::Pick { .. } | DeskDoes::Bring { .. } => aside.does(what),
                    DeskDoes::Lock => hands.does(&what),
                    DeskDoes::Type { run, n, field, stale, .. } => {
                        let how = match typing::of(phone, |typing| typing.known(run, n)) {
                            Some(how) => how,
                            None => {
                                let there = !stale || {
                                    let now = field_now(eyes).await.id;
                                    now != 0 && now == field
                                };
                                if there {
                                    front(eyes, window, &mut in_front, false).await;
                                    hands.does(&what);
                                }
                                let how = if there { How::Done } else { How::Elsewhere };
                                typing::of(phone, |typing| typing.note(n, how));
                                how
                            }
                        };
                        caster.say(DeskSays::Typed { n, how });
                    }
                    what => {
                        // What was pressed ends where it began.
                        if !matches!(what, DeskDoes::Press { down: false, .. } | DeskDoes::Key { down: false, .. }) {
                            front(eyes, window, &mut in_front, matches!(what, DeskDoes::Press { .. })).await;
                        }
                        hands.does(&what);
                    }
                },
            },
            () = &mut focusing => {}
            () = &mut telling => {}
            Some(news) = next_of(&mut view.news) => match news {
                News::Moved(place) => {
                    *spot.lock().unwrap() = Spot::Window(place);
                    hands.show(Spot::Window(place));
                }
                News::Again => return After::Again,
                News::Instead { id, fit } => return After::Instead { id, fit },
                News::Gone => return After::Closed,
                News::Holds(windows) => {
                    window = windows.first().copied();
                    caster.say(DeskSays::Holds(windows));
                }
            },
            () = eye.news.notified() => {
                sizes.changed(std::mem::take(&mut *eye.moved.lock().unwrap()), Instant::now());
                pending = true;
                polished = 0;
            }
            () = sent.done.notified() => {
                // The newest one takes the place of one that was left out:
                // on a screen that stands still nothing else would come.
                let left = [whole.left_out(), small.as_mut().is_some_and(|(_, small)| small.left_out())];
                if left[usize::from(is_small)] {
                    pending = true;
                    not_before = not_before.max(Instant::now() + Duration::from_millis(12));
                }
            }
            // The way gets free without a word.
            () = tokio::time::sleep(Duration::from_millis(1)), if pending => {}
            () = sleep_until(next), if !pending && polished < POLISH.len() => {
                polished += 1;
                pending = true;
            }
            // It stands still: now all of it can be seen.
            () = sleep_until(sizes.calm().unwrap_or(now)), if is_small && !pending => {
                pending = true;
                polished = 0;
            }
            Some(glance) = tells.recv() => match glance {
                Glance::Cursor(cursor) => caster.say(cursor),
                Glance::Clipboard(text) => caster.say(DeskSays::Clipboard(text)),
                Glance::Pointer(x, y) => {
                    // Where all fits the phone it shows no pointer.
                    if view.window.is_none()
                        && !own
                        && let Some((x, y)) = eyes::inside(view.display, x, y)
                    {
                        caster.say(DeskSays::Pointer { x, y });
                    }
                }
            },
            () = ended.notified() => {
                return if eyes.shape(view.display) == shape { After::Stopped(Why::Failed) } else { After::Again };
            }
            _ = look.tick() => {
                if eyes.shape(view.display) != shape {
                    return After::Again;
                }
                if first_by.is_some_and(|by| Instant::now() > by) {
                    first_by = None;
                    if eye.last.lock().unwrap().0.is_none() {
                        let display = view.display;
                        if self::aside(eyes, move |eyes| eyes.rests(display)).await != Some(true) {
                            return After::Blank;
                        }
                        first_by = Some(Instant::now() + FIRST);
                    }
                }
            }
        }
    }
}

async fn next_of(news: &mut Option<mpsc::UnboundedReceiver<News>>) -> Option<News> {
    match news {
        Some(news) => news.recv().await,
        None => std::future::pending().await,
    }
}

/// Sees to it that the window is in front. What only goes on, like
/// scrolling, does not ask each time.
async fn front(eyes: &Arc<dyn Eyes>, window: Option<u32>, last: &mut Instant, always: bool) {
    let Some(window) = window else { return };
    if always || last.elapsed() >= Duration::from_millis(250) {
        aside(eyes, move |eyes| eyes.front(window)).await;
        *last = Instant::now();
    }
}

/// Keeps the computer from sleeping for as long as it lives.
pub struct Awake(Option<std::process::Child>);

impl Awake {
    /// The display too, for someone who looks at it from afar.
    fn lit() -> Self {
        // Wakes it, and holds it for as long as this process or the look lasts.
        let _ = std::process::Command::new("/usr/bin/caffeinate").args(["-u", "-t", "1"]).spawn().map(reap);
        Self::with("-di")
    }

    /// The display may go dark.
    pub fn up() -> Self {
        Self::with("-i")
    }

    fn with(what: &str) -> Self {
        let mine = std::process::id().to_string();
        Self(std::process::Command::new("/usr/bin/caffeinate").args([what, "-w", &mine]).spawn().ok())
    }
}

fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || child.wait());
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            reap(child);
        }
    }
}
