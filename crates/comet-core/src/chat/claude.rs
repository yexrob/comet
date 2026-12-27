//! Claude Code: `~/.claude/sessions/<pid>.json` says which conversation a
//! process has open, and `~/.claude/projects/*/<id>.jsonl` holds it. Neither
//! is a promised format, so whatever is not understood is passed over.

use std::collections::HashMap;

use serde_json::Value;

use super::{
    Act, Beside, Body, Leave, Mood, Outcome, Pic, Question, Step,
    feed::{self, Page, list, tail},
    pic::taken_out,
};
use crate::artifact::{self, Artifact, Kind};

/// Leaves out what is not read, and pictures. Most of the rest is there twice:
/// what a command printed, what a file held and how it changed, and what a
/// tool was given. The room is for the conversation.
pub(super) const ONLY: &str = r#"  only() {
    str='[^"\\]*(\\.[^"\\]*)*'
    flat="\\{([^{}\"]|\"$str\")*\\}"
    LC_ALL=C sed -E -e '/"type":"api-request/d' -e 's/"(data|base64|signature)":"[A-Za-z0-9+/=]*"/"\1":""/g' \
      -e "s/\"(stdout|originalFile)\":\"$str\"/\"\1\":\"\"/g" \
      -e "s/(\"filePath\":\"[^\"]*\",\"content\":)\"$str\"/\1\"\"/g" \
      -e "s/\"lines\":\\[(\"$str\",?)*\\]/\"lines\":[]/g" \
      -e "s/\"wireToolInputs\":\\{\"[^\"]*\":$flat\\}/\"wireToolInputs\":{}/g" |
      LC_ALL=C grep -E '"type":"(user|assistant|ai-title|queue-operation|permission-mode)"|"subtype":"(local_command|informational)"'
  }
"#;

/// See [`feed`].
pub(super) const FIND: &str = r#"
# Each may have been given a folder of its own to keep its things in.
for p in $(ps -t "$seat" -o pid=); do
  for d in "$(given CLAUDE_CONFIG_DIR "$p")" "${CLAUDE_CONFIG_DIR:-$HOME/.claude}" "$HOME"/.claude-*; do
    [ -n "$d" ] && [ -f "$d/sessions/$p.json" ] && home=$d && f=$d/sessions/$p.json && pid=$p && break
  done
done
[ -n "$pid" ] && {
  echo 'A claude'
  [ "$home" = "$HOME/.claude" ] || echo "D $home"
  old= id=
@ONLY@  look() {
    now=$(tr -d '\n' < "$f" 2>/dev/null) || bye
    if [ "$now" != "$old" ]; then
      old=$now
      printf 'S %s\n' "$now" || exit
      is=$(printf '%s' "$now" | sed -n 's/.*"sessionId" *: *"\([0-9a-zA-Z-]*\)".*/\1/p')
      [ "$is" = "$id" ] || { id=$is; log=; }
    fi
    if [ -z "$log" ] && [ -n "$id" ]; then
      for c in "$home"/projects/*/"$id.jsonl"; do
        [ -f "$c" ] && log=$c
      done
    fi
  }
}
"#;

/// Turns the lines of a conversation into its [`Talk`].
#[derive(Default)]
pub struct Reader {
    pub page: Page,
    /// Where the step of each unfinished tool call is: item and step.
    calls: HashMap<String, (u64, usize)>,
    /// The conversation, as its file is named.
    session: String,
    prompted: Option<u64>,
    started: u64,
    /// The record is of an agent that works for another.
    side: bool,
    /// Nothing is said of the answer to the last command.
    mute: bool,
}

/// The conversation of an agent that works for another, from the end of its
/// record. `there` is the computer's clock.
pub(super) fn side(record: &str, there: Option<i64>) -> super::Talk {
    let mut reader = Reader { side: true, ..Reader::default() };
    reader.page.set_clock(there);
    for line in record.lines() {
        feed::Reader::line(&mut reader, line.as_bytes());
    }
    reader.page.talk.mood = Mood::Working;
    reader.page.talk
}

impl feed::Reader for Reader {
    fn page(&mut self) -> &mut Page {
        &mut self.page
    }

    fn restart(&mut self) {
        self.page.restart();
        self.calls.clear();
    }

    fn session(&mut self, line: &[u8]) {
        let session: Value = serde_json::from_slice(line).unwrap_or_default();
        if let Some(cwd) = session["cwd"].as_str() {
            self.page.enter(cwd);
        }
        if let Some(id) = session["sessionId"].as_str() {
            self.session = id.to_owned();
        }
        if let Some(at) = session["promptedAt"].as_u64() {
            self.page.talk.now.turn = Some(self.page.clock(at));
            self.prompted = self.page.talk.now.turn;
        }
        // What an earlier run of the program left is gone with it.
        if let Some(at) = session["startedAt"].as_u64() {
            self.started = self.page.clock(at);
        }
        self.page.talk.mood = match session["status"].as_str() {
            Some("busy") => Mood::Working,
            Some("waiting") => Mood::Waiting,
            _ => Mood::Idle,
        };
    }

    fn line(&mut self, line: &[u8]) -> bool {
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return false;
        };
        if line["isSidechain"] == true && !self.side {
            return true;
        }
        if let Some(cwd) = line["cwd"].as_str() {
            self.page.enter(cwd);
        }
        let at = self.page.time(&line["timestamp"]);
        if at.is_some() && matches!(line["type"].as_str(), Some("user" | "assistant")) {
            self.page.talk.now.last = at;
        }
        match line["type"].as_str() {
            Some("user") => {
                self.set(&line["message"]["content"]);
                self.user(&line);
            }
            Some("system") if line["subtype"] == "local_command" => {
                self.set(&line["content"]);
                self.ran(line["content"].as_str().unwrap_or_default());
            }
            Some("system") => {
                // Else the words would seem to have gone nowhere.
                if let Some(name) = line["content"].as_str().and_then(|t| t.strip_prefix("Unknown command: ")) {
                    self.page.push(Body::Unknown(name.to_owned()));
                }
            }
            Some("assistant") => self.assistant(&line, at),
            Some("ai-title") => self.page.talk.title = line["aiTitle"].as_str().map(Into::into),
            Some("queue-operation") => self.queue(&line),
            Some("permission-mode") => {
                self.page.talk.how.leave = match line["permissionMode"].as_str() {
                    Some("default" | "manual") => Some(Leave::Ask),
                    Some("acceptEdits") => Some(Leave::Edits),
                    Some("plan") => Some(Leave::Plan),
                    Some("auto") => Some(Leave::Auto),
                    Some("bypassPermissions") => Some(Leave::All),
                    _ => None,
                };
            }
            _ => {}
        }
        true
    }
}

impl Reader {
    fn user(&mut self, line: &Value) {
        if line["isCompactSummary"] == true {
            self.page.push(Body::Compacted);
            // Its next words tell how long it is now.
            self.page.talk.how.used = None;
            return;
        }
        let content = &line["message"]["content"];
        let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
        // In the order they stand in the line, whatever they are part of.
        let mut nth = 0;
        let home = self.page.talk.home.clone();
        let mut kept = |content: &Value| -> Vec<Pic> {
            let some = list(content).filter(|b| b["type"] == "image" && b["source"]["type"] == "base64");
            some.map(|_| {
                nth += 1;
                let line = line["uuid"].as_str().unwrap_or_default().to_owned();
                Pic::Kept { home: home.clone(), session: self.session.clone(), line, nth: nth - 1 }
            })
            .collect()
        };
        let results: Vec<_> = blocks
            .iter()
            .filter(|b| b["type"] == "tool_result")
            .map(|block| (block, kept(&block["content"])))
            .collect();
        let images = kept(content);
        for (block, images) in results {
            self.result(block, &line["toolUseResult"], images);
        }
        let text = said(content);
        if text.starts_with("[Request interrupted by user") {
            for (id, _) in std::mem::take(&mut self.calls).into_values() {
                if let Some(Body::Work(steps)) = self.page.find(id) {
                    let open = steps.iter_mut().filter(|s| s.outcome == Outcome::Running);
                    open.for_each(|step| step.outcome = Outcome::Failed);
                }
            }
            self.page.push(Body::Interrupted);
            return;
        }
        self.told(&text);
        // A picture of it comes before, for a terminal.
        if text.starts_with("## Context Usage") && line["isMeta"] == true {
            self.page.push(Body::Say(text));
            return;
        }
        if self.ran(&text) {
            return;
        }
        // What the program itself puts in the person's place.
        let kind = line["origin"]["kind"].as_str();
        if line["isMeta"] == true || kind.is_some_and(|k| k != "human") || is_tagged(&text) {
            return;
        }
        if text.is_empty() && images.is_empty() {
            return;
        }
        // It was shown while it waited.
        self.unqueue(&text);
        self.page.talk.now.turn = self.prompted.max(self.page.time(&line["timestamp"]));
        self.page.push(Body::User { text, images, queued: false });
    }

    /// A command the person gave, or what the program said to it. Whether
    /// the text was one of the two.
    fn ran(&mut self, text: &str) -> bool {
        if let Some((name, words)) = command(text) {
            // What these do is told by other means.
            self.mute = ["/model", "/effort", "/clear", "/compact"].contains(&name);
            if !self.mute {
                let said = format!("{name} {words}").trim().to_owned();
                self.unqueue(&said);
                self.page.push(Body::User { text: said, images: Vec::new(), queued: false });
            }
            return true;
        }
        let Some(rest) = ["<local-command-stdout>", "<local-command-stderr>"].iter().find_map(|tag| text.strip_prefix(tag)) else {
            return false;
        };
        let told = plain(rest.split("</local-command-").next().unwrap_or_default());
        let told = told.trim();
        // A list on the screen was closed again; that says nothing.
        let is_noise = told.is_empty() || told.ends_with("dismissed") || told.starts_with("Context usage");
        if !self.mute && !is_noise {
            self.page.push(Body::Told(told.to_owned()));
        }
        true
    }

    /// Work in the background has ended.
    fn over(&mut self, id: &str) {
        self.page.talk.now.beside.retain(|b| !b.ids.iter().any(|i| i == id));
    }

    /// The program's word that it has.
    fn told(&mut self, text: &str) {
        if text.starts_with("<task-notification>") {
            for tag in ["tool-use-id", "task-id"] {
                let id = text.split_once(&format!("<{tag}>")).and_then(|(_, rest)| rest.split_once('<'));
                // Some only tell how it goes.
                if let Some((id, _)) = id.filter(|_| text.contains("<status>")) {
                    self.over(id);
                }
            }
        }
    }

    fn queue(&mut self, line: &Value) {
        let text = line["content"].as_str().unwrap_or_default().trim();
        self.told(text);
        match (line["operation"].as_str(), line["reason"].as_str()) {
            (Some("enqueue"), _) if !text.is_empty() && !is_tagged(text) => {
                self.page.push(Body::User { text: text.into(), images: Vec::new(), queued: true });
            }
            // The agent read it in the middle of its work.
            (Some("remove"), Some("absorbed_mid_turn")) => {
                if self.unqueue(text) {
                    self.page.push(Body::User { text: text.into(), images: Vec::new(), queued: false });
                }
            }
            (Some("remove"), _) => drop(self.unqueue(text)),
            _ => {}
        }
    }

    fn unqueue(&mut self, said: &str) -> bool {
        let (said, _) = taken_out(said);
        let at = self.page.talk.items.iter().position(
            |item| matches!(&item.body, Body::User { text, queued: true, .. } if *text == said),
        );
        if let Some(at) = at {
            self.page.talk.items.remove(at);
        }
        at.is_some()
    }

    fn assistant(&mut self, line: &Value, at: Option<u64>) {
        // What it says between two steps may be kept as a thought, with this
        // mark, and in short. The terminal shows it. Real thoughts are empty.
        let told = line["staysIfReplyIsCut"] == true;
        let message = &line["message"];
        // What the program itself says for it is of no model.
        if let Some(model) = message["model"].as_str().filter(|m| !m.starts_with('<')) {
            let how = &mut self.page.talk.how;
            how.model = Some(model.to_owned());
            how.effort = line["effort"].as_str().map(str::to_owned);
            let parts = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"];
            let used: u64 = parts.iter().filter_map(|k| message["usage"][k].as_u64()).sum();
            if used > 0 {
                how.used = Some(used);
            }
        }
        for block in line["message"]["content"].as_array().map(Vec::as_slice).unwrap_or_default() {
            match block["type"].as_str() {
                Some(kind @ "text") | Some(kind @ "thinking") if kind == "text" || told => {
                    let text = block[kind].as_str().unwrap_or_default().trim();
                    if text.is_empty() {
                        continue;
                    }
                    self.page.names(text);
                    self.page.push(Body::Say(text.into()));
                }
                Some("tool_use") => self.call(block, at),
                _ => {}
            }
        }
    }

    fn call(&mut self, block: &Value, at: Option<u64>) {
        let id = block["id"].as_str().unwrap_or_default().to_owned();
        let name = block["name"].as_str().unwrap_or_default();
        let input = &block["input"];
        if name == "AskUserQuestion" {
            let questions = list(&input["questions"]).map(question).collect();
            let item = self.page.push(Body::Question { questions, answers: None });
            self.calls.insert(id, (item, 0));
            return;
        }
        if name == "TaskStop" {
            self.over(input["task_id"].as_str().unwrap_or_default());
        }
        let step = Step { since: at, ..step(name, input) };
        let at = self.page.work(step);
        self.calls.insert(id, at);
    }

    fn result(&mut self, block: &Value, detail: &Value, images: Vec<Pic>) {
        let id = block["tool_use_id"].as_str().unwrap_or_default();
        let Some((item, index)) = self.calls.remove(id) else {
            return;
        };
        let failed = block["is_error"] == true;
        let task = ["backgroundTaskId", "agentId"].iter().find_map(|k| detail[k].as_str());
        if let Some(task) = task.filter(|_| detail["backgroundTaskId"].is_string() || detail["isAsync"] == true)
            && let Some(Body::Work(steps)) = self.page.find(item)
        {
            let step = &steps[index];
            let beside = Beside {
                ids: [id.to_owned(), task.to_owned()],
                act: step.act,
                what: step.why.clone().unwrap_or_else(|| step.what.clone()),
                since: step.since,
                file: ["outputFile", "backgroundOutputPath"].iter().find_map(|k| detail[k].as_str()).map(str::to_owned),
            };
            if step.since.is_none_or(|at| at >= self.started) {
                self.page.talk.now.beside.push(beside);
            }
        }
        let text = said(&block["content"]);
        let mut made = None;
        match self.page.find(item) {
            Some(Body::Work(steps)) => {
                let step = &mut steps[index];
                step.images = images;
                step.outcome = if failed { Outcome::Failed } else { Outcome::Done };
                // What it read or wrote is known already.
                if failed || !matches!(step.act, Act::Read | Act::Edit | Act::Create) {
                    step.output = tail(&text).to_owned();
                }
                if !failed {
                    made = Some((step.act, step.what.clone()));
                }
            }
            Some(Body::Question { questions, answers }) => {
                let said = &detail["answers"];
                *answers = Some(
                    questions
                        .iter()
                        .filter_map(|q| Some((q.text.clone(), said[&q.text].as_str()?.to_owned())))
                        .collect(),
                );
            }
            _ => {}
        }
        match made {
            Some((act @ (Act::Create | Act::Edit), path)) => {
                let made = Artifact::file(&path, &self.page.cwd);
                if act == Act::Create || made.kind != Kind::Code {
                    self.page.found(made);
                }
            }
            // A server says where it listens.
            Some((Act::Run, _)) => {
                for found in artifact::addresses(tail(&text), &self.page.cwd) {
                    if matches!(found.place, artifact::Place::Port { .. }) {
                        self.page.found(found);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Reader {
    /// `/model` and `/effort` say what they did; no answer tells it yet.
    fn set(&mut self, content: &Value) {
        let Some(said) = content.as_str().and_then(|t| t.strip_prefix("<local-command-stdout>Set ")) else { return };
        let said = said.split("</").next().unwrap_or(said);
        let how = &mut self.page.talk.how;
        if let Some(model) = said.strip_prefix("model to `").and_then(|m| m.split('`').next()) {
            how.model = Some(model.to_owned());
        } else if let Some(effort) = said.strip_prefix("effort level to ") {
            how.effort = effort.split_whitespace().next().map(str::to_owned);
        }
    }
}

fn said(content: &Value) -> String {
    match content {
        Value::String(text) => text.trim().to_owned(),
        _ => {
            let texts: Vec<&str> = list(content).filter_map(|b| b["text"].as_str()).collect();
            texts.join("\n").trim().to_owned()
        }
    }
}

/// The name of a command, with its `/`, and the words after it.
fn command(text: &str) -> Option<(&str, &str)> {
    let within = |tag: &str| {
        let (_, rest) = text.split_once(&format!("<{tag}>"))?;
        rest.split(&format!("</{tag}>")).next().map(str::trim)
    };
    let name = text.starts_with("<command-").then(|| within("command-name")).flatten()?;
    Some((name, within("command-args").unwrap_or_default()))
}

/// Text without what a terminal takes for colors.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' if chars.next_if_eq(&'[').is_some() => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
            '\u{1b}' => {}
            c => out.push(c),
        }
    }
    out
}

/// `<command-name>…`, `<task-notification>…`: written by the program.
fn is_tagged(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('<') else {
        return false;
    };
    let tag = rest.split('>').next().unwrap_or_default();
    ["command-", "local-command-", "bash-", "task-notification", "system-reminder"]
        .iter()
        .any(|known| tag.starts_with(known))
}

fn question(value: &Value) -> Question {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Question {
        header: text(&value["header"]),
        text: text(&value["question"]),
        many: value["multiSelect"] == true,
        options: list(&value["options"])
            .map(|o| (text(&o["label"]), text(&o["description"])))
            .collect(),
    }
}

fn step(name: &str, input: &Value) -> Step {
    let text = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
    let first = |keys: &[&str]| keys.iter().map(|k| text(k)).find(|t| !t.is_empty()).unwrap_or_default();
    let (act, what) = match name {
        "Read" => (Act::Read, text("file_path")),
        "Grep" | "Glob" | "LS" | "ToolSearch" => (Act::Search, first(&["pattern", "query", "path"])),
        "Edit" | "MultiEdit" => (Act::Edit, text("file_path")),
        "NotebookEdit" => (Act::Edit, text("notebook_path")),
        "Write" => (Act::Create, text("file_path")),
        "Bash" | "BashOutput" => (Act::Run, text("command")),
        "WebSearch" | "WebFetch" => (Act::Web, first(&["query", "url"])),
        "Agent" | "Task" => (Act::Delegate, text("description")),
        _ => (Act::Other, first(&["description", "query", "path", "name"])),
    };
    Step {
        act,
        tool: name.into(),
        what,
        why: (act == Act::Run).then(|| text("description")).filter(|w| !w.is_empty()),
        outcome: Outcome::Running,
        output: String::new(),
        since: None,
        images: Vec::new(),
        change: (name == "Edit").then(|| (text("old_string"), text("new_string"))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{super::{Talk, feed::Reader as _}, *};

    fn read(lines: &[Value]) -> Talk {
        let mut reader = Reader::default();
        reader.page.cwd = "/w".into();
        for line in lines {
            reader.line(line.to_string().as_bytes());
        }
        reader.page.talk
    }

    fn user(text: &str) -> Value {
        json!({"type": "user", "origin": {"kind": "human"}, "message": {"content": text}})
    }

    fn says(text: &str) -> Value {
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
    }

    fn uses(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": id, "name": name, "input": input}]}})
    }

    fn gives(id: &str, text: &str, failed: bool) -> Value {
        json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "content": text, "is_error": failed}]}})
    }

    #[test]
    fn only_what_is_read_comes_over() {
        let hard = "a \"b\" \\ {c} [\"d\"], \\\" 中\n".repeat(500);
        let lines = [
            json!({"type": "user", "message": {"content": "one \"stdout\":\"kept\""}}),
            json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "t", "name": "Write",
                "input": {"file_path": "/a", "content": "kept"}}]}, "wireToolInputs": {"t": {"content": hard, "n": 1}}, "last": 1}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t", "content": "kept"}]},
                "toolUseResult": {"stdout": hard, "backgroundTaskId": "kept", "originalFile": hard, "file": "@",
                    "structuredPatch": [{"lines": [hard, hard]}]}, "last": 2}),
            json!({"type": "attachment", "content": hard}),
        ];
        let all: String = lines.iter().map(|l| format!("{l}\n")).collect();
        // Here the order counts.
        let all = all.replace("\"@\"", &format!("{{\"filePath\":\"/a\",\"content\":{}}}", json!(hard)));
        let mut sh = std::process::Command::new("/bin/sh")
            .args(["-c", &format!("{ONLY}only")])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut sh.stdin.take().unwrap(), all.as_bytes()).unwrap();
        let out = String::from_utf8(sh.wait_with_output().unwrap().stdout).unwrap();
        let left: Vec<Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(left.len(), 3);
        assert_eq!(left[0], lines[0]);
        assert_eq!(left[1]["message"], lines[1]["message"]);
        assert_eq!((&left[1]["wireToolInputs"], &left[1]["last"]), (&json!({}), &json!(1)));
        assert_eq!(left[2]["message"], lines[2]["message"]);
        assert_eq!((&left[2]["toolUseResult"]["backgroundTaskId"], &left[2]["last"]), (&json!("kept"), &json!(2)));
        assert!(out.len() < 1500, "{}", out.len());
    }

    #[test]
    fn steps_between_words_are_one_item() {
        let talk = read(&[
            user("改一下"),
            says("好。"),
            uses("a", "Bash", json!({"command": "npm run dev", "description": "Start"})),
            uses("b", "Edit", json!({"file_path": "/w/a.rs", "old_string": "1", "new_string": "2"})),
            gives("b", "ok", false),
            gives("a", "Local: http://localhost:5173/", false),
            uses("c", "Write", json!({"file_path": "/w/report.html", "content": "x"})),
            gives("c", "no space", true),
            uses("d", "Read", json!({"file_path": "/w/a.rs"})),
            says("报告是 `plan.md`。"),
        ]);
        assert_eq!(talk.items.len(), 4);
        let Body::Work(steps) = &talk.items[2].body else { panic!() };
        let seen: Vec<_> = steps.iter().map(|s| (s.act, s.outcome)).collect();
        use {Act::*, Outcome::*};
        assert_eq!(seen, [(Run, Done), (Edit, Done), (Create, Failed), (Act::Read, Running)]);
        assert_eq!(steps[1].change, Some(("1".into(), "2".into())));
        // The page that could not be written is not there to open.
        let names: Vec<_> = talk.artifacts.iter().map(Artifact::name).collect();
        assert_eq!(names, ["localhost:5173"]);
    }

    #[test]
    fn a_command_shows_with_what_was_said_to_it() {
        let local = |text: &str| json!({"type": "system", "subtype": "local_command", "content": text});
        let talk = read(&[
            user("<command-message>hi</command-message>\n<command-name>/hi</command-name>\n<command-args>Bob</command-args>"),
            json!({"type": "user", "isMeta": true, "message": {"content": [{"type": "text", "text": "Hi Bob"}]}}),
            says("Hi."),
            local("<command-name>/rename</command-name>\n  <command-message>rename</command-message>\n  <command-args>neu</command-args>"),
            local("<local-command-stdout>Session \u{1b}[1mrenamed\u{1b}[22m to: neu</local-command-stdout>"),
            local("<command-name>/status</command-name><command-args></command-args>"),
            local("<local-command-stdout>Status dialog dismissed</local-command-stdout>"),
            local("<command-name>/effort</command-name><command-args>high</command-args>"),
            local("<local-command-stdout>Set effort level to high</local-command-stdout>"),
            json!({"type": "system", "subtype": "informational", "content": "Unknown command: /nix"}),
            json!({"type": "system", "subtype": "informational", "content": "Something else"}),
        ]);
        let said: Vec<String> = talk
            .items
            .iter()
            .map(|i| match &i.body {
                Body::User { text, .. } => format!("> {text}"),
                Body::Say(text) | Body::Told(text) => text.clone(),
                Body::Unknown(name) => format!("? {name}"),
                _ => panic!(),
            })
            .collect();
        assert_eq!(said, ["> /hi Bob", "Hi.", "> /rename neu", "Session renamed to: neu", "> /status", "? /nix"]);
        assert_eq!(talk.how.effort.as_deref(), Some("high"));
    }

    #[test]
    fn a_queued_message_shows_once() {
        let queue = |op: &str, reason: Option<&str>| {
            json!({"type": "queue-operation", "operation": op, "reason": reason, "content": "等等"})
        };
        let shown = |talk: &Talk| -> Vec<(String, bool)> {
            talk.items
                .iter()
                .filter_map(|i| match &i.body {
                    Body::User { text, queued, .. } => Some((text.clone(), *queued)),
                    _ => None,
                })
                .collect()
        };
        let waits = [queue("enqueue", None)];
        assert_eq!(shown(&read(&waits)), [("等等".into(), true)]);
        let absorbed = [queue("enqueue", None), queue("remove", Some("absorbed_mid_turn"))];
        assert_eq!(shown(&read(&absorbed)), [("等等".into(), false)]);
        let sent = [queue("enqueue", None), json!({"type": "queue-operation", "operation": "dequeue"}), user("等等")];
        assert_eq!(shown(&read(&sent)), [("等等".into(), false)]);
    }

    #[test]
    fn what_the_program_writes_is_not_the_persons() {
        let talk = read(&[
            user("<command-name>/clear</command-name>"),
            user("<div> 怎么居中"),
            json!({"type": "user", "isMeta": true, "message": {"content": "caveat"}}),
            json!({"type": "user", "origin": {"kind": "peer"}, "message": {"content": "hi"}}),
            json!({"type": "assistant", "isSidechain": true, "message": {"content": [{"type": "text", "text": "x"}]}}),
            json!({"type": "something-new", "message": 3}),
            json!({"type": "user", "isCompactSummary": true, "message": {"content": "long"}}),
        ]);
        let bodies: Vec<_> = talk.items.iter().map(|i| &i.body).collect();
        assert!(matches!(bodies[..], [Body::User { .. }, Body::Compacted]), "{bodies:?}");
    }

    #[test]
    fn a_question_gets_its_answer() {
        let ask = json!({"questions": [{"header": "平台", "question": "哪个？", "multiSelect": false,
            "options": [{"label": "iOS", "description": "手机"}]}]});
        let mut answer = gives("q", "answered", false);
        answer["toolUseResult"] = json!({"answers": {"哪个？": "iOS"}});
        let talk = read(&[uses("q", "AskUserQuestion", ask), answer]);
        let Body::Question { questions, answers } = &talk.items[0].body else { panic!() };
        assert_eq!(questions[0].options[0].0, "iOS");
        assert_eq!(answers.as_deref(), Some(&[("哪个？".to_owned(), "iOS".to_owned())][..]));
    }

    #[test]
    fn an_interruption_ends_what_ran() {
        let talk = read(&[
            uses("a", "Bash", json!({"command": "sleep 9"})),
            user("[Request interrupted by user for tool use]"),
        ]);
        let Body::Work(steps) = &talk.items[0].body else { panic!() };
        assert_eq!(steps[0].outcome, Outcome::Failed);
        assert_eq!(talk.items[1].body, Body::Interrupted);
    }

    #[test]
    fn what_goes_on_beside_is_known_until_it_ends() {
        let call = |id: &str, at: &str| json!({"type": "assistant", "timestamp": at, "message": {"content": [
            {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": "make", "description": "Build it"}}]}});
        let begun = |id: &str, task: &str| json!({"type": "user", "toolUseResult": {"backgroundTaskId": task}, "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "content": "started"}]}});
        let mut lines = vec![
            call("c1", "1970-01-01T00:00:01Z"), begun("c1", "t1"),
            call("c2", "1970-01-01T00:00:02Z"), begun("c2", "t2"),
        ];
        let talk = read(&lines);
        assert_eq!(talk.now.beside.iter().map(|b| (b.what.as_str(), b.since)).collect::<Vec<_>>(), [
            ("Build it", Some(1000)), ("Build it", Some(2000))]);
        lines.push(json!({"type": "queue-operation", "operation": "enqueue",
            "content": "<task-notification>\n<task-id>t1</task-id>\n<tool-use-id>c1</tool-use-id>\n<status>completed</status>"}));
        let talk = read(&lines);
        assert_eq!(talk.now.beside.len(), 1);
        assert_eq!(talk.now.beside[0].ids[1], "t2");
        // Its words are not the person's.
        assert!(!talk.items.iter().any(|i| matches!(i.body, Body::User { .. })));
    }

    #[test]
    fn it_says_how_it_works() {
        let mut reader = Reader::default();
        for line in [
            r#"{"type":"permission-mode","permissionMode":"plan"}"#,
            r#"{"type":"assistant","effort":"medium","message":{"model":"claude-opus-5-6","content":[],"usage":{"input_tokens":2,"cache_read_input_tokens":900,"output_tokens":98}}}"#,
            r#"{"type":"assistant","message":{"model":"<synthetic>","content":[],"usage":{"input_tokens":0}}}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"model":"claude-haiku-5-5","content":[]}}"#,
        ] {
            assert!(feed::Reader::line(&mut reader, line.as_bytes()));
        }
        let how = &reader.page.talk.how;
        assert_eq!((how.model.as_deref(), how.effort.as_deref()), (Some("claude-opus-5-6"), Some("medium")));
        assert_eq!((how.leave, how.used, how.room), (Some(Leave::Plan), Some(1000), None));
        for line in [
            r#"{"type":"user","message":{"content":"<local-command-stdout>Set model to `Sonnet 5.6` and saved as your default for new sessions</local-command-stdout>"}}"#,
            r#"{"type":"system","subtype":"local_command","content":"<local-command-stdout>Set effort level to max (this session only): …</local-command-stdout>"}"#,
            r#"{"type":"system","subtype":"local_command","content":"<local-command-stdout>Kept model as `Opus 5.6`</local-command-stdout>"}"#,
        ] {
            feed::Reader::line(&mut reader, line.as_bytes());
        }
        let how = &reader.page.talk.how;
        assert_eq!((how.model.as_deref(), how.effort.as_deref()), (Some("Sonnet 5.6"), Some("max")));
        feed::Reader::line(&mut reader, br#"{"type":"user","isCompactSummary":true,"message":{"content":"x"}}"#);
        assert_eq!(reader.page.talk.how.used, None);
    }

    #[test]
    fn words_between_steps_are_kept_and_thoughts_are_not() {
        let thinks = |text: &str, marked: bool| {
            let mut line = json!({"type": "assistant", "message": {"content": [{"type": "thinking", "thinking": text}]}});
            if marked {
                line["staysIfReplyIsCut"] = true.into();
            }
            line
        };
        let talk = read(&[thinks("", false), thinks("Tests pass; packing next.", true), thinks("hidden", false), says("Done.")]);
        let said: Vec<_> = talk.items.iter().map(|i| &i.body).collect();
        assert_eq!(said, [&Body::Say("Tests pass; packing next.".into()), &Body::Say("Done.".into())]);
    }
}
