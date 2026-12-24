//! What the code on the computer's screen says. It is a link, so the phone's
//! own camera opens Comet with it.

use std::net::IpAddr;

use crate::wire::Peer;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub peer: Peer,
    /// What the computer calls itself.
    pub name: String,
    /// Good once, for a few minutes.
    pub secret: String,
}

const START: &str = "comet://pair?";

impl Invite {
    pub fn to_link(&self) -> String {
        let addresses: Vec<String> = self.peer.addresses.iter().map(|a| a.to_string()).collect();
        let host = self.peer.host.as_ref().map_or(String::new(), |h| format!("&h={}", encode(h)));
        format!(
            "{START}k={}&s={}&p={}&a={}{host}&n={}",
            self.peer.key,
            self.secret,
            self.peer.port,
            addresses.join(","),
            encode(&self.name)
        )
    }

    pub fn from_link(link: &str) -> Option<Self> {
        let mut invite = Self {
            peer: Peer { key: String::new(), addresses: Vec::new(), host: None, port: 0 },
            name: String::new(),
            secret: String::new(),
        };
        let word = |value: &str| {
            let fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
            (value.len() <= 64 && value.bytes().all(fine)).then(|| value.to_owned())
        };
        for part in link.trim().strip_prefix(START)?.split('&') {
            let (key, value) = part.split_once('=')?;
            match key {
                "k" => invite.peer.key = word(value)?,
                "s" => invite.secret = word(value)?,
                "p" => invite.peer.port = value.parse().ok()?,
                "a" => {
                    invite.peer.addresses =
                        value.split(',').filter_map(|a| a.parse::<IpAddr>().ok()).take(16).collect();
                }
                "h" => {
                    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
                    invite.peer.host = decode(value).filter(|h| h.len() < 254 && h.chars().all(plain));
                }
                "n" => invite.name = decode(value)?.chars().filter(|c| !c.is_control()).take(80).collect(),
                // A newer computer may say more.
                _ => {}
            }
        }
        let whole = invite.peer.key.len() == 43
            && invite.secret.len() >= 16
            && invite.peer.port != 0
            && !invite.peer.addresses.is_empty();
        whole.then_some(invite)
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let hex = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_says_all_of_it() {
        let invite = Invite {
            peer: Peer {
                key: crate::identity::Identity::new().name(),
                addresses: vec!["192.0.2.7".parse().unwrap(), "fd7a::1".parse().unwrap()],
                host: Some("study.local".into()),
                port: 7443,
            },
            name: "书房的 Mac & co".into(),
            secret: crate::identity::secret(),
        };
        let link = invite.to_link();
        assert_eq!(Invite::from_link(&link), Some(invite.clone()));
        assert_eq!(Invite::from_link(&format!("{link}&z=1")), Some(invite));
        for bad in ["", "https://a.b/", "comet://pair?", &link.replace("p=7443", "p=0"), &link.replace("&s=", "&t=")] {
            assert_eq!(Invite::from_link(bad), None, "{bad}");
        }
    }
}
