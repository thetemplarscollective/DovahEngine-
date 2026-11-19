//! Material-profile probe (material round, 2026-11-19): measure
//! WHERE the material-creation time goes, before designing the
//! ANR fix. Answers three questions from real data:
//!
//! 1. REDUNDANCY: the material cache dedupes by full key
//!    (texture paths + roughness/reflectance/shader/alpha).
//!    How many DISTINCT material keys reference each texture
//!    path? If a texture is decoded N times under N keys, a
//!    texture cache by path saves (N-1)/N of its decode cost.
//! 2. PER-TEXTURE COST: for the worst objects' NIFs
//!    (MountainCliff03 5029 ms desktop / 11823 ms phone,
//!    WalkwayCEntWall01, RockCairn01Snow, Farmhouse04,
//!    DirtCliffsIsland01), time the convert functions
//!    (BSA read vs DDS decode vs normal-map reconstruct) per
//!    texture, with dimensions / mip counts. Decides whether
//!    sub-mesh chunking alone can cap a frame under 1 s.
//! 3. SUB-MESH COUNTS for the worst NIFs: if MountainCliff03
//!    is ONE sub-mesh, sub-mesh chunking does nothing for it
//!    and the fix must be cache and/or worker-thread decode.
//!
//! A dovah-esm example (not dovah-app) so it builds without
//! the dovah-app lib. The material key mirrors scene.rs
//! `MaterialCacheKey` field-for-field, and the decode loops
//! mirror convert.rs `dds_to_bevy_image` /
//! `dds_normal_to_bevy_image` / `dds_multiply_to_bevy_image`
//! operation-for-operation (same mip loop, same per-texel
//! invert + Z-reconstruct + bilinear multiply) — only the
//! Bevy `Image` wrapper is skipped (a struct wrap, ~0 cost).
//!
//! Usage: cargo run -p dovah-esm --example material_profile_probe -j 1

use dovah_bsa::BsaArchive;
use dovah_esm::{Group, GroupType, Plugin, Record};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::Path;
use std::time::Instant;

const DATA_DIR: &str = "test-data";
const ESM_PATH: &str = "test-data/Skyrim.esm";
const INN_EDID: &str = "RiverwoodSleepingGiantInn";
const CELL_SIZE_UNITS: f32 = 4096.0;
const CENTRE: (i32, i32) = (5, -11);
const PERSISTENT_CELL_FORM_ID: u32 = 0x00000d74;

const FLAG_INITIALLY_DISABLED: u32 = 0x0000_0800;
const FLAG_IS_MARKER: u32 = 0x0080_0000;

/// NIFs to profile in depth (the desktop exterior's worst
/// objects, from lag-render-hud-ext-ruffle60.log).
const WORST_NIFS: &[&str] = &[
    "meshes\\Landscape\\Mountains\\MountainCliff03.nif",
    "meshes\\Architecture\\Farmhouse\\Walkway\\WalkwayCEntWall01.nif",
    "meshes\\Landscape\\Rocks\\Cairns\\RockCairn01.nif",
    "meshes\\Architecture\\Farmhouse\\Farmhouse04.nif",
    "meshes\\Landscape\\DirtCliffs\\DirtCliffsIsland01.nif",
    "meshes\\Landscape\\Rocks\\RockL03.nif",
    "meshes\\Landscape\\Trees\\TreePineForest02.nif",
    "meshes\\Effects\\FXCreekFlatLong01.nif",
];

fn normalize(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn form_id_from_field(record: &Record, field_type: &[u8; 4]) -> Option<u32> {
    let field = record.field(field_type)?;
    if field.data.len() != 4 {
        return None;
    }
    Some(u32::from_le_bytes(field.data[0..4].try_into().unwrap()))
}

fn parse_placement(data: &[u8]) -> Option<([f32; 3], [f32; 3])> {
    if data.len() != 24 {
        return None;
    }
    let f = |i: usize| f32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    Some(([f(0), f(1), f(2)], [f(3), f(4), f(5)]))
}

fn is_interior(cell: &Record) -> bool {
    cell.field(b"DATA")
        .and_then(|f| f.data.first())
        .map(|b| b & 0x01 != 0)
        .unwrap_or(false)
}

/// Mirror of cell.rs `ref_enabled`.
fn ref_enabled(record: &Record, by_form_id: &HashMap<u32, &Record>, depth: u8) -> bool {
    if record.flags & FLAG_INITIALLY_DISABLED != 0 {
        return false;
    }
    let Some(xesp) = record.field(b"XESP") else {
        return true;
    };
    if xesp.data.len() < 5 || depth >= 8 {
        return true;
    }
    let parent_id = u32::from_le_bytes(xesp.data[0..4].try_into().unwrap());
    let opposite = xesp.data[4] & 1 != 0;
    let Some(parent) = by_form_id.get(&parent_id) else {
        return true;
    };
    ref_enabled(parent, by_form_id, depth + 1) != opposite
}

/// Mirror of cell.rs `is_marker_base`.
fn is_marker_base(base: &Record) -> bool {
    let edid = base.edid().unwrap_or_default();
    if edid.starts_with("XMarker") || edid.ends_with("Marker") {
        return true;
    }
    if let Some(model) = base.field(b"MODL").map(|f| f.as_str()) {
        let lower = model.to_lowercase();
        let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
        if file.starts_with("marker") || file.contains("leanmarker") {
            return true;
        }
    }
    false
}

struct CellIndex<'a> {
    children: HashMap<u32, Vec<&'a Record>>,
}

impl<'a> CellIndex<'a> {
    fn build(plugin: &'a Plugin) -> Self {
        let mut index = CellIndex {
            children: HashMap::new(),
        };
        for group in &plugin.groups {
            index.scan(group);
        }
        index
    }

    fn scan(&mut self, group: &'a Group) {
        if matches!(
            group.group_type,
            GroupType::CellChildren
                | GroupType::CellPersistentChildren
                | GroupType::CellTemporaryChildren
        ) {
            if let Some(cell_id) = group.label_form_id() {
                let entry = self.children.entry(cell_id).or_default();
                for r in group.records() {
                    entry.push(r);
                }
            }
        }
        for subgroup in group.subgroups() {
            self.scan(subgroup);
        }
    }

    fn children_of(&self, cell_id: u32) -> &[&'a Record] {
        self.children
            .get(&cell_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

struct Archives {
    archives: Vec<BsaArchive<File>>,
    index: HashMap<String, Vec<usize>>,
}

impl Archives {
    fn open_all(data_dir: &Path) -> Self {
        let mut paths: Vec<_> = fs::read_dir(data_dir)
            .expect("read data dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .map(|e| e.eq_ignore_ascii_case("bsa"))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();
        let mut out = Archives {
            archives: Vec::new(),
            index: HashMap::new(),
        };
        for path in paths {
            if let Ok(archive) = BsaArchive::open(&path) {
                let idx = out.archives.len();
                for stored in archive.list() {
                    out.index.entry(normalize(stored)).or_default().push(idx);
                }
                out.archives.push(archive);
            }
        }
        out
    }

    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        let idx = *self.index.get(&normalize(path))?.first()?;
        if let Ok(bytes) = self.archives[idx].extract(path) {
            return Some(bytes);
        }
        let stored: String = self.archives[idx]
            .list()
            .into_iter()
            .find(|s| normalize(s) == normalize(path))?
            .to_string();
        self.archives[idx].extract(&stored).ok()
    }
}

/// Mirror of cell.rs `append_objects` — but only the model path
/// matters here (the NIF set), so actors are skipped (their
/// parts resolve via the NPC outfit chain, not MODL).
fn collect_nif_paths(
    records: &[&Record],
    by_form_id: &HashMap<u32, &Record>,
    interior: bool,
    out: &mut HashSet<String>,
) {
    for r in records {
        let kind = r.type_str();
        if kind != "REFR" && kind != "ACHR" {
            continue;
        }
        if !ref_enabled(r, by_form_id, 0) {
            continue;
        }
        if r.flags & FLAG_IS_MARKER != 0 {
            continue;
        }
        if r.field(b"DATA")
            .and_then(|f| parse_placement(&f.data))
            .is_none()
        {
            continue;
        }
        let Some(base_id) = form_id_from_field(r, b"NAME") else {
            continue;
        };
        let Some(base) = by_form_id.get(&base_id) else {
            continue;
        };
        if is_marker_base(base) {
            continue;
        }
        // Actors' parts resolve via the outfit chain — skip
        // here; the worst offenders are static geometry.
        if kind == "ACHR" {
            continue;
        }
        let model_path = if base.type_str() == "ARMO" {
            base.field(b"MOD2")
                .map(|f| f.as_str())
                .or_else(|| base.field(b"MOD4").map(|f| f.as_str()))
        } else {
            base.field(b"MODL").map(|f| f.as_str())
        };
        let is_interior_light = interior && base.type_str() == "LIGH";
        if model_path.is_none() && !is_interior_light {
            continue;
        }
        if let Some(path) = &model_path {
            let lower = path.to_ascii_lowercase();
            if lower.starts_with("fx\\") || lower.starts_with("fx/") {
                continue;
            }
            out.insert(format!("meshes\\{path}"));
        }
    }
}

// --- convert.rs mirrors (M1b) ---

const DEFAULT_ROUGHNESS: f32 = 0.9;
const DEFAULT_REFLECTANCE: f32 = 0.5;

/// Mirror of convert::skyrim_roughness.
fn skyrim_roughness(glossiness: f32) -> f32 {
    if !glossiness.is_finite() || glossiness <= 1.0 {
        return 0.95;
    }
    let t = (glossiness.ln() / 500.0f32.ln()).clamp(0.0, 1.0);
    (0.95 - 0.20 * t).clamp(0.75, 0.95)
}

/// Mirror of convert::skyrim_reflectance.
fn skyrim_reflectance(specular_strength: f32) -> f32 {
    if !specular_strength.is_finite() || specular_strength <= 0.0 {
        return DEFAULT_REFLECTANCE;
    }
    (0.5 * specular_strength.sqrt()).clamp(0.15, 1.0)
}

/// The material-cache key as a string — mirrors scene.rs
/// `MaterialCacheKey` field-for-field.
fn material_key(sub: &dovah_nif::Mesh) -> String {
    let (roughness, reflectance, spec_tint, shader_type) = match &sub.shader_material {
        Some(s) => (
            skyrim_roughness(s.glossiness),
            skyrim_reflectance(s.specular_strength),
            s.specular_color,
            s.shader_type,
        ),
        None => (
            DEFAULT_ROUGHNESS,
            DEFAULT_REFLECTANCE,
            [1.0, 1.0, 1.0],
            u32::MAX,
        ),
    };
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{}|{}|{}|{:?}",
        sub.textures.diffuse,
        sub.textures.gradient,
        sub.textures.normal,
        sub.alpha_cutoff.map(f32::to_bits),
        sub.alpha_blend,
        sub.unlit,
        sub.emissive.map(f32::to_bits),
        roughness.to_bits(),
        reflectance.to_bits(),
        shader_type,
        spec_tint.map(f32::to_bits),
    )
}

// --- convert.rs decode-loop mirrors (timing-faithful) ---

/// Mirror of convert::invert_normal_x.
fn invert_normal_x(data: &mut [u8]) {
    for px in data.as_chunks_mut::<4>().0 {
        px[0] = 255 - px[0];
    }
}

/// Mirror of convert::reconstruct_normal_z.
fn reconstruct_normal_z(data: &mut [u8]) {
    for px in data.as_chunks_mut::<4>().0 {
        let x = px[0] as f32 / 255.0 * 2.0 - 1.0;
        let y = px[1] as f32 / 255.0 * 2.0 - 1.0;
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        px[2] = ((z + 1.0) / 2.0 * 255.0).round() as u8;
    }
}

/// Mirror of convert::multiply_rgba8.
fn multiply_rgba8(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    grad: &[u8],
    grad_w: u32,
    grad_h: u32,
) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    let gw = grad_w as f32;
    let gh = grad_h as f32;
    for y in 0..src_h {
        for x in 0..src_w {
            let u = ((x as f32 + 0.5) / src_w as f32).rem_euclid(1.0);
            let v = ((y as f32 + 0.5) / src_h as f32).rem_euclid(1.0);
            let fx = u * gw - 0.5;
            let fy = v * gh - 0.5;
            let x0 = fx.floor() as i32;
            let y0 = fy.floor() as i32;
            let tx = fx - x0 as f32;
            let ty = fy - y0 as f32;
            let sample = |ix: i32, iy: i32, c: usize| -> f32 {
                let gx = ix.rem_euclid(grad_w as i32) as usize;
                let gy = iy.rem_euclid(grad_h as i32) as usize;
                grad[(gy * grad_w as usize + gx) * 4 + c] as f32
            };
            let idx = ((y * src_w + x) * 4) as usize;
            for c in 0..4 {
                let g00 = sample(x0, y0, c);
                let g10 = sample(x0 + 1, y0, c);
                let g01 = sample(x0, y0 + 1, c);
                let g11 = sample(x0 + 1, y0 + 1, c);
                let g =
                    (g00 * (1.0 - tx) + g10 * tx) * (1.0 - ty) + (g01 * (1.0 - tx) + g11 * tx) * ty;
                let s = src[idx + c] as f32;
                out[idx + c] = ((s * g / 255.0).round() as u32).min(255) as u8;
            }
        }
    }
    out
}

/// Mirror of convert::dds_to_bevy_image minus the Bevy wrap:
/// decode ALL mip levels, concatenate. Returns (levels, bytes).
fn decode_diffuse(bytes: &[u8]) -> Option<(u32, usize)> {
    let dds = dovah_dds::DdsImage::from_bytes(bytes).ok()?;
    let mut total = 0usize;
    let mut levels = 0u32;
    for level in 0..dds.mip_map_count {
        match dds.decode(level) {
            Ok(decoded) => {
                total += decoded.data.len();
                levels += 1;
            }
            Err(_) => break,
        }
    }
    if levels == 0 {
        return None;
    }
    Some((levels, total))
}

/// Mirror of convert::dds_normal_to_bevy_image minus the wrap.
fn decode_normal(bytes: &[u8]) -> Option<(u32, usize)> {
    let dds = dovah_dds::DdsImage::from_bytes(bytes).ok()?;
    let mut total = 0usize;
    let mut levels = 0u32;
    for level in 0..dds.mip_map_count {
        match dds.decode(level) {
            Ok(mut decoded) => {
                invert_normal_x(&mut decoded.data);
                reconstruct_normal_z(&mut decoded.data);
                total += decoded.data.len();
                levels += 1;
            }
            Err(_) => break,
        }
    }
    if levels == 0 {
        return None;
    }
    Some((levels, total))
}

/// Mirror of convert::dds_multiply_to_bevy_image minus the wrap.
fn decode_multiply(source: &[u8], gradient: &[u8]) -> Option<(u32, usize)> {
    let src = dovah_dds::DdsImage::from_bytes(source).ok()?;
    let grad = match dovah_dds::DdsImage::from_bytes(gradient) {
        Ok(g) => g,
        Err(_) => return decode_diffuse(source),
    };
    let mut total = 0usize;
    let mut levels = 0u32;
    for level in 0..src.mip_map_count {
        let Ok(decoded) = src.decode(level) else {
            break;
        };
        let grad_level = level.min(grad.mip_map_count.saturating_sub(1));
        let Ok(grad_decoded) = grad.decode(grad_level) else {
            return decode_diffuse(source);
        };
        total += multiply_rgba8(
            &decoded.data,
            decoded.width,
            decoded.height,
            &grad_decoded.data,
            grad_decoded.width,
            grad_decoded.height,
        )
        .len();
        levels += 1;
    }
    if levels == 0 {
        return None;
    }
    Some((levels, total))
}

fn dds_header(bytes: &[u8]) -> String {
    dovah_dds::DdsImage::from_bytes(bytes)
        .map(|h| format!("{}x{} {} mips", h.width, h.height, h.mip_map_count))
        .unwrap_or_else(|_| "?".to_string())
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let index = CellIndex::build(&plugin);
    let mut by_form_id: HashMap<u32, &Record> = HashMap::new();
    for record in plugin.all_records() {
        by_form_id.insert(record.form_id, record);
    }

    // Exterior grid map by median ref position (texture_resolve).
    let mut exterior_by_grid: HashMap<(i32, i32), &Record> = HashMap::new();
    for record in plugin.all_records() {
        if record.type_str() != "CELL" || is_interior(record) {
            continue;
        }
        let recs = index.children_of(record.form_id);
        let mut xs: Vec<f32> = Vec::new();
        let mut ys: Vec<f32> = Vec::new();
        for r in recs {
            if r.type_str() != "REFR" && r.type_str() != "ACHR" {
                continue;
            }
            if let Some((pos, _)) = r.field(b"DATA").and_then(|f| parse_placement(&f.data)) {
                xs.push(pos[0]);
                ys.push(pos[1]);
            }
        }
        if xs.is_empty() {
            continue;
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let gx = (xs[xs.len() / 2] / CELL_SIZE_UNITS).floor() as i32;
        let gy = (ys[ys.len() / 2] / CELL_SIZE_UNITS).floor() as i32;
        exterior_by_grid.insert((gx, gy), record);
    }

    let mut nif_paths: HashSet<String> = HashSet::new();

    // Inn.
    let inn = plugin
        .all_records()
        .into_iter()
        .find(|r| r.type_str() == "CELL" && r.edid().as_deref() == Some(INN_EDID))
        .expect("inn cell");
    collect_nif_paths(index.children_of(inn.form_id), &by_form_id, true, &mut nif_paths);

    // Exterior 3x3 + persistent in area.
    for dy in -1..=1 {
        for dx in -1..=1 {
            let g = (CENTRE.0 + dx, CENTRE.1 + dy);
            if let Some(cell) = exterior_by_grid.get(&g) {
                collect_nif_paths(index.children_of(cell.form_id), &by_form_id, false, &mut nif_paths);
            }
        }
    }
    let min_x = (CENTRE.0 - 1) as f32 * CELL_SIZE_UNITS;
    let max_x = (CENTRE.0 + 2) as f32 * CELL_SIZE_UNITS;
    let min_y = (CENTRE.1 - 1) as f32 * CELL_SIZE_UNITS;
    let max_y = (CENTRE.1 + 2) as f32 * CELL_SIZE_UNITS;
    let mut persist_in_area = 0usize;
    for r in index.children_of(PERSISTENT_CELL_FORM_ID) {
        if r.type_str() != "REFR" && r.type_str() != "ACHR" {
            continue;
        }
        if let Some((pos, _)) = r.field(b"DATA").and_then(|f| parse_placement(&f.data)) {
            if pos[0] >= min_x && pos[0] < max_x && pos[1] >= min_y && pos[1] < max_y {
                persist_in_area += 1;
            }
        }
    }
    // Collect persistent refs through the same filter.
    let persist_refs: Vec<&Record> = index
        .children_of(PERSISTENT_CELL_FORM_ID)
        .iter()
        .copied()
        .filter(|r| {
            (r.type_str() == "REFR" || r.type_str() == "ACHR")
                && r.field(b"DATA")
                    .and_then(|f| parse_placement(&f.data))
                    .map(|(pos, _)| {
                        pos[0] >= min_x && pos[0] < max_x && pos[1] >= min_y && pos[1] < max_y
                    })
                    .unwrap_or(false)
        })
        .collect();
    collect_nif_paths(&persist_refs, &by_form_id, false, &mut nif_paths);
    println!("persistent refs in area: {persist_in_area}");
    println!("unique NIF paths (non-actor, inn + exterior): {}", nif_paths.len());

    let mut archives = Archives::open_all(Path::new(DATA_DIR));

    let mut material_keys: HashSet<String> = HashSet::new();
    let mut diffuse_paths: HashSet<String> = HashSet::new();
    let mut normal_paths: HashSet<String> = HashSet::new();
    let mut diffuse_users: HashMap<String, HashSet<String>> = HashMap::new();
    let mut normal_users: HashMap<String, HashSet<String>> = HashMap::new();
    let mut total_subs = 0usize;
    let mut drawable_subs = 0usize;
    let mut nifs_parsed = 0usize;
    let mut nifs_missing = 0usize;
    let mut nifs_failed = 0usize;

    for nif_path in &nif_paths {
        let Some(bytes) = archives.read_file(nif_path) else {
            nifs_missing += 1;
            continue;
        };
        let Ok(nif) = dovah_nif::NifFile::from_bytes(&bytes) else {
            nifs_failed += 1;
            continue;
        };
        nifs_parsed += 1;
        for sub in nif.meshes() {
            total_subs += 1;
            if sub.vertices.is_empty() || sub.indices.is_empty() {
                continue;
            }
            drawable_subs += 1;
            let key = material_key(&sub);
            if let Some(d) = &sub.textures.diffuse {
                diffuse_paths.insert(d.clone());
                diffuse_users.entry(d.clone()).or_default().insert(key.clone());
            }
            if let Some(n) = &sub.textures.normal {
                normal_paths.insert(n.clone());
                normal_users.entry(n.clone()).or_default().insert(key.clone());
            }
            material_keys.insert(key);
        }
    }
    println!("nifs parsed: {nifs_parsed}, missing: {nifs_missing}, failed: {nifs_failed}");
    println!("sub-meshes: {total_subs} total, {drawable_subs} drawable");
    println!("distinct material keys: {}", material_keys.len());
    println!("distinct diffuse paths: {}", diffuse_paths.len());
    println!("distinct normal paths: {}", normal_paths.len());

    let diffuse_decodes_today: usize = diffuse_users.values().map(|s| s.len()).sum();
    let normal_decodes_today: usize = normal_users.values().map(|s| s.len()).sum();
    println!("\n=== REDUNDANCY (both cells, non-actor) ===");
    println!(
        "diffuse: {} decodes today (one per key) vs {} unique paths — {:.2}x redundant",
        diffuse_decodes_today,
        diffuse_paths.len(),
        diffuse_decodes_today as f64 / diffuse_paths.len().max(1) as f64
    );
    println!(
        "normal: {} decodes today vs {} unique paths — {:.2}x redundant",
        normal_decodes_today,
        normal_paths.len(),
        normal_decodes_today as f64 / normal_paths.len().max(1) as f64
    );
    let mut by_keys: Vec<(&String, usize)> =
        diffuse_users.iter().map(|(p, s)| (p, s.len())).collect();
    by_keys.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("most-redecoded diffuse textures:");
    for (p, n) in by_keys.iter().take(10) {
        println!("  {n}x  {p}");
    }
    let mut by_keys_n: Vec<(&String, usize)> =
        normal_users.iter().map(|(p, s)| (p, s.len())).collect();
    by_keys_n.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("most-redecoded normal textures:");
    for (p, n) in by_keys_n.iter().take(10) {
        println!("  {n}x  {p}");
    }

    println!("\n=== WORST-NIF PROFILE (convert mirrors) ===");
    for nif_path in WORST_NIFS {
        let Some(bytes) = archives.read_file(nif_path) else {
            println!("{nif_path}: NIF NOT FOUND");
            continue;
        };
        let Ok(nif) = dovah_nif::NifFile::from_bytes(&bytes) else {
            println!("{nif_path}: PARSE FAILED");
            continue;
        };
        let subs = nif.meshes();
        let drawable = subs
            .iter()
            .filter(|s| !s.vertices.is_empty() && !s.indices.is_empty())
            .count();
        println!("\n{nif_path}: {} sub-meshes ({} drawable)", subs.len(), drawable);
        let mut total_read_ms = 0.0;
        let mut total_decode_ms = 0.0;
        for sub in subs.iter().filter(|s| !s.vertices.is_empty() && !s.indices.is_empty()) {
            if let Some(d) = &sub.textures.diffuse {
                let t0 = Instant::now();
                let dbytes = archives.read_file(d);
                let read_ms = t0.elapsed().as_secs_f64() * 1000.0;
                total_read_ms += read_ms;
                if let Some(db) = &dbytes {
                    let t1 = Instant::now();
                    let img = match &sub.textures.gradient {
                        Some(g) => match archives.read_file(g) {
                            Some(gb) => decode_multiply(db, &gb),
                            None => decode_diffuse(db),
                        },
                        None => decode_diffuse(db),
                    };
                    let dec_ms = t1.elapsed().as_secs_f64() * 1000.0;
                    total_decode_ms += dec_ms;
                    let grad = if sub.textures.gradient.is_some() {
                        " +gradient"
                    } else {
                        ""
                    };
                    let ok = if img.is_some() { "ok" } else { "DECODE-FAIL" };
                    println!(
                        "  D {d} [{}] read {read_ms:.0}ms decode {dec_ms:.0}ms{grad} {ok}",
                        dds_header(db)
                    );
                } else {
                    println!("  D {d} [MISSING]");
                }
            }
            if let Some(n) = &sub.textures.normal {
                let t0 = Instant::now();
                let nbytes = archives.read_file(n);
                let read_ms = t0.elapsed().as_secs_f64() * 1000.0;
                total_read_ms += read_ms;
                if let Some(nb) = &nbytes {
                    let t1 = Instant::now();
                    let img = decode_normal(nb);
                    let dec_ms = t1.elapsed().as_secs_f64() * 1000.0;
                    total_decode_ms += dec_ms;
                    let ok = if img.is_some() { "ok" } else { "DECODE-FAIL" };
                    println!(
                        "  N {n} [{}] read {read_ms:.0}ms decode {dec_ms:.0}ms {ok}",
                        dds_header(nb)
                    );
                } else {
                    println!("  N {n} [MISSING]");
                }
            }
        }
        println!("  TOTAL read {total_read_ms:.0}ms decode {total_decode_ms:.0}ms");
    }
}
