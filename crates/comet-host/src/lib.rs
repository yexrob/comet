//! What runs on the computer: it knows the paired phones, and gives them a
//! shell and the screen.

pub mod keeper;
pub mod shell;

#[cfg(target_os = "macos")]
pub mod desk;
#[cfg(target_os = "macos")]
pub mod dock;
