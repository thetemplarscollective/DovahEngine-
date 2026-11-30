//! SNDR chain probe (audio slice 1 app verification):
//! the app test showed 12 of 15 menu-sound SNDRs resolve
//! to NO FILE under `SoundIndex::resolve`. This probe
//! dumps the raw field layout of those SNDRs, censuses
//! every SNDR's field signatures, and checks the
//! reverse link (SOUN SDSC -> SNDR) so the chain's real
//! shape is measured, not guessed.
//!
//! Usage: cargo run -p dovah-esm --example sndr_chain_probe

use dovah_esm::sound::{parse_sndr, parse_soun};
use dovah_esm::{Plugin, Record};
use std::collections::HashMap;

fn hex(data: &[u8], n: usize) -> String {
    data.iter()
        .take(n)
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn dump(record: &Record, souns: &HashMap<u32, &Record>) {
    println!(
        "== {} {:08x} {}",
        record.type_str(),
        record.form_id,
        record.edid().unwrap_or_default()
    );
    for f in &record.fields {
        let as_u32 = if f.data.len() == 4 {
            format!(
                " u32=0x{:08x}",
                u32::from_le_bytes(f.data[0..4].try_into().unwrap())
            )
        } else {
            String::new()
        };
        println!(
            "   {} len={}{} hex={}",
            f.type_str(),
            f.data.len(),
            as_u32,
            hex(&f.data, 24)
        );
    }
    if let Some(def) = parse_sndr(record) {
        println!("   parse_sndr sounds: {:?}", def.sounds);
        for id in &def.sounds {
            match souns.get(id) {
                Some(s) => {
                    let sd = parse_soun(s);
                    println!(
                        "     -> SOUN {:08x} {} FNAM={:?}",
                        id,
                        s.edid().unwrap_or_default(),
                        sd.and_then(|d| d.file)
                    );
                }
                None => println!("     -> SOUN {id:08x} NOT IN PLUGIN"),
            }
        }
    }
    // Reverse link: SOUNs whose SDSC names this record.
    let back: Vec<&Record> = souns
        .values()
        .filter(|s| {
            s.field(b"SDSC")
                .and_then(|f| {
                    if f.data.len() == 4 {
                        Some(u32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                    } else {
                        None
                    }
                })
                == Some(record.form_id)
        })
        .copied()
        .collect();
    if !back.is_empty() {
        println!("   SOUNs with SDSC -> this record:");
        for s in back {
            let sd = parse_soun(s);
            println!(
                "     <- SOUN {:08x} {} FNAM={:?}",
                s.form_id,
                s.edid().unwrap_or_default(),
                sd.and_then(|d| d.file)
            );
        }
    }
}

fn main() {
    let esm =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data/Skyrim.esm");
    let plugin = Plugin::open(&esm).expect("open ESM");
    let mut by_id: HashMap<u32, &Record> = HashMap::new();
    let mut souns: HashMap<u32, &Record> = HashMap::new();
    let mut sndrs: Vec<&Record> = Vec::new();
    for record in plugin.all_records() {
        by_id.insert(record.form_id, record);
        match &record.record_type {
            b"SOUN" => {
                souns.insert(record.form_id, record);
            }
            b"SNDR" => sndrs.push(record),
            _ => {}
        }
    }

    // Census: SNDR field signatures + parse outcomes.
    let mut sig_counts: HashMap<String, usize> = HashMap::new();
    let mut empty_sounds = 0usize;
    let mut anam_non4 = 0usize;
    let mut no_anam = 0usize;
    for r in &sndrs {
        for f in &r.fields {
            *sig_counts
                .entry(format!("{}:{}", f.type_str(), f.data.len()))
                .or_default() += 1;
        }
        let anams: Vec<_> = r.fields(b"ANAM").collect();
        if anams.is_empty() {
            no_anam += 1;
        }
        if anams.iter().any(|f| f.data.len() != 4) {
            anam_non4 += 1;
        }
        if let Some(def) = parse_sndr(r) {
            if def.sounds.is_empty() {
                empty_sounds += 1;
            }
        }
    }
    println!(
        "SNDR census: {} SNDRs; {} with empty parsed sounds; {} with no ANAM; {} with an ANAM len != 4",
        sndrs.len(),
        empty_sounds,
        no_anam,
        anam_non4
    );
    let mut sigs: Vec<_> = sig_counts.iter().collect();
    sigs.sort();
    for (k, v) in sigs {
        println!("   field {k} x{v}");
    }

    // The 12 failing SNDRs from the app test.
    let failing: [u32; 12] = [
        0x0003c759, // UIMenuFocus
        0x0003f2bd, // UIMenuBladeOpenSD
        0x0003f2bf, // UIMenuBladeCloseSD
        0x000b5691, // UIStartNewGame
        0x00057f92, // UIQuestActive
        0x000c6d13, // UIQuestInactive
        0x000bee60, // UIObjectiveNew
        0x000bee61, // UIObjectiveFade
        0x0003de31, // UIMapRollover
        0x000c0df3, // UIMapRolloverFlyout
        0x00071ae2, // UIJournalTabsSD
        0x00077c01, // UIJournalClose
    ];
    for id in failing {
        match by_id.get(&id) {
            Some(r) => dump(r, &souns),
            None => println!("== {id:08x} NOT FOUND"),
        }
    }

    // Working contrast: UIMenuOK's SOUN.
    if let Some(r) = by_id.get(&0x000137e7) {
        dump(r, &souns);
    }

    // Round 2: ANAM is a string payload. Full strings for
    // the 12, CNAM value census, total ANAM field count,
    // folder-shaped ANAMs, and what GNAM/CNAM point at.
    println!("\n== round 2: ANAM strings + CNAM census");
    let mut cnam_counts: HashMap<u32, usize> = HashMap::new();
    let mut anam_total = 0usize;
    let mut anam_folder = 0usize;
    for r in &sndrs {
        if let Some(f) = r.field(b"CNAM") {
            if f.data.len() == 4 {
                *cnam_counts
                    .entry(u32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                    .or_default() += 1;
            }
        }
        for f in r.fields(b"ANAM") {
            anam_total += 1;
            if f.as_str().ends_with('\\') {
                anam_folder += 1;
            }
        }
    }
    println!("total ANAM fields across SNDRs: {anam_total}; folder-shaped: {anam_folder}");
    let mut cnams: Vec<_> = cnam_counts.iter().collect();
    cnams.sort_by(|a, b| b.1.cmp(a.1));
    for (v, n) in cnams.iter().take(8) {
        println!("   CNAM 0x{v:08x} x{n}");
    }
    for id in failing {
        if let Some(r) = by_id.get(&id) {
            for f in r.fields(b"ANAM") {
                println!("   {:08x} ANAM {:?}", id, f.as_str());
            }
        }
    }
    if let Some(r) = by_id.get(&0x00064451) {
        println!(
            "GNAM target 0x00064451: {} {}",
            r.type_str(),
            r.edid().unwrap_or_default()
        );
    }
    match by_id.get(&0x1eef540a) {
        Some(r) => println!(
            "CNAM target 0x1eef540a: {} {}",
            r.type_str(),
            r.edid().unwrap_or_default()
        ),
        None => println!("CNAM target 0x1eef540a: no such record"),
    }
}
