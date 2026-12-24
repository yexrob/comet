//! Shows the screen to a phone and does what the phone's fingers say.

mod around;
mod eyes;
mod hands;

use std::{
    collections::VecDeque,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use comet_link::{
    link::{Link, Pipe},
    screen::{Caster, Heard},
    wire::{DeskAsk, DeskDoes, DeskSays, Display, Why},
};
use comet_video::{Encoder, Image, Need};
use tokio::{
    sync::{Notify, mpsc},
    time::{Instant, sleep_until},
};

pub use around::{Glance, Pasteboard};
pub use eyes::{Screen, ask_to_see, may_see};
pub use hands::{Mac, ask_to_touch, may_touch};

/// A display while it is being looked at. It stops when dropped.
pub struct View {
    /// Of the pictures, in pixels.
    pub size: (u32, u32),
    /// Of the display, in points.
    pub points: (f64, f64),
    pub display: u32,
    pub displays: Vec<Display>,
    pub held: Box<dyn Send>,
}

pub type Take = Arc<dyn Fn(Image) + Send + Sync>;
pub type Looking = Pin<Box<dyn Future<Output = Result<View, Why>> + Send>>;

/// Something that can be looked at.
pub trait Eyes: Send + Sync {
    /// `take` gets each picture that differs from the last. `ended` is told
    /// when there will be no more.
    fn look(&self, ask: &DeskAsk, take: Take, ended: Arc<Notify>) -> Looking;
    /// Changes when a display does, so that it has to be looked at anew.
    fn shape(&self, display: u32) -> u64;
}

/// Something that does what it is told.
pub trait Hands: Send {
    fn show(&mut self, display: u32);
    fn point(&mut self, x: f64, y: f64);
    fn does(&mut self, what: &DeskDoes);
    fn let_go(&mut self);
}

/// Pictures the encoder works on at once. More would only wait.
const AT_ONCE: u32 = 2;
/// A picture that nothing followed gets better a few times: text shows it.
const POLISH: [u64; 4] = [50, 100, 200, 400];

struct Eye {
    /// The last picture, and when it was taken.
    last: Mutex<(Option<Image>, u32)>,
    news: Notify,
}

struct Sent {
    /// Pictures the phone may have, with what the encoder calls them.
    tokens: Mutex<VecDeque<(u32, i64)>>,
    busy: AtomicU32,
    done: Notify,
    /// What a picture that the encoder left out was to build on.
    again: Mutex<Option<Need>>,
}

/// What goes out, for the person at the computer to see.
#[derive(Default)]
pub struct Meter {
    wide: AtomicU32,
    high: AtomicU32,
    frames: AtomicU64,
    bytes: AtomicU64,
    end: Notify,
}

impl Meter {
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
    let (caster, mut heard) = Caster::new(link, pipe);
    let caster = Arc::new(caster);
    ask.fps = ask.fps.clamp(10, 120);
    ask.longest = ask.longest.clamp(640, 5120);
    let mut rate = 8_000_000;
    let _awake = Awake::lit();
    let (told, mut tells) = mpsc::unbounded_channel();
    let _around = around::watch(told, paste.clone());
    let ended = meter.ended();
    tokio::select! {
        biased;
        () = ended => {
            caster.say(DeskSays::Stopped(Why::Ended));
            // It has to get there before the way closes.
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        () = async {
            loop {
                match one(&caster, &mut heard, &ask, &*eyes, &mut *hands, &paste, &meter, &mut tells, &mut rate).await {
                    After::Gone => break,
                    After::Show(display) => ask.display = Some(display),
                    After::Again => {}
                    After::Stopped(why) => {
                        caster.say(DeskSays::Stopped(why));
                        // The person may do something about it.
                        let wait = Instant::now() + Duration::from_secs(2);
                        loop {
                            tokio::select! {
                                () = sleep_until(wait) => break,
                                what = heard.recv() => if what.is_none() { return },
                            }
                        }
                    }
                }
                hands.let_go();
            }
        } => {}
    }
    hands.let_go();
}

enum After {
    Gone,
    Show(u32),
    Again,
    Stopped(Why),
}

#[expect(clippy::too_many_arguments)]
async fn one(
    caster: &Arc<Caster>,
    heard: &mut mpsc::UnboundedReceiver<Heard>,
    ask: &DeskAsk,
    eyes: &dyn Eyes,
    hands: &mut dyn Hands,
    paste: &Pasteboard,
    meter: &Arc<Meter>,
    tells: &mut mpsc::UnboundedReceiver<Glance>,
    rate: &mut u32,
) -> After {
    let eye = Arc::new(Eye { last: Mutex::new((None, 0)), news: Notify::new() });
    let take: Take = {
        let (eye, caster) = (eye.clone(), caster.clone());
        Arc::new(move |image| {
            *eye.last.lock().unwrap() = (Some(image), caster.clock());
            eye.news.notify_one();
        })
    };
    let ended = Arc::new(Notify::new());
    let view = match eyes.look(ask, take, ended.clone()).await {
        Ok(view) => view,
        Err(why) => return After::Stopped(why),
    };
    let shape = eyes.shape(view.display);
    meter.shows(view.size);
    hands.show(view.display);
    let sent = Arc::new(Sent { tokens: Mutex::default(), busy: AtomicU32::new(0), done: Notify::new(), again: Mutex::new(None) });
    let asked = Arc::new(Mutex::new(VecDeque::new()));
    let encoder = {
        let (caster, sent, meter, asked) = (caster.clone(), sent.clone(), meter.clone(), asked.clone());
        Encoder::new(view.size.0, view.size.1, ask.fps, move |picture| {
            let need = asked.lock().unwrap().pop_front().unwrap_or(Need::Next);
            let Some(picture) = picture else {
                // Its place is free again, or nothing would ever follow.
                let mut again = sent.again.lock().unwrap();
                *again = (*again).max(Some(need));
                drop(again);
                sent.busy.fetch_sub(1, Ordering::Relaxed);
                sent.done.notify_one();
                return;
            };
            if picture.key {
                *sent.again.lock().unwrap() = None;
            }
            meter.add(picture.data.len());
            let id = caster.show(picture.data, picture.key, picture.fresh, picture.at);
            if let (Some(id), Some(token)) = (id, picture.token) {
                let mut tokens = sent.tokens.lock().unwrap();
                tokens.push_back((id, token));
                if tokens.len() > 240 {
                    tokens.pop_front();
                }
            }
            sent.busy.fetch_sub(1, Ordering::Relaxed);
            sent.done.notify_one();
        })
    };
    let mut encoder = match encoder {
        Ok(encoder) => encoder,
        Err(trouble) => {
            log::error!("desk: {trouble}");
            return After::Stopped(Why::Failed);
        }
    };
    encoder.set_rate(*rate);
    caster.say(DeskSays::Screen {
        width: view.size.0,
        height: view.size.1,
        wide: view.points.0,
        high: view.points.1,
        display: view.display,
        displays: view.displays.clone(),
    });
    around::again();

    let mut need = Need::Key;
    // How often the phone asked to start over without getting anywhere.
    let mut in_vain = 0;
    let mut pending = false;
    let mut polished = POLISH.len();
    let mut next = Instant::now();
    let mut not_before = Instant::now();
    let mut look = tokio::time::interval(Duration::from_millis(500));
    loop {
        // A picture waits here until the way is free, and is then the newest.
        let free = sent.busy.load(Ordering::Relaxed) < AT_ONCE && caster.is_free() && Instant::now() >= not_before;
        if pending && free {
            let (image, at) = eye.last.lock().unwrap().clone();
            if let Some(image) = image {
                // Polishing takes no time that counts as the way's.
                let at = if polished > 0 { caster.clock() } else { at };
                sent.busy.fetch_add(1, Ordering::Relaxed);
                asked.lock().unwrap().push_back(need);
                if let Err(trouble) = encoder.encode(&image, need, at) {
                    // After sleep the chip starts anew.
                    log::warn!("desk: {trouble}");
                    return After::Again;
                }
                need = Need::Next;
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
                    while let Some(&(first, token)) = tokens.front().filter(|(first, _)| id.wrapping_sub(*first) < u32::MAX / 2) {
                        if first == id {
                            encoder.has(token);
                        }
                        tokens.pop_front();
                    }
                }
                Some(Heard::Fresh) => {
                    in_vain += 1;
                    need = if in_vain > 3 || need == Need::Key { Need::Key } else { Need::Fresh };
                    pending = true;
                }
                Some(Heard::Rate(bits)) => {
                    *rate = bits;
                    encoder.set_rate(bits);
                }
                Some(Heard::Pointer { x, y }) => hands.point(x, y),
                Some(Heard::Does(DeskDoes::Show { display })) => return After::Show(display),
                Some(Heard::Does(DeskDoes::Clipboard(text))) => paste.put(text),
                Some(Heard::Does(what)) => hands.does(&what),
            },
            () = eye.news.notified() => {
                pending = true;
                polished = 0;
            }
            () = sent.done.notified() => {
                // The newest one takes the place of one that was left out:
                // on a screen that stands still nothing else would come.
                if let Some(left) = sent.again.lock().unwrap().take() {
                    need = need.max(left);
                    pending = true;
                    not_before = Instant::now() + Duration::from_millis(12);
                }
            }
            // The way gets free without a word.
            () = tokio::time::sleep(Duration::from_millis(1)), if pending => {}
            () = sleep_until(next), if !pending && polished < POLISH.len() => {
                polished += 1;
                pending = true;
            }
            Some(glance) = tells.recv() => match glance {
                Glance::Cursor(cursor) => caster.say(cursor),
                Glance::Clipboard(text) => caster.say(DeskSays::Clipboard(text)),
                Glance::Pointer(x, y) => {
                    if let Some((x, y)) = eyes::inside(view.display, x, y) {
                        caster.say(DeskSays::Pointer { x, y });
                    }
                }
            },
            () = ended.notified() => {
                return if eyes.shape(view.display) == shape { After::Stopped(Why::Failed) } else { After::Again };
            }
            _ = look.tick() => if eyes.shape(view.display) != shape {
                return After::Again;
            },
        }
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
