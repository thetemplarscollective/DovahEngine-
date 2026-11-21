// Order 7 fire diagnostics (data side): the fire NIF's meshes
// EXACTLY as the runtime sees them, PLUS the material the app
// builds for each (the builder's decision table replicated from
// scene.rs `material_for` — base_color rule ~1860, alpha test
// ~1901, blend ~1930, unlit ~1880, emissive ~1888 — with the
// alpha_mode_for_test table ~886; the builder itself is a
// Builder method, not callable from a probe), PLUS a
// re-verification of the palette remap through the REAL
// production function (`dds_palette_remap_to_bevy_image`) and
// the glow texture's alpha (the "glow quad invisible" claim).
//
// Answers: is the flame's material sane (unlit? blend?
// emissive?)? Is the remapped texture sane? Is the glow
// texture's alpha really ~0? The phone shows NO fire while
// desktop shows wisps — this probe rules the data side in or
// out; the render side is `--render-diag`.
use dovah_app::assets::AssetProvider;
use dovah_app::convert;
use dovah_nif::{AlphaBlend, AlphaTestFunction, NifFile};
use std::path::Path;

const DATA_DIR: &str = "test-data";
const FIRE_NIF: &str = "meshes\\Clutter\\WoodFires\\FireplaceWood01Burning.nif";

// Optional CLI arg: a different NIF path to census instead
// of the fire NIF (the remap/glow sections below are skipped
// for non-fire NIFs — they read the fire textures by path).
fn target_nif() -> String {
    std::env::args()
        .nth(1)
        .unwrap_or_else(|| FIRE_NIF.to_string())
}

/// The builder's alpha-mode decision (scene.rs ~1901-1944):
/// a cutoff on a textured shape wins (Mask via the test
/// function); otherwise a non-opaque blend wins (Blend/Add);
/// otherwise Opaque (the default). Returns (mode, double_sided).
fn app_alpha_mode(
    textured: bool,
    cutoff: Option<f32>,
    function: AlphaTestFunction,
    blend: AlphaBlend,
) -> (String, bool) {
    if textured && cutoff.is_some() {
        let cutoff = cutoff.unwrap();
        // alpha_mode_for_test (scene.rs ~886): Bevy's Mask is
        // GEQUAL, so GREATER takes the next float above the
        // threshold; LESS/LEQUAL/EQUAL/NOTEQUAL fall back to
        // Opaque (none occur in SE data).
        match function {
            AlphaTestFunction::Greater => (format!("Mask({})", cutoff.next_up()), true),
            AlphaTestFunction::GreaterEqual => (format!("Mask({cutoff})"), true),
            AlphaTestFunction::Never => ("Mask(>1.0)".to_string(), true),
            _ => ("Opaque (test fn has no Mask)".to_string(), false),
        }
    } else if blend != AlphaBlend::Opaque {
        match blend {
            AlphaBlend::Blend => ("Blend".to_string(), true),
            AlphaBlend::Additive => ("Add".to_string(), true),
            AlphaBlend::Opaque => ("Opaque".to_string(), false),
        }
    } else {
        ("Opaque".to_string(), false)
    }
}

fn rgba_stats(label: &str, data: &[u8], w: u32, h: u32) {
    let n = (w * h) as usize;
    let px = &data[..n * 4];
    let (mut sr, mut sg, mut sb, mut sa) = (0u64, 0u64, 0u64, 0u64);
    let (mut a_min, mut a_max) = (255u8, 0u8);
    let mut opaque = 0u64;
    for c in px.chunks_exact(4) {
        sr += c[0] as u64;
        sg += c[1] as u64;
        sb += c[2] as u64;
        sa += c[3] as u64;
        a_min = a_min.min(c[3]);
        a_max = a_max.max(c[3]);
        if c[3] > 128 {
            opaque += 1;
        }
    }
    let n = n as u64;
    println!(
        "  {label}: {w}x{h} mean RGBA=({},{},{},{}) alpha=[{},{}] texels>50% alpha={:.1}%",
        sr / n,
        sg / n,
        sb / n,
        sa / n,
        a_min,
        a_max,
        opaque as f64 * 100.0 / n as f64
    );
}

fn main() {
    let nif_path = target_nif();
    let mut assets = AssetProvider::new(Path::new(DATA_DIR));
    let bytes = assets.read_file(&nif_path).expect("nif");
    let nif = NifFile::from_bytes(&bytes).expect("parse nif");
    let meshes = nif.meshes();
    println!("NIF: {nif_path} — {} meshes", meshes.len());

    let mut atlas_path: Option<String> = None;
    let mut gradient_path: Option<String> = None;
    let mut glow_path: Option<String> = None;

    for m in &meshes {
        let textured = m
            .textures
            .diffuse
            .as_ref()
            .map(|p| assets.read_file(p).is_some())
            .unwrap_or(false);
        let (mode, dbl) = app_alpha_mode(
            textured,
            m.alpha_cutoff,
            m.alpha_test_function,
            m.alpha_blend,
        );
        let base_color = if textured || m.alpha_blend != AlphaBlend::Opaque {
            "WHITE"
        } else {
            "grey 0.85"
        };
        // Vertex-color stats.
        let n = m.vertex_colors.len().max(1) as f32;
        let (mut cr, mut cg, mut cb, mut ca) = (0f32, 0f32, 0f32, 0f32);
        let (mut amin, mut amax) = (f32::MAX, f32::MIN);
        for c in &m.vertex_colors {
            cr += c[0];
            cg += c[1];
            cb += c[2];
            ca += c[3];
            amin = amin.min(c[3]);
            amax = amax.max(c[3]);
        }
        // UV bbox.
        let (mut ulo, mut vhi) = (f32::MAX, f32::MIN);
        let (mut uhi, mut vlo) = (f32::MIN, f32::MAX);
        for uv in &m.uvs {
            ulo = ulo.min(uv[0]);
            uhi = uhi.max(uv[0]);
            vlo = vlo.min(uv[1]);
            vhi = vhi.max(uv[1]);
        }
        // Local bounds.
        let (mut mn, mut mx) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in &m.vertices {
            for a in 0..3 {
                mn[a] = mn[a].min(v[a]);
                mx[a] = mx[a].max(v[a]);
            }
        }
        println!(
            "\n  {:?} verts={} tris={} bounds=({:.2},{:.2},{:.2})..({:.2},{:.2},{:.2})",
            m.name,
            m.vertices.len(),
            m.indices.len() / 3,
            mn[0],
            mn[1],
            mn[2],
            mx[0],
            mx[1],
            mx[2]
        );
        println!(
            "    nif: unlit={} blend={:?} test={:?} cutoff={:?} emissive=[{:.2},{:.2},{:.2}]",
            m.unlit, m.alpha_blend, m.alpha_test_function, m.alpha_cutoff, m.emissive[0],
            m.emissive[1], m.emissive[2]
        );
        println!(
            "    nif: diffuse={:?} gradient={:?} normal={:?} effect_shader={} uv_anim={}",
            m.textures.diffuse,
            m.textures.gradient,
            m.textures.normal,
            m.effect_shader.is_some(),
            m.uv_offset_anim.is_some()
        );
        println!(
            "    nif: vcolors n={} mean_rgb=({:.2},{:.2},{:.2}) mean_a={:.2} alpha=[{:.2},{:.2}] uvs u[{:.3},{:.3}] v[{:.3},{:.3}]",
            m.vertex_colors.len(),
            cr / n,
            cg / n,
            cb / n,
            ca / n,
            if amin == f32::MAX { 0.0 } else { amin },
            if amax == f32::MIN { 0.0 } else { amax },
            ulo,
            uhi,
            vlo,
            vhi
        );
        println!(
            "    APP MATERIAL: base_color={base_color} alpha_mode={mode} double_sided={dbl} unlit={} emissive_set={} uv_transform_anim={}",
            m.unlit,
            m.emissive != [0.0, 0.0, 0.0],
            m.uv_offset_anim.is_some()
        );
        // Remember the texture paths for part 2.
        if m.name == "Flames:0" {
            atlas_path = m.textures.diffuse.clone();
            gradient_path = m.textures.gradient.clone();
        }
        if m.name == "Glow" {
            glow_path = m.textures.diffuse.clone();
        }
    }

    // Part 2: the remap, re-verified through the production
    // function on the current tree.
    println!("\n--- palette remap (production function) ---");
    match (atlas_path, gradient_path) {
        (Some(atlas), Some(grad)) => {
            println!("  atlas={atlas} gradient={grad}");
            let atlas_bytes = assets.read_file(&atlas).expect("atlas bytes");
            let grad_bytes = assets.read_file(&grad).expect("gradient bytes");
            let raw = convert::dds_to_bevy_image(&atlas_bytes).expect("decode raw atlas");
            let remapped = convert::dds_palette_remap_to_bevy_image(
                &atlas_bytes,
                &grad_bytes,
                true,
                true,
            )
            .expect("remap atlas");
            let size = raw.texture_descriptor.size;
            rgba_stats(
                "atlas RAW mip0",
                raw.data.as_ref().expect("raw data"),
                size.width,
                size.height,
            );
            let size = remapped.texture_descriptor.size;
            rgba_stats(
                "atlas REMAPPED mip0",
                remapped.data.as_ref().expect("remapped data"),
                size.width,
                size.height,
            );
        }
        _ => println!("  Flames:0 diffuse/gradient not found — remap skipped"),
    }

    // Part 3: the glow texture's alpha.
    println!("\n--- glow texture alpha ---");
    match glow_path {
        Some(path) => {
            println!("  glow={path}");
            let bytes = assets.read_file(&path).expect("glow bytes");
            let img = convert::dds_to_bevy_image(&bytes).expect("decode glow");
            let size = img.texture_descriptor.size;
            rgba_stats(
                "glow mip0",
                img.data.as_ref().expect("glow data"),
                size.width,
                size.height,
            );
        }
        None => println!("  Glow diffuse not found — skipped"),
    }
}
