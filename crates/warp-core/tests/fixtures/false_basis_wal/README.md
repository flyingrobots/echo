<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Frozen WAL with commits on a false basis

A filesystem WAL written by Echo's own writer **before it compared the application basis of a fixed operation with the state** (flyingrobots/echo#1859). Four of its commits rest on a statement about their node that was not true. The version that wrote it could not open it again. Later versions must open it with the outcomes, the attempt and the state in `expected.txt`, and report those four commits.

**Do not regenerate these files with a newer writer.** It refuses the four requests, so it cannot write this log.

| File                                          | Bytes  | SHA-256                                                            |
| --------------------------------------------- | ------ | ------------------------------------------------------------------ |
| `segments/segment-00000000000000000001.ecwal` | 142285 | `d0525de15c1cd92831ec033f0404b736153ab00778ed0386d652fd738ee8bb55` |
| `writer-epochs.ecwal`                         | 231    | `bdef26980af969e059f52c3a212ade94cc26329083020b8bd1119313877efc61` |

## Provenance

Written on 2026-12-24 by `main` at `3f71dd7cc`, by a throwaway test beside `crates/warp-core/src/trusted_runtime_host/effect_tick_tests/recorded_refusals.rs` that was not committed. Two runs gave the same segment. The host was that file's `Rig` on `mixed_state()`. These are its Ticks, with the names of `expected.txt`:

1. `honest-first`: a creation.
2. `false-write`: a write that expects `hello`, which the node holds, and states another value.
3. `honest-write`: a write over it.
4. `false-creation`: a creation of an absent node that states that the node and its attachment exist. `honest-beside` commits with it.
5. `honest-winner` and `false-loser`: two writes of one node. The first commits, and the second loses the conflict.
6. `false-winner` and `honest-loser`: the same the other way round.
7. `violator`, `false-pending` and `read`: a fault makes the first one violate, so the unit aborts and an attempt record holds the other two pending.
8. `false-pending` and `read` commit.
9. `honest-last`: a creation.

Each line of `expected.txt` has the submission, its outcome, and the commit and the receipt digest of the Tick that decided it. The line `state` has the frontier tick, the commit and the state root, and `attempts` the number of attempt records. The writer printed them before it stopped.

The runtime lock file `writer-epoch.lock` is not retained; the WAL recreates it.

Used by the tests in `crates/warp-core/src/trusted_runtime_host/effect_tick_tests/false_basis_log.rs`.
