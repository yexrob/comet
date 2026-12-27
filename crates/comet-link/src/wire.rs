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
///
/// From 2 on a datagram says which showing it is of, the computer gives a
/// sign of life while it shows its screen, and a phone dates what it does and
/// is told what became of it. From 3 on a phone can look at one window, and
/// sees what there is to choose from.
pub const VERSION: u32 = 3;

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

impl Peer {
    /// What is known of it once it greeted. Where it was before is kept, after
    /// where it is now: its way for when the phone is far from home may just
    /// have been off, and it may go back to another network.
    pub fn met(&self, welcome: &Welcome) -> Self {
        let mut addresses = welcome.addresses.clone();
        let before = self.addresses.iter().filter(|a| !welcome.addresses.contains(a));
        addresses.extend(before.take(8));
        addresses.truncate(16);
        Self { addresses, host: welcome.host.clone().or_else(|| self.host.clone()), ..self.clone() }
    }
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
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeskAsk {
    /// The most pixels it can use of the longer side.
    pub longest: u32,
    pub fps: u32,
    /// Which display, of those in [`DeskSays::Screen`]; the main one without.
    pub display: Option<u32>,
    /// What the way carried the last time, in bits per second. This and the
    /// next one are filled in by [`crate::screen::Viewer`].
    #[serde(default)]
    pub start: Option<u32>,
    /// One connection has many showings, one after the other. What is still
    /// on its way when one ends must not count for the next.
    #[serde(default)]
    pub showing: u16,
    /// A computer from before 3 shows the whole display, whatever it says.
    #[serde(default)]
    pub look: Look,
}

/// What the phone looks at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Look {
    /// A display as it is, with all that is on it.
    #[default]
    Whole,
    /// Nothing yet, only what there is to choose from.
    Choose,
    /// One window and what sticks out of it. With `room` it is given that
    /// shape for as long as it is looked at, or the closest it takes: points.
    Window { id: u32, room: Option<(f64, f64)> },
    /// A display of its own in the shape of the phone, in points. The lowest
    /// `under` of them are behind what the phone draws there. `split` is
    /// always false: a computer of before does not read this without it.
    Phone { size: (f64, f64), under: f64, split: bool },
}

/// A rectangle in points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub wide: f64,
    pub high: f64,
}

/// A window that is open at the computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: u32,
    /// Which application it is of: [`App::id`].
    pub app: String,
    /// The name of that.
    pub name: String,
    pub title: String,
    /// Where it is on the desktop, of which every [`Display`] is a part.
    pub place: Area,
}

/// An application of the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    /// Where it lies.
    pub id: String,
    pub name: String,
    pub open: bool,
    /// Its owner keeps it in the Dock.
    pub dock: bool,
}

/// One line of a menu.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Empty for the line between two groups.
    pub title: String,
    /// What does the same on a keyboard, as the menu says it: `⇧⌘T`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keys: String,
    /// It cannot be chosen now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
    /// The menu that it opens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub id: u32,
    /// For a phone from before `built_in`; a newer one names it itself, in
    /// the language it speaks.
    pub name: String,
    #[serde(default)]
    pub built_in: bool,
    /// Its upper left corner on the desktop.
    #[serde(default)]
    pub at: (f64, f64),
}

/// From the computer, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeskSays {
    /// The size of the picture in pixels, and of what is shown in the points
    /// that the pointer moves in: of the display, or of `window` if it is only
    /// that. The computer goes on to another window by itself when that one
    /// opens it, and back when it is closed.
    Screen {
        width: u32,
        height: u32,
        wide: f64,
        high: f64,
        display: u32,
        displays: Vec<Display>,
        #[serde(default)]
        window: Option<Window>,
        /// The answer to the look with this number, or to the one that was
        /// asked for at the beginning. What the phone asked for since is
        /// still to come.
        #[serde(default)]
        n: u32,
        /// The first picture that shows it.
        #[serde(default)]
        first: u32,
    },
    /// The pointer's look: straight RGBA, `size` in points.
    Cursor { width: u32, height: u32, size: (f64, f64), hot: (f64, f64), #[serde(with = "base")] pixels: Vec<u8> },
    /// Where the pointer is, when the computer moved it.
    Pointer { x: f64, y: f64 },
    Clipboard(String),
    /// It cannot be shown, for a reason a person can do something about.
    Stopped(Why),
    /// What became of a tap.
    Did { tap: u32, how: How },
    /// What became of typed text.
    Typed { n: u32, how: How },
    /// What has the keyboard, whenever that changes.
    Field(Field),
    /// The open windows, the front one first, whenever that changes.
    Windows(Vec<Window>),
    /// Everything that can be opened, whenever that changes.
    Apps(Vec<App>),
    /// The answer to [`DeskDoes::Icon`]: PNG, or nothing if there is none.
    Icon { app: String, #[serde(with = "base")] picture: Vec<u8> },
    /// The answer to [`DeskDoes::Thumb`]: JPEG, or nothing if there is none.
    Thumb { window: Option<u32>, #[serde(with = "base")] picture: Vec<u8> },
    /// The answer to [`DeskDoes::Menus`].
    Menus { window: u32, menus: Vec<Item> },
    /// The window that was looked at was closed. There is nothing to see until
    /// the phone looks at something else.
    Gone { window: u32 },
    /// Whether the computer is locked, whenever that changes.
    Locked(bool),
    /// The windows on the display that the phone has of its own, the front
    /// one first, whenever that changes.
    Holds(Vec<u32>),
}

impl DeskSays {
    /// The version an end needs to have to know it.
    pub(crate) fn since(&self) -> u32 {
        match self {
            Self::Did { .. } | Self::Typed { .. } | Self::Field(_) => 2,
            Self::Windows(_) | Self::Apps(_) | Self::Icon { .. } | Self::Thumb { .. } => 3,
            Self::Menus { .. } | Self::Gone { .. } | Self::Locked(_) | Self::Holds(_) => 3,
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    Done,
    /// It came so late that the screen may show something else by now: it
    /// was not done.
    Late,
    /// What it was typed for has the keyboard no longer: it was not typed.
    Elsewhere,
}

/// What has the keyboard at the computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Field {
    /// The same for the same field, whichever showing it is. 0 when the
    /// computer cannot tell.
    pub id: u32,
    /// What is typed is not to be seen by anybody.
    pub secret: bool,
    /// It can be written in, as far as its program says.
    #[serde(default)]
    pub writes: bool,
    /// Where the next letter goes, if its program says: points, as for
    /// [`DeskDoes`].
    #[serde(default)]
    pub caret: Option<Area>,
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
    /// It cannot make a display for a phone.
    NoPhone,
    /// macOS says that it records, and sends no picture.
    Stuck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// From the phone, in order. Points of the display, or of the window from its
/// upper left corner: what sticks out of that has places beyond its edges.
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
    /// A press and its release at once. It is answered with
    /// [`DeskSays::Did`]. `seen` is the picture that shows: one from before
    /// [`DeskSays::Screen`] is of something else, and what was meant is not
    /// where the finger went.
    Tap {
        tap: u32,
        x: f64,
        y: f64,
        button: Button,
        clicks: u32,
        #[serde(default)]
        seen: Option<u32>,
    },
    /// All that was scrolled since the start, as the datagrams for it say:
    /// what comes after it finds the content in its place.
    Scrolled { number: u32, x: f64, y: f64, dx: f64, dy: f64 },
    /// Typed text: so many characters deleted, then these typed. It is
    /// answered with [`DeskSays::Typed`]. A phone that got no answer says it
    /// again, over another connection if need be: `run` and `n` tell that
    /// from text that is the same. A `stale` one was typed a while ago, and
    /// only counts for the field that had the keyboard then. After one that
    /// went [`How::Elsewhere`] nothing of the same run is typed: it would be
    /// the end of words whose beginning is missing.
    Type { run: u32, n: u32, field: u32, stale: bool, gone: u32, text: String },
    /// Look at something else. They are numbered from 1.
    Look { n: u32, look: Look },
    /// Open one of [`DeskSays::Apps`], or bring it to the front: what a click
    /// in the Dock does.
    Open { app: String },
    /// Asks for a small picture of a window, or of the whole display, in at
    /// most so many pixels. A phone asks for what it is about to show, a few
    /// at a time: they go the same way as everything else.
    Thumb { window: Option<u32>, wide: u32, high: u32 },
    Icon { app: String, side: u32 },
    /// Asks for the menu bar that a window has.
    Menus { window: u32 },
    /// Choose from it: the way there, and what the last line said.
    Pick { window: u32, path: Vec<u32>, title: String },
    /// Close a window, as its red button does.
    Close { window: u32 },
    Lock,
    /// While a display of the phone's own shows: has this window on it, and
    /// in front there.
    Bring { window: u32 },
    /// After [`Why::Stuck`]: start what records for macOS anew. It ends all
    /// other recordings, so only a person says this.
    Mend,
}

impl DeskDoes {
    pub(crate) fn since(&self) -> u32 {
        match self {
            Self::Tap { .. } | Self::Scrolled { .. } | Self::Type { .. } => 2,
            Self::Look { .. } | Self::Open { .. } | Self::Thumb { .. } | Self::Icon { .. } => 3,
            Self::Menus { .. } | Self::Pick { .. } | Self::Close { .. } | Self::Lock | Self::Bring { .. } | Self::Mend => 3,
            _ => 1,
        }
    }
}

/// What the phone does, with its clock when it did, in ms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Dated {
    /// How many there were with this one: a datagram says after which it is.
    pub n: u32,
    pub at: u32,
    pub does: DeskDoes,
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
    let body = body(from, most).await?;
    serde_json::from_slice(&body).map_err(|e| Fault::Protocol(e.to_string()))
}

/// Messages until the other end is done or `hear` has enough. One it does not
/// know is of a newer end, and passed over.
pub(crate) async fn take_all<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin), mut hear: impl FnMut(T) -> bool) {
    while let Ok(body) = body(from, MOST).await {
        let Ok(what) = serde_json::from_slice(&body) else {
            // Without what it says: that may be somebody's words.
            log::info!("link: passed over a message of {} bytes", body.len());
            continue;
        };
        if !hear(what) {
            return;
        }
    }
}

async fn body(from: &mut (impl AsyncRead + Unpin), most: u32) -> Result<Vec<u8>> {
    let size = from.read_u32().await.map_err(|_| Fault::Lost)?;
    if size > most {
        return Err(Fault::Protocol("a message is too long".into()));
    }
    let mut body = vec![0; size as usize];
    from.read_exact(&mut body).await.map_err(|_| Fault::Lost)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_a_newer_end_says_is_passed_over() {
        let mut sent = Vec::new();
        let field = DeskSays::Field(Field { id: 3, secret: true, ..Field::default() });
        put(&mut sent, &field).await.unwrap();
        put(&mut sent, &serde_json::json!({ "Sings": { "loud": true } })).await.unwrap();
        put(&mut sent, &serde_json::json!({ "Did": { "tap": 7, "how": "Twice" } })).await.unwrap();
        put(&mut sent, &DeskSays::Did { tap: 7, how: How::Late }).await.unwrap();
        let mut heard = Vec::new();
        take_all(&mut &sent[..], |what: DeskSays| {
            heard.push(what);
            true
        })
        .await;
        assert_eq!(heard, [field, DeskSays::Did { tap: 7, how: How::Late }]);
        // Enough is enough.
        let mut count = 0;
        take_all(&mut &sent[..], |_: DeskSays| {
            count += 1;
            false
        })
        .await;
        assert_eq!(count, 1);
    }

    #[test]
    fn an_older_phone_asks_for_less() {
        let ask: DeskAsk = serde_json::from_str(r#"{"longest":2560,"fps":60,"display":null}"#).unwrap();
        assert_eq!(ask, DeskAsk { longest: 2560, fps: 60, ..DeskAsk::default() });
        assert_eq!(ask.look, Look::Whole);
    }

    #[test]
    fn an_older_computer_says_less() {
        let says = r#"{"Screen":{"width":4,"height":2,"wide":2.0,"high":1.0,"display":1,"displays":[{"id":1,"name":"A"}]}}"#;
        let DeskSays::Screen { window, displays, .. } = serde_json::from_str(says).unwrap() else { panic!() };
        assert_eq!(window, None);
        assert_eq!(displays, [Display { id: 1, name: "A".into(), built_in: false, at: (0.0, 0.0) }]);
    }

    #[test]
    fn a_menu_says_only_what_is_special() {
        let line = Item::default();
        assert_eq!(serde_json::to_string(&line).unwrap(), r#"{"title":""}"#);
        let item = Item { title: "Open".into(), keys: "⌘O".into(), dim: true, checked: true, items: vec![line] };
        let sent = serde_json::to_string(&item).unwrap();
        assert_eq!(serde_json::from_str::<Item>(&sent).unwrap(), item);
    }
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
