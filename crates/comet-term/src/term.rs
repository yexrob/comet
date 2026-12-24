use std::{
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use ghostty_vt::{
    Terminal, TerminalOptions,
    fmt::Format,
    key,
    mouse,
    selection::{FormatOptions, SelectWordOptions, Selection},
    snapshot::Decoder,
    style::{Palette, RgbColor, StyleColor},
    terminal::{CursorStyle, Mode, Point, PointCoordinate, ScrollViewport},
};
use nsh_gpu::GpuWaker;

use crate::{
    font::Cell,
    guess::{self, Guesses},
    picture::{self, Unwrap},
    theme::Theme,
};

/// Characters that end a word when one is picked with a long press.
const BOUNDARIES: &[char] = &[
    '\0', ' ', '\t', '\'', '"', '│', '`', '|', ',', ';', '(', ')', '[', ']', '{', '}', '<', '>', '，', '。', '；',
    '“', '”', '（', '）',
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
}

/// What the terminal wants sent to the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Bytes(Vec<u8>),
    /// Rows to scroll in the computer's own history (negative: up).
    Scroll(i32),
    /// The view fits another grid now.
    Grid(Grid),
}

/// What a tap reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {
    Link(String),
    /// The program took it as a click: where one types, at the cursor or
    /// under it, or elsewhere.
    Click { typing: bool },
    Nothing,
}

/// The shape of the cursor, whatever the program asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Block,
    Bar,
    Underline,
}

/// How the text is drawn, as the person likes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Menlo, which the system has, rather than JetBrains Mono.
    pub menlo: bool,
    /// How much higher a line is, as a part of its height.
    pub spacing: f32,
    /// Moves colors that cannot be read on what is behind them.
    pub contrast: bool,
    pub cursor: Option<Shape>,
}

impl Default for Style {
    fn default() -> Self {
        Self { menlo: false, spacing: 0.0, contrast: true, cursor: None }
    }
}

pub struct TermOptions {
    pub theme: Theme,
    /// Points.
    pub font_size: f32,
    /// The computer keeps the history, not this terminal.
    pub remote_history: bool,
    /// Shrinks the text until the whole width shows, instead of asking for
    /// another grid: for a picture of a terminal.
    pub fit: bool,
    pub out: Box<dyn Fn(Out) + Send + Sync>,
}

/// A terminal, shared by the thread that fills it, the interface and the
/// renderer.
#[derive(Clone)]
pub struct Term(Arc<Shared>);

struct Shared {
    core: Mutex<Core>,
    out: Box<dyn Fn(Out) + Send + Sync>,
    waker: Mutex<Option<GpuWaker>>,
    /// Frames drawn, to measure with.
    frames: AtomicU64,
}

pub(crate) struct Core {
    pub terminal: Terminal,
    pub theme: Theme,
    pub font_size: f32,
    pub style: Style,
    /// The dark half of a cursor that blinks.
    pub blinked: bool,
    pub fit: bool,
    remote_history: bool,
    keys: key::Encoder,
    mouse: mouse::Encoder,
    /// Goes up when everything must be drawn again.
    pub epoch: u64,
    /// Changed since the last frame.
    pub dirty: bool,
    pub scroll: Scroll,
    pub focused: bool,
    pub view: View,
    selecting: Option<PointCoordinate>,
    pub guesses: Guesses,
    pub unwrap: Unwrap,
    /// The size of a cell the terminal was told: pictures are measured in it.
    pub told: Option<(u32, u32)>,
    /// Points above and below the grid that controls float over.
    pub insets: (f32, f32),
}

// SAFETY: ghostty_vt's handles are not `Send` because the library does no
// locking of its own. All of them here are only reached through `Shared`'s
// mutex, and the library keeps nothing per thread.
unsafe impl Send for Core {}

/// What the renderer last drew into, in pixels.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct View {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub cell: Option<Cell>,
    /// Where row 0 of the viewport is drawn.
    pub top: f32,

    pub left: f32,
}

/// Where in the history the view is. Pixels, so that it follows the finger.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Scroll {
    /// From the top of the history. Meaningless while `follow`.
    pub position: f64,
    /// Stays at the newest row.
    pub follow: bool,
    /// Pixels a second.
    pub velocity: f64,
    pub touching: bool,
    /// Pixels not yet sent as whole rows to a program that scrolls itself.
    carry: f64,
}

/// How much of its speed a fling keeps after a second: `UIScrollView`'s
/// normal rate, 0.998 a millisecond.
const KEEP: f64 = 0.135;

impl guess::Screen for Terminal {
    fn cursor(&self) -> Option<(u16, u16)> {
        let shows = self.is_cursor_visible().unwrap_or(false);
        shows.then(|| Some((self.cursor_x().ok()?, self.cursor_y().ok()?)))?
    }

    fn cols(&self) -> u16 {
        Terminal::cols(self).unwrap_or(1)
    }

    fn text(&self, x: u16, y: u16) -> Option<char> {
        let cell = self.grid_ref(Point::Active(PointCoordinate { x, y: y.into() })).ok()?.cell().ok()?;
        char::from_u32(cell.codepoint().ok()?).filter(|c| !matches!(c, '\0' | ' '))
    }

    fn is_free(&self, x: u16, y: u16) -> bool {
        self.text(x, y).is_none() || {
            // What a shell suggests is written in another color.
            let style = self.grid_ref(Point::Active(PointCoordinate { x, y: y.into() })).and_then(|c| c.style());
            style.is_ok_and(|s| s.faint || !matches!(s.fg_color, StyleColor::None))
        }
    }
}

impl Core {
    fn is_remote_scroll(&self) -> bool {
        self.remote_history || self.reports_mouse() || self.alternate()
    }

    fn alternate(&self) -> bool {
        matches!(
            self.terminal.active_screen(),
            Ok(ghostty_vt::screen::Screen::Alternate)
        )
    }

    fn reports_mouse(&self) -> bool {
        self.terminal.is_mouse_tracking().unwrap_or(false)
    }

    fn mode(&self, mode: Mode) -> bool {
        self.terminal.mode(mode).unwrap_or(false)
    }

    /// Whether the program asked not to be shown half drawn.
    pub fn holds(&self) -> bool {
        self.mode(Mode::SYNC_OUTPUT)
    }

    fn cell_height(&self) -> f64 {
        self.view.cell.map_or(1.0, |c| f64::from(c.h))
    }

    /// The lowest position, where the newest row shows.
    fn end(&self) -> f64 {
        self.terminal.scrollback_rows().unwrap_or(0) as f64 * self.cell_height()
    }

    fn move_by(&mut self, pixels: f64) {
        let end = self.end();
        let from = if self.scroll.follow { end } else { self.scroll.position };
        let to = (from + pixels).clamp(0.0, end);
        if to == from + pixels || to != from {
            self.scroll.position = to;
        }
        self.scroll.follow = to >= end;
        if to <= 0.0 || self.scroll.follow {
            self.scroll.velocity = 0.0;
        }
        self.dirty = true;
    }

    /// Advances a fling by `dt` seconds. Returns rows for a program that
    /// scrolls itself.
    pub fn tick(&mut self, dt: f64) -> i32 {
        if self.scroll.touching || self.scroll.velocity == 0.0 {
            return 0;
        }
        let keep = KEEP.powf(dt);
        // The distance covered while the speed falls, not at either speed.
        let distance = self.scroll.velocity * (keep - 1.0) / KEEP.ln();
        self.scroll.velocity *= keep;
        if self.scroll.velocity.abs() < 12.0 {
            self.scroll.velocity = 0.0;
        }
        if self.is_remote_scroll() {
            self.whole_rows(distance)
        } else {
            self.move_by(distance);
            0
        }
    }

    fn whole_rows(&mut self, pixels: f64) -> i32 {
        self.scroll.carry += pixels;
        let rows = (self.scroll.carry / self.cell_height()).trunc();
        self.scroll.carry -= rows * self.cell_height();
        rows as i32
    }

    /// Puts the viewport where the scroll position is. Returns how many
    /// pixels of its first row are above the top.
    pub fn place(&mut self) -> f64 {
        let end = self.end();
        if self.scroll.follow || self.scroll.position >= end {
            self.scroll.follow = true;
            if !self.terminal.is_viewport_active().unwrap_or(true) {
                self.terminal.scroll_viewport(ScrollViewport::Bottom);
            }
            return 0.0;
        }
        let row = (self.scroll.position / self.cell_height()).floor();
        self.terminal.scroll_viewport(ScrollViewport::Row(row as usize));
        self.scroll.position - row * self.cell_height()
    }

    fn allow_pictures(&mut self) {
        let _ = self.terminal.set_kitty_image_storage_limit(picture::KEPT);
    }

    /// Tells the terminal how large a cell is drawn, when that changed.
    pub fn measure(&mut self, cell: Cell) {
        if self.told != Some((cell.w, cell.h))
            && let (Ok(cols), Ok(rows)) = (self.terminal.cols(), self.terminal.rows())
            // It would end a frame that is half written.
            && !self.holds()
        {
            self.told = Some((cell.w, cell.h));
            let _ = self.terminal.resize(cols, rows, cell.w, cell.h);
        }
    }

    fn apply_theme(&mut self) {
        let theme = &self.theme;
        let mut palette = Palette::default();
        for (at, color) in palette.0.iter_mut().zip(theme.ansi) {
            *at = color.into();
        }
        let set = |color| Some(RgbColor::from(color));
        let _ = self.terminal.set_default_fg_color(set(theme.foreground));
        let _ = self.terminal.set_default_bg_color(set(theme.background));
        let _ = self.terminal.set_default_cursor_color(set(theme.cursor));
        let _ = self.terminal.set_default_color_palette(Some(palette));
        let _ = self.terminal.set_default_cursor_style(Some(CursorStyle::Block));
        self.epoch += 1;
        self.dirty = true;
    }

    /// The cell at a point of the view, in points.
    fn cell_at(&self, x: f32, y: f32) -> PointCoordinate {
        let (cols, rows) = (
            self.terminal.cols().unwrap_or(1),
            self.terminal.rows().unwrap_or(1),
        );
        let Some(cell) = self.view.cell else {
            return PointCoordinate { x: 0, y: 0 };
        };
        let column = (x * self.view.scale - self.view.left) / cell.w as f32;
        let row = (y * self.view.scale - self.view.top) / cell.h as f32;
        PointCoordinate {
            x: (column.max(0.0) as u16).min(cols.saturating_sub(1)),
            y: (row.max(0.0) as u32).min(u32::from(rows).saturating_sub(1)),
        }
    }

    /// The same cell, counted from the top of the history: it stays with
    /// its text while the view scrolls.
    fn in_history(&self, at: PointCoordinate) -> Option<PointCoordinate> {
        let cell = self.terminal.grid_ref(Point::Viewport(at)).ok()?;
        self.terminal
            .point_from_grid_ref(&cell, ghostty_vt::terminal::PointSpace::Screen)
            .ok()
            .flatten()
    }

    fn wheel(&mut self, rows: i32, x: f32, y: f32) -> Option<Out> {
        if rows == 0 {
            return None;
        }
        if self.remote_history {
            return Some(Out::Scroll(rows));
        }
        let mut bytes = Vec::new();
        if self.reports_mouse() {
            let button = if rows < 0 { mouse::Button::Four } else { mouse::Button::Five };
            for _ in 0..rows.unsigned_abs().min(12) {
                self.mouse_event(mouse::Action::Press, button, x, y, &mut bytes);
            }
        } else {
            // As desktop terminals do: a wheel over a program with a screen
            // of its own that knows no mouse is the arrow keys.
            let arrow: &[u8] = match (rows < 0, self.mode(Mode::DECCKM)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            for _ in 0..rows.unsigned_abs().min(12) {
                bytes.extend(arrow);
            }
        }
        (!bytes.is_empty()).then_some(Out::Bytes(bytes))
    }

    fn mouse_event(&mut self, action: mouse::Action, button: mouse::Button, x: f32, y: f32, out: &mut Vec<u8>) {
        let Some(cell) = self.view.cell else { return };
        let at = self.cell_at(x, y);
        let (cols, rows) = (
            u32::from(self.terminal.cols().unwrap_or(1)),
            u32::from(self.terminal.rows().unwrap_or(1)),
        );
        self.mouse
            .set_options_from_terminal(&self.terminal)
            .set_size(mouse::EncoderSize {
                screen_width: cols * cell.w,
                screen_height: rows * cell.h,
                cell_width: cell.w,
                cell_height: cell.h,
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            });
        let Ok(mut event) = mouse::Event::new() else { return };
        event
            .set_action(action)
            .set_button(Some(button))
            .set_position(mouse::Position {
                x: (f32::from(at.x) + 0.5) * cell.w as f32,
                y: (at.y as f32 + 0.5) * cell.h as f32,
            });
        let _ = self.mouse.encode_to_vec(&event, out);
    }

    /// The text of a selection.
    fn text(&self, selection: &Selection<'_>, unwrap: bool) -> String {
        let options = FormatOptions::new()
            .with_emit_format(Format::Plain)
            .with_unwrap(unwrap)
            .with_trim(true)
            .with_selection(selection);
        match self.terminal.format_selection_alloc(options) {
            Ok(Some(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
            _ => String::new(),
        }
    }

    fn select(&self, from: PointCoordinate, to: PointCoordinate) {
        let cell = |at| self.terminal.grid_ref(Point::Screen(at));
        if let (Ok(from), Ok(to)) = (cell(from), cell(to)) {
            let _ = self
                .terminal
                .set_selection(Some(&Selection::new(from, to, false)));
        }
    }
}

impl Term {
    pub fn new(options: TermOptions) -> Self {
        let terminal = Terminal::new(TerminalOptions {
            cols: 80,
            rows: 24,
            ..Default::default()
        })
        .expect("memory for a terminal");
        let mut core = Core {
            terminal,
            theme: options.theme,
            font_size: options.font_size,
            style: Style::default(),
            blinked: false,
            fit: options.fit,
            remote_history: options.remote_history,
            keys: key::Encoder::new().expect("memory for an encoder"),
            mouse: mouse::Encoder::new().expect("memory for an encoder"),
            epoch: 0,
            dirty: true,
            scroll: Scroll {
                follow: true,
                ..Scroll::default()
            },
            focused: true,
            view: View::default(),
            selecting: None,
            guesses: Guesses::default(),
            unwrap: Unwrap::default(),
            told: None,
            insets: (0.0, 0.0),
        };
        core.apply_theme();
        core.allow_pictures();
        Self(Arc::new(Shared {
            core: Mutex::new(core),
            out: options.out,
            waker: Mutex::default(),
            frames: AtomicU64::new(0),
        }))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Core> {
        self.0.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn send(&self, out: Out) {
        (self.0.out)(out);
    }

    pub(crate) fn set_waker(&self, waker: GpuWaker) {
        *self.0.waker.lock().unwrap() = Some(waker);
    }

    pub(crate) fn count_frame(&self) {
        self.0.frames.fetch_add(1, Ordering::Relaxed);
    }

    /// Frames drawn since it was made.
    pub fn frames(&self) -> u64 {
        self.0.frames.load(Ordering::Relaxed)
    }

    /// Asks for a frame.
    fn wake(&self) {
        if let Some(waker) = &*self.0.waker.lock().unwrap() {
            waker.wake();
        }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Core) -> T) -> T {
        let value = {
            let mut core = self.lock();
            core.dirty = true;
            change(&mut core)
        };
        self.wake();
        value
    }

    /// Replaces the screen and its history with a Ghostty snapshot.
    pub fn restore(&self, snapshot: &[u8]) -> bool {
        // Decoding a long history takes a while: not under the lock.
        let terminal = match Decoder::from_slice(snapshot).decode() {
            Ok(terminal) => terminal,
            Err(error) => {
                log::warn!("a snapshot cannot be read: {error}");
                return false;
            }
        };
        self.change(|core| {
            core.terminal = terminal;
            core.allow_pictures();
            core.unwrap.reset();
            core.told = None;
            core.guesses.forget();
            core.apply_theme();
            core.scroll.velocity = 0.0;
        });
        true
    }

    /// Starts again with an empty screen.
    pub fn reset(&self) {
        self.change(|core| {
            core.terminal.reset();
            core.unwrap.reset();
            core.guesses.forget();
            core.epoch += 1;
        });
    }

    /// The size of the grid the next bytes are for.
    pub fn resize(&self, cols: u16, rows: u16) {
        self.change(|core| {
            core.guesses.forget();
            let cell = core.view.cell.unwrap_or(Cell::of(36.0, 0.0));
            let _ = core
                .terminal
                .resize(cols.max(1), rows.max(1), cell.w, cell.h);
            core.told = Some((cell.w, cell.h));
        });
    }

    /// Output of the program.
    pub fn write(&self, bytes: &[u8]) {
        picture::prepare_thread();
        // In pieces, so that a flood does not hold up a frame.
        for piece in bytes.chunks(32 << 10) {
            let mut core = self.lock();
            let piece = core.unwrap.feed(piece);
            core.terminal.vt_write(&piece);
            core.blinked = false;
            // The multiplexer on the computer is the terminal that answers
            // questions. A second answer from here would be typed text.
            core.terminal.events().for_each(drop);
            let core = &mut *core;
            core.guesses.heard(&core.terminal, Instant::now());
            core.dirty = true;
        }
        self.wake();
    }

    /// The person typed `bytes`, and an echo takes about `late`: what can be
    /// foreseen of it shows at once.
    pub fn foresee(&self, bytes: &[u8], late: Duration) {
        let other = {
            let mut core = self.lock();
            let core = &mut *core;
            core.guesses.late = late;
            let other = core.guesses.typed(bytes, &core.terminal, Instant::now());
            core.dirty |= other;
            other
        };
        if other {
            self.wake();
        }
    }

    pub fn set_theme(&self, theme: Theme) {
        self.change(|core| {
            core.theme = theme;
            core.apply_theme();
        });
    }

    /// Points. The grid that fits is sent as [`Out::Grid`].
    pub fn set_font_size(&self, size: f32) {
        self.change(|core| core.font_size = size);
    }

    pub fn set_style(&self, style: Style) {
        self.change(|core| core.style = style);
    }

    /// Hides the cursor for a moment, until told otherwise or until the
    /// program writes something.
    pub fn blink(&self, away: bool) {
        self.lock().blinked = away;
        self.wake();
    }

    /// Points above and below the grid that controls float over. History
    /// shows through there and fades out.
    pub fn set_insets(&self, top: f32, bottom: f32) {
        self.change(|core| core.insets = (top, bottom));
    }

    /// Draws again: the place it is shown in has another size.
    pub fn redraw(&self) {
        self.change(|core| core.dirty = true);
    }

    pub fn font_size(&self) -> f32 {
        self.lock().font_size
    }

    /// Without focus, the cursor is an outline.
    pub fn set_focused(&self, focused: bool) {
        self.change(|core| core.focused = focused);
    }

    /// A finger was put down: a fling stops under it.
    pub fn touch(&self) {
        self.change(|core| {
            core.scroll.touching = true;
            core.scroll.velocity = 0.0;
            core.scroll.carry = 0.0;
        });
    }

    /// The finger moved `dy` points at `x`, `y`.
    pub fn drag(&self, dy: f32, x: f32, y: f32) {
        let out = self.change(|core| {
            let pixels = -f64::from(dy * core.view.scale);
            if core.is_remote_scroll() {
                let rows = core.whole_rows(pixels);
                core.wheel(rows, x, y)
            } else {
                core.move_by(pixels);
                None
            }
        });
        out.into_iter().for_each(|out| self.send(out));
    }

    /// Where the cursor is, in points: left, top, and the height of a line.
    pub fn caret(&self) -> Option<(f32, f32, f32)> {
        let core = self.lock();
        let cell = core.view.cell?;
        let (x, y) = (core.terminal.cursor_x().ok()?, core.terminal.cursor_y().ok()?);
        let of = |at: f32| at / core.view.scale.max(1.0);
        Some((
            of(core.view.left + f32::from(x) * cell.w as f32),
            of(core.view.top + f32::from(y) * cell.h as f32),
            of(cell.h as f32),
        ))
    }

    /// The finger was lifted, moving at `velocity` points a second.
    pub fn fling(&self, velocity: f32) {
        self.change(|core| {
            core.scroll.touching = false;
            core.scroll.velocity = -f64::from(velocity * core.view.scale);
        });
    }

    pub(crate) fn fling_rows(&self, rows: i32) {
        let out = {
            let mut core = self.lock();
            let scale = core.view.scale.max(1.0);
            let (x, y) = (core.view.width / scale / 2.0, core.view.height / scale / 2.0);
            core.wheel(rows, x, y)
        };
        out.into_iter().for_each(|out| self.send(out));
    }

    pub fn scroll_to_end(&self) {
        self.change(|core| {
            core.scroll.follow = true;
            core.scroll.velocity = 0.0;
        });
    }

    /// Whether the newest row shows.
    pub fn at_end(&self) -> bool {
        self.lock().scroll.follow
    }

    /// A tap at a point, in points.
    pub fn tap(&self, x: f32, y: f32) -> Touched {
        let (touched, bytes) = {
            let mut core = self.lock();
            let at = core.cell_at(x, y);
            if let Some(link) = link(&core, at) {
                (Touched::Link(link), Vec::new())
            } else if core.reports_mouse() {
                let mut bytes = Vec::new();
                core.mouse_event(mouse::Action::Press, mouse::Button::Left, x, y, &mut bytes);
                core.mouse_event(mouse::Action::Release, mouse::Button::Left, x, y, &mut bytes);
                // A frame around the line to type in counts as the line.
                let cursor = core.terminal.cursor_y().map_or(0, u32::from);
                (Touched::Click { typing: at.y + 2 >= cursor }, bytes)
            } else {
                (Touched::Nothing, Vec::new())
            }
        };
        if !bytes.is_empty() {
            self.send(Out::Bytes(bytes));
        }
        touched
    }

    /// Selects the word at a point. Returns whether there is one.
    pub fn select_word(&self, x: f32, y: f32) -> bool {
        self.change(|core| {
            let at = core.cell_at(x, y);
            let Ok(cell) = core.terminal.grid_ref(Point::Viewport(at)) else {
                return false;
            };
            let options = SelectWordOptions::new(cell).with_boundary_codepoints(BOUNDARIES);
            let Ok(Some(word)) = core.terminal.select_word(options) else {
                return false;
            };
            let _ = core.terminal.set_selection(Some(&word));
            let start = core
                .terminal
                .point_from_grid_ref(&word.start(), ghostty_vt::terminal::PointSpace::Screen);
            core.selecting = start.ok().flatten();
            true
        })
    }

    /// Extends the selection to a point.
    pub fn select_to(&self, x: f32, y: f32) {
        self.change(|core| {
            let to = core.in_history(core.cell_at(x, y));
            if let (Some(from), Some(to)) = (core.selecting, to) {
                core.select(from, to);
            }
        });
    }

    pub fn select_all(&self) {
        self.change(|core| {
            if let Ok(Some(all)) = core.terminal.select_all() {
                let _ = core.terminal.set_selection(Some(&all));
            }
        });
    }

    pub fn clear_selection(&self) {
        self.change(|core| {
            let _ = core.terminal.set_selection(None);
            core.selecting = None;
        });
    }

    pub fn selected_text(&self) -> Option<String> {
        let core = self.lock();
        let selection = core.terminal.selection().ok()??;
        Some(core.text(&selection, true)).filter(|text| !text.is_empty())
    }

    /// The text on screen, without its history.
    pub fn screen_text(&self) -> String {
        let core = self.lock();
        let (Ok(cols), Ok(rows)) = (core.terminal.cols(), core.terminal.rows()) else {
            return String::new();
        };
        let cell = |x, y| core.terminal.grid_ref(Point::Active(PointCoordinate { x, y }));
        match (cell(0, 0), cell(cols - 1, u32::from(rows) - 1)) {
            (Ok(from), Ok(to)) => core.text(&Selection::new(from, to, false), false),
            _ => String::new(),
        }
    }

    /// What a key sends, in the encoding the program asked for.
    pub fn encode_key(&self, key: key::Key, mods: key::Mods, text: Option<&str>) -> Vec<u8> {
        let mut core = self.lock();
        let core = &mut *core;
        let mut bytes = Vec::new();
        let Ok(mut event) = key::Event::new() else {
            return bytes;
        };
        event
            .set_action(key::Action::Press)
            .set_key(key)
            .set_mods(mods)
            .set_utf8(text);
        if let Some(c) = text.and_then(|t| t.chars().next()) {
            event.set_unshifted_codepoint(c.to_ascii_lowercase());
        }
        core.keys
            .set_options_from_terminal(&core.terminal)
            // Option on the key row always means the Alt modifier.
            .set_macos_option_as_alt(key::OptionAsAlt::True);
        let _ = core.keys.encode_to_vec(&event, &mut bytes);
        bytes
    }

    /// What pasting `text` sends.
    pub fn encode_paste(&self, text: &str) -> Vec<u8> {
        let bracketed = self.lock().mode(Mode::BRACKETED_PASTE);
        let mut text = text.as_bytes().to_vec();
        let mut out = vec![0; text.len() + 16];
        let length = ghostty_vt::paste::encode(&mut text, bracketed, &mut out).unwrap_or(0);
        out.truncate(length);
        out
    }
}

/// The link under a cell: one the program marked, or text that is one.
fn link(core: &Core, at: PointCoordinate) -> Option<String> {
    let cell = core.terminal.grid_ref(Point::Viewport(at)).ok()?;
    if cell.cell().ok()?.has_hyperlink().unwrap_or(false) {
        let mut uri = vec![0; 4096];
        let length = cell.hyperlink_uri(&mut uri).ok()?;
        uri.truncate(length);
        return String::from_utf8(uri).ok();
    }
    let options = SelectWordOptions::new(cell)
        .with_boundary_codepoints(&['\0', ' ', '\t', '\'', '"', '│', '`', '<', '>', '，', '。', '）', '（']);
    let word = core.terminal.select_word(options).ok()??;
    let word = core.text(&word, true);
    let from = word.find("https://").or_else(|| word.find("http://"))?;
    let link = word[from..].trim_end_matches(['.', ',', ')', ']', ';', ':']);
    (link.len() > 10).then(|| link.to_owned())
}
