<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Filesystem WAL from before C022 installation recomputation

Echo `2801f9d9359738251c463e4e4e1c404ad29bf335` wrote these files. The [current recovery test](../../../src/trusted_runtime_host/effect_tick_tests/wal_recovery/c022.rs) copies them to a fresh directory, puts the segment under `segments/` and recreates the empty `writer-epoch.lock`. Only the copy is opened for writing.

## Capture procedure

Use the historical source and its locked dependencies. In the test harness `crates/warp-core/src/trusted_runtime_host/effect_tick_tests.rs`, set `BOUND` to the compiler price of the link (2,674 units). The original synthetic 100,000 would fail the later equality check. In `host_on`, install the bytes and policy from `link_policy_with_maximum(Some(BOUND))` through package admission and installation. Leave the writer and runtime unchanged.

Run `cargo test --locked -p warp-core --lib --features trusted_runtime a_committed_effect_recovers_in_a_fresh_host`. Record the submission ID and the post-commit basis before reopening. Preserve the directory immediately after the test reopens it, before the idle Tick and directory cleanup. Check the historical test passes. The current test pins the writer's commit, state root, submission and tick 1.

## Captured SHA-256 digests

- `segment-00000000000000000001.ecwal` — `334a8ec153561f713609d6e6d42d985fabeaf4b6c8b2ebbdf58a4b2c28646756`
- `writer-epochs.ecwal` — `ea10e28c176e0448f4f2c2da713aeff1b0ef10c6590bbc8d197e716920dbd2cf`

Keep these bytes tied to the historical writer. Regenerating them with the current build would remove the cross-build check.
