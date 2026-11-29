//! Decoded-block cache tests (Phase 3 landing, 2026-11-29):
//! the cache must change NO output — sampled poses through a
//! [`BlockCache`] are bitwise identical to the uncached
//! sampler's, cold and warm, on graduated clips — and a block
//! that fails to decode is cached as a failure: it is never
//! re-walked, even if the bytes under it later change.

mod common;

use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::sampler::{sample_bones, sample_bones_cached, BlockCache, SampledPose};
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::spline::SplineCompressedAnimation;
use dovah_hkx::types::QsTransform;
use dovah_hkx::AnimationBinding;

fn load(member: &str) -> (Skeleton, SplineCompressedAnimation, AnimationBinding) {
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
    (skeleton, clip, binding)
}

/// The full bit pattern of one transform — the identity claim
/// is bitwise, not approximate.
fn bits(t: &QsTransform) -> [u32; 12] {
    let mut out = [0u32; 12];
    for (i, v) in t
        .translation
        .iter()
        .chain(t.rotation.iter())
        .chain(t.scale.iter())
        .enumerate()
    {
        out[i] = v.to_bits();
    }
    out
}

fn assert_pose_bitwise_eq(a: &SampledPose, b: &SampledPose, ctx: &str) {
    assert_eq!(
        a.dynamic_tracks_evaluated, b.dynamic_tracks_evaluated,
        "{ctx}: evaluated flag"
    );
    assert_eq!(a.dynamic_tracks, b.dynamic_tracks, "{ctx}: dynamic flags");
    assert_eq!(a.transforms.len(), b.transforms.len(), "{ctx}: track count");
    for (i, (x, y)) in a.transforms.iter().zip(b.transforms.iter()).enumerate() {
        assert_eq!(bits(x), bits(y), "{ctx}: transform {i} bits");
    }
    assert_eq!(a.floats.len(), b.floats.len(), "{ctx}: float count");
    for (i, (x, y)) in a.floats.iter().zip(b.floats.iter()).enumerate() {
        assert_eq!(x.to_bits(), y.to_bits(), "{ctx}: float {i} bits");
    }
}

#[test]
fn cached_sampling_is_bitwise_identical() {
    for member in [common::MT_IDLE, common::MT_WALK] {
        let (skeleton, clip, binding) = load(member);
        let mut cache = BlockCache::new();
        // Whole frames across every block and across idle's
        // block seam (frames 255/256), plus fractional times.
        let mut times: Vec<f32> = [0, 1, 17, 100, 254, 255, 256, 257]
            .iter()
            .filter(|&&f| f < clip.num_frames)
            .map(|&f| f as f32 * clip.frame_duration)
            .collect();
        times.push((clip.num_frames - 1) as f32 * clip.frame_duration);
        times.extend([0.013, 1.234, 4.5667, clip.duration - 0.001]);
        for t in times {
            let reference = sample_bones(&clip, &binding, &skeleton, t);
            assert!(
                reference.dynamic_tracks_evaluated,
                "{member} at {t}: graduated clip must evaluate"
            );
            let cold = sample_bones_cached(&clip, &binding, &skeleton, t, &mut cache);
            assert_pose_bitwise_eq(&reference, &cold, &format!("{member} cold t={t}"));
            let warm = sample_bones_cached(&clip, &binding, &skeleton, t, &mut cache);
            assert_pose_bitwise_eq(&reference, &warm, &format!("{member} warm t={t}"));
        }
    }
}

#[test]
fn failed_decode_is_cached_as_failed() {
    let (skeleton, mut clip, binding) = load(common::MT_IDLE);
    let good_offset = clip.float_block_offsets[0];
    // Point block 0's float section at offset 4: the walk's
    // header-length guard rejects the block outright, so every
    // decode of it fails and sampling falls back to the
    // reference pose. (Same-length, in-place corruption — the
    // fallback's direct float read stays in bounds.)
    clip.float_block_offsets[0] = 4;
    let mut cache = BlockCache::new();
    let t = 0.5;
    let first = sample_bones_cached(&clip, &binding, &skeleton, t, &mut cache);
    assert!(
        !first.dynamic_tracks_evaluated,
        "an unsegmentable block must fall back"
    );
    // Repair the offset in place. The uncached sampler now
    // evaluates the real curves...
    clip.float_block_offsets[0] = good_offset;
    let uncached = sample_bones(&clip, &binding, &skeleton, t);
    assert!(uncached.dynamic_tracks_evaluated, "repaired block evaluates");
    // ...but the cached sampler must NOT re-walk the block: the
    // failure was cached as a failure, and the fallback pose is
    // served again — same reference-pose transforms, bitwise.
    // (The fallback's float values are compared nowhere here:
    // they are read directly from the block's float section on
    // every fallback call, cached or not, so they follow the
    // repaired offset table. What the cache freezes is the
    // DECODE — and with it, the evaluated/reference decision.)
    let second = sample_bones_cached(&clip, &binding, &skeleton, t, &mut cache);
    assert!(
        !second.dynamic_tracks_evaluated,
        "a cached failure is never retried into a decode"
    );
    assert_eq!(first.dynamic_tracks, second.dynamic_tracks);
    assert_eq!(first.transforms.len(), second.transforms.len());
    for (i, (x, y)) in first
        .transforms
        .iter()
        .zip(second.transforms.iter())
        .enumerate()
    {
        assert_eq!(bits(x), bits(y), "cached failure: transform {i} bits");
    }
}
