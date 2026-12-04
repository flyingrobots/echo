<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# The compiler-built `link` effect program with its profile

`source/` is `edict-effect-v2-admission/link-keys-source` except for the
lawpack digest pinned on line 2 of `FollowLink.edict`, which the xtask
rewrites to the digest of the lawpack it builds: Ambyte's
`fixtures/lang/effect-link`, which is `edict-effect-graph-read/source` with
`keyTemplates` on the adapter's two graph effects. Reads: the source node,
the warp's node class and the source's `E` range. Writes: the new edge and
the `E` range of `fromId`.

The hexadecimal files are unchanged canonical CBOR. Ambyte
`bdf320bb5fa1aea75157877a31c0a5c43fcf3735` wrote them through the checked
provider package in `schemas/edict-provider/package/v1`. The compiler writes
`effectBound` (2,674 `ambyte-tariff/3` units, constant) and `effectKeys` on
the Target IR intent. Echo's lowerer copies them into the program envelope as
`effect_profile` and `key_declaration` (ruling C022 rules 3 and 6). Nothing
here was decoded and re-encoded, and no profile or key was added by hand.

`scripts/verify-edict-provider-host-v1.sh` rebuilds these bytes in CI with
`xtask --example effect_step_publication --name link-keys --check`.

The Tick tests in
`crates/warp-core/src/trusted_runtime_host/effect_tick_tests.rs` install
this package (flyingrobots/echo#1260): unchanged under the link's own
authority, and with only `authority_profile_identity` replaced when a test
asks for another authority. Tests that need a profile no pinned compiler
writes keep the hand-added one. `compiler_link.rs` checks
that the envelope's profile carries the compiler's bound and key identity,
commits the link through one real `tick_once` with an `Applied` receipt
entry, and recovers it from the WAL in a fresh host without applying it
twice.
