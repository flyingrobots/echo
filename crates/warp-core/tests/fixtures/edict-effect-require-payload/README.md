<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# `link` with a failing `require` (flyingrobots/echo#1321)

Four fixtures share this layout:

| Fixture | Reason | Schedule | Bound |
| --- | --- | --- | --- |
| `edict-effect-require-payload` | `fx.Traced({ at: n, k: 3u64 })` | `edict.core-cost/v1` | 2,741 |
| `edict-effect-require-payload-shared` | `fx.Traced({ at: n, k: 3u64 })` | `edict.core-cost/v2` | 2,741 |
| `edict-effect-require-reason` | `fx.SourceMissing` | `edict.core-cost/v1` | 2,728 |
| `edict-effect-require-reason-shared` | `fx.SourceMissing` | `edict.core-cost/v2` | 2,728 |

Each `source/` is `edict-effect-link-keys/source` with two changes. First,
the lawpack exports `consumer.links@1.Traced` (`Record<at:U64,k:U64>`) as a
type and an obstruction, as Ambyte's TIR-TP-206 test does. Second, the
program adds `let n: U64 = 11u64;` and `require n < 9u64 else <reason>;`
after its edge write. The guard always fails. The `-shared` applications
also set `coreCostSchedule` to `edict.core-cost/v2` and name the
`echo.dpo@2` intrinsics catalog with no required intrinsic, as the compiler
requires for that schedule. `xtask` rewrites the lawpack digest on line 2
of `FollowLink.edict`.

The bound is the compiler's constant `effectBound` in `ambyte-tariff/3`
units: `link`'s 2,674, 13 for the `let`, 41 for the `require`, and 13 for
the payload's `3u64` (amblicit#446).

The hexadecimal files are unchanged canonical CBOR. Ambyte
`4805882c69b88cd05141b4ba79b987d358b98b50` wrote them through the checked
provider package in `schemas/edict-provider/package/v1`.
`scripts/verify-edict-provider-host-v1.sh` rebuilds them in CI with
`xtask --example effect_step_publication --name <fixture name without
edict-effect-> --check`.

`crates/warp-core/src/trusted_runtime_host/effect_tick_tests/require_payload.rs`
installs each package unchanged and runs it through one real `tick_once` on
0 to 4 source edges. It checks four things:

- the refusal names the authored reason, with an obstruction receipt entry,
  and the payload run's refusal carries the payload's canonical bytes;
- the receipt carries the frame's exact charge;
- the charge is never above the carried bound, on 0 to 5 edges;
- the payload run's charges are pinned (2,485, 2,314, 2,378, 2,442, 2,506
  and 1,675), the same on both schedules;
- on 0 to 4 edges, the payload run charges exactly 13 more than the
  payload-free run.

The charge does not reach the bound. The bound prices the read at its
maximum, but a run reads only the edges that exist, and with five edges the
read refuses first: the reason payload is never built, though the
tariff-only continuation still charges the `require` condition and the
guard event.
