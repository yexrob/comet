//! Comet's connections to a computer, with no UI and nothing of ours
//! installed there: one SSH connection carries the terminal multiplexers
//! that already run (Rex, tmux, herdr) and the screen (RFB).

pub mod artifact;
pub mod chat;
pub mod herdr;
pub mod host;
pub mod model;
pub mod pane;
pub mod probe;
mod proxy;
pub mod rex;
pub mod rfb;
pub mod serve;
pub mod show;
pub mod ssh;
pub mod tmux;

pub use model::*;

/// What went wrong, in terms a person can act on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    /// Nothing answered at the address.
    #[error("unreachable: {0}")]
    Unreachable(String),
    /// The server took none of the credentials.
    #[error("the server refused the sign-in")]
    AuthRefused,
    /// The key pasted or stored is not a usable private key.
    #[error("the private key cannot be read: {0}")]
    BadKey(String),
    /// The host key is not the one trusted before.
    #[error("the host key changed: {0}")]
    HostKeyChanged(String),
    /// The person did not accept a new host key.
    #[error("the host key was not accepted")]
    HostKeyRejected,
    /// The computer does not know this phone, or the code is not good.
    #[error("the computer does not know this phone")]
    Unpaired,
    /// The person at the computer lets nobody in for now.
    #[error("the computer lets nobody in for now")]
    Paused,
    /// The connection ended.
    #[error("the connection was lost")]
    Lost,
    /// Something the computer answered.
    #[error("{0}")]
    Remote(String),
}

impl From<russh::Error> for Fault {
    fn from(error: russh::Error) -> Self {
        match error {
            russh::Error::Disconnect
            | russh::Error::SendError
            | russh::Error::HUP
            | russh::Error::ConnectionTimeout
            | russh::Error::KeepaliveTimeout => Fault::Lost,
            other => Fault::Remote(other.to_string()),
        }
    }
}

impl From<comet_link::Fault> for Fault {
    fn from(fault: comet_link::Fault) -> Self {
        use comet_link::Fault as Link;
        match fault {
            Link::Unreachable(why) => Fault::Unreachable(why),
            Link::Refused(why) => match &why[..] {
                "paused" => Fault::Paused,
                _ => Fault::Unpaired,
            },
            Link::Lost => Fault::Lost,
            Link::Protocol(why) => Fault::Remote(why),
        }
    }
}

impl From<std::io::Error> for Fault {
    fn from(error: std::io::Error) -> Self {
        Fault::Remote(error.to_string())
    }
}

pub type Result<T, E = Fault> = std::result::Result<T, E>;
