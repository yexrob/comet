//! What has the keyboard: text typed for one field must not end up in
//! another. Which one it is the system tells whoever may press keys.

use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use comet_link::wire::Field;

use super::ax::Element;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C-unwind" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// So many fields are known again when they get the keyboard back.
const KNOWN: usize = 64;

/// Something on the screen, and its number.
struct Known(Element, u32);

static FIELDS: Mutex<(u32, VecDeque<Known>)> = Mutex::new((0, VecDeque::new()));

/// Blocks for as long as the program in front takes to answer.
pub fn now() -> Field {
    // SAFETY: it only asks. True while any password field has the keyboard,
    // also in programs that do not say so themselves.
    let hidden = unsafe { IsSecureEventInputEnabled() } != 0;
    let nothing = Field { secret: hidden, ..Field::default() };
    let Some(all) = Element::all() else { return nothing };
    let window = || {
        let program = all.element("AXFocusedApplication")?;
        program.element("AXFocusedWindow").or(Some(program))
    };
    // One that says nothing of its fields has at least a window.
    let Some(what) = all.element("AXFocusedUIElement").or_else(window) else { return nothing };
    let [role, kind] = what.several(["AXRole", "AXSubrole"]).map(|name| name.text().unwrap_or_default());
    // A page that is only read has places for letters too, but nobody may
    // change what is there.
    let text = matches!(&*role, "AXTextField" | "AXTextArea" | "AXComboBox") || what.may_set("AXSelectedTextRange");
    let writes = text && what.may_set("AXValue");
    let caret = if writes { what.caret() } else { None };
    Field { id: number(what), secret: hidden || kind == "AXSecureTextField", writes, caret }
}

fn number(what: Element) -> u32 {
    let mut fields = FIELDS.lock().unwrap();
    let (last, known) = &mut *fields;
    if let Some(Known(_, id)) = known.iter().find(|Known(other, _)| *other == what) {
        return *id;
    }
    if *last == 0 {
        // Not what this program said before it was started again.
        *last = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.as_secs() as u32);
    }
    *last = last.wrapping_add(1).max(1);
    known.push_back(Known(what, *last));
    if known.len() > KNOWN {
        known.pop_front();
    }
    *last
}

#[cfg(test)]
mod tests {
    use objc2_core_foundation::CFString;

    use super::*;

    #[test]
    fn a_field_keeps_its_number() {
        let named = |name: &str| number(Element(CFString::from_str(name).into()));
        let (first, second) = (named("subject"), named("message"));
        assert_ne!(first, second);
        assert_eq!(named("subject"), first);
        assert!(first > 1_700_000_000);
        for n in 0..KNOWN {
            named(&n.to_string());
        }
        assert_ne!(named("subject"), first);
    }
}
