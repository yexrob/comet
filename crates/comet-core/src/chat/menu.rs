//! What an agent's own lists on its screen say, to be chosen from elsewhere.
//! They are for people and may change: what is not understood is no list.

use super::Leave;

/// A list with numbers, as Codex has for its models: a number takes a row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Menu {
    pub title: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub number: u32,
    pub name: String,
    pub means: String,
    pub current: bool,
}

/// The list that is open on a screen: it ends with the keys that work there.
pub fn menu(screen: &str) -> Option<Menu> {
    let lines: Vec<&str> = screen.lines().collect();
    let end = lines.iter().rposition(|l| !l.trim().is_empty())?;
    if !lines[end].trim_end().ends_with("esc back") {
        return None;
    }
    let start = lines[..end].iter().rposition(|l| row(l).is_some_and(|r| r.number == 1))?;
    let mut rows: Vec<Row> = Vec::new();
    for line in &lines[start..end] {
        match row(line) {
            Some(row) if row.number as usize == rows.len() + 1 => rows.push(row),
            _ => {
                // What it means goes on, far to the right.
                let more = line.trim();
                if let Some(last) = rows.last_mut()
                    && !last.means.is_empty()
                    && line.starts_with("        ")
                {
                    last.means = format!("{} {more}", last.means);
                }
            }
        }
    }
    let title = lines[..start].iter().rev().map(|l| l.trim()).find(|l| l.starts_with("Select ") || l.ends_with("Reasoning") || l.ends_with("Permissions"));
    Some(Menu { title: title.unwrap_or_default().to_owned(), rows })
}

fn row(line: &str) -> Option<Row> {
    let line = line.trim_start();
    let line = line.strip_prefix('›').unwrap_or(line).trim();
    let (number, rest) = line.split_once(". ")?;
    let number = number.parse().ok()?;
    let (name, means) = rest.trim().split_once("  ").unwrap_or((rest.trim(), ""));
    let current = name.contains("(current)");
    let name = name.replace("(current)", "").replace("(default)", "");
    Some(Row { number, name: name.trim().to_owned(), means: means.trim().to_owned(), current })
}

/// What an agent may do now, by the line under the one it is typed into. Its
/// record has that only from the next message on. Codex says there no more
/// than that it plans.
pub fn stands(screen: &str) -> Option<Leave> {
    const NAMES: [(&str, Leave); 5] = [
        ("manual mode", Leave::Ask),
        ("accept edits", Leave::Edits),
        ("plan mode", Leave::Plan),
        ("auto mode", Leave::Auto),
        ("bypass permissions", Leave::All),
    ];
    screen.lines().rev().filter(|l| !l.trim().is_empty()).take(5).find_map(|line| {
        if line.contains("  Plan mode") {
            return Some(Leave::Plan);
        }
        let said = line.trim_start().trim_start_matches('│').trim_start().strip_prefix(['⏵', '⏸'])?;
        let said = said.trim_start_matches(['⏵', '\u{fe0e}', '\u{fe0f}']).trim_start();
        NAMES.iter().find(|(name, _)| said.starts_with(name)).map(|n| n.1)
    })
}

/// Claude Code makes its conversation shorter now. What is said meanwhile
/// waits until that is done, and the keys to send it at once do nothing,
/// though its screen still names them.
pub fn compacts(screen: &str) -> bool {
    screen.lines().any(|line| {
        let said = line.trim_start().strip_prefix(['·', '✢', '✳', '✶', '✻', '✽', '*']);
        said.is_some_and(|l| l.trim_start().starts_with("Compacting conversation…"))
    })
}

/// Words wait for Claude Code that two keys send at once. A list of tasks
/// may stand below them, and a narrow screen breaks the line.
pub fn can_send_now(screen: &str) -> bool {
    let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut told = words.split("⎿ Queued · ").skip(1);
    !compacts(screen) && told.any(|l| l.chars().take(60).collect::<String>().contains("to send now"))
}

/// Codex asks once more before it may do everything, in a box over its line.
pub fn is_sure_of_all(screen: &str) -> bool {
    let Some(at) = screen.rfind("Enable full access?") else { return false };
    let asked = &screen[at..];
    let pointed = asked.lines().any(|l| l.trim().strip_prefix('›').is_some_and(|l| l.trim().starts_with("1. Yes")));
    pointed && asked.contains("esc back")
}

/// What Codex says it was last told that it may do. A narrow screen breaks
/// the line.
pub fn given(screen: &str) -> Option<Leave> {
    let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    let (_, name) = words.rsplit_once("• Permission selection requested: ")?;
    ["Ask for approval", "Approve for me", "Full Access", "Read Only"].into_iter().find(|n| name.starts_with(n)).and_then(leave_named)
}

/// The row of Codex' permissions that is one of these.
pub fn leave_named(name: &str) -> Option<Leave> {
    Some(match name {
        "Ask for approval" => Leave::Edits,
        "Approve for me" => Leave::Auto,
        "Full Access" => Leave::All,
        "Read Only" => Leave::Read,
        _ => return None,
    })
}

/// Claude Code asks once more before it changes the model of a conversation
/// that has begun, and Return would say yes.
pub fn is_sure(screen: &str) -> bool {
    let Some(at) = screen.rfind("Switch model?") else { return false };
    let asked = &screen[at..];
    asked.contains("esc to cancel") && asked.lines().any(|l| l.trim().strip_prefix('❯').is_some_and(|l| l.trim().starts_with("1. Yes")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_codex_is_read() {
        let screen = "• 1. Not this\n\n  Select Reasoning Level for GPT-6.2 Sol\n\n  1. Low (default)    Fast responses with\n                      lighter reasoning\n› 2. Medium (current) Balances\n  3. More reasoning…  Max and Ultra\n\n  enter default · s session · esc back\n\n";
        let menu = menu(screen).unwrap();
        assert_eq!(menu.title, "Select Reasoning Level for GPT-6.2 Sol");
        let names: Vec<_> = menu.rows.iter().map(|r| (r.number, r.name.as_str(), r.current)).collect();
        assert_eq!(names[0], (1, "Low", false));
        assert_eq!(menu.rows[0].means, "Fast responses with lighter reasoning");
        assert_eq!(names[2], (3, "More reasoning…", false));
        assert_eq!(names[1].0, 2);
        assert!(super::menu("  1. One\n  2. Two\n\n› Ask Codex to do anything\n").is_none());
    }

    #[test]
    fn words_that_wait_can_be_sent_at_once() {
        let screen = |hint: &str, does: &str, below: &str| {
            format!("⏺ OK\n\n❯ and the tests\n{hint}\n\n{does}\n{below}\n────\n❯ Press up to edit queued messages\n────\n  ⏵⏵ auto mode on\n\n")
        };
        let hint = "  ⎿  Queued · ctrl+x ctrl+s to send now";
        assert!(can_send_now(&screen(hint, "✶ Baking… (2s · ↓ 9 tokens)", "")));
        let tasks = "  ◻ One more thing to do\n".repeat(20);
        assert!(can_send_now(&screen(hint, "✶ Baking… (2s)", &tasks)));
        assert!(can_send_now(&screen("  ⎿  Queued · ctrl+x\n     ctrl+s to send now", "✶ Baking…", "")));
        assert!(!can_send_now(&screen("", "✶ Baking…", "")));
        // The keys do nothing then.
        let shorter = screen(hint, "· Compacting conversation… (4s · ↓ 14 tokens)", "");
        assert!(compacts(&shorter) && !can_send_now(&shorter));
        // Words about it are not it.
        assert!(!compacts(&screen(hint, "⏺ Compacting conversation… takes long", "")));
    }

    #[test]
    fn what_it_may_do_is_read_off_the_last_line() {
        let foot = |line: &str| stands(&format!("⏺ plan mode on\n────\n❯ \n────\n  {line}\n\n\n"));
        assert_eq!(foot("⏸ manual mode on · ? for shortcuts · ← for …"), Some(Leave::Ask));
        assert_eq!(foot("⏵⏵ accept edits on · esc to interrupt"), Some(Leave::Edits));
        assert_eq!(foot("⏸ plan mode on (shift+tab to cycle)"), Some(Leave::Plan));
        assert_eq!(foot("⏵⏵ auto mode on · 1 shell · ↓ to manage"), Some(Leave::Auto));
        assert_eq!(foot("⏵⏵ bypass permissions on"), Some(Leave::All));
        assert_eq!(foot("← for agents             Plan mode · ⚠ 1 · f2"), Some(Leave::Plan));
        assert_eq!(foot("← for agents         ⚠ 1 warning · f2 to view"), None);
        // While it asks, shift and tab would say yes.
        assert_eq!(stands(" Do you want to create n8.txt?\n ❯ 1. Yes\n   2. Yes, and switch to accept edits\n      commands) for this session (shift+tab)\n   3. No\n tab to amend · esc to cancel\n"), None);
    }

    #[test]
    fn the_permissions_of_codex_are_a_list() {
        let menu = menu("  Update Model Permissions\n\n› 1. Ask for approval (current)\n  2. Approve for me\n  3. Full Access\n  4. Read Only\n\n  enter select · esc back\n").unwrap();
        assert_eq!(menu.title, "Update Model Permissions");
        assert!(menu.rows[0].current);
        assert_eq!(menu.rows.iter().filter_map(|r| leave_named(&r.name)).collect::<Vec<_>>(), [Leave::Edits, Leave::Auto, Leave::All, Leave::Read]);
    }

    #[test]
    fn codex_says_what_it_was_told() {
        let said = "• Permission selection requested: Full Access\n\n› go\n\n• Permission selection requested: Approve for\nme\n\n• Working (5s)\n";
        assert_eq!(given(said), Some(Leave::Auto));
        assert_eq!(given("• OK\n"), None);
        let asks = "    Enable full access?\n    When Codex runs\n  › 1. Yes, continue anyway\n    2. Cancel\n    enter select · esc back\n────\n› Ask Codex to do anything\n────\n  gpt-5.4 default · /w\n";
        assert!(is_sure_of_all(asks));
        // No list of its own, or the choice would seem to be made.
        assert_eq!(menu(asks), None);
        assert!(!is_sure_of_all(said));
    }

    #[test]
    fn it_is_known_when_claude_code_asks_once_more() {
        let asks = "  Switch model?\n  Your next response will be slower\n\n  ❯ 1. Yes, switch to Sonnet 5.6\n    2. No, go back\n\n  enter to confirm · esc to cancel\n";
        assert!(is_sure(asks));
        assert!(!is_sure(&asks.replace("  ❯ 1", "    1").replace("    2.", "  ❯ 2.")));
        assert!(!is_sure("❯ /model sonnet\n  Set model to Sonnet 5.6"));
    }
}
