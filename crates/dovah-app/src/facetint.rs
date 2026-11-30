//! G5 (§141 §2.2 step 3): FaceGen tint compositing for
//! C12-assembled heads — the bake the game ships as a
//! per-NPC facetint texture, reproduced at spawn for the
//! file-less donor guards.
//!
//! The model, established by fitting Bethesda's own shipped
//! facetints (Orgnar 0x00013479 and Embry 0x0003550b, whose
//! NPC_ tint stacks are known) before any code was written
//! (work-m12/g5_fit_probe*.py):
//!
//! - The facetint is a standalone tint map. It is NOT
//!   composited over the head diffuse and NOT modulated by
//!   QNAM — both variants miss the shipped files by an order
//!   of magnitude more than the model below (QNAM multiply:
//!   MAE ≈ 43–53 per channel; the model: ≈ 0.8–3.3, the
//!   residual being the shipped files' own DXT5 endpoint
//!   quantization — a flat field decodes to exactly the 565
//!   snapping of the authored colour).
//! - Generation: start from white; for each tint layer in
//!   authored order, alpha-over in sRGB byte space —
//!   `out = out·(1 − m·o) + colour·(m·o)` per channel, where
//!   `m` is the race definition's mask texture (R channel;
//!   the masks are greyscale) and `o` is the NPC record's
//!   TINV percent / 100. Linear-space compositing was
//!   measured worse (p99 error 34 vs 3.8) — the original
//!   bake works in sRGB space. Zero-percent layers are
//!   identities. The skin-tone layer (mask uniformly white,
//!   opacity 100) runs first and sets the flat field to the
//!   skin colour.
//! - Shading: the game's FaceTint shader (type 4; the
//!   facetint rides texture slot 6 — measured on Orgnar's
//!   FaceGen NIF and on the MaleHead base, whose slot 6 is
//!   empty for the runtime to fill) multiplies the diffuse
//!   by the tint map in linear light, exactly as the
//!   SkinTint shader multiplies the body diffuse by the
//!   QNAM colour — QNAM and the facetint's flat field are
//!   the same skin colour delivered two ways (measured
//!   byte-equal on every sampled record). This module's
//!   spawn bake therefore produces the head base's final
//!   diffuse directly: `diffuse × tint`, per mip level, in
//!   linear space, stored as an sRGB texture — the value
//!   the original's shader computes per-pixel. Normal,
//!   specular, subsurface, and detail channels are
//!   untouched inputs, never baked.
//!
//! The composite facetint (512² for the humanoid races) is
//! disk-cached through the shared cache's dedicated facetint
//! entries (§193 — its own entry type, not the terrain
//! bake's):
//! the key covers the full tint input set (donor identity +
//! every layer's mask path, colour, and percent, plus this
//! module's model version) and the entry is validated
//! against the combined source hash of the mask files, so
//! a data change re-bakes rather than serving a stale face.
//! The combined diffuse is session-registered under a
//! synthetic path the texture pipeline resolves like any
//! other texture (see `registered_image`).

use std::sync::{Arc, Mutex};

use bevy::prelude::*;

use crate::assets::AssetProvider;
use crate::npc::ResolvedTintLayer;

/// The bake model version: bump when the compositing or
/// combination math changes, so cached facetints from an
/// older model are never served.
const BAKE_MODEL_VERSION: u8 = 1;

/// RGBA8 pixels, row-major, no padding — the layout
/// `dovah_dds` decodes to and `convert::image_from_rgba_mips`
/// consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaPixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaPixels {
    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

/// Composite a tint stack into its facetint map (see the
/// module doc for the measured model). `layers` pairs each
/// mask's pixels with the layer's authored colour and
/// percent, in authored order. All masks must share one
/// size — that size is the output's (512×512 for the
/// humanoid races' tint masks). A size mismatch is a
/// data-shape this bake does not model: `None`, and the
/// caller falls back to the un-tinted diffuse.
pub fn composite_facetint(layers: &[(&RgbaPixels, [u8; 3], u32)]) -> Option<RgbaPixels> {
    let (width, height) = layers.first().map(|(m, _, _)| (m.width, m.height))?;
    if layers
        .iter()
        .any(|(m, _, _)| m.width != width || m.height != height)
    {
        return None;
    }
    let n = (width * height) as usize;
    let mut out = vec![255.0f32; n * 3];
    for (mask, color, percent) in layers {
        if *percent == 0 {
            continue; // an identity layer (the over math agrees)
        }
        let o = *percent as f32 / 100.0;
        let c = [
            color[0] as f32,
            color[1] as f32,
            color[2] as f32,
        ];
        for p in 0..n {
            let m = mask.data[p * 4] as f32 / 255.0;
            if m == 0.0 {
                continue;
            }
            let a = m * o;
            let keep = 1.0 - a;
            out[p * 3] = out[p * 3] * keep + c[0] * a;
            out[p * 3 + 1] = out[p * 3 + 1] * keep + c[1] * a;
            out[p * 3 + 2] = out[p * 3 + 2] * keep + c[2] * a;
        }
    }
    let mut data = vec![0u8; n * 4];
    for p in 0..n {
        data[p * 4] = out[p * 3].round().clamp(0.0, 255.0) as u8;
        data[p * 4 + 1] = out[p * 3 + 1].round().clamp(0.0, 255.0) as u8;
        data[p * 4 + 2] = out[p * 3 + 2].round().clamp(0.0, 255.0) as u8;
        data[p * 4 + 3] = 255;
    }
    Some(RgbaPixels {
        width,
        height,
        data,
    })
}

/// Box-downsample by 2 (each output texel averages its 2×2
/// source block; edge blocks clamp on odd sizes). Used for
/// the tint map's mip chain in [`bake_tinted_diffuse`].
fn downsample_box(img: &RgbaPixels) -> RgbaPixels {
    let w = (img.width / 2).max(1);
    let h = (img.height / 2).max(1);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = (x * 2 + dx).min(img.width - 1);
                    let sy = (y * 2 + dy).min(img.height - 1);
                    let px = img.pixel(sx, sy);
                    for ch in 0..4 {
                        acc[ch] += px[ch] as u32;
                    }
                }
            }
            let i = ((y * w + x) * 4) as usize;
            for ch in 0..4 {
                data[i + ch] = (acc[ch] / 4) as u8;
            }
        }
    }
    RgbaPixels {
        width: w,
        height: h,
        data,
    }
}

/// Bilinear-sample an image at a target resolution (texel-
/// centre aligned, edge-clamped) — how the GPU would sample
/// the 512² tint map against a 1024² diffuse level.
fn resample_bilinear(img: &RgbaPixels, width: u32, height: u32) -> RgbaPixels {
    if img.width == width && img.height == height {
        return img.clone();
    }
    let mut data = vec![0u8; (width * height * 4) as usize];
    let sx_scale = img.width as f32 / width as f32;
    let sy_scale = img.height as f32 / height as f32;
    for y in 0..height {
        let fy = ((y as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (img.height - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(img.height - 1);
        let ty = fy - y0 as f32;
        for x in 0..width {
            let fx = ((x as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (img.width - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(img.width - 1);
            let tx = fx - x0 as f32;
            let p00 = img.pixel(x0, y0);
            let p10 = img.pixel(x1, y0);
            let p01 = img.pixel(x0, y1);
            let p11 = img.pixel(x1, y1);
            let i = ((y * width + x) * 4) as usize;
            for ch in 0..4 {
                let top = p00[ch] as f32 * (1.0 - tx) + p10[ch] as f32 * tx;
                let bot = p01[ch] as f32 * (1.0 - tx) + p11[ch] as f32 * tx;
                data[i + ch] = (top * (1.0 - ty) + bot * ty).round() as u8;
            }
        }
    }
    RgbaPixels {
        width,
        height,
        data,
    }
}

/// The head base's final diffuse: `diffuse × tint` in
/// linear light, per mip level (the combination the game's
/// FaceTint shader performs per-pixel; doing it per level
/// keeps the diffuse's own mip chain meaningful). The tint
/// is sampled at each level's resolution from its own box
/// chain when sizes match, else bilinearly from the base
/// level. Alpha is the diffuse's own — the tint never
/// touches it.
pub fn bake_tinted_diffuse(diffuse_levels: &[RgbaPixels], tint: &RgbaPixels) -> Vec<RgbaPixels> {
    // The tint's box chain, base first.
    let mut chain: Vec<RgbaPixels> = vec![tint.clone()];
    while chain.last().is_some_and(|t| t.width > 1 || t.height > 1) {
        chain.push(downsample_box(chain.last().unwrap()));
    }
    diffuse_levels
        .iter()
        .map(|level| {
            let t = chain
                .iter()
                .find(|t| t.width == level.width && t.height == level.height)
                .map(|t| resample_bilinear(t, level.width, level.height))
                .unwrap_or_else(|| resample_bilinear(tint, level.width, level.height));
            let mut data = vec![0u8; level.data.len()];
            for p in 0..(level.width * level.height) as usize {
                for ch in 0..3 {
                    let d = srgb_to_linear(level.data[p * 4 + ch] as f32 / 255.0);
                    let t = srgb_to_linear(t.data[p * 4 + ch] as f32 / 255.0);
                    data[p * 4 + ch] =
                        (linear_to_srgb(d * t) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                data[p * 4 + 3] = level.data[p * 4 + 3];
            }
            RgbaPixels {
                width: level.width,
                height: level.height,
                data,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Identity, disk cache, and the session registry
// ---------------------------------------------------------------------------

/// The facetint's cache identity (see the module doc): the
/// serialized input set whose hash keys the disk entry.
/// Byte layout is this module's own — pinned by the model
/// version byte, so a model change re-keys every entry.
fn tint_key_bytes(donor: u32, layers: &[ResolvedTintLayer]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(BAKE_MODEL_VERSION);
    out.extend_from_slice(&donor.to_le_bytes());
    out.extend_from_slice(&(layers.len() as u32).to_le_bytes());
    for layer in layers {
        out.extend_from_slice(&(layer.mask_path.len() as u32).to_le_bytes());
        out.extend_from_slice(layer.mask_path.as_bytes());
        out.extend_from_slice(&layer.color);
        out.extend_from_slice(&layer.opacity_percent.to_le_bytes());
    }
    out
}

/// The synthetic texture path a baked diffuse registers
/// under. A pure function of the tint identity and the base
/// diffuse path — the spawn path and the prefetch retry scan
/// must agree on it without either doing the other's I/O.
pub fn tinted_diffuse_path(donor: u32, layers: &[ResolvedTintLayer], diffuse_path: &str) -> String {
    let key_hash = crate::diskcache::key_hash(&tint_key_bytes(donor, layers));
    let diffuse_hash = crate::diskcache::hash64(diffuse_path.as_bytes());
    format!("textures\\baked-facetint\\{donor:08x}-{key_hash:016x}-{diffuse_hash:016x}.dds")
}

struct BakedDiffuse {
    width: u32,
    height: u32,
    levels: u32,
    /// Mip levels concatenated, mip 0 first — the layout
    /// `convert::image_from_rgba_mips` consumes.
    data: Arc<Vec<u8>>,
}

/// Session registry of baked diffuses, keyed by synthetic
/// path (normalized the way `TextureKey` normalizes: the
/// paths this module mints are already lowercase with
/// backslash separators). A `Vec` — the population is the
/// handful of donor guards in a build.
static REGISTRY: Mutex<Vec<(String, Arc<BakedDiffuse>)>> = Mutex::new(Vec::new());

/// The decode hook's lookup (called from
/// `texdecode::decode_one`): the registered baked image for
/// a synthetic path, built through the same constructor as
/// a decoded texture so sampler and format behaviour match.
pub(crate) fn registered_image(path: &str) -> Option<Image> {
    let baked = REGISTRY
        .lock()
        .ok()?
        .iter()
        .find(|(p, _)| p == path)
        .map(|(_, b)| b.clone())?;
    Some(crate::convert::image_from_rgba_mips(
        baked.width,
        baked.height,
        baked.levels,
        (*baked.data).clone(),
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
    ))
}

fn decode_dds_level0(bytes: &[u8]) -> Option<RgbaPixels> {
    let dds = dovah_dds::DdsImage::from_bytes(bytes).ok()?;
    let decoded = dds.decode(0).ok()?;
    Some(RgbaPixels {
        width: decoded.width,
        height: decoded.height,
        data: decoded.data,
    })
}

fn decode_dds_levels(bytes: &[u8]) -> Option<Vec<RgbaPixels>> {
    let dds = dovah_dds::DdsImage::from_bytes(bytes).ok()?;
    let mut levels = Vec::new();
    for level in 0..dds.mip_map_count {
        match dds.decode(level) {
            Ok(decoded) => levels.push(RgbaPixels {
                width: decoded.width,
                height: decoded.height,
                data: decoded.data,
            }),
            Err(_) => break,
        }
    }
    if levels.is_empty() {
        None
    } else {
        Some(levels)
    }
}

/// Ensure the tinted diffuse for one donor head base exists
/// in the session registry, and return its synthetic path.
/// Reads (and disk-caches) the composite facetint, decodes
/// the base diffuse, and bakes the combination. Any missing
/// or undecodable input resolves to `None` — the caller
/// falls back to the un-tinted diffuse, today's behaviour.
pub fn ensure_tinted_diffuse(
    assets: &mut AssetProvider,
    donor: u32,
    layers: &[ResolvedTintLayer],
    diffuse_path: &str,
) -> Option<String> {
    let path = tinted_diffuse_path(donor, layers, diffuse_path);
    if REGISTRY.lock().ok()?.iter().any(|(p, _)| p == &path) {
        return Some(path);
    }

    // Mask bytes first: their hashes validate the cached
    // facetint, and their pixels feed a fresh composite.
    let mut mask_bytes: Vec<Vec<u8>> = Vec::with_capacity(layers.len());
    let mut source_hashes: Vec<u64> = Vec::with_capacity(layers.len());
    for layer in layers {
        let bytes = assets.read_file(&layer.mask_path)?;
        source_hashes.push(crate::diskcache::hash64(&bytes));
        mask_bytes.push(bytes);
    }
    let key_hash = crate::diskcache::key_hash(&tint_key_bytes(donor, layers));
    let source_hash = crate::diskcache::combined_source_hash(&source_hashes);

    let cache = crate::diskcache::disk_cache().map(|c| &**c);
    let facetint = match cache.and_then(|cache| {
        cache.read(&crate::diskcache::EntryExpectation {
            entry_type: crate::diskcache::EntryType::Facetint,
            key_hash,
            source_hash,
            gradient_hash: 0,
        })
    }) {
        Some(entry) => RgbaPixels {
            width: entry.width,
            height: entry.height,
            data: entry.data,
        },
        None => {
            let mut masks: Vec<RgbaPixels> = Vec::with_capacity(layers.len());
            for bytes in &mask_bytes {
                masks.push(decode_dds_level0(bytes)?);
            }
            let refs: Vec<(&RgbaPixels, [u8; 3], u32)> = masks
                .iter()
                .zip(layers.iter())
                .map(|(m, l)| (m, l.color, l.opacity_percent))
                .collect();
            let composed = composite_facetint(&refs)?;
            if let Some(cache) = cache {
                // Best-effort: a failed write only costs a
                // re-bake next session.
                let _ = cache.write(&crate::diskcache::EntryWrite {
                    entry_type: crate::diskcache::EntryType::Facetint,
                    key_hash,
                    source_hash,
                    gradient_hash: 0,
                    texture_version: crate::diskcache::TEXTURE_CACHE_FORMAT_VERSION,
                    width: composed.width,
                    height: composed.height,
                    levels: 1,
                    format: crate::diskcache::PixelFormat::Srgb,
                    payload: &composed.data,
                });
            }
            composed
        }
    };

    let diffuse_bytes = assets.read_file(diffuse_path)?;
    let diffuse_levels = decode_dds_levels(&diffuse_bytes)?;
    let baked_levels = bake_tinted_diffuse(&diffuse_levels, &facetint);
    let mut data = Vec::new();
    for level in &baked_levels {
        data.extend_from_slice(&level.data);
    }
    let baked = Arc::new(BakedDiffuse {
        width: baked_levels[0].width,
        height: baked_levels[0].height,
        levels: baked_levels.len() as u32,
        data: Arc::new(data),
    });
    REGISTRY.lock().ok()?.push((path.clone(), baked));
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> RgbaPixels {
        RgbaPixels {
            width,
            height,
            data: rgba
                .iter()
                .copied()
                .collect::<Vec<u8>>()
                .repeat((width * height) as usize),
        }
    }

    /// The composite's arithmetic, pinned on synthetic
    /// pixels: a full-opacity skin layer sets the flat
    /// field exactly; a half-strength black layer through a
    /// half mask darkens by exactly the over formula; a
    /// zero-percent layer is an identity.
    #[test]
    fn composite_math_on_synthetic_pixels() {
        let white = solid(2, 2, [255, 255, 255, 255]);
        let half = solid(2, 2, [128, 128, 128, 255]);
        let skin = composite_facetint(&[(&white, [200, 100, 50], 100)]).expect("composite");
        assert_eq!(skin.pixel(0, 0), [200, 100, 50, 255]);
        // black at 50% through a 128/255 mask over the skin:
        // a = 0.25098…, out = skin·(1−a).
        let dark = composite_facetint(&[
            (&white, [200, 100, 50], 100),
            (&half, [0, 0, 0], 50),
        ])
        .expect("composite");
        let a: f64 = (128.0 / 255.0) * 0.5;
        let expect = [
            (200.0 * (1.0 - a)).round() as u8,
            (100.0 * (1.0 - a)).round() as u8,
            (50.0 * (1.0 - a)).round() as u8,
            255,
        ];
        assert_eq!(dark.pixel(1, 1), expect);
        // Zero percent changes nothing.
        let noop = composite_facetint(&[
            (&white, [200, 100, 50], 100),
            (&white, [0, 0, 0], 0),
        ])
        .expect("composite");
        assert_eq!(noop.pixel(0, 0), [200, 100, 50, 255]);
        // Mismatched mask sizes fail closed.
        let small = solid(1, 1, [255, 255, 255, 255]);
        assert!(composite_facetint(&[(&white, [1, 2, 3], 100), (&small, [4, 5, 6], 100)]).is_none());
    }

    /// The combination is a LINEAR-space multiply (the
    /// shader's), not a byte multiply: mid-grey × mid-grey
    /// lands at the linear product's sRGB encoding (61),
    /// not the byte product (64). Alpha rides the diffuse.
    #[test]
    fn bake_multiplies_in_linear_space() {
        let diffuse = solid(2, 2, [128, 128, 128, 200]);
        let tint = solid(2, 2, [128, 128, 128, 255]);
        let baked = bake_tinted_diffuse(&[diffuse], &tint);
        let lin = srgb_to_linear(128.0 / 255.0);
        let expect = (linear_to_srgb(lin * lin) * 255.0).round() as u8;
        assert_eq!(expect, 61, "the pinned arithmetic itself");
        assert_eq!(baked[0].pixel(0, 0), [61, 61, 61, 200]);
        // White tint is an identity; black tint is black.
        let diffuse = solid(1, 1, [90, 82, 76, 255]);
        let white = solid(1, 1, [255, 255, 255, 255]);
        assert_eq!(
            bake_tinted_diffuse(&[diffuse.clone()], &white)[0].pixel(0, 0),
            [90, 82, 76, 255]
        );
        let black = solid(1, 1, [0, 0, 0, 255]);
        assert_eq!(
            bake_tinted_diffuse(&[diffuse], &black)[0].pixel(0, 0),
            [0, 0, 0, 255]
        );
    }

    /// THE reference validation (Dylan §179): the
    /// compositor, run on a with-file NPC's own tint stack,
    /// reproduces Bethesda's shipped facetint for that NPC
    /// within a tight tolerance — the shipped file's own
    /// DXT5 quantization is the expected residual (measured
    /// in Python against an independent decoder: MAE ≤ 3.3
    /// per channel, p95 ≤ 4.9; a wrong model misses by
    /// 10–50×). Two NPCs, two different stacks.
    #[test]
    fn composite_reproduces_shipped_facetints() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = dovah_esm::Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut assets = AssetProvider::new(&test_data);
        // (npc, facetint file) — Orgnar (6 layers) and Embry
        // (23 layers, freckles/dirt/a white dirt layer).
        for (npc_id, file) in [
            (0x0001_3479u32, "00013479.dds"),
            (0x0003_550bu32, "0003550b.dds"),
        ] {
            let record = plugin.find(npc_id).expect("npc record");
            let race_id = u32::from_le_bytes(
                record.field(b"RNAM").expect("RNAM").data[0..4]
                    .try_into()
                    .unwrap(),
            );
            let stack = crate::npc::resolved_tint_stack(&plugin, race_id, record)
                .expect("tint stack resolves");
            let mut masks: Vec<RgbaPixels> = Vec::new();
            for layer in &stack {
                let bytes = assets
                    .read_file(&layer.mask_path)
                    .unwrap_or_else(|| panic!("mask {} readable", layer.mask_path));
                masks.push(decode_dds_level0(&bytes).expect("mask decodes"));
            }
            let refs: Vec<(&RgbaPixels, [u8; 3], u32)> = masks
                .iter()
                .zip(stack.iter())
                .map(|(m, l)| (m, l.color, l.opacity_percent))
                .collect();
            let composed = composite_facetint(&refs).expect("composite");
            let shipped_bytes = assets
                .read_file(&format!(
                    "textures\\actors\\character\\facegendata\\facetint\\skyrim.esm\\{file}"
                ))
                .expect("shipped facetint readable");
            let shipped = decode_dds_level0(&shipped_bytes).expect("shipped facetint decodes");
            assert_eq!(
                (composed.width, composed.height),
                (shipped.width, shipped.height),
                "npc {npc_id:#010x} facetint size"
            );
            let mut abs_err: Vec<u32> = Vec::with_capacity(shipped.data.len());
            let mut sum = [0u64; 3];
            for p in 0..(shipped.width * shipped.height) as usize {
                for ch in 0..3 {
                    let e = (composed.data[p * 4 + ch] as i32 - shipped.data[p * 4 + ch] as i32)
                        .unsigned_abs();
                    abs_err.push(e);
                    sum[ch] += e as u64;
                }
            }
            let n = (shipped.width * shipped.height) as f64;
            let mae = [
                sum[0] as f64 / n,
                sum[1] as f64 / n,
                sum[2] as f64 / n,
            ];
            abs_err.sort_unstable();
            let p95 = abs_err[(abs_err.len() as f64 * 0.95) as usize];
            assert!(
                mae.iter().all(|m| *m <= 4.0),
                "npc {npc_id:#010x} MAE {mae:?} exceeds the DXT5-noise band"
            );
            assert!(p95 <= 8, "npc {npc_id:#010x} p95 {p95} exceeds the band");
        }
    }

    /// G5 close-out evidence (Cortana): the file-less
    /// Imperial01's bake, end to end — resolve the guard
    /// through the C12 donor chain, composite the donor's
    /// stack, bake the head base's diffuse, and pin the
    /// invariants the close-out cites:
    ///
    /// - the composite's flat field (the flattest 32x32
    ///   patch's mean — the fitting probes' estimator) is
    ///   the donor's authored skin colour — the skin-tone
    ///   layer runs first at 100% through a uniformly white
    ///   mask, so untouched texels carry exactly that colour;
    /// - the bake darkens-or-equals the base at every texel
    ///   (a tint map ≤ 1 in linear light can only multiply
    ///   down; +1 LSB for the sRGB round-trip);
    /// - the baked diffuse differs from the base materially —
    ///   the bake is not a no-op for this donor.
    ///
    /// Prints the texture-level statistics the G5 handoff
    /// quotes (run with `-- --nocapture`).
    #[test]
    fn g5_guard_facetint_bake_end_to_end() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = dovah_esm::Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut assets = AssetProvider::new(&test_data);
        let mut index = crate::npc::NpcIndex::build(&plugin);
        index.set_facegen_files(assets.facegen_form_ids());
        let models = crate::npc::resolve_npc(&plugin, &index, 0x0002_74ab)
            .expect("Imperial01 resolves");
        assert_eq!(models.head_donor, Some(0x000a_a913), "Imperial01 donor");
        let layers = models.tint_layers.as_ref().expect("tint stack resolves");
        assert_eq!(layers.len(), 9, "Imperial01 layer count");

        let mut masks: Vec<RgbaPixels> = Vec::new();
        for layer in layers {
            let bytes = assets
                .read_file(&layer.mask_path)
                .unwrap_or_else(|| panic!("mask {} readable", layer.mask_path));
            masks.push(decode_dds_level0(&bytes).expect("mask decodes"));
        }
        let refs: Vec<(&RgbaPixels, [u8; 3], u32)> = masks
            .iter()
            .zip(layers.iter())
            .map(|(m, l)| (m, l.color, l.opacity_percent))
            .collect();
        let composed = composite_facetint(&refs).expect("composite");
        assert_eq!((composed.width, composed.height), (512, 512));

        // Flat field: the mean of the flattest 32x32 patch
        // (the estimator the fitting probes used — a whole-
        // texture median is not a flat-field texel for this
        // donor: nine layers, several of them wide-area, move
        // the median off the field by a few LSB).
        let n = (composed.width * composed.height) as usize;
        let (mut best_std, mut best_mean, mut best_at) = (f64::MAX, [0f64; 3], (0u32, 0u32));
        for gy in (0..composed.height - 31).step_by(32) {
            for gx in (0..composed.width - 31).step_by(32) {
                let mut sum = [0f64; 3];
                let mut sq = [0f64; 3];
                for y in gy..gy + 32 {
                    for x in gx..gx + 32 {
                        let p = ((y * composed.width + x) * 4) as usize;
                        for ch in 0..3 {
                            let v = composed.data[p + ch] as f64;
                            sum[ch] += v;
                            sq[ch] += v * v;
                        }
                    }
                }
                let cnt = 1024.0;
                let mean = sum.map(|s| s / cnt);
                let std: f64 = (0..3)
                    .map(|ch| (sq[ch] / cnt - mean[ch] * mean[ch]).max(0.0).sqrt())
                    .sum::<f64>()
                    / 3.0;
                if std < best_std {
                    best_std = std;
                    best_mean = mean;
                    best_at = (gx, gy);
                }
            }
        }
        let skin = layers[0].color;
        for ch in 0..3 {
            assert!(
                (best_mean[ch] - skin[ch] as f64).abs() <= 4.0,
                "flat field {best_mean:?} vs authored skin {skin:?}"
            );
        }
        let mut mean = [0f64; 3];
        for p in 0..n {
            for ch in 0..3 {
                mean[ch] += composed.data[p * 4 + ch] as f64;
            }
        }
        println!(
            "G5 Imperial01 facetint: flat field {:?} at {:?} (std {:.2}), mean {:?} (authored skin {skin:?})",
            best_mean.map(|m| (m * 10.0).round() / 10.0),
            best_at,
            best_std,
            mean.map(|m| (m / n as f64 * 10.0).round() / 10.0)
        );

        // Bake the head base's diffuse (the donor FTST's TX00 —
        // the same path the scene substitutes at spawn).
        let diffuse_path = models
            .head_texture_set
            .as_ref()
            .and_then(|s| s.slots[0].clone())
            .expect("donor FTST TX00");
        let diffuse_bytes = assets.read_file(&diffuse_path).expect("head diffuse readable");
        let levels = decode_dds_levels(&diffuse_bytes).expect("head diffuse decodes");
        let baked = bake_tinted_diffuse(&levels, &composed);
        let (base, out) = (&levels[0], &baked[0]);
        assert_eq!((out.width, out.height), (base.width, base.height));
        let npix = (base.width * base.height) as usize;
        let mut sum = [0u64; 3];
        let mut changed = 0usize;
        let mut max_delta = 0u32;
        for p in 0..npix {
            let mut px_changed = false;
            for ch in 0..3 {
                let (b, o) = (base.data[p * 4 + ch] as i32, out.data[p * 4 + ch] as i32);
                assert!(
                    o <= b + 1,
                    "bake brightened texel {p} channel {ch}: {b} -> {o}"
                );
                let d = (b - o).unsigned_abs();
                sum[ch] += d as u64;
                max_delta = max_delta.max(d);
                px_changed |= d > 0;
            }
            changed += px_changed as usize;
        }
        let mae = sum.map(|s| s as f64 / npix as f64);
        println!(
            "G5 Imperial01 baked diffuse ({diffuse_path}, {}x{}): MAE {:?} max {} changed {:.1}%",
            base.width,
            base.height,
            mae.map(|m| (m * 100.0).round() / 100.0),
            max_delta,
            changed as f64 / npix as f64 * 100.0
        );
        assert!(
            mae.iter().all(|m| *m > 0.5),
            "bake is a near-no-op for Imperial01: MAE {mae:?}"
        );
    }
}
