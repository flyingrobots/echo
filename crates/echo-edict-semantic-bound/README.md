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
pinned Core artifact. It prices a read only when the binding type resolves to
`Bytes` with minimum 0 under a rule that both of Echo's execution decoders,
the lowerer and `warp-core`, agree on. Every other type reference is refused,
including every form on which the two decoders disagree. The table of forms
is in the crate documentation of `bytes_maximum`. It recomputes and never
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

Known disagreement: the compiler's calculation refuses an obstruction failure
list that is not strictly sorted or not equal to the arm keys; this
calculation, following C008, does not. Where that validation belongs is an
open decision.
