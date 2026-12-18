<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# ADR 0027: Separate Echo provider source integration from publication

This record was submitted as an ADR. It first landed as the semantically named `docs/architecture/promotion-waiting-room-decision.md` (flyingrobots/echo#1656) because Echo had closed its numbered ADR archive after record 0026. On 2026-12-07 the owner ruled that it continues the archive as ADR 0027 and keeps its existing provenance (owner rulings 2026-12-07, D13). This is a single explicit exception: the archive stays closed to any other new number, and the [documentation standards](../DOCUMENTATION_STANDARDS.md) otherwise still apply. The text below is unchanged apart from this note, the heading and relative links. File history is preserved through the rename.

- **Status:** Accepted (owner, 2026-12-07); operationally effective only after the section 13 activation gates and section 14 witnesses pass
- **Date:** 2026-12-07
- **Tracking:** [flyingrobots/echo#1336](https://github.com/flyingrobots/echo/issues/1336)
- **Accepted specification:** [RFC: Echo promotion waiting room, Editor's Edition](../architecture/promotion-waiting-room-rfc.md), which supersedes the original draft

## Context

Echo commits its WebAssembly lowerer and verifier, their package and manifest, and promotion metadata to `main`. Existing per-PR promotions require repeated G4 builds, generation, review and integration. The source RFC reports roughly one-hour G4 runs and recurring invalidations and contention, delaying the Jim delivery graph. Consumers depend on exact promoted Echo commits. The submitted design introduces a protected `promotion-queue` to admit source changes without writing generated artifacts and a promotion PR to publish a batch.

The architecture is appropriate, but the original proposal does not fully specify reconciliation, actual integration-candidate enforcement, transaction-wide ownership, or external dependency revalidation. A merge commit also makes pending queue ancestry reachable from `main`, so publication eligibility must be defined independently of ancestry alone.

## Decision

Accept the Editor's Edition of the RFC as the normative design for #1336, subject to the activation and acceptance witnesses in that revision. The original draft is superseded by the revised specification. No implementation or gate is deemed complete by this acceptance.

### D1 — Event-driven cadence: accept A with amendments

Promote when the first of the following becomes due: a verified downstream critical-path need, the oldest unsettled admission reaches 24 hours, five unsettled source admissions accumulate, or a maintainer requests a nonempty flush. These are initial dispatch thresholds, not guarantees of completion time. Persist and deduplicate triggers, including age triggers without new pushes. Freeze a finite batch prefix; later arrivals wait for the next batch. Preserve original admission age across retries and reverts.

Enforce one publication claim for the whole transaction, including urgent direct publication, through verified publication and reconciliation or a safely fenced terminal transition. A G4-only lock is not sufficient. Escalate repeated base invalidations rather than allow indefinite retries or waive gates.

### D2 — Upstream publication checks: accept A with amendments

Verify the effective external input closure when an entry is admitted, and revalidate it on the actual publication candidate. Source inputs MUST identify an exact immutable commit and satisfy the trusted upstream default-branch publication rule. Inputs that require a named release MUST also satisfy that release contract, including artifact identity; vendored and other artifact inputs require their corresponding immutable provenance and content checks. Refuse mutable, unpublished, unknown, unavailable-for-verification or otherwise invalid inputs. Upstream publication is a prerequisite, not a promise that a later promotion can satisfy it.

### D3 — Taskalisk execution: accept A with amendments

Taskalisk schedules and coordinates the promotion; it does not authorize correctness or publication. Trusted Echo CI, protected integration and authoritative read-back supply that authority. Use existing credentials and normal reviews. A maintainer MAY recover or execute the same protocol without bypasses. Do not reopen #1340 merely to automate the queue.

### Binding architecture and correctness constraints

1. **Mainline contract:** every newly published first-parent commit on `main` MUST have valid current provider artifacts and applicable evidence. Pending ancestors inherited via merge are not eligible consumer pins. Current input status alone is not a publication proof. Ordinary input-neutral mainline changes may inherit valid build evidence only when the actual candidate establishes the applicable input, policy and output identities and passes the existing gates; no new batch is required solely for a new commit SHA.
2. **Admission contract:** use protected queue PRs with exact integration-candidate G4, component audits, pending rehearsal, C010, external verification and ordinary required gates. Route by effective delta against the target base, not inherited pending status; coherent mixed changes may remain atomic. Ordinary source PRs do not write generated outputs.
3. **Snapshot contract:** freeze an immutable ordered inventory and full cutoff SHA; identify the integrated mainline base, reviewed resolution and pre-generation tree. Independently prove membership and authorized source/output changes. A PR description or raw merge log cannot establish completeness.
4. **Evidence contract:** bind verified G4 outputs to the complete effective input and trusted policy identities; regenerate only from verified matching candidates. Unknown inputs and self-weakening gate changes fail closed. Reuse evidence only under an explicit, verified equivalence contract; otherwise rerun.
5. **Integration contract:** enforce that the exact checked candidate lands, with all required gates and reviews. Any relevant input change invalidates old build authorization. Merge the promotion with a merge commit, not squash or rebase. No stale-check race or bypass is acceptable.
6. **Publication and settlement contract:** read back and verify the actual first-parent merge. Consumers may relock after verified publication; the promotion task is done only after protected queue reconciliation is also read back and verified. Preserve newer admissions and the newly published generated baseline.
7. **Recovery contract:** fail closed, retain available evidence and incident records, use bounded classified retries and reviewed repair/revert PRs, and fence superseded attempts. No silent selective publication, history rewrite, or urgent-path escape hatch. A post-merge contradiction is an integrity incident, not a successful settlement.
8. **Authority contract:** independently enforced trust, exclusivity and exact-candidate integration are activation prerequisites, not implementation assumptions. Existing review, signing, G4, C010 and safety requirements remain in force.

## Rationale

The boundary between integration and publication is a correctness boundary as well as a scheduling opportunity. Reviewed source history can advance independently while the mainline continues to expose verified artifacts. Batching removes avoidable repeated writes of the same generated files and may reduce G4 churn caused by publication conflicts. A frozen inventory and durable evidence make each publication attributable and recoverable.

Admission-time upstream verification prevents known-unpublished dependencies from blocking unrelated queued work; final verification protects against changes introduced by mainline integration, mutable upstream predicates, and incomplete admission assumptions. Full-transaction exclusivity prevents two actors from both believing they hold publication authority after their G4 jobs finish. Reconciliation establishes a trustworthy baseline for subsequent work.

No optimization warrants weakening deterministic admission or exact-candidate proof. The queue may still incur serial G4 costs, and thresholds do not guarantee a deadline when safety gates block.

## Alternatives rejected

| Alternative                                                | Reason                                                                                                    |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| Per-source-PR publication by default                       | Retains generated-file contention and repeat promotion cost; retained as controlled urgent path only.     |
| Merge pending sources into main and promote later          | Breaks the mainline publication invariant and adds credential/automation concerns.                        |
| Fixed schedule or maintainer-only dispatch                 | Poor fit for consumer-critical dependencies or idle aging work.                                           |
| Check upstream publication only when publishing            | Allows known invalid dependencies into a shared queue and causes avoidable head-of-line blocking.         |
| Admission-only upstream checks                             | Does not establish the effective final candidate's dependency closure and mutable publication predicates. |
| Lock only the G4 job                                       | Leaves unprotected publication, merge and reconciliation races.                                           |
| Privileged automation or administrator bypass              | Not necessary for the adopted authority model and weakens the protected workflow.                         |
| Skip bad entries, drop G4, or reuse stale proofs for speed | Weakens ordered accounting or evidence guarantees without a separately proven equivalent contract.        |

## Consequences

### Benefits

- Consumers retain an eligible, verified publication line.
- Source changes can integrate without individually committing generated artifacts.
- A promotion carries attributable source history and verified artifact evidence.
- Taskalisk can track publication as a real downstream dependency rather than conflating it with source PR closure.
- Failures and interruptions are explicit, recoverable and observable.

### Costs and residual risks

- Queue drift, age, reconciliation, exclusive ownership and failure recovery become explicit operational responsibilities.
- A failed entry or later upstream invalidation can block a whole batch; correct through reviewed repair/revert rather than skip it.
- Exact candidate G4 checks may still serialize queue admission; throughput gains require measurement.
- Strict consumer publication eligibility requires integration work and witnesses in the Jim repositories.
- The precise trusted merge/fencing mechanism and durable evidence representation remain implementation choices; inability to demonstrate them blocks activation.

## Implementation and verification

Record D1-A+, D2-A+, and D3-A+ on #1336 (D1-A and D3-A with the amendments above). Update #1339, #1343 and #1341 implementation scopes or create narrowly scoped follow-ups as needed. Verify #1337, #1338, #1393 and the consumer refusal work against the revised contracts. Do not assume the source-reported issue states or ruleset configuration remain accurate. Keep #1340 out of scope.

The new route MUST NOT be activated until the RFC's §13 activation gates and §14 witnesses are demonstrated, including exact-candidate integration, stale-owner exclusion, upstream revalidation, consumer rejection of reachable-but-pending ancestry, and reconciliation with new arrivals. Use the existing workflow until activation is justified; any pilot MUST retain the same safety guarantees. The owner accepted this record on 2026-12-07.

Completion of #1336 means the adopted design is implemented, its mandatory witnesses pass, operational procedures and consumer contracts are documented, and read-back evidence establishes the end-to-end lifecycle. Individual tasks close only on their own verified outcomes. The promotion task's completion predicate is verified publication **and** verified reconciliation; consumer readiness attaches to verified publication (or the separately required release artifact).

## Review limitations

The record was prepared from the submitted RFC without live repository checks, rule changes, G4 runs, merges or consumer tests. Acceptance records the design only; the implementation tasks under #1336 own every claim about behavior. Issue states and ruleset configuration named here come from the source RFC and must be re-verified.
