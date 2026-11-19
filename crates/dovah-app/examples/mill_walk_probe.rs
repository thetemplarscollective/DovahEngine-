//! Mill walk-up probe: why can't the player walk up to the
//! exterior lumber mill?
//!
//! Dylan (2026-11-18 03:35 EST): "As well as the mill you
//! can't walk up to it." — the exterior lumber mill approach is
//! blocked, likely collision. Queued for v0.4.15 (NOT v0.4.14).
//!
//! Part 1: census of every ref within 40 m of the wheel pivot
//! (Bevy (285.33, -0.99, 632.40)) — what the mill complex is.
//! Part 2: collision-shape dump for the mill NIFs (wheel,
//! sawmill, building, log piles) — shape types, layers, extents.
//! Part 3: walk-sim from the inn door AND from a road point due
//! east of the wheel, using the REAL `keyboard_move` rule
//! (ground = max(FloorGrid, terrain); obstacle band from the NEW
//! feet). On a block, the stopping point + the blocking
//! intervals + per-ref attribution (which ref's collision alone
//! blocks that cell).
//! Part 4: radial approaches — 8 directions, 20 m out, toward
//! the wheel — mapping which approaches are open and which are
//! blocked.
//!
//! Builds the REAL FloorGrid + ObstacleGrid + TerrainHeights
//! for the Riverwood 3x3 (centre (5,-11)), mirroring the scene
//! build exactly (build_grids copied from doorway_walk_probe.rs;
//! the exterior adds TerrainHeights, which the interior probe
//! did not need).
//!
//! Usage: cargo run -p dovah-app --example mill_walk_probe
//! (run from the workspace root; reads test-data/)

use bevy::math::Vec3;
use bevy::render::mesh::{Indices, Mesh, VertexAttributeValues};
use dovah_app::assets::AssetProvider;
use dovah_app::cell::{load_exterior, CellData};
use dovah_app::collision::{
    collision_from_shapes, move_blocked, transform_footprint, CachedCollision, ObstacleGrid,
};
use dovah_app::coords;
use dovah_app::scene::{FloorGrid, RoomBounds, TerrainHeights};
use dovah_esm::Plugin;
use dovah_nif::{CollisionShape, NifFile};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const ESM_PATH: &str = "test-data/Skyrim.esm";
const CENTER: (i32, i32) = (5, -11);
const STEP_HEIGHT: f32 = 0.3;
const PLAYER_HEIGHT: f32 = 1.7;
const STEP: f32 = 0.1;
const WHEEL_REF: u32 = 0x000a1ff8;
const SAWMILL_REF: u32 = 0x00071dfc;
const INN_DOOR_REF: u32 = 0x00013424;
const WHEEL_PIVOT: Vec3 = Vec3::new(285.33, -0.99, 632.40);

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

/// Build both grids for loaded exterior data, mirroring
/// `spawn_nif` + `spawn_object` exactly (copied from
/// doorway_walk_probe.rs).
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

/// One grounded `keyboard_move` step: ground is the max of the
/// mesh floor and the terrain; the obstacle band runs from the
/// NEW feet (ground + STEP_HEIGHT .. ground + PLAYER_HEIGHT).
fn walk_step(
    floor: &FloorGrid,
    obstacles: &ObstacleGrid,
    terrain: &TerrainHeights,
    feet: Vec3,
    dir: Vec3,
) -> (Vec3, bool) {
    let next_x = feet.x + dir.x * STEP;
    let next_z = feet.z + dir.z * STEP;
    let probe = feet.y + STEP_HEIGHT;
    let mut ground = floor.ground_height(next_x, next_z, probe);
    if let Some(th) = terrain.height_at(next_x, next_z) {
        ground = ground.max(th);
    }
    if obstacles.blocked(next_x, next_z, ground + STEP_HEIGHT, ground + PLAYER_HEIGHT) {
        return (feet, true);
    }
    (Vec3::new(next_x, ground, next_z), false)
}

/// Ground height at a point under the real rule (max of mesh
/// floor + terrain), for walk starts.
fn ground_at(floor: &FloorGrid, terrain: &TerrainHeights, x: f32, z: f32, probe: f32) -> f32 {
    let mut g = floor.ground_height(x, z, probe);
    if let Some(th) = terrain.height_at(x, z) {
        g = g.max(th);
    }
    g
}

/// Start-of-walk ground: the highest mesh floor within 2 m
/// above the terrain (a deck, walkway top, or porch — the
/// surfaces a person standing there would be on), else the
/// terrain. A probe from 50 m picks ROOFS (Leg A's first
/// version started on the inn roof at 5.48 m); the bare terrain
/// puts the player UNDER the walkway deck (Leg B's second
/// version — the deck is 0.78 m above the terrain there, and a
/// 1.7 m player cannot fit under it, so the first step blocks
/// on the deck's underside, correctly).
fn start_ground(floor: &FloorGrid, terrain: &TerrainHeights, x: f32, z: f32) -> f32 {
    if let Some(th) = terrain.height_at(x, z) {
        let fh = floor.ground_height(x, z, th + 2.0);
        return th.max(fh);
    }
    floor.ground_height(x, z, 50.0)
}

/// 2D point-in-triangle (x/z plane), barycentric sign method
/// (collision.rs `point_in_triangle_2d` is pub(crate)).
fn point_in_triangle_2d(px: f32, pz: f32, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let d1 = (px - b.x) * (a.z - b.z) - (pz - b.z) * (a.x - b.x);
    let d2 = (px - c.x) * (b.z - c.z) - (pz - c.z) * (b.x - c.x);
    let d3 = (px - a.x) * (c.z - a.z) - (pz - a.z) * (c.x - a.x);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// 2D triangle-vs-cell-square overlap (x/z plane), separating
/// axis theorem (collision.rs `triangle_overlaps_cell_2d` is
/// pub(crate) — replicated). A triangle blocks a cell when it
/// overlaps the cell SQUARE, not just its centre point (the 5d
/// point test missed the N-block triangle for exactly this).
fn triangle_overlaps_cell_2d(a: Vec3, b: Vec3, c: Vec3, x0: f32, x1: f32, z0: f32, z1: f32) -> bool {
    for (p, q) in [(a, b), (b, c), (c, a)] {
        let ex = q.x - p.x;
        let ez = q.z - p.z;
        let nx = -ez;
        let nz = ex;
        if nx == 0.0 && nz == 0.0 {
            continue;
        }
        let t0 = a.x * nx + a.z * nz;
        let t1 = b.x * nx + b.z * nz;
        let t2 = c.x * nx + c.z * nz;
        let tmin = t0.min(t1).min(t2);
        let tmax = t0.max(t1).max(t2);
        let c0 = x0 * nx + z0 * nz;
        let c1 = x1 * nx + z0 * nz;
        let c2 = x0 * nx + z1 * nz;
        let c3 = x1 * nx + z1 * nz;
        let bmin = c0.min(c1).min(c2).min(c3);
        let bmax = c0.max(c1).max(c2).max(c3);
        if tmax < bmin || bmax < tmin {
            return false;
        }
    }
    true
}

/// Print every triangle/footprint of one ref whose collision
/// covers the 0.25 m obstacle cell containing (x, z) with a
/// y-span overlapping [band_lo, band_hi] — the exact geometry
/// behind an attributed block.
fn dump_blocking_geometry(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    ref_id: u32,
    x: f32,
    z: f32,
    band_lo: f32,
    band_hi: f32,
) {
    let Some(o) = data.objects.iter().find(|o| o.ref_form_id == ref_id) else {
        println!("  ref {ref_id:#010x} not in loaded objects");
        return;
    };
    let Some(mp) = &o.model_path else {
        println!("  ref {ref_id:#010x} has no model path");
        return;
    };
    let nif_path = format!("meshes\\{mp}");
    let Some(bytes) = provider.read_file(&nif_path) else {
        println!("  ref {ref_id:#010x}: NIF not found ({nif_path})");
        return;
    };
    let Ok(nif) = NifFile::from_bytes(&bytes) else {
        println!("  ref {ref_id:#010x}: NIF parse failed");
        return;
    };
    let Some(collision) = collision_from_shapes(&nif.collision_shapes()) else {
        println!("  ref {ref_id:#010x}: no usable collision");
        return;
    };
    let pos = coords::to_bevy_position(o.position);
    let rot = coords::to_bevy_rotation(o.rotation);
    let transform = bevy::transform::components::Transform {
        translation: pos,
        rotation: rot,
        scale: Vec3::splat(o.scale),
    };
    let matrix = transform.to_matrix();
    // The obstacle cell containing (x, z): 0.25 m cells aligned
    // to the grid origin (bounds min).
    let cell = 0.25f32;
    let ox = bounds.min.x;
    let oz = bounds.min.z;
    let cx0 = ox + ((x - ox) / cell).floor() * cell;
    let cz0 = oz + ((z - oz) / cell).floor() * cell;
    let cx1 = cx0 + cell;
    let cz1 = cz0 + cell;
    println!(
        "  cell x[{:.2},{:.2}] z[{:.2},{:.2}], band [{:.2},{:.2}]",
        cx0, cx1, cz0, cz1, band_lo, band_hi
    );
    let mut hits = 0;
    for (a, b, c) in world_triangles(&collision.positions, &collision.obstacle_indices, &matrix) {
        let lo = a.y.min(b.y).min(c.y);
        let hi = a.y.max(b.y).max(c.y);
        if !(hi > band_lo && lo < band_hi) {
            continue;
        }
        let ccx = (cx0 + cx1) / 2.0;
        let ccz = (cz0 + cz1) / 2.0;
        if !point_in_triangle_2d(ccx, ccz, a, b, c)
            && !triangle_overlaps_cell_2d(a, b, c, cx0, cx1, cz0, cz1)
        {
            continue;
        }
        println!(
            "  tri: ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) y-span [{:.2},{:.2}]",
            a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, lo, hi
        );
        hits += 1;
        if hits >= 6 {
            println!("  (more triangles — truncated at 6)");
            break;
        }
    }
    for fp in collision.footprints.iter() {
        let (min_x, max_x, min_z, max_z, min_y, max_y) = transform_footprint(fp, &transform);
        if max_x >= cx0
            && min_x <= cx1
            && max_z >= cz0
            && min_z <= cz1
            && max_y > band_lo
            && min_y < band_hi
        {
            println!(
                "  footprint: x[{:.2},{:.2}] z[{:.2},{:.2}] y[{:.2},{:.2}]",
                min_x, max_x, min_z, max_z, min_y, max_y
            );
            hits += 1;
        }
    }
    if hits == 0 {
        println!("  NO triangle or footprint of this ref covers the cell in the band — check the band/cell math");
    }
}

/// Barycentric y of triangle (a, b, c) at (x, z) — the
/// triangle's actual surface height at the player's position.
/// None when (x, z) is outside the triangle (2D) or the
/// triangle is degenerate in the x/z plane. Used to test
/// whether a full-span interval overstates the block at a cell:
/// `add_triangle` records the triangle's FULL y-span for every
/// overlapped cell, but a sloped triangle's surface at one cell
/// may sit entirely outside the player's band.
fn tri_y_at(a: Vec3, b: Vec3, c: Vec3, x: f32, z: f32) -> Option<f32> {
    let d = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
    if d.abs() < 1e-9 {
        return None;
    }
    let w1 = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / d;
    let w2 = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / d;
    let w3 = 1.0 - w1 - w2;
    if w1 < -1e-6 || w2 < -1e-6 || w3 < -1e-6 {
        return None;
    }
    Some(w1 * a.y + w2 * b.y + w3 * c.y)
}

/// Like `dump_blocking_geometry`, but for each triangle also
/// reports whether the PROBE POINT (px, pz) — the position the
/// player is stepping into — lies inside the triangle (2D) and
/// the triangle's surface height there. Distinguishes three
/// cases: (1) player point inside the triangle AND its surface
/// in the band = a real block; (2) point inside but surface
/// outside the band = full-span overstatement; (3) point
/// outside the triangle = cell-corner clip (the triangle only
/// touches the corner of the player's 0.25 m cell).
fn dump_cell_triangles(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    ref_id: u32,
    px: f32,
    pz: f32,
    band_lo: f32,
    band_hi: f32,
) {
    let Some(o) = data.objects.iter().find(|o| o.ref_form_id == ref_id) else {
        println!("  ref {ref_id:#010x} not in loaded objects");
        return;
    };
    let Some(mp) = &o.model_path else {
        println!("  ref {ref_id:#010x} has no model path");
        return;
    };
    let nif_path = format!("meshes\\{mp}");
    let Some(bytes) = provider.read_file(&nif_path) else {
        println!("  ref {ref_id:#010x}: NIF not found ({nif_path})");
        return;
    };
    let Ok(nif) = NifFile::from_bytes(&bytes) else {
        println!("  ref {ref_id:#010x}: NIF parse failed");
        return;
    };
    let Some(collision) = collision_from_shapes(&nif.collision_shapes()) else {
        println!("  ref {ref_id:#010x}: no usable collision");
        return;
    };
    let pos = coords::to_bevy_position(o.position);
    let rot = coords::to_bevy_rotation(o.rotation);
    let transform = bevy::transform::components::Transform {
        translation: pos,
        rotation: rot,
        scale: Vec3::splat(o.scale),
    };
    let matrix = transform.to_matrix();
    let cell = 0.25f32;
    let ox = bounds.min.x;
    let oz = bounds.min.z;
    let cx0 = ox + ((px - ox) / cell).floor() * cell;
    let cz0 = oz + ((pz - oz) / cell).floor() * cell;
    let cx1 = cx0 + cell;
    let cz1 = cz0 + cell;
    println!(
        "  probe ({:.2},{:.2}) cell x[{:.2},{:.2}] z[{:.2},{:.2}], band [{:.2},{:.2}]",
        px, pz, cx0, cx1, cz0, cz1, band_lo, band_hi
    );
    let mut hits = 0;
    for (a, b, c) in world_triangles(&collision.positions, &collision.obstacle_indices, &matrix) {
        let lo = a.y.min(b.y).min(c.y);
        let hi = a.y.max(b.y).max(c.y);
        if !(hi > band_lo && lo < band_hi) {
            continue;
        }
        if !triangle_overlaps_cell_2d(a, b, c, cx0, cx1, cz0, cz1) {
            continue;
        }
        let inside = point_in_triangle_2d(px, pz, a, b, c);
        let yat = tri_y_at(a, b, c, px, pz);
        println!(
            "  tri: ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) y-span [{:.2},{:.2}] point_inside={} y_at_point={}",
            a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, lo, hi, inside,
            yat.map(|y| format!("{y:.2}")).unwrap_or_else(|| "-".to_string())
        );
        hits += 1;
        if hits >= 8 {
            println!("  (more triangles — truncated at 8)");
            break;
        }
    }
    for fp in collision.footprints.iter() {
        let (min_x, max_x, min_z, max_z, min_y, max_y) = transform_footprint(fp, &transform);
        if max_x >= cx0
            && min_x <= cx1
            && max_z >= cz0
            && min_z <= cz1
            && max_y > band_lo
            && min_y < band_hi
        {
            println!(
                "  footprint: x[{:.2},{:.2}] z[{:.2},{:.2}] y[{:.2},{:.2}] (covers cell)",
                min_x, max_x, min_z, max_z, min_y, max_y
            );
            hits += 1;
        }
    }
    if hits == 0 {
        println!("  NO triangle or footprint of this ref covers the cell in the band");
    }
}

/// Sutherland–Hodgman clip, copied from collision.rs
/// (`triangle_y_range_in_cell` is private, so the probe
/// carries its own copy): the per-cell y-range of a triangle
/// clipped to the cell column, or None if the triangle does
/// not touch the cell. This is the GRID's own overlap test —
/// `dump_cell_triangles` uses SAT instead, and the two can
/// disagree on a boundary-grazing edge (f32 rounding in the
/// SAT projections). 16a found nothing with SAT where the
/// attribution proves the building blocks; the clip dump is
/// the tie-breaker.
fn clip_y_range_in_cell_probe(
    a: Vec3,
    b: Vec3,
    c: Vec3,
    x0: f32,
    x1: f32,
    z0: f32,
    z1: f32,
) -> Option<(f32, f32)> {
    let mut buf_a = [Vec3::ZERO; 8];
    let mut buf_b = [Vec3::ZERO; 8];
    buf_a[0] = a;
    buf_a[1] = b;
    buf_a[2] = c;
    let mut len = 3usize;
    len = clip_half_plane_probe(&buf_a[..len], &mut buf_b, 0, x0, true);
    if len == 0 {
        return None;
    }
    len = clip_half_plane_probe(&buf_b[..len], &mut buf_a, 0, x1, false);
    if len == 0 {
        return None;
    }
    len = clip_half_plane_probe(&buf_a[..len], &mut buf_b, 1, z0, true);
    if len == 0 {
        return None;
    }
    len = clip_half_plane_probe(&buf_b[..len], &mut buf_a, 1, z1, false);
    if len == 0 {
        return None;
    }
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for p in &buf_a[..len] {
        lo = lo.min(p.y);
        hi = hi.max(p.y);
    }
    Some((lo, hi))
}

fn clip_half_plane_probe(
    poly: &[Vec3],
    out: &mut [Vec3; 8],
    axis: u8,
    bound: f32,
    keep_above: bool,
) -> usize {
    let coord = |p: Vec3| if axis == 0 { p.x } else { p.z };
    let inside = |p: Vec3| {
        let v = coord(p);
        if keep_above {
            v >= bound
        } else {
            v <= bound
        }
    };
    let mut n = 0usize;
    let len = poly.len();
    for i in 0..len {
        let s = poly[i];
        let e = poly[(i + 1) % len];
        let s_in = inside(s);
        let e_in = inside(e);
        if e_in {
            if !s_in {
                let t = (bound - coord(s)) / (coord(e) - coord(s));
                out[n] = s + (e - s) * t;
                n += 1;
            }
            out[n] = e;
            n += 1;
        } else if s_in {
            let t = (bound - coord(s)) / (coord(e) - coord(s));
            out[n] = s + (e - s) * t;
            n += 1;
        }
    }
    n
}

/// Like `dump_cell_triangles`, but the overlap test is the
/// grid's own Sutherland–Hodgman clip and the printed range
/// is the triangle's PER-CELL y-range (what the grid actually
/// records), not its full span. Lists every obstacle triangle
/// of the ref whose per-cell range overlaps the band.
fn dump_cell_triangles_clip(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    ref_id: u32,
    px: f32,
    pz: f32,
    band_lo: f32,
    band_hi: f32,
) {
    let Some(o) = data.objects.iter().find(|o| o.ref_form_id == ref_id) else {
        println!("  ref {ref_id:#010x} not in loaded objects");
        return;
    };
    let Some(mp) = &o.model_path else {
        println!("  ref {ref_id:#010x} has no model path");
        return;
    };
    let nif_path = format!("meshes\\{mp}");
    let Some(bytes) = provider.read_file(&nif_path) else {
        println!("  ref {ref_id:#010x}: NIF not found ({nif_path})");
        return;
    };
    let Ok(nif) = NifFile::from_bytes(&bytes) else {
        println!("  ref {ref_id:#010x}: NIF parse failed");
        return;
    };
    let Some(collision) = collision_from_shapes(&nif.collision_shapes()) else {
        println!("  ref {ref_id:#010x}: no usable collision");
        return;
    };
    let pos = coords::to_bevy_position(o.position);
    let rot = coords::to_bevy_rotation(o.rotation);
    let transform = bevy::transform::components::Transform {
        translation: pos,
        rotation: rot,
        scale: Vec3::splat(o.scale),
    };
    let matrix = transform.to_matrix();
    let cell = 0.25f32;
    let ox = bounds.min.x;
    let oz = bounds.min.z;
    let cx0 = ox + ((px - ox) / cell).floor() * cell;
    let cz0 = oz + ((pz - oz) / cell).floor() * cell;
    let cx1 = cx0 + cell;
    let cz1 = cz0 + cell;
    println!(
        "  probe ({:.2},{:.2}) cell x[{:.2},{:.2}] z[{:.2},{:.2}], band [{:.2},{:.2}] (CLIP test)",
        px, pz, cx0, cx1, cz0, cz1, band_lo, band_hi
    );
    let mut hits = 0;
    for (a, b, c) in world_triangles(&collision.positions, &collision.obstacle_indices, &matrix) {
        let Some((lo, hi)) = clip_y_range_in_cell_probe(a, b, c, cx0, cx1, cz0, cz1) else {
            continue;
        };
        if !(hi > band_lo && lo < band_hi) {
            continue;
        }
        let inside = point_in_triangle_2d(px, pz, a, b, c);
        let yat = tri_y_at(a, b, c, px, pz);
        println!(
            "  tri: ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) per-cell [{:.2},{:.2}] point_inside={} y_at_point={}",
            a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, lo, hi, inside,
            yat.map(|y| format!("{y:.2}")).unwrap_or_else(|| "-".to_string())
        );
        hits += 1;
        if hits >= 8 {
            println!("  (more triangles — truncated at 8)");
            break;
        }
    }
    if hits == 0 {
        println!("  NO triangle of this ref clips into the cell in the band");
    }
}

/// World-space collision summary for one ref: AABB of all
/// obstacle triangles, transformed footprints, and the full
/// triangle list (sorted by min-y, capped) — maps where a
/// walkway piece / stairs actually sit in the world.
fn dump_ref_collision_world(
    provider: &mut AssetProvider,
    data: &CellData,
    ref_id: u32,
    label: &str,
) {
    let Some(o) = data.objects.iter().find(|o| o.ref_form_id == ref_id) else {
        println!("  {label} {ref_id:#010x} not in loaded objects");
        return;
    };
    let Some(mp) = &o.model_path else {
        println!("  {label} {ref_id:#010x} has no model path");
        return;
    };
    let nif_path = format!("meshes\\{mp}");
    let Some(bytes) = provider.read_file(&nif_path) else {
        println!("  {label} {ref_id:#010x}: NIF not found ({nif_path})");
        return;
    };
    let Ok(nif) = NifFile::from_bytes(&bytes) else {
        println!("  {label} {ref_id:#010x}: NIF parse failed");
        return;
    };
    let Some(collision) = collision_from_shapes(&nif.collision_shapes()) else {
        println!("  {label} {ref_id:#010x}: no usable collision");
        return;
    };
    let pos = coords::to_bevy_position(o.position);
    let rot = coords::to_bevy_rotation(o.rotation);
    let transform = bevy::transform::components::Transform {
        translation: pos,
        rotation: rot,
        scale: Vec3::splat(o.scale),
    };
    let matrix = transform.to_matrix();
    let mut tris = world_triangles(&collision.positions, &collision.obstacle_indices, &matrix);
    tris.sort_by(|(a1, b1, c1), (a2, b2, c2)| {
        let m1 = a1.y.min(b1.y).min(c1.y);
        let m2 = a2.y.min(b2.y).min(c2.y);
        m1.partial_cmp(&m2).unwrap_or(std::cmp::Ordering::Equal)
    });
    println!(
        "  {label} {ref_id:#010x} ({}): {} obstacle tris, {} footprints",
        o.base_edid,
        tris.len(),
        collision.footprints.len()
    );
    if !tris.is_empty() {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for (a, b, c) in &tris {
            min = min.min(*a).min(*b).min(*c);
            max = max.max(*a).max(*b).max(*c);
        }
        println!(
            "    world AABB x[{:.2},{:.2}] y[{:.2},{:.2}] z[{:.2},{:.2}]",
            min.x, max.x, min.y, max.y, min.z, max.z
        );
    }
    for fp in collision.footprints.iter() {
        let (min_x, max_x, min_z, max_z, min_y, max_y) = transform_footprint(fp, &transform);
        println!(
            "    footprint: x[{:.2},{:.2}] z[{:.2},{:.2}] y[{:.2},{:.2}]",
            min_x, max_x, min_z, max_z, min_y, max_y
        );
    }
    for (i, (a, b, c)) in tris.iter().enumerate() {
        if i >= 40 {
            println!("    ({} more triangles)", tris.len() - 40);
            break;
        }
        let lo = a.y.min(b.y).min(c.y);
        let hi = a.y.max(b.y).max(c.y);
        println!(
            "    tri: ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) ({:.2},{:.2},{:.2}) y-span [{:.2},{:.2}]",
            a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, lo, hi
        );
    }
}

/// Which refs provide the floor at height `h` (±0.05 m) under
/// (x, z)? Re-rasterizes each nearby ref's FLOOR triangles
/// (up-facing only) and tests the plane height at the point —
/// attributes a floor level to its owning ref (building vs
/// walkway vs terrain-adjacent mesh).
fn attribute_floor(
    provider: &mut AssetProvider,
    data: &CellData,
    x: f32,
    z: f32,
    h: f32,
) -> Vec<(u32, String, String, f32)> {
    let mut owners = Vec::new();
    for object in &data.objects {
        if object.is_actor {
            continue;
        }
        let Some(model_path) = &object.model_path else {
            continue;
        };
        let pos = coords::to_bevy_position(object.position);
        let dx = pos.x - x;
        let dz = pos.z - z;
        if dx * dx + dz * dz > 15.0 * 15.0 {
            continue;
        }
        let nif_path = format!("meshes\\{model_path}");
        let Some(bytes) = provider.read_file(&nif_path) else {
            continue;
        };
        let Ok(nif) = NifFile::from_bytes(&bytes) else {
            continue;
        };
        let Some(collision) = collision_from_shapes(&nif.collision_shapes()) else {
            continue;
        };
        let rot = coords::to_bevy_rotation(object.rotation);
        let transform = bevy::transform::components::Transform {
            translation: pos,
            rotation: rot,
            scale: Vec3::splat(object.scale),
        };
        let matrix = transform.to_matrix();
        for (a, b, c) in world_triangles(&collision.positions, &collision.floor_indices, &matrix)
        {
            let n = (b - a).cross(c - a);
            if n.y <= 0.0 {
                continue;
            }
            let n = n.normalize();
            if n.y < 0.5 {
                continue;
            }
            if !point_in_triangle_2d(x, z, a, b, c) {
                continue;
            }
            let ph = a.y - (n.x * (x - a.x) + n.z * (z - a.z)) / n.y;
            if (ph - h).abs() < 0.05 {
                owners.push((
                    object.ref_form_id,
                    object.base_edid.clone(),
                    model_path.clone(),
                    ph,
                ));
                break;
            }
        }
    }
    owners
}

/// Which refs near (x, z) block that cell alone? Re-rasterizes
/// each candidate ref's collision into a fresh grid, finishes
/// it against the full floor grid (the step filter is
/// per-interval, so this is exact), and tests the same band.
fn attribute_block(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    floor: &FloorGrid,
    x: f32,
    z: f32,
    band_lo: f32,
    band_hi: f32,
    radius: f32,
) -> Vec<(u32, String, String)> {
    let mut guilty = Vec::new();
    for object in &data.objects {
        if object.is_actor {
            continue;
        }
        let Some(model_path) = &object.model_path else {
            continue;
        };
        let pos = coords::to_bevy_position(object.position);
        let dx = pos.x - x;
        let dz = pos.z - z;
        if dx * dx + dz * dz > radius * radius {
            continue;
        }
        let nif_path = format!("meshes\\{model_path}");
        let Some(bytes) = provider.read_file(&nif_path) else {
            continue;
        };
        let Ok(nif) = NifFile::from_bytes(&bytes) else {
            continue;
        };
        let Some(collision) = collision_from_shapes(&nif.collision_shapes()) else {
            continue;
        };
        if !collision.has_obstacles() {
            continue;
        }
        let rotation = coords::to_bevy_rotation(object.rotation);
        let transform = bevy::transform::components::Transform {
            translation: pos,
            rotation,
            scale: Vec3::splat(object.scale),
        };
        let matrix = transform.to_matrix();
        let mut grid = ObstacleGrid::new(bounds);
        for (a, b, c) in
            world_triangles(&collision.positions, &collision.obstacle_indices, &matrix)
        {
            grid.add_triangle(a, b, c);
        }
        for footprint in collision.footprints.iter() {
            let (min_x, max_x, min_z, max_z, min_y, max_y) =
                transform_footprint(footprint, &transform);
            grid.add_footprint(min_x, max_x, min_z, max_z, min_y, max_y);
        }
        grid.finish(floor, STEP_HEIGHT);
        if grid.blocked(x, z, band_lo, band_hi) {
            guilty.push((
                object.ref_form_id,
                object.base_edid.clone(),
                model_path.clone(),
            ));
        }
    }
    guilty
}

/// AABB of a shape's points in Bevy metres (NIF-local).
fn shape_aabb(points: &[[f32; 3]]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in points {
        let v = coords::to_bevy_position(*p);
        min = min.min(v);
        max = max.max(v);
    }
    (min, max)
}

fn dump_collision(provider: &mut AssetProvider, label: &str, nif_path: &str) {
    let Some(bytes) = provider.read_file(nif_path) else {
        println!("  {label}: NIF NOT FOUND ({nif_path})");
        return;
    };
    let Ok(nif) = NifFile::from_bytes(&bytes) else {
        println!("  {label}: NIF PARSE FAILED ({nif_path})");
        return;
    };
    let shapes = nif.collision_shapes();
    println!("  {label}: {} collision shapes ({nif_path})", shapes.len());
    for (i, shape) in shapes.iter().enumerate() {
        match shape {
            CollisionShape::Mesh {
                vertices,
                triangles,
                layer,
                ..
            } => {
                let (min, max) = shape_aabb(vertices);
                println!(
                    "    [{i}] Mesh layer {layer}: {} verts {} tris, NIF-local AABB x[{:.2},{:.2}] y[{:.2},{:.2}] z[{:.2},{:.2}]",
                    vertices.len(),
                    triangles.len(),
                    min.x,
                    max.x,
                    min.y,
                    max.y,
                    min.z,
                    max.z
                );
            }
            CollisionShape::Capsule {
                a,
                b,
                radius,
                layer,
            } => {
                let av = coords::to_bevy_position(*a);
                let bv = coords::to_bevy_position(*b);
                println!(
                    "    [{i}] Capsule layer {layer}: ({:.2},{:.2},{:.2})->({:.2},{:.2},{:.2}) r={:.2} m",
                    av.x,
                    av.y,
                    av.z,
                    bv.x,
                    bv.y,
                    bv.z,
                    radius / coords::SKYRIM_UNITS_PER_METER
                );
            }
            CollisionShape::Hull { points, layer } => {
                let (min, max) = shape_aabb(points);
                println!(
                    "    [{i}] Hull layer {layer}: {} points, NIF-local AABB x[{:.2},{:.2}] y[{:.2},{:.2}] z[{:.2},{:.2}] (size {:.2} x {:.2} x {:.2} m)",
                    points.len(),
                    min.x,
                    max.x,
                    min.y,
                    max.y,
                    min.z,
                    max.z,
                    max.x - min.x,
                    max.y - min.y,
                    max.z - min.z
                );
            }
        }
    }
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).expect("open Skyrim.esm");
    let mut provider = AssetProvider::new(Path::new("test-data"));
    println!(
        "provider indexed {} files from {} archives",
        provider.indexed_files(),
        provider.archive_names.len()
    );

    let Some(data) = load_exterior(&plugin, CENTER, None) else {
        println!("LOAD FAILED: no exterior CELL at grid {:?}", CENTER);
        return;
    };
    println!(
        "exterior ({}, {}): {} objects, {} terrain cells, {} doors",
        CENTER.0,
        CENTER.1,
        data.objects.len(),
        data.lands.len(),
        data.doors.len()
    );

    // ---- Part 1: census near the mill ----
    println!("\n=== Part 1: refs within 40 m of the wheel pivot ({:.2},{:.2}) ===", WHEEL_PIVOT.x, WHEEL_PIVOT.z);
    let mut near: Vec<(f32, &dovah_app::cell::PlacedObject)> = data
        .objects
        .iter()
        .filter_map(|o| {
            let p = coords::to_bevy_position(o.position);
            let d = ((p.x - WHEEL_PIVOT.x).powi(2) + (p.z - WHEEL_PIVOT.z).powi(2)).sqrt();
            if d <= 40.0 {
                Some((d, o))
            } else {
                None
            }
        })
        .collect();
    near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (d, o) in &near {
        let p = coords::to_bevy_position(o.position);
        println!(
            "  {:#010x} {:<28} {:<6} d={:5.1} m pos=({:7.2},{:6.2},{:7.2}) scale={:.2} model={}",
            o.ref_form_id,
            o.base_edid,
            o.base_type,
            d,
            p.x,
            p.y,
            p.z,
            o.scale,
            o.model_path.as_deref().unwrap_or("-")
        );
    }
    println!("  {} refs within 40 m", near.len());

    // ---- Part 2: collision shapes of the mill NIFs ----
    println!("\n=== Part 2: collision shapes ===");
    for (ref_id, label) in [(WHEEL_REF, "wheel"), (SAWMILL_REF, "sawmill")] {
        if let Some(o) = data.objects.iter().find(|o| o.ref_form_id == ref_id) {
            if let Some(mp) = &o.model_path {
                dump_collision(&mut provider, &format!("{label} {:#010x}", ref_id), &format!("meshes\\{mp}"));
            } else {
                println!("  {label} {ref_id:#010x}: NO MODEL PATH");
            }
        } else {
            println!("  {label} {ref_id:#010x}: NOT IN LOADED OBJECTS");
        }
    }
    // Every other non-actor ref within 15 m of the wheel: dump
    // its collision too (the building / log piles / fences).
    println!("  --- other refs within 15 m ---");
    for (d, o) in &near {
        if *d > 15.0 || o.ref_form_id == WHEEL_REF || o.ref_form_id == SAWMILL_REF || o.is_actor {
            continue;
        }
        if let Some(mp) = &o.model_path {
            dump_collision(
                &mut provider,
                &format!("{:#010x} {}", o.ref_form_id, o.base_edid),
                &format!("meshes\\{mp}"),
            );
        }
    }

    // ---- Part 3: build grids + walk ----
    let floor_y = data
        .lands
        .iter()
        .find(|l| l.grid == CENTER)
        .and_then(|l| l.sample_height(2048.0, 2048.0))
        .map(|h| h / coords::SKYRIM_UNITS_PER_METER)
        .unwrap_or(0.0);
    let bounds = RoomBounds::from_exterior(CENTER, floor_y);
    println!(
        "\n=== Part 3: grids (bounds x[{:.1},{:.1}] z[{:.1},{:.1}] floor_y {:.2}) ===",
        bounds.min.x, bounds.max.x, bounds.min.z, bounds.max.z, floor_y
    );
    let (floor, obstacles, nifs, refs) = build_grids(&mut provider, &data, &bounds);
    let terrain = TerrainHeights::new(&data.lands);
    let (fcells, fmin, fmax) = floor.stats();
    let (ocells, ointervals) = obstacles.stats();
    println!(
        "  floor grid: {fcells} cells, heights {fmin:.2}..{fmax:.2} m; obstacle grid: {ocells} cells, {ointervals} intervals; {nifs} NIFs with collision, {refs} refs rasterized"
    );
    println!(
        "  terrain at wheel pivot: {:?}; terrain at inn door: {:?}",
        terrain.height_at(WHEEL_PIVOT.x, WHEEL_PIVOT.z),
        data.objects
            .iter()
            .find(|o| o.ref_form_id == INN_DOOR_REF)
            .map(|o| {
                let p = coords::to_bevy_position(o.position);
                terrain.height_at(p.x, p.z)
            })
    );

    // Leg A: inn exterior door -> wheel pivot.
    let inn_door = data
        .objects
        .iter()
        .find(|o| o.ref_form_id == INN_DOOR_REF)
        .map(|o| coords::to_bevy_position(o.position));
    if let Some(door_pos) = inn_door {
        println!(
            "\n--- Leg A: inn door ({:.2},{:.2}) -> wheel pivot ({:.2},{:.2}) ---",
            door_pos.x, door_pos.z, WHEEL_PIVOT.x, WHEEL_PIVOT.z
        );
        walk_leg(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            door_pos,
            WHEEL_PIVOT,
            800,
        );
    } else {
        println!("\n--- Leg A skipped: inn door {INN_DOOR_REF:#010x} not in loaded objects ---");
    }

    // Leg B: road point due east of the wheel -> wheel pivot.
    let road = Vec3::new(WHEEL_PIVOT.x + 25.0, 0.0, WHEEL_PIVOT.z);
    println!(
        "\n--- Leg B: road point ({:.2},{:.2}) -> wheel pivot ({:.2},{:.2}) ---",
        road.x, road.z, WHEEL_PIVOT.x, WHEEL_PIVOT.z
    );
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        road,
        WHEEL_PIVOT,
        400,
    );

    // ---- Part 4: radial approaches ----
    println!("\n=== Part 4: radial approaches (20 m out -> wheel pivot) ===");
    let dirs = [
        ("N", 0.0f32, -1.0f32),
        ("NE", 0.7071, -0.7071),
        ("E", 1.0, 0.0),
        ("SE", 0.7071, 0.7071),
        ("S", 0.0, 1.0),
        ("SW", -0.7071, 0.7071),
        ("W", -1.0, 0.0),
        ("NW", -0.7071, -0.7071),
    ];
    for (name, dx, dz) in dirs {
        let start = Vec3::new(
            WHEEL_PIVOT.x + dx * 20.0,
            0.0,
            WHEEL_PIVOT.z + dz * 20.0,
        );
        let target = WHEEL_PIVOT;
        let dir = Vec3::new(target.x - start.x, 0.0, target.z - start.z).normalize_or_zero();
        let start_g = start_ground(&floor, &terrain, start.x, start.z);
        let mut feet = Vec3::new(start.x, start_g, start.z);
        let mut steps = 0;
        let mut blocked = false;
        while steps < 250 {
            let (next, b) = walk_step(&floor, &obstacles, &terrain, feet, dir);
            if b {
                blocked = true;
                break;
            }
            feet = next;
            steps += 1;
            let remaining =
                ((feet.x - target.x).powi(2) + (feet.z - target.z).powi(2)).sqrt();
            if remaining < 1.0 {
                break;
            }
        }
        let dist_to_wheel =
            ((feet.x - target.x).powi(2) + (feet.z - target.z).powi(2)).sqrt();
        if blocked {
            let ahead_x = feet.x + dir.x * STEP;
            let ahead_z = feet.z + dir.z * STEP;
            let ground = ground_at(&floor, &terrain, ahead_x, ahead_z, feet.y + STEP_HEIGHT);
            let band_lo = ground + STEP_HEIGHT;
            let band_hi = ground + PLAYER_HEIGHT;
            let guilty = attribute_block(
                &mut provider, &data, &bounds, &floor, ahead_x, ahead_z, band_lo, band_hi,
                15.0,
            );
            let names: Vec<String> = guilty
                .iter()
                .map(|(r, e, _)| format!("{r:#010x} {e}"))
                .collect();
            println!(
                "  {name}: BLOCKED after {steps} steps at ({:.2},{:.2}) feet {:.2} m, {:.1} m from the wheel; blocked by: {}",
                feet.x,
                feet.z,
                feet.y,
                dist_to_wheel,
                if names.is_empty() {
                    "(no single ref — re-check)".to_string()
                } else {
                    names.join(", ")
                }
            );
        } else {
            println!(
                "  {name}: OPEN — reached {:.1} m from the wheel in {steps} steps (feet ({:.2},{:.2}) {:.2} m)",
                dist_to_wheel, feet.x, feet.z, feet.y
            );
        }
    }

    // ---- Part 5: the platform — the route a player takes ----
    // The wheel pivot is over the river; "the mill" as a place
    // is the platform (sawmill + wheel housing, refs at y=1.30).
    // Legs C/D walk the southern route around the smithy and the
    // stairs onto the platform. 5b maps the sawmill's layer-27
    // invisible walls into world space; 5c dumps the smithy's
    // collision; Part 6 names the exact blocking triangles.
    println!("\n=== Part 5: the platform route ===");
    let sawmill_pos = data
        .objects
        .iter()
        .find(|o| o.ref_form_id == SAWMILL_REF)
        .map(|o| coords::to_bevy_position(o.position))
        .unwrap_or(Vec3::new(275.39, 1.30, 633.05));
    println!(
        "  sawmill ref at ({:.2},{:.2},{:.2}); terrain there: {:?}",
        sawmill_pos.x,
        sawmill_pos.y,
        sawmill_pos.z,
        terrain.height_at(sawmill_pos.x, sawmill_pos.z)
    );

    // Leg C: road -> south around the smithy -> west -> platform.
    let waypoints = [
        ("road", Vec3::new(310.33, 0.0, 632.40)),
        ("south of smithy", Vec3::new(310.0, 0.0, 652.0)),
        ("south of mill", Vec3::new(285.0, 0.0, 652.0)),
        ("platform south", Vec3::new(278.0, 0.0, 640.0)),
        ("sawmill", sawmill_pos),
    ];
    println!("\n--- Leg C: southern route to the sawmill ---");
    let mut leg_start = waypoints[0].1;
    for (name, target) in &waypoints[1..] {
        println!("  segment -> {name} ({:.2},{:.2})", target.x, target.z);
        let end = walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            leg_start,
            *target,
            400,
        );
        match end {
            Some(feet) => leg_start = feet,
            None => {
                println!("  ROUTE STOPS at the {name} segment");
                break;
            }
        }
    }

    // Leg D: the stairs onto the platform from the south
    // (WalkwayStairs1 0x000c052b at (272.24, 647.47)).
    println!("\n--- Leg D: stairs climb from the south walkway ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(272.24, 0.0, 652.0),
        sawmill_pos,
        400,
    );

    // Leg E: the north stairs (WalkwayStairs4 0x0004d7b5 at
    // (274.95, 620.96)) toward the platform.
    println!("\n--- Leg E: north stairs toward the platform ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(274.95, 0.0, 616.0),
        sawmill_pos,
        400,
    );

    // 5b: sawmill layer-27 invisible walls in world space.
    println!("\n--- 5b: sawmill layer-27 invisible walls, world space ---");
    if let Some(o) = data.objects.iter().find(|o| o.ref_form_id == SAWMILL_REF) {
        if let Some(mp) = &o.model_path {
            let nif_path = format!("meshes\\{mp}");
            if let Some(bytes) = provider.read_file(&nif_path) {
                if let Ok(nif) = NifFile::from_bytes(&bytes) {
                    let pos = coords::to_bevy_position(o.position);
                    let rot = coords::to_bevy_rotation(o.rotation);
                    let transform = bevy::transform::components::Transform {
                        translation: pos,
                        rotation: rot,
                        scale: Vec3::splat(o.scale),
                    };
                    let matrix = transform.to_matrix();
                    println!(
                        "  sawmill ref pos ({:.2},{:.2},{:.2}) rot {:?} scale {:.2}",
                        pos.x, pos.y, pos.z, o.rotation, o.scale
                    );
                    for (i, shape) in nif.collision_shapes().iter().enumerate() {
                        if let CollisionShape::Mesh {
                            vertices,
                            triangles,
                            layer,
                            ..
                        } = shape
                        {
                            if *layer != 27 {
                                continue;
                            }
                            let mut min = Vec3::splat(f32::INFINITY);
                            let mut max = Vec3::splat(f32::NEG_INFINITY);
                            for v in vertices {
                                let w = matrix.transform_point3(coords::to_bevy_position(*v));
                                min = min.min(w);
                                max = max.max(w);
                            }
                            println!(
                                "  shape [{i}] layer 27, {} tris: WORLD AABB x[{:.2},{:.2}] y[{:.2},{:.2}] z[{:.2},{:.2}]",
                                triangles.len(),
                                min.x,
                                max.x,
                                min.y,
                                max.y,
                                min.z,
                                max.z
                            );
                        }
                    }
                }
            }
        }
    }

    // 5c: is the smithy wall real geometry?
    println!("\n--- 5c: smithy collision (Smith01.nif) ---");
    dump_collision(
        &mut provider,
        "smithy 0x00018fe2",
        "meshes\\Architecture\\Farmhouse\\Smith01.nif",
    );

    // ---- Part 6: the exact blocking geometry ----
    // (x, z) = the cell ahead of the blocked feet; the band is
    // recomputed from the recorded feet height.
    println!("\n=== Part 6: blocking geometry (cell overlap) ===");
    let checks: [(u32, &str, f32, f32, f32); 4] = [
        (
            0x0004f743,
            "N approach, FarmLumbermill01",
            285.33,
            621.90,
            -1.82,
        ),
        (
            0x00018fe2,
            "Leg B smithy wall, FarmhouseSmith01",
            307.03,
            632.40,
            -1.21,
        ),
        (
            0x000c052a,
            "Leg D stairs path, WalkwayBend01",
            272.55,
            650.12,
            -3.18,
        ),
        (
            0x0004d7c4,
            "Leg E stairs path, WalkwayCEnd02",
            275.00,
            618.20,
            -2.01,
        ),
    ];
    for (ref_id, label, x, z, feet_y) in checks {
        println!("\n--- {label} at ({:.2},{:.2}) ---", x, z);
        let ground = ground_at(&floor, &terrain, x, z, feet_y + STEP_HEIGHT);
        let band_lo = ground + STEP_HEIGHT;
        let band_hi = ground + PLAYER_HEIGHT;
        println!(
            "  ground {:.2} m, band [{:.2},{:.2}], intervals {:?}",
            ground,
            band_lo,
            band_hi,
            obstacles.intervals_at(x, z)
        );
        dump_blocking_geometry(
            &mut provider, &data, &bounds, ref_id, x, z, band_lo, band_hi,
        );
    }

    // ---- Part 7: the deck -> platform link ----
    // The platform (sawmill + wheel housing, refs at y=1.30)
    // sits ~3.25 m above the terrain (-1.95). The walkway deck
    // is the only approach. Profile the ground along the
    // walkway centerline, then walk the southern route around
    // the firewood pile, up the stairs, and along the deck to
    // the platform.
    println!("\n=== Part 7: deck -> platform ===");
    println!("--- height profile (floor heights + terrain) ---");
    let profile = [
        ("road deck", 310.33f32, 632.40f32),
        ("walkway S", 282.01, 655.96),
        ("walkway bend", 278.48, 651.67),
        ("bend S", 274.08, 648.77),
        ("stairs1 base", 272.24, 650.00),
        ("stairs1 top", 272.24, 647.47),
        ("deck mid", 272.68, 635.00),
        ("deck N end", 272.68, 618.82),
        ("stairs4", 274.95, 620.96),
        ("sawmill", 275.39, 633.05),
        ("wheel ref", 280.72, 627.73),
        ("platform mid", 278.00, 630.00),
    ];
    for (label, x, z) in profile {
        println!(
            "  {:<14} ({:.2},{:.2}): floors {:?}, terrain {:?}",
            label,
            x,
            z,
            floor.heights_at(x, z),
            terrain.height_at(x, z)
        );
    }

    // Leg F: southern route around the firewood pile (pile at
    // (291.94, 650.28), ~3 m wide — pass south of it at z=654.5),
    // then west to the stairs base.
    println!("\n--- Leg F: southern route around the firewood pile ---");
    let route_f = [
        ("road", Vec3::new(310.02, 0.0, 650.60)),
        ("south of pile", Vec3::new(293.00, 0.0, 654.50)),
        ("west of pile", Vec3::new(285.00, 0.0, 652.00)),
        ("stairs approach", Vec3::new(278.00, 0.0, 648.00)),
        ("stairs base", Vec3::new(272.24, 0.0, 650.00)),
        ("stairs top", Vec3::new(272.24, 0.0, 647.47)),
        ("deck north", Vec3::new(272.68, 0.0, 630.00)),
        ("sawmill", sawmill_pos),
    ];
    let mut leg_start = route_f[0].1;
    for (name, target) in &route_f[1..] {
        println!("  segment -> {name} ({:.2},{:.2})", target.x, target.z);
        let end = walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            leg_start,
            *target,
            500,
        );
        match end {
            Some(feet) => leg_start = feet,
            None => {
                println!("  ROUTE STOPS at the {name} segment");
                break;
            }
        }
    }

    // ---- Part 8: is the platform reachable at all? ----
    // Leg F died at the stairs base (deck underside). Two
    // questions remain: (a) from ON the deck, does the walk
    // north reach the platform (deck mid 0.70 m -> platform
    // 1.30 m is a 0.60 m rise — over STEP_HEIGHT unless a
    // stair/ramp spans it)? (b) is the stairs base reachable
    // from the south on a line west of the deck edge (Leg D's
    // line, x=272.24, was blocked by a cell sliver)?
    println!("\n=== Part 8: platform reachability ===");
    println!("--- fine profile: deck mid -> platform ---");
    for (label, x, z) in [
        ("deck 632", 272.68f32, 632.00f32),
        ("deck 630", 273.50, 630.00),
        ("deck 629", 274.50, 629.00),
        ("plat edge", 275.39, 631.00),
        ("plat S", 276.00, 629.00),
        ("plat W", 274.00, 632.00),
    ] {
        println!(
            "  {:<10} ({:.2},{:.2}): floors {:?}, terrain {:?}",
            label,
            x,
            z,
            floor.heights_at(x, z),
            terrain.height_at(x, z)
        );
    }

    // Leg G: start ON the deck at the stairs top, walk north
    // to the sawmill. The start feet are forced to the deck
    // (-1.63) — walk_leg_to keeps a nonzero start.y.
    println!("\n--- Leg G: deck walk, stairs top -> sawmill ---");
    let deck_start = Vec3::new(272.24, -1.63, 647.47);
    let g1 = walk_leg_to(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        deck_start,
        Vec3::new(272.68, 0.0, 630.00),
        500,
    );
    if let Some(feet) = g1 {
        println!("  (deck north reached, feet {:.2} m)", feet.y);
        walk_leg(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            Vec3::new(feet.x, feet.y, feet.z),
            sawmill_pos,
            300,
        );
    }

    // Leg H: southern approach to the stairs base on a line
    // west of the deck edge (x=271.50).
    println!("\n--- Leg H: stairs base from the south, x=271.50 ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(271.50, 0.0, 652.00),
        Vec3::new(271.50, 0.0, 647.47),
        300,
    );

    // ---- Part 9: settle the three open questions ----
    // (Q1) Leg G's FarmLumbermill01 block at (272.38,641.97):
    // real wall, over-broad hull footprint, or a sloped
    // triangle whose FULL y-span overstates the block at that
    // cell? (Q2) Is there ANY line onto the stairs / deck that
    // works today? (Q3) Once on the north deck, is the platform
    // reachable?
    println!("\n=== Part 9: Leg G block anatomy + route sweep ===");

    // 9a: the Leg G block cell, with point-in-triangle +
    // y-at-point for the step-in point (272.38,641.87).
    println!("\n--- 9a: Leg G block cell, FarmLumbermill01 ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x0004f743,
        272.38,
        641.87,
        -1.41,
        -0.01,
    );
    println!("  --- FarmLumbermill01 footprints (world) ---");
    dump_ref_collision_world(&mut provider, &data, 0x0004f743, "mill building");

    // 9b: deck walk x-sweep, stairs top -> deck 632.
    println!("\n--- 9b: deck walk x-sweep (z 647.47 -> 632.00) ---");
    for x in [271.00f32, 271.50, 272.00, 272.38, 273.00, 273.50] {
        println!("  x={x:.2}:");
        walk_leg(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            Vec3::new(x, 0.0, 647.47),
            Vec3::new(x, 0.0, 632.00),
            500,
        );
    }

    // 9c: stairs1 + bend world geometry — where the treads and
    // the deck edge actually sit.
    println!("\n--- 9c: WalkwayStairs1 world collision ---");
    dump_ref_collision_world(&mut provider, &data, 0x000c052b, "stairs1");
    println!("\n--- 9c: WalkwayBend01 world collision ---");
    dump_ref_collision_world(&mut provider, &data, 0x000c052a, "bend");

    // 9d: southern approach x-sweep (Leg H was x=271.50).
    println!("\n--- 9d: southern approach x-sweep (z 652.00 -> 647.47) ---");
    for x in [271.00f32, 271.25, 272.24] {
        println!("  x={x:.2}:");
        walk_leg(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            Vec3::new(x, 0.0, 652.00),
            Vec3::new(x, 0.0, 647.47),
            300,
        );
    }

    // 9e: north deck -> sawmill -> wheel.
    println!("\n--- 9e: north deck -> sawmill -> wheel ---");
    let n1 = walk_leg_to(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(272.68, 1.30, 632.00),
        sawmill_pos,
        300,
    );
    if let Some(feet) = n1 {
        println!("  (sawmill reached, feet {:.2} m)", feet.y);
        walk_leg(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            Vec3::new(feet.x, feet.y, feet.z),
            Vec3::new(280.72, 0.0, 627.73),
            300,
        );
    }

    // 9f: stairs climb from the west line — diagonal onto the
    // stairs top, and stepping east onto the deck at stairs
    // latitude.
    println!("\n--- 9f: stairs climb, diagonal (271.00,650.00) -> stairs top ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(271.00, 0.0, 650.00),
        Vec3::new(272.24, 0.0, 647.47),
        300,
    );
    println!("\n--- 9f: step east onto deck at z=647.47 ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(271.00, 0.0, 647.47),
        Vec3::new(273.00, 0.0, 647.47),
        300,
    );

    // 9g: Leg H corner-clip quantification — is the player
    // point inside the blocking triangle, or only its cell?
    println!("\n--- 9g: Leg H block cell, WalkwayBend01 ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x000c052a,
        271.50,
        649.30,
        -2.05,
        -0.65,
    );

    // ---- Part 10: the fix in place — sawmill cell + routes ----
    // Parts 8/9 above re-run as the before/after proof for the
    // per-cell y-span clamp. Part 10 answers the two remaining
    // questions: is the 9e log-pile block real geometry or the
    // same overstatement, and does a full road -> wheel route
    // work end to end?
    println!("\n=== Part 10: sawmill cell + full route ===");

    // 10a: the 9e block cell, sawmill ref (feet (272.77,632.04),
    // dir toward the sawmill, ahead (272.86,632.08), band from
    // feet 1.30 m).
    println!("\n--- 10a: 9e block cell, ResourceObjectSawmill ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x00071dfc,
        272.86,
        632.08,
        1.60,
        3.00,
    );

    // 10b: north deck -> wheel approach, around the log pile.
    // North side first, then south side as a fallback. (The
    // wheel pivot itself is not a waypoint: the axle capsule
    // legitimately blocks standing inside the wheel.)
    println!("\n--- 10b: north deck -> wheel, north around the pile ---");
    let mut feet = Vec3::new(272.68, 1.30, 632.00);
    let mut north_ok = true;
    for (wx, wz) in [(275.00f32, 629.00f32), (280.00, 628.50), (283.00, 630.50)] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            300,
        ) {
            Some(f) => feet = f,
            None => {
                north_ok = false;
                break;
            }
        }
    }
    if north_ok {
        println!("  NORTH ROUTE REACHES the wheel approach");
    }
    println!("\n--- 10b: north deck -> wheel, south around the pile ---");
    let mut feet = Vec3::new(272.68, 1.30, 632.00);
    let mut south_ok = true;
    for (wx, wz) in [(275.00f32, 635.00f32), (280.00, 635.00), (283.00, 633.50)] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            300,
        ) {
            Some(f) => feet = f,
            None => {
                south_ok = false;
                break;
            }
        }
    }
    if south_ok {
        println!("  SOUTH ROUTE REACHES the wheel approach");
    }

    // 10c: full end-to-end route, road -> wheel. Legs 1-3 were
    // proven in Leg C / Leg F; legs 4-5 are the deck south
    // go-around (new); leg 6 is the proven west corridor (9d);
    // leg 7 is the proven east step onto the stairs (9f); leg 8
    // is THE FIX TEST (Leg G / 9b blocked here before); legs
    // 9-11 are the north-around route from 10b.
    println!("\n--- 10c: FULL ROUTE road -> wheel ---");
    let route: [(f32, f32); 11] = [
        (310.02, 650.60), // south of smithy
        (293.00, 654.50), // south of pile
        (285.00, 652.00), // west of pile
        (276.00, 654.00), // deck south go-around
        (271.00, 652.00), // west corridor south
        (271.00, 647.47), // corridor north
        (272.24, 647.47), // stairs top
        (272.68, 632.00), // deck north (THE FIX TEST)
        (275.00, 629.00), // north around the pile
        (280.00, 628.50),
        (283.00, 630.50), // wheel approach
    ];
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut route_ok = true;
    for (i, (wx, wz)) in route.iter().enumerate() {
        println!("  leg {} -> ({:.2},{:.2})", i + 1, wx, wz);
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(*wx, 0.0, *wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  ROUTE STOPS at leg {}", i + 1);
                route_ok = false;
                break;
            }
        }
    }
    if route_ok {
        println!(
            "  FULL ROUTE COMPLETE: road -> wheel, feet ({:.2},{:.2}) {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // 10d: north stairs approach from the east (alternate
    // route — Leg E was wedged from the north).
    println!("\n--- 10d: north stairs approach from the east ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(280.00, 0.0, 621.00),
        Vec3::new(275.00, 0.0, 621.00),
        300,
    );
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(275.00, 0.0, 621.00),
        Vec3::new(272.68, 0.0, 618.82),
        300,
    );

    // ---- Part 11: vertical circulation ----
    // The fix moved the deck-walk block 2.5 m north (Leg G now
    // stops at z=639.47 on the slope surface itself), but the
    // player never climbs from the low levels (-1.71 south /
    // -0.86 north) to the platform (1.30) — and the census
    // shows NO walkway pieces between z=621 and z=647. So what
    // connects the levels? Fine floor profiles + attribution
    // settle it, plus revised routes (rock go-around, pile
    // doglegs, north full route).
    println!("\n=== Part 11: vertical circulation ===");

    // 11a: fine floor profiles, three columns.
    println!("\n--- 11a: floor profile x=272.50, z 650 -> 616 ---");
    for z in (616..=650).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(272.50, z as f32),
            terrain.height_at(272.50, z as f32)
        );
    }
    println!("\n--- 11a: floor profile x=275.00, z 645 -> 625 ---");
    for z in (625..=645).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(275.00, z as f32),
            terrain.height_at(275.00, z as f32)
        );
    }

    // 11b: who owns each floor level?
    println!("\n--- 11b: floor attribution ---");
    for (label, x, z, h) in [
        ("low deck", 272.50f32, 640.00f32, -1.71f32),
        ("mid floor", 272.50, 635.00, 0.70),
        ("platform", 272.50, 632.00, 1.30),
        ("north deck", 272.68, 618.82, -0.86),
    ] {
        let owners = attribute_floor(&mut provider, &data, x, z, h);
        println!("  {label} ({:.2},{:.2}) h={:.2}:", x, z, h);
        if owners.is_empty() {
            println!("    NO ref owns this floor (terrain? stale grid?)");
        }
        for (r, e, m, ph) in &owners {
            println!("    {r:#010x} {e} ({m}) plane h={ph:.2}");
        }
    }

    // 11c: the NEW Leg G block cell (272.44, 639.37).
    println!("\n--- 11c: new Leg G block cell, FarmLumbermill01 ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x0004f743,
        272.44,
        639.37,
        -1.41,
        -0.01,
    );

    // 11d: the 10b-south building cell (275.07, 634.02).
    println!("\n--- 11d: 10b-south block cell, FarmLumbermill01 ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x0004f743,
        275.07,
        634.02,
        1.60,
        3.00,
    );

    // 11e: south route v2 — rock go-around via (280, 656).
    println!("\n--- 11e: south route v2 (rock go-around) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    for (wx, wz) in [
        (310.02f32, 650.60f32),
        (293.00, 654.50),
        (285.00, 652.00),
        (280.00, 656.00),
        (271.00, 652.00),
        (271.00, 647.47),
        (272.24, 647.47),
    ] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  SOUTH ROUTE V2 STOPS before ({:.2},{:.2})", wx, wz);
                break;
            }
        }
    }

    // 11f: north full route — road -> north stairs -> deck N ->
    // platform south walk.
    println!("\n--- 11f: north route, road -> stairs approach ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut north_ok = true;
    for (wx, wz) in [(300.00f32, 625.00f32), (290.00, 622.00), (280.00, 621.00)] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  NORTH APPROACH STOPS before ({:.2},{:.2})", wx, wz);
                north_ok = false;
                break;
            }
        }
    }
    if north_ok {
        println!("--- 11f: north route, stairs -> deck N ---");
        for (wx, wz) in [(275.00f32, 621.00f32), (272.68, 618.82)] {
            match walk_leg_to(
                &mut provider,
                &data,
                &bounds,
                &floor,
                &obstacles,
                &terrain,
                feet,
                Vec3::new(wx, 0.0, wz),
                300,
            ) {
                Some(f) => feet = f,
                None => {
                    println!("  NORTH STAIRS STOP before ({:.2},{:.2})", wx, wz);
                    north_ok = false;
                    break;
                }
            }
        }
    }
    if north_ok {
        println!("--- 11f: north route, deck N -> platform (THE circulation test) ---");
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(272.68, 0.0, 632.00),
            600,
        ) {
            Some(f) => {
                println!(
                    "  DECK N -> PLATFORM REACHED, feet ({:.2},{:.2}) {:.2} m",
                    f.x, f.z, f.y
                );
            }
            None => println!("  DECK N -> PLATFORM BLOCKED"),
        }
    }

    // 11g: pile go-arounds v2.
    println!("\n--- 11g: pile north v2 (west dogleg) ---");
    let mut feet = Vec3::new(272.68, 1.30, 632.00);
    let mut ok = true;
    for (wx, wz) in [(271.50f32, 630.00f32), (273.00, 628.00), (278.00, 628.00), (283.00, 630.50)]
    {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            300,
        ) {
            Some(f) => feet = f,
            None => {
                ok = false;
                break;
            }
        }
    }
    if ok {
        println!("  PILE NORTH V2 REACHES the wheel approach");
    }
    println!("\n--- 11g: pile south v2 (NE dogleg from leg-1 endpoint) ---");
    let mut feet = Vec3::new(274.09, 1.30, 633.82);
    let mut ok = true;
    for (wx, wz) in [(280.00f32, 632.00f32), (283.00, 630.50)] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            300,
        ) {
            Some(f) => feet = f,
            None => {
                ok = false;
                break;
            }
        }
    }
    if ok {
        println!("  PILE SOUTH V2 REACHES the wheel approach");
    }

    // ---- Part 12: the ramp fix + revised routes ----
    // Part 11's profiles proved the mill building's ramp is the
    // ONLY way onto the platform (1.30 m): the north deck ends
    // at z=619 with a 4 m floor gap and a 3.2 m cliff, the east
    // is the river, and the ramp (0.41 m/m, rising -1.74 at
    // z=641 to 1.30 at z=633) is the only link. It was
    // unclimbable because the 1 m FloorGrid quantized it into
    // 0.41 m steps, each above STEP_HEIGHT. The grid is now
    // 0.25 m (matching the obstacle grid) — the ramp steps
    // 0.10 m per cell. This part proves the climb and re-tests
    // the routes that were blocked by its consequences.
    println!("\n=== Part 12: the ramp fix + revised routes ===");

    // 12a: platform extent — west column + south column.
    println!("\n--- 12a: floor profile x=271.00, z 633 -> 626 ---");
    for z in (626..=633).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(271.00, z as f32),
            terrain.height_at(271.00, z as f32)
        );
    }
    println!("\n--- 12a: floor profile x=280.00, z 638 -> 630 ---");
    for z in (630..=638).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(280.00, z as f32),
            terrain.height_at(280.00, z as f32)
        );
    }

    // 12b: who blocks the north approach at (293.29, 623.13)?
    // 11f's attribution (15 m from the ref position) found NO
    // single ref — the mill building's ref sits 20 m away.
    // Census + a direct dump of the building's triangles.
    println!("\n--- 12b: refs within 25 m of (293.29,623.13) ---");
    let mut near_approach: Vec<(f32, &dovah_app::cell::PlacedObject)> = data
        .objects
        .iter()
        .map(|o| {
            let p = coords::to_bevy_position(o.position);
            let d = ((p.x - 293.29).powi(2) + (p.z - 623.13).powi(2)).sqrt();
            (d, o)
        })
        .filter(|(d, _)| *d <= 25.0)
        .collect();
    near_approach.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (d, o) in &near_approach {
        let p = coords::to_bevy_position(o.position);
        println!(
            "  {:.1} m {:#010x} {} at ({:.2},{:.2},{:.2}) {}",
            d,
            o.ref_form_id,
            o.base_edid,
            p.x,
            p.y,
            p.z,
            o.model_path.as_deref().unwrap_or("-")
        );
    }
    println!("\n--- 12b: mill building triangles at (293.29,623.13), band [-1.59,-0.19] ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x0004f743,
        293.29,
        623.13,
        -1.59,
        -0.19,
    );

    // 12c: south route v3 — the direct z=652 line, threading
    // between the rock (278.58,653.58) and WalkwayFull01
    // (282.01,655.96). No (280,656) detour (that hit Full01).
    println!("\n--- 12c: south route v3 (direct z=652 line) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    for (wx, wz) in [
        (310.02f32, 650.60f32),
        (293.00, 654.50),
        (285.00, 652.00),
        (271.00, 652.00),
        (271.00, 647.47),
        (272.24, 647.47),
    ] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  SOUTH ROUTE V3 STOPS before ({:.2},{:.2})", wx, wz);
                break;
            }
        }
    }

    // 12d: THE RAMP CLIMB (verbose) — stairs top to platform.
    // Before the fix the player stayed at feet -1.71 on the
    // terrain and hit the building's slope at z=639.47. Now
    // the feet should rise -1.63 -> 1.30 up the ramp.
    println!("\n--- 12d: ramp climb, stairs top -> platform ---");
    walk_leg(
        &mut provider,
        &data,
        &bounds,
        &floor,
        &obstacles,
        &terrain,
        Vec3::new(272.24, 0.0, 647.47),
        Vec3::new(272.50, 0.0, 633.00),
        600,
    );

    // 12e: the FULL mill walk-up, road to wheel approach, one
    // chain — the proof the task asks for.
    println!("\n--- 12e: full mill walk-up (road -> wheel approach) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz) in [
        (310.02f32, 650.60f32),
        (293.00, 654.50),
        (285.00, 652.00),
        (271.00, 652.00),
        (271.00, 647.47),
        (272.24, 647.47),
        (272.50, 640.00),
        (272.50, 633.00),
        (274.09, 633.82),
        (276.00, 635.50),
        (283.00, 635.50),
        (283.00, 630.50),
    ] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  FULL ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  FULL MILL WALK-UP REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // 12f: pile north v3 — deeper dogleg, west of the pile's NW
    // corner (271.64,629.82) before turning east.
    println!("\n--- 12f: pile north v3 (deep west dogleg) ---");
    let mut feet = Vec3::new(272.68, 1.30, 632.00);
    let mut ok = true;
    for (wx, wz) in [
        (271.00f32, 630.50f32),
        (271.00, 628.00),
        (273.00, 628.00),
        (280.00, 628.00),
        (283.00, 630.50),
    ] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            300,
        ) {
            Some(f) => feet = f,
            None => {
                ok = false;
                break;
            }
        }
    }
    if ok {
        println!("  PILE NORTH V3 REACHES the wheel approach");
    }

    // 12g: pile south v3 — east at z=635.50, well south of the
    // building's south face line, then north to the wheel.
    println!("\n--- 12g: pile south v3 (east at z=635.50) ---");
    let mut feet = Vec3::new(274.09, 1.30, 633.82);
    let mut ok = true;
    for (wx, wz) in [(276.00f32, 635.50f32), (283.00, 635.50), (283.00, 630.50)] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            300,
        ) {
            Some(f) => feet = f,
            None => {
                ok = false;
                break;
            }
        }
    }
    if ok {
        println!("  PILE SOUTH V3 REACHES the wheel approach");
    }

    // 12h: north approach v2 — further north (z=620) to clear
    // the (293.29,623.13) block. Deck N is a dead end for the
    // platform (11a), but the stairs route itself matters.
    println!("\n--- 12h: north approach v2 (via z=620) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut ok = true;
    for (wx, wz) in [
        (300.00f32, 620.00f32),
        (290.00, 620.00),
        (280.00, 621.00),
        (275.00, 621.00),
        (272.68, 618.82),
    ] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                ok = false;
                break;
            }
        }
    }
    if ok {
        println!("  NORTH APPROACH V2 REACHES deck N");
    }

    // ---- Part 13: finish the route ----
    // 12d PROVED the ramp climb (feet -1.74 -> 1.10 up the
    // ramp) and 12c proved the z=652 line, but the full route
    // stopped twice on route details, not new blockers:
    // (a) the 1.5 m arrival radius let the player stop at
    // x=272.48 instead of the x<=271.00 west corridor, so the
    // diagonal north leg passed UNDER the deck at low terrain
    // (feet -2.65, clearance 0.67 m — a genuine wedge);
    // (b) the pile south-around hit an unidentified building
    // obstacle at (276.50,634.73), interval (1.31,1.80).
    // This part dumps that obstacle, profiles the platform's
    // south edge, identifies the north-approach face with a
    // 30 m attribution radius, and re-runs the full route
    // with overshoot waypoints.
    println!("\n=== Part 13: finish the route ===");

    // 13a: the pile-south obstacle at (276.50,634.73).
    println!("\n--- 13a: building triangles at (276.50,634.73), band [1.71,3.11] ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x0004f743,
        276.50,
        634.73,
        1.71,
        3.11,
    );

    // 13b: platform south edge at x=276 and x=278.
    println!("\n--- 13b: floor profile x=276.00, z 637 -> 633 ---");
    for z in (633..=637).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(276.00, z as f32),
            terrain.height_at(276.00, z as f32)
        );
    }
    println!("\n--- 13b: floor profile x=278.00, z 637 -> 633 ---");
    for z in (633..=637).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(278.00, z as f32),
            terrain.height_at(278.00, z as f32)
        );
    }

    // 13c: who blocks the north approach? 11f (293.29,623.13)
    // and 12h (296.25,620.63) share the interval bottom
    // -2.2556968 exactly — the same face. The 15 m radius
    // found nothing; try 30 m.
    println!("\n--- 13c: wide attribution (30 m) at (293.29,623.13) ---");
    let guilty = attribute_block(
        &mut provider,
        &data,
        &bounds,
        &floor,
        293.29,
        623.13,
        -1.59,
        -0.19,
        30.0,
    );
    if guilty.is_empty() {
        println!("    attribution: NO single ref within 30 m blocks that cell");
    }
    for (r, e, m) in &guilty {
        println!("    BLOCKED BY: {r:#010x} {e} ({m})");
    }
    println!("\n--- 13c: wide attribution (30 m) at (296.25,620.63) ---");
    let guilty = attribute_block(
        &mut provider,
        &data,
        &bounds,
        &floor,
        296.25,
        620.63,
        -1.68,
        -0.28,
        30.0,
    );
    if guilty.is_empty() {
        println!("    attribution: NO single ref within 30 m blocks that cell");
    }
    for (r, e, m) in &guilty {
        println!("    BLOCKED BY: {r:#010x} {e} ({m})");
    }

    // 13d: full route v2 — overshoot waypoints. (269.00,652.00)
    // guarantees x <= 270.5 on arrival (west of the deck's
    // min-x 271.30); (269.00,647.00) keeps the north leg in the
    // west corridor; the south-around hugs the platform's
    // south edge (z=636.00) past the (276.50,634.73) obstacle.
    println!("\n--- 13d: full mill walk-up v2 (road -> wheel approach) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz) in [
        (310.02f32, 650.60f32),
        (293.00, 654.50),
        (285.00, 652.00),
        (269.00, 652.00),
        (269.00, 647.00),
        (272.24, 647.47),
        (272.50, 640.00),
        (272.50, 633.00),
        (274.09, 633.82),
        (275.00, 636.00),
        (283.00, 636.00),
        (283.00, 630.50),
    ] {
        match walk_leg_to(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  FULL ROUTE V2 STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  FULL MILL WALK-UP V2 REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // ---- Part 14: the rock + precision route ----
    // 13d's overshoot worked (arrived x=270.48, west of the
    // deck) but the first step north hit RockL05 0x00018ff2 —
    // a boulder sitting in the west corridor at (270.45,651.93).
    // This part dumps the rock, dumps the north-approach face
    // suspects directly (the 30 m attribution found nothing —
    // the interval may be a merge, or from a ref the
    // attribution skips), and re-runs the full route via x=267
    // with 0.5 m arrival radii on the corridor legs.
    println!("\n=== Part 14: the rock + precision route ===");

    // 14a: the rock in the west corridor.
    println!("\n--- 14a: RockL05 0x00018ff2 world collision ---");
    dump_ref_collision_world(&mut provider, &data, 0x00018ff2, "rock L05");

    // 14b: north-face suspects at (293.29,623.13), band
    // [-1.59,-0.19]. The interval bottom -2.2556968 is shared
    // by both north blocks — a fingerprint worth matching.
    println!("\n--- 14b: north-face suspects at (293.29,623.13) ---");
    for (ref_id, label) in [
        (0x00013308u32, "DirtCliffs01"),
        (0x000c052du32, "WalkwayBend03"),
        (0x000c052eu32, "WalkwayBend01"),
        (0x0004d7a6u32, "FirewoodPileLarge01"),
        (0x00018fe2u32, "FarmhouseSmith01"),
    ] {
        println!("  -- {label} {ref_id:#010x} --");
        dump_cell_triangles(
            &mut provider,
            &data,
            &bounds,
            ref_id,
            293.29,
            623.13,
            -1.59,
            -0.19,
        );
    }

    // 14c: full route v3 — via x=267 (west of RockL05) with
    // 0.5 m arrival radii on the corridor legs. The
    // south-around turn is (276.00,635.75): south of the
    // faces' west end (z=635.25) and on the platform (1.30 at
    // z=635–637 for x=276–278).
    println!("\n--- 14c: full mill walk-up v3 (road -> wheel approach) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (267.00, 652.00, 0.5),
        (267.00, 647.00, 0.5),
        (272.24, 647.47, 0.5),
        (272.50, 640.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (283.00, 635.75, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  FULL ROUTE V3 STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  FULL MILL WALK-UP V3 REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // ---- Part 15: the direct route ----
    // 14a: RockL05 spans x[266.54,270.74] z[647.75,652.68] — it
    // closes the whole west corridor, not just x=270. The
    // stairs/deck were a red herring all along: the ramp foot
    // (272.50,641.00) is at TERRAIN level (ramp -1.74 =
    // terrain -1.72), so the player walks straight from the
    // south onto the ramp — around the deck's EAST side (the
    // deck spans x 271.30–276.36, z 646.36–651.45; the direct
    // line from (285,652) to (272.5,641) stays east of x=279
    // until z<646, then angles west north of the deck). No
    // stairs, no west corridor, no rock, no wedge. Leg F
    // already proved the first half ((285,652)->(279,648)
    // arrived); it blocked only because it then turned WEST
    // under the deck instead of continuing NW to the ramp foot.
    // 15a is the direct route end-to-end; 15b is the x=271.10
    // corridor fallback (the 0.56 m gap between the rock's east
    // edge 270.74 and the deck's west edge 271.30 — 9d proved
    // the cell [271.00,271.25] clear).
    println!("\n=== Part 15: the direct route ===");

    // 15a: direct — road -> ramp foot -> platform -> wheel.
    println!("\n--- 15a: direct mill walk-up (road -> wheel approach) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (272.50, 641.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (283.00, 635.75, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  DIRECT ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  DIRECT MILL WALK-UP REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // 15b: corridor fallback — the x=271.10 line. The
    // (270.60,652.00) waypoint sits inside the rock's
    // footprint on purpose: the player approaches from the
    // east and stops 0.5 m short, at x≈271.10, without ever
    // reaching the rock; the north leg is then vertical in
    // the 9d-proven cell [271.00,271.25].
    println!("\n--- 15b: corridor fallback (x=271.10 line) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (270.60, 652.00, 0.5),
        (271.10, 647.47, 0.5),
        (272.24, 647.47, 0.5),
        (272.50, 640.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (283.00, 635.75, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  CORRIDOR ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  CORRIDOR MILL WALK-UP REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // ---- Part 16: the last 4 metres ----
    // 15a proved everything except the final east leg: the
    // direct line works, the ramp climb from the terrain works
    // (feet -1.64 -> 1.30), the south-around turn works — but
    // the east leg at z=635.75 blocks at (279.02,635.66) on a
    // 7 cm sliver interval (2.05,2.12) from the building. 16a
    // dumps it; 16c/16d re-run the full route with the east leg
    // offset north (z=634.75) and south (z=636.50).
    // 15b's corridor block vs 9d's pass needs one note: 9d
    // (run 6) passed x=271.00 from the same start, 15b blocked
    // x=271.09 at the same point. 16e (below) proves the
    // difference is NOT the grid version — the current grids
    // reproduce run 6 exactly. It is a CELL BOUNDARY: the
    // obstacle-grid column boundary sits at x=271.057 (origin
    // 234.057 + 148*0.25), so x=271.00 is in the clear cell
    // and x=271.09 is in the deck-clipped cell. The corridor
    // is real but exactly one 0.25 m cell wide. 9d was not an
    // anomaly; the earlier "grid-version" theory is REFUTED.
    println!("\n=== Part 16: the last 4 metres ===");

    // 16a: the (2.05,2.12) sliver at (279.02,635.66).
    println!("\n--- 16a: building triangles at (279.02,635.66), band [1.60,3.00] ---");
    dump_cell_triangles(
        &mut provider,
        &data,
        &bounds,
        0x0004f743,
        279.02,
        635.66,
        1.60,
        3.00,
    );

    // 16b: platform extent at x=279 and x=282.
    println!("\n--- 16b: floor profile x=279.00, z 637 -> 633 ---");
    for z in (633..=637).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(279.00, z as f32),
            terrain.height_at(279.00, z as f32)
        );
    }
    println!("\n--- 16b: floor profile x=282.00, z 637 -> 633 ---");
    for z in (633..=637).rev() {
        println!(
            "  z={}: floors {:?}, terrain {:?}",
            z,
            floor.heights_at(282.00, z as f32),
            terrain.height_at(282.00, z as f32)
        );
    }

    // 16c: direct route, east leg offset NORTH (z=634.75).
    println!("\n--- 16c: direct route, east leg north (z=634.75) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (272.50, 641.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (279.00, 634.75, 0.5),
        (283.00, 634.75, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  NORTH-OFFSET ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  NORTH-OFFSET ROUTE REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // 16d: direct route, east leg offset SOUTH (z=636.50).
    println!("\n--- 16d: direct route, east leg south (z=636.50) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (272.50, 641.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (279.00, 636.50, 0.5),
        (283.00, 636.50, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  SOUTH-OFFSET ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  SOUTH-OFFSET ROUTE REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // 16e: re-run the 9d x-sweep with the current grids.
    println!("\n--- 16e: southern approach x-sweep, current grids (z 652.00 -> 647.47) ---");
    for x in [271.00f32, 271.25] {
        println!("  x={:.2}:", x);
        walk_leg(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            Vec3::new(x, 0.0, 652.00),
            Vec3::new(x, 0.0, 647.47),
            600,
        );
    }

    // ---- Part 17: the sliver, identified ----
    // 16a's SAT dump found NOTHING at (279.02,635.66) where the
    // attribution proves the building blocks with (2.05,2.12)
    // — the SAT and clip overlap tests disagree on a
    // boundary-grazing edge. 17a re-dumps all three east-leg
    // block points with the clip test (the grid's own test).
    // 17b maps the east-leg area: blocked vs clear vs no
    // platform, per 0.5 m. 17c tries the pinch due east at
    // z=635.50; 17d goes around the faces' west end — north
    // at x=275.50 (west of the building's corner) to z=634.50,
    // then east on the open deck north of the face line.
    println!("\n=== Part 17: the sliver, identified ===");

    // 17a: clip dumps at the three east-leg block points.
    for (px, pz) in [(279.02f32, 635.66f32), (278.52, 636.37), (276.40, 635.40)] {
        println!(
            "\n--- 17a: building triangles (CLIP) at ({:.2},{:.2}), band [1.60,3.00] ---",
            px, pz
        );
        dump_cell_triangles_clip(
            &mut provider,
            &data,
            &bounds,
            0x0004f743,
            px,
            pz,
            1.60,
            3.00,
        );
    }

    // 17b: compact map of the east-leg area. x 275.0 -> 290.0
    // step 0.5 (31 columns). Per cell: 'B' = blocked in the
    // band [1.60,3.00] (feet 1.30), '.' = clear AND platform
    // floor (1.29-1.31) under it, 'o' = clear but NO platform
    // (terrain only — stepping here drops off the deck).
    println!("\n--- 17b: east-leg map (x 275.0 -> 290.0 step 0.5) ---");
    println!("  legend: B=blocked  .=clear+platform  o=clear, no platform");
    println!("  x:      275.0    277.5    280.0    282.5    285.0    287.5    290.0");
    for z in [636.50f32, 635.75, 635.50, 635.00, 634.50, 634.00, 633.00, 632.00, 631.00, 630.50] {
        let mut row = String::new();
        let mut x = 275.0f32;
        while x <= 290.01 {
            let iv = obstacles.intervals_at(x, z);
            let blocked = move_blocked(iv, 1.60, 3.00);
            let platform = floor
                .heights_at(x, z)
                .iter()
                .any(|h| (1.29..=1.31).contains(h));
            row.push(if blocked {
                'B'
            } else if platform {
                '.'
            } else {
                'o'
            });
            x += 0.5;
        }
        println!("  z={:6.2}: {}", z, row);
    }

    // 17c: full route, east leg due east at z=635.50.
    println!("\n--- 17c: direct route, east leg due east (z=635.50) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (272.50, 641.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (279.00, 635.50, 0.5),
        (283.00, 635.50, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  DUE-EAST ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  DUE-EAST ROUTE REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // 17d: full route, west-around: north at x=275.50 (west of
    // the building's corner) to z=634.50, then east on the
    // open deck north of the face line.
    println!("\n--- 17d: direct route, west-around (north at x=275.50, east at z=634.50) ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (272.50, 641.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (275.50, 634.50, 0.5),
        (283.00, 634.50, 1.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  WEST-AROUND ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  WEST-AROUND ROUTE REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // ---- Part 18: the diagonal corridor ----
    // 17b's map shows the east leg is crossed by THREE parallel
    // diagonal walls (all parallel to the building's long axis,
    // 45 deg NE): line A = the sliver (2.05-2.16, the railing
    // along the deck's south edge, (278.5,636.5)->(284.5,630.5));
    // line B = the building's south faces
    // ((276.5,635.0)->(281.0,630.5), verified against the face
    // line); line C = an interior line north of the faces. Every
    // east-west leg crosses them perpendicularly and blocks.
    // But between lines A and B there is a ~2.4 m wide diagonal
    // corridor running NE from the gap between their SW ends
    // (faces end (276.29,635.02); railing ends (278.5,636.5))
    // straight to the wheel approach (283,630.5). 18a re-runs
    // the clip dumps (17a failed on a doubled backslash in the
    // NIF path — fixed); 18b walks the corridor.
    println!("\n=== Part 18: the diagonal corridor ===");

    // 18a: clip dumps at the 17c/17d block points.
    for (px, pz) in [(279.22f32, 635.51f32), (276.26, 634.95)] {
        println!(
            "\n--- 18a: building triangles (CLIP) at ({:.2},{:.2}), band [1.60,3.00] ---",
            px, pz
        );
        dump_cell_triangles_clip(
            &mut provider,
            &data,
            &bounds,
            0x0004f743,
            px,
            pz,
            1.60,
            3.00,
        );
    }

    // 18b: full route via the diagonal corridor between the
    // railing (line A) and the south faces (line B). All
    // corridor legs use r=0.5 — a 1.5 m arrival radius on a
    // 45-degree leg shifts the player ~1 m sideways, too close
    // to the corridor walls.
    println!("\n--- 18b: direct route via the diagonal corridor ---");
    let mut feet = Vec3::new(310.33, 0.0, 632.40);
    let mut full_ok = true;
    for (wx, wz, radius) in [
        (310.02f32, 650.60f32, 1.5f32),
        (293.00, 654.50, 1.5),
        (285.00, 652.00, 1.5),
        (272.50, 641.00, 1.5),
        (272.50, 633.00, 1.5),
        (274.09, 633.82, 1.5),
        (276.00, 635.75, 0.5),
        (277.30, 636.00, 0.5),
        (278.50, 635.00, 0.5),
        (280.20, 633.00, 0.5),
        (282.20, 631.00, 0.5),
        (283.00, 630.50, 1.5),
    ] {
        match walk_leg_to_radius(
            &mut provider,
            &data,
            &bounds,
            &floor,
            &obstacles,
            &terrain,
            feet,
            Vec3::new(wx, 0.0, wz),
            600,
            radius,
        ) {
            Some(f) => feet = f,
            None => {
                println!("  CORRIDOR ROUTE STOPS before ({:.2},{:.2})", wx, wz);
                full_ok = false;
                break;
            }
        }
    }
    if full_ok {
        println!(
            "  CORRIDOR ROUTE REACHED: wheel approach ({:.2},{:.2}) feet {:.2} m",
            feet.x, feet.z, feet.y
        );
    }

    // ---- Part 19: the sliver, identified for real ----
    // 18a's clip dumps found nothing — because they probed the
    // WRONG CELL. The block log prints the player's FEET, but
    // the intervals are at the AHEAD point (0.1 m further along
    // the direction). 17c's feet (279.22,635.51) are in column
    // 180; the ahead point (279.32,635.51) is in column 181.
    // The earlier dumps (11c/11d/13a) worked only because those
    // triangles were giant enough to span both cells. 19
    // re-dumps at the ahead points, with intervals_at printed
    // first to confirm the interval is in that cell.
    println!("\n=== Part 19: the sliver, identified for real ===");
    for (px, pz, label) in [
        (279.12f32, 635.66f32, "15a sliver"),
        (279.32, 635.51, "17c sliver"),
        (276.36, 634.95, "17d faces"),
        (276.50, 635.38, "16c faces"),
    ] {
        println!(
            "\n--- 19: {} ahead point ({:.2},{:.2}), band [1.60,3.00] ---",
            label, px, pz
        );
        println!("  intervals_at: {:?}", obstacles.intervals_at(px, pz));
        dump_cell_triangles_clip(
            &mut provider,
            &data,
            &bounds,
            0x0004f743,
            px,
            pz,
            1.60,
            3.00,
        );
    }
}

/// Walk toward `target` like `walk_leg`, but return the final
/// feet on success (`None` when blocked) so waypoint routes can
/// chain. Quieter: only the block line / arrival line.
#[allow(clippy::too_many_arguments)]
/// Walk toward `target` like `walk_leg`, but return the final
/// feet on success (`None` when blocked) so waypoint routes can
/// chain. Quieter: only the block line / arrival line.
/// Arrival radius 1.5 m (the default — fine for open ground,
/// too coarse for corridors; see `walk_leg_to_radius`).
#[allow(clippy::too_many_arguments)]
fn walk_leg_to(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    floor: &FloorGrid,
    obstacles: &ObstacleGrid,
    terrain: &TerrainHeights,
    start: Vec3,
    target: Vec3,
    max_steps: usize,
) -> Option<Vec3> {
    walk_leg_to_radius(
        provider, data, bounds, floor, obstacles, terrain, start, target, max_steps, 1.5,
    )
}

/// `walk_leg_to` with an explicit arrival radius. Corridors
/// (the west deck corridor, the pile south-around) need 0.5 m:
/// with 1.5 m the player stops short of the turn point and the
/// next leg starts from the wrong side of a wall.
#[allow(clippy::too_many_arguments)]
fn walk_leg_to_radius(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    floor: &FloorGrid,
    obstacles: &ObstacleGrid,
    terrain: &TerrainHeights,
    start: Vec3,
    target: Vec3,
    max_steps: usize,
    arrive_radius: f32,
) -> Option<Vec3> {
    let dir = Vec3::new(target.x - start.x, 0.0, target.z - start.z).normalize_or_zero();
    let start_g = if start.y > -40.0 && start.y < 40.0 && start.y != 0.0 {
        start.y
    } else {
        start_ground(floor, terrain, start.x, start.z)
    };
    let mut feet = Vec3::new(start.x, start_g, start.z);
    let mut steps = 0;
    while steps < max_steps {
        let (next, b) = walk_step(floor, obstacles, terrain, feet, dir);
        if b {
            let ahead_x = feet.x + dir.x * STEP;
            let ahead_z = feet.z + dir.z * STEP;
            let ground = ground_at(floor, terrain, ahead_x, ahead_z, feet.y + STEP_HEIGHT);
            let band_lo = ground + STEP_HEIGHT;
            let band_hi = ground + PLAYER_HEIGHT;
            println!(
                "    BLOCKED after {steps} steps at ({:.2},{:.2}) feet {:.2} m, intervals {:?}",
                feet.x,
                feet.z,
                feet.y,
                obstacles.intervals_at(ahead_x, ahead_z)
            );
            let guilty =
                attribute_block(provider, data, bounds, floor, ahead_x, ahead_z, band_lo, band_hi, 15.0);
            for (r, e, m) in &guilty {
                println!("    BLOCKED BY: {r:#010x} {e} ({m})");
            }
            if guilty.is_empty() {
                println!("    attribution: NO single ref blocks that cell");
            }
            return None;
        }
        feet = next;
        steps += 1;
        let remaining = ((feet.x - target.x).powi(2) + (feet.z - target.z).powi(2)).sqrt();
        if remaining < arrive_radius {
            println!(
                "    arrived ({:.2},{:.2}) feet {:.2} m after {steps} steps",
                feet.x, feet.z, feet.y
            );
            return Some(feet);
        }
    }
    println!(
        "    max steps reached at ({:.2},{:.2}) feet {:.2} m",
        feet.x, feet.z, feet.y
    );
    Some(feet)
}

/// Walk one leg in 0.1 m steps toward `target`, logging every
/// 10th step and the block point with intervals + attribution.
#[allow(clippy::too_many_arguments)]
fn walk_leg(
    provider: &mut AssetProvider,
    data: &CellData,
    bounds: &RoomBounds,
    floor: &FloorGrid,
    obstacles: &ObstacleGrid,
    terrain: &TerrainHeights,
    start: Vec3,
    target: Vec3,
    max_steps: usize,
) {
    let dir = Vec3::new(target.x - start.x, 0.0, target.z - start.z).normalize_or_zero();
    // A nonzero start.y is an explicit feet height (a chained
    // leg starting on a deck); y=0.0 means "probe the ground".
    let start_g = if start.y != 0.0 {
        start.y
    } else {
        start_ground(floor, terrain, start.x, start.z)
    };
    let mut feet = Vec3::new(start.x, start_g, start.z);
    println!(
        "  start ({:.2},{:.2}) ground {:.2} m, dir ({:.3},{:.3}), {:.1} m to target",
        feet.x,
        feet.z,
        feet.y,
        dir.x,
        dir.z,
        ((target.x - start.x).powi(2) + (target.z - start.z).powi(2)).sqrt()
    );
    let mut steps = 0;
    let mut blocked = false;
    while steps < max_steps {
        let (next, b) = walk_step(floor, obstacles, terrain, feet, dir);
        if b {
            blocked = true;
            break;
        }
        feet = next;
        steps += 1;
        if steps % 50 == 0 {
            let remaining =
                ((feet.x - target.x).powi(2) + (feet.z - target.z).powi(2)).sqrt();
            println!(
                "    step {} ({:.2},{:.2}) feet {:.2} m, {:.1} m to target",
                steps, feet.x, feet.z, feet.y, remaining
            );
        }
        let remaining = ((feet.x - target.x).powi(2) + (feet.z - target.z).powi(2)).sqrt();
        if remaining < 1.0 {
            break;
        }
    }
    let dist = ((feet.x - target.x).powi(2) + (feet.z - target.z).powi(2)).sqrt();
    if blocked {
        let ahead_x = feet.x + dir.x * STEP;
        let ahead_z = feet.z + dir.z * STEP;
        let ground = ground_at(floor, terrain, ahead_x, ahead_z, feet.y + STEP_HEIGHT);
        let band_lo = ground + STEP_HEIGHT;
        let band_hi = ground + PLAYER_HEIGHT;
        println!(
            "  BLOCKED after {steps} steps at ({:.2},{:.2}) feet {:.2} m, {:.1} m from target",
            feet.x, feet.z, feet.y, dist
        );
        println!(
            "    ground ahead {:.2} m, band [{:.2}, {:.2}], intervals ahead: {:?}",
            ground,
            band_lo,
            band_hi,
            obstacles.intervals_at(ahead_x, ahead_z)
        );
        let guilty = attribute_block(
            provider, data, bounds, floor, ahead_x, ahead_z, band_lo, band_hi, 15.0,
        );
        if guilty.is_empty() {
            println!("    attribution: NO single ref blocks that cell — check the floor grid / step filter");
        } else {
            for (r, e, m) in &guilty {
                println!("    BLOCKED BY: {r:#010x} {e} ({m})");
            }
        }
    } else {
        println!(
            "  REACHED {dist:.1} m from target after {steps} steps (feet ({:.2},{:.2}) {:.2} m)",
            feet.x, feet.z, feet.y
        );
    }
}
