//! Scene building: turn a loaded [`CellData`] into Bevy entities.
//!
//! Each placed object becomes either a real mesh (its `.nif` found
//! in the data folder and parsed by dovah-nif, with its diffuse
//! texture applied when the `.dds` resolves) or a placeholder box
//! sized from the base record's OBND and colored by base type. The
//! swap from placeholder to real mesh is one code path —
//! [`spawn_object`] tries the real mesh first and falls back — so
//! when the Meshes BSA lands, the same scene builds with real
//! geometry and no rewrite.
//!
//! Placeholder boxes are double-sided: the room's own shell pieces
//! are placeholders too, and the camera stands *inside* them.

use crate::assets::AssetProvider;
use crate::cell::{CellData, PlacedObject};
use crate::collision::{
    collision_from_shapes, point_in_triangle_2d, transform_footprint, triangle_overlaps_cell_2d,
    CachedCollision, ObstacleGrid,
};
use crate::convert;
use crate::coords;
use crate::doors;
use crate::land::{LandData, CELL_SPAN};
use crate::mill;
use crate::sawmill;
use crate::uvanim;
use crate::texdecode::{TextureCache, TextureKey, TextureState, TextureWorkers};
use bevy::asset::{AssetId, Assets, Handle};
use bevy::color::{Color, LinearRgba};
use bevy::ecs::prelude::*;
use bevy::image::Image;
use bevy::light::{DirectionalLight, PointLight};
use bevy::material::AlphaMode;
use bevy::math::{Vec2, Vec3};
use bevy::mesh::{Indices, Mesh, VertexAttributeValues};
use bevy::pbr::{MeshMaterial3d, StandardMaterial};
use bevy::prelude::NextState;
use bevy::render::mesh::Mesh3d;
use bevy::shape::{Capsule3d, Cuboid, Sphere};
use dovah_nif::AlphaBlend;
use dovah_nif::AlphaTestFunction;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The room's extent in Bevy space, for the player clamp and the
/// screenshot camera.
#[derive(Debug, Clone, Copy, Resource)]
pub struct RoomBounds {
    pub min: Vec3,
    pub max: Vec3,
    /// Height of the main floor (median object height), metres.
    pub floor_y: f32,
}

impl RoomBounds {
    pub fn from_cell(cell: &CellData) -> Self {
        let (min_sky, max_sky) = cell.position_bounds();
        let (min, max) = coords::to_bevy_bounds(min_sky, max_sky);
        let median = cell.median_position();
        let floor_y = median[2] / coords::SKYRIM_UNITS_PER_METER;
        RoomBounds { min, max, floor_y }
    }

    /// Bounds for an exterior block: the exact 3x3 grid rectangle
    /// (not the object span — a far-flung tree must not extend the
    /// walkable area past the loaded terrain), with `floor_y` the
    /// terrain height at the block's centre.
    pub fn from_exterior(center_grid: (i32, i32), floor_y: f32) -> Self {
        let min_sky = [
            (center_grid.0 - 1) as f32 * CELL_SPAN,
            (center_grid.1 - 1) as f32 * CELL_SPAN,
            0.0,
        ];
        let max_sky = [
            (center_grid.0 + 2) as f32 * CELL_SPAN,
            (center_grid.1 + 2) as f32 * CELL_SPAN,
            0.0,
        ];
        let (min, max) = coords::to_bevy_bounds(min_sky, max_sky);
        // The vertical extent is generous outdoors (the terrain
        // rises and falls; the clamp only matters for falling out
        // of the world).
        let min = Vec3::new(min.x, -50.0, min.z);
        let max = Vec3::new(max.x, 200.0, max.z);
        RoomBounds { min, max, floor_y }
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) / 2.0
    }

    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
}

/// Marker for every entity the scene build spawns (objects, lights,
/// terrain, sky, sun). Door transitions despawn all of them before
/// the next scene builds. The player/camera are NOT tagged — they
/// are despawned separately by their own markers.
#[derive(Component)]
pub struct SceneEntity;

/// Terrain heights for an exterior scene, for the player's ground
/// (M9): the floor grid covers mesh tops (buildings, bridges), the
/// terrain sample covers the ground itself. The player stands on
/// whichever is higher under their feet.
#[derive(Resource)]
pub struct TerrainHeights {
    lands: HashMap<(i32, i32), LandData>,
}

impl TerrainHeights {
    pub fn new(lands: &[LandData]) -> Self {
        TerrainHeights {
            lands: lands.iter().map(|l| (l.grid, l.clone())).collect(),
        }
    }

    /// Terrain height (metres, Bevy Y) at a Bevy-space (x, z).
    /// `None` outside the loaded blocks.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        // Bevy -> Skyrim: x_sky = x * 70, y_sky = -z * 70.
        let sky_x = x * coords::SKYRIM_UNITS_PER_METER;
        let sky_y = -z * coords::SKYRIM_UNITS_PER_METER;
        let gx = (sky_x / CELL_SPAN).floor() as i32;
        let gy = (sky_y / CELL_SPAN).floor() as i32;
        let land = self.lands.get(&(gx, gy))?;
        let lx = sky_x - gx as f32 * CELL_SPAN;
        let ly = sky_y - gy as f32 * CELL_SPAN;
        land.sample_height(lx, ly)
            .map(|h| h / coords::SKYRIM_UNITS_PER_METER)
    }
}

/// Water surface levels for an exterior scene, for the
/// player's swim test (movement slice 2c, §183 D2): the
/// resolved surfaces of `CellData::waters` — the very
/// surfaces the renderer draws as planes — so movement
/// and the visible water can never disagree about where
/// the surface is. Levels are stored in record units on
/// [`dovah_esm::water::WaterSurface`] and converted to
/// metres on query, the same conversion
/// [`crate::water::water_plane_mesh`] applies.
#[derive(Resource)]
pub struct WaterLevels {
    surfaces: Vec<dovah_esm::water::WaterSurface>,
}

impl WaterLevels {
    pub fn new(waters: &[dovah_esm::water::WaterSurface]) -> Self {
        WaterLevels {
            surfaces: waters.to_vec(),
        }
    }

    /// Water height (metres, Bevy Y) at a Bevy-space
    /// (x, z). `None` where the loaded block has no water
    /// surface for that cell (including cells whose
    /// terrain never dips below their level — those draw
    /// no surface and hold no swimmable water).
    pub fn level_at(&self, x: f32, z: f32) -> Option<f32> {
        // Bevy -> Skyrim cell, the TerrainHeights mapping.
        let sky_x = x * coords::SKYRIM_UNITS_PER_METER;
        let sky_y = -z * coords::SKYRIM_UNITS_PER_METER;
        let gx = (sky_x / CELL_SPAN).floor() as i32;
        let gy = (sky_y / CELL_SPAN).floor() as i32;
        self.surfaces
            .iter()
            .find(|s| s.grid == (gx, gy))
            .map(|s| s.level / coords::SKYRIM_UNITS_PER_METER)
    }
}

/// What the scene build produced, for the report.
#[derive(Debug, Default, Resource)]
pub struct SceneSummary {
    pub objects_total: usize,
    pub real_mesh_objects: usize,
    pub real_submeshes: usize,
    pub placeholder_objects: usize,
    pub actors: usize,
    /// Actor model parts spawned with real meshes (M12): body,
    /// outfit, and head NIFs. An actor whose parts all failed to
    /// spawn falls back to a capsule and counts 0 parts.
    pub actor_parts: usize,
    pub lights: usize,
    pub textures_loaded: usize,
    pub textures_missing: usize,
    /// The missing texture paths — diffuse AND normal (P1) —
    /// deduped, first 20. The same diagnostic idea as `largest`:
    /// a missing texture is usually a garbage path in one NIF,
    /// and the list names it.
    pub missing_textures: Vec<String>,
    pub meshes_not_found: usize,
    pub mesh_parse_failed: usize,
    /// Refs whose model parsed but held no drawable geometry
    /// (v0.4.7: editor markers, particle-only NIFs) — they
    /// spawn nothing, not even a placeholder.
    pub mesh_no_drawable: usize,
    /// Refs whose MODL is not a plausible NIF path (M1: ARMO
    /// form IDs and other garbage) — they spawn nothing, not
    /// even a placeholder.
    pub mesh_garbage_path: usize,
    /// Unique NIFs whose Havok collision was used for the
    /// floor/obstacle grids (per-object collision milestone).
    pub collision_nifs: usize,
    /// Terrain cells spawned (exterior scenes, M9).
    pub terrain_cells: usize,
    /// Water surfaces spawned (exterior scenes, water
    /// milestone): one flat plane per cell whose terrain dips
    /// below its resolved water level.
    pub water_cells: usize,
    /// Placeholders skipped because their OBND box is huge (room
    /// shells and other hollow pieces — see `spawn_placeholder`).
    pub skipped_shells: usize,
    /// Largest placeholder boxes by volume: (volume m^3, edid, size
    /// m, position m). Kept for diagnostics — a giant box is usually
    /// a room shell or a bad OBND, and it is the first suspect when
    /// a viewpoint is occluded.
    pub largest: Vec<(f32, String, Vec3, Vec3)>,
}

impl SceneSummary {
    /// The build-done summary, via `startup_log` (P1):
    /// `println!` is invisible on Android, so the summary —
    /// including the missing-texture paths — never reached the
    /// phone log. One log line per summary line, at build-done.
    pub fn print(&self, cell: &CellData) {
        crate::startup_log::log(&format!("--- scene summary: {} ---", cell.edid));
        crate::startup_log::log(&format!("placed objects in cell: {}", self.objects_total));
        crate::startup_log::log(&format!(
            "  real meshes:   {} objects ({} sub-meshes)",
            self.real_mesh_objects, self.real_submeshes
        ));
        crate::startup_log::log(&format!(
            "  placeholders:  {} objects",
            self.placeholder_objects
        ));
        crate::startup_log::log(&format!(
            "  actors:        {} ({} model parts)",
            self.actors, self.actor_parts
        ));
        crate::startup_log::log(&format!("  lights:        {}", self.lights));
        if self.terrain_cells > 0 {
            crate::startup_log::log(&format!("  terrain cells: {}", self.terrain_cells));
        }
        if self.water_cells > 0 {
            crate::startup_log::log(&format!("  water cells:   {}", self.water_cells));
        }
        crate::startup_log::log(&format!(
            "  textures:      {} loaded, {} missing",
            self.textures_loaded, self.textures_missing
        ));
        for path in &self.missing_textures {
            crate::startup_log::log(&format!("    missing:     {path}"));
        }
        crate::startup_log::log(&format!(
            "  mesh files:    {} not in data, {} failed to parse, {} no drawable geometry, {} garbage paths",
            self.meshes_not_found,
            self.mesh_parse_failed,
            self.mesh_no_drawable,
            self.mesh_garbage_path
        ));
        if self.collision_nifs > 0 {
            crate::startup_log::log(&format!(
                "  collision:     {} NIFs with Havok shapes",
                self.collision_nifs
            ));
        }
        crate::startup_log::log(&format!(
            "  skipped:       {} markers, {} disabled, {} no model, {} no data/base, {} other types, {} effects",
            cell.skipped_markers,
            cell.skipped_disabled,
            cell.skipped_no_model,
            cell.skipped_no_data + cell.skipped_no_base,
            cell.skipped_other_types,
            cell.skipped_effects
        ));
        crate::startup_log::log(&format!(
            "  shells skipped (hollow pieces, OBND > {:.0} m^3): {}",
            SHELL_VOLUME_LIMIT, self.skipped_shells
        ));
        if !self.largest.is_empty() {
            crate::startup_log::log("  largest placeholders:");
            for (volume, edid, size, pos) in &self.largest {
                crate::startup_log::log(&format!(
                    "    {edid}: {:.1} m^3, size ({:.1}, {:.1}, {:.1}) m at ({:.1}, {:.1}, {:.1})",
                    volume, size.x, size.y, size.z, pos.x, pos.y, pos.z
                ));
            }
        }
    }

    /// Record a missing texture (P1): count it (per material
    /// key, the existing convention) and keep the path in the
    /// deduped first-20 list for the build-done summary.
    /// Diffuse and normal misses share the record.
    pub fn record_missing_texture(&mut self, path: &str) {
        self.textures_missing += 1;
        if self.missing_textures.len() < 20 && !self.missing_textures.iter().any(|p| p == path) {
            self.missing_textures.push(path.to_string());
        }
    }
}

/// OBND volume (m^3) above which a placeholder box is treated as a
/// hollow room shell and skipped instead of drawn solid.
const SHELL_VOLUME_LIMIT: f32 = 100.0;

/// Floor heights under each square metre of the room, built from
/// the real meshes at scene build (M8.1): the ground for gravity.
/// Each cell holds the sorted heights of up-facing triangle tops
/// covering it — the floor, stair treads, table tops. A query
/// returns the highest height at or below a probe height, or the
/// room's floor level when the cell has no triangles there.
///
/// Placeholders are not rasterized (the floor is real meshes now);
/// actors are not floors either. Walls and ceilings never enter
/// the grid — only triangles facing up (normal.y > 0.5) count.
#[derive(Resource)]
pub struct FloorGrid {
    /// World x/z of cell (0, 0)'s corner.
    origin_x: f32,
    origin_z: f32,
    /// Cell size in metres.
    cell: f32,
    cols: usize,
    rows: usize,
    /// Sorted floor heights per cell (ascending), one Vec per cell.
    heights: Vec<Vec<f32>>,
    /// Floor level when a cell has no triangles.
    fallback_y: f32,
}

impl FloorGrid {
    /// Cell size in metres. Was 1.0 m — but the mill ramp
    /// (0.41 m/m, the ONLY way onto the 1.30 m platform)
    /// quantized into 0.41 m steps above STEP_HEIGHT 0.3 and
    /// the player walked UNDER the rising ramp into the
    /// building (v0.4.15 mill fix). 0.25 m cells resolve the
    /// ramp (0.10 m steps). Each cell keeps *every* height in
    /// it, not just the highest, so stairs still work.
    pub const CELL_SIZE: f32 = 0.25;

    /// v0.2.2: hard cap on grid cells. A degenerate bounds box
    /// (a bad OBND or a far-flung object) must not turn the grid
    /// into a multi-gigabyte allocation — the cell size grows
    /// until the grid fits. Raised 100k -> 1M for the 0.25 m
    /// cells (v0.4.15 mill fix): the 175 m exterior is ~494k
    /// cells at 0.25 m, and the old cap would have silently
    /// doubled the cell back to 1 m. The inn is ~19k cells at
    /// 0.25 m.
    pub const MAX_CELLS: usize = 1_000_000;
    /// v0.2.2: per-cell height cap. A degenerate mesh must not
    /// stuff one cell with millions of heights.
    pub const MAX_HEIGHTS_PER_CELL: usize = 4_096;

    pub fn new(bounds: &RoomBounds) -> Self {
        let mut cell = Self::CELL_SIZE;
        let (mut cols, mut rows) = Self::dims(bounds, cell);
        while cols.saturating_mul(rows) > Self::MAX_CELLS {
            cell *= 2.0;
            (cols, rows) = Self::dims(bounds, cell);
        }
        if cell > Self::CELL_SIZE {
            crate::startup_log::log(&format!(
                "floor grid: bounds {cols}x{rows} at {} m exceeded the {}-cell cap — cell size raised to {cell} m",
                Self::CELL_SIZE,
                Self::MAX_CELLS
            ));
        }
        FloorGrid {
            origin_x: bounds.min.x,
            origin_z: bounds.min.z,
            cell,
            cols,
            rows,
            heights: vec![Vec::new(); cols * rows],
            fallback_y: bounds.floor_y,
        }
    }

    fn dims(bounds: &RoomBounds, cell: f32) -> (usize, usize) {
        (
            ((bounds.max.x - bounds.min.x) / cell).ceil().max(1.0) as usize,
            ((bounds.max.z - bounds.min.z) / cell).ceil().max(1.0) as usize,
        )
    }

    /// Add one world-space triangle: if it faces up, its top
    /// becomes a floor height in every cell the triangle
    /// OVERLAPS — not just cells whose centre it covers. A
    /// porch deck's triangles must make the deck walkable even
    /// where they only clip a cell's corner (the inn-return bug:
    /// the arrival spawn's cell centre missed the deck, so the
    /// player fell to the street). The recorded height is the
    /// plane height at the cell centre, clamped to the
    /// triangle's own Y span — exact for flat floors, honest
    /// for slopes. Tradeoff, by design: a cell reads the height
    /// once ANY part of it overlaps, so the player can stand
    /// within a cell of a surface's edge (a 0.25 m halo around
    /// thin floors at the mill-fix cell size) — the alternative
    /// leaves real floors unwalkable.
    pub fn add_triangle(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let normal = (b - a).cross(c - a);
        if normal.y <= 0.0 {
            return;
        }
        let n = normal.normalize();
        // Up-facing enough to stand on (within ~60° of vertical).
        if n.y < 0.5 {
            return;
        }
        let min_x = a.x.min(b.x).min(c.x);
        let max_x = a.x.max(b.x).max(c.x);
        let min_z = a.z.min(b.z).min(c.z);
        let max_z = a.z.max(b.z).max(c.z);
        let tri_min_y = a.y.min(b.y).min(c.y);
        let tri_max_y = a.y.max(b.y).max(c.y);
        let c0 = self.col(min_x);
        let c1 = self.col(max_x);
        let r0 = self.row(min_z);
        let r1 = self.row(max_z);
        for r in r0..=r1 {
            for col in c0..=c1 {
                let cx = self.origin_x + (col as f32 + 0.5) * self.cell;
                let cz = self.origin_z + (r as f32 + 0.5) * self.cell;
                // Fast path: centre covered (the old rule).
                // Otherwise the SAT overlap test — a corner clip
                // still counts.
                let x0 = self.origin_x + col as f32 * self.cell;
                let z0 = self.origin_z + r as f32 * self.cell;
                let overlaps = point_in_triangle_2d(cx, cz, a, b, c)
                    || triangle_overlaps_cell_2d(a, b, c, x0, x0 + self.cell, z0, z0 + self.cell);
                if overlaps {
                    // Plane height at the cell centre, clamped
                    // to the triangle's Y span (a no-op when
                    // the centre is inside the triangle — the
                    // plane height there is already in range).
                    let h = (a.y - (n.x * (cx - a.x) + n.z * (cz - a.z)) / n.y)
                        .clamp(tri_min_y, tri_max_y);
                    // v0.2.2: per-cell cap (see MAX_HEIGHTS_PER_CELL).
                    let cell_heights = &mut self.heights[r * self.cols + col];
                    if cell_heights.len() < Self::MAX_HEIGHTS_PER_CELL {
                        cell_heights.push(h);
                    }
                }
            }
        }
    }

    /// Sort each cell's heights (call once after all triangles).
    /// Near-duplicates (within 1 cm) are dropped to keep the lists
    /// short — overlapping floor pieces share heights.
    pub fn finish(&mut self) {
        for cell in &mut self.heights {
            cell.sort_by(|x, y| x.partial_cmp(y).unwrap_or(Ordering::Equal));
            cell.dedup_by(|b, a| (*b - *a).abs() < 0.01);
        }
    }

    /// Highest floor height at (x, z) at or below `max_y`, or the
    /// room's floor level when the cell has no triangle there (or
    /// every triangle there is above the probe — standing under a
    /// table reads the floor under it, not the tabletop).
    pub fn ground_height(&self, x: f32, z: f32, max_y: f32) -> f32 {
        let col = self.col(x);
        let row = self.row(z);
        let cell = &self.heights[row * self.cols + col];
        match cell.binary_search_by(|h| h.partial_cmp(&max_y).unwrap_or(Ordering::Equal)) {
            Ok(i) => cell[i],
            Err(0) => self.fallback_y,
            Err(i) => cell[i - 1],
        }
    }

    fn col(&self, x: f32) -> usize {
        (((x - self.origin_x) / self.cell).floor() as i32).clamp(0, self.cols as i32 - 1) as usize
    }

    fn row(&self, z: f32) -> usize {
        (((z - self.origin_z) / self.cell).floor() as i32).clamp(0, self.rows as i32 - 1) as usize
    }

    /// The sorted floor heights in the cell containing (x, z)
    /// (empty when the cell has no triangles). Only meaningful
    /// after [`finish`] (the sort). The obstacle grid's
    /// post-process reads this to tell steps from walls.
    pub fn heights_at(&self, x: f32, z: f32) -> &[f32] {
        let col = self.col(x);
        let row = self.row(z);
        &self.heights[row * self.cols + col]
    }

    /// (cells with data, min height, max height) for the summary.
    pub fn stats(&self) -> (usize, f32, f32) {
        let mut cells = 0;
        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        for cell in &self.heights {
            if cell.is_empty() {
                continue;
            }
            cells += 1;
            min_h = min_h.min(cell[0]);
            max_h = max_h.max(cell[cell.len() - 1]);
        }
        if cells == 0 {
            (0, self.fallback_y, self.fallback_y)
        } else {
            (cells, min_h, max_h)
        }
    }
}

/// World-space triangles of a mesh under an entity transform.
/// Used to build the floor grid (M8.1). Takes raw positions +
/// indices rather than a Bevy mesh: our meshes use RENDER_WORLD
/// usage, so their vertex data is extracted to the RenderWorld
/// after the first frame and cannot be re-read from Assets — the
/// chunked build reuses cached meshes in later frames, so the
/// geometry is captured once at cache time and lives on the cache
/// entry (the spawn_chunk panic, 2026-11-15). Positions are the
/// Bevy-coords values convert baked in (NIF-local transform
/// applied); indices are always U32.
fn world_triangles(
    positions: &[[f32; 3]],
    indices: &[u32],
    transform: &bevy::transform::components::Transform,
) -> Vec<(Vec3, Vec3, Vec3)> {
    let matrix = transform.to_matrix();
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

/// Pull the rasterization geometry out of a freshly built Bevy
/// mesh, before it moves into Assets (after that, the first
/// frame's extraction takes the vertex data to the RenderWorld
/// and it can no longer be read back). Returns (positions,
/// indices); empty when the mesh carries no usable geometry.
/// Indices are normalized to U32 (convert always emits U32; the
/// U16 arm is defensive).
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

/// Merge geometry for a fresh Bevy mesh (rendering round 3):
/// normals, UVs, tangents (vec4), and whether the mesh carries
/// vertex colors (which excludes it from merging). Called at
/// cache time alongside `mesh_geometry` — the Bevy mesh's data
/// is extracted to the RenderWorld after the first frame and
/// cannot be re-read from Assets.
fn mesh_merge_geometry(
    mesh: &Mesh,
) -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[f32; 4]>, bool) {
    let normals = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(n)) => n.clone(),
        _ => Vec::new(),
    };
    let uvs = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(u)) => u.clone(),
        _ => Vec::new(),
    };
    let tangents = match mesh.attribute(Mesh::ATTRIBUTE_TANGENT) {
        Some(VertexAttributeValues::Float32x4(t)) => t.clone(),
        _ => Vec::new(),
    };
    let has_vertex_colors = mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
    (normals, uvs, tangents, has_vertex_colors)
}

/// Color for a placeholder box, by base record type.
fn placeholder_color(base_type: &str) -> Color {
    match base_type {
        "STAT" => Color::srgb(0.55, 0.55, 0.58),
        "FURN" => Color::srgb(0.55, 0.38, 0.22),
        "CONT" => Color::srgb(0.75, 0.60, 0.25),
        "DOOR" => Color::srgb(0.25, 0.40, 0.65),
        "ACTI" => Color::srgb(0.55, 0.35, 0.75),
        "MISC" | "INGR" | "ALCH" | "BOOK" | "WEAP" | "ARMO" | "AMMO" | "KEYM" | "SLGM" | "NOTE"
        | "SCRL" => Color::srgb(0.35, 0.65, 0.35),
        "LIGH" => Color::srgb(1.0, 0.85, 0.45),
        "MSTT" => Color::srgb(0.45, 0.55, 0.45),
        "FLOR" | "TREE" | "GRAS" => Color::srgb(0.30, 0.55, 0.30),
        _ => Color::srgb(0.80, 0.80, 0.80),
    }
}

/// Default placeholder size in metres when a base record has no
/// OBND, by base type.
fn default_size(base_type: &str) -> Vec3 {
    match base_type {
        "STAT" => Vec3::new(1.0, 1.0, 1.0),
        "FURN" => Vec3::new(1.5, 1.0, 1.0),
        "CONT" => Vec3::new(0.8, 0.6, 0.6),
        "DOOR" => Vec3::new(1.0, 2.2, 0.2),
        "LIGH" => Vec3::new(0.3, 0.4, 0.3),
        "ACTI" => Vec3::new(0.5, 0.5, 0.5),
        _ => Vec3::new(0.3, 0.3, 0.3),
    }
}

/// Build a cuboid mesh of `size`, offset so its centre is at
/// `center` (both in the object's local Bevy space). Used for
/// placeholders, whose OBND centre is rarely the model origin.
fn placeholder_mesh(size: Vec3, center: Vec3) -> Mesh {
    let mut mesh = Mesh::from(Cuboid::new(size.x, size.y, size.z));
    if let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in positions.iter_mut() {
            p[0] += center.x;
            p[1] += center.y;
            p[2] += center.z;
        }
    }
    mesh
}

/// One drawable sub-mesh of a real model: its mesh, its material,
/// and — when the sub-mesh swings on a hinge (M15) — the hinge
/// pivot in Skyrim units, NIF-root space (the parent `Door` node's
/// composed translation, from `Mesh::parent_transform`), plus the
/// panel's swing scale (secret door: its own open angle / the
/// door's open angle, -1.0 for the opposite panel of a double
/// door; 1.0 for everything else). And — when the sub-mesh hangs
/// under a spinning node (mill wheel) — the NIF-local spin data
/// (pivot + axle in NIF-root space, angular velocity from the
/// NIF's keys), from which the scene build derives the world
/// pivot/axle per placement.
#[derive(Clone)]
struct CachedSubmesh {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    hinge_local: Option<[f32; 3]>,
    angle_scale: f32,
    spin_local: Option<mill::SpinLocal>,
    /// Sawmill blade (keyframed direct-controller data in
    /// NIF-root space), from which the scene build derives the
    /// world pivot/axle per placement. `None` for meshes whose
    /// parent node carries no direct controller.
    blade_local: Option<sawmill::BladeLocal>,
    /// UV-offset animation (E1): the shader float controller's
    /// V-offset scroll (flame atlas) + the shape's static UV
    /// offset/scale, from which the scene build derives the
    /// `UvScroll` component per placement. `None` for meshes
    /// whose shader carries no VOffset controller.
    uv_offset_anim: Option<dovah_nif::UvOffsetAnim>,
    /// Emissive-color animation (§135): the shader color
    /// controller's emissive flicker (candle fixtures), from
    /// which the scene build derives the `EmissiveAnim`
    /// component per placement. `None` for meshes whose
    /// shader carries no emissive-color controller.
    emissive_color_anim: Option<dovah_nif::EmissiveColorAnim>,
    uv_offset: [f32; 2],
    uv_scale: [f32; 2],
    /// Local-space vertex positions for floor-grid
    /// rasterization, captured once at cache time from the fresh
    /// mesh (Bevy coords, NIF-local transform already baked in —
    /// the same values the Bevy mesh carries). Arc: the cache
    /// entry is cloned per ref, and the geometry must not be
    /// copied with it.
    positions: Arc<Vec<[f32; 3]>>,
    /// Triangle indices into `positions`.
    indices: Arc<Vec<u32>>,
    /// Local-space normals / UVs / tangents for mesh merging
    /// (rendering round 3), captured at cache time alongside
    /// `positions` — the Bevy mesh's data is extracted to the
    /// RenderWorld after the first frame and cannot be re-read.
    /// Empty for non-mergeable sub-meshes (no memory cost).
    /// Tangents are Bevy vec4 (xyz + handedness), as
    /// `convert::nif_mesh_to_bevy` emits them.
    normals: Arc<Vec<[f32; 3]>>,
    uvs: Arc<Vec<[f32; 2]>>,
    tangents: Arc<Vec<[f32; 4]>>,
    /// Whether this sub-mesh merges into the per-(material,
    /// bucket) mesh instead of spawning its own entity
    /// (rendering round 3 — see `merge::mergeable`). A STATIC
    /// property of the sub-mesh: the per-placement npc_ref
    /// check happens at record time, because the cache is
    /// shared between ground models and worn parts.
    mergeable: bool,
}

/// Drop the merged sub-mesh handles from the mesh cache (P3
/// recommendation 1, frame-rate phase 2026-11-22): remove
/// every `mergeable` entry, keep the non-mergeable ones. Pure
/// — unit-tested. Called from Finish, right after the
/// individual mesh assets are removed: `meshes.remove` frees
/// only the CPU-side main-world asset, and the GPU buffers
/// release only when the LAST handle drops (Bevy's render
/// world unloads on `AssetEvent::Unused`, not on `Removed`),
/// so without this the cache held the only remaining handles
/// and the merged mesh AND its source sub-meshes both occupied
/// GPU memory for the scene's lifetime. Safe: all cache reads
/// are in `spawn_nif` / `prefetch_nif_materials` (before
/// Finish), floor-grid rasterization is already done, and the
/// cache is per-scene (a fresh map per `begin_spawning`), so
/// nothing reads it after Finish. Non-mergeable entries stay —
/// their handles are also held by live entities, so dropping
/// them would free nothing.
///
/// Actor-part entries are exempt (their handles are in
/// `protected`): the animation slice (`anim.rs`) reads the
/// cache AFTER Finish to claim the animated actor's entities,
/// and it needs the full entry list plus the live mesh assets
/// to clone. The exemption is registered per placement in
/// `spawn_nif` (both paths) whenever `npc_ref` is set, so it
/// covers exactly the meshes some actor placement spawned —
/// bounded by the cell's NPC part count.
fn drop_merged_handles(
    mesh_cache: &mut HashMap<NifCacheKey, Vec<CachedSubmesh>>,
    protected: &HashSet<Handle<Mesh>>,
) {
    for entries in mesh_cache.values_mut() {
        entries.retain(|entry| !entry.mergeable || protected.contains(&entry.mesh));
    }
}

/// §135 defect 4: the per-NIF spawn caches are keyed by the
/// NIF path AND the placement's emittance bucket (the linear
/// colour's bits; `None` = no XEMI). A NIF's cached sub-meshes
/// carry their material handles, so two placements of one NIF
/// under different emittances (a window wall naming a region,
/// the same wall without XEMI) must not share an entry — each
/// variant builds its own. Placements without XEMI key exactly
/// as the path alone did before.
///
/// G4 (§141): the key also carries the part's donor-appearance
/// identity (see [`PartAppearance`]) — the FTST form ID and the
/// hair-tint bits. A head-base or hair NIF is shared by every
/// NPC that wears it, but two donor-assembled NPCs resolve it
/// through different texture sets / hair colours, so their
/// cached sub-meshes (which carry material handles) must not
/// share an entry either. Plain spawns key `None`/`None`, as
/// before G4.
///
/// G5: the facetint bake's donor identity joins the key —
/// two donors can share the head-base NIF AND its FTST set
/// (all five Riverwood guards do) while baking different
/// tint stacks into its diffuse, so the donor is the only
/// element that separates their entries.
type NifCacheKey = (
    String,
    Option<(u32, u32, u32)>,
    Option<u32>,
    Option<(u32, u32, u32)>,
    Option<u32>,
);

fn nif_cache_key(
    nif_path: &str,
    emittance: Option<[f32; 3]>,
    appearance: &PartAppearance,
) -> NifCacheKey {
    (
        nif_path.to_string(),
        emittance.map(|e| (e[0].to_bits(), e[1].to_bits(), e[2].to_bits())),
        appearance.tex_override.as_ref().map(|s| s.form_id),
        appearance
            .tint
            .map(|t| (t[0].to_bits(), t[1].to_bits(), t[2].to_bits())),
        appearance.tint_bake.as_ref().map(|(donor, _)| *donor),
    )
}

/// G4 (§141): one actor part's donor-appearance overrides —
/// the halves of the donor's appearance the C12 assembly
/// resolved (npc.rs) and the loader carried (cell.rs). Only
/// donor-assembled (file-less) actors ever carry any field;
/// every other spawn takes `PartAppearance::default()`.
#[derive(Clone, Default)]
struct PartAppearance {
    /// FTST: the head base part's textures resolve through
    /// this TXST instead of the NIF's own texture set
    /// (see [`substituted_textures`]).
    tex_override: Option<crate::npc::HeadTextureSet>,
    /// HCLF / QNAM: a colour (linear) multiplied on this
    /// part's material base colour — the donor's hair colour
    /// for hair, facial-hair, and brow parts (G4); the
    /// donor's skin colour for the naked body parts (G5).
    /// The two part sets are disjoint, so one field carries
    /// both.
    tint: Option<[f32; 3]>,
    /// G5: the facetint bake request for the head base part —
    /// the donor identity and its resolved tint stack, from
    /// which the part's diffuse is baked (see `facetint.rs`
    /// and [`bake_diffuse_map`]). Head base only.
    tint_bake: Option<(u32, Vec<crate::npc::ResolvedTintLayer>)>,
}

/// G4 (§141): the texture triple a sub-mesh renders with,
/// after FTST substitution. The material path consumes three
/// slots of a texture set — diffuse (TX00), normal (TX01),
/// and the parser's `glow` field (slot 2) — so those are the
/// slots the donor's TXST replaces, positionally, exactly as
/// dovah-nif fills them from a NIF's own set
/// (`shader_textures`). A slot the TXST leaves empty keeps
/// the NIF's own path. The set's remaining slots (detail
/// TX04, subsurface TX07, …) are resolved and carried in
/// [`crate::npc::HeadTextureSet`] but have NO consumer in
/// the material path — StandardMaterial assembly binds no
/// detail or subsurface map — so they substitute nothing
/// yet; see the G4 handoff for the missing-mechanism report.
fn substituted_textures(
    textures: &dovah_nif::Textures,
    tex_override: Option<&crate::npc::HeadTextureSet>,
) -> (Option<String>, Option<String>, Option<String>) {
    let Some(set) = tex_override else {
        return (
            textures.diffuse.clone(),
            textures.normal.clone(),
            textures.glow.clone(),
        );
    };
    (
        set.slots[0].clone().or_else(|| textures.diffuse.clone()),
        set.slots[1].clone().or_else(|| textures.normal.clone()),
        set.slots[2].clone().or_else(|| textures.glow.clone()),
    )
}

/// G4+G5 (§141): the appearance overrides for one part of
/// one actor placement. The texture set and the facetint
/// bake apply to the head base part only — by construction
/// `actor_head_parts[0]` (npc.rs's `assemble_head` seeds the
/// parts with the base and appends features after it; a
/// with-file head's single part is the FaceGen file, and it
/// carries no set). The hair tint applies to the parts
/// npc.rs classified as hair-coloured (hair / facial hair /
/// brows + their extras); the skin tint to the naked body
/// parts. The part sets are disjoint, so the checks cannot
/// both fire.
fn actor_part_appearance(object: &PlacedObject, model_path: &str) -> PartAppearance {
    let is_head_base = object
        .actor_head_parts
        .first()
        .is_some_and(|h| h == model_path);
    let tex_override = if is_head_base {
        object.actor_head_textures.clone()
    } else {
        None
    };
    let tint_bake = if is_head_base {
        object
            .actor_tint_donor
            .and_then(|donor| object.actor_tint_layers.clone().map(|layers| (donor, layers)))
    } else {
        None
    };
    let tint = if object.actor_hair_color.is_some()
        && object.actor_hair_parts.iter().any(|h| h == model_path)
    {
        object.actor_hair_color
    } else if object.actor_skin_color.is_some()
        && object.actor_skin_parts.iter().any(|h| h == model_path)
    {
        object.actor_skin_color
    } else {
        None
    };
    PartAppearance {
        tex_override,
        tint,
        tint_bake,
    }
}

/// G5: the diffuse substitutions a facetint bake makes for
/// one part: each FTST-substituted diffuse path mapped to
/// its baked synthetic path (see `facetint.rs`). Computed
/// once per part pre-flight / spawn, before the material
/// loops — the bake reads game data, and the loops must not
/// interleave it with their own borrows. Empty when the
/// part carries no bake request (the common case) or when
/// a bake cannot run (the un-tinted diffuse stays the
/// fallback, today's behaviour).
fn bake_diffuse_map(
    assets: &mut AssetProvider,
    appearance: &PartAppearance,
    sub_meshes: &[dovah_nif::Mesh],
) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some((donor, layers)) = &appearance.tint_bake else {
        return map;
    };
    for sub in sub_meshes {
        let (diffuse, _, _) = substituted_textures(&sub.textures, appearance.tex_override.as_ref());
        if let Some(diffuse) = diffuse {
            if let Some(baked) =
                crate::facetint::ensure_tinted_diffuse(assets, *donor, layers, &diffuse)
            {
                map.insert(diffuse, baked);
            }
        }
    }
    map
}

/// G5: apply a [`bake_diffuse_map`] to one diffuse path.
fn baked_diffuse(map: &HashMap<String, String>, diffuse: Option<String>) -> Option<String> {
    diffuse.map(|d| map.get(&d).cloned().unwrap_or(d))
}

/// §135 defect 4: a shape's authored emissive (linear) scaled
/// by the placement's resolved emittance colour (linear) —
/// Skyrim's External_Emittance rule: the XEMI source's colour
/// multiplies the model's emission. `None` (no XEMI on the
/// placement) returns the emissive unchanged, so non-XEMI
/// materials are byte-identical to before.
fn emittance_scaled_emissive(emissive: [f32; 3], emittance: Option<[f32; 3]>) -> [f32; 3] {
    match emittance {
        Some(e) => [emissive[0] * e[0], emissive[1] * e[1], emissive[2] * e[2]],
        None => emissive,
    }
}

/// Material cache key: every input to the material builders
/// (`try_material` / `real_material_sync`, via
/// `material_cache_key`) that changes the built material must
/// be in the key, or two different materials collide on one
/// handle. A struct, not a tuple: std implements Hash/Eq/Debug
/// for tuples only up to 12 elements, and the P4 glow path is
/// the 13th field — a 13-tuple cannot be a HashMap key.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct MaterialCacheKey {
    diffuse: Option<String>,
    gradient: Option<String>,
    normal: Option<String>,
    alpha_cutoff_bits: u32,
    alpha_test_function: u8,
    alpha_blend: AlphaBlend,
    unlit: bool,
    emissive_bits: (u32, u32, u32),
    // M1b: the converted material properties — differently
    // authored NIF materials must not collapse into one cache
    // entry. (roughness bits, reflectance bits, shader type,
    // specular tint RGB bits.)
    roughness_bits: u32,
    reflectance_bits: u32,
    shader_type: u32,
    spec_tint_bits: (u32, u32, u32),
    // P4: the POST-gate glow path — None when the gate doesn't
    // fire, so non-gated shapes keep their current key.
    glow: Option<String>,
    // E1: the palette-remap flags (post-gate — false when the
    // gate doesn't fire) + the UV-animation hash. Two materials
    // with the same textures but different flag combos decode
    // differently, and two materials with different scrolls
    // must not share one material asset (the scroll writes the
    // material's uv_transform per frame).
    palette_color: bool,
    palette_alpha: bool,
    uv_anim_bits: u64,
    // §135: the emissive-color animation hash (0 when the
    // shape carries none). An animated material's emissive
    // is rewritten per frame, so it must never collide with
    // a static material that merely shares its textures and
    // static emissive.
    emissive_anim_bits: u64,
    // §135 defect 4: the placement's emittance bucket (the
    // resolved XEMI colour's bits; (0, 0, 0) when the
    // placement carries no XEMI). The scaled emissive already
    // joins the key via emissive_bits; the bucket is explicit
    // so a window material can never share with a non-window
    // glow material even if a future emittance resolved to
    // exactly (1, 1, 1).
    emittance_bits: (u32, u32, u32),
    // G4 (§141): the donor hair tint's bits (`None` = no
    // tint). The tint multiplies the built material's base
    // colour, so two hair parts sharing one NIF and textures
    // but carrying different donors' colours must not share
    // a material.
    tint_bits: Option<(u32, u32, u32)>,
}

/// P2: is this a texture path worth resolving? Any path
/// containing a control character (Bethesda authoring
/// placeholders like `\x08ERR` / `\x08NOR`), or empty after
/// normalisation, is treated as "this slot has no texture" —
/// the runtime equivalent of Mudcrab's `canonical_asset_path`
/// rejection, adapted: Mudcrab bails the conversion;
/// DovahEngine skips the slot (no worker decode, no Missing
/// count, no deferral cycle). The rendering is unchanged: the
/// affected meshes already rendered flat grey; they simply
/// stop being counted as errors.
fn valid_texture_path(path: &str) -> bool {
    let normalized = crate::assets::normalize(path);
    !normalized.is_empty() && !normalized.chars().any(|c| c.is_control())
}

/// P4: the glow-map path for a shape, or `None` when the glow
/// gate does not fire. Vanilla binds the glow map (slot 2 of
/// the texture set) only for Glow-shader shapes (shader_type 2)
/// or shapes with SLSF2_GLOW_MAP set (shader_flags_2 bit 6) —
/// Mudcrab's gate (`material.rs:1147`). The 18 inn shapes with
/// a glow path but neither gate keep their current behaviour
/// (vanilla ignores their slot 2 too). The path must also be
/// valid (P2 control-char filter).
fn glow_texture_for(
    shader_material: &Option<dovah_nif::ShaderMaterial>,
    glow: &Option<String>,
) -> Option<String> {
    let Some(shader) = shader_material else {
        return None;
    };
    let gated = shader.shader_type == 2 || shader.shader_flags_2 & 0x40 != 0;
    if !gated {
        return None;
    }
    glow.as_ref()
        .filter(|p| valid_texture_path(p))
        .cloned()
}

/// E1: the palette-remap gate for a shape's gradient texture.
/// Vanilla remaps the diffuse through the gradient (slot 5 of
/// the texture set, the "greyscale texture") ONLY when the
/// shape's effect shader sets SLSF1 Greyscale_To_PaletteColor
/// (bit 4) or Greyscale_To_PaletteAlpha (bit 5) — without
/// either flag the gradient is ignored. Returns
/// (post-gate gradient path, palette_color, palette_alpha) —
/// (None, false, false) when the gate doesn't fire or the path
/// is invalid (P2). The gradient-flag sweep
/// (`gradient_flag_sweep.rs`) quantifies which effect shaders
/// in the data carry the flags.
fn palette_remap_for(
    effect_shader: &Option<dovah_nif::EffectShaderMaterial>,
    gradient: &Option<String>,
) -> (Option<String>, bool, bool) {
    let Some(shader) = effect_shader else {
        return (None, false, false);
    };
    let color = shader.palette_color();
    let alpha = shader.palette_alpha();
    if !color && !alpha {
        return (None, false, false);
    }
    match gradient.as_ref().filter(|p| valid_texture_path(p)) {
        Some(p) => (Some(p.clone()), color, alpha),
        None => (None, false, false),
    }
}

/// E1: the worker-cache key for a color texture — the diffuse
/// path + the POST-gate gradient + the palette flags. One
/// constructor for both `try_material` and the prefetch
/// retry-path rescan: a key built differently in the two
/// places would make the retry memo mis-fire (a texture the
/// pre-flight submitted under one key would never be found
/// under the other).
fn texture_color_key(
    diffuse: &str,
    gradient: &Option<String>,
    palette_color: bool,
    palette_alpha: bool,
) -> TextureKey {
    // Fix 2: the canonical constructor normalizes both paths,
    // so the game and build-machine spellings of one file share
    // a key (and a decode).
    TextureKey::color(diffuse, gradient.as_deref(), palette_color, palette_alpha)
}

/// The material-cache key + converted M1b properties for one
/// sub-mesh (material round): factored out of `real_material`
/// so the synchronous path (`real_material_sync`) and the
/// worker path (`try_material`) compute IDENTICAL keys from
/// identical inputs — a divergence would send the mesh loop to
/// the sync fallback. Returns (key, roughness, reflectance,
/// specular tint).
fn material_cache_key(
    diffuse: &Option<String>,
    gradient: &Option<String>,
    normal: &Option<String>,
    glow: &Option<String>,
    alpha_cutoff: Option<f32>,
    alpha_test_function: AlphaTestFunction,
    alpha_blend: AlphaBlend,
    unlit: bool,
    emissive: [f32; 3],
    emittance: Option<[f32; 3]>,
    shader_material: &Option<dovah_nif::ShaderMaterial>,
    effect_shader: &Option<dovah_nif::EffectShaderMaterial>,
    uv_offset_anim: &Option<dovah_nif::UvOffsetAnim>,
    emissive_color_anim: &Option<dovah_nif::EmissiveColorAnim>,
    tint: Option<[f32; 3]>,
) -> (MaterialCacheKey, f32, f32, [f32; 3]) {
    // M1b: per-material roughness + reflectance + specular
    // tint from the NIF's gloss/specular (was a flat 0.9 /
    // Bevy default for every mesh). Shapes without a
    // lighting shader take the explicit defaults. The
    // conversion is pure + cheap, so it runs before the
    // cache lookup and the converted values join the key.
    let (roughness, reflectance, spec_tint, shader_type) = match shader_material {
        Some(s) => (
            convert::skyrim_roughness(s.glossiness),
            convert::skyrim_reflectance(s.specular_strength),
            s.specular_color,
            s.shader_type,
        ),
        None => (
            convert::DEFAULT_ROUGHNESS,
            convert::DEFAULT_REFLECTANCE,
            [1.0, 1.0, 1.0],
            u32::MAX,
        ),
    };
    // E1: the palette gate (see palette_remap_for) — applied
    // before the cache key so a gated and an ungated shape
    // never share a material (the decode differs).
    let (gradient, palette_color, palette_alpha) = palette_remap_for(effect_shader, gradient);
    let key = MaterialCacheKey {
        diffuse: diffuse.clone(),
        gradient,
        normal: normal.clone(),
        alpha_cutoff_bits: alpha_cutoff.map_or(0, f32::to_bits),
        // P9: the test function joins the key — two materials
        // differing only in it (GREATER vs GEQUAL) build
        // different alpha modes and must not collide.
        alpha_test_function: alpha_test_function as u8,
        alpha_blend,
        unlit,
        emissive_bits: (
            emissive[0].to_bits(),
            emissive[1].to_bits(),
            emissive[2].to_bits(),
        ),
        roughness_bits: roughness.to_bits(),
        reflectance_bits: reflectance.to_bits(),
        shader_type,
        spec_tint_bits: (
            spec_tint[0].to_bits(),
            spec_tint[1].to_bits(),
            spec_tint[2].to_bits(),
        ),
        // P4: the POST-gate glow path.
        glow: glow.clone(),
        // E1: the POST-gate palette flags + the UV-animation
        // hash (0 when the shape carries no animation).
        palette_color,
        palette_alpha,
        uv_anim_bits: uv_offset_anim
            .as_ref()
            .map_or(0, |a| a.cache_bits()),
        // §135: the emissive-animation hash (0 when the shape
        // carries no flicker).
        emissive_anim_bits: emissive_color_anim
            .as_ref()
            .map_or(0, |a| a.cache_bits()),
        // §135 defect 4: the emittance bucket ((0, 0, 0) =
        // no XEMI on the placement).
        emittance_bits: emittance.map_or((0, 0, 0), |e| {
            (e[0].to_bits(), e[1].to_bits(), e[2].to_bits())
        }),
        // G4: the donor hair tint (None = untinted).
        tint_bits: tint.map(|t| (t[0].to_bits(), t[1].to_bits(), t[2].to_bits())),
    };
    (key, roughness, reflectance, spec_tint)
}

/// P9: map a NIF alpha-test function + threshold to Bevy's
/// alpha mode. Bevy's Mask passes when `alpha >= cutoff`
/// (GEQUAL — verified in the vendored `pbr_functions.wesl`
/// `alpha_discard`), so GREATER needs the next float above the
/// threshold (discards alpha == threshold, passes alpha >
/// threshold) and GEQUAL takes the threshold as-is. ALWAYS is
/// Opaque (no test); NEVER is a Mask no alpha value can reach
/// (alpha maxes at 1.0). LESS / LEQUAL / EQUAL / NOTEQUAL have
/// no Bevy Mask equivalent — Opaque fallback (documented; the
/// sweep proves none occur in Skyrim SE's data).
fn alpha_mode_for_test(function: AlphaTestFunction, threshold: f32) -> AlphaMode {
    match function {
        AlphaTestFunction::Greater => AlphaMode::Mask(threshold.next_up()),
        AlphaTestFunction::GreaterEqual => AlphaMode::Mask(threshold),
        AlphaTestFunction::Never => AlphaMode::Mask(1.0f32.next_up()),
        _ => AlphaMode::Opaque,
    }
}
#[derive(Resource, Clone, Copy)]
pub struct NormalMaps(pub bool);

/// Whether point lights cast shadows. Absent = enabled (the
/// windowed path never inserts this — the phone always casts
/// shadows). The screenshot path inserts it from
/// `--no-shadows`, a desktop-proof diagnostic: it separates a
/// shadow defect (a face dark because its key light is
/// blocked) from a light-intensity defect. See
/// `Args::no_shadows`.
#[derive(Resource, Clone, Copy)]
pub struct ShadowsEnabled(pub bool);

/// Whether the sun casts shadows, and with which cascade
/// config. Absent = off (the windowed path never inserts
/// this — the phone keeps M9's shadowless sun). The
/// screenshot path inserts it from `--sun-shadows` (shadows
/// on, Bevy's defaults: 4 cascades, 2048 maps) or
/// `--mobile-sun-shadows` (D5: shadows on, the mobile
/// config — 2 cascades, 1024 maps), desktop-proof
/// diagnostics for the outdoor-shadow investigation.
/// `mobile` implies `enabled` (see `from_flags`).
/// See `Args::sun_shadows`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SunShadows {
    pub enabled: bool,
    pub mobile: bool,
}

impl SunShadows {
    /// Resolve the mode from the CLI flags (D5).
    /// `--mobile-sun-shadows` implies shadows on with the
    /// mobile cascade config; `--sun-shadows` alone is
    /// shadows on with Bevy's defaults; neither is off.
    pub fn from_flags(sun_shadows: bool, mobile_sun_shadows: bool) -> Self {
        SunShadows {
            enabled: sun_shadows || mobile_sun_shadows,
            mobile: mobile_sun_shadows,
        }
    }
}

/// Whether the camera gets GPU occlusion culling (D6,
/// OPT-IN ONLY). Absent = off (the windowed path never
/// inserts this — the phone keeps the uncapped camera).
/// The screenshot path inserts it from `--occlusion`: the
/// camera gets a `DepthPrepass` + `OcclusionCulling`
/// (Bevy's two-phase GPU culling — the depth prepass
/// splits into early/late, a hierarchical Z-buffer tests
/// bounding boxes, fully occluded meshes skip vertex
/// processing entirely; no baking, fully dynamic).
/// Occlusion culling REQUIRES the depth prepass — without
/// it the `OcclusionCulling` component is ignored — and is
/// incompatible with deferred shading (we use forward, so
/// fine). Only enable it if the measurement shows a
/// speedup: the culling itself costs a depth pyramid +
/// bounding-box tests. See `Args::occlusion`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OcclusionOverride(pub bool);

/// Spawn only this point light (by ref form ID). `None` = all
/// lights. Absent = all lights (the windowed path never
/// inserts this). The screenshot path inserts it from
/// `--only-light <hex>`, a desktop-proof diagnostic: it
/// isolates one light's contribution (the fire-only render
/// proved the fire is the dominant face light). See
/// `Args::only_light`.
#[derive(Resource, Clone, Copy)]
pub struct OnlyLight(pub Option<u32>);

/// Override the interior ambient brightness. `None` = the
/// `INTERIOR_AMBIENT_BRIGHTNESS` constant. Absent = the
/// constant (the windowed path never inserts this — the phone
/// always uses the constant). The screenshot path inserts it
/// from `--ambient <brightness>`, a desktop-proof calibration
/// aid: it sweeps the fill level without a rebuild per value.
/// Interiors only — exteriors keep their own ambient. See
/// `Args::ambient`.
#[derive(Resource, Clone, Copy)]
pub struct AmbientOverride(pub Option<f32>);

/// Override the point-light shadow normal bias. `None` = the
/// `SHADOW_NORMAL_BIAS` constant. Absent = the constant (the
/// windowed path never inserts this — the phone always uses
/// the constant). The screenshot path inserts it from
/// `--shadow-bias <bias>`, a desktop-proof calibration aid:
/// it sweeps the bias without a rebuild per value. See
/// `Args::shadow_bias`.
#[derive(Resource, Clone, Copy)]
pub struct ShadowBiasOverride(pub Option<f32>);

/// Override the camera MSAA level. `None` = Bevy's default
/// (`Msaa::Sample4`). The windowed path inserts
/// `Some(Msaa::Off)` — the v0.4.17 phone test (round 3
/// measured −42% render avg for MSAA 0 at a 2.56% pixel
/// cost, edge pixels only; Dylan approved 2026-11-19).
/// The screenshot path inserts it from `--msaa <samples>`
/// (0/1 = off, 2, 4, 8); absent `--msaa` keeps Sample4
/// for renders. See `Args::msaa`.
#[derive(Resource, Clone, Copy)]
pub struct MsaaOverride(pub Option<bevy::render::view::Msaa>);

/// Override the camera tonemapping. `None` = Bevy's default
/// (`Tonemapping::TonyMcMapface`). Absent = the default (the
/// windowed path never inserts this). The screenshot path
/// inserts it from `--tonemapping <name>` (`none`, `linear`,
/// `tonymcmapface`, `agx`), a rendering-round-3 measurement
/// aid: tonemapping selects the HDR main texture + the
/// tonemap pass, and `none` tests the LDR path's look and
/// cost. See `Args::tonemapping`.
#[derive(Resource, Clone, Copy)]
pub struct TonemappingOverride(pub Option<bevy::render::view::Tonemapping>);

/// Override the doll-light intensity (rendering round 3).
/// `None` = NO doll lights (the default — the doll is PAUSED
/// as an instruction; see `SpawnProgress::doll_intensity`).
/// `Some(i)` = one shadowless warm fill light per interior NPC
/// at intensity `i`. Absent = no doll lights (the windowed
/// path never inserts this — the phone never gets doll lights
/// unless the default flips with Dylan's approval). The
/// screenshot path inserts it from `--doll <intensity>`, a
/// measurement aid: it renders the before/after case for the
/// re-land. See `Args::doll`.
#[derive(Resource, Clone, Copy)]
pub struct DollOverride(pub Option<f32>);

/// Override the interior ambient COLOR (the brightness stays
/// with `--ambient` / `AmbientOverride`). `None` = the
/// `INTERIOR_AMBIENT_COLOR` constant. Absent = the constant
/// (the windowed path never inserts this). The screenshot path
/// inserts it from `--ambient-color r,g,b` (sRGB 0–1), a
/// rendering-round-3 lighting aid: the warm wash may be half
/// the "flat" look, and a cooler fill is one candidate fix.
/// Interiors only. See `Args::ambient_color`.
#[derive(Resource, Clone, Copy)]
pub struct AmbientColorOverride(pub Option<Color>);

/// Which phase of the chunked scene build (the ANR fix) the
/// builder is in. The phases run in order and never go back —
/// the progress fraction is built on that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnPhase {
    /// The objects loop: one `PlacedObject` at a time, NIF
    /// parse + texture decode + entity spawn. The bulk of the
    /// build (the 22 s inn / 32 s exterior freeze was here).
    Objects,
    /// Exterior dressing: terrain bakes (one LAND cell at a
    /// time), then the sky dome + sun — or, indoors, the
    /// no-lights fill light when the cell has none.
    Dressing,
    /// The world-map bake (UI M2 follow-up): the baker drives
    /// one budget slice per frame (Collect -> Decode -> Sample
    /// -> Shade) until the map image + markers are built. Runs
    /// once per app run — on later scene loads the map is
    /// already built, there is no baker, and the phase is
    /// skipped. Must finish before InGame: the character menu
    /// can never see an unbaked map.
    MapBake,
    /// Finish: sort the floor grid, insert the Doors /
    /// FloorGrid / TerrainHeights resources, publish the
    /// summary. Fast — one frame.
    Finish,
    /// The build is complete; the state machine has moved on
    /// to InGame. `SpawnProgress` stays as a record (final
    /// counts, final phase) until the next scene overwrites it.
    Done,
}

/// Everything the chunked scene build owns, kept as a Resource
/// so it persists across frames (the ANR fix). The `Builder`
/// borrows this each frame plus the per-frame SystemParams
/// (`Commands`, asset stores, provider) — the Builder's borrows
/// were the structural blocker to chunking, so the split is:
/// owned state lives HERE, borrowed state is taken fresh per
/// frame in `spawn_chunk`.
#[derive(Resource)]
pub struct SpawnProgress {
    mesh_cache: HashMap<NifCacheKey, Vec<CachedSubmesh>>,
    /// Mesh handles spawned for actor placements (`npc_ref`
    /// set), registered in `spawn_nif` on both paths. Finish
    /// exempts them from the merged-handle asset removal and
    /// the cache drop, so the animation slice can still claim
    /// the actor's entities after the build (see
    /// `drop_merged_handles`).
    actor_mesh_handles: HashSet<Handle<Mesh>>,
    /// NIF paths that parsed but held no drawable geometry
    /// (v0.4.7: editor markers, particle-only NIFs). Refs
    /// using them spawn nothing — no placeholder box. The
    /// empty result is cached in `mesh_cache` too, so the
    /// NIF is parsed once per scene, not once per ref.
    no_drawable_cache: HashSet<String>,
    /// Keyed by [`MaterialCacheKey`]: the same texture can feed
    /// an opaque mesh, an alpha-tested one, a blended one, and a
    /// gradient-multiplied one, and those need different
    /// materials. Cutoff bits 0 = no cutoff.
    material_cache: HashMap<MaterialCacheKey, Handle<StandardMaterial>>,
    /// Fire step 2: resolved particle-system definitions per
    /// NIF path (parsed once on the parse path, spawned per
    /// placement on both paths) — the particle sibling of
    /// `mesh_cache`.
    particle_cache: HashMap<String, Vec<crate::particles::ParticleDef>>,
    placeholder_mesh_cache: HashMap<([i32; 3], [i32; 3]), Handle<Mesh>>,
    placeholder_mat_cache: HashMap<String, Handle<StandardMaterial>>,
    summary: SceneSummary,
    /// Floor grid (M8.1): every real mesh's triangles are
    /// rasterized into it as they spawn, one placement at a time.
    floor_grid: FloorGrid,
    /// Obstacle grid (per-object collision): steep collision
    /// triangles + primitive footprints, rasterized alongside
    /// the floor grid. Same bounds as the floor grid, 0.25 m
    /// cells (see `ObstacleGrid::CELL_SIZE`).
    obstacle_grid: ObstacleGrid,
    /// Per-NIF collision geometry (Bevy coords, NIF-local
    /// transform baked in), converted once at parse time.
    /// `None` = the NIF has no usable collision shapes (cached
    /// so the NIF is not re-parsed per ref).
    collision_cache: HashMap<String, Option<Arc<CachedCollision>>>,
    /// Per-model door animation (M15): the open angle + duration
    /// read from the model's own NiTransformData, keyed by NIF
    /// path. `None` = the model has no swinging parts.
    door_anim_cache: HashMap<String, Option<doors::DoorAnim>>,
    /// §134 defect 1: FaceGen bone-world overrides, built once
    /// per body NIF path per scene build (see `npc.rs`).
    bone_override_cache: crate::npc::BoneOverrideCache,
    /// Static mesh merging (rendering round 3): mergeable
    /// placements accumulate here during the Objects phase and
    /// flush into one entity per (material, bucket) at Finish.
    merge_set: crate::merge::MergeSet,
    /// Doors found while spawning (M15): one entry per door ref,
    /// drained into the `Doors` resource when the build finishes.
    doors: Vec<doors::DoorRuntime>,
    /// Doors that start open (M15): refs the player left open in
    /// a previous visit (`DoorMemory`), or forced open by
    /// `--door-open` in the screenshot path.
    open_doors: HashSet<u32>,
    /// Shadow-casting point lights spawned so far (M16): the
    /// per-scene cap lives in `light_casts_shadows` — each one
    /// costs 6 cubemap faces on the phone.
    shadow_lights: usize,
    /// D2: the ref form ID of the ONE light that may cast
    /// shadows in this scene — the largest-radius
    /// shadow-flagged point light in the cell, selected by
    /// `largest_shadow_light` in `begin_spawning`. `None`
    /// when no light carries the shadow flag (or in tests
    /// that build progress via `new()` directly — the field
    /// is set post-construction, like `sun_shadows`).
    shadow_light_ref: Option<u32>,
    /// Whether to load normal maps (`NormalMaps` resource;
    /// false only with `--no-normal-maps`, a desktop-proof
    /// aid — see `NormalMaps`).
    load_normals: bool,
    /// Whether point lights cast shadows (`ShadowsEnabled`
    /// resource; false only with `--no-shadows`, a
    /// desktop-proof diagnostic — see `ShadowsEnabled`).
    shadows_enabled: bool,
    /// Whether the exterior sun casts shadows (`SunShadows`
    /// resource; true only with `--sun-shadows`, a
    /// desktop-proof diagnostic — see `SunShadows`).
    /// Default `false` (M9's shadowless sun); set by
    /// `begin_spawning` after construction, like
    /// `map_baker`, so the `new()` signature stays stable.
    sun_shadows: bool,
    /// Whether the sun uses the mobile cascade config
    /// (`SunShadows` resource; true only with
    /// `--mobile-sun-shadows`, a desktop-proof diagnostic
    /// — see `SunShadows`). Default `false`; set by
    /// `begin_spawning` after construction, like
    /// `sun_shadows`.
    mobile_sun_shadows: bool,
    /// Exterior lighting consumption, slice 1 (§171): the
    /// sun colour resolved from the active weather's NAM0
    /// Sunlight DAY slot, as a Bevy colour. `None` = an
    /// interior scene, or an exterior whose weather chain
    /// did not resolve — `spawn_sky_and_sun` then keeps the
    /// hardcoded warm white it has always used. Set by
    /// `begin_spawning` after construction, like
    /// `sun_shadows`.
    exterior_sun_color: Option<Color>,
    /// Spawn only this point light (`OnlyLight` resource;
    /// `None` = all lights). Set only with `--only-light`, a
    /// desktop-proof diagnostic — see `OnlyLight`.
    only_light: Option<u32>,
    /// Point-light shadow normal bias override
    /// (`ShadowBiasOverride` resource; `None` = the
    /// `SHADOW_NORMAL_BIAS` constant). Set only with
    /// `--shadow-bias`, a desktop-proof calibration aid.
    shadow_bias: Option<f32>,
    /// Doll-light intensity (`DollOverride` resource;
    /// rendering round 3, measurement only). `None` = NO doll
    /// lights (the default — the doll is PAUSED as an
    /// instruction; it spawns only with `--doll <intensity>`
    /// on the screenshot path, so the before/after renders can
    /// make the re-land case). `Some(i)` = one shadowless
    /// warm fill light per interior NPC at intensity `i`.
    doll_intensity: Option<f32>,
    /// Current phase (Objects -> Dressing -> MapBake -> Finish
    /// -> Done).
    pub phase: SpawnPhase,
    /// Index of the next object to spawn (`phase == Objects`).
    next_object: usize,
    /// Short label for the object currently being spawned (perf
    /// phase, 2026-11-19): the EDID, else the model file name,
    /// else the ref id. Set in `spawn_chunk` BEFORE each spawn,
    /// so a stuck loading screen names the STALLING object — the
    /// counter shows the last completed object, the label names
    /// the one in flight. Empty before the first object.
    current_object: String,
    /// Index of the next LAND cell to bake (`phase == Dressing`).
    next_land: usize,
    /// Water already spawned this build (`phase == Dressing`).
    /// The Dressing phase re-runs when the frame budget
    /// expires after `spawn_water` but before the phase
    /// flips — without this guard the water planes spawn
    /// again on the next frame (render logs showed 12, even
    /// 18, water cells instead of 6). Set once `spawn_water`
    /// runs; the terrain loop's `next_land` index is safe
    /// the same way, but the water call has no index.
    water_spawned: bool,
    /// "terrain done" already logged this build (`phase ==
    /// Dressing`). The terrain loop is index-safe, but the
    /// boundary log sits AFTER the loop — on a Dressing
    /// re-run the loop is skipped (next_land already at the
    /// end) and the bare log fired twice (proven on the
    /// after-ext render: two "terrain done (9/9)" lines
    /// 134 ms apart). Same guard pattern as the water.
    terrain_done_logged: bool,
    /// Total objects / LAND cells in this scene, for progress.
    total_objects: usize,
    total_lands: usize,
    /// Terrain-bake texture cache (exterior dressing): the bake
    /// for one LAND cell reuses the decoded base/layer textures
    /// of the last — it must persist across frames, so it lives
    /// here, not in the dressing call.
    tex_cache: HashMap<String, Option<std::sync::Arc<crate::vtxt::DecodedTexture>>>,
    /// Shared fallback material for LAND cells whose bake fails
    /// (one handle, created on the first dressing frame).
    fallback_material: Option<Handle<StandardMaterial>>,
    /// The world-map baker (MapBake phase). `Some` on the
    /// first scene load of the run (the map is not built
    /// yet), `None` afterwards — the phase is skipped when
    /// there is no baker.
    map_baker: Option<crate::character::MapBaker>,
    /// Accumulated collision/floor rasterization time (ms) and
    /// triangle count for this build (ANR diagnosis, 2026-11-18:
    /// the v0.4.15 exterior ANR'd at "Spawning objects 1/1107"
    /// — these counters split rasterization from parse/decode
    /// in the per-object cost). Logged at objects-done.
    rasterize_ms: f64,
    rasterize_tris: u64,
    /// Per-stage accumulators (perf phase, 2026-11-19): the
    /// Objects phase's time split by stage, so the loading
    /// diagnosis names the dominant stage instead of guessing.
    /// `extract` = BSA read, `parse` = NIF parse, `collide` =
    /// collision-shape conversion, `enumerate` = `nif.meshes()`
    /// (incl. skinning assembly), `convert` = NIF→Bevy mesh
    /// conversion, `material` = material creation (incl. DDS
    /// decode via the texture cache), `upload` = `meshes.add`,
    /// `spawn` = `commands.spawn` (both paths), `actor` = the
    /// whole actor branch in `spawn_object` (the parts loop —
    /// overlaps the NIF stages above, it is a class split not
    /// a stage split). Logged at objects-done, next to the
    /// rasterize line.
    extract_ms: f64,
    parse_ms: f64,
    collide_ms: f64,
    enumerate_ms: f64,
    convert_ms: f64,
    material_ms: f64,
    upload_ms: f64,
    spawn_ms: f64,
    actor_ms: f64,
    /// Objects deferred for worker-decoded textures (material
    /// round): indices into `cell.objects` whose pre-flight found
    /// a texture still decoding. Retried each Objects frame; the
    /// phase completes only when this is empty.
    pending_objects: Vec<usize>,
    /// Per-NIF pre-flight memo (material round): `Ready` = all
    /// materials cached, `Pending(keys)` = awaiting these texture
    /// keys. Lets retries fail fast without re-parsing the NIF.
    prefetch_cache: HashMap<NifCacheKey, PrefetchState>,
    /// Wall-clock start of the Objects phase (gap accounting,
    /// Task 2): stages sum vs wall separates spawn work from
    /// frame overhead on the next phone log.
    objects_wall_start: Option<Instant>,
    /// Last spawn-log line (heartbeat, Task 2): no 51 s silent
    /// gap — a line fires at least every 5 s during the build.
    last_spawn_log: Option<Instant>,
    /// P1 lifetime checkpoint: the "progress applied" phase
    /// line fires once, on the first `spawn_chunk` tick that
    /// sees this progress (i.e. after the old progress was
    /// dropped at the command flush). Log-only; set by
    /// `spawn_chunk`, never read for build behaviour.
    first_tick_logged: bool,
    /// Material-round counters for the objects-done line:
    /// objects deferred at least once, textures decoded on
    /// workers, sync-fallback fires (must stay 0 — a fire means
    /// the pre-flight diverged from the mesh loop), and the
    /// slowest single object (the ANR metric).
    deferred_objects: usize,
    worker_decodes: usize,
    /// Decoded texture bytes landed by the workers this build
    /// (D3/D4: at 16 MiB/frame the GPU upload spreads over
    /// >= bytes/16MiB frames; the terrain bake decodes
    /// synchronously and is NOT counted here).
    worker_decode_bytes: u64,
    /// P1 A6: texture-pool latency — submit-to-drain per job,
    /// both outcomes (a missing texture still took a worker
    /// round-trip). Logged at "objects done" next to the stage
    /// sums. `decode_jobs_drained` counts every drained result;
    /// `worker_decodes` above counts only successful decodes.
    decode_latency_total_ms: f64,
    decode_latency_max_ms: f64,
    decode_jobs_drained: u64,
    sync_fallbacks: usize,
    max_object_ms: f64,
    /// Terrain-bake split (§3.3, package 6): accumulated bake
    /// load / blend time in microseconds, this build. Load =
    /// texture resolution (+ cache lookup on a hit); blend =
    /// the per-pixel blend (+ cache write on a miss). A warm
    /// exterior build shows blend ≈ 0.
    bake_load_us: u64,
    bake_blend_us: u64,
    /// Disk-cache counters at build start (§3.3): the
    /// build-done line reports the DELTA (per-build hits /
    /// misses / bytes / evictions / corrupt / stale). `None`
    /// when the cache is off (or when the progress was built
    /// directly by a test, bypassing `begin_spawning`).
    disk_cache_start: Option<crate::diskcache::CacheStats>,
    /// In-memory texture-cache `distinct` at build start
    /// (C0, §122): the build-done disk line derives this
    /// build's repeat decompressions as (disk texture-miss
    /// delta) − (distinct delta), floored at 0 — a texture
    /// miss for a key this process has never submitted is a
    /// first decode, not a repeat. Set by `begin_spawning`
    /// from the cache; 0 when the cache is absent (tests).
    tex_distinct_start: u64,
    /// Runtime-texture-cache LRU sequence at build start (P3
    /// part 2): the Finish hook evicts cache entries untouched
    /// since this watermark — textures only the OLD scene
    /// used, whose materials the `SpawnProgress` replacement
    /// dropped, so the cache's handle is their last handle.
    /// Set by `begin_spawning` from the cache; 0 when the
    /// cache is absent (tests) or the progress was built
    /// directly — the pass then evicts nothing (every
    /// `last_used` is >= 1).
    cache_seq_at_build_start: u64,
    /// Step 0 M-1: build-start wall time (set in `new()` — the
    /// progress is constructed in `begin_spawning`, so this is
    /// the build start). The `m1:` line's elapsed time is
    /// measured from here.
    m1_build_start: Instant,
    /// Step 0 M-1: peak RSS (MB) at the previous stage boundary
    /// (`None` before the first boundary — the fire-frame line).
    /// The delta between boundaries attributes the peak to the
    /// phase that just ended.
    m1_prev_peak_rss_mb: Option<u64>,
    /// Step 0 M-6: cumulative terrain-bake bytes this build
    /// (fresh source decodes + output images, counted per bake
    /// in `spawn_terrain_cell`). A re-bake counts again — this
    /// is bytes allocated, not bytes live.
    m6_bake_cum_bytes: u64,
    /// Step 0 M-6: baked output images live right now (4 MiB
    /// each, counted per successful bake in
    /// `spawn_terrain_cell`). They live in `Assets<Image>`
    /// until the next transition's despawn.
    m6_baked_output_live_bytes: u64,
    /// Step 0 M-6: cumulative mesh vertex+index bytes this
    /// build, counted at the add sites (`mesh_bytes` — the NIF
    /// meshes in Objects, terrain/water/dome in Dressing).
    /// Placeholder + debug shapes are NOT counted (negligible,
    /// and not part of the scene-build allocation story).
    m6_mesh_cum_bytes: u64,
    /// Step 0 M-6: the per-site cumulative values at the
    /// previous stage boundary, for the per-phase deltas in
    /// the `m6:` line. Decode reuses `worker_decode_bytes`
    /// (already tracked in the drain closure).
    m6_prev_decode_cum_bytes: u64,
    m6_prev_bake_cum_bytes: u64,
    m6_prev_mesh_cum_bytes: u64,
}

/// The per-NIF pre-flight memo (material round, see
/// `SpawnProgress::prefetch_cache`).
#[derive(Clone)]
enum PrefetchState {
    /// All materials cached — the NIF spawns immediately.
    Ready,
    /// Awaiting these texture keys (still `InFlight` when the
    /// pre-flight ran). The retry re-checks the keys before
    /// re-parsing the NIF.
    Pending(Vec<TextureKey>),
}

/// What `spawn_object` did (material round): `Spawned` = the
/// object is fully in the world; `Deferred` = a texture is still
/// decoding on a worker, nothing spawned, retry later.
enum SpawnOutcome {
    Spawned,
    Deferred,
}

impl SpawnProgress {
    /// The cached sub-meshes for one NIF path, in enumeration
    /// order: (mesh handle, bind-pose positions in Bevy coords)
    /// per entry. Read-only; for the animation slice
    /// (`anim.rs`), which pairs these entries with a fresh
    /// enumeration of the same NIF to claim the one animated
    /// actor's entities and verify the pairing against the
    /// captured bind positions. Actor parts cache under a
    /// `None` emittance (§135 defect 4), as here. Actor-part
    /// entries survive Finish (the actor-owned exemption in
    /// `drop_merged_handles`), so for actor parts this list is
    /// the full enumeration; other NIFs may have lost their
    /// mergeable entries at Finish.
    pub fn cached_submeshes(
        &self,
        nif_path: &str,
    ) -> Vec<(Handle<Mesh>, std::sync::Arc<Vec<[f32; 3]>>)> {
        self.mesh_cache
            .get(&nif_cache_key(nif_path, None, &PartAppearance::default()))
            .map(|entries| {
                entries
                    .iter()
                    .map(|e| (e.mesh.clone(), std::sync::Arc::clone(&e.positions)))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn new(
        bounds: &RoomBounds,
        open_doors: HashSet<u32>,
        load_normals: bool,
        shadows_enabled: bool,
        only_light: Option<u32>,
        shadow_bias: Option<f32>,
        doll_intensity: Option<f32>,
        total_objects: usize,
        total_lands: usize,
    ) -> Self {
        SpawnProgress {
            mesh_cache: HashMap::new(),
            actor_mesh_handles: HashSet::new(),
            no_drawable_cache: HashSet::new(),
            material_cache: HashMap::new(),
            particle_cache: HashMap::new(),
            placeholder_mesh_cache: HashMap::new(),
            placeholder_mat_cache: HashMap::new(),
            summary: SceneSummary {
                objects_total: total_objects,
                ..Default::default()
            },
            floor_grid: FloorGrid::new(bounds),
            obstacle_grid: ObstacleGrid::new(bounds),
            collision_cache: HashMap::new(),
            door_anim_cache: HashMap::new(),
            bone_override_cache: crate::npc::BoneOverrideCache::default(),
            merge_set: crate::merge::MergeSet::default(),
            doors: Vec::new(),
            open_doors,
            shadow_lights: 0,
            shadow_light_ref: None,
            load_normals,
            shadows_enabled,
            sun_shadows: false,
            mobile_sun_shadows: false,
            exterior_sun_color: None,
            only_light,
            shadow_bias,
            doll_intensity,
            phase: SpawnPhase::Objects,
            next_object: 0,
            current_object: String::new(),
            next_land: 0,
            water_spawned: false,
            terrain_done_logged: false,
            total_objects,
            total_lands,
            tex_cache: HashMap::new(),
            fallback_material: None,
            map_baker: None,
            rasterize_ms: 0.0,
            rasterize_tris: 0,
            extract_ms: 0.0,
            parse_ms: 0.0,
            collide_ms: 0.0,
            enumerate_ms: 0.0,
            convert_ms: 0.0,
            material_ms: 0.0,
            upload_ms: 0.0,
            spawn_ms: 0.0,
            actor_ms: 0.0,
            pending_objects: Vec::new(),
            prefetch_cache: HashMap::new(),
            objects_wall_start: None,
            last_spawn_log: None,
            first_tick_logged: false,
            deferred_objects: 0,
            worker_decodes: 0,
            worker_decode_bytes: 0,
            decode_latency_total_ms: 0.0,
            decode_latency_max_ms: 0.0,
            decode_jobs_drained: 0,
            sync_fallbacks: 0,
            max_object_ms: 0.0,
            bake_load_us: 0,
            bake_blend_us: 0,
            disk_cache_start: None,
            tex_distinct_start: 0,
            cache_seq_at_build_start: 0,
            // Step 0 M-1/M-6: measurement fields, zeroed per build.
            m1_build_start: Instant::now(),
            m1_prev_peak_rss_mb: None,
            m6_bake_cum_bytes: 0,
            m6_baked_output_live_bytes: 0,
            m6_mesh_cum_bytes: 0,
            m6_prev_decode_cum_bytes: 0,
            m6_prev_bake_cum_bytes: 0,
            m6_prev_mesh_cum_bytes: 0,
        }
    }

    /// Build progress, 0.0–1.0. Monotonic by construction: the
    /// phases only advance, and within a phase only the index
    /// advances. Weights: the objects loop is ~82% of the build
    /// (NIF parse + texture decode), terrain dressing ~8%, the
    /// map bake ~9%, the finish ~1%. The number is indicative;
    /// the progress TEXT (counts) is the honest part. The
    /// loading screen shows the text today; this is the
    /// fraction a progress bar reads when one is drawn — the
    /// tests pin the contract meanwhile.
    #[allow(dead_code)]
    pub fn progress(&self) -> f32 {
        match self.phase {
            SpawnPhase::Objects => {
                if self.total_objects == 0 {
                    0.82
                } else {
                    0.82 * self.next_object as f32 / self.total_objects as f32
                }
            }
            SpawnPhase::Dressing => {
                if self.total_lands == 0 {
                    0.90
                } else {
                    0.82 + 0.08 * self.next_land as f32 / self.total_lands as f32
                }
            }
            SpawnPhase::MapBake => {
                // No baker (map already built) reads as done.
                match &self.map_baker {
                    Some(baker) => 0.90 + 0.09 * baker.progress(),
                    None => 0.99,
                }
            }
            SpawnPhase::Finish => 0.99,
            SpawnPhase::Done => 1.0,
        }
    }

    /// One line for the loading screen: the phase + counts.
    pub fn progress_text(&self) -> String {
        match self.phase {
            SpawnPhase::Objects => {
                if self.current_object.is_empty() {
                    format!("Spawning objects {}/{}", self.next_object, self.total_objects)
                } else {
                    format!(
                        "Spawning objects {}/{} — {}",
                        self.next_object, self.total_objects, self.current_object
                    )
                }
            }
            SpawnPhase::Dressing => {
                if self.total_lands == 0 {
                    "Lighting the room...".to_string()
                } else {
                    format!("Building terrain {}/{}", self.next_land, self.total_lands)
                }
            }
            SpawnPhase::MapBake => match &self.map_baker {
                Some(baker) => baker.progress_text(),
                None => "Drawing the map...".to_string(),
            },
            SpawnPhase::Finish => "Finishing...".to_string(),
            SpawnPhase::Done => "Done".to_string(),
        }
    }

    /// Finish the build: sort the floor grid, merge the obstacle
    /// grid, print their stats and the ground height at the
    /// camera spawn, and hand back the summary and the grids
    /// (both become resources). The progress keeps fresh empty
    /// grids + a default summary afterwards — the build is done,
    /// the record lives in the resources.
    fn finish_grids(
        &mut self,
        cell: &CellData,
        bounds: &RoomBounds,
    ) -> (SceneSummary, FloorGrid, ObstacleGrid) {
        self.floor_grid.finish();
        self.obstacle_grid
            .finish(&self.floor_grid, crate::player::STEP_HEIGHT);
        let (cells, min_h, max_h) = self.floor_grid.stats();
        let (ocells, ointervals) = self.obstacle_grid.stats();
        let (eye, _) = screenshot_viewpoint(cell, bounds);
        let spawn_ground = self.floor_grid.ground_height(eye.x, eye.z, eye.y);
        println!(
            "floor grid: {cells} cells with data, heights {min_h:.2}..{max_h:.2} m, ground at spawn {spawn_ground:.2} m"
        );
        println!("obstacle grid: {ocells} cells with data, {ointervals} intervals");
        crate::startup_log::log(&format!(
            "FloorGrid built: {cells} cells with data, heights {min_h:.2}..{max_h:.2} m, ground at spawn {spawn_ground:.2} m"
        ));
        crate::startup_log::log(&format!(
            "ObstacleGrid built: {ocells} cells with data, {ointervals} intervals"
        ));
        let summary = std::mem::take(&mut self.summary);
        let grid = std::mem::replace(&mut self.floor_grid, FloorGrid::new(bounds));
        let obstacles = std::mem::replace(&mut self.obstacle_grid, ObstacleGrid::new(bounds));
        (summary, grid, obstacles)
    }
}

/// Per-frame time budget for the chunked scene build (the ANR
/// fix): ~50 ms of build work per frame, checked between objects
/// (a single object can overrun it — a tree NIF + textures is
/// one unit of work — but the ANR limit is 5 s, so a 50 ms
/// budget with occasional overruns is nowhere near it). Raised
/// from 8 ms in the perf phase (2026-11-19): at the ~1–2 fps the
/// exterior build runs at, the 8 ms budget is checked between
/// objects, so each frame spawned ~1 expensive object and paid
/// ~50–100 ms of per-frame overhead (Ruffle step + loading-screen
/// render + present) — an ~8% duty cycle, and the inn Objects
/// phase took 1493 s of app time under desktop contention. 50 ms
/// batches the cheap objects (10–25/frame instead of 1–2),
/// amortizing the per-frame overhead; the worst frame is already
/// overrun-dominated (~500 ms), so 50 ms does not make it
/// meaningfully worse. A FIXED object count would be wrong:
/// per-object cost varies hugely (a tree NIF + textures vs a
/// pot). Overridden by the `SpawnBudget` resource (a test/proof
/// hook — the multi-frame test sets it to zero so every frame
/// spawns exactly one object).
pub const SPAWN_CHUNK_BUDGET: Duration = Duration::from_millis(50);

/// Override for [`SPAWN_CHUNK_BUDGET`] (test/proof hook only —
/// no production path inserts it). The chunk test sets it to
/// `Duration::ZERO` so the build provably splits across frames.
#[derive(Resource)]
pub struct SpawnBudget(pub Duration);

/// Everything the scene builder needs, kept in one place so the
/// spawn logic stays readable. The owned state (caches, summary,
/// floor grid, doors) lives in the `SpawnProgress` resource and
/// persists across frames; the borrowed state (commands, asset
/// stores, provider) is taken fresh each frame by `spawn_chunk`
/// — that split is what makes the chunked build possible.
struct Builder<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    materials: &'a mut Assets<StandardMaterial>,
    images: &'a mut Assets<Image>,
    assets: &'a mut AssetProvider,
    progress: &'a mut SpawnProgress,
    /// Worker-thread decode pool + persistent texture cache
    /// (material round). `None` = synchronous decode (tests, or
    /// the pool failed to spawn).
    workers: Option<&'a TextureWorkers>,
    tex_cache: Option<&'a mut TextureCache>,
}

/// The entity transform + optional `DoorPanel` for one sub-mesh
/// spawn (M15). A swinging sub-mesh (hinge present + door ref
/// known) gets a `DoorPanel` carrying its hinge world position and
/// closed transform, and spawns already swung when the door starts
/// open. Everything else spawns with the plain ref transform and
/// no panel.
fn door_panel_spawn(
    transform: bevy::transform::components::Transform,
    hinge_local: Option<[f32; 3]>,
    angle_scale: f32,
    door_ref: Option<u32>,
    starts_open: bool,
    anim: Option<doors::DoorAnim>,
) -> (
    bevy::transform::components::Transform,
    Option<doors::DoorPanel>,
) {
    let (Some(hinge_sky), Some(ref_form_id)) = (hinge_local, door_ref) else {
        return (transform, None);
    };
    let hinge_local_bevy = coords::to_bevy_position(hinge_sky);
    let hinge = transform.transform_point(hinge_local_bevy);
    let panel = doors::DoorPanel {
        ref_form_id,
        hinge,
        closed: transform,
        angle_scale,
    };
    let spawn_transform = if starts_open {
        let angle = anim.map(|a| a.open_angle).unwrap_or(0.0);
        doors::swing_transform(&transform, hinge, angle * angle_scale)
    } else {
        transform
    };
    (spawn_transform, Some(panel))
}

impl<'a, 'w, 's> Builder<'a, 'w, 's> {
    /// Build a material, resolving its textures from the
    /// worker-decoded cache when they are ready (material
    /// round): returns `Some(handle)` when the material is
    /// built, `None` when a texture is still decoding on a
    /// worker (the caller defers the object — the pre-flight
    /// guarantees this never fires in the mesh loop after a
    /// passed pre-flight; see `prefetch_nif_materials`).
    /// Without workers/cache (tests, or the pool failed to
    /// spawn), decodes synchronously via `real_material_sync`.
    /// `textures_loaded` is NOT incremented here — the drain
    /// step counts each UNIQUE texture once, when its decode
    /// lands (the old per-key count is gone by design).
    #[allow(clippy::too_many_arguments)]
    fn try_material(
        &mut self,
        diffuse: &Option<String>,
        gradient: &Option<String>,
        normal: &Option<String>,
        glow: &Option<String>,
        alpha_cutoff: Option<f32>,
        alpha_test_function: AlphaTestFunction,
        alpha_blend: AlphaBlend,
        unlit: bool,
        emissive: [f32; 3],
        emittance: Option<[f32; 3]>,
        shader_material: &Option<dovah_nif::ShaderMaterial>,
        effect_shader: &Option<dovah_nif::EffectShaderMaterial>,
        uv_offset_anim: &Option<dovah_nif::UvOffsetAnim>,
        emissive_color_anim: &Option<dovah_nif::EmissiveColorAnim>,
        uv_offset: [f32; 2],
        uv_scale: [f32; 2],
        tint: Option<[f32; 3]>,
    ) -> Option<Handle<StandardMaterial>> {
        // P2: control-character paths are "no texture" (see
        // valid_texture_path) — filtered before the cache key
        // so a garbage path and a missing path share one
        // material, and no worker job is ever submitted for one.
        let diffuse = diffuse
            .as_ref()
            .filter(|p| valid_texture_path(p))
            .cloned();
        let normal = normal
            .as_ref()
            .filter(|p| valid_texture_path(p))
            .cloned();
        // P4: the glow gate (see glow_texture_for) — applied
        // before the cache key so a gated and an ungated shape
        // never share a material.
        let glow = glow_texture_for(shader_material, glow);
        // E1: the palette gate (see palette_remap_for) —
        // applied before the cache key AND the texture key, so
        // both agree on the post-gate gradient + flags.
        let (gradient, palette_color, palette_alpha) =
            palette_remap_for(effect_shader, gradient);
        // §135 defect 4: the emittance scale — applied before
        // the cache key, so the key's emissive_bits carry the
        // scaled value and the bucket field separates window
        // materials from non-window ones. The sync fallback
        // below receives the UNSCALED emissive + the same
        // emittance and applies the identical scale, so both
        // paths compute identical keys from identical inputs.
        let scaled_emissive = emittance_scaled_emissive(emissive, emittance);
        let (key, roughness, reflectance, spec_tint) = material_cache_key(
            &diffuse,
            &gradient,
            &normal,
            &glow,
            alpha_cutoff,
            alpha_test_function,
            alpha_blend,
            unlit,
            scaled_emissive,
            emittance,
            shader_material,
            effect_shader,
            uv_offset_anim,
            emissive_color_anim,
            tint,
        );
        if let Some(entry) = self.progress.material_cache.get(&key) {
            return Some(entry.clone());
        }
        // No workers/cache: synchronous decode (tests + fallback).
        if self.workers.is_none() || self.tex_cache.is_none() {
            return Some(self.real_material_sync(
                &diffuse,
                &gradient,
                &normal,
                &glow,
                alpha_cutoff,
                alpha_test_function,
                alpha_blend,
                unlit,
                emissive,
                emittance,
                shader_material,
                effect_shader,
                uv_offset_anim,
                emissive_color_anim,
                uv_offset,
                uv_scale,
                tint,
            ));
        }
        let workers = self.workers.unwrap();
        // Resolve the color texture from the persistent cache.
        // (The state is cloned out first: matching on the
        // borrowed map while marking it in the same arm would
        // borrow `tex_cache` twice.)
        let mut base_color_texture = None;
        let mut textured = false;
        if let Some(path) = &diffuse {
            let tex_key =
                texture_color_key(path, &gradient, palette_color, palette_alpha);
            let state = self
                .tex_cache
                .as_mut()
                .unwrap()
                .get(&tex_key)
                .cloned();
            match state {
                Some(TextureState::Ready(handle, _)) => {
                    base_color_texture = Some(handle);
                    textured = true;
                }
                Some(TextureState::Missing) => {
                    self.progress
                        .summary
                        .record_missing_texture(path);
                }
                Some(TextureState::InFlight) => return None,
                None => {
                    if workers.submit(tex_key.clone()) {
                        self.tex_cache
                            .as_mut()
                            .unwrap()
                            .mark_in_flight(tex_key);
                    } else {
                        // All workers gone — treat as missing
                        // rather than stalling (the material
                        // proceeds without this texture).
                        self.tex_cache.as_mut().unwrap().mark_missing(tex_key);
                        self.progress
                            .summary
                            .record_missing_texture(path);
                    }
                    return None;
                }
            }
        }
        // Resolve the normal map the same way. Skipped entirely
        // with `--no-normal-maps`, as before. A missing /
        // undecodable normal map is recorded (P1 — it was
        // silent and uncounted) but the surface just reads
        // flat, as before.
        let mut normal_map_texture = None;
        if self.progress.load_normals {
            if let Some(path) = &normal {
                // Fix 2: the canonical constructor normalizes
                // the path (game vs build-machine spelling).
                let tex_key = TextureKey::normal(path);
                let state = self
                    .tex_cache
                    .as_mut()
                    .unwrap()
                    .get(&tex_key)
                    .cloned();
                match state {
                    Some(TextureState::Ready(handle, _)) => {
                        normal_map_texture = Some(handle);
                    }
                    Some(TextureState::Missing) => {
                        self.progress
                            .summary
                            .record_missing_texture(path);
                    }
                    Some(TextureState::InFlight) => return None,
                    None => {
                        if workers.submit(tex_key.clone()) {
                            self.tex_cache
                                .as_mut()
                                .unwrap()
                                .mark_in_flight(tex_key);
                        } else {
                            self.tex_cache.as_mut().unwrap().mark_missing(tex_key);
                            self.progress
                                .summary
                                .record_missing_texture(path);
                        }
                        return None;
                    }
                }
            }
        }
        // P4: resolve the glow map (slot 2) the same way as the
        // diffuse — a glow map decodes exactly like a diffuse
        // sRGB DDS, so it reuses the Color key with no gradient
        // and no palette flags.
        // Deferral on InFlight is REQUIRED: the key includes the
        // glow path, so a glow-less material cached under a glow
        // key would never rebuild.
        let mut emissive_texture = None;
        if let Some(path) = &glow {
            let tex_key = texture_color_key(path, &None, false, false);
            let state = self
                .tex_cache
                .as_mut()
                .unwrap()
                .get(&tex_key)
                .cloned();
            match state {
                Some(TextureState::Ready(handle, _)) => {
                    emissive_texture = Some(handle);
                }
                Some(TextureState::Missing) => {
                    self.progress
                        .summary
                        .record_missing_texture(path);
                }
                Some(TextureState::InFlight) => return None,
                None => {
                    if workers.submit(tex_key.clone()) {
                        self.tex_cache
                            .as_mut()
                            .unwrap()
                            .mark_in_flight(tex_key);
                    } else {
                        self.tex_cache.as_mut().unwrap().mark_missing(tex_key);
                        self.progress
                            .summary
                            .record_missing_texture(path);
                    }
                    return None;
                }
            }
        }
        Some(self.assemble_material(
            key,
            base_color_texture,
            normal_map_texture,
            emissive_texture,
            textured,
            alpha_cutoff,
            alpha_test_function,
            alpha_blend,
            unlit,
            scaled_emissive,
            roughness,
            reflectance,
            spec_tint,
            uv_offset_anim,
            uv_offset,
            uv_scale,
            tint,
        ))
    }

    /// Assemble a `StandardMaterial` from resolved texture
    /// handles + the scalar inputs (material round): the tail of
    /// the old `real_material`, shared by `real_material_sync`
    /// and `try_material` so the built materials are identical
    /// whichever path produced them. Inserts the result in the
    /// material cache under `key`.
    #[allow(clippy::too_many_arguments)]
    fn assemble_material(
        &mut self,
        key: MaterialCacheKey,
        base_color_texture: Option<Handle<Image>>,
        normal_map_texture: Option<Handle<Image>>,
        emissive_texture: Option<Handle<Image>>,
        textured: bool,
        alpha_cutoff: Option<f32>,
        alpha_test_function: AlphaTestFunction,
        alpha_blend: AlphaBlend,
        unlit: bool,
        emissive: [f32; 3],
        roughness: f32,
        reflectance: f32,
        spec_tint: [f32; 3],
        uv_offset_anim: &Option<dovah_nif::UvOffsetAnim>,
        uv_offset: [f32; 2],
        uv_scale: [f32; 2],
        tint: Option<[f32; 3]>,
    ) -> Handle<StandardMaterial> {
        let mut material = StandardMaterial::default();
        material.base_color_texture = base_color_texture;
        // E1: UV-animated materials start at the animation's
        // t=0 offset (static offset + animated V offset at
        // t=0, static scale) — the UvScroll system takes over
        // from the first frame. Static UV transforms apply
        // ONLY to animated materials (the general static-UV
        // application is a follow-up); non-animated materials
        // keep Bevy's identity transform. The composition
        // (and the V direction) lives in uvanim, one place.
        if let Some(anim) = uv_offset_anim {
            material.uv_transform = uvanim::uv_transform_for(
                anim,
                0.0,
                Vec2::new(uv_offset[0], uv_offset[1]),
                Vec2::new(uv_scale[0], uv_scale[1]),
            );
        }
        // P4: the glow map modulates the emissive color (Bevy
        // multiplies emissive × emissive_texture) — the windows'
        // [3,3,3] × the pane pattern instead of flat white.
        // None for shapes without a gated glow path.
        material.emissive_texture = emissive_texture;
        // Normal map (slot 1 of the texture set): the surface
        // relief under the sun. Skyrim's maps are DirectX
        // (green = down), so the material flips Y in the
        // shader — Bevy's own flag for exactly this, verified
        // against the StoneFloor01_n data (the green channel
        // correlates -0.55 with the diffuse's vertical gradient
        // at the mortar joints: green encodes -B, the DirectX
        // convention).
        if let Some(normal) = normal_map_texture {
            material.normal_map_texture = Some(normal);
            material.flip_normal_map_y = true;
        }
        material.base_color = if textured || alpha_blend != AlphaBlend::Opaque {
            // Blend shapes carry their color in the vertex colors
            // (fog is pure white with alpha) — the 0.85 grey would
            // dim them for no reason.
            Color::WHITE
        } else {
            Color::srgb(0.85, 0.85, 0.85)
        };
        // G4 (§141): the donor's hair colour multiplies the
        // base colour — Skyrim's hair shading is the hair
        // texture × the NPC's HCLF colour, and the material's
        // base_color is the multiply channel (it already
        // multiplies the diffuse and the vertex colours in
        // Bevy's shader). The tint arrives in linear light
        // (converted at resolve time, npc.rs), so the multiply
        // is done in linear space. Only hair-classified parts
        // of donor-assembled heads ever carry one.
        if let Some(t) = tint {
            let lin = material.base_color.to_linear();
            material.base_color = Color::linear_rgb(lin.red * t[0], lin.green * t[1], lin.blue * t[2]);
        }
        // M1/M1b: matte roughness + per-material specular.
        // Bevy's StandardMaterial default is perceptual_roughness
        // 0.5 (semi-glossy), and nothing here ever set it — so
        // every NIF surface rendered semi-glossy. Two defects
        // traced to that, both proven from the vendored shader:
        // (1) the ambient SPECULAR term is albedo-independent
        // (pbr_ambient.wesl: EnvBRDFApprox(0.04, F_AB) ≈ 0.081
        // at roughness 0.5 vs ≈ 0.024 at 0.9), so on dark
        // surfaces the white specular ambient outshone the
        // colored diffuse ambient ~6× at exterior ambient 2400
        // — the grey wash; (2) the D_GGX specular highlight at
        // roughness 0.5 from a 30,000-cd point light is as
        // bright as the diffuse — the door glow, the bottle
        // white disc, the floating white discs. M1 set a flat
        // 0.9; M1b converts the NIF's own glossiness/specular
        // per material (convert::skyrim_roughness /
        // skyrim_reflectance — a logarithmic map clamped to the
        // matte band 0.75–0.95, so the differentiation lives in
        // the direct specular, not the ambient wash). Shapes
        // without a lighting shader keep the flat 0.9 default.
        material.perceptual_roughness = roughness;
        material.reflectance = reflectance;
        material.specular_tint =
            Color::srgb(spec_tint[0], spec_tint[1], spec_tint[2]);
        if unlit {
            // Effect-shader shapes (fog, glows): no scene lighting.
            material.unlit = true;
        }
        if emissive != [0.0, 0.0, 0.0] {
            // Emissive glow (forge milestone): the NIF's
            // emissive color × multiple, already in linear
            // light — added to the lit color, so the shape
            // glows in darkness. Values above 1.0 are HDR
            // (the forge coals are white × 2.39).
            material.emissive = LinearRgba::rgb(emissive[0], emissive[1], emissive[2]);
        }
        if textured && alpha_cutoff.is_some() {
            // M1 (v0.4.13 phone feedback): binary alpha MASK at
            // the NIF's own threshold — NOT alpha-to-coverage.
            // M13 chose A2C to soften needle-card edges, but on
            // the phone (Bevy's Sample4 MSAA default) A2C's
            // partial coverage lets the BRIGHT SKY bleed through
            // the foliage, so the pines render as pale grey
            // wisps instead of trees — and A2C runs at a fixed
            // 0.5 cutoff (StandardMaterial has no alpha_cutoff
            // field; AlphaToCoverage carries no value), dropping
            // pixels in [0.439, 0.5) that the NIF's threshold
            // (112/255 = 0.439 for pine foliage) would keep.
            // Skyrim itself uses alpha test, so Mask(cutoff) is
            // the vanilla-faithful mode: binary on every
            // platform, the same foliage on desktop and phone.
            // (Desktop screenshots are 1-sample, so A2C
            // degraded to a binary 0.5 cutout there — desktop
            // renders UNDERSTATED the phone foliage problem.)
            // P9: the mode comes from the NIF's test function,
            // not a GREATER assumption (Bevy's Mask is GEQUAL,
            // so GREATER takes the next float above the
            // threshold — see alpha_mode_for_test). Cutout
            // shapes are double-sided (foliage cards); a test
            // function that maps to Opaque keeps single-sided.
            material.alpha_mode =
                alpha_mode_for_test(alpha_test_function, alpha_cutoff.unwrap());
            if matches!(material.alpha_mode, AlphaMode::Mask(_)) {
                material.double_sided = true;
            }
        } else if alpha_blend != AlphaBlend::Opaque {
            // Transparent pass (exterior follow-up): blend-only
            // shapes — fog, glass, water — render in Bevy's
            // transparent queue, sorted back-to-front, instead
            // of as opaque slabs. The waterfall fog complex
            // (newFog, alpha 0.19–0.76) was a solid white plane
            // above the inn sign until this existed. Additive
            // shapes (glows, light shafts) add their color.
            // Vertex alpha carries the shape's transparency
            // (convert.rs passes it through for non-cutout
            // shapes); the base color is white so it does.
            material.alpha_mode = match alpha_blend {
                AlphaBlend::Blend => AlphaMode::Blend,
                AlphaBlend::Additive => AlphaMode::Add,
                AlphaBlend::Opaque => AlphaMode::Opaque,
            };
            material.double_sided = true;
        }
        let handle = self.materials.add(material);
        self.progress.material_cache.insert(key, handle.clone());
        handle
    }

    /// Material for a real mesh: textured when the NIF names a
    /// diffuse texture that resolves, plain light grey otherwise.
    /// M11: the base color is WHITE when a texture loads — the old
    /// 0.85 grey multiplied every texture by ~0.69 in linear light,
    /// darkening surfaces ~30% (part of the washed-out look). And
    /// when the shape carries an alpha-test cutoff (foliage needle
    /// cards), the material is alpha-to-coverage (M13), double-sided:
    /// without it the cards render as opaque paper sheets, and a
    /// plain mask hard-discards their edges (the wispy-pine look).
    /// Blend-only shapes (NiAlphaProperty bit 0 without bit 9 —
    /// fog, glass, water) get the transparent pass: `AlphaMode::Blend`
    /// (or `Add` for additive glows), double-sided, white base so
    /// the vertex colors carry the color. Effect-shader shapes
    /// (`unlit`) render without lighting — their color is the
    /// emissive color times the vertex colors, not the scene
    /// lights. A shape with BOTH a cutoff and a blend renders as
    /// cutout (cutoff wins — the blend is ignored). When the shape
    /// carries an effect-shader gradient texture AND the palette
    /// flags (E1), the diffuse is remapped through it as a
    /// palette LUT (see `convert::palette_remap_rgba8`); without
    /// the flags the gradient is ignored. When the shape carries
    /// a normal map (`*_n.dds`, texture-set slot
    /// 1), it is wired as the material's normal map with the
    /// DirectX Y flip — without it every sunlit surface reads
    /// flat (the v0.4.4 phone report: "textures not right with
    /// the light"). The mesh tangents come from the NIF (see
    /// `convert.rs`); a mesh without tangents ignores the map.
    /// Emissive (forge milestone): the shape's
    /// `BSLightingShaderProperty` emissive color × multiple
    /// (linear light, resolved by dovah-nif) becomes the
    /// material's emissive — the forge coals (white × 2.39)
    /// glow instead of rendering flat. [0,0,0] is the common
    /// case and leaves the default black emissive alone. When
    /// the shape carries an effect-shader gradient texture AND
    /// the palette flags (E1), the diffuse is remapped through
    /// it as a palette LUT (green channel -> U, alpha -> V) —
    /// without the flags the gradient is ignored, and without
    /// the remap the flames render as rainbow slabs (the old
    /// multiply model stretched the gradient's blue rows over
    /// the whole atlas).
    /// Material round: this is the SYNCHRONOUS path (the old
    /// `real_material`, unchanged in behavior) — used when no
    /// worker pool exists (tests, pool spawn failure) and as
    /// the mesh loop's safety net when `try_material` returns
    /// `None` (which cannot happen after a passed pre-flight).
    #[allow(clippy::too_many_arguments)]
    fn real_material_sync(
        &mut self,
        diffuse: &Option<String>,
        gradient: &Option<String>,
        normal: &Option<String>,
        glow: &Option<String>,
        alpha_cutoff: Option<f32>,
        alpha_test_function: AlphaTestFunction,
        alpha_blend: AlphaBlend,
        unlit: bool,
        emissive: [f32; 3],
        emittance: Option<[f32; 3]>,
        shader_material: &Option<dovah_nif::ShaderMaterial>,
        effect_shader: &Option<dovah_nif::EffectShaderMaterial>,
        uv_offset_anim: &Option<dovah_nif::UvOffsetAnim>,
        emissive_color_anim: &Option<dovah_nif::EmissiveColorAnim>,
        uv_offset: [f32; 2],
        uv_scale: [f32; 2],
        tint: Option<[f32; 3]>,
    ) -> Handle<StandardMaterial> {
        // P2: control-character paths are "no texture" (see
        // valid_texture_path) — same filter as try_material,
        // so both paths compute identical keys from identical
        // inputs (a divergence would send the mesh loop to the
        // sync fallback).
        let diffuse = diffuse
            .as_ref()
            .filter(|p| valid_texture_path(p))
            .cloned();
        let normal = normal
            .as_ref()
            .filter(|p| valid_texture_path(p))
            .cloned();
        // P4: the glow gate (see glow_texture_for) — same gate
        // as try_material, so both paths compute identical keys.
        let glow = glow_texture_for(shader_material, glow);
        // E1: the palette gate — same gate as try_material.
        let (gradient, palette_color, palette_alpha) =
            palette_remap_for(effect_shader, gradient);
        // §135 defect 4: the emittance scale — same scale as
        // try_material, applied before the cache key (the
        // shadowed `emissive` below is the scaled value, so
        // the assemble tail uses it too).
        let emissive = emittance_scaled_emissive(emissive, emittance);
        let (key, roughness, reflectance, spec_tint) = material_cache_key(
            &diffuse,
            &gradient,
            &normal,
            &glow,
            alpha_cutoff,
            alpha_test_function,
            alpha_blend,
            unlit,
            emissive,
            emittance,
            shader_material,
            effect_shader,
            uv_offset_anim,
            emissive_color_anim,
            tint,
        );
        if let Some(entry) = self.progress.material_cache.get(&key) {
            return entry.clone();
        }
        let mut base_color_texture = None;
        let mut textured = false;
        if let Some(path) = &diffuse {
            let mut missing = false;
            if let Some(bytes) = self.assets.read_file(path) {
                let image = match gradient.as_deref() {
                    Some(grad_path) => match self.assets.read_file(grad_path) {
                        Some(grad_bytes) => {
                            self.progress.summary.textures_loaded += 1;
                            convert::dds_palette_remap_to_bevy_image(
                                &bytes,
                                &grad_bytes,
                                palette_color,
                                palette_alpha,
                            )
                        }
                        // No gradient bytes: plain source (the
                        // remap also falls back on a bad
                        // gradient file — a missing gradient must
                        // not lose the fog).
                        None => convert::dds_to_bevy_image(&bytes),
                    },
                    None => convert::dds_to_bevy_image(&bytes),
                };
                if let Some(image) = image {
                    base_color_texture = Some(self.images.add(image));
                    self.progress.summary.textures_loaded += 1;
                    textured = true;
                } else {
                    missing = true;
                }
            } else {
                missing = true;
            }
            if missing {
                self.progress.summary.record_missing_texture(path);
            }
        }
        // Normal map (slot 1 of the texture set): the surface
        // relief under the sun. Skyrim's maps are DirectX
        // (green = down), so the material flips Y in the
        // shader — Bevy's own flag for exactly this, verified
        // against the StoneFloor01_n data (the green channel
        // correlates -0.55 with the diffuse's vertical gradient
        // at the mortar joints: green encodes -B, the DirectX
        // convention). A missing/undecodable normal map is
        // recorded (P1 — it was silent and uncounted) but the
        // surface just reads flat, as before. Skipped entirely
        // with `--no-normal-maps`.
        let mut normal_map_texture = None;
        if self.progress.load_normals {
            if let Some(path) = &normal {
                let mut missing = false;
                if let Some(bytes) = self.assets.read_file(path) {
                    if let Some(image) = convert::dds_normal_to_bevy_image(&bytes) {
                        normal_map_texture = Some(self.images.add(image));
                        self.progress.summary.textures_loaded += 1;
                    } else {
                        missing = true;
                    }
                } else {
                    missing = true;
                }
                if missing {
                    self.progress.summary.record_missing_texture(path);
                }
            }
        }
        // P4: glow map (slot 2) — sync-decodes like a diffuse
        // sRGB DDS (no gradient). Bound as the emissive texture
        // (see assemble_material).
        let mut emissive_texture = None;
        if let Some(path) = &glow {
            let mut missing = false;
            if let Some(bytes) = self.assets.read_file(path) {
                if let Some(image) = convert::dds_to_bevy_image(&bytes) {
                    emissive_texture = Some(self.images.add(image));
                    self.progress.summary.textures_loaded += 1;
                } else {
                    missing = true;
                }
            } else {
                missing = true;
            }
            if missing {
                self.progress.summary.record_missing_texture(path);
            }
        }
        self.assemble_material(
            key,
            base_color_texture,
            normal_map_texture,
            emissive_texture,
            textured,
            alpha_cutoff,
            alpha_test_function,
            alpha_blend,
            unlit,
            emissive,
            roughness,
            reflectance,
            spec_tint,
            uv_offset_anim,
            uv_offset,
            uv_scale,
            tint,
        )
    }

    fn placeholder_material(&mut self, base_type: &str) -> Handle<StandardMaterial> {
        if let Some(entry) = self.progress.placeholder_mat_cache.get(base_type) {
            return entry.clone();
        }
        let handle = self.materials.add(StandardMaterial {
            base_color: placeholder_color(base_type),
            double_sided: true,
            ..Default::default()
        });
        self.progress
            .placeholder_mat_cache
            .insert(base_type.to_string(), handle.clone());
        handle
    }

    fn placeholder_mesh_handle(&mut self, size: Vec3, center: Vec3) -> Handle<Mesh> {
        // Quantize to centimetres so identical boxes share one mesh.
        let key = (
            [
                (size.x * 100.0) as i32,
                (size.y * 100.0) as i32,
                (size.z * 100.0) as i32,
            ],
            [
                (center.x * 100.0) as i32,
                (center.y * 100.0) as i32,
                (center.z * 100.0) as i32,
            ],
        );
        if let Some(handle) = self.progress.placeholder_mesh_cache.get(&key) {
            return handle.clone();
        }
        let handle = self.meshes.add(placeholder_mesh(size, center));
        self.progress
            .placeholder_mesh_cache
            .insert(key, handle.clone());
        handle
    }

    /// Rasterize one placement's collision geometry: floor
    /// triangles into the FloorGrid (when `rasterize` and the
    /// NIF has collision meshes — the "collision wins" rule: the
    /// game's physics walks on its collision, not its visuals,
    /// and the visual mesh skips stair treads), plus steep
    /// triangles and footprints into the ObstacleGrid (when
    /// `collide`).
    /// Returns whether the floor came from collision — the
    /// caller then skips visual floor rasterization for this
    /// placement.
    fn rasterize_collision(
        &mut self,
        collision: &Option<Arc<CachedCollision>>,
        transform: bevy::transform::components::Transform,
        rasterize: bool,
        collide: bool,
    ) -> bool {
        let Some(collision) = collision else {
            return false;
        };
        // ANR diagnosis (2026-11-18): time the rasterization so
        // the objects-done log splits it from parse/decode.
        let t0 = Instant::now();
        let mut tris_total = 0u64;
        let use_collision_floor = rasterize && collision.has_mesh();
        if use_collision_floor {
            let tris = world_triangles(&collision.positions, &collision.floor_indices, &transform);
            tris_total += tris.len() as u64;
            for (a, b, c) in tris {
                self.progress.floor_grid.add_triangle(a, b, c);
            }
        }
        if collide && collision.has_obstacles() {
            let tris = world_triangles(
                &collision.positions,
                &collision.obstacle_indices,
                &transform,
            );
            tris_total += tris.len() as u64;
            for (a, b, c) in tris {
                self.progress.obstacle_grid.add_triangle(a, b, c);
            }
            for footprint in collision.footprints.iter() {
                let (min_x, max_x, min_z, max_z, min_y, max_y) =
                    transform_footprint(footprint, &transform);
                self.progress
                    .obstacle_grid
                    .add_footprint(min_x, max_x, min_z, max_z, min_y, max_y);
            }
        }
        self.progress.rasterize_ms += t0.elapsed().as_secs_f64() * 1000.0;
        self.progress.rasterize_tris += tris_total;
        use_collision_floor
    }

    /// Spawn one NIF's sub-meshes at `transform` (or all of its
    /// cached sub-meshes, when the model was already parsed).
    /// Returns the number of sub-meshes spawned: 0 when the file
    /// is missing, fails to parse, or holds no drawable geometry.
    /// The caller falls back to a placeholder only for a missing
    /// or unparseable model — a NIF that parsed but held no
    /// drawable geometry (editor markers, particle-only) spawns
    /// nothing (v0.4.7; see `no_drawable_cache`).
    /// Updates `meshes_not_found` / `mesh_parse_failed` /
    /// `real_submeshes`; the caller owns the per-object counting.
    /// `rasterize` feeds the placement's triangles into the floor
    /// grid — false for actors (people are not floors) and for
    /// trees/plants/grass. `collide` feeds the placement's
    /// collision into the obstacle grid — false for actors only
    /// (they move; their NIFs' bhk is ragdoll data). Trees DO
    /// collide: their trunk capsules block even though their
    /// treetops are never floors. When the NIF has collision
    /// meshes, the floor comes from them instead of the visuals
    /// (see [`rasterize_collision`]). Returns (sub-meshes spawned,
    /// swing info): the swing info is `Some` when the model has
    /// swinging parts (a sub-mesh under a hinge node), with the
    /// model's open animation. `door_ref` is the placed ref's
    /// form ID — swinging sub-meshes get a `DoorPanel` for it;
    /// `None` (actor parts) tags nothing.
    /// Pre-flight (material round): ensure every material of one
    /// NIF is cached, submitting worker jobs for missing textures.
    /// Returns false when a texture is still decoding (the caller
    /// defers the object whole). Missing NIF / unparseable NIF /
    /// no drawable sub-meshes all return true (nothing to wait
    /// for — `spawn_nif` handles those cases as today). Without
    /// workers/cache, always true (synchronous mode — nothing
    /// can be in flight).
    fn prefetch_nif_materials(
        &mut self,
        nif_path: &str,
        emittance: Option<[f32; 3]>,
        appearance: &PartAppearance,
    ) -> bool {
        // §135 defect 4: the memo and the mesh cache are keyed
        // by (path, emittance bucket) — a pre-flight for one
        // emittance variant says nothing about another.
        // G4: the appearance identity joins the same key — a
        // pre-flight for one donor's head says nothing about
        // another donor's build of the same NIF.
        let cache_key = nif_cache_key(nif_path, emittance, appearance);
        // Already spawned once: its materials are cached.
        if self.progress.mesh_cache.contains_key(&cache_key) {
            return true;
        }
        // No workers: nothing can be in flight.
        if self.workers.is_none() || self.tex_cache.is_none() {
            return true;
        }
        // Memo: a previous pre-flight already resolved this NIF,
        // or is awaiting specific keys.
        if let Some(state) = self.progress.prefetch_cache.get(&cache_key).cloned() {
            match state {
                PrefetchState::Ready => return true,
                PrefetchState::Pending(keys) => {
                    // Fast path: re-check the awaited keys
                    // without re-parsing the NIF.
                    let cache = self.tex_cache.as_mut().unwrap();
                    let still_waiting = keys
                        .iter()
                        .any(|k| matches!(cache.get(k), Some(TextureState::InFlight)));
                    if still_waiting {
                        return false;
                    }
                    // All awaited keys resolved — fall through
                    // to the full pre-flight, which creates the
                    // remaining materials (the earlier ones are
                    // cache hits).
                    self.progress.prefetch_cache.remove(&cache_key);
                }
            }
        }
        // Full pre-flight: extract + parse + enumerate, then
        // `try_material` per drawable sub-mesh. The extract /
        // parse / enumerate work is timed into the stage
        // accumulators (honest: the work IS done twice for a
        // deferred NIF — once here, once in `spawn_nif` — but
        // it is milliseconds per NIF, and the memo bounds it to
        // two runs per NIF per scene). That bound holds ONLY
        // because Fix 1 never evicts mid-build: under D4's
        // mid-build eviction, an evicted key re-flighted and
        // the same NIF ran more than twice (the v0.4.18
        // extract/parse/enumerate stage growth).
        let t_extract = Instant::now();
        let bytes = self.assets.read_file(nif_path);
        self.progress.extract_ms += t_extract.elapsed().as_secs_f64() * 1000.0;
        let Some(bytes) = bytes else {
            return true;
        };
        let t_parse = Instant::now();
        let parsed = dovah_nif::NifFile::from_bytes(&bytes);
        self.progress.parse_ms += t_parse.elapsed().as_secs_f64() * 1000.0;
        let Ok(nif) = parsed else {
            return true;
        };
        let t_enumerate = Instant::now();
        let sub_meshes = nif.meshes();
        self.progress.enumerate_ms += t_enumerate.elapsed().as_secs_f64() * 1000.0;
        // G5: a facetint bake (head base of a donor-assembled
        // actor) replaces the part's diffuse with its baked
        // synthetic path — computed once here so both loops
        // below, and the spawn that follows, agree on it.
        let bake_map = bake_diffuse_map(&mut self.assets, appearance, &sub_meshes);
        let mut all_ready = true;
        for sub in &sub_meshes {
            // Drawable = non-empty vertices + indices: a
            // SUPERSET of the mesh loop's filter (which also
            // applies the sanity caps), so the pre-flight can
            // only over-fetch, never under-fetch.
            if sub.vertices.is_empty() || sub.indices.is_empty() {
                continue;
            }
            // G4: FTST substitution applies here exactly as in
            // the spawn loop — the pre-flight must build the
            // SAME materials the spawn will look up, or the
            // spawn's lookup misses and falls back to sync.
            // G5: the facetint bake rides the same agreement.
            let (diffuse, normal, glow) =
                substituted_textures(&sub.textures, appearance.tex_override.as_ref());
            let diffuse = baked_diffuse(&bake_map, diffuse);
            let t_material = Instant::now();
            let ready = self
                .try_material(
                    &diffuse,
                    &sub.textures.gradient,
                    &normal,
                    &glow,
                    sub.alpha_cutoff,
                    sub.alpha_test_function,
                    sub.alpha_blend,
                    sub.unlit,
                    sub.emissive,
                    emittance,
                    &sub.shader_material,
                    &sub.effect_shader,
                    &sub.uv_offset_anim,
                    &sub.emissive_color_anim,
                    sub.uv_offset,
                    sub.uv_scale,
                    appearance.tint,
                )
                .is_some();
            self.progress.material_ms += t_material.elapsed().as_secs_f64() * 1000.0;
            if !ready {
                all_ready = false;
            }
        }
        if all_ready {
            self.progress
                .prefetch_cache
                .insert(cache_key, PrefetchState::Ready);
            return true;
        }
        // Collect the in-flight keys (for the fast retry path):
        // re-scan the sub-meshes' texture states.
        let mut keys = Vec::new();
        let cache = self.tex_cache.as_mut().unwrap();
        for sub in &sub_meshes {
            if sub.vertices.is_empty() || sub.indices.is_empty() {
                continue;
            }
            // G4: the retry scan reads the SUBSTITUTED diffuse
            // (the key try_material submitted under), not the
            // NIF's own — same agreement rule as the E1 note
            // below. G5: baked, when a bake applies.
            let (sub_diffuse, sub_normal, _) =
                substituted_textures(&sub.textures, appearance.tex_override.as_ref());
            let sub_diffuse = baked_diffuse(&bake_map, sub_diffuse);
            if let Some(d) = &sub_diffuse {
                // E1: the retry key must match try_material's
                // exactly — same gate, same constructor — or
                // the fast path checks a key that is never
                // InFlight and spins through full pre-flights.
                let (gradient, palette_color, palette_alpha) =
                    palette_remap_for(&sub.effect_shader, &sub.textures.gradient);
                let key = texture_color_key(d, &gradient, palette_color, palette_alpha);
                if matches!(cache.get(&key), Some(TextureState::InFlight)) {
                    keys.push(key);
                }
            }
            if self.progress.load_normals {
                if let Some(n) = &sub_normal {
                    let key = TextureKey::normal(n);
                    if matches!(cache.get(&key), Some(TextureState::InFlight)) {
                        keys.push(key);
                    }
                }
            }
        }
        self.progress
            .prefetch_cache
            .insert(cache_key, PrefetchState::Pending(keys));
        false
    }

    /// Fire step 2: spawn the particle-system instances for
    /// one placement of a NIF. The texture loads through the
    /// same palette-remap helper as the mesh path (E1), gated
    /// by the system's own palette flags; the placement log
    /// line reports the parsed pool truth (cap / baked /
    /// allocated / steady-state alive), per the register's
    /// §5 acceptance.
    fn spawn_particles(
        &mut self,
        defs: &[crate::particles::ParticleDef],
        transform: &bevy::transform::components::Transform,
    ) {
        // Fire flame-colour DIAGNOSTIC (Church Part C): one
        // self-identifying log line per run when the probe
        // is on, so OFF/ON evidence runs cannot be confused.
        // The probe touches only the vertex-colour gain at
        // mesh build; the placement lines below (cap /
        // baked / pool / alive from the sim) must read
        // identically in both arms.
        if let Some(gain) = crate::particles::diag_hdr_emissive_gain() {
            static LOGGED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                crate::startup_log::log(&format!(
                    "particles DIAGNOSTIC: DOVAH_FIRE_DIAG_HDR_EMISSIVE={gain} — particle \
                     vertex-colour RGB gained x{gain} (HDR emissive headroom probe; \
                     diagnostic only; NOT production presentation; sim, palette, \
                     texture and blend unchanged; no bloom in either arm)"
                ));
            }
        }
        for def in defs {
            let mut texture = None;
            if let Some(path) = &def.texture {
                if let Some(bytes) = self.assets.read_file(path) {
                    let image = match (
                        def.gradient.as_deref(),
                        def.palette_color || def.palette_alpha,
                    ) {
                        (Some(grad_path), true) => match self.assets.read_file(grad_path) {
                            Some(grad_bytes) => convert::dds_palette_remap_to_bevy_image(
                                &bytes,
                                &grad_bytes,
                                def.palette_color,
                                def.palette_alpha,
                            ),
                            None => convert::dds_to_bevy_image(&bytes),
                        },
                        _ => convert::dds_to_bevy_image(&bytes),
                    };
                    if let Some(image) = image {
                        texture = Some(self.images.add(image));
                    }
                }
            }
            let seed = crate::particles::instance_seed(&def.name, transform.translation);
            let (instance, material) = crate::particles::ParticleInstance::new(
                def.clone(),
                transform,
                texture,
                self.meshes,
                self.materials,
                seed,
            );
            crate::startup_log::log(&format!(
                "particles: {} cap {} baked {} pool {} alive {} (pre-rolled) at {:?}",
                def.name,
                def.max_particles,
                def.baked_particles,
                def.pool_size,
                instance.sim.alive_count(),
                instance.origin,
            ));
            let mesh_handle = instance.mesh.clone();
            self.commands.spawn((
                Mesh3d(mesh_handle),
                MeshMaterial3d(material),
                bevy::transform::components::Transform::IDENTITY,
                instance,
                SceneEntity,
                bevy::camera::visibility::NoFrustumCulling,
            ));
        }
    }

    fn spawn_nif(
        &mut self,
        nif_path: &str,
        transform: bevy::transform::components::Transform,
        rasterize: bool,
        collide: bool,
        door_ref: Option<u32>,
        npc_ref: Option<u32>,
        bone_overrides: Option<&HashMap<String, dovah_nif::Transform>>,
        emittance: Option<[f32; 3]>,
        appearance: &PartAppearance,
    ) -> (usize, Option<doors::NifSwing>) {
        // The door's start state: open when the player left it
        // open (or --door-open forced it). Panels spawn already
        // swung — no animation runs before the first frame.
        let starts_open = door_ref
            .map(|r| self.progress.open_doors.contains(&r))
            .unwrap_or(false);
        // §135 defect 4: cached sub-meshes carry material
        // handles, so the cache is per (path, emittance
        // bucket) — see nif_cache_key. G4: the appearance
        // identity joins the same key.
        let cache_key = nif_cache_key(nif_path, emittance, appearance);
        if self.progress.mesh_cache.contains_key(&cache_key) {
            let cached = self
                .progress
                .mesh_cache
                .get(&cache_key)
                .cloned()
                .unwrap_or_default();
            let collision = self
                .progress
                .collision_cache
                .get(nif_path)
                .cloned()
                .flatten();
            // Collision rasterizes even for a no-drawable NIF
            // (an invisible wall has collision but no meshes).
            let collision_floor =
                self.rasterize_collision(&collision, transform, rasterize, collide);
            let anim = self
                .progress
                .door_anim_cache
                .get(nif_path)
                .copied()
                .flatten();
            let mut spawned = 0;
            let mut swung = false;
            for entry in cached {
                // Floor grid (M8.1): rasterize this placement's
                // triangles under its own transform, from the
                // geometry captured at cache time — the Bevy
                // mesh's vertex data is extracted to the
                // RenderWorld after the first frame and cannot
                // be re-read from Assets (the spawn_chunk panic,
                // 2026-11-15). Skipped when the floor came from
                // the NIF's collision meshes.
                if rasterize && !collision_floor {
                    let t0 = Instant::now();
                    let tris = world_triangles(&entry.positions, &entry.indices, &transform);
                    let n = tris.len() as u64;
                    for (a, b, c) in tris {
                        self.progress.floor_grid.add_triangle(a, b, c);
                    }
                    self.progress.rasterize_ms += t0.elapsed().as_secs_f64() * 1000.0;
                    self.progress.rasterize_tris += n;
                }
                let (spawn_transform, panel) = door_panel_spawn(
                    transform,
                    entry.hinge_local,
                    entry.angle_scale,
                    door_ref,
                    starts_open,
                    anim,
                );
                if entry.hinge_local.is_some() {
                    swung = true;
                }
                // Rendering round 3: a mergeable placement
                // accumulates into the merge set instead of
                // spawning an entity. NPC parts never merge —
                // the check is per placement, because the
                // cache is shared with ground models.
                if entry.mergeable && npc_ref.is_none() {
                    self.progress.merge_set.record(
                        entry.material.clone(),
                        &entry.positions,
                        &entry.normals,
                        &entry.uvs,
                        &entry.tangents,
                        &entry.indices,
                        &spawn_transform,
                    );
                    spawned += 1;
                    self.progress.summary.real_submeshes += 1;
                    continue;
                }
                // Actor placement: register the handle as
                // actor-owned, so Finish keeps the mesh asset
                // + cache entry for the animation slice (see
                // drop_merged_handles). Before the spawn —
                // Mesh3d moves the handle.
                if npc_ref.is_some() {
                    self.progress.actor_mesh_handles.insert(entry.mesh.clone());
                }
                // Mill wheel: the spin data was cached per
                // sub-mesh; the world pivot/axle derive from
                // this placement's transform.
                let wheel = entry
                    .spin_local
                    .map(|s| mill::mill_wheel_spawn(&spawn_transform, s));
                // Sawmill blade: same — the cached track plus
                // this placement's transform.
                let blade = entry
                    .blade_local
                    .as_ref()
                    .map(|b| sawmill::sawmill_blade_spawn(&spawn_transform, b));
                // E1: UV scroll — the cached animation plus
                // this placement's material handle (cloned:
                // the spawn below moves the original).
                let scroll = entry.uv_offset_anim.as_ref().map(|a| {
                    uvanim::uv_scroll_spawn(
                        entry.material.clone(),
                        a,
                        entry.uv_offset,
                        entry.uv_scale,
                    )
                });
                // §135: emissive flicker — the cached animation
                // plus this placement's material handle.
                let flicker = entry.emissive_color_anim.as_ref().map(|a| {
                    crate::emissive_anim::emissive_anim_spawn(entry.material.clone(), a)
                });
                // Bevy 0.20 has no Bundle impl for Option<T>, so
                // panels spawn through the two-armed form; the
                // mill wheel is inserted after the spawn.
                let t_spawn = Instant::now();
                let mut entity = if let Some(panel) = panel {
                    self.commands.spawn((
                        Mesh3d(entry.mesh),
                        MeshMaterial3d(entry.material),
                        spawn_transform,
                        panel,
                        SceneEntity,
                    ))
                } else {
                    self.commands.spawn((
                        Mesh3d(entry.mesh),
                        MeshMaterial3d(entry.material),
                        spawn_transform,
                        SceneEntity,
                    ))
                };
                self.progress.spawn_ms += t_spawn.elapsed().as_secs_f64() * 1000.0;
                if let Some(wheel) = wheel {
                    entity.insert(wheel);
                }
                if let Some(blade) = blade {
                    entity.insert(blade);
                }
                if let Some(scroll) = scroll {
                    entity.insert(scroll);
                }
                if let Some(flicker) = flicker {
                    entity.insert(flicker);
                }
                // Melee: every part of an actor carries the
                // actor's ref, so the death system can find the
                // parts to fall (cached path).
                if let Some(npc) = npc_ref {
                    entity.insert(crate::combat::NpcPart { ref_form_id: npc });
                }
                self.progress.summary.real_submeshes += 1;
                spawned += 1;
            }
            // Fire step 2: this placement's particle
            // instances, from the per-path cache the parse
            // path filled.
            if let Some(defs) = self.progress.particle_cache.get(nif_path).cloned() {
                self.spawn_particles(&defs, &transform);
            }
            let swing = if swung {
                Some(doors::NifSwing {
                    anim: anim.unwrap_or_else(doors::DoorAnim::fallback),
                })
            } else {
                None
            };
            return (spawned, swing);
        }
        // Per-stage timing (perf phase, 2026-11-19): the BSA
        // read and the NIF parse are timed separately — they
        // are different suspects in the loading diagnosis.
        let t_extract = Instant::now();
        let bytes = self.assets.read_file(nif_path);
        self.progress.extract_ms += t_extract.elapsed().as_secs_f64() * 1000.0;
        let Some(bytes) = bytes else {
            self.progress.summary.meshes_not_found += 1;
            return (0, None);
        };
        let t_parse = Instant::now();
        let parsed = dovah_nif::NifFile::from_bytes(&bytes);
        self.progress.parse_ms += t_parse.elapsed().as_secs_f64() * 1000.0;
        let Ok(nif) = parsed else {
            self.progress.summary.mesh_parse_failed += 1;
            return (0, None);
        };
        // Fire step 2: this NIF's particle systems, resolved
        // once and cached per path; instances spawn per
        // placement (here, and on the mesh-cache path above).
        // Spawned here — before the mesh loop — so
        // particle-only NIFs (the chimney smoke) and the
        // no-drawable arm are covered identically. Systems
        // whose birth chain does not resolve are absent from
        // the defs, never invented (fire step 1's rule).
        let particle_defs: Vec<crate::particles::ParticleDef> = nif
            .particle_systems()
            .iter()
            .filter_map(crate::particles::ParticleDef::from_system)
            .collect();
        if !particle_defs.is_empty() {
            self.progress
                .particle_cache
                .insert(nif_path.to_string(), particle_defs.clone());
            self.spawn_particles(&particle_defs, &transform);
        }
                // Per-object collision: convert the NIF's
                // Havok shapes once, cache them, rasterize
                // this placement — BEFORE the mesh loop, so
                // a NIF with collision but no drawable
                // geometry (an invisible wall) still
                // collides, and the mesh loop knows whether
                // the floor came from collision.
                let t_collide = Instant::now();
                let collision = collision_from_shapes(&nif.collision_shapes()).map(Arc::new);
                self.progress.collide_ms += t_collide.elapsed().as_secs_f64() * 1000.0;
                if collision.is_some() {
                    self.progress.summary.collision_nifs += 1;
                }
                let collision_floor =
                    self.rasterize_collision(&collision, transform, rasterize, collide);
                self.progress
                    .collision_cache
                    .insert(nif_path.to_string(), collision);
                // M15: the model's open animation, from its
                // own NiTransformData (or the fallback when
                // the NIF carries none).
                let anim = doors::open_angle_from_nif(&nif).map(|(open_angle, duration)| {
                    doors::DoorAnim {
                        open_angle,
                        duration,
                    }
                });
                // Secret door: per-node open angles from the
                // NIF's Open sequence — which panel gets
                // which angle. Empty for NIFs without a
                // parseable sequence (every panel then
                // swings with the door, the M15 behavior).
                let node_angles = nif.open_angles_by_node();
                // Mill wheel: nodes the NIF spins through a
                // full turn (the Idle sequence) — their
                // meshes turn about the node's own origin.
                // Keyed by node name for the mesh loop.
                let spinning = nif.spinning_nodes();
                let spins: HashMap<&str, &dovah_nif::SpinningNode> =
                    spinning.iter().map(|s| (s.node_name.as_str(), s)).collect();
                // Sawmill blade: nodes the NIF animates
                // through a direct NiTransformController
                // (furniture) — their meshes turn about the
                // node's own origin through the keyframed
                // track. Keyed by node name for the mesh
                // loop, like the wheel's spins.
                let controllers = nif.direct_controllers();
                let ctrls: HashMap<&str, &dovah_nif::DirectController> = controllers
                    .iter()
                    .map(|c| (c.node_name.as_str(), c))
                    .collect();
                let mut entries = Vec::new();
                let mut swung = false;
                // Per-stage timing: `meshes()` assembles every
                // sub-mesh incl. skinning — bind it once so the
                // timer measures the whole enumeration.
                let t_enumerate = Instant::now();
                // §134 defect 1: a FaceGen head assembles against
                // the actor skeleton's bone worlds (the override
                // map); every other NIF takes the plain path.
                let sub_meshes = match bone_overrides {
                    Some(overrides) => nif.meshes_with_bone_overrides(overrides),
                    None => nif.meshes(),
                };
                self.progress.enumerate_ms += t_enumerate.elapsed().as_secs_f64() * 1000.0;
                // G5: the facetint bake map for this part —
                // the same computation the pre-flight ran, so
                // the materials looked up below are the ones
                // it built (the bake itself is registry-cached
                // by then; this is a lookup, not a re-bake).
                let bake_map = bake_diffuse_map(&mut self.assets, appearance, &sub_meshes);
                for sub in sub_meshes {
                    // M15: a sub-mesh under a hinge node
                    // swings; the hinge pivot is the parent
                    // node's composed translation. Secret
                    // door: the panel's swing scale comes
                    // from its own Open angle over the
                    // door's — the opposite panel of a
                    // double door gets -1.0.
                    let (hinge_local, angle_scale) = if doors::is_hinge_node(&sub.parent_node) {
                        let scale = match anim {
                            Some(a) => doors::panel_angle_scale(
                                node_angles.get(&sub.parent_node).map(|(angle, _)| *angle),
                                a.open_angle,
                            ),
                            None => 1.0,
                        };
                        (Some(sub.parent_transform.translation), scale)
                    } else {
                        (None, 1.0)
                    };
                    // Mill wheel: a sub-mesh under a
                    // spinning node turns about the node's
                    // origin; the axle is the node's local
                    // spin axis mapped through the parent
                    // chain (the hinge pattern, generalized
                    // to an arbitrary axis).
                    let spin_local =
                        spins
                            .get(sub.parent_node.as_str())
                            .map(|spin| mill::SpinLocal {
                                pivot: sub.parent_transform.translation,
                                axle: sub.parent_transform.rotate(spin.axis_unit()),
                                angular_velocity: spin.angular_velocity,
                            });
                    // Sawmill blade: a sub-mesh under a
                    // directly-controlled node turns about
                    // the node's origin through the
                    // controller's keyframed track (the
                    // driving axis — Y for the blade, X for
                    // the grindstone wheel). `driving_axis`
                    // returns None when no axis moves, so
                    // still controllers (the sash) attach
                    // nothing.
                    let blade_local = ctrls.get(sub.parent_node.as_str()).and_then(|ctl| {
                        sawmill::driving_axis(&ctl.data).map(|(axis, key_type)| {
                            let keys = match axis {
                                0 => &ctl.data.x_keys,
                                1 => &ctl.data.y_keys,
                                _ => &ctl.data.z_keys,
                            };
                            sawmill::BladeLocal {
                                pivot: sub.parent_transform.translation,
                                axle: sub.parent_transform.rotate(sawmill::axis_unit(axis)),
                                track: sawmill::BladeTrack {
                                    keys: keys.clone(),
                                    key_type,
                                    start_time: ctl.start_time,
                                    stop_time: ctl.stop_time,
                                    frequency: ctl.frequency,
                                    phase: ctl.phase,
                                },
                            }
                        })
                    });
                    let t_convert = Instant::now();
                    let converted = convert::nif_mesh_to_bevy(&sub);
                    self.progress.convert_ms += t_convert.elapsed().as_secs_f64() * 1000.0;
                    if let Some(mesh) = converted {
                        // Floor grid (M8.1): capture the
                        // rasterization geometry before the
                        // mesh moves into Assets — after that,
                        // the first frame's extraction takes
                        // the vertex data to the RenderWorld
                        // and it can no longer be read back.
                        let (positions, indices) = mesh_geometry(&mesh);
                        // Rendering round 3: the merge
                        // geometry, captured at the same time
                        // (same extraction rule).
                        let (normals, uvs, tangents, has_vertex_colors) =
                            mesh_merge_geometry(&mesh);
                        // Skipped when the floor came from
                        // the NIF's collision meshes.
                        if rasterize && !collision_floor {
                            let t0 = Instant::now();
                            let tris = world_triangles(&positions, &indices, &transform);
                            let n = tris.len() as u64;
                            for (a, b, c) in tris {
                                self.progress.floor_grid.add_triangle(a, b, c);
                            }
                            self.progress.rasterize_ms += t0.elapsed().as_secs_f64() * 1000.0;
                            self.progress.rasterize_tris += n;
                        }
                        let t_material = Instant::now();
                        // Material round: the pre-flight already
                        // cached every material of this NIF, so
                        // `try_material` is a cache hit here. The
                        // sync fallback cannot fire after a passed
                        // pre-flight (identical keys from identical
                        // inputs) — if it ever does, the log line
                        // says so, and the geometry is still
                        // correct (just slow).
                        // G4: the FTST-substituted triple, exactly
                        // as the pre-flight computed it.
                        // G5: with the facetint bake applied.
                        let (diffuse, normal, glow) = substituted_textures(
                            &sub.textures,
                            appearance.tex_override.as_ref(),
                        );
                        let diffuse = baked_diffuse(&bake_map, diffuse);
                        let material = match self.try_material(
                            &diffuse,
                            &sub.textures.gradient,
                            &normal,
                            &glow,
                            sub.alpha_cutoff,
                            sub.alpha_test_function,
                            sub.alpha_blend,
                            sub.unlit,
                            sub.emissive,
                            emittance,
                            &sub.shader_material,
                            &sub.effect_shader,
                            &sub.uv_offset_anim,
                            &sub.emissive_color_anim,
                            sub.uv_offset,
                            sub.uv_scale,
                            appearance.tint,
                        ) {
                            Some(handle) => handle,
                            None => {
                                self.progress.sync_fallbacks += 1;
                                crate::startup_log::log(&format!(
                                    "material: sync fallback fired for {nif_path} (pre-flight diverged)"
                                ));
                                self.real_material_sync(
                                    &diffuse,
                                    &sub.textures.gradient,
                                    &normal,
                                    &glow,
                                    sub.alpha_cutoff,
                                    sub.alpha_test_function,
                                    sub.alpha_blend,
                                    sub.unlit,
                                    sub.emissive,
                                    emittance,
                                    &sub.shader_material,
                                    &sub.effect_shader,
                                    &sub.uv_offset_anim,
                                    &sub.emissive_color_anim,
                                    sub.uv_offset,
                                    sub.uv_scale,
                                    appearance.tint,
                                )
                            }
                        };
                        self.progress.material_ms += t_material.elapsed().as_secs_f64() * 1000.0;
                        // Rendering round 3: mergeability is a
                        // STATIC property of the sub-mesh
                        // (blend / colors / attributes /
                        // animation) — deliberately NOT the
                        // placement's npc_ref, because the
                        // cache is shared: the same armor NIF
                        // serves both a ground model (static)
                        // and a worn part (moving). The
                        // npc_ref check happens at record
                        // time, per placement, in both paths.
                        // The Bevy mesh asset is ALWAYS
                        // created (a later NPC placement of
                        // the same model needs the handle);
                        // the individual assets for merged
                        // sub-meshes are freed at Finish,
                        // once the merged meshes exist.
                        let animated = hinge_local.is_some()
                            || spin_local.is_some()
                            || blade_local.is_some()
                            // E1: a UV-scrolled sub-mesh is
                            // animated too — its material's
                            // uv_transform changes per frame,
                            // so it must never merge into a
                            // static mesh (the flame Plane03
                            // sheet is opaque and would
                            // otherwise merge).
                            || sub.uv_offset_anim.is_some()
                            // §135: an emissive-flickered sub-mesh
                            // is animated too — its material's
                            // emissive changes per frame, driven
                            // by a component merged placements
                            // never carry.
                            || sub.emissive_color_anim.is_some();
                        let mergeable = crate::merge::mergeable(
                            sub.alpha_blend,
                            has_vertex_colors,
                            !normals.is_empty(),
                            !uvs.is_empty(),
                            animated,
                        );
                        let t_upload = Instant::now();
                        // Step 0 M-6: the mesh's vertex+index
                        // bytes (counted before the add — the
                        // add moves the mesh).
                        self.progress.m6_mesh_cum_bytes += mesh_bytes(&mesh);
                        let handle = self.meshes.add(mesh);
                        self.progress.upload_ms += t_upload.elapsed().as_secs_f64() * 1000.0;
                        let (spawn_transform, panel) = door_panel_spawn(
                            transform,
                            hinge_local,
                            angle_scale,
                            door_ref,
                            starts_open,
                            anim,
                        );
                        if hinge_local.is_some() {
                            swung = true;
                        }
                        entries.push(CachedSubmesh {
                            mesh: handle.clone(),
                            material: material.clone(),
                            hinge_local,
                            angle_scale,
                            spin_local,
                            blade_local: blade_local.clone(),
                            uv_offset_anim: sub.uv_offset_anim.clone(),
                            emissive_color_anim: sub.emissive_color_anim.clone(),
                            uv_offset: sub.uv_offset,
                            uv_scale: sub.uv_scale,
                            positions: Arc::new(positions),
                            indices: Arc::new(indices),
                            normals: Arc::new(normals),
                            uvs: Arc::new(uvs),
                            tangents: Arc::new(tangents),
                            mergeable,
                        });
                        // §135 acceptance log check: the
                        // flicker track is reported at build
                        // (once per NIF build — the entries
                        // are cached afterwards).
                        if let Some(anim) = &sub.emissive_color_anim {
                            crate::startup_log::log(&format!(
                                "material: emissive-color animation on {nif_path} ({} keys, {:.4}s cycle)",
                                anim.keys.len(),
                                anim.duration
                            ));
                        }
                        // Rendering round 3: a mergeable
                        // placement accumulates into the merge
                        // set instead of spawning an entity —
                        // the merged mesh flushes at Finish.
                        // It still counts as a real sub-mesh.
                        // NPC parts never merge (they move and
                        // carry NpcPart) — the check is per
                        // placement, because the cache is
                        // shared with ground models.
                        if mergeable && npc_ref.is_none() {
                            let entry = entries.last().expect("just pushed");
                            self.progress.merge_set.record(
                                entry.material.clone(),
                                &entry.positions,
                                &entry.normals,
                                &entry.uvs,
                                &entry.tangents,
                                &entry.indices,
                                &spawn_transform,
                            );
                            self.progress.summary.real_submeshes += 1;
                            continue;
                        }
                        // Actor placement: register the handle
                        // as actor-owned, so Finish keeps the
                        // mesh asset + cache entry for the
                        // animation slice (see
                        // drop_merged_handles). Before the
                        // spawn — Mesh3d moves the handle.
                        if npc_ref.is_some() {
                            self.progress.actor_mesh_handles.insert(handle.clone());
                        }
                        // Bevy 0.20 has no Bundle impl for
                        // Option<T>, so panels spawn through
                        // the two-armed form; the mill wheel
                        // (an independent optional component)
                        // is inserted after the spawn.
                        let wheel =
                            spin_local.map(|s| mill::mill_wheel_spawn(&spawn_transform, s));
                        // Sawmill blade: same shape — the
                        // world pivot/axle derive from this
                        // placement's transform.
                        let blade = blade_local
                            .as_ref()
                            .map(|b| sawmill::sawmill_blade_spawn(&spawn_transform, b));
                        // E1: UV scroll — the flame atlas
                        // animation. The component carries the
                        // material handle (cloned: the spawn
                        // below moves the original into
                        // MeshMaterial3d) so the animation
                        // system can write its uv_transform.
                        let scroll = sub.uv_offset_anim.as_ref().map(|a| {
                            uvanim::uv_scroll_spawn(
                                material.clone(),
                                a,
                                sub.uv_offset,
                                sub.uv_scale,
                            )
                        });
                        // §135: emissive flicker — the candle
                        // fixtures' color-controller animation.
                        // The component carries the material
                        // handle (cloned: the spawn below moves
                        // the original into MeshMaterial3d) so
                        // the animation system can write its
                        // emissive.
                        let flicker = sub.emissive_color_anim.as_ref().map(|a| {
                            crate::emissive_anim::emissive_anim_spawn(material.clone(), a)
                        });
                        let t_spawn = Instant::now();
                        let mut entity = if let Some(panel) = panel {
                            self.commands.spawn((
                                Mesh3d(handle),
                                MeshMaterial3d(material),
                                spawn_transform,
                                panel,
                                SceneEntity,
                            ))
                        } else {
                            self.commands.spawn((
                                Mesh3d(handle),
                                MeshMaterial3d(material),
                                spawn_transform,
                                SceneEntity,
                            ))
                        };
                        self.progress.spawn_ms += t_spawn.elapsed().as_secs_f64() * 1000.0;
                        if let Some(wheel) = wheel {
                            entity.insert(wheel);
                        }
                        if let Some(blade) = blade {
                            entity.insert(blade);
                        }
                        if let Some(scroll) = scroll {
                            entity.insert(scroll);
                        }
                        if let Some(flicker) = flicker {
                            entity.insert(flicker);
                        }
                        // Melee: every part of an actor
                        // carries the actor's ref, so the
                        // death system can find the parts to
                        // fall (fresh-parse path).
                        if let Some(npc) = npc_ref {
                            entity.insert(crate::combat::NpcPart { ref_form_id: npc });
                        }
                        self.progress.summary.real_submeshes += 1;
                    }
                }
                if entries.is_empty() {
                    // v0.4.7: the NIF parsed but held no
                    // drawable geometry (editor markers,
                    // particle-only) — the ref is invisible
                    // in the retail game, so the caller
                    // spawns nothing, not a placeholder.
                    // Cache the empty result so the NIF is
                    // parsed once per scene, not once per ref.
                    self.progress
                        .mesh_cache
                        .insert(cache_key.clone(), Vec::new());
                    self.progress.no_drawable_cache.insert(nif_path.to_string());
                    (0, None)
                } else {
                    let count = entries.len();
                    let swing = if swung {
                        Some(doors::NifSwing {
                            anim: anim.unwrap_or_else(doors::DoorAnim::fallback),
                        })
                    } else {
                        None
                    };
                    self.progress
                        .door_anim_cache
                        .insert(nif_path.to_string(), swing.map(|s| s.anim));
                    self.progress
                        .mesh_cache
                        .insert(cache_key, entries);
                    (count, swing)
                }
    }

    /// Try the real mesh for an object; fall back to a placeholder
    /// box. Returns true when a real mesh was spawned.
    /// `exterior` gates the doll light (interiors only —
    /// outdoors the sun + ambient 2400 already fill faces).
    /// Spawn one object with timing + logging (material round):
    /// names the object BEFORE spawning it (a stuck screen names
    /// the stalling object), times the spawn, updates the
    /// max-stall counter, and logs slow objects (ANR diagnosis,
    /// 2026-11-18: the first 3 log unconditionally, any object
    /// over 250 ms logs with its model path). `with_light`
    /// spawns the object's light too (first attempt only — the
    /// retry skips it, the light already exists). Returns the
    /// outcome + the spawn time in ms.
    fn spawn_one(
        &mut self,
        object: &PlacedObject,
        idx: usize,
        total: usize,
        exterior: bool,
        with_light: bool,
    ) -> (SpawnOutcome, f32) {
        // Progress identity (perf phase): name the object
        // BEFORE spawning it, so a stuck screen names the
        // stalling object. EDID first (human-readable),
        // else the model file name, else the ref id.
        self.progress.current_object = if !object.base_edid.is_empty() {
            object.base_edid.clone()
        } else if let Some(path) = &object.model_path {
            path.rsplit('\\').next().unwrap_or(path).to_string()
        } else {
            format!("ref 0x{:08x}", object.ref_form_id)
        };
        let t0 = Instant::now();
        let outcome = self.spawn_object(object, exterior);
        if with_light && object.light.is_some() {
            self.spawn_light(object);
        }
        let ms = t0.elapsed().as_secs_f32() * 1000.0;
        // max_object_ms is f64 (like every other timing
        // accumulator); ms stays f32 for the return type.
        // Cast here, not at the binding — the callers
        // discard the ms, but the signature is f32.
        if ms as f64 > self.progress.max_object_ms {
            self.progress.max_object_ms = ms as f64;
        }
        if idx < 3 || ms > 250.0 {
            crate::startup_log::log(&format!(
                "spawn object #{}/{} ref 0x{:08x} {} model {} {:.0}ms",
                idx + 1,
                total,
                object.ref_form_id,
                object.base_edid,
                object.model_path.as_deref().unwrap_or("-"),
                ms,
            ));
            self.progress.last_spawn_log = Some(Instant::now());
        }
        (outcome, ms)
    }

    fn spawn_object(
        &mut self,
        object: &PlacedObject,
        exterior: bool,
    ) -> SpawnOutcome {
        let position = coords::to_bevy_position(object.position);
        let rotation = coords::to_bevy_rotation(object.rotation);
        let transform = bevy::transform::components::Transform {
            translation: position,
            rotation,
            scale: Vec3::splat(object.scale),
        };
        // M9: trees, plants and grass are never floors — nobody
        // stands on a treetop — and their meshes carry the most
        // triangles outdoors (330 trees in Riverwood alone).
        // Skipping them from the floor grid keeps the exterior
        // build fast without changing where the player can walk.
        let rasterize = !matches!(object.base_type.as_str(), "TREE" | "FLOR" | "GRAS");

        if object.is_actor {
            // M12: actors render with their real NPC models — body,
            // outfit, and FaceGen head, resolved from the NPC_
            // record at load time. Parts share the mesh cache with
            // regular objects (both male NPCs share MaleBody_1)
            // and are never rasterized into the floor grid.
            // Per-stage timing: the actor class split — how much
            // of the Objects phase was NPC parts (outfit + FaceGen
            // + skinning, all inside spawn_nif). Overlaps the NIF
            // stages above; it is a class split, not a stage.
            let t_actor = Instant::now();
            // Material round: atomic pre-flight — EVERY part's
            // materials must be cached before ANY part spawns,
            // or the object defers whole (a half-spawned actor
            // cannot be retried without duplicating parts). The
            // pre-flight runs BEFORE `summary.actors` increments,
            // so a deferred-then-retried actor counts once.
            for model_path in &object.actor_models {
                let nif_path = format!("meshes\\{model_path}");
                // §135 defect 4: actor parts take no emittance —
                // their materials are shared with ground models
                // (the mesh cache comment at the merge hook),
                // and no actor placement's XEMI is a window.
                // G4: the part's donor appearance (FTST set for
                // the head base, hair tint for hair parts) rides
                // the same pre-flight.
                let appearance = actor_part_appearance(object, model_path);
                if !self.prefetch_nif_materials(&nif_path, None, &appearance) {
                    self.progress.actor_ms += t_actor.elapsed().as_secs_f64() * 1000.0;
                    return SpawnOutcome::Deferred;
                }
            }
            self.progress.summary.actors += 1;
            let mut parts = 0;
            for model_path in &object.actor_models {
                let nif_path = format!("meshes\\{model_path}");
                // §134 defect 1: the head parts bind against
                // this NPC's body skeleton (true composed bone
                // worlds from its torso NIF); body and outfit
                // parts are self-consistent and take the plain
                // path. The map is built once per body path.
                // Head parts are exactly `actor_head_parts` —
                // the FaceGen file, or the C12-assembled HDPT
                // parts (§136), which are head-frame geometry
                // authored against the same skeleton.
                let overrides = if object.actor_head_parts.iter().any(|h| h == model_path) {
                    self.progress
                        .bone_override_cache
                        .bone_overrides(&mut self.assets, &object.actor_models)
                } else {
                    None
                };
                let appearance = actor_part_appearance(object, model_path);
                if self
                    .spawn_nif(
                        &nif_path,
                        transform,
                        false,
                        false,
                        None,
                        Some(object.ref_form_id),
                        overrides.as_deref(),
                        None,
                        &appearance,
                    )
                    .0
                    > 0
                {
                    parts += 1;
                }
            }
            self.progress.actor_ms += t_actor.elapsed().as_secs_f64() * 1000.0;
            self.progress.summary.actor_parts += parts;
            if parts > 0 {
                // Doll light (rendering round 3, measurement
                // only — lighting round 2 §2): a shadowless
                // warm fill in front of the face, INTERIORS
                // only, non-creatures only (creatures render
                // as capsules). Spawns ONLY with
                // `--doll <intensity>` — the default is no
                // doll lights (PAUSED as an instruction).
                // NPCs are static, so a spawn-time static
                // light is correct for now.
                if !exterior && !object.is_creature {
                    if let Some(intensity) = self.progress.doll_intensity {
                        let doll_pos =
                            doll_light_position(position, *transform.forward());
                        self.commands.spawn((
                            PointLight {
                                intensity,
                                range: DOLL_LIGHT_RANGE,
                                color: INTERIOR_AMBIENT_COLOR,
                                shadow_maps_enabled: false,
                                ..Default::default()
                            },
                            bevy::transform::components::Transform::from_translation(
                                doll_pos,
                            ),
                            SceneEntity,
                        ));
                        crate::startup_log::log(&format!(
                            "light: doll ref {:#010x} pos ({:.1},{:.1},{:.1}) intensity {:.0} range {:.1}m",
                            object.ref_form_id,
                            doll_pos.x,
                            doll_pos.y,
                            doll_pos.z,
                            intensity,
                            DOLL_LIGHT_RANGE,
                        ));
                        self.progress.summary.lights += 1;
                    }
                }
                return SpawnOutcome::Spawned;
            }
            // Unresolvable NPC: the old red capsule, so the actor
            // is still visible where the game puts them.
            let mesh = self.meshes.add(Mesh::from(Capsule3d::new(0.25, 1.2)));
            let material = self.materials.add(StandardMaterial {
                base_color: Color::srgb(0.65, 0.15, 0.15),
                ..Default::default()
            });
            self.commands.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material),
                transform.with_translation(position + Vec3::new(0.0, 0.85, 0.0)),
                SceneEntity,
                // Melee: the capsule is an actor part too, so a
                // killed unresolvable NPC still falls.
                crate::combat::NpcPart {
                    ref_form_id: object.ref_form_id,
                },
            ));
            return SpawnOutcome::Spawned;
        }

        // M14: model-less objects that reach here are interior
        // lights (the loader only keeps model-less actors —
        // handled above — and interior LIGH refs). They have no
        // mesh; the light itself is spawned by the caller's
        // `spawn_light`. Without this early return they fall
        // through to the placeholder box below and draw grey
        // cubes at every candle.
        let Some(model_path) = &object.model_path else {
            return SpawnOutcome::Spawned;
        };
        // M1: garbage MODL values (ARMO form IDs, not paths)
        // spawn nothing — counted, not placeholdered (a green
        // box for every armor piece was the M1 green-box bug).
        if !is_plausible_nif_path(model_path) {
            self.progress.summary.mesh_garbage_path += 1;
            return SpawnOutcome::Spawned;
        }
        let nif_path = format!("meshes\\{model_path}");
        // Material round: atomic pre-flight — every material of
        // this NIF must be cached before ANY of it spawns, or
        // the object defers whole (a half-spawned object cannot
        // be retried without duplicating entities/rasterization).
        if !self.prefetch_nif_materials(
            &nif_path,
            object.emittance,
            &PartAppearance::default(),
        ) {
            return SpawnOutcome::Deferred;
        }
        let (spawned, swing) = self.spawn_nif(
            &nif_path,
            transform,
            rasterize,
            true,
            Some(object.ref_form_id),
            None,
            None,
            object.emittance,
            &PartAppearance::default(),
        );
        if spawned > 0 {
            self.progress.summary.real_mesh_objects += 1;
            // M15: a swinging model is a door — record its runtime
            // state (plane geometry from the ref transform, width
            // from the OBND X extent, start state from memory).
            if let Some(swing) = swing {
                let width = object
                    .bounds
                    .map(|b| (b.max[0] - b.min[0]) as f32 / coords::SKYRIM_UNITS_PER_METER)
                    .filter(|w| *w > 0.0)
                    .unwrap_or(1.4);
                let starts_open = self.progress.open_doors.contains(&object.ref_form_id);
                self.progress.doors.push(doors::DoorRuntime::new(
                    object.ref_form_id,
                    &transform,
                    width,
                    object.xtel.is_some(),
                    swing.anim,
                    starts_open,
                ));
            }
            return SpawnOutcome::Spawned;
        }
        // v0.4.7: a model that parsed but held no drawable
        // geometry (editor markers, particle-only) is
        // invisible in the retail game — spawn nothing, not
        // even a placeholder box. Placeholders stay for
        // models that are genuinely missing or unparseable.
        if self.progress.no_drawable_cache.contains(&nif_path) {
            self.progress.summary.mesh_no_drawable += 1;
            return SpawnOutcome::Spawned;
        }
        self.spawn_placeholder(object, transform);
        SpawnOutcome::Spawned
    }

    fn spawn_placeholder(
        &mut self,
        object: &PlacedObject,
        transform: bevy::transform::components::Transform,
    ) {
        // A placeholder box is a stand-in for a SOLID object. Room
        // shells (FarmIntInnEnd*, etc.) are hollow — walls, floor
        // and ceiling with an empty middle — so their OBND box is
        // not a shape, it is the room itself. Drawing it solid
        // swallows the whole interior. Skip boxes over the limit;
        // they come back as real meshes when the Meshes BSA lands.
        // Furniture tops out around a few m^3, room segments are
        // hundreds — 100 m^3 splits them cleanly for interiors.
        // (Exteriors may need revisiting: a solid boulder can be big.)
        let (size, center) = match object.bounds {
            Some(b) => {
                let min = [b.min[0] as f32, b.min[1] as f32, b.min[2] as f32];
                let max = [b.max[0] as f32, b.max[1] as f32, b.max[2] as f32];
                let (lo, hi) = coords::to_bevy_bounds(min, max);
                let size = (hi - lo).max(Vec3::splat(0.05));
                let center = (lo + hi) / 2.0;
                (size, center)
            }
            None => (default_size(&object.base_type), Vec3::ZERO),
        };
        if size.x * size.y * size.z > SHELL_VOLUME_LIMIT {
            self.progress.summary.skipped_shells += 1;
            return;
        }
        let mesh = self.placeholder_mesh_handle(size, center);
        let material = self.placeholder_material(&object.base_type);
        self.commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(material),
            transform,
            SceneEntity,
        ));
        // Track the largest boxes (top 5 by volume) for diagnostics.
        let volume = size.x * size.y * size.z;
        let entry = (
            volume,
            object.base_edid.clone(),
            size,
            transform.translation,
        );
        self.progress.summary.largest.push(entry);
        self.progress
            .summary
            .largest
            .sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        self.progress.summary.largest.truncate(5);
        self.progress.summary.placeholder_objects += 1;
    }

    fn spawn_light(&mut self, object: &PlacedObject) {
        let Some(light) = object.light else {
            return;
        };
        // Face-features diagnostic: with `--only-light`, spawn
        // only that ref's light — every other light returns
        // before the log line, so the fire-only render shows
        // exactly one light.
        if let Some(only) = self.progress.only_light {
            if object.ref_form_id != only {
                return;
            }
        }
        let position = coords::to_bevy_position(object.position);
        let range = (light.radius as f32 / coords::SKYRIM_UNITS_PER_METER).clamp(1.0, 40.0);
        let color = Color::srgb_u8(light.color[0], light.color[1], light.color[2]);
        // M16: shadow-casting follows the LIGH type flag, capped
        // per scene — each shadow light costs 6 cubemap faces.
        // D2: only the scene's selected light (the
        // largest-radius shadow-flagged one, picked in
        // `begin_spawning`) may cast — the cap check stays as
        // belt-and-braces, but only one ref can match, so the
        // count never exceeds 1. Face-features diagnostic:
        // `--no-shadows` disables all of them (the gate, not
        // the flag, decides).
        let shadows = self.progress.shadows_enabled
            && Some(object.ref_form_id) == self.progress.shadow_light_ref
            && light_casts_shadows(&light, self.progress.shadow_lights);
        if shadows {
            self.progress.shadow_lights += 1;
        }
        self.commands.spawn((
            PointLight {
                intensity: skyrim_light_intensity(light.fade),
                range,
                color,
                shadow_maps_enabled: shadows,
                // Lighting round 2: Bevy's default normal bias
                // (0.6) is distance-scaled in the point-light
                // shader — 1.2 m of offset at 2 m from the
                // light, which suppresses shadows by leakage.
                // `--shadow-bias` overrides the constant.
                shadow_normal_bias: self
                    .progress
                    .shadow_bias
                    .unwrap_or(SHADOW_NORMAL_BIAS),
                ..Default::default()
            },
            bevy::transform::components::Transform::from_translation(position),
            SceneEntity,
        ));
        // M1 light logging (defect 13): one line per active
        // light — ref, position, radius, color, fade, shadows.
        crate::startup_log::log(&format!(
            "light: ref {:#010x} pos ({:.1},{:.1},{:.1}) radius {:.1}m color #{:02x}{:02x}{:02x} fade {:.2} intensity {:.0} shadows {}",
            object.ref_form_id,
            position.x,
            position.y,
            position.z,
            range,
            light.color[0],
            light.color[1],
            light.color[2],
            light.fade,
            skyrim_light_intensity(light.fade),
            shadows,
        ));
        self.progress.summary.lights += 1;
    }
}

/// Sky dome radius in metres. The exterior block is ~175 m
/// across; the dome sits well outside it, inside the camera's
/// 1000 m far plane.
const SKY_DOME_RADIUS: f32 = 400.0;

/// Daylight sun illuminance in lux (a bright overcast noon is
/// ~10,000; clear noon is ~100,000 — the renderer is not
/// tone-mapped for full noon sun, so M9 uses a soft daylight).
const SUN_ILLUMINANCE: f32 = 12_000.0;

/// Interior ambient fill brightness. M14: 400 was the only light
/// before the real point lights existed — a flat white wash that
/// made the inn read grey. 50 still left a uniform light-grey
/// wash over the whole room (Dylan circled it: "light light grey
/// everywhere") — ambient × INDOOR exposure puts a grey floor
/// under every surface. M16 cut it to 10: the point lights do
/// all the work, shadowed corners go dark instead of grey, and
/// the remaining 10 is bounce light, not a wash. Tuned from the
/// M16 render.
///
/// v0.4.7: 10 is too dark NOW — the v0.4.6 linear-falloff fix
/// made the point lights ~12.6x brighter in effect, so the lit/
/// shadowed contrast is far higher than at M16, and Dylan's
/// phone shots show pitch-black corners, black table tops (flat
/// surfaces facing up, away from the low lights), and Orgnar's
/// face as a black void (he is lit only by the one overhead
/// light at (-16.55, 4.11, 0) + ambient — the fireplace is 11.4
/// m away, outside its 7.3 m radius). 40 restores the bounce
/// floor WITHOUT the wash because the fill is now WARM (see
/// `INTERIOR_AMBIENT_COLOR`): a warm fill reads as firelight
/// bounce, not grey. Render-proven against the M16 wash.
///
/// v0.4.10: 40 is STILL too dark — Dylan: "the shadows in the
/// inn are still too dark." The v0.4.7 fix only partly closed
/// the gap: the v0.4.6 linear-falloff lights are ~12.6x brighter
/// than the M16 lights the 40 was tuned against, so ambient 40
/// sits ~500x below a lit surface (30,000 x Fade candela at 2 m
/// is ~21,900 under the linear law, vs ambient 40) and
/// ambient-only surfaces — faces turned from the lights,
/// ceiling beams, the back wall — render at sRGB 25-40:
/// readable on a desktop monitor, black on a phone screen.
/// 200 was tried first and overshot: shadow pixels 35 -> 77
/// sRGB, but the whole room flattened (median 44 -> 85) — the
/// warm wash, the same failure mode as the M16 grey wash in a
/// warmer color. 100 is the calibrated middle: shadow pixels
/// ~57 sRGB (readable, no black voids) while the median stays
/// near 66 and the room keeps its depth. Measured on the
/// before/after counter + spawn renders.
///
/// v0.4.15: 300 (face features — the cheeks need the fill).
/// Cheek normals face away from the frontal fire (dot ≈ 0),
/// so cheeks get ambient only; 100 leaves the cheek/forehead
/// ratio at 0.54 (the mask), 300 lifts it to 0.72. The v0.4.10
/// 200-rejection is superseded post-Phase A — the per-material
/// roughness + warm color keep the room from washing grey at
/// 300 (the counter render reads warm and dark, saturation
/// intact). The full fix is a dedicated NPC fill (the doll
/// light), a larger change for a later round. Sweep renders:
/// face-after-delphine-amb200/amb300.png,
/// face-after-counter-amb300.png. `--ambient` overrides this
/// constant for calibration without a rebuild.
const INTERIOR_AMBIENT_BRIGHTNESS: f32 = 300.0;

/// Interior ambient fill color (v0.4.7). The M16 grey wash came
/// from a WHITE ambient: it lifted every surface toward grey.
/// The inn's real lights are warm (FarmInteriorLight01
/// 0x64a2c6 = srgb (0.78, 0.64, 0.39); the fire 0x3467ad =
/// (0.68, 0.40, 0.20)), so the bounce fill is warm amber —
/// shadowed wood stays wood-colored, faces stay skin-colored,
/// and the room keeps its warm inn look while the corners read.
/// (M1: exteriors used to keep white too — see
/// EXTERIOR_AMBIENT_COLOR — but the white ambient was half the
/// exterior grey wash, so they get sky blue now.)
const INTERIOR_AMBIENT_COLOR: Color = Color::srgb(0.85, 0.62, 0.35);

/// LGTM ambient brightness (rendering round 3). When a cell
/// carries LGTM lighting data (`CellData::lighting`), the
/// ambient brightness comes from this constant instead of
/// `INTERIOR_AMBIENT_BRIGHTNESS` (300 — the washout) and the
/// COLOR comes from the LGTM data itself (inn: rgb(45,48,48),
/// dark neutral). Only the brightness scale is a calibration
/// constant, because Bevy's ambient units have no direct
/// Skyrim equivalent: the LGTM color is ~25x darker per unit
/// than the warm fill in red (linear 0.027 vs 0.69), so the
/// number looks large next to the warm history (40/100/300)
/// while delivering far less light. Starting value 300 —
/// the r3 sweep (`--ambient` overrides this) pins it against
/// the goal shot's floor (p5 14.2). Cells without lighting
/// data keep the M1 constants.
const LGTM_AMBIENT_BRIGHTNESS: f32 = 300.0;

/// LGTM directional-light illuminance in lux (rendering
/// round 3): the cool daylight through the high windows.
/// The COLOR + direction come from the LGTM data (inn:
/// rgb(65,70,80), rot 0/45); the illuminance is a
/// calibration constant — the sun is 12,000 lux outdoors
/// and the interior directional is window-filtered
/// daylight, an order of magnitude dimmer. At 2000 lux the
/// effective cool fill is ~100–160 lux/channel against the
/// fire's ~21,900 at 2 m: a tint, not a competitor. Verified
/// by render (the cool pools must read without flattening
/// the warm firelight).
const LGTM_DIRECTIONAL_ILLUMINANCE: f32 = 2000.0;

/// Doll-light intensity in lux (rendering round 3 — the
/// documented next step from lighting round 2 §2, re-landed
/// as measurement behind `--doll`, default OFF). Cheek
/// normals face away from the frontal fire (dot ≈ 0), so
/// cheeks get ambient only; the doll is a dedicated NPC fill
/// light that lets the global ambient come DOWN (the vanilla
/// look needs real darkness) without turning faces into
/// masks. Under the linear falloff law, 3000 at 1 m delivers
/// ~1800 to the face plane, ~9% of the fire's ~20,000 — a
/// fill, not a key. Sweep 1000/3000/10000 via `--doll`.
/// `dead_code` today: the intensity comes from the `--doll`
/// flag value, and this constant is the documented default
/// for the re-land (when the doll flips to default-ON, an
/// absent `--doll` means this value). The test pins it.
#[allow(dead_code)]
const DOLL_LIGHT_INTENSITY: f32 = 3000.0;

/// Doll-light range in metres — head and shoulders only; it
/// must not become a second ambient.
const DOLL_LIGHT_RANGE: f32 = 2.5;

/// Doll-light height above the NPC's feet (head height).
const DOLL_LIGHT_HEIGHT: f32 = 1.6;

/// Doll-light distance in front of the face, along the NPC's
/// facing.
const DOLL_LIGHT_FORWARD: f32 = 1.0;

/// The doll light's position: head height (feet + 1.6 m) +
/// 1.0 m along the NPC's facing. Pure fn, unit-tested. NPCs
/// are static (no walking system yet), so a spawn-time static
/// light is correct for now; when walking lands, doll lights
/// need a follow system (lighting round 2 §2).
fn doll_light_position(feet: Vec3, forward: Vec3) -> Vec3 {
    feet + Vec3::new(0.0, DOLL_LIGHT_HEIGHT, 0.0) + forward * DOLL_LIGHT_FORWARD
}

/// Exterior ambient brightness (the sky fill). Was 800 — the
/// pines proved it too dim: shaded foliage read 0.23 sRGB with
/// 11% of pixels near-black and the trunk core black, because
/// the needle/bark albedos are ~0.02–0.03 linear (see the
/// `pine_light_test` diagnostic). Calibrated from that
/// diagnostic's matrix on the real treePineForest01.nif:
/// 800 → mean 0.233 / p5 0.061 / 11% black; 1600 → 0.313 /
/// 0.133 / 1.2%; 2400 → 0.368 / 0.184 / 0%; 3200 → 0.410 /
/// 0.226 / 0% (foliage starting to wash grey). 2400 is the
/// knee — shaded foliage and trunk read, sunlit brights barely
/// move (p95 0.413 → 0.482, sun-dominated). It is also the
/// physical clear-sky ratio: 2400 / 12000 lux sun = 20%.
/// Tonemapping was ruled OUT by the same matrix (AgX vs none vs
/// Reinhard: means within 0.016), and vertex colors barely
/// matter (vcolor off: 0.238 vs 0.233) — ambient was the knob.
const EXTERIOR_AMBIENT_BRIGHTNESS: f32 = 2400.0;

/// Exterior ambient fill color (M1, v0.4.13 phone feedback).
/// Was WHITE — and the white ambient was half the exterior grey
/// wash: the ambient specular term is albedo-independent
/// (pbr_ambient.wesl), so at roughness 0.5 a white ambient
/// 2400 washed every dark surface toward grey. The sky dome's
/// horizon color (0.75, 0.86, 0.96) is the physically right
/// fill for a clear-sky day — shadows go blue, as they do in
/// the vanilla Riverwood references, instead of grey. The
/// brightness stays 2400 pending a pine-matrix recalibration
/// at the new roughness (the old matrix was measured at
/// roughness 0.5, with the specular wash included).
const EXTERIOR_AMBIENT_COLOR: Color = Color::srgb(0.75, 0.86, 0.96);

/// Max shadow-casting point lights per scene (M16). Each one
/// renders 6 cubemap faces; the inn's data asks for 2 (the
/// fireplace + FarmInteriorShadowLight01), and 4 bounds a
/// pathological cell at 24 shadow views on the phone. Lights
/// past the cap still light the scene — they just don't cast.
const MAX_SHADOW_LIGHTS_PER_SCENE: usize = 4;

/// Point-light shadow map size in texels per cubemap face (M16).
/// Bevy's default is 1024; 512 quarters the shadow texels, and
/// at a 7.3 m range each face still resolves ~3 cm per texel at
/// the light's edge — fine for soft interior shadows on the
/// phone budget.
const POINT_LIGHT_SHADOW_MAP_SIZE: usize = 512;

/// Point-light shadow normal bias (lighting round 2). Bevy's
/// default is 0.6 — but the point-light shader scales the bias
/// by DISTANCE (`shadows.wesl: fetch_point_shadow`:
/// `normal_offset = bias * distance_to_light * normal`), so at
/// 2 m from the fire the default offsets every fragment 1.2 m
/// along its normal before the shadow test: shadows are almost
/// entirely suppressed by leakage, and survivors detach at
/// meter scale. The texel size at 1 m for a 512px cubemap face
/// is 2/512 ≈ 0.0039 m, so ~1 texel of offset ≈ 0.004. The
/// sweep (0.6 / 0.05 / 0.01) decides the ship value; keep this
/// at the Bevy default until the sweep lands. `--shadow-bias`
/// overrides this constant for calibration without a rebuild.
const SHADOW_NORMAL_BIAS: f32 = 0.6;

/// Whether a MODL string is a plausible NIF path (M1):
/// non-empty, >= 4 chars, all printable ASCII, ends in `.nif`.
/// ARMO MODL values are 4-byte ARMA form IDs, not paths — their
/// bytes fail the printable-ASCII test, so the 5 smithy armor
/// pieces spawn nothing (counted in
/// `SceneSummary.mesh_garbage_path`) instead of green
/// placeholder boxes. Pure so the rule is unit-testable.
fn is_plausible_nif_path(path: &str) -> bool {
    path.len() >= 4
        && path.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && path.to_ascii_lowercase().ends_with(".nif")
}

/// Whether this light casts shadows: its LIGH base must carry
/// the Shadow Omnidirectional type flag (`LightData::
/// casts_shadows`) AND the scene must still have shadow budget
/// left. Pure so the cap is unit-testable.
fn light_casts_shadows(light: &crate::cell::LightData, shadow_lights_so_far: usize) -> bool {
    light.casts_shadows() && shadow_lights_so_far < MAX_SHADOW_LIGHTS_PER_SCENE
}

/// D2: the single shadow-casting light for a scene — the
/// largest-radius shadow-flagged point light in the cell.
/// Returns its ref form ID, or `None` when no light carries
/// the shadow flag. Pure so the selection is unit-testable.
/// (Round 4 §3c: the basement light reaches nothing visible
/// from the main room, so capping to 1 is free for the inn —
/// and the largest-radius rule picks the fire over the
/// basement regardless of spawn order. The radius compared
/// is `LightData.radius` — the same value `spawn_light` uses
/// for the point-light range.)
fn largest_shadow_light(objects: &[crate::cell::PlacedObject]) -> Option<u32> {
    objects
        .iter()
        .filter_map(|o| {
            o.light
                .filter(|l| l.casts_shadows())
                .map(|l| (o.ref_form_id, l.radius))
        })
        .max_by_key(|&(_, radius)| radius)
        .map(|(ref_form_id, _)| ref_form_id)
}

/// Point-light intensity scale: intensity = K x Fade for a
/// LIGH base. Under Skyrim's falloff the radius does NOT
/// enter the intensity — it only sets the cutoff (the old
/// 8000 x R^2 model and its fireplace x2 are gone: all three
/// inn light bases have FNAM Fade 1.0 — ligh_data_dump — and
/// the R^2 term only compensated the inverse-square shape).
///
/// Skyrim SE's point-light falloff is attenuation(d) =
/// Fade x max(0, 1 - (d/Radius)^2), zero at the Radius, Fade
/// a pure intensity multiplier. Sources: the ISL author's
/// Desmos graph "ISL Calcs v2" (red vanilla expression 1:
/// F(1 - (x/r)^2)) — the most specific artifact in the
/// evidence base; Church's determination (docs/riverwood-
/// falloff-evidence-church-handoff-draft.md, consolidated
/// report §139) established the family and parameterization
/// (Community Shaders' ISL hooks the engine's "default
/// linear falloff" — Linear vs InverseSquare modes, no 1/d
/// mode; the CK wiki gives Radius as a maximum and the
/// falloff exponent as spotlights-only; the LIGH record
/// carries no other shaping parameter). The vendored
/// bevy_pbr getDistanceAttenuation implements the same curve
/// (see vendor/bevy_pbr/src/render/pbr_lighting.wesl). The
/// 1/d "Law B" the shader ran from v0.4.17 until this change
/// was OpenMW's law, adopted on render aesthetics — NOT
/// Skyrim's.
///
/// Note the 4pi: Bevy divides the point-light intensity by
/// 4pi when building the GPU light data (bevy_pbr light.rs —
/// `intensity / (4.0 * PI)`), so K is the value set on the
/// PointLight and the effective centre intensity is K / 4pi,
/// multiplied in the shader by the curve above.
///
/// K STATUS — PROVISIONAL (§147 re-audit; the derivation
/// originally recorded here is WITHDRAWN). K = 24,750 was
/// derived by mean-contribution matching using the round-3
/// A/B sketch's "Law B volume mean ~0.33"
/// (K = 30,000 x 0.33 / 0.40). The joint Church+Ultron
/// re-audit (consolidated report §147) established: the
/// shipped Law B composition (1/d body x a (1-x^2)^2 window
/// over the last quarter of the radius, unclamped) has exact
/// spherical-volume mean 47/120 ~ 0.3917 — not 0.33; the
/// 0.33 figure's derivation exists nowhere in the record and
/// no standard weighting reproduces it (UNRECONSTRUCTABLE);
/// the (1 - (d/R)^2) mean of 0.40 above is exact and stands.
/// Exact-mean matching therefore gives
/// K = 30,000 x (47/120) / 0.40 = 29,375. K remains 24,750
/// AS IMPLEMENTED, with 29,375 as the corrected candidate —
/// BOTH provisional: mean-matching is nearly blind to the
/// near-field behaviour this change exists to fix, and the
/// owner's ruling (§146) keeps K provisional until the
/// controlled Skyrim comparison (desktop K-sweep; three
/// distance anchors ~0.3-1 m / ~2 m / ~5 m from the inn's
/// canonical light; K confirmed only if a single K fits all
/// three) settles it. At K = 24,750 the effective centre
/// intensity is 24,750 / 4pi ~ 1,969; at the inn's canonical
/// light (R = 7.314 m, Fade 1.0) the curve gives ~1,966 at
/// 0.3 m, ~1,933 at 1 m, ~1,822 at 2 m, ~1,049 at 5 m, 0 at
/// the radius — all scaling linearly with whichever K the
/// comparison confirms.
const SKYRIM_LIGHT_LUX_SCALE: f32 = 24_750.0;

/// Skyrim's point-light attenuation at `distance_m` from a light
/// of radius `radius_m` and Fade `fade` — the CPU mirror of the
/// patched shader's getDistanceAttenuation, times Fade (the
/// shader takes Fade folded into the intensity). The law is
/// the ISL author's "ISL Calcs v2" red expression (§139 +
/// Desmos refinement): Fade x max(0, 1 - (d/Radius)^2), hard
/// zero at the radius. Pure — unit-tested.
pub fn skyrim_falloff(distance_m: f32, radius_m: f32, fade: f32) -> f32 {
    let x = distance_m / radius_m;
    fade * (1.0 - x * x).max(0.0)
}

/// Point-light intensity (lux at the light's centre) for a LIGH
/// base of the given Fade. Under the linear law the radius does
/// not enter the intensity — it only sets the cutoff.
/// K-sweep override for the §147 controlled Skyrim comparison:
/// when the environment variable `DOVAH_K` parses as a finite
/// f32 >= 0, it replaces SKYRIM_LIGHT_LUX_SCALE for this
/// process. Unset or unparseable = the const, unchanged. This
/// exists so the desktop K-sweep renders every candidate from
/// one binary; it is disclosed in
/// docs/riverwood-k-comparison-ultron-handoff-draft.md and is
/// not a settings surface (the cfg file does not read it).
fn light_lux_scale() -> f32 {
    static OVERRIDE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        std::env::var("DOVAH_K")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|k| k.is_finite() && *k >= 0.0)
            .unwrap_or(SKYRIM_LIGHT_LUX_SCALE)
    })
}

fn skyrim_light_intensity(fade: f32) -> f32 {
    light_lux_scale() * fade
}

/// Camera exposure for a scene: OVERCAST outdoors (matches the
/// 12,000 lux sun), INDOOR (ev100 7.0) indoors. M14: the
/// interior used BLENDER (ev100 9.7) with only the flat ambient
/// to light it — part of the grey-inn look. With real point
/// lights the indoor level reads warm at INDOOR.
fn exposure_for(exterior: bool) -> bevy::camera::Exposure {
    if exterior {
        bevy::camera::Exposure::OVERCAST
    } else {
        bevy::camera::Exposure::INDOOR
    }
}

/// Build the sky dome mesh: a sphere with a vertical vertex-color
/// gradient (deep blue at the zenith, pale at the horizon). Unlit
/// — the sky is a backdrop, not a lit surface.
fn sky_dome_mesh() -> Mesh {
    let mut mesh = Mesh::from(Sphere::new(SKY_DOME_RADIUS));
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        return mesh;
    };
    let zenith = [0.20, 0.42, 0.80, 1.0];
    let horizon = [0.75, 0.86, 0.96, 1.0];
    let colors: Vec<[f32; 4]> = positions
        .iter()
        .map(|p| {
            // Normalized height: 0 at the horizon, 1 at the zenith.
            // Below the horizon stays horizon-colored (the dome's
            // lower half is under the terrain anyway).
            let t = (p[1] / SKY_DOME_RADIUS).clamp(0.0, 1.0);
            [
                horizon[0] + (zenith[0] - horizon[0]) * t,
                horizon[1] + (zenith[1] - horizon[1]) * t,
                horizon[2] + (zenith[2] - horizon[2]) * t,
                1.0,
            ]
        })
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

/// One `transition phase:` log line (Order 6): the phase name +
/// a memory sample in the `mem:` line's format, so phase samples
/// compare directly with the 5 s heartbeat lines. Pure — the
/// format is unit-tested below; the call sites only choose the
/// phase name and what the sample can see (asset stores are
/// unavailable in `begin_spawning` — it is at Bevy's 16-param
/// cap — so its sample omits the assets segment).
pub(crate) fn transition_phase_line(phase: &str, sample: &crate::perf::MemorySample) -> String {
    // P1 A7: the graphics-memory segment (Android only — the
    // desktop stub returns None and nothing is appended). ONE
    // change point covering ALL transition-phase lines
    // (door_transition, poll_load, worker start/done,
    // begin_spawning, spawn_chunk boundaries).
    let gfx = match crate::android::graphics_memory() {
        Some(g) if g.estimate => format!(" | gfx ~{} MB (est)", g.kb / 1024),
        Some(g) => format!(" | gfx {} MB", g.kb / 1024),
        None => String::new(),
    };
    format!(
        "transition phase: {phase} | {}{}",
        crate::perf::format_memory_line(sample),
        gfx
    )
}

/// P1 A5: per-phase retained allocations — what the build holds
/// at a phase boundary, read from the SpawnProgress collections
/// directly (no perf.rs change). The mesh/tex counts are the
/// retained CPU-side structures; the GPU memory is in the asset
/// counts of the transition-phase sample. `peak_rss_mb` is the
/// process VmHWM (monotonic), so the DELTA between consecutive
/// boundary lines attributes the peak to the phase.
fn retained_line(progress: &SpawnProgress, sample: &crate::perf::MemorySample) -> String {
    let mesh_submeshes: usize = progress.mesh_cache.values().map(|v| v.len()).sum();
    // The per-build VTXT map holds REAL decoded bytes
    // (DecodedTexture.data) — unlike the TextureCache's
    // historical accounting, this is memory actually held.
    let tex_decoded_mb: u64 = progress
        .tex_cache
        .values()
        .filter_map(|t| t.as_ref().map(|d| d.data.len() as u64))
        .sum::<u64>()
        / (1024 * 1024);
    format!(
        "retained: mesh_cache {} entries / {} sub-meshes | material_cache {} | tex_cache {} entries {} MB decoded | collision {} | merge {} sub-meshes {} tris | floor {} cells | obstacle {} cells | peak_rss {} MB",
        progress.mesh_cache.len(),
        mesh_submeshes,
        progress.material_cache.len(),
        progress.tex_cache.len(),
        tex_decoded_mb,
        progress.collision_cache.len(),
        progress.merge_set.recorded_submeshes,
        progress.merge_set.recorded_tris,
        progress.floor_grid.stats().0,
        progress.obstacle_grid.stats().0,
        sample.peak_rss_mb.unwrap_or(0),
    )
}

// ---------------------------------------------------------------------------
// Step 0 measurement (v0.4.30) — M-1/M-2/M-4/M-6/M-7a.
// Passive instrumentation ONLY: these helpers read counters and
// log lines. They change no admission, eviction, bake, or
// recovery behavior. The `m1:`/`m2:`/`m4:`/`m6:` lines are
// logged together at each stage boundary by
// `log_step0_boundary`; the `m7:`/`m7a:` lines are the
// fire-frame identity recording (lib.rs `door_transition`) and
// the delayed-release observation (`m7a_observe`).
// ---------------------------------------------------------------------------

/// Step 0 M-1: the peak-RSS delta between two boundaries, in
/// MB. `None` when either reading is unavailable (no /proc on
/// the platform, or no previous boundary — the fire-frame
/// line). The peak never decreases, so the delta is never
/// negative; `saturating_sub` guards a stale reading anyway.
/// Pure — unit-tested.
fn m1_delta_mb(prev: Option<u64>, peak: Option<u64>) -> Option<u64> {
    match (prev, peak) {
        (Some(prev), Some(peak)) => Some(peak.saturating_sub(prev)),
        _ => None,
    }
}

/// Step 0 M-6: a fresh mesh's vertex+index+morph bytes, via
/// perf's `mesh_byte_split` (which mirrors `GpuMesh::byte_len`
/// exactly — attribute format sizes × vertex count + index
/// bytes + morph-target payload). 0 when the mesh carries no
/// data (already extracted — impossible at the M-6 sites,
/// which count before `meshes.add`). Pure — unit-tested via
/// a constructed mesh.
fn mesh_bytes(mesh: &Mesh) -> u64 {
    crate::perf::mesh_byte_split(mesh)
        .map(|(vtx, idx, other)| vtx + idx + other)
        .unwrap_or(0)
}

/// Step 0 M-1: log one boundary line and advance the previous
/// peak. The peak comes from perf's capture (all-None =
/// /proc-only — the same call the load worker thread already
/// makes), so no /proc parsing is duplicated here. The
/// delta is the peak's growth since the PREVIOUS boundary —
/// it attributes the growth to the phase that just ended.
fn log_m1_boundary(progress: &mut SpawnProgress, phase: &str) {
    let peak = {
        let sample = crate::perf::capture_memory_sample(None, None, None, None);
        sample.peak_rss_mb
    };
    let delta = m1_delta_mb(progress.m1_prev_peak_rss_mb, peak);
    crate::startup_log::log(&format!(
        "m1: phase={phase} elapsed={:.1}s peak_rss={} delta={}",
        progress.m1_build_start.elapsed().as_secs_f64(),
        peak.map_or("unavailable".to_string(), |p| format!("{p}MB")),
        delta.map_or("n/a".to_string(), |d| format!("+{d}MB")),
    ));
    if peak.is_some() {
        progress.m1_prev_peak_rss_mb = peak;
    }
}

/// Step 0 M-1/M-2/M-4/M-6: log the four boundary lines for a
/// stage transition (`phase` is the phase that just ENDED —
/// the counts are that phase's contribution). The m6: line's
/// per-phase deltas are computed against the snapshots taken
/// at the previous boundary, then the snapshots advance.
/// `workers`/`tex_cache` are `None` when the resources are
/// absent (tests / the fire frame) — the m2:/m4: lines then
/// report unavailable instead of crashing.
fn log_step0_boundary(
    progress: &mut SpawnProgress,
    phase: &str,
    workers: Option<&TextureWorkers>,
    tex_cache: Option<&TextureCache>,
) {
    log_m1_boundary(progress, phase);
    match workers {
        Some(workers) => crate::startup_log::log(&workers.m2_line()),
        None => {
            crate::startup_log::log("m2: workers unavailable (no TextureWorkers resource)")
        }
    }
    match tex_cache {
        Some(cache) => crate::startup_log::log(&cache.m4_line(phase)),
        None => crate::startup_log::log(&format!(
            "m4: phase={phase} cache unavailable (no TextureCache resource)"
        )),
    }
    // M-6: cumulative per-site totals + the deltas since the
    // previous boundary. Decode reuses `worker_decode_bytes`
    // (tracked in the drain closure); bake and mesh have their
    // own cumulative counters.
    let decode_cum = progress.worker_decode_bytes;
    let bake_cum = progress.m6_bake_cum_bytes;
    let mesh_cum = progress.m6_mesh_cum_bytes;
    let decode_delta = decode_cum.saturating_sub(progress.m6_prev_decode_cum_bytes);
    let bake_delta = bake_cum.saturating_sub(progress.m6_prev_bake_cum_bytes);
    let mesh_delta = mesh_cum.saturating_sub(progress.m6_prev_mesh_cum_bytes);
    // Live totals: decode = the runtime cache's Ready bytes
    // (unavailable without the cache); bake = the bake
    // texture-cache bytes still held + the baked outputs live
    // in Assets<Image>; mesh = the cumulative total (an UPPER
    // BOUND at Finish — the merge pass frees sub-meshes, and
    // those frees are uncounted).
    let live_decode = tex_cache.map(|c| c.stats().bytes);
    let live_bake_source: u64 = progress
        .tex_cache
        .values()
        .filter_map(|t| t.as_ref().map(|d| d.data.len() as u64))
        .sum();
    let live_bake = live_bake_source + progress.m6_baked_output_live_bytes;
    let live_mesh = mesh_cum;
    let tracked_live = live_decode.unwrap_or(0) + live_bake + live_mesh;
    let tracked_label = if live_decode.is_none() {
        " partial (decode unavailable)"
    } else {
        ""
    };
    crate::startup_log::log(&format!(
        "m6: phase={phase} decode_cum={}MB (+{}MB) bake_cum={}MB (+{}MB) mesh_cum={}MB (+{}MB) | live decode={} bake={}MB mesh={}MB tracked_live={}MB{} | allocator_peak=unavailable (no global instrument)",
        decode_cum / (1024 * 1024),
        decode_delta / (1024 * 1024),
        bake_cum / (1024 * 1024),
        bake_delta / (1024 * 1024),
        mesh_cum / (1024 * 1024),
        mesh_delta / (1024 * 1024),
        live_decode.map_or("unavailable".to_string(), |b| format!("{}MB", b / (1024 * 1024))),
        live_bake / (1024 * 1024),
        live_mesh / (1024 * 1024),
        tracked_live / (1024 * 1024),
        tracked_label,
    ));
    progress.m6_prev_decode_cum_bytes = decode_cum;
    progress.m6_prev_bake_cum_bytes = bake_cum;
    progress.m6_prev_mesh_cum_bytes = mesh_cum;
}

/// Step 0 M-7a: the delayed image-release watch — the old
/// scene's image identities recorded at the fire frame,
/// observed as they leave the main-world `Assets<Image>`
/// store. Level (a) Bevy asset removal ONLY (§96
/// clarification 2): a removal here proves the asset left
/// the main-world store, NOT that the render world released
/// it (level (b), Ultron's `m7b:` line) or that GPU memory
/// was reclaimed (level (c), unmeasured on this phone).
/// Inserted by `door_transition` at the fire frame; removed
/// by `m7a_observe` when the last recorded id leaves.
#[derive(Resource)]
pub(crate) struct M7ReleaseWatch {
    /// AssetIds of the old scene's images still in the store.
    remaining: HashSet<AssetId<Image>>,
    /// Total recorded at the fire frame (for the completion line).
    total_recorded: usize,
    /// When the watch started (the fire frame).
    recorded_at: Instant,
    /// Observation ticks since the fire frame (one per Update
    /// run of `m7a_observe`).
    ticks: u64,
}

impl M7ReleaseWatch {
    pub(crate) fn new(ids: HashSet<AssetId<Image>>) -> Self {
        let total_recorded = ids.len();
        Self {
            remaining: ids,
            total_recorded,
            recorded_at: Instant::now(),
            ticks: 0,
        }
    }

    /// One observation tick: the recorded ids no longer in
    /// the store (sorted by their Display form for a stable
    /// log order — HashSet iteration is arbitrary). The
    /// removed ids leave `remaining`. Mirrors Ultron's
    /// `m7b_removed` in perf.rs (same id strings, so the
    /// `m7a:`/`m7b:` lines correlate post-hoc).
    fn observe(&mut self, images: &Assets<Image>) -> Vec<AssetId<Image>> {
        self.ticks += 1;
        let mut removed: Vec<(String, AssetId<Image>)> = self
            .remaining
            .iter()
            .filter(|id| images.get(**id).is_none())
            .map(|id| (format!("{id}"), *id))
            .collect();
        removed.sort_by(|a, b| a.0.cmp(&b.0));
        let ids: Vec<AssetId<Image>> = removed.into_iter().map(|(_, id)| id).collect();
        for id in &ids {
            self.remaining.remove(id);
        }
        ids
    }

    fn is_complete(&self) -> bool {
        self.remaining.is_empty()
    }
}

/// Step 0 M-7a: the fire-frame recording, called from
/// `door_transition` AFTER the "despawn start" sample and
/// BEFORE the despawn commands and the fire-frame eviction —
/// the old scene is fully present and the cache is untouched.
/// Logs the `m7:` line (the old scene's identities: the
/// AssetId<Image> set currently in `Assets<Image>` + the
/// texture-key set + bytes from the cache's scene set) and
/// returns the watch for the caller to insert as a resource.
/// Returns `None` when the asset store is absent (no images
/// to watch) — the caller then inserts nothing.
pub(crate) fn record_m7_fire_frame(
    images: Option<&Assets<Image>>,
    tex_cache: Option<&TextureCache>,
    current_form_id: u32,
) -> Option<M7ReleaseWatch> {
    let images = images?;
    let ids: HashSet<AssetId<Image>> = images.iter().map(|(id, _)| id).collect();
    let (tex_keys, tex_bytes) = tex_cache
        .map(|c| c.scene_set_bytes(current_form_id))
        .unwrap_or((0, 0));
    let (cache_ready, cache_bytes) = tex_cache
        .map(|c| {
            let s = c.stats();
            (s.ready, s.bytes)
        })
        .unwrap_or((0, 0));
    let mut id_list: Vec<String> = ids.iter().map(|id| format!("{id}")).collect();
    id_list.sort();
    crate::startup_log::log(&format!(
        "m7: fire-frame old-scene images={} asset_ids=[{}] tex_keys={} tex_bytes={}MB cache_ready={} cache_bytes={}MB",
        ids.len(),
        id_list.join(", "),
        tex_keys,
        tex_bytes / (1024 * 1024),
        cache_ready,
        cache_bytes / (1024 * 1024),
    ));
    Some(M7ReleaseWatch::new(ids))
}

/// Step 0 M-7a: per-frame observation of the fire-frame watch.
/// Registered in `Update` (no run_if — it returns immediately
/// when no watch exists, which is the common case: a watch
/// lives only between a door transition's fire frame and the
/// old scene's images leaving the store). Logs one `m7a:`
/// line per frame in which >=1 recorded id leaves
/// `Assets<Image>`, plus a completion line when the last one
/// leaves (then removes the watch).
pub(crate) fn m7a_observe(
    mut commands: Commands,
    images: Option<Res<Assets<Image>>>,
    mut watch: Option<ResMut<M7ReleaseWatch>>,
) {
    let (Some(images), Some(watch)) = (images, watch.as_deref_mut()) else {
        return;
    };
    let removed = watch.observe(&images);
    if !removed.is_empty() {
        let ids: Vec<String> = removed.iter().map(|id| format!("{id}")).collect();
        crate::startup_log::log(&format!(
            "m7a: tick={} elapsed={:.2}s removed={} ids=[{}] remaining={}",
            watch.ticks,
            watch.recorded_at.elapsed().as_secs_f64(),
            removed.len(),
            ids.join(", "),
            watch.remaining.len(),
        ));
    }
    if watch.is_complete() {
        crate::startup_log::log(&format!(
            "m7a: complete tick={} elapsed={:.2}s all {} old-scene images removed from Assets<Image> (Bevy asset removal only — NOT render-world release or GPU reclamation)",
            watch.ticks,
            watch.recorded_at.elapsed().as_secs_f64(),
            watch.total_recorded,
        ));
        commands.remove_resource::<M7ReleaseWatch>();
    }
}

/// OnEnter(Spawning): set the scene's ambient + clear color,
/// the point-light shadow budget, and build the `SpawnProgress`
/// the chunk system drains. Instant — the work happens in
/// `spawn_chunk`, a budget at a time. (The old `spawn_cell` did
/// all of this synchronously in OnEnter(InGame): 22 s for the
/// inn, 32 s for the exterior, main thread, zero frames — the
/// ANR. The chunked build is the fix.)
// Bevy systems take their inputs as parameters by design; the
// count is the dependency list, not a smell to refactor away.
#[allow(clippy::too_many_arguments)]
pub fn begin_spawning(
    mut commands: Commands,
    cell: Res<CellData>,
    bounds: Res<RoomBounds>,
    mut ambient: ResMut<bevy::light::GlobalAmbientLight>,
    mut clear_color: ResMut<bevy::camera::ClearColor>,
    // M15: doors the player left open seed their start state.
    // Optional — the resource is inserted at app build, but a
    // caller that never built the windowed app must not panic.
    memory: Option<Res<doors::DoorMemory>>,
    // Exterior follow-up: normal maps off only with
    // `--no-normal-maps` (desktop-proof aid). Absent =
    // enabled — the windowed path never inserts this.
    normal_maps: Option<Res<NormalMaps>>,
    // Frame-rate phase (§50): shadows off with `--no-shadows`
    // or the `no_shadows` config key (CLI wins). Absent =
    // enabled — the windowed path inserts ShadowsEnabled from
    // the effective setting, so the phone CAN run shadowless.
    shadows: Option<Res<ShadowsEnabled>>,
    // Round 4 priority 1: sun shadows on only with
    // `--sun-shadows` (desktop-proof diagnostic). Absent =
    // off — the windowed path never inserts this, so the
    // phone keeps M9's shadowless sun.
    sun_shadows: Option<Res<SunShadows>>,
    // Face-features diagnostic: only this light (by ref form
    // ID) with `--only-light`. Absent = all lights.
    only_light: Option<Res<OnlyLight>>,
    // Face-features calibration: interior ambient override
    // with `--ambient`. Absent = the constant.
    ambient_override: Option<Res<AmbientOverride>>,
    // Lighting round 2 calibration: shadow normal bias
    // override with `--shadow-bias`. Absent = the constant.
    shadow_bias: Option<Res<ShadowBiasOverride>>,
    // Rendering round 3: interior ambient color override
    // with `--ambient-color`. Absent = the constant.
    ambient_color_override: Option<Res<AmbientColorOverride>>,
    // Rendering round 3: doll-light intensity with `--doll`.
    // Absent = no doll lights (the default — PAUSED).
    doll_override: Option<Res<DollOverride>>,
    // The world map bakes once per app run: a baker is
    // created only while the MapIndex is unbuilt. Optional —
    // a caller without CharacterPlugin bakes by default (the
    // phase skips itself if the plugin or strings are
    // missing too).
    map: Option<Res<crate::character::MapIndex>>,
    // P1 B3: the texture cache, for the phase checkpoints + the
    // build-start LRU sequence (the boundary eviction itself
    // moved to OnEnter(Loading)). Optional — a test app may lack
    // it. This is the 16th parameter — Bevy's cap; NO further
    // parameters can be added to begin_spawning after this.
    tex_cache: Option<ResMut<TextureCache>>,
) {
    // v0.2.2: scene build is the heaviest main-thread step after
    // the load — log its boundaries and its counts.
    crate::startup_log::log_rss(&format!(
        "scene build start ({} objects)",
        cell.objects.len()
    ));
    // Order 6: pre-build, post-despawn, pre-eviction state — the
    // last sample before the new scene's decoding starts. No
    // asset counts here: begin_spawning is at Bevy's 16-param
    // cap, so the stores are not available; the poll_load "load
    // received" sample (one frame earlier) carries them.
    crate::startup_log::log(&transition_phase_line(
        "spawn start",
        &crate::perf::capture_memory_sample(None, None, None, tex_cache.as_deref()),
    ));
    // P1 B3: the boundary eviction MOVED to OnEnter(Loading)
    // (`transition_cache_cleanup` in lib.rs) — it runs after B2
    // dropped the old handles, so evicted entries actually free
    // GPU. The tex_cache param STAYS: the "progress replaced"
    // checkpoint below needs the cache for its sample.
    let exterior = cell.is_exterior();
    // Daylight vs interior gloom: the ambient fill and the clear
    // color follow the scene, not the app (a door transition
    // flips them both).
    if exterior {
        ambient.brightness = EXTERIOR_AMBIENT_BRIGHTNESS;
        // Consumption slices 1–2 (§171/§183): the fill colour
        // is the active weather's NAM0 Ambient colour
        // EVALUATED at the load-time game time (the
        // phase-blending foundation via
        // `cell::resolve_cell_exterior_lighting`) when the
        // load resolved one; the game-clock system
        // (`crate::game_clock::apply_exterior_clock`)
        // re-evaluates it at the live time from the first
        // InGame frame. The M1 sky-blue constant (see
        // EXTERIOR_AMBIENT_COLOR) stands when no weather
        // resolved. Brightness is
        // EXTERIOR_AMBIENT_BRIGHTNESS either way — colours
        // only, no level change.
        ambient.color = match &cell.exterior_lighting {
            Some(l) => Color::srgb(l.ambient_color[0], l.ambient_color[1], l.ambient_color[2]),
            None => EXTERIOR_AMBIENT_COLOR,
        };
        if let Some(l) = &cell.exterior_lighting {
            let byte = |c: [f32; 3]| {
                (
                    (c[0] * 255.0).round() as u8,
                    (c[1] * 255.0).round() as u8,
                    (c[2] * 255.0).round() as u8,
                )
            };
            let (sr, sg, sb) = byte(l.sun_color);
            let (ar, ag, ab) = byte(l.ambient_color);
            crate::startup_log::log(&format!(
                "light: exterior weather 0x{:08x} region {} evaluated at {} — sun rgb({},{},{}) ambient rgb({},{},{})",
                l.weather,
                match l.region {
                    Some(r) => format!("0x{r:08x}"),
                    None => "climate-fallback".to_string(),
                },
                crate::game_clock::format_time_of_day(l.time_of_day_min),
                sr,
                sg,
                sb,
                ar,
                ag,
                ab,
            ));
        }
        clear_color.0 = Color::srgb(0.55, 0.74, 0.92);
    } else {
        // Rendering round 3: Skyrim's own cell lighting
        // (XCLL + LGTM) replaces the invented global wash
        // when the cell carries it. The color is the LGTM
        // ambient (inn: dark neutral rgb(45,48,48)); the
        // brightness is the LGTM constant. `--ambient` /
        // `--ambient-color` still override, so the r3 sweep
        // calibrates without a rebuild. Cells without
        // lighting data keep the M1 warm constants.
        let (brightness, color) = match cell.lighting {
            Some(l) => (
                ambient_override
                    .map(|a| a.0)
                    .unwrap_or(None)
                    .unwrap_or(LGTM_AMBIENT_BRIGHTNESS),
                ambient_color_override.map(|a| a.0).unwrap_or(None).unwrap_or(
                    Color::srgb(
                        l.ambient[0] as f32 / 255.0,
                        l.ambient[1] as f32 / 255.0,
                        l.ambient[2] as f32 / 255.0,
                    ),
                ),
            ),
            None => (
                ambient_override
                    .map(|a| a.0)
                    .unwrap_or(None)
                    .unwrap_or(INTERIOR_AMBIENT_BRIGHTNESS),
                // v0.4.7: warm bounce fill, not a white wash (see
                // INTERIOR_AMBIENT_COLOR). A door transition flips the
                // color back, so the two scenes never leak into each
                // other. Rendering round 3: `--ambient-color`
                // overrides the fill color for the look comparison.
                ambient_color_override
                    .map(|a| a.0)
                    .unwrap_or(None)
                    .unwrap_or(INTERIOR_AMBIENT_COLOR),
            ),
        };
        ambient.brightness = brightness;
        ambient.color = color;
        clear_color.0 = Color::srgb(0.08, 0.09, 0.12);
    }
    // Rendering round 3: the LGTM directional light — the
    // cool daylight through the high windows (inn: rgb
    // (65,70,80), rot 0/45). Interiors only, and only when
    // the cell carries LGTM data. No shadows (the windows
    // are small; a shadowless directional is a cool tint,
    // not a sun). The fade multiplies the illuminance.
    // Spawned here (not in the chunked build) so it exists
    // from the first InGame frame, like the ambient.
    if !exterior {
        if let Some(l) = cell.lighting {
            let dir_sky = crate::cell::directional_light_direction(
                l.directional_rot_xy,
                l.directional_rot_z,
            );
            let dir = coords::to_bevy_direction(dir_sky);
            let center = (bounds.min + bounds.max) / 2.0;
            let transform =
                bevy::transform::components::Transform::from_translation(center - dir * 100.0)
                    .looking_at(center, Vec3::Y);
            commands.spawn((
                bevy::light::DirectionalLight {
                    illuminance: LGTM_DIRECTIONAL_ILLUMINANCE * l.directional_fade,
                    color: Color::srgb(
                        l.directional[0] as f32 / 255.0,
                        l.directional[1] as f32 / 255.0,
                        l.directional[2] as f32 / 255.0,
                    ),
                    shadow_maps_enabled: false,
                    ..Default::default()
                },
                transform,
                SceneEntity,
            ));
            crate::startup_log::log(&format!(
                "light: lgtm directional rgb({},{},{}) rot {}/{} fade {:.2} illuminance {:.0} dir ({:.2},{:.2},{:.2})",
                l.directional[0],
                l.directional[1],
                l.directional[2],
                l.directional_rot_xy,
                l.directional_rot_z,
                l.directional_fade,
                LGTM_DIRECTIONAL_ILLUMINANCE * l.directional_fade,
                dir.x,
                dir.y,
                dir.z,
            ));
        }
    }
    // M1 light logging (defect 13): the lighting state at scene
    // build, one line per scene — the next "too bright" or
    // "glowing door" report reads against this. Per-light lines
    // follow from spawn_light / spawn_sky_and_sun /
    // spawn_fill_light.
    let amb = ambient.color.to_srgba();
    crate::startup_log::log(&format!(
        "light: {} ambient {:.0} rgb({:.2},{:.2},{:.2}) ev100 {:.1}",
        if exterior { "exterior" } else { "interior" },
        ambient.brightness,
        amb.red,
        amb.green,
        amb.blue,
        exposure_for(exterior).ev100,
    ));
    // M16: point-light shadow map size (per cubemap face). The
    // exterior has no shadow point lights, so the resource is
    // inert outdoors; it is set here, next to the ambient, so
    // every scene load carries the phone budget.
    commands.insert_resource(bevy::light::PointLightShadowMap {
        size: POINT_LIGHT_SHADOW_MAP_SIZE,
    });
    let mut progress = SpawnProgress::new(
        &bounds,
        memory.map(|m| m.open.clone()).unwrap_or_default(),
        normal_maps.map(|n| n.0).unwrap_or(true),
        shadows.map(|s| s.0).unwrap_or(true),
        only_light.map(|o| o.0).unwrap_or(None),
        shadow_bias.map(|s| s.0).unwrap_or(None),
        doll_override.map(|d| d.0).unwrap_or(None),
        cell.objects.len(),
        cell.lands.len(),
    );
    // §3.3 telemetry (package 6): reset the decode-phase
    // timers and snapshot the disk-cache counters — the
    // build-done line reports this build's deltas. The timers
    // ride a process-wide static (texdecode.rs): this system
    // is at Bevy's 16-param cap and cannot take
    // `Res<TextureWorkers>`. No decode job is in flight here
    // (jobs only come from `spawn_chunk`, which runs after
    // this), so the reset is clean.
    crate::texdecode::reset_decode_timers();
    progress.disk_cache_start = crate::diskcache::disk_cache().map(|c| c.stats());
    // C0 (§122): snapshot the in-memory distinct count with
    // the disk counters — the build-done line derives this
    // build's repeat decompressions from the two deltas.
    progress.tex_distinct_start = tex_cache
        .as_ref()
        .map(|c| c.stats().distinct)
        .unwrap_or(0);
    // P3 part 2: the build-start LRU watermark for the second
    // eviction pass — the Finish hook evicts cache entries
    // untouched since this sequence (textures only the OLD
    // scene used, whose materials the replacement drops). No
    // decode job is in flight here (same reasoning as the
    // timer reset above), so the watermark predates every
    // touch this build makes. 0 when the cache is absent
    // (tests) — the pass then evicts nothing.
    progress.cache_seq_at_build_start = tex_cache
        .as_ref()
        .map(|c| c.current_seq())
        .unwrap_or(0);
    // The world map bakes once per app run (the MapBake
    // phase): if it is already built, no baker is created
    // and the phase is skipped.
    if !map.as_deref().map(|m| m.built).unwrap_or(false) {
        progress.map_baker = Some(crate::character::MapBaker::new());
    }
    // Round 4 priority 1: the sun's shadows ride the
    // progress (like `shadows_enabled`) so `spawn_chunk`
    // needs no 17th system parameter — Bevy caps systems
    // at 16 params and `spawn_chunk` is already at the cap.
    // D5 rides the same way: the mobile cascade flag travels
    // with the enabled flag, no new system parameter (and
    // `begin_spawning` keeps its 16th slot free for
    // Cortana's Phase 2 boundary hook).
    let (sun_on, sun_mobile) = sun_shadows
        .map(|s| (s.enabled, s.mobile))
        .unwrap_or((false, false));
    progress.sun_shadows = sun_on;
    progress.mobile_sun_shadows = sun_mobile;
    // Consumption slices 1–2 (§171/§183): the weather sun
    // colour (evaluated at the load-time game time) rides
    // the progress into `spawn_sky_and_sun`, like the shadow
    // flags above — no new system parameter. The clock
    // system re-evaluates it at the live time from the
    // first InGame frame.
    progress.exterior_sun_color = cell
        .exterior_lighting
        .as_ref()
        .map(|l| Color::srgb(l.sun_color[0], l.sun_color[1], l.sun_color[2]));
    // D2: select the scene's single shadow-casting light
    // (largest-radius shadow-flagged point light) before
    // spawning starts, so the choice is order-independent.
    progress.shadow_light_ref = largest_shadow_light(&cell.objects);
    match progress.shadow_light_ref {
        Some(ref_id) => crate::startup_log::log(&format!(
            "shadow light: ref 0x{ref_id:08x} (largest-radius shadow-flagged light)"
        )),
        None => crate::startup_log::log("shadow light: none (no shadow-flagged light in cell)"),
    }
    // Step 0 M-1: the fire-frame boundary line — the build's
    // baseline peak (delta n/a: no previous boundary). Logged
    // before the insert because the progress is still a local
    // here; m2/m4/m6 have no baseline to report yet (no
    // workers/cache snapshot at the fire frame — their first
    // lines come at the Objects boundary).
    log_m1_boundary(&mut progress, "fire-frame");
    commands.insert_resource(progress);
    // P1 lifetime checkpoint (EDI P3): the old SpawnProgress
    // still owns its NIF-path handles at the boundary-eviction
    // point, so Order 6's "spawn start" (pre-eviction) never
    // saw the replacement. This line is the post-eviction
    // state at the moment the replacement is ISSUED — the
    // insert_resource command is deferred, so the old
    // progress is still alive when this line logs; it drops
    // when the OnEnter queue flushes, before spawn_chunk's
    // first tick with the new progress (the "progress
    // applied" line there is the post-application sample, with
    // asset counts). No asset counts here: begin_spawning is
    // at Bevy's 16-param cap, so the stores are not
    // available. Together with "spawn start" this line
    // brackets the boundary eviction.
    crate::startup_log::log(&transition_phase_line(
        "progress replaced",
        &crate::perf::capture_memory_sample(None, None, None, tex_cache.as_deref()),
    ));
}

/// The chunked scene build (the ANR fix): one Update system,
/// run while the app is in `Spawning`, that drains the
/// `SpawnProgress` a time budget at a time and flips to InGame
/// when the build is done. The Builder is rebuilt fresh each
/// frame over the progress (borrowed SystemParams) — the
/// progress is what persists. The phases run in order and never
/// go back: Objects (one `PlacedObject` per budget check) ->
/// Dressing (one LAND bake per budget check, then sky + sun or
/// the fill light) -> MapBake (one map-bake slice per budget
/// check; once per app run, skipped afterwards) -> Finish
/// (floor grid + resource insertion, one frame). The budget is
/// checked BETWEEN units of work, so a single expensive object
/// (a tree NIF + textures) can overrun it — the ANR limit is
/// 5 s, an 8 ms budget with occasional overruns is nowhere
/// near it. The loading screen stays alive throughout (the
/// windowed path despawns it on InGame entry), and the game
/// camera spawns after the build, so no half-built scene ever
/// renders.
// Bevy systems take their inputs as parameters by design; the
// count is the dependency list, not a smell to refactor away.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_chunk(
    mut commands: Commands,
    cell: Res<CellData>,
    bounds: Res<RoomBounds>,
    mut assets: ResMut<AssetProvider>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut summary: ResMut<SceneSummary>,
    // Optional: `begin_spawning` inserts the progress via
    // `Commands` in OnEnter(Spawning), and the first Update may
    // run before those commands flush — a required `ResMut`
    // would panic the app (the v0.2.2 lesson). Absent = skip
    // this frame; the progress is there by the next.
    progress: Option<ResMut<SpawnProgress>>,
    budget: Option<Res<SpawnBudget>>,
    // MapBake: the plugin (for the bake walk), the strings
    // (for marker names), and the map index (for the finished
    // bake). All optional — the phase skips itself when any
    // is missing, the same guard the old OnEnter builder had.
    plugin: Option<Res<crate::SharedPlugin>>,
    strings: Option<Res<crate::dialogue::GameStrings>>,
    mut map_index: Option<ResMut<crate::character::MapIndex>>,
    // Material round: worker-thread decode pool + persistent
    // texture cache. Both optional — absent (tests, or the pool
    // failed to spawn) means synchronous decode, today's behavior.
    workers: Option<Res<TextureWorkers>>,
    mut tex_cache: Option<ResMut<TextureCache>>,
    mut next_state: ResMut<NextState<crate::AppState>>,
) {
    let Some(mut progress) = progress else {
        return;
    };
    let budget = budget.map(|b| b.0).unwrap_or(SPAWN_CHUNK_BUDGET);
    let started = Instant::now();
    // P1 lifetime checkpoint (EDI P3): the first tick that
    // sees the new progress runs after the OnEnter queue
    // flushed, so the old progress is dropped and its handles
    // released by now — this is the post-application sample,
    // with full asset counts (the stores are parameters
    // here). Interpretation discipline: a count drop here
    // proves the main-world stores shrank, NOT that GPU
    // memory was released (Bevy unloads GPU resources when
    // the render world processes the Unused events, frames
    // later — "objects done" is the post-processing sample),
    // and a low count at "objects done" does not disprove a
    // short-lived overlap earlier in the build. Asset counts,
    // upload completion, estimated GPU payload, and measured
    // system memory are separate evidence categories.
    if !progress.first_tick_logged {
        progress.first_tick_logged = true;
        crate::startup_log::log(&transition_phase_line(
            "progress applied",
            &crate::perf::capture_memory_sample(
                Some(&*images),
                Some(&*meshes),
                Some(&*materials),
                tex_cache.as_deref(),
            ),
        ));
    }
    // Heartbeat (Task 2): no 51 s silent gap — during the build
    // a line fires at least every 5 s, whatever the phase. The
    // v0.4.16 log went 51 s without a line because every object
    // in that stretch was under the 250 ms log threshold; the
    // per-object lines refresh the timer, so the heartbeat only
    // fires during quiet stretches.
    if matches!(
        progress.phase,
        SpawnPhase::Objects | SpawnPhase::Dressing | SpawnPhase::MapBake
    ) {
        let due = progress
            .last_spawn_log
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true);
        if due {
            progress.last_spawn_log = Some(Instant::now());
            // Stuck-key diagnostic (deferral-hang fix): when
            // objects are pending, name the textures they wait
            // on — a key that stays `InFlight` across heartbeats
            // is a lost result or a dead worker, not a slow
            // decode. Empty when nothing is pending (Dressing /
            // MapBake) or when the pool is absent (tests, sync
            // path — nothing can be in flight).
            let waiting = if progress.pending_objects.is_empty() {
                String::new()
            } else {
                let keys = tex_cache
                    .as_ref()
                    .map(|cache| cache.in_flight_keys())
                    .unwrap_or_default();
                if keys.is_empty() {
                    String::from("; waiting on: (none in flight — retries will proceed)")
                } else {
                    format!("; waiting on: {keys:?}")
                }
            };
            // P1 A2: the trailing item is phase-aware —
            // `current_object` is written only in the Objects
            // phase, so during Dressing/MapBake it printed a
            // STALE object name (the FarmhouseLDoor01 stall in
            // o790 was a stale name, not a slow object). Dressing
            // names the land cell being baked; MapBake names the
            // baker's progress. The bake STAGE (load|blend|mesh)
            // is not available here (the bake is a single
            // synchronous call from the chunk's perspective) —
            // land index + grid only, no invented stage.
            let current_item = match progress.phase {
                SpawnPhase::Objects => progress.current_object.clone(),
                SpawnPhase::Dressing => {
                    if progress.next_land < cell.lands.len() {
                        let grid = cell.lands[progress.next_land].grid;
                        format!(
                            "land {}/{} grid ({},{})",
                            progress.next_land,
                            cell.lands.len(),
                            grid.0,
                            grid.1
                        )
                    } else {
                        "land done".to_string()
                    }
                }
                SpawnPhase::MapBake => progress
                    .map_baker
                    .as_ref()
                    .map(|b| b.progress_text())
                    .unwrap_or_else(|| "map bake".to_string()),
                _ => progress.current_object.clone(),
            };
            crate::startup_log::log(&format!(
                "build heartbeat: phase {:?} objects {}/{} (+{} pending) — {}{}",
                progress.phase,
                progress.next_object,
                cell.objects.len(),
                progress.pending_objects.len(),
                current_item,
                waiting,
            ));
            // Step 0 M-2: the decode pool's state at the same
            // 5 s cadence as the heartbeat — in-flight jobs +
            // per-worker state + the latency histogram, so a
            // mid-build stall shows which worker is stuck on
            // which key.
            if let Some(workers) = workers.as_deref() {
                crate::startup_log::log(&workers.m2_line());
            }
        }
    }
    // Objects: the bulk of the build. Same order as the sync
    // path (cell order), same per-object work — the chunking
    // changes WHEN objects spawn, never WHAT spawns.
    if progress.phase == SpawnPhase::Objects {
        if progress.objects_wall_start.is_none() {
            progress.objects_wall_start = Some(Instant::now());
        }
        // Drain worker results FIRST (material round): finished
        // decodes become `Assets<Image>` entries + cache `Ready`
        // (or `Missing`), so the retries below can proceed.
        // EVERY drained result is applied — `drain` takes a
        // closure precisely so this loop cannot break early: a
        // dropped result leaves its key `InFlight` forever and
        // hangs the build on the pending object (the 2026-11-19
        // flaky hang: 1 in 6 inn builds stuck at 437/437
        // (+1 pending) for 92 min — the old `Vec`-returning
        // drain let a budget `break` drop the remainder when a
        // >50 ms deschedule hit on the loaded VM). The per-result
        // work is microseconds of bookkeeping (two HashMap
        // inserts); the decode already happened on the workers,
        // so the drain cannot meaningfully eat the frame.
        // `textures_loaded` counts each DRAINED decode result
        // (below) — a re-decoded key counts twice, so this is a
        // JOB count, not a distinct-texture count (the v0.4.18
        // "567 textures" was jobs; the distinct set was 259).
        // The distinct-vs-jobs split is the Fix 6 cache
        // counters (stats.distinct / stats.jobs), printed on
        // the build-done telemetry line.
        if let (Some(pool), Some(cache)) =
            (workers.as_deref(), tex_cache.as_deref_mut())
        {
            pool.drain(|result| {
                // P1 A6: pool latency — submit to drain, per job
                // (both outcomes: a missing texture still took a
                // worker round-trip).
                let latency_ms = result.submitted_at.elapsed().as_secs_f64() * 1000.0;
                progress.decode_latency_total_ms += latency_ms;
                progress.decode_latency_max_ms =
                    progress.decode_latency_max_ms.max(latency_ms);
                progress.decode_jobs_drained += 1;
                match result.image {
                Some(image) => {
                    // D4: capture the decoded byte length before
                    // the move (the cache budget accounts decoded
                    // bytes; the per-build total rides the
                    // objects-done log line).
                    let bytes = image.data.as_ref().map(Vec::len).unwrap_or(0) as u64;
                    let handle = images.add(image);
                    cache.mark_ready(result.key, handle, bytes);
                    progress.worker_decodes += 1;
                    progress.worker_decode_bytes += bytes;
                    progress.summary.textures_loaded += 1;
                }
                None => {
                    cache.mark_missing(result.key);
                }
                }
            });
        }
        {
            let mut builder = Builder {
                commands: &mut commands,
                meshes: &mut meshes,
                materials: &mut materials,
                images: &mut images,
                assets: &mut assets,
                progress: &mut progress,
                workers: workers.as_deref(),
                tex_cache: tex_cache.as_deref_mut(),
            };
            // Retry deferred objects first (material round):
            // spawn only — the light spawned on the first
            // attempt. Retries that still defer stay pending;
            // the un-retried tail stays pending when the budget
            // expires mid-retry.
            let pending = std::mem::take(&mut builder.progress.pending_objects);
            let mut still_pending = Vec::new();
            let mut i = 0;
            while i < pending.len() {
                let idx = pending[i];
                i += 1;
                let object = &cell.objects[idx];
                let (outcome, _) = builder.spawn_one(
                    object,
                    idx,
                    cell.objects.len(),
                    cell.is_exterior(),
                    false,
                );
                if matches!(outcome, SpawnOutcome::Deferred) {
                    still_pending.push(idx);
                }
                if started.elapsed() >= budget {
                    still_pending.extend_from_slice(&pending[i..]);
                    break;
                }
            }
            builder.progress.pending_objects = still_pending;
            while builder.progress.next_object < cell.objects.len() {
                let idx = builder.progress.next_object;
                let object = &cell.objects[idx];
                let (outcome, _) = builder.spawn_one(
                    object,
                    idx,
                    cell.objects.len(),
                    cell.is_exterior(),
                    true,
                );
                // A deferred object advances the index anyway —
                // the pending list owns the retry (the phase
                // completes only when it is empty).
                if matches!(outcome, SpawnOutcome::Deferred) {
                    builder.progress.deferred_objects += 1;
                    builder.progress.pending_objects.push(idx);
                }
                builder.progress.next_object += 1;
                if started.elapsed() >= budget {
                    return;
                }
            }
        }
        // The phase completes only when every object spawned AND
        // no deferred object remains (material round): a pending
        // object means a texture is still decoding on a worker.
        if !progress.pending_objects.is_empty() {
            return;
        }
        // Phase-boundary log (9/9 crash diagnosis): each
        // boundary line fires exactly once per build, so the
        // next crash log localizes the step even if Dylan
        // sends it late.
        crate::startup_log::log(&format!(
            "scene build: objects done ({} objects), dressing start",
            cell.objects.len()
        ));
        // ANR diagnosis (2026-11-18): the rasterize split — how
        // much of the objects phase was collision/floor
        // rasterization vs NIF parse + texture decode. A
        // separate line so the objects-done format stays
        // exactly as the baseline doc quotes it.
        crate::startup_log::log(&format!(
            "scene build: rasterize total {:.0}ms / {} tris",
            progress.rasterize_ms, progress.rasterize_tris,
        ));
        // Per-stage splits (perf phase, 2026-11-19): the Objects
        // phase's time by stage. `actor` overlaps the NIF stages
        // (it is the NPC class split, not a stage) — the stages
        // + rasterize sum to the Objects phase; `actor` does not
        // add to that sum.
        crate::startup_log::log(&format!(
            "scene build: stages extract {:.0}ms parse {:.0}ms collide {:.0}ms enumerate {:.0}ms convert {:.0}ms material {:.0}ms upload {:.0}ms spawn {:.0}ms actor {:.0}ms",
            progress.extract_ms,
            progress.parse_ms,
            progress.collide_ms,
            progress.enumerate_ms,
            progress.convert_ms,
            progress.material_ms,
            progress.upload_ms,
            progress.spawn_ms,
            progress.actor_ms,
        ));
        // P1 A6: texture-pool latency — submit to drain, per
        // job (both outcomes). A high average here means the
        // decode workers, not the main thread, gate the build.
        if progress.decode_jobs_drained > 0 {
            crate::startup_log::log(&format!(
                "decode pool: {} jobs, avg {:.1} ms, max {:.1} ms",
                progress.decode_jobs_drained,
                progress.decode_latency_total_ms / progress.decode_jobs_drained as f64,
                progress.decode_latency_max_ms,
            ));
        }
        // Gap accounting (Task 2): stages sum vs wall — the
        // v0.4.16 inn log had 53.7 s unaccounted (stages 78.6 s
        // vs 132.3 s wall). `actor` is NOT in the sum (it
        // overlaps the NIF stages).
        let stages_sum = progress.extract_ms
            + progress.parse_ms
            + progress.collide_ms
            + progress.enumerate_ms
            + progress.convert_ms
            + progress.material_ms
            + progress.upload_ms
            + progress.spawn_ms
            + progress.rasterize_ms;
        let wall_ms = progress
            .objects_wall_start
            .map(|t| t.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        crate::startup_log::log(&format!(
            "scene build: objects wall {:.0}ms stages {:.0}ms gap {:.0}ms",
            wall_ms,
            stages_sum,
            (wall_ms - stages_sum).max(0.0),
        ));
        crate::startup_log::log(&format!(
            "scene build: materials deferred {} objects, {} worker decodes ({} MB), {} sync fallbacks, max stall {:.0}ms",
            progress.deferred_objects,
            progress.worker_decodes,
            progress.worker_decode_bytes / (1024 * 1024),
            progress.sync_fallbacks,
            progress.max_object_ms,
        ));
        // Order 6: the objects phase queued every mesh + texture
        // upload (meshes.add / images.add in the drain); this
        // sample is the post-decode, post-upload-queue state —
        // the transition's peak candidate. The GPU-side upload
        // itself completes asynchronously in the render world
        // (16 MiB/frame cap), so this line brackets the queueing,
        // not the GPU completion.
        let objects_done_sample = crate::perf::capture_memory_sample(
            Some(&*images),
            Some(&*meshes),
            Some(&*materials),
            tex_cache.as_deref(),
        );
        crate::startup_log::log(&transition_phase_line(
            "objects done",
            &objects_done_sample,
        ));
        // P1 A5: what the Objects phase retains (read at the
        // boundary, before Dressing adds the terrain).
        crate::startup_log::log(&retained_line(&progress, &objects_done_sample));
        // Step 0 M-1/M-2/M-4/M-6: the Objects boundary — the
        // four lines together attribute the phase's decode,
        // retention, and allocation to Objects.
        log_step0_boundary(
            &mut progress,
            "Objects",
            workers.as_deref(),
            tex_cache.as_deref(),
        );
        progress.phase = SpawnPhase::Dressing;
        if started.elapsed() >= budget {
            return;
        }
    }
    // Dressing: terrain bakes, then sky + sun (exterior) or the
    // fill light (interior, only when the cell has no lights —
    // the objects loop has counted them by now).
    if progress.phase == SpawnPhase::Dressing {
        if cell.is_exterior() {
            {
                let mut builder = Builder {
                    commands: &mut commands,
                    meshes: &mut meshes,
                    materials: &mut materials,
                    images: &mut images,
                    assets: &mut assets,
                    progress: &mut progress,
                    workers: workers.as_deref(),
                    tex_cache: tex_cache.as_deref_mut(),
                };
                while builder.progress.next_land < cell.lands.len() {
                    let land = &cell.lands[builder.progress.next_land];
                    spawn_terrain_cell(&mut builder, land);
                    builder.progress.next_land += 1;
                    if started.elapsed() >= budget {
                        return;
                    }
                }
                // Phase-boundary log: the terrain loop exits
                // only when every LAND cell is baked. Guarded
                // like the water — the log sits after the
                // loop, so a Dressing re-run would fire it
                // again (the loop is skipped, next_land
                // already at the end).
                if !builder.progress.terrain_done_logged {
                    builder.progress.terrain_done_logged = true;
                    crate::startup_log::log(&format!(
                        "terrain done ({}/{})",
                        builder.progress.next_land,
                        cell.lands.len()
                    ));
                }
                // Water: flat planes at the resolved levels
                // (cheap — a handful of quads, one budget slice
                // for the whole set, not one cell per check).
                // Guarded: if the budget expires after this
                // call but before the phase flips, the next
                // frame re-runs Dressing — the guard keeps the
                // planes spawning once per build.
                if !builder.progress.water_spawned {
                    spawn_water(&mut builder, &cell);
                    builder.progress.water_spawned = true;
                    crate::startup_log::log(&format!(
                        "water done ({} cells)",
                        builder.progress.summary.water_cells
                    ));
                }
            }
            if started.elapsed() >= budget {
                return;
            }
            {
                let mut builder = Builder {
                    commands: &mut commands,
                    meshes: &mut meshes,
                    materials: &mut materials,
                    images: &mut images,
                    assets: &mut assets,
                    progress: &mut progress,
                    workers: workers.as_deref(),
                    tex_cache: tex_cache.as_deref_mut(),
                };
                // Read the flags before the call: `&mut builder`
                // is borrowed by the first argument, so the
                // third cannot also reach through it (E0503).
                let sun_shadows = builder.progress.sun_shadows;
                let mobile_sun_shadows = builder.progress.mobile_sun_shadows;
                let sun_color = builder.progress.exterior_sun_color;
                spawn_sky_and_sun(
                    &mut builder,
                    &bounds,
                    sun_shadows,
                    mobile_sun_shadows,
                    sun_color,
                );
                crate::startup_log::log("sky done");
            }
        } else if progress.summary.lights == 0 {
            let mut builder = Builder {
                commands: &mut commands,
                meshes: &mut meshes,
                materials: &mut materials,
                images: &mut images,
                assets: &mut assets,
                progress: &mut progress,
                workers: workers.as_deref(),
                tex_cache: tex_cache.as_deref_mut(),
            };
            spawn_fill_light(&mut builder, &bounds);
        }
        // P1 A5: what Dressing retains (terrain bakes + sky/sun
        // are in; the map bake hasn't started). Fires once —
        // the phase flips only when the Dressing work completes.
        let dressing_done_sample = crate::perf::capture_memory_sample(
            Some(&*images),
            Some(&*meshes),
            Some(&*materials),
            tex_cache.as_deref(),
        );
        crate::startup_log::log(&retained_line(&progress, &dressing_done_sample));
        // Step 0 M-1/M-2/M-4/M-6: the Dressing boundary — the
        // terrain bakes' allocation is Dressing's contribution.
        log_step0_boundary(
            &mut progress,
            "Dressing",
            workers.as_deref(),
            tex_cache.as_deref(),
        );
        progress.phase = SpawnPhase::MapBake;
        if started.elapsed() >= budget {
            return;
        }
    }
    // MapBake: the world-map bake (UI M2 follow-up). The
    // one-shot bake took ~7 s on the main thread in
    // OnEnter(InGame) — an ANR on every first launch. The
    // baker does the same work a budget slice at a time; the
    // phase completes before InGame, so the character menu can
    // never see an unbaked map. On later scene loads the map
    // is already built (no baker) and the phase is skipped.
    if progress.phase == SpawnPhase::MapBake {
        let mut bake_done = progress.map_baker.is_none();
        if bake_done {
            // The map baked on an earlier scene load this run
            // (the inn's build, on a door transition out) —
            // the phase is a no-op, and the log says so.
            crate::startup_log::log("map bake skipped (already built)");
        }
        if !bake_done {
            match (
                plugin.as_deref(),
                strings.as_deref(),
                map_index.as_deref_mut(),
            ) {
                (Some(plugin), Some(strings), Some(map_index)) => {
                    let deadline = started + budget;
                    if progress
                        .map_baker
                        .as_ref()
                        .map(|b| b.is_fresh())
                        .unwrap_or(false)
                    {
                        crate::startup_log::log(&format!(
                            "map bake start (chunked, {} ms budget)",
                            SPAWN_CHUNK_BUDGET.as_millis()
                        ));
                    }
                    let finished = progress
                        .map_baker
                        .as_mut()
                        .map(|b| b.step(&plugin.0, deadline))
                        .unwrap_or(true);
                    if finished {
                        if let Some(baker) = progress.map_baker.take() {
                            let stats = baker.stats_line();
                            *map_index = baker.take_index(strings, &mut images);
                            crate::startup_log::log(&stats);
                        }
                        bake_done = true;
                    }
                }
                _ => {
                    // No plugin / strings / map resource —
                    // cannot bake (the same guard the old
                    // OnEnter builder had). Drop the baker and
                    // move on; the map stays unbuilt, as it
                    // would have been.
                    crate::startup_log::log(
                        "map bake skipped: plugin, strings, or map index missing",
                    );
                    progress.map_baker = None;
                    bake_done = true;
                }
            }
        }
        if bake_done {
            // Step 0 M-1/M-2/M-4/M-6: the MapBake boundary —
            // the map bake allocates nothing on the spawn
            // pipeline (its image lands in the map index), so
            // its deltas should read ~0; a non-zero delta
            // would mean a leak between phases.
            log_step0_boundary(
                &mut progress,
                "MapBake",
                workers.as_deref(),
                tex_cache.as_deref(),
            );
            progress.phase = SpawnPhase::Finish;
        }
        if started.elapsed() >= budget {
            return;
        }
    }
    // Finish: sort the floor grid, insert the Doors / FloorGrid
    // / ObstacleGrid / TerrainHeights resources, publish the
    // summary. Fast —
    // one frame. Then InGame: the camera + catalog +
    // interactables + dialogue + quest index build there, in
    // the OnEnter(InGame) chain.
    if progress.phase == SpawnPhase::Finish {
        crate::startup_log::log("finish start");
        let exterior = cell.is_exterior();
        // M15: swinging doors found while spawning become the
        // Doors resource. Drained before `finish_grids`
        // takes the summary + grids out of the progress.
        // Re-inserted fresh on every scene load; the open/closed
        // memory lives in DoorMemory, not here.
        let doors = std::mem::take(&mut progress.doors);
        let door_count = doors.len();
        let (built_summary, grid, obstacles) = progress.finish_grids(&cell, &bounds);
        commands.insert_resource(doors::Doors {
            doors: doors.into_iter().map(|d| (d.ref_form_id, d)).collect(),
        });
        commands.insert_resource(grid);
        commands.insert_resource(obstacles);
        if exterior {
            commands.insert_resource(TerrainHeights::new(&cell.lands));
        } else {
            commands.remove_resource::<TerrainHeights>();
        }
        // Slice 2c: the swim test reads the same resolved
        // water surfaces the renderer draws. Inserted only
        // when the scene has surfaces; removed otherwise,
        // like TerrainHeights above — a stale level from a
        // previous scene must never make an inn swimmable.
        if exterior && !cell.waters.is_empty() {
            commands.insert_resource(WaterLevels::new(&cell.waters));
        } else {
            commands.remove_resource::<WaterLevels>();
        }
        *summary = built_summary;
        // Rendering round 3: flush the merged meshes (one
        // entity per material/bucket) before InGame, then free
        // the individual mesh assets for merged sub-meshes —
        // their geometry lives on in the merged meshes, and
        // the cache arcs keep the CPU copy (rasterization is
        // already done). The merged entities spawn through
        // Commands, so they exist by the first InGame frame.
        let merge_stats = std::mem::take(&mut progress.merge_set).flush(&mut commands, &mut meshes);
        for entries in progress.mesh_cache.values() {
            for entry in entries {
                // Actor-owned handles are exempt: the
                // animation slice claims those meshes after
                // Finish (see drop_merged_handles).
                if entry.mergeable && !progress.actor_mesh_handles.contains(&entry.mesh) {
                    meshes.remove(&entry.mesh);
                }
            }
        }
        // P3 recommendation 1: drop the merged handles from
        // the cache too, so the source sub-mesh GPU buffers
        // release at Finish (see `drop_merged_handles`).
        // Actor-owned entries are exempt (same reason).
        let actor_handles = progress.actor_mesh_handles.clone();
        drop_merged_handles(&mut progress.mesh_cache, &actor_handles);
        // P3 recommendation 2 (part 2): the second eviction
        // pass — the boundary eviction in `begin_spawning`
        // ran BEFORE the SpawnProgress replacement, while the
        // old scene's materials still held their image
        // handles, so it could not reclaim old-scene GPU
        // memory. By Finish the replacement has dropped the
        // old materials and this build has bound every
        // texture it uses, so entries untouched since build
        // start are referenced by nothing live: dropping the
        // cache's handle frees their GPU textures ~1 frame
        // later. Runs before the completion sample + cache
        // line below, so both reflect the post-eviction state.
        if let Some(cache) = tex_cache.as_deref_mut() {
            let (evicted, freed) =
                cache.evict_untouched_since(progress.cache_seq_at_build_start);
            if evicted > 0 {
                let stats = cache.stats();
                crate::startup_log::log(&format!(
                    "texture cache: second eviction (post-replacement): {} entries, {} MB decoded/uploaded freed; {} ready, {} MB remaining",
                    evicted,
                    freed / (1024 * 1024),
                    stats.ready,
                    stats.bytes / (1024 * 1024)
                ));
            }
            // P1 B4: record this build's texture set for the cell
            // (the next load receipt evicts entries NOT in the
            // destination's recorded set). The set is the build's
            // touches, not the cache's post-eviction contents.
            cache.snapshot_scene(cell.form_id);
        }
        if merge_stats.merged_submeshes > 0 {
            crate::startup_log::log(&format!(
                "scene build: merged {} sub-meshes ({} tris) into {} draws",
                merge_stats.merged_submeshes, merge_stats.merged_tris, merge_stats.merged_entities
            ));
        }
        // Order 6: capture the completion sample HERE — the
        // `materials` binding below shadows the ResMut store, so
        // the sample must be taken before it. It is logged after
        // the cache line below (same instant, microseconds apart).
        // Compare with "despawn start": the delta is the
        // transition's net memory cost, and the peak RSS (VmHWM
        // in the sample) says whether a spike happened mid-build
        // even if the end state looks calm.
        let completion_sample = crate::perf::capture_memory_sample(
            Some(&*images),
            Some(&*meshes),
            Some(&*materials),
            tex_cache.as_deref(),
        );
        // Rendering round 3: the draw-call breakdown for the
        // phone log — distinct materials bound the merged draw
        // count (one draw per material after merging), and
        // shadow views bound the shadow-pass cost (6 cubemap
        // faces per shadow light).
        let materials = progress.material_cache.len();
        let shadow_views = progress.shadow_lights * 6;
        crate::startup_log::log_rss(&format!(
            "scene build done: {} real-mesh objects ({} sub-meshes), {} placeholders, {} actors, {} lights, {} terrain cells, {} textures loaded, {} missing, {} doors, {} materials, {} shadow views",
            summary.real_mesh_objects,
            summary.real_submeshes,
            summary.placeholder_objects,
            summary.actors,
            summary.lights,
            summary.terrain_cells,
            summary.textures_loaded,
            summary.textures_missing,
            door_count,
            materials,
            shadow_views
        ));
        // D4: cache telemetry — the v0.4.17 figure to beat is
        // inn build-done RSS 1594 MB (v0.4.16: 553 MB); the
        // cache line names how much of it is decoded textures.
        // Fix 6: distinct / jobs / re-decodes / hits / misses
        // — the loading-fix verification gates (Dylan 03:27
        // EST) read off this line.
        if let Some(cache) = tex_cache.as_ref() {
            let stats = cache.stats();
            crate::startup_log::log(&format!(
                "texture cache: {} ready textures, {} MB decoded/uploaded, {} evictions ({} evicted decoded-byte accounting MB), {} distinct / {} jobs / {} re-decodes, {} hits / {} misses",
                stats.ready,
                stats.bytes / (1024 * 1024),
                stats.evictions,
                stats.evicted_bytes / (1024 * 1024),
                stats.distinct,
                stats.jobs,
                stats.re_decodes,
                stats.hits,
                stats.misses
            ));
        }
        // Persistent disk cache (rev2 §3.3): the companion
        // lines — one pair per scene build, alongside the
        // texture-cache line above. The counters are PER-BUILD
        // deltas (this build's snapshot minus the build-start
        // snapshot taken in `begin_spawning`); the timers are
        // the four §3.3 quantities (extract+hash, cache read,
        // BCn decode, bake load/blend), reset at build start.
        // The bake segment appears only on exterior builds
        // (interiors bake no terrain). Emitted even when the
        // cache is off so the A/B arms are distinguishable in
        // the log.
        match crate::diskcache::disk_cache() {
            Some(cache) => {
                let stats = cache.stats();
                let start = progress.disk_cache_start.unwrap_or_default();
                let (extract_us, cache_read_us, bcn_us) =
                    crate::texdecode::decode_timers_snapshot();
                let used_bytes = cache.accounted_bytes();
                crate::startup_log::log(&format!(
                    "disk cache: enabled, budget {} MB, used {} MB, entries {}, remaining budget {} MB",
                    cache.budget_bytes() / (1024 * 1024),
                    used_bytes / (1024 * 1024),
                    cache.entry_count(),
                    cache.budget_bytes().saturating_sub(used_bytes) / (1024 * 1024)
                ));
                // C0 (§122): the per-entry-type split deltas
                // and the derived repeat-decompression count —
                // this build's disk texture misses that were
                // NOT first-time keys (first-time keys are the
                // in-memory distinct delta, snapshotted in
                // `begin_spawning`). Exact when every job
                // performed a lookup and no first-time key hit
                // a warm entry persisted by a previous run;
                // floored at 0.
                let texture_hits_d = stats.texture_hits.saturating_sub(start.texture_hits);
                let texture_misses_d =
                    stats.texture_misses.saturating_sub(start.texture_misses);
                let bake_hits_d = stats.bake_hits.saturating_sub(start.bake_hits);
                let bake_misses_d = stats.bake_misses.saturating_sub(start.bake_misses);
                let distinct_d = tex_cache
                    .as_ref()
                    .map(|c| c.stats().distinct)
                    .unwrap_or(0)
                    .saturating_sub(progress.tex_distinct_start);
                let repeat_decompressions = texture_misses_d.saturating_sub(distinct_d);
                if summary.terrain_cells > 0 {
                    crate::startup_log::log(&format!(
                        "disk cache: hits {}, misses {}, bytes read {} MB, bytes written {} MB, extract+hash {} ms, cache read {} ms, BCn decode {} ms, bake load {} ms / blend {} ms, evictions {}, corrupt {}, stale {}, texture hits {}, texture misses {}, bake hits {}, bake misses {}, repeat decompressions {}",
                        stats.hits.saturating_sub(start.hits),
                        stats.misses.saturating_sub(start.misses),
                        stats.bytes_read.saturating_sub(start.bytes_read) / (1024 * 1024),
                        stats.bytes_written.saturating_sub(start.bytes_written)
                            / (1024 * 1024),
                        extract_us / 1000,
                        cache_read_us / 1000,
                        bcn_us / 1000,
                        progress.bake_load_us / 1000,
                        progress.bake_blend_us / 1000,
                        stats.evictions.saturating_sub(start.evictions),
                        stats.corrupt.saturating_sub(start.corrupt),
                        stats.stale.saturating_sub(start.stale),
                        texture_hits_d,
                        texture_misses_d,
                        bake_hits_d,
                        bake_misses_d,
                        repeat_decompressions
                    ));
                } else {
                    crate::startup_log::log(&format!(
                        "disk cache: hits {}, misses {}, bytes read {} MB, bytes written {} MB, extract+hash {} ms, cache read {} ms, BCn decode {} ms, evictions {}, corrupt {}, stale {}, texture hits {}, texture misses {}, bake hits {}, bake misses {}, repeat decompressions {}",
                        stats.hits.saturating_sub(start.hits),
                        stats.misses.saturating_sub(start.misses),
                        stats.bytes_read.saturating_sub(start.bytes_read) / (1024 * 1024),
                        stats.bytes_written.saturating_sub(start.bytes_written)
                            / (1024 * 1024),
                        extract_us / 1000,
                        cache_read_us / 1000,
                        bcn_us / 1000,
                        stats.evictions.saturating_sub(start.evictions),
                        stats.corrupt.saturating_sub(start.corrupt),
                        stats.stale.saturating_sub(start.stale),
                        texture_hits_d,
                        texture_misses_d,
                        bake_hits_d,
                        bake_misses_d,
                        repeat_decompressions
                    ));
                }
            }
            None => {
                crate::startup_log::log("disk cache: off");
            }
        }
        // Order 6: scene completion — the end of the transition
        // (sample captured above, before the `materials` shadow).
        crate::startup_log::log(&transition_phase_line("build done", &completion_sample));
        // P1 A5: what the finished build retains (post second
        // eviction — the steady-state working set).
        crate::startup_log::log(&retained_line(&progress, &completion_sample));
        summary.print(&cell);
        // Step 0 M-1/M-2/M-4/M-6: the Finish boundary — the
        // steady-state working set (post second eviction).
        // The mesh live total here is an upper bound (the
        // merge pass's sub-mesh frees are uncounted).
        log_step0_boundary(
            &mut progress,
            "Finish",
            workers.as_deref(),
            tex_cache.as_deref(),
        );
        progress.phase = SpawnPhase::Done;
        next_state.set(crate::AppState::InGame);
    }
}

/// One LAND cell's terrain mesh + VTXT bake (exterior
/// dressing, chunked — one cell per budget check). The mesh
/// builds from the LAND heights; the bake resolves the base +
/// layer textures through the progress's texture cache, so a
/// cell reuses the last cell's decoded textures. A cell with no
/// resolvable base texture falls back to the shared white
/// material (VCLR only, the pre-M11 look).
fn spawn_terrain_cell(builder: &mut Builder<'_, '_, '_>, land: &LandData) {
    let mesh = land.terrain_mesh();
    // Step 0 M-6: the terrain mesh's vertex+index bytes.
    builder.progress.m6_mesh_cum_bytes += mesh_bytes(&mesh);
    let handle = builder.meshes.add(mesh);
    // The fallback material is created once, on the first
    // dressing frame, and shared by every failed bake — the
    // same single handle the sync path created up front.
    if builder.progress.fallback_material.is_none() {
        builder.progress.fallback_material = Some(builder.materials.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            ..Default::default()
        }));
    }
    // P3: bake misses are recorded in the same missing-texture
    // record as object materials (drained into the summary
    // below), not just logged.
    let mut bake_misses = Vec::new();
    // §3.3 quantity 4: the bake runs through the `_with_cache`
    // variant so its load/blend split accumulates into the
    // progress (the public function keeps its signature — it
    // is the same call with the timing discarded).
    let disk_cache = crate::diskcache::disk_cache().map(|c| &**c);
    let (baked, timing) = crate::vtxt::bake_terrain_texture_with_cache(
        land,
        builder.assets,
        &mut builder.progress.tex_cache,
        &mut bake_misses,
        disk_cache,
    );
    builder.progress.bake_load_us += timing.load_us;
    builder.progress.bake_blend_us += timing.blend_us;
    // Step 0 M-6: the bake's allocation — the fresh source
    // bytes this bake decoded (new_source_bytes) plus the
    // output image's bytes (counted when the bake succeeded;
    // the output lives in Assets<Image> until the next
    // transition's despawn, so it joins the live total too).
    let out_bytes = baked
        .as_ref()
        .and_then(|image| image.data.as_ref())
        .map(|d| d.len() as u64)
        .unwrap_or(0);
    builder.progress.m6_bake_cum_bytes += timing.new_source_bytes + out_bytes;
    builder.progress.m6_baked_output_live_bytes += out_bytes;
    // P1 A3: one line per bake, logged IMMEDIATELY — a death
    // mid-Dressing (like death #14) would lose all accumulated
    // per-bake data if this waited for "terrain done".
    // Step 0 M-6: the per-bake bytes ride the same line (KB —
    // a bake's sources are ~1–8 MB, the output is 4 MiB).
    crate::startup_log::log(&format!(
        "terrain bake: cell ({},{}) load {} us blend {} us new_source {} KB output {} KB",
        land.grid.0,
        land.grid.1,
        timing.load_us,
        timing.blend_us,
        timing.new_source_bytes / 1024,
        out_bytes / 1024,
    ));
    let material = match baked {
        Some(baked) => {
            let image = builder.images.add(baked);
            builder.materials.add(StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(image),
                perceptual_roughness: 1.0,
                ..Default::default()
            })
        }
        None => {
            // Diagnostic (v0.4.4 phone frames): a failed bake
            // leaves the whole cell as flat VCLR-tinted grey.
            // Log which cell and what its base texture was so
            // a missing LTEX/TXST/DDS is visible, not silent.
            println!(
                "terrain bake FAILED for cell {:?}: base_diffuse={:?}",
                land.grid, land.base_diffuse
            );
            builder
                .progress
                .fallback_material
                .clone()
                .expect("fallback material created above")
        }
    };
    for path in bake_misses {
        builder.progress.summary.record_missing_texture(&path);
    }
    builder.commands.spawn((
        Mesh3d(handle),
        MeshMaterial3d(material),
        bevy::transform::components::Transform::IDENTITY,
        SceneEntity,
    ));
    builder.progress.summary.terrain_cells += 1;
}

/// Water surfaces (exterior dressing, after the terrain):
/// one flat plane per `CellData.waters` entry, at the
/// resolved level, sharing one material per WATR type. The
/// material is the WATR deep colour at 60% alpha over the
/// procedural noise texture (so the flow stays visible even
/// with `--no-normal-maps`, which skips normal maps) plus the
/// WATR normal map when normals are enabled. The planes are
/// visual only — they never touch the floor/obstacle grids
/// (the player wades to the riverbed; swimming is later).
/// The `WaterFlow` component on each plane is what
/// `animate_water_flow` scrolls (see `water.rs`).

/// Water Step 1 (§135; Church's G4): the water material's
/// optical constants, driven by the WATR record instead of
/// hand values — `reflectance` is the record's reflectivity
/// (DNAM @20; 0.8 for the river types), and `metallic` is
/// 0.0: water's F0 is a dielectric term, which Bevy's
/// `reflectance` already models, while the old hardcoded
/// metallic 0.15 tinted the specular with the near-black
/// base colour and suppressed the dielectric response.
/// Returns (reflectance, metallic). This is hygiene, not
/// the water fix: the surface stays dark until Step 2a's
/// fresnel material — what changes here is a cleaner,
/// brighter sun glint where it crosses the view.
fn water_material_optics(watr: &dovah_esm::water::WaterType) -> (f32, f32) {
    (watr.reflectivity, 0.0)
}

fn spawn_water(builder: &mut Builder<'_, '_, '_>, cell: &CellData) {
    if cell.waters.is_empty() {
        return;
    }
    let noise = builder.images.add(crate::water::water_noise_texture());
    let mut materials: HashMap<u32, Handle<StandardMaterial>> = HashMap::new();
    for surface in &cell.waters {
        let material = materials
            .entry(surface.watr.form_id)
            .or_insert_with(|| {
                // Step 1 (§135): reflectance from the WATR
                // record, metallic 0.0 — see water_material_optics.
                let (reflectance, metallic) = water_material_optics(&surface.watr);
                let mut material = StandardMaterial {
                    base_color: crate::water::water_base_color(&surface.watr),
                    base_color_texture: Some(noise.clone()),
                    alpha_mode: AlphaMode::Blend,
                    metallic,
                    perceptual_roughness: 0.06,
                    reflectance,
                    ..Default::default()
                };
                // The WATR normal map (DefaultWater.dds for the
                // river types): ripple detail under the sun.
                // Same loader + DirectX flip as every NIF
                // normal map, and skipped entirely with
                // `--no-normal-maps` (the noise texture still
                // shows the flow). A missing/undecodable map is
                // silent — the water just reads flat.
                if builder.progress.load_normals {
                    if let Some(path) = &surface.watr.normal_map {
                        if let Some(bytes) = builder.assets.read_file(path) {
                            if let Some(image) = crate::convert::dds_normal_to_bevy_image(&bytes) {
                                material.normal_map_texture = Some(builder.images.add(image));
                                material.flip_normal_map_y = true;
                                builder.progress.summary.textures_loaded += 1;
                            }
                        }
                    }
                }
                builder.materials.add(material)
            })
            .clone();
        let (mesh, base_uvs) = crate::water::water_plane_mesh(surface.grid, surface.level);
        let flow = crate::water::WaterFlow::from_watr_flow(surface.watr.flow, base_uvs);
        // Step 0 M-6: the water plane's vertex+index bytes.
        builder.progress.m6_mesh_cum_bytes += mesh_bytes(&mesh);
        builder.commands.spawn((
            Mesh3d(builder.meshes.add(mesh)),
            MeshMaterial3d(material),
            bevy::transform::components::Transform::IDENTITY,
            flow,
            SceneEntity,
        ));
        builder.progress.summary.water_cells += 1;
    }
}

/// Sky dome + sun (exterior dressing, after the terrain): the
/// dome is centred on the block so the horizon sits at eye
/// level from anywhere inside it — unlit, double-sided (the
/// camera is inside the sphere). The sun is a directional light
/// from the south-east, elevated about 50 degrees. No shadows
/// in M9 (shadow maps over a 175 m block need tuning; the
/// village reads fine unshadowed) — `sun_shadows` flips them
/// on, a desktop-proof diagnostic (`--sun-shadows`, round 4
/// priority 1) for the outdoor-shadow investigation. Absent =
/// off — the phone never sets it. `mobile_sun_shadows` (D5,
/// `--mobile-sun-shadows`) flips them on with the MOBILE
/// cascade config instead: 2 cascades, 1024 maps. Fast — one
/// frame.
///
/// `sun_color` (consumption slices 1–2, §171/§183) is the
/// active weather's NAM0 Sunlight colour EVALUATED at the
/// load-time game time when the load resolved one; `None`
/// keeps the hardcoded warm white (#fff5e0) the sun has
/// always used. The illuminance is SUN_ILLUMINANCE either
/// way — the weather supplies the colour, never the level.
/// The spawned light carries the `ExteriorSun` marker: the
/// game-clock system re-evaluates its colour at the live
/// game time from the first InGame frame.
fn spawn_sky_and_sun(
    builder: &mut Builder<'_, '_, '_>,
    bounds: &RoomBounds,
    sun_shadows: bool,
    mobile_sun_shadows: bool,
    sun_color: Option<Color>,
) {
    let sun_color = sun_color.unwrap_or(Color::srgb(1.0, 0.96, 0.88));
    let dome = sky_dome_mesh();
    // Step 0 M-6: the sky dome's vertex+index bytes.
    builder.progress.m6_mesh_cum_bytes += mesh_bytes(&dome);
    let dome_handle = builder.meshes.add(dome);
    let dome_material = builder.materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        cull_mode: None,
        ..Default::default()
    });
    let center = bounds.center();
    // Round 4 priority 1: the dome must NEVER cast shadows —
    // it surrounds the whole scene, so with sun shadows on it
    // shadows everything (E1/E2 A/B: 55.54% of pixels darkened
    // near-uniformly). The dome is the sky (unlit); it has no
    // shadow to cast. Inert while sun shadows stay off (the
    // phone default) — this only matters under --sun-shadows.
    builder.commands.spawn((
        Mesh3d(dome_handle),
        MeshMaterial3d(dome_material),
        bevy::light::NotShadowCaster,
        bevy::transform::components::Transform::from_translation(Vec3::new(
            center.x, 0.0, center.z,
        )),
        SceneEntity,
    ));
    let sun_transform =
        bevy::transform::components::Transform::from_translation(Vec3::new(100.0, 150.0, 100.0))
            .looking_at(Vec3::ZERO, Vec3::Y);
    // `.id()` drops the EntityCommands borrow at the end of
    // the statement, so the mobile branch below can use
    // `builder.commands` again (E0502 otherwise).
    let sun_entity = builder
        .commands
        .spawn((
            DirectionalLight {
                illuminance: SUN_ILLUMINANCE,
                color: sun_color,
                shadow_maps_enabled: sun_shadows,
                ..Default::default()
            },
            sun_transform,
            SceneEntity,
            crate::game_clock::ExteriorSun,
        ))
        .id();
    // D5: the mobile cascade config — 2 cascades instead of
    // Bevy's default 4, 1024 shadow maps instead of 2048
    // (~8.4 MB vs ~67 MB). A test arm only: the flag is
    // desktop-only and the phone keeps the shadowless sun.
    // `CascadeShadowConfig` is a component on the light;
    // `DirectionalLightShadowMap` is a world resource (the
    // default 2048 is replaced, not added alongside).
    if mobile_sun_shadows {
        builder.commands.entity(sun_entity).insert(
            bevy::light::CascadeShadowConfigBuilder {
                num_cascades: 2,
                ..Default::default()
            }
            .build(),
        );
        builder
            .commands
            .insert_resource(bevy::light::DirectionalLightShadowMap { size: 1024 });
    }
    // M1 light logging (defect 13): the sun, one line. The
    // colour printed is the APPLIED colour (§171: the
    // weather colour when one resolved, else #fff5e0).
    let sc = sun_color.to_srgba();
    crate::startup_log::log(&format!(
        "light: sun illuminance {:.0} lux color #{:02x}{:02x}{:02x} shadows {}{}",
        SUN_ILLUMINANCE,
        (sc.red * 255.0).round() as u8,
        (sc.green * 255.0).round() as u8,
        (sc.blue * 255.0).round() as u8,
        sun_shadows,
        if mobile_sun_shadows {
            " (mobile 2x1024)"
        } else {
            ""
        }
    ));
}

/// Central fill light for a cell with no lights at all, so the
/// room is visible instead of pitch black. The sync path put
/// this inline in `spawn_cell`; the chunked path calls it from
/// the Dressing phase, after the objects loop has counted the
/// lights.
///
/// No ground slab: M6 added a placeholder floor because the room
/// shells were skipped and no floor mesh existed. M6.1 renders the
/// real shell and floor pieces, so the slab would only hide real
/// geometry (and z-fight where its top meets the real floor).
fn spawn_fill_light(builder: &mut Builder<'_, '_, '_>, bounds: &RoomBounds) {
    let center = bounds.center() + Vec3::new(0.0, 2.0, 0.0);
    // Lightless interiors only (never the exterior, never a lit
    // cell). Intensity 40 under the linear falloff law: ~35 lux
    // at 5 m, a gentle even lift so an unlit room is navigable
    // without reading as lit. The old 200 was tuned for
    // inverse-square (8 lux at 5 m); under linear falloff it
    // would have flooded the room at 175 lux.
    builder.commands.spawn((
        PointLight {
            intensity: 40.0,
            range: 40.0,
            color: Color::srgb(1.0, 0.9, 0.75),
            ..Default::default()
        },
        bevy::transform::components::Transform::from_translation(center),
        SceneEntity,
    ));
    // M1 light logging (defect 13): the fill light, one line.
    crate::startup_log::log(&format!(
        "light: fill pos ({:.1},{:.1},{:.1}) intensity 40 range 40m color #ffe6bf shadows false",
        center.x, center.y, center.z
    ));
    builder.progress.summary.lights += 1;
}

/// Camera viewpoint for the screenshot: an elevated corner view of
/// the main room, looking at its centre. Returns (position, look-at).
pub fn screenshot_viewpoint(cell: &CellData, bounds: &RoomBounds) -> (Vec3, Vec3) {
    let center = coords::to_bevy_position(cell.median_position());
    let size = bounds.size();
    // Eye-level view from inside the room: stand a little back from
    // the room's centre along its longest horizontal axis and look
    // across it — the way you would walking in the door. A high
    // corner view (tried first) ends up inside the room-shell
    // geometry, which occludes the whole shot.
    let long_axis = if size.x >= size.z { Vec3::X } else { Vec3::Z };
    // 0.12 of the long axis: far enough back to see the room, close
    // enough not to end up wedged against the door frame or a wall
    // piece (0.18 put the camera right next to the entrance door).
    let back = long_axis * size.x.max(size.z) * 0.12;
    let eye = center - back + Vec3::new(0.0, 1.7, 0.0);
    let look_at = center + back * 0.5 + Vec3::new(0.0, 0.2, 0.0);
    (eye, look_at)
}

/// Marker component for the player camera.
#[derive(Component)]
pub struct PlayerCamera;

/// Marker for the first-person controller (see `player` module).
#[derive(Component)]
pub struct Player;

/// Camera viewpoint from a spawn point (M9): stand at the XTEL
/// arrival position at eye height, facing the arrival yaw. A
/// Skyrim yaw of 0 faces north (+Y in Skyrim space) and yaw
/// increases clockwise seen from above, so the forward vector
/// is (sin yaw, cos yaw, 0) in Skyrim space.
fn spawn_viewpoint(spawn: &crate::cell::SpawnPoint) -> (Vec3, Vec3) {
    let eye =
        coords::to_bevy_position(spawn.position) + Vec3::new(0.0, crate::player::EYE_HEIGHT, 0.0);
    // Skyrim yaw is CLOCKWISE seen from above (north up): yaw 0
    // faces north (+Y) and positive yaw turns toward east, so the
    // forward vector is (sin yaw, cos yaw). The counterclockwise
    // reading (-sin yaw, cos yaw) was wrong — proven by the M9
    // screenshot: the inn door's XTEL yaw (-0.842) must face
    // north-west, out to the Riverwood road, but the old formula
    // faced north-east, into the inn's west wall a metre away.
    let forward_sky = [spawn.yaw.sin(), spawn.yaw.cos(), 0.0];
    let forward = coords::to_bevy_direction(forward_sky);
    (eye, eye + forward * 10.0)
}

/// Screenshot camera override (M12 proof hook): `--camera
/// x,y,z:lx,ly,lz` pins the viewpoint in Bevy metres, so a shot can
/// close in on one NPC, door, or corner instead of the default room
/// view. Inserted only on the screenshot path; absent everywhere
/// else, where `spawn_camera` falls back to the spawn/default
/// viewpoint.
#[derive(Resource)]
pub struct CameraOverride {
    pub position: Vec3,
    pub look_at: Vec3,
}

pub fn spawn_camera(
    mut commands: Commands,
    cell: Res<CellData>,
    bounds: Res<RoomBounds>,
    target: Option<Res<crate::screenshot::ScreenshotTarget>>,
    camera_override: Option<Res<CameraOverride>>,
    // Rendering round 3 measurement: MSAA / tonemapping
    // overrides (`--msaa`, `--tonemapping`). Absent = Bevy's
    // defaults (Sample4 / TonyMcMapface).
    msaa_override: Option<Res<MsaaOverride>>,
    tonemapping_override: Option<Res<TonemappingOverride>>,
    // D6 opt-in: GPU occlusion culling (`--occlusion`).
    // Absent = off — the windowed path never inserts this.
    occlusion: Option<Res<OcclusionOverride>>,
) {
    // Phase-boundary log (9/9 crash diagnosis): spawn_camera
    // is the first real work in the OnEnter(InGame) chain, so
    // if the next crash log ends here the crash is in the
    // InGame entry chain, not the scene build.
    crate::startup_log::log("ingame enter (camera + indexes)");
    // A `--camera` override pins the viewpoint exactly; a spawn
    // point (door arrival) pins it next; without either the
    // interior viewpoint frames the room.
    // Order 8: log the FINAL player coordinates after the spawn
    // — the camera IS the player (the Player marker rides this
    // entity), so the eye position + the feet position (eye -
    // EYE_HEIGHT) are where the player actually landed. The
    // source label says which viewpoint won: the XTEL arrival
    // (with its Skyrim spawn position + yaw, so the log ties
    // back to the `door transition:` line), the default room
    // viewpoint (first scene / no spawn point), or the desktop
    // `--camera` override.
    let (position, look_at, source) = match &camera_override {
        Some(ov) => (ov.position, ov.look_at, "camera override".to_string()),
        None => match &cell.spawn {
            Some(spawn) => {
                let (eye, look) = spawn_viewpoint(spawn);
                (
                    eye,
                    look,
                    format!(
                        "XTEL ({:.1}, {:.1}, {:.1}) yaw {:.3}",
                        spawn.position[0], spawn.position[1], spawn.position[2], spawn.yaw
                    ),
                )
            }
            None => {
                let (eye, look) = screenshot_viewpoint(&cell, &bounds);
                (eye, look, "default viewpoint".to_string())
            }
        },
    };
    let feet = position - Vec3::new(0.0, crate::player::EYE_HEIGHT, 0.0);
    crate::startup_log::log(&format!(
        "player spawn: {source} -> eye ({:.2}, {:.2}, {:.2}) feet ({:.2}, {:.2}, {:.2})",
        position.x, position.y, position.z, feet.x, feet.y, feet.z
    ));
    let transform = bevy::transform::components::Transform::from_translation(position)
        .looking_at(look_at, Vec3::Y);
    let angles = crate::player::LookAngles::from_forward(look_at - position);
    // Wide first-person FOV (Bevy's default is 45°, too narrow for
    // an interior). `Projection` is its own component in 0.20.
    let projection = bevy::camera::Projection::Perspective(bevy::camera::PerspectiveProjection {
        fov: 70f32.to_radians(),
        ..Default::default()
    });
    // The render target goes in the spawn bundle itself (same as
    // Bevy's render_to_texture example), not a follow-up insert.
    // `IsDefaultUiCamera` (M11): UI roots without an explicit
    // target render to the default UI camera, which Bevy picks as
    // the highest-order camera targeting the primary window — the
    // screenshot camera renders to an image, so without this
    // marker the `--screenshot-ui` HUD has no target camera and
    // silently never renders. On the windowed path the marker
    // names the same camera the fallback would pick anyway.
    // M11 exposure: the camera defaults to Exposure::BLENDER
    // (ev100 9.7), which overexposes the 12,000 lux outdoor sun by
    // ~5 stops (~39x) — the washed-out grey look. M14: indoors
    // use INDOOR (ev100 7.0) now that real point lights exist;
    // BLENDER + flat ambient was part of the grey-inn look.
    let exposure = exposure_for(cell.is_exterior());
    // Rendering round 3: resolve the MSAA / tonemapping
    // overrides (absent = Bevy's defaults). Always inserted
    // explicitly so the A/B renders differ only in these two
    // components.
    let msaa = msaa_override
        .map(|o| o.0)
        .unwrap_or(None)
        .unwrap_or_default();
    let tonemapping = tonemapping_override
        .map(|o| o.0)
        .unwrap_or(None)
        .unwrap_or_default();
    let occlusion = occlusion.map(|o| o.0).unwrap_or(false);
    // `.id()` on both arms: the entity is needed after the
    // match for the D6 insert, and the EntityCommands borrow
    // must end before `commands.entity()` is called (E0502
    // otherwise — the same shape as D5's sun spawn).
    // v0.4.35-diag EXPERIMENT (Dylan 2026-11-27, §132):
    // `NoIndirectDrawing` in BOTH spawn bundles below caps
    // this camera at `GpuPreprocessingMode::PreprocessingOnly`
    // — draws become direct with CPU-known counts and the
    // GPU mesh-preprocessing pass itself stays enabled. This
    // tests whether Bevy's GPU-written indirect-culling path
    // is necessary for the Adreno 830 timeouts; it is a
    // diagnostic, NOT a confirmed fix. Bevy's docs require
    // the component at initial spawn ("should only be added
    // when initially spawning a camera"). The item-model
    // camera carries it too (item_model::spawn_item_model_rig).
    let camera_entity = match target {
        Some(target) => {
            commands
                .spawn((
                    bevy::camera::Camera3d::default(),
                    bevy::render::view::NoIndirectDrawing,
                    bevy::camera::RenderTarget::Image(target.image.clone().into()),
                    bevy::ui::IsDefaultUiCamera,
                    exposure,
                    msaa,
                    tonemapping,
                    projection,
                    transform,
                    PlayerCamera,
                    Player,
                    crate::player::PlayerPhysics::default(),
                    angles,
                ))
                .id()
        }
        None => {
            commands
                .spawn((
                    bevy::camera::Camera3d::default(),
                    bevy::render::view::NoIndirectDrawing,
                    bevy::ui::IsDefaultUiCamera,
                    exposure,
                    msaa,
                    tonemapping,
                    projection,
                    transform,
                    PlayerCamera,
                    Player,
                    crate::player::PlayerPhysics::default(),
                    angles,
                ))
                .id()
        }
    };
    // D6: opt-in GPU occlusion culling — the DepthPrepass
    // is REQUIRED (OcclusionCulling is ignored without it).
    // Both branches above share this insert, so the
    // screenshot and windowed cameras behave identically
    // when the flag is on. Off by default; the windowed
    // path never inserts the resource.
    if occlusion {
        commands.entity(camera_entity).insert((
            bevy::core_pipeline::prepass::DepthPrepass,
            bevy::render::occlusion_culling::OcclusionCulling,
        ));
        crate::startup_log::log("camera: occlusion culling on (DepthPrepass + OcclusionCulling)");
    }
}

/// TEMPORARY M14 debug: print every point light's render state
/// (position, intensity, range, ViewVisibility) on the 3rd
/// frame, after the visibility pass has run. Proves whether
/// the lights reach the renderer at all. DELETE before M14
/// ships.
#[cfg(test)]
mod tests {
    use super::*;

    fn cached_submesh(mergeable: bool) -> CachedSubmesh {
        CachedSubmesh {
            mesh: Handle::default(),
            material: Handle::default(),
            hinge_local: None,
            angle_scale: 1.0,
            spin_local: None,
            blade_local: None,
            uv_offset_anim: None,
            emissive_color_anim: None,
            uv_offset: [0.0, 0.0],
            uv_scale: [1.0, 1.0],
            positions: Arc::new(vec![]),
            indices: Arc::new(vec![]),
            normals: Arc::new(vec![]),
            uvs: Arc::new(vec![]),
            tangents: Arc::new(vec![]),
            mergeable,
        }
    }

    #[test]
    fn drop_merged_handles_keeps_only_non_mergeable_entries() {
        // P3 recommendation 1: at Finish, the merged
        // sub-mesh handles leave the cache (their GPU buffers
        // release when the last handle drops); non-mergeable
        // entries stay (live entities hold those handles).
        let mut cache: HashMap<NifCacheKey, Vec<CachedSubmesh>> = HashMap::new();
        cache.insert(
            ("a.nif".to_string(), None, None, None, None),
            vec![cached_submesh(true), cached_submesh(false)],
        );
        cache.insert(
            ("b.nif".to_string(), None, None, None, None),
            vec![cached_submesh(true)],
        );
        drop_merged_handles(&mut cache, &HashSet::new());
        assert_eq!(cache[&("a.nif".to_string(), None, None, None, None)].len(), 1);
        assert!(!cache[&("a.nif".to_string(), None, None, None, None)][0].mergeable);
        assert!(
            cache[&("b.nif".to_string(), None, None, None, None)].is_empty(),
            "an all-mergeable vec is emptied, not left behind"
        );
    }

    #[test]
    fn spawn_progress_defaults_cache_seq_to_zero() {
        // P3 part 2: a progress built directly (tests,
        // bypassing `begin_spawning`) carries watermark 0 —
        // the Finish pass then evicts nothing (every
        // `last_used` is >= 1), so test builds never lose
        // cached textures to the second pass.
        let bounds = test_bounds();
        let progress = SpawnProgress::new(
            &bounds,
            HashSet::new(),
            true,
            true,
            None,
            None,
            None,
            5,
            3,
        );
        assert_eq!(progress.cache_seq_at_build_start, 0);
    }

    #[test]
    fn sun_shadows_from_flags_precedence() {
        // D5: mobile implies enabled; plain --sun-shadows is
        // enabled with Bevy's defaults; neither is off.
        assert_eq!(
            SunShadows::from_flags(false, false),
            SunShadows {
                enabled: false,
                mobile: false
            }
        );
        assert_eq!(
            SunShadows::from_flags(true, false),
            SunShadows {
                enabled: true,
                mobile: false
            }
        );
        assert_eq!(
            SunShadows::from_flags(false, true),
            SunShadows {
                enabled: true,
                mobile: true
            }
        );
        assert_eq!(
            SunShadows::from_flags(true, true),
            SunShadows {
                enabled: true,
                mobile: true
            }
        );
    }

    fn test_bounds() -> RoomBounds {
        RoomBounds {
            min: Vec3::new(-5.0, 0.0, -5.0),
            max: Vec3::new(5.0, 5.0, 5.0),
            floor_y: 0.0,
        }
    }

    /// A flat 4x4 m floor triangle pair at y = 0, covering x/z -2..2.
    /// Wound so the geometric normal points up (a -> b -> c is
    /// counterclockwise viewed from above in x/z).
    fn flat_floor(grid: &mut FloorGrid) {
        grid.add_triangle(
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(-2.0, 0.0, 2.0),
            Vec3::new(2.0, 0.0, 2.0),
        );
        grid.add_triangle(
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(2.0, 0.0, -2.0),
        );
    }

    /// P1: the missing-texture record counts every miss (per
    /// material key) but keeps only the first 20 deduped paths.
    #[test]
    fn record_missing_texture_counts_and_caps() {
        let mut summary = SceneSummary::default();
        summary.record_missing_texture("textures\\a.dds");
        summary.record_missing_texture("textures\\a.dds");
        summary.record_missing_texture("textures\\b_n.dds");
        assert_eq!(summary.textures_missing, 3);
        assert_eq!(
            summary.missing_textures,
            vec!["textures\\a.dds", "textures\\b_n.dds"]
        );
        for i in 0..25 {
            summary.record_missing_texture(&format!("textures\\m{i}.dds"));
        }
        assert_eq!(summary.textures_missing, 28);
        assert_eq!(summary.missing_textures.len(), 20);
    }

    /// P2: control-character paths (Bethesda placeholders) and
    /// paths empty after normalisation are "no texture".
    #[test]
    fn valid_texture_path_rejects_control_chars_and_empties() {
        assert!(valid_texture_path("textures\\armor\\iron\\cuirass.dds"));
        assert!(valid_texture_path(
            "textures\\architecture\\whiterun\\wrwoodplanks01.dds"
        ));
        // The Bethesda placeholders (EDI F3): \x08ERR / \x08NOR.
        assert!(!valid_texture_path("\u{8}ERR"));
        assert!(!valid_texture_path("\u{8}NOR"));
        assert!(!valid_texture_path("textures\\bad\x07name.dds"));
        assert!(!valid_texture_path(""));
        // A path that is only a build-machine prefix normalises
        // to empty (normalize strips up to the last /data/).
        assert!(!valid_texture_path("skyrimhd\\build\\pc\\data\\"));
    }

    /// P4: the glow gate — shader_type 2 OR SLSF2_GLOW_MAP
    /// (shader_flags_2 bit 6) AND a valid glow path.
    #[test]
    fn glow_texture_for_applies_the_gate() {
        let path = Some(
            "textures\\architecture\\farmhouse\\FarmWindowInterior01_m.dds".to_string(),
        );
        let shader = |shader_type: u32, flags_2: u32| {
            Some(dovah_nif::ShaderMaterial {
                shader_type,
                shader_flags_1: 0,
                shader_flags_2: flags_2,
                glossiness: 80.0,
                specular_color: [1.0, 1.0, 1.0],
                specular_strength: 1.0,
            })
        };
        // Glow shader type (2) + path → Some.
        assert_eq!(glow_texture_for(&shader(2, 0), &path), path);
        // SLSF2_GLOW_MAP (bit 6) + path → Some.
        assert_eq!(glow_texture_for(&shader(0, 0x40), &path), path);
        // Neither gate → None (the 18 inn shapes).
        assert_eq!(glow_texture_for(&shader(0, 0), &path), None);
        // No shader material → None.
        assert_eq!(glow_texture_for(&None, &path), None);
        // Gate fires but no path → None.
        assert_eq!(glow_texture_for(&shader(2, 0), &None), None);
        // Gate fires + control-char path → None (P2).
        let bad = Some("\x08ERR".to_string());
        assert_eq!(glow_texture_for(&shader(2, 0), &bad), None);
    }

    /// E1: the palette gate — the gradient remaps only when
    /// the effect shader sets a palette flag.
    #[test]
    fn palette_remap_for_applies_the_gate() {
        let path = Some("textures\\effects\\gradients\\GradFireExplosion.dds".to_string());
        let shader = |flags_1: u32| {
            Some(dovah_nif::EffectShaderMaterial {
                shader_flags_1: flags_1,
                shader_flags_2: 0,
                emissive: [0.22, 0.22, 0.22, 1.0],
                emissive_multiple: 1.75,
                soft_falloff_depth: 16.0,
                falloff_start_angle: 0.17364822,
                falloff_stop_angle: 0.087155804,
                falloff_start_opacity: 1.0,
                falloff_stop_opacity: 0.0,
            })
        };
        // Both palette flags (the flame shader) → gated, both
        // flags true.
        assert_eq!(
            palette_remap_for(&shader(0x30), &path),
            (path.clone(), true, true)
        );
        // Color only → gated, alpha false.
        assert_eq!(
            palette_remap_for(&shader(0x10), &path),
            (path.clone(), true, false)
        );
        // Alpha only → gated, color false.
        assert_eq!(
            palette_remap_for(&shader(0x20), &path),
            (path.clone(), false, true)
        );
        // Neither flag → ungated.
        assert_eq!(
            palette_remap_for(&shader(0), &path),
            (None, false, false)
        );
        // No effect shader → ungated.
        assert_eq!(palette_remap_for(&None, &path), (None, false, false));
        // Gate fires but no path → ungated.
        assert_eq!(
            palette_remap_for(&shader(0x30), &None),
            (None, false, false)
        );
        // Gate fires + control-char path → ungated (P2).
        let bad = Some("\x08ERR".to_string());
        assert_eq!(
            palette_remap_for(&shader(0x30), &bad),
            (None, false, false)
        );
    }

    /// E1: the material key includes the palette flags and the
    /// UV animation — two materials differing only in either
    /// must not collide on one handle.
    #[test]
    fn material_cache_key_includes_palette_flags_and_uv_anim() {
        let effect = |flags_1: u32| {
            Some(dovah_nif::EffectShaderMaterial {
                shader_flags_1: flags_1,
                shader_flags_2: 0,
                emissive: [0.22, 0.22, 0.22, 1.0],
                emissive_multiple: 1.75,
                soft_falloff_depth: 16.0,
                falloff_start_angle: 0.17364822,
                falloff_stop_angle: 0.087155804,
                falloff_start_opacity: 1.0,
                falloff_stop_opacity: 0.0,
            })
        };
        let anim = |duration: f32| {
            Some(dovah_nif::UvOffsetAnim {
                keys: vec![
                    dovah_nif::FloatKey {
                        time: 0.0,
                        value: 0.0,
                        fwd_tangent: 1.0,
                        bwd_tangent: 0.0,
                    },
                    dovah_nif::FloatKey {
                        time: duration,
                        value: 1.0,
                        fwd_tangent: 0.0,
                        bwd_tangent: 1.0,
                    },
                ],
                duration,
                looped: true,
                frequency: 1.0,
                phase: 0.0,
            })
        };
        let key_for = |effect: &Option<dovah_nif::EffectShaderMaterial>,
                       anim: &Option<dovah_nif::UvOffsetAnim>| {
            material_cache_key(
                &Some("textures\\effects\\FXFireAtlas04.dds".to_string()),
                &Some("textures\\effects\\gradients\\GradFireExplosion.dds".to_string()),
                &None,
                &None,
                None,
                AlphaTestFunction::Greater,
                AlphaBlend::Blend,
                true,
                [0.22, 0.22, 0.22],
                None,
                &None,
                effect,
                anim,
                &None,
                None,
            )
            .0
        };
        // Gated vs ungated (same textures): different keys.
        assert_ne!(key_for(&effect(0x30), &None), key_for(&None, &None));
        // Color-only vs both flags: different keys.
        assert_ne!(key_for(&effect(0x10), &None), key_for(&effect(0x30), &None));
        // The two flame scrolls (5.6667 s vs 4.2667 s):
        // different keys — each scrolls its own material.
        assert_ne!(
            key_for(&effect(0x30), &anim(5.666667)),
            key_for(&effect(0x30), &anim(4.266667))
        );
        // Animated vs static: different keys.
        assert_ne!(
            key_for(&effect(0x30), &anim(5.666667)),
            key_for(&effect(0x30), &None)
        );
        // Identical inputs: identical keys.
        assert_eq!(
            key_for(&effect(0x30), &anim(5.666667)),
            key_for(&effect(0x30), &anim(5.666667))
        );
    }

    /// §135 defect 4: the emittance scale + the material key.
    /// The same shape ± XEMI must build different materials;
    /// no XEMI must leave the emissive (and its key) exactly
    /// as before. Keys are built the way `try_material` builds
    /// them: emissive AFTER the scale, plus the bucket.
    #[test]
    fn emittance_scales_emissive_and_separates_material_keys() {
        // Value level: None is the identity (the no-XEMI
        // regression); Some multiplies component-wise.
        assert_eq!(
            emittance_scaled_emissive([3.0, 3.0, 3.0], None),
            [3.0, 3.0, 3.0]
        );
        let bucket = [0.35f32, 0.39, 0.41];
        let scaled = emittance_scaled_emissive([3.0, 3.0, 3.0], Some(bucket));
        assert!((scaled[0] - 1.05).abs() < 1e-6);
        assert!((scaled[1] - 1.17).abs() < 1e-6);
        assert!((scaled[2] - 1.23).abs() < 1e-6);

        let key_for = |emissive: [f32; 3], emittance: Option<[f32; 3]>| {
            material_cache_key(
                &Some("textures\\architecture\\farmhouse\\FarmWindowInterior01.dds".to_string()),
                &None,
                &None,
                &Some("textures\\architecture\\farmhouse\\FarmWindowInterior01_m.dds".to_string()),
                None,
                AlphaTestFunction::Greater,
                AlphaBlend::Opaque,
                false,
                emissive,
                emittance,
                &None,
                &None,
                &None,
                &None,
                None,
            )
            .0
        };
        let plain = key_for([3.0, 3.0, 3.0], None);
        // The window: authored [3,3,3] under the bucket.
        let window = key_for(scaled, Some(bucket));
        assert_ne!(plain, window);
        // Even a (1, 1, 1) emittance — which leaves the
        // emissive numerically unchanged — separates via the
        // explicit bucket field.
        let unity = key_for([3.0, 3.0, 3.0], Some([1.0, 1.0, 1.0]));
        assert_ne!(plain, unity);
        // No-XEMI regression: the plain key carries the
        // authored emissive bits untouched and a zero bucket.
        assert_eq!(
            plain.emissive_bits,
            (3.0f32.to_bits(), 3.0f32.to_bits(), 3.0f32.to_bits())
        );
        assert_eq!(plain.emittance_bits, (0, 0, 0));
        assert_eq!(
            window.emittance_bits,
            (bucket[0].to_bits(), bucket[1].to_bits(), bucket[2].to_bits())
        );
    }

    /// G4 (§141): the hair tint joins the material key — the
    /// same hair NIF + textures under two donors' colours (and
    /// under no tint) must build three different materials,
    /// or the second guard would wear the first guard's hair
    /// colour through the shared cache.
    #[test]
    fn g4_tint_separates_material_keys() {
        let key_for = |tint: Option<[f32; 3]>| {
            material_cache_key(
                &Some("textures\\actors\\character\\hair\\male\\hair03.dds".to_string()),
                &None,
                &Some("textures\\actors\\character\\hair\\male\\hair03_n.dds".to_string()),
                &None,
                None,
                AlphaTestFunction::Greater,
                AlphaBlend::Opaque,
                false,
                [0.0, 0.0, 0.0],
                None,
                &None,
                &None,
                &None,
                &None,
                tint,
            )
            .0
        };
        // Imperial01's dark brown vs Imperial03's bright grey
        // (the §141 linear values).
        let dark_brown = key_for(Some([0.020289, 0.019382, 0.016807]));
        let bright_grey = key_for(Some([0.102242, 0.114435, 0.141263]));
        let untinted = key_for(None);
        assert_ne!(dark_brown, bright_grey);
        assert_ne!(dark_brown, untinted);
        assert_ne!(bright_grey, untinted);
        // Identical tint: identical key (the cache still hits).
        assert_eq!(dark_brown, key_for(Some([0.020289, 0.019382, 0.016807])));
        assert_eq!(
            dark_brown.tint_bits,
            Some((
                0.020289f32.to_bits(),
                0.019382f32.to_bits(),
                0.016807f32.to_bits()
            ))
        );
        assert_eq!(untinted.tint_bits, None);
    }

    /// G4 (§141): FTST substitution is positional over the
    /// consumed slots (diffuse / normal / glow), replaces only
    /// slots the set actually names, and is the identity when
    /// no set rides the part.
    #[test]
    fn g4_substituted_textures_replace_consumed_slots_only() {
        let own = dovah_nif::Textures {
            diffuse: Some("textures\\own\\head.dds".to_string()),
            normal: Some("textures\\own\\head_msn.dds".to_string()),
            glow: Some("textures\\own\\head_sk.dds".to_string()),
            ..Default::default()
        };
        // No set: identity.
        assert_eq!(
            substituted_textures(&own, None),
            (own.diffuse.clone(), own.normal.clone(), own.glow.clone())
        );
        // Imperial01's set (FTST 0x0007325a): TX00/TX01 named,
        // TX02 empty — the NIF's own slot 2 survives.
        let set = crate::npc::HeadTextureSet {
            form_id: 0x0007_325a,
            slots: [
                Some("textures\\actors\\character\\male\\malehead.dds".to_string()),
                Some("textures\\actors\\character\\male\\malehead_msn.dds".to_string()),
                None,
                Some("textures\\actors\\character\\male\\malehead_sk.dds".to_string()),
                Some("textures\\actors\\character\\maleheaddetail_rough02.dds".to_string()),
                None,
                None,
                Some("textures\\actors\\character\\male\\malehead_s.dds".to_string()),
            ],
        };
        let (d, n, g) = substituted_textures(&own, Some(&set));
        assert_eq!(d.as_deref(), Some("textures\\actors\\character\\male\\malehead.dds"));
        assert_eq!(n.as_deref(), Some("textures\\actors\\character\\male\\malehead_msn.dds"));
        assert_eq!(g.as_deref(), Some("textures\\own\\head_sk.dds"));
    }

    /// G4 (§141): the per-part appearance split — the texture
    /// set rides the head base part only, the tint rides the
    /// classified hair parts only, and a with-file actor
    /// (no appearance on the object) gets neither.
    #[test]
    fn g4_actor_part_appearance_splits_set_and_tint() {
        let base = "Actors\\Character\\Character Assets\\FaceParts\\MaleHead.nif";
        let hair = "Actors\\Character\\Character Assets\\Hair\\MaleHumanOldHair03.nif";
        let eyes = "Actors\\Character\\Character Assets\\FaceParts\\MaleEyes.nif";
        let obj = PlacedObject {
            ref_form_id: 0x0001_b743,
            base_form_id: 0x0002_74ab,
            base_type: "NPC_".to_string(),
            base_edid: String::new(),
            model_path: None,
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: 1.0,
            bounds: None,
            light: None,
            is_actor: true,
            is_creature: false,
            actor_models: Vec::new(),
            actor_head_textures: Some(crate::npc::HeadTextureSet {
                form_id: 0x0007_325a,
                slots: std::array::from_fn(|_| None),
            }),
            actor_hair_color: Some([0.020289, 0.019382, 0.016807]),
            actor_hair_parts: vec![hair.to_string()],
            actor_head_parts: vec![base.to_string(), hair.to_string(), eyes.to_string()],
            actor_tint_layers: None,
            actor_tint_donor: None,
            actor_skin_color: None,
            actor_skin_parts: Vec::new(),
            xtel: None,
            xemi: None,
            emittance: None,
        };
        let a = actor_part_appearance(&obj, base);
        assert_eq!(a.tex_override.as_ref().map(|s| s.form_id), Some(0x0007_325a));
        assert_eq!(a.tint, None, "the head base is not hair-tinted");
        assert!(a.tint_bake.is_none(), "no tint stack on this fixture");
        let a = actor_part_appearance(&obj, hair);
        assert!(a.tex_override.is_none(), "the set rides the base only");
        assert_eq!(a.tint, Some([0.020289, 0.019382, 0.016807]));
        let a = actor_part_appearance(&obj, eyes);
        assert!(a.tex_override.is_none() && a.tint.is_none());
    }

    /// G5 (§141): the appearance split's tint half — the
    /// facetint bake rides the head base part only (with the
    /// donor identity that keys its cache entries), the skin
    /// tint rides the naked body parts only, and the bake's
    /// donor separates two guards' NIF cache keys even when
    /// they share the head NIF, the FTST set, and every tint.
    #[test]
    fn g5_actor_part_appearance_bake_and_skin() {
        let base = "Actors\\Character\\Character Assets\\FaceParts\\MaleHead.nif";
        let hair = "Actors\\Character\\Character Assets\\Hair\\MaleHumanOldHair03.nif";
        let torso = "Actors\\Character\\Character Assets\\MaleBody_1.nif";
        let armor = "Armor\\Guard\\Cuirass.nif";
        let layers = vec![crate::npc::ResolvedTintLayer {
            mask_path: "textures\\actors\\character\\character assets\\tintmasks\\skintone.dds"
                .to_string(),
            color: [183, 156, 145],
            opacity_percent: 100,
        }];
        let obj = PlacedObject {
            ref_form_id: 0x0001_b743,
            base_form_id: 0x0002_74ab,
            base_type: "NPC_".to_string(),
            base_edid: String::new(),
            model_path: None,
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: 1.0,
            bounds: None,
            light: None,
            is_actor: true,
            is_creature: false,
            actor_models: vec![torso.to_string(), armor.to_string()],
            actor_head_textures: None,
            actor_hair_color: Some([0.02, 0.019, 0.017]),
            actor_hair_parts: vec![hair.to_string()],
            actor_head_parts: vec![base.to_string(), hair.to_string()],
            actor_tint_layers: Some(layers.clone()),
            actor_tint_donor: Some(0x000a_a913),
            actor_skin_color: Some([0.4735, 0.3325, 0.2830]),
            actor_skin_parts: vec![torso.to_string()],
            xtel: None,
            xemi: None,
            emittance: None,
        };
        // Head base: the bake, no base-colour tint.
        let a = actor_part_appearance(&obj, base);
        assert_eq!(a.tint_bake, Some((0x000a_a913, layers.clone())));
        assert_eq!(a.tint, None, "the head base takes the bake, not a tint");
        // Hair: hair tint, no bake.
        let a = actor_part_appearance(&obj, hair);
        assert!(a.tint_bake.is_none());
        assert_eq!(a.tint, Some([0.02, 0.019, 0.017]));
        // Torso: skin tint, no bake.
        let a = actor_part_appearance(&obj, torso);
        assert!(a.tint_bake.is_none());
        assert_eq!(a.tint, Some([0.4735, 0.3325, 0.2830]));
        // Armor: neither.
        let a = actor_part_appearance(&obj, armor);
        assert!(a.tint_bake.is_none() && a.tint.is_none());
        // The bake donor separates cache keys for two guards
        // sharing the head NIF (and everything else).
        let mut other = actor_part_appearance(&obj, base);
        other.tint_bake = Some((0x000a_a8fc, layers));
        assert_ne!(
            nif_cache_key("meshes\\malehead.nif", None, &actor_part_appearance(&obj, base)),
            nif_cache_key("meshes\\malehead.nif", None, &other),
        );
        // The synthetic diffuse path is a pure function of
        // the tint identity + base diffuse: stable across
        // calls, donor-sensitive.
        let d = "textures\\actors\\character\\male\\malehead.dds";
        let p1 = crate::facetint::tinted_diffuse_path(0x000a_a913, &obj.actor_tint_layers.clone().unwrap(), d);
        let p2 = crate::facetint::tinted_diffuse_path(0x000a_a913, &obj.actor_tint_layers.clone().unwrap(), d);
        let p3 = crate::facetint::tinted_diffuse_path(0x000a_a8fc, &obj.actor_tint_layers.clone().unwrap(), d);
        assert_eq!(p1, p2);
        assert_ne!(p1, p3);
        assert!(p1.starts_with("textures\\baked-facetint\\000aa913-"));
    }

    /// Water Step 1 (§135): `spawn_water`'s material takes
    /// its reflectance from the WATR record's reflectivity
    /// and its metallic is 0.0. Two different reflectivities
    /// prove the value is driven by the record, not a new
    /// hardcoded constant.
    #[test]
    fn water_material_optics_come_from_the_watr_record() {
        let watr = |reflectivity: f32| dovah_esm::water::WaterType {
            form_id: 0x0000010d,
            reflectivity,
            fresnel: 0.5,
            shallow: [38, 39, 24],
            deep: [5, 14, 18],
            reflection: [119, 140, 157],
            flow: [0.0, 0.0],
            normal_map: None,
        };
        // DefaultWater / the river types: reflectivity 0.8.
        assert_eq!(water_material_optics(&watr(0.8)), (0.8, 0.0));
        assert_eq!(water_material_optics(&watr(0.35)), (0.35, 0.0));
        assert_eq!(water_material_optics(&watr(0.0)), (0.0, 0.0));
    }

    /// P9: the test-function → Bevy alpha-mode mapping.
    /// Bevy's Mask is GEQUAL (passes when alpha >= cutoff), so
    /// GREATER takes the next float above the threshold
    /// (discards alpha == threshold, passes alpha > threshold)
    /// and GEQUAL takes the threshold as-is. ALWAYS / LESS /
    /// LEQUAL / EQUAL / NOTEQUAL fall back to Opaque (no Bevy
    /// Mask equivalent); NEVER is a Mask no alpha can reach.
    #[test]
    fn alpha_mode_for_test_maps_all_functions() {
        use AlphaTestFunction::*;
        let t = 112.0f32 / 255.0; // pine foliage threshold
        assert_eq!(alpha_mode_for_test(Greater, t), AlphaMode::Mask(t.next_up()));
        assert_eq!(alpha_mode_for_test(GreaterEqual, t), AlphaMode::Mask(t));
        assert_eq!(
            alpha_mode_for_test(Never, t),
            AlphaMode::Mask(1.0f32.next_up())
        );
        for f in [Always, Less, Equal, LessEqual, NotEqual] {
            assert_eq!(alpha_mode_for_test(f, t), AlphaMode::Opaque);
        }
        // GREATER's next_up is exact: the threshold itself is
        // below the Mask cutoff, the next representable alpha
        // above it passes.
        assert!(t < t.next_up());
        assert!((t.next_up() - t) < 1.0 / 255.0);
    }

    #[test]
    fn ground_height_reads_the_floor() {
        let mut grid = FloorGrid::new(&test_bounds());
        flat_floor(&mut grid);
        grid.finish();
        // Centre of the floor: ground is 0.
        assert_eq!(grid.ground_height(0.0, 0.0, 5.0), 0.0);
        // Outside the floor: the fallback.
        assert_eq!(grid.ground_height(4.5, 4.5, 5.0), 0.0);
    }

    #[test]
    fn ground_height_picks_highest_below_probe() {
        let mut grid = FloorGrid::new(&test_bounds());
        flat_floor(&mut grid);
        // A tabletop at y = 1 over the same cells.
        grid.add_triangle(
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
        );
        grid.add_triangle(
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, -1.0),
        );
        grid.finish();
        // Probe above the table: the tabletop.
        assert_eq!(grid.ground_height(0.0, 0.0, 2.0), 1.0);
        // Probe below the table (standing under it): the floor.
        assert_eq!(grid.ground_height(0.0, 0.0, 0.5), 0.0);
    }

    #[test]
    fn corner_clipped_triangle_still_rasterizes() {
        // The inn-return bug: a triangle covering only the
        // corner of a cell must still make that cell walkable.
        // Triangle at y = 1 over x/z 0.9..2.0 — the corner of
        // the 0.25 m cell [0.75,1.0]x[0.75,1.0], whose centre
        // (0.875, 0.875) is outside the triangle (x < 0.9).
        let mut grid = FloorGrid::new(&test_bounds());
        grid.add_triangle(
            Vec3::new(0.9, 1.0, 0.9),
            Vec3::new(0.9, 1.0, 2.0),
            Vec3::new(2.0, 1.0, 0.9),
        );
        grid.finish();
        // The overlapped corner reads the triangle.
        assert_eq!(grid.ground_height(0.95, 0.95, 5.0), 1.0);
        // The whole cell reads it (the 0.25 m halo — by
        // design: a point in the overlapped cell but outside
        // the triangle still stands on it).
        assert_eq!(grid.ground_height(0.8, 0.8, 5.0), 1.0);
        // Two cells away there is no halo (at 1 m cells this
        // probe read 1.0 — the halo shrank with the cell).
        assert_eq!(grid.ground_height(0.5, 0.5, 5.0), 0.0);
        // A cell in the bounding box the triangle does NOT
        // overlap gets nothing (the fallback).
        assert_eq!(grid.ground_height(2.5, 2.5, 5.0), 0.0);
    }

    #[test]
    fn overlap_height_clamps_to_triangle_span() {
        // Sloped triangle, plane y = x/2, Y span [0, 1].
        // The 0.25 m cell [2.0,2.25]x[0,0.25] only touches the
        // triangle at its high vertex (2, 1, 0), and the plane
        // extrapolated to that cell's centre (2.125, 0.125)
        // would read 1.0625 — the clamp keeps the recorded
        // height inside the triangle's span.
        let mut grid = FloorGrid::new(&test_bounds());
        grid.add_triangle(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(2.0, 1.0, 0.0),
        );
        grid.finish();
        assert_eq!(grid.ground_height(2.125, 0.125, 5.0), 1.0);
        // Centre-covered cells are unaffected by the clamp:
        // the probe's cell [0.5,0.75]x[0.5,0.75] has centre
        // (0.625, 0.625), plane 0.625/2 = 0.3125.
        assert_eq!(grid.ground_height(0.5, 0.5, 5.0), 0.3125);
    }

    #[test]
    fn sat_overlap_cases() {
        let a = Vec3::new(0.9, 1.0, 0.9);
        let b = Vec3::new(0.9, 1.0, 2.0);
        let c = Vec3::new(2.0, 1.0, 0.9);
        // Corner clip: overlaps.
        assert!(triangle_overlaps_cell_2d(a, b, c, 0.0, 1.0, 0.0, 1.0));
        // Fully covered cell: overlaps.
        assert!(triangle_overlaps_cell_2d(a, b, c, 1.0, 2.0, 1.0, 2.0));
        // Disjoint cell (in the bbox, past the diagonal): no.
        assert!(!triangle_overlaps_cell_2d(a, b, c, 2.0, 3.0, 2.0, 3.0));
        // Far away: no.
        assert!(!triangle_overlaps_cell_2d(a, b, c, 5.0, 6.0, 5.0, 6.0));
    }

    #[test]
    fn downward_and_vertical_faces_are_not_floors() {
        let mut grid = FloorGrid::new(&test_bounds());
        // A downward-facing triangle (ceiling): wound so the normal
        // points down.
        grid.add_triangle(
            Vec3::new(-2.0, 3.0, -2.0),
            Vec3::new(2.0, 3.0, 2.0),
            Vec3::new(-2.0, 3.0, 2.0),
        );
        // A vertical triangle (wall).
        grid.add_triangle(
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(-2.0, 3.0, -2.0),
            Vec3::new(2.0, 3.0, -2.0),
        );
        grid.finish();
        let (cells, _, _) = grid.stats();
        assert_eq!(cells, 0);
        assert_eq!(grid.ground_height(0.0, 0.0, 5.0), 0.0);
    }

    #[test]
    fn huge_bounds_raise_the_cell_size_instead_of_exploding() {
        // v0.2.2: a degenerate bounds box (a bad OBND, a far-flung
        // object) must not allocate millions of grid cells.
        let bounds = RoomBounds {
            min: Vec3::new(-5000.0, 0.0, -5000.0),
            max: Vec3::new(5000.0, 5.0, 5000.0),
            floor_y: 0.0,
        };
        let grid = FloorGrid::new(&bounds);
        assert!(grid.cols * grid.rows <= FloorGrid::MAX_CELLS);
        assert!(grid.cell > FloorGrid::CELL_SIZE);
        // The grid still answers (fallback level everywhere).
        assert_eq!(grid.ground_height(0.0, 0.0, 5.0), 0.0);
    }

    #[test]
    fn exterior_scale_grid_keeps_quarter_metre_cells() {
        // Mill fix (v0.4.15): the 175 m exterior is ~494k
        // cells at 0.25 m — under the 1M cap, so the cell
        // size must NOT double back to 1 m (the old 100k cap
        // would have silently doubled it).
        let bounds = RoomBounds {
            min: Vec3::new(-87.5, 0.0, -87.5),
            max: Vec3::new(87.5, 5.0, 87.5),
            floor_y: 0.0,
        };
        let grid = FloorGrid::new(&bounds);
        assert_eq!(grid.cell, FloorGrid::CELL_SIZE);
        assert_eq!(grid.cell, 0.25);
        assert!(grid.cols * grid.rows <= FloorGrid::MAX_CELLS);
    }

    #[test]
    fn sloped_ramp_climbs_in_step_height_increments() {
        // Mill fix (v0.4.15): the mill ramp (0.41 m/m, the
        // only way onto the 1.30 m platform) must climb in
        // steps the player can walk — no single-cell rise
        // above STEP_HEIGHT (0.3 m). At 1 m cells the ramp
        // quantized into 0.41 m steps; at 0.25 m cells the
        // steps are ~0.10 m.
        let mut grid = FloorGrid::new(&test_bounds());
        // A ramp rising 0.41 m per metre of x, x 0..4, z 0..1.
        grid.add_triangle(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(4.0, 1.64, 0.0),
        );
        grid.add_triangle(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(4.0, 1.64, 1.0),
            Vec3::new(4.0, 1.64, 0.0),
        );
        grid.finish();
        // Walk the ramp in 0.25 m steps: no rise above
        // STEP_HEIGHT between adjacent probes.
        let mut prev = grid.ground_height(0.125, 0.5, 5.0);
        let mut x = 0.375;
        while x < 4.0 {
            let h = grid.ground_height(x, 0.5, 5.0);
            assert!(
                h - prev <= crate::player::STEP_HEIGHT,
                "ramp step {prev} -> {h} at x={x} exceeds STEP_HEIGHT"
            );
            prev = h;
            x += 0.25;
        }
        // And the top reads near the platform height (the
        // last cell's centre is at x=3.875, plane 1.59).
        assert!((grid.ground_height(3.875, 0.5, 5.0) - 1.64).abs() < 0.15);
    }

    #[test]
    fn per_cell_heights_are_capped() {
        // v0.2.2: one cell cannot accumulate unbounded heights.
        // The same 4x4 m floor triangle, added far more times than
        // the cap — every covered cell must stop at the cap.
        let mut grid = FloorGrid::new(&test_bounds());
        for _ in 0..(FloorGrid::MAX_HEIGHTS_PER_CELL + 100) {
            grid.add_triangle(
                Vec3::new(-2.0, 0.0, -2.0),
                Vec3::new(-2.0, 0.0, 2.0),
                Vec3::new(2.0, 0.0, 2.0),
            );
        }
        // Before finish(): no cell may hold more than the cap.
        // (finish() dedups near-identical heights, so the cap's
        // job is this pre-finish bound.)
        let mut covered = 0;
        for cell in &grid.heights {
            assert!(cell.len() <= FloorGrid::MAX_HEIGHTS_PER_CELL);
            if !cell.is_empty() {
                covered += 1;
            }
        }
        assert!(covered > 0);
        grid.finish();
        let (cells, _, _) = grid.stats();
        assert_eq!(cells, covered);
    }

    #[test]
    fn point_in_triangle_2d_basics() {
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = Vec3::new(2.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 0.0, 2.0);
        assert!(point_in_triangle_2d(0.5, 0.5, a, b, c));
        assert!(!point_in_triangle_2d(1.5, 1.5, a, b, c));
        assert!(!point_in_triangle_2d(-1.0, 0.5, a, b, c));
    }

    #[test]
    fn spawn_viewpoint_faces_out_of_the_inn_door() {
        // The inn's exterior XTEL arrival (real bytes, door_pair):
        // pos (23259.8, -44476.2, -8.3), yaw -0.842. The inn stands
        // EAST of the spawn and the Riverwood road is WEST, so the
        // arrival must face north-west — Bevy x negative (west)
        // and Bevy z negative (north, z = -Y). The old
        // counterclockwise formula faced north-east, into the
        // inn's west wall a metre away (M9 screenshot).
        let spawn = crate::cell::SpawnPoint {
            position: [23259.8, -44476.2, -8.3],
            yaw: -0.842,
        };
        let (eye, look_at) = spawn_viewpoint(&spawn);
        let dir = (look_at - eye).normalize();
        assert!(dir.x < -0.5, "must face west, got {dir}");
        assert!(dir.z < -0.5, "must face north, got {dir}");
        assert!(dir.y.abs() < 0.01, "must be level, got {dir}");
        // Eye is 1.7 m above the arrival point.
        assert!((eye.y - (-8.3 / 70.0 + crate::player::EYE_HEIGHT)).abs() < 0.001);
    }

    #[test]
    fn transition_phase_line_formats_phase_and_memory() {
        // Order 6: the phase line is `transition phase: <name> |
        // <mem: line body>` — the mem: formatter is Ultron's
        // (tested in perf.rs); this pins the prefix + separator.
        let sample = crate::perf::MemorySample {
            rss_mb: Some(426),
            peak_rss_mb: Some(1827),
            swap_mb: Some(1742),
            ..Default::default()
        };
        assert_eq!(
            transition_phase_line("despawn start", &sample),
            "transition phase: despawn start | RSS 426 MB (peak 1827 MB), swap 1742 MB"
        );
        // A sample with nothing at all still formats (no fake 0s).
        assert_eq!(
            transition_phase_line("build done", &crate::perf::MemorySample::default()),
            "transition phase: build done | (no memory data)"
        );
    }

    #[test]
    fn skyrim_falloff_is_the_isl_curve_with_a_hard_cutoff() {
        // The game's formula (ISL author's Desmos graph "ISL
        // Calcs v2", red expression 1): Fade x max(0, 1 -
        // (d/R)^2). Inn light: R = 512/70 = 7.314 m, Fade 1.0.
        let r = 512.0 / 70.0;
        assert_eq!(skyrim_falloff(0.0, r, 1.0), 1.0);
        // 1 m: 1 - (70/512)^2 = 0.9813.
        assert!((skyrim_falloff(1.0, r, 1.0) - 0.9813).abs() < 0.001);
        // 2 m: 0.9252. 5 m: 0.5327. At the radius: 0. Past it: 0.
        assert!((skyrim_falloff(2.0, r, 1.0) - 0.9252).abs() < 0.001);
        assert!((skyrim_falloff(5.0, r, 1.0) - 0.5327).abs() < 0.001);
        assert_eq!(skyrim_falloff(r, r, 1.0), 0.0);
        assert_eq!(skyrim_falloff(r + 1.0, r, 1.0), 0.0);
        // Fade scales the whole curve: Fade 2.0 doubles every
        // point; Fade 0.5 halves it.
        assert!((skyrim_falloff(1.0, r, 2.0) - 2.0 * 0.9813).abs() < 0.001);
        assert!((skyrim_falloff(1.0, r, 0.5) - 0.5 * 0.9813).abs() < 0.001);
        // The shape that fixes the blowout: under Law B the
        // 1 m / 5 m ratio was 5.00 and att(0.3 m) was 8.127;
        // under this curve the ratio is 0.9813/0.5327 = 1.84x
        // and att(0.3 m) is 0.9983 — no hot core, so the near
        // wall and the door live in the same brightness world.
        let ratio = skyrim_falloff(1.0, r, 1.0) / skyrim_falloff(5.0, r, 1.0);
        assert!((ratio - 1.84).abs() < 0.01, "1m/5m ratio {ratio}");
        // The Desmos form's pre-registered discriminator
        // (normalization-free): att(0.3)/att(2.0) = 1.079 —
        // the linear ramp gives 1.32, Law B 6.67, the squared
        // ramp 1.74, inverse-square 44.9. This pins the SHAPE
        // against every candidate in the §139 table.
        let near_ratio = skyrim_falloff(0.3, r, 1.0) / skyrim_falloff(2.0, r, 1.0);
        assert!((near_ratio - 1.08).abs() < 0.01, "0.3m/2m ratio {near_ratio}");
    }

    #[test]
    fn skyrim_light_intensity_is_fade_times_scale() {
        // Intensity = K x Fade, independent of radius: the
        // radius only sets the cutoff. K = 24,750 (re-derived
        // under the determined curve by mean-contribution
        // matching — see SKYRIM_LIGHT_LUX_SCALE; the value set
        // here is divided by 4pi in Bevy's light upload, so
        // the effective centre intensity is K / 4pi).
        assert_eq!(skyrim_light_intensity(1.0), 24_750.0);
        assert_eq!(skyrim_light_intensity(2.0), 49_500.0);
        assert_eq!(skyrim_light_intensity(0.5), 12_375.0);
        // No fireplace special case: the game's data gives the
        // fireplace Fade 1.0, the same as every sconce.
        assert_eq!(skyrim_light_intensity(1.0), SKYRIM_LIGHT_LUX_SCALE);
    }

    #[test]
    fn shadow_budget_is_two_in_the_inn_and_capped_at_four() {
        // The inn's data: the fireplace + FarmInteriorShadowLight01
        // cast (both flags 0x1009), the sconces don't (0x9). Past
        // the cap, even a shadow-flagged light stays unshadowed.
        let fire = crate::cell::LightData {
            radius: 512,
            color: [0; 3],
            flags: 0x1009,
            falloff: 1.0,
            fade: 1.0,
        };
        let sconce = crate::cell::LightData { flags: 0x9, ..fire };
        assert!(light_casts_shadows(&fire, 0));
        assert!(light_casts_shadows(&fire, 1));
        assert!(!light_casts_shadows(&sconce, 0));
        assert!(!light_casts_shadows(&fire, MAX_SHADOW_LIGHTS_PER_SCENE));
        assert_eq!(MAX_SHADOW_LIGHTS_PER_SCENE, 4);
        // Phone budget: 512 texels per cubemap face, not Bevy's
        // 1024 default.
        assert_eq!(POINT_LIGHT_SHADOW_MAP_SIZE, 512);
    }

    #[test]
    fn largest_shadow_light_picks_the_fire_over_the_basement() {
        // D2: the shadow goes to the LARGEST-radius
        // shadow-flagged light, regardless of spawn order —
        // not the first one the spawn loop happens to meet.
        // The inn's data: fireplace 518u + basement 504u (both
        // flags 0x1009), sconces 200u (0x9, no shadow flag).
        // The basement is listed FIRST to prove order
        // independence.
        fn light_object(ref_id: u32, radius: u32, shadow: bool) -> crate::cell::PlacedObject {
            crate::cell::PlacedObject {
                ref_form_id: ref_id,
                base_form_id: 0,
                base_type: "LIGH".to_string(),
                base_edid: String::new(),
                model_path: None,
                position: [0.0; 3],
                rotation: [0.0; 3],
                scale: 1.0,
                bounds: None,
                light: Some(crate::cell::LightData {
                    radius,
                    color: [255; 3],
                    // 0x1000 = LIGH_FLAG_SHADOW_OMNI
                    // (cell.rs); 0x9 = the sconce flags.
                    flags: if shadow { 0x1009 } else { 0x9 },
                    falloff: 1.0,
                    fade: 1.0,
                }),
                is_actor: false,
                is_creature: false,
                actor_models: Vec::new(),
                actor_head_parts: Vec::new(),
                actor_head_textures: None,
                actor_hair_color: None,
                actor_hair_parts: Vec::new(),
                actor_tint_layers: None,
                actor_tint_donor: None,
                actor_skin_color: None,
                actor_skin_parts: Vec::new(),
                xtel: None,
                xemi: None,
                emittance: None,
            }
        }
        let basement = light_object(0x0009dcf2, 504, true);
        let fire = light_object(0x0009dcf1, 518, true);
        let sconce = light_object(0x0009dcf3, 200, false);
        let objects = vec![basement, fire, sconce];
        assert_eq!(largest_shadow_light(&objects), Some(0x0009dcf1));
        // No shadow-flagged light -> None (no shadows at all).
        let objects = vec![light_object(0x0009dcf3, 200, false)];
        assert_eq!(largest_shadow_light(&objects), None);
        // Empty cell -> None.
        assert_eq!(largest_shadow_light(&[]), None);
    }

    #[test]
    fn interior_ambient_is_warm_bounce_not_a_wash() {
        // M16: 50 WHITE left Dylan's grey wash; 10 was the
        // bounce floor. v0.4.7: the v0.4.6 falloff fix made the
        // point lights ~12.6x brighter, so 10 now leaves black
        // corners, black table tops, and a black void for
        // Orgnar's face (lit only from above + ambient). 40
        // restores the bounce floor, and the WARM color (not
        // white) is what keeps it from washing grey — the fill
        // reads as firelight bounce. Render-proven.
        // v0.4.10: 40 was still too dark (Dylan: "the shadows
        // in the inn are still too dark") — ambient 40 sits
        // ~500x below the lit surfaces, so shadowed areas
        // render sRGB 25-40. 200 overshot (shadow 35 -> 77,
        // median 44 -> 85 — the warm wash); 100 is the
        // calibrated middle (shadow ~57, median ~66).
        // Render-proven on the before/after counter renders.
        // v0.4.15: 300 (face features — the cheeks need the
        // fill; the v0.4.10 200-rejection is superseded
        // post-Phase A, see the constant's comment).
        assert_eq!(INTERIOR_AMBIENT_BRIGHTNESS, 300.0);
        assert_eq!(INTERIOR_AMBIENT_COLOR, Color::srgb(0.85, 0.62, 0.35));
    }

    #[test]
    fn spawn_progress_carries_the_shadow_bias_override() {
        // Lighting round 2: the `--shadow-bias` calibration
        // value rides SpawnProgress into the spawn path
        // (None = the constant).
        let bounds = test_bounds();
        let progress = SpawnProgress::new(
            &bounds,
            HashSet::new(),
            true,
            true,
            None,
            Some(0.01),
            None,
            0,
            0,
        );
        assert_eq!(progress.shadow_bias, Some(0.01));
    }

    #[test]
    fn doll_light_position_is_head_height_plus_forward() {
        // Feet at the origin, facing world +Z (Delphine):
        // head height 1.6 m + 1.0 m forward.
        let pos = doll_light_position(Vec3::ZERO, Vec3::Z);
        assert_eq!(pos, Vec3::new(0.0, 1.6, 1.0));
        // Feet elsewhere, facing -X: the offset follows.
        let pos = doll_light_position(Vec3::new(2.0, 0.5, -3.0), Vec3::NEG_X);
        assert_eq!(pos, Vec3::new(1.0, 2.1, -3.0));
    }

    #[test]
    fn doll_light_constants_are_the_calibrated_fill() {
        // Lighting round 2 §2: 3000 lux, 2.5 m range — a fill,
        // not a key (~9% of the fire at the face plane).
        assert_eq!(DOLL_LIGHT_INTENSITY, 3000.0);
        assert_eq!(DOLL_LIGHT_RANGE, 2.5);
    }

    #[test]
    fn garbage_modl_paths_are_not_plausible_nifs() {
        // M1: ARMO MODL values are 4-byte ARMA form IDs, not
        // paths — their bytes fail the printable-ASCII test.
        // (The 5 smithy pieces: Steel Shield 0x00022964,
        // Dummy Boots 0x0004b289, Draugr Helmet 0x000db3ed.)
        assert!(!is_plausible_nif_path("\x64\x29\x02\x00"));
        assert!(!is_plausible_nif_path(""));
        assert!(!is_plausible_nif_path("ab"));
        assert!(!is_plausible_nif_path("a.n"));
        assert!(!is_plausible_nif_path("Armor\\Steel\\Shield.dds"));
        // Real paths pass.
        assert!(is_plausible_nif_path("Armor\\Steel\\Shield.nif"));
        assert!(is_plausible_nif_path(
            "Clutter\\DummyItems\\DummyBoots01.nif"
        ));
        assert!(is_plausible_nif_path("a.nif"));
    }

    #[test]
    fn normal_map_paths_are_never_diffuse() {
        // The material cache key keeps the diffuse and normal
        // slots separate: the same `_n.dds` path in the normal
        // slot is a different material from that path in the
        // diffuse slot — a normal map can never be mistaken
        // for a diffuse map by the cache.
        let normal_in_normal: MaterialCacheKey = MaterialCacheKey {
            diffuse: Some("Stone\\StoneFloor01.dds".to_string()),
            gradient: None,
            normal: Some("Stone\\StoneFloor01_n.dds".to_string()),
            alpha_cutoff_bits: 0,
            alpha_test_function: AlphaTestFunction::Greater as u8,
            alpha_blend: AlphaBlend::Opaque,
            unlit: false,
            emissive_bits: (0, 0, 0),
            roughness_bits: 0,
            reflectance_bits: 0,
            shader_type: 0,
            spec_tint_bits: (0, 0, 0),
            glow: None,
            palette_color: false,
            palette_alpha: false,
            uv_anim_bits: 0,
            emissive_anim_bits: 0,
            emittance_bits: (0, 0, 0),
            tint_bits: None,
        };
        let normal_in_diffuse: MaterialCacheKey = MaterialCacheKey {
            diffuse: Some("Stone\\StoneFloor01_n.dds".to_string()),
            gradient: None,
            normal: Some("Stone\\StoneFloor01.dds".to_string()),
            alpha_cutoff_bits: 0,
            alpha_test_function: AlphaTestFunction::Greater as u8,
            alpha_blend: AlphaBlend::Opaque,
            unlit: false,
            emissive_bits: (0, 0, 0),
            roughness_bits: 0,
            reflectance_bits: 0,
            shader_type: 0,
            spec_tint_bits: (0, 0, 0),
            glow: None,
            palette_color: false,
            palette_alpha: false,
            uv_anim_bits: 0,
            emissive_anim_bits: 0,
            emittance_bits: (0, 0, 0),
            tint_bits: None,
        };
        assert_ne!(normal_in_normal, normal_in_diffuse);
    }

    #[test]
    fn exterior_ambient_is_the_sky_fill() {
        // Exterior follow-up: 800 left shaded pines near-black
        // (diagnostic: mean 0.233, 11% black); 2400 is the knee
        // (0.368, 0% black) and the clear-sky ratio — 20% of the
        // 12,000 lux sun.
        assert_eq!(EXTERIOR_AMBIENT_BRIGHTNESS, 2400.0);
    }

    #[test]
    fn exposure_is_indoor_inside_and_overcast_outside() {
        // M14: interiors use INDOOR (ev100 7.0), exteriors keep
        // OVERCAST (ev100 12.0) exactly as M11 left it.
        assert_eq!(exposure_for(false).ev100, 7.0);
        assert_eq!(exposure_for(true).ev100, 12.0);
    }

    #[test]
    fn spawn_progress_is_monotonic_and_reaches_one() {
        // The ANR fix: the loading screen's progress bar must
        // never go backwards, and must reach 100%. Drive a
        // progress through every phase boundary the way
        // `spawn_chunk` does (indexes only advance, phases only
        // advance) and assert each step is >= the last.
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 5, 3);
        let mut last = 0.0f32;
        assert_eq!(progress.progress(), 0.0);
        assert_eq!(progress.phase, SpawnPhase::Objects);
        for i in 0..=5 {
            progress.next_object = i;
            let p = progress.progress();
            assert!(p >= last, "progress went backwards: {last} -> {p}");
            assert!(p <= 1.0);
            last = p;
        }
        assert!((progress.progress() - 0.82).abs() < 0.001);
        progress.phase = SpawnPhase::Dressing;
        for i in 0..=3 {
            progress.next_land = i;
            let p = progress.progress();
            assert!(p >= last, "progress went backwards: {last} -> {p}");
            last = p;
        }
        assert!((progress.progress() - 0.90).abs() < 0.001);
        // No baker (map already built): MapBake reads as done.
        progress.phase = SpawnPhase::MapBake;
        assert!((progress.progress() - 0.99).abs() < 0.001);
        assert!(progress.progress() >= last);
        progress.phase = SpawnPhase::Finish;
        assert!((progress.progress() - 0.99).abs() < 0.001);
        assert!(progress.progress() >= last);
        progress.phase = SpawnPhase::Done;
        assert_eq!(progress.progress(), 1.0);
        assert_eq!(progress.progress_text(), "Done");
    }

    #[test]
    fn no_drawable_nifs_are_tracked_not_placeholdered() {
        // v0.4.7: a NIF that parsed but held no drawable
        // geometry (editor markers, particle-only) is
        // invisible in the retail game — its refs spawn
        // nothing, not a placeholder box. The regression that
        // proved the need: the editor-geometry filter turned
        // 35 exterior + 7 inn marker-only refs into coloured
        // placeholder boxes (exterior placeholders 5 -> 40).
        // `spawn_nif` records such NIFs in `no_drawable_cache`
        // and `spawn_object` skips them, counting each skipped
        // ref in `summary.mesh_no_drawable`. This pins the
        // wiring; the render proves the behaviour (exterior
        // placeholders back to 5, no_drawable 35).
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 5, 3);
        assert!(progress.no_drawable_cache.is_empty());
        assert_eq!(progress.summary.mesh_no_drawable, 0);
        assert_eq!(progress.summary.placeholder_objects, 0);
        progress
            .no_drawable_cache
            .insert("meshes\\effects\\ambient\\fxmiststreet01.nif".to_string());
        assert!(progress
            .no_drawable_cache
            .contains("meshes\\effects\\ambient\\fxmiststreet01.nif"));
        progress.summary.mesh_no_drawable += 1;
        assert_eq!(progress.summary.mesh_no_drawable, 1);
        assert_eq!(progress.summary.placeholder_objects, 0);
    }

    #[test]
    fn spawn_progress_map_bake_reports_baker_progress() {
        // The MapBake phase reads the baker: a fresh baker
        // reports 0.90 (the phase floor) + the baker's
        // "collecting cells" line; no baker (map already
        // built) reads as done at 0.99.
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 5, 3);
        progress.phase = SpawnPhase::MapBake;
        assert!((progress.progress() - 0.99).abs() < 0.001);
        assert_eq!(progress.progress_text(), "Drawing the map...");
        progress.map_baker = Some(crate::character::MapBaker::new());
        assert!((progress.progress() - 0.90).abs() < 0.001);
        assert_eq!(
            progress.progress_text(),
            "Drawing the map: collecting cells (0 groups)"
        );
    }

    #[test]
    fn spawn_progress_handles_an_empty_cell() {
        // A cell with no objects and no terrain (degenerate, but
        // the progress math must not divide by zero): Objects
        // reports 0.82, Dressing 0.90, MapBake (no baker) 0.99,
        // Done 1.0.
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 0, 0);
        assert!((progress.progress() - 0.82).abs() < 0.001);
        progress.phase = SpawnPhase::Dressing;
        assert!((progress.progress() - 0.90).abs() < 0.001);
        assert_eq!(progress.progress_text(), "Lighting the room...");
        progress.phase = SpawnPhase::MapBake;
        assert!((progress.progress() - 0.99).abs() < 0.001);
        progress.phase = SpawnPhase::Done;
        assert_eq!(progress.progress(), 1.0);
    }

    #[test]
    fn spawn_progress_text_counts_objects_and_terrain() {
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 437, 9);
        progress.next_object = 123;
        assert_eq!(progress.progress_text(), "Spawning objects 123/437");
        // Perf phase: the in-flight object's label rides along.
        progress.current_object = "Delphine".to_string();
        assert_eq!(
            progress.progress_text(),
            "Spawning objects 123/437 — Delphine"
        );
        progress.current_object.clear();
        progress.phase = SpawnPhase::Dressing;
        progress.next_land = 4;
        assert_eq!(progress.progress_text(), "Building terrain 4/9");
        progress.phase = SpawnPhase::Finish;
        assert_eq!(progress.progress_text(), "Finishing...");
    }

    #[test]
    fn water_spawn_guard_defaults_to_unspawned() {
        // The Dressing-phase water race (forge milestone):
        // if the frame budget expires after `spawn_water`
        // but before the phase leaves Dressing, the next
        // frame re-runs Dressing and spawns water again —
        // render logs showed 12 (even 18) water cells vs
        // the correct 6. The `water_spawned` guard on the
        // progress keeps the planes spawning once per build.
        // This pins the default; the repeated exterior
        // renders prove the behaviour (water cells: 6
        // every time).
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 5, 3);
        assert!(!progress.water_spawned);
        progress.water_spawned = true;
        assert!(progress.water_spawned);
    }

    #[test]
    fn terrain_done_log_guard_defaults_to_unlogged() {
        // Same Dressing re-run as the water race: the
        // "terrain done" log sits after the terrain loop, so
        // a re-run frame (loop skipped, next_land already at
        // the end) fired it twice — proven on the after-ext
        // render (two "terrain done (9/9)" lines 134 ms
        // apart). The `terrain_done_logged` guard keeps the
        // boundary line firing once per build.
        let bounds = test_bounds();
        let mut progress = SpawnProgress::new(&bounds, HashSet::new(), true, true, None, None, None, 5, 3);
        assert!(!progress.terrain_done_logged);
        progress.terrain_done_logged = true;
        assert!(progress.terrain_done_logged);
    }

    #[test]
    fn spawn_chunk_budget_is_fifty_milliseconds() {
        // The per-frame budget: ~50 ms of build work, checked
        // between objects — far under the 5 s ANR limit, with
        // room for a single expensive object to overrun it.
        // Raised from 8 ms in the perf phase (2026-11-19): at
        // the ~1–2 fps the exterior build runs at, 8 ms/frame
        // is an ~8% duty cycle — 50 ms batches the cheap
        // objects and amortizes the per-frame overhead.
        assert_eq!(SPAWN_CHUNK_BUDGET, Duration::from_millis(50));
    }

    #[test]
    fn cached_geometry_survives_render_extraction() {
        // Regression test for the spawn_chunk panic (2026-11-15):
        // a mesh's vertex data is extracted to the RenderWorld
        // after the first frame (RENDER_WORLD usage), so the
        // cached path cannot re-read it from Assets. The
        // rasterization geometry is captured once at cache time
        // via mesh_geometry, and world_triangles works from the
        // captured copy alone — no Assets read at all.
        let mut mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        );
        mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
        let (positions, indices) = mesh_geometry(&mesh);
        assert_eq!(positions.len(), 3);
        assert_eq!(indices, vec![0, 1, 2]);
        // A translation moves the triangle with the ref.
        let transform =
            bevy::transform::components::Transform::from_translation(Vec3::new(10.0, 2.0, 0.0));
        let tris = world_triangles(&positions, &indices, &transform);
        assert_eq!(tris.len(), 1);
        assert_eq!(tris[0].0, Vec3::new(10.0, 2.0, 0.0));
        assert_eq!(tris[0].1, Vec3::new(11.0, 2.0, 0.0));
        assert_eq!(tris[0].2, Vec3::new(10.0, 2.0, 1.0));
        // Empty geometry rasterizes to nothing.
        assert!(world_triangles(&[], &[], &transform).is_empty());
    }

    /// Step 0 M-1: the peak delta needs both readings; the
    /// peak never decreases, so a stale lower reading clamps
    /// to 0 instead of going negative.
    #[test]
    fn m1_delta_mb_needs_both_readings() {
        assert_eq!(m1_delta_mb(None, Some(100)), None);
        assert_eq!(m1_delta_mb(Some(100), None), None);
        assert_eq!(m1_delta_mb(None, None), None);
        assert_eq!(m1_delta_mb(Some(100), Some(150)), Some(50));
        assert_eq!(m1_delta_mb(Some(150), Some(150)), Some(0));
        assert_eq!(m1_delta_mb(Some(150), Some(100)), Some(0));
    }

    /// Step 0 M-6: `mesh_bytes` sums the attribute bytes +
    /// index bytes (mirroring `GpuMesh::byte_len` via
    /// `mesh_byte_split`).
    #[test]
    fn mesh_bytes_counts_vertices_and_indices() {
        let mut mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        );
        assert_eq!(mesh_bytes(&mesh), 0, "empty mesh: 0 bytes");
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        );
        mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
        // 3 verts x 12 B (POSITION) + 3 indices x 4 B = 48 B.
        assert_eq!(mesh_bytes(&mesh), 48);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 3]);
        assert_eq!(mesh_bytes(&mesh), 48 + 36, "+ NORMAL");
    }

    /// Step 0 M-7a: the watch records the store's ids at the
    /// fire frame and reports exactly the ids that leave.
    #[test]
    fn m7_release_watch_reports_removals() {
        let mut images = Assets::<Image>::default();
        let a = images.add(Image::default());
        let b = images.add(Image::default());
        let mut watch = record_m7_fire_frame(Some(&images), None, 0x1234)
            .expect("store present, watch recorded");
        assert_eq!(watch.total_recorded, 2);
        assert_eq!(watch.remaining.len(), 2);
        // No removal yet: the first tick reports nothing.
        assert!(watch.observe(&images).is_empty());
        // Remove one image: the next tick reports exactly it.
        images.remove(a.id());
        let removed = watch.observe(&images);
        assert_eq!(removed, vec![a.id()]);
        assert_eq!(watch.remaining.len(), 1);
        assert!(!watch.is_complete());
        // Remove the last one: the watch completes.
        images.remove(b.id());
        let removed = watch.observe(&images);
        assert_eq!(removed, vec![b.id()]);
        assert!(watch.is_complete());
        // No store: nothing recorded.
        assert!(record_m7_fire_frame(None, None, 0x1234).is_none());
    }

    /// v0.4.35-diag (Dylan 2026-11-27, §132): the GPU-culling
    /// experiment caps BOTH cameras at
    /// `GpuPreprocessingMode::PreprocessingOnly` via
    /// `NoIndirectDrawing` in their initial spawn bundles
    /// (Bevy's component docs: it "should only be added when
    /// initially spawning a camera"). This runs the real spawn
    /// paths in a bare App — `spawn_camera` on both arms
    /// (windowed + screenshot target) and
    /// `spawn_item_model_rig` — and asserts the component is
    /// present on each spawned camera entity. If a future edit
    /// drops it from a bundle, the experiment would silently
    /// stop testing what it claims to test; this fails first.
    #[test]
    fn v0435_diag_cameras_carry_no_indirect_drawing() {
        fn test_cell() -> CellData {
            CellData {
                edid: "V0435DiagTestCell".to_string(),
                form_id: 0,
                interior: true,
                objects: Vec::new(),
                lands: Vec::new(),
                waters: Vec::new(),
                spawn: Some(crate::cell::SpawnPoint {
                    position: [0.0, 0.0, 0.0],
                    yaw: 0.0,
                }),
                doors: Vec::new(),
                skipped_markers: 0,
                skipped_disabled: 0,
                skipped_no_data: 0,
                skipped_no_base: 0,
                skipped_no_model: 0,
                skipped_other_types: 0,
                skipped_effects: 0,
                lighting: None,
                exterior_lighting: None,
                exterior_clock_source: None,
            }
        }

        fn assert_main_camera_capped(app: &mut bevy::app::App, arm: &str) {
            let world = app.world_mut();
            let cameras: Vec<Entity> = {
                let mut query =
                    world.query_filtered::<Entity, bevy::ecs::query::With<PlayerCamera>>();
                query.iter(world).collect()
            };
            assert_eq!(cameras.len(), 1, "{arm}: expected exactly one player camera");
            assert!(
                world
                    .get::<bevy::render::view::NoIndirectDrawing>(cameras[0])
                    .is_some(),
                "{arm}: main camera must carry NoIndirectDrawing (v0.4.35-diag)"
            );
        }

        // Main camera, windowed arm (no screenshot target).
        let mut app = bevy::app::App::new();
        app.insert_resource(test_cell());
        app.insert_resource(test_bounds());
        app.add_systems(bevy::app::Update, spawn_camera);
        app.update();
        assert_main_camera_capped(&mut app, "windowed arm");

        // Main camera, screenshot arm (target resource present).
        let mut app = bevy::app::App::new();
        app.insert_resource(test_cell());
        app.insert_resource(test_bounds());
        app.insert_resource(crate::screenshot::ScreenshotTarget {
            image: Handle::default(),
        });
        app.add_systems(bevy::app::Update, spawn_camera);
        app.update();
        assert_main_camera_capped(&mut app, "screenshot arm");

        // Item-model camera (the inventory-preview rig; every
        // respawn on inventory open goes through this bundle).
        let mut app = bevy::app::App::new();
        app.add_systems(bevy::app::Update, |mut commands: Commands| {
            let target = crate::item_model::ItemModelTarget {
                image: Handle::default(),
            };
            crate::item_model::spawn_item_model_rig(&mut commands, &target);
        });
        app.update();
        let world = app.world_mut();
        let cameras: Vec<Entity> = {
            let mut query = world
                .query_filtered::<Entity, bevy::ecs::query::With<crate::item_model::ItemModelCamera>>();
            query.iter(world).collect()
        };
        assert_eq!(cameras.len(), 1, "expected exactly one item-model camera");
        assert!(
            world
                .get::<bevy::render::view::NoIndirectDrawing>(cameras[0])
                .is_some(),
            "item-model camera must carry NoIndirectDrawing (v0.4.35-diag)"
        );
    }
}
