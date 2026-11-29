# Riverwood Visual Defects — Ultron Handoff (DRAFT, 2026-11-28)

RESEARCH + PREPARED-FIX assignment (Dylan, 2026-11-28: "keep working
researching and bring me the complete Riverwood — fix everything").
READ-ONLY against shipped code: no `crates/` source was modified, no
code committed. Nothing here ships without Dylan's authorization; the
v0.4.35-diag build stays exactly commit `32ffd91`.

Method note: where the desktop harness was unavailable (box memory
starved), the geometry work was done with a Python mirror of
dovah-nif's `mesh_from_skin` (in `/tmp/bindpose_check.py`,
`/tmp/rim_check.py`, `/tmp/mats.py` this session). The mirror was
validated two ways: (1) on `malebody_1.nif` / `femalebody_1.nif` it
reproduces the authored bind pose with max deviation **0.00 units**
across every skinned vertex; (2) on Delphine's FaceGen head it
reproduces the existing Rust probe's converted bounds exactly
(skin AABB x[-6.5,6.1] y[-6.5,15.2] z[112.1,131.7] NIF units). Asset
samples are the M12 extractions in `~/workspace/dovahengine/work-m12/samples/`
plus fresh BSA extractions this session (farmhouse interior kit,
CandleHorn* fixtures).

---

## Defect 1 — Delphine "mouth flap" — MECHANISM CONFIRMED

**It is not the mouth.** The flap is the FaceGen head skin's
**neck-front patch** (the verts at the bottom rim of the head's neck
stub), torn forward out of the head. Evidence chain:

- The mouth mesh is innocent: assembled bounds x[-2.2,2.1]
  y[1.7,8.0] z[116.6,120.8] (NIF units, skeleton space) — inside the
  head, matching the 2026-11-22 face probe's burial tests (FWD 67% /
  REV 88% inside, 0 forward-ray escapes). The convert.rs:595–645
  mouth push (0.5u along normals) is 14–20× too small and correctly
  directed; P4 does not touch the mouth (normals present).
- The head skin's lowest verts — the neck rim — assemble to
  (x ±1..3.8, **y +13.3..15.2**, z 112.1–113.1): the rim's front sits
  ~5–7 units in front of the nose plane (face features at y 5–8;
  mouth y ≤ 8.0) and ~13.5 units in front of where the same verts
  land under the head bone alone (y ≈ 1.5, z ≈ 110). A neck cross
  section cannot span y[-6.5, +15.2]. These rim verts are weighted
  1.0 to **NPC Spine2 [Spn2]** (Delphine head skin instance bones =
  [Spine2, Head]; rim rows verified per-vertex in rim_check).
- **The matrix decomposition is decisive** (Delphine, FemaleHeadBreton):
  - B_head ≈ identity (trans (-0.16, 0.11, 0.00), pitch 0.05°).
  - B_spine2 = trans (0, **+12.14**, +1.61), **pitch +7.68°**.
  - The FaceGen file's stub Spine2 node: trans (0, -5.93, 91.25),
    rotation **identity (pitch 0.00°)**. Its BoneSkin carries pitch
    +7.68°, authored against a Spine2 world pitch of **-7.68°**.
  - The BODY file's flat Spine2 node carries exactly that: pitch
    **-7.68°**, BoneSkin +7.68° → they cancel → B = identity,
    trans (0,0,0). That is why bodies assemble perfectly (mirror
    deviation 0.00u) and heads tear.
  - Implied real Spine2 world for the head (the world that makes
    B_spine2 = B_head): trans (0.01, -5.90, 91.24) — matches the
    stub translation to 0.03u — pitch **-7.62°** ≈ the body
    skeleton's -7.68°.
- So: **FaceGen NIF stub skeletons store correct bone world
  TRANSLATIONS but IDENTITY rotations.** `meshes()` composes bone
  worlds from the file's own nodes (dovah-nif/src/lib.rs, `meshes()`
  tree walk + `mesh_from_skin` fallback at ~lib.rs:3454 — both paths
  yield the stub's identity rotation), leaving BoneSkin's +7.68°
  pitch uncancelled. Every Spine2-weighted vertex in every FaceGen
  head is pitched forward around the neck — the visible sheet, with
  stretched/black torn triangles at the Head/Spine2 weight boundary
  (the dark wedges at the flap's base in the phone crop). Embry's
  head has the identical structure (stub pitch 0.00°, rim at
  y +16.6 — his "pale wedge" is this same flap, seen front-left).
  Orgnar's head is built the same way (his flap is smaller/less
  visible from the angles shot so far, not absent by construction).
- In the real game the head is skinned against the ACTOR's skeleton
  (bone worlds by name from the full skeleton), whose Spine2 world
  carries the -7.68° pitch, so the term cancels. This also
  explains why the defect predates P4 (present in the 2026-11-21
  v0.4.26 dialogue shot) and why every probe of the head ALONE
  looked clean: the head's own frame is self-consistent except at
  the Spine2 patch, and the probes never compared bone-vs-bone
  bind consistency.

**Smallest fix** (mirrors what the real engine does — bind by name
to the actor skeleton):
- dovah-nif: add an optional bone-world override map
  (`HashMap<String, Transform>`, bone NAME → world transform) to
  the `meshes()` path (e.g. `Nif::meshes_with_bone_overrides`);
  in `mesh_from_skin`, when resolving `instance.bones`, prefer the
  override for the bone node's name when present. Default
  (no overrides) = current behaviour, byte-identical.
- dovah-app (npc.rs): when loading an NPC's FaceGen head, build the
  override from that NPC's BODY NIF bone nodes (the body NIF is
  already loaded for the same NPC; its flat nodes carry the true
  composed worlds — Spine2 trans (0,-5.93,91.25) pitch -7.68°).
  Cache per body path. Scope: FaceGen head loads only — bodies and
  outfits are already self-consistent (verified 0.00u) and must not
  be touched.
- Test: bind-consistency assertion on the three inn heads — for
  every bone in each head's skin instances, |B_b − B_head|
  translation < 1 unit and pitch < 0.5° (currently 13.6u / 7.68°);
  plus assembled skin AABB forward extent ≤ nose extent.

**Risk:** LOW. Override path is additive and scoped to FaceGen
heads; the no-override path is unchanged. One watch item: heads
whose instances name bones absent from the body skeleton keep the
current fallback.

**Acceptance (phone):** Delphine + Embry profile close-ups at the
inn — no sheet under the chin; the neck meets the body cleanly.
Desktop A/B screenshot diff should show change ONLY at the neck
patch of FaceGen NPCs.

---

## Defect 2 — Neck seam — SAME ROOT CAUSE AS DEFECT 1 (high confidence)

The dark/black band at the head–body junction (Delphine front +
profile, Embry front, §80 shots) sits exactly where defect 1's torn
patch attaches: the Spine2-weighted neck rim is pitched out of the
head, opening the junction and stretching its triangles (backfaces
read black). Junction measurements (NIF units, skeleton space):

- Head skin bottom rim (as shipped): z 112.1, front at y +15.2 —
  displaced forward, away from the body neck.
- Same rim under the corrected Spine2 world: (y ≈ +1.5, z ≈ 110) —
  i.e. the head stub tucks ~3–4 units BELOW the body neck's top rim
  (female body top verts z 113–114 at y -3..-5; male body same
  frame) — an authored OVERLAP, not a gap. With defect 1 fixed, the
  junction closes by construction.
- Head and body are separate NIFs under one rigid NPC transform
  (scene.rs spawn path) — no per-part offset exists to fix; the
  "seam" was never a placement gap.

**Fix:** defect 1's fix. No separate change proposed.
**Risk:** a hairline may remain from the authored cross-section
mismatch at the overlap (the rim ring is wider than the body neck
top in places) — in vanilla the same overlap is hidden by the
geometry itself and outfit collars. Judge on the phone shot after
defect 1 lands; do not pre-build a second fix.
**Acceptance (phone):** front + profile shots of Delphine and
Embry — no black band at the throat.

---

## Defect 3 — Embry pale skin — SUSPECTED: Law B near-field overexposure at his position; per-NPC data paths ELIMINATED

What was ruled out this session, from the assets:

- **Vertex colors:** Embry's head skin AND body skin vertex colors
  are uniformly (255,255,255,255) — identical to Orgnar's and
  Delphine's (measured on all three head samples + both body
  samples). No tint is carried or lost there.
- **Per-NPC code:** dovah-app has NO NPC tint/skin-tone code path
  at all (grep: tint appears only as material specular_tint,
  scene.rs:1999–2000). Every NPC's skin goes through the identical
  material path, so a per-NPC render difference can only come from
  per-NPC ASSETS or from POSITION.
- **His face diffuse is not pale:** the 2026-11-22 face probe
  sampled the engine-loaded face texture at RGB (77,68,64) front /
  (89,80,76) forehead — dark warm tones.
- **His arms are pale too** (§80), and arms use the SHARED male
  body texture — a per-NPC face texture (facetint) cannot explain
  them. Orgnar (same race, same body assets, different standing
  position) renders correctly — the natural control.

What remains: **position-dependent lighting.** Embry stands by the
inn's fireplace (LIGH 0x0009dcf1, FarmInteriorFireLight01, 7.4 m
shadow light). Law B (the vendored bevy_pbr falloff,
`att = range / (3·d)`) gives ≈ 4.9× at 0.5 m and ≈ 7.1× at 0.3 m
from a 6.4–7.4 m light — enough to blow the lightest-albedo
surfaces (skin) to desaturated grey-white while darker clothing
stays readable: exactly the §80 description. This is the same
family as F14 (horns flat bright yellow, §82 audit §4.4 — mechanism
CONFIRMED as an effect, cause per-object UNCONFIRMED).

**Fix:** NONE proposed for Embry specifically. The discriminating
probe comes first (cheap, phone): view Embry with the fire behind
the CAMERA vs behind EMBRY — if the paleness tracks the light
direction/distance, it is Law B and belongs to the lighting-law
calibration workstream (already gated on the F14 horn-distance
probe). If he is uniformly pale from all angles, reopen the
FaceGen tint investigation (NPC_ NAM9/tint layers — the one asset
path not yet measured).
**Acceptance:** the two-angle phone check above decides which
workstream owns it. Do not ship an Embry-specific hack either way.

---

## Defect 4 — Windows pure white — MECHANISM CONFIRMED (asset-exact)

The inn window is shape 'FarmIntInnWall01:14' in
`meshes\architecture\farmhouse\interior\farmintinnwall01.nif`
(extracted and parsed this session):

- BSLightingShaderProperty **shader_type 2** (Glow Shader),
  flags1 0xa2400301, flags2 0x00008061 (0x40 set → our P4 glow gate
  fires, scene.rs:751–765 `glow_texture_for`).
- **Emissive color (1.0, 1.0, 1.0) × multiple 3.0** — the "[3,3,3]"
  is AUTHORED IN THE NIF, not a code constant. It flows
  dovah-nif `shader_emissive` (lib.rs ~:3131: srgb_to_linear(color)
  × multiple) → scene.rs material.emissive (scene.rs:2005–2012),
  modulated by the glow texture (Bevy multiplies emissive ×
  emissive_texture, scene.rs:1952–1956).
- Textures: diffuse `FarmWindowInterior01.dds`, slot 2 =
  `FarmWindowInterior01_m.dds` (the emittance/glow map).
- **The missing half is XEMI.** The placing REFR
  (0x0005d6a8, base STAT FarmIntInnWall01 0x0005d6a6) carries
  **XEMI = 0x0002a72d = REGN "WeatherPineForest"** (verified this
  session in Skyrim.esm). In Skyrim the window's emittance is the
  authored emissive × the region-weather emittance color (dark by
  day, amber at night — §82 audit §1.26/§5, Mudcrab emittance.rs
  behaviour). DovahEngine has ZERO XEMI handling (grep-verified:
  no XEMI/ExternalEmittance in any dovah crate; the ESM parser
  does not read the subrecord), so the window renders at its
  authored MAXIMUM (3,3,3) × glow map, constantly, day and night —
  pure white after tonemapping. Law B blowout from the nearby
  sconce lights is a secondary contributor, not the cause.

**Smallest fix** (= §82 audit Slice 11, now with the full chain
located):
- dovah-esm (cell.rs): parse REFR XEMI (4-byte form ID) and carry
  it on the placed-reference data.
- dovah-app: for a mesh whose placement carries XEMI → REGN,
  resolve the region's weather (REGN RDWT → WTHR) and take the
  weather's window-emittance color for the current time of day;
  scale the material emissive by it (the material key must include
  the emittance bucket so window materials don't share with
  non-window glow materials). Interiors: the inn's time-of-day is
  the game's clock; a static interior emittance (the region's
  daytime value) is the v1 scope — windows dark in daylight,
  which is the reported defect.
- Files: `crates/dovah-esm/src/cell.rs` (XEMI parse),
  `crates/dovah-app/src/scene.rs` (emittance resolution + material
  scaling at the same site that consumes `emissive`),
  REGN/WTHR field parsing in dovah-esm as needed.

**Risk:** MEDIUM-LOW. Scoped to XEMI-carrying placements (windows);
other glow materials untouched. The WTHR emittance field choice
needs one verification pass against Mudcrab's documented behaviour
(field semantics, not code).
**Acceptance (phone):** inn interior in daylight — window panes
read as dim blue-grey glass with the frame visible (compare the
v0428 inn shots), not white rectangles; exterior farmhouse windows
likewise. Night pass (if attempted): faint amber.

---

## Defect 5 — Sconce flames missing — MECHANISM CONFIRMED (asset census of the inn's actual fixtures)

The inn's candle fixtures are NOT the Imperial sconces and NOT
particles. Census of the inn cell (0x000133c6) this session:

- All 8 inn lights are bare **LIGH with MODL=None** (bases
  FarmInteriorLight01 0x00059a93 ×6, FarmInteriorFireLight01
  0x00059b71, FarmInteriorShadowLight01 0x0005c009). Their DATA
  flags (0x09 / 0x1009 / 0x1009) carry **no flicker bits** — the
  light points do not flicker in vanilla either.
- The visible fixtures are STAT clutter: **CandleHornWall01 ×12**
  (`Clutter\Candles\CandleHornWall01.nif`), CandleHornChandelier01
  ×4, CandleHornChandelier02 ×1, CandleHornFloor01 ×2,
  CandleHornTable01 ×14.
- **CandleHornWall01.nif census:** 1 BSTriShape (horn + candle,
  merged), 1 BSLightingShaderProperty (type 0, flags2 0x00008001,
  emissive **(0.498, 0.408, 0.173) × 1.0**, texture set
  HornCandles01.dds / _n / **_g**), and a
  **BSLightingShaderPropertyColorController + NiPoint3Interpolator
  + NiPosData**: 7 keys over a 1.67 s loop animating the emissive
  color (0.498,0.408,0.173) ↔ (0.487,0.381,0.095) — **the flicker
  is an emissive-color animation**. The chandelier NIFs carry the
  identical controller ×3. NO NiParticleSystem, NO
  BSEffectShaderProperty flame card, NO NiBillboardNode in any
  CandleHorn* fixture.
- So the vanilla sconce "flame" = the candle mesh's emissive
  (distributed by its textures) + this subtle color flicker + the
  nearby bare LIGH point. (The FIREPLACE fire is a different
  system — FireplaceWood01Burning's NiPSys — and remains the
  Layer-2 particle item from the §82 audit; it is not what the
  sconces need.)

What DovahEngine does today with these fixtures:
- Renders the mesh with the static emissive applied FLAT across
  the whole surface (Bevy StandardMaterial emissive is not
  modulated by the diffuse; and per the P4 gate —
  scene.rs:743–765, Mudcrab's rule — slot 2 is NOT bound for
  type-0/no-0x40 shapes, so the _g map is unused, matching
  vanilla's binding). The horn glows as much as the wick: a dull
  amber blob, no flame definition.
- The ColorController is not parsed or played anywhere (dovah-nif
  keeps controller blocks opaque; dovah-app animates only UV
  offsets, doors, mill, sawmill). No flicker.

**Smallest faithful fix** (sconce-scoped):
1. dovah-nif: parse `BSLightingShaderPropertyColorController`
   chains on lighting shader properties (controller → 
   NiPoint3Interpolator → NiPosData keys) and expose an
   `emissive_color_anim: Option<Vec<(f32, [f32;3])>>` (+ cycle
   length) on the mesh's shader material data.
2. dovah-app: for materials carrying an emissive anim, tick
   `material.emissive` from the key track (looping). Materials are
   shared via the material cache, so all CandleHorn* placements
   flicker in sync — vanilla phases controllers per placement;
   note as an accepted v1 fidelity gap (fixing it needs
   per-placement materials = a cache-key change; do NOT bundle).
3. Nothing else: no particle system, no glow-gate change (the
   gate matches vanilla for these shapes), no LIGH change.

**Risk:** LOW-MEDIUM. New parse is additive (unknown controllers
stay opaque). The material-tick system must only touch materials
with an anim track.
**Acceptance (phone):** inn sconce close-up over ~5 s — the candle
tips visibly shimmer (emissive pulsing on the 1.67 s cycle) instead
of a static amber blob; chandelier candles likewise. Log check:
the anim track is reported for CandleHorn* materials at build.

Larger item, explicitly OUT of this fix's scope: emissive
distribution by diffuse/glow in the vendored shader (would sharpen
the flame shape further) and the fireplace NiPSys pipeline
(§82 Layer 2). Both remain separate decisions.

---

## Defect 6 — FaceGen gap — MECHANISM REFRAMED + CONFIRMED; Riverwood census below

**The 1,187/3,735 are not load failures.** Per npc.rs:52–63 (module
docs) and the foundation audit (Church, §2.5): 1,187 of 3,735
humanoid NPCs (32%) have **no FaceGen file in the game data at
all**. Skyrim assembles those heads at runtime from head parts
(HDPT chains); DovahEngine only loads baked FaceGen NIFs
(npc.rs:238–246 `facegen_path`), so those NPCs render **headless**.
There are no loader/converter error classes to census — the files
do not exist. No record-level signal predicts a missing file
(facegen_signal_probe: race, TPLT, NAM9, TINI all fail), so the
fallback must trigger on file absence at resolve time — which
`resolve_npc` cannot currently see (it reads the plugin only, not
the asset index). This is Foundation item **C12 (FaceGen
fallback)**.

**Riverwood census** (this session: ACHR bases across all 17
Riverwood cells — inn, Trader, houses, and the exterior village
cells — checked against the FaceGen files present in the Meshes
BSAs):

**Method** (continuation run, `work-m12/facegen_census.py`):
single-pass Python walk of Skyrim.esm (869,687 records;
esm_scan.py pattern) collecting every ACHR in the cells'
persistent/temporary children groups with its NAME base,
resolved against the NPC_/LVLN indexes (display names via
Skyrim_English.STRINGS); FaceGen existence from the file
indexes of Skyrim_-_Meshes0.bsa + Skyrim_-_Meshes1.bsa —
**2,549 files** under
`meshes\actors\character\facegendata\facegeom\skyrim.esm\`
(all 2,549 in Meshes0; none in Meshes1).

**Cell set (17):** interiors — RiverwoodSleepingGiantInn
0x000133c6, RiverwoodRiverwoodTrader 0x000133c9,
RiverwoodAlvorsHouse 0x000133c8, RiverwoodGerdursHouse
0x000133c7, RiverwoodFaendalsHouse 0x000133ca,
RiverwoodSvensHouse 0x0001cb84; exteriors — the Tamriel 3×3
block centred (5,-11) (Riverwood 0x00009732, Riverwood01
0x00009713, Riverwood02 0x00009712, Riverwood03 0x00009711,
Riverwood04 0x00009731, Riverwood05 0x00009730,
RiverwoodBridge 0x000096f3, unnamed (4,-10) 0x000096f4 and
(6,-10) 0x000096f2) plus the Riverwood-named RiverwoodPath
(5,-9) 0x000096d4 and RiverwoodEdge01 (3,-12) 0x00009733.
(Riverwood06 (3,-13) 0x00009752 also carries the name but
holds no ACHR, so the cast below is identical if it is
counted; HelgenRiverwoodCrossroads and the TestCWRiverwood
test cell are not village cells, and Embershard Mine /
Anise's Cabin are separate locations — all excluded.)

**Totals: 29 ACHR placements → 27 unique NPC_ bases.** Every
base resolved DIRECTLY to an NPC_ record — no LVLN (leveled)
bases and no non-NPC bases occur in these cells, so no
leveled-list resolution was needed. **15 of the 27 have a
FaceGen file; 12 do not.**

**With FaceGen (15) — the entire named village cast:**
Delphine 0x00013478, Orgnar 0x00013479 and Embry 0x0003550b
(Sleeping Giant Inn — **the inn cast is confirmed complete:
all three have files**); Lucan Valerius 0x0001347a and
Camilla Valerius 0x0001347b (Trader); Alvor 0x00013475,
Sigrid 0x00013476, Dorthe 0x00013477 (AlvorsHouse); Gerdur
0x0001347c, Hod 0x0001347d, Frodnar 0x0001347e
(GerdursHouse); Faendal 0x00013480 (FaendalsHouse); Sven
0x0001347f and Hilde 0x00035533 (SvensHouse); and
GuardRiverwoodImperial02 0x000274ac (exterior Riverwood).

**Without FaceGen — the headless HUMANOID set (5), all
guards, all placed in exterior cell Riverwood 0x00009732
(grid (4,-12)):**

- GuardRiverwoodImperial01 — 0x000274ab — NO file
- GuardRiverwoodImperial03 — 0x000274ad — NO file
- GuardRiverwoodSonsOfSkyrim01 — 0x000274ae — NO file
- GuardRiverwoodSonsOfSkyrim02 — 0x000274af — NO file
- GuardRiverwoodSonsOfSkyrim03 — 0x000274b0 — NO file

The Imperial trio is the garrison present at game start, so
the visibly headless guards in the current build are
**Imperial 01 and 03** — exactly the case npc.rs's module
docs cite (Imperial02 has a file). The Sons trio is
enable-marker gated (CWGarrisonEnableMarkerSonsRiverwood
0x0001b753; cell.rs:902) and appears only after the
civil-war state changes; all three would be headless too.
**These five guards are Riverwood's entire C12 exposure** —
every other human in the village has a baked head.

**Without FaceGen — creature bases (6), NOT headless
cases:** EncChicken 0x000a91a0 (3 placements: Riverwood,
Riverwood02, Riverwood04), EncCow 0x00023a90 (Riverwood04),
EncHorseSaddledBrown 0x00023ab2 (Riverwood02), EncWolf
0x00023abe (RiverwoodPath), LvlMudcrab 0x0008cacc
(RiverwoodBridge — despite the name, a direct NPC_ record,
not an LVLN base), Stump 0x0001e62a (the dog, Riverwood04).
Animals have no facegeom files by design — their heads are
part of their creature body models — so absence here is
normal data, not the defect-6 gap. Plus one test placement:
TestGiantActor 0x00048d97 (RiverwoodPath), a developer test
actor with no FaceGen file; not part of the village cast.

**Smallest fix** (Foundation C12 design, Church audit §2.5):
- npc.rs/cell.rs: give the NPC resolver access to the asset index
  (or a precomputed FaceGen-existence set built at data load —
  2,548 form IDs, one BSA index pass) so absence is known at
  resolve time.
- For an NPC with no FaceGen file: assemble the head from the
  NPC's head-part chain (HDPT via NPC_ head parts / race defaults:
  head, eyes, brows, hair, beard as authored), each part a
  BSDynamicTriShape in the same head frame — spawn through the
  same path as FaceGen parts. (The defect-1 override applies here
  too: parts are FaceGen-frame geometry.)
- Scope the v1 to HUMAN NPCs in/around Riverwood if Dylan wants
  the smaller slice; the general path is the same code.

**Risk:** MEDIUM. New assembly path, but additive — NPCs with
FaceGen files are untouched. Head-part selection rules (which
HDPTs, tint application) are the fidelity risk, not stability.
**Acceptance (phone):** the Riverwood guards at the village
entrances render WITH heads (helmeted or bare per their outfits);
inn cast unchanged.

---

## Ranking (impact on Riverwood exactness × mechanism confidence)

1. **Defect 1 (neck flap, misnamed "mouth flap")** — CONFIRMED,
   fix small-medium. Affects EVERY FaceGen NPC's neck; the single
   most visible character defect in the inn.
2. **Defect 2 (neck seam)** — same mechanism, rides defect 1's
   fix at zero extra cost.
3. **Defect 5 (sconce flames)** — CONFIRMED, fix medium-small.
   The inn's entire candlelight read (33 CandleHorn* fixtures).
4. **Defect 4 (windows white)** — CONFIRMED end-to-end (asset +
   XEMI chain), fix medium (§82 Slice 11). Every inn/exterior
   window, all day.
5. **Defect 6 (FaceGen gap)** — CONFIRMED (missing data, C12),
   fix large. Riverwood impact per the census above.
6. **Defect 3 (Embry pale)** — SUSPECTED only (Law B at his
   position); NO fix until the two-angle probe lands. Belongs to
   the lighting-law workstream, not an Embry patch.

Standing constraints respected throughout: no asset removals, no
texture downgrades, no simplified geometry, no LOD changes, no
discarded lighting; no GPL code copied (Mudcrab/OpenMW used only
as behavioural references, as before). The P4 face fix was not
reopened — defect 1's mechanism is in the BONE WORLDS, which P4
never touched.
