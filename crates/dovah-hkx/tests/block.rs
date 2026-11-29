//! Full block decode tests (EDI Round 2, 2026-11-29). The
//! grammar under test is documented in `dovah_hkx::block`.
//!
//! Graduation discipline: a block's decode is trusted only
//! because the walk segments byte-exactly to the float section
//! and the decoded data passes independent checks — static
//! rotation groups against skeleton ground truth, translation
//! curves against the bone-length invariant, and block-boundary
//! chaining against the two-block idle clip.

mod common;

use dovah_hkx::block::{decode_block, eval_rotation, RotationCurve, TranslationCurve};
use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::spline::SplineCompressedAnimation;

fn load(member: &str) -> (Skeleton, SplineCompressedAnimation) {
    let anims = Packfile::from_bytes(common::extract("Skyrim_-_Animations.bsa", member)).unwrap();
    let (_, container) = AnimationContainer::find(&anims).unwrap().unwrap();
    let clip = SplineCompressedAnimation::read(&anims, container.animations[0]).unwrap();
    let skel_pf = Packfile::from_bytes(common::extract(
        "Skyrim_-_Animations.bsa",
        common::SKELETON_HKX,
    ))
    .unwrap();
    let (_, skel_container) = AnimationContainer::find(&skel_pf).unwrap().unwrap();
    let skeleton = Skeleton::read(&skel_pf, skel_container.skeletons[0]).unwrap();
    (skeleton, clip)
}

const ALTAR_LEFTIDLE: &str = "meshes/actors/character/animations/altar_leftidle.hkx";
const BED_LEFTSLEEP: &str = "meshes/actors/character/animations/bed_leftsleep.hkx";

fn angle_deg(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    (2.0 * dot.abs().clamp(0.0, 1.0).acos()).to_degrees()
}

fn len3(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

#[test]
fn measured_blocks_segment_exactly() {
    let (skeleton, walk) = load(common::MT_WALK);
    let data = decode_block(&walk, &skeleton, 0).expect("walk block 0 must segment exactly");
    assert_eq!(data.tracks.len(), 99);
    // 72 rotation chunks + 3 translation chunks (COM + both
    // Pauldrons), in stream order. (The Round 1 scanner reported
    // 49 "chunks" — it counted only kind-1 markers visible to a
    // byte scan, including none of the kind-3 chunks and none of
    // the translation chunks; the walk supersedes it.)
    assert_eq!(data.chunks.len(), 75);
    assert_eq!(data.chunks.iter().filter(|c| c.translation).count(), 3);
    assert_eq!(data.chunks.iter().filter(|c| !c.translation).count(), 72);
    assert_eq!(data.float_values, vec![1.0, 1.0, 1.0, 1.0]);

    let (skeleton, idle) = load(common::MT_IDLE);
    for block in 0..2 {
        let data = decode_block(&idle, &skeleton, block)
            .unwrap_or_else(|| panic!("idle block {block} must segment exactly"));
        assert_eq!(data.tracks.len(), 99);
        assert_eq!(data.float_values, vec![1.0, 1.0, 1.0, 1.0]);
    }

    let (skeleton, altar) = load(ALTAR_LEFTIDLE);
    let data = decode_block(&altar, &skeleton, 0).expect("altar block 0 must segment exactly");
    // Track 41's translation chunk + track 43's rotation chunk.
    assert_eq!(data.chunks.len(), 2);
    assert!(data.chunks[0].translation);
    assert!(!data.chunks[1].translation);

    let (skeleton, bed) = load(BED_LEFTSLEEP);
    let data = decode_block(&bed, &skeleton, 0).expect("bed block 0 must segment exactly");
    assert!(data.chunks.is_empty(), "bed_leftsleep is fully static");
    assert!(data
        .tracks
        .iter()
        .all(|t| !t.dynamic_translation && !t.dynamic_rotation));
}

#[test]
fn walk_rotation_control_points_are_all_valid() {
    let (skeleton, walk) = load(common::MT_WALK);
    let data = decode_block(&walk, &skeleton, 0).unwrap();
    let mut points = 0usize;
    for track in &data.tracks {
        let values: &[ [f32; 4] ] = match &track.rotation {
            RotationCurve::Keys { values, .. } => values,
            RotationCurve::Spline { points, .. } => points,
            RotationCurve::Static(_) => continue,
        };
        points += values.len();
        for q in values {
            let norm = q.iter().map(|c| c * c).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-5, "control point norm {norm}");
        }
    }
    // Measured in the Round 2 audit: 1,976 control points,
    // 0 invalid, worst consecutive step 19.68 degrees, and
    // per-chunk first/last loop closure max 0.05 degrees.
    assert_eq!(points, 1976);
    for track in &data.tracks {
        let (first, last) = match &track.rotation {
            RotationCurve::Keys { values, .. } => (*values.first().unwrap(), *values.last().unwrap()),
            RotationCurve::Spline { points, .. } => (*points.first().unwrap(), *points.last().unwrap()),
            RotationCurve::Static(_) => continue,
        };
        assert!(
            angle_deg(first, last) <= 0.1,
            "walk cycle chunk must loop-close"
        );
    }
}

#[test]
fn walk_translation_curves_pass_the_bone_length_check() {
    let (skeleton, walk) = load(common::MT_WALK);
    let data = decode_block(&walk, &skeleton, 0).unwrap();
    // Pauldron tracks (44/45): every key's assembled translation
    // length stays within the measured band of the reference
    // length (authored micro-variation; a wrong dequantization
    // would scatter it). Measured max deviation: 0.287.
    for track_idx in [44usize, 45] {
        let reference_len = len3([
            skeleton.bones[track_idx].reference.translation[0],
            skeleton.bones[track_idx].reference.translation[1],
            skeleton.bones[track_idx].reference.translation[2],
        ]);
        match &data.tracks[track_idx].translation {
            TranslationCurve::Keys { values, .. } => {
                assert!(!values.is_empty());
                for v in values {
                    assert!(
                        (len3(*v) - reference_len).abs() <= 0.35,
                        "track {track_idx}: |T| {} vs reference {reference_len}",
                        len3(*v)
                    );
                }
            }
            other => panic!("track {track_idx}: expected translation keys, got {other:?}"),
        }
    }
    // COM (track 4): the z keys stay inside the chunk's stored
    // range [65.59, 69.58] and bracket the reference height.
    match &data.tracks[4].translation {
        TranslationCurve::Keys { values, .. } => {
            let zs: Vec<f32> = values.iter().map(|v| v[2]).collect();
            let (min, max) = (
                zs.iter().cloned().fold(f32::INFINITY, f32::min),
                zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
            );
            assert!(min >= 65.5 && max <= 69.7, "COM z range {min}..{max}");
            assert!(min < 68.911 && max > 68.911, "COM z must bracket the reference height");
        }
        other => panic!("COM: expected translation keys, got {other:?}"),
    }
}

#[test]
fn idle_blocks_chain_exactly_at_the_boundary() {
    let (skeleton, idle) = load(common::MT_IDLE);
    let b0 = decode_block(&idle, &skeleton, 0).unwrap();
    let b1 = decode_block(&idle, &skeleton, 1).unwrap();
    let last_frame_b0 = (idle.block_frame_count(0) - 1) as f32;
    let mut chained = 0usize;
    let mut worst = 0.0f32;
    for track in 0..99 {
        if b0.tracks[track].dynamic_rotation && b1.tracks[track].dynamic_rotation {
            let end = eval_rotation(&b0.tracks[track].rotation, last_frame_b0);
            let start = eval_rotation(&b1.tracks[track].rotation, 0.0);
            worst = worst.max(angle_deg(end, start));
            chained += 1;
        }
    }
    // Measured: 66 tracks dynamic in both blocks, max boundary
    // delta 0.000 degrees (the clamped spline ends are the true
    // boundary keys, stored in both blocks).
    assert_eq!(chained, 66);
    assert!(worst <= 0.1, "boundary delta {worst} degrees");
}
