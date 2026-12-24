//! An agent that asks before it does something. What it asks and the keys
//! that answer are read off its screen: agents record neither.

/// What waits for a yes or a no.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// The agent's question, in its own words.
    pub question: String,
    /// What it wants to do, such as a command. May be empty.
    pub what: String,
    /// The keys that allow it this once.
    pub allow: Vec<u8>,
    pub deny: Vec<u8>,
    /// Tells two of the same words apart, where the agent says it asks.
    pub nth: u64,
}

/// Finds the question on a screen: a list of numbered answers of which the
/// first says yes, one of the others says no, and one is pointed at.
pub fn ask(screen: &str) -> Option<Ask> {
    let lines: Vec<&str> = screen.lines().map(|line| line.trim_matches(|c: char| c.is_whitespace() || c == '│')).collect();
    let first = lines.iter().rposition(|line| answer(line).is_some_and(|(n, _)| n == 1))?;
    let answers: Vec<&str> = lines[first..].iter().filter_map(|line| answer(line)).map(|(_, text)| text).collect();
    let pointed = lines[first..].iter().any(|line| line.starts_with(['❯', '›']) && answer(line).is_some());
    let no = answers.iter().skip(1).any(|text| text.starts_with("No"));
    if !pointed || !no || !answers[0].starts_with("Yes") {
        return None;
    }
    let above = &lines[..first];
    let at = above.iter().rposition(|line| line.ends_with('?'))?;
    // Codex shows the command after its question, Claude Code before.
    let command = |line: &&&str| !line.is_empty() && !line.starts_with(['─', '╭', '╌', '━']);
    let below = above[at + 1..].iter().find_map(|line| line.strip_prefix("$ "));
    let what = below.map(str::to_owned).unwrap_or_else(|| {
        let top = above[..at].iter().rposition(|line| line.starts_with(['─', '╭', '━'])).map_or(0, |top| top + 1);
        // Under the box's title; without one there is nothing to show.
        above[top..at].iter().filter(command).nth(1).map(|line| (*line).to_owned()).unwrap_or_default()
    });
    Some(Ask {
        question: above[at].to_owned(),
        what,
        allow: if answers[0].ends_with("(y)") { b"y".to_vec() } else { b"1".to_vec() },
        deny: b"\x1b".to_vec(),
        nth: 0,
    })
}

/// `❯ 1. Yes` is the answer 1, `Yes`.
fn answer(line: &str) -> Option<(u32, &str)> {
    let (number, text) = line.trim_start_matches(['❯', '›']).trim_start().split_once(". ")?;
    Some((number.parse().ok()?, text.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_asks_to_run_a_command() {
        let screen = "\
● Let me apply it.

────────────────────────────────────────
 Bash command

   pnpm db:migrate
   Apply the migration

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for: pnpm db:*
   3. No

 Esc to cancel · Tab to amend";
        let ask = ask(screen).unwrap();
        assert_eq!(ask.question, "Do you want to proceed?");
        assert_eq!(ask.what, "pnpm db:migrate");
        assert_eq!((ask.allow, ask.deny), (b"1".to_vec(), b"\x1b".to_vec()));
    }

    #[test]
    fn codex_asks_to_run_a_command() {
        let screen = "\
  Would you like to run the following command?

  Reason: it needs the network

  $ pnpm install

› 1. Yes, proceed (y)
  2. Yes, and don't ask again for commands that start with `pnpm install` (p)
  3. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel";
        let ask = ask(screen).unwrap();
        assert_eq!(ask.what, "pnpm install");
        assert_eq!(ask.allow, b"y");
    }

    #[test]
    fn a_list_in_what_an_agent_says_is_no_question() {
        assert_eq!(ask("Which one?\n1. Yes\n2. No\n"), None);
        assert_eq!(ask("Pick a theme?\n❯ 1. Dark\n  2. Light\n"), None);
        assert_eq!(ask("$ ls\n"), None);
    }
}
