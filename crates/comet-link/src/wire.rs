//! The words of the protocol.

use std::net::IpAddr;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::{Fault, Result};

/// A stream begins with what it is for.
pub(crate) const HELLO: u8 = b'H';
pub(crate) const SHELL: u8 = b'S';
pub(crate) const DESK: u8 = b'D';

/// Told in the greeting. An end that needs more of the other says so.
pub const VERSION: u32 = 1;

/// Where a computer is and the key it has to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    pub key: String,
    pub addresses: Vec<IpAddr>,
    /// Its name on the home network, for when its address changed.
    #[serde(default)]
    pub host: Option<String>,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    /// What the phone calls itself.
    pub device: String,
    /// From the code, when it pairs.
    pub secret: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub version: u32,
    pub name: String,
    pub user: String,
    /// Where it can be reached now.
    pub addresses: Vec<IpAddr>,
    #[serde(default)]
    pub host: Option<String>,
    /// Why not, when it is not welcome.
    pub refused: Option<String>,
}

/// How the phone wants the screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeskAsk {
    /// The most pixels it can use of the longer side.
    pub longest: u32,
    pub fps: u32,
    /// Which display, of those in [`DeskSays::Screen`]; the main one without.
    pub display: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub id: u32,
    pub name: String,
}

/// From the computer, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeskSays {
    /// The size of the picture in pixels, and of the display in the points
    /// that the pointer moves in.
    Screen { width: u32, height: u32, wide: f64, high: f64, display: u32, displays: Vec<Display> },
    /// The pointer's look: straight RGBA, `size` in points.
    Cursor { width: u32, height: u32, size: (f64, f64), hot: (f64, f64), #[serde(with = "base")] pixels: Vec<u8> },
    /// Where the pointer is, when the computer moved it.
    Pointer { x: f64, y: f64 },
    Clipboard(String),
    /// It cannot be shown, for a reason a person can do something about.
    Stopped(Why),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// macOS was not told to let Comet record the screen.
    MayNotSee,
    Paused,
    NoDisplay,
    Failed,
    /// Somebody at the computer ended it.
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// From the phone, in order. Points of the display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeskDoes {
    Press { x: f64, y: f64, button: Button, down: bool, clicks: u32 },
    Scroll { x: f64, y: f64, dx: f64, dy: f64 },
    /// An X11 keysym, as the phone's keyboard has them.
    Key { keysym: u32, down: bool },
    /// Typed or dictated, whatever the keyboard layout is.
    Text(String),
    Clipboard(String),
    Show { display: u32 },
}

/// One message: its length, then JSON. They are few and small.
pub(crate) async fn put(to: &mut (impl AsyncWrite + Unpin), what: &impl Serialize) -> Result<()> {
    let body = serde_json::to_vec(what).map_err(|e| Fault::Protocol(e.to_string()))?;
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend(body);
    to.write_all(&out).await.map_err(|_| Fault::Lost)
}

const MOST: u32 = 8 << 20;

pub(crate) async fn take<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    take_most(from, MOST).await
}

pub(crate) async fn take_most<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin), most: u32) -> Result<T> {
    let size = from.read_u32().await.map_err(|_| Fault::Lost)?;
    if size > most {
        return Err(Fault::Protocol("a message is too long".into()));
    }
    let mut body = vec![0; size as usize];
    from.read_exact(&mut body).await.map_err(|_| Fault::Lost)?;
    serde_json::from_slice(&body).map_err(|e| Fault::Protocol(e.to_string()))
}

mod base {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        STANDARD.decode(String::deserialize(from)?).map_err(D::Error::custom)
    }
}
