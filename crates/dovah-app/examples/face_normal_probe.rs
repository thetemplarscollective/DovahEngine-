//! Face-normal probe (rendering round 3): why do FaceGen
//! faces stay black under point lights?
//!
//! The LGTM + doll render (r3-lgtm-doll-delphine) proved
//! Delphine's face does not respond to point lights at all:
//! the doll light (intensity 3000, 1.0 m in front of her
//! face, shadows off) brightens her body but leaves the face
//! a black mask, and the fire (30000) doesn't light it
//! either — only ambient ever has. Orgnar's face is black
//! too (systematic, male + female).
//!
//! Prime suspect: the FaceGen head face-mesh normals are
//! inverted (or otherwise broken). This probe checks, for
//! each mesh in Delphine's + Orgnar's FaceGen NIFs:
//!   (1) % of stored normals pointing AWAY from the mesh
//!       centroid (a correct convex-ish mesh is ~90%+;
//!       an inverted mesh is ~0%);
//!   (2) % of triangles whose stored vertex normals AGREE
//!       with the winding-derived face normal (cross
//!       product of the triangle edges — a flipped mesh
//!       disagrees on ~100% of triangles).
//! Control: MaleBody_1.nif (the arms DO respond to point
//! lights in the renders — its normals should be ~100%
//! outward / agreeing).
//!
//! Usage: cargo run -p dovah-app --example face_normal_probe

use dovah_app::assets::AssetProvider;
use dovah_nif::NifFile;
use std::path::Path;

const DATA_DIR: &str = "test-data";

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

fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// Determinant of a 3x3 matrix (row-major). Negative = the
/// transform mirrors (flips winding) — which would invert
/// Bevy's computed normals at render time even though the
/// raw mesh winding is outward.
fn det3(m: [[f32; 3]; 3]) -> f32 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

fn probe_nif(assets: &mut AssetProvider, path: &str) {
    println!("\n=== {path} ===");
    let Some(bytes) = assets.read_file(path) else {
        println!("  NOT FOUND in the BSAs");
        return;
    };
    let Ok(nif) = NifFile::from_bytes(&bytes) else {
        println!("  NIF PARSE FAILED");
        return;
    };
    let meshes = nif.meshes();
    println!("  {} meshes", meshes.len());
    for m in &meshes {
        if m.vertices.is_empty() || m.normals.is_empty() {
            // (3) No stored normals: Bevy computes smooth
            // normals from the winding (`compute_smooth_normals`
            // in convert.rs). Is the WINDING normal outward?
            // Per triangle: face normal (v1-v0) x (v2-v0),
            // dotted with (triangle centroid - mesh centroid).
            let n = m.vertices.len() as f32;
            let mut c = [0.0f32; 3];
            for v in &m.vertices {
                c[0] += v[0];
                c[1] += v[1];
                c[2] += v[2];
            }
            c = [c[0] / n, c[1] / n, c[2] / n];
            let mut outward = 0usize;
            let mut tris = 0usize;
            for tri in m.indices.chunks_exact(3) {
                let (i0, i1, i2) =
                    (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 >= m.vertices.len()
                    || i1 >= m.vertices.len()
                    || i2 >= m.vertices.len()
                {
                    continue;
                }
                let v0 = m.vertices[i0];
                let v1 = m.vertices[i1];
                let v2 = m.vertices[i2];
                let e1 = sub(v1, v0);
                let e2 = sub(v2, v0);
                let face_n = cross(e1, e2);
                let fl = len(face_n);
                if fl < 1e-9 {
                    continue;
                }
                let face_n =
                    [face_n[0] / fl, face_n[1] / fl, face_n[2] / fl];
                let tc = [
                    (v0[0] + v1[0] + v2[0]) / 3.0,
                    (v0[1] + v1[1] + v2[1]) / 3.0,
                    (v0[2] + v1[2] + v2[2]) / 3.0,
                ];
                let dir = sub(tc, c);
                let dl = len(dir);
                if dl < 1e-6 {
                    continue;
                }
                tris += 1;
                if dot(face_n, [dir[0] / dl, dir[1] / dl, dir[2] / dl])
                    > 0.0
                {
                    outward += 1;
                }
            }
            let outward_pct = if tris > 0 {
                100.0 * outward as f32 / tris as f32
            } else {
                f32::NAN
            };
            println!(
                "  shape {:<28} verts {:>5} tris {:>5} NO STORED NORMALS — winding-normal outward {:>5.1}%  [tangents {} bitangents {} uvs {}] diffuse={} normal={} transform: scale {:.3} det(rot) {:.3}",
                m.name,
                m.vertices.len(),
                tris,
                outward_pct,
                m.tangents.len(),
                m.bitangents.len(),
                m.uvs.len(),
                m.textures.diffuse.as_deref().unwrap_or("-"),
                m.textures.normal.as_deref().unwrap_or("-"),
                m.transform.scale,
                det3(m.transform.rotation),
            );
            continue;
        }
        // (1) outward fraction vs the centroid.
        let n = m.vertices.len() as f32;
        let mut c = [0.0f32; 3];
        for v in &m.vertices {
            c[0] += v[0];
            c[1] += v[1];
            c[2] += v[2];
        }
        c = [c[0] / n, c[1] / n, c[2] / n];
        let mut outward = 0usize;
        let mut counted = 0usize;
        for (v, nrm) in m.vertices.iter().zip(m.normals.iter()) {
            let dir = sub(*v, c);
            let d = len(dir);
            if d < 1e-6 {
                continue;
            }
            let dir = [dir[0] / d, dir[1] / d, dir[2] / d];
            counted += 1;
            if dot(*nrm, dir) > 0.0 {
                outward += 1;
            }
        }
        let outward_pct = if counted > 0 {
            100.0 * outward as f32 / counted as f32
        } else {
            f32::NAN
        };
        // (2) winding agreement: stored normals vs the
        // triangle's geometric face normal.
        let mut agree = 0usize;
        let mut tris = 0usize;
        for tri in m.indices.chunks_exact(3) {
            let (i0, i1, i2) = (
                tri[0] as usize,
                tri[1] as usize,
                tri[2] as usize,
            );
            if i0 >= m.vertices.len()
                || i1 >= m.vertices.len()
                || i2 >= m.vertices.len()
            {
                continue;
            }
            let v0 = m.vertices[i0];
            let v1 = m.vertices[i1];
            let v2 = m.vertices[i2];
            let e1 = sub(v1, v0);
            let e2 = sub(v2, v0);
            let face_n = cross(e1, e2);
            let fl = len(face_n);
            if fl < 1e-9 {
                continue; // degenerate triangle
            }
            let face_n = [face_n[0] / fl, face_n[1] / fl, face_n[2] / fl];
            // Average stored normal of the triangle's verts.
            let sn = [
                (m.normals[i0][0] + m.normals[i1][0] + m.normals[i2][0])
                    / 3.0,
                (m.normals[i0][1] + m.normals[i1][1] + m.normals[i2][1])
                    / 3.0,
                (m.normals[i0][2] + m.normals[i1][2] + m.normals[i2][2])
                    / 3.0,
            ];
            tris += 1;
            if dot(sn, face_n) > 0.0 {
                agree += 1;
            }
        }
        let agree_pct = if tris > 0 {
            100.0 * agree as f32 / tris as f32
        } else {
            f32::NAN
        };
        println!(
            "  shape {:<28} verts {:>5} tris {:>5} outward {:>5.1}%  winding-agree {:>5.1}%  [normals {} tangents {} bitangents {} uvs {}] diffuse={} normal={} transform: scale {:.3} det(rot) {:.3}",
            m.name,
            m.vertices.len(),
            tris,
            outward_pct,
            agree_pct,
            m.normals.len(),
            m.tangents.len(),
            m.bitangents.len(),
            m.uvs.len(),
            m.textures.diffuse.as_deref().unwrap_or("-"),
            m.textures.normal.as_deref().unwrap_or("-"),
            m.transform.scale,
            det3(m.transform.rotation),
        );
    }
}

fn main() {
    let mut assets = AssetProvider::new(Path::new(DATA_DIR));
    // FaceGen heads: Delphine NPC_ 0x00013478, Orgnar 0x00013479.
    probe_nif(
        &mut assets,
        "meshes\\actors\\character\\facegendata\\facegeom\\skyrim.esm\\00013478.nif",
    );
    probe_nif(
        &mut assets,
        "meshes\\actors\\character\\facegendata\\facegeom\\skyrim.esm\\00013479.nif",
    );
    // Control: the male body — its arms respond to point
    // lights in the renders, so its normals should be good.
    probe_nif(
        &mut assets,
        "meshes\\actors\\character\\character assets\\malebody_1.nif",
    );
}
