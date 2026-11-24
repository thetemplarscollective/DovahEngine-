//! VTXT terrain texture baking (M11 item 5).
//!
//! The ground's color comes from VTXT layers, not VCLR (which is
//! only a near-white tint). Each LAND cell carries a BTXT base
//! texture plus per-quadrant VTXT layers with per-vertex opacity.
//! This module bakes one cell's layers into a single sRGB texture
//! that the terrain mesh samples through its UVs (0..1 across the
//! cell), so the standard material pipeline renders dirt, grass,
//! rock and snow with no custom shader. The VCLR vertex colors
//! still multiply on top, exactly as the real game tints its
//! terrain textures.
//!
//! Bake model, per output pixel:
//! - cell vertex coords (vx, vy) in 0..32 from the pixel position
//!   (pixel row 0 = the south edge, matching UV v = y / 32);
//! - the owning quadrant from the quad (quadrants are 16x16 quads
//!   and never straddle a quad border);
//! - base color = the BTXT texture, tiled;
//! - for each layer of that quadrant in ascending order, blend
//!   toward the layer's (tiled) texture by the layer's opacity,
//!   bilinearly sampled from its 17x17 grid.
//!
//! Tiling scale is the one open parameter: one texture tile per
//! 4 quads (512 Skyrim units = 7.3 m), 8 tiles per cell. Tune by
//! eye against the real game's ground density.

use crate::assets::AssetProvider;
use crate::diskcache;
use crate::land::{LandData, QUADRANT_SIZE};
use bevy::image::Image;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Baked terrain texture size (pixels per side). 9 cells x 4 MB.
pub const BAKE_SIZE: usize = 1024;

/// Texture tiling: one texture tile per N quads (vertex units).
/// Church F4.1 (CONFIRMED): Skyrim tiles 24x per cell
/// (`fLandTextureTilingMult=3.0`, 12 repeats per quadrant —
/// `docs/mudcrab-reference.md` §19), so one quad (1/32 of a
/// cell edge) carries 32/24 = 1.333 tiles. The old 4.0 baked
/// 8 tiles per cell — 3x too coarse, the ground's stretched
/// look. 32/24 quads = 170.7 Skyrim units = 2.4 m per tile.
pub const TILE_QUADS: f32 = 32.0 / 24.0;

/// A decoded terrain texture (RGBA8, row-major), ready to sample.
pub struct DecodedTexture {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl DecodedTexture {
    /// Sample with wrapping (tiling) + bilinear filtering. `u` and
    /// `v` are in tile units and may exceed 1.0. Returns linear
    /// sRGB bytes as f32 (0.0-1.0) — the bake works in sRGB and
    /// the output image is marked sRGB, so no conversion here.
    pub fn sample(&self, u: f32, v: f32) -> [f32; 3] {
        let w = self.width as f32;
        let h = self.height as f32;
        // Texel-space coords, pixel centres at (i + 0.5).
        let fx = u.rem_euclid(1.0) * w - 0.5;
        let fy = v.rem_euclid(1.0) * h - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let w_i = self.width as i32;
        let h_i = self.height as i32;
        let px = |x: i32, y: i32| -> [f32; 3] {
            let xi = x.rem_euclid(w_i) as usize;
            let yi = y.rem_euclid(h_i) as usize;
            let i = (yi * self.width + xi) * 4;
            [
                self.data[i] as f32 / 255.0,
                self.data[i + 1] as f32 / 255.0,
                self.data[i + 2] as f32 / 255.0,
            ]
        };
        let c00 = px(x0, y0);
        let c10 = px(x0 + 1, y0);
        let c01 = px(x0, y0 + 1);
        let c11 = px(x0 + 1, y0 + 1);
        [
            bilerp(c00[0], c10[0], c01[0], c11[0], tx, ty),
            bilerp(c00[1], c10[1], c01[1], c11[1], tx, ty),
            bilerp(c00[2], c10[2], c01[2], c11[2], tx, ty),
        ]
    }
}

fn bilerp(c00: f32, c10: f32, c01: f32, c11: f32, tx: f32, ty: f32) -> f32 {
    c00 * (1.0 - tx) * (1.0 - ty) + c10 * tx * (1.0 - ty) + c01 * (1.0 - tx) * ty + c11 * tx * ty
}

/// Bilinear sample of a quadrant's 17x17 opacity grid at local
/// vertex coords (0..16, bottom-left origin).
fn sample_opacity(opacity: &[f32; QUADRANT_SIZE * QUADRANT_SIZE], lx: f32, ly: f32) -> f32 {
    let gx = lx.clamp(0.0, 16.0);
    let gy = ly.clamp(0.0, 16.0);
    let x0 = (gx.floor() as usize).min(15);
    let y0 = (gy.floor() as usize).min(15);
    let tx = gx - x0 as f32;
    let ty = gy - y0 as f32;
    bilerp(
        opacity[y0 * QUADRANT_SIZE + x0],
        opacity[y0 * QUADRANT_SIZE + x0 + 1],
        opacity[(y0 + 1) * QUADRANT_SIZE + x0],
        opacity[(y0 + 1) * QUADRANT_SIZE + x0 + 1],
        tx,
        ty,
    )
}

/// One quadrant's resolved VTXT layers, in blend order:
/// (layer index, texture, opacity grid).
type QuadrantLayers = Vec<(
    u16,
    Arc<DecodedTexture>,
    [f32; QUADRANT_SIZE * QUADRANT_SIZE],
)>;
/// caller-owned cache (the 9 Riverwood cells share ~9 textures).
/// A failed load/decodes caches as `None` so it is not retried.
/// `Arc`, not `Rc`: the cache lives in the `SpawnProgress`
/// resource (the chunked build), and Bevy resources must be
/// `Send + Sync`.
///
/// Changing this function's output (the resolved texture, the
/// fallback chain, or the decode call) requires bumping
/// `diskcache::BAKE_CACHE_FORMAT_VERSION` (rev2 §2.11.5).
fn texture_for(
    path: &str,
    assets: &mut AssetProvider,
    cache: &mut HashMap<String, Option<Arc<DecodedTexture>>>,
    misses: &mut Vec<String>,
) -> Option<Arc<DecodedTexture>> {
    if let Some(hit) = cache.get(path) {
        return hit.clone();
    }
    let decoded = assets.read_file(path).and_then(|bytes| {
        dovah_dds::DdsImage::from_bytes(&bytes)
            .ok()
            .and_then(|dds| dds.decode(0).ok())
            .map(|img| {
                Arc::new(DecodedTexture {
                    width: img.width as usize,
                    height: img.height as usize,
                    data: img.data,
                })
            })
    });
    if decoded.is_none() {
        crate::startup_log::log(&format!("VTXT bake: texture not decoded: {path}"));
        // P3: route the miss through the same missing-texture
        // record as object materials (the caller drains this
        // into SceneSummary). A cached None is not re-pushed
        // — this arm runs only on the first failed decode.
        misses.push(path.to_string());
    }
    cache.insert(path.to_string(), decoded.clone());
    decoded
}

/// The bake load/blend split (§3.3, quantity 4, package 6):
/// microseconds spent resolving textures (load) vs running the
/// per-pixel blend (blend). Load runs from function entry to
/// the blend decision (it includes the cache-lookup inputs on
/// a cache build); blend runs from the blend start to the
/// return (it includes the best-effort cache write on a miss).
/// Load + blend == the whole `bake_terrain_texture` call — the
/// §3.3 consistency check against the dressing-line total. On
/// a cache hit the blend is skipped, so blend == 0 — the
/// warm-run attribution rule in code.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BakeTiming {
    pub load_us: u64,
    pub blend_us: u64,
    /// Step 0 M-6: decoded bytes of terrain textures resolved
    /// FRESH during this bake's load phase (cache-growth delta —
    /// textures already in the caller-owned cache cost 0). The
    /// per-bake allocation count for the terrain-bake site.
    pub new_source_bytes: u64,
}

/// Step 0 M-6: total decoded bytes held in the bake's texture
/// cache (each entry decoded once per build — the cache starts
/// empty per build, so the entry count is the allocation count).
fn cache_bytes(cache: &HashMap<String, Option<Arc<DecodedTexture>>>) -> u64 {
    cache
        .values()
        .filter_map(|t| t.as_ref().map(|d| d.data.len() as u64))
        .sum()
}

/// Step 0 M-6: the load-phase timing for the early-return paths
/// (no blend ran — no base, base failed, or a disk-cache hit).
/// `before` is the cache's decoded-byte total at bake entry; the
/// delta is the fresh source bytes this bake decoded.
fn load_timing(
    start: Instant,
    cache: &HashMap<String, Option<Arc<DecodedTexture>>>,
    before: u64,
) -> BakeTiming {
    BakeTiming {
        load_us: start.elapsed().as_micros() as u64,
        blend_us: 0,
        new_source_bytes: cache_bytes(cache).saturating_sub(before),
    }
}

/// Bake one cell's terrain texture. Returns `None` when the cell
/// has no resolvable base texture (the caller falls back to the
/// plain VCLR material). Missed texture paths are pushed to
/// `misses` (P3) for the build-done summary. The disk cache
/// rides the process-wide static (rev2 §1.4) — when it is unset
/// (the default), this is exactly today's bake.
///
/// Changing this function's output requires bumping
/// `diskcache::BAKE_CACHE_FORMAT_VERSION` (rev2 §2.11.5).
pub fn bake_terrain_texture(
    land: &LandData,
    assets: &mut AssetProvider,
    cache: &mut HashMap<String, Option<Arc<DecodedTexture>>>,
    misses: &mut Vec<String>,
) -> Option<Image> {
    let disk_cache = crate::diskcache::disk_cache().map(|c| &**c);
    bake_terrain_texture_with_cache(land, assets, cache, misses, disk_cache).0
}

/// `bake_terrain_texture` with an explicit disk cache (rev2
/// §1.1, §2.11.4): the load phase (base + layer texture
/// resolution) always runs — the bake needs the resolved set
/// for the combined source hash — then the cache is checked
/// before the per-pixel blend; on a hit the blend is skipped,
/// on a miss the bake runs as today and the entry is written
/// best-effort. Tests pass a temp-dir cache directly and never
/// touch the static (rev2 §1.4). With `disk_cache == None`
/// this is byte-for-byte today's bake. Returns the image plus
/// the §3.3 load/blend split.
pub fn bake_terrain_texture_with_cache(
    land: &LandData,
    assets: &mut AssetProvider,
    cache: &mut HashMap<String, Option<Arc<DecodedTexture>>>,
    misses: &mut Vec<String>,
    disk_cache: Option<&diskcache::DiskCache>,
) -> (Option<Image>, BakeTiming) {
    let start = Instant::now();
    // Step 0 M-6: the cache's decoded-byte total at bake entry —
    // the fresh-source delta is measured against this at every
    // return point. (A closure can't hold this: `texture_for`
    // needs `cache` mutably below, so each return calls
    // `load_timing` directly.)
    let cache_bytes_before = cache_bytes(cache);
    // The load timer covers the resolution even on the
    // early-None paths (the load phase ran — and failed — so
    // load + blend still sums to the whole call).
    let Some(base_path) = land.base_diffuse.as_ref() else {
        return (None, load_timing(start, cache, cache_bytes_before));
    };
    let Some(base) = texture_for(base_path, assets, cache, misses) else {
        return (None, load_timing(start, cache, cache_bytes_before));
    };
    // Resolve the layers' textures up front, grouped by quadrant
    // and sorted ascending by layer (the blend order).
    let mut by_quadrant: [QuadrantLayers; 4] = Default::default();
    for layer in &land.layers {
        let Some(diffuse) = layer.diffuse.as_ref() else {
            continue;
        };
        let Some(tex) = texture_for(diffuse, assets, cache, misses) else {
            continue;
        };
        let q = (layer.quadrant & 3) as usize;
        by_quadrant[q].push((layer.layer, tex, layer.opacity));
    }
    for layers in &mut by_quadrant {
        layers.sort_by_key(|(layer, _, _)| *layer);
    }

    // Cache lookup (only when a cache is present — zero
    // overhead otherwise). The lookup inputs are the bake
    // identity's key hash plus the combined source hash of the
    // textures that actually blended; either one failing to
    // compute means "bake as today, no cache".
    let lookup =
        disk_cache.and_then(|_| bake_cache_lookup_inputs(land, &mut *assets, &*cache));
    if let (Some(disk), Some((key_hash, combined))) = (disk_cache, lookup) {
        if let Some(image) = bake_cache_read(disk, key_hash, combined) {
            // Hit: the blend is skipped — blend == 0.
            return (
                Some(image),
                load_timing(start, cache, cache_bytes_before),
            );
        }
    }
    let blend_start = Instant::now();
    let load_us = blend_start.duration_since(start).as_micros() as u64;
    let image = bake_blend(base, by_quadrant);
    if let (Some(disk), Some((key_hash, combined))) = (disk_cache, lookup) {
        bake_cache_write(disk, key_hash, combined, &image);
    }
    (
        Some(image),
        BakeTiming {
            load_us,
            blend_us: blend_start.elapsed().as_micros() as u64,
            // Step 0 M-6: fresh source bytes this bake decoded
            // (the cache-growth delta — the resolution ran
            // before the blend, so the delta is final here).
            new_source_bytes: cache_bytes(cache).saturating_sub(cache_bytes_before),
        },
    )
}

/// The bake lookup inputs (rev2 §2.11.4): the bake identity's
/// key hash plus the combined source hash of the base + every
/// layer texture that actually blended, in blend order. The
/// source bytes are re-read for hashing (`texture_for` keeps
/// only the decoded texture) — a re-read failure means the
/// hash cannot be verified, so the bake skips the cache
/// entirely (blend as today, no write). Returns `None` when
/// the inputs cannot be computed.
fn bake_cache_lookup_inputs(
    land: &LandData,
    assets: &mut AssetProvider,
    cache: &HashMap<String, Option<Arc<DecodedTexture>>>,
) -> Option<(u64, u64)> {
    // The used set: the base plus every layer whose texture
    // resolved (present in the texture cache as Some) — in
    // blend order (base first, then quadrant-major ascending
    // layer, matching `BakeIdentity::from_land`). A layer whose
    // texture failed to decode did not blend, so it is not in
    // the hash — but it IS in the key (all layers are), so a
    // layer edit still invalidates.
    let base_path = land.base_diffuse.as_ref()?;
    let mut used: Vec<&str> = vec![base_path.as_str()];
    let mut layers_sorted: Vec<&crate::land::LandTextureLayer> =
        land.layers.iter().collect();
    layers_sorted.sort_by_key(|l| (l.quadrant, l.layer));
    for layer in layers_sorted {
        if let Some(diffuse) = layer.diffuse.as_ref() {
            if matches!(cache.get(diffuse), Some(Some(_))) {
                used.push(diffuse.as_str());
            }
        }
    }
    let mut source_hashes = Vec::with_capacity(used.len());
    for path in used {
        let bytes = assets.read_file(path)?;
        source_hashes.push(diskcache::hash64(&bytes));
    }
    let identity = diskcache::BakeIdentity::from_land(land);
    let key_bytes = diskcache::bake_key_bytes(&identity);
    Some((
        diskcache::key_hash(&key_bytes),
        diskcache::combined_source_hash(&source_hashes),
    ))
}

/// The bake cache-hit path (rev2 §1.2): reconstruct the 1024²
/// sRGB image exactly as the bake does (`Image::new`, single
/// mip) — the payload is the bake's own output bytes. (The read
/// path already validated the stored dims as 1024² × 1 level.)
fn bake_cache_read(
    disk: &diskcache::DiskCache,
    key_hash: u64,
    combined_source_hash: u64,
) -> Option<Image> {
    let entry = disk.read(&diskcache::EntryExpectation {
        entry_type: diskcache::EntryType::Bake,
        key_hash,
        source_hash: combined_source_hash,
        gradient_hash: 0,
    })?;
    Some(Image::new(
        Extent3d {
            width: BAKE_SIZE as u32,
            height: BAKE_SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        entry.data,
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    ))
}

/// The bake cache-write path (rev2 §2.7): best-effort, after a
/// successful bake. The header stores the texture version
/// current at bake time (the correction-2 coupling, §2.11.4).
fn bake_cache_write(
    disk: &diskcache::DiskCache,
    key_hash: u64,
    combined_source_hash: u64,
    image: &Image,
) {
    let Some(data) = image.data.as_deref() else {
        return;
    };
    disk.write(&diskcache::EntryWrite {
        entry_type: diskcache::EntryType::Bake,
        key_hash,
        source_hash: combined_source_hash,
        gradient_hash: 0,
        texture_version: disk.texture_version(),
        width: BAKE_SIZE as u32,
        height: BAKE_SIZE as u32,
        levels: 1,
        format: diskcache::PixelFormat::Srgb,
        payload: data,
    });
}

/// The per-pixel blend loop (extracted from
/// `bake_terrain_texture` so the cache seam can skip it on a
/// hit — the math is unchanged). Pixel row 0 = the south edge
/// (v = 0 in the mesh UVs); each pixel blends the base texture
/// toward its quadrant's layers by bilinearly sampled opacity.
fn bake_blend(base: Arc<DecodedTexture>, by_quadrant: [QuadrantLayers; 4]) -> Image {
    let mut data = vec![0u8; BAKE_SIZE * BAKE_SIZE * 4];
    for py in 0..BAKE_SIZE {
        // Pixel row 0 = the south edge (v = 0 in the mesh UVs).
        let vy = (py as f32 + 0.5) / BAKE_SIZE as f32 * 32.0;
        let qy = (vy.floor() as usize).min(31);
        let qrow = if qy >= 16 { 2 } else { 0 };
        let lvy = vy - if qy >= 16 { 16.0 } else { 0.0 };
        for px in 0..BAKE_SIZE {
            let vx = (px as f32 + 0.5) / BAKE_SIZE as f32 * 32.0;
            let qx = (vx.floor() as usize).min(31);
            let quadrant = qrow + if qx >= 16 { 1 } else { 0 };
            let lvx = vx - if qx >= 16 { 16.0 } else { 0.0 };
            // Tiled texture coords (in tile units).
            let tu = vx / TILE_QUADS;
            let tv = vy / TILE_QUADS;
            let mut rgb = base.sample(tu, tv);
            for (_, tex, opacity) in &by_quadrant[quadrant] {
                let op = sample_opacity(opacity, lvx, lvy);
                if op <= 0.0 {
                    continue;
                }
                let layer_rgb = tex.sample(tu, tv);
                let op = op.clamp(0.0, 1.0);
                rgb = [
                    rgb[0] * (1.0 - op) + layer_rgb[0] * op,
                    rgb[1] * (1.0 - op) + layer_rgb[1] * op,
                    rgb[2] * (1.0 - op) + layer_rgb[2] * op,
                ];
            }
            let i = (py * BAKE_SIZE + px) * 4;
            data[i] = (rgb[0].clamp(0.0, 1.0) * 255.0) as u8;
            data[i + 1] = (rgb[1].clamp(0.0, 1.0) * 255.0) as u8;
            data[i + 2] = (rgb[2].clamp(0.0, 1.0) * 255.0) as u8;
            data[i + 3] = 255;
        }
    }
    Image::new(
        Extent3d {
            width: BAKE_SIZE as u32,
            height: BAKE_SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_wraps_and_interpolates() {
        // 2x2: red, green / blue, white.
        let tex = DecodedTexture {
            width: 2,
            height: 2,
            data: vec![
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 255, 255,
            ],
        };
        // Centre of texel (0,0) is u=0.25, v=0.25 -> pure red.
        let c = tex.sample(0.25, 0.25);
        assert!(
            (c[0] - 1.0).abs() < 0.01 && c[1] < 0.01 && c[2] < 0.01,
            "{c:?}"
        );
        // Wrapping: u=1.25 == u=0.25.
        let c2 = tex.sample(1.25, 0.25);
        assert!((c2[0] - 1.0).abs() < 0.01, "{c2:?}");
        // Middle of all four texels (u=0.5, v=0.5) -> even mix.
        let m = tex.sample(0.5, 0.5);
        assert!((m[0] - 0.5).abs() < 0.01, "{m:?}");
        assert!((m[1] - 0.5).abs() < 0.01, "{m:?}");
        assert!((m[2] - 0.5).abs() < 0.01, "{m:?}");
    }

    #[test]
    fn sample_opacity_bilinear() {
        let mut grid = [0.0f32; QUADRANT_SIZE * QUADRANT_SIZE];
        grid[0] = 1.0; // (0,0)
        assert_eq!(sample_opacity(&grid, 0.0, 0.0), 1.0);
        assert_eq!(sample_opacity(&grid, 1.0, 0.0), 0.0);
        assert!((sample_opacity(&grid, 0.5, 0.0) - 0.5).abs() < 1e-6);
        assert!((sample_opacity(&grid, 0.5, 0.5) - 0.25).abs() < 1e-6);
        // Clamped at the far edge.
        assert_eq!(sample_opacity(&grid, 16.0, 16.0), 0.0);
    }

    #[test]
    fn quadrant_routing_by_pixel() {
        // Quadrant routing: q0 = SW = vx<16, vy<16 = pixels
        // px<512, py<512 (row 0 = south).
        let q = |px: usize, py: usize| -> usize {
            let vx = (px as f32 + 0.5) / BAKE_SIZE as f32 * 32.0;
            let vy = (py as f32 + 0.5) / BAKE_SIZE as f32 * 32.0;
            let qx = (vx.floor() as usize).min(31);
            let qy = (vy.floor() as usize).min(31);
            (if qy >= 16 { 2 } else { 0 }) + if qx >= 16 { 1 } else { 0 }
        };
        assert_eq!(q(0, 0), 0);
        assert_eq!(q(1023, 0), 1);
        assert_eq!(q(0, 1023), 2);
        assert_eq!(q(1023, 1023), 3);
        assert_eq!(q(511, 511), 0);
        assert_eq!(q(512, 511), 1);
        assert_eq!(q(511, 512), 2);
        assert_eq!(q(512, 512), 3);
    }

    #[test]
    fn bake_records_missed_textures() {
        // P3: a bake whose base texture cannot be decoded
        // returns None AND pushes the path to `misses` (the
        // caller drains it into SceneSummary). A second bake
        // of the same cell does not re-push (the None is
        // cached by texture_for).
        use std::path::Path;
        let mut assets = AssetProvider::new(Path::new("/nonexistent-data-dir"));
        let mut cache = HashMap::new();
        let land = LandData {
            grid: (0, 0),
            heights: [0.0; crate::land::LAND_SIZE * crate::land::LAND_SIZE],
            colors: None,
            normals: None,
            base_ltex: None,
            base_diffuse: Some("textures\\nonexistent\\dirt.dds".to_string()),
            layers: Vec::new(),
        };
        let mut misses = Vec::new();
        assert!(bake_terrain_texture(&land, &mut assets, &mut cache, &mut misses).is_none());
        assert_eq!(misses, vec!["textures\\nonexistent\\dirt.dds".to_string()]);
        assert!(bake_terrain_texture(&land, &mut assets, &mut cache, &mut misses).is_none());
        assert_eq!(misses.len(), 1);
    }

    // ---- Persistent disk cache (rev2 §1.1, §2.11.4): T17 ----

    /// A fresh temp dir for one test (the save.rs/pause.rs
    /// pattern: pid + name under `std::env::temp_dir()`),
    /// cleaned first so a previous run's leftovers cannot
    /// leak into this test.
    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dovah-vtxt-test-{}-{name}",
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

    /// The T17 bake fixture: a data dir with a solid-red base
    /// and a solid-green layer, the `LandData` for cell (5,-11)
    /// (one layer, quadrant 0, full opacity), and the raw DDS
    /// bytes (for the combined source hash).
    fn bake_fixture(
        name: &str,
    ) -> (std::path::PathBuf, LandData, Vec<u8>, Vec<u8>) {
        let data_dir = test_dir(name);
        let red = make_rgba_dds(4, 4, &vec![0u8, 0, 255, 255].repeat(16));
        let green = make_rgba_dds(4, 4, &vec![0u8, 255, 0, 255].repeat(16));
        let base_path = data_dir.join("textures/landscape/dirt02.dds");
        let layer_path = data_dir.join("textures/landscape/grass02.dds");
        std::fs::create_dir_all(base_path.parent().expect("textures dir"))
            .expect("textures dir");
        std::fs::write(&base_path, &red).expect("base fixture");
        std::fs::write(&layer_path, &green).expect("layer fixture");
        let mut opacity = [0.0f32; QUADRANT_SIZE * QUADRANT_SIZE];
        opacity.fill(1.0);
        let land = LandData {
            grid: (5, -11),
            heights: [0.0; crate::land::LAND_SIZE * crate::land::LAND_SIZE],
            colors: None,
            normals: None,
            base_ltex: Some(0x123),
            base_diffuse: Some("textures/landscape/dirt02.dds".to_string()),
            layers: vec![crate::land::LandTextureLayer {
                ltex: 0x456,
                quadrant: 0,
                layer: 0,
                opacity,
                diffuse: Some("textures/landscape/grass02.dds".to_string()),
            }],
        };
        (data_dir, land, red, green)
    }

    /// T17 (hit) `disk_cache_hit_skips_blend`: an entry
    /// pre-populated with bytes that DIFFER from a fresh bake
    /// (all 0xAB vs red/green) is returned by the seam —
    /// proving the hit path skips the blend.
    #[test]
    fn disk_cache_hit_skips_blend() {
        let (data_dir, land, red, green) = bake_fixture("t17-hit-data");
        let cache = test_cache(test_dir("t17-hit-cache"), 64 * 1024 * 1024);
        let identity = crate::diskcache::BakeIdentity::from_land(&land);
        let key_bytes = crate::diskcache::bake_key_bytes(&identity);
        let combined = crate::diskcache::combined_source_hash(&[
            crate::diskcache::hash64(&red),
            crate::diskcache::hash64(&green),
        ]);
        let cached_payload = vec![0xABu8; 1024 * 1024 * 4];
        assert!(cache.write(&crate::diskcache::EntryWrite {
            entry_type: crate::diskcache::EntryType::Bake,
            key_hash: crate::diskcache::key_hash(&key_bytes),
            source_hash: combined,
            gradient_hash: 0,
            texture_version: crate::diskcache::TEXTURE_CACHE_FORMAT_VERSION,
            width: 1024,
            height: 1024,
            levels: 1,
            format: crate::diskcache::PixelFormat::Srgb,
            payload: &cached_payload,
        }));
        let mut assets = AssetProvider::new(&data_dir);
        let mut tex_cache = HashMap::new();
        let mut misses = Vec::new();
        let (image, timing) = bake_terrain_texture_with_cache(
            &land,
            &mut assets,
            &mut tex_cache,
            &mut misses,
            Some(&cache),
        );
        let image = image.expect("hit returns an image");
        assert_eq!(image.data.as_ref().unwrap(), &cached_payload);
        assert_eq!(cache.stats().hits, 1);
        // §3.3 attribution: a hit skips the blend (blend == 0)
        // but still runs the load (texture resolution).
        assert_eq!(timing.blend_us, 0, "hit skips the blend");
        assert!(timing.load_us > 0, "load still runs on a hit");
    }

    /// T17 (miss) `disk_cache_miss_bakes_and_writes`: an empty
    /// cache returns the fresh bake (green where the layer
    /// covers, red where it does not), writes the entry, and
    /// the next bake hits it with byte-identical output.
    #[test]
    fn disk_cache_miss_bakes_and_writes() {
        let (data_dir, land, _red, _green) = bake_fixture("t17-miss-data");
        let cache = test_cache(test_dir("t17-miss-cache"), 64 * 1024 * 1024);
        let mut assets = AssetProvider::new(&data_dir);
        let mut tex_cache = HashMap::new();
        let mut misses = Vec::new();
        let (image, timing) = bake_terrain_texture_with_cache(
            &land,
            &mut assets,
            &mut tex_cache,
            &mut misses,
            Some(&cache),
        );
        let image = image.expect("miss bakes");
        // §3.3: a miss runs both phases.
        assert!(timing.load_us > 0, "miss loads");
        assert!(timing.blend_us > 0, "miss blends");
        let data = image.data.as_ref().unwrap();
        assert_eq!(&data[0..4], &[0, 255, 0, 255], "quadrant 0 is the layer");
        assert_eq!(
            &data[(1023 * 1024 + 1023) * 4..][..4],
            &[255, 0, 0, 255],
            "quadrant 3 is the base"
        );
        let first_hash = crate::diskcache::hash64(data);
        assert_eq!(cache.stats().misses, 1);
        assert_eq!(cache.stats().writes, 1);
        let (image, timing) = bake_terrain_texture_with_cache(
            &land,
            &mut assets,
            &mut tex_cache,
            &mut misses,
            Some(&cache),
        );
        let image = image.expect("second bake hits");
        assert_eq!(
            crate::diskcache::hash64(image.data.as_ref().unwrap()),
            first_hash,
            "cached bake is byte-identical to the fresh bake"
        );
        assert_eq!(cache.stats().hits, 1);
        assert_eq!(timing.blend_us, 0, "second bake skips the blend");
    }

    /// Step 0 M-6: `cache_bytes` sums the decoded bytes of the
    /// entries present (`None` entries — failed decodes — cost
    /// 0), and the fresh-source delta is the growth between two
    /// snapshots.
    #[test]
    fn cache_bytes_sums_present_entries_only() {
        let mut cache: HashMap<String, Option<Arc<DecodedTexture>>> = HashMap::new();
        assert_eq!(cache_bytes(&cache), 0);
        cache.insert(
            "a.dds".to_string(),
            Some(Arc::new(DecodedTexture {
                width: 2,
                height: 2,
                data: vec![0u8; 16],
            })),
        );
        cache.insert("missing.dds".to_string(), None);
        assert_eq!(cache_bytes(&cache), 16);
        cache.insert(
            "b.dds".to_string(),
            Some(Arc::new(DecodedTexture {
                width: 4,
                height: 4,
                data: vec![0u8; 64],
            })),
        );
        assert_eq!(cache_bytes(&cache), 80);
    }
}
