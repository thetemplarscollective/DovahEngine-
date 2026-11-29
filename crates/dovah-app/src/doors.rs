//! M15: swinging doors.
//!
//! Doors in Skyrim swing open on USE. The panel is NOT centred on
//! the ref origin by accident: every door NIF hangs its panel
//! under a hinge node (`Door`, `Door01`, `Door02`, ...) whose
//! origin is the panel's edge, and carries its own open/close
//! animation as `NiTransformData` (XYZ Euler keys on the hinge
//! node's Z axis). The engine reproduces both from the data:
//!
//! * the hinge is the parent node's composed translation
//!   (`Mesh::parent_transform`, dovah-nif), never guessed;
//! * the open angle and swing duration come from the NIF's Open
//!   sequence — the `NiTransformData` whose Z keys start at the
//!   rest angle (0, or -2π — FarmhouseAnimDoor02 authors its rest
//!   state as -2π) and end elsewhere; the angle is the keys'
//!   DELTA. Load doors crack 18 deg over 0.6 s
//!   (FarmhouseLDoor01: the player never walks through one in the
//!   real game, the load screen takes over); walk-through doors
//!   swing ~92 deg over 1.0 s (FarmhouseAnimDoor01, with a slight
//!   overshoot the keys carry; AnimDoor02 swings the other way,
//!   +92 deg, from its opposite hinge).
//!
//! Sign convention: a NIF rotation about the hinge node's local Z
//! by angle `a` is a Bevy rotation about Y by the SAME angle `a`
//! (the axis map is a proper rotation — conjugation preserves the
//! angle). This is NOT the ESM yaw rule: `to_bevy_rotation`
//! negates the Z angle because the ESM stores clockwise-positive
//! yaw, while NIF-internal rotations are standard
//! counterclockwise-positive. Proven numerically: the NIF's -18
//! deg moves the panel's free edge toward Skyrim +Y, and Bevy
//! `R_y(-18 deg)` moves it toward Bevy -Z, which IS Skyrim +Y.
//!
//! Double doors (secret door): Delphine's secret door hangs its
//! two panels under `LeftDoor01`/`RightDoor01` and carries TWO
//! opposite Open sequences (±101.2 deg). Which panel gets which
//! angle comes from the NIF's `NiControllerSequence` linkage
//! (dovah-nif `open_angles_by_node`) — the game's own answer —
//! NOT from geometry: the geometric invariant ("free edge moves
//! toward local +Y") is WRONG for this door, whose panels both
//! swing toward -Y (into the room). Each panel carries an
//! `angle_scale` (its own open angle / the door's open angle);
//! the door animates one angle and each panel swings
//! `angle * angle_scale`, so both panels reach their own open
//! angles together. Single-panel doors get scale 1.0 and behave
//! exactly as before.
//!
//! A closed door blocks passage: movement that would cross the
//! doorway plane is cancelled, and the teleport does not fire. An
//! open door lets the player through, and the teleport fires on
//! crossing the plane (M15 replaces the M9 proximity edge for
//! swinging doors — proximity + an open-gate would teleport the
//! player the moment they pressed USE while standing inside the
//! 1.2 m radius, before walking through). Non-swinging XTEL doors
//! keep the old proximity behavior. The 30-frame arrival grace
//! still applies to both.

use crate::scene::Player;
use crate::touch::TouchInputState;
use bevy::ecs::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::KeyCode;
use bevy::input::ButtonInput;
use bevy::math::Vec3;
use bevy::time::Time;
use bevy::transform::components::Transform;
use std::collections::{HashMap, HashSet};

/// How close the player must be (feet to door ref, horizontal) to
/// USE a door.
pub const USE_RANGE_M: f32 = 2.5;
/// Lateral slack around the doorway when testing a plane crossing.
const DOORWAY_MARGIN_M: f32 = 0.3;
/// Doorway height above the door ref's base, in metres. Also the
/// upper end of the door-targeting reachability interval
/// (`resolve_door_target`): a door whose floor sits more than
/// this above the player's floor is on another level and cannot
/// be targeted. One definition for the crossing window and for
/// targeting (§134 door fix — the eye-based gate it replaces let
/// a USE press on the Trader's ground floor target the upper
/// door, 3.43 m up but only 1.73 m above the eye).
pub(crate) const DOORWAY_HEIGHT_M: f32 = 2.6;
/// How far BELOW the door ref's base a crossing still counts, in
/// metres. Matches the M9 proximity edge's vertical tolerance
/// (DOOR_TRIGGER_HEIGHT_M in lib.rs): a player who reaches a
/// doorway from lower ground — the inn porch is 1.35 m above the
/// street — must still cross into it. The old 0.1 m floor made
/// the inn return impossible from street level even with the
/// door open (the crossing window's floor sat at base_y - 0.1,
/// the player's feet at base_y - 1.35). False-fire risk (walking
/// under a doorway) is the same as the proximity edge already
/// accepts, and the door must still be open enough + the player
/// must cross the plane within the doorway width. Also the lower
/// end of the door-targeting reachability interval
/// (`resolve_door_target`): a door whose floor sits more than
/// this below the player's floor cannot be targeted.
pub(crate) const DOORWAY_BELOW_M: f32 = 2.0;
/// Fallback open angle (radians) when a door NIF carries no
/// parseable animation: 90 deg, the walk-through-door swing, with
/// the negative sign both real door NIFs use.
const FALLBACK_OPEN_ANGLE_RAD: f32 = -std::f32::consts::FRAC_PI_2;
/// Fallback swing duration in seconds.
const FALLBACK_DURATION_S: f32 = 1.0;

/// A door model's open animation, read from its own NIF.
#[derive(Debug, Clone, Copy)]
pub struct DoorAnim {
    /// Open angle in radians (Bevy sign = NIF sign — see the
    /// module doc). Negative for both real door NIFs.
    pub open_angle: f32,
    /// Seconds for the full swing.
    pub duration: f32,
}

impl DoorAnim {
    /// The fallback when a door model has no parseable animation.
    pub fn fallback() -> Self {
        DoorAnim {
            open_angle: FALLBACK_OPEN_ANGLE_RAD,
            duration: FALLBACK_DURATION_S,
        }
    }
}

/// What `spawn_nif` reports back about a model's swinging parts
/// (M15): at least one sub-mesh hangs under a hinge node, and the
/// model's open animation (from its NIF, or the fallback).
#[derive(Debug, Clone, Copy)]
pub struct NifSwing {
    pub anim: DoorAnim,
}

/// True when a node name is a door hinge node: exactly `Door`,
/// `LeftDoor` or `RightDoor`, or one of those followed only by
/// digits (`Door01`, `LeftDoor01`, `RightDoor01`). A plain prefix
/// check would also match `DoorBlack` — the static backing
/// shape's name, which must never swing. `LeftDoor`/`RightDoor`
/// are Skyrim's double-door naming convention (the secret door);
/// the hinge sweep over the inn + Riverwood 3x3 (1,834 refs)
/// found the extended rule catches only DOOR bases there.
pub fn is_hinge_node(name: &str) -> bool {
    for base in ["Door", "LeftDoor", "RightDoor"] {
        if name == base {
            return true;
        }
        if name.len() > base.len()
            && name.starts_with(base)
            && name[base.len()..].chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

/// A panel's swing scale from its own open angle (from the
/// NIF's Open sequence, per node) and the door's open angle
/// (the door-level anim): `node_angle / door_angle`. The door
/// animates one angle; the panel swings `angle * scale`, so each
/// panel reaches its own open angle together with the others.
/// `None` (no sequence entry for this panel) or a ~zero door
/// angle means 1.0 — the panel swings with the door, the M15
/// behavior. Pure — unit-tested.
pub fn panel_angle_scale(node_angle: Option<f32>, door_angle: f32) -> f32 {
    let Some(node) = node_angle else {
        return 1.0;
    };
    if door_angle.abs() < 1e-6 {
        return 1.0;
    }
    node / door_angle
}

/// The open angle + duration of a door NIF's Open sequence: the
/// `NiTransformData` whose Z keys start at the door's REST angle
/// and end elsewhere. The rest angle is 0 — but some NIFs author
/// it as -2π (FarmhouseAnimDoor02's Open runs -6.2832 -> -4.6775,
/// a +92 deg swing from the opposite hinge), so the rest test is
/// modulo 2π. The open angle is the DELTA (last - first), not the
/// end value: for a 0-based sequence they are the same, for a
/// -2π-based one the delta is the true swing. The Close sequence
/// starts away from rest and ends at it, so the two never
/// confuse. When several blocks qualify (they should not for
/// doors), the widest swing wins. `None` when the NIF carries no
/// parseable Open sequence.
pub fn open_angle_from_nif(nif: &dovah_nif::NifFile) -> Option<(f32, f32)> {
    // At rest when the angle is 0 modulo 2π (0 or -2π alike).
    let at_rest = |v: f32| {
        let wrapped = v.rem_euclid(2.0 * std::f32::consts::PI);
        wrapped < 1e-3 || wrapped > 2.0 * std::f32::consts::PI - 1e-3
    };
    let mut best: Option<(f32, f32)> = None;
    for data in nif.transform_data() {
        let Some(first) = data.z_keys.first() else {
            continue;
        };
        let Some(last) = data.z_keys.last() else {
            continue;
        };
        if !at_rest(first.value) || at_rest(last.value) {
            continue;
        }
        let candidate = (last.value - first.value, last.time);
        let better = match best {
            None => true,
            Some((angle, _)) => candidate.0.abs() > angle.abs(),
        };
        if better {
            best = Some(candidate);
        }
    }
    best
}

/// A swinging door panel entity: which door it belongs to, the
/// hinge pivot in world space, and the panel's transform with the
/// door closed. The hinge and closed transform live on the
/// component (not the door state) so a double door — two panels,
/// two hinges, one door state — works with no special case.
#[derive(Component, Debug, Clone)]
pub struct DoorPanel {
    pub ref_form_id: u32,
    /// Hinge pivot in Bevy world space (metres).
    pub hinge: Vec3,
    /// Panel transform with the door closed (= the ref transform).
    pub closed: Transform,
    /// Swing scale (secret door): this panel's open angle /
    /// the door's open angle. 1.0 swings with the door; -1.0
    /// swings the opposite way (the right panel of a double
    /// door). From the NIF's Open sequence per-node angles.
    pub angle_scale: f32,
}

/// One door's runtime state, in the [`Doors`] resource. Built by
/// the chunked scene build (`spawn_chunk`) from the ref + the
/// model's swing info; the panel entities carry their own hinges
/// (see [`DoorPanel`]).
#[derive(Debug, Clone)]
pub struct DoorRuntime {
    pub ref_form_id: u32,
    /// The model's open animation.
    pub anim: DoorAnim,
    /// Doorway width in metres (OBND X extent, or 1.4 m).
    pub width: f32,
    /// A point on the doorway plane (the ref position, Bevy).
    pub plane_point: Vec3,
    /// Unit normal of the doorway plane (the ref's facing).
    pub plane_normal: Vec3,
    /// Unit vector along the doorway's width.
    pub lateral: Vec3,
    /// Doorway floor height (the ref's Bevy Y).
    pub base_y: f32,
    /// Whether this door teleports (has an XTEL). Room doors do
    /// not — they swing, and the player walks through.
    pub has_xtel: bool,
    /// A USE press asked this door to transition (set by
    /// `door_use` on the opening press of an XTEL door, cleared
    /// on the closing press, consumed by `use_door_fires` when
    /// the transition fires). The request — not a doorway-plane
    /// crossing — is what fires a load-door transition (Skyrim
    /// rule, Dylan 2026-11-20).
    pub transition_requested: bool,
    /// Current swing angle (radians). 0 = closed.
    pub angle: f32,
    /// Angle the swing is heading for (0 or `anim.open_angle`).
    pub target_angle: f32,
}

impl DoorRuntime {
    /// Build a door's runtime state from its ref transform
    /// (Bevy), doorway width (metres), XTEL flag, swing info,
    /// and start state. The doorway plane's normal is the ref's
    /// local +Y (Skyrim) — Bevy -Z before the ref rotation — and
    /// the lateral axis is local +X (Bevy +X).
    pub fn new(
        ref_form_id: u32,
        transform: &Transform,
        width: f32,
        has_xtel: bool,
        anim: DoorAnim,
        starts_open: bool,
    ) -> Self {
        let angle = if starts_open { anim.open_angle } else { 0.0 };
        DoorRuntime {
            ref_form_id,
            anim,
            width,
            plane_point: transform.translation,
            plane_normal: transform.rotation * Vec3::NEG_Z,
            lateral: transform.rotation * Vec3::X,
            base_y: transform.translation.y,
            has_xtel,
            transition_requested: false,
            angle,
            target_angle: angle,
        }
    }

    /// Open enough to walk through and to teleport: at least half
    /// the open swing. At half swing a load door's free edge has
    /// moved ~0.21 m (the crack reads as open, and the teleport
    /// fires on crossing); a walk-through door at 46 deg leaves a
    /// ~1 m gap.
    pub fn is_open_enough(&self) -> bool {
        self.angle.abs() >= self.anim.open_angle.abs() / 2.0
    }
}

/// All swinging doors in the current scene, keyed by ref form ID.
/// Rebuilt by the chunked scene build on every scene load; the
/// open/closed memory lives separately in [`DoorMemory`] so it
/// survives transitions.
#[derive(Resource, Default, Debug)]
pub struct Doors {
    pub doors: HashMap<u32, DoorRuntime>,
}

impl Doors {
    pub fn get(&self, ref_form_id: u32) -> Option<&DoorRuntime> {
        self.doors.get(&ref_form_id)
    }

    pub fn get_mut(&mut self, ref_form_id: u32) -> Option<&mut DoorRuntime> {
        self.doors.get_mut(&ref_form_id)
    }
}

/// Which doors the player left open, by ref form ID. Survives
/// scene transitions (it is inserted once at app build, never by
/// the scene build): a door left open stays open when the player
/// comes back. Each side of a load door is its own ref with its
/// own state — opening the outside door does not open the inside
/// one.
#[derive(Resource, Default, Debug)]
pub struct DoorMemory {
    pub open: HashSet<u32>,
}

/// Swing a panel's transform about its hinge: `T(hinge) *
/// R_y(angle) * T(-hinge) * closed`. Pure — unit-tested.
pub fn swing_transform(closed: &Transform, hinge: Vec3, angle: f32) -> Transform {
    let rot = bevy::math::Quat::from_rotation_y(angle);
    Transform {
        translation: hinge + rot * (closed.translation - hinge),
        rotation: rot * closed.rotation,
        scale: closed.scale,
    }
}

/// True when the segment `prev -> now` crosses the doorway plane
/// inside the doorway rectangle (within the width + margin
/// laterally, within the doorway height vertically). Pure —
/// unit-tested. Both positions are feet positions in Bevy metres.
pub fn doorway_crossing(door: &DoorRuntime, prev: Vec3, now: Vec3) -> bool {
    let d_prev = (prev - door.plane_point).dot(door.plane_normal);
    let d_now = (now - door.plane_point).dot(door.plane_normal);
    // Opposite signs = crossed. On the plane exactly (0.0) is not
    // a crossing — the next frame will show a side.
    if d_prev == 0.0 || d_now == 0.0 || d_prev.signum() == d_now.signum() {
        return false;
    }
    // Crossing point, interpolated along the segment.
    let t = d_prev / (d_prev - d_now);
    let point = prev + (now - prev) * t;
    let lateral = (point - door.plane_point).dot(door.lateral).abs();
    if lateral > door.width / 2.0 + DOORWAY_MARGIN_M {
        return false;
    }
    if point.y < door.base_y - DOORWAY_BELOW_M || point.y > door.base_y + DOORWAY_HEIGHT_M {
        return false;
    }
    true
}

/// True when the move `current -> next` would carry the player
/// through a door that is still closed (not open enough). Pure —
/// unit-tested.
pub fn door_blocks_move(door: &DoorRuntime, current: Vec3, next: Vec3) -> bool {
    !door.is_open_enough() && doorway_crossing(door, current, next)
}

/// USE-transition decision for a swinging load door: the
/// transition fires iff the door has an XTEL, is open enough,
/// and a USE press requested it (`transition_requested`, set by
/// `door_use` on the opening press). The request is CONSUMED on
/// firing, so a second check cannot re-fire — the duplicate
/// guard. A failed check leaves the request set: the door is
/// still swinging open, and the transition fires the frame it
/// reaches open_enough. No doorway-plane crossing is required:
/// in Skyrim, USE on a load door transitions immediately (Dylan
/// 2026-11-20) — the M15 crossing gate stranded the player in
/// the Trader (v0.4.19 run #2: exit door open_enough twice, no
/// transition, because the player never walked through the
/// plane). Non-XTEL doors never request, so they are
/// unaffected. Unit-tested.
pub fn use_door_fires(door: &mut DoorRuntime) -> bool {
    if !door.has_xtel || !door.is_open_enough() || !door.transition_requested {
        return false;
    }
    door.transition_requested = false;
    true
}

/// The height of the surface the player is standing on, in Bevy
/// metres: the greatest `FloorGrid` height at the feet that is
/// ≤ feet + STEP_HEIGHT — the same step-adjusted probe movement
/// uses (`player.rs`), so a grounded player's floor is their
/// support even on a slope, and a jump or fall past a doorway
/// does not change which floor the player belongs to mid-air.
/// With no grid, or no recorded height at or below the probe
/// (grid hole, exterior terrain cell), the feet themselves are
/// the floor. Pure — unit-tested.
pub fn player_floor_height(grid: Option<&crate::scene::FloorGrid>, feet: Vec3) -> f32 {
    let Some(grid) = grid else {
        return feet.y;
    };
    let probe = feet.y + crate::player::STEP_HEIGHT;
    grid.heights_at(feet.x, feet.z)
        .iter()
        .copied()
        .filter(|h| *h <= probe)
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(feet.y)
}

/// The height of the surface a door serves, in Bevy metres: the
/// `FloorGrid` height at the door's position CLOSEST to the
/// door's authored base height — the ref height selects which of
/// the stacked surfaces in that cell is this door's floor. With
/// no grid, or no recorded height in the cell, the authored base
/// height itself. Pure — unit-tested.
pub fn door_floor_height(door: &DoorRuntime, grid: Option<&crate::scene::FloorGrid>) -> f32 {
    let Some(grid) = grid else {
        return door.base_y;
    };
    grid.heights_at(door.plane_point.x, door.plane_point.z)
        .iter()
        .copied()
        .min_by(|a, b| {
            (a - door.base_y)
                .abs()
                .partial_cmp(&(b - door.base_y).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(door.base_y)
}

/// How one door's floor relates to the player's floor (§134 door
/// fix). Doors are floor-anchored objects: targeting compares
/// FLOORS, not the eye — the eye rule it replaces admitted the
/// Riverwood Trader's upper door from the ground floor (3.43 m
/// above the feet is only 1.73 m above the eye).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoorFloorRelation {
    /// Height of the surface the player is standing on.
    pub player_floor_y: f32,
    /// Height of the surface the door serves.
    pub door_floor_y: f32,
    /// `player_floor_y - door_floor_y` (signed).
    pub signed_delta: f32,
    /// `signed_delta.abs()`.
    pub floor_delta: f32,
    /// The door is on a reachable level: the signed delta lies
    /// in the doorway's own crossing window,
    /// `[-DOORWAY_BELOW_M, +DOORWAY_HEIGHT_M]`.
    pub reachable: bool,
    /// The two surfaces are within one walkable step
    /// (STEP_HEIGHT) — the same level for targeting purposes.
    pub same_floor: bool,
}

/// The floor relation between the player at `feet` and one door.
/// Pure — unit-tested.
pub fn door_floor_relation(
    door: &DoorRuntime,
    grid: Option<&crate::scene::FloorGrid>,
    feet: Vec3,
) -> DoorFloorRelation {
    let player_floor_y = player_floor_height(grid, feet);
    let door_floor_y = door_floor_height(door, grid);
    let signed_delta = player_floor_y - door_floor_y;
    let floor_delta = signed_delta.abs();
    DoorFloorRelation {
        player_floor_y,
        door_floor_y,
        signed_delta,
        floor_delta,
        reachable: (-DOORWAY_BELOW_M..=DOORWAY_HEIGHT_M).contains(&signed_delta),
        same_floor: floor_delta <= crate::player::STEP_HEIGHT,
    }
}

/// THE shared door resolver (§134 door fix): the one
/// candidate-filtering/ranking implementation behind both the
/// USE action (`nearest_door_in_range`) and the crosshair
/// (`nearest_door_in_range_facing`) — §94 point 4. `forward:
/// None` is action mode (no facing test); `forward: Some(v)` is
/// crosshair mode (the facing cone is required). Gates, in
/// order: horizontal distance from the feet ≤ USE_RANGE_M;
/// floor reachability (`door_floor_relation` — replaces the old
/// eye gate for doors; the eye rule stays in
/// `interact.rs::in_use_range`, where pickups/containers/NPCs
/// belong); the facing test in crosshair mode only. Ranking is
/// lexicographic and deterministic: same-floor tier first
/// (|Δ| ≤ STEP_HEIGHT), then smaller |Δ|, then smaller 3D
/// distance from the feet (the pre-fix ranking metric), then
/// smaller ref form ID (the pre-fix code resolved exact ties by
/// HashMap iteration order). Pure — unit-tested.
pub fn resolve_door_target(
    doors: &Doors,
    grid: Option<&crate::scene::FloorGrid>,
    feet: Vec3,
    forward: Option<Vec3>,
) -> Option<u32> {
    // (ref, same-floor tier, |Δ|, 3D distance) — compared
    // lexicographically; the ref ID breaks exact ties.
    let mut best: Option<(u32, bool, f32, f32)> = None;
    for (ref_form_id, door) in &doors.doors {
        let dx = feet.x - door.plane_point.x;
        let dz = feet.z - door.plane_point.z;
        let horizontal = (dx * dx + dz * dz).sqrt();
        if horizontal > USE_RANGE_M {
            continue;
        }
        let relation = door_floor_relation(door, grid, feet);
        if !relation.reachable {
            continue;
        }
        if let Some(forward) = forward {
            if !crate::dialogue::is_facing_target(feet, forward, door.plane_point) {
                continue;
            }
        }
        let dy = feet.y - door.plane_point.y;
        let dist3d = (dx * dx + dy * dy + dz * dz).sqrt();
        let candidate = (*ref_form_id, relation.same_floor, relation.floor_delta, dist3d);
        // Lexicographic: same-floor tier, then |Δ|, then 3D
        // distance, then ref ID.
        let better = match best {
            None => true,
            Some((best_id, best_same, best_delta, best_dist)) => {
                if candidate.1 != best_same {
                    candidate.1
                } else if candidate.2 != best_delta {
                    candidate.2 < best_delta
                } else if candidate.3 != best_dist {
                    candidate.3 < best_dist
                } else {
                    candidate.0 < best_id
                }
            }
        };
        if better {
            best = Some(candidate);
        }
    }
    best.map(|(id, _, _, _)| id)
}

/// Action-mode wrapper over `resolve_door_target` (no facing
/// test): what a USE press targets. `door_use` and the
/// pickup/container suppression checks all call this, so a press
/// is spent by exactly the door the suppression checks see.
pub fn nearest_door_in_range(
    doors: &Doors,
    grid: Option<&crate::scene::FloorGrid>,
    feet: Vec3,
) -> Option<u32> {
    resolve_door_target(doors, grid, feet, None)
}

/// Crosshair-mode wrapper over `resolve_door_target` (facing
/// required): the door the crosshair names — the same gates and
/// ranking as the action, so the name matches the press (§94
/// point 4). Moved here from `ruffle.rs`, whose horizontal-only
/// duplicate is deleted.
pub fn nearest_door_in_range_facing(
    doors: &Doors,
    grid: Option<&crate::scene::FloorGrid>,
    feet: Vec3,
    forward: Vec3,
) -> Option<u32> {
    resolve_door_target(doors, grid, feet, Some(forward))
}

/// The door-targeting inputs bundled as one `SystemParam`: the
/// pickup/container USE systems sit at Bevy's 16-parameter cap,
/// so the floor grid cannot arrive as a new parameter there.
/// Both accessors go through the shared resolver, so suppression
/// checks and the crosshair can never drift from `door_use`.
#[derive(SystemParam)]
pub struct DoorTargeting<'w> {
    doors: Option<Res<'w, Doors>>,
    floor_grid: Option<Res<'w, crate::scene::FloorGrid>>,
}

impl DoorTargeting<'_> {
    /// The door a USE press at `feet` would target, if any.
    pub fn action_target(&self, feet: Vec3) -> Option<u32> {
        self.doors.as_deref().and_then(|doors| {
            nearest_door_in_range(doors, self.floor_grid.as_deref(), feet)
        })
    }

    /// The door the crosshair at `feet` facing `forward` names,
    /// if any.
    pub fn facing_target(&self, feet: Vec3, forward: Vec3) -> Option<u32> {
        self.doors.as_deref().and_then(|doors| {
            nearest_door_in_range_facing(doors, self.floor_grid.as_deref(), feet, forward)
        })
    }
}

/// The USE-target geometry for one door (Order 8): horizontal
/// distance from the feet, vertical distance from the EYE (feet
/// + EYE_HEIGHT) and from the FEET, and the 3D distance from
/// the feet. The two verticals differ by exactly EYE_HEIGHT
/// when the door is below the eye. Both are logged because the
/// order asked for feet-to-door and the pre-§134 gate used the
/// eye; the floor-aware gate's own quantities are logged
/// alongside (see `door_use`). Pure — unit-tested with the
/// Trader's real stacked trigger positions.
pub fn door_target_distances(feet: Vec3, plane_point: Vec3) -> (f32, f32, f32, f32) {
    let dx = feet.x - plane_point.x;
    let dz = feet.z - plane_point.z;
    let horizontal = (dx * dx + dz * dz).sqrt();
    let eye_y = feet.y + crate::player::EYE_HEIGHT;
    let vertical_eye = (eye_y - plane_point.y).abs();
    let vertical_feet = (feet.y - plane_point.y).abs();
    let dy = feet.y - plane_point.y;
    let dist3d = (dx * dx + dy * dy + dz * dz).sqrt();
    (horizontal, vertical_eye, vertical_feet, dist3d)
}

/// USE (E on keyboard, the USE touch button): toggle the nearest
/// door in range open/closed. The target flips immediately; the
/// swing animates in `door_swing`. The memory records the intent
/// so the door stays as left across transitions. Gated on every
/// menu (UI milestone 2 fixes the M17 wart: `door_use` used to
/// fire with the inventory, dialogue, pause screen, or character
/// menu open — E/USE belongs to the menu then, not the door).
#[allow(clippy::too_many_arguments)]
pub(crate) fn door_use(
    keyboard: Res<ButtonInput<KeyCode>>,
    touch: Option<Res<TouchInputState>>,
    player: Query<&Transform, With<Player>>,
    mut doors: Option<ResMut<Doors>>,
    floor_grid: Option<Res<crate::scene::FloorGrid>>,
    mut memory: ResMut<DoorMemory>,
    inventory_open: Option<Res<crate::inventory::InventoryOpen>>,
    dialogue_open: Option<Res<crate::dialogue::DialogueOpen>>,
    pause_open: Option<Res<crate::pause::PauseOpen>>,
    character_open: Option<Res<crate::character::CharacterMenuOpen>>,
    mut press_log: Option<ResMut<crate::touch::PressLog>>,
) {
    let use_pressed = keyboard.just_pressed(KeyCode::KeyE)
        || touch.as_deref().map(|t| t.use_pressed).unwrap_or(false);
    if !use_pressed {
        return;
    }
    if inventory_open.map(|o| o.0).unwrap_or(false)
        || dialogue_open.map(|o| o.0).unwrap_or(false)
        || pause_open.map(|o| o.0).unwrap_or(false)
        || character_open.map(|o| o.0).unwrap_or(false)
    {
        return;
    }
    let Some(doors) = doors.as_deref_mut() else {
        return;
    };
    let Ok(player_transform) = player.single() else {
        return;
    };
    let feet = Vec3::new(
        player_transform.translation.x,
        player_transform.translation.y - crate::player::EYE_HEIGHT,
        player_transform.translation.z,
    );
    let grid = floor_grid.as_deref();
    let Some(ref_form_id) = nearest_door_in_range(doors, grid, feet) else {
        return;
    };
    let Some(door_ref) = doors.doors.get(&ref_form_id) else {
        return;
    };
    // Order 8: log the press-time targeting geometry — the ref,
    // the horizontal + vertical components, and the 3D ranking
    // distance. This is the evidence that settles which door a
    // USE press targeted (the Trader's stacked doors are ~1 m
    // apart horizontally, 3.4 m vertically). The `press: use`
    // line below is unchanged. §134: the floor terms are
    // APPENDED (support height, door floor height, and their
    // delta — the quantities the floor-aware resolver gates on),
    // so the existing fields keep their order and wording.
    let (horizontal, vertical_eye, vertical_feet, dist3d) =
        door_target_distances(feet, door_ref.plane_point);
    let relation = door_floor_relation(door_ref, grid, feet);
    crate::startup_log::log(&format!(
        "use door: target ref {ref_form_id:#010x} horizontal {horizontal:.2} m, vertical (eye) {vertical_eye:.2} m, vertical (feet) {vertical_feet:.2} m, 3D {dist3d:.2} m, floor delta {:.2} m (support {:.2} m, door floor {:.2} m)",
        relation.floor_delta, relation.player_floor_y, relation.door_floor_y
    ));
    let Some(door) = doors.doors.get_mut(&ref_form_id) else {
        return;
    };
    // Skyrim rule (Dylan 2026-11-20): USE on a load door
    // transitions — the player never walks through it. The USE
    // press requests the transition; `door_transition` fires it
    // the frame the swing reaches open_enough
    // (`use_door_fires` consumes the request). An already-open
    // XTEL door takes the request now instead of toggling shut
    // — USE on an open load door transitions in Skyrim, it
    // never closes the door. A closing press clears the
    // request, so a door closed before it opened enough never
    // transitions. Non-XTEL doors never request.
    let (verb, action) = if door.has_xtel && door.is_open_enough() {
        door.transition_requested = true;
        (
            "used",
            format!("door {ref_form_id:#010x} use -> transition requested (already open)"),
        )
    } else {
        let opening = door.target_angle == 0.0;
        door.target_angle = if opening { door.anim.open_angle } else { 0.0 };
        if opening {
            memory.open.insert(ref_form_id);
            if door.has_xtel {
                door.transition_requested = true;
            }
        } else {
            memory.open.remove(&ref_form_id);
            door.transition_requested = false;
        }
        (
            if opening { "opened" } else { "closed" },
            format!(
                "door {:#010x} {}",
                ref_form_id,
                if opening { "opening" } else { "closing" }
            ),
        )
    };
    crate::startup_log::log(&action);
    // Press log: `press: use #N -> opened door 0x...`.
    if let Some(log) = press_log.as_deref_mut() {
        if let Some(count) = log.claim(crate::touch::PressButton::Use) {
            crate::startup_log::log(&crate::touch::PressLog::format_line(
                crate::touch::PressButton::Use,
                count,
                Some(&format!("{verb} door 0x{ref_form_id:08x}")),
            ));
        }
    }
}

/// Animate swinging doors toward their targets at constant
/// angular speed (the NIF's keys are quadratic — a smooth ease —
/// but linear reads fine at 0.6-1.0 s and keeps the math exact:
/// the panel lands exactly on the closed/open angle). Panel
/// transforms update from their stored closed transform + hinge,
/// so a mid-swing reversal never accumulates error.
pub fn door_swing(
    time: Res<Time>,
    mut doors: Option<ResMut<Doors>>,
    mut panels: Query<(&mut Transform, &DoorPanel)>,
) {
    let Some(doors) = doors.as_deref_mut() else {
        return;
    };
    let dt = time.delta_secs();
    for door in doors.doors.values_mut() {
        if (door.angle - door.target_angle).abs() < 1e-6 {
            continue;
        }
        // M1 door diagnosis (2026-11-18): log the moment a door
        // crosses the open-enough threshold — the transition
        // predicate requires it, and the v0.4.13 phone log shows
        // doors opening with no transition following. One line
        // per opening; if the phone log shows open_enough=true
        // with transition_requested=true and still no
        // transition, the failure is in `door_transition` (or
        // the arrival grace), not the swing — and if the request
        // is false, `door_use` never asked (the door opened
        // without a USE press, e.g. from memory).
        let was_open_enough = door.is_open_enough();
        let speed = door.anim.open_angle.abs() / door.anim.duration.max(0.05);
        let step = speed * dt;
        let diff = door.target_angle - door.angle;
        door.angle = if diff.abs() <= step {
            door.target_angle
        } else {
            door.angle + diff.signum() * step
        };
        if !was_open_enough && door.is_open_enough() {
            crate::startup_log::log(&format!(
                "door {:#010x} open_enough (angle {:.2} / {:.2} rad, has_xtel={}, transition_requested={})",
                door.ref_form_id,
                door.angle,
                door.anim.open_angle,
                door.has_xtel,
                door.transition_requested
            ));
        }
    }
    for (mut transform, panel) in panels.iter_mut() {
        let Some(door) = doors.doors.get(&panel.ref_form_id) else {
            continue;
        };
        *transform = swing_transform(&panel.closed, panel.hinge, door.angle * panel.angle_scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_door() -> DoorRuntime {
        // Door at the origin, facing +Z (plane normal +Z),
        // doorway along X, 1.37 m wide, base at y = 0.
        DoorRuntime {
            ref_form_id: 0x13419,
            anim: DoorAnim {
                open_angle: -0.31415927,
                duration: 0.6,
            },
            width: 1.37,
            plane_point: Vec3::ZERO,
            plane_normal: Vec3::Z,
            lateral: Vec3::X,
            base_y: 0.0,
            has_xtel: true,
            transition_requested: false,
            angle: 0.0,
            target_angle: 0.0,
        }
    }

    #[test]
    fn hinge_node_names() {
        assert!(is_hinge_node("Door"));
        assert!(is_hinge_node("Door01"));
        assert!(is_hinge_node("Door02"));
        assert!(is_hinge_node("LeftDoor"));
        assert!(is_hinge_node("LeftDoor01"));
        assert!(is_hinge_node("RightDoor"));
        assert!(is_hinge_node("RightDoor01"));
        assert!(!is_hinge_node("DoorBlack"));
        assert!(!is_hinge_node("LeftDoorBlack"));
        assert!(!is_hinge_node("RightDoorA"));
        assert!(!is_hinge_node("FarmhouseLDoor01"));
        assert!(!is_hinge_node(""));
        assert!(!is_hinge_node("DoorA"));
    }

    #[test]
    fn panel_angle_scale_secret_door() {
        // The secret door's door-level anim is -101.2 deg (the
        // first widest Open sequence). The linkage gives the left
        // panel -101.2 deg (scale +1.0, swings with the door)
        // and the right panel +101.2 deg (scale -1.0, swings the
        // opposite way).
        let door_angle = -1.7671;
        assert!((panel_angle_scale(Some(-1.7671), door_angle) - 1.0).abs() < 1e-6);
        assert!((panel_angle_scale(Some(1.7671), door_angle) - (-1.0)).abs() < 1e-6);
        // No sequence entry for this panel: swings with the door.
        assert_eq!(panel_angle_scale(None, door_angle), 1.0);
        // Degenerate door angle: no division, swings with the door.
        assert_eq!(panel_angle_scale(Some(1.7671), 0.0), 1.0);
        // A single-panel door: its node angle IS the door angle.
        assert!((panel_angle_scale(Some(-0.31415927), -0.31415927) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn double_door_panels_swing_opposite_into_the_room() {
        // Secret door geometry (Skyrim units -> Bevy metres):
        // left hinge (-39.8, -33.0, 101.9), right hinge
        // (39.8, -33.0, 101.9), both panels' free edges at x = 0
        // (the middle). The door animates to -101.2 deg; the
        // left panel takes scale +1.0, the right -1.0. Both free
        // edges must move toward Bevy +Z (Skyrim -Y, INTO the
        // room — the linkage's answer, not the +Y invariant's)
        // and fold back past their hinges, leaving the doorway
        // open instead of crossing through each other.
        let door_angle = -1.7671;
        let left_scale = panel_angle_scale(Some(-1.7671), door_angle);
        let right_scale = panel_angle_scale(Some(1.7671), door_angle);
        let closed = Transform::IDENTITY;
        let left_hinge = Vec3::new(-39.8 / 70.0, 101.9 / 70.0, 33.0 / 70.0);
        let right_hinge = Vec3::new(39.8 / 70.0, 101.9 / 70.0, 33.0 / 70.0);
        let free_edge = Vec3::new(0.0, 101.9 / 70.0, 33.0 / 70.0);
        let left_swung = swing_transform(&closed, left_hinge, door_angle * left_scale);
        let right_swung = swing_transform(&closed, right_hinge, door_angle * right_scale);
        let left_moved = left_swung.transform_point(free_edge);
        let right_moved = right_swung.transform_point(free_edge);
        // Both free edges moved into the room (+Z) by ~0.56 m.
        assert!(left_moved.z > free_edge.z + 0.5, "left {left_moved:?}");
        assert!(right_moved.z > free_edge.z + 0.5, "right {right_moved:?}");
        // And folded back past their own hinges, apart — the
        // doorway between them is open, not crossed.
        assert!(left_moved.x < left_hinge.x, "left {left_moved:?}");
        assert!(right_moved.x > right_hinge.x, "right {right_moved:?}");
        assert!(right_moved.x - left_moved.x > 1.3);
    }

    #[test]
    fn swing_transform_keeps_hinge_fixed() {
        let closed = Transform::IDENTITY;
        let hinge = Vec3::new(0.686, 1.257, -0.057);
        for angle in [-0.314, -1.606, 0.5, -3.0] {
            let swung = swing_transform(&closed, hinge, angle);
            // The hinge point itself does not move.
            let moved = swung.transform_point(hinge);
            assert!((moved - hinge).length() < 1e-5, "angle {angle}: {moved:?}");
        }
    }

    #[test]
    fn swing_transform_moves_free_edge_like_the_nif() {
        // FarmhouseLDoor01 geometry: hinge at (48, 4, 88) Skyrim
        // units, panel free edge 96 units in -X from it. The NIF's
        // -18 deg rotation about Z moves the free edge toward
        // Skyrim +Y (computed from the rotation matrix by hand).
        // Bevy -Z IS Skyrim +Y, so the Bevy swing must move the
        // free edge toward -Z — the un-negated angle.
        let closed = Transform::IDENTITY;
        let hinge = Vec3::new(48.0 / 70.0, 88.0 / 70.0, -4.0 / 70.0);
        let free_edge = Vec3::new(-48.0 / 70.0, 88.0 / 70.0, -4.0 / 70.0);
        let swung = swing_transform(&closed, hinge, -0.31415927);
        let moved = swung.transform_point(free_edge);
        // Free edge moved toward -Z (Skyrim +Y), as the NIF does.
        assert!(moved.z < free_edge.z - 0.3, "moved {moved:?}");
        // And stayed at the same height and near the same radius.
        assert!((moved.y - free_edge.y).abs() < 1e-5);
        let r0 = (free_edge - hinge).length();
        let r1 = (moved - hinge).length();
        assert!((r0 - r1).abs() < 1e-5);
    }

    #[test]
    fn doorway_crossing_fires_on_walk_through() {
        let door = test_door();
        // Straight through the middle.
        assert!(doorway_crossing(
            &door,
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 0.0, 1.0)
        ));
        // Approaching but not crossing.
        assert!(!doorway_crossing(
            &door,
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 0.0, -0.5)
        ));
        // Crossing outside the doorway width (around the side).
        assert!(!doorway_crossing(
            &door,
            Vec3::new(2.0, 0.0, -1.0),
            Vec3::new(2.0, 0.0, 1.0)
        ));
        // Crossing above the doorway (flying over the door).
        assert!(!doorway_crossing(
            &door,
            Vec3::new(0.0, 3.0, -1.0),
            Vec3::new(0.0, 3.0, 1.0)
        ));
        // Walking back the other way also crosses.
        assert!(doorway_crossing(
            &door,
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, -1.0)
        ));
    }

    #[test]
    fn door_blocks_move_closed_vs_open() {
        let mut door = test_door();
        let from = Vec3::new(0.0, 0.0, -1.0);
        let to = Vec3::new(0.0, 0.0, 1.0);
        // Closed: blocked.
        assert!(door_blocks_move(&door, from, to));
        // A crack (less than half the 18 deg swing): still blocked.
        door.angle = -0.1;
        assert!(door_blocks_move(&door, from, to));
        // Past half swing: walk through.
        door.angle = -0.2;
        assert!(!door_blocks_move(&door, from, to));
        // Fully open: walk through.
        door.angle = -0.31415927;
        assert!(!door_blocks_move(&door, from, to));
    }

    #[test]
    fn use_door_fires_xtel_open_requested_fires() {
        let mut door = test_door();
        // Past half swing + a USE request: the transition fires
        // — with no feet involved at all. Standing still in
        // front of the door is exactly the Skyrim case (the
        // Trader exit, v0.4.19 run #2).
        door.angle = -0.2;
        door.transition_requested = true;
        assert!(use_door_fires(&mut door));
        // The request was consumed by the firing.
        assert!(!door.transition_requested);
        // Fully open + requested: also fires.
        door.angle = -0.31415927;
        door.transition_requested = true;
        assert!(use_door_fires(&mut door));
    }

    #[test]
    fn use_door_fires_no_request_never_fires() {
        let mut door = test_door();
        // Open, but no USE press ever asked (a door left open
        // from memory, or opened by the scene build): no
        // transition — the player must USE the door.
        door.angle = -0.31415927;
        assert!(!use_door_fires(&mut door));
        assert!(!door.transition_requested);
    }

    #[test]
    fn use_door_fires_not_open_enough_never_fires() {
        let mut door = test_door();
        door.transition_requested = true;
        // Closed + requested: no transition — the open_enough
        // validation is preserved.
        assert!(!use_door_fires(&mut door));
        // A crack (less than half the 18 deg swing): still no
        // transition.
        door.angle = -0.1;
        assert!(!use_door_fires(&mut door));
        // A failed check leaves the request set: the door is
        // still swinging open, and the transition fires the
        // frame it reaches open_enough.
        assert!(door.transition_requested);
        door.angle = -0.2;
        assert!(use_door_fires(&mut door));
    }

    #[test]
    fn use_door_fires_no_xtel_never_fires() {
        let mut door = test_door();
        // A swinging room door (no XTEL) never transitions,
        // however open — the player just walks through it.
        // `door_use` never sets the request for one, but the
        // predicate must not fire even if the flag were set.
        door.has_xtel = false;
        door.angle = -0.31415927;
        door.transition_requested = true;
        assert!(!use_door_fires(&mut door));
    }

    #[test]
    fn use_door_fires_duplicate_never_fires() {
        let mut door = test_door();
        door.angle = -0.31415927;
        door.transition_requested = true;
        // First check fires and consumes the request; a second
        // check — the duplicate — does not fire.
        assert!(use_door_fires(&mut door));
        assert!(!use_door_fires(&mut door));
    }

    #[test]
    fn doorway_crossing_from_below_within_two_metres() {
        // The inn-return geometry (ex-crossing predicate test,
        // kept on `doorway_crossing` where the window lives —
        // it still gates `door_blocks_move`): the porch is
        // 1.35 m above the street, so a player crossing the
        // doorway plane from street level (feet at base_y -
        // 1.35) must still cross. Beyond 2.0 m below, no cross.
        let door = test_door();
        // Street level: crosses.
        assert!(doorway_crossing(
            &door,
            Vec3::new(0.0, -1.35, -1.0),
            Vec3::new(0.0, -1.35, 1.0)
        ));
        // Just inside the window: crosses.
        assert!(doorway_crossing(
            &door,
            Vec3::new(0.0, -1.99, -1.0),
            Vec3::new(0.0, -1.99, 1.0)
        ));
        // Beyond the window: no cross.
        assert!(!doorway_crossing(
            &door,
            Vec3::new(0.0, -2.01, -1.0),
            Vec3::new(0.0, -2.01, 1.0)
        ));
    }

    #[test]
    fn nearest_door_picks_the_closest_in_range() {
        let mut doors = Doors::default();
        let mut near = test_door();
        near.ref_form_id = 0x1;
        near.plane_point = Vec3::new(1.0, 0.0, 0.0);
        near.base_y = 0.0;
        let mut far = test_door();
        far.ref_form_id = 0x2;
        far.plane_point = Vec3::new(2.0, 0.0, 0.0);
        far.base_y = 0.0;
        let mut out = test_door();
        out.ref_form_id = 0x3;
        out.plane_point = Vec3::new(10.0, 0.0, 0.0);
        out.base_y = 0.0;
        doors.doors.insert(0x1, near);
        doors.doors.insert(0x2, far);
        doors.doors.insert(0x3, out);
        assert_eq!(nearest_door_in_range(&doors, None, Vec3::ZERO), Some(0x1));
        assert_eq!(
            nearest_door_in_range(&doors, None, Vec3::new(20.0, 0.0, 0.0)),
            None
        );
    }

    /// The Riverwood Trader's two load doors, real trigger
    /// positions from Skyrim.esm (probe 2026-11-20): ~1 m apart
    /// horizontally, 3.43 m apart vertically. `base_y` is set
    /// from the plane point, exactly as `DoorRuntime::new` sets
    /// it from the ref transform in production.
    fn trader_doors() -> Doors {
        let mut doors = Doors::default();
        let mut upper = test_door();
        upper.ref_form_id = 0x70e68;
        upper.plane_point =
            crate::coords::to_bevy_position([-191.4, -449.7, 240.0]);
        upper.base_y = upper.plane_point.y;
        let mut lower = test_door();
        lower.ref_form_id = 0x133e9;
        lower.plane_point =
            crate::coords::to_bevy_position([-191.3, -516.9, -0.0]);
        lower.base_y = lower.plane_point.y;
        doors.doors.insert(0x70e68, upper);
        doors.doors.insert(0x133e9, lower);
        doors
    }

    fn trader_upper_point() -> Vec3 {
        crate::coords::to_bevy_position([-191.4, -449.7, 240.0])
    }

    fn trader_lower_point() -> Vec3 {
        crate::coords::to_bevy_position([-191.3, -516.9, -0.0])
    }

    #[test]
    fn nearest_door_stacked_trader_doors_each_floor_wins_its_own() {
        // U3 + U4 (§134 test plan): at either Trader door, that
        // floor's door wins. Horizontal-only ranking let a USE
        // press on one floor target the other floor's door
        // (Dylan 2026-11-20: the bottom door put him upstairs);
        // the eye gate + 3D ranking (95aa155) fixed the
        // at-the-door cases but not §89's — the floor gate now
        // hard-rejects the other floor's door in both directions
        // (Δ = ∓3.43 m, outside [-2.0, +2.6]).
        let doors = trader_doors();
        // Ground floor, standing at the bottom door (U3).
        assert_eq!(
            nearest_door_in_range(&doors, None, trader_lower_point()),
            Some(0x133e9)
        );
        // Upper floor, standing at the upper door (U4).
        assert_eq!(
            nearest_door_in_range(&doors, None, trader_upper_point()),
            Some(0x70e68)
        );
    }

    #[test]
    fn door_well_above_the_players_floor_is_unreachable() {
        // The pre-fix form of this test measured the EYE gate
        // (feet 3.3 m above the door = eye 5.0 m above it). The
        // eye gate is deleted for doors; the floor rule reaches
        // the same verdict by its own mechanism: with no grid
        // the feet are the player's floor, so Δ = +3.3 m exceeds
        // the +2.6 m reachability bound.
        let mut doors = Doors::default();
        let mut below = test_door();
        below.ref_form_id = 0x1;
        below.plane_point = Vec3::new(0.0, 0.0, 0.0);
        below.base_y = 0.0;
        doors.doors.insert(0x1, below);
        assert_eq!(
            nearest_door_in_range(&doors, None, Vec3::new(0.0, 3.3, 0.0)),
            None
        );
    }

    #[test]
    fn nearest_door_single_door_behavior_unchanged() {
        let mut doors = Doors::default();
        let mut only = test_door();
        only.ref_form_id = 0x1;
        only.plane_point = Vec3::new(1.0, 0.0, 0.0);
        only.base_y = 0.0;
        doors.doors.insert(0x1, only);
        // In range: picked, as before.
        assert_eq!(nearest_door_in_range(&doors, None, Vec3::ZERO), Some(0x1));
        // Beyond horizontal range: none, as before.
        assert_eq!(
            nearest_door_in_range(&doors, None, Vec3::new(20.0, 0.0, 0.0)),
            None
        );
    }

    #[test]
    fn s89_regression_ground_door_in_range_wins() {
        // U1 (§134 test plan): the §89 phone geometry — feet on
        // the ground floor at the upper door's logged distances
        // (horizontal 1.91 m, feet-vertical 3.43 m, 3D 3.92 m),
        // with the ground door also inside horizontal range
        // (2.14 m). The pre-fix resolver returned the UPPER door
        // here (USE #9, §89). The upper door's floor relation
        // must be unreachable (Δ = -3.43 < -2.0) and the press
        // must land on the ground door.
        let doors = trader_doors();
        let upper = trader_upper_point();
        let feet = Vec3::new(upper.x + 1.91, 0.0, upper.z);
        let upper_door = doors.get(0x70e68).unwrap();
        let relation = door_floor_relation(upper_door, None, feet);
        assert!(!relation.reachable, "relation {relation:?}");
        assert!((relation.signed_delta - (-3.43)).abs() < 0.01);
        assert_eq!(
            nearest_door_in_range(&doors, None, feet),
            Some(0x133e9)
        );
    }

    #[test]
    fn s89_regression_ground_door_out_of_range_is_none() {
        // U2 (§134 test plan): the same §89 feet with the ground
        // door beyond horizontal range (2.87 m). The correct
        // answer is NO door — never the upper door, which is
        // what the pre-fix code returned by construction.
        let doors = trader_doors();
        let upper = trader_upper_point();
        // 1.91 m from the upper door's XZ (the §89 horizontal),
        // on the side away from the ground door.
        let feet = Vec3::new(upper.x, 0.0, upper.z - 1.91);
        assert_eq!(nearest_door_in_range(&doors, None, feet), None);
        // And the facing (crosshair) mode agrees.
        let forward = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(
            nearest_door_in_range_facing(&doors, None, feet, forward),
            None
        );
    }

    #[test]
    fn upper_floor_player_gets_the_upper_door() {
        // U5 (§134 test plan): feet on the upper floor within
        // horizontal range of both doors' XZs. The upper door
        // wins; the ground door's relation is unreachable
        // (Δ = +3.43 > +2.6) — the symmetric arm of §89.
        let doors = trader_doors();
        let upper = trader_upper_point();
        let feet = Vec3::new(upper.x + 1.0, upper.y, upper.z);
        let lower_door = doors.get(0x133e9).unwrap();
        let relation = door_floor_relation(lower_door, None, feet);
        assert!(!relation.reachable, "relation {relation:?}");
        assert!((relation.signed_delta - 3.43).abs() < 0.01);
        assert_eq!(
            nearest_door_in_range(&doors, None, feet),
            Some(0x70e68)
        );
    }

    #[test]
    fn porch_and_reachability_boundaries() {
        // U7 (§134 test plan): a single door, no grid (the feet
        // are the player's floor). The inn porch approach —
        // support 1.35 m below the door floor — is inside the
        // reachability interval and selected. The interval
        // endpoints are the doorway constants themselves:
        // exactly -2.0 / +2.6 reachable, 0.01 beyond not.
        let mut doors = Doors::default();
        let mut only = test_door();
        only.ref_form_id = 0x1;
        only.plane_point = Vec3::new(1.0, 0.0, 0.0);
        only.base_y = 0.0;
        doors.doors.insert(0x1, only);
        let at = |y: f32| nearest_door_in_range(&doors, None, Vec3::new(0.0, y, 0.0));
        assert_eq!(at(-1.35), Some(0x1), "porch approach");
        assert_eq!(at(-2.0), Some(0x1), "lower endpoint inclusive");
        assert_eq!(at(-2.01), None, "below the interval");
        assert_eq!(at(2.6), Some(0x1), "upper endpoint inclusive");
        assert_eq!(at(2.61), None, "above the interval");
    }

    #[test]
    fn facing_mode_parity_and_facing_away() {
        // U8, doors half (§134 test plan): action and facing
        // modes return the same ref when the player faces the
        // correct-floor door; facing away, the facing mode
        // returns None while the action mode still returns the
        // door (P12/P13 — the modes may differ ONLY by the
        // facing test).
        let doors = trader_doors();
        let lower = trader_lower_point();
        // 1.5 m from the ground door, on the ground floor.
        let feet = Vec3::new(lower.x + 1.5, 0.0, lower.z);
        let toward = Vec3::new(-1.0, 0.0, 0.0);
        let away = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(nearest_door_in_range(&doors, None, feet), Some(0x133e9));
        assert_eq!(
            nearest_door_in_range_facing(&doors, None, feet, toward),
            Some(0x133e9)
        );
        assert_eq!(nearest_door_in_range_facing(&doors, None, feet, away), None);
        assert_eq!(nearest_door_in_range(&doors, None, feet), Some(0x133e9));
    }

    /// A FloorGrid with two flat stacked surfaces 3.43 m apart
    /// (y = 0 and y = 3.43) over a 4x4 m footprint at the origin.
    fn stacked_floor_grid() -> crate::scene::FloorGrid {
        let bounds = crate::scene::RoomBounds {
            min: Vec3::new(-5.0, -5.0, -5.0),
            max: Vec3::new(5.0, 10.0, 5.0),
            floor_y: 0.0,
        };
        let mut grid = crate::scene::FloorGrid::new(&bounds);
        for y in [0.0, 3.43] {
            // Two up-facing triangles per level (winding chosen
            // so the normals point +Y).
            grid.add_triangle(
                Vec3::new(-2.0, y, -2.0),
                Vec3::new(-2.0, y, 2.0),
                Vec3::new(2.0, y, 2.0),
            );
            grid.add_triangle(
                Vec3::new(-2.0, y, -2.0),
                Vec3::new(2.0, y, 2.0),
                Vec3::new(2.0, y, -2.0),
            );
        }
        grid.finish();
        grid
    }

    #[test]
    fn grid_derived_stacked_floors() {
        // U10 (§134 test plan): floors come from the grid, not
        // raw feet Y. Feet perturbed ±0.2 m (step/slope noise)
        // still read their own surface; each door's floor is the
        // stacked surface nearest its authored base height, even
        // in a shared cell; empty cells fall back to feet/base.
        let grid = stacked_floor_grid();
        let g = Some(&grid);
        // Player floor: lower surface, robust to perturbation.
        assert!((player_floor_height(g, Vec3::new(0.0, 0.0, 0.0)) - 0.0).abs() < 1e-4);
        assert!((player_floor_height(g, Vec3::new(0.0, 0.2, 0.0)) - 0.0).abs() < 1e-4);
        assert!((player_floor_height(g, Vec3::new(0.0, -0.2, 0.0)) - 0.0).abs() < 1e-4);
        // Player floor: upper surface, robust to perturbation.
        assert!((player_floor_height(g, Vec3::new(0.0, 3.43, 0.0)) - 3.43).abs() < 1e-4);
        assert!((player_floor_height(g, Vec3::new(0.0, 3.63, 0.0)) - 3.43).abs() < 1e-4);
        assert!((player_floor_height(g, Vec3::new(0.0, 3.23, 0.0)) - 3.43).abs() < 1e-4);
        // Door floors in the same cell: base_y selects the level.
        let mut lower = test_door();
        lower.plane_point = Vec3::new(0.5, 0.0, 0.0);
        lower.base_y = 0.0;
        let mut upper = test_door();
        upper.plane_point = Vec3::new(0.5, 3.43, 0.0);
        upper.base_y = 3.43;
        assert!((door_floor_height(&lower, g) - 0.0).abs() < 1e-4);
        assert!((door_floor_height(&upper, g) - 3.43).abs() < 1e-4);
        // Empty-cell fallbacks (outside the 4x4 footprint):
        // player floor = feet Y, door floor = authored base.
        assert_eq!(player_floor_height(g, Vec3::new(4.0, 1.25, 4.0)), 1.25);
        let mut stray = test_door();
        stray.plane_point = Vec3::new(4.0, 2.5, 4.0);
        stray.base_y = 2.5;
        assert_eq!(door_floor_height(&stray, g), 2.5);
        // No-grid fallbacks.
        assert_eq!(player_floor_height(None, Vec3::new(0.0, 1.25, 0.0)), 1.25);
        assert_eq!(door_floor_height(&stray, None), 2.5);
    }

    #[test]
    fn airborne_feet_keep_the_ground_floor_identity() {
        // U11 (§134 test plan): feet at a jump apex (1.2 m above
        // the ground surface, grid present) still belong to the
        // ground floor — the step-adjusted probe reads the
        // support, not the raw feet Y — and the stacked upper
        // door stays unreachable.
        let grid = stacked_floor_grid();
        let feet = Vec3::new(0.0, 1.2, 0.0);
        assert!((player_floor_height(Some(&grid), feet) - 0.0).abs() < 1e-4);
        let mut doors = Doors::default();
        let mut lower = test_door();
        lower.ref_form_id = 0x1;
        lower.plane_point = Vec3::new(0.5, 0.0, 0.0);
        lower.base_y = 0.0;
        let mut upper = test_door();
        upper.ref_form_id = 0x2;
        upper.plane_point = Vec3::new(0.5, 3.43, 0.0);
        upper.base_y = 3.43;
        doors.doors.insert(0x1, lower);
        doors.doors.insert(0x2, upper);
        assert_eq!(
            nearest_door_in_range(&doors, Some(&grid), feet),
            Some(0x1)
        );
    }

    #[test]
    fn identical_geometry_tie_breaks_on_ref_id() {
        // U12 (§134 test plan): two doors at identical geometry
        // tie on every ranking term; the lower ref ID wins,
        // deterministically, across repeated calls (the pre-fix
        // code resolved ties by HashMap iteration order).
        let mut doors = Doors::default();
        for id in [0x200u32, 0x100] {
            let mut door = test_door();
            door.ref_form_id = id;
            door.plane_point = Vec3::new(1.0, 0.0, 0.0);
            door.base_y = 0.0;
            doors.doors.insert(id, door);
        }
        for _ in 0..3 {
            assert_eq!(
                nearest_door_in_range(&doors, None, Vec3::ZERO),
                Some(0x100)
            );
        }
    }

    #[test]
    fn door_target_distances_reports_all_four_components() {
        // Order 8: the USE-press log's geometry, on the Trader's
        // real stacked doors (same positions as
        // nearest_door_stacked_trader_doors_each_floor_wins_its_own).
        let lower = crate::coords::to_bevy_position([-191.3, -516.9, -0.0]);
        let upper = crate::coords::to_bevy_position([-191.4, -449.7, 240.0]);
        let ground_feet = lower;
        // Standing AT the bottom door: everything is 0 except the
        // eye, which is EYE_HEIGHT above the trigger.
        let (h, ve, vf, d3) = door_target_distances(ground_feet, lower);
        assert!(h.abs() < 0.001);
        assert!((ve - crate::player::EYE_HEIGHT).abs() < 0.001);
        assert!(vf.abs() < 0.001);
        assert!(d3.abs() < 0.001);
        // The same press, measured against the UPPER door: ~1 m
        // away horizontally, 1.73 m above the eye, 3.43 m above
        // the feet — the vertical split the old horizontal-only
        // targeting could not see.
        let (h, ve, vf, d3) = door_target_distances(ground_feet, upper);
        assert!((h - 0.96).abs() < 0.01, "horizontal {h}");
        assert!((ve - 1.73).abs() < 0.01, "vertical (eye) {ve}");
        assert!((vf - 3.43).abs() < 0.01, "vertical (feet) {vf}");
        assert!((d3 - 3.56).abs() < 0.01, "3D {d3}");
    }

    #[test]
    fn open_angle_from_nif_picks_open_sequence() {
        // A synthetic door NIF: Open (Z 0 -> -0.3142 over 0.6 s)
        // then Close (Z -0.3142 -> 0 over 0.6 s), as in
        // FarmhouseLDoor01.nif.
        let key = |time: f32, value: f32| dovah_nif::FloatKey {
            time,
            value,
            fwd_tangent: 0.0,
            bwd_tangent: 0.0,
        };
        let flat = vec![key(0.0, 0.0), key(0.6, 0.0)];
        let open = dovah_nif::TransformDataBlock {
            x_keys: flat.clone(),
            y_keys: flat.clone(),
            z_keys: vec![key(0.0, 0.0), key(0.6, -0.31415927)],
            x_key_type: dovah_nif::KeyInterpolation::Linear,
            y_key_type: dovah_nif::KeyInterpolation::Linear,
            z_key_type: dovah_nif::KeyInterpolation::Linear,
            translation_keys: Vec::new(),
            translation_key_type: dovah_nif::KeyInterpolation::Constant,
        };
        let close = dovah_nif::TransformDataBlock {
            x_keys: flat.clone(),
            y_keys: flat.clone(),
            z_keys: vec![key(0.0, -0.31415927), key(0.6, 0.0)],
            x_key_type: dovah_nif::KeyInterpolation::Linear,
            y_key_type: dovah_nif::KeyInterpolation::Linear,
            z_key_type: dovah_nif::KeyInterpolation::Linear,
            translation_keys: Vec::new(),
            translation_key_type: dovah_nif::KeyInterpolation::Constant,
        };
        let nif = dovah_nif::NifFile {
            version: 0x1402_0007,
            user_version: 12,
            bs_version: 100,
            header_string: String::new(),
            author: String::new(),
            process_script: String::new(),
            export_script: String::new(),
            strings: Vec::new(),
            blocks: vec![
                dovah_nif::Block::TransformData(open),
                dovah_nif::Block::TransformData(close),
            ],
            root_indices: vec![0],
        };
        let (angle, duration) = open_angle_from_nif(&nif).unwrap();
        assert!((angle - (-0.31415927)).abs() < 1e-6);
        assert_eq!(duration, 0.6);
        // No TransformData at all: None (the caller falls back).
        let empty = dovah_nif::NifFile {
            blocks: Vec::new(),
            ..nif
        };
        assert!(open_angle_from_nif(&empty).is_none());
    }

    #[test]
    // -6.2832 is the REAL keyframe value from FarmhouseAnimDoor02's
    // NIF, not a hand-typed approximation of TAU — replacing it
    // with the constant would falsify the test data.
    #[allow(clippy::approx_constant)]
    fn open_angle_from_nif_handles_minus_two_pi_rest() {
        // FarmhouseAnimDoor02 authors its rest state as -2π: Open
        // runs -6.2832 -> -4.6775 (a +92 deg swing from the
        // opposite hinge), Close runs back. The open angle is the
        // DELTA, and rest is tested modulo 2π.
        let key = |time: f32, value: f32| dovah_nif::FloatKey {
            time,
            value,
            fwd_tangent: 0.0,
            bwd_tangent: 0.0,
        };
        let flat = vec![key(0.0, 0.0), key(1.0, 0.0)];
        let open = dovah_nif::TransformDataBlock {
            x_keys: flat.clone(),
            y_keys: flat.clone(),
            z_keys: vec![key(0.0, -6.2832), key(0.83, -4.6251), key(1.0, -4.6775)],
            x_key_type: dovah_nif::KeyInterpolation::Linear,
            y_key_type: dovah_nif::KeyInterpolation::Linear,
            z_key_type: dovah_nif::KeyInterpolation::Linear,
            translation_keys: Vec::new(),
            translation_key_type: dovah_nif::KeyInterpolation::Constant,
        };
        let close = dovah_nif::TransformDataBlock {
            x_keys: flat.clone(),
            y_keys: flat.clone(),
            z_keys: vec![key(0.0, -4.6775), key(1.0, -6.2832)],
            x_key_type: dovah_nif::KeyInterpolation::Linear,
            y_key_type: dovah_nif::KeyInterpolation::Linear,
            z_key_type: dovah_nif::KeyInterpolation::Linear,
            translation_keys: Vec::new(),
            translation_key_type: dovah_nif::KeyInterpolation::Constant,
        };
        let nif = dovah_nif::NifFile {
            version: 0x1402_0007,
            user_version: 12,
            bs_version: 100,
            header_string: String::new(),
            author: String::new(),
            process_script: String::new(),
            export_script: String::new(),
            strings: Vec::new(),
            blocks: vec![
                dovah_nif::Block::TransformData(open),
                dovah_nif::Block::TransformData(close),
            ],
            root_indices: vec![0],
        };
        let (angle, duration) = open_angle_from_nif(&nif).unwrap();
        assert!((angle - 1.6057).abs() < 1e-3, "angle {angle}");
        assert_eq!(duration, 1.0);
    }
}
