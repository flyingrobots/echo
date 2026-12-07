<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Changelog

## Unreleased

### Added (docs)

- `docs/topics/scheduler/studies/stack-measurements.md`: the
  `claude/measure-stack` measurements re-run on main on 2026-12-05, each table labeled with its
  command, date, commit and host (flyingrobots/echo#1426).

### Added (benchmarks)

- `scheduler_workers` (warp-benches) reports the commit cost of one engine
  tick by worker count, rewrite count and per-rewrite hashing; and
  `scene_fixtures_profile` (warp-core, feature `application_root_profile`)
  repeats F5 tier M appends for a sampling profiler (flyingrobots/echo#1420).

- `f5_durability` runs F5 tier M with the host's runtime WAL off, in
  memory and on disk (`ECHO_F5_WAL_DIR`), validates every round and prints
  the warp's record census (flyingrobots/echo#1421).

- `tick_allocation_census` (echo-alloc-witness, ignored by default) prints
  allocation calls and bytes for one engine tick of 100 and 10,000 rewrites,
  fresh and in steady state (flyingrobots/echo#1422).

### Documentation

- New contributor guide,
  [Provider component promotion](docs/topics/ProviderComponentPromotion.md):
  which changes need a promotion, the det-gates G4 builds,
  `cargo xtask provider-components regenerate`, the `promotion.json` `inputs` digest, and
  common failures. Linked from `CONTRIBUTING.md` and `README.md`
  (flyingrobots/echo#1419).

### Changed

- An engine tick finds which accepted rewrites blocked each rejected one by
  looking up a tick-local owner index instead of comparing every rejected
  footprint with every accepted one. Recorded blockers, receipts, retained
  provenance and hashes are unchanged. 10,000 rewrites at 50% contention:
  291 ms to 10 ms per commit. See `docs/topics/scheduler/studies/lazy-blockers.md` and the
  `scheduler_conflict_blame` benchmark.

### Fixed

- Echo's lowerer and runtime read decoder now apply the verifier's rule to a
  read step's `obstructionFailures` list: it must be the read kind's failure
  set in strictly ascending bytewise order. The lowerer accepted any
  permutation and the decoder ignored the list (flyingrobots/echo#1129).
  Witness: `obstruction_failures_must_be_the_sorted_failure_set` at all three
  boundaries.
- `tick_once` rolls back the pass's admission staging and restores the
  admitted-Action map when the scheduler coordinator returns an error, as
  its other error exits do (flyingrobots/echo#1072). Witness:
  `coordinator_error_restores_host_admission_state`.
- Echo's lowerer and `warp-core`'s runtime decoder now refuse alike the
  three type references outside the Core contract that they used to resolve
  differently (flyingrobots/echo#1101): an incomplete `Bytes<…`, `Option<…>`
  and a named `Int` record. Neither decoder looks up text holding whitespace
  or any of `<>,:=` in the `types` table: this holds for every type the
  runtime's `Parser::ty` parses and for the lowerer's bounded-read and
  source-function resolvers. The bounded-read lowerer no longer resolves
  `kind: "Int"`. The lowerer's `Scope::resolve` documents each form's
  outcome. Witnesses: one test per form in each decoder
  (`relation::types::tests`, `edict_read::instructions::tests`).

- The embedded-input scan behind `inputs.paths` walks each component
  crate's module tree: it reads plain `include!` (refusing a non-literal one
  outside `cfg(test)`), scans files reached through `#[path]`, resolves
  `#[path]` inside inline `mod {}` blocks from that module, ignores comments
  and string contents, and skips `#[cfg(test)]` items (but not `test` nested
  in `any(..)`). It rescans a file reached under a second module base and
  resolves `mod` in an `include!`d file beside that file, as rustc does. It refuses an
  include literal holding an escape it does not decode, rather than record
  the wrong path. The 22 test-only
  fixtures it used to list are no longer inputs, so test-only changes no
  longer make `status` report `pending` (flyingrobots/echo#1393).
  `promotion.json` records the new `inputs` digest
  `20e755d49c3faf09aa98e79ed08fbd46d41cff8db6c9d9a3dbef35126089e491` from
  det-gates run 47550394781; the component bytes are unchanged.

- `inputs.paths` lock lines name each package's source
  (`lock <name> <version> <source> <checksum>`), and the list covers every
  xtask source file (`xtask/src/**`) and the external packages the xtask
  binary links, not only the component driver module.
  Before, an edit to another xtask module or a re-resolution to another
  source with the same name and version left `status` at a false `current`
  (flyingrobots/echo#1395). `promotion.json` records the new `inputs` digest
  `f22c90cd…dc906d`, conditional on both exact-byte CI jobs passing.

### Fixed (CI)

- `classify-changes` no longer shallow-fetches the base ref, so a pull
  request branched from an older `main` keeps its merge base
  (flyingrobots/echo#1386).

### Added

- Studies (point-in-time measurements with their commands and raw data) live
  at `docs/topics/<topic>/studies/<study>.md` with YAML frontmatter that names
  the commit, machine, toolchain, reproduce commands, data files, owning spec
  and status. `cargo xtask lint-studies` checks it, and `docs-lint` runs
  it. The footprint-blockers study moved there from `docs/studies/`.
  `scripts/ensure_spdx.sh` now accepts the blank line Prettier puts after
  Markdown frontmatter.

- Witnesses for the attempt-record writer's failure paths on a filesystem
  WAL (C016 "Required outcomes", flyingrobots/echo#1370), in
  `executable_operation_pipeline/bounded_read_attempt_faults.rs`: a failed
  attempt append then a retry takes distinct sequences; an attempt whose
  commit-marker sync failed is unpublished live, its bytes stay on disk,
  and an immediate reopen in the same process recovers it as terminal
  (Table 17a row U, column (iii), now traced for an attempt); a storage
  refusal before either write of a pass holding an attempt and a commit
  records neither unit. A new test-only tamper, `PeerPreparedPatchDigest`,
  shows that a record whose member list matches the unit's replay and
  whose one arm body differs is refused by the replay
  (`a_record_differing_from_its_replay_in_one_arm_body_is_refused`).

- The W9 package (`tests/ambyte-w9-conformance`) derives the reference
  oracle's arguments, budget and atom-read declarations from the exact C006
  invocation bytes Echo admits, instead of a second encoder of the same case
  (flyingrobots/echo#1114). The reader, `oracle_case`, lives in the
  conformance package, so the oracle does not depend on Echo. Witness:
  `reader::one_field_change_reaches_both_runtimes`: each one-field change
  (the expected bytes, the address, `semantic_budget` or `read_aperture`) is
  submitted through Echo's public ingress as a new submission, and the oracle
  receives the changed arguments, budget or declarations. The oracle's
  declaration function reads arguments only, so the harness requires it to
  equal the admitted `read_aperture`. The test runs apart from the parts in
  `scripts/verify-ambyte-w9-conformance.sh`, by exact name.

- WAL recovery re-evaluates every durable tag 10 admission refusal by code
  (C016 Table 71 and Table 72; flyingrobots/echo#1371). A reconstructable
  code must be the first failing check that the writer's own admission
  functions give on the retained invocation and the installation at the
  record's log position. An attested code (7, 8, 9 cause 2, 15) requires
  every reconstructable check before it to pass. Otherwise activation
  refuses the log and leaves the host as it was. Witnesses:
  `admission_refusal_recovery_tests`,
  `recovery_re_evaluates_the_effect_codes`.
- The reader-predicate mutation gate of ruling C016 N4 rule 6
  (flyingrobots/echo#1372). Each predicate of Table 70 that a reader or
  recovery enforces can be switched off in tests, one at a time. For each
  one, a test shows its rejection vector refused for that predicate and
  accepted with only that check removed. V17 waits for flyingrobots/echo#1371.
  The gate's inventory test runs every predicate's vectors.
  Recovery diagnostics change. An aperture stop outside an abort is now
  refused as "V19: ..." (it was "V21: a member's arm is illegal for its
  unit"). Every tag 0 member-kind refusal is now "V20: ..." with its
  own reason (it was "a fixed member records a tag 0 cause" or "an effect
  member records a tag 0 cause other than a key deferral"). Recovery's
  structural check now also refuses a bounded read's key deferral, which only
  the unit replay refused before. Table 70's V20 row is amended to what the
  writer emits (council ruling on flyingrobots/echo#1372). The two grant-binding refusals of a
  capability violation no longer begin with "V8:", and an unpaired code and
  cause, an unknown class 4 cause byte, or a tag 10 cause outside the range
  of a code other than 14 no longer begins with "V1:", "V11:" or "V16:". They are bindings or grammar errors, not predicates.
- `prepare_action_typed_v1` and `TypedPreparationV1`
  (flyingrobots/echo#1372). The writer and recovery share one typed
  preparation, and the public `EchoOperationPreparationV1` is its
  projection. Witnesses show that the writer and recovery get the same
  typed cause for every fixed cause and for each bounded-read disposition.
  A recovery vector that changes only one fixed-evidence identity is
  refused.

- C003 witness 4 through the public tick: after a bounded read commits, a read naming the old parent is `RefusedStale` with no observation, and a `FixedOperation` built on that old parent with corroborated origin evidence and untouched dependencies stays eligible and commits (`intent_on_old_parent_is_stale_after_read_commit`, flyingrobots/echo#1047). The `admitted_but_not_executable_is_o3_not_o2` witness is struck: Table 39 cause O3 described an interim state that ended when preparation began executing the bounded-read kind.

- A committed Action outcome now carries its decision coordinate, as
  obstructed and conflicting outcomes already did
  (flyingrobots/echo#1084; C003 I3). `EchoOperationReceiptV1::decision_coordinate`
  returns the writer head, frontier tick after, global tick, commit identity,
  tick receipt digest and member index of the Tick that committed it, and
  `None` for a receipt no scheduler Action batch decided. The coordinate sits
  beside the receipt: its canonical bytes and digests are unchanged, but
  receipt equality now includes it. WAL recovery restores it, and outcome
  validation refuses a committed coordinate that differs from its Tick's
  correlation or member position. The fixed-only batch goldens now print it.
  Witnesses: `committed_outcome_carries_decision_coordinate`,
  `two_committed_fixed_candidates_have_distinct_member_indexes`,
  `committed_decision_coordinate_survives_wal_recovery` and
  `forged_committed_member_index_is_refused`.

- Tag 10 encodes the three effect admission refusals that recovery can
  prove from retained data (flyingrobots/echo#1389): code 16
  `EffectProfileMetadataMissing`, code 17 `EffectKeysUnavailable` (no cause
  byte), and code 3 cause 3 for `ExecutionUnavailable` with no effect host
  policy, each with flag 1. On a WAL host they are now written and terminal
  instead of quarantined. A `MalformedInvocation` raised after decoding
  stays quarantined. Recovery re-evaluation by code remains
  flyingrobots/echo#1371. Witnesses: `pinned_effect_refusal_vectors_decode`
  and the three tests in `effect_tick_tests/tag10_refusals.rs`.

- The W9 package (`tests/ambyte-w9-conformance`) has a new part,
  `b_below_u_refusal_is_terminal` (flyingrobots/echo#1141). On a filesystem
  WAL, an invocation with budget `B = U - 1` is refused at admission as
  `SemanticBudgetExceeded` (tag 10 code 13). The refusal is terminal
  (`echo_operation_action_admission_refusal_is_terminal_v1`) and nothing
  settles. It stays that way after a further `tick_once`, after a later
  installation of the admission policy and its next pass, and on a host
  reopened from the same WAL, both before and after that host installs the
  package again and runs a pass. The oracle does not check the delegated
  budget, so the case compares the charge rule: the oracle's static bound is
  `U`. Neither runtime changed.

- On a host with a runtime WAL, a static admission refusal of an Action is
  terminal once its record is durable (flyingrobots/echo#1073; C007 M5).
  `warp-core` writes each refusal as a standalone `SubmissionIntake`
  transaction holding one `EOACT004` tag 10 record (new WAL record kind
  `ActionAdmissionRefusalRecorded`, code 34), and publishes it only after the
  commit marker syncs, or after a failed write once the store shows the
  record durable. WAL activation restores each durable refusal as terminal,
  and installing a package later no longer requeues it. The new
  `echo_operation_action_admission_refusal_is_terminal_v1` reports it.
  `budget_admission_v1` and `ExecutionCause` give codes 9 and 3 their typed
  causes; admission order and diagnostics are unchanged. Hosts without a WAL
  keep the quarantine and requeue. Re-evaluation of a recovered refusal by
  code is flyingrobots/echo#1371.

- The seven Acceptance witnesses of flyingrobots/echo#1065, under ruling
  C016 N6-b (units that hold a bounded read): `all_refused_tick_does_not_advance_the_parent`,
  `failed_candidate_does_not_advance_the_parent` (a failed bounded read
  through `tick_once` and through `settle_action_batch_v1`; the mixed-unit
  fixed language-class witness is reassigned to flyingrobots/echo#1373), `successive_refused_attempts_stay_separately_attributable`,
  `fresh_intent_on_the_unchanged_parent_is_still_eligible`,
  `committed_empty_proposal_advances_the_parent`,
  `recovered_host_reproduces_the_refusal_without_a_commit` and
  `empty_candidate_vector_makes_no_commit`. They pass on the behaviour
  #1216 and #1217 delivered; runtime behaviour is unchanged.

- Tests for the last two items of flyingrobots/echo#1078 (ruling C009).
  `each_submission_is_checked_against_its_own_heads_worldline`
  (`tests/bounded_read_invocation/operational_admission.rs`) covers boundary
  vector 4 with two worldlines on one host and one grant that authorizes
  only the first: the same read commits on the first and is
  `ReadApertureUnauthorized` on the second.
  `replacement_after_admission_keeps_the_admitted_grant` (an in-crate host
  test) covers installation case 4. A read admitted under grant A′ keeps
  A′'s canonical bytes and commits after policy B and grant B replace the
  pair. Runtime behaviour is unchanged.

- Internal tests `semantic_meter_overflow_is_charge_overflow`
  (`bounded_read_tick_tests.rs`) and
  `step_counter_overflow_is_void_not_charge_overflow`
  (`bounded_read_evaluator/tests.rs`) pin C007 Tables 45 and 46
  (flyingrobots/echo#1136). A completed run whose `ambyte-tariff/2` charge
  overflows `u64` is `Violated(ChargeOverflow)`. An overflow of the internal
  step counter is reported as the step limit and stays void, never
  `ChargeOverflow`. Runtime behaviour is unchanged.

- Internal tests `charge_above_u_is_a_violation` and
  `charge_equal_to_u_is_not_a_violation` (`bounded_read_tick_tests.rs`) pin
  spec F5 at the completed-run check (flyingrobots/echo#1083). A bound one
  below the true charge of 13 gives `ChargeExceedsBound { charge: 13,
bound: 12 }`, and a bound equal to the charge commits. The test-only
  `with_semantic_bound_for_test` reaches a bound that installation never
  admits. Runtime behaviour is unchanged.

- `docs/architecture/one-admission-path.md` (B9) records how W9 constructs
  its low-`U` negative: the owner chose option 3 of flyingrobots/echo#1085,
  a labelled mutation run kept apart from the ordinary conformance run,
  which still rejects unequal independently computed bounds. The section
  says what the mutation run proves and what it does not.

- Runtime installation in `warp-core` refuses an authored-effect program
  whose `max_allocated_bytes` is below its static allocation bound, with
  `EffectProgramRefusal::AllocationBelowBound { configured, bound }`
  (`effect-program.allocation-below-bound`) and the lowerer's and the
  verifier's message (flyingrobots/echo#1325). It computes the bound with
  `echo_edict_pure::core_cost::allocation_bound` after the lowering-relation
  check, keeping the catalog's identity admission and the package's
  graph-read declaration as inputs. Jim's effect-bound ReplaceRange is
  refused one byte below 139,937,630 bytes and admitted at it, and on every
  retained-corpus package both judges accept the runtime refuses and admits
  at the verifier's bound. A program the shared judgment refuses outright,
  such as one whose Core evaluation budget it cannot meet, is still admitted
  and metered at run time, as before.

- `echo_edict_pure::core_cost::allocation_bound` returns the static
  allocation bound in bytes of a certified effect intent from the inputs
  `instruction_relation::check` takes, plus the graph-read declaration and
  whether the catalog admits identity contracts (flyingrobots/echo#1331). The verifier's source-function and core-cost
  judgment moved into `echo-edict-pure` as `core_cost` unchanged, so the
  verifier and runtime installation (flyingrobots/echo#1325) compute
  one figure; the lowerer keeps its own copy. A test holds the shared bound
  equal to the verifier's judged bound on every accepted retained-corpus
  package and pins Jim's effect-bound ReplaceRange at 139,937,630 bytes: a
  branch arm's statement result costs no cell (ruling on
  flyingrobots/echo#1326).

- The lowerer keeps its own static allocation bound, and a unit test holds
  it equal to `core_cost::allocation_bound` on every retained-corpus program
  it accepts and on ReplaceRange (flyingrobots/echo#1332).

- The lowerer and verifier refuse an effect arm whose payload does not match
  its obstruction's `payloadSchema` in the lawpack exports: a renamed,
  missing or extra field, or a field whose type the schema does not accept
  (flyingrobots/echo#1327). The check is in the shared judgment in
  `echo-edict-pure`, so both refuse when recording or checking the typing
  certificate, and so does Echo's runtime installation, which runs it too. A
  bare arm stays admitted against any schema, as the compiler admits it
  (ambyte-lang/ambyte#450). `link-arm-payload` is still admitted at the
  same bound.
  One promotion carries this change with flyingrobots/echo#1331 and #1332
  (flyingrobots/echo#1335): components from det-gates run 47412999629,
  built at `03a0c744` (G4 candidates byte-equal): lowerer `4559a84f…`
  (1,348,648 bytes), verifier `6be2887f…` (1,271,276 bytes); package digest
  `ba3937dc…`, manifest `a3872fde…`.

- The ReplaceRange bound cross-check fixture now holds the sources of Jedit
  `5c0214a`, which closed flyingrobots/jim-editor#473 (every schedule row named in
  order; `decodeBuffer` refuses a `bufferKey` over 4,096 bytes)
  (flyingrobots/echo#1355). Echo's static bound for them is 62,448,675 steps /
  140,027,481 bytes, under the v1 ceilings; Ambyte `1f46a521` admits exactly
  that and refuses one step or byte less, and Echo's lowerer names the same
  byte bound. No component changes.

- A host-contract cross-check pins compiler bound = Echo bound for Jim's
  ReplaceRange (flyingrobots/echo#1334, ruling on flyingrobots/echo#1326).
  `scripts/replace-range-bound-crosscheck.sh` builds the retained source
  (`crates/warp-core/tests/fixtures/replace-range-bound-crosscheck`) with the
  pinned compiler. At 62,392,116 steps / 139,937,630 bytes the compiler
  admits it and Echo's lowerer and verifier accept it. One step or one byte
  less, the compiler refuses with exactly those figures. A configuration one
  byte below makes Echo's lowerer name its static allocation bound,
  139,937,630. The witness compiler moves to Ambyte `1f46a521`
  (ambyte-lang/ambyte#455), which stopped charging a branch arm's `null`
  block result; `4805882c` needed 62,392,118 / 139,937,694.
  The script refuses a work directory that is not empty, so a stale build or
  provider copy can't stand in for the current run
  (`scripts/tests/replace_range_bound_crosscheck_test.sh`, run by the host
  contract before the cross-check). Each case compares the build's terminal
  result exactly, so a bound that only contains 139,937,630 as a prefix no
  longer passes. A relative compiler path works, and a failed input copy
  stops the case.

- An effect Tick proof for a payload-carrying failing `require`
  (flyingrobots/echo#1321). Ambyte `4805882c` builds `link` with
  `require n < 9u64 else fx.Traced({ at: n, k: 3u64 })` after its edge
  write, and the same program with the payload-free `fx.SourceMissing`, each
  under both cost schedules (`edict-effect-require-payload`,
  `edict-effect-require-reason`, and their `-shared` twins). The compiler
  carries 2,741 and 2,728. On 0 to 4 source edges, one real `tick_once`
  refuses each run with its authored reason and an obstruction receipt
  entry. The receipt carries the frame's exact `ambyte-tariff/3` charge,
  which is never above the carried bound on 0 to 5 edges (at most 2,506). The charges are pinned and equal on both schedules. The payload adds exactly its
  static price, 13. The charge does not equal the bound: the constant bound
  prices the read at its maximum, while a run reads the edges that exist,
  and five edges refuse at the read first. `effect_step_publication` expects
  the profile refusal for a shared-read program that requires no intrinsic.

- The C010 predecessor control in `xtask --example effect_v2_admission`
  takes `--expect-refusal KIND:FAILURE@FIELD[#ROLE][,...]` and passes only
  when the predecessor refuses with that diagnostic kind and exactly those
  validation failures; it is required with `--old-provider`. The arm-payload
  control expects `InvalidProviderInvocation` with `ArtifactSchemaMismatch` on
  `core.artifact` and on `semantic_inputs.artifact.artifact` for
  `06-target-ir`, so a predecessor refused for an unrelated reason no longer
  passes (flyingrobots/echo#1322). The witness script now runs the example's
  unit tests.
- The provider verifier refuses an authored effect package whose program
  `max_allocated_bytes` is below the program's verified static allocation
  bound, with `EffectPackageRefusal::AllocationBelowBound` naming both values
  in the lowerer's message (flyingrobots/echo#1319). A package built outside
  the lowerer below its bound is no longer verified. The verifier and the
  lowerer agree on the effect-bound ReplaceRange bound, 139,937,630 bytes.
  Runtime admission still does not compare the two (no static byte bound is
  computed at installation); that is tracked separately.
  Verifier component promoted from det-gates run 47365480532, built at
  `26298404` (G4 candidates byte-equal): verifier `2e14dd12…` (1,281,781
  bytes); the lowerer is unchanged (`343a1282…`); package digest
  `35bed8f5…`, manifest `de69ab29…`.

- Effect failure arms that build obstruction payloads (flyingrobots/echo#1312).
  Echo adopts Ambyte's `arm-payloads-v1` contract pack (Ambyte
  `4805882c`, ambyte-lang/ambyte#453; CDDL `642f6cde…`, manifest
  `0e7fa6b1…`, a 117,634-byte manifest ceiling), whose Core and Target IR
  `obstruction-arm` admits `payload`; `effect-bound-v1` becomes a rejection
  fixture and the generated provider schema, publication and package are
  regenerated. The lowerer and verifier admit an arm's nonempty `payload`,
  type its fields with the arm binder available, and charge the costliest
  arm's build and encoding; the shared `ambyte-tariff/3` bound adds the
  costliest arm's payload fields after the effect's event, as the compiler
  does. `link` with paid arms is judged at exactly the compiler's minimum,
  (257, 8,836), and its `effectBound` is Echo's. On a failed read or graph
  read, `warp-core` binds the arm binder to the effect's input, builds the
  payload and reports it instead of the empty record, on both schedules, and
  charges its fields (envelope no event): a missing source charges 1,621 + 13.
  An arm key the runtime does not execute, or an empty payload, is refused.
  The public compiler witness moves to Ambyte `4805882c`, its predecessor
  provider to Echo `fad3e7cf`, and its control to `link-arm-payload-source`.
  The bounded-read route still refuses an arm with a payload.
  Components promoted from det-gates run 47318641837, built at `5e0ca7fe`
  (G4 candidates byte-equal): lowerer `343a1282…` (1,352,151 bytes),
  verifier `be5c74ca…` (1,276,912 bytes); package digest `2f586087…`,
  manifest `8b751798…`. Arm payloads are charged by the same function as
  #1311's reason payloads.
  After a failure, a later independent read that fails charges the payload
  fields of the arm it selects in the charge-only continuation as well (#1320
  review). Checking arm payloads against the obstruction's `payloadSchema` is
  flyingrobots/echo#1327.

- The provider lowerer refuses an authored-effect configuration whose
  `maxAllocatedBytes` is below the program's verified static allocation
  bound, with `EffectPublicationError::AllocationBelowBound` naming both
  values (flyingrobots/echo#1313). The effect-bound ReplaceRange request,
  sent with 16 MiB against a 139,937,630-byte bound, is now refused; the
  ReplaceRange test requests are lowered at the 256 MiB ceiling, and
  warp-core's retained revised ReplaceRange package is regenerated. A
  zero allocation declaration is no longer accepted for a program that
  allocates.
  Lowerer component promoted from det-gates run 47304262578, built at
  `a12ef5cc` (G4 candidates byte-equal): lowerer `e9beb808…` (1,346,175
  bytes); the verifier is unchanged (`ac5ff0e1…`); package digest
  `768eec5a…`, manifest `24779a1c…`.

- The downstream consumer `tests/public-effect-host-consumer/`, built with
  `trusted_runtime` only, commits the compiler-built `link` package
  (`edict-effect-link-keys`) through one real `tick_once` and reads its
  `Applied` receipt entry, and a fresh host recovers it from a filesystem
  WAL without applying it twice (flyingrobots/echo#1315). No public surface
  was missing. The missing-profile refusal stays on the older package.

- The compiler-built `link` package with its profile
  (`crates/warp-core/tests/fixtures/edict-effect-link-keys`,
  flyingrobots/echo#1260). Ambyte `bdf320bb` wrote `effectBound` and
  `effectKeys`, and Echo's lowerer wrote `effect_profile` and
  `key_declaration`; CI rebuilds the bytes with `--check`. The effect Tick
  tests install it in place of the hand-added profile where it fits.
  The hand-added profile stays for the staged-then-failed program, the
  tampered bound and carriage tests, and the mixed WAL test that needs a
  whole-warp write key. A new
  test commits it through a real `tick_once`, reads its `Applied` receipt
  entry, and recovers it from the WAL without applying it twice.

- Tests that Echo's installation check of a typing certificate is linear
  (flyingrobots/echo#1239): a program twice as wide adds exactly twice the
  check work, and a chain of named records whose full expansion doubles at
  each link adds check work linear in its length. `instruction_relation::Checked`
  reports `declared_nodes`, the node budget spent reading declared type names,
  so re-expanding named types at installation fails the chain test.
  Components promoted from det-gates run 47286914297 at `223d226c` (G4
  candidates byte-equal): lowerer `54939f92...` (1,332,581 bytes), verifier
  `2e51bf49...` (1,257,339 bytes); provider package `9b143d0e...`.
- `echo-edict-pure` prices the pure part of a program under `ambyte-tariff/3`
  (`static_bound`, flyingrobots/echo#1298): a port of the compiler's
  `effectBound` expression rules (Ambyte `effect_bound.rs` at `bdf320bb`)
  over Echo's model. A helper body is priced once at its parameters' maxima,
  a fold per round, a branch or `match` at its costliest arm, any other call
  as one event over its operands and result. A value with no static maximum,
  an unknown or recursive helper, and overflow are refused, never priced as
  zero. Nothing calls it yet: the certificate-driven reads and loops
  (flyingrobots/echo#1299) and the agreement check (flyingrobots/echo#1296)
  follow.
- The provider lowerer refuses a carried `effectBound` that Echo's shared
  calculation disagrees with, or cannot price, as `effect-program.effect-bound`
  (flyingrobots/echo#1296). `echo-edict-pure`'s `certified_bound` checks the
  typing certificate, builds the effect intent from the Core intent and prices
  it; `effect_bound_units` exposes the result. It agrees with the compiler on
  the effect-bound ReplaceRange (`U = 50,516,401,070`) and `link`
  (`U = 2,674`).
- `echo-edict-pure` prices an effect intent (`effect_bound`,
  flyingrobots/echo#1299): a minimal effect-intent shape (`EffectIntent`,
  `EffectNode`, `EffectBlock`) priced as the compiler's `Meter::{block, node}`
  prices it: a read at its maximum, a write at the value it stores, a loop at
  its bound, `require` and attempts as guard events, a branch at its
  costliest arm. It takes the certificate's `rounds` for the intent body
  (`Recorder::certified_rounds`) and refuses a model whose loop and fold
  bounds are not exactly those, in the judgment's order. An external action and input constraints are
  refused.

- `schemas/edict-provider/components/v1/promotion.json` records every
  promoted provider-component digest and the G4 run that built the bytes;
  xtask's approved identities and the `echo-wesley-gen` package goldens read
  it (flyingrobots/echo#1337, stage 1 of #1336).
  `cargo xtask provider-components regenerate --candidates <dir>
(--write|--check)` is the one command that writes the component bytes, the
  provider package and the record. `cargo xtask provider-components inputs
(--write|--check)` generates `inputs.paths`, the components' build inputs,
  from their `cargo metadata` closure; a test fails when it is stale. CI
  checks are otherwise unchanged.
- `cargo xtask provider-components status [--rev R]` and
  `scripts/component-promotion-status.sh [R]` print `current` or `pending`:
  whether `promotion.json`'s new `inputs` digest equals the commit's input
  projection, read from git trees under its own `inputs.paths`
  (flyingrobots/echo#1338, stage 2 of #1336). `regenerate --write` records
  that digest only after the G4 hash files match the candidates and the G4
  source commit has `HEAD`'s projection.

### Changed

- Maintained docs name the renamed repositories (`flyingrobots/jim-editor`,
  `ambyte-lang/ambyte`, `flyingrobots/jim-warpspace`) and call the language and
  compiler Ambyte; format identifiers and recorded evidence keep their old names
  (#1362).
- The graph-read witness installs the Ambyte compiler from
  `ambyte-lang/ambyte` (moved from `flyingrobots/amblicit`, flyingrobots/jim-warpspace#31),
  and topic links name the new compiler and editor repositories. Pinned test
  crates and contract descriptors keep the URL their recorded evidence binds.

- CI runs the "Tests (warp-core)" steps as six parallel matrix parts grouped
  by feature set, and builds them with line-table debug info only
  (flyingrobots/echo#1346). Every step keeps its exact command and feature
  set; "Tests (warp-core)" is now an aggregate check that passes only when
  every part passes.

- CI runs the Edict provider host contract as three parallel jobs
  (flyingrobots/echo#1345): host tests, components with package tests and the
  core-cost corpus, and the pinned compiler witnesses. Each has its own
  rust-cache key, and the witness job caches the installed compiler under its
  revision. The required check "Edict provider host contract (Rust 1.96)" now
  passes only when all three pass. `scripts/verify-edict-provider-host-v1.sh`
  takes an optional phase (`host`, `package`, `witness`; default all) and
  prints each step's time.

- Echo's runtime charges a failing `require` or `attempt` reason payload
  under `ambyte-tariff/3` on both executors (flyingrobots/echo#1311), by the
  payload rule of Ambyte `a448baf2`'s tariff decision and Echo's static bound:
  each payload field is charged (a `3u64` field adds 13, the payload share of
  that rule's 67-unit cross-check) and the reason
  envelope is no event, so an empty payload still costs 0, as the static
  bound prices it. Before, the runtime evaluated the payload but dropped its
  charge.

- `echo-edict-pure`'s `effect_bound` prices a failing guard's payload as the
  Ambyte compiler does since `a448baf2` (ambyte-lang/ambyte#447,
  flyingrobots/echo#1307): a `require` adds its reason's payload fields after
  its predicate and guard, and an attempt its costliest failure arm's payload
  after its call and guard. A fold inside a payload is certified in the
  judgment's order and priced at its rounds, no longer refused. A list
  literal's item shape starts from its first element, so
  `core.list.at([{x: 1u8}], 0u64).x` prices (52) instead of failing as
  unsized. `link` stays 2,674 and Jim's `ReplaceRange` is unchanged.
- Recording a typing certificate types each declared Core name once
  (flyingrobots/echo#1305): `certify_spending` reads declared names against
  those already typed, and the recorder interns a shared record part once.
  A doubling record chain of depth 32 is certified and checked, in either
  name order; certificate bytes are unchanged. Recording refuses a declared
  type nested past `MAX_DEPTH` + 1 levels in either order, so it never
  certifies a chain the checker would reject.
- Provider components promoted from det-gates run 47298267533, built at
  `caa5a4b3` (#1309 with main merged; G4 candidates byte-equal): lowerer
  `516e98f5…` (1,342,054 bytes), verifier `ac5ff0e1…` (1,268,469 bytes);
  package digest `282e1b7f…`, manifest `f73a5d19…`.
- Installation recomputes an effect package's bound `U` (ruling C022 rule 2,
  flyingrobots/echo#1262). In the same pass as the typing-certificate check,
  `warp-core` prices the certified program with `echo-edict-pure`'s
  `ambyte-tariff/3` calculation (`certified_bound::checked_bound`, which
  takes the checked certificate instead of checking it again) and refuses an
  `effect_profile` bound that differs, or a program it cannot price, as
  `effect-program.bound-mismatch`. The scalar maximum `B` is then compared
  with a recomputed `U`. Recovery re-runs this admission, so a retained
  installation with a wrong bound no longer recovers: reopening a runtime WAL
  that holds one fails as a whole, it is not skipped. Every package the
  provider lowerer built since flyingrobots/echo#1300 carries the shared
  calculation's `U`, and no production path persists an effect installation
  yet; a WAL written by tests or by hand with an arbitrary `U` must be
  rewritten. Rolling back to a binary from before flyingrobots/echo#1297
  still refuses a retained policy that carries `B`. Test fixtures that
  carried an arbitrary `U` now carry the computed one (`link` 2,674, the
  staged-then-failed program 2,615). Lowerer promoted from det-gates run
  47290543906 at `54d2bbf4` (G4 candidates byte-equal): `188c891a...`
  (1,332,563 bytes); the verifier's bytes are unchanged (`2e51bf49...`);
  provider package `7a854d7a...`.
- An effect program that its typing certificate accepts is no longer refused
  or faulted by the old 65,536-node limits (flyingrobots/echo#1243).
  Preparation, the helper-height walk, the check's reading of declared names
  and the shared-read scratch bound now use `CERTIFIED_WORK` (2,097,152), the
  budget the certificate is recorded and checked under. Before, a list
  literal of 65,537 local reads was certified and then refused at
  installation, or faulted at evaluation with `HostAllocationFailed`. The
  other 65,536 limits are kept with a stated reason, and each reachable one
  has a boundary test (`docs/architecture/one-admission-path-decisions.md`).
- Provider components promoted from det-gates run 47264568639, built at
  `165c816f` (#1294 with main merged; G4 candidates byte-equal): lowerer
  `ce094b9b…` (1,203,882 bytes), verifier `a8280c7e…` (1,257,371 bytes);
  package digest `028dd4be…`, manifest `f1ff8759…`.
- Provider components promoted from det-gates run 47272435006, built at
  `c84702f1` (#1300 with #1301, #1302 and main merged; G4 candidates
  byte-equal): lowerer `e5ce3559…` (1,332,552 bytes), verifier `deb8e1f9…`
  (1,257,339 bytes); package digest `0b22bf4f…`, manifest `03f515e2…`.
- The package admission policy can carry the scalar effect maximum `B`
  (`with_maximum_effect_units`, ruling C022 rule 2, flyingrobots/echo#1295).
  Installation refuses an effect package whose `effect_profile` bound is
  above it as `effect-program.bound-above-maximum`. `B` is in the policy
  identity, retained and recovered; a policy without it behaves as before.
- Echo admits Ambyte's `effect-bound-v1` provider contract pack (Ambyte
  `11dcb097`, ambyte-lang/ambyte#440; flyingrobots/echo#1277): CDDL
  `9609bac2…`, manifest `88af3d9d…`, a 116,932-byte manifest ceiling.
  It adds optional `keyTemplates` on a lawpack adapter effect and optional
  `effectBound` and `effectKeys` on a Target IR intent. `catalog-v3-only-v1`
  becomes a rejection fixture. The generated provider schema, publication and
  package are regenerated from it, so a ReplaceRange request whose adapter
  declares key templates no longer fails request validation with
  `ArtifactSchemaMismatch`.
- The C022 carriage is read from the Target IR intent, where the compiler
  writes it, not from the Core intent, whose schema does not admit it. The
  provider lowerer and verifier, the shared effect typing judgment and
  `warp-core` all move; a Core intent that carries either field is refused.
  The ReplaceRange package built from the compiler's request now carries
  `effect_profile` (`ambyte-tariff/3`, 50,516,401,070 units) and
  `key_declaration`.
- Provider components promoted from det-gates run 47258164962, built at
  `52566849` with main merged (G4 candidates byte-equal): lowerer
  `c9f65730…` (1,203,882 bytes), verifier `4ca7cec7…` (1,257,371 bytes);
  package digest `1d13e7e3…`, manifest `dac61ef6…`. The lowerer binds the
  regenerated provider schema digest, so every package it writes gets a new
  identity, including packages without the carriage, whose content is
  unchanged. Downstream pins of the old provider digest need a rebuild.
- The public compiler witness keeps Ambyte `bdf320bb`. Its predecessor
  control is `link` with adapter key templates, which the provider at
  `a72e77d0` (main at #1272, `catalog-v3-only-v1`) refuses at request
  validation.
- An authored effect program may declare up to 256 MiB (268,435,456 bytes) of
  cumulative logical allocation and run a frame of up to 2^29 steps, the
  ceilings ruled on flyingrobots/echo#1123 (flyingrobots/echo#1275, part of
  flyingrobots/echo#1013). The provider configuration schema
  (`maxAllocatedBytes`), the lowerer, the verifier, runtime package
  preparation, the range-read session and the effect frame all apply them,
  as the named constants `EFFECT_ALLOCATION_CEILING_V1` and
  `EFFECT_STEP_CEILING_V1`. They used to stop at 16 MiB and 1,048,576 steps.
  One stored or read value stays capped at 16 MiB. Exhaustion is still a
  deterministic budget refusal. The provider package is regenerated, and the
  lowerer and verifier components are promoted together with the
  `effect-bound-v1` pack (flyingrobots/echo#1277) in one round.
- The typing certificate records every expression node (flyingrobots/echo#1284).
  A helper result typed by its declared type (`orderedRecord`) and a `fail`
  arm now each open a record; before, `helper:app.pair` in
  `ordered-record-z-first` had an empty node table and the check could not
  demand it. Certifying resolves the declared Core types under the caller's
  recording limit, not the runtime's 65,536-node budget, so five unused
  ten-field records nested over each other certify under 2,097,152.
- A typing certificate whose type table nests deeper than any judgment can
  produce (130 levels) is refused as an invalid artifact before its types are
  built. A chain of 50,000 `option` entries used to build, then overflow the
  stack when dropped, aborting the host at installation.
- An effect frame whose charge-only continuation (tariff/3, after a failed
  read) passes the allocation ceiling now refuses with
  `AllocationBudgetExceeded`, not `StepBudgetExceeded`, under both the
  copying and the shared-read executors (flyingrobots/echo#1285). A
  continuation past the step ceiling still reports steps, and steps win when
  both are passed. Component bytes are unchanged.
- The public compiler witness in `scripts/verify-edict-provider-host-v1.sh`
  pins Ambyte `bdf320bb` (ambyte-lang/ambyte#444), which reads
  application artifacts up to 4 MiB (amblicit#442). The pinned compiler at
  `9f6781a6` refused the certificate-carrying lowerer and verifier with
  `ApplicationArtifactTooLarge`. Component bytes are unchanged.
- Under the shared-read schedule `edict.core-cost/v2`, `len` and `at` on bytes
  charge their byte operand one cell, not its bytes (ambyte-lang/ambyte#423).
  The runtime meter, the provider lowerer and the provider verifier all apply
  this rule. `len` costs 129 call steps and `at` 194, each plus the integer it
  builds, whatever the operand's length. They used to cost about 4,500 steps
  each on a 4,352-byte atom. The cost corpus is regenerated with the matching
  compiler and gains `atom-reads`. The `payload-loop-bytes` minimum falls
  from (1134, 3608) to (1086, 3608).
- Under the same schedule, `slice` charges its byte operand one cell and its
  result in full, and a comparison is charged its shorter operand's full
  size instead of its longer one's (ambyte-lang/ambyte#430). The corpus
  gains `atom-slices`, and the `slice-proven` minimum falls from 809 to 745
  steps.

### Added

- A test shows that a failed effect's kept observation (flyingrobots/echo#1290)
  survives WAL recovery (flyingrobots/echo#1292). The compiler-built
  `stageThenRead` program fails beside a committing peer on a filesystem WAL.
  A fresh host recovers the refusal with its read digest, staged-proposal
  digest and staged count. A record whose observation differs is refused.
  The test passed on its first run: the re-evaluation and whole-outcome
  comparison of #1279 already cover it.

- A host with a runtime WAL now admits and records authored-effect Actions
  (flyingrobots/echo#1227). The WAL refusal of #1267 is lifted. A fresh host
  reopening the WAL re-derives each recorded effect outcome at its parent, and
  refuses a record whose arm, digests, observation or charge differ. It
  recovers the committed state without applying it twice. A committed effect's
  `EOACT004` tag 11 arm now also carries the digest of the evaluation's
  observation (#1266 review, deferred item). Tag 11 and the pending tag 130
  also carry the effect's admission evidence (policy id, maximum budget,
  admission id), and recovery re-admits the effect against it, as for a fixed
  obstruction (#1279 Baker Street F-6). A committed or terminal effect's
  admission is also bound to its ticket, which is anchored to the ticketed
  ingress, so its recorded grant, policy or budget cannot be rewritten. A
  pending tag 130 member has no ticket, as a fixed tag 129 member has none:
  its evidence is checked only for self-consistency, and it never decides a
  result.
  This changes the record format; no WAL holding effect records existed
  before. Tests cover a torn tail inside the deciding Tick and on-disk byte
  forgeries of an effect record.
  Recovery also reopens the mixed units the writer produces (#1279 review): a
  fixed Action blocked by an effect, an effect unit aborted by a fixed
  violator, a key-deferred effect (tag 0, cause 4) in an abort, and an effect
  refused in a unit that made no commit and did not abort, whose arm and
  charge are re-derived. It refuses a stale effect whose recorded charge is
  not zero units at the invocation's tariff, and a violated effect rewritten
  as a pending tag 130 peer.
  Recovery needs the package each recorded effect names, as installed by the
  log. It copies the parent state once per recovered effect (follow-up
  flyingrobots/echo#1280).
  Recovery now replays each attempt record's unit as a whole, in the writer's
  order and with the writer's functions (flyingrobots/echo#1289): re-admission,
  the basis comparison, `plan_v1` over the whole unit, evaluation of exactly the
  selected effects, then `settle_action_batch_v1`. It refuses any record whose
  canonical encoding differs from the replay's, which replaces the per-member
  selection checks. It refuses a fixed obstruction rewritten as a key deferral,
  a deferred effect rewritten as evaluated or as a pending peer, and an attempt
  whose package was installed at or after it. A stale effect refusal whose
  claimed basis names no real state now reopens; it used to make the WAL
  unreopenable.

- A failed effect program keeps Table 11's whole observation (flyingrobots/echo#1290). Its `EvaluationRefused` outcome carries `EchoOperationEffectFailedObservationV1`, which holds the read-footprint digest, the digest of the intents it staged before failing, and their count. `EOACT004` sub-tag 3 records the observation after a presence byte, only at the evaluation stage. `EffectEvaluationFrame::failed_staging` exposes the staged intents. They are never published.

- A compiler-built effect program, `stageThenRead`, that stages an edge write
  and then fails its read (flyingrobots/echo#1283). Ambyte `bdf320bb` built it
  through the checked provider package, and CI rebuilds it. A real
  `tick_once` settles it beside a committing `link` peer: the failure is
  terminal as `EvaluationRefused` with the authored `SourceMissing`, it
  carries the frame's charge and an obstruction receipt entry, and its staged
  edge is not published. The outcome keeps the charge only, not the rest of
  Table 11's observation (reads and staged proposal).

- Tests witness each failure row of the effect profile in an Action batch
  (flyingrobots/echo#1251): a language failure, a non-violating derivation
  refusal, an oversized patch (M1, terminal `BudgetExceeded`, with the
  exact-fit boundary), a non-fitting patch (M2, pending with no entry), a
  footprint outside the declared keys, a duplicate ingress, a duplicate
  effect and a fixed-then-effect conflict (key deferrals). Each refusing row
  checks that nothing of the refused member is published. A fixed-seed fuzz
  settles 65 arrival orders of a mixed nine-member batch and requires the
  same state root, receipt, outcomes and pending set as ingress order. Through
  a real `tick_once`, four interfering link effects submitted in all 24 orders
  give the same state root, one commit and three pending key deferrals (an
  end-to-end witness: the head inbox orders by ingress before the Tick).
- The provider verifier checks the typing certificate (ruling C020,
  flyingrobots/echo#1242). When an authored effect package's program carries
  `typing_certificate`, `verify_effect_package` checks it with the shared
  judgment the lowerer records it with
  (`echo_edict_pure::instruction_relation::check_certificate`), under the
  same step signatures and work limit, and refuses a wrong certificate with
  `effect-program.typing-certificate`. A certificate that is not bytes is an
  `InvalidEnvelope`. A package without one keeps its verdict (C020 T7). The
  verifier component's expected package carries the submitted certificate
  only after that check accepts it. The verifier's bytes change, so the
  verifier component must be promoted again.

- The provider lowerer emits a typing certificate, `typing_certificate`,
  beside `compiled_program` in the authored-effect program envelope (ruling
  C020, flyingrobots/echo#1240). The shared judgment in `echo-edict-pure`
  records it while it judges (`instruction_relation::certify`): each
  expression and predicate node's interned type, the fact, branch predicate
  or carried ceiling that discharged each of its proof obligations, and each
  loop's and fold's round bound (C022). The package id covers the certificate.
  Echo's admission accepts the field and ignores it until flyingrobots/echo#1241
  checks it. Layout v1 also names a signed path fact (source 3) behind a
  byte lookup or a list or option operation, records the proven ceiling of
  each unsigned operand of `+`, `min` and `max` on its node, and records each
  `let`'s carried ceiling on its body (flyingrobots/echo#1241), so the linear
  check needs no search. The revised ReplaceRange's certificate is 100,471 bytes, against a
  Core artifact of 598,007 bytes. The lowerer's bytes change, so the lowerer
  component must be promoted again. The retained current-effect-publication
  controls are regenerated. The lowerer now refuses a program that the shared
  judgment refuses (`effect-program.typing-certificate`).

- The effect evaluator now reports an `ambyte-tariff/3` charge beside its step
  meter (flyingrobots/echo#1263): `EffectEvaluationFrameV1::tariff_charge`.
  Each authored source event costs `5 + t` for the `t` logical bytes it touches
  (the operands and result it uses). A local reference or a key that only
  locates a slot is not counted. A read that delivers nothing costs 5, and a
  fold costs 5 for each round it enters. After a read fails, the events that do
  not depend on it are still charged, as the specified semantics run them. The
  basis and the input constraints are admission checks and are not charged. For
  `link`, the charges equal the Ambyte oracle's: 2,247 with one edge, 2,418
  with no edges and 1,621 with a missing source. The step meter still enforces
  the frame's ceilings.
    - An integer is its type's width (Table 1): a local is sized by the static
      type its Target IR `ref` carries (`Expr::Local` keeps it as a
      `StaticType`, which never affects structural equality), a field by its
      record field's type, an integer literal by its width, integer arithmetic
      by its width. A constructed record, list, variant or option is the sum
      of its operands. A call's result is sized by its helper's declared
      type, a fold's by its state type, an option's `unwrap` or `default` by
      its item type, and a `match` by what its taken arm produced. Untyped
      values still count an integer as 8.
    - A failed `core.integer.add` or `subtract` charges `5 +` its two
      operands at their width, as the oracle charges a failed arithmetic
      event.
    - A `match` selection costs `5 +` its active payload's size (a variant's
      labels are a tag and never count); `Not` costs 7; `All`/`Any` cost
      `5 + k + 1` for the `k` items evaluated before the short-circuit.
    - A statement branch charges its selection (6) and a loop 5 per entered
      round. After a failed read, independent later atom reads are performed
      through a read whose access and footprint the frame does not keep, and
      are charged what they deliver (5 if they fail, making their dependents inactive);
      independent branches and loops are charged as they run. Independent
      outgoing-edge and closure reads are performed the same way; only a graph read that would end the
      frame (a footprint-law or budget refusal) ends that walk. The walk's
      atom read refuses what the recording typed atom read refuses (a warp no
      permitted portal reaches, a node, portal or atom type the footprint law
      does not grant, a node outside the aperture or a schema violation) and
      stops there.
      A read that fails inside a branch or loop also charges the loop's
      remaining rounds, the enclosing blocks' independent rest and the result.
      The walk's reads are the recording reads, performed on a copy of the
      read session, so they count toward the footprint law's `max_reads` and
      the session's read budget as the run's own reads do.
      After a failed read, a `match` whose scrutinee depends on it selects
      nothing (0), and one whose taken arm depends on it charges only its
      selection. A guard that is false, or depends on the failure, blocks the
      rest of its block and the block's result, as the oracle gates a
      region's steps on its guards.
    - A guard (`require`) costs `5 + 1` beyond its condition, as the oracle
      charges it. The terminal reason a failed `require` or `attempt` ends
      with is not an event, and its payload is not charged.
    - A call costs its 5 when it starts, so it keeps it when its helper body
      fails.
    - An absent `checked*` result has size 0, so its event costs `5 +` its two
      operands, as the oracle charges arithmetic that delivers nothing.
    - The charge-only walk runs under the frame's step and allocation
      ceilings, from zero usage, and shares the evaluation's one scan
      allowance. A walk that crosses a ceiling refuses the frame as over
      budget.
    - The shared-read schedule meters tariff/3 with the same events and gives
      the copying schedule's charge.
    - An effect receipt's `{tariff, units}` is final: `units` is the frame's
      tariff/3 charge, `tariff` the admitted `ambyte-tariff/3`. A charge that
      overflows `u64` refuses the effect as over budget with units `u64::MAX`.
      Receipts and golden digests that include `units` change.

- An effect Action whose claimed basis is not the frozen parent is refused
  `RefusedStale` before selection; a refused effect's reservation is a valid
  receipt blocker; a fixed operation blocked by it in a no-commit unit stays
  pending; and a host allocation failure during effect evaluation fails the
  Tick instead of refusing the effect (flyingrobots/echo#1258, review of #1266).
  New public variants: `EchoOperationEffectArmV1::RefusedStale` and
  `EchoOperationCommitErrorV1::EffectHostAllocationFailed`. A retained receipt
  now accepts a `Rejected(ExecutableOperationObstruction)` entry as a blocker.
- Effect Actions commit through the scheduler Tick (flyingrobots/echo#1258,
  second step). Settlement receives every effect, reruns the one selection
  plan over the whole unit, and commits a derived patch that passes C019
  coverage and C021 capacity into the composite patch. New public outcome
  `EchoOperationActionOutcomeV1::Effect` (`EchoOperationEffectResultV1`) with
  typed evaluation and derivation refusals, `PackageChanged` and a
  provisional `{tariff, units}` charge (final reading with #1263), recorded
  as `EOACT004` tag 11. An effect's invariant violation aborts its unit
  (C021 rule 7; pending tag 130; tag 0 cause 4 is now legal). A package that
  changed since admission refuses only its effect. A host with a runtime WAL
  refuses effect Actions until #1227. Fixed-only receipts are unchanged.
- Effect Actions reach the Tick's selection pass (flyingrobots/echo#1258,
  first of two steps). Admission no longer refuses a profiled effect as
  `ExecutionUnavailable`; it refuses one whose installed admission policy has
  no effect host policy (ruling C023 rule 3). One pure selection function
  (`plan_v1`) decides fixed operations and effects in ingress order; the
  coordinator runs it, evaluates only the selected effects on the frozen
  parent and settles them against the patch-operation capacity the accepted
  fixed operations left. An effect settles under the synthetic scope
  `NodeKey { R, NodeId(I) }`. Fixed-operation receipts are unchanged.
- An admission policy can carry an effect host policy (ruling C023,
  `EchoOperationEffectHostPolicyV1`): the range-edge cap, absent-node type and
  evaluation limits of an effect evaluation in a Tick. Its aperture and range
  edge types come from the selected keys (`DeclaredEffectKeys::node_aperture`,
  `range_edge_types`).
- Effect packages can carry the Ambyte effect profile (rulings C018, C022):
  `warp-core` decodes `effect_profile` and `key_declaration`
  (`EffectProfileV1`, tariff `ambyte-tariff/3`, the `constant` bound form)
  and requires them to equal the compiled intent's `effectBound` and
  `effectKeys`, which the provider lowerer copies into the package. The
  provider verifier accepts that carriage on the same terms: its package
  judgment checks the pair as the runtime decodes it, and its verification
  route expects the package the lowerer writes for the carried intent. An effect
  invocation under the profile carries a semantic budget `B`; admission
  checks the tariff, `U <= B` and that its declared keys select from the input
  alone (`EffectKeysUnavailable`). Effect Actions still do not execute in a
  Tick (flyingrobots/echo#1258).
- The effect-body typing judgment (`instruction_relation`, with the Core and
  Target order correspondence `control_order` it uses) now lives in
  `echo-edict-pure` (flyingrobots/echo#1246). `warp-core` calls it through the
  crate; behaviour, paths and reason codes are unchanged, and the lowerer
  component's bytes are unchanged because it does not yet call it. The
  decoding half of `Program::prepare` stays in `warp-core` (ruling R1246-1).
- Echo's pure Core language (parsing, typing, range proofs and metered
  evaluation) is now the crate `echo-edict-pure`, which does no I/O. It used
  to be `warp-core::edict_pure` (flyingrobots/echo#1245). `warp-core`
  re-exports it as `edict_pure`, so behaviour, charges and reason codes are
  unchanged. The provider lowerer links it, so one typing judgment can both
  record and check typing certificates (ruling C020). Identity law `1` moves
  with it as `echo_edict_pure::content_address` over raw ids;
  `warp-core::content_address_v1` keeps its typed interface and delegates to
  it.
  Accepted consequence: the language's internal modules (`evaluate`,
  `functions`, `model` and the rest), which were private to `warp-core`, are
  now public but hidden in this crate. With `trusted_runtime` they are reachable
  as `warp_core::edict_pure::*`, and any crate in this workspace can depend on
  `echo-edict-pure` directly, outside the `trusted_runtime` gate. The crate is
  `publish = false`.
- The provider lowerer component is promoted from the byte-equal G4
  candidates of det-gates run 47072653546 at `64075dfe`, which links
  `echo-edict-pure`: lowerer
  `bb6965df1a053c47cd2747417cb9af57e3456e31d389bf805f0d352544c43468`
  (876,556 bytes). The verifier is unchanged.

- Ruling C022 fixes the effect bound and the `effect_profile` layout (C018's
  open items): the compiler's static bound, recomputed and checked at
  installation on the typing-certificate path, which C022 extends to
  certify loop round bounds and share one cost calculation (C020); a tagged `bound` form
  that leaves room for input-length admission (flyingrobots/echo#1256); the
  key declaration carried beside it. Documentation only
  (flyingrobots/echo#1257).
- `authored-operation-effects.md` records the revised ReplaceRange against
  the effect ceilings (echo#1124): its exact static minimums under v2, and its
  runtime charge on jedit's schema-2 cases broken down by source, measured by
  the harness on branch `measure/replace-range-runtime-1124`.
- The Action batch's selection pass keeps one ingress-ordered reservation
  set (ruling C021 rules 1 to 3): accepted fixed operations hold their actual
  footprint, and an effect holding, once one exists, is compared by C019 key
  interference with fixed footprints read as exact keys
  (`DeclaredEffectKeys::exact_of_footprint`). Fixed-only batches are
  unchanged; a pinned conflict batch guards it. No effect candidate reaches
  the Tick yet (flyingrobots/echo#1249).
- Ruling C021 states how one Action batch mixes `FixedOperation` and
  effect candidates (C017 condition 3): one ingress-ordered reservation set in
  C019 keys, terminal conflict for fixed operations and D3 deferral for
  effects, fixed operations first for patch capacity, and a whole-batch abort
  with a specified fault witness. Documentation only
  (flyingrobots/echo#1225).
- Ruling C019 specifies declared-key selection for effect programs (O12, G4;
  C017 condition 2), and `warp-core` implements it in `edict_effects::keys`:
  `EffectKeyDeclaration` selects slot-path prefix keys from the invocation
  input alone, `DeclaredEffectKeys::check_coverage` refuses a derived read or
  write outside the keys, and `interferes_with` decides key overlap. The
  consumer crate witnesses the `link` keys against its derived footprint; a
  property test checks that disjoint keys imply independent footprints. No
  caller is on the Tick path yet (flyingrobots/echo#1224).
- Ruling C018 specifies the effect profile metadata contract (C017 condition 1),
  and an effect Action is now refused at admission as
  `EffectProfileMetadataMissing` instead of `ExecutionUnavailable`, so a missing
  contract is distinct from a missing execution path (flyingrobots/echo#1223).
  The consumer crate's `link` Action witnesses it. No package bytes change.

- The shared bound `U` (`echo-edict-semantic-bound`) widens from one typed
  read to `N >= 1` straight-line reads of distinct declared atoms, each
  followed by its own comparison and guard, with the compiler's formula
  `U = sum(5 + M_i) + 3N` (ambyte-lang/ambyte#411, head `dab33964`): two
  reads of `M` = 1,048,576 give 2,097,168; one read still gives 1,048,584.
  Two reads of one atom, a read without its own requirement, a reordered
  sequence and reads under control flow stay refused. Nothing else changed
  in the lowerer, the verifier or `warp-core`: they already walk an ordered
  list of nodes. Tests over the compiler's two-read request
  (ambyte-lang/ambyte#411, `68968f75`/`28cd1e2d`) show the lowerer carries
  U = 2,097,168, the verifier accepts it, reports it and refuses U - 1,
  `warp-core` installs the package at U and refuses U - 1, and the standalone
  evaluator runs both reads. The `pair` program is now inside the domain, so
  its target IR is the compiler's output with the bound; `same-atom` is the
  compiler-produced program outside it. The two-read lawpack declares the ceilings its program needs
  (ambyte-lang/ambyte#415, `34d56fcb`: 2,097,152 read bytes and 18,884,412
  allocation bytes, from the operational requirement `R` that
  `warp-core`'s `StraightLineReadShape` derives by the evaluator's charging
  rule and reproduces for one read as Table 31g), so Echo admits the package.
  `w9_typed_read_conformance` (`two_*` parts) runs five cases through
  `tick_once` with observation, digest and charge equal to the oracle's (24,
  16, 18, 18, 13), the verifier reports U and refuses U - 1, installation
  records U, and `tick_once` refuses B = U - 1. Stated limit: the charge-U
  run (both atoms of M bytes, 2,097,168) is not run through `tick_once`,
  because its guards compare 1 MiB expectations and application input is
  capped at 64 KiB; the single-read W9 does not run its U case either. U is
  shown by the verifier, installation and admission, and the oracle's static
  bound.

- Both provider components are re-promoted from the byte-equal G4 candidates of
  det-gates run 47048635311 at `580f9d70`, which links the widened shared bound
  on top of main: lowerer
  `8ca51669a71a4cb016e35c2b1dad99d1a9af4ec6aca0b50a02e5a134db6cae71`
  (876,996 bytes), verifier
  `f273ff75309bbf86a4a54cd1279efbf13d464762c0586b96726e833866031bfc`
  (913,516 bytes); the provider package was regenerated by the documented
  sequence.
- (Superseded by the promotion above.) Both provider components were promoted from the byte-equal G4 candidates of
  det-gates run 47024652437 at `cb077879`, which admits `!=` on bytes and
  raises the helper judgment's work budget: lowerer
  `1e5526ce5ebc6aef30ff39a70574f0ac27ac41aea7264c8e95d780cb00166038`
  (871,520 bytes), verifier
  `16d399286001196dea17795128da43768315aff7404e92f78a6a46f27d39d14b`
  (908,419 bytes).
- The helper judgment's work budget is 2,097,152 in the lowerer and in the
  verifier (flyingrobots/echo#1231), from 65,536 in each. It is a host safety
  limit, not a tariff: no charge derives from it. Each value is twice the
  largest measured need of the whole revised ReplaceRange (645,516 in the
  lowerer, 697,971 in the verifier, helpers and effect body), rounded up to a
  power of two. A package that needs more is still refused with the same
  reason code. The lowerer's test `revised_replace_range` lowers the retained
  compiler request of the revised ReplaceRange
  (`tests/fixtures/replace-range-revised`), which the old budget refused at
  `effect-program.helpers.function`, and both judges' tests pin the exact
  edge: a need equal to the budget passes and one unit more refuses.
- The checked effect and pure profile admits `!=` on `Bytes` and `Bool`
  (flyingrobots/echo#1232). The lowerer, the verifier, the copying evaluator
  and the shared-read evaluator treat it as the negation of `==` at the same
  charge, which is the compiler's tariff (its comparison charge ignores the
  operator). Ordered operators on bytes and booleans stay refused. The bounded-read
  providers' own predicate judges still refuse a direct `!=`, but the shared
  source-function judges they call now admit it in helpers. Provider component bytes change; the promotion follows
  from the G4 builds of this branch.
- Both provider components are promoted from the byte-equal G4 candidates of
  det-gates run 47010770837 at `bf9f0a2d`, which adopts Ambyte's
  `catalog-v3-only-v1` pack: lowerer
  `407b4e1d80c33b2c2671a753673d4da3bbc21864b038f9abcdaad761044c6ce8`
  (871,471 bytes), verifier
  `18b2315e7a618f527522e0f23f28c6088e6493dbf3833c4fe8dc1d180d2cc46e`
  (908,367 bytes). The provider package was regenerated by the documented
  sequence.
- The shared-read evaluator bounds its host scratch (`MAX_SCRATCH_SLOTS`, the
  program node limit of 65,536 slots): the operand buffers of list, record,
  ordered-record, call, identity and `Option` evaluation are reserved against
  that bound before their storage is requested, nested evaluation counts
  together, and a request beyond it is a host fault. The semantic tariff, the
  package minima, field order and first-failure behaviour are unchanged.
- Ruling C017 answers the three questions that C002 left open: the Ambyte
  effect profile governs every `EdictEffect` input, the bridge proposal for
  authored-effect execution is approved, and fixed operations do not retire.
  Documentation only.

- W9's two remaining limits are shown through the public API. A bounded-read
  violation reports its charge: `EchoOperationViolationV1::charge` is the
  completed charge for `ChargeExceedsBound` and 0 for every other violation
  (specification TA-Viol), computed from the recorded violation, so the
  persisted encoding (C016 tag 9) is unchanged; `capability_violation` asserts
  it equals the oracle's 0. `stale_basis_refused` submits through `tick_once`
  a stale read whose grant lacks `ReadAtoms`: it is published `RefusedStale`
  on the submitted old basis with no observation, while the same read on the
  current basis is `Violated(CapabilityNotGranted)`, so the published stale
  refusal takes precedence over evaluation's first act. That the evaluator is
  never called remains witnessed inside Echo
  (`stale_candidate_does_not_reach_evaluation`).
- The verifier crate's native API returns the bound it recomputed.
  `verify_reporting_bound` is the one verification path (`verify` is it
  without the second value) and returns, with the same result, the bound `U`
  that an accepted bounded read inside the domain was compared on. W9's
  `u_agreement` asserts it equals the specified `U`, so the verifier's number
  is read from the verifier and not inferred from accept at `U` and refuse at
  `U - 1`. The component protocol is unchanged: no diagnostic is added (the
  public compiler treats any verifier diagnostic as a rejection). The verifier component is re-promoted
  (872,231 bytes, SHA-256 `876399a4...`) from the byte-equal G4 candidates of
  det-gates run 46766171764; the lowerer is unchanged.
- W9 evidence that rested on an inference or an internal-only test now
  asserts through the public API (#1056). A stale read that would stop at the
  aperture if evaluated is published as `RefusedStale`, with no observation,
  naming the submitted old basis: refusal precedence in the published
  outcome. That the evaluator is never called remains the internal
  `stale_candidate_does_not_reach_evaluation` (`calls == 0`). A new part, `read_outside_aperture`, submits through `tick_once`
  a read of a node outside the grant's authorized aperture and asserts the
  published `ReadOutsideAperture` record (invocation, stopped address, and the
  input and aperture digests recomputed from the submitted bytes), with no
  observation and no commit. The oracle does not model the aperture stop
  (C007: a host obstruction, not an observation), so nothing is compared with
  it. Test only.
- The Ambyte witness W9 package (#1056), `tests/ambyte-w9-conformance`,
  outside the workspace, with its CI job `ambyte-w9-conformance`
  (`scripts/verify-ambyte-w9-conformance.sh`). It gives the retained
  compiler-produced bounded-read package, one invocation and one stored state
  to the Ambyte reference oracle (pinned at a merged commit of the compiler's
  design branch, through its own package translator) and to Echo's public
  trusted-host path (`tick_once`), and asserts the final W9 behaviour. Parts
  that cannot finish yet stop at a recorded frontier with the exact current
  error; the job fails if a part stops anywhere else or moves past its
  frontier, and reports the remaining frontier count. The top-level test
  `w9_typed_read_conformance` fails until no frontier remains. It replaces
  the earlier in-workspace harness. Test only; no runtime change.
- The O10 abort of a settlement unit (#1087, ruling C016 N3 and Table 67).
  A unit that holds a bounded read and a violator makes no commit: the parent
  and the frontier stay, and the unit is one `ActionAttemptRecorded`
  transaction. The violator is terminal `RefusedViolation` (tag 9, the new
  `EchoOperationActionOutcomeV1::Violated` with `EchoOperationViolationV1`),
  every violator of the unit is refused, a host refusal or stale refusal
  stays terminal, and an evaluated peer is recorded pending with its
  observation or fixed evidence (tags 128 and 129, tag 0 cause 3 for an
  aperture stop) and returns to the inbox for the next eligible Tick.
  Violations written: a read whose grant lacks `ReadAtoms`
  (`CapabilityNotGranted`), a completed charge above the admitted `U`
  (`ChargeExceedsBound` with the completed charge and `U`), a charge that
  overflows (`ChargeOverflow`), an adapter over `M` (`AdapterExceededBound`
  with the read's site and a breach hash), an evaluator basis mismatch
  (`BasisMismatch`, a host fault) and an input refusal after admission as a
  program error; the input refusal is no longer an obstruction. Recovery
  attests the violation with the validity predicates V8, V10, V13 and V14,
  and re-derives each pending observation at the frozen parent. Fixed-only
  units are unchanged. Recovery re-derives a dependency-scoped fixed peer
  under the writer's own origin rule, binds a violation's grant digest to the
  grant its invocation names, refuses an abort unit with no bounded read, and
  a transient host allocation failure is recorded as tag 0 cause 2. The low-bound violation is witnessed by labelled
  mutation evidence (#1085, option 3), not by the ordinary run.

- The non-commit record of ruling C016 for the bounded-read kind
  (#1065, the W9 subset). A unit that holds a bounded read and in which no
  candidate commits makes no commit: the parent and the frontier stay, and
  the unit is one `SchedulerTick` transaction whose only frame is the new
  record kind `ActionAttemptRecorded` (`EATT0001`, Table 65), advancing the
  new `ActionAttemptIndex` frontier under a host-held attempt sequence
  (N1, N6-b). `EOACT004` replaces `EOACT003` in place (N2), so the outer Action outcome
  record format changes; the canonical receipt bytes the committed arm
  embeds do not. The committed arm
  gains its Commit coordinate, the conflict arm moves its coordinate to the
  end with a `u32` blocker count, the fixed obstruction splits into tag 2
  (host) and tag 4 (language class) with rule 5a's cause byte, and the
  bounded read's `RefusedStale` (5), `Failed` (6), `RefusedOutsideKeys` (7)
  and `ReadOutsideAperture` (8) arms are written with a Commit or an Attempt
  coordinate. A missing-slot or wrong-type read through `tick_once` now
  publishes `EchoOperationActionOutcomeV1::BoundedRead` with `Failed`, its
  Ambyte observation (the specification's vectors T3 and T4, charge 5) and
  an Attempt coordinate, where it was the interim `OperationUnavailable`;
  `echo_operation_bounded_read_observation_v1` serves that observation
  through the same bounded observation cache and facts as a committed read.
  A pass writes its committed and attempt units in scheduler order; reopen
  restores the global tick over commits and attempts; recovery checks that
  each member's acceptance precedes its attempt on the same head, that its
  contract is its ticket's, and that no submission is terminal twice.
  Recovery re-derives `Failed`, `RefusedOutsideKeys` and a fixed language
  result at the frozen parent, attests the rest with its bindings and the
  predicates of Table 70 (V1, V2's basis comparison, V4 to V7, V9, V11, V12,
  V15, V16, V18 to V21, and the grant digest of V8), and reopens with the
  identical outcomes. The reader also reads tags 9, 10, 128 and 129, whose
  writers are flyingrobots/echo#1087 and #1073; recovery refuses an abort
  record until #1087. A fixed-only unit in which nothing commits keeps its
  empty commit (N6-b; #1205). A violation or fixed invariant cause beside a
  bounded read still settles as its obstruction in a commit until #1087.
- A committed bounded read's Ambyte observation is public (#1047, read by
  #1048). `TrustedRuntimeHost::echo_operation_bounded_read_observation_v1`
  (by submission) and `echo_operation_bounded_read_observation_by_receipt_v1`
  return the `AmbyteObservationV1` of the run that committed: `encode()` is
  the canonical observation bytes, `digest()` their SHA-256 and `charge()`
  the semantic charge. Settlement takes it from the committing evaluation;
  activation over a WAL takes it from the replay that parent-state
  validation already runs from the read's reconstructed parent (C016 N4).
  The host keeps the digest, charge and outcome kind of every committed
  read whose observation is available (#1210 makes that every committed
  read; 41 bytes each, less than the receipt it already keeps), and the full
  bytes only in a least-recently-used cache under a byte ceiling
  (`set_echo_operation_bounded_read_observation_cache_ceiling_v1`, default
  16 MiB); reopening rebuilds the most recent within it. A miss returns
  `ObservationBytesNotRetained` with the digest and charge; on-demand
  re-derivation is #1215. The embedded receipt bytes are unchanged; the
  outer Action outcome record is now `EOACT004` (see the non-commit record
  entry above). The retained program's five-byte
  success is the specification's vector T1 (charge 13) and its empty success
  T2 (charge 8).
- The bounded-read evaluator computes the `ambyte-tariff/2` semantic charge
  (#1053), counted at the semantic events that fired: each read `5 + n`
  (`n` delivered payload bytes, 0 for `missing`, `wrong_type` or
  `too_large`), each requirement one comparison (2) and one guard (1). The
  retained program charges 13 for a five-byte value, 8 for an empty value and
  5 for each read failure. The Ambyte observation is built from this
  charge; no production path builds it yet: the non-commit record (#1065)
  brings its caller (admission, #1081, has since landed; superseded in
  part). The prices
  live in one file, `echo-edict-semantic-bound/src/tariff_2.rs`, which the
  bound calculation uses and `warp-core` now depends on, so charge and bound
  price from one table. The test-only coefficients `a = 7`, `b = 3` and the
  `read_contribution` seam are removed; the step, read-byte and allocation
  meters stay internal limits.
- Bounded-read packages carry the bound `U` by domain (#1052; rulings
  C008, C010 and C015). Echo adopts the compiler's contract pack
  `typed-failures-bound-v1` (ambyte-lang/ambyte#401, merge commit
  `fe87531d` on `design/ambyte-language`, the compiler commit `E` that the
  public compiler witness now pins). A valid program inside C008's domain,
  without `graphReads`, carries `semanticBound` in its target IR intent and
  `semantic_bound` in an eleven-field package; a program outside the domain
  or a graph read carries neither and keeps the ten-field envelope. The
  lowerer, the verifier, the standalone read decoder and installation each
  run rule 4's ordered checks with the one domain predicate
  (`echo_edict_semantic_bound::bounded_read_domain`): the lowerer and the
  verifier recompute `U` and refuse with C008 Table 56's codes; the
  standalone decoder classifies membership without pricing; installation
  installs only with a verified `U`, which the installed program records,
  and refuses with the new `UnsupportedTariff { field }`,
  `SemanticBoundUnavailable { reason }` and `SemanticBoundMismatch { field }`
  kinds. The superseded ten-field encoding of an in-domain program is
  refused at all four boundaries; there is no fallback decoder. Every other
  intent, under `echo.dpo@1` or an `echo.dpo@2` effect configuration,
  refuses `semanticBound`. The retained `node-atom-read` fixture is the
  10,572-byte eleven-field package, its manifest records the compiler bound
  1,048,584 and no `U_reference`, and C006 Table 32 is regenerated. The
  provider publication is refreshed; the lowerer and verifier components
  link `echo-edict-semantic-bound` and are promoted from the det-gates G4
  candidates.
- A void bounded-read attempt (an operational limit, such as an under-delegated budget) is prepared as `EchoOperationPreparationV1::Void` instead of the interim `OperationUnavailable` refusal (#1065; ruling C014 K3 steps 4 and 6; C003 Table 22). The scheduler carries it forward unsettled and returns it to its head's inbox, so it stays pending with no outcome and no record. A head whose admitted Actions are all void makes no commit: no patch, and neither the parent nor the frontier tick advances. A void candidate beside a committing peer is neither committed ingress nor correlated with that commit. Settlement refuses a void candidate (`VoidCandidateSettled`). `Failed`, `RefusedOutsideKeys` and the aperture stop are now recorded as C016 arms (see the non-commit record entry above).

- Ruling C016 decides the non-commit record (#1065): a no-commit Action unit is one `SchedulerTick` attempt transaction; `EOACT004` replaces `EOACT003` with twelve arms; activation custody; abort legality; operational refusal codes; the aperture digest; a bounded read's application basis; and C003's no-commit rule narrowed to units that contain a bounded read.
- Echo encodes a bounded read's Ambyte observation (#1054):
  `AmbyteObservationV1` (outcome, empty proposal, reads, charge) with
  encoding version 1 of the typed-atom profile (`FF`, `u64(1)`, then the
  specification's Appendix A layout) and its SHA-256 digest, written from the
  specification and checked byte for byte against its five typed-atom vectors
  (Appendix A.1, Table 15). The bounded-read evaluator maps a complete run to
  it: the `Bytes` value, or one failure (`missing`, `wrong_type`,
  `too_large`, `require`) at its plan site, and each read as `atom` or
  `atom_absent`. The authored coordinate and Echo's runtime failure tag stay
  host evidence outside the encoding.
- The bounded-read evaluator checks the read capability before any step (#1082; ruling C009, "Evaluation"; C014 K3 step 4). A plan with a typed atom read needs `ReadAtoms`; when the admitted evidence lacks it, the result is the violation `CapabilityNotGranted(ReadAtoms)`, with charge 0, no reads and no proposal. Admitted evidence carries the grant's capabilities. (Superseded: "until admission of the kind carries the grant it holds none"; admission now carries the grant, see the entry for #1081 and #1135 above.) The violation's settlement, the O10 abort, is #1087.
- Preparation dispatches an admitted bounded read (`compiler-produced-bounded-read/v1`) to its evaluator and decides the verdict by ruling C014 K3. A successful, covered read is prepared with an empty patch and the synthetic scope `NodeKey { R, NodeId(I) }`, and the one Action-batch settlement authority commits it with an unchanged state root, a new commit naming its parent, and the tick receipt bound into the commit identity. Every other verdict keeps today's `OperationUnavailable` obstruction until its record exists, and invocation admission still refuses the kind, so no public route commits a read yet (flyingrobots/echo#1047). (Superseded by #1081: public admission admits the kind and `tick_once` commits a read; and by #1065: the other verdicts are recorded as C016 arms.)

- The bounded-read kind has an evaluator behind the common evaluator protocol
  (#1046). It runs the read core the standalone evaluator runs, under the
  kind's one meter, over the frozen parent and the invocation's accepted read
  aperture, and reports the outcome (a value, or `missing`, `wrong_type`,
  `too_large` or a failed guard), the empty proposal and each logical read at
  its typed address, present or absent. A read outside the aperture stops
  before the read; an adapter delivering more than `M` bytes is a violation;
  an operational limit reached mid-run voids the attempt. Its semantic
  charge arrived later with #1053.
- Ruling C015 (#1106), under the owner's delegation after two rounds of
  counsel, in `docs/architecture/one-admission-path.md`. Requirements for the
  bounded-read format replacement (#1052) and the compiler's emission: a
  bounded-read package must carry the bound `U` exactly when its program is
  inside ruling C008's domain; a program outside it (source functions,
  folds, lists, several reads) must carry no bound, keep the ten-field
  envelope, and still build, lower, verify and run in the standalone
  evaluator and the effect-frame read; installation must refuse it. The
  lowerer, the verifier, the standalone decoder and installation must each
  decide membership themselves for a configuration without `graphReads` (a
  graph-read configuration takes A1's path), in one stated order (rule 4; Table 56e, 19
  rows, three of them without a fault). A
  read maximum outside `1..=67,108,864` is invalid, not outside the domain.
  The compiler's emission at `75f78f51` on `design/ambyte-language` refuses
  an outside-domain build under a bounded-read configuration without `graphReads`; the compiler
  that Echo CI and Jim pin (`7dbcbc23`) has no emission of the bound. The
  compiler change ambyte-lang/ambyte#401 omits the bound outside the domain and publishes the contract pack `typed-failures-bound-v1`; its merge commit is what Echo pins, and #1052 adopts that pack alone, with one component promotion. The `/v3`-only catalog root and #1029 land after #1052, conditional on a stage-two pack that carries both that root and the bound arm. Amends C006, C008, C010 and C012; restates two sentences of the
  owner's amendment A1 without changing its decision. Documentation only;
  no code changes.
- Public invocation admission admits `compiler-produced-bounded-read/v1`
  on the Action route (`TrustedRuntimeHost::tick_once`) and on the direct
  route (`admit_echo_operation_invocation`) (#1081, #1135, #1196; rulings
  C005, C006, C009, C014, C015 and C016). The order is: step A; the grant
  lookup, which leaves a read pending without a code when no installed
  grant matches the policy on the Action route
  (`echo_operation_action_awaits_bounded_read_grant_v1`) and refuses it as
  `ExecutionUnavailable` on the direct route; C005's tariff checks and
  `U <= B` (`UnsupportedTariff`, `TariffMismatch`,
  `SemanticBudgetExceeded`); the operational requirement `R` of Table 31g
  against the effective allowances, with C016 N7's reasons
  (`NoProvedBound`, `StepsShortfall`, `AllocatedBytesShortfall`,
  `OutputBytesShortfall`, `ReadsShortfall`, `ReadBytesShortfall`, the first
  shortfall reported); the aperture check against the writer head's
  worldline (`ReadApertureUnauthorized { aperture_digest }`, digest of C016
  N8); then the shared input check of C016 N10 rule 4,
  `bounded_read_input_admission_v1`, which admission and recovery both
  call: installed input type, basis selection, comparison with the claimed
  application basis (`BasisMismatch`) and the authored input predicates
  (`ApplicationInputMismatch`). The scheduler evaluates an admitted read
  and commits it when it succeeds and its reads are covered; a read whose
  basis has changed first is refused stale (`BasisChanged`), and other
  verdicts keep their obstruction until #1065 and #1087. A read waits for a
  grant only under the policy it passed Step A under: installing a policy
  clears every wait. The host-test seam that admitted a read as a durable
  record is removed.
- The bounded-read grant document `EchoBoundedReadGrantV1` of ruling C009
  (Tables 57 to 59), with its strict decoder, canonical encoding and
  identity, and the paired installer
  `TrustedRuntimeHost::install_bounded_read_admission_v1`
  (`EchoBoundedReadAdmissionPairMismatchV1`). Admitted evidence carries the
  grant (`bounded_read_grant_bytes`, `bounded_read_grant_digest`), and
  evaluation takes its capabilities from it. The host records each grant
  it admits a read under in the WAL, once, as a `bounded-read-grant`
  operation-context record, before the read's admission; recovery resolves
  a recorded read's grant by its identity from those records and re-admits
  the read through the same admission function, failing closed when the
  log holds no such grant, or holds it only after the read's attempt
  record (C016 V8). Every recovery branch re-admits a bounded read this way,
  the stale `BasisChanged` branch and the log-only outcome check included
  (`readmit_recorded_action_v1`). A read that awaits a grant takes no slot
  of its head's candidate window, which counts only admitted submissions;
  each head runs at most `ACTION_BATCH_CANDIDATE_LIMIT_V1` admission calls
  per pass, and a read known to await a grant is skipped without one while
  no installed grant matches the policy. Only the scheduler commits a
  bounded read: the direct route admits it, and the direct seam's
  preparation refuses the kind as `OperationUnavailable`. Fixed-operation formats are unchanged. The input
  predicate step is witnessed at the shared check's own boundary with a
  compiler-produced constrained package
  (`ambyte-node-atom-read-constrained`); the public path cannot reach it
  until `R` covers input constraints (#1212).
- The operational requirement `R` of `compiler-produced-bounded-read/v1`
  for the standalone read evaluator (#1080; ruling C006 rule 3) is derived
  in the one-admission-path design, under "Internal limits": every charge
  site in run order (Table 31f), the stop point of each outcome (Table
  31h), and `R`, one component per execution ceiling (Table 31g), as a
  function of the read's byte maximum `M` and the input's bound `E`. Every
  successful run takes 67 steps under the kind's meter (a guard failure
  takes 63, an input refused in validation fewer); allocation is
  `3,588 + 4M + 4E`; output is the encoded size of an `M`-byte value; one
  read; `M` read bytes. The retained package meets `R` (8,392,196
  allocated bytes, 1,048,581 output bytes, 1,048,576 read bytes, with no
  margin, at `M = E = 1,048,576`), and the standalone evaluator completes
  it at `n = M`. `R` does not cover the effect-frame read, whose adapters
  charge the same meter, and covers the planned admitted evaluator only
  under the adapter and meter conditions the design lists. The tests read
  the three tables from the design and check them against measured runs:
  successes, an address outside the aperture, a missing node, a non-atom
  attachment, a wrong type, an atom longer than `M`, and guard failures
  with unequal lengths, each at its exact published limits.
  Admission does not compare `R` yet (#1081; superseded: admission now
  compares `R`). The derivation covers only
  the retained program shape, decided by the new public
  `edict_read::retained_read_shape` (which returns `M` and `E`, or nothing);
  for any other package no requirement is proved.
- The invocation decoder accepts the ten-field
  `compiler-produced-bounded-read/v1` invocation (#1074; rulings C005 and
  C006): the seven common fields plus `application_input_bytes`,
  `semantic_budget` (`{tariff, units}`, a nonempty tariff and a `u64` count;
  `units = 0` is well formed) and `read_aperture` (at most 65,536
  `{node_id, warp_id}` maps in strictly ascending warp-then-node order,
  possibly empty). Any other field set, including `node_id`, `warp_id` or
  `replacement_bytes`, is refused, and an invocation of any other kind that
  carries `semantic_budget` or `read_aperture` stays malformed. A decoded
  bounded-read invocation is still not executable: every entry point refuses
  it, in the order C006's "Refusal order of a bounded-read invocation" in
  `docs/architecture/one-admission-path.md` states (the delegated budget is
  checked against the installed, host-lowered budget). Decoding does not bound
  the byte length of these fields before the outer canonical decode; #1092
  owns that bound for every artifact kind. New public types
  `EchoOperationSemanticBudgetV1` and `EchoOperationReadApertureV1`, and
  accessors on `EchoOperationInvocation` for the package id, coordinate,
  kind, semantic budget and aperture. Bytes, identities and errors of the
  other kinds' invocations are unchanged.
- Ruling C014 (#1102) in `docs/architecture/one-admission-path.md`: an atom
  dependency is covered when its warp and node pair is in the candidate's
  atom-read declarations, which for `compiler-produced-bounded-read/v1` are
  the admitted `read_aperture`; the declarations reserve nothing under D3. It
  amends rulings C006 and C007 where marked. Documentation only; no code
  changes.
- The step meter of `compiler-produced-bounded-read/v1` (#1079; rulings C006
  and C011). Both existing entry points that run the kind, the standalone
  read evaluator `edict_read::evaluate` and the effect-frame read, now charge
  no step per delivered byte at node-atom or graph read delivery, and no step
  per compared byte at bytes equality when both operand forms are shown to
  allocate their length (`Constant`, `Local`, a field of either, byte slice,
  byte concatenation, identity); any other operand form keeps the charge.
  The selection is data in the read core's meter, set for the read component
  and restored afterwards, so `compiler-produced-bounded-pure/v1` and effect
  programs keep the shared meter, including inside an effect frame after a
  read. UTF-8 validation, byte counting, hashing, byte copy, edge-scan,
  read-byte, read-count and allocation charges are unchanged. These are
  operational step counts, not charges: no charge, receipt or observation
  changes. The retained package's step count no longer depends on its
  payload length (67 steps at 0 and at 64 bytes, from 67 and 195), and the
  fixture manifest's step counters are regenerated from runs, with the fitted
  `success_fit` removed. Completion of a maximum-size read is not
  established: the operational requirement `R` is not yet derived.
- Owner amendments of 2026-11-30 (#1097, #1052) recorded as requirements in
  `docs/architecture/one-admission-path.md`: a bounded-read package whose
  configuration declares `graphReads` must carry neither `semanticBound` nor
  `semantic_bound`. The lowerer must refuse the intent field; the verifier,
  the standalone decoder and installation must refuse the package field and
  the embedded intent field. The published schema, which cannot see the
  configuration, makes the package field optional. This amends rulings C006,
  C008, C010 and the graph-read case of C012. Echo's required check may pin
  a compiler commit reachable only from the compiler's
  `design/ambyte-language` branch (amending C010). Documentation only; no
  code changes.
- Echo's one calculation of the bound `U` of ruling C008, in the new crate
  `echo-edict-semantic-bound`: `bounded_read_semantic_bound` takes a
  bounded-read target IR intent, the lowering configuration and the pinned
  Core artifact. Under ruling C013 (V2, a clarification of C008 recorded
  with it), it prices a read only for an unqualified type name defined once,
  or a qualified name external to the Core, whose record is exactly
  `{ kind: "Bytes", max }`; inline structural read types and an explicit
  minimum are refused. It returns `U` under `ambyte-tariff/2` or a
  typed refusal:
  `UnsupportedTariff` before the domain check, then `UnsupportedConstruct` for
  an input outside D1 to D8 (including a map it reads with keys equal in
  canonical bytes; values it does not read, the carried bound included, are
  opaque), then `Overflow` where the checked `u64` sum fails. `BoundAgreement`
  gives the result class two implementations must agree on. The intent may
  carry `semanticBound` or not; it is never read (#1075). The crate depends
  only on `echo-edict-canonical`; nothing calls it and no provider component
  links it yet. Adding the crate changes the workspace `Cargo.toml` and
  `Cargo.lock`, which the provider package's source bundle binds, so the
  package assets need the documented source-bound provider publication
  refresh before this merges.
- Ruling C011 (#1094), a clarification of C006 rule 1 in
  `docs/architecture/one-admission-path.md`: it requires every entry point
  that runs a `compiler-produced-bounded-read/v1` program, the standalone
  evaluator and the effect-frame read included, to apply the kind's one
  meter, which #1079 implements. That meter must charge no step per byte at
  node-atom or graph read delivery; at bytes equality the per-byte charge is
  removed only for operand forms shown to allocate the operand's length and
  retained otherwise. Documentation only; no code changes.
- Ruling C010 (#1076): the merge order and interim pins for the
  `semantic_bound` format replacement, as the section "Format transition: merge
  order and interim pins" of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  and in the decision record. The compiler's emission merges first, then
  Echo's replacement pins that commit once it is on the compiler's `main`,
  then the compiler adopts Echo's package. It clarifies C008's description of
  where the target IR schema text originates. Documentation only.
- Package admission installs the bounded-read program kind
  `compiler-produced-bounded-read/v1` as `EchoOperationProgram::BoundedRead`
  (#1045; ruling C006). The retained compiler package installs unchanged.
  Admission dispatches on `package_kind`, refuses any other `package_kind`
  and `graphReads` as `UnsupportedProgram`, maps the read decoder's errors as
  C006 Table 30 gives, and accepts the target identity only when the new
  `EchoOperationBoundedReadHostPolicyV1` on `EchoOperationAdmissionPolicy`
  names it. The installed program keeps five ceilings, each the minimum of the
  host's and the package's, with the output ceiling also capped by the result
  projection. Installation alone decodes no invocation of the kind (#1074
  adds that, above), and nothing new commits. After the pin hash and the
  shared outer canonical decode, which every package kind incurs, the read
  arm checks `package_kind` and then its 16 MiB package-byte ceiling before
  its additional digesting, decoding and copies. The installed delegated budget is projected from the effective
  (host-lowered) ceilings, and the admission contract check runs on it; the
  package keeps its declared values and exact bytes, and a bounded-read
  package whose fields differ from its exact bytes refuses to serialize.
  Package admission refuses a policy whose maximum allows no step
  (`BudgetExceedsPolicy`), as recovery's policy decoder does. Before it
  issues a token, admission retains the installation it would produce and
  runs recovery on it, refusing as `ArtifactInvalid` if recovery would fail;
  an admitted installation therefore recovers under the same code, at about
  twice the cost of admission. A bounded-read host policy names at most
  `MAX_SUPPORTED_TARGET_PROFILES` (256) target identities; its constructor
  and decoder refuse more. Ruling C006's error-mapping table is amended to the
  mapping every package kind shares: the outer decoder's `NonCanonical`
  category (a value that does not reproduce its bytes, such as a non-minimal
  length) is `NonCanonical`, and every other outer decoder category,
  including truncation, indefinite lengths, duplicate keys and resource
  limits, is `MalformedCanonicalBytes`.
- Ruling C009 (#1077): how a bounded read's grant represents the read
  capability and an authorized read aperture, as the section "The bounded-read
  grant: read capability and authorized aperture" of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  and in the decision record. A canonical grant document, whose identity is the
  invocation's `authority_grant_identity`, carries a closed capability list
  (`ReadAtoms`) and per-worldline authorizations (explicit node keys or an
  explicit whole worldline); policy and grant are installed together; a host
  without a matching grant leaves bounded reads pending; admitted records
  retain the grant bytes for recovery. It records that the Ambyte
  specification does not yet state the typed read's capability rule
  (ambyte-lang/ambyte#382) and corrects C006's description of its source.
  Documentation only.
- Ruling C008 (#1051): how the bound `U` of a typed read is computed and
  carried, as the section "The bound `U`: computation and carriage" of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  and in the decision record. The compiler, lowerer, verifier and
  installation each compute `U` under `ambyte-tariff/2` over a closed domain
  with checked `u64` arithmetic; the target IR field `semanticBound` and the
  package field `semantic_bound` carry it; `U` = 1,048,584 for the retained
  program; each disagreement has a named refusal; a declared ceiling is never
  `U`. C005's description is corrected without changing that ruling.
  Documentation only.
- The contract for the installable bounded-read program variant (O6, #1039;
  ruling C006), as the section "Bounded-read program variant" of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  and in the decision record: the variant `BoundedRead` with kind string
  `compiler-produced-bounded-read/v1` over the existing read package arm, its
  installation rules and ceilings, invocation addressing by an authorized read
  aperture with a synthetic receipt scope and no node anchor, the read
  capability check, the `ambyte-tariff/2` outcomes for missing, wrong-type and
  oversized atoms, the internal-limit rule that refuses admission until its
  requirement is proved, and package decode vectors derived from the retained
  fixture. Documentation only.
- The contract for the Ambyte profile's scalar semantic budget `B` (O7,
  #1040; ruling C005), as a section of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  and in the decision record: the `semantic_budget` invocation field, checked
  `U ≤ B` admission and its refusals, the classification of charge
  violations, admission refusals and interrupted execution, the meter
  boundary that refuses the retained package under the shared evaluator's
  meter at the pinned commit until a proved operational requirement fits the
  effective ceilings, the
  interim `U_reference`, and recovery's equality checks. Documentation only.
- The contract for the atomic and durable settlement unit (O13, #1042; ruling
  C004), as section B6a of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md),
  and in the decision record. It names the unit (one head's Action batch in
  one scheduler pass), the synced commit marker as its commit point, the order
  of the steps around it, the state of the live host, the log and a reopened
  host at each WAL fault point, what is claimed now and what waits for gate G7
  and #1062, and the unit O10 aborts. Documentation only.
- The contract for a commit's receipt identity (O11, #1041; ruling C003), as
  the section "Commit receipt identity (O11)" of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md),
  and in the decision record. It states, for an Action batch commit with effects and
  without, what happens to the state root, parent, frontier position, tick
  sequence and durable record, for every kind of Tick outcome, beside what
  Echo does today; that a Tick with no committed candidate, whether its
  candidates were refused or failed in the language, does not advance the
  head and records its terminal results; how outcomes get distinct identities across and within commits;
  and when an intent naming the old parent is stale.
  Documentation only.
- The retained Ambyte bounded-read package is pinned by full identity in
  `crates/warp-core/tests/fixtures/ambyte-node-atom-read/` (#1036): the package
  bytes, their SHA-256 and an evidence manifest with full compiler, Echo and
  oracle commits, the event inventory, and the standalone runs' raw outputs,
  each evidence number labelled as G0 of the one-admission-path design
  requires. The compiler bound is recorded as absent. The test
  `ambyte_node_atom_read_fixture` recomputes the package and hex-file digests
  and refuses an abbreviated identity, a bare evidence number, or a missing,
  null or empty required section. With `trusted_runtime` it reruns the
  standalone evaluator over every recorded row and compares each counter.
  Tests and fixtures only; nothing on the runtime path changes.
- The validation outcome matrix, as a section of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  (ruling C007, #1038). A bounded enumeration with stated exclusions covers
  the 13 outcome and error enums on the Action path at `19e34593` (119
  variants, checked by name). Each variant is classed by cause as language
  semantics, host obstruction, invariant failure or infrastructure
  interruption, with its state today and under the adopted design for each
  program kind, its evidence, its precedence and its replay, and the
  witnesses the implementing tasks owe. It aligns the commit receipt identity
  section's description of fixed-operation results with the matrix.
  It names the two aperture outcomes C006 delegates to it,
  `ReadApertureUnauthorized` and `ReadOutsideAperture`.
  Documentation only.
- The reconciliation of the one-admission-path design with the bridge design
  of #1027, as a section of
  [`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md)
  (ruling C002, #1037). It names the current program kinds, gives a verdict
  for each of #1027's Decisions 0 to 7, rules the footprint-conflict,
  oversized-proposal and `FootprintMismatch` conflicts and the receipt-format
  conflict in that proposal, and declares O1 to O14 design-local. It reports,
  and does not rule on, the several provenance and receipt formats already in
  the main crates (#1064). Documentation only.
- The one-admission-path design
  ([`docs/architecture/one-admission-path.md`](docs/architecture/one-admission-path.md),
  #1034) and the record of the owner's decisions O1 to O14
  ([`docs/architecture/one-admission-path-decisions.md`](docs/architecture/one-admission-path-decisions.md)).
  The design proposes one pipeline by which application work is admitted,
  evaluated and settled into a tick, generalized from the Action batch. It is
  accepted and not implemented. A section at its head states how it reads
  under the one-current-version rule: it requires no superseded format,
  decoder or replay semantics in the main crates. Documentation only.
- Benchmark fixture F6, game scenes (`benches/game_scenes.rs`,
  `benches/support/fixtures/game.rs`, #933): arena, pile and bullets scenes
  run frame by frame through the trusted host, validated against an
  in-memory reference and pinned initial-world digests and small-scene roots.
  Benchmark and test code only; nothing on the runtime path changes.
- A first-principles guide to bounded worklists
  ([`docs/topics/BoundedWorklists.md`](docs/topics/BoundedWorklists.md),
  #973). It explains list capacity, step bounds and resource budgets, walks
  through the public worklist specimen and the fold and append paths in the
  runtime, and says how the shared-read cost schedule and structured effect
  loops relate to a fold. Documentation only.
- Effect programs may call helpers from digest-pinned source modules
  (#1009). The lowerer, the verifier and warp-core previously refused any
  `echo.dpo@2` effect program built from an `edict.source-closure/v1`
  source as outside the checked profile. Each now reads the closure,
  requires every `use module` pin to name a retained module by its exact
  `edict.source/v1` identity and the entry module's pins to reach every
  retained module, and judges and runs the linked helpers as entry
  helpers. Substituted modules, unpinned modules and pins to absent
  modules refuse in all three; the lowerer and verifier name them
  `effect-program.relation.source-module-pins`, and a malformed closure
  `effect-program.relation.source-closure`. The compiler's own request is a lowerer
  witness, a shared corpus fixes the three verdicts, and warp-core runs
  the control. A public compiler witness (`edict-effect-source-module`,
  Ambyte `7dbcbc23`) builds through the promoted provider package
  (lowerer `4bfd2707`, verifier `e0781877`).
- Effect-program refusals name the failing check (#1018). The lowerer's
  `EffectPublicationError::UnsupportedProgram` and the verifier's
  `EffectPackageRefusal::UnsupportedProgram` now carry a `ProgramRefusal`: a
  stable reason code such as `effect-program.relation.source-alias` or
  `effect-program.budget.steps`, and a bounded path into the Core, Target IR
  or lowering artifacts, at most 256 bytes. The component refusal keeps its
  kind and first diagnostic, and adds
  `echo.provider.unsupported-semantics.<code>` (`refused at <path>`),
  independent of the host's response limits; the verifier's `rejected`
  report adds `echo.verifier.effect-program-refused.<code>` the same way, and
  its report bytes do not change. A shared `reasons.txt` pins the code each of
  the 52 refused corpus entries reaches, and the lowerer and verifier each
  name it. The jedit#296 basis-read witness, previously refused with no
  detail, names three causes in turn: comment lines before `package`
  (`relation.source-alias`), `tooLarge` declared `resourceFault` where Echo's
  node-atom-read table says `integrityFault` (`relation.intrinsic-contract`),
  and its failure arm then mapping to a `resourceFault` obstruction
  (`relation.failure-arms`). The components are promoted from byte-equal G4
  candidates (lowerer `687acde4`, verifier `2d97285b`).

- A proposed design for executing bridge Actions on generic Echo (#1026,
  draft #1027), revised in response to review. It covers the synthetic
  receipt scope, the bridge candidate and its retained representations, the
  versioned batch digests, a single failure matrix, ceilings, range-slot
  projection, and addressing agreement between effect packages. It ships
  with independent byte vectors from a generator outside `warp-core`. Its
  Decision 0 shipped separately in #1030 (see below); Decisions 1 to 7 are
  not implemented and govern nothing until the owner approves them. Where
  the proposal keeps two versions of a format side by side, Echo's
  one-current-version rule prevails, and #1037 reconciles the two.
- The shared-read Core cost schedule, `edict.core-cost/v2` (#1001,
  amblicit#324). warp-core, the provider lowerer and the provider verifier
  admit a pure module that requires `core.cost.shared-reads/v1`. The runtime
  evaluates it on immutable, reference-counted values, so local, field,
  element and fold-state reads are O(1) and charge one step; construction
  charges only its shell. Both providers judge the module with the compiler's
  own static rules, so they admit exactly the compiler's minimum budget and
  refuse one step or byte less. The read and graph-read routes refuse the
  capability; effect programs gain it in the entry below (echo#1016).
  Modules without the capability are metered and judged exactly as before. A
  shared corpus, produced by the pinned compiler and rechecked in CI, drives
  all three judges.
- Shared-read (v2) effect execution (echo#1016). An `echo.dpo@2` effect
  program whose Core requires `core.cost.shared-reads/v1` is run by
  warp-core's shared executor and judged under the same schedule by the
  provider lowerer and verifier: effect steps (atom, edge and closure reads
  and the five mutations), identity intrinsics, `Option`, ordered records,
  `fail`, byte intrinsics, `attempt`, `require`, the closure-read selector
  and the intent's input and output. The providers' static figures follow
  Ambyte's `edict.core-cost/v2` rules with Echo's `/v3` effect cost
  templates (the effect-body formulas are in
  `docs/architecture/application-contract-hosting.md`). What the tests show:
  exact call-work checks on the tested operands only, namely the five
  `Option` cases, which assert expression-level step totals derived from the
  rule, and the byte package witness, which consumes 873 - 1 steps against a
  published 873, the difference being the documented `let` allowance; and
  upper-bound checks, runtime charge at most the published minimum on each
  axis, on the exercised corpus packages and inputs. Exactness is not
  established for any other construct.
  The runtime tests run the same package under both schedules and require
  the same result; mutation parity is checked only by the tests that compare
  the two schedules' mutation buffers. The `echo.dpo@2` profile (revised in place,
  unreleased) pins the `/v3` intrinsics catalog that carries those templates,
  with Ambyte's loadable `effect-cost-catalog-v1` contract pack
  (amblicit#352, cost rules written out to depth 10). Ambyte `2b09e4ab`
  compiles sixteen effect packages, six of them `require` loops, through the
  checked provider package at exactly its own minimum, and the lowerer admits
  each at exactly the compiler's minimum and refuses one step or byte less, the
  verifier measures the same minimums, and the closure-read witness's
  residual is (0, 0). warp-core runs the closure witness, the node-atom read,
  the outgoing-edge read, the mutations and the six loops (on every failing
  item) at exactly that minimum, charging at or below it on both axes. A byte
  slice or concatenation and an obstruction payload are charged in full
  before their host storage is reserved, and a mutation's emission is
  admitted before its input is copied. Programs without the capability are run,
  judged and charged exactly as before. The packages are retained under
  `crates/warp-core/tests/fixtures/edict-effect-v2-admission/`. Known gaps:
  the compiler costs effects by the templates only when the application names
  the catalog under `target.pureIntrinsics`; the effect frame's ceilings are
  code constants; copying-schedule `let` validations are charged by Echo and not by Ambyte
  (unmeasured); the shared runtime validates neither `let` nor `attempt`
  bindings, so the `let` validations charged are safe but not tight; an
  `attempt` inside a loop is refused by the failure-set
  check. Every `echo.dpo@2` witness is recompiled by Ambyte `2b09e4ab`;
  the `echo.dpo@1` witnesses are byte-identical under it, so
  `scripts/verify-edict-provider-host-v1.sh` uses that one compiler. The
  provider components are promoted from byte-equal G4 candidates built at
  `8132fa1b` (lowerer `9c456f1d`, verifier `06c62825`).
- `EffectPackageHost` (#1017) runs an authored effect package on generic
  Echo with `trusted_runtime` alone, without the internal
  `native_rule_bootstrap` feature. It admits the exact package under an exact
  policy, installs it, resolves the writer's exact parent, admits one
  invocation, evaluates it in a recording frame and derives the proposal
  without applying it. `TrustedRuntimeHost` delegates the same steps to the
  same internal route, so admission, policies, budgets and evaluation
  authority are unchanged; the public host has no scheduler, WAL, commit or
  native rule authoring. A downstream witness outside the workspace,
  `tests/public-effect-host-consumer/`, runs Echo's public `link` package with
  `trusted_runtime` only, and Echo's `public_*` effect witnesses now run
  through the new host. An invocation refused because its parent cannot
  resolve now names the runtime error without the
  `trusted runtime host runtime error:` prefix.

- `echo.dpo@2.attachmentValueDigest(atomType, atom) -> Bytes<exact=32>`
  (#1011), a fourth `ContentAddressV1` pure intrinsic, lets Ambyte source
  compute the `expectedAtomDigest` a `ReplaceAtom` must name. The runtime
  hashes with `content_address_v1::attachment_digest`, the function
  admission compares against; it reproduces the frozen `attachment-new.hex`
  vector. The catalog publishes it under `echo.content-address/v1` with cost
  rule `{base: 68, perArgumentMax: [0, 1]}`, and the lowerer, verifier and
  runtime each require all four identity contracts. A public Buffer-bump
  witness (`edict-attachment-digest`, Ambyte `7dbcbc23`) reads the atom,
  digests the bytes it read, and derives the replacement; a control that
  digests unread bytes is refused. The `echo.dpo@2` profile digest is now
  `7cadb97e`, every `echo.dpo@2` public fixture is recompiled, and the
  components are promoted (lowerer `cd144677`, verifier `0d01aba8`).

- Core ordered records (`orderedRecord`, #997). The runtime, the lowerer and
  the verifier evaluate a fallible record's fields in authored order, so
  `{ z: fail First, a: fail Second }` and `{ a: fail Second, z: fail First }`
  obstruct with different, correct reasons. When every field returns, the
  value equals the unordered record's. Duplicate names, an empty field list,
  extra entry keys and an ordered record with no fallible field refuse in all
  three judges, as Ambyte refuses them. Public compiler witnesses
  (`edict-effect-ordered-record-z` and `-a`, Ambyte `7dbcbc23`) obstruct
  with exactly `fx.FirstRaised` and `fx.SecondRaised` through the promoted provider
  package (lowerer `a218dd22`, verifier `2a272e29`).

- Checked integer arithmetic and `min`/`max` (#998, the Echo half of
  amblicit#321). warp-core, the provider lowerer and the provider verifier
  each admit `core.integer.checked{Add,Sub,Mul,Div,Rem}<W>`, returning
  `Option<W>` under `core.option/v1` and absent on overflow, underflow or a
  zero divisor, and `core.integer.{min,max}<W>`, on `U8`, `U32` and `U64`
  operands of exactly that width. `min` and `max` keep their upper bounds for
  later addition proofs. Unknown names, other widths and mismatched operands
  are refused by all three. A shared corpus fixes the verdicts at each width's
  bounds, and warp-core executes each accepted case. A public compiler witness
  publishes every checked form and `min`/`max` through the promoted provider
  package (lowerer `05c5d39e`, verifier `a6b967f0`) and the runtime checks
  each result at the type bounds. Artifacts without these calls are judged as
  before.
- Typed pure-function failures (`core.failure/v1`, #996). The runtime, the
  lowerer and the verifier accept declared function failure sets, `fail` and
  intent `attempt` nodes lowered as Target pure bindings with `failureArms`.
  A mapped failure from a helper ends the run with exactly its declared
  terminal obstruction and payload. Only that arm's payload is evaluated, and
  the providers charge the costliest arm. Undeclared, unmapped or malformed
  failure sets, a missing capability and lowered arms that differ from Core
  refuse in all three judges.
  A public compiler witness (`edict-effect-typed-failure`, Ambyte
  `7dbcbc23`) obstructs with exactly its mapped `RangeInverted`.

- Ambyte `Option<T>` values (#995, the Echo half of amblicit#261).
  warp-core, the provider lowerer and the provider verifier each admit
  `core.option/v1`, the `Option<T>` type and the calls
  `core.option.{some,none,isSome,default,unwrap}<T>`, and independently
  re-prove that every `unwrap` operand is a local that a dominating `isSome`
  fact proves present, so pure helpers may build, test and consume Options.
  Option matches, Option variant constructors, ill-typed calls, a missing
  capability and Option-valued intent inputs or outputs are refused by all
  three. A shared corpus fixes the verdicts and warp-core executes each
  accepted case. A public compiler witness publishes helpers that return and
  consume an Option through the promoted provider package (lowerer
  `4cb31f46`, verifier `a965c385`) and the runtime executes it. Artifacts
  without Option calls are judged as before.
- Echo adopts Ambyte's `typed-failures-v1` provider contract pack and
  publishes intrinsic catalog v2 for `echo.dpo@2`. The `echo.dpo@2` catalog
  declares the three `ContentAddressV1` identity constructors
  `echo.dpo@2.contentAddress`, `echo.dpo@2.contentEdgeId` and
  `echo.dpo@2.slotEdgeId` with contract `echo.content-address/v1`, 32-byte id
  operands, a 1,048,576-byte atom ceiling, a 16-edge ceiling and their cost
  rules. The frozen `echo.dpo@1` profile, catalog and adapters are unchanged;
  its catalog keeps its original owning rules under a namespaced projection.
  The lowerer, the separate verifier and the runtime each admit identity calls
  only under the exact pinned contracts, charge their documented work, and
  refuse the `echo.dpo@1` names. A duplicated outgoing edge is refused with
  `EvaluationError::DuplicateOutgoingEdge`; edges are never deduplicated. A
  public compiler fixture returns the six frozen identity vectors at runtime.
  Typed failures in the new pack are schema-admitted only.

- Graph reads inside authored effect programs (#982). The `echo.dpo@2`
  catalog declares `echo.dpo@2.outgoing-edge-read` and
  `echo.dpo@2.closure-read` with the bounded-read route's failure sets, and
  an effect program may call them as steps and use what they read in the
  effects it commits. The lowering configuration declares them with the
  optional `graphReads` record; the runtime, the lowerer and the verifier
  each refuse an undeclared read, an unused declaration and a closure without
  a conforming selector, and charge each read its whole scan allowance. Each
  read is recorded in the effect's read image with its scanned bucket sizes,
  and derivation confirms those sizes at the image's basis. A public-source
  program that links a node to the target of an edge it read is lowered,
  verified and run with no hand-built package. Adding the intrinsics changes
  the `echo.dpo@2` profile identity, so the retained `echo.dpo@2` public
  fixtures are recompiled; `echo.dpo@1` and its fixtures are unchanged.
- Source-function preconditions (Ambyte `where` on `fn`, amblicit#264).
  warp-core, the provider lowerer and the provider verifier each admit a
  function's Core `preconditions` as Ambyte `1196396b` specifies them, judge
  the body assuming them, and independently re-prove every call to the
  function from the facts that dominate it, so a helper may subtract or slice
  under a precondition. A Core that drops a precondition its body needs, or
  whose call does not establish one, is refused by all three, and so is a
  precondition-bearing fold step. Functions without preconditions are judged
  exactly as before. A shared corpus translates every Core-level case of
  Ambyte's precondition and forgery tests.
  A public compiler witness publishes a helper with a precondition through the
  checked provider package and the runtime executes it.
- Structured effect control under `echo.dpo@2` (#947). An authored effect
  program whose Target IR declares `echo.span-ir/v3` may wrap its
  instructions in bounded `for` loops and statement branches. The runtime,
  the lowerer and the verifier each check the order tree against Core node
  for node, admit only literal bounds that cover the iterated list type, scope
  each block's locals to the block, and, in both providers, bound the worst
  case (a loop's body times its bound, a branch's larger arm) against the
  declared step, allocation, output and mutation ceilings before
  installation. The runtime evaluates a loop's list once, binds each item
  fresh, runs only the chosen arm and keeps every emission in the one atomic
  buffer. `echo.dpo@1` stays frozen and refuses structured programs; ordered
  `echo.span-ir/v2` programs are unchanged.
- A second, separately versioned target profile, `echo.dpo@2`, in the checked
  provider package. Its catalog `echo.dpo.intrinsics/v2` declares the runtime's
  six effect intrinsics as `echo.dpo@2.*` and it names the ordered
  `echo.span-ir/v2`; every other reference is `echo.dpo@1`'s. Both components
  admit it for authored effect programs only, each profile admits only the
  catalog it pins, and the runtime recognises the same intrinsics under either
  namespace through one implementation of each (an owner-approved exception to
  "One Current Version", #985). `echo.dpo@1`, its digest and everything pinned
  to it are unchanged.
  A program that reads an atom through `echo.dpo@2.node-atom-read`, compiled
  from public source by Ambyte `0999db83` (CI now pins `0034605`), is
  lowered, separately verified, admitted and run; CI recompiles it to the retained package and report, and
  requires the lowerer to refuse it under `echo.dpo@1` and under a substituted
  `echo.dpo@2` profile.
  A second public program calls all five `echo.dpo@2` mutation intrinsics
  without a failure map (Ambyte `0034605`, amblicit#311) and runs, emitting
  its five intents in source order; a read called without a failure map,
  although `node-atom-read` declares failures, is refused by the lowerer, the
  verifier and the runtime.
- The public provider components lower and verify authored effect programs.
  For an `edict-effect-program/v1` target configuration the lowerer component
  emits the judged effect package, and the separate verifier component accepts
  only the exact package the compiler request determines, when its own
  effect-program judgment also accepts it; substituted or re-bound packages
  receive a rejected report. A flat program compiled from public source by the
  unmodified Ambyte compiler travels this path and runs on the generic
  runtime, and CI recompiles it to the retained package and report. The
  checked `echo.dpo@1` target profile does not yet declare effect intrinsics or
  the ordered Target IR, so programs with effect steps still fail closed at the
  judgment. Existing fixed, pure and bounded-read routes are unchanged.
- The bounded-read runtime evaluates two generic graph-read intrinsics:
  `echo.dpo@1.outgoing-edge-read` returns a node's outgoing edges of one type,
  and `echo.dpo@1.closure-read` reads the bounded closure a declared pure
  selector helper asks for, with `maxNodes` and `maxDepth`. Closure material is
  deduplicated by node identity while every selected position keeps its own
  edge path and guide. Node, depth, scan and work bounds, an insufficient
  selector and malformed storage are distinct authored failures; bucket scans
  count edges of other types. A package declares the capability with a
  `graphReads` lowering-configuration record and the
  `typed-graph-read-aperture/v1` footprint contract, and the host grants edge
  and node types through `ReadView::with_graph_aperture`. Packages that do not
  declare it refuse graph reads; existing
  node-read packages are unchanged. Typed recording frames witness graph reads in
  their read image; untyped recording frames refuse them. The provider lowerer
  and separate verifier judge both intrinsics, their signatures, the selector
  and the authority class of every failure arm, and the reproducibly promoted
  components accept them. Authored source compiles through the unmodified
  public compiler, and CI recompiles it to the retained packages and reports.
  `ReadResult` gains `edge_scans`; `ReadError` gains
  `OutsideGraphAperture` and `GraphObstructed`.

- Branch facts in range proofs (#979). warp-core, the provider lowerer and the
  provider verifier assume an `if` predicate inside its `then` arm when they
  prove an addition, subtraction or slice, as Ambyte's totality rule does. So
  `if index <= 2 then index + 1 else index`,
  `if start <= end then end - start else 0` and
  `if start <= end && end <= len(bytes) then slice(bytes, start, end) else b""`
  are accepted by all three.
    - The `else` arm, disjunctions, negations and the predicate itself gain
      nothing, and branch facts do not cross into helper frames.
    - Branch facts use the same comparison forms as other facts; see the
      strict and reversed forms under Fixed (#1010).
    - Each judgment reads them only when the operation is refused without them,
      so programs accepted before keep their cost and depth.
    - A shared corpus fixes the verdicts all three must reach. The checked
      lowerer and verifier components are re-promoted.

- `warp-core`: authored effect programs are prepared with proven-range facts,
  so a runtime `slice`, `subtract`, byte lookup or list lookup verifies when
  the facts prove its range (#934). For example, under the input constraint
  `at <= len(text)` a program may compute `isUtf8(slice(text, 0, at))` or
  `len(text) - at`.
    - Input constraints hold for the whole body.
    - An unsigned `let` proven below its width carries that ceiling to later
      additions.
    - A dominating `term <= c`, `term == c` or `c == term` bounds an addition,
      in effect bodies and, newly, in pure helpers' conjunct prefixes.
    - A `require` still adds no fact, matching Ambyte's totality rule.
    - A node, and each addition, is first judged without these facts, as
      before; the facts and carried ceilings are read, and their encoding
      charged to the proof budget, only when that judgment refuses. Unread
      constraints and unneeded conjuncts therefore cost only their own size.
    - Differences from the provider lowerer and verifier and from Ambyte are
      tracked in #960.

- The provider judgments and runtime paths support bounded list length,
  checked access, capacity-preserving append and bound-summing concatenation
  under `core.list/v1`. Synthetic tests cover strict domains, capability and
  type refusals, deterministic copy charges and one-unit-short budgets.
  Append and concat bind each declared operand type to its reconstructed type;
  coherently widening concat operands cannot invent capacity or item bounds.
  Inline record coordinates from structural alias joins resolve under bounded
  parsing in pure, ordered-read and runtime judgments, preserving nominal fields.
  Provider judgments and runtime preparation include operand validation depth across helper calls;
  capability discovery preserves the canonical artifact nesting allowance.
  List-domain proof scans keep ancestor predicate depth separate from descendant
  expression depth while preserving work and actual nesting limits.
  The checked Wasm component pair is promoted from two matching independent
  builds, with refreshed package manifests and identity goldens. Public compiler
  witnesses execute non-idempotent worklist folds at bounds 0/1/2/3/5, structural
  alias concatenation and stored-read worklists, including nominal elements
  and forward, reversed and negated strict bounds on equal-width words.
  Independent result oracles check contents, order, duplicate retention and
  guarded indexing. Exact/one-unit-short limits, invalid inputs and old-provider
  refusals exercise the compiler, separate verifier and runtime boundaries.

- The source-function lowerer, independent verifier and runtime support
  bounded list values with element/length checks and deterministic resource
  accounting. Ordered-read judgments accept lists and recursive record/branch
  joins without erasing nominal identities. Native witnesses cover transitive
  calls, exact and one-unit-short budgets, malformed values and proof limits.
  Runtime helper inference joins record fields recursively, including list
  elements and conditional/match branches. The ordered-read lowerer now charges
  each expression visit against proof work. Helper-free capability discovery
  scans the whole Core with a 65,536-value cap and refuses on exhaustion.
  The checked component pair is reproduced by two independent CI builds and
  promoted with refreshed package manifests and identity goldens. Public
  compiler/runtime witnesses execute empty, nonempty, nested, record and
  nominal-element lists through pure and ordered-read operations, including
  repeated artifacts, exact/one-unit-short budgets, invalid input and identity
  controls, and an old-provider refusal alongside unchanged scalar/fold controls.

- Native Rust provider judgments and the generic runtime support first-order bounded
  state folds with a source-owned invariant helper, zero-bound closure checks,
  checked nested resource multiplication and metered iterative execution.
  Missing step authority refuses even when Core has no function table.
  The checked provider components are promoted from two byte-identical builds,
  with regenerated canonical package manifests and publication assets.
  Public compiler/runtime witnesses exercise pure folds at bounds 0/1/2/3 and
  immutable-read result folds at bounds 0/1/3, with repeated artifacts and
  resource, input and identity refusals.

- Native source-helper preparation and execution accept exhaustive closed-variant
  matches with lexical payload bindings, selected-arm evaluation, and metered
  dispatch and frame copies. The checked provider component pair, reproduced by
  two matching CI builds, includes these judgments. Public compiler witnesses consume
  empty and payload matches through pure and bounded-read operations.

- The runtime expression parser rejects duplicate case tags and empty match-arm
  lists, including in intent bindings and results. Intent-level typed coverage
  and binder scope remain obligations of the independent provider judgments.

- Independent native lowerer and verifier source-function judgments check
  exhaustive matches and lexical payload types, inspect unused arms for invalid
  calls, and bound dispatch and frame-copy costs. Direct intent matches cannot
  skip budget validation when the Core function table is absent. Bounded-read
  relation and audit checks also admit direct matches while keeping payload
  bindings local to their arms.

- Independent native provider judgments and runtime preparation check bounded
  closed variant types and constructors with exact union/payload identity and
  payload traversal. Runtime values retain their type, case and optional payload
  with deterministic storage/copy charges and resource refusals. Independently
  reproduced provider components and their checked packages are refreshed.

- Optional public compiler/runtime controls for empty and payload-bearing variant
  helpers require retained capability metadata, exact repeated artifacts and
  explicit work/storage charges in pure and bounded-read operations.

- Generic pure and bounded-read native providers independently enforce required
  capabilities, admitting `core.variant/v1` and requiring it for every variant
  declaration while refusing unknown, duplicate, missing or malformed metadata.
  Pure Core must include its capability inventory and type table.

- The guarded source-function candidate publisher accepts an explicit bounded
  lowerer/verifier component pair before checked-distribution promotion. Public
  compiler and runtime witnesses include optional old/new-provider raw-byte
  helper controls, exact repeated artifacts and resource/identity refusals.

- Generic `core.bytes.at` with an exact U64 index and U8 result under
  independently proven strict bounds. Conditional and lazy Boolean guards stay
  scoped to lookup evaluation; same-width unsigned comparisons and closed
  disjunctions execute with deterministic accounting. Function-free lookups
  enter the same totality judgment. Out-of-range access refuses before indexing.
  Checked provider components and digest-locked packages are refreshed.
  Application cutover remains a separate gate.

### Changed

- Echo prepares an authored effect program once, when admission validates
  the package's compiled binding, and keeps it with the installed program
  (ruling C020 T6, flyingrobots/echo#1241, first step). Evaluation shares the
  prepared program under the tighter of its own limits and the frame's, and
  never enters the typing parser; `edict_effects/frame.rs` no longer calls
  `Program::prepare`. A program that fails preparation is now refused at
  admission rather than on its first evaluation: the provider-corpus entry
  `constraint-without-coordinate` moves from "refused when it runs" to
  "refused at preparation". Admission then checks the program's typing
  certificate in one linear pass and refuses a package without one as
  `effect-program.typing-certificate`.

- The provider verifier follows the same cut-over (flyingrobots/echo#1241):
  `verify_effect_package` refuses a package whose program carries no typing
  certificate as `effect-program.typing-certificate`, as Echo's admission
  does, instead of keeping its earlier verdict (C020 T7).
  `both_judges_refuse_every_accepted_package_without_its_certificate` holds
  the two judges to it. `typing_certificate_with_graph_reads` in the
  lowerer records the certificate of a program that declares graph reads.

- `warp_core::edict_effects::typing_certificate_spend` and
  `echo_edict_pure::instruction_relation::certify_spending` report the node
  budget the recording judgment spends on a program, refused attempts
  included (flyingrobots/echo#1241). The branch-fact cost tests in
  `proven_ranges.rs` compare those spends per sum instead of bisecting
  program sizes, which stopped finding a limit once recording ran under
  `CERTIFIED_WORK`, and which were bound by the reference walk, not by the
  judgment. A `then`-arm sum that needs only the input constraint costs the
  same `else`-arm sum less the judgment of the `then` arm's `0`, which the
  refused fact-free attempt reaches first in the `else` layout.

- The public compiler witness in `scripts/verify-edict-provider-host-v1.sh`
  pins ambyte-lang/ambyte `e3924c98` (the merge of amblicit#420 on
  `design/ambyte-language`), which adds amblicit#416 and amblicit#418 to the
  previous pin `3733beda`. Echo's pinned artifacts are unchanged: the contract
  pack `catalog-v3-only-v1` (CDDL `sha256:25bda7b4…0fa3`, manifest
  `sha256:8a4ce5c8…598c`) and the retained `node-atom-read` package
  (`sha256:a38f1b66…0e84`, 10,572 bytes), which the pinned compiler
  reproduces byte for byte. The witness's predecessor control now builds
  `node-atom-read/same-atom` (its source added beside its captures), because
  the pinned compiler emits a `semanticBound` for the two-read `pair`
  program, which the predecessor provider refuses.

- One settlement function is the only commit authority for executable-operation
  Action batches (#1044, gate G2). The settlement module owns module-private
  commit authorizations; `settle_action_batch_v1` alone authorizes Action
  batches, and the scheduler and recovery call it. The hidden direct seam
  `commit_prepared_echo_operation_v1` separately authorizes its single commit
  until gate G6 removes it, and a unit-test adapter mints in test builds only.
  Two distinct authorizations, `BatchCommitAuthorization` and
  `DirectSeamCommitAuthorization`, each accepted only by its own commit, live
  in the leaf module `settlement/authority.rs`, which, with the direct seam's
  leaf module, a test pins whole. Receipts and
  outcomes are unchanged.
- Fixed operations run behind one common evaluator (#1043, gate G2 of
  `docs/architecture/one-admission-path.md`). Preparation dispatches
  compare-and-set and create-if-absent through the crate-private
  `AdmittedEvaluator` trait, whose verdict (`Complete` with a tagged legacy
  result, `Obstructed` or `Violated`) is the class ruling C007 assigns each
  cause (P2 and P6, which C007 leaves unclassed, take `Violated` as a defensive
  fallback). Outcomes, receipts, identities and their order are unchanged: every
  verdict that prepares nothing settles as the same terminal obstruction.
  New characterization tests pin the preparation identities, a mixed batch's
  Tick receipt and per-Action receipt bytes, and recovery's reconstruction; a
  new test composes 64 create-if-absent Actions into 128 operations in one Tick.
- Committing a tick builds its patch differently, with identical results.
  The patch digest's small fields are staged in batches of up to 16 KiB and
  large payloads go to the hasher directly, instead of every field going to
  the hasher on its own; the ops are sorted once instead of being kept in a
  map; and the tick's slots are read from the scheduler's conflict sets
  instead of being collected a second time. Patch bytes, digests and
  ordering are unchanged.

- `warp-core`: with one execution worker, a tick runs its rules on the
  thread that commits it instead of on a spawned thread (#932). One worker is
  the engine default, and the per-tick cap also gives one worker to any tick
  whose work fits one unit.
    - Native rules must not rely on a fresh thread-local environment or a
      spawned thread's default stack per tick, and must not reach back into
      state the caller holds borrowed across `commit` (a thread-local
      `RefCell` borrow now panics instead of seeing a fresh copy).
    - The panic hook now names the committing thread instead of an unnamed
      worker.
    - Results, their order, and panic payloads are unchanged. Two or more
      workers still each get a scoped thread.

- The trusted runtime host, WAL, recovery and receipt machinery build under
  `trusted_runtime` alone (flyingrobots/echo#1026, Decision 0). This moves the
  feature gate and the export gate only. Items that register or run native
  Rust rules, such as `register_contract_package`, installed-contract and
  provider mutation ingress, and the contract-inverse handler resolution, keep
  the joint `native_rule_bootstrap` and `trusted_runtime` gate. No Tick,
  receipt, digest or WAL behaviour changes. `scripts/check-trusted-runtime-gate.sh`
  builds neither feature, `trusted_runtime` alone, and both, and fails if a
  native-rule registration is reachable under `trusted_runtime` alone. It runs
  in the `verify-local` full lane.

- Breaking: read images witness the size of every outgoing bucket a read
  consulted (#981). Typed range reads, outgoing-edge reads and closure reads
  record the number of edges of every type in the source's bucket on its node
  row, whether the scan ran or was refused, because that size decides the
  scan's bound and charge. `EffectReadSetView::confirm_bucket_sizes` refuses an
  image whose recorded size differs from the bucket at its basis with the new
  `EffectReadImageError::BucketSizeMismatch`. Parsing refuses a range without
  its source's node row, a present source without its bucket, and ranges from
  one source that together retain more pairs than its bucket holds. The read
  row grows from 192 to 200 bytes (public `bucket` and `bucket_len_le` fields)
  and the read-set digest domain becomes `echo.bridge.read-set.v2`; version-1
  images are not read. Evaluation outcomes and charges are unchanged.

- Replace historical contract-publication selectors with one current upstream
  schema/manifest pair and one 32-binding package inventory. Remove
  `ProviderContractPublicationV1` and `admit_provider_contract_pack_for_publication_v1`;
  the host witness pins the matching Ambyte compiler revision. Older pairs are
  refused and retained only as rejection-test fixtures. Provider generation
  uses one semantic declaration. The schema includes folds and structured Target
  IR; fold execution was initially refused by the checked components and is
  admitted by the bounded-fold publication described above.

- Provider type-copy proof work counts each nominal wrapper as well as its
  representation, tightening admission for nominal-typed flows near the proof
  limit without adding runtime value tags or changing runtime storage charges.

### Fixed

- Under the shared-read schedule warp-core admits the intent input's
  boundary charge before it converts the input to shared values, so an
  input over a tighter host budget is refused before it is copied. It was
  converted first and charged after (#1001). The charge is unchanged.
- Under the shared-read schedule the provider lowerer and verifier refuse a
  module that imports a pure helper, whether or not it calls it, as warp-core
  already refused it (echo#1016). They refused such a module only when a call
  reached the imported helper, so they could publish a package the runtime
  then refused.

- A commit that fails, by returning an error or because a rule panics, now
  closes its transaction: applying to it or committing it again returns
  `EngineError::UnknownTx`, and its reservations are released. The failed
  attempt's footprint evidence stays readable through
  `Engine::last_aborted_execution_footprints`, as before. Before, the
  transaction stayed open with the failed attempt's reservations still
  held, so committing it again failed with
  `InternalCorruption("scheduler rejected rewrite but no blockers were
found")` whenever one of its rewrites conflicted only with them. Reusing
  a transaction after a failed commit is unsupported, so it is now refused.
  A failed commit now also emits the scheduler's
  `TelemetrySink::on_summary` for its transaction, as a committed one does.
  Ops applied before an error mid-apply still remain in engine state, as
  before (#957).

- `warp-core` / `warp-wasm`: `WarpKernel::new` runs one worker on
  `wasm32-unknown-unknown`, where `std::thread` cannot spawn (with or without
  `atomics`) and panics abort. A commit with at least one work unit used to
  reach `std::thread::scope` and trap the module. The single worker now runs
  inline, so no spawn is attempted (#932). An engine passed to
  `WarpKernel::with_engine` must also use one worker there. This is
  established by reading the spawn path and std's wasm thread shim; a wasm
  runtime test is tracked in #959.

- Echo's provider lowerer and verifier now refuse a footprint law or graph
  schema that warp-core admission refuses (#1023). Both judges deferred those
  contents to the runtime, so they accepted jedit#296's basis-read witness
  (package `8e99859a`), whose law declares `max_writes = 1024`, while
  admission refused it with a generic `InvalidStructure`. The spec caps
  `max_writes` at 256, so admission was right. Publication refuses with
  `EffectPublicationError::Contract` and the verifier with
  `EffectPackageRefusal::Contract`. Every package-admission refusal now names
  its check: `EchoOperationAdmissionError::reason_code` returns an
  `effect-program.*` code in the #1018 scheme (for example
  `effect-program.footprint-law.max-writes`), an `artifact.*` code or an
  `admission.*` code. `EffectLawError` has `MaxReads`, `MaxWrites` and
  `MaxRangeEdges` variants. The shared effect-program corpus gains
  `footprint-writes-at-ceiling` and `footprint-writes-over-ceiling`, and a new
  verifier test admits every corpus package through `EffectPackageHost` and
  requires the same verdict in the same reason class. The components are
  promoted from byte-equal G4 candidates (lowerer `165b41a8`, verifier
  `6872448b`).
- The provider lowerer no longer refuses large compiler output as
  "canonical artifact binding is invalid" (#1025). The canonical decoder's
  node budget was 65,536, below what the provider host can send: the flat
  ReplaceRange Core from jedit#410 is 598,411 bytes and 94,472 nodes. The
  budget is now the host's 1 MiB request cap, 1,048,576 nodes; every node
  takes at least one byte, so the budget never refuses an artifact the host
  admits. Every binding refusal also names its artifact by domain and its
  failed check in a second diagnostic, `<code>.artifact-binding.<check>`,
  where the check is `reference`, `decode`, `canonical-form` or `digest`.

- A failure in an imported lawpack helper can no longer escape unmapped
  (#1006). The runtime, the lowerer and the verifier accepted a forged package
  whose intent called an exported pure helper whose body fails, outright or in
  one branch, with no `attempt`. All three now require every exported pure
  helper body to be failure-free. Ambyte already refuses to publish such a
  helper, so compiler-produced packages are unaffected. Four shared-corpus
  entries fix the verdicts.

- The provider verifier admits `echo.dpo@2` identity constructors called from
  source helpers and fold steps (#1005). It refused such packages although the
  lowerer and warp-core accepted them and the verifier accepted the same call
  in the intent body. A shared corpus now holds all three judges to one
  verdict, including forged catalog, intrinsic and budget cases, and a
  verifier unit test requires each fold iteration to be charged its identity
  call. The promoted verifier is `614e6101` (848,137 bytes); the
  `edict-helper-identity` witness (Ambyte `7dbcbc23`) is recompiled
  through it.

- Provider and runtime bound reasoning now reads strict and reversed
  comparisons as native Target does (#1010): `x < n` bounds an unsigned term
  by `n - 1` (0 when `n` is 0, a branch that never runs), and `n > x` and
  `n >= x` bound it like `x < n` and `x <= n`. warp-core, the lowerer and the
  verifier change together, so a sum under `major <= 224u64 && v < 24u64`
  (jedit#296) is accepted like one under `v <= 23u64`. This completes item 2
  of #960.
- Both provider components now accept an authored effect program whose intent
  has a `where` clause. Core input constraints carry `coordinate`, `source`
  and `predicate`; the effect-intent judgments required only the first and
  last, refusing every such program.

- The lowerer, verifier and runtime effect judgments check a lawpack's `exports`
  pin and each target adapter pin under the coordinate the reference names, as
  the compiler frames them, instead of the fixed `edict.lawpack-exports/v1` and
  `edict.lawpack-adapter/v1` domains. Every compiler-produced program with an
  effect step was refused before; the synthetic effect-program corpus is
  regenerated with the compiler's framing.

- `warp-core` and `echo-wesley-gen` require cap-std and cap-fs-ext 4.0.3, and
  the locked rustix is 1.1.6, fixing RUSTSEC-2026-0482 (a cap-primitives
  sandbox escape through a trailing slash) and RUSTSEC-2026-0486 (unsound
  rustix extended-attribute calls). rustix 1.1.6 requires libc 0.2.182 and
  linux-raw-sys 0.12. The isolated Echo–Keep experiment pins Keep
  `e316d71abd08`, the first first-parent Keep `main` commit that requires
  rustix 1.1.6, cap-std 4.0.3 and blake3 1.8.7; its library source differs
  from the previous pin only in those requirements and one platform-profile
  test. The
  provider-host test lockfile takes the same patched releases. No
  advisory exceptions are added. The provider package's `provider.digest`
  changes; consumers that pin it must update the pin. Component bytes are
  unchanged.

- pulldown-cmark is updated to 0.13.6, and `xtask` requires at least that
  version, fixing RUSTSEC-2026-0433 (quadratic parsing of nested image
  wikilinks). No advisory exceptions are added. The provider package's
  `provider.digest` changes; consumers that pin it must update the pin.

- Semantic-source admission requires all seven current auxiliary inputs and
  rejects the historical inventory without the source-closure input and binding.

- Bind generated DPO helpers to the current provider schema identity. The
  effectful conformance fixture and verifier use current canonical bounded-string
  identities and a Unit-erased obstruction binder; this grants no authenticated
  failure-payload authority. Keep incomplete-local refusal checks non-vacuous.
  Refresh the independently reproduced components, package carriers and digest
  checks together for the current compiler contract.

- Public read payload-variant witnesses record an explicit allocation budget
  and require allocation to be the only exceeded dimension in the retained
  original-allocation compiler refusal.

- Bounded-read relation judgments preserve closed variant helper-result and local
  identities, with bounded case/payload expansion in each independent provider.

- Public source-function witnesses verify and recycle disposable pure vendor
  copies between variants, so optional controls do not multiply retained inputs.

- Independent provider judgments and private pure/read runtime parsing accept
  U8 literals in the exact 0 through 255 domain, preserving existing scalar
  metering and rejecting malformed or cross-width helper values. Provider
  subtraction is restricted to U32/U64, matching the runtime's supported widths.
- Checked provider components and digest-bound publication assets carry the U8
  judgments after independent designated builds and structural promotion.
- Optional public source-function U8 controls compare matching old/new providers,
  exact repeated artifacts and actual pure/read runtime behavior. Read controls
  now test resource refusals explicitly.

- The public source-function witness recognizes Ambyte's specific source
  budget diagnostic followed by its CLI summary, while retaining rejection of
  unrelated diagnostics and executable artifacts on a refused build.
- Native lowerer, independent verifier and runtime helper judgments now accept
  raw byte constants, including empty and non-UTF-8 values, with exact length
  typing and materialization charges. Malformed payloads, extra fields and
  narrower declared result bounds still refuse. Checked lowerer and verifier
  carriers are refreshed from two independently reproduced designated builds;
  generated package assets retain their existing publication selection. The
  runtime retains its existing value-cell-plus-payload materialization meter.

- The generator selects the synchronous Wesley kernel without its unused async
  resilience dependencies, removing the affected Tokio/Ninelives chain from
  the workspace lockfile. The Markdown tooling dependency is updated to
  pulldown-cmark 0.13.5. No advisory exceptions are added.

### Removed

- The `echo-trace` and `echo-graph` crates. Nothing in the workspace used
  them. `echo-trace`'s null sink returned successful receipts with all-zero
  hashes. `echo-graph` served only `echo-dry-tests`' `SnapshotBuilder` and
  `DiffBuilder`, which nothing used and which are removed with it.
- `Engine::jump_to_tick`. It rewound the engine state without touching tick
  history or the last snapshot, so the engine contradicted its own ledger
  afterwards, and nothing called it. ADR-0010 already called for retiring
  generic global rewind helpers.
- `compute_state_root_for_warp_store`. Its documentation said
  `PlaybackCursor::seek_to` used it; nothing did, and it hashed a store
  without the reachability rule the state root applies.
- The crate-private `RetentionPolicy`, which nothing constructed and one of
  whose variants was documented to panic.
- `CodecRegistry`, `ErasedCodec`, `RegistryError` and
  `DecodeError::UnknownTypeId`. Nothing registered or looked up a codec.
  `Codec` and `AtomPayload::decode_with` are unchanged.
- `SchedulerKind::Legacy` and its scheduler. Nothing selected it, and no test
  compared it with the radix scheduler it was kept to check.
- The public `dynamic_binding` module (`StructuredRuntimeBindings`,
  `StructuredBindingRuntime` and related types). Nothing bound through it. Its
  vocabulary and refusal rules are kept in
  `docs/invariants/DECLARATIVE-RULE-AUTHORSHIP.md`.
- `audit_wal_release_readiness` and `WalReleaseReadinessGates`/`Report`. It
  combined booleans its caller supplied and checked nothing; the gate list is
  tracked in #858.

- Removed the provisional caller-authoritative causal-anchor API:
  `CausalAnchorRequest`, `CausalAnchorFact::from_request`, public admitted-fact
  fields, and raw admitted-identity constructors. Applications now submit a
  `CausalAnchorAdmissionRequest` and treat the returned Echo fact, receipt, and
  identities as opaque. This is an intentional breaking Rust API correction;
  preserving the old surface would let callers manufacture Echo authority.
- Removed the abandoned Method system: its workspace crate and `xtask`
  commands, checked-in backlog, cycles, retrospectives, status ledgers, process
  manuals, and generated task graphs. Current architecture now lives in
  canonical topics/specs/invariants, durable decisions live in ADRs, and live
  work/status lives in GitHub.
- Removed the superseded `docs/design/` packet corpus and the retired TTD
  counterfactual-creation invariant after promoting current doctrine into
  canonical topics, ADRs, architecture documents, specifications, and tests.
- Removed the remaining architecture drift/future packets and dated benchmark
  reports after preserving the retained-reading storage and proof boundary in
  ADR 0020. Benchmark instructions now keep methodology in source docs and
  measurements in generated artifacts and pull requests.
- Deleted zombie crates with no consumers (recoverable from git history):
  `echo-wasm-bindings` (browser demo kernel), `echo-ttd`, `ttd-protocol-rs`,
  and `echo-session-proto` (the TTD stack now lives with `warp-ttd`), plus
  `echo-config-fs` (desktop app-shell fossil) and the
  `packages/ttd-protocol-ts` generated consumer.
- Deleted `echo-app-core` (desktop app-shell fossil: toasts, prefs, config
  ports) and the `echo-dry-tests` in-memory config fake that existed only to
  test its trait; no other crate consumed either.
- Removed the unused `echo-wasm-abi::ttd` module and its public `PrivacyMask`,
  `SessionToken`, and `TtdError` exports after the owning TTD/session stack was
  retired. This is a breaking Rust API removal for unknown external consumers.
- Deleted `cargo xtask wesley` (existed only to sync the removed TTD
  protocol consumer artifacts).
- Deleted stale point-in-time audit reports under `docs/audit/` and
  `docs/audits/`.
- Removed the deleted crates from workspace members, CI clippy lanes,
  `det-policy.yaml`, `scripts/verify-local.sh`, and the unordered-ABI
  allowlist.
- Removed the VitePress docs-site toolchain from active repo tooling: npm
  scripts, Make targets, tracked docs-site config, the dead browser-open helper,
  and VitePress/Mermaid dependencies are gone.
- Removed the broken `warp-core/serde` feature and the gated `Serializable*`
  wrapper exports. `warp-core` no longer declares direct `serde`, `serde-value`,
  or `ciborium` dependencies; authoritative core serialization must stay in
  explicit canonical boundary encoders rather than general serde derives.
- Removed the legacy `ttd-browser` crate from Echo's active workspace. The
  release browser/runtime boundary now stays centered on `warp-wasm` and
  `echo-wasm-abi`; debugger session semantics and browser delivery adapters
  belong in `warp-ttd`.
- `docs/METHODOLOGY.md` — 5x Duty Model (never practiced; see graveyard).
- 17 unimplemented future spec files (see graveyard).
- `docs/march-16.plan.md` — stale planning scratchpad.
- `docs/plans/parallel-merge-and-footprint-optimizations.md` — superseded
  by design review.
- Old plans, book (LaTeX), and research artifacts. All remain recoverable from
  Git history.
- **`warp-ffi` crate deleted:** The C ABI integration path (`crates/warp-ffi`)
  has been removed. The C ABI approach was abandoned in favor of Rust plugin
  extension via `RewriteRule` trait registration and Rhai scripting. See
  TASKS-DAG.md #26 (Graveyard). This is a **BREAKING CHANGE** for any
  downstream code that depended on the C FFI surface.

### Changed

- `ContentAddressV1` now lives in one module, `warp_core::content_address_v1`,
  with content node ids, content and slot edge ids, and attachment digests.
  Effect admission and read evidence use it, replacing the inline hashing in
  derivation and `edict_effects::value_digest`. A duplicate outgoing
  (edge type, target) is refused rather than hashed. Identities are unchanged:
  a regression test admits ids captured before the move, and independent
  vectors, frozen hex and mutation postcards check the law without calling
  the module. A two-effect proposal, a content node with an edge from it, is
  admitted under independently computed ids, and admission refuses a content
  edge id computed for another target, a slot id from a content source, and a
  node id that omits an edge the same proposal adds. Edges already in
  ascending order are hashed without a copy, and admission sorts its own.

- An authored effect package no longer carries a single `obstruction_coordinate`.
  Its embedded exports declare every obstruction the program can return, and
  admission checks each arm against them. The effect-package shape exists only
  on this unreleased route, so it is amended in place; fixed-profile packages keep
  the field, and their bytes and identities are unchanged. The lowerer's effect
  publication no longer takes an obstruction input.

- The authored route names `echo.dpo@1.node-atom-read`'s failures by Ambyte ABI
  identifiers (`atomMissing`, `atomRequired`, `atomTypeMismatch`,
  `atomByteBoundExceeded`). One Echo-owned table, scoped to that intrinsic,
  translates each to the runtime tag Echo records; missing, unknown, repeated
  or tag-spelled names refuse the package. The bounded-read route is unchanged.

- `receipt_correlations_for_current_basis` compiles only where the trusted
  runtime host that calls it does, removing a dead-code warning from
  `trusted_runtime` builds without `native_rule_bootstrap`.

- Make current effect publication preparation available as a data-only check
  without trusted-host features, sharing the existing runtime checker while
  retaining private host helpers and gated authority constructors.

- Admit the current authored-effect envelope through the provider's owning
  operation-package schema, sharing current package fields with anchored
  operations and preserving kind-specific closure/projection requirements.
  Program verification and runtime authority remain separate checks.

- Added a pure current-format effect proposal serializer that preserves compiler
  bundle bytes and derives embedded artifact identities. Synthetic controls
  round-trip through the current runtime decoder; public producer integration,
  independent verification and effect execution remain unfinished.

- Required explicit bounded intrinsic-catalog bytes in authored-effect lowering
  configurations and reject catalogs that do not reproduce the selected
  target profile's owner-framed reference. This validates resource transport;
  authored-effect body lowering and execution remain unfinished.

- Provider configuration validation recognizes an explicit bounded declaration
  for the current authored-effect program kind. Graph schema and footprint-law bytes, identity
  recipe, resource limits and I/O budget are required. This declaration does not
  implement the public effect lowerer/verifier or grant runtime authority.

- Completed authored evaluations now retain their runtime owner's private
  authority through frame consumption. Patch derivation refuses foreign-owner
  completion even when program and parent coordinates match. This closes a
  substitution gap because equal reachable-state roots can conceal different
  detached store records. The authority is process-local and adds no wire format.

- Trusted runtime owners can privately derive counterfactual patches from
  completed authored evaluation at an exact unchanged full parent. Validation
  checks all five mutation forms, schema and identity rules, typed write laws,
  comparisons and endpoint presence while retaining evaluation and validation
  costs. Derivation does not apply the patch or enable scheduler, scoped-history,
  receipt/WAL or fresh-engine effect recovery.

- Authored mutation emission now follows the fixed effect contract: one step,
  64 write bytes plus atom payload for node/atom effects, or 128 write bytes for
  edges, and at most 1,024 emitted effects. Step/write/row admission is atomic,
  failed operations expose no partial buffer, and retained usage includes write
  charges even for Ensure intents that may later resolve without writes. This
  replaces the buffering prototype's incorrect deferral of emission charges.

- Completed authored evaluation now has one runtime-owned origin record binding
  its exact program, canonical input basis, actual result, mutation intents and
  recorded reads to the same parent. Whole authored evaluation requires an
  unused frame and stops further evaluation on success. Consuming completion
  refuses substituted input bindings, failed frames and read-export failures;
  result storage is borrowed during evaluation and moved into completion.
  Completion grants no installation or scheduler authority; the runtime owner
  independently validates its origin when deriving a private patch.

- Prepared authored programs can now emit all five typed mutation intents into
  private frames under the explicit graph-effects profile. Fixed input layouts,
  empty-record results and row reservations apply. Failed operations discard
  partial emission. Emission does not modify the frontier or derive a patch;
  the owner crossing separately resolves and validates intents. Physical
  allocation guarantees and durable scheduler execution remain unfinished.

- Runtime-bound private frames now evaluate prepared authored read/let/require
  programs through the shared expression evaluator and typed recording adapter.
  Exact footprint-law binding, graph-schema checks and cumulative component
  budgets apply; authored failures retain read dependencies and terminate the
  frame. Installed Action execution, the physical arena and decision recovery
  remain unfinished.

- Effect compiler bundles now require the pinned target profile and intrinsic
  catalog. Preparation checks catalog registration and concrete signature/fault
  agreement, then enforces the existing node/atom recording ABI independently
  of those declarations. Fresh pins cannot redefine 32-byte addresses or fault
  authority. Further intrinsic families, general signature unification, complete
  profile obligations and installed effect execution remain unfinished.

- Shared expression/helper inference now preserves nominal contract identity.
  Effect expressions cannot interchange equal representations across contracts,
  implicitly unwrap opaque values, or construct them from untyped literals.
  Nominal declarations must bind their own Core identity. Wire validation keeps
  the existing representation and value-metering rules; complete pure-main
  static typing, explicit construction operations and installed effect execution remain
  unfinished.

- Effect compiler preparation now authenticates imported Core type declarations
  in the selected lawpack namespace against pinned export definitions, including
  bounds, record fields, nominal contract names and unused declarations. Fresh
  pins cannot hide imported type redefinitions or unknown members. Named unsigned
  aliases now use the actual compiler's canonical width-kind encoding; the
  synthetic `Int`/`width` form and its decoder were replaced.

- Effect compiler preparation now shares the pure expression and helper checker
  for data values, predicates, effect inputs and results. Matching Core/Target
  bytes cannot hide wrong representations, unpublished calls or invalid helper
  arguments. Declared failure-arm constructors must preserve their exported
  failure authority class. Complete type/source authentication, nominal and
  intrinsic semantics, and installed effect Action execution remain unfinished.

- Effect compiler preparation now binds the declared lawpack's exports and
  adapter bytes and checks each lowered intrinsic and failure arm against that
  adapter. Fresh artifact/package pins cannot hide a swapped failure tag or a
  substituted intrinsic name. The sole compiler bundle now includes lowering
  artifacts; source-to-Core proof, full intrinsic signatures and execution
  remain unfinished. The inconsistent retained raw capture refuses; positive
  correspondence tests use an explicitly repinned synthetic chain.

- Effect compiler preparation now checks ordered Core/Target IR node
  correspondence and exact lexical local identities. Fresh artifact/package
  pins cannot hide altered inputs, effects, predicates, failure reasons,
  definitions, or instruction order. Source and lowered failure-arm values
  must correspond without duplication, and obstruction locals stay scoped to
  their arms. One relation validator replaces the former ID-only order check;
  full typing, complete intrinsic signatures and execution remain open.

- Authored-effect payloads now bind a single canonical compiler-artifact bundle
  containing Core, ordered Target IR and exports. Fresh package pins cannot
  admit opaque bytes, false artifact identities, a different selected operation
  or output type, inconsistent Core/Target metadata, or invalid instruction
  ordering. This replaces the opaque-byte placeholder; full instruction
  semantics and authored-effect Action execution remain unfinished.

- Invocations now use one `EchoOperationInvocation`, codec, owner policy and
  admitted token for fixed and authored-effect program kinds. The current
  schema has an explicit kind and no invented anchor for effects; historical
  invocation schemas and the duplicate effect decoder were removed. Owner
  admission checks installed meaning, independent grants, all budget axes,
  canonical input binding and the actual exact parent. Authored-effect Action
  execution remains unfinished and refuses explicitly.

- Installation now uses one `InstalledEchoOperation`, runtime-owner API, engine
  catalog, retained record codec and recovery collection for all program kinds.
  The duplicate effect installation module and schema-version dispatch were
  removed. Lawpack evidence is optional for installed programs and receipts;
  current receipt hashes bind its presence explicitly. Uncertain WAL errors
  reconcile the exact installation evidence before registry publication.

- Package admission now uses one runtime-owner method, opaque
  `AdmittedExecutableOperationPackage`, validator and evidence identity recipe
  for all supported program kinds. Version-specific admission methods and the
  duplicate effect token/module were removed. Installation and retained recovery
  consume the common checked evidence; this does not grant invocation rights.

- Operation publications now use one `ExecutableOperationPackage`, one
  `EchoOperationProgram` sum and one semantic closure. Fixed and authored-effect
  program kinds share the current package/program schemas and identity domains;
  the former V2 package type and decoder were removed. Program-kind validation
  requires real lawpack bindings for fixed programs and forbids them for authored
  effects. Invocation consolidation is complete; authored-effect Action execution
  remains unfinished.

- Recovery certificates now use one current operation-index recipe for empty,
  installation-only, receipt-bearing and Action-bearing histories. It binds
  count-prefixed retained sections, canonical installation ordering, and causal
  receipt/outcome ordering. Historical index recipes and conditional switches
  were removed; this does not consolidate the remaining package formats.

- Operation package admission now uses one `EchoOperationAdmissionPolicy`,
  one structured refusal contract, and shared authority/operation/budget checks.
  Version-specific policy definitions were removed; runtime entry points,
  retained recovery, compiler tooling, tests, and allocation witnesses use the
  current API directly. Package and installation format consolidation remains
  separate work.
- A Core without a function table that contains `core.bytes.slice` or
  `core.integer.subtract` is now judged in full by the lowerer and verifier,
  including its declared budget, as addition already was. Previously such a
  Core skipped that judgment, so an unproven runtime slice was not refused
  before installation. Jim's retained leaf-slice package declares a 1 MiB step
  budget, 93 steps below Echo's worst-case charge for slicing its whole 1 MiB
  operand, and is now refused until it declares an adequate budget.

- Provider semantic declarations now support explicitly bounded Core byte
  aliases, including exact 32-byte identifiers. Byte aliases participate in
  bounded record graphs and generate canonical lawpack type definitions.
  Inverted ranges, malformed bounds, recursive records and claims on Ambyte
  Core type identities refuse before artifact generation.

- An engine keeps the state root's working memory across commits. Once that
  memory has grown to the reachable graph, a commit's state-root hash
  allocates nothing, except when the membership table falls back to the
  original ordered walk (node ids that collide pathologically, or more
  reachable nodes than a `u32` position can name), which allocates as before.
  The hashed bytes are unchanged, and the state root is independent of the
  scratch's history. The memory is reused, not bounded: it keeps its peak size
  (about 144 bytes per reachable node, plus 8 bytes per edge of the largest
  reachable edge bucket) until the engine is dropped. Before,
  every commit allocated in proportion to the reachable graph (about 4 MB at
  16,000 reachable entities). Reachability finds each node once, with one
  membership probe per edge, then sorts once: O(edges + n log n) at any graph
  depth. A traversal that falls back to the ordered walk costs
  O(edges log n). Commit time is still proportional to the reachable graph, because the
  state root is defined as one hash over it. The membership table is a
  hand-written hash table; `ban-nondeterminism.sh` now flags such tables, and
  this one carries a narrow waiver stating why it cannot affect output.

- `IngressEnvelope::to_retained_bytes_v2` is now `to_retained_bytes` (#880).
  It writes `EINGR002`, byte for byte as before, for an envelope without a
  Continuum occurrence, and `EINGR003` for one with an occurrence.
  `from_retained_bytes` reads `EINGR001` to `EINGR003` (and, from #885, `EINGR004`).
- Commit hash v3 binds a tick's receipt digest, and through it the tick's
  attribution section, into the tick's commit identity (#873). Every new
  scheduler tick's receipt is commit-bound (receipt format 4, retained as
  `EPRV0003`) and committed with v3. Legacy ticks (`EPRV0001`), ticks
  attributed before commit binding (`EPRV0002`) and engine-direct commits keep
  v2, so existing history and golden vectors are unchanged. An explicit format
  marker, not the presence of attribution, selects the version
  (`compute_commit_hash_for_receipt`), and retained-commit validation and
  replay recompute it, so altered attribution, or a stripped binding, no longer
  validates under the original commit.
- Causal receipt history walks retained ticks and treats each tick's committed
  attribution as the authority, with the correlation index as a checked cache.
  A ticketed submission a tick attributes but no correlation records is
  `AttributedSubmissionUncorrelated`, even when every correlation of that tick
  was lost; a correlation the tick does not attribute is
  `UnattributedCorrelation`. Pages bound inspected ticks and records as well as
  returned entries, can resume inside a tick, may return nothing and still
  continue, and report `CausalReceiptHistoryCompleteness`, which is
  `UnestablishedForLegacyTicks` when a page read a tick without attribution.
  The plain-tick attribution seal groups receipt entries by scope once
  instead of scanning them per submission: `O(r log s + n log s)` for `r`
  entries, `s` distinct scopes and `n` submissions, down from `O(n·r)`.
  `docs/topics/SubmissionAttribution.md` documents the feature (#873).
- Outcome lookup reads a tick's attribution section when it has one. A
  submission's outcome then comes from the receipt alone, so it no longer
  depends on the other correlations of the same tick surviving, which the
  positional rule for Action ticks required. A submission that no rule
  matched is reported as `IntentOutcome::NoMatchingRule` with its receipt
  coordinate instead of as missing evidence. Legacy ticks keep the positional
  rule (#873).
- `ProvenanceStore::commit_summary` returns one tick's commit reference,
  global tick and receipt digest without copying its patch or outputs. The
  in-memory stores answer it, and `parents`, by reference instead of cloning
  the whole entry, and causal receipt history now uses it for every
  retention check. Implementations that only provide `entry` get a default
  that reads the entry, so they keep working unchanged (#873).
- Executable-operation Actions decided after their origin tick can commit
  when their dependencies are corroborated as unchanged (#837). Before, any
  commit in between obstructed every waiting Action with `BasisChanged`, so a
  head committed at most 64 Actions per frame. This applies to compare-and-set
  and create-if-absent Actions whose target and observed nodes are in the root
  warp, whose origin is a coordinate retained in history, and whose target and
  observed slots no tick wrote between origin and parent. A value that was
  changed and restored, and every other Action, keep the whole-frontier rule.
  Receipts keep the origin basis; recovery recomputes the rule from history.
- The topology-intent, checkpoint-publication and materialization-outbox
  transaction builders and the strict object-store validators are available only with `host_test`. No production
  path used them; the hardening tests that exercise those record kinds now
  require `host_test`, as CI already ran them.
- Operation-context refusals name the lifetime limit. A WAL root retains at
  most 1,024 observations and 4,096 request bindings over its whole life,
  because contexts are never retired; each limit refuses only its own kind,
  including after reopening. The refusals now say so instead of "context
  admission limit reached", and the limits are named constants. Retirement
  is a design question (#854).
- Filesystem recovery work is counted on the store. The public free function
  `causal_wal::filesystem_recovery_work()` and its thread-local counter are
  removed; use `FilesystemWalStore::recovery_work()` or
  `TrustedRuntimeWal::filesystem_recovery_work()`, which return
  `FilesystemRecoveryWork { scans, frames }`. `ECHO_WAL_PROFILE` now reports
  the host store's counts, which start at zero when the store opens, rather
  than cumulative counts for the thread. `recover_filesystem_store` counts
  nothing.

- `ExecItem` constructors require an explicit canonical evidence sequence.
  Manually assembled work units no longer silently reuse a per-rule match
  index as the execution sequence. Engine callers pass the existing batch-wide
  enumeration directly, preserving scheduler order.

- Echo and Ambyte share exact `bunny-num` 0.6.0 for the canonical signed Q32.32
  foundation. `warp-math` exposes Bunny's checked type and delegates existing
  `DFix64` arithmetic and motion conversions while preserving saturation,
  ties-to-even, raw payload bytes, and the separate legacy ABI truncation policy.
  This does not add fixed-point language syntax or runtime operation profiles.
- The general Rust toolchain and numerical consumer MSRVs are 1.96.0. Independent
  leaves and authenticated provider component producers retain their explicit
  1.90.0 policy; the outer component driver uses 1.96.0. The MSRV guard also
  validates a final policy row without a newline and reads package MSRVs only
  from `[package]`, excluding metadata. The standalone host witness selects
  Rust 1.96.0 locally, and the guard rejects a missing or stale nested pin.

- Public installed-contract evidence fields on runtime ingress, receipt
  correlation, outcome, and WAL state-delta carriers now use
  `Option<InstalledInvocationEvidence>` instead of
  `Option<ContractEvidenceIdentity>`. This is an intentional pre-1.0 source
  compatibility change: legacy callers wrap with `LegacyContract` or `.into()`
  and inspect with `legacy_contract()`, while provider callers inspect
  `provider_v1()`. The enum is non-exhaustive to match the extensible wire-tag
  family, so direct downstream matches require a wildcard arm. The legacy tag-1
  WAL encoding remains byte-identical.
- The public `RuntimeError` enum now includes
  `InstalledContractIntentKindMismatch` and
  `UnsupportedInstalledProviderContractMutation`, and the public
  `ContractInverseObstruction` enum now includes `ProviderTargetUnsupported`.
  These are intentional pre-1.0 source-compatibility additions: downstream
  exhaustive matches must handle the new variants (or use an appropriate
  wildcard arm).
- `echo-wesley-gen` now follows Wesley's operation-neutral adapter names:
  `import_runtime_optic_artifact(...)` accepts `OperationArtifact`, and
  `import_registration_descriptor(...)` accepts
  `OperationRegistrationDescriptor`. Source consumers using Wesley's former
  `OpticArtifact` or `OpticRegistrationDescriptor` names must update when they
  adopt the corresponding Wesley 0.3 prerelease; Echo's runtime-local optic
  artifact types and handles are unchanged.
- Provider semantic-source, generation-input, and contract-pack `Display`
  diagnostics now render explicit kebab-case failure labels instead of Rust
  `Debug` variant spellings. Typed error enums remain the programmatic
  contract, while human/CLI diagnostics no longer move when Rust variants are
  refactored.
- Restored the durable ADR 0001–0011 namespace and moved the post-Method
  decisions to ADR 0012–0019, preserving the meaning of existing source
  citations. CI now rejects missing, duplicate, non-contiguous, unindexed, or
  collided ADR identifiers.
- Recorded the WSC, CAS, semantic reading identity, and optional proof boundary
  as ADR 0020 without carrying forward the source packet's implementation
  roadmap or application-specific checkpoint design.
- Replaced the opaque numeric determinism claim-pack generator with an honest
  gate over upstream job results and exact artifact payload presence. The
  executable suites remain the authority for what passed.
- Replaced the frozen root architecture and advanced guides with explicit
  supersession signposts to the living no-graph architecture, topics,
  specifications, invariants, and ADRs.
- Echo 1.0 release eligibility now depends only on Continuum participant
  conformance, networked causal suffix exchange, and release integrity. Ambyte,
  `jedit`, and any particular generated package remain downstream compatibility
  work and no longer gate the Echo release.
- Echo 1.0 planning references now point at the cross-repository Continuum
  Stack Convergence Project instead of the retired Echo-only Project.
- Local `scripts/verify-local.sh full` now treats broad Cargo test lanes as
  GitHub Actions-owned by default, while keeping a maintainer opt-in through
  `VERIFY_LOCAL_FULL_TESTS=1` for intentional local full-suite runs.
- `warp-core` renamed the generated contract package host API from
  `install_contract_package(...)` to `register_contract_package(...)` so the
  trusted-runtime boundary reads as explicit runtime-owned registration instead
  of process-global installation.
- `warp-core` sealed braid member lookup now requires authority-bound sealed
  query material, redacts non-public blinding material from debug output, and
  keeps hidden-member commitments stable across parent frontier movement.
- `warp-core` settlement planning now rejects non-`Shared` strands before
  producing import candidates. Author-only/debugger strand suffixes can remain
  real causal work, but they cannot enter base shared history without an
  explicit shared admission posture. Settlement compare remains local
  revelation/inspection only: it can inspect a locally held strand suffix
  without promoting, planning, admitting, or settling it.
- `warp-core` settlement plural artifacts and retained braid shells now carry
  the source strand posture instead of hard-coding author-only posture for
  shared settlement records.
- Local determinism tooling now fails closed around
  `scripts/check-warp-core-serialization-boundaries.sh`. The serialization
  boundary guard is mandatory, runs through `bash` rather than executable mode,
  works without `rg`, rejects table-form serde/ciborium dependencies, and
  blocks direct, grouped, multiline, or aliased canonical ABI serialization
  imports outside explicit `warp-core` boundary modules.
- The nondeterminism guard now shares the same `rg`/Perl fallback scanner,
  supports `DETERMINISM_FORCE_NO_RG=1` regression coverage, catches namespace
  imports and alias calls for `std::env`, `std::fs`, and `std::process`, bans
  `std::thread::available_parallelism`, and replaces file-wide allowlists with
  rule-scoped waivers for build/native filesystem boundaries and test fixtures.
- `warp-core` engine and scheduler state now use ordered `BTreeMap`/`BTreeSet`
  storage instead of `HashMap`, `HashSet`, or `FxHashMap` in deterministic core
  paths. WAL filesystem tests also recreate stale deterministic fixture roots
  before use so previous local residue cannot change the test outcome.
- `warp-core` engine construction now defaults to deterministic serial
  execution instead of reading `ECHO_WORKERS` or host CPU availability. Callers
  can still opt into parallel execution explicitly with
  `EngineBuilder::workers(...)` or worker-count constructors.
- `echo-cli wal submission-posture` now exposes generic read-only recovery JSON
  for one submission id and canonical envelope digest. The output reports retry
  posture, recovered submission posture, receipt digest, and ticket digest
  without importing any application nouns into Echo.
- Runtime WAL-backed scheduler ticks now roll back all tick WAL evidence from a
  failed multi-head scheduler pass, treat missing or mismatched receipt
  correlation evidence as an invariant error instead of a normal obstruction,
  and bind runtime recovery certificates to rebuilt submission and receipt
  indexes.
- `warp-wasm` no longer contains the legacy Stack Witness 0001
  `createBuffer`/`replaceRange`/`textWindow` shortcut. QueryView requests now
  route through the generic installed contract observer boundary only; without
  an installed observer, WASM `observe(...)` returns `UNSUPPORTED_QUERY`
  instead of materializing hardcoded text bytes.
- `warp-core` structured binding tests no longer use rope/text-shaped fixture
  names. The executable examples now exercise generic authored scopes, heads,
  segments, and markers so core test fixtures do not imply built-in editor
  semantics.
- The canonical pre-push hook now runs the narrowest changed-file Rust witness
  instead of reusing the broader local PR gate. Rust module edits map to exact
  `cargo test -p <crate> --lib <module>::tests` slices, integration-test edits
  map to exact `--test <target>` invocations, and tooling edits stay on local
  shell smoke checks. Broader clippy, rustdoc, package, and workspace coverage
  remains available through `make verify-pr`, `make verify-full`, and CI. The
  selector now avoids fake zero-test module filters for source files without
  inline tests, maps `src/bin/*.rs` edits to exact binary targets, and preserves
  required features for gated integration tests.
- Deterministic math now lives in a slim `warp-math` workspace crate.
  `warp-core` keeps the existing `warp_core::math::*` compatibility surface as
  a re-export, while `warp-geom` depends directly on `warp-math` instead of
  pulling in all of `warp-core`. Math-only integration tests, deterministic
  trig golden vectors, PRNG golden regression, and the LUT generator moved with
  the math crate.
- CI and local verification now split broad clippy coverage into explicit
  library, binary, and selected integration-test lanes instead of invoking one
  monolithic cargo pass. The `warp-core` runtime inbox test target is now an
  explicit lint lane with the same `native_rule_bootstrap,host_test` features
  used by the ticketed-ingress regression suite.
- Local verification now treats rustdoc warnings as CI-owned by default.
  `scripts/verify-local.sh` skips local rustdoc lanes unless
  `VERIFY_LOCAL_RUSTDOC=1` is set, keeping pre-push and full local gates focused
  on faster edit-loop witnesses while preserving CI rustdoc coverage.
- Tooling-only full verification now selects focused hook regression scripts by
  changed file family, so a `scripts/verify-local.sh` edit runs the verify-local
  hook regression without also running unrelated runtime-schema, PR-status, or
  timing hook tests.
- Local hook regression tests are now CI-owned by default. The local full gate
  skips hook tests unless `VERIFY_LOCAL_HOOK_TESTS=1` is set, and the opt-in
  hook-test lane clears verifier override variables before launching nested
  hook regressions.

### Added

- Echo's provider lowerer and verifier judge authored effect programs
  themselves before publication and installation: artifact binding, adapter
  authorization, each effect's intrinsic ABI and version-scoped failure
  contract, declared obstructions, Core and Target IR correspondence, and
  typing, proven ranges and the declared Core budget under each component's
  own static cost model, which does not bound the runtime's meter.
  `effect_publication::judge_effect_program` and
  `encode_effect_publication` refuse unsafe programs with
  `UnsupportedProgram`. `effect_package::verify_effect_package` also refuses a
  package whose envelope, fixed profile or schema identities the runtime would
  not admit, and a package whose Core, canonical meaning, Target IR, exports,
  operation, output type or footprint contract names another program. As in
  the runtime, each input constraint is judged with no facts before any of
  them proves the body; an effect's result is exactly its ABI type; an
  evaluation basis is 32 bytes; a type table has no `Int` kind and its nominal
  entries have exactly their kind, contract and representation; each failure
  is declared once; every emitted
  mutation is charged the 280-byte row the runtime reserves for it and every
  read the records it keeps; every failure payload must fit the output
  ceiling; and a body emits at most 1,024 mutations. A retained corpus
  generated by warp-core pins the verdict all three judgments reach.
- The lowerer's and verifier's Core type readers accept an unsigned width named
  directly in a type table (`{ kind: "U32" }`), as Core and the runtime do.

- Runtime-owned installation retains exact policy and package evidence in the
  current WAL catalog and restores all program kinds through one fresh-host
  recovery path. Conflicts and failed WAL appends publish no registry entry.
  Installation recovery does not authorize or execute effects.

- Runtime-owner package admission checks independently pinned publication,
  operation, authority profile and budget policy, retaining checked
  admission evidence under one shared recipe. Restricted application handles cannot admit packages.
  This does not install or execute an effect program or grant invocation rights.

- V2 invocation preparation binds canonical application input to its recorded
  basis, selected package and operation, and checks declared input and budget
  ceilings. It retains the V1 parent format without granting authority or
  establishing frontier freshness.

- Current effect publication preparation binds exact package/program bytes, validates
  profile and Target IR equalities, and decodes the program's schema and exact
  footprint-law contract together. This does not admit, install or execute the
  effect program; all program kinds use the shared current publication codec.

- Strict executable graph-schema preparation validates content/mutable node
  addressing, node/atom compatibility and edge endpoint-type relations with
  exact canonical shapes and ordered sets. It grants no graph access or Action
  admission authority.

- Typed private frames can export bounded canonical read-set images while
  preserving their runtime parent and evaluation accounting. The aligned row
  format has explicit wire ordering, typed absence, value digests and packed
  range pairs. An allocation-free borrowed validator refuses malformed framing,
  padding, duplicates and ranges. This does not add receipt/WAL formats,
  authenticated effect admission or a physical interpreter arena.

- Runtime-bound private frames can bind strict typed read laws. Actual node and
  atom types authorize present values, named types authorize absence, and
  descended reads witness authorized alpha-portal chains before target access.
  Typed ranges retain whole-bucket limits and untyped entry points cannot bypass
  a bound law. This remains host-private evaluation without a new admitted
  effect profile, persisted read image or mutation authority.

- Runtime-bound private frames interpret existing compiled node-atom reads with recorded presence/absence dependencies, shared metering and host-selected apertures. This does not admit a new authored-effect profile.

- Bind private effect evaluation frames to the runtime-selected writer and exact commit parent, refusing substituted histories even when reading coordinates match.

- Trusted-host range-read sessions record real source-node and range values at
  an immutable basis, including absence and empty ranges. They reject forbidden
  types before access and charge whole buckets before inspection. This is read
  infrastructure for the unfinished authored-effect interpreter, without new
  installation or mutation authority. Read storage reservations now have a
  fixed ceiling, atomic charging with I/O and explicit host-allocation faults.
  A trusted-host evaluation frame now shares cumulative work and storage with
  the real pure interpreter, preserves each component's local ceiling and stops
  after failure. Existing standalone APIs retain their accounting behavior.
- Runtime operands for `core.bytes.slice` and `core.integer.subtract` under
  Ambyte's proven-range rules. The lowerer, the verifier and the native helper
  checker each require a dominating fact (an input constraint or an earlier
  conjunct of the same `all`) for `start <= end <= len(bytes)` or
  `right <= left`; conditional predicates, negations and later conjuncts prove
  nothing. The bounded-read relations type both calls, so a read guard such as
  `at <= len(text) && isUtf8(slice(text, 0, at))` verifies, and short-circuit
  evaluation sends an out-of-range `at` down the authored path. Slices are now
  typed `Bytes<max=N>`, as Ambyte types them, rather than narrowed for literal
  offsets, so `isUtf8` of a literal slice type-checks.

- Bounded pure evaluation executes Ambyte's `core.bytes.count` (edict#269):
  raw single-byte counting with a structurally checked one-byte constant
  needle and one complete scan charged. The lowerer and verifier type it
  independently, including on the bounded-read route, and their addition
  proofs bound it by the operand's byte maximum, resolving named byte types
  through the module's type table. A count triggers that judgment even in a
  Core without source functions or additions, so its scan is always charged
  against the step ceiling. A binding whose value is an addition reuses the cap
  its no-overflow proof established instead of recomputing it. Proven unsigned bounds now
  travel through let bindings in intent and helper bodies, so Jim's
  `lineCount = lineBreaks + 1` is proven.

- Bounded pure evaluation executes compiler-produced U32/U64 addition with
  checked width bounds and ordinary work/value-storage charging. Independent
  native provider judgments require same-width operands and a dominating
  no-overflow proof, including legacy Core without a function table.

- Experimental feature `application_root_profile` (M2, off by default, implies
  `application_root_shadow`): a worldline registered with
  `WorldlineState::with_commitment_profile(CommitmentProfile::ApplicationRadixV0)`
  commits `H("echo.state-root.application-radix.v0" || application_root)` as
  its `state_root` instead of walking the graph. Replay, readings at earlier
  coordinates, forks, initial boundaries, imports and WAL recovery verify
  under the worldline's profile; a history replayed or recovered under the
  other profile fails. Worldlines default to `LegacyReachableV1`, whose roots,
  commit hashes and receipts are unchanged.

- Experimental feature `application_root_shadow` (M1, off by default): an
  incremental application root over every node, edge and attachment record of
  a worldline state, kept beside the legacy state root, which it neither
  replaces nor changes. It uses the `echo.application-root.radix.v0`
  compressed radix trie, advances from each commit's complete write set, and
  survives rollback, replay and forks. `WorldlineState::application_root`,
  `application_opening` and `verify_application_opening` expose the root and
  membership and absence openings.

- Outgoing-edge range claims retain source WARP, source node and edge type in
  footprint union and scheduler reservation, including observed empty ranges.
  Range-bearing operation footprint identities bind both range axes separately;
  footprints without ranges keep their V1 identities. Range slots survive patch
  identity, retained provenance and native Tick input/output metadata. Historical
  host range readings replay a selected prefix and preserve edge relabeling,
  movement and deletion. This does not implement the authored operation effect
  bridge.

- Native Edict provider judgments accept the distinct bounded source-closure
  artifact, preserve its identity and refuse mixed or relabelled source forms.
  An explicit generation variant carries its owning schema binding; generic
  bounded-read decoding rechecks the source domain and every retained unit.

- Explicit Ambyte source-module contract publication admission pins the exact
  upstream CDDL/manifest pair and validates its source-closure envelope without
  changing existing publication selections or enabling executable module support.

- Bounded pure Ambyte evaluation accepts compiler-produced byte constants with
  raw octets and ordinary deterministic value-copy charges. Closed shape checks
  reject text payloads and extra fields. A retained public compiler package and
  separate accepted report exercise literal output and evaluation budgets.
- Causal intents get an identity recipe that a plain intent cannot alias
  (#885). Under the original recipe a plain intent could reproduce a causal
  intent's hash input exactly and take its ingress and submission IDs. New
  causal intents are identified by `"echo.ingress.causal.v3\0" || ...`, record
  `IngressIdentityVersion::SeparatedCausal`, and are retained as `EINGR004`.
  `EINGR001` to `EINGR003` decode exactly as before, as `Original`. A resend of
  a causal request accepted before this change resolves to its original
  submission when its retained envelope states the same request, and is staged
  with that envelope; an alias is not a match. Missing legacy material is
  `OriginalIngressIdentityUnverifiable`, a request with both identities is
  `IngressIdentityAmbiguous`, and new admission in the original causal recipe
  is `OriginalCausalIdentityNotAdmissible`.
- A strand inherits the Continuum occurrences decided in its causal past
  (#886). Redelivering such an occurrence to the strand returns
  `AlreadyPresentInInheritedHistory` (from `submit_intent` and `ingest`)
  naming the original submission, its head, the fork basis and its receipt
  when ticketed; nothing is admitted and no acceptance is written.
  `IntentSubmissionHandle` reports it as a duplicate with `inherited_through`
  set. Reusing an inherited occurrence key for other material is an
  occurrence conflict. Occurrences undecided at the fork basis, or decided
  after it, are not inherited. Nested forks and restart preserve this.
- Restoring committed history without the witnessed submissions it accounts
  for no longer reopens admission (#887). `restore_causal_runtime_history`
  keeps the restored worldline readable, but `submit_intent`, `ingest` and
  ticketed staging fail with `RuntimeError::AdmissionCoverageUnestablished`
  until the trusted host attests, after WAL recovery, that the witnessed
  submissions and receipt correlations it restored are its complete acceptance
  and decision logs. The attestation releases a worldline only when every
  submission its ticks attribute has retained material, and it covers only the
  restores made before it; final graph state is never treated as evidence of
  a decision. Before this, a runtime rebuilt from history alone accepted a resent
  request as a new one, and `ingest` could re-queue a request an unticketed
  tick had already decided. Normal host recovery is unaffected.
- Echo preserves Continuum occurrence identity at admission (#880).
  `IngressEnvelope::continuum_occurred_intent` binds an intent to a
  `ContinuumOccurrence` (Continuum's occurrence key and applied digests), and
  the occurrence key is hashed into the ingress ID. Two occurrences of
  identical content are two submissions with their own decisions and
  attribution; redelivering an occurrence returns its existing submission; and
  reusing an occurrence key for other content, applied intent or writer head on
  the same worldline is refused with
  `RuntimeError::ContinuumOccurrenceConflict`. All three hold after restart:
  such envelopes are retained as `EINGR003` and the mapping is rebuilt from
  them. Local submission identity is unchanged, and envelopes without an
  occurrence are still retained as `EINGR002`.
  Restoring retained material that changes a submission's occurrence is
  refused and changes nothing. After record-only replay, which restores
  submissions without envelopes, occurrence admission on that worldline fails
  with `RuntimeError::ContinuumOccurrenceCoverageUnavailable` until the
  envelopes are restored. `ContinuumOccurrence::from_occurred_digests` checks
  that an `occurredDigest` binds its occurrence key and applied digest; it
  does not authenticate the issuer or check the applied digest against the
  intent bytes.
- Every new scheduler tick commits an attribution section in its tick
  receipt: one record per accepted submission the tick decided, naming the
  receipt entries that carry its decision, or recording that no rule matched
  it. Plain ticks and Action ticks seal it from their own batch, and refuse to
  commit when a decision and the receipt disagree; a direct host commit, which
  decides no submission, records an empty section. Every new tick's receipt is
  also commit-bound: receipt format 4, retained as `EPRV0003` (see the commit
  hash v3 entry). Receipts attributed before commit binding (format 3,
  `EPRV0002`) and receipts without a section (format 2, `EPRV0001`) are read
  byte for byte, so existing history replays unchanged and a legacy history can
  be extended by attributed ticks (#873).
- `warp-core` trusted applications can now traverse bounded causal receipt
  history at an explicit worldline frontier in either canonical direction
  (#660). Echo-issued continuation cursors bind worldline, basis, direction, the
  next tick and the last submission returned within it; each entry includes witnessed submission identity,
  contract evidence, canonical parent receipts, and any typed inverse
  derivation. Filesystem recovery returns identical pages without a
  process-local history authority, while missing, duplicate, or inconsistent
  retained evidence produces typed obstructions instead of truncated history.
- `submit_bound_echo_operation_request_v1` submits the Action bound to a
  logical request and durably links the request to that submission;
  `echo_operation_request_outcome_v1` returns the linked submission and its
  recorded outcome, live and after reopening (#854, R1). The link is retained
  after durable acceptance; a retry after a failure between the two completes
  it, and a second submission of one request to another head is refused.

- `ActualFootprint` records the graph resources an execution actually touched
  and compares them against a declared `Footprint`, returning the existing
  `ViolationKind` vocabulary in a deterministic axis order. Footprint
  enforcement previously answered "was this access declared?" and forgot, so
  the soundness relation `Actual ⊆ Declared` could only be observed as a panic
  and never evaluated as a value. `ActualFootprint::from_ops` derives the write
  axis from an emitted op sequence using the same extraction as enforcement, so
  a recorded write set and an enforced write check cannot disagree. Cross-warp
  and instance-level concerns are deliberately excluded: they are scope and
  authority questions the guard already reports, not footprint-subset
  questions. The read axis is recorded as accesses happen through
  `ExecutionGraphView`; it cannot be reconstructed from emitted ops.
- `ExecutionGraphView` is the executor-only capability that records what an
  execution actually read. `GraphView` could not grow a recorder: its accessors
  take `&self`, so mutating a borrowed accumulator would need interior
  mutability, which its contract forbids and which would cost it `Sync` — and
  `WorkUnit: Sync` is required for workers to borrow the shared unit slice.
  Moving the mutable execution frame rather than the declared guard into
  exclusive worker ownership makes `&mut self` sufficient, so no lock, no
  `UnsafeCell`, and no manual `Sync` are involved, and `GraphView` and
  `WorkUnit` are untouched. Accessors record before consulting the guard, so
  the access that trips enforcement is already in the transcript when the panic
  unwinds; recording afterwards would retain an actual footprint missing its own
  counterexample. The recorded axis mirrors enforcement exactly — `edges_from`
  records a node read, because declaring a node grants its outbound adjacency —
  and an absent resource is still a recorded coordinate, so a rule cannot probe
  undeclared coordinates for free by picking empty ones.
- `ActualFootprintPosture` states what a footprint record is entitled to claim.
  An empty violation set means "the declaration covered the execution" only when
  the lane both recorded and enforced; from an unobserved lane it means only
  that nothing was compared. `read_axis_is_complete` keeps that difference
  legible, so an empty read axis from an unobserved lane reads as _unknown_
  rather than as _this execution read nothing_, and only `RecordedAndEnforced`
  may ground an admitted falsification witness. `build_footprint_posture` caps
  every lane by the enforcement the binary actually compiled.
- `ObservedExecuteFn` and `RuleExecutor` route native scheduler execution through
  one worker-local evidence core. Native and generated contract-host executors
  receive `ExecutionGraphView`; the frozen provider-v1 callback remains an
  explicit legacy `GraphView` ABI and can never manufacture a complete read
  axis. `ExecutionFootprintEvidence` retains one canonical record per executed
  Action on `Engine` and `WorldlineState`, including the emitted write set when
  the executor or read guard unwinds. Records are keyed before worker dispatch
  and sorted independently of worker claim or completion order. Successful,
  panicking, legacy, generated-consumer, provider-v1, and worker-count-invariant
  witnesses complete stage 2 of the falsification roadmap without exporting
  `FootprintGuard` or weakening its ordinary panic path.
- Differential tests run the recorded write set and the enforced write check
  against the same ops and the same declaration, closing an assumption the
  design had only asserted. They also pin the two deliberate disagreements:
  cross-warp emission and unauthorized instance ops are scope and authority
  failures that the recorder declines to report as footprint-subset failures,
  so a reducer cannot hop between bug classes by conflating them.

- `submit_intents_with_runtime_wal_ack` accepts several intents and returns after one storage sync has made all of their acceptance transactions durable. Each intent writes the same acceptance transaction as a single submission, so recovery is unchanged. No acceptance of a batch counts as durable, or can be scheduled, before that sync succeeds. A failed batch acknowledges nothing. If the runtime refuses an intent before anything is written for it, the intents before it stay accepted and are synced. If an append or the sync fails, the call's intake is rolled back and the WAL refuses further work with `StorageFailed` until it is reopened.

- `SlotWriteIndex` resolves the value of one node, edge or attachment slot at a tick cursor from tick patches and the initial boundary, without materializing a graph or replaying unrelated ticks. It indexes the operations that wrote each slot, including values cleared by node, edge and instance deletion, and truncates in proportion to the ticks removed. A reader is bound to the exact patches the index was built from by patch digest, and truncation refuses patches that are not the indexed suffix. It is a derived reading aid; the runtime does not use it yet.

- Native projected compare-and-set invocation encoding retains canonical application input and statically binds the expected attachment-value digest. The native lowerer and the structurally separate verifier reconstruct CAS-specific profiles and reject rebound digest paths or under-budget configurations. Generated schema, reproducible components and a retained public Ambyte compiler build establish package production. The retained compiler package now has scheduler execution, pending/committed Action recovery, stale-digest noncommit recovery and typed refusal witnesses. `EchoOperationInvocationV1::anchored_node_attachment_compare_and_set_with_application_input` and `ExecutableOperationPackageV1::with_compare_and_set_application_result_projection` construct the projected forms without byte editing.

- The trusted executable-operation host can retain two native alternative strands,
  continue a losing strand under new observations, and recover its fork ancestry
  and operation outcomes from the WAL. Application selection records do not
  imply merge or promotion.

- Bounded executable-operation host sessions retain immutable observations and
  logical-request bindings in the native WAL. Echo evaluates supplied node/atom
  preconditions inside operation preparation, includes their reads in scheduler
  footprints, and retains typed refusal or commitment outcomes across reopening.
  The generic `run-edict-operation --serve` driver supports repeated operations,
  historical outcome lookup, and derived observation-change discovery.

- An opt-in create-operation configuration v2 derives Unicode scalar key bounds in both provider components and binds them into packages. Runtime admission enforces nonempty keys and separate scalar/UTF-8 byte ceilings; legacy configuration v1 is unchanged.

- A disabled-by-default experimental Keep ReferenceStore adapter implements the complete-object CAS port with explicit limits, private bindings, sanitized backend errors and atomic output promotion. It preserves existing CAS defaults and claims no restart durability.

- An isolated experimental Echo–Keep identity bridge checks both independent hash laws and exact byte length from one bounded stream. It leaves the default CAS dependency graph unchanged.

- A fallible complete-object CAS port stages and verifies exact bytes before atomic destination promotion. Memory and disk adapters share conformance checks; existing APIs remain compatible and no durability or authenticated absence is claimed.

- Generic source-owned Ambyte functions execute through both private pure and
  bounded-read evaluation with fresh lexical frames, ordered argument evaluation,
  ordered local bindings, and one cumulative budget. Independent provider
  judgments validate the complete source/imported closure, supported types,
  totality, combined runtime depth, and conservative whole-operation costs.
  Providers and runtime reject source functions that shadow authenticated
  imported effects, including otherwise valid unused definitions. Bounded-read
  call lookup distinguishes source and imported functions by exact membership,
  including disjoint names under one package prefix.
  Independent provider checks retain nominal type identity for source-function
  compatibility while deriving runtime costs from the underlying representation.

- Bounded pure evaluation supports generic `core.bytes.concat` with independent
  operand byte bounds, checked maximum composition, and combined-byte work and
  result storage charged before allocation/copy. Application names and text
  encoding do not affect concatenation behavior or costs.

- Bounded pure evaluation supports generic `core.bytes.slice` with half-open
  U64 ranges, runtime byte/range validation, and deterministic selected-byte
  work and storage charges before copying. Raw and empty byte slices work
  without application-specific dispatch or text interpretation.

- Trusted-host private evaluation of pinned bounded-read packages over an
  immutable frontier and explicit node aperture. Reads and ordered guards
  enforce typed obstructions and intersected host/package budgets without
  mutating the frontier. Full-state view preparation is outside the interpreted
  budget; this API produces no causal admission, receipt, or WAL evidence.

- The native provider lowerer has an explicit `compiler-produced-bounded-read/v1`
  configuration for opaque node-atom reads and ordered byte guards. It checks
  the imported signature, local scope, failure mappings, and Core/Target order,
  and retains the exact semantic artifacts in its output package. This profile
  is published in the checked schema/components and compiles through the
  explicit ordered-contract package. Runtime evaluation remains separate.

- The native read-package verifier independently reconstructs Core instructions
  from ordered Target IR and checks signatures, local scope, obstructions,
  projection, budgets, and exact embedded artifacts. Accepted and rejected
  reports bind the exact package, target, and projection. Both native read
  paths include output metadata and diagnostics in their response-byte limits.
  Public Ambyte builds accept single and independent-address paired reads with
  the promoted lowerer/verifier components; repeated builds reproduce the exact
  package/report pair. Existing frozen consumer pins remain unchanged.

- The package-pinned pure evaluator now supports equality of bounded byte
  values, including nominal IDs. It charges the larger operand's byte length
  before comparing, independent of mismatch position. Byte ordering and mixed
  operand predicates still refuse; this adds no graph-read or admission API.

- Explicit opt-in admission of Ambyte's ordered-instruction contract publication,
  with exact schema/manifest pins and a bounded manifest size. The original
  admission API retains its original publication. This authenticates schema
  bytes; it does not add ordered execution or stateful runtime capabilities.

- The pure Ambyte evaluator measures bounded byte operands through the generic
  compiler-produced `core.bytes.length` operation, returning U64 byte counts
  with normal type validation and deterministic resource accounting. Empty,
  Unicode, and non-UTF-8 inputs are measured as bytes, not characters.

- The pure Ambyte evaluator supports checked U32/U64 subtraction from
  compiler-produced packages, preserving operand order, unsigned bounds, and
  deterministic execution/allocation accounting. Invalid operands and underflow
  fail closed. This extends pure evaluation, not graph mutation or settlement.

- Trusted Echo hosts can evaluate the first compiler-produced bounded pure
  Ambyte subset through a package-pinned interpreter. Runtime type checks,
  authored constraints, separate helper scope, deterministic cost accounting,
  and host/package budget intersections guard the result. The external compiler
  witness includes a separately compiled source mutation. This is ordinary pure
  evaluation, with no installation, graph effects, Tick, Receipt, or WAL claim.

- The checked Edict provider contract now admits generic nominal Core types as
  exact contract coordinates over bounded storage representations. The
  regenerated provider package remains application-neutral and adds no Jim,
  buffer, head, rope, or range vocabulary to Echo.
- The checked Edict provider package now admits the exact contract pack from
  Ambyte #201, including source-ordered generic pure Target IR bindings and
  compiler-owned pure-binding result projections. Echo pins the new source and
  manifest identities, preserves the bounded contract-pack admission boundary,
  and regenerates every affected provider schema, provenance record, package
  manifest, and package-local carrier without adding application vocabulary.
- The provider schema now admits the exact two-field
  `compiler-produced-bounded-pure/v1` target configuration. The configuration
  contains no operation coordinate, application vocabulary, budget override,
  or runtime authority. The checked lowerer now emits a distinct generic pure
  package containing the exact compiler Core, lawpack exports, Target IR, and
  result projection; the structurally separate verifier reconstructs and
  accepts that relation. This is executable package
  construction evidence, not Echo runtime evaluation or settlement evidence.
- Strict filesystem WAL stores now persist a checksummed writer-epoch ledger
  containing the active epoch, its exact latest closed predecessor, and final
  LSN and commit-digest evidence. Bounded retention keeps ledger writes and
  reopen validation independent of lifetime restart count. An OS-backed writer
  lease—not the deterministic chain markers stored in the generic fencing,
  process, host, and lease fields—refuses overlapping processes before append.
  A recovered trusted host closes only an abandoned epoch under that lease and
  derives a fresh, monotonically linked successor. Duplicate, stale, skipped,
  regressed, or unfenced epoch chains fail closed. Independent-process
  witnesses carry an external-action request, claim, settlement, and
  effect-free replay across successive host processes.
- Echo now consumes the exact independently verified Ambyte
  `workspace.patch.applyValidated@1` request through a capability-rooted
  single-file patch adapter. The request binds the prior bounded-observation
  basis, replacement identity, exact writable aperture, immutable no-follow
  and CI-workflow-exclusion policy, and byte budgets before mutation. The
  adapter rejects stale bases, escaped or substituted paths, symlinks, special
  files, and oversized writes without mutation; synchronizes a same-directory
  atomic replacement; and settles the resulting basis and observed before/after
  content identities before resumption. Claimed attempts reconcile by observing
  only the exact postcondition or settling `OutcomeUnknown`, never by claiming
  an unobserved pre-state or reapplying the patch. Identical settlement retry
  and replay remain effect-free.
- Bounded workspace claims can now settle as `OutcomeUnknown` after directory
  authority disappears. A rootless reconciliation handle retains only the
  exact runtime-owned profile, revalidates the durable grant's exact claim
  commit and compiler-admitted request, and constructs the schema-bound
  settlement inside Echo. It cannot observe files or construct success, while
  zero evidence and substituted profiles, grants, or requests fail before
  another WAL commit.
- Settled external-action candidates can now be reconciled idempotently after
  acknowledgement loss without a WAL store, transition context, or claim
  grant. An exact retained candidate returns the original admitted settlement
  and commit digest without appending history or making adapter execution
  reachable. A different valid candidate conflicts, malformed candidates fail
  ordinary settlement validation, and duplicated settlement records remain a
  recovery obstruction.
- Echo now independently admits compiler-produced Ambyte Core and Target IR for
  one non-callable external request, verifies its exact source, target profile,
  result, basis, and capability closure, independently corroborates the complete
  Target IR request against Core, and evaluates argument-rooted runtime fields
  under both compiler-declared and Echo-owned step, allocation, and output
  ceilings. Admission also requires enough capacity for every terminal
  settlement posture. The derived generic request invokes no provider. The
  first operation-specific adapter observes an explicit relative-path set
  through a capability-rooted directory after request and claim commits. It
  refuses traversal, duplicate or unauthorized paths, symlinks, special files,
  stale bases, malformed settlements, substituted success apertures, and
  aggregate byte-budget overruns; revalidates registry authority before
  settlement; retains canonical path/content bytes plus complete basis
  evidence; admits `OutcomeUnknown` explicitly; and replays settled bytes
  without reopening the workspace.
- Echo now admits domain-neutral external actions through separate
  request-before-effect, bounded claim, and settlement-before-resumption WAL
  transactions (ADR 0026). Canonical requests bind worldline, operation,
  schemas, authority scope, basis, single-claim and retained-byte budgets, input
  digest, and reconciliation law. Runtime-owner adapter registration attenuates
  operation and scope policy into an exact request-, basis-, and
  registry-policy-bound authorization without granting Ambyte or the provider
  seam external authority. `Succeeded`, `Rejected`, `Failed`, and
  `OutcomeUnknown` settlements bind the exact request, attempt, adapter, basis,
  schema, canonical result bytes, admission evidence, and nonzero external
  evidence. Echo derives each lifecycle frontier from a canonical
  request-id-keyed sparse Merkle index; insertion order cannot move its root,
  one planned mutation advances its bounded path without replaying prior WAL
  payloads, and recovery rejects substituted roots. Raw WAL builders and
  commit flushes cannot mint the coordinator's opaque authority; causal
  transaction coordinates come from one checked local continuation. Arbitrary
  recovery reports are observation-only. A coordinator recovered from a
  fallible local-store snapshot reconstructs interrupted request tokens, claim
  grants, and resumable settlements; storage corruption cannot masquerade as
  genesis. Recovery reconstructs requested, claimed, and settled posture from
  committed WAL records, including strict filesystem reopen; duplicate,
  conflicting, stale, unauthorized, malformed, and over-budget evidence fails
  closed. Replay consumes retained settlement bytes and never invokes an
  adapter.
- The generic Ambyte-operation runner now exposes complete fresh-host and
  WAL-recovered application-result records beside the applied result. Report
  construction fails closed unless all three schema-neutral projection
  identities, output types, canonical bytes, and result identities are exactly
  equal.
- Executable-operation packages can now bind an exact compiler-owned
  `edict.result-projection.artifact/v1`. Projected invocations retain the exact
  canonical application input, scheduler-owned private evaluation emits the
  compiler-declared output type and canonical result bytes, and a
  domain-separated identity binds that evidence. Applied Action outcomes,
  Receipts, and decided-Tick WAL transactions retain the same projection,
  bytes, type, and identity; fresh-host recovery revalidates them against the
  installed package before publication. Rebound projections, mismatched
  application inputs, and substituted result evidence fail closed. Obstructed
  Actions carry no application result. The generic external runner reports and
  recovers this evidence without a native application callback or
  application-specific reconstruction. Runtime admission caps canonical
  application input at 65,536 bytes and the compiler-declared result ceiling at
  65,536 before private scheduler evaluation. Both provider
  components reject result ceilings above that runtime maximum and ambiguous
  input bindings. Configuration-derived node-key and replacement field names
  share the projection path-segment text ceiling. Package admission preserves
  authored source kinds and paths, and optional result evidence carries an
  explicit presence tag. Evaluation preflights exact canonical output size
  before constructing the projected value, while recovery re-evaluates the
  projection over the retained invocation input and refuses substituted result
  bytes before publication.
- The generic Ambyte-operation runner's duplicate witness now exposes canonical
  before/after application-state roots and typed target-value digests. The
  graph-only roots commit reachable application state without conflating WAL,
  Tick history, Receipts, or commit metadata; report emission fails closed if
  either the root or target value changes during an obstructed duplicate.
- `cargo xtask run-edict-operation` now consumes an exact external
  compiler-produced executable-operation package, its structurally separate
  accepted verification report, the manifest-to-adapter-to-target-configuration
  closure, and typed JSON input. The generic runner durably installs the
  package, acknowledges one canonical Action only after accepted-submission WAL
  commit, drops that host, recovers the exact installed package and pending
  Action into a fresh host, then lets the scheduler privately evaluate the
  recovered work while constructing one singleton Tick. Publication follows
  only after the decided-Tick WAL commit. A second fresh filesystem host
  recovers the package, Action, Tick, state, typed outcome, and Receipt.
  Repeating creation yields the package-declared, lawpack-qualified typed
  obstruction with no hidden mutation, while a changed initial state produces
  the typed
  `echo-operation-execution-mismatch/action-basis` recovery refusal. Admission
  binds the accepted verification report's Target IR to the package semantic
  closure, selects target configuration only from the package-supported target
  intrinsic, and verifies both created node and attachment types. The
  machine-readable witness reports exact package, verification-report, and
  lawpack-manifest digests plus basis, node, submission, Tick-commit, typed
  Receipt, result-projection, output-type, canonical-result, and result
  identities. The checked external fixture and bounded failure/stress suite
  contain application vocabulary only under `xtask/tests`; the production
  runner is generic and contains no native application callback or handwritten
  package.
- The former native `hello-echo` counter capsule is now explicitly named
  `runtime-counter-diagnostic`, including its command, artifact paths, and
  internal identities. It remains a low-level callback-based maintenance
  diagnostic and no longer claims to be the external application proof.
- Echo's checked Edict provider now lowers arbitrary application-owned Core
  coordinates through one generic executable-operation route. Exact Ambyte
  source, Core, lawpack, exports, target adapter, target configuration, and
  Target IR artifacts produce a canonical `echo.operation-package/v1` for the
  bounded anchored create-if-absent capability without application-specific
  dispatch or a native callback. A structurally separate verifier reconstructs
  the source-to-package relation and emits an exact accepted or rejected
  `echo.operation-package-verifier-report/v1`. Target IR validation consumes
  the adapter-lowered target obstruction coordinate while independently
  corroborating its source-failure mapping. The provider package exposes seven
  new closure domains through 31 total schema bindings. The generic route now
  binds source-local capability aliases to canonical lawpack exports through
  the exact digest-locked Ambyte import and corroborates lawpack-owned
  coordinate-framed exports and adapter references independently from their
  provider-envelope domains. Its lowerer and verifier components were
  independently reproduced in copy-only, mount-free designated `linux/amd64`
  containers and promoted at 277,694 bytes /
  `a4758f060122fba8c073841ccaa22bf0b8a742b495b76eb33c914eff3250dcf5`
  and 308,859 bytes /
  `174cf8758815bf2b9f2ef575517aa6d144ed3f2d1995fc65d25a211b9dea82d9`,
  respectively. The resulting 25-file package has provider identity
  `sha256:a4e0d9e31ada5c8c14adfce05fdecb228e5b79545f3574a5e21e7db71ab3f307`.
  This package build proves generic compiler/provider lowering and independent
  verification. The separate `run-edict-operation` witness now consumes that
  crossing through Echo-owned runtime execution.
- Executable-operation application writes now enter Echo as canonical,
  WAL-acknowledged Actions and are evaluated only by the scheduler while
  constructing a Tick (ADR 0025). Accepted pre-Tick Actions recover as pending
  work. Runtime-owned admission uses a bounded pending index and cache;
  unavailable packages are quarantined without poisoning unrelated work.
  Durable-acceptance lookup and newly committed receipt correlations are
  indexed directly, so scheduler Ticks do not replay or diff retained history.
  A WAL-enabled app surface rejects executable Actions submitted outside the
  durable acknowledgement boundary before witnessed intake can mutate.
  Mixed executable and provider/native backlogs alternate by durable parent
  global-Tick parity. The scheduler-round coordinate advances once per pass, so
  every head switches categories even when several heads share one worldline,
  preventing caller-controlled ingress hashes from starving either category.
  Homogeneous unbounded admission moves the complete inbox map instead of
  rebuilding and removing its entries one by one.
  Positional receipt attribution is exclusive to executable Actions; ordinary
  correlations without an exact scope match fail closed.
  Scheduler selection admits at most 64 executable Actions per Tick, leaving
  excess work pending, and meters footprint comparisons, blocker evidence, and
  aggregate operations during composition. Two independent Actions can share
  one exact parent coordinate and contribute to one composite Tick while
  retaining candidate-specific application-basis propositions and per-Action
  typed outcomes. Footprint conflicts name earlier applied members; evaluator
  and composition-budget obstructions contribute no operations. Every
  noncommitted typed outcome carries its deciding writer head, worldline and
  global Tick coordinates, commit and Tick-receipt identities, and canonical
  member index. Tick construction pins that index to the corresponding receipt
  entry with an executable alignment invariant.
  One scheduler WAL transaction retains exactly one batched Tick decision
  record, then each Action's receipt correlation and typed outcome in canonical
  order, followed by exactly one replayable state delta. Recovery rejects every
  second transaction claiming the same state-transition coordinate, including
  a byte-identical delta, so a Tick cannot be reconstructed from split WAL
  fragments. The decided Tick is durable before state, frontier, receipt, or
  outcome publication. Recovery
  and same-host retry both preserve an accepted Action when Tick-WAL
  persistence fails; runtime rollback also rolls back the corresponding
  admission cache so the Action re-enters scheduler admission. Fresh-host
  recovery validates every outcome against its exact envelope, admission,
  invocation, installed operation, causal coordinate, evaluation basis,
  reconstructed preparation and actual footprint, Tick entry, composite
  consequence, exact reconstructed aggregate patch membership, and state root.
  Typed obstruction records retain their invocation-admission policy and
  budget ceiling; recovery reproduces bounded evaluation and the complete
  scheduler composition before accepting an obstruction kind. For a
  cross-worldline basis obstruction, recovery reconstructs the submitted basis
  on its named worldline but resolves the deciding transition on the target
  head's worldline.
  Recovery records one monotonic installation ordinal per package and one
  installation-count boundary per Action, avoiding per-outcome package-set
  snapshots while preserving exact installation-before-Tick validation.
  Activation caches each reconstructed causal state by worldline coordinate,
  so Actions sharing one scheduler basis do not replay that history repeatedly.
  Recovered Action outcomes resolve installed packages through one package-ID
  index instead of scanning the complete installation set per Action. Test
  instrumentation now counts the actual package-index and installation-order
  lookups rather than asserting constant zero-value proxies. Tick WAL staging
  borrows its read-only outcome index instead of deep-cloning every outcome.
  The v1 scheduler Action-candidate ceiling is exported as
  `ACTION_BATCH_CANDIDATE_LIMIT_V1`; its acceptance witness now proves the
  complete limit with independent, non-conflicting node targets. Admission
  applies that ceiling independently to each runnable head, so Actions retained
  for dormant or faulted heads cannot consume another head's Tick capacity.
  `run_until_idle` continues after a no-Step pass that advances bounded Action
  admission, so an obstructed prefix cannot hide later admissible work.
  When more than that ceiling is pending, runtime admission selects the bounded
  set by canonical ingress identity rather than submission identity.
  `TrustedRuntimeHost::into_parts` now returns an opaque
  `TrustedRuntimeHostParts` value consumed by `from_parts`, preserving WAL,
  authority, policy, pending admission, and every typed Action outcome across
  host decomposition and reconstruction.
  A composite receipt cannot validate outside its complete Action-batch
  context. Legacy operation recovery-index roots remain byte-compatible when
  no Action outcome exists. Direct operation
  prepare/commit remains a documentation-hidden public
  `TrustedRuntimeHost` compatibility/test seam, absent from
  `TrustedRuntimeApp`; removal is tracked by issue #689.
- `TrustedRuntimeHost` now has the first hook-free executable-operation runtime
  slice. A runtime owner can admit exact canonical
  `ExecutableOperationPackageV1` bytes under a separate package policy, install
  their data-only `EchoOperationProgramV1`, independently admit an exact-basis
  invocation under caller authority and delegated budget, evaluate privately,
  and either commit one parent-visible patch or return typed noncommit evidence.
  On that transitional direct seam, only committed operation consequences
  enter the operation-tick WAL. The initial generic program performs an
  anchored typed-node alpha-attachment
  compare-and-set; it contains no application matcher, executor, footprint
  callback, or prebuilt mutation plan. Package, installation, invocation,
  evaluation, actual-footprint, budget, patch, result, basis, and terminal
  identities are bound into a typed receipt. The parent patch and singleton
  tick evidence name the admitted installation rather than promoting the
  subordinate program digest into rule authority. Application-basis
  corroboration is bounded by the delegated read budget. A runtime-control
  installation record and distinct execution-kernel commit records retain the
  full admitted installation and committed state delta under exact frame and
  frontier shapes so a fresh host can re-admit and reconstruct them without
  callbacks. A program digest alone cannot install, invoke, or authorize an
  operation. This slice does not yet include Ambyte
  compiler emission, a structurally separate target verifier, Jedit's rope
  lawpack, `ReplaceRange`, or an independently implemented semantic oracle.
- The executable-operation corridor now has a separate
  `AnchoredNodeAttachmentCreateIfAbsent` program (ADR 0024). The original
  compare-and-set program remains update-only with its canonical program,
  invocation, application-basis, target-profile, and result identities
  unchanged. Creation has distinct schema, footprint, basis, result, and
  target-profile identities; observes node and attachment occupancy
  independently; succeeds only when both are absent; emits one atomic
  `UpsertNode` plus `SetAttachment` consequence; charges the node type,
  attachment type, and payload; and refuses every occupied target with
  `PreconditionMismatch`. Filesystem-WAL recovery validates the exact
  installed-program consequence, including operation and slot shape,
  program-owned node and attachment types, the atom-only attachment algebra,
  replacement bounds, and operations scoped to descended WARP instances.
  Descended evaluation now validates the complete parent chain, retains every
  portal attachment as both a footprint read and replay input, and charges each
  portal-pointer read incrementally before dereferencing that portal, so
  out-of-budget ancestry cannot affect evaluation; activation recovery
  reconstructs each operation's exact parent state and rejects missing,
  duplicate, substituted, or otherwise non-chain portal inputs, and
  independently corroborates the creation receipt's total-absence proposition
  against both target locations before replay. This closes only the single
  anchored-node-plus-alpha-attachment creation gap. It does not establish
  Graft-style multi-record mutation or a real Ambyte application crossing.
- `TrustedRuntimeHost` can now admit a previously witnessed mutation for an
  installed Edict provider package with
  `admit_provider_contract_submission_v1(...)`. The shared installed-contract
  admission boundary requires the exact canonical EINT v1 outer kind and an
  installed provider operation before staging. Provider invocation evidence
  binds the installed package id, exact package reference, semantic operation,
  Target IR, and scheduler rule; Echo reports an applied provider outcome only
  when that exact rule appears in the tick receipt, so the same-scope system
  acknowledgement cannot masquerade as application execution. A distinct
  validated tag-2 WAL encoding retains the evidence without fabricating a
  legacy contract coordinate, while the tag-1 legacy bytes remain stable. A
  fresh filesystem-WAL host recovers the exact outcome after independently
  reinstalling the provider package, without callback execution or duplicate
  work. Unknown operations, malformed or relabeled EINT, structurally invalid
  retained evidence, and provider inverse requests fail closed through stable
  typed errors. This closure does not authenticate callers, authorize targets,
  validate codec-owned input against an operation schema, or implement
  provider-native reads.
- `echo-wesley-gen` now owns the proof-consuming provider installation adapter:
  it consumes `DigestCorroboratedProviderContractPackageV1` through
  `warp-core`'s sealed runtime-owner installer port and delegates to a
  `TrustedRuntimeHost` lower primitive that explicitly does not authenticate
  package bytes itself. Installation creates a distinct owned provider record
  retaining the exact occurrence, provider reference, complete provider
  registry, and mutation-rule identity, then atomically installs
  provider-package, package-root, operation, and shared scheduler-rule indexes.
  It fabricates no legacy Wesley/GraphQL metadata or evidence, exposes no app
  installation surface, and invokes no callbacks. Installation alone remains
  distinct from the provider mutation admission, invocation, receipt, and WAL
  crossings described above; generated bounded-read observations remain
  subsequent work.
- `echo-wesley-gen` can now consume a `DigestAdmittedProviderPackageV1` and an
  independently Echo-admitted `AdmittedProviderContractPackageV1`, require the
  exact `echo.edict-provider@1` coordinate and strict lowercase `sha256:`
  package-root agreement with the proposal occurrence, and return an opaque
  `DigestCorroboratedProviderContractPackageV1`. Stable structured failures
  distinguish coordinate, digest-rendering, and artifact-root disagreement.
  This pure crossing corroborates package occurrence only: it does not derive
  registry semantics from package bytes, install or mutate registry state,
  invoke callbacks, schedule or execute work, emit receipts, or grant runtime
  authority. The real-host witness extends the exact generator dependency
  closure, so generation evidence and the checked provider occurrence refresh
  to `sha256:ee870c75ec08c8818b3f80ab6562ae62a5cf741cd709edcee0085d951c5d5a7b`;
  the primary semantic and Target IR artifacts remain byte-identical.
- `TrustedRuntimeHost` can now admit an opaque Edict provider proposal against
  an independently constructed `ProviderContractAdmissionPolicyV1`. The pure
  crossing compares the complete host-owned package occurrence claim and
  provider registry—including schema, target-bundle profile, semantic and
  release identities, ABI/helper versions, operations, codecs, Target IR,
  obstruction, profiles, and footprint claims—and returns stable typed
  mismatches. The resulting `AdmittedProviderContractPackageV1` retains private
  proposal material for the proof-owned provider installation crossing but does
  not rehash package bytes, mutate the engine registry, install handlers,
  invoke callbacks, schedule work, or grant application authority.
- The checked Echo Edict provider conformance corpus now declares twelve
  reviewed executable obligations: exactly six owned by the isolated host
  executor and six by the package executor, with one accepted, nine rejected,
  and two refused dispositions. Each declaration names its crossing, stimulus,
  required disposition, and outcome contract, but embeds no pass flag, result,
  evidence pointer, implementation command, or runtime authority. The two
  exact-set executors separately produce provider-conformance evidence for
  baseline package parity, admission and binding failures, typed semantic
  refusals, and verifier disagreements. Corpus declarations and their executed
  provider evidence remain distinct from Echo installation, execution,
  observation, and runtime receipts.
- `TrustedRuntimeHost` can now admit a witnessed installed-contract submission
  without accepting caller-manufactured ticket authority. Echo derives a
  domain-separated admission digest from its witnessed submission record and
  verified installed-package identity, stages the operation through the same
  package-evidence boundary, and binds the resulting receipt to that evidence.
  The explicit ticketed staging API remains available for actual Optic
  admissions; application-facing handles still cannot admit, stage, or tick.
- `echo-wesley-gen` now purely assembles and digest-admits the first complete
  Echo Edict provider distribution from the verified 22-file generated corpus
  and explicit lowerer/verifier bytes. The derived provider manifest carries ten
  exact routes and 31 schema bindings—nine compatibility invocation domains,
  the generated artifact profile, 14 generated-resource domains, and seven
  generic executable-operation closure domains—but never inventories itself. A
  versioned canonical-CBOR package root binds those semantics plus raw hashes of
  all 24 non-manifest members, while the exact 25-file inventory, deterministic
  JSON rendering, mixed raw/domain-framed digest laws, packaged Wesley
  provenance/review, component bounds, and an external expected provider pin
  all fail closed through structured errors. This is package-occurrence
  authentication only; Ambyte schema/component preflight and Echo runtime
  installation remain separate authority crossings. A dedicated publisher now
  checks that all 22 generated members exactly reproduce the current checked
  provider corpus introduced by #652 before writing the two components and derived manifest as a
  self-contained 25-file distribution. Its capability-oriented filesystem
  boundary refuses invalid expected inventories before resolving the root,
  bounds actual-tree enumeration and expected-byte reads, never opens an
  unexpected regular file, and makes `--check` report sorted drift without
  creating, deleting, or rewriting package material.
- The checked provider package now passes an isolated Ambyte-native readiness
  boundary pinned to Ambyte merge `c75c3f55`. The exact manifest constructs its
  immutable 24-domain schema registry, all five canonical primaries and 14
  generated resources satisfy their owning CDDL roots, resource references are
  bound field-by-field to independently recomputed domain-framed digests, both
  components pass frozen-WIT preflight, and both request kinds produce opaque
  validation proofs. Schema-valid byte replacement, digest mutation, semantic
  field swaps, authority-source disagreement, malformed schemas/components,
  and invalid requests all fail before guest execution. This proves package
  readiness only, never Echo installation, execution, or runtime authority.
- `echo-wesley-gen` now carries a fixed 38-file package-local source and provider
  asset boundary, preserving original logical source labels while making its
  `.crate` archive independent of workspace-parent files. An explicit sync tool
  distinguishes authoritative generated/component owners from their checked
  package corroboration, supports staged regeneration without circularity, and
  checks exact Cargo archive selection. Fixed owner leaves are opened without
  following final symbolic links and read twice through one retained descriptor;
  file-type, length, or byte disagreement refuses a moving owner. The generator
  source identity now enumerates 20 files and includes the exact manifest and
  implementation bytes of its canonicalization, operation-id-law, and
  provider-registry dependencies. The extracted archive compiles when its
  still-unpublished Echo dependencies are supplied through local patches.
- Echo now owns the versioned semantic operation-id law
  `echo.semantic-operation-id.fnv1-32/v1`. It derives a persisted `u32` from the
  exact semantic coordinate and generic query/mutation kind, remains
  domain-separated from Wesley's GraphQL-field-name law, and reserves the top
  two ids for Echo protocol envelopes: `u32::MAX` for scheduler control and
  `u32::MAX - 1` for witnessed suffix import. The canonical generated-artifact
  profile carries both the law coordinate and each derived id; generation
  refuses either reserved value and package-local collisions without salting,
  probing, or renaming. Its CDDL bounds `operationId` to the remaining numeric
  application range, but schema admission alone does not prove derivation or
  collision freedom: semantic generation recomputes the law and checks the
  complete operation set. This packages an exact operation-identity proposition
  but does not register, install, authorize, or execute the operation. Generated
  source now carries public expected constants for the profile-owned law and id,
  requires both as untrusted bundle claims, refuses disagreement, and exposes
  the matched claim through the resulting private-state registration descriptor.
- Echo now provides the exact `edict:target-provider/lowerer@1.0.0`
  Component Model implementation for the first checked provider closure. The
  pure lowerer accepts only explicit digest-bound Core, target-profile,
  authority, lawpack, lowerability, and output-role inputs; produces canonical
  `echo.span-ir/v1` Target IR with byte-for-byte parity to Ambyte's built-in Echo
  wrapper; and returns typed refusals for unsupported ABI, profiles, semantics,
  reads, rebound operations, unresolved authored optics, changed type bindings,
  Core type definitions, evaluation budgets, out-of-scope locals, intrinsics,
  and undeclared or malformed output-role claims. Local admission distinguishes pre-effect, obstruction-arm,
  and post-effect scope from the exact input, effect-result, and obstruction
  declarations before cloning any expression into Target IR. The first closure
  also requires an empty input-constraint set and the exact zero-argument
  `domain.WriteRejected` obstruction constructor. Effect inputs and intent
  results admit no call-expression callee, refusing unreviewed calls until their
  own lowering laws exist. A
  deterministic build boundary pins the frozen
  WIT bytes, rejects ambient or callable imports, checks the exact decoded world
  type graph and contract attestation, and reproduces the checked component
  byte-for-byte across independently provisioned `linux/amd64` containers from
  the immutable Rust image used by CI. The builder resolves and authenticates the
  exact Rust and Cargo executables, binds Cargo to that compiler, owns the inner
  Cargo home, removes ambient Cargo profile/build/target overrides, remaps its
  dependency source paths to `/cargo`, and atomically promotes only distinct
  candidates matching a reviewed repository digest. The promoted 225,428-byte
  component has SHA-256
  `3a0a1ce454f3083df814f60554997d26d0b539f7977a7aae6b00e7e09159e392`.
  Other-host builds are structural and semantic witnesses
  rather than cross-host compiler-identity claims. The publication-enabled,
  archive-self-contained `echo-edict-provider-lowerer` source crate carries
  package-local copies of its four exact admitted resources, with a workspace
  witness binding them to the checked generated corpus. Its full package gate
  follows publication of `echo-edict-canonical 0.1.0`. These artifacts describe
  and translate provider semantics; they confer no Echo runtime authority.
- The native Echo Ambyte lowerer model now accepts any exact, lexicographically
  sorted subset of the declared `generated.echo-dpo` generated artifact,
  `review.echo-dpo` review payload, and `target-ir.echo-dpo` Target IR roles.
  It emits canonical-CBOR generated and review envelopes at
  `generated/echo_dpo.rs` and `review/echo_dpo.json`, and refuses unknown,
  mismatched, duplicate, or out-of-order role claims with typed
  `UnsupportedOutputRole`. The generated Rust binds the semantic operation,
  Target IR, Echo ABI and helper API, provider and operation schemas, target and
  generated profiles, and abstract footprint
  obligation/algebra. It then performs only an
  explicit post-assembly equality and consistency comparison between an
  independent expected pin and untrusted Ambyte semantic/release bundle claims,
  with typed refusal for every identity class. Every domain-framed resource is
  compared as a complete coordinate/domain/digest proposition.
  The generated-artifact profile now owns `le-binary-v1`, and generated Rust
  implements distinct bounded `Id`, `Input`, and `Output` types with fail-closed
  decoding for malformed, over-bound, truncated, or trailing bytes. Descriptor
  methods round-trip the exact input/output types and pack typed input into
  canonical EINT v1; EINT `vars` remain codec-owned opaque bytes rather than a
  universal canonical-CBOR value. The matched descriptor exposes a borrowed,
  provider-generic registry and can bind its generated matcher to one explicitly
  identified host mutation implementation. It returns only an opaque,
  non-installing package proposal after checking the complete Target IR,
  semantic/release bundle, target/generated/operation profile, provider/value
  schema, codec, obstruction, operation-id, ABI, helper-API, rule-name, and
  footprint identities. Echo adds the mandatory ingress matcher reads to the
  host's effect footprint. Identity equality detects cross-binding but does not
  prove arbitrary callback semantics. The mutation proposal fails closed for a
  `Query`; authored reads remain a separate bounded observer/optic path. The
  isolated actual-host fixture is green for binding, typed codec refusal and
  round trips, EINT packing, the borrowed registry, and proposal preflight.
  The permanently non-authoritative review is bound to the exact generated
  artifact. Neither projection authenticates a pin, admits or installs a
  package, or grants Echo runtime authority; checked-component promotion and
  host-side CDDL admission remain separate crossings.
- Echo now provides the exact `edict:target-provider/verifier@1.0.0`
  Component Model implementation for the checked provider closure. The pure
  verifier independently compares explicit digest-bound Core and Target IR
  artifacts under the exact target profile and ordered semantic inputs. It
  emits a canonical accepted report for the reviewed relation, admits a
  well-formed intrinsic disagreement as a rejected report with an error
  diagnostic and host-authored output manifest, and preserves an unsupported
  output-role overclaim as a typed provider refusal with neither response nor
  manifest. Its bounded native preflight validates complete known expression,
  predicate, input-constraint, require-failure, and Core-value shapes before
  separating malformed artifacts from well-formed unsupported semantics, and
  one admitted diagnostic-ABI identity now binds both the target profile and
  every emitted report. The 242,350-byte checked component has SHA-256
  `660ad5ad875b844e30c027e2a861e7941b5905098311fe578ae7fed732cf322c`
  and reproduces byte-for-byte across independently provisioned designated
  `linux/amd64` builders. The isolated pinned Edict host preflights the exact
  request artifacts and declared output schema, invokes that checked component,
  then schema-admits each returned accepted or rejected report and authors its
  output manifest. It replays accepted, rejected, and refused completed outcomes
  identically in independent fresh stores and separate host processes. These
  witnesses prove provider verification and host replay only; they do not
  install, authorize, execute, or observe an operation in Echo.
- `echo-edict-canonical` now owns the shared pure implementation of Ambyte's
  canonical CBOR and domain-framed digest contracts as a publishable `0.1.0`
  leaf. `echo-wesley-gen` retains its existing compatibility surface through a
  re-export, while executable provider components use the same codec without
  depending on generator or Wesley APIs. Its decoder now applies a 65,536-node
  host materialization ceiling, charging map keys and values separately. A
  matching cumulative reservation budget rejects both oversized direct
  containers and nested declarations that attempt to reuse the same capacity
  allowance before reserving their storage.
- `echo-wesley-gen` now checks in the first exact 22-file Edict provider
  artifact corpus: five canonical-CBOR primaries, fourteen canonical-CBOR
  resources, the self-contained CDDL, Wesley provenance JSON, and
  non-authoritative review JSON. A dedicated generator binds an explicit,
  compile-time-enumerated source/dependency-lock bundle rather than executable,
  Git, path, or environment discovery. Its `--check` mode reports sorted
  missing, changed, and unexpected paths without creating, deleting, or
  rewriting files, while generation refuses observed unexpected entries before
  writing and retains no-follow directory capabilities through temporary-file
  replacement. The crate test suite checks the committed snapshot.
- `echo-wesley-gen` now derives Wesley's canonical `GenerationReviewV1` from
  verified provider provenance. The deterministic JSON copies the exact input,
  provenance, generator, projection-role, source, and emitted-output identities,
  is structurally unable to claim authority, and preserves typed Wesley
  failures when its input and provenance disagree. The semantic source now
  identifies both provenance and review contracts as Wesley #728 artifacts.
- `echo-wesley-gen` now constructs canonical Wesley provider-generation
  provenance from explicit material only. The manifest binds the exact three
  authored source artifacts, checked settings digest, caller-supplied generator
  component bytes, and exactly six non-derived primary outputs, then immediately
  re-verifies all referenced bytes. Generated resources remain transitively
  bound through the primary artifacts, while provenance and review stay outside
  the emitted set to prevent circular digests. Typed Wesley failures are
  preserved without exposing Rust debug spelling as a stable diagnostic. The
  primary closure retains its producing input digest so outputs cannot be
  attributed to another invocation, and generator coordinates must remain
  disjoint from every exact source, declared artifact, resource, and package
  coordinate.
- `echo-wesley-gen` now deterministically projects the validated Echo Ambyte
  source into a canonical lawpack, target profile, two source-partitioned
  authority-facts documents, generated operation profile, fourteen declarative
  resources, and a self-contained provider CDDL artifact. Every output passes
  its owning generated root, Ambyte-owned values also pass the independently
  admitted upstream roots, manifest edges use domain-framed digests, and Wesley
  references bind exact output bytes. The projection preserves direct adapters,
  operation-local obstructions, and optic contracts, and keeps read-class
  operations as bounded observers rather than mutation DPOs. These artifacts
  describe provider semantics and confer no Echo runtime authority.
- `echo-wesley-gen` now admits the exact Apache-2.0 Edict provider contract
  pack introduced in Ambyte PR #162 and extended with the result-projection
  contract in Ambyte PR #174 as an explicit generator input. The pure
  boundary pins the CDDL and manifest publication, verifies strict contract and
  domain inventories plus every embedded resource byte, digest, and provenance
  record, rejects tampering with stable structured error kinds, and performs no
  filesystem, registry, environment, or network discovery.
- `echo-wesley-gen` now implements the exact `edict.canonical-cbor/v1` value,
  encoding, nesting, map-ordering, and domain-framed SHA-256 contracts. Named
  provider artifacts must both use those canonical bytes and satisfy their
  owning root in the admitted Ambyte CDDL; typed failures distinguish unknown
  contracts, invalid canonical encoding, and schema mismatch, and oversized
  declared lengths produce platform-stable truncation failures before host-width
  conversion. This validates a generation artifact and does not grant Echo
  runtime authority or admission.
- `echo-wesley-gen` now constructs a canonical Wesley extension-generation
  input from exact Echo semantic-source bytes, the admitted Ambyte CDDL and
  manifest, and checked versioned settings. The first provider closure uses an
  explicitly empty GraphQL Shape/operation catalog, derives six primary output
  roles without circular provenance/review digests, preserves the normalized
  semantic model across set reordering, and moves the generation-input digest
  when exact authored source or settings bytes change.
- `warp-core` now separates application-requested causal-anchor claims from
  Echo admission. `CausalAnchorAdmissionRequest` contains no admission receipt,
  `CausalAnchorClaim` is an opaque canonical value over only the caller's claim,
  and admitted fact construction is reserved for Echo's trusted admission path
  under ADR 0022.
- The causal WAL now has stable causal-anchor admission transaction, fact, and
  receipt record kinds. Transaction validation requires exactly one fact frame
  followed by exactly one receipt frame before append, while recovery rejects
  uncommitted, malformed, coordinate-mismatched, basis-mismatched,
  frontier-root-mismatched, or cross-admission evidence. Public WAL builders
  and stores cannot originate causal-anchor admission transactions without
  Echo's crate-private admission capability. Writer-cursor and read-only
  recovery consume one shared causal-anchor traversal so basis and frontier
  validation cannot diverge between recovery modes. Self-contained and
  CAS-addressed WSC imports consume that same traversal before accepting anchor
  sidecars, so matching projection material cannot legitimize forged recovered
  basis or frontier evidence.
- `TrustedRuntimeApp` now admits causal anchors only through an enabled runtime
  WAL at the current logical durable frontier. A host-owned exact root-support
  policy is validated and bound into receipt identity; successful admissions
  recover by anchor id after restart, while stale bases, unsupported roots, and
  failed storage commits publish no authority. Exact-retry lookup uses a
  disposable claim projection rebuilt from validated WAL history, replaced on
  writer recovery, and advanced only after a successful admission commit.
- Causal-anchor request, fact, receipt, observation-only WAL evidence, and
  recovered admission evidence are now available from the `warp-core` crate
  root. Arbitrary recovery reports produce `ObservedCausalAnchorAdmission`;
  sealing `RecoveredCausalAnchorAdmission` is reserved for trusted local WAL
  recovery. A Jim-shaped external-consumer witness and standalone golden vector
  pin Echo-produced subject, basis, root, purpose, anchor, receipt, transaction,
  and commit identity so applications do not create a second anchor hash domain.
  Both evidence types expose coordinates through read-only accessors rather than
  caller-reconstructible public fields. External consumers can reconstruct an
  opaque anchor lookup key from persisted Echo-produced identifier bytes
  without gaining fact, receipt, or admission construction authority.
- `echo-wesley-gen` now exposes a strict, versioned Echo Edict provider
  semantic-source model and pure validator. The checked first-operation source
  fixes `target.replace` authority, typed failure and obstruction schemas,
  exhaustive source mapping, full optic profile, budget, native capability,
  explicit semantic discharge, source-partitioned authority facts, complete
  lawpack/target-profile resources, generated artifact roles, package ABI and
  provider identity, and full invocation schema bindings. It deterministically
  rejects recursive types, Ambyte Core ownership violations, byte-counted string
  aliases, invalid failure identifiers, duplicate or dangling facts,
  missing or ambiguous effect implementations, duplicate target-profile adapter
  selectors, authority/profile/capability disagreement, self-referential
  manifests, and incorrect generated contracts, invocation domains, or schema
  roots while treating generated files and relocated SDL as non-authoritative.
  Authority-facts outputs are bound to Ambyte's canonical ABI work in
  `ambyte-lang/ambyte#157` rather than defining an Echo-owned wire contract.
- `warp-core` installed contract packages can now provide read-only inverse
  laws for mutation operations. The trusted app surface resolves an exact
  retained causal receipt after restart, verifies the recovered witnessed
  submission and currently installed artifact, checks the caller's current
  frontier, resolves the receipt set for the current frontier commit, and
  WAL-acknowledges the contract-produced mutation with both the target receipt
  and current-basis receipts as causal parents. The retained ingress preserves a
  typed inverse-target role, and the app surface can recover the inverse target
  and admission basis directly from receipt history after restart. Missing
  receipts, non-applied target receipts, stale bases, unavailable inverse
  fragments, unmappable spans, absent handlers, and contract-version mismatches
  remain typed obstructions; inverse admission never deletes or rewrites the
  original transition. Ordinary app and runtime submission reject the reserved
  inverse-target parent role, preventing caller-authored intents from being
  projected as contract-defined inverses. Runtime recovery rejects a receipt
  correlation when its non-empty retained tick receipt contains only other
  submission ingresses.
- `warp-core` now distinguishes repeatable `TickReceipt` content commitments
  from admitted receipt-event identity. `CausalTickReceiptRef` binds receipt
  content to worldline, worldline tick, global tick, commit, submission, and
  admission ticket coordinates; ingress, trusted-runtime WAL, recovery indexes,
  app-facing outcomes, and WSC causal history now retain and follow that exact
  coordinate. `echo-cli wal submission-posture` reports the canonical receipt
  reference bytes alongside the repeatable receipt-content digest. Versioned
  codecs reject malformed magic and empty-but-present, duplicated, or reordered
  parent sets as corruption and report structurally valid legacy digest-only
  parent evidence as an explicit ambiguity rather than aliasing it to an
  arbitrary event. Read-only runtime-WAL recovery also rejects any correlation
  parent set that disagrees with the independently retained ingress envelope.
  Retained tick-receipt reconstruction also rejects non-canonical blocker
  ordering, forward or non-applied blocker references, and blocker attribution
  incompatible with the candidate disposition before the receipt re-enters
  provenance history.
- Trusted runtime scheduler commits now retain canonical local-commit
  provenance, the exact typed tick receipt, and installed-contract evidence in
  the same WAL transaction as receipt correlation. Filesystem reopen replays
  that evidence into a fresh runtime without invoking scheduler or contract
  callbacks and restores global tick, worldline frontier, materialized state,
  receipt indexes, causal parents, and app-facing outcome. Legacy digest-only
  runtime deltas remain explicit recovery obstructions. WAL activation also
  rejects live process-only authority that recovered durable history cannot
  reproduce. Recovery rejects duplicate singular acceptance, retained-envelope,
  tick-receipt, receipt-correlation, or state-delta frames instead of selecting
  one claim. WAL transaction construction rejects retained submission,
  correlation, or replayable state-delta material that does not bind the other
  evidence in the same atomic claim.
- Trusted runtime submission intake now atomically retains a versioned canonical
  ingress envelope with each WAL-backed acceptance. Filesystem WAL reopen
  restores the witnessed submission ledger without ticking or dispatching,
  preserves duplicate posture, and reports legacy acceptances without envelope
  material as explicit recovery obstructions.
- `warp-core` ingress can now cite typed causal parent tick receipts. Trusted
  runtime outcomes, WAL receipt correlations, read-only recovery indexes, and
  WSC causal-history envelopes retain both parent and reverse child lookup so
  contract-defined inverse intents remain attributable after host restart.
- `warp-core` now exposes `RetainedEvidenceBoundaryPosture` with boundary
  layer, origin, proof strength, access, completeness, and obstruction axes so
  retained evidence refs can be projected without conflating citation, reveal
  permission, redaction, unsupported evidence kinds, or missing retention.
- `warp-core` now exposes a recovered WAL evidence segment catalog derived from
  `RecoveryScanReport`, with a non-authoritative live cache in
  `TrustedRuntimeWal` that marks cache-update failures as rebuild posture
  without turning committed WAL transactions into failures.

- `warp-core` now exposes a narrow Ambyte `echo.span-ir/v1` Target IR fixture
  bridge that accepts strict lowercase digest-locked pre-step
  `continueObstructed` requirements, evaluates deterministic basis freshness
  facts, and emits versioned attempt receipt objects bound to the supplied
  Target IR digest. The bridge distinguishes accepted artifacts from executed
  receipts, obstructed attempts from invalid proposals, and obstruction from
  legal unselected counterfactuals without claiming bundle admission, Jim
  semantics, scheduler counterfactual exploration, canonical Echo receipt
  bytes, or receipt digests.
- `warp-core` now exposes WAL projection fact records for `WalRoot`,
  `WalWriterEpoch`, `WalSegmentRef`, `WalCommitAnchor`, and
  `RecoveryCertificateRef`; `WalSegmentRef::identity_digest()` binds writer
  epoch, LSN range, commit chain, segment digest, commit anchors, and seal
  posture while excluding storage locators from causal projection identity.
- `warp-core` can now project recovered WAL history into graph-ready
  `WalRecoveryProjection` records from explicit manifest, segment seal, segment
  locator, writer epoch, and recovery certificate evidence; missing manifests or
  unavailable locators produce typed projection obstructions instead of empty
  success.
- `warp-core` now exposes `WalRecoveryPlan` records that bootstrap from a
  projected WAL root or storage manifest, record checkpoint posture, committed
  replay suffix, tail posture, recovered index roots, retained-material posture,
  and projected evidence posture without requiring graph WAL nodes as input.
- `warp-core` now exposes `RecoveredDurabilityIndexes` and
  `rebuild_durability_indexes_after_recovery(...)`, composing committed WAL
  recovery into submission, receipt, retained-material, materialization outbox,
  topology, and graph/WSC projection indexes without invoking scheduler,
  observer, wall-clock, network, or app code.
- `warp-core` materialization outbox recovery now exposes typed
  `MaterializationRecoveryPosture` evidence for missing artifacts, artifact or
  metadata digest mismatches, committed observation mismatches, and retained
  material unavailability while preserving the coarse replay posture for
  existing callers.
- `echo-dind-tests` now includes a process-kill WAL crashpoint witness that
  kills child processes after committed WAL material and before transaction
  commit, proving recovery preserves committed history and excludes uncommitted
  tails.
- `warp-core` can now materialize WAL projection records into deterministic
  WARP graph facts with root, writer epoch, segment, commit-anchor, and recovery
  certificate nodes plus typed graph edges suitable for WSC serialization. The
  materialized graph omits raw WAL storage locator authority and rebuilds to
  identical WSC bytes from the same recovery evidence.
- `warp-core` now exposes observation-only WAL projection graph WSC import
  evidence, keeping materialized projection bytes readable as schema/count
  facts while rejecting them as causal-history import material or WAL recovery
  authority without manifests and segment evidence.
- `warp-core` now exposes a versioned WSC causal-history export profile model
  for `ref-only`, `self-contained`, and `CAS-addressed` profiles, including the
  evidence each profile must carry and an explicit CAS byte-retention posture
  that does not promote CAS hashes into causal authority.
- `warp-core` now exports and validates a ref-only WAL WSC fixture that joins
  WAL projection graph material, accepted-submission evidence, and receipt
  correlation evidence while reporting external segment bytes as explicit
  dependencies and normalizing absolute locator paths out of causal identity.
- `warp-core` now exports and validates a self-contained WAL WSC fixture that
  embeds WAL segment bytes as WSC material, replays those bytes through WAL
  recovery to validate segment digest and commit-chain evidence, rebuilds
  accepted-submission and receipt indexes without access to the original
  filesystem WAL root, and reports tampered embedded bytes as typed recovery
  obstruction evidence.
- `warp-core` now exports and validates a CAS-addressed WAL WSC fixture that
  joins WAL projection graph facts with content-addressed segment and retained
  material references, verifies referenced blobs through CAS content hashes
  without making CAS semantic authority, reports missing blobs as typed import
  obstructions, and keeps equal bytes under different semantic coordinates as
  distinct retained material references.
- `warp-core` WAL WSC exports now carry retained material and reading-reference
  envelopes through ref-only, self-contained, and CAS-addressed profiles.
  Self-contained exports can embed retained payload bytes and validate them
  against the WAL-retained material digest, while CAS-addressed imports require
  the referenced retained blobs to be present before reporting success.
- WSC causal-history profile version 2 now carries explicit Echo causal-anchor
  fact, receipt, WAL transaction, LSN, and commit evidence through all three
  export profiles. Ref-only imports expose sidecar records as unverified until
  external WAL dependencies are resolved, but require every supplied sidecar to
  match a transaction and commit anchor in the projected WAL root;
  self-contained and CAS-addressed validation recovers retained WAL segments
  and requires the envelope to match the complete recovered anchor history
  before exposing observation evidence.
  CAS-addressed exports and imports also require retained CAS references to
  exactly match every retention record whose material posture is present;
  mismatch errors report missing and extra references independently.
  `echo-cli` bundle schema version 2 writes, inspects, and reports the dedicated
  causal-anchor envelope without treating Continuum transport as admission.
- `warp-core` now includes a filesystem-backed WSC store adapter that persists
  envelope material separately from commit markers, hides staged material until
  marker publication, reopens committed envelopes in deterministic order, and
  reports torn envelope or marker files as typed WSC store obstructions.
- `echo-cli` now exposes read-only `wsc causal-history` commands that export
  ref-only and self-contained WAL WSC bundles from filesystem WAL roots, inspect
  bundle envelope metadata including retained evidence envelopes, verify
  self-contained bundles without the original WAL root, and report unavailable
  ref-only segment bytes as typed material obstructions in JSON output.
- `echo-cas` now exposes a fallible filesystem-backed `DiskTier` for durable
  retained blobs, preserving content-only BLAKE3 hash semantics across process
  reconstruction while keeping missing blobs as explicit absence.
- `cargo xtask test-slice durable-runtime-wal` now runs the release-grade
  filesystem runtime WAL durability gate, joining filesystem ACK recovery,
  filesystem failure atomicity, CLI submission posture JSON, stale-claim, and
  generated man-page checks while leaving `runtime-wal-ack` as the fast
  semantic gate.
- `cargo xtask test-slice durability-release` now includes the exact
  `wsc_retained_evidence_export_modes` witness, keeping retained-evidence WSC
  export coverage in the release gate without using Cargo's slow package-level
  name filter.
- `cargo xtask test-slice durability-release` now includes the exact
  `retained_reading_missing_payload_is_not_empty_success` witness, locking the
  app-safe missing-retention posture for reading payloads, reading envelopes,
  and retained receipt support.
- `cargo xtask test-slice durability-release` now includes the exact
  `recovery_plan_bootstraps_from_wal_root` witness, locking recovery plan
  bootstrap posture without using Cargo's slow package-level name filter.
- `cargo xtask test-slice durability-release` now includes the exact
  `wal_recovery_rebuilds_all_durability_indexes` witness, locking committed-only
  rebuild coverage for durability indexes without using Cargo's slow
  package-level name filter.
- `cargo xtask test-slice durability-release` now includes the exact
  `materialization_outbox_recovery_returns_typed_posture` witness, locking
  typed materialization outbox recovery posture into the release gate.
- `cargo xtask test-slice durability-release` now includes the exact
  `wal_process_crashpoints` witness, promoting the process-kill WAL crashpoint
  runner from future descriptor to release-gate evidence.
- `cargo xtask dind` now defaults to run mode and includes the exact
  `dind_durability_convergence_gate` witness, proving live WAL execution,
  read-only WAL recovery, WSC import, and retained-material reveal agree on the
  same app-facing receipt and bounded reading while missing or corrupt support
  material returns typed obstruction.
- `cargo xtask test-slice durability-release` now includes the exact
  `dind_durability_convergence_gate` witness so the release slice also carries
  the DIND durability convergence proof.
- `warp-core` trusted runtime hosts now configure runtime WAL through
  `TrustedRuntimeWalConfig`, including in-memory and filesystem-backed
  adapters. `TrustedRuntimeWalStoreKind` exposes the configured adapter kind as
  host-owned read-only evidence, filesystem roots recover pending and decided
  submissions after host reconstruction, reopened filesystem adapters continue
  the committed LSN/digest chain, filesystem commits are marked
  `StrictFilesystem`, read-only filesystem recovery preserves torn/corrupt tail
  posture, host-test-only filesystem fault plans inject append, flush, and
  manifest failures to prove submission/tick rollback, and `TrustedRuntimeApp`
  remains limited to submit and observe surfaces.
- Added an Echo 1.0 release contract that records the four binary release gates,
  compatibility policy, evidence requirements, and GitHub Project boundary
  without carrying live roadmap state in the repository.
- Recast the WAL/WSC packet as stable durability doctrine and added guards that
  reject live roadmap issue inventories while preserving WAL authority, graph
  projection, WSC export modes, storage locators, and bootstrap recovery
  language linked to issue `#521`.
- `warp-core` now hardens the first braids/strands roadmap goalpost: `Strand<P>`
  fields are no longer publicly constructible, `Strand::new(...)` validates
  typestate/runtime-posture coherence before construction, public strand tests
  use fixture builders and accessors, `ProofEnvelope::validate_shape(...)`
  returns structured `ProofError`, and invalid braid lifecycle transitions
  report typed `BraidTransitionKind` instead of action strings.
- `warp-core` now locks the second braids/strands roadmap goalpost with golden
  vectors for replay-trace proof-envelope identity, proofless and
  proof-bearing braid shell identity, revealed and sealed member identity, and
  sealed-member salt effects. The vector metadata marks these identities as
  E1 scaffolding identity, and API docs now state that deterministic member
  blinding defaults are reproducibility tools, not unlinkability boundaries.
- `warp-core` now begins the third braids/strands roadmap goalpost with
  append-only braid membership history. `BraidMembershipEntry` and
  `Braid::membership_history()` expose accepted `MemberWoven` facts as a
  read-only projection over the braid event log, while `frontier()` remains the
  current membership projection.
- `warp-core` now exposes historical braid membership views through
  `BraidMembershipCursor`, `Braid::current_membership_cursor()`, and
  `Braid::membership_at(...)`. The cursor is a half-open event-log interval, so
  later woven members do not appear in earlier membership views.
- `warp-core` now exposes `BraidMembershipDiff` through
  `Braid::diff_membership(...)`, reporting deterministic added and ended
  membership projection facts between historical cursors while reserving
  revealed/concealed fact slots for future lawful disclosure evidence.
- `warp-core` now exposes retained braid shell replay/audit facts through
  `audit_braid_shell(...)` and `BraidShellAudit`, including member verdicts,
  support/frontier digests, posture floor, proof binding, and explicit
  self-witness integrity-only posture.
- The braids/strands hardening docs now define the Braid Flight Recorder and
  Causal X-Ray lower-mode output target over historical membership, diff, shell
  audit, proof-binding, and witness-posture facts.
- `warp-core` now completes the fourth braids/strands roadmap goalpost with
  typed witness receipts, witness kinds, a verifier-shaped witness backend
  boundary, deterministic simulator fixtures, explicit witness compatibility
  rules, generic sealed membership presentations, disclosure budget labels, and
  braid shell audit receipts that keep E1 self-witnessing marked as
  integrity-only local evidence. The self-witness simulator rejects non-E1
  compatibility requests with a typed `UnsupportedCompatibility` error instead
  of minting stable public identity for scaffolding evidence. Sealed membership
  presentations validate that their witness receipt subject and evidence
  digests bind the braid coordinate, purpose, authority domain, member
  commitment, and disclosure budget.
- `warp-core` now completes the fifth braids/strands roadmap goalpost with a
  named plurality law registry, machine-readable Law Cards, typed law
  references and versions in braid shell replay/audit readings,
  adapter-provided law-family routing through authority domains, and typed law
  obstruction evidence for unsupported or unauthorized law execution. Law
  references and braid shell policy ids reject all-zero names before replay,
  collapse-derived shells report collapse policy ids as collapse laws, and law
  versions reject zero before registration. Law readings derive integrity-only
  posture from witness attestation strength, so non-self integrity-only receipts
  are not promoted to external witness evidence, and they reject witness
  receipts whose subject digest does not match the retained support digest.
  Collapse-derived shells also reject records whose shell policy id diverges
  from the nested collapse policy id.
- The braids/strands hardening docs now define Goalpost 6 for topology intents
  and WAL recovery, making strand forks, braid event logs, retained braid
  shells, and replica suffix import explicit WAL/WSC hardening work rather than
  process-local topology state.
- `warp-core` now enforces the v1 single-writer-head strand invariant through
  both `Strand::new(...)` and `StrandRegistry::insert(...)`, and runtime strand
  forking constructs the registered relation through the same constructor
  boundary used by external callers.
- `warp-core` casting a dynamically postured strand to statically shared now returns a semantically precise `PostureObstruction::PostureMismatch` instead of `PostureObstruction::NarrowingRefused`.
- `warp-core` renamed `ProofEnvelope::verify` to `validate_shape` and updated error variants to `ProofShapeValidationFailed` to accurately reflect shape/input checks rather than full cryptographic proof verification.
- `warp-core` strand creation now carries explicit `RetentionPosture` through
  `ForkStrandRequest`, `ForkStrandReceipt`, and `Strand`. Session-default and
  debugger fork constructors choose posture policy explicitly, session-default
  work always records `PostureDerivation::SessionDefault`, debugger forks never
  silently become `Shared`, and `StrandRegistry` rejects incoherent retained
  posture such as `Shared` without an admission scope.
- `warp-core` import admission receipts now bind local source-shared import
  admission to an explicit imported artifact identity. A receipt minted for one
  imported artifact cannot admit another import into a local shared admission
  scope.
- `warp-core` retained plural settlement artifacts now persist their causal
  posture in `ProvenanceEventKind::PluralArtifact` and include the posture tag
  in canonical provenance-event hashing.
- `warp-core` now exposes a generic contract obstruction taxonomy for
  product-facing contract-host surfaces. `ContractObstructionKind`,
  `ContractObstructionSubject`, and `ContractObstruction` classify unsupported
  operations, unsupported queries, admission obstructions, runtime faults,
  missing retention, stale basis, residual readings, and budget limits without
  importing application-domain failure names into core or treating runtime
  faults as lawful domain rejections.
- `warp-core` now exposes retained evidence references and
  missing-retention posture for contract-hosted evidence. `RetainedEvidenceRef`
  binds installed contract identity, retained role, semantic digest, content
  hash, and byte length; `RetainedEvidencePosture` returns either available
  evidence or typed `MissingRetention` obstruction. CAS hashes remain byte
  identities only and cannot stand in for semantic reading or evidence
  coordinates.
- `warp-core` now exposes a local witnessed-submission persistence shell.
  `WitnessedSubmissionPersistenceSnapshot` pairs accepted submission records
  with canonical ingress envelopes so hosts can persist accepted-but-not-yet-
  ticked work and restore duplicate detection plus envelope material without
  staging scheduler-visible inbox work, ticking, dispatching handlers, or
  executing contracts.
- `warp-core` now exposes a local product-facing intent outcome surface.
  `submit_app_intent(...)` returns an `IntentSubmissionHandle` without ticking
  or staging runtime ingress, and `observe_app_intent_outcome(...)` maps
  internal scheduler correlation into `IntentOutcome::{Unknown, Pending,
Applied, Rejected, Obstructed}` with receipt evidence and typed contract
  obstruction posture.
- `echo-registry-api`, `echo-wesley-gen`, and `warp-core` now enforce local
  contract/API compatibility at the installed package boundary. Generated
  registries carry Echo contract ABI, Wesley generator, and contract-host
  helper API versions; host verification policy rejects version drift before
  package install; and installed contract receipt/reading evidence cites the
  verified compatibility metadata without granting execution or query
  authority.
- `warp-core` now exposes a reference trusted runtime host loop for the local
  contract-host path. `TrustedRuntimeHost` owns generated package installation,
  ticketed ingress staging, scheduler passes, until-idle policy, and read-only
  observation service access, while `TrustedRuntimeApp` exposes app-facing
  submit/observe/query methods without tick, package-install, ingress-staging,
  or fault-recovery authority.
- `warp-core` now has an external contract proof fixture for the v0.1.0 local
  contract-host path. The fixture installs a generated-style package with a
  mutation, conflict-capable mutation, and QueryView query; submits non-trivial
  canonical vars; executes only through scheduler-owned ticks; observes a
  bounded contract reading; retains reading payload and receipt evidence
  through `echo-cas` semantic coordinates; and replays witnessed submission
  history to the same observed intent outcome. The fixture keeps application
  nouns inside the test package and generated payload shape, not in Echo core.
- `warp-core` now has a serious external-consumer-shaped contract fixture for
  the local contract-host path. The fixture uses hot-text-style document edit
  names only in test code, installs through the generic package boundary,
  submits through the app-facing host handle, produces a footprint-conflict
  rejection for overlapping edits, observes a bounded QueryView reading, and
  retains both reading payload and receipt evidence through semantic
  coordinates.
- `xtask test-slice` now includes `contract-path-release`, a narrow local
  v0.1 contract-host release witness. The slice runs the installed contract
  pipeline replay tests, reference trusted host loop test, and serious external
  consumer fixture without requiring developers to run the full DIND suite for
  normal local iteration.
- `xtask test-slice` now includes `runtime-wal-ack`, a narrow runtime WAL
  ACK witness. The slice runs WAL-backed app-facing submission acceptance,
  scheduler tick receipt commit-before-publish, recovered runtime indexes,
  CLI submission-posture JSON for filesystem runtime WAL roots, stale-claim
  guard, and generated man-page checks.
- The docs now include an executable local contract-host quickstart and a
  v0.1.0 authority-boundary audit. The quickstart points developers at
  `cargo xtask test-slice contract-path-release`, names the app-facing and
  trusted-host APIs, and documents compatibility and retention boundaries. The
  audit records current evidence that application code cannot tick, stage
  ingress, install packages, or recover scheduler faults through the app
  surface.
- `echo-cas` semantic retention now supports bounded byte-range lookup through
  `RetainedBlobIndex::load_range(...)`. Range lookup requires the exact
  semantic coordinate, enforces the caller's byte budget, and returns typed
  `RetentionError` variants for missing coordinates, missing content,
  over-budget requests, or out-of-bounds ranges. Content-hash lookup remains a
  byte lookup only; semantic success still requires coordinate match.
- `echo-cas` semantic retention now fails closed when the same
  `SemanticBlobCoordinate` is retained with different bytes. Retaining the same
  coordinate with the same content is idempotent, while conflicting content
  returns `RetentionError::SemanticCoordinateConflict`. Bounded range lookup now
  proves the semantic coordinate exists before reporting range-budget errors.
- `echo-cas` now provides a local semantic retention index above the
  content-only blob store. `RetainedBlobIndex` maps
  `SemanticBlobCoordinate` values to retained descriptors for contract
  artifacts, receipts, witnesses, reading payloads, reading envelopes, and
  observer artifacts while preserving the rule that `BlobHash` names bytes
  only. Retained blobs can be loaded by content hash or exact semantic
  coordinate, equal bytes under different semantic coordinates do not alias,
  and missing coordinates or missing bytes return typed `RetentionError`
  variants instead of fake successful reads.
- `warp-core` QueryView readings now carry a `QueryReadingIdentity` in
  `ReadingEnvelope`. The identity binds query id, domain-separated vars digest,
  resolved basis digest, requested aperture digest, observer plan, and
  installed contract evidence when present, while keeping payload bytes in
  `ObservationPayload::QueryBytes`. Tests prove reading identity changes when
  query vars, query id, causal basis, schema/observer plan, or budget changes.
  Over-budget reads still obstruct with `BudgetExceeded`; residual readings
  remain explicit posture rather than fake complete payloads.
- `warp-core` query reading identity now excludes observation freshness
  metadata from the basis digest. The same QueryView against the same resolved
  commit keeps a stable `QueryReadingIdentity` even if unrelated runtime-owned
  tick progress changes the observation freshness watermark.
- `warp-core` now publishes observation artifacts under observation contract
  version 4 and `echo:observation-artifact:v4` because contract evidence, query
  reading identity, and retained-evidence posture are now part of the canonical
  reading envelope hashed into observation artifacts.
- `echo-wasm-abi` now reports `ABI_VERSION` 12 for the expanded
  `ReadingEnvelope` response shape. Legacy retained reading envelopes that omit
  the new optional contract, query identity, and retained-evidence fields
  decode those fields as `None` or empty vectors.
- `warp-core` now attaches contract package evidence to installed contract
  readings and receipt correlations. Installed QueryView readings carry
  package id, package name/version, artifact hash, schema hash, codec identity,
  registry version, query op id, and operation kind in the `ReadingEnvelope`.
  Installed mutation receipt correlations copy the same package evidence from
  ticketed runtime ingress after scheduler-owned execution. Built-in reads and
  non-package observers can still leave this evidence empty. The evidence is
  metadata only: it does not grant tick authority, mutate state, replace
  semantic reading identity, or act as a CAS lookup key.
- `warp-core` now connects the installed contract package boundary to the
  witnessed intent pipeline. Package-supported canonical EINT mutation ids can
  be staged through ticketed runtime ingress only after Echo has witnessed the
  submission and verified an installed package owns the op id; unsupported
  installed-contract mutation ids are rejected before they become
  runtime-visible scheduler work. The new installed-contract intent pipeline
  tests prove application submission does not tick or execute, ticketed ingress
  stages without executing, scheduler-owned ticks dispatch the installed
  mutation handler, conflict rejection is a final tick outcome with blocker
  attribution, duplicate submits do not create hidden retries, witnessed
  submissions can be replayed back into pending ingress history without staging
  inbox work, and the replayed pipeline converges to the same receipt
  correlation and observed outcome. Replayed witnessed submission records
  preserve generation continuity so the next live submission receives the next
  contiguous generation instead of skipping ahead.
- `warp-core` now exposes an installed contract package registry boundary for
  runtime-owner host adapters. An installed package binds generated registry
  metadata, schema hash, codec identity, package artifact identity, supported
  mutation op ids, mutation handler rules, supported query op ids, and read-only
  query observers before the handlers or observers are installed into
  `Engine`. The boundary verifies the generated `RegistryProvider` with
  `echo-registry-api`, rejects unknown operation ids, rejects mutation/query kind
  mismatches, rejects mutation rules whose generated rule name does not bind the
  declared mutation op id, rejects duplicate package operation ids, and
  preflights package-internal rule name/id conflicts plus engine-level rule and
  observer conflicts before mutating engine state. This does not add dynamic
  plugin loading, application-controlled ticks, streaming subscriptions, or
  domain nouns to `warp-core`.
- `echo-wesley-gen --contract-host` now emits std-only query observer host
  helpers against `warp-core`'s `ContractQueryObserver` boundary. Generated
  query helpers include deterministic authored observer plan identity, typed
  context-vars decoders that return `Result` on malformed canonical vars, and
  typed observer constructors that install read-only host closures through
  `Engine::register_contract_query_observer`. The core observer function
  boundary now returns a typed `Result`, so decode failures and host observer
  failures are explicit observation errors. The generated smoke crate proves
  mutation host helpers and query observer helpers install together without
  giving query observers write authority, tick authority, or application nouns
  in core.
- `warp-core` now routes `QueryView`/`Query` observations to installed
  contract query observers. Installed observers are keyed by generated query op
  id, receive canonical vars bytes plus the resolved causal basis, return
  `ObservationPayload::QueryBytes`, and stamp the emitted `ReadingEnvelope` with
  the authored observer plan identity. Unsupported query ids remain typed
  `UnsupportedQuery` errors, artifact identity changes when query vars, op id,
  schema/plan identity, or basis changes, and observer-reported residual posture
  participates in bounded reading evidence. This does not add streaming
  subscriptions, generated query observer helpers, dynamic plugin loading, or
  application-controlled execution.
- `echo-wesley-gen` now supports `--contract-host`, an opt-in generated helper
  surface for installed `warp-core` mutation handlers. Generated mutation
  helpers now include stable contract command-rule names, op-id matchers,
  typed vars decoding from scheduler-materialized EINT runtime ingress events,
  base runtime-ingress read footprints, and rule constructors that accept
  host-supplied executor and footprint functions. A generated toy-counter smoke
  crate proves the emitted helpers install into `warp-core` and run only during
  scheduler-owned ticks. This flag is std-only and does not implement QueryView,
  dynamic plugin loading, or a generated application mutation body.
- `warp-core` now exposes a scheduler-owned installed contract host seam for
  EINT-backed mutation handlers. Host/generated `cmd/*` rules can read a
  scheduler-materialized runtime ingress event, match its EINT operation id,
  borrow canonical vars bytes for generated decoding, and extend a standard
  runtime-ingress read footprint with handler-specific writes. Tests prove an
  installed toy contract handler does not run during application dispatch, runs
  only during `SchedulerCoordinator::super_tick(...)`, and ignores nonmatching
  EINT operation ids. This does not generate Wesley handler rules, implement
  QueryView, add dynamic plugin loading, or allow application code to tick the
  runtime.
- `warp-core` now records runtime-local scheduler fault quarantine posture after internal
  scheduler faults. Lawful receipt-level rejections remain normal tick outcomes
  and do not fault heads. Scoped internal head faults roll back the failed
  `SuperTick` attempt, record scheduler fault evidence, quarantine only the
  failing writer head, and allow unrelated heads to proceed on later ticks.
  Unscoped panic faults mark the runtime globally faulted until trusted
  runtime recovery resolves the fault. Generic head eligibility changes do not
  clear fault quarantine. Durable control-plane/provenance publication for
  scheduler fault evidence remains follow-up work. Trusted host adapters can
  enable `warp-core/trusted_runtime` to construct the recovery authority; the
  authority remains unavailable to ordinary application builds.
- `warp-core` now exposes a zero-write `observe_intent_outcome(...)` polling
  surface over witnessed submission ids. The observation reports
  `UnknownSubmission`, `Pending` with optional ticketed-ingress identity, or
  `Decided` with the scheduler-owned receipt correlation and typed receipt
  decision once a ticketed submission reaches a tick receipt. The decision
  reports applied entries or rejected entries with deterministic rejection reason
  and blocker attribution. This does not stream updates, dispatch installed
  handlers, execute contracts outside scheduler-owned ticks, or introduce
  automatic retry.
- `warp-core` now records scheduler-owned receipt correlations for ticketed
  runtime ingress. After `SchedulerCoordinator::super_tick(...)` commits a
  ticketed ingress batch, Echo indexes the witnessed submission id, admission
  ticket digest, ticketed ingress id, ingress id, writer head, logical tick
  coordinates, receipt digest, and commit hash. Correlations are created only
  after scheduler-owned ticks and only for ticketed runtime ingress; legacy
  direct inbox ingress remains uncorrelated. This does not expose intent
  outcome observation, dispatch installed handlers, execute contracts outside
  scheduler-owned ticks, or introduce automatic retry.
- `warp-core` now exposes a ticketed runtime ingress boundary.
  `WorldlineRuntime::submit_intent(...)` records witnessed submission history
  without entering a head inbox, ticking, dispatching handlers, or mutating
  application state. `WorldlineRuntime::ingest_ticketed_invocation(...)` stages
  a witnessed submission into runtime ingress only when the caller holds the
  explicit `TicketedRuntimeIngressAuthority` runtime-owner token and supplies an
  `OpticAdmissionTicket`, records deterministic ticketed-ingress correlation
  material, rejects unknown or mismatched submissions, and treats duplicate
  staging of the same ticket/submission pair idempotently. This does not
  correlate tick receipts, expose intent outcome observation, dispatch installed
  handlers, execute contracts outside scheduler-owned ticks, or introduce
  automatic retry.
- `warp-core` optic invocation admission now issues an `OpticAdmissionTicket`
  after BasisResolution, ApertureResolution, BudgetResolution, RuntimeSupport,
  capability identity coverage, InvocationAdmission, SchedulerAdmission,
  SchedulerWorkCandidate, and LawWitness all resolve. The ticket binds the
  registered artifact handle, artifact hash, operation id, requirements digest,
  canonical variables digest, request digests, law witness digest, and a
  deterministic ticket digest, and publishes an `AdmissionTicketIssued` graph
  fact with the same invocation-binding material. Echo-owned admission evidence
  fixture recorders now require an explicit `OpticAdmissionEvidenceAuthority`
  token, making the host/runtime-owner boundary explicit before test fixture
  evidence can be recorded; the runtime-owner constructor is only available
  behind `warp-core`'s internal `host_test` feature. This does not enqueue
  scheduler work, enter runtime ingress, tick, dispatch handlers, execute
  contracts, correlate tick receipts, or observe intent outcomes.
- `warp-core` now records a narrow WitnessedIntentSubmission ledger when
  `WorldlineRuntime::ingest(...)` accepts canonical application ingress. The
  runtime derives a deterministic `submission_id` from the resolved writer head
  and content-addressed `ingress_id`, assigns an Echo-owned
  `submission_generation` for intake/audit correlation, and returns the same
  submission identity for duplicate pending or committed ingress without
  appending duplicate semantic submission history. This ledger does not tick,
  mutate application state, dispatch handlers, enqueue scheduler work, issue law
  witnesses, issue admission tickets, or make submission order decide scheduler
  order. `DispatchResponse` now carries optional `submission_id` and
  `submission_generation` fields for application ingress, and the WASM ABI
  version is now 10.
- `warp-core` optic invocation admission now has a narrow
  SchedulerWorkCandidate boundary. After BasisResolution,
  ApertureResolution, BudgetResolution, RuntimeSupport, capability
  identity coverage, InvocationAdmission, and SchedulerAdmission all
  resolve, Echo checks runtime-owned scheduler work candidate facts for the
  registered artifact handle. Without that Echo-owned scheduler work candidate
  fact, the ladder obstructs at `SchedulerWorkUnavailable`; with the exact
  `scheduler-work-candidate:resolved-fixture` fixture, the ladder advances to
  `LawWitnessUnavailable`. Scheduler work candidate fixture recording is scoped
  through Echo-issued artifact handles, publishes idempotent graph facts, and
  rejects unknown handles without publishing scheduler work candidate evidence.
  This does not add law witnesses, admission tickets, scheduler enqueueing,
  handler dispatch, execution, or caller-supplied scheduler work testimony.
- `warp-core` optic invocation admission now has a narrow LawWitness
  boundary. After BasisResolution, ApertureResolution, BudgetResolution,
  RuntimeSupport, capability identity coverage, InvocationAdmission,
  SchedulerAdmission, and SchedulerWorkCandidate all resolve, Echo checks
  runtime-owned law witness facts for the registered artifact handle. Without
  that Echo-owned law witness fact, the ladder obstructs at
  `LawWitnessUnavailable`; with the exact `law-witness:resolved-fixture`
  fixture, the ladder can issue an admission ticket. Law witness fixture
  recording is scoped through Echo-issued artifact handles, publishes idempotent
  graph facts, and rejects unknown handles without publishing law witness
  evidence. This does not enqueue scheduler work, dispatch handlers, execute
  contracts, or accept caller-supplied law witness testimony.
- `warp-core` optic invocation admission now has a narrow SchedulerAdmission
  boundary. After BasisResolution, ApertureResolution, BudgetResolution,
  RuntimeSupport, capability identity coverage, and InvocationAdmission all
  resolve, Echo checks runtime-owned scheduler admission facts for the
  registered artifact handle. Without that Echo-owned scheduler admission fact,
  the ladder obstructs at `SchedulerAdmissionUnavailable`; with the exact
  `scheduler-admission:resolved-fixture` scheduler admission fixture, the
  ladder advances to `SchedulerWorkUnavailable`. Scheduler admission fixture
  recording is scoped through Echo-issued artifact handles, publishes
  idempotent graph facts, and rejects unknown handles without publishing
  scheduler admission evidence. This does not add admission tickets, law
  witnesses, scheduler work, scheduler enqueueing, handler dispatch, execution,
  or caller-supplied scheduler admission testimony.
- `warp-core` optic invocation admission now has a narrow InvocationAdmission
  boundary. After BasisResolution, ApertureResolution, BudgetResolution,
  RuntimeSupport, and capability identity coverage all resolve, Echo
  checks runtime-owned admission facts for the registered artifact handle.
  Without that Echo-owned admission fact, the ladder obstructs at
  `InvocationAdmissionUnavailable`; with the exact
  `invocation-admission:resolved-fixture` admission fixture, the ladder
  advances to `SchedulerAdmissionUnavailable`. Invocation admission fixture
  recording is scoped through Echo-issued artifact handles, so caller-supplied
  invocation bytes and capability presentations cannot supply admission
  testimony. This does not add admission tickets, law witnesses, scheduler
  admission, scheduler work, handler dispatch, execution, or successful grant
  validation.
- `warp-core` optic invocation admission now has a narrow RuntimeSupport
  boundary. After BasisResolution, ApertureResolution, and
  BudgetResolution all resolve, Echo checks runtime-owned support facts for
  the registered requirements digest. Without that Echo-owned support fact,
  admission still obstructs at `RuntimeSupportUnavailable`; with the exact
  `runtime-support:resolved-fixture` support fixture and no Echo-owned
  invocation admission fact, the ladder advances to
  `InvocationAdmissionUnavailable`. Runtime support fixture recording is scoped
  through Echo-issued artifact handles, so unknown handles cannot publish
  support facts, repeated recordings for the same requirements digest do not
  duplicate support facts, and registration rejects artifacts whose stored
  requirements digest does not match the artifact requirements digest. This does
  not add caller-supplied runtime support testimony, admission tickets, law
  witnesses, scheduler work, execution, budget reservation, or successful grant
  validation.
- `dispatch_optic_intent(...)` and the default `KernelPort` optic dispatch path
  now reject EINT payloads that use Echo's reserved scheduler/control op id,
  closing the remaining application-facing control-intent ingress path.
- `warp-core` optic invocation admission now has a narrow ApertureResolution
  boundary. Identity-covered invocations with exact fixture basis bytes
  `basis-request:resolved-fixture` and exact fixture aperture bytes
  `aperture-request:resolved-fixture` progress past aperture resolution and
  still obstruct at `UnsupportedBudgetResolution`; unsupported aperture shapes
  continue to obstruct at `UnsupportedApertureResolution`, and aperture
  resolution remains unreachable when basis resolution fails. This does not
  issue admission tickets, law witnesses, scheduler work, execution, budget
  evaluation, runtime support checks, or successful grant validation.
- `warp-core` optic invocation admission now has a narrow BasisResolution
  boundary. Identity-covered invocations with exact fixture basis bytes
  `basis-request:resolved-fixture` progress past basis resolution and still
  obstruct at `UnsupportedApertureResolution`; all unsupported non-empty basis
  shapes continue to obstruct at `UnsupportedBasisResolution`. This does not
  issue admission tickets, law witnesses, scheduler work, execution, aperture
  resolution, budget evaluation, runtime support checks, or successful grant
  validation.
- `warp-core` optic invocation admission now has a budget/runtime-support
  obstruction shell. Empty budget request bytes obstruct as
  `MissingBudgetRequest`; `UnsupportedBudgetResolution` and
  `RuntimeSupportUnavailable` are defined as future vocabulary but remain
  unreachable until basis and aperture resolution exist.
- `docs/design/budget-and-runtime-support-optic-admission.md` defines budget as
  caller-supplied bounded-resource context and runtime support as Echo-owned
  capability checking against registered artifact requirements, not caller
  testimony.
- `warp-core` optic invocation admission now has an aperture-bound obstruction
  shell. Empty aperture request bytes obstruct as `MissingApertureRequest`;
  `UnsupportedApertureResolution` is defined as future vocabulary but remains
  unreachable until basis resolution exists because aperture semantics are scoped
  inside a resolved causal basis.
- `docs/design/aperture-bound-optic-admission.md` defines aperture as the
  visibility/effect window over a resolved basis and pins the rule that basis
  resolution gates aperture resolution.
- `warp-core` optic invocation admission now has a basis-bound obstruction
  shell. Empty basis request bytes obstruct as `MissingBasisRequest`; identity
  covered capability presentations still obstruct as `UnsupportedBasisResolution`
  because Echo has not wired basis resolution, admission tickets, law witnesses,
  scheduler work, or execution into invocation admission.
- `docs/design/basis-bound-optic-admission.md` defines the current basis
  boundary: basis selection is explicit admission context, and covered authority
  material still cannot authorize execution without basis resolution.
- `warp-core` optic invocation admission can now route bound capability
  presentations through a narrow `CapabilityPresentationValidator` to publish
  sharper grant-validation obstruction facts while preserving conservative
  `CapabilityValidationUnavailable` invocation refusal. Identity coverage still
  does not issue an admission ticket, law witness, scheduler work, or execution.
- `docs/design/invocation-grant-validation-obstruction-routing.md` defines the
  validator routing boundary: validation evidence refines refusal, but it does
  not create authority.
- `warp-core` now publishes `GraphFact::CapabilityGrantValidationObstructed`
  when recorded capability grant material fails narrow identity coverage against
  a registered optic artifact. The validation checks artifact hash, operation
  id, requirements digest, and explicit expiry posture, and remains
  refusal-first: it does not issue successful admission tickets, law witnesses,
  scheduler work, execution, delegation policy, quorum governance, or Continuum
  protocol.
- `docs/design/capability-grant-validation-obstruction-facts.md` defines grant
  validation obstruction as graph evidence rather than authority. A recorded
  grant can fail causally before any invocation can succeed.
- `warp-core` now publishes `GraphFact::OpticInvocationObstructed` whenever the
  optic invocation admission skeleton refuses an invocation. The fact records
  the artifact handle id, operation id, canonical variables digest, basis and
  aperture request digests, and structured obstruction kind without creating a
  success admission ticket, law witness, execution, scheduler output, or
  counterfactual candidate.
- `docs/design/invocation-obstruction-graph-facts.md` defines the invocation
  refusal publication boundary: registered handles are not authority, and
  invocation obstruction facts are causal refusal evidence rather than
  counterfactual worlds.
- Local verification now maps `warp-core` optic artifact and causal fact source
  changes to the exact integration test targets they exercise, avoiding broad
  Cargo name-filter runs while preserving targeted smoke coverage.
- `warp-core` now publishes in-memory causal graph facts from optic artifact
  registration. Successful registration emits `GraphFact::ArtifactRegistered`,
  computes a deterministic `FactDigest`, and links that digest from an
  `ArtifactRegistrationReceipt`; obstructed registration emits
  `GraphFact::ArtifactRegistrationObstructed` without issuing a handle or
  success receipt. Fact digests use explicit domain tags, field tags,
  present/absent markers, and length-prefixed bytes, not JSON.
- `docs/design/graph-fact-publication-skeleton.md` defines the first substrate
  publication boundary: facts are world statements, receipts explain
  publication/refusal boundaries, and registration facts are the first
  in-memory proof that Echo can describe its own runtime decisions.
- `echo-wesley-gen` now imports real `wesley-core` 0.0.4 runtime optic
  artifacts into `warp-core` registration structs, preserving Wesley artifact
  hashes, schema ids, operation ids, requirements digests, and registration
  descriptors while keeping `warp-core` free of a Wesley dependency. Echo still
  owns opaque runtime-local `OpticArtifactHandle` issuance. Imported admission
  requirements now preserve Wesley-owned canonical requirement bytes, codec id,
  and digest directly from `OpticAdmissionRequirementsArtifact`; downstream
  runtimes must not serialize Wesley structs to create admission truth.
- `docs/procedures/DIRECT-MAIN-EXCEPTION-LOG.md` records the 2026-05-14
  docs-only direct-main exception for the Echo graph model checkpoint, including
  authorization context, exact commits, validation, changed files, and the
  future rule to prefer PRs unless an emergency or docs-only fast path is
  explicitly authorized. Future exception records must also cite explicit
  authorizer identity and authorization evidence.
- `docs/design/built-in-echo-graph-data-model.md` defines Echo's native
  graph ontology for future optic admission, authority, transaction atomicity,
  receipts, witnessed readings, footprint addressing, transaction-local object
  identity, worldlines, strands, attachments, provenance, materialization,
  import/export, and settlement.
- `docs/design/obstruction-receipt-boundary.md` distinguishes causal
  obstruction receipts from counterfactual retention: refusal is a causal event
  but not admission, and counterfactuals begin only after a rewrite is legally
  admitted and then left unselected at the scheduler boundary.
- `warp-core` now attaches an `ObstructionReceipt` to capability grant intent
  refusals. The receipt records causal refusal context and remains explicitly
  `RewriteDisposition::Obstructed`, not an admission ticket, law witness, or
  counterfactual candidate. It also carries the authority policy id/posture used
  to classify the refusal when that policy context is present. Receipt input
  bytes are rebuilt on demand for digest verification instead of being stored on
  every refusal receipt.
- `docs/design/transaction-optic-atomicity-model.md` defines Echo's doctrine for
  atomic composite optics: one basis, one admission surface, transaction-local
  execution, one committed delta, and receipt-emitting refusal or admission. It
  also pins the rule that policy evaluation reading graph state is an atomic
  causal phase, not a detached preflight query.
- `warp-core` now has an Echo-owned `OpticArtifactRegistry` registration proof
  for Wesley-compiled optic artifacts. The registry verifies artifact id,
  artifact hash, schema id, operation id, and requirements digest before
  storing admission requirements internally and returning an opaque
  `OpticArtifactHandle`.
- `warp-core` now has an optic invocation admission skeleton that resolves
  registered artifact handles internally and obstructs unknown handles,
  operation mismatches, and registered-handle invocations without capability
  presentation. Admission outcomes are must-use, and placeholder capability
  presentations still obstruct until grant validation is wired into invocation
  admission. The registration and invocation regression fixtures avoid
  `expect(...)` so all-target Clippy remains clean.
- Optic invocation obstruction now returns a ticket-shaped pre-admission
  posture carrying the invocation handle, operation id, canonical variables
  digest, basis request, aperture request, and structured obstruction reason.
  This is not a success ticket and does not authorize execution.
- Optic invocation admission now classifies capability presentation obstruction
  without validating grants: missing, malformed, unbound, and placeholder
  presentations all remain obstructed until real bounded grant validation
  exists.
- `warp-core` now has an Echo-owned capability grant intent obstruction
  skeleton. `CapabilityGrantIntentGate` records well-formed submitted authority
  intents deterministically, obstructs malformed, missing-issuer,
  invalid-delegation, scope-escalation, replay/duplicate, and unsupported-policy
  grant intents, and keeps all submissions from becoming authority until future
  witnessed grant admission exists.
- Echo-owned WASM package boundary tooling: `scripts/build-warp-wasm-package.sh`
  now builds `crates/warp-wasm/pkg` with the bundler target and the package
  export smoke test imports `crates/warp-wasm/pkg/rmg_wasm.js` to verify the
  JavaScript byte ABI surface expected by consumers.
- The WASM package export smoke test now runs through
  `scripts/tests/warp_wasm_package_exports_test.sh`, which rebuilds the package
  before importing it so the export witness cannot pass against a stale package.
- Stack Witness 0001 drift lock — `warp-wasm` now mirrors Wesley's fixture
  vectors for the jedit-through-Echo walking skeleton and verifies Echo's
  fixture op ids, buffer-inclusive fixture vars bytes, the
  `wesley-binary/v0` target codec marker, helper entrypoints, and expected
  `QueryBytes("hello")` payload bytes against that vector.
- `echo-registry-api::verify_contract_artifact(...)` — generic load-time
  verification for Wesley-generated registries, including schema/codec/layout
  checks, expected footprint certificate hashes, optional generated artifact
  hashes, and a policy switch requiring all mutation operations to be backed by
  an expected certificate before the artifact is treated as
  compile-time-certified.
- Cycle 0003 (dt policy) — ratify fixed timestep as default, variable-dt
  as opt-in admitted stream, braidability constraint for settlement.
- `KERNEL_strand-contract` backlog item — strand as a first-class
  relation with exact fields, invariants, lifecycle, and TTD mapping.
- `KERNEL_strand-settlement` backlog item — deterministic settlement
  semantics (compare → plan → import → conflict artifact).

- `crates/method/` — standalone METHOD library crate (cycle 0002).
  `cargo xtask method status` and `cargo xtask method status --json`
  for backlog lane counts, active cycles, and legend load.
- Adopt METHOD: backlog lanes, legends, cycle loop, BEARING signpost.
- `docs/DOCS_AUDIT.md` — full audit of every file in the docs corpus.
- `docs/BEARING.md` — current direction and tensions signpost.
- Four legends: KERNEL, MATH, PLATFORM, DOCS.
- Seven asap backlog items (five xtask METHOD commands, docs cleanup,
  roadmap migration).
- Three graveyard entries (BOAW naming, 5x Duty Model, unimplemented
  future specs).

### Fixed

- Completed shadow application-root benchmark rounds are invalid when their
  recorded incremental/rebuild or live/replay parity is missing or failed, including
  builds without `delta_validate`.

- F5 benchmark validation rejects observations from a different executed
  workload, including runs without a pinned script golden.

- Stale-basis Action corroboration (#837) reads every slot a retained tick
  wrote, not only its declared `out_slots`. Runtime-ingress materialization
  writes the event node, its intent attachment and its kind edge outside any
  rule footprint; those writes were invisible to the interval check. A tick
  that upserts or deletes a warp instance now makes the interval's writes
  unknown, so a stale Action across it keeps the whole-frontier rule.

- Outgoing-edge bucket iterators expose their exact remaining length without
  inspecting edges, so bounded readers can precharge the entire source bucket
  before filtering by type.

- The native pure interpreter evaluates bounded UTF-8 byte predicates with
  complete aperture charging and typed Boolean values. Native provider judgments
  independently validate matching helper/read guards and their bounded scan work.

- Pure evaluation executes compiler-produced negated input guards, including
  authored no-op refusal after checked byte-range predicates, with bounded
  decoding, combined traversal and deterministic step accounting.

- Pure evaluation accepts compiler-produced conjunctive input guards instead of
  rejecting their `all` predicate shape as an invalid artifact. Conjunctions
  retain deterministic short-circuit metering and combined traversal limits.

- `dispatch_intent` no longer stages a witnessed suffix import against the
  kernel's default worldline (#892). It ignored the request's receiving
  worldline and recorded `Staged` without the bundle and basis checks the
  library performs. Until comparable-basis transport exists, import intents
  are refused with `NOT_SUPPORTED` and nothing is admitted, staged or
  attributed.

- A tick that decides a submission no rule matched now commits and recovers
  under the WAL (#873). The WAL tick decision gains `NoMatchingRule` (code 4),
  recovery maps it to `RecoveredSubmissionPosture::DecidedNoMatchingRule`, and
  a retry reports `SubmissionRetryPosture::AlreadyDecidedNoMatchingRule`.
  Before, such a tick failed with `TickOutcomeUnavailable` and could not be
  recorded at all. Older WALs never contain the code.
- `Footprint::independent` no longer treats an unpopulated `factor_mask` as
  partition evidence. The mask fast path now applies only when both masks are
  non-zero; a zero placeholder on either side falls through to the node, edge,
  attachment, and port set checks. Previously two zero-mask footprints with
  conflicting writes compared as independent. Nothing in the engine calls it
  today (the scheduler never consults the mask), but it is public API. A
  union of footprints (`union_assign`) also stays unpopulated when either side
  with claims is unpopulated, so a composite cannot look fully masked.
- A tick with the in-memory WAL no longer costs time in proportion to the
  whole log. The host copied the in-memory log, its catalog and its indexes
  before every tick so it could undo a failed one; at 8,000 updates a tick
  took 13.5 ms. It now marks the log's end and, only if a tick fails,
  truncates back to the mark and rebuilds what is derived from the log. In
  `wal_record_cost` the in-memory update now costs about 0.22 ms at 500 and at
  8,000 updates of history.

- A commit record whose storage sync failed is no longer acknowledged. The
  record can be readable without being durable; a trusted host used to
  re-read the log after the error and treat what it found as committed, for
  submissions, scheduler ticks, causal anchors, operation installations and
  operation ticks. The filesystem store now refuses further writes after any
  failure while a commit record is written or synced, and the host takes the
  work back and refuses further WAL work with `StorageFailed` until the WAL
  is reopened, as batched submission already did. An error that arrives after
  a successful sync is still reconciled from the log.

- A trusted host takes the filesystem WAL writer lease before it runs
  writable recovery. It used to recover first and take the lease afterwards,
  so a second host that opened a log with a live writer could drop that
  writer's in-progress tail by rewriting its segment files, and only then be
  refused. The second host is now refused at the lease and modifies nothing.

- The canonical CBOR decoder in `echo-wasm-abi` no longer reserves memory in
  proportion to a length its input claims, and no longer recurses without
  bound. A header that claims more array elements, map entries or string
  bytes than the input has left is refused with `Incomplete`, and the
  comparison is made before the length is narrowed, so 32-bit and 64-bit
  targets refuse the same inputs. A container reserves at most a few slots
  before its elements are decoded, so nested headers cannot multiply the
  memory a request asks for. Nesting deeper than
  `MAX_CANONICAL_NESTING_DEPTH` (128) is refused, by the encoder as well, so
  bytes it returns always decode. Before, a nine-byte request could abort the
  process.

- Writable WAL recovery no longer removes committed records in order to drop
  an uncommitted tail. It rebuilt the whole log by deleting every segment
  file and re-appending what it kept, so a crash in between lost all
  committed history; it also synced the WAL root instead of the directory
  that holds the segments, and collapsed rotated segments into the first.
  Each segment that loses records is now rebuilt in a scratch file and
  swapped in by one rename, a segment with nothing to drop is not touched,
  an emptied trailing segment is removed, and the containing directory is
  synced. A crash at any step leaves the same committed history.

- A worldline frontier retains the state root computed by its last executable-operation Action commit and returns it without hashing until the graph is next accessed mutably. An Action tick after the first now hashes the whole reachable state once instead of twice. Debug builds hash again to check each retained root, so they do not get the saving. The graph field of `WorldlineState` is private to its module so that every mutation goes through the accessor that drops the retained root.

- A filesystem WAL writer that takes over an existing log syncs its segment files before reading them as recovered history. A record that an earlier writer wrote and never synced was readable after reopen and was reported as a durable acceptance; a later power loss could still lose it.

- A scheduler pass that commits executable-operation Actions hashes the worldline's whole reachable state twice instead of three times. The root before the commit is the root the pass already computed for the frontier basis; the commit no longer computes it again.

- A scheduler pass resolves a writer head's frontier basis once instead of once per admitted executable-operation Action. Resolving it hashes the whole reachable state, so a tick's cost grew with Actions times graph size. The bases produced are unchanged.

- A scheduler pass builds and digests its retained WAL state delta once per commit instead of once per admitted Action. The WAL bytes are unchanged.

- A scheduler pass that commits executable-operation Actions no longer copies the worldline's graph. The commit wrote its patch to a copy of the graph and then replaced the original, and the pass's rollback marker held a second copy. The patch is now written in place and each replaced value is journaled before its write; rollback restores from the journal. This applies to patches of node upserts and non-portal attachment writes. A patch that changes graph structure, and a pass that runs native rules through the engine, still retains one copy. Debug builds keep a copy to check the journal.

- A worldline's initial boundary is shared instead of copied. It never changes after construction, but every scheduler rollback marker, replay checkpoint and replay base cloned the whole graph it holds. Tick cost on a large graph drops by roughly a fifth; the remaining graph-proportional copies are the live state itself.

- Scheduler rollback checkpoints no longer copy a worldline's committed tick history or committed-ingress ledger on every SuperTick. A checkpoint records the history length and the attempt journals the ingress ids it adds; rollback truncates and removes them. The trusted host no longer clones the runtime, provenance and retained Action outcomes before every tick, or the runtime before every WAL-acknowledged submission: a completed scheduler pass returns an undo handle, and Action staging and submissions are journaled. Rollback results are unchanged; tick and submission cost no longer grow with committed history.

- A strict filesystem WAL commit no longer rewrites and syncs the writer-epoch ledger and its directory after syncing the commit record. The commit record remains the durability boundary; reopening already derives each epoch's final commit from the segment. Each transaction now forces one sync instead of three. The on-disk formats are unchanged.

- Package admission rejects result projections whose expected-digest binding conflicts with the selected mutation program, before they can occupy an installed operation coordinate. Recovery applies the same rule to retained installations: a WAL that holds such a hand-built package is refused rather than reinstalled. Echo's providers never emitted that shape, and no invocation of it could be admitted. Admission likewise refuses an expected-digest path that is empty or overlaps the key or replacement path.

- Both executable mutation providers refuse transformed effect arguments instead of silently projecting the caller input into a different mutation. Direct application-input arguments remain supported; the structurally separate verifier enforces the same boundary.

- Retained local fork retries reconcile durable topology after uncertain appends, preserving the original basis and preventing duplicate fork records.

- Observation slots preflight their canonical byte bound and charge execution reads before copying Atom payloads.

- Private Ambyte runtime decoding resolves named integer types through their declared width, matching source-function provider acceptance.

- Filesystem writer takeover preserves unused LSNs after empty epochs and refuses unreconciled tails before changing the epoch ledger.

- Incremental snapshot state roots now include the existing v1 domain separator and agree with canonical snapshot hashing. Previously emitted incorrect accumulator roots are not migrated.

- The SPDX checker preserves Markdown frontmatter when it checks or repairs license headers.

- Action WAL recovery reuses ordered verified replay cursors instead of retaining a full state for each basis tick. It preserves basis, Tick, result, obstruction and conflict checks, including delayed stale bases.

- The generic operation runner names typed obstruction kinds, footprint conflicts, and missing outcomes in bounded summaries. It omits raw outcome records and invocation data on both Action error paths.

- `xtask run-edict-operation` runs outside Git and resolves relative artifact and WAL paths from the caller directory. Repository maintenance commands retain their Git-root behavior.

- `WorldlineState::state_root` documentation now states its reachable-state boundary. Detached create-if-absent writes remain bound by patch and commit identities. Hash bytes are unchanged.

- `ReadView::at` validates the aperture and derives the selected current frontier
  basis with one state hash. `ReadView::new` still checks an independently
  selected expected basis. Both retain the same aperture and trust boundaries.

- Public bounded-read compiler timeouts retain partial stdout/stderr and the
  original timeout as the failure cause.

- Bounded-read lowering recognizes only the exact unsigned primitive coordinates.
  Named structural types starting with `U` now reach ordinary type lookup, as
  they already do in independent verification and runtime parsing.

- Private read evaluation identifies the input by its verified `arg.0` identity.
  Reordering a package's local declarations no longer changes input selection.

- Read-provider lawpack validation remains separate from the pure profile's
  empty-effect requirement, preserving read acceptance and pure-effect refusal
  after integration of the strengthened pure-provider checks.

- The bounded-read public compiler witness preserves return status and raw
  streams when malformed or non-object JSONL prevents structured validation.

- Bounded-read evaluator tests now require `trusted_runtime` in Cargo and run
  in feature-enabled CI and opt-in local routes, including shared parser edits.

- Removed the bounded-read witness's unguarded image/entrypoint recipe. Public
  compiler and fresh-output runtime witnesses require a continuously guarded
  reusable worker; pre/post measurements alone are not budget enforcement.

- Generated provider helpers bind the bounded-read schema publication, including
  its exact schema identity in the helper contract and derivation materials.

- Byte-equality fixture reproduction guidance now requires guarded reusable
  compiler storage and preserves the limits of its frozen provider evidence.

- Byte-equality evaluator tests now require `trusted_runtime` in Cargo and run
  in the feature-enabled CI and opt-in local test routes. Selecting the target
  without the feature can no longer produce a zero-test success.

- The ordered-publication compiler witness retains the return code and raw
  streams when unexpected output violates JSONL, instead of hiding the compiler
  result behind a JSON decoding or non-object error.

- Removed the unguarded ordered-publication image-build recipe. Its test-only
  witness requires a guarded reusable worker with copied sources and accounted
  compiler output; the supported runner remains separate follow-up work.

- Provider artifact generation rejects a contract publication whose exact
  schema or manifest differs from the generation input. Cross-publication calls
  can no longer emit artifacts with misleading input provenance.

- The filesystem WAL writer lease now attempts an explicit unlock when its
  owning guard drops. A retained duplicate descriptor no longer extends a
  successfully released lease and blocks immediate writer takeover. Live-writer
  exclusion and the successor's independent lease remain enforced.

- Native pure executable-package providers now enforce the compiler-owned
  projection artifact, node, path, text, and exact-field bounds. The pure output
  budget remains Core-declared; the anchored route's fixed output ceiling is
  not applied to pure programs. Both independently reproduced checked components
  include these bounds.
- Native pure executable-package providers now require an adapter profile with
  empty `semanticEffects` and a nonempty `budgetObligation` before constructing
  or accepting a no-effects package. Effectful profiles remain unsupported on
  this route. Both checked components include this validation.
- The native pure executable-package lowerer and verifier now validate source
  artifacts before dispatch: the source reference must match Core's coordinate,
  and its canonical value must be a UTF-8 byte string. Rebinding an invalid
  source's digest no longer bypasses these checks. Both checked components
  include this validation.
- The pure executable-package verifier now compares the application
  result projection with the authored Core result and its output contract.
  A digest-bound projection could previously select another field or binding,
  omit a field, or change its output type or budget and still be accepted.
  The independently reproduced checked component includes this check.
- The Ambyte executable-package verifier now refuses pure-v1 Target IR
  that changes Core let bindings, results, input constraints, or basis, or
  introduces extra intents or requirements. Exact package reconstruction alone
  could accept an independently rebound but semantically inconsistent pair.
  The native verifier and checked WASM package carry the same relation check.

- Filesystem writer leases explicitly unlock when their owner leaves scope,
  so a descriptor briefly inherited by a concurrent child process cannot keep
  the departed writer's lease alive and spuriously refuse its successor.

- The observed-session driver refuses an obviously insufficient compiled
  budget before durable setup and explains that observation reads require an
  authored, verified allowance rather than silently increasing the grant.

- Filesystem writer takeover refuses an unreconciled WAL tail before reusing
  an empty epoch's log position, preventing duplicate physical LSNs.

- Observation change discovery preserves intervening writes after values are
  restored, including after reopening. The session driver resolves keys and
  commit evidence together from native provenance instead of repeatedly
  reconstructing WAL history.

- Retained observations bind the anchor's actual occupancy instead of claiming
  that every observed anchor was absent.

- Observation reads now populate the footprint partition mask as well as the
  exact read sets, keeping retained footprint evidence consistent.

- Observed operations reject observations from another writer head even when
  both heads belong to the same worldline.

- Trusted-host operation observations and logical-request bindings now advance a
  derived index from acknowledged WAL appends instead of reconstructing retained
  history on each call. Append errors invalidate the fast path; reconciliation
  still resolves commits that became durable before the caller observed failure.

- Reopening a filesystem WAL through an empty writer epoch no longer consumes an
  unwritten log position. A second reopen followed by append previously left an
  LSN gap and made subsequent recovery fail.

- Generic executable-operation lowering and verification now
  resolve source-local obstruction constructor aliases through the exact
  digest-locked lawpack import before encoding or comparing the package.
  Runtime duplicate outcomes therefore retain the capability-owned obstruction
  coordinate instead of exposing an application-local alias or collapsing it
  into the generic precondition-mismatch class.
- Provider-native installation now applies the same pure structural validation
  used to reconstruct retained invocation evidence before mutating any Echo
  engine index. Empty operation or Target IR coordinates, empty Target IR
  digest domains, and Target IR digests that are not exact lowercase
  `sha256:<64-hex>` values fail with stable typed installation errors, so Echo
  cannot originate receipt or WAL evidence that fresh-host recovery would
  reject. Existing valid tag-2 provider evidence and byte-stable tag-1 legacy
  evidence retain their encoding and recovery behavior.
- Full local verification now enables the declared
  `native_rule_bootstrap,trusted_runtime` feature set when testing or linting
  `provider_contract_admission_tests`, matching the canonical pre-push route.
- Direct GraphQL SDL lowering in `echo-wesley-gen` now binds the exact pinned
  `wesley-core` version into generated Rust artifact-hash provenance, with a
  regression test that refuses dependency/provenance version drift.
- Generated-rule architecture now distinguishes Wesley's current raw
  `RewriteRule` fixture path, Ambyte's fixture-only Target IR bridge, and the
  still-target package-registration corridor. It also records
  `native_rule_bootstrap` as an opt-in Cargo policy boundary rather than an
  access-control seal.
- Generated-rule documentation no longer implies that release footprint
  enforcement is already wired. Wesley and Ambyte packs remain unqualified until
  package emitters and positive and negative `footprint_enforce_release`
  witnesses exist.
- `warp-core` recovered filesystem WAL ACK paths now rebuild the live evidence
  catalog before returning recovered success, live catalog-update failures record
  the last commit where the catalog was actually fresh, and committed evidence
  segments now populate `coverings_by_range` for their exact LSN range. Rebuilt
  evidence catalogs now reject malformed commit/frame evidence before admitting
  `ExactCommittedWal` segments.
- `Cargo.lock` now pins `crossbeam-epoch` to `0.9.20`, clearing
  `RUSTSEC-2026-0204` for the benchmark-only `rayon` dependency path.
- `warp-core` evolving braid logs now reject unchecked incremental mutations:
  `Braid::apply` returns typed lifecycle errors, rejects duplicate member
  weaving and mixed revealed/sealed membership, refuses empty-frontier
  settlement finalization, detects member sequence overflow with checked
  arithmetic, rejects empty collapse witnesses, and exposes folded state through
  read-only accessors instead of public mutable fields. Duplicate checks now use
  a deterministic member index instead of scanning the append-ordered frontier.
- `warp-core` braid-shell digests now bind optional proof-shaped envelopes:
  proof-bearing shells have distinct content identity from proof-less shells,
  mutating proof bytes after assembly is caught by shell validation, and
  `BRAID_SHELL_VERSION` is now `2` for the proof-digest marker shape.
  Shape-only proof envelope admission is limited to replay-trace evidence;
  cryptographic proof kinds require a verifier backend before admission.
- `warp-core` sealed braid members now require caller-supplied blinding material,
  preserve hidden shared source disclosure in settlement shells, mix a
  settlement-local `MemberBlindingSalt` into hidden settlement member
  commitments, reject mixed revealed/sealed shell member sets, and treat sealed
  member authority as part of duplicate-member identity.
- `warp-core` retained braid shell queries now distinguish revealed member
  lookup from sealed member lookup: `has_revealed_member_strand` and
  `BraidShellQuery::revealed_member_strand` only match revealed references,
  while `BraidShellMemberQuery` carries blinding material for sealed matches.
- `warp-core` crate-root braid exports now include `BraidError`, `BraidStatus`,
  and `BraidMemberRef` so external consumers can handle public braid results.
- `warp-core` shared-strand settlement handles now re-enter the live registry
  path before planning or settling, and crate-internal settlement helpers reject
  stale handles that no longer match registered strand state. `CausalPostureState`
  is sealed to Echo's marker types so external crates cannot add typestate
  implementations outside the runtime posture gate.
- `warp-wasm` settlement publication now maps non-`Shared` strand admission
  rejection to the stable `INVALID_STRAND` ABI error code instead of
  collapsing the lawful posture denial into `ENGINE_ERROR`.
- `echo-file-aperture` now normalizes `HostFileSnapshot` material at the
  aperture boundary so caller-forged snapshot metadata or fingerprints cannot
  bind a basis, observation receipt, or materialization verification to bytes
  different from the observed host bytes.
- `scripts/verify-local.sh` stamp storage now resolves the real gitdir via
  `git rev-parse --git-dir`, so pre-commit and pre-push hooks work in linked
  worktrees where `.git` is a file rather than a directory. Stamps are
  per-worktree as a result.
- `docs/spec/SPEC-0009-wasm-abi-v3.md` is now a historical supersession
  signpost to the canonical current WASM ABI specification. The former v3
  export table, wire contract, migration notes, and test checklist remain in
  Git history rather than presenting a second active ABI authority.
- `warp-core` WSC retained-evidence recovery now rejects conflicting duplicate
  retained material digests and reading ids instead of letting recovery or the
  recovered retention index silently overwrite evidence identity collisions.
- `warp-core` WSC causal-history and retained-evidence recovery now rejects
  envelopes whose recorded basis digest does not match the canonical digest of
  recovered records, returning typed `BasisDigestMismatch` obstruction evidence
  instead of admitting stale or forged envelope bindings.
- `echo-cli wal doctor` now inspects a real filesystem WAL root through
  Echo's read-only filesystem WAL doctor instead of reporting a fresh empty
  in-memory store. The command accepts an optional WAL root path, defaults to
  the current directory, and the generated man pages cover the new `wal`
  subcommand.
- `warp-core` witnessed-submission persistence snapshots now fail closed when
  a submission lacks retained canonical envelope material instead of silently
  dropping replayed submissions from the host-persistable image.
- Local pre-push verification now includes the changed-file fingerprint in its
  cache key, skips nested integration-test helper modules instead of inventing
  fake `--test mod` targets, and only emits `<module>::tests` filters for
  source files that declare a real `mod tests`. The hook also preserves the
  `delta_validate` and `trusted_runtime` feature gates required by the
  corresponding `warp-core` integration tests.
- `warp-math` is now explicitly covered by determinism classification plus the
  default global-state and nondeterminism guard scans, while `warp-core/serde`
  forwards the re-exported math serde feature.
- `SchedulerCoordinator::super_tick(...)` now journals ticket-local receipt
  correlation writes instead of checkpointing whole historical correlation
  indexes, preserving failure-atomic rollback while keeping rollback
  bookkeeping proportional to the attempted tick's writes.
- `warp-core` submit-only intake now enforces the same canonical
  `IngressEnvelope` content-address invariant as runtime inbox ingestion, so
  `would_accept(...)` cannot approve malformed ingress ids.
- `warp-core` ticketed runtime ingress now rejects duplicate pending or already
  committed runtime ingress before recording ticketed correlation material, so
  an admission ticket cannot retroactively claim legacy direct inbox work.
- `Determinism Guards` no longer runs `apt-get install ripgrep`; static guard
  scripts now fall back to Perl regex scanning when `rg` is unavailable, so mirror stalls
  cannot hang the determinism gate.
- Stack Witness 0001 fixture observations now require the fixture
  `createBuffer` and `replaceRange("hello")` history to be admitted and
  materialized before `textWindow` can return `QueryBytes("hello")`.
- Stack Witness 0001 `textWindow` observations now fail closed when the bounded
  read budget is smaller than the returned payload and carry a deterministic
  BLAKE3 artifact hash instead of a dummy reading identity.
- Strengthened Echo's Wesley fixture-vector drift lock to cover artifact family,
  schema, version, declared footprints, and generated helper field shapes.
- Corrected Stack Witness 0001 terminology so the current semicolon-kv byte
  strings are fixture vars only, not Wesley's future runtime codec bytes.
- Hardened Stack Witness 0001 fixture integrity by validating fixture vars
  before admission, requiring fixture intents to commit before `textWindow`
  materializes, and rejecting fixture `QueryView` reads for non-default
  worldlines.

### Fixed (PR #326 follow-up)

- Added regression coverage that rejects trailing whitespace in the committed
  `echo-cli --help` golden fixture, and cleaned the existing padded blank line.
- Split generated contract artifact verification into `MetadataVerified` and
  `CompileTimeCertified` postures so weak or metadata-only host policies cannot
  accidentally enable the trusted footprint fast path.
- Strengthened Wesley footprint certificate artifact hashes so they incorporate
  a generated Rust artifact manifest hash and operation argument shape instead
  of only the declared read/write footprint.
- Changed GraphQL SDL operation id generation to fail closed on derived id
  collisions instead of silently incrementing persisted ABI ids.
- Replaced generated query optic variable digests with Echo ABI's
  domain-separated BLAKE3 `query_vars_digest_v1(...)` helper.
- Made built-in observation request helpers fail closed on invalid
  frame/projection pairs instead of silently falling back to `QueryBytes`.
- Restored the CodeRabbit archive path filter and added a hook regression guard
  so frozen `docs/archive/**` files stay out of automated review.
- Split the large `warp-core` optic module test body into `optic/tests.rs` and
  added a hook guard so production optic code is no longer buried under the
  test suite.
- Verified imported witnessed causal suffix bundle digests before admission and
  reject forged retained-shell identities.
- Validated exported witnessed suffix boundary witnesses against the source
  worldline and resolved base/target frontier range.
- Fixed Wesley-generated helper output so helper-only vars and intent error
  types live in a generated namespace instead of colliding with user contract
  types, while preserving top-level helper function re-exports, and added
  no-std smoke coverage for op-bearing generated helpers.
- Fixed contract-hosting docs to describe synchronous `KernelPort` dispatch
  accurately, treat `ObservationRequest` as the read boundary, keep artifact
  identity separate from trust posture, hash canonical submitted intent bytes,
  and require codec/hash metadata for future Continuum artifact interchange.

### Fixed (PR #313 follow-up)

- The adaptive parallel-policy experiment follow-ups so benchmark/report rows
  now describe the plan that actually executed, adaptive planning reuses the
  runtime shard-partitioning path instead of duplicating profiling logic, stale
  adaptive Criterion directories are selected deterministically, malformed
  adaptive benchmark directory names now fail loudly instead of disappearing
  from baked reports, conflicting truthful adaptive rows are rejected before
  export, and the experimental selector seam stays out of the public
  `warp-core` kernel surface while the benchmark-facing adaptive routing
  entrypoints remain concrete and deterministic.

### Fixed (PR #312 follow-up)

- The docs-surface reduction follow-ups so the collision tour no longer points
  at a deleted guide route, the architecture outline uses implementation-backed
  deterministic wording for the scene boundary, task-DAG tooling/docs use the
  new `tasks-dag-source.md` name consistently, and the backlog now tracks
  broader docs-validation cleanup beyond Markdown-only checks, including
  recursive `docs/public/**/*.html` coverage.

### Fixed (PR #308 follow-up)

- The PR workflow hardening follow-ups so `pr-preflight` skips deleted
  file-targeted inputs, `pr-threads reply` can target an explicit PR context
  instead of assuming the checkout repo, review-thread batch resolution reports
  partial progress before failure, GitHub auth-error detection avoids generic
  `author`-style false positives, and the workflow docs point at the tracked
  `docs/archive/AGENTS.md` path.

### Fixed (PR #306 follow-up)

- The Phase 8 runtime-schema/tooling follow-ups so workspace Prettier usage is
  declared and lockfile-pinned, runtime schema validation now fails clearly
  when `node` is unavailable, dependency DAG generation uses
  `docs/archive/tasks/TASKS-DAG.md` as the default task source with UTC-stable
  fallback labels, and the tracked Rust Analyzer workspace target dir is
  repo-local and cross-platform.
- Shared Phase 8 type extraction so `WorldlineId` is actually opaque like
  `HeadId`, `echo-wasm-abi` forwards `std`/`serde` into `echo-runtime-schema`
  explicitly, `echo-wasm-abi --no-default-features` avoids a stray `std`
  dependency, and positive-only scheduler/inbox schema inputs are represented
  explicitly as `PositiveInt`.
- Late Phase 8 review follow-ups so contributor docs use portable workspace
  links, the runtime-schema README matches the default `serde` contract, the
  schema audit/inventory docs reflect the typed-id migration, and
  dependency-DAG docs use the correct GitHub workflow wording.
- Final Phase 8 review follow-ups so shared logical counters enforce their
  checked-arithmetic boundary, runtime-schema validation runs through the
  pinned `pnpm schema:runtime:check` entrypoint, worldline-id/schema
  nullability docs match the frozen 32-byte and scheduler-state contracts, and
  backlog follow-up tasks now require `cargo xtask` as the maintenance surface.

### Fixed (PR #304 follow-up)

- **Fixed** the session WebSocket gateway TLS stack to use the Rustls ring
  provider instead of AWS-LC, clearing the current `cargo audit` and
  `cargo-deny` blockers without weakening TLS coverage.
- **Fixed** hook timing instrumentation to cache its clock source, serialize CSV
  header creation, and runtime-test the sequential and parallel pre-push hooks
  instead of only checking them statically.
- **Fixed** ABI/runtime metadata surfaces so dormant heads are representable,
  playback cursor tick/state invariants stay encapsulated, and typed logical
  counter helpers have direct boundary coverage.
- **Fixed** the browser adapter to reuse the canonical committed-tick helper and
  preserve large logical tick values end-to-end instead of clamping them.
- **Fixed** final PR review follow-ups so browser-only large-tick DTOs no
  longer hand-edit generated protocol artifacts, forked provenance retains
  checkpoint state at the copied tip, `verify-local` records failing lane
  timings even when helpers `exit`, and the session gateway tolerates an
  already-installed Rustls crypto provider.
- **Fixed** final replay/tooling follow-ups so checkpoints are validated before
  storage, suffix replay rebuilds metadata without a second provenance scan,
  hook timing reaps stale CSV locks, `pr-status` propagates paginated parse
  failures, and mixed timing logs prefer current run records over legacy rows.
- **Fixed** final Rabbit review follow-ups so checkpoint fixtures carry honest
  replay metadata, playback rejects non-canonical tick-zero materializations,
  observation/spec docs spell out deterministic U0 hashes, and verifier timing
  appends stay serialized without hiding helper failures.

### feat(warp-core): complete Phase 7 full-state replay

- **Changed** playback, replay, snapshot, and fork materialization now rebuild
  full `WorldlineState` instead of a warp-local store-only approximation.
- **Added** checkpoint-backed playback and provenance replay so historical
  materialization can restore from validated full-state checkpoints as an
  acceleration path before replaying the remaining suffix from authoritative
  provenance.
- **Changed** replay, observation, and ABI metadata now carry typed
  `WorldlineTick` / `GlobalTick` coordinates consistently across the public
  Phase 7 boundary.

### feat(tooling): harden the post-Phase-5 dev loop

- **Changed** local verification success stamps now key off the actual checked
  tree instead of `HEAD`, so commit-only churn can reuse the same clean proof
  across manual and hook-triggered runs without ignoring unstaged or untracked
  changes.
- **Added** per-lane and per-run timing records under
  `.git/verify-local/timing.jsonl`, keeping local timing artifacts off the
  tracked repo while making verifier cost visible.
- **Added** `scripts/pr-status.sh` plus `make pr-status` as a one-shot GitHub
  summary for PR number, head SHA, unresolved thread count, review decision,
  merge state, and grouped checks.
- **Fixed** `cargo nextest` targeted verification now respects crate target
  shape instead of hardcoding `--lib --tests`, which keeps bin-only crates from
  tripping the local fast path.
- **Changed** the full local tooling lane now runs all hook regression scripts
  under `tests/hooks/test_*.sh` instead of one hardcoded verifier test.

### feat(tooling): split local verification into parallel lanes

- **Changed** the local full verifier now runs as curated parallel lanes with
  isolated `CARGO_TARGET_DIR`s for clippy, tests, rustdoc, and guard checks,
  which cuts local wall-clock time by avoiding one giant serialized cargo
  invocation.
- **Changed** staged and reduced local Rust checks now use a narrower fast-path
  target surface, keeping the heaviest all-target clippy drag in CI instead of
  every local iteration loop.
- **Changed** full local verification is now scope-aware: tooling-only full
  changes stay tooling-local, while critical Rust changes run local smoke lanes
  and defer exhaustive proof to CI.
- **Changed** local `warp-core` smoke selection is now file-family aware:
  default source edits stay on `--lib`, runtime/inbox files pull `inbox`,
  playback files pull playback-smoke tests, and PRNG edits pull the golden
  regression.
- **Changed** local `warp-wasm` and `echo-wasm-abi` smoke selection is now
  file-family aware too: `warp-wasm/src/lib.rs` stays on plain lib smoke,
  `warp_kernel.rs` pulls the engine-enabled lane, canonical ABI work pulls only
  canonical/floating-point vectors, and non-Rust crate docs no longer wake Rust
  lanes at all.
- **Added** `make verify-ultra-fast` as the shortest local edit-loop lane:
  changed Rust crates get `cargo check`, critical runtime surfaces still pull
  targeted smoke tests, tooling-only changes stay on a syntax/smoke path, and
  clippy/rustdoc/guard scans stay on heavier local paths and CI.
- **Added** `make verify-full-sequential` as an explicit fallback when the lane
  runner itself needs debugging.
- **Fixed** ultra-fast tooling smoke now detects actual shell tooling files by
  extension or shebang, so extensionless hook entrypoints stay covered while
  non-shell files like hook docs or timing logs do not false-fail under
  `bash -n`.

### feat(warp-core): close Phase 4 and pivot reads to observe

- **Added** ADR-0011 documenting the explicit observation contract with
  worldline, coordinate, frame, and projection semantics.
- **Changed** Phase 4 provenance/BTR work is now the documented substrate
  baseline: provenance is entry-based, parent refs are stored explicitly, and
  the standalone `ProvenanceService` owns authoritative worldline history.
- **Added** `ObservationService::observe(...)` as the canonical internal read
  path with explicit worldline, coordinate, frame, and projection semantics.
- **Added** deterministic observation artifacts and error mapping:
  `INVALID_WORLDLINE`, `INVALID_TICK`, `UNSUPPORTED_FRAME_PROJECTION`,
  `UNSUPPORTED_QUERY`, and `OBSERVATION_UNAVAILABLE`.
- **Changed** `WarpKernel` and the WASM ABI now expose `observe(...)`, while
  `get_head`, `snapshot_at`, and `drain_view_ops` are thin one-phase adapters
  over the observation contract. `execute_query(...)` currently lowers through
  observation semantics and returns deterministic `UNSUPPORTED_QUERY` until full
  query support is implemented.
- **Changed** `drain_view_ops()` is now legacy adapter/debug behavior only: it
  reads recorded truth through `observe(...)` and tracks only adapter-local
  drain state instead of mutating runtime-owned materialization state.
- **Changed** `ttd-browser` migrated to the entry-based provenance API after
  the Phase 4 hard cut removed the old provenance convenience methods.

### docs(post-phase5): sync roadmap truth after the merge

- **Changed** during the post-Phase-5 closeout, the ADR-0008 / ADR-0009
  implementation plan was updated to mark Phases 0-5 implemented and record
  Phase 5 as shipped.
- **Changed** ADR-0010 is now accepted, aligning the observational/admin split
  with the implemented observation contract rather than leaving it in a
  hypothetical state.
- **Added** `docs/march-16.plan.md` as the post-merge execution bridge for
  dev-loop hardening, Phase 6 adapter deletion, explicit tick types, and the
  later replay / transport horizons.

### fix(warp-core): close final Phase 3 PR review threads

- **Fixed** `Engine::commit_with_state()` now restores both the engine-owned
  runtime metadata and the borrowed `WorldlineState` even if rule execution
  unwinds, and duplicate admitted ingress is deduplicated by `ingress_id`
  before command enqueue.
- **Fixed** the canonical pre-commit hook now routes staged crate verification
  through `scripts/verify-local.sh pre-commit`, which uses index-scoped changed
  files plus an index-tree stamp instead of branch-`HEAD` reuse.
- **Clarified** cumulative `unpause(PlaybackMode::Paused)` notes now describe
  the shipped deterministic all-build failure instead of mixing final behavior
  with the earlier debug-only guard.

### fix(tooling): reduce duplicate local and feature-branch verification

- **Changed** `scripts/hooks/pre-commit` and `scripts/hooks/pre-push` now
  delegate to the canonical `.githooks/` implementations instead of enforcing a
  stale parallel local policy.
- **Added** `scripts/verify-local.sh` plus `make verify-fast`,
  `make verify-pr`, and `make verify-full` so local verification can scale with
  the change set and reuse a same-`HEAD` success stamp.
- **Changed** the canonical pre-push hook now classifies docs-only, reduced,
  and critical verification paths, escalating to a determinism/tooling-focused
  local gate only for determinism-critical, CI, hook, and build-system changes.
- **Fixed** manual `make verify-full` runs and the canonical pre-push full gate
  now share the same success stamp, so an explicit clean full pass suppresses
  the identical hook rerun for the same `HEAD`.
- **Changed** the curated local full test lane now runs library and integration
  targets only for the small non-core confidence crates, cutting doc-test-only
  churn while the script reports total elapsed time on completion or failure.
- **Changed** the main CI workflow no longer runs on `push` for `feat/**`
  branches, leaving `pull_request` as the authoritative branch-validation lane
  while `main` retains push-time protection.
- **Changed** the CI `Tests` gate now fans in from parallel `workspace sans
warp-core` and `warp-core` shards, preserving the required `Tests` status
  while cutting PR wall-clock time spent waiting on one serialized workspace job.
- **Changed** the `warp-core` CI shard now uses `cargo nextest` for the main
  test inventory and keeps `cargo test --doc` as a separate step so the heavy
  crate runs faster without dropping its doctest coverage.

### fix(warp-core): resolve final Phase 3 review invariants

- **Fixed** `Engine` now caches canonical `cmd/*` rule order at registration
  time instead of rebuilding and sorting that list for every admitted ingress
  envelope.
- **Fixed** `WorldlineRegistry::register(...)` now preserves the restored
  frontier tick implied by `WorldlineState.tick_history` instead of rewinding
  restored worldlines to tick 0.
- **Fixed** `WorldlineState` root validation is now fallible and explicit:
  callers must supply or derive the unique root instance with a backing store,
  and the old fabricated fallback root is gone.
- **Fixed** `WarpKernel::with_engine(...)` now returns a typed
  `KernelInitError` for non-fresh or invalid caller-supplied engine state
  instead of panicking through the WASM host boundary.
- **Clarified** ADR-0008 and the Phase 3 implementation plan now describe
  duplicate suppression as per-resolved-head, use full `head_key` values for
  per-head APIs, and keep `WorldlineRuntime` pseudocode encapsulated.

### fix(warp-core): resolve late Phase 3 PR follow-ups

- **Fixed** `WorldlineRuntime` no longer exposes raw public registries that can
  desynchronize the default-writer / named-inbox route tables; named inbox
  lookup is now allocation-free on the live ingress path.
- **Fixed** `SchedulerCoordinator::super_tick()` now preflights
  `global_tick`/`frontier_tick` overflow before draining inboxes or mutating
  worldline state.
- **Fixed** runtime ingress event materialization is now folded back into the
  recorded tick patch boundary, so replaying `initial_state + tick_history`
  matches the committed post-state.
- **Fixed** `WarpKernel::with_engine(...)` now rejects non-fresh engines
  instead of silently dropping runtime history that it cannot preserve.

### fix(warp-core): close remaining Phase 3 PR review threads

- **Fixed** duplicate worldline registration now surfaces as a typed
  `RuntimeError::DuplicateWorldline` at the runtime boundary instead of being
  silently ignored at the call site.
- **Fixed** golden-vector and proptest determinism harnesses now pin
  `EngineBuilder` to a single worker so hashes do not inherit ambient
  `ECHO_WORKERS` or host core-count entropy.
- **Fixed** GV-004 now pins both engines to the expected `state_root`,
  `patch_digest`, and `commit_hash` artifacts rather than checking only one run
  against constants and the second run for self-consistency.
- **Clarified** hook/docs governance: `.githooks/` installed via `make hooks`
  is canonical, `scripts/hooks/` are legacy shims, ADR-0008 now states seek is
  observational-only, and the ADR exceptions ledger no longer uses a sentinel
  pseudo-entry.

### fix(warp-core): harden Phase 3 runtime review follow-ups

- **Fixed** `HeadId` is now opaque with internal range bounds, so public callers
  cannot fabricate arbitrary head identities while `heads_for_worldline()` still
  keeps its `BTreeMap` range-query fast path.
- **Fixed** `WriterHead` now derives pause state from `mode`, and
  `unpause(PlaybackMode::Paused)` now fails deterministically in all builds
  instead of only under `debug_assert!`.
- **Fixed** `PlaybackHeadRegistry` and `WorldlineRegistry` no longer expose raw
  public mutable access to stored heads/frontiers; runtime code uses targeted
  internal inbox/frontier mutation instead.
- **Fixed** `IngressEnvelope` fields are now private and `HeadInbox::ingest()`
  enforces the canonical content hash in release builds too, closing the
  debug-only invariant hole.
- **Fixed** `SchedulerCoordinator::peek_order()` now derives runnable order from
  the head registry instead of trusting cached state, and tick counters now fail
  deterministically on overflow.
- **Fixed** INV-002 now asserts exact head-key equality against the canonical
  expected order, not just length plus pairwise zip checks.
- **Fixed** the ADR implementation plan now shows private-field pseudocode for
  worldline frontiers and the stronger verification matrix, including the
  rustdoc warnings gate (`RUSTDOCFLAGS="-D warnings" cargo doc ... --no-deps`).

### fix(warp-core): address CodeRabbit round-3 PR feedback

- **Fixed** `WriterHead.key` is now private with a `key()` getter, preventing
  mutation via `PlaybackHeadRegistry::get_mut()` which would break the BTreeMap
  key invariant.
- **Fixed** INV-002 proptest now verifies exact key identity (sorted+deduped
  input vs output), catching bugs where rebuild substitutes one key for another.
- **Fixed** plan doc pseudocode updated to reflect private fields with getters
  (`WriterHead`, `WorldlineFrontier`) and correct constructor name
  (`IngressEnvelope::local_intent`).

### fix(warp-core): address CodeRabbit round-2 PR feedback

- **Fixed** `WriterHead.mode` is now private with a `mode()` getter, preventing
  the `mode`/`paused` pair from diverging via direct field assignment.
- **Fixed** `SchedulerCoordinator::super_tick()` now uses canonical runnable
  order derived from the head registry via `peek_order()` instead of trusting
  stale runnable-cache state.
- **Fixed** `HeadInbox::set_policy()` now revalidates pending envelopes against
  the new policy, evicting any that no longer pass.
- **Fixed** `HeadInbox::admit()` now uses `mem::take` + `into_values()` instead
  of `clone()` + `clear()` for zero-copy admission in `AcceptAll`/`KindFilter`.
- **Fixed** `HeadInbox::ingest()` added envelope hash invariant checks; later
  hardening enforces the canonical `ingress_id`/payload-hash match in release
  builds as well.
- **Fixed** `WorldlineState.warp_state` is now `pub(crate)` with a `warp_state()`
  getter, and `WorldlineFrontier` fields are `pub(crate)` with public getters.
- **Fixed** INV-002 proptest now verifies set preservation (length check) in
  addition to canonical ordering.
- **Fixed** removed `redundant_clone` clippy suppression from `head.rs` and
  `coordinator.rs` test modules.
- **Fixed** ADR exceptions ledger sentinel row no longer mimics an active entry.
- **Fixed** verification matrix in implementation plan now matches the
  hook-enforced gate used in that phase.

### fix(warp-core): self-review fixes for Phases 0–3

- **Fixed** `HeadInbox::ingest()` now rejects non-matching envelopes at ingest
  time under `KindFilter` policy, preventing unbounded memory growth.
- **Fixed** GV-003 golden vector now covers all 6 fork entries (ticks 0..=5),
  closing a gap where the fork-tick itself was never verified.
- **Added** INV-002 proptest for canonical head ordering (shuffled insertion
  always produces canonical `(worldline_id, head_id)` order).
- **Added** duplicate-tick detection to INV-001 (append at existing tick fails).
- **Fixed** `heads_for_worldline()` now uses BTreeMap range queries (O(log n + k)
  instead of O(n) full scan).
- **Fixed** `unpause()` initially added a debug-only guard for `Paused`; later
  hardening made the failure deterministic in all build configurations.
- **Fixed** pre-commit hook now passes `--workspace` to clippy.
- **Improved** documentation: multi-writer frontier semantics, `global_tick`
  behavior on empty SuperTicks, `compute_ingress_id` length-prefix safety,
  `InboxAddress` as human-readable alias.

### feat(warp-core): Phase 3 deterministic ingress and per-head inboxes

- **Added** `IntentKind` — stable, content-addressed intent kind identifier
  using domain-separated BLAKE3 (`"intent-kind:" || label`).
- **Added** `IngressEnvelope` — unified, content-addressed ingress model
  with deterministic routing and idempotent deduplication.
- **Added** `IngressTarget` — routing discriminant: `DefaultWriter`,
  `InboxAddress`, or `ExactHead` (control/debug only).
- **Added** `IngressPayload` — payload enum starting with `LocalIntent`,
  extensible for cross-worldline messages (Phase 10) and imports (Phase 11).
- **Added** `HeadInbox` — per-head inbox with `BTreeMap`-keyed pending
  envelopes for deterministic admission order.
- **Added** `InboxPolicy` — admission control: `AcceptAll`, `KindFilter`,
  or `Budgeted { max_per_tick }`.

### feat(warp-core): Phase 2 SchedulerCoordinator for ADR-0008

- **Added** `SchedulerCoordinator` — serial canonical scheduling loop that
  iterates runnable writer heads in `(worldline_id, head_id)` order and
  advances each worldline's frontier tick.
- **Added** `WorldlineRuntime` — top-level runtime struct bundling worldline
  registry, head registry, runnable set, and global tick.
- **Added** `StepRecord` — output record documenting which heads were stepped
  and in what order during a SuperTick.

### feat(warp-core): Phase 1 runtime primitives for ADR-0008

- **Added** `HeadId`, `WriterHeadKey`, `WriterHead` — first-class head types
  for worldline-aware scheduling. Heads are control objects (identity, mode,
  paused state), not private mutable stores.
- **Added** `PlaybackHeadRegistry` — `BTreeMap`-backed registry providing
  canonical `(worldline_id, head_id)` iteration order.
- **Added** `RunnableWriterSet` — ordered live index of non-paused writer heads.
- **Added** `WorldlineState` — broad wrapper around `WarpState` preventing API
  calcification around `GraphStore`.
- **Added** `WorldlineFrontier` — the single mutable frontier state per
  worldline, owning `WorldlineState` and `frontier_tick`.
- **Added** `WorldlineRegistry` — `BTreeMap`-backed registry of worldline
  frontiers with deterministic iteration.
- **Added** `make_head_id()` — domain-separated BLAKE3 identifier factory
  (`"head:" || label`).

### test(warp-core): Phase 0 invariant harness for ADR-0008/0009

- **Added** golden vector suite (`golden_vectors_phase0.rs`) pinning commit
  determinism, provenance replay integrity, fork reproducibility, and
  idempotent ingress hashes before the worldline runtime refactor.
- **Added** invariant test suite (`invariant_property_tests.rs`) enforcing
  monotonic worldline ticks, idempotent ingress, cross-worldline isolation,
  commit determinism, and provenance immutability; INV-001/002/003/005 use
  `proptest`, while INV-004/006 are fixed regression tests.
- **Added** ADR exceptions ledger (`docs/adr/adr-exceptions.md`) — operational
  from Phase 0 onward, every intentional model violation must be logged with
  owner and expiry.
- **Added** ADR-0010: Observational Seek, Explicit Snapshots, and
  Administrative Rewind — companion ADR clarifying the seek/rewind split
  under the one-frontier-state-per-worldline design.
- **Added** implementation plan for ADR-0008 and ADR-0009
  (`docs/plans/adr-0008-and-0009.md`) — 14-phase roadmap with verification
  matrix and exit criteria.
- **Added** git hooks (`scripts/hooks/pre-commit`, `scripts/hooks/pre-push`)
  for lint and test gating.

### docs(adr): ADR-0009 Inter-Worldline Communication

- **Added** ADR-0009: Inter-Worldline Communication, Frontier Transport, and
  Conflict Policy — formalizes message-passing-only communication between
  worldlines, frontier-relative patches, suffix transport as the replication
  primitive, four-dimensional footprint interference, explicit conflict
  surfacing over silent LWW, and the state-vs-history convergence separation.

### docs(adr): ADR-0008 Worldline Runtime Model

- **Added** ADR-0008: Worldline Runtime Model — formalizes writer/reader heads,
  SuperTick scheduling contract, three-domain boundaries (Echo Core, App, Janus),
  per-head seek/jump semantics, and the 8-step normative refactor plan.

### feat(warp-core): Wire up TTD domain logic from ttd-spec branch

- **Exported** `compute_tick_commit_hash_v2`, `compute_op_emission_index_digest`,
  and `OpEmissionEntry` from `warp-core` public API (previously `dead_code`).
- **Wired** `LocalProvenanceStore::append_with_writes()` to actually store
  atom writes instead of discarding them.
- **Added** `LocalProvenanceStore::atom_writes(w, tick)` — query atom writes
  for a specific tick (TTD "Show Me Why" provenance).
- **Added** `LocalProvenanceStore::atom_history(w, atom)` — causal cone walk
  using `out_slots` (Paper III `Out(μ)`) to filter ticks that wrote to
  the atom, with early termination at creation. O(history) scan, no reverse index.
- **Fixed** `LocalProvenanceStore::fork()` to copy `atom_writes` alongside
  patches, expected hashes, and outputs.
- **Added** 12 tests covering atom write storage, queries, filtering, fork,
  causal-cone walk, skip behavior, early termination, within-tick ordering,
  and `SlotId::Node(atom)` provenance path.

### test(echo-dind-harness): Golden-vector coverage for TTD digest surface

- **Added** `digest_golden_vectors.rs` — DIND-level golden-hash tests that
  exercise `compute_emissions_digest`, `compute_op_emission_index_digest`,
  and `compute_tick_commit_hash_v2` through warp-core's crate-root re-exports.
- **Pinned** 3 golden vectors: individual emission/op-emission-index digests
  plus a full hash chain (emissions → op-index → tick-commit). Any wire format
  drift in the public digest surface is now caught outside module-local tests.

### fix(warp-core): Preserve within-tick write order in atom_history

- **Fixed** `atom_history()` within-tick write ordering: the backward tick
  walk collected per-tick writes in forward order, so the final `reverse()`
  flipped within-tick execution sequence. Iterate `tick_writes.iter().rev()`
  so the global reverse restores original order.
- **Fixed** creation truncation: if a single tick had `[create, mutate]` for
  the same atom, forward iteration hit `is_create()` first and returned early,
  losing the subsequent mutation.
- **Updated** `fork()` rustdoc to mention `atom_writes` in the copied fields.
- **Documented** `append_with_writes()` invariant: atom writes must reference
  atoms declared in `patch.out_slots` for `atom_history()` visibility.

### fix: Ban-globals regex for macro patterns

- **Fixed** `scripts/ban-globals.sh`: the `\bthread_local!\b` and
  `\blazy_static!\b` patterns never matched because `!` is not a word
  character in ripgrep regex, making the trailing `\b` impossible. Use
  escaped `\!` without trailing `\b`.
- **Added** `.ban-globals-allowlist` to exempt `warp-wasm/src/lib.rs`
  (WASM boundary legitimately needs module-scoped `thread_local` +
  `install_kernel`).

### fix(wasm): Address PR review feedback

- **Fixed** `init()` now returns real 32-byte `state_root` and
  `commit_id` hashes from the freshly constructed kernel instead of
  empty vecs.
- **Fixed** `WarpKernel::with_engine()` auto-registers `sys/ack_pending`
  if absent, silently ignoring duplicates. Prevents `ENGINE_ERROR` on
  first dispatched intent when callers forget to register it.
- **Removed** unnecessary `#[allow(dead_code)]` on public
  `WarpKernel::with_engine()` method.
- **Removed** redundant explicit type annotation on `get_registry_info()`.
- **Fixed** broken `RegistryInfo` rustdoc link after import removal.

### fix: Resolve pre-existing clippy warnings across workspace

- **Fixed** `warp-core`: cfg-gate footprint enforcement internals (`FootprintGuard`,
  `OpTargets`, `op_write_targets`, etc.) so they compile out cleanly under
  `unsafe_graph` without dead-code warnings.
- **Fixed** `warp-core`: add `#[allow(unused_mut)]` on cfg-conditional mutation
  in `engine_impl.rs`.
- **Fixed** `echo-wasm-bindings`: restructure `TtdController` WASM bindings to
  use per-method `wasm_bindgen` with `JsValue`/`JsError` wrappers instead of
  blanket `wasm_bindgen` on the impl block (fixes trait bound errors under
  `--all-features`).
- **Fixed** `echo-scene-codec`: add clippy allow attributes to test module for
  `expect_used`, `unwrap_used`, and `float_cmp`.
- **Fixed** `warp-core` tests: move enforcement-only imports into cfg-gated
  `mod enforcement` in `parallel_footprints.rs`.

### fix(wasm): Validate intent envelopes, enforce envelope construction, add trait defaults

- **Fixed** `dispatch_intent` now validates the EINT envelope before passing
  bytes to the engine, returning `INVALID_INTENT` (code 2) for malformed
  envelopes instead of forwarding garbage.
- **Added** `Display` impl for `EnvelopeError` (no_std compatible).
- **Changed** `OkEnvelope` and `ErrEnvelope` fields to private with `::new()`
  constructors, enforcing correct `ok` field values at compile time.
- **Added** default implementations for `KernelPort::execute_query` and
  `KernelPort::render_snapshot` returning `NOT_SUPPORTED`, making future
  trait evolution non-breaking.
- **Updated** SPEC-0009 error code 2 description and versioning notes.

### feat(wasm): Ship reusable app-kernel WASM boundary with real exports (ECO-001)

- **Added** `KernelPort` trait to `echo-wasm-abi` — app-agnostic byte-level
  boundary contract for WASM host adapters. Includes ABI response DTOs
  (`DispatchResponse`, `StepResponse`, `HeadInfo`, `DrainResponse`,
  `RegistryInfo`), error codes, and CBOR wire envelope types.
- **Added** `WarpKernel` to `warp-wasm` (behind `engine` feature) — wraps
  `warp-core::Engine` implementing `KernelPort`. Registers `sys/ack_pending`
  system rule, provides deterministic tick execution.
- **Replaced** all placeholder WASM exports with real implementations:
  `dispatch_intent`, `step`, `drain_view_ops`, `get_head`, `snapshot_at`,
  `get_registry_info`, and handshake metadata getters now return live data.
- **Added** `init()` export for kernel initialization; calling exports before
  init returns structured error (no panics).
- **Added** CBOR success/error envelope protocol (`{ ok: true/false, ... }`)
  for all `Uint8Array` returns.
- **Added** `install_kernel()` public API for app-agnostic kernel injection.
- **Added** SPEC-0009 documenting ABI v1 contract, wire encoding, error
  codes, versioning strategy, and migration notes.
- **Added** 14 conformance tests covering dispatch, step, drain, snapshot,
  determinism, error paths, and handshake metadata.
- `execute_query` and `render_snapshot` honestly report `NOT_SUPPORTED`
  (error code 5) until the engine query dispatcher lands.

### Refactor: Retire BOAW/JITOS/Continuum codenames

- **Renamed** `warp_core::boaw` module to `warp_core::parallel` — all import
  paths, re-exports, and doc comments updated.
- **Renamed** 14 `boaw_*` integration test files to `parallel_*`, updated test
  harness types (`BoawScenario` → `ParallelScenario`, `BoawTestHarness` →
  `ParallelTestHarness`, etc.) and string literals.
- **Renamed** `boaw_baseline` benchmark to `parallel_baseline`, updated
  `warp-benches/Cargo.toml` target.
- **Annotated** 5 ADR files with deprecation notice (filenames preserved as
  historical records).
- **Updated** book/LaTeX sections, specs, guides, and source comments to
  replace BOAW references with `parallel`.
- **Replaced** "Echo/JITOS" → "Echo" in `echo-wasm-bindings`, `echo-wasm-abi`,
  and `spec-000-rewrite` crate metadata and READMEs.
- **Replaced** "JITOS Engineering Standard" → "Echo Engineering Standard" in
  `METHODOLOGY.md`.
- **Replaced** "Echo / Continuum" → "Echo" in ADR-0007.

### Chore: Archive ~90 stale docs, restructure docs-index

- **Archived** 6 entire directories to `docs/archive/`: `notes/`, `plans/`,
  `tasks/`, `rfc/`, `memorials/`, `jitos/` (session artifacts, completed work).
- **Archived** `docs/study/` (51 files: LaTeX papers, build artifacts, tour
  materials) to `docs/archive/study/`.
- **Archived** 4 completed DIND mission docs from `docs/determinism/` and the
  superseded `ECHO_ROADMAP.md` from `docs/ROADMAP/`.
- **Archived** 18 stale loose docs from `docs/` root: `AGENTS.md`,
  `ISSUES_MATRIX.md`, `code-map.md`, `phase1-plan.md`,
  `roadmap-mwmr-mini-epic.md`, `branch-merge-playbook.md`,
  `testing-and-replay-plan.md`, `runtime-diagnostics-plan.md`,
  `telemetry-graph-replay.md`, `warp-demo-roadmap.md`,
  `warp-runtime-architecture.md`, `capability-ownership-matrix.md`,
  `ROLLBACK_TTD.md`, `aion-papers-bridge.md`, `rust-rhai-ts-division.md`,
  `hash-graph.md`, `two-lane-abi.md`, `diagrams.md`.
- **Archived** dead redirect `guide/collision-tour.md` (both targets missing).
- **Rewrote** `docs/meta/docs-index.md`: curated golden-path index with clear
  separation of implemented specs, vision specs (unimplemented), ADRs, and
  archive. Removed broken links and stale entries.

### Docs: Fix violations found during docs sweep

- **Fixed** `CONTRIBUTING.md`: Rust version 1.71.1 → 1.90.0, `AGENTS.md` path
  to `docs/AGENTS.md`, `reference/typescript/` → `packages/` and `apps/`,
  commit message guidance aligned with conventional commits.
- **Fixed** `.devcontainer/post-create.sh`: reads toolchain version from
  `rust-toolchain.toml` instead of hardcoding 1.71.1, removed stale
  `rmg-core` crate reference.
- **Fixed** `warp-wasm/README.md`: corrected dependency claim from `warp-core`
  to `echo-wasm-abi` + `echo-registry-api`.
- **Fixed** `echo-session-proto/README.md`: removed broken `docs/tex/` paths,
  pointed to `docs/js-cbor-mapping.md` and book sections instead.
- **Fixed** `ttd-browser/README.md`: removed broken `docs/plans/ttd-app.md`
  reference and nonexistent `ttd-controller` crate mention.
- **Fixed** `NOTICE`: copyright year 2025 → 2025–2026, SPDX identifier aligned
  to `LicenseRef-MIND-UCAL-1.0`.
- **Fixed** ROADMAP priority mismatch: 5 milestone READMEs aligned from P2 → P3
  to match the parent index. Proof Core status downgraded from "Verified" to
  "In Progress" (Docs Polish feature still incomplete).
- **Fixed** `guide/cargo-features.md`: removed nonexistent `spec-000-rewrite`
  crate section.
- **Fixed** `guide/course/glossary.md`: corrected `ViolationKind` variant
  `AdjacencyViolation` → `OpWarpUnknown` with full variant names.
- **Fixed** `BENCHMARK_GUIDE.md`: updated "CI Integration (Future)" section to
  reflect existing G3 perf gate.
- **Fixed** `echo-session-client` and `echo-session-service` Cargo.toml
  descriptions: removed stale "(skeleton)" qualifier.

### Fix: Task list guard CI failure

- **Fixed** `scripts/check_task_lists.sh`: accept file arguments for testability;
  fall back to built-in `FILES` array when none are given.
- **Fixed** `scripts/tests/check_task_lists_test.sh`: updated tests to pass file
  arguments to the checker and match current output messages. Tests were broken
  after the `FILES` array was emptied when task lists were archived.

### Chore: Clean up root directory

- **Removed** stale root-level ADR duplicates (`ADR-0003` through `ADR-0006`);
  canonical copies already exist in `docs/adr/`.
- **Removed** completed one-shot plan `MERGE_TTD_BRANCH_PLAN.md`.
- **Moved** determinism docs (`DETERMINISM-AUDIT.md`, `DIND-MISSION*.md`) to
  `docs/determinism/`.
- **Moved** task trackers (`TASKS.md`, `TASKS-DAG.md`, `WASM-TASKS.md`) to
  `docs/tasks/`.
- **Moved** `ECHO_ROADMAP.md` to `docs/ROADMAP/`, `COMING_SOON.md` to
  `docs/plans/`, `AGENTS.md` to `docs/`.
- **Deleted** untracked junk files (`paper-7eee.log`, `dind-report.json`,
  `.DS_Store`).
- **Archived** 14 superseded/completed docs: redirect stubs removed,
  canonical content already in `docs/archive/`. Updated cross-references
  in `docs-index.md`, `code-map.md`, `DETERMINISTIC_MATH.md`, and
  `warp-geom/README.md`.
- **Added** `docs/archive/README.md` defining archive policy.

### CI: G3 perf regression gate (#280)

- **CI:** G3 perf regression gate now compares criterion benchmark output
  against a git-tracked `perf-baseline.json` and fails if any benchmark
  regresses beyond 15% (configurable via `--threshold`). Structured
  `perf-report.json` artifact uploaded alongside raw `perf.log`.
- **CI:** New `perf-baseline-update.yml` workflow auto-generates baseline
  update PRs on main pushes that touch Rust sources.
- **Scripts:** Added `check_perf_regression.cjs` (gate comparison) and
  `generate_perf_baseline.cjs` (baseline generation from bencher output).

### Docs: Allowlist governance (#287)

- **Policy:** Added "Determinism Allowlist Governance" section to
  `docs/RELEASE_POLICY.md` documenting acceptable exemption criteria,
  approval requirements, and audit cadence for `.ban-nondeterminism-allowlist`.
- **Scripts:** Added cross-reference from `ban-nondeterminism.sh` header to
  the governance policy.

### Docs Polish (#41)

- **License:** Renamed SPDX identifier `MIND-UCAL-1.0` →
  `LicenseRef-MIND-UCAL-1.0` across 328 files to comply with SPDX
  Appendix IV (custom identifiers must use `LicenseRef-` prefix).
  Updated `ensure_spdx.sh` tooling and pre-commit hook accordingly.
- **Fix:** Fixed radix sort scope pair index inversion in `scheduler.rs`
  `bucket16()`. LSD passes were processing scope bytes MSB-first instead of
  LSB-first, causing the radix-sort path (n > 1024) to produce a different
  ordering than the comparison-sort path (n ≤ 1024). Added 3 property tests:
  `proptest_drain_matches_btreemap_reference` (fuzzes both sort paths),
  `proptest_insertion_order_independence`, and `threshold_boundary_determinism`.
- **Spec:** Replaced "Theorem A" in `spec-mwmr-concurrency.md` with the
  formal name from Paper II: "Skeleton-plane Tick Confluence theorem (§6,
  Thm. 6.1)".
- **Spec:** Changed `<i>Alea iacta est</i>` to semantic HTML in
  `memorials/2026-01-18-phase4-rubicon.md` (foreign phrase italics).
- **Spec:** Resolved 4 CRITICAL CodeRabbit items: normative frame ordering
  rule in `spec-editor-and-inspector.md` (stable sort by `(tick, frameType)`,
  UTF-8 lexicographic, insertion-order tie-break); added `getNode()` to
  `BridgeContext` in `spec-temporal-bridge.md` with `NodeId` disambiguation
  note (timeline hash vs WARP graph `u64`); defined `world:config` capability
  in `spec-capabilities-and-security.md` and removed "not yet defined" warning
  from `spec-runtime-config.md`; verified `SweepProxy` rename in
  `spec-knots-in-time.md`. Also changed `producer` return type from `object`
  to `unknown` in `spec-editor-and-inspector.md`.
- **Spec:** Rewrote `spec-branch-tree.md` to resolve all 10 CodeRabbit
  review items. Key changes: formal `ReadKey`/`WriteKey`/`QualifiedKey`
  type definitions with ECS-layer layering rationale; `MergeStrategyId`
  as extensible namespaced string registry; extracted `TimelineNodeCore`
  hashable subset and replaced broken hash formula; unified `parents[]`
  replacing `parentId + mergeParents?`; renamed entropy heuristic to
  "branch strain" (distinguished from Aion Boltzmann entropy); defined
  `WorldView`, `GCPolicy`, three explicit GC modes with transitive pin
  semantics, domain-separated seed derivation, layered causal-edge
  semantics, `CapabilityAssertion` with forward reference to capabilities
  spec, and `StabilityObserver` lifecycle.

- **Polish:** Resolved remaining 13 Tier 2 CodeRabbit items (all 66 complete):
  session token format (HMAC-SHA256) and filter semantics in
  `spec-editor-and-inspector.md`; signing canonicalization subsection with
  8-field byte layout in `spec-warp-confluence.md`; breaking-change criteria
  and deprecation timeline in `spec-world-api.md`; `BlockManifest` section
  encoding in `spec-serialization-protocol.md`; radix sort internals
  documentation in `scheduler-optimization-followups.md`; enum style
  unification in SPEC-0002; `cargo metadata` provenance command in
  `cargo-features.md`; expanded serde acceptance criteria in
  `issue-canonical-f32.md`.
- **Polish:** Resolved 12 Tier 1 CodeRabbit items: `remain disjoint` →
  `are non-conflicting` in SPEC-0003, tightened subnormal definition in
  `DETERMINISTIC_MATH.md`, added Aion inline definition in
  `branch-merge-playbook.md`, converted numbered narrative to bullets in
  `spec-time-streams-and-wormholes.md`, verified 3 already-correct items
  (serialization link, admission MUST language, musings blank line),
  dismissed 3 prettier-enforced formatting items.
- **Spec:** Resolved all 3 TODO comments in `spec-scheduler.md`:
  bidirectional dependency resolution rules, cleaner `registerSystem`
  pseudo-code, and a formal resource conflict detection model aligned with
  warp-core's `Footprint`. Replaced `ComponentSignature` with `SystemFootprint`
  (reads/writes/exclusiveTags).
- **Review:** Addressed 69 CodeRabbit review comments across 37 files:
    - **xtask:** Cross-platform `command_exists`, annotated UTF-8 errors, warned
      on non-UTF-8 path drops, simplified `has_extension`, fixed doc comment.
    - **Specs:** Hardened 15 spec docs — added error handling for branch-tree
      commit conflicts, defined equality predicates, bounded parent counts in
      merkle-commit, specified canonical field ordering, fixed broken cross-refs
      and link styles, added validation rules and error codes to runtime-config,
      unified `BranchId`/`KairosBranchId`, clarified signing payloads.
    - **Notes/Archive:** Corrected O(n log n) cost attribution in scheduler
      notes, fixed stale code references and branch names, expanded commit
      hashes, added provenance blocks.
    - **Docs:** Fixed ADR-0004 placeholder, normalized titles, corrected
      dependency direction in ISSUES_MATRIX, fixed emphasis style, consolidated
      repetitive bullets, added cargo-features provenance note, fixed heading
      levels in warp-math-claims, fixed workflow artifacts in mat-bus-finish RFC.
- **Archive:** Moved 6 superseded docs to `docs/archive/` with redirect stubs
  (`spec-deterministic-math.md`, `spec-geom-collision.md`,
  `notes/scheduler-radix-optimization.md`, `notes/xtask-wizard.md`,
  `plans/cross-warp-parallelism.md`, `plans/BOAW-tech-debt.md`).
- **Consolidate:** Added "Docs Map" callouts to `SPEC_DETERMINISTIC_MATH.md`
  and `DETERMINISTIC_MATH.md` linking all 5 docs in the deterministic math
  cluster. Updated `scheduler.md` Quick Map with status labels.
- **Fix:** Repaired 13 broken cross-references (`docs/specs/` -> `docs/spec/`,
  `memorial.md` -> `memorials/...`, `streams-inspector-frame.md` ->
  `streams-inspector.md`, `docs/spec/SPEC-0004...` prefix, archived file
  image paths, nonexistent README link).
- **New:** `cargo xtask lint-dead-refs` — scans `docs/` for broken markdown
  cross-references. Handles relative paths, root-relative docs links, and
  `docs/public/` asset resolution. Use `--all` to also check non-markdown file
  references (images, HTML).
- **New:** `cargo xtask markdown-fix` — auto-fixes common markdown lint
  violations: SPDX header repair, prettier formatting, and markdownlint
  `--fix`. Supports `--no-prettier` and `--no-lint` flags.
- **New:** `cargo xtask docs-lint` — combined pipeline that runs
  `markdown-fix` followed by `lint-dead-refs`. Single command for full docs
  hygiene.
- **New:** Configuration reference (`docs/guide/configuration-reference.md`)
  covering engine parameters, protocol constants, and environment variables.
- **New:** Cargo feature flags reference (`docs/guide/cargo-features.md`)
  covering all 19 features across 11 crates.
- **Fix:** `cargo xtask lint-dead-refs` now uses `pulldown-cmark` for link
  extraction (handles title text, balanced parens, angle-bracket URLs) and
  separates scan scope from the docs root. Includes 10 unit tests.
- **Fix:** `det_fixed` correctly documented as a behavioral switch in
  `cargo-features.md`; `worker_count` default now shows `NUM_SHARDS` cap.
- **Fix:** All file collection in xtask now uses `git ls-files` instead of
  filesystem walks so ignored build artifacts stay out of docs scans.
- **Update:** Archival stubs enriched with date, reason, and PR metadata.
  Draft spec (`spec-scheduler.md`) marked with `[!CAUTION]` disclaimer and
  TODO markers for unspecified sections.
- **Update:** Math code fences converted from `text` to `math` with proper
  LaTeX markup across `THEORY.md`, `SPEC-0001`, and scheduler notes.
- **Fix:** Archived `cross-warp-parallelism.md` annotated with implementation
  traceability and `WorkUnit` struct deviation (no `shard_id` in actual code).
- **Fix:** Archived `BOAW-tech-debt.md` checklists annotated as frozen with
  tracking-moved callout pointing to `TECH-DEBT-BOAW.md`.
- **Fix:** Archived `scheduler-radix-optimization.md` canonical order clarified
  and code-reference staleness disclaimer made visible.
- **New:** `.coderabbit.yaml` — excludes `docs/archive/**` from CodeRabbit
  reviews (frozen historical records generate low-value feedback).
- **Update:** README determinism claims link, reference docs section,
  docs-index entries, docs-audit log.

### Added — Proof Core (P1 Milestone)

- **Determinism Claims v0.1:** New `docs/determinism/DETERMINISM_CLAIMS_v0.1.md`
  documenting five determinism claims (DET-001 through DET-005) covering
  static inspection, float parity, parallel execution, trig oracle golden
  vectors, and torture-rerun reproducibility.
- **Trig Golden Vectors (DET-004):** New test
  `crates/warp-core/tests/trig_golden_vectors.rs` with a 2048-sample golden
  binary (`testdata/trig_golden_2048.bin`) that locks down `dfix64` sin/cos/tan
  outputs across platforms. Runs on Linux and macOS in CI.
- **Torture Rerun Script (DET-005):** `scripts/torture-100-reruns.sh` — turnkey
  repro script that runs 100 sequential simulations and asserts identical hashes.
- **CI Trig Oracle Gate:** Added trig golden vector tests to
  `.github/workflows/det-gates.yml` for both Linux and macOS runners, with log
  artifacts uploaded alongside existing determinism artifacts.
- **CLAIM_MAP.yaml:** Added DET-004 and DET-005 entries with required evidence
  pointers and owner roles.
- **Evidence Generator:** Wired DET-004 and DET-005 into
  `scripts/generate_evidence.cjs` so the evidence policy cross-check passes.
- **Ban-Nondeterminism Allowlist:** Added `trig_golden_vectors.rs` to
  `.ban-nondeterminism-allowlist` (test-only `std::fs` for reading golden
  vector binaries).

### Changed — Roadmap

- Updated `docs/ROADMAP/proof-core/README.md`: checked off P1 exit criteria,
  marked milestone as "In Progress".
- Resequenced roadmap phases: P0 verified, P1→P2→P3 ordering clarified.

### Fixed — Code Review (PR #291)

- **Bench Recursive Scanning:** `collect_criterion_results` now walks
  directories recursively, correctly finding grouped (`benchmark_group`) and
  parameterised (`BenchmarkId`) benchmarks that Criterion stores in nested
  directories (e.g. `group/bench/new/estimates.json`).
- **Bench Regex Filter:** Post-filter now uses `regex::Regex` to match
  Criterion's own regex semantics instead of substring `contains`. Filters
  with anchors or metacharacters (e.g. `^hotpath$`) now work correctly.

### Fixed — Self-Review (PP-1 Branch)

- **Stale `warp-ffi` References:** Removed deleted crate from git hooks
  (`pre-push-parallel`, `pre-push-sequential`), `warp-core/README.md`, and
  `AGENTS.md`. Only historical references in CHANGELOG and TASKS-DAG remain.
- **Broken Spec Paths:** Fixed `docs/specs/` → `docs/spec/` in two acceptance
  criteria in `docs/ROADMAP/backlog/security.md`.
- **`emit()` Error Propagation:** Changed `output::emit()` to return
  `Result<()>` instead of silently printing to stderr on serialization failure.
  All call sites (`bench.rs`, `verify.rs`, `inspect.rs`) now propagate with `?`.
- **SPEC-0005 Clarity:** Bound loop index variable in BTR verification algorithm
  (H-3); documented missing-producer behavior in `derive()` (H-4); clarified
  multi-producer vs. most-recent-producer semantics between
  `build_provenance_graph()` and `derive()` (M-4); added
  `canonical_state_hash()` cross-reference (M-5); specified composition error
  semantics (M-6); added set semantics for `Out(μ)`/`In(μ)` (M-8); expanded
  `ProvenanceNode` constructor in pseudocode (L-10); documented empty derivation
  graph semantics (L-11); formalized identity composition (L-12); defined
  `H(P)` notation in example (L-13); added Paper III citation (L-14).
- **`format_duration()` Infinity:** Added `is_infinite()` check alongside
  `is_nan()` so `f64::INFINITY` returns "N/A" instead of formatting as seconds.
- **Safe `edge_ix` Cast:** Replaced `as usize` with `usize::try_from()` in
  `inspect.rs` tree builder to guard against truncation on 32-bit targets.
- **Bench Test Ordering:** Added positional assertion ensuring `--` precedes
  the filter pattern in `build_bench_command`.
- **Bench Empty Warning:** Added stderr warning when no benchmark results found.
- **WSC Loader Warnings:** Warning messages now include entity IDs (first 4
  bytes hex) for easier debugging.
- **Inspect Docstring:** Changed "Prints" to "Displays" in module docstring.
- **`TREE_MAX_DEPTH` Doc:** Added doc comment explaining the depth limit's
  purpose.
- **Fragile `len() - 1`:** Changed `i == node.children.len() - 1` to
  `i + 1 == node.children.len()` to avoid underflow on empty children (though
  the loop guards against this, the pattern is safer).

### Fixed — Developer CLI (`echo-cli`)

- **Bench Filter:** `echo-cli bench --filter <pattern>` now passes the filter
  as a Criterion regex (`-- <pattern>`) instead of a `--bench` cargo target
  selector. Previous behavior would look for a bench _target_ named after the
  pattern rather than filtering benchmarks by regex.
- **Verify Expected Hash:** `--expected` now correctly reports "unchecked" for
  warps 1+ instead of silently claiming "pass". Emits a stderr warning when
  `--expected` is used with multi-warp snapshots. Text and JSON output now
  use consistent lowercase status values.
- **Unused Dependency:** Removed `colored = "2"` from `warp-cli` (declared but
  never imported).
- **Output Hardening:** `emit()` no longer panics on JSON serialization failure;
  falls back to stderr. Bench exit status now reports Unix signal numbers
  instead of a misleading `-1`.
- **Error Handling:** `collect_criterion_results` now logs a warning on
  unparseable `estimates.json` instead of silently skipping. `format_duration`
  returns "N/A" for NaN/negative values. `att_row_to_value` warns on missing
  blob data instead of silent fallback.
- **Dead Code:** Replaced blanket `#![allow(dead_code)]` on `lib.rs` with
  targeted `#[allow(dead_code)]` on the `output` module only.
- **Man Page Headers:** Subcommand man pages now use prefixed names
  (`echo-cli-bench`, `echo-cli-verify`, `echo-cli-inspect`) in `.TH` headers
  instead of bare subcommand names.
- **Visibility:** Narrowed all non-API structs and functions from `pub` to
  `pub(crate)` in bench, verify, inspect, and wsc_loader modules. Only
  `cli.rs` types remain `pub` (required by xtask man page generation).
- **cargo-deny:** Fixed wildcard dependency error for `warp-cli` in
  `xtask/Cargo.toml` by adding explicit `version = "0.1.0"` alongside
  the path override.
- **Man Page Cleanup:** `cargo xtask man-pages` now removes stale
  `echo-cli*.1` files before regeneration so the output directory is an
  exact snapshot.

### Fixed — Code Review (PR #289, Round 2)

- **Inspect Tree Warp Identity:** Multi-warp snapshots now label each tree
  section with its warp index (`Tree (warp 0):`, `Tree (warp 1):`) instead of
  flattening all trees into a single unlabeled `Tree:` section.
- **WSC Loader Attachment Checks:** Replaced `debug_assert!` with runtime
  warnings for attachment multiplicity violations. Previously, release builds
  silently dropped extra attachments; now emits a warning to stderr.
- **Test Naming:** Renamed `tampered_wsc_fails` to `tampered_wsc_does_not_panic`
  to accurately reflect the test's behavior (no assertion, just no-panic guard).
- **Test Coverage:** Added `roundtrip_with_edge_attachments` and
  `roundtrip_with_descend_attachment` tests to `wsc_loader.rs`, covering
  previously untested code paths.
- **SPEC-0005 `global_tick` Invariant:** Reworded from `patches[i].global_tick == i`
  to correctly state contiguity relative to the payload's start tick, since
  payloads can begin at any absolute tick via `from_store(store, wl, 5..10)`.
- **SPEC-0005 BTR Verification:** Fixed step 5 of the verification algorithm
  to reference the actual hash formula from §5.4 instead of a nonexistent
  `parents` field.
- **SPEC-0005 Derivation Algorithm:** Fixed backward-cone traversal that dropped
  transitive dependencies. The original filter checked the root query slot at
  every hop; now accepts all frontier nodes unconditionally (they are already
  known-causal) and traces all `in_slots` backward.
- **Stale `warp-ffi` References:** Removed dead `warp-ffi` entry from
  `det-policy.yaml`, C ABI text from `phase1-plan.md`, and stale CLI names
  from `rust-rhai-ts-division.md`.

### Fixed — Docs & CI

- **TASKS-DAG Spec Path:** `SPEC-PROVENANCE-PAYLOAD.md` →
  `SPEC-0005-provenance-payload.md` in sub-task title and AC1 (two
  occurrences). Same stale path fixed in ROADMAP backlog `security.md`.
- **SPEC-0005 Byte Counts:** Domain separation tag sizes corrected:
  `echo:provenance_payload:v1\0` = 27 bytes (was 28),
  `echo:provenance_edge:v1\0` = 24 bytes (was 25).
- **Project Tour:** Updated `warp-cli` description from "Placeholder CLI home"
  to list actual subcommands (verify, bench, inspect).
- **CI Formatting:** Removed stray blank line between warp-geom and warp-wasm
  rustdoc steps in `ci.yml`.

### Added — Developer CLI (`echo-cli`)

- **CLI Scaffold (`warp-cli`):** Replaced placeholder with full `clap` 4 derive
  subcommand dispatch. Three subcommands: `verify`, `bench`, `inspect`. Global
  `--format text|json` flag for machine-readable output.
- **Verify Subcommand:** `echo-cli verify <snapshot.wsc>` loads a WSC snapshot,
  validates structural integrity via `validate_wsc`, reconstructs the in-memory
  `GraphStore` from columnar data, and computes the state root hash. Optional
  `--expected <hex>` flag compares against a known hash.
- **WSC Loader:** New `wsc_loader` module bridges WSC columnar format to
  `GraphStore` — the inverse of `warp_core::wsc::build_one_warp_input`.
  Reconstructs nodes, edges, and attachments from `WarpView`.
- **Bench Subcommand:** `echo-cli bench [--filter <pattern>]` shells out to
  `cargo bench -p warp-benches`, parses Criterion JSON from
  `target/criterion/*/new/estimates.json`, and renders an ASCII table via
  `comfy-table`. Supports `--format json` for CI integration.
- **Inspect Subcommand:** `echo-cli inspect <snapshot.wsc> [--tree]` displays
  WSC metadata (tick, schema hash, warp count), graph statistics (node/edge
  counts, type breakdown, connected components via BFS), and optional ASCII
  tree rendering depth-limited to 5 levels.
- **Man Pages:** Added `clap_mangen`-based man page generation to `xtask`.
  `cargo xtask man-pages` generates `docs/man/echo-cli.1`,
  `echo-cli-verify.1`, `echo-cli-bench.1`, `echo-cli-inspect.1`.

### Added — Provenance Payload Spec (PP-1)

- **SPEC-0005:** Published `docs/spec/SPEC-0005-provenance-payload.md` mapping
  Paper III (AION Foundations) formalism to concrete Echo types. Defines four
  new types (`ProvenancePayload`, `BoundaryTransitionRecord`, `ProvenanceNode`,
  `DerivationGraph`), wire format with CBOR encoding and domain separation tags,
  two worked examples (3-tick accumulator, branching fork), bridge to existing
  `ProvenanceStore`/`PlaybackCursor` APIs, and attestation envelope with SLSA
  alignment.

### Fixed (CI)

- **Evidence Derivation:** Replaced artifact-directory-presence check for `DET-001` with
  structured parsing and validation of `static-inspection.json`; `FAILED` static inspections
  now correctly yield `UNVERIFIED` evidence instead of relying solely on artifact existence.
  Adds `source_file`, `source_status`, and optional `error` fields to DET-001 evidence.
- **Evidence Script Hardening:** Added TypeError guard on `generateEvidence` input,
  try/catch with `process.exit(1)` in CLI mode, truncated log interpolations to
  200 chars in `checkStaticInspection`, harmonized parameter naming, and tightened
  JSDoc return types to `'VERIFIED'|'UNVERIFIED'` union.

### Fixed (Docs)

- **Docs Build:** Rewrote `ADR-0007-impl.md` from a 3185-line raw conversation
  transcript into a proper 13-section ADR document. The Vue template compiler
  was crashing on bare Rust generics (`BTreeMap<NodeId, NodeRecord>`, etc.)
  outside fenced code blocks. The new document preserves all architectural
  knowledge as a structured implementation companion to ADR-0007.
- **Stale Hash Domain:** Updated three stale `DIND_STATE_HASH_V2` references in
  `graph.rs` doc comment and `ADR-0007-impl.md` §2.1/§7 to match the actual
  domain prefix `echo:state_root:v1` defined in `domain.rs`. Renamed the
  adjacent `V2 Changes` subsection to `Layout Notes` to remove versioning
  ambiguity.
- **Module Count:** Fixed off-by-one module count in `ADR-0007-impl.md` metadata
  and §1 prose (36 → 37) and added qualifier noting tables cover key modules only.
- **Stale Design Doc:** Deleted `docs/WARP-GRAPH.md` (1,219-line chat transcript
  fully superseded by `ADR-0007-impl.md` and `crates/warp-core/src/wsc/`).
  Extracted all-zero-key caveat into ADR §9.6 and `save_wsc()` convenience
  wrapper gap into `TASKS-DAG.md` backlog before removal.

## [0.1.3] — 2026-02-21

### Fixed (Sprint S1)

- **CI Security:** Hardened `det-gates` workflow against script injection by using
  environment variables for all `github.*` interpolations (branch refs, SHA,
  run ID, event name).
- **WASM Reproducibility:** Implemented bit-exact reproducibility checks (G4)
  for `ttd-browser` WASM using hash comparison of clean isolated rebuilds.
- **Static Inspection:** Added automated CI guard for `DET-001` covering all 14
  DET_CRITICAL crate paths (expanded from `echo-wasm-abi` only). Report now
  conditional on check outcome (PASSED/FAILED).
- **Evidence Validation:** Made artifact presence checks in `validate-evidence`
  conditional on classification tier; added `det-macos-artifacts` check;
  `run_reduced` and `DET_NONCRITICAL` paths no longer hard-fail.
- **Policy Classification:** Promoted `warp-benches` from DET_NONCRITICAL to
  DET_IMPORTANT so benchmark crate changes trigger reduced gates.
- **Benchmark Correctness:** Replaced `let _ =` with `.unwrap()` on all
  `bus.emit()` calls; migrated `iter_with_setup` to `iter_batched`.
- **CBOR Robustness:** Expanded negative security tests for `ProjectionKind`
  and `LabelAnchor` enum tags and optimized `MAX_OPS` boundary check.
- **Evidence Integrity:** Enhanced `generate_evidence.cjs` and `validate_claims.cjs`
  with stricter semantic validation (SHAs, run IDs) and artifact existence checks.
- **Script Quality:** Replaced `process.exit(1)` with `throw` in
  `classify_changes.cjs`; removed dead import; exported functions for testing.
- **Governance:** Moved `sec-claim-map.json` to `docs/determinism/`, formalized
  gate states in `RELEASE_POLICY.md`, tightened claim statements in
  `CLAIM_MAP.yaml`.
- **CI Permissions:** Added `permissions: contents: read` to `det-gates.yml`
  for least-privilege workflow execution.
- **CI Robustness:** Made ripgrep install idempotent; gated `validate-evidence`
  on `classify-changes` success; invoked CJS scripts via `node` for
  cross-platform portability.
- **Evidence Validation:** Relaxed `commit_sha` check to accept `local` sentinel
  for local development; exported `generateEvidence` and `validateClaims`
  functions for unit testing (#286).
- **Claims Precision:** Sharpened `PRF-001` statement to reference specific
  Criterion benchmark rather than generic threshold language.
- **Backlog:** Added five `TASKS-DAG.md` items: BLD-001 claim gap, macOS parity
  claim, CI concurrency controls, expanded script test coverage, and
  `det-policy.yaml` path simplification.
- **Evidence Completeness:** Added `REPRO-001` claim for G4 build reproducibility
  to `CLAIM_MAP.yaml` and wired into `generate_evidence.cjs`.
- **Script Hardening:** Added `Array.isArray` guard for `required_gates` in
  `validate_det_policy.cjs`; used explicit null/undefined check in
  `validate_claims.cjs` instead of falsy coercion.
- **Test Robustness:** Encoded all 5 CBOR fields in `reject_invalid_version`
  to prevent false passes from decoder field-read reordering.
- **Docs:** Added G3 staging-optional rationale in `RELEASE_POLICY.md`;
  merge-commit revert guidance and evidence packet filing in `ROLLBACK_TTD.md`;
  documented `tests/**`/`e2e/**` classification rationale in `det-policy.yaml`.
- **Gate Coverage:** Made G3 (perf-regression) run for all non-`run_none` paths,
  not just `run_full`. Ensures PRF-001 claim fires for DET_IMPORTANT changes
  (e.g., `warp-benches`). Moved `perf-artifacts` presence check to always-required.
- **Classification Precision:** Carved `tests/dind*` and `testdata/dind/**` out
  of the DET_NONCRITICAL `docs` catch-all into a dedicated `dind-tests-root`
  entry at DET_IMPORTANT, preventing gate evasion for DIND test modifications.
- **Policy Simplification:** Replaced 20+ explicit docs paths with `**` catch-all
  in `det-policy.yaml`; max-class semantics ensure higher-priority patterns win.
- **CI Concurrency:** Added `concurrency` block to `det-gates.yml` to cancel
  superseded runs on the same branch.
- **CI Robustness:** Added push-event empty changelist guard (defaults to full
  run).
- **Dynamic DETERMINISM_PATHS:** Replaced hardcoded crate list in
  `static-inspection` with `yq`/`jq` extraction from `det-policy.yaml`
  DET_CRITICAL entries, eliminating manual sync.
- **Evidence Sync Guardrails:** Added CI cross-check step validating claim IDs
  in `evidence.json` match `CLAIM_MAP.yaml` exactly; added `sec-claim-map.json`
  test ID existence verification against source.
- **macOS Parity Claim:** Added `DET-003` to `CLAIM_MAP.yaml` and
  `generate_evidence.cjs` for macOS-specific determinism verification.
- **Claims Precision:** Fixed REPRO-001 evidence type from `static_inspection`
  to `hash_comparison`; flattened verbose `required_evidence` syntax.
- **Test Assertions:** Strengthened `reject_invalid_enum_tags` test to assert
  specific error messages instead of bare `is_err()` checks.
- **CI Timeouts:** Added `timeout-minutes` to all `det-gates.yml` jobs to
  prevent hung jobs from burning the 6-hour GitHub default.
- **Classification Optimization:** Added early-exit in `classify_changes.cjs`
  when `maxClass` reaches `DET_CRITICAL` (guarded by `require_full_classification`).
- **Build Repro Fix:** Restored `rustup target add wasm32-unknown-unknown`
  in `build-repro` — required because `rust-toolchain.toml` pins a specific
  Rust version that overrides the `dtolnay/rust-toolchain` action's target.

## [0.1.2] — 2026-02-14

### Added — TTD Hardening Sprint S1 (Gates & Evidence)

- **Path-Aware CI Gates:** Implemented `det-policy.yaml` and `classify_changes.cjs`
  to classify workspace crates (DET_CRITICAL/IMPORTANT/NONCRITICAL) and drive
  selective CI gate triggering (G1-G4).
- **Hardening Gates (G1-G4):**
    - **G1 (Determinism):** Integrated float parity tests and the DIND (Deterministic
      Ironclad Nightmare Drills) suite on both Linux and macOS.
    - **G2 (Security):** Added negative security tests for the CBOR decoder
      (MAX_OPS, invalid versions/enums, truncated payloads).
    - **G3 (Performance):** Created `materialization_hotpath` Criterion benchmark
      in `warp-benches` to track materialization overhead.
    - **G4 (Build):** Added WASM build reproducibility checks verifying bit-exact
      artifacts across clean rebuilds.
- **Evidence Integrity:** Added `generate_evidence.cjs` and `validate_claims.cjs`
  to ensure all `VERIFIED` claims are backed by immutable CI artifacts (run IDs,
  commit SHAs).
- **Static Inspection:** Integrated `DET-001` automated static inspection into CI
  to verify zero-HashMap usage in deterministic guest paths.
- **Governance:** Published `RELEASE_POLICY.md` (staging/prod blockers) and
  `ROLLBACK_TTD.md` (commit-ordered rollback sequences).
- **Security Claim Mapping:** Exported `sec-claim-map.json` mapping decoder
  controls to explicit negative test cases.

### Added — Deterministic Scene Data (TTD)

- **Scene Rendering Port (`echo-scene-port`):** Defined the core data model for
  deterministic scene updates, including nodes, edges, labels, and camera state.
- **Scene Codec (`echo-scene-codec`):** Implemented a high-performance `minicbor`
  codec for `SceneDelta` serialization with strict validation.
- **Float Parity Proof:** Integrated a cross-language verification suite
  ensuring `canonicalize_f32` produces bit-identical results between Rust and
  JavaScript.
- **Scene Integrity Drills:** Added stress tests for atomic state mutations and
  robustness against truncated CBOR payloads.

### Added — TTD Protocol & Core Hardening

- **TTD Wire Protocols (v2):** Implemented high-integrity codecs for intents and
  receipts.
    - Added `EINT v2` (Intent Envelope) with Little-Endian fixed headers and
      BLAKE3 payload checksums.
    - Added `TTDR v2` (Tick Receipt Record) supporting full provenance
      commitments including state roots and emission digests.
    - Integrated "Header Integrity Drills" and a decoder fuzzer to ensure
      protocol robustness.
- **Provenance & Merkle Hardening:** Expanded core state model to support
  deterministic "Show Me Why" features.
    - Added `AtomWrite` records to track causal arrows from rules to state
      changes.
    - Implemented `compute_tick_commit_hash_v2`, binding schema identity,
      worldline history, and materialized emissions into a single Merkle root.
    - Added `TruthSink::clear_session` to ensure isolated and leak-free memory
      management for TTD sessions.

### Added — Determinism & Verification

- **DIND Phase 5 (The Shuffle):** Added robustness against insertion order and
  HashMap iteration leaks.
    - Implemented `echo-dind converge` command to verify that shuffles of
      commutative operations (e.g. disjoint `put_kv`) yield identical final state
      hashes.
    - Added randomized scenario generator (`scripts/bootstrap_randomized_order.mjs`)
      producing semantically equivalent transcripts via different orderings.
    - Added regression tests for Invariant A (Self-Consistency) and Invariant B
      (Convergence) in CI; see [issue #22](https://github.com/flyingrobots/echo/issues/22).
- **Domain-Separated Hash Contexts:** Added unique domain-separation prefixes
  to all core commitment hashes to prevent cross-context structural collisions.
    - `state_root` (graph hash), `patch_digest` (tick patch), and `commit_id` (Merkle
      root) now use distinct BLAKE3 domain tags (e.g. `echo:state_root:v1\0`).
    - `RenderGraph::compute_hash` (`echo-graph`) now uses its own domain tag,
      ensuring renderable snapshots cannot collide with engine state roots.
    - Added `warp_core::domain` module containing public prefix constants.
    - Integrated cross-domain collision tests into CI.
- **Benchmarks CI Integration:** The `warp-benches` package is now integrated
  into the CI compilation gate (`cargo check --benches`).

### Changed — Roadmap & Governance

- **Roadmap Refactor ("Sharpened" structure):** Migrated the flat roadmap into
  a 2-level hierarchy based on features and milestones.
    - Established a **WIP Cap policy**: maximum 2 active milestones and 3 active
      feature files per milestone to prevent context thrashing.
    - Added binary **Exit Criteria** to all milestone READMEs to ensure clear,
      objective completion signals.
    - Renamed milestones for clarity (e.g. `lock-the-hashes`, `first-light`,
      `proof-core`).
    - Audited and updated license headers (SPDX) and formatting (Prettier/MD028)
      across roadmap documents.

### Changed — Gateway Resilience (`echo-session-ws-gateway`)

- **Typed `HubConnectError` enum** replaces the opaque `HubConnectError(String)`.
  Four variants (`Timeout`, `Connect`, `Handshake`, `Subscribe`) carry structured
  context, and a `should_retry()` predicate is wired into the ninelives retry
  policy so future non-transient variants can short-circuit retries.
- **Hub observer task exits are surfaced** — the fire-and-forget
  `tokio::spawn` is wrapped in a watcher task that logs unexpected exits and
  panics at `warn!`/`error!` level, preventing silent observer disappearance.
- **`connect_failures` restored to per-attempt semantics** — the metric now
  increments on every failed connection attempt (1:1 with `connect_attempts`),
  not once per exhausted retry burst. This preserves dashboard/alerting accuracy
  during prolonged hub outages.

- **Hub observer reconnect** now uses `ninelives` retry policy with exponential
  backoff (250 ms → 3 s) and full jitter, replacing hand-rolled backoff state.
  Retries are grouped into bursts of 10 attempts; on exhaustion a 10 s cooldown
  separates bursts. This prevents synchronized retry storms across gateway
  instances and improves recovery behavior during prolonged hub outages.
- Connection setup (connect + handshake + subscribe) extracted into
  `hub_observer_try_connect`, separating connection logic from retry
  orchestration.
- Entire connection attempt (connect + handshake + subscribe) is now wrapped in
  a single 5 s timeout, preventing a stalled peer from hanging the retry loop.
- Retry policy construction uses graceful error handling instead of `.expect()`,
  so a misconfiguration disables the observer with a log rather than panicking
  inside a fire-and-forget `tokio::spawn`.
- Added 1 s cooldown after the read loop exits to prevent tight reconnect loops
  when the hub accepts connections but immediately closes them.

### Fixed

- **Security:** upgraded `bytes` 1.11.0 → 1.11.1 to fix RUSTSEC-2026-0007
  (integer overflow in `BytesMut::reserve`).
