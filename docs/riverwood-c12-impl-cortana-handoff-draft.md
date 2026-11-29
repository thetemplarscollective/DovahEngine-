# C12 Guards Slice — Implementation Handoff (Cortana, subagent 02)

**Status: IMPLEMENTED + COMMITTED on main, host-suite green. NOT phone-verified; no APK built (none ships until Dylan's v0.4.35 trials conclude).**
Wave 3 under Dylan's "fix everything" order; plan of record §§134–136. Design sources: Ultron's Defect 6 census/design (riverwood-visual-defects-ultron-handoff-draft.md) and Church's Foundation C12 (§2.5) — with one deviation, noted below.

## What C12 does

NPCs whose FaceGen file does not exist no longer render headless (or, for two of the five guards, as capsules). The resolver now (1) knows whether the FaceGen file exists, (2) finds the NPC's *appearance donor* in its template chain, and (3) assembles a head from the game's own HDPT head-part data — head base + eyes/brows/hair/beard/scar parts as authored — spawned through the exact same path as FaceGen parts, including the §135 defect-1 bone-world overrides.

## Data findings the design rests on (probe-proven, work-m12/c12_probe*.py)

- The five guards carry **no PNAM and no NAM9 of their own**. Their appearance lives in their TPLT chains, ending in a leveled list: Imperial01/03 → LCharGuardImperial LVLN `0x000e7b2c`; Sons01/02/03 → LCharGuardSons LVLN `0x000e7b2d`. All 18 list entries (EncGuardImperialM01–M09, EncGuardSonsF01–F03 + M01–M06) carry PNAM (4–6 parts) + NAM9, race NordRace.
- An HDPT's `PNAM` field is its **type** (1 = Face). **Type 1 never appears in any NPC's PNAM list** (0 of 12,073 entries): the head base is selected by race/sex coverage, never authored. HDPT `DATA` is a 1-byte flag field (bit0 Playable, bit1 Male, bit2 Female); `RNAM` points at a FLST of valid races; `HNAM` lists extra parts (hairlines etc.).
- The head-base rule — type-1 HDPT with the Playable bit + matching sex bit whose race FLST contains the NPC's race — yields **exactly one** base per playable race/sex (MaleHeadNord `DATA 0x03` → MaleHead.nif; FemaleHeadNord `DATA 0x05` → FemaleHead.nif). Non-playable variants (FemaleHeadNordAstrid, the Afflicted heads, Dremora heads, child heads) are excluded by the rule itself.
- The Sons guards' own RNAM is **FoxRace** (junk data; FaceGen flag clear) — pre-C12 they resolved to nothing (capsules) whenever their enable parent let them spawn. The Imperials' own RNAM is DefaultRace (flag set) — they resolved body + outfit, headless.

## The gate (precise)

An NPC is a **person** iff its own race has the FaceGen flag (RACE DATA bit 0x2 @32) **or** its template chain yields an appearance donor. Head assembly happens iff **all** of: person + FaceGen file **known-absent** + donor chain resolves + a unique head base exists for the donor's race/sex.

- **Appearance donor** = first NPC_ in the TPLT walk (self first, depth cap 8) carrying PNAM fields. An LVLN step picks one entry via `pick_leveled_npc` (deterministic Knuth hash seeded by the placed NPC's form ID; level ≤ 1 filter matching the game's level-1 spawns; nested-LVLN recursion cap 4 — mirrors `resolve_outfit_lvli`). A donor is valid only if its race record exists **and** has the FaceGen flag; a creature-raced PNAM carrier donates nothing and stops the walk.
- **Donor supplies race + sex** for body and head when the NPC's own race is unflagged (the Sons case); otherwise the NPC's own race/sex rule the body and the donor supplies only head parts (the Imperial case).
- **Assembly** = `[head base]` + donor PNAM parts in authored order, each part's MODL plus its recursive HNAM extras (depth cap 2). Missing, non-HDPT, or model-less parts are skipped; a type-1 part inside a PNAM list is skipped (the base comes only from the coverage rule). **No unique base → no assembly at all** — never a partial or guessed head.
- **Creatures gain nothing**: chicken/cow/horse/wolf/mudcrab/Stump/giant have no donor chain (and no FaceGen-flagged race), so they resolve exactly as before (None → creature path). Verified by test against the real ESM, all seven form IDs.
- **Existence set**: `AssetProvider::facegen_form_ids()` — one pass over the provider's already-normalized asset index (keys under `meshes/actors/character/facegendata/facegeom/skyrim.esm/`, hex stem parse) = **2,549 form IDs**. Chosen over a BSA-index scan because the provider index is already built at load; the set costs one pass over existing keys. Wired in `load_first` (lib.rs) with a startup log line. `NpcIndex.facegen_files: Option<HashSet>` — **None ⇒ assume the file exists ⇒ byte-identical pre-C12 behaviour** (the dialogue doll path and every existing fixture are unaffected).

## Per-guard assembly results (real data, deterministic picks)

| Guard | Donor picked | Head parts assembled |
|---|---|---|
| GuardRiverwoodImperial01 `0x000274ab` | EncGuardImperialM08MaleGuard `0x000aa913` (M) | MaleHead.nif, Hair\MaleHumanOldHair03.nif, Beards\HumanBeardShort29.nif, FaceParts\MaleBrows.nif, EyesMale.nif — **5 parts** (12 total) |
| GuardRiverwoodImperial03 `0x000274ad` | EncGuardImperialM05MaleGuard `0x000aa8fc` (M) | MaleHead.nif, Beards\HumanBeardShort01.nif, Hair\MaleHumanOldHair06.nif + Hairline06 (HNAM), FaceParts\MaleBrows.nif, FaceParts\EyesMaleRight.nif, FaceParts\EyesMaleLeft.nif — **7 parts** (14 total) |
| GuardRiverwoodSonsOfSkyrim01 `0x000274ae` | EncGuardSonsM04MaleGuard `0x000aa936` (M) | MaleHead.nif, FaceParts\MaskRightSide.nif (scar), EyesMale.nif, FaceParts\MaleBrows.nif, Beards\HumanBeardShort04.nif, Hair\MaleRedGuardHair01.nif — **6 parts** (9 total) |
| GuardRiverwoodSonsOfSkyrim02 `0x000274af` | EncGuardSonsF01FemaleNord `0x000aa922` (F) | FemaleHead.nif, Hair\Female\Hair06.nif + Hairline06 (HNAM), FaceParts\FemaleBrows.nif, EyesFemale.nif — **5 parts** (8 total) |
| GuardRiverwoodSonsOfSkyrim03 `0x000274b0` | EncGuardSonsM01MaleNordCommander `0x000aa932` (M) | MaleHead.nif, Hair\Male\Hair13.nif + Hairline13 (HNAM), Beards\HumanBeardLong13.nif + BeardLong13_1bit (HNAM), FaceParts\MaleBrows.nif, EyesMale.nif — **7 parts** (10 total) |

Every head: base first, then the donor's authored parts in PNAM order with HNAM extras inline. The picks are stable across runs (hash-seeded by the placed NPC's form ID, asserted by test).

## Tint / morph behaviour (v1 fidelity limit, explicit)

- **NAM9 morphs are NOT applied** — assembled heads have the head base's default morph shape. (The FaceGen file bakes the donor's morphs; assembly cannot reproduce them from NAM9 without a morph engine.)
- **Tint layers are NOT applied**: no TINI/TINC/TINV skin/hair tinting, no HCLF hair colour, no FTST head texture set, and HDPT `TNAM` / `NAM0`/`NAM1` texture swaps are not applied. Parts render with the texture sets authored inside their NIFs.
- What IS exact: the part set, the part geometry, the head frame, and the skeleton binding (defect-1 overrides). Colour/shape fidelity of the face itself is the documented v1 gap, same class as the FaceGen path's own unapplied items.

## Binding (defect-1 reuse)

Assembled parts are head parts: `NpcModels.head_parts` → `PlacedObject.actor_head_parts` → scene.rs binds overrides for exactly those paths. `BoneOverrideCache::facegen_overrides` was **renamed `bone_overrides`** and its internal FaceGen-path gate dropped (the caller now decides which parts are head parts — necessary because MaleHead.nif & friends do not live under the FaceGenData path); the now-dead `is_facegen_head_path` helper was deleted. Test `c12_assembled_head_binds_with_actor_overrides` binds Imperial01's assembled MaleHead.nif through the cache and passes the §135 bounds (< 1.0 u, < 0.5°).

## Files changed

- `crates/dovah-app/src/assets.rs` — `AssetProvider::facegen_form_ids()` + real-archive test.
- `crates/dovah-app/src/npc.rs` — existence set on `NpcIndex` (`set_facegen_files`/`facegen_file_exists`); head-base index built in `NpcIndex::build` (ambiguity → resolves to None); `HeadDonor`, `appearance_donor`, `pick_leveled_npc`, `assemble_head`, `append_head_part`; `resolve_npc` restructure (donor-aware creature gate, effective race/sex, assembly branch); `NpcModels.head_parts`/`head_donor`; `BoneOverrideCache` rename + gate removal; module docs; 6 C12 tests + fixtures.
- `crates/dovah-app/src/cell.rs` — `PlacedObject.actor_head_parts`; `append_objects` populates it and startup-logs each assembly (`facegen: {edid} no file, assembled head (…)`); plumbing test.
- `crates/dovah-app/src/scene.rs` — actor spawn binds bone overrides for `actor_head_parts` (was: FaceGen-path test); fixture field.
- `crates/dovah-app/src/lib.rs` — `load_first` builds the existence set from the provider and installs it on the NPC index (+ log line); 5 fixture literals.
- `crates/dovah-app/src/dialogue.rs`, `crates/dovah-app/src/ruffle.rs` — `PlacedObject` fixture literals only (new field; **no logic changes** — ruffle.rs was on the do-not-touch list for logic; the field insertion follows the §136 fixture precedent and is flagged here explicitly).

Untouched per scope: diskcache.rs, render_diag.rs, diag.rs, texdecode.rs, doors.rs, interact.rs, water.rs, dovah-nif (assembly needed no dovah-nif change — parts load through existing `meshes()` paths), workspace Cargo.toml / crates/dovah-hkx (EDI's concurrent work; the Cargo.toml/Cargo.lock modifications in the tree are EDI's and are NOT in this commit).

## Tests (all new, all passing)

- `assets::tests::facegen_form_ids_from_real_archives` — set = 2,549; contains Delphine + Imperial02; excludes Imperial01 + Sons03.
- `npc::tests::c12_existence_set_gates_the_fallback` — no set → legacy head path; set with file → byte-identical; set without file → assembled (base, parts in order, hairline extra inline).
- `npc::tests::c12_guard_chain_reaches_lvln_donor` — template → LVLN → donor; head == donor's authored set; deterministic across resolves.
- `npc::tests::c12_junk_race_guard_resolves_through_donor` — FoxRace NPC resolves as a person via its donor; body/head follow the donor's race + sex.
- `npc::tests::c12_creatures_gain_no_heads` — no-chain creature → None; creature-raced PNAM carrier donates nothing → None.
- `npc::tests::c12_ambiguous_head_base_assembles_nothing` — two playable bases for one (race, sex) → body resolves, no head.
- `npc::tests::c12_riverwood_guards_real_data` — **acceptance**: all five guards assemble (donor set, base first, head = tail of parts); Delphine + Imperial02 keep the FaceGen path exactly; chicken/cow/horse/wolf/mudcrab/Stump/giant → None.
- `npc::tests::c12_assembled_head_binds_with_actor_overrides` — assembled MaleHead.nif binds within the §135 deviation bounds under the actor overrides.
- `cell::tests::achr_with_assembled_head_carries_head_parts` — ACHR → PlacedObject carries the assembled parts; with-file case carries the FaceGen path.

**Suite: dovah-app lib 558 passed / 0 failed / 1 ignored** (baseline at HEAD 6e15223: 549/0/1; +9 new, zero regressions, zero new warnings — `cargo check --lib --tests` clean).

## Deviations & adjacent gaps (flagged, not silently absorbed)

1. **Church's original C12 superseded**: the foundation design spawned a generic MaleHead/FemaleHead.nif only. Dylan's Wave-3 scope explicitly ordered full HDPT assembly (head, eyes, brows, hair, beard as authored); that is what is implemented. The generic base survives as the assembly's first part, selected by the same race/sex rule.
2. **LVLD Chance None is not honoured in the donor pick**: a placed actor exists in the world, so its appearance must resolve to someone; both guard lists carry LVLD 0 regardless. Documented on `pick_leveled_npc`.
3. **ruffle.rs fixture-only insertions** (3 literals gained the new field; zero logic) — see Files changed.
4. **Sons guards get no outfit** (pre-existing gap, NOT fixed here): their TPLT chain has no DOFT anywhere (LvlGuardSons has none), so after C12 they render body + head, unarmoured. This is a leveled-template outfit-inheritance gap that predates C12; the Imperials' outfits resolve normally.
5. **Sons `is_creature` side effect**: cell.rs still computes `PlacedObject.is_creature` from the NPC's own race (FoxRace → true), so the Sons get no doll light and dialogue treats them as non-talkable even though they now spawn with models. Scene spawning uses `actor_models` and is unaffected. Fixing the flag belongs with the dialogue/doll work, not this slice.
6. **File-less Dremora/child NPCs stay headless**: their head bases are non-playable by the game's own flags, so the coverage rule finds no base. Correct per the data; noted so it isn't mistaken for a miss.

## What remains before this is "done"

- Jarvis review of this commit.
- Phone verification is deferred with everything else until the v0.4.35 trial protocol concludes — when an APK does ship, the five guards are on the standard Riverwood route (Imperials at the gate/inn exterior, Sons at the Stormcloak camp side) and the startup log prints one `facegen: … assembled head` line per guard spawn.
