//! LGTM / XCLL probe (rendering round 3, lighting-correction
//! plan items 2–3): where does Skyrim's per-cell ambient come
//! from, and what are the Sleeping Giant Inn's actual values?
//!
//! Part A: dump every field of the inn CELL record (codes +
//! lengths + hex) — find LTMP (lighting template) and XCLL
//! (cell lighting).
//! Part B: parse XCLL (92 bytes, UESP layout, colors as
//! uint32 0x00BBGGRR like LIGH): ambient, directional, fog,
//! directional ambient X±/Y±/Z±, specular, fresnel, fog max,
//! light fade distances, inherit flags.
//! Part C: resolve LTMP → the LGTM record, dump + parse its
//! DATA with the same layout (LGTM DATA is the template the
//! XCLL inherit flags point at).
//! Part D: inheritance resolution — for each inherit bit,
//! which value wins; print the EFFECTIVE ambient /
//! directional / fog for the inn.
//! Part E: sweep — how many CELLs carry XCLL / LTMP, and
//! which LGTMs the inn-adjacent cells use.
//!
//! Usage: cargo run -p dovah-app --example lgtm_probe

use dovah_esm::Plugin;

const ESM_PATH: &str = "test-data/Skyrim.esm";
const INN_EDID: &str = "RiverwoodSleepingGiantInn";

/// The 92-byte cell-lighting layout (UESP CELL/XCLL; colors
/// uint32 0x00BBGGRR — confirmed by the bethesda-multitool
/// xEdit-derived schema, which reads UInt32 colors).
#[derive(Debug, Default)]
struct CellLighting {
    ambient: [u8; 3],
    directional: [u8; 3],
    fog_near_color: [u8; 3],
    fog_near: f32,
    fog_far: f32,
    rot_xy: i32,
    rot_z: i32,
    directional_fade: f32,
    fog_clip_dist: f32,
    fog_pow: f32,
    ambient_xp: [u8; 3],
    ambient_xm: [u8; 3],
    ambient_yp: [u8; 3],
    ambient_ym: [u8; 3],
    ambient_zp: [u8; 3],
    ambient_zm: [u8; 3],
    specular: [u8; 3],
    fresnel_pow: f32,
    fog_far_color: [u8; 3],
    fog_max: f32,
    light_fade_start: f32,
    light_fade_end: f32,
    inherit: u32,
}

fn rgb(v: u32) -> [u8; 3] {
    [(v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8]
}

fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn i32le(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn f32le(d: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn parse_lighting(d: &[u8]) -> Option<CellLighting> {
    if d.len() < 92 {
        return None;
    }
    Some(CellLighting {
        ambient: rgb(u32le(d, 0)),
        directional: rgb(u32le(d, 4)),
        fog_near_color: rgb(u32le(d, 8)),
        fog_near: f32le(d, 12),
        fog_far: f32le(d, 16),
        rot_xy: i32le(d, 20),
        rot_z: i32le(d, 24),
        directional_fade: f32le(d, 28),
        fog_clip_dist: f32le(d, 32),
        fog_pow: f32le(d, 36),
        ambient_xp: rgb(u32le(d, 40)),
        ambient_xm: rgb(u32le(d, 44)),
        ambient_yp: rgb(u32le(d, 48)),
        ambient_ym: rgb(u32le(d, 52)),
        ambient_zp: rgb(u32le(d, 56)),
        ambient_zm: rgb(u32le(d, 60)),
        specular: rgb(u32le(d, 64)),
        fresnel_pow: f32le(d, 68),
        fog_far_color: rgb(u32le(d, 72)),
        fog_max: f32le(d, 76),
        light_fade_start: f32le(d, 80),
        light_fade_end: f32le(d, 84),
        inherit: u32le(d, 88),
    })
}

fn print_lighting(tag: &str, l: &CellLighting) {
    println!("  {} ambient        rgb({},{},{})", tag, l.ambient[0], l.ambient[1], l.ambient[2]);
    println!(
        "  {} directional    rgb({},{},{}) fade {:.3} rot {}/{}",
        tag, l.directional[0], l.directional[1], l.directional[2], l.directional_fade, l.rot_xy, l.rot_z
    );
    println!(
        "  {} fog near       rgb({},{},{}) near {:.1} far {:.1} max {:.3} clip {:.1} pow {:.3}",
        tag,
        l.fog_near_color[0],
        l.fog_near_color[1],
        l.fog_near_color[2],
        l.fog_near,
        l.fog_far,
        l.fog_max,
        l.fog_clip_dist,
        l.fog_pow
    );
    println!(
        "  {} fog far        rgb({},{},{})",
        tag, l.fog_far_color[0], l.fog_far_color[1], l.fog_far_color[2]
    );
    println!(
        "  {} dir ambient    X+({},{},{}) X-({},{},{}) Y+({},{},{}) Y-({},{},{}) Z+({},{},{}) Z-({},{},{})",
        tag,
        l.ambient_xp[0], l.ambient_xp[1], l.ambient_xp[2],
        l.ambient_xm[0], l.ambient_xm[1], l.ambient_xm[2],
        l.ambient_yp[0], l.ambient_yp[1], l.ambient_yp[2],
        l.ambient_ym[0], l.ambient_ym[1], l.ambient_ym[2],
        l.ambient_zp[0], l.ambient_zp[1], l.ambient_zp[2],
        l.ambient_zm[0], l.ambient_zm[1], l.ambient_zm[2],
    );
    println!(
        "  {} specular       rgb({},{},{}) fresnel {:.3}",
        tag, l.specular[0], l.specular[1], l.specular[2], l.fresnel_pow
    );
    println!(
        "  {} light fade     start {:.1} end {:.1} inherit 0x{:04x}",
        tag, l.light_fade_start, l.light_fade_end, l.inherit
    );
}

fn hex(d: &[u8], n: usize) -> String {
    d.iter()
        .take(n)
        .map(|b| format!("{:02x}", b))
        .collect::<Vec<_>>()
        .join(" ")
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let records = plugin.all_records();
    println!("records: {}", records.len());

    // ---- Part A: the inn CELL record's fields ----
    let inn = records
        .iter()
        .find(|r| r.type_str() == "CELL" && r.edid().as_deref() == Some(INN_EDID))
        .expect("find the inn CELL");
    println!("\n--- A: inn CELL 0x{:08x} fields ---", inn.form_id);
    for f in &inn.fields {
        let code = String::from_utf8_lossy(&f.field_type);
        if f.data.len() <= 32 {
            println!("  {:<4} len {:>3}  {}", code, f.data.len(), hex(&f.data, f.data.len()));
        } else {
            println!("  {:<4} len {:>3}  {} ...", code, f.data.len(), hex(&f.data, 32));
        }
    }

    // ---- Part B: XCLL ----
    let mut xcll: Option<CellLighting> = None;
    if let Some(f) = inn.field(b"XCLL") {
        println!("\n--- B: XCLL ({} bytes) ---", f.data.len());
        match parse_lighting(&f.data) {
            Some(l) => {
                print_lighting("XCLL", &l);
                xcll = Some(l);
            }
            None => println!("  XCLL too short to parse (need 92, got {})", f.data.len()),
        }
    } else {
        println!("\n--- B: no XCLL on the inn CELL ---");
    }

    // ---- Part C: LTMP -> LGTM ----
    let mut lgtm_light: Option<CellLighting> = None;
    if let Some(f) = inn.field(b"LTMP") {
        let ltmp = u32le(&f.data, 0);
        println!("\n--- C: LTMP -> LGTM 0x{:08x} ---", ltmp);
        match plugin.find(ltmp) {
            Some(lgtm) => {
                println!(
                    "  LGTM edid={} type={}",
                    lgtm.edid().unwrap_or_default(),
                    lgtm.type_str()
                );
                for f in &lgtm.fields {
                    let code = String::from_utf8_lossy(&f.field_type);
                    if f.data.len() <= 32 {
                        println!("  {:<4} len {:>3}  {}", code, f.data.len(), hex(&f.data, f.data.len()));
                    } else {
                        println!("  {:<4} len {:>3}  {} ...", code, f.data.len(), hex(&f.data, 32));
                    }
                }
                if let Some(d) = lgtm.field(b"DATA") {
                    println!("  LGTM DATA ({} bytes):", d.data.len());
                    match parse_lighting(&d.data) {
                        Some(l) => {
                            print_lighting("LGTM", &l);
                            lgtm_light = Some(l);
                        }
                        None => println!(
                            "  DATA too short for the 92-byte layout (got {}); hex: {}",
                            d.data.len(),
                            hex(&d.data, d.data.len().min(96))
                        ),
                    }
                }
            }
            None => println!("  LGTM record 0x{:08x} NOT FOUND in this plugin", ltmp),
        }
    } else {
        println!("\n--- C: no LTMP on the inn CELL ---");
    }

    // ---- Part D: inheritance resolution ----
    println!("\n--- D: effective inn lighting (XCLL vs LGTM) ---");
    match (&xcll, &lgtm_light) {
        (Some(x), Some(t)) => {
            // Inherit bits (UESP): 0x0001 ambient, 0x0002
            // directional, 0x0004 fog color, 0x0008 fog near,
            // 0x0010 fog far, 0x0020 directional rot, 0x0040
            // directional fade, 0x0080 clip distance, 0x0100
            // fog power, 0x0200 fog max, 0x0400 light fade.
            let inh = x.inherit;
            let eff_ambient = if inh & 0x0001 != 0 { t.ambient } else { x.ambient };
            let eff_dir = if inh & 0x0002 != 0 { t.directional } else { x.directional };
            let eff_fog = if inh & 0x0004 != 0 { t.fog_near_color } else { x.fog_near_color };
            let eff_fog_far_c = if inh & 0x0004 != 0 { t.fog_far_color } else { x.fog_far_color };
            println!("  inherit flags 0x{:04x}", inh);
            println!(
                "  ambient     rgb({},{},{}) [{}]",
                eff_ambient[0],
                eff_ambient[1],
                eff_ambient[2],
                if inh & 0x0001 != 0 { "from LGTM" } else { "from XCLL" }
            );
            println!(
                "  directional rgb({},{},{}) [{}]",
                eff_dir[0],
                eff_dir[1],
                eff_dir[2],
                if inh & 0x0002 != 0 { "from LGTM" } else { "from XCLL" }
            );
            println!(
                "  fog near    rgb({},{},{}) far rgb({},{},{}) [{}]",
                eff_fog[0],
                eff_fog[1],
                eff_fog[2],
                eff_fog_far_c[0],
                eff_fog_far_c[1],
                eff_fog_far_c[2],
                if inh & 0x0004 != 0 { "from LGTM" } else { "from XCLL" }
            );
            println!(
                "  fog near {:.1} far {:.1} max {:.3} [{}]",
                if inh & 0x0008 != 0 { t.fog_near } else { x.fog_near },
                if inh & 0x0010 != 0 { t.fog_far } else { x.fog_far },
                if inh & 0x0200 != 0 { t.fog_max } else { x.fog_max },
                "per-bit"
            );
        }
        (Some(x), None) => {
            println!("  XCLL only (no LGTM): ambient rgb({},{},{}) directional rgb({},{},{})",
                x.ambient[0], x.ambient[1], x.ambient[2],
                x.directional[0], x.directional[1], x.directional[2]);
        }
        _ => println!("  no XCLL and no LGTM — the inn has NO per-cell lighting data"),
    }

    // ---- Part E: sweep ----
    let mut cells = 0usize;
    let mut with_xcll = 0usize;
    let mut with_ltmp = 0usize;
    let mut lgtm_count = 0usize;
    for r in &records {
        match r.type_str().as_str() {
            "CELL" => {
                cells += 1;
                if r.field(b"XCLL").is_some() {
                    with_xcll += 1;
                }
                if r.field(b"LTMP").is_some() {
                    with_ltmp += 1;
                }
            }
            "LGTM" => lgtm_count += 1,
            _ => {}
        }
    }
    println!("\n--- E: sweep ---");
    println!("  CELLs: {} (with XCLL: {}, with LTMP: {}); LGTM records: {}", cells, with_xcll, with_ltmp, lgtm_count);
}
