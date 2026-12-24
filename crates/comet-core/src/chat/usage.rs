//! How much of its plan an agent has used: of the last five hours and of
//! seven days. The limits are the account's, not the conversation's.
//!
//! - Claude Code is asked: `claude -p /usage` prints it, which calls no
//!   model. Its customizations are off and nothing of it is saved.
//! - Codex is asked as an editor would: `account/rateLimits/read` of its
//!   app server. Where that does not work, the latest of the records it
//!   keeps with every answer counts, of whatever conversation.
//!
//! Only those lines leave the computer.

use serde_json::Value;

use super::feed::{now, utc};
use crate::{host::quote, Fault, Result, probe::PATH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Plan {
    Claude,
    Codex,
}

/// `None` for a limit the plan does not have.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub five: Option<Span>,
    pub week: Option<Span>,
    /// When it was so, in milliseconds since 1970.
    pub seen: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// In percent.
    pub used: f32,
    /// When it starts over, in milliseconds since 1970.
    pub resets: Option<u64>,
}

/// The one that `~/.local/bin` has is the one Claude Code updates itself.
/// It is ended when it takes too long; a Mac has no `timeout`, but `perl`.
const CLAUDE: &str = r#"
c=$HOME/.local/bin/claude
[ -x "$c" ] || c=$(command -v claude) || exit 0
cd /
within() { if command -v timeout > /dev/null; then timeout 17 "$@"; else perl -e 'alarm 17; exec @ARGV' "$@"; fi; }
within "$c" -p /usage --output-format stream-json --verbose \
  --no-session-persistence --safe-mode < /dev/null 2>/dev/null | LC_ALL=C grep -E '"type":"(assistant|result)"'
"#;

/// The program may be where only the person's own shell looks, as with a
/// version manager; the one that runs now has a path of its own.
const ASK_CODEX: &str = r#"
cd /
within() { if command -v timeout > /dev/null; then timeout 7 "$@"; else perl -e 'alarm 7; exec @ARGV' "$@"; fi; }
ask() {
  t=$(mktemp) || return 1
  {
    printf '%s\n' '{"id":1,"method":"initialize","params":{"clientInfo":{"name":"comet","version":"0.1.0"}}}' \
      '{"method":"initialized"}' @ASK@ 2>/dev/null
    n=0
    while [ $n -lt 28 ] && ! grep -q '"id":2\|^over$' "$t"; do sleep 0.25; n=$((n + 1)); done
  } | { within "$@" > "$t" 2>/dev/null; echo over >> "$t"; }
  LC_ALL=C grep '"id":2[,}]' "$t"
  s=$?
  rm -f "$t"
  return $s
}
running() {
  { ps -xo comm= | grep '^/.*/codex$'; for p in $(pgrep -u "$(id -u)" -x codex); do readlink "/proc/$p/exe"; done; } 2>/dev/null | sort -u | head -n 3
}
said=$(
  c=$(command -v codex) && ask "$c" app-server && exit
  running | { while read -r c; do ask "$c" app-server && exit; done; false; } && exit
  ask "${SHELL:-/bin/sh}" -lc 'exec codex app-server'
)
"#;

const CODEX: &str = r#"
case $said in *'"rateLimits"'*) printf '%s\n' "$said"; exit 0 ;; esac
home=${CODEX_HOME:-$HOME/.codex}
find "$home/sessions" -name 'rollout-*.jsonl' -mtime -8 -print0 2>/dev/null | xargs -0 /bin/sh -c '[ $# -eq 0 ] || ls -t "$@"' sh 2>/dev/null | head -n 5 |
while read -r f; do
  tail -c 3000000 "$f" | LC_ALL=C grep '^{.\{0,90\}"type":"token_count"' | LC_ALL=C grep '"rate_limits":{' | tail -n 4
done
"#;

/// Leaves the answer to `request`, which has the id 2, in `$said`.
pub(super) fn ask_codex(request: &str) -> String {
    ASK_CODEX.replace("@ASK@", &quote(request))
}

impl Plan {
    /// `home`: where it keeps its things, if not in the usual place.
    pub(crate) fn script(self, home: Option<&str>) -> String {
        let what = match self {
            Self::Claude => CLAUDE.to_owned(),
            Self::Codex => ask_codex(r#"{"id":2,"method":"account/rateLimits/read"}"#) + CODEX,
        };
        format!("{}{what}", self.at_home(home))
    }

    /// What a script starts with to find its programs, and its things.
    pub(super) fn at_home(self, home: Option<&str>) -> String {
        let name = if self == Self::Claude { "CLAUDE_CONFIG_DIR" } else { "CODEX_HOME" };
        let own = home.map(|h| format!("export {name}={}\n", quote(h))).unwrap_or_default();
        format!("{PATH}\n{own}")
    }

    /// `None`: it answered, and has no such limits to tell of.
    pub(crate) fn read(self, out: &str) -> Result<Option<Usage>> {
        let lines = out.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
        match self {
            Self::Claude => claude(lines),
            Self::Codex => Ok(codex(lines)),
        }
    }
}

fn claude(lines: impl Iterator<Item = Value>) -> Result<Option<Usage>> {
    let failed = || Fault::Remote("it did not say".into());
    let mut answered = false;
    for line in lines {
        let Some(report) = line.get("usage_report").filter(|r| r.is_object()) else {
            answered |= line["type"] == "result" && line["is_error"] != true;
            continue;
        };
        let limits = report["rate_limits"]["limits"].as_array().ok_or_else(failed)?;
        let of = |kind: &str| {
            let row = limits.iter().find(|row| row["kind"] == kind)?;
            Some(Span { used: row["percent"].as_f64()? as f32, resets: row["resets_at"].as_str().and_then(stamp) })
        };
        let usage = Usage { five: of("session"), week: of("weekly_all"), seen: now() };
        return Ok((usage.five.is_some() || usage.week.is_some()).then_some(usage));
    }
    // Without a plan, as with a key of the API, there is only text.
    if answered { Ok(None) } else { Err(failed()) }
}

fn stamp(text: &str) -> Option<u64> {
    utc(&text.replace("+00:00", "Z"))
}

fn codex(lines: impl Iterator<Item = Value>) -> Option<Usage> {
    lines
        .filter_map(|line| {
            let answer = &line["result"];
            if answer.is_object() {
                let own = &answer["rateLimitsByLimitId"]["codex"];
                let limits = if own.is_object() { own } else { &answer["rateLimits"] };
                return spans(limits, ["usedPercent", "windowDurationMins", "resetsAt"], now());
            }
            let limits = &line["payload"]["rate_limits"];
            // Some models have a limit of their own besides.
            if limits["limit_id"].as_str().is_some_and(|id| id != "codex") {
                return None;
            }
            spans(limits, ["used_percent", "window_minutes", "resets_at"], utc(line["timestamp"].as_str()?)?)
        })
        .max_by_key(|usage| usage.seen)
}

fn spans(limits: &Value, [used, minutes, resets]: [&str; 3], seen: u64) -> Option<Usage> {
    let mut usage = Usage { seen, ..Usage::default() };
    for key in ["primary", "secondary"] {
        let window = &limits[key];
        let Some(used) = window[used].as_f64() else { continue };
        let span = Span { used: used as f32, resets: window[resets].as_u64().map(|s| s * 1000) };
        // A plan may have only the longer one, and that first.
        match window[minutes].as_u64() {
            Some(240..=360) => usage.five = Some(span),
            Some(8640..=11520) => usage.week = Some(span),
            _ => {}
        }
    }
    (usage.five.is_some() || usage.week.is_some()).then_some(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_is_understood() {
        let said = concat!(
            r#"{"type":"assistant","message":{"content":[]},"usage_report":{"session":{},"rate_limits":{"limits":["#,
            r#"{"kind":"session","group":"session","percent":42,"resets_at":"2026-12-23T08:40:00.5+00:00","severity":"normal","is_active":true},"#,
            r#"{"kind":"weekly_scoped","group":"weekly","percent":90,"resets_at":null,"severity":"normal","is_active":false},"#,
            r#"{"kind":"weekly_all","group":"weekly","percent":63.4,"resets_at":"2026-12-25T01:00:00Z","severity":"normal","is_active":false}]}}}"#,
            "\n{\"type\":\"result\",\"is_error\":false}\n",
        );
        let usage = Plan::Claude.read(said).unwrap().unwrap();
        assert_eq!(usage.five, Some(Span { used: 42.0, resets: Some(1_798_015_200_500) }));
        assert_eq!(usage.week, Some(Span { used: 63.4, resets: utc("2026-12-25T01:00:00Z") }));
    }

    #[test]
    fn no_plan_is_not_a_failure() {
        assert_eq!(Plan::Claude.read("{\"type\":\"result\",\"is_error\":false}\n").unwrap(), None);
        assert!(Plan::Claude.read("").is_err());
        assert!(Plan::Claude.read("{\"type\":\"result\",\"is_error\":true}").is_err());
        assert!(Plan::Claude.read(r#"{"type":"assistant","usage_report":{"rate_limits":null}}"#).is_err());
        assert_eq!(Plan::Codex.read("").unwrap(), None);
    }

    #[test]
    fn the_latest_record_of_codex_counts() {
        let line = |at: &str, id: &str, first: &str, second: &str| {
            format!(r#"{{"timestamp":"2026-12-23T{at}Z","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"limit_id":{id},"primary":{first},"secondary":{second}}}}}}}"#)
        };
        let five = |used: u32| format!(r#"{{"used_percent":{used}.5,"window_minutes":300,"resets_at":1798015200}}"#);
        let week = r#"{"used_percent":31,"window_minutes":10080,"resets_at":1798160400}"#;
        let said = [
            line("06:00:00.1", "\"codex\"", &five(12), week),
            line("05:00:00.1", "null", &five(9), week),
            line("06:30:00.1", "\"codex_other\"", &five(99), week),
        ];
        let usage = Plan::Codex.read(&said.join("\n")).unwrap().unwrap();
        assert_eq!(usage.five, Some(Span { used: 12.5, resets: Some(1_798_015_200_000) }));
        assert_eq!(usage.week.unwrap().used, 31.0);
        let only = Plan::Codex.read(&line("07:00:00", "null", week, "null")).unwrap().unwrap();
        assert_eq!((only.five, only.week.unwrap().used), (None, 31.0));
    }

    /// Against made-up programs and records, in a home of its own.
    #[test]
    fn the_scripts_find_it() {
        use std::{fs, os::unix::fs::PermissionsExt, process::Command};
        let home = std::env::temp_dir().join(format!("comet-usage-{}", std::process::id()));
        let day = home.join(".codex/sessions/2026/12/23");
        fs::create_dir_all(&day).unwrap();
        fs::create_dir_all(home.join(".local/bin")).unwrap();
        fs::write(
            day.join("rollout-a.jsonl"),
            "{\"timestamp\":\"2026-12-23T06:00:00Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"rate_limits\":{\"primary\":{\"used_percent\":7,\"window_minutes\":300,\"resets_at\":1798015200}}}}\n\
             {\"timestamp\":\"2026-12-23T06:00:01Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"other\",\"text\":\"private \\\"rate_limits\\\":{\"}}\n",
        )
        .unwrap();
        let program = home.join(".local/bin/claude");
        fs::write(&program, "#!/bin/sh\necho \"{\\\"type\\\":\\\"system\\\",\\\"cwd\\\":\\\"$PWD\\\"}\"\n[ \"$1 $2\" = '-p /usage' ] && echo '{\"type\":\"result\",\"is_error\":false}'\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let run = |plan: Plan| {
            let out = Command::new("/bin/sh").arg("-c").arg(plan.script(None)).env_clear().env("HOME", &home).env("PATH", "/usr/bin:/bin").output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        // Not signed in, it has only its records; then it answers.
        let codex = home.join(".local/bin/codex");
        let server = |answer: &str| {
            let text = format!("#!/bin/sh\n[ \"$1\" = app-server ] || exit 1\nwhile read -r line; do case $line in *rateLimits/read*) echo '{answer}' ;; esac; done\n");
            fs::write(&codex, text).unwrap();
            fs::set_permissions(&codex, fs::Permissions::from_mode(0o755)).unwrap();
        };
        server(r#"{"error":{"code":-32600,"message":"authentication required"},"id":2}"#);
        let (records, claude) = (run(Plan::Codex), run(Plan::Claude));
        server(r#"{"id":2,"result":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":21,"windowDurationMins":300,"resetsAt":1798015200},"secondary":null}}}"#);
        let asked = Plan::Codex.read(&run(Plan::Codex)).unwrap().unwrap().five.unwrap();
        assert_eq!(asked, Span { used: 21.0, resets: Some(1_798_015_200_000) });
        let codex = records;
        fs::remove_dir_all(&home).unwrap();
        assert!(!codex.contains("private"), "{codex}");
        assert_eq!(Plan::Codex.read(&codex).unwrap().unwrap().five.unwrap().used, 7.0);
        assert_eq!(claude, "{\"type\":\"result\",\"is_error\":false}\n");
    }
}
