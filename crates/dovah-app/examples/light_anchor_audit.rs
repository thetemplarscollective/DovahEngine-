//! FAR-anchor lighting diagnostic (§155, Dylan's decision on
//! Report #8): per-light linear contributions at the §150
//! K-comparison anchors (NEAR / MID / FAR) in the Sleeping Giant
//! Inn, computed by mirroring the vendored Bevy 0.20.1 PBR
//! point-light path on the engine's OWN data:
//!
//!   - lights: `cell::load_cell` (the same PlacedObject/LightData
//!     the renderer spawns from — XRDS-delta effective radii,
//!     §151), spawned exactly as scene.rs::spawn_light does
//!     (intensity = K * fade, range = radius, radius 0);
//!   - geometry: every placed object's NIF converted with
//!     `convert::nif_mesh_to_bevy` (the renderer's own conversion)
//!     and placed with the renderer's own transform
//!     (coords::to_bevy_position / to_bevy_rotation);
//!   - materials: convert::skyrim_roughness / skyrim_reflectance
//!     + the NIF specular colour, textures decoded with
//!     convert::dds_to_bevy_image / dds_normal_to_bevy_image
//!     (so the normal X-inversion + Z-reconstruction match; the
//!     shader-side flip_normal_map_y = true is applied here);
//!   - shading: a line-by-line mirror of vendor/bevy_pbr's
//!     pbr_lighting.wesl `point_light` for a zero-radius point
//!     light (no clearcoat, no light texture): Burley diffuse,
//!     GGX specular with the multiscatter compensation, and the
//!     patched getDistanceAttenuation (saturate(1 - x^2), §139).
//!     The light intensity the shader sees is
//!     PointLight.intensity / (4pi): the division happens at
//!     extraction (registry bevy_pbr-0.20.1 render/light.rs:574)
//!     before the cluster upload multiplies colour x intensity
//!     (light.rs:1378).
//!   - shadow visibility: exact geometric raycasts against the
//!     cell's real triangles (the renderer applies a shadow map
//!     ONLY to the selected shadow light — the hearth fire; the
//!     geometric value is reported for every light, and the
//!     "predicted render" sum applies it only where the renderer
//!     does).
//!
//! DESKTOP-ONLY analysis example; it changes no shipping code
//! path. Usage: cargo run -p dovah-app --example
//! light_anchor_audit (from the workspace root; reads test-data/).

use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use dovah_app::{cell, coords, convert, scene};
use dovah_bsa::BsaArchive;
use dovah_esm::Plugin;
use dovah_nif::NifFile;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::Path;

const DATA_DIR: &str = "test-data";
const ESM_PATH: &str = "test-data/Skyrim.esm";
const INN_FORM_ID: u32 = 0x000133c6;
/// scene.rs SKYRIM_LIGHT_LUX_SCALE as implemented (§147: the
/// value is provisional; this diagnostic audits the render at
/// the implemented value, it does not re-derive it).
const K_IMPLEMENTED: f32 = 24_750.0;
/// Bevy Exposure::INDOOR (ev100 7.0) -> multiplier:
/// exp2(-7.0) / 1.2 (bevy_camera-0.20.1 camera.rs `exposure()`).
const EXPOSURE_MULT: f32 = 0.006_510_416_5;

/// The §150 anchors: world points (Bevy metres, floor y = 0)
/// and the pixel boxes measured there (1680x1050 renders).
const ANCHORS: [(&str, [f32; 3], [i32; 4]); 3] = [
    ("NEAR", [-6.5, 0.0, 2.3], [612, 606, 716, 688]),
    ("MID", [-5.3, 0.0, 2.3], [620, 664, 736, 754]),
    ("FAR", [-11.2, 0.0, 2.8], [508, 441, 624, 531]),
];
/// §150 camera: pos (0,4,3), look (-7.3,0.5,0), FOV 70 deg.
const CAM_POS: Vec3 = Vec3::new(0.0, 4.0, 3.0);
const CAM_LOOK: Vec3 = Vec3::new(-7.3, 0.5, 0.0);

// ----------------------------------------------------------------
// Archives (pattern from collision_coverage_probe.rs)

fn normalize(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

struct Archives {
    archives: Vec<BsaArchive<File>>,
    index: HashMap<String, usize>,
}

impl Archives {
    fn open_all(data_dir: &Path) -> Self {
        let mut paths: Vec<_> = fs::read_dir(data_dir)
            .expect("read data dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .map(|e| e.eq_ignore_ascii_case("bsa"))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();
        let mut out = Archives {
            archives: Vec::new(),
            index: HashMap::new(),
        };
        for path in paths {
            match BsaArchive::open(&path) {
                Ok(archive) => {
                    let idx = out.archives.len();
                    for stored in archive.list() {
                        out.index.entry(normalize(stored)).or_insert(idx);
                    }
                    out.archives.push(archive);
                }
                Err(e) => eprintln!("warning: could not open {}: {e}", path.display()),
            }
        }
        out
    }

    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        // PlacedObject model paths are NIF-root relative
        // ("Furniture\\..."); BSA entries carry the "meshes\\"
        // prefix. Try both.
        for cand in [format!("meshes\\{path}"), path.to_string()] {
            if let Some(&idx) = self.index.get(&normalize(&cand)) {
                if let Ok(bytes) = self.archives[idx].extract(&cand) {
                    return Some(bytes);
                }
                let stored: String = self.archives[idx]
                    .list()
                    .into_iter()
                    .find(|s| normalize(s) == normalize(&cand))?
                    .to_string();
                if let Ok(bytes) = self.archives[idx].extract(&stored) {
                    return Some(bytes);
                }
            }
        }
        None
    }
}

// ----------------------------------------------------------------
// Colour helpers

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_u8_to_linear(rgb: [u8; 3]) -> Vec3 {
    Vec3::new(
        srgb_to_linear(rgb[0] as f32 / 255.0),
        srgb_to_linear(rgb[1] as f32 / 255.0),
        srgb_to_linear(rgb[2] as f32 / 255.0),
    )
}

fn lum(v: Vec3) -> f32 {
    0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z
}

// ----------------------------------------------------------------
// Shader mirrors (vendor/bevy_pbr/src/render/pbr_lighting.wesl).
// All take the perceptual roughness exactly as the shader's
// layers[].roughness carries it; formulas copied literally.

fn f_schlick(f0: f32, f90: f32, x: f32) -> f32 {
    f0 + (f90 - f0) * (1.0 - x).powi(5)
}

/// Fd_Burley (wesl:536): returns the Burley factor incl. 1/PI.
fn fd_burley(roughness: f32, ndotv: f32, ndotl: f32, ldoth: f32) -> f32 {
    let f90 = 0.5 + 2.0 * roughness * ldoth * ldoth;
    let light_scatter = f_schlick(1.0, f90, ndotl);
    let view_scatter = f_schlick(1.0, f90, ndotv);
    light_scatter * view_scatter * (1.0 / std::f32::consts::PI)
}

/// D_GGX (wesl:172).
fn d_ggx(roughness: f32, ndoth: f32) -> f32 {
    let one_minus = 1.0 - ndoth * ndoth;
    let a = ndoth * roughness;
    let k = roughness / (one_minus + a * a);
    k * k * (1.0 / std::f32::consts::PI)
}

/// V_SmithGGXCorrelated (wesl:211).
fn v_smith(roughness: f32, ndotv: f32, ndotl: f32) -> f32 {
    let a2 = roughness * roughness;
    let lambda_v = ndotl * ((ndotv - a2 * ndotv) * ndotv + a2).sqrt();
    let lambda_l = ndotv * ((ndotl - a2 * ndotl) * ndotl + a2).sqrt();
    0.5 / (lambda_v + lambda_l)
}

/// fresnel (wesl:345): f90 = saturate(dot(F0, 50 * 0.33)).
fn fresnel(f0: Vec3, ldoth: f32) -> Vec3 {
    let f90 = (f0.dot(Vec3::splat(50.0 * 0.33))).clamp(0.0, 1.0);
    f0 + (f90 - f0) * (1.0 - ldoth).powi(5)
}

/// F_AB polynomial branch (wesl:552, no DFG_LUT).
fn f_ab(roughness: f32, ndotv: f32) -> Vec2 {
    let c0 = Vec4::new(-1.0, -0.0275, -0.572, 0.022);
    let c1 = Vec4::new(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = (r.x * r.x).min((-9.28 * ndotv).exp2()) * r.x + r.y;
    let v = Vec2::new(-1.04, 1.04) * a004 + Vec2::new(r.z, r.w);
    Vec2::new(v.x.max(0.00005), v.y.max(0.00005))
}

/// specular() + specular_multiscatter (wesl:431/357) for a
/// zero-radius point light (a' = a, specular_intensity = 1).
fn specular_brdf(roughness: f32, f0: Vec3, ndotv: f32, ndotl: f32, ndoth: f32, ldoth: f32) -> Vec3 {
    let d = d_ggx(roughness, ndoth);
    let v = v_smith(roughness, ndotv, ndotl);
    let f = fresnel(f0, ldoth);
    let fab = f_ab(roughness, ndotv);
    let mut fr = (d * v) * f;
    // multiscatter compensation: Fr *= 1 + F0 * (1/(F_ab.x+F_ab.y) - 1)
    let comp = 1.0 + f0 * (1.0 / (fab.x + fab.y) - 1.0);
    fr *= comp;
    fr
}

// ----------------------------------------------------------------
// World geometry (renderer-converted meshes, world space)

#[derive(Clone, Default)]
struct MaterialInfo {
    roughness: f32,
    reflectance: f32,
    /// Specular tint, sRGB components as stored in the NIF.
    spec_tint_srgb: [f32; 3],
    diffuse_path: Option<String>,
    normal_path: Option<String>,
    unlit: bool,
}

struct MeshData {
    name: String,
    object_edid: String,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    /// xyz = tangent, w = handedness.
    tangents: Vec<Vec4>,
    colors: Vec<Vec4>,
    indices: Vec<u32>,
    material: MaterialInfo,
}

struct Tri {
    mesh: usize,
    v: [u32; 3],
    min: Vec3,
    max: Vec3,
}

struct World {
    meshes: Vec<MeshData>,
    tris: Vec<Tri>,
    grid: HashMap<(i32, i32, i32), Vec<u32>>,
}

fn attr_f32x3(mesh: &Mesh, attr: bevy::mesh::MeshVertexAttribute) -> Vec<Vec3> {
    match mesh.attribute(attr) {
        Some(VertexAttributeValues::Float32x3(v)) => {
            v.iter().map(|a| Vec3::new(a[0], a[1], a[2])).collect()
        }
        _ => Vec::new(),
    }
}

fn attr_f32x2(mesh: &Mesh) -> Vec<Vec2> {
    match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(v)) => {
            v.iter().map(|a| Vec2::new(a[0], a[1])).collect()
        }
        _ => Vec::new(),
    }
}

fn attr_f32x4(mesh: &Mesh, attr: bevy::mesh::MeshVertexAttribute) -> Vec<Vec4> {
    match mesh.attribute(attr) {
        Some(VertexAttributeValues::Float32x4(v)) => {
            v.iter().map(|a| Vec4::new(a[0], a[1], a[2], a[3])).collect()
        }
        _ => Vec::new(),
    }
}

impl World {
    fn build(cell_data: &cell::CellData, archives: &mut Archives) -> World {
        let mut world = World {
            meshes: Vec::new(),
            tris: Vec::new(),
            grid: HashMap::new(),
        };
        let mut nif_cache: HashMap<String, Option<Vec<u8>>> = HashMap::new();
        for object in &cell_data.objects {
            if object.is_actor {
                continue;
            }
            let Some(model_path) = &object.model_path else {
                continue;
            };
            let bytes = nif_cache
                .entry(model_path.clone())
                .or_insert_with(|| archives.read_file(model_path))
                .clone();
            let Some(bytes) = bytes else {
                eprintln!("  [world] NIF bytes NOT FOUND for {model_path}");
                continue;
            };
            let Ok(nif) = NifFile::from_bytes(&bytes) else {
                eprintln!("  [world] NIF parse FAILED for {model_path}");
                continue;
            };
            let t = Transform {
                translation: coords::to_bevy_position(object.position),
                rotation: coords::to_bevy_rotation(object.rotation),
                scale: Vec3::splat(object.scale),
                ..Default::default()
            };
            for mesh in nif.meshes() {
                let Some(bevy_mesh) = convert::nif_mesh_to_bevy(&mesh) else {
                    continue;
                };
                let positions = attr_f32x3(&bevy_mesh, Mesh::ATTRIBUTE_POSITION);
                if positions.is_empty() {
                    continue;
                }
                let mut normals = attr_f32x3(&bevy_mesh, Mesh::ATTRIBUTE_NORMAL);
                if normals.len() != positions.len() {
                    normals = vec![Vec3::Y; positions.len()];
                }
                let uvs = attr_f32x2(&bevy_mesh);
                let tangents = attr_f32x4(&bevy_mesh, Mesh::ATTRIBUTE_TANGENT);
                let colors = attr_f32x4(&bevy_mesh, Mesh::ATTRIBUTE_COLOR);
                let indices: Vec<u32> = match bevy_mesh.indices() {
                    Some(bevy::mesh::Indices::U32(v)) => v.clone(),
                    _ => continue,
                };
                let (roughness, reflectance, spec_tint) = match &mesh.shader_material {
                    Some(s) => (
                        convert::skyrim_roughness(s.glossiness),
                        convert::skyrim_reflectance(s.specular_strength),
                        s.specular_color,
                    ),
                    None => (
                        convert::DEFAULT_ROUGHNESS,
                        convert::DEFAULT_REFLECTANCE,
                        [1.0, 1.0, 1.0],
                    ),
                };
                let mesh_idx = world.meshes.len();
                let wp: Vec<Vec3> = positions
                    .iter()
                    .map(|p| t.translation + t.rotation * (t.scale * *p))
                    .collect();
                let wn: Vec<Vec3> = normals
                    .iter()
                    .map(|n| (t.rotation * *n).normalize_or_zero())
                    .collect();
                let wt: Vec<Vec4> = tangents
                    .iter()
                    .map(|v| {
                        let r = t.rotation * Vec3::new(v.x, v.y, v.z);
                        Vec4::new(r.x, r.y, r.z, v.w)
                    })
                    .collect();
                world.meshes.push(MeshData {
                    name: mesh.name.clone(),
                    object_edid: object.base_edid.clone(),
                    positions: wp,
                    normals: wn,
                    uvs,
                    tangents: wt,
                    colors,
                    indices: indices.clone(),
                    material: MaterialInfo {
                        roughness,
                        reflectance,
                        spec_tint_srgb: spec_tint,
                        diffuse_path: mesh.textures.diffuse.clone(),
                        normal_path: mesh.textures.normal.clone(),
                        unlit: mesh.unlit,
                    },
                });
                for tri_idx in indices.chunks_exact(3) {
                    let v = [tri_idx[0], tri_idx[1], tri_idx[2]];
                    let (a, b, c) = (
                        world.meshes[mesh_idx].positions[v[0] as usize],
                        world.meshes[mesh_idx].positions[v[1] as usize],
                        world.meshes[mesh_idx].positions[v[2] as usize],
                    );
                    let min = a.min(b).min(c);
                    let max = a.max(b).max(c);
                    world.tris.push(Tri {
                        mesh: mesh_idx,
                        v,
                        min,
                        max,
                    });
                }
            }
        }
        // Uniform grid over triangle AABBs (1 m cells).
        for (i, tri) in world.tris.iter().enumerate() {
            let lo = (tri.min - Vec3::splat(0.01)).floor();
            let hi = (tri.max + Vec3::splat(0.01)).floor();
            for x in lo.x as i32..=hi.x as i32 {
                for y in lo.y as i32..=hi.y as i32 {
                    for z in lo.z as i32..=hi.z as i32 {
                        world.grid.entry((x, y, z)).or_default().push(i as u32);
                    }
                }
            }
        }
        world
    }

    /// Candidate triangles for a segment: grid cells overlapped
    /// by the segment's AABB.
    fn candidates(&self, a: Vec3, b: Vec3) -> Vec<u32> {
        let lo = a.min(b).floor();
        let hi = a.max(b).floor();
        let mut set: HashSet<u32> = HashSet::new();
        for x in lo.x as i32..=hi.x as i32 {
            for y in lo.y as i32..=hi.y as i32 {
                for z in lo.z as i32..=hi.z as i32 {
                    if let Some(v) = self.grid.get(&(x, y, z)) {
                        set.extend(v.iter().copied());
                    }
                }
            }
        }
        set.into_iter().collect()
    }

    /// Möller–Trumbore over candidates. Returns (t, tri, bary)
    /// for the nearest hit with t in (t_min, t_max).
    fn raycast(&self, origin: Vec3, dir: Vec3, t_min: f32, t_max: f32) -> Option<(f32, usize, Vec3)> {
        let end = origin + dir * t_max;
        let mut best: Option<(f32, usize, Vec3)> = None;
        for ci in self.candidates(origin, end) {
            let tri = &self.tris[ci as usize];
            let m = &self.meshes[tri.mesh];
            let (a, b, c) = (
                m.positions[tri.v[0] as usize],
                m.positions[tri.v[1] as usize],
                m.positions[tri.v[2] as usize],
            );
            let e1 = b - a;
            let e2 = c - a;
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                continue;
            }
            let inv = 1.0 / det;
            let s = origin - a;
            let u = s.dot(p) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = s.cross(e1);
            let v = dir.dot(q) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(q) * inv;
            if t < t_min || t > t_max {
                continue;
            }
            if best.as_ref().map(|(bt, _, _)| t < *bt).unwrap_or(true) {
                best = Some((t, ci as usize, Vec3::new(1.0 - u - v, u, v)));
            }
        }
        best
    }

    /// Geometric visibility between a surface point (offset along
    /// its normal) and a light position: 1.0 = unoccluded.
    fn visibility(&self, point: Vec3, normal: Vec3, light_pos: Vec3, offset: f32) -> f32 {
        let origin = point + normal * offset;
        let to_light = light_pos - origin;
        let d = to_light.length();
        if d < 1e-4 {
            return 1.0;
        }
        let dir = to_light / d;
        match self.raycast(origin, dir, 0.01, d - 0.03) {
            Some(_) => 0.0,
            None => 1.0,
        }
    }
}

// ----------------------------------------------------------------
// Textures (decoded exactly as the renderer decodes them)

struct TexImage {
    w: u32,
    h: u32,
    /// ALL mip levels concatenated (as the convert fns emit
    /// them), RGBA8 bytes.
    data: Vec<u8>,
    srgb: bool,
    /// (width, height, byte offset) per mip level present.
    mips: Vec<(u32, u32, usize)>,
}

struct TexCache {
    map: HashMap<String, Option<TexImage>>,
}

impl TexCache {
    fn get(&mut self, archives: &mut Archives, path: &str, normal: bool) -> Option<&TexImage> {
        let key = format!("{}|{}", if normal { "n" } else { "c" }, normalize(path));
        if !self.map.contains_key(&key) {
            let bytes = archives.read_file(path);
            let img = bytes.and_then(|b| {
                if normal {
                    convert::dds_normal_to_bevy_image(&b)
                } else {
                    convert::dds_to_bevy_image(&b)
                }
            });
            let tex = img.and_then(|img| {
                let data = img.data.as_ref()?;
                let (w, h) = (img.width(), img.height());
                let need = (w * h * 4) as usize;
                if data.len() < need {
                    return None;
                }
                let mut mips = Vec::new();
                let (mut mw, mut mh, mut off) = (w, h, 0usize);
                while off + (mw * mh * 4) as usize <= data.len() && mw >= 1 && mh >= 1 {
                    mips.push((mw, mh, off));
                    off += (mw * mh * 4) as usize;
                    mw = (mw / 2).max(1);
                    mh = (mh / 2).max(1);
                    if mw == 1 && mh == 1 && mips.len() > 1 {
                        break;
                    }
                }
                Some(TexImage {
                    w,
                    h,
                    data: data.clone(),
                    srgb: !normal,
                    mips,
                })
            });
            self.map.insert(key.clone(), tex);
        }
        self.map.get(&key).and_then(|o| o.as_ref())
    }
}

/// Bilinear sample with repeat wrap at a mip level. Returns raw
/// texel values in [0,1] per channel (sRGB-encoded for colour
/// maps).
fn sample_tex_mip(tex: &TexImage, uv: Vec2, mip: usize) -> Vec4 {
    let (tw, th, off) = tex
        .mips
        .get(mip)
        .copied()
        .unwrap_or((tex.w, tex.h, 0));
    let u = uv.x.rem_euclid(1.0) * tw as f32 - 0.5;
    let v = uv.y.rem_euclid(1.0) * th as f32 - 0.5;
    let x0 = u.floor();
    let y0 = v.floor();
    let fx = u - x0;
    let fy = v - y0;
    let xi = |i: f32| (i as i64).rem_euclid(tw as i64) as usize;
    let yi = |i: f32| (i as i64).rem_euclid(th as i64) as usize;
    let mut out = Vec4::ZERO;
    for (dx, dy, wgt) in [
        (0.0, 0.0, (1.0 - fx) * (1.0 - fy)),
        (1.0, 0.0, fx * (1.0 - fy)),
        (0.0, 1.0, (1.0 - fx) * fy),
        (1.0, 1.0, fx * fy),
    ] {
        let idx = off + (yi(y0 + dy) * tw as usize + xi(x0 + dx)) * 4;
        let px = Vec4::new(
            tex.data[idx] as f32 / 255.0,
            tex.data[idx + 1] as f32 / 255.0,
            tex.data[idx + 2] as f32 / 255.0,
            tex.data[idx + 3] as f32 / 255.0,
        );
        out += px * wgt;
    }
    out
}

fn sample_tex(tex: &TexImage, uv: Vec2) -> Vec4 {
    sample_tex_mip(tex, uv, 0)
}

// ----------------------------------------------------------------
// Lights (the engine's own resolution)

struct Light {
    ref_id: u32,
    base_edid: String,
    pos: Vec3,
    radius_m: f32,
    colour_lin: Vec3,
    colour_y: f32,
    fade: f32,
    intensity: f32,
    /// The renderer applies shadow mapping only to this light
    /// (the selected largest-radius shadow-flagged one).
    shadow_applied: bool,
}

fn build_lights(cell_data: &cell::CellData) -> Vec<Light> {
    let mut raw: Vec<(u32, String, Vec3, f32, Vec3, f32, bool)> = Vec::new();
    for object in &cell_data.objects {
        let Some(light) = &object.light else { continue };
        let pos = coords::to_bevy_position(object.position);
        let radius_m = (light.radius as f32 / coords::SKYRIM_UNITS_PER_METER).clamp(1.0, 40.0);
        raw.push((
            object.ref_form_id,
            object.base_edid.clone(),
            pos,
            radius_m,
            srgb_u8_to_linear(light.color),
            light.fade,
            light.casts_shadows(),
        ));
    }
    // scene.rs selection: the largest-radius shadow-flagged light
    // is the scene's one shadow caster.
    let shadow_ref = raw
        .iter()
        .filter(|r| r.6)
        .max_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal))
        .map(|r| r.0);
    raw.into_iter()
        .map(|(ref_id, base_edid, pos, radius_m, colour_lin, fade, _)| Light {
            ref_id,
            base_edid,
            pos,
            radius_m,
            colour_y: lum(colour_lin),
            colour_lin,
            fade,
            intensity: K_IMPLEMENTED * fade / (4.0 * std::f32::consts::PI),
            shadow_applied: Some(ref_id) == shadow_ref,
        })
        .collect()
}

// ----------------------------------------------------------------
// Shading one surface sample

#[derive(Clone)]
struct Sample {
    p: Vec3,
    n_geo: Vec3,
    /// Geometric face normal of the hit triangle (from
    /// positions) — distinguishes "the surface is sloped" from
    /// "the stored vertex normals are welded/diagonal".
    face_n: Vec3,
    n_map: Vec3,
    albedo: Vec3,
    /// Diffuse albedo sampled at mip levels 2 and 3 (residual
    /// sensitivity: the GPU area-averages through the mip chain
    /// at grazing angles; mip-0 point samples may not).
    albedo_mip2: Vec3,
    albedo_mip3: Vec3,
    roughness: f32,
    f0: Vec3,
    mesh: usize,
    has_normal_map: bool,
}

fn interp<T: std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T> + Copy>(
    vals: &[T],
    v: [u32; 3],
    bary: Vec3,
) -> Option<T> {
    if vals.is_empty() {
        return None;
    }
    Some(
        vals[v[0] as usize] * bary.x
            + vals[v[1] as usize] * bary.y
            + vals[v[2] as usize] * bary.z,
    )
}

fn shade_sample(
    world: &World,
    texcache: &mut TexCache,
    archives: &mut Archives,
    tri_idx: usize,
    bary: Vec3,
) -> Option<Sample> {
    let tri = &world.tris[tri_idx];
    let m = &world.meshes[tri.mesh];
    let p = interp(&m.positions, tri.v, bary)?;
    let face_n = {
        let (a, b, c) = (
            m.positions[tri.v[0] as usize],
            m.positions[tri.v[1] as usize],
            m.positions[tri.v[2] as usize],
        );
        (b - a).cross(c - a).normalize_or_zero()
    };
    let n_geo = interp(&m.normals, tri.v, bary)?.normalize_or_zero();
    if n_geo == Vec3::ZERO {
        return None;
    }
    let uv = interp(&m.uvs, tri.v, bary).unwrap_or(Vec2::ZERO);
    let vcol = interp(&m.colors, tri.v, bary).unwrap_or(Vec4::ONE);
    // Albedo: diffuse texel (sRGB-decoded) x vertex colour.
    let base_col = Vec3::new(vcol.x, vcol.y, vcol.z);
    let mut albedo = base_col;
    let mut albedo_mip2 = base_col;
    let mut albedo_mip3 = base_col;
    if let Some(path) = &m.material.diffuse_path {
        if let Some(tex) = texcache.get(archives, path, false) {
            let lin = |t: Vec4| {
                Vec3::new(
                    srgb_to_linear(t.x),
                    srgb_to_linear(t.y),
                    srgb_to_linear(t.z),
                )
            };
            albedo = base_col * lin(sample_tex(tex, uv));
            albedo_mip2 = base_col * lin(sample_tex_mip(tex, uv, 2));
            albedo_mip3 = base_col * lin(sample_tex_mip(tex, uv, 3));
        }
    }
    // Normal-mapped normal.
    let mut n_map = n_geo;
    let mut has_normal_map = false;
    if let Some(path) = &m.material.normal_path {
        if let Some(tex) = texcache.get(archives, path, true) {
            let t = sample_tex(tex, uv);
            // Converted image: X already inverted at decode, Z
            // reconstructed. The shader flips Y
            // (flip_normal_map_y = true in scene.rs).
            let ts = Vec3::new(t.x * 2.0 - 1.0, -(t.y * 2.0 - 1.0), t.z * 2.0 - 1.0);
            let tan4 = interp(&m.tangents, tri.v, bary);
            let (t_vec, b_vec) = match tan4 {
                Some(tv) if tv.truncate() != Vec3::ZERO => {
                    let tt = (tv.truncate() - n_geo * tv.truncate().dot(n_geo)).normalize_or_zero();
                    let bb = n_geo.cross(tt) * tv.w;
                    (tt, bb)
                }
                _ => {
                    // Derivative-frame fallback (what the GPU does
                    // without a tangent attribute): per-triangle
                    // TBN from position/UV edges.
                    let (a, b, c) = (
                        m.positions[tri.v[0] as usize],
                        m.positions[tri.v[1] as usize],
                        m.positions[tri.v[2] as usize],
                    );
                    if m.uvs.len() == m.positions.len() {
                        let (uva, uvb, uvc) = (
                            m.uvs[tri.v[0] as usize],
                            m.uvs[tri.v[1] as usize],
                            m.uvs[tri.v[2] as usize],
                        );
                        let e1 = b - a;
                        let e2 = c - a;
                        let d1 = uvb - uva;
                        let d2 = uvc - uva;
                        let det = d1.x * d2.y - d2.x * d1.y;
                        if det.abs() > 1e-8 {
                            let tt = ((e1 * d2.y - e2 * d1.y) / det
                                - n_geo * ((e1 * d2.y - e2 * d1.y) / det).dot(n_geo))
                                .normalize_or_zero();
                            let bb = ((e2 * d1.x - e1 * d2.x) / det
                                - n_geo * ((e2 * d1.x - e1 * d2.x) / det).dot(n_geo))
                                .normalize_or_zero();
                            (tt, bb)
                        } else {
                            (Vec3::ZERO, Vec3::ZERO)
                        }
                    } else {
                        (Vec3::ZERO, Vec3::ZERO)
                    }
                }
            };
            if t_vec != Vec3::ZERO {
                n_map = (t_vec * ts.x + b_vec * ts.y + n_geo * ts.z).normalize_or_zero();
                has_normal_map = true;
            }
        }
    }
    // F0 dielectric = 0.16 * (reflectance * specular_tint)^2
    // (pbr_functions.wesl calculate_F0_dielectric; the tint is
    // folded into the reflectance vec3 in pbr_fragment).
    let tint_lin = Vec3::new(
        srgb_to_linear(m.material.spec_tint_srgb[0]),
        srgb_to_linear(m.material.spec_tint_srgb[1]),
        srgb_to_linear(m.material.spec_tint_srgb[2]),
    );
    let f0 = 0.16 * (m.material.reflectance * tint_lin) * (m.material.reflectance * tint_lin);
    Some(Sample {
        p,
        n_geo,
        face_n,
        n_map,
        albedo,
        albedo_mip2,
        albedo_mip3,
        roughness: m.material.roughness,
        f0,
        mesh: tri.mesh,
        has_normal_map,
    })
}

/// Per-light shading terms at one sample, for one choice of
/// shading normal. Returns (diffuse_rgb, specular_rgb) BEFORE
/// light colour / attenuation / visibility are applied, plus
/// (distance, attenuation, NdotL).
fn light_terms(sample: &Sample, n: Vec3, v: Vec3, light: &Light) -> (Vec3, Vec3, f32, f32, f32) {
    let to_light = light.pos - sample.p;
    let d = to_light.length();
    if d < 1e-5 {
        return (Vec3::ZERO, Vec3::ZERO, d, 0.0, 0.0);
    }
    let l = to_light / d;
    let att = scene::skyrim_falloff(d, light.radius_m, 1.0);
    let ndotl = n.dot(l).clamp(0.0, 1.0);
    if att <= 0.0 || ndotl <= 0.0 {
        return (Vec3::ZERO, Vec3::ZERO, d, att, ndotl);
    }
    let ndotv = n.dot(v).clamp(0.0, 1.0);
    let h = (v + l).normalize_or_zero();
    let ndoth = n.dot(h).clamp(0.0, 1.0);
    let ldoth = l.dot(h).clamp(0.0, 1.0);
    let diffuse = sample.albedo * fd_burley(sample.roughness, ndotv, ndotl, ldoth);
    let spec = specular_brdf(sample.roughness, sample.f0, ndotv, ndotl, ndoth, ldoth);
    (diffuse, spec, d, att, ndotl)
}

// ----------------------------------------------------------------
// Camera unprojection (mirror of k-sweep/geometry.py)

fn unproject_floor(px: f32, py: f32) -> Vec3 {
    let (w, h) = (1680.0f32, 1050.0f32);
    let f = (CAM_LOOK - CAM_POS).normalize();
    let r = f.cross(Vec3::Y).normalize();
    let u = r.cross(f);
    let tv = (70.0f32.to_radians() / 2.0).tan();
    let th = tv * w / h;
    let ndc_x = 2.0 * (px + 0.5) / w - 1.0;
    let ndc_y = 1.0 - 2.0 * (py + 0.5) / h;
    let d = (f + r * (ndc_x * th) + u * (ndc_y * tv)).normalize();
    let t = (0.0 - CAM_POS.y) / d.y;
    CAM_POS + d * t
}

// ----------------------------------------------------------------

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let indexes = cell::PluginIndexes::build(&plugin);
    let cell_rec = plugin
        .all_records()
        .into_iter()
        .find(|r| r.form_id == INN_FORM_ID)
        .expect("inn cell record");
    let edid = cell_rec.edid().unwrap_or_default();
    let cell_data = cell::load_cell(&plugin, &indexes, &edid, None).expect("load inn cell");
    let mut archives = Archives::open_all(Path::new(DATA_DIR));

    let lights = build_lights(&cell_data);
    println!("=== ENGINE LIGHTS IN THE INN CELL ({}) ===", lights.len());
    for l in &lights {
        println!(
            "  ref {:#010x} {:<28} pos ({:6.2},{:5.2},{:6.2}) R {:5.3} m  fade {:.2}  intensity {:.0}  colourY {:.3}{}",
            l.ref_id, l.base_edid, l.pos.x, l.pos.y, l.pos.z, l.radius_m, l.fade,
            l.intensity, l.colour_y,
            if l.shadow_applied { "  SHADOW (renderer-applied)" } else { "" }
        );
    }

    let world = World::build(&cell_data, &mut archives);
    println!(
        "\nworld: {} meshes, {} triangles",
        world.meshes.len(),
        world.tris.len()
    );
    let mut texcache = TexCache { map: HashMap::new() };

    for (name, centre, box_) in ANCHORS {
        println!("\n================ ANCHOR {name} ================");
        // --- centre sample (the §150 anchor point) ---
        let down_origin = Vec3::new(centre[0], 2.5, centre[2]);
        let centre_hit = world.raycast(down_origin, Vec3::new(0.0, -1.0, 0.0), 0.0, 6.0);
        if let Some((_, tri_idx, bary)) = centre_hit {
            if let Some(s) = shade_sample(&world, &mut texcache, &mut archives, tri_idx, bary) {
                let mesh = &world.meshes[s.mesh];
                println!(
                    "centre surface: mesh '{}' (object {}) at ({:.2},{:.2},{:.2})",
                    mesh.name, mesh.object_edid, s.p.x, s.p.y, s.p.z
                );
                println!(
                    "  albedo lin ({:.3},{:.3},{:.3}) Y {:.3} | roughness {:.2} | N_geo ({:.2},{:.2},{:.2}) | N_map ({:.2},{:.2},{:.2}) | normal map {}",
                    s.albedo.x, s.albedo.y, s.albedo.z, lum(s.albedo), s.roughness,
                    s.n_geo.x, s.n_geo.y, s.n_geo.z, s.n_map.x, s.n_map.y, s.n_map.z,
                    if s.has_normal_map { "sampled" } else { "NONE" }
                );
                let v = (CAM_POS - s.p).normalize();
                println!(
                    "  {:<28} {:>5} {:>6} {:>7} {:>7} {:>5} {:>10} {:>10} {:>10}",
                    "light", "d", "att", "NdotL_g", "NdotL_m", "vis", "diff_Y", "spec_Y", "tot_Y"
                );
                let mut sum = Vec3::ZERO;
                for light in &lights {
                    let (diff_m, spec_m, d, att, ndotl_m) =
                        light_terms(&s, s.n_map, v, light);
                    let (_, _, _, _, ndotl_g) = light_terms(&s, s.n_geo, v, light);
                    let vis = world.visibility(s.p, s.n_geo, light.pos, 0.02);
                    let vis_applied = if light.shadow_applied { vis } else { 1.0 };
                    // The shader multiplies diffuse and specular
                    // each by NdotL (the specular light's own
                    // NdotL equals the diffuse one here because
                    // L_spec = L for a zero-radius light).
                    let total = (diff_m * ndotl_m + spec_m * ndotl_m)
                        * light.colour_lin
                        * light.intensity
                        * att
                        * vis_applied;
                    sum += total;
                    println!(
                        "  {:#010x} {:<18} {:5.2} {:6.3} {:7.3} {:7.3} {:5.2} {:10.4} {:10.4} {:10.4}",
                        light.ref_id,
                        light.base_edid,
                        d,
                        att,
                        ndotl_g,
                        ndotl_m,
                        vis,
                        lum(diff_m * ndotl_m * light.colour_lin * light.intensity * att),
                        lum(spec_m * ndotl_m * light.colour_lin * light.intensity * att),
                        lum(total),
                    );
                }
                println!(
                    "  SUM pre-tonemap linear Y at centre (K=24750): {:.4}  (x exposure {:.6} = {:.5})",
                    lum(sum),
                    EXPOSURE_MULT,
                    lum(sum) * EXPOSURE_MULT
                );
            }
        } else {
            println!("centre: NO surface hit below the anchor point");
        }

        // --- footprint aggregate over the §150 pixel box ---
        let [x0, y0, x1, y1] = box_;
        let stride = 4i32;
        let mut n_samples = 0u32;
        let mut surface_hist: HashMap<String, u32> = HashMap::new();
        // Per-light accumulators (means of linear Y at K=24750).
        let mut acc_budget = 0.0f32; // att x NdotL(vertex normal) x colourY, no albedo/BRDF
        let mut acc_budget_flat = 0.0f32; // att x cos(flat-up normal) x colourY — the TRUE §150 budget
        let mut acc_total_mip2 = 0.0f32; // total with diffuse albedo from mip 2
        let mut acc_total_mip3 = 0.0f32; // total with diffuse albedo from mip 3
        let mut acc_diff_geo = 0.0f32;
        let mut acc_diff_map = 0.0f32;
        let mut acc_spec_map = 0.0f32;
        let mut acc_total_pred = 0.0f32; // diff_map + spec_map, vis where renderer applies it
        let mut acc_total_vis_all = 0.0f32; // same but geometric vis on every light
        let mut acc_albedo_y = 0.0f32;
        let mut acc_hit_y = 0.0f32;
        let mut acc_face_n = Vec3::ZERO;
        let mut acc_vert_n = Vec3::ZERO;
        let mut acc_vis_fire: Vec<f32> = Vec::new();
        let mut per_light_total: HashMap<u32, f32> = HashMap::new();
        let mut py = y0;
        while py < y1 {
            let mut px = x0;
            while px < x1 {
                let fp = unproject_floor(px as f32, py as f32);
                let origin = Vec3::new(fp.x, 2.5, fp.z);
                if let Some((_, tri_idx, bary)) =
                    world.raycast(origin, Vec3::new(0.0, -1.0, 0.0), 0.0, 6.0)
                {
                    if let Some(s) = shade_sample(&world, &mut texcache, &mut archives, tri_idx, bary)
                    {
                        let mesh = &world.meshes[s.mesh];
                        if !mesh.material.unlit {
                            n_samples += 1;
                            *surface_hist
                                .entry(format!("{} / {}", mesh.object_edid, mesh.name))
                                .or_default() += 1;
                            acc_albedo_y += lum(s.albedo);
                            acc_hit_y += s.p.y;
                            acc_face_n += s.face_n;
                            acc_vert_n += s.n_geo;
                            let v = (CAM_POS - s.p).normalize();
                            for light in &lights {
                                let (diff_m, spec_m, d, att, ndotl_m) =
                                    light_terms(&s, s.n_map, v, light);
                                let (diff_g, _, _, _, ndotl_g) =
                                    light_terms(&s, s.n_geo, v, light);
                                let vis = world.visibility(s.p, s.n_geo, light.pos, 0.02);
                                let vis_r = if light.shadow_applied { vis } else { 1.0 };
                                let scale = light.colour_lin * light.intensity * att;
                                acc_budget += att * ndotl_g * light.colour_y;
                                let cos_flat = if d > 1e-5 {
                                    ((light.pos.y - s.p.y) / d).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                acc_budget_flat += att * cos_flat * light.colour_y;
                                let mut s_m2 = s.clone();
                                s_m2.albedo = s.albedo_mip2;
                                let (diff_m2, _, _, _, _) = light_terms(&s_m2, s.n_map, v, light);
                                acc_total_mip2 +=
                                    lum((diff_m2 + spec_m) * ndotl_m * scale) * vis_r;
                                let mut s_m3 = s.clone();
                                s_m3.albedo = s.albedo_mip3;
                                let (diff_m3, _, _, _, _) = light_terms(&s_m3, s.n_map, v, light);
                                acc_total_mip3 +=
                                    lum((diff_m3 + spec_m) * ndotl_m * scale) * vis_r;
                                acc_diff_geo += lum(diff_g * ndotl_g * scale);
                                acc_diff_map += lum(diff_m * ndotl_m * scale);
                                acc_spec_map += lum(spec_m * ndotl_m * scale);
                                acc_total_pred +=
                                    lum((diff_m + spec_m) * ndotl_m * scale) * vis_r;
                                acc_total_vis_all +=
                                    lum((diff_m + spec_m) * ndotl_m * scale) * vis;
                                *per_light_total.entry(light.ref_id).or_default() +=
                                    lum((diff_m + spec_m) * ndotl_m * scale) * vis_r;
                                if light.shadow_applied {
                                    acc_vis_fire.push(vis);
                                }
                            }
                        }
                    }
                }
                px += stride;
            }
            py += stride;
        }
        let n = n_samples.max(1) as f32;
        println!(
            "footprint: {} shaded samples; surfaces: {}",
            n_samples,
            surface_hist
                .iter()
                .map(|(k, c)| format!("{k} x{c}"))
                .collect::<Vec<_>>()
                .join("; ")
        );
        println!("  mean albedo Y {:.3}", acc_albedo_y / n);
        {
            let fn_mean = acc_face_n / n;
            let vn_mean = acc_vert_n / n;
            println!(
                "  mean hit height y {:.3} | mean FACE normal ({:.2},{:.2},{:.2}) | mean VERTEX normal ({:.2},{:.2},{:.2})",
                acc_hit_y / n, fn_mean.x, fn_mean.y, fn_mean.z, vn_mean.x, vn_mean.y, vn_mean.z
            );
        }
        if !acc_vis_fire.is_empty() {
            println!(
                "  hearth-light geometric visibility over footprint: mean {:.3} (min {:.2}, max {:.2})",
                acc_vis_fire.iter().sum::<f32>() / acc_vis_fire.len() as f32,
                acc_vis_fire.iter().cloned().fold(f32::MAX, f32::min),
                acc_vis_fire.iter().cloned().fold(f32::MIN, f32::max),
            );
        }
        println!("  decomposition (mean linear Y at K=24750, pre-tonemap):");
        println!("    TRUE flat budget (att x cos[flat-up] x colourY, no albedo): {:.4}", acc_budget_flat / n);
        println!("    att x NdotL(vertex normal) x colourY, no albedo/BRDF:        {:.4}", acc_budget / n);
        println!("    diffuse, geometric normal:                    {:.4}", acc_diff_geo / n);
        println!("    diffuse, normal-mapped:                       {:.4}", acc_diff_map / n);
        println!("    specular, normal-mapped:                      {:.4}", acc_spec_map / n);
        println!("    TOTAL predicted (vis only where renderer casts): {:.4}", acc_total_pred / n);
        println!("    TOTAL predicted (geometric vis on all lights):   {:.4}", acc_total_vis_all / n);
        println!(
            "    TOTAL predicted x exposure = {:.5} post-exposure Y (compare inverted measurement)",
            acc_total_pred / n * EXPOSURE_MULT
        );
        println!(
            "    sensitivity: total with diffuse albedo at mip2 = {:.5} post-exposure Y; at mip3 = {:.5}",
            acc_total_mip2 / n * EXPOSURE_MULT,
            acc_total_mip3 / n * EXPOSURE_MULT
        );
        let mut pl: Vec<(u32, f32)> = per_light_total.into_iter().collect();
        pl.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for (ref_id, tot) in pl {
            let l = lights.iter().find(|l| l.ref_id == ref_id).unwrap();
            println!(
                "    per-light {:#010x} {:<24} contributes mean Y {:.4} ({:.1}% of predicted total)",
                ref_id,
                l.base_edid,
                tot / n,
                100.0 * (tot / n) / (acc_total_pred / n).max(1e-9)
            );
        }
    }
    println!("\nInverted measured point-only Y at K=24750 (from the §150 renders,");
    println!("per-pixel Tony-LUT inversion, linear space): NEAR 0.01792, MID 0.00773, FAR 0.02637.");
}
