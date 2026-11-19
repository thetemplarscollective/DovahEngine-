//! Find-cost probe (frame-rate round, 2026-11-19): measure what
//! `Plugin::find` costs per call, before indexing it (RC10).
//!
//! The crosshair resolver calls `plugin.find` when the player
//! aims at a door or container in range — at most ONE find per
//! frame (the resolver returns at the first hit) — and `find`
//! today is `all_records()` (a fresh 920k-element `Vec` every
//! call) + a linear scan. This probe answers, from real data:
//!
//! 1. PER-CALL COST of `find` by target position in file order
//!    (the scan stops at the first match, so the cost depends
//!    on where the target sits) + a missing ID (full scan).
//! 2. The `all_records()` allocation cost alone.
//! 3. GROUP STRUCTURE: max nesting depth + max fan-out per
//!    level — decides the path encoding for the index (a path
//!    of group indices must fit its type).
//! 4. DUPLICATE FORM IDs: whether any form ID appears twice
//!    (the linear `find` returns the FIRST match — an index
//!    must preserve first-wins if duplicates exist).
//! 5. INDEX-BUILD COST: time + memory to build the
//!    `HashMap<u32, path>` index once, and the indexed lookup
//!    cost per call (the after number for the fix).
//!
//! A dovah-esm example (not dovah-app) so it builds without
//! the dovah-app lib.
//!
//! Usage: cargo run -p dovah-esm --example find_cost_probe -j 1

use dovah_esm::{Group, Plugin};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

const ESM_PATH: &str = "test-data/Skyrim.esm";

/// The inn CELL (the crosshair's door-destination target for
/// the inn door) — a real find target.
const INN_CELL: u32 = 0x000133c6;
/// A form ID that does not exist (full-scan worst case).
const MISSING_ID: u32 = 0x00f0f0f0;

fn main() {
    let t0 = Instant::now();
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    println!("parse: {:.0}ms", t0.elapsed().as_secs_f64() * 1000.0);

    // -- 1. Structure survey ---------------------------------------------
    let mut max_depth = 0usize;
    let mut max_children = 0usize;
    let mut max_subgroups = 0usize;
    let mut total_records = 0usize;
    let mut top_groups = 0usize;
    fn walk(
        group: &Group,
        depth: usize,
        max_depth: &mut usize,
        max_children: &mut usize,
        max_subgroups: &mut usize,
        total_records: &mut usize,
    ) {
        *max_depth = (*max_depth).max(depth);
        *max_children = (*max_children).max(group.children.len());
        let subs = group.subgroups().count();
        *max_subgroups = (*max_subgroups).max(subs);
        for child in &group.children {
            match child {
                dovah_esm::GroupChild::Record(_) => *total_records += 1,
                dovah_esm::GroupChild::Group(g) => walk(
                    g,
                    depth + 1,
                    max_depth,
                    max_children,
                    max_subgroups,
                    total_records,
                ),
            }
        }
    }
    for group in &plugin.groups {
        top_groups += 1;
        walk(
            group,
            1,
            &mut max_depth,
            &mut max_children,
            &mut max_subgroups,
            &mut total_records,
        );
    }
    println!("structure: top groups {top_groups}, max depth {max_depth}, max children/group {max_children}, max subgroups/group {max_subgroups}, total records {total_records}");

    // -- 2. Duplicate form IDs -------------------------------------------
    let t0 = Instant::now();
    let records = plugin.all_records();
    let mut seen: HashSet<u32> = HashSet::with_capacity(records.len());
    let mut dups = 0usize;
    let mut first_dup: Option<u32> = None;
    for r in &records {
        if !seen.insert(r.form_id) {
            dups += 1;
            if first_dup.is_none() {
                first_dup = Some(r.form_id);
            }
        }
    }
    println!(
        "duplicates: {} repeated form IDs (first {:?}); all_records #1: {:.1}ms",
        dups,
        first_dup.map(|f| format!("0x{f:08x}")),
        t0.elapsed().as_secs_f64() * 1000.0
    );

    // -- 3. all_records() allocation cost alone --------------------------
    let t0 = Instant::now();
    let n = 20;
    let mut total_len = 0usize;
    for _ in 0..n {
        total_len += plugin.all_records().len();
    }
    println!(
        "all_records(): {:.2}ms/call mean over {n} calls (len sum {total_len})",
        t0.elapsed().as_secs_f64() * 1000.0 / n as f64
    );

    // -- 4. find() cost by target position -------------------------------
    // Sample targets at file-order positions + the real inn CELL
    // + a missing ID. Report each target's position so the cost
    // reads against the scan length.
    let len = records.len();
    let positions: &[(&str, usize)] = &[
        ("first", 0),
        ("10%", len / 10),
        ("25%", len / 4),
        ("50%", len / 2),
        ("75%", len * 3 / 4),
        ("90%", len * 9 / 10),
        ("last", len - 1),
    ];
    for (label, pos) in positions {
        let id = records[*pos].form_id;
        let t0 = Instant::now();
        let reps = 50;
        let mut found = 0;
        for _ in 0..reps {
            if plugin.find(id).is_some() {
                found += 1;
            }
        }
        println!(
            "find @{label} (pos {pos}, id 0x{id:08x}): {:.2}ms/call mean over {reps} (found {found})",
            t0.elapsed().as_secs_f64() * 1000.0 / reps as f64
        );
    }
    // The inn CELL: where does it sit in file order?
    let inn_pos = records.iter().position(|r| r.form_id == INN_CELL);
    let t0 = Instant::now();
    let reps = 50;
    let mut found = 0;
    for _ in 0..reps {
        if plugin.find(INN_CELL).is_some() {
            found += 1;
        }
    }
    println!(
        "find inn CELL 0x{INN_CELL:08x} (pos {inn_pos:?}): {:.2}ms/call mean over {reps} (found {found})",
        t0.elapsed().as_secs_f64() * 1000.0 / reps as f64
    );
    // Missing ID: the full scan, every time.
    let t0 = Instant::now();
    let mut found = 0;
    for _ in 0..reps {
        if plugin.find(MISSING_ID).is_some() {
            found += 1;
        }
    }
    println!(
        "find MISSING 0x{MISSING_ID:08x}: {:.2}ms/call mean over {reps} (found {found})",
        t0.elapsed().as_secs_f64() * 1000.0 / reps as f64
    );

    // -- 5. Index-build cost (the fix's one-time price) ------------------
    // Path = the chain of child indices from the top group down
    // to the record, stored as a fixed [u32; 8] padded with
    // u32::MAX (the sentinel: group indices never reach it —
    // max children/group is 30,034). The LAST non-sentinel
    // segment is the record index within its group; the
    // preceding segments are group descents (the first indexes
    // plugin.groups). Max depth measured above is 6 group
    // levels, so 7 segments suffice (6 group + 1 record) with
    // 1 spare. First-wins on duplicates (matches the linear
    // scan's return) — moot here (0 duplicates), but the
    // invariant is what matters.
    const PATH_CAP: usize = 8;
    const END: u32 = u32::MAX;
    let t0 = Instant::now();
    let mut index: HashMap<u32, [u32; PATH_CAP]> =
        HashMap::with_capacity(total_records);
    let mut max_path_len = 0usize;
    let mut over_capacity = 0usize;
    fn index_group(
        group: &Group,
        path: &mut Vec<u32>,
        index: &mut HashMap<u32, [u32; 8]>,
        max_path_len: &mut usize,
        over_capacity: &mut usize,
    ) {
        for (i, child) in group.children.iter().enumerate() {
            match child {
                dovah_esm::GroupChild::Record(r) => {
                    let mut full = [END; 8];
                    let n = path.len() + 1;
                    *max_path_len = (*max_path_len).max(n);
                    if n > 8 {
                        *over_capacity += 1;
                        continue;
                    }
                    full[..path.len()].copy_from_slice(path);
                    full[path.len()] = i as u32;
                    index.entry(r.form_id).or_insert(full);
                }
                dovah_esm::GroupChild::Group(g) => {
                    path.push(i as u32);
                    index_group(g, path, index, max_path_len, over_capacity);
                    path.pop();
                }
            }
        }
    }
    for (i, group) in plugin.groups.iter().enumerate() {
        let mut path = vec![i as u32];
        index_group(
            group,
            &mut path,
            &mut index,
            &mut max_path_len,
            &mut over_capacity,
        );
    }
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "index build: {:.0}ms for {} entries (~{} MB at 36 B/entry); max path len {max_path_len}, over capacity {over_capacity}",
        build_ms,
        index.len(),
        index.len() * 36 / 1_000_000
    );

    // Path walk (the real lookup's work, shared by the timing
    // loop and the verification below). A nested fn, not a
    // closure, so the returned reference's lifetime is tied to
    // `plugin` explicitly — the closure form failed to compile
    // (the inferred return lifetime latched onto `path`).
    fn walk_path<'a>(plugin: &'a Plugin, path: &[u32; 8]) -> Option<&'a dovah_esm::Record> {
        let end = path.iter().position(|&s| s == u32::MAX).unwrap_or(8);
        if end == 0 {
            return None;
        }
        let mut group = &plugin.groups[path[0] as usize];
        // Segments 1..end-1 descend into subgroups; segment
        // end-1 is the record index within its group.
        for &seg in &path[1..end - 1] {
            match &group.children[seg as usize] {
                dovah_esm::GroupChild::Group(g) => group = g,
                _ => return None,
            }
        }
        match &group.children[path[end - 1] as usize] {
            dovah_esm::GroupChild::Record(r) => Some(r),
            _ => None,
        }
    }

    // Indexed lookup timing.
    let sample: Vec<u32> = positions
        .iter()
        .map(|(_, pos)| records[*pos].form_id)
        .chain([INN_CELL, MISSING_ID])
        .collect();
    let t0 = Instant::now();
    let reps = 10_000;
    let mut found = 0usize;
    for _ in 0..reps {
        for id in &sample {
            if let Some(path) = index.get(id) {
                if walk_path(&plugin, path).is_some() {
                    found += 1;
                }
            }
        }
    }
    let total = reps * sample.len();
    println!(
        "indexed lookup: {:.3}us/call mean over {total} (found {found})",
        t0.elapsed().as_secs_f64() * 1_000_000.0 / total as f64
    );

    // -- 6. Correctness: indexed == linear for EVERY record ------
    // (not just the sample — the index must return the same
    // record the linear scan would, for all 869,687 of them).
    let t0 = Instant::now();
    let mut checked = 0usize;
    for r in &records {
        let path = index
            .get(&r.form_id)
            .expect("every record is indexed (0 over capacity)");
        let got = walk_path(&plugin, path).expect("path resolves");
        assert!(
            std::ptr::eq(got, *r),
            "indexed lookup returned a different record for 0x{:08x}",
            r.form_id
        );
        checked += 1;
    }
    // Missing IDs: not in the map (a complete index answers
    // None without a scan).
    assert!(index.get(&MISSING_ID).is_none());
    println!(
        "verification: indexed == linear for all {checked} records ({:.0}ms); missing ID correctly absent",
        t0.elapsed().as_secs_f64() * 1000.0
    );
}
