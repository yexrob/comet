//! A small tmux that comes along, for a computer that has nothing else to
//! keep terminals open in. `tmux/build.sh` makes it.

use std::{
    fs,
    io::Result,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The program, and what the makers of its parts want said.
static TMUX: Option<(&[u8], &[u8])> = include!(concat!(env!("OUT_DIR"), "/spare.rs"));
static AT: OnceLock<PathBuf> = OnceLock::new();

/// Puts it in `folder`, if this build has it. It cannot stay inside the app:
/// what is open in it goes on while the app is replaced.
pub fn put(folder: &Path) {
    let Some((tmux, licenses)) = TMUX else { return };
    let done = write(&folder.join("tmux"), tmux, 0o755).and_then(|at| {
        write(&folder.join("tmux-licenses.txt"), licenses, 0o644)?;
        Ok(at)
    });
    match done {
        Ok(at) => drop(AT.set(at)),
        Err(error) => log::warn!("no tmux of its own: {error}"),
    }
}

/// Where it is. Whoever looks for tmux decides whether it is needed.
pub(crate) fn at() -> Option<&'static Path> {
    AT.get().map(PathBuf::as_path)
}

fn write(to: &Path, bytes: &[u8], mode: u32) -> Result<PathBuf> {
    if !fs::read(to).is_ok_and(|there| there == bytes) {
        // A new file in its place: the one that runs must not change.
        let new = to.with_extension("new");
        fs::create_dir_all(to.parent().unwrap_or(Path::new("/")))?;
        fs::write(&new, bytes)?;
        fs::set_permissions(&new, fs::Permissions::from_mode(mode))?;
        fs::rename(&new, to)?;
    }
    Ok(to.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_one_takes_its_place_and_the_old_one_runs_on() {
        let folder = std::env::temp_dir().join(format!("comet-spare-{}", std::process::id()));
        let at = write(&folder.join("tmux"), b"one", 0o755).unwrap();
        let running = fs::File::open(&at).unwrap();
        write(&at, b"another", 0o755).unwrap();
        assert_eq!(std::io::read_to_string(running).unwrap(), "one");
        assert_eq!(fs::read(&at).unwrap(), b"another");
        assert_eq!(fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing is left behind");
        fs::remove_dir_all(folder).unwrap();
    }
}
