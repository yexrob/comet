//! Pictures of a conversation, and where their pixels are. A record holds
//! them as text of megabytes, which is read only for those that are looked at.

use crate::{
    artifact::Kind,
    host::quote,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Pic {
    /// A file on the computer.
    File(String),
    /// Inside Claude Code's record: which conversation, which line, and
    /// which picture there.
    Kept { home: Option<String>, session: String, line: String, nth: usize },
    /// Not a picture: another file that went with the words.
    Other(String),
    /// There was one. No more is known.
    Unseen,
}

impl Pic {
    /// A script that prints a kept picture as base64.
    pub(crate) fn find(&self) -> Option<String> {
        let Pic::Kept { home, session, line, nth } = self else { return None };
        let plain = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !plain(session) || !plain(line) {
            return None;
        }
        let which = quote(&format!("\"uuid\":\"{line}\""));
        let home = home.as_deref().map_or("\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}\"".into(), quote);
        Some(format!(
            "find() {{ LC_ALL=C grep -h -F {which} {home}/projects/*/{session}.jsonl 2>/dev/null |\n\
             LC_ALL=C grep '\"type\":\"user\"' | head -n 1 | LC_ALL=C tr ',{{}}' '\\n\\n\\n' | LC_ALL=C grep '^\"data\":\"' |\n\
             sed -n '{}p' | cut -d '\"' -f 4; }}\n",
            nth + 1
        ))
    }
}

/// Takes the pictures out of a person's words: the paths of those this app
/// put on the computer, and the marks an agent leaves for them.
pub(crate) fn taken_out(text: &str) -> (String, Vec<Pic>) {
    let (mut pics, mut marks) = (Vec::new(), 0);
    let mut words = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[Image #").and_then(|r| r.trim_start_matches(|c: char| c.is_ascii_digit()).strip_prefix(']')) {
            marks += 1;
            rest = after.strip_prefix(' ').unwrap_or(after);
            continue;
        }
        let starts = words.is_empty() || words.ends_with(char::is_whitespace);
        if starts && rest.starts_with('/') {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            if is_sent(&rest[..end]) {
                let path = rest[..end].to_owned();
                pics.push(if Kind::of(&path) == Kind::Image { Pic::File(path) } else { Pic::Other(path) });
                rest = &rest[end..];
                rest = rest.strip_prefix(' ').unwrap_or(rest);
                continue;
            }
        }
        let next = rest.chars().next().expect("not empty");
        words.push(next);
        rest = &rest[next.len_utf8()..];
    }
    pics.extend(std::iter::repeat_n(Pic::Unseen, marks));
    (words.trim().to_owned(), pics)
}

/// `…/comet.XXXXXX/name.png`: see `put_file`.
fn is_sent(path: &str) -> bool {
    let mut parts = path.rsplit('/');
    let (Some(_), Some(folder)) = (parts.next(), parts.next()) else { return false };
    folder.strip_prefix("comet.").is_some_and(|x| x.len() == 6 && x.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_sent_is_a_picture_and_no_text() {
        let sent = "/var/folders/x/T/comet.Ab12Cd/IMG_1.jpg";
        assert_eq!(taken_out(&format!("{sent} 改成 /w/a.png 这样")), ("改成 /w/a.png 这样".into(), vec![Pic::File(sent.into())]));
        let other = sent.replace(".jpg", ".pdf");
        assert_eq!(taken_out(&format!("{other} 看看")), ("看看".into(), vec![Pic::Other(other)]));
        assert_eq!(taken_out("看 [Image #12] 这里"), ("看 这里".into(), vec![Pic::Unseen]));
        assert_eq!(taken_out("[Image #a]"), ("[Image #a]".into(), vec![]));
    }

    /// The script, run as on the computer.
    #[test]
    fn a_kept_picture_is_found_by_its_line() {
        let home = std::env::temp_dir().join(format!("comet-pic-{}", std::process::id()));
        let folder = home.join("projects/p");
        std::fs::create_dir_all(&folder).unwrap();
        let line = |uuid: &str, parent: &str, data: &str| {
            format!(
                r#"{{"parentUuid":"{parent}","type":"user","message":{{"content":[{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"QUFB"}}}},{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"{data}"}}}}]}},"uuid":"{uuid}"}}"#
            )
        };
        std::fs::write(folder.join("s-1.jsonl"), [line("b", "a", "QkJC"), line("c", "b", "Q0ND")].join("\n") + "\n").unwrap();
        let pic = |line: &str| Pic::Kept { home: None, session: "s-1".into(), line: line.into(), nth: 1 };
        for (at, data) in [("b", "QkJC\n"), ("c", "Q0ND\n"), ("d", "")] {
            let script = pic(at).find().unwrap() + "find\n";
            let out = std::process::Command::new("/bin/sh").args(["-c", &script]).env("CLAUDE_CONFIG_DIR", &home).output().unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), data);
        }
        assert_eq!(pic("x' y").find(), None);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
