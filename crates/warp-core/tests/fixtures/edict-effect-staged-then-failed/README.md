<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Staged-then-failed effect program under `echo.dpo@2`

`source/` holds authored Ambyte input only. The lawpack and application are
byte-for-byte those of `../edict-effect-graph-read/source/`, so the lawpack,
adapter and configuration the compiler writes equal the `link-*.hex` files.
The program, `StageThenRead.edict`, first stages
`fx.ensureEdge({ fromId, toId })` and then reads the `E` edges of
`read.nodeId` through `fx.outgoing`. A missing source maps to the authored
`fx.SourceMissing` obstruction. When the read node is absent, the program
fails after it has staged a write (flyingrobots/echo#1283).

The hexadecimal files are unchanged canonical CBOR written by Ambyte
`bdf320bb5fa1aea75157877a31c0a5c43fcf3735` through the checked provider
package in `schemas/edict-provider/package/v1`. Nothing here was decoded and
re-encoded, and no Core or Target IR was written by hand.

| File | SHA-256 |
| --- | --- |
| `staged-then-failed-executable-operation-package.hex` (bytes) | `fb3b947f43b56234f8624bfaa8cc1be19fb4984dff0244e86f744e003ad4ff00` |
| `staged-then-failed-verification-report.hex` (bytes) | `d75d8af59e718401697061363259d3a5a81fee4e466e1227ca64d8cc9630a662` |
| `source/StageThenRead.edict` | `3d7564f942ce36a2895f488eae9e1e5618e607b637d83512a6aaf6f2713daddf` |

`scripts/verify-edict-provider-host-v1.sh` rebuilds these bytes in CI with
`xtask --example effect_step_publication --name staged-then-failed --check`.
The same run requires Echo's lowerer to refuse the program under `echo.dpo@1`
and under a substituted `echo.dpo@2` profile.

The pinned compiler does not emit `effect_profile` or `key_declaration`. The
`effect-bound-v1` pack that would carry them is flyingrobots/echo#1278, which
has not landed. The test therefore adds them the way `profiled_package` in
`crates/warp-core/src/trusted_runtime_host/effect_tick_tests.rs` does for
`link`, and recomputes the identities. Its keys are narrow, the shape of
amblicit#431's key templates, so the program does not interfere with the
`link` peer. The test is
`a_staged_then_failed_effect_is_terminal_and_publishes_nothing`. It also
checks that the failure keeps its read and staged-proposal digests
(flyingrobots/echo#1290).
