<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# `echo.warp@1` — Read-Only WARP Graph Lawpack

`echo.warp@1` exposes typed, read-only WARP graph inspection to Ambyte programs running inside Echo under Echo's footprint law and budget bounds (`flyingrobots/echo#1728`).

## Pinned Identity

- **Lawpack coordinate**: `echo.warp@1`
- **Exports coordinate**: `echo.warp.exports/v1`
- **Target adapter**: `echo.warp.echo-adapter/v1` (`echo.dpo@2`, `echo.span-ir/v3`)
- **Pinned manifest SHA-256** (`pinned/manifest.sha256`):
  `sha256:9a862369d0cf976df536a5771030c9bc3ac8f914aeef11da1858a42689b3496a`

## Read-Only Surface

| Exported Effect | Target Intrinsic | Write Class | Purpose |
| --- | --- | --- | --- |
| `echo.warp@1.readAtom` | `echo.dpo@2.node-atom-read` | `read` | Read a node's attached atom payload (`Bytes<max=4096>`) |
| `echo.warp@1.outgoingEdges` | `echo.dpo@2.outgoing-edge-read` | `read` | Read typed outgoing edges from a node (`List<..., max=16>`) |
| `echo.warp@1.closure` | `echo.dpo@2.closure-read` | `read` | Bounded guided traversal over nodes, edges, and atoms |

Mutation intrinsics (`create-node`, `ensure-node`, `replace-atom`, `ensure-edge`, `replace-edge`) are intentionally absent. The pinned `footprintLaw` declares `max_writes: 0`, `write_node_types: []`, and `write_edge_types: []`, and `budgetCeiling.writeBytes` is `0`.

## Layout

- `edict.lawpack.json`: Authored lawpack definition (`edict.lawpack-build/v1`).
- `pinned/`: Built canonical CBOR artifacts (`manifest.cbor`, `exports.cbor`, `adapter.cbor`, `echo-operation-configuration.cbor`, `verifier-rules.cbor`) and their `.sha256` pins.
- `witness/`: Ambyte witness programs (`Inspect.edict`, `Closure.edict`) and their compiled, verified `echo.operation-package/v1` hex fixtures.
