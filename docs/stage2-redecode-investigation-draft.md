# Stage 2 — What the 1,205 "re-decodes" actually are

**Investigation (read-only), Cortana (02), 2026-11-25.**
Source at HEAD `a6072e0` (§120). Phone evidence: the v0.4.31
diagnostic run's log, `gameplay/dovahengine-startup-v0431-diag-nk7n-20261125.log`
— the run whose final snapshot is exactly the figures in the
tasking (1,704 jobs / 499 distinct / 1,205 re-decodes / 1,483
evictions / 52,628 hits / 1,704 misses; the Trader-leg run
reported identical in-memory counters, §116/§119 — they are
route-determined).

**Labels:** CONFIRMED = read in source (file:line) or computed
from the log with the arithmetic shown. INFERRED = follows
from the evidence but is not directly measured.

---

## Headline

**"Re-decodes" is a misnomer. The counter counts re-JOBS —
repeat submissions for a previously seen key — not repeat
decompressions.** Of the 1,205 re-jobs in the nk7n run:

| Category | Count | Share of 1,205 |
|---|---|---|
| (a) Actual repeated BCn decompression | **134** | 11.1% |
| (b) Served by the persistent disk cache (no decompression) | **1,071** | 88.9% |
| (c) Repeated requests that never decompressed | **0** | 0% — by construction (see §3.3) |

And the 134 in (a) trace to a single event: **the disk
cache's free-space guard tripped at +116.747 s (during build
2) and suspended disk-cache writes for the rest of the run**
(log line, verbatim: `disk cache: free-space guard tripped;
cache writes suspended for this run`). Every texture first
decoded after that moment was never persisted, so every later
request for it re-ran the full BCn decompression — the same
~25 Sven's keys on every Sven's visit, ~19–21 exterior keys on
every (5,-12) build, and so on. The terrain bakes for (5,-12)
were likewise never written, so all three (5,-12) re-visits
re-blended (7.5–10.4 s of main-thread blend each) instead of
hitting the bake cache.

The dominant cost of the 1,205 is therefore NOT decompression.
It is the per-re-job fixed cost every eviction imposes: a BSA
read + xxhash of the source DDS (worker), a disk read of the
decoded payload (for the 1,071), and **a fresh GPU upload of
the full texture** — ≈ 10,650 MB of payload re-read from disk
and re-uploaded across the run (INFERRED from the per-build
`bytes read` figures), because P1 eviction dropped the cache's
handle and the re-job creates a brand-new `Image`.

---

## 1. Exact counter semantics

All in-memory counters live in `TextureCache` /
`CacheStats`, `texdecode.rs:868-895` (struct + field docs) and
`TextureCache::stats()`, `texdecode.rs:1082-1097`.

| Counter | Definition in source | Increment site(s) |
|---|---|---|
| `distinct` | `seen.len()` — keys ever submitted | `seen.insert` in `mark_in_flight`, `texdecode.rs:1043-1052` |
| `jobs` | `= misses` (the struct field is assigned `jobs: self.misses` in `stats()`) | see `misses` |
| `misses` | transitions INTO `InFlight` from any other state; a second mark on an already-in-flight key is idempotent and does NOT count | `mark_in_flight`, `texdecode.rs:1043-1052` (guard at :1045) |
| `re_decodes` | `misses.saturating_sub(distinct)` — computed in `stats()`, `texdecode.rs:1092` | derived, never incremented directly |
| `hits` | `get` returning a `Ready` entry (also refreshes LRU + records the build touch) | `get`, `texdecode.rs:1022-1035` |
| `evictions` | entries removed by any eviction pass | `evict_at_boundary` (:1177), `evict_untouched_since` (:1241), `evict_not_in_set` (:1353), `evict_in_set` (:1398) — each does `self.evictions += 1` per victim |
| `evicted_bytes` | decoded bytes of the victims | same four sites |
| `bytes` | decoded bytes held by `Ready` entries now | maintained by `mark_ready` (:1059) / `remove_ready_accounting` |

**Arithmetic — VERIFIED, both identities hold by
construction, not by measurement:**

- **`re_decodes == jobs − distinct`: TRUE by definition.**
  `stats()` computes `re_decodes` as `misses − distinct` and
  reports `jobs: misses` (`texdecode.rs:1090-1092`). There is
  no independent re-decode measurement anywhere.
- **`misses == jobs`: TRUE by definition** (same assignment).
  A "miss" in this counter pair does not mean "not resident"
  in general — it means exactly "a job was submitted".
  Requests that find the key `InFlight` or `Missing` count as
  neither hit nor miss (see §2).

Cross-check against the log (CONFIRMED): every build-done
`texture cache:` line satisfies jobs − distinct = re-decodes
and misses = jobs (e.g. final line: 1704 − 499 = 1205,
misses 1704). The unit test
`counters_track_distinct_jobs_redecodes_hits_misses`
(`texdecode.rs`, tests) pins the same semantics.

**The disk cache has its own, separate counters** —
`diskcache::CacheStats`, `diskcache.rs:556-567`: `hits`,
`misses`, `writes`, `write_failures`, `evictions`,
`bytes_read`, `bytes_written`, `bytes_saved`, `corrupt`,
`stale`. Increment sites: `DiskCache::read`,
`diskcache.rs:1124` (absent/InFlight → `misses += 1` at :1147;
validated hit → `hits += 1`, `bytes_read`/`bytes_saved` at
:1170-1174; invalid → `misses += 1` + `corrupt`/`stale`);
`Reservation::commit` (writes/bytes_written). These are
per-process cumulative; `scene.rs` prints per-build deltas
(§2, step 6). **Caveat: texture entries and terrain-bake
entries share these counters** — `read` is called for both
`EntryType::Texture` and `EntryType::Bake`. That sharing is
the one place the existing log lines do not separate the two
kinds (it does not affect this run's decomposition — §3.2
shows bake hits were 0 — but it matters for warm runs; see
the instrumentation note in §3.4).

**Terrain (VTXT) decodes appear in NONE of these counters**
(CONFIRMED). Terrain layer textures decode synchronously on
the main thread in `vtxt::texture_for` (`vtxt.rs:133-155`:
`assets.read_file` + convert, per bake, on a cache miss of the
*bake* entry). They never enter `TextureCache`, never submit
pool jobs, and never touch the §3.3 decode timers. The
finished 1024² bake is what the disk cache stores
(`EntryType::Bake`; `bake_terrain_texture_with_cache`,
`vtxt.rs:242`). Two more decode paths bypass every counter
(counted here only for completeness; neither is in the
1,205): the item-model/paper-doll path re-reads and re-decodes
DDS directly per inventory open (`player_model.rs` /
`item_model.rs`, per §117), and the synchronous fallback
`real_material_sync` (`scene.rs:2102`, tests/fallback only —
absent on the phone, where the pool exists).

**Step 0 M-2** (`perf.rs` / pool telemetry in
`texdecode.rs:191-240`) counts pool submits/drains and
latency — it corroborates jobs (submitted − drained =
in-flight) but carries no decompression-vs-disk split. The
split evidence comes from the §3.3 timers + disk counters
(§2, step 4).

---

## 2. The job lifecycle, in order

Request → completion for one texture key. All line references
CONFIRMED.

1. **Request.** `try_material` (`scene.rs`, three identical
   slots: diffuse :1755-1793, normal :1806-1842, glow
   :1857-1880) calls `TextureCache::get(key)`:
   - `Ready(handle)` → use it. `hits += 1`. Done — no job.
   - `Missing` → the material proceeds without the texture.
     No job, ever (Missing is terminal).
   - `InFlight` → **return `None`: the object defers** and
     retries on a later frame. No job, no counter. This is
     the in-flight dedup.
   - `None` (absent — never requested, or evicted since) →
     step 2.
2. **Submit.** `workers.submit(tex_key)` (`scene.rs:1775`,
   :1821, :1864) sends a `DecodeJob` to the pool; on success
   `mark_in_flight` runs (`texdecode.rs:1043`) — **this is
   the one and only place `jobs`/`misses` increment, and
   where a first-time key joins `seen`**. On submit failure
   (pool dead — not the phone case) the key is marked
   `Missing` instead.
3. **Worker pickup.** `worker_loop` (`texdecode.rs:738`)
   receives the job and calls `decode_one` →
   `decode_one_with_cache` (`texdecode.rs:559`), all on a
   worker thread, under `catch_unwind`.
4. **Inside `decode_one_with_cache` — the disk cache's place
   in the order (CONFIRMED, `texdecode.rs:559-660`):**
   1. **BSA read FIRST, always.** `provider.read_file(diffuse)`
       (:581; normal: :641). The source bytes are the
       authority (rev2 §2.1) — a disk-served job still pays
       the full BSA read of the DDS.
   2. **Hash.** `hash64` (xxhash64) of the source bytes (and
       the gradient's, when present) — only when a disk cache
       exists (:598-605). Steps 4.1+4.2 are timed as the
       §3.3 "extract+hash" quantity.
   3. **Disk lookup.** `cache_lookup_texture` (:664) →
       `DiskCache::read` (`diskcache.rs:1124`): map lookup,
       then full validation — header, version, dimensions,
       computed mip-chain size, file-size agreement, key hash,
       **source-hash match**, payload hash (`diskcache.rs`
       read path, :1124-1330). Timed as "cache read".
   4. **On a disk HIT:** the stored **decoded RGBA8 mip
       chain** is returned and the `Image` is rebuilt through
       the same `convert::image_from_rgba_mips` the decode
       path uses (:664-686). **The BCn decompression does not
       run.** What was stored on disk is the exact
       `Image.data` bytes of a previous decode
       (`cache_store_texture`, :701-734) — decoded pixels,
       NOT the DDS. A disk hit therefore costs: BSA read +
       hash + disk read of the (larger, decoded) payload +
       a fresh GPU upload. It does NOT cost decompression.
   5. **On a disk MISS:** the convert call runs — this is
       the only place BCn decompression happens
       (`convert::dds_to_bevy_image` /
       `dds_palette_remap_to_bevy_image` /
       `dds_normal_to_bevy_image`, :610-625 / :649-652),
       timed as "BCn decode" — and the result is written to
       disk best-effort via `cache_store_texture` →
       `DiskCache::write` (`diskcache.rs:1367`), subject to
       the write-path validation, the budget reservation,
       and the **free-space guard** (§3.2).
       - Edge case (CONFIRMED, :590-596, :606-608): a Color
         key whose gradient file fails to read skips BOTH
         the lookup and the store (its hash cannot be
         verified) — such a key decompresses on every job.
         In this run the §3.2 identity shows this case did
         not occur (every job performed exactly one lookup).
5. **Result + drain.** The worker sends a `DecodeResult`;
   `spawn_chunk`'s drain (`scene.rs:4652-4680`) applies it on
   the main thread: `Some(image)` → `images.add(image)` +
   `mark_ready` (:4669); `None` (missing/undecodable file) →
   `mark_missing` (:4675). Deferred objects retry and bind.
6. **Build-done accounting.** `scene.rs:5183-5255` prints the
   `texture cache:` line (cumulative `CacheStats`) and the
   `disk cache:` pair — **per-build deltas** of the disk
   counters (snapshot taken in `begin_spawning`,
   `disk_cache_start`) plus the §3.3 timers (reset at build
   start, `scene.rs:4380`; snapshotted :5211). Exteriors add
   the bake load/blend timers to the same line.

**Consequence of the state machine (CONFIRMED):** a second
job for a key is possible ONLY after its `Ready` entry was
evicted (eviction removes the map entry → the next `get`
returns `None` → step 2). `Missing` never re-jobs; `InFlight`
never double-jobs. Therefore **every one of the 1,205
re-jobs implies an eviction of that key between its two
jobs**, and `evictions (1,483) = re-jobs (1,205) + evictions
never followed by a re-request (278)**.

---

## 3. Decomposition of the 1,205

### 3.1 Method

The existing per-build log lines are sufficient — no new
instrumentation is needed for THIS run — because of one
identity, verified per build (CONFIRMED):

> **(disk hits + disk misses) − jobs = number of bake
> lookups** in that build: 0 for interiors, exactly 9 for
> exteriors (the 3×3 terrain cells).

It holds exactly for all 10 builds (256−256=0; 257−248=9;
139−139=0; 230−221=9; 86−86=0; 177−168=9; 86−86=0;
177−168=9; 178−178=0; 163−154=9). This proves every job
performed exactly one disk lookup (no gradient-failure
skips, no read-fail jobs — either would break the identity),
and that bake lookups are the only non-texture lookups.

### 3.2 The guard trip — why (a) is not zero

The log records at **[+116.747 s], during build 2**:
`disk cache: free-space guard tripped; cache writes
suspended for this run`. Source: `reserve_decide`
(`diskcache.rs:1533`) evaluates `free_space_guard_allows`
(`diskcache.rs:492`) on every write reservation — floor =
max(2 GB, **total/10**) of free space must remain after the
write. On a 512 GB volume the percentage term demands
≈ 51.2 GB free forever. The trip is not latched in code —
the guard is re-measured per write — but free space does not
recover mid-run, and the observed behavior is a run-long
suspension: **builds 3–10 wrote 0 bytes** (per-build
`bytes written` deltas) while builds 1–2 wrote 1,872 MB and
1,572 MB. No `write failed` line appears, and disk
`evictions`/`corrupt`/`stale` are 0 throughout — writes were
*refused at reservation*, not failed on I/O (CONFIRMED as to
mechanism; the trip line logs no numbers).

Why the guard tripped despite the phone reporting ~93 GB
free on 2026-11-21 is **INFERRED — two candidates, not
distinguishable from source or this log**: (i) real free
space on the volume fell below the ≈51.2 GB floor by
2026-11-25; (ii) `statvfs` on the emulated-storage path
reports a smaller effective free/total than the settings
figure (the cache dir is `getExternalCacheDir`). Either way,
a floor that scales with a 512 GB volume the app will never
fill (its own disk budget is 8,192 MB) is what converted a
safety check into a run-long write suspension.

Consequences within the run (CONFIRMED from the per-build
lines): keys first decoded after +116.747 s were never
persisted — including the back half of build 2's new keys,
all 26 of Sven's first-visit keys (build 3), the (5,-12)
bake entries (build 4), and Trader's 27 new keys (build 9).
Every subsequent request for those keys missed the disk
cache and decompressed. The (5,-12) bakes re-blended on all
three re-visits (blend 7,458 / 8,110 / 10,388 ms — the bake
*lookup* also costs its load phase every time: bake load
11–15 s per exterior build, the layer-hash inputs).

### 3.3 The numbers

Per build (Δ = delta vs the previous build-done line;
re-jobs split by that build's disk hits — bake hits were 0
in every build, §3.2, so printed disk hits are texture hits):

| # | Build | Δjobs | Δdistinct | Δre-jobs | disk hits | (a) repeat decompressions |
|---|---|---|---|---|---|---|
| 1 | Inn | 256 | 256 | 0 | 0 | 0 |
| 2 | Exterior (5,-11) | 248 | 188 | 60 | 60 | 0 |
| 3 | Sven's | 139 | 26 | 113 | 113 | 0 |
| 4 | Exterior (5,-12) | 221 | 2 | 219 | 200 | **19** |
| 5 | Sven's | 86 | 0 | 86 | 61 | **25** |
| 6 | Exterior (5,-12) | 168 | 0 | 168 | 147 | **21** |
| 7 | Sven's | 86 | 0 | 86 | 61 | **25** |
| 8 | Exterior (5,-12) | 168 | 0 | 168 | 147 | **21** |
| 9 | Trader | 178 | 27 | 151 | 146 | **5** |
| 10 | Exterior (5,-12) | 154 | 0 | 154 | 136 | **18** |
| | **Total** | **1,704** | **499** | **1,205** | **1,071** | **134** |

- **(b) = 1,071** — disk-served re-jobs (88.9% of 1,205).
- **(a) = 134** — repeat decompressions (11.1%), = Σ(Δre-jobs
  − disk hits). Cross-check by the other door: total
  decompressions = texture disk misses = 678 printed misses
  − 45 bake misses = **633**; minus the 499 first-time jobs
  (a first-time key's lookup always misses in this run —
  build 1 had 0 hits on a near-cold cache) = **134**. Both
  routes agree.
- **(c) = 0 of the 1,205, by construction.** A repeated
  request that finds its key `InFlight` submits no job and
  increments nothing (§2 step 1); a request that finds it
  `Ready` is a hit. The (c) class exists at the *request*
  level — it is the 52,628 `get` hits plus an uncounted
  number of in-flight deferrals — but it contributes nothing
  to jobs/re-decodes. (The deferral count is not
  instrumented; it costs no decode, only a retry.)
- **Time attribution (CONFIRMED totals, per-build lines):**
  BCn decode Σ = 181,368 ms of worker time; of that, builds
  1–2 hold 135,062 ms (first-time decompression dominates —
  the inn + first exterior hold the giant textures).
  Extract+hash Σ = 142,090 ms — paid by EVERY job, disk hit
  or not. Cache read Σ = 47,162 ms. The 134 repeat
  decompressions sit inside builds 4–10's BCn figures
  (Σ 43,302 ms, which also includes those builds' 55
  first-time keys) — roughly 35–40 s of worker time per run
  re-decompressing the same ~50 distinct keys (INFERRED
  split of a measured total).
- **Run-dependence caveat:** this split is the nk7n run's —
  it started with a near-cold disk cache (7 entries, 30 MB).
  A warm-start run shifts volume from (a)-first-time toward
  (b) (the baselines started at 511 entries / 4,135 MB), but
  the guard trip would still manufacture repeat
  decompressions out of any key first decoded after the
  trip. The *method* (§3.1 identity) transfers to any run's
  log; the counts are this run's.

### 3.4 The smallest instrumentation change (for exact splits in all conditions)

This run's split was derivable only because bake hits
happened to be 0. In a warm run, bake hits (≤ 9 per exterior
build) pollute the printed disk hits, and the guard-trip
line carries no numbers. Two tiny, observation-only changes
close both gaps:

1. **Split the disk counters by entry type** in
   `DiskCache::read` (`diskcache.rs:1124`): the expectation
   already carries `entry_type` — count texture hits/misses
   separately from bake hits/misses, and print the texture
   pair in the build-done `disk cache:` line (`scene.rs`
   :5220/:5237). Then (b) = texture hits, (a) = jobs −
   texture hits − (jobs that never reached a lookup: zero in
   this run, and itself countable via the §3.1 identity),
   exactly, per build, in any run.
2. **Put the measured numbers in the guard-trip line**
   (`note_guard_trip`, `diskcache.rs:1633`): free, total,
   floor, and the refused size. One line, once per run —
   it decides between the two INFERRED causes in §3.2 on
   the next run.

No behavior change in either; both ride existing log lines.

---

## 4. The eviction → re-request chain

Four eviction passes exist; in this run only two fired
(CONFIRMED by the log's eviction lines — their sum is
exactly 1,483):

| Pass | Site | When | Evicted in nk7n |
|---|---|---|---|
| Fire-frame `evict_in_set` (P1 revision) | `fire_frame_texture_eviction`, `lib.rs:2671` (call :2685), from `door_transition` | Destination has NO recorded set (first visit) or is unknown: evict the CURRENT scene's whole recorded set at the fire frame | **864** (inn→ext 256; ext→Sven's 248; Sven's→ext(5,-12) 139; ext→Trader 221) |
| Key-set `evict_not_in_set` (P1 B4) | `poll_load`, `lib.rs:2305-2306` | Destination HAS a recorded set (re-visit): at load receipt, evict every Ready entry NOT in the destination's set | **619** (→Sven's 168; →ext 86; →Sven's 168; →ext 86; →ext from Trader 111) |
| Boundary `evict_at_boundary` (budget LRU) | `transition_cache_cleanup`, `lib.rs:2054` (call :2062), OnEnter(Loading) | Every transition — but budget-gated, and at the 4,096 MB budget the working set never exceeds it | **0** (every log line: "0 evicted") |
| Finish `evict_untouched_since` (P3 part 2) | `spawn_chunk`, `scene.rs:5116`; then `snapshot_scene` :5131 | End of every build: evict Ready entries the build never touched | **0** (no "second eviction" line in the run — after the two set passes, everything Ready was touched) |

**How the chain produces 1,205 re-jobs on this route**
(10 builds: inn, exterior (5,-11), Sven's, exterior (5,-12),
Sven's, exterior, Sven's, exterior, Trader, exterior):

- The exterior set is the large one (221 keys, 2,338 MB).
  It is evicted **on every departure**: to a first-visit
  destination by the fire-frame pass (whole current set),
  to a re-visit destination by the receipt pass (everything
  not in the destination's small set). It is therefore
  re-jobbed **in full on every exterior build after the
  first** (Δre-jobs 219 / 168 / 168 / 154 across builds
  4/6/8/10 — the deltas differ because the (5,-12) set
  overlaps differently with what survived).
- The same holds in miniature for Sven's (139-key set):
  evicted on every departure, re-jobbed on builds 5 and 7
  (86 re-jobs each — the subset not retained by the
  intervening receipt pass, which kept 53 entries).
- The receipt pass is the only overlap-preserving step: it
  kept 53–67 entries (538–768 MB) across re-visit
  transitions — the shared inn/exterior/Sven's textures.
  Everything else cycles: evict → re-job → (disk hit |
  decompress) → re-upload.
- First visits skip the receipt pass entirely (no set), so
  the fire-frame pass does the whole eviction — this is
  the P1 design working as validated (M-7 confirmed the
  old scene's images leave Bevy + the render world at the
  transition; the peak is cut). The re-job volume is the
  accepted cost of that design; §103 already recorded
  "preserve P1 eviction" as the standing decision.

**Net:** repeats are driven ~58% by the fire-frame pass and
~42% by the receipt pass; the budget LRU and the Finish
pass contribute nothing at the delivered configuration.
Any reduction in re-jobs must negotiate with P1's
peak-cutting purpose — see candidate C3's risk note.

---

## 5. Candidate optimizations, smallest first

Stage 2 constraints honored throughout: no removed objects,
no texture downgrades, no lighting changes, no destructive
LOD, identical decode output (the disk payload is the
decoder's exact bytes by construction).

### C0 — Counter split + guard-trip numbers (instrumentation only)

- **Change:** §3.4's two items. Zero behavior change.
- **Memory:** none (a few counters; one log line).
- **Risk to compatibility/appearance:** none — observation
  only.
- **Validation:** next full-route run; the per-build lines
  state (a)/(b) directly, and the guard line (if it fires)
  states why. This is the prerequisite evidence for C1's
  floor value.

### C1 — Fix the free-space guard floor so writes are not suspended for a whole run ★ smallest real optimization

- **Change:** in `free_space_guard_allows`
  (`diskcache.rs:492`), cap the percentage term so the floor
  stops scaling with a half-terabyte volume — e.g. floor =
  max(2 GB, min(total/10, 4 GB)) — keeping an absolute
  safety floor while matching the scale the guard protects
  (the cache's own budget is 8,192 MB). Exact value to be
  set from C0's measured (free, total) on Dylan's phone.
  Nothing else changes: entries, hashes, validation,
  budget, and eviction are untouched.
- **Memory implication:** RAM: **zero** (a disk entry is
  read into a transient per-job `Vec` exactly as today;
  resident cache accounting unchanged). Disk: cache files
  grow from this run's 3,444 MB toward the existing
  8,192 MB budget cap — **+ up to ~4.8 GB of disk**, still
  hard-bounded by the unchanged budget + LRU eviction +
  the remaining absolute floor. GPU: unchanged per texture;
  the transition peak is untouched (P1 in-memory eviction
  is a different system and is not modified).
- **Risk to compatibility/appearance:** **zero by
  construction** — the payload served is bit-identical
  whether it comes from a fresh decode or the disk entry
  (the entry IS a previous decode's bytes, hash-verified
  against the source DDS on every read; a mismatch is a
  miss, never wrong pixels). The only risk is device-level:
  writing nearer a full disk. The retained absolute floor
  (≥ 2 GB) plus Android's ability to purge app cache dirs
  bound it; C0's numbers confirm the headroom before the
  value is finalized.
- **Effect if it works (predicted from this run's
  arithmetic):** the 134 repeat decompressions → ~0 (they
  become disk hits at ~1/10th the worker time — cache read
  Σ47 s vs BCn Σ181 s across the run, and the repeat share
  of BCn ≈ 35–40 s); the (5,-12) bake re-blends (3 ×
  7.5–10.4 s main-thread blend + the synchronous layer
  decodes inside them) → bake hits; builds 3–10 persist
  their first-time keys for later runs.
- **Validation on the S25 Ultra** (same full route, same
  config, v0.4.31 counters — no new build needed beyond the
  one-line change): (1) NO "free-space guard tripped" line;
  (2) `bytes written` > 0 in every build's `disk cache:`
  line; (3) re-visit disk hits ≈ re-decodes (Sven's builds
  86/86 vs today's 61/86; exterior re-visits 168/168 vs
  147/168); (4) BCn decode ms in re-visit builds falls to
  ~first-time-only (≈ 0 for Sven's re-visits); (5) bake
  blend ms ≈ 0 on (5,-12) re-visits; (6) in-memory counters
  UNCHANGED — 499 / 1,704 / 1,205 / 1,483 and 52,628 hits —
  proving no asset or behavior change; (7) peak RSS no
  worse than this run's 1,801 MB.

### C2 — Attack the remaining per-re-job cost only after C1: none proposed yet

With C1 in place, a re-job still costs a BSA read + hash
(142 s of worker time per run across all jobs), a disk read
of decoded payload (47 s), and a full GPU re-upload
(~10.7 GB per run). The BSA read + hash is the integrity
design (the source bytes are the authority; a false hit is
a defect, rev2 §2) — **not** proposed for removal. The
re-upload is a consequence of eviction (C3). No safe,
small lever was found inside the job path itself; saying
so plainly rather than inventing one.

### C3 — LATER, NOT FIRST: reduce evictions of soon-needed textures (targeted eviction)

- **Change (sketch only):** the §103 direction — retain a
  validated overlap set across transitions instead of
  evicting the full current set, so shared textures never
  re-job. This is the only lever that reduces the 1,205
  itself (and with it the ~10.7 GB of re-uploads).
- **Memory implication:** the retained overlap is resident
  GPU/CPU memory across the transition — e.g. retaining the
  full exterior set across a Sven's visit would hold
  +2,338 MB through the peak. Even a partial retention
  spends exactly the headroom P1 was built (and M-7
  validated) to recover.
- **Risk:** appearance/compatibility zero (same textures,
  kept longer), but **stability risk is real**: the
  transition peak rises, and low sampled RSS does not
  exclude GPU pressure (§89 owner's decision; the GPU
  timeout investigation is parked, not closed). NOT
  recommended as the first Stage 2 move. Revisit only with
  C0/C1 evidence in hand and a per-transition retained-bytes
  budget validated against the M-7 drain measurements.

---

## Appendix — evidence index

- Counters: `texdecode.rs:868-895` (CacheStats),
  :1022-1035 (get/hits), :1043-1052 (mark_in_flight),
  :1082-1097 (stats identities), :1177/:1241/:1353/:1398
  (eviction passes).
- Job path: `scene.rs:1755-1880` (request/submit),
  :4652-4680 (drain); `texdecode.rs:559-660`
  (decode_one_with_cache), :664-686 (disk hit), :701-734
  (disk store), :738 (worker_loop).
- Disk cache: `diskcache.rs:492` (guard), :556-567 (stats),
  :1124-1330 (read/validation), :1367 (write), :1533
  (reserve_decide), :1633 (guard-trip log).
- Eviction callers: `lib.rs:2054-2062` (boundary),
  :2305-2306 (receipt key-set), :2671-2690 (fire-frame);
  `scene.rs:5116-5131` (Finish + snapshot), :5183-5255
  (build-done lines), :4380 (timer reset).
- Terrain: `vtxt.rs:133-155` (texture_for, synchronous,
  uncountered), :242-302 (bake disk cache).
- Phone log: `gameplay/dovahengine-startup-v0431-diag-nk7n-20261125.log`
  — guard trip at +116.747 s; per-build `texture cache:` /
  `disk cache:` lines at +67.026 … +362.382 s; eviction
  lines at +91.556 … +323.967 s.
