# HKX spline decode — EDI follow-on handoff (2026-11-29)

Follow-on to §137.2 / `docs/riverwood-animation-edi-handoff-draft.md`.
Scope: the three blockers on the dynamic spline decode in
`crates/dovah-hkx`. All findings are from Dylan's own game data
(1,858 character clips re-extracted from `Skyrim_-_Animations.bsa`)
plus the crate's skeleton ground truth. No Havok SDK material, no
GPL implementations were used or consulted.

`dynamic_tracks_evaluated` remains **false** for every clip with
dynamic chunks. Nothing in this session meets the flip bar
(bone-length self-check over a full clip on decoded dynamic
tracks), and nothing below should be read as claiming it does.

## What was PROVEN and landed (this commit)

### The per-track static-record grammar — blocker 3's static half, solved

A block is an interleaved stream in track order: each track
contributes an optional **static record**, then its optional
dynamic chunk(s). The static record grammar is fully identified:

- Header word = `[0x45, b1, b2, 0x00]` (byte 0 is 0x45 in all
  185,823 words measured — a constant, not a mask).
- `b1` bits 0–2 = static translation channel mask (x, y, z). The
  record stores one f32 per set bit, in x/y/z order: the track's
  constant translation components for the block. Unstored channels
  take the skeleton reference value.
- `b1` bits 4–6 = dynamic rotation component mask (three bits —
  consistent with smallest-three quaternion storage). Bits 3 and
  7 are never set in any 99-track clip in the corpus. A track with
  any of bits 3–7 set carries chunk data and ends the leading
  static prefix.
- If `b2 != 0` and the track has no dynamic rotation bits, the
  record ends with an 8-byte rotation group: a 5-byte packed group
  plus 3 zero padding bytes (padding verified zero in every
  record checked). The group's field layout is NOT proven; the
  bytes are exposed raw and never interpreted.
- `b1` is constant per (clip, track) across blocks (15,668 vs 73
  cases); `b2` varies per block. Working semantics: `b1` = the
  track's channel storage classes for the clip; `b2` = per-block
  rotation-data selector (0 = rotation is the reference, nothing
  stored).

Evidence:

- `altar_leftidle.hkx` block 0: tracks 0–40 parse to exactly 496
  record bytes, ending exactly at the first chunk (offset 896).
  Every ordinary locked bone's stored components equal its
  skeleton reference components (thigh −6.615, calf 35.595, foot
  27.95, skirt chains, spine, arms, hands — 41 tracks hand-verified
  and now asserted in tests).
- The 20-byte "preamble" of mt_idle / mt_walkforward is exactly
  the records of tracks 1–3 (helper bones: −2.0; −0.693, −2.0;
  −1.386, −2.0 = their nonzero reference translation components).
  The prefix ends at offset 420 in both clips, where track 4
  (COM, `b1 = 0x50`) begins its chunk. This also refutes the
  earlier rule variant "rotation group iff `b2 != 0`": COM's
  record is empty despite `b2 = 0xF0`.
- `bed_leftsleep.hkx` block 0 is fully static: all 99 records end
  exactly at the float-track section (offset 1756). Deviations
  from reference are confined to the unlocked COM, the
  clip-driven AnimObject/Camera anchors, and Pauldron armor bones
  (≤ ~0.5) — all now documented in the test.
- Corpus: 52 fully-static blocks (no dynamic bits, no chunk
  markers) all parse to exactly their float-section offset under
  this grammar; no other rule variant tried does.
- `camerabob.hkx` (3 tracks): body is exactly two f32s = the two
  tracks' single stored T.z values (120.5, 120.5).

Landed as `crates/dovah-hkx/src/staticrec.rs`
(`parse_leading_static_records`) + `tests/staticrec.rs` (3 tests:
altar byte-exactness + self-checks, walk/idle prefix, bed_leftsleep
full-block self-check across all 99 tracks). The parser covers the
leading static prefix only; records behind a dynamic track's chunk
await the chunk-size model. `cargo test -p dovah-hkx`: all suites
pass (11 tests).

Corollary for assignment (blocker 3): chunk→track assignment is
now structural — the stream is in track order, a track's chunk
follows its record, and the header bytes say which tracks are
dynamic. What remains is chunk *sizes* (below), not assignment
per se.

## Blocker 1 — type-3 chunk grammar: knot side cracked, payload size modeled

- Type-3 marker = `(3 << 16) | low`; knot ramp = `low + 3` bytes:
  a knot vector with first AND last knots tripled and interior
  knots often tripled (piecewise-Bézier-like), non-decreasing,
  ending at the block's last frame. Decisive specimen:
  `male/mt_idlehhleftenter.hkx` block 0, ramp
  [0,0,0, 26,50,50,70,113,121,140,161,161,161, 175,175,175] for a
  176-frame block. Small clips tile exactly with per-track type-3
  chunks in track order (weaponadjustment: 7 tracks = 7 chunks,
  sizes 60/84 by `popcount(b1)`).
- Payload size model (fits ~all measured (low, payload) pairs in
  walk/idle): payload = 5×(low+2) + 1 + alignment pad + 4s, with
  payload % 2 == (low+1) % 2 (chunks are 2-byte aligned) and s a
  small non-negative integer of extra 4-byte units (unidentified
  content — static f32s appended per chunk is one hypothesis).
  Main data rate = (low+2) control points × 40 bits — the same
  40-bit rate as type-1. Outlier payloads are spans containing
  markers of still-unknown forms.
- Type-1 payload modal size is exactly (segments+2)×5 bytes
  (16 of 49 walk block-0 chunks), +2 parity/pad in 12 more.

Status: grammar identified at the knot/size level; NOT yet
walkable end-to-end because s and the outlier forms are open.

## Blocker 2 — dequantization: 40-bit unit confirmed; uniform 10-bit reading refuted for walk/idle; mixed-width family leads

- One chunk family is FULLY decoded: the pair-headed form (walk
  block 0 chunk 0, and chunk 0 of several other clips): payload =
  (min, max) f32 pairs + 16-bit unsigned channels, control-point
  major, values spanning exactly [0, 65535] against their pairs,
  smooth and loop-closed. Its B channel range [65.59, 69.58]
  brackets the COM reference height 68.911 — consistent with the
  chunk belonging to track 4 (COM) under the now-proven stream
  order, though that ownership is still labeled SUSPECTED.
- For the 40-bit-group chunks: the prior (10,10,10,10)
  two's-complement LSB-first reading fits 399 corpus chunks with
  good smoothness (0.010–0.014 normalized) but fails on walk/idle:
  one field jumps by exact ±256 steps while the others stay
  smooth/constant — a field-width misalignment signature, not
  hemisphere flips (hemisphere fixing scores worse; quaternion
  norms under the uniform reading vary 115–853, CoV 0.254).
- A mixed-width family with widths ≈ (12, 12, 11, 5) — and a
  leading payload byte skipped for type-3 — scores 4–10× better
  everywhere measured: type-3 (119 chunks, start byte 1)
  quaternion-norm CoV ≈ 0.049–0.060 and worst-field smoothness
  ≈ 0.049–0.063 vs 0.28 for the uniform reading; type-1
  candidates (11,13,11,5) / (12,12,12,4) reach norm CoV 0.065.
  Best single candidates (median worst-field smoothness, type-3):
  (12,12,11,5) 0.0171; (11,13,11,5) 0.0176; (12,11,12,5) 0.0176.
- BUT a per-chunk best-layout search finds no dominant winner —
  winners spread across the whole grid and per-chunk best (0.020)
  is only ~2.5× better than the global best (0.053). So either
  widths are per-chunk adaptive (stored somewhere unidentified:
  header byte? chunk byte? the type-3 payload's first byte is
  0xFF in 46/57 minimal specimens) or the true structure is not
  four independent fields. NOT proven; nothing shipped.
- The static rotation group is the same 40-bit unit (5 bytes +
  3 zero pad), which gives a ground-truth attack: groups whose
  bone and bind rotation are known can be decoded under candidate
  layouts and checked against the known quaternion. Static-group
  norm tests over 1,493 candidate pairs are suggestive (CoV
  0.165–0.19 for the mixed-width family vs 0.355 uniform) but
  diluted by false pairs — not proof.

## Blocker 3 — assignment & header semantics: mostly moved

- Header semantics: `b1` = per-clip channel storage mask (static
  T bits 0–2, dynamic rotation bits 4–6) — PROVEN for the static
  half by the record grammar. `b2` = per-block byte whose
  zero/non-zero decides static rotation-group storage — proven as
  a rule; its nonzero values' meaning (quantization class?) is
  open. Popcount-based size accounting of the static section is
  REFUTED (records exist only where the mask says, and group
  presence depends on b2, not popcounts).
- Assignment: stream is in track order (records, then per-track
  chunks) — proven for the static prefix and for small clips
  end-to-end; full-block walking awaits chunk sizes (blocker 1's
  s-parameter and outlier forms).

## The one open puzzle worth naming

`altar_leftidle.hkx` block 0, tracks 41–45 (148 bytes, two
scanner-visible type-1 chunks at 896 and 980): tracks 44/45
(Pauldrons) store no f32 T record anywhere in the block, so their
translations are chunk-encoded or defaulted; track 41's chunk
payload contains pair-like f32s (−2.435, −1.435), (7.159, 8.159)
of width exactly 1.0. This region is the smallest specimen that
exercises dynamic-track records + chunks together and is the
recommended next dissection target.

## Next decisive tests (in order)

1. **Static-group ground truth**: decode rotation groups from
   records whose bone is identified and whose pose rotation is
   known (≈ bind for held-pose clips' non-posed bones) under the
   candidate layouts; a layout that reproduces known quaternions
   proves the 40-bit field layout outright and transfers to chunk
   payloads. This is the cheapest path to cracking blocker 2.
2. **Altar tracks 41–45 dissection**: segment the 148-byte region
   using the proven record grammar + both chunk size models;
   resolving it pins dynamic-track record/chunk interleaving and
   the type-1 payload variants.
3. **Per-chunk width adaptation source**: correlate each chunk's
   best-fit layout against its track's (b1, b2) and its payload's
   first byte across the corpus; a clean correlation identifies
   where the layout is stored.
