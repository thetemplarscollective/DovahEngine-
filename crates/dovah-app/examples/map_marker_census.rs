//! Census the world-map markers (P7, Stage 1): count every XMRK
//! REFR under the six persistent cells by TNAM type, so the
//! zoom-level filtering tiers are sized on real numbers, not
//! guesses.
//!
//! Replicates the collection filter in `MapBaker::collect_record`
//! (`crates/dovah-app/src/character.rs`): a REFR record carrying
//! an XMRK field, under a cell-children group labeled with one
//! of the six persistent cells (Tamriel + the five city
//! worldspaces, `dovah_esm::map::CITY_MARKER_CELLS`). TNAM is
//! the marker type (u16, default 0), named by
//! `dovah_esm::map::marker_type_name`.
//!
//! Usage: `cargo run -p dovah-app --example map_marker_census`

use dovah_esm::map::{marker_type_name, CITY_MARKER_CELLS, TAMRIEL_PERSISTENT_CELL};
use dovah_esm::{Group, GroupChild, Plugin};
use std::collections::HashMap;

const ESM_PATH: &str = "test-data/Skyrim.esm";

/// Tier 1 (shown at every zoom): cities, holds, towns,
/// settlements — the places a player navigates by at 1.0x.
/// Palaces/keeps are EXCLUDED: they sit on top of their city
/// marker and would stack at low zoom.
const TIER1_TYPES: &[&str] = &[
    "City",
    "Town",
    "Settlement",
    "Riften",
    "Windhelm",
    "Whiterun",
    "Solitude",
    "Markarth",
    "Winterhold",
    "Morthal",
    "Falkreath",
    "Dawnstar",
];

fn marker_cells() -> [u32; 6] {
    let mut cells = [0u32; 6];
    cells[0] = TAMRIEL_PERSISTENT_CELL;
    cells[1..].copy_from_slice(&CITY_MARKER_CELLS);
    cells
}

/// Walk `group`'s subtree. `in_marker_cell` is true once a
/// group labeled with one of the six persistent cells has been
/// entered — the XMRK refs live under it.
fn walk(group: &Group, in_marker_cell: bool, counts: &mut HashMap<u16, usize>) {
    let in_marker_cell =
        in_marker_cell || group.label_form_id().is_some_and(|id| marker_cells().contains(&id));
    for child in &group.children {
        match child {
            GroupChild::Group(g) => walk(g, in_marker_cell, counts),
            GroupChild::Record(record) => {
                if !in_marker_cell || record.record_type != *b"REFR" {
                    continue;
                }
                if record.field(b"XMRK").is_none() {
                    continue;
                }
                let tnam = record
                    .field(b"TNAM")
                    .and_then(|f| f.data.get(0..2))
                    .map(|b| u16::from_le_bytes(b.try_into().unwrap()))
                    .unwrap_or(0);
                *counts.entry(tnam).or_insert(0) += 1;
            }
        }
    }
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let mut counts: HashMap<u16, usize> = HashMap::new();
    for group in &plugin.groups {
        walk(group, false, &mut counts);
    }

    let total: usize = counts.values().sum();
    let mut rows: Vec<(u16, usize)> = counts.into_iter().collect();
    rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("XMRK markers under the six persistent cells: {total}");
    println!("TNAM  type                    count");
    for (tnam, n) in &rows {
        println!("{tnam:>4}  {:<24}{n}", marker_type_name(*tnam));
    }

    let tier1: usize = rows
        .iter()
        .filter(|(t, _)| TIER1_TYPES.contains(&marker_type_name(*t)))
        .map(|(_, n)| n)
        .sum();
    let locations: usize = rows
        .iter()
        .filter(|(t, _)| marker_type_name(*t) == "Location")
        .map(|(_, n)| n)
        .sum();
    println!();
    println!("tier 1 (1.0x, cities/towns/settlements): {tier1}");
    println!("tier 2 (2.0x, all but \"Location\"):      {}", total - locations);
    println!("tier 3 (4.0x, all):                       {total}");
    println!("\"Location\" types (tier 3 only):          {locations}");
}
