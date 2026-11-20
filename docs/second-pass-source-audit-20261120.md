# Second-pass source audit — DovahEngine roadmap (2026-11-20)

**Author:** EDI (subagent 04), materials/rendering research. Read-only audit — no source
edits, no builds, no renders, no commits. Jarvis integrates into the roadmap after review.

**Base snapshot:** `a73638c` ("E1 follow-up: skip refraction-only distortion shapes").
**Recheck snapshot:** `4d36a7a` ("Version 0.4.19", HEAD on `main`).

**Order (Dylan, 2026-11-20):** record the confirmed gaps, add a specific vertex-alpha
review (do not blindly revert M13), correct seven stale roadmap entries, and recheck every
finding against the final integrated tree after the current agents landed. OpenMW and
Mudcrab are references only — both GPL-3.0; this audit describes their behavior and cites
file paths. No OpenMW or Mudcrab code is copied here or into DovahEngine, and no blocks
of their code are pasted into this report. Every recommendation is a fresh implementation.

## 0. Method, snapshots, and the recheck

**Method.** The base snapshot was inspected without checking it out (`git grep` /
`git show a73638c:<path>`). Every finding was then rechecked against HEAD `4d36a7a`.
OpenMW was read at `~/workspace/research/openmw`, Mudcrab at
`~/workspace/research/mudcrab`. Prior art built on, not redone: the round-1 materials/UI
investigation (`docs/materials-ui-investigation-20261119.md`, P10–P16), Church's
foliage/water investigation (`docs/foliage-water-investigation-20261119.md`), Ultron's
round-1/round-2 handoffs, `docs/consolidated-report-20261119.md`, and
`docs/implementation-round-report-20261119.md`.

**Recheck result — the headline first: no finding changed substance between `a73638c`
and HEAD.** The diff between the snapshots is narrow, and it is worth stating exactly:

- `crates/dovah-nif/`, `crates/dovah-esm/`, `crates/dovah-dds/` — **byte-identical**
  (`git diff a73638c HEAD` over those trees is empty). Every parser-level citation in
  this report therefore carries the **same line number at both snapshots**.
- Unchanged inside dovah-app: `cell.rs`, `collision.rs`, `vtxt.rs`, `water.rs`,
  `uvanim.rs`, `config.rs`, `assets.rs`, `merge.rs`, and the rest — the diff touches
  only `convert.rs` (E2 sampler rewrite, 123 lines), `lib.rs` (E2 wiring, D5/D6, §L,
  295 lines), `scene.rs` (D5/D6, loading fix, 327 lines), `texdecode.rs` (loading fix,
  525 lines), plus new `build.rs` and the newly tracked `assets/` + `android_res/`.
- What the recheck actually moved: line numbers in the four changed files (recorded
  per finding below as `a73638c → HEAD`), and nothing else. M13's logic is identical
  after E2's `convert.rs` rewrite. The sampler is still Repeat on all axes after E2.
  The static-UV gate, the double-sided forcing, the upload cap, and the prefetch are
  all intact at HEAD.

**Discipline.** Every claim below is marked **CONFIRMED** (proven from the tree or a
reference file cited by path) or **SUSPECTED** (the mechanism is plausible and the
evidence points that way, but the proof — usually a census, a sweep, or a render — does
not exist yet). Where a claim rests on a round-1 finding that this pass did not re-trace,
it says so. Prevalence figures are stated as UNKNOWN wherever the census or sweep that
would measure them has not been run; the two ready-made probe instruments are named
where they apply.

**Verdict table.**

| # | Gap | Verdict |
|---|---|---|
| 1 | Hidden-node visibility / P10 | CONFIRMED GAP, unchanged |
| 2 | Static UV + texture clamp | CONFIRMED PARTIAL GAP, unchanged |
| 3 | SLSF2_DOUBLE_SIDED | CONFIRMED GAP, unchanged; bit verified 0x10 |
| 4 | Specular slot 7 + gating | CONFIRMED GAP, unchanged |
| 5 | Model-space normals (P13) | CONFIRMED GAP, unchanged |
| 6 | NiVertexColorProperty | CONFIRMED GAP, unchanged |
| 7 | Particle-system pipeline (feature 6) | CONFIRMED GAP — nothing exists |
| 8 | NiLODNode | CONFIRMED GAP, unchanged |
| 9 | Billboard facing | CONFIRMED GAP — parse done, facing absent |
| 10 | Predictive cell preloading | CONFIRMED GAP — nothing exists |
| — | Vertex alpha (M13) | KEEP. Correct; do not revert (§2) |

## 1. The ten gaps

### 1.1 Gap 1 — Hidden-node visibility / P10: CONFIRMED GAP, unchanged

**The tree.** The flag is parsed and never consulted. `AvObject.flags: u32` is a
first-class field (`crates/dovah-nif/src/lib.rs:149`, both snapshots); `parse_node`
reads it through `parse_av_object` (`lib.rs:5365`). The `meshes()` tree walk
(`lib.rs:2472`) pushes every child unconditionally — the `Block::Node` branch
(`lib.rs:2498–2510`) composes the transform and queues all children with no flags test
of any kind. A crates-wide grep for any test of `av.flags` returns nothing: the only
`& 0x01`-style hits are an inventory item-flags check and a vertex-data-flags check,
both unrelated. `NiSwitchNode` *is* handled (active child only, M13 — `lib.rs:2511`
and following), which proves the walk knows how to skip subtrees; it just never does so
for hidden ones.

**Cost.** Hidden shapes — weapon blood overlays, emitter and baked-particle geometry —
render when they shouldn't. The pre-existing white angular mesh near the forge remains
a CANDIDATE cause for this gap, not a confirmed one: no hidden shape has yet been found
in a Riverwood NIF. Prevalence is UNKNOWN.

**References.** Mudcrab's converter computes a hidden set from the block list and skips
those subtrees (`crates/converter/src/material.rs:241`, `hidden_blocks`, used at :186;
its doc comment states the rule plainly: shapes under hidden nodes stay hidden, and
emitter/baked-particle geometry stays hidden for good). OpenMW respects the flag via
its scene-graph node mask (per the round-1 materials investigation; not re-traced this
pass).

**Recommendation (fresh implementation).** In the `meshes()` walk, skip subtrees whose
node `flags` have bit 0 set, and mark them visited so the orphan-fallback loop cannot
resurrect them — the same visited-marking pattern the SwitchNode branch already uses.
Run the ready-made census first: `crates/dovah-app/examples/hidden_shape_census.rs`
(untracked example, written round 1, never run) counts shapes under hidden nodes in
Meshes0/1, mirroring the `meshes()` walk including orphans. Then check the forge mesh
against the census result.

### 1.2 Gap 2 — Static UV and texture-clamp behavior: CONFIRMED PARTIAL GAP, unchanged

Two sub-gaps with different states. The UV transform is half-landed; the clamp mode is
entirely unlanded.

**UV transform — parsed, threaded, applied only to animated materials.** The static
transform is parsed from both shader properties (`uv_offset`/`uv_scale`,
`lib.rs:484–485` and `:540–541`), carried on `Mesh` (`lib.rs:2020–2021`) via
`shader_uv_transform` (`lib.rs:3198–3199`, populated at `:3304` and `:3379`), and
threaded through `scene.rs` into `assemble_material`. There the code documents its own
limit (a73638c `scene.rs:1778–1785`; HEAD `scene.rs:1820–1827`): the static transform
applies ONLY to materials with a `UvOffsetAnim` (the E1 flame scroll, where
`uvanim::UvScroll` carries `base_offset`/`base_scale` as the animation's base);
non-animated materials keep Bevy's identity `uv_transform`, and "the general static-UV
application is a follow-up". For the overwhelming majority of shapes — everything
without a float controller — the authored offset/scale is parsed and then dropped.
`convert.rs` never applies it either (the only `uv_offset` hits there are a default
literal). The mechanism to finish the job already exists: `StandardMaterial.uv_transform`
takes an `Affine2`, and the animated path proves the composition works.

**Clamp mode — parsed, never read.** `texture_clamp_mode` is parsed for both shader
properties (`lib.rs:5809`/`5857` and `:5910`/`5939`, stored at `:490`/`:546` with the
comment that low byte `0x03` is WRAP_S_WRAP_T) and then never read outside the parser —
the only other hits in the whole tree are test literals. The sampler is Repeat on all
axes for every texture (a73638c `convert.rs:706–708`; HEAD `convert.rs:682–684`), and a
test asserts Repeat (`:997–999` → HEAD `:973–975`). Per the `shader_flag_sweep` probe
header, the clamp modes are 0 ClampSClampT, 1 ClampSWrapT, 2 WrapSClampT, 3
WrapSWrapT — DovahEngine's Repeat-everything matches mode 3 only. Prevalence of
non-Wrap modes is UNKNOWN.

**References.** Mudcrab's converter carries `texture_clamp_mode` into the texture
registry as the sampler (`crates/converter/src/material.rs:161`, `:465`, `:475`,
`:528`, `:567`, `:654`) — clamp honored at conversion time. OpenMW carries a texture
matrix into its shaders (`files/shaders/compatibility/shadowcasting.vert:27` applies
`texMat0` to the UVs); its clamp handling was not traced this pass. Mudcrab's static
UV offset/scale handling was not traced this pass either.

**Recommendation (fresh implementation).** (a) Extend the `assemble_material` branch:
set `uv_transform` from the static offset/scale for every material, with the animated
path composing on top of it as it does today. (b) Map `texture_clamp_mode` to the
sampler per texture — note this is a `texdecode`/`convert` change, not a `scene.rs`
one, because in Bevy the sampler lives on the `Image` asset. Run
`crates/dovah-app/examples/shader_flag_sweep.rs` (untracked, written round 1, never
run) first: it counts non-default UV transforms and non-Wrap clamp modes across
Meshes0/1 and sizes both halves of the fix.

### 1.3 Gap 3 — SLSF2_DOUBLE_SIDED: CONFIRMED GAP, unchanged; bit verified 0x10

**The bit is settled.** `SLSF2_DOUBLE_SIDED = 1 << 4` (Mudcrab
`crates/converter/src/material.rs:25`; the `shader_flag_sweep` probe header agrees).
Church's foliage data corroborates it independently: pine foliage `flags2 0x22008031`
has bit 4 set (annotated DoubleSided), pine bark `flags2 0x00008021` does not.

**The tree never reads it.** `double_sided` is forced by material kind, not by data:
Mask shapes get it (a73638c `scene.rs:1878`; HEAD `:1921`), Blend/Add shapes get it
(`:1896` → HEAD `:1939`), and placeholder materials get it (`:2116` → HEAD `:2159`).
Opaque shapes are single-sided regardless of the flag. The only `shader_flags_2` read
in the whole app is bit 6, the P4 glow gate (`scene.rs:735`, the same line at both
snapshots). So the current behavior is: double-sided exactly when the alpha mode
says so — which happens to be right for foliage (it has the flag AND is Mask) and
wrong in both directions elsewhere (opaque double-sided geometry renders single-sided;
single-sided Blend geometry renders double-sided).

**References.** Mudcrab sets double-sided from the flag in both material paths
(`crates/converter/src/material.rs:981` and `:1075`). OpenMW honors double-sided from
the texturing property (`components/nifosg/nifloader.cpp:2667` and `:2715`).

**Recommendation (fresh implementation).** Drive `double_sided` from
`shader_flags_2 & 0x10` (P11). Before switching, run `shader_flag_sweep`: it counts
how many meshes carry a double-sided shader material, which answers whether any
currently-correct shape (Mask without the flag, or Blend without it) would lose its
back faces in the switch. If the sweep finds Mask shapes without the flag, the fix
needs a measured decision (flag-only vs flag-OR-Mask), not a blind swap.

**Trap for future readers.** The `face_feature_probe` prints a field labelled
`double_sided_flag` (`crates/dovah-app/examples/face_feature_probe.rs:1038`), but the
value is a FaceGen-path heuristic (`let dbl =
path.to_ascii_lowercase().contains("facegendata")`, line 814) — it never reads any
shader flag. Do not cite the probe as evidence about the flag.

### 1.4 Gap 4 — Specular slot 7 and specular gating: CONFIRMED GAP, unchanged

**No gate.** `SLSF1_SPECULAR` is bit 0 — verified twice over (Mudcrab
`crates/converter/src/material.rs:19`, `SLSF1_SPECULAR: u32 = 1`; OpenMW
`components/nif/property.hpp:110`, `BSSFlag1_Specular = 0x00000001`). DovahEngine
never tests it. The only `shader_flags_1` reads in the tree are the refraction check
(bits 15/16 — `ShaderMaterial::refraction`, `lib.rs:1441`) and the effect-shader
palette/falloff checks (bits 4/5/6 — `EffectShaderMaterial`, `lib.rs:1472–1483`).
`scene.rs` never reads `shader_flags_1` for behavior at all (only test literals).
Instead, `skyrim_reflectance` converts specular strength unconditionally, with a 0.15
floor (a73638c `convert.rs:415–419`; HEAD `:395–399`) — so a material whose author
disabled specular still gets a faint specular term, and nothing distinguishes
"specular off" from "specular weak".

**No slot 7.** The `Textures` struct (`lib.rs:1373`) carries diffuse, normal, glow,
height, environment, environment_mask, and gradient — there is no specular slot, and a
crates-wide grep for slot-7 / `_s.dds` handling returns nothing. The round-1 `_s`
census found 29 entries, all character/skin textures — so the map half of this gap is
NPC-skin-only in scope, while the gate half affects every material in the game.

**References.** OpenMW gates on the flag (`property.hpp:149`, `specular()`), and its
shader takes the specular color from the material (`files/shaders/compatibility/bs/
default.frag:75`). Mudcrab gates publication on the flag (`publish_specular`,
`crates/converter/src/material.rs:667`) with two rules this audit endorses as behavior
to reproduce, not code to copy: on a model-space-normal material the `_s` red channel
is the gloss mask, and an unbound `_s` on such a material means NO specular at all
(`:680–682`); and specular zero must be published explicitly, because omitting it
leaves the default shine in place.

**Recommendation (fresh implementation).** P12 in two stages, as specified round 1:
(a) gate — materials without SLSF1_SPECULAR get reflectance 0 explicitly (not the
default, not the 0.15 floor); (b) maps — texture-set slot 7 as the specular map, the
normal map's alpha as the specular mask for tangent-space materials, and the
model-space rule above. Note the interaction with the blown counter tankard (standing
defect 3): an ungated specular term is a SUSPECTED contributor to that overexposure,
not a confirmed one — the gate is worth landing on correctness grounds regardless, and
the tankard render is the test that would promote or demote the suspicion.

### 1.5 Gap 5 — Model-space normals (P13): CONFIRMED GAP, unchanged

**The tree has no model-space concept.** A crates-wide grep for `model_space` /
`MODEL_SPACE` at `a73638c` returns nothing — no flag check, no branch, no comment.
`SLSF1_MODEL_SPACE_NORMALS` is bit 12 (`1 << 12`, Mudcrab
`crates/converter/src/material.rs:20` and `vendor/project-wormhole-nif/src/
nif_file.rs:1463`). Every normal map in DovahEngine goes through the tangent-space
path: tangents are computed in `convert.rs`, `flip_normal_map_y = true` is set
unconditionally when a normal map binds (`scene.rs`, material assembly), and the
normal map is bound without any space branch. A model-space normal map — whose vectors
are already in model space and must NOT go through the TBN transform — is therefore
mis-transformed wherever one occurs.

**References.** Mudcrab records the convention per material (`"model_space"` vs
`"directx"`, `crates/converter/src/material.rs:558–564`) and applies the specular
interaction described in §1.4. OpenMW's compatibility shader reconstructs the normal
Z in tangent space (`files/shaders/compatibility/bs/default.frag:79–81`); its
model-space handling was not traced this pass.

**Recommendation (fresh implementation).** A per-material branch: when bit 12 is set,
do not apply the TBN transform to the sampled normal (and apply the model-space
specular rule from §1.4). Prevalence is UNKNOWN — `shader_flag_sweep` does not cover
bit 12, so extend that probe (or write a small sweep) before sizing the fix. The fix
itself is a branch, not a subsystem.

### 1.6 Gap 6 — NiVertexColorProperty: CONFIRMED GAP, unchanged

**The property is not parsed.** The `Block` dispatch (`lib.rs:4412–4630`) has no
`NiVertexColorProperty` arm; such blocks fall to `Block::Unknown`, whose own doc
comment lists "animation, collision, particles, ..." as the unparsed classes
(`lib.rs:1213–1214`). Vertex colors themselves ARE used — they flow from the skin
partition (or inline vertex data) into `Mesh.vertex_colors` and then into
`Mesh::ATTRIBUTE_COLOR` (`convert.rs:256–278`, including the M13 force) — but always
with one semantics: diffuse multiply, Bevy's default (`pbr_fragment.wesl:51–52`,
`base_color = in.color`).

**What the property carries.** Per the format and OpenMW, `NiVertexColorProperty`
selects the vertex mode (which lighting terms the vertex color feeds) and the light
mode. OpenMW parses it (`components/nif/property.cpp:570`, `property.hpp:558`) and
uses it: the modes are None / Emission / AmbientAndDiffuse / Ambient / Diffuse /
Specular (`files/shaders/lib/material/colormodes.glsl:4–9`), applied in
`vertexcolors.glsl`; the loader defaults to AmbientAndDiffuse when vertex colors are
present and to light mode EmiAmbDif (`components/nifosg/nifloader.cpp:2779–2792`); and
the shadow shader keys its alpha passthrough off the mode
(`files/shaders/compatibility/shadowcasting.vert:30–34`).

**Impact assessment.** SUSPECTED small but unmeasured: most Skyrim shapes presumably
use the default AmbientAndDiffuse mode, which is exactly what Bevy's multiply does —
so the gap is silent for them. Shapes with Emissive mode (vertex color should glow
rather than shade) or Specular mode would render wrong. Prevalence of non-default
modes is UNKNOWN; the property itself is rare in Skyrim data (SUSPECTED, not
measured — no census exists).

**Recommendation (fresh implementation).** Parse the property (vertex mode + light
mode) and map the non-default modes: Emissive feeds the emissive term, Specular feeds
the specular tint path, None ignores the vertex colors. Census first — a header scan
counting `NiVertexColorProperty` blocks and their modes across Meshes0/1 would size
this in one run.

### 1.7 Gap 7 — The Skyrim particle-system pipeline (feature 6): CONFIRMED GAP — nothing exists

**Nothing exists — not a stub, not a partial.** The dispatch has no `NiParticleSystem`,
`NiParticlesData`, or `NiPSys*` arm. The word "particle" in `dovah-nif` appears only
twice: the `BsTriShapeBlock.particle_vertices` / `particle_normals` /
`particle_triangles` fields — the half-precision copy of the mesh the game uses for
its particle system, with the comment "Parsed, but the mesh assembler ignores it"
(`lib.rs:340–345`) — and a layout comment in the `BSDynamicTriShape` docs. In
`dovah-app`, "particle" appears only in comments: particle-only NIFs spawn invisible
or as placeholders (`scene.rs:162`, `:1036`, `:2210`, `:2897`, `:3169` at `a73638c`).

**The cost, concretely.** The E1 verdict names it: the hearth fire's orange body
comes from the fire NIF's particle systems — shader [13] `FXFireAtlas02` + gradient
for fire particles, [47] `SmokeParticles01` for smoke — "feature 6, NOT implemented"
(`docs/implementation-round2-ultron-handoff-draft.md:871–875`). E1's flipbook gives
white-hot cores; the orange tongues and the smoke are particles. The same gap covers
waterfall mist, soul wisps, ash, magic effects, and every other particle system
game-wide. This is the largest of the ten gaps: a subsystem, not a fix.

**References.** OpenMW has the full pipeline: a modifier parser
(`components/nif/particle.hpp` — GrowFade, ColorModifier, Gravity, Bomb, planar and
spherical colliders, Rotation) and an osgParticle-based renderer
(`components/nifosg/nifloader.cpp` includes the osgParticle headers and
`particle.hpp`). Mudcrab has NO particle system in its Rust crates — the only hits
are incidental mentions (a comment in `material.rs:240`, `lod/retail/bto.rs`,
dummy content, streaming costs). DovahEngine and Mudcrab share this gap; OpenMW is
the only one of the three with a working implementation.

**Recommendation (fresh implementation).** Feature 6 as its own milestone, not a
sub-item of the lighting work: (a) parse `NiParticleSystem` + emitters + the common
modifiers (grow/fade, color, gravity, rotation); (b) a GPU billboard-point renderer
(or CPU-simulated quads for the first slice); (c) the hearth fire NIF as the
acceptance case — orange body + smoke, verified against the E1 renders. Note the
companion dependency: particles are camera-facing quads, so billboard facing (§1.9)
is the natural prerequisite — or the two land together.

### 1.8 Gap 8 — NiLODNode: CONFIRMED GAP, unchanged

**The switching node is not parsed; the LOD geometry is parsed and flattened.** The
dispatch has no `NiLODNode` arm — such blocks fall to `Unknown`. What DOES exist is
adjacent, not equivalent: `NiSwitchNode` is parsed and honored (active child only,
M13 — `lib.rs:191–200`, walk at `:2511`), and `BSLODTriShape` is parsed with its
three LOD level sizes (`lod_sizes: [u32; 3]`, `lib.rs:222`) — but mesh assembly calls
`mesh_from_geometry` on the full geometry (`lib.rs:2995–2997`) and never reads
`lod_sizes`. There is no distance-based switching anywhere in the tree, and no
`.btt`/`.lst` readers (Church §6.9 documented the tree-billboard format from the
files; the readers were never written). Net: every object renders at full detail at
every distance.

**References.** OpenMW parses the node (`components/nif/node.cpp:461–467`,
`node.hpp:231` — it derives from `NiSwitchNode`) and converts it to an `osg::LOD`
with per-child ranges (`components/nifosg/nifloader.cpp:565–573`, `:931–933`),
including handling for the semantic difference that NiLODNode uses only the last
child with a compatible range while `osg::LOD` uses all of them (`:99–110`). Mudcrab
has NO `NiLODNode` handling anywhere in its crates (grep empty); its LOD work is a
design document (`docs/specs/engine/lod-architecture.md` — tier model, streaming
integration, Phase 0–5 delivery plan with tree billboards in Phase 3) plus reader-only
retail LOD code. DovahEngine and Mudcrab share the gap; OpenMW is the only one of the
three that switches LOD at runtime.

**Recommendation (fresh implementation).** In slices: (a) parse `NiLODNode` + its
ranges; (b) distance switching — a per-frame system that shows the child whose range
contains the camera distance (the `NiSwitchNode` active-child machinery is the model);
(c) honor `BSLODTriShape.lod_sizes` at the geometry level; (d) tree billboards
(`.btt`/`.lst`) as the later phase. The performance case is SUSPECTED, not measured:
Church §6.8 estimated 10–25% outdoor frame-time saving from billboarding distant
trees, unquantified until an LOD design exists. Prevalence of `NiLODNode` in Skyrim
NIFs is UNKNOWN (it was not in Church's top-type census — a header scan would settle
it).

### 1.9 Gap 9 — Billboard facing: CONFIRMED GAP — parse done, facing absent

**The parse half landed in round 1; the facing half does not exist.** `NiBillboardNode`
got its parse arm in `a1eb3fc` (`lib.rs:4468–4476`): it parses as a plain `Node` with
the `billboard_mode` u16 read, so the parent transform composes and the E1 flames
stand upright instead of lying flat at log height. That was the geometry half. The
facing half — rotating the children to face the camera each frame, per the node's
mode — has no code at all: a grep for "billboard" across `crates/dovah-app/src/`
returns nothing at either snapshot. Children keep their authored orientation. 786 NIF
files (3.6%) contain a `NiBillboardNode` (Church census) — glows, flames, and effect
cards across the game.

**What vanilla does, and what the gap costs.** The node rotates its children toward
the camera per frame, per mode: always face camera, rotate about the up axis, or rigid
face camera (the mode enum is visible in OpenMW's `components/nif/node.hpp:294`; the
u16 in the NIF selects it). Without facing, a billboard viewed off-axis shows its edge
instead of its face — thinner and dimmer than vanilla, vanishing at grazing angles.
The E1 flames are the live case: correct position, static orientation. Any glow or
flame card the player circles will read wrong.

**References.** OpenMW IMPLEMENTS facing: the loader wraps billboard children in an
auto-transform node selected per mode (`components/nifosg/nifloader.cpp:683–700`),
with unhandled modes logged and given a default transform. Mudcrab parses the mode
but does NOT convert facing — Church §6.4 records its position verbatim: the children
keep the node's authored orientation. DovahEngine currently matches Mudcrab, not
OpenMW.

**Recommendation (fresh implementation).** A per-frame facing system: billboard
entities rotate toward the camera by their parsed mode (RotateAboutUp constrains the
rotation to the Y axis). Cheap — few billboard entities are on screen at once, and the
mode is already parsed. One design question for the implementer, flagged as
SUSPECTED/unchecked rather than a confirmed defect: `merge.rs` merges static geometry
by (mesh, material) — if billboard children are merged into static batches, per-frame
facing cannot move them. The facing design must either exclude billboard entities
from merging or merge per billboard node.

### 1.10 Gap 10 — Predictive cell preloading: CONFIRMED GAP — nothing exists

**Nothing exists — and the nearest neighbor is not preloading.** `prefetch_nif_materials`
(a73638c `scene.rs:2236`; HEAD `:2279`) pre-flights a NIF's *materials* inside the
current cell build, so a spawn doesn't stall on a texture decode. That is intra-build
scheduling, not preloading. Door transitions load the destination cell on demand
(`cell::load_cell`, `lib.rs:1455`; `begin_spawning` on entering the Spawning state).
No adjacent-cell loading, no background preload, no preload cache exists anywhere in
the tree. (The `preload_run_ms` hits in `ruffle.rs` / `ruffle_dialogue.rs` are SWF
settling timings — unrelated.)

**References.** OpenMW has a dedicated `CellPreloader`
(`apps/openmw/mwworld/cellpreloader.cpp` / `.hpp`): a background thread preloads
rendering meshes and collision shapes for the objects in a cell, with a cache governed
by an expiry delay and min/max sizes, plus terrain preload positions. Mudcrab
explicitly does NOT preload — its door-crossing module states it in the module docs
(`crates/engine/src/door_crossing.rs:27`): "There is no preload: the fade simply holds
until the destination is resident and uploaded." DovahEngine and Mudcrab share the
gap; OpenMW is the only one of the three that preloads.

**Recommendation (fresh implementation).** Background preloading of the cells adjacent
to the player's position (exteriors) and the destinations of nearby doors (interiors),
bounded by a cache budget. It builds on parts that now exist: the worker-thread
decode pool, the persistent texture cache, and — since the loading fix — the boundary
eviction hook and the counters that would measure the win (jobs, re-decodes, build
times). Two design questions to settle first: (a) preloading into the 4 GiB cache
budget competes with the live scene, so budget accounting must include preloaded
cells; (b) the expected benefit is SUSPECTED, not measured — door-to-outside time is
the metric (v0.4.18: ~71 s; the loading fix targets ~42 s), and preloading attacks
the remainder, which has no measurement yet. Measure the fix's result before sizing
this one.

## 2. Vertex-alpha review — M13 stands; do not revert

**Verdict up front: KEEP M13. Do not revert it.** The recheck confirms it is present,
correct for its proven case, and — critically — load-bearing for the depth/shadow
agreement below. What follows is the review Dylan ordered: what the source channel
means, where M13's blanket application goes beyond the proven case, and the
depth/shadow proof.

### 2.1 M13 recheck: present and correct at both snapshots

M13 forces vertex alpha to 1.0 for alpha-tested (cutout) shapes at mesh-conversion
time: when `mesh.alpha_cutoff.is_some()`, the vertex colors are rewritten with alpha
1.0 (RGB untouched) before being inserted as `ATTRIBUTE_COLOR`; non-cutout shapes
keep their vertex alpha untouched. Locations: a73638c `convert.rs:256–278` (comment
anchor `:266`); HEAD `convert.rs:239–261` (comment anchor `:246`). The logic is
byte-identical in behavior between the snapshots — E2's `convert.rs` rewrite touched
the sampler region only and did not move or alter this block. The regression test
`cutout_mesh_forces_vertex_alpha_opaque` exists at both snapshots (a73638c
`convert.rs:838`; HEAD `:814`).

Note for future citations: Church's round-1 report cited this code at
`convert.rs:197–209` — that was correct for the tree he read, but the block had
already moved by `a73638c`. The line numbers in this section are the current ones.

The `alpha_cutoff` provenance is unchanged: `alpha_test_cutoff` (`dovah-nif`
`lib.rs:1861`) turns an `NiAlphaProperty` with bit 9 set into `threshold/255`;
`alpha_cutoff()` (`lib.rs:3015`) attaches it to the `Mesh` (`alpha_cutoff` field,
`lib.rs:1974`). So M13's trigger is exactly "this shape is alpha-tested".

### 2.2 What the vertex alpha channel means

**Per the format.** Vertex colors are per-vertex RGBA. The alpha channel is a
per-vertex opacity multiplier the shader applies to the diffuse — gated by
`SLSF1_VERTEX_ALPHA` (bit 3; Mudcrab `crates/converter/src/material.rs:23`). It is
authored data with real variation: Church measured pine foliage vertex alpha at mean
0.43 (0.313 on the sampled shape), 69.7% of verts below the 0.439 cutoff, 27.8%
exactly 0 — and it correlates with radius (inner needles ~0.10, outer ~0.72). It is
not noise; it is the author's fade.

**Per OpenMW (verified this pass).** For TreeAnim shapes, the fragment alpha is NOT
multiplied by the vertex (diffuse) alpha — the alpha test sees the texture alpha
alone: `files/shaders/compatibility/bs/default.frag:70–73` guards the multiply with
`if (!useTreeAnim)` before the alpha test. The shadow vertex shader does the same
thing: `files/shaders/compatibility/shadowcasting.vert:31` sets the alpha
passthrough to 1.0 for TreeAnim, `gl_Color.a` otherwise. Two things follow. First,
M13's outcome for trees is independently confirmed by a second engine: ignore vertex
alpha in the test, for both the visible and the shadow pass. Second — and this is the
part M13 goes beyond — OpenMW's ignore is TreeAnim-SPECIFIC: for non-TreeAnim
shapes, the vertex alpha IS multiplied into the tested alpha.

**Per Mudcrab.** The converter does not special-case vertex alpha at all: its alpha
contract takes the shader flags as ignored parameters
(`crates/converter/src/material.rs:1276–1288`) and decides Cutout vs Blend from the
alpha property alone. Its engine, however, patches Bevy's prepass so the depth/shadow
alpha test DOES include the vertex color (`crates/engine/src/prepass_vertex_alpha.rs`
— the module exists because Bevy's prepass otherwise ignores it; see §2.3). So the
three engines disagree in mechanism: OpenMW ignores vertex alpha for TreeAnim only,
Mudcrab includes it everywhere (by patching the prepass), DovahEngine forces it to
1.0 for all cutout shapes at the mesh level.

### 2.3 The blanket-application question: CONFIRMED for trees, SUSPECTED beyond them

M13 applies to every mesh with an `alpha_cutoff`, not just TreeAnim shapes. For
trees, that is CONFIRMED correct (OpenMW's identical semantics + the pine render
evidence: without the force, the foliage renders as bare twigs). For NON-TreeAnim
cutout shapes — fences, grates, lattice, any alpha-tested shape with vertex-alpha
variation — whether vanilla ignores vertex alpha in the test is UNKNOWN. M13's own
comment asserts the general claim ("Bethesda's cutout tests the texture alpha against
the NIF threshold"), but the evidence in-tree is the pine case plus OpenMW's
TreeAnim-only rule. The blanket application is therefore an extrapolation, and it
should be recorded as SUSPECTED rather than proven for the non-tree population.

The honest way to close it: find a non-TreeAnim cutout shape with vertex-alpha
variation, render it with M13 and without it, and compare against a vanilla
reference. Until that A/B exists, the recommendation is to KEEP the blanket
application — it is correct for the dominant cutout population (trees), no
counter-example has surfaced in any render, and narrowing it to TreeAnim-only would
risk re-breaking foliage on a theoretical point. Reverting it outright would
re-break the pines for certain. That is why Dylan's "do not blindly revert" is the
right order: the burden of proof is on the revert, and it has not been met.

### 2.4 Depth/shadow agreement: CONFIRMED for Mask; one SUSPECTED follow-up for Blend

Dylan's question: does the shadow/depth pass respect the same alpha test as the
color pass, or can an alpha-tested pixel cast a solid shadow / write solid depth?
For Mask (cutout) materials the answer is CONFIRMED agreement — proven from the
vendored Bevy shaders, by two independent mechanisms:

1. **The visible pass** starts from the vertex color (`pbr_fragment.wesl:51–52`,
   `base_color = in.color`), multiplies the texture, and tests the combined alpha in
   `alpha_discard` (`pbr_functions.wesl:98–121`, GEQUAL against the cutoff). With
   M13, vertex alpha is 1.0, so the test sees texture alpha alone.
2. **The depth/shadow prepass** never sees the vertex color at all.
   `prepass_sample_color_and_alpha_discard` (`pbr_prepass_functions.wesl`) computes
   material base color × sampled texture and passes that to `prepass_alpha_discard`
   (`:21–37`), which discards below the cutoff for Mask. The prepass vertex shader
   DOES carry the vertex color to the fragment (`prepass.wesl:126–127`, `out.color =
   vertex.color`) — but the fragment's discard path never multiplies it in. For our
   materials the base color is white (alpha 1.0) when textured, so the prepass also
   tests texture alpha alone.
3. **The discard is actually enabled in shadow views.** `AlphaMode::Mask` sets the
   `MAY_DISCARD` pipeline key (`material.rs:696`), which defines `MAY_DISCARD` in the
   prepass shader (`prepass/mod.rs:461–462`), and shadow views run the prepass
   pipeline (`prepass/mod.rs:198`, `:229`, `:738` — `ShadowView` is in the prepass
   queries). An alpha-tested pixel therefore cannot cast a solid shadow or write
   solid depth: the same fragments are discarded in every pass.

So the agreement holds twice over: M13's mesh-level force would make the passes
agree even if the prepass sampled vertex colors, and the prepass doesn't sample them
anyway. A GPU-side capture would still be the gold-standard confirmation, but the
code-level proof is complete and the two mechanisms are independent — either one
alone would suffice.

**The Mudcrab contrast proves the point from the other side.** Mudcrab's engine
patches the Bevy prepass to multiply the vertex color into the discard
(`crates/engine/src/prepass_vertex_alpha.rs`) — precisely because its pipeline does
NOT force vertex alpha, so without the patch its depth/shadow pass would disagree
with its visible pass. DovahEngine needs no such patch BECAUSE of M13. Record the
dependency: if M13 were ever reverted or narrowed, the prepass patch (or an
equivalent) would become necessary at the same time.

**One SUSPECTED follow-up — Blend/Add shadows.** Blend shapes do not write depth
(`depth_write_enabled = false` for the transparent pass, `mesh.rs:3529–3534`), so
there is no depth question for them. But they DO cast shadows: the only
`NotShadowCaster` in `scene.rs` is the sky dome (exactly one use at both snapshots),
so Blend/Add shapes render into shadow maps, where the prepass tests texture alpha
against a 0.05 cutoff while the visible pass blends with vertex alpha. A
nearly-transparent Blend shape (low vertex alpha, opaque texture — waterfall fog is
the candidate) could therefore cast a visible shadow while being nearly invisible.
This is SUSPECTED, not confirmed — it needs a render check, not a code change. If a
shadow render shows fog or glass casting slabs, the fix is to exclude Blend/Add
shapes from shadow casting, not to touch M13.

### 2.5 Vertex-alpha verdict

- M13 stays. Present, correct, tested, and load-bearing for the depth/shadow
  agreement. E2 did not disturb it.
- The blanket application to all cutout shapes (not just TreeAnim) is SUSPECTED
  correct beyond trees and CONFIRMED correct for trees. Close it with a non-TreeAnim
  cutout A/B against a vanilla reference when one is available.
- Depth/shadow agreement for Mask materials is CONFIRMED by code-level proof in
  both directions.
- The Blend-shadow divergence is SUSPECTED and needs one render check.

## 3. Stale-entry corrections

Each of Dylan's seven claims was verified against the tree with file:line evidence.
Six confirm cleanly. One — the alpha-test functions — confirms with a qualification
that the correction wording must carry. Nothing here was taken on faith.

### 3.1 "Terrain tiling is already 24 repeats" — CONFIRMED

`TILE_QUADS: f32 = 32.0 / 24.0` (`crates/dovah-app/src/vtxt.rs:44`, both snapshots),
with a comment documenting the basis: Skyrim tiles 24× per cell
(`fLandTextureTilingMult=3.0`, 12 repeats per quadrant), so one quad (1/32 of a cell
edge) carries 32/24 = 1.333 tiles. The fix commit is `293ffd6` (TILING, round 1).
The old 4.0 baked 8 tiles per cell — 3× too coarse. "24 repeats" means 24 tiles per
cell edge, and that is what the tree bakes.

**Correction:** any entry describing ground tiling as too coarse, or listing a tiling
fix as outstanding, is stale. The tiling fix shipped in v0.4.18 (`293ffd6`) and is
preserved in v0.4.19.

### 3.2 "XRDS is a delta" — CONFIRMED

`effective_light_radius(record_radius, xrds)` (`crates/dovah-app/src/cell.rs:617`,
both snapshots) adds the ref's XRDS value to the record radius, and its doc comment
states it outright: "XRDS is a DELTA from the record" (`cell.rs:608–609`). The
evidence is the 12,148-LIGH-ref sweep (lighting round 2): 89% of refs carry XRDS,
25.1% of values are negative, and record + XRDS never goes ≤ 0 — a distribution an
override could not produce. The call site reads the XRDS field and applies the delta
(`cell.rs:994–1004`).

One honest footnote: xEdit/Creation Kit cross-confirmation of the delta semantics is
still owed (the sweep is our own evidence; no second tool has confirmed it). That is
a cross-check, not a blocker — it does not make the claim unconfirmed.

**Correction:** any entry describing XRDS as an override, or as unresolved, is stale.
XRDS is a delta from the record radius, proven by the sweep; only the xEdit/CK
cross-check remains open.

### 3.3 "Water surface spawning exists" — CONFIRMED

`spawn_water` (`crates/dovah-app/src/scene.rs:4498` at `a73638c`; `:4595` at HEAD)
spawns a water plane per water surface, called from the build at `:4211` / `:4298`.
Flow animation exists too: `animate_water_flow` scrolls each plane's UVs by the WATR
NAM0 flow vector (`crates/dovah-app/src/water.rs`, `WaterFlow::from_watr_flow`,
`flow_uv_delta` — the NAM0 magnitude reads as m/s and produces a visibly flowing
0.39 tiles/s). Spawning and flow are both done.

What is NOT done is the water LOOK: Church found the surface flat and grey, with
roughness 0.06 + reflectance 0.9 + ambient wash as the SUSPECTED causes. The roadmap
line "Water — a real river running through town" conflates the two: the river runs;
it does not yet look right.

**Correction (Dylan, 2026-11-20 13:16 EST, after the v0.4.19 phone log): the
code-level claim above stands — `spawn_water` runs on the phone (the v0.4.19 log
shows `water done (6 cells)`) — but the ROADMAP conclusion was wrong. Dylan:
"we dont have water actually." A water system that does not read as water on the
phone is not a done feature, whatever the code does. The DONE line proposed in §4
was removed from roadmap v050 and the original NEXT line ("Water — a real river
running through town") restored. The remaining water work is the whole feature as
played, not just surface shading. Lesson recorded: code existence is not feature
existence; the phone verdict is the gate for any DONE claim.

### 3.4 "All eight alpha-test functions exist" — CONFIRMED WITH QUALIFICATION

The enum has all eight variants (`AlphaTestFunction`, `dovah-nif` `lib.rs:1878`:
Always, Less, Equal, LessEqual, Greater [default], NotEqual, GreaterEqual, Never),
and the mapping function handles all eight arms (`alpha_mode_for_test`, a73638c
`scene.rs:886`; HEAD `:884`). So the claim as stated — the functions exist — is
CONFIRMED.

The qualification: only four of the eight render as specified. Greater maps to
`Mask(threshold.next_up())` (Bevy's Mask is GEQUAL, so GREATER needs the next float
up), GreaterEqual to `Mask(threshold)`, Never to an unreachable Mask, and Always to
Opaque — which is the CORRECT rendering of "no test". But LESS, LEQUAL, EQUAL, and
NOTEQUAL have no Bevy Mask equivalent and fall back to Opaque, documented in the
function's own comment, on the strength of the sweep proving none of them occur in
Skyrim SE's data (P9: non-GREATER occurs 0 times in real data). "All eight exist" is
true; "all eight render correctly" would be overstated.

**Correction:** all eight alpha-test functions exist as parsed values with a mapping
table; four render as specified (Always, Greater, GreaterEqual, Never) and four
(Less, LessEqual, Equal, NotEqual) fall back to Opaque — safe because none occur in
Skyrim SE's data, but the fallback must stay documented, not silently assumed.

### 3.5 "The 16 MiB upload cap is wired" — CONFIRMED

`UPLOAD_BUDGET_BYTES_PER_FRAME: usize = 16 * 1024 * 1024` (a73638c `lib.rs:183`; HEAD
`:186`) is inserted as `RenderAssetBytesPerFrame::new(...)` (`:1299` → HEAD `:1349`)
and logged at startup (`:1282` → HEAD `:1332`, "GPU upload budget: 16 MiB/frame").
The v0.4.18 phone log confirms it live on the device. Qualifier, carried from D3's
own documentation: the cap is wired on the windowed/phone path — the desktop
screenshot path does not insert it (and does not print the line).

**Correction:** the 16 MiB/frame upload cap is wired (D3, v0.4.18) on the phone path.
Any entry listing the upload budget as unwired or unmeasured is stale; the remaining
work is interpreting the phone stall numbers, not wiring the cap.

### 3.6 "XESP recursion exists" — CONFIRMED

`ref_enabled` (`crates/dovah-app/src/cell.rs:853–888`, both snapshots) resolves the
XESP enable-parent chain recursively — it calls itself with `depth + 1`, caps depth
at 8, and XORs the "opposite of parent" flag (bit 0 of the XESP data byte). The
regression test `xesp_enable_parent_chain` sits at `cell.rs:1675`. Disabled refs
(including XESP-disabled ones, e.g. the Riverwood campfire 0x000af8bb) are skipped
at load.

**Correction:** XESP enable-parent chains are resolved recursively (depth cap 8).
Any entry describing enable-parent handling as missing is stale.

### 3.7 "Static collision support exists" — CONFIRMED

The full Havok chain is parsed: `bhkCollisionObject` → `bhkRigidBody`/`bhkRigidBodyT`
→ MOPP / list / compressed-mesh shapes (`crates/dovah-nif/src/lib.rs:964–1084`).
`collision_from_shapes` is called per NIF at spawn (a73638c `scene.rs:2549`), and
`crates/dovah-app/src/collision.rs` provides the cached collision, the floor grid,
and movement blocking (`CachedCollision`, `FloorGrid`, `move_blocked`). Actors are
excluded deliberately — their NIF `bhk` is ragdoll data (`scene.rs:2218`).

The honest scope boundary, from `collision.rs:16`: clutter, weapons, props, and
animated statics are movable and are NOT covered — this is static collision only.
The roadmap line "Per-object collision — porches & stairs first" (IN PROGRESS) is
stale for statics: the per-object static collision it describes is done (and the
v0.4.15 mill walk-up fix — per-cell clip + FloorGrid — is part of it).

**Correction:** static per-object collision is done (Havok shapes parsed, cached,
floor grid live). The remaining collision work is movable/dynamic objects, not
statics.

## 4. Proposed roadmap additions

For Jarvis's integration after review. The roadmap graphic is rendered by
`roadmap/render_roadmap.py` (sections DONE / IN PROGRESS / NEXT — A LIVING RIVERWOOD
/ AFTER THAT); the strings below are written to fit that format. Nothing in this
section edits the scripts — that is Jarvis's step.

**The audit's place — one new IN PROGRESS item:**

> `Second-pass source audit — ten gaps recorded, vertex alpha reviewed`

Placement: IN PROGRESS, after the existing items. It moves to DONE when Jarvis has
integrated this report's corrections into the roadmap text (not when the gaps are
fixed — the gaps themselves are NEXT work, below).

**The gaps as NEXT items (proposed, in the order this audit would sequence them —
census-gated items first, subsystems last):**

> `Hidden shapes respected — the P10 flag, finally checked`
> `Materials from the data — double-sided, UV, clamp, specular`
> `Fire, smoke & mist — the particle system (feature 6)`
> `Billboards that face you — flames & glows that turn`
> `Near cells ready early — predictive preloading`

Note on scope: the five lines above cover all ten gaps (P10; P11/P12/P13 + clamp/UV;
particles; billboard facing + NiLODNode + vertex-color modes ride with the materials
and particles lines as noted in §1). Jarvis may split them further if the graphic
has room — the render script asserts on overflow, so each string above was kept
short.

**Exact correction wording per stale entry:**

1. Tiling — no roadmap-graphic line states it; the correction belongs to the
   backing record. Wherever the tiling fix is listed as outstanding, replace with:
   "Ground tiling fixed in v0.4.18 — 24 repeats per cell (TILE_QUADS 32.0/24.0)."
2. XRDS — no roadmap-graphic line states it. Wherever XRDS semantics are listed as
   unresolved, replace with: "XRDS is a delta from the record radius (12,148-ref
   sweep); xEdit/CK cross-check still owed."
3. Water — the graphic's NEXT line "Water — a real river running through town"
   becomes a DONE line: "Water — surfaces spawn and flow (NAM0)". Add to NEXT:
   "Water that looks right — surface shading, not spawning".
4. Alpha-test functions — no roadmap-graphic line states it. Wherever the
   alpha-test table is listed as outstanding, replace with: "All eight alpha-test
   functions exist; Less/LessEqual/Equal/NotEqual fall back to Opaque (none occur
   in Skyrim SE data)."
5. Upload cap — no roadmap-graphic line states it. Wherever the upload budget is
   listed as unwired, replace with: "16 MiB/frame upload cap wired (D3, v0.4.18)
   on the phone path."
6. XESP — no roadmap-graphic line states it. Wherever enable-parent handling is
   listed as missing, replace with: "XESP enable-parent chains resolved recursively
   (depth cap 8)."
7. Collision — the graphic's IN PROGRESS line "Per-object collision — porches &
   stairs first" moves to DONE as: "Static collision — Havok shapes, per object".
   If a collision line is still wanted in NEXT, it is the movable half: "Moving
   things that collide — clutter, props, actors".

## Appendix A — Line-number map (a73638c → HEAD)

`dovah-nif`, `dovah-esm`, `dovah-dds` are identical at both snapshots; all
`lib.rs` (dovah-nif) citations above apply to both. Changed-file citations:

| Item | a73638c | HEAD 4d36a7a |
|---|---|---|
| M13 force (convert.rs) | :256–278 (anchor :266) | :239–261 (anchor :246) |
| M13 test (convert.rs) | :838 | :814 |
| Sampler Repeat (convert.rs) | :706–708 | :682–684 |
| Sampler Repeat test (convert.rs) | :997–999 | :973–975 |
| skyrim_reflectance (convert.rs) | :415–419 | :395–399 |
| Upload cap const (lib.rs) | :183 | :186 |
| Upload cap log line (lib.rs) | :1282 | :1332 |
| Upload cap insert (lib.rs) | :1299 | :1349 |
| Glow gate, flags_2 bit 6 (scene.rs) | :735 | :735 (unchanged) |
| alpha_mode_for_test (scene.rs) | :886 | :884 |
| Static-UV comment (scene.rs) | :1778–1785 | :1820–1827 |
| double_sided, Mask (scene.rs) | :1878 | :1921 |
| double_sided, Blend/Add (scene.rs) | :1896 | :1939 |
| double_sided, placeholder (scene.rs) | :2116 | :2159 |
| prefetch_nif_materials (scene.rs) | :2236 | :2279 |
| spawn_water (scene.rs) | :4498 (call :4211) | :4595 (call :4298) |
| NotShadowCaster, dome (scene.rs) | :4584 (1 use) | 1 use (line shifted) |

## Appendix B — Sources consulted

**DovahEngine (this tree):** `crates/dovah-nif/src/lib.rs` (dispatch, walk, flags,
textures, alpha); `crates/dovah-app/src/{convert,scene,lib,cell,collision,vtxt,
water,uvanim,texdecode,config}.rs`; `vendor/bevy_pbr/src/{render/{pbr_functions,
pbr_fragment,pbr_prepass_functions,mesh},prepass/{prepass,mod}}.wesl/.rs`;
`roadmap/render_roadmap.py`; `docs/materials-ui-investigation-20261119.md`;
`docs/foliage-water-investigation-20261119.md`;
`docs/implementation-round2-ultron-handoff-draft.md`;
`docs/consolidated-report-20261119.md`;
`docs/implementation-round-report-20261119.md`;
`crates/dovah-app/examples/{hidden_shape_census,shader_flag_sweep,
face_feature_probe}.rs`.

**OpenMW (`~/workspace/research/openmw`, GPL-3.0, reference only):**
`components/nif/{node,property,particle}.{cpp,hpp}`;
`components/nifosg/nifloader.cpp`;
`files/shaders/compatibility/bs/default.frag`;
`files/shaders/compatibility/shadowcasting.vert`;
`files/shaders/lib/material/{colormodes,vertexcolors}.glsl`;
`apps/openmw/mwworld/cellpreloader.{cpp,hpp}`.

**Mudcrab (`~/workspace/research/mudcrab`, GPL-3.0, reference only):**
`crates/converter/src/material.rs`; `crates/engine/src/prepass_vertex_alpha.rs`;
`crates/engine/src/door_crossing.rs`;
`vendor/project-wormhole-nif/src/{nif_block,nif_file}.rs`;
`docs/specs/engine/lod-architecture.md`.
