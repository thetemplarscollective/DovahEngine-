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
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy::diagnostic::{DiagnosticPath, DiagnosticsStore};
use bevy::pbr::StandardMaterial;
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
// CORRECTION (frame-rate phase, §2 of the 2026-11-22
// investigation): the present share is NOT a GPU-wait signal.
// Update and render run in PARALLEL (Bevy pipelined
// rendering), so update + render > frame in nearly every
// steady window and the residual clamps to 0.0 ms — a
// mathematical artifact, not a measurement. It reads 0.0 ms
// whether the GPU is idle or saturated. The §8 "CPU-bound,
// not GPU-bound" verdict, which cited present ~0.0 ms, is
// UNSUPPORTED. The real GPU measurement is the `gpu:` line
// (timestamp queries — see `GpuStats` below); the present
// column stays in the line for log comparability only.
// On the desktop screenshot path the ScheduleRunner ticks at
// 30 Hz, so the present share there is schedule wait, not
// GPU wait — only the update/render averages are meaningful
// on desktop.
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
    /// The render split (frame-rate phase, 2026-11-22):
    /// extract-schedule vs render-schedule wall time.
    /// `split_count` counts frames that recorded a split
    /// (frames without a render-schedule start contribute to
    /// the total only).
    extract_sum_ms: f64,
    rest_sum_ms: f64,
    split_count: u32,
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

    /// Record one frame's render split (extract + rest).
    pub fn record_split(&mut self, extract_ms: f64, rest_ms: f64) {
        self.extract_sum_ms += extract_ms;
        self.rest_sum_ms += rest_ms;
        self.split_count += 1;
    }

    /// Take the accumulated (sum, max, count) and reset.
    pub fn drain(&mut self) -> (f64, f32, u32) {
        let out = (self.sum_ms, self.max_ms, self.count);
        self.sum_ms = 0.0;
        self.max_ms = 0.0;
        self.count = 0;
        out
    }

    /// Take the accumulated split (extract sum, rest sum,
    /// split count) and reset.
    pub fn drain_split(&mut self) -> (f64, f64, u32) {
        let out = (self.extract_sum_ms, self.rest_sum_ms, self.split_count);
        self.extract_sum_ms = 0.0;
        self.rest_sum_ms = 0.0;
        self.split_count = 0;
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

/// The Render schedule's start instant for this frame
/// (render-world resource), written by
/// `phase_mark_render_schedule_start` (Render, before
/// `ExtractCommands`) and read by `phase_mark_render_end`.
/// `None` when the marker did not run (a test app without it)
/// — the end then records the total only, no split.
#[derive(Debug, Resource, Default)]
pub struct RenderScheduleStart(pub Option<Instant>);

/// The PostUpdate schedule's start instant for this frame,
/// written by `phase_mark_postupdate_start` (PostUpdate,
/// ordered before transform propagation) and read by
/// `phase_mark_update_end` (`Last`). `Option` for the same
/// transition-frame reason as `PhaseUpdateStart`: in the
/// Spawning→InGame transition frame PostUpdate runs as
/// Spawning (start skipped) while `Last` runs as InGame.
/// `None` means "no PostUpdate start this frame" and the end
/// records the whole update as one segment (the split is
/// skipped, the total is kept). Cleared by
/// `reset_phase_mailbox` on InGame entry (a stale `Some`
/// from the InGame→Spawning transition frame would otherwise
/// misattribute the whole update to the finish segment).
#[derive(Debug, Resource, Default)]
pub struct PhaseSegmentStart(pub Option<Instant>);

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
    /// The update split (frame-rate phase, 2026-11-22):
    /// `logic` = First→PostUpdate-start (game logic + input +
    /// Bevy pre-work), `finish` = PostUpdate-start→Last-end
    /// (transform propagation + UI + Last bookkeeping). The
    /// boundary is approximate (see
    /// `phase_mark_postupdate_start`); frames without a
    /// segment start contribute to the total only.
    update_logic_total_ms: f64,
    update_finish_total_ms: f64,
    update_split_frames: u32,
    frame_total_ms: f64,
    render_total_ms: f64,
    render_max_ms: f32,
    render_frames: u32,
    /// The render split: `extract` = ExtractSchedule wall
    /// time, `rest` = Render-schedule wall time (prepare /
    /// queue / graph CPU + GPU backpressure). Frames without
    /// a render-schedule start contribute to the total only.
    render_extract_total_ms: f64,
    render_rest_total_ms: f64,
    render_split_frames: u32,
}

impl Default for PhaseStats {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            window_index: 0,
            frames: 0,
            update_total_ms: 0.0,
            update_max_ms: 0.0,
            update_logic_total_ms: 0.0,
            update_finish_total_ms: 0.0,
            update_split_frames: 0,
            frame_total_ms: 0.0,
            render_total_ms: 0.0,
            render_max_ms: 0.0,
            render_frames: 0,
            render_extract_total_ms: 0.0,
            render_rest_total_ms: 0.0,
            render_split_frames: 0,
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

    /// Record one frame's update split (logic + finish, see
    /// the field docs). Called only when the frame had a
    /// PostUpdate start; frames without one contribute to the
    /// total only, so `update_split_frames <= frames`.
    pub fn record_update_split(&mut self, logic_ms: f64, finish_ms: f64) {
        self.update_logic_total_ms += logic_ms;
        self.update_finish_total_ms += finish_ms;
        self.update_split_frames += 1;
    }

    /// Fold in drained render-world durations for the window.
    pub fn drain_render(&mut self, sum_ms: f64, max_ms: f32, count: u32) {
        self.render_total_ms += sum_ms;
        if max_ms > self.render_max_ms {
            self.render_max_ms = max_ms;
        }
        self.render_frames += count;
    }

    /// Fold in drained render-split durations (extract + rest)
    /// for the window.
    pub fn drain_render_split(&mut self, extract_sum_ms: f64, rest_sum_ms: f64, count: u32) {
        self.render_extract_total_ms += extract_sum_ms;
        self.render_rest_total_ms += rest_sum_ms;
        self.render_split_frames += count;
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
        self.update_logic_total_ms = 0.0;
        self.update_finish_total_ms = 0.0;
        self.update_split_frames = 0;
        self.frame_total_ms = 0.0;
        self.render_total_ms = 0.0;
        self.render_max_ms = 0.0;
        self.render_frames = 0;
        self.render_extract_total_ms = 0.0;
        self.render_rest_total_ms = 0.0;
        self.render_split_frames = 0;
    }

    /// Whether the current window is due (same cadence as
    /// [`FrameStats`]).
    pub fn window_due(&self, now: Instant) -> bool {
        now.duration_since(self.window_start).as_secs_f64() >= PERF_WINDOW_SECS
    }

    /// Format the window's summary line and reset. Returns
    /// `None` when no frames were recorded. The present share
    /// is the residual (frame − update − render, clamped at 0)
    /// — it is NOT a GPU-wait signal (see the module docs:
    /// pipelining makes the residual 0.0 ms whether the GPU is
    /// idle or saturated). The `gpu:` line is the GPU
    /// measurement.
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
        let mut line = format!(
            "perf phase: window {}: update avg {:.1}ms max {:.1}ms, render avg {:.1}ms max {:.1}ms, frame avg {:.1}ms, present ~{:.1}ms",
            self.window_index,
            update_avg,
            self.update_max_ms,
            render_avg,
            self.render_max_ms,
            frame_avg,
            present_avg,
        );
        // The splits are appended (never interleaved) so the
        // old prefix compares byte-for-byte with prior phone
        // logs. A window with no split frames logs the old
        // format (no split segment at all).
        if self.update_split_frames > 0 {
            let n = self.update_split_frames as f64;
            line.push_str(&format!(
                ", update split logic {:.1} / finish {:.1}ms",
                self.update_logic_total_ms / n,
                self.update_finish_total_ms / n,
            ));
        }
        if self.render_split_frames > 0 {
            let n = self.render_split_frames as f64;
            line.push_str(&format!(
                ", render split extract {:.1} / rest {:.1}ms",
                self.render_extract_total_ms / n,
                self.render_rest_total_ms / n,
            ));
        }
        self.window_index += 1;
        self.frames = 0;
        self.update_total_ms = 0.0;
        self.update_max_ms = 0.0;
        self.update_logic_total_ms = 0.0;
        self.update_finish_total_ms = 0.0;
        self.update_split_frames = 0;
        self.frame_total_ms = 0.0;
        self.render_total_ms = 0.0;
        self.render_max_ms = 0.0;
        self.render_frames = 0;
        self.render_extract_total_ms = 0.0;
        self.render_rest_total_ms = 0.0;
        self.render_split_frames = 0;
        self.window_start = now;
        Some(line)
    }
}

/// Mark the main schedule's start for this frame. Runs in
/// `First`, InGame-gated.
pub fn phase_mark_update_start(mut start: ResMut<PhaseUpdateStart>) {
    start.0 = Some(Instant::now());
}

/// Mark the PostUpdate schedule's start for this frame. Runs
/// in `PostUpdate`, InGame-gated, ordered before
/// `TransformSystems::Propagate` — so the update split
/// measures (First→PostUpdate-start) = game logic + input +
/// Bevy pre-work, and (PostUpdate-start→Last-end) = transform
/// propagation + UI + Last bookkeeping. The boundary is
/// approximate: Bevy UI layout runs in PostUpdate without an
/// ordering constraint vs this marker, so it may land on
/// either side (during gameplay, with no Bevy menus open, its
/// cost is ~0). Our only PostUpdate system (the Ruffle
/// dialogue UI refresh) lands in the finish segment.
pub fn phase_mark_postupdate_start(mut start: ResMut<PhaseSegmentStart>) {
    start.0 = Some(Instant::now());
}

/// Mark the main schedule's end for this frame and record the
/// update duration + frame delta (+ the update split when the
/// frame had a PostUpdate start). Runs in `Last`,
/// InGame-gated. Takes the start (`None` after): in the
/// transition frame `First` ran as Spawning so there is no
/// start, and the end records nothing rather than a stale
/// ~56 s (see `PhaseUpdateStart`). The segment start is
/// taken the same way (`None` after): a frame without a
/// PostUpdate start contributes to the total only.
pub fn phase_mark_update_end(
    mut start: ResMut<PhaseUpdateStart>,
    mut segment: ResMut<PhaseSegmentStart>,
    time: Res<Time>,
    mut stats: ResMut<PhaseStats>,
) {
    if let Some(t0) = start.0.take() {
        let end = Instant::now();
        let update_ms = end.duration_since(t0).as_secs_f64() * 1000.0;
        stats.record_update(update_ms, time.delta_secs());
        if let Some(t1) = segment.0.take() {
            let logic_ms = t1.duration_since(t0).as_secs_f64() * 1000.0;
            let finish_ms = end.duration_since(t1).as_secs_f64() * 1000.0;
            stats.record_update_split(logic_ms, finish_ms);
        }
    }
}

/// Drain the render mailbox into the window stats and log the
/// phase summary when due. Registered InGame-only from
/// `RuffleHudPlugin`, alongside `log_frame_time`. The GPU
/// diagnostics are consumed EVERY frame (before the window
/// check) — the store's histories hold one frame's
/// measurements, and skipping a frame would drop them. The
/// `gpu:` line flushes with the phase line (same window, same
/// index) — never alone, so the two lines always pair up.
pub fn log_phase_time(
    mailbox: Res<RenderPhaseMailbox>,
    mut stats: ResMut<PhaseStats>,
    mut gpu: ResMut<GpuStats>,
    store: Option<ResMut<DiagnosticsStore>>,
) {
    if let Some(mut store) = store {
        gpu.record_frame(&mut store);
    }
    let now = Instant::now();
    if stats.window_due(now) {
        if let Ok(mut accum) = mailbox.0.lock() {
            let (sum, max, count) = accum.drain();
            stats.drain_render(sum, max, count);
            let (extract_sum, rest_sum, split_count) = accum.drain_split();
            stats.drain_render_split(extract_sum, rest_sum, split_count);
        }
        if let Some(line) = stats.flush(now) {
            crate::startup_log::log(&line);
            if let Some(gpu_line) = gpu.flush() {
                crate::startup_log::log(&gpu_line);
            }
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
///
/// The GPU stats reset with it (`GpuStats::reset`): the
/// store's histories hold Spawning frames, and the first
/// InGame frame must clear them, not record them.
///
/// The segment start clears with it too: the InGame→Spawning
/// transition frame sets `PhaseSegmentStart` in PostUpdate
/// (as InGame) but `Last` runs as Spawning (end skipped),
/// leaving a stale `Some` that would otherwise misattribute
/// the next InGame entry's first update to the finish
/// segment.
/// P2 feature probe (2026-11-23): one-shot log of the GPU's
/// texture-compression feature bits — the decisive answer to
/// whether native BC uploads are possible on this device.
/// Adapter features = what the driver offers; device features
/// = what Bevy enabled (Functionality priority requests all
/// adapter features, so the two should agree; a disagreement
/// would mean Bevy declined a bit the driver offers). Fires
/// once when both resources exist; never fires in headless
/// runs where the render world never initialises. Not
/// Android-gated: the desktop (lavapipe) line is the control
/// proving the probe itself works.
pub fn log_gpu_features_once(
    mut fired: Local<bool>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapter>>,
    device: Option<Res<bevy::render::renderer::RenderDevice>>,
) {
    if *fired {
        return;
    }
    let (Some(adapter), Some(device)) = (adapter, device) else {
        return;
    };
    *fired = true;
    let af = adapter.features();
    let df = device.features();
    let bc = bevy::render::render_resource::WgpuFeatures::TEXTURE_COMPRESSION_BC;
    let astc = bevy::render::render_resource::WgpuFeatures::TEXTURE_COMPRESSION_ASTC;
    let etc2 = bevy::render::render_resource::WgpuFeatures::TEXTURE_COMPRESSION_ETC2;
    crate::startup_log::log(&format!(
        "gpu: adapter_features bc={} astc={} etc2={} | device_features bc={} astc={} etc2={}",
        af.contains(bc),
        af.contains(astc),
        af.contains(etc2),
        df.contains(bc),
        df.contains(astc),
        df.contains(etc2),
    ));
}

pub fn reset_phase_mailbox(
    mailbox: Res<RenderPhaseMailbox>,
    mut stats: ResMut<PhaseStats>,
    mut start: ResMut<PhaseUpdateStart>,
    mut segment: ResMut<PhaseSegmentStart>,
    mut gpu: ResMut<GpuStats>,
) {
    if let Ok(mut accum) = mailbox.0.lock() {
        accum.drain();
        accum.drain_split();
    }
    stats.reset(Instant::now());
    start.0 = None;
    segment.0 = None;
    gpu.reset();
}

/// Mark the render schedule's start for this frame. Runs in
/// the render world's `ExtractSchedule`.
pub fn phase_mark_render_start(mut start: ResMut<RenderPhaseStart>) {
    start.0 = Some(Instant::now());
}

/// Mark the Render schedule's start for this frame (the
/// extract/render boundary). Runs in the render world's
/// `Render` schedule, ordered before
/// `RenderSystems::ExtractCommands` (the first render set) —
/// so the split measures (ExtractSchedule-start →
/// Render-start) = extract, and (Render-start → Cleanup-end)
/// = the rest (prepare / queue / graph CPU + GPU
/// backpressure). The gap between the schedules (schedule
/// switching) is negligible and lands in extract.
pub fn phase_mark_render_schedule_start(mut start: ResMut<RenderScheduleStart>) {
    start.0 = Some(Instant::now());
}

/// M-7b (Step 0): the render-world release observer's memory —
/// the previous frame's `RenderAssets<GpuImage>` key set + a
/// render-frame counter (one per `RenderSystems::Cleanup` run).
/// Kept as `Local` state in [`phase_mark_render_end`] so no
/// resource registration is needed. `pub(crate)`: the type
/// appears in that `pub` system's signature, and the system is
/// registered from another module (`ruffle.rs`), so a private
/// type would not compile there.
#[derive(Default)]
pub(crate) struct M7bRenderState {
    prev: HashSet<AssetId<Image>>,
    frame: u64,
}

/// M-7b (Step 0): the identities released between two frames'
/// render-world key sets — present in `prev`, absent in
/// `current`. Sorted by their formatted id for a stable log
/// order (HashSet iteration is arbitrary). Pure — unit-tested.
fn m7b_removed(
    prev: &HashSet<AssetId<Image>>,
    current: &HashSet<AssetId<Image>>,
) -> Vec<AssetId<Image>> {
    let mut removed: Vec<(String, AssetId<Image>)> = prev
        .difference(current)
        .map(|id| (format!("{id}"), *id))
        .collect();
    removed.sort_by(|a, b| a.0.cmp(&b.0));
    removed.into_iter().map(|(_, id)| id).collect()
}

/// M-7b (Step 0): format one render-world release line. The
/// elapsed time comes from the startup log's `[+...s]` prefix
/// (there is no elapsed accessor — the logger owns the clock);
/// the frame is the render-frame counter. This is level (b)
/// render-world resource release ONLY: the `RenderAssets`
/// entry disappearing means the render world dropped the GPU
/// resource. It does NOT claim actual GPU memory reclamation
/// (level (c), unmeasured on this phone), and it does NOT
/// observe main-world asset removal (level (a), Cortana's
/// m7a: line). The correlation with the old scene's identities
/// happens post-hoc from the log (Cortana's `m7:` line records
/// the old-scene set).
fn format_m7b_line(frame: u64, removed: &[AssetId<Image>]) -> String {
    let ids = removed
        .iter()
        .map(|id| format!("{id}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "m7b: render frame {frame}: {} image(s) released from render world: {ids}",
        removed.len()
    )
}

/// Mark the render schedule's end for this frame and record
/// the render-world CPU duration into the mailbox (+ the
/// render split when the frame had a Render-schedule start).
/// Runs in the render world's `RenderSystems::Cleanup` (the
/// last render set — after the graph has executed).
///
/// M-7b (Step 0): this system also observes render-world image
/// releases. `RenderAssets` removals are processed during the
/// Render schedule (before Cleanup), so by the time this runs
/// the current key set is the post-removal state — the
/// difference from the previous frame's set is exactly the
/// images the render world released this frame. One `m7b:`
/// line per frame in which removals occurred (silent frames
/// log nothing). Observation only: nothing here touches the
/// render assets.
pub fn phase_mark_render_end(
    start: Res<RenderPhaseStart>,
    schedule_start: Res<RenderScheduleStart>,
    mailbox: Res<RenderPhaseMailbox>,
    render_images: Option<
        Res<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    >,
    mut m7b: Local<M7bRenderState>,
) {
    if let Some(t0) = start.0 {
        let end = Instant::now();
        let ms = end.duration_since(t0).as_secs_f64() * 1000.0;
        if let Ok(mut accum) = mailbox.0.lock() {
            accum.record(ms);
            if let Some(t1) = schedule_start.0 {
                let extract_ms = t1.duration_since(t0).as_secs_f64() * 1000.0;
                let rest_ms = end.duration_since(t1).as_secs_f64() * 1000.0;
                accum.record_split(extract_ms, rest_ms);
            }
        }
    }
    // M-7b: one render frame counted per Cleanup run.
    m7b.frame += 1;
    match render_images.as_deref() {
        Some(render_images) => {
            let current: HashSet<AssetId<Image>> =
                render_images.iter().map(|(id, _)| id).collect();
            let removed = m7b_removed(&m7b.prev, &current);
            if !removed.is_empty() {
                crate::startup_log::log(&format_m7b_line(m7b.frame, &removed));
            }
            m7b.prev = current;
        }
        // No render-image assets in this render app (a minimal
        // or headless setup): clear the memory so no stale set
        // can produce a spurious removal line later.
        None => {
            m7b.prev.clear();
        }
    }
}

// ---------------------------------------------------------------------------
// GPU timing (frame-rate phase, 2026-11-22): wgpu timestamp
// queries via Bevy's RenderDiagnosticsPlugin.
//
// This is the measurement the §2 correction calls for: the
// present residual cannot separate GPU time from CPU render
// time, so the split is taken from Bevy's own per-pass spans
// instead. `RenderDiagnosticsPlugin` (added on both app paths
// in lib.rs) records each render pass's CPU + GPU elapsed time
// into the `DiagnosticsStore` — GPU time via wgpu timestamp
// queries on Vulkan/DX12, CPU time only on other backends —
// and [`GpuStats`] accumulates it per 5 s window into a
// `gpu:` line next to the `perf phase:` line.
//
// Which spans exist depends on the scene + the passes Bevy
// runs: the main passes, the shadow pass, clustering, mesh
// preprocessing, and the sky are the ones that matter here. A
// span that never appears (SSAO off, no transmissive pass) is
// omitted from the line, never faked as 0.
//
// Two honesty notes:
// - The values lag 1–2 frames (async timestamp readback);
//   window averages don't care.
// - The Ruffle HUD's GPU time is NOT here: Ruffle renders on
//   its own wgpu queue, and Bevy's recorder only sees Bevy's
//   passes. The `perf ruffle:` render column is Ruffle's
//   CPU-side command-build time (`player.render()` wall time
//   in the harness), not GPU execution.
//
// Cost: one timestamp-query resolve encoder + buffer readback
// per frame (Bevy's plugin), plus one DiagnosticsStore lookup
// per span per frame here — negligible next to a 40+ ms frame.

/// Render passes whose GPU/CPU time the `gpu:` line reports.
/// These are the span names Bevy's own nodes record (the
/// main passes in bevy_core_pipeline, the shadow pass +
/// clustering + preprocessing in bevy_pbr). Kept in this
/// order in the line, so windows compare column by column.
const GPU_SPANS: &[&str] = &[
    "main_opaque_pass_3d",
    "main_transparent_pass_3d",
    "main_transmissive_pass_3d",
    "per_view_shadow_pass",
    "clustering",
    "early_mesh_preprocessing",
    "late_mesh_preprocessing",
    "render_sky",
    "ssao",
    "ssr",
    "volumetric_lighting",
    "deferred_lighting",
    // §57 (EDI GPU-timestamp investigation): encoder-level
    // spans bracketing render work. In-render-pass timestamps
    // read 0.0 on the Adreno tiler; these decide whether
    // encoder-level timestamps CAN time render work on this
    // device (tonemapping gpu > 0) and measure the point-light
    // shadow cost directly (auxiliary_views — D8 sized).
    "tonemapping",
    "auxiliary_views",
];

/// One span's accumulated per-frame times for a window.
/// `gpu_frames` counts FRAMES in which the span recorded at
/// least one GPU measurement (not measurements — the shadow
/// pass records one per cubemap face, so the average is the
/// per-frame shadow total, not the per-face time).
#[derive(Debug, Default, Clone, Copy)]
struct GpuSpanAccum {
    gpu_sum_ms: f64,
    gpu_frames: u32,
    cpu_sum_ms: f64,
    cpu_frames: u32,
}

/// Accumulated GPU/CPU per-pass times for one window. Pure
/// data — `record_frame` / `flush` are unit-tested with a
/// real `DiagnosticsStore` (no Bevy app).
#[derive(Debug, Resource)]
pub struct GpuStats {
    window_index: u32,
    spans: HashMap<&'static str, GpuSpanAccum>,
    /// Precomputed `render/<span>/elapsed_gpu|elapsed_cpu`
    /// paths (built once — no per-frame allocation).
    paths: Vec<(&'static str, DiagnosticPath, DiagnosticPath)>,
    /// False until the first `record_frame` after a reset:
    /// that call only clears the store's histories (they hold
    /// Spawning frames, which are not InGame frames) and
    /// records nothing.
    primed: bool,
    /// Whether the "no render diagnostics" note has been
    /// logged (once per app run — the absence is signal, but
    /// not once per window).
    absence_noted: bool,
}

impl Default for GpuStats {
    fn default() -> Self {
        Self {
            window_index: 0,
            spans: HashMap::new(),
            paths: GPU_SPANS
                .iter()
                .map(|span| {
                    (
                        *span,
                        DiagnosticPath::new(format!("render/{span}/elapsed_gpu")),
                        DiagnosticPath::new(format!("render/{span}/elapsed_cpu")),
                    )
                })
                .collect(),
            primed: false,
            absence_noted: false,
        }
    }
}

/// Sum a diagnostic's history and clear it, returning the
/// sum — `None` when the diagnostic does not exist or has no
/// measurements. Summing (not `value()`) matters: a span may
/// record several measurements per frame (the shadow pass
/// records one per cubemap face), and `value()` returns only
/// the latest. Clearing every frame keeps the store's
/// 120-measurement history cap from ever binding.
fn consume_history(store: &mut DiagnosticsStore, path: &DiagnosticPath) -> Option<f64> {
    let diagnostic = store.get_mut(path)?;
    let mut sum = 0.0;
    let mut count = 0u32;
    for value in diagnostic.values() {
        sum += *value;
        count += 1;
    }
    diagnostic.clear_history();
    if count > 0 {
        Some(sum)
    } else {
        None
    }
}

impl GpuStats {
    /// Consume this frame's render diagnostics from the store
    /// (one call per frame, from `log_phase_time`, after
    /// PreUpdate's `sync_diagnostics` — so the histories hold
    /// exactly this frame's measurements).
    pub fn record_frame(&mut self, store: &mut DiagnosticsStore) {
        // Consume first (borrows only the paths + the store),
        // then fold into the spans — the two borrows of `self`
        // cannot overlap. A fixed array, not a Vec: no
        // per-frame allocation.
        let mut frame: [(Option<f64>, Option<f64>); GPU_SPANS.len()] =
            [(None, None); GPU_SPANS.len()];
        for (i, (_, gpu_path, cpu_path)) in self.paths.iter().enumerate() {
            frame[i] = (
                consume_history(store, gpu_path),
                consume_history(store, cpu_path),
            );
        }
        if !self.primed {
            // First frame after a reset: the histories held
            // Spawning frames — consumed above, recorded
            // nowhere.
            self.primed = true;
            return;
        }
        for (i, span) in GPU_SPANS.iter().enumerate() {
            let (gpu, cpu) = frame[i];
            if gpu.is_none() && cpu.is_none() {
                continue;
            }
            let accum = self.spans.entry(span).or_default();
            if let Some(sum) = gpu {
                accum.gpu_sum_ms += sum;
                accum.gpu_frames += 1;
            }
            if let Some(sum) = cpu {
                accum.cpu_sum_ms += sum;
                accum.cpu_frames += 1;
            }
        }
    }

    /// Reset for a new InGame entry (called from
    /// `reset_phase_mailbox`): drop the window's spans and
    /// un-prime, so the first frame after entry clears the
    /// Spawning histories instead of recording them. The
    /// window index is NOT reset (it counts windows, like
    /// `PhaseStats`), and the absence note stays once-per-run.
    pub fn reset(&mut self) {
        self.spans.clear();
        self.primed = false;
    }

    /// Format the window's `gpu:` line and reset. Returns
    /// `None` when no span recorded anything this window —
    /// except the first such window, which logs the absence
    /// note instead (a missing plugin or unsupported queries
    /// is signal, once).
    pub fn flush(&mut self) -> Option<String> {
        if self.spans.is_empty() {
            if self.absence_noted {
                return None;
            }
            self.absence_noted = true;
            return Some(
                "gpu: no render diagnostics (timestamp queries unsupported or RenderDiagnosticsPlugin absent)"
                    .to_string(),
            );
        }
        let mut parts: Vec<String> = Vec::new();
        for span in GPU_SPANS {
            let Some(accum) = self.spans.get(span) else {
                continue;
            };
            let gpu = if accum.gpu_frames > 0 {
                format!("gpu {:.1}", accum.gpu_sum_ms / accum.gpu_frames as f64)
            } else {
                "gpu n/a".to_string()
            };
            let cpu = if accum.cpu_frames > 0 {
                format!("cpu {:.1}", accum.cpu_sum_ms / accum.cpu_frames as f64)
            } else {
                "cpu n/a".to_string()
            };
            parts.push(format!("{span} {gpu} {cpu}"));
        }
        let line = format!("gpu: window {}: {}", self.window_index, parts.join(", "));
        self.window_index += 1;
        self.spans.clear();
        Some(line)
    }
}

// ---------------------------------------------------------------------------
// Continuous memory telemetry (crash investigation, v0.4.19+).
// The Trader crashes left no panic and no error, so memory is the
// missing axis: RSS growth, system-wide pressure, and page faults
// distinguish a memory-pressure death from a driver/thermal one.
// One `mem:` line every 5 s while InGame (the final 30 s before a
// crash is ~6 lines) plus one line on entering InGame — right
// after a scene build — so every build boundary is sampled too.
//
// The line carries what is actually available, and omits what is
// not — nothing is faked:
//   - process: RSS + peak RSS (VmHWM) + swapped (VmSwap) +
//     page faults (min/maj), all from /proc.
//   - system: MemAvailable / MemTotal + SwapFree / SwapTotal
//     (zram exhaustion is what lmkd cited in the 2026-11-20
//     kill) + PSI (some/full avg10).
//   - engine: asset-store counts (Images/Meshes/Materials — the
//     GPU-side proxy: every Image is one GPU texture) + the
//     texture cache's own accounting (ready/decoded-uploaded/
//     evictions).
// GPU memory itself is NOT measured: wgpu 30.0.2 exposes no
// memory-usage query (VK_EXT_memory_budget is not surfaced by
// wgpu). The mem: line's `img gpu est` / `mesh gpu` segments
// are ESTIMATES from the upload mirror (Order 5 + P4) —
// inferred payload, never labelled as measured physical GPU
// allocation. See the handoff doc.

/// One memory sample: every field is `Option` — a missing /proc
/// file or resource omits its segment from the line instead of
/// faking a 0.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MemorySample {
    pub rss_mb: Option<u64>,
    pub peak_rss_mb: Option<u64>,
    pub swap_mb: Option<u64>,
    pub sys_total_mb: Option<u64>,
    pub sys_avail_mb: Option<u64>,
    /// System swap (total, free) MB — `None` when unreadable;
    /// a (0, 0) total means no swap is configured and the
    /// formatter omits the segment.
    pub sys_swap_mb: Option<(u64, u64)>,
    pub psi_some_avg10: Option<f32>,
    pub psi_full_avg10: Option<f32>,
    pub min_faults: Option<u64>,
    pub maj_faults: Option<u64>,
    /// Swap I/O counters from /proc/vmstat (Order 5):
    /// (pswpin, pswpout) pages since boot. SYSTEM-wide, not
    /// per-process — the swap-activity side of the fault
    /// story (/proc/self/status does not separate file-backed
    /// faults from swap faults).
    pub pswpin: Option<u64>,
    pub pswpout: Option<u64>,
    /// Hottest thermal zone in °C (Order 5).
    pub thermal_max_c: Option<f32>,
    /// cpu0's current frequency in MHz (Order 5).
    pub cpu_freq_mhz: Option<u64>,
    pub images: Option<usize>,
    pub meshes: Option<usize>,
    pub materials: Option<usize>,
    pub cache_ready: Option<usize>,
    /// The cache's decoded-byte accounting in MB — HISTORICAL
    /// decoded/uploaded bytes, NOT memory currently held (the
    /// CPU Vec is freed at extraction; EDI's Order 4 finding).
    /// Named `decoded`, never `held`, for exactly that reason.
    pub cache_decoded_mb: Option<u64>,
    pub cache_evictions: Option<u64>,
}

/// Format one `mem:` line body from a sample. Pure —
/// unit-tested. Segments with no data are omitted; a sample
/// with nothing at all formats as `(no memory data)`.
pub fn format_memory_line(sample: &MemorySample) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(rss) = sample.rss_mb {
        let peak = sample
            .peak_rss_mb
            .map(|p| format!(" (peak {p} MB)"))
            .unwrap_or_default();
        parts.push(format!("RSS {rss} MB{peak}"));
    }
    if let Some(swap) = sample.swap_mb {
        parts.push(format!("swap {swap} MB"));
    }
    if let (Some(total), Some(avail)) = (sample.sys_total_mb, sample.sys_avail_mb) {
        parts.push(format!("sys avail {avail}/{total} MB"));
    }
    if let Some((total, free)) = sample.sys_swap_mb {
        // Total 0 = no swap configured: omit, don't print 0/0.
        if total > 0 {
            parts.push(format!("sys swap free {free}/{total} MB"));
        }
    }
    if let (Some(some), Some(full)) = (sample.psi_some_avg10, sample.psi_full_avg10) {
        parts.push(format!("psi some {some:.2} full {full:.2}"));
    }
    if let (Some(min), Some(maj)) = (sample.min_faults, sample.maj_faults) {
        parts.push(format!("faults {min}/{maj}"));
    }
    let mut assets: Vec<String> = Vec::new();
    if let Some(n) = sample.images {
        assets.push(format!("img {n}"));
    }
    if let Some(n) = sample.meshes {
        assets.push(format!("mesh {n}"));
    }
    if let Some(n) = sample.materials {
        assets.push(format!("mat {n}"));
    }
    if !assets.is_empty() {
        parts.push(format!("assets {}", assets.join(" ")));
    }
    if let Some(ready) = sample.cache_ready {
        // P1(a) (Order 4 follow-up): the cache's MB figure is
        // HISTORICAL decoded bytes, not current RAM (the CPU
        // Vec is freed at extraction — EDI's Order 4 finding).
        // "held" claimed otherwise; "decoded/uploaded" says
        // what it is. Same wording as CacheStats::summary
        // (9a4a8a3). The number is unchanged.
        let decoded = sample
            .cache_decoded_mb
            .map(|m| format!(" {m} MB decoded/uploaded"))
            .unwrap_or_default();
        let evict = sample
            .cache_evictions
            .map(|e| format!(" {e} evict"))
            .unwrap_or_default();
        parts.push(format!("cache {ready} ready{decoded}{evict}"));
    }
    // Order 5 additions, appended AFTER the last pre-existing
    // segment so the old prefix compares byte-for-byte with
    // prior phone logs.
    if let (Some(pin), Some(pout)) = (sample.pswpin, sample.pswpout) {
        parts.push(format!("swapio {pin}/{pout}"));
    }
    if let Some(c) = sample.thermal_max_c {
        parts.push(format!("thermal {c:.1} C"));
    }
    if let Some(mhz) = sample.cpu_freq_mhz {
        parts.push(format!("cpu {mhz} MHz"));
    }
    if parts.is_empty() {
        "(no memory data)".to_string()
    } else {
        parts.join(", ")
    }
}

/// Capture a sample from /proc + the asset stores + the texture
/// cache. Best-effort everywhere: a missing file or resource
/// leaves its field `None`.
pub fn capture_memory_sample(
    images: Option<&Assets<Image>>,
    meshes: Option<&Assets<Mesh>>,
    materials: Option<&Assets<StandardMaterial>>,
    cache: Option<&crate::texdecode::TextureCache>,
) -> MemorySample {
    let (sys_total_mb, sys_avail_mb) = match crate::startup_log::meminfo_mb() {
        Some((total, avail)) => (Some(total), Some(avail)),
        None => (None, None),
    };
    let sys_swap_mb = crate::startup_log::swapinfo_mb();
    let (psi_some_avg10, psi_full_avg10) = match crate::startup_log::memory_pressure() {
        Some((some, full)) => (Some(some), Some(full)),
        None => (None, None),
    };
    let (min_faults, maj_faults) = match crate::startup_log::page_faults() {
        Some((min, maj)) => (Some(min), Some(maj)),
        None => (None, None),
    };
    let (pswpin, pswpout) = match crate::startup_log::vmstat_swap() {
        Some((pin, pout)) => (Some(pin), Some(pout)),
        None => (None, None),
    };
    let (cache_ready, cache_decoded_mb, cache_evictions) = match cache {
        Some(c) => {
            let s = c.stats();
            (
                Some(s.ready),
                Some(s.bytes / (1024 * 1024)),
                Some(s.evictions),
            )
        }
        None => (None, None, None),
    };
    MemorySample {
        rss_mb: crate::startup_log::rss_mb(),
        peak_rss_mb: crate::startup_log::peak_rss_mb(),
        swap_mb: crate::startup_log::swap_mb(),
        sys_total_mb,
        sys_avail_mb,
        sys_swap_mb,
        psi_some_avg10,
        psi_full_avg10,
        min_faults,
        maj_faults,
        pswpin,
        pswpout,
        thermal_max_c: crate::startup_log::thermal_max_c(),
        cpu_freq_mhz: crate::startup_log::cpu_freq_mhz(),
        images: images.map(|a| a.len()),
        meshes: meshes.map(|a| a.len()),
        materials: materials.map(|a| a.len()),
        cache_ready,
        cache_decoded_mb,
        cache_evictions,
    }
}

/// Window timer for the memory heartbeat (same 5 s cadence as
/// the perf windows).
#[derive(Debug, Resource)]
pub struct MemoryStats {
    window_start: Instant,
    window_index: u32,
}

impl Default for MemoryStats {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            window_index: 0,
        }
    }
}

impl MemoryStats {
    /// Whether the current window is due (same cadence as
    /// [`FrameStats`]).
    pub fn window_due(&self, now: Instant) -> bool {
        now.duration_since(self.window_start).as_secs_f64() >= PERF_WINDOW_SECS
    }

    /// Advance to the next window; returns the index of the
    /// window just ended (for the log line's label).
    pub fn next_window(&mut self, now: Instant) -> u32 {
        let index = self.window_index;
        self.window_index += 1;
        self.window_start = now;
        index
    }

    /// Restart the cadence (called on entering InGame, so the
    /// first periodic line lands 5 s into play).
    pub fn reset(&mut self, now: Instant) {
        self.window_start = now;
    }
}

/// Log one `mem:` line every 5 s while InGame (registered in
/// `RuffleHudPlugin`, alongside `log_frame_time`).
/// Write-through via `startup_log::log` — the line is on disk
/// before the system returns, so a crash loses at most the
/// current window.
pub fn log_memory(
    mut stats: ResMut<MemoryStats>,
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    materials: Option<Res<Assets<StandardMaterial>>>,
    cache: Option<Res<crate::texdecode::TextureCache>>,
    mirror: Option<Res<AssetUploadMirror>>,
) {
    let now = Instant::now();
    if !stats.window_due(now) {
        return;
    }
    let index = stats.next_window(now);
    let sample = capture_memory_sample(
        images.as_deref(),
        meshes.as_deref(),
        materials.as_deref(),
        cache.as_deref(),
    );
    log_sample(
        &format!("window {index}"),
        &sample,
        mirror.as_deref(),
    );
}

/// Log one `mem:` line immediately on entering InGame — the
/// "at every scene build" sample (the build completes right
/// before this transition) — and restart the 5 s cadence.
pub fn log_memory_on_enter(
    mut stats: ResMut<MemoryStats>,
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    materials: Option<Res<Assets<StandardMaterial>>>,
    cache: Option<Res<crate::texdecode::TextureCache>>,
    mirror: Option<Res<AssetUploadMirror>>,
) {
    let now = Instant::now();
    stats.reset(now);
    let sample = capture_memory_sample(
        images.as_deref(),
        meshes.as_deref(),
        materials.as_deref(),
        cache.as_deref(),
    );
    log_sample("entry", &sample, mirror.as_deref());
}

/// Bytes of one asset's GPU payload, split the way
/// `GpuMesh::byte_len` splits them (P4): vertex buffers,
/// index buffers, and "other" (morph-target textures).
/// For images the payload is the whole pixel `Vec`, carried
/// in the vertex slot (the image formatter prints it as one
/// number, so the split is only visible for meshes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MirrorEntry {
    vtx_bytes: u64,
    idx_bytes: u64,
    other_bytes: u64,
    /// True once the main-world copy's data has been moved
    /// out by extraction (image `data` is None / mesh
    /// `try_attributes` errors). The entry then counts
    /// toward the GPU estimate instead of the CPU-resident
    /// total, until the asset is removed.
    extracted: bool,
}

impl MirrorEntry {
    fn total(&self) -> u64 {
        self.vtx_bytes + self.idx_bytes + self.other_bytes
    }
}

/// Snapshot of the upload mirror's aggregates, in bytes.
/// `gpu` figures are ESTIMATES (see the module docs on
/// `AssetUploadMirror`); `extracted` figures are exact
/// cumulative counts of payload the main world handed off.
/// `cpu` figures are the CURRENT upload backlog: asset data
/// still resident in the main world, awaiting extraction
/// (M-3, Step 0 — the mesh side was missing before: the old
/// snapshot never summed un-extracted mesh bytes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UploadSnapshot {
    pub img_cpu_bytes: u64,
    pub mesh_cpu_bytes: u64,
    pub img_gpu_est_bytes: u64,
    pub img_extracted_cum_bytes: u64,
    pub mesh_gpu_vtx_bytes: u64,
    pub mesh_gpu_idx_bytes: u64,
    pub mesh_gpu_other_bytes: u64,
    pub mesh_extracted_cum_bytes: u64,
}

/// Main-world mirror of asset extraction (P1(b) + P4).
///
/// Bevy moves each asset's pixel/vertex data out of the main
/// world on the first extraction (`take_gpu_data`), so a
/// 5 s-cadence scan sees everything already extracted. The
/// mirror runs every frame in `Last` — after all `Update`
/// adds, before extraction — and watches each asset's data
/// disappear: the frame an asset's data goes from present to
/// absent is the frame it was extracted, and its bytes join
/// the cumulative extracted total. Assets removed from the
/// store drop out of the current GPU estimate (the cumulative
/// totals keep them — they were uploaded once).
///
/// Honest labels: the mirror measures cumulative EXTRACTED,
/// not uploaded. Upload lags extraction by the pending queue
/// (unknown depth; the budget limiter drains 16 MiB/frame),
/// so during a build `extracted` leads the GPU-resident
/// payload; after the queue drains they converge. The pending
/// queue itself is NOT measurable from outside bevy_render
/// (`PrepareNextFrameAssets.assets` is private with no
/// accessor) — pending counts/bytes are the known P1(b)
/// limitation, documented in the handoff with the design to
/// close it.
#[derive(Debug, Default, Resource)]
pub struct AssetUploadMirror {
    images: HashMap<AssetId<Image>, MirrorEntry>,
    meshes: HashMap<AssetId<Mesh>, MirrorEntry>,
    img_extracted_cum_bytes: u64,
    mesh_extracted_cum_bytes: u64,
}

/// GPU payload split for one mesh: (vertex bytes, index
/// bytes, other bytes). `None` when the mesh has already
/// been extracted (its data moved to the render world).
///
/// The vertex+index sum mirrors `GpuMesh::byte_len`
/// exactly: Σ attribute format sizes × vertex count, plus
/// the index buffer's byte length. "Other" is the
/// morph-target payload: 9 f32 per vertex per target
/// (`MorphAttributes::COMPONENT_COUNT`, bevy_mesh::morph),
/// unpadded — the GPU texture adds row padding on top, so
/// this slightly UNDERSTATES a morphed mesh. Our converter
/// never creates morph targets, so other is 0 in practice.
pub fn mesh_byte_split(mesh: &Mesh) -> Option<(u64, u64, u64)> {
    // try_attributes is the only non-panicking probe:
    // attributes()/count_vertices()/get_index_buffer_bytes()/
    // morph_targets() all PANIC on an extracted mesh.
    // Extraction moves all extractable data at once, so a
    // successful try_attributes means the other accessors
    // are safe in this same call.
    let attrs = mesh.try_attributes().ok()?;
    let mut vertex_count: Option<u64> = None;
    let mut vertex_size: u64 = 0;
    for (attribute, values) in attrs {
        vertex_size += attribute.format.size();
        let len = values.len() as u64;
        vertex_count = Some(match vertex_count {
            Some(prev) => prev.min(len),
            None => len,
        });
    }
    let vtx = vertex_size * vertex_count.unwrap_or(0);
    let idx = mesh
        .get_index_buffer_bytes()
        .map(|b| b.len() as u64)
        .unwrap_or(0);
    // 9 f32 (position + normal + tangent diffs) per vertex
    // per morph target.
    let other = mesh
        .morph_targets()
        .map(|t| t.len() as u64 * 9 * 4)
        .unwrap_or(0);
    Some((vtx, idx, other))
}

impl AssetUploadMirror {
    /// One frame's mirror pass over the current asset stores.
    /// `None` for a store means the resource is absent (a
    /// headless test app) — that side is skipped entirely,
    /// not pruned.
    pub fn update(
        &mut self,
        images: Option<&Assets<Image>>,
        meshes: Option<&Assets<Mesh>>,
    ) {
        if let Some(images) = images {
            for (id, image) in images.iter() {
                let (has_data, bytes) = match &image.data {
                    Some(data) => (true, data.len() as u64),
                    None => (false, 0),
                };
                self.observe_image(id, has_data, bytes);
            }
            // Every live ID is now in the mirror. Equal sizes AFTER
            // insertion prove there are no stale IDs, even when removals
            // and additions balance. Avoid a second store scan in Last.
            if self.images.len() != images.len() {
                self.images.retain(|id, _| images.get(*id).is_some());
            }
        }
        if let Some(meshes) = meshes {
            for (id, mesh) in meshes.iter() {
                match mesh_byte_split(mesh) {
                    Some((vtx, idx, other)) => {
                        self.observe_mesh(id, true, vtx, idx, other);
                    }
                    None => {
                        self.observe_mesh(id, false, 0, 0, 0);
                    }
                }
            }
            if self.meshes.len() != meshes.len() {
                self.meshes.retain(|id, _| meshes.get(*id).is_some());
            }
        }
    }

    fn observe_image(&mut self, id: AssetId<Image>, has_data: bool, bytes: u64) {
        let entry = self.images.entry(id).or_default();
        if has_data {
            // New asset, or a re-upload cycle after the data
            // came back (a replaced asset).
            entry.vtx_bytes = bytes;
            entry.extracted = false;
        } else if !entry.extracted {
            // Data vanished: extracted this frame (or the
            // asset arrived already extracted — same count).
            self.img_extracted_cum_bytes += entry.total();
            entry.extracted = true;
        }
    }

    fn observe_mesh(
        &mut self,
        id: AssetId<Mesh>,
        has_data: bool,
        vtx: u64,
        idx: u64,
        other: u64,
    ) {
        let entry = self.meshes.entry(id).or_default();
        if has_data {
            entry.vtx_bytes = vtx;
            entry.idx_bytes = idx;
            entry.other_bytes = other;
            entry.extracted = false;
        } else if !entry.extracted {
            self.mesh_extracted_cum_bytes += entry.total();
            entry.extracted = true;
        }
    }

    /// Aggregate the current maps into one snapshot.
    pub fn snapshot(&self) -> UploadSnapshot {
        let mut snap = UploadSnapshot {
            img_extracted_cum_bytes: self.img_extracted_cum_bytes,
            mesh_extracted_cum_bytes: self.mesh_extracted_cum_bytes,
            ..Default::default()
        };
        for entry in self.images.values() {
            if entry.extracted {
                snap.img_gpu_est_bytes += entry.total();
            } else {
                snap.img_cpu_bytes += entry.total();
            }
        }
        for entry in self.meshes.values() {
            if entry.extracted {
                snap.mesh_gpu_vtx_bytes += entry.vtx_bytes;
                snap.mesh_gpu_idx_bytes += entry.idx_bytes;
                snap.mesh_gpu_other_bytes += entry.other_bytes;
            } else {
                // M-3 (Step 0): the mirror gap — an
                // un-extracted mesh still holds its CPU-side
                // vertex/index data, and the old snapshot never
                // summed it. This is the mesh side of the
                // upload backlog, symmetric with img_cpu_bytes.
                snap.mesh_cpu_bytes += entry.total();
            }
        }
        snap
    }
}

/// The mirror system: runs in `Last` so it sees every asset
/// added during the frame before extraction moves the data
/// out. Cheap (~1300 HashMap ops/frame at Riverwood scale).
///
/// M-3/M-5 (Step 0): this system also watches the scene-build
/// phase (`SpawnProgress.phase`, flipped inside `spawn_chunk`
/// in `Update`) and logs one m3:/m5: pair per stage boundary
/// crossed — the snapshot is fresh for the frame because the
/// mirror update above ran first. The phase flips are the
/// boundaries: "spawn start" when a new build's progress
/// appears, then one pair per phase left behind ("objects
/// done", "dressing done", "map bake done", "build done").
/// The progress disappearing (the next door's fire frame
/// dropping it) logs nothing — the fire frame is covered by
/// the m7: line. Observation only: nothing here gates,
/// throttles, or changes any load.
pub fn mirror_asset_uploads(
    mut mirror: ResMut<AssetUploadMirror>,
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    progress: Option<Res<crate::scene::SpawnProgress>>,
    hud: Option<Res<crate::ruffle::RuffleHudAssets>>,
    mut phase_state: Local<M3M5PhaseState>,
) {
    mirror.update(images.as_deref(), meshes.as_deref());
    // M-3/M-5: the HUD reservation, when the HUD assets are
    // prepared (absent = reported as unavailable, never 0).
    let hud_bytes = hud
        .as_deref()
        .map(|a| hud_texture_bytes(a.width, a.height));
    let current = progress.as_deref().map(|p| p.phase);
    match (phase_state.last, current) {
        // A new build appeared. The progress is ALWAYS
        // constructed at Objects (scene.rs), so every boundary
        // up to the current phase was crossed — log "spawn
        // start" plus each of them (a fast build can flip
        // past Objects inside the same frame the progress
        // first becomes visible).
        (None, Some(to)) => {
            let snapshot = mirror.snapshot();
            log_m3_m5_stage(&snapshot, hud_bytes, "spawn start");
            for label in
                boundaries_crossed(crate::scene::SpawnPhase::Objects, to)
            {
                log_m3_m5_stage(&snapshot, hud_bytes, label);
            }
            phase_state.last = Some(to);
        }
        // The build's progress was dropped (the next door's
        // fire frame): nothing to log. Reset so the next
        // build logs "spawn start" again.
        (Some(_), None) => {
            phase_state.last = None;
        }
        // The build advanced: one m3:/m5: pair per boundary
        // crossed, from one snapshot.
        (Some(from), Some(to)) => {
            let crossed = boundaries_crossed(from, to);
            if !crossed.is_empty() {
                let snapshot = mirror.snapshot();
                for label in crossed {
                    log_m3_m5_stage(&snapshot, hud_bytes, label);
                }
            }
            phase_state.last = Some(to);
        }
        (None, None) => {}
    }
}

/// The mirror's mem: line segments, in bytes→MB. Always
/// emits all six segments when called: a 0 is a measured
/// 0 (notably `img cpu 0 MB` at steady state — the proof
/// that no image data sits in the main world).
pub fn format_mirror_segments(snapshot: &UploadSnapshot) -> String {
    let mb = |b: u64| b / (1024 * 1024);
    format!(
        "img cpu {} MB, img gpu est {} MB, img extracted {} MB, \
         mesh cpu {} MB, mesh gpu vtx {} MB idx {} MB other {} MB, mesh extracted {} MB",
        mb(snapshot.img_cpu_bytes),
        mb(snapshot.img_gpu_est_bytes),
        mb(snapshot.img_extracted_cum_bytes),
        mb(snapshot.mesh_cpu_bytes),
        mb(snapshot.mesh_gpu_vtx_bytes),
        mb(snapshot.mesh_gpu_idx_bytes),
        mb(snapshot.mesh_gpu_other_bytes),
        mb(snapshot.mesh_extracted_cum_bytes),
    )
}

/// M-5 (Step 0): the Ruffle HUD texture's GPU bytes from its
/// render size. The texture is `Rgba8Unorm` (4 bytes/px),
/// single mip, single sample — see the `hud_texture` doc in
/// `ruffle-harness/src/runner.rs` ("The texture is `Rgba8Unorm`
/// holding sRGB-encoded values") and the target texture
/// creation in `vendor/ruffle/render/wgpu/src/backend.rs`
/// (`mip_level_count: 1, sample_count: 1, format:
/// Rgba8Unorm`). The size is the HUD's render size
/// (`RuffleHudAssets` width × height, capped at 1280×720 by
/// `hud_size_for`). At the phone's 1280×720 render target this
/// is 3,686,400 bytes.
pub fn hud_texture_bytes(width: u32, height: u32) -> u64 {
    width as u64 * height as u64 * 4
}

/// M-3 (Step 0): the upload-backlog line for one stage
/// boundary. Both figures are MEASURED (the mirror's
/// current CPU-resident bytes) — the backlog is the asset
/// data still in the main world, awaiting extraction. The
/// line is pure formatting; [`log_m3_m5_stage`] writes it.
pub fn format_m3_line(snapshot: &UploadSnapshot, label: &str) -> String {
    let mb = |b: u64| b / (1024 * 1024);
    format!(
        "m3: {label}: img cpu {} MB, mesh cpu {} MB, backlog total {} MB",
        mb(snapshot.img_cpu_bytes),
        mb(snapshot.mesh_cpu_bytes),
        mb(snapshot.img_cpu_bytes + snapshot.mesh_cpu_bytes),
    )
}

/// M-5 (Step 0): the GPU-retention ESTIMATES line for one
/// stage boundary. The figures are ESTIMATES (texture counts
/// × decoded sizes, mesh GPU estimates) — labeled as such,
/// never presented as measured GPU memory. No GPU-memory
/// instrument exists on this phone (the JNI read is silent).
/// `hud_bytes` is the Ruffle HUD texture's standing
/// reservation (see [`hud_texture_bytes`]); `None` when the
/// HUD assets are not prepared yet — reported as unavailable,
/// never as 0.
pub fn format_m5_line(
    snapshot: &UploadSnapshot,
    hud_bytes: Option<u64>,
    label: &str,
) -> String {
    let mb = |b: u64| b / (1024 * 1024);
    let mesh_gpu_est = snapshot.mesh_gpu_vtx_bytes
        + snapshot.mesh_gpu_idx_bytes
        + snapshot.mesh_gpu_other_bytes;
    match hud_bytes {
        Some(hud) => format!(
            "m5: {label}: img gpu est {} MB, mesh gpu est {} MB, hud reservation {} MB, total est {} MB (ESTIMATES — not measured GPU memory)",
            mb(snapshot.img_gpu_est_bytes),
            mb(mesh_gpu_est),
            mb(hud),
            mb(snapshot.img_gpu_est_bytes + mesh_gpu_est + hud),
        ),
        None => format!(
            "m5: {label}: img gpu est {} MB, mesh gpu est {} MB, hud reservation n/a (HUD assets not prepared), total est {} MB excluding HUD (ESTIMATES — not measured GPU memory)",
            mb(snapshot.img_gpu_est_bytes),
            mb(mesh_gpu_est),
            mb(snapshot.img_gpu_est_bytes + mesh_gpu_est),
        ),
    }
}

/// M-3 + M-5 (Step 0): log both stage-boundary lines for one
/// boundary, from a fresh snapshot. The phase observer in
/// [`mirror_asset_uploads`] calls this on every phase
/// transition; a call site outside the phase observer (e.g.
/// the transition fire frame in `door_transition`) can call it
/// directly with a snapshot + the HUD size.
pub fn log_m3_m5_stage(snapshot: &UploadSnapshot, hud_bytes: Option<u64>, label: &str) {
    crate::startup_log::log(&format_m3_line(snapshot, label));
    crate::startup_log::log(&format_m5_line(snapshot, hud_bytes, label));
}

/// M-3/M-5 (Step 0): the build phases in order. The phases
/// run in order and never go back (scene.rs `SpawnPhase`
/// docs), so a jump from phase A to a later phase C crosses
/// every boundary between them — each gets its own m3:/m5:
/// pair. Multiple flips in one frame are real (Dressing can
/// complete, MapBake can no-op, and Finish can run inside one
/// `spawn_chunk` call when the budget allows).
const SPAWN_PHASE_ORDER: [crate::scene::SpawnPhase; 5] = [
    crate::scene::SpawnPhase::Objects,
    crate::scene::SpawnPhase::Dressing,
    crate::scene::SpawnPhase::MapBake,
    crate::scene::SpawnPhase::Finish,
    crate::scene::SpawnPhase::Done,
];

/// M-3/M-5 (Step 0): the boundary name for LEAVING a phase
/// (the phase's work is done). `None` for Done (terminal — no
/// boundary after it). The names match the `transition phase:`
/// lines so the m3:/m5: lines correlate with them post-hoc.
fn boundary_label(phase_left: crate::scene::SpawnPhase) -> Option<&'static str> {
    use crate::scene::SpawnPhase::*;
    match phase_left {
        Objects => Some("objects done"),
        Dressing => Some("dressing done"),
        MapBake => Some("map bake done"),
        Finish => Some("build done"),
        Done => None,
    }
}

/// M-3/M-5 (Step 0): the boundaries crossed when the observed
/// phase moves from `from` to `to`, in order — one label per
/// phase left behind. Empty when the phase did not advance
/// (same phase, or a backwards move, which the builder never
/// does).
fn boundaries_crossed(
    from: crate::scene::SpawnPhase,
    to: crate::scene::SpawnPhase,
) -> Vec<&'static str> {
    let from_idx = SPAWN_PHASE_ORDER
        .iter()
        .position(|p| *p == from)
        .unwrap_or(0);
    let to_idx = SPAWN_PHASE_ORDER.iter().position(|p| *p == to).unwrap_or(0);
    if to_idx <= from_idx {
        return Vec::new();
    }
    SPAWN_PHASE_ORDER[from_idx..to_idx]
        .iter()
        .filter_map(|p| boundary_label(*p))
        .collect()
}

/// M-3/M-5 (Step 0): the phase observer's memory — the last
/// `SpawnPhase` seen (`None` = no build in progress). Kept as
/// `Local` state in [`mirror_asset_uploads`] so no resource
/// registration is needed. `pub(crate)`: the type appears in
/// that `pub` system's signature, and the system is registered
/// from another module (`ruffle.rs`), so a private type would
/// not compile there.
#[derive(Default)]
pub(crate) struct M3M5PhaseState {
    last: Option<crate::scene::SpawnPhase>,
}

/// The full mem: line: the base format plus the mirror
/// segments when the mirror resource exists. The mirror
/// segments are appended (never interleaved) so the base
/// prefix stays comparable with prior logs. When the base
/// sample has no data at all but the mirror does, the mirror
/// segments stand alone instead of following "(no memory
/// data)".
pub fn format_memory_line_with_mirror(
    sample: &MemorySample,
    mirror: Option<&AssetUploadMirror>,
) -> String {
    let base = format_memory_line(sample);
    let Some(mirror) = mirror else {
        return base;
    };
    let segments = format_mirror_segments(&mirror.snapshot());
    if base == "(no memory data)" {
        segments
    } else {
        format!("{base}, {segments}")
    }
}

/// One mem: line through the startup log, with the mirror
/// segments when the mirror is present.
fn log_sample(label: &str, sample: &MemorySample, mirror: Option<&AssetUploadMirror>) {
    crate::startup_log::log(&format!(
        "mem: {label}: {}",
        format_memory_line_with_mirror(sample, mirror)
    ));
}

/// 1 s cadence during scene builds (Order 5). Cortana's
/// Order 6 `transition phase:` lines already sample the exact
/// boundaries (despawn start/queued, worker start/done,
/// despawn executed, load received, spawn start, objects
/// done, build done) — this cadence fills the trend BETWEEN
/// them, which is where crash #5 died (mid-build, after
/// objects done, no build-done line). No OnEnter(Spawning)
/// line: Order 6's "spawn start" phase line already covers
/// that instant. Same Instant-based shape as `MemoryStats`.
#[derive(Debug, Resource)]
pub struct TransitionMemoryStats {
    window_start: Instant,
    window_index: u32,
}

impl Default for TransitionMemoryStats {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            window_index: 0,
        }
    }
}

impl TransitionMemoryStats {
    pub fn window_due(&self, now: Instant) -> bool {
        now.duration_since(self.window_start).as_secs_f64() >= SPAWNING_MEM_WINDOW_SECS as f64
    }

    pub fn next_window(&mut self, now: Instant) -> u32 {
        let index = self.window_index;
        self.window_index += 1;
        self.window_start = now;
        index
    }

    pub fn reset(&mut self, now: Instant) {
        self.window_start = now;
    }
}

pub const SPAWNING_MEM_WINDOW_SECS: f32 = 1.0;

/// Restart the 1 s cadence on entering Spawning, so the
/// first line lands 1 s into the build (mirrors
/// `log_memory_on_enter`'s reset of the 5 s cadence).
pub fn reset_transition_memory(mut stats: ResMut<TransitionMemoryStats>) {
    stats.reset(Instant::now());
}

pub fn log_memory_spawning(
    mut stats: ResMut<TransitionMemoryStats>,
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    materials: Option<Res<Assets<StandardMaterial>>>,
    cache: Option<Res<crate::texdecode::TextureCache>>,
    mirror: Option<Res<AssetUploadMirror>>,
) {
    let now = Instant::now();
    if !stats.window_due(now) {
        return;
    }
    let index = stats.next_window(now);
    let sample = capture_memory_sample(
        images.as_deref(),
        meshes.as_deref(),
        materials.as_deref(),
        cache.as_deref(),
    );
    log_sample(
        &format!("spawning {index}"),
        &sample,
        mirror.as_deref(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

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
    fn phase_flush_appends_the_update_and_render_splits() {
        let mut stats = PhaseStats::default();
        for _ in 0..10 {
            stats.record_update(10.0, 0.075);
            stats.record_update_split(7.0, 3.0);
        }
        stats.drain_render(200.0, 25.0, 10);
        stats.drain_render_split(50.0, 150.0, 10);
        let now = Instant::now() + Duration::from_secs(6);
        let line = stats.flush(now).expect("non-empty window flushes");
        assert!(
            line.contains("update split logic 7.0 / finish 3.0ms"),
            "line was: {line}"
        );
        assert!(
            line.contains("render split extract 5.0 / rest 15.0ms"),
            "line was: {line}"
        );
        // The old prefix is untouched (comparability).
        assert!(
            line.contains("update avg 10.0ms max 10.0ms"),
            "line was: {line}"
        );
        assert!(
            line.contains("render avg 20.0ms max 25.0ms"),
            "line was: {line}"
        );
    }

    #[test]
    fn phase_flush_without_splits_logs_the_old_format() {
        // No split frames: no split segments at all (the old
        // format, byte-for-byte).
        let mut stats = PhaseStats::default();
        stats.record_update(10.0, 0.075);
        stats.drain_render(20.0, 25.0, 1);
        let now = Instant::now() + Duration::from_secs(6);
        let line = stats.flush(now).expect("non-empty window flushes");
        assert!(!line.contains("split"), "line was: {line}");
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
    fn render_accum_split_records_and_drains() {
        let mut accum = RenderPhaseAccum::default();
        accum.record_split(5.0, 15.0);
        accum.record_split(7.0, 13.0);
        let (extract, rest, count) = accum.drain_split();
        assert!((extract - 12.0).abs() < 1e-9);
        assert!((rest - 28.0).abs() < 1e-9);
        assert_eq!(count, 2);
        assert_eq!(accum.drain_split(), (0.0, 0.0, 0));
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
        app.insert_resource(PhaseSegmentStart::default());
        app.insert_resource(GpuStats::default());
        app.add_systems(Update, reset_phase_mailbox);
        app.update();
        let start = app.world().resource::<PhaseUpdateStart>();
        assert!(
            start.0.is_none(),
            "stale update start survives the OnEnter reset"
        );
    }

    #[test]
    fn gpu_stats_accumulates_per_frame_sums_and_flushes_averages() {
        use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement};
        fn add_measurement(store: &mut DiagnosticsStore, path: &DiagnosticPath, value: f64) {
            store
                .get_mut(path)
                .expect("diagnostic added by the test")
                .add_measurement(DiagnosticMeasurement {
                    time: std::time::Instant::now(),
                    value,
                });
        }
        let mut stats = GpuStats::default();
        let mut store = DiagnosticsStore::default();
        let gpu_path =
            DiagnosticPath::new("render/main_opaque_pass_3d/elapsed_gpu");
        let cpu_path =
            DiagnosticPath::new("render/main_opaque_pass_3d/elapsed_cpu");
        store.add(Diagnostic::new(gpu_path.clone()).with_suffix("ms"));
        store.add(Diagnostic::new(cpu_path.clone()).with_suffix("ms"));
        // A stale Spawning measurement: the first record_frame
        // (unprimed) consumes it and records nothing.
        add_measurement(&mut store, &gpu_path, 999.0);
        stats.record_frame(&mut store);
        // Two InGame frames: 10 + 14 ms GPU, 2 + 4 ms CPU.
        add_measurement(&mut store, &gpu_path, 10.0);
        add_measurement(&mut store, &cpu_path, 2.0);
        stats.record_frame(&mut store);
        add_measurement(&mut store, &gpu_path, 14.0);
        add_measurement(&mut store, &cpu_path, 4.0);
        stats.record_frame(&mut store);
        let line = stats.flush().expect("window with data flushes");
        assert!(line.contains("gpu: window 0:"), "line was: {line}");
        assert!(
            line.contains("main_opaque_pass_3d gpu 12.0 cpu 3.0"),
            "line was: {line}"
        );
        // No other span appears (only the opaque pass had data).
        assert!(
            !line.contains("per_view_shadow_pass"),
            "line was: {line}"
        );
        // The next window starts clean at index 1.
        add_measurement(&mut store, &gpu_path, 6.0);
        stats.record_frame(&mut store);
        let line2 = stats.flush().expect("second window flushes");
        assert!(line2.contains("gpu: window 1:"), "line was: {line2}");
        assert!(
            line2.contains("main_opaque_pass_3d gpu 6.0 cpu n/a"),
            "line was: {line2}"
        );
    }

    #[test]
    fn gpu_stats_sums_multiple_measurements_per_frame() {
        use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement};
        // The shadow pass records one measurement per cubemap
        // face (6/frame for one shadow light) — the sum is the
        // frame's shadow GPU time, not the last face's.
        let mut stats = GpuStats::default();
        let mut store = DiagnosticsStore::default();
        let gpu_path =
            DiagnosticPath::new("render/per_view_shadow_pass/elapsed_gpu");
        store.add(Diagnostic::new(gpu_path.clone()).with_suffix("ms"));
        stats.record_frame(&mut store); // prime (clears, records nothing)
        for _ in 0..6 {
            store
                .get_mut(&gpu_path)
                .expect("diagnostic added by the test")
                .add_measurement(DiagnosticMeasurement {
                    time: std::time::Instant::now(),
                    value: 2.0,
                });
        }
        stats.record_frame(&mut store);
        let line = stats.flush().expect("window with data flushes");
        assert!(
            line.contains("per_view_shadow_pass gpu 12.0 cpu n/a"),
            "line was: {line}"
        );
    }

    #[test]
    fn gpu_stats_flush_notes_absence_once() {
        // No spans ever recorded: the first flush notes the
        // absence (a missing plugin or unsupported queries is
        // signal); later flushes stay silent.
        let mut stats = GpuStats::default();
        let line = stats
            .flush()
            .expect("first empty window notes the absence");
        assert!(line.contains("no render diagnostics"), "line was: {line}");
        assert!(stats.flush().is_none(), "the absence is noted once");
    }

    #[test]
    fn memory_line_formats_a_full_sample() {
        let sample = MemorySample {
            rss_mb: Some(642),
            peak_rss_mb: Some(1519),
            swap_mb: Some(0),
            sys_total_mb: Some(12000),
            sys_avail_mb: Some(4200),
            sys_swap_mb: Some((8000, 1200)),
            psi_some_avg10: Some(0.18),
            psi_full_avg10: Some(0.00),
            min_faults: Some(123456),
            maj_faults: Some(789),
            pswpin: Some(1111),
            pswpout: Some(2222),
            thermal_max_c: Some(61.25),
            cpu_freq_mhz: Some(2841),
            images: Some(480),
            meshes: Some(812),
            materials: Some(166),
            cache_ready: Some(480),
            cache_decoded_mb: Some(3934),
            cache_evictions: Some(0),
        };
        let line = format_memory_line(&sample);
        assert!(line.contains("RSS 642 MB (peak 1519 MB)"), "line was: {line}");
        assert!(line.contains("swap 0 MB"), "line was: {line}");
        assert!(line.contains("sys avail 4200/12000 MB"), "line was: {line}");
        assert!(line.contains("sys swap free 1200/8000 MB"), "line was: {line}");
        assert!(line.contains("psi some 0.18 full 0.00"), "line was: {line}");
        assert!(line.contains("faults 123456/789"), "line was: {line}");
        assert!(line.contains("assets img 480 mesh 812 mat 166"), "line was: {line}");
        assert!(
            line.contains("cache 480 ready 3934 MB decoded/uploaded 0 evict"),
            "line was: {line}"
        );
        // Order 5 segments, appended after the cache segment.
        assert!(line.contains("swapio 1111/2222"), "line was: {line}");
        assert!(line.contains("thermal 61.2 C"), "line was: {line}");
        assert!(line.contains("cpu 2841 MHz"), "line was: {line}");
    }

    #[test]
    fn memory_line_without_order5_fields_matches_old_format() {
        // Comparability guard: with every Order 5 field None,
        // the line is byte-identical to the pre-Order 5 format
        // except the intentional P1(a) label change
        // ("MB held" -> "MB decoded/uploaded").
        let sample = MemorySample {
            rss_mb: Some(642),
            peak_rss_mb: Some(1519),
            swap_mb: Some(0),
            sys_total_mb: Some(12000),
            sys_avail_mb: Some(4200),
            sys_swap_mb: Some((8000, 1200)),
            psi_some_avg10: Some(0.18),
            psi_full_avg10: Some(0.00),
            min_faults: Some(123456),
            maj_faults: Some(789),
            pswpin: None,
            pswpout: None,
            thermal_max_c: None,
            cpu_freq_mhz: None,
            images: Some(480),
            meshes: Some(812),
            materials: Some(166),
            cache_ready: Some(480),
            cache_decoded_mb: Some(3934),
            cache_evictions: Some(0),
        };
        assert_eq!(
            format_memory_line(&sample),
            "RSS 642 MB (peak 1519 MB), swap 0 MB, sys avail 4200/12000 MB, \
             sys swap free 1200/8000 MB, psi some 0.18 full 0.00, faults 123456/789, \
             assets img 480 mesh 812 mat 166, cache 480 ready 3934 MB decoded/uploaded 0 evict"
        );
    }

    #[test]
    fn memory_line_omits_missing_fields() {
        // Nothing at all: the line says so, it does not fake 0s.
        let empty = MemorySample::default();
        assert_eq!(format_memory_line(&empty), "(no memory data)");
        // Partial: only the present segments appear.
        let partial = MemorySample {
            rss_mb: Some(642),
            ..MemorySample::default()
        };
        let line = format_memory_line(&partial);
        assert_eq!(line, "RSS 642 MB");
        // A cache without a held-bytes figure still logs ready.
        let cache_only = MemorySample {
            cache_ready: Some(12),
            ..MemorySample::default()
        };
        assert_eq!(format_memory_line(&cache_only), "cache 12 ready");
        // No swap configured (total 0): the segment is omitted,
        // not printed as a misleading 0/0.
        let no_swap = MemorySample {
            rss_mb: Some(642),
            sys_swap_mb: Some((0, 0)),
            ..MemorySample::default()
        };
        assert_eq!(format_memory_line(&no_swap), "RSS 642 MB");
    }

    #[test]
    fn memory_window_cadence_and_reset() {
        let mut stats = MemoryStats::default();
        let t0 = Instant::now();
        assert!(!stats.window_due(t0 + Duration::from_secs(4)));
        assert!(stats.window_due(t0 + Duration::from_secs(5)));
        assert_eq!(stats.next_window(t0 + Duration::from_secs(6)), 0);
        assert_eq!(stats.next_window(t0 + Duration::from_secs(12)), 1);
        // Reset restarts the cadence without touching the index.
        stats.reset(t0 + Duration::from_secs(12));
        assert!(!stats.window_due(t0 + Duration::from_secs(16)));
        assert!(stats.window_due(t0 + Duration::from_secs(17)));
        assert_eq!(stats.next_window(t0 + Duration::from_secs(17)), 2);
    }

    #[test]
    fn capture_memory_sample_reads_proc_on_linux() {
        // No asset stores, no cache — the /proc half must still
        // read on this machine (and on Android).
        let sample = capture_memory_sample(None, None, None, None);
        assert!(sample.rss_mb.is_some_and(|mb| mb > 0));
        assert!(sample.peak_rss_mb.is_some_and(|mb| mb > 0));
        assert!(sample.swap_mb.is_some());
        let (total, avail) = (
            sample.sys_total_mb.expect("meminfo total"),
            sample.sys_avail_mb.expect("meminfo available"),
        );
        assert!(total > 0 && avail > 0 && avail <= total);
        let (swap_total, swap_free) = sample
            .sys_swap_mb
            .expect("swapinfo readable on Linux");
        assert!(swap_free <= swap_total);
        assert!(sample.min_faults.is_some_and(|f| f > 0));
        assert!(sample.maj_faults.is_some());
        // Order 5: /proc/vmstat is readable on any Linux.
        assert!(sample.pswpin.is_some());
        assert!(sample.pswpout.is_some());
        // Thermal/frequency may be absent on the VM — but if
        // present they must be sane (the 150 C sensor cap).
        if let Some(c) = sample.thermal_max_c {
            assert!((-40.0..=150.0).contains(&c), "thermal {c}");
        }
        if let Some(mhz) = sample.cpu_freq_mhz {
            assert!(mhz > 0, "cpu freq {mhz}");
        }
        // No resources: the engine half is None, not faked.
        assert!(sample.images.is_none());
        assert!(sample.cache_ready.is_none());
    }

    #[test]
    fn capture_memory_sample_counts_assets_and_cache() {
        let mut images = Assets::<Image>::default();
        // `add` allocates a fresh handle per asset (two default
        // handles would be the SAME key and overwrite).
        images.add(Image::default());
        images.add(Image::default());
        let meshes = Assets::<Mesh>::default();
        let materials = Assets::<StandardMaterial>::default();
        let cache = crate::texdecode::TextureCache::new(1024 * 1024);
        let sample =
            capture_memory_sample(Some(&images), Some(&meshes), Some(&materials), Some(&cache));
        assert_eq!(sample.images, Some(2));
        assert_eq!(sample.meshes, Some(0));
        assert_eq!(sample.materials, Some(0));
        assert_eq!(sample.cache_ready, Some(0));
        assert_eq!(sample.cache_decoded_mb, Some(0));
        assert_eq!(sample.cache_evictions, Some(0));
    }

    /// One triangle with position + normal + uv and a u16
    /// index buffer: vtx (12+12+8)*3 = 96, idx 3*2 = 6.
    fn triangle_mesh() -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            vec![[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_UV_0,
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        );
        mesh.insert_indices(Indices::U16(vec![0, 1, 2]));
        mesh
    }

    #[test]
    fn mesh_byte_split_matches_gpu_mesh_byte_len_formula() {
        let mesh = triangle_mesh();
        let (vtx, idx, other) = mesh_byte_split(&mesh).expect("data present");
        // Re-derived independently from the attribute formats
        // + index bytes (the GpuMesh::byte_len formula):
        // (12 + 12 + 8) * 3 verts, 3 * 2 index bytes, no morphs.
        assert_eq!((vtx, idx, other), (96, 6, 0));
        assert_eq!(vtx + idx, 102);
    }

    #[test]
    fn mesh_byte_split_is_none_after_extraction() {
        let mut mesh = triangle_mesh();
        assert!(mesh_byte_split(&mesh).is_some());
        // take_gpu_data is what extraction does to the
        // main-world copy.
        let _ = mesh.take_gpu_data().expect("take_gpu_data");
        assert_eq!(mesh_byte_split(&mesh), None);
    }

    #[test]
    fn mirror_tracks_extraction_and_removal() {
        let mut mirror = AssetUploadMirror::default();
        let mut images = Assets::<Image>::default();
        let mut meshes = Assets::<Mesh>::default();
        // Exactly 1 MiB of pixel data (512x512 RGBA8).
        // new_fill, NOT new_uninit: new_uninit leaves
        // data None (uninitialized on the GPU).
        let img = images.add(Image::new_fill(
            Extent3d {
                width: 512,
                height: 512,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0u8; 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        ));
        let mesh = meshes.add(triangle_mesh());

        // Data present: the image is CPU-resident, nothing
        // extracted yet. The mesh is CPU-resident too (M-3:
        // mesh_cpu_bytes = 96 vtx + 6 idx + 0 other).
        mirror.update(Some(&images), Some(&meshes));
        let snap = mirror.snapshot();
        assert_eq!(snap.img_cpu_bytes, 1024 * 1024);
        assert_eq!(snap.img_gpu_est_bytes, 0);
        assert_eq!(snap.img_extracted_cum_bytes, 0);
        assert_eq!(snap.mesh_cpu_bytes, 102);
        assert_eq!(snap.mesh_gpu_vtx_bytes, 0);
        assert_eq!(snap.mesh_extracted_cum_bytes, 0);

        // Simulate extraction: image data moved out, mesh
        // GPU data taken.
        images.get_mut(&img).expect("image").data = None;
        let _ = meshes
            .get_mut(&mesh)
            .expect("mesh")
            .take_gpu_data()
            .expect("take_gpu_data");
        mirror.update(Some(&images), Some(&meshes));
        let snap = mirror.snapshot();
        assert_eq!(snap.img_cpu_bytes, 0);
        assert_eq!(snap.img_gpu_est_bytes, 1024 * 1024);
        assert_eq!(snap.img_extracted_cum_bytes, 1024 * 1024);
        assert_eq!(snap.mesh_cpu_bytes, 0);
        assert_eq!(snap.mesh_gpu_vtx_bytes, 96);
        assert_eq!(snap.mesh_gpu_idx_bytes, 6);
        assert_eq!(snap.mesh_gpu_other_bytes, 0);
        assert_eq!(snap.mesh_extracted_cum_bytes, 102);

        // Removal: the GPU estimate drops the asset, but the
        // cumulative extracted total keeps it (it was
        // uploaded once).
        images.remove(&img);
        meshes.remove(&mesh);
        mirror.update(Some(&images), Some(&meshes));
        let snap = mirror.snapshot();
        assert_eq!(snap.img_gpu_est_bytes, 0);
        assert_eq!(snap.img_extracted_cum_bytes, 1024 * 1024);
        assert_eq!(snap.mesh_cpu_bytes, 0);
        assert_eq!(snap.mesh_gpu_vtx_bytes, 0);
        assert_eq!(snap.mesh_extracted_cum_bytes, 102);
    }

    #[test]
    fn mirror_prunes_replaced_ids_even_when_store_sizes_match() {
        let mut mirror = AssetUploadMirror::default();
        let mut images = Assets::<Image>::default();
        let mut meshes = Assets::<Mesh>::default();
        let old_image = images.add(Image::default());
        let old_mesh = meshes.add(triangle_mesh());
        mirror.update(Some(&images), Some(&meshes));
        images.remove(&old_image);
        meshes.remove(&old_mesh);
        let new_image = images.add(Image::default());
        let new_mesh = meshes.add(triangle_mesh());
        mirror.update(Some(&images), Some(&meshes));
        assert_eq!(mirror.images.len(), 1);
        assert_eq!(mirror.meshes.len(), 1);
        assert!(mirror.images.contains_key(&new_image.id()));
        assert!(mirror.meshes.contains_key(&new_mesh.id()));
    }

    #[test]
    fn mirror_update_with_no_stores_is_a_noop() {
        let mut mirror = AssetUploadMirror::default();
        mirror.update(None, None);
        assert_eq!(mirror.snapshot(), UploadSnapshot::default());
    }

    #[test]
    fn mirror_segments_format_in_mb() {
        let snap = UploadSnapshot {
            img_cpu_bytes: 3 * 1024 * 1024,
            mesh_cpu_bytes: 5 * 1024 * 1024,
            img_gpu_est_bytes: 2048 * 1024 * 1024,
            img_extracted_cum_bytes: 3072 * 1024 * 1024,
            mesh_gpu_vtx_bytes: 40 * 1024 * 1024,
            mesh_gpu_idx_bytes: 7 * 1024 * 1024,
            mesh_gpu_other_bytes: 0,
            mesh_extracted_cum_bytes: 51 * 1024 * 1024,
        };
        assert_eq!(
            format_mirror_segments(&snap),
            "img cpu 3 MB, img gpu est 2048 MB, img extracted 3072 MB, \
             mesh cpu 5 MB, mesh gpu vtx 40 MB idx 7 MB other 0 MB, mesh extracted 51 MB"
        );
    }

    #[test]
    fn m3_line_formats_backlog() {
        let snap = UploadSnapshot {
            img_cpu_bytes: 100 * 1024 * 1024,
            mesh_cpu_bytes: 25 * 1024 * 1024,
            ..UploadSnapshot::default()
        };
        assert_eq!(
            format_m3_line(&snap, "objects done"),
            "m3: objects done: img cpu 100 MB, mesh cpu 25 MB, backlog total 125 MB"
        );
        // Drained backlog: zeros, not omitted.
        let drained = UploadSnapshot::default();
        assert_eq!(
            format_m3_line(&drained, "build done"),
            "m3: build done: img cpu 0 MB, mesh cpu 0 MB, backlog total 0 MB"
        );
    }

    #[test]
    fn m5_line_formats_estimates_and_hud() {
        let snap = UploadSnapshot {
            img_gpu_est_bytes: 2000 * 1024 * 1024,
            mesh_gpu_vtx_bytes: 40 * 1024 * 1024,
            mesh_gpu_idx_bytes: 7 * 1024 * 1024,
            mesh_gpu_other_bytes: 1 * 1024 * 1024,
            ..UploadSnapshot::default()
        };
        // HUD present: the reservation joins the total, and the
        // line says ESTIMATES.
        let line = format_m5_line(&snap, Some(4 * 1024 * 1024), "objects done");
        assert_eq!(
            line,
            "m5: objects done: img gpu est 2000 MB, mesh gpu est 48 MB, hud reservation 4 MB, total est 2052 MB (ESTIMATES — not measured GPU memory)"
        );
        // HUD absent: unavailable, never 0, and the total
        // excludes it.
        let line = format_m5_line(&snap, None, "objects done");
        assert_eq!(
            line,
            "m5: objects done: img gpu est 2000 MB, mesh gpu est 48 MB, hud reservation n/a (HUD assets not prepared), total est 2048 MB excluding HUD (ESTIMATES — not measured GPU memory)"
        );
    }

    #[test]
    fn hud_texture_bytes_is_width_times_height_times_four() {
        // The phone's 1280×720 render target, Rgba8Unorm.
        assert_eq!(hud_texture_bytes(1280, 720), 3_686_400);
        assert_eq!(hud_texture_bytes(1, 1), 4);
        assert_eq!(hud_texture_bytes(800, 600), 800 * 600 * 4);
    }

    #[test]
    fn boundaries_crossed_logs_each_phase_left_behind() {
        use crate::scene::SpawnPhase::*;
        // One step: only the phase left behind.
        assert_eq!(boundaries_crossed(Objects, Dressing), vec!["objects done"]);
        assert_eq!(boundaries_crossed(Finish, Done), vec!["build done"]);
        // A multi-phase jump in one frame: every boundary
        // crossed, in order.
        assert_eq!(
            boundaries_crossed(Dressing, Done),
            vec!["dressing done", "map bake done", "build done"]
        );
        assert_eq!(
            boundaries_crossed(Objects, Done),
            vec![
                "objects done",
                "dressing done",
                "map bake done",
                "build done"
            ]
        );
        // No advance: nothing (same phase, or backwards —
        // the builder never goes back).
        assert!(boundaries_crossed(Dressing, Dressing).is_empty());
        assert!(boundaries_crossed(Done, Objects).is_empty());
    }

    #[test]
    fn m7b_removed_is_sorted_set_difference() {
        let mut images = Assets::<Image>::default();
        let a = images.add(Image::default());
        let b = images.add(Image::default());
        let c = images.add(Image::default());
        let prev: HashSet<AssetId<Image>> =
            [a.id(), b.id(), c.id()].into_iter().collect();
        let current: HashSet<AssetId<Image>> = [b.id()].into_iter().collect();
        let removed = m7b_removed(&prev, &current);
        // a and c, sorted by formatted id (stable order).
        assert_eq!(removed.len(), 2);
        assert!(removed.contains(&a.id()));
        assert!(removed.contains(&c.id()));
        let formatted: Vec<String> = removed.iter().map(|id| format!("{id}")).collect();
        let mut sorted = formatted.clone();
        sorted.sort();
        assert_eq!(formatted, sorted);
        // No removals: empty (additions never appear).
        let grown: HashSet<AssetId<Image>> =
            [a.id(), b.id(), c.id()].into_iter().collect();
        assert!(m7b_removed(&prev, &grown).is_empty());
        assert!(m7b_removed(&prev, &prev).is_empty());
    }

    #[test]
    fn format_m7b_line_lists_ids() {
        let mut images = Assets::<Image>::default();
        let a = images.add(Image::default());
        let b = images.add(Image::default());
        let line = format_m7b_line(1234, &[a.id(), b.id()]);
        assert!(
            line.starts_with("m7b: render frame 1234: 2 image(s) released from render world: "),
            "line was: {line}"
        );
        assert!(line.contains(&format!("{}", a.id())), "line was: {line}");
        assert!(line.contains(&format!("{}", b.id())), "line was: {line}");
    }

    #[test]
    fn memory_line_with_mirror_appends_segments() {
        let sample = MemorySample {
            rss_mb: Some(642),
            ..MemorySample::default()
        };
        // No mirror: the base line, unchanged.
        assert_eq!(
            format_memory_line_with_mirror(&sample, None),
            "RSS 642 MB"
        );
        // Mirror present: segments appended after the base.
        let mirror = AssetUploadMirror::default();
        let line = format_memory_line_with_mirror(&sample, Some(&mirror));
        assert!(
            line.starts_with("RSS 642 MB, img cpu 0 MB"),
            "line was: {line}"
        );
        // Empty sample + mirror: the mirror segments stand
        // alone, not after "(no memory data)".
        let empty = MemorySample::default();
        let line = format_memory_line_with_mirror(&empty, Some(&mirror));
        assert!(
            line.starts_with("img cpu 0 MB"),
            "line was: {line}"
        );
    }

    #[test]
    fn transition_memory_cadence_is_one_second() {
        let mut stats = TransitionMemoryStats::default();
        let t0 = Instant::now();
        assert!(!stats.window_due(t0 + Duration::from_millis(999)));
        assert!(stats.window_due(t0 + Duration::from_secs(1)));
        assert_eq!(stats.next_window(t0 + Duration::from_secs(1)), 0);
        assert_eq!(stats.next_window(t0 + Duration::from_secs(2)), 1);
        stats.reset(t0 + Duration::from_secs(2));
        assert!(!stats.window_due(t0 + Duration::from_millis(2999)));
        assert!(stats.window_due(t0 + Duration::from_secs(3)));
    }
}
