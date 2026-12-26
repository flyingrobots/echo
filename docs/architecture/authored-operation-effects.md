<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Authored Operation Effects

- **Status:** Architecture accepted, and a bounded first implementation
  authorized, effective when
  [flyingrobots/echo#889](https://github.com/flyingrobots/echo/pull/889) merges
  to `main`. The detailed specification stays provisional until executable
  evidence demonstrates it. [What merging accepts](#what-merging-accepts)
  draws the line. Before that merge the whole document is a proposal and
  governs nothing. **Partly implemented.** An admitted authored effect commits
  in a Tick and is recovered from the WAL. Acceptance establishes the
  architecture; it does not claim that the rest exists. The section
  [Current implementation](#current-implementation) states what the runtime
  does today.
- **Proposed:** 2026-10-15 in
  [flyingrobots/echo#889](https://github.com/flyingrobots/echo/pull/889);
  application context in
  [flyingrobots/jim-editor#302](https://github.com/flyingrobots/jim-editor/pull/302)
- **Depends on:** [Application operation semantics authored in Ambyte source](../topics/GeneratedRules.md#application-operation-semantics-authored-in-edict-source)
- **Refines:** [ADR 0023](../adr/0023-admitted-executable-operation-packages.md)
  and [ADR 0025](../adr/0025-scheduler-owned-executable-operation-actions.md)
  for Actions whose program is evaluated Ambyte rather than a fixed
  single-node profile
- **Supersedes in part:** for bridge Actions only, ADR 0023's
  prepared-evaluation outcome: that a successful evaluation exposes one
  normal Echo patch, that every evaluation yields a closed
  `PreparedEchoOperationOutcomeV1` (`Committable` or `Obstructed`), and that
  an `Obstructed` outcome never carries a patch digest. A bridge evaluation
  yields an `EffectProposal` or a typed obstruction; Echo derives the patch
  afterwards in the same Tick construction, and the receipt posture in
  [Evidence](#evidence) replaces the closed outcome. Some obstructed postures
  record the digest of a derived patch that was never committed. ADR 0023's
  atomic visibility (one parent patch or one obstruction) still governs, and
  every other Action keeps ADR 0023 unchanged. Each superseded passage is
  marked in ADR 0023.
- **Supersedes in part:** for bridge Actions only, ADR 0025's requirements
  that a successful evaluation return one complete prepared candidate and
  that an evaluation obstruction return a lawpack-qualified coordinate. A
  bridge evaluation returns an `EffectProposal`. Its program is compiled
  from Ambyte source and binds no lawpack resource, so its typed obstruction
  is qualified by the admitted package and installed-operation identities
  instead. ADR 0025's other requirements,
  including that neither result mutates the parent, still govern. The
  superseded clause is marked in ADR 0025.
- **Related:** [Sliced Readings and Copy-on-Write Strands](sliced-readings-and-copy-on-write-strands.md),
  [Generated Rule Authorship](../topics/GeneratedRules.md),
  [WAL](../topics/WAL.md)

## What merging accepts

The maintainer decision of 2026-10-17
([flyingrobots/echo#889](https://github.com/flyingrobots/echo/pull/889#issuecomment-6241449977))
accepts this document at three strengths. Merging accepts the first two. It
does not ratify the third: those details become compatibility obligations
only alongside executable evidence.

**1. Accepted architecture.** These govern from the merge:

- Application operation semantics are authored in application-owned Ambyte
  source; for Jedit's rope law, see
  [Application operation semantics authored in Ambyte source](../topics/GeneratedRules.md#application-operation-semantics-authored-in-edict-source).
- The ownership boundary. The application owns behavior. Echo owns admission,
  generic execution, witnessed reads, validation, derivation of the
  authoritative patch, atomic publication, history, and recovery. Echo learns
  no application vocabulary. No application callback, caller-supplied patch,
  `MutationPlan`, or editor-specific intrinsic enters Echo.
- The five invariants under [Decision](#decision). Evaluation proposes typed
  node, edge, and atom effects; it never performs them.
- Recovery verifies the original decision and never makes a new admission
  decision.
- Deterministic resource behavior is correctness, not tuning. Evaluation is
  charged deterministically against declared budgets. Every working structure
  has a bounded capacity fixed before evaluation. A host allocation failure is
  a host fault and never becomes an Action obstruction or any other recorded
  outcome. Scratch history never becomes a semantic input: cold and warm
  scratch produce identical evidence.
- **Unreachable records remain readable by key.** This is accepted
  deliberately, with its cost: it constrains storage and reclamation. A
  record that no root reaches any longer, such as a superseded rope chunk,
  cannot be discarded for that reason alone. Reclamation must preserve what a
  keyed read observes, or change it through an explicit, versioned semantic
  mechanism. See [Basis, budget, retries](#basis-budget-retries).

**2. Authorized first implementation.** The first bridge profile is bounded
as follows. Existing executable-operation profiles keep their current
behavior.

- The five typed effects of [EffectProposal](#effectproposal).
- **Exact-basis validity.** A bridge Action is evaluated against the exact
  commit parent. An Action whose evaluation basis is not the commit parent
  obstructs with whole-frontier `BasisChanged` before evaluation.
  **Dependency-scoped validity is deferred for this profile.** The text below
  that specifies it (scoped eligibility, origin evaluation, the written-slot
  history check, `HistoryChanged`, `OriginOnly`, and the scoped rows of
  [Required tests](#required-tests)) is retained design for a later profile.
  It is not an obligation of the first one. Jedit's structural edits already
  need whole-frontier validity under this design, so deferring scoped
  validity does not block the motivating rope operation.
- Witnessed reads, including observed absence and outgoing-edge ranges.
- Canonical validation with one specified obstruction precedence.
- Echo-derived patches, atomic publication, and receipt-bound evidence.
- Recovery that verifies the original decision.

Exact-basis validity does not remove same-Tick conflicts. Two Actions
evaluated against the same parent can still invalidate each other's
observations, for example when one observes an empty outgoing-edge range and
the other inserts into it. Wherever the first profile allows concurrent
composition, range dependencies and complete conflict footprints remain
required.

The first end-to-end witness is an authored edit that creates content, links
it, and moves a head atomically, and that a fresh engine then recovers. A
flat-text representation is acceptable for this milestone. It meets the first
acceptance target in the
[authorship decision](../topics/GeneratedRules.md#application-operation-semantics-authored-in-edict-source)
and does not complete the persistent rope.

These witnesses decide whether the first profile is accepted. Each takes its
expected result from an independent source or an adversarial case, never from
a second implementation that shares the first one's assumptions:

- several simultaneous violations produce the specified first obstruction
  (Validation order);
- duplicate targets cannot disappear through patch deduplication (One effect
  per slot);
- a forbidden read never reaches authored computation (Reads authorized
  before use);
- a same-Tick edge insertion conflicts with a relevant range observation
  (Negative reads);
- a failure on the last effect leaves no partial mutation (Atomicity);
- a stale exact parent produces no application mutation (Exact parent);
- cold and warm scratch produce identical evidence (Scratch independence);
- crash recovery reproduces committed, obstructed, and conflicting outcomes
  without a new admission decision (Recovered outcomes).

**3. Provisional specification.** Everything else here is a reviewed proposal,
not a compatibility obligation. That covers exact record layouts and byte
encodings, digest constructions, numeric codes, the specific order of the
validation steps, metering constants and charges, recovery variants, the
dependency-scoped and delayed-validity rules, and the physical zero-copy and
arena layouts. Each detail becomes an obligation when an executable check that
exercises it lands with independent expected results. Until then it may change
without a new decision. Bytes that enter an identity, a digest, or retained
evidence must be fixed and witnessed before the profile that writes them
ships. Physical layouts that no identity depends on can stay provisional
after that.

## Decision

An admitted executable operation whose program is compiled Ambyte may produce a
bounded set of graph effects. Evaluation proposes those effects. Echo witnesses
what the evaluation actually read and what it proposes to write, validates both
against the admitted contract and the basis, and commits all of the effects in
one Tick or none of them.

Five invariants govern the design:

1. **Evaluation is not commitment.** A successful evaluation yields a
   proposal. Nothing it computes is authoritative until the scheduler commits
   the Tick that contains it.
2. **The footprint is witnessed, not claimed.** The evaluator records every
   slot it actually reads. The proposal states every slot it writes. Echo
   checks both against the footprint law the package declares. A declaration
   bounds the footprint; it never substitutes for it.
3. **Multi-node mutation is atomic.** A proposal commits whole within one Tick
   and its decided-Tick WAL record, or it obstructs with no parent-visible
   patch. A failed operation never leaves part of its effect in history.
4. **A proposal introduces no dangling reference.** Every edge a proposal
   adds or retargets has endpoints that exist in the basis or are created in
   the same proposal. In particular, a head that a proposal retargets is never
   observable before every node and edge the proposal makes it reach has been
   validated and committed in the same Tick. This invariant covers only the
   edges a proposal introduces or retargets. It does not claim that the basis
   is free of dangling edges: other writers do not check endpoints today (see
   [Current implementation](#current-implementation)), and this design does not
   validate the rest of the graph.
5. **A proposal identity names exactly one evaluated proposal.** Every outcome
   that carries a proposal identity binds it to the exact effects the
   evaluation produced, whether those effects committed or were rejected. A
   rejected proposal is never ambiguous on replay or audit: re-deriving it over
   the recorded basis must reproduce effects that hash to the recorded
   identity and the recorded target-set digest, and, where a patch was
   derived, the recorded write-set and patch digests. Each slot is the target
   of at most one effect, so the derived patch applies every effect the
   identity names.

Echo learns no application vocabulary. A proposal is nodes, edges, and atoms.

## Current implementation

- Echo main admits two fixed programs that write: anchored single-node
  alpha-atom compare-and-set and create-if-absent. Both write bytes supplied by
  the invocation (`crates/warp-core/src/echo_operation.rs`).
- It also admits an authored effect program whose package carries an
  `effect_profile`, on a host whose policy is an effect host policy. Without
  the profile it refuses the invocation as `EffectProfileMetadataMissing`, and
  without the policy as `ExecutionUnavailable`. The patch
  derived from the program's proposal commits in a scheduler Tick, as
  [Effects in the Tick, second step](one-admission-path.md#effects-in-the-tick-second-step-flyingrobotsecho1258)
  specifies. The tests are `an_admitted_effect_commits_in_one_tick`
  (`crates/warp-core/src/trusted_runtime_host/effect_tick_tests.rs`) and, for
  recovery from the WAL, `a_committed_effect_recovers_in_a_fresh_host`
  (`effect_tick_tests/wal_recovery.rs`).
- `edict_pure` and `edict_read` evaluate compiled Ambyte values and write
  nothing themselves. `edict_read` reads alpha atoms by
  explicit node key. Under a host-selected typed graph aperture it also reads
  a node's outgoing edges of one type and a guided bounded closure
  ([Typed outgoing-edge and guided closure reads](application-contract-hosting.md#typed-outgoing-edge-and-guided-closure-reads)).
  Over a plain view it counts reads against a limit but does not record which
  slots it read; a recording effect frame records node and atom reads, and a
  typed recording frame also records graph reads
  (`crates/warp-core/src/edict_read/evaluate.rs`,
  `crates/warp-core/src/edict_effects/node_reads.rs`).
- Create-if-absent obstructs when the node already exists, even with identical
  content.
- `GraphStore::upsert_edge_record` does not check that an edge's endpoints
  exist (`crates/warp-core/src/graph.rs`).
- Footprint independence is a set test: any write overlapping another Action's
  read or write conflicts, including two identical writes
  (`crates/warp-core/src/footprint.rs`, `Footprint::independent`). Its key
  sets are nodes, edges, attachments, ports, and, since
  [flyingrobots/echo#917](https://github.com/flyingrobots/echo/pull/917),
  outgoing-edge ranges: an `OutgoingEdgeRange` names one source node
  (including its WARP) and one edge type, and a footprint claims ranges read
  (`r_read`, including an observed empty range) and ranges written
  (`r_write`). A write to a range conflicts with another Action's read or
  write of it, so a declared empty range conflicts with an insertion into it
  under a fresh edge id. Range keys take part in footprint and patch
  identities (`SlotId::OutgoingEdges` in `crates/warp-core/src/tick_patch.rs`)
  and survive scheduling, retained patches, provenance, and admission. Range
  conflicts participate in blocker computation: a rejected Action records the
  indices of the earlier Actions that blocked it, not the exact conflicting
  range. The limits: for fixed programs and native rules, range claims
  are declared, not witnessed. No graph accessor or edge writer records them
  automatically. A range claim does not cover the source node's presence,
  which needs its own node dependency. No Ambyte program gains graph mutation
  authority from it. For an admitted authored effect the runtime records the
  reads, derives the writes, checks both against the keys the effect declared,
  refuses a stale basis, and recovers the outcome in a fresh host.
- `WarpTickPatchV1::new` keeps one operation per canonical sort key, the last
  one supplied, and silently drops earlier operations with the same key
  (`crates/warp-core/src/tick_patch.rs`).
- The retained provenance record `EPRV0003` writes each receipt entry as rule,
  scope hash, scope, disposition, and blockers, with no per-entry length or
  version (`crates/warp-core/src/provenance_codec.rs`).
- An executable-operation Action batch selects at most 64 candidates
  (`ACTION_BATCH_CANDIDATE_LIMIT_V1`) and accepts at most 128 patch operations
  summed over its accepted Actions (`ACTION_BATCH_OPERATION_LIMIT_V1`); a
  candidate that would exceed the operation limit is obstructed rather than
  accepted (`crates/warp-core/src/echo_operation.rs`). These are Action-batch
  composition limits, not Tick limits: `WarpTickPatchV1::new` accepts an
  operation vector of any length.
- Recovery verifies each decided Action by outcome class
  (`crates/warp-core/src/trusted_runtime_host.rs`, ADR 0025). First, for
  every class, it recomputes the Action's basis posture against the scheduler
  Tick's parent and refuses history where the recorded posture disagrees.
  Then:
    - **Committed and `RejectedFootprintConflict`:** it reconstructs the
      preparation from the recovered parent state and refuses history whose
      package, installed-operation, invocation, basis, private-evaluation,
      patch, result, footprint, or preparation identity differs from the
      recorded evidence.
    - **Obstructed `BasisChanged`:** it verifies the invocation-admission
      evidence and the recomputed basis posture. It does not re-evaluate the
      Action.
    - **Other obstructions:** it re-evaluates the Action and requires the same
      pre-decision evidence, except that a scheduler-assigned `BudgetExceeded`
      (an Action-batch limit, decided after a successful evaluation) is accepted
      as a reconstructed preparation and verified through the batch
      reconstruction below. Finally, for every Action Tick and every outcome
      class, it reconstructs the whole Action batch's composition over the
      recovered parent state and refuses history where any reconstructed outcome
      differs from the recorded one; for each `RejectedFootprintConflict` it
      also recomputes the blocking earlier Actions and requires them to equal
      the recorded blockers.
- `echo_operation_written_slots_v1` collects the slots written between an
  origin and a commit parent by unioning each retained replay patch's
  `out_slots`. `WarpTickPatchV1::new` accepts `out_slots` independently of
  its operations, and only debug builds or `footprint_enforce_release` check
  that a rewrite stays inside its declared footprint.
- The state root is a full walk of the reachable graph on every commit. See the
  open state-root decision in
  [Sliced Readings and Copy-on-Write Strands](sliced-readings-and-copy-on-write-strands.md#open-decisions-that-bound-these-laws).

### One private candidate from a fixed sequence

This decision refines the [admission rules](one-admission-path.md) for a
profiled effect. The runtime owner can pin four more exact package identities
and their canonical bytes with `EchoOperationAdmissionPolicy::with_effect_sequence`.
The order is reading, decision, child effect, continuation. The root operation
takes the opaque event and produces the reading request. Each program receives
only the preceding program's canonical output. The continuation receives the
child's successful result before settlement. A program failure ends the whole
sequence with a typed refusal.

The entry event carries the policy identity in its `release` field. That
identity binds the entry package, ordered pins, authority and limits. The
installation record retains the bytes and pins. Recovery verifies them again
without consulting a live package catalog. A sequence cannot nest another
sequence or supply a callback. All five packages must use profiled effects,
one authority profile and one tariff. Admission checks the sum of independently
verified bounds against the invocation and policy ceilings.

Before execution the scheduler reserves the union of declared keys. The
entry and reading declarations select from the event. The decision, child
and continuation declarations select from a record containing the event
under `event`. All addresses needed for reservation must therefore be known
at ingress. Each stage also checks its actual footprint against the declaration
selected on its received input. The ordinary scheduler coverage check applies
to the combined footprint.

Each stage evaluates at the same frozen parent with the remaining budget.
The first three stages are read-only. Child and continuation may write
distinct slots. The continuation sees the child's result through the handoff,
and reads the same parent as the child. An overlapping write fails completion.
One scheduler Action publishes the combined patch, one receipt and the charge
of all evaluated stages. Separate public submissions would expose a child
write if the continuation failed.

The [sequence witness](../../crates/warp-core/src/trusted_runtime_host/effect_tick_tests/effect_sequence.rs)
checks publication and refusal across a filesystem WAL restart. This decision
covers a single parent.

### Fenced settlement of competing sequences

For [#1868](https://github.com/flyingrobots/echo/issues/1868) a realm owns
one writer head on one worldline. Its entire graph is the mutable precondition.
The cost of this conservative choice is that unrelated writes can conflict.
No mutable reads or writes can cross that parent. A candidate binds its
attempt, realm, epoch, canonical invocation, release, full parent, aggregate
footprint, patch and output. The caller cannot supply a patch. Preparation
runs the five stages on a private replay of the accepted prefix.
The genesis identity binds every store and instance, including detached
nodes, edges and attachments that the reachable snapshot root omits.
Creation and recovery use the supplied graph, root and commitment profile
as a fresh worldline at Tick zero. Only replay of this realm’s log supplies
prior Ticks, transaction counters and ingress deduplication evidence.
The canonical event carries the admission policy ID in `release` and
`Fence::anchor(attempt)` in `anchor`. The trusted realm chooses the attempt
identity once for the logical event and preserves it across redelivery.

One exclusive filesystem writer orders candidate settlements, resolutions and
epoch transfers. A matching parent admits one combined Tick. A stale parent
instead records the old and new basis, read-set digest, attempt, candidate,
realm, epoch and order under one outcome identity. It publishes no Tick. The
attempt remains open. Transferring authority advances the epoch and fences
old requests while preserving every pending conflict and terminal slot.

The first resolver contract is terminal. A separately pinned effect program
runs against the current parent. `Realm::resolver_input` recovers the original
event with only `anchor` replaced by the rejection identity. The resolver’s
verified consequences define the application response. One commit publishes
that Tick, consumes that outcome and fills that attempt's terminal slot.
Redelivery can inspect the original evidence but cannot execute a second
settlement. A fair driver resubmits pending work while the realm advances
and retains its genesis, admitted programs and evidence. Missing evidence,
a refused program or a storage failure cannot synthesize a result.

A first write interrupted before rename leaves an empty `realm.lock` file.
Creation can retry under the exclusive lease only while that file is empty
and no WAL exists. After syncing the first image and directory, the writer
sets the lease file length to one byte and syncs it before returning a handle.
A visible WAL always requires recovery, which finishes an interrupted mark.
The mark prevents recreation if an established realm loses its WAL.

The realm WAL is the sole publication point. The writer opens its directory
before acquiring the lock. All later operations use that open directory,
even when the process changes working directory. Each durable replacement keeps
the entire ordered prefix, including invocations. The private runtime has no
second durable log. The writer syncs the new file before renaming it, then
syncs the directory before acknowledging publication. An interrupted writer
can leave a visible rename whose directory sync never succeeded. Recovery
holds the exclusive lease and syncs the directory before accepting the image.
If that sync fails, recovery exposes no handle. It checks the trusted genesis
and pinned policy, then repeats admission and execution to verify the ordered
decisions before serving reads. A storage error during publication requires
reopening before further work. This initial local
contract assumes a trusted directory, exclusive file locks, atomic replacement
and durable sync. It does not protect against a storage administrator rolling
back the whole directory. The WAL seals the full image to detect truncation
even at a record boundary. It holds up to 64 MiB including the seal. Replaying
from genesis trades speed for one recovery rule. The host needs available
storage and a fair driver for progress. The [race and recovery tests](../../crates/warp-core/src/trusted_runtime_host/effect_tick_tests/fenced_realm.rs)
exercise the [realm API](../../crates/warp-core/src/fenced_realm.rs).

## Lifecycle

```text
admitted package + invocation at an exact basis
-> scheduler selects the Action while constructing a Tick
-> bounded evaluation over a sliced reading of that basis
     records: every slot read, steps, allocation
     yields:  a canonical EffectProposal, or a typed obstruction
-> validation against the package's footprint law, budget, authority,
   identity law, and the basis
-> composition with other Actions under the existing independence rule
-> one decided Tick: patch, receipt, decided-Tick WAL record
```

Evaluation runs inside Tick construction, as ADR 0025 already requires for
Actions. Proposals are not persisted on their own. Recovery replays decided
Ticks and verifies each decided Action by its outcome class: it re-derives the
evaluation for the classes whose check does so, and verifies a `BasisChanged`
decided before evaluation without re-evaluating it (see [Recovery](#recovery)).
A pending Action is evaluated after recovery when the scheduler selects it.
Re-derivation is sound because evaluation is deterministic over a fixed
basis.

## EffectProposal

A proposal is a canonical value with a domain-separated identity:

```text
EffectProposal {
  basis                  exact parent coordinate evaluated against
  readSet                slots read: node, alpha atom, outgoing edges by type
  effects [              in canonical order
    EnsureNode   { node, type, atom }      create, or require identical
    CreateNode   { node, type, atom }      require absent
    ReplaceAtom  { node, expectedAtomDigest, atom }
    EnsureEdge   { edge, from, to, type }  create, or require identical
    ReplaceEdge  { edge, expectedTo, to }  retarget an existing edge
  ]
  result                 compiler-declared application result bytes
  cost                   steps, read bytes, write bytes; allocated bytes
}
```

Every `node` is an instance-scoped `NodeKey { warp_id, local_id }` and every
`edge` an `EdgeKey`. An edge's `from`, `to`, and `expectedTo` are local node
ids in the edge's own warp, because a `GraphStore` holds one warp and an
`EdgeRecord`'s endpoints are local `NodeId`s within it. For `EnsureNode` and
`CreateNode`, `type` is the node record's type; for `EnsureEdge` it is the edge
record's type (`EdgeRecord.ty`), validated against the edge types the schema
admits, never against node types. `atom` is an
`AtomPayload { type_id, bytes }`: its `type_id` is a separate proposition from
the node type, and the
[two-plane law](../invariants/warp-two-plane-law.md) (L3) requires it in every
encoding and digest that includes the bytes. `ReplaceAtom` replaces both the
payload type and the bytes, and its `expectedAtomDigest` covers both.

Rules:

- **Effects are the only writes.** The proposal contains no prepared patch.
  Echo derives the patch from the effects.
- **Patch constructor.** The derived patch is built by
  `WarpTickPatchV1::new`, as the fixed-profile path builds its patch, with
  these arguments:
    - `policy_id`: the scheduler's policy id for the Tick;
    - `rule_pack_id`: the installed-operation identity;
    - `commit_status`: `Committed`;
    - `in_slots`: every node, edge, and attachment slot in the read set, the
      precondition and resolution slots, and the portal chains. A range key
      has a `SlotId` form (`SlotId::OutgoingEdges`), but the patch's slot
      arrays omit it, as the deriver does (`edict_effects/derive.rs:193` at
      `ecde3487`); the write-set and read-set digests cover it;
    - `out_slots`: the write set's node, edge, and attachment slots;
    - `ops`, in canonical effect order: `UpsertNode` then `SetAttachment` for
      a creating `EnsureNode` or `CreateNode`, and nothing for an identical
      `EnsureNode`; `SetAttachment` for `ReplaceAtom`; `UpsertEdge` for a
      creating `EnsureEdge`, and nothing for an identical one; and
      `UpsertEdge` with the same id and the new target for `ReplaceEdge`.

    The constructor sorts and deduplicates slots and operations itself. The
    patch digest is `WarpTickPatchV1::digest` of that value, which hashes every
    argument above.

- **Canonical order.** Echo sorts the effects the evaluator emits; the order in
  which evaluation produced them never reaches the identity. Each effect has a
  primary slot: the node record for `EnsureNode` and `CreateNode`, the atom for
  `ReplaceAtom`, and the edge for `EnsureEdge` and `ReplaceEdge`. Effects sort
  by the primary slot's class (node record, then attachment, then edge), then by
  its warp id bytes, then its local id bytes, compared lexicographically. A tie
  can occur only in a proposal that obstructs with `DuplicateEffectTarget`; it
  breaks by effect kind (`EnsureNode`, `CreateNode`, `ReplaceAtom`,
  `EnsureEdge`, `ReplaceEdge`), then by the effect's `EffectRow` bytes with its
  `atom` range zeroed, then by its atom bytes (see [Encoding and
  memory](#encoding-and-memory)); every semantic field of the effect, expected
  values included, is in those bytes. Blob ranges are assigned only after
  sorting, so emission order never reaches them. Sorting never removes an
  effect, so duplicates stay visible to the one-effect-per-slot rule.
- **One effect per slot.** No two effects in one proposal may target the same
  slot: one node record, one node's atom, or one edge. Targets are compared
  by canonical slot identity (the node id, the node id's atom, or the edge
  id), never by the effect's kind or form, so differently expressed effects
  cannot reach one slot undetected. `EnsureNode` and `CreateNode` target the
  node record and its atom, so an `EnsureNode` plus a `ReplaceAtom` of the
  same node collide, and an `EnsureEdge` plus a `ReplaceEdge` of the same
  edge id collide. A collision is a typed `DuplicateEffectTarget` obstruction
  before any patch is derived. Without this rule `WarpTickPatchV1::new` would
  keep only the last operation per key and silently drop effects the proposal
  identity names.
- **Slots.** One canonical slot model serves the target set, the write set,
  the read set, and the footprint. A slot is a node record, an attachment, an
  edge, or an outgoing-edge range key `(source node, edge type)` (see
  [Witnessed reads](#witnessed-reads-over-a-bounded-slice)). An attachment
  slot is an `AttachmentKey`: an owner node or edge and a plane. A node's
  atom is its alpha attachment. The same slot can instead hold a portal
  (`AttachmentValue::Descend`), so a write of an atom and a read of a portal
  on one node meet in one slot and conflict. Every slot is instance-scoped:
  node records and node attachments by `NodeKey`, edges and edge attachments
  by `EdgeKey`, and a range key by its source `NodeKey`, so equal local ids
  in different warps are different slots.
- **Portal chain.** When an effect or a read names a key in a descended
  warp, the footprint and a scoped Action's dependency set (kind `5`)
  include every portal attachment on the validated root-to-target
  reachability chain. Portals an effect's chain crosses are not part of the
  read set, which holds exactly what the program's view resolved, as
  [Generated Rule Authorship](../topics/GeneratedRules.md) requires for
  descended targets and as Echo's existing descent check already reads
  them. Each is a `ValueDigest` dependency on its `Descend` target. A
  co-scheduled write to a portal therefore conflicts, and a portal that
  changed between origin and commit parent, even if restored, obstructs with
  `BasisChanged`. Effects never write a portal. Every key an effect names
  must lie in the root warp or in a warp reached by a valid root-to-target
  chain at the basis; a key in a missing or unreachable warp is a typed
  `UnreachableWarp` obstruction, posture `Proposed`, `NotDerived`, decided
  before any patch is derived.
- **Target set.** The proposal's target set is the canonical set of slots its
  effects target: for `EnsureNode` and `CreateNode` the node record and its
  atom, for `ReplaceAtom` the atom, and for `EnsureEdge` and `ReplaceEdge` the
  edge. It is a function of the effects alone, defined for every proposal
  before validation, and its digest is part of the evidence.
- **Write set.** The proposal's write set is the target set less the slots of
  each `Ensure` whose target already exists identically in the basis (those
  are reads), plus the outgoing-edge range key of every edge the proposal
  creates or retargets: the `(from, type)` of a creating `EnsureEdge`, and the
  source and type of the basis edge a `ReplaceEdge` retargets. Range keys
  depend on the basis, so the write set is known only once validation has
  resolved each effect against it.
- **Effect preconditions.** Each effect states what must hold for it to
  apply, whether or not the program read it:
    - `CreateNode`: the node record and its atom are both absent. If either
      exists, including an atom without a node record, the effect obstructs
      with `PreconditionMismatch`, as today's create-if-absent does;
    - `EnsureNode`: the node record and its atom are both absent, or both
      present with identical node type, atom `type_id`, and atom bytes. Any
      other state, including a record without an atom or an atom without a
      record, is `ContentIdentityConflict`;
    - `EnsureEdge`: the edge is absent, or present with identical endpoints
      and type;
    - `ReplaceAtom`: the node record exists, else `NodeMissing` (as today's
      compare-and-set reports), and its alpha slot holds an atom
      (`AttachmentValue::Atom`) with the expected digest, else
      `PreconditionMismatch`. A slot holding a portal is therefore
      `PreconditionMismatch`, decided before any patch is derived, never a
      portal removed by the patch. An orphan atom without its record never
      satisfies a `ReplaceAtom` either;
    - `ReplaceEdge`: the edge exists with the expected target;
    - a creating `EnsureEdge` and every `ReplaceEdge`: each endpoint the
      edge will name (`from` and `to`, or the retargeted edge's source and
      the new `to`) exists, unless the same proposal creates it. An
      `EnsureEdge` that finds an identical edge is a read; it adds and
      retargets nothing, so its target is not checked, as invariant 4 and
      [Visibility and referential integrity](#visibility-and-referential-integrity)
      limit endpoint checks to edges the proposal introduces or retargets.
      Its source must still exist, because the identity law reads the
      source's type to check the edge's id; a missing source is
      `DanglingReference` at step 8, for an identical `EnsureEdge` as for a
      creating one;

    Every precondition slot is a read in the Action's footprint, is checked by
    validation, and belongs to the dependency set of a dependency-scoped Action
    (see [Basis, budget, retries](#basis-budget-retries)).

- **Ensure is idempotent only on identity.** An `EnsureNode` whose node exists
  with identical type and atom adds nothing to the patch and counts as a read.
  An existing node with different content is a typed
  `ContentIdentityConflict` obstruction. The same holds for `EnsureEdge`. This
  is the idempotent create profile that Ambyte's I-022 requires before
  duplicate content-addressed creation can be lawful.
- **Compare-before-replace.** `ReplaceAtom` and `ReplaceEdge` carry the value
  they expect. A mismatch is a typed `PreconditionMismatch` obstruction, the
  kind today's compare-and-set uses, with posture `Proposed`, `NotDerived`.
  It is never a merge. It is distinct from `BasisChanged`, which reports a
  dependency that changed after the origin (see
  [Basis, budget, retries](#basis-budget-retries)).
- **No deletes in this profile.** Persistent structures do not need them.
  Deletion needs its own design.
- **Identity derivation is the program's.** Echo checks that each node and edge
  id matches the identity law the package declares, so ids cannot be chosen to
  collide with unrelated nodes. A node or edge id that does not match is a
  typed `IdentityLawViolation` obstruction before any patch is derived. Echo
  does not invent ids.

### Identity laws

A package names its identity law by number, and Echo recomputes ids under it;
a digest alone could not be executed. One law is defined:

- **`1`, `ContentAddressV1`.** It applies by node type: the package's
  schema marks each node type `content` or `mutable`, and a record's type,
  which every record carries, decides, so no creation history is needed. An
  edge follows its source node's type.
    - A **content** node is created only by an `EnsureNode` whose id is its
      content address, together with every outgoing edge it will ever have,
      each by an `EnsureEdge` in the same proposal. It is immutable
      afterwards: a `ReplaceAtom` of it, a `ReplaceEdge` of an edge from it,
      a creating `EnsureEdge` from it in a later proposal, or a `CreateNode`
      of a content type is `IdentityLawViolation`.
    - A **mutable** node, such as an application's anchor (the buffer `B`
      in the trace), has a program-chosen id. It is created only by a
      `CreateNode`, which requires the id to be absent, and it may be
      replaced. An `EnsureNode` of a mutable type is `IdentityLawViolation`.
    - A content node's id is BLAKE3 over `echo.bridge.node-id.v1\0`, the
      warp id, the node type id, the attachment value digest of its atom (see
      [Evidence](#evidence)), the number of its outgoing edges as a
      little-endian `u64`, and, for each edge sorted by edge type id and then
      `to` local id, the edge type id and the `to` local id. Those are exactly
      the edges its creating proposal's `EnsureEdge` effects give it.
    - An edge from a content node has the content id BLAKE3 over
      `echo.bridge.edge-id.v1\0`, the warp id, the `from` local id, the edge
      type id, and the `to` local id. It is immutable, like its source.
    - An edge from a mutable node has the slot id BLAKE3 over
      `echo.bridge.slot-edge-id.v1\0`, the warp id, the `from` local id, and the
      edge type id: one edge per source and type, whose id stays the same when a
      `ReplaceEdge` retargets it. A creating `EnsureEdge` of it must carry that
      id. Because a non-bridge writer can store an edge under any id, step 2
      scans the source's whole outgoing bucket (see [Validation
      reads](#basis-budget-retries)) for every `EnsureEdge` and `ReplaceEdge`
      from a mutable source. Any other edge of the same type from that source is
      an alias, and the effect obstructs with `IdentityLawViolation`.
    - The law is implemented once, in `warp_core::content_address_v1`
      (`crates/warp-core/src/content_address_v1.rs`), which admission uses and
      which documents every domain byte, field order, width and endianness.
      A content node's outgoing edges are a set: the same edge type and `to`
      twice would share one content edge id, which admission refuses as a
      duplicate effect target, so `content_node_id` refuses a duplicate tuple
      rather than hashing or dropping it. The law has no edge-count ceiling;
      authoring interfaces may set their own. Independent vectors, frozen hex
      and mutation postcards in `crates/warp-core/tests/content_address_v1_tests.rs`
      check it without calling the module. The six successful frozen identities
      are shared files in
      [`tests/fixtures/content-address-v1/`](../../crates/warp-core/tests/fixtures/content-address-v1/README.md),
      with their exact inputs documented beside them. The runtime's
      [identity intrinsics](#identity-intrinsics) reproduce the node, edge
      and attachment vectors, and the published provider offers them.

    An `EnsureNode` whose content-typed target already exists adopts it only
    if the existing node's record, atom, and complete outgoing edge set equal
    what the proposal gives it. Echo then recomputes the id from those, so a
    node written under some other id is never adopted; a mismatch is
    `IdentityLawViolation`.

    Echo recomputes every id a proposal creates, and the id of every edge a
    `ReplaceEdge` or an identical `EnsureEdge` resolves from the basis (its
    slot or content id from the resolved record's source, type, and, for a
    content edge, target), and refuses a mismatch with `IdentityLawViolation`.
    A basis edge written by a non-bridge writer under some other id is
    therefore never adopted. `ReplaceAtom` names an existing mutable node,
    whose id is program-chosen.
    All ids are 32 bytes. A content node's id therefore commits to its content
    and its children, as Jim's rope requires, and no later effect can make it
    stale. A program computes the same BLAKE3 inputs through the
    [identity intrinsics](#identity-intrinsics); the published provider must
    offer them before an effect package can be produced.

### Identity intrinsics

An authored program computes `ContentAddressV1` ids and attachment digests
by calling four pure
intrinsics in the current `echo.dpo@2` target namespace. The frozen
`echo.dpo@1` profile does not name them (#985), and the runtime refuses an
`echo.dpo@1` identity callee as `UnsupportedProgram`. Each takes no type arguments and returns
one 32-byte id. Every id operand is exactly 32 bytes.

| Coordinate                         | Operands, in order                                                                                                                             | Result                                |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| `echo.dpo@2.contentAddress`        | warp id, node type id, atom type id, atom bytes (at most 1,048,576), outgoing edges (a list of at most 16 `{edgeType, to}` records of two ids) | the content node id                   |
| `echo.dpo@2.contentEdgeId`         | warp id, source node id, edge type id, target node id                                                                                          | the id of an edge from a content node |
| `echo.dpo@2.slotEdgeId`            | warp id, source node id, edge type id                                                                                                          | the id of an edge from a mutable node |
| `echo.dpo@2.attachmentValueDigest` | atom type id, atom bytes (at most 1,048,576)                                                                                                   | the atom's attachment value digest    |

The intrinsics hash with `warp_core::content_address_v1` and add nothing to
the law. Outgoing edges may be given in any order; every order names the same
node. The atom and edge ceilings belong to this authoring interface, not to
the law. They stay at 16 edges and 1,048,576 bytes for this contract; a wider
fan-out needs a separately versioned contract with revalidated costs.

A call evaluates its operands once, left to right, and requires each value to
inhabit its operand type; a value outside it is `InvalidArtifact`. A call with
the wrong number of operands or with type arguments is `UnsupportedProgram`
when the program is prepared. The call then charges all of its work before it
hashes. Beyond evaluating its operands, a call costs:

| Intrinsic               | Steps                                    | Storage bytes        |
| ----------------------- | ---------------------------------------- | -------------------- |
| `contentAddress`        | 71, plus 1 per atom byte and 67 per edge | 96, plus 64 per edge |
| `contentEdgeId`         | 70                                       | 96                   |
| `slotEdgeId`            | 69                                       | 96                   |
| `attachmentValueDigest` | 68, plus 1 per atom byte                 | 96                   |

Edge order does not change the cost. A cost rule published for these
intrinsics must be at least these amounts.

**Duplicate outgoing edges refuse.** A `contentAddress` call that names the
same (edge type, target) twice fails evaluation with the typed
`EvaluationError::DuplicateOutgoingEdge`. It returns no id, and the edge set
is never deduplicated: the law refuses that set, and an id for the
deduplicated set would name a node the program did not describe. The refusal
comes after the call's work is charged, so a call that cannot pay for its
operands reports the exhausted budget instead. The error carries no operand
bytes. This is a typed runtime refusal, not an authored obstruction. An
authored failure result would need a different result contract and
typed-failure runtime support. A future recoverable constructor would be
published separately and versioned, not changed in place (decision recorded
on flyingrobots/echo#972).

The runtime evaluator in `crates/warp-core/src/edict_pure/identity.rs`
implements these calls in intent expressions and source helpers, and a module
cannot define a helper at one of the four coordinates. Synthetic tests in
`crates/warp-core/src/edict_pure/identity_tests.rs` compare the results with
the frozen node, edge and attachment vectors and check the refusals, costs and
one-unit-short budgets above.

**Publication.** The `echo.dpo@2` catalog (`echo.dpo.intrinsics/v3`) is
catalog API v3. It publishes the four intrinsics as pure entries with
contract version `echo.content-address/v1`, the operand ceilings above, the
cost rules `contentAddress {base: 71, perArgumentMax: [0, 0, 0, 1, 67]}`,
`contentEdgeId {base: 70, perArgumentMax: [0, 0, 0, 0]}`,
`slotEdgeId {base: 69, perArgumentMax: [0, 0, 0]}` and
`attachmentValueDigest {base: 68, perArgumentMax: [0, 1]}`, and the edge type
`echo.dpo@2.OutgoingEdge`. The authored provider semantic source owns these
declarations (`pureIntrinsics` and `types`). The frozen `echo.dpo@1` catalog
stays API v1 and declares none of them.

**Helpers and fold steps.** An identity call is admitted wherever a pure
expression is: in the intent body, in a source helper and in a fold step,
which is a helper. All three judges admit it under the same pinned contracts
and charge it in the caller's or helper's summary. Before
flyingrobots/echo#1005 the verifier's helper call graph admitted only module
helpers and core builtins, so it refused a package the lowerer accepted when
a helper called a constructor. The public witness
`crates/warp-core/tests/fixtures/edict-helper-identity` computes an id in a
helper and chains two ids in a fold step, and the shared corpus
`crates/echo-edict-provider-lowerer/tests/fixtures/helper_identity_corpus.rs`
holds the lowerer, the verifier and warp-core to one verdict on it, on the
intent-body fixture, and on three forgeries of the helper package: the frozen
`echo.dpo@1` catalog in its lowering artifacts, a helper calling
`echo.dpo@1.contentAddress`, and a one-step declared budget.

**Admission.** The lowerer, the separate verifier and the runtime each state
the contract themselves and admit identity calls only when the pinned
`echo.dpo@2` catalog carries exactly those four entries and the edge type,
and Core's single `target` import is the selected profile. A catalog carrying
some but not all of them, or carrying them under another profile, is refused.
A call takes no type arguments; its operands must fit the ceilings; and the
providers charge the call's documented work at the operands' verified maxima,
which is also the catalog cost rule. The source's one `use target` line must
name the selected profile under its pinned digest. The provider tests in
`crates/echo-edict-provider-verifier/tests/public_identity_effect.rs` and the
runtime witness in
`crates/warp-core/tests/executable_operation_pipeline/public_content_address_effect.rs`
use the public compiler output in
`crates/warp-core/tests/fixtures/edict-content-address/`: the runtime returns
the six frozen vectors, ensures a node at its computed address, and refuses
duplicate edges and an insufficient budget.

**Atom replacement.** `attachmentValueDigest` returns the digest a
`ReplaceAtom` names as `expectedAtomDigest`; admission compares it with
`content_address_v1::attachment_digest` of the atom at the evaluation basis.
A program reads the atom and digests the bytes it read, so the expected
digest is bound to its read set (decision and rejected alternatives recorded
on flyingrobots/echo#1011's PR: a digest returned by the read, expected bytes
in `ReplaceAtom`, or a separate contract version). The public witness in
`crates/warp-core/tests/fixtures/edict-attachment-digest/` bumps a Buffer
this way: its digest of the atom `new` equals the frozen vector, derivation
accepts the replacement, a control that digests bytes it never read is
refused with `PreconditionMismatch`, and an insufficient budget is refused.

## Witnessed reads over a bounded slice

The program never declares what it read. Evaluation reaches state only through
a recording view over the basis, and the read set is exactly the set of slots
that view resolved: node records, alpha atoms, and outgoing edges by type. A
program has no other path to state, so the record is complete by construction.
This needs new instrumentation; today's `edict_read` only counts reads.

Absence is a dependency too. Every resolution is recorded with its outcome,
against the basis it was resolved at:

| Resolution                             | Recorded dependency                                                    |
| -------------------------------------- | ---------------------------------------------------------------------- |
| node or atom present                   | the slot and a digest of its value                                     |
| node or atom absent                    | the slot, observed absent                                              |
| outgoing edges of one type from a node | the source node and type, with the target set observed, empty included |

An `Ensure` that finds no existing node depends on that absence, so a
co-scheduled Action that creates the slot invalidates it like any other
changed read.

A read of the outgoing edges of one type from a node is a range, not a set of
known edge ids, so it needs its own footprint key. With edge ids alone, if
Action A observes no `canonicalHead` edge from `B` and co-scheduled Action B
creates a fresh one, their edge-id sets are disjoint and the test calls them
independent, although A's observed absence no longer holds. Echo's
`Footprint` has carried that key since
[flyingrobots/echo#917](https://github.com/flyingrobots/echo/pull/917): an
`OutgoingEdgeRange` `(source node, edge type)`, claimed in `r_read` and
`r_write`. Independence treats range keys like every other key: a write
against a read or write conflicts. What #917 does not do, and the bridge
must, is make the claims witnessed rather than declared. A range read claims
its range as a read. Every effect that creates or retargets an edge with that
source and type claims it as a write, in addition to the edge id.

A range read is checked and metered before it materializes anything. A
range read of an edge type outside the footprint law's `range_edge_types`
obstructs evaluation at once (`FootprintLawViolation`, posture `NoProposal`),
before it reads anything, so a package whose law admits no range read can
never produce a proposal that depends on one, and its static scoped
eligibility holds. For an admitted type, the view takes the length of the
source node's whole outgoing bucket, without copying an edge. `GraphStore`
keeps one bucket per source, not per type, so finding the matching edges
inspects every edge in it; the view therefore charges one step and 64
`read_bytes` for every edge in the bucket, matching or not, and compares the
bucket length, not the match count, with `max_range_edges`. If the length
exceeds `max_range_edges`, or the charge exceeds the remaining budget,
evaluation obstructs with `BudgetExceeded`, posture `NoProposal`, before any
edge is inspected. Otherwise the view writes the matching edges'
`EdgePairRow`s directly into the arena. Either way the source node's `ReadRow`
records the bucket length (`bucket`, `bucket_len`), so the read set witnesses
what decided the bound and the charge. Consumed cost and the read set
therefore depend only on the basis, and a high-degree node cannot force work
or allocation the budget did not cover.

These dependency kinds follow the
[Action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks)
decision (#837). Value and single-key absence dependencies are the kinds that
decision
supports. A read of outgoing edges by type is a topology dependency, which that
decision does not yet support. Eligibility is decided statically at admission,
never by the branch an evaluation takes. An Action keeps the whole-frontier
rule, whatever this invocation does, and commits only onto the exact basis it
was evaluated against, when its package's footprint law admits any of:

- an outgoing-edge range read (a non-empty `range_edge_types`);
- an edge write (a non-empty `write_edge_types`). Creating or retargeting an
  edge from a mutable source requires that no other edge of its type leave
  that source, and that depends on the source's whole bucket;
- a write of a content-addressed node type. Adopting an existing content node
  requires its whole outgoing edge set to match;
- node creation (a non-empty `write_node_types`). Creating a node requires its
  outgoing bucket to be empty, which depends on the whole bucket.

Each of these is a topology dependency: a write from outside the bridge (the
unrestricted `UpsertEdge` path) can add an edge to a bucket without changing any
single slot a scoped Action recorded. Every other bridge Action is eligible for
dependency-scoped validity; its writes are atoms of existing mutable nodes.
Widening that requires sound edge-set tracking under #837, not a looser rule
here.

The view resolves each slot on demand from the basis, as
[Sliced Readings and Copy-on-Write Strands](sliced-readings-and-copy-on-write-strands.md)
law 1 requires. The contract never depends on a complete materialized graph:
the read limit and the footprint law bound the slice. A range read beyond
`max_range_edges` or the budget obstructs evaluation itself (`BudgetExceeded`,
`NoProposal`), since it would materialize data. Every other read is authorized
by the view before its value reaches the program: a node, atom, or portal read
whose type (as `read_type` records it) is outside the law's read permissions,
or that would take the read set past `max_reads`, obstructs evaluation at once
with `FootprintLawViolation`, posture `NoProposal`, and the program never sees
the value. A read of a key in a descended warp first resolves its
root-to-target chain, as validation step 1 does for effect keys: each portal
crossed is charged, its owner authorized against `portal_owner_types`, and an
unreachable warp obstructs evaluation with `UnreachableWarp`, posture
`NoProposal`, before anything in it is read. So a forbidden or unreachable
value can never shape an evaluation obstruction, whatever exit the program takes
after the read.

A read that may find nothing names the type it expects: a node read names a node
type, and an atom read names an atom `type_id`. The view records the authorizing
type in every node and atom `ReadRow`'s `read_type` field: the record's actual
type when the read finds one, and the type the read named when it finds nothing.
The footprint law's `read_node_types` or `atom_types` decides from that field
whether each read is permitted, live and on recovery alike. An atom read of an
alpha slot that holds a portal (`Descend`) has the outcome `portal`: the program
sees the portal, never an atom. The view also reads the slot owner's node
record, charged as a node-record read, and records the owner's node type as the
row's `read_type`, with the portal's attachment value digest as `subject`. The
read is authorized when that type is in `portal_owner_types`, decided from the
row alone, live and on recovery. The portal is a `ValueDigest` dependency, and
the owner record is a resolved-record dependency, like any present value. A first
implementation may still sit on today's fully materialized worldline state, but
nothing in this contract may rely on that.

## Footprint law

### Set encoding

Every set-valued field in a footprint law or a schema is a CBOR array of
distinct elements in strictly ascending order. An id is a 32-byte byte string,
ordered bytewise. A pair is a two-element array ordered by its first element,
then its second. Admission refuses a law or schema with an unsorted or
duplicated set, rather than normalizing it. Record maps (`footprint-law`,
`graph-schema`, `node-type`) have the fixed text keys shown. The id-keyed maps
`node_types` and `edge_types` have 32-byte byte-string keys, each id at most
once. `edict.canonical-cbor/v1` orders map keys by their encoded bytes, which
for these equal-length keys is bytewise order of the ids. The complete shapes,
in CDDL, are:

```text
footprint-law = {
  "read_node_types": [* id], "write_node_types": [* id],
  "atom_types": [* id], "range_edge_types": [* id],
  "write_edge_types": [* id], "portal_owner_types": [* id],
  "max_reads": uint, "max_writes": uint, "max_range_edges": uint,
}
graph-schema = {
  "node_types": { * id => node-type },
  "edge_types": { * id => [* endpoint-pair] },
}
node-type = { "addressing": 0 / 1, "atom_types": [* id] }  ; 0 content, 1 mutable
endpoint-pair = [source: id, target: id]
id = bstr .size 32
```

No other key may appear, and every key shown is required, so each law and
schema has exactly one encoding and one identity.

The package declares a footprint law, fixed per package with no invocation
parameters. It is an `edict.canonical-cbor/v1` map, in the exact shape that [Set
encoding](#set-encoding) gives, with these entries: `read_node_types` and
`write_node_types` (sets of node type ids), `atom_types` (the atom `type_id`s it
may read or write), `range_edge_types` (edge types it may read as outgoing
ranges; empty makes it eligible for scoped validity), `write_edge_types`, the
unsigned counts `max_reads` (at most 4,096), `max_writes` (at most 256), and
`max_range_edges` (per range read, at most 65,536), which admission checks
against these effect-profile ceilings so no law can overflow the arena's sizing
arithmetic (Echo's provider lowerer and verifier apply the same shape and
ceilings, so they never publish or accept a law admission refuses), and `portal_owner_types` (node types whose alpha portals an effect or
read in a descended warp may cross; empty confines the package to its root
warp). Each portal on a validated chain must be owned by a node of one of these
types, or validation obstructs with `FootprintLawViolation`. The bridge does not
traverse edge-owned (beta) portals: an edge has no node type for this law to
admit, so a chain crossing one is `FootprintLawViolation` at step 1, before any
owner record is read. The counts are taken after deduplication:
`max_reads` bounds the rows of the witnessed read set (one per slot, or one per
named type for an absent slot read under several types; see the sort orders in
[Encoding and memory](#encoding-and-memory)), where one range read is one row (its
range key) and its edges are bounded by `max_range_edges`; `max_writes` bounds
the resolved write set after Ensure resolution, range keys included, so an
identical Ensure adds nothing. Validation reads are bounded by the budget, not
by `max_reads`. The law's canonical bytes are part of the program's identity. At
validation Echo checks:

- every node type, atom `type_id`, and edge type an effect writes is admitted
  by the package's typed graph and attachment schema, which ADR 0023 requires
  the package to bind, including which atom types a node type may carry. A
  violation is a typed `SchemaViolation` obstruction, posture `Proposed`,
  `NotDerived`;

- the witnessed read set, the precondition slots, and the proposal's target
  set lie inside the law;
- counts do not exceed the declared maxima;
- once validation has resolved each effect against the basis, the complete
  write set, range keys included, and its counts lie inside the law. A range
  key is known only after resolution: a `ReplaceEdge` whose basis edge has a
  source or type outside the law fails here, before any patch exists;
- the derived patch's actual footprint equals the proposal's write set (see
  [EffectProposal](#effectproposal)). The actual footprint is computed in the
  same slot model: each node upsert writes the node record, each attachment
  set writes the node's atom, and each edge upsert writes the edge and the
  range key of its source and type.

The schema check yields a typed `SchemaViolation` obstruction and the law
checks a typed `FootprintLawViolation`; both run before any patch is derived,
with patch tag `NotDerived`, at the steps [Validation order](#validation-order)
gives them, after the facts an effect does not carry have been resolved. The
patch equality can only run after derivation; a mismatch is a typed
`FootprintMismatch` obstruction with patch tag `Derived`, recording the patch
digest it compared. Neither commits a patch.
Independence between Actions in one Tick uses the witnessed footprints,
including outgoing-edge range keys, under the existing rule: write against read
or write conflicts, read against read does not.

Reading a large shared subtree costs footprint entries but never conflicts.

An `Ensure` of a node or edge that already exists identically in the basis is
a read, not a write, so Actions that share existing structure do not conflict.
Two Actions in one Tick that both create the same new content-addressed node
do write the same slot, and the existing rule makes the later one obstruct.
This design adds no merge rule for identical writes. Every Action's write
set, and so whether its `Ensure` is a read, is resolved against the Tick's
commit parent, never against the writes of Actions accepted earlier in the
same Tick. A later Action therefore cannot turn an earlier Action's new node
into a read of its own, even under dependency-scoped validity, whose value
comparison runs at the validation position. The rejected Action's
outcome is final (see Retries); a new submission evaluated later finds the
node in its basis, so its `Ensure` is a read and does not conflict.

### Admission refusal reasons

Every package-admission refusal names the check that refused it with a
stable reason code, `EchoOperationAdmissionError::reason_code` (echo#1023).
A refused authored-effect program carries an `effect-program.*` code, in the
scheme the provider uses for its own effect-program refusals (echo#1018):
`program-envelope`, `graph-schema`, `footprint-law`,
`footprint-law.max-reads`, `footprint-law.max-writes`,
`footprint-law.max-range-edges`, `resource-limits`, `compiled-program`,
`graph-read-declaration` and `compiled-binding`. Other artifact refusals carry
their category's `artifact.*` code, and policy refusals an `admission.*` code.
The graph-schema and footprint-law codes are the ones the lowerer and the
verifier report for the same check. The verifier's
`runtime_admission_agreement` test admits every package of the shared
effect-program corpus through `EffectPackageHost` and requires the provider
and the runtime to reach the same verdict in the same reason class; the
corpus's executed entries, which only running refuses, are the named
exception.

## Validation order

Validation of a proposal runs in one fixed order, and the first failing step
decides the outcome, so a proposal that breaks several rules has exactly one
recorded obstruction:

1. warp reachability, at the evaluation basis, of every effect key and every
   key in the witnessed read set that lies in a descended warp: root first,
   effect keys in canonical effect order and then read keys in slot order,
   each chain crossed once. Each portal crossed costs one step
   and 64 `read_bytes`, charged before it is read; a crossing the remaining
   budget cannot cover is `BudgetExceeded`. A portal owned by a node whose
   type is not in the footprint law's `portal_owner_types` is
   `FootprintLawViolation`; reading the owner's node record to check that
   costs one more step and 64 `read_bytes`. A key in a missing or unreachable
   warp is `UnreachableWarp`, decided before any record is looked up. A warp
   unreachable at a scoped Action's origin obstructs even if a later Tick
   made it reachable. Each portal attachment and each portal owner's node
   record are dependencies (kind `5`), so step 3 catches a change to either,
   including an owner whose type changed;
2. resolution at the evaluation basis (for a scoped Action, its origin): in
   canonical effect order, read every record validation needs. That is the
   target of each `EnsureNode` and `CreateNode`, both its node record and its
   alpha atom slot, and the target edge record of each `EnsureEdge`, present or
   absent, which decides whether the effect writes or only confirms; for an
   `EnsureNode` whose content-typed target exists, a scan of that node's whole
   outgoing bucket and a hash of its atom. Those are compared with the proposal
   here: an existing node whose type, atom, or outgoing edges differ from what
   the proposal gives it is `ContentIdentityConflict` at this step, so the
   identity law at step 6 sees only content that matches. For every node the
   proposal creates, its outgoing bucket's length, which must be zero, since a
   node cannot be created over edges a non-bridge writer left under its id
   (`PreconditionMismatch` otherwise); each `ReplaceAtom`'s node record and
   current alpha value, hashed so its type and digest are known before the
   footprint law; each `ReplaceEdge`'s edge record; the source node record of
   every `EnsureEdge` and `ReplaceEdge`, whose type selects the edge-id rule,
   and, when that source is mutable, its whole outgoing bucket for the alias
   check; and the target node record of a creating `EnsureEdge` or a
   `ReplaceEdge`, each unless the proposal creates that node. Charges follow
   [Validation reads](#basis-budget-retries). Failures are `NodeMissing` for a
   `ReplaceAtom`'s missing node, `PreconditionMismatch` for a missing edge,
   `ContentIdentityConflict` for an existing content node that differs from the
   proposal, or `BudgetExceeded`; whether a present target matches is decided at
   step 8, and a missing endpoint is reported as `DanglingReference` there.
   Every record read here is a dependency (kind `4`): `ValueDigest` when present
   and `Absence` when absent, so step 3 catches a target or endpoint that an
   intervening Tick created, changed, or removed. After this step the complete
   write set is known;
3. the dependency-scoped history check, for a scoped Action
   (`BasisChanged`);
4. one effect per slot (`DuplicateEffectTarget`);
5. the schema (`SchemaViolation`), before the identity law, which reads the
   schema's node-type addressing. Every node type, edge type, and atom
   `type_id` an effect carries or step 2 resolved must be admitted; a node
   type must admit its atom type (for `EnsureNode`, `CreateNode`, and a
   `ReplaceAtom`'s resolved owner); a `ReplaceEdge`'s preserved edge type
   must be admitted; and for every creating `EnsureEdge` and every
   `ReplaceEdge`, the schema must admit the edge between its source and
   target node types, taken from the resolved records or from the
   proposal's own node effects. An endpoint step 2 found absent has no type
   and is skipped here;
6. the identity law (`IdentityLawViolation`). An edge whose source step 2
   found absent, and the proposal does not create, has no source type to
   select its id rule, so this step skips it; it is `DanglingReference` at
   step 8, as an absent endpoint is at step 5;
7. the footprint law, now that every slot is known (`FootprintLawViolation`).
   The witnessed read set was authorized read by read during evaluation; this
   step rechecks it from the recorded rows, as recovery does. The target set
   and the resolved write set, with
   its range keys, must lie inside its write permissions. The counts must not
   exceed its maxima. Each effect is permitted, and the slots it implies are
   authorized, exactly as this table gives; an implied slot found absent needs
   no type and passes here (an absent endpoint is `DanglingReference` at step
   8):

    | Effect                     | Its write requires                                         | Each present implied record requires                                                                                                                             |
    | -------------------------- | ---------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
    | `EnsureNode`, `CreateNode` | node type in `write_node_types`; atom type in `atom_types` | the existing target's node type in `read_node_types`; its atom type in `atom_types`; each scanned bucket edge's type in `write_edge_types` or `range_edge_types` |
    | `ReplaceAtom`              | new atom type in `atom_types`                              | owner node type in `read_node_types`; current atom type in `atom_types`                                                                                          |
    | `EnsureEdge`               | edge type in `write_edge_types`                            | source and target node types in `read_node_types`; bucket edges' types in `write_edge_types` or `range_edge_types`                                               |
    | `ReplaceEdge`              | edge type in `write_edge_types`                            | source and new target node types in `read_node_types` (the old target is never read); bucket edges as for `EnsureEdge`                                           |

    So an Action that only replaces atoms of existing nodes needs no
    `write_node_types`, as dependency-scoped validity requires;

8. the remaining effect preconditions, effect by effect in canonical order,
   and within an effect in the order its precondition list gives
   (`PreconditionMismatch`, `ContentIdentityConflict`, `DanglingReference`,
   or `BudgetExceeded` when a validation read exceeds the remaining budget);
9. patch derivation and the actual-footprint equality
   (`FootprintMismatch`);
10. composition (`RejectedFootprintConflict`);
11. the Action-batch operation limit (`BudgetExceeded`), tested only for a
    candidate with no blockers, as today's scheduler does.

Steps 1 through 8 yield `NotDerived`, and steps 9 through 11 yield
`Derived`. Within a step that examines several effects, the first failing
effect in canonical order decides. Steps 1, 2, and 8 can yield more than one
kind; within step 1 a crossing is charged, then its owner checked, then the
next portal read.

## Visibility and referential integrity

Validation enforces invariant 4 before a proposal can join a Tick, through
the endpoint preconditions defined in [EffectProposal](#effectproposal):

- every creating `EnsureEdge` and every `ReplaceEdge` endpoint exists in the
  basis or is
  created by an `EnsureNode` or `CreateNode` in the same proposal;
- every edge a `ReplaceEdge` retargets exists in the basis with the expected
  target.

A missing endpoint is a typed `DanglingReference` obstruction with no patch.
Because endpoints are precondition reads, a co-scheduled Action that writes
one conflicts, and a delayed Action whose endpoint changed in the intervening
history obstructs with `BasisChanged`, even if the endpoint was restored.

Validation examines only the edges the proposal adds or retargets, and the
endpoints those edges name. An existing dangling edge elsewhere in the basis
neither obstructs an unrelated proposal nor is repaired by it. Whether Echo
should reject dangling edges from every writer is a separate decision.

Commit then makes partial visibility impossible by construction. All of an
Action's effects belong to one Tick. Observers, readings, and later Actions bind
to committed Tick coordinates, and a Tick is published only after its decided
WAL record. The order of operations inside the Tick's patch is therefore never
observable: the coordinate before the Tick shows the old head, and the
coordinate after shows the new head with every node and edge the proposal
introduced. Pre-existing structure the head now reaches is whatever the basis
held; this design validates only what the proposal adds or retargets.

## Basis, budget, retries

- **Basis.** Reads, including observed absences, are taken from the exact
  basis: the materialized state at that coordinate, which replaying the
  worldline's patches determines exactly. That state includes records no
  longer reachable from a root, and a keyed read resolves them. This is
  observable bridge semantics, not a storage detail: a record leaves the
  state only through a patch that deletes it, and no host may drop one
  outside a Tick. Retention governs only the history before a coordinate.
  The state root does not commit to unreachable records, so a keyed read of
  one is bound by the coordinate and replay. Any future reclamation of
  unreachable records must either preserve what a keyed read observes, for
  example by deleting them in a Tick's patch, or ship as a new version of
  these semantics; it can never silently change what an Action reads. At commit,
  every `expected…` value and every recorded dependency that a co-scheduled
  Action wrote must still hold; an overlap with an earlier accepted Action in
  the same Tick is `RejectedFootprintConflict` (see **Within one Tick** below).
  Action validity across ticks keeps its existing rules, and an Action is never
  re-stamped as if it had been evaluated against a later basis.
- **Two kinds of basis change.** The first bridge profile implements only the
  whole-frontier kind; dependency-scoped validity is deferred for it (see
  [What merging accepts](#what-merging-accepts)), and the scoped text here is
  retained design for a later profile. Today's executable programs have fixed,
  statically known reads, so Echo decides dependency-scoped validity before
  evaluation. A bridge Action's reads are known only by evaluating it, so the
  bridge splits basis change in two:
    - **Whole-frontier `BasisChanged`,** decided before evaluation: the Action
      is not eligible for dependency-scoped validity (its footprint law admits
      a range read, an edge write, or a content-node write; see
      [Witnessed reads](#witnessed-reads-over-a-bounded-slice)) and its evaluation basis is
      no longer the commit parent. Posture `NoProposal`, empty read set, no
      evaluation.
    - **Dependency-scoped,** decided after evaluation: the Action is eligible,
      so Echo evaluates it at its recorded origin basis, then checks its
      dependency set against the history between that origin and the commit
      parent. The dependency set is every witnessed read, presence and
      absence, plus every effect precondition defined in
      [EffectProposal](#effectproposal), whether or not the program read it,
      including each edge endpoint. Consistent with the Action validity across
      ticks decision, a dependency that changed in that history counts as
      changed even if it was later restored.
    - **How a restored value is detected.** Comparing current values cannot
      see a change from A to B and back to A. The history check therefore
      compares slots, not values: it uses the set of slots written by the
      retained replay patches from the origin to the commit parent. A
      dependency whose slot is in that set has changed, whatever its value
      now. The set is derived from each patch's replay operations, in the
      slot model of the actual footprint, never from its declared
      `out_slots`, which a release build does not check against the
      operations (see [Current implementation](#current-implementation)).
      `echo_operation_written_slots_v1` must therefore project operations, or
      verify that `out_slots` covers them exactly and treat any mismatch as
      unknown. Value comparison runs only at validation, against the commit
      parent, as the **Order** bullet below places it. No new versioning system
      is added.
    - **Unknown history is decided before evaluation.** The written set
      depends only on the origin and the commit parent, so Echo computes it
      before evaluating the Action. If any Tick in the interval has no
      retained replay patch, or its writes cannot be derived, the set is
      unknown and the Action takes the whole-frontier rule at once: since the
      origin is not the commit parent, it obstructs with whole-frontier
      `BasisChanged`, posture `NoProposal`, validity `WholeFrontier`, empty
      read set, zero consumed budget, no evaluation.
    - **Evaluation obstructions stand.** An evaluation that obstructs before
      producing a proposal (`BudgetExceeded`, or an authored guard) keeps
      that obstruction with posture `NoProposal`. Its later reads never ran
      and it has no effects, so its dependency set is incomplete, and it is
      never reclassified as `BasisChanged`. It commits nothing either way.
    - **Order.** For a proposal, the history check runs immediately after
      evaluation and the reachability and origin resolution of steps 1 and 2 of
      the [Validation order](#validation-order), and before any other
      validation. If a dependency changed, the Action obstructs with
      `BasisChanged`, posture `Proposed` with patch tag `NotDerived`, and keeps
      its witnessed read set and the dependency it names as changed. No patch is
      derived from a proposal whose dependencies changed, so a proposal that
      would also have failed validation (for example `DuplicateEffectTarget`)
      still has one encodable outcome. Only when every dependency holds does
      validation run. Echo never validates a delayed Action without its actual
      dependencies.
    - **Within one Tick, footprints before earlier writes.** Every check before
      composition, preconditions and expected values included, runs against the
      Tick's commit parent, never against writes accepted earlier in the same
      Tick. The exceptions are resolution and warp reachability, which run
      at the evaluation basis (see [Validation order](#validation-order)). Composition then reserves each candidate's complete footprint
      (witnessed reads, precondition reads, and write set) in canonical order,
      and any overlap with an earlier accepted Action in which either of the two
      writes the slot is `RejectedFootprintConflict` with its blockers, as the
      [within-one-tick rule](../topics/GeneratedRules.md#action-validity-across-ticks)
      requires.
      Read against read never conflicts, so Actions that share existing
      structure both proceed. A candidate with no such overlap depends on no
      slot an earlier Action wrote, so its values at the validation position
      (the commit parent plus earlier accepted writes) equal its values at the
      commit parent. A later Action that expects a value an earlier Action
      replaced is therefore a footprint conflict, never a
      `PreconditionMismatch`.
- **Budget.** The delegated budget stays `EchoOperationBudgetV1`, with its three
  axes: steps, read bytes, and write bytes. For an effect program, admission
  refuses a package ceiling or delegated budget above the effect profile's
  fixed `EFFECT_BUDGET_CEILING_V1`: 1,048,576 steps, 64 MiB of `read_bytes`, and
  16 MiB of `write_bytes`. A proposal also holds at most 1,024 effects
  (`EFFECT_COUNT_CEILING_V1`), counted at emission, whether or not they write;
  the 1,025th obstructs evaluation with `BudgetExceeded`, posture `NoProposal`.
  Every region the arena sizes from a budget or a count is therefore bounded,
  and sizing arithmetic cannot overflow. Evaluation is metered as
  `edict_pure` already meters it. Each effect is charged when emitted, whatever
  validation later resolves: one step, plus `write_bytes` of 64 and the atom's
  byte length for `EnsureNode`, `CreateNode`, and `ReplaceAtom` (the charge
  today's compare-and-set makes for its replacement), or 128 for `EnsureEdge`
  and `ReplaceEdge`. A large payload therefore cannot fit a budget that would
  not cover its bytes. Exhausting any evaluation limit obstructs with
  `BudgetExceeded`, posture `NoProposal`, and no patch. Allocation is not a
  delegated axis: evaluation is bounded by the `max_allocated_bytes` the program
  map declares, and exceeding it is likewise `BudgetExceeded` with `NoProposal`.
  Admission refuses a program that declares more than the effect profile's fixed
  ceiling, `EFFECT_ALLOCATION_CEILING_V1` (16 MiB), which every host
  implementing the profile must provide. So no host's own limit enters an
  outcome: a host that cannot provide the declared bytes fails as a host fault
  and decides nothing, as **No host-dependent decisions** below requires. The
  allocated bytes are recorded as evidence, never compared against the delegated
  budget.
- **Evaluation reads are charged.** The recording view charges each read
  before it resolves it, in the order the program makes them. A node-record
  read costs one step and 64 `read_bytes`, present or absent. An atom read
  costs one step and 64 `read_bytes`, plus the atom's byte length when it is
  present, so a large atom cannot be read beyond the budget. Range reads are
  charged as [Witnessed reads](#witnessed-reads-over-a-bounded-slice) states.
  A read the remaining budget cannot cover obstructs with `BudgetExceeded`,
  posture `NoProposal`, before anything is read; its charge is not added to
  the consumed budget, which records every charge made before it.
- **Validation reads are charged.** Every slot validation reads is charged once
  per Action, before it is read, at the first step that reads it, and never
  again: a node record or an atom's presence costs one step and 64 `read_bytes`,
  an edge record one step and 128 `read_bytes`, and hashing an atom's value adds
  its byte length. A slot the program's view already read is not charged again,
  since its value is known. A bucket scan reads every edge in the bucket as a
  full edge record, one step and 128 `read_bytes` each, and is charged for the
  whole bucket before any edge is inspected; a bucket length read alone costs
  one step and 64 `read_bytes`. A scan the remaining budget cannot cover
  obstructs before inspecting anything, and its charge is not added. So step 1
  charges the portals and owners' records of effect-key chains the view did
  not already walk; a chain the view resolved for a read was charged then and is
  reused without another charge,
  step 2 charges each resolved record, including every Ensure and Create target
  with its alpha slot, every edge source, and the outgoing bucket of an existing
  content node, per edge, with that node's atom, hashed at step 2 because the
  identity law at step 6 recomputes the node's id from it, and each
  `ReplaceAtom`'s current alpha value, whose digest step 8 then compares
  without charging again; step 8 charges nothing of its own. Charges come from
  the budget left after evaluation. A read the remaining budget cannot cover
  obstructs with `BudgetExceeded`, posture `Proposed`, `NotDerived`, at that
  step. The receipt's consumed budget is evaluation and validation together;
  `allocated_bytes` is evaluation alone.
- **Batch limit.** A proposal whose derived
  patch alone exceeds the Action-batch operation limit
  (`ACTION_BATCH_OPERATION_LIMIT_V1`) also obstructs with `BudgetExceeded` and
  no committed patch, rather than splitting across Ticks, but its posture is
  `Proposed` with a derived patch: the proposal exists, so its identity,
  target-set, write-set, and patch digests are recorded, not discarded. A
  proposal that fits alone but not beside the Actions already accepted into the
  batch is handled by the existing batch rule, which obstructs that candidate in
  this batch, likewise with posture `Proposed`.
- **Retries.** A decided outcome is final. An Action is identified by its
  submission (see Identity and existing contracts); once it is decided
  (committed, obstructed, or `RejectedFootprintConflict`), its outcome,
  receipt, and attribution never change, and a later success is never written
  over an earlier conflict. Echo's intake already enforces this: resubmitting
  identical content on the same head returns the existing submission as a
  `Duplicate`, with its original outcome and no new Tick. A real new attempt
  must differ, for example an invocation rebased onto the new head, or a
  causal parent citing the earlier outcome; that difference makes it a new
  submission with its own identity, attribution, and recorded evaluation
  basis. Like any Action, it is evaluated at that recorded basis, never
  re-stamped onto whatever state is current when the scheduler selects it,
  and then committed under the whole-frontier or dependency-scoped rule.
  Echo does not retry on its own; whether to submit again is the
  application's decision.
- **Pending is not retried.** An Action that was never decided, for example
  one whose Tick was lost in a crash before its WAL record, remains the same
  submission. It is evaluated again when the scheduler selects it; that is not
  a retry, because no outcome was ever recorded for it.
- **Verification is not re-admission.** Recovery re-evaluates decided Actions
  only to verify their recorded evidence (see [Recovery](#recovery)). It never
  re-decides them, never stamps a new outcome, and never applies a re-derived
  proposal.

## Identity and existing contracts

The bridge adds evidence, not a new identity root or a new authority path. Each
step below already exists except the proposal, which is evidence inside one
decision:

| Object     | Identity                                                                                                                                                                                      | Owner                                                                                                                             | Status             |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- | ------------------ |
| Submission | `submission_id = H("echo.intent-submission.v0", worldline, head, ingress_id)`; a Continuum occurrence key is hashed into `ingress_id`                                                         | [Submission Attribution](../topics/SubmissionAttribution.md), [canonical inbox sequencing](../spec/canonical-inbox-sequencing.md) | existing           |
| Action     | admitted package and projected invocation                                                                                                                                                     | ADR 0023, ADR 0025                                                                                                                | existing           |
| Proposal   | `H(Action, evaluation basis, canonical EffectProposal)` when evaluation produced a proposal; otherwise none (see Evidence); deterministic, so re-evaluation over the same basis reproduces it | this design                                                                                                                       | new, evidence only |
| Decision   | committed, obstructed, or `RejectedFootprintConflict`, recorded once in the Tick's attribution section by `submission_id`                                                                     | Submission Attribution                                                                                                            | existing           |

Consequences:

- **Admission** is unchanged: the bridge runs inside scheduler-owned Tick
  construction after ordinary admission, and adds checks; it removes none. V1
  admission refuses a package ceiling or delegated budget below the program's
  `minimum_budget()`. An effect program's minimum budget is fixed: one step and
  zero bytes on each byte axis, the least that can evaluate anything. Admission
  applies it exactly as V1 does, and everything above it is decided by
  evaluation (`BudgetExceeded`), never by admission.
- **Attribution** is unchanged: an Action batch already attributes each
  candidate to its own receipt entry. The proposal identity and digests below
  ride in that entry; the attribution section still names only submissions.
- **Tick scope.** Every `TickReceiptEntry` needs a `scope` and its
  `scope_hash`, which `action_batch_plan_digest` hashes. A fixed-profile
  Action's scope is its anchored node. A bridge Action has none, so its scope
  is synthetic and canonical: the worldline's root warp id, with the
  invocation identity's 32 bytes as the local id. Its `scope_hash` is
  `scope_hash(installed_operation_id, scope)`, as for fixed profiles. It names
  no graph node, is never read, and recovery recomputes it from the retained
  invocation.
- **Batch digests.** The batch rewrites and composition digests, under
  `echo:operation-action-batch-rewrites:v1\0` and
  `echo:operation-action-batch-composition:v1\0`, hash one identity tuple per
  applied member, each after a one-byte member kind (fixed `1`, bridge `2`), so
  the two kinds of tuple can never alias. A fixed member contributes its
  identity tuple. A bridge
  member contributes its proposal identity where a fixed member has its
  `preparation_id`, then its candidate patch digest, its `result_identity`,
  its invocation's evaluation-basis identity, and its write-set digest as
  its actual footprint. The rewrites digest takes the first element of each
  tuple, as a fixed member's is its `preparation_id`.
- **Durability** is unchanged in kind: the decided-Tick WAL record is the only
  persistence. Proposals are never retained apart from their Tick. The record
  gains a new layout version for the new evidence (see Evidence).
- **Package format.** There is one package, program, and invocation format,
  `echo.operation-package/v1`, `echo.operation-program/v1`, and
  `echo.operation-invocation/v1`, with their `v1` identity domains. A program's
  `kind` selects compare-and-set, create-if-absent, or an authored effect
  program (`edict-effect-program/v1`); an invocation carries the same `kind`.
  Fixed-profile packages, programs, and invocations keep their bytes and
  identities. A source-compiled package differs from a fixed-profile one in
  exactly these ways:
    - **Package.** `program` is an effect program, and the optional
      `application_result_projection` must be absent: an effect program's
      application result is its own output, which `result_identity` binds, so
      no projection can compete with it. The package carries no
      `obstruction_coordinate`, which a fixed-profile package requires: an
      effect program can return several obstructions, all declared in its
      embedded exports and checked arm by arm. Where a fixed program derives a
      package identity field from its profile, the effect program fixes it,
      using `profile_digest` (BLAKE3 over `echo:operation-profile:v1\0` and
      the length-prefixed label), and admission requires each equality:
        - `target_profile_identity` is the profile digest of
          `echo.operation-target.edict-effect/v1`;
        - `application_basis_schema_identity` is the profile digest of
          `echo.operation.basis.edict-effect/v1`;
        - `input_schema_identity`, `result_schema_identity`, and
          `obstruction_schema_identity` are the profile digests of
          `echo.operation.input.edict-effect/v1`,
          `echo.operation.result.edict-effect/v1`, and
          `echo.operation.obstruction.edict-effect/v1`;
        - `result_interpretation_identity` and
          `obstruction_interpretation_identity` are the profile digests of
          `echo.operation.result-interpretation.edict-effect/v1` and
          `echo.operation.obstruction-interpretation.edict-effect/v1`;
        - `evaluation_basis_schema_identity` is the profile digest of
          `echo.operation.evaluation-basis/v1`, as for fixed programs;
        - `footprint_contract_identity` is the footprint-law digest below.

        Together with the profile identities the program carries, this fixes
        every identity field of the package. `operation_coordinate` remains the
        application's text.

    - **Semantic closure.** The closure map with `lawpack_coordinate` and
      `lawpack_identity` both omitted: an effect package carries only an
      effect program, which requires their absence, so no sentinel lawpack is
      fabricated. A fixed-profile package requires both, as ADR 0023 requires.
      The closure has no identity of its own; its bytes are part of the
      package's.
    - **Effect program.** The program map with `kind`
      `edict-effect-program/v1`. Like a fixed program, it carries
      `interpreter_profile_identity` and `intrinsic_profile_identity`.
      Admission requires each to equal the package's value of the same name
      and the profile Echo implements for effect programs: the profile digests
      of `echo.operation-interpreter.edict-effect/v1` and
      `echo.operation-intrinsics.edict-effect/v1`. Any other value is refused
      as an unsupported profile. Its other entries are:
        - `compiled_program`, the compiled bytes;
        - `target_ir_identity`, which must equal the closure's;
        - `identity_law`, an unsigned integer naming an
          [identity law](#identity-laws); unknown values are refused;
        - `graph_schema`, the canonical bytes of a `graph-schema`;
        - `footprint_law`, the canonical bytes of a `footprint-law`;
        - `max_input_bytes` and `max_result_bytes`, each at most 65,536, the
          application input and result ceilings ADR 0025 sets. A result
          longer than `max_result_bytes` obstructs evaluation with
          `BudgetExceeded`, posture `NoProposal`;
        - `max_allocated_bytes`, the program's declared allocation ceiling,
          at most `EFFECT_READ_STORAGE_CEILING_V1` (16 MiB), which bounds
          evaluation and sizes the scheduler's evaluation arena;
        - `output_type`, the compiler-declared output type coordinate of the
          program's application result, which `result_identity` hashes.
          Admission requires it to be nonempty UTF-8 of at most 1,024 bytes,
          the bound fixed programs apply to result coordinates.

        The graph schema is the executable graph contract, a different
        artifact from the application's own schema declaration. The closure's
        `application_schema_identity` keeps naming that declaration, with its
        codecs and migration posture, as ADR 0023 requires. The graph schema
        is bound by the program identity, whose bytes contain it, so no
        equality between the two is required. The package's
        `footprint_contract_identity` must equal BLAKE3 over
        `echo:operation-footprint-law:v1\0` and the `footprint_law` bytes, so
        the attested footprint contract is exactly the law validation
        executes. The `graph_schema` is a map that Echo executes, not only a
        digest. `node_types` maps each admitted node type to its addressing,
        which the [identity law](#identity-laws) reads, and its atom types.
        `edge_types` maps each admitted edge type to its (source node type,
        target node type) pairs. Validation step 5 reads these relations
        directly. No artifact is attested under one identity and executed
        under another.

    - **Effect invocation.** The invocation map with `kind`
      `edict-effect-program/v1`. It carries the common entries
      (`authority_grant_identity`, `delegated_budget`, `evaluation_basis`,
      `operation_coordinate`, `package_id`) and the required
      `application_input_bytes`, the program's input in
      `edict.canonical-cbor/v1`, and none of the anchored node, replacement,
      or observation entries a fixed invocation has. Its `evaluation_basis`
      names the frontier exactly as a fixed invocation's does, and the same
      basis check resolves it there. Its application basis is the input
      itself: `application_basis_schema_identity` is the package's value
      above, and `application_basis_value_identity` is BLAKE3 over
      `echo:operation-edict-effect-basis:v1\0`, the input's length as a
      little-endian `u64`, and the input bytes. Admission recomputes both and
      refuses a mismatch, so the basis evidence is bound to the input the
      program evaluates. Admission checks only what it can check without a
      schema language: that the bytes are canonical and no longer than the
      program's `max_input_bytes`. The input's shape is the compiled
      program's to check, as its first act; a malformed input obstructs
      evaluation with the authored `InputRejected`, posture `NoProposal`. An
      effect program admits only effect invocations, and a fixed profile only
      its own invocations, so no invocation crosses between them.

    No other key may appear in any of these maps. The retained installation
    record is the same `echo.operation-installation/v1` map for every program
    kind, and recovery decodes its `package_bytes` with the one package
    decoder.

## Evidence

Each Action's receipt entry binds, in addition to its current fields:

- the proposal posture, a tagged value with exactly three variants:
    - `NotBridge`: the entry is not a bridge Action. Fixed-profile Actions and
      every other existing receipt entry take this variant. Its existing
      fields are encoded and hashed exactly as under receipt digest version
      4, and its row in the bridge table is all zero (posture `0`). No bridge
      evidence is manufactured for it;
    - `NoProposal`: no proposal exists, because evaluation obstructed before
      producing one (for example `BudgetExceeded` or an authored guard such
      as `BasisNotCanonical`) or never ran (whole-frontier `BasisChanged`).
      No proposal identity, target-set, write-set, or patch digest exists,
      and none is manufactured;
    - `Proposed { proposal identity, target-set digest, patch }`: evaluation
      produced a proposal. The target-set digest is always defined, because
      the target set depends only on the effects. `patch` is itself tagged:
        - `Derived { write-set digest, patch digest }` when Echo derived a
          patch: the proposal committed, was rejected at composition, or was
          obstructed by `FootprintMismatch` or an Action-batch limit. The
          write set is known only once validation has resolved each effect
          against the basis, so it is recorded only here;
        - `NotDerived` when no patch was derived: validation refused the
          proposal (`DanglingReference`, `ContentIdentityConflict`,
          `DuplicateEffectTarget`, `FootprintLawViolation`,
          `IdentityLawViolation`, `SchemaViolation`, `UnreachableWarp`,
          `NodeMissing`, `PreconditionMismatch`, or a `BudgetExceeded`
          charged by a validation read), or a
          dependency-scoped `BasisChanged` was decided before validation. No
          write-set or patch digest is manufactured; an overwrite patch that
          `Ensure` forbids is never hashed;
- for `NoProposal` and `Proposed`, the witnessed read-set digest, including
  observed absences, for every outcome that evaluated, because a refusal is
  still evidence of what the program saw; it is the empty set's digest when
  evaluation never ran;
- for `NoProposal` and `Proposed`, the validity rule, a tagged value:
    - `WholeFrontier`: the Action commits only onto its exact evaluation
      basis; the recorded basis posture is its evidence;
    - `Scoped`: the evidence the
      [Action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks)
      decision requires: the origin basis, the validation position, and one
      of three evidence forms, each recording only a comparison that actually
      ran:
        - `OriginOnly`, for every outcome decided before the history check: an
          evaluation obstruction, or a failure of reachability or resolution
          (steps 1 and 2 of the [Validation order](#validation-order)). No
          dependency comparison ran;
        - `HistoryChanged`, for a dependency-scoped `BasisChanged`: the
          dependency-set digest over each dependency's descriptor and
          comparison mode, and the first changed dependency in canonical
          order. Validation never ran, so no values were compared;
        - `Compared`, for every Action that passed the history check,
          whatever its later outcome: the dependency-set digest and a
          compared-values digest. The pre-composition checks compare, at the
          commit parent, the value of every effect-precondition and
          resolved-record dependency. Witnessed reads are verified by the
          history check's written-slot test, not by value, and are recorded
          as not compared. A precondition or resolved-record dependency
          those checks never reached, because validation stopped at an
          earlier step or a validation read exhausted the budget before
          hashing its value, is recorded as not compared, with no value. For
          an accepted
          Action these equal its values at the validation position (the
          commit parent plus the writes of every earlier accepted Action),
          because composition admits no overlap; a
          `RejectedFootprintConflict` is never compared at its validation
          position;

- for `NoProposal` and `Proposed`, consumed budget: evaluation and validation
  charges together, with `allocated_bytes` from evaluation alone. When
  evaluation never ran (whole-frontier `BasisChanged`, including unknown
  history), it is zero on every axis, and recovery verifies that.

**Dependency kinds and modes.** A dependency is its slot, its kind, and its
comparison mode:

- kind: value present `0`, observed absent `1`, expected value `2`, endpoint
  existence `3`, resolved record `4` (a record step 2 resolved, including an
  Ensure or Create target and an endpoint), and portal `5` (a portal
  attachment on an effect's chain, or its owner's node record);
- comparison mode: `ValueDigest` `0`, a payload-value dependency that
  compares the slot's value digest, and `Absence` `1`, a single-key absence
  dependency. These are exactly the two kinds the Action validity decision
  admits. Value present, expected value, endpoint existence, and portal use
  `ValueDigest`: an endpoint's dependency is on its node record's value, so it
  holds only while the node exists with that value. Observed absent uses
  `Absence`. A resolved record uses `ValueDigest` when step 2 found it and
  `Absence` when it did not. Positive presence alone is not a mode.
  Revision-sensitive and identity-sensitive dependencies are refused at
  admission and have no tag.

A scoped Action reads no edge ranges (an edge read keeps the whole-frontier
rule), so its dependency slots are node records, attachments (atoms and
portals), and edges.

**Value digests.** A present slot's value digest is BLAKE3 over a
class-specific domain tag and its canonical fields:

- node record: `echo.bridge.node-value.v1\0`, then the node type id;
- attachment: `echo.bridge.attachment-value.v1\0`, then for an atom tag `0`,
  its `type_id`, its byte length as a little-endian `u64`, and its bytes, or
  for a portal tag `1` and its target warp id. `expectedAtomDigest` is this
  digest of the expected atom;
- edge: `echo.bridge.edge-value.v1\0`, then the edge type id and the local
  `from` and `to` node ids.

The read-set, target-set, write-set, dependency-set, and compared-values
digests, and the byte images they hash, are defined in
[Encoding and memory](#encoding-and-memory).

The submission identity is present in every variant. An identified submission
whose evaluation produced no proposal is a different evidence state from an
evaluated proposal, and the receipt keeps them distinct.

**Proposal identity.** The proposal identity is BLAKE3 over
`echo.bridge.effect-proposal.v1\0` followed by the proposal's canonical
image, defined in [Encoding and memory](#encoding-and-memory).

The proposal identity is `H(Action, evaluation basis, canonical
EffectProposal)` in this encoding, and the canonical `EffectProposal` contains
every effect in canonical order, so the identity binds the exact evaluated
effects (invariant 5). The target-set digest and, when a patch was derived, the
write-set and patch digests are derived from those same effects. Proposals are
not retained apart from their Tick; the binding is checked by re-deriving the
proposal, as the recovery matrix below requires for every class that carries
one.

Today every `BasisChanged` is decided before evaluation runs
(`echo_operation.rs`). For bridge Actions that remains true only of the
whole-frontier case; a dependency-scoped `BasisChanged` is decided after
evaluation and keeps its evidence (see Basis, budget, retries).

These fields change the receipt entry's encoding, which commit hash v3 binds,
and its retained layout. `EPRV0003` has no per-entry length or version, so a
legacy decoder would read the new fields as blocker data. The new evidence is
therefore written only under a new retained provenance record version,
`EPRV0004`, and a new receipt digest version, 5. The retained magic alone is
not enough, because it sits outside the receipt digest that commit hash v3
binds: receipt digest version 5 puts every entry's proposal posture and, for
bridge entries, the target-set digest, patch tag with its digests, read-set
digest, validity rule with its scoped evidence, and consumed budget into the
digest's preimage. Two validations that compared different values therefore
have different receipt identities, and a version-4 receipt identity never
changes meaning. Ticks that mix bridge and `NotBridge` entries encode in
`EPRV0004` without fabricated evidence.

**Receipt and outcome records.** The `EPRV0004` bridge table, the receipt
digest version 5 preimage, and the `EOACT004` retained Action outcome are
defined in [Encoding and memory](#encoding-and-memory). Fixed-profile
Actions keep `EOACT003`, its decoder is unchanged, and each record decodes by
its own magic. Recovery requires the `EOACT004` outcome coordinate to equal
the receipt's bridge-row coordinate.
The implementation adds this row to
[Submission Attribution's format table](../topics/SubmissionAttribution.md#format-binding-and-legacy)
when it lands:

| Receipt                                   | Receipt digest | Retained record | Commit hash |
| ----------------------------------------- | -------------- | --------------- | ----------- |
| Commit-bound section with bridge evidence | version 5      | `EPRV0004`      | v3          |

Only a Tick that contains a bridge Action uses receipt digest version 5 and
`EPRV0004`; a Tick of fixed-profile Actions alone keeps version 4 and
`EPRV0003`, byte for byte.

The `EPRV0003` decoder and receipt digest version 4 stay unchanged, retained
legacy Ticks recover through them byte for byte, a mixed history decodes each
record by its own magic, and an `EPRV0003` record never carries the new
fields.

### Recovery

The bridge keeps Echo's existing recovery verification and extends it to the
new evidence. Verification is not re-admission.

- A decided Tick is recovered from its WAL record by replaying its patch.
  Echo then checks the patch digest and the commit hash, which binds the
  receipt and its attribution section, so the recovered evidence is exactly
  the evidence that was committed. Recovered state comes from the committed
  patch, never from a re-derived proposal.
- Recovery keeps the per-class verification described in
  [Current implementation](#current-implementation) and adds the new evidence
  to whatever each class already compares, as the matrix below states. Any
  disagreement refuses the history.
- The comparison never changes a decision. The recorded outcome, receipt, and
  attribution stand as written; a re-derived proposal is checked against them
  and then discarded.
- An Action recorded as `Scoped` follows
  [Action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks):
  for a `Proposed` outcome recorded as `OriginOnly`, recovery replays only
  the pre-history failure (reachability or resolution) and requires the same
  obstruction, without reconstructing a dependency set that live execution
  never built. For one recorded as `HistoryChanged` or `Compared`, it
  recomputes the complete dependency set (every witnessed read and every
  effect precondition) and the
  written-slot set from the replay operations. It then repeats what live
  execution did, in the same order: the history check, the pre-composition
  checks against the commit parent, and the batch composition, and it
  rebuilds the recorded evidence form from the comparisons those steps
  actually make. A `RejectedFootprintConflict` is verified through its
  preparation against the commit parent and its recomputed blockers, never
  by validating it at its validation position. Recovery refuses a history
  whose evidence form, dependency-set digest, compared-values digest,
  changed dependency, or result differs. For an evaluation obstruction it
  re-evaluates at the origin.
- An undecided Action stays the same pending submission and is evaluated when
  the scheduler next selects it.

Recovery matrix. "Existing check" is what recovery verifies today for that
class; "Added" is what the bridge adds. "Effects bound" means the re-derived
effects must hash to the recorded proposal identity and reproduce the
recorded target-set digest and patch tag, with the write-set and patch
digests when it is `Derived` (invariant 5).

Two checks apply to every row and are not repeated in it, because recovery
already performs them for every Action Tick: the basis posture is recomputed
against the scheduler Tick's parent, and the whole Action batch's composition
is reconstructed and every reconstructed outcome must equal the recorded one.
The bridge keeps both. The reconstruction already compares declared
outgoing-edge range keys and recomputes blockers, as earlier-Action indices
(#917); the bridge
supplies the range keys that its witnessed reads and effects claim, and its
precondition reads, to that reconstructed composition. The scoped-validity recomputation
above likewise applies to every row recorded as `Scoped`.

| Outcome                                                                                                                                                                                                                                                            | Posture                  | Existing check                                                            | Added                                                                                                                                                                                                                |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------ | ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Committed                                                                                                                                                                                                                                                          | `Proposed`, `Derived`    | replay patch; reconstruct preparation; compare identities                 | effects bound; read-set digest; the row's `patch_digest` equals this Action's re-derived candidate patch; the Tick's replay patch equals the batch composition of every accepted candidate                           |
| `RejectedFootprintConflict`                                                                                                                                                                                                                                        | `Proposed`, `Derived`    | reconstruct preparation; compare identities; recompute recorded blockers  | effects bound; read-set digest; blockers include range-key conflicts                                                                                                                                                 |
| Obstructed at validation (`DanglingReference`, `ContentIdentityConflict`, `DuplicateEffectTarget`, `FootprintLawViolation`, `IdentityLawViolation`, `SchemaViolation`, `UnreachableWarp`, `NodeMissing`, `PreconditionMismatch`, validation-read `BudgetExceeded`) | `Proposed`, `NotDerived` | re-evaluate; compare pre-decision evidence                                | effects bound; read-set digest; obstruction kind; no write-set or patch digest present                                                                                                                               |
| Obstructed by `FootprintMismatch` (after derivation)                                                                                                                                                                                                               | `Proposed`, `Derived`    | re-evaluate; compare pre-decision evidence                                | effects bound; read-set digest; re-derived patch reproduces the mismatch                                                                                                                                             |
| `BudgetExceeded`, scheduler-assigned (Action-batch limit)                                                                                                                                                                                                          | `Proposed`, `Derived`    | accept reconstructed preparation; verify through the batch reconstruction | effects bound; read-set digest                                                                                                                                                                                       |
| `BudgetExceeded` during evaluation, an evaluation-time `FootprintLawViolation` (an out-of-law read, an undeclared range type, or `max_reads` exceeded), an evaluation-time `UnreachableWarp` (a read through an unreachable warp), or an authored guard            | `NoProposal`             | re-evaluate; compare pre-decision evidence                                | re-evaluation, at the origin for a `Scoped` Action, again yields no proposal and the same obstruction; read-set digest                                                                                               |
| `BasisChanged`, whole-frontier (before evaluation, including unknown history)                                                                                                                                                                                      | `NoProposal`             | admission evidence; recomputed basis posture; no re-evaluation            | none; posture must be `NoProposal` with an empty read set and zero consumed budget                                                                                                                                   |
| `BasisChanged`, dependency-scoped (after evaluation, before validation)                                                                                                                                                                                            | `Proposed`, `NotDerived` | none today: current programs decide this before evaluation                | re-evaluate at the origin; effects bound; read-set digest; recompute the written-slot set from replay operations, the complete dependency set (witnessed reads and effect preconditions), and the changed dependency |
| Any outcome of a `NotBridge` entry                                                                                                                                                                                                                                 | `NotBridge`              | unchanged                                                                 | none; its bridge row is all zero                                                                                                                                                                                     |

## Encoding and memory

The layouts in this section are provisional (see
[What merging accepts](#what-merging-accepts)). Deterministic charging,
bounded capacity, and the rule that host allocation failure never becomes an
Action outcome are accepted. Any bytes that enter an identity, a digest, or
retained evidence must be fixed before the profile that writes them ships.

Every bridge record is a zero-copy image in the style of Echo's WSC snapshot
format (`crates/warp-core/src/wsc/`). It is read in place through a view that
a validator has checked, and it is never hydrated into owned structures. The
rules:

- **Rows.** Every fixed-size row is `#[repr(C)]` and `bytemuck` `Pod` and
  `Zeroable`, with explicit padding fields. Integers are little-endian, ids
  and digests are 32 bytes, and every row size is a multiple of 8 bytes.
- **Images.** An image is an 8-byte magic, a fixed header, and sections of
  rows, each section starting 8-byte aligned. Variable-length bytes live in
  a trailing blob section and are addressed by a 16-byte `Range`
  (`start_le`, `len_le`), WSC's range row.
- **One canonical image per value.** Rows appear in the sort order given
  below. Padding, and every field a row's tags make unused, are zero. Blob
  bytes are packed in row order, each run starting 8-byte aligned, with zero
  bytes between runs and none after the last. Two images of one value are
  therefore byte-identical, and every digest below is BLAKE3 over a domain
  tag and exact image bytes.
- **Validation before trust.** A reader checks the magic, the sizes,
  alignment, tags, zero padding and zero unused fields, sort order, range
  bounds, and blob packing before using a view. Any failure refuses the
  history. Validation runs in place and allocates nothing.

**Rows.**

| Row              | Bytes | Fields, in order                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ---------------- | ----- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SlotRow`        | 104   | `class` u8 (node record `0`, attachment `1`, edge `2`, range key `3`); `owner` u8 (attachment: node `0`, edge `1`); `plane` u8 (attachment: alpha `0`, beta `1`); 5 padding bytes; `warp_id`; `local_id` (the node, edge, attachment owner, or range source); `edge_type` (range key only)                                                                                                                                                                                                                                                                                                                                                           |
| `ReadRow`        | 200   | `slot` (`SlotRow`); `outcome` u8 (present `0`, absent `1`, range `2`, portal `3`); `bucket` u8 (`1` when a range or graph read consulted this present node's outgoing bucket, else `0`); 6 padding bytes; `read_type`, 32 bytes: the type that authorizes the read, the record's node type or atom `type_id` when present and the type the read named when absent, the owner's node type for a portal, and zero for a range; `subject`, 32 bytes: the value digest when present or a portal, zero otherwise; `pairs` (`Range` into the pair section; range only); `bucket_len` u64 (edges of every type in that bucket; zero unless `bucket` is `1`) |
| `EdgePairRow`    | 64    | `edge_local_id`; `target_local_id`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `EffectRow`      | 280   | `kind` u8 (`EnsureNode` `0`, `CreateNode` `1`, `ReplaceAtom` `2`, `EnsureEdge` `3`, `ReplaceEdge` `4`); 7 padding bytes; `key_warp_id`; `key_local_id`; `type_id` (node type, or `EnsureEdge`'s edge type); `atom_type_id`; `atom` (`Range` into the blob); `expected_digest` (`ReplaceAtom`); `from_local_id` (`EnsureEdge`); `to_local_id` (`EnsureEdge`, and `ReplaceEdge`'s new target); `expected_to_local_id` (`ReplaceEdge`)                                                                                                                                                                                                                  |
| `DependencyRow`  | 152   | `slot` (`SlotRow`); `kind` u8; `mode` u8; 6 padding bytes, which together with `slot` form the 112-byte descriptor; `compared` u8 (present `0`, absent `1`, not compared `2`); 7 padding bytes; `compared_digest` (present only)                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `OutcomeRow`     | 40    | `outcome` u8 (none `0`, bridge kind `1`, authored `2`); `code` u8 (the bridge kind code); 6 padding bytes; `authored_id` (authored only; see below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `BridgeEntryRow` | 496   | `posture`, `patch`, `validity`, and `evidence` tags, u8 each; `outcome` and `code` as in `OutcomeRow`; 2 padding bytes; `proposal_id`; `target_set`; `write_set`; `patch_digest`; `read_set`; `origin_basis`; `dependency_set`; `compared_values`; `changed_dependency` (a 112-byte descriptor); `authored_id`; `validation_position` u64; `steps`, `read_bytes`, `write_bytes`, and `allocated_bytes`, u64 each; `result_identity`; `result` (`Range` into the result blob)                                                                                                                                                                         |

Tags not defined above use the values given in [Evidence](#evidence):
posture `NotBridge` `0`, `NoProposal` `1`, `Proposed` `2`; patch `NotDerived`
`0`, `Derived` `1`; validity `WholeFrontier` `0`, `Scoped` `1`; evidence
`OriginOnly` `0`, `HistoryChanged` `1`, `Compared` `2`. Bridge kind codes are
`BasisChanged` `0`, `BudgetExceeded` `1`, `DuplicateEffectTarget` `2`,
`IdentityLawViolation` `3`, `UnreachableWarp` `4`, `SchemaViolation` `5`,
`FootprintLawViolation` `6`, `NodeMissing` `7`, `PreconditionMismatch` `8`,
`ContentIdentityConflict` `9`, `DanglingReference` `10`, and
`FootprintMismatch` `11`. A `NotBridge` row is all zero after its posture.

`validation_position` is the Action's zero-based index among the Tick's
selected candidates in canonical order, counting every candidate whatever its
outcome; it is `0` when the validity tag is `WholeFrontier`. Each tag sets
exactly these `BridgeEntryRow` fields; every other field is zero:

| Tag value                 | Fields it sets                                                                |
| ------------------------- | ----------------------------------------------------------------------------- |
| posture `NotBridge`       | none                                                                          |
| posture `NoProposal`      | `read_set`, the budget fields, `validity`, `outcome`, `code` or `authored_id` |
| posture `Proposed`        | as `NoProposal`, plus `proposal_id`, `target_set`, `patch`                    |
| patch `Derived`           | `write_set`, `patch_digest`                                                   |
| validity `Scoped`         | `origin_basis`, `validation_position`, `evidence`                             |
| evidence `HistoryChanged` | `dependency_set`, `changed_dependency`                                        |
| evidence `Compared`       | `dependency_set`, `compared_values`                                           |
| outcome committed         | `result_identity`, `result`                                                   |

`authored_id` identifies an authored obstruction. The program reports one as
a code, a UTF-8 string of at most 1,024 bytes such as `InputRejected` or
`BasisNotCanonical`, and detail bytes in `edict.canonical-cbor/v1`, bounded
by the program's `max_allocated_bytes`. `authored_id` is BLAKE3 over
`echo.bridge.authored-obstruction.v1\0`, the program identity, the code's
length as a little-endian `u64` and its bytes, and the detail's length and
bytes. Recovery re-evaluates the Action at its origin and requires the same
identity.

`result_identity` is BLAKE3 over `echo.bridge.result.v1\0`, the program
identity, the length of the program's `output_type` as a
little-endian `u64` and its UTF-8 bytes, and the length of the result bytes as
a little-endian `u64` and the bytes: the propositions ADR 0025 binds for an
applied Action. An obstruction or conflict carries no result, and both fields
are zero. Recovery re-evaluates the Action and requires its result bytes to
equal the retained ones before it publishes the outcome.

A `Range` addresses its section in that section's units, from the section's
start: the blob in bytes, and the `EdgePairRow` section in rows.

**Sort orders.** `SlotRow`s sort by `class`, `warp_id`, `local_id`,
`edge_type`, `owner`, then `plane`, so a set's rows are in slot order.
`ReadRow`s sort by their slot, then by `read_type`. A slot the program reads
more than once under different named types while it is absent has one row per
named type, each authorized on its own, so a permitted type cannot mask a
forbidden probe; repeated reads with the same type are one row. A present slot
has one row, under its actual type. `max_reads` counts rows. `DependencyRow`s
sort by their slot, and `DependencyRow`s with
one slot by `kind`, then `mode`. A range's `EdgePairRow`s are contiguous,
sorted by `edge_local_id`, and the ranges follow `ReadRow` order. `EffectRow`s
follow the canonical effect order in [EffectProposal](#effectproposal).

**Images and digests.**

- **Proposal** (magic `EBPRP001`): after the magic, a 192-byte header holding
  the installed-operation identity, the canonical invocation digest, the
  `EchoOperationEvaluationBasisV1` identity, the read-set digest, the
  evaluation cost alone (`steps`, `read_bytes`, `write_bytes`,
  `allocated_bytes` as evaluation consumed them, never validation charges, so
  the proposal identity does not depend on how far validation ran), the
  result as a
  `Range` into the blob, the effect count, and the blob length; then the
  `EffectRow`s; then the blob, holding the atoms in effect order and then the
  result. The proposal identity is BLAKE3 over
  `echo.bridge.effect-proposal.v1\0` and the image.
- **Sets.** The read-set digest is BLAKE3 over `echo.bridge.read-set.v2\0`,
  the `ReadRow` count as a little-endian `u64`, the `ReadRow`s, the
  `EdgePairRow` count, and the `EdgePairRow`s. The target-set and write-set
  digests hash their domain tags (`echo.bridge.target-set.v1\0`,
  `echo.bridge.write-set.v1\0`), the count, and the `SlotRow`s. The
  dependency-set digest hashes `echo.bridge.dependency-set.v1\0`, the count,
  and each `DependencyRow`'s 112-byte descriptor. The compared-values digest
  hashes `echo.bridge.compared-values.v1\0`, the count, and the whole
  `DependencyRow`s.
- **`EPRV0004`**: the eight ASCII bytes `EPRV0004` as the record magic, then
  the `EPRV0003` payload that follows that record's own magic, byte for byte,
  then zero padding to an 8-byte boundary, then a bridge table of one
  `BridgeEntryRow` per receipt entry, in entry order, then the result blob:
  its length as a little-endian `u64`, then the blob. The blob follows the
  image rule above: each committed bridge Action's exact result bytes, in
  entry order, each run starting 8-byte aligned from the blob's start, with
  zero bytes between runs and none after the last. The length counts the
  padding between runs. The record ends with the blob. Each row's `result`
  range addresses the blob, which carries the
  result bytes ADR 0025 requires in the Receipt. Only the magic differs from
  `EPRV0003` before the table, so the unchanged `EPRV0003` decoder never sees
  an `EPRV0004` record. The table is indexable in place.
- **Receipt digest version 5**: the version-4 preimage with its leading
  little-endian `u16` version tag set to `5`, in the same position as
  versions 2 through 4, followed by the bridge table and result blob bytes
  exactly as `EPRV0004` retains them.
- **`EOACT004`**: a bridge Action's retained outcome. It is a sequential
  record like `EOACT003`, not one of the zero-copy images above, because it
  is read once at recovery:
    - the eight ASCII bytes `EOACT004`, the submission id and ingress id (32
      bytes each), and a one-byte variant tag (committed `1`, obstructed `2`,
      conflict `3`);
    - the 40-byte `OutcomeRow` and the Action's 496-byte `BridgeEntryRow`;
    - the 152-byte decision coordinate, exactly as `EOACT003` retains it
      (`retain_action_decision_coordinate_v1`): writer-head worldline id and
      head id, `worldline_tick_after` and `commit_global_tick` as
      little-endian `u64`s, commit id, Tick receipt digest, and member index
      as a little-endian `u64`. Every variant carries it, because a bridge
      Action is decided by a sealed Tick whether it commits, obstructs, or
      conflicts;
    - for a committed Action, its exact result bytes, as a little-endian
      `u64` length and the bytes;
    - for a conflict, the blocker count as a little-endian `u64` and each
      blocker's candidate index as a little-endian `u32`, as `EOACT003` does.

    A bridge Action has no `EchoOperationReceiptV1` and no prepared candidate:
    its evidence is the `BridgeEntryRow`, which the receipt digest already
    binds. Committed and conflict variants carry the all-zero `OutcomeRow`.
    The `OutcomeRow` is not separately bound by the receipt: it must equal the
    projection of the receipt-bound `BridgeEntryRow` (its `outcome`, `code`, and
    `authored_id`, with zero padding). Recovery derives that projection and
    refuses a record whose `OutcomeRow` differs before it publishes the outcome.
    Recovery also requires the `BridgeEntryRow` to equal the receipt's byte for
    byte, and the decision coordinate to name the sealed Tick that holds that
    receipt entry at that member index. Fixed-profile Actions keep `EOACT003`.

**Memory.** The bridge allocates nothing on its hot path:

- **One reused arena per scheduler.** The scheduler owns a bridge arena that
  is reset, never freed, at each Tick boundary, as it already reuses its
  radix `scratch` buffer. Every working structure is a typed region in it:
  the recording view's `ReadRow`s and `EdgePairRow`s, the emitted
  `EffectRow`s and blob, the `DependencyRow`s and `SlotRow`s, the proposal
  images, and the bridge table.
- **Built in final form.** Records are written in place as their final
  images. Hashing, the WAL append, and receipt construction read those bytes
  directly; nothing is copied into intermediate structures.
- **Capacity fixed before evaluation.** Each region's size is a pure function of
  the selected candidates' footprint-law maxima, each clamped to what its
  delegated budget can pay for (a read costs at least 64 `read_bytes`, a range
  edge 64, a write 64 `write_bytes`), delegated budgets, the
  program's `max_allocated_bytes`, and its `max_result_bytes`, which bounds the
  result bytes the blob must also hold independently of allocation (a result
  can carry bytes the program never allocated, such as its input). Each is
  sized per candidate from its own declared maxima, never from
  the 128-operation batch limit, so a candidate whose patch exceeds that limit
  is still derived in place and then rejected with `BudgetExceeded`. The
  64-candidate limit bounds how many such candidates a Tick selects. The arena
  grows, if at all, after selection and before evaluation. Evaluation,
  validation, derivation, and composition never allocate.
- **No host-dependent decisions.** Arena capacity never changes which
  Actions a Tick contains or how they are decided. If the host cannot grow
  the arena, the Tick fails as a host fault and nothing is decided, as on a
  crash before the WAL record, rather than obstructing an Action.
- **Recovery reads views.** Recovery validates retained images in place and
  reads them through views; it rebuilds proposals in the same arena to
  compare them, and allocates nothing per Action.

`allocated_bytes` remains `edict_pure`'s metered evaluator allocation, which
is evidence about the program, not about host memory.

## Execution traces

These traces follow Jim's flat-text reference `ReplaceRange` (the first
acceptance target in flyingrobots/jim-editor#302). The application vocabulary below
belongs to Jim's package; Echo sees only nodes, edges, and atoms.

Basis coordinate `c` (Tick `t`):

```text
Buffer B   atom {bufferKey "a.txt", version 7}
  -canonicalHead-> H1   atom {byteLength 11, lineCount 1, sequence 4}
H1 -root->   T1   atom {bytes "hello world", lineBreaks 0}
H1 -anchor-> I    atom {fileCoordinate "a.txt", hostDigest d0}
```

Invocation: `{bufferId B, basisHeadId H1, startByte 6, endByte 11,
replacement "there"}` at basis `c`.

### Committed

1. **Admission.** The invocation is admitted at `c` under the package's
   authority and delegated budget, retained before acknowledgement.
2. **Selection.** The scheduler selects the Action while constructing Tick
   `t+1` and opens a recording view over `c`.
3. **Evaluation reads**, recorded by the view: `B` atom; `B` `canonicalHead`
   edge (to `H1`); `H1` atom; `H1` `root` edge (to `T1`); `H1` `anchor` edge
   (to `I`); `T1` atom. Six slots.
4. **Pure computation.** The guard `canonicalHead == H1` holds; range and
   boundaries check; the new bytes are `"hello there"`; the program derives ids
   `T2` and `H2` under its identity law.
5. **Proposal**, in canonical order: node records, then atoms, then edges.
   Within a class the order follows id bytes, which these symbolic names do
   not show.
    - `EnsureNode T2 {bytes "hello there", lineBreaks 0}`
    - `EnsureNode H2 {byteLength 11, lineCount 1, sequence 5}`
    - `ReplaceAtom B expected digest(version 7), now {version 8}`
    - `EnsureEdge H2 -root-> T2`
    - `EnsureEdge H2 -anchor-> I`
    - `ReplaceEdge B -canonicalHead-> expected H1, now H2`
6. **Validation**, in [Validation order](#validation-order):
    1. every key is in the root warp, so no portal is crossed;
    2. resolution reads and charges the node records and alpha slots of the
       `EnsureNode T2` and `EnsureNode H2` targets and the edge records of
       the `EnsureEdge H2.root` and `H2.anchor` targets (all absent, so all
       four create); `B`'s node record, for `ReplaceAtom B` and as the
       source of `ReplaceEdge`, charged once; the `B.canonicalHead` edge
       record; and the endpoint `I`'s node record. `H2`, the source of both
       Ensures, is created here and is not read;
    3. the Action is whole-frontier, so no history check runs;
    4. no two effects share a slot;
    5. the schema admits every type: `T2` and `H2` are content types, `B` is
       mutable, and each edge's source and target types are admitted;
    6. Echo recomputes `T2` and `H2` as content addresses over their atoms
       and the edges this proposal gives them, recomputes the content ids of
       `H2.root` and `H2.anchor`, and recomputes the slot id of the resolved
       `B.canonicalHead` from its source and type, which the retarget keeps;
    7. the read set, precondition slots, and write set lie inside the
       footprint law;
    8. the expected `H1` and version-7 digest hold at `c`, and every endpoint
       exists or is created here.

    Its package's footprint law admits range reads, so its validity rule is
    `WholeFrontier` whatever this evaluation read.

7. **Composition.** The write set is the eight target slots `T2`, `T2.atom`,
   `H2`, `H2.atom`, `H2.root`, `H2.anchor`, `B.canonicalHead`, and `B.atom`,
   plus the range keys `(H2, root)`, `(H2, anchor)`, and `(B, canonicalHead)`
   of the edges it creates or retargets. Its reads add the precondition slots:
   endpoints `I` and `B` exist, and `B.atom` and `B.canonicalHead` hold their
   expected values. No co-scheduled Action reads or writes these.
8. **Patch**, derived by Echo: `UpsertNode T2`, `SetAttachment T2`,
   `UpsertNode H2`, `SetAttachment H2`, `UpsertEdge H2.root`,
   `UpsertEdge H2.anchor`, `UpsertEdge B.canonicalHead` (same edge id, new
   target), `SetAttachment B`. Eight operations, whose actual footprint is
   exactly the write set above: each `SetAttachment` writes an atom slot and
   each `UpsertEdge` writes its edge and range key.
9. **Decision and durability.** The receipt binds the proposal posture
   `Proposed` with the proposal identity, the target-set digest, the patch tag
   `Derived` with the write-set and patch digests, the read-set digest, the
   validity rule `WholeFrontier`, and the consumed budget.
   The decided Tick is written to the WAL, then published.
10. **Visibility.** Coordinate `t` shows `B → H1 → T1`. Coordinate `t+1` shows
    `B → H2 → T2`, with `H2 → I`. No coordinate shows `H2` without `T2`. `H1`
    and `T1` are no longer reachable from `B`, so they leave the state root,
    but they stay records of the state until a patch deletes them (see
    [Basis](#basis-budget-retries)).

A crash before the WAL record loses the Tick entirely; the Action was never
decided, so after recovery it is the same pending submission, evaluated again
when the scheduler selects it. Over the unchanged basis `c` it reproduces the
same proposal. A crash after the WAL record recovers Tick `t+1` by replaying
its patch, re-derives the Action's evaluation over `c` to verify the recorded
proposal posture and digests, and yields the same state root and receipt.

### Obstructed: stale basis at evaluation

After coordinate `c`, another edit commits at Tick `u > t` and moves `B` to
head `H3`. Coordinate `c` still shows `H1`; the later coordinate `c'` (Tick
`u`) shows `B -canonicalHead-> H3`. A client that is still displaying `H1`
submits the same invocation, `basisHeadId H1`, and it is admitted at `c'`.

1. **Admission** at `c'`, as in the committed trace.
2. **Selection.** The scheduler selects the Action while constructing Tick
   `u+1` and opens a recording view over `c'`.
3. **Evaluation** reads the `B` atom and the `canonicalHead` edge (to `H3`),
   then the authored guard `canonicalHead == basisHeadId` fails.
4. The outcome is the typed obstruction `BasisNotCanonical` with proposal
   posture `NoProposal`. There is no proposal identity and no patch. The
   receipt records the obstruction and the two-slot read set, so the refusal
   is evidence of what the program saw.
5. The state root at `u+1` is unchanged by this Action. The client must issue
   a new invocation naming `H3`.

### Obstructed: conflict at composition

Two Actions, both evaluated against `H1`, are selected for the same Tick. Both
propose `ReplaceEdge B -canonicalHead-> expected H1`.

1. Each evaluates and validates on its own.
2. Their write sets overlap on `B.canonicalHead`. In deterministic order the
   first joins the Tick; the second gets `RejectedFootprintConflict`. Its
   posture is `Proposed` with a `Derived` patch, whose write-set and patch
   digests are recorded, but no patch of it is committed.
3. The second Action's `RejectedFootprintConflict` is its final outcome. If
   the application submits the edit again, that is a new submission with its
   own identity; evaluated at `t+1`, its basis shows `H2`, its guard fails, and
   it obstructs with `BasisNotCanonical`. Echo never merges the two edits and
   never rewrites the first rejection; reconciling them is the application's
   decision.

## Executing bridge Actions on generic Echo

- **Status:** Approved on 2026-12-02 by ruling C017
  ([flyingrobots/echo#1122](https://github.com/flyingrobots/echo/issues/1122)),
  with the dispositions of ruling C002 governing where this text differs, for
  [flyingrobots/echo#1026](https://github.com/flyingrobots/echo/issues/1026).
  When this revision was written none of it was implemented.
  [flyingrobots/echo#1030](https://github.com/flyingrobots/echo/pull/1030)
  then delivered Decision 0 (commit `90a55286`), and
  flyingrobots/echo#1258 and flyingrobots/echo#1227 made an effect commit in a
  Tick and recover from the WAL. What the runtime does is in
  [Current implementation](#current-implementation), and this section does not
  track which of Decisions 1 to 7 were built as written. It refines how the
  accepted architecture above maps onto today's code, and it governs as approved. Revised in phase 4 against the owner's brief and
  the two reviews on
  [flyingrobots/echo#1027](https://github.com/flyingrobots/echo/pull/1027).
  This revision was written against Echo commit `53c78e8a` (the base of
  #1027). Every `file:line` reference names that commit; the symbol names
  next to them stay valid after `main` moves, and an implementer follows the
  symbol, not the line.
- **Read with the version policy:** this proposal keeps two receipt, outcome
  and digest recipes side by side (`EPRV0003` and `EPRV0004`, `EOACT003` and
  `EOACT004`) and decodes each record by its own magic. Echo keeps one current
  version of each format (`AGENTS.md`, "One Current Version"). Where this
  section conflicts with that rule, the rule prevails, as
  [the one-admission-path design](one-admission-path.md#how-this-design-reads-under-echos-version-policy)
  states. [flyingrobots/echo#1037](https://github.com/flyingrobots/echo/issues/1037)
  reconciles the two documents; until it does, no implementation may add a
  version-dispatch branch on the strength of this section. That covers the
  `:v1`, receipt-v4 and other side-by-side vectors in
  [`authored-operation-effects-vectors/`](authored-operation-effects-vectors/README.md),
  which are proposal evidence, not a requirement.
- **Accepted text is unchanged.** This section does not edit the accepted
  sections above or [Required tests](#required-tests).
  [If approved, changes to accepted text](#if-approved-changes-to-accepted-text)
  lists what approval would change there.

This section designs the first slice of bridge Action execution: a derived
effect patch commits in a scheduler Tick, its receipt is published, the Tick is
recorded in the runtime WAL, and a fresh host recovers it. All of this works
under the `trusted_runtime` feature alone. It implements the first bridge
profile of [What merging accepts](#what-merging-accepts): exact-basis
(`WholeFrontier`) validity only. Dependency-scoped validity stays deferred.

### What existed and what was missing

This was the state at Echo commit `53c78e8a`, and it is kept as the starting
point of this design. It is no longer what the runtime does: an admitted
authored effect now commits in a Tick and is recovered, as
[Current implementation](#current-implementation) says. The rules it follows are
in [the one-admission-path design](one-admission-path.md#effects-in-the-tick-second-step-flyingrobotsecho1258).

At that commit each step the runtime takes for a fixed-profile Action existed,
and an authored-effect invocation was refused at each of them:

| Step                    | Fixed-profile Actions then                                                                                                                                                                                                                                                      | Authored-effect invocations then                                                                                                                                                                     |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Action admission        | `admit_pending_echo_operation_actions_v1` calls `admit_action_invocation_v1` (`trusted_runtime_host.rs:2003`, `:2090`)                                                                                                                                                          | refused as `ExecutionUnavailable` because the invocation has no anchor (`echo_operation.rs:3954-3958`)                                                                                               |
| Candidate               | `super_tick_inner` builds one `SchedulerEchoOperationCandidateV1` per admitted Action (`coordinator.rs:5818-5880`)                                                                                                                                                              | the candidate requires an anchor scope and errors without one (`coordinator.rs:5871-5876`; field at `echo_operation.rs:6741`)                                                                        |
| Preparation             | `prepare_operation_v1` evaluates the fixed program (`echo_operation.rs:5438`)                                                                                                                                                                                                   | falls through to `OperationUnavailable` (`echo_operation.rs:5524`)                                                                                                                                   |
| Composition and receipt | `commit_scheduler_action_batch_to_state_v1` (`echo_operation.rs:6797`)                                                                                                                                                                                                          | not reached                                                                                                                                                                                          |
| WAL                     | one `SchedulerTick` transaction per Tick (`build_replayable_tick_batch_transaction`, `causal_wal.rs:9263`)                                                                                                                                                                      | not reached                                                                                                                                                                                          |
| Recovery                | `validate_recovered_echo_operation_parent_states` (`trusted_runtime_host.rs:4940`)                                                                                                                                                                                              | inspection refuses an anchorless invocation (`echo_operation.rs:4529-4534`); patch-scope recognition returns `None` (`trusted_runtime_host.rs:4621`); basis-scope matching returns `false` (`:4809`) |
| Export                  | At `53c78e8a`, `TrustedRuntimeHost`, `TrustedRuntimeWal` and `TrustedRuntimeWalRecovery` existed only under `native_rule_bootstrap` and `trusted_runtime` together (`lib.rs:207-208`, `:532-539`); since #1030 (`90a55286`) they build and export under `trusted_runtime` alone | —                                                                                                                                                                                                    |

The derivation the Action needs existed: `edict_effects::derive::derive`
(`edict_effects/derive.rs:111`) runs the reachability, resolution,
duplicate-target, schema, identity, law and precondition checks. It derives the
patch, the actual footprint and the consumed budget. Since #1020,
`EffectPackageHost` and `TrustedRuntimeHost` share it through
`EffectPackageRoute` (`effect_package_host.rs`). At that commit nothing composed
or published its result.

### If approved, changes to accepted text

None of these changes is made by this proposal. If the owner approves it,
and subject to the version policy above, the approving change would edit the
accepted text as follows:

- **Footprint law and identity laws.** State that the "afterwards" guarantee
  of the identity law holds against every bridge writer because of the
  addressing agreement of Decision 6, and that it does not extend to
  fixed-profile or native-rule writers, which read no `graph_schema`.
- **Tick scope.** Replace the scope recipe with Decision 1's: the root warp
  id of the writer head's worldline and the invocation digest, for every
  outcome, reconstructed by recovery without reading parent state.
- **Batch digests and receipt version.** Adopt Decision 3's recipes and its
  bridge-Tick predicate only in the one-current-version form that #1037
  settles; never as a second recipe beside the first.
- **Program allocation.** Bound `max_allocated_bytes` by
  `EFFECT_ALLOCATION_CEILING_V1` (Decision 6), never by
  `EFFECT_READ_STORAGE_CEILING_V1`.
- **Evidence and recovery.** Make the failure matrix of Decision 5 the owner
  of which exit yields which posture, code and evidence; add
  `DuplicateOutgoingEdge`, `EvaluationRefused`, `OperationUnavailable`,
  `EvaluationAuthorityMismatch`, the evaluation-time `SchemaViolation` and the
  pre-branch exits to the recovery matrix; add outcome codes
  `DuplicateOutgoingEdge` `12`, `EvaluationRefused` `13`,
  `OperationUnavailable` `14`, `EvaluationAuthorityMismatch` `15` and
  `OriginMismatch` `16`; and state that a bridge Action's in-memory candidate
  is `PreparedBridgeActionV1`, never retained.
- **Memory.** Mark the physical layout of Encoding and memory as a
  provisional target that phase 2 does not implement.
- **Execution traces.** Replace the slot counts with derived minimums: at
  least eight read rows for the committed trace and three for the stale one,
  because every range read also records its source node's record with the
  bucket length. Enumerate them against the evaluator before freezing any
  fixture.
- **Required tests.** Point the Encoding vectors row at the single-format
  values of the independent vectors, and state the Bridge scope row with
  Decision 1's recipe.

### Decision 0: one host owns Ticks, WAL and recovery

**Decision.** `TrustedRuntimeHost`, `TrustedRuntimeWal`,
`TrustedRuntimeWalConfig`, `TrustedRuntimeWalRecovery` and their error and
report types move to the `trusted_runtime` gate. **Done:** #1030 (commit
`90a55286`) delivered this decision; the paragraphs below record it as it was
decided. Every item that registers or
runs native Rust rules keeps the joint gate, on the item itself. That covers
installed contract packages with native mutation handlers, and the
provider-contract and contract-inverse seams that depend on them. At
`53c78e8a` the joint gate appeared at 160 sites in 14 `warp-core` source
files, counted by these commands (every joint gate names
`native_rule_bootstrap` first, followed by a comma; the six multiline gates
put `trusted_runtime` on the next line):

```sh
git grep -h 'feature = "native_rule_bootstrap",' 53c78e8a -- crates/warp-core/src | wc -l   # 160 sites
git grep -l 'feature = "native_rule_bootstrap",' 53c78e8a -- crates/warp-core/src | wc -l   # 14 files
git show --stat --format= 90a55286 -- crates/warp-core/src | grep -c '\.rs'                 # 12 files
```

This proposal's survey listed only five of those files
(`trusted_runtime_host.rs`, `causal_wal.rs`, `provider_contract.rs`,
`causal_receipt_history.rs` and `contract_inverse.rs`). #1030 classified every
site and edited 12 `warp-core` source files, the third command's count. The
owner approved this decision as written.

**Delivery.** Decision 0 was delivered in its own reviewable PR, #1030,
separate from the phase-2 bridge implementation. That PR classified each site
as native authoring, which kept its internal gate, or host, WAL, recovery and
receipt machinery, which moved to `trusted_runtime`. Its verification,
`scripts/check-trusted-runtime-gate.sh`, builds neither feature,
`trusted_runtime` alone, and both, and checks that no native-rule
registration is reachable under `trusted_runtime` alone. It carried no bridge
behaviour and no new receipt or digest semantics. The phase-2 bridge work
starts from `main`, which has these exports.

**Alternatives rejected.**

- _Extend `EffectPackageHost` with its own scheduler and WAL._ This would give
  Echo two owners of Tick construction, undo and WAL ordering, so atomicity and
  recovery would have to be proved twice and could drift apart. #1020 made
  `EffectPackageHost` the evaluation-only route, and it stays that.
- _A third host type for durable effects._ This has the same duplication. A
  head would then have no single owner of its WAL frontier digests
  (`trusted_runtime_host.rs:3705-3740`).
- _Leave the host behind the joint gate and have consumers enable
  `native_rule_bootstrap`._ This is what #1017 rejected. The feature is
  internal-only (`warp-core/Cargo.toml`, `[features]`).

### Decision 1: admission into a scheduler Tick

**Decision.** A bridge Action takes the existing Action path end to end. There
is no new seam.

1. **Admission.** `admit_action_invocation_v1` accepts an `EdictEffect`
   invocation instead of refusing it (`echo_operation.rs:3954`). Every check it
   already applies stays: package, coordinate, authority profile, grant,
   delegated budget against policy, and the application-basis schema
   (`echo_operation.rs:3960-3969`). It adds the effect-program checks of
   Decision 6 (budget and allocation ceilings). A refusal here is an ingress
   refusal, as today: no Action exists and nothing enters a Tick (row A of
   the [failure matrix](#decision-5-atomicity-and-the-failure-matrix)).
2. **Receipt scope.** A bridge Action's receipt scope is synthetic. It is the
   `NodeKey`

    ```text
    scope = NodeKey { warp_id: root_warp_id, local_id: invocation_id }
    ```

    where `root_warp_id` is the root warp id of the writer head's worldline
    (the warp that `WorldlineState` is rooted in, a property of the worldline,
    not of any node in it), and `invocation_id` is the 32-byte canonical
    invocation digest of the admitted invocation, the same value the
    [proposal image](#encoding-and-memory) carries in its header. Its
    `scope_hash` is the existing `scope_hash(rule_id, scope)`
    (`engine_impl.rs`, `scope_hash`): BLAKE3 over `rule_id`, then
    `scope.warp_id`, then `scope.local_id`, 96 bytes with no domain tag.
    `rule_id` stays the installed operation id (`coordinator.rs:5877`).
    This is the only scope recipe for a bridge Action. It holds for every
    outcome, including a `NoProposal` outcome decided before evaluation,
    because both inputs are fixed at admission. Echo constructs it without
    resolving, reading, or requiring any graph node: `local_id` is not a node
    id, no node with that id need exist, and the scope is never looked up.
    Recovery reconstructs it from the retained invocation and the worldline's
    root warp id, never from parent state, and refuses an entry whose
    retained `scope` or `scope_hash` differs.

3. **Preparation.** `prepare_operation_v1` gains an `EdictEffect` branch at the
   point that now returns `OperationUnavailable` (`echo_operation.rs:5524`).
   The existing checks before it still run first: the operation is available,
   the evaluation authority matches, and the basis is current
   (`echo_operation.rs:5464-5490`). The branch:
    - requires the exact commit parent. The scoped corroboration argument
      (`coordinator.rs:5851-5866`) is forced to `false` for `EdictEffect`, so a
      stale bridge Action obstructs with whole-frontier `BasisChanged` before
      evaluation, with posture `NoProposal` and no reads;
    - opens a recording frame at the commit parent, using the same construction
      as `EffectPackageRoute::evaluation_frame`. Its evaluation limits come from
      the package and profile, never from the host (see Decision 6);
    - evaluates and completes the frame, then calls `derive` with the delegated
      budget and `engine.echo_operation_policy_id()`, as the owner route does;
    - produces a `PreparedBridgeActionV1`, the bridge candidate defined in
      [Decision 2](#decision-2-the-receipt-record-and-its-identity). It does
      not produce a `PreparedEchoOperationV1`, an
      `EchoOperationObstructionKindV1`, or an `EchoOperationReceiptV1`. Every
      exit of the branch, successful or not, is translated by the one
      [failure matrix](#decision-5-atomicity-and-the-failure-matrix), which
      fixes its posture, bridge code, and retained evidence. The existing
      pre-branch checks keep their position; for a bridge Action their
      results are also translated by that matrix into bridge codes, so a
      bridge Action has exactly one encoding of every outcome.
4. **Ordering and conflicts.** These are unchanged.
   `commit_scheduler_action_batch_to_state_v1` sorts candidates by ingress id
   (`echo_operation.rs:6812`). It reserves footprints in that order, including
   outgoing-edge range keys (#917), and records later overlapping candidates
   as `RejectedFootprintConflict` with blockers (`echo_operation.rs:6856-6960`).
   Bridge and fixed-profile Actions share one batch and one rule; the batch
   takes a candidate enum `SchedulerActionCandidateV1 { Fixed(PreparedEchoOperationV1),
Bridge(PreparedBridgeActionV1) }`. A bridge Action reserves its complete
   actual footprint (Decision 6, range projection), so it conflicts with any
   other Action whose footprint overlaps a slot it read or wrote, including an
   observed-empty range.
5. **Selection and the candidate limit.** Selection is unchanged: the
   scheduler selects at most `ACTION_BATCH_CANDIDATE_LIMIT_V1` (64) pending
   Actions per head per Tick, by the existing rule, before any of them is
   prepared. A stale bridge Action that will obstruct with whole-frontier
   `BasisChanged` before evaluation still occupies one of the 64 candidate
   places: selection never depends on how an Action will be decided, so it
   cannot depend on a basis comparison either. A Tick in which every selected
   Action is decided without applying still seals, because each decision
   needs the decision coordinate of a sealed Tick (`EOACT004`). Consequence
   for hosts: a backlog of stale bridge Actions drains at most 64 per Tick,
   and each such Tick advances the head, so a pending bridge Action that was
   current before that Tick and was not selected in it becomes stale too. A
   host must not queue more than 64 bridge Actions per head on one basis and
   must resubmit obstructed ones rebased onto the head the `EOACT004`
   decision coordinate names. Planned witness: phase-2 test W-B1.

**Alternatives rejected.**

- _Commit through a direct host call:
  `TrustedRuntimeHost::commit_derived_effects(patch)`._ A caller would then
  choose when a proposal commits and against which parent. That breaks
  invariant 1 and ADR 0025's rule that the scheduler, not the caller, decides
  Actions, and it bypasses composition with other Actions. The transitional
  `ExecutableOperationTick` seam (`trusted_runtime_host.rs:3717`) is not
  extended for the same reason.
- _Receipt scope as the actual worldline root `NodeKey` at the commit
  parent._ (This was the recipe of the phase-1 draft of this decision; owner
  decision 1 of the phase-4 brief supersedes it.) It requires resolving a
  node from parent state, which is a read outside the witnessed read set that
  recovery would have to repeat against recovered state, although the
  invocation already determines the scope. And it carries no per-Action
  information: `action_batch_plan_digest` hashes only `rule_id` and
  `scope_hash` per entry, so with the root as scope the plan digest binds
  only which operations were selected, not which invocations. The synthetic
  scope binds the invocation into the plan and receipt digests and is fixed
  at admission for every outcome. Equal scope hashes are not by themselves a
  defect, since the batch orders and attributes members by ingress and
  submission id; that is not the reason for this rejection.
- _Receipt scope as a zero `NodeKey` sentinel._ It is fixed and carries no
  information, so, as with the actual root, the plan digest would not bind
  which invocations a Tick selected. The synthetic scope also names no node,
  so "naming a node that does not exist" does not distinguish them; what
  distinguishes them is that the synthetic scope is a function of the
  invocation and the sentinel is a function of nothing.
- _Make `TickReceiptEntry::scope` optional._ This changes the entry encoding of
  every Action Tick, fixed-profile ones included, and breaks the rule that a
  fixed-only Tick stays byte for byte (see [Evidence](#evidence)).
- _Scope from the first effect target._ A `NoProposal` outcome has no effects,
  so its scope would be undefined.
- _Keep scoped corroboration for bridge Actions._ The first profile defers
  dependency-scoped validity (see [What merging accepts](#what-merging-accepts)).
  `scoped_action_basis_holds_v1` (`echo_operation.rs:4190`) checks fixed
  anchors, not witnessed reads.
- _Decide stale bridge Actions outside the 64-candidate limit._ The receipt
  of such a Tick would have no bound, and the selection rule, which fixed
  Actions share, would change.

### Decision 2: the receipt record and its identity

**Decision.** A bridge Action has no `EchoOperationReceiptV1`, no
`PreparedEchoOperationV1`, and no `EchoOperationObstructionKindV1`. Its
evidence lives in four distinct representations, restricted in this profile
to `WholeFrontier` rows:

| Representation               | Name                                                                                              | Lifetime                                                       | Authority                                                       |
| ---------------------------- | ------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- | --------------------------------------------------------------- |
| Internal candidate           | `PreparedBridgeActionV1` (in memory, `pub(crate)`)                                                | one Tick construction; discarded after the Tick seals or fails | none; it is the input to composition                            |
| Authoritative Tick-bound row | the Action's `BridgeEntryRow` in the Tick's `EPRV0004` bridge table, at the Action's member index | retained with the Tick                                         | bound by receipt digest version 5, which commit hash v3 binds   |
| Public consumer view         | `BridgeActionOutcomeViewV1` (read-only, returned by the host's outcome queries)                   | borrowed from retained bytes                                   | none; a projection                                              |
| Retained outcome encoding    | `EOACT004` record in the Tick's WAL transaction                                                   | retained with the Tick                                         | checked against the row; not itself bound by the receipt digest |

`PreparedBridgeActionV1` holds: the posture (`NoProposal`, or `Proposed`
with `Derived` or `NotDerived`); the bridge code or authored obstruction id;
the read rows and edge pairs; the consumed budget; and, where they exist, the
proposal image and identity, target set, write set, derived candidate patch
with its digest, complete actual footprint (Decision 6), and result bytes
with `result_identity`.

Mapping. Composition consumes the candidate and writes, per member:

- `BridgeEntryRow`: every field from the candidate, as
  [Encoding and memory](#encoding-and-memory) lays it out, with the final
  outcome (committed, obstructed, conflict) set by composition;
- `EOACT004`: the submission and ingress ids, the variant tag, the
  `OutcomeRow` projected from that `BridgeEntryRow`, a byte copy of the row,
  the decision coordinate of the sealed Tick and member index, the result
  bytes (committed), and the blockers (conflict);
- `BridgeActionOutcomeViewV1`: decoded from `EOACT004` after recovery has
  checked it against the receipt-bound row; it exposes the decision
  coordinate, variant, posture, bridge code or authored id, the digests, the
  consumed budget, the result bytes, and the blockers.

**Identity.** A bridge Action's receipt identity is its sealed Tick and
member coordinate: the Tick receipt digest (version 5) and the Action's
member index in that receipt, which with the writer head and commit id form
the 152-byte decision coordinate `EOACT004` retains. The receipt digest binds
the Action's `BridgeEntryRow`, so the coordinate names exactly one row. There
is no per-Action receipt digest. A fixed Action keeps
`EchoOperationReceiptV1` and its `receipt_digest` unchanged.

**One encoding per outcome.** Every outcome of a bridge Action is encoded
only as a bridge code (or an authored id) in its `BridgeEntryRow` and the
`OutcomeRow` projected from it. In particular a bridge `BasisChanged` is
bridge code `0` and a bridge `BudgetExceeded` is bridge code `1`, whether
evaluation, validation, or the Action-batch operation limit decided it; the
fixed kinds `EchoOperationObstructionKindV1::BasisChanged` and
`::BudgetExceeded` never describe a bridge Action. The fixed-profile kinds
and their codes do not change. The existing receipt-entry disposition code
(`Applied` `1`, `FootprintConflict` `2`, `ExecutableOperationObstruction`
`3`) is the coarse disposition both kinds share; it is not a second encoding
of the outcome.

**Recipe selection.** [Decision 3](#decision-3-wal-record-format-and-versioning)
states the one predicate that selects `EPRV0004`, receipt digest version 5,
and the `:v2` batch digests. The retained-magic selection
(`provenance_codec.rs:113-118`) gains the `EPRV0004` arm; the decoder
dispatch (`provenance_codec.rs:158`) gains its arm.

**Alternatives rejected.**

- _Reuse `EPRV0003`, receipt digest version 4 and `EOACT003`, binding bridge
  evidence only through `EchoOperationReceiptV1`._ This is cheaper, but
  `EOACT` sits outside the receipt digest. The proposal posture, read set and
  budget would then not be bound by the commit hash. The accepted architecture
  requires receipt-bound evidence.
- _Wrap the bridge result in `PreparedEchoOperationV1` and give it an
  `EchoOperationReceiptV1`._ (The phase-1 draft of this decision.) Both carry
  fixed-profile identity fields, such as `preparation_id` and an anchored
  basis, that a bridge Action does not have, so they would have to be
  fabricated, and `EOACT004` has no place for them.
- _Retain the full `EffectProposal` in the receipt._ Proposals are not
  persisted apart from their Tick ([Lifecycle](#lifecycle)). The identity is
  checked by re-derivation, which also keeps the receipt size independent of
  the effect count.

### Decision 3: WAL record format and versioning

**Bridge-Tick predicate.** A Tick is a **bridge Tick** if and only if at
least one of the Actions the scheduler selected for it is a bridge Action,
whatever that Action's outcome: committed, obstructed before or after
evaluation, or rejected at composition. A Tick that selects no bridge Action
is a **legacy-recipe Tick**. This predicate is stated only here; every other
rule in this document that depends on it refers to it.

|                            | Legacy-recipe Tick                                               | Bridge Tick                                                 |
| -------------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------- |
| Retained provenance record | `EPRV0003`                                                       | `EPRV0004`                                                  |
| Receipt digest version     | 4                                                                | 5                                                           |
| Rewrites digest            | `echo:operation-action-batch-rewrites:v1\0` recipe, unchanged    | `echo:operation-action-batch-rewrites:v2\0` recipe below    |
| Composition digest         | `echo:operation-action-batch-composition:v1\0` recipe, unchanged | `echo:operation-action-batch-composition:v2\0` recipe below |
| Per-Action outcome         | `EOACT003`                                                       | `EOACT003` (fixed Actions), `EOACT004` (bridge Actions)     |
| Plan digest, commit hash   | unchanged (`action_batch_plan_digest`, commit hash v3)           | unchanged                                                   |

Fixed-only Ticks and retained legacy Ticks keep every recipe byte for byte.
The existing `:v1` recipes (`echo_operation.rs`,
`action_batch_rewrites_digest` and `action_batch_composition_digest_from_parts`)
hash no member kind.

**`:v2` recipes.** Both hash the applied members of the batch (the candidates
whose patch the Tick composes), in canonical batch order. Each member is
preceded by a one-byte member kind, fixed `0x01` or bridge `0x02`, so a fixed
and a bridge tuple never alias:

- rewrites: BLAKE3 over `echo:operation-action-batch-rewrites:v2\0`, the
  applied-member count as a little-endian `u64`, then per member its kind
  byte and its 32-byte first element (a fixed member's `preparation_id`, a
  bridge member's proposal identity);
- composition: BLAKE3 over `echo:operation-action-batch-composition:v2\0`,
  the committed patch digest, the applied-member count as a little-endian
  `u64`, then per member its kind byte and five 32-byte fields. A fixed member
  gives its `:v1` tuple (`preparation_id`, prepared patch digest, result id,
  evaluation-basis id, actual footprint digest). A bridge member gives its
  proposal identity, candidate patch digest, `result_identity`, its
  invocation's `EchoOperationEvaluationBasisV1` identity, and its write-set
  digest.

A bridge Tick in which no bridge Action applies still uses the `:v2` recipes,
so a fixed member of it carries the kind byte `0x01`. Selection depends only
on the predicate, never on whether a bridge Action applied, so live
construction and recovery choose the same recipe before composition runs.

**WAL.** There is no new WAL transaction kind and no new record kind. A
Tick with bridge Actions is one `SchedulerTick` transaction built by
`build_replayable_tick_batch_transaction` (`causal_wal.rs:9263`), exactly as
for fixed Actions:

- one `TickReceiptRecorded` batch;
- per Action, a `ReceiptCorrelationRecorded` and an
  `ExecutableOperationActionOutcomeRecorded` (record kind 28,
  `causal_wal.rs:617`) whose payload is `EOACT003` or `EOACT004`;
- one `RuntimeStateDeltaRecorded`, whose provenance entry is `EPRV0003` or
  `EPRV0004`.

Versioning lives in the payload magic. Each record decodes by its own magic,
as [Evidence](#evidence) already requires. The transaction's all-or-none
outcome shape check (`causal_wal.rs:9273-9279`) holds unchanged, because every
Action in an Action Tick still has an outcome record.

**Recovery across legacy and new history.** Recovery decodes each retained
record by its own magic and recomputes the predicate from the recorded
receipt entries (an entry is a bridge entry when its `BridgeEntryRow`
posture is not `NotBridge`). It refuses an `EPRV0004` record with no bridge
entry, an `EPRV0003` record for a Tick whose invocations include a bridge
Action, and a bridge Action whose outcome record is not `EOACT004`. A history
that holds legacy-recipe Ticks before and after bridge Ticks recovers each
Tick under its own recipe.

**Alternatives rejected.**

- _Add the member kind byte under the existing `:v1` domains._ (The phase-1
  draft.) Either fixed-only Ticks change their preimage, or one domain has
  two preimage shapes.
- _Select the new recipe only when a bridge Action applies._ A bridge Action
  that obstructs or conflicts still contributes receipt evidence, and the
  recipe would depend on the outcome composition decides.
- _A new `WalRecordKind` (the next free kind, 33, since 28 to 32 are assigned at `causal_wal.rs:617-621`) for bridge outcomes._ A record kind names a
  transport class, and the WAL decoder would then dispatch on both kind and
  magic. A mixed Tick would also carry two outcome kinds, which the
  batch-shape check would have to special-case.
- _A new `WalTransactionKind` for effect Ticks._ A Tick mixing fixed and
  bridge Actions would need two transactions, breaking one decided Tick per
  WAL transaction and so atomicity (Decision 5).
- _A separate proposal record ahead of the decision._ This is rejected under
  Decision 5.

### Decision 4: recovery recognises and replays effect outcomes

**Decision.** Recovery replays the committed patch from the state delta, never
a re-derived proposal. It verifies each bridge Action through the existing
per-class path in `validate_recovered_echo_operation_parent_states`
(`trusted_runtime_host.rs:4940`):

- `inspect_action_invocation_v1` (`echo_operation.rs:4516`) returns the
  invocation evidence for an anchorless invocation instead of refusing it. Its
  scope is reconstructed as in Decision 1 item 2, from the retained
  invocation and the worldline's root warp id, never from recovered parent
  state, and must equal the retained entry's `scope` and `scope_hash`.
- `reconstruct_action_preparation_v1` (`echo_operation.rs:4469`) rebuilds the
  `PreparedBridgeActionV1` at the recovered commit parent. Evaluation and
  derivation are deterministic over a fixed basis, so it reproduces the
  decision. The rebuilt candidate must reproduce the recorded row exactly as
  the [failure matrix](#decision-5-atomicity-and-the-failure-matrix)
  states for its exit, including `NoProposal` outcomes: for whole-frontier
  `BasisChanged`, `OperationUnavailable`, and `EvaluationAuthorityMismatch`
  recovery does not evaluate and requires an empty read set and zero budget.
- The whole-batch reconstruction (`trusted_runtime_host.rs:5487-5520`) then
  composes the reconstructed candidates, each with its complete actual
  footprint including range keys (Decision 6), and requires every outcome and
  blocker to equal the recorded ones.
- `operation_patch_scope_v1` and `operation_application_basis_matches_scope_v1`
  (`trusted_runtime_host.rs:4621`, `:4809`) gain bridge arms. A bridge Action's
  committed patch is recognised only as the re-derived candidate patch: its
  digest equals the row's `patch_digest`. Recovery never matches a patch by
  its shape.
- Verification is not re-admission. Recovery never consults the current
  admission policy, grants, or ceilings for a retained decision: it verifies
  the retained decision against the retained admission evidence. A grant
  revoked or a policy changed after the decision does not change what
  recovery accepts (planned witness W8).
- The recovery matrix in [Recovery](#recovery) applies, restricted to its
  `WholeFrontier` rows. An undecided bridge Action stays pending and is
  evaluated when the scheduler next selects it.

**Alternatives rejected.**

- _Trust the retained outcome and skip re-derivation._ Recovery would accept a
  tampered or substituted outcome whose patch still replays. The accepted
  architecture requires recovery to verify the original decision.
- _Recover state by re-deriving and applying the proposal._ This makes
  recovered state depend on the evaluator, not on the committed patch, so an
  evaluator change would silently rewrite history.
- _Resolve the scope from recovered parent state._ The invocation already
  determines it (Decision 1).

### Decision 5: atomicity and the failure matrix

**Atomicity.** It uses the existing mechanism unchanged:

- Preparation is read-only. The candidate loop reads `state` immutably
  (`coordinator.rs:5839-5843`), and the frontier is borrowed mutably only for
  the batch commit (`coordinator.rs:5882-5900`). A refused or obstructed bridge
  Action therefore never touches state: no patch, no partial effect.
- The batch commit writes in place with an undo journal, and leaves `state`
  unchanged on error (`echo_operation.rs:6786-6796`).
- A failure on the Tick commit path has three separate states: (i) this
  host's live in-memory state after the error; (ii) what the log on disk
  holds at that moment (absent, written but not synced, or synced); and (iii)
  what a host that reopens the log recovers. They differ between faults, and
  (iii) never follows from (i). The table below states each for the current
  code at `cc92f391`; each entry has a citation or says "not traced".
- When recording the Tick returns an error, the host first tries to
  reconcile on a filesystem store, then branches on the result
  (`trusted_runtime_host.rs:2283-2307`). Reconciliation
  (`recover_filesystem_tick_commit_after_error`, `:3397`) refreshes the
  writer cursor from the store (`refresh_cursor_from_store_for_writer`,
  which calls `recover_for_writer`, `:3338`), then looks for the Tick's
  receipt. It answers no for an in-memory store, when the refresh fails
  (including after a failed commit sync, which marks storage failed,
  `:3331-3336`), when the read-only recovery fails, or when the receipt is
  absent (`:3401-3414`). On yes the host keeps the Tick and publishes the
  outcomes (`:2284-2285`, `:2311`). On no it restores runtime, provenance
  and ingress staging with `undo_host_tick_v1` (`:2297`) and returns the
  error without publishing outcomes.
- Reopening a filesystem log goes through `TrustedRuntimeWal::from_config`.
  It takes the writer lease (`trusted_runtime_host.rs:2710`), which first
  syncs every existing segment, including records an earlier writer wrote
  but failed to sync (`causal_wal.rs:6099-6103`). It then runs writable
  recovery (`trusted_runtime_host.rs:2711`). The segment scanner accepts
  every complete commit record (`causal_wal.rs:8333`), and recovery
  truncates frames after the last commit marker as an uncommitted tail
  (`causal_wal.rs:9135-9141`, `:6729-6735`). Whether a written but unsynced
  marker survives a machine crash before reopening depends on the operating
  system and is not traced. What the reopened host's runtime then shows for
  a recovered Tick (state, receipt, Action outcomes) is not traced in this
  document; phase 2 traces it and adds the reopening witnesses (W5).

| Fault point on the Tick commit path                                                                                                                                                             | Matrix row | (i) live host after the error                                                                                                                                                                                                                                              | (ii) log on disk at that moment                                                                      | (iii) a host that reopens the log                                                                                                                                                                                                                                                                                                 |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Coordinator error from `super_tick_with_echo_operation_actions_v1`                                                                                                                              | V          | returned by `?` (`trusted_runtime_host.rs:2153-2160`) without `undo_host_tick_v1`; whether the coordinator leaves state unchanged on this error is not traced                                                                                                              | nothing for this Tick                                                                                | nothing for this Tick                                                                                                                                                                                                                                                                                                             |
| Error before any WAL write: decision observation, retained state delta, `FilesystemAtomicBatchUnsupported`, or a WAL adapter refusal (`StorageFailed`, `UncertainWriterPrefix`, `apply_frames`) | P          | undone (`trusted_runtime_host.rs:2174`, `:2205`, `:2239`, `:2297`); error returned; Action pending                                                                                                                                                                         | nothing for this Tick                                                                                | nothing for this Tick; the Action's own acceptance record was written earlier, and its handling on reopening is not traced                                                                                                                                                                                                        |
| `AppendFrame` or `FlushCommit`: frames may be written, no commit marker                                                                                                                         | T          | undone (`:2297`); error returned; tested on `tick_once` by `compiler_cas_tick_wal_failure_restores_exact_runtime_and_provenance` (`tests/edict_projected_cas_tests.rs:291`)                                                                                                | possibly some frames of this transaction, no commit marker (`causal_wal.rs:6170-6172`, `:6219-6222`) | those frames are an uncommitted tail and writable recovery truncates them (`causal_wal.rs:9135-9141`); no committed transaction for this Tick. No test reopens after this fault on a Tick                                                                                                                                         |
| `CommitMarkerSync`: the marker is written, its sync fails                                                                                                                                       | U          | undone (`:2297`), because reconciliation is refused after a failed sync (`:3331-3336`); the next Tick fails with `StorageFailed`; tested on `tick_once` by `compiler_cas_tick_whose_commit_sync_failed_is_not_visible` (`:371`), which does not reopen                     | the complete marker is written and not synced (`causal_wal.rs:6223-6229`)                            | if the written bytes survive until reopening, the lease sync makes them durable and recovery accepts the marker, so the Tick's transaction is committed history (`causal_wal.rs:6099-6103`, `:8333`); if a machine crash loses them, the transaction is absent. Which happens is not traced, and no test reopens after this fault |
| `CommitMarkerSynced`, reconciliation finds the receipt                                                                                                                                          | R          | committed, outcomes published (`:2284-2285`, `:2311`); no test drives a Tick into this fault                                                                                                                                                                               | the transaction is synced                                                                            | the transaction is committed history (`causal_wal.rs:8333`); no test                                                                                                                                                                                                                                                              |
| `CommitMarkerSynced`, reconciliation answers no                                                                                                                                                 | S          | undone in memory (`:2297`), although the transaction is durable; error returned                                                                                                                                                                                            | the transaction is synced                                                                            | the transaction is committed history (`causal_wal.rs:8333`), so the reopened log contradicts the undone live host; no test                                                                                                                                                                                                        |
| Evidence-catalog update fails after commit                                                                                                                                                      | Q          | committed; the catalog is marked `NeedsRebuild` (`:3876-3902`); tested for a submission acknowledgement on an in-memory WAL only (`runtime_wal_live_evidence_catalog_failure_marks_needs_rebuild_without_failing_commit`, `tests/trusted_runtime_host_loop_tests.rs:3320`) | the transaction is synced                                                                            | the transaction is committed history; whether reopening rebuilds the catalog for this Tick is not traced                                                                                                                                                                                                                          |

- A process crash at any of these points leaves the log in state (ii) for
  that point, with the same reopening behaviour as in (iii). The transaction
  carries the patch, receipt and outcomes together, so a reopened log holds
  all of them or none.
- A proposal that cannot commit whole obstructs whole. It is never split
  across Ticks (Decision 6).

**Failure matrix.** This table is the one authority for translating every
exit of a bridge Action into a durable outcome. [Evidence](#evidence),
[Recovery](#recovery), [Encoding and memory](#encoding-and-memory), and the
tests refer to it and do not restate it. "Reads/costs" is what the
`BridgeEntryRow` retains: `read_set` and the four budget fields. "Evidence
source" says where the required evidence exists at the moment the stage
stops. Bridge codes are those of [Encoding and memory](#encoding-and-memory).

| Row | Exit                                                                                                                                                                                                                                                                                                                                                                                                                                                      | Outcome decided?                                                         | Posture / patch          | Code                                | Reads/costs retained                                               | Candidate evidence                                               | Evidence source at the stop                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Recovery verifies                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| --- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ | ------------------------ | ----------------------------------- | ------------------------------------------------------------------ | ---------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A   | Admission refusal: package, coordinate, authority profile, grant, delegated budget above policy or above `EFFECT_BUDGET_CEILING_V1`, `max_allocated_bytes` above `EFFECT_ALLOCATION_CEILING_V1`, non-canonical or oversize input, application-basis mismatch; also the evaluator preflight errors admission must exclude (`PackageTooLarge`, `InputTooLarge`, `PackageIdentityMismatch`, `InvalidArtifact`, `UnsupportedProgram`, `InvalidInput`)         | No Action exists; ingress refusal as today                               | —                        | —                                   | none                                                               | none                                                             | admission                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | nothing (never in a Tick)                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| B   | Installed operation unavailable (pre-branch check)                                                                                                                                                                                                                                                                                                                                                                                                        | Yes, obstructed                                                          | `NoProposal`             | 14 `OperationUnavailable`           | empty set; zero                                                    | none                                                             | installation set at the parent                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | recomputed from the retained installation set; no evaluation                                                                                                                                                                                                                                                                                                                                                                                                    |
| C   | Evaluation authority mismatch (pre-branch check)                                                                                                                                                                                                                                                                                                                                                                                                          | Yes, obstructed                                                          | `NoProposal`             | 15 `EvaluationAuthorityMismatch`    | empty set; zero                                                    | none                                                             | admitted invocation                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | recomputed; no evaluation                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| D   | Stale exact basis (whole-frontier)                                                                                                                                                                                                                                                                                                                                                                                                                        | Yes, obstructed                                                          | `NoProposal`             | 0 `BasisChanged`                    | empty set; zero                                                    | none                                                             | basis comparison                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | basis posture recomputed against the Tick parent; no evaluation                                                                                                                                                                                                                                                                                                                                                                                                 |
| E   | Evaluation exhausts the budget: `StepBudgetExceeded`, `AllocationBudgetExceeded`, `OutputBudgetExceeded`, a range bucket above `max_range_edges` or above the remaining budget, a result above `max_result_bytes`                                                                                                                                                                                                                                         | Yes, obstructed                                                          | `NoProposal`             | 1 `BudgetExceeded`                  | rows recorded and charges made up to the stop                      | none                                                             | the recording frame and its meter, which the preparation owns and reads after the evaluator returns any error                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | re-evaluation reproduces the code, read set, and budget                                                                                                                                                                                                                                                                                                                                                                                                         |
| F   | Evaluation-time `FootprintLawViolation` (out-of-law read, undeclared range type, `max_reads` exceeded, or a read outside the aperture, `ReadError::OutsideAperture` or `ReadError::OutsideGraphAperture`), `UnreachableWarp` (read through an unreachable warp), or `EffectFrameError::GraphSchemaViolation` (a resolved node and atom type the prepared graph schema does not allow, `execution.rs:393-396` at `25769c02`)                               | Yes, obstructed                                                          | `NoProposal`             | 6, 4, or 5 `SchemaViolation`        | as E                                                               | none                                                             | as E                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | as E                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| G   | Authored obstruction (for example `InputRejected`, `BasisNotCanonical`)                                                                                                                                                                                                                                                                                                                                                                                   | Yes, obstructed                                                          | `NoProposal`             | outcome tag authored; `authored_id` | as E                                                               | none                                                             | evaluator result and frame                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | re-evaluation reproduces `authored_id`, read set, budget                                                                                                                                                                                                                                                                                                                                                                                                        |
| H   | `EvaluationError::DuplicateOutgoingEdge` from `contentAddress`                                                                                                                                                                                                                                                                                                                                                                                            | Yes, obstructed                                                          | `NoProposal`             | 12 `DuplicateOutgoingEdge`          | as E, including the refused call's charge                          | none                                                             | as E                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | as E                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| I   | Any other deterministic evaluator refusal of a selected Action: `InputConstraintFailed`, `UnmappedFailure`, or a row-A preflight error that admission did not exclude                                                                                                                                                                                                                                                                                     | Yes, obstructed                                                          | `NoProposal`             | 13 `EvaluationRefused`              | as E                                                               | none                                                             | as E                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | as E                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| J   | `EvaluationError::HostAllocationFailed`, `EffectRangeReadError::HostAllocationFailed` (wrapped in `EffectFrameError::Read`), `EffectReadImageError::HostAllocationFailed`, or a failed reservation of working storage before evaluation                                                                                                                                                                                                                   | **No.** Host fault                                                       | —                        | —                                   | nothing retained                                                   | —                                                                | —                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | nothing; the Tick failed and was undone, the Action stays pending                                                                                                                                                                                                                                                                                                                                                                                               |
| K   | Derivation refusal before a patch exists: `UnreachableWarp` 4, `DuplicateEffectTarget` 2, `SchemaViolation` 5, `IdentityLawViolation` 3, `FootprintLawViolation` 6, `NodeMissing` 7, `PreconditionMismatch` 8, `ContentIdentityConflict` 9, `DanglingReference` 10, a validation read's `BudgetExceeded` 1; and the owner-route checks if `derive` reports them: `BasisChanged` 0, `OperationUnavailable` 14, `AuthorityMismatch` 15, `OriginMismatch` 16 | Yes, obstructed                                                          | `Proposed`, `NotDerived` | as listed                           | evaluation rows; evaluation plus validation charges                | proposal identity, target set                                    | proposal image (built before `derive`); charges from `EffectDerivationError::consumed`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | re-evaluation and re-derivation reproduce identity, target set, code, reads, budget; no write-set or patch digest present                                                                                                                                                                                                                                                                                                                                       |
| L   | `FootprintMismatch` after derivation                                                                                                                                                                                                                                                                                                                                                                                                                      | Yes, obstructed                                                          | `Proposed`, `Derived`    | 11 `FootprintMismatch`              | as K                                                               | proposal identity, target set, write set, candidate patch digest | **phase 2 changes `derive`**: its error for this kind carries the candidate patch digest and write-set digest. The write set (`expected`) exists at every `FootprintMismatch` exit, but the candidate patch does not: `WarpTickPatchV1::new` runs at `derive.rs:194-205`, after the `actual != expected` exit at `:189-191`, and only the `:206-207` exit has a patch. The operations it needs exist from `:157`, so phase 2 builds the candidate `WarpTickPatchV1` from them before the footprint loop and the `:189-191` comparison; every exit of this row then has its digest, including the defensive `:186` arm (an operation kind the bridge never produces). Today's `EffectDerivationError` carries only kind and consumed budget, so a wrapper cannot supply them | re-derivation reproduces the mismatch with the same digests                                                                                                                                                                                                                                                                                                                                                                                                     |
| M   | Action-batch operation limit: the patch alone exceeds 128 operations, or does not fit beside earlier accepted Actions                                                                                                                                                                                                                                                                                                                                     | Yes, obstructed                                                          | `Proposed`, `Derived`    | 1 `BudgetExceeded`                  | as K                                                               | as L                                                             | the candidate                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | batch reconstruction reproduces it                                                                                                                                                                                                                                                                                                                                                                                                                              |
| N   | Composition conflict                                                                                                                                                                                                                                                                                                                                                                                                                                      | Yes, `RejectedFootprintConflict`                                         | `Proposed`, `Derived`    | outcome tag none; blockers          | as K                                                               | as L, plus blockers                                              | the candidate and composition                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | batch reconstruction recomputes blockers, including range keys                                                                                                                                                                                                                                                                                                                                                                                                  |
| O   | Committed                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Yes, applied                                                             | `Proposed`, `Derived`    | outcome tag none; result            | as K                                                               | as L, plus `result_identity` and result bytes                    | the candidate                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | replay patch; re-derived candidate patch digest equals the row's; result bytes equal                                                                                                                                                                                                                                                                                                                                                                            |
| P   | Host failure before any WAL write for this Tick: the decision observation, the retained state delta, `FilesystemAtomicBatchUnsupported` for a multi-head Tick (#819), or a WAL adapter refusal (`StorageFailed`, `UncertainWriterPrefix`, `apply_frames`)                                                                                                                                                                                                 | **No.** Host fault                                                       | —                        | —                                   | nothing retained                                                   | —                                                                | —                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | see the failure-state table above: undone live, nothing in the log, nothing on reopening                                                                                                                                                                                                                                                                                                                                                                        |
| T   | Store failure before the commit marker is written (faults `AppendFrame`, `FlushCommit`)                                                                                                                                                                                                                                                                                                                                                                   | **No.** Host fault                                                       | —                        | —                                   | nothing retained                                                   | —                                                                | —                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | see the failure-state table: undone live; possibly uncommitted frames in the log, which reopening truncates                                                                                                                                                                                                                                                                                                                                                     |
| U   | Commit marker written but its sync fails (fault `CommitMarkerSync`)                                                                                                                                                                                                                                                                                                                                                                                       | Live, no: undone. On reopening, possibly yes                             | —                        | —                                   | live: nothing; on reopening, possibly the Tick's whole transaction | —                                                                | live: none; on reopening, possibly the written transaction                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | see the failure-state table: undone live and the WAL fails closed; the written marker is recovered as committed if it survives until reopening (not traced which)                                                                                                                                                                                                                                                                                               |
| V   | Coordinator error from `super_tick_with_echo_operation_actions_v1`, returned by `?` without `undo_host_tick_v1` (`trusted_runtime_host.rs:2153-2160`)                                                                                                                                                                                                                                                                                                     | **No.** Host fault; the live host's state after it is not traced         | —                        | —                                   | nothing retained                                                   | —                                                                | —                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | see the failure-state table: live state not traced; nothing in the log for this Tick; nothing of it on reopening                                                                                                                                                                                                                                                                                                                                                |
| Q   | Failure to publish a derived view after durable commit (the evidence catalog update fails; the host records `EvidenceCatalogPosture::NeedsRebuild`, `trusted_runtime_host.rs:3876-3902` at `68033c43`)                                                                                                                                                                                                                                                    | Yes, as decided                                                          | as decided               | as decided                          | as decided                                                         | as decided                                                       | the committed WAL transaction                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | the outcome stays committed and the catalog is marked `NeedsRebuild`; nothing in this path rebuilds it. `runtime_wal_live_evidence_catalog_failure_marks_needs_rebuild_without_failing_commit` (`trusted_runtime_host_loop_tests.rs:3320`) checks this for a submission acknowledgement on an in-memory WAL, not for a Tick; a Tick reaches the same code through `append_transaction` (`trusted_runtime_host.rs:3813`), and phase 2 adds the Tick witness (W5) |
| R   | Error reported after a durable commit (the commit marker was written and synced, fault `CommitMarkerSynced`) and reconciliation finds the Tick's receipt (`trusted_runtime_host.rs:2284`, `:3397` at `cc92f391`)                                                                                                                                                                                                                                          | Yes, as decided                                                          | as decided               | as decided                          | as decided                                                         | as decided                                                       | the committed WAL transaction                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | the outcome stays committed and the outcomes are published (`:2311`); on reopening the transaction is committed history (see the failure-state table)                                                                                                                                                                                                                                                                                                           |
| S   | Error reported after the commit marker was synced, but reconciliation answers no: the writer-cursor refresh or `recover_for_writer` fails, or the receipt is not found (`trusted_runtime_host.rs:3401-3414`)                                                                                                                                                                                                                                              | Live, no: undone (`:2297`). On reopening, yes: the transaction is synced | —                        | —                                   | —                                                                  | —                                                                | possibly the durable WAL transaction                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | the reopened log holds the committed transaction although the live host undid it; what the reopened host shows for the Tick is not traced                                                                                                                                                                                                                                                                                                                       |

Rows J, P and T are host faults with no durable trace of the Tick, after which the live host is restored. Row V is a host fault with no durable trace, but the live host is not restored by the host, and what the coordinator leaves is not traced. Row U is
a host fault live, but its written marker may become committed history on
reopening. Rows Q and R are durable and kept live: in row Q only a derived
view is stale; in row R reconciliation confirmed the commit. In row S the
commit is durable but the live host undid it. The failure-state table above
gives (i) to (iii) for each. Host capacity never becomes an Action
obstruction or any other recorded outcome, as [What merging accepts](#what-merging-accepts)
requires. Rows A through V cover the exits found by reading the code; they are
not proved exhaustive. For the host and WAL, that reading covered every error
return on the Tick commit path of `trusted_runtime_host.rs` and every
`FilesystemWalFaultTarget` at `cc92f391`. The targets `PublishManifest`,
`DeferredCommitSync` and `RecoveredSegmentSync` belong to manifest
publication, deferred intake sync and writer takeover, which a Tick commit
does not reach.

**Alternatives rejected.**

- _Persist the proposal first, then the decision._ A crash between the two
  records would leave a proposal with no decision. That is published but
  undecided evidence, which invariant 3 forbids.
- _Apply effects one at a time with compensation on failure._ This creates
  intermediate states that a crash or a concurrent reader could observe.
- _Map `DuplicateOutgoingEdge` to an authored obstruction or to
  `BudgetExceeded`._ It is a runtime refusal with its own contract
  ([Identity intrinsics](#identity-intrinsics)); neither label is true of it.
- _Map every derivation refusal to `Proposed`, `NotDerived`._ (The phase-1
  draft.) It loses the patch evidence `FootprintMismatch` requires.

### Decision 6: budget, footprint and limits

The numbers interact as follows:

| Limit                      | Value                                                      | Where                                                                         | Counts                                         |
| -------------------------- | ---------------------------------------------------------- | ----------------------------------------------------------------------------- | ---------------------------------------------- |
| Footprint law `max_writes` | ≤ 256                                                      | `edict_effects/law.rs:74`                                                     | write slots                                    |
| Action-batch operations    | 128                                                        | `ACTION_BATCH_OPERATION_LIMIT_V1`, `echo_operation.rs:99`; checked at `:6905` | patch operations, summed over accepted Actions |
| Action-batch candidates    | 64                                                         | `ACTION_BATCH_CANDIDATE_LIMIT_V1`, `echo_operation.rs:95`                     | Actions per head per Tick                      |
| Effects per proposal       | 1,024                                                      | `EFFECT_COUNT_CEILING_V1`, `edict_effects.rs:67`                              | emitted effects                                |
| Evaluation budget          | 1,048,576 steps; 64 MiB `read_bytes`; 16 MiB `write_bytes` | `EFFECT_BUDGET_CEILING_V1` (added in phase 2)                                 | package ceiling and delegated budget           |
| Program allocation         | ≤ 16 MiB                                                   | `EFFECT_ALLOCATION_CEILING_V1` (added in phase 2)                             | the program's `max_allocated_bytes`            |

A node write and an attachment write are one slot and one operation each. An
edge write is one operation and names two slots, the edge and the outgoing
range of its source and edge type (`edict_effects/derive.rs:169-184`). The
slots are a set, so edges that share a source and an edge type share one
range slot. So a law that admits 256 write slots can derive up to 256
operations, more than one batch holds, and a proposal of 128 edge writes
fits the 128-operation limit and needs between 129 slots (all 128 edges
share one range) and 256 slots (every range is distinct). The two limits count different things and stay distinct. Contention
can still reduce how many Actions a Tick accepts; no throughput follows
from the ceilings alone.

**Decision.**

- Keep the law ceiling at 256 and the batch limit at 128. A proposal whose
  derived patch alone exceeds 128 operations obstructs with `BudgetExceeded`,
  posture `Proposed` with `Derived`, and never commits or splits (failure
  matrix row M). A proposal that fits alone but not beside earlier accepted
  Actions takes the existing batch rule (`echo_operation.rs:6900-6915`).
- Evaluation limits are fixed by the package and profile, never by the host:
  `max_allocated_bytes` from the program map, and steps and bytes from the
  delegated budget capped by the profile ceiling. The direct route's
  caller-supplied `EvaluationLimits` (`edict_pure.rs:57`) is not used by the
  Action path.
- **Ceilings (owner decision 4).** Phase 2 adds two constants beside
  `EFFECT_READ_STORAGE_CEILING_V1` and `EFFECT_COUNT_CEILING_V1`
  (`edict_effects.rs:65-67`):
    - `EFFECT_BUDGET_CEILING_V1`: 1,048,576 steps, 64 MiB (67,108,864)
      `read_bytes`, and 16 MiB (16,777,216) `write_bytes`. Admission refuses
      an effect package whose budget ceiling, or an invocation whose
      delegated budget, exceeds it on any axis (failure matrix row A).
    - `EFFECT_ALLOCATION_CEILING_V1`: 16 MiB (16,777,216) of program
      allocation. Admission refuses a program whose `max_allocated_bytes`
      exceeds it. Every allocation check that today compares against
      `EFFECT_READ_STORAGE_CEILING_V1` compares against this constant
      instead: `package.rs:97`, `EffectEvaluationFrame::new`
      (`frame.rs:127`, whose inline step and byte literals at `:128-130`
      become `EFFECT_BUDGET_CEILING_V1`), and
      `EffectRangeReadSession::with_allocation_limit` (`edict_effects.rs:159`).
      The frame's clamp to the read session's reservation (`frame.rs:135`,
      seeded with the read-storage ceiling at `edict_effects.rs:143`) is
      changed so that the evaluator's working storage is bounded by the
      allocation ceiling, not by read storage. The two constants are separate even at equal
      value: read storage bounds retained read evidence, allocation bounds
      evaluator working storage, and either may change without the other.

    The values are provisional ([What merging accepts](#what-merging-accepts),
    item 3) until the profile ships with the planned witnesses. Treatment of
    existing records:
    - Fixed-profile packages, installations, and decisions are unaffected;
      the ceilings apply only to effect programs.
    - The allocation ceiling equals the read-storage ceiling the code
      enforces today, so no package admitted under today's check exceeds it.
    - No bridge Action decision existed before phase 2, because until then
      every effect invocation was refused at admission (see
      [What existed and what was missing](#what-existed-and-what-was-missing)).
    - A retained installation record whose package exceeds a ceiling (for
      example an effect package installed before the budget ceiling existed)
      recovers as installed, because recovery verifies and never re-admits
      (Decision 4). Every new invocation of it is refused at admission (row
      A). Any retained decision under it is verified against its retained
      evidence, never against the current ceiling.

- The footprint that composes is the actual derived footprint, never the
  declared law. `derive` refuses a mismatch between the operations and the
  expected write set (`FootprintMismatch`, `edict_effects/derive.rs:189-191`;
  failure matrix row L).
- **Range-slot projection (owner decision 6).** `SlotId::OutgoingEdges`
  exists (`tick_patch.rs`, `SlotId`), and the deriver puts range keys into the
  actual footprint and the conflict footprint (`derive.rs:169-184`), then
  deliberately filters range slots out of the patch's `in_slots` and
  `out_slots` (`derive.rs:192-204`). This design keeps that projection:
    - the patch's slot arrays hold node, edge, and attachment slots only, so
      the patch digest recipe is unchanged;
    - every range read (including an observed-empty range) and every range
      written by an edge insertion or retarget stays in the
      `PreparedBridgeActionV1`'s complete actual footprint, in the read-set
      digest (`ReadRow` class range key) and in the write-set digest
      (`SlotRow` class `3`), which the receipt binds;
    - composition reserves the complete actual footprint, range keys
      included, so a same-Tick range conflict is detected live;
    - recovery rebuilds the candidate, and so its complete footprint, by
      re-derivation (Decision 4) and composes with it, so the range conflict
      and its blockers are recomputed rather than read from the patch arrays.

    Omission from the patch arrays therefore loses no conflict. Changing it
    would change patch identities and needs its own version.

- **Content-addressing invariant (owner decision 6).** A content node's
  immutability ([Identity laws](#identity-laws)) is checked by the deriver
  against the current program's `graph_schema`. Two effect packages that
  disagree about whether one node type id is `content` or `mutable` could
  otherwise let the second replace a node the first created as content.
  Echo enforces **addressing agreement** among effect packages: installation
  of an effect package is refused if any effect package ever installed in
  the same runtime declares one of its node type ids with a different
  addressing (`content` versus `mutable`). An addressing, once installed for
  a type id, binds that type id for the life of the runtime, including after
  the package is superseded. The check reads the retained installation
  records, so recovery, replaying those records, refuses a history whose
  installation set violates it. Scope: this protects content nodes against
  bridge writers only. Fixed-profile and native-rule writers do not read a
  `graph_schema` and can write any slot their own authority allows; keeping
  them away from content-typed nodes is an obligation of the application and
  the operator who grants them that authority. Planned witness W-B4.
- **Working storage and allocation (phase-2 plan).** Phase 2 implements the
  accepted resource rules, not the zero-copy arena of
  [Encoding and memory](#encoding-and-memory), which stays a provisional
  physical layout. Before evaluation, the preparation computes each working
  structure's capacity from the candidate's footprint-law maxima, delegated
  budget, `max_allocated_bytes` and `max_result_bytes` (the same pure
  function that section states) and reserves it fallibly (`try_reserve_exact`).
  A failed reservation is failure matrix row J. The deriver's growing
  `Vec`/`BTreeMap`/`BTreeSet` working sets (`derive.rs:109-145`) are replaced by
  sorted vectors within those reservations, so no structure grows during
  evaluation, validation, or derivation. No zero-allocation or performance
  claim follows from this plan; scratch independence is still owed and is
  witnessed by W7.

**Alternatives rejected.**

- _Lower the law ceiling to 128 write slots._ Slots are not operations, so
  this would wrongly refuse a law of 128 edge writes (256 slots, 128
  operations). It would also change already-admitted packages.
- _Refuse at installation any law whose `max_writes` exceeds 128._ This is
  safe but over-strict for the same reason, and it moves a batch-composition
  limit into package admission.
- _Raise the batch operation limit._ This changes fixed-profile composition,
  and the open question in this document already declines it.
- _Split a large proposal across Ticks._ This breaks invariant 3.
- _Put range slots into the patch's slot arrays._ It changes the patch
  identity of every effect patch for evidence the complete footprint already
  carries.
- _Scope content immutability to compatible writers only, with no enforced
  check._ The check is cheap at installation and turns an application
  obligation into an Echo guarantee for every bridge writer.

#### Measurement: the revised ReplaceRange against these ceilings (echo#1124)

Dated measurement, not a decision. It answers which of the limits above the
rope `ReplaceRange` of flyingrobots/jim-editor#410 exceeds under the v2
(shared-read) schedule, and does not choose or raise any ceiling
(flyingrobots/echo#1123, flyingrobots/echo#1013).

Inputs: jedit `67a85dc4` (`feat/authored-replace-range`, the height-14,
4,201-byte envelope, flat prefix/suffix candidate), built by the public
compiler at Ambyte `b9e79c9c` (`main`, with #354 effect cost templates, #413
cumulative logical allocation and #414 tighter fold bounds), under
`edict.core-cost/v2`, against Echo `210bb77e`'s provider package. The
lawpack was re-pinned only as far as the build needs: the `echo.dpo@2`
profile `4e60b129…` and the packaged `/v3` intrinsics catalog, which the
checked-in lawpack (profile `7cadb97e…`, `/v2` catalog) predates.

| Dimension                            |     Static bound (compiler) |                                                                                                                                                                           Ceiling today | Fits                                                                                                                    |
| ------------------------------------ | --------------------------: | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------: | ----------------------------------------------------------------------------------------------------------------------- |
| Steps                                |                 422,569,326 |                                                                                                                                                              1,048,576 (`frame.rs:128`) | no, 403 times over                                                                                                      |
| Allocated bytes (cumulative logical) |                 266,680,880 | 16,777,216 (`effect_package.rs:228`, `effect_verification.rs:324`, `effect_publication.rs:264`, `edict_effects.rs:68`, and the configuration schema's `maxAllocatedBytes: 0..16777216`) | no, 15.9 times over; 1,754,576 bytes (0.65%) under 256 MiB                                                              |
| Read bytes                           | not bounded by the compiler |                                                                                                                                                             67,108,864 (`frame.rs:129`) | declared 4,194,304; the closure read's declared field payload is about 1.16 MB                                          |
| Write bytes                          | not bounded by the compiler |                                                                                                                                                             16,777,216 (`frame.rs:130`) | declared 4,194,304; the payload of up to 144 proposal nodes is about 1.88 MB (the head, edges and buffer atom add more) |

The compiler's figures are exact: its `InvalidBound` refusal reports
`steps=422569326, allocatedBytes=266680880`, and the build refuses one step
below and one byte below with the same report. The read and write rows are
derived from the lawpack's declared types and envelope, not reported by the
compiler or metered by Echo.

Echo does not admit the package at either budget. With the lawpack's budget
set to the compiler minimum and the configuration left at the schema's
16 MiB, the provider lowerer refuses it at the helper `Plan.construct`
(`echo.provider.unsupported-semantics.effect-program.helpers.function`). The
cause was not established, so no runtime charge or peak resident memory of
the package exists to report; the compiler process peaks at about 40 MB
resident. With the configuration's `maxAllocatedBytes` set to the minimum,
the provider refuses the configuration artifact itself
(`ArtifactSchemaMismatch`), because the schema caps it at 16 MiB.

Against the owner's conditional allowance of 2026-11-19 (256 MiB of
cumulative logical allocation): the allocation bound fits it, but the step
bound does not fit its ceiling, the public effect path enforces 16 MiB in
four places and the provider configuration schema, and no configuration
names a larger policy. The allowance is not satisfied.

Reproduce (illustrative paths; the driver is not checked in): build the
compiler at the commit above, re-pin `rope/echo-dpo-2-profile.json` and
point `rope/edict.application.json` at `resource.target-intrinsics-3.cbor`,
regenerate `rope/edict.lawpack.json` with `tests/rope-lawpack.mjs`, build the
lawpack, pin the sources with `tests/rope-modules.mjs`, then run the
application build with `coreCostSchedule: edict.core-cost/v2` and a step
budget of 1,048,576 and an allocation budget of 1.

#### Measurement: the revised ReplaceRange's runtime charge by source (echo#1124)

Dated measurement of 2026-12-02. It runs the same rope source through Echo's
metered evaluator and attributes the charge to its source. Harness and
reproducing command: `experiments/replace-range-cost/` on branch
`measure/replace-range-runtime-1124` (Echo `4db7fd00`, based on #1235 at
`fc3fae38`).

Inputs: jedit `67a85dc4`, re-pinned as above; compiler Ambyte `fcf54590`
(#416 at `b92a9a7d` plus a hook that writes the provider lowering request);
the lowerer, provider components and runtime of Echo `fc3fae38`. The compiler
does not complete the build: its call to the lowerer component stops with
`FuelExhausted during Lower`. The request it writes, lowered natively by Echo's
lowerer, gives a 778,198-byte package. This compiler reports the same exact
static minimums for it as the build above: 422,569,326 steps and 266,680,880
bytes (`InvalidBound` at a budget of 1,048,576 steps and 1 byte; the build
passes its bound check at exactly those minimums).

Echo's runtime does not admit that package: typing its pure helpers needs
176,081 program nodes, and the runtime's budget (`MAX_PROGRAM_NODES`) is
65,536, so admission refuses it as `effect-program.compiled-binding`. The
harness lifts this budget and the frame, read-session and declared-allocation
limits under a measurement-only feature, then runs jedit's 58 schema-2 cases on
the public `EffectPackageHost`.

All 54 cases that reach evaluation fit within the static bound. Under today's
ceilings, 48 run out of steps; the other 6 end in an authored obstruction
early. With the limits lifted, the 9 cases that complete charge between 11,269,184 and 16,277,855
steps and between 30,580,508 and 32,890,811 allocated bytes. The largest
charge of any case is 16,945,133 steps and 35,856,341 bytes. Read and write
bytes, as the frame metered them, stay under 20,000 and 7,000.

A fold always runs its full literal bound, so the charge hardly depends on the
edit. For `middle-ascii-insert` (11,812,643 steps, 30,902,227 bytes):

| Source                                                                                              |             Steps |    Allocated bytes |
| --------------------------------------------------------------------------------------------------- | ----------------: | -----------------: |
| `seenStep` fold, the duplicate check in `emitStep` (Proposal.edict:124), 144 runs of 144 iterations | 6,416,328 (54.3%) | 17,625,600 (57.0%) |
| `branchIdStep` fold (Proposal.edict:80)                                                             | 1,916,098 (16.2%) |  3,911,713 (12.7%) |
| `compareStep` fold (Build.edict:185)                                                                | 1,672,320 (14.2%) |  3,953,152 (12.8%) |
| Everything else                                                                                     | 1,807,897 (15.3%) |  5,411,762 (17.5%) |

Each row is a fold's loop, its calls included; the evaluation of the fold's
initial state is charged to the enclosing scope, under "everything else". The
rows do not overlap. The `findStep` fold (Rope.edict:278) runs 68 times for 916,696 steps,
64 of them inside `compareStep`.

Removing the duplicate check lowers the static bound by 8,649,360 steps (2.0%)
and 23,028,768 bytes (8.6%), to 413,919,966 steps and 243,652,112 bytes. The
evaluator runs about 118 million steps a second on the workstation, so the
static bound is about 3.6 s of evaluation per invocation.

These are runtime charges over small fixture texts, not peak resident memory
and not the worst case; the static bound covers the worst case. The ceilings
derived from this measurement are ruled on flyingrobots/echo#1123.

### Decision 7: interaction with #837 and #819

- **#837 (Actions waiting for a later Tick obstruct with `BasisChanged`).**
  Fixed Actions now survive an unrelated commit through scoped corroboration
  (`coordinator.rs:5815-5866`, `echo_operation.rs:4190`, `:4224`, `:4329`).
  Bridge Actions do not, by Decision 1: a bridge Action not decided in the
  first Tick after its basis obstructs with whole-frontier `BasisChanged`.
  So at most 64 bridge Actions per head commit from one basis, and a stale
  backlog drains as Decision 1 item 5 states. A host resubmits the rest
  rebased onto the new head, as
  [Basis, budget, retries](#basis-budget-retries) allows. Planned witnesses:
  W-B1 and W-B2. Adopting scoped validity for bridge Actions is the deferred
  later profile.
- **#819 (a filesystem WAL cannot commit a multi-head Tick).** The filesystem
  store refuses a Tick with more than one WAL group and undoes it
  (`trusted_runtime_host.rs:2226-2238`). Bridge Actions change neither the
  grouping nor the refusal. A Tick of bridge Actions on one head is one group
  and commits. A multi-head Tick refuses on a filesystem store exactly as
  fixed Actions do (failure matrix row P). #1026 does not fix #819. Its
  downstream witness uses one head, and the phase-2 documentation states the
  limit.

**Alternatives rejected.**

- _Fix #837 for bridge Actions by enabling scoped validity now._ The accepted
  first profile defers it, and it needs the restored-value witnesses listed in
  [Open questions](#open-questions).
- _Fix #819 inside #1026._ It is independent of effect execution, affects
  every Action kind, and has its own issue and acceptance.

### Phase-2 acceptance plan

**Status: planned.** No test below exists, and no witness has been executed.
Each is written first and observed red, then green. A test's expected values
come from the oracle named in its row, never from the implementation under
test or from a second implementation that shares its assumptions. Each
behavioural test includes its own diagnostic case: a controlled bad input or
a named deliberate mutation of the implementation (for example, removing the
undo journal or the range blocker) that must turn the test red. Since #1030
the consumer compiles on `main`; its planned red evidence was the admission
refusal described under Downstream consumer below.

**Byte vectors.** The independent vectors in
[`authored-operation-effects-vectors/`](authored-operation-effects-vectors/README.md)
give inputs and exact expected bytes or digests for every identity, digest,
and retained encoding phase 2 writes. They are produced by
`generate_bridge_vectors.py`, a standard-library Python program with its own
BLAKE3 (`blake3_reference.py`, checked against the official BLAKE3 test
vectors before it emits anything). It lives outside `warp-core` and shares no
code with it; each expected value's source is recorded in the vector file.
These vectors fix the encoding: given these inputs, a conforming encoder
produces these bytes and digests. They do not claim that evaluating any
program yields these inputs. No vector is evidence of a charge; every budget
field in them is a declared input. Phase 2 adds the warp-core test
`bridge_encodings_match_independent_vectors` (planned), which feeds each
kind-A vector's stated inputs to the production encoder and compares the
bytes; it does not run an evaluator. The vectors README classifies every
vector as encoding-valid given its declared inputs (A) or framing only (B).
The test covers the one current format that issue #1037 settles. Values that show a second
version beside it (the `:v1` batch digests, receipt digest version 4) are not
encoder targets. Kind-B vectors, which include `EPRV0004_record` (its
`EPRV0003` payload is a placeholder the existing decoder refuses), the
obstructed and conflict `EOACT004` records and bridge rows K and L, are
checked for layout alone, never as encoding-valid records in an encoder or
recovery test. The vectors pin layouts the owner has not yet approved; any
layout change in revision regenerates them.

**Open item.** Byte-exact charge vectors need an implementation and a compiled
program, and belong to phase 2's tests, not to this document.

**The eight accepted witnesses.**

| Id  | Witness                     | Planned test                                                                    | Setup                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Independent oracle                                                     | Expected evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| --- | --------------------------- | ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| W1  | Validation order            | `bridge_validation_reports_the_first_violation_in_specified_order` (warp-core)  | proposals that each break two or more validation steps, one per pair of steps in [Validation order](#validation-order), generated from a hand-written step table                                                                                                                                                                                                                                                                                                                                                                            | the step table written in the test from the Validation order section   | the earliest step's bridge code and the posture failure matrix row K assigns it, live and after fresh recovery; mutation: deleting any one validation step turns some case red                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| W2  | One effect per slot         | `duplicate_effect_targets_refuse_and_are_never_deduplicated` (warp-core)        | two identical `EnsureNode`s on one target; two `EnsureEdge`s on one edge; a `contentAddress` call naming one (edge type, target) twice                                                                                                                                                                                                                                                                                                                                                                                                      | One effect per slot rule; [Identity intrinsics](#identity-intrinsics)  | `DuplicateEffectTarget` (2), `Proposed`/`NotDerived`, no write-set or patch digest, state root unchanged; the intrinsic case `DuplicateOutgoingEdge` (12), `NoProposal`; mutation: deduplicating effects before validation turns it red                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| W3  | Reads authorized before use | `a_forbidden_read_never_reaches_authored_computation` (warp-core)               | a program that reads a slot outside its footprint law and, if it could see the value, would return it; run over two bases that differ only in that slot                                                                                                                                                                                                                                                                                                                                                                                     | the footprint law; equality across the two bases                       | `FootprintLawViolation` (6), `NoProposal`, no result; the two runs' `BridgeEntryRow`s are byte-identical, so the forbidden value reached nothing                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| W4  | Negative reads              | `a_same_tick_edge_insertion_conflicts_with_an_observed_empty_range` (warp-core) | two separately submitted Actions with distinct ingress ids: X observes range (S, t) empty, Y inserts an edge of type t from S                                                                                                                                                                                                                                                                                                                                                                                                               | footprints computed by hand from the two laws                          | the later Action in ingress order is `RejectedFootprintConflict` with the earlier as blocker; a fresh recovery recomputes the blocker from the complete footprint; mutation: dropping range keys from the reservation turns it red                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| W5  | Atomicity                   | `a_failure_on_the_last_effect_leaves_no_partial_mutation` (warp-core)           | the flat-text package's six-effect proposal with only the last effect (`ReplaceEdge`) given a wrong expected target; separately, on a filesystem WAL, each fault point of the failure-state table (rows P, T, U, R, S, Q, V), each checked twice: on the live host after the error, and on a fresh host that reopens the same log. Existing tests cover only the live checks for `AppendFrame`, `FlushCommit` and `CommitMarkerSync` on a Tick; every reopening case and every live `CommitMarkerSynced` and catalog case for a Tick is new | the state root computed before the Tick; the existing WAL fault points | `PreconditionMismatch` (8), `Proposed`/`NotDerived`, state root equal to the parent's; for each fault point, (i), (ii) and (iii) as the failure-state table states them: rows P and T leave the Action pending live and after reopening; row V records what the live host holds after a coordinator error, which is not traced today; row U leaves it pending live with the WAL failing closed (`StorageFailed`), and after reopening the witness records whether the Tick is committed history and what the host shows; row R keeps the Tick committed live and after reopening; row S records the live undo and the reopened committed transaction, and what the reopened host shows; row Q keeps the Tick committed with the catalog `NeedsRebuild`, and records the catalog after reopening; mutation: removing the undo journal turns it red |
| W6  | Exact parent                | `a_stale_bridge_action_obstructs_without_evaluation` (consumer)                 | commit an unrelated Tick between invocation and selection; install an evaluator hook that fails the test if called                                                                                                                                                                                                                                                                                                                                                                                                                          | the exact-basis rule                                                   | `BasisChanged` (0), `NoProposal`, the empty read-set digest of the vectors, zero budget, state root unchanged by this Action, hook never called; also after fresh recovery                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| W7  | Scratch independence        | `cold_and_warm_scratch_produce_identical_bridge_evidence` (warp-core)           | the same Tick run on a fresh host (cold) and on a host that first ran large unrelated Ticks (warm)                                                                                                                                                                                                                                                                                                                                                                                                                                          | byte equality across hosts                                             | identical `EPRV0004`, `EOACT004`, and receipt-v5 bytes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| W8  | Recovered outcomes          | `recovery_reproduces_outcomes_without_a_new_admission_decision` (warp-core)     | Ticks holding committed, obstructed (rows D, K, L), and conflicting bridge Actions; before recovery, revoke the grant and change the admission policy, and install an admission hook that fails the test if called                                                                                                                                                                                                                                                                                                                          | the retained evidence; the failure matrix                              | a fresh host recovers identical receipt digests, `EOACT004` bytes, and outcome views; the admission hook is never called; the revoked grant changes nothing                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |

**Milestone witness.** `the_flat_text_edit_creates_content_links_moves_the_head_and_recovers`
(consumer, planned): the `ReplaceRange` edit of
[Execution traces](#execution-traces), run end to end on a filesystem-WAL
host under `trusted_runtime` alone, then recovered by a fresh host. Oracle:
the trace, written by hand. Expected: `B → H2 → T2` and `H2 → I` at `t+1`,
the eight-operation patch, posture `Proposed`/`Derived`, the receipt fields of
the trace, and identical evidence after recovery. The `link` package alone
does not satisfy this milestone; its tests below are a narrow integration
witness for the scheduler, receipt and WAL route.

**Downstream consumer** (`tests/public-effect-host-consumer/`, `trusted_runtime`
only).

Status (echo#1315): the consumer commits the compiler-built `link` package
(`edict-effect-link-keys`) in one real `tick_once` with an `Applied` receipt
entry, and a fresh host recovers it from a filesystem WAL without applying it
twice, all through the public host API with no new surface. The plan that
follows is superseded; it predates the compiler-built profile and is kept as
the record of the original design.

The export boundary is no longer a gap: since #1030 (`90a55286`),
`TrustedRuntimeHost`, `TrustedRuntimeWalConfig` and
`TrustedRuntimeWalRecovery` are exported under `trusted_runtime` alone, and
`scripts/check-trusted-runtime-gate.sh` probes them. The consumer's RED
evidence was therefore to be behavioural: each test below would have failed
because admission refused the authored-effect invocation as `ExecutionUnavailable`
(`admit_action_invocation_v1`, `echo_operation.rs:4012-4016` at `25769c02`), not
because a type is missing.

1. `the_link_package_commits_as_a_tick_with_a_bridge_receipt`: install the
   `link` package on a filesystem-WAL host under an exact policy. Submit one
   invocation with `submit_intent_with_runtime_wal_ack`
   (`trusted_runtime_host.rs:6840`) and run `run_until_idle`
   (`trusted_runtime_host.rs:2317`). Assert: the outcome is committed; the
   committed state contains exactly the `link` edge (the program's law); the
   receipt entry's `scope` and `scope_hash` equal the synthetic scope of
   Decision 1 recomputed in the test from the invocation digest and root warp
   id; the posture is `Proposed`, `Derived`; its patch digest equals the
   committed patch's.
2. `a_fresh_host_recovers_the_committed_link_from_the_wal`: reopen the WAL in
   a new host and recover. Assert the recovered state root, commit id,
   receipt digest and outcome view equal test 1's, with the W8 admission hook
   installed and never called.
3. `a_refused_link_leaves_no_mutation_and_recovers_its_obstruction`: build the
   graph without the `fromId` node. Assert outcome obstructed, posture
   `Proposed`, `NotDerived`, bridge code 10 (`DanglingReference`), state root
   unchanged, and a fresh host recovers the same `EOACT004` bytes.
4. `a_stale_link_invocation_obstructs_basis_changed_without_evaluation`: as
   W6 with the `link` package, then recover in a fresh host and assert the
   same outcome view.

**warp-core** (`required-features` per the existing pattern).

| Id   | Planned test                                                                | Expected evidence                                                                                                                                                                                                                                                                                                                                                                   |
| ---- | --------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| W-D1 | fixed-only Tick                                                             | writes `EPRV0003`, receipt digest version 4, `:v1` rewrites and composition digests, and `EOACT003`, byte-identical to a golden captured on `main` (change detection)                                                                                                                                                                                                               |
| W-D2 | mixed Tick, fixed and bridge both applied                                   | `EPRV0004` with a `NotBridge` row and a bridge row; `:v2` digests equal the `:v2` recipe over the Tick's own members; recovers                                                                                                                                                                                                                                                      |
| W-D3 | bridge Tick with no applied bridge Action (bridge obstructs, fixed applies) | `:v2` recipes, `EPRV0004`, receipt v5 although only the fixed member applied                                                                                                                                                                                                                                                                                                        |
| W-D4 | mixed history                                                               | legacy Ticks before and after bridge Ticks recover each under its own recipe; an `EPRV0004` with no bridge entry and an `EPRV0003` holding a bridge Action are refused                                                                                                                                                                                                              |
| W-B1 | stale backlog                                                               | 70 stale bridge Actions and 1 fresh one on one head: each Tick decides at most 64; stale ones count against the limit; an all-obstruction Tick seals and advances the head; the fresh one is decided in the first Tick that selects it: committed if that Tick's parent is its basis, otherwise `BasisChanged` (0)                                                                  |
| W-B2 | 65 Actions from one basis                                                   | 65 bridge Actions with distinct ingress ids, pairwise independent complete footprints (distinct sources, so range keys do not conflict), patches of at most 2 operations so 64 fit the 128-operation limit, in a controlled canonical order: 64 committed in the first Tick, the 65th `BasisChanged` (0) in the next; a fresh host recovers both Ticks with identical outcome views |
| W-B3 | batch operation limit                                                       | a derived patch of 129 operations obstructs with `BudgetExceeded` (1), `Proposed`/`Derived`, nothing commits; one of exactly 128 commits                                                                                                                                                                                                                                            |
| W-B4 | addressing agreement                                                        | package P declares type T `content`; installing Q declaring T `mutable` is refused; a recovered history whose installation set violates it is refused                                                                                                                                                                                                                               |
| W-B5 | ceilings                                                                    | a package ceiling or delegated budget above `EFFECT_BUDGET_CEILING_V1` on any axis, and `max_allocated_bytes` above `EFFECT_ALLOCATION_CEILING_V1`, are refused at admission; a retained installation above a ceiling recovers and its new invocations are refused                                                                                                                  |
| W-B6 | failure-matrix rows                                                         | one fixture per row B through P, each asserting the row's posture, code, retained reads and costs, candidate evidence, and recovery result; row L uses a deriver mutated to mismatch and is labelled as such; rows J and P assert no outcome and a pending Action                                                                                                                   |
| W-B7 | tamper                                                                      | recovery refuses a tampered `EOACT004` posture, proposal identity, patch digest, `OutcomeRow`, decision coordinate, or `scope`, and a substituted patch of the same shape                                                                                                                                                                                                           |
| W-B8 | #819                                                                        | a two-head bridge Tick on a filesystem store refuses with `FilesystemAtomicBatchUnsupported` and leaves no mutation live and writes nothing to the log for that Tick (row P), so a reopening host recovers nothing of it                                                                                                                                                            |

CI runs the consumer with `--locked` as it does today (`ci.yml`, step
"downstream consumer of the public effect-package host"). Each new warp-core
target is scheduled with its features, as `scripts/check-feature-gated-tests.py`
requires. If component bytes change, the lowerer and verifier are re-promoted
from G4 candidates.

## What this design does not do

- It does not create an opaque patch authority. A program cannot submit a
  patch; it can only propose typed effects that Echo validates.
- It does not add application intrinsics, a rope primitive, or a
  general-purpose virtual machine.
- It does not decide the state-root definition, and it does not make
  admission cost independent of history size.
- It does not implement or imply Continuum transport, comparable-basis
  transport, replica import, or distributed settlement. It defines generic
  authored effects inside one Echo's existing admission, scheduling, WAL, and
  recovery architecture. That Echo can commit an Ambyte-authored proposal says
  nothing about whether a remote history can be imported; those are separate
  contracts with their own reviews.

## Required tests

Each behaviour below needs a test before the profile that implements it ships.
The first bridge profile must pass the witnesses named in
[What merging accepts](#what-merging-accepts) and every row its scope
exercises. The rows for dependency-scoped validity (Restored value, Scoped
preconditions, Origin resolution, Scoped conflict recovery, Scoped evidence
forms, `OriginOnly` recovery, Scoped basis change, Scoped evaluation
obstruction, Origin reachability) apply only to a later profile that
implements it. A row that pins an exact layout, code, or constant turns that
provisional detail into an obligation when its test lands.

| Property                        | Test                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Atomicity                       | A failure on the last effect of a multi-node proposal leaves the parent state root and patch unchanged.                                                                                                                                                                                                                                                                                          |
| Ensure identity                 | Identical existing node: no patch entry. Different existing node: `ContentIdentityConflict`.                                                                                                                                                                                                                                                                                                     |
| Partial occupancy               | A node record without its atom, or an atom without its record: `CreateNode` obstructs with `PreconditionMismatch` and `EnsureNode` with `ContentIdentityConflict`; neither overwrites the orphan slot.                                                                                                                                                                                           |
| Witnessed footprint             | A program that reads a slot outside its law obstructs, even if its writes are in bounds.                                                                                                                                                                                                                                                                                                         |
| Stale basis                     | A `ReplaceAtom` or `ReplaceEdge` whose expected value already disagrees with the value at its evaluation basis obstructs with `PreconditionMismatch`, posture `Proposed`, `NotDerived`, and no patch; when the value instead changed after the origin, a whole-frontier Action obstructs with `BasisChanged` before evaluation and a scoped one at the history check.                            |
| Budget                          | Exhausting steps or bytes obstructs with `BudgetExceeded` and `NoProposal`; a proposal whose patch alone exceeds the Action-batch operation limit obstructs with `BudgetExceeded`, posture `Proposed` with its digests, and no committed patch.                                                                                                                                                  |
| Effect charges                  | Each effect is charged one step and its fixed `write_bytes` (64 plus atom bytes for node and atom effects, 128 for edge effects) at emission; a budget one byte short of a proposal's total obstructs with `BudgetExceeded` and `NoProposal`.                                                                                                                                                    |
| Atom write bytes                | A proposal whose atom bytes exceed the delegated `write_bytes` obstructs with `BudgetExceeded` and `NoProposal`; a whole-frontier `BasisChanged` records zero consumed budget.                                                                                                                                                                                                                   |
| Validation read budget          | A `ReplaceAtom` of a stored atom larger than the remaining `read_bytes` obstructs with `BudgetExceeded`, posture `Proposed`, `NotDerived`, before hashing it; allocation beyond `edict_pure`'s `max_allocated_bytes` obstructs with `BudgetExceeded` and `NoProposal`.                                                                                                                           |
| Budget-stopped evidence         | A scoped proposal whose validation read exhausts the budget records `Compared` with that dependency, and every later one, as not compared; no value past the stop is hashed.                                                                                                                                                                                                                     |
| Determinism                     | Same package, invocation, and evaluation basis give byte-identical proposals, proposal identities, read-set and write-set digests, and derived patches, whether the Action is evaluated alone or beside other Actions. Receipts and composite patches are compared only for identical Tick contexts.                                                                                             |
| Canonical order                 | Emitting the same effects in different orders yields the same canonical `EffectProposal` bytes and proposal identity.                                                                                                                                                                                                                                                                            |
| Blob-independent order          | Two same-kind duplicate effects on one slot with different atoms produce the same canonical image and proposal identity whichever order they were emitted in.                                                                                                                                                                                                                                    |
| Encoding vectors                | Fixed byte vectors for every row, the proposal image, every set digest, a bridge table with each posture, validity, evidence, and outcome tag, and `EOACT004` reproduce the specified bytes, sizes, and receipt-v5 digests.                                                                                                                                                                      |
| In-place validation             | Each image validates and reads through a view without heap allocation; an image with nonzero padding, a nonzero unused field, an unsorted section, an out-of-bounds range, or loosely packed blob bytes is refused.                                                                                                                                                                              |
| No hot-path allocation          | With an allocation-counting allocator, a warmed-up Tick of bridge Actions performs zero heap allocations during evaluation, validation, derivation, and composition, and recovery of that Tick allocates nothing per Action.                                                                                                                                                                     |
| Arena independence              | The same Ticks decided on hosts with different initial arena capacities produce byte-identical receipts, WAL records, and state roots.                                                                                                                                                                                                                                                           |
| Scratch independence            | The same Ticks decided with a freshly allocated (cold) arena and with an arena reused after unrelated earlier Ticks (warm) produce byte-identical receipts, WAL records, retained evidence, and state roots.                                                                                                                                                                                     |
| Range-read entries              | An empty observed range encodes as a range entry with count zero, never as an absent outcome, and a nonempty range's entry matches the specified layout byte for byte.                                                                                                                                                                                                                           |
| Canonical slots                 | Differently expressed effects on one slot (`EnsureEdge` and `ReplaceEdge` of one edge id; `CreateNode` and `ReplaceAtom` of one node) obstruct with `DuplicateEffectTarget`.                                                                                                                                                                                                                     |
| Write set                       | The derived patch's actual footprint equals the write set, including the atom slots of created nodes and the range key of every created or retargeted edge, so a committed `EnsureEdge` and `ReplaceEdge` pass the footprint check.                                                                                                                                                              |
| Identity law                    | A proposed node or edge id that does not match the package's identity law obstructs with `IdentityLawViolation`, posture `Proposed`, `NotDerived`, and recovery reproduces it.                                                                                                                                                                                                                   |
| Node resolution                 | A `ReplaceAtom` of a node absent at the evaluation basis obstructs at step 2 with `NodeMissing`, posture `Proposed`, `NotDerived`.                                                                                                                                                                                                                                                               |
| Content address                 | Under `ContentAddressV1`, a node id equal to the specified BLAKE3 over its type, atom, and the edges its creating proposal's `EnsureEdge` effects give it, and an edge id over its endpoints and type, pass; any other id obstructs with `IdentityLawViolation`; fixed vectors pin both derivations.                                                                                             |
| Addressing by type              | A `ReplaceAtom` of a node whose type the schema marks content-addressed, or an `EnsureNode` of a mutable type, obstructs with `IdentityLawViolation`; a `ReplaceAtom` of a mutable-type node commits.                                                                                                                                                                                            |
| Edge addressing                 | An edge from a mutable node keeps its slot id when a `ReplaceEdge` retargets it; a creating `EnsureEdge` from an existing content node, a `CreateNode` of a content type, and a `ReplaceEdge` of an edge from a content node each obstruct with `IdentityLawViolation`.                                                                                                                          |
| Unreachable warp                | An effect naming a key in a missing warp, or in a warp no valid portal chain reaches, obstructs with `UnreachableWarp`, posture `Proposed`, `NotDerived`.                                                                                                                                                                                                                                        |
| Origin reachability             | A scoped Action naming a warp unreachable at its origin obstructs with `UnreachableWarp` even when an intervening Tick created the portal that reaches it.                                                                                                                                                                                                                                       |
| Portal permission and cost      | At validation step 1, an effect in a descended warp whose chain crosses a portal owned by a type outside `portal_owner_types` obstructs with `FootprintLawViolation`, and a chain whose crossings exceed the remaining budget obstructs with `BudgetExceeded`.                                                                                                                                   |
| Schema                          | An effect whose node type, atom `type_id`, or edge type the package's schema does not admit obstructs with `SchemaViolation`, posture `Proposed`, `NotDerived`, and recovery reproduces it.                                                                                                                                                                                                      |
| Resolved schema                 | A `ReplaceEdge` whose basis edge type the schema does not admit, or a `ReplaceAtom` whose owner node type does not admit the new atom type, obstructs with `SchemaViolation` after its record is read and charged.                                                                                                                                                                               |
| Endpoint types                  | A creating `EnsureEdge` or a `ReplaceEdge` whose source or target node type the schema does not admit for that edge type obstructs with `SchemaViolation`, after its endpoint records are read and charged.                                                                                                                                                                                      |
| Validation order                | A proposal that breaks several rules (for example a duplicate target, an unadmitted type, and a missing endpoint) records the obstruction of the earliest step in the validation order, live and on recovery.                                                                                                                                                                                    |
| Conflict before batch limit     | A candidate that both overlaps an earlier accepted Action and would exceed the batch operation limit records `RejectedFootprintConflict`, as today's scheduler does.                                                                                                                                                                                                                             |
| Footprint stages                | A target outside the footprint law obstructs with `FootprintLawViolation` and `NotDerived`, and so does a `ReplaceEdge` whose basis edge's range key lies outside the law; a derived patch whose footprint differs from the write set obstructs with `FootprintMismatch` and `Derived`.                                                                                                          |
| Resolved footprint              | A `ReplaceEdge` whose resolved source node lies outside the footprint law obstructs with `FootprintLawViolation`.                                                                                                                                                                                                                                                                                |
| Restored value (ABA)            | A dependency written A to B and back to A between origin and commit parent is found through the written-slot set and obstructs with `BasisChanged`, including when the intervening patch under-declared its `out_slots`; with one replay patch in the interval missing, the Action obstructs before evaluation as a whole-frontier `BasisChanged`, posture `NoProposal`, with an empty read set. |
| Scoped preconditions            | A dependency-scoped Action whose `ReplaceAtom` expected value changed and was restored between its origin and the commit parent obstructs with `BasisChanged`, though the program never read it.                                                                                                                                                                                                 |
| Origin resolution               | A scoped `ReplaceAtom` whose program never read its node, and whose node is deleted and recreated between origin and commit parent with the same atom, obstructs with `BasisChanged`, because resolution at the origin recorded the node record as a dependency.                                                                                                                                 |
| Scoped conflict recovery        | A scoped Action rejected because an earlier Action in its Tick replaced a value it expects recovers as `RejectedFootprintConflict`, not `PreconditionMismatch`.                                                                                                                                                                                                                                  |
| Scoped evidence forms           | An evaluation obstruction records `OriginOnly`, a dependency-scoped `BasisChanged` records `HistoryChanged` with no compared values, and every other scoped outcome records `Compared` over commit-parent values; none is compared at a validation position that includes an earlier overlapping write.                                                                                          |
| OriginOnly recovery             | A scoped proposal that fails reachability or resolution is recovered by replaying only that failure, with no dependency set rebuilt.                                                                                                                                                                                                                                                             |
| Resolution failure evidence     | A scoped `ReplaceAtom` whose node is missing at its origin records `OriginOnly` with `NodeMissing`; recovery reproduces it without running the history check.                                                                                                                                                                                                                                    |
| Retry basis                     | A new submission selected after the head advanced is evaluated at its recorded basis, not at the selection-time state.                                                                                                                                                                                                                                                                           |
| Receipt digest v5               | A version-5 receipt digest begins with the little-endian `u16` `5` and changes when any bridge field changes, including the validation position, a dependency's comparison mode, or a compared value; version-4 receipt identities are unchanged.                                                                                                                                                |
| Proposal binding                | For every `Proposed` outcome class in the recovery matrix, including rejected ones, altering one recorded effect-derived digest or the proposal identity refuses the history.                                                                                                                                                                                                                    |
| No-proposal evidence            | An evaluation that obstructs before proposing records `NoProposal` with its read-set digest and no proposal, write-set, or patch digest.                                                                                                                                                                                                                                                         |
| Recovery                        | Crash before and after the decided-Tick WAL record; fresh-host recovery reproduces the same state root and receipts.                                                                                                                                                                                                                                                                             |
| Recovered outcomes              | A fresh engine recovering a history that holds a committed bridge Action, an obstructed one, and a `RejectedFootprintConflict` reproduces each recorded outcome, receipt, and state root by verification, and records no new admission decision for any of them.                                                                                                                                 |
| Composition                     | Two Actions with independent witnessed footprints (neither writes a slot the other reads or writes) commit in one Tick. A write/write overlap obstructs the later one, and so does a write/read overlap: A reads X and writes Y, B writes X and Z.                                                                                                                                               |
| Shared structure                | Two Actions that `Ensure` the same node already present in the basis both commit in one Tick.                                                                                                                                                                                                                                                                                                    |
| Same-Tick identical create      | Two Actions that both `Ensure` the same node absent at the commit parent: the later obstructs with `RejectedFootprintConflict` instead of reading the earlier one's write.                                                                                                                                                                                                                       |
| Referential integrity           | An edge to a node neither in the basis nor created by the proposal obstructs with `DanglingReference`; a pre-existing dangling edge elsewhere in the basis does not obstruct an unrelated proposal.                                                                                                                                                                                              |
| Portal chain                    | An effect in a descended warp records every portal on its root-to-target chain as a footprint and dependency entry, never as a witnessed read; a co-scheduled portal retarget conflicts with it, and a portal changed and restored between origin and commit parent obstructs a scoped Action with `BasisChanged`.                                                                               |
| Visibility                      | No published coordinate shows a retargeted head without every node and edge the proposal introduced; pre-existing structure the head reaches is not validated.                                                                                                                                                                                                                                   |
| Witnessed reads                 | The receipt's read set equals the slots the view resolved, including for a program that reads and then obstructs.                                                                                                                                                                                                                                                                                |
| Negative reads                  | An Action that observed a node, atom, or edge set absent obstructs when a co-scheduled Action creates it, including a fresh edge of the observed source and type with a new edge id when the observed set was empty (outgoing-edge range key).                                                                                                                                                   |
| Range metering                  | A range read over a node with more edges than the law's maximum, or than the remaining budget covers, obstructs with `BudgetExceeded` and `NoProposal` before copying any edge; an admissible range charges one step and 64 read bytes per edge.                                                                                                                                                 |
| Absent probes                   | A read that finds nothing records the type it named in `read_type`; a probe for a type outside the law's read permissions obstructs evaluation at once with `FootprintLawViolation`, `NoProposal`, and recovery reproduces the decision from the read set alone.                                                                                                                                 |
| Edge-read basis                 | An Action whose package's footprint law admits a range read commits only onto its exact evaluation basis, including when this invocation reads no edge.                                                                                                                                                                                                                                          |
| Exact parent                    | In the first bridge profile, an Action whose evaluation basis is not the commit parent obstructs with whole-frontier `BasisChanged`, posture `NoProposal`, before evaluation; it adds no patch entry and changes no state root, live or on recovery.                                                                                                                                             |
| Final outcomes                  | A rejected Action's outcome, receipt, and attribution are unchanged after a later submission of the same edit succeeds.                                                                                                                                                                                                                                                                          |
| Duplicate resubmission          | Resubmitting a decided Action's identical content returns `Duplicate` with the original outcome and commits no Tick.                                                                                                                                                                                                                                                                             |
| Attribution                     | Every Action in a bridge Tick appears once in the attribution section, mapped to its own receipt entry.                                                                                                                                                                                                                                                                                          |
| One effect per slot             | Two effects on one slot (two `ReplaceAtom`, or `EnsureNode` plus `ReplaceAtom` of the same node) obstruct with `DuplicateEffectTarget`, posture `Proposed`, `NotDerived`.                                                                                                                                                                                                                        |
| Scoped basis change             | A dependency-scoped Action evaluated at its origin obstructs with `BasisChanged`, posture `Proposed` with `NotDerived`, and keeps its proposal, read set, and changed dependency when a dependency changed, even if its proposal would also fail validation; an unchanged dependency set lets it commit.                                                                                         |
| Scoped evaluation obstruction   | A dependency-scoped Action whose evaluation exhausts its budget, or fails an authored guard, keeps that obstruction with `NoProposal` even when one of its reads changed after the origin; recovery reproduces it.                                                                                                                                                                               |
| Receipt format                  | `EPRV0003` records recover byte for byte through the unchanged decoder; a Tick containing a bridge Action is written as `EPRV0004`, with its fixed-profile Actions as all-zero `NotBridge` rows; a Tick of fixed-profile Actions alone stays `EPRV0003` and receipt digest version 4; a history mixing both formats recovers.                                                                    |
| Package format                  | A source-compiled package encodes as `echo.operation-package/v1` with an effect program, a closure without lawpack keys, and no `obstruction_coordinate`; a fixed-profile package keeps its bytes and identities exactly and requires its obstruction coordinate.                                                                                                                                |
| Lawpack by program              | An effect package whose closure carries `lawpack_coordinate` or `lawpack_identity`, or a fixed-profile package whose closure lacks them, is refused at admission.                                                                                                                                                                                                                                |
| Invocation kind                 | An effect invocation (`kind` `edict-effect-program/v1`) is admitted only for an effect-program package, and a fixed invocation only for its own fixed profile.                                                                                                                                                                                                                                   |
| Input bounds                    | An effect invocation whose `application_input_bytes` is not canonical CBOR, or is longer than `max_input_bytes`, is refused at admission; a well-formed one of the wrong shape obstructs evaluation with `InputRejected`.                                                                                                                                                                        |
| Outcome record                  | A bridge obstruction, including an authored one such as `BasisNotCanonical`, is retained as `EOACT004` with the same coordinate as its receipt; fixed-profile Actions still write `EOACT003`, and mixed histories recover.                                                                                                                                                                       |
| Pending recovery                | An Action lost with its Tick before the WAL record is recovered as the same submission, not a new one.                                                                                                                                                                                                                                                                                           |
| Ensure resolution               | An `EnsureNode` whose identical target already exists is a read, not a write, and the footprint law checks the write set without it; its target read is charged at step 2.                                                                                                                                                                                                                       |
| Absent endpoint history         | An Action whose package admits edge writes keeps the whole-frontier rule, so an endpoint absent at its evaluation basis and created by a later Tick never lets it commit onto that later basis; it obstructs with whole-frontier `BasisChanged`.                                                                                                                                                 |
| Bridge result                   | A committed bridge Action's exact result bytes are retained in `EPRV0004` and `EOACT004` and bound by `result_identity`; recovery refuses re-evaluated bytes that differ.                                                                                                                                                                                                                        |
| Absent probe row                | An absent `ReadRow` carries its expected type in `read_type` and a zero `subject`, and the image validator accepts it.                                                                                                                                                                                                                                                                           |
| Set encoding                    | A footprint law or schema with an unsorted or duplicated set is refused at admission; two packages declaring the same sets have identical bytes.                                                                                                                                                                                                                                                 |
| Portal owner dependency         | A delayed scoped Action whose portal owner's node type changed in an intervening Tick obstructs with `BasisChanged`; the owner read is charged at step 1.                                                                                                                                                                                                                                        |
| Existing edge identity          | A `ReplaceEdge` of a basis edge whose id is not its slot id under `ContentAddressV1` obstructs with `IdentityLawViolation`.                                                                                                                                                                                                                                                                      |
| Unreachable records             | A keyed read of a record that a prior Tick made unreachable resolves identically live and after recovery, because the record stays until a patch deletes it.                                                                                                                                                                                                                                     |
| Alpha slot dependency           | A scoped `ReplaceAtom` whose owner node record changed in an intervening Tick, with its atom unchanged, obstructs with `BasisChanged` through the resolved node-record dependency.                                                                                                                                                                                                               |
| Absent atom probe               | An absent atom read records its expected atom `type_id`; a probe for a type outside `atom_types` obstructs evaluation at once with `FootprintLawViolation`, `NoProposal`, before the program sees the result.                                                                                                                                                                                    |
| Content-node adoption           | An `EnsureNode` of an existing content node is adopted only when that node's record, atom, and outgoing edges recompute to its id; a node stored under another id obstructs with `IdentityLawViolation`.                                                                                                                                                                                         |
| Schema shape                    | A footprint law or schema with an unknown, missing, or reordered key, or a node-type entry of any other shape, is refused at admission.                                                                                                                                                                                                                                                          |
| Descended read reachability     | A scoped Action that only reads a descended warp records that warp's portals and owners as dependencies, enforces `portal_owner_types`, and obstructs with `BasisChanged` when an intervening Tick changes them.                                                                                                                                                                                 |
| Undeclared range read           | A range read of an edge type outside `range_edge_types` obstructs evaluation with `FootprintLawViolation`, posture `NoProposal`, before reading anything.                                                                                                                                                                                                                                        |
| Range inspection metering       | A range read over a bucket of many edges of other types is charged for every edge in the bucket and obstructs when the bucket length exceeds `max_range_edges`, even when no edge matches.                                                                                                                                                                                                       |
| Existing edge source            | An identical `EnsureEdge` whose source exists reads and charges the source record, and the edge id is recomputed under the rule its type selects.                                                                                                                                                                                                                                                |
| One format                      | A package, program, invocation, or installation map with any schema string other than the current `v1` one is refused; there is no second decoder.                                                                                                                                                                                                                                               |
| Topology eligibility            | An Action whose package's law admits an edge write or a content-node write commits only onto its exact evaluation basis, including when this invocation writes only atoms.                                                                                                                                                                                                                       |
| Mutable-source alias            | A creating `EnsureEdge` or a `ReplaceEdge` from a mutable source that already has another edge of the same type, under any id, obstructs with `IdentityLawViolation`.                                                                                                                                                                                                                            |
| Beta portal                     | An effect or read reached only through an edge-owned portal obstructs at step 1 with `FootprintLawViolation`.                                                                                                                                                                                                                                                                                    |
| Program map                     | An effect program map whose `schema` is not `echo.operation-program/v1` or whose `kind` is not `edict-effect-program/v1`, that has any other key, or whose profile identities differ from the package's, is refused at admission.                                                                                                                                                                |
| Dangling source                 | A creating `EnsureEdge` whose source exists neither at the basis nor in the proposal skips the identity law and obstructs at step 8 with `DanglingReference`.                                                                                                                                                                                                                                    |
| Graph schema binding            | An effect package whose closure names the application's own schema declaration is admitted with a different `graph_schema`; changing `graph_schema` changes the program identity.                                                                                                                                                                                                                |
| Output type                     | A committed result's `result_identity` hashes the program's `output_type`; a program map without `output_type` is refused at admission.                                                                                                                                                                                                                                                          |
| Footprint contract              | An effect package whose `footprint_contract_identity` is not BLAKE3 over `echo:operation-footprint-law:v1\0` and its `footprint_law` bytes is refused at admission.                                                                                                                                                                                                                              |
| Authored obstruction            | An authored obstruction's `authored_id` follows the specified recipe from its code and canonical detail, and recovery re-derives the same identity.                                                                                                                                                                                                                                              |
| Candidate and composite patches | In a Tick with two accepted bridge Actions, each row's `patch_digest` is its own candidate patch, and the replay patch is their batch composition; recovery verifies both.                                                                                                                                                                                                                       |
| Bridge decision coordinate      | Every `EOACT004` variant carries the 152-byte decision coordinate, and recovery refuses one that does not name the sealed Tick and member index of its receipt entry.                                                                                                                                                                                                                            |
| Footprint maxima                | `max_reads` counts read-set rows, one per slot, or one per named type for an absent slot probed under several types, so two typed probes of one absent slot exceed `max_reads = 1`; `max_writes` counts distinct resolved write slots after Ensure resolution, so an identical `EnsureNode` adds no write; one range read is one row.                                                            |
| Effect profiles                 | An effect package whose `target_profile_identity` or `application_basis_schema_identity` is not the specified profile digest is refused at admission.                                                                                                                                                                                                                                            |
| Effect basis binding            | An effect invocation whose `application_basis_value_identity` is not the digest of its own `application_input_bytes` is refused at admission.                                                                                                                                                                                                                                                    |
| Outcome row projection          | An `EOACT004` record whose `OutcomeRow` differs from the projection of its receipt-bound `BridgeEntryRow` is refused by recovery.                                                                                                                                                                                                                                                                |
| Allocation ceiling              | An effect program map without `max_allocated_bytes` is refused; evaluation is bounded by that declaration alone, never by a host's own ceiling.                                                                                                                                                                                                                                                  |
| Inherited identities            | An effect package whose input, result, obstruction, interpretation, or evaluation-basis identity differs from its specified profile digest is refused at admission.                                                                                                                                                                                                                              |
| Evaluation read charges         | Node, absent, and atom reads charge one step and 64 `read_bytes`, plus the atom length when present; a read the budget cannot cover obstructs before reading, uncharged.                                                                                                                                                                                                                         |
| Read types                      | A present read is authorized by the record's actual type in `read_type`, an absent one by the type it named; recovery reproduces both decisions from the read set.                                                                                                                                                                                                                               |
| Orphan bucket                   | Creating a node whose id already has an outgoing bucket left by a non-bridge writer obstructs with `PreconditionMismatch`; a law admitting node creation keeps the whole-frontier rule.                                                                                                                                                                                                          |
| Supported profiles              | An effect program and package that agree on any interpreter or intrinsic profile other than the specified effect profiles are refused at admission.                                                                                                                                                                                                                                              |
| Id-keyed maps                   | A graph schema whose `node_types` or `edge_types` keys are out of bytewise order, or repeat an id, is refused at admission.                                                                                                                                                                                                                                                                      |
| Repeated absent reads           | Reading one absent slot under a permitted and a forbidden type yields two rows and `FootprintLawViolation`; reading it twice under one type yields one row.                                                                                                                                                                                                                                      |
| Installation record             | A retained installation of any program kind uses schema `echo.operation-installation/v1` and recovers through the one package decoder; a record with any other schema is refused.                                                                                                                                                                                                                |
| Bucket scan charge              | A bucket scan charges one step and 128 `read_bytes` per edge for the whole bucket before inspecting any; a scan the budget cannot cover obstructs uncharged.                                                                                                                                                                                                                                     |
| Bridge scope                    | A bridge Action's receipt entry has the synthetic scope (root warp, invocation identity) and its `scope_hash`; recovery recomputes both from the retained invocation.                                                                                                                                                                                                                            |
| Batch digests                   | A Tick's rewrites and composition digests hash each member after its one-byte member kind, so a fixed and a bridge member never alias, and recovery reproduces them.                                                                                                                                                                                                                             |
| Evaluation-only proposal cost   | The same evaluation at the same origin has the same proposal identity whether validation stops at the history check or runs to the end.                                                                                                                                                                                                                                                          |
| Allocation ceiling profile      | A program declaring more than `EFFECT_ALLOCATION_CEILING_V1` is refused at admission; a host that cannot provide the declared bytes fails the Tick as a host fault, never obstructing the Action.                                                                                                                                                                                                |
| Range-type refusal recovery     | An evaluation-time `FootprintLawViolation` for an undeclared range type recovers as `NoProposal` by re-evaluation, with the same read set.                                                                                                                                                                                                                                                       |
| Portal atom read                | An atom read of a slot holding a portal records outcome `portal`, the owner's node type as `read_type`, and the portal's digest; it is refused unless that type is in `portal_owner_types`, decided from the row alone.                                                                                                                                                                          |
| Inherited ceilings              | An effect program declaring `max_input_bytes` or `max_result_bytes` above 65,536 is refused at admission; a longer result obstructs with `BudgetExceeded`, `NoProposal`.                                                                                                                                                                                                                         |
| No result projection            | An effect package carrying `application_result_projection` is refused at admission.                                                                                                                                                                                                                                                                                                              |
| Reads authorized before use     | A program that reads a node outside its law, then fails an authored guard or exhausts its budget, obstructs with `FootprintLawViolation` at that read; the forbidden value never reaches its obstruction or `authored_id`.                                                                                                                                                                       |
| Result capacity                 | A program with a small `max_allocated_bytes` returning input bytes up to `max_result_bytes` fits the pre-sized arena; evaluation never grows it.                                                                                                                                                                                                                                                 |
| Read reachability               | A read through an unreachable warp, or a chain with a forbidden portal owner, obstructs evaluation at that read with `UnreachableWarp` or `FootprintLawViolation`, `NoProposal`, before the value is visible.                                                                                                                                                                                    |
| Content hash charge             | Adopting an existing content node charges its atom hash at step 2; a budget that cannot cover it obstructs there, before the identity law runs.                                                                                                                                                                                                                                                  |
| Effect minimum budget           | An effect package ceiling or delegated budget below one step is refused at admission; any budget of at least one step is admitted, and shortfalls are `BudgetExceeded` at evaluation.                                                                                                                                                                                                            |
| Unreachable read recovery       | A read through an unreachable warp recovers as an evaluation-time `UnreachableWarp`, `NoProposal`, by re-evaluation at the origin with the same read set.                                                                                                                                                                                                                                        |
| Footprint law ceilings          | A footprint law with `max_reads` above 4,096, `max_writes` above 256, or `max_range_edges` above 65,536 is refused at admission with `effect-program.footprint-law.max-reads`, `.max-writes` or `.max-range-edges`; the provider lowerer and verifier refuse the same law with the same code. The arena is sized from the maxima clamped by the delegated budget.                                |
| ReplaceAtom over a portal       | A `ReplaceAtom` whose alpha slot holds a portal obstructs with `PreconditionMismatch` before derivation, even when its expected digest names the portal.                                                                                                                                                                                                                                         |
| Output type coordinate          | An effect program whose `output_type` is empty or longer than 1,024 bytes is refused at admission.                                                                                                                                                                                                                                                                                               |
| Effect budget ceilings          | A package ceiling or delegated budget above `EFFECT_BUDGET_CEILING_V1` is refused at admission; a program emitting a 1,025th effect, even an identical `Ensure`, obstructs with `BudgetExceeded`, `NoProposal`.                                                                                                                                                                                  |
| Chain charged once              | A read whose portal chain the view resolved and charged is not charged again at step 1; a budget covering one traversal suffices.                                                                                                                                                                                                                                                                |
| Implied-read permissions        | A `ReplaceAtom` whose owner's node type is in `read_node_types` but not `write_node_types` passes the footprint law; one whose owner type is in neither obstructs with `FootprintLawViolation`.                                                                                                                                                                                                  |
| Content-scan permissions        | Adopting an existing content node whose bucket holds an edge type outside `write_edge_types` and `range_edge_types` obstructs with `FootprintLawViolation`.                                                                                                                                                                                                                                      |
| Content mismatch first          | An `EnsureNode` of an existing content node whose atom differs from the proposal's obstructs at step 2 with `ContentIdentityConflict`, never `IdentityLawViolation`.                                                                                                                                                                                                                             |
| ReplaceAtom current atom        | A `ReplaceAtom` whose current atom type is outside `atom_types` obstructs at step 7 with `FootprintLawViolation`; its alpha value is read and charged at step 2.                                                                                                                                                                                                                                 |

## Open questions

- How `edict_read` exposes outgoing edges by type to Ambyte source, and how a
  bounded closure read guided by a pure Ambyte selector is expressed and
  budgeted. The metering of a single range read is defined above.
- Whether proposals larger than the Action-batch operation limit should ever
  be committable. This design says no: such a proposal is still representable
  as evidence (`BudgetExceeded`, posture `Proposed` with a `Derived` patch, as
  [Basis, budget, retries](#basis-budget-retries) states), but it never
  commits and is never split across Ticks.
- When a later bridge profile should adopt dependency-scoped validity. It is
  deferred for the first profile; adopting it needs its own executable
  evidence, at least the restored-value (ABA) and scoped-precondition
  witnesses, and must leave the first profile's recorded outcomes verifiable.
- Which reclamation mechanism, if any, should change what a keyed read of an
  unreachable record observes. Until one ships as an explicit, versioned
  semantic change, unreachable records stay readable by key.
