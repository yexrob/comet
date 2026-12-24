//! An agent that asks which of several. Its record says what it asks; the
//! answer is typed into the list on its screen, one key at a time, each
//! chosen by what the screen shows then: someone may have begun it there.

use super::Question;

/// What was chosen for one question.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    /// Which of its options, from 0.
    pub chosen: Vec<usize>,
    /// An answer in one's own words.
    pub own: String,
}

impl Pick {
    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty() && self.own.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    Left,
    Right,
    Enter,
    /// Empties the line that is typed in.
    Clear,
    Digit(usize),
    Words(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    label: String,
    /// Has its box a tick, where it has one.
    ticked: bool,
}

/// What of the list is on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// Question `at`, its rows with the one for own words last.
    Asks { at: usize, rows: Vec<String>, ticked: Vec<bool>, pointed: Option<usize> },
    /// All answers, to be sent.
    Review,
}

/// Letters and digits only: lines wrap anywhere on a narrow screen.
fn bare(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `❯ 2. [✔] Pear` as (is pointed at, 2, its row).
fn row(line: &str) -> Option<(bool, usize, Row)> {
    let line = line.trim();
    let bare = line.strip_prefix(['❯', '›']);
    let (number, rest) = bare.unwrap_or(line).trim_start().split_once(". ")?;
    let number = number.parse().ok()?;
    let rest = rest.trim();
    let boxed = rest.strip_prefix('[').and_then(|r| r.split_once(']')).filter(|(mark, _)| mark.chars().count() == 1);
    let (ticked, label) = match boxed {
        Some((mark, label)) => (mark != " ", label),
        None => (false, rest),
    };
    Some((bare.is_some(), number, Row { label: label.trim().to_owned(), ticked }))
}

/// Finds the list of one of `questions` on a screen.
pub fn shown(screen: &str, questions: &[Question]) -> Option<Shown> {
    let lines: Vec<&str> = screen.lines().collect();
    let starts = (0..lines.len()).rev().filter(|&at| row(lines[at]).is_some_and(|(_, n, _)| n == 1));
    for start in starts {
        let (mut rows, mut pointed) = (Vec::new(), None);
        for line in &lines[start..] {
            if let Some((here, number, row)) = row(line)
                && number == rows.len() + 1
            {
                if here {
                    pointed = Some(rows.len());
                }
                rows.push(row);
            } else if let Some(rest) = line.trim().strip_prefix(['❯', '›'])
                && matches!(rest.trim(), "Submit" | "Next")
            {
                pointed = Some(rows.len());
            }
        }
        if rows[0].label.starts_with("Submit answers") {
            return Some(Shown::Review);
        }
        // The question is what stands right above.
        let above = lines[..start].iter().rev().skip_while(|l| l.trim().is_empty()).take_while(|l| !l.trim().is_empty());
        let mut above: Vec<&str> = above.copied().collect();
        above.reverse();
        let above = bare(&above.concat());
        let fits = |q: &Question| {
            let asked = bare(&q.text);
            !above.is_empty()
                && (above.ends_with(&asked) || asked.ends_with(&above))
                && rows.len() > q.options.len()
                && q.options.iter().zip(&rows).all(|((label, _), row)| {
                    let seen = bare(&row.label);
                    // A long one goes on in the next line.
                    bare(label).starts_with(&seen) && (!seen.is_empty() || bare(label).is_empty())
                        || seen == bare(label)
                })
        };
        if let Some(at) = questions.iter().position(fits) {
            let count = questions[at].options.len() + 1;
            let pointed = pointed.map(|p: usize| if p >= rows.len() { count } else { p });
            rows.truncate(count);
            let (rows, ticked) = rows.into_iter().map(|r| (r.label, r.ticked)).unzip();
            return Some(Shown::Asks { at, rows, ticked, pointed });
        }
    }
    None
}

/// The next key on the way to `picks`, one for each question. `settled`
/// counts the questions already answered as chosen.
pub fn next(shown: &Shown, questions: &[Question], picks: &[Pick], settled: &mut usize) -> Option<Press> {
    let Shown::Asks { at, rows, ticked, pointed } = shown else {
        return Some(if *settled >= questions.len() { Press::Digit(1) } else { Press::Left });
    };
    let at = *at;
    let own = rows.len() - 1;
    let writes = |label: &str| !label.starts_with("Type something");
    // Digits and arrows are text where one types.
    let typing = *pointed == Some(own) && writes(&rows[own]);
    if at != *settled {
        return Some(match (typing, at < *settled) {
            (true, _) => Press::Up,
            (_, true) => Press::Right,
            _ => Press::Left,
        });
    }
    let (question, pick) = (questions.get(at)?, picks.get(at)?);
    let begins = |label: &str| {
        let (label, wanted) = (bare(label), bare(&pick.own));
        writes(&rows[own]) && wanted.starts_with(&label) && label.is_empty() == wanted.is_empty()
    };
    if !question.many {
        if pick.own.is_empty() {
            let chosen = *pick.chosen.first()?;
            if typing {
                return Some(Press::Up);
            }
            *settled += 1;
            return Some(Press::Digit(chosen + 1));
        }
        return Some(match () {
            () if *pointed != Some(own) => Press::Down,
            () if begins(&rows[own]) => {
                *settled += 1;
                Press::Enter
            }
            () if writes(&rows[own]) => Press::Clear,
            () => Press::Words(pick.own.clone()),
        });
    }
    let wrong = (0..own).find(|i| ticked[*i] != pick.chosen.contains(i));
    if let Some(wrong) = wrong {
        return Some(if *pointed == Some(own) { Press::Up } else { Press::Digit(wrong + 1) });
    }
    let words = !pick.own.is_empty();
    if words && !(begins(&rows[own]) && ticked[own]) {
        return Some(match () {
            () if pointed.is_some_and(|p| p > own) => Press::Up,
            () if *pointed != Some(own) => Press::Down,
            () if writes(&rows[own]) => Press::Clear,
            () => Press::Words(pick.own.clone()),
        });
    }
    if !words && ticked[own] {
        return Some(if *pointed == Some(own) { Press::Up } else { Press::Digit(own + 1) });
    }
    if pointed.is_some_and(|p| p > own) {
        *settled += 1;
        return Some(Press::Enter);
    }
    Some(Press::Down)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked() -> Vec<Question> {
        let options = |all: &[&str]| all.iter().map(|o| ((*o).to_owned(), String::new())).collect();
        vec![
            Question { header: "Color".into(), text: "Which color?".into(), many: false, options: options(&["Red", "Green", "Blue"]) },
            Question { header: "Fruit".into(), text: "Which fruits?".into(), many: true, options: options(&["Apple", "Pear", "Plum"]) },
        ]
    }

    // As Claude Code 2.1.355 draws them.
    const FIRST: &str = "❯ ask two\n\n────────\n  Ask  Color   Fruit   Submit\n\n  Which\n  color?\n\n  ❯ 1. Red\n       Warm. 1. of all\n    2. Green\n       Calm\n    3. Blue\n       Cold\n    4. Type something else\n\n  ←/→ to switch · enter to select · esc to cancel";
    const MANY: &str = "  Ask  Color ✔   Fruit ✔   Submit\n\n  Which fruits?\n\n  ❯ 1. [✔] Apple\n           Round\n    2. [ ] Pear\n    3. [✔] Plum\n    4. [ ] Type something else\n       Next\n\n  ←/→ to switch";
    const REVIEW: &str = "  Ask  Color ✔   Fruit ✔   Submit\n\n  Color:  Green\n  Fruit:  Apple\n\n  ❯ 1. Submit answers\n    2. Cancel\n";

    fn press(screen: &str, picks: &[Pick], settled: &mut usize) -> Option<Press> {
        next(&shown(screen, &asked())?, &asked(), picks, settled)
    }

    fn pick(chosen: &[usize], own: &str) -> Pick {
        Pick { chosen: chosen.to_vec(), own: own.into() }
    }

    #[test]
    fn the_list_is_read_off_the_screen() {
        let Some(Shown::Asks { at, rows, pointed, .. }) = shown(FIRST, &asked()) else { panic!() };
        assert_eq!((at, pointed, rows.len()), (0, Some(0), 4));
        let Some(Shown::Asks { at, ticked, .. }) = shown(MANY, &asked()) else { panic!() };
        assert_eq!((at, ticked), (1, vec![true, false, true, false]));
        assert_eq!(shown(REVIEW, &asked()), Some(Shown::Review));
        assert_eq!(shown("❯ 1. Yes\n  2. No", &asked()), None);
        // Another question with the same answers is not this one.
        assert_eq!(shown(&FIRST.replace("Which\n", "Whose\n"), &asked()), None);
    }

    #[test]
    fn each_key_follows_from_what_is_shown() {
        let picks = [pick(&[1], ""), pick(&[0], "")];
        let mut settled = 0;
        assert_eq!(press(FIRST, &picks, &mut settled), Some(Press::Digit(2)));
        // Plum was ticked by someone at the computer.
        assert_eq!(press(MANY, &picks, &mut settled), Some(Press::Digit(3)));
        let right = MANY.replace("3. [✔]", "3. [ ]");
        assert_eq!(press(&right, &picks, &mut settled), Some(Press::Down));
        assert_eq!(settled, 1);
        let last = right.replace("❯", " ").replace("       Next", "  ❯    Next");
        assert_eq!(press(&last, &picks, &mut settled), Some(Press::Enter));
        assert_eq!(press(REVIEW, &picks, &mut settled), Some(Press::Digit(1)));
        // Never sent before each was gone through.
        assert_eq!(press(REVIEW, &picks, &mut 0), Some(Press::Left));
    }

    #[test]
    fn own_words_are_typed_only_where_they_are_read_as_words() {
        let picks = [pick(&[], "3 种都要"), Pick::default()];
        let mut settled = 0;
        assert_eq!(press(FIRST, &picks, &mut settled), Some(Press::Down));
        let there = FIRST.replace("❯ 1", "  1").replace("  4. Type", "❯ 4. Type");
        assert_eq!(press(&there, &picks, &mut settled), Some(Press::Words("3 种都要".into())));
        let other = there.replace("Type something else", "别的");
        assert_eq!(press(&other, &picks, &mut settled), Some(Press::Clear));
        let typed = there.replace("Type something else", "3 种都要");
        assert_eq!(press(&typed, &picks, &mut settled), Some(Press::Enter));
        assert_eq!(settled, 1);
    }
}
