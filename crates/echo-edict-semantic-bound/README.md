<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo Edict Semantic Bound

`echo-edict-semantic-bound` is Echo's one calculation of the bound `U` of a
bounded-read target IR intent, ruling C008 of
`docs/architecture/one-admission-path.md`.

`bounded_read_semantic_bound(tariff, intent, configuration, core)` checks the
tariff first. Only `ambyte-tariff/2` is supported. It then checks the domain
D1 to D8. Finally it adds three charges with checked `u64` arithmetic: the
read's `5 + M`, the comparison's 2 and the guard's 1. It takes `M` from the
pinned Core artifact. Under ruling C013 (V2), it prices a read only for an
unqualified type name defined once in the Core table, or for a qualified name
external to the Core, whose record is exactly `{ kind: "Bytes", max }`. Every
other type text is refused, including inline structural spellings and an
explicit minimum. D3's range is enforced by the decoding consumers. It recomputes and never
reads a carried `semanticBound`. A repeated key is refused only in a map whose
keys it reads; every other value is opaque. It is not a
structural validator of the read step. `BoundAgreement` is the result class
that implementations must agree on.

The crate depends only on `echo-edict-canonical`. The lowerer, the verifier
and `warp-core` already depend on that crate, so each can depend on this one
without a cycle.

Nothing calls the calculation yet, and no provider component links this
crate. When the lowerer and verifier components link it (#1052), its sources
must be added to the provider package's source closure. The packaged asset
list is in `crates/echo-wesley-gen/src/bin/echo-edict-provider-assets.rs` and
`src/provider_corpus.rs`. The components then need a promotion round.

Under ruling C013 (V1), the calculation does not validate the obstruction
failure list; the compiler's calculation drops its list check
(flyingrobots/amblicit#387).
