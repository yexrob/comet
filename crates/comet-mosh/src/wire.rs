//! What is in a packet: a part of a compressed message, whose fields are
//! numbered as Protocol Buffers does.

use std::{collections::VecDeque, io::{Read, Write}};

use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};

use crate::Say;

const VERSION: u64 = 2;
/// What fits in a packet on any network.
const PART: usize = 1100;
/// More than any screen takes: what claims to be larger is no message.
const MOST: u64 = 8 << 20;

/// From one state to another.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Instruction {
    pub old: u64,
    pub new: u64,
    /// The newest state of the other side that is here.
    pub ack: u64,
    /// States before this one are not needed any more.
    pub throwaway: u64,
    pub diff: Vec<u8>,
}

/// What the server tells of its terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Bytes(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

fn varint(mut value: u64, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn number(field: u64, value: u64, out: &mut Vec<u8>) {
    varint(field << 3, out);
    varint(value, out);
}

fn bytes(field: u64, value: &[u8], out: &mut Vec<u8>) {
    varint(field << 3 | 2, out);
    varint(value.len() as u64, out);
    out.extend(value);
}

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (first, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= u64::from(first & 0x7f) << shift;
            if first & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn cut(&mut self, n: usize) -> Option<&'a [u8]> {
        let (cut, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(cut)
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let tag = self.varint()?;
        let value = match tag & 7 {
            0 => Value::Number(self.varint()?),
            1 => Value::Bytes(self.cut(8)?),
            2 => {
                let length = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.cut(length)?)
            }
            5 => Value::Bytes(self.cut(4)?),
            _ => return None,
        };
        Some((tag >> 3, value))
    }
}

/// The parts an instruction is sent in, each with its head.
pub fn split(turn: u64, instruction: &Instruction) -> Vec<Vec<u8>> {
    let mut plain = Vec::with_capacity(instruction.diff.len() + 32);
    number(1, VERSION, &mut plain);
    number(2, instruction.old, &mut plain);
    number(3, instruction.new, &mut plain);
    number(4, instruction.ack, &mut plain);
    number(5, instruction.throwaway, &mut plain);
    bytes(6, &instruction.diff, &mut plain);
    let mut zip = ZlibEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(&plain).expect("memory takes it");
    let packed = zip.finish().expect("memory takes it");
    let count = packed.len().div_ceil(PART);
    packed
        .chunks(PART)
        .enumerate()
        .map(|(n, chunk)| {
            let last = if n + 1 == count { 0x8000 } else { 0 };
            let mut part = turn.to_be_bytes().to_vec();
            part.extend((n as u16 | last).to_be_bytes());
            part.extend(chunk);
            part
        })
        .collect()
}

/// Puts parts together. Those of an older message are worth nothing.
#[derive(Default)]
pub struct Fragments {
    turn: u64,
    parts: Vec<Option<Vec<u8>>>,
    count: Option<usize>,
}

impl Fragments {
    pub fn add(&mut self, part: &[u8]) -> Option<Instruction> {
        let (turn, rest) = part.split_first_chunk::<8>()?;
        let (n, chunk) = rest.split_first_chunk::<2>()?;
        let (turn, n) = (u64::from_be_bytes(*turn), u16::from_be_bytes(*n));
        let at = usize::from(n & 0x7fff);
        if turn != self.turn || self.parts.is_empty() {
            if turn < self.turn {
                return None;
            }
            *self = Self { turn, ..Self::default() };
        }
        if self.parts.len() <= at {
            self.parts.resize(at + 1, None);
        }
        self.parts[at] = Some(chunk.to_vec());
        if n & 0x8000 != 0 {
            self.count = Some(at + 1);
        }
        if self.count != Some(self.parts.len()) || self.parts.iter().any(Option::is_none) {
            return None;
        }
        let packed: Vec<u8> = self.parts.drain(..).flatten().flatten().collect();
        self.count = None;
        read(&packed)
    }
}

fn read(packed: &[u8]) -> Option<Instruction> {
    let mut plain = Vec::new();
    ZlibDecoder::new(packed).take(MOST).read_to_end(&mut plain).ok()?;
    let mut instruction = Instruction::default();
    for (field, value) in Fields(&plain) {
        match (field, value) {
            (1, Value::Number(version)) if version != VERSION => return None,
            (2, Value::Number(n)) => instruction.old = n,
            (3, Value::Number(n)) => instruction.new = n,
            (4, Value::Number(n)) => instruction.ack = n,
            (5, Value::Number(n)) => instruction.throwaway = n,
            (6, Value::Bytes(diff)) => instruction.diff = diff.to_vec(),
            _ => {}
        }
    }
    Some(instruction)
}

/// What the person did, as the server reads it.
pub fn acts(said: &VecDeque<Say>) -> Vec<u8> {
    let mut out = Vec::new();
    for say in said {
        let (mut inner, mut act) = (Vec::new(), Vec::new());
        match say {
            Say::Bytes(keys) => {
                bytes(4, keys, &mut inner);
                bytes(2, &inner, &mut act);
            }
            Say::Resize { cols, rows } => {
                number(5, (*cols).into(), &mut inner);
                number(6, (*rows).into(), &mut inner);
                bytes(3, &inner, &mut act);
            }
        }
        bytes(1, &act, &mut out);
    }
    out
}

pub fn told(diff: &[u8]) -> Vec<Told> {
    let mut all = Vec::new();
    for (field, value) in Fields(diff) {
        let (1, Value::Bytes(act)) = (field, value) else { continue };
        for (field, value) in Fields(act) {
            let Value::Bytes(inner) = value else { continue };
            match field {
                2 => all.extend(Fields(inner).filter_map(|f| match f {
                    (4, Value::Bytes(text)) => Some(Told::Bytes(text.to_vec())),
                    _ => None,
                })),
                3 => {
                    let (mut cols, mut rows) = (0, 0);
                    for (field, value) in Fields(inner) {
                        match (field, value) {
                            (5, Value::Number(n)) => cols = n as u16,
                            (6, Value::Number(n)) => rows = n as u16,
                            _ => {}
                        }
                    }
                    if cols > 0 && rows > 0 {
                        all.push(Told::Resize { cols, rows });
                    }
                }
                // How much of what was typed its program has seen.
                _ => {}
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_come_in_any_order() {
        // Noise does not get smaller, so it takes several parts.
        let mut seed = 7_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as u8
        };
        let diff: Vec<u8> = (0..5000).map(|_| noise()).collect();
        let instruction = Instruction { old: 3, new: u64::MAX, ack: 300, throwaway: 2, diff };
        let mut parts = split(9, &instruction);
        assert!(parts.len() > 3);
        parts.reverse();
        let mut fragments = Fragments::default();
        let (last, rest) = parts.split_last().unwrap();
        for part in rest {
            assert_eq!(fragments.add(part), None);
        }
        assert_eq!(fragments.add(last), Some(instruction));
        assert_eq!(fragments.add(&split(8, &Instruction::default())[0]), None);
    }

    #[test]
    fn nonsense_is_no_message() {
        let mut fragments = Fragments::default();
        for junk in [&b""[..], b"abc", &[0xff; 40], &[0; 10]] {
            assert_eq!(fragments.add(junk), None);
        }
        assert!(told(&[0xff; 30]).is_empty());
    }
}
