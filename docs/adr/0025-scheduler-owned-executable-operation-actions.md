<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# ADR 0025: Scheduler-Owned Executable-Operation Actions

- **Status:** Partially superseded
- **Date:** 2026-07-24
- **Amends:** ADR 0023
- **Superseded in part by:** the [Action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks)
  decision of 2026-10-14 (#837), for the shared parent basis of Actions in one
  Tick
- **Superseded in part by:**
  [Authored Operation Effects](../architecture/authored-operation-effects.md),
  effective when [flyingrobots/echo#889](https://github.com/flyingrobots/echo/pull/889)
  merges to `main`, for bridge Actions only: the prepared candidate returned
  on success and the lawpack qualification of an evaluation obstruction,
  marked where it appears. The merge accepts this as architecture; the detailed
  bridge contract stays provisional until executable evidence, per
  [What merging accepts](../architecture/authored-operation-effects.md#what-merging-accepts)
- **Superseded in part by:** [Scheduler time and causal time, section 13](../architecture/scheduler-and-causal-time.md#13-the-owners-decisions), decided by the owner on 2026-12-23, for the choice between the two categories and for when the global coordinate advances, marked where it appears, and by [WAL v2, decisions 17 and 18](../architecture/wal-v2-rfc.md#11-the-owners-decisions) for what a restart does with a pending Action, marked in the decision and in the acceptance. The code still follows the text below until [flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206), [flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831) and [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837) are merged

## Context

ADR 0023 introduced Echo-interpreted executable-operation packages so
application semantics no longer need a native callback. Its first runtime
crossing nevertheless exposes a second execution lifecycle:

```text
admit invocation
prepare privately
commit prepared operation directly
```

That crossing proved exact package resolution, bounded private evaluation,
typed obstruction, patch validation, and durable recovery. It is not the
permanent application route. Echo's public write lifecycle is an `Action`
accepted into causal ingress, selected by the scheduler, and decided as part of
one atomic `Tick`.

Keeping direct operation commit as a peer lifecycle would let application or
host-adapter code choose when evaluation runs, bypass normal Lane/head
selection, and publish a singleton consequence outside the scheduler's
multi-Action decision. That would preserve the same callback-shaped authority
problem Edict was introduced to remove, merely behind a different artifact.

The current scheduler and WAL also assume different cardinalities:

- one head commit may decide several ingress envelopes;
- `TrustedRuntimeHost::tick_once` writes one scheduler-WAL transaction per
  receipt correlation;
- the filesystem WAL rejects more than one such transaction because the group
  would not be failure-atomic.

One Tick must be one durable transaction, regardless of its Action count.

## Decision

### Executable operations enter through canonical Actions

Echo reserves one stable `IntentKind` for executable-operation Actions. Its
payload is exactly one canonical `EchoOperationInvocationV1`; package meaning
is never copied into the envelope and no native callback is attached.

Application-facing code may only submit that envelope through the ordinary
submission boundary. An acknowledgement means the canonical Action and its
acceptance evidence have committed to the WAL. It does not mean the Action has
executed.

The runtime owner configures invocation-admission policy. After acceptance,
Echo resolves the exact installed package, issues ticketed runtime ingress, and
places the Action in the normal target head inbox. A restart reconstructs the
accepted pending Action from retained submission material; admission and
staging are deterministic and repeatable.

> **Superseded in part (2026-12-23), not implemented yet:** by [WAL v2, decisions 17 and 18](../architecture/wal-v2-rfc.md#11-the-owners-decisions). The owner's amendment:
>
> > Accepted pre-Tick Actions survive restart as pending work whenever their unsettled status can be established. Otherwise, their identity and evidence survive as unresolved work.
>
> It holds for the log of today as well. What can establish the unsettled status after a restart is [the certificate of a normal shutdown](../architecture/shutdown-certificate.md), [flyingrobots/echo#1844](https://github.com/flyingrobots/echo/issues/1844). The code changes with [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837). Until then a restarted host decides every such Action as described here.

### The scheduler owns evaluation

Only scheduler Tick construction invokes the private bounded evaluator for an
Action. The evaluator remains private and pure with respect to the parent
worldline:

- success returns one complete prepared candidate;
- obstruction returns the package-declared, lawpack-qualified typed coordinate
  and no parent-visible operations;
- neither result mutates the parent state.

> **Superseded in part,** effective when flyingrobots/echo#889 merges: for
> bridge Actions, whose program is compiled from Edict source and binds no
> lawpack resource, an obstruction is qualified by the admitted package and
> installed-operation identities instead of a lawpack, and success returns an
> `EffectProposal` rather than a prepared candidate, as
> [Authored Operation Effects](../architecture/authored-operation-effects.md)
> defines. The original text is preserved and still governs every other
> Action. The merge accepts this replacement as architecture. The detailed
> bridge contract stays provisional until executable evidence fixes it, as
> [What merging accepts](../architecture/authored-operation-effects.md#what-merging-accepts)
> states, and no bridge Action exists until the first bridge profile ships.

The direct `prepare_echo_operation_v1` and
`commit_prepared_echo_operation_v1` methods remain publicly reachable on
`TrustedRuntimeHost` as explicitly transitional, documentation-hidden
compatibility/test seams. `TrustedRuntimeApp` does not expose them, but that
application-facing type boundary is not a claim that Rust visibility prevents
every downstream host owner from calling the methods. They are not the
application architecture. Their migration and removal are tracked by
[issue #689](https://github.com/flyingrobots/echo/issues/689).

### Legacy and executable ingress never share an evaluator batch

> **Superseded in part (2026-12-23):** by [Scheduler time and causal time, section 13](../architecture/scheduler-and-causal-time.md#13-the-owners-decisions).
>
> - "The durable global coordinate advances once per scheduler pass": decision 1 there. It does not advance on a pass that records nothing, and when a whole pass records nothing, a head whose Actions were all void takes a second turn with the other category. In force since [flyingrobots/echo#1206](https://github.com/flyingrobots/echo/issues/1206).
> - The choice by parity, and that a head serves one category in each pass: decision 3 there. With WAL v2 every round serves both, Actions first, with bounded work for each. Not implemented yet: the code changes with [flyingrobots/echo#1831](https://github.com/flyingrobots/echo/issues/1831).
> - The claim that the choice "remains stable across restart" was found to be wrong for passes that recorded nothing (section 2 there). It holds since flyingrobots/echo#1206, except for work that a restarted host has not staged again.
>
> Until flyingrobots/echo#1831 is merged, the code chooses by parity as described here. The rule in the heading stays: the two categories never share an evaluator batch.

Provider/native ingress and executable-operation Actions are different
execution categories. A head inbox may contain both while migrations are in
flight, but one Tick candidate batch is homogeneous.

When both categories are pending, the exact parent global-Tick parity selects
the category: an even scheduler round selects executable Actions and an odd
round selects provider/native ingress. When only one category is pending, that
category proceeds immediately. Entries remain canonically ordered by ingress
identity inside the selected category and existing inbox budgets still apply.
The durable global coordinate advances once per scheduler pass, so every head
alternates even when several heads advance one shared worldline. This choice
prevents caller-controlled hashes from starving one evaluator category, remains
stable across restart, and makes it impossible for an executable Action to fall
through to a native callback engine.

### One exact parent basis, per-Action application propositions

> **Superseded in part (2026-10-14, #837):** Actions in one Tick still share
> one commit parent, but an Action that meets the conditions of
> [Action validity across ticks](../topics/GeneratedRules.md#action-validity-across-ticks)
> keeps its own earlier origin basis; its worldline tick, global-tick
> predecessor, state root and commit identity may differ from the parent's. The
> original text is preserved and still governs every other case.

Actions selected into one Tick share the exact Echo parent coordinate:

- writer head;
- worldline tick;
- committing global-tick predecessor;
- state root;
- parent commit identity.

Each Action retains its own application-basis proposition. Two independent
Actions over different domain values therefore need not have byte-identical
complete `EchoOperationEvaluationBasisV1` values. This amends ADR 0023's
informal statement that composed preparations share identical complete basis
bytes: they share the runtime parent fields, while the separately typed
application proposition remains candidate-specific.

### Compiler-owned typed results are evaluation evidence

An executable-operation package may bind one exact compiler-emitted
application-result projection. The projected invocation retains the exact
canonical application input required by that projection. Echo validates both
bindings during admission, but it does not author the result schema or
reconstruct application meaning in native code.

The v1 admission profile caps the retained canonical application input at
65,536 bytes and the compiler-declared maximum result size at 65,536 bytes.
These fixed ceilings apply before scheduler evaluation: both independent
provider components reject a declared result ceiling above Echo's runtime
maximum. Runtime evaluation then computes the produced canonical output length
against that admitted bound before it clones or assembles the projected value.
The projection artifact, expression-node count, path depth, and text segments
retain their separate structural bounds. Configuration-derived node-key and
replacement field names become projection path segments and must satisfy the
same 1,024-byte text bound before package construction.

During private Tick construction, the scheduler evaluates the installed
projection over that admitted input. A successful applied Action retains:

- the projection artifact identity;
- the compiler-declared output type coordinate;
- the exact canonical result bytes; and
- a domain-separated result identity over those propositions.

The same evidence is carried by the typed Action outcome, committed Receipt,
and scheduler WAL transaction. Recovery re-evaluates the installed projection
over the exact application input retained by the original invocation and
requires byte-for-byte equality with the retained typed result before
publishing the recovered outcome or Receipt. An obstruction carries no
application result and no state mutation. Replay consumes the retained bytes;
no native callback or application-specific result reconstruction participates.

### Tick construction is atomic

Prepared candidates are considered in canonical Action order. The scheduler
reserves their actual footprints against already accepted candidates:

- independent candidates are applied to a private successor state;
- footprint conflicts produce a rejected Action outcome naming earlier
  applied blockers;
- evaluator obstructions produce a typed obstructed Action outcome with no
  blockers and no mutation.

All accepted candidate operations are canonicalized into one
`WarpTickPatchV1`. Tick construction produces one snapshot, one Tick receipt
with one entry per Action, one provenance entry, and one worldline frontier
advance. Failure while evaluating, composing, applying, or validating discards
the private successor in full.

The generic Tick receipt classifies scheduler disposition. A separate typed
executable-Action outcome binds the exact invocation, preparation or
obstruction and Tick identity. Applied Actions additionally bind their
committed patch member; obstruction and footprint-conflict outcomes explicitly
carry no committed consequence. Application semantics are not inferred from a
generic receipt label. Rejected outcomes retain the deciding writer head,
worldline and global Tick coordinates, commit and Tick-receipt identities, and
their canonical member index, so their evidence is interpretable without a
separate correlation lookup.

### One Tick is one WAL transaction

A scheduler Tick WAL transaction contains, in canonical Action order:

```text
TickReceiptRecorded
ReceiptCorrelationRecorded + ActionOutcomeRecorded
... one correlation/outcome pair per Action ...
RuntimeStateDeltaRecorded
```

The single batched Tick receipt record retains every per-Action scheduler
decision and exact causal receipt coordinate. Each following correlation and
typed outcome names its corresponding Action. The state delta appears exactly
once because the Tick has exactly one atomic state consequence.

The WAL transaction is committed before the live runtime, frontier, provenance,
Action outcomes, or receipts are published. On append failure, live state is
restored to the accepted-pending posture. Recovery validates the whole group,
reconstructs the state transition once, and restores every per-Action outcome
and receipt correlation.

## Consequences

- The application-facing `TrustedRuntimeApp` cannot invoke executable
  evaluation or direct commit. Downstream code that owns a
  `TrustedRuntimeHost` can still reach the documentation-hidden transitional
  methods until issue #689 removes that exception.
- Two independent executable-operation Actions can contribute to one
  scheduler-owned Tick.
- A successful projected Action exposes the compiler-declared result as exact
  canonical bytes in its outcome, Receipt, WAL, and recovery evidence.
- A typed obstruction is durable evidence and cannot hide a state mutation.
- Filesystem durability no longer depends on several scheduler transactions
  being atomically appended as an external batch.
- Existing executable package, program, invocation, and direct singleton
  receipt bytes remain unchanged.
- Native/provider callback ingress remains compatibility infrastructure and is
  not extended by this decision.

## Acceptance

The implementation is accepted only with executable witnesses that prove:

1. Action acknowledgement follows WAL commit.
2. Accepted pre-Tick Actions survive restart as pending work.

    _Amended by the owner on 2026-12-23: "Accepted pre-Tick Actions survive restart as pending work whenever their unsettled status can be established. Otherwise, their identity and evidence survive as unresolved work." Not implemented until [flyingrobots/echo#1837](https://github.com/flyingrobots/echo/issues/1837)._

3. Submission and runtime admission do not evaluate or mutate state.
4. Only scheduler Tick construction invokes private evaluation.
5. Two independent Actions produce one Tick and one atomic state consequence.
6. Tick construction or WAL failure publishes no partial state or receipt.
7. Typed obstruction contributes no operations.
8. The decided Tick is durable before frontier and receipt publication.
9. Fresh-host recovery reconstructs Action outcomes, Tick, state, and receipts.
10. A compiler-owned result projection produces exact typed canonical bytes
    during scheduler evaluation, and fresh-host recovery reproduces those
    bytes and their identity.
11. Rebound projection artifacts, application inputs, result bytes, or result
    identities fail closed before publication.
12. Direct prepare/commit is marked transitional and absent from the
    application-facing surface.
13. Removal of the remaining public host-owner compatibility seams is tracked
    separately rather than claimed complete by this decision.

## Non-Goals

- A production Graft lawpack.
- Provider-v1 or native callback generalization.
- Arbitrary multi-record program semantics.
- Cross-head or cross-worldline atomic Ticks.
- Migration from Graft's git-warp database.
