//! Fullscreen-only rendering quality policy. It never changes lyric time, geometry or animation state.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LyricsRenderTier {
    Full,
    Balanced,
    Reduced,
}

impl LyricsRenderTier {
    pub fn initial_for_adapter(software: bool, unified_memory: Option<bool>, dedicated_video_bytes: usize) -> Self {
        if software {
            Self::Reduced
        } else if unified_memory.unwrap_or(dedicated_video_bytes == 0) {
            Self::Balanced
        } else {
            Self::Full
        }
    }

    fn lower(self) -> Self {
        match self {
            Self::Full => Self::Balanced,
            Self::Balanced | Self::Reduced => Self::Reduced,
        }
    }

    fn higher(self) -> Self {
        match self {
            Self::Reduced => Self::Balanced,
            Self::Balanced | Self::Full => Self::Full,
        }
    }
}

pub(crate) struct LyricsAdaptivePolicy {
    tier: LyricsRenderTier,
    samples: VecDeque<(Instant, f64, f64)>,
    overloaded_since: Option<Instant>,
    headroom_since: Option<Instant>,
    debug_budget_ms: Option<f64>,
}

impl LyricsAdaptivePolicy {
    pub(crate) fn new(tier: LyricsRenderTier) -> Self {
        #[cfg(debug_assertions)]
        let debug_budget_ms = std::env::var("AURALIS_LYRICS_DEBUG_BUDGET_MS")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0);
        #[cfg(not(debug_assertions))]
        let debug_budget_ms = None;
        Self {
            tier,
            samples: VecDeque::with_capacity(192),
            overloaded_since: None,
            headroom_since: None,
            debug_budget_ms,
        }
    }

    /// CPU work plus render-start intervals catch both submission and asynchronous GPU backpressure.
    /// Every tier retains the same cadence. Recovery requires cheap CPU work and on-budget intervals
    /// separately: requiring intervals below 80% of budget would self-lock a paced 60 fps renderer.
    pub(crate) fn observe(
        &mut self,
        now: Instant,
        active: bool,
        render_ms: f64,
        budget_ms: f64,
    ) -> Option<LyricsRenderTier> {
        if !active || !render_ms.is_finite() || !budget_ms.is_finite() || budget_ms <= 0.0 {
            self.reset_window();
            return None;
        }
        let interval_ms = self.samples.back().map_or(budget_ms, |(last, _, _)| {
            now.saturating_duration_since(*last).as_secs_f64() * 1000.0
        });
        self.samples
            .push_back((now, render_ms.max(0.0), interval_ms));
        while self
            .samples
            .front()
            .is_some_and(|(at, _, _)| now.saturating_duration_since(*at) > Duration::from_secs(3))
        {
            self.samples.pop_front();
        }
        if self.samples.len() < 30
            || self.samples.front().is_none_or(|(at, _, _)| {
                now.saturating_duration_since(*at) < Duration::from_secs(2)
            })
        {
            return None;
        }
        let mut work: Vec<_> = self.samples.iter().map(|(_, ms, _)| *ms).collect();
        let mut intervals: Vec<_> = self.samples.iter().map(|(_, _, ms)| *ms).collect();
        work.sort_unstable_by(f64::total_cmp);
        intervals.sort_unstable_by(f64::total_cmp);
        let ix = (work.len() * 95).div_ceil(100).saturating_sub(1);
        let work_p95 = work[ix];
        let interval_p95 = intervals[ix];
        let p95 = work_p95.max(interval_p95);
        let budget = self.debug_budget_ms.map_or(budget_ms, |v| v.min(budget_ms));
        let next = if p95 > budget * 1.3 {
            self.headroom_since = None;
            let since = *self.overloaded_since.get_or_insert(now);
            (now.saturating_duration_since(since) >= Duration::from_secs(3))
                .then(|| self.tier.lower())
        } else if work_p95 < budget * 0.8 && interval_p95 <= budget_ms * 1.1 {
            self.overloaded_since = None;
            let since = *self.headroom_since.get_or_insert(now);
            (now.saturating_duration_since(since) >= Duration::from_secs(10))
                .then(|| self.tier.higher())
        } else {
            self.overloaded_since = None;
            self.headroom_since = None;
            None
        };
        if let Some(next) = next.filter(|t| *t != self.tier) {
            self.tier = next;
            self.reset_window();
            return Some(next);
        }
        None
    }

    fn reset_window(&mut self) {
        self.samples.clear();
        self.overloaded_since = None;
        self.headroom_since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy(tier: LyricsRenderTier) -> LyricsAdaptivePolicy {
        let mut p = LyricsAdaptivePolicy::new(tier);
        p.debug_budget_ms = None;
        p
    }
    fn feed(
        p: &mut LyricsAdaptivePolicy,
        start: Instant,
        seconds: u64,
        ms: f64,
    ) -> Vec<(u64, LyricsRenderTier)> {
        (0..=seconds * 60)
            .filter_map(|frame| {
                p.observe(
                    start + Duration::from_nanos(frame * 1_000_000_000 / 60),
                    true,
                    ms,
                    1000.0 / 60.0,
                )
                .map(|t| (frame, t))
            })
            .collect()
    }
    #[test]
    fn sustained_overload_steps_one_tier_and_recovers_only_after_ten_seconds_headroom() {
        let start = Instant::now();
        let mut p = policy(LyricsRenderTier::Full);
        let down = feed(&mut p, start, 6, 30.0);
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].1, LyricsRenderTier::Balanced);
        assert!(down[0].0 >= 300);
        let up = feed(&mut p, start + Duration::from_secs(7), 13, 2.0);
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].1, LyricsRenderTier::Full);
        // An existing valid rolling window may become healthy before two new seconds accrue;
        // recovery still cannot happen before ten seconds of sustained headroom.
        assert!(up[0].0 >= 600);
    }
    #[test]
    fn brief_spike_and_hysteresis_band_do_not_toggle() {
        let start = Instant::now();
        let mut p = policy(LyricsRenderTier::Full);
        assert!(feed(&mut p, start, 2, 40.0).is_empty());
        assert!(feed(&mut p, start + Duration::from_secs(3), 15, 16.0).is_empty());
        assert_eq!(p.tier, LyricsRenderTier::Full);
    }
    #[test]
    fn slow_frame_intervals_with_low_cpu_work_still_downgrade() {
        let start = Instant::now();
        let mut p = policy(LyricsRenderTier::Full);
        let mut changed = Vec::new();
        for frame in 0..=200 {
            if let Some(tier) = p.observe(
                start + Duration::from_millis(frame * 30),
                true,
                1.0,
                1000.0 / 60.0,
            ) {
                changed.push(tier);
            }
        }
        assert_eq!(changed, vec![LyricsRenderTier::Balanced]);
    }
    #[test]
    fn inactive_time_cannot_satisfy_hold_and_adapter_classification_has_no_model_names() {
        assert_eq!(
            LyricsRenderTier::initial_for_adapter(true, None, 0),
            LyricsRenderTier::Reduced
        );
        assert_eq!(
            LyricsRenderTier::initial_for_adapter(false, None, 0),
            LyricsRenderTier::Balanced
        );
        assert_eq!(
            LyricsRenderTier::initial_for_adapter(false, Some(false), 1),
            LyricsRenderTier::Full
        );
        assert_eq!(
            LyricsRenderTier::initial_for_adapter(false, Some(true), 128 * 1024 * 1024),
            LyricsRenderTier::Balanced
        );
        let start = Instant::now();
        let mut p = policy(LyricsRenderTier::Full);
        assert!(feed(&mut p, start, 4, 30.0).is_empty());
        p.observe(start + Duration::from_secs(5), false, 0.0, 16.0);
        assert!(feed(&mut p, start + Duration::from_secs(30), 4, 30.0).is_empty());
    }
}
