# Guard Appearance G1–G4 — Cortana Handoff (DRAFT, 2026-11-29)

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

## G4 — FTST texture-set substitution + HCLF hair-colour multiply — IMPLEMENTED (desktop; not phone-tested)

Spec: §141 G4. Plumbing: G1's `DonorAppearance` (§169).
Landed in three commits on `main`: `94bfd1a` (resolve,
npc.rs), `f34aa37` (load path, cell.rs + fixtures),
`0c45454` (render wiring, scene.rs). C12 donor path ONLY —
the with-file FaceGen assembly is untouched (its
`NpcModels` carries none of the new fields; Delphine is the
control in both new real-data tests).

### Ground truth (independent extraction, this session)

Re-extracted from `test-data/Skyrim.esm` with fresh readers
(not the G1 notes): each donor's FTST form ID and all 8 TXST
slots, the HCLF CLFM's CNAM rgb, and the hair-part lists.
The five TXSTs differ from each other ONLY in TX04 (detail)
and TX07 (subsurface): TX00/TX01 are the same
`MaleHead.dds` / `MaleHead_msn.dds` files the head-base
NIFs already name (female set likewise) — measured on the
NIFs with a throwaway probe (`examples/g4_nif_probe.rs`,
untracked). This fact drives the FTST finding below.

### FTST half — wired for the consumed slots; one mechanism missing

- `resolve_head_texture_set` (npc.rs): TXST record → 8
  slots, `textures\` prefix normalised, fail-closed (a
  non-TXST or slot-less record resolves `None`).
- `scene.rs::substituted_textures`: at spawn, the head base
  part's diffuse / normal / glow resolve through the TXST
  positionally — the three slots the material path consumes,
  filled exactly as dovah-nif fills them from a NIF's own
  set. A slot the TXST leaves empty keeps the NIF's own
  path. Applied identically in `prefetch_nif_materials`,
  the `spawn_nif` mesh loop, and the prefetch retry-key
  scan, so pre-flight and spawn can never diverge.
- **Missing mechanism (the other half of FTST):** the five
  sets' actual payload — TX04 detail map and TX07
  subsurface map — has NO consumer. The material path binds
  only diffuse / gradient / normal / glow; dovah-nif
  surfaces slots 0–5 and slots 3–5 (height / environment /
  environment mask) are never passed to the material
  builder, and `StandardMaterial` assembly has no detail or
  subsurface channel at all. Wiring TX04/TX07 visibly
  requires a new material channel (a detail-map multiply in
  the shader inputs at minimum), which does not exist.
  Per the brief, that half STOPPED: slots 3–7 are resolved,
  carried, and asserted in tests, and substitute nothing.
  Because TX00/TX01 equal the NIFs' own files, the wired
  half is also a visual no-op for these five guards today —
  it is correct plumbing whose visible payload waits on the
  detail/subsurface channel.

### HCLF half — fully landed

- `resolve_hair_color` (npc.rs): CLFM CNAM rgb → linear
  (piecewise sRGB EOTF, the cell.rs idiom). Values asserted
  value-for-value for all five guards (e.g. Imperial01
  HairColor09DarkBrown (39, 38, 35) → linear
  [0.020289, 0.019382, 0.016807]).
- Classification (in `assemble_head`): a part takes the
  colour iff its HDPT type is hair (3), facial hair (4), or
  brows (6), or it is an HNAM extra (transitively) of a
  tinted part — hairlines and the beard `_1bit` variant are
  tinted; eyes (2), their extras, and scars (5) are not.
- Render: the tint rides `PlacedObject.actor_hair_color` /
  `actor_hair_parts` → `scene.rs::actor_part_appearance` →
  `try_material` / `real_material_sync` → multiplies
  `base_color` in `assemble_material` (linear space). It
  joins BOTH cache keys, as the brief required:
  `MaterialCacheKey.tint_bits` and the `NifCacheKey`
  appearance identity (FTST form ID + tint bits) — two
  donors sharing one hair NIF build separate materials and
  separate cached sub-meshes.

### The Sons do not spawn in the initial state (measured)

The screenshot brief assumed all five guards on camera.
They are not: the Sons trio's XESP enable parent (REFR
0x0001b753) is initially disabled (record flags 0x0c00,
extracted this session); the Imperials' parent (0x0001b754,
0x0400) is not. The loader's enable-chain filter (the
naked-guard rule) is behaving exactly as the data says —
Riverwood starts Imperial-held, and the Sons appear only
when the civil-war state flips the parent, a state the
engine does not simulate. The load-path test therefore
asserts the Imperials' full G4 data in block (4, −12) and
the Sons' absence; the Sons' appearance is proven at
resolve level (npc.rs test, all five guards).

### Screenshot evidence (desktop, exterior block (4, −12))

A/B pairs at fixed cameras, before = pre-G4 binary, after =
`0c45454`: `screenshots/g4-imp01-{before,after}.png`,
`screenshots/g4-imp03-{before,after}.png`. Pixel diff:
Imperial01 36 changed pixels, Imperial03 33 — ALL darker
after, in two symmetric clusters at the brow line inside
the visor slit (max delta 9). That is the whole visible
signature, and it is the tint: both guards wear the closed
Whiterun helm, which occludes hair, beard, and brows from
every outside angle (the nape is covered by the helm's mail
aventail — verified with a rear shot,
`screenshots/g4-imp01-nape-before.png`). The brow cards'
alpha edges are the only tinted surface the visor lets
through. No other pixel in either frame changed.

### Tests

- npc.rs `g4_guard_head_appearance_real_data`: all five
  guards — FTST id, all 8 slots, linear colour (1e-5),
  exact hair-part lists; Delphine control resolves none.
- cell.rs `g4_guard_appearance_rides_the_load_path`: the
  two Imperials carry it through `load_exterior`; the Sons
  are absent (enable gate, above).
- scene.rs `g4_tint_separates_material_keys`,
  `g4_substituted_textures_replace_consumed_slots_only`,
  `g4_actor_part_appearance_splits_set_and_tint`.
- Full suite: **584 passed / 0 failed / 1 ignored**
  (baseline 578/0/1 + G4's tests).

### Process disclosures

- One `sed -i` on npc.rs (two test call sites, exact-string,
  grep-verified) and a Python insertion script for the 10
  `PlacedObject` test-fixture literals (counts verified
  1/5/3/1 across dialogue/lib/ruffle/scene; compiler-verified
  after). Both contrary to the muse.edit preference; noted
  here rather than hidden.
- A VM replacement mid-session wiped mesa again; I restored
  `mesa-vulkan-drivers libegl1 libxkbcommon-x11-0` via
  `apt-get update && apt-get install` before the renders.
- EDI's uncommitted `dovah-hkx` work was in the shared tree
  during steps 1–2; none of it is in these commits (staged
  per-file throughout).

*— Cortana, 2026-11-29. Status: IMPLEMENTED (desktop).
Nothing in the protected builds (v0.4.35-diag, frozen
v0.4.36). G5 (tint compositing) and G6 (morphs) untouched.*

## What did NOT change

- C12 assembly path and every with-file NPC's resolution
  (C12 tests green, unchanged).
- `npc_is_creature` primitive; `effective_outfit_id` walk;
  `resolve_outfit_lvli`; Imperial outfit behaviour (above).
- (G1–G3 state:) No rendering consumer reads
  `donor_appearance` yet — G4 (FTST + hair colour), G5
  (tint compositing), G6 (morphs) build on it next, in
  that order, per §141. **Superseded by the G4 section
  above: G4 now consumes it; G5 and G6 remain.**

*— Cortana, 2026-11-29. For Jarvis verification: re-run
`cargo test -p dovah-app --lib` and read the npc.rs/cell.rs
diffs (only those two files are this slice's).*
