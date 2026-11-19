//! Hearth-fire + window-glow probe (rendering round 3): why
//! does the v0.4.16 inn hearth show no fire, and why do the
//! high windows blow out white?
//!
//! Part A: every inn-cell ref whose base EDID or model path
//! mentions fire/flame/fx/ember/coal/candle/sconce/torch,
//! plus every ref within 3 m of the hearth (fire light
//! 0x0009dcf1, Bevy (-7.3, 2.4, 0.0) = Skyrim (-511, 0, 168)).
//! Part B: for each fire-candidate NIF, parse it and report
//! mesh count, Unknown block types (NiParticleSystem?), and
//! per-mesh emissive + alpha blend + diffuse texture.
//! Part C: every shape with nonzero emissive in every distinct
//! inn NIF (the window-glow planes) — emissive value,
//! texture, alpha blend, and which NIF it lives in.
//!
//! Usage: cargo run -p dovah-app --example hearth_fire_probe

use dovah_app::assets::AssetProvider;
use dovah_app::cell::load_cell;
use dovah_esm::Plugin;
use dovah_nif::{Block, NifFile};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const ESM_PATH: &str = "test-data/Skyrim.esm";
const DATA_DIR: &str = "test-data";
/// The hearth, in Skyrim units (from the v0.4.16 phone log's
/// fire-light position, Bevy (-7.3, 2.4, 0.0)).
const HEARTH: [f32; 3] = [-511.0, 0.0, 168.0];
const NEAR_HEARTH: f32 = 210.0; // 3 m in Skyrim units

fn is_fire_word(s: &str) -> bool {
    let l = s.to_lowercase();
    ["fire", "flame", "fx", "ember", "coal", "candle", "sconce", "torch", "hearth", "brazier"]
        .iter()
        .any(|w| l.contains(w))
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let cell = load_cell(&plugin, "RiverwoodSleepingGiantInn", None)
        .expect("load the inn cell");
    println!("inn: {} objects", cell.objects.len());

    // ---- Part A: fire refs + near-hearth refs ----
    println!("\n--- A: fire-word refs + refs within 3 m of the hearth ---");
    let mut fire_nifs: HashSet<String> = HashSet::new();
    for o in &cell.objects {
        let near = dist(o.position, HEARTH) <= NEAR_HEARTH;
        let fire_word = is_fire_word(&o.base_edid)
            || o.model_path
                .as_deref()
                .map(is_fire_word)
                .unwrap_or(false);
        if !near && !fire_word {
            continue;
        }
        println!(
            "  ref 0x{:08x} base 0x{:08x} {:<5} {:<32} pos ({:7.0},{:7.0},{:7.0}) d={:5.1}m model={}",
            o.ref_form_id,
            o.base_form_id,
            o.base_type,
            o.base_edid,
            o.position[0],
            o.position[1],
            o.position[2],
            dist(o.position, HEARTH) / 70.0,
            o.model_path.as_deref().unwrap_or("-"),
        );
        if let Some(m) = &o.model_path {
            fire_nifs.insert(m.clone());
        }
    }

    // ---- Part B: parse the fire NIFs ----
    let mut assets = AssetProvider::new(Path::new(DATA_DIR));
    println!("\n--- B: fire NIF contents ---");
    let mut sorted: Vec<_> = fire_nifs.iter().collect();
    sorted.sort();
    for path in sorted {
        // Model paths are relative to meshes/ (scene.rs:2566
        // prepends `meshes\` before reading) — the BSA index
        // stores them as meshes/clutter/...
        let nif_path = format!("meshes\\{path}");
        let Some(bytes) = assets.read_file(&nif_path) else {
            println!("  {path}: NOT FOUND in the BSAs");
            continue;
        };
        let Ok(nif) = NifFile::from_bytes(&bytes) else {
            println!("  {path}: NIF PARSE FAILED");
            continue;
        };
        let meshes = nif.meshes();
        let mut unknown: HashMap<String, usize> = HashMap::new();
        for b in &nif.blocks {
            if let Block::Unknown { type_name } = b {
                *unknown.entry(type_name.clone()).or_insert(0) += 1;
            }
        }
        println!(
            "  {path}: {} meshes, {} blocks, unknown={:?}",
            meshes.len(),
            nif.blocks.len(),
            unknown
        );
        for m in &meshes {
            println!(
                "    shape {:<28} verts {:>5} emissive [{:.2},{:.2},{:.2}] alpha={:?} unlit={} diffuse={}",
                m.name,
                m.vertices.len(),
                m.emissive[0],
                m.emissive[1],
                m.emissive[2],
                m.alpha_blend,
                m.unlit,
                m.textures.diffuse.as_deref().unwrap_or("-"),
            );
        }
    }

    // ---- Part C: every emissive shape in the inn ----
    println!("\n--- C: emissive shapes anywhere in the inn ---");
    let mut seen: HashSet<String> = HashSet::new();
    let mut emissive_shapes = 0usize;
    for o in &cell.objects {
        let Some(path) = &o.model_path else { continue };
        if !seen.insert(path.clone()) {
            continue;
        }
        let nif_path = format!("meshes\\{path}");
        let Some(bytes) = assets.read_file(&nif_path) else {
            continue;
        };
        let Ok(nif) = NifFile::from_bytes(&bytes) else {
            continue;
        };
        for m in nif.meshes() {
            if m.emissive != [0.0, 0.0, 0.0] {
                emissive_shapes += 1;
                println!(
                    "  {:<28} emissive [{:.2},{:.2},{:.2}] alpha={:?} unlit={} diffuse={} (in {})",
                    m.name,
                    m.emissive[0],
                    m.emissive[1],
                    m.emissive[2],
                    m.alpha_blend,
                    m.unlit,
                    m.textures.diffuse.as_deref().unwrap_or("-"),
                    path,
                );
            }
        }
    }
    println!("emissive shapes total: {emissive_shapes} (in {} distinct NIFs)", seen.len());
}
