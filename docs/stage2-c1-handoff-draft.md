# Stage 2 C1 — Handoff Draft (Cortana, 2026-11-25)

**Status: IMPLEMENTED, UNCOMMITTED in the working tree for
Jarvis's review.** HEAD is `04d8fff` (§124). No version bump,
no APK — per the tasking.

## What C1 is

Dylan's §122 formula, authorized once the v0.4.32 (vxab) run
established the guard problem (§124: free_raw ~44.7 GB,
total 492,935,577,600 B, floor 49,293,557,760 = total/10,
reserved = 0 on all 254 rejections, 0 bytes written all run):

    floor = max(2 GiB, min(total / 10, 4 GiB))

## Files changed (ONE)

- `crates/dovah-app/src/diskcache.rs` (+147/−40). Nothing
  else. `git status` confirms no other tracked file moved.

## The change

- **New constant** `FREE_SPACE_FLOOR_CAP_BYTES = 4 GiB`
  beside the existing `FREE_SPACE_FLOOR_BYTES = 2 GiB`
  (kept, now documented as the formula's minimum term).
- **New helper** `fn guard_floor_bytes(total: u64) -> u64`
  = `FREE_SPACE_FLOOR_BYTES.max((total / 10).min(FREE_SPACE_FLOOR_CAP_BYTES))`
  — the single computation of the floor.
- **All four textual sites** that previously computed
  `FREE_SPACE_FLOOR_BYTES.max(total / 10)` now call the
  helper (the tasking grouped them as three; site (1) is
  two textual sites):
  1. `free_space_guard_allows` — the guard decision itself
     (its caller `reserve_decide` passes effective free and
     the pending write size exactly as before).
  2. `reserve_decide`'s C0 decision record (`floor:` field).
  3. `measure_record`'s C0 decision record (`floor:` field).
  4. `open_inner`'s cache-open volume line.
  A grep for the old expression confirms the only remaining
  `total / 10` in the file is inside the helper itself. The
  decision and every logged floor now cannot disagree.
- Doc comments updated where they stated the old formula
  (the two constants, `free_space_guard_allows`,
  `ReserveRecord::floor`).

## Preserved, explicitly

- The guard still receives the pending write size and
  refuses on `effective_free − size < floor`; fail-closed
  when the volume is unmeasurable; effective free =
  raw free − outstanding reservations. All unchanged.
- The 8 GiB budget, atomic writes, hash verification, and
  cache invalidation paths: untouched (no diff outside the
  floor computation, its docs, and tests).
- ALL C0 log formats byte-identical — the reserve decision
  line, the trip line, and the volume line keep their exact
  wording and fields; only the floor VALUES change. Reason
  tokens and record fields unchanged.
- No changes to RAM/GPU eviction, assets, rendering,
  combat, or forge. No other file touched.

## Tests

Suite: **516 passed / 0 failed / 1 ignored, zero warnings**
(fast profile, `-j 1`, under the build lock) = the 514
baseline + exactly the 2 new C1 tests. Diskcache filter:
32/0 (30 prior + 2 new).

### Added (2)

- `c1_guard_floor_curve` — pins `guard_floor_bytes`:
  512 GiB → 4 GiB; **492,935,577,600 (the phone's exact
  total) → 4 GiB**; 100 GiB → 4 GiB; 40 GiB → 4 GiB (the
  cap knee); 30 GiB → 3 GiB; 20 GiB → 2 GiB; 10 GiB → 2 GiB.
- `c1_vxab_condition_admits` — the vxab condition
  behaviorally: free 44,731,260,928 / total 492,935,577,600,
  a 22,369,744-byte write is ADMITTED — asserted both on the
  pure guard function and through the real `reserve_decide`
  path (outcome Granted), with the granted record carrying
  floor = 4 GiB and the run's exact numbers.

### Changed pre-existing tests (4) — every one listed

1. **`c0_guard_rejection_record_carries_numbers`** — the
   expected breakage. Its override admitted under C1, so
   the scenario was reworked to one that still rejects:
   total kept at 512 GiB (phone shape); raw free 40 GiB →
   **8 GiB**, reserved kept at 5 GiB → effective 3 GiB; the
   1 GiB write would leave 2 GiB < 4 GiB floor →
   GuardTripped. Assertions updated: free_raw 8 GiB,
   effective_free 3 GiB, floor **4 GiB** (was 512 GiB/10).
   All record-format assertions and the "refusal mutated
   nothing" checks are unchanged. The rework is arguably a
   stronger test than the original: raw free alone (8 GiB)
   would admit, so the reservation term is what trips the
   guard — the raw − reserved = effective arithmetic is
   exercised, not just displayed. (Note: the tasking
   described this test's override as 50 GB free / 100 GB
   total; the code as committed used 40 GiB / 512 GiB. Same
   class of breakage, reworked as specified.)
2. **`free_space_guard_blocks_writes` (T11)** — NOT named
   in the tasking, found in audit. Three assertions pinned
   the uncapped 10% floor at a 100 GiB volume: "9 GiB free
   refuses" (now ADMITS — floor is 4 GiB) and the boundary
   pair at 10 GiB (moved to the capped floor: 4 GiB + size
   admits, one byte less refuses). All other assertions
   unchanged (the 20 GiB-volume case is identical under
   both formulas: total/10 = 2 GiB = the minimum).
3. **`c0_guard_at_phone_volume_scale`** — NOT named in the
   tasking, found in audit. Two assertions pinned the
   pre-C1 floor at phone scale: the 51.2 GiB boundary
   (one-byte-under now admits) and "40 GiB free refused"
   (now admits — that IS the vxab fix). Reworked to pin
   the C1 behavior at the same scale: 93 GiB admission
   (unchanged from C0), the boundary at the 4 GiB cap
   (exact admits, one byte under refuses), and the 40 GiB
   admission. The test name is kept; its doc comment
   records both eras and why.
4. **`c0_budget_full_and_unmeasurable_records`** — ONE
   assertion: the budget-full record's floor at a 200 GiB
   total was `Some(20 GiB)`; under C1 it is `Some(4 GiB)`.
   The refusal path, reason, and every other field
   assertion are unchanged.

### Verified unchanged, with the reasoning checked per test

- **T22** (`free_space_guard_counts_outstanding_
  reservations`, override 3 GiB / 10 GiB): total/10 = 1 GiB
  < 2 GiB minimum → floor 2 GiB under BOTH formulas; the
  exactly-4-grants arithmetic is untouched. Passes as-is.
- **`test_cache` helper** (override 100 GiB / 200 GiB):
  generous under both formulas (floor 20 GiB → 4 GiB; free
  is 100 GiB either way), so every storage-layer test that
  uses it is unaffected.
- **`c0_split_counters_track_entry_types`** and
  **`c0_refusal_reason_tokens_are_stable`**: no floor
  involvement. Pass unchanged.
- All other tests use `test_cache` or small volumes where
  the floor is the 2 GiB minimum under both formulas.

## Confirmation

The only behavior change in the shipped code is the value
of the guard floor on volumes whose total/10 exceeds
4 GiB (total > 40 GiB): there the floor is now 4 GiB
instead of total/10. On smaller volumes the floor is
byte-for-byte the old value. Everything else — decisions'
structure, logging, budget, I/O — is untouched, and the
suite delta is exactly +2 tests.
