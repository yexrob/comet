//! A picture of the screen in datagrams. What gets lost is made up from
//! parity where there is some, asked for again where there is time, and
//! given up where a new start is quicker.

use std::collections::BTreeMap;

use bytes::{Buf, BufMut, Bytes, BytesMut};

pub const HEAD: usize = 30;
const PICTURE: u8 = 1;
/// It can be decoded without any other.
const KEY: u8 = 1;
/// It needs only pictures the phone said it has.
const FRESH: u8 = 2;
const AGAIN: u8 = 4;
/// It begins with the [`Part`] it shows. Only for a phone that looks at one
/// window, and so knows of it.
const PART: u8 = 8;
/// It is smaller than the screen, and builds only on others like it. Only for
/// a phone that knows of [`Part`] too.
const SMALL: u8 = 16;

/// What a picture of a window shows, for this is not the same in all of them:
/// with a menu that sticks out there is more to see, and that is smaller. It
/// comes with the picture itself, as nothing else is sure to come with it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Part {
    /// Points, from the upper left corner of the window.
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    pub high: f32,
    /// So many pixels of the picture is one of them. It begins in the upper
    /// left corner of the picture, and what is left of that shows nothing.
    pub dots: f32,
}

impl Part {
    const SIZE: usize = 20;

    fn put(&self, out: &mut BytesMut) {
        for number in [self.x, self.y, self.wide, self.high, self.dots] {
            out.put_f32(number);
        }
    }

    /// Takes it off the beginning. One that makes no sense is none.
    fn take(from: &mut Bytes) -> Option<Self> {
        if from.len() < Self::SIZE {
            return None;
        }
        let mut next = || from.get_f32();
        let part = Self { x: next(), y: next(), wide: next(), high: next(), dots: next() };
        let sizes = [part.wide, part.high, part.dots];
        let sound = part.x.is_finite() && part.y.is_finite() && sizes.iter().all(|n| n.is_finite() && *n > 0.0);
        sound.then_some(part)
    }
}

/// One encoded picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub id: u32,
    pub key: bool,
    pub fresh: bool,
    /// The computer's clock when the screen looked like this, in µs.
    pub at: u32,
    pub part: Option<Part>,
    /// It is one of those that go out while much moves. They have a decoder of
    /// their own.
    pub small: bool,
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
    /// Which showing it is of; 0 from a computer that does not say.
    pub showing: u16,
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
        out.put_u16(self.showing);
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
            showing: two(28),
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
        let data = match picture.part {
            None => picture.data.clone(),
            Some(part) => {
                let mut data = BytesMut::with_capacity(Part::SIZE + picture.data.len());
                part.put(&mut data);
                data.extend_from_slice(&picture.data);
                data.freeze()
            }
        };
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
            flags: u8::from(picture.key) * KEY
                | u8::from(picture.fresh) * FRESH
                | u8::from(picture.part.is_some()) * PART
                | u8::from(picture.small) * SMALL,
            frame: picture.id,
            index: 0,
            count: count as u16,
            parity: parity as u16,
            size: data.len() as u32,
            at: picture.at,
            seq: 0,
            sent: 0,
            showing: 0,
        };
        Self { head, pieces }
    }

    pub fn of(mut self, showing: u16) -> Self {
        self.head.showing = showing;
        self
    }

    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    /// Of these the picture itself is, without parity.
    pub fn count(&self) -> usize {
        usize::from(self.head.count)
    }

    /// Of the picture, in bytes.
    pub fn size(&self) -> usize {
        self.head.size as usize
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
    /// The last one that the computer said was all sent, and when it did.
    over: Option<(u32, u64)>,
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
        // Until now all that was known of it is that it is missing.
        if partial.pieces.is_empty() {
            (partial.head, partial.pieces) = (head, vec![None; whole]);
        }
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
            let Some(mut data) = self.partial.get_mut(&next).and_then(Partial::whole) else { break };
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
                part: if head.flags & PART == 0 { None } else { Part::take(&mut data) },
                small: head.flags & SMALL != 0,
                data,
            });
        }
        let _ = now;
        out
    }

    /// All of this picture was sent, and of those before it. What is not here
    /// by now is lost: without a word of it only the next one would tell.
    pub fn over(&mut self, frame: u32, now: u64) {
        if self.over.is_none_or(|(last, _)| older(last, frame)) {
            self.over = Some((frame, now));
        }
    }

    /// The way was cut: whatever was on it is lost.
    pub fn restart(&mut self) {
        self.lost = Some(0);
    }

    /// What is missing by now. `rtt` in µs. To be called every few
    /// milliseconds.
    pub fn wants(&mut self, now: u64, rtt: u64) -> Vec<Wants> {
        let again = (rtt + rtt / 4).max(8_000);
        let Some((top, high)) = self.top else {
            // Not one piece of the first came.
            let sent = self.over.is_some_and(|(_, at)| now.saturating_sub(at) > REORDER);
            let due = self.lost.is_none_or(|at| now.saturating_sub(at) > again.max(40_000));
            if sent && due {
                self.lost = Some(now);
                return vec![Wants::Fresh];
            }
            return Vec::new();
        };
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
        let over = self.over;
        let ended = |id: u32| over.is_some_and(|(last, at)| older(id, last) || (id == last && now.saturating_sub(at) > REORDER));
        // Frames of which not one piece came are asked for whole.
        if let (Some(next), false) = (self.next, lost) {
            let end = over.map(|(last, _)| last.wrapping_add(1)).filter(|end| older(top, *end)).unwrap_or(top);
            let gap = if older(end, next) { 0 } else { end.wrapping_sub(next) };
            for id in (0..gap.min(8)).map(|i| next.wrapping_add(i)) {
                let after = self.partial.range(id..).next().map(|(_, p)| p.first);
                let due = ended(id) || after.is_some_and(|at| now.saturating_sub(at) > REORDER);
                if due && !self.partial.contains_key(&id) {
                    self.partial.insert(
                        id,
                        Partial {
                            head: Head { flags: 0, frame: id, index: 0, count: 1, parity: 0, size: u32::MAX, at: 0, seq: 0, sent: 0, showing: 0 },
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
            let whole = *id != top || ended(*id);
            let quiet = now.saturating_sub(partial.last) > REORDER;
            if (!whole && !quiet) || partial.asked.is_some_and(|at| now.saturating_sub(at) < again) {
                continue;
            }
            if partial.pieces.is_empty() {
                partial.asked = Some(now);
                out.push(Wants::Pieces(*id, Vec::new()));
                continue;
            }
            let count = usize::from(partial.head.count);
            // The end may still be on its way; when it is late it is lost.
            let until = if !whole && now.saturating_sub(partial.last) < again { usize::from(high).min(count) } else { count };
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
        Picture { id, key: id == 0, fresh: false, at: id * 16_000, part: None, small: id % 2 == 1, data: data.into() }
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
    fn a_picture_brings_the_part_it_shows() {
        let mut join = Join::default();
        let part = Part { x: -12.5, y: 0.0, wide: 512.5, high: 851.0, dots: 1.95 };
        for (id, size, lost) in [(0, 5000, 3), (1, 1, 0), (2, 980, 0)] {
            let picture = Picture { part: Some(part), ..picture(id, size) };
            assert_eq!(send(&mut join, &Cut::new(&picture, 1000, Some(5)), 0, &[lost]), [picture]);
        }
        // Without a size it would be nowhere.
        for part in [Part { wide: 0.0, ..part }, Part { dots: f32::NAN, ..part }, Part { x: f32::INFINITY, ..part }] {
            let mut join = Join::default();
            let picture = Picture { part: Some(part), ..picture(0, 50) };
            assert_eq!(send(&mut join, &Cut::new(&picture, 1000, None), 0, &[]), [Picture { part: None, ..picture }]);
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
    fn what_is_lost_at_the_end_is_known_at_once() {
        let mut join = Join::default();
        send(&mut join, &Cut::new(&picture(0, 100), 1000, None), 0, &[]);
        let one = Cut::new(&picture(1, 5000), 1000, None);
        assert!(send(&mut join, &one, 10_000, &[4]).is_empty());
        assert_eq!(join.wants(15_000, 100_000), [], "it may still be on its way");
        join.over(1, 15_000);
        assert_eq!(join.wants(16_000, 100_000), [], "it may have been overtaken");
        assert_eq!(join.wants(20_000, 100_000), [Wants::Pieces(1, vec![4])]);
        assert_eq!(join.take(&one.datagram(4, 9, 0, true).unwrap(), 121_000).len(), 1);

        // Not one piece of the next comes, and nothing after it.
        join.over(2, 200_000);
        join.over(2, 208_000);
        assert_eq!(join.wants(205_000, 100_000), [Wants::Pieces(2, vec![])]);
        let two = picture(2, 700);
        assert_eq!(join.take(&Cut::new(&two, 1000, None).datagram(0, 11, 0, true).unwrap(), 306_000), [two]);
        // All is here.
        join.over(1, 310_000);
        assert_eq!(join.wants(400_000, 100_000), []);
        assert_eq!(join.wants(900_000, 100_000), []);

        // Nothing was ever there.
        let mut join = Join::default();
        assert_eq!(join.wants(900_000, 20_000), []);
        join.over(0, 900_000);
        assert_eq!(join.wants(905_000, 20_000), [Wants::Fresh]);
        assert_eq!(join.wants(920_000, 20_000), [], "it needs a round trip");
        assert_eq!(join.wants(950_000, 20_000), [Wants::Fresh]);
    }

    #[test]
    fn after_a_cut_only_a_new_start_helps() {
        let mut join = Join::default();
        send(&mut join, &Cut::new(&picture(0, 100), 1000, None), 0, &[]);
        join.restart();
        assert_eq!(join.wants(4_000_000, 20_000), [Wants::Fresh]);
        assert_eq!(join.wants(4_020_000, 20_000), []);
        assert!(send(&mut join, &Cut::new(&picture(1, 100), 1000, None), 4_021_000, &[]).is_empty(), "of before");
        // The word may get lost as anything else.
        assert_eq!(join.wants(4_050_000, 20_000), [Wants::Fresh]);
        let fresh = Picture { fresh: true, ..picture(9, 3000) };
        assert_eq!(send(&mut join, &Cut::new(&fresh, 1000, None), 4_060_000, &[]), [fresh]);
        assert_eq!(join.wants(4_200_000, 20_000), []);
    }

    #[test]
    fn nonsense_is_left_alone() {
        let mut join = Join::default();
        for bad in [&b""[..], &[1; 30], &[255; 400], &[1; 400]] {
            assert!(join.take(&Bytes::copy_from_slice(bad), 0).is_empty());
        }
    }
}
