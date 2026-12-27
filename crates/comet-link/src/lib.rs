//! What Comet on a phone and Comet on a computer say to each other.
//!
//! Each end has a key of its own and knows the other by it: the phone reads
//! the computer's from a code on its screen, the computer keeps the phone's
//! when that code's secret comes back. One QUIC connection carries all of it,
//! so a phone that changes networks keeps its terminals: SSH in streams, the
//! picture of the screen in datagrams.

pub mod identity;
pub mod invite;
pub mod link;
mod pipe;
mod rate;
pub mod screen;
pub mod shards;
pub mod wire;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    #[error("the computer cannot be reached: {0}")]
    Unreachable(String),
    /// It answered, and does not know this phone (any more).
    #[error("not paired: {0}")]
    Refused(String),
    #[error("the connection was lost")]
    Lost,
    #[error("unexpected answer: {0}")]
    Protocol(String),
}

pub type Result<T> = std::result::Result<T, Fault>;
