<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo WARP Graph Lawpack (`echo.warp@1`)

The `echo.warp@1` lawpack exposes Echo's WARP graph to Ambyte programs as a strictly read-only capability (`max_writes: 0`, `writeBytes: 0`). Applications such as Desk can inspect nodes, outgoing edges, and attached atom payloads deterministically under Echo's footprint and budget rules without gaining mutation authority.

## Observation and authority

Both read profiles use a revelation optic with a projection boundary. The host supplies the invocation grant independently of authored input. Echo currently accepts the same host-supplied read scope for any caller whose invocation passes admission. It checks the grant identity, footprint and budget. It does not yet decide which nodes, edges or payloads an individual caller may see. Hosts that need caller isolation must restrict what they expose. The optic describes a reading. It does not issue a grant.

Use [echo.warp.atom@1](../../lawpacks/echo.warp.atom@1/) for atom-only programs. The traversal package declares `graphReads`, which Echo requires exactly when a program traverses edges. The witnesses exercise admission with a fixed test grant and caller-supplied read scopes. They do not implement application delegation.

## Exported Operations

All three operations target `echo.dpo@2` (`read` write class) and enforce explicit footprint and byte bounds.

| Operation | Intrinsic | Input | Output | Purpose |
| --- | --- | --- | --- | --- |
| `echo.warp@1.readAtom` | `echo.dpo@2.node-atom-read` | `echo.warp@1.AtomQuery` | `echo.warp@1.AtomBytes` (`max=4096` bytes) | Read a node's attached atom bytes |
| `echo.warp@1.outgoingEdges` | `echo.dpo@2.outgoing-edge-read` | `echo.warp@1.EdgeQuery` | `echo.warp@1.Edges` (`max=16`) | List outgoing edges from a node |
| `echo.warp@1.closure` | `echo.dpo@2.closure-read` | `echo.warp@1.ClosureQuery` | `echo.warp@1.Closure` | Bounded read-only closure traversal |

_Table 1. Operations exported by `echo.warp@1`._

Every read outside the declared `read_node_types` or `range_edge_types` footprint is rejected by `EffectFrameError::Read(EffectRangeReadError::FootprintLawViolation)`. A cycle reaches `warp.ClosureDepthBoundExceeded` only when the selector continues expanding and its reach is sufficient. A selector can also stop expansion or report insufficient reach.

## Pinned Artifacts and Witnesses

The pinned lawpack artifacts live under [lawpacks/echo.warp@1/](../../lawpacks/echo.warp@1/), with manifest digest `sha256:ee9ac24b0389113a764e5eeba5b14ea0b798cad01c4410ff015113bfebfa3430`, witness sources in `witness/Inspect.edict` and `witness/Closure.edict`, and conformance tests in [crates/warp-core/tests/echo_warp_lawpack_tests.rs](../../crates/warp-core/tests/echo_warp_lawpack_tests.rs).

## Colophon

Agent-written documentation (`Gemini 4 Hydrogen`, 2026-12-18) — ready for human editorial review.
