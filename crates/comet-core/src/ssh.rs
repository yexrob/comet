//! The SSH connection everything travels in.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use russh::{
    client::{self, AuthResult, Handle, Msg},
    keys::{
        HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate,
        decode_secret_key,
        ssh_key::{LineEnding, private::Ed25519Keypair},
    },
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::{mpsc, oneshot},
    time::timeout,
};

use crate::{Fault, Result};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How to sign in.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    Password(String),
    /// A private key in OpenSSH format.
    Key(String),
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Auth::Password(_) => "Password(..)",
            Auth::Key(_) => "Key(..)",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub address: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// The fingerprint trusted before; `None` asks.
    pub trusted: Option<String>,
}

/// A host key nobody has vouched for yet.
#[derive(Debug)]
pub struct UnknownKey {
    pub algorithm: String,
    /// `SHA256:…`, as `ssh-keygen -l` prints it.
    pub fingerprint: String,
    pub accept: oneshot::Sender<bool>,
}

struct Verifier {
    /// Whoever is at the other end has proved it already.
    vouched: bool,
    trusted: Option<String>,
    ask: mpsc::UnboundedSender<UnknownKey>,
    /// Why the key was turned down: russh only reports that it was.
    fault: Arc<Mutex<Option<Fault>>>,
}

impl client::Handler for Verifier {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        if self.vouched {
            return Ok(true);
        }
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        match &self.trusted {
            Some(trusted) if *trusted == fingerprint => Ok(true),
            Some(_) => {
                *self.fault.lock().unwrap() = Some(Fault::HostKeyChanged(fingerprint));
                Ok(false)
            }
            None => {
                let (accept, answer) = oneshot::channel();
                let _ = self.ask.send(UnknownKey {
                    algorithm: key.algorithm().to_string(),
                    fingerprint,
                    accept,
                });
                let accepted = answer.await.unwrap_or(false);
                if !accepted {
                    *self.fault.lock().unwrap() = Some(Fault::HostKeyRejected);
                }
                Ok(accepted)
            }
        }
    }
}

/// A byte stream inside the connection.
pub trait Pipe: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Pipe for T {}
pub type BoxPipe = Box<dyn Pipe>;

/// A signed-in connection. Cheap to clone; it closes with the last clone.
#[derive(Clone)]
pub struct Ssh {
    handle: Arc<Handle<Verifier>>,
    /// This end's address, as the kernel chose it.
    pub local: std::net::IpAddr,
    pub peer: std::net::IpAddr,
}

impl Ssh {
    pub async fn connect(target: &Target, ask: mpsc::UnboundedSender<UnknownKey>) -> Result<Self> {
        let config = client::Config {
            keepalive_interval: Some(Duration::from_secs(10)),
            keepalive_max: 2,
            ..config()
        };
        let key = match &target.auth {
            Auth::Key(text) => Some(Arc::new(
                decode_secret_key(&whole_key(text), None).map_err(|e| Fault::BadKey(e.to_string()))?,
            )),
            Auth::Password(_) => None,
        };
        let stream = timeout(
            CONNECT_TIMEOUT,
            TcpStream::connect((target.address.as_str(), target.port)),
        )
        .await
        .map_err(|_| Fault::Unreachable("timed out".into()))?
        .map_err(|e| Fault::Unreachable(e.to_string()))?;
        let _ = stream.set_nodelay(true);
        let local = stream.local_addr()?.ip();
        let peer = stream.peer_addr()?.ip();

        let fault = Arc::new(Mutex::new(None));
        let verifier = Verifier {
            vouched: false,
            trusted: target.trusted.clone(),
            ask,
            fault: fault.clone(),
        };
        // No timeout here: a person may be comparing fingerprints.
        let mut handle = client::connect_stream(Arc::new(config), stream, verifier)
            .await
            .map_err(|e| fault.lock().unwrap().take().unwrap_or_else(|| e.into()))?;

        let user = target.user.as_str();
        let signed_in = match (&target.auth, key) {
            (_, Some(key)) => {
                let hash = handle.best_supported_rsa_hash().await?.flatten();
                let key = PrivateKeyWithHashAlg::new(key, hash);
                handle.authenticate_publickey(user, key).await?.success()
            }
            (Auth::Password(password), None) => {
                match handle.authenticate_password(user, password).await? {
                    AuthResult::Success => true,
                    // macOS offers passwords as keyboard-interactive only on
                    // some configurations.
                    AuthResult::Failure { .. } => {
                        keyboard_interactive(&mut handle, user, password).await?
                    }
                }
            }
            (Auth::Key(_), None) => unreachable!("a key was decoded above"),
        };
        if !signed_in {
            return Err(Fault::AuthRefused);
        }
        Ok(Self {
            handle: Arc::new(handle),
            local,
            peer,
        })
    }

    /// Speaks in the connection to a paired computer, which has shown its key
    /// and seen the phone's.
    pub async fn over(link: &comet_link::link::Link) -> Result<Self> {
        let pipe = async { Ok(link.shell().await?) };
        Self::inside(pipe, link.remote().ip().to_canonical()).await
    }

    /// Speaks in a pipe that is known to lead to the right place.
    pub async fn inside<P: Pipe + 'static>(pipe: impl Future<Output = Result<P>>, peer: std::net::IpAddr) -> Result<Self> {
        let (ask, _) = mpsc::unbounded_channel();
        let verifier = Verifier { vouched: true, trusted: None, ask, fault: Arc::default() };
        let start = async {
            let pipe = pipe.await?;
            let mut handle = client::connect_stream(Arc::new(config()), pipe, verifier).await?;
            if !handle.authenticate_none("comet").await?.success() {
                return Err(Fault::AuthRefused);
            }
            Ok(handle)
        };
        let handle = timeout(CONNECT_TIMEOUT, start).await.map_err(|_| Fault::Lost)??;
        Ok(Self { handle: Arc::new(handle), local: peer, peer })
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// A round trip to the computer.
    pub async fn ping(&self) -> Result<Duration> {
        let start = Instant::now();
        timeout(Duration::from_secs(8), self.handle.send_ping())
            .await
            .map_err(|_| Fault::Lost)??;
        Ok(start.elapsed())
    }

    pub async fn close(&self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }

    /// Runs `script` with `/bin/sh`, whatever the login shell is: the script
    /// goes in on standard input, so it needs no quoting.
    pub async fn script(&self, script: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.script_bytes(script).await?).into_owned())
    }

    /// As [`script`](Self::script), for output that is not text.
    pub async fn script_bytes(&self, script: &str) -> Result<Vec<u8>> {
        let mut pipe = self.sh().await?;
        pipe.write_all(script.as_bytes()).await?;
        pipe.shutdown().await?;
        let mut out = Vec::new();
        timeout(Duration::from_secs(20), pipe.read_to_end(&mut out))
            .await
            .map_err(|_| Fault::Remote("the computer took too long to answer".into()))??;
        Ok(out)
    }

    /// Starts `command` (words for `/bin/sh`) and hands over its standard
    /// input and output.
    pub async fn spawn(&self, command: &str) -> Result<BoxPipe> {
        const READY: &[u8] = b"comet-ready\n";
        let mut pipe = self.sh().await?;
        pipe.write_all(format!("echo comet-ready; exec {command}\n").as_bytes())
            .await?;
        // Some shells read their input in blocks. Nothing may be sent for the
        // program before the shell has read its line, and this says it has.
        // A login shell may print before it.
        let mut seen = 0;
        let wait = async {
            while seen < READY.len() {
                let byte = pipe.read_u8().await?;
                seen = if byte == READY[seen] {
                    seen + 1
                } else {
                    usize::from(byte == READY[0])
                };
            }
            Ok::<_, std::io::Error>(())
        };
        timeout(Duration::from_secs(10), wait)
            .await
            .map_err(|_| Fault::Remote("the login shell did not answer".into()))??;
        Ok(pipe)
    }

    async fn sh(&self) -> Result<BoxPipe> {
        // A server allows so many at once, ten most often. The short ones
        // end soon.
        let mut tries = 0;
        let channel = loop {
            match self.handle.channel_open_session().await {
                Err(russh::Error::ChannelOpenFailure(_)) if tries < 8 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                opened => break opened?,
            }
        };
        channel.exec(false, "exec /bin/sh").await?;
        Ok(stream(channel))
    }

    /// Connects to a Unix socket on the computer.
    pub async fn unix(&self, path: &str) -> Result<BoxPipe> {
        Ok(stream(
            self.handle.channel_open_direct_streamlocal(path).await?,
        ))
    }

    /// Connects to a port of the computer's own.
    pub async fn tcp(&self, port: u16) -> Result<BoxPipe> {
        self.tcp_at("127.0.0.1", port).await
    }

    pub async fn tcp_at(&self, address: &str, port: u16) -> Result<BoxPipe> {
        let channel = self
            .handle
            .channel_open_direct_tcpip(address, u32::from(port), "127.0.0.1", 0)
            .await?;
        Ok(stream(channel))
    }
}

fn config() -> client::Config {
    client::Config {
        // A screenful of video should not wait for a window update on a link
        // with a long round trip.
        window_size: 8 << 20,
        maximum_packet_size: 65535,
        nodelay: true,
        ..Default::default()
    }
}

fn stream(channel: russh::Channel<Msg>) -> BoxPipe {
    Box::new(channel.into_stream())
}

async fn keyboard_interactive(
    handle: &mut Handle<Verifier>,
    user: &str,
    password: &str,
) -> Result<bool> {
    use client::KeyboardInteractiveAuthResponse as Response;
    let mut response = handle
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await?;
    // A server that keeps asking is refusing.
    for _ in 0..4 {
        match response {
            Response::Success => return Ok(true),
            Response::Failure { .. } => return Ok(false),
            Response::InfoRequest { prompts, .. } => {
                let answers = prompts.iter().map(|_| password.to_owned()).collect();
                response = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await?;
            }
        }
    }
    Ok(false)
}

/// A new key pair for this phone.
pub struct KeyPair {
    /// OpenSSH private key text: for the keychain only.
    pub private: String,
    /// The line for `authorized_keys`.
    pub public: String,
}

/// A key as its file holds it. An input of one line drops the line ends of
/// what is pasted there, or makes them spaces.
fn whole_key(text: &str) -> String {
    let parts: Vec<&str> = text.split("-----").collect();
    let [_, begin, body, end, _] = parts[..] else {
        return text.to_owned();
    };
    // Old formats have headers, which need their lines.
    if body.contains(':') {
        return text.to_owned();
    }
    let body: Vec<char> = body.chars().filter(|c| !c.is_whitespace()).collect();
    let lines: Vec<String> = body.chunks(70).map(|line| line.iter().collect()).collect();
    format!("-----{begin}-----\n{}\n-----{end}-----\n", lines.join("\n"))
}

pub fn generate_key(comment: &str) -> Result<KeyPair> {
    let bad = |e: russh::keys::ssh_key::Error| Fault::BadKey(e.to_string());
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).map_err(|e| Fault::BadKey(e.to_string()))?;
    let mut key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    key.set_comment(comment);
    Ok(KeyPair {
        private: key.to_openssh(LineEnding::LF).map_err(bad)?.to_string(),
        public: key.public_key().to_openssh().map_err(bad)?,
    })
}

/// The line of a private key that goes into `authorized_keys`.
pub fn public_key(private: &str) -> Option<String> {
    decode_secret_key(&whole_key(private), None).ok()?.public_key().to_openssh().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_made_key_can_be_read_back() {
        let made = generate_key("Comet").unwrap();
        assert_eq!(public_key(&made.private).as_ref(), Some(&made.public));
        assert!(made.public.starts_with("ssh-ed25519 ") && made.public.ends_with(" Comet"));
        let read = decode_secret_key(&made.private, None).unwrap();
        assert_eq!(read.public_key().to_openssh().unwrap(), made.public);
    }

    #[test]
    fn a_key_pasted_into_one_line_is_read() {
        let made = generate_key("Comet").unwrap();
        for between in ["", " "] {
            let pasted = whole_key(&made.private.replace('\n', between));
            assert_eq!(pasted, made.private);
        }
    }
}
