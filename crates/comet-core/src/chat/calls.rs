//! What can be named in a message to an agent: its commands and skills, and
//! the files of the folder it works in.
//!
//! - Claude Code is asked as a program that embeds it would ask: the answer
//!   to `initialize` lists all of them, the person's own too. No model is
//!   called; hooks and MCP servers stay off, and nothing is saved.
//! - Codex tells its skills over its app server. Its commands it does not.

use std::io::Read;

use serde_json::{Value, json};

use super::usage::{Plan, ask_codex};
use crate::{Fault, Result, host::quote};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Without the sign before it.
    pub name: String,
    pub about: String,
    /// The words it takes, as its maker writes them.
    pub takes: String,
    /// The person's or the project's own, not its maker's.
    pub own: bool,
    /// Called by `$name`.
    pub skill: bool,
}

const CLAUDE: &str = r#"
c=$HOME/.local/bin/claude
[ -x "$c" ] || c=$(command -v claude) || exit 0
within() { if command -v timeout > /dev/null; then timeout 15 "$@"; else perl -e 'alarm 15; exec @ARGV' "$@"; fi; }
printf '%s\n' '{"type":"control_request","request_id":"1","request":{"subtype":"initialize"}}' |
within "$c" -p --input-format stream-json --output-format stream-json --verbose --no-session-persistence \
  --strict-mcp-config --settings '{"disableAllHooks":true}' 2>/dev/null | LC_ALL=C grep '"type":"control_response"'
"#;

pub(crate) fn script(plan: Plan, home: Option<&str>, cwd: &str) -> String {
    let start = format!("{}cd {} 2>/dev/null || exit 0\n", plan.at_home(home), quote(cwd));
    match plan {
        Plan::Claude => start + CLAUDE,
        Plan::Codex => {
            let ask = json!({"id": 2, "method": "skills/list", "params": {"cwds": [cwd]}}).to_string();
            // It goes there by itself.
            format!("{start}{}printf '%s\\n' \"$said\"\n", ask_codex(&ask))
        }
    }
}

pub(crate) fn read(plan: Plan, out: &str) -> Result<Vec<Call>> {
    let mut lines = out.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let failed = || Fault::Remote("it did not say".into());
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    match plan {
        Plan::Claude => {
            let all = lines.find_map(|l| l["response"]["response"]["commands"].as_array().cloned()).ok_or_else(failed)?;
            let call = |c: &Value| {
                let about = text(if c["menuDescription"].is_string() { &c["menuDescription"] } else { &c["description"] });
                // It says there whose it is.
                let about = c["descriptionEnding"].as_str().and_then(|end| about.strip_suffix(end.trim())).unwrap_or(&about).trim().to_owned();
                Call { name: text(&c["name"]), about, takes: text(&c["argumentHint"]), own: c["builtin"] != true, skill: false }
            };
            Ok(all.iter().map(call).filter(|c| !c.name.is_empty() && !c.name.starts_with('_')).collect())
        }
        Plan::Codex => {
            let all = lines.find_map(|l| l["result"]["data"].as_array().cloned()).ok_or_else(failed)?;
            let skills = all.iter().filter_map(|d| d["skills"].as_array()).flatten().filter(|s| s["enabled"] != false);
            let call = |s: &Value| {
                let short = &s["interface"]["shortDescription"];
                let about = text(if short.is_string() { short } else { &s["description"] });
                Call { name: text(&s["name"]), about, takes: String::new(), own: s["scope"] != "system", skill: true }
            };
            Ok(skills.map(call).filter(|c| !c.name.is_empty()).collect())
        }
    }
}

/// How many files are listed at once.
const MOST: usize = 8000;
/// Those that were searched for.
const FOUND: usize = 300;

/// The names go through `gzip`: they are much alike.
const PATHS: &str = r#"
all() {
  # Macs without the tools for it ask to install them when `git` is run.
  d=$PWD
  while [ -n "$d" ] && [ ! -e "$d/.git" ]; do d=${d%/*}; done
  if [ -n "$d" ]; then
    git ls-files -coz --exclude-standard 2>/dev/null | tr '\0' '\n' | grep . && return
  fi
  # Looking into the folders of a home would ask the person for leave.
  if [ "$(pwd -P)" = "$(cd && pwd -P)" ] || [ "$PWD" = / ]; then ls -p; return; fi
  find . -maxdepth 6 \( -name '.?*' -o -name node_modules -o -name target -o -name __pycache__ \) -prune -o -type f -print 2>/dev/null | cut -c 3-
}
"#;

pub(crate) fn paths_script(cwd: &str, like: Option<&str>) -> String {
    let only = match like.map(pattern).filter(|p| !p.is_empty()) {
        Some(p) => format!("LC_ALL=C grep -iE {} | head -n {}", quote(&p), FOUND + 1),
        None => format!("head -n {}", MOST + 1),
    };
    format!("cd {} 2>/dev/null || exit 1\n{PATHS}\nall | {only} | gzip -c\n", quote(cwd))
}

/// Its letters in that order, whatever is between them.
fn pattern(like: &str) -> String {
    let one = |c: char| match c {
        c if c.is_ascii_alphanumeric() || !c.is_ascii() => c.to_string(),
        '^' | '\\' => format!("\\{c}"),
        c => format!("[{c}]"),
    };
    like.chars().filter(|c| !c.is_control()).map(one).collect::<Vec<_>>().join(".*")
}

pub(crate) fn read_paths(out: &[u8]) -> Result<(Vec<String>, bool)> {
    let failed = |_| Fault::Remote("the folder is not there".into());
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(out).read_to_end(&mut bytes).map_err(failed)?;
    let all: Vec<String> = String::from_utf8_lossy(&bytes).lines().map(str::to_owned).collect();
    let more = all.len() == MOST + 1 || all.len() == FOUND + 1;
    Ok((all, more))
}

/// How well `name` answers to what was typed: less is better.
pub fn fit(typed: &str, name: &str) -> Option<u32> {
    let (typed, whole) = (typed.to_lowercase(), name.to_lowercase());
    let last = whole.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    // Of two alike the shorter one is meant, and the one not so deep.
    let long = (whole.len().min(400) + 20 * whole.trim_end_matches('/').matches('/').count().min(20)) as u32;
    let class = match () {
        () if typed.is_empty() || whole.trim_end_matches('/') == typed => 0,
        () if whole.starts_with(&typed) || last.starts_with(&typed) => 1,
        () if last.split(['-', '_', '.', ' ', ':']).any(|w| w.starts_with(&typed)) => 2,
        () if last.contains(&typed) => 3,
        () if whole.contains(&typed) => 4,
        () if has(last, &typed) => 5,
        () if has(&whole, &typed) => 6,
        () => return None,
    };
    Some(class * 1000 + long)
}

/// Whether it has those letters in that order.
fn has(name: &str, typed: &str) -> bool {
    let mut left = name.chars();
    typed.chars().all(|c| left.any(|l| l == c))
}

#[cfg(test)]
mod tests {
    use std::{io::Write, process::{Command, Stdio}};

    use super::*;

    fn run(script: &str, home: &std::path::Path) -> Vec<u8> {
        let mut sh = Command::new("/bin/sh").env("HOME", home).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        sh.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        sh.wait_with_output().unwrap().stdout
    }

    #[test]
    fn files_of_a_folder() {
        let root = std::env::temp_dir().join(format!("comet-paths-{}", std::process::id()));
        for name in ["a b/截图 1.png", "src/main.rs", "node_modules/x/i.js", ".hidden/y", "o'k/^z[1].txt"] {
            let path = root.join("it's").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let at = root.join("it's");
        let list = |like: Option<&str>, home: &std::path::Path| {
            let (mut all, more) = read_paths(&run(&paths_script(at.to_str().unwrap(), like), home)).unwrap();
            all.sort();
            assert!(!more);
            all
        };
        assert_eq!(list(None, &root), ["a b/截图 1.png", "o'k/^z[1].txt", "src/main.rs"]);
        assert_eq!(list(Some("SMR"), &root), ["src/main.rs"]);
        assert_eq!(list(Some("^z[1]"), &root), ["o'k/^z[1].txt"]);
        assert_eq!(list(Some("截1"), &root), ["a b/截图 1.png"]);
        // Nothing is looked into there.
        assert_eq!(list(None, &at.canonicalize().unwrap()), ["a b/", "node_modules/", "o'k/", "src/"]);
        assert!(read_paths(&run(&paths_script("/not/there", None), &root)).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_meant_comes_first() {
        fn best(typed: &str, names: &[&'static str]) -> Vec<&'static str> {
            let mut all: Vec<_> = names.iter().filter_map(|n| Some((fit(typed, n)?, *n))).collect();
            all.sort();
            all.into_iter().map(|(_, n)| n).collect()
        }
        assert_eq!(best("chat", &["src/chats/deep/x.rs", "a/wechat.rs", "src/chat.rs", "README.md"]), ["src/chat.rs", "a/wechat.rs", "src/chats/deep/x.rs"]);
        assert_eq!(best("rev", &["security-review", "recap-ever", "review"]), ["review", "security-review", "recap-ever"]);
        assert_eq!(best("src/", &["src/a/b.rs", "src/z.rs", "lib/src/q.rs"]), ["src/z.rs", "src/a/b.rs", "lib/src/q.rs"]);
    }

    #[test]
    fn their_answers() {
        let claude = r#"{"type":"system"}
{"type":"control_response","response":{"subtype":"success","response":{"commands":[
{"name":"hi","description":"Say hi (user)","argumentHint":"<name>","source":"user","descriptionEnding":" (user)"},
{"name":"compact","description":"Free up context","argumentHint":"","builtin":true},
{"name":"__remote","description":"x","builtin":true}]}}}"#.replace(",\n", ",").replace("[\n", "[");
        let all = read(Plan::Claude, &claude).unwrap();
        assert_eq!(all.iter().map(|c| (&*c.name, &*c.about, &*c.takes, c.own)).collect::<Vec<_>>(), [("hi", "Say hi", "<name>", true), ("compact", "Free up context", "", false)]);
        let codex = r#"{"id":2,"result":{"data":[{"cwd":"/w","skills":[{"name":"tidy","description":"Tidies","scope":"user","enabled":true},{"name":"off","scope":"user","enabled":false},{"name":"imagegen","description":"long","interface":{"shortDescription":"Pictures"},"scope":"system","enabled":true}]}]}}"#;
        let all = read(Plan::Codex, codex).unwrap();
        assert_eq!(all.iter().map(|c| (&*c.name, &*c.about, c.own, c.skill)).collect::<Vec<_>>(), [("tidy", "Tidies", true, true), ("imagegen", "Pictures", false, true)]);
        assert!(read(Plan::Claude, "").is_err());
    }
}
