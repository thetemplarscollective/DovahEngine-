//! Face-feature diagnosis probe v3 (v0.4.14 defect 6 follow-up):
//! why do Delphine's eyes/brows/mouth never render?
//!
//! v2/v2.1 measured feature-vertex "burial" inside the head skin
//! with a single forward ray — but the ray direction was never
//! verified, and two geometry fixes built on it (vertex push in
//! both directions, double-sided materials) changed ZERO pixels.
//! v3 answers the four follow-up questions in one run:
//!
//! (a) BURIAL, BOTH RAY DIRECTIONS: the parity test with the
//!     forward ray (0.13,1.0,0.29) AND its exact reverse. A
//!     closed mesh gives identical parity in any direction; if
//!     the percentages invert, the burial was a measurement
//!     artifact (e.g. the neck opening corrupting the test).
//! (b) SKIN CLOSED-NESS: boundary-edge count on the skin mesh
//!     (edges used by exactly one triangle). A closed head
//!     except the neck ring means the parity test is
//!     trustworthy for face vertices.
//! (c) SPAWN TRACE: for every mesh in the NIF, run the EXACT
//!     decisions `spawn_nif` makes — the rig-mesh skip, and the
//!     real `convert::nif_mesh_to_bevy` (Some/None + the Bevy
//!     mesh's bounds) — plus the material fields
//!     `real_material` consumes (diffuse, alpha cutoff/blend,
//!     unlit, emissive, shader gloss/spec), UV range, vertex
//!     color stats, the stored-normals inversion test (+ mean
//!     dot), and the placed bounds. If a feature mesh is
//!     dropped, this shows the stage.
//! (d) TEXTURE ALPHA: for every diffuse, decode mip 0 from the
//!     texture BSAs and report alpha min/max/mean + the
//!     fraction below the mesh's Mask cutoff. A cutoff above
//!     every texel's alpha = an invisible mouth.
//!
//! v4 adds (e) FRONTAL VISIBILITY: each feature vertex is
//! ray-tested from a head-on camera in Bevy-local space
//! against the converted skin mesh — the question the burial
//! test cannot answer (can the camera actually see the
//! feature, holes and all?). Plus boundary-edge buckets
//! locating the skin holes, and the `textures/` retry in the
//! texture lookup (matching `AssetProvider::read_file`).
//!
//! Usage: cargo run -p dovah-app --example face_feature_probe --
//!        <facegen-nif-path-in-meshes-bsa> [...]

use bevy::render::mesh::{Mesh as BevyMesh, VertexAttributeValues};
use dovah_bsa::BsaArchive;
use dovah_dds::DdsImage;
use dovah_nif::NifFile;
use std::collections::HashMap;

const MESHES0: &str = "test-data/Skyrim_-_Meshes0.bsa";
const MESHES1: &str = "test-data/Skyrim_-_Meshes1.bsa";
const TEXTURES: &[&str] = &[
    "test-data/Skyrim_-_Textures0.bsa",
    "test-data/Skyrim_-_Textures1.bsa",
    "test-data/Skyrim_-_Textures2.bsa",
    "test-data/Skyrim_-_Textures3.bsa",
    "test-data/Skyrim_-_Textures4.bsa",
    "test-data/Skyrim_-_Textures5.bsa",
    "test-data/Skyrim_-_Textures6.bsa",
    "test-data/Skyrim_-_Textures7.bsa",
    "test-data/Skyrim_-_Textures8.bsa",
];

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Möller–Trumbore: distance along `dir` from `orig` to the
/// triangle, or None. `dir` need not be normalized.
fn ray_tri(orig: [f32; 3], dir: [f32; 3], v0: [f32; 3], v1: [f32; 3], v2: [f32; 3]) -> Option<f32> {
    let e1 = sub(v1, v0);
    let e2 = sub(v2, v0);
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let t = sub(orig, v0);
    let u = dot(t, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(t, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let dist = dot(e2, q) * inv;
    if dist > 1e-4 {
        Some(dist)
    } else {
        None
    }
}

/// Parity burial test: (inside, total, mean/median/max depth).
fn burial(
    skin_verts: &[[f32; 3]],
    skin_indices: &[u32],
    placed: &[[f32; 3]],
    dir: [f32; 3],
) -> (usize, usize, f32, f32, f32) {
    let tris = skin_indices.len() / 3;
    let (mut inside, mut outside) = (0usize, 0usize);
    let mut depths: Vec<f32> = Vec::new();
    for o in placed {
        let mut hits = 0usize;
        let mut nearest = f32::INFINITY;
        for i in 0..tris {
            let (a, b, c) = (
                skin_verts[skin_indices[i * 3] as usize],
                skin_verts[skin_indices[i * 3 + 1] as usize],
                skin_verts[skin_indices[i * 3 + 2] as usize],
            );
            if let Some(d) = ray_tri(*o, dir, a, b, c) {
                hits += 1;
                if d < nearest {
                    nearest = d;
                }
            }
        }
        if hits % 2 == 1 {
            inside += 1;
            if nearest.is_finite() {
                depths.push(nearest);
            }
        } else {
            outside += 1;
        }
    }
    depths.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let (dmean, dmed, dmax) = if depths.is_empty() {
        (0.0, 0.0, 0.0)
    } else {
        (
            depths.iter().sum::<f32>() / depths.len() as f32,
            depths[depths.len() / 2],
            depths[depths.len() - 1],
        )
    };
    (inside, inside + outside, dmean, dmed, dmax)
}

/// v4.3: mouth forward-ray detail. The burial test says ~33%
/// of mouth vertices have a clear forward path (even parity)
/// while the camera test says 0% are visible — where ARE the
/// escaping vertices? If they cluster at the lip front (max y),
/// the mouth hole aligns with the lips and the camera test is
/// suspect; if they cluster at the back/edges, the hole does not
/// align with the lips and the mouth is genuinely walled off.
/// Returns (escape_n, escape_mean_yz, blocked_n,
/// blocked_mean_yz, hit_dist_min/med/max, lip_front_escape_n,
/// lip_front_n).
#[allow(clippy::too_many_arguments)]
fn mouth_forward(
    skin_verts: &[[f32; 3]],
    skin_indices: &[u32],
    placed: &[[f32; 3]],
    dir: [f32; 3],
) -> (
    usize,
    [f32; 2],
    usize,
    [f32; 2],
    (f32, f32, f32),
    usize,
    usize,
) {
    let tris = skin_indices.len() / 3;
    let max_y = placed.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max);
    let (mut esc_n, mut esc_y, mut esc_z) = (0usize, 0.0f32, 0.0f32);
    let (mut blk_n, mut blk_y, mut blk_z) = (0usize, 0.0f32, 0.0f32);
    let (mut lip_esc, mut lip_n) = (0usize, 0usize);
    let mut dists: Vec<f32> = Vec::new();
    for o in placed {
        let mut nearest = f32::INFINITY;
        for i in 0..tris {
            let (a, b, c) = (
                skin_verts[skin_indices[i * 3] as usize],
                skin_verts[skin_indices[i * 3 + 1] as usize],
                skin_verts[skin_indices[i * 3 + 2] as usize],
            );
            if let Some(d) = ray_tri(*o, dir, a, b, c) {
                if d < nearest {
                    nearest = d;
                }
            }
        }
        let is_lip_front = o[1] >= max_y - 1.0;
        if nearest.is_finite() {
            blk_n += 1;
            blk_y += o[1];
            blk_z += o[2];
            dists.push(nearest);
            if is_lip_front {
                lip_n += 1;
            }
        } else {
            esc_n += 1;
            esc_y += o[1];
            esc_z += o[2];
            if is_lip_front {
                lip_n += 1;
                lip_esc += 1;
            }
        }
    }
    dists.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let dstats = if dists.is_empty() {
        (0.0, 0.0, 0.0)
    } else {
        (
            dists[0],
            dists[dists.len() / 2],
            dists[dists.len() - 1],
        )
    };
    (
        esc_n,
        [
            if esc_n > 0 { esc_y / esc_n as f32 } else { 0.0 },
            if esc_n > 0 { esc_z / esc_n as f32 } else { 0.0 },
        ],
        blk_n,
        [
            if blk_n > 0 { blk_y / blk_n as f32 } else { 0.0 },
            if blk_n > 0 { blk_z / blk_n as f32 } else { 0.0 },
        ],
        dstats,
        lip_esc,
        lip_n,
    )
}

/// Mean dot between stored normals and winding-derived face
/// normals — the same sampling as
/// `convert::stored_normals_are_inverted` (stride to ~64
/// triangles), but returning the mean instead of the boolean.
/// Negative = stored normals oppose the winding.
fn mean_normal_dot(vertices: &[[f32; 3]], indices: &[u32], normals: &[[f32; 3]]) -> Option<f32> {
    let tri_count = indices.len() / 3;
    if tri_count == 0 || normals.is_empty() {
        return None;
    }
    let stride = (tri_count / 64).max(1);
    let mut sum = 0.0f32;
    let mut n = 0usize;
    for t in (0..tri_count).step_by(stride) {
        let (ia, ib, ic) = (
            indices[t * 3] as usize,
            indices[t * 3 + 1] as usize,
            indices[t * 3 + 2] as usize,
        );
        if ia >= vertices.len()
            || ib >= vertices.len()
            || ic >= vertices.len()
            || ia >= normals.len()
            || ib >= normals.len()
            || ic >= normals.len()
        {
            continue;
        }
        let (a, b, c) = (vertices[ia], vertices[ib], vertices[ic]);
        let u = sub(b, a);
        let v = sub(c, a);
        let mut f = cross(u, v);
        let fl = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
        if fl < 1e-9 {
            continue;
        }
        f = [f[0] / fl, f[1] / fl, f[2] / fl];
        let mut s = [
            normals[ia][0] + normals[ib][0] + normals[ic][0],
            normals[ia][1] + normals[ib][1] + normals[ic][1],
            normals[ia][2] + normals[ib][2] + normals[ic][2],
        ];
        let sl = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        if sl < 1e-6 {
            continue;
        }
        s = [s[0] / sl, s[1] / sl, s[2] / sl];
        sum += dot(f, s);
        n += 1;
    }
    if n >= 4 {
        Some(sum / n as f32)
    } else {
        None
    }
}

/// Mean dot between winding-derived face normals and the
/// outward direction (triangle centroid minus the skin's
/// bounds center). Positive = the winding faces OUTWARD
/// (front faces toward the camera; single-sided culling
/// keeps them); negative = the winding faces INWARD (the
/// mesh is inside-out — single-sided culling hides it from
/// the front, and the stored-normals flip, which trusts the
/// winding, points the normals inward too). Same ~64-triangle
/// sampling as `mean_normal_dot`.
fn mean_winding_outward_dot(
    placed: &[[f32; 3]],
    indices: &[u32],
    skin_center: [f32; 3],
) -> Option<f32> {
    let tri_count = indices.len() / 3;
    if tri_count == 0 {
        return None;
    }
    let stride = (tri_count / 64).max(1);
    let mut sum = 0.0f32;
    let mut n = 0usize;
    for t in (0..tri_count).step_by(stride) {
        let (ia, ib, ic) = (
            indices[t * 3] as usize,
            indices[t * 3 + 1] as usize,
            indices[t * 3 + 2] as usize,
        );
        if ia >= placed.len() || ib >= placed.len() || ic >= placed.len() {
            continue;
        }
        let (a, b, c) = (placed[ia], placed[ib], placed[ic]);
        let mut f = cross(sub(b, a), sub(c, a));
        let fl = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
        if fl < 1e-9 {
            continue;
        }
        f = [f[0] / fl, f[1] / fl, f[2] / fl];
        let centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        let mut o = sub(centroid, skin_center);
        let ol = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
        if ol < 1e-6 {
            continue;
        }
        o = [o[0] / ol, o[1] / ol, o[2] / ol];
        sum += dot(f, o);
        n += 1;
    }
    if n >= 4 {
        Some(sum / n as f32)
    } else {
        None
    }
}

/// v4.2: mean winding-vs-outward dot SPLIT BY REGION, for the
/// skin mesh only. The Delphine closeup shows a sharp dark mask
/// over the face front (below the brow ridge) while the forehead
/// is lit — if the face-front triangles wind inward while the
/// rest winds outward, Bevy's computed normals point into the
/// head there and the face front gets ambient only. Regions (NIF
/// space; face points +Y, brow ridge ~z 126.5): face-front =
/// y>3, z<126.5; forehead = z>=126.5; rest = everything else.
/// Returns (mean, n) per region.
fn region_winding(
    placed: &[[f32; 3]],
    indices: &[u32],
    skin_center: [f32; 3],
) -> ((f32, usize), (f32, usize), (f32, usize)) {
    let tri_count = indices.len() / 3;
    let mut acc = [(0.0f32, 0usize); 3];
    for t in 0..tri_count {
        let (ia, ib, ic) = (
            indices[t * 3] as usize,
            indices[t * 3 + 1] as usize,
            indices[t * 3 + 2] as usize,
        );
        if ia >= placed.len() || ib >= placed.len() || ic >= placed.len() {
            continue;
        }
        let (a, b, c) = (placed[ia], placed[ib], placed[ic]);
        let centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        let region = if centroid[2] >= 126.5 {
            1 // forehead / top
        } else if centroid[1] > 3.0 {
            0 // face front
        } else {
            2 // rest
        };
        let mut f = cross(sub(b, a), sub(c, a));
        let fl = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
        if fl < 1e-9 {
            continue;
        }
        f = [f[0] / fl, f[1] / fl, f[2] / fl];
        let mut o = sub(centroid, skin_center);
        let ol = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
        if ol < 1e-6 {
            continue;
        }
        o = [o[0] / ol, o[1] / ol, o[2] / ol];
        acc[region].0 += dot(f, o);
        acc[region].1 += 1;
    }
    (
        (
            if acc[0].1 > 0 { acc[0].0 / acc[0].1 as f32 } else { 0.0 },
            acc[0].1,
        ),
        (
            if acc[1].1 > 0 { acc[1].0 / acc[1].1 as f32 } else { 0.0 },
            acc[1].1,
        ),
        (
            if acc[2].1 > 0 { acc[2].0 / acc[2].1 as f32 } else { 0.0 },
            acc[2].1,
        ),
    )
}

fn bounds(verts: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in verts {
        for a in 0..3 {
            if v[a] < lo[a] {
                lo[a] = v[a];
            }
            if v[a] > hi[a] {
                hi[a] = v[a];
            }
        }
    }
    (lo, hi)
}

/// assets.rs `normalize()` (minimal): strip a build-machine
/// prefix up to the last `/data/`, backslashes to slashes,
/// lowercase.
fn norm_tex(p: &str) -> String {
    let lower = p.replace('\\', "/").to_lowercase();
    match lower.rfind("/data/") {
        Some(i) => lower[i + 6..].to_string(),
        None => lower,
    }
}

/// (width, height, alpha min/max/mean, fraction alpha==0,
/// mean RGB 0-255). Mirrors `AssetProvider::read_file`: a
/// miss is retried with `textures/` prepended (FaceGen paths
/// like `Actors\Character\Eyes\...` carry no prefix). v4.4
/// adds the mean RGB: the mouth texture's color tells whether
/// the mouth mesh is the mouth INTERIOR (teeth/tongue/gums —
/// pale pink/white, correctly hidden when the mouth is closed)
/// or outer lips (lip-red — should be visible).
fn texture_alpha(tex_bsas: &mut [BsaArchive<std::fs::File>], path: &str) -> Option<(u32, u32, f32, f32, f32, f32, [f32; 3])> {
    let norm = norm_tex(path);
    let prefixed = format!("textures/{norm}");
    let mut bytes: Option<Vec<u8>> = None;
    for cand in [&norm, &prefixed] {
        for bsa in tex_bsas.iter_mut() {
            if let Ok(b) = bsa.extract(cand) {
                bytes = Some(b);
                break;
            }
        }
        if bytes.is_some() {
            break;
        }
    }
    let bytes = bytes?;
    let dds = DdsImage::from_bytes(&bytes).ok()?;
    let img = dds.decode(0).ok()?;
    let px = img.data.len() / 4;
    if px == 0 {
        return None;
    }
    let (mut mn, mut mx, mut sum, mut zeros) = (255u8, 0u8, 0u64, 0usize);
    let mut rgb = [0u64; 3];
    for i in 0..px {
        let a = img.data[i * 4 + 3];
        if a < mn {
            mn = a;
        }
        if a > mx {
            mx = a;
        }
        sum += a as u64;
        if a == 0 {
            zeros += 1;
        }
        for ch in 0..3 {
            rgb[ch] += img.data[i * 4 + ch] as u64;
        }
    }
    Some((
        img.width,
        img.height,
        mn as f32 / 255.0,
        mx as f32 / 255.0,
        sum as f32 / px as f32 / 255.0,
        zeros as f32 / px as f32,
        [
            rgb[0] as f32 / px as f32,
            rgb[1] as f32 / px as f32,
            rgb[2] as f32 / px as f32,
        ],
    ))
}

/// v4.2: decoded diffuse pixels (RGBA8, row-major, file row
/// order) for per-region texture sampling. Same lookup as
/// `texture_alpha` (textures/ retry).
fn texture_pixels(
    tex_bsas: &mut [BsaArchive<std::fs::File>],
    path: &str,
) -> Option<(u32, u32, Vec<u8>)> {
    let norm = norm_tex(path);
    let prefixed = format!("textures/{norm}");
    let mut bytes: Option<Vec<u8>> = None;
    for cand in [&norm, &prefixed] {
        for bsa in tex_bsas.iter_mut() {
            if let Ok(b) = bsa.extract(cand) {
                bytes = Some(b);
                break;
            }
        }
        if bytes.is_some() {
            break;
        }
    }
    let bytes = bytes?;
    let dds = DdsImage::from_bytes(&bytes).ok()?;
    let img = dds.decode(0).ok()?;
    Some((img.width, img.height, img.data))
}

/// v4.2: mean sampled RGB (0-255) per skin region, sampling the
/// decoded diffuse at each triangle's UV centroid. Reported for
/// BOTH v conventions (v as-is, and 1-v) because a v-flip
/// ambiguity would otherwise hide in the numbers. If the
/// face-front samples are dark while the forehead samples are
/// skin-toned, the dark mask is a UV/texture problem, not
/// lighting. Regions match `region_winding` (NIF space).
fn sample_region_rgb(
    placed: &[[f32; 3]],
    indices: &[u32],
    uvs: &[[f32; 2]],
    w: u32,
    h: u32,
    px: &[u8],
) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
    // [region][v-flip?] -> (rgb sum, n). region 0 face-front,
    // 1 forehead, 2 rest; flip 0 = v as-is, 1 = 1-v.
    let mut sum = [[[0.0f64; 3]; 2]; 3];
    let mut n = [[0usize; 2]; 3];
    let tri_count = indices.len() / 3;
    for t in 0..tri_count {
        let (ia, ib, ic) = (
            indices[t * 3] as usize,
            indices[t * 3 + 1] as usize,
            indices[t * 3 + 2] as usize,
        );
        if ia >= placed.len()
            || ib >= placed.len()
            || ic >= placed.len()
            || ia >= uvs.len()
            || ib >= uvs.len()
            || ic >= uvs.len()
        {
            continue;
        }
        let (a, b, c) = (placed[ia], placed[ib], placed[ic]);
        let cz = (a[2] + b[2] + c[2]) / 3.0;
        let cy = (a[1] + b[1] + c[1]) / 3.0;
        let region = if cz >= 126.5 {
            1
        } else if cy > 3.0 {
            0
        } else {
            2
        };
        let cu = (uvs[ia][0] + uvs[ib][0] + uvs[ic][0]) / 3.0;
        let cv = (uvs[ia][1] + uvs[ib][1] + uvs[ic][1]) / 3.0;
        for (fi, vv) in [cv, 1.0 - cv].iter().enumerate() {
            let x = ((cu.clamp(0.0, 1.0) * w as f32) as u32).min(w - 1) as usize;
            let y = ((vv.clamp(0.0, 1.0) * h as f32) as u32).min(h - 1) as usize;
            let o = (y * w as usize + x) * 4;
            for ch in 0..3 {
                sum[region][fi][ch] += px[o + ch] as f64;
            }
            n[region][fi] += 1;
        }
    }
    let mean = |r: usize, f: usize| -> [f32; 3] {
        if n[r][f] == 0 {
            [0.0; 3]
        } else {
            [
                (sum[r][f][0] / n[r][f] as f64) as f32,
                (sum[r][f][1] / n[r][f] as f64) as f32,
                (sum[r][f][2] / n[r][f] as f64) as f32,
            ]
        }
    };
    (
        mean(0, 0),
        mean(1, 0),
        mean(2, 0),
        mean(0, 1),
        mean(1, 1),
        mean(2, 1),
    )
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: face_feature_probe <facegen-nif-path> [...]");
        return;
    }
    let mut bsa0 = BsaArchive::open(MESHES0).expect("open Meshes0");
    let mut bsa1 = BsaArchive::open(MESHES1).expect("open Meshes1");
    let mut tex_bsas: Vec<BsaArchive<std::fs::File>> = TEXTURES
        .iter()
        .map(|p| BsaArchive::open(p).unwrap_or_else(|_| panic!("open {p}")))
        .collect();
    // Face-forward (v2.1) and its exact reverse (v3).
    let dir_fwd = [0.13f32, 1.0, 0.29];
    let dir_rev = [-0.13f32, -1.0, -0.29];
    for path in &paths {
        let norm = path.replace('\\', "/").to_lowercase();
        let bytes = bsa0
            .extract(&norm)
            .or_else(|_| bsa1.extract(&norm))
            .unwrap_or_else(|_| panic!("{path} not found in Meshes BSAs"));
        let nif = NifFile::from_bytes(&bytes).unwrap_or_else(|e| panic!("{path}: {e}"));
        println!("NIF: {path}");
        let meshes = nif.meshes();
        println!("  meshes(): {} shapes", meshes.len());
        let skin = meshes
            .iter()
            .find(|m| {
                (m.name.contains("HeadBreton") || m.name.contains("HeadNord"))
                    && !m.name.contains("Hair")
            })
            .expect("head skin mesh");
        let place = |m: &dovah_nif::Mesh| -> Vec<[f32; 3]> {
            m.vertices.iter().map(|v| m.transform.apply(*v)).collect()
        };
        let skin_verts = place(skin);
        let (skin_lo, skin_hi) = bounds(&skin_verts);
        let skin_center = [
            (skin_lo[0] + skin_hi[0]) / 2.0,
            (skin_lo[1] + skin_hi[1]) / 2.0,
            (skin_lo[2] + skin_hi[2]) / 2.0,
        ];
        println!(
            "  skin {:?}: {} verts, {} tris, skinned={} placed bounds x[{:.1},{:.1}] y[{:.1},{:.1}] z[{:.1},{:.1}]",
            skin.name,
            skin_verts.len(),
            skin.indices.len() / 3,
            skin.skinned,
            skin_lo[0],
            skin_hi[0],
            skin_lo[1],
            skin_hi[1],
            skin_lo[2],
            skin_hi[2]
        );
        // (b) Skin closed-ness: boundary edges (used by exactly
        // one triangle) + their mean Z (neck ring = low Z).
        // Bucketed by region so the holes can be located:
        // front (y>3) vs back (y<-3) vs middle, low z<115
        // (neck) vs mid 115-125 (face) vs high z>125 (crown).
        // Eye sockets read as front/mid-high; the mouth hole
        // as front/mid; the neck ring as low.
        {
            let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
            for t in 0..skin.indices.len() / 3 {
                for e in 0..3 {
                    let (a, b) = (
                        skin.indices[t * 3 + e],
                        skin.indices[t * 3 + (e + 1) % 3],
                    );
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edges.entry(key).or_insert(0) += 1;
                }
            }
            let mut bnd = 0usize;
            let mut zsum = 0.0f32;
            let mut zmin = f32::INFINITY;
            let mut zmax = f32::NEG_INFINITY;
            // [front, mid, back] x [low, mid, high]
            let mut buckets = [[0usize; 3]; 3];
            for ((a, b), c) in &edges {
                if *c == 1 {
                    bnd += 1;
                    let mid = [
                        (skin_verts[*a as usize][0] + skin_verts[*b as usize][0]) / 2.0,
                        (skin_verts[*a as usize][1] + skin_verts[*b as usize][1]) / 2.0,
                        (skin_verts[*a as usize][2] + skin_verts[*b as usize][2]) / 2.0,
                    ];
                    zsum += mid[2];
                    if mid[2] < zmin {
                        zmin = mid[2];
                    }
                    if mid[2] > zmax {
                        zmax = mid[2];
                    }
                    let yi = if mid[1] > 3.0 {
                        0
                    } else if mid[1] < -3.0 {
                        2
                    } else {
                        1
                    };
                    let zi = if mid[2] < 115.0 {
                        0
                    } else if mid[2] <= 125.0 {
                        1
                    } else {
                        2
                    };
                    buckets[yi][zi] += 1;
                }
            }
            println!(
                "  skin closed-ness: {} boundary edges of {} total (mean z {:.1}, range {:.1}..{:.1}; skin z range {:.1}..{:.1})",
                bnd,
                edges.len(),
                if bnd > 0 { zsum / bnd as f32 } else { 0.0 },
                if bnd > 0 { zmin } else { 0.0 },
                if bnd > 0 { zmax } else { 0.0 },
                skin_lo[2],
                skin_hi[2]
            );
            println!(
                "    boundary buckets [y: front/mid/back] x [z: low/mid/high]: front={}/{}/{} mid={}/{}/{} back={}/{}/{}",
                buckets[0][0],
                buckets[0][1],
                buckets[0][2],
                buckets[1][0],
                buckets[1][1],
                buckets[1][2],
                buckets[2][0],
                buckets[2][1],
                buckets[2][2]
            );
        }
        // (e) Frontal visibility: convert the skin to Bevy space
        // once; each feature vertex is then ray-tested from a
        // head-on camera at local (0, 1.74, -2.0) — the face
        // points -Z in Bevy-local space. A vertex is OCCLUDED
        // when a skin triangle sits between the camera and the
        // vertex (2mm margin against self-hits). This is the
        // question the burial test cannot answer: can the camera
        // actually see the feature, holes and all?
        let skin_bevy = dovah_app::convert::nif_mesh_to_bevy(skin);
        let (skin_bpos, skin_bidx): (Vec<[f32; 3]>, Vec<u32>) = match &skin_bevy {
            Some(bm) => {
                let pos = match bm.attribute(BevyMesh::ATTRIBUTE_POSITION) {
                    Some(VertexAttributeValues::Float32x3(p)) => p.clone(),
                    _ => Vec::new(),
                };
                let idx = match bm.indices() {
                    Some(bevy::render::mesh::Indices::U32(v)) => v.clone(),
                    _ => Vec::new(),
                };
                (pos, idx)
            }
            None => (Vec::new(), Vec::new()),
        };
        let cam = [0.0f32, 1.74, -2.0];
        // v4.2: skin bounds center in Bevy space — the "outward"
        // reference for the converted-normals check.
        let skin_center_bevy = if skin_bpos.is_empty() {
            [0.0f32; 3]
        } else {
            let (blo, bhi) = bounds(&skin_bpos);
            [
                (blo[0] + bhi[0]) / 2.0,
                (blo[1] + bhi[1]) / 2.0,
                (blo[2] + bhi[2]) / 2.0,
            ]
        };
        for mesh in &meshes {
            let is_skin = std::ptr::eq(mesh, skin);
            let placed = place(mesh);
            let (lo, hi) = bounds(&placed);
            // (a) Burial, both directions.
            let (in_f, tot_f, mean_f, med_f, max_f) =
                burial(&skin_verts, &skin.indices, &placed, dir_fwd);
            let (in_r, _tot_r, mean_r, med_r, max_r) =
                burial(&skin_verts, &skin.indices, &placed, dir_rev);
            // (c) spawn_nif's rig-mesh skip, simulated exactly.
            let all_white = mesh.vertex_colors.iter().all(|c| {
                c[0] >= 0.99 && c[1] >= 0.99 && c[2] >= 0.99
            });
            let rig_skip = mesh.textures.diffuse.is_none()
                && mesh.uvs.is_empty()
                && all_white;
            let dbl = path.to_ascii_lowercase().contains("facegendata")
                && (mesh.name.contains("Mouth")
                    || mesh.name.contains("Brows")
                    || mesh.name.contains("Eyes"));
            // The real conversion the renderer runs.
            let conv = dovah_app::convert::nif_mesh_to_bevy(mesh);
            let conv_desc = match &conv {
                None => "nif_mesh_to_bevy=None **DROPPED**".to_string(),
                Some(bm) => {
                    let mut desc = String::from("nif_mesh_to_bevy=Some");
                    if let Some(VertexAttributeValues::Float32x3(p)) =
                        bm.attribute(BevyMesh::ATTRIBUTE_POSITION)
                    {
                        let mut blo = [f32::INFINITY; 3];
                        let mut bhi = [f32::NEG_INFINITY; 3];
                        for v in p {
                            for a in 0..3 {
                                if v[a] < blo[a] {
                                    blo[a] = v[a];
                                }
                                if v[a] > bhi[a] {
                                    bhi[a] = v[a];
                                }
                            }
                        }
                        desc.push_str(&format!(
                            " bevy-bounds x[{:.2},{:.2}] y[{:.2},{:.2}] z[{:.2},{:.2}]",
                            blo[0], bhi[0], blo[1], bhi[1], blo[2], bhi[2]
                        ));
                    }
                    desc.push_str(&format!(
                        " attrs uv={} nrm={} tan={} col={}",
                        bm.attribute(BevyMesh::ATTRIBUTE_UV_0).is_some(),
                        bm.attribute(BevyMesh::ATTRIBUTE_NORMAL).is_some(),
                        bm.attribute(BevyMesh::ATTRIBUTE_TANGENT).is_some(),
                        bm.attribute(BevyMesh::ATTRIBUTE_COLOR).is_some()
                    ));
                    desc
                }
            };
            // v4.2: the converted mesh is what the renderer
            // sees — check ITS normals against outward
            // (position minus skin center, Bevy space).
            // Positive = the normals the GPU gets point out of
            // the head (flip correct / winding correct);
            // negative = they point IN (ambient-only dark
            // rendering whatever the NIF-space predicate said).
            let conv_nrm_out = match &conv {
                Some(bm) => match (
                    bm.attribute(BevyMesh::ATTRIBUTE_POSITION),
                    bm.attribute(BevyMesh::ATTRIBUTE_NORMAL),
                ) {
                    (
                        Some(VertexAttributeValues::Float32x3(p)),
                        Some(VertexAttributeValues::Float32x3(n)),
                    ) => {
                        let mut sum = 0.0f32;
                        let mut cnt = 0usize;
                        for (v, nv) in p.iter().zip(n.iter()) {
                            let mut o = sub(*v, skin_center_bevy);
                            let ol =
                                (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
                            if ol < 1e-6 {
                                continue;
                            }
                            o = [o[0] / ol, o[1] / ol, o[2] / ol];
                            sum += dot(*nv, o);
                            cnt += 1;
                        }
                        if cnt > 0 {
                            Some(sum / cnt as f32)
                        } else {
                            None
                        }
                    }
                    _ => None,
                },
                None => None,
            };
            // (e) Frontal visibility from a head-on camera at
            // local (0, 1.74, -2.0): a feature vertex is visible
            // when no skin triangle sits between the camera and
            // the vertex (2mm margin against self-hits).
            let vis_desc = if is_skin {
                String::new()
            } else if let Some(bm) = &conv {
                match bm.attribute(BevyMesh::ATTRIBUTE_POSITION) {
                    Some(VertexAttributeValues::Float32x3(p)) => {
                        let tris = skin_bidx.len() / 3;
                        let mut visible = 0usize;
                        for v in p {
                            let to_v = sub(*v, cam);
                            let dv =
                                (to_v[0] * to_v[0] + to_v[1] * to_v[1] + to_v[2] * to_v[2])
                                    .sqrt();
                            if dv < 1e-6 {
                                continue;
                            }
                            let dir = [to_v[0] / dv, to_v[1] / dv, to_v[2] / dv];
                            let mut blocked = false;
                            for i in 0..tris {
                                let (a, b, c) = (
                                    skin_bpos[skin_bidx[i * 3] as usize],
                                    skin_bpos[skin_bidx[i * 3 + 1] as usize],
                                    skin_bpos[skin_bidx[i * 3 + 2] as usize],
                                );
                                if let Some(d) = ray_tri(cam, dir, a, b, c) {
                                    if d < dv - 0.002 {
                                        blocked = true;
                                        break;
                                    }
                                }
                            }
                            if !blocked {
                                visible += 1;
                            }
                        }
                        format!(
                            "visible from head-on camera: {}/{} ({:.0}%)",
                            visible,
                            p.len(),
                            visible as f32 / p.len() as f32 * 100.0
                        )
                    }
                    _ => "no positions".to_string(),
                }
            } else {
                "not converted".to_string()
            };
            // UV range + vertex color stats.
            let (uv_lo, uv_hi) = if mesh.uvs.is_empty() {
                ([0.0, 0.0], [0.0, 0.0])
            } else {
                let mut lo = [f32::INFINITY; 2];
                let mut hi = [f32::NEG_INFINITY; 2];
                for uv in &mesh.uvs {
                    for a in 0..2 {
                        if uv[a] < lo[a] {
                            lo[a] = uv[a];
                        }
                        if uv[a] > hi[a] {
                            hi[a] = uv[a];
                        }
                    }
                }
                (lo, hi)
            };
            let (vc_n, vc_a_min, vc_a_max, vc_rgb) = if mesh.vertex_colors.is_empty() {
                (0, 0.0, 0.0, [0.0, 0.0, 0.0])
            } else {
                let mut a_min = f32::INFINITY;
                let mut a_max = f32::NEG_INFINITY;
                let mut rgb = [0.0f32; 3];
                for c in &mesh.vertex_colors {
                    if c[3] < a_min {
                        a_min = c[3];
                    }
                    if c[3] > a_max {
                        a_max = c[3];
                    }
                    for a in 0..3 {
                        rgb[a] += c[a];
                    }
                }
                let n = mesh.vertex_colors.len() as f32;
                (
                    mesh.vertex_colors.len(),
                    a_min,
                    a_max,
                    [rgb[0] / n, rgb[1] / n, rgb[2] / n],
                )
            };
            let flip = dovah_app::convert::stored_normals_are_inverted(
                &mesh.vertices,
                &mesh.indices,
                &mesh.normals,
            );
            let mdot = mean_normal_dot(&mesh.vertices, &mesh.indices, &mesh.normals);
            let wout = mean_winding_outward_dot(&placed, &mesh.indices, skin_center);
            let (tr, tt, ts) = (
                mesh.transform.rotation,
                mesh.transform.translation,
                mesh.transform.scale,
            );
            println!(
                "  mesh {:?}{}: {} verts {} tris skinned={} parent={:?}\n    placed x[{:.1},{:.1}] y[{:.1},{:.1}] z[{:.1},{:.1}] t=({:.1},{:.1},{:.1}) rot=[[{:.2},{:.2},{:.2}],[{:.2},{:.2},{:.2}],[{:.2},{:.2},{:.2}]] scale={:.2}",
                mesh.name,
                if is_skin { " [SKIN]" } else { "" },
                mesh.vertices.len(),
                mesh.indices.len() / 3,
                mesh.skinned,
                mesh.parent_node,
                lo[0], hi[0], lo[1], hi[1], lo[2], hi[2],
                tt[0], tt[1], tt[2],
                tr[0][0], tr[0][1], tr[0][2],
                tr[1][0], tr[1][1], tr[1][2],
                tr[2][0], tr[2][1], tr[2][2],
                ts
            );
            if !is_skin {
                println!(
                    "    burial FWD: INSIDE={} ({:.0}%) depth mean={:.2}u med={:.2}u max={:.2}u | REV: INSIDE={} ({:.0}%) depth mean={:.2}u med={:.2}u max={:.2}u",
                    in_f,
                    in_f as f32 / tot_f as f32 * 100.0,
                    mean_f, med_f, max_f,
                    in_r,
                    in_r as f32 / tot_f as f32 * 100.0,
                    mean_r, med_r, max_r
                );
                println!("    frontal visibility: {vis_desc}");
                // v4.3, mouth only: where are the forward-ray
                // escapees? (See mouth_forward.)
                if mesh.name.contains("Mouth") {
                    let (esc_n, esc_yz, blk_n, blk_yz, (dmin, dmed, dmax), lip_esc, lip_n) =
                        mouth_forward(&skin_verts, &skin.indices, &placed, dir_fwd);
                    println!(
                        "    mouth fwd-ray: escape={} mean_yz=({:.1},{:.1}) | blocked={} mean_yz=({:.1},{:.1}) hit_dist min={:.2}u med={:.2}u max={:.2}u | lip-front escape={}/{}",
                        esc_n, esc_yz[0], esc_yz[1],
                        blk_n, blk_yz[0], blk_yz[1],
                        dmin, dmed, dmax, lip_esc, lip_n
                    );
                }
            }
            println!(
                "    spawn: rig_skip={} (diffuse={:?} uvs={} vcolors_all_white={}) double_sided_flag={} | {}",
                rig_skip,
                mesh.textures.diffuse.is_some(),
                mesh.uvs.len(),
                all_white,
                dbl,
                conv_desc
            );
            println!(
                "    material: diffuse={:?} gradient={:?} normal={:?} cutoff={:?} blend={:?} unlit={} emissive=[{:.2},{:.2},{:.2}] shader={}",
                mesh.textures.diffuse,
                mesh.textures.gradient,
                mesh.textures.normal,
                mesh.alpha_cutoff,
                mesh.alpha_blend,
                mesh.unlit,
                mesh.emissive[0],
                mesh.emissive[1],
                mesh.emissive[2],
                match &mesh.shader_material {
                    Some(s) => format!(
                        "type={} gloss={:.0} spec=({:.2},{:.2},{:.2})x{:.2}",
                        s.shader_type,
                        s.glossiness,
                        s.specular_color[0],
                        s.specular_color[1],
                        s.specular_color[2],
                        s.specular_strength
                    ),
                    None => "None".to_string(),
                }
            );
            println!(
                "    uvs: {} range u[{:.3},{:.3}] v[{:.3},{:.3}] | vcolors: n={} alpha[{:.2},{:.2}] mean_rgb=({:.2},{:.2},{:.2}) | normals: n={} flip={} mean_dot={} winding_out={} conv_nrm_out={}",
                mesh.uvs.len(),
                uv_lo[0],
                uv_hi[0],
                uv_lo[1],
                uv_hi[1],
                vc_n,
                vc_a_min,
                vc_a_max,
                vc_rgb[0],
                vc_rgb[1],
                vc_rgb[2],
                mesh.normals.len(),
                flip,
                mdot.map_or("n/a".to_string(), |d| format!("{d:.2}")),
                wout.map_or("n/a".to_string(), |d| format!("{d:.2}")),
                conv_nrm_out.map_or("n/a".to_string(), |d| format!("{d:.2}"))
            );
            // v4.2, skin only: per-region winding + per-region
            // sampled texture RGB — the two candidate causes of
            // the dark face-front mask in the Delphine closeup.
            if is_skin {
                let ((ff, nff), (fh, nfh), (rr, nrr)) =
                    region_winding(&placed, &mesh.indices, skin_center);
                println!(
                    "    skin region winding_out: face-front={:.2} (n={}) forehead={:.2} (n={}) rest={:.2} (n={})",
                    ff, nff, fh, nfh, rr, nrr
                );
                // v4.5: converted normals (what the GPU gets)
                // SPLIT BY CHEEK. The fire-only render proved
                // the fire IS the dominant face light, but the
                // left cheek reads 106.6 R and the right cheek
                // 58.6 R under the same near-frontal fire — if
                // the right cheek's converted normals point away
                // from the fire (bad compute_smooth_normals on
                // that side), that IS the mask. Regions in the
                // converted (Bevy-local, face +Z) frame:
                // face-front z>-0.05, brow y~1.80; her left is
                // +X, her right is -X. Fire dir from her face
                // (local): (-0.09, 0.34, 0.94).
                if let Some(bm) = &conv {
                    if let (
                        Some(VertexAttributeValues::Float32x3(p)),
                        Some(VertexAttributeValues::Float32x3(n)),
                    ) = (
                        bm.attribute(BevyMesh::ATTRIBUTE_POSITION),
                        bm.attribute(BevyMesh::ATTRIBUTE_NORMAL),
                    ) {
                        // [region] -> (normal sum, dot-fire sum, n).
                        // 0 left cheek, 1 right cheek,
                        // 2 forehead, 3 face-front rest.
                        let mut acc = [([0.0f32; 3], 0.0f32, 0usize); 4];
                        let fire = [-0.09f32, 0.34, 0.94];
                        for (v, nv) in p.iter().zip(n.iter()) {
                            let region = if v[2] <= -0.05 {
                                continue;
                            } else if v[1] >= 1.80 {
                                2 // forehead
                            } else if v[1] < 1.65 {
                                continue; // chin/neck
                            } else if v[0] > 0.02 {
                                0 // her left cheek (+X)
                            } else if v[0] < -0.02 {
                                1 // her right cheek (-X)
                            } else {
                                3 // nose / mid face-front
                            };
                            for a in 0..3 {
                                acc[region].0[a] += nv[a];
                            }
                            acc[region].1 += dot(*nv, fire);
                            acc[region].2 += 1;
                        }
                        for (ri, name) in [
                            (0, "left cheek (+X)"),
                            (1, "right cheek (-X)"),
                            (2, "forehead"),
                            (3, "nose/mid"),
                        ] {
                            let (s, df, cnt) = acc[ri];
                            if cnt == 0 {
                                println!("    skin conv-nrm {}: n=0", name);
                                continue;
                            }
                            let n = cnt as f32;
                            println!(
                                "    skin conv-nrm {}: mean_nrm=({:.2},{:.2},{:.2}) dot_fire={:.2} (n={})",
                                name,
                                s[0] / n,
                                s[1] / n,
                                s[2] / n,
                                df / n,
                                cnt
                            );
                        }
                    }
                }
                if let Some(diffuse) = &mesh.textures.diffuse {
                    match texture_pixels(&mut tex_bsas, diffuse) {
                        Some((w, h, px)) => {
                            let (ff0, fh0, rr0, ff1, fh1, rr1) =
                                sample_region_rgb(
                                    &placed,
                                    &mesh.indices,
                                    &mesh.uvs,
                                    w,
                                    h,
                                    &px,
                                );
                            println!(
                                "    skin sampled RGB (v as-is): face-front=({:.0},{:.0},{:.0}) forehead=({:.0},{:.0},{:.0}) rest=({:.0},{:.0},{:.0})",
                                ff0[0], ff0[1], ff0[2],
                                fh0[0], fh0[1], fh0[2],
                                rr0[0], rr0[1], rr0[2]
                            );
                            println!(
                                "    skin sampled RGB (v flipped): face-front=({:.0},{:.0},{:.0}) forehead=({:.0},{:.0},{:.0}) rest=({:.0},{:.0},{:.0})",
                                ff1[0], ff1[1], ff1[2],
                                fh1[0], fh1[1], fh1[2],
                                rr1[0], rr1[1], rr1[2]
                            );
                            // v4.4: lip region only (front,
                            // z 116.5-121.5 — the mouth's
                            // z-range). Pink/red texels here
                            // mean the LIPS are painted on the
                            // skin texture and the mouth mesh
                            // is the interior (correctly hidden
                            // when closed); skin-toned texels
                            // mean the lips live on the mouth
                            // mesh and its occlusion IS the
                            // missing-mouth defect.
                            let mut lip_sum = [[0.0f64; 3]; 2];
                            let mut lip_n = [0usize; 2];
                            let tri_count = mesh.indices.len() / 3;
                            for t in 0..tri_count {
                                let (ia, ib, ic) = (
                                    mesh.indices[t * 3] as usize,
                                    mesh.indices[t * 3 + 1] as usize,
                                    mesh.indices[t * 3 + 2] as usize,
                                );
                                if ia >= placed.len()
                                    || ib >= placed.len()
                                    || ic >= placed.len()
                                    || ia >= mesh.uvs.len()
                                    || ib >= mesh.uvs.len()
                                    || ic >= mesh.uvs.len()
                                {
                                    continue;
                                }
                                let (a, b, c) =
                                    (placed[ia], placed[ib], placed[ic]);
                                let cz = (a[2] + b[2] + c[2]) / 3.0;
                                let cy = (a[1] + b[1] + c[1]) / 3.0;
                                if cy <= 3.0 || cz < 116.5 || cz > 121.5 {
                                    continue;
                                }
                                let cu = (mesh.uvs[ia][0]
                                    + mesh.uvs[ib][0]
                                    + mesh.uvs[ic][0])
                                    / 3.0;
                                let cv = (mesh.uvs[ia][1]
                                    + mesh.uvs[ib][1]
                                    + mesh.uvs[ic][1])
                                    / 3.0;
                                for (fi, vv) in [cv, 1.0 - cv].iter().enumerate()
                                {
                                    let x = ((cu.clamp(0.0, 1.0) * w as f32)
                                        as u32)
                                        .min(w - 1)
                                        as usize;
                                    let y = ((vv.clamp(0.0, 1.0) * h as f32)
                                        as u32)
                                        .min(h - 1)
                                        as usize;
                                    let o = (y * w as usize + x) * 4;
                                    for ch in 0..3 {
                                        lip_sum[fi][ch] +=
                                            px[o + ch] as f64;
                                    }
                                    lip_n[fi] += 1;
                                }
                            }
                            let lip_mean = |fi: usize| -> [f32; 3] {
                                if lip_n[fi] == 0 {
                                    [0.0; 3]
                                } else {
                                    [
                                        (lip_sum[fi][0] / lip_n[fi] as f64)
                                            as f32,
                                        (lip_sum[fi][1] / lip_n[fi] as f64)
                                            as f32,
                                        (lip_sum[fi][2] / lip_n[fi] as f64)
                                            as f32,
                                    ]
                                }
                            };
                            let (l0, l1) = (lip_mean(0), lip_mean(1));
                            println!(
                                "    skin lip-region RGB: v-as-is=({:.0},{:.0},{:.0}) n={} | v-flipped=({:.0},{:.0},{:.0}) n={}",
                                l0[0], l0[1], l0[2], lip_n[0],
                                l1[0], l1[1], l1[2], lip_n[1]
                            );
                        }
                        None => println!("    skin texture: NOT FOUND / UNDECODABLE"),
                    }
                }
            }
            // (d) Texture alpha for the diffuse.
            if let Some(diffuse) = &mesh.textures.diffuse {
                match texture_alpha(&mut tex_bsas, diffuse) {
                    Some((w, h, a_min, a_max, a_mean, frac0, rgb)) => {
                        let below = match mesh.alpha_cutoff {
                            Some(c) => {
                                // Fraction below the cutoff needs
                                // a second pass; approximate from
                                // min/mean/max is not possible —
                                // report the cutoff + range and
                                // let the reader judge. (A cutoff
                                // above max alpha = fully cut.)
                                format!(
                                    " cutoff={c:.3} vs alpha max={a_max:.3} -> {}",
                                    if c > a_max {
                                        "CUTOFF ABOVE ALL ALPHA: FULLY DISCARDED"
                                    } else {
                                        "some texels survive"
                                    }
                                )
                            }
                            None => " (no cutoff)".to_string(),
                        };
                        println!(
                            "    texture: {w}x{h} alpha min={a_min:.3} max={a_max:.3} mean={a_mean:.3} frac_zero={frac0:.3} rgb_mean=({:.0},{:.0},{:.0}){below}",
                            rgb[0], rgb[1], rgb[2]
                        );
                    }
                    None => println!("    texture: NOT FOUND / UNDECODABLE in Textures BSAs"),
                }
            }
        }
    }
}
