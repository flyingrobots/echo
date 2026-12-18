<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo WARP Graph Lawpack (`echo.warp@1`)

The `echo.warp@1` lawpack exposes Echo's WARP graph to Ambyte programs as a strictly read-only capability (`max_writes: 0`, `writeBytes: 0`). Applications such as Desk can inspect nodes, outgoing edges, and attached atom payloads deterministically under Echo's footprint and budget rules without gaining mutation authority.

## Exported Operations

All three operations target `echo.dpo@2` (`read` write class) and enforce explicit footprint and byte bounds.

| Operation | Intrinsic | Input | Output | Purpose |
| --- | --- | --- | --- | --- |
| `echo.warp@1.readAtom` | `echo.dpo@2.node-atom-read` | `echo.warp@1.AtomQuery` | `echo.warp@1.AtomBytes` (`max=4096` bytes) | Read a node's attached atom bytes |
| `echo.warp@1.outgoingEdges` | `echo.dpo@2.outgoing-edge-read` | `echo.warp@1.EdgeQuery` | `echo.warp@1.Edges` (`max=16`) | List outgoing edges from a node |
| `echo.warp@1.closure` | `echo.dpo@2.closure-read` | `echo.warp@1.ClosureQuery` | `echo.warp@1.Closure` | Bounded read-only closure traversal |

_Table 1. Operations exported by `echo.warp@1`._

Every read outside the declared `read_node_types` or `range_edge_types` footprint is rejected by `EffectFrameError::Read(EffectRangeReadError::FootprintLawViolation)`, and cyclic traversals terminate cleanly at `warp.ClosureDepthBoundExceeded`.

## Pinned Artifacts and Witnesses

The pinned lawpack artifacts live under [lawpacks/echo.warp@1/](../../lawpacks/echo.warp@1/), with manifest digest `sha256:9a862369d0cf976df536a5771030c9bc3ac8f914aeef11da1858a42689b3496a`, witness sources in `witness/Inspect.edict` and `witness/Closure.edict`, and conformance tests in [crates/warp-core/tests/echo_warp_lawpack_tests.rs](../../crates/warp-core/tests/echo_warp_lawpack_tests.rs).

## Colophon

Agent-written documentation (`Gemini 4 Hydrogen`, 2026-12-18) — ready for human editorial review.
