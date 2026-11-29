//! Sampler tests: clip-header sanity against the container
//! metadata, block/chunk structure analysis, static float tracks,
//! and the static-path self-checks with measured deviations.
//!
//! The dynamic spline channels are NOT yet evaluated in this
//! build (see `dovah_hkx::sampler` module docs for the exact gap);
//! the self-check below therefore measures the static path: every
//! sampled non-root bone translation length equals the reference
//! length, and `dynamic_tracks_evaluated` must report `false` for
//! these clips so the result is never mistaken for evaluated
//! animation.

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
    // The identified chunk form tiles walk block 0: exactly 49
    // chunks, each with a valid clamped knot ramp.
    assert_eq!(a.chunks.len(), 49);
    for chunk in &a.chunks {
        assert_eq!(chunk.kind, 1);
        assert_eq!(chunk.knot_frames.len() as u32, chunk.segments + 2);
        assert_eq!(chunk.knot_frames[0], 0);
        let last = chunk.knot_frames.len() - 1;
        assert_eq!(chunk.knot_frames[last], chunk.knot_frames[last - 1]);
    }
    assert_eq!(a.float_values, vec![1.0, 1.0, 1.0, 1.0]);

    let (_, _, idle, _) = load(common::MT_IDLE);
    let a0 = analyze_block(&idle, 0);
    assert_eq!(a0.chunks[0].segments, 228);
    let a1 = analyze_block(&idle, 1);
    assert_eq!(a1.chunks[0].segments, 18);
    assert_eq!(a0.float_values, vec![1.0, 1.0, 1.0, 1.0]);
    assert_eq!(a1.float_values, vec![1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn static_sample_self_checks() {
    let (_, skeleton, idle, binding) = load(common::MT_IDLE);
    let mut max_len_dev = 0.0f32;
    let mut max_norm_dev = 0.0f32;
    for t in [0.0f32, 0.5, 1.7, 4.25, 8.9, idle.duration] {
        let pose = sample_bones(&idle, &binding, &skeleton, t);
        assert_eq!(pose.transforms.len(), 99);
        assert_eq!(pose.floats, vec![1.0, 1.0, 1.0, 1.0]);
        // The clip's blocks contain compressed channel chunks that
        // this build does not evaluate yet; the flag must say so.
        assert!(!pose.dynamic_tracks_evaluated);
        for (i, bone) in skeleton.bones.iter().enumerate() {
            let sampled = pose.transforms[i].translation_length();
            let reference = bone.reference.translation_length();
            if i != 0 {
                max_len_dev = max_len_dev.max((sampled - reference).abs());
            }
            max_norm_dev = max_norm_dev.max((pose.transforms[i].rotation_norm() - 1.0).abs());
        }
    }
    println!(
        "mt_idle static sample: max translation-length deviation = {max_len_dev:e}, \
         max quaternion norm deviation = {max_norm_dev:e}"
    );
    assert!(max_len_dev < 1e-6);
    assert!(max_norm_dev < 1e-3);
}
