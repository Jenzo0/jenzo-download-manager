//! Deterministic adaptive connection controller.
//!
//! Dynamically scales active connections within `[1, user_cap]` using measured aggregate
//! throughput gradient, disk writer saturation, and transient error bursts — without heavyweight
//! ML dependencies or slow cold-starts.
//!
//! Design goals:
//! 1. **Fast initial ramp** so short/high-speed downloads (e.g. 2 GiB on fiber/NVMe) saturate the
//!    link within tens of milliseconds without waiting on artificial probe timers.
//! 2. **Throughput-gradient probing** for higher concurrency (`> 2 * initial`): only keep extra
//!    connections when aggregate throughput actually grows (`>= +8%`), avoiding pointless TCP
//!    sockets and server pressure once the line is saturated.
//! 3. **Congestion & storage backoff**: smoothly trims connections (`* 3/4`) if throughput drops
//!    sharply after ramping, transient errors spike, or the writer reports storage saturation.

use std::time::{Duration, Instant};

/// Evaluation window after stepping connection count upward.
const PROBE_WINDOW: Duration = Duration::from_millis(1250);
/// Cooldown after a congestion/error/disk backoff before probing higher again.
const BACKOFF_COOLDOWN: Duration = Duration::from_secs(6);
/// Interval between gentle re-probes once the line appears saturated.
const PLATEAU_REPROBE: Duration = Duration::from_secs(15);
/// Minimum relative throughput increase required to justify keeping additional connections.
const MIN_GAIN_RATIO: f64 = 0.08;
/// Throughput drop ratio after a ramp-up that indicates congestion/bufferbloat.
const CONGESTION_DROP_RATIO: f64 = 0.85;
/// Consecutive transient worker errors in a single window that trigger backoff.
const ERROR_BURST_THRESHOLD: usize = 3;

/// Inputs sampled on each supervisor tick.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AdaptiveSample {
    pub now: Instant,
    pub active_connections: usize,
    pub total_speed_bps: u64,
    pub writer_saturated: bool,
    pub transient_errors: usize,
    pub cap: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Initial ramp from `initial` up to `fast_target` as soon as initial sockets deliver data.
    FastRamp,
    /// Evaluating whether stepping from `prev_target` to `target` improved throughput.
    Probing {
        prev_target: usize,
        prev_speed: u64,
        since: Instant,
    },
    /// Line appears saturated; hold steady until `reprobe_at`.
    Plateau { reprobe_at: Instant },
    /// Recently backed off due to congestion, errors, or slow disk; wait until `until`.
    Cooldown { until: Instant },
}

/// Deterministic AIMD / throughput-gradient connection target controller.
#[derive(Debug)]
pub(crate) struct AdaptiveController {
    enabled: bool,
    initial: usize,
    target: usize,
    phase: Phase,
    flat_probes: u8,
    error_accum: usize,
    error_window_start: Instant,
}

impl AdaptiveController {
    pub(crate) fn new(enabled: bool, initial: usize, cap: usize, now: Instant) -> Self {
        let cap = cap.max(1);
        let initial = initial.clamp(1, cap);
        Self {
            enabled,
            initial,
            target: initial,
            phase: Phase::FastRamp,
            flat_probes: 0,
            error_accum: 0,
            error_window_start: now,
        }
    }

    /// Current connection target recommended by the controller.
    pub(crate) fn target(&self, cap: usize) -> usize {
        self.target.clamp(1, cap.max(1))
    }

    /// Called when a server explicitly refuses extra connections (`429`/`503`).
    pub(crate) fn on_server_limit(&mut self, working: usize, now: Instant) {
        self.target = working.max(1);
        self.flat_probes = 0;
        self.phase = Phase::Cooldown {
            until: now + PLATEAU_REPROBE,
        };
    }

    /// Called when the user changes connection count explicitly (`Command::SetConnections`).
    pub(crate) fn on_manual_override(&mut self, requested: usize, now: Instant) {
        self.target = requested.max(1);
        self.flat_probes = 0;
        self.error_accum = 0;
        self.error_window_start = now;
        self.phase = Phase::FastRamp;
    }

    /// Fast-path hook called when workers become connected (between ticks) to eliminate
    /// cold-start latency during initial ramp-up.
    pub(crate) fn on_connected(
        &mut self,
        connected: usize,
        active: usize,
        cap: usize,
        now: Instant,
    ) {
        let cap = cap.max(1);
        self.target = self.target.clamp(1, cap);
        if !self.enabled {
            if self.target < cap && connected >= self.target.min(active).max(1) {
                self.target = cap;
            }
            return;
        }
        if matches!(self.phase, Phase::FastRamp)
            && self.target < cap
            && connected >= self.target.min(active).max(1)
        {
            // Fast jump up to `max(initial * 2, 8)` (capped by `cap`) so standard 8-connection
            // downloads saturate immediately without waiting on probe timers. Above that, probe
            // via throughput gradient so we don't blindly open 32 sockets on a saturated line.
            let fast_ceiling = self.initial.saturating_mul(2).max(8).min(cap);
            if self.target < fast_ceiling {
                self.target = fast_ceiling;
            }
            if self.target >= cap {
                self.phase = Phase::Plateau {
                    reprobe_at: now + PLATEAU_REPROBE,
                };
            }
        }
    }

    /// Periodic evaluation tick. Returns the recommended connection target in `[1, sample.cap]`.
    pub(crate) fn tick(&mut self, sample: AdaptiveSample) -> usize {
        let cap = sample.cap.max(1);
        self.target = self.target.clamp(1, cap);
        if !self.enabled {
            return self.target;
        }

        // Track transient errors over a rolling 2-second window.
        if sample
            .now
            .saturating_duration_since(self.error_window_start)
            >= Duration::from_secs(2)
        {
            self.error_accum = sample.transient_errors;
            self.error_window_start = sample.now;
        } else {
            self.error_accum = self.error_accum.saturating_add(sample.transient_errors);
        }

        // Immediate safety backoff on storage saturation or transient error bursts.
        if sample.writer_saturated || self.error_accum >= ERROR_BURST_THRESHOLD {
            self.error_accum = 0;
            self.error_window_start = sample.now;
            if self.target > 1 {
                let reduced = ((self.target * 3) / 4).max(1);
                self.target = if reduced == self.target {
                    self.target - 1
                } else {
                    reduced
                };
            }
            self.flat_probes = 0;
            self.phase = Phase::Cooldown {
                until: sample.now + BACKOFF_COOLDOWN,
            };
            return self.target;
        }

        match self.phase {
            Phase::FastRamp => {
                // Slow-start doubling: once our fast-ramp connections are delivering bytes,
                // double toward `cap` (e.g. 8 -> 16 -> 32) and evaluate marginal throughput gain.
                if self.target < cap
                    && sample.active_connections >= self.initial.min(self.target)
                    && sample.total_speed_bps > 0
                {
                    let prev_target = self.target;
                    let step = prev_target.max(2);
                    self.target = (prev_target + step).min(cap);
                    self.phase = Phase::Probing {
                        prev_target,
                        prev_speed: sample.total_speed_bps,
                        since: sample.now,
                    };
                }
            }
            Phase::Probing {
                prev_target,
                prev_speed,
                since,
            } => {
                if sample.now.saturating_duration_since(since) < PROBE_WINDOW {
                    return self.target;
                }
                let cur = sample.total_speed_bps;
                if prev_speed > 0 && (cur as f64) < (prev_speed as f64) * CONGESTION_DROP_RATIO {
                    // Throughput regressed after adding connections: revert immediately.
                    self.target = prev_target.clamp(1, cap);
                    self.flat_probes = 0;
                    self.phase = Phase::Cooldown {
                        until: sample.now + BACKOFF_COOLDOWN,
                    };
                } else if prev_speed == 0
                    || (cur as f64) >= (prev_speed as f64) * (1.0 + MIN_GAIN_RATIO)
                {
                    // Meaningful throughput gain: keep doubling if below cap.
                    self.flat_probes = 0;
                    if self.target < cap {
                        let next_prev = self.target;
                        let step = next_prev.max(2);
                        self.target = (next_prev + step).min(cap);
                        self.phase = Phase::Probing {
                            prev_target: next_prev,
                            prev_speed: cur,
                            since: sample.now,
                        };
                    } else {
                        self.phase = Phase::Plateau {
                            reprobe_at: sample.now + PLATEAU_REPROBE,
                        };
                    }
                } else {
                    // Flat / negligible marginal gain: avoid wasting extra sockets.
                    self.flat_probes = self.flat_probes.saturating_add(1);
                    if self.flat_probes >= 2 {
                        self.target = prev_target.clamp(1, cap);
                        self.flat_probes = 0;
                        self.phase = Phase::Plateau {
                            reprobe_at: sample.now + PLATEAU_REPROBE,
                        };
                    } else if self.target < cap {
                        // Give one more probe window with a modest +2 step before declaring plateau.
                        let next_prev = prev_target;
                        self.target = (self.target + 2).min(cap);
                        self.phase = Phase::Probing {
                            prev_target: next_prev,
                            prev_speed: prev_speed.max(cur),
                            since: sample.now,
                        };
                    } else {
                        self.target = prev_target.clamp(1, cap);
                        self.flat_probes = 0;
                        self.phase = Phase::Plateau {
                            reprobe_at: sample.now + PLATEAU_REPROBE,
                        };
                    }
                }
            }
            Phase::Plateau { reprobe_at } => {
                if sample.now >= reprobe_at && self.target < cap && sample.total_speed_bps > 0 {
                    let prev_target = self.target;
                    self.target = (prev_target + 2).min(cap);
                    self.phase = Phase::Probing {
                        prev_target,
                        prev_speed: sample.total_speed_bps,
                        since: sample.now,
                    };
                }
            }
            Phase::Cooldown { until } => {
                if sample.now >= until {
                    if self.target < cap && sample.total_speed_bps > 0 {
                        let prev_target = self.target;
                        self.target = (prev_target + 1).min(cap);
                        self.phase = Phase::Probing {
                            prev_target,
                            prev_speed: sample.total_speed_bps,
                            since: sample.now,
                        };
                    } else {
                        self.phase = Phase::Plateau {
                            reprobe_at: sample.now + PLATEAU_REPROBE,
                        };
                    }
                }
            }
        }
        self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramps_to_cap_when_throughput_scales_linearly() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveController::new(true, 4, 32, t0);
        assert_eq!(ctrl.target(32), 4);
        // Fast ramp immediately opens 8 connections once initial 4 connect.
        ctrl.on_connected(4, 4, 32, t0 + Duration::from_millis(50));
        assert_eq!(ctrl.target(32), 8);

        let mut now = t0 + Duration::from_millis(250);
        // Each connection adds 4 MiB/s (linear CDN per-connection throttle).
        for _ in 0..10 {
            let cur = ctrl.target(32);
            let next = ctrl.tick(AdaptiveSample {
                now,
                active_connections: cur,
                total_speed_bps: (cur as u64) * 4 * (1 << 20),
                writer_saturated: false,
                transient_errors: 0,
                cap: 32,
            });
            assert!(next >= cur);
            now += Duration::from_millis(1500);
        }
        assert_eq!(ctrl.target(32), 32);
    }

    #[test]
    fn plateaus_on_saturated_link_without_opening_32_sockets() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveController::new(true, 4, 32, t0);
        ctrl.on_connected(4, 4, 32, t0 + Duration::from_millis(50));
        assert_eq!(ctrl.target(32), 8);

        // Link is hard-capped at 25 MiB/s regardless of socket count.
        let mut now = t0 + Duration::from_millis(250);
        for _ in 0..5 {
            let cur = ctrl.target(32);
            ctrl.tick(AdaptiveSample {
                now,
                active_connections: cur,
                total_speed_bps: 25 * (1 << 20),
                writer_saturated: false,
                transient_errors: 0,
                cap: 32,
            });
            now += Duration::from_millis(1500);
        }
        // Should revert back to the optimal 8-connection plateau instead of piling up 32 sockets.
        assert_eq!(ctrl.target(32), 8);
    }

    #[test]
    fn backs_off_on_disk_saturation_and_error_bursts() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveController::new(true, 4, 16, t0);
        ctrl.on_manual_override(16, t0);
        assert_eq!(ctrl.target(16), 16);

        // Storage saturation trims connections smoothly.
        let t1 = t0 + Duration::from_secs(1);
        let after_disk = ctrl.tick(AdaptiveSample {
            now: t1,
            active_connections: 16,
            total_speed_bps: 20 * (1 << 20),
            writer_saturated: true,
            transient_errors: 0,
            cap: 16,
        });
        assert_eq!(after_disk, 12);

        // Error burst trims again.
        let t2 = t1 + Duration::from_millis(500);
        let after_err = ctrl.tick(AdaptiveSample {
            now: t2,
            active_connections: 12,
            total_speed_bps: 15 * (1 << 20),
            writer_saturated: false,
            transient_errors: 3,
            cap: 16,
        });
        assert_eq!(after_err, 9);
    }

    #[test]
    fn reverts_on_congestion_throughput_drop() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveController::new(true, 4, 16, t0);
        ctrl.on_connected(4, 4, 16, t0 + Duration::from_millis(50));
        // Baseline at 8 conns = 20 MiB/s → controller doubles to 16 conns.
        let t1 = t0 + Duration::from_millis(300);
        let probing = ctrl.tick(AdaptiveSample {
            now: t1,
            active_connections: 8,
            total_speed_bps: 20 * (1 << 20),
            writer_saturated: false,
            transient_errors: 0,
            cap: 16,
        });
        assert_eq!(probing, 16);

        // Adding connections causes congestion drop to 12 MiB/s (< 85% of 20 MiB/s).
        let t2 = t1 + Duration::from_millis(1500);
        let reverted = ctrl.tick(AdaptiveSample {
            now: t2,
            active_connections: 16,
            total_speed_bps: 12 * (1 << 20),
            writer_saturated: false,
            transient_errors: 0,
            cap: 16,
        });
        assert_eq!(reverted, 8);
    }
}
