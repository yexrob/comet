//! How much the way to the phone carries: as much as does not make a queue.
//! The picture's bitrate follows it, and so does what QUIC lets out.

use std::{
    any::Any,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use quinn::congestion::{Controller, ControllerFactory, Cubic, CubicConfig};
use quinn_proto::RttEstimator;

const LEAST: f64 = 400_000.0;
const MOST: f64 = 80_000_000.0;
const FIRST: f64 = 10_000_000.0;
/// A queue this long is felt under the finger.
const QUEUE: f64 = 18_000.0;

/// What the phone saw of the datagrams since the start: a report may get lost
/// itself, and the next one makes up for it. The counts run over.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Report {
    /// The highest number that came, how many did, and how many bytes.
    pub top: u32,
    pub came: u32,
    pub bytes: u32,
    /// The phone's clock, and how much longer than the quickest the last
    /// datagrams took, in µs.
    pub time: u32,
    pub queue: u32,
}

#[derive(Debug)]
pub struct Rate {
    now: f64,
    /// Doubling until the first queue.
    starting: bool,
    held: u64,
    last: Option<Report>,
    /// What came through the last time there was a queue.
    fits: f64,
    pub loss: f64,
}

impl Default for Rate {
    fn default() -> Self {
        Self { now: FIRST, starting: true, held: 0, last: None, fits: 0.0, loss: 0.0 }
    }
}

impl Rate {
    /// Begins with what the way carried the last time, in bits: a little
    /// less, as it may be another by now. Too much makes a queue of seconds,
    /// where too little is soon made up for: that is why there is an end to it.
    pub fn from(last: Option<u32>) -> Self {
        let now = last.map_or(FIRST, |bits| (f64::from(bits) * 0.9).clamp(LEAST, FIRST * 2.0));
        Self { now, ..Self::default() }
    }

    pub fn bits(&self) -> u32 {
        self.now as u32
    }

    /// Of which this is for the picture: parity and heads take their part.
    pub fn picture(&self) -> u32 {
        let part = match self.share() {
            None => 0.92,
            Some(share) => 0.92 * share as f64 / (share + 1) as f64,
        };
        (self.now * part) as u32
    }

    /// `now` in µs.
    pub fn hear(&mut self, report: &Report, now: u64) {
        let Some(last) = self.last.replace(*report) else { return };
        let count = report.came.wrapping_sub(last.came);
        let span = report.time.wrapping_sub(last.time);
        // One that was overtaken by a later one.
        if count == 0 || count > u32::MAX / 2 || span == 0 || span > u32::MAX / 2 {
            return;
        }
        let sent = report.top.wrapping_sub(last.top).max(count);
        let lost = 1.0 - f64::from(count) / f64::from(sent);
        // Of a few datagrams one lost is much: a second or so is looked at.
        self.loss += (lost - self.loss) * (f64::from(sent) / 400.0).min(0.3);
        let came = f64::from(report.bytes.wrapping_sub(last.bytes)) * 8e6 / f64::from(span);
        let full = came > self.now * 0.5 || f64::from(report.queue) > QUEUE * 4.0;
        if f64::from(report.queue) > QUEUE && now >= self.held {
            // What came through while there was a queue is what fits. One
            // look may catch a pause.
            let fits = if full { came.max(self.fits * 0.8) } else { self.now };
            // The longer the queue, the more room it needs to go away.
            let drain = (f64::from(report.queue) / 600_000.0).min(0.55);
            self.fits = fits;
            self.now = (fits * (0.88 - drain)).clamp(LEAST, MOST);
            self.starting = false;
            // Until the queue is gone it says nothing new.
            self.held = now + 120_000 + u64::from(report.queue).min(600_000);
        } else if self.loss > 0.12 && now >= self.held {
            self.now = (self.now * (1.0 - self.loss / 2.0)).max(LEAST);
            self.starting = false;
            self.held = now + 250_000;
        } else if f64::from(report.queue) < QUEUE / 3.0 && full && now >= self.held {
            let grow = match () {
                () if self.starting => 1.0,
                // Back to what is known to fit.
                () if self.now < self.fits * 0.85 => 2.5,
                () => 0.1,
            };
            // Per second, whatever the reports' pace is.
            self.now = (self.now * (1.0 + grow * f64::from(span.min(200_000)) / 1e6)).min(MOST);
        }
    }

    /// One parity piece for so many: none while nothing gets lost.
    pub fn share(&self) -> Option<usize> {
        match self.loss {
            l if l < 0.002 => None,
            l if l < 0.02 => Some(12),
            l if l < 0.06 => Some(6),
            _ => Some(4),
        }
    }
}

/// The bits per second QUIC may send, shared with its controller. Zero while
/// no screen is shown: then it does what it always does.
pub(crate) type Allowed = Arc<AtomicU64>;
/// On the phone, while a screen is shown: what a finger does is little, and
/// goes out though the way lost all that went before.
pub(crate) const FINGER: u64 = 1;
/// The least it lets out before it waits for answers, in bytes.
const SOME: u64 = 48_000;

/// Lets out what [`Rate`] found, however many datagrams get lost: that loss
/// says nothing about a queue, and a halved window would stop the picture.
#[derive(Debug, Clone)]
struct Steady {
    usual: Box<Cubic>,
    allowed: Allowed,
    /// Seconds.
    rtt: f64,
}

pub(crate) struct SteadyConfig(pub Allowed);

impl ControllerFactory for SteadyConfig {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Steady {
            usual: Box::new(Cubic::new(Arc::new(CubicConfig::default()), now, mtu)),
            allowed: self.0.clone(),
            rtt: 0.05,
        })
    }
}

impl Controller for Steady {
    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, app_limited: bool, rtt: &RttEstimator) {
        self.rtt = rtt.get().as_secs_f64();
        self.usual.on_ack(now, sent, bytes, app_limited, rtt);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, persistent: bool, lost: u64) {
        self.usual.on_congestion_event(now, sent, persistent, lost);
    }

    fn on_mtu_update(&mut self, mtu: u16) {
        self.usual.on_mtu_update(mtu);
    }

    fn window(&self) -> u64 {
        match self.allowed.load(Ordering::Relaxed) {
            0 => self.usual.window(),
            FINGER => self.usual.window().max(SOME),
            // A picture goes out quicker than the mean: it is waited for.
            bits => ((bits as f64 / 8.0 * (self.rtt + 0.02) * 2.0) as u64).max(SOME),
        }
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.usual.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A way that carries `fits` bits and queues the rest, with `lost` gone.
    fn run(fits: f64, lost: f64, seconds: f64) -> (Rate, f64) {
        let (mut rate, mut queue, mut worst, mut report) = (Rate::default(), 0.0_f64, 0.0_f64, Report::default());
        for step in 0..(seconds / 0.05) as u64 {
            let sent = f64::from(rate.bits()) * 0.05;
            queue = (queue + sent - fits * 0.05).max(0.0);
            let packets = (sent / 9600.0) as u32;
            report.top += packets;
            report.came += (f64::from(packets) * (1.0 - lost)) as u32;
            let delay = queue / fits * 1e6;
            if step > 100 {
                worst = worst.max(delay);
            }
            report.bytes = report.bytes.wrapping_add((if queue > 0.0 { fits * 0.05 } else { sent } / 8.0) as u32);
            report.time += 50_000;
            report.queue = delay as u32;
            rate.hear(&report, step * 50_000);
        }
        (rate, worst)
    }

    #[test]
    fn it_finds_what_the_way_carries() {
        for fits in [2e6, 8e6, 30e6] {
            let (rate, worst) = run(fits, 0.0, 20.0);
            let share = f64::from(rate.bits()) / fits;
            assert!((0.7..1.15).contains(&share), "{share} of {fits}");
            assert!(worst < 60_000.0, "a queue of {worst} µs at {fits}");
        }
    }

    #[test]
    fn it_begins_with_what_is_known() {
        assert_eq!(Rate::from(None).bits(), 10_000_000);
        assert_eq!(Rate::from(Some(2_000_000)).bits(), 1_800_000);
        // Whatever it was told: no less than works, no more than a guess is
        // worth.
        assert_eq!(Rate::from(Some(0)).bits(), 400_000);
        assert_eq!(Rate::from(Some(u32::MAX)).bits(), 20_000_000);
    }

    #[test]
    fn losses_that_are_not_a_queue_cost_parity_and_not_much_else() {
        let (rate, _) = run(20e6, 0.03, 20.0);
        assert!(rate.bits() > 13_000_000, "{}", rate.bits());
        assert_eq!(rate.share(), Some(6));
    }
}
