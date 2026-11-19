//! Task 2 probe (material round, 2026-11-19): identify the inn
//! objects behind the 51 s SILENT gap in the v0.4.16 phone log.
//!
//! The phone log's inn build runs +20.7 s -> +153.0 s (objects
//! done). Object #274 (WallMountedElkMale) logs at +88.9 s and
//! the next line is a light at +140.2 s — 51 s with NO
//! per-object lines, covering objects #275-318. Per-object
//! lines only fire for idx < 3 or ms > 250, so the gap objects
//! each took < 250 ms — at most 44 x 0.25 s = 11 s of spawn
//! work. The other ~40 s is unexplained by the log.
//!
//! This probe replicates the app's `append_objects` (cell.rs)
//! filter-for-filter over the inn cell's children, then prints
//! objects #270-325 with EDID / model / base type, plus each
//! model NIF's sub-mesh count and texture paths — testing the
//! "slow cluster" theory. The replication is VALIDATED against
//! the phone log: the filtered count must be 437, #274 must be
//! WallMountedElkMale (ref 0x00060200) and #319 must be
//! FireplaceWood01Burning (ref 0x0009dcf0). If validation
//! passes and the gap NIFs are small, no object cluster
//! explains 51 s and the gap is frame overhead / external
//! interference — which the new gap accounting must prove on
//! the next phone run.
//!
//! A dovah-esm example (not dovah-app) so it builds without
//! the dovah-app lib.
//!
//! Usage: cargo run -p dovah-esm --example inn_gap_probe -j 1

use dovah_bsa::BsaArchive;
use dovah_esm::{Group, GroupType, Plugin, Record};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::Path;

const DATA_DIR: &str = "test-data";
const ESM_PATH: &str = "test-data/Skyrim.esm";
const INN_EDID: &str = "RiverwoodSleepingGiantInn";

const FLAG_INITIALLY_DISABLED: u32 = 0x0000_0800;
const FLAG_IS_MARKER: u32 = 0x0080_0000;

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

/// Mirror of cell.rs `ref_enabled` (XESP enable-parent chains).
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

/// One replicated PlacedObject (the fields the probe prints).
struct Placed {
    ref_form_id: u32,
    base_type: String,
    base_edid: String,
    model_path: Option<String>,
    is_actor: bool,
    is_light: bool,
}

/// Mirror of cell.rs `append_objects` (inn cell: interior=true).
fn append_objects(
    records: &[&Record],
    by_form_id: &HashMap<u32, &Record>,
    out: &mut Vec<Placed>,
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
        let is_actor = kind == "ACHR";
        let model_path = if base.type_str() == "ARMO" {
            base.field(b"MOD2")
                .map(|f| f.as_str())
                .or_else(|| base.field(b"MOD4").map(|f| f.as_str()))
        } else {
            base.field(b"MODL").map(|f| f.as_str())
        };
        // Interior: model-less LIGH refs are kept (M14).
        let is_interior_light = base.type_str() == "LIGH";
        if model_path.is_none() && !is_actor && !is_interior_light {
            continue;
        }
        if let Some(path) = &model_path {
            let lower = path.to_ascii_lowercase();
            if lower.starts_with("fx\\") || lower.starts_with("fx/") {
                continue;
            }
        }
        out.push(Placed {
            ref_form_id: r.form_id,
            base_type: base.type_str().to_string(),
            base_edid: base.edid().unwrap_or_default(),
            model_path,
            is_actor,
            is_light: base.type_str() == "LIGH",
        });
    }
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let index = CellIndex::build(&plugin);
    let mut by_form_id: HashMap<u32, &Record> = HashMap::new();
    for record in plugin.all_records() {
        by_form_id.insert(record.form_id, record);
    }
    let inn = plugin
        .all_records()
        .into_iter()
        .find(|r| r.type_str() == "CELL" && r.edid().as_deref() == Some(INN_EDID))
        .expect("inn cell");
    let mut objects: Vec<Placed> = Vec::new();
    append_objects(index.children_of(inn.form_id), &by_form_id, &mut objects);
    println!("inn objects (replicated): {}", objects.len());

    // VALIDATION against the v0.4.16 phone log.
    let mut ok = true;
    if objects.len() != 437 {
        println!("VALIDATION FAIL: count {} != 437", objects.len());
        ok = false;
    }
    let check = |n: usize, edid: &str, form: u32| -> bool {
        match objects.get(n - 1) {
            Some(o) if o.base_edid == edid && o.ref_form_id == form => true,
            Some(o) => {
                println!(
                    "VALIDATION FAIL: #{n} is {} ref 0x{:08x}, expected {edid} ref 0x{form:08x}",
                    o.base_edid, o.ref_form_id
                );
                false
            }
            None => {
                println!("VALIDATION FAIL: #{n} missing");
                false
            }
        }
    };
    ok &= check(274, "WallMountedElkMale", 0x00060200);
    ok &= check(319, "FireplaceWood01Burning", 0x0009dcf0);
    // A few more anchors from the phone log.
    ok &= check(1, "BlackPlane01", 0x0010fed8);
    ok &= check(3, "Embry", 0x0003550c);
    ok &= check(10, "Delphine", 0x00013485);
    ok &= check(48, "Orgnar", 0x00013486);
    ok &= check(435, "SteelArrow", 0x000a0d74);
    println!(
        "replication validation: {}",
        if ok { "PASS — order matches the phone log" } else { "FAIL" }
    );

    let mut archives = Archives::open_all(Path::new(DATA_DIR));
    let mut nif_cache: HashMap<String, (usize, Vec<String>)> = HashMap::new();

    // The gap is 1-based #275-318; print a margin either side.
    for (i, obj) in objects.iter().enumerate() {
        let n = i + 1;
        if !(270..=325).contains(&n) {
            continue;
        }
        let model = obj.model_path.as_deref().unwrap_or("-");
        let mut extra = String::new();
        if obj.is_actor {
            extra.push_str(" [ACTOR]");
        }
        if obj.is_light {
            extra.push_str(" [LIGHT]");
        }
        if let Some(path) = &obj.model_path {
            let nif_path = format!("meshes\\{path}");
            let (subs, textures) = match nif_cache.get(&nif_path) {
                Some(cached) => cached.clone(),
                None => {
                    let mut found = (0usize, Vec::new());
                    if let Some(bytes) = archives.read_file(&nif_path) {
                        if let Ok(nif) = dovah_nif::NifFile::from_bytes(&bytes) {
                            let subs = nif.meshes();
                            found.0 = subs.len();
                            for sub in &subs {
                                if let Some(d) = &sub.textures.diffuse {
                                    found.1.push(format!("D:{d}"));
                                }
                                if let Some(n) = &sub.textures.normal {
                                    found.1.push(format!("N:{n}"));
                                }
                            }
                        }
                    }
                    nif_cache.insert(nif_path, found.clone());
                    found
                }
            };
            extra.push_str(&format!(" [{} sub-meshes]", subs));
            for t in &textures {
                extra.push_str(&format!(" {t}"));
            }
        }
        println!(
            "#{n} ref 0x{:08x} {} [{}] model {}{}",
            obj.ref_form_id, obj.base_edid, obj.base_type, model, extra
        );
    }

    let gap = &objects[274..318];
    let actors = gap.iter().filter(|o| o.is_actor).count();
    let lights = gap.iter().filter(|o| o.is_light).count();
    println!(
        "\ngap #275-318: {} objects, {actors} actors, {lights} lights",
        gap.len()
    );
}
