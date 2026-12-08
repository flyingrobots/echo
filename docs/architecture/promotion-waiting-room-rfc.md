<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# RFC: Echo promotion waiting room — Editor's Edition

- **Status:** Accepted by the owner on 2026-12-07 as the normative design for #1336, together with its decision record. Not implemented: the current per-PR promotion workflow stays in force until the section 13 activation gates and section 14 witnesses pass (see [Provider component promotion](../topics/ProviderComponentPromotion.md)).
- **Source RFC date:** 2026-12-07 (UTC-date label retained from the submitted RFC)
- **Describes:** `flyingrobots/echo` at the source RFC's reported `main` revision `6d8216dc`
- **Tracking issue:** [flyingrobots/echo#1336](https://github.com/flyingrobots/echo/issues/1336)
- **Companion:** [decision record, ADR 0027](../adr/0027-promotion-waiting-room.md)

The keywords MUST, MUST NOT, SHOULD, SHOULD NOT, and MAY express normative requirements. Existing Echo correctness, safety, review, and determinism gates remain in force unless explicitly strengthened here. The decision record accepts this revision, not the original draft, which it supersedes.

## 1. Summary

Echo ships two compiled WebAssembly provider components whose bytes, package, manifest, and input digests are committed to the repository. Requiring each input-changing pull request to publish these artifacts serializes publication, creates conflicts over generated files, and repeats expensive determinism work when the integration base moves.

This RFC separates **source integration** from **publication**. A protected long-lived branch, `promotion-queue`, accepts reviewed input-changing pull requests after deterministic build and rehearsal gates. A promotion integrates a frozen prefix of that queue into `main`, regenerates the publication artifacts, and verifies the exact candidate under the existing protected merge gates. New arrivals need not wait for that promotion's publication, except where safe queue synchronization requires a temporary hold.

`main` is the publication line. Every newly published first-parent commit MUST have current, valid provider artifacts. Pending queue commits can be ancestors of a publication merge, but are not eligible publications merely because they are reachable from `main`.

The adopted policy is event-driven promotion (D1-A), publication verification at admission and revalidation at publication (D2-A+), and Taskalisk-coordinated execution with no new privileged credentials (D3-A).

## 2. Background and motivation

The provider **lowerer** turns a compiled Ambyte program into Echo's internal form; the **verifier** checks the lowered program before admission. Consumers such as `jim-editor` and Jim's `prove` workflow pin Echo commits and rely on the exact component bytes.

The submitted RFC reports that #1337 consolidated the promotion record at `schemas/edict-provider/components/v1/promotion.json`. At its reference revision, the record names the lowerer and verifier SHA-256 digests, package and manifest digests, G4 run `47741324439` built from `e0fe0ba7`, and an `inputs` digest over relevant Git trees. The supported writer is:

```sh
cargo xtask provider-components regenerate --candidates <dir> --write
```

The source describes `scripts/component-promotion-status.sh <rev>` as computing `current` or `pending` from Git trees without building. G4 independently builds the two components twice in containers and requires byte-identical outputs. Its observed duration is approximately one hour, not an audited average.

### 2.1 Observed friction

The following incidents are reported by the submitted RFC from merge-steward handoffs; they have not been independently verified for this edition.

| Pull request      | Reported behavior                                                                                                 |
| ----------------- | ----------------------------------------------------------------------------------------------------------------- |
| echo#1402 (#1393) | Initial promotion plus three further rounds after integration and review fixes, including changes under `xtask/`. |
| echo#1451 (#1125) | A review finding required another G4 run and promotion although the component bytes were unchanged.               |
| echo#1448 (#1446) | Held the promotion slot to avoid invalidation by unrelated mainline changes.                                      |
| echo#1453, #1454  | Waited behind #1402.                                                                                              |

Today, a source PR changes inputs, runs G4, commits regenerated artifacts, undergoes CI again, and merges. Conflicts over `promotion.json`, movement of declared build inputs such as `Cargo.lock`, toolchain files or `xtask/src/**`, and review findings cause repeated promotion rounds.

The waiting room eliminates the requirement for each source PR to commit publication artifacts. It does **not** eliminate the need for deterministic admission evidence or promise that G4 becomes fully parallel. If the exact queue integration candidate must be rebuilt after each admission, G4 may remain a substantial serial cost. Performance claims MUST be measured.

## 3. Goals and non-goals

### Goals

- Preserve current, reproducible and verified artifacts at every newly published first-parent mainline commit.
- Batch publication of reviewed input changes without weakening admission or publication gates.
- Preserve source PR identity, review history, and evidence through publication.
- Prevent unpublished upstream inputs from entering the queue or reaching `main`.
- Make batch selection, ownership, failures, retries, publication, and reconciliation observable and recoverable.
- Reduce repeated generation and publication contention without giving a scheduler authority to waive correctness.

### Non-goals

- Publishing unpromoted source commits on the mainline, even transiently.
- Replacing G4, C010, Baker Street, safety review, or any existing required gate with scheduler judgment.
- Selectively cherry-picking around a failed queue entry as the normal publication path.
- Introducing a GitHub App credential, administrator bypass, force-push, or unreviewed automation path.
- Designing a general-purpose release system, persistent build cache, or new evidence protocol in this slice.

## 4. Terms and invariants

| Term                 | Meaning                                                                                                                                                                               |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Input closure        | Canonical identity of every declared build-affecting input, including relevant external and toolchain identities; completeness is a gate, not an assumption.                          |
| Generated output set | Explicitly enumerated component bytes, package/manifest artifacts and promotion record owned by the regeneration command.                                                             |
| Current              | The status command reports that recorded inputs match the inspected tree; this alone does not establish artifact integrity, trustworthy build provenance, or publication eligibility. |
| Pending              | The recorded input identity does not match the inspected tree. Errors or unknown status MUST NOT be treated as current.                                                               |
| Admission            | Protected integration of a source PR into the queue after all applicable checks.                                                                                                      |
| Batch                | An immutable ordered inventory of not-yet-settled queue entries through a particular queue cutoff.                                                                                    |
| Attempt              | One execution against a batch and an identified mainline base; retrying produces a distinct attempt.                                                                                  |
| Publication          | Successful protected integration into `main` followed by verified read-back of the resulting first-parent commit.                                                                     |
| Reconciliation       | Protected integration of the publication baseline back into the queue without losing newer admitted work.                                                                             |
| Settlement           | Verified publication and completed reconciliation, recorded against the batch and all its entries.                                                                                    |

### 4.1 Mainline invariant

Every new first-parent commit on `main` after activation MUST report `current`, contain artifacts and pins consistent with regeneration, and satisfy the applicable provenance, integrity, consumer and review gates. The guarantee concerns the publication line, not every commit in the transitive ancestry of a merge. Historical commits before activation are not retroactively certified.

A consumer MUST refuse pending, invalid, unknown, or ineligible commits. For a mainline pin, eligibility requires a verified first-parent publication commit under the adopted consumer contract (or an explicitly verified bootstrap baseline). Mere reachability from `main`, a matching `inputs` field, a PR close event, a tag name, or a Taskalisk task state is insufficient. Consumers MUST pin an exact immutable commit; any separately supported release or distribution channel requires its own explicit evidence contract.

Ordinary input-neutral PRs to `main` remain publishable without a new promotion: their actual integration candidate MUST establish equality of the applicable input, policy and generated-output identities with a verified publication baseline, and pass all applicable mainline gates. Their consumer eligibility can be verified from that evidence and the actual first-parent commit; it does not require a new batch or a fresh G4 run solely because the commit SHA changed, unless an existing applicable gate requires one. If equality cannot be established, the candidate is not input-neutral for this purpose.

The consumer eligibility check MUST be implemented and witnessed before declaring the new invariant operational. Existing consumer checks MUST NOT be weakened while that work is pending.

### 4.2 Source/output separation

The regeneration command is the only supported writer of generated publication artifacts. Ordinary queue source PRs MUST NOT modify this output set. Protected reconciliation may import already-published output bytes from `main`; it MUST NOT invent or hand-edit them. An authorized direct urgent publication MUST meet the same output and publication rules.

The input scanner and regeneration rules MUST avoid self-reference: writing generated outputs MUST NOT change the identity of the inputs that produced them. A conservative input inventory is preferable to an incomplete precise one. Unknown inputs, ambiguous classification, and scanner failures MUST fail closed. #1393 is not assumed complete.

Changes to input discovery, regeneration, build workflows, or gate logic MUST be reviewed as trust-sensitive changes. A candidate MUST NOT be able to weaken the independent gate that authorizes its own publication. The enforcement design MUST establish an independently trusted policy/workflow boundary (for example, protected-base evaluation with separately approved policy changes); the exact repository mechanism must be demonstrated before activation.

## 5. Queue admission

### 5.1 Branch protection

`promotion-queue` MUST be created from a verified current `main` baseline and protected before accepting changes. The source RFC identifies ruleset `28783412`; its existence and effective scope must be verified rather than assumed. Protections MUST include required PRs, signed commits under the repository policy, resolved review threads, the applicable required checks, no deletion, no force-push, and no bypass, including for administrators.

Required check names may remain unchanged as proposed in #1339, but their target-aware behavior MUST be explicit and fail closed. A skipped, cancelled, stale, or misrouted check MUST NOT satisfy a required substantive gate.

### 5.2 Routing

Routing MUST classify the effective change against the target integration base using the authoritative input inventory, not the absolute `current`/`pending` status of the branch head. A queue with prior pending changes does not make an otherwise unrelated change input-affecting.

- Component-input-changing work MUST target `promotion-queue`, except the explicit urgent publication path.
- Independent work that does not change the input closure or generated outputs SHOULD continue to target `main`.
- A coherent mixed PR (source, required tests, interface changes, documentation) MAY enter the queue as a unit when separating it would break atomicity or create an invalid intermediate state; independent changes SHOULD be split when doing so preserves correctness.
- Queue repairs, reverts and reconciliation PRs are explicit lifecycle exceptions to source routing and receive applicable gates.
- Misrouting or ambiguous classification MUST be refused with a typed or otherwise stable actionable diagnostic; routing advice MUST NOT silently retarget or discard work.

### 5.3 Admission gates

An ordinary queue PR MUST pass the repository's ordinary review, safety and CI requirements and, on the actual candidate to be admitted:

1. G4: two independent builds producing byte-identical lowerer and verifier outputs.
2. Required lowerer/verifier build and audit checks.
3. **Pending promotion rehearsal:** retrieve the verified G4 artifacts, run `regenerate --write` in an isolated workspace without committing, then execute component-consuming tests, package checks and the C010 witness against the rehearsed artifacts.
4. The external-publication admission gate in §6.
5. The generated-output guard and source-routing guard.

If the actual integration candidate changes, gates MUST be revalidated against that candidate. A prior proof MAY be reused only where an explicitly supported and independently verified equivalence contract proves it still applies to the relevant inputs and policy; otherwise rerun. In particular, passing a PR head does not establish the result of combining it with later queue entries.

The admitted integration commit and its source PR identity MUST be recorded. The queue MUST use a merge strategy and protected evidence mapping that preserves the identity of every admitted PR; use merge commits for ordinary queue admissions initially. A queue merge is source integration, not publication or downstream readiness.

## 6. External publications (D2)

### 6.1 Admission and final validation

A queue entry MUST NOT introduce or depend on unpublished, mutable, unresolvable, or unverifiable external build or witness inputs. Check the effective closure on admission, not only changed textual pins. Revalidate the effective closure on the final publication candidate, including changes introduced from `main`, conflict resolutions, and upstream availability or trust changes.

For source-commit inputs, the minimum publication rule is an exact full commit identifier in the intended upstream repository, with evidence that the commit is reachable from that repository's trusted default branch at verification time. Branches, moving tags and unmerged PR heads are not identities. A commit made unreachable or no longer verifiable at final validation MUST block publication until the discrepancy is resolved under the upstream contract.

For inputs whose contract requires a released artifact rather than source integration, the required named release and immutable artifact digest MUST also be verified; a default-branch merge is not a substitute. Vendored fixtures and schemas MUST be attributable to their pinned upstream source or declared immutable artifact, with content digest and provenance checks appropriate to that input. Other toolchain, registry or artifact inputs MUST be immutably identified under their respective contracts. Unknown closure members MUST fail closed.

The admitted evidence MUST identify each input's repository or source, immutable identity, applicable publication criterion, and observed verification result. Final verification MAY reuse durable immutable evidence where the applicable predicate remains established; mutable availability, ancestry, policy or revocation predicates MUST be checked again. Inability to verify is not success.

### 6.2 Expected order

1. Upstream publishes the exact required source or release artifact.
2. Echo pins and verifies it, then admits the source PR to the queue.
3. Echo revalidates the effective closure and publishes the batch on `main`.
4. Consumers verify the publication and relock to its exact commit.

The original RFC cites the Ambyte compiler pin in `scripts/verify-edict-provider-host-v1.sh`, copied fixtures and schemas, and Wesley or other upstream build inputs. It reports ambyte#503, echo#1650, and echo#1454 as an example of upstream-first ordering. This is an illustrative inventory, not proof of closure completeness. Audit and declare the actual closure before activation.

## 7. Scheduling (D1)

A durable trigger becomes due when any of the following holds and the queue has unsettled admissions:

| Trigger       | Initial policy                                                                                                                                  |
| ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| Critical path | A verified Taskalisk dependency or maintainer-identified consumer need requires publication of an admitted entry; dispatch as soon as feasible. |
| Age           | The oldest unsettled source admission has reached 24 hours since protected queue merge.                                                         |
| Depth         | At least five unsettled source admissions exist.                                                                                                |
| Manual flush  | A maintainer requests publication of existing unsettled work.                                                                                   |

Count admitted PR identities once, including ordinary corrective/revert admissions, but not reconciliation or administrative sync PRs. Use the oldest unsettled admission timestamp, not last push, last retry or latest queue head. Reverted admissions still require explicit accounting and do not silently vanish from history. An empty queue does not trigger work. A net-zero batch may still need settlement to account for its admissions and reverts; it MUST meet the publication contract if it publishes a merge.

Thresholds are initial scheduling policy, not hard publication-latency guarantees. A blocked gate, unavailable executor, or in-flight transaction can delay dispatch or settlement. Trigger reasons and original due timestamps MUST persist until accounted for. An age timer or equivalent durable due-check mechanism MUST fire even when no new PR arrives; monitoring does not need new publication credentials.

Capture a finite cutoff at dispatch. New admissions remain for the next batch and MUST NOT mutate the active batch inventory. Later due work MUST be redispatched promptly after settlement or after a safely resolved terminal attempt. No timer or critical-path signal authorizes cancelling valid work, skipping review, or using stale evidence. Threshold changes MUST be recorded and reviewed rather than silently tuned by an agent.

## 8. Execution authority (D3)

Taskalisk coordinates the promotion through normal protected PRs. It MAY observe triggers, create or deduplicate work, maintain the batch/attempt state, allocate executors, track blockers and request retries. It MUST NOT certify publication from agent narration, issue closure, or an unchecked GitHub event, weaken a gate, dismiss reviews without applicable authority, or bypass branch protections.

The repository's trusted CI, protected integration mechanism, and verified read-back determine publication and settlement. An unavailable Taskalisk executor MAY be replaced by a maintainer executing the same procedure and recording the same evidence. No new privileged credentials are authorized; #1340 remains out of scope.

### 8.1 Exclusive publication claim

A repository-scoped, mutually exclusive publication claim MUST cover all promotion paths, including urgent direct publication, from batch selection through verified settlement or a safely recorded terminal transition. The claim MUST serialize the right to advance publication, not merely G4 execution. Claims, ownership, recovery and stale-owner fencing MUST be enforceable in the actual multi-agent environment; an advisory issue label or local process lock is insufficient unless all possible publishers are demonstrably subject to it.

A batch can have at most one active publication attempt. A retry has a new attempt identity and cannot reuse authority held by a stale executor. Recovery MUST reconcile actual repository state, claims, and PRs before permitting another executor to publish. The final protected merge MUST enforce the relevant authority and candidate identity; the scheduler's assertion of exclusivity is not sufficient.

The implementation MAY use existing locking infrastructure if its scope, crash recovery and fencing properties are demonstrated. This RFC does not assume a particular distributed-lock facility already exists.

## 9. Promotion protocol

### 9.1 Freeze and integrate

Under the exclusive claim, determine the unsettled admissions from the last verified settlement and protected queue history. Record a batch ID and the full queue cutoff SHA `Q`, ordered admission identities and integration commits, current mainline base SHA `B`, trigger evidence, and prior settlement identity. An inventory MUST be derived from trusted PR/integration metadata and Git ancestry; an unfiltered `git log --merges main..snapshot` or hand-written PR description is not authoritative. Exclude back-merges and reconciliation from source membership while retaining their provenance. Verify completeness and absence of duplicate settlement.

Create `promote/<sha12>` (short suffix for humans, full SHA in evidence; disambiguate collisions) from `Q`. Integrate `B` once into that attempt. Identify the resulting pre-generation commit and tree `T`. The source delta MUST be exactly the selected queue history plus the authorized mainline integration, including explicit, reviewed conflict resolutions. No unrelated fixes may be hidden in the snapshot. If a source fix is required, admit a repair or revert through the queue and supersede the failed batch with a recorded successor cutoff.

Generated output conflicts MUST be resolved using the defined ownership rules, with the known mainline publication baseline as the pre-generation output baseline; then regenerate from the integrated inputs. `Cargo.lock` and other shared index files MUST be resolved semantically, with an explicitly reviewed dependency resolution and applicable checks, not blindly unioned. Any integration resolution that changes relevant inputs, dependencies or policy invalidates inapplicable prior evidence.

### 9.2 Build and generate

Run the trusted `promote queue` workflow against `T`. The G4 run MUST bind its evidence to the candidate's exact input identity, pre-generation revision/tree, effective external input identities, toolchain/build environment and applicable trusted workflow/policy identity. Preserve both independent build results and their digests; compare the required outputs byte-for-byte. Artifact retrieval MUST verify run identity, successful gate outcome, provenance, and content digests; do not accept arbitrary local bytes or a run identifier supplied only by the candidate.

Use only verified matching G4 candidates with `cargo xtask provider-components regenerate --candidates <dir> --write`. Commit the generated delta using the normal signing and PR rules. Record the resulting head `H` and output digests. The output guard MUST prove the generation delta changes only the enumerated output set and that regeneration has not changed the input identity. `regenerate --check` MUST establish the committed output set and all pins agree with the verified candidates and the effective input identity.

Open the promotion PR with the full batch/attempt identities, ordered admitted PRs, cutoff and base identities, evidence links, and integration-resolution explanation. The PR description is for inspection; independent verification remains authoritative.

### 9.3 Review and exact integration candidate

Review covers the generated delta, authorized integration/conflict resolution, the independent inventory/output guards, and the existing Baker Street delta review and safety review. Prior source review may be carried forward only for unchanged reviewed source content; changed source resolutions MUST receive appropriate review and tests. All required substantive checks and unresolved-thread protections remain applicable.

On the exact candidate authorized to land on `main`, require:

- Verified batch membership and no unauthorized source or generated delta.
- `current` status, independently checked output consistency and trusted G4 provenance.
- `regenerate --check`, existing committed-bytes/package checks, C010, external publication revalidation, and all other required CI and review gates.
- Equality of the relevant input/policy identity with the G4 evidence, or a fresh valid G4 run for the new candidate.

The protected integration mechanism MUST guarantee the checked integration candidate is the one that lands (or prove the resulting tree is exactly the authorized checked tree), including prevention of a base/head race. An advisory pre-merge script or check on a stale merge ref is insufficient. Use an enforceable protected merge mechanism such as a properly configured merge queue with validated merge-group evidence, or an equivalent proven mechanism; do not assume the current ruleset already provides this guarantee. If the repository cannot enforce it, activation is blocked.

If `main` advances, recompute the actual integration candidate. A change outside the complete build-input and policy closure need not force a new G4 run **only** if trusted evidence establishes the relevant identities remain equal, output consistency is retained, and the actual integration candidate passes all required gates and review. Until such reuse is supported, rerun conservatively. If a relevant identity changes, create a new integrated attempt and regenerate as needed; stale artifacts MUST NOT authorize it. No repeated uncontrolled back-merges into an active attempt.

If ongoing mainline changes repeatedly invalidate the active candidate, the coordinator MUST surface a starvation blocker and obtain a bounded, enforceable finalization reservation that prevents conflicting mainline advances, or park the batch with an actionable blocker. Escalate after two consecutive base-movement invalidations of the same batch (initial policy). A reservation MUST preserve all existing review and CI protections, be time-bounded with explicit recovery on expiry, and not silently freeze unrelated work indefinitely. If it cannot be enforced, do not claim a latency guarantee or merge stale evidence.

Merge the promotion PR with a merge commit, never squash or rebase the batch's admitted history into `main`. Source membership and generated changes MUST be independently recoverable from the recorded evidence.

### 9.4 Read-back and settlement

After merge, read the actual mainline merge commit `M` from the repository. Verify that it is the expected first-parent publication, has the authorized tree and input/output identities, includes the exact batch, and satisfies the publication evidence contract. Record the merge commit and its verification result durably. A successful API response, green PR or closed Taskalisk issue is not settlement.

Once publication read-back is verified, eligible consumers MAY pin `M`; they need not wait for administrative queue reconciliation. The promotion task itself is not done until reconciliation has been verified. If a post-merge read-back contradicts the pre-merge evidence, raise a publication-integrity incident, stop further promotions and consumer readiness assertions, identify potentially affected publications, and use the protected correction path. Do not rewrite `main` or pretend the merge did not happen.

### 9.5 Reconcile the queue

After verified publication, open a protected reconciliation PR merging the published `main` baseline (at least `M`) into the current queue, which may already include newer admissions. Preserve those newer entries and their source changes. Import the mainline generated output set intact; if newer queued inputs differ, `pending` is expected and the queue rehearsal MUST test their effective regenerated artifacts without committing them. If no newer inputs remain and the actual baseline is current, apply the current-state checks. Any conflicts and relevant evidence changes receive review and the applicable gates. Reconciliation MUST NOT be used to smuggle unrelated changes or settle entries beyond `Q`.

Verify reconciliation by read-back: the publication is represented in queue ancestry, newer admissions remain accounted for and unlost, output baseline is correct, and all applicable checks passed. Record the completed settlement and release the claim. A failed reconciliation leaves an already valid publication intact; mark the operation published-but-unreconciled, recover via protected PRs, and prevent a competing batch from advancing publication until the queue baseline is restored. Do not undo a valid publication merely to repair the queue.

There are no periodic unconditional back-merges. Additional protected synchronization may be performed when actual conflicts or failed integration checks require it. The mandatory post-publication reconciliation is a lifecycle step, not optional maintenance. Queue admission may continue when correctness is provable; temporarily hold admissions when synchronization or recovery cannot safely preserve them.

## 10. Failure, recovery, and urgent changes

### 10.1 Failure handling

A failed G4 comparison, regeneration, external verification, witness, guard, required review or CI check MUST prevent publication. Preserve the failed attempt's identities, available candidates and digests, logs and reason. If a build never produces a candidate, record its absence rather than manufacturing a digest. Retain artifacts according to an explicit evidence retention policy; a short-lived workflow artifact alone is not durable evidence of settlement.

Maintain one open `component-promotion-failure` issue per active incident/batch, updating it with attempts, affected entries, evidence links, accountable owner, and recovery criteria. A deterministic mismatch or substantive witness/guard failure MUST NOT be retried indefinitely or converted into success by repetition. A clearly classified transient infrastructure failure MAY receive one automatic retry (initial policy); further retries require a recorded justification. Every retry uses a new attempt ID and independently valid evidence.

An attempt MAY enter a terminal parked/abandoned/superseded state only with explicit evidence that it can no longer publish (including closure or fencing of stale PRs/executors as applicable). Retain the pending batch, trigger age, and blocked reason. Releasing an execution claim for recovery is not permission to publish another overlapping or out-of-order batch. Recovery MUST reacquire authority and reconstruct the outstanding prefix from verified state.

### 10.2 Bad queued changes

Repair or revert through ordinary protected queue PRs; never rewrite queue history. The successor batch includes the original admission and its correction in its ordered accounting. Temporary bisection or partial reverts on diagnostic snapshots MAY locate a fault but MUST NOT become publication candidates. Selective extraction of a subset is out of scope; a later prefix cannot silently overtake an earlier unsettled admission.

If a frozen batch must be changed, mark its attempt terminal and supersede it with an explicitly recorded successor cutoff that includes the reviewed corrective entry. Do not silently mutate the frozen inventory. A known-bad entry or invalidated witness that is discovered before merge MUST invalidate the affected attempt. Failures discovered after valid publication are handled by a protected forward correction or reviewed revert with regenerated artifacts, not by force-push or a blind revert of the promotion merge.

### 10.3 Urgent fixes

A maintainer MAY perform a direct-to-main input-changing publication for an urgent fix with a recorded reason. It MUST acquire the same exclusive publication authority, satisfy the same G4, generation, exact candidate, upstream, review and consumer eligibility gates, and publish through protected PRs. It MUST NOT be an ordinary route around the queue or a bypass of blocked promotion gates.

Urgent execution may be prioritized over an unmerged batch only through an explicit, safely fenced terminal/suspension transition for that attempt; no simultaneous publishers. Reconcile the new mainline baseline back into the queue through a protected PR, preserving outstanding admissions and their original trigger age, before continuing normal publication. The urgent fix does not settle queue entries simply because it changes similar code.

## 11. Evidence and Taskalisk integration

Use existing promotion records, Git/PR metadata, trusted CI evidence, and Taskalisk execution records where they can represent the following facts durably. Exact serialization is an implementation decision; do not expand `promotion.json` into an orchestration journal by default.

| Record      | Required facts                                                                                                                                                                                                                 |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Admission   | PR identity, integration commit, reviewed candidate, input identity, applicable gate results, upstream proof references, admitted timestamp.                                                                                   |
| Batch       | Stable ID, prior settlement, queue cutoff, ordered admission membership, trigger reasons and due time.                                                                                                                         |
| Attempt     | Batch and attempt ID, claim/fencing identity, mainline base, pre-generation tree, G4 run/provenance and candidates, input/output identities, promotion PR and verified integration candidate, terminal or failure disposition. |
| Publication | Actual first-parent merge SHA, verified tree and input/output identities, evidence linking the batch/attempt and protected merge, read-back result.                                                                            |
| Settlement  | Publication reference, reconciliation PR and verified queue integration SHA, carried-forward admissions, completion result.                                                                                                    |

Records MUST be verifiable against authoritative sources; a mutable PR description, unverified agent claim, or scheduler status alone is not a proof. IDs and timestamps used for orchestration need not enter Echo's deterministic build inputs. The publication record MUST be independently accessible to consumers under the consumer contract; a private scheduler record alone is insufficient. Durable evidence MUST support recovery after agent/process interruption.

Taskalisk SHOULD model promotion as one repository-scoped outstanding coordination unit with independently identifiable attempts; downstream edges requiring published Echo artifacts MUST reference the publication predicate, not merely source PR closure. A named release artifact remains required wherever the downstream contract specifically requires one. The implementation MUST define the verified completion predicate for the promotion task as publication plus reconciliation. Trigger polling is not publication authority.

## 12. Alternatives considered

- **Per-PR promotion:** rejected as the default input-changing workflow; retained only for the controlled urgent route.
- **Promote after merging pending sources to main:** rejected; creates an unpublished interval on the publication line and reintroduces new credential/automation concerns identified in #1340.
- **Fixed daily schedule or on-demand only:** rejected as the sole trigger; event-driven triggers better express consumer urgency and queue age while manual flush remains available.
- **Permit unpublished dependencies in the queue:** rejected; creates avoidable head-of-line blocking and fails the admission boundary.
- **Maintainer-only execution or privileged workflow bot:** rejected as the default; use Taskalisk with existing authority, with manual same-gate recovery available.
- **Publish around failed queue entries:** rejected in the first version; preserve ordered accounting and require reviewed repair/revert.
- **Drop admission G4 to maximize throughput:** rejected in this revision; any merge-group admission, proof reuse, or cache optimization must preserve the exact candidate/evidence contract and demonstrate equivalent guarantees.

## 13. Rollout and activation

The following states are from the original RFC, not live repository inspection. Its summary said three of five stages landed; its detailed table lists only two as merged, so this edition uses the detailed table and requires verification of actual state.

| Work                                                                                     | Source-reported state / required follow-up                                                                    |
| ---------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| [#1337](https://github.com/flyingrobots/echo/issues/1337) — record and regenerate        | Merged; verify input/output separation and provenance consistency.                                            |
| [#1338](https://github.com/flyingrobots/echo/issues/1338) — status                       | Merged; explicitly distinguish current from verified publication eligibility.                                 |
| [#1339](https://github.com/flyingrobots/echo/issues/1339) — pending checks               | In progress; enforce target-aware exact-candidate checks and fail-closed admission.                           |
| [#1343](https://github.com/flyingrobots/echo/issues/1343) — routing                      | Queued after #1339; classify effective deltas and allow coherent mixed PRs and lifecycle exceptions.          |
| [#1341](https://github.com/flyingrobots/echo/issues/1341) — queue, workflow, guard, docs | Queued after #1343; implement the transaction, trusted merge, reconciliation, recovery and trigger policies.  |
| [#1393](https://github.com/flyingrobots/echo/issues/1393) — input scan                   | Source reports PR #1402 in its fourth promotion round; validate completeness or retain conservative scanning. |
| jim-editor#472, jim-warpspace#14 — consumer checks                                       | Source reports issues; verify pending and ineligible-ancestor refusal and exact publication pinning.          |
| #1340 — privileged workflow credentials                                                  | Source reports closed as not planned; remains unauthorized.                                                   |

Create any additional narrowly scoped Taskalisk tasks needed to satisfy this revision; do not silently enlarge existing task scope or mark unverified work done. The owner SHOULD record these rulings on #1336 and make the implementation DAG reflect the activation dependencies. No issue mutation is implied by this document.

Before activating the queue, demonstrate:

1. Effective branch protection, correct bootstrap baseline, trusted CI policy evaluation, and target-aware required checks with no bypass.
2. Complete or safely conservative input discovery, output ownership, upstream closure checks, and protected evidence retrieval.
3. A real enforceable exact-candidate integration mechanism and exclusive publication claim, including urgent-path and stale-owner fencing.
4. The complete batch protocol, durable trigger/deduplication and recovery behavior, verified read-back and reconciliation.
5. Consumer refusal of pending, noneligible ancestors and invalid/unknown evidence, plus successful pin of a verified publication.
6. The acceptance witnesses in §14 and an updated `docs/topics/ProviderComponentPromotion.md` runbook.

Run initial protected pilot batches under maintainer observation before removing the existing default publication workflow. If activation cannot satisfy the gates, keep the existing per-PR workflow; do not weaken safety to enable the queue. If the queue is later suspended, retain its branch and admission history and drain or explicitly recover outstanding work before reverting operational routing. No force-push or silent abandonment.

## 14. Required acceptance witnesses

Witness the following at the appropriate level: deterministic unit/integration fixtures for protocol and guards, and protected workflow or end-to-end exercises for actual authority, merge and consumer behavior. Preserve reproducible evidence and actual observed results; the list is not a claim that tests already exist or pass.

| ID  | Scenario                                                                                                       | Required result                                                                                               |
| --- | -------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| W1  | Two source PRs enter before dispatch; a third arrives during G4.                                               | Only the frozen prefix publishes; the third remains unsettled and survives reconciliation.                    |
| W2  | Two agents or an agent and urgent maintainer race for publication; stale owner resumes.                        | At most one authorized publisher; stale executor cannot merge.                                                |
| W3  | Main advances with a relevant input change after G4.                                                           | Old proof cannot authorize merge; fresh evidence required.                                                    |
| W4  | Main advances outside the proven closure.                                                                      | Actual candidate still passes required gates; reuse permitted only under proven equivalence, otherwise rerun. |
| W5  | Head or base changes between verification and integration.                                                     | Checked candidate is enforced; stale authorization cannot merge.                                              |
| W6  | Two individually passing queue entries interact badly when combined.                                           | Actual admission or publication candidate fails; no unsafe publication.                                       |
| W7  | Unpublished upstream, missing release, mutable pin, mismatched vendored artifact, or unavailable verification. | Admission refuses; later invalidation or new mainline dependency also prevents publication.                   |
| W8  | G4 mismatch, missing candidate, wrong-run artifact, failed regeneration or C010.                               | No merge; explicit failure evidence and incident; no fabricated result.                                       |
| W9  | Extra source file or generated output tampering is inserted into a promotion.                                  | Independent guard refuses; unreviewed conflict resolution cannot hide in a merge commit.                      |
| W10 | Already-pending queue and an unrelated or coherent mixed change.                                               | Correct delta-based routing; atomic mixed change allowed; no generated output hand edits.                     |
| W11 | Failed frozen entry, reviewed revert and successor attempt.                                                    | Original inventory immutable; successor accounts for both entries; no selective silent skip.                  |
| W12 | Process interruption before merge, after merge before read-back, or during reconciliation.                     | Recover from authoritative state without duplicate publication or loss of newer queue work.                   |
| W13 | Consumer pins pending ancestor reachable from main, current-but-unverified commit, and eligible publication.   | First two refused; only eligible verified publication accepted.                                               |
| W14 | Age trigger with no further pushes, simultaneous triggers, manual flush, empty queue.                          | Due work is durably discovered and deduplicated; no empty promotion.                                          |
| W15 | Reconciliation imports new baseline while newer queue entries exist; generated and lockfile conflicts occur.   | Mainline output baseline retained; newer source preserved and rehearsed; resolutions reviewed.                |
| W16 | Candidate modifies scanner or workflow to exclude a real input or skip a gate.                                 | Independently trusted policy rejects self-authorization.                                                      |
| W17 | Repeated mainline invalidations or stuck external verification.                                                | Actionable blocker/reservation path; no silent starvation or bypass.                                          |
| W18 | A successful merge is followed by contradictory read-back.                                                     | Integrity incident and further publication halt; no false settlement.                                         |

## 15. Observability and evaluation

SHOULD record queue admission rate, unsettled depth and oldest age, trigger-to-dispatch time, admission G4 time, publication G4 time, batch size, repeated runs and invalidation causes, total CI compute time, publication latency, reconciliation latency, and consumer relock latency. Distinguish wall-clock delay from compute consumption and count source PRs separately from administrative sync PRs. Publish comparable before/after measurements; use explicit denominators and report blocked work rather than excluding it from latency summaries.

The baseline incident anecdotes are not a measured throughput study. Pilot acceptance MUST rely on correctness witnesses; performance improvement SHOULD be evaluated with actual run and queue telemetry before changing cadence or removing further gates. If G4 on queue merge candidates dominates, investigate merge-group rehearsal or evidence reuse as a separate proposal rather than loosening admission silently.

## 16. Decisions and limitations

- **D1:** Accept A, amended with durable triggers, explicit manual flush, finite cutoff, full-transaction exclusivity, and starvation/recovery handling.
- **D2:** Accept A, amended with final-candidate revalidation and input-specific immutable publication criteria.
- **D3:** Accept A, amended with protected CI authority, enforceable ownership, verified completion, and equivalent manual recovery.

The source RFC's CI durations, PR counts, ruleset, consumer behavior, pin inventory and issue states were not independently verified for this edition. The lock/merge mechanism and evidence storage are intentionally capability requirements rather than assertions about current implementation. No live repository changes, merges, issue updates, or credential changes have been made.
