# Skeleton casing audit + icewraith/witchlight rig investigation (§163 Decision 4, Church)

**Status: RESEARCH — read-only audit. No engine code changed.**
Tasking: Dylan's §163 Decision 4 — (A) audit bone-name casing
collisions across the entire relevant corpus and verdict the
rule "exact match first, case-insensitive fallback only where
unambiguous"; (B) investigate how icewraith and witchlight are
actually bound/animated, without assuming humanoid skeleton
semantics.

Method: one untracked probe,
`crates/dovah-app/examples/church_casing_rigs_probe.rs`
(modes `census` / `skelfail` / `rigs` / `tree`; disclosed,
stays untracked), run against the shipped data in
`test-data/`. Raw outputs:
`~/workspace/church-audit-scratch/{census,skelfail,rigs,rigs-chicken,tree}.txt`.
Corpus: `Skyrim_-_Animations.bsa` (all 307 `skeleton.hkx`
files), `Skyrim_-_Meshes0.bsa` + `Skyrim_-_Meshes1.bsa` (all
4,219 NIFs under `meshes\actors\`). In Skyrim SE the DLC actor
content ships inside these base BSAs — the dlc01/dlc02
families are present and counted. Verification levels are
labelled per claim.

---

## PART A — The casing audit

### A.0 Corpus counts (MEASURED)

- Skeleton side: 307 files named `skeleton.hkx`; **305 contain
  hkaSkeleton objects** (350 objects, 4,886 bone entries,
  3,313 distinct lower-case keys). The 2 exceptions are named
  in A.5 — they contain no bones at all.
- Mesh side: 4,219 actor NIFs, **0 parse failures**, 4,052
  skinned; 22,894 skin-palette name entries; 35,478 node-name
  entries.

### A.1 Within-set ambiguity — the load-bearing test (MEASURED, zero)

A case-insensitive fallback can only be ambiguous if a single
resolution target contains two distinct names that differ only
by case. Tested on every set that can serve as a target or a
query:

- **Within any one hkaSkeleton object** (350 objects):
  **0** case-collision keys.
- **Within any one skeleton FILE's union** of its skeleton
  objects (main + ragdoll in one name map): **0**.
- **Within any one NIF's node set** (4,219 NIFs): **0**.
- **Within any one NIF's palette set**: **0**.

### A.2 Casing variants exist — but only ACROSS families (MEASURED)

Grouping each name universe by lower-case key, the keys with
more than one spelling are few, and in every case the variant
spellings live in *different* families whose own skeleton and
rig agree with each other:

- Skeleton bones: **9 multi-spelling keys** of 3,313 —
  `Base01`/`base01`, `Glow01`, `Glow02` (prop skeletons), and
  the `NPC L/R ForeArm` vs `Forearm`, `UpperArm` vs `Upperarm`
  (+ ragdoll twins) split between the dlc02\hmdaedra skeleton
  (ForeArm/UpperArm) and most others (Forearm/Upperarm).
- NIF palettes: **16 multi-spelling keys** of 1,753 —
  `Bone01`…`Bone12` vs `bone01`… (dlc02\benthiclurker's
  lower-case set against everyone else's), plus the same NPC
  arm splits. In each family the palette spelling **exactly
  matches its own skeleton's spelling** (e.g. hmdaedra's
  palette carries `NPC L ForeArm`, its skeleton carries
  `NPC L ForeArm` — exact hit, no fallback involved).
- NIF nodes: **21 multi-spelling keys** of 6,526 — the palette
  set plus `LagBone`/`lagBone`, `Neck1`/`neck1` (an icewraith
  FX NIF), and the root-node name `Skeleton.nif`/`skeleton.nif`.

### A.3 The exercised resolution path (MEASURED)

Pairing every skinned actor NIF with its family folder's
skeleton file(s) and resolving all 22,894 palette names:

| Outcome | Count |
|---|---|
| Exact match | 9,215 |
| Case-insensitive, unique candidate | **7** |
| Case-insensitive, AMBIGUOUS | **0** |
| No match | 13,672 |

The 7 CI-unique resolutions are exactly EDI's four blocked
families — the fallback's entire working set in the corpus:

| NIF | Palette name | Skeleton file | Unique CI hit |
|---|---|---|---|
| actors\ambient\chicken\…\chicken.nif | `HEAD` | ambient\chicken\…\skeleton.hkx (33 bones) | `Head` |
| actors\atronachstorm\…\atronachstorm.nif | `HEAD` | atronachstorm\…\skeleton.hkx (33) | `Head` |
| actors\atronachstorm\…\fxatronachstormskinlightning.nif | `HEAD` | same | `Head` |
| actors\skeever\…\skeever.nif | `HEAD` | skeever\…\skeleton.hkx (68) | `Head` |
| actors\skeever\skeeverstatic.nif | `HEAD` | same | `Head` |
| actors\cow\…\highlandcow.nif | `SPINE1` | cow\…\skeleton.hkx (44) | `Spine1` |
| actors\cow\…\highlandcow.nif | `SPINE2` | same | `Spine2` |

Corroboration: the chicken family's 21 clips carry 33
transform tracks (20 of 21 files) with identity bindings
against its 33-bone skeleton — the rig is otherwise perfectly
consistent; `HEAD` is a lone authoring inconsistency.

The 13,672 no-matches decompose honestly: **13,520** sat in
folders the folder-pairing could not assign a skeleton file
to (FaceGen heads alone: 8,807 — they pair with the character
skeleton in a different folder; hair sets; DLC top-level
folders) — a pairing-scope artifact, not a resolution result.
**152** were genuine superset-rig names in paired families
(Part B's subject: icewraith 33, dlc02\benthiclurker 22,
wisp 20, dwarvensteamcenturion 13, draugr 12, dragonpriest 8,
witchlight 5, others ≤5). None of the 152 is a casing case.

### A.4 VERDICT — Part A

**PROVEN (over the parsed corpus): the rule "exact match
first, else a unique case-insensitive match" is unambiguous.**
The proof does not rest on the folder pairing in A.3:
ambiguity requires two same-lowercase names inside one
resolution target, and A.1 measures that no such pair exists
in any of the 350 skeletons, any per-file union, or any query
set. A.3 confirms the exercised path: 9,215 exact, 7 CI-unique,
0 ambiguous. Dylan's conditions are satisfiable as stated —
exact priority is preserved (the fallback fires only on exact
miss), and "only where unambiguous" is a check the data shows
will never trigger a refusal on casing grounds in this corpus.

Scope notes, stated plainly:

- The verdict covers the 305 skeleton-bearing files. The 2
  remaining files (A.5) contain no bone names and cannot be
  resolution targets.
- Armour/clothing/weapon NIFs (outside `meshes\actors\`) were
  not enumerated as queries; they resolve against the
  character skeleton, which A.1 covers — by the A.1 argument
  the fallback is unambiguous against it regardless of the
  query set. Their *match rate* is a different question, not
  asked here.
- This verdict is about name resolution only. It does not
  validate any family's bind reconstruction (EDI's §160
  numbers stand as his), and it does not touch the two
  disjoint-rig families — which turn out not to be a naming
  problem at all (Part B).

### A.5 The two files with no skeleton (MEASURED)

`meshes/actors/draugr/characters/draugr_skeleton.hkx` and
`meshes/actors/draugr/characterskeleton/draugr_skeleton.hkx`
are **Havok behaviour character files wearing a skeleton
filename**: their object classes are hkRootLevelContainer,
hkbCharacterData, hkbCharacterStringData,
hkbMirroredSkeletonInfo, hkbVariableValueSet — no hkaSkeleton.
(Their hkbMirroredSkeletonInfo carries mirror-pair name data
for the behaviour system; it is not a skin-resolution target
and was excluded by construction, stated here for
completeness.)

---

## PART B — Icewraith and witchlight: the two-layer rig

### B.0 The general architecture (IDENTIFIED, three rigs measured)

Skyrim actor rigs are **two-layer**, and skeleton.hkx is only
the top layer:

1. **Havok layer.** `skeleton.hkx` + animation clips. Every
   clip's binding names its skeleton by root-bone name
   (`originalSkeletonName = "NPC Root [Root]"`) and carries an
   **empty** track→bone map — the identity convention: track i
   drives bone i. In all three rigs examined, clip transform
   track counts equal the skeleton's bone count exactly.
2. **NIF layer.** `skeleton.nif` (in Meshes) is the operative
   scene-graph rig, and it is a **superset**: it contains every
   Havok bone by name, plus follower bones that no clip
   references. The followers are driven by
   **`BSLagBoneController`** blocks in skeleton.nif — and the
   count matches exactly in 3 of 3 rigs: icewraith **11
   controllers = 11 follower bones**, witchlight **1 = 1**,
   wisp **20 = 20** (its `Wisp LagBone`, Torso Wrap2–4, Neck
   Scarf2–3, Leg Wrap2–4 ×2, Hand Wrap1–2 ×2, Sleeve Wrap1–2
   ×2 — all present in wisp.nif palettes, all absent from
   wisp's 52-bone skeleton.hkx, whose clips carry exactly 52
   tracks).

The wisp is the control case: EDI *validated* it (§160)
because his representative palettes happened to stay inside
the Havok layer — but the same superset structure is there.
Icewraith and witchlight are not anomalies; they are the
families where the *body mesh itself* hangs on the follower
layer. §160's "genuinely disjoint rig" is therefore corrected:
the rigs are **layered**, not disjoint.

### B.1 Icewraith — MECHANISM IDENTIFIED

Evidence (all MEASURED from the shipped files):

- `actors\icewraith\character assets\skeleton.hkx`, object 0
  "NPC Root [Root]": **19 bones** — root, `IW Head`, 14 barbs
  (`IW Barb 01..07 L/R`), `IW Jaw`, `MagicEffectsNode`,
  `NPC Head MagicNode [Hmag]`. (Object 1 is the 15-bone
  ragdoll skeleton.)
- All **16 clips** in `actors\icewraith\animations\` bind
  `originalSkeletonName = "NPC Root [Root]"`, empty track map,
  **exactly 19 transform tracks, 0 float tracks** (idle.hkx:
  101 frames / 3.333 s). The Havok layer animates head, barbs
  and jaw — and nothing else.
- The body meshes (`icewraith.nif`, `icewraithsmokefins.nif`,
  `magicanomaly.nif`) skin to a **27-bone palette**: the 16
  Havok-named bones that are in the palette (Head, 14 barbs,
  Jaw) **plus `IW Seg01..11`**, which exist under no casing in
  skeleton.hkx.
- `actors\icewraith\character assets\skeleton.nif` (33 NiNodes)
  contains all 27 palette bones. Parent chains measured:
  `NPC Root → IW Head → IW Seg01 → IW Seg02 → … → IW Seg11` —
  a serial chain under the Havok-animated head; `IW Jaw` also
  hangs under `IW Head`. The file carries **11
  BSLagBoneController blocks** — one per segment.
- The mesh file's own NIF controllers do not drive bones: its
  NiControllerManager sequences (`SkinFadeIn/There/FadeOut/
  Gone`) target only the `IceWraith` shape (material fade).

**Verdict: IDENTIFIED.** The icewraith is Havok-animated at
the head (19 tracks by name/identity), and its serpentine body
is a lag-bone chain: eleven segments parented in series under
the head, each driven by a BSLagBoneController (the engine's
procedural spring-follow), which is what produces the trailing
undulation. No clip, binding, or NIF controller names a Seg
bone as an animation target — by elimination and by the exact
11 = 11 controller count, the lag controllers are the driver.

### B.2 Witchlight — MECHANISM IDENTIFIED

- `actors\witchlight\character assets\skeleton.hkx`: **2
  bones** — `NPC Root [Root]`, `Witchlight Body`. All **7
  clips** bind the same root name, empty track map, **exactly
  2 transform tracks** (mt_idle: 181 frames / 6.0 s). The
  Havok layer is complete and self-consistent — for those two
  bones.
- The body mesh `witchlight.nif` skins **100% to
  `Witchlight Body Lag`** — a name in no skeleton.hkx.
- `actors\witchlight\character assets\skeleton.nif` (7
  NiNodes) chain, measured: `NPC Root [Root] → Witchlight Body
  → Witchlight Body Lag`, and the file carries exactly **1
  BSLagBoneController**.

**Verdict: IDENTIFIED.** The witchlight's visible body hangs
one node below the Havok layer: clips drive root + body, and
the mesh rides the lag-bone child, whose spring-follow of its
parent produces the trailing bob. It is the icewraith
architecture reduced to a single segment. Cross-evidence that
`Witchlight Body Lag` is a genuine shared rig node, not a
typo: Dawnguard's `dlcsoulcairnwisparmoraddon.nif` also skins
to it.

Side observation (not a verdict): `witchlightmesh.nif` and
Dawnguard's `dlcsoulcairnwisp.nif` skin to an internal
`Bone01..04` mini-rig carried in the mesh NIF itself — a third
pattern (self-contained FX bodies), noted for completeness.

### B.3 What this means for the engine (recommendation, not implementation)

- §149/§160's gate "palette ⊆ skeleton.hkx" is stricter than
  the game's own binding rule. The game's rule, as measured:
  **palette ⊆ skeleton.nif node names; clips drive the subset
  they name; BSLagBoneController bones follow procedurally.**
  Family validation should pair palettes against skeleton.nif
  (icewraith: 27/27, witchlight: 1/1, wisp: full), with lag
  bones treated as followers — bind-pose-local rigid follow is
  the faithful static approximation; true spring lag is a
  separate fidelity slice.
- The casing rule (Part A) and this finding are independent:
  adopting both unblocks all six §160 families — four by the
  CI fallback, two by the corrected pairing rule.

### B.4 What is NOT claimed

- The BSLagBoneController's **parameters** (spring constants,
  per-bone settings) were not field-decoded in this audit; the
  mechanism is identified by class, topology, and exact count
  match, not by a decoded dynamics model. Reproducing the
  *feel* of the lag is future work against those fields.
- No claim about how the game's behaviour graphs (hkb) select
  or blend these actors' clips — the binding evidence above is
  at the clip/binding level, which is what name resolution
  consumes.
- Track-count equality was verified for every clip in the
  three examined folders (icewraith 16/16, witchlight 7/7,
  wisp 43/43), not corpus-wide.
- Nothing here is phone-verified or engine-implemented; this
  is a data audit. Verification level throughout: MEASURED
  from shipped files, except B.3, which is recommendation.
