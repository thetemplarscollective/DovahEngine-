# Guard Appearance G1–G5 — Cortana Handoff (DRAFT, 2026-11-29)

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

## G5 — skin-tint compositing (facetint bake + QNAM body tint) — IMPLEMENTED (desktop; not phone-tested)

Spec: §141 G5 + Dylan's §179 requirements (validate tint
ordering, race skin colours, opacity, colour-space
behaviour against the original's own outputs before
trusting the bake on the file-less guards). Commits:
`2af7d48` (steps 1–2: resolution + compositor), `0934584`
(step 3: spawn wiring). The §179 stop rule was NOT
triggered: the compositor reproduces the original's
shipped bakes inside the reference files' own DXT5 noise
band (below).

### The generation model — measured first, then built

Nothing was implemented until the model was fitted
against Bethesda's shipped facetints (Orgnar 0x00013479
and Embry 0x0003550b — with-file NPCs whose NPC_ tint
stacks are known; probes in work-m12/g5_fit_probe*.py,
decoder cross-verified against PIL):

- **Grammar (probed from the real ESM):** a RACE record's
  tint block opens each layer with `TINI` (u16 index);
  the layer's MASK texture is the `TINT` zstring (not
  "TINM" as §141 guessed — measured), authored relative
  to `textures\`; `TINP` is a small category code,
  `TIND` a default colour (both stepped over); presets
  are `TINC` (CLFM) / `TINV` (f32) / `TIRS` (u16)
  triples. NordRace: **67 layers, 1,065 presets**;
  BretonRace: 71 / 1,161. Layer indices are
  non-sequential and the authored order is the bake
  order (the NPC's own list order matches the race's
  authored order restricted to its layers, verified on
  8 NPCs).
- **TIAS is provenance only.** Across the five donors +
  three with-file controls, **118/118 layers' TINC rgb
  equals the TIAS preset's CLFM CNAM rgb**, but only
  56/118 match `round(preset TINV × 100)` — the NPC's
  percent is authored independently (preset colours are
  routinely turned down, often to 0). The bake consumes
  the NPC record's own colour + percent, never the
  preset's defaults.
- **The bake:** start from white; per layer in authored
  order, alpha-over **in sRGB byte space** —
  `out = out·(1 − m·o) + colour·(m·o)`, `m` = the mask's
  R channel (masks are 512×512 uncompressed, effectively
  greyscale, channel correlation ≥ 0.996; the SkinTone
  mask is uniformly 255), `o` = TINV percent / 100.
  Fit vs the shipped files: Orgnar MAE (0.75, 1.85,
  3.30)/channel, p95 3.48, p99 3.81; Embry MAE (1.92,
  1.32, 2.23), p95 4.90. The residual is the shipped
  files' own DXT5 565-endpoint quantization (Orgnar's
  flat field decodes to exactly the 565 snapping of his
  authored skin colour; 75 sampled skin-only NPCs show
  ±4 random-sign flat-field deltas). Linear-space
  compositing is measurably WRONG (p99 34.0 vs 3.81);
  a mask-blur variant is worse; **QNAM is not in the
  head bake** (multiplying it in: MAE 43–53); the head
  diffuse is not in the bake either (facetint/diffuse
  ratio ≈ 2.4×, non-constant).
- **How the original shades it:** the FaceGen head's
  shader type is 4 (FaceTint) with the facetint in
  texture slot 6 (measured on Orgnar's FaceGen NIF; the
  MaleHead base NIF is also type 4 with slot 6 EMPTY —
  the runtime fill is exactly the C12 gap). The head's
  final diffuse is `diffuse × facetint` in linear
  light. The body (SkinTint) is `body diffuse × QNAM`.
  QNAM and the facetint's flat field are the same skin
  colour delivered two ways (QNAM == the skin layer's
  TINC rgb / 255, byte-exact on all 8 sampled NPCs).
  **This supersedes §141's "QNAM-modulated" wording for
  the head**: QNAM's measured role is the body tint;
  applying it to the head would double-tint. The bake
  therefore produces the head base's final diffuse
  directly (per mip level, linear multiply, alpha from
  the diffuse). Normal / specular / subsurface /
  detail channels are untouched inputs. (Parity note:
  the original FaceTint shader also multiplies the
  slot-3 detail map; our material path has no detail
  channel for ANY head, with-file NPCs included — the
  §178 pre-recorded gap, not a G5 regression.)

### Implementation

- **npc.rs** — `RaceTintBlock` / `parse_race_tint_block`
  (authored order preserved), `resolve_tint_layers`
  (donor's stack vs the DONOR's race block, fail-closed:
  any unresolved index or an empty stack → `None`),
  `resolve_skin_color` (donor QNAM through the sRGB
  EOTF; all-zero QNAM → `None`). `NpcModels` gains
  `tint_layers` / `skin_color` / `skin_parts` (the body
  subset by name), all populated only in the C12 branch.
- **facetint.rs (new)** — the compositor (the model
  above), the per-level linear combine, and
  `ensure_tinted_diffuse`: the composite facetint is
  disk-cached through the shared cache's **Bake**
  entries — key = hash of the full tint input set
  (model version + donor identity + every layer's mask
  path, colour, percent), validated against the
  combined source hash of the mask files; the combined
  diffuse is session-registered under a synthetic path
  (`textures\baked-facetint\<donor>-<key>-<diffuse>.dds`)
  minted by the pure `tinted_diffuse_path`, and
  `texdecode::decode_one` resolves registered paths
  before any disk work. Any missing/undecodable input
  → `None` → the un-tinted diffuse (today's behaviour).
- **cell.rs** — `PlacedObject` gains `actor_tint_layers`
  / `actor_tint_donor` (the head donor, set exactly when
  the stack resolved) / `actor_skin_color` /
  `actor_skin_parts`, carried from `resolve_npc` like
  G4's fields.
- **scene.rs** — `PartAppearance` gains `tint_bake`
  (head base only). `actor_part_appearance`: FTST set +
  bake → head base; hair tint → hair parts; skin tint →
  body parts (the sets are disjoint; one `tint` field
  carries both colours). `bake_diffuse_map` runs the
  bake once per part in prefetch AND in `spawn_nif`, and
  both material loops plus the prefetch retry scan read
  the baked diffuse — the same three-way agreement rule
  as G4's FTST substitution. `NifCacheKey` gains the
  bake donor as a fifth element: all five guards share
  the head NIF and its FTST set, so the donor is the
  only element separating their cached sub-meshes.
  Fixture literals in dialogue/lib/ruffle/scene updated
  field by field (no scripted edits this slice).

### Screenshot evidence (desktop, exterior block (4, −12))

A/B at a fixed close-up camera on Imperial01, before =
`2af7d48` binary, after = `0934584` binary:
`screenshots/g5-imp01-{before,after}.png` (+ face crops
`g5-imp01-face-{before,after}.png`). **20,154 changed
pixels, all on the guard** (bbox x 425–857, y 277–719;
background pixel-identical), mean delta (−7.6, −6.7,
−4.9) — darkening, red attenuated most: the skin
multiply's signature. The torso ARMOR's mean colour is
identical before/after (38.9, 38.0, 37.0) — the tint
touches skin parts only. The visible skin is mostly the
arms (the closed helm covers the face): arm means move
(31.4, 36.2, 40.6) → (28.8, 33.9, 39.0).

Three honest qualifications:

1. **The arms render BLUE in both frames.** The cast is
   present identically in the pre-G5 binary — a
   pre-existing body-rendering defect outside G5's
   scope, not a tint error (a multiply by (0.47, 0.33,
   0.28) cannot create blue; it correctly darkens what
   it is given). Flagged for the register: the naked
   body parts' base rendering needs its own diagnosis
   before the guards' skin can be judged end-to-end.
2. **54 eye-glint pixels brightened ~2.1×** (two
   symmetric clusters at the eyeballs, (27, 30, 39) →
   (58, 63, 68)). The eye part's own appearance inputs
   are unchanged by G5 (default in both builds), so the
   mechanism is NOT isolated: candidates are an
   interaction inside the C12 material/cache path or a
   specular variance in the eye shader. A bisect render
   at the intermediate commit (`1f9110d`) was attempted
   three times and the render process was host-OOM-
   killed each time (below); the question stays open
   rather than guessed at.
3. **The with-file control pair is half-delivered.**
   Orgnar's before frame exists
   (`screenshots/g5-orgnar-before.png`, inn close-up,
   framing confirmed); the after frame could not be
   completed — three render processes died mid-load
   under host memory contention (host free memory
   measured at ~0.5 GB during the window; the parent
   agent's verification suites were running
   concurrently). C12-only scoping is meanwhile proven
   at resolve level (Delphine control resolves no tint
   data; the guard frame's background is
   pixel-identical) and by the §179 reference test
   below, which is the load-bearing validation.

### Tests

- npc.rs `g5_race_tint_block_real_data`: Nord 67/1,065,
  Breton 71/1,161, authored-order head [1,2,3,5,6],
  mask-path spot checks (SkinTone, war paint, dirt,
  female tattoo layers).
- npc.rs `g5_tias_provenance_real_data`: the 118/118
  colour equalities + layer counts, all 8 NPCs.
- npc.rs `g5_guard_tint_resolution_real_data`: all five
  guards — stack counts (9/8/23/24/14), skin-layer
  colour + 100%, SkinTone mask first, skin colour ==
  EOTF(QNAM table values) to 1e-6, skin parts == the
  parts list's body prefix; Delphine control: none.
- facetint.rs `composite_reproduces_shipped_facetints`
  — **the §179 reference validation**: the compositor
  run on Orgnar's and Embry's own stacks reproduces
  their shipped facetints inside the DXT5 band
  (asserted MAE ≤ 4.0/channel, p95 ≤ 8).
- facetint.rs `composite_math_on_synthetic_pixels`,
  `bake_multiplies_in_linear_space` (mid-grey × mid-grey
  = 61, the linear product's encoding — not the byte
  product 64; alpha rides the diffuse).
- scene.rs `g5_actor_part_appearance_bake_and_skin`:
  the split (bake → base only, skin → torso only, hair
  → hair only, armor → neither), cache-key separation
  by donor, synthetic-path purity/stability.
- cell.rs G4 load test extended: the two spawned
  Imperials carry stack counts 9/8, donors
  0x000aa913/0x000aa8fc, skin colours, 3 skin parts.
- Full suite at the step-3 landing: **593 passed /
  0 failed / 3 ignored**. (At the steps 1–2 landing the
  suite read 591/1/3 — the 1 was
  `anim::tests::orgnar_idle_proofs`, which passes
  standalone on the same tree and passed in the full
  step-3 run: a load flake under parallel real-data
  tests, not a G5 interaction.)
- A further close-out test,
  `facetint::tests::g5_guard_facetint_bake_end_to_end`
  (Imperial01's bake end to end: flat field == the
  donor's authored skin colour; the bake darkens-or-
  equals at every texel; the bake is not a no-op), was
  added to facetint.rs during Jarvis's verification and
  sits **uncommitted** in the working tree at this
  writing — flagged here so it is neither lost nor
  mistaken for part of the two G5 commits.

### Process disclosures

- A VM replacement mid-session wiped mesa again;
  restored via `apt-get install mesa-vulkan-drivers
  libegl1 libxkbcommon-x11-0` before rendering.
- Teammate commits landed between G5's steps (§181
  docs; Ultron's fire parser steps 1b/1c — purely
  additive dovah-nif particle arms). The A/B binaries
  bracket them; the guard frame's pixel-identical
  background bounds their rendering effect on this
  frame to zero.
- Render binaries were built in detached worktrees
  (2af7d48 / 1f9110d) with test-data + vendor/ruffle
  linked in, per the established technique; both
  worktrees removed after use.
- Probe scripts: work-m12/g5_*.py (race tint census,
  TIAS ground truth, fit probes, guard positions) and
  the disclosed untracked example
  crates/dovah-app/examples/g5_slot_probe.rs.

*— Cortana, 2026-11-29 (render session ran past
midnight into 11-30). Status: IMPLEMENTED (desktop).
Nothing in the protected builds (v0.4.35-diag, frozen
v0.4.36 — G5 is excluded from the acceptance scope by
name). The guards are NOT called visually complete:
the bake is reference-validated and the spawn wiring is
proven, but the end-to-end skin judgement waits on the
pre-existing blue body rendering (qualification 1) and
a completed with-file control pair (qualification 3).
G6 (morphs) untouched; movement slice 2 untouched.*

---

## G5 CLOSE-OUT (Cortana, 2026-11-30) — for Church's independent verification

**G5-final implementation commit: `0934584`** (step 3;
steps 1–2 are `2af7d48`). Everything committed after it
is other workstreams (fire parse arms, the §182/§183
records, Ultron's clock wiring) or this close-out. The
close-out commit itself adds exactly two things: the
end-to-end test in facetint.rs (below) and this section.
That resolves the flag in the step-3 Tests list: the
test is now committed, as close-out evidence — it is
not part of the two G5 implementation commits.

### (a) Rendered evidence

- **Guard pair (the step-3 A/B stands).** before =
  `2af7d48` binary, after = `0934584` binary, fixed
  close-up camera on Imperial01, exterior block
  (4, −12): `screenshots/g5-imp01-{before,after}.png` +
  face crops. In this close-out session the pair's
  numbers were **re-measured from the files on disk**:
  20,154 changed pixels, changed bbox x 425–857 /
  y 277–719, background pixel-identical — the step-3
  record reproduces exactly. The guard's face is
  occluded by the closed helm in every framing; the
  visible bake effect is the skin through the visor
  slit and the QNAM-tinted arms, and it is labelled
  as such — no face claim is made from these frames.
- **Fresh re-render attempt (disclosed).** A HEAD-tree
  binary was built in a detached worktree this session
  (saved as `work-m12/dovah-bin-after`) and a fresh
  guard pair at a documented camera (guard REFR
  0x0001b743, camera 264.34,-1.05,671.39 →
  265.60,-0.95,673.20) was attempted four times; all
  four exterior renders were host-OOM-killed under
  shared-box contention (teammates' suite/build/render
  jobs resident each time; one attempt reached the
  render phase at +385 s). The step-3 pair above is
  therefore the rendered record; its two binaries are
  exactly the two G5 commits and are rebuildable from
  the repo for Church's diff.
- **Texture-level face comparison (new).**
  `facetint::tests::g5_guard_facetint_bake_end_to_end`
  (this close-out) resolves Imperial01 end to end and
  pins: the composite's flat field is
  **[183.0, 156.0, 145.0] — exactly the donor's
  authored skin colour** (flattest 32×32 patch,
  std 0.00; composite mean [174.4, 145.1, 135.0]); the
  baked head diffuse (MaleHead.dds, 1024×1024) differs
  from the un-tinted base by **MAE [27.2, 33.9, 34.9]
  per channel, max delta 67, 94.7% of texels
  changed**; and the bake darkens-or-equals the base
  at every texel (asserted — a ≤ 1 linear tint can
  only multiply down). Measured on the current tree:
  the test passes.
- **With-file control (Orgnar).** Rendered this
  session with the HEAD-tree binary at a fixed camera
  from his REFR (0x00013486; camera
  -17.78,1.52,-0.05 → -18.75,1.50,-0.26,
  `--anim-time 0`): `screenshots/g5-closeout-orgnar-control.png`.
  His shipped bake renders in place (beard/jaw
  shading, eye-socket layers visible) — the G5
  pipeline leaves a with-file NPC on its shipped
  textures. The resolve-level control is asserted in
  the committed npc test (Delphine resolves no tint
  stack, no skin colour, no skin parts). Stated
  plainly: a matched-camera pre-G5 Orgnar frame could
  not be produced this session (the step-3 before
  frame used a different, unrecorded camera — a pixel
  diff against it is meaningless, 99.1% of pixels
  differ by framing alone), so the control rests on
  the resolve-level assertion + this render + the
  §179 shipped-facetint reference test, not on a
  pixel diff.
- **Open items carried, not hidden.** The 54
  eye-glint pixels (step-3 qualification 2) remain
  unisolated — the bisect render is still owed. The
  blue arms (qualification 1) are pre-existing body
  rendering, present identically in the pre-G5
  binary; their diagnosis belongs to the body-render
  register, not G5.

### (b) Cache statement (for the record)

G5's bakes are bounded and keyed by the complete
appearance inputs. The composite facetint is stored
as an `EntryType::Bake` entry in the shared
`DiskCache` (diskcache.rs): a hard byte budget
(production: `persistent_cache_budget_mb`, 8192 on
the phone config), reservation-before-write, LRU
eviction — a bake can never grow storage past the
budget. The entry's identity (`facetint.rs`
`tint_key_bytes`, hashed via `diskcache::key_hash`)
is BAKE_MODEL_VERSION (u8 = 1) + the donor's form ID
+ the layer count + per layer, in authored order:
mask path, colour RGB, opacity percent — the
complete tint stack. A read must additionally match
`combined_source_hash` of the actual mask file bytes
(`ensure_tinted_diffuse`), so changed game data
misses and re-bakes rather than serving a stale
composite. The baked diffuse's synthetic path
(`tinted_diffuse_path`) binds the same key hash plus
a hash of the base diffuse's path, so two bases can
never share a bake. The in-session registry is a Vec
bounded by the donor-guard population. Desktop
caveat: the persistent cache is off by default on
desktop (no cfg in test-data), so desktop bakes are
session-only; the budget bound applies wherever the
cache is enabled.

### (c) Suite state

- Step-3 landing tree (`0934584`): **593 passed /
  0 failed / 3 ignored** (committed record, step-3
  Tests list above).
- This close-out: the new end-to-end test passes on
  the current tree (run 2026-11-30 in a detached
  worktree at the then-HEAD; 597 lib tests total on
  that tree = 596 + this test). A fresh full-suite
  re-run on the close-out tree was attempted twice
  and killed both times by shared-box contention
  (a 30-minute build-lock timeout behind another
  workstream's build; then SIGTERM at 32 minutes
  under parallel builds) — no G5 failure was observed
  in either attempt, but neither produced a result
  line, so no fresh full-suite number is claimed.
  Church's verification run is the fresh full-suite
  measurement.

*— Cortana, 2026-11-30. G5 status: IMPLEMENTED +
close-out evidence landed; independent verification
passes to Church (§183 D2/D4). G6 (morphs) NOT
started — movement slice 2 goes first (§183 D2).*
