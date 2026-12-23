<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Runtime Constellation

Echo is a deterministic WARP runtime over witnessed causal history. This map
keeps repository names subordinate to that boundary and makes transitional
components carry an explicit exit condition.

## Ownership Map

| Surface                               | Durable owner               | Posture                                                                                               | Boundary                                                                                                                                                                                                     |
| ------------------------------------- | --------------------------- | ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Echo / `warp-core`                    | Echo                        | Keep cohesive and private                                                                             | Causal admission, scheduling, settlement, receipts, readings, retention coordinates, WAL/WSC integration                                                                                                     |
| `echo-file-aperture`                  | Echo                        | Keep                                                                                                  | File-site identity, explicit basis, admission, stale-basis posture, and materialization evidence; never host path or filesystem ownership. See [File aperture](FileAperture.md)                              |
| `echo-file-aperture-runtime`          | Echo                        | Keep; not finished                                                                                    | The file-aperture contract over a trusted runtime host, with its log and genesis record. It gives an application no type of `warp-core`. See [its README](../../crates/echo-file-aperture-runtime/README.md) |
| `warp-geom`                           | Bunny                       | Transitional; extract then delete                                                                     | Pure reusable math, geometry, queries, meshes, and graphics schemas move to Bunny                                                                                                                            |
| `warp-math`                           | Bunny and Echo adapters     | Transitional                                                                                          | Reusable deterministic numerics move to Bunny; Echo retains causal use and compatibility adapters only where needed                                                                                          |
| `echo-scene-port`, `echo-scene-codec` | No Echo owner               | Retire after evidence extraction                                                                      | Preserve numeric parity and CBOR security gates; discard the renderer-shaped protocol                                                                                                                        |
| `@echo/renderer-three`                | No Echo owner               | Retire with the scene lane                                                                            | Three.js presentation is not Echo runtime substrate                                                                                                                                                          |
| `warp-wasm` WARP DRIVE scaffold       | No durable owner            | Retire when [WARP DRIVE scaffold replacement conformance](#warp-drive-scaffold-exit-condition) passes | A synthetic query bridge must not masquerade as the filesystem contract                                                                                                                                      |
| WARP DRIVE                            | WARP DRIVE                  | External consumer                                                                                     | POSIX/FUSE presentation and host I/O; consumes the versioned, in-process [file-aperture contract](FileAperture.md)                                                                                           |
| Continuum                             | Continuum                   | External protocol                                                                                     | Lawful causal-history exchange; transport arrival is not Echo admission                                                                                                                                      |
| Wesley / Ambyte                       | Their compiler repositories | External compilers                                                                                    | Authored contracts and rules lower into generated Echo packages; application nouns remain outside Echo core                                                                                                  |
| `warp-ttd`                            | `warp-ttd`                  | External observer/tooling                                                                             | Time-travel and debugger product concerns consume witnessed history; they are not Echo runtime authority                                                                                                     |

## `warp-core` Extraction Threshold

Size alone is not an extraction criterion. Keep optic admission, scheduler
authority, settlement, receipts, and runtime execution together until a leaf
has all of the following:

- a stable contract independent of engine internals;
- two real consumers with different ownership needs;
- executable compatibility and determinism witnesses; and
- no transfer of tick, admission, WAL, or recovery authority.

The first plausible leaf is the canonical WSC row/codec/storage boundary because
`NodeRow`, `EdgeRow`, and `AttRow` already have fixed representations and both
runtime and tooling need them. It should be extracted only when the second
consumer is real, not to make `warp-core` look smaller.

## Bunny Numeric Boundary

Bunny 0.6.0 owns Echo's signed Q32.32 arithmetic and conversion algorithms.
`warp-math` exposes its checked `FixedQ32_32` foundation and delegates existing
`DFix64` saturation and motion-payload conversions to Bunny. Raw `i64` golden
vectors, IEEE conversion bits, and literal payload bytes define the compatibility
boundary; see the [normative math policy](../determinism/SPEC_DETERMINISTIC_MATH.md).
This integration does not introduce an executable fixed-point Ambyte profile.

Further geometry extraction must preserve:

- inclusive AABB contact semantics;
- canonical pair ordering;
- deterministic broad-phase traversal; and
- explicit swept-bound sampling rules.

Pure vectors, matrices, quaternions, transforms, AABBs, overlap, raycast, sweep,
contact, broad-phase, mesh, and graphics-schema concerns belong in Bunny. Echo
ticks, worldlines, causal bases, admissions, receipts, retention, and
provenance do not.

The existing `echo-wasm-abi` float-to-fixed helper deliberately retains truncation
as a legacy compatibility API. Canonical Bunny conversion uses ties-to-even; a
distinguishing golden vector keeps this policy difference explicit. This scalar
integration does not claim complete geometry or Rust/JavaScript scene parity.

## Scene Evidence Exit Conditions

Deleting the scene lane must not delete its useful gates:

- Move the Rust/JavaScript numeric parity harness to fixed Q32.32 vectors owned
  by Bunny or the temporary deterministic-math boundary.
- Move CBOR count, trailing-byte, truncation, version, and discriminant security
  cases to the live `echo-wasm-abi` boundary.
- Replace unseeded random scene fixtures with checked-in deterministic vectors.

Once those witnesses no longer import scene types, the scene crates and
renderer have no Echo-owned reason to remain.

## WARP DRIVE Scaffold Exit Condition

The scaffold is the `experimental-warp-drive-g2b` feature of `warp-wasm`: a fixed query that WARP DRIVE's read path uses to project one file's bytes. It stays in place until the condition below passes. The owner set the condition on [the scaffold retirement question (#1154)](https://github.com/flyingrobots/echo/issues/1154#issuecomment-7937255082), under the [file-aperture contract](FileAperture.md).

The condition is named **WARP DRIVE scaffold replacement conformance**. It passes when all three of the following are observable on identified Echo and WARP DRIVE revisions.

1. **Inventory.** The supported behavior of the experimental G2b query bridge and its consumers is listed. Each supported behavior maps to a named executable replacement check, covering reads, projections and supported failure cases. An intentional behavior change has an explicit documented decision.
2. **Replacement.** The applicable shared aperture conformance cases pass against both the in-memory reference and the Echo runtime binding. The actual WARP DRIVE consumer runs through the replacement with the scaffold disabled, and the affected acceptance gates pass without falling back to the synthetic query bridge.
3. **Evidence.** Reproducible commands, revision pins and passing CI evidence are attached to [the scaffold removal issue (#720)](https://github.com/flyingrobots/echo/issues/720). No supported consumer still requires the experimental feature or its query ID. The affected gates pass again on the deletion candidate.

A passing write witness, or a working write path in WARP DRIVE, does not establish parity for the read path and does not satisfy this condition. Unrelated future filesystem features do not block retirement.

The removal issue owns demonstrating the condition and deleting the scaffold.

## Trace Honesty

The trace source of truth is the canonical stream of WSC row deltas. Roaring
selectors are indexes and rectangular prover traces are projections. A disabled
trace sink must return explicit disabled/no-receipt posture; an all-zero digest
must never be presented as proof.
