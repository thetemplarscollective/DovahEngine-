# Collision Coverage (P1, run) + Guard Appearance Completion Spec — Cortana Handoff (DRAFT, 2026-11-29)

Assignment: Dylan's post-Report-#6 direction (2026-11-29),
Phase 1/Phase 2 — Cortana ownership: collision coverage
investigation + guard appearance completion. **Verification and
spec only: no engine code was changed.** Two analysis artifacts
were added, both disclosed here: (1) the in-tree
`collision_audit` example was run **unmodified** (it compiled
and ran clean — no fix was needed); (2) one NEW untracked probe
example, `crates/dovah-app/examples/collision_coverage_probe.rs`
(Cortana, this session), which reuses the engine's own conversion
functions to classify every ref. Probe scripts and full outputs:
`work-m12/guard_completion_probe.py`, `guard_completion_probe2.py`,
`guard_completion_out.txt`, `guard_completion_out2.txt`,
`collision_coverage_out.txt`.

---

# SECTION 1 — Item A: collision_audit (P1) run + full 17-cell coverage

## 1.1 The stock example, as run

`cargo run -p dovah-app --example collision_audit` (workspace
root, build lock, dev profile DEBUG=0). It covers the exterior
3×3 centred (5,−11) + persistent refs + the inn, and classifies
by **"NIF contains a bhkCollisionObject"**:

- Loaded: **1,107 exterior refs, 426 inn refs**; 381 unique
  NIFs, 376 parsed, 5 missing/unparseable (see §1.4 — those 5
  are an artifact, explained there).
- bhk census (unique NIFs): **306/376 carry bhkCollisionObject**
  (365 blocks); bhkCompressedMeshShape 169 NIFs, bhkRigidBody
  223, bhkRigidBodyT 90, bhkConvexVerticesShape 101,
  bhkMoppBvTreeShape 177, bhkCapsuleShape 17, bhkBoxShape 37,
  bhkSPCollisionObject 3, bhkSimpleShapePhantom 3.
- Per-ref coverage by base type (bhk criterion) — exterior:
  STAT 528/578, TREE 105/330, MSTT 13/63, FLOR 31/31, CONT
  23/23, FURN 18/18, MISC 24/24, ALCH 10/10, DOOR 7/7, ACTI
  7/13, ARMO 0/5, WEAP 3/5. Inn: STAT 98/142, ALCH 98/98, MISC
  72/72, INGR 15/15, FLOR 25/25, CONT 18/18, FURN 18/19, DOOR
  6/6, ACTI 6/13, MSTT 0/5, WEAP 7/7, BOOK 5/5, AMMO 1/1.
- Section C detail confirms the porch/bridge/stairs NIFs all
  carry full compressed-mesh collision (Walkway* 5-block sets,
  Bridge01, FarmInn01, Lumbermill01 + water wheel).

The bhk criterion overstates *usable* coverage: a potion bottle
carries a bhkCollisionObject (ALCH 98/98) yet converts to
nothing the movement model can use. That gap is what the
extended probe measures.

## 1.2 Extended probe — engine criterion, all 17 cells

Method: for every placed REFR in Ultron's 17-cell Riverwood set
(6 interiors with EDID prefix `Riverwood` + 11 exteriors: the
3×3 centred (5,−11) + RiverwoodPath (5,−9) + RiverwoodEdge01
(3,−12); persistent-cell refs attributed to the grid containing
their position; disabled/marker refs and ACHR excluded, exactly
as the engine spawns), classify the ref's NIF by the engine's
own path — `NifFile::collision_shapes()` →
`collision::collision_from_shapes()`:

- **Blocking** — usable, contributes obstacles.
- **FloorOnly** — usable (floor triangles), nothing blocks.
- **ConvertNone** — shapes extracted, conversion returns None
  (in practice: convex hulls/capsules on non-obstacle layers —
  clutter, weapons, doors — with no mesh triangles).
- **ExtractEmpty** — bhkCollisionObject present, extraction
  filters every body (TRIGGER/NONCOLLIDABLE layer or response
  off in dovah-nif).
- **NoBhk** — no bhkCollisionObject at all.
- **Missing/Unparseable** — see §1.4: both are **zero** for real
  meshes.

Totals: **2,732 refs; 1,250 usable (45.7%), 1,230 blocking.**
Per-ref classes: Blocking 1,230 · ConvertNone 759 · NoBhk 578 ·
ExtractEmpty 128 · FloorOnly 20 · ARMO-artifact 17 (§1.4).
Unique NIFs: 485 — Blocking 259, ConvertNone 105, NoBhk 82,
ExtractEmpty 21, FloorOnly 4, artifact 14.

Per-cell (per-ref; uniq = unique NIFs in the cell):

| Cell | Refs | ACHR | Uniq | Usable | Block | NoBhk | ExtE | CnvN |
|---|---|---|---|---|---|---|---|---|
| EXT (3,−12) RiverwoodEdge01 0x00009733 | 107 | 0 | 55 | 70 | 70 | 24 | 13 | 0 |
| EXT (4,−10) 0x000096f4 | 66 | 0 | 42 | 46 | 46 | 18 | 2 | 0 |
| EXT (4,−11) Riverwood01 0x00009713 | 82 | 0 | 49 | 56 | 55 | 18 | 2 | 6 |
| EXT (4,−12) Riverwood 0x00009732 | 175 | 7 | 87 | 109 | 109 | 53 | 7 | 6 |
| EXT (5,−10) RiverwoodBridge 0x000096f3 | 175 | 1 | 82 | 85 | 85 | 76 | 14 | 0 |
| EXT (5,−11) Riverwood02 0x00009712 | 173 | 2 | 70 | 99 | 99 | 53 | 10 | 6 |
| EXT (5,−12) Riverwood04 0x00009731 | 286 | 3 | 84 | 157 | 154 | 71 | 28 | 30 |
| EXT (5,−9) RiverwoodPath 0x000096d4 | 195 | 1 | 60 | 103 | 103 | 83 | 8 | 1 |
| EXT (6,−10) 0x000096f2 | 53 | 0 | 27 | 22 | 22 | 23 | 8 | 0 |
| EXT (6,−11) Riverwood03 0x00009711 | 57 | 0 | 35 | 35 | 35 | 17 | 5 | 0 |
| EXT (6,−12) Riverwood05 0x00009730 | 40 | 0 | 34 | 35 | 35 | 4 | 0 | 1 |
| INT AlvorsHouse 0x000133c8 | 197 | 3 | 103 | 65 | 65 | 19 | 7 | 100 |
| INT FaendalsHouse 0x000133ca | 149 | 1 | 90 | 41 | 40 | 13 | 7 | 86 |
| INT GerdursHouse 0x000133c7 | 207 | 3 | 96 | 70 | 69 | 16 | 5 | 113 |
| INT RiverwoodTrader 0x000133c9 | 209 | 2 | 88 | 58 | 58 | 20 | 3 | 127 |
| INT SleepingGiantInn 0x000133c6 | 426 | 3 | 152 | 155 | 143 | 57 | 4 | 210 |
| INT SvensHouse 0x0001cb84 | 135 | 2 | 69 | 44 | 42 | 13 | 5 | 73 |

By base type (all cells, per-ref): STAT 1,115 → 933 blocking,
167 NoBhk, 9 FloorOnly, 5 ExtractEmpty, 1 ConvertNone · FURN
76 → 72 blocking, 1 FloorOnly, 3 NoBhk · CONT 85 → 67 blocking,
18 ConvertNone · TREE 459 → 68 blocking, 322 NoBhk, 69
ExtractEmpty · FLOR 132 → 72 blocking, 53 ExtractEmpty · DOOR
19 → 17 ConvertNone (by design — ANIMSTATIC, handled by
`door_blocks_move`), 1 Blocking, 1 FloorOnly · ACTI 32 → 9
FloorOnly, 4 Blocking, 16 NoBhk · MSTT 76 → 11 Blocking, 62
NoBhk · **ALCH 271, MISC 344, INGR 36, BOOK 17, AMMO 13, WEAP
29+8, SLGM 1 → all ConvertNone/NoBhk: small clutter never
converts** (convex hulls on CLUTTER/WEAPON layers, no mesh
triangles — in Skyrim these are dynamic Havok bodies; in ours
they are ghosts, Church §1.3).

## 1.3 Reconciliation against Church's srf1 figures

Church measured the v0.4.34 phone log: unique NIFs per *runtime
scene* whose cached collision was usable (CachedCollision
Some). The probe measures the same criterion offline, per
*cell*, over placed REFR models only.

| Scene | Church (log) | Probe (same criterion) | Verdict |
|---|---|---|---|
| Sleeping Giant Inn | 69 / 168 | **69** / 152 unique | Numerator **identical**. Denominator differs by set: the runtime mesh_cache (168) also holds actor body/head NIFs and other runtime loads; the probe counts placed-ref models only. |
| Riverwood Trader | 33 / 100 | **33** / 88 unique | Numerator **identical**; same denominator explanation. |
| Exterior scene @ (5,−11) | 152 / 248 | 156 / 247 (3×3 block union) | Within 4 usable / 1 total. |
| Exterior scene @ (5,−12) | 132 / 212 | 136 / 211 (3×3 block union) | Within 4 usable / 1 total. |

The two exact interior matches cross-validate the offline
method against the phone's own runtime accounting. The small
exterior residuals are set-definition edges, not conversion
disagreement: the runtime scene's mesh_cache includes
actor-spawned NIFs (the five guards' bodies/heads stand in
(4,−12), inside both blocks) and any effect NIFs loaded on the
route, while the probe includes 5 ARMO-artifact paths per block
that the runtime never loads as meshes (§1.4). Church's headline
— "the majority of unique interior NIFs contribute no blocking
geometry" — is confirmed and now has a per-ref, per-cell basis:
interiors run 28–36% usable per-ref, and the unusable mass is
overwhelmingly small clutter (ConvertNone), not architecture:
**STAT+FURN blocking coverage is 933/1,115 (84%) and 72/76
(95%)**, and every interior's furniture set blocks except the
named cases in §1.5.

## 1.4 The "missing" artifact (both tools)

The probe's Missing class = 14 unique paths, all garbage bytes
(e.g. `meshes\<0x18><0xC8><0x01>`), and the stock audit's "5
missing/unparseable" is the same phenomenon in its smaller set.
Cause: **ARMO records' first MODL field is a 4-byte form ID
pointing at an ARMA, not a path** (M12 finding); both tools read
MODL as a string for every base type. All 17 ARMO refs in the
set classify this way. **Real missing NIFs: 0. Real unparseable
NIFs: 0** (485 unique placed-ref NIFs all found in the archives
and parsed). No asset-compatibility gap exists here; the engine
itself resolves ARMO→ARMA correctly and never reads that field
as a path. Any future audit should skip ARMO in MODL-string
collection.

## 1.5 What each failure class actually is (named, Riverwood)

- **ExtractEmpty (21 unique NIFs) = harvest/FX phantoms, by
  design.** FloraMountainFlower01/02 (all colours), Flora
  Cabbage/Leek/PotatoPlant/Thistle, Nirnroot, HangingElvesEar/
  FrostMirriam, mushroom overlays on pine logs/stumps, salmon
  FX, SnowberryWreath: their bhk bodies are activation volumes
  on filtered layers. Correctly non-colliding in Skyrim too.
- **NoBhk exteriors = vegetation and decals, by design.** 322
  TREE refs are shrubs/saplings/ferns/vines with no collision
  object in the game data (the 68 blocking TREE refs are the
  pine trunks — capsule layer 9). The (5,−12) cell's 32
  non-blocking gameplay refs are 17 ivy wall decals, hay
  scatter/mounds, weapon racks, and doors — no structural gap.
- **NoBhk interiors = flat decor, by design.** Pelts (floor/
  hanging), CandleHornWall01 (×11 in the inn — wall-mounted),
  hay scatter, weapon-rack end caps and trigger volumes,
  BlackPlane01 markers, FX glow planes. The Trader's entire
  20-ref non-blocking list is doors + this decor class: **the
  Trader has no furniture collision gap.**
- **The genuine walk-through set is small and named:**
  1. **MQ203_EsbernTable** (STAT 0x00036366, inn secret room) —
     `Furniture\MQ203_EsbernTable.nif` has **no bhk at all**:
     a full table the player walks through. (In Skyrim this
     NIF likewise has no collision object — the game's
     character controller + the room's other geometry mask it;
     flagged as data-faithful but player-visible.)
  2. **MeadBarrel01 ×5** (inn) — FloorOnly: the barrel's mesh
     gives a standable top but **no side blocking** (its shapes
     sit on a non-obstacle layer), so the player walks through
     the inn's mead barrels sideways. Church §2's hull-top
     issue in mesh form.
  3. **WeaponRackMid ACTI ×6 inn + ×3 exterior (persistent)**
     — FloorOnly rack boards; minor.
  4. **RifRmSmSecretCabinetPanel01** (inn secret door) —
     FloorOnly; door handling is the plane test's job, noted
     for completeness.
  5. **All small clutter everywhere** (759 ConvertNone refs):
     bottles, plates, books, food, weapons on tables — ghost
     geometry you can stand in. Skyrim pushes these as dynamic
     bodies; a faithful fix is a physics feature, not a data
     fix (register item, §1.6).

## 1.6 Item A conclusions

- Church's coverage fractions are **confirmed** (two exact
  numerator matches; exteriors within noise of set definition).
- The collision *data* foundation needs no repair: 0 missing,
  0 unparseable, full bhk family coverage, and the
  architecture/furniture blocking rate is 84–95%.
- Ranked collision gaps by gameplay impact (data side only;
  movement-model gaps are Church's register and stand):
  1. Clutter-class ghosts (ConvertNone, 759 refs) — the
     largest *count* of walk-through geometry; faithful fix =
     dynamic-body treatment or an OBND/visual fallback for
     STATIC-base refs only, a design decision for Dylan.
  2. FloorOnly statics (MeadBarrel01 class, 20 refs) — standable
     but not blocking; smallest faithful step is per-class
     review of layer assignment in conversion (their mesh
     triangles exist; only the obstacle half is empty).
  3. NoBhk furniture singleton (Esbern table) — one NIF; any
     fix is an engine-side fallback (OBND box), not data.
  4. ExtractEmpty/NoBhk vegetation & decor — **not gaps**;
     recorded so they are never "fixed" by mistake.

---

# SECTION 2 — Item B: guard appearance completion SPEC

Status: **spec only — no code changed.** Everything below is
measured from Skyrim.esm this session (probes cited in the
header). C12 (dc97622) assembles the five guards' heads from
their donors' PNAM parts; this section specifies what remains
to make them *visually* complete as Skyrim renders them, per
Dylan's correction #3: assembled geometry ≠ complete guards.

## 2.1 Where the appearance data lives (measured)

The five placed guards carry **no appearance fields at all** —
no PNAM, NAM9, NAMA, TINI/TINC/TINV, HCLF, FTST (field lists in
`guard_completion_out.txt`). Their records carry only template/
identity data (TPLT, RNAM, DOFT on the Imperials, NAM6/NAM7,
QNAM = all-zero bytes). **Every appearance field lives on the
donor** — the LVLN entry C12's `pick_leveled_npc` already
selects deterministically:

| Guard | Donor (picked) | HCLF → CLFM CNAM rgb | FTST → TXST (TX04 detail) | QNAM (3×f32) | Tint layers | NAMA presets |
|---|---|---|---|---|---|---|
| Imperial01 0x000274ab | EncGuardImperialM08 0x000aa913 | HairColor09DarkBrown (39,38,35) | 0x0007325a Rough02 | (0.718, 0.612, 0.569) | 9 | [13, −1, 11, 5] |
| Imperial03 0x000274ad | EncGuardImperialM05 0x000aa8fc | HairColor13BrightGrey (90,95,105) | 0x000d071e Age40Rough | (0.510, 0.428, 0.357) | 8 | [18, −1, 11, 9] |
| Sons01 0x000274ae | EncGuardSonsM04 0x000aa936 | HairColor06Auburn (48,35,33) | 0x000d071d Age40 | (0.510, 0.428, 0.357) | 23 | [9, −1, 18, 5] |
| Sons02 0x000274af | EncGuardSonsF01 0x000aa922 | HairColor06Auburn (48,35,33) | 0x0003b522 FemaleNord (BlankDetailmap) | (0.726, 0.702, 0.667) | 24 | [4, −1, 20, 5] |
| Sons03 0x000274b0 | EncGuardSonsM01 0x000aa932 | HairColor03BrightBlond (81,77,57) | 0x00073259 Rough01 | (0.777, 0.690, 0.659) | 14 | [14, −1, 17, 15] |

Field formats, measured on all five donors + Delphine/Orgnar
controls (identical structure — the assembled guards are
missing a standard block, not a special one):

- **NAM9** = 76 B = 19×f32: **18 morph weights** (range −1..1)
  + a constant f32::MAX tail (index 18, every record measured,
  including both controls).
- **NAMA** = 16 B = 4×i32 preset indices; index 1 is −1
  (unset) on every record measured.
- **Tint layers** = repeated (TINI u16 layer index, TINC
  4 B rgb+0, TINV u32 **percent** 0–100, TIAS u16) groups.
  TINV is an integer percent, not a float — read as f32 it
  decodes to denormals (100 → 1.4e-43); as u32 the values are
  clean percents (100/69/50/47/42/38/19/0…). TINI indexes
  **NordRace's tint list**: the RACE record carries 67
  TINI/TINT layer definitions (+ TINP 60, TIND 34, and 1,065
  TINC/TINV/TIRS preset entries). Layer 1 at 100% with the
  donor's skin rgb is the base skin tone on the male donors;
  the female donor's list starts at index 24.
- **HCLF** → CLFM record; **CNAM** = 4 B (rgb + unused 0),
  FNAM = 1 (colour applies). Hair colour is a flat authored
  rgb per donor (table above).
- **FTST** → TXST head texture set. All five donor TXSTs share
  TX00 diffuse (`Male/FemaleHead.dds`), TX01 `_msn`, TX03
  `_sk`, TX07 `_S`; they differ **only in TX04 detail**:
  MaleHeadDetail_Rough02 / _Age40Rough / _Age40 / BlankDetailmap
  (female) / _Rough01. FTST is **not read anywhere in the app
  today** (grep: zero hits in npc.rs/cell.rs).
- **QNAM** = 3×f32 "texture lighting" tint on the donor;
  the placed guards' own QNAM is 12 zero bytes — another field
  the spawn must take from the donor, not the placed record.

## 2.2 What Skyrim does with this data (application spec)

Skyrim's FaceGen **bakes** a per-NPC face at load: morphs
(NAM9+NAMA) deform the head-part geometry (targets in the
parts' `.tri` files), and tint layers are composited over the
FTST diffuse using the race's per-layer mask textures,
modulated by QNAM; hair parts are coloured by the HCLF colour.
For file-having NPCs the result ships as the FaceGen NIF +
generated facetint texture. Our assembled heads skip the bake;
completion = performing the equivalent steps at spawn, in this
dependency order:

1. **FTST texture-set substitution (smallest, do first).**
   When spawning the assembled head base (and only it), replace
   the NIF's own texture set with the donor's FTST TXST slots
   (TX00/01/03/04/07 measured in §2.1). The app already routes
   head-part textures through the NIF texture-set path; this is
   a per-NPC override at material build, keyed like the
   existing emittance override (§136 XEMI pattern). Visible
   effect: correct complexion detail map per guard (age/rough
   variants), female donor's blank detail.
2. **Hair colour.** Multiply the hair + beard parts' diffuse
   by the donor's CLFM CNAM rgb (linear-space conversion as
   with all colour data). Parts affected: the PNAM hair/beard
   NIFs C12 already assembles (incl. HNAM hairlines/beard
   extras). Eyebrows in Skyrim take the hair colour too —
   include brow parts. No new geometry; one material tint per
   part, donor-keyed.
3. **Skin tint compositing.** Composite the donor's tint
   layers over the head base's TX00 diffuse: for each layer,
   mask = NordRace TINT definition for TINI index (mask
   texture path lives in the race's tint block — TINM/TINP
   subrecords), colour = TINC rgb, strength = TINV percent;
   then multiply by QNAM. Implement as a one-time CPU texture
   bake per guard at spawn (5 guards, head-diffuse-sized —
   bounded, cacheable in the existing disk-cache pattern), NOT
   a shader change. Layers with TINV 0 or rgb (0,0,0) at
   opacity 0 are no-ops and skip. This is the step that makes
   Sons01's 23-layer war-paint/scar tinting and each donor's
   skin tone appear; without it all five heads share the base
   texture's default tone.
4. **Morphs (the large item — its own slice).** NAM9's 18
   weights + NAMA's preset indices deform the head base and
   parts. Geometry source is in Dylan's archives: **569 `.tri`
   files** in the Meshes BSAs, including `malehead.tri` /
   `femalehead.tri` (+ `chargen`/`races` variants) beside the
   head NIFs and per-part `.tri` for beards/brows/masks (the
   scar part included). Requires: a `.tri` reader (morph names
   + per-vertex deltas), the NAM9-index→morph-name mapping
   (the 18 weights follow the head `.tri`'s morph order —
   to be proven against the file, not assumed), NAMA preset
   resolution (presets are named morphs in the chargen `.tri`
   set), and applying blended deltas to the skinned head
   vertices BEFORE the defect-1 binding (positions change;
   normals recomputed by the existing smooth-normal path).
   Until this lands, assembled heads have the base's default
   face shape — the documented C12 limit, now with its data
   source proven present.

## 2.3 Outfits — the Sons' missing DOFT, traced end to end

Measured chain (every link's DOFT status):

- Imperial01: own DOFT → OTFT **0x000d33c6** (GuardWhiterun
  Outfit → LVLI OutfitListGuardWhiterun: Whiterun cuirass,
  Stormcloak boots, Whiterun shield, hold-guard helmets).
  Template GuardWhiterunImperialTemplate carries the same
  0x000d33c6. LvlGuardImperial: none. LVLN entries: DOFT →
  **0x000267ef** (GuardImperialOutfit → OutfitListGuard
  Imperial → OutfitListSoldierImperial) — also the DOFT of the
  entries' own template EncGuardImperialTemplate.
- Sons01/02/03: own DOFT **none** → LvlGuardSons **none** →
  LVLN LCharGuardSons (no DOFT concept) → **all 9 entries
  carry DOFT → OTFT 0x000274b1** (GuardSonsOutfit → LVLI
  OutfitListGuardSons → ArmorStormcloakSet +
  ArmorStormcloakSetHelmetFullFace). The entries' template
  EncGuardSonsTemplate carries the same 0x000274b1.

Why ours yields nothing: `resolve_outfit` (npc.rs:828ff) takes
the NPC's own DOFT, else the first DOFT walking the TPLT chain
— the walk reaches the LVLN and stops (an LVLN is not an NPC_
with a DOFT), never consulting the picked entry. C12's
appearance path *does* pick the entry (`pick_leveled_npc`,
same deterministic hash) but outfit resolution doesn't reuse
it.

**Fix shape (no data ambiguity for the Sons):** when the
TPLT-chain DOFT search fails AND the resolver picked an
appearance donor from an LVLN, take **the donor's DOFT**
(0x000274b1 for all three Sons — every entry agrees, so the
pick doesn't even matter for the outfit). Feed it through the
existing OTFT→LVLI resolution (`resolve_outfit_lvli`) unchanged.
The Sons then wear the Stormcloak set + full-face helmet,
exactly the authored data.

**Imperial precedence — OPEN, do not guess:** the placed
Imperials have a chain DOFT (0x000d33c6, Whiterun kit) AND an
entry DOFT (0x000267ef, Imperial kit), and the two kits are
visually distinct. Which one Skyrim spawns turns on the ACBS
template-flags word (offset 18, measured: placed guards
0x0FDB, LvlGuard* 0x1FDB, entries 0x0F3E) — specifically
whether its "use inventory from template" bit is set on the
placed records. Our current behaviour uses the chain DOFT.
The Sons fix above is safe under either reading (no competing
DOFT exists), but **Imperial behaviour must not be changed
until the template-flag semantics are pinned from a primary
reference** — that verification is Church's remit (Skyrim
accuracy) and is a named follow-up, not part of the Sons fix.

## 2.4 The Sons' is_creature misclassification

Mechanism (source-verified): `cell.rs:1161` computes
`PlacedObject.is_creature` from `npc_is_creature(plugin,
base_id)` (npc.rs:887), which reads the NPC's **own race only**,
while `resolve_npc` (npc.rs:933ff) computes personhood
donor-aware. The disagreement set is exactly **Sons01 and
Sons02**: their own RNAM is FoxRace (0x00109c7c, FaceGen flag
clear), so the primitive calls them creatures while the
resolver spawns them as people. Sons03 is *not* misclassified
— its own RNAM is DefaultRace (0x00000019, flag set), so both
paths already agree on it; it is the control case, not a third
victim.

Where it bites (consumers, grep-verified; Sons01/02 only):
- `dialogue.rs:601` — a creature with no registered dialogue
  is excluded from the talkable path: Sons01/02 can fail the
  talk prompt even though they now spawn as people. (Generic
  guard dialogue makes this partial, not absolute — but the
  gate is wrong for them either way.)
- `scene.rs:3406` — interior doll light is skipped for
  creatures (`!exterior && !object.is_creature`): Sons01/02
  get no doll light where they spawn indoors.
- Spawning itself is unaffected (it keys off `actor_models`),
  which is why the guards render while misclassified.

**Fix shape:** keep `npc_is_creature` as the own-race
primitive (its tests, incl. npc.rs:2092 asserting the Sons
primitive is true, stay valid) and change the *caller*:
cell.rs should derive `is_creature` from the same donor-aware
resolution `resolve_npc` already performed for that actor
(expose the resolved personhood on the resolve result /
a donor-aware wrapper in npc.rs), so classification and
rendering can never disagree again. One caller change + the
wrapper; regression test = the C12 Sons01/02 ACHR fixtures
asserting `is_creature == false` after the fix (Sons03 already
false; chicken/wolf fixtures stay true).

## 2.5 Guard-completion work items, dependency order

1. **G1 — Donor appearance block plumbing** (npc.rs): extend
   the C12 donor resolution to also return the donor's HCLF,
   FTST, QNAM, NAM9, NAMA, and tint-layer list on
   `NpcModels` (parse-only; no rendering change). Everything
   below consumes this. Tests: the five donors' measured
   values from §2.1 asserted against the real ESM.
2. **G2 — Sons outfit fallback** (§2.3 fix shape; independent
   of G1's rendering consumers, needs only the donor pick):
   chain-DOFT failure → donor DOFT → existing LVLI resolution.
   Test: all three Sons resolve the Stormcloak set; Imperials
   byte-identical (precedence question untouched).
3. **G3 — is_creature caller fix** (§2.4): donor-aware
   classification at cell.rs:1161. Test: Sons01/02 ACHR
   fixtures flip to `is_creature == false`; Sons03 (already
   false via DefaultRace) and the creature set stay unchanged.
4. **G4 — FTST substitution + hair colour** (§2.2 steps 1–2):
   material-level, donor-keyed; screenshot-diffable on desktop.
5. **G5 — Skin tint compositing** (§2.2 step 3): race tint-mask
   resolution + CPU bake at spawn, disk-cached. Needs the
   NordRace tint-block parse (67 layer definitions).
6. **G6 — Morphs** (§2.2 step 4): `.tri` reader, NAM9/NAMA
   mapping proof, pre-bind vertex blending. Largest item;
   its own slice with its own handoff.
7. **Open verification (Church):** ACBS template-flags
   semantics → Imperial outfit precedence (§2.3). Blocks any
   Imperial outfit change; blocks nothing else.

Acceptance for the package: desktop screenshot A/B per guard
(G4/G5), phone check deferred to the post-experiment
acceptance build with everything else — geometry-only C12 is
what ships until then, and this spec does not change that
status.

*— Cortana, 2026-11-29. Handoff for Jarvis verification;
nothing here ships or changes without Dylan's word.*

---

## Addendum (2026-11-30) — facetint disk-tier fix LANDED `1adfae7`

Church's independent G5 verification (§189, item 4)
found the one defect in the close-out: the facetint
disk tier could never hit. diskcache's
`EntryType::Bake` contract fixed payloads at exactly
`BAKE_PAYLOAD_BYTES` (1024×1024×4 — the VTXT terrain
bake's size), so the 512×512 facetint composite was
refused by `write()` and rejected by read validation;
facetint.rs ignores the write result, so every session
silently re-composited. Rendered output was never
affected (the compositor is deterministic) — but the
close-out's "stored as a Bake entry" wording was
inaccurate until this fix.

**Fix (size-aware Bake validation, diskcache.rs):**
in both `write()` and `read_validated`, a Bake entry
now requires `levels == 1` and payload ==
`width × height × 4` at the entry's own dims
(`bake_payload_bytes`). Dims remain bounded by the
generic checks and the 128 MiB per-entry cap.
`BAKE_PAYLOAD_BYTES` stays as the VTXT bake's size
constant. VTXT bakes validate identically by
construction (1024², payload 1024²×4); no cache
version bump — an older binary reads a 512² entry as
a miss and re-composites, gracefully. facetint.rs
needed no change (its read expectation pins no dims);
§183 D2's bounded + complete-keying requirements were
already met in substance and are unchanged.

**Tests:** `bake_round_trips_at_facetint_and_terrain_sizes`
— a 512² bake writes → reads → byte-identical, and a
1024² bake round-trips unchanged;
`bake_write_refuses_payload_mismatched_to_dims` —
terrain payload under facetint dims and vice versa
refused, multi-level bake refused. Full lib suite on
the landing tree: 629 passed / 0 failed / 3 ignored
(includes the vtxt:: disk-cache bake tests).

From `1adfae7` the close-out's disk-tier wording is
accurate as written. The §189 eye-glint item (real
phenomenon, not a tint-math error) and the
not-yet-"visually complete" guard wording are
unaffected by this fix and stand as recorded.

*— Cortana, 2026-11-30.*

---

## Addendum (2026-11-30) — §193: dedicated Facetint entry type LANDED `1ffa2f6`

Dylan's decision on Report #12 (§193) superseded the
addendum above: Church's §189 item 4 offered either the
size-aware Bake validation (what `1adfae7` landed) or a
dedicated cache entry type, and Dylan picked the
dedicated type. `1ffa2f6` converts the fix:

- **`EntryType::Facetint`** (tag `0x03`) in diskcache.rs,
  with its own format version
  (`FACETINT_CACHE_FORMAT_VERSION = 1`), its own per-type
  stats counters, C0 log token, and startup-sweep
  versioning — the full per-type treatment Texture and
  Bake already had. The size-aware rule moved to the new
  type unchanged: single-level RGBA8, payload ==
  `width × height × 4` at the entry's own dims, and the
  rev2 §2.11.4 texture-version coupling applies (the
  composite is built from decoded mask textures, so a
  decoder change invalidates facetints as it does bakes).
  The composite's content remains keyed by facetint.rs's
  own model version inside the key bytes.
- **`EntryType::Bake` reverted** to the exact
  pre-`1adfae7` contract (write: payload ==
  `BAKE_PAYLOAD_BYTES`; read: also pins 1024×1024 dims
  and `levels == 1`). C1 and all VTXT terrain-cache
  behaviour are unchanged — the vtxt:: disk-cache tests
  are the regression net and pass (below).
- **facetint.rs** reads/writes Facetint entries (both
  call sites + the module doc). Compatibility: facetint
  entries could not be stored at all before `1adfae7`;
  a Bake-typed 512² entry written by a desktop run of
  `1adfae7` now reads as a type-mismatch miss, is
  deleted by the read path, and re-composites —
  self-healing, no migration. The close-out's disk-tier
  wording should now read "stored as a Facetint entry".

**Tests:** `facetint_round_trips_and_bake_stays_terrain_only`
(the `1adfae7` round-trip carried over: 512² write →
read → byte-identical, now under Facetint; the 1024²
terrain bake round-trips unchanged; a 512² payload
written as Bake is refused — the separation is pinned),
`facetint_write_refuses_payload_mismatched_to_dims`
(both directions + multi-level refused),
`facetint_entries_swept_on_facetint_version_bump`
(sweep deletes on a Facetint version bump, keeps on
same-version reopen); the C0 split-counter invariant
now sums all three types. Scoped suites on the landing
tree: diskcache:: **35/35**, facetint:: **4/4** (incl.
the G5 end-to-end bake through the real cache),
vtxt:: **7/7**. Disclosure: no fresh full-suite number
backs this commit — the shared target dir's collapse
(119 GB of stale outputs, single-digit MB/s I/O) ate
two 30-minute lock windows and OOM-killed a link
before Jarvis's `cargo clean -p dovah-app` remediation;
the three scoped suites cover the change's whole blast
radius (diskcache, facetint, and vtxt are the only
consumers of the changed items).

The §189 eye-glint item and the not-yet-"visually
complete" guard wording remain open and unaffected,
per Dylan's §193 direction (blue-body and eye-glint
stay undiagnosed).

*— Cortana, 2026-11-30.*

---

## Addendum — G6 fit verdict: PROVEN NEGATIVE at the stated tolerance (2026-11-30)

The one missing input landed. `g6_dump_head` built
under the lock (17m 10s; the link is disk-bound at
~6 MB/s write, linker peak RSS ~2.5 GB — the earlier
SIGTERM was this same link under contention, not a
hang) and the binary was freshness-verified per the
§210 rule before running (mtime seconds old, md5
`809fb8c6e04c1c0ee3688d54fb15117d`, single artifact,
no stale sibling). Run: exit 0 in ~2 s, 191 .bin
dumps under work-m12/g6/ covering malehead,
femalehead, and all seven FaceGen controls
(raw/bind/idx/rawnorm per shape). Logs:
work-m12/g6_build.log, g6_run.log, g6_fit_out.txt.

One probe-script fix before the fit could run: the
male base shape in malehead.nif is named
"MaleHeadIMF", not "MaleHead" — g6_fit.py's
hardcoded diagnostic path updated to the real dump
name (fit math and tolerance untouched).

Input sanity: the female chargen .tri base is
byte-for-byte the female base head's raw geometry
(max diff 0.000003 u). The male chargen .tri base
differs from MaleHeadIMF raw by up to 0.0552 u — a
real input discrepancy, noted, but far too small to
explain the residuals below.

**Verdict — the hypothesis is REFUTED at the
tolerance stated in advance** (PASS = every control
RMS ≤ 0.02 u, max ≤ 0.15 u, winner ≥ 5× runner-up):

- Best variant: sign model S2 (|w|·D[dir]), NAMA
  index base 0, race morph on. Global RMS 0.16690;
  runner-up 0.21093 → margin **1.3×** (needed 5×).
- Per-control residuals under the best variant:
  Orgnar RMS 0.255 / max 1.133; donor_aa913 0.199 /
  0.871; donor_aa936 0.193 / 0.697; donor_aa8fc
  0.161 / 0.697; donor_aa932 0.128 / 0.436;
  donor_aa922 0.090 / 0.446; Delphine 0.085 / 0.361.
  Every control fails RMS (needed ≤ 0.02) and max
  (needed ≤ 0.15) by wide margins.
- The winning assignment is degenerate (NAM9[1] and
  [2] both → LipMove axis; [15]/[16]/[17] collapse
  onto Overbite/BrowForward) — the descent is
  absorbing structure the model lacks, not
  recovering a true permutation.

So: shipped FaceGen head ≠ chargen .tri base +
race morph + NAMA type morphs + NAM9-weighted axis
morphs under any single global assignment/sign/
index-base variant tried. The dump→observed-delta
path is trustworthy (vertex counts exact; female
base identity exact), so the gap is in the morph
model itself — candidates for a future slice (NOT
proven, NOT blended): per-part .tri sources beyond
the head file, additional baked preset morphs, or
a different NAM9 weight transform. Tolerance was
not loosened after seeing the numbers. No
implementation follows from a negative; the
morphs.rs threading stays unbuilt until a model
passes. Stopping here per dispatch.

*— Cortana, 2026-11-30.*
