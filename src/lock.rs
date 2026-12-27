//! Opens the app for its owner only, when they chose so.

use nsh_core::{platform::Lifecycle, prelude::*};
use tokio::sync::oneshot;

use crate::{prefs, ui::*};

/// Whether the app is closed until its owner is seen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Shut(bool);

/// Face ID, or the passcode where it does not know the face.
fn owner() -> oneshot::Receiver<bool> {
    let (tell, told) = oneshot::channel();
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        use objc2_foundation::NSString;
        use objc2_local_authentication::{LAContext, LAPolicy};

        use crate::words::t;
        let tell = std::sync::Mutex::new(Some(tell));
        let done = block2::RcBlock::new(move |ok: objc2::runtime::Bool, _: *mut objc2_foundation::NSError| {
            if let Some(tell) = tell.lock().unwrap().take() {
                let _ = tell.send(ok.as_bool());
            }
        });
        let reason = untracked(|| t!(if cfg!(target_os = "macos") { "lock.reason.mac" } else { "common.open_comet" }));
        // SAFETY: the block may be called on any thread, and holds only what
        // may go there.
        unsafe {
            LAContext::new().evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthentication,
                &NSString::from_str(&reason),
                &done,
            );
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    drop(tell);
    told
}

fn ask() {
    let told = owner();
    crate::store::owned(async move {
        if told.await == Ok(true) {
            global::<Shut>().set(Shut(false));
        }
    });
}

/// Turns the lock on or off: only its owner may.
pub fn toggle() {
    let told = owner();
    crate::store::owned(async move {
        if told.await == Ok(true) {
            prefs::change(|p| p.locked = !p.locked);
        }
    });
}

/// Closes it at the start and whenever it was away.
pub fn start() {
    if prefs::now().locked {
        global::<Shut>().set(Shut(true));
        ask();
    }
}

pub fn cover() -> impl IntoElement {
    effect(|| {
        if lifecycle() == Lifecycle::Background && prefs::with_now(|p| p.locked) {
            global::<Shut>().set(Shut(true));
        }
    });
    let back = stored(false);
    effect(move || {
        // Only once it is in front again, and not after its own question,
        // which takes the focus too.
        let now = lifecycle();
        if now == Lifecycle::Background {
            back.with(|b| *b = true);
        } else if now == Lifecycle::Active && back.with(|b| std::mem::take(b)) && global::<Shut>().get_untracked().0 {
            ask();
        }
    });
    when(
        || global::<Shut>().get().0,
        || {
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .gap(px(18.0))
                .bg(GROUND)
                .child(icon(LOCK, 34.0, INK3))
                .child(main_button("lock.unlock", || true, ask).px(px(34.0)))
        },
    )
}
