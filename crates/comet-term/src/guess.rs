//! What was typed shows at once, before the computer has echoed it.
//!
//! A guess is only shown after the program on the other end has echoed
//! something since the last Return: a password never shows. What the
//! computer sends is always right, and a guess it does not bear out goes.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// With less than this in the way, the echo itself is quick enough.
const QUICK: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Guess {
    pub x: u16,
    pub y: u16,
    pub text: char,
    pub wide: bool,
    since: Instant,
}

/// What the terminal shows now.
pub(crate) trait Screen {
    /// `None` while the program hides it.
    fn cursor(&self) -> Option<(u16, u16)>;
    fn cols(&self) -> u16;
    fn text(&self, x: u16, y: u16) -> Option<char>;
    /// Nothing the person wrote stands here: empty, or a hint in gray.
    fn is_free(&self, x: u16, y: u16) -> bool;
}

#[derive(Default)]
pub(crate) struct Guesses {
    made: VecDeque<Guess>,
    /// The program echoes what is typed on this line.
    sure: bool,
    /// How long an echo takes.
    pub late: Duration,
}

impl Guesses {
    /// The person typed `bytes`. Returns whether what shows is another now.
    pub fn typed(&mut self, bytes: &[u8], screen: &impl Screen, now: Instant) -> bool {
        let shown = !self.shown().is_empty();
        let text = std::str::from_utf8(bytes).ok().filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
        let Some(text) = text else {
            // One letter back takes back the last guess. After anything
            // else nobody knows where the cursor goes.
            if bytes == b"\x7f" && self.made.pop_back().is_some() {
                return shown;
            }
            self.made.clear();
            self.sure &= bytes == b"\x7f";
            return shown;
        };
        // A long text is a paste: it is there soon enough.
        let next = match self.made.back() {
            Some(last) => Some((last.x + 1 + u16::from(last.wide), last.y)),
            None => screen.cursor(),
        };
        let Some((mut x, y)) = next.filter(|_| text.chars().count() <= 16) else {
            self.made.clear();
            return shown;
        };
        for c in text.chars() {
            let wide = is_wide(c);
            // The program decides how a line wraps, and what moves aside.
            if x + u16::from(wide) + 1 >= screen.cols() || !screen.is_free(x, y) {
                break;
            }
            self.made.push_back(Guess { x, y, text: c, wide, since: now });
            x += 1 + u16::from(wide);
        }
        self.sure && self.late >= QUICK
    }

    /// The computer sent something. Returns whether what shows is another.
    pub fn heard(&mut self, screen: &impl Screen, now: Instant) -> bool {
        if self.made.is_empty() {
            return false;
        }
        let shown = !self.shown().is_empty();
        let Some((cx, cy)) = screen.cursor() else {
            // Hidden for the time it draws.
            return false;
        };
        while let Some(first) = self.made.front() {
            let past = cy > first.y || (cy == first.y && cx > first.x);
            if past && screen.text(first.x, first.y) == Some(first.text) {
                self.sure = true;
                self.made.pop_front();
                continue;
            }
            // Something else came, or nothing in all this time.
            let moved = cy != first.y || cx != first.x;
            if moved || now.saturating_duration_since(first.since) > self.late * 3 + Duration::from_millis(400) {
                self.made.clear();
                self.sure = false;
            }
            break;
        }
        shown
    }

    pub fn forget(&mut self) {
        self.made.clear();
        self.sure = false;
    }

    pub fn shown(&self) -> &VecDeque<Guess> {
        static NONE: VecDeque<Guess> = VecDeque::new();
        if self.sure && self.late >= QUICK { &self.made } else { &NONE }
    }
}

fn is_wide(c: char) -> bool {
    ('\u{1100}'..'\u{115f}').contains(&c)
        || ('\u{2e80}'..'\u{a4d0}').contains(&c)
        || ('\u{ac00}'..'\u{d7a4}').contains(&c)
        || ('\u{f900}'..'\u{fb00}').contains(&c)
        || ('\u{fe30}'..'\u{fe70}').contains(&c)
        || ('\u{ff00}'..'\u{ff61}').contains(&c)
        || ('\u{1f300}'..'\u{1f650}').contains(&c)
        || ('\u{1f900}'..'\u{1fa00}').contains(&c)
        || ('\u{20000}'..'\u{3fffe}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Line(String, u16);
    impl Screen for Line {
        fn cursor(&self) -> Option<(u16, u16)> {
            Some((self.1, 0))
        }
        fn cols(&self) -> u16 {
            20
        }
        fn text(&self, x: u16, _: u16) -> Option<char> {
            self.0.chars().nth(x.into()).filter(|c| *c != ' ')
        }
        fn is_free(&self, x: u16, y: u16) -> bool {
            self.text(x, y).is_none()
        }
    }

    fn shown(guesses: &Guesses) -> String {
        guesses.shown().iter().map(|g| g.text).collect()
    }

    fn far() -> Guesses {
        Guesses { late: Duration::from_millis(80), ..Guesses::default() }
    }

    #[test]
    fn shows_after_the_first_echo() {
        let (mut guesses, now) = (far(), Instant::now());
        guesses.typed(b"l", &Line("$ ".into(), 2), now);
        assert_eq!(shown(&guesses), "");
        guesses.typed(b"s", &Line("$ ".into(), 2), now);
        guesses.heard(&Line("$ l".into(), 3), now);
        assert_eq!(shown(&guesses), "s");
        guesses.typed("好".as_bytes(), &Line("$ l".into(), 3), now);
        guesses.typed(b"a", &Line("$ l".into(), 3), now);
        assert_eq!(guesses.shown().iter().map(|g| g.x).collect::<Vec<_>>(), [3, 4, 6]);
        guesses.typed(b"\x7f", &Line("$ l".into(), 3), now);
        assert_eq!(shown(&guesses), "s好");
        // Return: what comes next is anyone's.
        guesses.typed(b"\r", &Line("$ l".into(), 3), now);
        guesses.typed(b"x", &Line("$ l".into(), 3), now);
        assert_eq!(shown(&guesses), "");
    }

    #[test]
    fn a_password_never_shows() {
        let (mut guesses, now) = (far(), Instant::now());
        let asks = Line("Password: ".into(), 10);
        for c in [b"s", b"e", b"c"] {
            guesses.typed(c, &asks, now);
            guesses.heard(&asks, now + Duration::from_millis(90));
            assert_eq!(shown(&guesses), "");
        }
    }

    #[test]
    fn the_computer_is_right() {
        let (mut guesses, now) = (far(), Instant::now());
        guesses.sure = true;
        guesses.typed(b"j", &Line("text".into(), 5), now);
        assert_eq!(shown(&guesses), "j");
        // It was a command that moved the cursor.
        guesses.heard(&Line("text".into(), 0), now);
        assert_eq!(shown(&guesses), "");
        guesses.typed(b"k", &Line("text".into(), 5), now);
        assert_eq!(shown(&guesses), "");
    }

    #[test]
    fn nothing_when_it_is_quick() {
        let (mut guesses, now) = (Guesses { sure: true, ..Guesses::default() }, Instant::now());
        assert!(!guesses.typed(b"j", &Line("a".into(), 2), now));
        assert_eq!(shown(&guesses), "");
    }
}
