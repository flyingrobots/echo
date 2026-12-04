<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# `link` with failure-arm payloads

The provider lowering request the public compiler sent for `link` whose
outgoing read builds obstruction payloads in two of its failure arms
(flyingrobots/echo#1312), one file per bound artifact (`index.tsv` names each
role, coordinate and domain). Compiler: Amblicit `a4e17b69`
(flyingrobots/amblicit#453) with the request dump hook `01b0f4b6` applied.
Source: `crates/warp-core/tests/fixtures/edict-effect-v2-admission/link-arm-payload-source`,
built by `xtask --example effect_v2_admission` at the compiler's shared-read
minimum (257 steps, 8,836 bytes).

The Core and Target IR arms `sourceMissing` and `edgeBound` carry `payload`;
`scanBound` is a bare coordinate.
