//! Fire step 1 proof: the particle parse layer
//! (`NiParticleSystem` and its modifier/controller chains)
//! against the real Riverwood fire files.
//!
//! Every numeric expectation is the fire register's measured
//! ground truth (`docs/riverwood-fire-ultron-handoff-draft.md`,
//! appendix table), read back here from the PARSED structures —
//! plus the values the step-1 byte arbitration established
//! (emitter life spans, the AgeDeath spawn ref, the
//! SimpleColor grouping, the EmitterCtlr modifier-name slot).
//! The forge file is cross-check corpus only: it is not placed
//! in Riverwood, and its birth rates ride blend interpolators
//! this layer deliberately does not parse yet.

use std::path::PathBuf;

use dovah_nif::{Block, NifFile, ParticleModifier};

fn test_data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data")
}

fn extract_any(member: &str) -> Vec<u8> {
    for bsa in ["Skyrim_-_Meshes0.bsa", "Skyrim_-_Meshes1.bsa"] {
        let mut archive =
            dovah_bsa::BsaArchive::open(test_data().join(bsa)).expect("open test-data bsa");
        if let Ok(bytes) = archive.extract(member) {
            return bytes;
        }
    }
    panic!("member {member} not found in the Meshes BSAs");
}

fn load(member: &str) -> NifFile {
    NifFile::from_bytes(&extract_any(member)).expect("parse nif")
}

const FIREPLACE: &str = "meshes/clutter/woodfires/fireplacewood01burning.nif";
const CAMPFIRE: &str = "meshes/clutter/woodfires/campfire01landburning.nif";
const FXSMOKE: &str = "meshes/effects/ambient/fxsmokeriverwoodsmith01.nif";
const FORGE: &str = "meshes/clutter/blacksmith/blacksmithforge01/blacksmithforge01.nif";

/// Block type names of the particle family this layer parses.
/// None of them may sit in `Block::Unknown` in these files —
/// that is the register's P6-a acceptance shape.
const PARTICLE_TYPES: &[&str] = &[
    "NiParticleSystem",
    "NiPSysData",
    "NiPSysEmitterCtlr",
    "NiPSysUpdateCtlr",
    "NiPSysModifierActiveCtlr",
    "NiBoolInterpolator",
    "NiBoolTimelineInterpolator",
    "NiBoolData",
    "NiPSysCylinderEmitter",
    "NiPSysAgeDeathModifier",
    "NiPSysSpawnModifier",
    "BSPSysLODModifier",
    "BSPSysSimpleColorModifier",
    "NiPSysRotationModifier",
    "BSPSysScaleModifier",
    "NiPSysGravityModifier",
    "NiPSysDragModifier",
    "BSPSysSubTexModifier",
    "NiPSysPositionModifier",
    "NiPSysBoundUpdateModifier",
];

fn assert_no_particle_unknowns(nif: &NifFile, label: &str) {
    for block in &nif.blocks {
        if let Block::Unknown { type_name } = block {
            assert!(
                !PARTICLE_TYPES.contains(&type_name.as_str()),
                "{label}: particle block {type_name} degraded to Unknown"
            );
        }
    }
}

fn approx(actual: f32, expected: f32, eps: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= eps,
        "{what}: expected {expected} ± {eps}, got {actual}"
    );
}

#[test]
fn fireplace_systems_match_the_register() {
    let nif = load(FIREPLACE);
    assert_no_particle_unknowns(&nif, "fireplace");
    let systems = nif.particle_systems();
    assert_eq!(systems.len(), 2, "fireplace system count");

    // ---- FlamesSmall01 ----
    let flames = &systems[0];
    assert_eq!(flames.name, "FlamesSmall01");
    approx(flames.transform.scale, 1.2, 1e-6, "flames system scale");
    assert!(flames.world_space);
    approx(flames.birth_rate.unwrap(), 15.0, 1e-6, "flames birth rate");
    approx(flames.emitter_phase.unwrap(), 35.03, 0.01, "flames phase");
    approx(flames.cycle_stop.unwrap(), 3.3333, 0.001, "flames cycle stop");
    assert_eq!(flames.max_particles, 7);
    assert_eq!(flames.baked_particles, 8);
    assert_eq!(flames.pool_size(), 8, "pool = max(cap, baked)");
    let keys = flames.emitter_active_keys.as_ref().unwrap();
    assert_eq!(keys.len(), 2);
    approx(keys[0].time, 0.0, 1e-6, "active key 0 time");
    assert!(keys[0].value);
    approx(keys[1].time, 3.3333, 0.001, "active key 1 time");
    assert!(!keys[1].value);

    let emitter = flames.emitter().expect("flames emitter");
    approx(emitter.emitter.speed, 45.0, 1e-6, "flames speed");
    approx(emitter.emitter.speed_variation, 40.5, 1e-6, "flames speed var");
    approx(emitter.emitter.initial_radius, 16.0, 1e-6, "flames size");
    approx(emitter.emitter.radius_variation, 1.92, 0.001, "flames radius var");
    // The lifespan the register hunted for on AgeDeath lives
    // here, on the emitter.
    approx(emitter.emitter.life_span, 0.4, 1e-6, "flames life span");
    approx(
        emitter.emitter.life_span_variation,
        0.1333,
        0.001,
        "flames life var",
    );
    approx(emitter.radius, 20.0, 1e-6, "flames emitter radius");
    approx(emitter.height, 0.07, 0.001, "flames emitter height");

    let gravities = flames.gravity_modifiers();
    assert_eq!(gravities.len(), 1);
    approx(gravities[0].strength, 112.5, 1e-6, "flames gravity");
    assert_eq!(gravities[0].gravity_axis, [0.0, 0.0, 1.0]);

    let scales = flames.scale_keys().unwrap();
    assert_eq!(scales.len(), 24);
    approx(scales[0], 1.0, 1e-6, "flames scale first");
    approx(scales[23], 0.5, 1e-6, "flames scale last");

    let shader = flames.shader.as_ref().expect("flames shader");
    assert!(
        shader.source_texture.ends_with("FXFireAtlas02.dds"),
        "flames texture: {}",
        shader.source_texture
    );
    assert!(
        shader
            .gradient_texture
            .as_deref()
            .is_some_and(|g| g.ends_with("GradFireExplosion.dds")),
        "flames gradient"
    );
    approx(shader.emissive[0], 0.949, 0.01, "flames emissive r");
    approx(shader.emissive[1], 0.729, 0.01, "flames emissive g");
    approx(shader.emissive[2], 0.620, 0.01, "flames emissive b");
    approx(shader.emissive_multiple, 1.5, 1e-6, "flames emissive mult");
    // SLSF1 palette bits (0x10 colour, 0x20 alpha — the same
    // bits EffectShaderMaterial::palette_* test): flames are
    // palette-alpha only (flags1 0xc0000020).
    assert!(shader.shader_flags_1 & 0x20 != 0, "flames palette alpha");
    assert!(shader.shader_flags_1 & 0x10 == 0, "flames no palette color");
    assert!(flames.alpha_property.is_some());

    // AgeDeath: no lifespan — a spawn ref, resolving to the
    // spawn modifier, whose life fields equal the emitter's.
    let age_death = flames.modifiers.iter().find_map(|m| match m {
        ParticleModifier::AgeDeath(a) => Some(a),
        _ => None,
    });
    let age_death = age_death.expect("flames age death");
    assert!(!age_death.spawn_on_death);
    match nif.block(age_death.spawn_modifier) {
        Some(Block::SpawnModifier(spawn)) => {
            approx(spawn.life_span, 0.4, 1e-6, "spawn life = emitter life");
            approx(spawn.percentage_spawned, 1.0, 1e-6, "spawn percentage");
            assert_eq!(spawn.num_generations, 0);
            assert_eq!(spawn.min_num_to_spawn, 1);
            assert_eq!(spawn.max_num_to_spawn, 1);
        }
        other => panic!("age death spawn ref resolves to {other:?}"),
    }

    // SimpleColor: the nif.xml grouping (6 percents + 3 RGBA).
    let color = flames.modifiers.iter().find_map(|m| match m {
        ParticleModifier::SimpleColor(c) => Some(c),
        _ => None,
    });
    let color = color.expect("flames simple color");
    approx(color.fade_in_percent, 0.1, 1e-6, "flames fade in");
    approx(color.fade_out_percent, 0.15, 1e-6, "flames fade out");
    approx(color.colors[1][0], 0.6039, 0.001, "flames grey stop");
    approx(color.colors[1][3], 1.0, 1e-6, "flames mid alpha");
    approx(color.colors[0][3], 0.0, 1e-6, "flames start alpha");
    approx(color.colors[2][3], 0.0, 1e-6, "flames end alpha");

    // Rotation: speed ± variation (not an initial angle).
    let rotation = flames.modifiers.iter().find_map(|m| match m {
        ParticleModifier::Rotation(r) => Some(r),
        _ => None,
    });
    let rotation = rotation.expect("flames rotation");
    approx(rotation.rotation_speed, 0.2618, 0.001, "flames rot speed");
    approx(
        rotation.rotation_speed_variation,
        0.2618,
        0.001,
        "flames rot speed var",
    );
    approx(rotation.rotation_angle, 0.0, 1e-6, "flames rot angle");

    // LOD floats.
    let lod = flames.modifiers.iter().find_map(|m| match m {
        ParticleModifier::Lod(l) => Some(l),
        _ => None,
    });
    let lod = lod.expect("flames lod");
    approx(lod.lod_begin_distance, 0.0333, 0.001, "lod begin");
    approx(lod.lod_end_distance, 0.0667, 0.001, "lod end");
    approx(lod.end_size, 1.0, 1e-6, "lod end size");

    // ---- smoke ----
    let smoke = &systems[1];
    assert_eq!(smoke.name, "smoke");
    approx(smoke.birth_rate.unwrap(), 15.0, 1e-6, "smoke birth rate");
    approx(smoke.emitter_phase.unwrap(), 89.59, 0.01, "smoke phase");
    assert_eq!(smoke.max_particles, 100);
    assert_eq!(smoke.baked_particles, 16);
    assert_eq!(smoke.pool_size(), 100);
    let emitter = smoke.emitter().expect("smoke emitter");
    approx(emitter.emitter.speed, 60.0, 1e-6, "smoke speed");
    approx(emitter.emitter.speed_variation, 12.0, 1e-6, "smoke speed var");
    approx(emitter.emitter.initial_radius, 10.0, 1e-6, "smoke size");
    approx(emitter.emitter.life_span, 2.0, 1e-6, "smoke life span");
    approx(emitter.emitter.life_span_variation, 0.4, 1e-6, "smoke life var");
    approx(emitter.radius, 16.2, 0.01, "smoke emitter radius");
    approx(emitter.height, 8.96, 0.01, "smoke emitter height");
    let gravities = smoke.gravity_modifiers();
    assert_eq!(gravities.len(), 1);
    approx(gravities[0].strength, 7.2, 0.01, "smoke gravity");
    let scales = smoke.scale_keys().unwrap();
    assert_eq!(scales.len(), 120);
    approx(scales[0], 1.0, 1e-6, "smoke scale first");
    approx(scales[119], 2.0, 1e-6, "smoke scale last");
    let shader = smoke.shader.as_ref().expect("smoke shader");
    assert!(shader.source_texture.ends_with("SmokeParticles01.dds"));
    assert!(shader.gradient_texture.is_none());
}

#[test]
fn campfire_systems_match_the_register() {
    let nif = load(CAMPFIRE);
    assert_no_particle_unknowns(&nif, "campfire");
    let systems = nif.particle_systems();
    assert_eq!(systems.len(), 3, "campfire system count");
    let by_name = |name: &str| {
        systems
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("system {name}"))
    };

    let flames = by_name("FlamesSmall02");
    approx(flames.birth_rate.unwrap(), 15.0, 1e-6, "camp flames birth");
    assert_eq!(flames.max_particles, 9);
    assert_eq!(flames.baked_particles, 8);
    // Campfire flames live slightly longer than the
    // fireplace's (0.4667 vs 0.4) — authored per file.
    approx(
        flames.emitter().unwrap().emitter.life_span,
        0.4667,
        0.001,
        "camp flames life",
    );

    let embers = by_name("Firearticles01");
    approx(embers.birth_rate.unwrap(), 7.5, 1e-6, "embers birth");
    approx(embers.emitter_phase.unwrap(), 58.50, 0.01, "embers phase");
    assert_eq!(embers.max_particles, 17);
    assert_eq!(embers.baked_particles, 64);
    assert_eq!(embers.pool_size(), 64, "embers pool follows baked count");
    let emitter = embers.emitter().unwrap();
    approx(emitter.emitter.speed, 60.0, 1e-6, "embers speed");
    approx(emitter.emitter.initial_radius, 20.0, 1e-6, "embers size");
    approx(emitter.emitter.life_span, 1.0, 1e-6, "embers life");
    approx(emitter.radius, 32.1, 0.01, "embers radius");
    approx(emitter.height, 2.06, 0.01, "embers height");
    let subtex = embers.modifiers.iter().find_map(|m| match m {
        ParticleModifier::SubTex(s) => Some(s),
        _ => None,
    });
    let subtex = subtex.expect("embers subtex");
    approx(subtex.frame_count, 128.0, 1e-6, "embers frame count");
    approx(subtex.end_frame, 63.0, 1e-6, "embers end frame");
    approx(subtex.start_frame_fudge, 64.0, 1e-6, "embers start fudge");
    let shader = embers.shader.as_ref().expect("embers shader");
    assert!(shader
        .source_texture
        .ends_with("FXfireColumnAnimLoop.dds"));
    // Embers: palette colour + alpha (flags1 0xc0000030).
    assert!(shader.shader_flags_1 & 0x10 != 0, "embers palette color");
    assert!(shader.shader_flags_1 & 0x20 != 0, "embers palette alpha");
    approx(shader.emissive_multiple, 1.75, 1e-6, "embers emissive mult");

    let smoke = by_name("smoke01");
    approx(smoke.birth_rate.unwrap(), 15.0, 1e-6, "camp smoke birth");
    assert_eq!(smoke.max_particles, 102);
    assert_eq!(smoke.baked_particles, 16);
}

#[test]
fn fxsmoke_system_matches_the_register() {
    let nif = load(FXSMOKE);
    assert_no_particle_unknowns(&nif, "fxsmoke");
    let systems = nif.particle_systems();
    assert_eq!(systems.len(), 1, "fxsmoke system count");
    let smoke = &systems[0];
    assert_eq!(smoke.name, "smoke03");
    approx(smoke.birth_rate.unwrap(), 8.4, 0.001, "fxsmoke birth");
    approx(smoke.emitter_phase.unwrap(), 80.87, 0.01, "fxsmoke phase");
    assert_eq!(smoke.max_particles, 130);
    assert_eq!(smoke.baked_particles, 16);
    let emitter = smoke.emitter().unwrap();
    approx(emitter.emitter.speed, 60.0, 1e-6, "fxsmoke speed");
    approx(emitter.emitter.speed_variation, 42.0, 1e-6, "fxsmoke speed var");
    approx(
        emitter.emitter.declination_variation,
        0.0942,
        0.001,
        "fxsmoke declination var",
    );
    approx(
        emitter.emitter.planar_angle_variation,
        0.1885,
        0.001,
        "fxsmoke planar var",
    );
    approx(emitter.emitter.initial_radius, 75.0, 1e-6, "fxsmoke size");
    // birth × life = 8.4 × 15.0 = 126 ≈ cap 130: the pool is
    // sized to the steady state, confirming both readings.
    approx(emitter.emitter.life_span, 15.0, 1e-6, "fxsmoke life");
    approx(emitter.radius, 70.0, 1e-6, "fxsmoke radius");
    approx(emitter.height, 6.08, 0.01, "fxsmoke height");

    let strengths: Vec<f32> = smoke
        .gravity_modifiers()
        .iter()
        .map(|g| g.strength)
        .collect();
    assert_eq!(strengths, vec![180.0, 72.0, 162.0], "fxsmoke gravity stack");

    let drags: Vec<&dovah_nif::DragModifierBlock> = smoke
        .modifiers
        .iter()
        .filter_map(|m| match m {
            ParticleModifier::Drag(d) => Some(d),
            _ => None,
        })
        .collect();
    assert_eq!(drags.len(), 3, "fxsmoke drag count");
    for drag in &drags {
        approx(drag.percentage, 0.07, 0.001, "fxsmoke drag percentage");
    }
    assert_eq!(drags[0].drag_axis, [1.0, 0.0, 0.0]);
    assert_eq!(drags[1].drag_axis, [0.0, 1.0, 0.0]);
    assert_eq!(drags[2].drag_axis, [0.0, 0.0, 1.0]);

    let scales = smoke.scale_keys().unwrap();
    assert_eq!(scales.len(), 900);
    approx(scales[0], 0.3, 0.001, "fxsmoke scale first");
    approx(scales[899], 4.0, 1e-6, "fxsmoke scale last");

    // The three drag modifiers carry active tracks, chained
    // through the ModifierActiveCtlrs.
    assert_eq!(smoke.modifier_active.len(), 3, "fxsmoke active tracks");
    for (name, keys) in &smoke.modifier_active {
        assert!(name.contains("DragModifier"), "active track for {name}");
        assert_eq!(keys.len(), 2);
        assert!(keys[0].value);
        assert!(!keys[1].value);
    }

    // The second descriptor slot is raw-preserved: FXSmoke is
    // the one sampled system where it is nonzero.
    match &nif.blocks[smoke.block_index as usize] {
        Block::ParticleSystem(sys) => {
            assert_eq!(sys.vertex_desc, 0x0840_2000_0400_0051);
            assert_eq!(sys.vertex_desc_2_raw, 0x0040_00c8_0000_0000);
        }
        other => panic!("block 13 is {other:?}"),
    }
}

#[test]
fn forge_systems_parse_as_cross_check() {
    let nif = load(FORGE);
    let systems = nif.particle_systems();
    assert_eq!(systems.len(), 2, "forge system count");
    let names: Vec<&str> = systems.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["smoke01Activate", "smoke02Idle"]);
    for system in &systems {
        // The AgeDeath spawn refs (the register's "NN" 183 /
        // 198) resolve to spawn modifiers here too.
        let age_death = system.modifiers.iter().find_map(|m| match m {
            ParticleModifier::AgeDeath(a) => Some(a),
            _ => None,
        });
        let age_death = age_death.expect("forge age death");
        assert!(
            matches!(
                nif.block(age_death.spawn_modifier),
                Some(Block::SpawnModifier(_))
            ),
            "forge age death spawn ref resolves"
        );
        assert!(system.emitter().is_some(), "forge cylinder emitter");
        // Birth rate rides a NiBlendFloatInterpolator in this
        // file — not parsed by this layer, so the rate stays
        // unresolved (absent, never invented) while the phase
        // still reads off the controller itself.
        assert_eq!(system.birth_rate, None, "forge birth via blend interp");
        assert!(system.emitter_phase.is_some());
    }
}

/// The fail-soft contract: corrupting one particle block's
/// bytes degrades THAT block to Unknown and leaves the rest
/// of the file — including the other system — fully parsed.
#[test]
fn a_corrupt_particle_block_degrades_without_killing_the_file() {
    let mut bytes = extract_any(FIREPLACE);
    // Locate the NiPSysData blocks by walking the header the
    // way the parser does (BS version 100: no max-filepath
    // string).
    let (offsets, types) = block_offsets(&bytes);
    let data_idx = types
        .iter()
        .position(|t| t == "NiPSysData")
        .expect("a NiPSysData block");
    // Break the size invariant: the baked count byte (offset
    // 47) 8 -> 9 makes the records overrun the block.
    bytes[offsets[data_idx] + 47] = 9;

    let nif = NifFile::from_bytes(&bytes).expect("file still parses");
    assert!(
        matches!(&nif.blocks[data_idx], Block::Unknown { type_name } if type_name == "NiPSysData"),
        "corrupted NiPSysData degraded to Unknown"
    );
    // The other system is untouched: both systems still
    // resolve, smoke keeps its pool, flames lose only their
    // data-derived fields.
    let systems = nif.particle_systems();
    assert_eq!(systems.len(), 2);
    let smoke = systems.iter().find(|s| s.name == "smoke").unwrap();
    assert_eq!(smoke.max_particles, 100);
    approx(smoke.birth_rate.unwrap(), 15.0, 1e-6, "smoke birth intact");
    let flames = systems.iter().find(|s| s.name == "FlamesSmall01").unwrap();
    assert_eq!(flames.max_particles, 0, "flames data unresolved");
    approx(flames.birth_rate.unwrap(), 15.0, 1e-6, "flames birth intact");
}

/// Minimal NIF header walk returning (block offsets, block
/// type names) — mirrors `NifFile::from_bytes` for the BS-100
/// files used here.
fn block_offsets(bytes: &[u8]) -> (Vec<usize>, Vec<String>) {
    let mut pos = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    let u32_at = |p: usize| u32::from_le_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
    let u16_at = |p: usize| u16::from_le_bytes(bytes[p..p + 2].try_into().unwrap()) as usize;
    pos += 4; // version
    pos += 1; // endian
    pos += 4; // user version
    let num_blocks = u32_at(pos);
    pos += 4;
    let bs_version = u32_at(pos);
    pos += 4;
    // Export strings: byte length (incl. NUL) + bytes.
    let skip_export = |p: &mut usize| {
        let len = bytes[*p] as usize;
        *p += 1 + len;
    };
    skip_export(&mut pos); // author
    if bs_version < 131 {
        skip_export(&mut pos); // process script
    }
    skip_export(&mut pos); // export script
    if bs_version >= 103 {
        skip_export(&mut pos); // max filepath
    }
    let num_types = u16_at(pos);
    pos += 2;
    let mut types = Vec::new();
    for _ in 0..num_types {
        let len = u32_at(pos);
        pos += 4;
        types.push(String::from_utf8_lossy(&bytes[pos..pos + len]).into_owned());
        pos += len;
    }
    let mut type_idx = Vec::new();
    for _ in 0..num_blocks {
        type_idx.push(u16_at(pos));
        pos += 2;
    }
    let mut sizes = Vec::new();
    for _ in 0..num_blocks {
        sizes.push(u32_at(pos));
        pos += 4;
    }
    let num_strings = u32_at(pos);
    pos += 4;
    pos += 4; // max string length
    for _ in 0..num_strings {
        let len = u32_at(pos);
        pos += 4 + len;
    }
    let num_groups = u32_at(pos);
    pos += 4 + 4 * num_groups;
    let mut offsets = Vec::new();
    for size in &sizes {
        offsets.push(pos);
        pos += size;
    }
    let names = type_idx.iter().map(|i| types[*i].clone()).collect();
    (offsets, names)
}
