//! The connection itself: who is at the other end, and what the streams are.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    os::fd::AsRawFd,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

use quinn::{
    AckFrequencyConfig, ClientConfig, Connection, Endpoint, EndpointConfig, IdleTimeout, ServerConfig, TransportConfig, VarInt,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::{
    DigitallySignedStruct, DistinguishedName, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::danger::{ClientCertVerified, ClientCertVerifier},
};
use tokio::{io::AsyncWriteExt, task::AbortHandle, time::{timeout, timeout_at}};

pub use crate::pipe::Pipe;
use crate::{
    Fault, Result,
    identity::{Identity, name_of},
    pipe::{Post, ROOM},
    rate::{Allowed, SteadyConfig},
    wire::{self, DeskAsk, Hello, Peer, VERSION, Welcome},
};

/// Nothing else is spoken on the port.
const SPEAKS: &[u8] = b"comet/1";
/// A phone that was away this long starts anew.
const AWAY: Duration = Duration::from_secs(40);
/// How long the way is, before anything is known of it. The first packets
/// are sent again after three times that when no answer comes: of the usual
/// third of a second that would be one whole second for one lost packet.
const GUESS: Duration = Duration::from_millis(120);
/// How long an address has to answer, and when it is asked anew meanwhile: the
/// one that got no answer asks less and less often, and would find out late
/// that the way is back.
const ANSWERS: Duration = Duration::from_secs(8);
const ANEW: Duration = Duration::from_secs(2);

#[expect(deprecated, reason = "the other provider needs a C toolchain for iOS")]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Takes the one key it was told of, or, at the computer, any: who that is
/// gets looked up after the greeting.
#[derive(Debug)]
struct Known {
    key: Option<String>,
    provider: Arc<CryptoProvider>,
}

impl Known {
    fn check(&self, cert: &CertificateDer<'_>) -> std::result::Result<(), rustls::Error> {
        match &self.key {
            Some(key) if name_of(cert) != *key => {
                Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure))
            }
            _ => Ok(()),
        }
    }

    fn signed(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

const OLD: &str = "only TLS 1.3 is spoken";

impl ServerCertVerifier for Known {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        self.check(cert).map(|()| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(OLD.into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.signed(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

impl ClientCertVerifier for Known {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        self.check(cert).map(|()| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(OLD.into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.signed(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

fn transport(allowed: Allowed) -> Arc<TransportConfig> {
    // An answer for every other packet of a picture takes room in the air,
    // and one that waits long for more delays the word that something single
    // got lost.
    let mut answers = AckFrequencyConfig::default();
    answers.ack_eliciting_threshold(VarInt::from_u32(8)).max_ack_delay(Some(Duration::from_millis(5)));
    let mut config = TransportConfig::default();
    config
        .initial_rtt(GUESS)
        .ack_frequency_config(Some(answers))
        .max_idle_timeout(Some(IdleTimeout::try_from(AWAY).expect("short enough")))
        .keep_alive_interval(Some(Duration::from_secs(4)))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .max_concurrent_bidi_streams(VarInt::from_u32(16))
        .stream_receive_window(VarInt::from_u32(8 << 20))
        .datagram_receive_buffer_size(Some(8 << 20))
        .datagram_send_buffer_size(ROOM)
        .congestion_controller_factory(Arc::new(SteadyConfig(allowed)));
    Arc::new(config)
}

/// The socket, to tell the system what goes over it.
#[derive(Clone, Default)]
pub(crate) struct Socket(Arc<Mutex<(Option<UdpSocket>, usize)>>);

/// For as long as a screen goes over it.
pub(crate) struct Showing(Socket);

impl Socket {
    fn is(&self, socket: &UdpSocket) {
        let mut this = self.0.lock().unwrap();
        this.0 = socket.try_clone().ok();
        Self::tell(&this);
    }

    pub(crate) fn shows(&self) -> Showing {
        let mut this = self.0.lock().unwrap();
        this.1 += 1;
        Self::tell(&this);
        Showing(self.clone())
    }

    /// Apple's own example for "Responsive Multimedia" is screen sharing: on
    /// Wi-Fi it goes before what can wait, as downloads. Shells and files do
    /// not belong there.
    fn tell((socket, shows): &(Option<UdpSocket>, usize)) {
        const SO_NET_SERVICE_TYPE: libc::c_int = 0x1116;
        const BEST_EFFORT: libc::c_int = 0;
        const RESPONSIVE_MULTIMEDIA: libc::c_int = 5;
        let Some(socket) = socket else { return };
        let kind = if *shows > 0 { RESPONSIVE_MULTIMEDIA } else { BEST_EFFORT };
        // SAFETY: the socket is open, and the option takes one int.
        let went = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                SO_NET_SERVICE_TYPE,
                (&raw const kind).cast(),
                size_of_val(&kind) as libc::socklen_t,
            )
        };
        if went != 0 {
            log::info!("link: {}", std::io::Error::last_os_error());
        }
    }
}

impl Drop for Showing {
    fn drop(&mut self) {
        let mut this = self.0.0.lock().unwrap();
        this.1 -= 1;
        Socket::tell(&this);
    }
}

fn unreachable(why: impl std::fmt::Display) -> Fault {
    Fault::Unreachable(why.to_string())
}

/// The computer's end, waiting for phones.
pub struct Door {
    endpoint: Endpoint,
    identity: Identity,
    socket: Socket,
}

impl Door {
    /// Port 0 takes any.
    pub fn open(identity: Identity, port: u16) -> Result<Self> {
        // One that takes IPv4 too, where the system has both.
        let any = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port))
            .or_else(|_| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)))
            .map_err(unreachable)?;
        let socket = Socket::default();
        socket.is(&any);
        // Without a configuration it would answer nobody. Each phone gets one
        // of its own instead.
        let config = config(&identity, Allowed::default())?;
        let endpoint =
            Endpoint::new(EndpointConfig::default(), Some(config), any, Arc::new(quinn::TokioRuntime)).map_err(unreachable)?;
        Ok(Self { endpoint, identity, socket })
    }

    pub fn port(&self) -> u16 {
        self.endpoint.local_addr().map_or(0, |a| a.port())
    }

    /// The next phone that proved its key. It still has to be greeted.
    pub async fn next(&self) -> Option<Guest> {
        loop {
            let incoming = self.endpoint.accept().await?;
            // Each has a rate of its own.
            let allowed = Allowed::default();
            let config = match config(&self.identity, allowed.clone()) {
                Ok(config) => config,
                Err(fault) => {
                    log::error!("link: {fault}");
                    return None;
                }
            };
            let Ok(connecting) = incoming.accept_with(Arc::new(config)) else { continue };
            return Some(Guest { connecting, allowed, socket: self.socket.clone() });
        }
    }

    pub fn close(&self) {
        self.endpoint.close(VarInt::from_u32(0), b"");
        // It would keep the port.
        self.socket.0.lock().unwrap().0 = None;
    }
}

fn config(identity: &Identity, allowed: Allowed) -> Result<ServerConfig> {
    let provider = provider();
    let (chain, key) = identity.chain();
    let broken = |e: rustls::Error| Fault::Protocol(e.to_string());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(broken)?
        .with_client_cert_verifier(Arc::new(Known { key: None, provider }))
        .with_single_cert(chain, key)
        .map_err(broken)?;
    tls.alpn_protocols = vec![SPEAKS.to_vec()];
    // No early data: it could be played again by someone else.
    tls.max_early_data_size = 0;
    let tls = QuicServerConfig::try_from(tls).map_err(|e| Fault::Protocol(e.to_string()))?;
    let mut config = ServerConfig::with_crypto(Arc::new(tls));
    config.transport_config(transport(allowed)).migration(true);
    Ok(config)
}

/// Someone at the door.
pub struct Guest {
    connecting: quinn::Connecting,
    allowed: Allowed,
    socket: Socket,
}

impl Guest {
    /// Hears who it is. `judge` gets the phone's key and what it says, and
    /// gives the answer to send.
    pub async fn greet(self, judge: impl FnOnce(&str, &Hello) -> Welcome) -> Result<(Link, Hello)> {
        let greeting = async {
            let connection = self.connecting.await.map_err(unreachable)?;
            let key = key_of(&connection).ok_or(Fault::Protocol("it shows no key".into()))?;
            let (mut send, mut recv) = connection.accept_bi().await.map_err(|_| Fault::Lost)?;
            let mut kind = [0];
            recv.read_exact(&mut kind).await.map_err(|_| Fault::Lost)?;
            if kind[0] != wire::HELLO {
                return Err(Fault::Protocol("no greeting".into()));
            }
            // Whoever it is: little is read before that is known.
            let hello: Hello = wire::take_most(&mut recv, 4096).await?;
            let welcome = judge(&key, &hello);
            wire::put(&mut send, &welcome).await?;
            let _ = send.finish();
            if let Some(why) = welcome.refused {
                let _ = timeout(Duration::from_secs(2), send.stopped()).await;
                connection.close(VarInt::from_u32(1), b"refused");
                return Err(Fault::Refused(why));
            }
            let link = Link {
                post: Arc::default(),
                reads: None,
                connection,
                key,
                speaks: hello.version,
                allowed: self.allowed,
                socket: self.socket,
                endpoint: None,
            };
            Ok((link.reading(), hello))
        };
        timeout(Duration::from_secs(10), greeting).await.map_err(|_| Fault::Lost)?
    }
}

fn key_of(connection: &Connection) -> Option<String> {
    let chain = connection.peer_identity()?.downcast::<Vec<CertificateDer<'static>>>().ok()?;
    chain.first().map(|cert| name_of(cert))
}

/// What a phone may ask of a computer.
pub enum Asked {
    /// SSH is spoken in it.
    Shell(Pipe),
    Desk(DeskAsk, Pipe),
}

/// A greeted connection. It closes with the last clone.
#[derive(Clone)]
pub struct Link {
    pub(crate) connection: Connection,
    /// Who is at the other end.
    pub key: String,
    /// The version of the other end.
    pub speaks: u32,
    pub(crate) allowed: Allowed,
    pub(crate) post: Arc<Post>,
    pub(crate) socket: Socket,
    endpoint: Option<Own>,
    reads: Option<Arc<Reads>>,
}

/// Reads what comes in datagrams until the last clone of the link is gone: a
/// connection stays open for as long as somebody has it.
struct Reads(AbortHandle);

impl Drop for Reads {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The phone's own end, and when it last took another socket.
#[derive(Clone)]
struct Own {
    endpoint: Endpoint,
    moved: Arc<Mutex<Option<Instant>>>,
}

/// Finds the port of this phone that leads to an address on a tailnet, for an
/// app that is on one by itself. It may take its time.
pub type Detour = fn(IpAddr, u16) -> Option<u16>;
static DETOUR: std::sync::OnceLock<Detour> = std::sync::OnceLock::new();

pub fn set_detour(detour: Detour) {
    let _ = DETOUR.set(detour);
}

fn is_tailnet(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64,
        IpAddr::V6(a) => a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

impl Link {
    /// Tries all of a computer's addresses at once: the quickest wins.
    pub async fn connect(peer: &Peer, identity: &Identity, hello: &Hello) -> Result<(Self, Welcome)> {
        let mut tries = tokio::task::JoinSet::new();
        let waves = (0..4).map(|n| ANEW * n);
        for (wait, (n, address)) in waves.flat_map(|wait| peer.addresses.iter().enumerate().map(move |a| (wait, a))) {
            let (address, port, key, identity) = (*address, peer.port, peer.key.clone(), identity.clone());
            tries.spawn(async move {
                // The first ones are the likelier; the others wait a moment.
                tokio::time::sleep(wait + Duration::from_millis(n as u64 * 40)).await;
                Self::reach(address, port, key, &identity, ANSWERS - wait).await
            });
        }
        for (wait, detour) in (0..4).filter_map(|n| Some((ANEW * n, *DETOUR.get()?))) {
            let Some(address) = peer.addresses.iter().copied().find(|a| is_tailnet(*a)) else { break };
            let (port, key, identity) = (peer.port, peer.key.clone(), identity.clone());
            tries.spawn(async move {
                // The home network and Tailscale's own app are quicker.
                tokio::time::sleep(wait + Duration::from_millis(400)).await;
                let near = tokio::task::spawn_blocking(move || detour(address, port)).await.ok().flatten();
                let near = near.ok_or_else(|| unreachable("not on the tailnet"))?;
                Self::reach(Ipv4Addr::LOCALHOST.into(), near, key, &identity, ANSWERS - wait).await
            });
        }
        if let Some(host) = peer.host.clone() {
            let (port, key, identity, known) = (peer.port, peer.key.clone(), identity.clone(), peer.addresses.clone());
            tries.spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let mut fault = unreachable("the name is not known");
                for at in tokio::net::lookup_host((host, port)).await.map_err(unreachable)? {
                    if known.contains(&at.ip()) || matches!(at.ip(), IpAddr::V6(a) if a.is_unicast_link_local()) {
                        continue;
                    }
                    match Self::reach(at.ip(), port, key.clone(), &identity, ANSWERS).await {
                        Ok(link) => return Ok(link),
                        Err(why) => fault = why,
                    }
                }
                Err(fault)
            });
        }
        let mut fault = Fault::Unreachable("no answer".into());
        // A name may stand for many addresses, one after the other.
        let end = tokio::time::Instant::now() + ANSWERS + Duration::from_millis(500);
        let mut link = loop {
            match timeout_at(end, tries.join_next()).await {
                Ok(Some(Ok(Ok(link)))) => break link,
                Ok(Some(Ok(Err(why)))) => fault = why,
                Ok(Some(Err(_))) => {}
                Ok(None) | Err(_) => return Err(fault),
            }
        };
        tries.abort_all();
        let greeting = async {
            let (mut send, mut recv) = link.connection.open_bi().await.map_err(|_| Fault::Lost)?;
            send.write_all(&[wire::HELLO]).await.map_err(|_| Fault::Lost)?;
            wire::put(&mut send, hello).await?;
            let _ = send.finish();
            wire::take::<Welcome>(&mut recv).await
        };
        let welcome = timeout(Duration::from_secs(8), greeting).await.map_err(|_| Fault::Lost)??;
        if let Some(why) = welcome.refused {
            return Err(Fault::Refused(why));
        }
        if welcome.version < VERSION {
            log::info!("the computer speaks an older version, {}", welcome.version);
        }
        link.speaks = welcome.version;
        Ok((link.reading(), welcome))
    }

    async fn reach(address: IpAddr, port: u16, key: String, identity: &Identity, most: Duration) -> Result<Self> {
        let any: SocketAddr = match address {
            IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        let own = UdpSocket::bind(any).map_err(unreachable)?;
        let socket = Socket::default();
        socket.is(&own);
        let endpoint = Endpoint::new(EndpointConfig::default(), None, own, Arc::new(quinn::TokioRuntime)).map_err(unreachable)?;
        let provider = provider();
        let (chain, secret) = identity.chain();
        let broken = |e: rustls::Error| Fault::Protocol(e.to_string());
        let mut tls = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(broken)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Known { key: Some(key.clone()), provider }))
            .with_client_auth_cert(chain, secret)
            .map_err(broken)?;
        tls.alpn_protocols = vec![SPEAKS.to_vec()];
        let tls = QuicClientConfig::try_from(tls).map_err(|e| Fault::Protocol(e.to_string()))?;
        let mut config = ClientConfig::new(Arc::new(tls));
        let allowed = Allowed::default();
        config.transport_config(transport(allowed.clone()));
        let connecting = endpoint.connect_with(config, (address, port).into(), "comet").map_err(unreachable)?;
        let connection = timeout(most, connecting).await.map_err(|_| unreachable("timed out"))?.map_err(unreachable)?;
        Ok(Self {
            connection,
            key,
            // Not known before it greets.
            speaks: 0,
            allowed,
            post: Arc::default(),
            socket,
            endpoint: Some(Own { endpoint, moved: Arc::default() }),
            reads: None,
        })
    }

    /// Once it is known who is there.
    fn reading(mut self) -> Self {
        let reads = tokio::spawn(self.post.clone().sort(self.connection.clone()));
        self.reads = Some(Arc::new(Reads(reads.abort_handle())));
        self
    }

    fn pipe(&self, ends: (quinn::SendStream, quinn::RecvStream)) -> Pipe {
        Pipe::new(ends, &self.connection, (self.speaks >= 2).then_some(&self.post))
    }

    /// A pipe to the computer's shell, which speaks SSH.
    pub async fn shell(&self) -> Result<Pipe> {
        self.stream(wire::SHELL).await
    }

    pub(crate) async fn stream(&self, kind: u8) -> Result<Pipe> {
        let mut pipe = self.pipe(self.connection.open_bi().await.map_err(|_| Fault::Lost)?);
        pipe.write_all(&[kind]).await.map_err(|_| Fault::Lost)?;
        Ok(pipe)
    }

    /// The next thing the phone wants. For the computer.
    pub async fn asked(&self) -> Result<Asked> {
        loop {
            let mut pipe = self.pipe(self.connection.accept_bi().await.map_err(|_| Fault::Lost)?);
            let read = async {
                let kind = tokio::io::AsyncReadExt::read_u8(&mut pipe).await.map_err(|_| Fault::Lost)?;
                match kind {
                    wire::SHELL => Ok(Asked::Shell(pipe)),
                    wire::DESK => Ok(Asked::Desk(wire::take(&mut pipe).await?, pipe)),
                    // A newer phone asks for more: only that stream fails.
                    _ => Err(Fault::Protocol("a stream of no known kind".into())),
                }
            };
            match timeout(Duration::from_secs(5), read).await {
                Ok(Ok(asked)) => return Ok(asked),
                Ok(Err(fault)) => log::info!("link: {fault}"),
                Err(_) => {}
            }
        }
    }

    pub fn rtt(&self) -> Duration {
        self.connection.rtt()
    }

    /// How many bytes came so far.
    pub fn heard(&self) -> u64 {
        self.connection.stats().udp_rx.bytes
    }

    /// Where the other end is now. It changes when a phone changes networks.
    pub fn remote(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    pub fn is_closed(&self) -> bool {
        self.connection.close_reason().is_some()
    }

    pub async fn closed(&self) {
        self.connection.closed().await;
    }

    pub fn close(&self) {
        self.allowed.store(0, Ordering::Relaxed);
        self.connection.close(VarInt::from_u32(0), b"");
    }

    /// Goes on from another socket, as after a change of networks. Several
    /// may find at once that this is due.
    pub fn rebind(&self) -> Result<()> {
        let Some(own) = &self.endpoint else { return Ok(()) };
        let mut moved = own.moved.lock().unwrap();
        if moved.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
            return Ok(());
        }
        let any: SocketAddr = match self.remote().ip() {
            IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        let socket = UdpSocket::bind(any).map_err(unreachable)?;
        self.socket.is(&socket);
        own.endpoint.rebind(socket).map_err(unreachable)?;
        *moved = Some(Instant::now());
        Ok(())
    }
}
