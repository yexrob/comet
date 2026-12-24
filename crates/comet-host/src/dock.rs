//! Whether the app is one with windows, in the Dock and in ⌘Tab, or only
//! lives in the menu bar.

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Policy};

pub fn show(on: bool) {
    DispatchQueue::main().exec_async(move || {
        let Some(main) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(main);
        let policy = if on { Policy::Regular } else { Policy::Accessory };
        if app.activationPolicy() != policy {
            app.setActivationPolicy(policy);
        }
        if on {
            // Else the menu bar stays that of the app before.
            app.activate();
        }
    });
}
