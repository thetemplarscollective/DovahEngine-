//! First-person controller (windowed mode only).
//!
//! Mouse look + WASD movement with gravity, clamped to the room
//! bounds. The player walks on the floor ([`FloorGrid` heights
//! from the real meshes), jumps with Space / the jump button, and
//! sprints with Shift / the sprint button while stamina lasts.
//! Walls and furniture block horizontally ([`ObstacleGrid`]:
//! steep collision triangles + primitive footprints from the
//! game's own Havok data); the room-bounds clamp is the outer
//! wall. Controls: WASD move, Space jump, Shift sprint, Esc
//! release the mouse, click to grab it again.
//!
//! M8: the same systems also read [`TouchInputState`] when the
//! touch plugin provides it (Android only) — joystick move,
//! drag-to-look, jump/sprint buttons. On desktop the resource is
//! absent and the `Option<Res<..>>` reads are `None`.
//!
//! M8.1: gravity + grounded walking replaced the M6/M8 fly mode
//! (Dylan: movement felt floaty, no-clip-like). Jump is a real
//! jump now (upward velocity, gravity brings you back down); the
//! old ascend/descend keys are gone.
//!
//! M15: a closed door blocks passage — movement that would carry
//! the player through a closed door's plane is cancelled (see
//! [`doors::door_blocks_move`]). USE (E / the USE button) toggles
//! the nearest door; that lives in [`doors::door_use`].
//!
//! §165 movement slice 1: the player is a capsule (a disc of
//! [`PLAYER_RADIUS`]) moved by [`sweep_horizontal`] — substeps
//! capped at [`MAX_SUBSTEP`] so a one-cell-thick obstacle cannot
//! be tunnelled at any speed, each axis resolved separately so a
//! blocked axis never cancels the other (wall sliding) and never
//! touches the vertical state (the pre-slice code restored
//! position AND vy/grounded on any block). Speeds come from
//! Skyrim's MOVT records ([`RUN_SPEEDS`] / [`SPRINT_SPEEDS`]),
//! replacing the unsourced 4.0 m/s flat / ×3 sprint. The whole
//! per-frame update is the pure [`move_player_frame`], unit-
//! tested against synthetic grids. Slice 2a (§183 D2) added
//! the acceleration ramp ([`approach_velocity`]); slice 2b
//! added slope handling ([`ground_normal`] /
//! [`slope_adjusted_disp`] / the downhill stride snap) inside
//! [`move_player_frame`]. Slice 2c added water interaction:
//! wading on the ground path, swimming on [`SWIM_SPEEDS`]
//! with the float-line vertical ([`swim_vertical`]) once the
//! waterline reaches the chest.

use crate::collision::ObstacleGrid;
use crate::scene::{FloorGrid, Player, RoomBounds, TerrainHeights, WaterLevels};
use crate::touch::TouchInputState;
use bevy::app::{App, Plugin, Startup, Update};
use bevy::ecs::prelude::*;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseMotion;
use bevy::input::ButtonInput;
use bevy::math::Vec3;
use bevy::prelude::in_state;
use bevy::time::Time;
use bevy::transform::components::Transform;
use bevy::window::{CursorGrabMode, CursorOptions, Window};

/// Gravity, m/s^2. Stronger than Earth's 9.8 for a snappy game
/// feel (Skyrim's own gravity is similarly game-tuned).
pub const GRAVITY: f32 = 22.0;
/// Jump impulse, m/s. Reaches ~1.1 m (`v^2 / 2g`), about a
/// Skyrim jump.
pub const JUMP_VELOCITY: f32 = 7.0;
/// Camera height above the feet, in metres. The player entity's
/// translation is the eye; the feet are this far below it.
pub const EYE_HEIGHT: f32 = 1.7;
/// Largest rise the player steps up without jumping — stair
/// treads are ~0.26 m, so this climbs stairs and door sills while
/// keeping tables and counters unclimbable. It is also the bottom
/// of the obstacle band ([`ObstacleGrid::blocked`]): an obstacle
/// shorter than this never blocks, so a surface you can step
/// onto never blocks you and a surface that blocks you is never
/// steppable.
///
/// Measured, not guessed (collision_design probe, 2026-11-16):
/// the inn porch's collision steps rise 0.26 m each (base plate
/// to top landing, 7 treads), while the lowest furniture seat is
/// 0.42 m (bench) / 0.43 m (chair) — 0.3 sits between them with
/// room on both sides. (The earlier 0.52 m figure was a
/// VISUAL-mesh rasterization artifact: the 1 m cells merged
/// pairs of treads. The collision mesh, which the FloorGrid now
/// uses when present, has the true 0.26 m treads.)
pub const STEP_HEIGHT: f32 = 0.3;
/// The player's height, in metres — the top of the obstacle band
/// ([`ObstacleGrid::blocked`]): a beam above this passes over
/// the head, a beam below it blocks. Same as the eye height:
/// the head is at the eye for this purpose.
pub const PLAYER_HEIGHT: f32 = 1.7;
/// The player capsule's radius, in metres. Skyrim's character
/// controller is a capsule of the ~0.35 m radius class (Church's
/// movement register §3.4); the horizontal block test is a disc
/// of this radius ([`ObstacleGrid::circle_penetration`]), not a
/// point, so the eye can no longer be brought flush into a wall
/// plane. Doorway clearance at this radius is covered by the
/// movement tests (a 1.0 m and a 0.9 m gap both pass).
pub const PLAYER_RADIUS: f32 = 0.35;
/// Largest horizontal distance one movement substep may cover:
/// half an obstacle cell (0.25 m). Consecutive disc positions
/// overlap heavily, so the thinnest obstacle the grid can hold
/// (one cell) can never be jumped between samples — the swept-
/// movement guarantee, at any frame rate and speed.
pub const MAX_SUBSTEP: f32 = 0.125;
/// Stamina scale (0–100, like the bar).
pub const STAMINA_MAX: f32 = 100.0;
/// Stamina drained per second of sprinting (10 s of sprint).
pub const STAMINA_DRAIN_PER_SEC: f32 = 10.0;
/// Stamina regained per second while not sprinting.
pub const STAMINA_REGEN_PER_SEC: f32 = 12.0;

/// Vertical physics state, kept on the player entity.
#[derive(Component, Default)]
pub struct PlayerPhysics {
    /// Vertical velocity, m/s (positive up).
    pub vy: f32,
    /// On the ground (feet at the floor height).
    pub grounded: bool,
    /// Ground-plane velocity, m/s (slice 2a): the
    /// acceleration step's state — [`approach_velocity`]
    /// walks it toward the frame's wish velocity, and the
    /// frame's displacement is `vel * dt`. Zero on spawn
    /// (the component is built with `Default`).
    pub vel: Vec3,
    /// Swimming (slice 2c): the last frame's swim state,
    /// written by [`move_player_frame`] each frame.
    /// `keyboard_move` reads it (one frame behind the
    /// authoritative in-frame test) to select
    /// [`SWIM_SPEEDS`]; false on spawn.
    pub swimming: bool,
}

/// Stamina (0–[`STAMINA_MAX`]): drains while sprinting, regens
/// otherwise. The touch UI reads it for the stamina bar (M8.1).
#[derive(Resource)]
pub struct Stamina {
    pub value: f32,
}

impl Default for Stamina {
    fn default() -> Self {
        Stamina { value: STAMINA_MAX }
    }
}

/// One stamina step: drain while sprinting, regen otherwise.
/// Pure — unit-tested without a Bevy app.
pub fn step_stamina(value: f32, sprinting: bool, dt: f32) -> f32 {
    if sprinting {
        (value - STAMINA_DRAIN_PER_SEC * dt).max(0.0)
    } else {
        (value + STAMINA_REGEN_PER_SEC * dt).min(STAMINA_MAX)
    }
}

/// One vertical-physics step for the *feet* position: apply a jump
/// impulse (grounded only), integrate gravity, land on the ground.
/// Returns `(new_feet_y, new_vy, grounded)`. Pure — unit-tested
/// without a Bevy app. The caller supplies `ground`, the floor
/// height under the player (already step-adjusted for walking).
pub fn step_vertical(
    feet_y: f32,
    vy: f32,
    grounded: bool,
    jump_pressed: bool,
    dt: f32,
    ground: f32,
) -> (f32, f32, bool) {
    let mut vy = vy;
    let mut grounded = grounded;
    if grounded && jump_pressed {
        vy = JUMP_VELOCITY;
        grounded = false;
    }
    vy -= GRAVITY * dt;
    let mut y = feet_y + vy * dt;
    if y <= ground {
        y = ground;
        vy = 0.0;
        grounded = true;
    }
    (y, vy, grounded)
}

/// One vertical step while swimming (slice 2c), for the
/// feet position: the float line `target` (water level −
/// [`SWIM_WATERLINE`], clamped to the bed) acts as the
/// water's surface. Two regimes:
///
/// - **Ballistic** — a hop off the surface, or a fall
///   into the water being arrested at the line: the
///   ordinary [`step_vertical`] against the line as its
///   ground. The hop uses the land [`JUMP_VELOCITY`]
///   unmultiplied — GMST `fJumpSwimmingMult` (2.0)
///   exists, but it multiplies a base water-jump velocity
///   the records do not carry, so applying it to the land
///   impulse would invent the base it scales. Recorded
///   here as a labelled open item, not silently resolved.
/// - **Buoyancy** — otherwise the feet approach the line
///   at [`SWIM_FLOAT_SPEED`]: stepping into deep water
///   sinks to the line, a submerged position rises to
///   it, and the line then holds exactly.
///
/// A jump pressed while submerged (not at the line) is
/// ignored — there is nothing to push off. Pure —
/// unit-tested via [`move_player_frame`].
fn swim_vertical(feet: f32, vy: f32, jump_pressed: bool, dt: f32, target: f32) -> (f32, f32) {
    if vy != 0.0 || (jump_pressed && (feet - target).abs() <= 0.05) {
        let at_surface = vy == 0.0;
        let (y, v, landed) = step_vertical(feet, vy, at_surface, jump_pressed, dt, target);
        (y, if landed { 0.0 } else { v })
    } else {
        let delta = target - feet;
        let max_step = SWIM_FLOAT_SPEED * dt.max(0.0);
        (feet + delta.clamp(-max_step, max_step), 0.0)
    }
}

/// One movement type's top speeds, m/s: forward, backpedal,
/// strafe. Sourced from the MOVT records — see [`RUN_SPEEDS`]
/// and [`SPRINT_SPEEDS`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveSpeeds {
    pub forward: f32,
    pub back: f32,
    pub strafe: f32,
}

/// Run speeds: MOVT `NPC_Default_MT` (form 0x0003580d),
/// SPED run entries in the record's (Left, Right, Forward,
/// Back) order — 370, 370, 370, 205.25 units/s, ÷ 70 units
/// per metre. Measured from Skyrim.esm (Church's register
/// §3.1; Cortana's movt_sped_probe, §165 — the probe reads
/// the exact floats: back is 205.25, not a round 205). This
/// is the speed Skyrim actually travels at — the old
/// unsourced 4.0 m/s flat was ~24% slow.
pub const RUN_SPEEDS: MoveSpeeds = MoveSpeeds {
    forward: 370.0 / 70.0,
    back: 205.25 / 70.0,
    strafe: 370.0 / 70.0,
};

/// Sprint speeds: MOVT `NPC_Sprinting_MT` (form 0x00034d9c),
/// SPED — forward 500, back 270.84 units/s ÷ 70 (both the
/// walk and run slots carry these values). Replaces the old
/// sprint = run × 3 (12.0 m/s, ~68% faster than Skyrim's
/// sprint). STRAFE is 0 — the record's own Left/Right entries
/// (SPED[1]/SPED[3] = 0 in both slots): while the sprint
/// movement type is active there is no lateral sprint
/// velocity in the game's data. Church's sprint-strafe ruling
/// (§168, docs/riverwood-sprint-strafe-church-ruling.md): the
/// 107-MOVT census shows every sprint record zeroing
/// Left/Right, zero is the corpus's deliberate "no movement
/// this way" idiom, and the GMST sprint settings are
/// stamina-only — the earlier cross-record fallback to
/// `NPC_Default_MT`'s run strafe (370) was NOT the game's
/// behaviour and is removed. The records fix the lateral CAP;
/// how a diagonal input's forward projection is weighted
/// under this cap is the input-blend equation's open
/// question, not settled by this constant.
pub const SPRINT_SPEEDS: MoveSpeeds = MoveSpeeds {
    forward: 500.0 / 70.0,
    back: 270.84 / 70.0,
    strafe: 0.0,
};

/// Swim speeds (slice 2c): MOVT `NPC_Swimming_MT` (form
/// 0x00036d42), SPED — byte-identical to `NPC_Default_MT`'s
/// table (forward 370, back 205.25, strafe 370 units/s
/// ÷ 70; Cortana's movt_sped_probe, §183 2c census). The
/// swim table is therefore numerically the run table —
/// that is the record's content, not a tuning choice: any
/// additional in-water slowdown would be invented, and
/// none is applied. The record has no separate sprint
/// slot, so sprint input while swimming selects this
/// table unchanged (see `keyboard_move`).
pub const SWIM_SPEEDS: MoveSpeeds = MoveSpeeds {
    forward: 370.0 / 70.0,
    back: 205.25 / 70.0,
    strafe: 370.0 / 70.0,
};

/// Waterline height above the feet at which the player
/// floats instead of wading, in metres (slice 2c).
/// **Implementation decision:** no record carries a swim
/// depth; 1.2 m is chest height on the 1.7 m figure —
/// below it the player wades on the bed with ground
/// movement, at or above it the body floats with the
/// waterline held here ([`swim_vertical`]).
pub const SWIM_WATERLINE: f32 = 1.2;

/// Rate at which a swimming player sinks / rises toward
/// the float line, m/s (slice 2c). **Implementation
/// decision** — the buoyancy curve has no authored data;
/// a bounded linear approach is the simplest honest
/// shape: entering deep water settles to the surface in
/// well under a second, and a submerged start rises at
/// the same rate.
pub const SWIM_FLOAT_SPEED: f32 = 1.5;

/// Horizontal velocity (m/s) for a movement wish, from a
/// [`MoveSpeeds`] table. `fwd`/`rgt` are the camera's unit
/// ground-plane axes; `wish` is the raw input vector built
/// from them (keyboard: components of ±1; joystick: the
/// deflection vector). The wish's direction is blended
/// through the table on an ellipse in facing space: the pure
/// directions return exactly the table values (run forward
/// 5.29, backpedal 2.93, strafe 5.29; sprint 7.14 / 3.87 /
/// 0), and a diagonal is no faster than its components'
/// ellipse — diagonal-forward runs at 5.29, not 5.29·√2.
/// `analog` scales the result for joystick deflection
/// (keyboard passes 1.0). Pure — unit-tested.
///
/// Zero-cap rule (§171): a movement cap of ZERO removes that
/// axis from the blend entirely — its ellipse term is dropped
/// and the wish's component on that axis is discarded. This
/// defines only the degenerate case the records force (the
/// Sprinting record's lateral cap is 0): pure-forward sprint
/// returns the forward cap exactly, a pure-lateral sprint
/// wish returns zero, and a diagonal sprint proceeds on its
/// forward component alone. The rule is general — it applies
/// to any axis whose cap is 0, in any table — and the blend's
/// projection weighting for positive caps is unchanged.
pub fn wish_velocity(table: &MoveSpeeds, fwd: Vec3, rgt: Vec3, wish: Vec3, analog: f32) -> Vec3 {
    let wf = wish.dot(fwd);
    let wr = wish.dot(rgt);
    let dir_speed = if wf >= 0.0 { table.forward } else { table.back };
    // §171: discard the wish's component on any zero-cap axis
    // before blending, so no ellipse term ever divides by a
    // zero cap (the shipped formula's (0/0)² NaN on
    // axis-aligned wishes, ∞ → zero velocity off-axis).
    let wf = if dir_speed == 0.0 { 0.0 } else { wf };
    let wr = if table.strafe == 0.0 { 0.0 } else { wr };
    let len = (wf * wf + wr * wr).sqrt();
    if len < 1e-6 {
        return Vec3::ZERO;
    }
    let (uf, ur) = (wf / len, wr / len);
    let mut sum = 0.0;
    if table.strafe != 0.0 {
        sum += (ur / table.strafe).powi(2);
    }
    if dir_speed != 0.0 {
        sum += (uf / dir_speed).powi(2);
    }
    let denom = sum.sqrt();
    (fwd * uf + rgt * ur) * (analog / denom)
}

/// Acceleration rate toward a faster wish velocity, m/s²
/// (slice 2a, §183 D2). **Implementation decision — not
/// record data:** the MOVT records carry no authored
/// linear acceleration for the player movement types.
/// Their only other numeric field, INAM (3×f32), is
/// FLT_MAX-sentinelled (unset) on NPC_Default_MT,
/// NPC_Sprinting_MT and NPC_Swimming_MT alike, and where
/// the corpus sets it (Wolf_Default_MT: 0.7854 ≈ π/4,
/// 100.0; Horse_Sprint_MT: 100.0) the values read as
/// turning parameters, not m/s² (Cortana's INAM census,
/// 2026-11-30: 92 MOVTs in Skyrim.esm, 80 with INAM).
/// The rate is chosen from the engine's observed feel —
/// the player reaches full stride in roughly two-tenths
/// of a second, not instantly and not over a long wind-
/// up: at 30 m/s², run speed (5.29 m/s) arrives in
/// 0.18 s and sprint (7.14 m/s) in 0.24 s. A tunable
/// constant, pending a phone-feel comparison.
pub const MOVE_ACCEL: f32 = 30.0;

/// Deceleration rate toward a slower or zero wish
/// velocity, m/s² (slice 2a). **Implementation decision**
/// — same provenance note as [`MOVE_ACCEL`]. Stopping
/// is a touch snappier than starting, as in the engine:
/// from run speed the player halts in 5.29 / 45 ≈
/// 0.12 s.
pub const MOVE_DECEL: f32 = 45.0;

/// One acceleration step (slice 2a): walk `current`
/// toward `target` by at most `rate * dt`, where the
/// rate is [`MOVE_ACCEL`] when the target is faster
/// than the current speed and [`MOVE_DECEL`] when it is
/// slower or zero (turning at equal speed counts as
/// acceleration — it is powered, not a shed). The step
/// lands exactly on the target when it is within reach:
/// no overshoot, no oscillation around the target, and
/// a stop lands on exactly zero. Non-finite input can
/// never poison the state: a non-finite target returns
/// `current`, a non-finite `current` recovers to zero,
/// and a non-positive `dt` changes nothing. Pure —
/// unit-tested.
pub fn approach_velocity(current: Vec3, target: Vec3, dt: f32) -> Vec3 {
    if !current.is_finite() {
        return Vec3::ZERO;
    }
    if !target.is_finite() || !(dt > 0.0) {
        return current;
    }
    let delta = target - current;
    let dist = delta.length();
    if dist < 1e-9 {
        return target;
    }
    let rate = if target.length() > current.length() {
        MOVE_ACCEL
    } else {
        MOVE_DECEL
    };
    let step = rate * dt;
    if dist <= step {
        target
    } else {
        current + delta * (step / dist)
    }
}

/// Steepest ground slope the player walks up, in degrees
/// (slice 2b, §183 D2). **Implementation decision — not
/// record data:** a GMST census of Skyrim.esm finds no
/// slope-angle setting at all; in the real engine the
/// limit is Havok character-controller behaviour, which
/// the records do not carry. 50° sits at the customary
/// end of controller limits and inside the FloorGrid's
/// own stand-on cap (its rasterizer keeps only triangles
/// within 60° of vertical, scene::FloorGrid::add_triangle).
/// At or below the limit, grounded movement is projected
/// onto the ground plane ([`slope_adjusted_disp`]); past
/// it, the ground refuses the displacement's uphill
/// component and passes the rest — a wall you can slide
/// along and descend, never climb.
pub const SLOPE_LIMIT_DEGREES: f32 = 50.0;

/// Largest drop the grounded stride absorbs without going
/// airborne, in metres (slice 2b). **Implementation
/// decision:** a drop no larger than a step up
/// ([`STEP_HEIGHT`]) does not break the stride. Before
/// 2b, walking downhill detached the player into a fall
/// on any slope worth the name: gravity integrates from
/// rest each frame (~6 mm in the first frame), while the
/// ground falls away at speed × slope — 38 mm/frame down
/// a 30° ramp at run speed. The snap keeps the feet on
/// the ground through drops up to this size; a bigger
/// drop — a ledge, a cliff — still falls, exactly as
/// before.
pub const SLOPE_SNAP: f32 = STEP_HEIGHT;

/// Planarity tolerance for one stencil axis (slice 2b):
/// the axis's second difference (centre sample vs the
/// mean of its two neighbours) may reach this fraction
/// of the axis's total rise across the stencil before
/// the axis reads as a break (a step, an edge) rather
/// than a plane. On a true plane the second difference
/// is zero at exact sample points; the FloorGrid's
/// 0.25 m cell quantization perturbs it to at most
/// |2−1|/(2+1) = 1/3 of the rise in the worst alignment,
/// while a single step concentrates its whole rise in
/// one transition (ratio 1). 0.5 separates the two with
/// margin on both sides.
const SLOPE_PLANAR_RATIO: f32 = 0.5;

/// One axis of the ground stencil: the slope
/// (rise / horizontal span) when the three samples lie
/// on a plane, or zero when they read as a break. A
/// break — a step up, a tread edge, a floor boundary —
/// belongs to the step-up and sweep rules of slice 1,
/// not to the slope model: zeroing the axis keeps a
/// 0.26 m tread from masquerading as a 20° ramp to the
/// finite differences, so slice-1 step climbs keep
/// their exact behaviour while genuine ramps engage.
fn stencil_axis_slope(h0: f32, hc: f32, h1: f32, span: f32) -> f32 {
    let rise = h1 - h0;
    if rise.abs() < 1e-6 {
        return 0.0;
    }
    let second = h1 - 2.0 * hc + h0;
    if second.abs() > SLOPE_PLANAR_RATIO * rise.abs() {
        return 0.0;
    }
    rise / span
}

/// The ground's effective unit normal at (x, z) for a
/// player standing at `feet_y` (slice 2b): finite
/// differences of [`ground_at`] over ±[`PLAYER_RADIUS`]
/// in x and z, each axis passed through
/// [`stencil_axis_slope`]'s planarity gate. The stencil
/// probe is `feet_y + PLAYER_HEIGHT`, NOT the step
/// probe: the stencil is a geometric query — on a steep
/// slope the uphill sample stands higher than one step
/// above the feet, and the step probe would clip it to
/// a lower tread and flatten the reading. (The terrain
/// branch of `ground_at` ignores the probe; the mesh
/// floor branch is what needs the headroom.) Flat
/// ground returns exactly `Vec3::Y`; a non-finite
/// sample set fails safe to `Vec3::Y` as well — no
/// slope response beats a NaN normal in the movement
/// path (the slice-1 NaN discipline). Pure — unit-
/// tested against synthetic grids. Note the known
/// heightfield limitation: a staircase whose treads the
/// stencil samples in perfect symmetry reads as its
/// average slope (the samples are affine); real
/// triangle normals would need the collision mesh,
/// which slice 2 does not touch.
pub fn ground_normal(
    grid: Option<&FloorGrid>,
    terrain: Option<&TerrainHeights>,
    bounds: &RoomBounds,
    x: f32,
    z: f32,
    feet_y: f32,
) -> Vec3 {
    let probe = feet_y + PLAYER_HEIGHT;
    let r = PLAYER_RADIUS;
    let hc = ground_at(grid, terrain, bounds, x, z, probe);
    let hx0 = ground_at(grid, terrain, bounds, x - r, z, probe);
    let hx1 = ground_at(grid, terrain, bounds, x + r, z, probe);
    let hz0 = ground_at(grid, terrain, bounds, x, z - r, probe);
    let hz1 = ground_at(grid, terrain, bounds, x, z + r, probe);
    let span = 2.0 * r;
    let n = Vec3::new(
        -stencil_axis_slope(hx0, hc, hx1, span),
        1.0,
        -stencil_axis_slope(hz0, hc, hz1, span),
    );
    if n.is_finite() && n.length_squared() > 0.0 {
        n.normalize()
    } else {
        Vec3::Y
    }
}

/// Slope-adjust one frame's horizontal displacement
/// against the ground `normal` (slice 2b). At or below
/// [`SLOPE_LIMIT_DEGREES`] the displacement is projected
/// onto the ground plane and the horizontal components
/// are kept: travel along the surface runs at wish
/// speed × cos(slope) — uphill slows by the slope's
/// cosine, downhill is the mirror (the vertical step
/// and the stride snap keep the feet on the ground
/// either way), and contour travel is untouched. Past
/// the limit only the uphill component is refused; the
/// tangential and downhill components pass at full
/// rate, so a too-steep slope behaves like the slice-1
/// walls — you slide along it and can always descend.
/// A non-finite or degenerate normal leaves the
/// displacement untouched. Pure — unit-tested.
pub fn slope_adjusted_disp(disp: Vec3, normal: Vec3) -> Vec3 {
    if !normal.is_finite() || normal.length_squared() < 1e-12 {
        return disp;
    }
    let n = normal.normalize();
    let limit_cos = SLOPE_LIMIT_DEGREES.to_radians().cos();
    if n.y >= limit_cos {
        // Project onto the plane, keep the horizontal
        // components (the vertical is the ground step's
        // business, as everywhere in the frame).
        let d = Vec3::new(disp.x, 0.0, disp.z);
        let p = d - n * d.dot(n);
        Vec3::new(p.x, 0.0, p.z)
    } else {
        // Too steep to climb: refuse the uphill component
        // only. The ascent direction is the normal's
        // horizontal tilt, negated.
        let ascent = Vec3::new(-n.x, 0.0, -n.z);
        let len = ascent.length();
        if len < 1e-9 {
            return disp;
        }
        let ascent = ascent / len;
        let uphill = disp.dot(ascent);
        if uphill > 0.0 {
            disp - ascent * uphill
        } else {
            disp
        }
    }
}

/// Swept, axis-separated horizontal movement of the player
/// disc from `from` toward `to` (feet x/z), against the
/// obstacle band `[band_lo, band_hi]`. The displacement is
/// split into substeps of at most [`MAX_SUBSTEP`]; each
/// substep applies its X component, then its Z component,
/// each only when the candidate does not penetrate the band's
/// obstacles DEEPER than the current position does
/// ([`ObstacleGrid::circle_penetration`]). Three properties
/// follow: a blocked axis never cancels the other, so diagonal
/// movement into a wall slides along it at full tangential
/// speed; a one-cell-thick obstacle cannot be tunnelled (the
/// substep cap); and a player already touching a wall can
/// always move away or slide — penetration may shrink or hold,
/// never grow — instead of gluing to the surface. Pure —
/// unit-tested against synthetic grids.
pub fn sweep_horizontal(
    obstacles: &ObstacleGrid,
    from: (f32, f32),
    to: (f32, f32),
    band_lo: f32,
    band_hi: f32,
) -> (f32, f32) {
    let (dx, dz) = (to.0 - from.0, to.1 - from.1);
    let dist = (dx * dx + dz * dz).sqrt();
    if dist < 1e-9 {
        return from;
    }
    let steps = ((dist / MAX_SUBSTEP).ceil() as usize).max(1);
    let (sx, sz) = (dx / steps as f32, dz / steps as f32);
    let (mut x, mut z) = from;
    let mut pen = obstacles.circle_penetration(x, z, PLAYER_RADIUS, band_lo, band_hi);
    // Slack for float noise in the penetration comparison;
    // four orders below the substep, so it cannot tunnel.
    const EPS: f32 = 1e-4;
    for _ in 0..steps {
        let cand = x + sx;
        let p = obstacles.circle_penetration(cand, z, PLAYER_RADIUS, band_lo, band_hi);
        if p <= pen + EPS {
            x = cand;
            pen = p;
        }
        let cand = z + sz;
        let p = obstacles.circle_penetration(x, cand, PLAYER_RADIUS, band_lo, band_hi);
        if p <= pen + EPS {
            z = cand;
            pen = p;
        }
    }
    (x, z)
}

/// The ground height under (x, z) for a probe at `probe`:
/// the mesh floor grid, raised by the terrain height
/// outdoors — the rule `keyboard_move` has always applied,
/// factored out for [`move_player_frame`].
fn ground_at(
    grid: Option<&FloorGrid>,
    terrain: Option<&TerrainHeights>,
    bounds: &RoomBounds,
    x: f32,
    z: f32,
    probe: f32,
) -> f32 {
    let mut ground = match grid {
        Some(grid) => grid.ground_height(x, z, probe),
        None => bounds.floor_y,
    };
    if let Some(terrain) = terrain {
        if let Some(th) = terrain.height_at(x, z) {
            ground = ground.max(th);
        }
    }
    ground
}

/// One frame of player movement (§165 slice 1), pure and
/// unit-tested: the vertical step ([`step_vertical`]) plus the
/// swept horizontal resolution ([`sweep_horizontal`]).
/// `eye` is the current eye position, `(vy, grounded)` the
/// vertical state, `disp` the frame's horizontal displacement
/// (y ignored), `jump_pressed` the edge-triggered jump input.
/// Returns `(new eye position, new vy, new grounded)`.
///
/// Slice 2b (§183 D2) wraps the slice-1 order in slope
/// handling, grounded only: BEFORE the destination is
/// computed, the displacement is slope-adjusted against
/// the ground normal at the CURRENT position
/// ([`ground_normal`] / [`slope_adjusted_disp`] —
/// projection on walkable slopes, uphill refusal past
/// [`SLOPE_LIMIT_DEGREES`]); AFTER the vertical resolution,
/// a stride snap ([`SLOPE_SNAP`]) keeps a grounded player
/// grounded through small drops, so walking downhill no
/// longer detaches into a fall. Airborne frames and flat
/// ground run the slice-1 path exactly.
///
/// Slice 2c adds the water branch: when `water_level`
/// (the surface height at the player's CURRENT position,
/// metres) submerges the player to [`SWIM_WATERLINE`] —
/// or catches a fall / hop already below the surface —
/// the vertical step is [`swim_vertical`] against the
/// float line instead of the ground step, the frame
/// reports `swimming`, and neither the slope adjustment's
/// snap nor the ground re-ground applies. Shallower
/// water is wading: the ground path, untouched. A
/// destination whose bed reads at/above the surface (a
/// dry bank, a bridge deck) also takes the ground path,
/// so banks are climbed by the step-up and refused by
/// the slope limit exactly as on dry land.
///
/// Order: the ground is sampled at the DESTINATION and the
/// vertical step runs first, so the obstacle band uses the
/// feet the player is moving TO (the stair rule — a riser
/// pokes into the band from the tread below, not from the
/// tread above). The horizontal sweep then resolves against
/// that band. If the sweep stopped short of the destination,
/// the vertical step is re-run from the ORIGINAL state
/// against the ground at the RESOLVED position: the player
/// never reached the destination's ground, so a wall at a
/// ledge edge does not drop them into a pit they never
/// entered. Horizontal blocking itself never restores or
/// alters the vertical state — the pre-slice code cancelled
/// position AND vy/grounded on any block, un-landing the
/// player mid-fall against a wall.
#[allow(clippy::too_many_arguments)]
pub fn move_player_frame(
    eye: Vec3,
    vy: f32,
    grounded: bool,
    disp: Vec3,
    jump_pressed: bool,
    dt: f32,
    grid: Option<&FloorGrid>,
    terrain: Option<&TerrainHeights>,
    obstacles: Option<&ObstacleGrid>,
    bounds: &RoomBounds,
    water_level: Option<f32>,
) -> (Vec3, f32, bool, bool) {
    let feet_y = eye.y - EYE_HEIGHT;
    // Step-up probe while grounded, exact feet while airborne
    // (the rule the vertical step has always used).
    let probe = if grounded {
        feet_y + STEP_HEIGHT
    } else {
        feet_y
    };
    // Slice 2b: slope-adjust the displacement while grounded
    // (projection on walkable slopes, uphill refusal past
    // the limit). Airborne frames skip it entirely — a jump
    // or fall crosses slopes at the wish's full rate, and
    // the landing frame re-grounds wherever it lands. The
    // ground's gradient (rise per metre, from the same
    // gated normal) is kept for the stride snap below.
    let mut slope_gradient = Vec3::ZERO;
    let disp = if grounded && (disp.x != 0.0 || disp.z != 0.0) {
        let n = ground_normal(grid, terrain, bounds, eye.x, eye.z, feet_y);
        if n.y > 1e-6 {
            slope_gradient = Vec3::new(-n.x / n.y, 0.0, -n.z / n.y);
        }
        slope_adjusted_disp(disp, n)
    } else {
        disp
    };
    let dest = (eye.x + disp.x, eye.z + disp.z);
    // Slice 2c: does this frame swim? The decision needs
    // the bed at the DESTINATION, probed at the surface
    // (mesh floors above the surface — a bridge deck —
    // are not the bed; terrain reports its true height,
    // so a dry bank reads above the level). A bed at /
    // above the surface means dry footing ahead: the
    // ground path. Otherwise the frame swims when:
    // - the waterline at the CURRENT feet reaches the
    //   chest (wading becomes swimming);
    // - a fall / hop already in progress is below the
    //   surface (the water catches it at the float line
    //   instead of the bed) — the 0.3 m margin keeps a
    //   wading jump in shallow water on the ground path,
    //   its feet never get that far below the surface
    //   while rising;
    // - or the player is in the buoyant state (airborne,
    //   no vertical velocity) with the bed rising above
    //   their feet — the swim-out at a bank: the float
    //   clamp is carrying them up over a submerged ledge,
    //   and dropping to the ground path mid-rise would
    //   strand them below the bank's bed level. The
    //   ground path resumes by itself once the feet
    //   reach the bed (the bed no longer rises above
    //   them) or the bed tops the surface (dry footing).
    let swim = water_level.filter(|w| w.is_finite()).and_then(|wl| {
        let bed = ground_at(grid, terrain, bounds, dest.0, dest.1, wl);
        if bed > wl - 0.05 {
            return None;
        }
        let submerged = wl - feet_y;
        let caught = submerged >= SWIM_WATERLINE
            || (vy != 0.0 && feet_y < wl - 0.3)
            || (!grounded && vy == 0.0 && feet_y < wl && bed > feet_y);
        if caught {
            Some((wl, bed))
        } else {
            None
        }
    });
    let mut swimming = false;
    let (mut new_feet, mut new_vy, mut new_grounded) = if let Some((wl, bed)) = swim {
        swimming = true;
        let target = (wl - SWIM_WATERLINE).max(bed);
        let (f, v) = swim_vertical(feet_y, vy, jump_pressed, dt, target);
        (f, v, false)
    } else {
        let ground = ground_at(grid, terrain, bounds, dest.0, dest.1, probe);
        step_vertical(feet_y, vy, grounded, jump_pressed, dt, ground)
    };
    let (mut rx, mut rz) = dest;
    if let Some(obstacles) = obstacles {
        let band_lo = if new_grounded {
            new_feet + STEP_HEIGHT
        } else {
            new_feet
        };
        let (sx, sz) = sweep_horizontal(
            obstacles,
            (eye.x, eye.z),
            dest,
            band_lo,
            new_feet + PLAYER_HEIGHT,
        );
        rx = sx;
        rz = sz;
        if (rx, rz) != dest {
            // Stopped short or slid off the destination line:
            // re-resolve the vertical where the player
            // actually is, from the original vertical state
            // (the swim float line re-clamps to the bed at
            // the resolved position, as the ground step
            // re-grounds).
            if swimming {
                let wl = swim.map(|(wl, _)| wl).unwrap_or(0.0);
                let bed = ground_at(grid, terrain, bounds, rx, rz, wl);
                let target = (wl - SWIM_WATERLINE).max(bed);
                let (f, v) = swim_vertical(feet_y, vy, jump_pressed, dt, target);
                new_feet = f;
                new_vy = v;
            } else {
                let ground = ground_at(grid, terrain, bounds, rx, rz, probe);
                let (f, v, g) = step_vertical(feet_y, vy, grounded, jump_pressed, dt, ground);
                new_feet = f;
                new_vy = v;
                new_grounded = g;
            }
        }
    }
    // Slice 2b stride snap: a grounded, non-jumping player
    // whose vertical step ended above the ground at the
    // resolved position stays grounded on that ground —
    // walking downhill (or down a stair, or off a sill)
    // does not break the stride into a fall. The conditions
    // keep it narrow, and two of them exist because of a
    // slice-1 property: `step_vertical` PASSES the grounded
    // flag through on frames where the feet end above the
    // ground (it only ever sets it, on landing), so the
    // flag cannot detect a stride detaching — position and
    // incoming velocity are the honest signals. Hence:
    // the frame STARTED grounded with zero vertical
    // velocity (a fall in progress has vy < 0 on entry and
    // never snaps — not even its last 0.3 m), no jump was
    // pressed, the step did not land (feet still above the
    // resolved ground), and the drop from the ORIGINAL
    // feet is within the allowance. The allowance is
    // SLOPE_SNAP plus the drop the ground's own slope
    // predicts for this frame's travel: descending a ramp,
    // the ground falls by gradient × travel, and the
    // rasterized floor reports that fall in 0.25 m cell
    // steps (one cell of gradient is budgeted for the
    // quantization) — the slope continuing is not a ledge.
    // The gradient term is capped at the slope limit's
    // tangent, so descents far past the limit progressively
    // detach into falls instead of gluing down a cliff.
    if grounded && !swimming && !jump_pressed && vy == 0.0 && new_vy <= 0.0 {
        let g = ground_at(grid, terrain, bounds, rx, rz, probe);
        let drop = feet_y - g;
        let travel = Vec3::new(rx - eye.x, 0.0, rz - eye.z).length();
        let grad = slope_gradient
            .length()
            .min(SLOPE_LIMIT_DEGREES.to_radians().tan());
        let allowance = SLOPE_SNAP + grad * (travel + FloorGrid::CELL_SIZE);
        if new_feet > g + 1e-4 && drop > 0.0 && drop <= allowance {
            new_feet = g;
            new_vy = 0.0;
            new_grounded = true;
        }
    }
    // Stay inside the room; the margin is the capsule radius
    // now, so the disc — not just the eye point — stays in.
    let margin = PLAYER_RADIUS;
    let mut out = Vec3::new(rx, new_feet + EYE_HEIGHT, rz);
    out.x = out.x.clamp(bounds.min.x + margin, bounds.max.x - margin);
    out.z = out.z.clamp(bounds.min.z + margin, bounds.max.z - margin);
    out.y = out.y.min(bounds.max.y - margin);
    (out, new_vy, new_grounded, swimming)
}

/// Mouse-look state, kept on the player entity.
#[derive(Component, Default)]
pub struct LookAngles {
    pub yaw: f32,
    pub pitch: f32,
}

impl LookAngles {
    /// Build yaw/pitch from a look direction, matching the YXZ
    /// Euler order used by `mouse_look`.
    pub fn from_forward(forward: Vec3) -> Self {
        let f = forward.normalize();
        LookAngles {
            yaw: (-f.x).atan2(-f.z),
            pitch: f.y.asin(),
        }
    }
}

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Stamina>()
            .init_resource::<crate::anim::OrgnarAnimRig>()
            .add_systems(Startup, grab_mouse)
            .add_systems(Update, (mouse_look, keyboard_move, cursor_toggle).chain())
            // Water flow: the river's UV scroll (water.rs).
            // Registered here — not in lib.rs — because the
            // windowed path adds PlayerPlugin and the
            // screenshot path adds ScreenshotPlugin, which
            // carries the same line: the two registrations
            // together cover both paths.
            .add_systems(
                Update,
                crate::water::animate_water_flow.run_if(in_state(crate::AppState::InGame)),
            )
            .add_systems(
                Update,
                crate::mill::animate_mill_wheel.run_if(in_state(crate::AppState::InGame)),
            )
            .add_systems(
                Update,
                crate::uvanim::animate_uv_scroll.run_if(in_state(crate::AppState::InGame)),
            )
            .add_systems(
                Update,
                crate::emissive_anim::animate_emissive_color
                    .run_if(in_state(crate::AppState::InGame)),
            )
            .add_systems(
                Update,
                crate::sawmill::animate_sawmill_blade.run_if(in_state(crate::AppState::InGame)),
            )
            // NPC animation slice (anim.rs): Orgnar's idle —
            // setup claims his shapes once per cell, then the
            // per-frame skinning runs (chained so a first frame
            // never samples before the claim).
            .add_systems(
                Update,
                (crate::anim::setup_orgnar_anim, crate::anim::animate_orgnar)
                    .chain()
                    .run_if(in_state(crate::AppState::InGame)),
            )
            // Game clock (game_clock.rs): advance the clock,
            // then apply the evaluated exterior colours —
            // chained so a frame never applies a stale time.
            // ScreenshotPlugin carries the same lines for the
            // screenshot path.
            .init_resource::<crate::game_clock::GameClockRes>()
            .add_systems(
                Update,
                (
                    crate::game_clock::advance_game_clock,
                    crate::game_clock::apply_exterior_clock,
                )
                    .chain()
                    .run_if(in_state(crate::AppState::InGame)),
            )
            // Fire step 2 (particles.rs): the particle sim —
            // mirrors ScreenshotPlugin's registration so the
            // windowed path steps the sim too (Ultron §191
            // flag 2, closed on the slice-2 landing at his
            // request rather than resolved into his files).
            .add_systems(
                Update,
                crate::particles::simulate_particles
                    .run_if(in_state(crate::AppState::InGame)),
            );
    }
}

fn grab_mouse(mut cursors: Query<&mut CursorOptions, With<Window>>) {
    if let Ok(mut cursor) = cursors.single_mut() {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

fn cursor_toggle(
    input: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<bevy::input::mouse::MouseButton>>,
    mut cursors: Query<&mut CursorOptions, With<Window>>,
) {
    let Ok(mut cursor) = cursors.single_mut() else {
        return;
    };
    if input.just_pressed(KeyCode::Escape) {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    } else if mouse.just_pressed(bevy::input::mouse::MouseButton::Left)
        && cursor.grab_mode == CursorGrabMode::None
    {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

/// Mouse look + touch drag-to-look. Public so the touch plugin
/// can order its tracking system before it (M8).
#[allow(clippy::too_many_arguments)]
pub fn mouse_look(
    mut motion: MessageReader<MouseMotion>,
    touch: Option<Res<TouchInputState>>,
    // M17: the inventory open means the mouse is for the UI, not
    // the camera. Optional — the plugin may not be registered
    // (the unit tests' minimal app has no inventory).
    inventory_open: Option<Res<crate::inventory::InventoryOpen>>,
    // M18: same for dialogue — the mouse picks topics, not the
    // camera.
    dialogue_open: Option<Res<crate::dialogue::DialogueOpen>>,
    // UI milestone 1: same for the pause screen — and the
    // settings (sensitivity + invert Y) that mouse look reads.
    pause_open: Option<Res<crate::pause::PauseOpen>>,
    // UI milestone 2: same for the character menu.
    character_open: Option<Res<crate::character::CharacterMenuOpen>>,
    settings: Option<Res<crate::pause::GameSettings>>,
    mut query: Query<(&mut Transform, &mut LookAngles), With<Player>>,
) {
    if inventory_open.map(|o| o.0).unwrap_or(false)
        || dialogue_open.map(|o| o.0).unwrap_or(false)
        || pause_open.map(|o| o.0).unwrap_or(false)
        || character_open.map(|o| o.0).unwrap_or(false)
    {
        // Drain the motion queue so a backlog does not spin the
        // camera when the menu closes.
        for _ in motion.read() {}
        return;
    }
    let Ok((mut transform, mut angles)) = query.single_mut() else {
        return;
    };
    // Base sensitivity 0.0025 rad/px, scaled by the pause
    // screen's Look Sensitivity stepper (default 100%) and
    // flipped by Invert Y.
    let (sensitivity, invert_y) = match &settings {
        Some(s) => (0.0025 * s.sensitivity.multiplier(), s.invert_y),
        None => (0.0025, false),
    };
    let pitch_sign = if invert_y { 1.0 } else { -1.0 };
    for event in motion.read() {
        angles.yaw -= event.delta.x * sensitivity;
        angles.pitch = (angles.pitch + pitch_sign * event.delta.y * sensitivity).clamp(-1.5, 1.5);
    }
    // M8: touch drag deltas are the same units and sign as mouse
    // motion, so they feed the same angles.
    if let Some(touch) = touch {
        angles.yaw -= touch.look_delta.x * sensitivity;
        angles.pitch =
            (angles.pitch + pitch_sign * touch.look_delta.y * sensitivity).clamp(-1.5, 1.5);
    }
    let rotation =
        bevy::math::Quat::from_euler(bevy::math::EulerRot::YXZ, angles.yaw, angles.pitch, 0.0);
    if transform.rotation != rotation {
        transform.rotation = rotation;
    }
}

/// Keyboard + touch movement, gravity, jumping, and stamina.
/// Public so the touch plugin can order its tracking system
/// before it (M8).
///
/// Horizontal movement is WASD + joystick at the MOVT speeds
/// ([`wish_velocity`]); the frame itself — vertical step,
/// capsule sweep, wall sliding — is [`move_player_frame`]
/// (§165 slice 1). Vertical movement is M8.1 gravity: the feet
/// fall to the [`FloorGrid`] height under the player, Space /
/// the jump button is a real jump (edge-triggered, grounded
/// only), and there is no ascend or descend any more. Stamina
/// drains while sprinting and regens otherwise; an empty bar
/// means no sprint.
// Bevy systems take their inputs as parameters by design; the
// count is the dependency list, not a smell to refactor away.
#[allow(clippy::too_many_arguments)]
pub fn keyboard_move(
    time: Res<Time>,
    input: Res<ButtonInput<KeyCode>>,
    touch: Option<Res<TouchInputState>>,
    // v0.2.2: `RoomBounds` is inserted only when the worker thread
    // delivers the cell data — it does NOT exist during the
    // Loading state. As a required `Res` this was the v0.2.0/v0.2.1
    // instant crash on Dylan's phone: Bevy treats a missing
    // required resource as a validation failure and its default
    // error handler panics, which android-activity turns into
    // SIGABRT before the first frame. Optional, like the
    // `FloorGrid` next to it: no bounds, no movement yet.
    bounds: Option<Res<RoomBounds>>,
    grid: Option<Res<FloorGrid>>,
    // Per-object collision: steep collision triangles +
    // footprints. Absent before the first scene spawns (the same
    // pattern as the FloorGrid next to it): no grid, no blocking.
    obstacles: Option<Res<ObstacleGrid>>,
    // M9: terrain heights exist only outdoors. The ground under
    // the player is the higher of the mesh floor (bridge, roof,
    // porch) and the terrain — the same rule the grid already
    // applies between mesh tops.
    terrain: Option<Res<TerrainHeights>>,
    // Slice 2c: water surface levels, inserted only for
    // exterior scenes that have water. Absent indoors / on
    // dry exteriors: no water, no swimming (the same
    // optional-resource pattern as the grids above — never
    // a required Res, per the v0.2.2 lesson).
    water: Option<Res<WaterLevels>>,
    // M15: swinging doors, for the closed-door block. Absent
    // before the first scene spawns.
    doors: Option<Res<crate::doors::Doors>>,
    // M17: the inventory open freezes the player (Skyrim pauses
    // the world on the menu). Optional — the plugin may not be
    // registered.
    inventory_open: Option<Res<crate::inventory::InventoryOpen>>,
    // M18: same for dialogue — the player stands still while
    // talking.
    dialogue_open: Option<Res<crate::dialogue::DialogueOpen>>,
    // UI milestone 1: same for the pause screen — Skyrim pauses
    // the world on the menu.
    pause_open: Option<Res<crate::pause::PauseOpen>>,
    // UI milestone 2: same for the character menu.
    character_open: Option<Res<crate::character::CharacterMenuOpen>>,
    mut stamina: ResMut<Stamina>,
    mut query: Query<(&mut Transform, &mut PlayerPhysics), With<Player>>,
) {
    if inventory_open.map(|o| o.0).unwrap_or(false)
        || dialogue_open.map(|o| o.0).unwrap_or(false)
        || pause_open.map(|o| o.0).unwrap_or(false)
        || character_open.map(|o| o.0).unwrap_or(false)
    {
        return;
    }
    let Ok((mut transform, mut physics)) = query.single_mut() else {
        return;
    };
    let Some(bounds) = bounds else {
        return;
    };
    let dt = time.delta_secs();

    // --- horizontal wish (camera-relative, ground plane) ---
    // The forward/right vectors are flattened to the ground plane
    // first: looking up or down must not send the player flying
    // (the old fly mode used the full forward vector).
    let forward = transform.forward();
    let right = transform.right();
    let fwd = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
    let rgt = Vec3::new(right.x, 0.0, right.z).normalize_or_zero();
    let mut wish = Vec3::ZERO;
    let mut keyboard_moving = false;
    if input.pressed(KeyCode::KeyW) {
        wish += fwd;
        keyboard_moving = true;
    }
    if input.pressed(KeyCode::KeyS) {
        wish -= fwd;
        keyboard_moving = true;
    }
    if input.pressed(KeyCode::KeyD) {
        wish += rgt;
        keyboard_moving = true;
    }
    if input.pressed(KeyCode::KeyA) {
        wish -= rgt;
        keyboard_moving = true;
    }
    let mut touch_speed = 1.0f32;
    let mut touch_sprint = false;
    if let Some(ref touch) = touch {
        if touch.move_vec != bevy::math::Vec2::ZERO {
            // Joystick: analog — a half-deflected stick moves at
            // half speed.
            wish += fwd * touch.move_vec.y + rgt * touch.move_vec.x;
            touch_speed = touch.move_vec.length().clamp(0.0, 1.0);
        }
        touch_sprint = touch.sprint;
    }
    let moving = wish != Vec3::ZERO;

    // --- sprint + stamina ---
    let want_sprint =
        input.pressed(KeyCode::ShiftLeft) || input.pressed(KeyCode::ShiftRight) || touch_sprint;
    // Slice 2c: no sprint while swimming — the Swimming
    // record has no sprint slot, so the input neither
    // selects a faster table nor drains stamina there.
    let sprinting = want_sprint && moving && stamina.value > 0.0 && !physics.swimming;
    stamina.value = step_stamina(stamina.value, sprinting, dt);
    // Keyboard input is digital (full speed); a lone joystick is
    // analog, so its deflection sets the speed.
    let analog = if keyboard_moving { 1.0 } else { touch_speed };
    // §165: the frame's wish velocity at Skyrim's MOVT speeds,
    // direction-blended (RUN_SPEEDS / SPRINT_SPEEDS via
    // wish_velocity) — replacing the old 4.0 m/s flat, ×3 sprint.
    // Slice 2a (§183 D2): the wish velocity is the TARGET, not
    // the displacement — the player's ground-plane velocity
    // approaches it through approach_velocity (acceleration /
    // deceleration), and the frame moves at the approached
    // velocity. Slice 1's wish_velocity is unchanged; the ramp
    // wraps it.
    // Slice 2c: while swimming (last frame's state), the
    // wish runs on SWIM_SPEEDS — numerically the run table,
    // per the record, but a distinct selection: sprint
    // cannot raise it and the ramp wraps it the same way.
    let table = if physics.swimming {
        &SWIM_SPEEDS
    } else if sprinting {
        &SPRINT_SPEEDS
    } else {
        &RUN_SPEEDS
    };
    let target_vel = if moving {
        wish_velocity(table, fwd, rgt, wish, analog)
    } else {
        Vec3::ZERO
    };
    physics.vel = approach_velocity(physics.vel, target_vel, dt);
    let mut disp = physics.vel * dt;

    // M15: a closed door blocks passage — a move whose segment
    // crosses a closed door's plane is cancelled (horizontal
    // only; the vertical step inside move_player_frame is
    // untouched). The feet height is the CURRENT feet: the
    // vertical step has not run yet.
    if let Some(doors) = &doors {
        let feet_y = transform.translation.y - EYE_HEIGHT;
        let current_feet = Vec3::new(transform.translation.x, feet_y, transform.translation.z);
        let next_feet = Vec3::new(current_feet.x + disp.x, feet_y, current_feet.z + disp.z);
        for door in doors.doors.values() {
            if crate::doors::door_blocks_move(door, current_feet, next_feet) {
                disp = Vec3::ZERO;
                break;
            }
        }
    }

    // --- the frame: vertical step + capsule sweep (§165) ---
    let jump_pressed = input.just_pressed(KeyCode::Space)
        || touch.as_deref().map(|t| t.jump_pressed).unwrap_or(false);
    // Slice 2c: the water surface at the player's current
    // position (None away from water) — the frame decides
    // wading vs swimming from it.
    let water_level = water
        .as_deref()
        .and_then(|w| w.level_at(transform.translation.x, transform.translation.z));
    let (next, new_vy, new_grounded, new_swimming) = move_player_frame(
        transform.translation,
        physics.vy,
        physics.grounded,
        disp,
        jump_pressed,
        dt,
        grid.as_deref(),
        terrain.as_deref(),
        obstacles.as_deref(),
        &bounds,
        water_level,
    );
    physics.vy = new_vy;
    physics.grounded = new_grounded;
    physics.swimming = new_swimming;
    if transform.translation != next {
        transform.translation = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fall_lands_on_the_ground() {
        // Feet 2 m up, no jump: falls and lands exactly on the
        // ground, grounded, no residual velocity.
        let (mut y, mut vy, mut grounded) = (2.0, 0.0, false);
        for _ in 0..120 {
            let step = step_vertical(y, vy, grounded, false, 1.0 / 60.0, 0.0);
            (y, vy, grounded) = step;
            if grounded {
                break;
            }
        }
        assert!(grounded);
        assert_eq!(y, 0.0);
        assert_eq!(vy, 0.0);
    }

    #[test]
    fn jump_rises_then_lands_back() {
        // Grounded jump: rises ~1.1 m, comes back down, lands.
        let (mut y, mut vy, mut grounded) = (0.0, 0.0, true);
        let mut peak = 0.0f32;
        let mut jump_used = false;
        for _ in 0..240 {
            let press = !jump_used;
            jump_used = true;
            let step = step_vertical(y, vy, grounded, press, 1.0 / 60.0, 0.0);
            (y, vy, grounded) = step;
            peak = peak.max(y);
            if grounded && jump_used && y == 0.0 && vy == 0.0 {
                break;
            }
        }
        // v^2/2g = 49/44 = 1.11 m, minus one frame of gravity.
        assert!(peak > 1.0 && peak < 1.15, "peak {peak}");
        assert!(grounded);
        assert_eq!(y, 0.0);
    }

    #[test]
    fn jump_does_nothing_mid_air() {
        // Pressing jump while airborne changes nothing (no
        // double-jump): same fall as without the press.
        let (y1, vy1, g1) = step_vertical(2.0, 0.0, false, true, 1.0 / 60.0, 0.0);
        let (y2, vy2, g2) = step_vertical(2.0, 0.0, false, false, 1.0 / 60.0, 0.0);
        assert_eq!((y1, vy1, g1), (y2, vy2, g2));
    }

    #[test]
    fn grounded_without_jump_stays_put() {
        // Standing on the ground, no input: no sinking, no bounce.
        let (y, vy, grounded) = step_vertical(0.0, 0.0, true, false, 1.0 / 60.0, 0.0);
        assert_eq!((y, vy, grounded), (0.0, 0.0, true));
    }

    /// v0.2.2 regression test: the player plugin must run while
    /// `RoomBounds` does not exist yet. The M8.1 loading screen
    /// inserts `RoomBounds` only when the worker thread delivers
    /// the cell data, but `keyboard_move` required `Res<RoomBounds>`
    /// from the first Update tick — Bevy treats a missing required
    /// resource as a validation failure and (default error handler)
    /// panics, which android-activity turns into SIGABRT before
    /// the first frame. That was the v0.2.0/v0.2.1 instant crash on
    /// Dylan's phone: the message screen (no PlayerPlugin) ran
    /// fine, the main app died immediately. Two updates with no
    /// `RoomBounds` and no player entity must not panic.
    #[test]
    fn player_plugin_runs_without_room_bounds() {
        use bevy::app::App;
        use bevy::input::mouse::MouseMotion;
        let mut app = App::new();
        app.add_plugins(bevy::MinimalPlugins)
            .add_plugins(bevy::input::InputPlugin)
            .add_message::<MouseMotion>()
            .add_plugins(PlayerPlugin);
        // No RoomBounds resource, no Player entity: the loading
        // state. Must not panic.
        app.update();
        app.update();
    }

    // ---- §165 movement slice 1 battery ----

    fn test_bounds() -> RoomBounds {
        RoomBounds {
            min: Vec3::new(-10.0, 0.0, -10.0),
            max: Vec3::new(10.0, 5.0, 10.0),
            floor_y: 0.0,
        }
    }

    /// A full-height wall band across z ∈ [1.0, 1.25] (one
    /// obstacle cell thick — the thinnest the grid can hold).
    fn wall_grid() -> ObstacleGrid {
        let mut grid = ObstacleGrid::new(&test_bounds());
        grid.add_footprint(-10.0, 10.0, 1.0, 1.25, 0.0, 2.0);
        grid
    }

    #[test]
    fn speeds_come_from_the_movt_table() {
        let fwd = Vec3::new(0.0, 0.0, -1.0);
        let rgt = Vec3::new(1.0, 0.0, 0.0);
        let mag = |v: Vec3| v.length();
        // Pure directions return the table values exactly
        // (NPC_Default_MT run 370/205.25/370 units/s ÷ 70).
        assert!((mag(wish_velocity(&RUN_SPEEDS, fwd, rgt, fwd, 1.0)) - 370.0 / 70.0).abs() < 0.01);
        assert!(
            (mag(wish_velocity(&RUN_SPEEDS, fwd, rgt, -fwd, 1.0)) - 205.25 / 70.0).abs() < 0.01
        );
        assert!((mag(wish_velocity(&RUN_SPEEDS, fwd, rgt, rgt, 1.0)) - 370.0 / 70.0).abs() < 0.01);
        // Sprint (NPC_Sprinting_MT 500/270.84; strafe is the
        // record's own Left/Right, 0 — Church's sprint-strafe
        // ruling, §168: no lateral sprint velocity exists in
        // the data; the old Default-MT 370 fallback was not
        // the game's behaviour).
        assert!(
            (mag(wish_velocity(&SPRINT_SPEEDS, fwd, rgt, fwd, 1.0)) - 500.0 / 70.0).abs() < 0.01
        );
        assert!(
            (mag(wish_velocity(&SPRINT_SPEEDS, fwd, rgt, -fwd, 1.0)) - 270.84 / 70.0).abs() < 0.01
        );
        assert!(mag(wish_velocity(&SPRINT_SPEEDS, fwd, rgt, rgt, 1.0)) < 0.01);
        // Diagonal-forward is NOT faster than forward (the
        // ellipse blend): 5.29, not 5.29·√2 ≈ 7.48.
        let diag = wish_velocity(&RUN_SPEEDS, fwd, rgt, fwd + rgt, 1.0);
        assert!(
            (diag.length() - 370.0 / 70.0).abs() < 0.01,
            "diag {}",
            diag.length()
        );
        // Diagonal back-strafe sits on the back/strafe ellipse:
        // between the two pure values, below the strafe value.
        let back_diag = wish_velocity(&RUN_SPEEDS, fwd, rgt, -fwd + rgt, 1.0);
        assert!(back_diag.length() > 205.25 / 70.0 && back_diag.length() < 370.0 / 70.0);
        // Analog scaling and the zero wish.
        assert!(
            (mag(wish_velocity(&RUN_SPEEDS, fwd, rgt, fwd, 0.5)) - 0.5 * 370.0 / 70.0).abs() < 0.01
        );
        assert_eq!(
            wish_velocity(&RUN_SPEEDS, fwd, rgt, Vec3::ZERO, 1.0),
            Vec3::ZERO
        );
    }

    #[test]
    fn accel_ramps_from_rest_to_run_speed_without_overshoot() {
        // Slice 2a: from rest toward the run-forward wish
        // velocity, speed grows monotonically at MOVE_ACCEL
        // (0.5 m/s per 60 Hz frame) and lands exactly on the
        // target — 5.29 m/s in 11 frames — then holds.
        let fwd = Vec3::new(0.0, 0.0, -1.0);
        let rgt = Vec3::new(1.0, 0.0, 0.0);
        let target = wish_velocity(&RUN_SPEEDS, fwd, rgt, fwd, 1.0);
        let dt = 1.0 / 60.0;
        let mut vel = Vec3::ZERO;
        let mut prev = 0.0f32;
        let mut frames = 0;
        while vel != target && frames < 60 {
            vel = approach_velocity(vel, target, dt);
            assert!(
                vel.length() >= prev,
                "speed must not fall while accelerating"
            );
            assert!(vel.length() <= target.length() + 1e-6, "no overshoot");
            prev = vel.length();
            frames += 1;
        }
        assert_eq!(vel, target, "lands exactly on the wish velocity");
        assert_eq!(frames, 11, "5.29 m/s at 30 m/s^2, 60 Hz");
        // Holding: further steps stay exactly on target.
        assert_eq!(approach_velocity(vel, target, dt), target);
    }

    #[test]
    fn decel_stops_from_run_speed_on_exact_zero() {
        // Slice 2a: releasing the keys (zero target) sheds
        // speed at MOVE_DECEL (0.75 m/s per 60 Hz frame) and
        // lands on exactly zero — no residual creep.
        let target = Vec3::new(0.0, 0.0, -(370.0 / 70.0));
        let dt = 1.0 / 60.0;
        let mut vel = target;
        let mut prev = vel.length();
        let mut frames = 0;
        while vel != Vec3::ZERO && frames < 60 {
            vel = approach_velocity(vel, Vec3::ZERO, dt);
            assert!(vel.length() <= prev, "speed must not grow while stopping");
            prev = vel.length();
            frames += 1;
        }
        assert_eq!(vel, Vec3::ZERO);
        assert_eq!(frames, 8, "5.29 m/s at 45 m/s^2, 60 Hz");
    }

    #[test]
    fn accel_reversal_passes_through_low_speed() {
        // Slice 2a: flipping the wish from full forward to
        // full back does not snap — the velocity walks
        // through a near-zero crossing (decelerating while
        // it sheds speed, then accelerating backward).
        let dt = 1.0 / 60.0;
        let mut vel = Vec3::new(0.0, 0.0, -(370.0 / 70.0));
        let back = Vec3::new(0.0, 0.0, 205.25 / 70.0);
        let mut min_speed = f32::MAX;
        for _ in 0..60 {
            vel = approach_velocity(vel, back, dt);
            min_speed = min_speed.min(vel.length());
            if vel == back {
                break;
            }
        }
        assert_eq!(vel, back, "reversal completes on the backpedal velocity");
        assert!(
            min_speed < 0.75,
            "crossing dips below one frame of decel: {min_speed}"
        );
    }

    #[test]
    fn accel_sprint_takes_longer_than_run() {
        // Slice 2a: the same rates serve both tables — the
        // sprint target (7.14 m/s) is simply further away:
        // 15 frames at 60 Hz vs the run target's 11.
        let dt = 1.0 / 60.0;
        let sprint = Vec3::new(0.0, 0.0, -(500.0 / 70.0));
        let mut vel = Vec3::ZERO;
        let mut frames = 0;
        while vel != sprint && frames < 60 {
            vel = approach_velocity(vel, sprint, dt);
            frames += 1;
        }
        assert_eq!(vel, sprint);
        assert_eq!(frames, 15, "7.14 m/s at 30 m/s^2, 60 Hz");
    }

    #[test]
    fn accel_never_propagates_non_finite_state() {
        // Slice 2a NaN discipline (the slice-1 NaN regression
        // family): a non-finite target leaves the velocity
        // untouched, a non-finite current recovers to zero,
        // and a zero/negative dt changes nothing.
        let v = Vec3::new(1.0, 0.0, 2.0);
        assert_eq!(approach_velocity(v, Vec3::NAN, 1.0 / 60.0), v);
        assert_eq!(
            approach_velocity(v, Vec3::new(f32::INFINITY, 0.0, 0.0), 1.0 / 60.0),
            v
        );
        assert_eq!(approach_velocity(Vec3::NAN, v, 1.0 / 60.0), Vec3::ZERO);
        assert_eq!(approach_velocity(v, Vec3::ZERO, 0.0), v);
        assert_eq!(approach_velocity(v, Vec3::ZERO, -1.0), v);
    }

    // ---- §183 D2 movement slice 2b battery (slopes) ----

    /// A plane rising in +x at `tan` (rise per metre),
    /// rasterized over the whole test bounds — the
    /// FloorGrid form of a hillside / ramp.
    fn ramp_grid(tan: f32) -> FloorGrid {
        let bounds = test_bounds();
        let mut floors = FloorGrid::new(&bounds);
        let (x0, x1) = (-10.0f32, 10.0f32);
        let (y0, y1) = (x0 * tan, x1 * tan);
        floors.add_triangle(
            Vec3::new(x0, y0, -10.0),
            Vec3::new(x0, y0, 10.0),
            Vec3::new(x1, y1, 10.0),
        );
        floors.add_triangle(
            Vec3::new(x0, y0, -10.0),
            Vec3::new(x1, y1, 10.0),
            Vec3::new(x1, y1, -10.0),
        );
        floors.finish();
        floors
    }

    /// Two flat levels: `upper_y` for x < 0, `lower_y` for
    /// x >= 0 — a drop edge across the whole bounds.
    fn two_level_grid(upper_y: f32, lower_y: f32) -> FloorGrid {
        let bounds = test_bounds();
        let mut floors = FloorGrid::new(&bounds);
        for (xa, xb, y) in [(-10.0, 0.0, upper_y), (0.0, 10.0, lower_y)] {
            floors.add_triangle(
                Vec3::new(xa, y, -10.0),
                Vec3::new(xa, y, 10.0),
                Vec3::new(xb, y, 10.0),
            );
            floors.add_triangle(
                Vec3::new(xa, y, -10.0),
                Vec3::new(xb, y, 10.0),
                Vec3::new(xb, y, -10.0),
            );
        }
        floors.finish();
        floors
    }

    #[test]
    fn ground_normal_reads_flat_and_ramp() {
        // Flat floor: exactly up, anywhere.
        let flat = two_level_grid(0.0, 0.0);
        assert_eq!(
            ground_normal(Some(&flat), None, &test_bounds(), 0.3, -0.2, 0.0),
            Vec3::Y
        );
        // A 30° ramp rising in +x: the normal tilts back
        // toward -x by the slope angle (within the floor
        // grid's cell-quantization error, ~0.03 here).
        let tan30 = (30.0f32).to_radians().tan();
        let ramp = ramp_grid(tan30);
        let n = ground_normal(Some(&ramp), None, &test_bounds(), 0.0, 0.0, 0.0);
        let want = Vec3::new(-tan30, 1.0, 0.0).normalize();
        assert!((n - want).length() < 0.06, "normal {n:?} want ~{want:?}");
        assert!(n.z.abs() < 0.06, "no z tilt on an x ramp: {n:?}");
    }

    #[test]
    fn ground_normal_gates_a_step_to_flat() {
        // The slice-1 step fixture: flat floor, a 0.26 m
        // tread over x in [2, 6]. At the riser's base the
        // finite differences see a 0.26 m rise concentrated
        // in one transition — a break, not a plane — so the
        // effective normal is flat and the step-up keeps
        // its exact slice-1 behaviour (frame_climbs_a_step
        // _cleanly pins the outcome).
        let bounds = test_bounds();
        let mut floors = FloorGrid::new(&bounds);
        floors.add_triangle(
            Vec3::new(-10.0, 0.0, -10.0),
            Vec3::new(-10.0, 0.0, 10.0),
            Vec3::new(10.0, 0.0, 10.0),
        );
        floors.add_triangle(
            Vec3::new(-10.0, 0.0, -10.0),
            Vec3::new(10.0, 0.0, 10.0),
            Vec3::new(10.0, 0.0, -10.0),
        );
        floors.add_triangle(
            Vec3::new(2.0, 0.26, -2.0),
            Vec3::new(2.0, 0.26, 2.0),
            Vec3::new(6.0, 0.26, 2.0),
        );
        floors.add_triangle(
            Vec3::new(2.0, 0.26, -2.0),
            Vec3::new(6.0, 0.26, 2.0),
            Vec3::new(6.0, 0.26, -2.0),
        );
        floors.finish();
        let n = ground_normal(Some(&floors), None, &bounds, 1.9, 0.0, 0.0);
        assert_eq!(n, Vec3::Y, "a step must not read as a slope: {n:?}");
    }

    #[test]
    fn slope_projection_scales_travel_by_the_cosine() {
        // 30° normal (unit): uphill and downhill travel
        // keep cos^2(30°) = 0.75 of their horizontal rate
        // (surface speed = wish x cos), contour travel is
        // untouched, and a diagonal mixes per component.
        let n30 = Vec3::new(-0.5, 0.866_025_4, 0.0);
        let up = slope_adjusted_disp(Vec3::new(1.0, 0.0, 0.0), n30);
        assert!(
            (up - Vec3::new(0.75, 0.0, 0.0)).length() < 1e-5,
            "up {up:?}"
        );
        let down = slope_adjusted_disp(Vec3::new(-1.0, 0.0, 0.0), n30);
        assert!(
            (down - Vec3::new(-0.75, 0.0, 0.0)).length() < 1e-5,
            "down {down:?}"
        );
        let contour = slope_adjusted_disp(Vec3::new(0.0, 0.0, 1.0), n30);
        assert_eq!(contour, Vec3::new(0.0, 0.0, 1.0));
        let diag = slope_adjusted_disp(Vec3::new(1.0, 0.0, 1.0), n30);
        assert!(
            (diag - Vec3::new(0.75, 0.0, 1.0)).length() < 1e-5,
            "diag {diag:?}"
        );
        // Flat ground: identity, exactly (slice-1 rates).
        let d = Vec3::new(0.3, 0.0, -0.4);
        assert_eq!(slope_adjusted_disp(d, Vec3::Y), d);
        // Degenerate normals fail safe to no adjustment.
        assert_eq!(slope_adjusted_disp(d, Vec3::NAN), d);
        assert_eq!(slope_adjusted_disp(d, Vec3::ZERO), d);
    }

    #[test]
    fn slope_past_the_limit_refuses_only_uphill() {
        // 55° > the 50° limit: the uphill component is
        // refused outright; tangential and downhill
        // components pass at full rate (the wall rule).
        let tan55 = (55.0f32).to_radians().tan();
        let n55 = Vec3::new(-tan55, 1.0, 0.0).normalize();
        let up = slope_adjusted_disp(Vec3::new(1.0, 0.0, 0.0), n55);
        assert!(up.length() < 1e-5, "uphill must be refused: {up:?}");
        let diag = slope_adjusted_disp(Vec3::new(1.0, 0.0, 1.0), n55);
        assert!(
            (diag - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-5,
            "tangential preserved: {diag:?}"
        );
        let down = slope_adjusted_disp(Vec3::new(-1.0, 0.0, 0.0), n55);
        assert_eq!(down, Vec3::new(-1.0, 0.0, 0.0), "downhill untouched");
    }

    #[test]
    fn frame_walks_flat_ground_at_full_displacement() {
        // Slice-1 preservation, pinned at frame level: on
        // flat ground a grounded frame applies the
        // displacement exactly — the slope machinery is
        // identity there.
        let flat = two_level_grid(0.0, 0.0);
        let (out, vy, grounded, _) = move_player_frame(
            Vec3::new(0.0, EYE_HEIGHT, 0.0),
            0.0,
            true,
            Vec3::new(0.2, 0.0, 0.05),
            false,
            1.0 / 60.0,
            Some(&flat),
            None,
            None,
            &test_bounds(),
            None,
        );
        assert!(grounded);
        assert_eq!(vy, 0.0);
        assert_eq!(out, Vec3::new(0.2, EYE_HEIGHT, 0.05));
    }

    #[test]
    fn frame_climbs_a_ramp_grounded_and_slower() {
        // 30° ramp, walking straight up at run-frame
        // steps: grounded throughout, feet track the
        // plane, and the horizontal advance is the
        // projected ~0.72x of the flat rate — not the
        // full 30 x 0.088 = 2.64 m, and not stuck.
        let tan30 = (30.0f32).to_radians().tan();
        let ramp = ramp_grid(tan30);
        let bounds = test_bounds();
        let start_x = -1.5f32;
        let feet0 = ramp.ground_height(start_x, 0.0, 100.0);
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(start_x, feet0 + EYE_HEIGHT, 0.0), 0.0f32, true);
        for _ in 0..30 {
            let (o, v, g, _) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&ramp),
                None,
                None,
                &bounds,
                None,
            );
            (eye, vy, grounded) = (o, v, g);
            assert!(grounded, "climbing a walkable ramp stays grounded");
        }
        let advanced = eye.x - start_x;
        assert!(
            advanced > 1.6 && advanced < 2.3,
            "projected advance ~1.9 m, got {advanced}"
        );
        let feet = eye.y - EYE_HEIGHT;
        assert!(
            (feet - ramp.ground_height(eye.x, 0.0, 100.0)).abs() < 0.2,
            "feet {feet} should track the ramp"
        );
    }

    #[test]
    fn frame_descends_a_ramp_staying_grounded() {
        // The pre-2b defect: walking DOWN a 30° ramp
        // detached into a fall within a frame (gravity
        // integrates ~6 mm/frame; the ground falls
        // ~37 mm/frame). With the stride snap the descent
        // is grounded throughout and the feet track the
        // plane down.
        let tan30 = (30.0f32).to_radians().tan();
        let ramp = ramp_grid(tan30);
        let bounds = test_bounds();
        let start_x = 1.5f32;
        let feet0 = ramp.ground_height(start_x, 0.0, 100.0);
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(start_x, feet0 + EYE_HEIGHT, 0.0), 0.0f32, true);
        for _ in 0..30 {
            let (o, v, g, _) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(-0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&ramp),
                None,
                None,
                &bounds,
                None,
            );
            (eye, vy, grounded) = (o, v, g);
            assert!(grounded, "descending a walkable ramp stays grounded");
            assert_eq!(vy, 0.0, "no fall velocity builds while descending");
        }
        assert!(eye.x < start_x - 1.5, "descended: x {}", eye.x);
        let feet = eye.y - EYE_HEIGHT;
        assert!(
            (feet - ramp.ground_height(eye.x, 0.0, 100.0)).abs() < 0.2,
            "feet {feet} should track the ramp down"
        );
    }

    #[test]
    fn frame_refuses_to_climb_past_the_slope_limit() {
        // Standing on a 55° ramp (past the 50° limit):
        // uphill frames make essentially no progress,
        // while downhill frames travel at the full rate
        // and stay grounded (the snap's slope allowance
        // covers the rasterized cell drops).
        let tan55 = (55.0f32).to_radians().tan();
        let ramp = ramp_grid(tan55);
        let bounds = test_bounds();
        let start_x = -0.5f32;
        let feet0 = ramp.ground_height(start_x, 0.0, 100.0);
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(start_x, feet0 + EYE_HEIGHT, 0.0), 0.0f32, true);
        for _ in 0..10 {
            let (o, v, g, _) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&ramp),
                None,
                None,
                &bounds,
                None,
            );
            (eye, vy, grounded) = (o, v, g);
        }
        assert!(
            eye.x - start_x < 0.05,
            "uphill past the limit must be refused: advanced {}",
            eye.x - start_x
        );
        assert!(grounded, "still standing on the steep ramp");
        let top_x = eye.x;
        for _ in 0..10 {
            let (o, v, g, _) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(-0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&ramp),
                None,
                None,
                &bounds,
                None,
            );
            (eye, vy, grounded) = (o, v, g);
            assert!(grounded, "descending past the limit stays grounded");
        }
        assert!(
            top_x - eye.x > 0.7,
            "downhill travels at full rate: {}",
            top_x - eye.x
        );
    }

    #[test]
    fn frame_small_drop_keeps_the_stride_and_big_drop_falls() {
        // A 0.26 m drop (a tread, a sill): the stride
        // snap absorbs it — grounded on every frame,
        // feet end on the lower level.
        let small = two_level_grid(0.0, -0.26);
        let bounds = test_bounds();
        let (mut eye, mut vy, mut grounded) = (Vec3::new(-0.3, EYE_HEIGHT, 0.0), 0.0f32, true);
        for _ in 0..30 {
            let (o, v, g, _) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&small),
                None,
                None,
                &bounds,
                None,
            );
            (eye, vy, grounded) = (o, v, g);
            assert!(grounded, "a step-height drop must not break the stride");
            assert_eq!(vy, 0.0, "the stride never builds fall velocity");
        }
        assert!(
            (eye.y - EYE_HEIGHT + 0.26).abs() < 1e-4,
            "feet on the lower level"
        );
        // A 1.0 m drop: a real fall — fall velocity builds
        // (a snap can never produce it: the snap requires
        // a zero-velocity entry and zeroes what it
        // catches), and the player lands on the lower
        // level. The fall is read off the velocity, not
        // the grounded flag: step_vertical passes the
        // flag through on walk-off frames (see the snap
        // comment in move_player_frame).
        let big = two_level_grid(0.0, -1.0);
        let (mut eye, mut vy, mut grounded) = (Vec3::new(-0.3, EYE_HEIGHT, 0.0), 0.0f32, true);
        let mut min_vy = 0.0f32;
        for _ in 0..60 {
            let (o, v, g, _) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&big),
                None,
                None,
                &bounds,
                None,
            );
            (eye, vy, grounded) = (o, v, g);
            min_vy = min_vy.min(vy);
        }
        assert!(
            min_vy < -2.0,
            "a 1 m drop must fall, not snap: min vy {min_vy}"
        );
        assert!(grounded, "and lands");
        assert!(
            (eye.y - EYE_HEIGHT + 1.0).abs() < 1e-4,
            "feet on the lower level"
        );
    }

    // ---- §183 D2 movement slice 2c battery (water) ----

    /// Water level used across the 2c battery: a surface
    /// at −0.5 m over beds of various depths.
    const WL: f32 = -0.5;

    #[test]
    fn swim_speeds_are_the_records_own_values() {
        // NPC_Swimming_MT SPED is byte-identical to
        // NPC_Default_MT's: the swim table IS the run
        // table, numerically — pinned so a future "water
        // drag" edit has to argue with the record, not
        // slip in.
        assert_eq!(SWIM_SPEEDS, RUN_SPEEDS);
        assert_eq!(SWIM_SPEEDS.forward, 370.0 / 70.0);
        assert_eq!(SWIM_SPEEDS.back, 205.25 / 70.0);
        assert_eq!(SWIM_SPEEDS.strafe, 370.0 / 70.0);
    }

    #[test]
    fn frame_swims_at_the_surface() {
        // Bed 1.5 m under the surface: standing on it
        // submerges the player past the chest, so the
        // frame swims from the first step — the feet rise
        // to the float line (surface − SWIM_WATERLINE)
        // and hold there, ungrounded, at full horizontal
        // rate, with no fall velocity at any point.
        let bed = two_level_grid(-2.0, -2.0);
        let bounds = test_bounds();
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(-3.0, -2.0 + EYE_HEIGHT, 0.0), 0.0f32, true);
        for _ in 0..90 {
            let (o, v, g, s) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&bed),
                None,
                None,
                &bounds,
                Some(WL),
            );
            (eye, vy, grounded) = (o, v, g);
            assert!(s, "deep water swims");
            assert!(!grounded, "swimming is not grounded");
            assert_eq!(vy, 0.0, "buoyancy carries no fall velocity");
        }
        let feet = eye.y - EYE_HEIGHT;
        assert!(
            (feet - (WL - SWIM_WATERLINE)).abs() < 0.01,
            "feet {feet} should rest on the float line {}",
            WL - SWIM_WATERLINE
        );
        assert!(eye.x > -3.0 + 7.5, "full swim rate: x {}", eye.x);
    }

    #[test]
    fn frame_wades_in_shallow_water() {
        // 0.3 m of water over the bed: below the chest —
        // the ground path runs untouched (grounded, feet
        // on the bed, never swimming).
        let bed = two_level_grid(-0.8, -0.8);
        let bounds = test_bounds();
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(-1.0, -0.8 + EYE_HEIGHT, 0.0), 0.0f32, true);
        for _ in 0..10 {
            let (o, v, g, s) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&bed),
                None,
                None,
                &bounds,
                Some(WL),
            );
            (eye, vy, grounded) = (o, v, g);
            assert!(!s, "shallow water is wading, not swimming");
            assert!(grounded, "wading stays grounded");
        }
        assert!((eye.y - EYE_HEIGHT + 0.8).abs() < 1e-4, "feet on the bed");
    }

    #[test]
    fn frame_swims_out_at_a_bank() {
        // The bed steps up from −2.0 (x < 0) to −0.9
        // (x >= 0) under a −0.5 surface. Swimming toward
        // the step, the float clamp lifts the player over
        // the submerged ledge (the exit-stickiness rule),
        // and once the feet reach the shallow bed the
        // ground path resumes: grounded, wading, feet on
        // the bed.
        let bed = two_level_grid(-2.0, -0.9);
        let bounds = test_bounds();
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(-1.0, -2.0 + EYE_HEIGHT, 0.0), 0.0f32, true);
        let mut saw_swim = false;
        for _ in 0..120 {
            let (o, v, g, s) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::new(0.088, 0.0, 0.0),
                false,
                1.0 / 60.0,
                Some(&bed),
                None,
                None,
                &bounds,
                Some(WL),
            );
            (eye, vy, grounded) = (o, v, g);
            saw_swim |= s;
        }
        assert!(saw_swim, "the deep side swims");
        assert!(grounded, "the bank exit ends grounded");
        assert!(eye.x > 0.3, "crossed the step: x {}", eye.x);
        assert!(
            (eye.y - EYE_HEIGHT + 0.9).abs() < 0.01,
            "feet {} on the shallow bed",
            eye.y - EYE_HEIGHT
        );
    }

    #[test]
    fn frame_swim_jump_hops_and_settles_back() {
        // At the float line, a jump is a real hop (the
        // land impulse, unmultiplied — see swim_vertical
        // on fJumpSwimmingMult); the arc is caught by the
        // water and settles back onto the line, swimming.
        let bed = two_level_grid(-2.0, -2.0);
        let bounds = test_bounds();
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(0.0, -2.0 + EYE_HEIGHT, 0.0), 0.0f32, true);
        // Settle onto the float line first.
        for _ in 0..30 {
            let (o, v, g, _s) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::ZERO,
                false,
                1.0 / 60.0,
                Some(&bed),
                None,
                None,
                &bounds,
                Some(WL),
            );
            (eye, vy, grounded) = (o, v, g);
        }
        let line = WL - SWIM_WATERLINE;
        assert!(
            (eye.y - EYE_HEIGHT - line).abs() < 0.01,
            "settled on the line"
        );
        // The hop frame.
        let (o, v, g, s) = move_player_frame(
            eye,
            vy,
            grounded,
            Vec3::ZERO,
            true,
            1.0 / 60.0,
            Some(&bed),
            None,
            None,
            &bounds,
            Some(WL),
        );
        (eye, vy, grounded) = (o, v, g);
        assert!(s && !grounded, "the hop stays a swim frame");
        assert!(vy > 5.0, "hop impulse: vy {vy}");
        // Ride the arc out: it must rise well off the
        // line and come back to it, still swimming.
        let mut peak = eye.y;
        let mut swimming_end = false;
        for _ in 0..90 {
            let (o, v, g, s) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::ZERO,
                false,
                1.0 / 60.0,
                Some(&bed),
                None,
                None,
                &bounds,
                Some(WL),
            );
            (eye, vy, grounded) = (o, v, g);
            peak = peak.max(eye.y);
            swimming_end = s;
        }
        assert!(
            peak - EYE_HEIGHT > line + 0.8,
            "the hop rises: peak feet {}",
            peak - EYE_HEIGHT
        );
        assert!(swimming_end, "settles back swimming");
        assert_eq!(vy, 0.0);
        assert!(
            (eye.y - EYE_HEIGHT - line).abs() < 0.01,
            "back on the float line"
        );
    }

    #[test]
    fn frame_fall_into_water_arrests_at_the_surface() {
        // Falling from above the surface at speed: the
        // water catches the fall at the float line — the
        // feet never plunge to the bed.
        let bed = two_level_grid(-2.0, -2.0);
        let bounds = test_bounds();
        let (mut eye, mut vy, mut grounded) =
            (Vec3::new(0.0, -0.2 + EYE_HEIGHT, 0.0), -6.0f32, false);
        let mut min_feet = f32::MAX;
        let mut swimming_end = false;
        for _ in 0..120 {
            let (o, v, g, s) = move_player_frame(
                eye,
                vy,
                grounded,
                Vec3::ZERO,
                false,
                1.0 / 60.0,
                Some(&bed),
                None,
                None,
                &bounds,
                Some(WL),
            );
            (eye, vy, grounded) = (o, v, g);
            min_feet = min_feet.min(eye.y - EYE_HEIGHT);
            swimming_end = s;
        }
        assert!(swimming_end, "the fall ends swimming");
        assert!(
            min_feet > WL - SWIM_WATERLINE - 0.05,
            "never plunges past the line: min feet {min_feet}"
        );
        assert!(
            (eye.y - EYE_HEIGHT - (WL - SWIM_WATERLINE)).abs() < 0.01,
            "rests on the float line"
        );
    }

    #[test]
    fn zero_cap_removes_the_axis_from_the_blend() {
        let fwd = Vec3::new(0.0, 0.0, -1.0);
        let rgt = Vec3::new(1.0, 0.0, 0.0);
        // A table shaped like the Sprinting record (forward
        // 500, back 270.84, lateral cap ZERO), built locally
        // so the §171 rule is pinned for any table with a zero
        // cap, not just the SPRINT_SPEEDS constant.
        let table = MoveSpeeds {
            forward: 500.0 / 70.0,
            back: 270.84 / 70.0,
            strafe: 0.0,
        };
        // Pure-forward returns the forward cap exactly (the
        // shipped ellipse returned NaN here: the lateral term
        // was (0/0)² on an axis-aligned wish).
        let v = wish_velocity(&table, fwd, rgt, fwd, 1.0);
        assert!(v.is_finite(), "forward sprint {v:?}");
        assert!(
            (v - fwd * (500.0 / 70.0)).length() < 1e-4,
            "forward sprint {v:?}"
        );
        // Back-pedal returns the back cap exactly (NaN by the
        // same mechanism before the rule; masked in the §171
        // run by the earlier forward panic).
        let v = wish_velocity(&table, fwd, rgt, -fwd, 1.0);
        assert!(v.is_finite(), "back-pedal sprint {v:?}");
        assert!(
            (v - (-fwd) * (270.84 / 70.0)).length() < 1e-4,
            "back-pedal sprint {v:?}"
        );
        // Pure-lateral returns exactly zero, both ways.
        assert_eq!(wish_velocity(&table, fwd, rgt, rgt, 1.0), Vec3::ZERO);
        assert_eq!(wish_velocity(&table, fwd, rgt, -rgt, 1.0), Vec3::ZERO);
        // A diagonal proceeds on its forward component alone:
        // finite, purely forward (lateral component exactly
        // 0), at the forward cap.
        let v = wish_velocity(&table, fwd, rgt, fwd + rgt, 1.0);
        assert!(v.is_finite(), "diagonal sprint {v:?}");
        assert_eq!(v.dot(rgt), 0.0, "diagonal sprint {v:?}");
        assert!(
            (v - fwd * (500.0 / 70.0)).length() < 1e-4,
            "diagonal sprint {v:?}"
        );
        // The rule is general, not a sprint special case: a
        // zero FORWARD cap discards the forward component the
        // same way — a pure-forward wish is zero, a diagonal
        // proceeds on its lateral component alone, and
        // back-pedal (positive cap) is unaffected.
        let no_fwd = MoveSpeeds {
            forward: 0.0,
            back: 205.25 / 70.0,
            strafe: 370.0 / 70.0,
        };
        assert_eq!(wish_velocity(&no_fwd, fwd, rgt, fwd, 1.0), Vec3::ZERO);
        let v = wish_velocity(&no_fwd, fwd, rgt, fwd + rgt, 1.0);
        assert!(
            (v - rgt * (370.0 / 70.0)).length() < 1e-4,
            "no-fwd diagonal {v:?}"
        );
        let v = wish_velocity(&no_fwd, fwd, rgt, -fwd, 1.0);
        assert!((v.length() - 205.25 / 70.0).abs() < 1e-4);
    }

    #[test]
    fn sweep_slides_along_a_wall_without_sticking() {
        let grid = wall_grid();
        let (mut x, mut z) = (0.0f32, 0.5f32);
        // Diagonal walk into the wall, 20 frames of (0.1, 0.1).
        for _ in 0..20 {
            let (nx, nz) = sweep_horizontal(&grid, (x, z), (x + 0.1, z + 0.1), 0.3, 1.7);
            x = nx;
            z = nz;
            // The disc never enters the wall: centre stops at
            // the wall face (z = 1.0) minus the radius, within
            // one substep.
            assert!(z <= 0.66, "z {z} penetrated the wall band");
        }
        // Tangential axis fully applied — sliding at full
        // speed — while the blocked axis stopped at the wall.
        assert!(
            (x - 2.0).abs() < 0.05,
            "x {x} should have slid the full 2 m"
        );
        assert!(z > 0.55 && z <= 0.66, "z {z} should rest at the wall face");
        // And it keeps sliding — no sticking once in contact.
        for _ in 0..10 {
            let (nx, nz) = sweep_horizontal(&grid, (x, z), (x + 0.1, z + 0.1), 0.3, 1.7);
            x = nx;
            z = nz;
        }
        assert!((x - 3.0).abs() < 0.05, "x {x} stuck against the wall");
    }

    #[test]
    fn sweep_cannot_tunnel_a_thin_wall() {
        let grid = wall_grid();
        // A 0.4 m frame step (the old sprint at 30 fps) aimed
        // head-on at the one-cell wall: stopped on the near
        // side, never past the wall's near face (z = 1.0).
        let (_, z) = sweep_horizontal(&grid, (0.0, 0.5), (0.0, 0.9), 0.3, 1.7);
        assert!(z <= 0.66 && z < 1.0, "z {z}");
        // Starting close, same step.
        let (_, z) = sweep_horizontal(&grid, (0.0, 0.9), (0.0, 1.3), 0.3, 1.7);
        assert!(z < 1.0, "z {z} tunnelled");
        // A 1.5 m lag-spike step: still stopped by the sweep.
        let (_, z) = sweep_horizontal(&grid, (0.0, 0.5), (0.0, 2.0), 0.3, 1.7);
        assert!(z <= 0.66 && z < 1.0, "z {z} tunnelled on a lag spike");
    }

    #[test]
    fn sweep_passes_doorway_width_gaps() {
        // Walls leaving exactly 1.0 m of free cells (x ∈
        // [−0.5, 0.5]) — the rasterized form of a 1.0 m
        // doorway (footprint edges pulled 0.01 past the free
        // span so the boundary cells stay free).
        let mut grid = ObstacleGrid::new(&test_bounds());
        grid.add_footprint(-10.0, -0.51, 1.0, 1.25, 0.0, 2.0);
        grid.add_footprint(0.51, 10.0, 1.0, 1.25, 0.0, 2.0);
        // Dead centre: the 0.7 m disc passes through.
        let (_, z) = sweep_horizontal(&grid, (0.0, 0.5), (0.0, 1.5), 0.3, 1.7);
        assert_eq!(z, 1.5, "disc should pass a 1.0 m gap dead centre");
        // Off centre by 0.12 m: still passes.
        let (_, z) = sweep_horizontal(&grid, (0.12, 0.5), (0.12, 1.5), 0.3, 1.7);
        assert_eq!(z, 1.5, "disc should pass a 1.0 m gap off centre");
        // A 0.5 m free span (walls to ±0.25 of free cells)
        // cannot pass the 0.7 m disc.
        let mut narrow = ObstacleGrid::new(&test_bounds());
        narrow.add_footprint(-10.0, -0.26, 1.0, 1.25, 0.0, 2.0);
        narrow.add_footprint(0.26, 10.0, 1.0, 1.25, 0.0, 2.0);
        let (_, z) = sweep_horizontal(&narrow, (0.0, 0.5), (0.0, 1.5), 0.3, 1.7);
        assert!(z < 1.0, "z {z} squeezed through a 0.5 m span");
    }

    #[test]
    fn frame_landing_against_a_wall_still_lands() {
        // The pre-slice defect, crisply: a horizontal block on
        // the very frame a fall LANDS restored the airborne
        // state (vy, grounded) — the player un-landed. Now the
        // block stops the horizontal move and the landing
        // stands.
        let mut obstacles = ObstacleGrid::new(&test_bounds());
        obstacles.add_footprint(1.0, 1.26, -10.0, 10.0, 0.0, 2.0);
        let eye = Vec3::new(0.5, 0.02 + EYE_HEIGHT, 0.0);
        let (out, vy, grounded, _) = move_player_frame(
            eye,
            -2.0,
            false,
            Vec3::new(0.3, 0.0, 0.0),
            false,
            1.0 / 60.0,
            None,
            None,
            Some(&obstacles),
            &test_bounds(),
            None,
        );
        assert!(grounded, "the landing must survive the horizontal block");
        assert_eq!(vy, 0.0);
        assert!((out.y - EYE_HEIGHT).abs() < 1e-6, "feet on the floor");
        // Horizontally stopped at the wall face minus radius.
        assert!(out.x > 0.5 && out.x <= 0.66, "x {}", out.x);
    }

    #[test]
    fn frame_climbs_a_step_cleanly() {
        // Porch geometry in miniature: a flat floor at 0, a
        // 0.26 m tread over x ∈ [2, 6], and the tread's riser
        // in the obstacle grid. A grounded walk across the
        // riser line steps up onto the tread — the riser never
        // blocks (it tops out below the band from the new feet).
        let bounds = test_bounds();
        let mut floors = FloorGrid::new(&bounds);
        floors.add_triangle(
            Vec3::new(-10.0, 0.0, -10.0),
            Vec3::new(-10.0, 0.0, 10.0),
            Vec3::new(10.0, 0.0, 10.0),
        );
        floors.add_triangle(
            Vec3::new(-10.0, 0.0, -10.0),
            Vec3::new(10.0, 0.0, 10.0),
            Vec3::new(10.0, 0.0, -10.0),
        );
        floors.add_triangle(
            Vec3::new(2.0, 0.26, -2.0),
            Vec3::new(2.0, 0.26, 2.0),
            Vec3::new(6.0, 0.26, 2.0),
        );
        floors.add_triangle(
            Vec3::new(2.0, 0.26, -2.0),
            Vec3::new(6.0, 0.26, 2.0),
            Vec3::new(6.0, 0.26, -2.0),
        );
        floors.finish();
        let mut obstacles = ObstacleGrid::new(&bounds);
        obstacles.add_footprint(2.0, 2.25, -2.0, 2.0, 0.0, 0.26);
        let eye = Vec3::new(1.9, EYE_HEIGHT, 0.0);
        let (out, _vy, grounded, _) = move_player_frame(
            eye,
            0.0,
            true,
            Vec3::new(0.2, 0.0, 0.0),
            false,
            1.0 / 60.0,
            Some(&floors),
            None,
            Some(&obstacles),
            &bounds,
            None,
        );
        assert!(grounded);
        assert!(
            (out.x - 2.1).abs() < 1e-6,
            "x {} — the riser blocked the climb",
            out.x
        );
        assert!(
            (out.y - EYE_HEIGHT - 0.26).abs() < 1e-6,
            "feet {} should stand on the tread",
            out.y - EYE_HEIGHT
        );
    }

    #[test]
    fn stamina_drains_then_regens() {
        let mut value = STAMINA_MAX;
        // 5 s of sprinting: 100 -> 50.
        for _ in 0..300 {
            value = step_stamina(value, true, 1.0 / 60.0);
        }
        assert!((value - 50.0).abs() < 0.01, "value {value}");
        // 5 s of rest: 50 -> 100 (capped).
        for _ in 0..300 {
            value = step_stamina(value, false, 1.0 / 60.0);
        }
        assert_eq!(value, STAMINA_MAX);
        // Drain never goes below zero.
        for _ in 0..1200 {
            value = step_stamina(value, true, 1.0 / 60.0);
        }
        assert_eq!(value, 0.0);
    }
}
