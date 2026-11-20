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
//     texture cache's own accounting (ready/held/evictions).
// GPU memory itself is NOT available: wgpu 30.0.2 exposes no
// memory-usage query (VK_EXT_memory_budget is not surfaced by
// wgpu), so no GPU counter is printed. See the handoff doc.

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
    pub images: Option<usize>,
    pub meshes: Option<usize>,
    pub materials: Option<usize>,
    pub cache_ready: Option<usize>,
    pub cache_held_mb: Option<u64>,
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
        let held = sample
            .cache_held_mb
            .map(|m| format!(" {m} MB held"))
            .unwrap_or_default();
        let evict = sample
            .cache_evictions
            .map(|e| format!(" {e} evict"))
            .unwrap_or_default();
        parts.push(format!("cache {ready} ready{held}{evict}"));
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
    let (cache_ready, cache_held_mb, cache_evictions) = match cache {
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
        images: images.map(|a| a.len()),
        meshes: meshes.map(|a| a.len()),
        materials: materials.map(|a| a.len()),
        cache_ready,
        cache_held_mb,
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
    crate::startup_log::log(&format!(
        "mem: window {}: {}",
        index,
        format_memory_line(&sample)
    ));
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
) {
    let now = Instant::now();
    stats.reset(now);
    let sample = capture_memory_sample(
        images.as_deref(),
        meshes.as_deref(),
        materials.as_deref(),
        cache.as_deref(),
    );
    crate::startup_log::log(&format!("mem: entry: {}", format_memory_line(&sample)));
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
            images: Some(480),
            meshes: Some(812),
            materials: Some(166),
            cache_ready: Some(480),
            cache_held_mb: Some(3934),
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
            line.contains("cache 480 ready 3934 MB held 0 evict"),
            "line was: {line}"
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
        assert_eq!(sample.cache_held_mb, Some(0));
        assert_eq!(sample.cache_evictions, Some(0));
    }
}
