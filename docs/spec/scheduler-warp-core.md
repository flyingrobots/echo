<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# WARP Rewrite Scheduler

_Define the implemented `warp-core` scheduler: deterministic drain order plus footprint reservation._

Depends on:

- [Canonical Inbox Sequencing](canonical-inbox-sequencing.md)
- [SPEC-0003 - DPO Concurrency Litmus v0](SPEC-0003-dpo-concurrency-litmus-v0.md)
- [WARP Tick Patch](warp-tick-patch.md)
- [ADR 0025 - Scheduler-Owned Executable-Operation Actions](../adr/0025-scheduler-owned-executable-operation-actions.md)

## Purpose

The scheduler is Echo's current settlement law for competing rewrites. It is where candidate work becomes an admitted set, rejected candidates receive a witness, and the tick stays deterministic across runs.

Scheduler claims must be tied to code and tests. When a candidate is rejected,
a reviewer can identify the declared resource conflict and reproduce the
admission decision.

The reservation protocol is predictable: a consumer can construct footprints,
sort pending rewrites as the runtime does, and determine whether `reserve()`
should admit a candidate.

## Decision 1: Pending rewrites carry explicit footprints

A pending rewrite carries scope hash, rule id, scope, footprint, and phase. The footprint is a conservative resource contract across nodes, edges, outgoing-edge ranges, attachments, boundary ports, and factor mask.

## Decision 2: `reserve()` is check-then-mark

Reservation checks all candidate resources for conflict and marks resources only if the check succeeds. A rejected candidate must leave no partial marks.

## Decision 3: Conflicts are resource conflicts

A candidate conflicts when it writes a resource another admitted candidate reads or writes, or when its boundary port claim overlaps another admitted boundary port claim. Reads may overlap reads.

Outgoing-edge range claims use `(source NodeKey, edge TypeId)`, so they retain
the WARP, source node and edge type even when the observed range is empty.
`Footprint::independent` and the reservation index both check range reads
against range writes, and range writes against both reads and writes. Range
reads can share a reservation. Footprint union preserves these claims, and a
rejected reservation leaves no range marks behind. The admission-side affected
region retains the range write wake as well as point-resource writes.
`GraphStore::edges_from` exposes an exact-size iterator over its stored source
bucket. Its remaining length is available without advancing or inspecting any
edge, allowing a bounded reader to charge the whole bucket before type filtering.
This storage capability does not itself meter or authorize a read.

This is explicit claim tracking. It does not infer range observations from
existing edge-ID sets or automatically instrument edge writers. Range-bearing
operation footprints use digest domain
`echo:operation-footprint:v2\0`, followed by the existing eight counted sets
and factor mask, then `rr` and `rw` counted sets. Each range row contains the
32-byte source WARP, source node and edge type in that order. Counts use
little-endian `u64`, and set rows follow key order. Footprints without ranges
retain the exact V1 digest stream. Range claims also project to retained input
and output slots under the [tick-patch contract](warp-tick-patch.md#outgoing-edge-range-slots).
A native Tick witness checks conflict rejection, blockers, range metadata and
replay. This is not an admitted authored-effect profile. No Ambyte program
currently receives graph mutation authority through this addition.

The broad WARP outcome algebra is `Derived | Plural | Conflict |
Obstruction`. Echo's local `TickReceipt` entries realize the narrower
tick-scale shape `Applied / Rejected(FootprintConflict |
ExecutableOperationObstruction)`. Footprint conflicts name earlier applied
blockers. An executable-operation obstruction has no blockers and contributes
no mutation. `Plural` belongs to broader braid/replica-scale work until an
executable local claim requires it.

Conflict rejection is final for that tick attempt. Retry is a new explicit
causal act, not a hidden retry queue.

Admission obstructions happen before ticketed scheduler work. Internal runtime
faults are not normal receipt dispositions; they roll back the failed scheduler
attempt and enter runtime-local quarantine posture outside the `TickReceipt`
path.

## Decision 4: Drain order is canonical

Pending rewrites drain in lexicographic order derived from `scope_hash`, stable rule id, and nonce tie-breaker. The scheduler does not depend on hash-table iteration order.

## Decision 5: Radix reservation is the default implementation

The default scheduler uses per-transaction active sets (`BTreeMap`-backed) for
membership checks. Reservation costs O(log n) per footprint resource, where n
is the number of keys already reserved in the transaction.

## Decision 6: Executable Actions are evaluated only inside Tick construction

A canonical executable-operation Action enters the same durable submission and
head-inbox lifecycle as other work. The runtime resolves the exact installed
package and admission policy, but neither submission nor admission evaluates
application semantics.

_Decided by the owner on 2026-12-23. In force: the global tick does not advance on a pass that records neither a commit nor an attempt ([flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206)). Not implemented yet: with WAL v2 every round serves both categories, Actions first, with bounded work for each ([flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831)). That replaces the choice by parity below, which is what the code does until then. See [Scheduler time and causal time, section 13](../architecture/scheduler-and-causal-time.md#13-the-owners-decisions)._

The scheduler partitions executable and legacy/native ingress deterministically
so the two evaluator categories never share one candidate batch. When both are
pending, exact parent global-Tick parity selects the category for every head.
The global Tick advances once on each pass that records a commit or an attempt
(and, outside a pass, once for each settlement decision and each direct commit),
so the choice alternates over those passes, and a pass that records nothing does
not change it. If the whole pass has recorded nothing and the Actions of a head were
all void, that head goes on in the same pass: first with the Actions behind the
void ones, then with the other category. These turns end with the first one that records, so they add no record to
a pass that has one. When only one category is pending, it proceeds immediately.
Inside either category, ingress order is canonical. A void Action stays pending
and does not use up the budget of its head: a later one is evaluated in its
place, up to the candidate limit of one batch in a pass. Private bounded
evaluation yields either a complete prepared candidate or a typed no-mutation
obstruction. The scheduler reserves successful candidate footprints, constructs
one composite consequence, and emits one Tick receipt entry per Action.

When the installed package carries a compiler-owned application-result
projection, the canonical invocation retains its exact application input and
private evaluation produces exact typed result bytes. The applied Action
outcome, Receipt, and WAL retain the projection identity, output type, canonical
bytes, and result identity. Recovery revalidates that evidence against the
installed projection. Obstructions carry no result, and neither evaluation nor
recovery invokes a native application callback. Admission rejects canonical
application input or a compiler-declared result ceiling above 65,536 bytes
before either value reaches private scheduler evaluation.

The successor state remains private until the complete Tick transaction is
durable. Construction failure discards it. WAL failure restores the
accepted-pending posture. The direct executable-operation prepare/commit methods
are transitional host/test seams, not a second application execution path.
