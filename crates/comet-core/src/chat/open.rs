//! Any other agent: it writes its conversation itself, as
//! `~/.comet/chats/<pid>.jsonl`, in the format of
//! `skills/comet-chat/references/format.md`. This one is a promise: what is
//! read here must go on being read.

use std::collections::HashMap;

use serde_json::Value;

use super::{
    Act, Body, Mood, Outcome, Pic, Question, Step,
    ask::Ask,
    feed::{self, Page, list, tail},
};
use crate::artifact::{self, Artifact, Kind, Place};

/// See [`feed`]. A file from before its process began was another's, whose
/// number came around again.
pub(super) const FIND: &str = r#"
home=${COMET_CHATS:-$HOME/.comet/chats}
for p in $(ps -t "$seat" -o pid=); do
  [ -f "$home/$p.jsonl" ] || continue
  born=$(LC_ALL=C ps -o lstart= -p "$p" | sed 's/ *$//')
  born=$(LC_ALL=C date -j -f '%a %b %d %T %Y' "$born" +%s 2>/dev/null || LC_ALL=C date -d "$born" +%s)
  last=$(stat -c %Y "$home/$p.jsonl" 2>/dev/null || stat -f %m "$home/$p.jsonl")
  [ "$last" -ge $((born - 2)) ] && pid=$p && f=$home/$p.jsonl
done
[ -n "$pid" ] && {
  echo 'A comet'
  printf 'S %s\n' "$(head -n 1 "$f" | head -c 4000)"
  only() { LC_ALL=C grep '^{'; }
  look() { log=; [ -f "$f" ] && log=$f; }
}
"#;

/// Turns the lines of a conversation into its [`super::Talk`].
#[derive(Default)]
pub struct Reader {
    pub page: Page,
    agent: Option<String>,
    asked: u64,
    /// Where the things that may still change are: item, and step in it.
    known: HashMap<String, (u64, usize)>,
}

impl feed::Reader for Reader {
    fn page(&mut self) -> &mut Page {
        &mut self.page
    }

    fn restart(&mut self) {
        self.page.restart();
        self.page.talk.agent = self.agent.clone();
        self.known.clear();
    }

    /// The first line, also when the start of a long file is not read.
    fn session(&mut self, state: &[u8]) {
        if let Ok(line) = serde_json::from_slice(state) {
            self.hello(&line);
        }
    }

    fn line(&mut self, line: &[u8]) -> bool {
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return false;
        };
        let text = |key: &str| line[key].as_str().unwrap_or_default();
        let now = self.page.now();
        if now.is_some() {
            self.page.talk.now.last = now;
            if text("type") == "user" && line["queued"] != true {
                self.page.talk.now.turn = now;
            }
        }
        match text("type") {
            "hello" => self.hello(&line),
            "title" => self.page.talk.title = Some(text("text").to_owned()).filter(|t| !t.is_empty()),
            "cwd" => self.page.enter(text("path")),
            "state" => {
                self.page.talk.ask = None;
                self.page.talk.mood = match text("state") {
                    "working" => Mood::Working,
                    "waiting" => Mood::Waiting,
                    _ => Mood::Idle,
                };
            }
            "user" => {
                let images = self.pictures(&line);
                let queued = line["queued"] == true;
                let body = Body::User { text: text("text").trim().to_owned(), images, queued };
                self.put(text("id"), body);
            }
            "say" => self.say(&line),
            "step" => self.step(&line),
            "question" => {
                let questions = list(&line["questions"]).map(question).collect();
                self.put(text("id"), Body::Question { questions, answers: None });
                self.page.talk.mood = Mood::Waiting;
            }
            "answer" => {
                let given = list(&line["answers"])
                    .map(|a| {
                        let part = |key: &str| a[key].as_str().unwrap_or_default().to_owned();
                        (part("question"), part("answer"))
                    })
                    .collect();
                if let Some(&(at, _)) = self.known.get(text("id"))
                    && let Some(Body::Question { answers, .. }) = self.page.find(at)
                {
                    *answers = Some(given);
                }
            }
            "approve" => {
                let keys = |key: &str, or: &str| line[key].as_str().unwrap_or(or).as_bytes().to_vec();
                self.page.talk.mood = Mood::Waiting;
                self.asked += 1;
                self.page.talk.ask = Some(Ask {
                    question: text("question").to_owned(),
                    what: text("what").to_owned(),
                    allow: keys("allow", "y"),
                    deny: keys("deny", "n"),
                    nth: self.asked,
                });
            }
            "artifact" => {
                let made = match line["path"].as_str() {
                    Some(path) => Some(Artifact::file(path, &self.page.cwd)),
                    None => Artifact::parse(text("url"), &self.page.cwd),
                };
                made.into_iter().for_each(|made| self.page.found(made));
            }
            "compacted" => drop(self.page.push(Body::Compacted)),
            "interrupted" => {
                self.page.talk.mood = Mood::Idle;
                self.page.talk.ask = None;
                self.page.push(Body::Interrupted);
            }
            "clear" => feed::Reader::restart(self),
            // What a later version adds is passed over.
            _ => {}
        }
        true
    }
}

impl Reader {
    fn hello(&mut self, line: &Value) {
        if line["type"] != "hello" {
            return;
        }
        let text = |key: &str| line[key].as_str().filter(|t| !t.is_empty());
        self.agent = text("agent").map(|name| name.chars().take(40).collect());
        self.page.talk.agent = self.agent.clone();
        if let Some(cwd) = text("cwd") {
            self.page.enter(cwd);
        }
        if let Some(title) = text("title") {
            self.page.talk.title = Some(title.to_owned());
        }
    }

    /// Adds an item, or changes the one of this id.
    fn put(&mut self, id: &str, body: Body) {
        if let Some(&(at, _)) = self.known.get(id)
            && let Some(old) = self.page.find(at)
        {
            *old = body;
            return;
        }
        let at = self.page.push(body);
        if !id.is_empty() {
            self.known.insert(id.to_owned(), (at, 0));
        }
    }

    /// Files, by whole paths or from the folder the agent is in.
    fn pictures(&self, line: &Value) -> Vec<Pic> {
        let paths = list(&line["images"]).filter_map(Value::as_str);
        let files = paths.filter_map(|path| match Artifact::file(path, &self.page.cwd).place {
            Place::File(path) => Some(Pic::File(path)),
            _ => None,
        });
        files.take(20).collect()
    }

    fn say(&mut self, line: &Value) {
        let id = line["id"].as_str().unwrap_or_default();
        let before = match self.known.get(id).copied().and_then(|(at, _)| self.page.find(at)) {
            Some(Body::Say(text)) => text.clone(),
            _ => String::new(),
        };
        let whole = match line["text"].as_str() {
            Some(text) => text.to_owned(),
            None => before + line["add"].as_str().unwrap_or_default(),
        };
        if whole.trim().is_empty() {
            return;
        }
        // While it grows, a name may be half there.
        if line["add"].is_null() || line["done"] == true {
            self.page.names(&whole);
        }
        self.put(id, Body::Say(whole));
    }

    fn step(&mut self, line: &Value) {
        let id = line["id"].as_str().unwrap_or_default();
        let known = self.known.get(id).copied();
        let mut step = known
            .and_then(|(at, n)| match self.page.find(at)? {
                Body::Work(steps) => steps.get(n).cloned(),
                _ => None,
            })
            .unwrap_or(Step {
                act: Act::Other,
                tool: String::new(),
                what: String::new(),
                why: None,
                outcome: Outcome::Running,
                output: String::new(),
                change: None,
                since: self.page.now(),
                images: Vec::new(),
            });
        let text = |key: &str| line[key].as_str().map(str::to_owned);
        if let Some(act) = line["act"].as_str() {
            step.act = match act {
                "read" => Act::Read,
                "search" => Act::Search,
                "edit" => Act::Edit,
                "create" => Act::Create,
                "run" => Act::Run,
                "web" => Act::Web,
                "delegate" => Act::Delegate,
                _ => Act::Other,
            };
        }
        step.tool = text("tool").unwrap_or(step.tool);
        step.what = text("what").unwrap_or(step.what);
        step.why = text("why").or(step.why);
        step.output = text("output").map(|o| tail(&o).to_owned()).unwrap_or(step.output);
        if line["old"].is_string() || line["new"].is_string() {
            step.change = Some((text("old").unwrap_or_default(), text("new").unwrap_or_default()));
        }
        if line["images"].is_array() {
            step.images = self.pictures(line);
        }
        step.outcome = match line["state"].as_str() {
            Some("done") => Outcome::Done,
            Some("failed") => Outcome::Failed,
            Some("running") => Outcome::Running,
            _ => step.outcome,
        };
        if step.outcome == Outcome::Done {
            self.made(&step);
        }
        if let Some((at, n)) = known
            && let Some(Body::Work(steps)) = self.page.find(at)
            && let Some(old) = steps.get_mut(n)
        {
            *old = step;
            return;
        }
        let at = self.page.work(step);
        if !id.is_empty() {
            self.known.insert(id.to_owned(), at);
        }
    }

    /// What a step that went well leaves to look at.
    fn made(&mut self, step: &Step) {
        match step.act {
            Act::Create | Act::Edit if !step.what.is_empty() => {
                let made = Artifact::file(&step.what, &self.page.cwd);
                if step.act == Act::Create || made.kind != Kind::Code {
                    self.page.found(made);
                }
            }
            Act::Run => {
                for found in artifact::addresses(&step.output, &self.page.cwd) {
                    if matches!(found.place, Place::Port { .. }) {
                        self.page.found(found);
                    }
                }
            }
            _ => {}
        }
    }
}

fn question(value: &Value) -> Question {
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    Question {
        header: text(value, "header"),
        text: text(value, "text"),
        many: value["many"] == true,
        options: list(&value["options"]).map(|o| (text(o, "label"), text(o, "about"))).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{super::{Talk, feed::Reader as _}, *};

    fn read(lines: &str) -> Talk {
        let mut reader = Reader::default();
        for line in lines.lines().filter(|l| !l.is_empty()) {
            assert!(reader.line(line.as_bytes()), "{line}");
        }
        reader.page.talk
    }

    /// The example people copy from is read whole.
    #[test]
    fn the_example_of_the_format() {
        let doc = include_str!("../../../../skills/comet-chat/references/format.md");
        let example = doc.split("```jsonl\n").nth(1).unwrap().split("```").next().unwrap();
        let talk = read(example);
        assert_eq!(talk.agent.as_deref(), Some("Acme Agent"));
        assert_eq!(talk.title.as_deref(), Some("给结账页加上 Apple Pay"));
        assert_eq!((talk.mood, &talk.ask), (Mood::Idle, &None));
        let [user, work, say] = &talk.items[..] else { panic!("{:?}", talk.items) };
        assert!(matches!(&user.body, Body::User { queued: false, .. }));
        let Body::Work(steps) = &work.body else { panic!() };
        assert_eq!(steps.iter().map(|s| (s.act, s.outcome)).collect::<Vec<_>>(), [
            (Act::Edit, Outcome::Done),
            (Act::Run, Outcome::Done),
        ]);
        assert_eq!(steps[1].what, "npm test");
        assert_eq!(say.body, Body::Say("加好了，测试 12/12 通过。".into()));
        assert_eq!(talk.artifacts.len(), 1);
    }

    #[test]
    fn it_asks_until_it_goes_on() {
        let asks = r#"{"type":"approve","question":"Run it?","what":"rm -r dist"}"#;
        let talk = read(asks);
        assert_eq!(talk.mood, Mood::Waiting);
        assert_eq!(talk.ask.unwrap().allow, b"y");
        let talk = read(&format!("{asks}\n{}", r#"{"type":"state","state":"working"}"#));
        assert_eq!((talk.mood, talk.ask), (Mood::Working, None));
    }

    #[test]
    fn a_new_conversation_keeps_the_name_and_unknown_lines_do_no_harm() {
        let talk = read(
            r#"{"type":"hello","agent":"A"}
{"type":"user","text":"one"}
{"type":"hologram","x":[1]}
{"type":"clear"}
{"type":"question","id":"q","questions":[{"text":"Which?","options":[{"label":"a","about":"b"}]}]}
{"type":"answer","id":"q","answers":[{"question":"Which?","answer":"a"}]}"#,
        );
        assert_eq!(talk.agent.as_deref(), Some("A"));
        let [one] = &talk.items[..] else { panic!("{:?}", talk.items) };
        let Body::Question { answers, .. } = &one.body else { panic!() };
        assert_eq!(answers.as_ref().unwrap()[0], ("Which?".into(), "a".into()));
    }
}
