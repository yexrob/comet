//! The phone as a device of a tailnet of its own, without Tailscale's app and
//! without a VPN. Calls may take some seconds: not for the main thread.

use std::{net::IpAddr, path::Path};

use serde::Deserialize;

/// Whether this app has it.
pub const BUILT: bool = cfg!(embedded);

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct State {
    /// Tailscale's word for it: NeedsLogin, Starting, Running and so on.
    pub state: String,
    /// Where to log in, if it has to.
    pub login: String,
    /// The phone's address there.
    pub address: String,
}

impl State {
    pub fn is_on(&self) -> bool {
        self.state == "Running" && !self.address.is_empty()
    }
}

#[cfg(embedded)]
mod library {
    use std::ffi::{CStr, CString, c_char, c_int};

    unsafe extern "C" {
        pub fn comet_net_start(dir: *const c_char, name: *const c_char) -> c_int;
        pub fn comet_net_stop();
        pub fn comet_net_wake();
        pub fn comet_net_state() -> *mut c_char;
        pub fn comet_net_road(to: *const c_char, port: u16) -> u16;
        pub fn comet_net_way(to: *const c_char) -> *mut c_char;
        fn comet_net_free(words: *mut c_char);
    }

    pub fn put(words: &str) -> CString {
        CString::new(words).unwrap_or_default()
    }

    /// # Safety
    /// `words` is a string the library just returned.
    pub unsafe fn take(words: *mut c_char) -> String {
        // SAFETY: it ends with a zero, and is freed once, after it was read.
        unsafe {
            let own = CStr::from_ptr(words).to_string_lossy().into_owned();
            comet_net_free(words);
            own
        }
    }
}

#[cfg(embedded)]
mod calls {
    use super::{library::*, *};

    /// `dir` keeps the phone's key there. Does not wait until it is on.
    pub fn start(dir: &Path, name: &str) -> bool {
        // SAFETY: both strings live through the call, which copies them.
        std::fs::create_dir_all(dir).is_ok() && unsafe { comet_net_start(put(&dir.to_string_lossy()).as_ptr(), put(name).as_ptr()) == 0 }
    }

    pub fn stop() {
        // SAFETY: may be called at any time.
        unsafe { comet_net_stop() }
    }

    /// After the phone slept.
    pub fn wake() {
        // SAFETY: may be called at any time.
        unsafe { comet_net_wake() }
    }

    pub fn state() -> State {
        // SAFETY: the string is taken once.
        serde_json::from_str(&unsafe { take(comet_net_state()) }).unwrap_or_default()
    }

    /// The port of this phone that reaches a computer there.
    pub fn road(to: IpAddr, port: u16) -> Option<u16> {
        // SAFETY: the string lives through the call.
        Some(unsafe { comet_net_road(put(&to.to_string()).as_ptr(), port) }).filter(|p| *p != 0)
    }

    /// `direct`, `relay`, or nothing while that is not known.
    pub fn way(to: IpAddr) -> String {
        // SAFETY: as above, and the answer is taken once.
        unsafe { take(comet_net_way(put(&to.to_string()).as_ptr())) }
    }
}

#[cfg(not(embedded))]
mod calls {
    use super::*;

    pub fn start(_: &Path, _: &str) -> bool {
        false
    }
    pub fn stop() {}
    pub fn wake() {}
    pub fn state() -> State {
        State::default()
    }
    pub fn road(_: IpAddr, _: u16) -> Option<u16> {
        None
    }
    pub fn way(_: IpAddr) -> String {
        String::new()
    }
}

pub use calls::*;

/// What this app takes: bytes of memory as the system counts them against it,
/// and seconds of processor time so far.
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub fn takes() -> Option<(u64, f64)> {
    /// `TASK_VM_INFO`, whose first part ends with what is counted.
    const KIND: u32 = 22;
    const COUNTED: usize = 18;
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, kind: u32, out: *mut u32, words: *mut u32) -> i32;
    }
    let mut said = [0u64; COUNTED + 1];
    let mut words = said.len() as u32 * 2;
    // SAFETY: `rusage` is plain numbers, for which zeros are valid.
    let mut used: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: the calls write no more than the room they are told of.
    let ok = unsafe { task_info(mach_task_self_, KIND, said.as_mut_ptr().cast(), &mut words) == 0 && libc::getrusage(libc::RUSAGE_SELF, &mut used) == 0 };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + f64::from(t.tv_usec) / 1e6;
    ok.then(|| (said[COUNTED], seconds(used.ru_utime) + seconds(used.ru_stime)))
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(target_os = "macos")]
    fn an_app_takes_something() {
        let (memory, time) = super::takes().unwrap();
        assert!(memory > 1 << 20 && time > 0.0 && time < 60.0, "{memory} {time}");
    }
}
