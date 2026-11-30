<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# One Admission Path: Owner Decisions

- **Status:** Accepted. **Not implemented**, except the installation of the bounded-read program kind (flyingrobots/echo#1045, ruling C006); no other Echo code has changed.
- **Decision date:** 2026-11-29
- **Decides:** the fourteen decisions O1 to O14 in section B10 of
  [Echo: one admission path into the tick](one-admission-path.md)
- **Plan:** [flyingrobots/echo#1049](https://github.com/flyingrobots/echo/issues/1049)

On 2026-11-29 the owner adopted the recommendation on every decision in Table 17 of the [design](one-admission-path.md#b10-decisions-requested), including O10 and O11, where the recommendation changes rules the Ambyte oracle had implemented. The owner's words: "we should take the editor's position on all of those decisions."

Table 1 summarises each decision in one line. The adopted text is the Recommendation column of Table 17 in the design. The design holds the alternatives, the reasons and the evidence each one needs.

**Supersession.** O10 supersedes Ambyte host ruling 5 of 2026-11-29 ("a violation is its own host outcome", which refused only the violating candidate). Table 8 of the [Ambyte specification](https://github.com/flyingrobots/amblicit/blob/a719599b/docs/SPEC_ambyte-core-semantics-v0.md) states the O10 rule and its dispositions.

| ID  | Decision                                                                                                                                                                     |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| O1  | Native rules: adapt only the operations that still have a production need and can meet section B7; retire the rest. No permanent bypass                                      |
| O2  | Validation outcomes: a per-code matrix classifying each check as language semantics, host obstruction or invariant failure; coverage is validated on failed observations too |
| O3  | Key conflicts: deferral (D3) for the Ambyte profile; old records keep their terminal semantics under their own profile                                                       |
| O4  | Dependency-scoped validity stays only for the legacy profiles that have it; the Ambyte profile checks exact basis                                                            |
| O5  | Capacity is counted in semantic effect occurrences; patch limits stay separate resource controls                                                                             |
| O6  | A first-class bounded-read program variant, with real addressing, unless a wrapper is shown to preserve events and identities                                                |
| O7  | Keep the legacy vector budgets, and add an explicit scalar semantic budget for the Ambyte profile; operational guards never redefine the charge                              |
| O8  | Keep tagged legacy results for fixed kinds; adopt Ambyte observations only with defined events, failures, prices and bounds                                                  |
| O9  | Enforce one commit authority first; keep the delegating host façades unless removing one has a concrete benefit                                                              |
| O10 | An unexplained invariant violation aborts the affected atomic settlement unit. Replaces Ambyte ruling 5's per-candidate refusal                                              |
| O11 | Every commit is receipt-bearing and advances the named parent, including a commit with no effects                                                                            |
| O12 | Keys: start with the smallest representation that covers node, attachment, edge, absence and range conflicts; never force a range into an unsound path spelling              |
| O13 | Claim and test the actual transaction boundary; per-head settlement unless cross-head atomicity is required and implemented                                                  |
| O14 | Capacity scan: skip a candidate that does not fit and consider later ones; state the liveness policy for permanently oversized proposals                                     |

_Table 1. A one-line summary of each of the fourteen decisions adopted on 2026-11-29._

## Qualified by the version policy

Table 17 of the design keeps the adopted wording as the record of what the owner adopted, and Table 1 summarises it. Implementation follows the section [How this design reads under Echo's version policy](one-admission-path.md#how-this-design-reads-under-echos-version-policy), which applies Echo's one-current-version rule (`AGENTS.md`, "One Current Version") to the design.

That section is ruling C001 of 2026-11-29. Claude made it under the owner's delegation, after two independent reviewers (agy and codex) agreed to its wording. The owner may overrule it. It has these effects on Table 1:

- **O3:** the obligation that "old records keep their terminal semantics under their own profile" is removed. Echo's main crates keep no superseded semantics for old records. Whether the current fixed operations keep terminal conflict is decided in flyingrobots/echo#1037.
- **O7:** the design's evidence list for O7 includes "historical replay". That item is removed. Replay of the current formats and semantics remains required.
- **O4, O7 and O8:** "legacy" means the existing fixed operations as they run today, not an old version kept beside a new one.
- **O9:** a delegating host façade may remain only as a distinct current surface, never as a compatibility wrapper or alias.

## Reconciliation with the phase-1 bridge design

The section [Reconciliation with the phase-1 bridge design](one-admission-path.md#reconciliation-with-the-phase-1-bridge-design) of the design is ruling C002 of 2026-11-30, for flyingrobots/echo#1037. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It refines the design and supersedes nothing. It reconciles the design with flyingrobots/echo#1027 at head `3b594d28c25134b3633b38fd0f08ea486314c99f`:

- **R1:** fixed operations (`FixedOperation`), effect programs (`EffectProgram`) and bounded reads (`BoundedRead`) are three distinct current kinds. The bridge contract and the Ambyte effect profile are one effect contract if the profile covers every `EdictEffect` input.
- **R2:** fixed operations keep terminal footprint conflict. Effect programs follow O3's D3 deferral, and effect execution waits for the key-selection contract. There is no interim terminal rule.
- **R3:** a proposal that cannot fit under the current 128-operation limit is terminal `BudgetExceeded`. One blocked only by earlier accepted work in the Tick is `DeferredCapacity`. Fixed operations keep their existing terminal resource-limit behaviour.
- **R4:** each shared receipt, provenance, digest and outcome structure has one current encoding, with fixed and effect outcomes as variants inside it.
- **R5:** the three kind names are nominal and fix no durable tag value.
- **R6:** O1 to O14 are design-local and map to no numbered ADR.
- **R7:** of flyingrobots/echo#1027's Decisions 0 to 7, Decisions 0 and 7 agree and Decisions 1 to 6 conflict, each with its disposition after these rulings.
- **R8:** every `FootprintMismatch` exit of the deriver is an invariant violation under O10. Isolation needs evidence.

Not ruled, waiting for the owner: whether the Ambyte effect profile is the admission contract for every `EdictEffect` input that flyingrobots/echo#1027 admits (R2 and R3 apply to every effect program only if it is); approval of flyingrobots/echo#1027 itself; and whether fixed operations retire.

## Commit receipt identity

The section [Commit receipt identity (O11)](one-admission-path.md#commit-receipt-identity-o11) of the design is ruling C003 of 2026-11-30, for flyingrobots/echo#1041. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It refines O11 and changes no adopted decision:

- **I1:** every commit, including one whose committed proposals have no effects, carries a tick receipt bound into its commit identity and advances the parent and the frontier.
- **I2:** an Action batch Tick with no committed candidate is not a commit: the parent and frontier are unchanged. Echo today commits an all-refused Tick; that diverges from the specification's L4.
- **I3:** outcomes in successive commits are told apart by the receipt's existing bindings; occurrences within one commit by the decision coordinate, which committed outcomes also carry.
- **I4:** after a commit, an exact-basis intent naming the old parent is refused stale; fixed operations keep O4's dependency-scoped validity.
- **I5:** a terminal result (host refusal or language failure) in a Tick that is not a commit is recorded with the parent and frontier unchanged, attributable to the attempt that decided it, and never reconsidered; its encoding is left to the implementing task and G7.
- **I6:** the rule applies to every Action batch Tick on a head, fixed operations included, because one batch can mix kinds.

Clarified after the council's rounds, from independent review of the pull request: a Tick whose candidates end in a terminal language failure (`Failed`) and in which nothing commits is covered by I2 and I5, as a Tick with no committed candidate and a terminal non-commit result. Its parent and frontier are unchanged, its complete observation is retained, it is attributable to the attempt that decided it, it is not reconsidered, and it stays distinct from a host refusal. This is a clarification inside I2 and I5, not a new decision.

Reported for the owner: I6 stops an all-refused fixed-operation Tick from advancing the parent; Section 6.2 of the Ambyte specification records "no outcome" for an aborted settlement while refusing the violating intent terminally; strand settlement advances a frontier with no receipt bound into its commit identity.

## Settlement unit

The section [B6a. The settlement unit and its commit point (O13)](one-admission-path.md#b6a-the-settlement-unit-and-its-commit-point-o13) of the design is ruling C004 of 2026-11-30, for flyingrobots/echo#1042. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It refines O10 and O13 and changes no adopted decision:

- **S1:** the atomic settlement unit is one head's Action batch in one scheduler pass. Nothing is claimed across heads; heads that share a worldline are not independent, and a later head's unit is built on an earlier head's successor. A filesystem WAL keeps refusing a pass that would write more than one Tick transaction.
- **S2:** the sync of the unit's commit marker is the event that makes it durable, in the live host or when a reopening host's lease syncs it. Where the live host rolled back and returned an error, that does not establish absence from durable history.
- **S3:** claimed now: the fault-free path with recovery after reconstructing the host in the same process, in-process rollback for errors the host catches before the marker is written, and the live half of a failed marker sync. Recovery immediately after a fault, crash survival, reader isolation and the coordinator-error path wait for gate G7.
- **S4:** O10's affected settlement unit is the S1 unit. An abort is a disposition of that unit, recorded durably without an application commit and without advancing the parent or the frontier position.

Not ruled: what the error from `tick_once` means to a caller where the live host and a reopened log disagree, and what a reopened host shows for those Actions (flyingrobots/echo#1062, the owner's); C002's open items. S4 relies on C003; recording a refusal without a commit is flyingrobots/echo#1065.

## Scalar semantic budget

The section [The scalar semantic budget (O7)](one-admission-path.md#the-scalar-semantic-budget-o7) of the design is ruling C005 of 2026-11-30, for flyingrobots/echo#1040. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording over three rounds. The owner may overrule it. It refines O7 and changes no adopted decision:

- **B1:** `B` is the invocation field `semantic_budget = {tariff, units: u64}`, required under the Ambyte profile and refused under every other; the installed package's trusted metadata decides the profile.
- **B2:** the tariff comes from the package. Echo supports `ambyte-tariff/2` alone; support and equality are separate checks, and no budget is converted between tariffs.
- **B3:** `U` is computed with checked `u64` arithmetic; malformed input, `SemanticBoundUnavailable { Overflow | MissingPrice }`, `UnsupportedTariff`, `TariffMismatch`, `SemanticBudgetExceeded` and `OperationalRequirementExceeded` are distinct from the vector `BudgetExceeded`. Reported precedence belongs to flyingrobots/echo#1038.
- **B4:** a charge above `U` or semantic-meter overflow is a violation under O10; `U > B` and other static refusals are admission refusals; an internal resource-limit interruption is a void attempt whether or not it recurs. No declared ceiling, vector budget or internal counter is `B`, `U` or the charge.
- **B5:** until the package carries `U`, admission uses a labelled `U_reference` derived from the validated package under `ambyte-tariff/2`; the package's `U` replaces it.
- **B6:** recovery verifies every duplicated accounting value (scalar and vector budgets, tariff, bound, package identity and policy ceiling) by equality, then `U ≤ B`, without renewed admission.
- **B7:** no deterministic internal guard may be reachable by an admitted run. Admission refuses without a proved operational bound; under the shared evaluator's meter at Echo `19e34593` the retained package is refused (`1 + 1,048,576 > 1,048,576`).

Not ruled: whether `EffectProgram` inputs must carry `B` (C002's open item 1). Not fixed by C005: which remedy makes the retained package admissible. With the shared evaluator's meter as it is at Echo `19e34593`, the retained package cannot complete its declared maximum (`1 + 1,048,576 > 1,048,576`; `edict_read/evaluate.rs:69`, `:201`; `edict_pure/evaluate.rs:81-92`). C005's rule is that admission needs a proved operational requirement that fits the effective ceilings, and refuses otherwise. C005 does not fix the remedy: a meter for the kind under which the proved requirement fits the existing ceilings, re-emission by the compiler with sufficient ceilings (flyingrobots/echo#1052, flyingrobots/amblicit#359), or a narrower admitted domain. Ruling C006 chooses for the bounded-read kind. Until a remedy is in place, the pilot's admitted-path test is a refusal test.

## Bounded-read program variant

The section [Bounded-read program variant](one-admission-path.md#bounded-read-program-variant) of the design is ruling C006 of 2026-11-30, for flyingrobots/echo#1039. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording over three rounds. The owner may overrule it. It refines O6 and changes no adopted decision:

- **V1:** the installable kind is `EchoOperationProgram::BoundedRead`, kind string `compiler-produced-bounded-read/v1`, installing the compiler's existing read package arm unchanged. It has five execution ceilings, with the output ceiling the minimum of the host, package and projection values, and a host-policy rule for the target identity. A compiler bound `U` will replace this layout.
- **V2:** the invocation declares `read_aperture` and has no node anchor. Admission accepts the aperture only when the complete set is authorized, before selection. The evaluator reports a missing read capability as the violation `CapabilityNotGranted`. Echo's admission does not refuse that case in advance.
- **V3:** the receipt scope is synthetic (the root warp and the invocation identity). It is never dereferenced, attribution stays by candidate position, and recovery checks it for equality.
- **V4:** missing, wrong-type and oversized reads take the `ambyte-tariff/2` outcomes (`missing`, `wrong_type`, `too_large`, each charge 5). The kind has its own meter over C005's proof domain. Admission refuses with `OperationalRequirementExceeded { reason: NoProvedBound }` until the requirement `R` is derived and fits the effective allowances.
- **V5:** five package decode vectors derived from the retained fixture, with the pin checked first and an explicit error mapping.

The ruling sets a fail-closed contract. It does not establish that the retained package fits: `R` is unproved, so admission refuses until `R` is derived from the source. During the first implementation (flyingrobots/echo#1045) the ruling's description was clarified, without changing the ruling: installation is structural and installs the package, and rule 4 places the check against `R` at invocation admission, which refuses every invocation of the kind until `R` is proved (Table 32's remark on the accepted vector and the retained-package statements now say so); and the bounded-read host policy, carried by the package-admission policy, binds installation's target support and the host's operational ceilings, not the read capability or aperture, which flyingrobots/echo#1077 settles. The same implementation also clarified rule 6: the delegated budget `{ steps: max_steps, read_bytes: maxReadBytes, write_bytes: 0 }` uses the effective (host-lowered) values, and the package-admission contract check runs on them; the package bytes keep their declared values. Implementation review added that an installation the retained form would refuse is refused at admission: admission runs recovery's own checks on the installation it would retain before issuing a token, and refuses earlier a zero-step policy maximum and a host policy naming more than 256 target identities. **Amendment to V5's error-mapping table (Table 30).** During the first implementation, the row "canonical CBOR decode failure of the outer package bytes: `MalformedCanonicalBytes`" was amended into two rows by the outer decoder's categories: its `NonCanonical` category (a supported value that does not reproduce the supplied bytes, for example a non-minimal length) is `NonCanonical`, and every other category, including truncation, unsupported CBOR such as indefinite lengths, duplicate keys and resource limits, is `MalformedCanonicalBytes`. A first wording that said "well-formed" was corrected in review: an indefinite length is well-formed CBOR and is `MalformedCanonicalBytes`. The reason: the outer bytes are decoded before their kind is known, through one mapping shared by every package kind, which already returns `NonCanonical` for that category; it is a finer and correct distinction, and following the original row would have changed existing kinds' errors. This is an amendment of the table, not a clarification of wording. Claude decided it under the owner's delegation; independent counsel's agreement is sought in the review of flyingrobots/echo#1090. Not ruled, or for the owner: the peer abort that a grant lacking the read capability causes under O10; waiving the fixture-installation acceptance of flyingrobots/echo#1045; and the overtaken pilot-rule and experimental-flag wording.

## Validation outcome matrix

The section [Validation outcome matrix](one-admission-path.md#validation-outcome-matrix) of the design is ruling C007 of 2026-11-30, for flyingrobots/echo#1038. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It turns adopted O2 into a per-code matrix and changes no adopted decision:

- **M1:** a bounded enumeration with stated exclusions: 13 enums and 119 variants on the Action path at Echo `19e34593`, one row each, checked by variant name. Tick and host-loop errors are grouped as propagated, reconciled, not produced, or outside the pass, with a payload-to-class rule.
- **M2:** four classes, assigned by cause: language semantics, host obstruction, invariant failure and infrastructure interruption. A failure of Echo's own checks and a semantic charge over its meter are never infrastructure.
- **M3:** fixed-operation precondition results are tagged fixed-operation semantics (language class), with no Ambyte analogue; projection errors that mean an admission guarantee failed are invariant failures.
- **M4:** classification is by cause and path condition. Three codes span several classes; causes classed as invariant failures move to O10.
- **M5:** a static admission refusal is terminal once its record is durable, and not before. A later installation does not revive a refused submission.
- **M6:** a failed observation keeps `Failed` as its primary disposition; the coverage result is host evidence outside the observation and its digest; O10 applies first.
- **M7:** as C005: an operational limit reached during evaluation is a void attempt, recurring or not; a semantic charge over its meter or bound is a violation; a static requirement is an admission refusal.
- **Aperture codes:** it completes the delegation from C006: `ReadApertureUnauthorized`, an admission refusal (class H, terminal once durable), and `ReadOutsideAperture`, an evaluation-time stop of a read outside the accepted aperture (class H, terminal, no observation), both target codes outside the census; neither is an Ambyte observation or a coverage refusal.
- **Alignment:** it aligns C003's description of fixed-operation results with the matrix: today's fixed obstructions are terminal results whose class the matrix assigns per cause, some tagged language-class results and some host refusals; no kind produces an Ambyte language failure today. No ruling of C003 or C004 changes.

Not ruled, or reported for the owner: the fourth class as a refinement of O2; the changes to current `FixedOperation` behaviour; that M5 removes today's requeue of a refused submission when a package or admission policy is installed, and that no requirement to wait for a later installation was found, which is not proof that none exists; that the other answer to M6 would change the specification's settlement order; C002's open items 1 and 3; how key deferral meets fixed footprint conflict in a mixed batch; section B4's sentence that conflicts with C001; and whether an admission refusal can become terminal in the host mode without a WAL, where nothing is durable.

## Bound U

The section [The bound `U`: computation and carriage](one-admission-path.md#the-bound-u-computation-and-carriage) of the design is ruling C008 of 2026-11-30, for flyingrobots/echo#1051. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording over three rounds. The owner may overrule it. It refines O7 and C005 and changes no adopted decision:

- **U1:** the compiler computes `U`; the lowerer, the verifier and installation recompute it. Installation compares the complete tagged value of the embedded `semanticBound` and the top-level `semantic_bound` with its own result. It is a boundary check, not an independent calculator. Equal sums do not prove that the translation preserved the charged events (C5); W9 makes that connection.
- **U2:** domain checks D1 to D8, including empty `inputConstraints` and the read before the requirement, then an event-by-event checked `u64` sum under spec L2 and `ambyte-tariff/2`. The subreasons are `Overflow`, `MissingPrice` and `UnsupportedConstruct`. `U` = 1,048,584 for the retained program.
- **U3:** the value `{tariff, units: u64}` carried as `semanticBound` in the target IR intent and `semantic_bound` at the top of the package, replacing `U_reference` and the fixture. The oracle's reader must be updated before W9 runs on the replacement package; it never uses the supplied bound as calculation input.
- **U4:** a named refusal for each isolated mutation at each stage, with typed installation variants over closed enums.
- **U5:** `U`, `B`, the five execution ceilings and `R` are distinct. `M` is a type bound, not a ceiling.
- **U6:** the frozen provider refusal kinds are kept, with `echo.provider.semantic-bound-*` codes and distinct subjects.
- **U7:** the one current target IR schema is replaced; no new target profile version.

Clarified by C010 (2026-11-30): Echo publishes the target IR schema, but its source change originates in the compiler's ABI fragment and reaches Echo through a generated contract pack. This changes no ruling. It also corrects C005's description without changing that ruling: the unreachable multiplication-overflow case of Table 26 now points to the overflow vectors, and refusals not yet implemented are worded as requirements. Not ruled, or for the owner: waiving the fixture-installation acceptance of flyingrobots/echo#1045; the authored `max_steps` of the replacement package; any new provider refusal kind (an ABI revision; none is introduced). Owed: the oracle-reader update, flyingrobots/amblicit#376 (a prerequisite of flyingrobots/echo#1056). flyingrobots/amblicit#359 must emit the field, without a new target profile version; its requirements were updated, and nothing in the compiler emits it yet.

## Bounded-read grant

The section [The bounded-read grant: read capability and authorized aperture](one-admission-path.md#the-bounded-read-grant-read-capability-and-authorized-aperture) of the design is ruling C009 of 2026-11-30, for flyingrobots/echo#1077. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It fixes the representation C006 left open and changes no adopted decision or earlier ruling:

- **G1:** a `BoundedRead` grant is a canonical document whose identity is the invocation's `authority_grant_identity`. Policy and grant are installed together by one operation that refuses a mismatched pair; a host without a grant matching its policy leaves bounded reads pending, without a code, after step A; admitted evidence keeps its grant.
- **G2:** `capabilities` is a closed, sorted label array; its one label is `ReadAtoms`, and `[]` lacks the capability. The evaluator reads it from the admitted evidence. The witness compares structured violation fields, never `Debug` strings or violation digests. The Ambyte specification does not state this rule for the typed-atom profile; the comparison is agreement with the oracle under C006, not specification conformance.
- **G3:** per-worldline authorizations, bytewise ordered, each either explicit node keys or an explicit whole worldline; at most 64 entries and 65,536 keys, refused from array headers; at most 5,574,796 encoded bytes.
- **G4:** C007's order is kept: step A, the grant skip, the C005 checks, then the aperture check, which does not depend on capability membership.
- **G5:** existing invocation, policy, receipt and package layouts and hash recipes are unchanged; unchanged fixed-operation bytes and identities are an acceptance requirement.
- **G6:** admitted records retain the grant bytes once; three recovery checks apply to admitted records only, and durable admission refusals are neither rejected nor re-admitted.

It also corrects C006's description of the read capability's source without changing that ruling. Worked examples: flyingrobots/echo#1078 exercises A, A′, C and C′ (Table 61); flyingrobots/echo#1082 exercises B. Not ruled, or for the owner: C006's owner item 1; the kind-dependent derivation of `authority_grant_identity`; the limits as policy choices; immediate revocation; the specification rule, which is flyingrobots/amblicit#382's.

## Format transition order

The section [Format transition: merge order and interim pins](one-admission-path.md#format-transition-merge-order-and-interim-pins) of the design is ruling C010 of 2026-11-30, for flyingrobots/echo#1076. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording over three rounds. The owner may overrule it. It changes no adopted decision or earlier ruling:

- **F1:** the merges happen in this order: the compiler's emission (flyingrobots/amblicit#359), then Echo's replacement (flyingrobots/echo#1052), then the compiler's adoption of Echo's package. #1052 must repair the predecessor control so that it still proves both propositions.
- **F2:** no `main` pins a commit that has not merged. By default the compiler commit `E` that Echo pins is reachable from the compiler's `main`; the compiler adopts Echo's package from Echo's merge commit, with provenance.
- **F3:** #1052 promotes the components, with final-state G4 evidence and digests that match its manifest.
- **F4:** #1052 regenerates the fixture with `E` and proves generation by a byte comparison in the public witness. The oracle reader (flyingrobots/amblicit#376) keeps its three checks.
- **F5:** the fixture-dependent tests are found mechanically and re-derived at the merged commit; every hard-coded field-count encoding is updated; every assertion is kept; the ten-field package is refused structurally under its own pin.
- **F6:** #359 owns the compiler ABI fragment, contract pack, encoder, `TargetIrIntent` and a new typed-read golden. Emission may merge before an Echo-component witness passes; #1052 cannot merge without one.

Not ruled, or for the owner:

- the design-branch pin exception;
- green compiler CI is procedural, because the compiler's `main` requires no status checks;
- the intentionally incomplete interval.

## Bounded-read meter entry points

The subsection [Which evaluators apply this kind's meter](one-admission-path.md#which-evaluators-apply-this-kinds-meter-ruling-c011) of the design is ruling C011 of 2026-11-30, for flyingrobots/echo#1094. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It is a clarification of C006 rule 1, not an amendment, and changes no adopted decision or earlier ruling.

- **E1:** the kind is fixed by the package bytes. Both existing entry points that run it (the standalone evaluator R6 and the effect-frame read) and the planned admitted evaluator must apply the kind's one meter; no caller may choose a meter. Today both existing entry points use the shared meter.
- **E2:** the meter must charge no step per byte at node-atom read delivery and graph read delivery, where read bytes and allocation still bound the work per byte. At bytes equality, the per-byte equality charge is removed only for an operand-producing expression form shown, by enumeration, to allocate the operand's length, and is retained for any form where that cannot be established; the retained program's two operand forms are shown to allocate their lengths. A separate guard is a finite bound, not equivalent protection.
- **E3:** the selection must be scoped to the read component and restored on success and on error; accumulated usage and `atomic_charges` must be kept and effective limits restored as `with_component` restores them. No panic-safety claim.
- **E4:** recorded operational counters are regenerated from actual runs with provenance; arithmetic expectations are never written as measurements; historical measurements stay historical. The caller inventory covers the whole repository: no production settlement caller was found; the executable public compiler witness (`xtask/examples/source_functions_public_runtime.rs`), run by hand, replays measured counts and asserts relative step counts between programs, which the implementation must re-run.
- **E5:** rule 1 scopes the meter by kind and rule 2 scopes admission to C005's domain; C006's summary "over C005's proof domain" describes the admission claim. Graph-read packages' step counts will change when the meter is implemented; they stay outside installation and admission.

Not ruled, or for the owner: the fixture manifest's operational counters change and its fitted-line entry is removed when the meter is implemented; an unmerged local branch that pins the old counts becomes historical; nothing here establishes completion at the declared maximum, since `R` is unproved; the executable witness's relative step checks are known to survive only once it is run by hand.

## Compiler knowledge of the bounded-read kind

The subsection [How the compiler knows the kind](one-admission-path.md#how-the-compiler-knows-the-kind-ruling-c012) of the design is ruling C012 of 2026-11-30, for flyingrobots/echo#1097. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a third round. The owner may overrule it. It is a clarification of C008 and changes no adopted decision or earlier ruling; its graph-read case depends on the owner.

- **K1:** the compiler decides the kind from the target configuration it selected and bound for the build, with the lowerer's predicate (`echo.dpo@1`, `apiVersion` `echo.operation-lowering-configuration/v1`, `programKind` `compiler-produced-bounded-read/v1`). "No configuration" and "another kind" both give no field, and neither certifies that the program is not a bounded read. The classification applies to a configuration that reaches it; every other check is unchanged and stays where it is, and the ruling states the position of no other check except that binding precedes classification. For an `echo.dpo@1` configuration that reaches classification in a build that proceeds to provider lowering, classification fails if the configuration is not a map, lacks a text `apiVersion`, or has Echo's `apiVersion` without a text `programKind`; any other text `apiVersion` is another kind. `graphReads` means presence of the key. Classification establishes the kind only; host schema validation and the lowerer's checks are unchanged. An external-action build that passes the existing checks is not classified and is unchanged; that narrowing was made after the council's rounds, on independent review.
- **K2:** the intents required to carry the field are those C008 requires it in. Under C008 as ruled, that includes graph-read configurations: the classifier succeeds on them and reports the graph declaration, and target IR emission refuses them with `InvalidBound` before running the calculation.
- **K3:** other intents, and paths without a configuration, carry no field and never run the calculation; a configuration-free projection is not provider lowering.
- **K4:** for any other required intent, the compiler computes `U`, or refuses with `InvalidBound` and no artifact when the calculation refuses; it never omits the field.
- **K5:** the lowerer is the authority for a disagreement at lowering; this removes none of the verifier's or installation's checks.
- **K6:** late adoption. C010 pins, regenerates and witnesses with the emission commit `E`; reconciling that with a later exemption of graph-read configurations is reserved for the owner, and no replacement pin is authorized. It is recommended, not required, that the emission not merge before the owner decides.
- **K7:** what the compiler's tests and Echo's replacement must show is stated as behaviour, not as a plan: field presence and absence alongside acceptance, the negative lowering cases, and refusals asserted by diagnostic and by the absence of output. The existing graph-read publication check and its predecessor control stay in force; the control needs the repair that C010 requirement 3 already demands. That check requires its graph-read builds, made with the pinned compiler, to be accepted before it reaches the control, so with a compiler that follows rule 2 it fails at those builds whether or not the control is repaired: C010 step 2 cannot pass until the owner decides the graph-read question.

Rejected: a declaration in a compiler-owned artifact (a second hand-kept fact and a new format surface); a kind-free compiler rule with the lowerer ignoring the field elsewhere (drops C008's presence check); the lowerer computing the bound (removes the independent per-package check, changes C008's producer); a selector declared by the target profile (reverses C010's order); a structural guess and omission on refusal (unsound). For the owner, on the proposal recorded on flyingrobots/echo#1097: how C008 applies to graph-read configurations of the kind, with the amendments to C006, C008, this ruling's rule 5 and Echo's standalone decoder that an exemption would need; and the reconciliation of C010 that K6 reserves.

## Coverage of atom dependencies

Proposed; not ruled. The section [Coverage of a bounded read's atom dependencies](one-admission-path.md#coverage-of-a-bounded-reads-atom-dependencies-ruling-c013) of the design is the draft of ruling C013 of 2026-11-30, for flyingrobots/echo#1102. Rules K1 to K5 await independent counsel (codex). Rule K6 waits for the owner. Echo must not claim W9 conformance for a successful typed read until the specification replaces P7 with the relation of K1.

- **K1:** A dependency $\mathsf{atom}(w, n, t)$ or $\mathsf{atom\_absent}(w, n, t)$ is covered exactly when the pair $(w, n)$, warp and node together, is a member of the candidate's atom-read declarations; slot keys, the root key included, cover only slots. This rule does not waive coverage, and it does not close the key-adapter work of O12.
- **K2:** For this kind, the atom-read declarations are the `read_aperture` that admission accepted; no invocation, package or receipt field is added for them. It amends C006's statement that the aperture is not the coverage check.
- **K3:** The order restates C006, C007 and C009 and adds only the atom part of coverage. The v0 stale-basis witness shows that a stale read is never evaluated and that a fresh peer in the same Tick commits; it cannot distinguish "stale before keys" or "stale before capacity".
- **K4:** It corrects C007's statement that the specification does not require coverage for a failed observation: for atom dependencies, rule P7 does. Where the evidence lives is open.
- **K5:** It restates C003 and O11. Whether a Tick with several committed candidates is a commit without effects depends on every committed proposal in it.
- **K6 (pending the owner):** Answer A: atom-read declarations are checked by coverage only; a bounded read holds no D3 reservation. Answer B: the aperture takes part in D3.

Not ruled, or for the owner: K6; the arbitration between writers of different kinds in one unit (C007, owner item 6); the record that holds coverage evidence for `Failed` and `Aborted` candidates; the replacement of P7 belongs to the specification.

## What changed in the Ambyte oracle

O10 and O11 change two rules that the Ambyte oracle and specification already had. Commit [`3ea0f74d`](https://github.com/flyingrobots/amblicit/commit/3ea0f74d) of `flyingrobots/amblicit` implements both, with tests that failed first. Commit [`21a8750e`](https://github.com/flyingrobots/amblicit/commit/21a8750e) pins O10's dispositions for every position of a candidate and fixes the parent identity so that it never wraps.

- **O10:** if a selected candidate reports a violation, the tick settles nothing. Every intent that reports a violation is refused terminally (`RefusedViolation`), whatever order the candidates completed in. Every other evaluated candidate is `Aborted`: it stays pending and keeps its observation. Test: `a_violation_aborts_the_whole_settlement`.
- **O11:** a commit with no effects advances the parent and leaves the state unchanged, so an intent that names the old parent is then stale. Test: `commit_without_effects_advances_the_parent`.

O5 and O14 confirm behaviour the oracle already had. The other decisions concern Echo only.

The oracle defines "the affected settlement unit" as the whole tick, because the oracle has one head. In Echo, ruling C004 defines that unit as one head's Action batch in one scheduler pass (see [Settlement unit](#settlement-unit)). Under O10, a peer's language failure in an aborted settlement is not terminal: no outcome was recorded, so it is decided again in a later tick.

## Not done

No Echo code changed with these rulings. Since then, flyingrobots/echo#1045 implements installation of the bounded-read kind (C006, V1); its invocation, evaluation and meter are not implemented. The identifiers O1 to O14 belong to this design and map to no numbered ADR; ruling C002 reconciles them with flyingrobots/echo#1027. Implementation follows the design's gated migration, G0 onwards, tracked in flyingrobots/echo#1049.
