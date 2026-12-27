//! Finds which agent runs in a terminal and follows what it records.

use std::{collections::{HashMap, HashSet}, io::Write, sync::Arc, time::Duration};

use serde_json::Value;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, BufReader},
    sync::watch,
};

use super::{Body, Item, Mood, Pic, Step, Talk, claude, codex, open, pic::taken_out};
use crate::{
    Fault, Result,
    artifact::{self, Artifact, Place},
    host::quote,
    ssh::Ssh,
};

/// How much of a long conversation is read at first.
const RECENT: usize = 4_000_000;
/// How much of the file is searched for that.
const SEARCHED: usize = 40_000_000;
/// How much of a command's output is kept.
const OUTPUT: usize = 4_000;

/// Prints the conversation and what is added to it, whole lines only. Its own
/// words start with a capital: `A` and the agent, `S` and a state of the
/// session, `D` and the folder of its agent if that is not the usual one,
/// `C` and the folder it works in, `T` and its clock, `N` when a conversation
/// starts (over), with the offset it is read from and its file, `Z` before
/// lines that are packed, `E` after the lines there are for now, with the
/// offset they end at, `H` to notice a connection that has gone, `X` at the
/// end. The conversation's lines start with `{`.
///
/// What was read of a file before (`known`, up to `at`) is not sent again: all
/// there is of a dozen conversations takes minutes on a phone's network.
///
/// An agent's part finds its process (`pid`), and defines `look`, which sets
/// `log` to the conversation's file once there is one, and `only`, which
/// drops what the phone has no use for: most of a file is pictures and the
/// program's log of its requests.
const FOLLOW: &str = r#"
bye() { echo X; read -r _; exit; }
seat='@SEAT@'
case $seat in
  /dev/*) seat=${seat#/dev/} ;;
  *) seat=$(ps -o tty= -p "$seat" | tr -d ' ') ;;
esac
case $seat in ''|'?'|'??') bye ;; esac
# What a program was given in its surroundings; no more of them is read.
given() {
  { tr '\0' '\n' < "/proc/$2/environ" || ps eww -o command= -p "$2" | tr ' ' '\n'; } 2>/dev/null | sed -n "s/^$1=//p" | tail -n 1
}
# Much at once goes packed.
send() {
  if [ "$1" -gt 20000 ] && command -v gzip >/dev/null; then echo Z && gzip -c; else cat; fi
}
pid= log= off=-1 n=0 told= known=@LOG@ rest=@AT@
@CLAUDE@
[ -n "$pid" ] || {
:
@CODEX@
}
[ -n "$pid" ] || {
:
@OPEN@
}
[ -n "$pid" ] || bye
echo "T $(date +%s)"
while kill -0 "$pid" 2>/dev/null; do
  was=$log
  look
  [ "$was" = "$log" ] || {
    off=-1
    [ -n "$known" ] && [ "$log" = "$known" ] && off=$rest
    known=
  }
  if [ -n "$log" ]; then
    size=$(wc -c < "$log" 2>/dev/null | tr -d ' ')
    size=${size:-0}
    # A line still being written waits for its end.
    if [ "$size" -gt 0 ] && [ "$size" != "$off" ] && [ -z "$(tail -c "+$size" "$log" | head -c 1)" ]; then
      if [ "$off" -lt 0 ] || [ "$size" -lt "$off" ]; then
        from=$((size > @SEARCHED@ ? size - @SEARCHED@ : 0))
        echo "N$from $log" || exit
        # A first line that lost its start is made harmless, not taken for
        # one of the words above.
        tail -c "+$((from + 1))" "$log" | head -c "$((size - from))" | only | tail -c @RECENT@ |
          LC_ALL=C sed '1s/^[^{]*//' | send "$((size - from))"
      else
        tail -c "+$((off + 1))" "$log" | head -c "$((size - off))" | only | send "$((size - off))"
      fi
      echo "E$size" || exit
      off=$size
      told=1
    fi
  fi
  # Nothing was said yet: that is known now, too.
  [ -n "$told" ] || { told=1; echo E || exit; }
  n=$((n + 1))
  [ $((n % 20)) -eq 0 ] && { echo H || exit; }
  sleep 0.4
done
bye
"#;

/// Reads one agent's record.
pub(super) trait Reader: Send {
    fn page(&mut self) -> &mut Page;
    /// The conversation starts over, as after `/clear`.
    fn restart(&mut self);
    fn session(&mut self, _state: &[u8]) {}
    /// Whether the line could be read.
    fn line(&mut self, line: &[u8]) -> bool;
}

/// What was read of a conversation, to go on from there after a break.
#[derive(Default)]
pub(crate) struct Kept {
    /// The agent, as the script names it.
    agent: Vec<u8>,
    reader: Option<Box<dyn Reader>>,
    /// The file, and how much of it was read.
    log: Option<(String, u64)>,
    /// All there was has been read once.
    whole: bool,
}

impl Kept {
    /// Whether the line says which agent it is. Another starts over.
    fn meet(&mut self, line: &[u8]) -> bool {
        let mut reader: Box<dyn Reader> = match line {
            b"A claude\n" => Box::<claude::Reader>::default(),
            b"A codex\n" => Box::<codex::Reader>::default(),
            b"A comet\n" => Box::<open::Reader>::default(),
            _ => return false,
        };
        if self.agent != line {
            reader.page().talk.unsaid = line == b"A codex\n";
            *self = Self { agent: line.into(), reader: Some(reader), log: None, whole: false };
        }
        true
    }
}

/// Lines on their way. They count once all are there: a break in between
/// would leave some that come again.
#[derive(Default)]
struct Batch {
    lines: Vec<u8>,
    /// They begin a conversation, not at its start (`cut`), in this file.
    begins: Option<(bool, String)>,
}

impl Batch {
    /// Gives them to the reader; `end` is where in the file they end.
    fn read(&mut self, reader: &mut dyn Reader, log: &mut Option<(String, u64)>, end: Option<u64>) {
        let mut first = false;
        let begins = self.begins.take();
        if let Some((cut, _)) = &begins {
            reader.restart();
            reader.page().talk.cut = *cut;
            reader.page().talk.unsaid = false;
            first = true;
        }
        for line in self.lines.split_inclusive(|b| *b == b'\n').filter(|l| matches!(l[0], b'{' | b'\n')) {
            let whole = reader.line(line);
            reader.page().talk.cut |= std::mem::take(&mut first) && !whole;
        }
        self.lines.clear();
        match (begins, log, end) {
            (Some((_, file)), log, Some(end)) => *log = Some((file, end)),
            (None, Some((_, at)), Some(end)) => *at = end,
            _ => {}
        }
    }
}

/// Reads one packed file from the pipe, and nothing after it.
async fn unpack(pipe: &mut (impl AsyncBufRead + Unpin), to: &mut Vec<u8>) -> Result<()> {
    let mut packed = flate2::write::GzDecoder::new(to);
    loop {
        let come = pipe.fill_buf().await?;
        if come.is_empty() {
            return Err(Fault::Lost);
        }
        // Something always follows, and is not taken.
        let taken = packed.write(come)?;
        if taken == 0 {
            packed.finish()?;
            return Ok(());
        }
        pipe.consume(taken);
    }
}

/// [`FOLLOW`] for this terminal, from this place in this file.
pub(super) fn script(seat: &str, log: &str, at: u64) -> String {
    FOLLOW
        .replace("@CLAUDE@", &claude::FIND.replace("@ONLY@", claude::ONLY))
        .replace("@CODEX@", codex::FIND)
        .replace("@OPEN@", open::FIND)
        .replace("@SEAT@", seat)
        .replace("@RECENT@", &RECENT.to_string())
        .replace("@SEARCHED@", &SEARCHED.to_string())
        .replace("@AT@", &at.to_string())
        .replace("@LOG@", &quote(log))
}

/// Follows the conversation in a terminal, named by its device or by a
/// process in it, from where it was `kept`. Returns when the agent ends.
pub(crate) async fn follow(ssh: &Ssh, seat: &str, talk: &watch::Sender<Talk>, kept: &mut Kept) -> Result<()> {
    if !seat.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/') {
        return Err(Fault::Remote("not a terminal".into()));
    }
    let (log, at) = kept.log.as_ref().map_or(("", 0), |(log, at)| (&log[..], *at));
    let quoted = script(seat, log, at).replace('\'', r"'\''");
    let mut pipe = BufReader::with_capacity(1 << 16, ssh.spawn(&format!("/bin/sh -c '{quoted}'")).await?);
    let (mut met, mut caught_up) = (false, false);
    let mut batch = Batch::default();
    let mut line = Vec::new();
    loop {
        line.clear();
        if pipe.read_until(b'\n', &mut line).await? == 0 {
            return Err(Fault::Lost);
        }
        if !met {
            if line == b"X\n" {
                if kept.reader.is_none() {
                    return Err(Fault::Remote("no conversation here".into()));
                }
                // Its agent ended while nobody looked.
                talk.send_modify(|t| t.mood = Mood::Gone);
                return Ok(());
            }
            met = kept.meet(&line);
            continue;
        }
        let Kept { reader: Some(reader), log, whole, .. } = &mut *kept else { unreachable!("it was met") };
        // What comes first was written while nobody looked.
        reader.page().live = caught_up;
        match line[0] {
            b'{' | b'\n' => {
                batch.lines.extend_from_slice(&line);
                continue;
            }
            b'Z' => {
                unpack(&mut pipe, &mut batch.lines).await?;
                continue;
            }
            b'S' => {
                reader.session(line.get(2..).unwrap_or_default());
                // Until all there is was read once, what is shown stays.
                if !*whole {
                    continue;
                }
            }
            b'D' => {
                reader.page().talk.home = Some(String::from_utf8_lossy(&line[1..]).trim().to_owned());
                continue;
            }
            b'C' => {
                let cwd = String::from_utf8_lossy(&line[1..]).trim().to_owned();
                // It may have gone elsewhere since it began.
                if cwd.starts_with('/') && log.is_none() {
                    reader.page().enter(&cwd);
                }
                continue;
            }
            b'T' => {
                let there = std::str::from_utf8(&line[1..]).ok().and_then(|t| t.trim().parse::<i64>().ok());
                reader.page().set_clock(there);
                continue;
            }
            b'N' => {
                let begins = String::from_utf8_lossy(&line[1..]);
                let (from, file) = begins.trim_end_matches('\n').split_once(' ').unwrap_or((&begins, ""));
                batch = Batch { lines: Vec::new(), begins: Some((from != "0", file.to_owned())) };
                continue;
            }
            b'E' => {
                let end = std::str::from_utf8(&line[1..]).ok().and_then(|at| at.trim().parse().ok());
                batch.read(&mut **reader, log, end);
                caught_up = true;
                reader.page().live = true;
                if !std::mem::replace(whole, true) {
                    // Else what the agent made would come a moment after the rest.
                    reader.page().settle(ssh).await;
                    let by = shift(&talk.borrow().items, &reader.page().talk.items);
                    reader.page().rebase(by);
                }
            }
            b'X' => {
                reader.page().talk.mood = Mood::Gone;
                talk.send_replace(reader.page().talk.clone());
                return Ok(());
            }
            _ => continue,
        }
        publish(talk, reader.page());
        if reader.page().settle(ssh).await {
            publish(talk, reader.page());
        }
    }
}

/// Milliseconds since 1970.
pub(super) fn now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_millis() as u64)
}

/// The milliseconds since 1970 of a time such as `2026-12-22T11:11:54.123Z`.
pub(super) fn utc(stamp: &str) -> Option<u64> {
    let (date, time) = stamp.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let mut time = time.splitn(3, ':');
    let (hour, minute) = (time.next()?.parse::<i64>().ok()?, time.next()?.parse::<i64>().ok()?);
    let second = time.next()?.parse::<f64>().ok()?;
    // Days from the civil calendar, with years that begin in March.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let whole = ((days * 24 + hour) * 60 + minute) * 60_000;
    u64::try_from(whole + (second * 1000.0).round() as i64).ok()
}

fn publish(talk: &watch::Sender<Talk>, page: &Page) {
    talk.send_if_modified(|shown| {
        let changed = *shown != page.talk;
        if changed {
            *shown = page.talk.clone();
        }
        changed
    });
}

/// The conversation as it is put together.
#[derive(Default)]
pub struct Page {
    pub talk: Talk,
    pub(super) cwd: String,
    /// What to add to the computer's clock to have this phone's.
    skew: i64,
    /// All there was has been read.
    live: bool,
    /// Where the agent has been, the latest last.
    been: Vec<String>,
    /// What came up, in order, whether or not it is known to be there.
    found: Vec<Found>,
    /// Names it gave, and where they turned out to be, if anywhere.
    known: HashMap<String, Option<String>>,
    /// Those to ask the computer about. What was known of them stays.
    asked: HashSet<String>,
    next: u64,
    /// Added to the ids shown, so that an item keeps its own when all is
    /// read anew.
    base: u64,
}

impl Page {
    /// What the computer's clock says now, in seconds.
    pub(super) fn set_clock(&mut self, there: Option<i64>) {
        self.skew = there.map_or(0, |t| now() as i64 - t * 1000);
    }

    /// The time, for a record that has none: what is new was just written.
    pub(super) fn now(&self) -> Option<u64> {
        self.live.then(now)
    }

    /// A time of the record by this phone's clock.
    pub(super) fn clock(&self, millis: u64) -> u64 {
        millis.saturating_add_signed(self.skew)
    }

    /// `2026-12-22T11:11:54.123Z`, as records have it, by this phone's clock.
    pub(super) fn time(&self, stamp: &Value) -> Option<u64> {
        utc(stamp.as_str()?).map(|t| self.clock(t))
    }

    pub(super) fn restart(&mut self) {
        self.talk = Talk {
            mood: self.talk.mood,
            home: self.talk.home.take(),
            cwd: self.talk.cwd.take(),
            ..Talk::default()
        };
        self.been.clear();
        self.found.clear();
        self.known.clear();
        self.asked.clear();
    }

    fn rebase(&mut self, by: u64) {
        if by != 0 {
            self.base = self.base.wrapping_add(by);
            for item in &mut self.talk.items {
                let item = Arc::make_mut(item);
                item.id = item.id.wrapping_add(by);
            }
        }
    }

    pub(super) fn push(&mut self, mut body: Body) -> u64 {
        if let Body::User { text, images, .. } = &mut body {
            let (words, found) = taken_out(text);
            *text = words;
            // The marks are of those that came along.
            let marks = found.iter().filter(|p| **p == Pic::Unseen).count();
            let more = marks.saturating_sub(images.len());
            images.extend(found.into_iter().filter(|p| *p != Pic::Unseen));
            images.extend(std::iter::repeat_n(Pic::Unseen, more));
        }
        self.next += 1;
        self.talk.items.push(Arc::new(Item { id: self.next.wrapping_add(self.base), body }));
        self.next
    }

    pub(super) fn find(&mut self, id: u64) -> Option<&mut Body> {
        let id = id.wrapping_add(self.base);
        let item = self.talk.items.iter_mut().rev().find(|item| item.id == id)?;
        Some(&mut Arc::make_mut(item).body)
    }

    /// Adds a step to the work going on. Returns its item and its place there.
    pub(super) fn work(&mut self, step: Step) -> (u64, usize) {
        // Queued words of the person stay last.
        let last = self.talk.items.iter_mut().rev().find(|i| !matches!(i.body, Body::User { queued: true, .. }));
        if let Some(item) = last.filter(|item| matches!(item.body, Body::Work(_))) {
            let item = Arc::make_mut(item);
            let Body::Work(steps) = &mut item.body else { unreachable!() };
            steps.push(step);
            return (item.id.wrapping_sub(self.base), steps.len() - 1);
        }
        (self.push(Body::Work(vec![step])), 0)
    }

    pub(super) fn found(&mut self, found: Artifact) {
        self.found.retain(|f| !matches!(f, Found::Sure(a) if a.place == found.place));
        self.found.push(Found::Sure(found));
        self.show();
    }

    pub(super) fn enter(&mut self, cwd: &str) {
        if self.cwd != cwd || self.been.is_empty() {
            self.cwd = cwd.into();
            self.talk.cwd = Some(cwd.into());
            self.been.retain(|b| b != cwd);
            self.been.push(cwd.into());
        }
    }

    /// Takes the addresses and the files from what the agent says.
    pub(super) fn names(&mut self, text: &str) {
        for found in artifact::addresses(text, &self.cwd) {
            self.found(found);
        }
        for name in artifact::files(text) {
            let places = self.places(name);
            // It may be there by now, or in a folder that was not known.
            if self.known.get(name).and_then(Option::as_ref).is_none_or(|at| places.first() != Some(at)) {
                self.asked.insert(name.into());
            }
            self.found.retain(|f| !matches!(f, Found::Named { name: n, .. } if n == name));
            self.found.push(Found::Named { name: name.into(), places });
        }
        self.show();
    }

    fn places(&self, name: &str) -> Vec<String> {
        let at = |cwd: &str| match Artifact::parse(name, cwd)?.place {
            Place::File(path) => Some(path),
            _ => None,
        };
        let mut places: Vec<String> = Vec::new();
        let mut add = |path: Option<String>| places.extend(path.filter(|p| !places.contains(p)));
        // A whole path is the same from everywhere.
        add(at(&self.cwd));
        let short = at("").unwrap_or_default();
        if name.starts_with(['/', '~']) || name.contains("://") {
            return places;
        }
        self.been.iter().rev().for_each(|cwd| add(at(cwd)));
        for found in self.found.iter().rev() {
            if let Found::Sure(Artifact { place: Place::File(path), .. }) = found
                && path.ends_with(&short)
            {
                add(Some(path.clone()));
            }
        }
        // `/Users/someone` is the highest: above it is nobody's work.
        let mut above = self.cwd.as_str();
        while let Some((folder, _)) = above.rsplit_once('/').filter(|(f, _)| f.matches('/').count() > 1) {
            above = folder;
            add(at(folder));
        }
        places
    }

    /// Asks the computer which of the files named are there. Says whether
    /// that changed what is shown. Without an answer it is asked again later.
    async fn settle(&mut self, ssh: &Ssh) -> bool {
        let open: Vec<(&str, &[String])> = self
            .found
            .iter()
            .filter_map(|f| match f {
                Found::Named { name, places } if self.asked.contains(name) => Some((&name[..], &places[..])),
                _ => None,
            })
            .collect();
        if open.is_empty() {
            return false;
        }
        let script = which(&open);
        let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(3), ssh.script(&script)).await else {
            return false;
        };
        let Some(answers) = answers(&out, &open) else { return false };
        self.known.extend(answers);
        self.asked.clear();
        let before = self.talk.artifacts.clone();
        self.show();
        before != self.talk.artifacts
    }

    fn show(&mut self) {
        let mut shown: Vec<Artifact> = Vec::new();
        for found in &self.found {
            let artifact = match found {
                Found::Sure(artifact) => artifact.clone(),
                Found::Named { name, .. } => match self.known.get(name) {
                    Some(Some(path)) => Artifact::file(path, ""),
                    _ => continue,
                },
            };
            shown.retain(|a| a.place != artifact.place);
            shown.push(artifact);
        }
        self.talk.artifacts = shown;
    }
}

/// A script that prints, for each name, the number of the first of its places
/// that holds a file, or `-`, and `.` at the end.
fn which(open: &[(&str, &[String])]) -> String {
    let mut script = String::from(
        "t() { n=0; for f; do [ -f \"$f\" ] && [ -r \"$f\" ] && { echo $n; return; }; n=$((n + 1)); done; echo -; }\n",
    );
    for (_, places) in open {
        script.push('t');
        for path in *places {
            script.push(' ');
            match path.strip_prefix("~/") {
                Some(rest) => script.push_str(&format!("\"$HOME\"/{}", quote(rest))),
                None => script.push_str(&quote(path)),
            }
        }
        script.push('\n');
    }
    script + "echo .\n"
}

fn answers(out: &str, open: &[(&str, &[String])]) -> Option<Vec<(String, Option<String>)>> {
    let lines: Vec<&str> = out.lines().collect();
    let (&".", lines) = lines.split_last()? else { return None };
    (lines.len() == open.len()).then(|| {
        let one = |(line, (name, places)): (&&str, &(&str, &[String]))| {
            ((*name).to_owned(), line.parse().ok().and_then(|n: usize| places.get(n).cloned()))
        };
        lines.iter().zip(open).map(one).collect()
    })
}

/// Something that came up in a conversation.
enum Found {
    Sure(Artifact),
    /// A file the agent named, with the places it may be, the likeliest
    /// first. Agents change folders, and shorten what they name.
    Named { name: String, places: Vec<String> },
}

/// What to add to the ids of `new` so that they go on from `old`: after a
/// break less of the start may be read, and all would seem to be new.
fn shift(old: &[Arc<Item>], new: &[Arc<Item>]) -> u64 {
    let Some(last) = old.last() else { return 0 };
    let same = |o: usize, n: usize| old[o].body == new[n].body;
    for o in (0..old.len()).rev().take(40) {
        for n in (0..new.len()).rev() {
            if same(o, n) && (o == 0 || n == 0 || same(o - 1, n - 1)) {
                return old[o].id.wrapping_sub(new[n].id);
            }
        }
    }
    // Another conversation: none of its items is one of the old.
    last.id
}

pub(super) fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// The end of what a command printed.
pub(super) fn tail(text: &str) -> &str {
    let mut at = text.len().saturating_sub(OUTPUT);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> Body {
        Body::User { text: text.into(), images: Vec::new(), queued: false }
    }

    #[test]
    fn the_time_of_a_record() {
        assert_eq!(utc("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(utc("2024-02-29T12:00:01.250Z"), Some(1_709_208_001_250));
        assert_eq!(utc("yesterday"), None);
    }

    /// Runs the script here, as the computer would.
    fn settled(page: &mut Page) -> Vec<Place> {
        let open: Vec<(String, Vec<String>)> = page
            .found
            .iter()
            .filter_map(|f| match f {
                Found::Named { name, places } => Some((name.clone(), places.clone())),
                Found::Sure(_) => None,
            })
            .collect();
        let open: Vec<(&str, &[String])> = open.iter().map(|(n, p)| (&n[..], &p[..])).collect();
        let out = std::process::Command::new("/bin/sh").args(["-c", &which(&open)]).output().unwrap();
        page.known.extend(answers(&String::from_utf8(out.stdout).unwrap(), &open).unwrap());
        page.show();
        page.talk.artifacts.iter().map(|a| a.place.clone()).collect()
    }

    #[test]
    fn a_file_is_found_from_the_folders_the_agent_was_in() {
        let top = std::env::temp_dir().join(format!("comet-named-{}", std::process::id()));
        let at = |name: &str| top.join(name).to_str().unwrap().to_owned();
        std::fs::create_dir_all(top.join("design/it's")).unwrap();
        for name in ["design/it's/index.html", "design/a.md", "b.md"] {
            std::fs::write(top.join(name), "x").unwrap();
        }
        let mut page = Page::default();
        page.enter(&at(""));
        page.enter(&at("design/it's"));
        // From the first folder, from the one above, from here, from nowhere.
        page.names("`design/it's/index.html` `a.md` `b.md` `gone.html`");
        let file = |name: &str| Place::File(at(name));
        assert_eq!(settled(&mut page), [file("design/it's/index.html"), file("design/a.md"), file("b.md")]);
        // The same file under a shorter name is listed once.
        page.names("`index.html`");
        assert_eq!(settled(&mut page), [file("design/a.md"), file("b.md"), file("design/it's/index.html")]);
        // One it wrote somewhere else.
        std::fs::remove_file(top.join("b.md")).unwrap();
        page.enter("/elsewhere/x");
        page.found(Artifact::file(&at("design/a.md"), ""));
        page.been.truncate(0);
        page.names("`a.md` `b.md`");
        assert_eq!(settled(&mut page), [file("design/it's/index.html"), file("design/a.md")]);
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn what_is_read_anew_keeps_its_ids() {
        let read = |all: &[&str]| {
            let mut page = Page::default();
            all.iter().for_each(|t| {
                page.push(user(t));
            });
            page
        };
        let old = read(&["a", "ok", "b", "ok", "c"]);
        // Less of the start, and more at the end.
        let mut new = read(&["b", "ok", "c", "d"]);
        new.rebase(shift(&old.talk.items, &new.talk.items));
        let ids: Vec<_> = new.talk.items.iter().map(|i| i.id).collect();
        assert_eq!(ids, [3, 4, 5, 6]);
        // The parts of the reader go on with their own.
        let own = new.push(user("e"));
        assert_eq!(new.talk.items[4].id, 7);
        assert!(new.find(own).is_some());
        let mut other = read(&["x"]);
        other.rebase(shift(&old.talk.items, &other.talk.items));
        assert_eq!(other.talk.items[0].id, 6);
    }
}
