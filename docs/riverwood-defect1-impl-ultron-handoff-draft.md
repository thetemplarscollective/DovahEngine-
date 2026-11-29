# §134 Defect 1 (+2) — Implementation Handoff (Ultron, 2026-11-28)

IMPLEMENTATION of the fix designed in
`docs/riverwood-visual-defects-ultron-handoff-draft.md` (Defect 1;
Defect 2, the neck seam, rides it — same root cause). Dylan's
"fix everything" order (2026-11-28) authorized it; §134
(ce05377) records the plan. NO APK built. The v0.4.35-diag
experiment's preserved files were NOT touched (diskcache.rs,
render_diag.rs, diag.rs, texdecode.rs untouched; scene.rs
changes are confined to the actor spawn path — no camera code).

## What changed

### crates/dovah-nif/src/lib.rs (+280/−21 region)
- `NifFile::meshes()` now delegates to a new private
  `meshes_impl(Option<&HashMap<String, Transform>>)`;
  `meshes()` = `meshes_impl(None)` — the default path is the
  old code verbatim apart from threading the parameter.
- NEW `NifFile::meshes_with_bone_overrides(&HashMap<String,
  Transform>)`: same assembly, but a skinned shape's bone whose
  node NAME appears in the map binds against the override world
  transform instead of the file's own composed world.
- NEW `NifFile::bone_world_transforms() -> HashMap<String,
  Transform>`: every node's composed world transform by name
  (scene-graph walk mirroring `meshes()`'s traversal — same
  roots, same composition, switch nodes descend into the active
  child only; unreached nodes keep their local transform, the
  same fallback `mesh_from_skin` applies; first node of a
  duplicated name wins; empty names skipped).
- NEW `NifFile::skin_bind_transforms(Option<&...>) ->
  Vec<SkinBind>` + `pub struct SkinBind { shape_name, bone_name,
  bind }`: per-bone bind matrices `B_b = BoneWorld ∘ BoneSkin ∘
  GeomSkin` resolved through the SAME code path as assembly
  (diagnostic surface for the bind-consistency tests). Binds are
  comparable only within one shape — each instance carries its
  own GeomSkin.
- Bone resolution factored into `resolve_bone_world` (override
  by non-empty node name → composed world → local fallback →
  identity), used by both `mesh_from_skin` and
  `skin_bind_transforms`. `mesh_from_block` /
  `mesh_from_bs_tri_shape` / `mesh_from_skin` thread the
  optional map through; all other callers pass `None`.

### crates/dovah-app/src/npc.rs (+292)
- NEW `is_facegen_head_path(&str) -> bool` (path contains
  `FaceGenData\FaceGeom\`, case-insensitive).
- NEW private `torso_body_path(parts)`: the torso model among
  an NPC's resolved parts — under `Character Assets\` with
  "body" in the file name (skips hands/feet parts sharing the
  folder). Verified against the real plugin: ARMA MOD2 strings
  are full paths (`Actors\Character\Character Assets\
  MaleBody_1.NIF`).
- NEW `BoneOverrideCache` (per-body-path
  `HashMap<String, Arc<HashMap<String, Transform>>>`, Default):
  `facegen_overrides(&mut AssetProvider, parts)` builds the
  map from the NPC's torso body NIF via
  `bone_world_transforms()`, cached per body path. Returns
  `None` when the NPC has no FaceGen head part, no torso part,
  or the body NIF can't be read/parsed — the head then loads
  exactly as before.
- Three new tests (below).

### crates/dovah-app/src/scene.rs (+27, 7 hunks — no camera code)
- `SpawnProgress` gains `bone_override_cache:
  crate::npc::BoneOverrideCache` (+ init in `new()`).
- `spawn_nif` gains a final parameter
  `bone_overrides: Option<&HashMap<String, dovah_nif::Transform>>`;
  its enumerate step dispatches to
  `meshes_with_bone_overrides` when `Some`, else `meshes()`.
- Actor branch (`spawn_object`): for the FaceGen head part
  only, computes the NPC's overrides through the cache and
  passes them; body/outfit parts pass `None`. The regular
  object call site passes `None`.
- Scope notes: the head NIF path is unique per NPC, so the
  per-path mesh cache can never serve a head assembled without
  its NPC's overrides. `prefetch_nif_materials` still uses
  plain `meshes()` — overrides do not affect materials or
  textures. The (dead-code) player doll path is untouched.

## Tests — measured before/after

New tests in `npc::tests` (real test-data assets):

1. `facegen_heads_bind_consistently_with_body_overrides` —
   all three inn heads (Delphine 00013478 / FemaleBody,
   Orgnar 00013479 / MaleBody, Embry 0003550b / MaleBody),
   full part lists (torso+hands+feet+head). Per-shape bind
   deviation vs that shape's head-bone bind:
   - BEFORE (stub worlds): head skin instance — Spine2 bind
     trans (0, +12.14, +1.61), pitch +7.68° vs Head bind
     (−0.16, +0.11, 0.00), +0.05° → **Δ 12.14 u / 7.63°**.
     Hair instances worse: clavicle binds off by **≈14.1 u /
     35.4°**. (The research handoff's "13.6 u" was the rim
     displacement; the bind-matrix deviation measures 12.14 u
     in the skin instance.)
   - AFTER (body overrides): Spine2 bind becomes
     (0, −0.00, 0.00), pitch −0.00° (the body's −7.68° world
     cancels BoneSkin's +7.68° exactly, as designed); in the
     hair instances Spine2 AND both clavicles collapse exactly
     onto the Head bind. **Worst deviation across all shapes
     and all three heads: 0.20 u / 0.05°** — inside the
     required < 1 u / < 0.5° with 5–10× margin.
   - The test also asserts the BEFORE state exceeds the
     thresholds, so it cannot pass vacuously if the defect
     stops reproducing.
2. `facegen_head_rim_stays_behind_nose_with_overrides` —
   head skin mesh forward extent (local frame), all 3 heads:
   - Delphine (FemaleHeadBreton): **16.76 → 11.09**
   - Orgnar (MaleHeadNord): **18.06 → 11.45**
   - Embry (MaleHeadNord): **18.17 → 11.77**
   The before top-Y verts form a cluster at neck-stub height
   (z ≈ −8); the after top-Y verts are a tight cluster at
   face height (z ≈ 0), x ≈ 0 — the nose. Every other mesh's
   forward extent is unchanged (mouth ≤ 8.31, brows ≤ 8.47,
   beard ≤ 8.66, hair ≤ 7.71) and stays behind the nose.
3. `body_nif_assembly_unchanged_by_override_machinery` —
   MaleBody_1 assembles BYTE-IDENTICALLY (vertices, normals,
   indices) under `meshes()`, under an empty override map,
   and under its OWN bone worlds as overrides. The default
   path and self-consistent files do not move.

Suites (DEBUG=0, -j 1, under the build lock):
- dovah-app lib: **537 passed / 0 failed / 1 ignored, 0
  warnings** (524/0/1 at the §133 baseline; +3 new tests
  here, the rest of the delta is the §134 wave's own tests).
- dovah-nif (lib + integration): **45 + 19 passed / 0
  failed**.

## NOT done
- Desktop render A/B: SKIPPED. Host MemAvailable cycled
  1.6–4.6 GB during this session; a desktop run peaks
  ~4.2 GB RSS and an A/B needs two builds + two runs. The
  numerical evidence above (exact bind cancellation,
  per-mesh extents, flap-cluster identification) stands in
  its place; the phone close-up remains the acceptance gate
  per the research handoff (Delphine + Embry profiles at the
  inn — no sheet under the chin, no black band at the
  throat; Defect 2's verdict rides the same shots).
- No APK built (per assignment). Defects 3–6 untouched.
