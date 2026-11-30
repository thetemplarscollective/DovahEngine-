//! Worker-thread DDS decode + persistent texture cache (material
//! round, 2026-11-19).
//!
//! The v0.4.16 phone log PROVES the ANR mechanism: single-object
//! material stalls up to 11.8 s (MountainCliff03) on the main
//! thread, all of it DDS read + decode inside `real_material`.
//! The probe (`material_profile_probe`, a dovah-esm example)
//! measured the parts on desktop: a 4096x4096 normal map costs
//! ~4.5-5.6 s to decode alone (BC5 + a per-texel sqrt in the
//! Z-reconstruct), a 4096x4096 diffuse ~1.7-2.2 s, and the BSA
//! read another ~0.5-1.1 s per large texture. RockCairn01 and
//! RockL03 are SINGLE sub-meshes costing ~7-8 s in ONE material
//! creation — so sub-mesh chunking cannot fix the ANR (the
//! decode is inside one material), and the texture redundancy
//! is only 1.33x (a cache by path saves ~25%, not the stall).
//! The structural fix is to move read + decode off the main
//! thread entirely.
//!
//! Design:
//! - [`TextureWorkers`]: a pool of N worker threads (N =
//!   available parallelism, capped at 4), each with its OWN
//!   [`AssetProvider`] opened from the same data dir (read-only
//!   files — no locking, no contention with the main thread's
//!   provider). A job is one texture (diffuse + optional
//!   gradient, or a normal map); the worker reads the BSA bytes
//!   and runs the SAME [`convert`] functions the main thread
//!   used to, returning the finished Bevy [`Image`]. Identical
//!   output is guaranteed by construction — the decode code is
//!   shared, only the thread changes.
//! - [`TextureCache`]: a persistent (cross-scene) cache keyed by
//!   texture path — [`TextureKey::Color`] is (diffuse, gradient,
//!   palette flags), [`TextureKey::Normal`] is the path alone. It
//!   lives as a Bevy Resource, NOT in per-scene `SpawnProgress`:
//!   the exterior build reuses the inn's decoded textures instead
//!   of re-decoding them (the images already live in
//!   `Assets<Image>`, which is app-wide — the cache only holds
//!   the handles, so persistence costs no extra memory).
//! - States: `Ready(Handle)` / `InFlight` / `Missing`. A texture
//!   is decoded at most once per run while it stays in the
//!   cache: the first request submits the job and marks it
//!   `InFlight`; later requests while it is in flight wait (no
//!   duplicate job); a failed read/decode marks it `Missing`
//!   permanently (the material proceeds without that texture,
//!   exactly as the synchronous path did). A texture evicted at
//!   a scene boundary re-decodes on next request (one job —
//!   the counters in [`CacheStats`] track distinct keys vs
//!   re-decodes, so the phone log proves the split).
//! - Eviction happens ONLY at scene boundaries (Fix 1,
//!   2026-11-20): `mark_ready` never evicts. The D4 1 GiB
//!   bound evicted mid-build and forced 307-366 re-decodes in
//!   the v0.4.18 exterior build (25 s -> 59 s); deferring
//!   eviction to the boundary restores ~25 s. See
//!   [`TextureCache::evict_at_boundary`] for the
//!   lifetime-safety mechanism.
//! - The main thread never blocks: [`TextureWorkers::drain`]
//!   polls finished results without waiting, and the spawn
//!   pipeline defers objects whose textures are still in flight
//!   (see `scene.rs` `prefetch_nif_materials`), retrying them
//!   on later frames. No frame ever pays a decode.
//!
//! Fallback: if the pool cannot be created (thread spawn
//! failure), the resource is absent and the spawn pipeline
//! decodes synchronously (today's behavior) — the build still
//! works, just slowly. Tests never insert the pool, so they
//! exercise the synchronous path.

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::assets::AssetProvider;
use crate::convert;
use crate::diskcache;

/// Identity of a decoded texture in the cache.
///
/// Color textures are keyed by (diffuse, gradient, palette
/// flags): the palette-remapped image differs from the plain
/// one, and two materials with the same (diffuse, gradient)
/// but different flag combos decode differently — so the flags
/// belong in the key. Normals are keyed by path alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TextureKey {
    Color {
        diffuse: String,
        gradient: Option<String>,
        /// SLSF1 Greyscale_To_PaletteColor (bit 4): the
        /// gradient remaps the source's green channel to a
        /// palette COLOR.
        palette_color: bool,
        /// SLSF1 Greyscale_To_PaletteAlpha (bit 5): the
        /// gradient remaps the source's green channel to a
        /// palette ALPHA.
        palette_alpha: bool,
    },
    Normal {
        path: String,
    },
}

impl TextureKey {
    /// Canonical Color key: paths are normalized
    /// (`assets::normalize`) so `textures\\...` and
    /// `skyrimhd\\build\\pc\\data\\textures\\...` spellings of
    /// the same file share one key and one decode (Fix 2 — the
    /// census found 2 such duplicate pairs wasting 85 MB /
    /// ~0.7 s per exterior build). Normalization is the file
    /// resolution key too (the BSA index is keyed by normalized
    /// path), so two paths that normalize equal resolve to the
    /// same file by construction. NOTE: `normalize` lowercases
    /// — a loose (non-BSA) file with uppercase characters in
    /// its name would miss the loose-file fast path in
    /// `read_file` and fall through to the archive index; no
    /// loose texture files exist in the data, so this is a
    /// documented edge case, not a live behavior change.
    pub fn color(
        diffuse: &str,
        gradient: Option<&str>,
        palette_color: bool,
        palette_alpha: bool,
    ) -> Self {
        TextureKey::Color {
            diffuse: crate::assets::normalize(diffuse),
            gradient: gradient.map(crate::assets::normalize),
            palette_color,
            palette_alpha,
        }
    }

    /// Canonical Normal key (same normalization as [`Self::color`]).
    pub fn normal(path: &str) -> Self {
        TextureKey::Normal {
            path: crate::assets::normalize(path),
        }
    }
}

/// One decode job: read + decode one texture. The key IS the job
/// (it names the files to read and the decode to run).
/// `submitted_at` (P1 A6) stamps the submit time so the drain can
/// measure submit-to-drain pool latency per job.
pub struct DecodeJob {
    pub key: TextureKey,
    pub submitted_at: std::time::Instant,
}

/// A finished job: the decoded Bevy image, or `None` when the
/// file was missing or undecodable (the material proceeds
/// without that texture — the same outcome as the synchronous
/// path's missing-texture branch).
pub struct DecodeResult {
    pub key: TextureKey,
    pub image: Option<Image>,
    /// P1 A6: carried through from the job — the drain computes
    /// submit-to-drain latency from this.
    pub submitted_at: std::time::Instant,
}

/// Step 0 M-2: one decode worker's observable state (safety
/// addendum §1.3). Instrumentation ONLY — read by the `m2:` line,
/// never used to steer the pool (no cancellation, no re-queue, no
/// admission decision reads it). One slot per worker, behind the
/// pool's shared telemetry Arc (the workers are detached threads
/// — `JoinHandle` dropped at spawn — so the Arc is the only
/// wiring that reaches both the worker and the main thread).
#[derive(Debug, Clone)]
pub enum WorkerState {
    /// Waiting for a job (or the pool is idle).
    Idle,
    /// Decoding this key since `since` (the decode start, not
    /// the submit time — the queue wait is the submit-to-start
    /// gap, which the m2: line does not report).
    Busy {
        key: TextureKey,
        since: std::time::Instant,
    },
}

/// Step 0 M-2: the decode pool's shared telemetry state — one
/// `Arc` shared by the pool (main thread) and every worker
/// thread. Pure counters + per-worker state; NOTHING in the
/// build's behaviour depends on any of it. `Relaxed` ordering:
/// these are sampled telemetry values, never used to synchronize
/// anything (the same discipline as `DECODE_TIMERS`).
struct PoolTelemetry {
    /// Per-worker state, one slot per worker, indexed by worker
    /// id. Each worker writes only its own slot; the main thread
    /// reads all slots for the `m2:` line.
    worker_states: Vec<Mutex<WorkerState>>,
    /// Jobs submitted (`submit` success) / drained (`drain`
    /// receipt). In-flight = submitted − drained (job channel +
    /// decoding + result channel).
    submitted: AtomicU64,
    drained: AtomicU64,
    /// Results sitting in the result channel: incremented by the
    /// worker BEFORE sending (so `drain` can never decrement
    /// before the increment lands), decremented by `drain` on
    /// receipt. Each result is a full RGBA8 image (up to ~85 MB)
    /// — this is the unbounded-queue finding's measurement.
    results_queued_count: AtomicU64,
    results_queued_bytes: AtomicU64,
    /// Submit-to-drain latency histogram (ms buckets, see
    /// `latency_bucket_index`) + total (µs, for the mean).
    latency_buckets: [AtomicU64; 7],
    latency_total_us: AtomicU64,
}

impl PoolTelemetry {
    fn new(workers: usize) -> Self {
        PoolTelemetry {
            worker_states: (0..workers)
                .map(|_| Mutex::new(WorkerState::Idle))
                .collect(),
            submitted: AtomicU64::new(0),
            drained: AtomicU64::new(0),
            results_queued_count: AtomicU64::new(0),
            results_queued_bytes: AtomicU64::new(0),
            latency_buckets: [
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ],
            latency_total_us: AtomicU64::new(0),
        }
    }
}

/// Step 0 M-2: latency histogram buckets (ms): <10, 10–50,
/// 50–100, 100–250, 250–500, 500–1000, >1000. Pure function —
/// unit-tested below.
fn latency_bucket_index(latency_ms: f64) -> usize {
    if latency_ms < 10.0 {
        0
    } else if latency_ms < 50.0 {
        1
    } else if latency_ms < 100.0 {
        2
    } else if latency_ms < 250.0 {
        3
    } else if latency_ms < 500.0 {
        4
    } else if latency_ms < 1000.0 {
        5
    } else {
        6
    }
}

/// The worker pool: N decode threads + the job/result channels.
/// A Bevy Resource (app lifetime). `Send` + `Sync`: the job
/// sender is `Sync` on its own; the result receiver sits behind
/// a `Mutex`.
///
/// The threads are detached (no stored `JoinHandle` — handles
/// are not `Sync`): they exit when the job channel closes (pool
/// dropped) or the result channel closes (main thread gone).
/// They hold no resources needing cleanup beyond read-only file
/// handles, which the OS reclaims on process exit.
#[derive(Resource)]
pub struct TextureWorkers {
    job_tx: mpsc::Sender<DecodeJob>,
    result_rx: Mutex<mpsc::Receiver<DecodeResult>>,
    /// Step 0 M-2: shared telemetry (per-worker state + counters).
    /// Read by the `m2:` line only; no behaviour depends on it.
    telemetry: Arc<PoolTelemetry>,
}

impl TextureWorkers {
    /// Spawn the pool. Each worker opens its own `AssetProvider`
    /// from `data_dir` (the BSA indexing overlaps the ESM parse
    /// — the pool is created at app start, before the load).
    /// Returns `None` when no worker thread could be spawned
    /// (the caller falls back to synchronous decode).
    pub fn new(data_dir: &Path) -> Option<Self> {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 4);
        let (job_tx, job_rx) = mpsc::channel::<DecodeJob>();
        let (result_tx, result_rx) = mpsc::channel::<DecodeResult>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        // Step 0 M-2: one telemetry slot per worker (a worker
        // whose thread fails to spawn keeps its slot Idle
        // forever — the m2: line shows it as idle, which is
        // true: it never decoded anything).
        let telemetry = Arc::new(PoolTelemetry::new(workers));
        let mut spawned = 0;
        for i in 0..workers {
            let job_rx = Arc::clone(&job_rx);
            let result_tx = result_tx.clone();
            let dir = data_dir.to_path_buf();
            let telemetry = Arc::clone(&telemetry);
            let built = std::thread::Builder::new()
                .name(format!("texdecode-{i}"))
                .spawn(move || worker_loop(dir, job_rx, result_tx, telemetry, i));
            match built {
                Ok(_) => spawned += 1,
                Err(e) => {
                    crate::startup_log::log(&format!(
                        "texdecode: worker {i} failed to spawn: {e}"
                    ));
                }
            }
        }
        // The pool's own result_tx clone must be dropped, or the
        // channel never disconnects (the workers hold the rest).
        drop(result_tx);
        if spawned == 0 {
            return None;
        }
        crate::startup_log::log(&format!(
            "texdecode: {spawned} worker(s) decoding DDS off the main thread"
        ));
        Some(TextureWorkers {
            job_tx,
            result_rx: Mutex::new(result_rx),
            telemetry,
        })
    }

    /// Submit a job. Returns `false` when all workers are gone
    /// (the caller treats the texture as missing — the material
    /// proceeds without it rather than stalling).
    pub fn submit(&self, key: TextureKey) -> bool {
        let ok = self
            .job_tx
            .send(DecodeJob {
                key,
                submitted_at: std::time::Instant::now(),
            })
            .is_ok();
        // Step 0 M-2: count successful submits only (a failed
        // send means no job exists to drain).
        if ok {
            self.telemetry.submitted.fetch_add(1, Ordering::Relaxed);
        }
        ok
    }

    /// Drain all finished results (non-blocking), applying
    /// `apply` to each. EVERY available result is delivered —
    /// there is no early exit, by design: this loop is the
    /// results channel's ONLY consumer, so a dropped result
    /// leaves its key `InFlight` forever and hangs the build on
    /// the pending object (the 2026-11-19 flaky hang — the old
    /// `Vec`-returning drain let the caller `break` out of the
    /// loop on a budget check and drop the remainder). The
    /// closure form exists so the caller CANNOT break out of
    /// the drain mid-way; the per-result work is microseconds
    /// of bookkeeping, so there is no frame to save. The caller
    /// turns each result into an `Assets<Image>` entry and
    /// marks the cache `Ready` (or `Missing` when the image
    /// is `None`).
    pub fn drain(&self, mut apply: impl FnMut(DecodeResult)) {
        let rx = self.result_rx.lock().unwrap_or_else(|e| e.into_inner());
        while let Ok(result) = rx.try_recv() {
            // Step 0 M-2: per-result telemetry, before `apply`
            // (the latency is submit-to-drain — the receipt
            // time, not the apply time). The queued counters
            // were incremented by the worker before sending, so
            // the decrement below can never run first; the
            // saturating form is belt-and-braces against a
            // torn read, not a live race.
            let latency_ms = result.submitted_at.elapsed().as_secs_f64() * 1000.0;
            let bytes = result
                .image
                .as_ref()
                .and_then(|img| img.data.as_ref().map(Vec::len))
                .unwrap_or(0) as u64;
            self.telemetry.drained.fetch_add(1, Ordering::Relaxed);
            let _ = self.telemetry.results_queued_count.try_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |v| Some(v.saturating_sub(1)),
            );
            let _ = self.telemetry.results_queued_bytes.try_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |v| Some(v.saturating_sub(bytes)),
            );
            self.telemetry.latency_buckets[latency_bucket_index(latency_ms)]
                .fetch_add(1, Ordering::Relaxed);
            self.telemetry
                .latency_total_us
                .fetch_add((latency_ms * 1000.0) as u64, Ordering::Relaxed);
            apply(result);
        }
    }

    /// Step 0 M-2: one decode in-flight line (per stage boundary
    /// + heartbeat, logged by `spawn_chunk`). OBSERVATION-ONLY
    /// (§96 clarification 1): the reservation and fallback
    /// fields are B1 concepts and B1 is NOT implemented, so
    /// they are reported as UNAVAILABLE — this method never
    /// implements B1 behaviour to generate telemetry. The
    /// latency mean is derived from the histogram total, so it
    /// is an exact mean of the drained jobs, not an estimate.
    pub fn m2_line(&self) -> String {
        let t = &self.telemetry;
        let submitted = t.submitted.load(Ordering::Relaxed);
        let drained = t.drained.load(Ordering::Relaxed);
        let in_flight = submitted.saturating_sub(drained);
        let queued_count = t.results_queued_count.load(Ordering::Relaxed);
        let queued_bytes = t.results_queued_bytes.load(Ordering::Relaxed);
        let total_us = t.latency_total_us.load(Ordering::Relaxed);
        let mean_ms = if drained > 0 {
            total_us as f64 / drained as f64 / 1000.0
        } else {
            0.0
        };
        let buckets: Vec<u64> = t
            .latency_buckets
            .iter()
            .map(|b| b.load(Ordering::Relaxed))
            .collect();
        let mut busy: Vec<String> = Vec::new();
        for (i, slot) in t.worker_states.iter().enumerate() {
            let state = slot.lock().unwrap_or_else(|e| e.into_inner());
            if let WorkerState::Busy { key, since } = &*state {
                busy.push(format!(
                    "w{i}:{key:?} ({}ms)",
                    since.elapsed().as_millis()
                ));
            }
        }
        format!(
            "m2: in_flight={in_flight} (submitted={submitted} drained={drained}) workers_busy={}/{} busy=[{}] results_queued={queued_count} ({} bytes) latency_ms mean={mean_ms:.1} buckets=[<10:{} 10-50:{} 50-100:{} 100-250:{} 250-500:{} 500-1000:{} >1000:{}] reservation=unavailable (B1 not implemented) fallback=unavailable (B1 not implemented)",
            busy.len(),
            t.worker_states.len(),
            busy.join(", "),
            queued_bytes,
            buckets[0],
            buckets[1],
            buckets[2],
            buckets[3],
            buckets[4],
            buckets[5],
            buckets[6],
        )
    }

    /// Test-only snapshot of the M-2 counters: (submitted,
    /// drained, results queued, queued bytes, latency buckets).
    /// The shipped binary has no reader for this.
    #[cfg(test)]
    pub fn m2_snapshot(&self) -> (u64, u64, u64, u64, [u64; 7]) {
        let t = &self.telemetry;
        let mut buckets = [0u64; 7];
        for (i, b) in t.latency_buckets.iter().enumerate() {
            buckets[i] = b.load(Ordering::Relaxed);
        }
        (
            t.submitted.load(Ordering::Relaxed),
            t.drained.load(Ordering::Relaxed),
            t.results_queued_count.load(Ordering::Relaxed),
            t.results_queued_bytes.load(Ordering::Relaxed),
            buckets,
        )
    }
}

/// Decode one texture (the worker's per-job work, extracted so
/// the worker loop can `catch_unwind` around it). Mirrors
/// `real_material`'s branches exactly (same functions, same
/// fallbacks): a gradient that fails to read falls back to the
/// plain source; a missing or undecodable file yields `None`.
/// The disk cache rides the process-wide static (rev2 §1.4) —
/// when it is unset (the default), this is exactly today's
/// decode path.
fn decode_one(provider: &mut AssetProvider, key: &TextureKey) -> Option<Image> {
    // G5: a synthetic baked-diffuse path (the facetint
    // session registry) resolves from memory, never from
    // disk — checked before any cache or file work.
    if let TextureKey::Color { diffuse, .. } = key {
        if let Some(image) = crate::facetint::registered_image(diffuse) {
            return Some(image);
        }
    }
    let cache = crate::diskcache::disk_cache().map(|c| &**c);
    decode_one_with_cache(provider, key, cache)
}

// ---------------------------------------------------------------------------
// §3.3 decode-phase timers (package 6)
// ---------------------------------------------------------------------------

/// The three worker decode-phase timers (§3.3, quantities
/// 1–3): source extraction + hash, cache read, BCn decode — in
/// microseconds, accumulated across all worker threads (and the
/// sync-fallback path — `decode_one` is the same function
/// there). A process-wide static, like the disk-cache handle
/// itself (§1.4): `begin_spawning` is at Bevy's 16-param cap
/// and does not take `Res<TextureWorkers>`, so the pool cannot
/// carry the reset point — the static is the only wiring that
/// reaches both the workers and the build-start reset. (The
/// plan's §3.3 sketches the counters "in the worker pool"; the
/// cap forces this shape — see the handoff.) Reset at build
/// start (`begin_spawning`), snapshotted at build-done (the
/// `disk cache:` line). `Relaxed` ordering: these are monotonic
/// counters, never used to synchronize anything.
struct DecodeTimers {
    extract_hash_us: AtomicU64,
    cache_read_us: AtomicU64,
    bcn_decode_us: AtomicU64,
}

static DECODE_TIMERS: DecodeTimers = DecodeTimers {
    extract_hash_us: AtomicU64::new(0),
    cache_read_us: AtomicU64::new(0),
    bcn_decode_us: AtomicU64::new(0),
};

/// Reset all three timers to zero (build start).
pub fn reset_decode_timers() {
    DECODE_TIMERS.extract_hash_us.store(0, Ordering::Relaxed);
    DECODE_TIMERS.cache_read_us.store(0, Ordering::Relaxed);
    DECODE_TIMERS.bcn_decode_us.store(0, Ordering::Relaxed);
}

/// Snapshot the three timers (build-done): (extract+hash,
/// cache read, BCn decode) in microseconds.
pub fn decode_timers_snapshot() -> (u64, u64, u64) {
    (
        DECODE_TIMERS.extract_hash_us.load(Ordering::Relaxed),
        DECODE_TIMERS.cache_read_us.load(Ordering::Relaxed),
        DECODE_TIMERS.bcn_decode_us.load(Ordering::Relaxed),
    )
}

fn add_extract_hash_us(us: u64) {
    DECODE_TIMERS
        .extract_hash_us
        .fetch_add(us, Ordering::Relaxed);
}

fn add_cache_read_us(us: u64) {
    DECODE_TIMERS
        .cache_read_us
        .fetch_add(us, Ordering::Relaxed);
}

fn add_bcn_decode_us(us: u64) {
    DECODE_TIMERS
        .bcn_decode_us
        .fetch_add(us, Ordering::Relaxed);
}

/// `decode_one` with an explicit disk cache (rev2 §1.1, §2.1):
/// between the BSA read and the convert call, look up the
/// entry; on a hit, skip the BCn decode; on a miss, decode
/// exactly as today and write the entry best-effort. Tests pass
/// a temp-dir cache directly and never touch the static
/// (rev2 §1.4); production passes the static (see `decode_one`).
/// With `cache == None` this is byte-for-byte today's decode —
/// the source hash is computed only when a cache is present,
/// so the off state costs one atomic load per job (§1.4).
fn decode_one_with_cache(
    provider: &mut AssetProvider,
    key: &TextureKey,
    cache: Option<&diskcache::DiskCache>,
) -> Option<Image> {
    match key {
        TextureKey::Color {
            diffuse,
            gradient,
            palette_color,
            palette_alpha,
        } => {
            // The BSA bytes are the authority (§2.1): they are
            // always read first, and the source hash is
            // computed from exactly these bytes.
            // §3.3 quantity 1: extraction + hash — from the
            // first read to the hash computation. (A missing
            // file returns before the timer add: no extraction
            // completed, nothing to attribute.)
            let extract_start = Instant::now();
            let bytes = provider.read_file(diffuse)?;
            let grad_bytes = match gradient {
                Some(grad_path) => provider.read_file(grad_path),
                None => None,
            };
            // A gradient that fails to read falls back to the
            // plain source (today's behavior) — and the entry
            // is neither read nor written: the lookup cannot
            // verify a gradient hash it cannot compute, and a
            // stored entry could never hit.
            let gradient_failed = gradient.is_some() && grad_bytes.is_none();
            // Hashes only exist when a cache is present (zero
            // overhead when the cache is off).
            let hashes = cache.map(|_| {
                (
                    diskcache::hash64(&bytes),
                    grad_bytes
                        .as_ref()
                        .map(|b| diskcache::hash64(b))
                        .unwrap_or(0),
                )
            });
            add_extract_hash_us(extract_start.elapsed().as_micros() as u64);
            if let (Some(cache), Some((source_hash, gradient_hash))) = (cache, hashes) {
                if !gradient_failed {
                    if let Some(image) =
                        cache_lookup_texture(cache, key, source_hash, gradient_hash)
                    {
                        return Some(image);
                    }
                }
            }
            // §3.3 quantity 3: BCn decode — around the convert
            // call. A cache hit returns above, so a warm run
            // accumulates ~0 here (the attribution rule).
            let decode_start = Instant::now();
            let image = match grad_bytes {
                Some(grad_bytes) => convert::dds_palette_remap_to_bevy_image(
                    &bytes,
                    &grad_bytes,
                    *palette_color,
                    *palette_alpha,
                ),
                None => convert::dds_to_bevy_image(&bytes),
            };
            add_bcn_decode_us(decode_start.elapsed().as_micros() as u64);
            if let (Some(cache), Some(image), Some((source_hash, gradient_hash))) =
                (cache, image.as_ref(), hashes)
            {
                if !gradient_failed {
                    cache_store_texture(cache, key, source_hash, gradient_hash, image);
                }
            }
            image
        }
        TextureKey::Normal { path } => {
            // §3.3 quantity 1: extraction + hash.
            let extract_start = Instant::now();
            let bytes = provider.read_file(path)?;
            let hashes = cache.map(|_| diskcache::hash64(&bytes));
            add_extract_hash_us(extract_start.elapsed().as_micros() as u64);
            if let (Some(cache), Some(source_hash)) = (cache, hashes) {
                if let Some(image) = cache_lookup_texture(cache, key, source_hash, 0) {
                    // §163 diagnostic gate (no-op unless
                    // --force-normal-mip0 in screenshot mode):
                    // the cache entry itself is never gated —
                    // the lookup built a fresh Image from it.
                    return Some(convert::apply_force_normal_mip0(image));
                }
            }
            // §3.3 quantity 3: BCn decode.
            let decode_start = Instant::now();
            let image = convert::dds_normal_to_bevy_image(&bytes);
            add_bcn_decode_us(decode_start.elapsed().as_micros() as u64);
            if let (Some(cache), Some(image), Some(source_hash)) =
                (cache, image.as_ref(), hashes)
            {
                cache_store_texture(cache, key, source_hash, 0, image);
            }
            // §163 diagnostic gate, applied AFTER the store so
            // the cached entry keeps the full mip chain; no-op
            // unless --force-normal-mip0 in screenshot mode.
            image.map(convert::apply_force_normal_mip0)
        }
    }
}

/// The cache-hit path (rev2 §1.2): the read returns
/// (width, height, levels, format, data) and the `Image` is
/// constructed through `image_from_rgba_mips` — the same
/// function the decode path uses — so the sampler is applied
/// fresh at construction and never goes stale.
fn cache_lookup_texture(
    cache: &diskcache::DiskCache,
    key: &TextureKey,
    source_hash: u64,
    gradient_hash: u64,
) -> Option<Image> {
    let key_bytes = diskcache::texture_key_bytes(key);
    // §3.3 quantity 2: cache read — around `DiskCache::read`
    // only (not the `Image` construction below).
    let read_start = Instant::now();
    let entry = cache.read(&diskcache::EntryExpectation {
        entry_type: diskcache::EntryType::Texture,
        key_hash: diskcache::key_hash(&key_bytes),
        source_hash,
        gradient_hash,
    });
    add_cache_read_us(read_start.elapsed().as_micros() as u64);
    let entry = entry?;
    let format = match entry.format {
        diskcache::PixelFormat::Srgb => TextureFormat::Rgba8UnormSrgb,
        diskcache::PixelFormat::Linear => TextureFormat::Rgba8Unorm,
    };
    Some(convert::image_from_rgba_mips(
        entry.width,
        entry.height,
        entry.levels,
        entry.data,
        format,
    ))
}

/// The cache-write path (rev2 §2.7): best-effort, after a
/// successful decode. The payload is the exact `Image.data`
/// bytes the decoder produced — bit-identical by construction.
/// Images in a format the decoders never produce are not
/// stored (defensive: the decoders produce exactly sRGB and
/// linear).
fn cache_store_texture(
    cache: &diskcache::DiskCache,
    key: &TextureKey,
    source_hash: u64,
    gradient_hash: u64,
    image: &Image,
) {
    let Some(data) = image.data.as_deref() else {
        return;
    };
    let format = match image.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb => diskcache::PixelFormat::Srgb,
        TextureFormat::Rgba8Unorm => diskcache::PixelFormat::Linear,
        _ => return,
    };
    let key_bytes = diskcache::texture_key_bytes(key);
    cache.write(&diskcache::EntryWrite {
        entry_type: diskcache::EntryType::Texture,
        key_hash: diskcache::key_hash(&key_bytes),
        source_hash,
        gradient_hash,
        texture_version: 0,
        width: image.width(),
        height: image.height(),
        levels: image.texture_descriptor.mip_level_count,
        format,
        payload: data,
    });
}

/// One worker thread: open its own provider, then read + decode
/// jobs until the job channel closes. A panicking decode is
/// caught (see below) — a dead worker must not lose its job.
/// Step 0 M-2: the worker reports its state (Busy + key + since,
/// Idle after the send) into its telemetry slot and counts each
/// result into the channel-backlog counters before sending.
/// Telemetry only — no behaviour reads it.
fn worker_loop(
    data_dir: PathBuf,
    job_rx: Arc<Mutex<mpsc::Receiver<DecodeJob>>>,
    result_tx: mpsc::Sender<DecodeResult>,
    telemetry: Arc<PoolTelemetry>,
    worker_id: usize,
) {
    let mut provider = AssetProvider::new(&data_dir);
    loop {
        let job = {
            // Recover from a poisoned lock (a panicking worker
            // must not kill the pool — a dead pool hangs the
            // build on pending objects).
            let rx = job_rx.lock().unwrap_or_else(|e| e.into_inner());
            rx.recv()
        };
        let Ok(job) = job else {
            break; // job channel closed — the pool is gone.
        };
        // Step 0 M-2: this worker is now decoding `job.key`.
        set_worker_state(&telemetry, worker_id, WorkerState::Busy {
            key: job.key.clone(),
            since: std::time::Instant::now(),
        });
        // A panicking decode must not lose the job: without a
        // result the key stays `InFlight` forever and the build
        // hangs on the pending object (the 2026-11-19 flaky
        // hang's second candidate — a worker dying on one
        // decode). Catch it, report the texture as missing (the
        // material proceeds without it, the same outcome as an
        // undecodable file), log it LOUD, and keep the worker
        // alive for the next job. The provider stays valid after
        // a decode panic (the convert functions are pure; a
        // read seeks before reading), so the worker reuses it.
        let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            decode_one(&mut provider, &job.key)
        }))
        .unwrap_or_else(|_| {
            crate::startup_log::log(&format!(
                "texdecode: worker panicked decoding {:?}; marking missing",
                job.key
            ));
            None
        });
        // Step 0 M-2: count the result into the channel backlog
        // BEFORE sending (so `drain` can never decrement before
        // the increment lands). A failed send means the main
        // thread is gone and the pool is dying — the stale +1
        // dies with it.
        let result_bytes = image
            .as_ref()
            .and_then(|img| img.data.as_ref().map(Vec::len))
            .unwrap_or(0) as u64;
        telemetry
            .results_queued_count
            .fetch_add(1, Ordering::Relaxed);
        telemetry
            .results_queued_bytes
            .fetch_add(result_bytes, Ordering::Relaxed);
        if result_tx
            .send(DecodeResult {
                key: job.key,
                image,
                submitted_at: job.submitted_at,
            })
            .is_err()
        {
            break; // main thread gone.
        }
        // Step 0 M-2: result sent — idle until the next job.
        set_worker_state(&telemetry, worker_id, WorkerState::Idle);
    }
}

/// Step 0 M-2: write one worker's state slot (poison-tolerant —
/// a panicking worker must not kill the pool's telemetry).
fn set_worker_state(telemetry: &PoolTelemetry, worker_id: usize, state: WorkerState) {
    if let Some(slot) = telemetry.worker_states.get(worker_id) {
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        *guard = state;
    }
}

/// The state of one texture in the cache.
#[derive(Debug, Clone)]
pub enum TextureState {
    /// Decoded; the handle is in `Assets<Image>`, plus the
    /// decoded byte length (D4: the eviction budget accounts
    /// decoded bytes, not handles).
    Ready(Handle<Image>, u64),
    /// A decode job is in flight (do not submit another).
    InFlight,
    /// Missing or undecodable — do not retry; the material
    /// proceeds without this texture.
    Missing,
}

/// Cache-budget design (D4, revised 2026-11-20 by the loading
/// investigation — docs/loading-regression-investigation-20261120.md):
/// the budget is a RUNTIME value (see [`TextureCache::new`]),
/// read from `dovahengine.cfg` (`texture_cache_budget_mb`,
/// `config.rs`) with a 4096 MB measurement default and a 1024 MB
/// selectable baseline. The D4 1 GiB bound CAUSED the v0.4.18
/// exterior regression (25 s -> 59 s): the inn+exterior working
/// set is 3,879 MB, so the bound evicted textures mid-build and
/// forced 307-366 re-decodes. The 1 GiB figure's design
/// assumption ("covers ~2 scenes' working sets") was REFUTED by
/// measurement — 56 keys >= 16 MB hold 68% of the bytes, and six
/// 85.3 MB 4096^2 keys alone are half the old budget.
/// Eviction now happens ONLY at scene boundaries
/// ([`TextureCache::evict_at_boundary`]) — never mid-build —
/// so the budget bounds growth ACROSS transitions without
/// churning within a build. The budget does not shrink a
/// single scene's peak (live materials hold their textures
/// regardless of the cache). 4 GiB is NOT approved as
/// permanent (Dylan 03:27 EST) — the phone log decides
/// between the measurement default and the baseline.
pub const TEXTURE_CACHE_BUDGET_MB_DEFAULT: u64 = 4096;
/// The 1 GiB selectable baseline (Dylan 04:06 EST). Live code
/// reads the budget from dovahengine.cfg, so this const is the
/// NAMED baseline value, not a live default — its only
/// reference is the `budget_is_configurable` test, which pins
/// the value. (Without the allow, the non-test lib build warns
/// it is never used; the test build does not, because the test
/// reads it.)
#[allow(dead_code)]
pub const TEXTURE_CACHE_BUDGET_MB_BASELINE: u64 = 1024;

/// Cache telemetry for the phone log (D4, extended Fix 6).
#[derive(Debug, Clone, Copy, Default)]
pub struct CacheStats {
    /// Ready entries (decoded textures held).
    pub ready: usize,
    /// Decoded bytes held by Ready entries.
    pub bytes: u64,
    /// Entries evicted so far this run.
    pub evictions: u64,
    /// Bytes freed by evictions so far this run.
    pub evicted_bytes: u64,
    /// Distinct texture keys ever submitted this run.
    pub distinct: u64,
    /// Total decode jobs submitted this run (= misses).
    pub jobs: u64,
    /// Re-decodes: jobs for keys submitted before
    /// (`jobs - distinct`).
    pub re_decodes: u64,
    /// Cache hits: `get` returning a Ready entry.
    pub hits: u64,
    /// Cache misses: jobs submitted (a `get` that found no
    /// entry, followed by a submit).
    pub misses: u64,
}

impl CacheStats {
    /// One-line rendering of every counter, in the SAME field
    /// order and wording as the build-done cache line in
    /// `scene.rs` (so the phone-log gates read the periodic
    /// snapshots the same way they read the build-done line).
    /// The caller adds its own prefix (`texture cache: ` at
    /// build-done, `texture cache snapshot: window N: ` for
    /// the periodic line). The "decoded/uploaded" wording is
    /// deliberate (Order 4 follow-up): the MB figure is
    /// historical decoded bytes, not current RAM — the CPU Vec
    /// is freed at extraction — and eviction frees no CPU
    /// memory, so neither counter may claim memory held or
    /// freed.
    pub fn summary(&self) -> String {
        format!(
            "{} ready textures, {} MB decoded/uploaded, {} evictions ({} evicted decoded-byte accounting MB), {} distinct / {} jobs / {} re-decodes, {} hits / {} misses",
            self.ready,
            self.bytes / (1024 * 1024),
            self.evictions,
            self.evicted_bytes / (1024 * 1024),
            self.distinct,
            self.jobs,
            self.re_decodes,
            self.hits,
            self.misses
        )
    }
}

/// The persistent texture cache: texture path -> decoded image
/// handle. A Bevy Resource, NOT per-scene: it lives across the
/// inn -> exterior transition, so shared textures (WoodPost02,
/// StoneFloor01, ...) decode once per RUN, not once per scene.
/// Bounded by the runtime budget (see [`TextureCache::new`]),
/// LRU eviction (a monotonic sequence counter; touched on `get`
/// and `mark_ready`) — but eviction happens ONLY at scene
/// boundaries ([`TextureCache::evict_at_boundary`]), never
/// mid-build. Eviction drops the cache's handle only — Bevy's
/// handle refcounting keeps any asset a live material holds, so
/// eviction can never free a texture in use.
#[derive(Resource)]
pub struct TextureCache {
    map: HashMap<TextureKey, TextureState>,
    /// Decoded bytes held by Ready entries.
    bytes: u64,
    /// Last-use sequence per key (LRU order).
    last_used: HashMap<TextureKey, u64>,
    /// Monotonic sequence counter.
    seq: u64,
    /// Entries evicted so far this run.
    evictions: u64,
    /// Bytes freed by evictions so far this run.
    evicted_bytes: u64,
    /// The eviction budget in bytes (runtime-configurable —
    /// Fix 1b; `Default` is the 4 GiB measurement default).
    budget_bytes: u64,
    /// Keys ever submitted this run (the distinct-key count is
    /// `seen.len()`; a re-submit for a seen key is a re-decode).
    seen: std::collections::HashSet<TextureKey>,
    /// Cache hits: `get` returning a Ready entry.
    hits: u64,
    /// Cache misses: jobs submitted via `mark_in_flight`.
    misses: u64,
    /// P1 B4: keys bound during the CURRENT build (recorded on
    /// `get`-hit + `mark_ready`). Snapshot at Finish into
    /// `scene_sets` (see `snapshot_scene`); drained there, so it
    /// holds exactly one build's touches. Terrain bake textures
    /// are NOT here (the VTXT map, not this cache).
    build_touched: std::collections::HashSet<TextureKey>,
    /// P1 B4: per-scene recorded texture sets, keyed by cell
    /// form ID. At load receipt, `poll_load` evicts cache
    /// entries NOT in the destination's recorded set (see
    /// `evict_not_in_set`). First visits have no set → skip.
    scene_sets: std::collections::HashMap<u32, std::collections::HashSet<TextureKey>>,
    /// P1 B5: last-touch WALL time per key (touched on `get`-hit
    /// + `mark_ready`, like `last_used`). The LRU sequence does
    /// not advance in InGame, so a time-based sweep needs its
    /// own clock. Ready entries only (cleaned up alongside
    /// `last_used` in every eviction path).
    last_touch_time: std::collections::HashMap<TextureKey, std::time::Instant>,
}

impl Default for TextureCache {
    fn default() -> Self {
        Self::new(TEXTURE_CACHE_BUDGET_MB_DEFAULT * 1024 * 1024)
    }
}

impl TextureCache {
    /// A cache with the given eviction budget in bytes. The app
    /// constructs it from `dovahengine.cfg`
    /// (`texture_cache_budget_mb`); tests use small budgets to
    /// exercise eviction without real images.
    pub fn new(budget_bytes: u64) -> Self {
        TextureCache {
            map: HashMap::new(),
            bytes: 0,
            last_used: HashMap::new(),
            seq: 0,
            evictions: 0,
            evicted_bytes: 0,
            budget_bytes,
            seen: std::collections::HashSet::new(),
            hits: 0,
            misses: 0,
            build_touched: std::collections::HashSet::new(),
            scene_sets: std::collections::HashMap::new(),
            last_touch_time: std::collections::HashMap::new(),
        }
    }

    /// The configured eviction budget in bytes (for the
    /// startup log line).
    pub fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    /// The current LRU sequence (P3 part 2): `begin_spawning`
    /// captures this at build start as the watermark for the
    /// second eviction pass ([`Self::evict_untouched_since`]).
    /// Starts at 0; every touch (`get` on a Ready hit,
    /// `mark_ready`) increments before recording, so every
    /// `last_used` is >= 1 and a watermark of 0 evicts nothing.
    pub fn current_seq(&self) -> u64 {
        self.seq
    }

    /// Look up a texture's state (`None` = never requested).
    /// Touches Ready entries (refreshes their LRU position)
    /// and counts the hit (Fix 6). An `InFlight` return is
    /// neither a hit nor a miss — the caller waits.
    pub fn get(&mut self, key: &TextureKey) -> Option<&TextureState> {
        if matches!(self.map.get(key), Some(TextureState::Ready(..))) {
            self.hits += 1;
            self.seq += 1;
            self.last_used.insert(key.clone(), self.seq);
            // P1 B4: record the build touch.
            self.build_touched.insert(key.clone());
            // P1 B5: record the wall-clock touch.
            self.last_touch_time
                .insert(key.clone(), std::time::Instant::now());
        }
        self.map.get(key)
    }

    /// Mark a texture in flight (after submitting its job).
    /// Counts the miss (Fix 6): only a transition INTO
    /// `InFlight` from another state counts — a second mark
    /// on an already-in-flight key is idempotent (one job, one
    /// miss). First-time keys join `seen` (the distinct count);
    /// a re-submit for a seen key is a re-decode
    /// (`misses - seen.len()`).
    pub fn mark_in_flight(&mut self, key: TextureKey) {
        if !matches!(self.map.get(&key), Some(TextureState::InFlight)) {
            self.misses += 1;
            self.seen.insert(key.clone());
        }
        self.remove_ready_accounting(&key);
        self.map.insert(key, TextureState::InFlight);
    }

    /// Mark a texture ready with its image handle and decoded
    /// byte length. Does NOT evict — eviction happens ONLY at
    /// scene boundaries ([`Self::evict_at_boundary`], Fix 1):
    /// the D4 mid-build eviction forced 307-366 re-decodes in
    /// the v0.4.18 exterior build (25 s -> 59 s). Within a
    /// build the cache grows to the scene's working set; the
    /// budget bounds growth ACROSS transitions, not within one.
    pub fn mark_ready(&mut self, key: TextureKey, handle: Handle<Image>, bytes: u64) {
        self.remove_ready_accounting(&key);
        self.bytes += bytes;
        self.seq += 1;
        self.last_used.insert(key.clone(), self.seq);
        // P1 B4: record the build touch (a decode that landed
        // during this build belongs to this scene's set).
        self.build_touched.insert(key.clone());
        // P1 B5: record the wall-clock touch.
        self.last_touch_time
            .insert(key.clone(), std::time::Instant::now());
        self.map
            .insert(key.clone(), TextureState::Ready(handle, bytes));
    }

    /// Mark a texture missing (no retry — the material proceeds
    /// without it, as the synchronous path did).
    pub fn mark_missing(&mut self, key: TextureKey) {
        self.remove_ready_accounting(&key);
        self.map.insert(key, TextureState::Missing);
    }

    /// Telemetry for the phone log (D4, extended Fix 6).
    pub fn stats(&self) -> CacheStats {
        let distinct = self.seen.len() as u64;
        CacheStats {
            ready: self
                .map
                .values()
                .filter(|s| matches!(s, TextureState::Ready(..)))
                .count(),
            bytes: self.bytes,
            evictions: self.evictions,
            evicted_bytes: self.evicted_bytes,
            distinct,
            jobs: self.misses,
            re_decodes: self.misses.saturating_sub(distinct),
            hits: self.hits,
            misses: self.misses,
        }
    }

    /// Keys currently `InFlight` (the heartbeat diagnostic: when
    /// the build stalls on pending objects, this names the
    /// textures it is waiting on — a key that stays `InFlight`
    /// across heartbeats is a lost result or a dead worker, not
    /// a slow decode).
    pub fn in_flight_keys(&self) -> Vec<TextureKey> {
        self.map
            .iter()
            .filter(|(_, state)| matches!(state, TextureState::InFlight))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Drop a key's Ready accounting (bytes + LRU slot) when its
    /// state is replaced — a re-decode after eviction, or a
    /// Ready entry moving to InFlight/Missing. No-op when the
    /// key is not Ready.
    fn remove_ready_accounting(&mut self, key: &TextureKey) {
        if let Some(TextureState::Ready(_, old_bytes)) = self.map.get(key) {
            self.bytes -= *old_bytes;
            self.last_used.remove(key);
            // P1 B5: the entry is no longer Ready — its touch
            // time is meaningless until mark_ready re-records it.
            self.last_touch_time.remove(key);
        }
    }

    /// Evict LRU Ready entries down to the budget — called ONLY
    /// at scene-transition boundaries, from OnEnter(Loading)
    /// (`transition_cache_cleanup` in lib.rs; P1 B3 moved it
    /// there from `begin_spawning`). NEVER call this mid-build:
    /// within a build the cache grows to the scene's working
    /// set, and evicting there is what forced the v0.4.18
    /// re-decodes.
    ///
    /// Lifetime safety (Dylan's critical requirement — the
    /// mechanism, stated exactly):
    /// - Bevy refcounting is the floor: eviction drops ONLY
    ///   the cache's handle. A texture a live material holds
    ///   (or a pending GPU upload holds — Bevy's render-asset
    ///   system keeps its own handle until the upload
    ///   completes) stays alive in `Assets<Image>`; dropping
    ///   the cache's handle cannot free it, so eviction can
    ///   never cause a use-after-free. What Bevy does NOT
    ///   guarantee is that the texture is still in the CACHE
    ///   when the next scene asks for it — that is what the
    ///   boundary timing adds (below).
    /// - The boundary timing is the rest: the hook runs in
    ///   `begin_spawning`, after the door transition has
    ///   despawned the old scene's entities and before the new
    ///   build starts (no deferred object is pending on any
    ///   key, so no eviction can strand a waiter — the only
    ///   re-decodes a boundary eviction can cause are
    ///   cross-scene, bounded by the key overlap, <= 59 keys
    ///   for Riverwood). CORRECTION (P3, 2026-11-20): the
    ///   despawn drops only the ENTITIES' handles — the old
    ///   scene's materials live in `SpawnProgress` and survive
    ///   until the replacement, which is issued AFTER this
    ///   eviction runs. So at the boundary, eviction drops
    ///   only the cache's handle; the GPU release for an
    ///   evicted texture waits for the replacement to drop the
    ///   material handles, during the new build (P3 §2.3).
    ///   The reclaim that actually lands at the boundary is
    ///   only for textures with no other holder. The second
    ///   pass ([`Self::evict_untouched_since`], at Finish) is
    ///   the one that reclaims old-scene GPU memory after the
    ///   replacement.
    /// - `InFlight` keys are never victims (the filter is
    ///   Ready-only): a decode in flight at the boundary keeps
    ///   its result. `Missing` keys hold no bytes and are
    ///   untouched.
    /// - The last Ready entry is never evicted: with one entry
    ///   it is also the most recently used, and evicting it
    ///   would force a re-decode of a texture the next scene
    ///   almost certainly needs (the D4 oversize-entry rule,
    ///   kept).
    pub fn evict_at_boundary(&mut self) {
        let mut ready_count = self
            .map
            .values()
            .filter(|s| matches!(s, TextureState::Ready(..)))
            .count();
        while self.bytes > self.budget_bytes && ready_count > 1 {
            let victim = self
                .map
                .iter()
                .filter(|(_, s)| matches!(s, TextureState::Ready(..)))
                .min_by_key(|(k, _)| self.last_used.get(*k).copied().unwrap_or(0))
                .map(|(k, _)| k.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some(TextureState::Ready(_, freed)) = self.map.remove(&victim) {
                self.bytes -= freed;
                self.evictions += 1;
                self.evicted_bytes += freed;
            }
            self.last_used.remove(&victim);
            self.last_touch_time.remove(&victim);
            ready_count -= 1;
        }
    }

    /// Evict Ready entries untouched since `since_seq` — the
    /// P3 part 2 second eviction pass, called ONLY at Finish
    /// from `spawn_chunk` (scene.rs). The boundary eviction
    /// ([`Self::evict_at_boundary`]) runs BEFORE the
    /// `SpawnProgress` replacement, while the old scene's
    /// materials still hold their image handles, so it cannot
    /// reclaim old-scene GPU memory (P3 §2.3). By Finish the
    /// replacement has dropped the old materials and the new
    /// scene has bound every texture it uses — each bind
    /// touches the entry's LRU position (`get` on a hit,
    /// `mark_ready` on a decode landing) — so an entry with
    /// `last_used <= since_seq` (the sequence at build start)
    /// is referenced by nothing live: the cache's handle is
    /// its last handle, and dropping it frees the GPU texture
    /// ~1 frame later (Bevy `Unused` → render-world unload).
    /// The `<=` is exact, not an off-by-one: a touch during
    /// the build increments the sequence BEFORE recording, so
    /// build touches always land strictly above the watermark
    /// and old-scene touches always land at or below it.
    ///
    /// Why Finish, not earlier: the unreferenced set is only
    /// KNOWN once the build has bound everything it will bind
    /// — mid-build, a not-yet-touched entry may belong to an
    /// object later in cell order, and evicting it is the D4
    /// re-decode trap. Dressing / MapBake never touch this
    /// cache (terrain uses the VTXT map, water uses direct
    /// `images.add`), and nothing touches it after Finish in
    /// the same scene (only `begin_spawning` / `spawn_chunk`
    /// mutate it), so Finish is the earliest safe point.
    ///
    /// Lifetime safety: the same floor as the boundary
    /// eviction — dropping the cache's handle can never free
    /// a texture a live material (or a pending GPU upload)
    /// holds, so a miscounted entry costs a re-decode, never
    /// a use-after-free. `InFlight` / `Missing` entries are
    /// never victims (Ready-only, like the boundary pass).
    /// Returns (entries evicted, bytes freed).
    pub fn evict_untouched_since(&mut self, since_seq: u64) -> (u64, u64) {
        let victims: Vec<TextureKey> = self
            .map
            .iter()
            .filter(|(k, s)| {
                matches!(s, TextureState::Ready(..))
                    && self.last_used.get(*k).copied().unwrap_or(0) <= since_seq
            })
            .map(|(k, _)| k.clone())
            .collect();
        let mut evicted = 0u64;
        let mut freed = 0u64;
        for victim in victims {
            if let Some(TextureState::Ready(_, bytes)) = self.map.remove(&victim) {
                self.bytes -= bytes;
                self.evictions += 1;
                self.evicted_bytes += bytes;
                evicted += 1;
                freed += bytes;
            }
            self.last_used.remove(&victim);
            self.last_touch_time.remove(&victim);
        }
        (evicted, freed)
    }

    /// P1 B4: snapshot the current build's touched keys as the
    /// recorded set for `form_id`, draining `build_touched`.
    /// Called at Finish (spawn_chunk), when the build has bound
    /// everything it will bind. A re-visit OVERWRITES the old
    /// set (the latest build is the freshest record).
    pub fn snapshot_scene(&mut self, form_id: u32) {
        let touched = std::mem::take(&mut self.build_touched);
        self.scene_sets.insert(form_id, touched);
    }

    /// P1 B4: the recorded set for a cell form ID, if the scene
    /// has been built before this run.
    pub fn scene_set(&self, form_id: u32) -> Option<&std::collections::HashSet<TextureKey>> {
        self.scene_sets.get(&form_id)
    }

    /// Step 0 M-7a: the recorded set for a cell form ID, as
    /// (key count, Ready bytes). Keys in the set that are no
    /// longer Ready (evicted since the set was recorded) count
    /// toward the key count but contribute 0 bytes. Returns
    /// (0, 0) when the scene has no recorded set (first visit).
    pub fn scene_set_bytes(&self, form_id: u32) -> (usize, u64) {
        let Some(set) = self.scene_sets.get(&form_id) else {
            return (0, 0);
        };
        let bytes: u64 = set
            .iter()
            .filter_map(|k| match self.map.get(k) {
                Some(TextureState::Ready(_, b)) => Some(*b),
                _ => None,
            })
            .sum();
        (set.len(), bytes)
    }

    /// Step 0 M-4: retained byte accounting — one line per stage
    /// boundary (logged by `spawn_chunk`): Ready count + live
    /// bytes (the maintained `bytes` field — decoded bytes held
    /// by Ready entries) + the current build's touches + every
    /// recorded per-scene set (form ID → key count / Ready keys
    /// / Ready bytes). Retained = held AFTER the phase, not
    /// allocated during it.
    pub fn m4_line(&self, phase: &str) -> String {
        let ready = self
            .map
            .values()
            .filter(|s| matches!(s, TextureState::Ready(..)))
            .count();
        let mut scenes: Vec<String> = Vec::new();
        for (form_id, set) in &self.scene_sets {
            let ready_keys = set
                .iter()
                .filter(|k| matches!(self.map.get(*k), Some(TextureState::Ready(..))))
                .count();
            let bytes: u64 = set
                .iter()
                .filter_map(|k| match self.map.get(k) {
                    Some(TextureState::Ready(_, b)) => Some(*b),
                    _ => None,
                })
                .sum();
            scenes.push(format!(
                "0x{form_id:08x}={}/{}/{}MB",
                set.len(),
                ready_keys,
                bytes / (1024 * 1024)
            ));
        }
        scenes.sort();
        format!(
            "m4: phase={phase} ready={ready} bytes={}MB build_touched={} scenes=[{}]",
            self.bytes / (1024 * 1024),
            self.build_touched.len(),
            scenes.join(", ")
        )
    }

    /// P1 B4: evict Ready entries NOT in `keep` — the
    /// destination scene's recorded set, at load receipt. The
    /// old scene's handles are gone by then (B2), so dropping
    /// the cache's handle frees the GPU texture ~1 frame later.
    /// Ready-only, like the other eviction passes; `InFlight` /
    /// `Missing` entries are never victims. Returns (entries
    /// evicted, bytes freed). A miscounted entry costs a
    /// re-decode, never a use-after-free (the same floor as the
    /// boundary eviction).
    pub fn evict_not_in_set(
        &mut self,
        keep: &std::collections::HashSet<TextureKey>,
    ) -> (u64, u64) {
        let victims: Vec<TextureKey> = self
            .map
            .iter()
            .filter(|(k, s)| matches!(s, TextureState::Ready(..)) && !keep.contains(*k))
            .map(|(k, _)| k.clone())
            .collect();
        let mut evicted = 0u64;
        let mut freed = 0u64;
        for victim in victims {
            if let Some(TextureState::Ready(_, bytes)) = self.map.remove(&victim) {
                self.bytes -= bytes;
                self.evictions += 1;
                self.evicted_bytes += bytes;
                evicted += 1;
                freed += bytes;
            }
            self.last_used.remove(&victim);
            self.last_touch_time.remove(&victim);
        }
        (evicted, freed)
    }

    /// P1 revision (v0.4.28 ktr4 — the A1 gate failed: images
    /// NOT DRAINED at all three transitions because the cache
    /// held the old scene's images through every build): evict
    /// Ready entries IN `victims` — the CURRENT scene's
    /// recorded set, at the transition fire frame on a first
    /// visit (the destination has no recorded set, so B4's
    /// selective path cannot run). The old scene's handles are
    /// gone by then (B2 + the entity despawn), so dropping the
    /// cache's handle frees the GPU texture ~1 frame later —
    /// the images drain DURING the worker load, like the
    /// meshes/materials do. Ready-only, like the other
    /// eviction passes; `InFlight` / `Missing` entries are
    /// never victims. Entries NOT in the set are left alone
    /// (they belong to no scene this run has recorded — the
    /// Finish second eviction normally leaves none, but the
    /// fire frame does not assume that). Returns (entries
    /// evicted, bytes freed). A miscounted entry costs a
    /// re-decode, never a use-after-free (the same floor as
    /// the boundary eviction).
    pub fn evict_in_set(
        &mut self,
        victims: &std::collections::HashSet<TextureKey>,
    ) -> (u64, u64) {
        let doomed: Vec<TextureKey> = self
            .map
            .iter()
            .filter(|(k, s)| matches!(s, TextureState::Ready(..)) && victims.contains(*k))
            .map(|(k, _)| k.clone())
            .collect();
        let mut evicted = 0u64;
        let mut freed = 0u64;
        for victim in doomed {
            if let Some(TextureState::Ready(_, bytes)) = self.map.remove(&victim) {
                self.bytes -= bytes;
                self.evictions += 1;
                self.evicted_bytes += bytes;
                evicted += 1;
                freed += bytes;
            }
            self.last_used.remove(&victim);
            self.last_touch_time.remove(&victim);
        }
        (evicted, freed)
    }

    /// P1 B5: count Ready entries untouched for longer than
    /// `older_than` — (entries, bytes). A measurement, not an
    /// eviction: the log-only sweep probe reads this. An entry
    /// with no touch-time record counts as a candidate
    /// (conservative for a probe — better to over-count than
    /// under-count; in practice every Ready entry passes
    /// through mark_ready, so a missing record should not
    /// happen).
    pub fn count_untouched_older_than(
        &self,
        older_than: std::time::Duration,
    ) -> (usize, u64) {
        let now = std::time::Instant::now();
        let mut entries = 0usize;
        let mut bytes = 0u64;
        for (key, state) in self.map.iter() {
            let TextureState::Ready(_, entry_bytes) = state else {
                continue;
            };
            let stale = match self.last_touch_time.get(key) {
                Some(touched) => now.duration_since(*touched) > older_than,
                None => true,
            };
            if stale {
                entries += 1;
                bytes += *entry_bytes;
            }
        }
        (entries, bytes)
    }
}

/// Window timer for the periodic cache snapshot (same 5 s
/// cadence as the perf windows and the `mem:` heartbeat —
/// [`crate::perf::PERF_WINDOW_SECS`]). Mirrors
/// [`crate::perf::MemoryStats`]: the crash investigation needs
/// the final 30 s of cache counters in the log, and the
/// build-done line only fires once per scene.
#[derive(Debug, Resource)]
pub struct CacheSnapshotTimer {
    window_start: Instant,
    window_index: u32,
}

impl Default for CacheSnapshotTimer {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            window_index: 0,
        }
    }
}

impl CacheSnapshotTimer {
    /// Whether the current window is due.
    pub fn window_due(&self, now: Instant) -> bool {
        now.duration_since(self.window_start).as_secs_f64() >= crate::perf::PERF_WINDOW_SECS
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
    /// first periodic line lands 5 s into play instead of
    /// duplicating the build-done line on the first frame).
    pub fn reset(&mut self, now: Instant) {
        self.window_start = now;
    }
}

/// Log one `texture cache snapshot:` line every 5 s while
/// InGame (registered in `build_windowed_app`, alongside the
/// door chain). Write-through via `startup_log::log` — the
/// line is on disk before the system returns, so a crash
/// loses at most the current window. The `snapshot:` prefix
/// separates these lines from the build-done `texture cache:`
/// line in greps; the counters after it are
/// [`CacheStats::summary`], identical in format.
/// Pure delta rendering for the texture-activity sampler: `None`
/// when nothing changed (the expected case during a menu
/// window — no scene builds, no boundary evictions), else the
/// `resource` detail line with the raw counter deltas (kind,
/// size, count). Raw deltas only — no derived "created" count
/// (a Ready entry can also leave via `mark_missing`, which is
/// not an eviction, so `ready` delta + evictions would
/// underestimate creations). The actual GPU upload is NOT
/// observable from the cache (it happens in Bevy's render world
/// when the `Image` asset is extracted, ~1–2 frames after
/// `mark_ready`); the creation event here is the closest
/// observable.
fn texture_activity_detail(old: &CacheStats, now: &CacheStats) -> Option<String> {
    if now.ready == old.ready
        && now.bytes == old.bytes
        && now.evictions == old.evictions
        && now.evicted_bytes == old.evicted_bytes
        && now.jobs == old.jobs
        && now.re_decodes == old.re_decodes
        && now.hits == old.hits
        && now.misses == old.misses
    {
        return None;
    }
    Some(format!(
        "textures ready={:+} bytes={:+}B evicted={} evicted_bytes={}B jobs={:+} re_decodes={:+} hits={:+} misses={:+}",
        now.ready as i64 - old.ready as i64,
        now.bytes as i64 - old.bytes as i64,
        now.evictions - old.evictions,
        now.evicted_bytes - old.evicted_bytes,
        now.jobs as i64 - old.jobs as i64,
        now.re_decodes as i64 - old.re_decodes as i64,
        now.hits as i64 - old.hits as i64,
        now.misses as i64 - old.misses as i64,
    ))
}

/// Diagnostic texture-activity sampler (v0.4.31,
/// measurement-only): while a menu window is active, watches
/// the texture cache's cumulative counters and emits one `diag:`
/// `resource` event per change. The cache is quiet during a
/// menu window (all `mark_ready` / eviction calls live in the
/// scene-build path, which runs only in `AppState::Spawning`),
/// so the expected output is ZERO lines — a line here means a
/// delayed decode landed or an eviction fired while the menu
/// was open. The baseline is recorded silently on the first
/// active frame and reset whenever the window is inactive, so
/// inter-window scene-build activity never produces a spurious
/// delta. Registered from `InventoryPlugin` (the only plugin
/// this file's owner can register from — it is window-gated, so
/// it covers the pause window too; do NOT also register it from
/// `lib.rs` or it will run twice per frame).
/// CRITICAL LIMITATION: CPU completion of a render node only
/// establishes CPU-side recording/scheduling; it does NOT prove
/// the associated GPU work finished.
pub fn diag_texture_activity(
    cache: Option<Res<TextureCache>>,
    frame: Option<Res<FrameCount>>,
    mut prev: Local<Option<CacheStats>>,
) {
    if !crate::diag::is_window_active() {
        *prev = None;
        return;
    }
    let Some(cache) = cache else {
        *prev = None;
        return;
    };
    let now = cache.stats();
    let Some(old) = prev.as_ref() else {
        *prev = Some(now);
        return;
    };
    if let Some(detail) = texture_activity_detail(old, &now) {
        let frame_id = frame.map(|f| f.0).unwrap_or(0);
        crate::diag::event("none", frame_id, "resource", &detail);
    }
    *prev = Some(now);
}

pub fn log_cache_snapshot(
    mut timer: ResMut<CacheSnapshotTimer>,
    cache: Option<Res<TextureCache>>,
) {
    let now = Instant::now();
    if !timer.window_due(now) {
        return;
    }
    let index = timer.next_window(now);
    let Some(cache) = cache else {
        return;
    };
    crate::startup_log::log(&format!(
        "texture cache snapshot: window {}: {}",
        index,
        cache.stats().summary()
    ));
}

/// Restart the snapshot cadence on entering InGame (registered
/// on `OnEnter(AppState::InGame)` in `build_windowed_app`).
/// Without this the first window would already be due (loading
/// takes longer than 5 s) and the first snapshot would
/// duplicate the build-done line on the first InGame frame.
pub fn reset_cache_snapshot_timer(mut timer: ResMut<CacheSnapshotTimer>) {
    timer.reset(Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The 2026-11-19 flaky hang, pinned: every submitted job's
    /// result MUST reach the drain closure — a dropped result
    /// leaves its key `InFlight` forever and hangs the build.
    /// Bogus paths exercise the delivery path without needing
    /// real textures (the workers return `None` for a missing
    /// file, which is still a delivered result).
    #[test]
    fn drain_delivers_every_submitted_result() {
        let pool = TextureWorkers::new(std::path::Path::new(
            "/nonexistent/dovah-texdecode-test",
        ))
        .expect("pool spawns");
        let keys: Vec<TextureKey> = (0..5)
            .map(|i| TextureKey::Color {
                diffuse: format!("textures\\bogus\\missing-{i}.dds"),
                gradient: None,
                palette_color: false,
                palette_alpha: false,
            })
            .collect();
        for key in &keys {
            assert!(pool.submit(key.clone()));
        }
        let mut delivered: Vec<TextureKey> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while delivered.len() < keys.len() && Instant::now() < deadline {
            pool.drain(|result| {
                assert!(result.image.is_none(), "bogus path decodes to None");
                delivered.push(result.key);
            });
            if delivered.len() < keys.len() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        assert_eq!(delivered.len(), keys.len(), "every job delivered");
        for key in &keys {
            assert!(delivered.contains(key), "missing result for {key:?}");
        }
    }

    #[test]
    fn in_flight_keys_lists_only_in_flight() {
        let mut cache = TextureCache::default();
        let ready = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let in_flight = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        let missing = TextureKey::Normal {
            path: "c.dds".to_string(),
        };
        cache.mark_ready(ready, Handle::default(), 1024);
        cache.mark_in_flight(in_flight.clone());
        cache.mark_missing(missing);
        assert_eq!(cache.in_flight_keys(), vec![in_flight]);
    }

    /// Fix 1: `mark_ready` NEVER evicts mid-build — inserting
    /// past the budget just grows the cache; eviction happens
    /// only at `evict_at_boundary`, LRU-first down to budget.
    #[test]
    fn cache_evicts_lru_only_at_boundary() {
        let mut cache = TextureCache::new(1 << 30);
        let mib = 1024 * 1024;
        let a = TextureKey::Normal { path: "a.dds".to_string() };
        let b = TextureKey::Normal { path: "b.dds".to_string() };
        let c = TextureKey::Normal { path: "c.dds".to_string() };
        cache.mark_ready(a.clone(), Handle::default(), 600 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 600 * mib);
        cache.mark_ready(c.clone(), Handle::default(), 600 * mib);
        // 1.8 GiB > 1 GiB budget, mid-build: NOTHING evicted.
        assert_eq!(cache.stats().evictions, 0, "no mid-build eviction");
        assert_eq!(cache.stats().ready, 3);
        assert_eq!(cache.stats().bytes, 1800 * mib);
        // At the boundary: LRU-first down to budget — A, then B.
        cache.evict_at_boundary();
        assert!(cache.get(&a).is_none(), "A evicted first (LRU)");
        assert!(cache.get(&b).is_none(), "B evicted next");
        assert!(matches!(cache.get(&c), Some(TextureState::Ready(..))));
        let stats = cache.stats();
        assert_eq!(stats.ready, 1);
        assert_eq!(stats.bytes, 600 * mib);
        assert_eq!(stats.evictions, 2);
        assert_eq!(stats.evicted_bytes, 1200 * mib);
    }

    /// P1 B4: key-set eviction frees the old scene's textures
    /// (not in the destination's recorded set) while keeping
    /// the shared ones and never touching in-flight entries.
    #[test]
    fn key_set_eviction_frees_non_destination_textures() {
        let mib = 1024 * 1024;
        let mut cache = TextureCache::new(4096 * mib);
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let b = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        let c = TextureKey::Normal {
            path: "c.dds".to_string(),
        };
        let d = TextureKey::Normal {
            path: "d.dds".to_string(),
        };
        // Scene A (form 0x1000) binds a + b; the Finish snapshot
        // records exactly those two.
        cache.mark_ready(a.clone(), Handle::default(), 100 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 100 * mib);
        cache.snapshot_scene(0x1000);
        assert_eq!(cache.scene_set(0x1000).map(|s| s.len()), Some(2));
        assert!(cache.scene_set(0x2000).is_none(), "no set for an unvisited scene");
        // Destination B's recorded set is {b, c} (c decodes
        // during B's build — it is not in the cache yet).
        let mut set_b = std::collections::HashSet::new();
        set_b.insert(b.clone());
        set_b.insert(c.clone());
        cache.mark_in_flight(d.clone());
        let (evicted, freed) = cache.evict_not_in_set(&set_b);
        assert_eq!(evicted, 1, "only A-only a is evicted");
        assert_eq!(freed, 100 * mib);
        assert!(cache.get(&a).is_none(), "a evicted");
        assert!(
            matches!(cache.get(&b), Some(TextureState::Ready(..))),
            "b kept (in B's set)"
        );
        assert!(
            matches!(cache.get(&d), Some(TextureState::InFlight)),
            "in-flight d is never a victim"
        );
        // The recorded set for A survived the eviction.
        assert_eq!(cache.scene_set(0x1000).map(|s| s.len()), Some(2));
    }

    /// P1 revision: fire-frame eviction frees exactly the
    /// current scene's recorded set (Ready only), keeps
    /// entries outside the set, and never touches in-flight
    /// entries.
    #[test]
    fn fire_frame_eviction_frees_only_the_current_scene_set() {
        let mib = 1024 * 1024;
        let mut cache = TextureCache::new(4096 * mib);
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let b = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        let c = TextureKey::Normal {
            path: "c.dds".to_string(),
        };
        let d = TextureKey::Normal {
            path: "d.dds".to_string(),
        };
        // Scene A (form 0x1000) binds a + b; the Finish
        // snapshot records exactly those two.
        cache.mark_ready(a.clone(), Handle::default(), 100 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 100 * mib);
        cache.snapshot_scene(0x1000);
        assert_eq!(cache.scene_set(0x1000).map(|s| s.len()), Some(2));
        // c is Ready but NOT in A's set (a leftover from an
        // earlier scene that survived the second eviction —
        // the fire frame leaves it alone by design); d is in
        // flight. Both are marked AFTER the snapshot so they
        // are not recorded in A's set.
        cache.mark_ready(c.clone(), Handle::default(), 100 * mib);
        cache.mark_in_flight(d.clone());
        let set_a = cache.scene_set(0x1000).unwrap().clone();
        let (evicted, freed) = cache.evict_in_set(&set_a);
        assert_eq!(evicted, 2, "exactly A's two entries are evicted");
        assert_eq!(freed, 200 * mib);
        assert!(cache.get(&a).is_none(), "a evicted");
        assert!(cache.get(&b).is_none(), "b evicted");
        assert!(
            matches!(cache.get(&c), Some(TextureState::Ready(..))),
            "c kept (not in A's set)"
        );
        assert!(
            matches!(cache.get(&d), Some(TextureState::InFlight)),
            "in-flight d is never a victim"
        );
        // The recorded set for A survived the eviction.
        assert_eq!(cache.scene_set(0x1000).map(|s| s.len()), Some(2));
    }

    /// Fix 1 boundary case (extends the D4 verification):
    /// eviction at a scene boundary while a texture is
    /// referenced by a live handle (a material holding it, or
    /// a pending GPU upload) must not free the asset, must
    /// not lose the texture, and must not cause a re-decode
    /// loop. The asset-store half is proven here against a
    /// real `Assets<Image>`; the GPU-upload half rests on the
    /// same refcounting (Bevy's render-asset system holds its
    /// own handle until the upload completes) and is verified
    /// on the phone log, not here — no renderer exists in a
    /// unit test.
    #[test]
    fn boundary_eviction_keeps_referenced_assets_and_redecodes_once() {
        let mib = 1024 * 1024;
        let mut images = Assets::<Image>::default();
        let mut cache = TextureCache::new(1 << 30);

        let a = TextureKey::Normal { path: "a.dds".to_string() };
        let b = TextureKey::Normal { path: "b.dds".to_string() };
        let c = TextureKey::Normal { path: "c.dds".to_string() };
        // The material's handle for A — the live reference that
        // must keep A alive through boundary eviction.
        let a_material_handle = images.add(Image::default());
        let b_handle = images.add(Image::default());
        let c_handle = images.add(Image::default());

        cache.mark_ready(a.clone(), a_material_handle.clone(), 600 * mib);
        cache.mark_ready(b.clone(), b_handle.clone(), 600 * mib);
        // Mid-build: 1.2 GiB > 1 GiB, but NOTHING evicted.
        assert_eq!(cache.stats().evictions, 0);
        // At the boundary: A (LRU) is evicted while the
        // material still holds it.
        cache.evict_at_boundary();
        assert!(cache.get(&a).is_none(), "A evicted from the cache");
        assert_eq!(cache.stats().evictions, 1);
        // No use-after-free: the asset survives — the
        // material's handle keeps it in the store.
        assert!(
            images.get(&a_material_handle).is_some(),
            "eviction must not free a texture a live handle references"
        );

        // In-flight keys are never eviction victims: mark D
        // in-flight, then evict at the boundary again — B
        // (Ready, LRU) goes, D stays InFlight.
        let d = TextureKey::Normal { path: "d.dds".to_string() };
        cache.mark_in_flight(d.clone());
        cache.mark_ready(c.clone(), c_handle.clone(), 600 * mib);
        cache.evict_at_boundary();
        assert!(cache.get(&b).is_none(), "B evicted next");
        assert!(
            matches!(cache.get(&d), Some(TextureState::InFlight)),
            "an in-flight key is never an eviction victim"
        );

        // No decode storm: A is requested again (a cache miss),
        // goes InFlight, and its decode lands once. A second
        // in-flight mark on the same key is idempotent (one
        // entry, no eviction, no duplicate job — try_material
        // only submits on a miss, and InFlight reads as "wait",
        // not "submit").
        assert!(cache.get(&a).is_none(), "A is a miss after eviction");
        cache.mark_in_flight(a.clone());
        cache.mark_in_flight(a.clone());
        assert_eq!(cache.stats().evictions, 2, "no storm evictions");
        assert!(
            matches!(cache.get(&a), Some(TextureState::InFlight)),
            "re-requested key waits in flight, it does not re-submit"
        );
        // The decode lands: A is Ready again, exactly once.
        let a_redecoded = images.add(Image::default());
        cache.mark_ready(a.clone(), a_redecoded, 600 * mib);
        assert!(matches!(cache.get(&a), Some(TextureState::Ready(..))));
        // The re-insert did NOT evict mid-build (C still
        // Ready); the next boundary evicts C (LRU) — exactly
        // one eviction for the one re-decode, not a loop.
        assert!(matches!(cache.get(&c), Some(TextureState::Ready(..))));
        cache.evict_at_boundary();
        assert_eq!(cache.stats().evictions, 3);
        assert!(
            matches!(cache.get(&d), Some(TextureState::InFlight)),
            "D still in flight through the whole cycle"
        );
    }

    /// Fix 1: `get` refreshes LRU position — a touched entry
    /// survives over an untouched older one at the boundary.
    #[test]
    fn cache_touch_refreshes_lru() {
        let mut cache = TextureCache::new(1 << 30);
        let mib = 1024 * 1024;
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let b = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        let c = TextureKey::Normal {
            path: "c.dds".to_string(),
        };
        cache.mark_ready(a.clone(), Handle::default(), 400 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 400 * mib);
        // Touch A: it is now newer than B.
        assert!(cache.get(&a).is_some());
        cache.mark_ready(c.clone(), Handle::default(), 400 * mib);
        // 1.2 GiB > 1 GiB, but nothing evicted mid-build.
        assert_eq!(cache.stats().evictions, 0);
        cache.evict_at_boundary();
        // At the boundary: B (untouched, LRU) is evicted, A survives.
        assert!(matches!(
            cache.get(&a),
            Some(TextureState::Ready(..))
        ));
        assert!(cache.get(&b).is_none(), "B evicted, not A");
        assert!(matches!(
            cache.get(&c),
            Some(TextureState::Ready(..))
        ));
        assert_eq!(cache.stats().evictions, 1);
    }

    /// Fix 1: a single entry larger than the budget is kept at
    /// the boundary (the last Ready entry is never a victim) —
    /// the cache stays over budget rather than dropping a
    /// texture the next scene almost certainly needs.
    #[test]
    fn boundary_keeps_single_oversize_entry() {
        let mut cache = TextureCache::new(1 << 30);
        let big = TextureKey::Normal { path: "big.dds".to_string() };
        cache.mark_ready(big.clone(), Handle::default(), 2 * (1 << 30));
        cache.evict_at_boundary();
        assert!(matches!(cache.get(&big), Some(TextureState::Ready(..))));
        assert_eq!(cache.stats().evictions, 0);
        assert_eq!(cache.stats().bytes, 2 * (1 << 30));
    }

    /// D4: re-marking a Ready key replaces its byte accounting
    /// (a re-decode after eviction must not double-count).
    #[test]
    fn cache_mark_ready_replaces_byte_accounting() {
        let mut cache = TextureCache::default();
        let mib = 1024 * 1024;
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        cache.mark_ready(a.clone(), Handle::default(), 400 * mib);
        cache.mark_ready(a.clone(), Handle::default(), 500 * mib);
        assert_eq!(cache.stats().ready, 1);
        assert_eq!(cache.stats().bytes, 500 * mib);
        assert_eq!(cache.stats().evictions, 0);
    }

    /// Fix 1b: the budget is a constructor parameter — a small
    /// budget evicts at the boundary where the default would not.
    #[test]
    fn budget_is_configurable() {
        let mib = 1024 * 1024;
        let a = TextureKey::Normal { path: "a.dds".to_string() };
        let b = TextureKey::Normal { path: "b.dds".to_string() };
        let mut small = TextureCache::new(150 * mib);
        small.mark_ready(a.clone(), Handle::default(), 100 * mib);
        small.mark_ready(b.clone(), Handle::default(), 100 * mib);
        small.evict_at_boundary();
        assert_eq!(small.stats().ready, 1, "150 MiB budget evicts one");
        let mut big = TextureCache::new(4096 * mib);
        big.mark_ready(a.clone(), Handle::default(), 100 * mib);
        big.mark_ready(b.clone(), Handle::default(), 100 * mib);
        big.evict_at_boundary();
        assert_eq!(big.stats().ready, 2, "4 GiB budget evicts nothing");
        assert_eq!(big.stats().evictions, 0);
        // Default is the 4 GiB measurement default.
        let defaulted = TextureCache::default();
        assert_eq!(defaulted.budget_bytes(), 4096 * mib);
        // The baseline const pins the 1 GiB selectable baseline.
        let baselined = TextureCache::new(TEXTURE_CACHE_BUDGET_MB_BASELINE * 1024 * 1024);
        assert_eq!(baselined.budget_bytes(), 1024 * mib);
    }

    /// Fix 1: a boundary eviction with an empty cache (first
    /// scene) is a no-op, not a panic.
    #[test]
    fn boundary_eviction_on_empty_cache_is_noop() {
        let mut cache = TextureCache::default();
        cache.evict_at_boundary();
        assert_eq!(cache.stats().evictions, 0);
        assert_eq!(cache.stats().ready, 0);
    }

    /// P3 part 2: the second eviction pass evicts exactly the
    /// entries untouched since the build-start watermark — the
    /// old scene's textures, whose materials the replacement
    /// dropped — and keeps everything the new scene touched
    /// (a `get` hit or a decode landing during the build).
    /// The `<=` is load-bearing: the entry touched LAST in the
    /// old scene has `last_used == watermark` and must still
    /// be evicted, while a touch during the build always lands
    /// strictly above the watermark (the sequence increments
    /// before recording).
    #[test]
    fn second_eviction_pass_evicts_only_untouched_entries() {
        let mib = 1024 * 1024;
        let mut cache = TextureCache::new(1 << 30);
        let a = TextureKey::Normal { path: "a.dds".to_string() };
        let b = TextureKey::Normal { path: "b.dds".to_string() };
        let c = TextureKey::Normal { path: "c.dds".to_string() };
        // The old scene's textures: A, B, C all Ready.
        cache.mark_ready(a.clone(), Handle::default(), 100 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 100 * mib);
        cache.mark_ready(c.clone(), Handle::default(), 100 * mib);
        // Build start: capture the watermark.
        let watermark = cache.current_seq();
        // The new scene binds B (a hit) and decodes D — both
        // touched during this build; A and C untouched.
        assert!(matches!(cache.get(&b), Some(TextureState::Ready(..))));
        let d = TextureKey::Normal { path: "d.dds".to_string() };
        cache.mark_ready(d.clone(), Handle::default(), 100 * mib);
        // The Finish pass evicts exactly A and C.
        let (evicted, freed) = cache.evict_untouched_since(watermark);
        assert_eq!((evicted, freed), (2, 200 * mib));
        assert!(cache.get(&a).is_none(), "A untouched — evicted");
        assert!(cache.get(&c).is_none(), "C untouched — evicted");
        assert!(
            matches!(cache.get(&b), Some(TextureState::Ready(..))),
            "B touched this build — kept"
        );
        assert!(
            matches!(cache.get(&d), Some(TextureState::Ready(..))),
            "D decoded this build — kept"
        );
        let stats = cache.stats();
        assert_eq!(stats.ready, 2);
        assert_eq!(stats.bytes, 200 * mib);
        assert_eq!(stats.evictions, 2);
        assert_eq!(stats.evicted_bytes, 200 * mib);
    }

    /// P3 part 2: `InFlight` / `Missing` entries are never
    /// victims of the second pass (Ready-only, like the
    /// boundary pass) — a decode in flight at Finish keeps its
    /// result.
    #[test]
    fn second_eviction_pass_skips_in_flight_and_missing() {
        let mib = 1024 * 1024;
        let mut cache = TextureCache::new(1 << 30);
        let a = TextureKey::Normal { path: "a.dds".to_string() };
        let b = TextureKey::Normal { path: "b.dds".to_string() };
        let c = TextureKey::Normal { path: "c.dds".to_string() };
        cache.mark_ready(a.clone(), Handle::default(), 100 * mib);
        cache.mark_in_flight(b.clone());
        cache.mark_missing(c.clone());
        let watermark = cache.current_seq();
        let (evicted, freed) = cache.evict_untouched_since(watermark);
        assert_eq!((evicted, freed), (1, 100 * mib));
        assert!(cache.get(&a).is_none(), "A Ready + untouched — evicted");
        assert!(
            matches!(cache.get(&b), Some(TextureState::InFlight)),
            "B in flight — never a victim"
        );
        assert!(
            matches!(cache.get(&c), Some(TextureState::Missing)),
            "C missing — untouched"
        );
    }

    /// P3 part 2: a watermark of 0 evicts nothing. That is the
    /// `SpawnProgress` default (field never set — tests, or the
    /// cache absent at build start): every `last_used` is >= 1,
    /// so no entry satisfies `last_used <= 0`.
    #[test]
    fn second_eviction_pass_with_zero_watermark_evicts_nothing() {
        let mib = 1024 * 1024;
        let mut cache = TextureCache::new(1 << 30);
        let a = TextureKey::Normal { path: "a.dds".to_string() };
        cache.mark_ready(a.clone(), Handle::default(), 100 * mib);
        assert_eq!(cache.evict_untouched_since(0), (0, 0));
        assert!(
            matches!(cache.get(&a), Some(TextureState::Ready(..))),
            "zero watermark keeps everything"
        );
        assert_eq!(cache.stats().evictions, 0);
    }

    /// Fix 2: the two spellings of one file (game path vs
    /// build-machine path) canonicalize to the SAME key, and
    /// different files stay different keys.
    #[test]
    fn cache_keys_canonicalize_build_machine_paths() {
        let game = TextureKey::color("textures\\trees\\pine.dds", None, false, false);
        let build_machine = TextureKey::color(
            "skyrimhd\\build\\pc\\data\\textures\\trees\\pine.dds",
            None,
            false,
            false,
        );
        assert_eq!(game, build_machine, "same file, two spellings, one key");
        let other = TextureKey::color("textures\\trees\\birch.dds", None, false, false);
        assert_ne!(game, other, "different files stay different keys");
        let game_n = TextureKey::normal("textures\\trees\\pine_n.dds");
        let build_n = TextureKey::normal(
            "skyrimhd\\build\\pc\\data\\textures\\trees\\pine_n.dds",
        );
        assert_eq!(game_n, build_n);
        // The gradient is normalized too, and the palette flags
        // still distinguish keys.
        let grad_game = TextureKey::color(
            "textures\\fx\\fire.dds",
            Some("textures\\effects\\gradients\\grad.dds"),
            true,
            false,
        );
        let grad_build = TextureKey::color(
            "textures\\fx\\fire.dds",
            Some("skyrimhd\\build\\pc\\data\\textures\\effects\\gradients\\grad.dds"),
            true,
            false,
        );
        assert_eq!(grad_game, grad_build);
        let grad_noflag = TextureKey::color(
            "textures\\fx\\fire.dds",
            Some("textures\\effects\\gradients\\grad.dds"),
            false,
            false,
        );
        assert_ne!(grad_game, grad_noflag, "palette flags still distinguish");
    }

    /// Fix 6: distinct / jobs / re-decodes / hits / misses.
    #[test]
    fn counters_track_distinct_jobs_redecodes_hits_misses() {
        let mut cache = TextureCache::new(1 << 30);
        let mib = 1024 * 1024;
        let a = TextureKey::Normal { path: "a.dds".to_string() };
        let b = TextureKey::Normal { path: "b.dds".to_string() };
        // Two first-time submissions: 2 distinct, 2 jobs, 0 re-decodes.
        cache.mark_in_flight(a.clone());
        cache.mark_in_flight(b.clone());
        let stats = cache.stats();
        assert_eq!(stats.distinct, 2);
        assert_eq!(stats.jobs, 2);
        assert_eq!(stats.re_decodes, 0);
        assert_eq!(stats.misses, 2);
        assert_eq!(stats.hits, 0);
        cache.mark_ready(a.clone(), Handle::default(), 100 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 100 * mib);
        // Two hits (Ready on get), no new jobs.
        assert!(cache.get(&a).is_some());
        assert!(cache.get(&b).is_some());
        let stats = cache.stats();
        assert_eq!(stats.hits, 2);
        assert_eq!(stats.jobs, 2);
        // Re-decode, driven on a small-budget cache: A (LRU)
        // evicts at the boundary, then re-submits: 1 re-decode.
        let mut small = TextureCache::new(150 * mib);
        small.mark_in_flight(a.clone());
        small.mark_in_flight(b.clone());
        small.mark_ready(a.clone(), Handle::default(), 100 * mib);
        small.mark_ready(b.clone(), Handle::default(), 100 * mib);
        small.evict_at_boundary(); // A (LRU) evicted: 200 > 150 MiB
        assert!(small.get(&a).is_none());
        small.mark_in_flight(a.clone()); // the re-decode
        let stats = small.stats();
        assert_eq!(stats.distinct, 2, "A counted once");
        assert_eq!(stats.jobs, 3, "3 submissions");
        assert_eq!(stats.re_decodes, 1, "jobs - distinct");
    }

    /// The snapshot formatter: every counter, in the same
    /// order and wording as the build-done cache line in
    /// scene.rs (the phone-log gates read both the same way).
    #[test]
    fn cache_stats_summary_formats_all_counters() {
        let stats = CacheStats {
            ready: 188,
            bytes: 3726 * 1024 * 1024,
            evictions: 2,
            evicted_bytes: 150 * 1024 * 1024,
            distinct: 259,
            jobs: 260,
            re_decodes: 1,
            hits: 41,
            misses: 260,
        };
        assert_eq!(
            stats.summary(),
            "188 ready textures, 3726 MB decoded/uploaded, 2 evictions (150 evicted decoded-byte accounting MB), 259 distinct / 260 jobs / 1 re-decodes, 41 hits / 260 misses"
        );
    }

    /// The snapshot cadence: a window older than 5 s is due,
    /// `next_window` returns its index and starts a fresh
    /// (not-due) window, and `reset` restarts the cadence.
    #[test]
    fn cache_snapshot_timer_window_cadence() {
        let now = Instant::now();
        let mut timer = CacheSnapshotTimer {
            window_start: now - Duration::from_secs(6),
            window_index: 3,
        };
        assert!(timer.window_due(now), "6 s old window is due");
        assert_eq!(timer.next_window(now), 3, "index of the window just ended");
        assert!(!timer.window_due(now), "fresh window is not due");
        timer.reset(now - Duration::from_secs(6));
        assert!(timer.window_due(now), "reset restarts the cadence");
    }

    // ---- Persistent disk cache (rev2 §1.1, §2.1): T16 + T9 ----

    /// A fresh temp dir for one test (the save.rs/pause.rs
    /// pattern: pid + name under `std::env::temp_dir()`),
    /// cleaned first so a previous run's leftovers cannot
    /// leak into this test.
    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dovah-texdecode-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// Open a test cache with a generous fake volume (100 GB
    /// free of 200 GB total) so the free-space guard (§2.10)
    /// never trips in tests: the test dirs live on /tmp (a
    /// 512 MB tmpfs), whose real free space is below the
    /// guard's 2 GB floor.
    fn test_cache(
        dir: std::path::PathBuf,
        budget_bytes: u64,
    ) -> crate::diskcache::DiskCache {
        let cache = crate::diskcache::DiskCache::open(dir, budget_bytes);
        cache.set_free_space_override(100 * 1024 * 1024 * 1024, 200 * 1024 * 1024 * 1024);
        cache
    }

    /// Minimal uncompressed RGBA DDS (the convert.rs test
    /// builder, copied — test helpers are not shared across
    /// modules in this crate). NOTE: writes BGRA-order pixels
    /// (its masks put R at 0x00FF0000), so the input bytes are
    /// (B, G, R, A) — the decoder swaps back to RGBA.
    fn make_rgba_dds(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut dds: Vec<u8> = Vec::new();
        dds.extend_from_slice(b"DDS ");
        let mut header = vec![0u32; 31];
        header[0] = 124;
        header[1] = 0x1007;
        header[2] = height;
        header[3] = width;
        header[4] = width * 4;
        header[6] = 1;
        header[18] = 32;
        header[19] = 0x41;
        header[21] = 32;
        header[22] = 0x00FF0000;
        header[23] = 0x0000FF00;
        header[24] = 0x000000FF;
        header[25] = 0xFF000000;
        header[26] = 0x1000;
        for word in header {
            dds.extend_from_slice(&word.to_le_bytes());
        }
        dds.extend_from_slice(pixels);
        dds
    }

    /// A data dir holding one loose 4x4 solid-red RGBA DDS at
    /// `textures/landscape/dirt02.dds`, plus the DDS bytes and
    /// the `TextureKey` that decodes it.
    fn red_fixture(name: &str) -> (std::path::PathBuf, Vec<u8>, TextureKey) {
        let data_dir = test_dir(name);
        let dds = make_rgba_dds(4, 4, &vec![0u8, 0, 255, 255].repeat(16));
        let diffuse_path = data_dir.join("textures/landscape/dirt02.dds");
        std::fs::create_dir_all(diffuse_path.parent().expect("textures dir"))
            .expect("textures dir");
        std::fs::write(&diffuse_path, &dds).expect("fixture");
        let key = TextureKey::Color {
            diffuse: "textures/landscape/dirt02.dds".to_string(),
            gradient: None,
            palette_color: false,
            palette_alpha: false,
        };
        (data_dir, dds, key)
    }

    /// T16 (hit) `disk_cache_hit_returns_cached_bytes`: an
    /// entry pre-populated with bytes that DIFFER from a fresh
    /// decode (all 0xAB vs solid red) is returned by the seam
    /// — proving the hit path, not a re-decode.
    #[test]
    fn disk_cache_hit_returns_cached_bytes() {
        let (data_dir, dds, key) = red_fixture("t16-hit-data");
        let cache = test_cache(test_dir("t16-hit-cache"), 64 * 1024 * 1024);
        let key_bytes = crate::diskcache::texture_key_bytes(&key);
        let cached_payload = vec![0xABu8; 64];
        assert!(cache.write(&crate::diskcache::EntryWrite {
            entry_type: crate::diskcache::EntryType::Texture,
            key_hash: crate::diskcache::key_hash(&key_bytes),
            source_hash: crate::diskcache::hash64(&dds),
            gradient_hash: 0,
            texture_version: 0,
            width: 4,
            height: 4,
            levels: 1,
            format: crate::diskcache::PixelFormat::Srgb,
            payload: &cached_payload,
        }));
        let mut provider = AssetProvider::new(&data_dir);
        let image = decode_one_with_cache(&mut provider, &key, Some(&cache))
            .expect("hit returns an image");
        assert_eq!(image.data.as_ref().unwrap(), &cached_payload);
        assert_eq!(cache.stats().hits, 1);
    }

    /// T16 (miss) `disk_cache_miss_decodes_and_writes`: an
    /// empty cache returns the fresh decode (solid red), writes
    /// the entry, and the next decode hits it.
    #[test]
    fn disk_cache_miss_decodes_and_writes() {
        let (data_dir, _dds, key) = red_fixture("t16-miss-data");
        let cache = test_cache(test_dir("t16-miss-cache"), 64 * 1024 * 1024);
        let mut provider = AssetProvider::new(&data_dir);
        let image = decode_one_with_cache(&mut provider, &key, Some(&cache))
            .expect("miss decodes");
        assert_eq!(
            image.data.as_ref().unwrap(),
            &vec![255u8, 0, 0, 255].repeat(16)
        );
        assert_eq!(cache.stats().misses, 1);
        assert_eq!(cache.stats().writes, 1);
        let image = decode_one_with_cache(&mut provider, &key, Some(&cache))
            .expect("second decode hits");
        assert_eq!(
            image.data.as_ref().unwrap(),
            &vec![255u8, 0, 0, 255].repeat(16)
        );
        assert_eq!(cache.stats().hits, 1);
    }

    /// T9 (texdecode half)
    /// `disk_cache_write_failure_falls_back_to_decode`: the
    /// cache root is a regular file, so every write fails —
    /// the decode still returns the fresh image.
    #[test]
    fn disk_cache_write_failure_falls_back_to_decode() {
        let (data_dir, _dds, key) = red_fixture("t9-texdecode-data");
        let broken_dir = test_dir("t9-texdecode-broken");
        let file_path = broken_dir.join("not-a-dir");
        std::fs::write(&file_path, b"i am a file").expect("blocker file");
        let cache = test_cache(file_path, 64 * 1024 * 1024);
        let mut provider = AssetProvider::new(&data_dir);
        let image = decode_one_with_cache(&mut provider, &key, Some(&cache))
            .expect("decode succeeds despite broken cache");
        assert_eq!(
            image.data.as_ref().unwrap(),
            &vec![255u8, 0, 0, 255].repeat(16)
        );
        assert_eq!(cache.stats().write_failures, 1);
    }

    /// §3.3 timer mechanism: the static counters accumulate
    /// adds, and reset clears them. The assertions are
    /// noise-robust (other tests decode concurrently and only
    /// ADD microseconds): the adds use multi-second values, so
    /// a broken reset leaves millions behind, while genuine
    /// concurrent noise is microseconds. The attribution
    /// itself (warm run: BCn decode ≈ 0) is proven by the
    /// synthetic warm run, not here.
    #[test]
    fn decode_timers_accumulate_and_reset() {
        reset_decode_timers();
        add_extract_hash_us(5_000_000);
        add_cache_read_us(6_000_000);
        add_bcn_decode_us(7_000_000);
        let (extract, cache_read, bcn) = decode_timers_snapshot();
        assert!(extract >= 5_000_000, "extract accumulates");
        assert!(cache_read >= 6_000_000, "cache read accumulates");
        assert!(bcn >= 7_000_000, "BCn decode accumulates");
        reset_decode_timers();
        let (extract, cache_read, bcn) = decode_timers_snapshot();
        assert!(extract < 1_000_000, "reset clears extract ({extract})");
        assert!(
            cache_read < 1_000_000,
            "reset clears cache read ({cache_read})"
        );
        assert!(bcn < 1_000_000, "reset clears BCn decode ({bcn})");
    }

    /// Step 0 M-2: latency histogram bucket boundaries.
    #[test]
    fn latency_bucket_index_boundaries() {
        assert_eq!(latency_bucket_index(0.0), 0);
        assert_eq!(latency_bucket_index(9.99), 0);
        assert_eq!(latency_bucket_index(10.0), 1);
        assert_eq!(latency_bucket_index(49.99), 1);
        assert_eq!(latency_bucket_index(50.0), 2);
        assert_eq!(latency_bucket_index(100.0), 3);
        assert_eq!(latency_bucket_index(250.0), 4);
        assert_eq!(latency_bucket_index(500.0), 5);
        assert_eq!(latency_bucket_index(1000.0), 6);
        assert_eq!(latency_bucket_index(60_000.0), 6);
    }

    /// Step 0 M-2: the counters track submit → drain end to end
    /// (bogus paths, like `drain_delivers_every_submitted_result`
    /// — the workers return `None`, which still exercises the
    /// counters). After all results drain: submitted == drained,
    /// in-flight == 0, the result channel is empty, and the
    /// histogram holds every job. The `m2:` line reports the
    /// B1 fields as unavailable (§96 clarification 1).
    #[test]
    fn m2_counters_track_submit_and_drain() {
        let pool = TextureWorkers::new(std::path::Path::new(
            "/nonexistent/dovah-texdecode-test",
        ))
        .expect("pool spawns");
        let keys: Vec<TextureKey> = (0..3)
            .map(|i| TextureKey::Color {
                diffuse: format!("textures\\\\bogus\\\\m2-{i}.dds"),
                gradient: None,
                palette_color: false,
                palette_alpha: false,
            })
            .collect();
        for key in &keys {
            assert!(pool.submit(key.clone()));
        }
        let mut delivered = 0usize;
        let deadline = Instant::now() + Duration::from_secs(10);
        while delivered < keys.len() && Instant::now() < deadline {
            pool.drain(|_| delivered += 1);
            if delivered < keys.len() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        assert_eq!(delivered, keys.len(), "every job delivered");
        let (submitted, drained, queued, queued_bytes, buckets) = pool.m2_snapshot();
        assert_eq!(submitted, 3, "3 submits counted");
        assert_eq!(drained, 3, "3 drains counted");
        assert_eq!(queued, 0, "result channel empty after the drain");
        assert_eq!(queued_bytes, 0, "bogus paths decode to 0 bytes");
        assert_eq!(
            buckets.iter().sum::<u64>(),
            3,
            "histogram holds every job: {buckets:?}"
        );
        let line = pool.m2_line();
        assert!(line.contains("in_flight=0"), "line: {line}");
        assert!(line.contains("submitted=3"), "line: {line}");
        assert!(line.contains("drained=3"), "line: {line}");
        assert!(
            line.contains("reservation=unavailable (B1 not implemented)"),
            "line: {line}"
        );
        assert!(
            line.contains("fallback=unavailable (B1 not implemented)"),
            "line: {line}"
        );
    }

    /// Step 0 M-4: the retained line reports Ready entries +
    /// live bytes + the recorded per-scene sets.
    #[test]
    fn m4_line_reports_ready_and_scene_sets() {
        let mut cache = TextureCache::default();
        let mib = 1024 * 1024;
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let b = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        cache.mark_ready(a, Handle::default(), mib);
        cache.mark_ready(b, Handle::default(), 2 * mib);
        cache.snapshot_scene(0x1234);
        let line = cache.m4_line("Objects");
        assert!(line.contains("m4: phase=Objects"), "line: {line}");
        assert!(line.contains("ready=2"), "line: {line}");
        assert!(line.contains("bytes=3MB"), "line: {line}");
        assert!(line.contains("build_touched=0"), "line: {line}");
        assert!(line.contains("0x00001234=2/2/3MB"), "line: {line}");
    }

    /// Step 0 M-7a: `scene_set_bytes` counts the recorded keys
    /// but only Ready bytes — a key evicted (or missing) since
    /// the set was recorded contributes 0 bytes.
    #[test]
    fn scene_set_bytes_counts_ready_only() {
        let mut cache = TextureCache::default();
        let mib = 1024 * 1024;
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let b = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        cache.mark_ready(a, Handle::default(), mib);
        cache.mark_ready(b.clone(), Handle::default(), 2 * mib);
        cache.snapshot_scene(0x1);
        cache.mark_missing(b);
        assert_eq!(cache.scene_set_bytes(0x1), (2, mib));
        assert_eq!(cache.scene_set_bytes(0x9999), (0, 0));
    }

    fn diag_stats(
        ready: usize,
        bytes: u64,
        evictions: u64,
        evicted_bytes: u64,
        jobs: u64,
        re_decodes: u64,
        hits: u64,
        misses: u64,
    ) -> CacheStats {
        CacheStats {
            ready,
            bytes,
            evictions,
            evicted_bytes,
            distinct: 0,
            jobs,
            re_decodes,
            hits,
            misses,
        }
    }

    /// The texture-activity delta (v0.4.31): quiet when nothing
    /// changed, a `resource` detail line otherwise, with signed
    /// deltas.
    #[test]
    fn texture_activity_detail_quiet_and_deltas() {
        let base = diag_stats(221, 2338 * 1024 * 1024, 1483, 10_000, 1704, 1205, 53061, 1704);
        assert_eq!(texture_activity_detail(&base, &base), None);
        // Two creations: ready +2, bytes +3 MiB, jobs +2.
        let created = diag_stats(
            223,
            2341 * 1024 * 1024,
            1483,
            10_000,
            1706,
            1205,
            53061,
            1706,
        );
        let line = texture_activity_detail(&base, &created).expect("a change");
        assert!(line.contains("ready=+2"), "line: {line}");
        assert!(line.contains("bytes=+3145728B"), "line: {line}");
        assert!(line.contains("jobs=+2"), "line: {line}");
        // One eviction: ready -1, bytes -1 MiB, evicted +1.
        let evicted = diag_stats(
            220,
            2337 * 1024 * 1024,
            1484,
            10_000 + 1024 * 1024,
            1704,
            1205,
            53061,
            1704,
        );
        let line = texture_activity_detail(&base, &evicted).expect("a change");
        assert!(line.contains("ready=-1"), "line: {line}");
        assert!(line.contains("evicted=1"), "line: {line}");
        assert!(line.contains("evicted_bytes=1048576B"), "line: {line}");
    }

    /// The texture-activity system runs without panicking and
    /// stays silent while the window is inactive (v0.4.31).
    /// Minimal app: only the sampler system + a cache resource.
    /// (Emission is not observable through the scope-doc diag
    /// interface — the pure `texture_activity_detail` test above
    /// carries the delta coverage.)
    #[test]
    fn diag_texture_activity_smoke() {
        use bevy::app::Update;
        // Serialize with the other flag-touching tests (the
        // diag flag is process-global).
        let _diag_guard = crate::inventory::DIAG_FLAG_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        crate::diag::set_window_active(false);
        let mut app = App::new();
        app.insert_resource(TextureCache::new(4096u64 * 1024 * 1024))
            .add_systems(Update, diag_texture_activity);
        app.update();
        crate::diag::set_window_active(true);
        app.update(); // Baseline recorded silently.
        app.update(); // Quiet: no change, no event.
        let mib = 1024 * 1024;
        app.world_mut()
            .resource_mut::<TextureCache>()
            .mark_ready(
                TextureKey::Normal {
                    path: "smoke.dds".to_string(),
                },
                Handle::default(),
                mib,
            );
        app.update(); // Change: one `resource` event emitted.
        crate::diag::set_window_active(false);
        app.update(); // Inactive: baseline reset, no event.
    }
}
