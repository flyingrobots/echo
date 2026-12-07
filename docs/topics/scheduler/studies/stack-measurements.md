---
kind: study
title: Stack measurements on main
date: "2026-12-05"
commit: 3a5ff0fdefbed5527659858da4b38deaf75c8163
machine: Apple M5 Pro, 18 cores, macOS (shared with other build jobs)
toolchain: Rust 1.96.0, release profile
reproduce:
    - git checkout 3a5ff0fdefbed5527659858da4b38deaf75c8163
    - cargo bench -p warp-core --features native_rule_bootstrap,trusted_runtime,application_root_profile --bench scene_fixtures
    - cargo bench -p warp-core --features native_rule_bootstrap,trusted_runtime,application_root_profile --bench game_scenes
    - git checkout b60f5317fa983897f3bcde212b792106067e76c8
    - cargo bench -p warp-benches --bench scheduler_workers
    - git checkout 877ee372d14af599178ce5cd148aa6c54036011e
    - ECHO_F5_WAL_DIR="$(mktemp -d)" cargo bench -p warp-core --bench f5_durability --features native_rule_bootstrap,trusted_runtime,application_root_profile
    - git checkout b7875af59d0c94f84b2e9d3734829c7bc947b91b
    - cargo test -p echo-alloc-witness --release --test tick_allocation_census -- --ignored --nocapture
    - git checkout 106e9b068c054c09d5169cb747158b031999b22a
    - cargo bench -p warp-benches --bench scheduler_conflict_blame
data: []
spec: docs/spec/scheduler-warp-core.md
status: current
variants:
    - name: main
      revision: 3a5ff0fdefbed5527659858da4b38deaf75c8163 (F5 append and replay, F6 game scenes)
      data: []
    - name: worker-sweep-port
      revision: b60f5317fa983897f3bcde212b792106067e76c8, 3a5ff0fd plus the scheduler_workers bench port (flyingrobots/echo#1428); also the inline side of the single-worker A/B
      data: []
    - name: worker-sweep-port-spawned
      revision: b60f5317fa983897f3bcde212b792106067e76c8 with the workers == 1 inline branch temporarily disabled (spawned-thread side of the A/B); the patch was not kept, so this variant and the A/B table cannot be reproduced from the repository
      data: []
    - name: f5-durability-port
      revision: 877ee372d14af599178ce5cd148aa6c54036011e, 3a5ff0fd plus the f5_durability bench port (flyingrobots/echo#1429)
      data: []
    - name: allocation-census-port
      revision: b7875af59d0c94f84b2e9d3734829c7bc947b91b, 3a5ff0fd plus the tick_allocation_census test port (flyingrobots/echo#1430)
      data: []
    - name: conflict-heavy
      revision: 106e9b068c054c09d5169cb747158b031999b22a (main, after the lazy-blockers work added scheduler_conflict_blame)
      data: []
---

<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Stack measurements on main

This study re-runs the measurements first taken on the `claude/measure-stack`
branch (2026-10-19 to 2026-10-21, `docs/studies/stack-on-main.md` and
`docs/studies/stack-on-main/` there) against
current main. Every table names the command, the date, the Echo commit and the
host. The October numbers are quoted only where a reader needs the comparison,
and are labeled with their own revision.

Tracking: flyingrobots/echo#1426, under flyingrobots/echo#1427.

## Conditions

- Host: Apple M5 Pro, 18 cores, macOS. Toolchain 1.96.0, release profile.
- The host was shared with other build jobs during every run (load average
  about 10 on 18 cores at 2026-12-05 12:51 UTC). Treat differences under about
  15% as noise; the F6 tail percentiles are the most affected.
- Base commit: main `3a5ff0fd` (2026-12-05). Sections that name a port
  branch ran benches from that branch, which adds bench and test targets
  only; the F5 append and replay, F6 and conflict-heavy sections ran benches
  already on main, with no port. Their raw summary lines are in the comments
  of the pull request that adds this page.
- Rounds: F5 and F5 durability report the upper median of five validated
  rounds; the worker sweep measures 15 ticks per row (this page shows p50;
  p90 is in the pull request for flyingrobots/echo#1420); F6 runs
  600 frames per scene.

## Engine tick commit, worker sweep

`cargo bench -p warp-benches --bench scheduler_workers`, 2026-12-05, main
`3a5ff0fd` + `b60f5317` (flyingrobots/echo#1428). Commit p50 ms.

| rewrites | hashes/rewrite | 1 worker |       2 |       4 |       8 |     16 |     18 |     32 |     64 |    128 |    256 |
| -------: | -------------: | -------: | ------: | ------: | ------: | -----: | -----: | -----: | -----: | -----: | -----: |
|        1 |              0 |    0.007 |   0.004 |   0.004 |   0.004 |  0.004 |  0.004 |  0.004 |  0.004 |  0.004 |  0.004 |
|      100 |              0 |    0.137 |   0.192 |   0.240 |   0.241 |  0.343 |  0.360 |  0.517 |  0.867 |  1.198 |  1.187 |
|      100 |            100 |    0.727 |   0.482 |   0.428 |   0.382 |  0.398 |  0.425 |  0.558 |  0.907 |  1.152 |  1.233 |
|      100 |           1000 |    6.519 |   3.272 |   1.857 |   1.136 |  0.840 |  0.850 |  0.966 |  1.262 |  1.386 |  1.456 |
|    10000 |              0 |   27.125 |  27.844 |  27.311 |  28.251 | 28.250 | 27.171 | 25.800 | 24.827 | 24.854 | 27.020 |
|    10000 |            100 |   85.819 |  59.127 |  43.404 |  36.323 | 31.615 | 30.337 | 30.342 | 30.689 | 29.332 | 29.134 |
|    10000 |           1000 |  719.280 | 330.185 | 175.526 | 114.580 | 86.240 | 80.945 | 75.866 | 66.881 | 66.857 | 66.550 |

Reading: with no per-rewrite work, extra workers cost more than they save at
100 rewrites and do nothing at 10,000; the commit itself is serial. With real
work per rewrite, workers pay off up to about the core count. October, at
`21c6531e` (both speedups): 10,000 x 0 x 1 worker was 21.819 ms; today 27.125
ms on a loaded host, 22.177 ms in the quieter A/B run below.

## F5 append and replay

`cargo bench -p warp-core --features native_rule_bootstrap,trusted_runtime,application_root_profile --bench scene_fixtures`,
2026-12-05, main `3a5ff0fd`.

| tier | profile              | append p50 ms | replay p50 ms | Oct `21c6531e` append / replay |
| ---- | -------------------- | ------------: | ------------: | -----------------------------: |
| S    | legacy-reachable-v1  |         14.85 |         11.26 |                  12.37 / 10.41 |
| M    | legacy-reachable-v1  |       6636.32 |       6310.60 |              5571.63 / 5684.04 |
| S    | application-radix-v0 |          5.03 |          2.74 |                    4.90 / 2.73 |
| M    | application-radix-v0 |        175.01 |        104.37 |                167.46 / 100.06 |

## F5 tier M with durability

`ECHO_F5_WAL_DIR="$(mktemp -d)" cargo bench -p warp-core --bench f5_durability --features native_rule_bootstrap,trusted_runtime,application_root_profile`,
2026-12-05, main `3a5ff0fd` + `877ee372` (flyingrobots/echo#1429).

| profile              | durability     | append p50 ms | per-append p50 ms | WAL bytes max |
| -------------------- | -------------- | ------------: | ----------------: | ------------: |
| legacy-reachable-v1  | none           |       6469.48 |            1.3011 |             - |
| application-radix-v0 | none           |        214.56 |            0.0383 |             - |
| legacy-reachable-v1  | in-memory-wal  |       7311.05 |            1.3465 |             - |
| application-radix-v0 | in-memory-wal  |        691.80 |            0.1369 |             - |
| legacy-reachable-v1  | filesystem-wal |      26344.41 |            5.0538 |      20760256 |
| application-radix-v0 | filesystem-wal |      19393.64 |            3.9632 |      20760256 |

Every row's census after tier M: 5033 fixture nodes, 5001 other nodes, 5032
fixture edges, 5000 other edges, 5000 fixture and 5000 other node
attachments, no edge attachments, the same as in October. The filesystem WAL
still dominates: about 4 to 5 ms per append (5.05 legacy, 3.96 radix).

## Allocations per committed engine tick

`cargo test -p echo-alloc-witness --release --test tick_allocation_census -- --ignored --nocapture`,
2026-12-05, main `3a5ff0fd` + `b7875af5` (flyingrobots/echo#1430). The bytes
are bytes requested, not live bytes.

| rewrites |    tick | allocations |     bytes | allocs/rewrite | bytes/rewrite | Oct allocs/rewrite | Oct bytes/rewrite |
| -------: | ------: | ----------: | --------: | -------------: | ------------: | -----------------: | ----------------: |
|      100 |       1 |         637 |   1182792 |           6.37 |       11827.9 |              16.26 |           18090.2 |
|      100 | 2, 3, 4 |         603 |   1009816 |           6.03 |       10098.2 |              15.92 |           16204.0 |
|    10000 |       1 |       46393 | 128602944 |           4.64 |       12860.3 |              13.86 |           19293.8 |
|    10000 | 2, 3, 4 |       44703 | 110802464 |           4.47 |       11080.2 |              13.69 |           17353.8 |

Since the October stack tip, allocation calls per rewrite fell by 61% to
67%, and bytes per rewrite by 33% to 38%.

## F6 game scenes

`cargo bench -p warp-core --features native_rule_bootstrap,trusted_runtime,application_root_profile --bench game_scenes`,
2026-12-05, main `3a5ff0fd`. All six runs were `class=valid`. The F6 bench on
main has changed since October (it now validates the whole game graph and
reports only measured phases), so the October column is context, not a
like-for-like comparison.

| scene   | profile              | frame p50 ms |  p99 ms |  max ms | over 16.7 ms | replay ms | Oct `21c6531e` p50 |
| ------- | -------------------- | -----------: | ------: | ------: | -----------: | --------: | -----------------: |
| arena   | legacy-reachable-v1  |        2.432 |   3.025 |   3.474 |            0 |     651.9 |              2.291 |
| arena   | application-radix-v0 |        2.116 |   2.555 |   2.676 |            0 |     363.7 |              1.798 |
| bullets | legacy-reachable-v1  |       20.819 |  86.878 | 164.582 |          555 |    4129.9 |             13.901 |
| bullets | application-radix-v0 |       15.357 |  37.065 |  67.078 |          260 |    2587.0 |             12.583 |
| pile    | legacy-reachable-v1  |       89.390 | 201.350 | 393.741 |          577 |   21471.4 |             83.515 |
| pile    | application-radix-v0 |      101.362 | 370.745 | 561.624 |          572 |   23322.7 |             80.627 |

The bullets and pile scenes are slower than in October and their tails are
much longer. The loaded host explains some of the tail; it does not obviously
explain the bullets p50 rising by half. That is a lead for a follow-up, not a
finding: re-run on an idle host before attributing it.

## Conflict-heavy engine ticks

`cargo bench -p warp-benches --bench scheduler_conflict_blame`, 2026-12-05,
main `106e9b06` (the bench arrived with the lazy-blockers work, `8a637afe`).
Commit p50 ms by share of rewrites that overlap.

| rewrites |    0% |   10% |  50% |  90% |
| -------: | ----: | ----: | ---: | ---: |
|     1000 |  0.96 |  0.82 | 0.57 | 0.39 |
|     3000 |  2.73 |  2.85 | 2.31 | 1.66 |
|    10000 | 10.20 | 10.63 | 8.12 | 6.50 |

## The two commit-path speedups

Both changes from the branch are already on main; neither needed a port.

- Hash the patch digest once; sort slots and ops once (`21c6531e` on the
  branch): on main as `747f320c` (2026-10-20). The "gather then hash once"
  half was later replaced by bounded staged hashing in `ddcc1633`
  (2026-11-08), so a 32 MiB payload no longer doubles live memory; the golden
  vectors and `staged_hashing_matches_the_gathered_input_across_stage_boundaries`
  pin the digest. Ruling: flyingrobots/echo#1423.
- Run a single execution worker on the calling thread (`af3c3e7c`): on main
  as `d578e157` (2026-10-20), documented in `5d97ab09`. A/B on 2026-12-05,
  main `3a5ff0fd` + `b60f5317`, with the `workers == 1` branch temporarily
  disabled (not committed). Ruling: flyingrobots/echo#1424. The patch was
  not kept, so the spawned-thread column cannot be reproduced from the
  repository; treat it as a recorded observation.

| measurement (1 worker)                                     | inline (shipped) | spawned thread |
| ---------------------------------------------------------- | ---------------: | -------------: |
| commit p50, 1 rewrite                                      |         0.006 ms |       0.032 ms |
| commit p50, 100 rewrites                                   |         0.126 ms |       0.169 ms |
| commit p50, 100 rewrites x 100 hashes                      |         0.672 ms |       0.748 ms |
| commit p50, 10,000 rewrites                                |        22.177 ms |      27.976 ms |
| commit p50, 10,000 rewrites x 100 hashes                   |        74.909 ms |      86.762 ms |
| F5 tier M application-radix-v0, mean append over 10 rounds |        179.94 ms |      266.52 ms |

## Not carried over

- The branch's raw logs, campaign scripts and ledger generator: they describe
  revisions about 1,700 commits behind main.
- Sampling profiles: `scene_fixtures_profile` (flyingrobots/echo#1428) is the
  driver for taking them again.
