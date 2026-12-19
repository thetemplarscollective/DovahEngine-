//! Fire step 2 (Ultron) — CPU particle simulation and
//! camera-facing quad rendering for the `NiPSys*` systems
//! parsed in fire step 1 (`dovah_nif::NifFile::particle_systems`,
//! independently verified by Church, §184).
//!
//! Semantics are the parsed data's, per the register
//! (`docs/riverwood-fire-ultron-handoff-draft.md` §3.2):
//! birth rate from the emitter controller's constant
//! interpolator, gated by the emitter-active bool track over
//! the controller cycle; life span from the CYLINDER EMITTER
//! (the AgeDeath modifier carries no lifespan — the §184
//! audit); velocity from the emitter's speed / declination /
//! planar fields; acceleration = the sum of the system's
//! gravity modifiers; size = emitter initial radius × the
//! scale modifier's keys over life fraction; colour/alpha
//! from the SimpleColor stops; the gradient texture remaps
//! the source texture through the SAME palette-remap helper
//! the mesh path uses (E1), gated by the shader's palette
//! flags. Systems whose birth-rate chain does not resolve
//! (`birth_rate: None` — e.g. the forge's blend
//! interpolators) DO NOT SPAWN: absence, never invention —
//! the parser's own rule carried into the sim.
//!
//! Labelled implementation decisions (the data
//! underdetermines these; each is marked again at its site):
//! - D-P1: `initial_radius` is the quad HALF-extent
//!   (Gamebryo calls the field a radius; the register calls
//!   it "size").
//! - D-P2: SimpleColor alpha = stop-alpha interpolation ×
//!   the fade envelope, with the fade percents read as
//!   DURATIONS at the ends of life (fade in over the first
//!   `fade_in` of life, fade out over the last `fade_out`)
//!   — the Gamebryo-documented reading; the alternative
//!   (fade_out as a start point) would start dimming the
//!   hearth flames at 15% of life, against their authored
//!   stop arc.
//! - D-P3: gravity `decay` and `turbulence` are not applied
//!   in this slice (the hearth systems: decay 0, turbulence
//!   0; FXSmoke's third gravity carries turbulence 1.0 —
//!   recorded for the chimney step, not silently dropped).
//! - D-P4: drag modifiers are not applied in the inn slice
//!   (no hearth system carries one; FXSmoke's three 0.07
//!   axis drags land with the chimney step).
//! - D-P5: the emitter controller's phase offsets the cycle
//!   clock as `(t + phase) mod cycle_stop` — authored phase
//!   values exceed the cycle length (35.03 vs 3.3333), so
//!   the modulo reading is the only one that keeps the gate
//!   meaningful; its visible effect is per-system
//!   desynchronisation, the phase's documented purpose.
//! - D-P6: pre-roll — at spawn, each instance is simulated
//!   forward by its longest particle life in fixed 1/30 s
//!   steps, so a hearth that has "always been burning" is
//!   at steady state on the first rendered frame (and
//!   pinned screenshot renders are repeatable). The RNG is
//!   a seeded xorshift per instance, never the wall clock.
//! - D-P7: SubTex flipbook grid layout (campfire embers
//!   step): frames in a `ceil(sqrt(frame_count))`-column
//!   grid — the atlas layout is not recorded in the parsed
//!   data. No inn-slice system carries a SubTex modifier,
//!   so this does not affect the hearth slice.
//! - D-P8: with no `NiAlphaProperty` on a system, the
//!   material defaults to normal alpha blending (the
//!   Gamebryo default state); every Riverwood system
//!   authors one, so this is a fallback only.

use bevy::asset::RenderAssetUsages;
use bevy::math::{Mat3, Quat, Vec3};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, VertexAttributeValues};
use bevy::render::render_resource::PrimitiveTopology;
use dovah_nif::{AlphaBlend, ParticleSystem};

/// Skyrim units per metre (coords::SKYRIM_UNITS_PER_METER).
const UNITS_PER_METRE: f32 = 70.0;

/// Everything the simulation and renderer need from one
/// resolved system, extracted once at spawn (the parsed
/// view stays in dovah-nif's types; this is the app's
/// working copy).
#[derive(Debug, Clone)]
pub struct ParticleDef {
    pub name: String,
    /// Particles per second (resolved constant birth rate).
    pub birth_rate: f32,
    /// Emitter-controller phase offset, seconds (D-P5).
    pub phase: f32,
    /// Emission cycle length, seconds (gate period).
    pub cycle_stop: f32,
    /// Emitter-active step keys over the cycle, if resolved.
    pub active_keys: Option<Vec<(f32, bool)>>,
    // Emitter (cylinder), Skyrim-local space.
    pub speed: f32,
    pub speed_variation: f32,
    pub declination: f32,
    pub declination_variation: f32,
    pub planar_angle: f32,
    pub planar_angle_variation: f32,
    pub initial_color: [f32; 4],
    /// Quad half-extent at birth, Skyrim units (D-P1).
    pub initial_radius: f32,
    pub radius_variation: f32,
    pub life_span: f32,
    pub life_span_variation: f32,
    pub emitter_radius: f32,
    pub emitter_height: f32,
    /// (axis, strength) per gravity modifier, Skyrim-local.
    pub gravities: Vec<(Vec3, f32)>,
    /// Scale-over-life keys (uniform over life fraction).
    pub scale_keys: Option<Vec<f32>>,
    /// SimpleColor channel, if present.
    pub simple_color: Option<SimpleColorDef>,
    /// Rotation modifier: (speed, speed var, angle, angle
    /// var, random sign) — spin in the view plane at render.
    pub rotation: Option<(f32, f32, f32, f32, bool)>,
    /// SubTex flipbook: (start frame, end frame, frame
    /// count) — D-P7.
    pub subtex: Option<(f32, f32, f32)>,
    /// Pool size (max(cap, baked) — the parser's rule).
    pub pool_size: usize,
    /// Authored pool cap + baked record count, for the
    /// placement log line (register §5: parse truth).
    pub max_particles: i32,
    pub baked_particles: usize,
    // System-local transform within the NIF (composed by
    // the parser's scene-graph walk).
    pub local_translation: [f32; 3],
    pub local_rotation: [[f32; 3]; 3],
    pub local_scale: f32,
    // Render data from the system's effect shader.
    pub texture: Option<String>,
    pub gradient: Option<String>,
    /// SLSF1 palette bits (flags1 & 0x10 / & 0x20 — the
    /// `EffectShaderMaterial::palette_color/alpha` tests).
    pub palette_color: bool,
    pub palette_alpha: bool,
    /// Authored emissive RGB × emissive multiple.
    pub emissive: [f32; 3],
    /// Blend family from the system's alpha property.
    pub blend: AlphaBlend,
}

#[derive(Debug, Clone)]
pub struct SimpleColorDef {
    pub fade_in: f32,
    pub fade_out: f32,
    pub c1_end: f32,
    pub c1_start: f32,
    pub c2_end: f32,
    pub c2_start: f32,
    pub colors: [[f32; 4]; 3],
}

impl ParticleDef {
    /// Extract the sim definition from the resolved view.
    /// Returns None when the system cannot be simulated
    /// faithfully: no cylinder emitter, or no resolved
    /// birth rate (absence discipline — never invent one).
    pub fn from_system(sys: &ParticleSystem) -> Option<ParticleDef> {
        let birth_rate = sys.birth_rate?;
        let emitter = sys.emitter()?;
        let e = &emitter.emitter;
        let gravities = sys
            .gravity_modifiers()
            .iter()
            .map(|g| {
                (
                    Vec3::new(g.gravity_axis[0], g.gravity_axis[1], g.gravity_axis[2]),
                    g.strength,
                )
            })
            .collect();
        let simple_color = sys.modifiers.iter().find_map(|m| match m {
            dovah_nif::ParticleModifier::SimpleColor(c) => Some(SimpleColorDef {
                fade_in: c.fade_in_percent,
                fade_out: c.fade_out_percent,
                c1_end: c.color_1_end_percent,
                c1_start: c.color_1_start_percent,
                c2_end: c.color_2_end_percent,
                c2_start: c.color_2_start_percent,
                colors: c.colors,
            }),
            _ => None,
        });
        let rotation = sys.modifiers.iter().find_map(|m| match m {
            dovah_nif::ParticleModifier::Rotation(r) => Some((
                r.rotation_speed,
                r.rotation_speed_variation,
                r.rotation_angle,
                r.rotation_angle_variation,
                r.random_rot_speed_sign,
            )),
            _ => None,
        });
        let subtex = sys.modifiers.iter().find_map(|m| match m {
            dovah_nif::ParticleModifier::SubTex(s) => Some((
                s.start_frame + s.start_frame_fudge,
                s.end_frame,
                s.frame_count,
            )),
            _ => None,
        });
        let (texture, gradient, palette_color, palette_alpha, emissive) = match &sys.shader {
            Some(shader) => (
                if shader.source_texture.is_empty() {
                    None
                } else {
                    Some(shader.source_texture.clone())
                },
                shader.gradient_texture.clone(),
                shader.shader_flags_1 & 0x10 != 0,
                shader.shader_flags_1 & 0x20 != 0,
                [
                    shader.emissive[0] * shader.emissive_multiple,
                    shader.emissive[1] * shader.emissive_multiple,
                    shader.emissive[2] * shader.emissive_multiple,
                ],
            ),
            None => (None, None, false, false, [1.0, 1.0, 1.0]),
        };
        let blend = match &sys.alpha_property {
            Some(alpha) => dovah_nif::alpha_blend_mode(alpha.flags),
            None => AlphaBlend::Blend, // D-P8
        };
        Some(ParticleDef {
            name: sys.name.clone(),
            birth_rate,
            phase: sys.emitter_phase.unwrap_or(0.0),
            cycle_stop: sys.cycle_stop.unwrap_or(0.0),
            active_keys: sys
                .emitter_active_keys
                .as_ref()
                .map(|ks| ks.iter().map(|k| (k.time, k.value)).collect()),
            speed: e.speed,
            speed_variation: e.speed_variation,
            declination: e.declination,
            declination_variation: e.declination_variation,
            planar_angle: e.planar_angle,
            planar_angle_variation: e.planar_angle_variation,
            initial_color: e.initial_color,
            initial_radius: e.initial_radius,
            radius_variation: e.radius_variation,
            life_span: e.life_span,
            life_span_variation: e.life_span_variation,
            emitter_radius: emitter.radius,
            emitter_height: emitter.height,
            gravities,
            scale_keys: sys.scale_keys().map(|k| k.to_vec()),
            simple_color,
            rotation,
            subtex,
            pool_size: sys.pool_size(),
            max_particles: sys.max_particles,
            baked_particles: sys.baked_particles,
            local_translation: sys.transform.translation,
            local_rotation: sys.transform.rotation,
            local_scale: sys.transform.scale,
            texture,
            gradient,
            palette_color,
            palette_alpha,
            emissive,
            blend,
        })
    }

    /// Is the emitter gated ON at cycle time `t` (already
    /// phase-shifted into [0, cycle_stop))? Step keys: the
    /// value of the last key at or before `t`; before the
    /// first key, the first key's value. No keys = always on.
    pub fn emitter_active(&self, t: f32) -> bool {
        let Some(keys) = &self.active_keys else {
            return true;
        };
        if keys.is_empty() {
            return true;
        }
        let mut value = keys[0].1;
        for &(kt, kv) in keys {
            if t >= kt {
                value = kv;
            } else {
                break;
            }
        }
        value
    }

    /// Scale multiplier at a life fraction, from the scale
    /// keys sampled uniformly over [0, 1] (linear between
    /// keys — the keys are dense: 24–900 per system).
    pub fn scale_at(&self, frac: f32) -> f32 {
        let Some(keys) = &self.scale_keys else {
            return 1.0;
        };
        if keys.len() < 2 {
            return keys.first().copied().unwrap_or(1.0);
        }
        let x = frac.clamp(0.0, 1.0) * (keys.len() - 1) as f32;
        let i = x.floor() as usize;
        let j = (i + 1).min(keys.len() - 1);
        keys[i] + (keys[j] - keys[i]) * (x - i as f32)
    }

    /// SimpleColor evaluation at a life fraction (D-P2).
    /// Colour: stop 0 → stop 1 across [c1_start, c1_end],
    /// stop 1 → stop 2 across [c2_start, c2_end]. Alpha: the
    /// same interpolation, × the fade envelope (in over the
    /// first `fade_in` of life, out over the last
    /// `fade_out`).
    pub fn colour_at(&self, frac: f32) -> [f32; 4] {
        let Some(c) = &self.simple_color else {
            return self.initial_color;
        };
        let seg = |f: f32, start: f32, end: f32| -> f32 {
            if end <= start {
                if f >= end {
                    1.0
                } else {
                    0.0
                }
            } else {
                ((f - start) / (end - start)).clamp(0.0, 1.0)
            }
        };
        let t1 = seg(frac, c.c1_start, c.c1_end);
        let t2 = seg(frac, c.c2_start, c.c2_end);
        let mut out = [0.0f32; 4];
        for i in 0..4 {
            let a = c.colors[0][i] + (c.colors[1][i] - c.colors[0][i]) * t1;
            out[i] = a + (c.colors[2][i] - a) * t2;
        }
        let fin = if c.fade_in > 0.0 {
            (frac / c.fade_in).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let fout = if c.fade_out > 0.0 {
            ((1.0 - frac) / c.fade_out).clamp(0.0, 1.0)
        } else {
            1.0
        };
        out[3] *= fin.min(fout);
        for i in 0..3 {
            out[i] *= self.initial_color[i];
        }
        out
    }

    /// The longest a particle can live (pre-roll length).
    pub fn max_life(&self) -> f32 {
        self.life_span + self.life_span_variation
    }
}

/// One simulated particle, in the system's Skyrim-local
/// space (units). World placement happens at quad build.
#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub age: f32,
    pub life: f32,
    pub pos: Vec3,
    pub vel: Vec3,
    /// Half-extent at birth, units.
    pub size: f32,
    pub angle: f32,
    pub angle_speed: f32,
}

impl Particle {
    const DEAD: Particle = Particle {
        age: f32::INFINITY,
        life: 1.0,
        pos: Vec3::ZERO,
        vel: Vec3::ZERO,
        size: 0.0,
        angle: 0.0,
        angle_speed: 0.0,
    };
    pub fn alive(&self) -> bool {
        self.age < self.life
    }
}

/// Seeded xorshift32 — deterministic per instance (D-P6).
#[derive(Debug, Clone)]
pub struct ParticleRng(pub u32);

impl ParticleRng {
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    /// Uniform in [-1, 1).
    pub fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// The running state of one placed system instance.
#[derive(Debug)]
pub struct ParticleSim {
    pub particles: Vec<Particle>,
    pub spawn_acc: f32,
    pub elapsed: f32,
    pub rng: ParticleRng,
}

impl ParticleSim {
    pub fn new(def: &ParticleDef, seed: u32) -> ParticleSim {
        ParticleSim {
            particles: vec![Particle::DEAD; def.pool_size],
            spawn_acc: 0.0,
            elapsed: 0.0,
            rng: ParticleRng(seed | 1),
        }
    }

    /// Pre-roll to steady state (D-P6): step by the longest
    /// particle life in fixed increments.
    pub fn preroll(&mut self, def: &ParticleDef) {
        let step = 1.0 / 30.0;
        let steps = (def.max_life() / step).ceil() as usize + 2;
        for _ in 0..steps.min(900) {
            self.step(def, step);
        }
    }

    /// Advance the simulation by `dt` seconds.
    pub fn step(&mut self, def: &ParticleDef, dt: f32) {
        self.elapsed += dt;
        let mut accel = Vec3::ZERO;
        for &(axis, strength) in &def.gravities {
            accel += axis * strength;
        }
        for p in &mut self.particles {
            if !p.alive() {
                continue;
            }
            p.vel += accel * dt;
            p.pos += p.vel * dt;
            p.angle += p.angle_speed * dt;
            p.age += dt;
        }
        // Spawn: gated by the emitter-active track over the
        // phase-shifted cycle (D-P5).
        let gate_on = if def.cycle_stop > 0.0 {
            let t = (self.elapsed + def.phase).rem_euclid(def.cycle_stop);
            def.emitter_active(t)
        } else {
            true
        };
        if gate_on {
            self.spawn_acc += def.birth_rate * dt;
        }
        let to_spawn = self.spawn_acc.floor() as usize;
        self.spawn_acc -= to_spawn as f32;
        // Index loop + a free birth fn: disjoint field
        // borrows (particles vs rng) — a &mut iterator over
        // the pool cannot coexist with the RNG borrow.
        let mut spawned = 0;
        for i in 0..self.particles.len() {
            if spawned >= to_spawn {
                break;
            }
            if !self.particles[i].alive() {
                self.particles[i] = birth(&mut self.rng, def);
                spawned += 1;
            }
        }
    }

    pub fn alive_count(&self) -> usize {
        self.particles.iter().filter(|p| p.alive()).count()
    }
}

/// Birth one particle from the emitter's authored fields,
/// drawing all randomness from the instance RNG.
fn birth(rng: &mut ParticleRng, def: &ParticleDef) -> Particle {
        // Uniform in the emitter cylinder: disc (sqrt for
        // uniform area) × height about the emitter origin.
        let r = def.emitter_radius * rng.unit().sqrt();
        let theta = rng.unit() * std::f32::consts::TAU;
        let pos = Vec3::new(
            r * theta.cos(),
            r * theta.sin(),
            (rng.unit() - 0.5) * def.emitter_height,
        );
        // Direction: declination from +Z, planar azimuth.
        let dec = def.declination + def.declination_variation * rng.signed();
        let planar = def.planar_angle + def.planar_angle_variation * rng.signed();
        let dir = Vec3::new(
            dec.sin() * planar.cos(),
            dec.sin() * planar.sin(),
            dec.cos(),
        );
        let speed = def.speed + def.speed_variation * rng.signed();
        let life = (def.life_span + def.life_span_variation * rng.signed()).max(0.01);
        let size = (def.initial_radius + def.radius_variation * rng.signed()).max(0.0);
        let (angle, angle_speed) = match def.rotation {
            Some((sp, spv, an, anv, random_sign)) => {
                let mut s = sp + spv * rng.signed();
                if random_sign && rng.unit() < 0.5 {
                    s = -s;
                }
                (an + anv * rng.signed(), s)
            }
            None => (rng.unit() * std::f32::consts::TAU, 0.0),
        };
        Particle {
            age: 0.0,
            life,
            pos,
            vel: dir * speed,
            size,
            angle,
            angle_speed,
        }
}

/// A NIF-space rotation matrix (dovah-nif's row-major
/// storage) converted to a Bevy quaternion: conjugate the
/// glam matrix by the Skyrim→Bevy axis map (the coords.rs
/// recipe).
pub fn nif_rotation_to_bevy(m: [[f32; 3]; 3]) -> Quat {
    let glam_m = crate::coords::nif_mat3_to_glam(m);
    let axis = Mat3::from_cols(Vec3::X, Vec3::new(0.0, 0.0, -1.0), Vec3::Y);
    Quat::from_mat3(&(axis * glam_m * axis.transpose()))
}

/// Per-instance render + sim state (component). The mesh
/// is rebuilt in WORLD space each frame, so the entity's
/// own Transform stays identity — the merged-statics
/// trick, and it makes the billboard math a pure function
/// of the camera position.
#[derive(Component)]
pub struct ParticleInstance {
    pub def: ParticleDef,
    pub sim: ParticleSim,
    /// Instance world origin (Bevy metres) and orientation:
    /// placement ∘ system-local, converted at spawn.
    pub origin: Vec3,
    pub rotation: Quat,
    pub scale: f32,
    pub mesh: Handle<Mesh>,
}

/// The mesh a particle instance is born with: zero
/// vertices, but the FULL attribute set `rebuild_mesh`
/// writes (position / normal / uv / colour + indices).
///
/// This is load-bearing, not cosmetic (§234): instances
/// spawn during the cell load, while `simulate_particles`
/// only runs InGame, so the birth mesh is what the
/// renderer first sees. A mesh with NO attributes has an
/// empty vertex-buffer layout, and Bevy's prepass
/// specialization then builds a pipeline whose vertex
/// buffer provides none of the inputs the prepass vertex
/// shader requires — wgpu rejects it ("Location[0]
/// Float32x3 ... is not provided by the previous stage
/// outputs") and the app exits on the device error. The
/// first shadow-casting light to spawn during the load
/// triggers it, because the shadow view is the first view
/// that sees world-layer meshes (no camera does, mid-load).
/// Empty attribute vectors give a valid layout and a
/// zero-index draw until the first sim step fills it.
fn empty_particle_mesh() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new());
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, Vec::<[f32; 3]>::new());
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, Vec::<[f32; 2]>::new());
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, Vec::<[f32; 4]>::new());
    mesh.insert_indices(Indices::U32(Vec::new()));
    mesh
}

impl ParticleInstance {
    /// Build an instance for one placed system: pre-rolled
    /// sim, unlit material from the system's authored
    /// shader data, empty mesh (first system run fills it).
    pub fn new(
        def: ParticleDef,
        placement: &Transform,
        texture: Option<Handle<Image>>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        seed: u32,
    ) -> (ParticleInstance, Handle<StandardMaterial>) {
        let local_origin = crate::coords::to_bevy_position(def.local_translation);
        let origin = placement.translation
            + placement.rotation * (local_origin * placement.scale.x);
        let rotation = placement.rotation * nif_rotation_to_bevy(def.local_rotation);
        let scale = placement.scale.x * def.local_scale;
        let mut sim = ParticleSim::new(&def, seed);
        sim.preroll(&def);
        let material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: texture,
            unlit: true,
            alpha_mode: match def.blend {
                AlphaBlend::Additive => AlphaMode::Add,
                AlphaBlend::Blend => AlphaMode::Blend,
                AlphaBlend::Opaque => AlphaMode::Opaque,
            },
            double_sided: true,
            ..default()
        });
        let mesh = meshes.add(empty_particle_mesh());
        (
            ParticleInstance {
                def,
                sim,
                origin,
                rotation,
                scale,
                mesh: mesh.clone(),
            },
            material,
        )
    }

    /// Local (Skyrim units) → world (Bevy metres).
    fn to_world(&self, local: Vec3) -> Vec3 {
        self.origin + self.rotation * (local / UNITS_PER_METRE) * self.scale
    }
}

/// The per-frame system: step every instance and rewrite
/// its quad mesh facing the active camera. Registered
/// next to uvanim / emissive_anim, `run_if(InGame)`.
pub fn simulate_particles(
    time: Res<Time>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut instances: Query<&mut ParticleInstance>,
) {
    let Some(cam) = cameras.iter().next() else {
        return;
    };
    let cam_pos = cam.translation();
    let cam_rot = cam.to_scale_rotation_translation().1;
    let right = cam_rot * Vec3::X;
    let up = cam_rot * Vec3::Y;
    let dt = time.delta_secs().min(0.1);
    for mut inst in &mut instances {
        // Destructured so the sim can step (&def + &mut sim)
        // without a whole-instance borrow conflict.
        let ParticleInstance {
            def,
            sim,
            origin,
            rotation,
            scale,
            mesh,
        } = &mut *inst;
        if dt > 0.0 {
            sim.step(def, dt);
        }
        rebuild_mesh(
            def, sim, *origin, *rotation, *scale, mesh, cam_pos, right, up, &mut meshes,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn rebuild_mesh(
    def: &ParticleDef,
    sim: &ParticleSim,
    origin: Vec3,
    rotation: Quat,
    scale: f32,
    mesh_handle: &Handle<Mesh>,
    cam_pos: Vec3,
    right: Vec3,
    up: Vec3,
    meshes: &mut Assets<Mesh>,
) {
    let alive = sim.alive_count();
    // A dormant emitter must clear its last visible frame once, then
    // leave the already-empty mesh clean until another particle is born.
    if alive == 0 && meshes.get(mesh_handle).is_some_and(|m| m.count_vertices() == 0) {
        return;
    }
    let Some(mut mesh) = meshes.get_mut(mesh_handle) else {
        return;
    };
    // Keep the birth mesh layout and recycle its four CPU buffers.
    // Only particle count changes affect the quad index pattern.
    macro_rules! reuse {
        ($attribute:expr, $kind:ident) => {{
            let mut values = match mesh.attribute_mut($attribute) {
                Some(VertexAttributeValues::$kind(v)) => std::mem::take(v),
                _ => Vec::new(),
            };
            values.clear();
            values.reserve(alive * 4);
            values
        }};
    }
    let mut positions = reuse!(Mesh::ATTRIBUTE_POSITION, Float32x3);
    let mut normals = reuse!(Mesh::ATTRIBUTE_NORMAL, Float32x3);
    let mut uvs = reuse!(Mesh::ATTRIBUTE_UV_0, Float32x2);
    let mut colors = reuse!(Mesh::ATTRIBUTE_COLOR, Float32x4);
    if !matches!(mesh.indices(), Some(Indices::U32(v)) if v.len() == alive * 6) {
        let mut indices = Vec::with_capacity(alive * 6);
        for i in 0..alive {
            let base = (i * 4) as u32;
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        mesh.insert_indices(Indices::U32(indices));
    }
    let facing = (cam_pos - origin).normalize_or_zero();
    let normal = [facing.x, facing.y, facing.z];
    for p in &sim.particles {
        if !p.alive() {
            continue;
        }
        let frac = (p.age / p.life).clamp(0.0, 1.0);
        let centre = origin + rotation * (p.pos / UNITS_PER_METRE) * scale;
        let half = p.size * def.scale_at(frac) / UNITS_PER_METRE * scale;
        // Spin the quad in the view plane by the particle's
        // authored rotation angle.
        let (s, c) = p.angle.sin_cos();
        let r = right * c - up * s;
        let u = right * s + up * c;
        for (rx, uy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let v = centre + r * (rx * half) + u * (uy * half);
            positions.push([v.x, v.y, v.z]);
            normals.push(normal);
        }
        let (u0, v0, u1, v1) = subtex_cell(def, p);
        uvs.extend_from_slice(&[[u0, v1], [u1, v1], [u1, v0], [u0, v0]]);
        let col = def.colour_at(frac);
        let rgba = [
            col[0] * def.emissive[0],
            col[1] * def.emissive[1],
            col[2] * def.emissive[2],
            col[3],
        ];
        colors.extend_from_slice(&[rgba; 4]);
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
}

/// SubTex flipbook cell for a particle (D-P7 layout).
fn subtex_cell(def: &ParticleDef, p: &Particle) -> (f32, f32, f32, f32) {
    let Some((start, end, count)) = def.subtex else {
        return (0.0, 0.0, 1.0, 1.0);
    };
    if count <= 0.0 {
        return (0.0, 0.0, 1.0, 1.0);
    }
    let frac = (p.age / p.life).clamp(0.0, 1.0);
    let frame = start + (end - start) * frac;
    let idx = frame.floor().clamp(0.0, count - 1.0) as u32;
    let cols = (count.sqrt().ceil() as u32).max(1);
    let rows = ((count as u32).div_ceil(cols)).max(1);
    let cx = idx % cols;
    let cy = idx / cols;
    let (cw, ch) = (1.0 / cols as f32, 1.0 / rows as f32);
    (
        cx as f32 * cw,
        1.0 - (cy as f32 + 1.0) * ch,
        (cx as f32 + 1.0) * cw,
        1.0 - cy as f32 * ch,
    )
}

/// A deterministic seed for one placed instance: FNV-1a
/// over the system name + the placement origin's bits, so
/// the same placement renders the same fire every run
/// (D-P6) and different placements desynchronise.
pub fn instance_seed(name: &str, origin: Vec3) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    for v in [origin.x, origin.y, origin.z] {
        h = (h ^ v.to_bits()).wrapping_mul(0x0100_0193);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flames_def() -> ParticleDef {
        // The fireplace FlamesSmall01 values, from the
        // step-1 register (Church-verified): birth 15,
        // life 0.4 ± 0.1333, speed 45 ± 40.5, gravity
        // +112.5 Z, pool 8, scale 1.0 → 0.5 (24 keys —
        // two endpoints here are enough for the sim
        // invariants under test).
        ParticleDef {
            name: "FlamesSmall01".to_string(),
            birth_rate: 15.0,
            phase: 35.029,
            cycle_stop: 3.3333,
            active_keys: Some(vec![(0.0, true), (3.3333, false)]),
            speed: 45.0,
            speed_variation: 40.5,
            declination: 0.0,
            declination_variation: 0.0,
            planar_angle: 0.0,
            planar_angle_variation: 0.0,
            initial_color: [1.0, 1.0, 1.0, 1.0],
            initial_radius: 16.0,
            radius_variation: 1.92,
            life_span: 0.4,
            life_span_variation: 0.1333,
            emitter_radius: 20.0,
            emitter_height: 0.07,
            gravities: vec![(Vec3::Z, 112.5)],
            scale_keys: Some(vec![1.0, 0.5]),
            simple_color: Some(SimpleColorDef {
                fade_in: 0.1,
                fade_out: 0.15,
                c1_end: 0.5,
                c1_start: 0.0,
                c2_end: 1.0,
                c2_start: 0.5,
                colors: [
                    [0.0, 0.0, 0.0, 0.0],
                    [0.6039, 0.6039, 0.6039, 1.0],
                    [1.0, 0.5, 0.0, 0.0],
                ],
            }),
            rotation: Some((0.2618, 0.2618, 0.0, 0.0, false)),
            subtex: None,
            pool_size: 8,
            max_particles: 7,
            baked_particles: 8,
            local_translation: [0.0, 0.0, 0.0],
            local_rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            local_scale: 1.0,
            texture: None,
            gradient: None,
            palette_color: false,
            palette_alpha: true,
            emissive: [1.4235, 1.0935, 0.93],
            blend: AlphaBlend::Blend,
        }
    }

    #[test]
    fn particle_buffers_survive_repeated_draws_and_clear_on_sleep() {
        let def = flames_def();
        let mut sim = ParticleSim::new(&def, 42);
        sim.particles[0].age = 0.0;
        sim.particles[0].life = 1.0;
        let mut meshes = Assets::<Mesh>::default();
        let handle = meshes.add(empty_particle_mesh());
        let draw = |sim: &ParticleSim, meshes: &mut Assets<Mesh>| {
            rebuild_mesh(&def, sim, Vec3::ZERO, Quat::IDENTITY, 1.0, &handle,
                Vec3::Z, Vec3::X, Vec3::Y, meshes);
        };
        let buffer = |meshes: &Assets<Mesh>| {
            let mesh = meshes.get(&handle).unwrap();
            let Some(VertexAttributeValues::Float32x3(v)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else { panic!("missing positions") };
            (v.as_ptr(), v.len(), mesh.indices().unwrap().len())
        };
        draw(&sim, &mut meshes);
        let first = buffer(&meshes);
        assert_eq!((first.1, first.2), (4, 6));
        draw(&sim, &mut meshes);
        assert_eq!(buffer(&meshes), first);
        sim.particles[0] = Particle::DEAD;
        draw(&sim, &mut meshes);
        draw(&sim, &mut meshes);
        let empty = buffer(&meshes);
        assert_eq!((empty.1, empty.2), (0, 0));
    }

    #[test]
    fn birth_mesh_carries_the_full_attribute_set() {
        // §234 regression: the birth mesh must declare every
        // attribute rebuild_mesh writes, even at zero
        // vertices. An attribute-less mesh gives Bevy's
        // prepass specialization an empty vertex-buffer
        // layout; the first shadow-casting light during the
        // cell load then builds a pipeline wgpu rejects
        // (Location[0] Float32x3 not provided) and the app
        // exits before InGame.
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let (instance, _material) = ParticleInstance::new(
            flames_def(),
            &Transform::IDENTITY,
            None,
            &mut meshes,
            &mut materials,
            42,
        );
        let mesh = meshes.get(&instance.mesh).expect("birth mesh exists");
        for attribute in [
            Mesh::ATTRIBUTE_POSITION,
            Mesh::ATTRIBUTE_NORMAL,
            Mesh::ATTRIBUTE_UV_0,
            Mesh::ATTRIBUTE_COLOR,
        ] {
            assert!(
                mesh.attribute(attribute).is_some(),
                "birth mesh missing {}",
                attribute.name
            );
        }
        assert!(mesh.indices().is_some(), "birth mesh missing indices");
        assert_eq!(mesh.count_vertices(), 0);
    }

    #[test]
    fn preroll_reaches_steady_state_population() {
        let def = flames_def();
        let mut sim = ParticleSim::new(&def, 42);
        sim.preroll(&def);
        // Steady state ≈ birth × mean life = 15 × 0.4 = 6,
        // bounded by the pool of 8; the gate is open for the
        // whole cycle on this system, so the pool must be
        // well populated — and never over capacity.
        let alive = sim.alive_count();
        assert!(alive >= 3, "steady-state alive {alive} too low");
        assert!(alive <= def.pool_size);
    }

    #[test]
    fn particles_die_at_their_life_span() {
        // Birth rate zeroed so the step cannot rebirth the
        // slot under test (the sim's spawn pass reuses dead
        // slots in the same step — correct behaviour, wrong
        // test condition).
        let mut def = flames_def();
        def.birth_rate = 0.0;
        let mut sim = ParticleSim::new(&def, 7);
        // Birth one particle by hand and age it out.
        sim.particles[0] = Particle {
            age: 0.0,
            life: 0.4,
            pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            size: 16.0,
            angle: 0.0,
            angle_speed: 0.0,
        };
        sim.step(&def, 0.5);
        assert!(!sim.particles[0].alive(), "age 0.5 ≥ life 0.4 must die");
    }

    #[test]
    fn gravity_accelerates_upward() {
        let def = flames_def();
        let mut sim = ParticleSim::new(&def, 7);
        sim.particles[0] = Particle {
            age: 0.0,
            life: 10.0,
            pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            size: 16.0,
            angle: 0.0,
            angle_speed: 0.0,
        };
        sim.step(&def, 0.1);
        // v = g × dt = 112.5 × 0.1 = 11.25 (+Z, buoyant).
        assert!((sim.particles[0].vel.z - 11.25).abs() < 1e-4);
        assert!(sim.particles[0].pos.z > 0.0);
    }

    #[test]
    fn gate_respects_active_keys() {
        let def = flames_def();
        assert!(def.emitter_active(0.0));
        assert!(def.emitter_active(3.0));
        // The (3.3333, false) key only closes the gate AT
        // the cycle boundary — active for the whole cycle.
        let mut closed = flames_def();
        closed.active_keys = Some(vec![(0.0, true), (1.0, false), (2.0, true)]);
        assert!(closed.emitter_active(0.5));
        assert!(!closed.emitter_active(1.5));
        assert!(closed.emitter_active(2.5));
    }

    #[test]
    fn colour_arc_endpoints() {
        let def = flames_def();
        let start = def.colour_at(0.0);
        assert_eq!(start[3], 0.0, "born transparent");
        let end = def.colour_at(1.0);
        assert_eq!(end[3], 0.0, "dies transparent");
        let mid = def.colour_at(0.5);
        assert!(mid[3] > 0.9, "mid-life near peak alpha, got {}", mid[3]);
    }

    #[test]
    fn scale_curve_interpolates() {
        let def = flames_def();
        assert_eq!(def.scale_at(0.0), 1.0);
        assert_eq!(def.scale_at(1.0), 0.5);
        assert!((def.scale_at(0.5) - 0.75).abs() < 1e-6);
    }
}
