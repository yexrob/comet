//! Text that phones typed. A piece of it is typed once, however often it
//! comes, and nothing after one that was refused.

use std::{collections::VecDeque, sync::Mutex};

use comet_link::wire::How;

/// More than a phone has under way.
const MOST: usize = 512;
/// So many runs of a phone are still known to be over.
const RUNS: usize = 8;

/// The phones that typed of late, by their keys: a piece may come again over
/// another connection.
static PHONES: Mutex<Vec<(String, Typing)>> = Mutex::new(Vec::new());

#[derive(Default)]
pub struct Typing {
    /// The last one goes on. What still comes of another was typed before the
    /// phone began anew.
    runs: VecDeque<u32>,
    said: VecDeque<(u32, How)>,
    /// Something of this run was refused. What follows is of the same words.
    closed: bool,
}

/// With what is known of a phone's text.
pub fn of<T>(phone: &str, f: impl FnOnce(&mut Typing) -> T) -> T {
    let mut phones = PHONES.lock().unwrap();
    let at = phones.iter().position(|(key, _)| key == phone).unwrap_or_else(|| {
        phones.push((phone.to_owned(), Typing::default()));
        phones.len() - 1
    });
    f(&mut phones[at].1)
}

impl Typing {
    /// What there is to say about a piece without typing it. None: it is new.
    pub fn known(&mut self, run: u32, n: u32) -> Option<How> {
        if self.runs.back() != Some(&run) {
            if self.runs.contains(&run) {
                return Some(How::Elsewhere);
            }
            self.runs.push_back(run);
            if self.runs.len() > RUNS {
                self.runs.pop_front();
            }
            self.said.clear();
            self.closed = false;
        }
        let said = self.said.iter().rev().find(|(said, _)| *said == n).map(|(_, how)| *how);
        said.or(self.closed.then_some(How::Elsewhere))
    }

    pub fn note(&mut self, n: u32, how: How) {
        self.closed |= how == How::Elsewhere;
        self.said.push_back((n, how));
        if self.said.len() > MOST {
            self.said.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_typed_once_and_none_after_a_refused_one() {
        of("phone", |typing| {
            assert_eq!(typing.known(9, 1), None);
            typing.note(1, How::Done);
        });
        // Over another connection.
        of("phone", |typing| {
            assert_eq!(typing.known(9, 1), Some(How::Done));
            assert_eq!(typing.known(9, 2), None);
            typing.note(2, How::Elsewhere);
            assert_eq!(typing.known(9, 3), Some(How::Elsewhere));
            // The phone begins anew with what is left.
            assert_eq!(typing.known(10, 4), None);
            typing.note(4, How::Done);
            // This was still on its way.
            assert_eq!(typing.known(9, 3), Some(How::Elsewhere));
            assert_eq!(typing.known(10, 4), Some(How::Done));
        });
        assert_eq!(of("other", |typing| typing.known(9, 1)), None);
    }
}
