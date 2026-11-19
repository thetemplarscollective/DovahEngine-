# DovahEngine agent workflow

Standing directive (Dylan, 2026-11-19 03:02 EST): keep this structure
going forward. This doc is the operating agreement for the DovahEngine
build team.

## Structure

- **Jarvis** coordinates, verifies every handoff personally (renders,
  tests, code, hashes), owns version bumps, builds, Drive uploads,
  and integration.
- **Ultron (subagent 01)** — renderer: lighting, falloff, ambient,
  emissive, frame rate, rendering performance.
- **Cortana (subagent 02)** — interactions/loading: spawn pipeline,
  material path, texture cache, loading instrumentation, ANR fixes.
- **Church (03)** and **EDI (04)** reserved for research (read-only:
  no edits, builds, or renders; each writes only its own report doc).
- **At most 4 agents total** (Dylan, 2026-11-17). At most 2 builders
  on the shared tree at once.
- Names attach to the ordinal (01 = Ultron, 02 = Cortana, 03 = Church,
  04 = EDI), not the task.

## File ownership

Clearly separated wherever possible. Each builder owns its files;
nobody edits another's files without going through Jarvis.

- **Ultron owns:** lighting + rendering — `cell.rs` light code (XRDS,
  effective radius), the vendored bevy_pbr falloff patch, ambient /
  emissive, `merge.rs` (static mesh merging), `ruffle.rs` (HUD
  compositing), the rendering-perf + lighting-correction handoff docs.
- **Cortana owns:** loading + spawn — the `scene.rs` spawn pipeline
  and stage instrumentation, the material path (texture cache, DDS
  decode), probe examples for loading diagnosis, the material-path
  handoff doc.
- **Jarvis owns:** `Cargo.toml` version bumps, builds, Drive uploads,
  verification, integration.
- **Shared (overlap protocol applies):** `scene.rs` (Ultron touches
  it render-side, Cortana spawn-side), `lib.rs` (CLI flags — both
  add flags), the test suite (both keep it green).

## Overlap protocol (when work overlaps)

1. **No simultaneous edits to shared files.** One agent edits a
   shared file at a time. Check before editing; if the other agent
   is in the file, wait or coordinate through Jarvis.
2. **Each agent submits a diff.** Every handoff lists every file
   modified + the exact behavior changed (the lighting-correction
   plan's change requirements apply to all work, not just lighting).
   Real git diffs once the tree is under version control (see below).
3. **Jarvis reviews integration conflicts before merging.** No
   handoff is accepted into a build until conflicts are resolved.
   A handoff that conflicts with the other stream waits; it does
   not overwrite.
4. **Regression tests after each integration.** Full suite +
   launch-gate tests green before any build. A red suite blocks
   integration, not just the APK.

## Shared performance baseline

`docs/v0416-performance-baseline.md` — the single starting point both
agents measure against. Every change reports before/after against it.
The baseline is updated only when a new build's phone log verifies
a new starting point; it is never edited to make a change look good.

## How success is measured

**By actual improvements in DovahEngine** — frame rate, load times,
the ANR fixed, lighting against the goal shot — NOT by completed
tasks or code-change counts. A round that changes a thousand lines
and moves no number has failed; a round that changes ten lines and
fixes the exterior load has succeeded.

## Priorities (Dylan, 2026-11-19 03:02 EST)

1. Reliable exterior loading.
2. Stable frame rate.
3. Correct Skyrim lighting and materials.
4. Visual fidelity to the original Skyrim reference.

## Standing rules

- **No APK until the targeted checks pass.**
- Combat stays HALTED until Dylan says otherwise.
- "Dont stop ever again" (Dylan, 2026-11-17): after each delivery,
  start the next milestone without waiting.
- Phone playtest is ground truth; Dylan's on-phone report overrides
  desktop readings.
- Never `sed -i` on a source file (muse.edit only). One render at a
  time (check `ps`). DEBUG=0 test builds. See `~/AGENTS.md` for the
  full environment lessons.

## Pending

- **Git-init the tree** (or a snapshot habit) when it is next green
  and quiet — the tree has NO version control, and the overlap
  protocol's diff requirement needs real diffs. Do NOT init mid-round
  while both builders are editing.
