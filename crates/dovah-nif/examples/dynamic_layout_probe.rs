//! P4 layout proof (M12-style): byte-exact verification of the
//! `BSDynamicTriShape` dynamic-record layout, to decide whether
//! fix (A) — reading normals from the dynamic records — is even
//! possible for the FaceGen skin.
//!
//! For each `BSDynamicTriShape` block the probe reports:
//!   * the shape vertex desc (hex), stride dwords (bits 4-7),
//!     stride bytes, and the attribute flags (bits 44+, incl. the
//!     0x8 normal bit);
//!   * num_vertices, dynamic_data_size, records = size / stride,
//!     and whether records == num_vertices;
//!   * the tail bytes after the 12-byte position, decoded as f32s
//!     (min/max/mean per slot, fraction all-zero) and as raw bytes;
//!   * the unit-normal test: IF stride >= 24, bytes [12..24]
//!     decoded as 3 f32s — the |v| distribution and the fraction
//!     within [0.99, 1.01]. With stride 16 there is only ONE float
//!     after the position, which cannot be a normal.
//! It also resolves the shape's skin partition and reports the
//! partition vertex desc's normal bit (the FaceGen skin's
//! partition is expected to LACK it — the reason `Mesh.normals`
//! is empty and convert.rs falls through to computed normals).
//!
//! Usage:
//!   cargo run -p dovah-nif --example dynamic_layout_probe -- \
//!       <nif-path-in-meshes-bsa>...
//!   cargo run -p dovah-nif --example dynamic_layout_probe -- \
//!       --sweep <bsa>...     (BSA-wide census of all dynamic shapes)
//!
//! Run from the repo root (test-data paths are relative to it).

use dovah_bsa::BsaArchive;
use dovah_nif::{Block, NifFile};
use std::collections::HashMap;
use std::env;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::ExitCode;

const MESHES0: &str = "test-data/Skyrim_-_Meshes0.bsa";
const MESHES1: &str = "test-data/Skyrim_-_Meshes1.bsa";

fn f32le(bytes: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

/// Analyze one dynamic shape's layout; returns (stride, records_ok).
fn analyze_dynamic(nif: &NifFile, dyn_shape: &dovah_nif::BsDynamicTriShapeBlock) -> (usize, bool) {
    let shape = &dyn_shape.shape;
    let desc = shape.vertex_desc;
    let stride_dwords = ((desc >> 4) & 0xF) as usize;
    let stride = stride_dwords * 4;
    let arg = (desc >> 44) as u16;
    let data = &dyn_shape.dynamic_data;
    let records = if stride > 0 { data.len() / stride } else { 0 };
    let records_ok = records == shape.num_vertices as usize
        && dyn_shape.dynamic_positions.len() == shape.num_vertices as usize;
    println!(
        "  shape {:?}: vdesc=0x{:016x} stride={}B ({} dwords) arg=0x{:04x} normal_bit={} \
         nverts={} ntris={} dyn_size={} records={} records==nverts={} trailing={}",
        shape.av.net.name,
        desc,
        stride,
        stride_dwords,
        arg,
        arg & 0x8 != 0,
        shape.num_vertices,
        shape.num_triangles,
        dyn_shape.dynamic_data_size,
        records,
        records_ok,
        dyn_shape.trailing_bytes,
    );
    // Partition vertex desc: does the SKIN PARTITION carry normals?
    if shape.skin >= 0 {
        if let Some(Block::SkinInstance(inst)) = nif.block(shape.skin) {
            if let Some(Block::SkinPartition(part)) = nif.block(inst.partition) {
                let parg = (part.vertex_desc >> 44) as u16;
                println!(
                    "    partition: vdesc=0x{:016x} arg=0x{:04x} normal_bit={} nverts={}",
                    part.vertex_desc,
                    parg,
                    parg & 0x8 != 0,
                    part.vertices.len(),
                );
            } else {
                println!("    partition: UNRESOLVED (index {})", inst.partition);
            }
        } else {
            println!("    skin instance: UNRESOLVED (index {})", shape.skin);
        }
    } else {
        println!("    skin: none (skin ref -1)");
    }
    // Tail-byte analysis.
    if stride > 12 && records > 0 {
        let tail = stride - 12;
        let nfloats = tail / 4;
        println!("    tail: {tail} bytes/record ({nfloats} f32 slots)");
        for slot in 0..nfloats {
            let mut min = f32::MAX;
            let mut max = f32::MIN;
            let mut sum = 0.0f64;
            let mut zeros = 0usize;
            let mut finite = 0usize;
            for r in 0..records {
                let v = f32le(data, r * stride + 12 + slot * 4);
                if v.is_finite() {
                    finite += 1;
                    min = min.min(v);
                    max = max.max(v);
                    sum += v as f64;
                }
                if v == 0.0 {
                    zeros += 1;
                }
            }
            println!(
                "      tail f32[{}]: finite {}/{} zero {}/{} min={:.6} max={:.6} mean={:.6}",
                slot,
                finite,
                records,
                zeros,
                records,
                min,
                max,
                sum / records.max(1) as f64,
            );
        }
        // Raw tail bytes (first record + any nonzero record).
        let first_nonzero = (0..records).find(|r| {
            data[r * stride + 12..r * stride + stride]
                .iter()
                .any(|b| *b != 0)
        });
        println!(
            "      tail bytes record 0: {:02x?}",
            &data[12..stride.min(data.len())]
        );
        match first_nonzero {
            Some(r) => println!(
                "      tail bytes first-nonzero record {r}: {:02x?}",
                &data[r * stride + 12..r * stride + stride]
            ),
            None => println!("      tail bytes: ALL ZERO in all {records} records"),
        }
        // Unit-normal test (only meaningful when 3 f32s fit after pos).
        if stride >= 24 {
            let mut min_l = f32::MAX;
            let mut max_l = f32::MIN;
            let mut unit = 0usize;
            for r in 0..records {
                let base = r * stride + 12;
                let v = [f32le(data, base), f32le(data, base + 4), f32le(data, base + 8)];
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                min_l = min_l.min(l);
                max_l = max_l.max(l);
                if (0.99..=1.01).contains(&l) {
                    unit += 1;
                }
            }
            println!(
                "      unit-normal test [12..24): |v| min={min_l:.4} max={max_l:.4} \
                 unit {unit}/{records} ({:.1}%)",
                100.0 * unit as f32 / records.max(1) as f32,
            );
        } else {
            println!(
                "      unit-normal test: N/A — stride {stride} leaves only {} byte(s) after \
                 position; a 3-float normal needs 12",
                stride - 12
            );
        }
    } else if stride == 12 {
        println!("    tail: none (stride 12 = position only)");
    } else {
        println!("    tail: N/A (stride {stride}, records {records})");
    }
    (stride, records_ok)
}

fn analyze_nif(path: &str, bytes: &[u8]) {
    println!("NIF: {path}");
    let nif = match NifFile::from_bytes(bytes) {
        Ok(n) => n,
        Err(e) => {
            println!("  parse failed: {e:?}");
            return;
        }
    };
    let mut found = 0;
    for block in &nif.blocks {
        if let Block::BsDynamicTriShape(dyn_shape) = block {
            found += 1;
            analyze_dynamic(&nif, dyn_shape);
        }
    }
    if found == 0 {
        println!("  no BSDynamicTriShape blocks");
    }
}

fn sweep(bsa_paths: &[String]) {
    let mut stride_hist: HashMap<usize, usize> = HashMap::new();
    let mut arg_normal = 0usize;
    let mut total = 0usize;
    let mut records_ok = 0usize;
    let mut trailing_nonzero = 0usize;
    let mut tail_all_zero = 0usize;
    let mut tail_nonzero = 0usize;
    for bsa_path in bsa_paths {
        let mut bsa = match BsaArchive::open(bsa_path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{bsa_path}: cannot open: {e}");
                continue;
            }
        };
        let names: Vec<String> = bsa.list().iter().map(|s| s.to_string()).collect();
        let nifs: Vec<String> = names
            .into_iter()
            .filter(|n| n.to_lowercase().ends_with(".nif"))
            .collect();
        println!("{}: {} .nif files", bsa_path, nifs.len());
        for name in &nifs {
            let bytes = match bsa.extract(name) {
                Ok(b) => b,
                Err(_) => continue,
            };
            let parsed = catch_unwind(AssertUnwindSafe(|| NifFile::from_bytes(&bytes)));
            let Ok(Ok(nif)) = parsed else { continue };
            for block in &nif.blocks {
                let Block::BsDynamicTriShape(dyn_shape) = block else {
                    continue;
                };
                total += 1;
                let desc = dyn_shape.shape.vertex_desc;
                let stride = (((desc >> 4) & 0xF) * 4) as usize;
                *stride_hist.entry(stride).or_insert(0) += 1;
                if (desc >> 44) as u16 & 0x8 != 0 {
                    arg_normal += 1;
                }
                let records = if stride > 0 {
                    dyn_shape.dynamic_data.len() / stride
                } else {
                    0
                };
                if records == dyn_shape.shape.num_vertices as usize {
                    records_ok += 1;
                }
                if dyn_shape.trailing_bytes != 0 {
                    trailing_nonzero += 1;
                }
                if stride > 12 {
                    let all_zero = dyn_shape.dynamic_data.chunks(stride).all(|rec| {
                        rec.len() == stride && rec[12..].iter().all(|b| *b == 0)
                    });
                    if all_zero {
                        tail_all_zero += 1;
                    } else {
                        tail_nonzero += 1;
                    }
                }
            }
        }
    }
    println!("\nCENSUS: {total} BSDynamicTriShape blocks");
    let mut strides: Vec<(usize, usize)> = stride_hist.into_iter().collect();
    strides.sort();
    for (stride, count) in strides {
        println!("  stride {stride:>3}B: {count} blocks");
    }
    println!("  shape vdesc normal bit set: {arg_normal}/{total}");
    println!("  records == num_vertices: {records_ok}/{total}");
    println!("  trailing_bytes != 0: {trailing_nonzero}/{total}");
    println!("  tail all-zero: {tail_all_zero} blocks, tail nonzero: {tail_nonzero} blocks");
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: dynamic_layout_probe <nif-path-in-meshes-bsa>... | --sweep <bsa>...");
        return ExitCode::from(2);
    }
    if args[0] == "--sweep" {
        sweep(&args[1..]);
        return ExitCode::SUCCESS;
    }
    let mut bsa0 = match BsaArchive::open(MESHES0) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("open {MESHES0}: {e}");
            return ExitCode::from(1);
        }
    };
    let mut bsa1 = match BsaArchive::open(MESHES1) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("open {MESHES1}: {e}");
            return ExitCode::from(1);
        }
    };
    for path in &args {
        // BSA keys are lowercase forward-slash; callers pass the
        // Windows-style FaceGen path.
        let norm = path.replace('\\', "/").to_lowercase();
        let bytes = bsa0.extract(&norm).or_else(|_| bsa1.extract(&norm));
        match bytes {
            Ok(b) => analyze_nif(path, &b),
            Err(e) => eprintln!("{path}: cannot read from Meshes BSAs: {e}"),
        }
    }
    ExitCode::SUCCESS
}
