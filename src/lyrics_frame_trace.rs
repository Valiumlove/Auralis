//! Opt-in, bounded render-loop measurement. No environment variable means no samples or I/O.
//! Intervals measure submitted render starts, not display scanout or GPU execution time.
use serde::Serialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const CAPTURE_SECS: u64 = 60;

#[derive(Default, Serialize)]
pub(crate) struct FrameDrawStats {
    pub full_presents: u64,
    pub partial_presents: u64,
    pub background_cache_hits: u64,
    pub background_cache_misses: u64,
    /// Actual single axis-aligned clipping rectangle, rather than disjoint dirty union area.
    pub redraw_bbox_fraction: f64,
}

#[derive(Serialize)]
struct FrameSample {
    start_ms: f64,
    render_and_present_ms: f64,
    target_interval_ms: f64,
    #[serde(flatten)]
    draw: FrameDrawStats,
}

#[derive(Serialize)]
struct TraceReport<'a> {
    measurement: &'static str,
    capture_started_unix_ms: u128,
    duration_secs: f64,
    submitted_frames: usize,
    interval_count: usize,
    average_fps: f64,
    p95_frame_interval_ms: f64,
    intervals_over_twice_target: usize,
    average_render_and_present_ms: f64,
    p95_render_and_present_ms: f64,
    full_presents: u64,
    partial_presents: u64,
    background_cache_hits: u64,
    background_cache_misses: u64,
    average_redraw_bbox_fraction: f64,
    samples: &'a [FrameSample],
}

/// Armed at process start; records the first uninterrupted 60 seconds of settled, playing lyrics.
/// Leaving that state discards partial samples. Allocation and disk writes occur only when enabled.
pub(crate) struct LyricsFrameTrace {
    path: Option<PathBuf>,
    origin: Option<Instant>,
    started_unix_ms: u128,
    samples: Vec<FrameSample>,
    finished: bool,
}

impl LyricsFrameTrace {
    pub(crate) fn from_env() -> Self {
        let path = std::env::var_os("AURALIS_LYRICS_FRAME_TRACE")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        Self {
            samples: if path.is_some() {
                Vec::with_capacity(4096)
            } else {
                Vec::new()
            },
            path,
            origin: None,
            started_unix_ms: 0,
            finished: false,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.path.is_some() && !self.finished
    }

    pub(crate) fn record(
        &mut self,
        active: bool,
        submitted: bool,
        start: Instant,
        render_and_present: Duration,
        target_ns: u64,
        draw: FrameDrawStats,
    ) {
        if !self.enabled() {
            return;
        }
        if !active {
            self.origin = None;
            self.samples.clear();
            return;
        }
        if !submitted {
            return;
        }
        if self.origin.is_none() {
            self.started_unix_ms = std::time::SystemTime::now()
                .checked_sub(render_and_present)
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
        }
        let origin = *self.origin.get_or_insert(start);
        let elapsed = start.duration_since(origin);
        self.samples.push(FrameSample {
            start_ms: elapsed.as_secs_f64() * 1000.0,
            render_and_present_ms: render_and_present.as_secs_f64() * 1000.0,
            target_interval_ms: target_ns as f64 / 1_000_000.0,
            draw,
        });
        if elapsed >= Duration::from_secs(CAPTURE_SECS) {
            self.finished = true;
            let mut report = summarize(&self.samples);
            report.capture_started_unix_ms = self.started_unix_ms;
            // A single write after the capture excludes diagnostic I/O from measured intervals.
            let result = serde_json::to_vec_pretty(&report)
                .map_err(std::io::Error::other)
                .and_then(|bytes| std::fs::write(self.path.as_ref().unwrap(), bytes));
            match result {
                Ok(()) => {
                    crate::logger::info("lyrics-perf", "Completed 60 second render-loop trace")
                }
                Err(e) => crate::logger::warn("lyrics-perf", &format!("Trace write failed: {e}")),
            }
        }
    }
}

fn percentile95(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_unstable_by(f64::total_cmp);
    values[(values.len() * 95).div_ceil(100).saturating_sub(1)]
}

fn summarize(samples: &[FrameSample]) -> TraceReport<'_> {
    let mut intervals: Vec<f64> = samples
        .windows(2)
        .map(|w| w[1].start_ms - w[0].start_ms)
        .collect();
    let drops = samples
        .windows(2)
        .filter(|w| w[1].start_ms - w[0].start_ms > 2.0 * w[0].target_interval_ms)
        .count();
    let duration_secs = samples.last().map_or(0.0, |s| s.start_ms / 1000.0);
    let mut work: Vec<f64> = samples.iter().map(|s| s.render_and_present_ms).collect();
    TraceReport {
        measurement: "Render-start intervals for submitted frames; work includes CPU render and synchronous Present; not display scanout",
        capture_started_unix_ms: 0,
        duration_secs,
        submitted_frames: samples.len(),
        interval_count: intervals.len(),
        average_fps: if duration_secs > 0.0 { intervals.len() as f64 / duration_secs } else { 0.0 },
        p95_frame_interval_ms: percentile95(&mut intervals),
        intervals_over_twice_target: drops,
        average_render_and_present_ms: if work.is_empty() { 0.0 } else { work.iter().sum::<f64>() / work.len() as f64 },
        p95_render_and_present_ms: percentile95(&mut work),
        full_presents: samples.iter().map(|s| s.draw.full_presents).sum(),
        partial_presents: samples.iter().map(|s| s.draw.partial_presents).sum(),
        background_cache_hits: samples.iter().map(|s| s.draw.background_cache_hits).sum(),
        background_cache_misses: samples.iter().map(|s| s.draw.background_cache_misses).sum(),
        average_redraw_bbox_fraction: if samples.is_empty() { 0.0 } else {
            samples.iter().map(|s| s.draw.redraw_bbox_fraction).sum::<f64>() / samples.len() as f64
        },
        samples,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_counts_intervals_not_frames_and_strictly_exceeds_double_budget() {
        let samples: Vec<_> = [0.0, 10.0, 30.0, 51.0]
            .into_iter()
            .map(|start_ms| FrameSample {
                start_ms,
                render_and_present_ms: 2.0,
                target_interval_ms: 10.0,
                draw: FrameDrawStats::default(),
            })
            .collect();
        let report = summarize(&samples);
        assert_eq!(report.interval_count, 3);
        assert_eq!(report.intervals_over_twice_target, 1);
        assert_eq!(report.p95_frame_interval_ms, 21.0);
        assert_eq!(report.average_render_and_present_ms, 2.0);
        assert!((report.average_fps - 3.0 / 0.051).abs() < 1e-9);
    }

    #[test]
    fn inactive_or_unsubmitted_frames_do_not_pollute_capture() {
        let start = Instant::now();
        let mut trace = LyricsFrameTrace {
            path: Some(PathBuf::from("unused")),
            origin: None,
            started_unix_ms: 0,
            samples: Vec::new(),
            finished: false,
        };
        trace.record(
            true,
            false,
            start,
            Duration::ZERO,
            10_000_000,
            FrameDrawStats::default(),
        );
        assert!(trace.origin.is_none());
        trace.record(
            true,
            true,
            start,
            Duration::ZERO,
            10_000_000,
            FrameDrawStats::default(),
        );
        trace.record(
            false,
            true,
            start + Duration::from_secs(1),
            Duration::ZERO,
            10_000_000,
            FrameDrawStats::default(),
        );
        assert!(trace.origin.is_none());
        assert!(trace.samples.is_empty());
        trace.record(
            true,
            true,
            start + Duration::from_secs(2),
            Duration::ZERO,
            10_000_000,
            FrameDrawStats::default(),
        );
        assert_eq!(trace.samples[0].start_ms, 0.0);
    }

    #[test]
    fn trace_finishes_after_sixty_seconds_and_writes_one_complete_report() {
        let start = Instant::now();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "auralis_frame_trace_{}_{nonce}.json",
            std::process::id()
        ));
        let mut trace = LyricsFrameTrace {
            path: Some(path.clone()),
            origin: None,
            started_unix_ms: 0,
            samples: Vec::new(),
            finished: false,
        };
        for secs in [0, 59, 60] {
            trace.record(
                true,
                true,
                start + Duration::from_secs(secs),
                Duration::from_millis(2),
                16_666_666,
                FrameDrawStats::default(),
            );
        }
        assert!(!trace.enabled());
        let before = std::fs::read(&path).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&before).unwrap();
        assert_eq!(report["duration_secs"], 60.0);
        assert_eq!(report["submitted_frames"], 3);
        assert_eq!(report["interval_count"], 2);
        trace.record(
            true,
            true,
            start + Duration::from_secs(61),
            Duration::ZERO,
            16_666_666,
            FrameDrawStats::default(),
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_file(path).unwrap();
    }
}
