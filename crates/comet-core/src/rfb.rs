//! The computer's screen, over RFB (RFC 6143): what macOS Screen Sharing and
//! every VNC server speak. It runs inside the SSH connection, so nothing of
//! it crosses the network in the clear.

use std::sync::{Arc, Mutex};

use aes::cipher::{BlockCipherEncrypt, KeyInit};
use flate2::{Decompress, FlushDecompress};
use md5::Digest;
use num_bigint::BigUint;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
};

use comet_link::wire::{DeskDoes, Look};

use crate::{Fault, Result, ssh::BoxPipe};

/// The largest side of a screen this accepts, so that a broken server cannot
/// ask for all the memory.
const MAX_SIDE: u16 = 16384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

/// The screen's pixels, as RGBA.
#[derive(Default)]
pub struct Screen {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
    /// What changed since the renderer last took it.
    pub damage: Vec<Rect>,
    /// Goes up when the size changes.
    pub generation: u64,
    pub cursor: Option<Cursor>,
    /// Updates received, for the frame rate shown.
    pub updates: u64,
    pub bytes: u64,
}

/// The pointer's picture, as RGBA.
#[derive(Clone, PartialEq, Eq)]
pub struct Cursor {
    pub width: u16,
    pub height: u16,
    pub hot: (u16, u16),
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScreenInput {
    /// Buttons: 1 left, 2 middle, 4 right, 8 wheel up, 16 wheel down. What
    /// sticks out of a window has places beyond its edges.
    Pointer {
        x: i32,
        y: i32,
        buttons: u8,
    },
    /// An X11 keysym.
    Key {
        down: bool,
        sym: u32,
    },
    Clipboard(String),
    /// A press and its release at a place, with one of the buttons.
    Tap { x: i32, y: i32, button: u8 },
    /// Typed text: so many characters deleted, then these typed.
    Type { gone: u32, text: String },
    /// Text that found no place is typed to whatever has the keyboard, or
    /// dropped. A paired computer only, as all that follow.
    Kept { goes: bool },
    /// How far the content is to move, in points.
    Wheel { dx: f32, dy: f32 },
    /// It goes on by itself, this fast at first, in points per millisecond.
    Fling { dx: f32, dy: f32 },
    /// It stops.
    Halt,
    /// Another of its displays.
    Show(u32),
    /// Something else to look at. What shows makes way to one side for what
    /// comes from the other: from the left with −1, from the right with 1.
    Look(Look, i8),
    /// Something that is only for a computer that lets one choose a window.
    Ask(DeskDoes),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenEvent {
    /// Pixels changed.
    Frame,
    Clipboard(String),
}

/// How to sign in to the screen. A Mac wants the account's name and password;
/// other servers only a password.
#[derive(Clone, Default)]
pub struct ScreenAuth {
    pub user: String,
    pub password: String,
}

const RAW: i32 = 0;
const COPY: i32 = 1;
const ZLIB: i32 = 6;
const ZRLE: i32 = 16;
const CURSOR: i32 = -239;
const SIZE: i32 = -223;

/// Connects, signs in and serves the screen until either side stops.
pub async fn serve(
    mut pipe: BoxPipe,
    auth: &ScreenAuth,
    screen: Arc<Mutex<Screen>>,
    mut input: mpsc::UnboundedReceiver<ScreenInput>,
    event: impl Fn(ScreenEvent) + Send + 'static,
) -> Result<()> {
    let (width, height) = sign_in(&mut pipe, auth).await?;
    screen.lock().unwrap().resize(width, height)?;

    let mut setup = Vec::new();
    // 32 bits a pixel, little-endian, red first: RGBA in memory.
    setup.extend([0, 0, 0, 0, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]);
    let encodings = [ZRLE, ZLIB, COPY, RAW, CURSOR, SIZE];
    setup.extend([2, 0, 0, encodings.len() as u8]);
    setup.extend(encodings.iter().flat_map(|e| e.to_be_bytes()));
    setup.extend(request(false, width, height));
    pipe.write_all(&setup).await?;

    let (read, mut write) = tokio::io::split(pipe);
    let (ask, mut asked) = mpsc::unbounded_channel::<[u8; 10]>();
    let reading = tokio::spawn(async move {
        let mut reader = Reader {
            read: tokio::io::BufReader::with_capacity(256 << 10, read),
            zlib: Decompress::new(true),
            zrle: Decompress::new(true),
            packed: Vec::new(),
            plain: Vec::new(),
            screen,
            ask,
        };
        loop {
            if let Some(heard) = reader.message().await? {
                event(heard);
            }
        }
    });
    let mut reading = AbortOnDrop(reading);
    loop {
        tokio::select! {
            end = &mut reading.0 => return end.unwrap_or(Err(Fault::Lost)),
            Some(request) = asked.recv() => write.write_all(&request).await?,
            next = input.recv() => {
                let Some(mut next) = next else { return Ok(()) };
                let mut out = Vec::new();
                // Moves that wait together are one move.
                while let Ok(after) = input.try_recv() {
                    let both_move = matches!(
                        (&next, &after),
                        (ScreenInput::Pointer { buttons: a, .. }, ScreenInput::Pointer { buttons: b, .. }) if a == b
                    );
                    if !both_move {
                        encode(&next, &mut out);
                    }
                    next = after;
                }
                encode(&next, &mut out);
                write.write_all(&out).await?;
            }
        }
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<Result<()>>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn request(incremental: bool, width: u16, height: u16) -> [u8; 10] {
    let ([a, b], [c, d]) = (width.to_be_bytes(), height.to_be_bytes());
    [3, u8::from(incremental), 0, 0, 0, 0, a, b, c, d]
}

fn encode(input: &ScreenInput, out: &mut Vec<u8>) {
    match input {
        ScreenInput::Pointer { x, y, buttons } => {
            out.extend([5, *buttons]);
            for side in [x, y] {
                out.extend(((*side).clamp(0, u16::MAX.into()) as u16).to_be_bytes());
            }
        }
        ScreenInput::Key { down, sym } => {
            out.extend([4, u8::from(*down), 0, 0]);
            out.extend(sym.to_be_bytes());
        }
        ScreenInput::Tap { x, y, button } => {
            for buttons in [*button, 0] {
                encode(&ScreenInput::Pointer { x: *x, y: *y, buttons }, out);
            }
        }
        ScreenInput::Type { gone, text } => {
            for sym in strokes(*gone, text) {
                encode(&ScreenInput::Key { down: true, sym }, out);
                encode(&ScreenInput::Key { down: false, sym }, out);
            }
        }
        ScreenInput::Kept { .. }
        | ScreenInput::Wheel { .. }
        | ScreenInput::Fling { .. }
        | ScreenInput::Halt
        | ScreenInput::Show(_)
        | ScreenInput::Look(..)
        | ScreenInput::Ask(_) => {}
        ScreenInput::Clipboard(text) => {
            // The protocol's clipboard is Latin-1.
            let text: Vec<u8> = text
                .chars()
                .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
                .collect();
            out.extend([6, 0, 0, 0]);
            out.extend((text.len() as u32).to_be_bytes());
            out.extend(text);
        }
    }
}

/// Text types as keysyms: Latin-1 as itself, everything else from Unicode.
pub fn keysym(c: char) -> u32 {
    match c {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        '\u{8}' | '\u{7f}' => 0xff08,
        '\u{1b}' => 0xff1b,
        ' '..='~' | '\u{a0}'..='\u{ff}' => u32::from(c),
        _ => 0x0100_0000 | u32::from(c),
    }
}

/// The keys for so many characters deleted, and then these typed.
pub fn strokes(gone: u32, text: &str) -> impl Iterator<Item = u32> {
    std::iter::repeat_n(keysym('\u{8}'), gone as usize).chain(text.chars().map(keysym))
}

async fn sign_in(pipe: &mut BoxPipe, auth: &ScreenAuth) -> Result<(u16, u16)> {
    let mut version = [0; 12];
    pipe.read_exact(&mut version).await?;
    if !version.starts_with(b"RFB 003.") {
        return Err(Fault::Remote("not a screen sharing server".into()));
    }
    // 003.889 is Apple's 003.008.
    if version[8..11] < b"007"[..] {
        return Err(Fault::Remote("the screen sharing server is too old".into()));
    }
    pipe.write_all(b"RFB 003.008\n").await?;
    let count = pipe.read_u8().await?;
    if count == 0 {
        return Err(Fault::Remote(reason(pipe).await?));
    }
    let mut kinds = vec![0; usize::from(count)];
    pipe.read_exact(&mut kinds).await?;
    let kind = [30, 2, 1]
        .into_iter()
        .find(|kind| kinds.contains(kind) && (*kind != 30 || !auth.user.is_empty()))
        .ok_or_else(|| {
            Fault::Remote(format!("the screen wants a sign-in Comet cannot do ({kinds:?})"))
        })?;
    pipe.write_all(&[kind]).await?;
    match kind {
        30 => apple(pipe, auth).await?,
        2 => {
            let mut challenge = [0; 16];
            pipe.read_exact(&mut challenge).await?;
            pipe.write_all(&vnc_answer(challenge, &auth.password)).await?;
        }
        _ => {}
    }
    if pipe.read_u32().await? != 0 {
        return Err(Fault::AuthRefused);
    }
    pipe.write_all(&[1]).await?;
    let mut init = [0; 24];
    pipe.read_exact(&mut init).await?;
    let name = u32::from_be_bytes([init[20], init[21], init[22], init[23]]);
    if name > 4096 {
        return Err(Fault::Remote("not a screen sharing server".into()));
    }
    pipe.read_exact(&mut vec![0; name as usize]).await?;
    Ok((
        u16::from_be_bytes([init[0], init[1]]),
        u16::from_be_bytes([init[2], init[3]]),
    ))
}

async fn reason(pipe: &mut BoxPipe) -> Result<String> {
    let length = pipe.read_u32().await?.min(4096);
    let mut text = vec![0; length as usize];
    pipe.read_exact(&mut text).await?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// Security type 30, Apple's: Diffie-Hellman agrees on a key, and the name
/// and password go encrypted with it.
async fn apple(pipe: &mut BoxPipe, auth: &ScreenAuth) -> Result<()> {
    let generator = pipe.read_u16().await?;
    let length = usize::from(pipe.read_u16().await?);
    if !(64..=1024).contains(&length) {
        return Err(Fault::Remote("the screen's sign-in is not understood".into()));
    }
    let mut prime = vec![0; length];
    pipe.read_exact(&mut prime).await?;
    let mut theirs = vec![0; length];
    pipe.read_exact(&mut theirs).await?;

    let mut random = vec![0; length + 128];
    getrandom::fill(&mut random).map_err(|e| Fault::Remote(e.to_string()))?;
    let (secret, filler) = random.split_at(length);
    let (sealed, public) = apple_answer(generator, &prime, &theirs, secret, filler, auth);
    pipe.write_all(&sealed).await?;
    pipe.write_all(&public).await?;
    Ok(())
}

fn apple_answer(
    generator: u16,
    prime: &[u8],
    theirs: &[u8],
    secret: &[u8],
    filler: &[u8],
    auth: &ScreenAuth,
) -> (Vec<u8>, Vec<u8>) {
    let length = prime.len();
    let prime = BigUint::from_bytes_be(prime);
    let secret = BigUint::from_bytes_be(secret);
    let padded = |n: BigUint| {
        let bytes = n.to_bytes_be();
        let mut out = vec![0; length - bytes.len()];
        out.extend(bytes);
        out
    };
    let public = padded(BigUint::from(generator).modpow(&secret, &prime));
    let shared = padded(BigUint::from_bytes_be(theirs).modpow(&secret, &prime));
    let key: [u8; 16] = md5::Md5::digest(&shared).into();

    // Each is up to 63 bytes and a zero; random bytes fill the rest.
    let mut credentials = filler[..128].to_vec();
    for (at, text) in [(0, &auth.user), (64, &auth.password)] {
        let text = &text.as_bytes()[..text.len().min(63)];
        credentials[at..at + text.len()].copy_from_slice(text);
        credentials[at + text.len()] = 0;
    }
    let cipher = aes::Aes128::new(&key.into());
    for block in credentials.chunks_exact_mut(16) {
        cipher.encrypt_block(block.try_into().expect("16 bytes"));
    }
    (credentials, public)
}

/// Security type 2: DES, with every byte of the key mirrored.
fn vnc_answer(mut challenge: [u8; 16], password: &str) -> [u8; 16] {
    let mut key = [0; 8];
    for (to, from) in key.iter_mut().zip(password.bytes()) {
        *to = from.reverse_bits();
    }
    let cipher = des::Des::new(&key.into());
    for block in challenge.chunks_exact_mut(8) {
        cipher.encrypt_block(block.try_into().expect("8 bytes"));
    }
    challenge
}

struct Reader<R> {
    read: R,
    /// Both streams last as long as the connection.
    zlib: Decompress,
    zrle: Decompress,
    packed: Vec<u8>,
    plain: Vec<u8>,
    screen: Arc<Mutex<Screen>>,
    ask: mpsc::UnboundedSender<[u8; 10]>,
}

impl<R: AsyncRead + Unpin> Reader<R> {
    async fn message(&mut self) -> Result<Option<ScreenEvent>> {
        match self.read.read_u8().await? {
            0 => {
                self.update().await?;
                Ok(Some(ScreenEvent::Frame))
            }
            1 => {
                let mut head = [0; 5];
                self.read.read_exact(&mut head).await?;
                let colors = u16::from_be_bytes([head[3], head[4]]);
                self.skip(u32::from(colors) * 6).await?;
                Ok(None)
            }
            2 => Ok(None),
            3 => {
                self.skip(3).await?;
                let length = self.read.read_u32().await?;
                if length > 1 << 20 {
                    self.skip(length).await?;
                    return Ok(None);
                }
                let mut text = vec![0; length as usize];
                self.read.read_exact(&mut text).await?;
                Ok(Some(ScreenEvent::Clipboard(
                    text.into_iter().map(char::from).collect(),
                )))
            }
            other => Err(Fault::Remote(format!("the screen sent message {other}"))),
        }
    }

    async fn skip(&mut self, count: u32) -> Result<()> {
        let mut rest = (&mut self.read).take(u64::from(count));
        tokio::io::copy(&mut rest, &mut tokio::io::sink()).await?;
        Ok(())
    }

    async fn update(&mut self) -> Result<()> {
        self.read.read_u8().await?;
        let count = self.read.read_u16().await?;
        // Ask for the next one now: the server prepares it while this one is
        // on its way, so a long round trip does not halve the frame rate.
        let (width, height) = {
            let screen = self.screen.lock().unwrap();
            (screen.width, screen.height)
        };
        let _ = self.ask.send(request(true, width, height));
        for _ in 0..count {
            let mut head = [0; 12];
            self.read.read_exact(&mut head).await?;
            let at = |i: usize| u16::from_be_bytes([head[i], head[i + 1]]);
            let rect = Rect {
                x: at(0),
                y: at(2),
                w: at(4),
                h: at(6),
            };
            let encoding = i32::from_be_bytes([head[8], head[9], head[10], head[11]]);
            match encoding {
                SIZE => {
                    self.screen.lock().unwrap().resize(rect.w, rect.h)?;
                    let _ = self.ask.send(request(false, rect.w, rect.h));
                    continue;
                }
                CURSOR => {
                    self.cursor(rect).await?;
                    continue;
                }
                _ => {}
            }
            self.screen.lock().unwrap().check(rect)?;
            let pixels = usize::from(rect.w) * usize::from(rect.h);
            match encoding {
                RAW => {
                    self.take(pixels * 4).await?;
                    self.screen.lock().unwrap().put(rect, &self.packed);
                }
                COPY => {
                    let x = self.read.read_u16().await?;
                    let y = self.read.read_u16().await?;
                    let mut screen = self.screen.lock().unwrap();
                    screen.check(Rect { x, y, ..rect })?;
                    screen.copy(x, y, rect);
                }
                ZLIB => {
                    let length = self.read.read_u32().await?;
                    self.take_packed(length).await?;
                    inflate(&mut self.zlib, &self.packed, &mut self.plain, pixels * 4)?;
                    if self.plain.len() < pixels * 4 {
                        return Err(garbled());
                    }
                    self.screen.lock().unwrap().put(rect, &self.plain);
                }
                ZRLE => {
                    let length = self.read.read_u32().await?;
                    self.take_packed(length).await?;
                    // A tile is never larger than its raw pixels and a palette.
                    let tiles = usize::from(rect.w).div_ceil(64) * usize::from(rect.h).div_ceil(64);
                    inflate(&mut self.zrle, &self.packed, &mut self.plain, pixels * 4 + tiles * 400)?;
                    let mut screen = self.screen.lock().unwrap();
                    zrle(&mut screen, rect, &self.plain).ok_or_else(garbled)?;
                }
                other => return Err(Fault::Remote(format!("the screen sent encoding {other}"))),
            }
            self.screen.lock().unwrap().damage(rect);
        }
        let mut screen = self.screen.lock().unwrap();
        screen.updates += 1;
        Ok(())
    }

    async fn take(&mut self, length: usize) -> Result<()> {
        self.packed.resize(length, 0);
        self.read.read_exact(&mut self.packed).await?;
        self.screen.lock().unwrap().bytes += length as u64;
        Ok(())
    }

    async fn take_packed(&mut self, length: u32) -> Result<()> {
        if length > 256 << 20 {
            return Err(garbled());
        }
        self.take(length as usize).await
    }

    async fn cursor(&mut self, rect: Rect) -> Result<()> {
        if rect.w > 512 || rect.h > 512 {
            return Err(garbled());
        }
        let (w, h) = (usize::from(rect.w), usize::from(rect.h));
        let stride = w.div_ceil(8);
        self.take(w * h * 4 + stride * h).await?;
        let (pixels, mask) = self.packed.split_at(w * h * 4);
        let mut pixels = pixels.to_vec();
        for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % w, i / w);
            let shown = mask[y * stride + x / 8] >> (7 - x % 8) & 1 == 1;
            // Premultiplied, as the renderer blends.
            if shown {
                pixel[3] = 255;
            } else {
                pixel.fill(0);
            }
        }
        self.screen.lock().unwrap().cursor = Some(Cursor {
            width: rect.w,
            height: rect.h,
            hot: (rect.x, rect.y),
            pixels,
        });
        Ok(())
    }
}

fn garbled() -> Fault {
    Fault::Remote("the screen sent something garbled".into())
}

/// Adds `packed` to a stream and writes what comes out to `out`, which can
/// hold `most` bytes.
fn inflate(stream: &mut Decompress, packed: &[u8], out: &mut Vec<u8>, most: usize) -> Result<()> {
    out.clear();
    // A few bytes spare: the stream may need room to notice it is done.
    out.reserve(most + 64);
    let start = stream.total_in();
    loop {
        let used = (stream.total_in() - start) as usize;
        let before = (used, out.len());
        stream
            .decompress_vec(&packed[used..], out, FlushDecompress::Sync)
            .map_err(|_| garbled())?;
        let used = (stream.total_in() - start) as usize;
        if used == packed.len() && out.len() < out.capacity() {
            return Ok(());
        }
        if (used, out.len()) == before {
            return if used == packed.len() { Ok(()) } else { Err(garbled()) };
        }
    }
}

impl Screen {
    fn resize(&mut self, width: u16, height: u16) -> Result<()> {
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return Err(garbled());
        }
        self.width = width;
        self.height = height;
        self.pixels = vec![0; usize::from(width) * usize::from(height) * 4];
        self.damage.clear();
        self.generation += 1;
        Ok(())
    }

    fn check(&self, rect: Rect) -> Result<()> {
        let inside = u32::from(rect.x) + u32::from(rect.w) <= u32::from(self.width)
            && u32::from(rect.y) + u32::from(rect.h) <= u32::from(self.height);
        if inside { Ok(()) } else { Err(garbled()) }
    }

    fn damage(&mut self, rect: Rect) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        // Many small uploads cost more than one of everything they cover.
        if self.damage.len() < 64 {
            self.damage.push(rect);
            return;
        }
        let all = self.damage.iter().fold(rect, |a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect {
                x,
                y,
                w: (a.x + a.w).max(b.x + b.w) - x,
                h: (a.y + a.h).max(b.y + b.h) - y,
            }
        });
        self.damage = vec![all];
    }

    fn row(&mut self, x: usize, y: usize, w: usize) -> &mut [u8] {
        let start = (y * usize::from(self.width) + x) * 4;
        &mut self.pixels[start..start + w * 4]
    }

    /// Copies pixels whose fourth byte means nothing.
    fn put(&mut self, rect: Rect, pixels: &[u8]) {
        let w = usize::from(rect.w);
        if w == 0 {
            return;
        }
        for (i, from) in pixels.chunks_exact(w * 4).take(rect.h.into()).enumerate() {
            let row = self.row(rect.x.into(), usize::from(rect.y) + i, w);
            row.copy_from_slice(from);
            for pixel in row.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
    }

    fn copy(&mut self, x: u16, y: u16, to: Rect) {
        let stride = usize::from(self.width) * 4;
        let length = usize::from(to.w) * 4;
        let mut row = |i: u16| {
            let from = usize::from(y + i) * stride + usize::from(x) * 4;
            let into = usize::from(to.y + i) * stride + usize::from(to.x) * 4;
            self.pixels.copy_within(from..from + length, into);
        };
        // The two may overlap: start from the side that moves away.
        if to.y > y {
            (0..to.h).rev().for_each(&mut row);
        } else {
            (0..to.h).for_each(&mut row);
        }
    }
}

/// Draws a ZRLE rectangle: 64 by 64 tiles, each packed its own way.
/// `None` when the data ends early or points outside a palette.
fn zrle(screen: &mut Screen, rect: Rect, mut data: &[u8]) -> Option<()> {
    fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (head, rest) = data.split_at_checked(n)?;
        *data = rest;
        Some(head)
    }
    fn color(data: &mut &[u8]) -> Option<[u8; 4]> {
        let c = take(data, 3)?;
        Some([c[0], c[1], c[2], 255])
    }
    fn run(data: &mut &[u8]) -> Option<usize> {
        let mut length = 1;
        loop {
            let byte = take(data, 1)?[0];
            length += usize::from(byte);
            if byte < 255 {
                return Some(length);
            }
        }
    }

    let mut tile = [[0_u8; 4]; 64 * 64];
    let (right, bottom) = (usize::from(rect.x + rect.w), usize::from(rect.y + rect.h));
    for y in (usize::from(rect.y)..bottom).step_by(64) {
        for x in (usize::from(rect.x)..right).step_by(64) {
            let (w, h) = ((right - x).min(64), (bottom - y).min(64));
            let tile = &mut tile[..w * h];
            let kind = take(&mut data, 1)?[0];
            match kind {
                0 => {
                    for (pixel, c) in tile.iter_mut().zip(take(&mut data, w * h * 3)?.chunks_exact(3)) {
                        *pixel = [c[0], c[1], c[2], 255];
                    }
                }
                1 => tile.fill(color(&mut data)?),
                2..=16 => {
                    let mut palette = [[0; 4]; 16];
                    for entry in &mut palette[..usize::from(kind)] {
                        *entry = color(&mut data)?;
                    }
                    let bits = match kind {
                        2 => 1,
                        3..=4 => 2,
                        _ => 4,
                    };
                    let stride = (w * bits).div_ceil(8);
                    for row in tile.chunks_exact_mut(w) {
                        let packed = take(&mut data, stride)?;
                        for (i, pixel) in row.iter_mut().enumerate() {
                            let bit = i * bits;
                            let index = packed[bit / 8] >> (8 - bits - bit % 8) & ((1 << bits) - 1);
                            *pixel = palette[usize::from(index)];
                        }
                    }
                }
                128 => {
                    let mut at = 0;
                    while at < tile.len() {
                        let c = color(&mut data)?;
                        let length = run(&mut data)?;
                        tile.get_mut(at..at + length)?.fill(c);
                        at += length;
                    }
                }
                130..=255 => {
                    let mut palette = [[0; 4]; 128];
                    let size = usize::from(kind - 128);
                    for entry in &mut palette[..size] {
                        *entry = color(&mut data)?;
                    }
                    let mut at = 0;
                    while at < tile.len() {
                        let index = take(&mut data, 1)?[0];
                        let length = if index & 128 != 0 { run(&mut data)? } else { 1 };
                        let c = palette[usize::from(index & 127)];
                        tile.get_mut(at..at + length)?.fill(c);
                        at += length;
                    }
                }
                _ => return None,
            }
            for (i, row) in tile.chunks_exact(w).enumerate() {
                screen.row(x, y + i, w).copy_from_slice(row.as_flattened());
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::ZlibEncoder};

    use super::*;

    fn auth() -> ScreenAuth {
        ScreenAuth {
            user: "ann".into(),
            password: "secret".into(),
        }
    }

    #[test]
    fn a_server_can_check_the_vnc_password() {
        let answer = vnc_answer(*b"0123456789abcdef", "secret");
        let key: Vec<u8> = b"secret\0\0".iter().map(|b| b.reverse_bits()).collect();
        let cipher = des::Des::new(key.as_slice().try_into().unwrap());
        use aes::cipher::BlockCipherDecrypt;
        let mut back = answer;
        for block in back.chunks_exact_mut(8) {
            cipher.decrypt_block(block.try_into().unwrap());
        }
        assert_eq!(&back, b"0123456789abcdef");
    }

    #[test]
    fn a_mac_can_read_the_credentials() {
        use aes::cipher::BlockCipherDecrypt;
        // Any odd modulus does for the arithmetic.
        let prime = [vec![0xff; 127], vec![0x61]].concat();
        let modulus = BigUint::from_bytes_be(&prime);
        let theirs_secret = BigUint::from(123_456_789_u32);
        let theirs = BigUint::from(5_u8).modpow(&theirs_secret, &modulus).to_bytes_be();
        let theirs = [vec![0; 128 - theirs.len()], theirs].concat();
        let (mut sealed, public) =
            apple_answer(5, &prime, &theirs, &[7; 128], &[9; 128], &auth());
        let shared = BigUint::from_bytes_be(&public).modpow(&theirs_secret, &modulus).to_bytes_be();
        let shared = [vec![0; 128 - shared.len()], shared].concat();
        let key: [u8; 16] = md5::Md5::digest(&shared).into();
        let cipher = aes::Aes128::new(&key.into());
        for block in sealed.chunks_exact_mut(16) {
            cipher.decrypt_block(block.try_into().unwrap());
        }
        assert!(sealed.starts_with(b"ann\0"));
        assert!(sealed[64..].starts_with(b"secret\0"));
    }

    fn deflate(stream: &mut ZlibEncoder<Vec<u8>>, bytes: &[u8]) -> Vec<u8> {
        stream.write_all(bytes).unwrap();
        stream.flush().unwrap();
        std::mem::take(stream.get_mut())
    }

    fn head(rect: [u16; 4], encoding: i32) -> Vec<u8> {
        let mut head: Vec<u8> = rect.iter().flat_map(|n| n.to_be_bytes()).collect();
        head.extend(encoding.to_be_bytes());
        head
    }

    #[tokio::test]
    async fn shows_what_a_server_draws() {
        let (ours, mut server) = tokio::io::duplex(1 << 20);
        let screen = Arc::new(Mutex::new(Screen::default()));
        let (input, inputs) = mpsc::unbounded_channel();
        let (frames, mut framed) = mpsc::unbounded_channel();
        let shown = screen.clone();
        let client = tokio::spawn(async move {
            serve(Box::new(ours), &auth(), shown, inputs, move |event| {
                let _ = frames.send(event);
            })
            .await
        });

        server.write_all(b"RFB 003.008\n").await.unwrap();
        server.read_exact(&mut [0; 12]).await.unwrap();
        server.write_all(&[1, 2]).await.unwrap();
        assert_eq!(server.read_u8().await.unwrap(), 2);
        server.write_all(&[3; 16]).await.unwrap();
        server.read_exact(&mut [0; 16]).await.unwrap();
        server.write_u32(0).await.unwrap();
        server.read_u8().await.unwrap();
        let mut init = [70_u16.to_be_bytes(), 2_u16.to_be_bytes()].concat();
        init.extend([0; 16]);
        init.extend(2_u32.to_be_bytes());
        init.extend(b"me");
        server.write_all(&init).await.unwrap();
        // Pixel format, encodings, the first request.
        server.read_exact(&mut vec![0; 20 + 4 + 6 * 4 + 10]).await.unwrap();

        let mut stream = ZlibEncoder::new(Vec::new(), Compression::fast());
        // Two tiles: a palette of two (one bit a pixel), and a run.
        let mut tiles = vec![2, 255, 0, 0, 0, 0, 255];
        tiles.extend([0b1000_0000, 0, 0, 0, 0, 0, 0, 0]);
        tiles.extend([0; 8]);
        tiles.extend([128, 0, 255, 0, 11]);
        let packed = deflate(&mut stream, &tiles);
        let mut update = vec![0, 0, 0, 3];
        update.extend(head([0, 0, 70, 2], ZRLE));
        update.extend((packed.len() as u32).to_be_bytes());
        update.extend(packed);
        update.extend(head([69, 1, 1, 1], RAW));
        update.extend([1, 2, 3, 0]);
        update.extend(head([1, 0, 2, 1], COPY));
        update.extend([0, 0, 0, 0]);
        server.write_all(&update).await.unwrap();
        assert_eq!(framed.recv().await, Some(ScreenEvent::Frame));
        {
            let screen = screen.lock().unwrap();
            let pixel = |x: usize, y: usize| &screen.pixels[(y * 70 + x) * 4..][..4];
            assert_eq!(pixel(0, 0), [0, 0, 255, 255]);
            assert_eq!(pixel(1, 0), [0, 0, 255, 255], "copied");
            assert_eq!(pixel(2, 0), [255, 0, 0, 255], "an overlapping copy");
            assert_eq!(pixel(64, 0), [0, 255, 0, 255]);
            assert_eq!(pixel(69, 1), [1, 2, 3, 255]);
            assert_eq!(screen.damage.len(), 3);
        }
        let mut next = [0; 10];
        server.read_exact(&mut next).await.unwrap();
        assert_eq!(next, request(true, 70, 2));

        // The stream continues over updates, and input goes out.
        let packed = deflate(&mut stream, &[1, 9, 9, 9, 1, 8, 8, 8]);
        let mut update = vec![0, 0, 0, 1];
        update.extend(head([0, 0, 70, 2], ZRLE));
        update.extend((packed.len() as u32).to_be_bytes());
        update.extend(packed);
        server.write_all(&update).await.unwrap();
        framed.recv().await.unwrap();
        assert_eq!(screen.lock().unwrap().pixels[..4], [9, 9, 9, 255]);
        server.read_exact(&mut next).await.unwrap();
        for x in 1..=3 {
            input.send(ScreenInput::Pointer { x, y: 0, buttons: 0 }).unwrap();
        }
        input.send(ScreenInput::Key { down: true, sym: keysym('你') }).unwrap();
        let mut sent = [0; 14];
        server.read_exact(&mut sent).await.unwrap();
        assert_eq!(sent, [5, 0, 0, 3, 0, 0, 4, 1, 0, 0, 1, 0, 0x4f, 0x60]);
        // What a paired computer does in one go is here one after the other.
        input.send(ScreenInput::Tap { x: 2, y: 1, button: 4 }).unwrap();
        input.send(ScreenInput::Type { gone: 1, text: "a".into() }).unwrap();
        let mut sent = [0; 12 + 4 * 8];
        server.read_exact(&mut sent).await.unwrap();
        assert_eq!(sent[..12], [5, 4, 0, 2, 0, 1, 5, 0, 0, 2, 0, 1]);
        let key = |down, sym: [u8; 2]| [4, down, 0, 0, 0, 0, sym[0], sym[1]];
        assert_eq!(sent[12..], [key(1, [0xff, 8]), key(0, [0xff, 8]), key(1, [0, 0x61]), key(0, [0, 0x61])].concat());

        // A rectangle outside the screen ends it, without harm.
        let mut update = vec![0, 0, 0, 1];
        update.extend(head([60, 0, 20, 1], RAW));
        server.write_all(&update).await.unwrap();
        assert_eq!(client.await.unwrap(), Err(garbled()));
    }

    #[test]
    fn a_tile_that_ends_early_is_refused() {
        let mut screen = Screen::default();
        screen.resize(8, 8).unwrap();
        let all = Rect { x: 0, y: 0, w: 8, h: 8 };
        assert_eq!(zrle(&mut screen, all, &[128, 1, 2, 3, 255, 0]), None, "runs past the tile");
        assert_eq!(zrle(&mut screen, all, &[0, 1, 2]), None);
    }
}
