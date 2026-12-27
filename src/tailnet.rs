//! A trial: the phone is on the person's tailnet by itself, without
//! Tailscale's app, to find its computers when it is far from them.

use std::{net::IpAddr, time::Duration};

use comet_tailnet::State;
use nsh_core::{platform::Lifecycle, prelude::*};

use crate::{prefs, store};

pub const BUILT: bool = comet_tailnet::BUILT;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub state: State,
    /// To the first computer on the tailnet.
    pub way: String,
    /// Bytes of memory, and hundredths of one processor core.
    pub takes: Option<(u64, u32)>,
}

fn folder() -> Option<std::path::PathBuf> {
    nsh_core::data_dir().map(|dir| dir.join("tailnet"))
}

fn far() -> Option<IpAddr> {
    let on = |a: &IpAddr| matches!(a, IpAddr::V4(a) if a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64);
    store::ids().iter().find_map(|id| store::live_now(id)?.computer.peer?.addresses.into_iter().find(on))
}

/// Follows the switch in the settings, for as long as the app runs.
pub fn follow() {
    if !BUILT {
        return;
    }
    comet_link::link::set_detour(comet_tailnet::road);
    let on = computed(|| prefs::with(|p| p.tailnet));
    effect(move || {
        let (on, dir) = (on.get(), folder());
        spawn(async move {
            store::aside(move || match (on, dir) {
                (true, Some(dir)) => {
                    if !comet_tailnet::start(&dir, "comet-iphone") {
                        log::error!("the embedded Tailscale did not start");
                    }
                }
                _ => comet_tailnet::stop(),
            })
            .await;
            if !on {
                global::<Shown>().set(Shown::default());
            }
        });
    });
    // The system stops an app in the background, with its sockets.
    let active = computed(|| lifecycle() == Lifecycle::Active);
    effect(move || {
        if active.get() && on.get_untracked() {
            spawn(async { store::aside(comet_tailnet::wake).await.unwrap_or_default() });
        }
    });
    spawn(async move {
        let mut before = None::<f64>;
        let mut was_on = false;
        const EVERY: Duration = Duration::from_secs(2);
        loop {
            timer(EVERY).await;
            if !on.get_untracked() || !active.get_untracked() {
                before = None;
                continue;
            }
            let to = far();
            let asked = move || (comet_tailnet::state(), to.map(comet_tailnet::way).unwrap_or_default(), comet_tailnet::takes());
            let Some((state, way, takes)) = store::aside(asked).await else { continue };
            let takes = takes.map(|(memory, time)| {
                let share = before.replace(time).map_or(0.0, |b| (time - b) / EVERY.as_secs_f64() * 100.0);
                (memory, share.round() as u32)
            });
            if state.is_on() && !was_on {
                store::look_again();
            }
            was_on = state.is_on();
            global::<Shown>().set(Shown { state, way, takes });
        }
    });
}
