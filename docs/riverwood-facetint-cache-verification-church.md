# Riverwood facetint disk cache — independent verification (Church, §201)

**Mandate.** Dylan's Report #14 decisions (§201): Cortana
finishes the dedicated cache entry type; **Church
independently verifies** (1) persistence across sessions,
(2) valid payloads, (3) cache hits, (4) failure behaviour,
and (5) unchanged C1 terrain caching; Jarvis performs the
final integration review. This document is that
verification. It is independent in the specific sense that
matters: the apparatus below is Church's own code, driving
the cache's public API from **separate OS processes**
against on-disk state — not a re-run of Cortana's in-module
unit tests, and not a reading of her handoff taken on trust.

**States under test.**

| state | commit | facetint storage |
|---|---|---|
| Baseline (interim fix) | `1adfae7` | facetint composite stored as `EntryType::Bake` under size-aware Bake validation |
| Final (§193 conversion) | `1ffa2f6` | dedicated `EntryType::Facetint` (tag `0x03`, `FACETINT_CACHE_FORMAT_VERSION = 1`); Bake reverted to the exact terrain-only contract |

`diskcache.rs` and `facetint.rs` are byte-identical from
`1ffa2f6` through current main (`b7697f5`, §202) — verified
by `git log 1ffa2f6..HEAD -- <both files>` returning empty —
so the Phase B verdict applies to main as it stands, not
just to the landing commit.

**Defect history, briefly.** §189 item 4 found the facetint
disk tier could never hit: the Bake contract fixed payloads
at exactly 1024² RGBA8, so the 512² composite was refused on
write and rejected on read (write result ignored) — every
session re-composited. `1adfae7` made Bake validation
size-aware (payload == width × height × 4 at the entry's own
dims). Dylan's §193 decision superseded that shape with a
dedicated entry type; `1ffa2f6` is the conversion.

## The contract under test (code-level)

Read from `diskcache.rs` at both states, not from the
handoff:

- **Write validation (HEAD).** `DiskCache::write` refuses:
  payload > 128 MiB cap; dims outside [1, 16384]; levels
  outside [1, 15]; and per type — Texture: payload !=
  computed mip-chain size; Bake: payload !=
  `BAKE_PAYLOAD_BYTES` (4,194,304); Facetint: levels != 1 or
  payload != width × height × 4. A refused write stores
  nothing and returns `false` (best-effort: the caller
  proceeds with its decoded/composited data).
- **Read validation (HEAD), in order:** file present and
  ≥ 128-byte header; header parses (magic `DOVC`, known
  type tag, known format code); **stored entry type ==
  expected type**; version == current version for that
  type; dims sane; Bake additionally pins 1024×1024,
  levels == 1; Facetint pins levels == 1; computed size ==
  stored `data_length` per type; file length == 128 +
  `data_length`; stored key hash == requested key hash;
  **§2.11.4 coupling** — Bake and Facetint entries whose
  stored texture version != current texture version are
  Stale; source/gradient hashes must match (else Stale);
  payload xxhash64 must match the header (else Corrupt).
  Any Invalid outcome deletes the entry — a corrupt entry
  is never re-read.
- **Startup sweep** rebuilds the entry map from the
  directory, deleting orphan temp files, files shorter
  than a header, unparseable headers, misplaced files, and
  version-mismatched entries; it versions Facetint entries
  against the Facetint format version (HEAD).
- **Stats split (C0, §122):** hits/misses are counted
  combined and per type; at HEAD the invariant is
  hits == texture + bake + facetint (same for misses).
  At the baseline there are no facetint counters — the
  composite's reads ride the bake counters.
- **Production seam (facetint.rs).** At HEAD both call
  sites use `EntryType::Facetint`: the read expectation
  carries `source_hash = combined_source_hash(mask hashes)`,
  gradient 0; on a miss the composite is written back
  best-effort with `texture_version =
  TEXTURE_CACHE_FORMAT_VERSION`, levels 1, Srgb. At the
  baseline both sites used `EntryType::Bake`.
- **Key premise for the migration claim.**
  `facetint.rs::tint_key_bytes` begins with facetint.rs's
  own `BAKE_MODEL_VERSION` byte, then donor + layers — it
  contains **no diskcache entry-type tag**. The facetint
  key hash is therefore identical across the conversion,
  which is what makes Cortana's "Bake-typed leftover reads
  as a type-mismatch miss and is deleted" claim testable
  at all (scenario S9 below reproduces exactly that
  situation: same key hash, Bake header, Facetint
  expectation).
- **C1 guard (§122/§128).** `free_space_guard_allows`
  implements floor = max(2 GiB, min(total/10, 4 GiB)) via
  the single `guard_floor_bytes` computation shared by the
  guard decision and the cache-open log line. The §124
  defect (uncapped 10% demanding 49.3 GB free on the
  phone's volume) is what the 4 GiB cap fixed; scenario S8
  pins the floor at four volume sizes, boundaries exact.

## Apparatus

- `examples/church_facetint_cache_probe.rs` (Church's
  worktrees only): a mode-driven probe over the cache's
  public API. Modes: `seed`, `verify`,
  `verify-facetint-miss`, `verify-stale`, `migrate`,
  `refusals`, `guard`, `dump`. **Every invocation is a
  separate OS process** — a `verify` hit is a fresh
  `DiskCache::open` (startup sweep included) in a new
  process, i.e. true cross-session persistence.
- One probe body builds against both states: a shared
  `church_probe/common.rs` (scenarios, payloads, keys,
  expectations) is `include!`d by a thin per-state variant
  file supplying only the state-specific items — at HEAD
  the facetint payload travels as `EntryType::Facetint`,
  at the baseline as `EntryType::Bake`, mirroring
  facetint.rs's own call sites at each commit. (A
  `--cfg`-via-RUSTFLAGS design was rejected: rustflags
  re-fingerprint the entire dependency tree and would have
  doubled the shared target dir.)
- Payloads are deterministic patterns regenerated
  independently in each process and compared byte-for-byte
  over the full payload (facetint 512² RGBA8 = 1,048,576 B;
  terrain bake 1024² RGBA8 = 4,194,304 B; texture 64²).
  Payload *content* correctness of the real composite was
  §189's verdict (byte-exact); this verification covers the
  storage contract at the composite's exact size.
- `church_facetint_cache_driver.sh` runs the battery,
  damaging entry files between processes (payload byte
  flip, truncation to 64 B, magic overwrite) and asserting
  file deletion/presence and header fields from outside
  the probe. Built binaries are copied to private paths
  before running (the §199 lesson: a co-tenant build once
  deleted a shared-target binary mid-pass).
- Disclosure: `diskcache` is a private module; the probe
  requires a one-word visibility change (`pub mod
  diskcache;`) applied **only in Church's worktrees,
  never committed**. Probe budget is 64 MiB (production
  opens with a larger budget; the budget value does not
  enter any of the five verified behaviours — eviction is
  outside Dylan's list and is covered by the module's own
  T20/T21 tests).
- Build discipline (§201): the main-menu compile held the
  reserved priority slot; these builds queued behind it
  and interrupted nothing.

## Phase A — baseline `1adfae7` (interim size-aware Bake)

**Runs (2026-11-30).** Driver battery `phase probe-base
baseline 2`: **DRIVER RESULT fails=0** — 67 probe CHECKs
passed, 0 failed; all 9 driver-level checks passed. Full
output: `base-phase.log` (baseline worktree) and
`~/workspace/church-facetint-runs/baseline/`.

- **S1 (persistence/hits/payloads).** Seed process wrote
  all 3 entries (`writes=3`, `bytes_written=5259264`);
  the separate verify process's startup sweep retained
  all 3, and every read hit with byte-identical payloads
  (facetint 512²×1, bake 1024²×1, texture). Verify
  session: `hits=4 misses=0`. The facetint entry file's
  mtime was unchanged by the verify process — served
  from disk, not rewritten.
- **Per-type split at the baseline:**
  `stats_bake_split` PASS — `bake_hits=3` (the facetint
  composite's 2 reads ride the bake counter, plus the
  terrain bake's 1), `texture_hits=1`. There are no
  facetint counters at this state, exactly as the
  contract section states.
- **S2 (header).** The facetint payload sits on disk as
  `type_tag=2` (Bake), `version=1`,
  `key_hash=0736997596d79c75`,
  `payload_hash=50225611c5b50a39` (== the hash of the
  written payload), `data_length=1048576`,
  `file_len=1048704` = 128 + data_length.
- **S3–S6 (failure behaviour).** Payload byte flip →
  miss, file deleted; truncation to 64 B → deleted;
  bad magic → deleted; changed source hash → miss
  classified Stale, file deleted. Terrain bake and
  texture unaffected in every damage scenario.
- **S7 (refusals, baseline shape).**
  `baseline_bake_accepts_512` PASS — size-aware Bake
  accepts the 512² facetint payload (the `1adfae7`
  behaviour under test); multi-level Bake refused;
  payload mismatched to its own dims refused; texture
  mip-mismatch and oversize dims refused. Only the one
  accepted entry was stored.
- **S8 (C1 guard).** All boundary checks pass (see
  Phase B — the guard body is shared code, identical
  expectations, identical result).

**Baseline binary provenance — a caught false artifact.**
The first baseline build this session exited 0 in
5.77 s and produced **no new binary**: with two
checkouts of the same package sharing one target dir,
cargo's mtime fingerprint considered the baseline
sources fresh against the HEAD build's fingerprint
record, and the file at the shared example path was
still the HEAD binary (md5-identical, and its STATS
line printed facetint counters the baseline
`CacheStats` does not have). That copy was discarded
unrun. The baseline sources were then touched and the
build forced (27m 42s, 10 Compiling lines, 0 errors):
the resulting binary's md5 differs from the HEAD
binary's, and its STATS line has the baseline shape
(no facetint fields). All Phase A results above are
from the forced-rebuild binary only. (The HEAD binary
was verified genuine the same way: built first, in
21m 28s with 0 errors, before any baseline build
touched the shared target.)

## Phase B — final `1ffa2f6` (dedicated Facetint type)

**Runs (2026-11-30).** Driver battery `phase probe-head
head 3`: **DRIVER RESULT fails=0** — 69 probe CHECKs
passed, 0 failed; all 9 driver-level checks passed.
Full output: `head-phase.log` (this worktree) and
`~/workspace/church-facetint-runs/head/`. Build: 0
errors in the full log (21m 28s). The §207 build
failures did not recur: the baseline's 30 E0753 errors
were the `//!` defect (fixed), and HEAD's extra ~8
E0599/E0609 errors were cascade from that same parse
failure — with `common.rs` parsing, the full log
contains no errors at all. No engine-side API problem
exists; the §207 API audit stands.

- **S1.** Seed `writes=3`; verify process (fresh
  `DiskCache::open`, sweep included) retained all 3
  entries; facetint hit + second hit, bake hit,
  texture hit, all byte-identical over the full
  payloads; `hits=4 misses=0`; facetint entry mtime
  unchanged by the verify process.
- **Per-type split at HEAD:** `stats_facetint_split`
  PASS — `facetint_hits=2 bake_hits=1 texture_hits=1`,
  and the C0 invariant holds (4 == 2 + 1 + 1; same
  shape for misses, 0 == 0).
- **S2 (header).** `type_tag=3` (Facetint),
  `version=1` (== `FACETINT_CACHE_FORMAT_VERSION`),
  `key_hash=0736997596d79c75` — **identical to the
  baseline's key hash for the same payload**, the
  migration premise — `payload_hash=50225611c5b50a39`,
  `texture_version=1`, 512×512×1, `data_length=1048576`,
  `file_len=1048704`.
- **S3.** Payload byte flip → facetint miss with
  `corrupt=1`, `facetint_misses=1`; file deleted;
  bake/texture still hit byte-identical.
- **S4/S5.** Truncation and bad magic → entry deleted
  (startup sweep or read path), facetint miss, other
  entries unaffected.
- **S6.** Changed source hash → miss classified
  **Stale** (`stale=1`, `corrupt=0`), file deleted.
- **S7 (refusals, HEAD shape).** All refused, nothing
  stored: Facetint with a 100-byte payload; multi-level
  Facetint; Facetint dims with a terrain-sized payload;
  **Bake at 512² (the §193 revert — Bake is
  terrain-only again)**; Bake 1024² with a short
  payload; texture mip-mismatch; oversize dims.
- **S8 (C1 guard, both states identical).** Floor
  exact at the boundaries: 4 GiB on a phone-class
  volume (492,939,230,208 B — the §124 cap), 2 GiB on
  20 GiB, 3 GiB on 30 GiB, still 4 GiB at 1 TiB; a
  write larger than the free space is refused;
  `BAKE_PAYLOAD_BYTES` == 4,194,304 and
  `HEADER_SIZE` == 128 confirmed at runtime.

**Migration battery (S9).** `migrate probe-base
probe-head`: **DRIVER RESULT fails=0** — all 7 probe
checks + the driver check passed. A directory seeded
by the **baseline binary** (facetint payload stored
as a Bake-typed 512² entry under the shared key hash)
was opened by the **HEAD binary**: the sweep retained
all 3 entries; the Bake-typed leftover was **not**
served under the Facetint expectation — a miss
counted as `facetint_misses=1`, class **Corrupt**
(type mismatch) — and the entry was deleted; a fresh
Facetint write under the same key succeeded and hit
byte-identical (self-healing), with the file present
again at the same path; the baseline-written terrain
bake and texture still hit unchanged under HEAD
(`hits=3 misses=1 corrupt=1`, split facetint 1 /
bake 1 / texture 1).

## Dylan's five items — verdicts

1. **Persistence across sessions — PASS.** At both
   states, `seed` and `verify` are separate OS
   processes; the verify process's fresh
   `DiskCache::open` (startup sweep included) retained
   every entry, and the facetint entry file's mtime
   was unchanged by the verify process — the hit was
   served from the on-disk entry, not a rewrite.
2. **Valid payloads — PASS.** Facetint (1,048,576 B),
   terrain bake (4,194,304 B), and texture payloads
   compare byte-identical across processes at both
   states; the on-disk header independently agrees
   (stored `payload_hash` == hash of the written
   payload, `data_length` and geometry exact,
   file length == 128 + `data_length`).
3. **Cache hits — PASS.** Verify sessions at both
   states: 4 hits, 0 misses, including a second
   facetint read. Per-type counters behave as the
   contract requires per state (HEAD: facetint 2 /
   bake 1 / texture 1 with the C0 split invariant
   holding; baseline: the composite's hits ride the
   bake counter, 3 / 1).
4. **Failure behaviour — PASS.** Corrupted payload →
   miss (class Corrupt) and the entry file is
   deleted, never re-read; truncated and bad-magic
   entries are deleted; a changed source hash → miss
   classified Stale and deleted; every refused write
   shape stores nothing; and the cross-version case
   (Bake-typed leftover under a Facetint expectation)
   misses as Corrupt, deletes, and self-heals under
   the same key. Other entries are unaffected in
   every damage scenario.
5. **Unchanged C1 terrain caching — PASS.** The
   terrain bake contract is intact at both states and
   across them: 1024² payload writes and hits
   byte-identical, a baseline-written bake still hits
   under HEAD, `BAKE_PAYLOAD_BYTES` is exactly
   4,194,304, and the free-space guard's floor is
   exact at all four probed volume sizes (the 4 GiB
   cap included). This is the desktop storage
   contract; C1's phone validation stands at §128
   and is not re-claimed here.

## Cortana's claims (§193 addendum) — checklist

- **Dedicated `EntryType::Facetint`, tag `0x03`** —
  CONFIRMED. `ENTRY_TYPE_FACETINT = 0x03` in source;
  the seeded entry's on-disk header carries
  `type_tag=3`.
- **`FACETINT_CACHE_FORMAT_VERSION = 1`** —
  CONFIRMED. The constant is 1 in source; the seeded
  entry's header carries `version=1`; the startup
  sweep retained the entries across processes.
- **Size-aware payload rule scoped to Facetint only;
  Bake reverted to the exact terrain-only contract**
  — CONFIRMED behaviourally at both states. HEAD
  refuses a 512² Bake write outright
  (`refuse_bake_512`) and refuses Facetint payloads
  that disagree with the entry's own dims or carry
  more than one level; the baseline binary shows the
  interim shape for contrast (size-aware Bake accepts
  512² — `baseline_bake_accepts_512`).
- **rev2 §2.11.4 texture-version coupling applies to
  Facetint** — VERIFIED BY INSPECTION, live trip
  UNPROVEN. The read path compares the stored texture
  version for Bake and Facetint alike (code read at
  both states), and the sibling Stale path is proven
  live (S6, source hash). A live coupling trip needs
  a cache opened at a bumped texture version, which
  the public API does not expose
  (`open_at_versions` is `#[cfg(test)]`-only) — see
  Limits. Not claimed beyond this.
- **Round-trip behaviour (write → cross-process read,
  byte-identical)** — CONFIRMED (S1 at both states).
- **Migration claim: a Bake-typed leftover under the
  same key hash reads as a type-mismatch miss and is
  deleted** — CONFIRMED (migration battery: miss
  counted as a facetint miss, class Corrupt; entry
  deleted; fresh Facetint write under the same key
  hits; terrain and texture entries written by the
  baseline binary are undisturbed).

## Limits

- The §2.11.4 texture-version coupling for Facetint is
  verified by code inspection (read path compares the
  stored texture version for Bake and Facetint alike) and
  by the Stale sibling path (S6, source-hash); a live
  coupling trip needs a cache opened at a bumped texture
  version, which the public API does not expose
  (`open_at_versions` is `#[cfg(test)]`-only). Cortana's
  in-module sweep test covers version discipline for the
  Facetint format version itself.
- Desktop only; nothing here is phone evidence. The C1
  terrain contract's phone validation stands at §128 and
  is not re-claimed.
- Eviction/LRU behaviour, concurrent writers, and the
  free-space guard's live statvfs path are outside
  Dylan's five items; S8 pins the guard's arithmetic, and
  every probe write passed through the live guard on this
  machine's volume without a refusal.
