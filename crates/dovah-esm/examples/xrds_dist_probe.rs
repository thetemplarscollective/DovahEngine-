//! XRDS semantics probe (lighting round 2): is XRDS on a LIGH REFR an
//! absolute radius OVERRIDE or a DELTA from the record radius?
//!
//! Decisive test: scan every LIGH ref in Skyrim.esm and report the
//! distribution of (record radius, XRDS). Under override semantics,
//! XRDS values should look like radii (positive, 0-8192u); negatives
//! would be dead authoring. Under offset semantics, XRDS values
//! should look like deltas (clustered near 0, negative common) and
//! record + XRDS should always be a plausible radius (> 0).
//!
//! Usage: cargo run -p dovah-esm --example xrds_dist_probe

use dovah_esm::{Group, Plugin, Record};
use std::collections::HashMap;

const ESM_PATH: &str = "test-data/Skyrim.esm";

fn u32_at(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

fn f32_at(data: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let mut by_form_id: HashMap<u32, &Record> = HashMap::new();
    for record in plugin.all_records() {
        by_form_id.insert(record.form_id, record);
    }

    // Collect every REFR in every group.
    let mut refs: Vec<&Record> = Vec::new();
    let mut stack: Vec<&Group> = plugin.groups.iter().collect();
    while let Some(g) = stack.pop() {
        refs.extend(g.records());
        stack.extend(g.subgroups());
    }

    let mut n_ligh = 0usize;
    let mut n_xrds = 0usize;
    let mut n_negative = 0usize;
    let mut n_zero = 0usize;
    let mut n_over_8192 = 0usize;
    let mut n_nonfinite = 0usize;
    let mut n_sum_nonpositive = 0usize; // record + XRDS <= 0
    let mut n_sum_over_8192 = 0usize;
    let mut n_xrds_gt_record = 0usize;
    let mut min_xrds = f32::INFINITY;
    let mut max_xrds = f32::NEG_INFINITY;
    let mut min_sum = f32::INFINITY;
    let mut max_sum = f32::NEG_INFINITY;
    // Histogram of XRDS / record radius.
    let mut ratio_buckets = [0usize; 7]; // <-1, -1..-0.5, -0.5..0, 0..0.5, 0.5..1, 1..2, >2
    // Examples of the most extreme cases each way.
    let mut most_negative: (u32, f32, u32) = (0, 0.0, 0); // (ref, xrds, record)
    let mut most_positive: (u32, f32, u32) = (0, 0.0, 0);
    let mut smallest_sum: (u32, f32, u32) = (0, f32::INFINITY, 0);

    for r in &refs {
        if r.type_str() != "REFR" {
            continue;
        }
        let Some(name_f) = r.field(b"NAME") else {
            continue;
        };
        let base_id = u32_at(&name_f.data, 0);
        let Some(base) = by_form_id.get(&base_id) else {
            continue;
        };
        if base.type_str() != "LIGH" {
            continue;
        }
        n_ligh += 1;
        let Some(d) = base.field(b"DATA").map(|f| f.data.as_slice()) else {
            continue;
        };
        let radius_u = u32_at(d, 4);
        let Some(xf) = r.field(b"XRDS") else {
            continue;
        };
        let x = f32_at(&xf.data, 0);
        n_xrds += 1;
        if !x.is_finite() {
            n_nonfinite += 1;
            continue;
        }
        if x < 0.0 {
            n_negative += 1;
        } else if x == 0.0 {
            n_zero += 1;
        }
        if x > 8192.0 {
            n_over_8192 += 1;
        }
        if x > radius_u as f32 {
            n_xrds_gt_record += 1;
        }
        min_xrds = min_xrds.min(x);
        max_xrds = max_xrds.max(x);
        let sum = radius_u as f32 + x;
        if sum <= 0.0 {
            n_sum_nonpositive += 1;
        }
        if sum > 8192.0 {
            n_sum_over_8192 += 1;
        }
        min_sum = min_sum.min(sum);
        max_sum = max_sum.max(sum);
        let ratio = x / radius_u.max(1) as f32;
        let b = if ratio < -1.0 {
            0
        } else if ratio < -0.5 {
            1
        } else if ratio < 0.0 {
            2
        } else if ratio < 0.5 {
            3
        } else if ratio < 1.0 {
            4
        } else if ratio < 2.0 {
            5
        } else {
            6
        };
        ratio_buckets[b] += 1;
        if x < most_negative.1 {
            most_negative = (r.form_id, x, radius_u);
        }
        if x > most_positive.1 {
            most_positive = (r.form_id, x, radius_u);
        }
        if sum < smallest_sum.1 {
            smallest_sum = (r.form_id, sum, radius_u);
        }
    }

    println!("LIGH refs: {n_ligh}, with XRDS: {n_xrds} ({:.1}%)",
        n_xrds as f64 / n_ligh.max(1) as f64 * 100.0);
    println!("XRDS negative: {n_negative} ({:.1}% of XRDS)",
        n_negative as f64 / n_xrds.max(1) as f64 * 100.0);
    println!("XRDS zero: {n_zero}, XRDS > 8192: {n_over_8192}, non-finite: {n_nonfinite}");
    println!("XRDS > record radius: {n_xrds_gt_record}");
    println!("XRDS range: [{min_xrds:.1}, {max_xrds:.1}]");
    println!("record + XRDS range: [{min_sum:.1}, {max_sum:.1}]");
    println!("record + XRDS <= 0: {n_sum_nonpositive}");
    println!("record + XRDS > 8192: {n_sum_over_8192}");
    println!("XRDS/record ratio histogram:");
    for (i, c) in ratio_buckets.iter().enumerate() {
        let label = ["< -1", "-1..-0.5", "-0.5..0", "0..0.5", "0.5..1", "1..2", "> 2"][i];
        println!("  {label:>9}: {c}");
    }
    println!(
        "most negative XRDS: ref {:#010x} xrds {:.1}u record {}u (sum {:.1}u)",
        most_negative.0, most_negative.1, most_negative.2,
        most_negative.2 as f32 + most_negative.1
    );
    println!(
        "most positive XRDS: ref {:#010x} xrds {:.1}u record {}u (sum {:.1}u)",
        most_positive.0, most_positive.1, most_positive.2,
        most_positive.2 as f32 + most_positive.1
    );
    println!(
        "smallest record+XRDS: ref {:#010x} sum {:.1}u record {}u",
        smallest_sum.0, smallest_sum.1, smallest_sum.2
    );
}
