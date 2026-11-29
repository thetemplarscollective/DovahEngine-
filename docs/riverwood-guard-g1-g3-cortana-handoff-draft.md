# Guard Appearance G1–G3 — Cortana Handoff (DRAFT, 2026-11-29)

Assignment: Completion Plan (§165, System 9), first guard
slices per the §141 spec
(`docs/riverwood-guard-completion-cortana-handoff-draft.md`
§2.5 items G1–G3). Status on the plan ladder:
**G1 IMPLEMENTED, G2 IMPLEMENTED, G3 IMPLEMENTED** — all
desktop-verified by tests (below); nothing phone-tested;
nothing here changes what renders except G2 (the Sons now
resolve their authored outfit models) and G3 (a classification
flag). Tint/morph APPLICATION remains G4–G6, untouched.

Files changed (only these two):
- `crates/dovah-app/src/npc.rs` (+575 lines: types, parser,
  fallback, wrapper, wiring, 7 tests)
- `crates/dovah-app/src/cell.rs` (+21/−6: the G3 caller)

Verification (Cortana's own run, DEBUG=0 test profile, build
lock, after two lock-contention retries — Ultron's D1 render
held the lock, then the field cleared):
`cargo test -p dovah-app --lib` → **576 passed / 0 failed /
1 ignored** (baseline §166: 569/0/1; delta = exactly the 7 new
tests; the C12 real-data tests pass unchanged, which is the
with-file byte-identity evidence).

Ground truth for every asserted value was extracted
independently of the Rust parser
(`work-m12/g1g3_ground_truth.py` + `g1g3_gt2.py` + `g1g3_gt3.py`,
Python field readers over Skyrim.esm) and agrees with the §141
spec table everywhere.

---

## G1 — Donor appearance plumbing (parse-only) — IMPLEMENTED

New public types in npc.rs:

- `TintLayer { index: u16, color: [u8; 4], opacity_percent:
  u32, tias: u16 }` — one (TINI, TINC, TINV, TIAS) group.
  **TINV is parsed as the u32 integer percent it is** — the
  §141 trap (as f32 it decodes to denormals) is pinned by a
  unit test: authored bytes of 100 come back as 100.
- `DonorAppearance { hair_color: Option<u32> (HCLF),
  head_texture_set: Option<u32> (FTST), texture_lighting:
  Option<[f32; 3]> (QNAM), morph_weights: Option<[f32; 18]>
  (NAM9 — the field's 19th value is the constant f32::MAX
  tail and is not carried), morph_presets: Option<[i32; 4]>
  (NAMA), tint_layers: Vec<TintLayer> }`.
- `parse_donor_appearance(&Record)` — fail-closed like the
  rest of the module: short/malformed fields read as absent;
  a tint group missing a member is dropped, never half-parsed
  (unit-tested).
- `NpcModels.donor_appearance: Option<DonorAppearance>` —
  populated in `resolve_npc` from the resolved donor's record
  whenever a donor exists (the NPC itself for self-donors).
  Parse-only: no consumer reads it yet; `parts`/`head_parts`
  computation is untouched.

Tests (all real-data unless noted):
- `g1_parse_appearance_reads_tinv_as_percent` (synthetic):
  TINV-as-percent + incomplete-group drop + absent fields.
- `g1_donor_appearance_blocks_real_data`: for all five guards
  — resolved donor ID (§141 picks: M08/M05/M04/F01/M01), HCLF
  form ID, the CLFM's CNAM rgb, FTST form ID, QNAM (1e-6),
  NAMA exact.
- `g1_donor_morph_weights_real_data`: all 18 NAM9 weights × 5
  donors (1e-6).
- `g1_donor_tint_layers_real_data`: the complete layer lists
  × 5 donors — (index, rgb+0, percent, TIAS) exact, in
  authored order (9/8/23/24/14 layers).

## G2 — Sons outfit fallback — IMPLEMENTED

- New `donor_outfit_id(plugin, donor)` (npc.rs): the donor
  record's own DOFT field.
- `resolve_npc` outfit resolution is now
  `effective_outfit_id(plugin, npc).or_else(|| donor →
  donor_outfit_id)`; the picked outfit then flows through the
  existing OTFT → INAM → `resolve_outfit_lvli` path unchanged.
- **Boundary respected:** the fallback fires ONLY when the
  TPLT-chain walk found no DOFT at all. The Imperial guards
  have a chain DOFT (own 0x000d33c6, Whiterun kit) and their
  entries carry a competing one (0x000267ef, Imperial kit);
  the fallback never fires for them, the chain value wins, and
  the ACBS template-flags precedence question (§141) remains
  OPEN and untouched — Church's item, unchanged by this slice.

Test `g2_sons_outfit_donor_fallback_real_data`:
- All three Sons: `effective_outfit_id` still returns None
  (the primitive walk is unchanged — the fallback is what
  dresses them).
- Sons01/Sons03 (male donors): parts contain the Stormcloak
  CuirassM_1 / GlovesM_1 / BootsM_1 / HelmM_1 (the full-face
  set list guarantees the helm); no shield model anywhere.
- Sons02 (female donor): CuirassF_1 / GlovesF_1 / HelmetF_1;
  NO BootsM_1 — the boots ARMA is male-only (no MOD3), the
  documented male-only behaviour, not a fallback gap.
- Imperial control (01/02/03): chain DOFT asserted
  Some(0x000d33c6); parts contain Whiterun CuirassM_1 /
  BootsM_1 / shield.nif / HelmM_1 and NO Gloves part — the
  pre-G2 resolution, byte-for-byte at the model-list level.
- Data note: OutfitListGuardSons (0x000abf4b) authors its two
  set lists with repetition ([ArmorStormcloakSet ×2,
  ArmorStormcloakSetHelmetFullFace ×4] — leveled-list
  weighting). The engine's Use-All walk therefore emits the
  set's models repeatedly in `parts`. That is the authored
  data under the pre-existing Use-All rule (the same rule the
  Whiterun list resolves under), not a G2 artefact; worn-model
  deduplication, if ever wanted, is a separate design question
  and was NOT introduced here.

## G3 — is_creature caller fix — IMPLEMENTED

- New `npc_is_creature_resolved(plugin, id)` (npc.rs): the
  own-race primitive first; only when it says "creature" does
  it consult `appearance_donor` — personhood is exactly
  `resolve_npc`'s gate (own FaceGen race OR a donor in the
  chain), so classification and rendering cannot disagree.
  `npc_is_creature` itself is unchanged (its tests, incl. the
  Sons primitive assertions, stand).
- Caller: cell.rs now computes
  `is_actor && npc_is_creature_resolved(plugin, base_id)`
  (import swapped; the PlacedObject doc and the parse-loop
  comment updated to state the donor-aware rule). Consumers
  (dialogue talk gate, scene doll light) read the same flag —
  no consumer changes needed.

Tests:
- `g3_creature_classification_fixtures` (synthetic C12 set):
  Sons mirror — primitive true, resolved false; chicken and
  the creature-raced template chain stay true.
- `g3_creature_classification_real_data`: primitive unchanged
  (Sons01/02 true; Sons03 false via its own DefaultRace — the
  control, exactly as §141 measured); resolved rule — all six
  placed guards are persons; Delphine (with-file control) a
  person under both rules; the seven village creatures
  (chicken/cow/horse/wolf/mudcrab/Stump/test giant) stay
  creatures.

## What did NOT change

- C12 assembly path and every with-file NPC's resolution
  (C12 tests green, unchanged).
- `npc_is_creature` primitive; `effective_outfit_id` walk;
  `resolve_outfit_lvli`; Imperial outfit behaviour (above).
- No rendering consumer reads `donor_appearance` yet — G4
  (FTST + hair colour), G5 (tint compositing), G6 (morphs)
  build on it next, in that order, per §141.

*— Cortana, 2026-11-29. For Jarvis verification: re-run
`cargo test -p dovah-app --lib` and read the npc.rs/cell.rs
diffs (only those two files are this slice's).*
