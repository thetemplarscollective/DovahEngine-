//! EDI §183 Phase 4 — SCRATCH TOOL (untracked, not engine
//! code): LIMITED bone-scale census across the non-humanoid
//! skeleton families (the §167/§175 set).
//!
//! Why: the CPU reference transforms normals with a
//! scale-factored VECTOR blend; a matrix blend (what a GPU
//! path does) agrees with it exactly when every palette bone
//! matrix is a pure rotation — scale exactly 1, columns
//! orthogonal. On humanoid data both were measured at scale
//! 1.0 / defect ≤6.1e-7 (§181), so the methods coincide.
//! This census checks the same condition across the creature
//! families, on two channels:
//!
//!   (a) HKX reference-pose scale triples, raw: per family,
//!       max |s − 1| over every bone and component, and max
//!       non-uniformity |s_i − s_j| (the engine's transform
//!       representation keeps only component 0 — a non-uniform
//!       authored scale would be silently flattened, which is
//!       itself a census finding if it occurs).
//!   (b) The composed BIND palette matrices of the family's
//!       validated skinned shapes (alignment ∘ reference
//!       world ∘ bone-skin — the matrices the normal methods
//!       actually consume): max |scale − 1| and max rotation
//!       orthogonality defect (max |col_i · col_j|, i≠j — the
//!       §181 audit's metric).
//!
//! Family/NIF discovery is copied from edi_skeleton_families
//! (the §155 D4 tool): same representative skeleton per
//! family, same candidate order, same name-match gate.

use std::collections::HashMap;
use std::path::PathBuf;

use dovah_bsa::BsaArchive;
use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::types::QsTransform;
use dovah_nif::{NifFile, RetainedSkin, Transform as NifTransform};

fn quat_to_mat3(q: [f32; 4]) -> [[f32; 3]; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

fn qs_to_nif_transform(q: &QsTransform) -> NifTransform {
    NifTransform {
        translation: [q.translation[0], q.translation[1], q.translation[2]],
        rotation: quat_to_mat3(q.rotation),
        scale: q.scale[0],
    }
}

fn compose_bone_worlds(skeleton: &Skeleton, locals: &[QsTransform]) -> Vec<NifTransform> {
    let mut worlds: Vec<NifTransform> = Vec::with_capacity(skeleton.bones.len());
    for (i, bone) in skeleton.bones.iter().enumerate() {
        let local = locals
            .get(i)
            .map(qs_to_nif_transform)
            .unwrap_or_else(|| qs_to_nif_transform(&bone.reference));
        let world = if bone.parent >= 0 && (bone.parent as usize) < i {
            worlds[bone.parent as usize].compose(&local)
        } else {
            local
        };
        worlds.push(world);
    }
    worlds
}

fn transform_inverse(t: &NifTransform) -> NifTransform {
    let r = &t.rotation;
    let rt = [
        [r[0][0], r[1][0], r[2][0]],
        [r[0][1], r[1][1], r[2][1]],
        [r[0][2], r[1][2], r[2][2]],
    ];
    let inv_scale = 1.0 / t.scale;
    let neg = [
        -t.translation[0] * inv_scale,
        -t.translation[1] * inv_scale,
        -t.translation[2] * inv_scale,
    ];
    NifTransform {
        translation: [
            rt[0][0] * neg[0] + rt[0][1] * neg[1] + rt[0][2] * neg[2],
            rt[1][0] * neg[0] + rt[1][1] * neg[1] + rt[1][2] * neg[2],
            rt[2][0] * neg[0] + rt[2][1] * neg[1] + rt[2][2] * neg[2],
        ],
        rotation: rt,
        scale: inv_scale,
    }
}

fn bind_alignment(
    skin: &RetainedSkin,
    bind_worlds_by_name: &HashMap<String, NifTransform>,
    ref_worlds: &[NifTransform],
    bone_index: &HashMap<String, usize>,
) -> Option<Vec<NifTransform>> {
    let mut out = Vec::with_capacity(skin.bone_names.len());
    for name in &skin.bone_names {
        if name.is_empty() {
            return None;
        }
        let bind = bind_worlds_by_name.get(name)?;
        let idx = bone_index.get(name)?;
        let reference = ref_worlds.get(*idx)?;
        out.push(bind.compose(&transform_inverse(reference)));
    }
    Some(out)
}

/// (max |scale − 1|, max ortho defect) over a palette.
fn palette_metrics(mats: &[NifTransform]) -> (f32, f32) {
    let mut sdev = 0.0f32;
    let mut omax = 0.0f32;
    for m in mats {
        sdev = sdev.max((m.scale - 1.0).abs());
        for i in 0..3 {
            for j in 0..3 {
                if i != j {
                    let d: f32 = (0..3).map(|k| m.rotation[k][i] * m.rotation[k][j]).sum();
                    omax = omax.max(d.abs());
                }
            }
        }
    }
    (sdev, omax)
}

fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
    let mut anim_bsa =
        BsaArchive::open(dir.join("Skyrim_-_Animations.bsa")).expect("animations bsa");
    let mut mesh_bsas: Vec<BsaArchive<std::fs::File>> =
        ["Skyrim_-_Meshes0.bsa", "Skyrim_-_Meshes1.bsa"]
            .iter()
            .map(|n| BsaArchive::open(dir.join(n)).expect("meshes bsa"))
            .collect();

    let norm = |p: &str| p.replace('/', "\\").to_lowercase();
    let anim_list: Vec<String> = anim_bsa.list().iter().map(|s| s.to_string()).collect();
    let mut skeletons: Vec<String> = anim_list
        .iter()
        .filter(|p| norm(p).ends_with("skeleton.hkx"))
        .cloned()
        .collect();
    skeletons.sort();
    let family_of = |p: &str| -> String {
        let n = norm(p);
        let dir = n.rsplit_once('\\').map(|(d, _)| d).unwrap_or("");
        let rel = dir.strip_prefix("meshes\\actors\\").unwrap_or(dir);
        rel.rsplit_once('\\').map(|(f, _)| f).unwrap_or(rel).to_string()
    };
    let mut fam_count: HashMap<String, usize> = HashMap::new();
    for s in &skeletons {
        *fam_count.entry(family_of(s)).or_default() += 1;
    }
    let mut families: Vec<String> = fam_count.keys().cloned().collect();
    families.sort();
    let representatives: Vec<String> = families
        .iter()
        .map(|f| {
            skeletons
                .iter()
                .find(|s| &family_of(s) == f)
                .expect("representative")
                .clone()
        })
        .collect();
    let mesh_lists: Vec<Vec<String>> = mesh_bsas
        .iter()
        .map(|b| b.list().iter().map(|s| s.to_string()).collect())
        .collect();

    println!(
        "== bone-scale census: {} families ({} skeleton files) ==",
        families.len(),
        skeletons.len()
    );
    let (mut g_hkx_sdev, mut g_hkx_nonuni, mut g_pal_sdev, mut g_pal_omax) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut measured = 0usize;
    let mut flagged: Vec<String> = Vec::new();

    for skel_path in &representatives {
        let family = family_of(skel_path);
        let bytes = match anim_bsa.extract(skel_path) {
            Ok(b) => b,
            Err(e) => {
                println!("FAMILY {family}: NOT MEASURED — skeleton extract failed: {e:?}");
                continue;
            }
        };
        let pf = match Packfile::from_bytes(bytes) {
            Ok(p) => p,
            Err(e) => {
                println!("FAMILY {family}: NOT MEASURED — packfile parse failed: {e:?}");
                continue;
            }
        };
        let skeleton = (|| -> Option<Skeleton> {
            let (_, container) = AnimationContainer::find(&pf).ok()??;
            let obj = *container.skeletons.first()?;
            Skeleton::read(&pf, obj).ok()
        })();
        let Some(skeleton) = skeleton else {
            println!("FAMILY {family}: NOT MEASURED — no readable hkaSkeleton");
            continue;
        };
        // (a) HKX reference scale triples, raw. XYZ ONLY: scale is a
        // [f32; 4] whose 4th lane is padding (0.0 even in
        // QsTransform::IDENTITY) — including it pegs max|s-1| at exactly
        // 1.0 for every bone (first-run artifact, root-caused).
        let (mut hkx_sdev, mut hkx_nonuni) = (0.0f32, 0.0f32);
        let mut worst_bones: Vec<String> = Vec::new();
        for b in &skeleton.bones {
            let s = b.reference.scale;
            let mut dev = 0.0f32;
            for c in &s[..3] {
                dev = dev.max((c - 1.0).abs());
            }
            for i in 0..3 {
                for j in 0..3 {
                    dev = dev.max((s[i] - s[j]).abs());
                }
            }
            hkx_sdev = hkx_sdev.max(dev);
            for i in 0..3 {
                for j in 0..3 {
                    hkx_nonuni = hkx_nonuni.max((s[i] - s[j]).abs());
                }
            }
            if dev > 1e-3 {
                worst_bones.push(format!(
                    "{} scale=({:.4},{:.4},{:.4})",
                    b.name, s[0], s[1], s[2]
                ));
            }
        }
        if !worst_bones.is_empty() {
            println!(
                "  WORST {family}: {} bone(s) over 1e-3: {}",
                worst_bones.len(),
                worst_bones.join("; ")
            );
        }
        let bone_index: HashMap<String, usize> = skeleton
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (i, b.name.clone()))
            .map(|(i, n)| (n, i))
            .collect();
        let reference_locals: Vec<QsTransform> =
            skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&skeleton, &reference_locals);

        // (b) bind palette of the family's validated shapes.
        let prefix = format!("meshes\\actors\\{family}\\");
        let fam_leaf = family.rsplit('\\').next().unwrap_or(family.as_str()).to_string();
        let mut candidates: Vec<(usize, String)> = Vec::new();
        for (bi, list) in mesh_lists.iter().enumerate() {
            for p in list {
                let lp = norm(p);
                if lp.starts_with(&prefix) && lp.ends_with(".nif") {
                    candidates.push((bi, p.clone()));
                }
            }
        }
        candidates.sort_by_key(|(_, p)| {
            let lp = norm(p);
            let file = lp.rsplit('\\').next().unwrap_or("");
            let score = if file.contains("body") {
                0
            } else if file.contains(fam_leaf.as_str()) {
                1
            } else if lp.matches('\\').count() <= 5 {
                2
            } else {
                3
            };
            (score, p.len())
        });
        let (mut pal_sdev, mut pal_omax, mut shapes_done) = (0.0f32, 0.0f32, 0usize);
        for (bi, cand) in candidates.iter().take(10) {
            let Ok(nif_bytes) = mesh_bsas[*bi].extract(cand) else {
                continue;
            };
            let Ok(nif) = NifFile::from_bytes(&nif_bytes) else {
                continue;
            };
            let meshes = nif.meshes();
            let retained: HashMap<String, RetainedSkin> =
                nif.retained_skin().into_iter().collect();
            let skinned: Vec<_> = meshes.iter().filter(|m| m.skinned).collect();
            if skinned.is_empty() {
                continue;
            }
            let (mut pal_bones, mut pal_matched) = (0usize, 0usize);
            for m in &skinned {
                if let Some(skin) = retained.get(m.name.as_str()) {
                    for n in &skin.bone_names {
                        pal_bones += 1;
                        if bone_index.contains_key(n) {
                            pal_matched += 1;
                        }
                    }
                }
            }
            if pal_bones == 0 || pal_matched * 2 < pal_bones {
                continue;
            }
            let bind_worlds = nif.bone_world_transforms();
            let mut any = false;
            for m in &skinned {
                let Some(skin) = retained.get(m.name.as_str()) else {
                    continue;
                };
                let Some(alignment) = bind_alignment(skin, &bind_worlds, &ref_worlds, &bone_index)
                else {
                    continue;
                };
                let aligned_worlds: Vec<NifTransform> = skin
                    .bone_names
                    .iter()
                    .enumerate()
                    .map(|(bi2, name)| {
                        alignment[bi2].compose(&ref_worlds[bone_index[name.as_str()]])
                    })
                    .collect();
                let mats = skin.bone_matrices(&aligned_worlds);
                let (sd, om) = palette_metrics(&mats);
                pal_sdev = pal_sdev.max(sd);
                pal_omax = pal_omax.max(om);
                shapes_done += 1;
                any = true;
            }
            if any {
                break;
            }
        }
        g_hkx_sdev = g_hkx_sdev.max(hkx_sdev);
        g_hkx_nonuni = g_hkx_nonuni.max(hkx_nonuni);
        g_pal_sdev = g_pal_sdev.max(pal_sdev);
        g_pal_omax = g_pal_omax.max(pal_omax);
        if shapes_done > 0 {
            measured += 1;
        }
        let flag = hkx_sdev > 1e-3 || hkx_nonuni > 1e-3 || pal_sdev > 1e-3 || pal_omax > 1e-3;
        if flag {
            flagged.push(family.clone());
        }
        println!(
            "FAMILY {family}: bones {} | hkx ref scale max|s-1| {hkx_sdev:.2e} nonuni {hkx_nonuni:.2e} \
             | bind palette ({} shapes) max|s-1| {pal_sdev:.2e} ortho defect {pal_omax:.2e}{}",
            skeleton.bones.len(),
            shapes_done,
            if flag { "  <-- FLAGGED" } else { "" }
        );
    }
    println!(
        "== census summary: {measured}/{} families with a validated bind palette; \
         global worst hkx |s-1| {g_hkx_sdev:.2e}, nonuni {g_hkx_nonuni:.2e}; \
         palette |s-1| {g_pal_sdev:.2e}, ortho defect {g_pal_omax:.2e}; flagged: {:?} ==",
        families.len(),
        flagged
    );
}
