---
kind: study
title: Footprint blockers from an owner index
date: "2026-12-05"
commit: 3a5ff0fdefbed5527659858da4b38deaf75c8163
machine: Apple M5 Pro, macOS
toolchain: Rust 1.96.0, release profile
reproduce:
    - git checkout 3a5ff0fdefbed5527659858da4b38deaf75c8163
    - git checkout 8a637afe7b7f5729a9f1686f8c6270d17db7077a -- crates/warp-benches
    - cargo bench -p warp-benches --bench scheduler_conflict_blame
    - git checkout 8a637afe7b7f5729a9f1686f8c6270d17db7077a
    - cargo bench -p warp-benches --bench scheduler_conflict_blame
    - cargo test -p warp-core --lib -- blocker_index range_tests
data:
    - lazy-blockers/bench-main.txt
    - lazy-blockers/bench-index.txt
spec: docs/spec/scheduler-warp-core.md
status: current
variants:
    - name: main
      revision: 3a5ff0fdefbed5527659858da4b38deaf75c8163 plus crates/warp-benches from 8a637afe7b7f5729a9f1686f8c6270d17db7077a (the benchmark only)
      data: [lazy-blockers/bench-main.txt]
    - name: index
      revision: 8a637afe7b7f5729a9f1686f8c6270d17db7077a
      data: [lazy-blockers/bench-index.txt]
---

<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Study: footprint blockers from an owner index

**Reader:** a maintainer changing the scheduler, the tick receipt, or the
conflict predicate.

## Result

An engine tick records, for each rejected rewrite, which accepted rewrites
blocked it (`TickReceipt::blocked_by`). It used to find them by comparing
the rejected footprint with every accepted one: rejected × accepted
comparisons per contended tick. It now looks the rejected footprint's keys up
in a tick-local index of which accepted entries claim each key. The recorded
lists are the same, so receipts, retained provenance bytes, receipt digests,
commit hashes and host outcomes (`IntentOutcome::Rejected.blocked_by`) do not
change.

Commit p50 from `cargo bench -p warp-benches --bench scheduler_conflict_blame`
(15 ticks per row, release build, Rust 1.96, Apple M5 Pro). Both columns were
measured on the same base, Echo `main` at `3a5ff0fd`; "main" is that commit
with only the benchmark added.

| Rewrites | Contended | Rejected |  main p50 | index p50 |
| -------: | --------: | -------: | --------: | --------: |
|    1,000 |        0% |        0 |   0.72 ms |   0.79 ms |
|    1,000 |       50% |      499 |   2.74 ms |   0.61 ms |
|    3,000 |       50% |    1,499 |  25.33 ms |   2.69 ms |
|   10,000 |        0% |        0 |  11.46 ms |  12.71 ms |
|   10,000 |       10% |      999 | 108.85 ms |  13.56 ms |
|   10,000 |       50% |    4,999 | 291.45 ms |   9.78 ms |
|   10,000 |       90% |    8,999 | 123.93 ms |   6.83 ms |

Full tables: [`lazy-blockers/bench-main.txt`](lazy-blockers/bench-main.txt)
and [`lazy-blockers/bench-index.txt`](lazy-blockers/bench-index.txt). The
uncontended rows differ by run-to-run noise: an uncontended tick builds no
index.

## How it works

`Engine::reserve_for_receipt` reserves candidates in canonical order. On the
first rejection of a tick it builds a `BlockerIndex` from the entries
accepted so far, then adds each later accepted entry once. For a rejected
footprint it collects the owners of each key under the same arms as
`footprints_conflict` and `RadixScheduler::has_conflict`:

- a node, edge, outgoing-edge range or attachment write meets prior writes
  and reads of that key;
- a read meets prior writes;
- any boundary port (`b_in` or `b_out`) meets any prior port claim.

It then sorts and removes repeats. A query costs `O(F log K + H log H)`, where
`F` is the rejected footprint's size, `K` the number of indexed keys, and `H`
the owner hits before removing repeats. One accepted entry can be hit through
several keys, and a write to a key many accepted rewrites read is blocked by
all of them, so `H` is at least the output size.

The three predicates must stay in step: a change to one arm changes all
three.

## Evidence

In `crates/warp-core/src/engine_impl/blocker_index_tests.rs`:

- `the_index_names_exactly_the_pairwise_blockers`: 2,000 random ticks over
  every claim kind, two warps sharing local ids, empty-range claims and ports
  appearing as input in one entry and output in another; the index must equal
  the pairwise scan.
- `recorded_blockers_equal_the_pairwise_scan_over_random_ticks`: 400 random
  contended engine ticks; every recorded `blocked_by` list must equal the
  pairwise scan over the footprints recomputed from the tick's starting state.
- `many_accepted_readers_all_block_one_writer`.

Mutants, each killed by these tests: drop the node write-versus-read arm, the
edge read arm, the range write-versus-read arm or the attachment arm; ignore
`b_out` on lookup; skip the sort; skip removing repeats.

## History

An earlier probe (`claude/lazy-blockers`, 3849c414) stopped recording
blockers and derived them on demand from the tick's starting state. That
emptied the host's `IntentOutcome::Rejected.blocked_by` and changed retained
provenance bytes. The index keeps the recorded lists and gets the same
speed-up.

## Reproduce

The frontmatter lists the full sequence. The "main" column is
`3a5ff0fd` with only the benchmark (`crates/warp-benches` from `8a637afe`)
added; the "index" column is `8a637afe`, the commit that added the index.
On each revision:

```sh
cargo bench -p warp-benches --bench scheduler_conflict_blame
cargo test -p warp-core --lib -- blocker_index range_tests
```

The test command applies only to `8a637afe` and later; the base revision has
no blocker index tests.
