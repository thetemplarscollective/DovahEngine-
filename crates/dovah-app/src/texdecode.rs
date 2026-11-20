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
//!   is decoded at most once per run: the first request submits
//!   the job and marks it `InFlight`; later requests while it
//!   is in flight wait (no duplicate job); a failed read/decode
//!   marks it `Missing` permanently (the material proceeds
//!   without that texture, exactly as the synchronous path did).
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

use bevy::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use crate::assets::AssetProvider;
use crate::convert;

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

/// One decode job: read + decode one texture. The key IS the job
/// (it names the files to read and the decode to run).
pub struct DecodeJob {
    pub key: TextureKey,
}

/// A finished job: the decoded Bevy image, or `None` when the
/// file was missing or undecodable (the material proceeds
/// without that texture — the same outcome as the synchronous
/// path's missing-texture branch).
pub struct DecodeResult {
    pub key: TextureKey,
    pub image: Option<Image>,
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
        let mut spawned = 0;
        for i in 0..workers {
            let job_rx = Arc::clone(&job_rx);
            let result_tx = result_tx.clone();
            let dir = data_dir.to_path_buf();
            let built = std::thread::Builder::new()
                .name(format!("texdecode-{i}"))
                .spawn(move || worker_loop(dir, job_rx, result_tx));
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
        })
    }

    /// Submit a job. Returns `false` when all workers are gone
    /// (the caller treats the texture as missing — the material
    /// proceeds without it rather than stalling).
    pub fn submit(&self, key: TextureKey) -> bool {
        self.job_tx.send(DecodeJob { key }).is_ok()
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
            apply(result);
        }
    }
}

/// Decode one texture (the worker's per-job work, extracted so
/// the worker loop can `catch_unwind` around it). Mirrors
/// `real_material`'s branches exactly (same functions, same
/// fallbacks): a gradient that fails to read falls back to the
/// plain source; a missing or undecodable file yields `None`.
fn decode_one(provider: &mut AssetProvider, key: &TextureKey) -> Option<Image> {
    match key {
        TextureKey::Color {
            diffuse,
            gradient,
            palette_color,
            palette_alpha,
        } => {
            provider.read_file(diffuse).and_then(|bytes| {
                match gradient {
                    Some(grad_path) => match provider.read_file(grad_path) {
                        Some(grad_bytes) => {
                            convert::dds_palette_remap_to_bevy_image(
                                &bytes,
                                &grad_bytes,
                                *palette_color,
                                *palette_alpha,
                            )
                        }
                        None => convert::dds_to_bevy_image(&bytes),
                    },
                    None => convert::dds_to_bevy_image(&bytes),
                }
            })
        }
        TextureKey::Normal { path } => provider
            .read_file(path)
            .and_then(|bytes| convert::dds_normal_to_bevy_image(&bytes)),
    }
}

/// One worker thread: open its own provider, then read + decode
/// jobs until the job channel closes. A panicking decode is
/// caught (see below) — a dead worker must not lose its job.
fn worker_loop(
    data_dir: PathBuf,
    job_rx: Arc<Mutex<mpsc::Receiver<DecodeJob>>>,
    result_tx: mpsc::Sender<DecodeResult>,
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
        if result_tx
            .send(DecodeResult {
                key: job.key,
                image,
            })
            .is_err()
        {
            break; // main thread gone.
        }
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
/// 85.3 MB 4096^2 keys alone are half the old budget. (The
/// mid-build eviction itself is removed by Fix 1, next commit;
/// until then the runtime budget behaves exactly like the old
/// const.) The budget bounds growth ACROSS transitions — it does
/// not shrink a single scene's peak (live materials hold their
/// textures regardless of the cache). 4 GiB is NOT approved as
/// permanent (Dylan 03:27 EST) — the phone log decides
/// between the measurement default and the baseline.
pub const TEXTURE_CACHE_BUDGET_MB_DEFAULT: u64 = 4096;
pub const TEXTURE_CACHE_BUDGET_MB_BASELINE: u64 = 1024;

/// Cache telemetry for the phone log (D4).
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
}

/// The persistent texture cache: texture path -> decoded image
/// handle. A Bevy Resource, NOT per-scene: it lives across the
/// inn -> exterior transition, so shared textures (WoodPost02,
/// StoneFloor01, ...) decode once per RUN, not once per scene.
/// Bounded by the runtime budget (see [`TextureCache::new`]),
/// LRU eviction (a monotonic sequence counter; touched on `get`
/// and `mark_ready`). Eviction drops the cache's handle only —
/// Bevy's handle refcounting keeps any asset a live material
/// holds, so eviction can never free a texture in use.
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
    /// Fix 1b; `Default` is the 1 GiB baseline here — the 4 GiB
    /// measurement default lands with Fix 1, when the budget
    /// stops binding mid-build).
    budget_bytes: u64,
}

impl Default for TextureCache {
    fn default() -> Self {
        Self::new(TEXTURE_CACHE_BUDGET_MB_BASELINE * 1024 * 1024)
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
        }
    }

    /// The configured eviction budget in bytes (for the
    /// startup log line).
    pub fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    /// Look up a texture's state (`None` = never requested).
    /// Touches Ready entries (refreshes their LRU position).
    pub fn get(&mut self, key: &TextureKey) -> Option<&TextureState> {
        if matches!(self.map.get(key), Some(TextureState::Ready(..))) {
            self.seq += 1;
            self.last_used.insert(key.clone(), self.seq);
        }
        self.map.get(key)
    }

    /// Mark a texture in flight (after submitting its job).
    pub fn mark_in_flight(&mut self, key: TextureKey) {
        self.remove_ready_accounting(&key);
        self.map.insert(key, TextureState::InFlight);
    }

    /// Mark a texture ready with its image handle and decoded
    /// byte length. Evicts LRU Ready entries while over budget
    /// (never the entry just inserted — it was just decoded and
    /// is about to be used; if it is the only Ready entry, the
    /// cache temporarily runs over budget).
    pub fn mark_ready(&mut self, key: TextureKey, handle: Handle<Image>, bytes: u64) {
        self.remove_ready_accounting(&key);
        self.bytes += bytes;
        self.seq += 1;
        self.last_used.insert(key.clone(), self.seq);
        self.map
            .insert(key.clone(), TextureState::Ready(handle, bytes));
        self.evict_until_under_budget(&key);
    }

    /// Mark a texture missing (no retry — the material proceeds
    /// without it, as the synchronous path did).
    pub fn mark_missing(&mut self, key: TextureKey) {
        self.remove_ready_accounting(&key);
        self.map.insert(key, TextureState::Missing);
    }

    /// Telemetry for the phone log (D4).
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            ready: self
                .map
                .values()
                .filter(|s| matches!(s, TextureState::Ready(..)))
                .count(),
            bytes: self.bytes,
            evictions: self.evictions,
            evicted_bytes: self.evicted_bytes,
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
        }
    }

    /// Evict LRU Ready entries until under budget (or none are
    /// evictable — `keep` is never a victim). Only Ready entries
    /// hold bytes, so InFlight/Missing entries are untouched.
    fn evict_until_under_budget(&mut self, keep: &TextureKey) {
        while self.bytes > self.budget_bytes {
            let victim = self
                .map
                .iter()
                .filter(|(k, s)| *k != keep && matches!(s, TextureState::Ready(..)))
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
        }
    }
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

    /// D4: inserting past the 1 GiB budget evicts the LRU Ready
    /// entry (byte counts are just numbers here — no real
    /// images are allocated).
    #[test]
    fn cache_evicts_lru_when_over_budget() {
        let mut cache = TextureCache::default();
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
        cache.mark_ready(a.clone(), Handle::default(), 600 * mib);
        cache.mark_ready(b.clone(), Handle::default(), 600 * mib);
        // 1.2 GiB > 1 GiB: A (the LRU entry) is evicted on B's
        // insert; C's insert then evicts B.
        cache.mark_ready(c.clone(), Handle::default(), 600 * mib);
        assert!(cache.get(&a).is_none(), "A evicted first");
        assert!(cache.get(&b).is_none(), "B evicted next");
        assert!(matches!(
            cache.get(&c),
            Some(TextureState::Ready(..))
        ));
        let stats = cache.stats();
        assert_eq!(stats.ready, 1);
        assert_eq!(stats.bytes, 600 * mib);
        assert_eq!(stats.evictions, 2);
        assert_eq!(stats.evicted_bytes, 1200 * mib);
    }

    /// D4 verification (Dylan's acceptance bar): eviction while
    /// a texture is referenced by a live handle (a material
    /// holding it, or a pending GPU upload) must not free the
    /// asset, must not lose the texture, and must not cause a
    /// re-decode loop. The asset-store half is proven here
    /// against a real `Assets<Image>`: the cache's handle is
    /// one strong handle among several, and dropping it leaves
    /// the asset alive while the material's handle exists. The
    /// GPU-upload half rests on the same refcounting (Bevy's
    /// render-asset system holds its own handle until the
    /// upload completes) and is verified on the phone log, not
    /// here — no renderer exists in a unit test.
    #[test]
    fn eviction_under_load_keeps_referenced_assets_and_redecodes_once() {
        let mib = 1024 * 1024;
        let mut images = Assets::<Image>::default();
        let mut cache = TextureCache::default();

        // Three textures, each "600 MiB" (byte counts are just
        // numbers — no real images are allocated at that size).
        let a = TextureKey::Normal {
            path: "a.dds".to_string(),
        };
        let b = TextureKey::Normal {
            path: "b.dds".to_string(),
        };
        let c = TextureKey::Normal {
            path: "c.dds".to_string(),
        };
        // The material's handle for A — the live reference that
        // must keep A alive through eviction.
        let a_material_handle = images.add(Image::default());
        let b_handle = images.add(Image::default());
        let c_handle = images.add(Image::default());

        cache.mark_ready(a.clone(), a_material_handle.clone(), 600 * mib);
        // B's insert pushes the cache to 1.2 GiB > 1 GiB: A
        // (LRU) is evicted while the material still holds it.
        cache.mark_ready(b.clone(), b_handle.clone(), 600 * mib);
        assert!(cache.get(&a).is_none(), "A evicted from the cache");
        assert_eq!(cache.stats().evictions, 1);
        // No use-after-free: the asset survives — the
        // material's handle keeps it in the store.
        assert!(
            images.get(&a_material_handle).is_some(),
            "eviction must not free a texture a live handle references"
        );

        // In-flight keys are never eviction victims: mark D
        // in-flight, then push the cache over budget again — B
        // (Ready, LRU) goes, D stays InFlight.
        let d = TextureKey::Normal {
            path: "d.dds".to_string(),
        };
        cache.mark_in_flight(d.clone());
        cache.mark_ready(c.clone(), c_handle.clone(), 600 * mib);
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
        assert!(matches!(
            cache.get(&a),
            Some(TextureState::Ready(..))
        ));
        // The re-insert pushed the cache over budget again, so
        // C (LRU Ready) was evicted — exactly one eviction for
        // the one re-decode, not a loop.
        assert_eq!(cache.stats().evictions, 3);
        assert!(
            matches!(cache.get(&d), Some(TextureState::InFlight)),
            "D still in flight through the whole cycle"
        );
    }

    /// D4: `get` refreshes LRU position — a touched entry
    /// survives over an untouched older one.
    #[test]
    fn cache_touch_refreshes_lru() {
        let mut cache = TextureCache::default();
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
        // 1.2 GiB > 1 GiB: B (untouched, LRU) is evicted, A survives.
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

    /// D4: a single entry larger than the budget is kept (the
    /// just-inserted entry is never the eviction victim) —
    /// the cache temporarily runs over budget rather than
    /// dropping a texture that is about to be used.
    #[test]
    fn cache_keeps_single_oversize_entry() {
        let mut cache = TextureCache::default();
        let big = TextureKey::Normal {
            path: "big.dds".to_string(),
        };
        cache.mark_ready(big.clone(), Handle::default(), 2 * (1 << 30));
        assert!(matches!(
            cache.get(&big),
            Some(TextureState::Ready(..))
        ));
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
}
