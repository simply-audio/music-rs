//! Silence where a loopback client hands out nothing: on Windows, process
//! loopback delivers no buffer while none of the processes it hears plays,
//! and the tap of the default output must still deliver then (digital
//! silence, as endpoint loopback and macOS do). A stream of our own can't
//! keep it going, as it does for endpoint loopback: this process is the
//! one the tap leaves out.
//!
//! [`Quiet`] keeps the time the client last delivered and how far the
//! silence it made reaches; once nothing has come for [`GAP`], each look
//! owes the frames from there to now. Pure: tested off Windows.

use std::time::{Duration, Instant};

/// How long nothing may come before silence is made. Loopback delivers
/// every engine period (10 ms) while anything plays, so a gap of several
/// periods means nothing does.
pub(crate) const GAP: Duration = Duration::from_millis(40);

pub(crate) struct Quiet {
    rate: f64,
    /// When the client last delivered (or the stream started).
    heard: Instant,
    /// How far the timeline reaches: the last delivery, or the end of the
    /// silence made since.
    until: Instant,
}

impl Quiet {
    pub(crate) fn new(rate: u32, now: Instant) -> Quiet {
        Quiet { rate: rate.max(1) as f64, heard: now, until: now }
    }

    /// The client delivered at `now`.
    pub(crate) fn heard(&mut self, now: Instant) {
        self.heard = now;
        self.until = now;
    }

    /// The frames of silence owed at `now` (0 while the client may yet
    /// deliver); they are counted as made.
    pub(crate) fn owed(&mut self, now: Instant) -> usize {
        if now.saturating_duration_since(self.heard) < GAP {
            return 0;
        }
        let frames = (now.saturating_duration_since(self.until).as_secs_f64() * self.rate) as usize;
        self.until += Duration::from_secs_f64(frames as f64 / self.rate);
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn nothing_is_owed_while_the_client_delivers() {
        let t0 = Instant::now();
        let mut q = Quiet::new(1000, t0);
        assert_eq!(q.owed(t0 + 10 * MS), 0);
        q.heard(t0 + 20 * MS);
        assert_eq!(q.owed(t0 + 50 * MS), 0);
    }

    #[test]
    fn after_the_gap_silence_covers_the_time_since_the_last_delivery() {
        let t0 = Instant::now();
        let mut q = Quiet::new(1000, t0);
        q.heard(t0 + 10 * MS);
        // 40 ms after the last delivery: the 40 ms since it are owed.
        assert_eq!(q.owed(t0 + 50 * MS), 40);
        // Then only what passed since.
        assert_eq!(q.owed(t0 + 60 * MS), 10);
        assert_eq!(q.owed(t0 + 60 * MS), 0);
    }

    #[test]
    fn silence_adds_up_to_the_time_that_passed() {
        let t0 = Instant::now();
        let mut q = Quiet::new(48_000, t0);
        let mut total = 0;
        for ms in (0..=1000).step_by(7) {
            total += q.owed(t0 + ms * MS);
        }
        // 994 ms in all, to within a frame per look.
        assert!((47_500..=47_712).contains(&total), "{total}");
    }

    #[test]
    fn a_delivery_ends_the_silence() {
        let t0 = Instant::now();
        let mut q = Quiet::new(1000, t0);
        assert_eq!(q.owed(t0 + 100 * MS), 100);
        q.heard(t0 + 110 * MS);
        assert_eq!(q.owed(t0 + 120 * MS), 0);
        assert_eq!(q.owed(t0 + 150 * MS), 40);
    }
}
