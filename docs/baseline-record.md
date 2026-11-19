# Dovahengine Baseline Record

**Status: FINAL — established 2026-11-19 ~16:05 EST alongside the initial Git commit (2eab731).** All four investigation reports have landed and been independently checked by Jarvis (code spot-checks, render viewing, suite + probe re-runs).

**Purpose (Dylan, 2026-11-19 ~15:12 EST):** a complete baseline record
alongside the initial Git commit. Once the baseline is established, every
change must be traceable, independently testable, and reversible — separate
commits, regression tests, before/after screenshots wherever practical.

**What the baseline is:** the tree state at git-init (post-investigation —
Ultron's and Cortana's investigation-round changes are in the tree by then)
plus the last shipped artifact (v0.4.17) and its phone data as the
shipped-state reference. The tree has already moved past the v0.4.17 source
(Ultron edited `src/lib.rs` during the investigation round), so the record
keeps the two apart: §1 is the code baseline, §2–§5 are the shipped baseline.

---

## 1. Code baseline

| Item | Value |
|---|---|
| Initial commit hash | `2eab731c36641bfe54e697663a75aef22cdebde3` (short `2eab731`, branch `main`, LOCAL ONLY — no remote configured; GitHub sync is separate) |
| Tree state at commit | Post-investigation (Ultron + Cortana handoff diffs listed in §6); 495 files, 201,946 insertions |
| Cargo.toml version | 0.4.17 (`crates/dovah-app/Cargo.toml`, line 3 — the only version source) |
| versionCode | 16778257 (cargo-apk derives it from the Cargo.toml version) |
| Package | `com.dovahengine.inntest`, arm64-v8a only, min SDK 26 / target 34 |
| Engine | Rust + Bevy 0.20, Ruffle 0.7.1 vendored (`vendor/ruffle/`, patches 0001–0007) |
| Test baseline | dovah-app 325 passed / 0 failed / 1 ignored + dovah-nif 34/0 + dovah-esm 36+1+7+1+11+0, zero warnings — RE-VERIFIED by Jarvis's own re-run 2026-11-19 ~16:00 EST (DEBUG=0, -j 1, box quiet); Cortana's find_cost_probe re-run independently reproduced (0.318 µs/call indexed lookup, indexed == linear for all 869,687 records) |

**Build configuration (APK):** from `crates/dovah-app/`, `cargo apk build
--lib`; `ANDROID_HOME=$HOME/Android`,
`ANDROID_NDK_ROOT=$HOME/Android/ndk/android-ndk-r27c`, Java from
`$HOME/workspace/jdk17/bin` on PATH,
`_JAVA_OPTIONS=-Djava.io.tmpdir=$HOME/workspace/tmp`; apksigner/aapt in
`$HOME/Android/build-tools/34.0.0/`. The APK lands in the workspace-root
target dir: `~/workspace/dovahengine/target/debug/apk/dovahengine-inn-test.apk`.
v0.4.17 build took 23 min. Debug builds only.

## 2. Shipped artifact — v0.4.17

| Item | Value |
|---|---|
| Drive | https://drive.google.com/file/d/1i6Bw_PlwWnSH9feUQkN8_WjDe2hx_thA/view?usp=drivesdk |
| File | `dovahengine-v0.4.17.apk`, 519,424,673 B |
| SHA-256 | `3219f25c64034eaaa83e2e0be261e51406483ff9bd435d29af2b2582d13120b1` |
| Signature | apksigner verified v2+v3 |
| Delivered | 2026-11-19 ~11:49 EST |

**v0.4.17 contents:** Law B falloff (one-function WGSL swap in
`vendor/bevy_pbr/src/render/pbr_lighting.wesl` `getDistanceAttenuation`,
desktop balcony render byte-identical to Ultron's Law B A/B render) +
MSAA 0 phone default (desktop screenshots stay MSAA 4) + Cortana's
material-path ANR fix (worker DDS decode + persistent texture cache +
object deferral + closure-drain hang fix) + LGTM ambient (dark neutral
rgb(45,48,48)) + static mesh merging + perf phase timing.

## 3. Startup logs (phone, v0.4.17)

| Log | Lines | Notes |
|---|---|---|
| `~/workspace/user/files/dovahengine-startup-prev_0_n5io.log` | 962 | The full run — inn → exterior, all measurements below come from this log |
| `~/workspace/user/files/dovahengine-startup_1_xm7y.log` | 20 | Start of a second run only; nothing conclusive |

## 4. Baseline performance measurements (v0.4.17 phone log)

**Scene build (exterior completes — ANR fixed):** 1107/1107 objects, 1051
real-mesh, 2218 sub-meshes, 9 actors, 9 terrain cells, 7 doors, 201
textures loaded, **2 missing**, 188 materials, **0 shadow views** (sun
shadows FALSE). Door 0x00013419 → Riverwood (5,−11) transition + autosave
worked. No errors/panics/warnings.

| Measure | Inn | Exterior |
|---|---|---|
| Objects wall | 24,294 ms (v0.4.16: 132,300 ms) | 25,268 ms |
| Material stage | 23 ms (v0.4.16: 77,437 ms) | 37 ms |
| Max stall | 150 ms | 390 ms |
| Deferred / worker decodes / sync fallbacks | 422 / 255 / 0 | 946 / 200 / 0 |
| Total build | ~29.7 s | ~42 s |
| Pending decay | — | 679 → 158 → 38 → 0 (hang fix holds) |
| Real-mesh / sub-meshes | 419 / 815 | 1051 / 2218 |
| Textures loaded / missing | 255 / 0 | 201 / 2 |
| Shadow views | 12 | 0 |

**Frame rate:** inn ~13.6 fps (windows 12.3/14.0/13.3/14.7 — MSAA 0 did NOT
move the inn; render avg ~68–74 ms vs update avg ~35–38 ms, render-bound).
Outdoors ~15–17 fps typical (windows 15.1/10.6/17.2/15.8/16.0/8.2; the 10.6
coincides with inventory open/close); phase split outdoors update ~50–73 ms
+ render ~54–78 ms, roughly even. Ruffle NOT the bottleneck (render avg
7–17 ms). Target: stable 30 fps, 60 long-term.

**Lighting state:** LGTM live (interior ambient 300 rgb(0.18,0.19,0.19),
directional fade 0.00 OFF — vanilla has no directional light in the inn);
XRDS radii correct on all 8 inn lights (fire 7.4 m shadows true); exterior
ambient 2400 rgb(0.75,0.86,0.96) ev100 12.0; sun 12000 lux #fff5e0 shadows
false.

**Memory:** ESM parse done 1382 MB; inn build done ~1594 MB (v0.4.16: 553 MB
— the persistent-cache cost, fine on the 12 GB phone); exterior build done
~439 MB (transition freed ~1 GB of inn scene data).

**The 45.5 s "update max"** (phase window 4): Jarvis's analysis is
MEASUREMENT ARTIFACT (stale PhaseUpdateStart across the transition; no
perf windows emit during Spawning; heartbeats every ~5 s prove the main
thread stayed alive). Dylan ordered Ultron to VERIFY from raw timestamps
before dismissing it — verification pending in Ultron's report.

## 5. Baseline screenshots (phone, v0.4.17)

Originals in `~/workspace/user/files/`; copies with descriptive names in
`~/workspace/dovahengine/gameplay/`.

| File | Shows |
|---|---|
| `v0417-phone-inn-hearth-20261119.jpg` | Inn hearth: warm pools on the floor, dark corners (LGTM + Law B working); hearth DEAD (logs + pot, no flames/glow); Delphine's face dark |
| `v0417-phone-inn-rafters-20261119.jpg` | Inn interior: windows blown pure-white rectangles (emissive 3.0 flat) |
| `v0417-phone-inn-table-20261119.jpg` | Inn table: one tankard overexposed yellow-white; "Take" prompts + crosshair labels work |
| `v0417-phone-map-20261119.jpg` | Map: hundreds of white diamond markers + grey loading text bleeding through behind the panel |
| `v0417-phone-pine-20261119.jpg` | Pine: trunk fine, foliage stretched into long thin spikes; flat pale-blue sky |
| `v0417-phone-riverwood-ground-20261119.jpg` | Riverwood ground: dark blotchy/muddy terrain, oddly glossy dark foreground; buildings fine; exterior light flat and shadowless |

## 6. Tree changes since v0.4.17

**Cortana (investigation round, landed 2026-11-19 ~15:52 EST — from her
handoff diff; Jarvis-verified in code, probe + suite re-run pending the
quiet git-init window):** RC10 indexed `Plugin::find` — `crates/dovah-esm/
src/lib.rs` (private `HashMap<u32, [u32; 8]>` path index + `index_complete`,
eager build via new `Plugin::from_parts`, 3 new unit tests), `dialogue.rs`
(1 test literal), `crates/dovah-app/src/cell.rs` (2 test literals, both
inside the `#[cfg(test)]` block — no production/light code), new probe
`crates/dovah-esm/examples/find_cost_probe.rs`, drive-by removal of a
pre-existing unused `GroupType` import in `xrds_dist_probe.rs`.
`ruffle.rs`, `scene.rs`, `lib.rs` untouched by her.

**Ultron (investigation round, landed 2026-11-19 ~15:58 EST — from his
handoff §10; Jarvis-verified in code + renders viewed + suite re-run):**
`crates/dovah-app/src/perf.rs` (phase fix: `reset_phase_mailbox` clears
`PhaseUpdateStart` to `None` on InGame entry + regression test
`reset_on_ingame_entry_clears_a_stale_update_start`); `src/lib.rs`
(`--sun-shadows` flag: Args field, parse, `SunShadows` resource insert,
default off); `src/scene.rs` (`SunShadows` resource +
`SpawnProgress.sun_shadows` routing + `spawn_sky_and_sun` param +
`NotShadowCaster` on the sky dome — one line, inert while sun shadows
are off); `src/character.rs` (TEST-HELPER repair only:
`baker_test_plugin` updated for `Plugin::from_parts`, inside the
`#[cfg(test)]` block); new handoff doc
`docs/rendering-perf-round4-handoff-draft.md` (1,976 lines). No
lighting-model changes (Law B + LGTM as-is). No APK. +1 dovah-app test
(suite 325/0/1).

## 7. Investigation reports feeding the implementation plan

| Report | Status |
|---|---|
| EDI — `docs/materials-ui-investigation-20261119.md` (2,186 lines) | APPROVED 2026-11-19 ~15:09 EST — **the implementation contract** for material/emissive/logging/map fixes |
| Church — `docs/foliage-water-investigation-20261119.md` (396 lines) | APPROVED 2026-11-19 ~15:09 EST — tiling, foliage, water, parser gaps |
| Ultron — `docs/rendering-perf-round4-handoff-draft.md` (1,976 lines) | LANDED 2026-11-19 ~15:58 EST — P1 exterior lighting/shadows (shadow mystery solved, Q2 LIGH filter root cause, sun shadows + dome fix), P5 render side (no no-change win), 45.5 s artifact verified, OpenMW + Mudcrab rendering research |
| Cortana — `docs/framerate-update-handoff-draft.md` (559 lines) + `docs/research-openmw-mudcrab-perf.md` (1,130 lines) | LANDED 2026-11-19 ~15:52 EST — P5 update side (RC10 indexed `Plugin::find`, honest-negative A/B), OpenMW + Mudcrab loading/perf research |

**Approved implementation scope (Dylan, 2026-11-19 ~15:09 EST):** EDI's
confirmed material/emissive/Android-logging/map fixes; Church's terrain
tiling correction + NiBillboardNode/BSValueNode parser implementations +
BSOrderedNode docs + parser regression tests. Flames: 1.5 vs 10.0 scale
comparison renders before selecting the final value. Roughness: Mudcrab
comparison A/B-gated. Foliage: controlled anisotropy A/B 1×/4×/8×/16×
before selecting the permanent setting (Adreno 830 GPU cost measured on
the phone). NOT in this round: KTX2 migration, reflection, LOD features.
M13 vertex-alpha is verified — do not repeat. Water reflection and
foreground-material investigations stay separate.

**Priority (Dylan):** a stable, visually correct Skyrim renderer on the
Adreno 830 — not simply adding graphical features.
