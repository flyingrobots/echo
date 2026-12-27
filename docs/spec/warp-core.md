<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# warp-core

_Map the implemented Rust kernel to Echo's Paper VII vocabulary: carrier state, settlement, retained patches, and observer-facing boundaries._

Depends on:

- [Echo Runtime Model](../architecture/outline.md)
- [WARP Rewrite Scheduler](scheduler-warp-core.md)
- [WARP Tick Patch](warp-tick-patch.md)
- [Merkle Commit](merkle-commit.md)

## Purpose

`warp-core` is where Echo's runtime claims are made concrete. It stores carrier state, applies rewrite settlement, emits replayable patch artifacts, and computes hashes that later observers use for replay and audit.

The document is a grounded map from research terms to Rust surfaces so a
maintainer can locate a runtime concept without reading every crate.

It also identifies the stable test and tooling surface: a consumer can build a
carrier, enqueue rewrites, commit a tick, and inspect the snapshot, receipt,
and patch.

## Decision 1: `WarpState` is the carrier

The runtime state is a two-plane WARP: `stores: BTreeMap<WarpId, GraphStore>` plus `instances: BTreeMap<WarpId, WarpInstance>`. Each `GraphStore` contains skeleton nodes/edges and attachment values for one instance.

## Decision 2: Attachments are explicit plane values

Attachment values are typed atoms or explicit descent links. The hot path does not decode atom bytes by default. Descended attachment semantics are expressed through portals and descent-chain footprints.

## Decision 3: Rules settle through footprints

Rules provide matcher, executor, footprint function, stable rule id, and conflict policy. The engine enqueues candidates, drains them in canonical order, reserves declared footprints, and records accepted/rejected outcomes in the tick receipt.

## Decision 4: Commits emit three boundary artifacts

`commit_with_receipt` returns `Snapshot`, `TickReceipt`, and `WarpTickPatchV1`. These are retained witnesses. Observation layers may read them, but do not redefine the commit.

### Minimum retention for a tick receipt

Keep the transaction identity, ordered decisions, blocker references and
digest together. Preserve submission attribution and the commit binding
when present. An auditor can inspect the recorded decisions and check the
digest. Before relying on a decision for a specific commit, verify the
binding against that commit. A receipt without that binding cannot establish
the association by itself.

Replaying the state change also needs the basis and patch. The receipt
alone grants no access to input bytes and no authority to transport or
admit a change. See [WAL retention](../topics/WAL.md#minimum-retention-for-wal-material)
for recovery across restarts.

## Decision 5: Public ids are stable byte identities

Core ids are 32-byte values. Instance-scoped keys combine a warp id with a local node or edge id. Canonical ordering treats ids as raw byte strings.

## Implementation map

| Concept         | Primary surface                                    |
| --------------- | -------------------------------------------------- |
| carrier storage | `crates/warp-core/src/graph.rs`                    |
| attachments     | `crates/warp-core/src/attachment.rs`               |
| ids and keys    | `crates/warp-core/src/ident.rs`                    |
| footprints      | `crates/warp-core/src/footprint.rs`                |
| scheduler       | `crates/warp-core/src/scheduler.rs`                |
| engine          | `crates/warp-core/src/engine.rs`, `engine_impl.rs` |
| snapshots       | `crates/warp-core/src/snapshot.rs`                 |
| tick patches    | `crates/warp-core/src/tick_patch.rs`               |
| worldlines      | `crates/warp-core/src/worldline.rs`                |
