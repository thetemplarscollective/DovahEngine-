# Water Step 0 (§3.5 pin) — Cortana handoff (Wave 2a, §135)

Scope: `crates/dovah-app/src/water.rs` ONLY (code + its tests).
Step 1 (material hygiene in `spawn_water`) and Step 2 were NOT
done — Step 0 only, per the wave brief. No scene.rs edits.

## The change

`animate_water_flow` gains a second system parameter,
`Option<Res<AnimTimeOverride>>` (`crate::uvanim::AnimTimeOverride`),
placed after `Time` — the same parameter order as
`animate_uv_scroll` (uvanim.rs:103–118).

### Before (time evaluation)

```rust
pub fn animate_water_flow(
    time: Option<Res<Time>>,
    mut meshes: ResMut<bevy::asset::Assets<Mesh>>,
    mut query: Query<(&mut WaterFlow, &bevy::render::mesh::Mesh3d)>,
) {
    let Some(time) = time else {
        return;
    };
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (mut flow, mesh_handle) in query.iter_mut() {
        if flow.speed <= 0.0 {
            continue;
        }
        let (direction, speed) = (flow.direction, flow.speed);
        flow.offset += flow_uv_delta(direction, speed, dt);
        // Wrap at 1.0: the textures repeat, so the wrap is
        // invisible, and it keeps the floats small forever.
        flow.offset = Vec2::new(flow.offset.x.fract(), flow.offset.y.fract());
        let Some(mut mesh) = meshes.get_mut(mesh_handle.id()) else {
            continue;
        };
        let uvs: Vec<[f32; 2]> = flow
            .base_uvs
            .iter()
            .map(|[u, v]| [u + flow.offset.x, v + flow.offset.y])
            .collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    }
}
```

### After (time evaluation)

New pure helper (the pinned evaluation):

```rust
pub fn flow_offset_at(direction: Vec2, speed: f32, t: f32) -> Vec2 {
    let raw = direction * speed * t;
    Vec2::new(raw.x.fract(), raw.y.fract())
}
```

The per-plane UV write is factored unchanged into
`write_flow_uvs(meshes, flow, mesh_handle)` (same get_mut
tolerance, same base + offset construction, same attribute
insert — moved, not modified).

```rust
pub fn animate_water_flow(
    time: Option<Res<Time>>,
    anim_time: Option<Res<AnimTimeOverride>>,
    mut meshes: ResMut<bevy::asset::Assets<Mesh>>,
    mut query: Query<(&mut WaterFlow, &bevy::render::mesh::Mesh3d)>,
) {
    // Pinned path: absolute evaluation from the override
    // time. `Time` is not consulted — the override is the
    // whole point of the deterministic render.
    if let Some(anim_time) = anim_time {
        let t = anim_time.0;
        for (mut flow, mesh_handle) in query.iter_mut() {
            if flow.speed <= 0.0 {
                continue;
            }
            flow.offset = flow_offset_at(flow.direction, flow.speed, t);
            write_flow_uvs(&mut meshes, &flow, mesh_handle);
        }
        return;
    }
    let Some(time) = time else {
        return;
    };
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (mut flow, mesh_handle) in query.iter_mut() {
        if flow.speed <= 0.0 {
            continue;
        }
        let (direction, speed) = (flow.direction, flow.speed);
        flow.offset += flow_uv_delta(direction, speed, dt);
        // Wrap at 1.0: the textures repeat, so the wrap is
        // invisible, and it keeps the floats small forever.
        flow.offset = Vec2::new(flow.offset.x.fract(), flow.offset.y.fract());
        write_flow_uvs(&mut meshes, &flow, mesh_handle);
    }
}
```

Everything else is preserved: flow direction/speed still come
from `WaterFlow::from_watr_flow` (NAM0 via the WATR record,
unchanged); the system still drives exactly the same planes
(`WaterFlow` + `Mesh3d` query, unchanged); the update cadence
is unchanged (same registrations in player.rs / screenshot.rs,
which only name the function — a system-parameter addition is
transparent to them; neither file was touched). The
`speed <= 0.0` skip, the `dt <= 0.0` early return, and the
missing-mesh tolerance all behave as before. The wrap in
`flow_offset_at` is the same per-component `fract()` the
accumulated path has always applied, so the two paths agree
on wrap semantics.

## Why the phone path is unchanged (from the code)

1. `AnimTimeOverride` is inserted at exactly one site:
   lib.rs (screenshot branch), from the `--anim-time` CLI
   argument. The windowed/phone app construction never
   inserts it. (Verified by grep: the only non-test
   `insert_resource(uvanim::AnimTimeOverride` in the tree is
   that screenshot-branch site, lib.rs:1452; the remaining
   insert sites are inside test modules.)
2. In `animate_water_flow`, the override branch is entered
   only when the resource exists. On the phone it never
   exists, so control falls through to the pre-change body:
   same `Option<Res<Time>>` no-op when Time is absent, same
   `delta_secs()` accumulation via `flow_uv_delta`, same
   per-frame `fract()` wrap, same UV write. The fall-through
   body is the old function text with only the mesh-write
   lines replaced by the `write_flow_uvs` call carrying the
   identical operations.
3. The regression test below
   (`flow_system_without_override_accumulates_as_before`)
   pins this behaviour numerically against the pre-change
   formula.

## Tests

New tests (all in water.rs `mod tests`):

- `flow_offset_at_is_direction_times_speed_times_t_wrapped`
  — (a) pure: offset == direction × speed × t mod 1 at fixed
  t values, incl. the exact axis case (0.25 tiles/s × 6 s =
  1.5 → 0.5), t = 0 → ZERO, a two-component wrap case
  ((0.6, 0.8) × 0.5 × 3.0 = (0.9, 1.2) → (0.9, 0.2)), and the
  river's own flow vector at t = 10 s.
- `flow_system_pins_offset_to_anim_time_override` — (a)+(b)
  system level: app with `AnimTimeOverride(6.0)`; after one
  update the component offset is exactly (0.5, 0) and the
  mesh UVs are base + 0.5; after a second update at the same
  override time, offset and UVs are bit-identical — absolute
  evaluation, no accumulation drift.
- `flow_system_without_override_accumulates_as_before` —
  (c) regression: app with NO override resource, manual
  100 ms steps; first update (delta 0) moves nothing; after
  three advancing updates the offset is 0.25 × 0.3 = 0.075 —
  the pre-change accumulation formula — and the mesh UVs are
  base + offset.

Pre-existing water tests unchanged (plane geometry, flow
direction mapping, `flow_uv_delta`, base colour,
`flow_system_scrolls_mesh_uvs_in_app`, noise texture).

## Suite

Full dovah-app lib suite: **544 passed / 0 failed /
1 ignored**, run twice with identical results (the second run
after `touch`ing water.rs to force recompilation — zero
warning lines in either run).

Baseline bookkeeping: at HEAD 588cfd4 the suite stood at
537 / 0 / 1. During this wave Ultron's defect-5 commit
(988727a) landed on top, adding 4 tests of his own
(→ 541 / 0 / 1); this change adds the 3 water tests above
(→ 544 / 0 / 1). All three new tests pass by name, and the
pre-existing `flow_system_scrolls_mesh_uvs_in_app` still
passes. Zero regressions.

Process note: the first suite attempt failed to COMPILE on
two E0063 errors in scene.rs test initializers (missing
`emissive_anim_bits`) — that was Ultron's sconce work
mid-flight in the shared tree, not this change; the suite
was re-run after his commit 988727a completed scene.rs, and
the water change itself compiled clean on both attempts.

## Deviations

None from the brief or from Church's Step 0 text ("absolute
offset when present, accumulation otherwise" — implemented
exactly so).
