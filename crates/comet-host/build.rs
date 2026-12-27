//! Takes the tmux in that `tmux/build.sh` made, if it did.

use std::{env, fs, path::Path};

fn main() {
    // The folder: a file that is not there would count as changed each time.
    println!("cargo:rerun-if-changed=tmux");
    let folder = Path::new(&env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("tmux");
    let fits = env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" && env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64";
    let (tmux, licenses) = (folder.join("tmux"), folder.join("LICENSES"));
    let says = if fits && tmux.exists() && licenses.exists() {
        format!("Some((include_bytes!({tmux:?}), include_bytes!({licenses:?})))")
    } else {
        "None".to_owned()
    };
    fs::write(Path::new(&env::var_os("OUT_DIR").unwrap()).join("spare.rs"), says).unwrap();
}
