# v0.4.36 Acceptance Build — Source Manifest (PRESERVED)

Frozen by Dylan's decisions (§138.3 scope; §146 decision 7;
§155: "verify the exact commit/file manifest before building
so newer animation and lighting work cannot enter
accidentally"). Prepared by Jarvis 2026-11-29 (§156). This
manifest defines the acceptance build's source EXACTLY. The
build itself remains GATED on the v0.4.35-diag phone trials
being run and evaluated.

## Construction

- **Base tree: commit `dc97622`** (§136 C12 guards slice) —
  the last commit of the Waves 1–3 span. The acceptance tree
  IS this commit's tree, plus the version bump below. Nothing
  is cherry-picked; nothing else is added.
- **Version bump (the only permitted diff):** crates/dovah-app/
  Cargo.toml version 0.4.35 → **0.4.36** and the single matching
  Cargo.lock line; Android versionCode **16778276**. Hand-edit
  both; never `cargo generate-lockfile`.
- **Build:** the standard procedure (build worktree, detached
  checkout of the manifest tree, `cargo apk build --package
  dovah-app --lib --target aarch64-linux-android`, patched
  cargo-apk, post-build lockfile byte-identical check, aapt
  badging verification incl. isGame/appCategory).

## Why this base is exactly the frozen scope

The commit span from the experiment's parent to dc97622
contains ONLY: the experiment itself, four record-only commits
(docs), and the seven Waves 1–3 code commits. Every excluded
system (falloff correction, HKX/animation, exterior lighting,
K instruments, probes) was committed AFTER dc97622 and is
therefore excluded by construction, not by vigilance.

Ancestry (in order):
- `a6e0453` — NoIndirectDrawing cap (the experiment)
- `32ffd91` — v0.4.35 version bump (experiment build)
- `b254b08` — §133 record (docs only)
- `ce05377` — §134 research record (docs only)
- **`2993764` — WAVE: Trader door floor-aware resolver**
  (doors.rs, interact.rs, ruffle.rs + handoff doc)
- **`e98cb75` — WAVE: defect 1+2 FaceGen bone-world overrides**
  (npc.rs, scene.rs, dovah-nif/lib.rs + handoff doc)
- `588cfd4` — §135 record (docs only)
- **`988727a` — WAVE: defect 5 sconce emissive animation**
  (emissive_anim.rs new, convert.rs, lib.rs, player.rs,
  scene.rs, screenshot.rs, dovah-nif/lib.rs + handoff doc)
- **`eca6fb7` — WAVE: water Step 0** (water.rs + handoff doc)
- **`54bc9c0` — WAVE: defect 4 XEMI window emittance**
  (cell.rs, dialogue.rs, lib.rs, ruffle.rs, scene.rs,
  dovah-esm/lib.rs, dovah-esm/weather.rs new)
- **`707b86a` — WAVE: water Step 1** (scene.rs)
- `6e15223` — §136 record (docs only)
- **`dc97622` — WAVE: C12 guard head assembly**
  (assets.rs, cell.rs, dialogue.rs, lib.rs, npc.rs, ruffle.rs,
  scene.rs + handoff doc)

## Verified state of the base tree (Jarvis, 2026-11-29, via git grep / ls-tree at dc97622)

- NoIndirectDrawing cap PRESENT (scene.rs 8 hits,
  item_model.rs 1) — the experiment's rendering configuration.
- `crates/dovah-app/src/anim.rs` ABSENT (no animation
  integration).
- `crates/dovah-hkx/` ABSENT (no HKX crate).
- `DOVAH_K` ABSENT (no K instrument/override).
- The (1−x²) shader body ABSENT — the vendored shader and the
  CPU mirror are in their v0.4.35-diag state: CPU mirror is the
  linear formula `fade * (1.0 − d/r).max(0.0)`,
  SKYRIM_LIGHT_LUX_SCALE = 30,000. (The shader/CPU mismatch of
  that era ships unchanged, exactly as it did in v0.4.35-diag;
  the falloff correction is excluded by Dylan's decision.)
- Exterior parsers ABSENT (dovah-esm has weather.rs only, as
  added by the XEMI wave commit — that file IS in scope).

## Excluded by construction (post-dc97622 code; must never enter)

- Falloff: `1a4dc22`, `a11e514`, `7ff9ddc` (and any later
  lighting change).
- HKX/animation: `efb845c`, `2116541`, `8dc2b2a`, `37d1daa`,
  `04590a5` (and any later animation work, incl. GPU-skinning).
- Exterior foundation: `bab8cbb` (and the app-side resolver,
  renderer slices, weather-preservation work).
- Probes/diagnostics: `c93bd87`, the FAR-anchor diagnostic,
  any example-only change.
- Guard G1–G6, menus, fire, movement — none exist as code at
  the base; any future implementation post-dates it.

## Pre-build verification procedure (run at build time, in order)

1. Checkout dc97622 in the build worktree; apply ONLY the
   version bump; `git diff --stat` must show exactly
   Cargo.toml + Cargo.lock.
2. Re-run the marker checks: anim.rs absent; dovah-hkx absent;
   `DOVAH_K` no hits; `saturate(1.0 - x * x)` no hits;
   NoIndirectDrawing present in scene.rs + item_model.rs.
3. Full per-crate suite on the build tree; record the counts
   in the build's § entry (the dc97622-era dovah-app --lib
   count is measured then, not assumed from §136's 549/0/1,
   which predates C12).
4. Build; verify aapt badging (0.4.36 / 16778276 / isGame /
   appCategory), APK sha256, Cargo.lock byte-identical
   pre/post build.
5. If ANY check fails: STOP. Do not repair forward into the
   build; report and re-derive the tree.

## Gate and the one open dependency

Build only after the v0.4.35 trials conclude and are
evaluated. The manifest's base assumes the experiment's
rendering configuration (the cap). Cap permanence is a
separate reviewed decision: if the evaluation argues against
the cap, the acceptance configuration is revisited BEFORE
building and this manifest is amended — never silently.
