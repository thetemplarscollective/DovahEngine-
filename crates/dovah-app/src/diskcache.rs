//! Persistent disk cache for decoded textures + terrain bakes
//! (Dylan 2026-11-21, plan `docs/persistent-cache-implementation-plan-20261121-rev2.md`).
//!
//! The runtime `TextureCache` (`texdecode.rs`) is in-memory only:
//! every launch re-decodes every DDS from the BSA and re-bakes
//! every terrain texture. This module memoizes the decoded
//! outputs on disk, keyed by the deterministic key bytes of
//! rev2 §2.2, so a repeat launch (or a revisit) reads the
//! decoded RGBA8 bytes instead of re-decoding. Bit-identical by
//! construction: the entry payload is the exact `Image.data`
//! bytes the decoder produced, and the read path reconstructs
//! the `Image` through the same `convert::image_from_rgba_mips`
//! the decode path uses.
//!
//! Governing principle (rev2 §2): **a false miss is safe
//! (costs time); a false hit is a defect (serves wrong pixels
//! silently).** Every check in this module is biased toward the
//! miss side.
//!
//! Rules that govern this module (rev2 §2.8, §2.3, §2.2):
//! - **No `unwrap()` or `expect()` on cache I/O paths.**
//!   Every fallible operation uses `?`, `ok()`, `if let`,
//!   `match`, or `unwrap_or`/`unwrap_or_else` with a safe
//!   default. Tests may unwrap; production code may not.
//!   (The one exception is the poisoned-lock recovery idiom
//!   `lock().unwrap_or_else(|e| e.into_inner())`, the existing
//!   `texdecode::drain` precedent — that is not an `unwrap` on
//!   I/O, and it is the only place the word appears outside
//!   tests.)
//! - **No `DefaultHasher` anywhere in the persistent-key path.**
//!   SipHash with per-process random keys produces different
//!   output every run. Persistent hashes are xxhash64, seed 0,
//!   via [`hash64`].
//! - **Format-version discipline (rev2 §2.3).** Bump
//!   [`TEXTURE_CACHE_FORMAT_VERSION`] on ANY change to a
//!   function whose output feeds a texture entry's payload:
//!   `convert::dds_to_bevy_image`, `dds_normal_to_bevy_image`,
//!   `dds_palette_remap_to_bevy_image`, `palette_remap_rgba8`,
//!   `invert_normal_x`, `reconstruct_normal_z`,
//!   `dovah_dds::DdsImage::decode` (and the `bcn_decode` block
//!   decoders it calls), and `image_from_rgba_mips` (only if
//!   the change alters the stored bytes — a sampler-only change
//!   does NOT bump it). Bump [`BAKE_CACHE_FORMAT_VERSION`] on
//!   any change to the bake output: `vtxt::bake_terrain_texture`
//!   (blend math, quadrant mapping, opacity, base fill, border
//!   handling), `vtxt::texture_for` (resolution, fallback,
//!   decode call), the bake output format, or the bake
//!   key-serialization definition. The golden-vector tests
//!   (`decode_vectors_pin_format_version`,
//!   `bake_vector_pins_format_version`) enforce the bump: a
//!   decode change fails them until the vectors AND the version
//!   are bumped together. A decoder change ALSO invalidates
//!   bake entries automatically (the bake header stores the
//!   texture version at bake time, rev2 §2.11.4) — there is no
//!   human step between a decoder change and bake
//!   invalidation.
//! - **Best-effort I/O (rev2 §2.7).** Every cache failure
//!   degrades to today's behavior (decode as today). There is
//!   no cache failure mode that changes what the player sees,
//!   hangs a build, or crashes the app. The worst case for any
//!   cache failure is today's performance.

use std::path::PathBuf;

/// Format version of texture entries. Bumped whenever any
/// decode output changes (see the module doc). Starts at 1.
pub const TEXTURE_CACHE_FORMAT_VERSION: u32 = 1;

/// Format version of bake entries. Bumped whenever any bake
/// output changes (see the module doc). Starts at 1. Separate
/// from the texture version: a bake-math fix does not
/// invalidate texture entries (and vice versa) — but a decoder
/// change invalidates bakes too, via the texture version stored
/// in the bake header (rev2 §2.11.4).
pub const BAKE_CACHE_FORMAT_VERSION: u32 = 1;

/// Fixed entry-header size in bytes (rev2 §1.3).
pub const HEADER_SIZE: usize = 128;

/// Entry-header magic (offset 0).
pub const HEADER_MAGIC: [u8; 4] = *b"DOVC";

/// Entry-type tags (header offset 8, key-bytes offset 0).
pub const ENTRY_TYPE_TEXTURE: u8 = 0x01;
pub const ENTRY_TYPE_BAKE: u8 = 0x02;

/// Variant tags (key-bytes offset 1).
pub const VARIANT_COLOR: u8 = 0x01;
pub const VARIANT_NORMAL: u8 = 0x02;
pub const VARIANT_BAKE: u8 = 0x01;

/// xxhash64 seed for persistent hashes (part of the format:
/// changing it changes every key hash and therefore every
/// filename, which requires a format-version bump).
pub const KEY_HASH_SEED: u64 = 0;

/// Per-entry payload cap (rev2 §2.5 step 5): 128 MiB. The
/// largest real texture is an 85.3 MB 4096² RGBA8 mip chain, so
/// 128 MiB leaves headroom while bounding any single allocation
/// a corrupt header could request.
pub const MAX_ENTRY_BYTES: u64 = 128 * 1024 * 1024;

/// Bake payload size in bytes: exactly 1024² RGBA8
/// (`BAKE_SIZE = 1024`, `vtxt.rs:35`), single mip level.
pub const BAKE_PAYLOAD_BYTES: u64 = 1024 * 1024 * 4;

/// Free-space guard floor (rev2 §2.10, owner §2B): never write
/// if doing so would leave less than 2 GB free, or less than
/// 10% of the volume free, whichever is greater.
pub const FREE_SPACE_FLOOR_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// xxhash64 of `data` with the format seed (0). The single hash
/// primitive for the whole module: key hashes, source hashes,
/// and payload hashes all use it.
pub fn hash64(data: &[u8]) -> u64 {
    twox_hash::XxHash64::oneshot(KEY_HASH_SEED, data)
}

/// The kind of entry a header describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    Texture,
    Bake,
}

impl EntryType {
    pub fn tag(self) -> u8 {
        match self {
            EntryType::Texture => ENTRY_TYPE_TEXTURE,
            EntryType::Bake => ENTRY_TYPE_BAKE,
        }
    }

    pub fn from_tag(tag: u8) -> Option<EntryType> {
        match tag {
            ENTRY_TYPE_TEXTURE => Some(EntryType::Texture),
            ENTRY_TYPE_BAKE => Some(EntryType::Bake),
            _ => None,
        }
    }
}

/// The pixel format of a cached payload (header offset 60).
/// The decoders produce exactly two formats: sRGB for color
/// textures (and bakes), linear for normal maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// `TextureFormat::Rgba8UnormSrgb`.
    Srgb,
    /// `TextureFormat::Rgba8Unorm`.
    Linear,
}

impl PixelFormat {
    pub fn code(self) -> u32 {
        match self {
            PixelFormat::Srgb => 0,
            PixelFormat::Linear => 1,
        }
    }

    pub fn from_code(code: u32) -> Option<PixelFormat> {
        match code {
            0 => Some(PixelFormat::Srgb),
            1 => Some(PixelFormat::Linear),
            _ => None,
        }
    }
}

/// One entry's fixed 128-byte header (rev2 §1.3, all integers
/// little-endian). The reserved fields are written zero and
/// ignored on read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryHeader {
    /// Format version the entry was written with
    /// (`TEXTURE_CACHE_FORMAT_VERSION` or
    /// `BAKE_CACHE_FORMAT_VERSION`, per entry type).
    pub version: u32,
    pub entry_type: EntryType,
    /// xxhash64 of the §2.2 key bytes, seed 0.
    pub key_hash: u64,
    /// xxhash64 of the source DDS bytes read today (texture
    /// entries) or the combined source hash (bake entries).
    pub source_hash: u64,
    /// Texture entries with a gradient: xxhash64 of the
    /// gradient DDS bytes. 0 when no gradient; bake entries: 0.
    pub gradient_hash: u64,
    /// xxhash64 of the stored payload bytes.
    pub payload_hash: u64,
    /// Bake entries: `TEXTURE_CACHE_FORMAT_VERSION` at bake
    /// time (rev2 §2.11.4 — the correction-2 coupling).
    /// Texture entries: 0 (their version is `version`).
    pub texture_version: u32,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub format: PixelFormat,
    /// Payload byte length (must equal the computed mip-chain
    /// size for textures, exactly 4,194,304 for bakes).
    pub data_length: u64,
}

impl EntryHeader {
    /// Serialize to the fixed 128-byte layout. Reserved fields
    /// are zero.
    pub fn to_bytes(&self) -> [u8; HEADER_SIZE] {
        let mut out = [0u8; HEADER_SIZE];
        out[0..4].copy_from_slice(&HEADER_MAGIC);
        out[4..8].copy_from_slice(&self.version.to_le_bytes());
        out[8] = self.entry_type.tag();
        // 9..12 reserved (zero).
        out[12..20].copy_from_slice(&self.key_hash.to_le_bytes());
        out[20..28].copy_from_slice(&self.source_hash.to_le_bytes());
        out[28..36].copy_from_slice(&self.gradient_hash.to_le_bytes());
        out[36..44].copy_from_slice(&self.payload_hash.to_le_bytes());
        out[44..48].copy_from_slice(&self.texture_version.to_le_bytes());
        out[48..52].copy_from_slice(&self.width.to_le_bytes());
        out[52..56].copy_from_slice(&self.height.to_le_bytes());
        out[56..60].copy_from_slice(&self.levels.to_le_bytes());
        out[60..64].copy_from_slice(&self.format.code().to_le_bytes());
        out[64..72].copy_from_slice(&self.data_length.to_le_bytes());
        // 72..128 reserved (zero).
        out
    }

    /// Parse the fixed 128-byte layout. Returns `None` on a
    /// short buffer, a bad magic, an unknown entry-type tag, or
    /// an unknown format code. Version, dimension, and length
    /// validation happen in the read path (rev2 §2.5), where
    /// the expected values and the file size are available —
    /// not here, so tests can construct headers at other
    /// versions and read them through a cache at the current
    /// version (T8, T18).
    pub fn from_bytes(bytes: &[u8]) -> Option<EntryHeader> {
        let bytes = bytes.get(..HEADER_SIZE)?;
        if bytes.get(..4)? != HEADER_MAGIC {
            return None;
        }
        let u32_at = |off: usize| -> Option<u32> {
            bytes
                .get(off..off + 4)?
                .try_into()
                .ok()
                .map(u32::from_le_bytes)
        };
        let u64_at = |off: usize| -> Option<u64> {
            bytes
                .get(off..off + 8)?
                .try_into()
                .ok()
                .map(u64::from_le_bytes)
        };
        Some(EntryHeader {
            version: u32_at(4)?,
            entry_type: EntryType::from_tag(*bytes.get(8)?)?,
            key_hash: u64_at(12)?,
            source_hash: u64_at(20)?,
            gradient_hash: u64_at(28)?,
            payload_hash: u64_at(36)?,
            texture_version: u32_at(44)?,
            width: u32_at(48)?,
            height: u32_at(52)?,
            levels: u32_at(56)?,
            format: PixelFormat::from_code(u32_at(60)?)?,
            data_length: u64_at(64)?,
        })
    }
}

// ---------------------------------------------------------------------------
// Deterministic key serialization (rev2 §2.2)
// ---------------------------------------------------------------------------

/// Append a length-prefixed UTF-8 path to the key bytes:
/// `length (u32 LE, byte count) || UTF-8 bytes`. The path is
/// normalized defensively (`assets::normalize` is idempotent,
/// so normalizing an already-normalized path is a no-op).
fn push_path(out: &mut Vec<u8>, path: &str) {
    let normalized = crate::assets::normalize(path);
    let bytes = normalized.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Append an optional path: a presence byte (0x00 absent,
/// 0x01 present) followed by the length-prefixed bytes when
/// present.
fn push_opt_path(out: &mut Vec<u8>, path: Option<&str>) {
    match path {
        Some(p) => {
            out.push(0x01);
            push_path(out, p);
        }
        None => out.push(0x00),
    }
}

/// Serialize a `TextureKey` to its deterministic key bytes
/// (rev2 §2.2). The layout is fixed by the plan's table — field
/// order, widths, and byte order are pinned here, not by the
/// toolchain — and the golden test (T19) is the executable
/// specification: any change to this function fails it.
pub fn texture_key_bytes(key: &crate::texdecode::TextureKey) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(ENTRY_TYPE_TEXTURE);
    match key {
        crate::texdecode::TextureKey::Color {
            diffuse,
            gradient,
            palette_color,
            palette_alpha,
        } => {
            out.push(VARIANT_COLOR);
            push_path(&mut out, diffuse);
            match gradient {
                Some(g) => {
                    out.push(0x01);
                    push_path(&mut out, g);
                }
                None => out.push(0x00),
            }
            out.push(u8::from(*palette_color));
            out.push(u8::from(*palette_alpha));
        }
        crate::texdecode::TextureKey::Normal { path } => {
            out.push(VARIANT_NORMAL);
            push_path(&mut out, path);
        }
    }
    out
}

/// One bake layer's contribution to the bake identity (rev2
/// §2.2): the layer's texture, quadrant, index, opacity grid,
/// and resolved diffuse path. The opacity grid is the parsed
/// f32 bits — a parse change that alters the bits invalidates
/// the bake (a re-bake, never a wrong bake).
#[derive(Debug, Clone)]
pub struct BakeLayerKey {
    pub ltex: u32,
    pub quadrant: u8,
    pub layer: u16,
    pub opacity: [f32; crate::land::QUADRANT_SIZE * crate::land::QUADRANT_SIZE],
    pub diffuse: Option<String>,
}

/// A terrain bake's lookup identity (rev2 §2.11.4): the grid
/// coordinates, the base texture, and the layers in blend
/// order. `LandData` carries NO form ID (`land.rs:86`), so the
/// identity is grid + parsed layer data + texture paths — which
/// is the stronger identity anyway (a mod editing a cell's
/// layers produces a different key). Heights, colors, and
/// normals are NOT in the identity: the bake output is a
/// texture, and it depends only on the layer data + the
/// texture pixels, not on the terrain geometry.
#[derive(Debug, Clone)]
pub struct BakeIdentity {
    pub grid: (i32, i32),
    pub base_ltex: Option<u32>,
    pub base_diffuse: Option<String>,
    /// In blend order: quadrant-major, ascending layer within
    /// each quadrant — the order `bake_terrain_texture` blends
    /// in. Built by [`BakeIdentity::from_land`], which
    /// canonicalizes `LandData::layers` (file order) into this
    /// order.
    pub layers: Vec<BakeLayerKey>,
}

impl BakeIdentity {
    /// Build the bake identity from a `LandData`: the grid, the
    /// base texture, and the layers canonicalized into blend
    /// order (sort by (quadrant, layer) — a stable sort, so
    /// ties keep file order, exactly as the bake's
    /// group-by-quadrant + sort-by-layer does for real data,
    /// where quadrants are 0–3). ALL layers are included,
    /// including ones with no diffuse or an undecodable
    /// texture: a layer that does not blend still belongs in
    /// the identity (excluding it would let a layer edit share
    /// a key with the unedited cell). Whether a layer's texture
    /// actually blended is covered by the combined source hash
    /// (rev2 §2.11.4), not by the key.
    pub fn from_land(land: &crate::land::LandData) -> BakeIdentity {
        let mut layers: Vec<BakeLayerKey> = land
            .layers
            .iter()
            .map(|l| BakeLayerKey {
                ltex: l.ltex,
                quadrant: l.quadrant,
                layer: l.layer,
                opacity: l.opacity,
                diffuse: l.diffuse.clone(),
            })
            .collect();
        // Stable sort: ties (same quadrant, same layer) keep
        // file order, matching the bake's stable sort.
        layers.sort_by_key(|l| (l.quadrant, l.layer));
        BakeIdentity {
            grid: land.grid,
            base_ltex: land.base_ltex,
            base_diffuse: land.base_diffuse.clone(),
            layers,
        }
    }
}

/// Serialize a `BakeIdentity` to its deterministic key bytes
/// (rev2 §2.2). Same pinning rule as [`texture_key_bytes`]:
/// the golden test (T19) is the executable specification.
pub fn bake_key_bytes(identity: &BakeIdentity) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(ENTRY_TYPE_BAKE);
    out.push(VARIANT_BAKE);
    out.extend_from_slice(&identity.grid.0.to_le_bytes());
    out.extend_from_slice(&identity.grid.1.to_le_bytes());
    match identity.base_ltex {
        Some(ltex) => {
            out.push(0x01);
            out.extend_from_slice(&ltex.to_le_bytes());
        }
        None => out.push(0x00),
    }
    push_opt_path(&mut out, identity.base_diffuse.as_deref());
    out.extend_from_slice(&(identity.layers.len() as u32).to_le_bytes());
    for layer in &identity.layers {
        out.extend_from_slice(&layer.ltex.to_le_bytes());
        out.push(layer.quadrant);
        out.extend_from_slice(&layer.layer.to_le_bytes());
        for f in layer.opacity {
            out.extend_from_slice(&f.to_bits().to_le_bytes());
        }
        push_opt_path(&mut out, layer.diffuse.as_deref());
    }
    out
}

/// The key hash: xxhash64 of the key bytes, seed 0. Stored in
/// the entry header (offset 12) and verified on read — the
/// stored key hash must equal the requested key's hash. The
/// flags are part of the key bytes, so the key-hash
/// verification IS the flag verification (rev2 §2.11.1).
pub fn key_hash(key_bytes: &[u8]) -> u64 {
    hash64(key_bytes)
}

/// The entry's path relative to the cache directory, from the
/// key hash (rev2 §1.3): lowercase hex of the hash, 16
/// characters, zero-padded, under a two-level directory — the
/// first 2 hex characters as the directory, the remaining 14
/// as the filename. No extension — the magic identifies the
/// file. Example: `0xab12cd34ef567890` → `ab/12cd34ef567890`.
pub fn entry_relative_path(key_hash: u64) -> PathBuf {
    let hex = format!("{key_hash:016x}");
    PathBuf::from(&hex[..2]).join(&hex[2..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hash primitive is the canonical xxhash64: the
    /// standard xxHash test vectors (seed 0) must reproduce
    /// exactly. If this fails, the crate is not the xxhash64
    /// the format pins, and the golden hashes below are
    /// meaningless.
    #[test]
    fn xxhash64_matches_canonical_vectors() {
        assert_eq!(hash64(b""), 0xEF46DB3751D8E999);
        assert_eq!(hash64(b"a"), 0xD24EC4F1A98C6E5B);
        assert_eq!(hash64(b"abc"), 0x44BC2CF5AD770999);
    }

    #[test]
    fn header_roundtrip_preserves_every_field() {
        let header = EntryHeader {
            version: TEXTURE_CACHE_FORMAT_VERSION,
            entry_type: EntryType::Texture,
            key_hash: 0xab12cd34ef567890,
            source_hash: 0x1111222233334444,
            gradient_hash: 0x5555666677778888,
            payload_hash: 0x9999aaaabbbbcccc,
            texture_version: 0,
            width: 4096,
            height: 4096,
            levels: 13,
            format: PixelFormat::Srgb,
            data_length: 89_478_244,
        };
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), HEADER_SIZE);
        assert_eq!(&bytes[0..4], b"DOVC");
        // Reserved fields are zero.
        assert_eq!(&bytes[9..12], &[0, 0, 0]);
        assert!(bytes[72..128].iter().all(|b| *b == 0));
        let parsed = EntryHeader::from_bytes(&bytes).expect("parse the header back");
        assert_eq!(parsed, header);
    }

    #[test]
    fn header_parse_rejects_bad_magic_and_tags() {
        let header = EntryHeader {
            version: 1,
            entry_type: EntryType::Bake,
            key_hash: 0,
            source_hash: 0,
            gradient_hash: 0,
            payload_hash: 0,
            texture_version: 1,
            width: 1024,
            height: 1024,
            levels: 1,
            format: PixelFormat::Srgb,
            data_length: BAKE_PAYLOAD_BYTES,
        };
        let mut bytes = header.to_bytes();
        // Short buffer.
        assert!(EntryHeader::from_bytes(&bytes[..100]).is_none());
        // Bad magic.
        bytes[0] = b'X';
        assert!(EntryHeader::from_bytes(&bytes).is_none());
        bytes[0] = b'D';
        // Unknown entry-type tag.
        bytes[8] = 0x07;
        assert!(EntryHeader::from_bytes(&bytes).is_none());
        bytes[8] = ENTRY_TYPE_BAKE;
        // Unknown format code.
        bytes[60] = 0x09;
        assert!(EntryHeader::from_bytes(&bytes).is_none());
        bytes[60] = 0x00;
        assert!(EntryHeader::from_bytes(&bytes).is_some());
    }

    #[test]
    fn entry_path_matches_plan_example() {
        assert_eq!(
            entry_relative_path(0xab12cd34ef567890),
            PathBuf::from("ab").join("12cd34ef567890")
        );
        // Zero-padded to 16 hex characters.
        assert_eq!(
            entry_relative_path(0x1),
            PathBuf::from("00").join("00000000000001")
        );
    }

    /// T19 `key_serialization_golden_vector` (rev2 §2.2, §2.13): the
    /// key encoding's executable specification. A fixed `TextureKey::Color`
    /// and a fixed bake identity serialize to EXACT key bytes, an EXACT
    /// key hash, and an EXACT entry filename. Any change to the encoding
    /// — field order, tag values, length-prefix width, seed — fails this
    /// test. The literals were hand-verified against the §2.2 table
    /// (texture: 84 bytes; diffuse len 33, gradient len 38; bake: 1251
    /// bytes; grid (5,-11), base_ltex 0x123, layer ltex 0x456).
    ///
    /// The bake's 288 zero opacity floats are expressed as a `[0u8; 1152]`
    /// fill rather than 1,152 literal zeros; the full byte sequence is
    /// still asserted exactly, and the 64-bit key-hash literal pins every
    /// byte. Never edit a golden literal without a format-version bump
    /// (§2.2).
    #[test]
    fn key_serialization_golden_vector() {
        // --- Texture key ---
        let key = crate::texdecode::TextureKey::color(
            "textures/armor/iron/ironarmor.dds",
            Some("textures/effects/gradfireexplosion.dds"),
            true,
            false,
        );
        let expected_texture_bytes: [u8; 84] = [
            1, 1, // entry tag 0x01 (texture), variant tag 0x01 (Color)
            33, 0, 0, 0, // diffuse_len
            // "textures/armor/iron/ironarmor.dds"
            116, 101, 120, 116, 117, 114, 101, 115, 47, 97, 114, 109, 111, 114, 47, 105,
            114, 111, 110, 47, 105, 114, 111, 110, 97, 114, 109, 111, 114, 46, 100, 100,
            115, 1, // gradient_present
            38, 0, 0, 0, // gradient_len
            // "textures/effects/gradfireexplosion.dds"
            116, 101, 120, 116, 117, 114, 101, 115, 47, 101, 102, 102, 101, 99, 116, 115,
            47, 103, 114, 97, 100, 102, 105, 114, 101, 101, 120, 112, 108, 111, 115, 105,
            111, 110, 46, 100, 100, 115, 1, 0, // palette_color, palette_alpha
        ];
        let bytes = texture_key_bytes(&key);
        assert_eq!(bytes.len(), 84);
        assert_eq!(bytes, expected_texture_bytes);
        let hash = key_hash(&bytes);
        assert_eq!(hash, 0xf804792722597e52);
        assert_eq!(
            entry_relative_path(hash),
            PathBuf::from("f8").join("04792722597e52")
        );

        // --- Bake key ---
        let mut opacity = [0.0f32; crate::land::QUADRANT_SIZE * crate::land::QUADRANT_SIZE];
        opacity[0] = 1.0;
        let identity = BakeIdentity {
            grid: (5, -11),
            base_ltex: Some(0x00000123),
            base_diffuse: Some("textures/landscape/dirt02.dds".to_string()),
            layers: vec![BakeLayerKey {
                ltex: 0x00000456,
                quadrant: 0,
                layer: 0,
                opacity,
                diffuse: Some("textures/landscape/grass02.dds".to_string()),
            }],
        };
        let mut expected_bake_bytes: Vec<u8> = Vec::with_capacity(1251);
        expected_bake_bytes.extend_from_slice(&[
            2, 1, // entry tag 0x02 (bake), variant tag 0x01
            5, 0, 0, 0, // grid_x
            245, 255, 255, 255, // grid_y (-11)
            1, // base_ltex_present
            35, 1, 0, 0, // base_ltex 0x123
            1, // base_diffuse_present
            29, 0, 0, 0, // base_diffuse_len
            // "textures/landscape/dirt02.dds"
            116, 101, 120, 116, 117, 114, 101, 115, 47, 108, 97, 110, 100, 115, 99, 97,
            112, 101, 47, 100, 105, 114, 116, 48, 50, 46, 100, 100, 115, 1, 0, 0, 0, // layer_count
            86, 4, 0, 0, // ltex 0x456
            0, // quadrant
            0, 0, // layer
        ]);
        // opacity grid: opacity[0] = 1.0f32 (bits 0x3F800000), rest 0.0.
        expected_bake_bytes.extend_from_slice(&[0, 0, 128, 63]);
        expected_bake_bytes.extend_from_slice(&[0u8; 1152]);
        expected_bake_bytes.extend_from_slice(&[
            1, // diffuse_present
            30, 0, 0, 0, // diffuse_len
            // "textures/landscape/grass02.dds"
            116, 101, 120, 116, 117, 114, 101, 115, 47, 108, 97, 110, 100, 115, 99, 97,
            112, 101, 47, 103, 114, 97, 115, 115, 48, 50, 46, 100, 100, 115,
        ]);
        let bbytes = bake_key_bytes(&identity);
        assert_eq!(bbytes.len(), 1251);
        assert_eq!(bbytes, expected_bake_bytes);
        let bhash = key_hash(&bbytes);
        assert_eq!(bhash, 0xb0536bb1613eb974);
        assert_eq!(
            entry_relative_path(bhash),
            PathBuf::from("b0").join("536bb1613eb974")
        );
    }
}
