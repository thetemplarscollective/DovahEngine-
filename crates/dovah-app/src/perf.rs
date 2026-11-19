//! Frame-time telemetry for the phone log (v0.4.11 perf work).
//!
//! Dylan's #1 complaint about v0.4.10 is "so framey and laggy",
//! and no frame-time data exists in the phone log — so the cost
//! was unmeasurable. This module closes the gap: a [`FrameStats`]
//! resource accumulates per-frame deltas (main world, InGame
//! only) and [`log_frame_time`] writes one summary line to the
//! startup log every [`PERF_WINDOW_SECS`] seconds.
//!
//! The summary carries what "framey" means: average frame time
//! (+ FPS), the worst frame, and bucket counts of frames over
//! 16.7 / 33.3 / 50 / 100 ms — a stuttery game shows up as a fat
//! tail, not a bad average. No allocation in the hot path: the
//! stats are plain counters, and the only allocation is the one
//! formatted line per window.
//!
//! Caveat: on the desktop screenshot path the schedule runner
//! ticks at 30 Hz, so deltas read ~33 ms whenever the real work
//! is faster — the logger measures max(work, tick period) there,
//! and only work ABOVE 33 ms/frame shows up as a longer average.
//! On the phone (vsync-driven) the deltas are real frame times.
//! Bevy's `Time` also clamps deltas (250 ms default), so the max
//! bucket caps there — a hitch longer than the clamp still lands
//! in the >100 ms bucket, which is the signal that matters.

#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use bevy::prelude::*;

/// Seconds per telemetry window.
pub const PERF_WINDOW_SECS: f64 = 5.0;

/// Frame-time buckets (seconds): over one 60 fps frame, over one
/// 30 fps frame, over 50 ms, over 100 ms.
const BUCKET_60FPS: f32 = 1.0 / 60.0;
const BUCKET_30FPS: f32 = 1.0 / 30.0;
const BUCKET_50MS: f32 = 0.050;
const BUCKET_100MS: f32 = 0.100;

/// Accumulated frame-time stats for one window. Pure data —
/// [`FrameStats::record`] / [`FrameStats::flush`] are
/// unit-tested without Bevy.
#[derive(Debug, Resource)]
pub struct FrameStats {
    window_start: Instant,
    window_index: u32,
    frames: u32,
    total_secs: f64,
    max_secs: f32,
    over_60fps: u32,
    over_30fps: u32,
    over_50ms: u32,
    over_100ms: u32,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            window_index: 0,
            frames: 0,
            total_secs: 0.0,
            max_secs: 0.0,
            over_60fps: 0,
            over_30fps: 0,
            over_50ms: 0,
            over_100ms: 0,
        }
    }
}

impl FrameStats {
    /// Record one frame's delta. Cheap: a few float ops + counter
    /// bumps, no allocation.
    pub fn record(&mut self, delta_secs: f32) {
        self.frames += 1;
        self.total_secs += delta_secs as f64;
        if delta_secs > self.max_secs {
            self.max_secs = delta_secs;
        }
        if delta_secs > BUCKET_60FPS {
            self.over_60fps += 1;
        }
        if delta_secs > BUCKET_30FPS {
            self.over_30fps += 1;
        }
        if delta_secs > BUCKET_50MS {
            self.over_50ms += 1;
        }
        if delta_secs > BUCKET_100MS {
            self.over_100ms += 1;
        }
    }

    /// Whether the current window is due (elapsed >=
    /// [`PERF_WINDOW_SECS`]).
    pub fn window_due(&self, now: Instant) -> bool {
        now.duration_since(self.window_start).as_secs_f64() >= PERF_WINDOW_SECS
    }

    /// Format the window's summary line and reset for the next
    /// window. Returns `None` when no frames were recorded (an
    /// empty window logs nothing — e.g. the app sat in Loading
    /// for the whole window).
    pub fn flush(&mut self, now: Instant) -> Option<String> {
        if self.frames == 0 {
            self.window_start = now;
            return None;
        }
        let avg_ms = self.total_secs / self.frames as f64 * 1000.0;
        let fps = self.frames as f64 / self.total_secs;
        let line = format!(
            "perf: window {}: {} frames, avg {:.1}ms ({:.1} fps), max {:.1}ms, >16.7ms: {}, >33.3ms: {}, >50ms: {}, >100ms: {}",
            self.window_index,
            self.frames,
            avg_ms,
            fps,
            self.max_secs * 1000.0,
            self.over_60fps,
            self.over_30fps,
            self.over_50ms,
            self.over_100ms,
        );
        self.window_index += 1;
        self.frames = 0;
        self.total_secs = 0.0;
        self.max_secs = 0.0;
        self.over_60fps = 0;
        self.over_30fps = 0;
        self.over_50ms = 0;
        self.over_100ms = 0;
        self.window_start = now;
        Some(line)
    }
}

/// Per-frame telemetry: record this frame's delta, and log the
/// window summary when due. Registered InGame-only from
/// `RuffleHudPlugin` — the plugin is added on both app paths, so
/// the logger ships on the phone and runs in desktop screenshot
/// runs alike. (It lives in the Ruffle plugin for registration
/// only; the stats are the whole frame, not the HUD.)
pub fn log_frame_time(time: Res<Time>, mut stats: ResMut<FrameStats>) {
    stats.record(time.delta_secs());
    let now = Instant::now();
    if stats.window_due(now) {
        if let Some(line) = stats.flush(now) {
            crate::startup_log::log(&line);
        }
    }
}

// ---------------------------------------------------------------------------
// Phase timing (rendering round 3): split the frame delta into
// main-world update, render-world CPU, and the remainder
// (present wait). The v0.4.16 phone log shows ~75 ms frames with
// Ruffle at ~18 ms — the remaining ~55 ms is unmeasured, and the
// phone log carries no GPU timestamps. This is the split the
// compositing diagnosis asked for (instrumentation item 1):
//
//   frame delta = update (main schedule) + render (extract +
//   render systems + graph CPU) + present wait.
//
// The render number is the render world's CPU time, NOT GPU
// execution time — the GPU hides in present wait (the CPU
// blocks at swapchain acquire when the GPU is behind), so a
// large present share means GPU-bound. On the desktop
// screenshot path the ScheduleRunner ticks at 30 Hz, so the
// present share there is schedule wait, not GPU wait — only
// the update/render averages are meaningful on desktop.
//
// Wiring (see `RuffleHudPlugin`): `phase_mark_update_start`
// runs in `First`, `phase_mark_update_end` in `Last` (both
// InGame-gated); the render-world marks run in
// `ExtractSchedule` and `RenderSystems::Cleanup`, writing into
// the shared [`RenderPhaseMailbox`] (an `Arc<Mutex>` cloned
// into both worlds — the render world cannot write main-world
// resources directly). `log_phase_time` drains the mailbox and
// logs one `perf phase:` line per window, alongside `perf:`.
// `reset_phase_mailbox` (OnEnter InGame) discards the Spawning
// frames so the first InGame window is clean.

/// Accumulated render-world CPU durations, shared render→main
/// via [`RenderPhaseMailbox`]. Pure data — `record` / `drain`
/// are unit-tested without Bevy.
#[derive(Debug, Default)]
pub struct RenderPhaseAccum {
    sum_ms: f64,
    max_ms: f32,
    count: u32,
}

impl RenderPhaseAccum {
    /// Record one frame's render-world CPU duration.
    pub fn record(&mut self, ms: f64) {
        self.sum_ms += ms;
        if ms as f32 > self.max_ms {
            self.max_ms = ms as f32;
        }
        self.count += 1;
    }

    /// Take the accumulated (sum, max, count) and reset.
    pub fn drain(&mut self) -> (f64, f32, u32) {
        let out = (self.sum_ms, self.max_ms, self.count);
        self.sum_ms = 0.0;
        self.max_ms = 0.0;
        self.count = 0;
        out
    }
}

/// The render→main mailbox for phase timing: the render world
/// records each frame's render CPU time into it; the main world
/// drains it once per window. Cloned into both worlds at
/// plugin build (same `Arc`, so both sides share one accum).
#[derive(Debug, Clone, Resource)]
pub struct RenderPhaseMailbox(pub std::sync::Arc<std::sync::Mutex<RenderPhaseAccum>>);

impl Default for RenderPhaseMailbox {
    fn default() -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(
            RenderPhaseAccum::default(),
        )))
    }
}

/// The main schedule's start instant for this frame, written
/// by `phase_mark_update_start` (`First`) and read by
/// `phase_mark_update_end` (`Last`). `Option`: the state
/// transition applies BETWEEN `First` and `Last` (Bevy's Main
/// order is First, PreUpdate, StateTransition, …, Last), so
/// in the Spawning→InGame transition frame `First` runs as
/// Spawning (start skipped) while `Last` runs as InGame (end
/// runs) — with a plain `Instant` the end reads the stale
/// resource-init instant and records a bogus ~56 s update
/// (proven on the r3-base balcony render: window 0 update
/// max 56,664 ms). `None` means "no start this frame" and
/// the end records nothing.
///
/// The mirror case (v0.4.17, phone log window 4: update max
/// 45,500 ms): the InGame→Spawning transition frame sets the
/// start in `First` (as InGame) but `Last` runs as Spawning
/// (end skipped), leaving a stale `Some` that survives the
/// whole build and is consumed by the next InGame entry's
/// `Last`. `reset_phase_mailbox` (OnEnter InGame) clears it
/// — the `Option` alone cannot, because the stale value is a
/// legitimate `Some` from a real frame.
#[derive(Debug, Resource, Default)]
pub struct PhaseUpdateStart(pub Option<Instant>);

/// The render schedule's start instant for this frame
/// (render-world resource), written by
/// `phase_mark_render_start` (`ExtractSchedule`) and read by
/// `phase_mark_render_end` (`RenderSystems::Cleanup`).
#[derive(Debug, Resource, Default)]
pub struct RenderPhaseStart(pub Option<Instant>);

/// Accumulated phase stats for one window. Pure data —
/// `record_update` / `drain_render` / `flush` are unit-tested
/// without Bevy.
#[derive(Debug, Resource)]
pub struct PhaseStats {
    window_start: Instant,
    window_index: u32,
    frames: u32,
    update_total_ms: f64,
    update_max_ms: f32,
    frame_total_ms: f64,
    render_total_ms: f64,
    render_max_ms: f32,
    render_frames: u32,
}

impl Default for PhaseStats {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            window_index: 0,
            frames: 0,
            update_total_ms: 0.0,
            update_max_ms: 0.0,
            frame_total_ms: 0.0,
            render_total_ms: 0.0,
            render_max_ms: 0.0,
            render_frames: 0,
        }
    }
}

impl PhaseStats {
    /// Record one frame's main-world update duration + frame
    /// delta. Cheap: a few float ops + counter bumps.
    pub fn record_update(&mut self, update_ms: f64, frame_secs: f32) {
        self.frames += 1;
        self.update_total_ms += update_ms;
        if update_ms as f32 > self.update_max_ms {
            self.update_max_ms = update_ms as f32;
        }
        self.frame_total_ms += frame_secs as f64 * 1000.0;
    }

    /// Fold in drained render-world durations for the window.
    pub fn drain_render(&mut self, sum_ms: f64, max_ms: f32, count: u32) {
        self.render_total_ms += sum_ms;
        if max_ms > self.render_max_ms {
            self.render_max_ms = max_ms;
        }
        self.render_frames += count;
    }

    /// Reset for a new window period (called on entering
    /// InGame, so the first window covers only InGame frames
    /// and starts its 5 s cadence at entry, not at app
    /// construction).
    pub fn reset(&mut self, now: Instant) {
        self.window_start = now;
        self.frames = 0;
        self.update_total_ms = 0.0;
        self.update_max_ms = 0.0;
        self.frame_total_ms = 0.0;
        self.render_total_ms = 0.0;
        self.render_max_ms = 0.0;
        self.render_frames = 0;
    }

    /// Whether the current window is due (same cadence as
    /// [`FrameStats`]).
    pub fn window_due(&self, now: Instant) -> bool {
        now.duration_since(self.window_start).as_secs_f64() >= PERF_WINDOW_SECS
    }

    /// Format the window's summary line and reset. Returns
    /// `None` when no frames were recorded. The present share
    /// is the residual (frame − update − render, clamped at 0)
    /// — on the phone it is the GPU-wait signal; on the desktop
    /// screenshot path it is schedule wait (see the module
    /// docs) and must not be read as GPU time.
    pub fn flush(&mut self, now: Instant) -> Option<String> {
        if self.frames == 0 {
            self.window_start = now;
            return None;
        }
        let n = self.frames as f64;
        let update_avg = self.update_total_ms / n;
        let frame_avg = self.frame_total_ms / n;
        let render_avg = if self.render_frames > 0 {
            self.render_total_ms / self.render_frames as f64
        } else {
            0.0
        };
        let present_avg = (frame_avg - update_avg - render_avg).max(0.0);
        let line = format!(
            "perf phase: window {}: update avg {:.1}ms max {:.1}ms, render avg {:.1}ms max {:.1}ms, frame avg {:.1}ms, present ~{:.1}ms",
            self.window_index,
            update_avg,
            self.update_max_ms,
            render_avg,
            self.render_max_ms,
            frame_avg,
            present_avg,
        );
        self.window_index += 1;
        self.frames = 0;
        self.update_total_ms = 0.0;
        self.update_max_ms = 0.0;
        self.frame_total_ms = 0.0;
        self.render_total_ms = 0.0;
        self.render_max_ms = 0.0;
        self.render_frames = 0;
        self.window_start = now;
        Some(line)
    }
}

/// Mark the main schedule's start for this frame. Runs in
/// `First`, InGame-gated.
pub fn phase_mark_update_start(mut start: ResMut<PhaseUpdateStart>) {
    start.0 = Some(Instant::now());
}

/// Mark the main schedule's end for this frame and record the
/// update duration + frame delta. Runs in `Last`, InGame-gated.
/// Takes the start (`None` after): in the transition frame
/// `First` ran as Spawning so there is no start, and the end
/// records nothing rather than a stale ~56 s (see
/// `PhaseUpdateStart`).
pub fn phase_mark_update_end(
    mut start: ResMut<PhaseUpdateStart>,
    time: Res<Time>,
    mut stats: ResMut<PhaseStats>,
) {
    if let Some(t0) = start.0.take() {
        stats.record_update(t0.elapsed().as_secs_f64() * 1000.0, time.delta_secs());
    }
}

/// Drain the render mailbox into the window stats and log the
/// phase summary when due. Registered InGame-only from
/// `RuffleHudPlugin`, alongside `log_frame_time`.
pub fn log_phase_time(mailbox: Res<RenderPhaseMailbox>, mut stats: ResMut<PhaseStats>) {
    let now = Instant::now();
    if stats.window_due(now) {
        if let Ok(mut accum) = mailbox.0.lock() {
            let (sum, max, count) = accum.drain();
            stats.drain_render(sum, max, count);
        }
        if let Some(line) = stats.flush(now) {
            crate::startup_log::log(&line);
        }
    }
}

/// Discard any render durations recorded during Spawning,
/// reset the window stats, and clear any stale update start,
/// so the first InGame window is clean and starts its 5 s
/// cadence at entry. Runs OnEnter(InGame) — during the
/// StateTransition schedule, between `First` and `Last`, so
/// the clear lands before the transition frame's `Last`.
///
/// The stale-start clear is the v0.4.17 fix (phone log phase
/// window 4: update max 45,500 ms): the InGame→Spawning
/// transition frame sets `PhaseUpdateStart` in `First` (as
/// InGame) but `Last` runs as Spawning (end skipped), leaving
/// a stale `Some` behind; the next InGame entry's `Last`
/// then measures the whole build as one update. Clearing here
/// makes the transition frame's end record nothing (the
/// `None` case), and the next frame's `First` sets a fresh
/// start.
pub fn reset_phase_mailbox(
    mailbox: Res<RenderPhaseMailbox>,
    mut stats: ResMut<PhaseStats>,
    mut start: ResMut<PhaseUpdateStart>,
) {
    if let Ok(mut accum) = mailbox.0.lock() {
        accum.drain();
    }
    stats.reset(Instant::now());
    start.0 = None;
}

/// Mark the render schedule's start for this frame. Runs in
/// the render world's `ExtractSchedule`.
pub fn phase_mark_render_start(mut start: ResMut<RenderPhaseStart>) {
    start.0 = Some(Instant::now());
}

/// Mark the render schedule's end for this frame and record
/// the render-world CPU duration into the mailbox. Runs in the
/// render world's `RenderSystems::Cleanup` (the last render
/// set — after the graph has executed).
pub fn phase_mark_render_end(
    start: Res<RenderPhaseStart>,
    mailbox: Res<RenderPhaseMailbox>,
) {
    if let Some(t0) = start.0 {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if let Ok(mut accum) = mailbox.0.lock() {
            accum.record(ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flush_reports_avg_fps_max_and_buckets() {
        let mut stats = FrameStats::default();
        // 100 frames at 16.7ms + 10 frames at 50ms + 1 at 120ms.
        for _ in 0..100 {
            stats.record(1.0 / 60.0);
        }
        for _ in 0..10 {
            stats.record(0.050);
        }
        stats.record(0.120);
        let now = Instant::now() + Duration::from_secs(6);
        assert!(stats.window_due(now));
        let line = stats.flush(now).expect("non-empty window flushes");
        // 111 frames, total 2.287s -> avg 20.6ms, 48.5 fps.
        assert!(line.contains("window 0: 111 frames"), "line was: {line}");
        assert!(line.contains("avg 20.6ms"), "line was: {line}");
        assert!(line.contains("48.5 fps"), "line was: {line}");
        assert!(line.contains("max 120.0ms"), "line was: {line}");
        // >16.7ms: the 10x50ms + 1x120ms = 11 (the 1/60s frames
        // are exactly at the boundary — `>` excludes them).
        assert!(line.contains(">16.7ms: 11"), "line was: {line}");
        assert!(line.contains(">33.3ms: 11"), "line was: {line}");
        assert!(line.contains(">50ms: 1"), "line was: {line}");
        assert!(line.contains(">100ms: 1"), "line was: {line}");
        // The next window starts clean at index 1.
        stats.record(0.016);
        let line2 = stats
            .flush(now + Duration::from_secs(6))
            .expect("second window flushes");
        assert!(line2.contains("window 1: 1 frames"), "line was: {line2}");
    }

    #[test]
    fn flush_on_empty_window_logs_nothing() {
        let mut stats = FrameStats::default();
        let now = Instant::now() + Duration::from_secs(6);
        assert!(stats.window_due(now));
        assert!(stats.flush(now).is_none());
        // The window still advances (no stuck start time).
        assert!(!stats.window_due(now + Duration::from_secs(1)));
    }

    #[test]
    fn window_not_due_before_five_seconds() {
        let stats = FrameStats::default();
        assert!(!stats.window_due(Instant::now()));
        assert!(!stats.window_due(Instant::now() + Duration::from_secs(4)));
    }

    #[test]
    fn phase_flush_splits_update_render_and_present() {
        let mut stats = PhaseStats::default();
        // 10 frames: 10 ms update, 75 ms frame each.
        for _ in 0..10 {
            stats.record_update(10.0, 0.075);
        }
        // Render drained: 20 ms avg, 25 ms max, 10 frames.
        stats.drain_render(200.0, 25.0, 10);
        let now = Instant::now() + Duration::from_secs(6);
        assert!(stats.window_due(now));
        let line = stats.flush(now).expect("non-empty window flushes");
        assert!(line.contains("update avg 10.0ms max 10.0ms"), "line was: {line}");
        assert!(line.contains("render avg 20.0ms max 25.0ms"), "line was: {line}");
        assert!(line.contains("frame avg 75.0ms"), "line was: {line}");
        // Present = 75 - 10 - 20 = 45 ms.
        assert!(line.contains("present ~45.0ms"), "line was: {line}");
    }

    #[test]
    fn phase_flush_clamps_a_negative_present_share() {
        let mut stats = PhaseStats::default();
        // Update + render exceed the frame (timer overlap) —
        // the residual clamps at 0, it never goes negative.
        stats.record_update(50.0, 0.060);
        stats.drain_render(30.0, 30.0, 1);
        let now = Instant::now() + Duration::from_secs(6);
        let line = stats.flush(now).expect("non-empty window flushes");
        assert!(line.contains("present ~0.0ms"), "line was: {line}");
    }

    #[test]
    fn phase_flush_on_empty_window_logs_nothing() {
        let mut stats = PhaseStats::default();
        let now = Instant::now() + Duration::from_secs(6);
        assert!(stats.window_due(now));
        assert!(stats.flush(now).is_none());
    }

    #[test]
    fn render_accum_records_and_drains() {
        let mut accum = RenderPhaseAccum::default();
        accum.record(12.5);
        accum.record(20.0);
        let (sum, max, count) = accum.drain();
        assert!((sum - 32.5).abs() < 1e-9);
        assert!((max - 20.0).abs() < 1e-6);
        assert_eq!(count, 2);
        // Drained: the next drain is empty.
        assert_eq!(accum.drain(), (0.0, 0.0, 0));
    }

    #[test]
    fn phase_reset_clears_stats_and_restarts_the_window() {
        let mut stats = PhaseStats::default();
        stats.record_update(50.0, 0.060);
        stats.drain_render(30.0, 30.0, 1);
        let now = Instant::now();
        stats.reset(now);
        // Nothing recorded after the reset: the window is
        // empty and not due.
        assert!(!stats.window_due(now + Duration::from_secs(4)));
        assert!(stats.flush(now + Duration::from_secs(6)).is_none());
        // Recording after the reset starts clean.
        stats.record_update(10.0, 0.020);
        let line = stats
            .flush(now + Duration::from_secs(6))
            .expect("post-reset window flushes");
        assert!(line.contains("update avg 10.0ms"), "line was: {line}");
        assert!(line.contains("frame avg 20.0ms"), "line was: {line}");
    }

    #[test]
    fn reset_on_ingame_entry_clears_a_stale_update_start() {
        // The v0.4.17 phone log's phase window 4 reported
        // update max 45,500 ms: the InGame→Spawning
        // transition frame leaves PhaseUpdateStart as a stale
        // Some (First ran as InGame, Last as Spawning), and
        // the next InGame entry's Last measures the whole
        // build as one update. OnEnter(InGame) must clear it
        // before that Last runs.
        let mut app = App::new();
        app.insert_resource(PhaseUpdateStart(Some(
            Instant::now() - Duration::from_secs(45),
        )));
        app.insert_resource(RenderPhaseMailbox::default());
        app.insert_resource(PhaseStats::default());
        app.add_systems(Update, reset_phase_mailbox);
        app.update();
        let start = app.world().resource::<PhaseUpdateStart>();
        assert!(
            start.0.is_none(),
            "stale update start survives the OnEnter reset"
        );
    }
}
