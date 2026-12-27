//! Moves the pointer and presses keys.
//!
//! What it does at the edges of a display, and letting go of all that is held
//! when a phone is gone, is as TailRemote does it (AGPL-3.0,
//! <https://github.com/LewisOrton/tailremote>).

use comet_link::wire::{Button, DeskDoes};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMainDisplayID, CGMouseButton,
    CGPreflightPostEventAccess, CGRequestPostEventAccess, CGScrollEventUnit,
};

use super::{Hands, Spot, fit};

pub fn may_touch() -> bool {
    CGPreflightPostEventAccess()
}

pub fn ask_to_touch() -> bool {
    CGRequestPostEventAccess()
}

/// Where events go: the system, or a test.
type Post = Box<dyn FnMut(&CGEvent) + Send>;

pub struct Mac {
    /// The display, or the one that the window is on: nothing goes beyond.
    bounds: CGRect,
    /// From where the phone counts: the corner of the display, or of the
    /// window.
    from: CGPoint,
    window: bool,
    /// What is looked at now, once nothing is held any more: a window that is
    /// dragged by its title would run away from the finger otherwise.
    next: Option<Spot>,
    at: Option<CGPoint>,
    buttons: Vec<Button>,
    keys: Vec<u16>,
    /// Scrolling that was too little for a pixel.
    rest: (f64, f64),
    post: Post,
}

impl Default for Mac {
    fn default() -> Self {
        Self::with(Box::new(|event| CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event))))
    }
}

/// Key, its flag, and the flag of the one key: some apps tell left from right.
const MODIFIERS: [(u16, u64); 6] = [
    (0x37, 0x10_0000 | 0x08),   // Command
    (0x38, 0x02_0000 | 0x02),   // Shift
    (0x3a, 0x08_0000 | 0x20),   // Option
    (0x3b, 0x04_0000 | 0x01),   // Control
    (0x39, 0x01_0000),          // Caps Lock
    (0x3f, 0x80_0000),          // Fn
];

impl Mac {
    fn with(post: Post) -> Self {
        let bounds = CGDisplayBounds(CGMainDisplayID());
        Self {
            bounds,
            from: bounds.origin,
            window: false,
            next: None,
            at: None,
            buttons: Vec::new(),
            keys: Vec::new(),
            rest: (0.0, 0.0),
            post,
        }
    }

    fn flags(&self) -> CGEventFlags {
        CGEventFlags(MODIFIERS.iter().filter(|(key, _)| self.keys.contains(key)).fold(0, |all, (_, flag)| all | flag))
    }

    /// From the points of what is looked at to the desktop's.
    fn place(&self, x: f64, y: f64) -> CGPoint {
        let CGRect { origin, size } = self.bounds;
        CGPoint {
            x: (self.from.x + x).clamp(origin.x, origin.x + (size.width - 1.0).max(0.0)),
            y: (self.from.y + y).clamp(origin.y, origin.y + (size.height - 1.0).max(0.0)),
        }
    }

    fn now_at(&mut self, spot: Spot) {
        match spot {
            Spot::Display(display) => {
                self.bounds = CGDisplayBounds(display);
                self.from = self.bounds.origin;
                self.window = false;
            }
            Spot::Window(place) => {
                let display = fit::display(&place).1;
                self.bounds = CGRect::new(CGPoint::new(display.x, display.y), CGSize::new(display.wide, display.high));
                self.from = CGPoint::new(place.x, place.y);
                self.window = true;
            }
        }
    }

    fn mouse(&mut self, kind: CGEventType, at: CGPoint, button: Button, more: &[(CGEventField, i64)]) {
        let which = match button {
            Button::Left => CGMouseButton::Left,
            Button::Right => CGMouseButton::Right,
            Button::Middle => CGMouseButton::Center,
        };
        let Some(event) = CGEvent::new_mouse_event(None, kind, at, which) else { return };
        for (field, value) in more {
            CGEvent::set_integer_value_field(Some(&event), *field, *value);
        }
        self.send(&event, CGEventFlags(0));
    }

    fn send(&mut self, event: &CFRetained<CGEvent>, more: CGEventFlags) {
        CGEvent::set_flags(Some(event), CGEventFlags(self.flags().0 | more.0));
        (self.post)(event);
    }

    /// Some things take a press only where the pointer already is, and a drag
    /// ends where it was last. What said that it moved there may be lost.
    fn goes(&mut self, x: f64, y: f64) -> CGPoint {
        let at = self.place(x, y);
        if self.at != Some(at) {
            self.point(x, y);
        }
        at
    }

    fn press(&mut self, at: CGPoint, button: Button, down: bool, clicks: u32) {
        let kind = match (button, down) {
            (Button::Left, true) => CGEventType::LeftMouseDown,
            (Button::Left, false) => CGEventType::LeftMouseUp,
            (Button::Right, true) => CGEventType::RightMouseDown,
            (Button::Right, false) => CGEventType::RightMouseUp,
            (Button::Middle, true) => CGEventType::OtherMouseDown,
            (Button::Middle, false) => CGEventType::OtherMouseUp,
        };
        self.buttons.retain(|b| *b != button);
        if down {
            self.buttons.push(button);
        }
        self.at = Some(at);
        self.mouse(kind, at, button, &[(CGEventField::MouseEventClickState, i64::from(clicks.clamp(1, 3)))]);
        if self.buttons.is_empty()
            && let Some(next) = self.next.take()
        {
            self.now_at(next);
        }
    }

    fn key(&mut self, code: u16, down: bool, text: Option<char>, more: u64) {
        self.keys.retain(|k| *k != code);
        if down {
            self.keys.push(code);
        }
        let Some(event) = CGEvent::new_keyboard_event(None, code, down) else { return };
        if MODIFIERS.iter().any(|(key, _)| *key == code) {
            CGEvent::set_type(Some(&event), CGEventType::FlagsChanged);
        } else if let Some(c) = text {
            write(&event, c);
        }
        self.send(&event, CGEventFlags(more));
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '\n' | '\r' => {
                    self.key(0x24, true, None, 0);
                    self.key(0x24, false, None, 0);
                }
                '\t' => {
                    self.key(0x30, true, None, 0);
                    self.key(0x30, false, None, 0);
                }
                c => {
                    // Any character, whatever the layout: the code is of no
                    // meaning beside the text.
                    let (code, shift) = key_of(c).unwrap_or((0, false));
                    for down in [true, false] {
                        self.key(code, down, Some(c), if shift { SHIFT } else { 0 });
                    }
                }
            }
        }
    }
}

const SHIFT: u64 = 0x02_0000;

fn write(event: &CGEvent, c: char) {
    let mut units = [0; 2];
    let units = c.encode_utf16(&mut units);
    // SAFETY: as many units as said.
    unsafe { CGEvent::keyboard_set_unicode_string(Some(event), units.len() as _, units.as_ptr()) };
}

impl Hands for Mac {
    fn show(&mut self, spot: Spot) {
        if self.window && !self.buttons.is_empty() {
            self.next = Some(spot);
        } else {
            self.now_at(spot);
        }
    }

    fn point(&mut self, x: f64, y: f64) {
        let to = self.place(x, y);
        let before = self.at.unwrap_or(to);
        self.at = Some(to);
        let CGRect { origin, size } = self.bounds;
        let (mut dx, mut dy) = ((to.x - before.x).round() as i64, (to.y - before.y).round() as i64);
        // A hidden Dock and hot corners want to be pushed against.
        // Not from a window: nobody sees there what would come out.
        if !self.window {
            if x <= 0.0 {
                dx = dx.min(-4);
            } else if to.x >= origin.x + size.width - 1.0 {
                dx = dx.max(4);
            }
            if to.y >= origin.y + size.height - 1.0 {
                dy = dy.max(4);
            }
        }
        let (kind, button) = match self.buttons.first() {
            None => (CGEventType::MouseMoved, Button::Left),
            Some(Button::Left) => (CGEventType::LeftMouseDragged, Button::Left),
            Some(Button::Right) => (CGEventType::RightMouseDragged, Button::Right),
            Some(Button::Middle) => (CGEventType::OtherMouseDragged, Button::Middle),
        };
        self.mouse(kind, to, button, &[(CGEventField::MouseEventDeltaX, dx), (CGEventField::MouseEventDeltaY, dy)]);
    }

    fn does(&mut self, what: &DeskDoes) {
        match what {
            DeskDoes::Press { x, y, button, down, clicks } => {
                let at = self.goes(*x, *y);
                self.press(at, *button, *down, *clicks);
            }
            DeskDoes::Tap { x, y, button, clicks, .. } => {
                let at = self.goes(*x, *y);
                self.press(at, *button, true, *clicks);
                self.press(at, *button, false, *clicks);
            }
            DeskDoes::Scroll { x, y, dx, dy } => {
                let whole = |rest: &mut f64, more: f64| {
                    *rest += more.clamp(-4000.0, 4000.0);
                    let now = rest.trunc();
                    *rest -= now;
                    now as i32
                };
                let (dx, dy) = (whole(&mut self.rest.0, *dx), whole(&mut self.rest.1, *dy));
                if (dx, dy) == (0, 0) {
                    return;
                }
                let at = self.place(*x, *y);
                if let Some(event) = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, dy, dx, 0) {
                    CGEvent::set_location(Some(&event), at);
                    self.send(&event, CGEventFlags(0));
                }
            }
            DeskDoes::Key { keysym, down } => match named(*keysym) {
                Some((code, more)) => self.key(code, *down, None, more),
                None => {
                    let Some(c) = char_of(*keysym) else { return };
                    match key_of(c) {
                        Some((code, shift)) => {
                            // Shortcuts go by the key; its text would hide it.
                            let plain = self.flags().0 & !SHIFT == 0;
                            self.key(code, *down, plain.then_some(c), if shift { SHIFT } else { 0 });
                        }
                        None if *down => self.text(c.encode_utf8(&mut [0; 4])),
                        None => {}
                    }
                }
            },
            DeskDoes::Text(text) => self.text(text),
            DeskDoes::Type { gone, text, .. } => {
                for _ in 0..*gone {
                    self.key(0x33, true, None, 0);
                    self.key(0x33, false, None, 0);
                }
                self.text(text);
            }
            // The keys the Apple menu names for it.
            DeskDoes::Lock => {
                let keys = [0xffeb, 0xffe3, u32::from('q')];
                for keysym in keys {
                    self.does(&DeskDoes::Key { keysym, down: true });
                }
                for keysym in keys.into_iter().rev() {
                    self.does(&DeskDoes::Key { keysym, down: false });
                }
            }
            // Done by whoever hears them.
            DeskDoes::Clipboard(_) | DeskDoes::Show { .. } | DeskDoes::Scrolled { .. } | DeskDoes::Mend => {}
            DeskDoes::Look { .. } | DeskDoes::Open { .. } | DeskDoes::Thumb { .. } | DeskDoes::Icon { .. } => {}
            DeskDoes::Menus { .. } | DeskDoes::Pick { .. } | DeskDoes::Close { .. } | DeskDoes::Bring { .. } => {}
        }
    }

    fn let_go(&mut self) {
        for button in std::mem::take(&mut self.buttons) {
            let at = self.at.unwrap_or(self.bounds.origin);
            self.press(at, button, false, 1);
        }
        for key in self.keys.clone() {
            self.key(key, false, None, 0);
        }
        self.rest = (0.0, 0.0);
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        self.let_go();
    }
}

fn char_of(keysym: u32) -> Option<char> {
    match keysym {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(keysym),
        0x0100_0000..=0x0110_ffff => char::from_u32(keysym - 0x0100_0000),
        _ => None,
    }
}

/// Keys without a character: the code and the flag that such keys carry.
fn named(keysym: u32) -> Option<(u16, u64)> {
    const FN: u64 = 0x80_0000;
    const PAD: u64 = 0x20_0000;
    Some(match keysym {
        0xff08 => (0x33, 0),
        0xff09 => (0x30, 0),
        0xff0d | 0xff8d => (0x24, 0),
        0xff1b => (0x35, 0),
        0xffff => (0x75, FN),
        0xff50 => (0x73, FN),
        0xff51 => (0x7b, FN | PAD),
        0xff52 => (0x7e, FN | PAD),
        0xff53 => (0x7c, FN | PAD),
        0xff54 => (0x7d, FN | PAD),
        0xff55 => (0x74, FN),
        0xff56 => (0x79, FN),
        0xff57 => (0x77, FN),
        0xffbe..=0xffc9 => {
            const F: [u16; 12] = [0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f];
            (F[(keysym - 0xffbe) as usize], FN)
        }
        0xffe1 | 0xffe2 => (0x38, 0),
        0xffe3 | 0xffe4 => (0x3b, 0),
        0xffe5 => (0x39, 0),
        // Option and Command, as Macs name them over VNC.
        0xffe7..=0xffea => (0x3a, 0),
        0xffeb | 0xffec => (0x37, 0),
        _ => return None,
    })
}

/// Where a character is on a US keyboard, and whether it takes Shift.
fn key_of(c: char) -> Option<(u16, bool)> {
    const KEYS: [(&str, &str, &[u16]); 4] = [
        ("`1234567890-=", "~!@#$%^&*()_+", &[0x32, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1a, 0x1c, 0x19, 0x1d, 0x1b, 0x18]),
        ("qwertyuiop[]\\", "QWERTYUIOP{}|", &[0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x10, 0x20, 0x22, 0x1f, 0x23, 0x21, 0x1e, 0x2a]),
        ("asdfghjkl;'", "ASDFGHJKL:\"", &[0x00, 0x01, 0x02, 0x03, 0x05, 0x04, 0x26, 0x28, 0x25, 0x29, 0x27]),
        ("zxcvbnm,./ ", "ZXCVBNM<>?\u{0}", &[0x06, 0x07, 0x08, 0x09, 0x0b, 0x2d, 0x2e, 0x2b, 0x2f, 0x2c, 0x31]),
    ];
    KEYS.iter().find_map(|(plain, shifted, codes)| {
        let find = |row: &str| row.chars().position(|k| k == c);
        find(plain).map(|n| (codes[n], false)).or_else(|| find(shifted).map(|n| (codes[n], true)))
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Type, key, flags without those of one side, and where.
    type Did = (u32, i64, u64, (f64, f64));

    /// Nothing reaches the system.
    fn hands() -> (Mac, Arc<Mutex<Vec<Did>>>) {
        let did = Arc::new(Mutex::new(Vec::new()));
        let to = did.clone();
        let mut mac = Mac::with(Box::new(move |event| {
            let key = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
            let at = CGEvent::location(Some(event));
            to.lock().unwrap().push((CGEvent::r#type(Some(event)).0, key, CGEvent::flags(Some(event)).0 & 0xff_0000, (at.x, at.y)));
        }));
        mac.bounds = CGRect::new(CGPoint { x: 100.0, y: 50.0 }, CGSize { width: 1000.0, height: 600.0 });
        mac.from = mac.bounds.origin;
        (mac, did)
    }

    #[test]
    fn a_window_that_is_dragged_does_not_run_away() {
        let (mut mac, did) = hands();
        (mac.window, mac.from) = (true, CGPoint { x: 300.0, y: 100.0 });
        let press = |down| DeskDoes::Press { x: 10.0, y: 5.0, button: Button::Left, down, clicks: 1 };
        mac.does(&press(true));
        mac.point(30.0, 5.0);
        // It has followed. The finger still counts from where it was.
        let place = comet_link::wire::Area { x: 320.0, y: 100.0, wide: 400.0, high: 300.0 };
        mac.show(Spot::Window(place));
        mac.point(31.0, 5.0);
        assert_eq!(did.lock().unwrap().last().unwrap().3, (331.0, 105.0));
        mac.does(&press(false));
        assert_eq!((mac.from.x, mac.from.y), (320.0, 100.0));
        // What sticks out of a window has places beyond its corner.
        (mac.bounds, mac.from) = (CGRect::new(CGPoint::ZERO, CGSize { width: 1000.0, height: 600.0 }), CGPoint { x: 320.0, y: 100.0 });
        mac.point(-50.0, -120.0);
        assert_eq!(did.lock().unwrap().last().unwrap().3, (270.0, 0.0));
    }

    #[test]
    fn a_shortcut_holds_its_modifier_and_lets_go_of_it() {
        let (mut mac, did) = hands();
        mac.does(&DeskDoes::Key { keysym: 0xffeb, down: true });
        mac.does(&DeskDoes::Key { keysym: u32::from('c'), down: true });
        mac.does(&DeskDoes::Key { keysym: u32::from('c'), down: false });
        // The phone is gone before it lets go.
        mac.let_go();
        let did: Vec<_> = did.lock().unwrap().iter().map(|d| (d.0, d.1, d.2)).collect();
        assert_eq!(did, [(12, 0x37, 0x10_0000), (10, 8, 0x10_0000), (11, 8, 0x10_0000), (12, 0x37, 0)]);
    }

    #[test]
    fn a_drag_stays_on_the_display_and_ends_with_the_phone() {
        let (mut mac, did) = hands();
        mac.does(&DeskDoes::Press { x: 10.0, y: 20.0, button: Button::Left, down: true, clicks: 1 });
        mac.point(5000.0, 30.0);
        drop(mac);
        let did: Vec<_> = did.lock().unwrap().iter().map(|d| (d.0, d.3)).collect();
        assert_eq!(did, [(5, (110.0, 70.0)), (1, (110.0, 70.0)), (6, (1099.0, 80.0)), (2, (1099.0, 80.0))]);
    }

    #[test]
    fn a_drag_is_whole_when_its_moves_are_lost() {
        let (mut mac, did) = hands();
        for (x, down) in [(10.0, true), (60.0, false)] {
            mac.does(&DeskDoes::Press { x, y: 20.0, button: Button::Left, down, clicks: 1 });
        }
        let did: Vec<_> = did.lock().unwrap().iter().map(|d| (d.0, d.3)).collect();
        let (from, to) = ((110.0, 70.0), (160.0, 70.0));
        assert_eq!(did, [(5, from), (1, from), (6, to), (2, to)]);
    }

    #[test]
    fn a_tap_goes_there_first() {
        let (mut mac, did) = hands();
        let tap = DeskDoes::Tap { tap: 1, x: 10.0, y: 20.0, button: Button::Right, clicks: 1, seen: None };
        mac.does(&tap);
        mac.does(&tap);
        let did: Vec<_> = did.lock().unwrap().iter().map(|d| (d.0, d.3)).collect();
        let at = (110.0, 70.0);
        // The second time it is there already. Nothing stays held.
        assert_eq!(did, [(5, at), (3, at), (4, at), (3, at), (4, at)]);
        assert!(mac.buttons.is_empty());
    }

    #[test]
    fn small_scrolls_add_up_and_text_needs_no_layout() {
        let (mut mac, did) = hands();
        for _ in 0..4 {
            mac.does(&DeskDoes::Scroll { x: 1.0, y: 1.0, dx: 0.0, dy: 0.3 });
        }
        assert_eq!(did.lock().unwrap().len(), 1);
        mac.does(&DeskDoes::Text("A彗\n".into()));
        let keys: Vec<_> = did.lock().unwrap()[1..].iter().map(|d| (d.0, d.1, d.2)).collect();
        assert_eq!(keys, [(10, 0, SHIFT), (11, 0, SHIFT), (10, 0, 0), (11, 0, 0), (10, 0x24, 0), (11, 0x24, 0)]);
        did.lock().unwrap().clear();
        mac.does(&DeskDoes::Type { run: 1, n: 1, field: 1, stale: false, gone: 1, text: "b".into() });
        let keys: Vec<_> = did.lock().unwrap().iter().map(|d| (d.0, d.1)).collect();
        assert_eq!(keys, [(10, 0x33), (11, 0x33), (10, 0x0b), (11, 0x0b)]);
    }
}
