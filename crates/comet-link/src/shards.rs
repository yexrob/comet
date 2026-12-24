//! A picture of the screen in datagrams. What gets lost is made up from
//! parity where there is some, asked for again where there is time, and
//! given up where a new start is quicker.

use std::collections::BTreeMap;

use bytes::{BufMut, Bytes, BytesMut};

pub const HEAD: usize = 30;
const PICTURE: u8 = 1;
/// It can be decoded without any other.
const KEY: u8 = 1;
/// It needs only pictures the phone said it has.
const FRESH: u8 = 2;
const AGAIN: u8 = 4;

/// One encoded picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub id: u32,
    pub key: bool,
    pub fresh: bool,
    /// The computer's clock when the screen looked like this, in µs.
    pub at: u32,
    pub data: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    flags: u8,
    pub frame: u32,
    index: u16,
    count: u16,
    parity: u16,
    size: u32,
    at: u32,
    /// Counts every datagram, sent again or not.
    pub seq: u32,
    /// The sender's clock, in µs.
    pub sent: u32,
}

impl Head {
    fn put(&self, out: &mut BytesMut) {
        out.put_u8(PICTURE);
        out.put_u8(self.flags);
        out.put_u32(self.frame);
        out.put_u16(self.index);
        out.put_u16(self.count);
        out.put_u16(self.parity);
        out.put_u32(self.size);
        out.put_u32(self.at);
        out.put_u32(self.seq);
        out.put_u32(self.sent);
        out.put_bytes(0, 2);
    }

    pub fn read(datagram: &[u8]) -> Option<Self> {
        if datagram.len() <= HEAD || datagram[0] != PICTURE {
            return None;
        }
        let four = |at: usize| u32::from_be_bytes(datagram[at..at + 4].try_into().expect("four"));
        let two = |at: usize| u16::from_be_bytes(datagram[at..at + 2].try_into().expect("two"));
        let head = Self {
            flags: datagram[1],
            frame: four(2),
            index: two(6),
            count: two(8),
            parity: two(10),
            size: four(12),
            at: four(16),
            seq: four(20),
            sent: four(24),
        };
        let fits = head.count > 0
            && u32::from(head.index) < u32::from(head.count) + u32::from(head.parity)
            && head.size <= 32 << 20;
        fits.then_some(head)
    }
}

/// Cuts a picture into the bodies of its datagrams, parity last: one for
/// every `share` pieces. Neighbours are never in the same group, as losses
/// come in runs.
pub struct Cut {
    head: Head,
    pieces: Vec<Bytes>,
}

impl Cut {
    pub fn new(picture: &Picture, room: usize, share: Option<usize>) -> Self {
        let data = &picture.data;
        let count = data.len().div_ceil(room).clamp(1, 60_000);
        let mut pieces: Vec<Bytes> =
            (0..count).map(|i| data.slice(i * room..data.len().min((i + 1) * room))).collect();
        let parity = share.map_or(0, |share| count.div_ceil(share.max(1)).min(5_000));
        for group in 0..parity {
            let mut sum = BytesMut::zeroed(if count > 1 { room } else { data.len() });
            for piece in pieces[..count].iter().skip(group).step_by(parity) {
                xor(&mut sum, piece);
            }
            pieces.push(sum.freeze());
        }
        let head = Head {
            flags: u8::from(picture.key) * KEY | u8::from(picture.fresh) * FRESH,
            frame: picture.id,
            index: 0,
            count: count as u16,
            parity: parity as u16,
            size: data.len() as u32,
            at: picture.at,
            seq: 0,
            sent: 0,
        };
        Self { head, pieces }
    }

    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The datagram for a piece, counted and dated as it goes out.
    pub fn datagram(&self, index: usize, seq: u32, sent: u32, again: bool) -> Option<Bytes> {
        let piece = self.pieces.get(index)?;
        let mut out = BytesMut::with_capacity(HEAD + piece.len());
        let flags = self.head.flags | if again { AGAIN } else { 0 };
        Head { index: index as u16, seq, sent, flags, ..self.head }.put(&mut out);
        out.extend_from_slice(piece);
        Some(out.freeze())
    }
}

fn xor(sum: &mut [u8], with: &[u8]) {
    for (s, w) in sum.iter_mut().zip(with) {
        *s ^= w;
    }
}

struct Partial {
    head: Head,
    pieces: Vec<Option<Bytes>>,
    have: usize,
    first: u64,
    /// When the last piece came, and when some were last asked for.
    last: u64,
    asked: Option<u64>,
}

impl Partial {
    /// Puts it together, with parity for what is missing.
    fn whole(&mut self) -> Option<Bytes> {
        let (count, parity) = (usize::from(self.head.count), usize::from(self.head.parity));
        if self.have + parity < count {
            return None;
        }
        let room = self.pieces[..count - 1].iter().chain(&self.pieces[count..]).flatten().map(Bytes::len).max();
        for group in 0..parity {
            let members = (group..count).step_by(parity);
            let mut missing = members.clone().filter(|i| self.pieces[*i].is_none());
            let (Some(lost), None) = (missing.next(), missing.next()) else { continue };
            let Some(sum) = &self.pieces[count + group] else { continue };
            let mut piece = BytesMut::from(&sum[..]);
            for i in members.filter(|i| *i != lost) {
                xor(&mut piece, self.pieces[i].as_ref().expect("only one is missing"));
            }
            if lost == count - 1 {
                piece.truncate((self.head.size as usize).saturating_sub(lost * room.unwrap_or(0)));
            }
            self.pieces[lost] = Some(piece.freeze());
        }
        if self.pieces[..count].iter().any(Option::is_none) {
            return None;
        }
        if count == 1 {
            return self.pieces[0].clone().filter(|p| p.len() == self.head.size as usize);
        }
        let mut data = BytesMut::with_capacity(self.head.size as usize);
        self.pieces[..count].iter().flatten().for_each(|p| data.extend_from_slice(p));
        (data.len() == self.head.size as usize).then(|| data.freeze())
    }
}

/// What to ask the computer for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wants {
    /// Pieces of a picture, again.
    Pieces(u32, Vec<u16>),
    /// A picture that does not build on those that were lost.
    Fresh,
}

/// Puts pictures together again, in their order. Times are in µs.
#[derive(Default)]
pub struct Join {
    partial: BTreeMap<u32, Partial>,
    /// The one the decoder needs next; none until the first key picture.
    next: Option<u32>,
    /// Only a picture that needs none of the lost ones helps now.
    lost: Option<u64>,
    top: Option<(u32, u16)>,
}

/// Longer than this and the picture stands visibly still.
const PATIENCE: u64 = 90_000;
/// Datagrams overtake each other a little.
const REORDER: u64 = 4_000;

impl Join {
    /// Takes a datagram and gives the pictures that can be shown now.
    pub fn take(&mut self, datagram: &Bytes, now: u64) -> Vec<Picture> {
        let Some(head) = Head::read(datagram) else { return Vec::new() };
        if self.next.is_some_and(|next| older(head.frame, next)) {
            return Vec::new();
        }
        let whole = usize::from(head.count) + usize::from(head.parity);
        let partial = self.partial.entry(head.frame).or_insert_with(|| Partial {
            head,
            pieces: vec![None; whole],
            have: 0,
            first: now,
            last: now,
            asked: None,
        });
        if partial.pieces.len() != whole || partial.head.size != head.size {
            return Vec::new();
        }
        let place = &mut partial.pieces[usize::from(head.index)];
        if place.is_none() {
            *place = Some(datagram.slice(HEAD..));
            partial.have += 1;
            partial.last = now;
        }
        if head.flags & AGAIN == 0 && self.top.is_none_or(|(frame, index)| (frame, index) < (head.frame, head.index)) {
            self.top = Some((head.frame, head.index));
        }
        self.ready(now)
    }

    fn ready(&mut self, now: u64) -> Vec<Picture> {
        let mut out = Vec::new();
        // A new start makes all before it useless.
        let start = self.partial.iter_mut().rev().find_map(|(id, partial)| {
            let flags = partial.head.flags;
            let starts = flags & KEY != 0 || (flags & FRESH != 0 && self.next.is_some());
            (starts && Some(*id) != self.next).then(|| partial.whole().map(|_| *id)).flatten()
        });
        if let Some(start) = start {
            self.partial = self.partial.split_off(&start);
            self.next = Some(start);
            self.lost = None;
        }
        while let Some(next) = self.next {
            let Some(data) = self.partial.get_mut(&next).and_then(Partial::whole) else { break };
            let head = self.partial.remove(&next).expect("it is there").head;
            // After a loss the ones that follow show rubbish.
            if self.lost.is_some() && head.flags & (KEY | FRESH) == 0 {
                self.next = Some(next.wrapping_add(1));
                continue;
            }
            self.lost = None;
            self.next = Some(next.wrapping_add(1));
            out.push(Picture {
                id: next,
                key: head.flags & KEY != 0,
                fresh: head.flags & FRESH != 0,
                at: head.at,
                data,
            });
        }
        let _ = now;
        out
    }

    /// What is missing by now. `rtt` in µs. To be called every few
    /// milliseconds.
    pub fn wants(&mut self, now: u64, rtt: u64) -> Vec<Wants> {
        let Some((top, high)) = self.top else { return Vec::new() };
        let again = (rtt + rtt / 4).max(8_000);
        let Some(next) = self.next else {
            // Nothing could be shown yet: the start itself got lost.
            let waited = self.partial.values().next().map_or(0, |p| now.saturating_sub(p.first));
            let due = self.lost.is_none_or(|at| now.saturating_sub(at) > again);
            if waited > PATIENCE.max(rtt * 2) && due {
                self.lost = Some(now);
                return vec![Wants::Fresh];
            }
            return self.missing(now, again, top, high);
        };
        if self.lost.is_none() {
            let oldest = self.partial.get(&next).map(|p| p.first);
            // One of which nothing came is as old as the one after it.
            let since = oldest.or_else(|| self.partial.values().next().map(|p| p.first));
            let patience = PATIENCE.max(rtt * 2 + 30_000);
            if since.is_some_and(|since| now.saturating_sub(since) > patience) {
                self.lost = Some(now);
                return vec![Wants::Fresh];
            }
            return self.missing(now, again, top, high);
        }
        if self.lost.is_some_and(|at| now.saturating_sub(at) > again.max(40_000)) {
            self.lost = Some(now);
            return vec![Wants::Fresh];
        }
        self.missing(now, again, top, high)
    }

    fn missing(&mut self, now: u64, again: u64, top: u32, high: u16) -> Vec<Wants> {
        let mut out = Vec::new();
        let lost = self.lost.is_some();
        // Frames of which not one piece came are asked for whole.
        if let (Some(next), false) = (self.next, lost) {
            let gap = top.wrapping_sub(next);
            for id in (0..gap.min(8)).map(|i| next.wrapping_add(i)) {
                let after = self.partial.range(id..).next().map(|(_, p)| p.first);
                if !self.partial.contains_key(&id) && after.is_some_and(|at| now.saturating_sub(at) > REORDER) {
                    self.partial.insert(
                        id,
                        Partial {
                            head: Head { flags: 0, frame: id, index: 0, count: 1, parity: 0, size: u32::MAX, at: 0, seq: 0, sent: 0 },
                            pieces: Vec::new(),
                            have: 0,
                            first: after.unwrap_or(now),
                            last: now,
                            asked: None,
                        },
                    );
                }
            }
        }
        for (id, partial) in &mut self.partial {
            // Of the lost ones only a new start is worth it.
            if lost && partial.head.flags & (KEY | FRESH) == 0 {
                continue;
            }
            let quiet = now.saturating_sub(partial.last) > REORDER;
            if (*id == top && !quiet) || partial.asked.is_some_and(|at| now.saturating_sub(at) < again) {
                continue;
            }
            if partial.pieces.is_empty() {
                partial.asked = Some(now);
                out.push(Wants::Pieces(*id, Vec::new()));
                continue;
            }
            let count = usize::from(partial.head.count);
            // The end may still be on its way; when it is late it is lost.
            let until = if *id == top && now.saturating_sub(partial.last) < again { usize::from(high).min(count) } else { count };
            let gone: Vec<u16> = (0..until).filter(|i| partial.pieces[*i].is_none()).map(|i| i as u16).take(500).collect();
            if !gone.is_empty() {
                partial.asked = Some(now);
                out.push(Wants::Pieces(*id, gone));
            }
        }
        out
    }
}

fn older(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) > u32::MAX / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(id: u32, size: usize) -> Picture {
        let data: Vec<u8> = (0..size).map(|i| (i as u32 * 31 + id * 7) as u8).collect();
        Picture { id, key: id == 0, fresh: false, at: id * 16_000, data: data.into() }
    }

    fn send(join: &mut Join, cut: &Cut, now: u64, lost: &[usize]) -> Vec<Picture> {
        (0..cut.len())
            .filter(|i| !lost.contains(i))
            .flat_map(|i| join.take(&cut.datagram(i, 0, 0, false).unwrap(), now))
            .collect()
    }

    #[test]
    fn pictures_come_out_as_they_went_in() {
        let mut join = Join::default();
        for (id, size) in [(0, 5000), (1, 1), (2, 1000), (3, 1001), (4, 40_000)] {
            let picture = picture(id, size);
            assert_eq!(send(&mut join, &Cut::new(&picture, 1000, None), 0, &[]), [picture]);
        }
    }

    #[test]
    fn parity_makes_up_one_loss_in_a_group() {
        for lost in 0..12 {
            let mut join = Join::default();
            let picture = picture(0, 9_300);
            let cut = Cut::new(&picture, 1000, Some(5));
            assert_eq!(cut.len(), 12);
            assert_eq!(send(&mut join, &cut, 0, &[lost]), [picture], "{lost}");
        }
        // Neighbours are in different groups; a single piece has a copy.
        let run = picture(0, 9_300);
        assert_eq!(send(&mut Join::default(), &Cut::new(&run, 1000, Some(5)), 0, &[4, 5]), [run]);
        let small = picture(0, 90);
        assert_eq!(send(&mut Join::default(), &Cut::new(&small, 1000, Some(5)), 0, &[0]), [small]);
    }

    #[test]
    fn what_is_missing_is_asked_for_and_then_given_up() {
        let mut join = Join::default();
        send(&mut join, &Cut::new(&picture(0, 100), 1000, None), 0, &[]);
        let one = Cut::new(&picture(1, 5000), 1000, None);
        assert!(send(&mut join, &one, 10_000, &[2]).is_empty());
        let two = Cut::new(&picture(2, 100), 1000, None);
        assert!(send(&mut join, &two, 26_000, &[]).is_empty(), "not before the one it builds on");
        assert_eq!(join.wants(27_000, 20_000), [Wants::Pieces(1, vec![2])]);
        assert_eq!(join.wants(30_000, 20_000), [], "it needs a round trip");
        let late = join.take(&one.datagram(2, 9, 0, true).unwrap(), 48_000);
        assert_eq!(late.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 2]);

        // All of 3 is lost, and stays so.
        let four = Cut::new(&picture(4, 100), 1000, None);
        send(&mut join, &four, 60_000, &[]);
        assert_eq!(join.wants(65_000, 20_000), [Wants::Pieces(3, vec![])]);
        assert_eq!(join.wants(200_000, 20_000), [Wants::Fresh]);
        assert!(send(&mut join, &Cut::new(&picture(5, 100), 1000, None), 201_000, &[]).is_empty());
        let fresh = Picture { fresh: true, ..picture(6, 3000) };
        assert_eq!(send(&mut join, &Cut::new(&fresh, 1000, None), 220_000, &[]), [fresh]);
        assert_eq!(send(&mut join, &Cut::new(&picture(7, 10), 1000, None), 230_000, &[]).len(), 1);
    }

    #[test]
    fn nonsense_is_left_alone() {
        let mut join = Join::default();
        for bad in [&b""[..], &[1; 30], &[255; 400], &[1; 400]] {
            assert!(join.take(&Bytes::copy_from_slice(bad), 0).is_empty());
        }
    }
}
