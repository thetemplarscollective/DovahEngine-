# Stage 2 C0 — disk-cache instrumentation handoff (Cortana, 02)

**Status:** implemented, NOT committed (Jarvis reviews, then
commits). No APK built. No version bump.
**Scope discipline:** instrumentation ONLY. The guard function,
every threshold, the budget, atomic writes, hash verification,
and invalidation behavior are untouched; every decision the
disk cache makes is byte-identical in outcome to before. The
only refactors are outcome-preserving: `ReserveOutcome` now
carries a measured record + a refusal reason, and `reserve`
takes the entry type so the record can name it.

## Files changed (2)

### `crates/dovah-app/src/diskcache.rs`

1. **`CacheStats` split counters (Dylan req 3).** Four new
   fields — `texture_hits`, `texture_misses`, `bake_hits`,
   `bake_misses` — incremented alongside the combined
   `hits`/`misses` at every site in `DiskCache::read` (absent/
   InFlight, hit, vanished-file, invalid, unreadable) via two
   new private helpers `CacheStats::note_hit` / `note_miss`.
   Invariant: `hits == texture_hits + bake_hits`,
   `misses == texture_misses + bake_misses`. Combined counters
   kept — old log formats stay readable.
2. **Decision record types (req 1).** New private types:
   - `ReserveRefusal` — the six refusal causes the decision
     path can produce, each with a stable log token (below).
   - `ReserveRecord` — `size`, `free_raw: Option<u64>`,
     `total: Option<u64>`, `reserved: u64`,
     `effective_free: Option<u64>`, `floor: Option<u64>`.
     `None` free-space fields only on the fail-closed
     unmeasurable path.
   - `ReserveOutcome` variants now carry the record
     (`Granted { .., record }`, `GuardTripped { record }`,
     `Refused { reason, record }`).
3. **`reserve_decide`** builds the record at the guard's own
   numbers (raw free, total, `reserved_bytes` BEFORE this
   reservation, effective free, floor) before any accounting
   mutation; the record feeds only the log. The unmeasurable
   early-return now names `volume_unmeasurable` with an
   unmeasured record; the post-eviction refusal names
   `budget_full`.
4. **`reserve`** — signature gains `entry_type: EntryType`
   (its only production caller, `write`, passes
   `entry.entry_type`). The three pre-checks refuse in the
   SAME order with the SAME outcome as the old combined
   condition, now named `oversize` / `budget_zero` /
   `key_in_flight`, each with a record measured by the new
   `measure_record` helper (test override first, else
   statvfs — the guard's own measurement, used ONLY for the
   record; on these defensive paths the measurement is new
   but feeds no decision). Every outcome logs exactly one
   decision line via `log_reserve_decision`, OUTSIDE the
   accounting lock (logging is I/O), in the same match arms
   that already acted outside the lock.
5. **`note_guard_trip(record)`** — the historical line is
   kept verbatim as the prefix (old greps still match); the
   first trip's measured numbers are appended.
6. **Volume line at cache open (req 2).** `open_inner` now
   measures `volume_free_space(&cache.dir)` once and logs
   the exact path every reservation passes to statvfs, the
   raw (free, total), and the implied floor — or the
   unmeasurable variant. One line per cache open (production
   opens exactly one cache, from `lib.rs`; the line lands
   immediately before lib.rs's own `disk cache: enabled…`
   line in the startup log).
7. **Call sites updated for the new `reserve` signature:**
   `write()` (production) + two test call sites (T21, T22 —
   argument added, test logic untouched).

### `crates/dovah-app/src/scene.rs`

1. **`SpawnProgress.tex_distinct_start: u64`** — new field,
   initialized 0 in `new()`, snapshotted in `begin_spawning`
   from the texture cache's `stats().distinct`, next to the
   existing `disk_cache_start` snapshot.
2. **Build-done print (req 4).** The companion line gains
   `remaining budget {} MB` (= budget − accounted, saturating).
   Both delta lines (exterior + interior forms) gain, appended
   at the end so old prefixes still parse:
   `texture hits {}, texture misses {}, bake hits {}, bake
   misses {}, repeat decompressions {}`. The derived figure is
   `texture-misses delta − distinct delta`, floored at 0,
   computed once from the two snapshots. Exactness: exact when
   every job performed a lookup and no first-time key hit a
   warm entry persisted by a previous run (the §121 nk7n
   conditions — per-build figures there sum to the verified
   134); in a warm-start run a first-time key can hit the disk,
   which inflates the distinct delta and can only push the
   derived figure DOWN toward the floor, never up.

## Log-line formats (new/changed)

Volume (once, at cache open):
```
disk cache: volume path /storage/emulated/0/Android/data/com.dovahengine.inntest/cache/dovahcache-09710639188ebf73, free 99887766554 bytes, total 512110190592 bytes, guard floor 51211019059 bytes
disk cache: volume path <dir>, free space unmeasurable — guard will fail closed
```

Per-decision (every reservation decision; `none` only on the
unmeasurable path):
```
disk cache: reserve type=texture decision=accept reason=ok size=12345 free_raw=99887766554 total=512110190592 reserved=0 effective_free=99887766554 floor=51211019059
disk cache: reserve type=bake decision=reject reason=guard_floor size=4194304 free_raw=40000000000 total=512110190592 reserved=5000000000 effective_free=35000000000 floor=51211019059
```

Guard trip (once per run; historical prefix + appended
numbers):
```
disk cache: free-space guard tripped; cache writes suspended for this run (first trip: size=4194304, free_raw=40000000000, total=512110190592, reserved=5000000000, effective_free=35000000000, floor=51211019059)
```

Build-done (companion + delta, exterior form shown):
```
disk cache: enabled, budget 8192 MB, used 1902 MB, entries 263, remaining budget 6290 MB
disk cache: hits 0, misses 256, bytes read 0 MB, bytes written 1872 MB, extract+hash 21987 ms, cache read 2 ms, BCn decode 67183 ms, evictions 0, corrupt 0, stale 0, texture hits 0, texture misses 256, bake hits 0, bake misses 0, repeat decompressions 0
```

## Reason-token enumeration

| Token | Cause | Decided at |
|---|---|---|
| `ok` | granted (decision=accept) | `reserve` match |
| `guard_floor` | effective free − size would land below max(2 GiB, total/10) | `reserve_decide` guard |
| `volume_unmeasurable` | statvfs failed — fail closed (§2.10) | `reserve_decide` |
| `budget_full` | does not fit even after evicting everything evictable (reservations hold the budget) | `reserve_decide` budget check |
| `oversize` | entry alone exceeds the whole budget | `reserve` pre-check |
| `budget_zero` | cache constructed with budget 0 (defensive) | `reserve` pre-check |
| `key_in_flight` | another writer owns the key (defensive) | `reserve` pre-check |

Accept lines carry `reason=ok`. Entry types: `texture` |
`bake`.

## Tests

New (all in diskcache.rs `mod tests`, following existing
patterns):
- `c0_split_counters_track_entry_types` — texture hit +
  absent miss + stale miss, bake hit + absent miss; split
  counters exact; combined == sum of split; stale counted.
- `c0_guard_rejection_record_carries_numbers` — calls the
  pure `reserve_decide` with a 512 GB fake volume (floor
  51.2 GB), 40 GB free, 5 GB pre-reserved: expects
  GuardTripped with the full record (effective 35 GB) and
  zero accounting mutation.
- `c0_budget_full_and_unmeasurable_records` — budget_full
  (guard passes, reservations hold the budget) and
  volume_unmeasurable (dir deleted post-open, fail closed,
  all-None record) with reasons + numbers.
- `c0_refusal_reason_tokens_are_stable` — all six tokens +
  both entry-type tokens.
- `c0_guard_at_phone_volume_scale` — pins the guard at the
  nk7n scale: 93 GB free of 512 GB ADMITS (so the floor at
  93 GB free cannot explain the nk7n trip — the measured
  free must have been far lower, which the new record lines
  now surface); exact-floor landing admits; one byte under
  refuses; 40 GB free refuses on the percentage term.

Existing tests: T11 (guard pure function) and all others
unmodified in logic; T21/T22 call sites gained the
`EntryType::Texture` argument only.

## Test results (Jarvis-fast profile, `-j 1`, under the build lock)

- `cargo test -p dovah-app --lib diskcache`:
  **30 passed / 0 failed / 0 ignored** (485 filtered out),
  exit 0 — all pre-existing disk-cache tests plus the five
  new C0 tests, each `ok` by name in the log.
- Full lib suite `cargo test -p dovah-app --lib`:
  **514 passed / 0 failed / 1 ignored**, exit 0, **zero
  warnings**. Baseline at v0.4.31 was 509/0/1 — the delta is
  exactly the five new tests; nothing else moved.
- Logs: `~/workspace/c0-diskcache-tests.log`,
  `~/workspace/c0-full-suite.log`.

## Deviations / notes

- `write()`'s pre-validation refusals (payload over the cap,
  out-of-range dims, size/dims disagreement — caller-bug
  guards that return `false` before any reservation) emit no
  decision line: they are not reservation decisions and never
  reach `reserve`. Noted for completeness; the nk7n failure
  mode is fully inside the reservation path.
- The pre-check refusals (`oversize`/`budget_zero`/
  `key_in_flight`) now perform one statvfs measurement (or
  read the test override) purely to complete their record
  line. These paths are unreachable in production per the
  source's own comments; the measurement feeds no decision.
- The volume line is emitted per `DiskCache::open`, not per
  process: production opens one cache. Tests open many, but
  `startup_log::log` is a no-op while the logger is
  uninitialized, as with the pre-existing guard-trip and
  write-failure lines.
- No changes to texdecode.rs, lib.rs, or the diag:
  instrumentation. No version bump (Jarvis's step).
