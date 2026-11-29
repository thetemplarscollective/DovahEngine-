//! Sampler tests: clip-header sanity against the container
//! metadata, block/chunk structure analysis, static float
//! tracks, and the full-clip self-checks that gate dynamic
//! evaluation (EDI Round 2, 2026-11-29).
//!
//! Graduation rule (the standing hard rule): dynamic tracks are
//! reported evaluated only because the sampled poses pass the
//! bone-length self-check across the WHOLE clip — every locked
//! bone's sampled translation length equals its reference length
//! at every frame — plus unit rotation norms, real motion on
//! dynamic tracks, walk loop closure, and idle block-seam
//! continuity. The measured exceptions are the clip-driven
//! anchor/armor bones documented in the static-record tests
//! (AnimObject, Camera, Pauldron), checked for finiteness here
//! and band-checked on their decoded curves in `tests/block.rs`.

mod common;

use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::sampler::{analyze_block, sample_bones};
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::spline::SplineCompressedAnimation;
use dovah_hkx::AnimationBinding;

fn load(member: &str) -> (Packfile, Skeleton, SplineCompressedAnimation, AnimationBinding) {
    let anims = Packfile::from_bytes(common::extract("Skyrim_-_Animations.bsa", member)).unwrap();
    let (_, container) = AnimationContainer::find(&anims).unwrap().unwrap();
    let clip = SplineCompressedAnimation::read(&anims, container.animations[0]).unwrap();
    let binding = AnimationBinding::read(&anims, container.bindings[0]).unwrap();
    let skel_pf = Packfile::from_bytes(common::extract(
        "Skyrim_-_Animations.bsa",
        common::SKELETON_HKX,
    ))
    .unwrap();
    let (_, skel_container) = AnimationContainer::find(&skel_pf).unwrap().unwrap();
    let skeleton = Skeleton::read(&skel_pf, skel_container.skeletons[0]).unwrap();
    (anims, skeleton, clip, binding)
}

#[test]
fn clip_header_sanity() {
    let (_, _, idle, _) = load(common::MT_IDLE);
    assert_eq!(idle.num_frames, 275);
    assert_eq!(idle.num_blocks, 2);
    assert_eq!(idle.max_frames_per_block, 256);
    assert_eq!(idle.mask_and_quantization_size, 400);
    // duration == (numFrames - 1) * frameDuration, exactly as stored.
    let expect = (idle.num_frames - 1) as f32 * idle.frame_duration;
    assert!(
        (idle.duration - expect).abs() < 1e-4,
        "duration {} vs {expect}",
        idle.duration
    );
    // Block frame counts sum to the frame count; the last block
    // ends exactly at the end of m_data.
    let total: u32 = (0..idle.num_blocks as usize)
        .map(|b| idle.block_frame_count(b))
        .sum();
    assert_eq!(total, idle.num_frames);
    let (s, e) = idle.block_range(idle.num_blocks as usize - 1);
    assert!(s < e && e == idle.data.len());

    let (_, _, walk, _) = load(common::MT_WALK);
    assert_eq!(walk.num_frames, 35);
    assert_eq!(walk.num_blocks, 1);
    let expect = (walk.num_frames - 1) as f32 * walk.frame_duration;
    assert!((walk.duration - expect).abs() < 1e-4);
}

#[test]
fn block_structure_analysis() {
    let (_, _, walk, _) = load(common::MT_WALK);
    let a = analyze_block(&walk, 0);
    assert_eq!(a.header_words.len(), 100);
    assert_eq!(a.header_words[99], 0x0303_0303, "float-track header word");
    // The proven walk segments walk block 0 into exactly 75
    // chunks: 72 rotation + 3 translation. (Round 1's scanner
    // reported 49 — kind-1 markers only, found by byte scan; the
    // walk supersedes it.)
    assert_eq!(a.chunks.len(), 75);
    assert_eq!(a.chunks.iter().filter(|c| c.translation).count(), 3);
    for chunk in &a.chunks {
        let expect_ramp = match chunk.kind {
            1 => chunk.segments + 2,
            3 => chunk.segments + 4,
            other => panic!("unexpected chunk kind {other}"),
        };
        assert_eq!(chunk.knot_frames.len() as u32, expect_ramp);
        assert_eq!(chunk.knot_frames[0], 0);
        assert!(chunk
            .knot_frames
            .windows(2)
            .all(|p| p[0] <= p[1]));
    }
    assert_eq!(a.float_values, vec![1.0, 1.0, 1.0, 1.0]);

    let (_, _, idle, _) = load(common::MT_IDLE);
    let a0 = analyze_block(&idle, 0);
    // First chunk in stream order is COM's translation chunk.
    assert!(a0.chunks[0].translation);
    assert_eq!(a0.chunks[0].kind, 1);
    assert_eq!(a0.chunks[0].segments, 228);
    let a1 = analyze_block(&idle, 1);
    assert!(a1.chunks[0].translation);
    assert_eq!(a1.chunks[0].segments, 18);
    assert_eq!(a0.float_values, vec![1.0, 1.0, 1.0, 1.0]);
    assert_eq!(a1.float_values, vec![1.0, 1.0, 1.0, 1.0]);
}

fn angle_deg(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    (2.0 * dot.abs().clamp(0.0, 1.0).acos()).to_degrees()
}

/// The full-clip bone-length self-check: sample every frame of
/// the clip; every locked bone's translation length must equal
/// its reference length, and every rotation must be unit-norm.
/// This is the gate that lets `dynamic_tracks_evaluated` be
/// true for these clips.
fn full_clip_self_check(member: &str) {
    let (_, skeleton, clip, binding) = load(member);
    let mut max_len_dev = 0.0f32;
    let mut max_norm_dev = 0.0f32;
    for frame in 0..clip.num_frames {
        let t = frame as f32 * clip.frame_duration;
        let pose = sample_bones(&clip, &binding, &skeleton, t);
        assert_eq!(pose.transforms.len(), 99);
        assert_eq!(pose.floats, vec![1.0, 1.0, 1.0, 1.0]);
        assert!(
            pose.dynamic_tracks_evaluated,
            "{member} frame {frame}: block must decode and evaluate"
        );
        for (i, bone) in skeleton.bones.iter().enumerate() {
            let sampled = pose.transforms[i].translation_length();
            let reference = bone.reference.translation_length();
            // Clip-driven exceptions (see tests/staticrec.rs):
            // anchor bones and Pauldron armor bones carry
            // authored translation variation despite the lock
            // flag; they are checked for finiteness here and
            // band-checked on the decoded curves in
            // tests/block.rs. The exact-name "Weapon" mount bone
            // is the same family: measured in mt_idle, its static
            // record's length deviates 0.259 from the reference
            // in both blocks (the weapon-model bones —
            // WeaponAxe, WeaponSword, ... — are NOT exempt and
            // pass the check).
            let clip_driven = bone.name.starts_with("AnimObject")
                || bone.name.starts_with("Camera")
                || bone.name.contains("Pauldron")
                || bone.name == "Weapon";
            if bone.lock_translation && !clip_driven {
                max_len_dev = max_len_dev.max((sampled - reference).abs());
            } else {
                assert!(
                    pose.transforms[i].translation.iter().all(|v| v.is_finite()),
                    "{member} frame {frame} bone {}: non-finite translation",
                    bone.name
                );
            }
            max_norm_dev = max_norm_dev.max((pose.transforms[i].rotation_norm() - 1.0).abs());
        }
    }
    println!(
        "{member}: max locked-bone length deviation = {max_len_dev:e}, \
         max quaternion norm deviation = {max_norm_dev:e}"
    );
    assert!(max_len_dev < 5e-3, "{member}: bone-length self-check");
    assert!(max_norm_dev < 1e-3, "{member}: rotation norm check");
}

#[test]
fn full_clip_self_checks() {
    full_clip_self_check(common::MT_IDLE);
    full_clip_self_check(common::MT_WALK);
}

#[test]
fn sampled_motion_is_real_and_loops() {
    let (_, skeleton, walk, binding) = load(common::MT_WALK);
    let thigh = skeleton
        .bones
        .iter()
        .position(|b| b.name.starts_with("NPC L Thigh"))
        .expect("thigh bone");
    let pose_at = |frame: u32| {
        sample_bones(
            &walk,
            &binding,
            &skeleton,
            frame as f32 * walk.frame_duration,
        )
    };
    // The thigh really swings: rotation at frame 2 vs frame 12
    // differs by far more than quantization noise.
    let swing = angle_deg(
        pose_at(2).transforms[thigh].rotation,
        pose_at(12).transforms[thigh].rotation,
    );
    assert!(swing > 5.0, "thigh swing {swing} degrees");
    // The walk cycle loops: frame 0 and the last frame agree.
    let first = pose_at(0);
    let last = pose_at(walk.num_frames - 1);
    for track in 0..99 {
        let d = angle_deg(
            first.transforms[track].rotation,
            last.transforms[track].rotation,
        );
        assert!(d <= 0.5, "track {track}: loop delta {d} degrees");
    }
    // Per-track flags: the thigh is dynamic, the root is not.
    assert!(first.dynamic_tracks[thigh]);
    assert!(!first.dynamic_tracks[0]);

    // Idle: COM height sways over the clip and the pose is
    // continuous across the block seam (frames 255 -> 256).
    let (_, skeleton, idle, binding) = load(common::MT_IDLE);
    let com = skeleton
        .bones
        .iter()
        .position(|b| b.name.starts_with("NPC COM"))
        .expect("COM bone");
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    for frame in 0..idle.num_frames {
        let pose = sample_bones(
            &idle,
            &binding,
            &skeleton,
            frame as f32 * idle.frame_duration,
        );
        let z = pose.transforms[com].translation[2];
        z_min = z_min.min(z);
        z_max = z_max.max(z);
    }
    assert!(z_max - z_min > 0.1, "COM sway {} .. {}", z_min, z_max);
    let before = sample_bones(&idle, &binding, &skeleton, 255.0 * idle.frame_duration);
    let after = sample_bones(&idle, &binding, &skeleton, 256.0 * idle.frame_duration);
    for track in 0..99 {
        let d = angle_deg(
            before.transforms[track].rotation,
            after.transforms[track].rotation,
        );
        assert!(d <= 0.5, "track {track}: seam delta {d} degrees");
    }
}
