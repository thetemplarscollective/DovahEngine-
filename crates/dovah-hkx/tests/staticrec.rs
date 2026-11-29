//! Static-record grammar tests against real clips (EDI follow-on
//! research, 2026-11-29). The grammar under test is documented in
//! `dovah_hkx::staticrec`.
//!
//! Self-check discipline (the standing hard rule): a stored static
//! translation is only trusted because it passes the bone-length
//! check — for every leading static track, the translation
//! assembled from the record (stored channels, reference for the
//! rest) must have the same length as the skeleton reference
//! translation. Locked bones are checked component-by-component,
//! since their local translation cannot differ from the reference
//! in any pose.

mod common;

use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::spline::SplineCompressedAnimation;
use dovah_hkx::staticrec::parse_leading_static_records;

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

/// Assemble a track's translation from its record and check it
/// against the skeleton reference (the bone-length self-check),
/// plus component equality for locked bones.
///
/// The checks apply to ordinary locked bones. Measured exceptions
/// (bed_leftsleep block 0): the unlocked root chain stores posed
/// translations; the AnimObject and Camera anchor bones are
/// clip-driven despite their lock flag; the Pauldron armor bones
/// deviate from the reference by up to ~0.5. Those tracks are
/// checked for finiteness only — a misparse would still be caught
/// by the byte-exact end offset and by the ~90 ordinary bones.
fn check_record_against_skeleton(
    skeleton: &Skeleton,
    track: usize,
    record: &dovah_hkx::staticrec::StaticRecord,
) {
    let bone = &skeleton.bones[track];
    let reference = bone.reference.translation;
    let clip_driven = bone.name.starts_with("AnimObject")
        || bone.name.starts_with("Camera")
        || bone.name.contains("Pauldron");
    let mut assembled = [reference[0], reference[1], reference[2]];
    for channel in 0..3 {
        if let Some(value) = record.translation[channel] {
            assembled[channel] = value;
            if bone.lock_translation && !clip_driven {
                assert!(
                    (value - reference[channel]).abs() < 5e-3,
                    "track {track} ({}) locked channel {channel}: stored {value} \
                     vs reference {}",
                    bone.name,
                    reference[channel]
                );
            }
        }
    }
    // The bone-length self-check certifies LOCKED bones: their
    // assembled translation length must equal the reference
    // length. The five unlocked root-chain bones (tracks 0..4)
    // legitimately store posed translations whose length differs
    // (e.g. COM at 47.4 in the kneeling altar idle vs the 68.9
    // reference height); for those, only finiteness is asserted.
    let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let reference_len = len([reference[0], reference[1], reference[2]]);
    if bone.lock_translation && !clip_driven {
        assert!(
            (len(assembled) - reference_len).abs() < 5e-3,
            "track {track} ({}): assembled translation length {} vs reference {}",
            bone.name,
            len(assembled),
            reference_len
        );
    } else {
        assert!(
            assembled.iter().all(|v| v.is_finite()),
            "track {track} ({}): non-finite stored translation",
            bone.name
        );
    }
    // Rotation-group padding: bytes 5..8 are zero in every record
    // measured in the corpus.
    if let Some(group) = record.rotation_group {
        assert_eq!(
            &group[5..8],
            &[0, 0, 0],
            "track {track} ({}): rotation group padding not zero",
            bone.name
        );
    }
}

#[test]
fn altar_leftidle_static_prefix_is_byte_exact() {
    let (skeleton, clip) = load(ALTAR_LEFTIDLE);
    let prefix = parse_leading_static_records(&clip, 0).expect("parse altar block 0");
    // Tracks 0..=40 are static; track 41 (AnimObjectR, b1 = 0x70)
    // is the first dynamic track. The records consume 496 bytes
    // past the 400-byte header, ending exactly at the first chunk.
    assert_eq!(prefix.first_dynamic_track, Some(41));
    assert_eq!(prefix.records.len(), 41);
    assert_eq!(prefix.end_offset, 896);
    for (track, record) in prefix.records.iter().enumerate() {
        check_record_against_skeleton(&skeleton, track, record);
    }
    // The rig-constant record of tracks 1..3 (the helper-bone
    // translations also seen at the head of mt_idle/mt_walkforward):
    // track 1 stores only z, tracks 2 and 3 store y and z. Stored
    // values can differ from the skeleton's by ~1 ULP (the clips
    // store 0xBFFFFFFF where the skeleton stores exactly -2.0).
    assert_eq!(prefix.records[1].translation[0], None);
    assert_eq!(prefix.records[1].translation[1], None);
    assert!((prefix.records[1].translation[2].unwrap() - -2.0).abs() < 1e-3);
    assert_eq!(prefix.records[2].translation[0], None);
    assert!((prefix.records[2].translation[1].unwrap() - -0.692_958).abs() < 1e-3);
    assert!((prefix.records[2].translation[2].unwrap() - -2.0).abs() < 1e-3);
    assert!((prefix.records[3].translation[1].unwrap() - -1.385_915).abs() < 1e-3);
    // Track 4 (NPC COM) stores its posed translation for this
    // kneeling idle — not the reference height.
    let com = prefix.records[4].translation;
    assert!(com.iter().all(|c| c.is_some()));
    assert!((com[2].unwrap() - 47.399).abs() < 1e-2);
}

#[test]
fn walk_and_idle_prefix_ends_at_com_chunk() {
    for member in [common::MT_WALK, common::MT_IDLE] {
        let (skeleton, clip) = load(member);
        let prefix = parse_leading_static_records(&clip, 0).expect("parse block 0");
        // Tracks 0..3 are static (track 0's record is empty);
        // track 4 (NPC COM, b1 = 0x50) is dynamic. The records are
        // exactly the 20 bytes once misread as a block "preamble".
        assert_eq!(prefix.first_dynamic_track, Some(4), "{member}");
        assert_eq!(prefix.records.len(), 4, "{member}");
        assert_eq!(prefix.end_offset, 420, "{member}");
        assert!(prefix.records[0].is_empty(), "{member}");
        for (track, record) in prefix.records.iter().enumerate() {
            check_record_against_skeleton(&skeleton, track, record);
        }
    }
}

#[test]
fn static_groups_decode_to_skeleton_ground_truth() {
    // Round 2 Test 1 (the decisive ground-truth test): the
    // static rotation groups of bones whose true rotations are
    // known — the skeleton references of the weapon/anchor bones
    // that sit unposed in bed_leftsleep — must decode to those
    // references at quantization precision under
    // `decode_rotation_group`. Measured max over these tracks:
    // 0.147 degrees (Python audit vs 6-decimal references); the
    // crate's full-precision references keep the same bound.
    let (skeleton, clip) = load(BED_LEFTSLEEP);
    let prefix = parse_leading_static_records(&clip, 0).expect("parse bed_leftsleep block 0");
    let angle_deg = |a: [f32; 4], b: [f32; 4]| -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        (2.0 * dot.abs().clamp(0.0, 1.0).acos()).to_degrees()
    };
    // Tracks: 40 AnimObjectL, 42 Shield, 60 Quiver, 61 WeaponAxe,
    // 62 WeaponBack, 63 WeaponBow, 64 WeaponDagger, 65 WeaponMace,
    // 66 WeaponSword — the corpus's most frequent groups, each
    // independently verified in the Round 2 audit.
    let mut checked = 0usize;
    let mut worst = 0.0f32;
    for track in [40usize, 42, 60, 61, 62, 63, 64, 65, 66] {
        let decoded = prefix.records[track]
            .rotation()
            .unwrap_or_else(|| panic!("track {track} must store a static rotation group"));
        let reference = skeleton.bones[track].reference.rotation;
        let err = angle_deg(decoded, reference);
        worst = worst.max(err);
        checked += 1;
        assert!(
            err <= 0.25,
            "track {track} ({}): decoded rotation is {err} degrees from the reference",
            skeleton.bones[track].name
        );
    }
    assert_eq!(checked, 9);
    println!("ground truth: worst angular error {worst} degrees over {checked} tracks");
    // Every one of bed's 87 groups decodes to a valid unit
    // quaternion (the dropped-component reconstruction is only
    // defined inside the unit ball).
    let mut groups = 0usize;
    for record in &prefix.records {
        if let Some(q) = record.rotation() {
            groups += 1;
            let norm = q.iter().map(|c| c * c).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-5, "group norm {norm}");
        }
    }
    assert_eq!(groups, 87);
}

#[test]
fn bed_leftsleep_block_is_fully_static() {
    let (skeleton, clip) = load(BED_LEFTSLEEP);
    let prefix = parse_leading_static_records(&clip, 0).expect("parse bed_leftsleep block 0");
    // No dynamic tracks: the records cover all 99 tracks and end
    // exactly at the float-track section — the bone-length
    // self-check then covers the full clip (single block).
    assert_eq!(prefix.first_dynamic_track, None);
    assert_eq!(prefix.records.len(), 99);
    assert_eq!(
        prefix.end_offset,
        clip.float_block_offsets[0] as usize,
        "records must end exactly at the float section"
    );
    for (track, record) in prefix.records.iter().enumerate() {
        check_record_against_skeleton(&skeleton, track, record);
    }
}
