//! What an open pane sends and takes, whichever multiplexer runs it.

use tokio::sync::mpsc;

/// From the computer to the terminal on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneEvent {
    /// The whole state in Ghostty's snapshot format. Replaces what was shown.
    Snapshot(Vec<u8>),
    /// The size of the grid the following bytes are for.
    Resize { cols: u16, rows: u16 },
    /// Start again with an empty terminal.
    Reset,
    /// Terminal output.
    Data(Vec<u8>),
    /// The connection is gone; the last screen stays until it returns.
    Stalled,
    /// The pane has ended.
    Closed,
}

/// What a pane shows at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub cols: u16,
    pub rows: u16,
    /// Terminal output that draws it.
    pub data: Vec<u8>,
}

impl Picture {
    pub fn new(cols: u16, rows: u16, screen: &str) -> Self {
        let mut data = Vec::with_capacity(screen.len() + 256);
        // The empty rows below a prompt are most of many a terminal.
        let mut lines: Vec<&str> = screen.split('\n').map(|line| line.trim_end_matches('\r')).collect();
        while lines.last().is_some_and(|line| width(line.trim_end()) == 0) {
            lines.pop();
        }
        let rows = rows.min(lines.len() as u16);
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                data.extend(b"\r\n");
            }
            data.extend(line.bytes());
        }
        data.extend(b"\x1b[0m\x1b[?25l");
        Self { cols: cols.clamp(20, 400), rows: rows.clamp(5, 200), data }
    }

    /// The last lines, in a grid as wide as they are.
    pub fn of(screen: &str) -> Self {
        let lines: Vec<&str> = screen.trim_end().split('\n').collect();
        let last = &lines[lines.len().saturating_sub(48)..];
        let cols = last.iter().map(|line| width(line)).max().unwrap_or_default();
        Self::new(cols as u16, last.len() as u16, &last.join("\n"))
    }
}

/// How many columns a line takes, its colors left out.
fn width(line: &str) -> usize {
    let mut chars = line.chars();
    let mut cols = 0;
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    chars.find(|c| ('@'..='~').contains(c));
                }
                // A string: to its bell, or to `ESC \`.
                Some(']' | 'P' | '_' | '^') => {
                    let mut before = ' ';
                    chars.find(|c| {
                        let ends = *c == '\x07' || (before == '\x1b' && *c == '\\');
                        before = *c;
                        ends
                    });
                }
                _ => {}
            },
            c if c.is_control() => {}
            c if ('\u{1100}'..'\u{e000}').contains(&c) && !('\u{2000}'..'\u{2e80}').contains(&c) => cols += 2,
            c if ('\u{ff00}'..'\u{ff61}').contains(&c) => cols += 2,
            _ => cols += 1,
        }
    }
    cols
}

/// From the person to the pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneInput {
    Bytes(Vec<u8>),
    Resize {
        cols: u16,
        rows: u16,
    },
    /// Rows to scroll where the multiplexer keeps the history (negative: up).
    Scroll(i32),
}

/// The far end of an open pane. Dropping it closes the pane's stream and
/// gives the pane back its size on the computer.
#[derive(Debug)]
pub struct PaneLink {
    pub events: mpsc::Receiver<PaneEvent>,
    pub input: mpsc::UnboundedSender<PaneInput>,
}

/// The near end, which a backend serves.
#[derive(Debug)]
pub struct PaneEnd {
    /// Bounded: output waits in the SSH window, not in the phone's memory.
    pub events: mpsc::Sender<PaneEvent>,
    pub input: mpsc::UnboundedReceiver<PaneInput>,
    pub cols: u16,
    pub rows: u16,
}

pub fn pane(cols: u16, rows: u16) -> (PaneLink, PaneEnd) {
    let (events, receiver) = mpsc::channel(256);
    let (input, inputs) = mpsc::unbounded_channel();
    (
        PaneLink {
            events: receiver,
            input,
        },
        PaneEnd {
            events,
            input: inputs,
            cols,
            rows,
        },
    )
}

/// Why a backend stopped serving a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The phone closed it.
    Released,
    /// The pane is gone from the computer.
    Closed,
    /// The connection dropped: serve it again after reconnecting.
    Lost,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_as_wide_as_it_looks() {
        assert_eq!(width("\x1b[1;32mok\x1b[0m 好"), 5);
        assert_eq!(width("\x1b]8;;http://a\x1b\\link\x1b]8;;\x07"), 4);
        let picture = Picture::of("one\ntwo words here and more\n\n");
        assert_eq!((picture.cols, picture.rows), (23, 5));
        let tall = Picture::new(80, 40, "$ ls\n\n1\n2\n3\n4\n   \n\n");
        assert_eq!(tall.rows, 6);
    }
}
