//! Container-level tests on the real files: header, classnames,
//! root variants, the animation-container walk, and the binding.

mod common;

use dovah_hkx::binding::AnimationBinding;
use dovah_hkx::container::{find_objects, AnimationContainer};
use dovah_hkx::packfile::Packfile;
use dovah_hkx::spline::SplineCompressedAnimation;

#[test]
fn skeleton_file_container() {
    let pf = Packfile::from_bytes(common::extract(
        "Skyrim_-_Animations.bsa",
        common::SKELETON_HKX,
    ))
    .unwrap();
    assert_eq!(pf.contents_version(), "hk_2010.2.0-r1");
    let names: Vec<&str> = pf.classnames().iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"hkaSkeleton"), "classnames: {names:?}");
    assert!(names.contains(&"hkRootLevelContainer"));
    let variants = dovah_hkx::container::read_root_variants(&pf).unwrap();
    assert_eq!(variants.len(), 6);
    let (_, container) = AnimationContainer::find(&pf).unwrap().unwrap();
    assert_eq!(container.skeletons.len(), 2, "main + secondary skeleton");
    assert_eq!(find_objects(&pf, "hkaSkeleton").len(), 2);
}

#[test]
fn mt_idle_container_walk_and_binding() {
    let pf = Packfile::from_bytes(common::extract(
        "Skyrim_-_Animations.bsa",
        common::MT_IDLE,
    ))
    .unwrap();
    assert_eq!(pf.contents_version(), "hk_2010.2.0-r1");
    let variants = dovah_hkx::container::read_root_variants(&pf).unwrap();
    assert_eq!(variants.len(), 2);
    let (_, container) = AnimationContainer::find(&pf).unwrap().unwrap();
    assert_eq!(container.animations.len(), 1);
    assert_eq!(container.bindings.len(), 1);
    assert!(container.skeletons.is_empty(), "clips carry no skeleton");

    let clip = SplineCompressedAnimation::read(&pf, container.animations[0]).unwrap();
    assert_eq!(clip.anim_type, 5);
    assert_eq!(clip.num_transform_tracks, 99);
    assert_eq!(clip.num_float_tracks, 4);

    let binding = AnimationBinding::read(&pf, container.bindings[0]).unwrap();
    assert_eq!(binding.original_skeleton_name.as_deref(), Some("NPC Root [Root]"));
    assert_eq!(binding.animation, Some(container.animations[0]));
    // Empty transformTrackToBoneIndices = identity track->bone map
    // (unbounded at this level; the skeleton's bone count bounds it
    // at sample time).
    for track in 0..99 {
        assert_eq!(binding.bone_for_track(track), Some(track));
    }
    assert_eq!(binding.float_track_to_float_slot_indices, vec![4, 5, 6, 7]);
}
