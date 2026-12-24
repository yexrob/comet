//! A real keyboard: the keys that type nothing, and shortcuts. Letters come
//! through [`crate::typist`], as on a phone, so every input method works.

use std::rc::Rc;

use nsh_core::{
    element::{KeyOptions, on_key_with},
    keymap::When,
    prelude::*,
};

/// A key and what is held with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stroke {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// As [`KEYS`] names it, or one character.
    pub key: &'static str,
}

const KEYS: [&str; 11] =
    ["up", "down", "left", "right", "home", "end", "pageup", "pagedown", "escape", "tab", "delete"];
const LETTERS: [&str; 46] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y",
    "z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "-", "=", "[", "]", "\\", ";", "'", ",", ".", "/",
];

/// All there are. `cmd`: Command goes there too, and is not this Mac's.
fn strokes(cmd: bool) -> Vec<Stroke> {
    let mut all = Vec::new();
    for held in 0..16_u8 {
        let of = |key| Stroke { cmd: held & 1 > 0, ctrl: held & 2 > 0, alt: held & 4 > 0, shift: held & 8 > 0, key };
        if held & 1 > 0 && !cmd {
            continue;
        }
        all.extend(KEYS.map(of));
        // Option alone types characters.
        if held & 3 > 0 {
            all.extend(LETTERS.map(of));
            all.push(of("space"));
        }
        if held & 5 > 0 {
            all.extend(["enter", "backspace"].map(of));
        }
    }
    // These stay with this Mac, whatever is in front.
    all.retain(|s| !(s.cmd && !s.ctrl && !s.shift && matches!(s.key, "q" | "h" | "m" | "w") || s.cmd && s.ctrl && matches!(s.key, "f" | "s")));
    // Switching apps and Spotlight never come here.
    all.retain(|s| !(s.cmd && matches!(s.key, "tab" | "space")));
    all
}

fn written(s: &Stroke) -> String {
    let held = [(s.cmd, "cmd+"), (s.ctrl, "ctrl+"), (s.alt, "alt+"), (s.shift, "shift+")];
    held.iter().filter(|(on, _)| *on).map(|(_, name)| *name).chain([s.key]).collect()
}

/// `out` gets each while `on`. On a phone nothing happens.
pub fn board(cmd: bool, on: impl Fn() -> bool + 'static, out: impl Fn(Stroke) + 'static) {
    if !crate::ui::on_mac() {
        return;
    }
    let out = Rc::new(out);
    let on = computed(on);
    effect(move || {
        if !on.get() {
            return;
        }
        for stroke in strokes(cmd) {
            let out = out.clone();
            let how = KeyOptions { when: When::Always, repeat: true, ..KeyOptions::default() };
            on_key_with(&written(&stroke), how, move |_| out(stroke));
        }
    });
}

#[cfg(test)]
mod tests {
    use nsh_core::keymap::Keystroke;

    use super::*;

    #[test]
    fn each_is_a_key_and_none_is_the_systems() {
        for stroke in strokes(true) {
            let line = written(&stroke);
            let parsed = Keystroke::parse_with(&line, true).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(parsed.reserved(nsh_core::platform::Os::MacOs), None, "{line}");
        }
        assert!(strokes(false).iter().all(|s| !s.cmd));
        assert!(strokes(true).contains(&Stroke { cmd: true, key: "c", ..Stroke::default() }));
    }
}
