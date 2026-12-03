<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Two reads of one atom

The `pair/` program with its second read addressing `firstAddress`, so both
reads name one declared atom: outside the bound's domain (D3), and its target
IR carries no `semanticBound`. Compiler output, copied from
`fixtures/lowering/bounded-same-atom-reads/` in flyingrobots/amblicit at
`28cd1e2d` (`cargo xtask lowering-capture-goldens --write` regenerates it; `--check` verifies).
The lawpack, adapter, exports, configuration and profile are the parent's.

`ReplaceRange.edict` is that program's source, byte for byte the source
string inside `04-source.hex` (copied from
`fixtures/lang/bounded-same-atom-reads/ReplaceRange.amblicit` at
flyingrobots/amblicit `e3924c98`). The public compiler witness
(`xtask/examples/graph_read_publication.rs`) builds it through the
predecessor provider as its control, because the predecessor provider refuses
the `semanticBound` the compiler now emits for `pair/`.
