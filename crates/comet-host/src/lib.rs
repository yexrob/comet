//! What runs on the computer: it knows the paired phones, and gives them a
//! shell and the screen.

pub mod keeper;
pub mod shell;
pub mod spare;

#[cfg(target_os = "macos")]
pub mod desk;
#[cfg(target_os = "macos")]
pub mod dock;

/// How many files may be open at once. Each command of a phone takes three,
/// and an app of macOS begins with room for 256.
const FILES: libc::rlim_t = 10240;

/// Makes room for many commands at once. To be called as the app begins.
pub fn widen() {
    let mut room = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both calls only read or fill the struct they are given.
    let done = unsafe {
        libc::getrlimit(libc::RLIMIT_NOFILE, &mut room) == 0
            && (room.rlim_cur >= FILES || {
                room.rlim_cur = FILES.min(room.rlim_max);
                libc::setrlimit(libc::RLIMIT_NOFILE, &room) == 0
            })
    };
    if !done {
        log::warn!("no room for more open files: {}", std::io::Error::last_os_error());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn many_files_may_be_open() {
        super::widen();
        let files: Vec<_> = (0..1000).map(|_| std::fs::File::open("/dev/null")).collect();
        assert!(files.iter().all(Result::is_ok));
    }
}
