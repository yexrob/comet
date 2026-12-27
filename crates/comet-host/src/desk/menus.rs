//! The menu bar of a program: what is in it, and choosing from it.

use std::time::{Duration, Instant};

use comet_link::wire::Item;

use super::{
    ax::{Element, Value},
    windows,
};

/// No menu is worth more time, or is read by anybody to its end.
const LONGEST: Duration = Duration::from_secs(2);
const MOST: usize = 150;
/// Menus in menus in menus.
const DEEPEST: usize = 4;

/// The menus of the program that has this window, without the one of the
/// apple: that one is of the Mac.
pub fn read(window: u32) -> Vec<Item> {
    let until = Instant::now() + LONGEST;
    bar(window).iter().skip(1).filter_map(|menu| Some(line(menu, 0, until)?.1)).filter(|menu| !menu.title.is_empty()).collect()
}

fn bar(window: u32) -> Vec<Element> {
    let program = windows::pane(window).and_then(|pane| Element::program(pane.pid));
    program.and_then(|program| program.element("AXMenuBar")).map(|bar| bar.elements("AXChildren")).unwrap_or_default()
}

/// What is in the menu that opens from here.
fn inside(children: Vec<Element>) -> Vec<Element> {
    children.first().map(|menu| menu.elements("AXChildren")).unwrap_or_default()
}

/// One line, and all that opens from it.
fn line(of: &Element, deep: usize, until: Instant) -> Option<(Element, Item)> {
    let [title, able, mark, key, modifiers, glyph, children] =
        of.several(["AXTitle", "AXEnabled", "AXMenuItemMarkChar", "AXMenuItemCmdChar", "AXMenuItemCmdModifiers", "AXMenuItemCmdGlyph", "AXChildren"]);
    let mut item = Item {
        title: title.text().unwrap_or_default(),
        keys: keys(&key, &modifiers, &glyph),
        dim: able.flag() == Some(false),
        checked: mark.text().is_some_and(|mark| !mark.is_empty()),
        items: Vec::new(),
    };
    if deep < DEEPEST {
        for child in inside(children.elements()).iter().take(MOST) {
            if Instant::now() > until {
                break;
            }
            item.items.extend(line(child, deep + 1, until).map(|(_, item)| item));
        }
    }
    Some((of.clone(), item))
}

/// `⇧⌘T`, as the menu writes it.
fn keys(key: &Value, modifiers: &Value, glyph: &Value) -> String {
    let named = match glyph.number() {
        Some(0x02) => "⇥",
        Some(0x04) => "⌤",
        Some(0x09) => "␣",
        Some(0x0a) => "⌦",
        Some(0x0b | 0x0d) => "↩",
        Some(0x17) => "⌫",
        Some(0x1b) => "⎋",
        Some(0x64) => "←",
        Some(0x65) => "→",
        Some(0x68) => "↑",
        Some(0x6a) => "↓",
        _ => "",
    };
    let key = key.text().filter(|key| key.chars().all(|c| !c.is_control()) && !key.is_empty());
    let Some(key) = Some(named.to_owned()).filter(|named| !named.is_empty()).or(key) else { return String::new() };
    let modifiers = modifiers.number().unwrap_or(0);
    // The Command key is there unless they say that it is not.
    let marks = [(4, "⌃"), (2, "⌥"), (1, "⇧")].iter().filter(|(bit, _)| modifiers & bit != 0).map(|(_, mark)| *mark);
    marks.chain((modifiers & 8 == 0).then_some("⌘")).chain([&*key]).collect()
}

/// Goes the way that [`read`] showed, and chooses what is at its end, if that
/// is still there.
pub fn pick(window: u32, path: &[u32], title: &str) -> bool {
    let mut lines: Vec<Element> =
        bar(window).into_iter().skip(1).filter(|menu| menu.text("AXTitle").is_some_and(|title| !title.is_empty())).collect();
    let Some((last, way)) = path.split_last() else { return false };
    for step in way {
        let Some(line) = lines.get(*step as usize) else { return false };
        lines = inside(line.elements("AXChildren"));
    }
    let Some(line) = lines.get(*last as usize) else { return false };
    line.text("AXTitle").as_deref() == Some(title) && line.does("AXPress")
}
