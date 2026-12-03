# ReplaceRange cost harness (echo#1124)

A measurement harness, not product code. It runs the revised rope
`ReplaceRange` package through Echo's public `EffectPackageHost` (package
admission, invocation admission, recording frame, metered `edict.core-cost/v2`
evaluation) over jedit's 58 schema-2 runtime cases. It reports each case's
runtime charge in total and broken down by scope: every helper call
(`call:<helper>`), every fold's loop (`fold:<step helper>`) and every effect
instruction (`effect.<kind>:<local>`), each with its inclusive charge, its own
(self) charge and how often it ran.

It is a separate Cargo workspace. It turns on two warp-core features that
exist only for it:

- `cost_profile` records the attribution. It changes no charge.
- `measurement_ceilings` lifts four limits so that a package over them can be
  admitted and run to completion: the frame's step ceiling (1,048,576), the
  frame and read-session allocation ceiling (16 MiB), the allocation the
  package declares (16 MiB here), and the runtime's program node budget
  (`MAX_PROGRAM_NODES`, 65,536).

Each case runs twice: under today's ceilings (1,048,576 steps, 16 MiB) and
under the package's static bound (422,569,326 steps, 266,680,880 bytes).

## Inputs

| Input | Commit |
| --- | --- |
| Rope source | flyingrobots/jedit `67a85dc4` (#410), with the lawpack re-pinned by `rope-build.mjs` |
| Compiler | flyingrobots/amblicit `fcf54590`: #416 (`b92a9a7d`) plus a request dump hook |
| Lowerer, provider components, runtime | flyingrobots/echo `fc3fae38` (#1235) plus this harness |

The compiler cannot finish the build itself: its call to the provider lowerer
component runs out of fuel (`FuelExhausted during Lower`). It writes the exact
lowering request, which `replace_range_measure` in the lowerer's tests lowers
natively. The package is 778,198 bytes, identity
`echo:operation-package:v1` of `out/package.cbor`.

## Reproduce

```sh
experiments/replace-range-cost/reproduce.sh <jedit worktree> <amblicit binary> <out dir> <steps> <bytes>
```

`<steps>` and `<bytes>` are the package's exact static minimums. The
compiler prints them (`shared-read Core work steps=…, allocatedBytes=…
exceeds operation budget`) when `build-request.sh` runs with a lower
budget. Each case also records its proposed effects in canonical order and
whether Echo derives a patch from them.

## Re-measure after jedit#296 cuts (2026-12-02)

jedit `0c41ce4` (PR #410) has exact static minimums of 316,539,102 steps and
190,891,987 allocated bytes, down from 422,569,326 and 266,680,880 (-25.1%
and -28.4%; 71% of 256 MiB). Over the 60 cases (59 executed), its outcomes, sorted effect
sets and derivation results equal those of jedit `16cce51` (the old sources
with the same two new equal-content rows). With the repeat check simply
removed, Echo refuses those two rows (DuplicateEffectTarget and
ContentIdentityConflict). The largest runtime charge falls to 9,861,535
steps and 16,488,595 bytes (`middle-ascii-insert`: 11,812,643 to 4,630,459
steps). Derivation ended in `SchemaViolation` for every completed case. The cause was
the package's lawpack, not this harness: it did not declare or read the
Buffer's `acceptedHostBasis` edge or the anchor's `Import` (jedit#427). At jedit
`55d56d0` all 11 committed cases derive a patch, and their effect counts equal
the fixture model's. The static bound is unchanged.

## Results (2026-12-02)

Runtime admission without `measurement_ceilings` refuses the package before
any case runs: the runtime's typing of the pure helpers needs 176,081 program
nodes and the budget is 65,536 (`effect-program.compiled-binding`).

With the limits lifted, 54 of the 58 cases run (one has no Buffer node; three
are refused before evaluation). All 54 run within the package's static bound.
Under today's ceilings, 48 exceed 1,048,576 steps; the other 6 end in an early
authored obstruction. Nine cases complete:

| Case | Steps | Allocated bytes | Read bytes | Write bytes |
| --- | ---: | ---: | ---: | ---: |
| empty-unicode-insert | 11,269,184 | 30,685,070 | 1,035 | 675 |
| middle-ascii-insert | 11,812,643 | 30,902,227 | 2,327 | 1,027 |
| whole-buffer-delete | 11,630,340 | 30,580,508 | 1,441 | 458 |
| unicode-replacement | 11,820,059 | 30,910,536 | 2,332 | 1,027 |
| cross-leaf-rebalance | 16,277,855 | 32,890,811 | 19,952 | 6,632 |
| replacement-larger-than-leaf | 13,208,759 | 30,845,107 | 1,453 | 5,326 |
| shared-head-two-buffers | 11,675,029 | 30,637,987 | 1,441 | 674 |
| equal-leaf-second-position | 11,811,575 | 30,891,143 | 2,184 | 1,032 |
| constructor-4097-bytes | 12,740,010 | 30,895,187 | 1,037 | 5,215 |

The largest charge of any case is 16,945,133 steps and 35,856,341 allocated
bytes. These are runtime charges on small fixture texts, not worst cases.

Where the charge goes, for `middle-ascii-insert`:

| Scope (source) | Runs | Steps | Allocated bytes |
| --- | ---: | ---: | ---: |
| `fold:seenStep` (Proposal.edict:124), self | 144 | 6,416,328 (54.3%) | 17,625,600 (57.0%) |
| `fold:emitStep` (Proposal.edict:138), inclusive | 1 | 6,762,631 (57.2%) | 18,822,505 (60.9%) |
| `fold:branchIdStep` (Proposal.edict:80), inclusive | 1 | 1,916,098 (16.2%) | 3,911,713 (12.7%) |
| `fold:compareStep` (Build.edict:185), inclusive | 1 | 1,672,320 (14.2%) | 3,953,152 (12.8%) |
| `fold:findStep` (Rope.edict:278), inclusive | 68 | 916,696 (7.8%) | 3,138,276 (10.2%) |
| `call:view` (Rope), self | 3,888 | 1,005,376 (8.5%) | 1,458,240 (4.7%) |
| `call:node` (Rope), self | 919 | 765,935 (6.5%) | 3,435,516 (11.1%) |

A fold always runs its full literal bound, so the charge barely depends on the
text. The duplicate check in `emitStep` runs `seenStep` 144 times for each of
144 candidates (20,736 iterations), whatever the edit. Removing it lowers the
static bound by 8,649,360 steps (2.0%) and 23,028,768 bytes (8.6%), to
413,919,966 steps and 243,652,112 bytes.

The whole run (116 evaluations, 639,516,827 steps) takes 5.6 s on the
workstation, about 118 million steps a second, with a peak resident size of
56 MB for the harness process.

## Aperture

Runtime charges come from jedit's fixture rows, whose texts are a few bytes.
They do not show the worst case, which the static bound covers. The harness
aperture grants a typed read of every case node.
