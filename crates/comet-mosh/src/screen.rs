//! The states of the server's terminal that are here.
//!
//! Most of the time each follows the one before it, and its output can go on
//! as it is. After a loss the server starts from an older one: that is made
//! again, and the whole screen handed on.

use std::{collections::BTreeMap, sync::Arc};

use ghostty_vt::{
    Terminal, TerminalOptions,
    snapshot::{self, Decoder},
};

use crate::{
    Hear,
    wire::{Instruction, Told, told},
};

/// A state is how to get there.
#[derive(Clone, Default)]
struct Screen {
    /// `None`: the empty terminal both sides begin with.
    from: Option<Arc<Vec<u8>>>,
    then: Vec<Arc<Vec<Told>>>,
    weight: usize,
}

/// More output than this is longer to repeat than a screen is to read.
const HEAVY: usize = 64 << 10;

impl Screen {
    fn make(&self) -> Option<Terminal> {
        let mut terminal = match &self.from {
            Some(from) => Decoder::from_slice(from).decode().ok()?,
            None => Terminal::new(TerminalOptions { cols: 80, rows: 24, ..Default::default() }).ok()?,
        };
        for told in self.then.iter().flat_map(|t| t.iter()) {
            match told {
                Told::Bytes(bytes) => {
                    terminal.vt_write(bytes);
                    terminal.events().for_each(drop);
                }
                Told::Resize { cols, rows } => {
                    let _ = terminal.resize(*cols, *rows, 8, 16);
                }
            }
        }
        Some(terminal)
    }

    fn snapshot(&self) -> Option<Vec<u8>> {
        snapshot::encode(&self.make()?).ok().map(|b| b.to_vec())
    }

    fn and(&self, more: Arc<Vec<Told>>, weight: usize) -> Self {
        let mut next = self.clone();
        next.then.push(more);
        next.weight += weight;
        if next.weight > HEAVY
            && let Some(whole) = next.snapshot()
        {
            next = Self { from: Some(Arc::new(whole)), ..Self::default() };
        }
        next
    }
}

pub struct Screens {
    all: BTreeMap<u64, Screen>,
    /// The one the person sees.
    shown: u64,
}

impl Default for Screens {
    fn default() -> Self {
        Self { all: BTreeMap::from([(0, Screen::default())]), shown: 0 }
    }
}

impl Screens {
    pub fn newest(&self) -> u64 {
        self.all.last_key_value().map_or(0, |(n, _)| *n)
    }

    pub fn take(&mut self, instruction: &Instruction) -> Vec<Hear> {
        let &Instruction { old, new, throwaway, .. } = instruction;
        if self.all.contains_key(&new) {
            return Vec::new();
        }
        // Without the state it starts from it says nothing. The server
        // learns what is here, and starts from that.
        let Some(from) = self.all.get(&old) else { return Vec::new() };
        let more = Arc::new(told(&instruction.diff));
        let next = from.and(more.clone(), instruction.diff.len());
        let mut news = Vec::new();
        if new > self.shown {
            if old == self.shown {
                news.extend(more.iter().map(|told| match told {
                    Told::Bytes(bytes) => Hear::Data(bytes.clone()),
                    Told::Resize { cols, rows } => Hear::Resize { cols: *cols, rows: *rows },
                }));
            } else {
                news.extend(next.snapshot().map(Hear::Snapshot));
            }
            self.shown = new;
        }
        self.all.insert(new, next);
        self.all.retain(|n, _| *n >= throwaway);
        // As the server itself does, against one that never lets go.
        while self.all.len() > 1024 {
            self.all.pop_first();
        }
        news
    }
}
