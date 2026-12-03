//! A trackpad's scroll, resampled to the display's frames, as Chromium resamples touch and
//! precise scroll input (`ui/events/blink/prediction`, `cc/input/scroll_*`): the deltas a
//! platform sends land between frames at their own rate (on macOS, often a frame with none and
//! the next with two, in whole points while the fingers move slowly), so moving the viewport by
//! each as it comes steps it unevenly: still, then twice as far. Instead each delta adds a
//! sample to the fingers' path (when it happened, where it has the content), and each frame
//! shows the path where it was a moment before: interpolated between the samples around then,
//! so every frame moves by what the fingers did in its time, evenly. The moment is the time
//! between the fingers' recent deltas (at least [`TrackCurve::delay`], at most [`MAX_DELAY`]), so
//! a frame nearly always has samples on both sides of it; past the last sample it holds there,
//! so the viewport ends exactly where the fingers left it.

/// Samples kept: a few frames' worth of deltas, more than any interpolation reaches back.
const SAMPLES: usize = 12;
/// The longest delay it shows the path with: deltas further apart than this are the fingers
/// slowing or resting, not a rate to wait for.
const MAX_DELAY: f64 = 0.020;
/// Deltas further apart than this (seconds) are a pause, not their rate.
const PAUSE: f64 = 0.05;

/// The default delay (seconds) behind the fingers the viewport shows: a little over one 120 Hz
/// frame, the time between two of a trackpad's deltas, so a frame nearly always has samples on
/// both sides of it.
pub(crate) const DELAY: f64 = 0.010;

/// The delay a window resamples a trackpad's scroll with, in seconds: [`DELAY`], or
/// `RUNE_SCROLL_RESAMPLE_MS` (`0` turns resampling off: each delta moves the viewport at once).
pub(crate) fn delay() -> f64 {
    static DELAY_S: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *DELAY_S.get_or_init(|| {
        std::env::var("RUNE_SCROLL_RESAMPLE_MS").ok().and_then(|v| v.trim().parse::<f64>().ok()).map_or(DELAY, |ms| (ms / 1000.0).max(0.0))
    })
}

/// The fingers' path for one viewport: its latest samples, oldest first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrackCurve {
    /// (seconds on the input clock, offset in points), oldest first.
    samples: [(f64, f64); SAMPLES],
    len: usize,
    /// The deltas are the system's momentum (after the fingers lifted), not the fingers'.
    pub(crate) momentum: bool,
    delay: f64,
    /// The offset it last put the viewport at: one that differs when it next steps was moved
    /// under it (rows above measured, an anchor kept what's on screen), and its path moves too.
    applied: Option<f64>,
}

impl TrackCurve {
    /// A path starting where the viewport is, `offset`, at `at`: the first delta then moves
    /// from there rather than jumping.
    pub(crate) fn from(at: f64, offset: f64, delay: f64) -> Self {
        let mut c = TrackCurve { samples: [(0.0, 0.0); SAMPLES], len: 0, momentum: false, delay, applied: None };
        c.push(at, offset);
        c
    }

    /// The fingers had the content at `offset` at `at` (input clock seconds). A sample out of
    /// order (events from one dispatch sharing a time) moves the last one forward by a hair.
    pub(crate) fn push(&mut self, at: f64, offset: f64) {
        let at = match self.last() {
            Some((t, _)) if at <= t => t + 1e-4,
            _ => at,
        };
        if self.len == SAMPLES {
            self.samples.copy_within(1.., 0);
            self.len -= 1;
        }
        self.samples[self.len] = (at, offset);
        self.len += 1;
    }

    fn last(&self) -> Option<(f64, f64)> {
        self.len.checked_sub(1).map(|i| self.samples[i])
    }

    /// Where the fingers last had the content.
    pub(crate) fn target(&self) -> f64 {
        self.last().map_or(0.0, |(_, o)| o)
    }

    /// The viewport is at `offset` now: moved under it since it last put it somewhere (rows
    /// measured above, an anchor kept what's on screen), its path moves by as much, so it goes
    /// on from there rather than undoing that.
    pub(crate) fn follow(&mut self, offset: f64) {
        if let Some(was) = self.applied
            && (offset - was).abs() > 1e-6
        {
            for s in &mut self.samples[..self.len] {
                s.1 += offset - was;
            }
        }
        self.applied = Some(offset);
    }

    /// It put the viewport at `offset`.
    pub(crate) fn applied(&mut self, offset: f64) {
        self.applied = Some(offset);
    }

    /// How far behind the fingers it shows the path: the time between their recent deltas, at
    /// least the curve's delay and at most [`MAX_DELAY`].
    fn lag(&self) -> f64 {
        let s = &self.samples[..self.len];
        let gaps: Vec<f64> = s.windows(2).rev().take(4).map(|w| w[1].0 - w[0].0).filter(|&g| g < PAUSE).collect();
        let rate = if gaps.is_empty() { 0.0 } else { gaps.iter().sum::<f64>() / gaps.len() as f64 };
        rate.clamp(self.delay, MAX_DELAY.max(self.delay))
    }

    /// Where the viewport shows at `now` (input clock seconds): the path a moment before
    /// ([`Self::lag`]), between the samples around then, or where it last had it.
    pub(crate) fn value(&self, now: f64) -> f64 {
        let t = now - self.lag();
        let s = &self.samples[..self.len];
        let Some(&(t1, o1)) = s.last() else { return 0.0 };
        if t >= t1 {
            return o1;
        }
        if t <= s[0].0 {
            return s[0].1;
        }
        let i = s.partition_point(|&(ts, _)| ts <= t);
        let (ta, oa) = s[i - 1];
        let (tb, ob) = s[i];
        oa + (ob - oa) * ((t - ta) / (tb - ta))
    }

    /// Caught up with the fingers at `now`: it shows where they last had it.
    pub(crate) fn done(&self, now: f64) -> bool {
        self.last().is_none_or(|(t, _)| now - self.lag() >= t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uneven_deltas_come_out_even() {
        // Deltas every 16 ms (a frame without one between each two), 10 points each.
        let mut c = TrackCurve::from(0.0, 0.0, 0.010);
        for k in 1..=10 {
            c.push(k as f64 * 0.016, k as f64 * 10.0);
        }
        // At 120 Hz the frames step by 10 × 8.33 / 16 ≈ 5.2 points, every one.
        let frames: Vec<f64> = (0..12).map(|f| c.value(0.040 + f as f64 / 120.0)).collect();
        let steps: Vec<f64> = frames.windows(2).map(|w| w[1] - w[0]).collect();
        for s in &steps {
            assert!((s - 5.208).abs() < 0.05, "even steps, not 0 and 10: {steps:?}");
        }
    }

    #[test]
    fn it_ends_where_the_fingers_left_it() {
        let mut c = TrackCurve::from(0.0, 0.0, 0.010);
        c.push(0.010, 10.0);
        c.push(0.020, 20.0);
        assert!(!c.done(0.021));
        assert_eq!(c.value(0.5), 20.0);
        assert!(c.done(0.5));
    }

    #[test]
    fn it_waits_as_long_as_the_deltas_are_apart() {
        // Deltas 16 ms apart: shown 16 ms behind, so a frame between two has both around it.
        let mut c = TrackCurve::from(0.0, 0.0, 0.010);
        for k in 1..=5 {
            c.push(k as f64 * 0.016, k as f64 * 10.0);
        }
        assert!((c.lag() - 0.016).abs() < 1e-9);
        // Far apart (slow fingers): no more than MAX_DELAY.
        let mut slow = TrackCurve::from(0.0, 0.0, 0.010);
        slow.push(0.04, 1.0);
        slow.push(0.08, 2.0);
        assert!((slow.lag() - MAX_DELAY).abs() < 1e-9);
    }

    #[test]
    fn a_paused_path_holds_where_it_stopped() {
        let mut c = TrackCurve::from(0.0, 0.0, 0.010);
        c.push(0.2, 10.0);
        assert_eq!(c.value(0.3), 10.0);
    }

    #[test]
    fn it_starts_from_where_the_viewport_was() {
        let mut c = TrackCurve::from(1.0, 300.0, 0.010);
        c.push(1.008, 310.0);
        assert_eq!(c.value(1.0), 300.0);
        // 8 ms apart: shown 10 ms (the least delay) behind.
        assert!((c.value(1.014) - 305.0).abs() < 1e-9);
    }
}
