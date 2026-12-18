<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# `echo.warp.atom@1` — Read-Only WARP Atom Lawpack

`echo.warp.atom@1` is the companion read-only WARP atom lawpack for Ambyte intents that only call `readAtom` without invoking `outgoingEdges` or `closure` (`flyingrobots/echo#1728`).

Echo's lowerer and verifier require `graphReads` in `echo-operation-configuration.cbor` to be present if and only if the compiled effect program performs at least one graph traversal (`outgoing-edge-read` or `closure-read`). Because a lawpack carries a single `echo.operation-lowering-configuration/v1` resource, `echo.warp.atom@1` omits `graphReads` so `readAtom`-only intents publish cleanly.

## Pinned Identity

- **Lawpack coordinate**: `echo.warp.atom@1`
- **Exports coordinate**: `echo.warp.atom.exports/v1`
- **Target adapter**: `echo.warp.atom.echo-adapter/v1` (`echo.dpo@2`, `echo.span-ir/v3`)
- **Pinned manifest SHA-256** (`pinned/manifest.sha256`):
  `sha256:d4a01dfde41b406d08cc8da6d3bf88a8fdf7050651fc37ebe3637ae293005145`

## Read-Only Surface

| Exported Effect | Target Intrinsic | Write Class | Purpose |
| --- | --- | --- | --- |
| `echo.warp.atom@1.readAtom` | `echo.dpo@2.node-atom-read` | `read` | Read a node's attached atom payload (`Bytes<max=4096>`) |
