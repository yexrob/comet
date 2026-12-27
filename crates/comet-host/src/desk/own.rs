//! A display of the phone's own, in its shape. It is there for as long as
//! the phone looks at it. macOS has no public way to make one: its classes
//! are asked for by name, and where they are missing there is no display.
//!
//! This program starts itself once more for each: macOS never tells the one
//! that made a display which modes that has, and once its mode was changed it
//! is gone only when that program is.

use std::{
    ffi::CStr,
    io::{BufRead, BufReader, Write, copy, sink, stdin, stdout},
    process::{Child, Command, Stdio},
    ptr::null_mut,
    sync::mpsc::channel,
    thread::sleep,
    time::{Duration, Instant},
};

use comet_link::wire::Area;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGSize};
use objc2_core_graphics::{
    CGBeginDisplayConfiguration, CGCompleteDisplayConfiguration, CGConfigureDisplayOrigin, CGConfigureDisplayWithDisplayMode,
    CGConfigureOption, CGDisplayBounds, CGDisplayCopyAllDisplayModes, CGDisplayMode, CGDisplayModelNumber, CGDisplaySerialNumber,
    CGDisplayVendorNumber, CGError, CGGetActiveDisplayList, CGGetOnlineDisplayList, kCGDisplayShowDuplicateLowResolutionModes,
};
use objc2_foundation::{NSArray, NSString};

use super::eyes::pixels;

/// What this program is started with to be the one that holds a display.
const HOLDS: &str = "--phone-display";
/// macOS takes a moment to have a new display among the others.
const MOST: Duration = Duration::from_secs(4);
/// One that was let go is there for a moment longer.
const GONE: Duration = Duration::from_millis(2500);
/// So long it stays when the program that made it is gone.
const LINGERS: Duration = Duration::from_millis(1500);
/// macOS takes no display with two pixels for each point for a desktop whose
/// shorter side is less than about 526 points.
const LEAST: f64 = 540.0;
/// About as wide as a phone, in millimetres. It says how big text should be.
const WIDE: f64 = 64.0;
/// What macOS knows them by.
const VENDOR: u32 = 0x434d;
const MODEL: u32 = 0x5450;

pub struct Own {
    pub id: u32,
    /// Different for those that are there at the same time.
    pub serial: u32,
    pub place: Area,
    /// The display is gone when this is.
    holder: Child,
    /// This program ends, and the windows are still about to leave it.
    lingers: bool,
}

impl Drop for Own {
    fn drop(&mut self) {
        if !self.lingers {
            let _ = self.holder.kill();
            let _ = self.holder.wait();
        }
    }
}

/// Whether a display is one of these.
pub fn is_own(id: u32) -> bool {
    (CGDisplayVendorNumber(id), CGDisplayModelNumber(id)) == (VENDOR, MODEL)
}

impl Own {
    /// Whether it is still as it was made: a Mac that sleeps may forget it.
    pub fn is_there(&self) -> bool {
        place(self.id) == self.place && pixels(self.id).0 == (2.0 * self.place.wide) as u32
    }

    /// Lets go of it. It is there for a moment longer.
    pub fn lets_go(mut self) {
        self.lingers = true;
        drop(self.holder.stdin.take());
    }

    /// Gives it this height, and its place. Blocks until it is so.
    fn takes(&mut self, high: u32, until: Instant) -> bool {
        let wide = self.place.wide as u32;
        let mut asked = false;
        while Instant::now() < until {
            let place = place(self.id);
            let is_there = (place.wide, place.high, pixels(self.id).0) == (f64::from(wide), f64::from(high), 2 * wide);
            if is_there && asked {
                self.place = place;
                return true;
            }
            // The one that made it does not know its modes, and they come a
            // moment later.
            if !asked && let Some(mode) = sharp(self.id, (wide, high)) {
                asked = arrange(self.id, &mode, corner(&others(self.id)));
            }
            sleep(Duration::from_millis(30));
        }
        log::warn!("own: the display is {:?} with {:?} pixels, not {wide} by {high}", place(self.id), pixels(self.id));
        false
    }
}

fn class(name: &CStr) -> Option<&'static AnyClass> {
    let class = AnyClass::get(name);
    if class.is_none() {
        log::warn!("own: this macOS has no {}", name.to_string_lossy());
    }
    class
}

fn place(id: u32) -> Area {
    let bounds = CGDisplayBounds(id);
    Area { x: bounds.origin.x, y: bounds.origin.y, wide: bounds.size.width, high: bounds.size.height }
}

fn others(own: u32) -> Vec<Area> {
    let (mut ids, mut count) = ([0_u32; 32], 0);
    // SAFETY: room for as many as said.
    unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    ids[..(count as usize).min(ids.len())].iter().filter(|id| **id != own).map(|id| place(*id)).collect()
}

/// Whether one with this number is there still.
fn stays(serial: u32) -> bool {
    let (mut ids, mut count) = ([0_u32; 32], 0);
    // SAFETY: room for as many as said.
    unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    ids[..(count as usize).min(ids.len())].iter().any(|id| is_own(*id) && CGDisplaySerialNumber(*id) == serial)
}

/// A corner that only touches the others there: a pointer at the edge of a
/// display does not get lost on one that nobody sees.
fn corner(others: &[Area]) -> (i32, i32) {
    let far = others.iter().max_by(|a, b| (a.x + a.wide).total_cmp(&(b.x + b.wide)));
    far.map_or((0, 0), |far| ((far.x + far.wide) as i32, (far.y + far.high) as i32))
}

/// The mode with two pixels for each point.
fn sharp(id: u32, (wide, high): (u32, u32)) -> Option<CFRetained<CGDisplayMode>> {
    // SAFETY: a name that never changes, and a list of modes, says the system.
    let modes = unsafe {
        let also = CFDictionary::<CFString, CFType>::from_slices(
            &[kCGDisplayShowDuplicateLowResolutionModes],
            &[CFBoolean::new(true).as_ref()],
        );
        CFRetained::cast_unchecked::<CFArray<CGDisplayMode>>(CGDisplayCopyAllDisplayModes(id, Some(also.as_opaque()))?)
    };
    modes.iter().find(|mode| {
        let mode = Some(&**mode);
        (CGDisplayMode::width(mode), CGDisplayMode::height(mode)) == (wide as usize, high as usize)
            && CGDisplayMode::pixel_width(mode) == 2 * wide as usize
    })
}

/// Has the sharp mode and its place taken. It asks for both at once: each
/// change makes all displays blink.
fn arrange(id: u32, mode: &CGDisplayMode, (x, y): (i32, i32)) -> bool {
    let mut change = null_mut();
    // SAFETY: a change that is begun, filled in and completed here.
    unsafe {
        if CGBeginDisplayConfiguration(&mut change) != CGError::Success {
            return false;
        }
        CGConfigureDisplayWithDisplayMode(change, id, Some(mode), None);
        CGConfigureDisplayOrigin(change, id, x, y);
        CGCompleteDisplayConfiguration(change, CGConfigureOption::ForAppOnly) == CGError::Success
    }
}

/// The display, and what keeps it.
type Made = (u32, Retained<AnyObject>, DispatchRetained<DispatchQueue>);

fn made(wide: u32, high: u32, short: u32, serial: u32) -> Option<Made> {
    let queue = DispatchQueue::new("comet.own", None);
    // SAFETY: the classes are there, and take what these methods are given:
    // their own runtime says so.
    unsafe {
        let about: Retained<AnyObject> = msg_send![class(c"CGVirtualDisplayDescriptor")?, new];
        let _: () = msg_send![&*about, setQueue: &*queue];
        let _: () = msg_send![&*about, setName: &*NSString::from_str("Comet")];
        let _: () = msg_send![&*about, setMaxPixelsWide: 2 * wide];
        let _: () = msg_send![&*about, setMaxPixelsHigh: 2 * high];
        let size = CGSize::new(WIDE, WIDE * f64::from(high) / f64::from(wide));
        let _: () = msg_send![&*about, setSizeInMillimeters: size];
        // The same each time, so that macOS knows it again.
        let _: () = msg_send![&*about, setVendorID: VENDOR];
        let _: () = msg_send![&*about, setProductID: MODEL];
        let _: () = msg_send![&*about, setSerialNum: serial];
        let new: Allocated<AnyObject> = msg_send![class(c"CGVirtualDisplay")?, alloc];
        let made: Option<Retained<AnyObject>> = msg_send![new, initWithDescriptor: &*about];
        let made = made?;
        let mut modes = Vec::new();
        for high in [high, short] {
            let mode: Allocated<AnyObject> = msg_send![class(c"CGVirtualDisplayMode")?, alloc];
            let mode: Option<Retained<AnyObject>> = msg_send![mode, initWithWidth: wide, height: high, refreshRate: 60.0_f64];
            modes.push(mode?);
        }
        let settings: Retained<AnyObject> = msg_send![class(c"CGVirtualDisplaySettings")?, new];
        let _: () = msg_send![&*settings, setHiDPI: 1_u32];
        let _: () = msg_send![&*settings, setModes: &*NSArray::from_retained_slice(&modes)];
        let taken: bool = msg_send![&*made, applySettings: &*settings];
        let id: u32 = msg_send![&*made, displayID];
        (taken && id != 0).then_some((id, made, queue))
    }
}

/// To be called before this program does anything else. If it was started to
/// hold a display it does that, until the one that started it is done with it
/// or gone itself, and does not return.
pub fn hold() {
    let args: Vec<_> = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect();
    let [_, holds, numbers @ ..] = &args[..] else { return };
    if holds != HOLDS {
        return;
    }
    let numbers: Vec<u32> = numbers.iter().filter_map(|n| n.parse().ok()).collect();
    let made = if let [wide, high, short, serial] = numbers[..] { made(wide, high, short, serial) } else { None };
    let _ = writeln!(stdout(), "{}", made.as_ref().map_or(0, |made| made.0));
    if made.is_some() {
        let _ = copy(&mut stdin(), &mut sink());
        // Windows that filled it take a moment to leave: else macOS would
        // have them fill another display.
        sleep(LINGERS);
    }
    std::process::exit(0);
}

/// Makes one of this size, in points, that ends over the lower `under` of
/// that. Blocks until it can be used.
pub fn make((wide, high): (f64, f64), under: f64, serial: u32) -> Option<Own> {
    let (wide, high) = (wide.clamp(LEAST, 1400.0).round() as u32, high.clamp(LEAST, 3000.0).round() as u32);
    let less = (f64::from(high) - under.max(0.0)).max(LEAST).round() as u32;
    let until = Instant::now() + GONE;
    while stays(serial) && Instant::now() < until {
        sleep(Duration::from_millis(30));
    }
    let until = Instant::now() + MOST;
    let holder = Command::new(std::env::current_exe().ok()?)
        .arg(HOLDS)
        .args([wide, high, less, serial].map(|n| n.to_string()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let holder = holder.inspect_err(|error| log::warn!("own: {error}")).ok()?;
    let mut own = Own { id: 0, serial, place: Area { wide: f64::from(wide), ..Area::default() }, holder, lingers: false };
    let mut says = BufReader::new(own.holder.stdout.take()?);
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = says.read_line(&mut line);
        let _ = tell.send(line.trim().parse().unwrap_or(0));
    });
    let id = told.recv_timeout(MOST).unwrap_or(0_u32);
    if id == 0 {
        log::warn!("own: macOS makes no display of {wide} by {high}");
        return None;
    }
    own.id = id;
    own.takes(less, until).then_some(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_touches_the_others_only_at_a_corner() {
        let area = |x, y, wide, high| Area { x, y, wide, high };
        assert_eq!(corner(&[area(0.0, 0.0, 1920.0, 1080.0)]), (1920, 1080));
        assert_eq!(corner(&[area(0.0, 0.0, 1512.0, 982.0), area(-1920.0, -98.0, 1920.0, 1080.0)]), (1512, 982));
    }
}
