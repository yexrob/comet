//! A device's key. The certificate around it is only what TLS wants to see:
//! no name and no date in it means anything.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::{Fault, Result};

#[derive(Clone)]
pub struct Identity {
    cert: Vec<u8>,
    key: Vec<u8>,
}

impl Identity {
    pub fn new() -> Self {
        let made = rcgen::generate_simple_self_signed(vec!["comet".into()]).expect("a key can be made");
        Self { cert: made.cert.der().to_vec(), key: made.signing_key.serialize_der() }
    }

    /// For a keychain. It holds the secret key.
    pub fn save(&self) -> String {
        format!("{}.{}", URL_SAFE_NO_PAD.encode(&self.cert), URL_SAFE_NO_PAD.encode(&self.key))
    }

    pub fn load(saved: &str) -> Result<Self> {
        let bad = || Fault::Protocol("not a saved key".into());
        let (cert, key) = saved.trim().split_once('.').ok_or_else(bad)?;
        let read = |text| URL_SAFE_NO_PAD.decode(text).map_err(|_| bad());
        Ok(Self { cert: read(cert)?, key: read(key)? })
    }

    pub fn name(&self) -> String {
        name_of(&self.cert)
    }

    pub(crate) fn chain(&self) -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
        (vec![self.cert.clone().into()], PrivatePkcs8KeyDer::from(self.key.clone()).into())
    }
}

impl Default for Identity {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", self.name())
    }
}

/// What a device is known by.
pub(crate) fn name_of(cert: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, cert))
}

/// A word nobody can guess.
pub fn secret() -> String {
    let mut bytes = [0; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).expect("randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}
