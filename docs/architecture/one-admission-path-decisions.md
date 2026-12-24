<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# One Admission Path: Owner Decisions

- **Status:** Accepted. **Not implemented**, except the installation of the bounded-read program kind (flyingrobots/echo#1045, ruling C006), that kind's step meter (flyingrobots/echo#1079, rulings C006 and C011), that kind's admitted evaluator, reachable only through the `AdmittedEvaluator` trait; admission of the kind and dispatch from preparation are not implemented (flyingrobots/echo#1046, rulings C006, C007 and C011), the decoding of its ten-field invocation, which is then refused as the design's [refusal order](one-admission-path.md#bounded-read-refusal-order) states (flyingrobots/echo#1074, rulings C005 and C006), the calculation of ruling C008's `U` in the crate `echo-edict-semantic-bound`, which has no callers (flyingrobots/echo#1075), and gate G2: the common evaluator for fixed operations (flyingrobots/echo#1043) and one settlement authority for Action batches (flyingrobots/echo#1044); no other Echo code follows this design yet.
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

Ruled afterwards by [C017](#open-questions-of-ruling-c002) on 2026-12-02: the Ambyte effect profile governs every `EdictEffect` input (so R2 and R3 apply to every effect program); flyingrobots/echo#1027 is approved; fixed operations do not retire.

## Commit receipt identity

The section [Commit receipt identity (O11)](one-admission-path.md#commit-receipt-identity-o11) of the design is ruling C003 of 2026-11-30, for flyingrobots/echo#1041. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It refines O11 and changes no adopted decision:

- **I1:** every commit, including one whose committed proposals have no effects, carries a tick receipt bound into its commit identity and advances the parent and the frontier.
- **I2:** an Action batch Tick with no committed candidate is not a commit: the parent and frontier are unchanged. Echo today commits an all-refused Tick; that diverges from the specification's L4.
- **I3:** outcomes in successive commits are told apart by the receipt's existing bindings; occurrences within one commit by the decision coordinate, which committed outcomes also carry.
- **I4:** after a commit, an exact-basis intent naming the old parent is refused stale; fixed operations keep O4's dependency-scoped validity.
- **I5:** a terminal result (host refusal or language failure) in a Tick that is not a commit is recorded with the parent and frontier unchanged, attributable to the attempt that decided it, and never reconsidered; its encoding is left to the implementing task and G7.
- **I6:** the rule applies to every Action batch Tick on a head, fixed operations included, because one batch can mix kinds.

_Ruling C016 (2026-11-30) narrows I2, I5 and I6 by its decision N6-b: they apply to an Action batch Tick whose frozen admitted unit contains a bounded read; a Tick whose unit holds only fixed operations and in which no candidate commits keeps today's empty commit. The earlier text is quoted in the C016 entry._

Clarified after the council's rounds, from independent review of the pull request: a Tick whose candidates end in a terminal language failure (`Failed`) and in which nothing commits is covered by I2 and I5, as a Tick with no committed candidate and a terminal non-commit result. Its parent and frontier are unchanged, its complete observation is retained, it is attributable to the attempt that decided it, it is not reconsidered, and it stays distinct from a host refusal. This is a clarification inside I2 and I5, not a new decision.

Reported for the owner: I6 stops an all-refused fixed-operation Tick from advancing the parent; Section 6.2 of the Ambyte specification records "no outcome" for an aborted settlement while refusing the violating intent terminally; strand settlement advances a frontier with no receipt bound into its commit identity.

## Settlement unit

The section [B6a. The settlement unit and its commit point (O13)](one-admission-path.md#b6a-the-settlement-unit-and-its-commit-point-o13) of the design is ruling C004 of 2026-11-30, for flyingrobots/echo#1042. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It refines O10 and O13 and changes no adopted decision:

- **S1:** the atomic settlement unit is one head's Action batch in one scheduler pass. Nothing is claimed across heads; heads that share a worldline are not independent, and a later head's unit is built on an earlier head's successor. A filesystem WAL keeps refusing a pass that would write more than one Tick transaction.
- **S2:** the sync of the unit's commit marker is the event that makes it durable, in the live host or when a reopening host's lease syncs it. Where the live host rolled back and returned an error, that does not establish absence from durable history.
- **S3:** claimed now: the fault-free path with recovery after reconstructing the host in the same process, in-process rollback for errors the host catches before the marker is written, and the live half of a failed marker sync. Recovery immediately after a fault, crash survival, reader isolation and the coordinator-error path wait for gate G7.
- **S4:** O10's affected settlement unit is the S1 unit. An abort is a disposition of that unit, recorded durably without an application commit and without advancing the parent or the frontier position.

_The owner's ruling of 2026-12-23 supersedes the parts of S1 beginning “Nothing is claimed across heads” and “A filesystem WAL keeps refusing” for WAL v2: see [the entry](#owner-ruling-of-2026-12-23-scheduler-rounds-c004-and-c016). Not implemented._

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
- **V3:** the receipt scope is synthetic (the root warp and the invocation identity). It is never dereferenced, attribution stays by candidate position, and recovery checks it for equality. _Clarified on 2026-11-30 (review of flyingrobots/echo#1194): parent-state validation checks the whole scope, `R` included; the log-only scan attests the correspondence to `I` and the scope hash's consistency, not `R`._
- **V4:** missing, wrong-type and oversized reads take the `ambyte-tariff/2` outcomes (`missing`, `wrong_type`, `too_large`, each charge 5). The kind has its own meter over C005's proof domain. Admission refuses with `OperationalRequirementExceeded { reason: NoProvedBound }` until the requirement `R` is derived and fits the effective allowances.
- **V5:** five package decode vectors derived from the retained fixture, with the pin checked first and an explicit error mapping.

The ruling sets a fail-closed contract. It does not establish that the retained package fits: `R` was unproved when it was ruled, so admission refuses until `R` is derived from the source. flyingrobots/echo#1080 has since derived `R` for the retained shape (design, Table 31g), and admission's comparison with the allowances is flyingrobots/echo#1081. _Amended on 2026-12-01 by ruling C015; the decision record quotes the earlier text._ During the first implementation (flyingrobots/echo#1045) the ruling's description was clarified, without changing the ruling: installation is structural and installs a package that passes its checks (for the bound fields, C015 rule 4 and Table 56e; amended on 2026-11-30 by ruling C015, and the decision record quotes the earlier text), and rule 4 places the check against `R` at invocation admission, which refuses every invocation of the kind until `R` is proved (Table 32's remark on the accepted vector and the retained-package statements now say so); and the bounded-read host policy, carried by the package-admission policy, binds installation's target support and the host's operational ceilings, not the read capability or aperture, which flyingrobots/echo#1077 settles. The same implementation also clarified rule 6: the delegated budget `{ steps: max_steps, read_bytes: maxReadBytes, write_bytes: 0 }` uses the effective (host-lowered) values, and the package-admission contract check runs on them; the package bytes keep their declared values. Implementation review added that an installation the retained form would refuse is refused at admission: admission runs recovery's own checks on the installation it would retain before issuing a token, and refuses earlier a zero-step policy maximum and a host policy naming more than 256 target identities. **Amendment to V5's error-mapping table (Table 30).** During the first implementation, the row "canonical CBOR decode failure of the outer package bytes: `MalformedCanonicalBytes`" was amended into two rows by the outer decoder's categories: its `NonCanonical` category (a supported value that does not reproduce the supplied bytes, for example a non-minimal length) is `NonCanonical`, and every other category, including truncation, unsupported CBOR such as indefinite lengths, duplicate keys and resource limits, is `MalformedCanonicalBytes`. A first wording that said "well-formed" was corrected in review: an indefinite length is well-formed CBOR and is `MalformedCanonicalBytes`. The reason: the outer bytes are decoded before their kind is known, through one mapping shared by every package kind, which already returns `NonCanonical` for that category; it is a finer and correct distinction, and following the original row would have changed existing kinds' errors. This is an amendment of the table, not a clarification of wording. Claude decided it under the owner's delegation; independent counsel's agreement is sought in the review of flyingrobots/echo#1090. Not ruled, or for the owner: the peer abort that a grant lacking the read capability causes under O10; waiving the fixture-installation acceptance of flyingrobots/echo#1045; and the overtaken pilot-rule and experimental-flag wording.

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

- **U1:** for a package whose configuration does not declare `graphReads`, the compiler computes `U`, the lowerer, the verifier and installation recompute it, and installation compares the complete tagged value of the embedded `semanticBound` and the top-level `semantic_bound` with its own result. A graph-read package carries neither field, and no party computes, recomputes or compares a bound for it. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._ It is a boundary check, not an independent calculator. Equal sums do not prove that the translation preserved the charged events (C5); W9 makes that connection.
- _Ruling C015 (2026-11-30) supersedes the part of the entry beginning “for a package whose configuration does not declare `graphReads`, the compiler computes `U`” that concerns a configuration that does not declare `graphReads`: the carriage of the bound for such a configuration, and each boundary's checks and refusals, are stated by C015 rule 4 and Table 56e. The part that concerns a configuration that declares `graphReads` is the owner's amendment A1 and is unchanged._
- **U2:** domain checks D1 to D8, including empty `inputConstraints` and the read before the requirement, then an event-by-event checked `u64` sum under spec L2 and `ambyte-tariff/2`. The subreasons are `Overflow`, `MissingPrice` and `UnsupportedConstruct`. `U` = 1,048,584 for the retained program.
- **U3:** the value `{tariff, units: u64}` carried as `semanticBound` in the target IR intent and `semantic_bound` at the top of the package, for a configuration that does not declare `graphReads`, replacing `U_reference` and the fixture; a graph-read package carries neither, and each consumer refuses either. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._ The oracle's reader must be updated before W9 runs on the replacement package; it never uses the supplied bound as calculation input.
- _Ruling C015 (2026-11-30) supersedes the part of the entry beginning “the value `{tariff, units: u64}` carried as `semanticBound`” that concerns a configuration that does not declare `graphReads`: the carriage of the bound for such a configuration, and each boundary's checks and refusals, are stated by C015 rule 4 and Table 56e. The part that concerns a configuration that declares `graphReads` is the owner's amendment A1 and is unchanged._
- **U4:** a named refusal for each isolated mutation at each stage, with typed installation variants over closed enums.
- **U5:** `U`, `B`, the five execution ceilings and `R` are distinct. `M` is a type bound, not a ceiling.
- **U6:** the frozen provider refusal kinds are kept, with `echo.provider.semantic-bound-*` codes and distinct subjects.
- **U7:** the one current target IR schema is replaced; no new target profile version.

Clarified by C010 (2026-11-30): Echo publishes the target IR schema, but its source change originates in the compiler's ABI fragment and reaches Echo through a generated contract pack. This changes no ruling. It also corrects C005's description without changing that ruling: the unreachable multiplication-overflow case of Table 26 now points to the overflow vectors, and refusals not yet implemented are worded as requirements. Not ruled, or for the owner: waiving the fixture-installation acceptance of flyingrobots/echo#1045; the authored `max_steps` of the replacement package; any new provider refusal kind (an ABI revision; none is introduced). Owed: the oracle-reader update, flyingrobots/amblicit#376 (a prerequisite of flyingrobots/echo#1056). flyingrobots/amblicit#359 must emit the field where C015 rule 4's compiler steps require it, without a new target profile version; its requirements were updated, and when this was ruled nothing in the compiler emitted it (the emission merged at compiler `75f78f51`). _Amended on 2026-11-30 by ruling C015; the decision record quotes the earlier text._

## Bounded-read grant

The section [The bounded-read grant: read capability and authorized aperture](one-admission-path.md#the-bounded-read-grant-read-capability-and-authorized-aperture) of the design is ruling C009 of 2026-11-30, for flyingrobots/echo#1077. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It fixes the representation C006 left open and changes no adopted decision or earlier ruling:

- **G1:** a `BoundedRead` grant is a canonical document whose identity is the invocation's `authority_grant_identity`. Policy and grant are installed together by one operation that refuses a mismatched pair; a host without a grant matching its policy leaves bounded reads pending, without a code, after step A; admitted evidence keeps its grant.
- **G2:** `capabilities` is a closed, sorted label array; its one label was `ReadAtoms`, and `[]` lacks the capability. _Amended by the owner on 2026-12-23: `Discover` is a second label (see [the amendment](#owner-amendment-of-2026-12-23-c009-the-label-discover))._ The evaluator reads it from the admitted evidence. The witness compares structured violation fields, never `Debug` strings or violation digests. The Ambyte specification does not state this rule for the typed-atom profile; the comparison is agreement with the oracle under C006, not specification conformance.
- **G3:** per-worldline authorizations, bytewise ordered, each either explicit node keys or an explicit whole worldline; at most 64 entries and 65,536 keys, refused from array headers; at most 5,574,796 encoded bytes.
- **G4:** C007's order is kept: step A, the grant skip, the C005 checks, then the aperture check, which does not depend on capability membership.
- **G5:** existing invocation, policy, receipt and package layouts and hash recipes are unchanged; unchanged fixed-operation bytes and identities are an acceptance requirement.
- **G6:** admitted records retain the grant bytes once; three recovery checks apply to admitted records only, and durable admission refusals are neither rejected nor re-admitted.

It also corrects C006's description of the read capability's source without changing that ruling. Worked examples: flyingrobots/echo#1078 exercises A, A′, C and C′ (Table 61); flyingrobots/echo#1082 exercises B. Not ruled, or for the owner: C006's owner item 1; the kind-dependent derivation of `authority_grant_identity`; the limits as policy choices; immediate revocation; the specification rule, which is flyingrobots/amblicit#382's.

## Format transition order

The section [Format transition: merge order and interim pins](one-admission-path.md#format-transition-merge-order-and-interim-pins) of the design is ruling C010 of 2026-11-30, for flyingrobots/echo#1076. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording over three rounds. The owner may overrule it. It changes no adopted decision or earlier ruling:

- **F1:** _Amended by C015 (2026-11-30, reversed in part 2026-12-01): the merges happen in this order: flyingrobots/amblicit#401, whose merge is `E` (the domain-sensitive emission with the contract pack `typed-failures-bound-v1`), then flyingrobots/echo#1052 adopting that pack with the fixtures and final promoted components, then the compiler's adoption of Echo's package from that merge; the `/v3`-only catalog root (flyingrobots/amblicit#374) and flyingrobots/echo#1029 land after #1052. The earlier entry follows, historical:_ the merges happen in this order: the compiler's emission (flyingrobots/amblicit#359), then Echo's replacement (flyingrobots/echo#1052), then the compiler's adoption of Echo's package. #1052 must repair the predecessor control so that it still proves both propositions.
- **F2:** no `main` pins a commit that has not merged. The compiler commit `E` that Echo pins is reachable from the compiler's `main` or, by the owner's amendment, from its `design/ambyte-language` branch, and is merged and immutable; the compiler adopts Echo's package from Echo's merge commit, with provenance. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._
- **F3:** _Amended by C015 (2026-11-30, reversed in part 2026-12-01): flyingrobots/echo#1052 promotes the components, once. The earlier entry follows, historical:_ #1052 promotes the components, with final-state G4 evidence and digests that match its manifest.
- **F4:** #1052 regenerates the fixture with `E` and proves generation by a byte comparison in the public witness. The oracle reader (flyingrobots/amblicit#376) keeps its three checks.
- **F5:** _Amended by C015 (2026-11-30): the structural refusal under its own pin applies to the retained in-domain fixture as a ten-field package; an outside-domain ten-field package is decided by C015 Table 56e. The earlier entry follows, historical:_ the fixture-dependent tests are found mechanically and re-derived at the merged commit; every hard-coded field-count encoding is updated; every assertion is kept; the ten-field package whose configuration does not declare `graphReads` is refused structurally under its own pin.
- **F6:** _Amended by C015 (2026-11-30, reversed in part 2026-12-01): the contract pack is `typed-failures-bound-v1` of C015 rule 10, with `effect-cost-catalog-v1` restored to its bytes at `aa8c7cbf`. The earlier entry follows, historical:_ #359 owns the compiler ABI fragment, contract pack, encoder, `TargetIrIntent` and a new typed-read golden. Emission may merge before an Echo-component witness passes; #1052 cannot merge without one.

Not ruled, or for the owner:

- the design-branch pin exception (decided by the owner on 2026-11-30: allowed; see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30));
- green compiler CI is procedural, because the compiler's `main` requires no status checks;
- the intentionally incomplete interval.

## Bounded-read meter entry points

The subsection [Which evaluators apply this kind's meter](one-admission-path.md#which-evaluators-apply-this-kinds-meter-ruling-c011) of the design is ruling C011 of 2026-11-30, for flyingrobots/echo#1094. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a second round. The owner may overrule it. It is a clarification of C006 rule 1, not an amendment, and changes no adopted decision or earlier ruling.

- **E1:** the kind is fixed by the package bytes. Both existing entry points that run it (the standalone evaluator R6 and the effect-frame read) and the planned admitted evaluator must apply the kind's one meter; no caller may choose a meter. Both existing entry points now apply the kind's meter (flyingrobots/echo#1079); since flyingrobots/echo#1046 the admitted evaluator is implemented and applies it too, reachable only through the `AdmittedEvaluator` trait; admission of the kind and dispatch from preparation are not implemented.
- **E2:** the meter must charge no step per byte at node-atom read delivery and graph read delivery, where read bytes and allocation still bound the work per byte. At bytes equality, the per-byte equality charge is removed only for an operand-producing expression form shown, by enumeration, to allocate the operand's length, and is retained for any form where that cannot be established; the retained program's two operand forms are shown to allocate their lengths. A separate guard is a finite bound, not equivalent protection.
- **E3:** the selection must be scoped to the read component and restored on success and on error; accumulated usage and `atomic_charges` must be kept and effective limits restored as `with_component` restores them. No panic-safety claim.
- **E4:** recorded operational counters are regenerated from actual runs with provenance; arithmetic expectations are never written as measurements; historical measurements stay historical. The caller inventory covers the whole repository: no production settlement caller was found; the executable public compiler witness (`xtask/examples/source_functions_public_runtime.rs`), run by hand, replays measured counts and asserts relative step counts between programs, which the implementation must re-run.
- **E5:** rule 1 scopes the meter by kind and rule 2 scopes admission to C005's domain; C006's summary "over C005's proof domain" describes the admission claim. Graph-read packages' step counts will change when the meter is implemented; they stay outside installation and admission.

Not ruled, or for the owner: the fixture manifest's operational counters change and its fitted-line entry is removed when the meter is implemented; an unmerged local branch that pins the old counts becomes historical; nothing here establishes completion at the declared maximum, since `R` is unproved; the executable witness's relative step checks are known to survive only once it is run by hand.

## Compiler knowledge of the bounded-read kind

The subsection [How the compiler knows the kind](one-admission-path.md#how-the-compiler-knows-the-kind-ruling-c012) of the design is ruling C012 of 2026-11-30, for flyingrobots/echo#1097. Claude made it under the owner's delegation, after independent counsel (codex) approved its wording in a third round. The owner may overrule it. It is a clarification of C008 and changes no adopted decision or earlier ruling; its graph-read case was decided by the owner on 2026-11-30. _Changed on 2026-11-30 as a consequence of the owner's decision (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._

- **K1:** the compiler decides the kind from the target configuration it selected and bound for the build, with the lowerer's predicate (`echo.dpo@1`, `apiVersion` `echo.operation-lowering-configuration/v1`, `programKind` `compiler-produced-bounded-read/v1`). "No configuration" and "another kind" both give no field, and neither certifies that the program is not a bounded read. The classification applies to a configuration that reaches it; every other check is unchanged and stays where it is, and the ruling states the position of no other check except that binding precedes classification. For an `echo.dpo@1` configuration that reaches classification in a build that proceeds to provider lowering, classification fails if the configuration is not a map, lacks a text `apiVersion`, or has Echo's `apiVersion` without a text `programKind`; any other text `apiVersion` is another kind. `graphReads` means presence of the key. Classification establishes the kind only; host schema validation and the lowerer's checks are unchanged. An external-action build that passes the existing checks is not classified and is unchanged; that narrowing was made after the council's rounds, on independent review.
- **K2:** the intents required to carry the field are those C008 requires it in, which by the owner's amendment exclude graph-read configurations: the classifier must succeed on them and report the graph declaration, and they must get no field and no calculation. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._
- _Ruling C015 (2026-11-30) supersedes the part of the entry beginning “the intents required to carry the field” that concerns a configuration that does not declare `graphReads`: a non-graph bounded-read intent runs the domain check if it reaches that step of C015 rule 4, and only a valid program inside the domain carries the field; see C012 rule 2. The part that concerns a configuration that declares `graphReads` is the owner's amendment A1 and is unchanged._
- **K3:** other intents, and paths without a configuration, carry no field and never run the calculation; a configuration-free projection is not provider lowering.
- **K4:** _Amended by C015 (2026-11-30): the compiler follows C015 rule 4's compiler steps (Table 56e's compiler column); only a program inside the domain reaches the calculation. The earlier entry follows, historical:_ for any other required intent, the compiler computes `U`, or refuses with `InvalidBound` and no artifact when the calculation refuses; it never omits the field.
- **K5:** the lowerer is the authority for a disagreement at lowering; this removes none of the verifier's or installation's checks.
- **K6:** late adoption does not arise: the owner decided on 2026-11-30, before the compiler's emission merged, so C010's requirements on `E` apply unchanged; the reservation and the recommendation are spent. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._
- **K7:** what the compiler's tests and Echo's replacement must show is stated as behaviour, not as a plan: field presence and absence alongside acceptance, the negative lowering cases, and refusals asserted by diagnostic and by the absence of output. The existing graph-read publication check and its predecessor control stay in force; the control needs the repair that C010 requirement 3 already demands. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._
- _Ruling C015 (2026-11-30) supersedes the part of the entry beginning “what the compiler's tests and Echo's replacement must show” that concerns a configuration that does not declare `graphReads`: the carriage of the bound for such a configuration, and each boundary's checks and refusals, are stated by C015 rule 4 and Table 56e; each outcome is asserted by its Table 56e row's output contract. The entry's refusals are bound-field refusals; a validity outcome, including a graph read's out-of-range maximum, which the verifier reports with a `rejected` report (Table 56e row 19), is asserted by its row's output contract, for every configuration. The part that concerns a configuration that declares `graphReads` is the owner's amendment A1 and is unchanged._

Rejected: a declaration in a compiler-owned artifact (a second hand-kept fact and a new format surface); a kind-free compiler rule with the lowerer ignoring the field elsewhere (drops C008's presence check); the lowerer computing the bound (removes the independent per-package check, changes C008's producer); a selector declared by the target profile (reverses C010's order); a structural guess and omission on refusal (unsound). The owner decided the graph-read rule on 2026-11-30, before the compiler's emission merged, so the late-adoption question, which arose only if the emission merged first, did not arise; see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30).

## Owner amendments of 2026-11-30

The section [Owner amendments of 2026-11-30](one-admission-path.md#owner-amendments-of-2026-11-30) of the design records two decisions the owner made on 2026-11-30. They amend rulings C006, C008 and C010, which Claude made under the owner's delegation, and settle what ruling C012 left to the owner.

- **A1 ([decision](https://github.com/flyingrobots/echo/issues/1097#issuecomment-7294073190)):** a bounded-read package whose configuration declares `graphReads` (key presence) must carry no bound: neither `semanticBound` nor `semantic_bound`. Every acceptance boundary that knows the configuration must refuse either if present: the lowerer for the intent field; the verifier, the standalone decoder and installation for the package field and the embedded intent field. The published schema is a structural check that cannot see the configuration, so it makes the package field optional; that is the decider's reading of the owner's decision, made under delegation, and the owner may overrule it. A package whose configuration does not declare `graphReads` and that lacks its bounds stays refused, and installation still refuses graph-read packages. This is one current, configuration-dependent contract, never a fallback. The standalone decoder must decode a graph-read package with its ten-field envelope, so that it can still run outside installation (C011). Pricing graph reads is left until traversal is in scope.
- **A2 ([decision](https://github.com/flyingrobots/echo/issues/1052#issuecomment-7294073630)):** Echo's required check may pin a compiler commit reachable only from the compiler's `design/ambyte-language` branch. The pin still names a merged, immutable commit.
- **Consequences for C012:** its graph-read rule (refuse at emission with `InvalidBound`) is superseded: a graph-read configuration gets no field and no calculation, and the build proceeds. Its late-adoption reservation and its recommendation to hold the emission's merge are spent, because the owner decided before the emission merged. The owner decided at 2026-11-30 22:36 UTC; the emission, flyingrobots/amblicit#387, merged afterwards, at 2026-12-01 00:20 UTC, as merge commit `75f78f51e96df1db1af90fcb28c907e1462ea78d`.

**The earlier text of each amended passage.** Each passage is quoted as it stood at Echo `de5c1e80`. The marked lines of the design are counted by this command, run from the repository root:

```sh
python3 -c 'import re,sys; L=open(sys.argv[1]).read().splitlines(); m=[(n,l) for n,l in enumerate(L,1) if re.search(r"amended by the owner on 2026-11-30|changed on 2026-11-30|decided by the owner on 2026-11-30",l,re.I)]; a2=[n for n,l in m if "#a2-" in l]; print(len(m),"marked lines;",len(m)-len(a2),"A1;",len(a2),"A2 at",a2)' docs/architecture/one-admission-path.md
```

When this entry was written, it printed 29 marked lines: 26 under A1, including those changed as a consequence of it, and 3 under A2.

- C006, "The bound U replaces this layout", first two sentences: "add a compiler bound to the package as a new top-level field of this map; ruling C008 names it `semantic_bound` and fixes its encoding, which makes Table 29 eleven fields. Under the version policy that change replaces the ten-field layout."
- C008, "In the package", map header: "The map header becomes `ab`."
- C008, "Decoding at installation", "Both are InvalidStructure": "Both are `InvalidStructure`."
- C008, Table 51 caption: "_Table 51. Who computes `U`. "Equal" means the complete tagged value: equal `tariff` text and equal `units`._"
- C010, "Not ruled", item 3: "3. **The interval is intentionally incomplete.** Between the first and second merges, a new compiler with the old provider does not build a bounded read."
- C010, "The order", interval paragraph (whole sentence): "A new compiler with the old provider does not build a bounded read; for example, the manual consumer witness pinned to Echo `49e9efb6` is expected to fail with the emitting compiler."
- C006, "The bound U replaces this layout": "From then on the decoder must refuse a package without the field, and the retained fixture, the standalone decoder and the vectors below are regenerated in the same change. No decoder keeps both layouts."
- C008, "In the target IR": "The lowerer must require the key in an intent it lowers to `compiler-produced-bounded-read/v1` and refuse it in every other intent. That includes the other kinds under `echo.dpo@1` and every intent under `echo.dpo@2`,"
- C008, "In the package": "**In the package.** The bounded-read package map must gain the top-level key `semantic_bound`, as C006 anticipated. Table 29 then has eleven fields, and the read arm of the published schema (`schema.echo-provider-artifacts.cddl:1463-1474`) must gain `"semantic_bound": semantic-bound`."
- C008, "Decoding at installation": "**Decoding at installation.** Echo's decoder must refuse a bounded-read package in these cases: - without `semantic_bound`, or with a malformed one: a missing, extra or mistyped key, an empty `tariff`, or `units` not major type 0; - whose embedded target IR intent lacks `semanticBound` or has a malformed one."
- C008, "Decoding at installation", last sentence: "No decoder keeps the ten-field layout."
- C008, "Owed witness for the schema change": "- a bounded-read target IR and package with the field are accepted; - the same without it are refused; - intents of other kinds under `echo.dpo@1`, and intents under `echo.dpo@2`, are each exercised with and without the unexpected field: without it they lower as before, and with it they are refused."
- C008, Table 56: "| Lowering | `semanticBound` absent from a bounded-read intent | `InvalidSemanticArtifact` | `echo.provider.semantic-bound-missing` | `semanticBound` |"
- C008, Table 56: "| Lowering | `semanticBound` present in an intent of another kind or profile | `InvalidSemanticArtifact` | `echo.provider.semantic-bound-unexpected` | `semanticBound` |"
- C008, Table 56: "| Verification | Top-level `semantic_bound` absent or malformed | `InvalidSemanticArtifact` | `…-missing`, `…-malformed` | `semantic_bound` |"
- C008, Table 56: "| Verification | Embedded `semanticBound` absent or malformed | `InvalidSemanticArtifact` | `…-missing`, `…-malformed` | `semanticBound` |"
- C008, Table 56: "| Installation | Either field absent or malformed | `ArtifactInvalid` | `InvalidStructure` | None today; see below |"
- C010, "The order", step 2: "- `E` is reachable from the compiler's `main` (requirement 1);"
- C010, requirement 1, first condition: "- `git merge-base --is-ancestor E origin/main` succeeds in the compiler repository;"
- C010, requirement 1, last sentence: "A commit reachable only from `design/ambyte-language` does not satisfy requirement 1 unless the owner rules otherwise."
- C010, "Not ruled, or for the owner", item 1: "1. **The design-branch pin exception.** By default, requirement 1 holds: the compiler commit that Echo pins must be reachable from the compiler's `main`. Whether a pin reachable only from `design/ambyte-language` is acceptable is the owner's decision. The question is: > May Echo's required check "Edict provider host contract" pin a compiler commit that is reachable only from `design/ambyte-language`, before that branch merges into the compiler's `main`? If the answer is yes, Echo's replacement could merge once the emission reaches the design branch. The cost is that a rewrite of that unprotected branch, while it does not change the pinned commit, could later make the commit unfetchable, and Echo's required check would then fail until the pin moved. The current state of the question is recorded on flyingrobots/echo#1076."
- C010, test replacement rule 4: "4. **Refuse the old package structurally.** The ten-field package, under its own correct pin, must be refused as `InvalidStructure`, not as `PackageIdentityMismatch`."
- C012, opening paragraph: "How C008 applies to graph-read configurations of the kind is not decided here: flyingrobots/echo#1097 reserves any change to C008's rule for the owner, and rule 2 applies C008 as ruled until the owner decides."
- C012, rule 2: "2. **Intents required to carry the field** are the intents C008 requires it in: every intent the lowerer lowers to `compiler-produced-bounded-read/v1`. Under C008 as ruled, that includes an intent whose configuration declares `graphReads`. D8 places such an intent outside the domain, and the calculation sees only the intent, not the configuration. So the classifier succeeds on a graph-read configuration and reports that it declares graph reads. Target IR emission then refuses the intent with `InvalidBound`, before running the calculation, and the build produces no artifact. This applies C008 as ruled. It does not settle the graph-read question, which belongs to the owner."
- C012, rule 4 heading: "4. **Intents required to carry it, other than those of rule 2's graph-read case.**"
- C012, rule 6: "6. **Late adoption of N2.** `E` is the merge commit of the compiler's emission. C010 requires `AMBLICIT_REVISION` and the fixture manifest to name `E` (requirement 1), the public witness to be built with `E` (step 2), the fixture to be regenerated with `E` (requirement 5) and Echo's schema text to come from the pack regenerated at `E` (requirement 8). If `E` merges with rule 2's graph-read behaviour and the owner later exempts graph-read configurations, `E` still refuses them. Pinning a later compiler revision instead would break those four requirements. This ruling authorizes no replacement pin; reconciling C010 with such an adoption is reserved for the owner. **Recommendation, not a requirement:** the compiler's emission should not merge before the owner decides. C010 permits that merge once the compiler's output contract and applicable checks pass, and making the owner's decision a precondition would amend C010."
- C012, Table 56b, graph row: "| The same with the key `graphReads` | The bounded read with graph reads; emission refuses with `InvalidBound` (rule 2) | The bounded read (`:233`); the declaration is validated |"
- C012, paragraph under Table 56b: "That does not hold for every refusal: under C008 as ruled, emission refuses a graph-read build that Echo's lowerer accepts today (rule 2)."
- C012, compiler behaviour, graph-read bullet: "- A bounded-read configuration that declares `graphReads` fails with `InvalidBound` and no artifact, as rule 2 states for C008 as ruled."
- C012, paragraph on the existing gates: "The existing graph-read publication check and its predecessor control stay in force. The predecessor control requires the repair that C010 requirement 3 already demands. That check builds its graph-read programs with the pinned compiler and requires them to be accepted before it reaches the predecessor control, so with a compiler that follows rule 2 it fails at those builds whether or not the control is repaired: C010 step 2 cannot pass, and Echo's replacement stays blocked, until the owner decides the graph-read question."
- C012, "For the owner": "**For the owner.** The owner has two decisions; the proposal is recorded on flyingrobots/echo#1097. 1. **How C008 applies to graph-read configurations of the kind.** Exempting them from both bound fields would also need amendments to: - C006's decoder rule that no decoder keeps both layouts; - C008's target IR field rule, its package field and the schema's read arm, its decoding at installation, and its verification and installation refusals of an absent field; - rule 5 of this ruling, as to which checks remain; - Echo's standalone decoder envelope. Installation would still refuse graph-read packages (C006 installation rule 4). Until the owner decides, a compiler that follows rule 2 builds no graph-read package of the kind. That stops the fresh builds the graph-read publication check requires (C010). This ruling makes no statement about C011's graph-read meter witness. 2. **Late adoption.** If the owner decides after `E` merges, C010's pins on `E` must be reconciled (rule 6). So must any amendment of C010 that would make the owner's decision a precondition of the emission's merge."
- C012, last paragraph: "Under C008 as ruled, a bounded-read program outside D1 to D8 cannot be lowered once the field is required. That follows from C008, not from this ruling."
- C008 record, U1: "Installation compares the complete tagged value of the embedded `semanticBound` and the top-level `semantic_bound` with its own result."
- C008 record, U3: "- **U3:** the value `{tariff, units: u64}` carried as `semanticBound` in the target IR intent and `semantic_bound` at the top of the package, replacing `U_reference` and the fixture."
- C010 record, F2: "By default the compiler commit `E` that Echo pins is reachable from the compiler's `main`;"
- C010 record, F5: "the ten-field package is refused structurally under its own pin."
- C010 record, not ruled: "- the design-branch pin exception;"
- C008, "Installation is a boundary check" paragraph: "Installation must therefore compare both fields with its own result, so that the package fails before the installation is usable."
- C012 record, introduction: "It is a clarification of C008 and changes no adopted decision or earlier ruling; its graph-read case depends on the owner."
- C006, installation rule 4: "4. **Node-atom reads only.** A configuration with `graphReads` (`edict_read/decode.rs:200-206`) must be refused at installation as `UnsupportedProgram`, because the v0 subset has no traversal. The standalone evaluator (R6) keeps accepting it."
- C008 record, U1, first sentence: "- **U1:** the compiler computes `U`; the lowerer, the verifier and installation recompute it."
- C010 record, F2 (whole bullet): "- **F2:** no `main` pins a commit that has not merged. By default the compiler commit `E` that Echo pins is reachable from the compiler's `main`; the compiler adopts Echo's package from Echo's merge commit, with provenance."
- C010 record, F5 (whole bullet): "- **F5:** the fixture-dependent tests are found mechanically and re-derived at the merged commit; every hard-coded field-count encoding is updated; every assertion is kept; the ten-field package is refused structurally under its own pin."
- C006, "The bound U replaces this layout" (whole paragraph): "**The bound `U` replaces this layout.** flyingrobots/echo#1051 and flyingrobots/echo#1052 add a compiler bound to the package as a new top-level field of this map; ruling C008 names it `semantic_bound` and fixes its encoding, which makes Table 29 eleven fields. Under the version policy that change replaces the ten-field layout. From then on the decoder must refuse a package without the field, and the retained fixture, the standalone decoder and the vectors below are regenerated in the same change. No decoder keeps both layouts."
- C008, "In the target IR" (whole paragraph): "**In the target IR.** The target IR intent map must gain the key `semanticBound`. Echo's published schema (`schema.echo-provider-artifacts.cddl:1141-1148`) must gain `? semanticBound: semantic-bound` in `target-ir-intent-common`, in its one current version. Echo publishes that schema, but its text is generated from the compiler's ABI fragment (compiler `docs/abi/edict-target-ir.cddl`) and reaches Echo through a generated contract pack (Echo `crates/echo-wesley-gen/assets/v1/edict-provider/contracts/v1/edict-provider-contracts.cddl:1-3`), so the source change originates in the compiler. The lowerer must require the key in an intent it lowers to `compiler-produced-bounded-read/v1` and refuse it in every other intent. That includes the other kinds under `echo.dpo@1` and every intent under `echo.dpo@2`, the two target profiles the lowerer accepts (lowerer `lib.rs:358-375`). The compiler's canonical encoder sorts map keys by their encoded bytes (compiler `canonical.rs:122`; the map encoder at `:1862-1881` sorts at `:1877`). For the retained program the key and value are these 49 bytes:"
- C008, Table 56 caption: "_Table 56. One isolated mutation per row. A component checks in this order: structure of the fields, then tariff support (the embedded field, then the top-level field), then the computation, then the comparisons (embedded, then top-level). The comparison of the two fields with each other follows from comparing each with the result, so it is not a separate check. With one supported tariff, two fields with equal `units` and different `tariff` texts fail at tariff support. The complete-value comparison still catches that case if a second tariff is ever supported._"
- C012, rule 4 (whole rule): "4. **Intents required to carry it, other than those of rule 2's graph-read case.** The compiler must compute `U`. When the calculation refuses, it must refuse lowering with `InvalidBound` and produce no artifact. It never omits the field and never emits zero units."
- C012, Table 56b caption: "_Table 56b. The compiler's classification and Echo's lowerer's routing. Both decoders refuse duplicate map keys, so a duplicated key reaches neither._"
- C008, Table 56, lowering malformed row: "| Lowering| `semanticBound` malformed (key set, types, empty `tariff`)| `InvalidSemanticArtifact`| `echo.provider.semantic-bound-malformed`| `semanticBound`|"
- Design entrance, C012 line: "Compiler knowledge of the bounded-read kind: ruled 2026-11-30 (C012), a clarification of C008 that changes none of its rules; its graph-read case depends on the owner."
- C008, Table 56 row: "| Lowering | `tariff` not supported | `UnsupportedSemantics` | `echo.provider.unsupported-tariff` | `semanticBound` |"
- C008, Table 56 row: "| Lowering | Computation fails: overflow; missing price; unsupported construct | `UnsupportedSemantics` | `echo.provider.semantic-bound-overflow`, `…-missing-price`, `…-unsupported-construct` | `semanticBound` |"
- C008, Table 56 row: "| Lowering | Complete value differs from the lowerer's result (`units`, or `tariff` text) | `InvalidSemanticArtifact` | `echo.provider.semantic-bound-mismatch` | `semanticBound` |"
- C008, Table 56 row: "| Verification | Either field names an unsupported tariff | `UnsupportedSemantics` | `echo.provider.unsupported-tariff` | The field's name |"
- C008, Table 56 row: "| Verification | Computation fails, each of the three subreasons | `UnsupportedSemantics` | As at lowering | `program` |"
- C008, Table 56 row: "| Verification | Embedded value differs from the verifier's result | `InvalidSemanticArtifact` | `echo.provider.semantic-bound-mismatch-embedded` | `semanticBound` |"
- C008, Table 56 row: "| Verification | Top-level value differs from the verifier's result | `InvalidSemanticArtifact` | `echo.provider.semantic-bound-mismatch-package` | `semantic_bound` |"
- C008, Table 56 row: "| Installation | Either field names an unsupported tariff | `ArtifactInvalid` | `UnsupportedTariff { field }` | `Embedded` or `Package` |"
- C008, Table 56 row: "| Installation | Computation fails | `ArtifactInvalid` | `SemanticBoundUnavailable { Overflow \ | MissingPrice \ | UnsupportedConstruct }` | The subreason |"
- C008, Table 56 row: "| Installation | Embedded value differs from Echo's result | `ArtifactInvalid` | `SemanticBoundMismatch { field: Embedded }` | `Embedded` |"
- C008, Table 56 row: "| Installation | Top-level value differs from Echo's result | `ArtifactInvalid` | `SemanticBoundMismatch { field: Package }` | `Package` |"
- C008, "Package size": "**Package size.** The size of the replacement package is not derived here. The package will gain the 50-byte top-level entry, and its embedded target IR the 49-byte entry. That second change also alters the `program` byte string's length prefix, the target IR identity in `semantic_closure`, and every regenerated artifact that binds it. The size follows from the regenerated bytes."
- C010, test-replacement rule 2, first sentence: "2. **Update every hard-coded encoding.** Every length, digest and byte offset tied to the ten-field bytes must be recomputed."
- C012 record, K2: "- **K2:** the intents required to carry the field are those C008 requires it in. Under C008 as ruled, that includes graph-read configurations: the classifier succeeds on them and reports the graph declaration, and target IR emission refuses them with `InvalidBound` before running the calculation."
- C012 record, K6: "- **K6:** late adoption. C010 pins, regenerates and witnesses with the emission commit `E`; reconciling that with a later exemption of graph-read configurations is reserved for the owner, and no replacement pin is authorized. It is recommended, not required, that the emission not merge before the owner decides."
- C012 record, K7: "- **K7:** what the compiler's tests and Echo's replacement must show is stated as behaviour, not as a plan: field presence and absence alongside acceptance, the negative lowering cases, and refusals asserted by diagnostic and by the absence of output. The existing graph-read publication check and its predecessor control stay in force; the control needs the repair that C010 requirement 3 already demands. That check requires its graph-read builds, made with the pinned compiler, to be accepted before it reaches the control, so with a compiler that follows rule 2 it fails at those builds whether or not the control is repaired: C010 step 2 cannot pass until the owner decides the graph-read question."
- C012 record, owner sentence: "For the owner, on the proposal recorded on flyingrobots/echo#1097: how C008 applies to graph-read configurations of the kind, with the amendments to C006, C008, this ruling's rule 5 and Echo's standalone decoder that an exemption would need; and the reconciliation of C010 that K6 reserves."

## Bound U clarifications

The subsection [Clarifications of C008 on the read type, the failure list and agreement](one-admission-path.md#clarifications-of-c008-on-the-read-type-the-failure-list-and-agreement-ruling-c013) of the design is ruling C013 of 2026-11-30, for flyingrobots/echo#1100 and flyingrobots/amblicit#394. Claude made it under the owner's delegation, after three rounds of independent counsel (codex), the first blind. The owner may overrule it. It clarifies C008 and changes no adopted decision or earlier ruling.

- **V1:** the bound calculation does not validate the `obstructionFailures` list; arms must be coordinate-only; list validation belongs to the decoding validators; the compiler drops its list check.
- **V2:** a bound is carried only for an unqualified name defined once, or a qualified name external to the consuming Core, whose record is exactly `{ kind: "Bytes", max }`, within D3's range as the decoding consumers enforce it. Every other type text is refused as `UnsupportedConstruct`. In v0 this excludes inline structural read types and an explicit minimum.
- **V3:** implementations agree on the tagged success, `UnsupportedTariff`, or the subreason. C008 fixes tariff before domain, domain before arithmetic, and the summation order, but no order among D1 to D8.

Not decided, for the owner: the serialized identity and precedence of a Core type across the two projects for the disputed spellings.

## Coverage of atom dependencies

The section [Coverage of a bounded read's atom dependencies](one-admission-path.md#coverage-of-a-bounded-reads-atom-dependencies-ruling-c014) of the design is ruling C014 of 2026-11-30, for flyingrobots/echo#1102. Claude made it under the owner's delegation of 2026-11-30, which covers this decision including K6, after independent counsel (codex) reviewed it in three rounds, the first blind; counsel approved K1, K2, K4 and K5, and its round-3 findings on K3 and K6 are applied as counsel directed. The owner may overrule it. It amends rulings C006 and C007 where marked; it changes no adopted decision O1 to O14 and no ruling the owner made. Neither Echo nor the oracle may claim conformance to K1 until the specification replaces P7 with the relation of K1. Where the ruling says a candidate commits, it means: in a completed Tick whose unit passes K3 steps 5 and 6 and whose outcomes are published under K3 step 7, an otherwise eligible candidate commits; each refusal and abort is stated with the step that produces it.

- **K1:** A dependency $\mathsf{atom}(w, n, t)$ or $\mathsf{atom\_absent}(w, n, t)$ is covered exactly when the pair $(w, n)$, warp and node together, is a member of the candidate's atom-read declarations; slot keys, the root key included, cover only slots. This rule does not waive coverage, and it does not close the key-adapter work of O12.
- **K2:** For this kind, the atom-read declarations are the `read_aperture` that admission accepted; no new field carries the declaration. This amends C006's statement that the aperture is not the coverage check.
- **K3:** The decision tree restates C004, C006, C007, C009, O10 and SPEC Table 8, with two changes made by this ruling: the atom part of coverage (K1) and selection without reservation (K6). It applies to a candidate that admission accepted; it distinguishes a candidate-local void, a tick-level interruption that voids the unit, a tick-level invariant failure that aborts it, and a candidate's violation under O10; at per-candidate settlement it carries `RefusedStale` and `Void` forward unchanged, ends `ReadOutsideAperture` on its own branch, gives a complete failed observation `Failed` with its coverage evidence, and applies coverage, D8, capacity and the commit only to a complete successful observation; and publication follows C004 for the host's mode and overrides every provisional disposition. It makes no claim that, for a bounded read, the stale check precedes contention or capacity.
- **K4:** For atom dependencies of the typed-atom profile, SPEC rule P7 keeps `Failed` as the primary disposition, requires the uncovered atom dependencies to be recorded beside it, and requires them retained when a peer's violation leaves the candidate `Aborted`. This corrects C007's two statements that the specification asks for no coverage of a failed observation. This ruling does not decide which record carries the evidence; if carrying it changes an existing encoding, that change is subject to C010.
- **K5:** This restates C003 and O11. Whether a Tick with several committed candidates is a commit without effects depends on every committed proposal in it.
- **K6:** A bounded read's atom-read declarations are checked by coverage only; they are not keys that D3 reserves, and a bounded read holds no D3 reservation. Decided under the owner's delegation of 2026-11-30; before that delegation, K6 was reserved for the owner. This amends C007's precedence paragraph, its mixed-kinds paragraph and its `ReadOutsideAperture` entry; those are rulings Claude made under delegation. O3 still governs actual D3 keys.

Not ruled: the arbitration between writers of different kinds in one unit (C007, owner item 6); the record that holds coverage evidence for `Failed` and `Aborted` candidates; the replacement of P7, which belongs to the specification.

**The earlier text of each amended passage**, as it stood at Echo `66307c28`. The marked lines of the design are counted by this command, run from the repository root:

```sh
grep -c "Amended on 2026-11-30 by ruling C014" docs/architecture/one-admission-path.md
```

When this entry was written, it printed 6.

- C006, "Invocation addressing, authority and receipt scope", aperture paragraph: "The aperture is access authority. It is neither the coverage check (actual accesses within declared keys, B6) nor the scheduling keys of O12. Typed keys added at G4 do not replace this field or its authorization."
- C007, "Precedence", the `BoundedRead` paragraph, D3 clause: "key deferral (D3, before evaluation);"
- C007, "Precedence", the `BoundedRead` paragraph, coverage clause: "a read or write outside its keys;"
- C007, "Precedence", mixed kinds, last sentence: "This section does not settle how D3 key reservations of `BoundedRead` or `EffectProgram` candidates interact with the actual-footprint conflict check of `FixedOperation` candidates in the same batch, because `FixedOperation` candidates declare no keys."
- C007, `ReadOutsideAperture`, stage sentence: "Stage: evaluation, after selection, so the candidate holds its D3 keys for the rest of the tick."
- C007, "Coverage on failed observations", opening, last sentence: "This is a host validation Echo adds; the specification does not require it for a failed observation, and does not forbid it."
- C007, "Coverage on failed observations", "Primary disposition", last two sentences: "The oracle's short-circuit is consistent with that precedence; it performs no coverage check on a failed observation because the specification asks for none. It does not contradict O2, which binds Echo's host."

## Non-commit record

The section [The non-commit record](one-admission-path.md#the-non-commit-record-ruling-c016) of the design is ruling C016 of 2026-11-30, for flyingrobots/echo#1065. Claude made it under the owner's delegation of 2026-11-30, after independent counsel (codex) reviewed it in three rounds, the first blind. Round 2 approved N3, N5, N7, N8 and N9 and recommended N6-b. Round 3 withheld approval of N1, N2, N4 and N10, each for a requirement marked MUST, and said they returned to the owner under the final-round rule. The decider ruled them instead, under the owner's delegation for this goal: none of the MUSTs disputes a direction, and each is adopted as a binding part of the ruling. The owner may overrule any decision. It narrows C003's I2, I5 and I6, conforms C004's S4 sentence, and amends C007's admission-record identity sentence (a ruling made under delegation); it changes no adopted decision O1 to O14 and no ruling the owner made. The packets and counsel's responses are archived with the council bundle; their SHA-256 digests are in the design's Table 64. **Owner confirmation, 2026-11-30.** The owner confirmed N1, N2, N4 and N10 as specified, with their binding requirements intact, and stopped the full-document review loop. The trust boundary, in the owner's words: recovery re-derives the specified deterministic results and validates bindings and consistency, while certain historical scheduler and host facts remain trusted WAL attestations; those attestations are not independent proof of every historical scheduling decision. Counsel's findings and the dispositions of the pull request's reviews are kept. Every requirement of C016 is **adopted**; none is **demonstrated** yet. **flyingrobots/echo#1205:** the broader fixed-only target (no empty commit for a fixed-only unit with no committed candidate) is approved by the owner and not yet implemented; it follows W9 as a separate task reusing #1065's attempt record, and N6-b stays the explicit interim scope. A successful candidate with zero effects still commits and advances the parent; commit status is never decided from an empty patch.

- **N1:** a no-commit unit is one `SchedulerTick` transaction with one `ActionAttemptRecorded` frame holding the complete ordered member list, an attempt sequence held by the host outside rolled-back state, the pass global tick, and the parent the frontier resolver gives at the record's position, genesis included. Recovery checks sequence and pass-tick order, and reconciliation compares them.
- **N2:** `EOACT004` replaces `EOACT003` in place, with twelve arms, ten terminal and two pending, read by separate terminal and evidence readers; one fixed result has one legal encoding; infrastructure interruptions such as `HostAllocationFailed` have no terminal arm, and the two log-attested host faults, `AdapterExceededBound` and `BasisMismatch` after admission, are the named exceptions, taken on reopen as fixed inputs to the unit's re-derivation. Its byte grammar is closed in the design (Tables 65 to 67), except the open items it names. Tag 10 is defined here and activated by flyingrobots/echo#1073.
- **N3:** pending abort evidence is in the abort record, atomic with the violators' arms, and is never read as a current result; a peer's host refusal and a stale refusal stay terminal through the abort.
- **N4:** recovery re-derives two categories: the evaluated language-class results and their observations (tags 4, 6, 7, 128 and sub-tag 2 of 129), and the conditions of a tag 10 refusal that the design's Table 71 re-evaluates; everything else is attested by the log, with its grammar, its bindings and the unit's internal consistency validated, and replay never overrides it. Recovery does not recompute the admitted partition: a writer that omits an admitted member is not detected, and the omitted submission stays pending and is evaluated later, so an outcome is delayed, never falsified. Activation custody replaces the correlation and inbox checks; `AdapterExceededBound` carries durable breach evidence; pending tickets are anchored to their issuing admission context.
- **N5:** C010 governs only the cross-repository `semantic_bound` transition; flyingrobots/echo#1054 and #1053 precede #1065, then #1087.
- **N6-b:** I2, I5 and I6 apply to units that contain a bounded read; the fixed-only ordinary refusal path keeps its empty commit; O10 aborts the whole unit. Removing the fixed-only empty commit is the owner's separate decision.
- **N7, N8, N9:** operational refusal reasons 1 to 6; the aperture digest; #1087's O10 witnesses.
- **N10:** a bounded read's application basis is the authored application-basis selection of the tariff decision, checked at admission by the shared check of [N10 rule 4](one-admission-path.md#n10-a-bounded-reads-application-basis), in five steps: decode, installed-input type validation, basis selection, the comparison with the invocation's claimed application basis, then the input predicate; recovery re-evaluates its pure steps to validate a tag 10 refusal, requires every reconstructable check that precedes the recorded one in the writer's order to pass, and attests the steps that depend on host state; its identity is the 32 bytes of the selected field as the invocation carries it, and a malformed selection is an admission refusal, an unequal selection the application-basis refusal `BasisMismatch` (kept apart from the exact causal-basis check), an interruption a void attempt; the provisional whole-input hash is replaced.

_The owner's ruling of 2026-12-23 supersedes the parts of N1 on “the pass global tick” and its order: see [the entry](#owner-ruling-of-2026-12-23-scheduler-rounds-c004-and-c016). Not implemented._

**The earlier text of each amended passage**, as it stood on `main` at `ff869244`. The marked lines of the design are counted by this command, run from the repository root:

```sh
grep -c "Amended on 2026-11-30 by ruling C016" docs/architecture/one-admission-path.md
```

When this entry was written, it printed 5.

- C003 I2: "an Action batch Tick with no committed candidate is not a commit: the parent and frontier are unchanged. Echo today commits an all-refused Tick; that diverges from the specification's L4."
- C003 I5: "a terminal result (host refusal or language failure) in a Tick that is not a commit is recorded with the parent and frontier unchanged, attributable to the attempt that decided it, and never reconsidered; its encoding is left to the implementing task and G7."
- C003 I6: "the rule applies to every Action batch Tick on a head, fixed operations included, because one batch can mix kinds."
- C003, "Mixed kinds on one head": "The no-commit rule therefore applies to every Action batch Tick on the head, whatever kinds it holds: an Action batch Tick in which no candidate of any kind commits does not advance the parent or the frontier position (I6). `FixedOperation` outcomes, validity under O4 and terminal conflict under C002 are unchanged; only whether a fixed Tick with no committed candidate advances the head changes."
- C003, "Witnesses", criterion 3: "The same as 2 with a `FixedOperation` candidate: parent and frontier unchanged, the fixed result terminal (a host refusal or a tagged language-class result, per C007), and an exact-basis intent naming that parent then eligible. The existing witness of fixed terminal footprint conflict is kept separately."
- C007, "Publishing an admission refusal", item 2: "For `MalformedInvocation` no invocation identity exists, so the record carries the digest of the raw envelope bytes in its place."
- C004, "Not ruled here", S4: "S4 relies on ruling C003 (flyingrobots/echo#1041): a Tick in which no candidate commits does not advance the parent or the frontier position. Recording a terminal result without a commit is implemented by flyingrobots/echo#1065."

## Bounded reads outside the domain

The subsection [Bounded reads outside the domain](one-admission-path.md#bounded-reads-outside-the-domain-ruling-c015) of the design is ruling C015 of 2026-11-30, for flyingrobots/echo#1106. Claude made it under the owner's delegation of 2026-11-30, after independent counsel (codex) over two rounds, the first blind: round 2 approved the merge order and withheld the carriage rule on three wording items, which the ruling applies. The owner may overrule it. It amends C006, C008, C010 and C012, and restates two sentences of A1 without changing the owner's decision on graph reads.

- **P1:** a bounded-read package carries the bound exactly when its program is valid and inside C008's domain (D1, D2, D3's type shape with C013 V2, D4 to D8); a graph-read package is outside it by D8.
- **P2:** D3's range `1 ≤ M ≤ 67,108,864` is a validity condition, not membership; C008's D3 sentence stands. For a valid program without `graphReads` that reaches the domain step, membership is the domain check's result alone; a graph-read program is outside by D8 and takes the compiler's step 1 and A1's path. What the compiler and the four Echo consumers do with an out-of-range program, and its place in the order, is C015 rule 4 and Table 56e.
- **P3:** the compiler follows C015 rule 3 and rule 4's compiler steps (Table 56e's compiler column); only a program inside the domain reaches the calculation, and an unsupported tariff cannot arise at emission.
- **P4:** the order of every bound-related check, its exceptions (including the validity check of a fieldless graph read) and every outcome are C015 rule 4 and Table 56e; this record does not restate them.
- **P5:** installation installs only with a verified `U` and refuses every package without a bound, leaving no installed operation or admission evidence; admission reads only the installed `U`; recovery compares the retained bound; no boundless package of this kind gains commit authority.
- **P6, P7:** outside installation, a program outside the domain behaves as before; that is not Ambyte conformance, which a surface claiming it owes in outcome, dependency and charge. For a configuration without `graphReads` that reaches the domain step, the standalone check uses the shared domain predicate, without pricing, before evaluation; a graph-read configuration takes A1's path (rule 4 step 2) and never reaches that predicate.
- **P9, P10:** `E` is the merge commit, on `design/ambyte-language`, of flyingrobots/amblicit#401, which carries the domain-sensitive emission and the new contract pack `typed-failures-bound-v1` (`typed-failures-v1` plus the `semanticBound` arm; CDDL `3eec1bff…`, manifest `f81f529c…` at `27ffd99f`) and restores `effect-cost-catalog-v1` to its pack and manifest bytes at compiler `aa8c7cbf` (CDDL SHA-256 `ca33e999…53b8`, the bytes Echo's pull request #1029 pins); `66f28b74…` (`a21de8c2`, pinned only by the superseded Echo commit `d8ab48c2`), `d04403e7…` (`75f78f51`) and `d7745547…` (the #398 candidate `5066f21e`) are historical provenance. flyingrobots/echo#1052 adopts that pack alone; the `/v3`-only catalog root (flyingrobots/amblicit#374, formerly #399) and flyingrobots/echo#1029 land later, after #1052, conditional on a stage-two pack (`catalog-v3-only-v1`) that carries both that root and the `semanticBound` arm. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1): items 2 and 3 of the earlier pack decision (one combined compiler change; `/v3` required with the format change), which the archive below quotes.
- **P11:** the lowerer refuses a supplied `semanticBound` on other kinds under `echo.dpo@1` and on effect intents under `echo.dpo@2`, for requests that reach intent lowering.
- **P12:** each row of Table 56e and each rule states a required outcome at the boundary it names; the tests, fixtures and controls belong to the implementing tasks.

Rejected: a declared exemption in the lowering configuration (a second hand-kept fact that every consumer would still have to check against the program); withdrawing the programs (removes supported behaviour and its tests); widening the domain first (pricing folds, lists and several reads is out of scope and would hold the format change).

### Lines of the owner's amendment pull request (#1103) that this ruling changes: 34

Pull request #1103 has ten commits (`0d9d4558`, `d889a6ca`, `82b7159b`, `dba053e5`, `d6b59e95`, `8e89d893`, `02295019`, `8da6118e`, `972085ed`, `0a12de87`). Of the nonblank lines that `git blame` on `main` attributes to them, compared after normalizing whitespace runs and table-cell padding, this ruling changes 34. Each states only what holds for a configuration that does not declare `graphReads`, the case the delegated decision covers; no statement about a graph-read configuration, package or intent, and no statement of A2, changes. Fourteen further lines of #1103 that mix a graph-read clause with a non-graph one are kept byte-identical, each followed by a C015 note that supersedes only the non-graph part. One table delimiter row differs only in padding and is not a change. The line numbers in the two tables below are those of `main` at `45079607`, the revision the audit was made against; later merges to `main` moved them.

**Changed (34).**

| #   | Document, line on `main` | Class | Text on `main` (opening)                                                                                        | Now                                                                                                                                                                                                | Why                                                                                                                                            |
| --- | ------------------------ | ----- | --------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | design 2326              | N     | - whose embedded configuration does not declare `graphReads`, and that is without `semantic_bound` or has a ma… | removed from the list; the lead-in sentence of "Decoding at installation" is the pointer                                                                                                           | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 2   | design 2327              | N     | - whose embedded configuration does not declare `graphReads`, and whose embedded target IR intent lacks `seman… | as 2326                                                                                                                                                                                            | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 3   | design 2338              | N     | `field` is a closed enum of `Embedded` (the target IR's `semanticBound`) and `Package` (the top-level `semanti… | kept, except "No decoder keeps the ten-field layout …", replaced by the pointer                                                                                                                    | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 4   | design 2353              | N     | - a bounded-read target IR and package whose configuration does not declare `graphReads`, with the field, must… | replaced, with 2354 to 2356, by the pointer in "Owed witness for the schema change"                                                                                                                | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 5   | design 2354              | N     | - the lowerer must refuse such an intent without `semanticBound`;                                               | as 2353                                                                                                                                                                                            | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 6   | design 2355              | N     | - the verifier, the standalone decoder and installation must each refuse such a package that omits either fiel… | as 2353                                                                                                                                                                                            | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 7   | design 2356              | N     | - the published schema, in which both fields are optional, must pass a well-formed package or target IR with e… | replaced by the pointer; its package part is carried by Table 56e's published-schema column, its target IR part by C015 rule 4's paragraph on the `target-ir-artifact` root (restored in round 28) | a statement about the schema, true for every configuration; C015 rule 4 gives the same schema result for graph reads (Table 56e rows 14 to 16) |
| 8   | design 2389              | T (N) | Compile time / The compiler's computation fails                                                                 | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 9   | design 2390              | T (N) | Lowering / Requires the field (a bounded-read intent whose configuration does not declare `graphReads`): `sema… | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 10  | design 2391              | T (N) | Lowering / Requires the field: `semanticBound` present but malformed (key set, types, empty `tariff`)           | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 11  | design 2393              | T (N) | Lowering / Requires the field; well formed: `tariff` not supported                                              | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 12  | design 2394              | T (N) | Lowering / Requires the field; well formed: computation fails (overflow; missing price; unsupported construct)  | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 13  | design 2395              | T (N) | Lowering / Requires the field; well formed: complete value differs from the lowerer's result (`units`, or `tar… | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 14  | design 2396              | T (N) | Verification / Requires the field (configuration without `graphReads`): top-level `semantic_bound` absent       | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 15  | design 2397              | T (N) | Verification / Requires the field: top-level `semantic_bound` present but malformed                             | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 16  | design 2399              | T (N) | Verification / Requires the field: embedded `semanticBound` absent                                              | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 17  | design 2400              | T (N) | Verification / Requires the field: embedded `semanticBound` present but malformed                               | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 18  | design 2402              | T (N) | Verification / Requires the field; well formed: either field names an unsupported tariff                        | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 19  | design 2403              | T (N) | Verification / Requires the field; well formed: computation fails, each of the three subreasons                 | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 20  | design 2404              | T (N) | Verification / Requires the field; well formed: embedded value differs from the verifier's result               | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 21  | design 2405              | T (N) | Verification / Requires the field; well formed: top-level value differs from the verifier's result              | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 22  | design 2406              | T (N) | Installation / Requires the field (configuration without `graphReads`): either field absent or malformed        | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 23  | design 2408              | T (N) | Installation / Requires the field; well formed: either field names an unsupported tariff                        | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 24  | design 2409              | T (N) | Installation / Requires the field; well formed: computation fails                                               | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 25  | design 2410              | T (N) | Installation / Requires the field; well formed: embedded value differs from Echo's result                       | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 26  | design 2411              | T (N) | Installation / Requires the field; well formed: top-level value differs from Echo's result                      | one reference row per stage to Table 56e ("Every bound-field case of a configuration without `graphReads`")                                                                                        | a "Requires the field" or compile-time row: no graph-read configuration requires the field or runs the computation                             |
| 27  | design 2466              | N     | 4. **Intents required to carry it**, all of them from a configuration that does not declare `graphReads` (rule… | C012 rule 4, replaced by the pointer to C015 rule 4 and Table 56e                                                                                                                                  | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 28  | design 2521              | N     | Under C008, a bounded-read program whose configuration does not declare `graphReads` and that lies outside D1 … | A1 paragraph, amended to the domain qualification (listed with its earlier text below)                                                                                                             | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 29  | design 2533              | N     | - A configuration that does **not** declare `graphReads` requires both bound fields, as C008 states.            | A1 first sub-item, amended to "for a program inside the domain"                                                                                                                                    | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 30  | design 2536              | N     | - a package whose configuration does not declare `graphReads` and that lacks its bounds stays refused;          | A1 "stays refused" item, amended to the domain qualification                                                                                                                                       | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 31  | design 2976              | N     | Between steps 1 and 2 the integration is intentionally incomplete. A new compiler with the old provider does n… | C010 interval paragraph, amended: a valid program outside the domain gets no field                                                                                                                 | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 32  | design 3036              | N     | 4. **Refuse the old package structurally.** The ten-field package whose embedded configuration does not declar… | C010 test-replacement rule 4, amended to the retained in-domain fixture (Table 56e row 2)                                                                                                          | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 33  | design 3049              | N     | 3. **The interval is intentionally incomplete.** Between the first and second merges, a new compiler with the … | C010 "Not ruled" item 3, amended to the domain qualification                                                                                                                                       | states only what holds for a configuration that does not declare `graphReads`                                                                  |
| 34  | record 166               | N     | - **F5:** the fixture-dependent tests are found mechanically and re-derived at the merged commit; every hard-c… | F5, amended: the structural refusal applies to the retained in-domain fixture                                                                                                                      | states only what holds for a configuration that does not declare `graphReads`                                                                  |

**Kept byte-identical, each followed by a C015 note (14).**

| #   | Document, line on `main` | Class | Text on `main` (opening)                                                                                         | Now                                                        | Why                                                                            |
| --- | ------------------------ | ----- | ---------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- | ------------------------------------------------------------------------------ |
| 1   | design 1348              | M     | **The bound `U` replaces this layout.** flyingrobots/echo#1051 and flyingrobots/echo#1052 add a compiler bound…  | restored byte-identical; a C015 note follows the paragraph | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 2   | design 2123              | T (M) | \_Table 51. Who computes `U`. "Equal" means the complete tagged value: equal `tariff` text and equal `units`. T… | restored byte-identical; a C015 note follows the caption   | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 3   | design 2125              | M     | **Installation is a boundary check, not another calculator.** Package admission takes independently pinned byt…  | restored byte-identical; a C015 note follows the paragraph | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 4   | design 2313              | M     | **In the package.** A bounded-read package whose embedded configuration does not declare `graphReads` must car…  | restored byte-identical; a C015 note follows the paragraph | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 5   | design 2332              | M     | At installation each of these must be `InvalidStructure`, and the read decoder must report each as its structu…  | restored byte-identical; a C015 note follows the paragraph | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 6   | design 2357              | M     | - intents of other kinds under `echo.dpo@1`, intents under `echo.dpo@2`, and bounded-read intents whose config…  | restored byte-identical; a C015 note follows the item      | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 7   | design 2418              | T (M) | \_Table 56. One isolated mutation per row. A component checks in this order: structure of the fields, then tari… | restored byte-identical; a C015 note follows the caption   | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 8   | design 2464              | M     | 2. **Intents required to carry the field** are the intents C008 requires it in: every intent the lowerer lower…  | restored byte-identical; a C015 note follows the rule      | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 9   | design 2468              | M     | 6. **Late adoption of N2.** The owner decided on 2026-11-30, before the compiler's emission merged, so no late…  | restored byte-identical; a C015 note follows the rule      | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 10  | design 2486              | T (M) | \_Table 56b. The compiler's classification and Echo's lowerer's routing. Both decoders refuse duplicate map key… | restored byte-identical; a C015 note follows the caption   | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 11  | design 2569              | T (G) | \_Table 56c. Each component's treatment of the bound fields, by configuration. Producers have an encoder's obli… | restored byte-identical; a C015 note follows the caption   | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 12  | record 135               | M     | - **U1:** for a package whose configuration does not declare `graphReads`, the compiler computes `U`, the lowe…  | restored byte-identical; a C015 note follows the entry     | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 13  | record 192               | M     | - **K2:** the intents required to carry the field are those C008 requires it in, which by the owner's amendmen…  | restored byte-identical; a C015 note follows the entry     | graph-read clause unchanged; only its non-graph part is superseded by the note |
| 14  | record 197               | M     | - **K7:** what the compiler's tests and Echo's replacement must show is stated as behaviour, not as a plan: fi…  | restored byte-identical; a C015 note follows the entry     | graph-read clause unchanged; only its non-graph part is superseded by the note |

The design's "In the target IR" line and the record's U3 were already kept verbatim with a following note.

**Earlier text of the passages C015 amends.** Each is quoted verbatim from `main` at `66307c28` (`git show 66307c28:docs/architecture/one-admission-path.md`), with its line there.

- C006, "The bound `U` replaces this layout", line 1342:

    > **The bound `U` replaces this layout.** flyingrobots/echo#1051 and flyingrobots/echo#1052 add a compiler bound to the package as a new top-level field of this map, for a package whose embedded configuration does not declare `graphReads`; [ruling C008](one-admission-path.md#the-bound-u-computation-and-carriage) names it `semantic_bound` and fixes its encoding, which makes Table 29 eleven fields for such a package. Under the [version policy](one-admission-path.md#how-this-design-reads-under-echos-version-policy) that change replaces the ten-field layout for such a package. From then on the decoder must refuse a package without the field whose embedded configuration does not declare `graphReads`, and the retained fixture, the standalone decoder and the vectors below are regenerated in the same change. No decoder keeps both layouts for such a package. A package whose embedded configuration declares `graphReads` carries no bound field and keeps the ten-field layout: that is its one current layout, chosen by its configuration, and never a fallback for a package without `graphReads`. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C008, Table 51, lowerer row, line 2110:

    > | Lowerer | The target IR and Core artifacts of the lowering request | Must recompute, and refuse unless the target IR's complete tagged value equals its result; writes `semantic_bound` into the package |

- C008, Table 51, verifier row, line 2111:

    > | Verifier | The package alone: the target IR embedded in `program` (verifier `bounded_read.rs:287-304` already reads it) | Must recompute, and refuse unless both the embedded `semanticBound` and the top-level `semantic_bound` equal its result |

- C008, Table 51, installation row, line 2112:

    > | Echo, at installation | The pinned package bytes | Must recompute, and refuse unless both fields equal its result; records `U` in the installed operation. Admission reads the recorded `U` |

- C008, Table 51 caption, line 2115:

    > _Table 51. Who computes `U`. "Equal" means the complete tagged value: equal `tariff` text and equal `units`. These obligations apply to a package whose embedded configuration does not declare `graphReads`; a graph-read package carries no bound and no party computes one for it. Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier caption._

- C008, "Installation is a boundary check", line 2117:

    > **Installation is a boundary check, not another calculator.** Package admission takes independently pinned bytes and policy and decodes them. It neither requires nor receives a provider verification report (`admit_operation_package`, `echo_operation.rs:2907-2935`). A package that bypassed the verifier, with a correct top-level `semantic_bound` and a wrong embedded `semanticBound`, would otherwise carry a false compiler claim into the installation. For a package whose embedded configuration does not declare `graphReads`, installation must therefore compare both fields with its own result, so that the package fails before the installation is usable; a graph-read package carries neither field and nothing is compared. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C008, D1, line 2129:

    > - **D1. Exact intent fields.** The intent has exactly `basis`, `steps`, `result`, `requirements`, `executionOrder`, `inputConstraints`, `operationProfile`, `coreEvaluationBudget` and, under this contract, `semanticBound`. There are no `pureBindings` and no `externalActionRequests`. These are the oracle's eight fields plus the bound (oracle `package/translate.rs:39-48`, `:147`).

- C008, "How the calculation reads D1", line 2140:

    > **How the calculation reads D1 and reports a failure.** This paragraph restates what this section already requires; it adds no rule. The calculation recomputes, so it works on an intent with or without a carried `semanticBound` and never reads one: the compiler computes before it writes the field (Table 51), and a missing or malformed field is refused at the structure stage, before the computation (Table 56), by the components that decode the package and the intent, which also compare the carried value with the result (Table 51). Implementations agree on the result class (the same tagged value, `UnsupportedTariff`, or the same subreason `Overflow`, `MissingPrice` or `UnsupportedConstruct`), and not on which of D1 to D8 is named when several fail: this section fixes tariff rejection before the domain, the whole domain before arithmetic, and the read, comparison, guard order of summation, but no order among the domain conditions D1 to D8, and every refusal it defines carries the subreason, never the condition (Table 56, and the closed `reason` enum of `SemanticBoundUnavailable` under "Decoding at installation").

- C008, "In the target IR", line 2298:

    > **In the target IR.** The target IR intent map must gain the key `semanticBound`. Echo's published schema (`schema.echo-provider-artifacts.cddl:1141-1148`) must gain `? semanticBound: semantic-bound` in `target-ir-intent-common`, in its one current version. Echo publishes that schema, but its text is generated from the compiler's ABI fragment (compiler `docs/abi/edict-target-ir.cddl`) and reaches Echo through a generated contract pack (Echo `crates/echo-wesley-gen/assets/v1/edict-provider/contracts/v1/edict-provider-contracts.cddl:1-3`), so the source change originates in the compiler. The lowerer must require the key in an intent it lowers to `compiler-produced-bounded-read/v1` from a configuration that does not declare `graphReads`, and refuse it in every other intent. That includes an intent of the kind whose configuration declares `graphReads`, the other kinds under `echo.dpo@1` and every intent under `echo.dpo@2`, the two target profiles the lowerer accepts (lowerer `lib.rs:358-375`). _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._ The compiler's canonical encoder sorts map keys by their encoded bytes (compiler `canonical.rs:122`; the map encoder at `:1862-1881` sorts at `:1877`). For the retained program the key and value are these 49 bytes:

- C008, "In the package", line 2305:

    > **In the package.** A bounded-read package whose embedded configuration does not declare `graphReads` must carry the top-level key `semantic_bound`, as C006 anticipated; Table 29 then has eleven fields. A package whose embedded configuration declares `graphReads` carries no `semantic_bound` and keeps ten fields. The read arm of the published schema (`schema.echo-provider-artifacts.cddl:1463-1474`) must gain `? "semantic_bound": semantic-bound`: the configuration that decides whether the field is required travels inside the `program` bytes, which that arm does not decode, so the verifier, the standalone decoder and installation enforce the dependency. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._ In the length-first key order `semantic_bound` sorts after `budget_ceiling` (same length, `b` < `s`) and before `semantic_closure`. For a package whose embedded configuration does not declare `graphReads`, the map header becomes `ab` (eleven pairs); a graph-read package keeps ten pairs and the header `aa`. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._ The entry is these 50 bytes:

- C008, "Decoding at installation", first case, line 2318:

    > - whose embedded configuration does not declare `graphReads`, and that is without `semantic_bound` or has a malformed one: a missing, extra or mistyped key, an empty `tariff`, or `units` not major type 0;

- C008, "Decoding at installation", second case, line 2319:

    > - whose embedded configuration does not declare `graphReads`, and whose embedded target IR intent lacks `semanticBound` or has a malformed one;

- C008, refusals at installation, the error-kind locators and "No decoder keeps the ten-field layout", line 2324:

    > At installation each of these must be `InvalidStructure`, and the read decoder must report each as its structural error, `EvaluationError::InvalidArtifact`. The public standalone evaluator `edict_read::evaluate` returns that error wrapped as `ReadError::Evaluation` (`crates/warp-core/src/edict_read.rs:129-131`, `:161-165`, `:173`), and the effect-frame read wraps it again as `EffectFrameError::BoundedRead` (`crates/warp-core/src/edict_effects/frame.rs:36`, `:83-91`). These checks are required, not merged: at Echo `de5c1e80` the decoder checks the same ten envelope keys whatever the configuration and checks no bound field (`crates/warp-core/src/edict_read/decode.rs:62-69`, `:254-269`). Merged source fixes only the error type (`crates/warp-core/src/edict_pure.rs:83-91`) and installation's mapping of it to `InvalidStructure` (`crates/warp-core/src/echo_operation/bounded_read.rs:326-339`). _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._ The order of the checks and the remaining refusals are in Table 56. `EchoOperationArtifactErrorKindV1` (`echo_operation.rs:2454`, field-less today) must gain three typed variants:

- C008, owed witness for the schema change, first item, line 2345:

    > - a bounded-read target IR and package whose configuration does not declare `graphReads`, with the field, must be accepted;

- C008, Table 56 caption, line 2410:

    > _Table 56. One isolated mutation per row. A component checks in this order: structure of the fields, then tariff support (the embedded field, then the top-level field), then the computation, then the comparisons (embedded, then top-level). The comparison of the two fields with each other follows from comparing each with the result, so it is not a separate check. With one supported tariff, two fields with equal `units` and different `tariff` texts fail at tariff support. The complete-value comparison still catches that case if a second tariff is ever supported. Rows naming `graphReads` were amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier rows. Each bound-field row at lowering, verification and installation names the configuration it applies to: one that requires the field (C008, as amended by A1) or one that forbids it. The admission, evaluation, recovery and conformance rows are unchanged._

- C012, rule 2, line 2456:

    > 2\. **Intents required to carry the field** are the intents C008 requires it in: every intent the lowerer lowers to `compiler-produced-bounded-read/v1` from a configuration that does not declare `graphReads`. The classifier must succeed on a graph-read configuration and report that it declares graph reads; such an intent is not required to carry the field, so rule 3 applies to it: no field, no calculation, and the build must proceed. _Changed on 2026-11-30 as a consequence of the owner's decision ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C012, rule 4, line 2458:

    > 4\. **Intents required to carry it**, all of them from a configuration that does not declare `graphReads` (rule 2). _Changed on 2026-11-30 as a consequence of the owner's decision ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._ The compiler must compute `U`. When the calculation refuses, it must refuse lowering with `InvalidBound` and produce no artifact. It never omits the field and never emits zero units.

- C012, rule 6, line 2460:

    > 6\. **Late adoption of N2.** The owner decided on 2026-11-30, before the compiler's emission merged, so no late-adoption transition arises. The owner decided at 2026-11-30 22:36 UTC; the emission, flyingrobots/amblicit#387, merged afterwards, at 2026-12-01 00:20 UTC, as merge commit `75f78f51e96df1db1af90fcb28c907e1462ea78d`. `E` must carry the decided graph-read behaviour (rules 2 and 3), and C010's pins, fixture generation, schema provenance and witnesses apply to `E` as written. The reservation and the recommendation to hold the emission's merge that this rule made are spent. _Changed on 2026-11-30 as a consequence of the owner's decision ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C012, Table 56b, non-graph bounded-read row, line 2474:

    > | `echo.dpo@1`; Echo's `apiVersion`; the bounded-read `programKind`; no `graphReads` | The bounded read; the field is computed (rule 4) | The bounded read (`executable_operation.rs:233`) |

- C012, "What the compiler's tests must show", outside-domain item, line 2489:

    > - A program outside the domain under a bounded-read configuration without `graphReads` fails with `InvalidBound` and no artifact.

- C012, last paragraph, line 2513:

    > Under C008, a bounded-read program whose configuration does not declare `graphReads` and that lies outside D1 to D7 cannot be lowered once the field is required. That follows from C008, not from this ruling. _Changed on 2026-11-30 as a consequence of the owner's decision ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- A1, "The rule", first item, line 2525:

    > - A configuration that does **not** declare `graphReads` requires both bound fields, as C008 states.

- A1, "The rule", first sub-item, line 2528:

    > - a package whose configuration does not declare `graphReads` and that lacks its bounds stays refused;

- A1, Table 56c caption, line 2561:

    > _Table 56c. Each component's treatment of the bound fields, by configuration. Producers have an encoder's obligation; the other columns refuse supplied bytes._

- C008, Table 51, compiler row, line 2109:

    > | Compiler | Its own representation of the program (flyingrobots/amblicit#359) | Writes `semanticBound` into the target IR intent |

- C010, test-replacement rule 4, line 2903 (the owner's A1 marker belongs to this text, which A1 amended):

    > 4\. **Refuse the old package structurally.** The ten-field package whose embedded configuration does not declare `graphReads`, under its own correct pin, must be refused as `InvalidStructure`, not as `PackageIdentityMismatch`. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C010, "The order", opening paragraph, line 2830:

    > The ruled order is a sequence of conditions on commits and artifacts. `E` names the merge commit of the compiler change that emits `semanticBound`; `P` names the merge commit of Echo's replacement.

- C010, "The order", step 1, line 2832:

    > 1\. **The compiler's emission merges first.** flyingrobots/amblicit#359 owns it. It pins nothing of Echo's, and it merges only when compiler CI is green on its pull request (requirement 2).

- C010, "The order", step 2, opening sentence, line 2833:

    > 2\. **Echo's replacement merges second.** flyingrobots/echo#1052 owns it. It merges only when:

- C010, requirement 4, line 2860:

    > 4\. **Component promotion.** flyingrobots/echo#1052 performs it. The evidence must come from its final source and package state:

- C015 rules 9 and 10 as first ruled (this branch at `ac027226`), replaced by the pack decision:

    > 9\. **The compiler commit `E`.** `E` in C010 and C012 rule 6 is the merge commit of the compiler change that implements rule 3. C010's requirements apply to that commit as written.
    >
    > 10\. **Order with flyingrobots/echo#1029.** The pack regenerated at `E` carries intrinsic catalog v3, which is the contract of flyingrobots/echo#1029. Echo's replacement (flyingrobots/echo#1052) must merge after flyingrobots/echo#1029, so that Echo never publishes a contract its lowerer and verifier do not implement. C010 requirement 8 is unchanged: the schema text comes from the pack regenerated at the final compiler merge commit `E`, never from a pack assembled from older fragments. The compiler change landing first does not change this order. If flyingrobots/echo#1029 stalls, a concrete alternative that delivers catalog v3's implementation with its contract, or a compiler revision that produces the intended pack under C010, returns to the council.

- C010, the interval paragraph, line 2843 (the owner's A1 marker belongs to this text, which A1 amended):

    > Between steps 1 and 2 the integration is intentionally incomplete. A new compiler with the old provider does not build a bounded read whose configuration does not declare `graphReads`, because the new compiler must give it the field and the old provider refuses an intent field it does not list (`crates/echo-edict-provider-lowerer/src/executable_operation/bounded_read/relation.rs:42-55` at Echo `089c849f`). Every witness that runs pins a compatible counterpart, and no compatibility reader may close this interval. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C010, requirement 8, pack item, line 2878:

    > - regenerate the current contract pack and its manifest (compiler `xtask/src/provider_contract_pack.rs:19-22`);

- C010, requirement 8, last sentence, line 2890:

    > Echo's replacement must take its schema text from the pack regenerated at `E`.

- C010, "Not ruled", item 3, line 2916 (the owner's A1 marker belongs to this text, which A1 amended):

    > 3\. **The interval is intentionally incomplete.** Between the first and second merges, a new compiler with the old provider does not build a bounded read whose configuration does not declare `graphReads`. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C008, Table 51, verifier row, line 2111:

    > | Verifier | The package alone: the target IR embedded in `program` (verifier `bounded_read.rs:287-304` already reads it) | Must recompute, and refuse unless both the embedded `semanticBound` and the top-level `semantic_bound` equal its result |

- C008, "Where overflow occurs", line 2244:

    > **Where overflow occurs.** Whether the sum overflows does not depend on the order of addition, because every contribution is nonnegative. Where it overflows does depend on the order, and the locations below assume the event-by-event addition just stated. Adding the requirement's 2 and 1 as one contribution of 3 would move the comparison cases to the requirement. Under `ambyte-tariff/2`, `b` = 1, so the multiplication cannot overflow; in the domain only an addition can. For the retained form `U = M + 8`. These are **calculator-level** vectors: Echo's read decoder refuses every `M` above 67,108,864 as `UnsupportedProgram` before any bound is computed (D3), and within that limit `M + 8` cannot overflow. So no package that public installation accepts reaches `Overflow`, and the overflow rows are unit-level witnesses of the calculator, not of package admission:

- C008, "Disagreement and failure", opening paragraph, line 2377:

    > Each component must run its bound checks in the order of the table, and report the first that fails. The lowerer and the verifier refuse with the existing `ProviderRefusalKind` values, which the provider ABI freezes (lowerer `lib.rs:223-236`, verifier `lib.rs:234-247`). The refusal's name is the kind, the stable diagnostic `code` and the `subject`, all three of which the WIT record carries (`wit/edict-target-provider.wit:149-175`). The codes follow the existing `echo.provider.` prefix (lowerer `lib.rs:373`). This section does not order these checks against a component's unrelated checks, and it does not order admission refusals; C007 owns admission precedence.

- C006, the re-emission bullet, design line 1434:

    > **In any case the package is re-emitted** when it gains the bound `U` field (flyingrobots/echo#1051, flyingrobots/echo#1052), which [replaces the layout](one-admission-path.md#variant-and-package-layout) and the fixture. Admission of the package "unchanged" is therefore at most an interim statement.

- C008, Table 51, oracle row, design line 2113:

    > | Oracle (outside the path) | The translated plan (oracle `package/translate.rs`, `static_bound.rs:50-140`) | Reference for the W9 witness. It never uses the supplied bound as calculation input, and it is never changed to match Echo or the compiler |

- C008, owed witness after Table 51, design line 2121:

    > **Owed witness.** Through public package admission, bypassing the verifier, install a correctly pinned package whose top-level `semantic_bound` is right and whose embedded `semanticBound` is wrong. Installation must refuse it with `SemanticBoundMismatch { field: Embedded }`. The translation witnesses stay separate.

- C008, "Decoding at installation", opening, design line 2316:

    > **Decoding at installation.** Echo's decoder must refuse a bounded-read package in these cases:

- C008, "Decoding at installation", graph case, design line 2320:

    > whose embedded configuration declares `graphReads`, and that carries `semantic_bound` or whose embedded target IR intent carries `semanticBound`.

- C008, owed witness for the schema change, item, design line 2345:

    > a bounded-read target IR and package whose configuration does not declare `graphReads`, with the field, must be accepted;

- C008, owed witness for the schema change, item, design line 2346:

    > the lowerer must refuse such an intent without `semanticBound`;

- C008, owed witness for the schema change, item, design line 2347:

    > the verifier, the standalone decoder and installation must each refuse such a package that omits either field, each omission on its own;

- C008, owed witness for the schema change, item, design line 2348:

    > the published schema, in which both fields are optional, must pass a well-formed package or target IR with either field omitted;

- C008, owed witness for the schema change, item, design line 2349:

    > intents of other kinds under `echo.dpo@1`, intents under `echo.dpo@2`, and bounded-read intents whose configuration declares `graphReads` must lower as before without the field and must be refused with it. _Amended by the owner on 2026-11-30 ([A1](one-admission-path.md#a1-graph-read-packages-carry-no-bound)); the decision record quotes the earlier text._

- C008, owed witness for Table 56, installation, design line 2414:

    > **Installation.** Each installation row is exercised as one isolated mutation through public package admission, except `SemanticBoundUnavailable { Overflow }` and `{ MissingPrice }`. Neither can be reached that way: `M` is limited as Table 53 says, and `ambyte-tariff/2` prices every event of the domain (tariff decision, Table 2). Those two are unit-level witnesses of the calculator. The test asserts the nested artifact kind and its payload, with the `field` or `reason` where the table gives one.

- C008, change 6 to C007's Table 37, design line 2428:

    > 6\. **C007, Table 37.** The row `SemanticBoundUnavailable` gains the subreason `UnsupportedConstruct` and says that, once the package carries `U`, it is raised at installation, not at admission.

- C012, rule 3, design line 2457:

    > 3\. **Intents not required to carry it.** For every other intent, and on every path that has no configuration (the `project` command, the built-in lowerer entry and the configuration-free golden producers), the compiler must emit no field and must not run the bound calculation. The calculation's refusal therefore never fails compilation of such an intent. A target IR projection without a configuration is not evidence that the program belongs to another kind, and a successful projection is not a successful provider lowering.

- C012, compiler test, same source, design line 2484:

    > The same source with one atom read and one equality requirement, under a correctly bound bounded-read configuration and under a correctly bound effect configuration, carries the field only under the first, with the bytes of [The two fields](one-admission-path.md#the-two-fields).

- C012, Echo's replacement, presence item, design line 2495:

    > the field's presence or absence in the emitted target IR and package, alongside acceptance, for each build that produces them;

- C012, Echo's replacement, negative cases, design line 2496:

    > the lowerer's negative cases: the field missing from a selected non-graph bounded-read intent, and the field present in an effect intent, a graph-read intent of the kind and an `echo.dpo@2` intent;

- Record, U1, record line 135:

    > **U1:** for a package whose configuration does not declare `graphReads`, the compiler computes `U`, the lowerer, the verifier and installation recompute it, and installation compares the complete tagged value of the embedded `semanticBound` and the top-level `semantic_bound` with its own result. A graph-read package carries neither field, and no party computes, recomputes or compares a bound for it. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](one-admission-path.md#owner-amendments-of-2026-11-30))._ It is a boundary check, not an independent calculator. Equal sums do not prove that the translation preserved the charged events (C5); W9 makes that connection.

- Record, U3, record line 137:

    > **U3:** the value `{tariff, units: u64}` carried as `semanticBound` in the target IR intent and `semantic_bound` at the top of the package, for a configuration that does not declare `graphReads`, replacing `U_reference` and the fixture; a graph-read package carries neither, and each consumer refuses either. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](one-admission-path.md#owner-amendments-of-2026-11-30))._ The oracle's reader must be updated before W9 runs on the replacement package; it never uses the supplied bound as calculation input.

- C008, "The retained fixture's program shape is in the domain", line 2222:

    > **The retained fixture's program shape is in the domain; its encoding is not.** The fixture has no `semanticBound`, so its encoding fails D1 and must be replaced (flyingrobots/echo#1052). Its semantic program satisfies the other restrictions. Both occurrences of `inputConstraints` in the retained package bytes (the Core intent and the target IR intent) are followed by `80`, the empty array. Found with `grep -o "70$(printf %s inputConstraints | xxd -p).."` over the fixture's hex, which prints two matches ending `80`. The fixture has no `pureBindings`: `grep -o` for that key's hex prints nothing.

- C012, "What Echo's replacement must show", last item, line 2497:

    > each refusal asserted by its diagnostic and by the absence of output.

- C008, Table 56 bound-field rows, lines 2381 to 2403 at `66307c28` (header and delimiter at 2379 and 2380), now one reference row per stage to Table 56e:

    > | Stage        | Isolated mutation or condition                                                                                                                                            | Kind                                       | Code or variant                                                                       | Subject or discriminator |
    > | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ | ------------------------------------------------------------------------------------- | ------------------------ |
    > | Compile time | The compiler's computation fails                                                                                                                                          | Compiler `InvalidBound` (`compiler.rs:74`) | Message names `Overflow`, `MissingPrice` or `UnsupportedConstruct`                    | The intent               |
    > | Lowering     | Requires the field (a bounded-read intent whose configuration does not declare `graphReads`): `semanticBound` absent                                                      | `InvalidSemanticArtifact`                  | `echo.provider.semantic-bound-missing`                                                | `semanticBound`          |
    > | Lowering     | Requires the field: `semanticBound` present but malformed (key set, types, empty `tariff`)                                                                                | `InvalidSemanticArtifact`                  | `echo.provider.semantic-bound-malformed`                                              | `semanticBound`          |
    > | Lowering     | Forbids the field (an intent of another kind or profile, or a bounded-read intent whose configuration declares `graphReads`): `semanticBound` present, whatever its value | `InvalidSemanticArtifact`                  | `echo.provider.semantic-bound-unexpected`                                             | `semanticBound`          |
    > | Lowering     | Requires the field; well formed: `tariff` not supported                                                                                                                   | `UnsupportedSemantics`                     | `echo.provider.unsupported-tariff`                                                    | `semanticBound`          |
    > | Lowering     | Requires the field; well formed: computation fails (overflow; missing price; unsupported construct)                                                                       | `UnsupportedSemantics`                     | `echo.provider.semantic-bound-overflow`, `…-missing-price`, `…-unsupported-construct` | `semanticBound`          |
    > | Lowering     | Requires the field; well formed: complete value differs from the lowerer's result (`units`, or `tariff` text)                                                             | `InvalidSemanticArtifact`                  | `echo.provider.semantic-bound-mismatch`                                               | `semanticBound`          |
    > | Verification | Requires the field (configuration without `graphReads`): top-level `semantic_bound` absent                                                                                | `InvalidSemanticArtifact`                  | `…-missing`                                                                           | `semantic_bound`         |
    > | Verification | Requires the field: top-level `semantic_bound` present but malformed                                                                                                      | `InvalidSemanticArtifact`                  | `…-malformed`                                                                         | `semantic_bound`         |
    > | Verification | Forbids the field (configuration that declares `graphReads`): top-level `semantic_bound` present, whatever its value                                                      | `InvalidSemanticArtifact`                  | `…-unexpected`                                                                        | `semantic_bound`         |
    > | Verification | Requires the field: embedded `semanticBound` absent                                                                                                                       | `InvalidSemanticArtifact`                  | `…-missing`                                                                           | `semanticBound`          |
    > | Verification | Requires the field: embedded `semanticBound` present but malformed                                                                                                        | `InvalidSemanticArtifact`                  | `…-malformed`                                                                         | `semanticBound`          |
    > | Verification | Forbids the field: embedded `semanticBound` present, whatever its value                                                                                                   | `InvalidSemanticArtifact`                  | `…-unexpected`                                                                        | `semanticBound`          |
    > | Verification | Requires the field; well formed: either field names an unsupported tariff                                                                                                 | `UnsupportedSemantics`                     | `echo.provider.unsupported-tariff`                                                    | The field's name         |
    > | Verification | Requires the field; well formed: computation fails, each of the three subreasons                                                                                          | `UnsupportedSemantics`                     | As at lowering                                                                        | `program`                |
    > | Verification | Requires the field; well formed: embedded value differs from the verifier's result                                                                                        | `InvalidSemanticArtifact`                  | `echo.provider.semantic-bound-mismatch-embedded`                                      | `semanticBound`          |
    > | Verification | Requires the field; well formed: top-level value differs from the verifier's result                                                                                       | `InvalidSemanticArtifact`                  | `echo.provider.semantic-bound-mismatch-package`                                       | `semantic_bound`         |
    > | Installation | Requires the field (configuration without `graphReads`): either field absent or malformed                                                                                 | `ArtifactInvalid`                          | `InvalidStructure`                                                                    | None today; see below    |
    > | Installation | Forbids the field (configuration that declares `graphReads`): either field present, whatever its value                                                                    | `ArtifactInvalid`                          | `InvalidStructure`                                                                    | None today; see below    |
    > | Installation | Requires the field; well formed: either field names an unsupported tariff                                                                                                 | `ArtifactInvalid`                          | `UnsupportedTariff { field }`                                                         | `Embedded` or `Package`  |
    > | Installation | Requires the field; well formed: computation fails                                                                                                                        | `ArtifactInvalid`                          | `SemanticBoundUnavailable { Overflow \| MissingPrice \| UnsupportedConstruct }`       | The subreason            |
    > | Installation | Requires the field; well formed: embedded value differs from Echo's result                                                                                                | `ArtifactInvalid`                          | `SemanticBoundMismatch { field: Embedded }`                                           | `Embedded`               |
    > | Installation | Requires the field; well formed: top-level value differs from Echo's result                                                                                               | `ArtifactInvalid`                          | `SemanticBoundMismatch { field: Package }`                                            | `Package`                |

- C008, "The domain check", opening, line 2127 at `66307c28`:

    > Every Echo party, and the compiler for its own representation, must check the whole program against the domain before it adds anything. A construct the check does not recognise must be refused with `UnsupportedConstruct`; it never contributes 0.

- C008, the unsupported-tariff sentence after the subreasons, line 2242 at `66307c28`:

    > A tariff other than `ambyte-tariff/2` must be refused as `UnsupportedTariff` before the domain check.

- C008, the oracle reader's settling check, item 3, line 2362 at `66307c28`:

    > 3\. Show that the superseded ten-field shape is rejected.

- Record, C006, the first-implementation clarification, record line 113 at `66307c28`, the clause:

    > installation is structural and installs the package

- Record, C008, "Owed", record line 143 at `66307c28`:

    > flyingrobots/amblicit#359 must emit the field, without a new target profile version; its requirements were updated, and nothing in the compiler emits it yet.

- Record, C012, K7, first sentence, record line 197 at `66307c28`:

    > **K7:** what the compiler's tests and Echo's replacement must show is stated as behaviour, not as a plan: field presence and absence alongside acceptance, the negative lowering cases, and refusals asserted by diagnostic and by the absence of output.

- C008, "Changes to the text of C005, C006 and C007", item 5, the sentence on C006's paragraph, line 2427 at `66307c28`:

    > C006's paragraph "The bound `U` replaces this layout" names the eleventh field.

- Record, C010, F5, record line 166 at `66307c28` (the owner's A1 marker belongs to this text, which A1 amended):

    > **F5:** the fixture-dependent tests are found mechanically and re-derived at the merged commit; every hard-coded field-count encoding is updated; every assertion is kept; the ten-field package whose configuration does not declare `graphReads` is refused structurally under its own pin. _Amended by the owner on 2026-11-30 (see [Owner amendments of 2026-11-30](#owner-amendments-of-2026-11-30))._

- C015 rule 9, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > 9\. **The compiler commit `E`.** `E` in C010 and C012 rule 6 is the merge commit, on `design/ambyte-language`, of the one compiler pull request that carries both the domain-sensitive emission of rule 3 and the new contract pack of rule 10. C010's requirements apply to that commit as written. `75f78f51` remains the historical emission merge.

- C015 rule 10, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > 10\. **The contract pack and one Echo publication.** The compiler's contract pack `effect-cost-catalog-v1` is frozen at the bytes at compiler `aa8c7cbf` (CDDL SHA-256 `ca33e99928edf8e0eaebdd3032ca1782c07eb84fd9e733a138711d7fcb4e53b8`, the bytes Echo's pull request #1029 pins), and `E` must restore exactly those pack and manifest bytes. The other digests that pack has carried are historical provenance: `66f28b74…7a82` at `a21de8c2`, pinned only by the superseded commit `d8ab48c2` of #1029's branch; `d04403e7…ab11` at `75f78f51`; and `d7745547…b7` at the #398 candidate `5066f21e`. The compiler's convention is to regenerate a published pack in place only before publication, or when regeneration reproduces the published bytes exactly; the change from `a21de8c2` to `aa8c7cbf` predates that convention. The compiler publishes a new pack whose root accepts the intrinsic catalog at `/v3` only and which carries the `semanticBound` arm; Echo adopts the pack published at `E`. Echo adopts that pack, effect execution and metering (flyingrobots/echo#1029) and the bound format (flyingrobots/echo#1052) in one publication with one promotion of the lowerer and verifier. flyingrobots/echo#1052 is reviewed as its own unit, stacked on flyingrobots/echo#1029, and the two reach Echo's `main` in the same integration update, so that #1029's catalog implementation is present when #1052's format first becomes current on Echo `main`. Echo's `main` never exposes a contract it does not implement. The review finding on #1029 that its pinned pack still admits the superseded `/v2` catalog is resolved by the new pack, adopted in the same publication. If the combined publication stalls, a concrete alternative returns to the council; two packs, the first with a real producer that emits its contract, is that alternative. This rule replaces the earlier rule that flyingrobots/echo#1029 merges before flyingrobots/echo#1052, which the decision record quotes.

- C010, "The order", opening paragraph, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > The ruled order is a sequence of conditions on commits and artifacts: merged compiler `E`, then one Echo merge adopting the pack, the implementation, the fixtures and the final promoted components, then the compiler's adoption from that Echo merge. `E` names the merge commit of the compiler pull request that carries the domain-sensitive emission of `semanticBound` and the new contract pack ([C015](one-admission-path.md#bounded-reads-outside-the-domain-ruling-c015) rules 9 and 10); `P` names the merge commit of the one Echo publication. _Amended by C015 (2026-11-30); the decision record quotes the earlier text._

- C010, "The order", step 1, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > 1\. **The compiler's change merges first.** flyingrobots/amblicit#359 owns the emission; the domain-sensitive emission and the new contract pack merge in one compiler pull request (C015 rule 9). It pins nothing of Echo's, and it merges only when compiler CI is green on its pull request (requirement 2). _Amended by C015 (2026-11-30); the decision record quotes the earlier text._

- C010, "The order", step 2, opening sentence, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > 2\. **One Echo publication merges second.** It adopts the pack published at `E`, effect execution and metering (flyingrobots/echo#1029), the bound format (flyingrobots/echo#1052), the fixtures and the final promoted components, in one integration update; flyingrobots/echo#1052 is reviewed stacked on flyingrobots/echo#1029 (C015 rule 10). It merges only when: _Amended by C015 (2026-11-30); the decision record quotes the earlier text._

- C010, requirement 4, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > 4\. **Component promotion.** The one Echo publication of step 2 performs it, once. The evidence must come from its final source and package state: _Amended by C015 (2026-11-30); the decision record quotes the earlier text._

- C010, requirement 8, pack item, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > - publish the new contract pack of [C015](one-admission-path.md#bounded-reads-outside-the-domain-ruling-c015) rule 10 and its manifest, and restore `effect-cost-catalog-v1` to the pack and manifest bytes at compiler `aa8c7cbf` (compiler `xtask/src/provider_contract_pack.rs:19-22` is the generator at `f04228df`); _Amended by C015 (2026-11-30); the decision record quotes the earlier text._

- Record, C010, F1, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > - **F1:** _Amended by C015 (2026-11-30): the merges happen in this order: the one compiler pull request whose merge is `E` (the domain-sensitive emission of flyingrobots/amblicit#359 with the new contract pack), then one Echo publication adopting that pack, flyingrobots/echo#1029 and flyingrobots/echo#1052 with the fixtures and final promoted components, then the compiler's adoption of Echo's package from that merge. The earlier entry follows, historical:_ the merges happen in this order: the compiler's emission (flyingrobots/amblicit#359), then Echo's replacement (flyingrobots/echo#1052), then the compiler's adoption of Echo's package. #1052 must repair the predecessor control so that it still proves both propositions.

- Record, C010, F3, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > - **F3:** _Amended by C015 (2026-11-30): the one Echo publication promotes the components, once. The earlier entry follows, historical:_ #1052 promotes the components, with final-state G4 evidence and digests that match its manifest.

- Record, C010, F6, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > - **F6:** _Amended by C015 (2026-11-30): the contract pack is the new pack of C015 rule 10, with `effect-cost-catalog-v1` restored to its bytes at `aa8c7cbf`. The earlier entry follows, historical:_ #359 owns the compiler ABI fragment, contract pack, encoder, `TargetIrIntent` and a new typed-read golden. Emission may merge before an Echo-component witness passes; #1052 cannot merge without one.

- Record, C015, P9 and P10, as at this branch's `fd2248b7`. Reversed 2026-12-01 under delegation after counsel (council-decouple, round 1):

    > - **P9, P10:** `E` is the merge commit, on `design/ambyte-language`, of one compiler pull request carrying the domain-sensitive emission and a new contract pack (catalog `/v3` only, with the `semanticBound` arm); `effect-cost-catalog-v1` is frozen at the pack and manifest bytes at compiler `aa8c7cbf` (CDDL SHA-256 `ca33e999…53b8`, the bytes Echo's pull request #1029 pins), which `E` must restore; `66f28b74…` (`a21de8c2`, pinned only by the superseded Echo commit `d8ab48c2`), `d04403e7…` (`75f78f51`) and `d7745547…` (the #398 candidate `5066f21e`) are historical provenance. Echo adopts the pack published at `E`, #1029 and #1052 in one publication with one component promotion, #1052 reviewed stacked on #1029. If that publication stalls, a concrete alternative returns to the council. This part was decided after one blind round of counsel (codex), which approved P1 and P3 and enhanced P2 to option (c), one publication; option (c) is adopted as enhanced. It replaces the earlier rule that #1029 merges before #1052.

- Record, C006, the sentence on `R`, record line 113 at `152542c8`:

    > It does not establish that the retained package fits: `R` is unproved, so admission refuses until `R` is derived from the source.

- C012 record, "Rejected": "a structural guess and omission on refusal (unsound)" stays rejected: for a configuration without `graphReads`, C015 omits only on the domain check's refusal (the compiler's step 3), and a graph-read configuration omits the field at the compiler's step 1, by A1; and, for a configuration without `graphReads`, the lowerer, the verifier, the standalone decoder and installation each decide membership themselves, in the order of C015 rule 4; a graph-read configuration takes A1's path at step 2 instead.

## Open questions of ruling C002

Ruling C017 of 2026-12-02, made for flyingrobots/echo#1122. Claude made it under the owner's delegation, after independent counsel (codex) in two rounds. The owner may overrule it. It answers the three questions that [ruling C002](#reconciliation-with-the-phase-1-bridge-design) left open, and it changes no ruling the owner made. It was written at Echo `1aac89b8`, against the proposal at `3b594d28`.

- **Q1: the Ambyte effect profile governs every `EdictEffect` input that flyingrobots/echo#1027 admits.** There is one effect contract. Both contracts admit the same nominal kind under the same exact-basis rule, and version-policy item 3 allows two contracts only as distinct current concepts, which differing metadata does not make (`one-admission-path.md:62`, `:939`). C002's R2 (key deferral) and R3 (oversized and non-fitting proposals) therefore apply to every effect program. The profile is selected by the installed package's trusted metadata, never by the invocation (`one-admission-path.md:1107`).
- **Q2: the reconciled proposal is approved,** with C002's dispositions (Table 21) governing wherever its text differs, and with the proposal's "If approved, changes to accepted text" list approved in the one-current-version form. This ruling does not make those edits: the accepted text keeps its current wording (for example the allocation rule that still names `EFFECT_READ_STORAGE_CEILING_V1`) until the change that implements the matching decision under flyingrobots/echo#1026 edits it. Approval is not implementation, and it settles no item the proposal or the matrix leaves open (Table 21, rows U, S and V; the mixed-kind rule below).
- **Q3: fixed operations do not retire.** `FixedOperation` stays a distinct current kind (Table 20). It is the existing executing write kind, and retiring it before an authored-effect path replaces it would remove the only write path that runs in a Tick. Native-rule retirement (O1) is separate and unaffected.

**Consequences for flyingrobots/echo#1026.** Its decision blocker closes. Four conditions bind its implementation, and they are not new decisions:

1. **Effect metadata.** Under Q1 an effect package needs the profile's verified bound and tariff, a scalar budget `B` on the invocation, and declared keys available before evaluation. No effect package has them today; the compiler-produced `link` package of `tests/public-effect-host-consumer` is one. The effect metadata contract is not specified here. It must be specified and implemented before an effect commits, and it must not reuse the `semanticBound` field on effect intents, which C015's P11 refuses; reusing it would amend P11.
2. **Key selection first.** Effect execution waits for the key-selection contract (G4), as C002's R2 states. A key declaration must cover the range reads and the resulting dependencies without querying the graph.
3. **Mixed kinds.** Before G5 lands, a rule must say how D3 reservations of effect programs meet the actual-footprint conflict of `FixedOperation` in one batch (`one-admission-path.md:1719`, `:1847`), with a fault witness that has a deferred peer and an evaluated peer.
4. **Test plan.** The RED test of #1026 is no longer a compile failure: the host, WAL and recovery types export under `trusted_runtime` (`crates/warp-core/src/lib.rs`), and an authored-effect Action is refused as `ExecutionUnavailable`. The commit, receipt and fresh-host recovery witness uses the compiler-produced `link` package with its metadata, and separates a metadata refusal from the missing execution path. The acceptance plan's W4 and W8 follow R2 and R8 instead of terminal conflict and row L as an ordinary obstruction.

**For the rope loop.** The `link` witness proves the integration route. The flat-text `ReplaceRange` witness is separate and is still needed for any claim about rope edits.

**Rejected.** Q1 as a subset: two admission and settlement contracts for one concept, which C001's rule excludes, and R2 and R3 would apply to an undefined subset. Q2 as rejection: it rewrites a design whose conflicts C002 already dispositioned, and keeps #1026 blocked. Q3 as retirement now: it removes the only executing write kind and contradicts C002's R2 and C003's rules for fixed operations.

**Reversible, and risk.** All three answers are documentation. Q1 is the costly one to reverse after packages carry the metadata. Its risk is that conservative declared keys defer work that does not conflict, and that no sound bound exists yet for `link`; neither is checked here.

**Not checked.** No code was run; the answers rest on static reading. Whether G4 has its own tracked issue, and a sound tariff and bound for `link`, are unverified.

## Effect profile metadata contract (ruling C018)

The subsection [Effect profile metadata](one-admission-path.md#effect-profile-metadata-ruling-c018) of the design is ruling C018 of 2026-12-02, for flyingrobots/echo#1223. Claude made it under the owner's delegation, after independent counsel (codex). The owner may overrule it. It implements C017 condition 1 and changes no adopted decision or earlier ruling.

- **M1:** the metadata is a package-level `effect_profile` field (profile id, verified bound `{tariff, units}`, declared-key reference). It never reuses `semanticBound`, so C015's P11 stands.
- **M2:** the profile comes from the installed package, `B` from the invocation, required exactly when the package carries the field.
- **M3:** an effect Action without the metadata is refused `EffectProfileMetadataMissing`, distinct from `ExecutionUnavailable`; installation and `EffectPackageHost` evaluation are unchanged.
- **Rejected:** carrying the bound in `semanticBound` (amends P11); a host-supplied bound at install (the profile would come from outside the package); a default tariff for packages without one (guessing).
- **Not ruled:** the byte layout, the `link` package's bound and tariff, the key declaration shape (flyingrobots/echo#1224).

## Typing certificate (ruling C020)

Ruling C020 of 2026-12-03, for flyingrobots/echo#1239 and flyingrobots/echo#1240. Claude made it under the owner's delegation, without counsel because codex was unavailable; a codex re-review is queued. The owner may overrule it.

**Problem.** Echo's runtime calls neither the lowerer nor the verifier. Instead, `warp-core` repeats their typing and range-proof judgment twice at admission and once on every evaluation (`edict_effects/frame.rs:317`), and the evaluation pass is not charged. On the revised ReplaceRange each pass spends 176,081 program nodes. The cost grows with type references times expanded type size and with nodes times facts read, not linearly with the package. A larger node budget (flyingrobots/echo#1238, closed) would have kept that work.

- **T1 Location.** The certificate is a canonical CBOR byte field, `typing_certificate`, in the authored-effect program envelope of the executable operation package, beside `compiled_program`. The package id covers it. Echo pins package bytes only; it trusts no compiler or verifier identity.
- **T2 Status.** The certificate is a claim that Echo checks, never a verdict that Echo trusts. A certificate that is missing, malformed or wrong refuses the package with `effect-program.typing-certificate`.
- **T3 Content (`echo.typing-certificate/v1`).**
    - `types`: interned runtime types. An entry refers to its children by index, and only to lower indices, so one pass proves the table acyclic and well formed.
    - `names`: each named Core type used, with its table index.
    - `helpers`: each helper's parameter and result type indices.
    - `bodies`: for each helper and then each intent, one record per expression or predicate node, in the runtime's pre-order. A record holds the node's type index and its proof.
- **T4 Proofs.** A node that needs no fact carries no proof. A checked node names the single fact, carried ceiling or branch predicate, by index, that proves it. Echo checks the node against that one fact only. It makes no retries and no search.
- **T5 One judgment.** The typing and proof rules exist once. They move from `warp-core` into a shared crate without I/O. `warp-core` links it to check a certificate; the lowerer links it to record one while it judges. The lowerer's separate judgment is not used to produce certificates, because two implementations of the proof rules would turn every disagreement between them into an admission failure.
- **T6 Linear check.** Checking costs O(Core items + certificate entries). Each certificate entry is read once, and each type is built once and shared by index. Echo prepares the executable program once, at installation, and keeps it with the installed operation. Evaluation types nothing, and any check that remains on the evaluation path is charged exactly under the cost standard.
- **T7 Transition.** A package without a certificate keeps today's admission until the cut-over that flyingrobots/echo#1241 decides.
- **Rejected:**
    - a larger or derived node budget, because it keeps the repeated, uncharged work (flyingrobots/echo#1238);
    - memoized type expansion, because the copies stay unmetered;
    - a pinned compiler or verifier verdict, because Echo would then trust a compiler identity instead of checking bytes;
    - witnesses from the lowerer's own judgment (see T5).
- **Not ruled:** the byte layout of each record, which is fixed by the shared crate's first implementation, and the cut-over date.

**First implementation (flyingrobots/echo#1240).** `echo_edict_pure::certificate` fixes the layout, and `instruction_relation::certify` records it while the shared judgment runs. The lowerer emits it as `typing_certificate` beside `compiled_program`. Ruled without counsel; a codex re-review is queued.

- **Layout.** `{schema, types, names, helpers, bodies}`. A `types` entry is `[tag, ...]`: `bool`, `[unsigned, max]`, `[bytes, min, max]`, `[list, item|null, max]`, `[record, [[name, type]...]]`, `[nominal, name, type]`, `[variant, identity, [[case, type|null]...]]` or `[option, type]`. `names` holds `[name, type]` for each type the Core module declares. `helpers` holds `[name, [parameter types], result type]`. `bodies` holds `[label, nodes, rounds, ceilings]`, first `helper:<name>` for each helper in name order, then `intent:<name>`. A node is `[type|null, proofs, ceiling|null]` in the judgment's pre-order (`null` type for a predicate). A proof is `[source, index]`, where source 0 is a dominating fact, 1 an enclosing `then`-arm predicate, 2 a carried ceiling in local-identity order and 3 a signed path fact (an enclosing branch or lazy-operand predicate with the truth it holds at the node), outermost first. A node's `ceiling` is its proven unsigned upper bound when it is an unsigned operand of `+`, `min` or `max`, and `null` otherwise. `ceilings` holds one `[node, cap]` per `let` whose value carries a ceiling below its width: the value's node and the cap.
- **One proof per obligation.** T4 names one fact per node. The judgment has nodes with two obligations: a slice proves `start <= end` and `end <= length`, and an addition bounds each operand. So a node records one proof for each obligation that a fact discharged, in the order the judgment meets them. An obligation that holds without a fact records nothing.
- **Round bounds (C022 rule 2).** A round is `[bound, node]`. For a loop, `node` is the iterable, whose list maximum the literal bound covers. For a fold, `node` is the fold itself, which carries its literal bound.
- **Recording budget.** The lowerer records under its own host work limit (2,097,152), not the runtime's node budget of 65,536. Today's runtime judgment needs 176,081 nodes for the revised ReplaceRange. Echo's linear check (T6) does not repeat the judgment at either budget.
- **Gaps left for flyingrobots/echo#1241.** Three kinds of proof name no fact yet. The first is a strict byte lookup and the list and option operations, which read signed path facts. The second is a bound that comes from inside an addition operand, such as nested sums, `min` and `max`. The third is a ceiling that a `let` carries into a later node, whose own proof is not recorded. The linear check must either recompute these structurally or extend the layout before the cut-over.
- **Gaps closed in layout v1 (flyingrobots/echo#1241).** Ruled without counsel; codex re-review queued. v1 is extended before any promoted Echo pins it, so each of the three gaps above is one lookup: source 3 names the signed path fact behind a byte lookup or a list or option operation; each unsigned operand of `+`, `min` and `max` records its ceiling on its own node, checked from its children's ceilings or one cited fact; and each carried `let` ceiling is recorded on its body. A structural recompute was rejected because it repeats the judgment's walk at the check.
- **Disagreement is a refusal.** A program that the lowerer's own judgment accepts but the shared judgment refuses is refused as `effect-program.typing-certificate` (T5). The only case found was a test helper that declared `core.cost.shared-reads/v1` twice. Echo refuses a repeated capability, and the lowerer used to accept it.
- **Reference check.** `instruction_relation::check_certificate` records the certificate again and compares the bytes. The linear check must agree with it.

**Installation (flyingrobots/echo#1241).** Ruled without counsel; codex re-review queued.

- **Prepared once.** Admission prepares the executable program when it validates the compiled binding, and keeps it with the installed program. Each evaluation shares it under the tighter of its own limits and the frame's. Evaluation never enters the typing parser (test `evaluation_never_reaches_the_typing_parser`). A program that fails preparation is refused at admission, not on its first evaluation. Nothing that types is left on the evaluation path, so nothing new needs a charge there.
- **Cut-over.** Echo keeps one admission path. In the change that makes the linear check refuse a wrong certificate, a package without `typing_certificate` is refused with `effect-program.typing-certificate`, and the runtime judgment leaves admission in the same change. There is no period with both paths: a package admitted by the judgment and not by the check would make the check's refusals depend on which path ran (T5). The lowerer has emitted the certificate since flyingrobots/echo#1240, so every retained package is regenerated in that change instead of being grandfathered. Until then T7 holds.
- **Rejected:** keeping certificate-less packages on the judgment path for a release (two admission rules, and the non-linear work stays); calling `check_certificate` at admission as the check (it repeats the judgment at the lowerer's work limit, which is what T6 removes).

**Provider verifier (flyingrobots/echo#1242).** The verifier checks a carried certificate with `check_certificate`, under the lowerer's step signatures and work limit, and refuses a wrong one as `effect-program.typing-certificate`. Since the cut-over of flyingrobots/echo#1241 it refuses a package without a certificate as `effect-program.typing-certificate`, as the runtime does, so the two judges never split on a missing certificate. The verifier component rebuilds the expected package with the submitted certificate, so the bytes it compares are covered by that check and the judgment does not run twice. Ruled without counsel; a codex re-review is queued.

**Fixed limits on the effect path (flyingrobots/echo#1243).** Ruled without counsel; codex re-review queued. A program the certificate check accepts is never refused or faulted later by a smaller fixed limit. Each 65,536 limit is either derived from `CERTIFIED_WORK` or kept with a reason, and each has a boundary test:

| Limit                                                         | Ruling                      | Reason                                                                                                                                                                                                                                                                                                                                                                                                                                     | Boundary test                                                                                                                                                                             |
| ------------------------------------------------------------- | --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Preparation's parser (`edict_effects/execution.rs`)           | `CERTIFIED_WORK`            | It parses again the intent body that the check judged under `CERTIFIED_WORK`. At 65,536 it refused a certified body of more than 65,536 nodes.                                                                                                                                                                                                                                                                                             | `certified_size::a_certified_intent_body_wider_than_65536_nodes_installs_and_evaluates`                                                                                                   |
| Helper-height walk (`functions::check_roots`)                 | `CERTIFIED_WORK`            | It visits each decoded node once, so it needs the largest decode budget. At 65,536 it refused a certified helper.                                                                                                                                                                                                                                                                                                                          | `certified_size::a_certified_helper_wider_than_65536_nodes_installs_and_evaluates`                                                                                                        |
| `MAX_SCRATCH_SLOTS` (`evaluate.rs`)                           | `CERTIFIED_WORK`            | Live slots never exceed the program's nodes, and every node of an effect program was judged once under `CERTIFIED_WORK`. At 65,536 a certified 65,537-item literal faulted at evaluation (`HostAllocationFailed`). At most 96 MiB of operand storage per evaluation (2,097,152 slots of 48 bytes), outside the tariff, reached only by a package whose own bytes hold as many nodes; the 3 MiB it replaces bounded no installable program. | Both tests above, under the shared-read schedule; `a_literal_wider_than_the_scratch_bound_is_refused_before_evaluation`                                                                   |
| Declared names in the check (`instruction_relation::check`)   | `CERTIFIED_WORK`            | The lowerer types every declared name under `CERTIFIED_WORK` when it records, and the check reads each one level, which never costs more. At 65,536 the check refused a certified record of 65,537 fields (`UnsupportedProgram`) that the lowerer and the verifier accept.                                                                                                                                                                 | `linear_certificate_check::a_declaration_wider_than_65536_nodes_is_checked_under_the_recording_limit`                                                                                     |
| `MAX_PROGRAM_NODES`, the parser's budget                      | Kept at 65,536              | It bounds walks the certificate does not cover: the runtime ABI of an effect intrinsic (`runtime_abi.rs`, which parses the effect's input and output types), a bounded-read program (`edict_read`, which has no certificate), and the judgment's operand scans, which run alike when the lowerer records and when Echo checks, so they cannot split the two.                                                                               | `syntax::tests::the_parser_admits_exactly_its_node_budget` (expressions), `syntax::tests::the_parser_admits_type_text_of_exactly_its_node_budget` (type text, as `runtime_abi` parses it) |
| Control-order walk (`control_order.rs`)                       | Kept at 65,536              | It runs inside both the recording and the checking judgment, so the lowerer refuses what Echo would.                                                                                                                                                                                                                                                                                                                                       | `control_order::tests::the_control_order_walk_pairs_exactly_the_node_budget`                                                                                                              |
| Imported-type walk (`imported_types.rs`)                      | Kept at 65,536              | It walks the lawpack's exported declarations, which the certificate does not cover.                                                                                                                                                                                                                                                                                                                                                        | `imported_types::tests::the_imported_type_walk_admits_exactly_the_node_budget`                                                                                                            |
| Bounded-read instruction count (`edict_read/instructions.rs`) | Kept at 65,536, unreachable | The decoder parses the input and output types (at least one node each) and then at least one node per instruction from the same 65,536 budget, so the parser refuses by the 65,535th instruction, before this count can. It stays as a guard before the instruction tables grow. No test can reach it.                                                                                                                                     | None: unreachable                                                                                                                                                                         |

## Declared-key selection contract (ruling C019)

The subsection [Declared-key selection](one-admission-path.md#declared-key-selection-ruling-c019) of the design is ruling C019 of 2026-12-02, for flyingrobots/echo#1224. Claude ruled it as coordinator under the owner's delegation, without counsel: independent counsel (codex) is unavailable until 2026-12-08, and a codex re-review is queued. The owner may overrule it. It implements C017 condition 2 and changes no adopted decision or earlier ruling.

- **K1:** keys are prefixes of injective slot paths `warp / class / local / sub`; overlap is prefix containment with a write on either side.
- **K2:** a declaration is canonical templates whose components are constants or invocation-input paths; selection takes no graph.
- **K3:** coverage checks the derived footprint; an uncovered slot is `RefusedOutsideKeys`, not a conflict.
- **K4:** graph-derived selectors use a prefix key (the `link` target: every node of the WARP).
- **Rejected:** keys computed by the footprint closure or a state view (B7: not graph-independent); one path class for nodes and their ranges (a node-record read would then block every range write of that node, and a range would need a node spelling); a richer resource algebra (O12 asks for the smallest representation that covers node, attachment, edge, absence and range).
- **Not ruled:** declaration storage and resolution from `effect_profile`, compiler emission, Tick reservation and liveness.

## Mixed fixed and effect candidates (ruling C021)

The subsection [Mixed fixed and effect candidates](one-admission-path.md#mixed-fixed-and-effect-candidates-ruling-c021) of the design is ruling C021 of 2026-12-02, for flyingrobots/echo#1225. Claude ruled it as coordinator under the owner's delegation, without counsel; codex re-review queued (independent counsel is unavailable until 2026-12-08). The owner may overrule it. It implements C017 condition 3 and changes no adopted decision or earlier ruling; it closes open item 6 of C007.

- **X1:** one ingress-ordered reservation set: an accepted fixed operation holds its actual footprint as exact C019 keys, a selected effect its declared keys, until the Tick attempt ends.
- **X2:** each kind keeps its outcome: a blocked fixed operation is terminal `RejectedFootprintConflict` (C002), a blocked effect is deferred (D3); fixed against fixed is unchanged, so fixed-only batches are byte-identical.
- **X3:** fixed operations take patch-operation capacity in the selection pass; effects settle against the rest (M1 terminal, M2 deferred).
- **Accepted cost:** in `[E, F]`, `F` is terminally rejected even when `E` later fails or is deferred for capacity.
- **X4:** an invariant violation of either kind in a batch holding an effect aborts the whole batch; C016's terminal host refusals stay terminal, and no terminal conflict is recorded in an aborted unit. The fault witness has a deferred peer (`E2`) and evaluated peers (`E3`, `F2`).
- **Rejected:** a fixed operation deferring when an effect blocks it (amends C002 and adds a fixed lifecycle state); comparing fixed operations with effects' actual footprints after evaluation (a selection decision after evaluation, against D3); never mixing kinds in a batch (changes C003's partition).
- **Not ruled:** the key-processing limit's value, deferral liveness, fixed-operation key declarations, the blocker encoding.

Text that C021 replaces in the design, as at `e4a79c76`:

- "Mixed kinds" paragraph, last sentence before the amendment note:

    > This section does not settle how D3 key reservations of `EffectProgram` candidates interact with the actual-footprint conflict check of `FixedOperation` candidates in the same batch, because `FixedOperation` candidates declare no keys.

- C007 "Not ruled" item 6:

    > 6\. How D3 key deferral meets `FixedOperation`'s actual-footprint conflict in a batch that mixes kinds: open.

## Effect bound and `effect_profile` layout (ruling C022)

The subsection [Effect bound and the `effect_profile` layout](one-admission-path.md#effect-bound-and-the-effect_profile-layout-ruling-c022) of the design is ruling C022 of 2026-12-02, for flyingrobots/echo#1257. Claude ruled it as coordinator under the owner's delegation, without counsel; codex re-review queued (independent counsel is unavailable until 2026-12-08). The owner may overrule it. It settles what C018 left open (rule 1's calculation, rule 5's layout). It amends C018 rule 1 (the field's place and the bound's shape) and extends C020 T3 and T5 (a round-bound entry; the cost calculation in the shared crate). It changes no adopted decision.

- **B1:** `U` is the compiler's static bound under the tariff: reads at `M`, loops and folds at their certified round bounds, branches at their most expensive arm. The runtime charges exactly `C_specified` under the cost standard of 2026-11-29.
- **B2:** the certificate certifies each loop's round bound, and the cost calculation lives once in C020's shared crate (`echo_edict_semantic_bound` moves there). Installation recomputes `U` in the certificate pass and refuses a mismatch (`effect-program.bound-mismatch`) or a `U` over the policy's maximum `B`.
- **B3:** `effect_profile = {profile, tariff, bound: {form: "constant", units}, keys}` sits in the program envelope beside `typing_certificate`, with the declaration bytes in `key_declaration`. Unknown fields or forms are refused. The effect profile accepts `ambyte-tariff/3` (the owner's ruling of 2026-12-02); the bounded-read rulings that name `ambyte-tariff/2` (C006, C008, C015) are unchanged by C022.
- **B4:** admission requires `B` and `U <= B`. A later `form` (flyingrobots/echo#1256, input-length affine) adds a tag without changing any field. The extension is version-gated: an older Echo refuses the new form.
- **Rejected:** trusting the carried bound unchecked (Echo checks bytes, never a compiler identity, C020 T2); a separate bound calculator in Echo (two implementations of one judgment); a reference-only `keys` field with out-of-band declarations (the reference might not resolve before evaluation, C018 rule 1); a bare integer bound (adding #1256's affine form would then break the format).
- **Not ruled:** the affine form; the round-bound entry's byte layout.
- **Placement of `B` (flyingrobots/echo#1295, 2026-12-03).** Ruled without counsel; codex re-review queued. #1258 closed without adding `B`, so it lands as the optional field `maximum_effect_units` of `EchoOperationAdmissionPolicy`, the package admission policy installation already receives, rather than beside the invocation policy's vector `maximum_delegated_budget`: rule 2 checks `U` at installation, and only the package policy is present there. The field is covered by the policy identity under its own domain tag (a policy without it keeps its identity), retained with the installation and recovered from it. An effect package whose `effect_profile` bound is above it is refused as `effect-program.bound-above-maximum`, beside the `effect-program.bound-mismatch` that the recomputation of `U` (flyingrobots/echo#1296) will add. A policy without `B` checks no scalar maximum at installation; B4's requirement that admission has a `B` is still met at invocation by the invocation's own semantic budget.

Text that C022 amends in the design, as at `25d2c6d1`:

- C018 rule 1 (the note added after it is the only change):

    > 1\. **Content.** An effect package under the Ambyte profile carries, in a package-level field named `effect_profile`: the profile identifier `ambyte.effect/v1`; the verified bound as a tagged value `{tariff, units}`, a compiler-computed and independently verifiable bound of the kind C008 carries for bounded reads. C008's proof domain excludes effect programs, so its calculation does not carry over: what is carried over is only that the compiler computes the bound, that installation checks it against pinned bytes without a second calculator, and that the tariff is one Echo implements. The effect-specific calculation is not ruled here and belongs to the follow-up that specifies the bound; and a reference (a 32-byte identity) to the declared-key declaration of the key-selection contract (flyingrobots/echo#1224). A reference is not availability: an effect Action whose reference does not resolve to a declaration Echo holds before evaluation does not execute, because C002's R2 requires key selection before execution and C017 requires keys available before evaluation. The field does not reuse `semanticBound` (an intent field) or `semantic_bound` (a bounded-read package field), so C015's P11 is neither amended nor weakened.

- C018 rule 5:

    > 5\. **Not fixed here.** The byte layout and its decoder (they arrive with the compiler's emission, a change to flyingrobots/amblicit and a generated contract pack, under the version policy); a sound bound and tariff for `link`; the key-declaration shape (#1224).

## Effect evaluation parameters in a Tick (ruling C023)

The subsection [Effect evaluation parameters in a Tick](one-admission-path.md#effect-evaluation-parameters-in-a-tick-ruling-c023) of the design is ruling C023 of 2026-12-03, for flyingrobots/echo#1258. The coordinator ruled it under the owner's delegation, without counsel; codex re-review queued (independent counsel is unavailable until 2026-12-08). The owner may overrule it. It extends C019 (what the selected keys feed) and changes no adopted decision.

- **P1:** the aperture and the range edge types come from the selected C019 keys.
- **P2:** the edge cap, the absent-node type and the evaluation limits come from the installed admission policy's `effect_host_policy`; without one, the effect is refused before evaluation.
- **Rejected:** parameters in the invocation (caller-chosen limits); a fixed Echo-wide constant (no per-installation ceiling); refusing every absent node (a `link` source may legitimately be absent).

## What changed in the Ambyte oracle

O10 and O11 change two rules that the Ambyte oracle and specification already had. Commit [`3ea0f74d`](https://github.com/flyingrobots/amblicit/commit/3ea0f74d) of `flyingrobots/amblicit` implements both, with tests that failed first. Commit [`21a8750e`](https://github.com/flyingrobots/amblicit/commit/21a8750e) pins O10's dispositions for every position of a candidate and fixes the parent identity so that it never wraps.

- **O10:** if a selected candidate reports a violation, the tick settles nothing. Every intent that reports a violation is refused terminally (`RefusedViolation`), whatever order the candidates completed in. Every other evaluated candidate is `Aborted`: it stays pending and keeps its observation. Test: `a_violation_aborts_the_whole_settlement`.
- **O11:** a commit with no effects advances the parent and leaves the state unchanged, so an intent that names the old parent is then stale. Test: `commit_without_effects_advances_the_parent`.

O5 and O14 confirm behaviour the oracle already had. The other decisions concern Echo only.

The oracle defines "the affected settlement unit" as the whole tick, because the oracle has one head. In Echo, ruling C004 defines that unit as one head's Action batch in one scheduler pass (see [Settlement unit](#settlement-unit)). Under O10, a peer's language failure in an aborted settlement is not terminal: no outcome was recorded, so it is decided again in a later tick.

## Not done

No Echo code changed with these rulings. Since then, flyingrobots/echo#1045 implements installation of the bounded-read kind (C006, V1); flyingrobots/echo#1079 implements the kind's step meter at the two existing entry points (C006 rule 1, C011); flyingrobots/echo#1074 decodes its ten-field invocation, which is then refused as the design's [refusal order](one-admission-path.md#bounded-read-refusal-order) states. flyingrobots/echo#1046 implements the kind's admitted evaluator, reachable only through the `AdmittedEvaluator` trait; admission of the kind and dispatch from preparation are not implemented. The calculation of `U` of ruling C008 exists in the crate `echo-edict-semantic-bound` (`bounded_read_semantic_bound`) with no callers. flyingrobots/echo#1043 puts the fixed operations behind the common evaluator of B2, and flyingrobots/echo#1044 makes one settlement function the only commit authority for Action batches, both without changing outcomes or receipts. The identifiers O1 to O14 belong to this design and map to no numbered ADR; ruling C002 reconciles them with flyingrobots/echo#1027. Implementation follows the design's gated migration, G0 onwards, tracked in flyingrobots/echo#1049.

## Effects in the Tick, second step (rulings R6 to R10 of #1258)

The subsection [Effects in the Tick, second step](one-admission-path.md#effects-in-the-tick-second-step-flyingrobotsecho1258) records rulings made on 2026-12-03 for flyingrobots/echo#1258 (pull request #1267), under the owner's delegation, without counsel; codex re-review queued (independent counsel is unavailable until 2026-12-08). The owner may overrule them. They apply C019, C021 and C023 and change no earlier ruling except C016's V20, as stated.

- **R6 (violations).** `FootprintMismatch`, `OriginMismatch` and `AuthorityMismatch` from derivation are invariant violations and abort the unit (C021 rule 7). Every other derivation kind refuses the effect alone. Rejected: aborting on every derivation refusal (one malformed proposal would stall its peers).
- **R7 (pending effects and blockers).** A deferred effect takes no receipt entry. `blocked_by` names receipt entries, so a holder without one is left out, and a fixed operation whose only holders stayed pending stays pending. Rejected: an entry for a pending effect (its submission would be attributed to two Ticks).
- **R7a (pending fixed operations hold nothing).** A fixed operation left pending under R7 holds no footprint in its Tick, so a later fixed operation that overlaps it but not the deferred effect may commit first, and the pending one is prepared next Tick on that state. The result is still a serial order of committed Ticks; ingress order breaks conflicts within one Tick and promises nothing across Ticks. Before R7 the same operation was rejected and resubmitted, which gave the same order. Rejected: a pending operation reserving its footprint, which needs the deferral known inside `plan_v1` before settlement decides it. Ruled without counsel after the Baker Street review of #1266 and #1267 (finding 3); codex re-review queued.
- **R8 (changed package).** A package that changed between admission and the Tick refuses only its effect, as the terminal host refusal `PackageChanged`, kept under an abort. This replaces the first step's `InvariantViolation`, which failed the whole Tick (#1266 review, finding 2).
- **R9 (encoding).** `EOACT004` tag 11 and pending tag 130 as the design states. C016 V20 is amended: tag 0 cause 4 marks an effect's key deferral and is legal in any attempt record. The charge is `{tariff, units}`; until #1263 `units` is Echo's step reading.
- **R10 (digests and WAL).** The rewrites digest appends committed effects only when one commits; the composition digest keeps its fixed-member form. A host with a WAL refused effect Actions at admission until #1227. #1227 records them and recovers them by re-derivation (`one-admission-path.md`, "WAL").
- **R11 (stale effects).** An effect's exact basis is checked before selection; a stale effect is `RefusedStale` (tag 11 sub-tag 8), reserves nothing and is not evaluated. Rejected: evaluating it on the current parent (it would mutate a parent it did not name). Codex review of #1266, P1.
- **R12 (refused holders in receipts).** A retained receipt accepts a blocker that is `Applied` or `Rejected(ExecutableOperationObstruction)`, because a refused effect's reservation blocks (C021 rules 2 and 4). Rejected: dropping the refused effect from `blocked_by` (the receipt would hide why the fixed operation lost); a new rejection kind (a receipt format change for one case).
- **R13 (no-commit blocked fixed operation).** In a unit that makes no commit, a fixed operation blocked by a refused effect stays pending as a key deferral (tag 0 cause 4, which now marks any key deferral). Rejected: a terminal conflict without a receipt to name its blockers.
- **R14 (host faults).** A host allocation failure in a selected effect's evaluation or read-image export fails the Tick (`EffectHostAllocationFailed`) with nothing decided. Rejected: a terminal `EvaluationRefused` (consumes the Action for a fault that is not its own); voiding only the effect (settlement would rerun selection without its reservation and disagree with the coordinator).
- **R15 (capacity deferral).** An M2-deferred effect's completed evaluation is not kept: the Tick that deferred it commits, so R11 refuses the effect stale when it is next considered, and the evaluation could never be used. This amends the M2 mapping under Decision 6 ("completed observation and charge retained") and Table 11's capacity evidence; M2 stays pending in its own Tick, as Decision 6 requires. The consequence that an effect deferred in a committing Tick is later refused stale already follows from exact basis (the design's recovery paragraph on capacity-deferred intents, and its row for two bounded reads of one atom, whose deferred read is `RefusedStale` at the next Tick). Rejected: rebasing a deferred effect (forbidden by O4); retaining evidence no later step reads. Raised by the Baker Street review of the fix; this is the conflict codex should re-review first.

R11 to R15 answer the codex review of #1266 and #1267. Ruled without counsel; codex re-review queued.

## Amendment of 2026-12-03: C010 requirement 3, the predecessor control

Ruled by the coordinator on 2026-12-03 for flyingrobots/echo#1265, without counsel; codex re-review queued; revised the same day. The witness pin moved to compiler `9f6781a6` (flyingrobots/amblicit#435). The provider at Echo `089c849f` refuses that compiler's Target IR (`ArtifactSchemaMismatch`, role `06-target-ir`), so the old control, which required the predecessor to accept a program, cannot hold for a current compiler. The control is retargeted, not narrowed:

- The predecessor is Echo's provider one generation behind the current one: main's provider before #1265's promotion. That was `a3d7f81a` when the ruling was written; after #1248 merged (`efda4f30`), its provider is the predecessor, so `OLD_PROVIDER_REVISION` follows main to `efda4f30`.
- The control asserts that the predecessor refuses the pinned compiler's output cleanly: nonzero exit, typed diagnostics, refusal before admission, and no package written. It does not assert which stage refuses.
- The control program is chosen per pin move to exercise the changed rule; a control the predecessor accepts is not a control. The first revision kept the two-read and closure programs, and `a3d7f81a` accepted both. For this pin the control is `payload-loop-bytes` (`len` on bytes under `edict.core-cost/v2`), built at the compiler's new minimum of (1086, 3608) steps and bytes. The graph-read witness no longer runs a predecessor build.

Earlier text of C010 requirement 3's bullets:

- "the predecessor provider compiles a program through its own components with the pinned compiler;"
- "the closure program is refused for the graph-read reason."

## Clarification of 2026-12-03: C022 rule 6, where the carriage is read

Ruled for flyingrobots/echo#1277 without counsel; codex re-review queued.

"The intent" in C022 rule 6 is the Target IR intent. The compiler's published `effect-bound-v1` contract pack (Amblicit `11dcb097`) declares `? effectBound` and `? effectKeys` in `target-ir-intent-common`, and the Core module schema admits neither. Echo's first implementation (flyingrobots/echo#1264) read them from the Core intent, so the real ReplaceRange program, once its request validated, was refused at `effect-program.correspondence.envelope`. The provider lowerer and verifier, the shared effect typing judgment and `warp-core` now read the pair from the Target IR intent, both or neither, and refuse a Core intent that carries either.

The earlier text of rule 6: "**Carriage from the compiler.** The compiler computes `U` and the key declaration (flyingrobots/echo#1259), and the provider lowerer writes `effect_profile` and `key_declaration` from the intent (flyingrobots/echo#1258). Neither reuses `semanticBound` or `semantic_bound`, so C015 P11 stands."

## Ruling of 2026-12-03: one effect-bound calculation, enforced twice

Ruled on flyingrobots/echo#1296 without counsel; codex re-review queued.

- **Placement.** Echo keeps one copy of the `U` calculation, in `echo-edict-pure`: `static_bound` prices pure expressions (flyingrobots/echo#1298), `effect_bound` prices an effect intent's reads, writes, loops and guards (flyingrobots/echo#1299), and `certified_bound` builds the intent from a checked program (flyingrobots/echo#1296). It is a port of the compiler's `effect_bound.rs` at Amblicit `bdf320bb`. The compiler keeps its own copy: it may not depend on an Echo crate, and under C020 T2 Echo checks bytes instead of trusting the compiler.
- **Agreement.** The two copies are held equal by test vectors on the programs the compiler priced: the effect-bound ReplaceRange, `U = 50,516,401,070`, and `link`, `U = 2,674`. At every build, the provider lowerer refuses a carried `effectBound` the shared calculation disagrees with, or one it cannot price, as `effect-program.effect-bound`. Installation applies the same check (flyingrobots/echo#1262).
- **Round bounds.** The calculation takes the intent body's certified `rounds`, in the judgment's order. A model whose loop and fold bounds are not exactly those is refused. A fold the model does not keep (in the `basis`, a `require` reason or an attempt's failure payload) makes the orders differ, so such an intent is refused rather than mispriced.

## Owner amendment of 2026-12-23: C009, the label `Discover`

Ruled by the owner on 2026-12-23, when he accepted [the design for naming files](file-names.md) under flyingrobots/echo#1770. It amends G2, which Claude ruled under the owner's delegation. Implemented by flyingrobots/echo#1794.

The owner's words: "Explicitly amend C009 and preserve the meaning and identity of existing grants."

`Discover` is a second capability label in the present grant format. It gives presence or absence within the grant's scope, `ReadAtoms` gives content, and a grant without capabilities confers none. Existing grants keep their bytes, identity and meaning. [The amended format](one-admission-path.md#amendment-of-2026-12-23-the-label-discover) has the order, the limits and the decoding. Rejected: a second version of the format, which the proposal had assumed. The format is already an array of labels, so a version would add a second decoder and preserve nothing more.

## Owner ruling of 2026-12-23: scheduler rounds, C004 and C016

Ruled by the owner on 2026-12-23, and recorded in [Scheduler time and causal time, section 13](scheduler-and-causal-time.md#13-the-owners-decisions). It supersedes parts of two rulings that Claude made under the owner's delegation. Their text stays as it was, with a note at each place.

The owner's words: "WAL v2 serves both categories in bounded rounds, Actions first. Treat that priority as explicit, versioned execution policy. Preserve fairness, durable readiness evidence and atomic publication of consequential round results."

| Superseded statement                                                                                                                      | By         | The code changes with                          |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ---------- | ---------------------------------------------- |
| C016, N1 rule 6: an unrecorded idle or void pass leaves a gap in the global tick                                                          | Decision 1 | flyingrobots/echo#1206                         |
| C016, N1, the rest of rule 6, and the global tick in the layout and the checks of an attempt record                                       | Decision 2 | flyingrobots/echo#1830, flyingrobots/echo#1831 |
| C016, N1 rule 9, first item, and C004, S1, last sentence: a filesystem WAL refuses a pass that would write more than one Tick transaction | Decision 3 | flyingrobots/echo#1831                         |
| C004, S1: nothing is claimed across heads. That ends for durable publication only                                                         | Decision 3 | flyingrobots/echo#1831                         |

**Not implemented.** Until those tasks are merged, the code behaves as C004 and C016 say. The ruling does not mention the rest of either. So this record leaves standing that an abort concerns one head's Action batch, that a later head builds on an earlier head's successor, and the attempt sequence.
