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
//!   texture path — [`TextureKey::Color`] is (diffuse, gradient),
//!   [`TextureKey::Normal`] is the path alone. It lives as a
//!   Bevy Resource, NOT in per-scene `SpawnProgress`: the
//!   exterior build reuses the inn's decoded textures instead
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
/// Color textures are keyed by (diffuse, gradient): the
/// gradient-multiplied image differs from the plain one, so they
/// are different textures. Normals are keyed by path alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TextureKey {
    Color {
        diffuse: String,
        gradient: Option<String>,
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
        TextureKey::Color { diffuse, gradient } => {
            provider.read_file(diffuse).and_then(|bytes| {
                match gradient {
                    Some(grad_path) => match provider.read_file(grad_path) {
                        Some(grad_bytes) => {
                            convert::dds_multiply_to_bevy_image(&bytes, &grad_bytes)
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
    /// Decoded; the handle is in `Assets<Image>`.
    Ready(Handle<Image>),
    /// A decode job is in flight (do not submit another).
    InFlight,
    /// Missing or undecodable — do not retry; the material
    /// proceeds without this texture.
    Missing,
}

/// The persistent texture cache: texture path -> decoded image
/// handle. A Bevy Resource, NOT per-scene: it lives across the
/// inn -> exterior transition, so shared textures (WoodPost02,
/// StoneFloor01, ...) decode once per RUN, not once per scene.
#[derive(Resource, Default)]
pub struct TextureCache {
    map: HashMap<TextureKey, TextureState>,
}

impl TextureCache {
    /// Look up a texture's state (`None` = never requested).
    pub fn get(&self, key: &TextureKey) -> Option<&TextureState> {
        self.map.get(key)
    }

    /// Mark a texture in flight (after submitting its job).
    pub fn mark_in_flight(&mut self, key: TextureKey) {
        self.map.insert(key, TextureState::InFlight);
    }

    /// Mark a texture ready with its image handle.
    pub fn mark_ready(&mut self, key: TextureKey, handle: Handle<Image>) {
        self.map.insert(key, TextureState::Ready(handle));
    }

    /// Mark a texture missing (no retry — the material proceeds
    /// without it, as the synchronous path did).
    pub fn mark_missing(&mut self, key: TextureKey) {
        self.map.insert(key, TextureState::Missing);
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
        cache.mark_ready(ready, Handle::default());
        cache.mark_in_flight(in_flight.clone());
        cache.mark_missing(missing);
        assert_eq!(cache.in_flight_keys(), vec![in_flight]);
    }
}
