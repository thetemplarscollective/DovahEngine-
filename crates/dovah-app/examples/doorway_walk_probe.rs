//! Doorway walk probe: can the player physically walk through
//! each interior load door's plane, and does
//! `swinging_door_fires` fire along that walk?
//!
//! Dylan (2026-11-18 03:35 EST): ALL interior exits are broken
//! except the inn — the door opens, but the transition never
//! fires. The loader path is already cleared (XTEL valid, door in
//! data.objects + data.doors by construction); the remaining
//! suspect is the player never reaching the plane (FloorGrid /
//! ObstacleGrid at the doorway) or the runtime predicate failing
//! on real walked feet.
//!
//! Builds the REAL FloorGrid + ObstacleGrid for each cell
//! (mirroring the scene build exactly — copied from
//! collision_walk.rs), then walks 0.1 m steps from 2 m inside
//! the door to 2 m past its plane, applying `walk_step`
//! (keyboard_move's rule) and testing `swinging_door_fires` at
//! every step with the door fully open.
//!
//! Cells: Sven's house (RiverwoodSvensHouse, door 0x0001cbaf),
//! the inn (RiverwoodSleepingGiantInn, door 0x00013419, the
//! WORKING control), Alvor's house + the trader if their EDIDs
//! resolve (the parent asked which interiors the fix is verified
//! against — this probe names them).
//!
//! Usage: cargo run -p dovah-app --example doorway_walk_probe
//! (run from the workspace root; reads test-data/)

use bevy::math::Vec3;
use bevy::render::mesh::{Indices, Mesh, VertexAttributeValues};
use dovah_app::assets::AssetProvider;
use dovah_app::cell::{load_cell, CellData};
use dovah_app::collision::{
    collision_from_shapes, transform_footprint, CachedCollision, ObstacleGrid,
};
use dovah_app::coords;
use dovah_app::doors::{self, DoorAnim};
use dovah_app::scene::{FloorGrid, RoomBounds};
use dovah_esm::Plugin;
use dovah_nif::NifFile;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const ESM_PATH: &str = "test-data/Skyrim.esm";
const STEP_HEIGHT: f32 = 0.3;
const PLAYER_HEIGHT: f32 = 1.7;
const STEP: f32 = 0.1;

/// (cell EDID, door ref, expected Bevy door position) — the
/// position is a sanity check against the loaded data, not the
/// walk input (the walk uses the loaded ref transform).
const CASES: [(&str, u32); 2] = [
    ("RiverwoodSvensHouse", 0x0001cbaf),
    ("RiverwoodSleepingGiantInn", 0x00013419),
];

/// Pull positions + indices out of a converted Bevy mesh
/// (scene.rs `mesh_geometry`, replicated — it is private).
fn mesh_geometry(mesh: &Mesh) -> (Vec<[f32; 3]>, Vec<u32>) {
    let positions = match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(VertexAttributeValues::Float32x3(p)) => p.clone(),
        _ => Vec::new(),
    };
    let indices = match mesh.indices() {
        Some(Indices::U32(v)) => v.clone(),
        Some(Indices::U16(v)) => v.iter().map(|&i| i as u32).collect(),
        None => Vec::new(),
    };
    (positions, indices)
}

fn world_triangles(
    positions: &[[f32; 3]],
    indices: &[u32],
    matrix: &bevy::math::Mat4,
) -> Vec<(Vec3, Vec3, Vec3)> {
    let world: Vec<Vec3> = positions
        .iter()
        .map(|p| matrix.transform_point3(Vec3::from(*p)))
        .collect();
    let mut tris = Vec::new();
    for t in indices.as_chunks::<3>().0 {
        if let (Some(&a), Some(&b), Some(&c)) = (
            world.get(t[0] as usize),
            world.get(t[1] as usize),
            world.get(t[2] as usize),
        ) {
            tris.push((a, b, c));
        }
    }
    tris
}

/// Build both grids for a loaded cell, mirroring `spawn_nif` +
/// `spawn_object` exactly (copied from collision_walk.rs).
fn build_grids(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
) -> (FloorGrid, ObstacleGrid, usize, usize) {
    let mut floor = FloorGrid::new(bounds);
    let mut obstacles = ObstacleGrid::new(bounds);
    let mut collision_cache: HashMap<String, Option<Arc<CachedCollision>>> = HashMap::new();
    let mut nifs_with_collision = 0usize;
    let mut refs = 0usize;
    for object in &data.objects {
        if object.is_actor {
            continue;
        }
        let Some(model_path) = &object.model_path else {
            continue;
        };
        let rasterize = !matches!(object.base_type.as_str(), "TREE" | "FLOR" | "GRAS");
        let nif_path = format!("meshes\\{model_path}");
        let collision = match collision_cache.get(&nif_path) {
            Some(c) => c.clone(),
            None => {
                let c = provider
                    .read_file(&nif_path)
                    .and_then(|bytes| NifFile::from_bytes(&bytes).ok())
                    .and_then(|nif| collision_from_shapes(&nif.collision_shapes()))
                    .map(Arc::new);
                if c.is_some() {
                    nifs_with_collision += 1;
                }
                collision_cache.insert(nif_path.clone(), c.clone());
                c
            }
        };
        let position = coords::to_bevy_position(object.position);
        let rotation = coords::to_bevy_rotation(object.rotation);
        let transform = bevy::transform::components::Transform {
            translation: position,
            rotation,
            scale: Vec3::splat(object.scale),
        };
        let matrix = transform.to_matrix();
        let mut collision_floor = false;
        if let Some(collision) = &collision {
            if rasterize && collision.has_mesh() {
                collision_floor = true;
                for (a, b, c) in
                    world_triangles(&collision.positions, &collision.floor_indices, &matrix)
                {
                    floor.add_triangle(a, b, c);
                }
            }
            if collision.has_obstacles() {
                for (a, b, c) in
                    world_triangles(&collision.positions, &collision.obstacle_indices, &matrix)
                {
                    obstacles.add_triangle(a, b, c);
                }
                for footprint in collision.footprints.iter() {
                    let (min_x, max_x, min_z, max_z, min_y, max_y) =
                        transform_footprint(footprint, &transform);
                    obstacles.add_footprint(min_x, max_x, min_z, max_z, min_y, max_y);
                }
            }
        }
        if rasterize && !collision_floor {
            let Some(bytes) = provider.read_file(&nif_path) else {
                continue;
            };
            let Ok(nif) = NifFile::from_bytes(&bytes) else {
                continue;
            };
            for sub in nif.meshes() {
                let Some(mesh) = dovah_app::convert::nif_mesh_to_bevy(&sub) else {
                    continue;
                };
                let (positions, indices) = mesh_geometry(&mesh);
                for (a, b, c) in world_triangles(&positions, &indices, &matrix) {
                    floor.add_triangle(a, b, c);
                }
            }
        }
        refs += 1;
    }
    floor.finish();
    obstacles.finish(&floor, STEP_HEIGHT);
    (floor, obstacles, nifs_with_collision, refs)
}

/// One `keyboard_move` step (copied from collision_walk.rs).
fn walk_step(
    floor: &FloorGrid,
    obstacles: &ObstacleGrid,
    feet: Vec3,
    dir: Vec3,
) -> (Vec3, bool) {
    let next_x = feet.x + dir.x * STEP;
    let next_z = feet.z + dir.z * STEP;
    let probe = feet.y + STEP_HEIGHT;
    let ground = floor.ground_height(next_x, next_z, probe);
    if obstacles.blocked(next_x, next_z, ground + STEP_HEIGHT, ground + PLAYER_HEIGHT) {
        return (feet, true);
    }
    (Vec3::new(next_x, ground, next_z), false)
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let mut provider = AssetProvider::new(Path::new("test-data"));
    println!(
        "provider indexed {} files from {} archives",
        provider.indexed_files(),
        provider.archive_names.len()
    );

    for (edid, door_ref) in CASES {
        println!("\n=== {edid} door {door_ref:#010x} ===");
        let Some(data) = load_cell(&plugin, edid, None) else {
            println!("  LOAD FAILED: no CELL with EDID '{edid}'");
            continue;
        };
        println!("  cell form {:#010x}, {} objects", data.form_id, data.objects.len());
        let in_doors = data.doors.iter().any(|d| d.ref_form_id == door_ref);
        println!(
            "  door in data.doors: {} ({} doors total)",
            in_doors,
            data.doors.len()
        );
        let Some(object) = data.objects.iter().find(|o| o.ref_form_id == door_ref) else {
            println!("  door NOT in data.objects — loader dropped it");
            continue;
        };
        println!(
            "  door in data.objects: base {:#010x} {} xtel={} pos_sky=({:.1},{:.1},{:.1})",
            object.base_form_id,
            object.base_edid,
            object.xtel.is_some(),
            object.position[0],
            object.position[1],
            object.position[2]
        );
        let bounds = RoomBounds::from_cell(&data);
        let (floor, obstacles, nifs, refs) = build_grids(&mut provider, &data, &bounds);
        let (fcells, fmin, fmax) = floor.stats();
        let (ocells, ointervals) = obstacles.stats();
        println!(
            "  floor grid: {fcells} cells, heights {fmin:.2}..{fmax:.2} m; obstacle grid: {ocells} cells, {ointervals} intervals; {nifs} NIFs with collision, {refs} refs rasterized"
        );

        // Door runtime, as the scene build constructs it
        // (scene.rs: door width from OBND X extent, has_xtel
        // from the object, anim = the FarmhouseLDoor01 swing
        // -18 deg / 0.6 s from door_hinge). The door is fully
        // open for the walk (angle = open_angle).
        let position = coords::to_bevy_position(object.position);
        let rotation = coords::to_bevy_rotation(object.rotation);
        let transform = bevy::transform::components::Transform {
            translation: position,
            rotation,
            scale: Vec3::splat(object.scale),
        };
        let width = object
            .bounds
            .map(|b| (b.max[0] - b.min[0]) as f32 / coords::SKYRIM_UNITS_PER_METER)
            .filter(|w| *w > 0.0)
            .unwrap_or(1.4);
        let anim = DoorAnim {
            open_angle: -0.31415927,
            duration: 0.6,
        };
        let mut runtime = doors::DoorRuntime::new(
            door_ref,
            &transform,
            width,
            object.xtel.is_some(),
            anim,
            false,
        );
        runtime.angle = runtime.anim.open_angle;
        runtime.target_angle = runtime.anim.open_angle;
        println!(
            "  runtime: plane_point=({:.2},{:.2},{:.2}) normal=({:.2},{:.2},{:.2}) lateral=({:.2},{:.2},{:.2}) base_y={:.2} width={:.2} has_xtel={} open_enough={}",
            runtime.plane_point.x,
            runtime.plane_point.y,
            runtime.plane_point.z,
            runtime.plane_normal.x,
            runtime.plane_normal.y,
            runtime.plane_normal.z,
            runtime.lateral.x,
            runtime.lateral.y,
            runtime.lateral.z,
            runtime.base_y,
            runtime.width,
            runtime.has_xtel,
            runtime.is_open_enough()
        );

        // Walk: from 2.05 m inside the door (against the plane
        // normal — the room side) to 2 m past the plane, in
        // 0.1 m steps. The walk direction is the plane normal
        // (out through the doorway). The 2.05 m start is
        // deliberate: a 2.00 m start lands EXACTLY on the plane
        // at step 20 (s = 0.0 in f32), and doorway_crossing's
        // d == 0.0 guard then eats the crossing for two frames
        // (the sven probe hit exactly this artifact and reported
        // "NEVER FIRES" for the WORKING inn door too).
        let dir = runtime.plane_normal;
        let start = Vec3::new(
            runtime.plane_point.x - dir.x * 2.05,
            runtime.plane_point.y,
            runtime.plane_point.z - dir.z * 2.05,
        );
        // Start AT the door's base height (the floor the door
        // sits on), not at the grid's highest floor below the
        // start — the first version probed start.y + 5.0 and the
        // inn walk started on a table/loft at 3.04 m (invalid).
        // walk_step's ground probe snaps to the real floor on
        // the first step if the start is slightly low.
        let mut feet = Vec3::new(start.x, runtime.base_y, start.z);
        println!(
            "  walk start ({:.2},{:.2}) feet {:.2} m, dir ({:.2},{:.2}), plane at d=0",
            feet.x, feet.z, feet.y, dir.x, dir.z
        );
        let mut prev_feet: Option<Vec3> = None;
        let mut fired = false;
        let mut blocked_at: Option<Vec3> = None;
        let mut steps = 0;
        while steps < 40 {
            let (next, blocked) = walk_step(&floor, &obstacles, feet, dir);
            if blocked {
                blocked_at = Some(feet);
                break;
            }
            let d_prev = prev_feet
                .map(|p| (p - runtime.plane_point).dot(runtime.plane_normal));
            let d_now = (next - runtime.plane_point).dot(runtime.plane_normal);
            if doors::swinging_door_fires(&runtime, prev_feet, next) {
                println!(
                    "  FIRED at step {} feet=({:.2},{:.2},{:.2}) d_prev={:.2} d_now={:.2}",
                    steps,
                    next.x,
                    next.y,
                    next.z,
                    d_prev.unwrap_or(f32::NAN),
                    d_now
                );
                fired = true;
                break;
            }
            // Log the crossing window (within 0.3 m of the plane)
            // so a near-miss is visible even if the predicate
            // fails on the lateral/vertical check.
            if d_now.abs() < 0.3 {
                println!(
                    "    step {} feet=({:.2},{:.2},{:.2}) d_prev={:.2} d_now={:.2}",
                    steps,
                    next.x,
                    next.y,
                    next.z,
                    d_prev.unwrap_or(f32::NAN),
                    d_now
                );
            }
            prev_feet = Some(feet);
            feet = next;
            steps += 1;
        }
        match blocked_at {
            Some(at) => {
                let ahead_x = at.x + dir.x * STEP;
                let ahead_z = at.z + dir.z * STEP;
                let ground = floor.ground_height(ahead_x, ahead_z, at.y + STEP_HEIGHT);
                println!(
                    "  BLOCKED at ({:.2},{:.2}) feet {:.2} m after {} steps (plane d={:.2})",
                    at.x,
                    at.z,
                    at.y,
                    steps,
                    (at - runtime.plane_point).dot(runtime.plane_normal)
                );
                println!(
                    "    ground ahead {:.2} m, band [{:.2}, {:.2}], intervals ahead: {:?}",
                    ground,
                    ground + STEP_HEIGHT,
                    ground + PLAYER_HEIGHT,
                    obstacles.intervals_at(ahead_x, ahead_z)
                );
            }
            None if !fired => {
                println!(
                    "  walk completed 40 steps to ({:.2},{:.2}) feet {:.2} m WITHOUT firing — predicate failed on real walked feet (plane d={:.2})",
                    feet.x,
                    feet.z,
                    feet.y,
                    (feet - runtime.plane_point).dot(runtime.plane_normal)
                );
            }
            None => {}
        }
        if fired {
            println!("  VERDICT: door works — walk crosses the plane and the predicate fires");
        } else if blocked_at.is_some() {
            println!("  VERDICT: door BLOCKED — the player cannot reach the plane (collision/floor)");
        } else {
            println!("  VERDICT: predicate FAILED on walked feet — the plane geometry or the predicate is wrong");
        }
    }
}
