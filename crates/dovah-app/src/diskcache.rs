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
//!   invalidation. Bump [`FACETINT_CACHE_FORMAT_VERSION`] on
//!   any change to the facetint entry's stored representation
//!   (the payload contract or header semantics); the
//!   composite's content itself is keyed by facetint.rs's own
//!   model version inside the key bytes, and the §2.11.4
//!   coupling applies to facetint entries the same way (the
//!   composite is built from decoded mask textures).
//! - **Best-effort I/O (rev2 §2.7).** Every cache failure
//!   degrades to today's behavior (decode as today). There is
//!   no cache failure mode that changes what the player sees,
//!   hangs a build, or crashes the app. The worst case for any
//!   cache failure is today's performance.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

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

/// Format version of facetint entries (the G5 composite's
/// dedicated type, §193). Starts at 1. The composite's CONTENT
/// is keyed by facetint.rs's own model version inside the key
/// bytes; this version covers the stored representation — the
/// payload contract (single-level RGBA8 at the entry's own
/// dims) and the header semantics. Like bakes, facetint
/// entries store the texture version at write time, so a
/// decoder change invalidates them too (rev2 §2.11.4).
pub const FACETINT_CACHE_FORMAT_VERSION: u32 = 1;

/// Fixed entry-header size in bytes (rev2 §1.3).
pub const HEADER_SIZE: usize = 128;

/// Entry-header magic (offset 0).
pub const HEADER_MAGIC: [u8; 4] = *b"DOVC";

/// Entry-type tags (header offset 8, key-bytes offset 0).
pub const ENTRY_TYPE_TEXTURE: u8 = 0x01;
pub const ENTRY_TYPE_BAKE: u8 = 0x02;
pub const ENTRY_TYPE_FACETINT: u8 = 0x03;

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
/// (`BAKE_SIZE = 1024`, `vtxt.rs:35`), single mip level. This
/// IS the `EntryType::Bake` validation rule — a bake payload
/// is the terrain bake's exact output, nothing else.
pub const BAKE_PAYLOAD_BYTES: u64 = 1024 * 1024 * 4;

/// A facetint entry's payload size in bytes at its own dims:
/// single-level RGBA8 (the G5 composite is 512²). (§193: the
/// dedicated Facetint type carries the size-aware rule the
/// Bake type briefly held under the size-aware fix in
/// 1adfae7 — Bake demanded the terrain bake's exact 1024²
/// payload, which refused the 512² facetint composite on
/// write and rejected it on read, so the facetint disk tier
/// could never hit until it got a type of its own.)
fn facetint_payload_bytes(width: u32, height: u32) -> u64 {
    width as u64 * height as u64 * 4
}

/// Free-space guard floor MINIMUM (rev2 §2.10, owner §2B):
/// the floor never drops below 2 GiB. It is the minimum term
/// of the C1 floor formula — see `guard_floor_bytes`.
pub const FREE_SPACE_FLOOR_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Free-space guard floor CAP (C1, §122): the percentage term
/// of the floor never exceeds 4 GiB. Dylan's C1 formula is
/// `max(2 GiB, min(total / 10, 4 GiB))` — the uncapped 10%
/// term demanded 49.3 GB free on the phone's 492.9 GB volume
/// to protect an 8 GiB cache, and the v0.4.32 run (vxab,
/// §124) refused all 254 writes with ~44.7 GB actually free
/// and reserved = 0 on every rejection.
pub const FREE_SPACE_FLOOR_CAP_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// The free-space guard floor for a volume of `total` bytes
/// (C1, §122): `max(2 GiB, min(total / 10, 4 GiB))`. The
/// SINGLE computation of the floor: the guard decision
/// (`free_space_guard_allows`), the cache-open volume line,
/// and every C0 decision record all call this, so the
/// decision and the logged floor can never disagree.
fn guard_floor_bytes(total: u64) -> u64 {
    FREE_SPACE_FLOOR_BYTES.max((total / 10).min(FREE_SPACE_FLOOR_CAP_BYTES))
}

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
    /// The G5 facetint composite's dedicated type (§193): a
    /// single-level RGBA8 image at its own dims, produced by
    /// facetint.rs — NOT the terrain bake, and never validated
    /// against the bake's exact-1024² contract.
    Facetint,
}

impl EntryType {
    pub fn tag(self) -> u8 {
        match self {
            EntryType::Texture => ENTRY_TYPE_TEXTURE,
            EntryType::Bake => ENTRY_TYPE_BAKE,
            EntryType::Facetint => ENTRY_TYPE_FACETINT,
        }
    }

    pub fn from_tag(tag: u8) -> Option<EntryType> {
        match tag {
            ENTRY_TYPE_TEXTURE => Some(EntryType::Texture),
            ENTRY_TYPE_BAKE => Some(EntryType::Bake),
            ENTRY_TYPE_FACETINT => Some(EntryType::Facetint),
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
    /// size for textures, exactly 4,194,304 for bakes, and
    /// width × height × 4 for facetints).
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

/// The bake combined source hash (rev2 §2.11.4): xxhash64 over
/// the concatenation of the per-texture source hashes (each u64
/// little-endian) in blend order — base first, then the layers
/// that actually blended, quadrant-major ascending layer. Stored
/// in the bake header's `source_hash` field (offset 20).
pub fn combined_source_hash(source_hashes: &[u64]) -> u64 {
    let mut bytes = Vec::with_capacity(source_hashes.len() * 8);
    for h in source_hashes {
        bytes.extend_from_slice(&h.to_le_bytes());
    }
    hash64(&bytes)
}

// ---------------------------------------------------------------------------
// Free-space guard (rev2 §2.10) + length validation (rev2 §2.5)
// ---------------------------------------------------------------------------

/// Dimension bounds for the §2.5 length validation: width and
/// height in [1, 16384] (above any real Skyrim texture — the
/// largest is 4096² — with headroom), mip levels in [1, 15].
pub const MAX_TEXTURE_DIMENSION: u32 = 16384;
pub const MAX_MIP_LEVELS: u32 = 15;

/// The free-space guard decision, pure (rev2 §2.10, T11): given
/// the volume's free and total bytes and the entry size, may we
/// write? Refuses when writing would leave less than the guard
/// floor free — C1 (§122): max(2 GiB, min(10% of the volume,
/// 4 GiB)), computed by `guard_floor_bytes`. The caller passes
/// the EFFECTIVE free space (filesystem free minus outstanding
/// reservations, §2.12) — this function decides on the numbers
/// it is given.
pub fn free_space_guard_allows(free_bytes: u64, total_bytes: u64, size: u64) -> bool {
    let floor = guard_floor_bytes(total_bytes);
    match free_bytes.checked_sub(size) {
        Some(remaining) => remaining >= floor,
        None => false,
    }
}

/// Free + total bytes of the volume holding `path`, via statvfs
/// (Unix only). `None` when the volume cannot be measured — the
/// caller fails CLOSED (no writes, §2.10). Free is `f_bavail`
/// (available to an unprivileged process), not `f_bfree`.
#[cfg(unix)]
fn volume_free_space(path: &Path) -> Option<(u64, u64)> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let ret = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if ret != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    let free = (stat.f_bavail as u64).saturating_mul(block);
    let total = (stat.f_blocks as u64).saturating_mul(block);
    Some((free, total))
}

/// Non-Unix targets cannot measure free space — fail closed
/// (§2.10). The engine targets Android + Linux only, so this is
/// documentation, not a live path.
#[cfg(not(unix))]
fn volume_free_space(_path: &Path) -> Option<(u64, u64)> {
    None
}

/// The expected payload size of a texture entry's mip chain
/// (rev2 §2.5 step 4): Σ max(1, w>>l) × max(1, h>>l) × 4.
/// Checked arithmetic throughout — a corrupt header must not
/// overflow the size computation (§2.8). Returns `None` on
/// overflow (the caller treats it as a failed check).
fn mip_chain_size(width: u32, height: u32, levels: u32) -> Option<u64> {
    let mut total: u64 = 0;
    for level in 0..levels {
        let w = width.checked_shr(level).unwrap_or(0).max(1) as u64;
        let h = height.checked_shr(level).unwrap_or(0).max(1) as u64;
        total = total
            .checked_add(w.checked_mul(h)?.checked_mul(4)?)?;
    }
    Some(total)
}

// ---------------------------------------------------------------------------
// DiskCache core (rev2 §2.1, §2.3–§2.10, §2.12)
// ---------------------------------------------------------------------------

/// Counters for the `disk cache:` log line (rev2 §3.3) and the
/// A/B: hits, misses, writes, evictions, bytes moved, and the
/// corruption/invalidation events. Cumulative per process — the
/// build-done line snapshots the delta per scene build
/// (package 5). `bytes_saved` is the payload bytes served on
/// hits that would otherwise have been decoded (equal to
/// `bytes_read` — kept separate per §2.12's stats shape).
#[derive(Debug, Default, Clone, Copy)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub writes: u64,
    pub write_failures: u64,
    pub evictions: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
    pub bytes_saved: u64,
    pub corrupt: u64,
    pub stale: u64,
    /// C0 (§122): the per-entry-type split of `hits`/`misses`.
    /// The combined counters cannot separate texture lookups
    /// from terrain-bake lookups (both go through `read`); the
    /// split can. Incremented alongside the combined counters
    /// at every site in `read` — `hits == texture_hits +
    /// bake_hits + facetint_hits` and `misses ==
    /// texture_misses + bake_misses + facetint_misses` hold at
    /// all times. Instrumentation only: no decision reads
    /// these.
    pub texture_hits: u64,
    pub texture_misses: u64,
    pub bake_hits: u64,
    pub bake_misses: u64,
    pub facetint_hits: u64,
    pub facetint_misses: u64,
}

impl CacheStats {
    /// Count one read hit, combined and per-type (C0, §122).
    fn note_hit(&mut self, entry_type: EntryType) {
        self.hits += 1;
        match entry_type {
            EntryType::Texture => self.texture_hits += 1,
            EntryType::Bake => self.bake_hits += 1,
            EntryType::Facetint => self.facetint_hits += 1,
        }
    }

    /// Count one read miss, combined and per-type (C0, §122).
    fn note_miss(&mut self, entry_type: EntryType) {
        self.misses += 1;
        match entry_type {
            EntryType::Texture => self.texture_misses += 1,
            EntryType::Bake => self.bake_misses += 1,
            EntryType::Facetint => self.facetint_misses += 1,
        }
    }
}

/// What a cache read expects the entry to be (rev2 §2.1, §2.4).
/// The key bytes identify the entry; these fields verify its
/// validity — the two mechanisms are independent and both must
/// pass. `texture_version` is NOT carried here: the bake
/// coupling check (§2.11.4) compares the stored texture version
/// against the cache's own current version, loaded by the read
/// path itself.
pub struct EntryExpectation {
    pub entry_type: EntryType,
    pub key_hash: u64,
    /// xxhash64 of the source DDS bytes read today (texture
    /// entries) or the combined source hash (bake and facetint
    /// entries).
    pub source_hash: u64,
    /// Texture entries with a gradient: xxhash64 of the
    /// gradient DDS bytes. 0 when no gradient; bake and
    /// facetint entries: 0.
    pub gradient_hash: u64,
}

/// A cache hit: the validated payload plus the header's
/// geometry, ready for the caller to construct an `Image`
/// through `convert::image_from_rgba_mips` (§1.2 — the sampler
/// is applied fresh at construction, never stored).
pub struct CachedEntry {
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

/// Everything a cache write needs, except the payload hash
/// (computed by the write path) and the format version (the
/// cache's current version for the entry type, at write time).
pub struct EntryWrite<'a> {
    pub entry_type: EntryType,
    pub key_hash: u64,
    pub source_hash: u64,
    pub gradient_hash: u64,
    /// Bake and facetint entries: the
    /// `TEXTURE_CACHE_FORMAT_VERSION` current at bake time
    /// (rev2 §2.11.4). Texture entries: ignored (their version
    /// is the header version).
    pub texture_version: u32,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub format: PixelFormat,
    /// The exact decoded bytes to store (the `Image.data` bytes
    /// for textures, the 1024² RGBA8 bake for bakes, the
    /// composite's RGBA8 image for facetints). Borrowed — the
    /// write copies them into the entry file; the caller keeps
    /// its image.
    pub payload: &'a [u8],
}

/// Whether a map entry is a finished entry or a write in
/// flight. An `InFlight` entry is never evicted (§2.12) and
/// never read (§2.9 — a concurrent reader treats it as a miss
/// and never touches its file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryState {
    InFlight,
    Present,
}

/// Per-entry metadata in the accounting map (rev2 §2.12):
/// the file size (header + payload — the budget accounts disk
/// usage, not payload alone), the last-access clock value (the
/// in-memory LRU clock; no per-hit file write), and the state.
/// The entry's version lives only in its file header — the map
/// never needs it (the read path checks the header; the startup
/// sweep checks it while rebuilding the map).
#[derive(Debug, Clone)]
struct EntryMeta {
    size: u64,
    last_access: u64,
    state: EntryState,
}

/// The accounting state (rev2 §2.12): counters, the entry map,
/// and the LRU clock — and nothing else. Guarded by one Mutex;
/// no entry-data I/O ever happens while it is held.
struct Accounting {
    /// Bytes currently accounted: written entries + outstanding
    /// reservations.
    accounted_bytes: u64,
    /// Bytes reserved by writers that have not yet finished
    /// writing.
    reserved_bytes: u64,
    /// Per-entry metadata: key hash → (size, last-access, state).
    entries: HashMap<u64, EntryMeta>,
    /// Monotonic counter incremented on every hit and every
    /// commit (the LRU clock).
    access_clock: u64,
    /// Counters for the log line (§3.3).
    stats: CacheStats,
    /// Test-only free-space stub (T22): when set, `reserve`
    /// uses these (free, total) figures instead of calling
    /// statvfs. Always `None` in production.
    free_space_override: Option<(u64, u64)>,
}

/// A budget reservation (rev2 §2.12): the atomic claim on
/// `size` bytes, granted under the accounting lock. The holder
/// writes the entry with NO lock held, then calls [`commit`](Self::commit)
/// (the entry becomes `Present`) or [`release`](Self::release)
/// (the bytes return to the budget). A dropped reservation
/// releases — a panic between reserve and commit still frees
/// the budget (the worker's `catch_unwind` boundary runs the
/// guard's destructor). A failed write leaks no budget.
pub struct Reservation<'a> {
    cache: &'a DiskCache,
    key_hash: u64,
    size: u64,
    /// The entry this reservation supersedes (an overwrite of
    /// an existing key): restored if the write fails, so a
    /// failed overwrite does not lose the old entry — its file
    /// is untouched until the rename.
    superseded: Option<EntryMeta>,
    consumed: bool,
}

impl<'a> Reservation<'a> {
    /// The write succeeded (temp file fsynced + renamed):
    /// move the entry from `InFlight` to `Present` with the
    /// current access-clock value, and release the reservation
    /// (the bytes stay accounted — they are now a real entry).
    pub fn commit(mut self) {
        self.consumed = true;
        let mut accounting = self
            .cache
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        accounting.reserved_bytes = accounting.reserved_bytes.saturating_sub(self.size);
        accounting.access_clock += 1;
        let clock = accounting.access_clock;
        // Re-insert unconditionally: the InFlight record should
        // be there (nothing removes InFlight entries but
        // commit/release), and re-adding covers the defensive
        // case where it is not — the file is on disk and the
        // bytes are counted either way.
        accounting.entries.insert(
            self.key_hash,
            EntryMeta {
                size: self.size,
                last_access: clock,
                state: EntryState::Present,
            },
        );
        accounting.stats.writes += 1;
        accounting.stats.bytes_written += self.size.saturating_sub(HEADER_SIZE as u64);
    }

    /// The write failed (or the caller is abandoning it):
    /// remove the `InFlight` record, return the bytes to the
    /// budget, and restore a superseded entry, if any.
    pub fn release(mut self) {
        self.consumed = true;
        self.release_inner();
    }

    fn release_inner(&self) {
        let mut accounting = self
            .cache
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(meta) = accounting.entries.get(&self.key_hash) {
            if meta.state == EntryState::InFlight && meta.size == self.size {
                accounting.entries.remove(&self.key_hash);
                accounting.accounted_bytes =
                    accounting.accounted_bytes.saturating_sub(self.size);
                accounting.reserved_bytes =
                    accounting.reserved_bytes.saturating_sub(self.size);
            }
        }
        // A failed overwrite must not lose the old entry: its
        // file was never touched (the rename never ran), so the
        // map entry returns with its old size and LRU position.
        if let Some(old) = &self.superseded {
            accounting.accounted_bytes =
                accounting.accounted_bytes.saturating_add(old.size);
            accounting.entries.insert(self.key_hash, old.clone());
        }
    }
}

impl<'a> Drop for Reservation<'a> {
    fn drop(&mut self) {
        if !self.consumed {
            self.release_inner();
        }
    }
}

/// Why a cache read failed (rev2 §2.4/§2.7): the file is gone,
/// the entry is invalid (and must be deleted), or the file
/// could not be opened for a reason other than absence (miss,
/// no map change — the entry stays counted, the conservative
/// direction).
enum ReadFailure {
    Missing,
    Invalid(InvalidKind),
    Unreadable,
}

/// The two invalid classes, counted separately for the A/B
/// (§3.3): `Corrupt` (the stored bytes are damaged — bad
/// header, bad lengths, bad payload hash, key hash disagreeing
/// with the filename) vs `Stale` (the entry was valid when
/// written but its inputs changed — source hash, version).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InvalidKind {
    Corrupt,
    Stale,
}

/// Why a reservation was refused (C0, §122): the distinct
/// refusal causes the decision path can produce, each with a
/// stable log token. This only NAMES the decision — the
/// decision itself (grant vs refuse, and when) is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReserveRefusal {
    /// The free-space guard refused: effective free minus the
    /// write size would land below the floor (§2.10).
    GuardFloor,
    /// statvfs could not measure the volume — fail closed
    /// (§2.10).
    VolumeUnmeasurable,
    /// The entry alone exceeds the whole disk budget.
    Oversize,
    /// The cache was constructed with a zero budget
    /// (defensive; production always passes a positive one).
    BudgetZero,
    /// Another writer already owns this key (defensive; the
    /// worker dedup makes it unreachable in production).
    KeyInFlight,
    /// Even after evicting everything evictable, the write
    /// does not fit — outstanding reservations hold the
    /// budget.
    BudgetFull,
}

impl ReserveRefusal {
    /// The stable token for the decision log line.
    fn token(self) -> &'static str {
        match self {
            ReserveRefusal::GuardFloor => "guard_floor",
            ReserveRefusal::VolumeUnmeasurable => "volume_unmeasurable",
            ReserveRefusal::Oversize => "oversize",
            ReserveRefusal::BudgetZero => "budget_zero",
            ReserveRefusal::KeyInFlight => "key_in_flight",
            ReserveRefusal::BudgetFull => "budget_full",
        }
    }
}

/// The measured numbers behind one reservation decision
/// (C0, §122): captured under the accounting lock, logged by
/// `reserve` outside it (logging is I/O). The free-space
/// fields are `None` only when the volume could not be
/// measured — the fail-closed path — and then `effective_free`
/// and `floor` are `None` too. Nothing in the decision path
/// reads this record; it exists for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReserveRecord {
    /// The pending write size the decision was about.
    size: u64,
    /// Raw statvfs free bytes (`f_bavail`), when measured.
    free_raw: Option<u64>,
    /// Total volume bytes, when measured.
    total: Option<u64>,
    /// Outstanding reservation bytes at decision time.
    reserved: u64,
    /// `free_raw − reserved` (saturating) — the guard's input.
    effective_free: Option<u64>,
    /// The guard floor for the measured total (C1, §122):
    /// `guard_floor_bytes(total)` = max(2 GiB, min(total / 10,
    /// 4 GiB)).
    floor: Option<u64>,
}

/// The log token for an entry type (C0 decision line, §122).
fn entry_type_token(entry_type: EntryType) -> &'static str {
    match entry_type {
        EntryType::Texture => "texture",
        EntryType::Bake => "bake",
        EntryType::Facetint => "facetint",
    }
}

/// Format an optional byte count for a C0 log line (§122):
/// the number, or `none` when the volume was unmeasurable.
fn opt_u64(value: Option<u64>) -> String {
    value
        .map(|n| n.to_string())
        .unwrap_or_else(|| "none".to_string())
}

/// The outcome of a reservation attempt, decided under the
/// accounting lock and acted on outside it (file deletion and
/// logging are I/O — they never happen while the lock is held).
/// Every variant carries the C0 decision record (§122).
enum ReserveOutcome {
    Granted {
        superseded: Option<EntryMeta>,
        evicted_paths: Vec<PathBuf>,
        record: ReserveRecord,
    },
    /// The free-space guard refused (§2.10) — logged once per
    /// run by the caller.
    GuardTripped { record: ReserveRecord },
    /// Refused for any other reason (over budget, oversize
    /// entry, unmeasurable free space, key already in flight).
    Refused {
        reason: ReserveRefusal,
        record: ReserveRecord,
    },
}

/// The persistent disk cache (rev2 §1.3, §2.1–§2.12): entry
/// read/write with hash verification, versioning, atomic
/// temp-file writes, best-effort I/O, lazy writer-driven LRU
/// eviction, and the free-space guard. All cache I/O lives
/// here; no other module does file I/O for the cache.
///
/// `DiskCache` has no threads of its own and no background
/// writer — eviction runs synchronously at startup and on
/// write, from the calling thread — so there is no shutdown
/// ordering to get wrong. Process exit reclaims everything;
/// the on-disk entries are the persistent state, valid by
/// their hashes whenever the next launch reads them.
pub struct DiskCache {
    /// The cache root (a namespace directory, §2.11.6):
    /// entries live at `<dir>/<2 hex>/<14 hex>`.
    dir: PathBuf,
    /// The disk budget in bytes (a runtime config value,
    /// rev2 §3.1 — never a hardcoded default). 0 means no
    /// writes are ever granted (defensive; the cache is only
    /// constructed with a positive budget in production).
    budget_bytes: u64,
    /// The accounting state (§2.12). The lock guards the
    /// counters, the entry map, and the LRU clock — never
    /// entry-data I/O.
    accounting: Mutex<Accounting>,
    /// The current format versions (rev2 §2.3). Atomics so
    /// tests can simulate a version bump on a shared cache
    /// (T8, T18); production sets them once at construction
    /// from the constants and never changes them.
    texture_version: AtomicU32,
    bake_version: AtomicU32,
    facetint_version: AtomicU32,
    /// Temp-file uniqueness (§2.6): `<hash>.tmp.<thread-id>.
    /// <counter>` — the atomic counter alone guarantees
    /// uniqueness; the thread id is in the name per the plan.
    temp_counter: AtomicU64,
    /// §2.7 logging discipline: a failure class logs at most
    /// once per run — a broken cache dir must not spam the log
    /// with 500 identical lines.
    logged_guard_trip: AtomicBool,
    logged_write_failure: AtomicBool,
}

impl DiskCache {
    /// Open (or create) a cache at `dir` with the given budget.
    /// Runs the startup sweep: rebuilds the entry map from the
    /// directory, deletes orphan temp files, unparseable
    /// headers, misplaced files, and version-mismatched entries
    /// (§2.3), and seeds the LRU order from file mtimes (§2.12).
    /// Never fails: a missing or uncreatable directory yields
    /// an empty cache whose reads miss and whose writes fail
    /// best-effort (§2.7, §2.9).
    pub fn open(dir: PathBuf, budget_bytes: u64) -> DiskCache {
        Self::open_inner(
            dir,
            budget_bytes,
            TEXTURE_CACHE_FORMAT_VERSION,
            BAKE_CACHE_FORMAT_VERSION,
            FACETINT_CACHE_FORMAT_VERSION,
        )
    }

    /// Test-only open at explicit versions (T8, T18): the
    /// startup sweep runs against THESE versions, so a test can
    /// open a cache at version N+1 over entries written at N
    /// and watch the sweep delete them. The facetint version is
    /// the current constant — no test needs to bump it at open
    /// (the in-module sweep test drives `open_inner` directly).
    #[cfg(test)]
    pub fn open_at_versions(
        dir: PathBuf,
        budget_bytes: u64,
        texture_version: u32,
        bake_version: u32,
    ) -> DiskCache {
        Self::open_inner(
            dir,
            budget_bytes,
            texture_version,
            bake_version,
            FACETINT_CACHE_FORMAT_VERSION,
        )
    }

    fn open_inner(
        dir: PathBuf,
        budget_bytes: u64,
        texture_version: u32,
        bake_version: u32,
        facetint_version: u32,
    ) -> DiskCache {
        // Best-effort: a missing directory is a cold cache, not
        // an error (§2.9); a failure here just means reads miss
        // and writes fail until the directory exists.
        let _ = fs::create_dir_all(&dir);
        let cache = DiskCache {
            dir,
            budget_bytes,
            accounting: Mutex::new(Accounting {
                accounted_bytes: 0,
                reserved_bytes: 0,
                entries: HashMap::new(),
                access_clock: 0,
                stats: CacheStats::default(),
                free_space_override: None,
            }),
            texture_version: AtomicU32::new(texture_version),
            bake_version: AtomicU32::new(bake_version),
            facetint_version: AtomicU32::new(facetint_version),
            temp_counter: AtomicU64::new(0),
            logged_guard_trip: AtomicBool::new(false),
            logged_write_failure: AtomicBool::new(false),
        };
        cache.rebuild_manifest();
        // C0 (§122): record the volume the free-space guard
        // will measure — the exact path every reservation
        // passes to `volume_free_space` (this cache dir), the
        // raw (free, total) it measures now, and the floor
        // those numbers imply. One line per cache open
        // (production opens exactly one cache). Purely
        // observational: the measurement feeds nothing.
        match volume_free_space(&cache.dir) {
            Some((free, total)) => crate::startup_log::log(&format!(
                "disk cache: volume path {}, free {} bytes, total {} bytes, guard floor {} bytes",
                cache.dir.display(),
                free,
                total,
                guard_floor_bytes(total)
            )),
            None => crate::startup_log::log(&format!(
                "disk cache: volume path {}, free space unmeasurable — guard will fail closed",
                cache.dir.display()
            )),
        }
        cache
    }

    /// The cache root directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The disk budget in bytes.
    pub fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    /// The current texture format version (§2.3).
    pub fn texture_version(&self) -> u32 {
        self.texture_version.load(Ordering::SeqCst)
    }

    /// The current bake format version (§2.3).
    pub fn bake_version(&self) -> u32 {
        self.bake_version.load(Ordering::SeqCst)
    }

    /// The current facetint format version (§2.3, §193).
    pub fn facetint_version(&self) -> u32 {
        self.facetint_version.load(Ordering::SeqCst)
    }

    /// A snapshot of the counters (§3.3).
    pub fn stats(&self) -> CacheStats {
        self.accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stats
    }

    /// Bytes currently accounted (written entries + outstanding
    /// reservations).
    pub fn accounted_bytes(&self) -> u64 {
        self.accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .accounted_bytes
    }

    /// Entries currently in the map (present + in flight).
    pub fn entry_count(&self) -> usize {
        self.accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Test-only: the (key hash, size) of every Present entry
    /// (T20/T21's map/directory agreement checks).
    #[cfg(test)]
    pub fn present_entries(&self) -> Vec<(u64, u64)> {
        self.accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .filter(|(_, m)| m.state == EntryState::Present)
            .map(|(k, m)| (*k, m.size))
            .collect()
    }

    /// Test-only: bytes held by outstanding reservations
    /// (T21/T22's leak checks).
    #[cfg(test)]
    pub fn reserved_bytes(&self) -> u64 {
        self.accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reserved_bytes
    }

    /// Test-only: simulate a format-version bump on a live cache
    /// (T8's read-path check, T18's decoder bump). Production
    /// never calls this — versions are set at construction.
    #[cfg(test)]
    pub fn set_texture_version(&self, version: u32) {
        self.texture_version.store(version, Ordering::SeqCst);
    }

    /// Test-only: simulate a bake-version bump (T18's converse).
    #[cfg(test)]
    pub fn set_bake_version(&self, version: u32) {
        self.bake_version.store(version, Ordering::SeqCst);
    }

    /// Test-only: stub the free-space source (T22). When set,
    /// `reserve` uses these (free, total) figures instead of
    /// calling statvfs. Always unset in production.
    #[cfg(test)]
    pub fn set_free_space_override(&self, free: u64, total: u64) {
        let mut accounting = self
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        accounting.free_space_override = Some((free, total));
    }

    // -- Startup sweep -------------------------------------------------------

    /// Rebuild the entry map from the directory (the startup
    /// sweep, rev2 §2.3/§2.12): walk the two-level directory,
    /// delete orphan temp files, entries whose headers do not
    /// parse, misplaced files, and version-mismatched entries,
    /// and seed the LRU order from file mtimes (oldest first —
    /// the best available approximation of last use on a cold
    /// start; within a run the in-memory clock is exact).
    fn rebuild_manifest(&self) {
        let mut found: Vec<(u64, u64, SystemTime)> = Vec::new();
        let Ok(root) = fs::read_dir(&self.dir) else {
            return;
        };
        for sub in root.flatten() {
            let Ok(sub_meta) = sub.metadata() else {
                continue;
            };
            if !sub_meta.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(sub.path()) else {
                continue;
            };
            for file in entries.flatten() {
                let name = file.file_name();
                let Some(name_str) = name.to_str() else {
                    continue;
                };
                // Orphan temp file from a kill mid-write (§2.6).
                if name_str.contains(".tmp.") {
                    let _ = fs::remove_file(file.path());
                    continue;
                }
                let path = file.path();
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                if meta.len() < HEADER_SIZE as u64 {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                let mut header_bytes = [0u8; HEADER_SIZE];
                let parsed = (|| -> Option<EntryHeader> {
                    let mut f = File::open(&path).ok()?;
                    f.read_exact(&mut header_bytes).ok()?;
                    EntryHeader::from_bytes(&header_bytes)
                })();
                let Some(header) = parsed else {
                    // Unparseable header — it can never be read
                    // successfully, so delete it rather than
                    // accounting for a ghost.
                    let _ = fs::remove_file(&path);
                    continue;
                };
                // A file in the wrong place (its path does not
                // match its key hash) can never be found by a
                // lookup — delete it.
                let misplaced = match path.strip_prefix(&self.dir) {
                    Ok(rel) => rel != entry_relative_path(header.key_hash).as_path(),
                    Err(_) => true,
                };
                if misplaced {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                // Version mismatch (§2.3): the entry can never
                // become valid again — delete it now, so a
                // version bump rebuilds the cache with no stale
                // files left behind.
                let current = match header.entry_type {
                    EntryType::Texture => self.texture_version(),
                    EntryType::Bake => self.bake_version(),
                    EntryType::Facetint => self.facetint_version(),
                };
                if header.version != current {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                found.push((
                    header.key_hash,
                    meta.len(),
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ));
            }
        }
        found.sort_by_key(|(_, _, mtime)| *mtime);
        let mut accounting = self
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (key_hash, size, _) in found {
            accounting.access_clock += 1;
            let clock = accounting.access_clock;
            accounting.accounted_bytes =
                accounting.accounted_bytes.saturating_add(size);
            accounting.entries.insert(
                key_hash,
                EntryMeta {
                    size,
                    last_access: clock,
                    state: EntryState::Present,
                },
            );
        }
    }

    // -- Read path -----------------------------------------------------------

    /// Look up an entry (rev2 §2.1, §2.4, §2.5): the map lookup
    /// runs under the accounting lock (the LRU bump is the only
    /// mutation on the hit path); the file read and validation
    /// run with NO lock held. Check order (§2.4): (1) header
    /// parses (magic + version + entry type); (2) lengths
    /// validate (§2.5); (3) key hash matches; (4) source hashes
    /// match, and for bake entries the stored texture version
    /// matches the current one (§2.11.4); (5) payload hash
    /// matches. Any failure → miss + delete the entry (a
    /// corrupt entry is never re-read). A concurrent eviction
    /// deleting the file mid-read is a miss (§2.7).
    pub fn read(&self, expected: &EntryExpectation) -> Option<CachedEntry> {
        let lookup = {
            let mut accounting = self
                .accounting
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // Bump the LRU clock first (it advances on misses
            // too — it is only a monotonic ordering counter),
            // then assign it to the hit entry.
            accounting.access_clock += 1;
            let clock = accounting.access_clock;
            match accounting.entries.get_mut(&expected.key_hash) {
                Some(meta) if meta.state == EntryState::Present => {
                    meta.last_access = clock;
                    Some(meta.size)
                }
                _ => {
                    // Absent, or InFlight (a writer owns it —
                    // never touch its file): a miss.
                    accounting.stats.note_miss(expected.entry_type);
                    None
                }
            }
        };
        let Some(recorded_size) = lookup else {
            return None;
        };
        let path = self.dir.join(entry_relative_path(expected.key_hash));
        match self.read_validated(&path, expected) {
            Ok(entry) => {
                let mut accounting = self
                    .accounting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                accounting.stats.note_hit(expected.entry_type);
                accounting.stats.bytes_read += entry.data.len() as u64;
                accounting.stats.bytes_saved += entry.data.len() as u64;
                Some(entry)
            }
            Err(ReadFailure::Missing) => {
                // The file vanished between the map lookup and
                // the read (evicted, purged, or deleted mid-run,
                // §2.9): reconcile the accounting and miss.
                self.forget_entry(expected.key_hash, recorded_size);
                let mut accounting = self
                    .accounting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                accounting.stats.note_miss(expected.entry_type);
                None
            }
            Err(ReadFailure::Invalid(kind)) => {
                self.delete_entry(expected.key_hash, recorded_size);
                let mut accounting = self
                    .accounting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                accounting.stats.note_miss(expected.entry_type);
                match kind {
                    InvalidKind::Corrupt => accounting.stats.corrupt += 1,
                    InvalidKind::Stale => accounting.stats.stale += 1,
                }
                None
            }
            Err(ReadFailure::Unreadable) => {
                // The file exists but could not be opened (e.g.
                // a permissions error): miss, no map change —
                // the entry stays counted, the conservative
                // direction.
                let mut accounting = self
                    .accounting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                accounting.stats.note_miss(expected.entry_type);
                None
            }
        }
    }

    /// Read + validate one entry file, with NO lock held. The
    /// validation sequence is §2.5's, in order, and every check
    /// that can fail does so before any payload allocation: the
    /// allocation size is bounded by both a computed value and
    /// the actual file size, so there is no path from a corrupt
    /// header to a large allocation.
    fn read_validated(
        &self,
        path: &Path,
        expected: &EntryExpectation,
    ) -> Result<CachedEntry, ReadFailure> {
        let mut file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(ReadFailure::Missing);
            }
            Err(_) => return Err(ReadFailure::Unreadable),
        };
        let len = file
            .metadata()
            .map(|m| m.len())
            .map_err(|_| ReadFailure::Unreadable)?;
        // (1) File size check: at least the header.
        if len < HEADER_SIZE as u64 {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        let mut header_bytes = [0u8; HEADER_SIZE];
        file.read_exact(&mut header_bytes)
            .map_err(|_| ReadFailure::Invalid(InvalidKind::Corrupt))?;
        let header = EntryHeader::from_bytes(&header_bytes)
            .ok_or(ReadFailure::Invalid(InvalidKind::Corrupt))?;
        // (1, cont.) Entry type must match the lookup — the
        // filename is key-hash-derived and the key bytes start
        // with the entry tag, so a mismatch means tampering or
        // a collision, not a legitimate entry.
        if header.entry_type != expected.entry_type {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // (1, cont.) Version must match the current version for
        // the entry type (§2.3).
        let current_version = match header.entry_type {
            EntryType::Texture => self.texture_version(),
            EntryType::Bake => self.bake_version(),
            EntryType::Facetint => self.facetint_version(),
        };
        if header.version != current_version {
            return Err(ReadFailure::Invalid(InvalidKind::Stale));
        }
        // (2) Dimension sanity (§2.5 step 3).
        if header.width < 1
            || header.width > MAX_TEXTURE_DIMENSION
            || header.height < 1
            || header.height > MAX_TEXTURE_DIMENSION
            || header.levels < 1
            || header.levels > MAX_MIP_LEVELS
        {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // A bake payload is one 1024² RGBA8 image (§1.3) — the
        // dims are part of that definition, not just the length.
        if header.entry_type == EntryType::Bake
            && (header.width != 1024 || header.height != 1024 || header.levels != 1)
        {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // A facetint entry is a single-level RGBA8 image at its
        // own dims (the G5 composite is 512² — §193).
        // Multi-level facetints remain invalid: the producer
        // never writes one.
        if header.entry_type == EntryType::Facetint && header.levels != 1 {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // (2, cont.) Computed-size check (§2.5 step 4).
        let size_ok = match header.entry_type {
            EntryType::Texture => {
                mip_chain_size(header.width, header.height, header.levels)
                    == Some(header.data_length)
            }
            EntryType::Bake => header.data_length == BAKE_PAYLOAD_BYTES,
            EntryType::Facetint => {
                header.data_length == facetint_payload_bytes(header.width, header.height)
            }
        };
        if !size_ok {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // (2, cont.) Per-entry cap (§2.5 step 5).
        if header.data_length > MAX_ENTRY_BYTES {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // (2, cont.) File-size agreement (§2.5 step 6).
        if len != HEADER_SIZE as u64 + header.data_length {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // (3) Key hash — this IS the flag check (§2.11.1): the
        // flags are part of the key bytes.
        if header.key_hash != expected.key_hash {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        // (4) Bake coupling (§2.11.4): the stored texture
        // version must match the current one — a decoder change
        // invalidates bakes automatically. Facetint entries
        // carry the same coupling (§193): the composite is
        // built from decoded mask textures.
        if (header.entry_type == EntryType::Bake
            || header.entry_type == EntryType::Facetint)
            && header.texture_version != self.texture_version()
        {
            return Err(ReadFailure::Invalid(InvalidKind::Stale));
        }
        // (4, cont.) Source hashes (§2.1) — both of them for a
        // palette entry (§2.11.2).
        if header.source_hash != expected.source_hash
            || header.gradient_hash != expected.gradient_hash
        {
            return Err(ReadFailure::Invalid(InvalidKind::Stale));
        }
        // (5) Only now allocate (§2.5 step 7): the size is
        // bounded by the cap AND equal to the actual file size
        // minus the header.
        let mut data = vec![0u8; header.data_length as usize];
        file.read_exact(&mut data)
            .map_err(|_| ReadFailure::Invalid(InvalidKind::Corrupt))?;
        if hash64(&data) != header.payload_hash {
            return Err(ReadFailure::Invalid(InvalidKind::Corrupt));
        }
        Ok(CachedEntry {
            width: header.width,
            height: header.height,
            levels: header.levels,
            format: header.format,
            data,
        })
    }

    /// Remove an entry from the map (and subtract its bytes)
    /// only if it is still `Present` with the recorded size —
    /// a writer that reserved the key (`InFlight`) or committed
    /// a new payload (different size) owns the file now.
    /// Returns whether the entry was forgotten. The file itself
    /// is untouched (used by the missing-file reconciliation,
    /// §2.9).
    fn forget_entry(&self, key_hash: u64, recorded_size: u64) -> bool {
        let mut accounting = self
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match accounting.entries.get(&key_hash) {
            Some(meta)
                if meta.state == EntryState::Present && meta.size == recorded_size =>
            {
                accounting.entries.remove(&key_hash);
                accounting.accounted_bytes =
                    accounting.accounted_bytes.saturating_sub(recorded_size);
                true
            }
            _ => false,
        }
    }

    /// The miss + delete of §2.4: forget the entry (same
    /// ownership check as `forget_entry`), then delete the file
    /// outside the lock. A corrupt entry is never re-read.
    fn delete_entry(&self, key_hash: u64, recorded_size: u64) {
        if self.forget_entry(key_hash, recorded_size) {
            let _ = fs::remove_file(self.dir.join(entry_relative_path(key_hash)));
        }
    }

    // -- Write path ----------------------------------------------------------

    /// Write an entry (rev2 §2.6, §2.7, §2.12): reserve the
    /// bytes, write header + payload to a temp file in the same
    /// directory, fsync, rename atomically, commit. Any failure
    /// releases the reservation, removes the temp file, and
    /// returns `false` — the caller's decode result is still
    /// used (§2.7). Returns `true` only when the entry is on
    /// disk and committed.
    pub fn write(&self, entry: &EntryWrite) -> bool {
        // Refuse payloads that could never be read back (§2.5):
        // over the cap, out-of-range dims, or a size that
        // disagrees with the dims. The seams pass decoded data,
        // which always validates — a refusal here is a caller
        // bug, and writing an unreadable entry would be worse
        // than skipping the write.
        let payload_len = entry.payload.len() as u64;
        if payload_len > MAX_ENTRY_BYTES {
            return false;
        }
        if entry.width < 1
            || entry.width > MAX_TEXTURE_DIMENSION
            || entry.height < 1
            || entry.height > MAX_TEXTURE_DIMENSION
            || entry.levels < 1
            || entry.levels > MAX_MIP_LEVELS
        {
            return false;
        }
        let size_ok = match entry.entry_type {
            EntryType::Texture => {
                mip_chain_size(entry.width, entry.height, entry.levels) == Some(payload_len)
            }
            EntryType::Bake => payload_len == BAKE_PAYLOAD_BYTES,
            EntryType::Facetint => {
                entry.levels == 1
                    && payload_len == facetint_payload_bytes(entry.width, entry.height)
            }
        };
        if !size_ok {
            return false;
        }
        let file_size = HEADER_SIZE as u64 + payload_len;
        let Some(reservation) = self.reserve(entry.entry_type, entry.key_hash, file_size) else {
            return false;
        };
        let header = EntryHeader {
            version: match entry.entry_type {
                EntryType::Texture => self.texture_version(),
                EntryType::Bake => self.bake_version(),
                EntryType::Facetint => self.facetint_version(),
            },
            entry_type: entry.entry_type,
            key_hash: entry.key_hash,
            source_hash: entry.source_hash,
            gradient_hash: entry.gradient_hash,
            payload_hash: hash64(entry.payload),
            texture_version: match entry.entry_type {
                EntryType::Texture => 0,
                EntryType::Bake => entry.texture_version,
                EntryType::Facetint => entry.texture_version,
            },
            width: entry.width,
            height: entry.height,
            levels: entry.levels,
            format: entry.format,
            data_length: payload_len,
        };
        let entry_path = self.dir.join(entry_relative_path(entry.key_hash));
        let counter = self.temp_counter.fetch_add(1, Ordering::Relaxed);
        let temp_path = entry_path.with_file_name(format!(
            "{:016x}.tmp.{:?}.{}",
            entry.key_hash,
            std::thread::current().id(),
            counter
        ));
        let write_result = (|| -> Result<(), std::io::Error> {
            // Recreate the directory if needed (§2.9 — a
            // mid-run purge must not break the next write).
            if let Some(parent) = entry_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut temp = File::create(&temp_path)?;
            temp.write_all(&header.to_bytes())?;
            temp.write_all(entry.payload)?;
            // fsync before the rename (§2.6): belt-and-braces
            // against OS crash / power loss — a process kill
            // (LMKD) cannot interrupt the rename itself.
            temp.sync_all()?;
            drop(temp);
            fs::rename(&temp_path, &entry_path)?;
            Ok(())
        })();
        match write_result {
            Ok(()) => {
                reservation.commit();
                true
            }
            Err(e) => {
                let _ = fs::remove_file(&temp_path);
                reservation.release();
                self.note_write_failure(&e);
                false
            }
        }
    }

    // -- Reservation + eviction (§2.12) --------------------------------------

    /// Atomically reserve `size` bytes for `key_hash` (rev2
    /// §2.12): the budget check, the free-space guard, and the
    /// eviction decision all happen under ONE lock acquisition,
    /// so two writers cannot both see "under budget" and both
    /// write. The reservation is all-or-nothing: evictions are
    /// applied only when the reservation is granted, so a
    /// refused reservation never destroys entries. The evicted
    /// files are deleted outside the lock, after the decision.
    /// Returns `None` when the write must not proceed (over
    /// budget, oversize entry, guard tripped, free space
    /// unmeasurable, or the key already in flight).
    pub fn reserve(
        &self,
        entry_type: EntryType,
        key_hash: u64,
        size: u64,
    ) -> Option<Reservation<'_>> {
        // Recreate the directory if needed (§2.9 — a mid-run
        // purge must not break the next write, and statvfs
        // needs the path to exist). Best-effort, outside the
        // lock.
        let _ = fs::create_dir_all(&self.dir);
        let outcome = {
            let mut accounting = self
                .accounting
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // A single entry bigger than the whole budget can
            // never fit, even after evicting everything.
            // (Budget 0 refuses everything — defensive; the
            // cache is only constructed with a positive budget
            // in production, rev2 §3.1.)
            // Another writer already owning this key (the
            // worker dedup makes this impossible in
            // production — defensive).
            let in_flight = matches!(
                accounting.entries.get(&key_hash),
                Some(meta) if meta.state == EntryState::InFlight
            );
            // C0 (§122): the pre-checks refuse in the same
            // order and with the same outcome as before; each
            // now names its reason and carries a measured
            // record for the decision line. The measurement
            // feeds only the record — never the decision.
            if size > self.budget_bytes {
                ReserveOutcome::Refused {
                    reason: ReserveRefusal::Oversize,
                    record: self.measure_record(&accounting, size),
                }
            } else if self.budget_bytes == 0 {
                ReserveOutcome::Refused {
                    reason: ReserveRefusal::BudgetZero,
                    record: self.measure_record(&accounting, size),
                }
            } else if in_flight {
                ReserveOutcome::Refused {
                    reason: ReserveRefusal::KeyInFlight,
                    record: self.measure_record(&accounting, size),
                }
            } else {
                self.reserve_decide(&mut accounting, key_hash, size)
            }
        };
        match outcome {
            ReserveOutcome::Granted {
                superseded,
                evicted_paths,
                record,
            } => {
                // Delete the evicted files OUTSIDE the lock
                // (§2.12 — file deletion is I/O). The map
                // removal above is the claim: no other thread
                // can evict the same entry.
                for path in evicted_paths {
                    let _ = fs::remove_file(path);
                }
                self.log_reserve_decision(entry_type, "accept", "ok", &record);
                Some(Reservation {
                    cache: self,
                    key_hash,
                    size,
                    superseded,
                    consumed: false,
                })
            }
            ReserveOutcome::GuardTripped { record } => {
                self.log_reserve_decision(
                    entry_type,
                    "reject",
                    ReserveRefusal::GuardFloor.token(),
                    &record,
                );
                self.note_guard_trip(&record);
                None
            }
            ReserveOutcome::Refused { reason, record } => {
                self.log_reserve_decision(entry_type, "reject", reason.token(), &record);
                None
            }
        }
    }

    /// Measure the volume exactly as the guard does (test
    /// override first, else statvfs) and build the C0 decision
    /// record for a decision taken at this point (§122). The
    /// numbers feed only the log line — no decision reads the
    /// record. Called under the accounting lock (statvfs under
    /// this lock is the guard's own existing pattern).
    fn measure_record(&self, accounting: &Accounting, size: u64) -> ReserveRecord {
        let measured = match accounting.free_space_override {
            Some((free, total)) => Some((free, total)),
            None => volume_free_space(&self.dir),
        };
        match measured {
            Some((free, total)) => ReserveRecord {
                size,
                free_raw: Some(free),
                total: Some(total),
                reserved: accounting.reserved_bytes,
                effective_free: Some(free.saturating_sub(accounting.reserved_bytes)),
                floor: Some(guard_floor_bytes(total)),
            },
            None => ReserveRecord {
                size,
                free_raw: None,
                total: None,
                reserved: accounting.reserved_bytes,
                effective_free: None,
                floor: None,
            },
        }
    }

    /// Emit the C0 per-decision record line (§122): one
    /// compact line per reservation decision, carrying the
    /// entry type, the decision, the reason token, the
    /// pending write size, and the guard arithmetic — raw
    /// free, total, outstanding reservations, effective free
    /// (raw − reserved), and the floor — so the guard's
    /// behaviour is fully checkable from the log. Called by
    /// `reserve` OUTSIDE the accounting lock (logging is I/O).
    fn log_reserve_decision(
        &self,
        entry_type: EntryType,
        decision: &str,
        reason: &str,
        record: &ReserveRecord,
    ) {
        crate::startup_log::log(&format!(
            "disk cache: reserve type={} decision={} reason={} size={} free_raw={} total={} reserved={} effective_free={} floor={}",
            entry_type_token(entry_type),
            decision,
            reason,
            record.size,
            opt_u64(record.free_raw),
            opt_u64(record.total),
            record.reserved,
            opt_u64(record.effective_free),
            opt_u64(record.floor),
        ));
    }

    /// The reservation decision, under the accounting lock: the
    /// free-space guard, then the budget check with lazy
    /// writer-driven eviction. All-or-nothing — the accounting
    /// is mutated only on the grant path.
    fn reserve_decide(
        &self,
        accounting: &mut Accounting,
        key_hash: u64,
        size: u64,
    ) -> ReserveOutcome {
        // Free-space guard (§2.10, §2.12): the check counts
        // outstanding reservations, not just the filesystem's
        // current free space — the check-then-write race is
        // closed for our own writers. Unmeasurable → fail
        // closed (no writes).
        let (free, total) = match accounting.free_space_override {
            Some((free, total)) => (free, total),
            None => match volume_free_space(&self.dir) {
                Some(v) => v,
                None => {
                    return ReserveOutcome::Refused {
                        reason: ReserveRefusal::VolumeUnmeasurable,
                        record: ReserveRecord {
                            size,
                            free_raw: None,
                            total: None,
                            reserved: accounting.reserved_bytes,
                            effective_free: None,
                            floor: None,
                        },
                    }
                }
            },
        };
        let effective_free = free.saturating_sub(accounting.reserved_bytes);
        // C0 (§122): the decision record, captured at the
        // guard's own numbers before any accounting mutation —
        // `reserved` here is the outstanding total the guard
        // actually charged against the raw free space. The
        // record feeds only the log; no decision reads it.
        let record = ReserveRecord {
            size,
            free_raw: Some(free),
            total: Some(total),
            reserved: accounting.reserved_bytes,
            effective_free: Some(effective_free),
            floor: Some(guard_floor_bytes(total)),
        };
        if !free_space_guard_allows(effective_free, total, size) {
            return ReserveOutcome::GuardTripped { record };
        }
        // Budget check, with lazy writer-driven eviction
        // (§2.12): compute the eviction set first, and apply it
        // only if the reservation will be granted. An overwrite
        // frees its old entry's bytes (the rename replaces the
        // file), so the old size counts against the new one.
        let superseded = accounting
            .entries
            .get(&key_hash)
            .cloned()
            .filter(|m| m.state == EntryState::Present);
        let superseded_size = superseded.as_ref().map(|m| m.size).unwrap_or(0);
        let mut accounted = accounting.accounted_bytes.saturating_sub(superseded_size);
        let mut evict: Vec<u64> = Vec::new();
        if accounted.saturating_add(size) > self.budget_bytes {
            // Walk LRU order (oldest last-access first), never
            // evicting InFlight entries (a writer mid-write is
            // never evicted — its reservation holds its bytes).
            let mut candidates: Vec<(u64, u64, u64)> = accounting
                .entries
                .iter()
                .filter(|(k, m)| m.state == EntryState::Present && **k != key_hash)
                .map(|(k, m)| (m.last_access, *k, m.size))
                .collect();
            candidates.sort();
            for (_, victim, victim_size) in candidates {
                if accounted.saturating_add(size) <= self.budget_bytes {
                    break;
                }
                accounted = accounted.saturating_sub(victim_size);
                evict.push(victim);
            }
            if accounted.saturating_add(size) > self.budget_bytes {
                // Still does not fit (outstanding reservations
                // hold the budget) — refuse without evicting
                // anything.
                return ReserveOutcome::Refused {
                    reason: ReserveRefusal::BudgetFull,
                    record,
                };
            }
        }
        // Apply: evict, supersede, reserve — all under this one
        // lock acquisition, so the eviction decision and the
        // accounting update are atomic.
        let mut evicted_paths = Vec::with_capacity(evict.len());
        for victim in evict {
            if let Some(meta) = accounting.entries.remove(&victim) {
                accounting.accounted_bytes =
                    accounting.accounted_bytes.saturating_sub(meta.size);
                accounting.stats.evictions += 1;
                evicted_paths.push(self.dir.join(entry_relative_path(victim)));
            }
        }
        if superseded.is_some() {
            accounting.entries.remove(&key_hash);
            accounting.accounted_bytes =
                accounting.accounted_bytes.saturating_sub(superseded_size);
        }
        accounting.accounted_bytes = accounting.accounted_bytes.saturating_add(size);
        accounting.reserved_bytes = accounting.reserved_bytes.saturating_add(size);
        accounting.access_clock += 1;
        let clock = accounting.access_clock;
        accounting.entries.insert(
            key_hash,
            EntryMeta {
                size,
                last_access: clock,
                state: EntryState::InFlight,
            },
        );
        ReserveOutcome::Granted {
            superseded,
            evicted_paths,
            record,
        }
    }

    // -- Failure logging (§2.7) ----------------------------------------------

    /// Log a free-space guard trip at most once per run — a
    /// tripped guard must not spam the log with one line per
    /// refused write. C0 (§122): the historical wording is
    /// kept as the prefix (old greps still match); the first
    /// trip's measured numbers are appended — the refused
    /// write size, raw free, total, outstanding reservations,
    /// effective free, and the floor — so the trip is
    /// checkable against the volume line from cache open.
    fn note_guard_trip(&self, record: &ReserveRecord) {
        if !self.logged_guard_trip.swap(true, Ordering::SeqCst) {
            crate::startup_log::log(&format!(
                "disk cache: free-space guard tripped; cache writes suspended for this run (first trip: size={}, free_raw={}, total={}, reserved={}, effective_free={}, floor={})",
                record.size,
                opt_u64(record.free_raw),
                opt_u64(record.total),
                record.reserved,
                opt_u64(record.effective_free),
                opt_u64(record.floor),
            ));
        }
    }

    /// Count a failed write and log the first failure of the
    /// run (the count is in the stats; the log line carries the
    /// first error as the representative cause). The decode
    /// result is still used — a failed write never loses a
    /// texture (§2.7).
    fn note_write_failure(&self, err: &std::io::Error) {
        {
            let mut accounting = self
                .accounting
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            accounting.stats.write_failures += 1;
        }
        if !self.logged_write_failure.swap(true, Ordering::SeqCst) {
            crate::startup_log::log(&format!(
                "disk cache: write failed ({err}); decode result still used"
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// Process-wide static (rev2 §1.4)
// ---------------------------------------------------------------------------

/// The process-wide disk-cache handle: set once at app
/// construction (`lib.rs`, package 5), read by both seams.
/// `None` until set — the cache is off by default, and both
/// seams degrade to decode-as-today with zero overhead (one
/// atomic load per job). Tests construct `DiskCache` directly
/// and never touch the static.
static DISK_CACHE: OnceLock<Arc<DiskCache>> = OnceLock::new();

/// The process-wide disk cache, if one was set at construction.
pub fn disk_cache() -> Option<&'static Arc<DiskCache>> {
    DISK_CACHE.get()
}

/// Set the process-wide disk cache (once — a second call
/// returns `false` and leaves the first cache in place).
/// Called from `lib.rs` at app construction, package 5.
pub fn set_disk_cache(cache: Arc<DiskCache>) -> bool {
    DISK_CACHE.set(cache).is_ok()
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

    // -- Package 2 test helpers -------------------------------------------

    /// A fresh temp dir for one test (the save.rs/pause.rs pattern:
    /// pid + name under `std::env::temp_dir()`), cleaned first so
    /// a previous run's leftovers cannot leak into this test.
    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dovah-diskcache-test-{}-{name}",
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
    /// guard's 2 GB floor. The guard itself is tested directly
    /// by T11 (pure function) and T22 (injected values) — these
    /// tests exercise the storage layer, not the guard.
    fn test_cache(dir: PathBuf, budget_bytes: u64) -> DiskCache {
        let cache = DiskCache::open(dir, budget_bytes);
        cache.set_free_space_override(100 * 1024 * 1024 * 1024, 200 * 1024 * 1024 * 1024);
        cache
    }

    /// Sum of the file sizes under `dir` (one level of subdirs —
    /// the cache's two-level layout), for the accounting tests.
    fn dir_bytes(dir: &Path) -> u64 {
        let mut total = 0u64;
        let Ok(root) = std::fs::read_dir(dir) else {
            return 0;
        };
        for sub in root.flatten() {
            let Ok(entries) = std::fs::read_dir(sub.path()) else {
                continue;
            };
            for file in entries.flatten() {
                if let Ok(meta) = file.metadata() {
                    total += meta.len();
                }
            }
        }
        total
    }

    /// Every entry file under `dir`, parsed back to its key
    /// hash (dir name + file name = the 16 hex chars of the
    /// hash). Panics on a file that does not parse — after all
    /// threads join there must be no temp files left.
    fn dir_entry_hashes(dir: &Path) -> Vec<u64> {
        let mut hashes = Vec::new();
        let Ok(root) = std::fs::read_dir(dir) else {
            return hashes;
        };
        for sub in root.flatten() {
            let sub_name = sub.file_name().to_string_lossy().into_owned();
            let Ok(entries) = std::fs::read_dir(sub.path()) else {
                continue;
            };
            for file in entries.flatten() {
                let file_name = file.file_name().to_string_lossy().into_owned();
                let hex = format!("{sub_name}{file_name}");
                let hash = u64::from_str_radix(&hex, 16)
                    .expect("cache files parse as key hashes");
                hashes.push(hash);
            }
        }
        hashes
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

    /// Minimal 4x4 single-block BCn DDS (the dovah-dds test
    /// builder, generalized): one 4x4 block, 1 mip level.
    fn make_bcn_dds(fourcc: &[u8; 4], block: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(128 + block.len());
        bytes.extend_from_slice(b"DDS ");
        let mut header = [0u8; 124];
        header[0..4].copy_from_slice(&124u32.to_le_bytes());
        header[4..8].copy_from_slice(&0x1007u32.to_le_bytes());
        header[8..12].copy_from_slice(&4u32.to_le_bytes());
        header[12..16].copy_from_slice(&4u32.to_le_bytes());
        header[16..20].copy_from_slice(&(block.len() as u32).to_le_bytes());
        header[24..28].copy_from_slice(&1u32.to_le_bytes());
        header[72..76].copy_from_slice(&32u32.to_le_bytes());
        header[76..80].copy_from_slice(&0x4u32.to_le_bytes());
        header[80..84].copy_from_slice(fourcc);
        header[104..108].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(block);
        bytes
    }

    /// Write a texture entry directly (bypassing the decode
    /// seam — the storage layer under test here).
    fn write_texture(
        cache: &DiskCache,
        key_hash: u64,
        source_hash: u64,
        gradient_hash: u64,
        payload: &[u8],
        width: u32,
        height: u32,
        levels: u32,
    ) -> bool {
        cache.write(&EntryWrite {
            entry_type: EntryType::Texture,
            key_hash,
            source_hash,
            gradient_hash,
            texture_version: 0,
            width,
            height,
            levels,
            format: PixelFormat::Srgb,
            payload,
        })
    }

    fn expect_texture(
        key_hash: u64,
        source_hash: u64,
        gradient_hash: u64,
    ) -> EntryExpectation {
        EntryExpectation {
            entry_type: EntryType::Texture,
            key_hash,
            source_hash,
            gradient_hash,
        }
    }

    /// Write a bake entry directly (bypassing the bake seam —
    /// the storage layer under test here). The texture version
    /// is the caller's: the seam passes the cache's current
    /// version, and T18 varies it deliberately.
    fn write_bake(
        cache: &DiskCache,
        key_hash: u64,
        source_hash: u64,
        texture_version: u32,
        payload: &[u8],
    ) -> bool {
        cache.write(&EntryWrite {
            entry_type: EntryType::Bake,
            key_hash,
            source_hash,
            gradient_hash: 0,
            texture_version,
            width: 1024,
            height: 1024,
            levels: 1,
            format: PixelFormat::Srgb,
            payload,
        })
    }

    fn expect_bake(key_hash: u64, source_hash: u64) -> EntryExpectation {
        EntryExpectation {
            entry_type: EntryType::Bake,
            key_hash,
            source_hash,
            gradient_hash: 0,
        }
    }

    /// Write a facetint entry directly (the storage layer
    /// under test here): the G5 composite's shape — 512²,
    /// single level, sRGB. The texture version is the caller's
    /// (the §2.11.4 coupling field; facetint.rs passes the
    /// cache's current texture version).
    fn write_facetint(
        cache: &DiskCache,
        key_hash: u64,
        source_hash: u64,
        texture_version: u32,
        payload: &[u8],
    ) -> bool {
        cache.write(&EntryWrite {
            entry_type: EntryType::Facetint,
            key_hash,
            source_hash,
            gradient_hash: 0,
            texture_version,
            width: 512,
            height: 512,
            levels: 1,
            format: PixelFormat::Srgb,
            payload,
        })
    }

    fn expect_facetint(key_hash: u64, source_hash: u64) -> EntryExpectation {
        EntryExpectation {
            entry_type: EntryType::Facetint,
            key_hash,
            source_hash,
            gradient_hash: 0,
        }
    }

    /// A deterministic key hash for test entries (not a real
    /// texture key — the storage layer only sees the hash).
    fn test_key_hash(n: u64) -> u64 {
        hash64(format!("diskcache-test-key-{n}").as_bytes())
    }

    /// T1 `roundtrip_is_bit_identical`: decode a synthetic DDS
    /// fixture → write the entry → read it back → the returned
    /// bytes equal the decode output byte-for-byte.
    #[test]
    fn roundtrip_is_bit_identical() {
        let dir = test_dir("t1-roundtrip");
        let cache = test_cache(dir, 64 * 1024 * 1024);
        let mut px = Vec::with_capacity(64);
        for i in 0..16u8 {
            px.extend_from_slice(&[i, i.wrapping_mul(3), i.wrapping_mul(7), 255]);
        }
        let dds = make_rgba_dds(4, 4, &px);
        let image = crate::convert::dds_to_bevy_image(&dds).expect("fixture decodes");
        let original = image.data.as_ref().expect("image has data").clone();
        let key =
            crate::texdecode::TextureKey::color("textures/test/t1.dds", None, false, false);
        let key_hash = key_hash(&texture_key_bytes(&key));
        let source_hash = hash64(&dds);
        assert!(write_texture(
            &cache,
            key_hash,
            source_hash,
            0,
            &original,
            image.width(),
            image.height(),
            image.texture_descriptor.mip_level_count,
        ));
        let back = cache
            .read(&expect_texture(key_hash, source_hash, 0))
            .expect("roundtrip hit");
        assert_eq!(back.data, original);
        assert_eq!((back.width, back.height, back.levels), (4, 4, 1));
        assert_eq!(back.format, PixelFormat::Srgb);
    }

    /// T2 `corrupt_payload_rejected_and_deleted`: flip one
    /// payload byte after writing → read returns `None`, the
    /// entry file is deleted, no panic.
    #[test]
    fn corrupt_payload_rejected_and_deleted() {
        let dir = test_dir("t2-corrupt");
        let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
        let payload = vec![0xAAu8; 64];
        let kh = test_key_hash(2);
        assert!(write_texture(&cache, kh, 0x1111, 0, &payload, 4, 4, 1));
        let path = dir.join(entry_relative_path(kh));
        {
            use std::io::{Seek, SeekFrom};
            let mut f = File::options()
                .write(true)
                .open(&path)
                .expect("entry file");
            f.seek(SeekFrom::Start(HEADER_SIZE as u64 + 5))
                .expect("seek");
            f.write_all(&[0x55]).expect("flip");
        }
        assert!(cache.read(&expect_texture(kh, 0x1111, 0)).is_none());
        assert!(!path.exists(), "corrupt entry is deleted");
        assert_eq!(cache.stats().corrupt, 1);
    }

    /// T3 `truncated_entry_rejected`: truncate the file
    /// mid-payload → read returns `None`, no panic, no large
    /// allocation (the length check fires before allocation).
    #[test]
    fn truncated_entry_rejected() {
        let dir = test_dir("t3-truncated");
        let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
        let payload = vec![0xBBu8; 64];
        let kh = test_key_hash(3);
        assert!(write_texture(&cache, kh, 0x2222, 0, &payload, 4, 4, 1));
        let path = dir.join(entry_relative_path(kh));
        let f = File::options()
            .write(true)
            .open(&path)
            .expect("entry file");
        f.set_len(HEADER_SIZE as u64 + 32).expect("truncate");
        assert!(cache.read(&expect_texture(kh, 0x2222, 0)).is_none());
        assert!(!path.exists(), "truncated entry is deleted");
    }

    /// T4 `corrupt_header_length_rejected`: a header declaring
    /// `data_length` = 4 GiB in a 1 KB file → read returns
    /// `None` quickly, without allocating.
    #[test]
    fn corrupt_header_length_rejected() {
        let dir = test_dir("t4-bad-length");
        let kh = test_key_hash(4);
        let header = EntryHeader {
            version: TEXTURE_CACHE_FORMAT_VERSION,
            entry_type: EntryType::Texture,
            key_hash: kh,
            source_hash: 0x3333,
            gradient_hash: 0,
            payload_hash: 0,
            texture_version: 0,
            width: 4,
            height: 4,
            levels: 1,
            format: PixelFormat::Srgb,
            data_length: 4 * 1024 * 1024 * 1024,
        };
        let path = dir.join(entry_relative_path(kh));
        std::fs::create_dir_all(path.parent().expect("subdir")).expect("subdir");
        let mut file_bytes = header.to_bytes().to_vec();
        file_bytes.resize(1024, 0);
        std::fs::write(&path, &file_bytes).expect("hand-built entry");
        // Opening the cache sweeps the file into the map (the
        // header parses, the version matches) — the read then
        // exercises the length validation.
        let cache = test_cache(dir, 64 * 1024 * 1024);
        assert_eq!(cache.entry_count(), 1);
        assert!(cache.read(&expect_texture(kh, 0x3333, 0)).is_none());
        assert!(!path.exists(), "bad-length entry is deleted");
        assert_eq!(cache.stats().corrupt, 1);
    }

    /// T5 `source_change_invalidates`: an entry written for
    /// source bytes A is a miss when read with source B.
    #[test]
    fn source_change_invalidates() {
        let dir = test_dir("t5-source-change");
        let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
        let payload = vec![0xCCu8; 64];
        let kh = test_key_hash(5);
        assert!(write_texture(&cache, kh, 0xAAAA, 0, &payload, 4, 4, 1));
        assert!(cache.read(&expect_texture(kh, 0xBBBB, 0)).is_none());
        assert!(!dir.join(entry_relative_path(kh)).exists());
        assert_eq!(cache.stats().stale, 1);
    }

    /// T6 `gradient_change_invalidates`: a palette entry written
    /// with gradient G1 is a miss when read with gradient G2
    /// (same diffuse) — the two-hash rule (§2.1).
    #[test]
    fn gradient_change_invalidates() {
        let dir = test_dir("t6-gradient-change");
        let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
        let payload = vec![0xDDu8; 64];
        let kh = test_key_hash(6);
        assert!(write_texture(&cache, kh, 0xAAAA, 0x1111, &payload, 4, 4, 1));
        assert!(cache
            .read(&expect_texture(kh, 0xAAAA, 0x2222))
            .is_none());
        assert!(!dir.join(entry_relative_path(kh)).exists());
        assert_eq!(cache.stats().stale, 1);
    }

    /// T7 `flag_mismatch_rejected`: an entry written with
    /// `palette_color=true` is a miss when read with
    /// `palette_color=false` (same sources) — the key-hash
    /// verification IS the flag check (§2.11.1).
    #[test]
    fn flag_mismatch_rejected() {
        let dir = test_dir("t7-flag-mismatch");
        let cache = test_cache(dir, 64 * 1024 * 1024);
        let payload = vec![0xEEu8; 64];
        let key_true = crate::texdecode::TextureKey::color(
            "textures/test/t7.dds",
            Some("textures/test/grad.dds"),
            true,
            false,
        );
        let key_false = crate::texdecode::TextureKey::color(
            "textures/test/t7.dds",
            Some("textures/test/grad.dds"),
            false,
            false,
        );
        let kh_true = key_hash(&texture_key_bytes(&key_true));
        let kh_false = key_hash(&texture_key_bytes(&key_false));
        assert_ne!(kh_true, kh_false, "the flags are part of the key");
        assert!(write_texture(
            &cache, kh_true, 0xAAAA, 0xBBBB, &payload, 4, 4, 1
        ));
        assert!(cache
            .read(&expect_texture(kh_false, 0xAAAA, 0xBBBB))
            .is_none());
        // And the true-flag entry still hits.
        assert!(cache
            .read(&expect_texture(kh_true, 0xAAAA, 0xBBBB))
            .is_some());
    }

    /// T8 `version_change_invalidates`: an entry written at
    /// version N is a miss at version N+1 (read path, part A),
    /// and the startup sweep deletes the old-version file
    /// (part B).
    #[test]
    fn version_change_invalidates() {
        let dir = test_dir("t8-version-change");
        let payload = vec![0x11u8; 64];
        let kh = test_key_hash(8);
        // Part A — the read path.
        {
            let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
            assert!(write_texture(&cache, kh, 0xAAAA, 0, &payload, 4, 4, 1));
        }
        {
            let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
            cache.set_texture_version(TEXTURE_CACHE_FORMAT_VERSION + 1);
            assert!(cache.read(&expect_texture(kh, 0xAAAA, 0)).is_none());
            assert!(!dir.join(entry_relative_path(kh)).exists());
            assert_eq!(cache.stats().stale, 1);
        }
        // Part B — the startup sweep.
        {
            let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
            assert!(write_texture(&cache, kh, 0xAAAA, 0, &payload, 4, 4, 1));
        }
        let cache_v2 = DiskCache::open_at_versions(
            dir.clone(),
            64 * 1024 * 1024,
            TEXTURE_CACHE_FORMAT_VERSION + 1,
            BAKE_CACHE_FORMAT_VERSION,
        );
        assert!(!dir.join(entry_relative_path(kh)).exists());
        assert_eq!(cache_v2.entry_count(), 0);
    }

    /// T9 `failed_write_falls_back_to_decode` (the diskcache
    /// half): the cache dir is a FILE, not a directory — the
    /// write fails best-effort, no panic. The texdecode half
    /// (the decode-or-cache helper still returns `Some(Image)`)
    /// is `texdecode::tests::failed_write_falls_back_to_decode`.
    #[test]
    fn failed_write_falls_back_to_decode() {
        let dir = test_dir("t9-broken-dir");
        let file_path = dir.join("not-a-directory");
        std::fs::write(&file_path, b"i am a file").expect("file");
        let cache = test_cache(file_path, 64 * 1024 * 1024);
        let payload = vec![0x22u8; 64];
        assert!(!write_texture(
            &cache,
            test_key_hash(9),
            0xAAAA,
            0,
            &payload,
            4,
            4,
            1
        ));
        assert_eq!(cache.stats().write_failures, 1);
        assert!(cache
            .read(&expect_texture(test_key_hash(9), 0xAAAA, 0))
            .is_none());
    }

    /// T10 `cache_dir_deleted_mid_run`: write entries → delete
    /// the whole directory → reads return `None` (miss), writes
    /// recreate the directory and succeed (§2.9).
    #[test]
    fn cache_dir_deleted_mid_run() {
        let dir = test_dir("t10-dir-deleted");
        let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
        let payload = vec![0x33u8; 64];
        let kh1 = test_key_hash(10);
        let kh2 = test_key_hash(11);
        assert!(write_texture(&cache, kh1, 0xAAAA, 0, &payload, 4, 4, 1));
        assert!(write_texture(&cache, kh2, 0xBBBB, 0, &payload, 4, 4, 1));
        std::fs::remove_dir_all(&dir).expect("delete the cache dir");
        assert!(cache.read(&expect_texture(kh1, 0xAAAA, 0)).is_none());
        assert!(cache.read(&expect_texture(kh2, 0xBBBB, 0)).is_none());
        assert_eq!(cache.accounted_bytes(), 0);
        let kh3 = test_key_hash(12);
        assert!(write_texture(&cache, kh3, 0xCCCC, 0, &payload, 4, 4, 1));
        assert!(dir.exists());
        assert!(cache
            .read(&expect_texture(kh3, 0xCCCC, 0))
            .is_some());
    }

    /// T11 `free_space_guard_blocks_writes`: the guard function
    /// directly, with injected free-space values (§2.10).
    /// REWORKED for C1 (§122): the floor is now max(2 GiB,
    /// min(total/10, 4 GiB)) — on a 100 GB volume the floor is
    /// the 4 GiB cap, not the pre-C1 10 GB, so the 9 GB case
    /// and the boundary cases moved to the capped floor.
    #[test]
    fn free_space_guard_blocks_writes() {
        let gb = 1024 * 1024 * 1024u64;
        let mb = 1024 * 1024u64;
        // Available 1 GB → refuse (below the 2 GB floor).
        assert!(!free_space_guard_allows(gb, 100 * gb, mb));
        // Available 50 GB on a 100 GB volume → allow.
        assert!(free_space_guard_allows(50 * gb, 100 * gb, mb));
        // Volume 20 GB with 1.5 GB free → refuse (below the 2 GB floor).
        assert!(!free_space_guard_allows(3 * gb / 2, 20 * gb, mb));
        // Volume 100 GB with 9 GB free → ALLOW under C1: the
        // percentage term is capped, so the floor is 4 GiB,
        // not 10 GB. (Pre-C1 this refused — the vxab run,
        // §124, is the phone-scale version of this case.)
        assert!(free_space_guard_allows(9 * gb, 100 * gb, mb));
        // Boundary at the capped floor: exactly floor + size
        // free → allow.
        assert!(free_space_guard_allows(4 * gb + mb, 100 * gb, mb));
        // One byte short of the boundary → refuse.
        assert!(!free_space_guard_allows(4 * gb + mb - 1, 100 * gb, mb));
        // The entry itself is bigger than the free space → refuse.
        assert!(!free_space_guard_allows(gb, 100 * gb, 2 * gb));
    }

    /// T11 (second half): the statvfs wrapper is tested only
    /// for "returns a plausible number on this machine".
    #[test]
    #[cfg(unix)]
    fn statvfs_returns_plausible_numbers() {
        let dir = test_dir("t11-statvfs");
        let (free, total) = volume_free_space(&dir).expect("statvfs works here");
        assert!(free > 0, "free space is positive");
        assert!(total >= free, "total >= free");
        assert!(total > 0, "total is positive");
    }

    /// T14 `concurrent_workers_no_collision`: 4 threads sharing
    /// one `Arc<DiskCache>`, writing different keys
    /// simultaneously → all entries read back valid; no
    /// temp-name collision, no partial reads.
    #[test]
    fn concurrent_workers_no_collision() {
        let dir = test_dir("t14-concurrent");
        let cache = Arc::new(test_cache(dir, 64 * 1024 * 1024));
        let mut handles = Vec::new();
        for thread in 0..4u64 {
            let cache = Arc::clone(&cache);
            handles.push(std::thread::spawn(move || {
                for i in 0..8u64 {
                    let n = thread * 8 + i;
                    let payload = vec![n as u8; 64];
                    let kh = test_key_hash(100 + n);
                    assert!(write_texture(&cache, kh, 0xAAAA + n, 0, &payload, 4, 4, 1));
                }
                for i in 0..8u64 {
                    let n = thread * 8 + i;
                    let kh = test_key_hash(100 + n);
                    let back = cache
                        .read(&expect_texture(kh, 0xAAAA + n, 0))
                        .expect("concurrent entry reads back");
                    assert_eq!(back.data, vec![n as u8; 64]);
                }
            }));
        }
        for h in handles {
            h.join().expect("worker thread");
        }
        assert_eq!(cache.entry_count(), 32);
        assert_eq!(cache.stats().hits, 32);
    }

    /// T15 `eviction_lru_and_budget`: fill past a small budget →
    /// the oldest entries are evicted, the newest retained,
    /// total bytes ≤ budget. The touch of e1 proves LRU, not
    /// FIFO: e2 (least-recently-used after the touch) is
    /// evicted, not e1 (oldest-written).
    #[test]
    fn eviction_lru_and_budget() {
        let dir = test_dir("t15-eviction");
        // 16x16x1 payload = 1024 bytes; file = 1152 bytes.
        // Budget 3500 fits 3 files (3456) — the 4th write must
        // evict the least-recently-used entry.
        let cache = test_cache(dir.clone(), 3500);
        let payload = vec![0x44u8; 1024];
        let (e1, e2, e3, e4) = (
            test_key_hash(201),
            test_key_hash(202),
            test_key_hash(203),
            test_key_hash(204),
        );
        assert!(write_texture(&cache, e1, 0x1, 0, &payload, 16, 16, 1));
        assert!(write_texture(&cache, e2, 0x2, 0, &payload, 16, 16, 1));
        assert!(write_texture(&cache, e3, 0x3, 0, &payload, 16, 16, 1));
        assert_eq!(cache.accounted_bytes(), 3 * 1152);
        assert!(cache.read(&expect_texture(e1, 0x1, 0)).is_some());
        assert!(write_texture(&cache, e4, 0x4, 0, &payload, 16, 16, 1));
        assert!(cache.accounted_bytes() <= 3500);
        assert_eq!(cache.stats().evictions, 1);
        assert!(cache.read(&expect_texture(e2, 0x2, 0)).is_none());
        assert!(!dir.join(entry_relative_path(e2)).exists());
        assert!(cache.read(&expect_texture(e1, 0x1, 0)).is_some());
        assert!(cache.read(&expect_texture(e3, 0x3, 0)).is_some());
        assert!(cache.read(&expect_texture(e4, 0x4, 0)).is_some());
        // The directory agrees with the accounting.
        assert_eq!(dir_bytes(&dir), cache.accounted_bytes());
    }

    /// T12 `decode_vectors_pin_format_version` (rev2 §2.3):
    /// fixed synthetic DDS fixtures decode to stored golden
    /// vectors, and `TEXTURE_CACHE_FORMAT_VERSION` equals a
    /// literal. A decode change fails this test until the
    /// vectors AND the version are bumped together. The vectors
    /// pin the BC1, BC3, and BC5 block decoders, the normal-map
    /// X-invert + Z-reconstruct, the palette LUT remap, and the
    /// uncompressed RGBA path.
    #[test]
    fn decode_vectors_pin_format_version() {
        // BC1: color0 = red, color1 = blue, all indices 0.
        let mut bc1_block = [0u8; 8];
        bc1_block[0..2].copy_from_slice(&0xF800u16.to_le_bytes());
        bc1_block[2..4].copy_from_slice(&0x001Fu16.to_le_bytes());
        let bc1 = make_bcn_dds(b"DXT1", &bc1_block);
        let img = crate::convert::dds_to_bevy_image(&bc1).expect("bc1 decodes");
        assert_eq!(
            img.data.as_ref().unwrap(),
            &vec![255u8, 0, 0, 255].repeat(16)
        );
        // BC3: alpha block all-opaque + the same color block.
        let mut bc3_block = [0u8; 16];
        bc3_block[0] = 255;
        bc3_block[1] = 255;
        bc3_block[8..16].copy_from_slice(&bc1_block);
        let bc3 = make_bcn_dds(b"DXT5", &bc3_block);
        let img = crate::convert::dds_to_bevy_image(&bc3).expect("bc3 decodes");
        assert_eq!(
            img.data.as_ref().unwrap(),
            &vec![255u8, 0, 0, 255].repeat(16)
        );
        // BC5 (ATI2): R sub-block all-min (0), G sub-block
        // all-max (255) — the dovah-dds test's index bytes.
        // Through the normal path: X inverted (0 → 255), Z
        // reconstructed from (1, 1) → 0 → 128.
        let sub_min: [u8; 8] = [0x00, 0xFF, 0, 0, 0, 0, 0, 0];
        let sub_max: [u8; 8] = [0x00, 0xFF, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24];
        let mut bc5_block = Vec::with_capacity(16);
        bc5_block.extend_from_slice(&sub_min);
        bc5_block.extend_from_slice(&sub_max);
        let bc5 = make_bcn_dds(b"ATI2", &bc5_block);
        let img =
            crate::convert::dds_normal_to_bevy_image(&bc5).expect("bc5 normal decodes");
        assert_eq!(
            img.data.as_ref().unwrap(),
            &vec![255u8, 255, 128, 255].repeat(16)
        );
        // BC3 through the normal path: decoded red (255,0,0),
        // X inverted (255 → 0), Z from (x, y) = (-1, -1) → 0 → 128.
        let img =
            crate::convert::dds_normal_to_bevy_image(&bc3).expect("bc3 normal decodes");
        assert_eq!(
            img.data.as_ref().unwrap(),
            &vec![0u8, 0, 128, 255].repeat(16)
        );
        // Palette remap: the convert.rs test vectors.
        let src_px = [
            100u8, 0, 200, 0, //
            100, 255, 200, 0, //
            100, 0, 200, 255, //
            100, 255, 200, 255,
        ];
        let src = make_rgba_dds(2, 2, &src_px);
        let grad_px = [
            0u8, 0, 0, 0, //
            0, 0, 255, 255, //
            0, 255, 0, 255, //
            255, 0, 0, 255,
        ];
        let grad = make_rgba_dds(2, 2, &grad_px);
        let img = crate::convert::dds_palette_remap_to_bevy_image(&src, &grad, true, true)
            .expect("remap decodes");
        assert_eq!(
            img.data.as_ref().unwrap(),
            &vec![
                0u8, 0, 0, 0, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255
            ]
        );
        // RGBA through the plain path (the uncompressed format).
        let img = crate::convert::dds_to_bevy_image(&src).expect("rgba decodes");
        assert_eq!(
            img.data.as_ref().unwrap(),
            &vec![
                200u8, 0, 100, 0, 200, 255, 100, 0, 200, 0, 100, 255, 200, 255, 100, 255
            ]
        );
        // The version literal: bump it only alongside a
        // deliberate re-baselining of the vectors above.
        assert_eq!(TEXTURE_CACHE_FORMAT_VERSION, 1);
    }

    /// The T13 bake fixture: a cell at (5,-11) with a solid-red
    /// base and one solid-green layer at full opacity in
    /// quadrant 0. Returns the baked image (fresh — no disk
    /// cache) so T13 can hash it and assert pixels.
    fn bake_fixture_image() -> bevy::image::Image {
        use crate::land::{LandData, LandTextureLayer};
        let data_dir = test_dir("t13-bake-fixture-data");
        // Solid-red base (BGRA input bytes → RGBA red) and
        // solid-green layer (BGRA input → RGBA green).
        let red = make_rgba_dds(4, 4, &vec![0u8, 0, 255, 255].repeat(16));
        let green = make_rgba_dds(4, 4, &vec![0u8, 255, 0, 255].repeat(16));
        let base_path = data_dir.join("textures/landscape/dirt02.dds");
        let layer_path = data_dir.join("textures/landscape/grass02.dds");
        std::fs::create_dir_all(base_path.parent().expect("textures dir"))
            .expect("textures dir");
        std::fs::write(&base_path, &red).expect("base fixture");
        std::fs::write(&layer_path, &green).expect("layer fixture");
        let mut opacity = [0.0f32; crate::land::QUADRANT_SIZE * crate::land::QUADRANT_SIZE];
        opacity.fill(1.0);
        let land = LandData {
            grid: (5, -11),
            heights: [0.0; crate::land::LAND_SIZE * crate::land::LAND_SIZE],
            colors: None,
            normals: None,
            base_ltex: Some(0x123),
            base_diffuse: Some("textures/landscape/dirt02.dds".to_string()),
            layers: vec![LandTextureLayer {
                ltex: 0x456,
                quadrant: 0,
                layer: 0,
                opacity,
                diffuse: Some("textures/landscape/grass02.dds".to_string()),
            }],
        };
        let mut assets = crate::assets::AssetProvider::new(&data_dir);
        let mut tex_cache = HashMap::new();
        let mut misses = Vec::new();
        crate::vtxt::bake_terrain_texture(&land, &mut assets, &mut tex_cache, &mut misses)
            .expect("fixture bakes")
    }

    /// T13 `bake_vector_pins_format_version` (rev2 §2.3): a
    /// fixed `LandData` fixture bakes to a stored golden hash,
    /// and `BAKE_CACHE_FORMAT_VERSION` equals a literal. The
    /// pixel assertions prove the bake is doing the right blend
    /// (green where the layer covers, red where it does not);
    /// the hash pins every byte of the 4 MB output.
    #[test]
    fn bake_vector_pins_format_version() {
        let image = bake_fixture_image();
        let data = image.data.as_ref().unwrap();
        assert_eq!(&data[0..4], &[0, 255, 0, 255], "quadrant 0 is the layer");
        assert_eq!(
            &data[(1023 * 1024 + 1023) * 4..][..4],
            &[255, 0, 0, 255],
            "quadrant 3 is the base"
        );
        assert_eq!(hash64(data), 0x27e4dc5411eab373);
        assert_eq!(BAKE_CACHE_FORMAT_VERSION, 1);
    }

    /// G5 facetint disk tier (§193 — Dylan's Report #12
    /// decision): the facetint composite round-trips under its
    /// DEDICATED entry type — 512² RGBA8, write → read →
    /// byte-identical — and the VTXT terrain bake's 1024²
    /// still round-trips under Bake, whose contract is the
    /// terrain bake's exact payload again. (History: the
    /// original Bake contract demanded exactly 1024², so the
    /// facetint write was refused and every session
    /// re-composited; 1adfae7 made Bake size-aware as the
    /// interim fix; §193 superseded it with this type.)
    #[test]
    fn facetint_round_trips_and_bake_stays_terrain_only() {
        let dir = test_dir("g5-facetint-roundtrip");
        let cache = test_cache(dir, 64 * 1024 * 1024);
        let texture_version = cache.texture_version();
        // Facetint, under its own type.
        let payload: Vec<u8> = (0..512 * 512 * 4).map(|i| (i % 251) as u8).collect();
        let key = test_key_hash(0x6512);
        assert!(
            write_facetint(&cache, key, 7, texture_version, &payload),
            "a 512² facetint must be storable"
        );
        let back = cache
            .read(&expect_facetint(key, 7))
            .expect("facetint hits under its own type");
        assert_eq!(back.data, payload);
        assert_eq!((back.width, back.height, back.levels), (512, 512, 1));
        // The same payload under Bake is refused — the types
        // are separate contracts now (§193).
        assert!(
            !cache.write(&EntryWrite {
                entry_type: EntryType::Bake,
                key_hash: test_key_hash(0x6513),
                source_hash: 7,
                gradient_hash: 0,
                texture_version,
                width: 512,
                height: 512,
                levels: 1,
                format: PixelFormat::Srgb,
                payload: &payload,
            }),
            "a 512² payload is not a bake"
        );
        // Terrain size, unchanged.
        let terrain = vec![0xABu8; BAKE_PAYLOAD_BYTES as usize];
        let tkey = test_key_hash(0x61024);
        assert!(write_bake(&cache, tkey, 9, cache.bake_version(), &terrain));
        let back = cache
            .read(&expect_bake(tkey, 9))
            .expect("terrain-sized bake still hits");
        assert_eq!(back.data, terrain);
        assert_eq!((back.width, back.height, back.levels), (1024, 1024, 1));
        // The per-type stats split counts the facetint hit.
        let stats = cache.stats();
        assert_eq!(stats.facetint_hits, 1);
        assert_eq!(stats.bake_hits, 1);
    }

    /// The facetint rule still refuses a payload that does not
    /// match the entry's own dims — in either direction — and
    /// a multi-level facetint (the producer never writes one).
    #[test]
    fn facetint_write_refuses_payload_mismatched_to_dims() {
        let dir = test_dir("g5-facetint-size-mismatch");
        let cache = test_cache(dir, 64 * 1024 * 1024);
        let version = cache.texture_version();
        let terrain_sized = vec![0u8; BAKE_PAYLOAD_BYTES as usize];
        let facetint_sized = vec![0u8; 512 * 512 * 4];
        let attempt = |key: u64, width: u32, height: u32, levels: u32, payload: &[u8]| {
            cache.write(&EntryWrite {
                entry_type: EntryType::Facetint,
                key_hash: key,
                source_hash: 3,
                gradient_hash: 0,
                texture_version: version,
                width,
                height,
                levels,
                format: PixelFormat::Srgb,
                payload,
            })
        };
        // Terrain payload under facetint dims, and vice versa.
        assert!(!attempt(test_key_hash(0x6bad1), 512, 512, 1, &terrain_sized));
        assert!(!attempt(test_key_hash(0x6bad2), 1024, 1024, 1, &facetint_sized));
        // Right payload, wrong level count.
        assert!(!attempt(test_key_hash(0x6bad3), 512, 512, 2, &facetint_sized));
        // Nothing was stored under the refused keys.
        assert!(cache.read(&expect_facetint(test_key_hash(0x6bad1), 3)).is_none());
    }

    /// §193: the startup sweep versions facetint entries
    /// against the FACETINT format version — reopening the
    /// directory at facetint version N+1 deletes them (the
    /// §2.3 discipline, same as textures and bakes), while a
    /// same-version reopen keeps them.
    #[test]
    fn facetint_entries_swept_on_facetint_version_bump() {
        let dir = test_dir("g5-facetint-version-sweep");
        let payload = vec![0x5Au8; 512 * 512 * 4];
        let key = test_key_hash(0x6514);
        {
            let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
            assert!(write_facetint(
                &cache,
                key,
                11,
                cache.texture_version(),
                &payload
            ));
        }
        // Same versions: the entry survives the sweep and hits.
        {
            let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
            assert!(cache.read(&expect_facetint(key, 11)).is_some());
        }
        // Facetint version bumped: the sweep deletes it.
        {
            let cache = DiskCache::open_inner(
                dir.clone(),
                64 * 1024 * 1024,
                TEXTURE_CACHE_FORMAT_VERSION,
                BAKE_CACHE_FORMAT_VERSION,
                FACETINT_CACHE_FORMAT_VERSION + 1,
            );
            assert!(cache.read(&expect_facetint(key, 11)).is_none());
            assert_eq!(cache.stats().facetint_misses, 1);
        }
    }

    /// T20 `concurrent_writes_respect_budget` (rev2 §2.13):
    /// 8 threads (twice the worker count) each write entries
    /// totaling 3x the budget concurrently; the final accounted
    /// bytes are within budget, the on-disk bytes are within
    /// budget + one entry, and no reservation leaks (accounted
    /// == sum of present entries == on-disk bytes).
    #[test]
    fn concurrent_writes_respect_budget() {
        let dir = test_dir("t20-concurrent-budget");
        // 16x16x1 payload = 1024 bytes; file = 1152 bytes.
        // Budget 9216 fits 8 files; each thread writes 24
        // entries (3x budget), 192 total.
        let cache = Arc::new(test_cache(dir.clone(), 9216));
        let payload = vec![0x55u8; 1024];
        let mut handles = Vec::new();
        for t in 0..8u64 {
            let cache = Arc::clone(&cache);
            let payload = payload.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..24u64 {
                    // Some writes may be refused (outstanding
                    // reservations hold the budget) — the
                    // invariants below are what matter, not
                    // the success count.
                    let _ = write_texture(
                        &cache,
                        test_key_hash(10000 + t * 100 + i),
                        0xBEEF + i,
                        0,
                        &payload,
                        16,
                        16,
                        1,
                    );
                }
            }));
        }
        for h in handles {
            h.join().expect("worker thread");
        }
        assert!(cache.accounted_bytes() <= 9216, "within budget");
        assert!(
            dir_bytes(&dir) <= 9216 + 1152,
            "on disk within budget + one entry"
        );
        // No leaked reservation: accounted == sum of present
        // entries == on-disk bytes, and no entry is InFlight.
        let present = cache.present_entries();
        let present_sum: u64 = present.iter().map(|(_, s)| s).sum();
        assert_eq!(cache.accounted_bytes(), present_sum, "no leaked reservation");
        assert_eq!(cache.accounted_bytes(), dir_bytes(&dir), "accounting == disk");
        assert_eq!(cache.entry_count(), present.len(), "no InFlight entries remain");
        assert_eq!(cache.reserved_bytes(), 0, "no outstanding reservations");
        // Non-vacuous: writes happened and eviction ran.
        assert!(cache.stats().writes > 0, "some writes succeeded");
        assert!(cache.stats().evictions > 0, "eviction ran under load");
    }

    /// T21 `concurrent_eviction_is_exact` (rev2 §2.13): fill
    /// the cache to the budget, then have 8 threads reserve new
    /// entries concurrently (forcing eviction); the entry map
    /// and the directory agree exactly, every evicted entry is
    /// deleted exactly once, and no InFlight entry is evicted
    /// (a reservation held open through the storm survives it
    /// with its bytes intact).
    #[test]
    fn concurrent_eviction_is_exact() {
        let dir = test_dir("t21-concurrent-eviction");
        // 16x16x1 payload = 1024 bytes; file = 1152 bytes.
        // Budget 9216 fits 8 files.
        let cache = Arc::new(test_cache(dir.clone(), 9216));
        let payload = vec![0x66u8; 1024];
        for i in 0..8u64 {
            assert!(write_texture(
                &cache,
                test_key_hash(300 + i),
                0xC0DE + i,
                0,
                &payload,
                16,
                16,
                1
            ));
        }
        assert_eq!(cache.accounted_bytes(), 9216, "filled to budget");
        // Hold one reservation open through the storm: it
        // evicts the LRU entry to fit, then sits InFlight
        // while 8 threads force eviction around it.
        let held_key = test_key_hash(999);
        let held = cache
            .reserve(EntryType::Texture, held_key, 1152)
            .expect("held reservation granted");
        let mut handles = Vec::new();
        for t in 0..8u64 {
            let cache = Arc::clone(&cache);
            let payload = payload.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..8u64 {
                    let _ = write_texture(
                        &cache,
                        test_key_hash(20000 + t * 100 + i),
                        0xD00D + i,
                        0,
                        &payload,
                        16,
                        16,
                        1,
                    );
                }
            }));
        }
        for h in handles {
            h.join().expect("worker thread");
        }
        // Release the held reservation: its bytes return, and
        // nothing leaked — had the storm evicted the InFlight
        // entry, the release could not find its record and the
        // reserved bytes would leak.
        held.release();
        assert_eq!(cache.reserved_bytes(), 0, "held reservation returned cleanly");
        // Eviction actually ran (the storm had teeth).
        assert!(cache.stats().evictions > 0, "eviction ran");
        // Map/directory agreement, exact: every map entry has
        // a file, every file has a map entry, sizes agree.
        assert!(cache.accounted_bytes() <= 9216, "within budget");
        assert_eq!(cache.accounted_bytes(), dir_bytes(&dir), "accounting == disk");
        let present = cache.present_entries();
        assert_eq!(cache.entry_count(), present.len(), "no InFlight entries remain");
        let present_sum: u64 = present.iter().map(|(_, s)| s).sum();
        assert_eq!(cache.accounted_bytes(), present_sum, "accounted == present sum");
        let present_keys: std::collections::HashSet<u64> =
            present.iter().map(|(k, _)| *k).collect();
        for (key_hash, _) in &present {
            assert!(
                dir.join(entry_relative_path(*key_hash)).exists(),
                "map entry {key_hash:016x} has a file"
            );
        }
        let disk_hashes = dir_entry_hashes(&dir);
        assert_eq!(disk_hashes.len(), present.len(), "one file per map entry");
        for hash in disk_hashes {
            assert!(present_keys.contains(&hash), "file {hash:016x} has a map entry");
        }
    }

    /// T22 `free_space_guard_counts_outstanding_reservations`
    /// (rev2 §2.13): with a small fake volume (3 GB free of
    /// 10 GB total — floor 2 GB, headroom 1 GB), 8 threads
    /// reserve 256 MB entries concurrently behind a barrier;
    /// exactly 4 are granted (4 x 256 MB == the 1 GB headroom)
    /// and the rest are refused — the guard counts outstanding
    /// reservations, so the check-then-write race is closed for
    /// our own writers. No files are written: `reserve` is the
    /// unit under test.
    #[test]
    fn free_space_guard_counts_outstanding_reservations() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let dir = test_dir("t22-guard-reservations");
        // Budget 4 GB — far above the 1 GB guard headroom, so
        // the guard (not the budget) is the binding constraint.
        let cache = Arc::new(DiskCache::open(dir, 4 * 1024 * 1024 * 1024));
        cache.set_free_space_override(3 * 1024 * 1024 * 1024, 10 * 1024 * 1024 * 1024);
        let entry_size = 256 * 1024 * 1024u64;
        let attempt = Arc::new(std::sync::Barrier::new(8));
        let attempted = Arc::new(std::sync::Barrier::new(9));
        let measured = Arc::new(std::sync::Barrier::new(9));
        let granted = Arc::new(AtomicU64::new(0));
        let mut handles = Vec::new();
        for t in 0..8u64 {
            let cache = Arc::clone(&cache);
            let attempt = Arc::clone(&attempt);
            let attempted = Arc::clone(&attempted);
            let measured = Arc::clone(&measured);
            let granted = Arc::clone(&granted);
            handles.push(std::thread::spawn(move || {
                // All 8 attempt at once, so every reservation
                // is outstanding while the others decide.
                attempt.wait();
                let reservation =
                    cache.reserve(EntryType::Texture, test_key_hash(500 + t), entry_size);
                if reservation.is_some() {
                    granted.fetch_add(1, Ordering::SeqCst);
                }
                // All 8 have attempted; hold the reservation
                // while the main thread measures.
                attempted.wait();
                measured.wait();
                // Dropped here: released, bytes returned.
                drop(reservation);
            }));
        }
        // All 8 attempts have landed; the workers are holding
        // their reservations at the `measured` barrier.
        attempted.wait();
        let n = granted.load(Ordering::SeqCst);
        // Exactly 4 x 256 MB == the 1 GB headroom (the guard
        // allows landing exactly on the floor).
        assert_eq!(n, 4, "guard grants exactly the headroom");
        assert_eq!(
            cache.reserved_bytes(),
            4 * entry_size,
            "granted total never exceeds free - floor"
        );
        // Release the workers; they drop their reservations.
        measured.wait();
        for h in handles {
            h.join().expect("worker thread");
        }
        assert_eq!(cache.reserved_bytes(), 0, "all reservations returned");
        assert_eq!(cache.accounted_bytes(), 0, "nothing accounted after release");
    }

    /// T18 `decoder_change_invalidates_bakes` (rev2 §2.13): a
    /// bake entry written at texture version N is a miss at
    /// texture version N+1 with the bake version unchanged
    /// (the §2.11.4 coupling — a decoder change invalidates
    /// bakes automatically), and a hit at version N with all
    /// other inputs matching (no over-invalidation). Part C
    /// closes the symmetry: a bake-version bump invalidates
    /// bake entries too (§2.11.5).
    #[test]
    fn decoder_change_invalidates_bakes() {
        let dir = test_dir("t18-bake-coupling");
        let cache = test_cache(dir.clone(), 64 * 1024 * 1024);
        let payload = vec![0x77u8; 1024 * 1024 * 4];
        let n = TEXTURE_CACHE_FORMAT_VERSION;
        // Part A — invalidates: written at N, read at N+1.
        let e1 = test_key_hash(401);
        assert!(write_bake(&cache, e1, 0xAAAA, n, &payload));
        cache.set_texture_version(n + 1);
        assert!(cache.read(&expect_bake(e1, 0xAAAA)).is_none(), "miss at N+1");
        assert_eq!(cache.stats().stale, 1, "counted stale, not corrupt");
        assert!(
            !dir.join(entry_relative_path(e1)).exists(),
            "stale entry deleted"
        );
        // Part B — does not over-invalidate: written at N,
        // read at N (bake version unchanged throughout).
        cache.set_texture_version(n);
        let e2 = test_key_hash(402);
        assert!(write_bake(&cache, e2, 0xBBBB, n, &payload));
        let hit = cache.read(&expect_bake(e2, 0xBBBB)).expect("hit at N");
        assert_eq!(hit.data, payload);
        assert_eq!(cache.stats().hits, 1);
        // Part C — the bake version: a bake-version bump
        // invalidates bake entries too (§2.11.5).
        cache.set_bake_version(BAKE_CACHE_FORMAT_VERSION + 1);
        assert!(
            cache.read(&expect_bake(e2, 0xBBBB)).is_none(),
            "miss at bake N+1"
        );
        assert_eq!(cache.stats().stale, 2);
    }

    /// C0 (§122): the per-type split counters in `read` —
    /// texture hits/misses and bake hits/misses increment
    /// independently (absent, stale, and hit paths), and the
    /// combined counters stay their exact sum. Instrumentation
    /// only: the reads behave exactly as before.
    #[test]
    fn c0_split_counters_track_entry_types() {
        let dir = test_dir("c0-split-counters");
        let cache = test_cache(dir, 64 * 1024 * 1024);
        // Texture: one hit, one absent miss, one stale miss.
        let tex_payload = vec![0x42u8; 1024];
        let tex_key = test_key_hash(700);
        assert!(write_texture(
            &cache,
            tex_key,
            0x1111,
            0,
            &tex_payload,
            16,
            16,
            1
        ));
        assert!(
            cache.read(&expect_texture(tex_key, 0x1111, 0)).is_some(),
            "texture hit"
        );
        assert!(
            cache
                .read(&expect_texture(test_key_hash(701), 0x2222, 0))
                .is_none(),
            "absent texture miss"
        );
        assert!(
            cache.read(&expect_texture(tex_key, 0x9999, 0)).is_none(),
            "stale texture miss (source hash moved on)"
        );
        // Bake: one hit, one absent miss.
        let bake_payload = vec![0x24u8; 1024 * 1024 * 4];
        let bake_key = test_key_hash(702);
        assert!(write_bake(
            &cache,
            bake_key,
            0x3333,
            TEXTURE_CACHE_FORMAT_VERSION,
            &bake_payload
        ));
        assert!(
            cache.read(&expect_bake(bake_key, 0x3333)).is_some(),
            "bake hit"
        );
        assert!(
            cache
                .read(&expect_bake(test_key_hash(703), 0x4444))
                .is_none(),
            "absent bake miss"
        );
        let stats = cache.stats();
        assert_eq!(stats.texture_hits, 1);
        assert_eq!(stats.texture_misses, 2, "absent + stale both count");
        assert_eq!(stats.bake_hits, 1);
        assert_eq!(stats.bake_misses, 1);
        assert_eq!(stats.facetint_hits, 0);
        assert_eq!(stats.facetint_misses, 0);
        // The combined counters are the exact sum of the split.
        assert_eq!(
            stats.hits,
            stats.texture_hits + stats.bake_hits + stats.facetint_hits
        );
        assert_eq!(
            stats.misses,
            stats.texture_misses + stats.bake_misses + stats.facetint_misses
        );
        assert_eq!(stats.hits, 2);
        assert_eq!(stats.misses, 3);
        assert_eq!(stats.stale, 1, "the stale texture miss counted stale");
    }

    /// C0 (§122): a guard rejection decided by `reserve_decide`
    /// carries the full measured record — raw free, total,
    /// outstanding reservations, effective free (raw −
    /// reserved), and the floor — so the decision line's
    /// arithmetic is checkable from the log. Pure decision
    /// path; no log I/O involved.
    /// REWORKED for C1 (§122): the original numbers (40 GB
    /// free of 512 GB) only rejected under the pre-C1 floor
    /// (51.2 GB); under C1's 4 GiB cap they admit. The fake
    /// volume keeps the phone's 512 GB shape, but raw free is
    /// now 8 GiB with 5 GiB reserved: effective free is 3 GiB
    /// and the 1 GiB write would leave 2 GiB — below the
    /// 4 GiB floor. The reservation term is what trips the
    /// guard here (8 GiB raw alone would admit), which makes
    /// the record's raw − reserved = effective arithmetic the
    /// point of the test, as before.
    #[test]
    fn c0_guard_rejection_record_carries_numbers() {
        let dir = test_dir("c0-guard-record");
        let cache = DiskCache::open(dir, 4 * 1024 * 1024 * 1024);
        let gb = 1024 * 1024 * 1024u64;
        cache.set_free_space_override(8 * gb, 512 * gb);
        let mut accounting = cache
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // 5 GB already reserved by other writers: the guard
        // charges it against the raw free space.
        accounting.reserved_bytes = 5 * gb;
        let outcome = cache.reserve_decide(&mut accounting, test_key_hash(800), gb);
        match outcome {
            ReserveOutcome::GuardTripped { record } => {
                assert_eq!(record.size, gb);
                assert_eq!(record.free_raw, Some(8 * gb));
                assert_eq!(record.total, Some(512 * gb));
                assert_eq!(record.reserved, 5 * gb);
                assert_eq!(record.effective_free, Some(3 * gb));
                assert_eq!(record.floor, Some(4 * gb));
            }
            _ => panic!("expected GuardTripped"),
        }
        // The refused decision mutated nothing: the outstanding
        // reservations are as they were, and no entry appeared.
        assert_eq!(accounting.reserved_bytes, 5 * gb);
        assert!(accounting.entries.is_empty());
    }

    /// C0 (§122): the other two `reserve_decide` refusals
    /// carry their reasons and records — budget_full (the
    /// guard passes; eviction cannot help because outstanding
    /// reservations hold the accounted bytes) and
    /// volume_unmeasurable (fail closed, no numbers).
    #[test]
    fn c0_budget_full_and_unmeasurable_records() {
        let gb = 1024 * 1024 * 1024u64;
        // Budget-full: budget 1,000 bytes, all of it held by an
        // outstanding reservation (accounted, no entries to
        // evict); the guard's fake volume is generous.
        let dir = test_dir("c0-budget-full");
        let cache = DiskCache::open(dir, 1000);
        cache.set_free_space_override(100 * gb, 200 * gb);
        let mut accounting = cache
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        accounting.accounted_bytes = 1000;
        accounting.reserved_bytes = 1000;
        let outcome = cache.reserve_decide(&mut accounting, test_key_hash(801), 100);
        match outcome {
            ReserveOutcome::Refused { reason, record } => {
                assert_eq!(reason, ReserveRefusal::BudgetFull);
                assert_eq!(record.size, 100);
                assert_eq!(record.free_raw, Some(100 * gb));
                assert_eq!(record.total, Some(200 * gb));
                assert_eq!(record.reserved, 1000);
                assert_eq!(record.effective_free, Some(100 * gb - 1000));
                // C1 (§122): a 200 GB volume's floor is the
                // 4 GiB cap (pre-C1 this asserted 20 GB).
                assert_eq!(record.floor, Some(4 * gb));
            }
            _ => panic!("expected Refused (budget_full)"),
        }
        drop(accounting);

        // Volume-unmeasurable: no override, and the cache dir
        // deleted after open so statvfs fails — fail closed
        // with an unmeasured record. (`reserve_decide` is
        // called directly: `reserve` would recreate the
        // directory first, §2.9.)
        let dir2 = test_dir("c0-unmeasurable");
        let cache2 = DiskCache::open(dir2.clone(), 64 * 1024 * 1024);
        std::fs::remove_dir_all(&dir2).expect("remove cache dir");
        let mut accounting2 = cache2
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let outcome2 = cache2.reserve_decide(&mut accounting2, test_key_hash(802), 100);
        match outcome2 {
            ReserveOutcome::Refused { reason, record } => {
                assert_eq!(reason, ReserveRefusal::VolumeUnmeasurable);
                assert_eq!(record.size, 100);
                assert_eq!(record.free_raw, None);
                assert_eq!(record.total, None);
                assert_eq!(record.reserved, 0);
                assert_eq!(record.effective_free, None);
                assert_eq!(record.floor, None);
            }
            _ => panic!("expected Refused (volume_unmeasurable)"),
        }
    }

    /// C0 (§122): every refusal reason and entry type has its
    /// stable log token — the decision lines are grepped by
    /// these strings.
    #[test]
    fn c0_refusal_reason_tokens_are_stable() {
        assert_eq!(ReserveRefusal::GuardFloor.token(), "guard_floor");
        assert_eq!(
            ReserveRefusal::VolumeUnmeasurable.token(),
            "volume_unmeasurable"
        );
        assert_eq!(ReserveRefusal::Oversize.token(), "oversize");
        assert_eq!(ReserveRefusal::BudgetZero.token(), "budget_zero");
        assert_eq!(ReserveRefusal::KeyInFlight.token(), "key_in_flight");
        assert_eq!(ReserveRefusal::BudgetFull.token(), "budget_full");
        assert_eq!(entry_type_token(EntryType::Texture), "texture");
        assert_eq!(entry_type_token(EntryType::Bake), "bake");
    }

    /// Guard behaviour at the phone's volume scale. Written
    /// for C0 (§122) to pin that 93 GB free ADMITS at 512 GB
    /// total — the nk7n trip could not be explained by the
    /// percentage floor at 93 GB free. REWORKED for C1
    /// (§122/§124): the vxab run then measured the real
    /// condition — 44.7 GB free against the 49.3 GB floor
    /// (total/10 on the phone's 492,935,577,600-byte volume),
    /// reserved = 0 on all 254 rejections — and Dylan's C1
    /// formula caps the floor at 4 GiB. The pre-C1 assertions
    /// that pinned the 51.2 GB boundary and the 40 GB refusal
    /// are replaced by the C1 boundary and the C1 admission
    /// at the same volume scale; the 93 GB admission is
    /// unchanged. The exact vxab bytes are pinned by
    /// `c1_vxab_condition_admits`.
    #[test]
    fn c0_guard_at_phone_volume_scale() {
        let gb = 1024 * 1024 * 1024u64;
        // 93 GB free of 512 GB: admits even a large write.
        assert!(free_space_guard_allows(93 * gb, 512 * gb, gb));
        // The C1 floor at this scale is the 4 GiB cap: landing
        // exactly on the floor after the write is admitted.
        assert!(free_space_guard_allows(4 * gb + gb, 512 * gb, gb));
        // One byte under the floor after the write: refused.
        assert!(!free_space_guard_allows(4 * gb + gb - 1, 512 * gb, gb));
        // 40 GB free: REFUSED pre-C1 (the percentage term
        // bound at 51.2 GB); under C1 it admits — the vxab
        // fix at round numbers.
        assert!(free_space_guard_allows(40 * gb, 512 * gb, gb));
    }

    /// C1 (§122): the guard floor curve — Dylan's formula
    /// max(2 GiB, min(total/10, 4 GiB)) pinned across the
    /// volume range: the 2 GiB minimum binds on small
    /// volumes, the percentage term rises through 30 GiB,
    /// and the 4 GiB cap binds at 40 GiB and above —
    /// including the phone's exact total from the vxab run
    /// (§124), whose pre-C1 floor was 49,293,557,760.
    #[test]
    fn c1_guard_floor_curve() {
        let gb = 1024 * 1024 * 1024u64;
        assert_eq!(guard_floor_bytes(512 * gb), 4 * gb);
        assert_eq!(guard_floor_bytes(492_935_577_600), 4 * gb);
        assert_eq!(guard_floor_bytes(100 * gb), 4 * gb);
        assert_eq!(guard_floor_bytes(40 * gb), 4 * gb);
        assert_eq!(guard_floor_bytes(30 * gb), 3 * gb);
        assert_eq!(guard_floor_bytes(20 * gb), 2 * gb);
        assert_eq!(guard_floor_bytes(10 * gb), 2 * gb);
    }

    /// C1 (§122/§124): the vxab condition, behaviorally. The
    /// v0.4.32 run measured free 44,731,260,928 of total
    /// 492,935,577,600 on the cache volume and refused every
    /// write (254/254 guard_floor, reserved = 0) — including
    /// writes of 22,369,744 bytes — because the pre-C1 floor
    /// was 49,293,557,760. Under C1 the same write is
    /// ADMITTED through the real decision path, and the C0
    /// decision record carries the new 4 GiB floor.
    #[test]
    fn c1_vxab_condition_admits() {
        let free = 44_731_260_928u64;
        let total = 492_935_577_600u64;
        let size = 22_369_744u64;
        // Pure guard: free − size is far above the 4 GiB
        // floor (and was below the old total/10 floor).
        assert!(free_space_guard_allows(free, total, size));
        // The real decision path agrees, and its record
        // carries the C1 floor with the run's exact numbers.
        let dir = test_dir("c1-vxab-admits");
        let cache = DiskCache::open(dir, 8 * 1024 * 1024 * 1024);
        cache.set_free_space_override(free, total);
        let mut accounting = cache
            .accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let outcome = cache.reserve_decide(&mut accounting, test_key_hash(900), size);
        match outcome {
            ReserveOutcome::Granted { record, .. } => {
                assert_eq!(record.size, size);
                assert_eq!(record.free_raw, Some(free));
                assert_eq!(record.total, Some(total));
                assert_eq!(record.reserved, 0);
                assert_eq!(record.effective_free, Some(free));
                assert_eq!(record.floor, Some(4 * 1024 * 1024 * 1024));
            }
            _ => panic!("expected Granted under C1"),
        }
    }
}
