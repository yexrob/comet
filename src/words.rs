//! What the app says, in English and in Chinese. The words lie in `locales/`,
//! both side by side, and are asked for by their key where they are shown:
//! what shows them follows the language.

/// The framework's `t!`, for unit tests too: they have no app around them
/// whose language it could ask for.
macro_rules! t {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::words::said($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*])
    };
}
pub(crate) use t;

#[cfg(not(test))]
pub fn said(key: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    nsh_core::i18n::translate(key, None, args)
}

#[cfg(test)]
pub use tests::said;

/// What is said of `n` things: English says it differently of one, so there
/// is a `key.one` and a `key.more`.
pub fn count(key: &str, n: usize) -> String {
    t!(&format!("{key}.{}", if n == 1 { "one" } else { "more" }), n = n)
}

#[cfg(test)]
pub mod tests {
    use std::{
        cell::Cell,
        collections::{BTreeMap, BTreeSet},
        fmt::Display,
        path::Path,
        sync::LazyLock,
    };

    type Words = BTreeMap<String, BTreeMap<String, String>>;

    static WORDS: LazyLock<Words> = LazyLock::new(|| {
        rust_i18n_support::try_load_locales(concat!(env!("CARGO_MANIFEST_DIR"), "/locales"), |_| false, true).unwrap()
    });

    thread_local!(static SPOKEN: Cell<&'static str> = const { Cell::new("zh") });

    /// As `f` runs, all is said in this language. Else it is Chinese.
    pub fn speaking<T>(language: &'static str, f: impl FnOnce() -> T) -> T {
        let before = SPOKEN.replace(language);
        let made = f();
        SPOKEN.set(before);
        made
    }

    pub fn said(key: &str, args: &[(&str, &dyn Display)]) -> String {
        let text = WORDS[SPOKEN.get()].get(key).unwrap_or_else(|| panic!("no words for {key}"));
        args.iter().fold(text.clone(), |text, (name, value)| text.replace(&format!("%{{{name}}}"), &value.to_string()))
    }

    fn chinese(text: &str) -> bool {
        text.chars().any(|c| matches!(c, '\u{3000}'..='\u{303f}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}'))
    }

    /// The names of what is filled in.
    fn blanks(text: &str) -> BTreeSet<&str> {
        text.split("%{").skip(1).filter_map(|rest| rest.split('}').next()).collect()
    }

    /// The strings of the app's code, each with where it begins. Neither
    /// comments nor tests count.
    fn strings() -> Vec<(String, String)> {
        let (mut all, mut folders) = (Vec::new(), vec!["src".to_owned(), "mac/src".to_owned()]);
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(&folder)).unwrap() {
                let file = file.unwrap().path();
                let name = file.file_name().unwrap().to_string_lossy();
                if file.is_dir() {
                    folders.push(format!("{folder}/{name}"));
                    continue;
                }
                let code = std::fs::read_to_string(&file).unwrap();
                let code = ["#[cfg(test)]\nmod tests", "#[cfg(test)]\npub mod tests"].iter().fold(&*code, |code, tests| code.split(tests).next().unwrap());
                all.extend(strings_of(code).into_iter().map(|(line, text)| (format!("{folder}/{name}:{line}"), text)));
            }
        }
        all
    }

    fn strings_of(code: &str) -> Vec<(usize, String)> {
        let (mut all, mut at, mut line) = (Vec::new(), 0, 1);
        while let Some(found) = code[at..].find(['"', '\'', '/', '\n']) {
            at += found;
            let rest = &code[at + 1..];
            at += 1 + match code.as_bytes()[at] {
                b'\n' => {
                    line += 1;
                    0
                }
                b'/' if rest.starts_with('/') => rest.find('\n').unwrap_or(rest.len()),
                // One character, or a lifetime.
                b'\'' if rest.starts_with('\\') => rest[2..].find('\'').map_or(0, |end| end + 3),
                b'\'' => rest.chars().next().map(char::len_utf8).filter(|end| rest[*end..].starts_with('\'')).map_or(0, |end| end + 1),
                b'"' => {
                    let mut end = 0;
                    while rest.as_bytes()[end] != b'"' {
                        end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
                    }
                    all.push((line, rest[..end].to_owned()));
                    line += rest[..end].matches('\n').count();
                    end + 1
                }
                _ => 0,
            };
        }
        all
    }

    #[test]
    fn strings_are_told_from_the_code_around_them() {
        let code = "let a: &'static str = \"one\"; // \"none\"\nf('\"', '\\'', \"t\\\"wo\\\n  still\");\n\"three\"";
        assert_eq!(strings_of(code), [(1, "one".to_owned()), (2, "t\\\"wo\\\n  still".to_owned()), (4, "three".to_owned())]);
    }

    #[test]
    fn both_languages_say_all_of_it() {
        let (english, chinese_) = (&WORDS["en"], &WORDS["zh"]);
        assert_eq!(WORDS.len(), 2, "a language too many");
        for (key, text) in english {
            let other = chinese_.get(key).unwrap_or_else(|| panic!("{key} is not there in Chinese"));
            assert_eq!(blanks(text), blanks(other), "{key} is filled in differently");
            assert!(!text.trim().is_empty() && !other.trim().is_empty(), "{key} says nothing");
            assert!(key == "settings.language.zh" || !chinese(text), "{key} is not English: {text}");
        }
        for key in chinese_.keys() {
            assert!(english.contains_key(key), "{key} is not there in English");
        }
    }

    #[test]
    fn what_is_asked_for_is_there_and_all_of_it_is_used() {
        let areas: BTreeSet<&str> = WORDS["en"].keys().filter_map(|key| key.split('.').next()).collect();
        let mut unused: BTreeSet<&str> = WORDS["en"].keys().map(String::as_str).collect();
        let mut wrong = Vec::new();
        for (at, text) in strings() {
            // Only what looks like a key: an area, a dot, and more.
            let is_key = text.split_once('.').is_some_and(|(area, rest)| areas.contains(area) && !rest.is_empty())
                && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._{}".contains(c));
            if !is_key {
                continue;
            }
            // What is filled in as it runs may be anything.
            let (before, after) = text.split_once('{').map_or((&*text, None), |(before, rest)| (before, rest.split_once('}').map(|r| r.1)));
            let is_it = |key: &str| match after {
                Some(after) => key.len() > before.len() + after.len() && key.starts_with(before) && key.ends_with(after),
                None => key == text || key.strip_prefix(&*text).is_some_and(|form| matches!(form, ".one" | ".more")),
            };
            let had: Vec<_> = WORDS["en"].keys().filter(|key| is_it(key)).collect();
            unused.retain(|key| !had.iter().any(|had| had.as_str() == *key));
            if had.is_empty() {
                wrong.push(format!("{at}: {text}"));
            }
        }
        assert!(wrong.is_empty(), "no words for\n{}", wrong.join("\n"));
        assert!(unused.is_empty(), "never said\n{}", unused.into_iter().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn no_words_are_left_in_the_code() {
        // What stands in for a computer while the app is tried out.
        let demo = [("src/chat.rs", "报价单.pdf"), ("mac/src/here.rs", "我的 iPhone")];
        let left: Vec<String> = strings()
            .into_iter()
            .filter(|(at, text)| chinese(text) && !demo.iter().any(|(file, name)| at.starts_with(file) && text == name))
            .map(|(at, text)| format!("{at}: {text}"))
            .collect();
        assert!(left.is_empty(), "to be said in both languages\n{}", left.join("\n"));
    }
}
