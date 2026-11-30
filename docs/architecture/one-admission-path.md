<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo: One Admission Path into the Tick

- **Status:** Accepted design. **Not implemented.** No Echo code follows this
  design yet. Sections A1 to A4 report a survey of `main` at `d35b68a2`; they
  are not a fresh audit.
- **Decision date:** 2026-11-29. The owner adopted the recommendation on each
  of the decisions O1 to O14; see the
  [decision record](one-admission-path-decisions.md).
- **Plan:** [flyingrobots/echo#1049](https://github.com/flyingrobots/echo/issues/1049)
  tracks gates G0 to G3.
- **Related:** [Batched strict submission](batched-strict-submission.md),
  [Authored operation effects](authored-operation-effects.md),
  [flyingrobots/echo#1027](https://github.com/flyingrobots/echo/pull/1027)

## How this design reads under Echo's version policy

Echo keeps one current version of each data structure, wire format and implementation in its main crates (`AGENTS.md`, "One Current Version"; [version policy](../topics/GeneratedRules.md#one-current-version-and-explicit-migration)). The one owner-approved exception, flyingrobots/echo#985, is unchanged, and this design introduces no other. Where this document conflicts with that rule, the rule prevails.

The wording the owner adopted for O1 to O14 is kept as the record of what was adopted. This section governs implementation. It qualifies O3 and O7, as the [decision record](one-admission-path-decisions.md) states.

1. **No superseded versions.** No passage of this design requires Echo's main crates to keep a superseded format, decoder or execution semantics. That covers the historical-record, historical-replay and compatibility obligations in A4 (Table 6), B4, B5, B8, B9 (Table 16) and B10 (O3 and O7). Replay, recovery and tamper refusal for the current formats and semantics remain required. An unrecognised or superseded version label fails closed; it never dispatches to an older implementation.
2. **Saved histories.** The version policy records the owner's confirmation of 2026-10-19 that no existing saved histories needed preserving. If histories that someone depends on are found later, they need a migration tool or an owner decision. Their discovery does not authorize runtime compatibility.
3. **Distinct current concepts.** The existing fixed-operation contract and the Ambyte contract may coexist only as distinct current concepts, not as revisions of one concept. "Legacy profile" in this document means the existing fixed operations as they run today. flyingrobots/echo#1037 must establish that distinction (different budgets or result tags alone do not prove it), decide whether the current fixed operations keep terminal conflict, and choose the profile names; `Legacy(...)` in Listing 1 is illustrative. Distinct current kinds share the one current package, installation, receipt and index format, as fixed and authored-effect packages do today, and never use parallel versioned decoders.
4. **Version labels.** The version identifiers in B5 name the one current tariff, encoding, receipt and settlement format. Echo's main crates do not dispatch between a tariff and its successor, and do not keep two receipt or WAL formats.
5. **Golden receipts.** Byte-for-byte golden receipts in gate G2 check that a refactoring does not change behaviour. They are not a compatibility promise. When a later gate changes the receipt, WAL or index format, the fixed-only fixtures are updated in place with their producers and consumers.
6. **The native-rule path and host façades.** Section B7 grants no exemption from the version rule. The native-rule path that exists today (`native_rule_bootstrap`) is a current implementation that gate G6 adapts or retires; it is not a superseded version, and while it remains it cannot satisfy the one-production-path requirement. No new feature-gated or version-dispatched compatibility lane may be added, and a path that is replaced is removed in the same change. Under O9 a delegating host façade may remain only as a distinct current surface, never as a compatibility wrapper or alias.

**Recommendation:** generalize the Action batch into one production admission, selection, evaluation, and settlement pipeline, and make that pipeline the sole authority that can commit application work to a tick. Preserve read-only evaluators for testing and oracle comparison when their results cannot authorize a commit.

This edition strengthens an earlier draft proposal. It implements nothing. When it was written the Echo architecture decisions were open; the owner adopted the recommendation on each of them on 2026-11-29, and the [decision record](one-admission-path-decisions.md) holds the adopted text. It carries forward the settled Ambyte accounting contract, the adopted basis for successor read pricing, and the ruling that a write returns `Unit`. The source survey remains attributed to its author. The editorial changes and their reasons are recorded in [Appendix A](#appendix-a-editorial-changes).

## Executive summary

The reported survey identifies **two production paths that can reach committed ticks**, one direct commit seam whose discovered callers are tests, and three evaluation or derivation surfaces without commit authority. Calling all six “admission paths” hides the actual problem: production application work can reach settlement through different selection and execution rules. The unexplored coordinator ingestion methods also prevent a claim that the inventory is exhaustive.[^survey]

The Action batch is the proposed foundation. In the surveyed revision it executes compare-and-set and create-if-absent operations. The compiled bounded-read format has a separate evaluator but is not an installable operation kind. An installed authored effect program reaches an `OperationUnavailable` branch in tick preparation. Connecting either evaluator to the scheduler therefore requires an admission contract, complete evaluation evidence, settlement rules, and durable outcome recording; adding a decoder arm alone does not finish the integration.[^survey]

The target freezes one head's candidate sequence and parent, checks basis validity before contention, reserves declared keys in ingress order, evaluates only selected candidates against the frozen parent, and settles validated proposals in ingress order. Language failure, host obstruction, invariant violation, and infrastructure interruption remain distinct. In particular, the policy for an invariant violation is still open; this edition does not present terminal `RefusedViolation` as an adopted specification rule.[^review]

For the same admitted plan, invocation, basis, and pinned semantic versions, the accounting contract is:

```math
C_{\mathrm{runtime}} = C_{\mathrm{specified}}
\;\le\; U_{\mathrm{compiler}}
\;\le\; B_{\mathrm{delegated}}.
```

An implementation that reports a different charge is non-conforming even if it stays below the bound. Echo's internal counters remain useful diagnostics and resource controls; they do not become the Ambyte charge by being renamed. The adopted successor read-pricing basis is `C_read = a + b*n`, with admission envelope `U_read = a + b*M`; the numerical coefficients and the complete successor tariff remain unfinished.[^pricing]

The first useful implementation work remains the already approved **Stage A**: pin the compiler, Echo, and Unit-corrected oracle; retain the emitted package; extend the narrow representation and translator; and capture standalone evidence. The production Echo migration below is a separate proposal. A bounded-read pilot can make that proposal concrete, but it must first settle invocation identity, result recording, and empty-patch behavior. Native rules require a substantive redesign or retirement because their present matching and live execution do not satisfy the proposed boundary.

## Contents

- [How this design reads under Echo's version policy](#how-this-design-reads-under-echos-version-policy)
- [Status and evidence](#status-and-evidence)
- [A1. The six identified surfaces](#a1-the-six-identified-surfaces)
- [A2. How the surveyed tick is formed](#a2-how-the-surveyed-tick-is-formed)
- [A3. Native rules and operation Actions](#a3-native-rules-and-operation-actions)
- [A4. The conformance gaps](#a4-the-conformance-gaps)
- [B1. One authority and an explicit phase order](#b1-one-authority-and-an-explicit-phase-order)
- [B2. One evaluator protocol, distinct results](#b2-one-evaluator-protocol-distinct-results)
- [B3. The fate of each existing surface](#b3-the-fate-of-each-existing-surface)
- [B4. A gated migration](#b4-a-gated-migration)
- [B5. Receipts, evidence, and replay](#b5-receipts-evidence-and-replay)
- [B6. Keys, footprints, capacity, and determinism](#b6-keys-footprints-capacity-and-determinism)
- [B7. Native rules](#b7-native-rules)
- [B8. Risks and limits](#b8-risks-and-limits)
- [B9. Acceptance and falsification](#b9-acceptance-and-falsification)
- [B10. Decisions requested](#b10-decisions-requested)
- [Appendix A. Editorial changes](#appendix-a-editorial-changes)
- [Appendix B. Evidence still required](#appendix-b-evidence-still-required)
- [References](#references)

The sections separate the reported implementation, the proposed contract, and the evidence required to claim completion.

## Status and evidence

The following distinctions govern the whole document. “Reported” means the source draft supplies the observation; it does not mean this editing pass independently inspected the current Echo repository or ran its tests.

| Item                                                                           | Status in this edition                                        | Consequence                                                                                        |
| ------------------------------------------------------------------------------ | ------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| One production path; no runtime discovery of work through native rule matching | Owner requirement carried forward from the draft              | A retained production bypass cannot be called completion                                           |
| Exact semantic charge and `C_runtime = C_specified ≤ U_compiler ≤ B`           | Existing Ambyte contract                                      | Internal counters cannot substitute for the prescribed charge                                      |
| `write` returns `Unit`                                                         | Settled ruling; the session reports the newer oracle is fixed | Pin that corrected oracle rather than reopening the historical discrepancy                         |
| Read price `a + b*n`, bound `a + b*M`, with positive coefficients              | Adopted pricing basis                                         | Complete numerical schedule and boundary rules still need publication                              |
| Narrow W9 Stage A                                                              | Approved scope                                                | Representation, translation, pinning, and standalone capture may proceed                           |
| Echo integration, new host profiles, and migration                             | Accepted on 2026-11-29, not implemented                       | The recommendations in B10 are adopted; see the [decision record](one-admission-path-decisions.md) |
| Current Echo and newer oracle behavior                                         | Author-reported or unpinned, as identified below              | Do not label the proposed tests as executed or passing                                             |

_Table 1. Status of requirements, decisions, and evidence._

The source identities below are sufficient to understand the provenance, but not yet sufficient for a reproducible implementation review.

| Source                            | Identity available                                                                                                                                   | Evidence boundary                                                                                                                                                         |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Source design draft               | An unpublished agent draft of 2026-11-29                                                                                                             | The source for the Echo survey and its file references                                                                                                                    |
| Surveyed Echo source              | Reported `origin/main` at `d35b68a2`, inspected from a local branch one commit ahead of it                                                           | The author reports only one added test and a Cargo entry, with no source changes; full commit IDs and the diff remain to be retained                                      |
| flyingrobots/echo#1027            | Reported draft PR, branch `feat/public-durable-effect-host`, read at `07bb4d27`                                                                      | The author reports Decision 0 merged as flyingrobots/echo#1030; PR state and remaining decisions are not freshly verified here                                            |
| Ambyte source used by the draft   | The `design/ambyte-language` branch of `flyingrobots/amblicit`, described only as the checkout found on the survey date                              | The newer specification, oracle, witness names, and profile encoding require an exact revision                                                                            |
| Retained reviewed Ambyte baseline | `1832b0ac5f8ede05cac03ac296cbdbbd23f4ad0f`                                                                                                           | Its specification §§4.3–4.4 and 6.2–6.5 were checked for the result distinctions and outstanding host obligations; it is not evidence against subsequently reported fixes |
| W9 pricing decision               | November 29, 2026; [accepted decision record](https://github.com/flyingrobots/amblicit/blob/a719599b/docs/design/ambyte-w9-read-pricing-decision.md) | Establishes the adopted pricing basis and Stage A scope, not a completed numerical tariff or passing W9 implementation                                                    |

_Table 2. Evidence register. Short hashes identify the reported survey; full immutable identities are a migration prerequisite._

Unless another source is named, Echo locators below mean `Echo@d35b68a2:crates/warp-core/src/<file>` as reported in the supplied draft. Their original precision is preserved so maintainers can verify them efficiently. References to the older reviewed Ambyte baseline are explicitly historical.[^survey][^review][^pricing]

## A1. The six identified surfaces

The survey found six relevant surfaces with different authority. The distinction is whether a result can cause a committed tick, not whether the API evaluates a program.

| ID  | Surface                                                  | Discovered use                               | Reported commit authority                               |
| --- | -------------------------------------------------------- | -------------------------------------------- | ------------------------------------------------------- |
| R1  | Native rewrite-rule execution                            | Production non-Action batches                | Reaches the native tick commit path                     |
| R2  | Executable-operation Action batch                        | Production fixed operations                  | Reaches the Action batch commit path                    |
| R3  | Direct operation admission, preparation, and commit seam | Callers found in tests                       | Reaches a separate direct commit method                 |
| R4  | Effect evaluation frame                                  | Callers found in tests                       | Returns evaluation data; no commit API                  |
| R5  | Effect derivation                                        | Callers found in tests                       | Returns a derived patch that is not scheduler authority |
| R6  | Standalone compiled bounded-read evaluator               | Callers found in tests, including W9 capture | Returns a read result or error, never a receipt         |

_Table 3. Identified surfaces. R4–R6 are not three additional production admission authorities._

“Callers found in tests” means the reported searches found callers under `tests/` or `#[cfg(test)]`; it does not prove that no external consumer can use a public API. The coordinator's unread `ingest_*` methods remain an inventory gap.

### R1. Native rules

`Engine::apply_in_warp` (`engine_impl.rs:1862`), `commit_live_tx` (`:2119`), `reserve_for_receipt` (`:2331`), and `apply_reserved_rewrites` (`:2400`) form the native execution path. Runtime ingress enters through `commit_runtime_batch` (`:1971`), called for non-Action batches by `super_tick_inner` (`coordinator.rs:5885`, `:5924`). Public rule registration is gated by `native_rule_bootstrap` (`engine_impl.rs:1322`).

Rules provide native Rust matcher, footprint, and executor closures. The result is a `CommitOutcome` containing a snapshot, patch, and `TickReceipt`; the survey identifies no Ambyte semantic meter on this path. Runtime matching and live execution are the integration obstacles discussed in B7.

### R2. Operation Actions

`admit_action_invocation_v1` (`echo_operation.rs:4004`) feeds `prepare_operation_v1` (`:5496`) and `commit_scheduler_action_batch_to_state_v1` (`:6851`). Production callers include `TrustedRuntimeHost::admit_pending_echo_operation_actions_v1` (`trusted_runtime_host.rs:2102`), `tick_once` (`:2138`), and the Action branch of `super_tick_inner` (`coordinator.rs:5779–5883`).

The executing program kinds are compare-and-set and create-if-absent. `EchoOperationBudgetMeterV1` counts steps, read bytes, and write bytes (`echo_operation.rs:543`). Preparation returns `Prepared` or `Obstructed`, followed by a batch patch, receipt, and outcomes. A missing node anchor produces `ExecutionUnavailable` (`:4012–4016`); the unmatched `EdictEffect` case produces `OperationUnavailable` (`:5582`). These are Echo behaviors, not an Ambyte failure mapping already established by this proposal.

### R3. Direct operation seam

`admit_echo_operation_invocation` (`trusted_runtime_host.rs:1259`; `effect_package_host.rs:354`) uses `admit_invocation_v1` (`echo_operation.rs:3953`), followed by `prepare_echo_operation_v1` (`trusted_runtime_host.rs:1276`). The latter is documented as hidden and transitional. Discovered callers include `tests/executable_operation_pipeline_tests.rs:721`, `:723`.

The separate hidden `commit_prepared_echo_operation_v1` (`trusted_runtime_host.rs:1315`) calls `commit_prepared_to_state` (`echo_operation.rs:7360`) at host line `1368`. Its reported external callers are tests. Without `trusted_runtime`, admission of an `EdictEffect` program fails with `ExecutionUnavailable` (`echo_operation.rs:4160–4164`). The direct commit capability, rather than the preparation helper alone, is the surface that must be removed from production authority.

### R4. Effect frame

`effect_evaluation_frame_v1` (`trusted_runtime_host.rs:1224`; `effect_package_host.rs:374`) exposes `EffectEvaluationFrame::evaluate_effect` (`edict_effects/frame.rs:289`), `evaluate_read` (`:416`), and `evaluate_typed_read` (`:447`). Bounded reads reach `edict_read::evaluate_recorded` (`edict_read.rs:204`) from `frame.rs:503`.

The frame returns output bytes, buffered `EffectMutation`s, and a read-set image. A shared meter and read session expose `EchoOperationBudgetV1` through `consumed()` (`frame.rs:549`). Its rustdoc explicitly excludes package admission, installed dispatch, and mutation authority (`trusted_runtime_host.rs:1210–1218`). The reported callers are effect-package tests and `tests/executable_operation_pipeline/public_graph_read_effect.rs`.

### R5. Effect derivation

`derive_echo_operation_effects` (`trusted_runtime_host.rs:1244`; `effect_package_host.rs:398`) calls `edict_effects::derive::derive` (`edict_effects/derive.rs:111`). It returns `DerivedEffectPatch`: patch, footprint, consumption, and invocation identity. Its rustdoc says no public constructor or commit API accepts that value as scheduler authority (`derive.rs:64–66`).

Reported callers include `tests/edict_effect_package_tests/derivation.rs` and `public_graph_read_effect.rs:404`. A derived patch is useful evidence; possession of it is not permission to commit it.

### R6. Standalone bounded read

`warp_core::edict_read::evaluate` (`edict_read.rs:173`) accepts `compiler-produced-bounded-read/v1`, under `echo.compiler-produced-read-program/v1` (`edict_read/decode.rs:19`, `:47`). Its `ReadResult` reports `steps`, `allocated_bytes`, `reads`, `read_bytes`, and `edge_scans` (`edict_read.rs:44–62`); the survey describes steps as expression work plus one per delivered atom byte.

The API is public under `trusted_runtime` (`lib.rs:85–90`). Its documentation excludes installation, application authorization, causal evidence, and receipts (`edict_read.rs:6`, `:42`). Reported tests are `executable_operation_pipeline_tests.rs:5235`, `:7551`, `:7678`, `:8037`, `public_graph_read_effect.rs:515`, and an unpublished W9 capture test. This is an appropriate standalone comparison surface, with a narrower claim than scheduler execution.

### Decoder, admission, and host details

`EchoOperationProgram` (`echo_operation.rs:581`) contains `EdictEffect`, `AnchoredNodeAttachmentCompareAndSet`, and `AnchoredNodeAttachmentCreateIfAbsent`. `from_canonical_bytes` (`:838`) dispatches the effect kind, otherwise requiring the exact seven-field fixed-program map (`:845–857`) and the fixed kind strings at `:56` and `:68`. The bounded-read format has its own decoder and no installable variant in this surveyed enum.

Admission also differs by entry point. `admit_invocation_v1` checks the current basis immediately (`:3963–3987`); `admit_action_invocation_v1` defers the basis check to the tick so that staleness receives a typed `BasisChanged` outcome (`:3997–4003`). Both use static checks at `:4038` for installation, operation coordinate, program and input profiles, authority, grants, and delegated ceilings. `inspect_action_invocation_v1` (`:4574`) repeats the no-node refusal at `:4586–4591`.

Recovery helpers reconstruct evaluation and preparation from retained bytes (`reconstruct_action_evaluation_v1`, `:4480`; `reconstruct_action_preparation_v1`, `:4527`), called at `trusted_runtime_host.rs:5383`. `TrustedRuntimeHost` and `EffectPackageHost` (`effect_package_host.rs:257`) expose shared seams through one internal route (`:85–210`). Two façades do not by themselves prove two independent authorities.

## A2. How the surveyed tick is formed

The reported coordinator selects a per-head Action or non-Action batch after recording ingress. The two branches then reach different execution and commit machinery.

```mermaid
flowchart TD
  Q["Recorded ingress"] --> H["Select a head batch"]
  H --> A["Prepare operation Actions"]
  H --> N["Match and execute native rules"]
  A --> C["Action batch commit"]
  N --> R["Native commit"]
  C --> W["Receipt and WAL recording"]
  R --> W
```

_Figure 1. The reported production split. The diagram summarizes one head's processing and does not establish atomicity across all heads._

The source references support the following description of the surveyed implementation.

| Phase               | Reported behavior                                                                                                                                                                           | Evidence                                                                                            |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| Ingress             | `submit_intent` variants record witnessed submissions; `tick_once` statically admits WAL-accepted pending Actions, records admission obstructions, and removes refused Actions from pending | `trusted_runtime_host.rs:6823`, `:6855`, `:6893`, `:2060–2132`, `:2094–2113`, `:2138`               |
| Batch selection     | The coordinator snapshots runnable heads, takes a global tick, then partitions each head's inbox into an all-Action or all-non-Action batch, with candidate limit 64                        | `coordinator.rs:5699–5700`, `:5770–5777`; `echo_operation.rs:95`                                    |
| Action preparation  | Candidates are prepared against an unchanged frontier argument in the loop; dependency-scoped validity may accept some otherwise stale Actions                                              | `coordinator.rs:5792–5848`; `echo_operation.rs:4248`, `:5537–5548`                                  |
| Conflict and limits | Candidates are ordered by ingress; duplicate ingress is refused; actual footprints are compared against accepted footprints; conflicts record blockers, and composition limits can obstruct | `echo_operation.rs:6931–6966`; `engine_impl.rs:3342`; operation limit 128 at `echo_operation.rs:98` |
| State and evidence  | Accepted patches are composed and applied with an undo journal; receipt entries carry operation identity, scope, and disposition; attribution maps submissions to entries                   | `echo_operation.rs:6841–6849`, `:6893–6907`, `:6920–6926`                                           |
| WAL handling        | Attributed commit hashes bind receipt v3; the host writes `SchedulerTick` and invokes undo on a reported WAL write failure                                                                  | `engine_impl.rs:2019–2027`; `trusted_runtime_host.rs:2155–2180`                                     |
| Native execution    | Runtime envelopes become event nodes; the first matching command rule is enqueued; footprints are computed and reserved before executors run, potentially in parallel by warp               | `engine_impl.rs:1971`, `:3029`, `:1880–1895`, `:2400–2420`; `scheduler.rs:230`                      |

_Table 4. Surveyed tick formation. An unchanged preparation argument and an undo path support narrower claims than complete snapshot isolation and crash durability._

The distinction matters for the redesign: a global scheduler tick, a per-head batch, and an atomic persistence unit are not automatically the same object. B6 requires that boundary to be named and tested.

## A3. Native rules and operation Actions

The two production branches differ in work selection, state access, and evidence. A shared method name would not eliminate those differences.

| Aspect             | Native rules, R1                                                                                                  | Operation Actions, R2                                                                                    |
| ------------------ | ----------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| Work selection     | Runtime matchers choose a command rule on an event node (`engine_impl.rs:3034–3038`)                              | Invocation names a package and operation coordinate                                                      |
| Footprint          | Rule closure computes it before execution                                                                         | Preparation records actual accesses                                                                      |
| Enforcement        | `FootprintGuard` is enabled by `debug_assertions` or `footprint_enforce_release` (`footprint_guard.rs:17`, `:67`) | Recording is part of the reported private preparation path; completeness for Ambyte still needs evidence |
| Conflict treatment | `Rejected(FootprintConflict)`                                                                                     | Rejection with blockers                                                                                  |
| Ordering           | Scheduler drain order, radix by scope and rule                                                                    | Ingress order                                                                                            |
| Evaluation basis   | Executors operate on live engine state                                                                            | Preparation uses the frontier before batch commit                                                        |
| Meter              | No Ambyte meter identified                                                                                        | Echo vector budget: steps, read bytes, write bytes                                                       |
| Ambyte observation | Not produced                                                                                                      | Not produced by the reported fixed-operation records                                                     |

_Table 5. Differences that the proposed common pipeline must address. Release footprint enforcement is feature-dependent, not simply absent in every release build._

Neither reported branch establishes the full Ambyte observation and accounting contract merely by reaching a tick.

## A4. The conformance gaps

The proposed Ambyte profile requires more than successful execution under a ceiling. The following gaps compare the reported Echo behavior with the reviewed contract and the adopted W9 direction; the newer oracle still needs its own pin.

| Requirement                 | Gap in the reported Echo path                                                                                 | Required repair                                                                                                                                                                                 |
| --------------------------- | ------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Exact semantic accounting   | Existing counters have no established equality with the applicable tariff                                     | Implement and independently test the named tariff and compiler bound                                                                                                                            |
| Selection before evaluation | Action candidates are prepared before actual-footprint conflict checks                                        | Reserve declared keys first and evaluate only selected candidates                                                                                                                               |
| D3 key contention           | Current conflicts are terminal; the reported flyingrobots/echo#1027 draft also makes conflict rejection final | Use deferral for the Ambyte profile; preserve different legacy semantics under their own recorded profile. See the [version policy section](#how-this-design-reads-under-echos-version-policy). |
| Exact-basis first profile   | Echo also has dependency-scoped validity                                                                      | Apply exact basis to the Ambyte profile; scope any retained legacy exception explicitly                                                                                                         |
| Coverage                    | No established mapping proves that recorded Echo accesses fit declared Ambyte keys                            | Specify and validate the typed slot, absence, and range adapter                                                                                                                                 |
| Normal observation          | No complete `(outcome, proposal, reads, charge, digest)` on the production path                               | Preserve complete semantic evidence, including failed and capacity-deferred evaluations                                                                                                         |
| Contextual evidence         | No established binding of that observation to the plan, invocation, parent, and all relevant versions         | Define canonical, replayable host evidence                                                                                                                                                      |
| Host policy                 | Violation, no-effect parent identity, capacity profile, and persistence guarantees remain unresolved          | Resolve and version them before full host-profile conformance is claimed                                                                                                                        |

_Table 6. Integration obligations. The reviewed contract supplies some rules and explicitly leaves others for the host._

The draft's claim that Echo, flyingrobots/echo#1027, the specification, and the oracle already share one exact settlement order is too strong. In particular, a normal proposal preserves duplicate effect occurrences for later host validation, exact-basis validity has a profile boundary, and the reviewed specification leaves the host's violation reaction open.[^review]

## B1. One authority and an explicit phase order

**The proposed invariant is one production selection and settlement pipeline with exclusive commit authority.** Multiple decoders, evaluators, host façades, and test entry points may exist behind that boundary. None may construct a production commit authorization by bypassing it.

For each head, freeze the candidate sequence, its ingress and intent identities, the parent, and the admitted context that affects evaluation. That context includes resolved package and plan identity, authority, input interpretation, computed bound, semantic budget, key function, and the complete version tuple. A Rust immutable borrow is useful enforcement, but all accessors must also be confined to that snapshot; ambient mutable state cannot participate in evaluation.

The phase table below is the proposed order. Result classification and invariant-fault policy remain explicit decisions rather than being hidden inside a success-shaped return type.

| Phase                      | Required behavior                                                                                                                                                         | Evidence or decision                                            |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| 1. Freeze                  | Fix the head's pending candidate sequence and parent; later arrivals wait; terminal intents are skipped                                                                   | D1; define the persistence unit under O13                       |
| 2. Validate basis          | Check exact parent identity for the Ambyte profile before reservation; refuse stale candidates without evaluation                                                         | D2 and D7; legacy scoped validity under O4                      |
| 3. Reserve keys            | Derive bounded, canonical keys from admitted invocation data; reserve the whole set only if it overlaps no held key; otherwise defer without evaluation                   | D3; O3 and O12                                                  |
| 4. Evaluate                | Evaluate only selected candidates against the same frozen parent, returning a complete result, host obstruction, invariant diagnostic, or infrastructure fault            | D6; B2 and O2                                                   |
| 5. Validate evidence       | Check context, result form, accounting, access coverage, and proposal correspondence; check coverage for complete language-failed observations as well as successful ones | O2 governs competing refusal precedence; O10 governs violations |
| 6. Classify completion     | Preserve complete language failures and their charge, but settle none of their effects; preserve separate host obstructions and violation diagnostics                     | No violation becomes an ordinary language failure               |
| 7. Check duplicate targets | For a successful observation, reject repeated canonical targets in the original ordered proposal before any deduplication or patch normalization                          | D8; before capacity                                             |
| 8. Allocate capacity       | Visit successful, validated proposals in ingress order and accept only whole proposals that fit the declared capacity profile                                             | D4; O5 and O14                                                  |
| 9. Settle and record       | Derive and validate the composed patch; commit only the accepted subset together with its authoritative outcomes under the chosen persistence protocol                    | L4; O11 and O13                                                 |

_Table 7. Proposed per-head phase order. Completed evaluations are classified before capacity, while pre-evaluation deferrals have no observation._

Reservations remain held until the tick attempt ends, including after a language failure, infrastructure fault, or capacity deferral. There is no second selection pass that recycles keys according to worker completion order. An infrastructure fault supplies no authoritative partial observation; the affected intent remains pending in the reference behavior. Whether a candidate invariant violation aborts the whole batch or is isolated is O10, and must be reproducible under the selected host profile.[^review]

Coverage validation must not disappear because an evaluation also reports a language failure. The implementation may report more than one diagnostic fact, but the primary disposition and its precedence must be defined under O2. No effects from a failed, refused, void, or deferred candidate reach settlement.

Per-kind validation from the reported flyingrobots/echo#1027—reachability, resolution, schema, identity law, footprint law, preconditions, and derivation checks—belongs in the evaluator/adapter validation boundary. Its failure-to-outcome mapping is **O2**, not the bounded-read invocation-shape decision O6. A graph precondition failure is not automatically either an Ambyte language failure or an invariant violation.

## B2. One evaluator protocol, distinct results

Use one dispatch protocol while preserving the semantic distinction between completed evaluation, violation, host obstruction, and infrastructure failure. The following sketch illustrates the required separation; it is not compiled Rust or a published schema.

```rust
pub(crate) trait AdmittedEvaluator {
    fn evaluate(
        &self,
        admitted: &AdmittedInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault>;
}

pub(crate) enum EvaluationVerdict {
    Complete(CompletedEvaluation),
    Obstructed(HostObstruction),
    Violated(InvariantDiagnostic),
}

pub(crate) struct CompletedEvaluation {
    pub result: ProgramResult,
    pub accesses: RecordedAccesses,
    pub internal: EchoCounters,
}

pub(crate) enum ProgramResult {
    Ambyte(AmbyteObservation), // successful value or complete language failures
    Legacy(LegacyEvaluation), // explicitly versioned Echo semantics
}
```

_Listing 1. Illustrative evaluator protocol. The admitted context binds the tariff and other versions; an evaluator cannot independently choose a different one._

The complete Ambyte observation contains outcome, ordered proposal, canonical logical read dependencies, semantic charge, and its normal-observation digest. A violation is a separate diagnostic and cannot authorize settlement. A partial charge reached before an infrastructure interruption is diagnostic only. Fixed operations retain a tagged legacy result until their Ambyte semantics, tariff, bound, and failure mapping are specified under O8; a uniform outer record does not require fictitious semantic equivalence.

### Proposal and patch authority

Return semantic proposals and recorded accesses, not an independently authoritative patch alongside them. The settlement adapter derives the patch and verifies correspondence to the validated proposal. If a derived patch is cached during evaluation, it must be checked against that same proposal before use.

Duplicate targets are detected in the proposal before lowering can erase multiplicity. `write` returns `Unit`; naming a write target does not, by itself, create a semantic read dependency. Any real compare-and-set read, validation lookup, or precondition access must be represented in the appropriate semantic or host access record. Only the settlement component may construct the private authorization that commits the result.

### Semantic charge, bound, and internal limits

The accounting relation is exact:

```math
C_{\mathrm{Echo}} = C_{\mathrm{oracle}} = C_{\mathrm{specified}}
\;\le\; U_{\mathrm{compiler}} \;\le\; B_{\mathrm{delegated}}.
```

The oracle equality is evidence only after comparison with independently derived expectations; two implementations can agree on the same error. The bound must be computed from the admitted plan and applicable tariff. A declared ceiling is not compiler evidence for `U`; an independently calculated interim value must be labeled `U_reference`.[^pricing]

For the adopted successor read-pricing basis, `n` is the logical Bytes payload produced by an active read and `M` is its finite admitted maximum. Each read contributes `a + b*n` to actual charge and at most `a + b*M` to the bound, with positive integer coefficients. Physical I/O, cache state, compression, address framing, allocation capacity, and worker count do not enter `n`. Two logical reads incur two charges even if the backend fetches once or the dependency set contains one address.

An empty successful read pays the lookup fee. A defined missing or wrong-type read failure also pays that fee when no payload is produced. Inactive reads cost zero, and a later language failure does not refund an earlier read. Oversize handling, its exact classification and precedence, and the complete numerical event schedule must be finalized before publishing the successor tariff. Size enforcement must happen without first materializing an unbounded value.[^pricing]

Every independent active event must still complete and contribute its prescribed charge after a sibling language failure. The evaluator cannot report whichever execution prefix happened to finish before that failure was noticed as a complete observation; that would make charge and evidence depend on scheduling.[^review]

The existing `ambyte-oracle-tariff/1` remains unchanged. The successor must explicitly replace C1's static-size-only restriction and clarify failure-event charging, while preserving deterministic prices and finite upper envelopes. Bytes, typed addresses, and their encodings also require semantic and observation-profile versioning; a tariff identifier alone does not specify them. See the [version policy section](#how-this-design-reads-under-echos-version-policy).

Echo's existing vector budget is a different contract from a scalar Ambyte semantic budget. Retaining internal resource controls is reasonable, but O7 must define admission, exhaustion, and replay behavior. A timing-dependent timeout or environmental memory failure cannot masquerade as a deterministic language failure or alter the prescribed charge.

### Recorded reads and host footprints

Capture semantic dependencies at the actual logical accessor, including the profile's absence and failed-read evidence. The reported `RecordedNodeAccess` path at `edict_effects/frame.rs:503` is a candidate instrumentation point, not proof that all required reads are already exposed.

A read count, a known fixture address, and a predicted compiler footprint are insufficient substitutes. The host footprint is additional access and conflict evidence; its correspondence to the semantic read set must be established by the adapter. Range and validation accesses may need host evidence beyond the normal observation's logical reads. The implementation must specify that distinction rather than merging the two records.

## B3. The fate of each existing surface

The migration should close bypasses while retaining useful evaluators. API removal follows a compatibility audit, not the assumption that every callable helper is another admission authority.

| Surface                      | Proposed destination                                                             | Required boundary                                                                    |
| ---------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| R2 Action batch              | Foundation of the common pipeline                                                | All production kinds use its ordered selection and settlement authority              |
| Recovery helpers             | Reconstruct the same versioned evaluation and settlement decisions               | Reuse retained ingress identities; do not submit a new intent during replay          |
| R3 direct commit seam        | Remove from production exports; retain a test-only adapter temporarily if needed | Test code cannot accidentally grant a production bypass through feature combinations |
| R4 effect frame              | Internal effect evaluator, with optional read-only testing façade                | Frames cannot mutate the parent or authorize a commit                                |
| R5 effect derivation         | Adapter inside the common validation and settlement boundary                     | Derived patches alone remain insufficient authority                                  |
| R6 standalone read evaluator | Keep for W9 comparison and diagnostics; share the evaluator core                 | Standalone evidence is labeled separately from admitted tick execution               |
| `EffectPackageHost`          | May delegate to the same authority or be folded into `TrustedRuntimeHost`        | O9 decides public API cleanup after the bypass audit                                 |
| R1 native rules              | Adapt to the common protocol or retire                                           | No runtime matcher dispatch or live-state mutation remains in the completed design   |

_Table 8. Surface migration. One authority is compatible with more than one read-only interface._

The final audit must include the unread coordinator ingestion methods, public constructors, feature gates, and recovery entry points. Removing only the methods named in the survey would leave the central claim unproved.

## B4. A gated migration

Keep approved W9 work moving while making the Echo proposal reviewable in independent stages. The table names what each stage proves; passing an earlier stage does not imply the later conformance claim.

| Gate                                | Work                                                                                                                                                                                              | Observable exit criterion                                                                                                                                                                              |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| G0. Pin and characterize            | Complete approved Stage A; retain full compiler, Echo, and Unit-corrected oracle commits, package bytes and digest, translator version, raw outputs, and event inventory; finish the route census | A reproducible evidence manifest distinguishes actual counters, actual dependencies, declared ceilings, reference bounds, and compiler bounds                                                          |
| G1. Freeze the integration contract | Resolve the decisions needed for invocation shape, result categories, versions, identity, and persistence; reconcile the reported flyingrobots/echo#1027 design with any confirmed owner rulings  | A self-contained profile and failure matrix define which inputs are admitted and which evidence each disposition retains                                                                               |
| G2. Share orchestration             | Put existing fixed operations behind the common evaluator dispatch and settlement authority without changing their legacy profile                                                                 | Fixed-only golden receipts, outcomes, and replay remain byte-for-byte compatible where compatibility is promised. See the [version policy section](#how-this-design-reads-under-echos-version-policy). |
| G3. Connect one bounded read        | Install a declared experimental bounded-read kind, or the chosen wrapper, and route it through ordinary submission and the common batch                                                           | The retained package produces the correct bytes and actual dependencies, performs no writes, records a durable outcome, and replays under the chosen empty-patch policy                                |
| G4. Complete the Ambyte profile     | Add the complete tariff, compiler-bound evidence, observation encoding, typed key mapping, pre-evaluation reservation, coverage, duplicate detection, and capacity policy                         | The component and tick-level tests in B9 pass under exact pinned versions; no placeholder bound or guessed dependency remains                                                                          |
| G5. Integrate effects               | Add the `EdictEffect` preparation path using the frame and derivation checks, reconciled with the pinned flyingrobots/echo#1027 receipt/WAL design and confirmed decisions                        | Successful effects, language failure with staged effects, range accesses, duplicates, conflicts, recovery, and rollback obey the named profile                                                         |
| G6. Close production bypasses       | Adapt or retire native rules; remove direct production commit seams; resolve façade compatibility                                                                                                 | Every production ingress and recovery path reaches the same authority, and no matcher-based application dispatch remains                                                                               |
| G7. Establish durable behavior      | Exercise visibility, WAL error, crash/restart, outcome publication, and identity boundaries                                                                                                       | Evidence supports the specific atomicity and recovery guarantees claimed for the chosen persistence unit                                                                                               |

_Table 9. Proposed migration gates. G0 includes authorized Stage A; the Echo implementation stages remain a proposal for the owner._

G3 is an integration pilot, not a declaration of complete Ambyte conformance. It must have bounded access and resource limits, retain the result and dependencies it actually observed, and disclose which semantic evidence is still missing. A successful empty patch must not be silently dropped or attributed to an invented node anchor. If the chosen invocation genuinely requires an anchor, that requirement belongs in its contract; otherwise admission and receipt scope must accommodate the actual invocation identity.

The supplied draft abbreviates the retained package as `a2ae35d3...`; that is not an executable pin. G0 must replace it with the full identity and retained bytes before an acceptance test depends on it. Missing, wrong-type, and oversize behavior must also be explicit for the pilot's chosen profile, even where the production successor tariff is unfinished.

Avoid an apparently harmless universal-root-key migration. Before reservation, it makes coverage vacuous. After reservation, all candidates sharing the root contend, potentially selecting only one per tick. It can be a deliberately conservative temporary profile, but it is neither performance-neutral nor evidence that the final adapter is sound.

Every externally visible change needs an explicit compatibility boundary: new refusal precedence, observation fields, budget units, key deferral, and public API gating can change behavior before the final migration step. Old records continue to replay under their recorded versions. See the [version policy section](#how-this-design-reads-under-echos-version-policy). Completion means the named gates are demonstrated, not that a sequence of patches compiled.

## B5. Receipts, evidence, and replay

Record what happened to each candidate and what evidence exists for that disposition. The normal observation digest binds the observation's fields; a separate canonical host record binds that digest to the plan, invocation, parent, and version context. Do not quietly change the normal-observation hash to absorb host context.[^review]

The proposed contextual record needs the following fields, with exact encodings and retention rules defined by the host profile.

| Field group        | Required content                                                                                                                                                           |
| ------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Subject            | Package and plan digest, installed operation coordinate, canonical invocation identity, admission identity, and recorded ingress identity                                  |
| Parent             | The evaluated basis identity and the exact parent identifiers needed by the profile, distinguishing state root, causal commit, and frontier position                       |
| Versions           | Plan format, primitive semantics, observation encoding, tariff, key/address profile, evaluator/program profile, and host settlement profile                                |
| Accounting context | Computed `U`, delegated semantic `B`, and separately typed internal resource limits, where applicable                                                                      |
| Result evidence    | Normal observation and digest, tagged legacy result, host obstruction, invariant diagnostic, or void-attempt record, according to the result category                      |
| Host evidence      | Actual-access/footprint evidence and digest, disposition, reservation blockers where relevant, and capacity facts sufficient to reproduce the decision                     |
| Settlement link    | The selected receipt or outcome-row identity and its sealed tick/member coordinate; reconcile the schema with the pinned bridge design and any confirmed receipt decisions |

_Table 10. Contextual evidence. Retaining hashes alone is insufficient when replay needs the underlying canonical inputs and evaluated parent._

Reconcile this record with the reported flyingrobots/echo#1027 receipt and digest design, and with any owner rulings confirmed in the pinned decision records, before implementation. Preserve fixed-only and legacy compatibility where already required. See the [version policy section](#how-this-design-reads-under-echos-version-policy). A new profile must define exactly when a candidate counts as selected for a digest-domain rule; key deferral before evaluation must not accidentally inherit the meaning of a different selection stage.

### Evidence by disposition

A capacity deferral differs from a key deferral because evaluation has already completed. This distinction must survive both the in-memory model and durable recording.

| Disposition                                     | Authoritative evaluation evidence                                                   | Intent and effect treatment                                                                       |
| ----------------------------------------------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| Admission refusal                               | No Ambyte evaluation observation                                                    | Record the applicable admission outcome; never enqueue it as admitted work                        |
| `RefusedStale`                                  | No evaluation observation                                                           | Terminal under the exact-basis profile; no effects                                                |
| `DeferredKeys`                                  | No evaluation observation                                                           | Pending; not evaluated in this tick                                                               |
| Complete language failure                       | Complete normal observation, including charge, reads, and any staged proposal       | Terminal `Failed`; no proposal effects settle                                                     |
| `DeferredCapacity`                              | Complete observation and applicable footprint evidence                              | Pending; no effects settle; retain the completed charge                                           |
| Successful commit, including a read-only result | Complete observation, or an explicitly tagged legacy result                         | Terminal success; settle exactly the validated proposal, which may be empty                       |
| Host obstruction                                | Versioned obstruction evidence; any completed observation is retained if one exists | Terminal or pending according to the explicit O2 mapping                                          |
| Invariant violation                             | Separate diagnostic, not a normal observation                                       | No effects from that candidate; batch policy and affected intent states follow O10                |
| Infrastructure fault                            | No authoritative partial observation                                                | Void attempt; pending under the reference behavior; diagnostic counters are not a semantic charge |

_Table 11. Disposition and evidence. A host decision may prevent settlement without erasing an already complete observation._

Adopted O10 overrides the rows of Table 11 for the peers of a violation. When a selected candidate reports an invariant violation, the affected atomic settlement unit settles nothing. Only the violating intent is refused terminally. Every other evaluated candidate in that unit is aborted: no outcome is recorded for it, it stays pending, and it keeps its completed observation. That includes a candidate whose evaluation ended in a complete language failure or would have committed, so the "Terminal `Failed`" and "Terminal success" treatments apply only when the unit is not aborted. O13 (flyingrobots/echo#1042) defines the atomic settlement unit in Echo. See the [decision record](one-admission-path-decisions.md#what-changed-in-the-ambyte-oracle).

Whether every deferral is included in a `TickReceipt`, a versioned outcome row, or another durable scheduler record is a schema decision. The required property is that the recorded selection and settlement decisions can be reproduced; the record must not claim an observation where evaluation never occurred or discard one merely because capacity was unavailable.

### Recovery

Recovery reconstructs the same candidate sequence, parent, immutable admission context, package, and profile versions. It reruns the appropriate evaluator and the same deterministic selection and settlement rules, then compares the evidence appropriate to each result category. For a normal Ambyte result that includes the observation digest and access evidence; for an obstruction or violation it follows the separately defined encoding and policy.

Recorded infrastructure interruptions remain void decisions during replay; recovery need not recreate a physical timeout, and a now-successful evaluation cannot retroactively turn a void attempt into a past commit. The protocol must preserve the recorded incomplete-attempt decision while revalidating completed deterministic evidence. Diagnostic execution prefixes are not subject to the normal-observation equality law.

Recovery does not resubmit the invocation as a new intent or recompute it against the latest parent. A pending capacity-deferred intent is checked for staleness when next considered; if another candidate changed its named parent, the exact-basis profile refuses it rather than silently rebasing it. A genuine resubmission uses a new intent and basis identity.

Treat mismatched retained context, modified evidence, unavailable historical inputs, and unsupported historical versions as explicit recovery failures. Digest comparison detects a mismatch; it does not supply the missing inputs or establish that the original evaluation was correct.

## B6. Keys, footprints, capacity, and determinism

Declared keys select work; actual access records validate the declaration. Capacity then chooses which successful proposals can settle. These are separate contracts and must remain separately testable.

### Keys and actual accesses

The key function is part of the admitted definition and depends on recorded invocation data and immutable admission facts allowed by the profile. It performs no graph lookup or runtime rule matching. Key rendering, key count, and overlap work must have explicit bounds; pre-evaluation work is not free merely because it is outside the semantic tariff.

The key adapter must give canonical identities to nodes, attachments, edges, absent slots, and range dependencies across relevant warp and type namespaces. It must preserve distinctions that matter to conflicts and define component encoding without ambiguous concatenation. The compiler's key function and Echo's recorder must use the same interpretation. A lookup whose selector comes from mutable basis data requires a separately justified conservative declaration or remains outside the supported profile.

Coverage checks every required recorded dependency and proposal target against the declared keys. Where host validation reads affect acceptance, the profile must also account for those dependencies in its host footprint. Present and absent reads are both conflict-relevant. Duplicate effect occurrences remain in the proposal even when a footprint uses a set of targets.

For the prefix-key model, the soundness obligation is that disjoint declared keys imply no write/read or write/write interference. It does not require the converse: conservative keys can serialize operations whose actual footprints would not conflict. Node and range aliases must satisfy the implication under the same adapter, rather than only in a string-path test.[^review]

Retain Echo's actual-footprint comparison as a defensive check until the adapter and recording obligations are established. A conflict between candidates with disjoint, validated keys exposes a defect in the mapping, recorder, evaluator, or validation assumptions. It must fail closed under O10; it is not an ordinary application contention outcome to conceal behind the old conflict label.

### Capacity

The reviewed reference harness counts **effect occurrences** after duplicate-target validation. Echo's reported operation limit counts patch operations. Those units are not automatically equal: one semantic effect may lower to several patch operations. A charge limit is yet another quantity.[^review][^survey]

Recommend effect-occurrence capacity for the new profile that claims the reference D4 behavior, with separate bounded backend resource controls. Choosing patch-operation capacity is viable only as an explicitly named Echo profile with its own expected decisions and lowering contract. Do not describe it as an unchanged implementation of the reference capacity unit.

O14 must also settle whether a non-fitting candidate is skipped while later fitting candidates are considered, or whether it blocks the remainder of the batch. The retained reference behavior skips it; an indivisible proposal larger than every allowed tick needs a defined admission or failure policy rather than indefinite accidental deferral. Key contention likewise needs a stated liveness policy if eventual service is promised; determinism alone is not a starvation bound.

Keep the candidate limit, key-processing limit, blocker/evidence bounds, patch limits, and semantic budget distinct. Key reservation does not prove that all comparison costs disappear or become cheaper. Any performance claim needs measurements on the chosen representation.

### No-effect execution and identity

A read-only success has an empty effect proposal and zero effect-occurrence capacity demand. It can still have a value, dependencies, semantic charge, and a final outcome that must be recorded. Its application state root may remain unchanged while a causal commit identity or frontier position changes.

O11 must say separately what changes in application state, parent/commit identity, tick sequence, and durable evidence. It must also determine how repeated identical results receive unambiguous outcome identities. The old oracle's behavior of keeping the parent when no writes occur is characterization evidence, not a complete persistence rule for Echo.[^review]

### Atomicity and durability

O13 must name the atomic unit: for example, one head's settlement, or a wider group if the actual protocol supports it. The proposed invariant is that readers observe either the parent or the accepted successor, and that published receipts and outcomes agree with the durable decision.

Specify the commit point and the ordering of private patch construction, state visibility, WAL durability, receipt publication, and outcome delivery. An undo journal on a returned WAL error supports in-process rollback; it does not by itself prove crash recovery or prevent a concurrent reader from seeing an intermediate state. Test process interruption and visibility at the relevant boundaries instead of inferring them from the existence of undo code.

### Determinism

For complete admitted executions, decisions should be functions of the frozen ingress, parent, context, and versions. That property requires deterministic evaluators and adapters, retained reservations, specified error precedence, and ingress-ordered settlement. Worker count and completion order then become implementation choices that the acceptance suite can vary.

Infrastructure availability remains a distinct input to whether an attempt completes at all. A timeout does not furnish an alternative authoritative observation. The design must record or retry void attempts according to the chosen host policy without turning nondeterministic resource pressure into semantic disagreement.

## B7. Native rules

Native rules cannot satisfy the target merely by being wrapped in an Action. The surveyed code has three material differences: matcher-based dispatch, execution against live state, and footprint enforcement that depends on build configuration.

The owner has ruled out runtime discovery through matching. `enqueue_first_matching_command` (`engine_impl.rs:3029`) matches at one event node rather than searching the whole graph, but it still selects the rule by running matchers. An adapted invocation must name the operation or rule explicitly and dispatch without that discovery step.

The footprint closure also cannot simply become the declared-key function. A closure that consults a state view is unsuitable for the proposed graph-independent reservation stage. Preserve any needed state-dependent validation separately and supply a bounded key declaration from admitted invocation data.

If native execution must survive, its adapter needs all of the following properties before it joins the common authority.

| Obligation                      | Required evidence                                                                                                        |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| Explicit dispatch               | The invocation identifies the rule; no matcher chooses application work                                                  |
| Declared keys                   | A bounded, canonical key function that uses only allowed immutable inputs                                                |
| Frozen evaluation               | Every read uses the frozen parent; no ambient or live mutable state influences the result                                |
| Buffered effects                | Execution returns a proposal and cannot mutate application state directly                                                |
| Complete access enforcement     | Required accesses are recorded and checked in release configurations as well as tests                                    |
| Versioned results and resources | Failures, limits, observation status, and replay semantics are explicit                                                  |
| Honest Ambyte claim             | If claimed, the program has specified semantic events, a tariff, and a sound bound rather than an arbitrary fixed charge |

_Table 12. Native adaptation obligations. An always-on footprint guard helps enforcement but does not by itself produce complete Ambyte read dependencies._

Recommend adaptation only for native operations with a concrete continuing production need and a demonstrable fit to these constraints; otherwise retire them after callers migrate. A temporary legacy lane can keep a migration operational, but it remains an acknowledged exception with a retirement gate. It cannot satisfy the final “one production path” requirement while it continues to bypass the common authority. See the [version policy section](#how-this-design-reads-under-echos-version-policy).

## B8. Risks and limits

The primary risks are contract changes, incomplete evidence, and overclaiming compatibility. The proposal should expose them as work with completion criteria rather than bury them in a final implementation step.

| Risk or limit                            | Consequence and treatment                                                                                                                                                                            |
| ---------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Changing terminal conflict into deferral | Alters intent lifecycle, outcomes, replay, and liveness; version it and retain old behavior for old records. See the [version policy section](#how-this-design-reads-under-echos-version-policy).    |
| Unsound or overbroad keys                | Runtime coverage must refuse uncovered accesses; overbroad keys can serialize work without being unsound                                                                                             |
| Semantic versus physical budgets         | Passing the tariff does not guarantee environmental completion; classify resource failures without changing semantic prices                                                                          |
| Missing compiler `U`                     | A ceiling or reference calculation cannot complete the compiler/runtime conformance chain                                                                                                            |
| Missing dependency evidence              | Correct output and read counts do not establish the actual read identity                                                                                                                             |
| Proposal/patch divergence                | A validated semantic result is unsafe to settle unless lowering preserves its effects exactly                                                                                                        |
| Unpinned newer sources                   | The survey and named tests are not reproducible until their commits, artifacts, and command results are retained                                                                                     |
| Profile proliferation                    | A common pipeline may support legacy profiles, but each needs explicit admission, receipt, and replay behavior. See the [version policy section](#how-this-design-reads-under-echos-version-policy). |
| Incomplete host witnesses                | Successful in-memory tests do not establish crash durability, multi-head atomicity, or receipt-only identity                                                                                         |

_Table 13. Material risks. Each limits a particular claim rather than invalidating the usefulness of the staged work._

This edition does not design node creation and D5, complete flyingrobots/echo#837 semantics for new program kinds, resolve flyingrobots/echo#819, admit arbitrary basis-derived selectors, publish tariff coefficients, or provide compiler-computed bound evidence. It also does not independently verify current PR status or claim that the new Echo implementation exists.

## B9. Acceptance and falsification

Separate standalone semantic comparison from scheduler and persistence conformance. Each result must identify its source revisions, package digest, profile versions, commands, and retained outputs. Names reproduced from the draft below identify tests to locate or implement, not tests this edition has executed.

### W9 component evidence

Keep the five-byte `node-atom-read` fixture, but do not rely on it alone to distinguish tariffs. A flat price of five can accidentally equal one unit per byte for five bytes; when `M = n`, maximum-based and delivered-based formulas can also coincide. Record the actual result, including a pass if that is what the evidence shows.[^pricing]

Use a discriminating matrix. The values below use **test-only** coefficients `a = 7`, `b = 3`, not an adopted production tariff. They show the read contribution only; whole-plan charge must include every charged semantic event in the retained artifact.

| Case                                                | Read charge                          | Read bound                                    | Assertion                                                                          |
| --------------------------------------------------- | ------------------------------------ | --------------------------------------------- | ---------------------------------------------------------------------------------- |
| `M=8, n=1`                                          | `10`                                 | `31`                                          | Baseline with slack                                                                |
| `M=8, n=5`                                          | `22`                                 | `31`                                          | Increasing delivered size by four changes charge by `4*b`, not the bound           |
| `M=16, n=5`                                         | `22`                                 | `55`                                          | Increasing the maximum changes the bound, not actual charge                        |
| Empty success, `M=8`                                | `7`                                  | `31`                                          | A successful lookup still pays the base fee                                        |
| Defined missing or wrong-type read failure, `M=8`   | `7`                                  | `31`                                          | Preserve the profile's code and absent/present dependency; no payload contribution |
| `n=M=8`                                             | `31`                                 | `31`                                          | The read contribution reaches its envelope                                         |
| `n>M`                                               | Pending the specified oversize rule  | No valid success beyond the admitted envelope | Pin classification, precedence, dependency, and charge before final acceptance     |
| Two active reads of five bytes each, `M=8` per read | `44` total                           | `62` total                                    | Charge twice even if fetches or dependency addresses are deduplicated              |
| Five-byte read followed by a failed guard           | Retain the read's `22`               | Read contribution remains bounded by `31`     | Later failure does not refund earlier work                                         |
| Read prevented from firing                          | `0`                                  | According to the whole-plan bound             | No logical read event, dependency, or charge is invented                           |
| Identical payload at two typed addresses            | Same payload price at either address | Same bound when maxima match                  | The actual address dependency distinguishes the evaluations                        |

_Table 14. Read-pricing discriminators. These are parameterized test expectations, not a complete event tariff or a claim that the tests already pass._

Derive whole-plan expectations by hand from the pinned event inventory, including constants, calls, and structural events where charged. A missing read can deactivate dependent comparison or `require` events while independent strict work remains active. Compare outcome, ordered proposal, canonical reads, exact charge, bound evidence, and canonical encoding separately before using the digest as a compact check.

The main successful witness expects the five returned bytes, exactly the actual typed address dependency, and an empty effect proposal. A read count or fixture-derived address is insufficient. The complete accounting claim also needs compiler-produced `U`; use `U_reference` honestly until it exists.

### Calibrated mutants

Each mutant must be rejected by the component check it is intended to exercise. Derived digest checks may also fail; “exactly one assertion fails” is not the correct requirement.

| Mutant                                | Construction                                                                                                             | Required detection                                                              |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------- |
| Wrong semantic charge under the bound | Change only the primary charge in a slack case, keep it within `U`, and recompute the digest consistently                | Exact-charge comparison fails despite `C ≤ U`                                   |
| Charge the declared maximum           | Use `n < M` and substitute maximum-based read charge                                                                     | Delivered-size pricing check fails                                              |
| Read the neighboring address          | Give both addresses identical payloads and execute the wrong logical access; keep derived evidence internally consistent | Actual dependency identity check fails despite correct returned bytes and count |
| Wrong missing-atom code               | Run an absent-address case that reaches the failure path and substitute the wrong code                                   | Failure identity check fails                                                    |
| Lost duplicate effect                 | Supply two effects for the same canonical target before any footprint deduplication                                      | Duplicate-target rejection fires before capacity                                |

_Table 15. Mutation calibration. A consistently recomputed digest prevents a generic integrity failure from standing in for the intended semantic check._

These mutants establish that the checks can detect the named defects. They are separate evidence from reproducing an existing Echo disagreement.

### Tick, recovery, and authority witnesses

Port the reported oracle scenarios into the selected Echo profile, preserving the behavior each scenario distinguishes. Add the new witnesses required by the repaired design.

| Obligation                                 | Witness to retain or implement                                                                                                                                                                                                                                       |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| One frozen parent and one successor        | `n1_two_fitting_proposals_settle_in_one_transition`, with operations whose results observe the parent and cannot see another candidate's draft                                                                                                                       |
| Stale before contention                    | `n2_stale_candidate_is_refused_before_key_contention` and `n2_stale_candidate_before_fresh_does_not_block_key`                                                                                                                                                       |
| Keys before evaluation                     | A deferred conflicting candidate never invokes its evaluator; repeat with reversed worker completion order                                                                                                                                                           |
| Reservations survive unsuccessful attempts | A selected language failure, void attempt, or capacity deferral does not free keys for a second selection pass                                                                                                                                                       |
| Coverage                                   | `host_refuses_a_proposal_outside_its_keys`, plus absent, range, typed-identity, and failed-observation coverage cases                                                                                                                                                |
| Duplicate precedence                       | `n3_separate_writes_to_one_target_are_a_key_conflict`, `duplicate_target_is_refused_at_settlement`, and `duplicate_target_is_refused_before_capacity`; include zero remaining capacity                                                                               |
| Violation policy                           | Locate the reported `host_settles_a_violation_as_its_own_outcome`, then revise expectations to the adopted O10 policy rather than treating the test name as the ruling                                                                                               |
| Capacity order                             | `w7_capacity_in_ingress_order_when_finishing_in_order`, its reversed counterpart, and the reported completion-order mutant                                                                                                                                           |
| Capacity evidence                          | A capacity-deferred candidate retains its complete observation and charge; a key-deferred candidate has neither                                                                                                                                                      |
| Reconsideration and resubmission           | `w8_second_edit_is_refused_stale_when_next_considered` and `w3_resubmitted_intent_against_new_basis_succeeds`                                                                                                                                                        |
| Key semantics                              | `ancestor_and_descendant_keys_conflict_either_way` and `keys_cover_by_path_components`, extended to actual Echo slot and range identities                                                                                                                            |
| Capacity scan and no-effect identity       | Keep `gap_capacity_skips_a_candidate_that_does_not_fit` and `gap_commit_without_effects_keeps_the_parent` as characterization until O14 and O11 define the intended outcomes                                                                                         |
| Refusal, void, and rollback                | `l4_refused_and_void_ticks_leave_store_unchanged`, plus mixed successful/void batches and an actual WAL-error path                                                                                                                                                   |
| Durability and visibility                  | Crash/restart around each commit boundary; concurrent readers never see an intermediate patch; published outcomes agree with recovered state                                                                                                                         |
| Compatibility                              | Fixed-only golden records, supported mixed-profile ticks, range conflicts, 128/129 backend boundaries where applicable, recovery tamper refusal, and historical-version replay. See the [version policy section](#how-this-design-reads-under-echos-version-policy). |
| Exclusive authority                        | All discovered ingress paths, public APIs, feature combinations, and recovery paths cannot bypass the common production commit capability                                                                                                                            |

_Table 16. Host acceptance obligations. Existing test names are author-reported; new scenarios are requirements, not passing results._

A passing standalone comparison supports standalone semantic evidence. A passing tick witness additionally supports the tested admission and settlement behavior. Full-profile claims require the matching bound, encoding, failure, identity, authority, and persistence evidence; the scopes should be stated in the result, not inferred by the reader.

## B10. Decisions requested

The owner decides the Echo integration policy. **The owner adopted the recommendation on every decision in this table on 2026-11-29.** The [decision record](one-admission-path-decisions.md) holds the adopted text, including O10, which supersedes Ambyte host ruling 5. None is implemented. The table keeps the alternatives and the evidence each decision needs. O1–O9 retain the original draft's identifiers; O10–O14 expose missing or overloaded choices. They are local proposal identifiers, not allocations in Echo's upstream ADR registry.

The options below preserve the settled Ambyte contract. Where an alternative changes a reference host rule, it must name a different profile rather than claim the same conformance result.

| ID  | Decision and alternatives                                                                                                                                               | Recommendation and reason                                                                                                                                                                                       | Gate and required evidence                                                                                                                                                         |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| O1  | **Native rules:** adapt explicitly named operations, retire them after migration, or retain a temporary separate lane                                                   | Adapt only operations that still have a production need and can meet B7; otherwise retire them, because a permanent bypass contradicts the owner's requirement                                                  | G6; caller inventory and release-mode confinement/access tests                                                                                                                     |
| O2  | **Validation outcomes and precedence:** classify each check as language semantics, host obstruction, or invariant failure, rather than applying one blanket translation | Use a per-code matrix and validate coverage even on failed observations; external preconditions and broken admission assumptions are different facts                                                            | G1/G4; matrix specifies terminal/pending state, evidence, priority when checks coincide, and replay behavior                                                                       |
| O3  | **Conflict migration:** version new key deferral while retaining old terminal records, or change existing workloads' outcome rules                                      | Use D3 deferral for the Ambyte profile and historical semantics for old records; terminal key conflict cannot claim D3 conformance                                                                              | G4; lifecycle, blocker, replay, and stated liveness tests. See the [version policy section](#how-this-design-reads-under-echos-version-policy).                                    |
| O4  | **Dependency-scoped validity:** retain it for designated legacy profiles, or migrate all kinds to exact basis                                                           | Keep it scoped to its existing supported legacy profiles while the new Ambyte profile checks exact basis; a common pipeline does not require identical validity semantics                                       | G1/G4; versioned admission and stale-before-keys tests. See the [version policy section](#how-this-design-reads-under-echos-version-policy).                                       |
| O5  | **Capacity unit:** semantic effect occurrences, derived patch operations, or charge                                                                                     | Use effect occurrences for reference-profile D4; patch limits remain separate resource controls, while other units require explicitly different profiles                                                        | G1/G4; include a lowering where one effect needs multiple patch operations                                                                                                         |
| O6  | **Bounded-read program and invocation:** a first-class bounded-read variant, or a zero-mutation effect-program wrapper                                                  | Prefer a first-class variant for the narrow retained artifact unless the wrapper demonstrably preserves its events and identities; define actual addressing rather than inventing an anchor                     | G1/G3; canonical decode, admission, scope, missing/type/size, and replay vectors                                                                                                   |
| O7  | **Semantic budget and internal limits:** add independently typed limits, or replace existing budget fields                                                              | Preserve legacy vector budgets and add an explicit scalar semantic budget for the new profile; operational guards must not redefine charge or turn environmental faults into language failures                  | G1/G4; checked `U ≤ B`, overflow rejection, exhaustion classification, and historical replay. See the [version policy section](#how-this-design-reads-under-echos-version-policy). |
| O8  | **Fixed/native result semantics:** retain tagged Echo results, or specify complete Ambyte plans and observations                                                        | Keep tagged legacy results initially; adopt Ambyte observations only with defined events, failures, prices, and bounds, because a uniform record shape cannot establish semantic equivalence                    | G2/G4; fixed-only compatibility and independent conformance vectors for any later conversion. See the [version policy section](#how-this-design-reads-under-echos-version-policy). |
| O9  | **Host façades:** keep delegating wrappers, fold them, or remove one                                                                                                    | Enforce one authority first and retain compatible delegating façades unless their removal has a concrete benefit; two types alone do not create a bypass                                                        | G6; public API and feature-gate audit. See the [version policy section](#how-this-design-reads-under-echos-version-policy).                                                        |
| O10 | **Invariant violations:** abort the affected settlement attempt, or isolate one candidate                                                                               | Prefer aborting the affected atomic settlement unit for unexplained invariant faults; isolation requires evidence that the fault cannot invalidate peers' selection or validation                               | G1/G4/G7; define affected intent states, diagnostic format, deterministic policy, and mixed-batch fault tests                                                                      |
| O11 | **No-effect identity:** a receipt-bearing commit that advances the named parent, or a stable evaluation basis with separate durable outcome recording                   | Preserve a distinct durable receipt/tick identity; if the existing basis is the receipt-bound commit, advance it and test resulting staleness, while stable-basis recording needs an explicit separate protocol | G1/G3; test state root, parent, frontier position, receipt identity, and recovery independently                                                                                    |
| O12 | **Slot/key adapter:** canonical typed component paths, or a richer versioned resource algebra                                                                           | Start with the smallest representation that demonstrably covers node, attachment, edge, absence, and range conflicts; do not force a range into an unsound path spelling                                        | G1/G4; canonical vectors, alias cases, and disjoint-keys/non-interference witnesses                                                                                                |
| O13 | **Atomic and durable unit:** per-head settlement, or coordinated multi-head settlement                                                                                  | Claim and test the actual transaction boundary; prefer a bounded per-head contract unless cross-head atomicity is required and implemented                                                                      | G1/G7; commit-point protocol, WAL failures, crashes, visibility, and outcome-publication tests                                                                                     |
| O14 | **Capacity scan:** skip a non-fitting candidate and consider later candidates, or block the remaining batch                                                             | Skip under the reference behavior; specify how permanently oversized proposals are prevented or resolved, and state the liveness policy rather than assuming fairness                                           | G1/G4; oversized candidate followed by fitting work, exact-fit boundary, and pending-status tests                                                                                  |

_Table 17. Decisions requested. Each recommendation names the choice, its alternative, and the evidence needed before implementation or conformance claims._

G0 can proceed under the existing Stage A authorization. The first bounded-read pilot depends on O2, O6, O7, O11, and O13, plus the applicable version/receipt contract. The full profile additionally depends on the key, capacity, and invariant decisions. The final one-path claim also depends on closing the native and direct-commit bypasses under O1 and O9.

flyingrobots/echo#1037 reconciles these identifiers with the repository's existing ADRs and with flyingrobots/echo#1027. Implementation work is recorded separately from the rulings, and no item is marked implemented by this edition.

## Appendix A. Editorial changes

This is a substantive edit rather than a copyedit. The table makes the changes to the proposal visible so the owner can review the reasoning directly.

| Source draft                                                              | Editor's change                                                                                    | Reason                                                                   |
| ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| Six routes described as six admission paths                               | Classifies production commit paths, the direct seam, and read-only surfaces separately             | Counts the authority problem accurately                                  |
| “Nothing here is decided”                                                 | Separates settled accounting, pricing basis, and Unit behavior from open Echo policy               | Preserves existing decisions                                             |
| Source survey presented as newly established code facts                   | Attributes Echo claims and preserves their locators; pins the historical material actually checked | Avoids turning a document edit into a fictitious fresh repository audit  |
| Fixed terminal `RefusedViolation` stage                                   | Adds a distinct violation result and open host policy                                              | The reviewed contract does not adopt that reaction                       |
| Infrastructure faults omitted from settlement phases and intent lifecycle | Makes void-attempt handling explicit and preserves reservations                                    | Prevents partial results from becoming authoritative                     |
| Mandatory observation plus independently returned patch                   | Uses tagged result categories and one validated proposal-to-patch boundary                         | Makes failure categories representable and avoids competing authorities  |
| `C ≤ U ≤ B` without exact price equality                                  | Restores `C_runtime = C_specified`, compiler-bound provenance, and tariff/version boundaries       | Staying below a ceiling is insufficient conformance                      |
| All deferred candidates described as observation-free                     | Distinguishes key deferral from capacity deferral                                                  | Completed evaluation evidence and charge must survive capacity rejection |
| Duplicate targets checked through footprints                              | Checks the ordered proposal before normalization                                                   | Sets can erase duplicate occurrences                                     |
| Empty-patch behavior bundled with capacity                                | Separates state root, causal parent, tick identity, and durable receipt policy                     | Unchanged state does not establish unchanged parent identity             |
| Root keys and a native adapter presented as small, neutral steps          | States serialization consequences and the full native adaptation obligations                       | Renaming existing machinery does not establish the new contract          |
| “Exactly one assertion” per mutant                                        | Requires intended component detection and adds the pricing decision's discriminating fixtures      | Derived digests may also change, and five-byte prices may coincide       |
| “One change per step” migration                                           | Replaces it with decision gates and observed exit criteria                                         | Makes compatibility and completion reviewable                            |
| Validation mapping pointed to O6                                          | Corrects it to O2 and splits missing decisions into O10–O14                                        | Removes an incorrect cross-reference and exposes unresolved dependencies |

_Table 18. Substantive editorial changes. Recommendations remain proposals even where the corrected distinction is required by the existing contract._

The source draft's useful route inventory, code locators, named witnesses, and central Action-batch direction are retained. The strengthened edition makes the limits of each claim visible at the point where it matters.

## Appendix B. Evidence still required

The proposal can guide work now, but the following missing evidence blocks specific implementation or conformance claims.

| Missing evidence                              | Smallest useful next step                                                                                                                                  |
| --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Full Echo survey identities and source diff   | Retain the full `d35b68a2` resolution and the exact diff showing the test-only additions                                                                   |
| Complete production route census              | Read `coordinator.rs:3499`, `:3622`, `:3653`, and `:3731`, trace their callers, and audit feature-gated commit capabilities                                |
| Current flyingrobots/echo#1027 decision state | Pin the complete PR commit and records identifying which owner decisions are adopted, including receipt, scope, digest, and WAL compatibility requirements |
| Newer specification and oracle                | Pin the Unit-corrected revision, actual typed-atom encoding profile, reported witness definitions, and their observed results                              |
| Emitted artifact and compiler bound           | Retain the full package digest and bytes; establish whether the compiler computes `U`, merely omits it, or only emits a declared ceiling                   |
| Real logical dependency output                | Capture accesses from the actual evaluator and demonstrate present, absent, typed, and range identities as applicable                                      |
| Existing read-only tick identity              | Run a no-operation Action through submission, receipt creation, WAL, and recovery; compare each identity separately                                        |
| Exact meter behavior                          | Record per-event counter semantics and compare with independent tariff expectations without relabeling counters                                            |
| Crash and visibility behavior                 | Exercise the real persistence boundary; do not substitute an in-memory undo test                                                                           |

_Table 19. Outstanding evidence. These are named work items, not conclusions inferred from missing data._

The next implementation report should say which gate passed, identify its evidence, and state the remaining claim boundary. “Standalone evaluator matches this observation,” “the scheduler admitted and ran it,” and “the durable host profile conforms” are different conclusions.

## References

The references distinguish the supplied survey from the historical specification and the settled pricing decision. No live Echo code or PR review was performed for this edition.

[^survey]: [1] Claude, agent draft, “Echo: one admission path into the tick,” unpublished, November 29, 2026. Supports the attributed route survey, Echo file locators, flyingrobots/echo#1027 description, and reported newer witness names; its unpinned and unread areas remain identified in this edition.

[^review]: [2] Ambyte project, “Ambyte core semantics v0,” `docs/SPEC_ambyte-core-semantics-v0.md`, reviewed repository revision `1832b0ac5f8ede05cac03ac296cbdbbd23f4ad0f`, especially §§4.1–4.4 and 6.1–6.5, with `crates/ambyte-oracle/src/harness.rs`. The current text is on the [`design/ambyte-language` branch](https://github.com/flyingrobots/amblicit/blob/a719599b/docs/SPEC_ambyte-core-semantics-v0.md). Supports the historical observation, violation, void, reservation, capacity, and unresolved host-policy distinctions; it does not establish the newer oracle's current behavior.

[^pricing]: [3] “W9 read pricing decision,” November 29, 2026, [accepted decision record](https://github.com/flyingrobots/amblicit/blob/a719599b/docs/design/ambyte-w9-read-pricing-decision.md). Supports logical-payload pricing with a positive lookup fee, the static envelope, the scoped Stage A authorization, and the discriminating evidence requirements; numerical tariff publication and implementation remain separate work.

The artifact is complete as an edited proposal. Its adoption, implementation, and conformance evidence remain separately recorded outcomes.
