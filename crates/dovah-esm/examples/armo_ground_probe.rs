//! ARMO ground-model probe (lighting round 2): the 5 smithy armor
//! pieces currently spawn NOTHING because ARMO MODL holds a 4-byte
//! ARMA form ID, not a NIF path. This probe dumps MODL/MOD2/MOD3/
//! MOD4 for those 5 bases plus a census of MOD2/MOD4 presence
//! across all ARMO records, to confirm MOD2 is the ground model.
//!
//! Usage: cargo run -p dovah-esm --example armo_ground_probe

use dovah_esm::{Plugin, Record};
use std::collections::HashMap;

const ESM_PATH: &str = "test-data/Skyrim.esm";

// The 5 smithy REFRs (Riverwood exterior).
const SMITHY_REFS: [u32; 5] = [0x000eafb8, 0x000f6f34, 0x000355a9, 0x000355ab, 0x000f6f33];

fn u32_at(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn dump_mod(base: &Record, tag: &[u8; 4]) {
    match base.field(tag) {
        None => println!("    {}: (absent)", String::from_utf8_lossy(tag)),
        Some(f) => {
            if f.data.len() == 4 {
                // Possibly a form ID (ARMA ref) — print both readings.
                println!(
                    "    {}: len 4, hex {} = form {:#010x}",
                    String::from_utf8_lossy(tag),
                    hex(&f.data),
                    u32_at(&f.data, 0)
                );
            } else {
                println!(
                    "    {}: {:?}",
                    String::from_utf8_lossy(tag),
                    f.as_str()
                );
            }
        }
    }
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let mut by_form_id: HashMap<u32, &Record> = HashMap::new();
    for record in plugin.all_records() {
        by_form_id.insert(record.form_id, record);
    }

    for ref_id in SMITHY_REFS {
        let Some(r) = by_form_id.get(&ref_id) else {
            println!("ref {ref_id:#010x}: NOT FOUND");
            continue;
        };
        let Some(name_f) = r.field(b"NAME") else {
            println!("ref {ref_id:#010x}: no NAME");
            continue;
        };
        let base_id = u32_at(&name_f.data, 0);
        let Some(base) = by_form_id.get(&base_id) else {
            println!("ref {ref_id:#010x}: base {base_id:#010x} NOT FOUND");
            continue;
        };
        println!(
            "ref {ref_id:#010x} -> base {:#010x} {} ({})",
            base_id,
            base.edid().unwrap_or_default(),
            base.type_str()
        );
        for tag in [b"MODL", b"MOD2", b"MOD3", b"MOD4"] {
            dump_mod(base, tag);
        }
    }

    // Census: MOD2/MOD4 presence across all ARMO records.
    let mut n_armo = 0usize;
    let mut n_mod2 = 0usize;
    let mut n_mod4 = 0usize;
    let mut n_both = 0usize;
    let mut n_neither = 0usize;
    let mut n_modl_path = 0usize; // MODL that looks like a NIF path (len > 4)
    for record in plugin.all_records() {
        if record.type_str() != "ARMO" {
            continue;
        }
        n_armo += 1;
        let has2 = record.field(b"MOD2").is_some();
        let has4 = record.field(b"MOD4").is_some();
        if has2 {
            n_mod2 += 1;
        }
        if has4 {
            n_mod4 += 1;
        }
        if has2 && has4 {
            n_both += 1;
        }
        if !has2 && !has4 {
            n_neither += 1;
        }
        if let Some(m) = record.field(b"MODL") {
            if m.data.len() > 4 {
                n_modl_path += 1;
            }
        }
    }
    println!("ARMO census: {n_armo} records, MOD2 {n_mod2}, MOD4 {n_mod4}, both {n_both}, neither {n_neither}, MODL-is-path {n_modl_path}");
}
