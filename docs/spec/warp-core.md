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

## Whole membership validation

`SlotStore::validate_membership` checks the flattened point requests of one
operation against a single snapshot. The host supplies the capacities and
binds authority, namespace and root independently of the proposal. The
collection path and storage key identify a place. Payload bytes never supply
keys or owned edges.

Reads retain authored order and see the original payload. After support
validation, multiple missing owners yield one unavailable result naming
the least owner by canonical collection path, field and key. The validator
checks each mutation against the snapshot and records its effect without
copying the proposed payload into a write buffer.

Each canonical place permits one mutation. A same-value replacement still
appears in the plan as `Unchanged`. Every owner must already exist.
Removing an owner with children at the basis fails even when the proposal
removes all its children.
Adding a child while removing its owner also fails. Support checks detect
a racing owner removal or child insertion.

After checking duplicates and presence, the validator subtracts removals
from the observed membership count and adds insertions. It compares only
the final count with the host limit. At capacity, one removal can fund
one insertion in either order. An invalid destination refuses the entire
move. Validation returns evidence without publishing a slot commit,
recording history or enabling a provider profile.

See [the validator](../../crates/warp-core/src/collections_slot/membership.rs)
and [its tests](../../crates/warp-core/src/collections_slot/tests/membership.rs).

## Bounded collections traversal

`SlotStore<GraphState>::admit_traversal` takes the compiler reading and
candidate together. The host supplies the source operation, resolved basis,
collection, mode and limits independently of those bytes. It must resolve
the opaque anchor to the snapshot of this store and grant both the focus
and its immediate owner. A different snapshot refuses with `Conflict`.
This serializes even independent changes to this slot graph.
Before scanning, the runtime requires a 32-byte evidence value and checks
all eight declared limits against `ECHO_SLOT_CEILINGS`. Invalid declarations
yield `Mismatch` even when the host would run with a tighter budget.

The runtime orders byte keys by length and then bytes. Every scan observes
the membership range, including an empty one. The receipt retains each
original payload, including exclusions, and the selected entries. A removal
also checks children and can only remove selected storage keys after both
canonical records match. The receipt digest binds the pair. This API
operates on the graph-backed slot store. It adds no provider offer or WAL
record type.

A scan charges one request, one range, an optional owner, two work units
per inspection and one per selected copy. Removal preparation charges five
more per removal plus one for an owned collection. The physical edge
budget spans membership and child probes, including unrelated edges.
The store stays exclusively borrowed through publication. Selected removals
reuse the verified membership and child observations in the slot commit
planner, so admission performs no second scan. Exhaustion yields `LocalFence`
with no reading or mutation. Canonical work, scan, depth,
request and result limits have separate refusals. Only one straight-line
iteration fits the wire profile.

The regression vectors in `collections_slot/traversal/` come from Ambyte
commit `ce17ae1261a3c549f60c0aee53da8b1bcacbd966`. The compiler test's
`filtered("removeEqual")` case uses shelf `s1`, keys `a` and `b`, values
`b` and `c`, and needle `b`. The target evidence callback supplies Echo
slot claims with shelf payload `s`, range count two and child count zero.
The synthetic offer enables slot and traversal. The resulting reading
costs eight units and the candidate costs fourteen.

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
