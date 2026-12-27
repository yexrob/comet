//! Codex: `~/.codex/sessions/<day>/rollout-<time>-<id>.jsonl` holds a
//! conversation. A background service writes it for the program in the
//! terminal, so nothing says outright which one a terminal shows. It is told
//! by, in this order: the file the program itself has open (no service), the
//! id it was started with (`codex resume <id>`), and a conversation made as
//! the program started, in its folder. It starts once the folder is trusted,
//! which may be long after the process: its own log says when. More than one
//! such is none: words must never go to another conversation than the one
//! shown.
//!
//! Another may be changed to inside the program (`/new`, `/resume`). Its own
//! log has the time each answer ended, and so has the conversation: the one
//! where these are the same is the one it shows. So another is known once its
//! first answer is there, and not before.
//!
//! What this cannot see: a side conversation, and that it waits for an
//! approval.

use serde_json::Value;

use super::{
    Act, Body, How, Leave, Mood, Outcome, Pic, Step,
    feed::{self, Page, list, tail},
};
use crate::artifact::{self, Artifact, Kind, Place};

/// See [`feed`].
pub(super) const FIND: &str = r#"
home=${CODEX_HOME:-$HOME/.codex}
for p in $(ps -t "$seat" -o pid=); do
  case $(ps -o comm= -p "$p") in codex|*/codex) pid=$p ;; esac
done
[ -n "$pid" ] && {
  echo 'A codex'
  d=$(given CODEX_HOME "$pid")
  [ -n "$d" ] && [ -d "$d" ] && home=$d
  [ "$home" = "$HOME/.codex" ] || echo "D $home"
  echo 'S'
  id=$(ps -ww -o args= -p "$pid" | grep -oE '[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}' | head -n 1)
  day() { LC_ALL=C date -r "$1" "$2" 2>/dev/null || LC_ALL=C date -d "@$1" "$2"; }
  born=$(LC_ALL=C ps -o lstart= -p "$pid" | sed 's/ *$//')
  born=$(LC_ALL=C date -j -f '%a %b %d %T %Y' "$born" +%s 2>/dev/null || LC_ALL=C date -d "$born" +%s)
  if [ -e "/proc/$pid/cwd" ]; then
    cwd=$(readlink "/proc/$pid/cwd")
  else
    cwd=$(lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p')
  fi
  echo "C $cwd"
  only() {
    LC_ALL=C grep -E '^.{0,90}"type":"(event_msg","payload":\{"type":"(item_completed|task_started|task_complete|turn_aborted|token_count|thread_settings_applied)|turn_context)"' |
      LC_ALL=C sed -E 's/"(data|image_url|url)":"(data:[^"]*|[A-Za-z0-9+/=]*)"/"\1":""/g'
  }
  own= seen= sought= left=0
  secs() { LC_ALL=C date -j -u -f '%Y-%m-%dT%H:%M:%S' "$1" +%s 2>/dev/null || LC_ALL=C date -u -d "${1}Z" +%s 2>/dev/null; }
  utc() { LC_ALL=C date -u -r "$1" +%Y-%m-%dT%H:%M:%S 2>/dev/null || LC_ALL=C date -u -d "@$1" +%Y-%m-%dT%H:%M:%S; }
  look() {
    [ $((n % 5)) -eq 0 ] || return
    [ -n "$log" ] || first
    shown
  }
  opens() {
    if [ -d "/proc/$pid/fd" ]; then
      open=$(readlink "/proc/$pid"/fd/* 2>/dev/null | sort -u)
    else
      open=$(lsof -p "$pid" -Fn 2>/dev/null | sed -n 's/^n//p' | sort -u)
    fi
    own=$(printf '%s\n' "$open" | grep '/log/tui/[^/]*\.log$' | head -n 1)
  }
  # Whether an answer ended there at one of the times in `when`.
  ends() {
    [ -n "$1" ] && tail -c 3000000 "$1" |
      LC_ALL=C grep -qE "^.\"timestamp\":\"($when)[^\"]*\",.{0,90}\"type\":\"item_completed\".{0,250}\"type\":\"AgentMessage\""
  }
  shown() {
    [ -n "$own" ] || { [ $((n % 50)) -eq 45 ] && opens; }
    [ -n "$own" ] || return
    # A long one goes on in another file.
    own=$(ls -t "${own%.*.log}".*.log 2>/dev/null | head -n 1)
    [ -n "$own" ] || return
    said=$(tail -c 300000 "$own" | LC_ALL=C grep -F ' ConsolidateAgentMessage' | tail -n 1 | cut -c 1-19)
    [ -n "$said" ] && [ "$said" != "$seen" ] || return
    [ "$said" = "$sought" ] || { sought=$said left=5; }
    s=$(secs "$said")
    [ -n "$s" ] || return
    when="$(utc $((s - 1)))|$said|$(utc $((s + 1)))"
    ends "$log" && { seen=$said; return; }
    one=$(
      find "$home/sessions" -name 'rollout-*.jsonl' -mmin "-$((($(date +%s) - s) / 60 + 2))" 2>/dev/null | while IFS= read -r c; do
        head -n 1 "$c" | grep -qE '"thread_source":"(tui_side_chat|subagent)"' || { ends "$c" && printf '%s\n' "$c"; }
      done
    )
    # The conversation may be written a little later than the log.
    left=$((left - 1))
    [ -z "$one" ] && [ "$left" -gt 0 ] && return
    seen=$said
    [ "$(printf '%s\n' "$one" | grep -c .)" -eq 1 ] && log=$one
  }
  first() {
    opens
    log=$(printf '%s\n' "$open" | grep '/rollout-[^/]*\.jsonl$' | head -n 1)
    [ -z "$log" ] || return
    if [ -n "$id" ]; then
      for c in "$home"/sessions/*/*/*/rollout-*-"$id.jsonl"; do
        [ -f "$c" ] && log=$c
      done
      # It may be a part of a path, and no conversation.
      [ -z "$log" ] || return
    fi
    at=$([ -z "$own" ] || LC_ALL=C grep -m 1 -F ' tui startup initial frame ' "$own" | cut -c 1-19)
    [ -z "$at" ] || at=$(secs "$at")
    at=${at:-$born}
    lo=$(day $((at - 1)) +%Y-%m-%dT%H-%M-%S)
    hi=$(day $((at + 20)) +%Y-%m-%dT%H-%M-%S)
    some=0 one=
    for d in $(printf '%s\n' "$(day $((at - 1)) +%Y/%m/%d)" "$(day $((at + 20)) +%Y/%m/%d)" | sort -u); do
      for c in $(ls "$home/sessions/$d" 2>/dev/null | awk -v lo="$lo" -v hi="$hi" '{ t = substr($0, 9, 19) } t >= lo && t <= hi'); do
        c=$home/sessions/$d/$c
        head -n 1 "$c" | grep -qF "\"cwd\":\"$cwd\"" && one=$c && some=$((some + 1))
      done
    done
    [ "$some" -eq 1 ] && log=$one
  }
}
"#;

/// Turns the lines of a conversation into its [`super::Talk`].
#[derive(Default)]
pub struct Reader {
    pub page: Page,
}

impl feed::Reader for Reader {
    fn page(&mut self) -> &mut Page {
        &mut self.page
    }

    fn restart(&mut self) {
        self.page.restart();
    }

    fn line(&mut self, line: &[u8]) -> bool {
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return false;
        };
        let event = &line["payload"];
        let at = self.page.time(&line["timestamp"]);
        if at.is_some() {
            self.page.talk.now.last = at;
        }
        if line["type"] == "turn_context" {
            if let Some(cwd) = event["cwd"].as_str() {
                self.page.enter(cwd);
            }
            works(&mut self.page.talk.how, event);
            return true;
        }
        match event["type"].as_str() {
            Some("task_started") => {
                self.page.talk.mood = Mood::Working;
                self.page.talk.now.turn = at;
            }
            Some("task_complete") => self.page.talk.mood = Mood::Idle,
            Some("turn_aborted") => {
                self.page.talk.mood = Mood::Idle;
                self.page.push(Body::Interrupted);
            }
            Some("item_completed") => self.item(&event["item"]),
            // It was changed, and nothing is said since.
            Some("thread_settings_applied") => works(&mut self.page.talk.how, &event["thread_settings"]),
            Some("token_count") => {
                let (info, how) = (&event["info"], &mut self.page.talk.how);
                if let Some(used) = info["last_token_usage"]["total_tokens"].as_u64() {
                    how.used = Some(used);
                    how.room = info["model_context_window"].as_u64();
                }
            }
            _ => {}
        }
        true
    }
}

impl Reader {
    fn item(&mut self, item: &Value) {
        let text = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
        let outcome = match item["status"].as_str() {
            Some("failed" | "declined") => Outcome::Failed,
            _ => Outcome::Done,
        };
        let step = |act, tool: &str, what| Step {
            act,
            tool: tool.into(),
            what,
            why: None,
            outcome,
            output: String::new(),
            change: None,
            since: None,
            images: Vec::new(),
        };
        match item["type"].as_str() {
            Some("UserMessage") => {
                let text = said(&item["content"]);
                let images = list(&item["content"])
                    .filter(|part| part["type"].as_str().is_some_and(|t| t.contains("image")))
                    .map(|part| part["path"].as_str().map_or(Pic::Unseen, |path| Pic::File(path.to_owned())))
                    .collect::<Vec<_>>();
                if !text.is_empty() || !images.is_empty() {
                    self.page.push(Body::User { text, images, queued: false });
                }
            }
            Some("AgentMessage") => {
                let text = said(&item["content"]);
                if text.is_empty() {
                    return;
                }
                self.page.names(&text);
                self.page.push(Body::Say(text));
            }
            Some("CommandExecution") => {
                let (act, what) = command(item);
                let output = text("aggregated_output");
                let output = tail(&output).to_owned();
                if act == Act::Run {
                    // A server says where it listens.
                    for found in artifact::addresses(&output, &self.page.cwd) {
                        if matches!(found.place, Place::Port { .. }) {
                            self.page.found(found);
                        }
                    }
                }
                let output = if act == Act::Read && outcome == Outcome::Done { String::new() } else { output };
                self.page.work(Step { output, ..step(act, "shell", what) });
            }
            Some("FileChange") => {
                for (path, change) in item["changes"].as_object().into_iter().flatten() {
                    let (act, change) = match change["type"].as_str() {
                        Some("add") => {
                            let new = change["content"].as_str().unwrap_or_default();
                            (Act::Create, Some((String::new(), new.to_owned())))
                        }
                        Some("update") => (Act::Edit, Some(sides(change["unified_diff"].as_str().unwrap_or_default()))),
                        _ => (Act::Other, None),
                    };
                    if outcome == Outcome::Done && act != Act::Other {
                        let made = Artifact::file(path, &self.page.cwd);
                        if act == Act::Create || made.kind != Kind::Code {
                            self.page.found(made);
                        }
                    }
                    let output = if outcome == Outcome::Failed { text("stderr") } else { String::new() };
                    self.page.work(Step { change, output, ..step(act, "delete", path.clone()) });
                }
            }
            Some("McpToolCall") => {
                let output = tail(&said(&item["result"]["content"])).to_owned();
                self.page.work(Step { output, ..step(Act::Other, &text("server"), text("tool")) });
            }
            Some("WebSearch") => drop(self.page.work(step(Act::Web, "search", text("query")))),
            Some("ImageView") => {
                let images = vec![Pic::File(text("path"))];
                self.page.work(Step { images, ..step(Act::Read, "image", text("path")) });
            }
            Some("ContextCompaction") => drop(self.page.push(Body::Compacted)),
            _ => {}
        }
    }
}

/// How it works from here on. What is not told stays as it was.
fn works(how: &mut How, now: &Value) {
    let chosen = &now["collaboration_mode"]["settings"];
    if let Some(model) = now["model"].as_str() {
        if how.model.as_deref() != Some(model) {
            how.effort = None;
        }
        how.model = Some(model.to_owned());
    }
    let effort = [&now["effort"], &now["reasoning_effort"], &chosen["reasoning_effort"]];
    if let Some(effort) = effort.iter().find_map(|e| e.as_str()) {
        how.effort = Some(effort.to_owned());
    }
    let plans = now["collaboration_mode"]["mode"] == "plan";
    let asks = now["approval_policy"].as_str();
    how.leave = match now["sandbox_policy"]["type"].as_str() {
        _ if plans => Some(Leave::Plan),
        Some("danger-full-access") if asks == Some("never") => Some(Leave::All),
        Some("read-only") => Some(Leave::Read),
        Some(_) if asks == Some("untrusted") => Some(Leave::Ask),
        // Another model says yes or no for the person.
        Some("workspace-write") if now["approvals_reviewer"] == "auto_review" => Some(Leave::Auto),
        // In its folder it does as it likes.
        Some("workspace-write") => Some(Leave::Edits),
        Some("danger-full-access") => Some(Leave::Ask),
        _ => how.leave,
    };
}

fn said(content: &Value) -> String {
    let texts: Vec<&str> = list(content).filter_map(|part| part["text"].as_str()).collect();
    texts.join("\n").trim().to_owned()
}

/// What a command does, as Codex understood it.
fn command(item: &Value) -> (Act, String) {
    let words: Vec<&str> = list(&item["command"]).filter_map(Value::as_str).collect();
    let whole = match words[..] {
        // `zsh -lc '…'`
        [_, flags, script] if flags.starts_with('-') && flags.ends_with('c') => script.to_owned(),
        _ => words.join(" "),
    };
    let mut parts = list(&item["parsed_cmd"]);
    let (Some(part), None) = (parts.next(), parts.next()) else {
        return (Act::Run, whole);
    };
    let first = |keys: &[&str]| keys.iter().find_map(|k| part[*k].as_str().filter(|t| !t.is_empty())).map(str::to_owned);
    match part["type"].as_str() {
        Some("read") => (Act::Read, first(&["path", "name"]).unwrap_or(whole)),
        Some("search") => (Act::Search, first(&["query", "path"]).unwrap_or(whole)),
        Some("list_files") => (Act::Search, first(&["path"]).unwrap_or(whole)),
        _ => (Act::Run, whole),
    }
}

/// The two texts a unified diff is between, as far as it shows them.
fn sides(diff: &str) -> (String, String) {
    let (mut old, mut new) = (String::new(), String::new());
    for line in diff.split_inclusive('\n') {
        match line.as_bytes().first() {
            Some(b'-') => old.push_str(&line[1..]),
            Some(b'+') => new.push_str(&line[1..]),
            Some(b' ') => {
                old.push_str(&line[1..]);
                new.push_str(&line[1..]);
            }
            _ => {}
        }
    }
    (old, new)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{super::feed::Reader as _, *};

    fn read(items: &[Value]) -> Page {
        let mut reader = Reader::default();
        assert!(reader.line(br#"{"type":"turn_context","payload":{"cwd":"/w"}}"#));
        for item in items {
            let line = json!({"type": "event_msg", "payload": {"type": "item_completed", "item": item}});
            assert!(reader.line(line.to_string().as_bytes()));
        }
        reader.page
    }

    #[test]
    fn steps_between_two_messages_are_one_item() {
        let page = read(&[
            json!({"type": "UserMessage", "content": [{"type": "text", "text": "hi"}, {"type": "local_image", "path": "/a.png"}]}),
            json!({"type": "Reasoning", "summary_text": ["…"]}),
            json!({"type": "CommandExecution", "command": ["zsh", "-lc", "cat a.rs"], "status": "completed",
                   "parsed_cmd": [{"type": "read", "cmd": "cat a.rs", "name": "a.rs", "path": "a.rs"}], "aggregated_output": "x"}),
            json!({"type": "CommandExecution", "command": ["zsh", "-lc", "npm run dev"], "status": "failed",
                   "parsed_cmd": [{"type": "unknown", "cmd": "npm run dev"}], "aggregated_output": "on http://localhost:5173/"}),
            json!({"type": "AgentMessage", "content": [{"type": "Text", "text": "done"}]}),
        ]);
        let [user, work, say] = &page.talk.items[..] else { panic!("{:?}", page.talk.items) };
        assert_eq!(user.body, Body::User { text: "hi".into(), images: vec![Pic::File("/a.png".into())], queued: false });
        assert_eq!(say.body, Body::Say("done".into()));
        let Body::Work(steps) = &work.body else { panic!() };
        assert_eq!((steps[0].act, steps[0].what.as_str(), steps[0].output.as_str()), (Act::Read, "a.rs", ""));
        assert_eq!((steps[1].act, steps[1].what.as_str(), steps[1].outcome), (Act::Run, "npm run dev", Outcome::Failed));
        assert!(matches!(page.talk.artifacts[0].place, Place::Port { .. }));
    }

    #[test]
    fn a_change_has_both_sides() {
        let page = read(&[json!({"type": "FileChange", "status": "completed", "changes": {
            "/w/a.css": {"type": "update", "unified_diff": "@@ -1,2 +1,2 @@\n a\n-b\n+c\n"},
            "/w/r.html": {"type": "add", "content": "<p>"},
        }})]);
        let Body::Work(steps) = &page.talk.items[0].body else { panic!() };
        assert_eq!(steps[0].change, Some(("a\nb\n".into(), "a\nc\n".into())));
        assert_eq!(steps[1].act, Act::Create);
        assert_eq!(page.talk.artifacts.last().unwrap().name(), "r.html");
    }

    #[test]
    fn it_says_how_it_works() {
        let mut reader = Reader::default();
        reader.line(br#"{"type":"turn_context","payload":{"cwd":"/w","model":"gpt-5.4-codex","effort":"high","approval_policy":"never","sandbox_policy":{"type":"danger-full-access"}}}"#);
        reader.line(br#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":5000},"model_context_window":258400}}}"#);
        reader.line(br#"{"type":"event_msg","payload":{"type":"token_count","info":null}}"#);
        let how = &reader.page.talk.how;
        assert_eq!((how.model.as_deref(), how.effort.as_deref(), how.leave), (Some("gpt-5.4-codex"), Some("high"), Some(Leave::All)));
        assert_eq!((how.used, how.room), (Some(5000), Some(258_400)));
        reader.line(br#"{"type":"turn_context","payload":{"model":"gpt-5.4-codex","approval_policy":"on-request","approvals_reviewer":"auto_review","sandbox_policy":{"type":"workspace-write"}}}"#);
        assert_eq!(reader.page.talk.how.leave, Some(Leave::Auto));
        reader.line(br#"{"type":"turn_context","payload":{"model":"gpt-5.4-codex","approval_policy":"never","sandbox_policy":{"type":"danger-full-access"}}}"#);
        // Another model, and nothing of how long it thinks.
        reader.line(br#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6"}}}"#);
        let how = &reader.page.talk.how;
        assert_eq!((how.model.as_deref(), how.effort.as_deref(), how.leave), (Some("gpt-6"), None, Some(Leave::All)));
    }

    #[test]
    fn a_turn_says_whether_it_works() {
        let mut reader = Reader::default();
        reader.line(br#"{"type":"event_msg","payload":{"type":"task_started"}}"#);
        assert_eq!(reader.page.talk.mood, Mood::Working);
        reader.line(br#"{"type":"event_msg","payload":{"type":"turn_aborted"}}"#);
        assert_eq!(reader.page.talk.mood, Mood::Idle);
        assert_eq!(reader.page.talk.items[0].body, Body::Interrupted);
    }

    /// A computer where codex runs in a terminal, and goes from a
    /// conversation of its folder to another: `$n` counts the looks.
    const COMPUTER: &str = r#"
utc() { date -u -r "$1" +%Y-%m-%dT%H:%M:%S; }
ps() {
  case "$*" in
    *pid=*) echo 77 ;;
    *comm=*) echo codex ;;
    *lstart=*) LC_ALL=C date -r $((now - 600)) '+%a %b %d %T %Y' ;;
  esac
}
lsof() { case "$*" in *cwd*) echo n/work ;; *) echo "n$logs/7.1.log" ;; esac; }
kill() { [ "$n" -lt 24 ]; }
sleep() { [ "$n" -ne 12 ] || [ -n "$known" ] || changes; }
# <name> <began> <answered> <who>
talks() {
  f=$days/rollout-$(date -r "$2" +%Y-%m-%dT%H-%M-%S)-$1.jsonl
  echo '{"timestamp":"'$(utc "$2")'.100Z","type":"session_meta","payload":{"cwd":"/work","thread_source":"'$4'"}}'
  echo '{"timestamp":"'$(utc "$3")'.990Z","ordinal":4,"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"'$1'"}}}'
}
puts() { talks "$@" > "$HOME/new"; mv "$HOME/new" "$f"; }
answered() { echo "$(utc "$1").004Z DEBUG ConsolidateAgentMessage: replacing cells" >> "$logs/7.$2.log"; }
changes() {
  puts second $((now - 100)) $((now - 60)) user
  puts side $((now - 90)) $((now - 60)) tui_side_chat
  answered $((now - 59)) 2
}
now=$(cat "$HOME/now" 2>/dev/null || date +%s | tee "$HOME/now")
logs=$HOME/.codex/log/tui days=$HOME/.codex/sessions/$(date -r $((now - 599)) +%Y/%m/%d)
[ -d "$logs" ] || {
  mkdir -p "$logs" "$days"
  echo "$(utc $((now - 600))).811425Z  INFO tui startup initial frame scheduled" > "$logs/7.1.log"
  puts first $((now - 599)) $((now - 500)) user
  puts before $((now - 5000)) $((now - 400)) user
  answered $((now - 499)) 1
}
"#;

    #[test]
    fn another_conversation_is_followed_once_it_answers() {
        let home = std::env::temp_dir().join(format!("comet-codex-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let follow = |log: &str, at| {
            let script = COMPUTER.to_owned() + &feed::script("/dev/ttys1", log, at);
            let run = std::process::Command::new("/bin/sh").args(["-c", &script]).env("HOME", &home).env_remove("CODEX_HOME").output().unwrap();
            assert_eq!(String::from_utf8(run.stderr).unwrap(), "");
            String::from_utf8(run.stdout).unwrap()
        };
        let begins = |out: &str| -> Vec<(String, String)> {
            let name = |l: &str| l.rsplit('-').next().unwrap().to_owned();
            out.lines().filter(|l| l.starts_with('N')).map(|l| (l[..2].to_owned(), name(l))).collect()
        };
        let out = follow("", 0);
        assert_eq!(begins(&out), [("N0".into(), "first.jsonl".into()), ("N0".into(), "second.jsonl".into())], "{out}");
        // And after a break it goes on there, without reading it again.
        let log = out.lines().rfind(|l| l.starts_with("N0 ")).unwrap()[3..].to_owned();
        let size = std::fs::metadata(&log).unwrap().len();
        let out = follow(&log, size);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(begins(&out), [], "{out}");
        assert!(!out.contains("AgentMessage"), "{out}");
    }
}
