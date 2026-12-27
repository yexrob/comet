//! What the person of this computer wants run before windows are moved for a
//! phone, and once all of them are back. A program that puts windows in order
//! can be told to wait meanwhile. It is a setting of this computer, as it is
//! about what runs here.

use std::{
    fs::{self, File},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::{Duration, Instant},
};

use super::{fit, reap};
use crate::shell::login_shell;

/// The phone does not wait longer for the first one. It is not ended then.
const MOST: Duration = Duration::from_secs(5);
/// Whoever goes from one window to the next is away for a moment only.
const RESTS: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 8000 });
/// When this program ends its windows are on their way back for so long.
const ENDS: u8 = 2;
/// In the folder of this program while the second one is still to be run.
const OWED: &str = "after.owed";
const WROTE: &str = "commands.log";

/// Two lines for the login shell. Nothing is run for an empty one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Errands {
    pub before: String,
    pub after: String,
}

/// Why one of them did not do what it should.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub after: bool,
    pub why: Fault,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// It was not done in time, and goes on.
    Slow,
    /// What it ended with, and the last it wrote.
    Ended(i32, String),
    NoStart(String),
}

struct State {
    errands: Errands,
    folder: Option<PathBuf>,
    /// Those that have windows here.
    phones: Vec<String>,
    /// The first one was run, and the second one was not since.
    begun: bool,
    /// How often one of them came or left.
    turns: u64,
    failed: Option<Failed>,
}

static STATE: Mutex<State> = Mutex::new(State {
    errands: Errands { before: String::new(), after: String::new() },
    folder: None,
    phones: Vec::new(),
    begun: false,
    turns: 0,
    failed: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl State {
    fn owes(&self, on: bool) {
        let Some(at) = self.folder.as_ref().map(|folder| folder.join(OWED)) else { return };
        let done = if on { fs::write(&at, "") } else { fs::remove_file(&at) };
        if let Err(error) = done.or_else(|error| if on { Err(error) } else { gone(error) }) {
            log::warn!("errand: {}: {error}", at.display());
        }
    }
}

fn gone(error: std::io::Error) -> std::io::Result<()> {
    if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) }
}

/// What is to be run from now on.
pub fn set(errands: Errands) {
    let mut state = state();
    state.errands = errands;
    state.failed = None;
}

/// The same when this program starts. `folder` is its own. If it was cut off
/// the last time, the second one is run now.
pub fn start(folder: &Path, errands: Errands) {
    let after = {
        let mut state = state();
        state.folder = Some(folder.to_owned());
        state.errands = errands;
        folder.join(OWED).exists().then(|| state.errands.after.clone())
    };
    if let Some(after) = after {
        log::info!("errand: the second one was still to be run");
        std::thread::spawn(move || {
            let _moves = fit::moves();
            // A phone was faster: it is run when that one leaves.
            if !state().begun {
                finish(&after);
            }
        });
    }
}

/// Why the last one failed, if it did.
pub fn failed() -> Option<Failed> {
    state().failed.clone()
}

/// To be called before a window is moved for this phone, by whoever moves
/// windows. True if something was run for that now.
pub fn begins(phone: &str) -> bool {
    let before = {
        let mut state = state();
        state.turns += 1;
        if !state.phones.iter().any(|one| one == phone) {
            state.phones.push(phone.to_owned());
        }
        if state.begun || state.errands == Errands::default() {
            return false;
        }
        state.begun = true;
        state.owes(true);
        state.errands.before.clone()
    };
    if before.trim().is_empty() {
        return false;
    }
    let why = run(&before).err();
    state().failed = why.map(|why| Failed { after: false, why });
    true
}

/// To be called when the windows of this phone are back. The second one is
/// run a little later, if no phone has windows then.
pub fn ends(phone: &str) {
    let turn = {
        let mut state = state();
        state.phones.retain(|one| one != phone);
        if !state.begun || !state.phones.is_empty() {
            return;
        }
        state.turns += 1;
        state.turns
    };
    std::thread::spawn(move || {
        sleep(RESTS);
        let _moves = fit::moves();
        let after = {
            let mut state = state();
            if !state.begun || state.turns != turn {
                return;
            }
            state.begun = false;
            state.errands.after.clone()
        };
        finish(&after);
    });
}

/// Whether this phone was heard of here.
pub fn has(phone: &str) -> bool {
    state().phones.iter().any(|one| one == phone)
}

fn finish(after: &str) {
    let why = if after.trim().is_empty() { None } else { run(after).err() };
    let mut state = state();
    state.owes(false);
    if let Some(why) = why {
        state.failed = Some(Failed { after: true, why });
    }
}

/// This program ends, and does not wait for it.
pub fn quits() {
    let after = {
        let mut state = state();
        if !std::mem::take(&mut state.begun) {
            return;
        }
        state.errands.after.clone()
    };
    if after.trim().is_empty() || shell(&after, ENDS).and_then(|mut start| start.spawn()).is_ok() {
        state().owes(false);
    }
}

fn folder() -> Option<PathBuf> {
    state().folder.clone()
}

/// It, in the shell the person has in a terminal, where their programs are
/// found.
fn shell(line: &str, wait: u8) -> std::io::Result<Command> {
    let shell = login_shell();
    let mut start = Command::new("/bin/sh");
    start.args(["-c", r#"[ "$1" = 0 ] || sleep "$1"; exec "$2" -l -c "$3""#, "sh", &wait.to_string(), &shell, line]);
    start.env("SHELL", &shell).env("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin").stdin(Stdio::null());
    // A file, no pipe: what it leaves running may go on writing.
    match folder().map(|folder| File::create(folder.join(WROTE))) {
        Some(file) => {
            let file = file?;
            start.stdout(file.try_clone()?).stderr(file);
        }
        None => _ = start.stdout(Stdio::null()).stderr(Stdio::null()),
    }
    if let Some(home) = std::env::var_os("HOME") {
        start.current_dir(home);
    }
    // Its own group: it does not end with this program.
    start.process_group(0);
    Ok(start)
}

fn run(line: &str) -> Result<(), Fault> {
    let since = Instant::now();
    let mut child: Child =
        shell(line, 0).and_then(|mut start| start.spawn()).map_err(|error| Fault::NoStart(error.to_string()))?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                log::info!("errand: done after {:?}, {status}", since.elapsed());
                return if status.success() { Ok(()) } else { Err(Fault::Ended(status.code().unwrap_or(-1), wrote())) };
            }
            Ok(None) if since.elapsed() < MOST => sleep(Duration::from_millis(15)),
            Ok(None) => {
                log::warn!("errand: not done after {MOST:?}");
                reap(child);
                return Err(Fault::Slow);
            }
            Err(error) => return Err(Fault::NoStart(error.to_string())),
        }
    }
}

/// The last line that it wrote.
fn wrote() -> String {
    let all = folder().and_then(|folder| fs::read(folder.join(WROTE)).ok()).unwrap_or_default();
    let all = String::from_utf8_lossy(&all);
    all.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: there is one state for the whole program.
    #[test]
    fn each_is_run_once_around_all_phones() {
        let folder = std::env::temp_dir().join(format!("comet-errand-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let told = folder.join("told");
        let ran = || fs::read_to_string(&told).unwrap_or_default().split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let until = |what: &[&str]| {
            let end = Instant::now() + Duration::from_secs(20);
            while ran() != what && Instant::now() < end {
                sleep(Duration::from_millis(20));
            }
            assert_eq!(ran(), what);
        };
        let says = |word: &str| format!("echo {word} >> '{}'", told.display());
        let owed = || folder.join(OWED).exists();

        // Nothing is set: nothing is run, and nothing is owed.
        start(&folder, Errands::default());
        assert!(!begins("one") && !owed());
        ends("one");

        set(Errands { before: says("before"), after: says("after") });
        assert!(begins("one"));
        assert!(!begins("two") && !begins("one"));
        assert!(owed() && has("one") && has("two"));
        ends("one");
        // On the way from one window to the next.
        ends("two");
        assert!(!begins("one"));
        sleep(3 * RESTS);
        assert_eq!(ran(), ["before"]);
        ends("one");
        until(&["before", "after"]);
        assert_eq!(failed(), None);

        // One that fails is no reason not to go on, and is told of.
        set(Errands { before: "echo one; echo no such thing; exit 3".into(), after: says("after") });
        assert!(begins("one"));
        assert_eq!(failed(), Some(Failed { after: false, why: Fault::Ended(3, "no such thing".into()) }));
        quits();
        assert!(!owed());
        until(&["before", "after", "after"]);

        // It was cut off while a phone had windows.
        assert!(begins("one") && owed());
        state().begun = false;
        start(&folder, Errands { before: String::new(), after: says("late") });
        until(&["before", "after", "after", "late"]);
        let end = Instant::now() + Duration::from_secs(5);
        while owed() && Instant::now() < end {
            sleep(Duration::from_millis(20));
        }
        assert!(!owed());
        fs::remove_dir_all(&folder).unwrap();
    }
}
