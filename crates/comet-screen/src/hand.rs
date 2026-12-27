//! What is done here to a computer's screen, and whether it goes out. While
//! no picture comes nobody sees what a tap would hit: taps and keys are
//! dropped then, and not kept for later. Only what is typed waits.

use std::time::{Duration, Instant};

use comet_core::rfb::{ScreenInput, strokes};
use comet_link::wire::{Button, DeskDoes, DeskSays, Field, How};

use crate::{
    drafts::{Draft, Drafts},
    film::News,
    scroll::Fling,
};

/// In points of the display.
type Point = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Point(Point),
    Does(DeskDoes),
    Tap { tap: u32, at: Point, button: Button, clicks: u32 },
    Scroll { at: Point, by: Point },
    /// That was all the scrolling for now.
    Settle,
}

const BUTTONS: [(u8, Button); 3] = [(1, Button::Left), (2, Button::Middle), (4, Button::Right)];
/// After so long without any, scrolling is over.
const PAUSE: Duration = Duration::from_millis(80);

#[derive(Default)]
pub struct Hand {
    /// For the computer, in order.
    pub out: Vec<Out>,
    /// For the page.
    pub news: Vec<News>,
    /// The display that was asked for last.
    pub display: Option<u32>,
    /// The computer says what became of taps and text. An older one does not.
    answers: bool,
    /// The picture is one of now.
    open: bool,
    /// Where the pointer is here, and where the computer has it.
    at: Point,
    there: Point,
    /// Buttons that are down here, and those of them the computer was not
    /// told of.
    held: u8,
    untold: u8,
    /// Keys the computer has down.
    keys: Vec<u32>,
    last: Option<(u8, Instant, Point)>,
    clicks: u32,
    /// What scrolls by itself, and how far it has.
    fling: Option<(Fling, Point)>,
    scrolled: Option<Instant>,
    /// Taps so far, and the numbers of those without an answer.
    taps: u32,
    unsure: Vec<u32>,
    field: Field,
    drafts: Drafts,
    /// As the page has it.
    draft: Draft,
}

impl Hand {
    /// `scale`: the points that a pixel of the picture takes.
    pub fn does(&mut self, input: ScreenInput, scale: Point, now: Instant) {
        let place = |x: i32, y: i32| (f64::from(x) * scale.0, f64::from(y) * scale.1);
        match input {
            ScreenInput::Pointer { x, y, buttons } => {
                self.goes(place(x, y));
                self.holds(buttons, now);
            }
            ScreenInput::Tap { x, y, button } => {
                self.goes(place(x, y));
                self.tap(button, now);
            }
            ScreenInput::Key { down, sym } => self.key(sym, down),
            ScreenInput::Type { gone, text } => {
                if self.open && !self.answers && !self.drafts.keeps() {
                    return self.strikes(gone, &text);
                }
                self.drafts.typed(gone, &text, self.field);
                self.say(false);
            }
            // An older computer only knows keys, and those cannot wait.
            ScreenInput::Kept { goes: true } if !self.open && !self.answers => {}
            ScreenInput::Kept { goes } => {
                let (text, secret) = self.drafts.take();
                if goes && !self.answers {
                    self.strikes(0, &text);
                } else if goes && !text.is_empty() {
                    self.drafts.typed(0, &text, Field { secret: secret || self.field.secret, ..self.field });
                    self.say(false);
                }
            }
            ScreenInput::Wheel { dx, dy } if self.open => {
                self.fling = None;
                self.scrolled = Some(now);
                self.out.push(Out::Scroll { at: self.at, by: (f64::from(dx), f64::from(dy)) });
            }
            ScreenInput::Fling { dx, dy } if self.open => {
                self.fling = Some((Fling::new((f64::from(dx), f64::from(dy)), now), (0.0, 0.0)));
            }
            ScreenInput::Halt => self.stops(),
            ScreenInput::Clipboard(text) if self.open => self.out.push(Out::Does(DeskDoes::Clipboard(text))),
            ScreenInput::Show(display) => {
                self.display = Some(display);
                self.out.push(Out::Does(DeskDoes::Show { display }));
            }
            // What it does to a window nobody sees is not what was meant.
            ScreenInput::Ask(DeskDoes::Pick { .. } | DeskDoes::Close { .. }) if !self.open => self.news.push(News::Missed),
            ScreenInput::Ask(what) => self.out.push(Out::Does(what)),
            ScreenInput::Wheel { .. } | ScreenInput::Fling { .. } | ScreenInput::Clipboard(_) | ScreenInput::Look(..) => {}
        }
        self.told();
    }

    fn goes(&mut self, to: Point) {
        self.at = to;
        if self.open && self.there != to {
            self.there = to;
            self.out.push(Out::Point(to));
        }
    }

    fn holds(&mut self, buttons: u8, now: Instant) {
        let changed = std::mem::replace(&mut self.held, buttons) ^ buttons;
        for (bit, button) in BUTTONS.into_iter().filter(|(bit, _)| changed & bit != 0) {
            let down = buttons & bit != 0;
            if down && !self.open {
                self.untold |= bit;
                continue;
            }
            if down {
                self.count(bit, now);
            } else if self.untold & bit != 0 {
                self.untold &= !bit;
                continue;
            }
            // Dragged on without a picture: it is dropped where it was seen.
            let (x, y) = self.there;
            self.out.push(Out::Does(DeskDoes::Press { x, y, button, down, clicks: self.clicks.max(1) }));
        }
    }

    fn tap(&mut self, button: u8, now: Instant) {
        if !self.open {
            return self.news.push(News::Missed);
        }
        let Some((bit, button)) = BUTTONS.into_iter().find(|(bit, _)| *bit == button) else { return };
        self.count(bit, now);
        self.taps += 1;
        if self.answers {
            self.unsure.push(self.taps);
        }
        self.out.push(Out::Tap { tap: self.taps, at: self.at, button, clicks: self.clicks });
    }

    /// A finger is less exact than a mouse, and slower.
    fn count(&mut self, bit: u8, now: Instant) {
        let again = self.last.is_some_and(|(last, at, (x, y))| {
            last == bit && now - at < Duration::from_millis(450) && (x - self.at.0).hypot(y - self.at.1) < 12.0
        });
        self.clicks = if again { self.clicks % 3 + 1 } else { 1 };
        self.last = Some((bit, now, self.at));
    }

    fn key(&mut self, keysym: u32, down: bool) {
        if down && self.open {
            self.keys.push(keysym);
        } else if !down && self.keys.contains(&keysym) {
            self.keys.retain(|k| *k != keysym);
        } else {
            return;
        }
        self.out.push(Out::Does(DeskDoes::Key { keysym, down }));
    }

    /// Types it on a computer that knows only keys.
    fn strikes(&mut self, gone: u32, text: &str) {
        for sym in strokes(gone, text) {
            self.key(sym, true);
            self.key(sym, false);
        }
    }

    fn say(&mut self, stale: bool) {
        if self.open {
            self.out.extend(self.drafts.send(stale).into_iter().map(Out::Does));
        }
    }

    fn stops(&mut self) {
        let (fling, scrolled) = (self.fling.take(), self.scrolled.take());
        if fling.is_some() || scrolled.is_some() {
            self.out.push(Out::Settle);
        }
    }

    /// Something goes on without a hand: [`Hand::tick`] wants to be called.
    pub fn busy(&self) -> bool {
        self.fling.is_some() || self.scrolled.is_some()
    }

    pub fn tick(&mut self, now: Instant) {
        let mut over = self.scrolled.is_some_and(|at| now - at > PAUSE);
        if let Some((fling, went)) = &mut self.fling {
            let far = fling.far(now);
            let by = (far.0 - went.0, far.1 - went.1);
            *went = far;
            over = fling.over(now);
            self.out.push(Out::Scroll { at: self.at, by });
        }
        if over {
            self.stops();
        }
    }

    /// A picture of now is there.
    pub fn opens(&mut self) {
        if std::mem::replace(&mut self.open, true) {
            return;
        }
        self.goes(self.at);
        if self.answers {
            self.say(true);
        } else {
            self.drafts.keep();
        }
        self.told();
    }

    /// The picture is not one of now any more.
    pub fn closes(&mut self) {
        self.open = false;
        self.stops();
        self.told();
    }

    /// Another showing begins. The computer has let go of all that was held,
    /// and what it did not answer by now it never will.
    pub fn anew(&mut self, answers: bool) {
        self.closes();
        self.out.clear();
        self.answers = answers;
        self.untold = self.held;
        self.keys.clear();
        if !std::mem::take(&mut self.unsure).is_empty() {
            self.news.push(News::Missed);
        }
        self.drafts.again();
    }

    pub fn hears(&mut self, what: &DeskSays) {
        match what {
            // Whoever moved it: scrolling happens where it is.
            DeskSays::Pointer { x, y } => (self.at, self.there) = ((*x, *y), (*x, *y)),
            DeskSays::Did { tap, how } => {
                let before = self.unsure.len();
                self.unsure.retain(|t| t != tap);
                if self.unsure.len() < before {
                    self.news.push(if *how == How::Done { News::Hit } else { News::Missed });
                }
            }
            DeskSays::Typed { n, how } => self.drafts.heard(*n, *how),
            DeskSays::Field(field) => self.field = *field,
            _ => {}
        }
        self.told();
    }

    fn told(&mut self) {
        let now = self.drafts.shown(!self.open);
        if now != self.draft {
            self.draft = now.clone();
            self.news.push(News::Draft(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::Waits;

    const ENTER: u32 = 0xff0d;

    /// A hand over a computer that shows its screen, two points to a pixel.
    struct Stage {
        hand: Hand,
        start: Instant,
        ms: u64,
    }

    impl Stage {
        fn new(answers: bool) -> Self {
            let mut stage = Self { hand: Hand::default(), start: Instant::now(), ms: 0 };
            stage.hand.anew(answers);
            stage.hand.opens();
            stage
        }

        fn now(&self) -> Instant {
            self.start + Duration::from_millis(self.ms)
        }

        /// What goes out for it.
        fn does(&mut self, input: ScreenInput) -> Vec<Out> {
            self.hand.does(input, (2.0, 2.0), self.now());
            std::mem::take(&mut self.hand.out)
        }

        fn types(&mut self, text: &str) -> Vec<Out> {
            self.does(ScreenInput::Type { gone: 0, text: text.into() })
        }

        fn point(&mut self, x: i32, y: i32, buttons: u8) -> Vec<Out> {
            self.does(ScreenInput::Pointer { x, y, buttons })
        }

        fn opens(&mut self) -> Vec<Out> {
            self.hand.opens();
            std::mem::take(&mut self.hand.out)
        }

        fn news(&mut self) -> Vec<News> {
            std::mem::take(&mut self.hand.news)
        }
    }

    fn press(at: Point, down: bool, clicks: u32) -> Out {
        Out::Does(DeskDoes::Press { x: at.0, y: at.1, button: Button::Left, down, clicks })
    }

    fn key(keysym: u32, down: bool) -> Out {
        Out::Does(DeskDoes::Key { keysym, down })
    }

    fn draft(text: &str, waits: Waits) -> News {
        News::Draft(Draft { text: text.into(), waits })
    }

    /// Of the text that goes out: whether it is stale, and how it reads.
    fn typed(out: &[Out]) -> Vec<(bool, &str)> {
        out.iter()
            .filter_map(|out| match out {
                Out::Does(DeskDoes::Type { stale, text, .. }) => Some((*stale, text.as_str())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn quick_taps_at_one_place_count_up() {
        let mut stage = Stage::new(true);
        let mut tap = |x, ms| {
            stage.ms = ms;
            match stage.does(ScreenInput::Tap { x, y: 5, button: 1 }).pop() {
                Some(Out::Tap { tap, at, button: Button::Left, clicks }) => (tap, at.0, clicks),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(tap(5, 0), (1, 10.0, 1));
        assert_eq!(tap(8, 200), (2, 16.0, 2));
        assert_eq!(tap(8, 400), (3, 16.0, 3));
        assert_eq!(tap(80, 500), (4, 160.0, 1));
        assert_eq!(tap(80, 1500), (5, 160.0, 1));
    }

    #[test]
    fn a_button_is_pressed_where_the_pointer_went() {
        let mut stage = Stage::new(true);
        assert_eq!(stage.point(5, 5, 1), [Out::Point((10.0, 10.0)), press((10.0, 10.0), true, 1)]);
        assert_eq!(stage.point(5, 6, 1), [Out::Point((10.0, 12.0))]);
        assert_eq!(stage.point(5, 6, 0), [press((10.0, 12.0), false, 1)]);
    }

    #[test]
    fn without_a_picture_nothing_is_done_now_or_later() {
        let mut stage = Stage::new(true);
        assert_eq!(stage.does(ScreenInput::Key { down: true, sym: ENTER }), [key(ENTER, true)]);
        stage.hand.closes();
        // What is down there already is let go of.
        assert_eq!(stage.does(ScreenInput::Key { down: false, sym: ENTER }), [key(ENTER, false)]);
        for input in [
            ScreenInput::Pointer { x: 7, y: 7, buttons: 1 },
            ScreenInput::Pointer { x: 9, y: 9, buttons: 0 },
            ScreenInput::Key { down: true, sym: ENTER },
            ScreenInput::Key { down: false, sym: ENTER },
            ScreenInput::Wheel { dx: 0.0, dy: 9.0 },
            ScreenInput::Fling { dx: 0.0, dy: 9.0 },
            ScreenInput::Clipboard("a".into()),
        ] {
            assert_eq!(stage.does(input), []);
        }
        assert!(!stage.hand.busy());
        assert_eq!(stage.news(), []);
        // A tap and what is chosen from a menu are told of.
        for input in [ScreenInput::Tap { x: 1, y: 1, button: 1 }, ScreenInput::Ask(DeskDoes::Close { window: 1 })] {
            assert_eq!((stage.does(input), stage.news()), (vec![], vec![News::Missed]));
        }
        let ask = DeskDoes::Menus { window: 1 };
        assert_eq!(stage.does(ScreenInput::Ask(ask.clone())), [Out::Does(ask)]);
        stage.point(9, 9, 0);
        // Only the pointer is where it was left.
        assert_eq!(stage.opens(), [Out::Point((18.0, 18.0))]);
        assert_eq!(stage.news(), []);
    }

    #[test]
    fn what_is_held_is_let_go_where_it_was_seen() {
        let mut stage = Stage::new(true);
        stage.point(5, 5, 1);
        stage.hand.closes();
        assert_eq!(stage.point(50, 50, 1), []);
        assert_eq!(stage.point(50, 50, 0), [press((10.0, 10.0), false, 1)]);
        // With a new showing the computer has let go itself.
        stage.opens();
        stage.point(5, 5, 1);
        stage.hand.anew(true);
        stage.opens();
        assert_eq!(stage.point(6, 6, 1), [Out::Point((12.0, 12.0))]);
        assert_eq!(stage.point(6, 6, 0), []);
        stage.ms = 1000;
        assert_eq!(stage.point(6, 6, 1), [press((12.0, 12.0), true, 1)]);
    }

    #[test]
    fn a_tap_nobody_answered_for_is_told_of() {
        let mut stage = Stage::new(true);
        let tap = ScreenInput::Tap { x: 1, y: 1, button: 1 };
        for _ in 0..5 {
            stage.does(tap.clone());
        }
        stage.hand.hears(&DeskSays::Did { tap: 1, how: How::Done });
        assert_eq!(stage.news(), [News::Hit]);
        stage.hand.hears(&DeskSays::Did { tap: 2, how: How::Late });
        assert_eq!(stage.news(), [News::Missed]);
        // An answer may take a while, whether pictures come or not.
        stage.hand.closes();
        stage.opens();
        assert_eq!(stage.news(), []);
        stage.hand.anew(true);
        assert_eq!(stage.news(), [News::Missed]);
        stage.hand.hears(&DeskSays::Did { tap: 3, how: How::Late });
        stage.hand.anew(true);
        assert_eq!(stage.news(), []);
    }

    #[test]
    fn what_is_thrown_goes_on_until_it_stops() {
        let mut stage = Stage::new(true);
        stage.does(ScreenInput::Wheel { dx: 0.0, dy: 4.0 });
        assert_eq!(stage.does(ScreenInput::Fling { dx: 0.0, dy: 1.0 }), []);
        let mut far = 0.0;
        let mut last = f64::MAX;
        while stage.hand.busy() {
            stage.ms += 8;
            assert!(stage.ms < 5000);
            stage.hand.tick(stage.now());
            for out in std::mem::take(&mut stage.hand.out) {
                match out {
                    Out::Scroll { by: (x, y), .. } => {
                        assert!(x == 0.0 && y > 0.0 && y < last, "{y} after {last}");
                        (far, last) = (far + y, y);
                    }
                    out => assert_eq!((out, stage.hand.busy()), (Out::Settle, false)),
                }
            }
        }
        assert!((400.0..460.0).contains(&far), "{far}");
        // A finger stops it.
        stage.does(ScreenInput::Fling { dx: 0.0, dy: 1.0 });
        assert_eq!(stage.does(ScreenInput::Halt), [Out::Settle]);
        assert!(!stage.hand.busy());
        // So does a pause, where nothing was thrown.
        stage.does(ScreenInput::Wheel { dx: 0.0, dy: 4.0 });
        stage.ms += 40;
        stage.hand.tick(stage.now());
        assert_eq!(stage.hand.out, []);
        stage.ms += 60;
        stage.hand.tick(stage.now());
        assert_eq!((std::mem::take(&mut stage.hand.out), stage.hand.busy()), (vec![Out::Settle], false));
    }

    #[test]
    fn text_waits_for_the_picture() {
        let mut stage = Stage::new(true);
        assert_eq!(typed(&stage.types("a")), [(false, "a")]);
        assert_eq!(stage.news(), [draft("a", Waits::Word)]);
        stage.hand.closes();
        assert_eq!(stage.news(), [draft("a", Waits::Way)]);
        assert_eq!(stage.types("b\n"), []);
        assert_eq!(stage.news(), [draft("ab⏎", Waits::Way)]);
        // The way is the same: the first one is still on it.
        assert_eq!(typed(&stage.opens()), [(true, "b\n")]);
        // It is another one: all of it, once more.
        stage.hand.anew(true);
        assert_eq!(typed(&stage.opens()), [(true, "a"), (true, "b\n")]);
        stage.news();
        stage.hand.hears(&DeskSays::Typed { n: 1, how: How::Done });
        stage.hand.hears(&DeskSays::Typed { n: 2, how: How::Elsewhere });
        assert_eq!(stage.news(), [draft("b⏎", Waits::Word), draft("b⏎", Waits::Place)]);
        stage.hand.hears(&DeskSays::Field(Field { id: 3, secret: true, ..Field::default() }));
        assert_eq!(typed(&stage.does(ScreenInput::Kept { goes: true })), [(false, "b\n")]);
        assert_eq!(stage.news(), [draft("•⏎", Waits::Word)]);
        stage.hand.hears(&DeskSays::Typed { n: 3, how: How::Elsewhere });
        assert_eq!(stage.does(ScreenInput::Kept { goes: false }), []);
        assert_eq!(stage.news(), [draft("•⏎", Waits::Place), News::Draft(Draft::default())]);
    }

    #[test]
    fn an_older_computer_gets_keys() {
        let mut stage = Stage::new(false);
        let a = u32::from('a');
        assert_eq!(stage.types("a"), [key(a, true), key(a, false)]);
        stage.does(ScreenInput::Tap { x: 1, y: 1, button: 1 });
        stage.hand.anew(false);
        assert_eq!(stage.news(), []);
        // Nobody can tell whether the same thing has the keyboard.
        stage.types("a");
        assert_eq!(stage.does(ScreenInput::Kept { goes: true }), []);
        assert_eq!(stage.opens(), []);
        assert_eq!(stage.types("a"), []);
        assert_eq!(stage.news(), [draft("a", Waits::Way), draft("a", Waits::Place), draft("aa", Waits::Place)]);
        stage.hand.closes();
        assert_eq!(stage.does(ScreenInput::Kept { goes: true }), []);
        stage.opens();
        let twice = [key(a, true), key(a, false), key(a, true), key(a, false)];
        assert_eq!(stage.does(ScreenInput::Kept { goes: true }), twice);
        assert_eq!(stage.news(), [News::Draft(Draft::default())]);
    }
}
