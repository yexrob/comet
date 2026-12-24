//! The connection itself: who is at the other end, and what the streams are.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, atomic::Ordering},
    task::{Context, Poll},
    time::Duration,
};

use quinn::{
    ClientConfig, Connection, Endpoint, EndpointConfig, IdleTimeout, RecvStream, SendStream, ServerConfig, TransportConfig, VarInt,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::{
    DigitallySignedStruct, DistinguishedName, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::danger::{ClientCertVerified, ClientCertVerifier},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf},
    time::timeout,
};

use crate::{
    Fault, Result,
    identity::{Identity, name_of},
    rate::{Allowed, SteadyConfig},
    wire::{self, DeskAsk, Hello, Peer, VERSION, Welcome},
};

/// Nothing else is spoken on the port.
const SPEAKS: &[u8] = b"comet/1";
/// A phone that was away this long starts anew.
const AWAY: Duration = Duration::from_secs(40);

/// A stream of bytes both ways.
pub struct Pipe {
    send: SendStream,
    recv: RecvStream,
}

impl AsyncRead for Pipe {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        AsyncRead::poll_read(Pin::new(&mut self.recv), cx, buf)
    }
}

impl AsyncWrite for Pipe {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        AsyncWrite::poll_write(Pin::new(&mut self.send), cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        AsyncWrite::poll_flush(Pin::new(&mut self.send), cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        AsyncWrite::poll_shutdown(Pin::new(&mut self.send), cx)
    }
}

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
    let mut config = TransportConfig::default();
    config
        .max_idle_timeout(Some(IdleTimeout::try_from(AWAY).expect("short enough")))
        .keep_alive_interval(Some(Duration::from_secs(4)))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .max_concurrent_bidi_streams(VarInt::from_u32(16))
        .stream_receive_window(VarInt::from_u32(8 << 20))
        .datagram_receive_buffer_size(Some(8 << 20))
        .datagram_send_buffer_size(4 << 20)
        .congestion_controller_factory(Arc::new(SteadyConfig(allowed)));
    Arc::new(config)
}

fn socket(at: SocketAddr) -> std::io::Result<std::net::UdpSocket> {
    std::net::UdpSocket::bind(at)
}

fn unreachable(why: impl std::fmt::Display) -> Fault {
    Fault::Unreachable(why.to_string())
}

/// The computer's end, waiting for phones.
pub struct Door {
    endpoint: Endpoint,
    identity: Identity,
}

impl Door {
    /// Port 0 takes any.
    pub fn open(identity: Identity, port: u16) -> Result<Self> {
        // One that takes IPv4 too, where the system has both.
        let socket = socket((Ipv6Addr::UNSPECIFIED, port).into())
            .or_else(|_| socket((Ipv4Addr::UNSPECIFIED, port).into()))
            .map_err(unreachable)?;
        // Without a configuration it would answer nobody. Each phone gets one
        // of its own instead.
        let config = config(&identity, Allowed::default())?;
        let endpoint =
            Endpoint::new(EndpointConfig::default(), Some(config), socket, Arc::new(quinn::TokioRuntime)).map_err(unreachable)?;
        Ok(Self { endpoint, identity })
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
            return Some(Guest { connecting, allowed });
        }
    }

    pub fn close(&self) {
        self.endpoint.close(VarInt::from_u32(0), b"");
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
            Ok((Link { connection, key, allowed: self.allowed, _endpoint: None }, hello))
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
    pub(crate) allowed: Allowed,
    _endpoint: Option<Endpoint>,
}

impl Link {
    /// Tries all of a computer's addresses at once: the quickest wins.
    pub async fn connect(peer: &Peer, identity: &Identity, hello: &Hello) -> Result<(Self, Welcome)> {
        let mut tries = tokio::task::JoinSet::new();
        for (n, address) in peer.addresses.iter().enumerate() {
            let (address, port, key, identity) = (*address, peer.port, peer.key.clone(), identity.clone());
            tries.spawn(async move {
                // The first ones are the likelier; the others wait a moment.
                tokio::time::sleep(Duration::from_millis(n as u64 * 40)).await;
                Self::reach(address, port, key, &identity).await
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
                    match Self::reach(at.ip(), port, key.clone(), &identity).await {
                        Ok(link) => return Ok(link),
                        Err(why) => fault = why,
                    }
                }
                Err(fault)
            });
        }
        let mut fault = Fault::Unreachable("no address".into());
        let link = loop {
            match tries.join_next().await {
                Some(Ok(Ok(link))) => break link,
                Some(Ok(Err(why))) => fault = why,
                Some(Err(_)) => {}
                None => return Err(fault),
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
        Ok((link, welcome))
    }

    async fn reach(address: IpAddr, port: u16, key: String, identity: &Identity) -> Result<Self> {
        let any: SocketAddr = match address {
            IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        let endpoint = Endpoint::new(EndpointConfig::default(), None, socket(any).map_err(unreachable)?, Arc::new(quinn::TokioRuntime))
            .map_err(unreachable)?;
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
        let connection = timeout(Duration::from_secs(8), connecting).await.map_err(|_| unreachable("timed out"))?.map_err(unreachable)?;
        Ok(Self { connection, key, allowed, _endpoint: Some(endpoint) })
    }

    /// A pipe to the computer's shell, which speaks SSH.
    pub async fn shell(&self) -> Result<Pipe> {
        self.stream(wire::SHELL).await
    }

    pub(crate) async fn stream(&self, kind: u8) -> Result<Pipe> {
        let (send, recv) = self.connection.open_bi().await.map_err(|_| Fault::Lost)?;
        let mut pipe = Pipe { send, recv };
        pipe.write_all(&[kind]).await.map_err(|_| Fault::Lost)?;
        Ok(pipe)
    }

    /// The next thing the phone wants. For the computer.
    pub async fn asked(&self) -> Result<Asked> {
        loop {
            let (send, recv) = self.connection.accept_bi().await.map_err(|_| Fault::Lost)?;
            let mut pipe = Pipe { send, recv };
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

    /// Goes on from another socket, as after a change of networks.
    pub fn rebind(&self) -> Result<()> {
        let Some(endpoint) = &self._endpoint else { return Ok(()) };
        let any: SocketAddr = match self.remote().ip() {
            IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        endpoint.rebind(socket(any).map_err(unreachable)?).map_err(unreachable)
    }
}
