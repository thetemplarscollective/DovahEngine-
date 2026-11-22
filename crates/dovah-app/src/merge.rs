//! Static mesh merging (rendering round 3): collapse the
//! per-sub-mesh entities into one entity per (material, region
//! bucket), cutting the draw-call count without changing what
//! renders.
//!
//! The v0.4.16 phone log shows the inn at 815 sub-meshes / 815
//! draws and the exterior at 2,218 — every sub-mesh is its own
//! entity, its own draw, its own state change. Merging is the
//! structural fix for that cost: the triangles are identical,
//! the materials are identical, only the entity count drops.
//! Nothing is dropped, LOD'd, or skipped — the merge is
//! geometry-preserving by construction (same vertices, same
//! indices, same material, same transform).
//!
//! What merges: static, opaque-or-cutout sub-meshes with full
//! vertex data (positions + normals + uvs, tangents optional)
//! and no vertex colors. What never merges:
//! - hinge / spin / blade sub-meshes (doors, mill wheel,
//!   sawmill blade — they move),
//! - alpha-blend meshes (transparent sort granularity would
//!   change — merged transparent geometry sorts as one object),
//! - vertex-colored meshes (the merged mesh has no color
//!   attribute),
//! - NPC parts, water, and terrain (they never go through
//!   `spawn_nif`'s merge hook).
//!
//! Buckets: the merge key is (material, 8 m region bucket,
//! tangents-present). Bucketing preserves frustum culling
//! outdoors (one AABB per bucket, not one per scene); the
//! tangents bit keeps normal mapping exact (a merged mesh is
//! either all-tangents or none — a mixed mesh would lose the
//! normal map on the tangent-carrying parts).
//!
//! Lifetime: the [`MergeSet`] lives in `SpawnProgress`.
//! `spawn_nif` records each mergeable placement (both the
//! cache-hit and cache-miss paths — the vertex data comes from
//! the `CachedSubmesh` arcs, captured at cache time, because
//! the Bevy mesh's data is extracted to the RenderWorld after
//! the first frame and cannot be re-read). The Finish phase
//! flushes the set into one entity per key, before InGame, and
//! removes the individual mesh assets for merged sub-meshes (a
//! later NPC placement of the same model needs the handle
//! during the build, so the assets are created, then removed
//! once the merged meshes exist). NOTE (P3, 2026-11-20; FIXED
//! 2026-11-22): the removal frees only the CPU-side main-world
//! asset — the GPU buffers release only when the LAST handle
//! drops (Bevy's render world unloads on `AssetEvent::Unused`,
//! not on `Removed`), and `mesh_cache` retained the sub-mesh
//! handles, so the merged mesh AND its source sub-meshes both
//! occupied GPU memory for the scene's lifetime. Finish now
//! drops the merged handles from the cache too
//! (`drop_merged_handles` in scene.rs), so the buffers release
//! at Finish. The old claim that the merge "never doubles the
//! steady-state geometry memory" was wrong for GPU memory
//! until this fix.
//! Mergeability is a STATIC property of the sub-mesh; the
//! per-placement npc_ref check
//! happens at record time, because the mesh cache is shared
//! between ground models (static, mergeable) and worn parts
//! (moving, never merged).
//!
//! Gameplay is unaffected: pickup / crosshair / interact are
//! position-based (not entity-based), and the floor-grid
//! rasterization reads the same cache arcs, not the entities.

use bevy::prelude::*;
use bevy::render::mesh::{Indices, Mesh, PrimitiveTopology, VertexAttributeValues};

/// Region bucket size in metres (outdoor culling granularity).
/// The inn spans ~20 m, so it merges into ~3x3 buckets; the
/// exterior keeps per-region culling.
pub const MERGE_BUCKET_SIZE: f32 = 8.0;

/// One merge bucket: all merged geometry sharing a material, a
/// region, and tangent presence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MergeKey {
    pub material: Handle<StandardMaterial>,
    pub bucket: (i32, i32),
    pub has_tangents: bool,
}

/// Accumulated geometry for one merge key.
#[derive(Debug, Default)]
pub struct MergeAccum {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    indices: Vec<u32>,
    /// Sub-meshes recorded into this bucket.
    submeshes: u32,
}

/// The per-scene merge set: one accumulator per key, plus the
/// totals for the build-done log.
#[derive(Debug, Default)]
pub struct MergeSet {
    buckets: std::collections::HashMap<MergeKey, MergeAccum>,
    /// Sub-meshes recorded (merged, not individually spawned).
    pub recorded_submeshes: u32,
    /// Triangles recorded.
    pub recorded_tris: u64,
}

/// The merge outcome, logged at build-done.
#[derive(Debug, Default, Clone, Copy)]
pub struct MergeStats {
    /// Merged entities spawned (one per key).
    pub merged_entities: u32,
    /// Sub-meshes folded into those entities.
    pub merged_submeshes: u32,
    /// Triangles in the merged meshes.
    pub merged_tris: u64,
}

/// The region bucket for a world position (8 m cells in XZ).
pub fn bucket_for(position: Vec3) -> (i32, i32) {
    (
        (position.x / MERGE_BUCKET_SIZE).floor() as i32,
        (position.z / MERGE_BUCKET_SIZE).floor() as i32,
    )
}

/// Whether a sub-mesh may merge. Pure — unit-tested.
/// `blend` is the NIF alpha mode; `has_vertex_colors` /
/// `has_normals` / `has_uvs` describe the converted mesh;
/// `animated` is hinge/spin/blade presence.
pub fn mergeable(
    blend: dovah_nif::AlphaBlend,
    has_vertex_colors: bool,
    has_normals: bool,
    has_uvs: bool,
    animated: bool,
) -> bool {
    if animated || has_vertex_colors || !has_normals || !has_uvs {
        return false;
    }
    // Blend + Additive (transparent) meshes sort per-entity;
    // merging them would change the sort granularity. Opaque
    // covers alpha-tested cutout too (the cutoff lives in the
    // material key, so it is homogeneous per bucket) — cutout
    // is order-independent within a material.
    matches!(blend, dovah_nif::AlphaBlend::Opaque)
}

impl MergeSet {
    /// Record one mergeable placement: transform the cached
    /// vertex data by the placement transform and append it to
    /// the (material, bucket, tangents) accumulator. The
    /// geometry is NIF-local Bevy coords (the cache arcs);
    /// `transform` is the placement (translation in metres,
    /// rotation, uniform XSCL scale). Normals/tangents get the
    /// rotation only, renormalized (uniform scale preserves
    /// direction).
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        material: Handle<StandardMaterial>,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        uvs: &[[f32; 2]],
        tangents: &[[f32; 4]],
        indices: &[u32],
        transform: &Transform,
    ) {
        if positions.is_empty() || indices.is_empty() {
            return;
        }
        let key = MergeKey {
            material,
            bucket: bucket_for(transform.translation),
            has_tangents: !tangents.is_empty(),
        };
        let accum = self.buckets.entry(key).or_default();
        let base = accum.positions.len() as u32;
        let rot = transform.rotation;
        let scale = transform.scale;
        for (i, p) in positions.iter().enumerate() {
            // Full placement transform: scale, rotate, translate.
            let local = Vec3::new(p[0] * scale.x, p[1] * scale.y, p[2] * scale.z);
            let world = rot * local + transform.translation;
            accum.positions.push([world.x, world.y, world.z]);
            // Normals: rotation only (uniform scale), renormalized.
            let n = normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
            let wn = (rot * Vec3::from(n)).normalize_or_zero();
            accum.normals.push([wn.x, wn.y, wn.z]);
            accum.uvs.push(uvs.get(i).copied().unwrap_or([0.0, 0.0]));
            if !tangents.is_empty() {
                let t = tangents.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 1.0]);
                let wt = (rot * Vec3::new(t[0], t[1], t[2])).normalize_or_zero();
                // Handedness (w) survives the rotation unchanged
                // (a rotation preserves the frame's chirality).
                accum.tangents.push([wt.x, wt.y, wt.z, t[3]]);
            }
        }
        for &i in indices {
            accum.indices.push(base + i);
        }
        accum.submeshes += 1;
        self.recorded_submeshes += 1;
        self.recorded_tris += (indices.len() / 3) as u64;
    }

    /// Flush the set into one entity per key: build a Bevy mesh
    /// per bucket, add it to Assets, and spawn it with the
    /// bucket's material at the identity transform (the
    /// placement transforms are baked into the vertices).
    /// Entities carry `SceneEntity` so scene unload cleans them
    /// up like any other spawned mesh. Consumes the set.
    /// Returns the merge stats for the build-done log.
    pub fn flush(
        mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
    ) -> MergeStats {
        let mut stats = MergeStats {
            merged_submeshes: self.recorded_submeshes,
            merged_tris: self.recorded_tris,
            ..Default::default()
        };
        for (key, accum) in self.buckets.drain() {
            if accum.positions.is_empty() || accum.indices.is_empty() {
                continue;
            }
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::MAIN_WORLD
                    | bevy::asset::RenderAssetUsages::RENDER_WORLD,
            );
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_POSITION,
                VertexAttributeValues::Float32x3(accum.positions),
            );
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_NORMAL,
                VertexAttributeValues::Float32x3(accum.normals),
            );
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_UV_0,
                VertexAttributeValues::Float32x2(accum.uvs),
            );
            if key.has_tangents {
                mesh.insert_attribute(
                    Mesh::ATTRIBUTE_TANGENT,
                    VertexAttributeValues::Float32x4(accum.tangents),
                );
            }
            mesh.insert_indices(Indices::U32(accum.indices));
            // The AABB is computed at render-world extraction
            // (`Mesh::take_gpu_data` stores `final_aabb`) — no
            // manual AABB work is needed for frustum culling.
            let handle = meshes.add(mesh);
            commands.spawn((
                Mesh3d(handle),
                MeshMaterial3d(key.material),
                Transform::IDENTITY,
                crate::scene::SceneEntity,
            ));
            stats.merged_entities += 1;
        }
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::mesh::VertexAttributeValues;

    /// A unit triangle in the XY plane, normal +Z, with UVs.
    fn tri() -> (
        Vec<[f32; 3]>,
        Vec<[f32; 3]>,
        Vec<[f32; 2]>,
        Vec<[f32; 4]>,
        Vec<u32>,
    ) {
        (
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[0.0, 0.0, 1.0]; 3],
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            vec![[1.0, 0.0, 0.0, 1.0]; 3],
            vec![0, 1, 2],
        )
    }

    #[test]
    fn bucket_for_cells_eight_metres_in_xz() {
        assert_eq!(bucket_for(Vec3::new(0.0, 0.0, 0.0)), (0, 0));
        assert_eq!(bucket_for(Vec3::new(7.9, 0.0, 7.9)), (0, 0));
        assert_eq!(bucket_for(Vec3::new(8.0, 0.0, 0.0)), (1, 0));
        // Negative coords floor, they do not truncate toward 0.
        assert_eq!(bucket_for(Vec3::new(-0.1, 0.0, -0.1)), (-1, -1));
        assert_eq!(bucket_for(Vec3::new(-8.0, 0.0, -16.0)), (-1, -2));
        // Height never changes the bucket.
        assert_eq!(bucket_for(Vec3::new(0.0, 100.0, 0.0)), (0, 0));
    }

    #[test]
    fn mergeable_rejects_animated_blend_and_vertex_colors() {
        use dovah_nif::AlphaBlend;
        // Opaque covers alpha-tested cutout (the cutoff is in
        // the material key) — it merges.
        assert!(mergeable(AlphaBlend::Opaque, false, true, true, false));
        assert!(!mergeable(AlphaBlend::Blend, false, true, true, false));
        assert!(!mergeable(AlphaBlend::Additive, false, true, true, false));
        assert!(!mergeable(AlphaBlend::Opaque, true, true, true, false));
        assert!(!mergeable(AlphaBlend::Opaque, false, false, true, false));
        assert!(!mergeable(AlphaBlend::Opaque, false, true, false, false));
        assert!(!mergeable(AlphaBlend::Opaque, false, true, true, true));
    }

    #[test]
    fn record_transforms_vertices_and_normals() {
        let mut set = MergeSet::default();
        let (pos, nrm, uv, tan, idx) = tri();
        let mat = Handle::<StandardMaterial>::default();
        // 90-degree yaw about Y + 2 m up + 2x scale: the
        // triangle's (1,0,0) corner lands at (0,2,-2).
        let t = Transform {
            translation: Vec3::new(0.0, 2.0, 0.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::splat(2.0),
        };
        set.record(mat, &pos, &nrm, &uv, &tan, &idx, &t);
        assert_eq!(set.recorded_submeshes, 1);
        assert_eq!(set.recorded_tris, 1);
        let accum = set.buckets.values().next().unwrap();
        assert_eq!(accum.positions.len(), 3);
        // (1,0,0) * 2 = (2,0,0), yaw 90deg -> (0,0,-2), + (0,2,0).
        assert!((accum.positions[1][0] - 0.0).abs() < 1e-5);
        assert!((accum.positions[1][1] - 2.0).abs() < 1e-5);
        assert!((accum.positions[1][2] - (-2.0)).abs() < 1e-5);
        // Normal +Z yawed 90deg -> +X.
        assert!((accum.normals[0][0] - 1.0).abs() < 1e-5);
        assert!((accum.normals[0][1]).abs() < 1e-5);
        assert!((accum.normals[0][2]).abs() < 1e-5);
        // UVs pass through unchanged.
        assert_eq!(accum.uvs[1], [1.0, 0.0]);
        // Tangent handedness survives.
        assert_eq!(accum.tangents[0][3], 1.0);
    }

    #[test]
    fn record_offsets_indices_across_submeshes() {
        let mut set = MergeSet::default();
        let (pos, nrm, uv, tan, idx) = tri();
        let mat = Handle::<StandardMaterial>::default();
        let t = Transform::IDENTITY;
        set.record(mat.clone(), &pos, &nrm, &uv, &tan, &idx, &t);
        set.record(mat, &pos, &nrm, &uv, &tan, &idx, &t);
        let accum = set.buckets.values().next().unwrap();
        assert_eq!(accum.positions.len(), 6);
        assert_eq!(accum.indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(accum.submeshes, 2);
    }

    #[test]
    fn flush_splits_by_material_bucket_and_tangents() {
        let mut app = App::new();
        app.add_plugins(bevy::asset::AssetPlugin::default());
        app.init_asset::<Mesh>();
        app.init_asset::<StandardMaterial>();
        // Two distinct, real material handles.
        let (mat_a, mat_b) = {
            let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            (
                materials.add(StandardMaterial::default()),
                materials.add(StandardMaterial::default()),
            )
        };
        let (pos, nrm, uv, tan, idx) = tri();
        let mut set = MergeSet::default();
        let here = Transform::IDENTITY;
        let far = Transform::from_translation(Vec3::new(100.0, 0.0, 0.0));
        // Same material + bucket + tangents: one bucket.
        set.record(mat_a.clone(), &pos, &nrm, &uv, &tan, &idx, &here);
        set.record(mat_a.clone(), &pos, &nrm, &uv, &tan, &idx, &here);
        // Different material: a second bucket.
        set.record(mat_b, &pos, &nrm, &uv, &tan, &idx, &here);
        // Different bucket: a third.
        set.record(mat_a.clone(), &pos, &nrm, &uv, &tan, &idx, &far);
        // No tangents: a fourth (tangents split the key).
        set.record(mat_a, &pos, &nrm, &uv, &[], &idx, &here);
        assert_eq!(set.recorded_submeshes, 5);

        // `resource_scope` hands the test both the meshes
        // resource and a `&mut World` for Commands at once
        // (two plain `world_mut()` borrows would conflict).
        let stats = app.world_mut().resource_scope(|world, mut meshes| {
            let mut commands = world.commands();
            set.flush(&mut commands, &mut meshes)
        });
        app.update();
        assert_eq!(stats.merged_entities, 4);
        assert_eq!(stats.merged_submeshes, 5);
        assert_eq!(stats.merged_tris, 5);
        // Four entities spawned, each with the merge marker.
        let mut state = app.world_mut().query::<&crate::scene::SceneEntity>();
        let count = state.iter(app.world()).count();
        assert_eq!(count, 4);
        // The merged meshes hold the right vertex counts:
        // bucket 1 has 2 triangles (6 verts), the rest 1 each.
        let meshes = app.world().resource::<Assets<Mesh>>();
        let mut verts: Vec<usize> = meshes
            .iter()
            .filter_map(|(_, m)| match m.attribute(Mesh::ATTRIBUTE_POSITION) {
                Some(VertexAttributeValues::Float32x3(p)) => Some(p.len()),
                _ => None,
            })
            .collect();
        verts.sort_unstable();
        assert_eq!(verts, vec![3, 3, 3, 6]);
    }
}
