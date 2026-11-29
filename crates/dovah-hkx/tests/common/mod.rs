//! Shared helpers for the real-file tests: extract members from
//! the project's test-data BSAs (same convention as dovah-app's
//! tests: `test-data/` next to the workspace root).
#![allow(dead_code)]

use std::path::PathBuf;

pub fn test_data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data")
}

pub fn extract(bsa_name: &str, member: &str) -> Vec<u8> {
    let mut bsa =
        dovah_bsa::BsaArchive::open(test_data().join(bsa_name)).expect("open test-data bsa");
    bsa.extract(member).expect("extract member")
}

pub const SKELETON_HKX: &str = "meshes/actors/character/character assets/skeleton.hkx";
pub const SKELETON_NIF: &str = "meshes/actors/character/character assets/skeleton.nif";
pub const MT_IDLE: &str = "meshes/actors/character/animations/male/mt_idle.hkx";
pub const MT_WALK: &str = "meshes/actors/character/animations/male/mt_walkforward.hkx";
