# Stage 2 — v0.4.35-diag independent review (Cortana, subagent 02)

**Assignment:** Dylan 2026-11-27 — INDEPENDENT REVIEW of the
v0.4.35-diag GPU-culling experiment change. READ-ONLY: no code
changed, nothing built. Cache and eviction policies preserved
and untouched by this review.

**Change under review:** commit `a6e0453` on main
(parent `75e5ba9`, §132). Baseline for preservation checks:
commit `47ddfe3` (the v0.4.34 source).

**Method:** every claim below was re-derived from `git show`,
`git diff`, sha256 of blobs at the named commits, and direct
source reads — not from Ultron's handoff
(`docs/stage2-v0435-impl-ultron-handoff-draft.md`).

---

## 1. EXACT DIFF — CONFIRMED as claimed

`git show a6e0453 --stat`: three files — the two source files
plus Ultron's handoff document (289 lines, disclosed in the
commit and in the review assignment; not a source change).

Source diff is **+122 / −0, purely additive, zero deletions**:

- `crates/dovah-app/src/item_model.rs` **+11**: an 10-line
  explanatory comment (`:209–218`) and one line,
  `bevy::render::view::NoIndirectDrawing,` at `:219`, inside
  the camera spawn bundle of `spawn_item_model_rig`
  (fn at `:184`). Nothing else in the file.
- `crates/dovah-app/src/scene.rs` **+111**: an 12-line
  explanatory comment at `:5786–5797`; one component line in
  each `spawn_camera` bundle — `:5802` in the `Some(target)`
  (screenshot/image-target) arm and `:5821` in the `None`
  (windowed — the phone's) arm; and the test
  `v0435_diag_cameras_carry_no_indirect_drawing` at
  `:7011–7110` (doc comment + body), appended inside the
  existing `mod tests`. The test exercises the real spawn
  paths (both `spawn_camera` arms and
  `spawn_item_model_rig`) in a bare App and asserts the
  component's presence on each spawned camera entity.

Every added line is the component insertion, its comment, or
the test. **No other change exists in the commit.** No line
was modified or removed anywhere (`−0` across the commit's
source files).

## 2. PRESERVED SYSTEMS — byte-identical to the v0.4.34 baseline

`git diff 47ddfe3..a6e0453 --name-only -- crates/` returns
exactly two files: `item_model.rs` and `scene.rs`. Every
other source file in the crate is therefore byte-identical
between the v0.4.34 baseline (`47ddfe3`) and the reviewed
commit, including `diskcache.rs`, `render_diag.rs`,
`diag.rs`, `texdecode.rs`, `lib.rs`, and all config-default
handling (`dovahengine.cfg` parsing lives outside the two
changed files and is untouched).

Targeted hash, as required:

- `diskcache.rs` at `a6e0453`: sha256
  `c9b06d761e209d04f0e7878947cd8f41eed4c2d0d864b92eee80619154fa6c30`
  — **identical to the required C1 hash and to the blob at
  `47ddfe3`** (both computed independently in this review).
  The validated C1 correction (floor
  max(2 GiB, min(total/10, 4 GiB)), pending-write accounting)
  is preserved byte-for-byte.
- Recorded for the record: `render_diag.rs` sha256
  `1835489e317d17ab738b7097cb8da59dfb9f0fab9e14b3dc1964f9dda1796af4`,
  `diag.rs` sha256
  `3e06f51d222c4da994d24f8f9ea5be84b72dcdb486c7972669100f739516c1e4`,
  `texdecode.rs` sha256
  `aec10c8f2c07132dde544da6fdb313ab7f2ed9e247e4fe33773990a93ae1cdff`
  at `a6e0453` — each equal to its `47ddfe3` blob by the
  empty name-only diff above. **P1 (span history + flush
  trailers) and the eviction paths are preserved exactly.**

## 3. ASSET BEHAVIOR — cannot be altered by this diff

The diff touches only two camera spawn bundles and one test.
It adds no system, removes no system, and changes no
registration: `scene::spawn_camera` remains registered in
the `OnEnter(AppState::InGame)` tuple at `lib.rs:2520`
(verified by direct read at `a6e0453`), and `lib.rs` has a
zero-line diff against the baseline. Spawn order, system
order, asset loading, decoding, disk-cache, and eviction
code paths are all in files this commit does not touch.
There is no mechanism in the diff by which asset behavior
could change.

## 4. MEMORY SAFEGUARDS — intact; no new allocation path

- The C1 floor logic, the 8 GiB persistent-cache budget,
  atomic writes, and hash verification all live in
  `diskcache.rs`, byte-identical per §2. Nothing in the diff
  weakens any of them.
- The added component is a **zero-size marker**:
  `pub struct NoIndirectDrawing;` — a unit struct
  (`bevy_render-0.20.1/src/view/mod.rs:903`, pinned source,
  read directly). It carries no data, allocates nothing, and
  introduces no new allocation-heavy path; its only effect
  is the mode selection Bevy performs from its presence at
  camera spawn (Ultron's verification chain, §132 Finding 1).
- The test allocates only inside `#[cfg(test)]` bare-App
  fixtures and ships in no build.

## 5. SCOPE NOTES — both CONFIRMED from source

**(a) Doll camera (player_model.rs) — uncapped dead code,
correctly out of scope.** `spawn_doll_rig_with_target`
(`player_model.rs:137`, `#[allow(dead_code)]`, camera spawn
bundle at ~`:146`) does NOT carry the component — and
nothing can reach it: its doc comment records "Unused since
the vanilla inventory dropped the doll"; the only caller of
the rig is `spawn_doll` at `player_model.rs:128`, inside the
same module; a tree-wide grep finds **no caller of
`spawn_doll` outside `player_model.rs`** and no `DollTarget`
wiring in `lib.rs`, `scene.rs`, or `inventory.rs`. No live
view runs uncapped through this site. (Standing note,
unchanged from Ultron's: if the doll is ever re-enabled for
the character screens, this camera must be revisited then.)

**(b) Item rig — exactly ONE spawn site.** `spawn_item_model_rig`
is defined once (`item_model.rs:184`) and has exactly one
production caller: `item_model.rs:356`, inside
`spawn_item_model_on_open`. The only other call site in the
tree is the new test (`scene.rs:7092`). Since the rig is
despawned on inventory close and respawned through this
single function on every open, **every inventory-open
respawn carries the component** — the cap cannot silently
lapse on a later open within a session.

## 6. VERDICT

**FIT.**

The diff at `a6e0453` is exactly the authorized experiment
and nothing else: `NoIndirectDrawing` added at the initial
spawn bundles of the main camera (both arms) and the
inventory-preview camera, one regression test, explanatory
comments — +122/−0, purely additive. C1 is preserved
byte-for-byte (hash-verified), P1 and the eviction paths are
byte-identical to the v0.4.34 baseline, no registration or
asset behavior changed, no memory safeguard weakened, and
both scope notes check out from source. No discrepancies
found.
