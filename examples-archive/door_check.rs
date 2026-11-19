//! Diagnose the misplaced door in the Sleeping Giant Inn (v0.2.4).
//!
//! Dumps every DOOR ref in CELL RiverwoodSleepingGiantInn (0x000133c6):
//! REFR position/rotation/scale, base EDID, model path, OBND — then
//! parses each door NIF, walks its node tree, and compares each
//! shape's world-space bounds under (a) the shape's LOCAL transform
//! only (what the renderer does today) vs (b) the full parent-node
//! chain composed (what the game does). A mismatch between (a) and
//! (b) is the door bug.
//!
//! Usage: cargo run -p dovah-app --example door_check

use bevy::math::{Mat3, Vec3};
use dovah_bsa::BsaArchive;
use dovah_esm::{Group, GroupType, Plugin, Record};
use dovah_nif::{Block, NifFile};
use std::collections::HashMap;
use std::fs::File;

const CELL_EDID: &str = "RiverwoodSleepingGiantInn";
const ESM_PATH: &str = "test-data/Skyrim.esm";

fn form_id_from_field(record: &Record, field_type: &[u8; 4]) -> Option<u32> {
    let field = record.field(field_type)?;
    if field.data.len() != 4 {
        return None;
    }
    Some(u32::from_le_bytes(field.data[0..4].try_into().unwrap()))
}

fn collect_cell_children<'a>(group: &'a Group, form_id: u32, out: &mut Vec<&'a Group>) {
    if group.label_form_id() == Some(form_id)
        && matches!(
            group.group_type,
            GroupType::CellChildren
                | GroupType::CellPersistentChildren
                | GroupType::CellTemporaryChildren
        )
    {
        out.push(group);
    }
    for subgroup in group.subgroups() {
        collect_cell_children(subgroup, form_id, out);
    }
}

fn parse_placement(data: &[u8]) -> Option<([f32; 3], [f32; 3])> {
    if data.len() != 24 {
        return None;
    }
    let f = |i: usize| f32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    Some(([f(0), f(1), f(2)], [f(3), f(4), f(5)]))
}

/// NIF row-major 3x3 -> glam Mat3 (column-major storage).
fn nif_mat3(m: [[f32; 3]; 3]) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(m[0][0], m[1][0], m[2][0]),
        Vec3::new(m[0][1], m[1][1], m[2][1]),
        Vec3::new(m[0][2], m[1][2], m[2][2]),
    )
}

/// One local transform: p' = R * (p * s) + t.
#[derive(Debug, Clone, Copy)]
struct LocalT {
    t: Vec3,
    r: Mat3,
    s: f32,
}

impl LocalT {
    fn identity() -> Self {
        LocalT {
            t: Vec3::ZERO,
            r: Mat3::IDENTITY,
            s: 1.0,
        }
    }
    fn is_identity(&self) -> bool {
        self.t == Vec3::ZERO && self.r == Mat3::IDENTITY && self.s == 1.0
    }
    fn apply(&self, p: Vec3) -> Vec3 {
        self.r * (p * self.s) + self.t
    }
    /// Compose: self AFTER other (self ∘ other).
    fn then(&self, other: &LocalT) -> LocalT {
        LocalT {
            r: self.r * other.r,
            s: self.s * other.s,
            t: self.r * (other.t * self.s) + self.t,
        }
    }
}

fn fmt_t(t: &LocalT) -> String {
    format!(
        "t=({:.1},{:.1},{:.1}) s={:.3} rot={}",
        t.t.x,
        t.t.y,
        t.t.z,
        t.s,
        if t.r == Mat3::IDENTITY {
            "I".to_string()
        } else {
            format!(
                "[{:.2},{:.2},{:.2}]",
                t.r.x_axis, t.r.y_axis, t.r.z_axis
            )
        }
    )
}

/// Walk the NIF tree from `root`, printing nodes/shapes with their
/// local transforms, and for each shape compare local-only vs
/// full-chain vertex bounds (Skyrim units, model space).
fn walk_tree(nif: &NifFile, idx: i32, parent: LocalT, depth: usize, out: &mut Vec<String>) {
    let Some(block) = nif.blocks.get(idx as usize) else {
        return;
    };
    let pad = "  ".repeat(depth);
    match block {
        Block::Node(node) => {
            let local = LocalT {
                t: Vec3::from_array(node.av.translation),
                r: nif_mat3(node.av.rotation),
                s: node.av.scale,
            };
            let composed = parent.then(&local);
            out.push(format!(
                "{pad}NiNode '{}' local [{}]{}",
                node.av.net.name,
                fmt_t(&local),
                if local.is_identity() { "" } else { "  <-- NON-IDENTITY" }
            ));
            for child in &node.children {
                walk_tree(nif, *child, composed, depth + 1, out);
            }
        }
        Block::TriShape(shape) => {
            shape_bounds(nif, idx, &shape.geometry.av.net.name, &shape.geometry.av, parent, depth, out);
        }
        Block::TriStrips(shape) => {
            shape_bounds(nif, idx, &shape.geometry.av.net.name, &shape.geometry.av, parent, depth, out);
        }
        Block::BsLodTriShape(shape) => {
            shape_bounds(nif, idx, &shape.geometry.av.net.name, &shape.geometry.av, parent, depth, out);
        }
        Block::BsTriShape(shape) => {
            shape_bounds(nif, idx, &shape.av.net.name, &shape.av, parent, depth, out);
        }
        Block::BsDynamicTriShape(dynamic) => {
            shape_bounds(nif, idx, &dynamic.shape.av.net.name, &dynamic.shape.av, parent, depth, out);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn shape_bounds(
    nif: &NifFile,
    _idx: i32,
    name: &str,
    av: &dovah_nif::AvObject,
    parent: LocalT,
    depth: usize,
    out: &mut Vec<String>,
) {
    let pad = "  ".repeat(depth);
    let local = LocalT {
        t: Vec3::from_array(av.translation),
        r: nif_mat3(av.rotation),
        s: av.scale,
    };
    let composed = parent.then(&local);
    // Find this shape's vertices via meshes() by name (names are
    // unique enough for a diagnostic).
    let mesh = nif.meshes().into_iter().find(|m| m.name == name);
    let (mut lo_local, mut hi_local) = (
        Vec3::splat(f32::INFINITY),
        Vec3::splat(f32::NEG_INFINITY),
    );
    let (mut lo_full, mut hi_full) = (
        Vec3::splat(f32::INFINITY),
        Vec3::splat(f32::NEG_INFINITY),
    );
    let mut count = 0usize;
    if let Some(mesh) = mesh {
        count = mesh.vertices.len();
        for v in &mesh.vertices {
            let p = Vec3::from_array(*v);
            let pl = local.apply(p);
            let pf = composed.apply(p);
            lo_local = lo_local.min(pl);
            hi_local = hi_local.max(pl);
            lo_full = lo_full.min(pf);
            hi_full = hi_full.max(pf);
        }
    }
    let mismatch = (lo_local - lo_full).length() > 0.01 || (hi_local - hi_full).length() > 0.01;
    out.push(format!(
        "{pad}SHAPE '{name}' ({count} verts) local [{}] parent_identity={}",
        fmt_t(&local),
        parent.is_identity()
    ));
    out.push(format!(
        "{pad}  local-only bounds: min=({:.1},{:.1},{:.1}) max=({:.1},{:.1},{:.1})",
        lo_local.x, lo_local.y, lo_local.z, hi_local.x, hi_local.y, hi_local.z
    ));
    out.push(format!(
        "{pad}  full-chain bounds: min=({:.1},{:.1},{:.1}) max=({:.1},{:.1},{:.1}){}",
        lo_full.x,
        lo_full.y,
        lo_full.z,
        hi_full.x,
        hi_full.y,
        hi_full.z,
        if mismatch { "  <-- MISMATCH" } else { "" }
    ));
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let mut by_form_id: HashMap<u32, &Record> = HashMap::new();
    for record in plugin.all_records() {
        by_form_id.insert(record.form_id, record);
    }
    let cell = plugin
        .all_records()
        .into_iter()
        .find(|r| r.type_str() == "CELL" && r.edid().as_deref() == Some(CELL_EDID))
        .expect("inn cell");
    println!(
        "CELL {} form 0x{:08x}",
        cell.edid().unwrap(),
        cell.form_id
    );
    let mut groups = Vec::new();
    for group in &plugin.groups {
        collect_cell_children(group, cell.form_id, &mut groups);
    }
    let mut placed = Vec::new();
    for group in groups {
        placed.extend(group.records());
    }

    // Open the Meshes BSAs.
    let mut archives: Vec<BsaArchive<File>> = Vec::new();
    let mut index: HashMap<String, (usize, String)> = HashMap::new();
    for name in ["Skyrim_-_Meshes0.bsa", "Skyrim_-_Meshes1.bsa"] {
        let path = format!("test-data/{name}");
        match BsaArchive::open(&path) {
            Ok(archive) => {
                let idx = archives.len();
                for stored in archive.list() {
                    index
                        .entry(stored.replace('\\', "/").to_lowercase())
                        .or_insert((idx, stored.to_string()));
                }
                archives.push(archive);
            }
            Err(e) => eprintln!("warning: could not open {path}: {e}"),
        }
    }

    let mut doors = 0usize;
    for r in placed {
        if r.type_str() != "REFR" {
            continue;
        }
        let Some(base_id) = form_id_from_field(r, b"NAME") else {
            continue;
        };
        let Some(base) = by_form_id.get(&base_id) else {
            continue;
        };
        if base.type_str() != "DOOR" {
            continue;
        }
        doors += 1;
        let (pos, rot) = r
            .field(b"DATA")
            .and_then(|f| parse_placement(&f.data))
            .unwrap_or(([0.0; 3], [0.0; 3]));
        let scale = r
            .field(b"XSCL")
            .and_then(|f| {
                if f.data.len() == 4 {
                    Some(f32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                } else {
                    None
                }
            })
            .unwrap_or(1.0);
        let model = base.field(b"MODL").map(|f| f.as_str());
        let obnd = base.field(b"OBND").map(|f| {
            let v = |i: usize| {
                i16::from_le_bytes(f.data[i * 2..i * 2 + 2].try_into().unwrap())
            };
            ([v(0), v(1), v(2)], [v(3), v(4), v(5)])
        });
        println!("\n=== DOOR ref 0x{:08x} base {} (0x{:08x}) ===", r.form_id, base.edid().unwrap_or_default(), base_id);
        println!("  model: {}", model.clone().unwrap_or_default());
        println!(
            "  REFR pos=({:.1},{:.1},{:.1}) rot=({:.3},{:.3},{:.3}) rad scale={}",
            pos[0], pos[1], pos[2], rot[0], rot[1], rot[2], scale
        );
        if let Some((mn, mx)) = obnd {
            println!(
                "  OBND min=({},{},{}) max=({},{},{}) (Skyrim units, local)",
                mn[0], mn[1], mn[2], mx[0], mx[1], mx[2]
            );
        }
        let Some(model) = model else { continue };
        let nif_path = format!("meshes\\{model}");
        let key = nif_path.replace('\\', "/").to_lowercase();
        let Some((idx, stored)) = index.get(&key) else {
            println!("  NIF NOT FOUND in Meshes BSAs: {nif_path}");
            continue;
        };
        let bytes = archives[*idx]
            .extract(stored)
            .expect("extract door NIF");
        let nif = NifFile::from_bytes(&bytes).expect("parse door NIF");
        println!(
            "  NIF: {} blocks, roots {:?}",
            nif.blocks.len(),
            nif.root_indices
        );
        let mut lines = Vec::new();
        for root in &nif.root_indices {
            walk_tree(&nif, *root, LocalT::identity(), 2, &mut lines);
        }
        for line in lines {
            println!("{line}");
        }
    }
    println!("\nDOOR refs in cell: {doors}");
}
