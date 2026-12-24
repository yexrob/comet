//! Every packet is sealed with AES-128 in OCB mode.

use aes::Aes128;
use base64::{Engine, alphabet, engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig}};
use ocb3::{
    Ocb3,
    aead::{Aead, KeyInit, array::Array, consts::U12},
};

/// Set in the number of a packet from the server.
const FROM_SERVER: u64 = 1 << 63;

/// What `mosh-server` prints, and nobody else is to know.
pub struct Key(Ocb3<Aes128, U12>);

impl Key {
    pub fn parse(text: &str) -> Option<Self> {
        let config = GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
        let bytes = GeneralPurpose::new(&alphabet::STANDARD, config).decode(text).ok()?;
        Ocb3::new_from_slice(&bytes).ok().map(Self)
    }

    fn nonce(number: u64) -> Array<u8, U12> {
        let mut nonce = Array::default();
        nonce[4..].copy_from_slice(&number.to_be_bytes());
        nonce
    }

    pub(crate) fn seal(&self, number: u64, plain: &[u8]) -> Vec<u8> {
        let mut packet = number.to_be_bytes().to_vec();
        packet.extend(self.0.encrypt(&Self::nonce(number), plain).expect("a packet is short"));
        packet
    }

    pub(crate) fn open(&self, packet: &[u8]) -> Option<Vec<u8>> {
        let (number, sealed) = packet.split_first_chunk::<8>()?;
        let number = u64::from_be_bytes(*number);
        if number & FROM_SERVER == 0 {
            return None;
        }
        self.0.decrypt(&Self::nonce(number), sealed).ok()
    }
}
