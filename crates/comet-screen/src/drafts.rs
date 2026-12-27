//! Typed text that is still here. Unlike a tap it may be late: it is said
//! again, over the next connection if need be, until the computer tells that
//! it was typed. Text whose place is gone is kept for a person to send.

use std::{
    collections::VecDeque,
    time::{SystemTime, UNIX_EPOCH},
};

use comet_link::wire::{DeskDoes, Field, How};

/// Typed text that is not at the computer yet, or may not be, as it is to be
/// shown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Draft {
    pub text: String,
    pub waits: Waits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Waits {
    /// It is on its way: only the word is missing that it was typed.
    #[default]
    Word,
    /// It goes out with the next connection.
    Way,
    /// What it was typed for has the keyboard no longer: somebody has to say
    /// where it goes.
    Place,
}

struct Piece {
    n: u32,
    /// What had the keyboard.
    field: Field,
    gone: u32,
    text: String,
    /// It went out, over this connection or another.
    said: bool,
    /// It has to go out.
    due: bool,
}

pub struct Drafts {
    run: u32,
    n: u32,
    pieces: VecDeque<Piece>,
    /// This has lost its place.
    kept: String,
    /// Some of that is not to be seen by anybody.
    secret: bool,
}

impl Default for Drafts {
    fn default() -> Self {
        // The computer still knows the runs of before this one.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Self { run: now.as_millis() as u32, n: 0, pieces: VecDeque::new(), kept: String::new(), secret: false }
    }
}

/// Deletes characters from the end. Gives how many there were too few.
fn cut(text: &mut String, gone: u32) -> u32 {
    (0..gone).filter(|_| text.pop().is_none()).count() as u32
}

impl Drafts {
    /// So many characters deleted and then these typed, while `field` had the
    /// keyboard.
    pub fn typed(&mut self, gone: u32, text: &str, field: Field) {
        if !self.kept.is_empty() {
            cut(&mut self.kept, gone);
            self.kept.push_str(text);
            self.secret = !self.kept.is_empty() && (self.secret || field.secret);
            return;
        }
        // The caret goes on with every letter: the field is the same.
        let same = |other: &Field| (other.id, other.secret) == (field.id, field.secret);
        if let Some(last) = self.pieces.back_mut().filter(|p| !p.said && same(&p.field)) {
            last.gone += cut(&mut last.text, gone);
            last.text.push_str(text);
            if last.gone == 0 && last.text.is_empty() {
                self.pieces.pop_back();
            }
            return;
        }
        self.n += 1;
        self.pieces.push_back(Piece { n: self.n, field, gone, text: text.into(), said: false, due: true });
    }

    /// What has to go out. `stale`: it was typed a while ago.
    pub fn send(&mut self, stale: bool) -> Vec<DeskDoes> {
        let run = self.run;
        let due = self.pieces.iter_mut().filter(|p| p.due);
        due.map(|piece| {
            (piece.said, piece.due) = (true, false);
            DeskDoes::Type { run, n: piece.n, field: piece.field.id, stale, gone: piece.gone, text: piece.text.clone() }
        })
        .collect()
    }

    /// Over another connection all goes out once more. The computer knows
    /// what it has typed already.
    pub fn again(&mut self) {
        self.pieces.iter_mut().for_each(|p| p.due = true);
    }

    pub fn heard(&mut self, n: u32, how: How) {
        if !self.pieces.iter().any(|p| p.n == n) {
            return;
        }
        // It types them in order.
        self.pieces.retain(|p| p.n > n || p.n == n && how != How::Done);
        if how != How::Done {
            self.keep();
        }
    }

    /// Nobody knows any more where it goes.
    pub fn keep(&mut self) {
        if self.pieces.is_empty() {
            return;
        }
        for piece in std::mem::take(&mut self.pieces) {
            cut(&mut self.kept, piece.gone);
            self.kept.push_str(&piece.text);
            self.secret |= piece.field.secret;
        }
        self.secret &= !self.kept.is_empty();
        self.run = self.run.wrapping_add(1);
    }

    /// Takes out what is kept: the text, and whether nobody is to see it.
    pub fn take(&mut self) -> (String, bool) {
        (std::mem::take(&mut self.kept), std::mem::take(&mut self.secret))
    }

    pub fn keeps(&self) -> bool {
        !self.kept.is_empty()
    }

    /// As it is to be shown. `cut_off`: nothing can go out now.
    pub fn shown(&self, cut_off: bool) -> Draft {
        let (mut text, mut gone) = (self.kept.clone(), 0);
        let mut secret = self.secret;
        for piece in &self.pieces {
            gone += cut(&mut text, piece.gone);
            text.push_str(&piece.text);
            secret |= piece.field.secret;
        }
        if text.is_empty() {
            if gone == 0 {
                return Draft::default();
            }
            text.push('⌫');
        } else {
            let seen = |c| match c {
                '\n' => '⏎',
                '\t' => '⇥',
                _ if secret => '•',
                c => c,
            };
            let long = text.chars().count();
            let tail = text.chars().skip(if long > LONG { long - LONG + 1 } else { 0 }).map(seen);
            text = (long > LONG).then_some('…').into_iter().chain(tail).collect();
        }
        let waits = match cut_off {
            _ if self.keeps() => Waits::Place,
            true => Waits::Way,
            false => Waits::Word,
        };
        Draft { text, waits }
    }
}

/// So much of a draft is shown, from its end.
const LONG: usize = 20;

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: Field = Field { id: 5, secret: false, writes: true, caret: None };
    const PASSWORD: Field = Field { id: 6, secret: true, writes: true, caret: None };

    /// What goes out: the number, the field, and the text after so many
    /// deleted.
    fn sent(drafts: &mut Drafts, stale: bool) -> Vec<(u32, u32, u32, String)> {
        let all = drafts.send(stale).into_iter();
        all.map(|does| match does {
            DeskDoes::Type { run, n, field, stale: was, gone, text } => {
                assert_eq!((run, was), (drafts.run, stale));
                (n, field, gone, text)
            }
            other => panic!("{other:?}"),
        })
        .collect()
    }

    fn shown(drafts: &Drafts, cut: bool) -> (String, Waits) {
        let draft = drafts.shown(cut);
        (draft.text, draft.waits)
    }

    #[test]
    fn it_is_here_until_the_computer_has_typed_it() {
        let mut drafts = Drafts::default();
        assert_eq!(drafts.shown(false), Draft::default());
        drafts.typed(0, "你", MAIL);
        assert_eq!(sent(&mut drafts, false), [(1, 5, 0, "你".into())]);
        assert_eq!(sent(&mut drafts, false), []);
        drafts.typed(0, "好\n", MAIL);
        assert_eq!(sent(&mut drafts, false), [(2, 5, 0, "好\n".into())]);
        assert_eq!(shown(&drafts, false), ("你好⏎".into(), Waits::Word));
        drafts.heard(1, How::Done);
        assert_eq!(shown(&drafts, false), ("好⏎".into(), Waits::Word));
        drafts.heard(2, How::Done);
        assert_eq!(drafts.shown(false), Draft::default());
        drafts.typed(1, "", MAIL);
        assert_eq!(shown(&drafts, false), ("⌫".into(), Waits::Word));
    }

    #[test]
    fn what_is_typed_without_a_connection_goes_out_as_one() {
        let mut drafts = Drafts::default();
        drafts.typed(0, "a", MAIL);
        sent(&mut drafts, false);
        // Nobody knows whether this one got there: it stays as it is.
        drafts.typed(2, "teh", MAIL);
        drafts.typed(2, "he", MAIL);
        drafts.typed(0, "!", PASSWORD);
        assert_eq!(shown(&drafts, true), ("••••".into(), Waits::Way));
        drafts.again();
        let all = [(1, 5, 0, "a".into()), (2, 5, 2, "the".into()), (3, 6, 0, "!".into())];
        assert_eq!(sent(&mut drafts, true), all);
        // Typed and deleted again: as if it never was.
        let mut drafts = Drafts::default();
        drafts.typed(0, "ab", MAIL);
        drafts.typed(2, "", MAIL);
        assert_eq!((sent(&mut drafts, true), drafts.shown(true)), (vec![], Draft::default()));
    }

    #[test]
    fn text_without_a_place_is_kept() {
        let mut drafts = Drafts::default();
        for text in ["a", "b", "c"] {
            drafts.typed(0, text, MAIL);
            sent(&mut drafts, false);
        }
        let run = drafts.run;
        drafts.heard(1, How::Done);
        drafts.heard(2, How::Elsewhere);
        // The other answers come too, and mean nothing any more.
        drafts.heard(3, How::Elsewhere);
        assert_eq!(shown(&drafts, false), ("bc".into(), Waits::Place));
        // It can still be changed.
        drafts.typed(1, "d", PASSWORD);
        assert_eq!(shown(&drafts, true), ("••".into(), Waits::Place));
        assert_eq!(sent(&mut drafts, false), []);
        let (text, secret) = drafts.take();
        assert_eq!((text.as_str(), secret, drafts.shown(false)), ("bd", true, Draft::default()));
        drafts.typed(0, &text, Field { id: 9, secret, ..Field::default() });
        assert_eq!(drafts.run, run.wrapping_add(1));
        assert_eq!(shown(&drafts, false), ("••".into(), Waits::Word));
        assert_eq!(sent(&mut drafts, false), [(4, 9, 0, "bd".into())]);
        // Deleted to its beginning, nothing is kept and nothing is secret.
        drafts.heard(4, How::Elsewhere);
        drafts.typed(9, "", MAIL);
        drafts.typed(0, "x", MAIL);
        assert_eq!(shown(&drafts, false), ("x".into(), Waits::Word));
    }

    #[test]
    fn only_the_end_of_a_long_one_is_shown() {
        let mut drafts = Drafts::default();
        drafts.typed(0, "abcdefghijklmnopqrst", MAIL);
        assert_eq!(drafts.shown(true).text, "abcdefghijklmnopqrst");
        drafts.typed(0, "u", MAIL);
        assert_eq!(drafts.shown(true).text, "…cdefghijklmnopqrstu");
    }
}
