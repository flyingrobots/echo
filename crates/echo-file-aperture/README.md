<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# echo-file-aperture

`echo-file-aperture` is the Echo-owned standard artifact for host-file
observation, basis tracking, content admission, and materialization
verification.

It is not a filesystem runtime and it is not a FUSE adapter. Callers provide
host capabilities such as reading bytes, writing bytes, and collecting path
evidence. This crate owns the deterministic contract that turns those host
facts into file sites, fingerprints, basis tokens, projections, receipts, and
obstructions.

File-site identity is resolved by authority tier:

- platform identity derives a `PlatformStable` `FileSiteId`;
- path-only evidence derives a weaker `PathBound` `FileSiteId`.

Path evidence is observation evidence, not durable authority. `FileSiteId`
binds local host-aperture observations; it is not `WorldlineId` and must not be
treated as portable WSC causal identity.

A `FileSiteId` is a host file site. How it relates to a causal site and to an optic reading is [the translation law](../../docs/topics/FileAperture.md#the-translation-law) in the file-aperture topic, and [Sites, bindings and readings](#sites-bindings-and-readings) says how this crate keeps it. That topic also records the contract this crate is being revised to.

The first slice is intentionally in-memory. Later slices should attach these
receipts and retained materials to Echo WAL/WSC recovery surfaces.

## Sites, bindings and readings

The crate keeps three identities apart.

| Identity       | Type                                             | Who issues it                                       |
| -------------- | ------------------------------------------------ | --------------------------------------------------- |
| Host file site | `FileSiteId`, inside one `FileBindingScope`      | The host, from the evidence it identifies a file by |
| Causal site    | `CausalSiteId`                                   | Whoever owns the causal history                     |
| Optic reading  | `FileContentProjection`, with a `FileReadingKey` | The aperture, when it answers a read                |

A `CausalSiteId` is never derived from host evidence. A host file site reaches a causal site only through a `FileSiteBinding`, which someone declares.

**Scope.** An `InMemoryFileAperture` is opened in one `FileBindingScope` with `InMemoryFileAperture::new`. A scope is one host aperture, such as one mount. A `FileSiteId` means something only inside its scope, so the same path in two scopes is two host file sites. `declare_binding` refuses a binding declared for another scope with `FileApertureError::BindingOutOfScope`.

**Resolution.** `resolve` answers a host file site with the causal site its binding names. Once a site resolves, and while it has one binding, the answer does not change with anything else the aperture is asked or holds. It never consults the path. It fails in three ways, as a `FileBindingFailure`:

- `Missing`: no binding is declared for the site;
- `Ambiguous`: more than one is. Declaring the same binding twice is one binding. A binding of the same host file site to another causal site, one that no other host file site's binding names, is a second candidate, and the aperture chooses neither. A binding is never withdrawn, so the site stays ambiguous;
- `Invalid`: the one binding names a causal site that holds nothing. In `InMemoryFileAperture` that means the site has not been observed yet.

A proposal for a host file site that does not resolve is `Obstructed` with the unresolved-site reason, whichever of the three it is. `projection` and `verify_materialization` return `FileApertureError::UnresolvedFileSite`, which carries the failure.

**One host file site for each causal site.** In one scope a causal site is named by the bindings of one host file site. `declare_binding` refuses a binding of a second host file site to it with `FileApertureError::CausalSiteAlreadyBound`, and the second site's bindings stay as they were. The first site's binding counts even when that site is ambiguous and resolves to nothing. The owner ruled on 2026-12-22, on flyingrobots/echo#1760, that a second one is permitted only with demonstrated coherent logical content authority. Nothing here demonstrates it, so every second one is refused. The second site's file may simply not have been written since a save through the first, and reading that as an external change would put the old bytes back.

A binding is never moved either, so the reference cannot follow a file. A host file site is its identity evidence. A file identified by its path alone is another host file site under a new name, and so is any file once the host identifies it by a platform identity it did not have before. Binding that other site to the file's causal site is refused. A file identified by a platform identity keeps its host file site when it is renamed. A different file that appears at a path-bound site's path is read as an external change to the causal site bound there. The owner ruled on 2026-12-22 that a binding is versioned and has a witnessed lifetime. A replacement and an identity upgrade each require an explicit transition. A rename preserves causal identity when continuity is established. Nothing is rebound solely because path names match. The ruling is under [Binding lifetimes](../../docs/topics/FileAperture.md#binding-lifetimes), and none of it is built: flyingrobots/echo#1767 ends a binding and flyingrobots/echo#1768 moves one. Sending a rename through a transition as well is the design of flyingrobots/echo#1768 and not the ruling. Until a replacement keeps the ruling, every aperture of this contract keeps these restrictions, because they prevent a lost save. They are not to be read as a permanent rule of one host file site for each causal site.

**Observation.** `observe` takes host material for a bound host file site. When the causal site holds nothing yet, the material is imported there, so a binding is declared before the first observation. `observe` refuses material for a site with no binding, or with more than one, and observes nothing. A binding states no strength of evidence: a reading reports the identity posture the importing observation saw.

Material whose bytes differ from what the causal site holds is an external change, and the host's bytes replace the content. The aperture cannot tell a file someone edited from a file that has not been written since a save. So a host observes a file only after it has written the last save to it. This was true before bindings existed.

**Readings.** A `FileContentProjection` carries a `FileReadingKey`: the causal site it is a reading of, the coordinate it was taken at, and the optic law and optic aperture it was taken under. Two readings that differ in any of the four are different readings, whatever bytes they carry. The contract has one law and one optic aperture, `FileOpticLaw::CONTENT` and `FileOpticAperture::WHOLE_SITE`, and every aperture that answers in it names them. A coordinate names one point in one history. `InMemoryFileAperture` derives its coordinate from its scope and from every change to a causal site it holds, in order: each import, external change and commit, with the host file site it came through. So a reading of an unchanged site taken after another site's commit is another reading of the same bytes, with a basis token of its own. Two apertures opened in two scopes never give two readings one key. Two opened in one scope do so only after the same changes in the same order, and their readings are then equal. An aperture opened again after a restart is such a second aperture, and it reaches an earlier coordinate only by repeating the changes that led there.

**Basis tokens.** A basis token names one read: a causal site, the coordinate it was read at, and the content read there. A second read at the same coordinate is given the same token. Two causal sites holding identical bytes have different tokens, and a token for one is not valid for the other.

A token is valid while its site has not been written since that read. That is a question about history and not about the token a read would be given now:

- two tokens read at different coordinates are both valid for a site nobody wrote between them, and a commit to another site leaves both valid;
- a commit or an external change to the site makes every token read before it stale, also when the site later returns to the same bytes;
- a token the aperture never handed out with a reading of the site is unknown, also when it is derived correctly.

`InMemoryFileAperture` remembers every token it issued for as long as it lives, and nothing bounds that record. It has no storage. A token from one aperture is unknown to another, unless both were opened in one scope, have seen the same changes, and the other has read the site at that coordinate too. `projection` takes the aperture mutably because a read issues a token.

**Caching.** `FileReadingCache` keeps readings under their keys, and `get` serves a reading for exactly the key it was taken under: not for another causal site, coordinate, law or optic aperture, whatever bytes it holds. Reusing a reading across any of those needs equivalence to be shown, and the contract defines no way to show it yet, so the cache never does. An aperture's word that a basis is still valid for a causal site would be such evidence, and no request asks for it alone.

## Decisions

`propose_content` answers a `FileContentProposal` with a `FileContentIntentReceipt`. The receipt's `FileContentDecision` is one of three:

- `Committed`: the proposal was valid and changed the content. It carries the site's projection after the change.
- `Unchanged`: the proposal was valid and its bytes equal the current content. Nothing changed, and the basis it was made on stays valid. It carries the reading that basis was issued with, which can be of an earlier coordinate than the aperture's current one.
- `Obstructed`: the proposal was refused and nothing changed. It carries a `FileObstructionReason`: a stale basis, an unknown basis, a footprint conflict, a policy denial, missing evidence or an unresolved site.

A refusal is a decision, so it arrives as `Ok`. A proposal that got no decision is a `FileProposalError`: a malformed request, an infrastructure failure, an indeterminate settlement, where the proposal was submitted and may have committed, `OutcomeUnknown`, where an earlier submission of the same operation may have, or `WindowFull`, where nothing was decided. That type has no variant for a refusal, so a caller cannot read one as the other.

The basis is validated before the bytes are compared. A proposal on a basis the site has left is `Obstructed` when its bytes equal what its writer read, and when they equal what the site holds now.

`InMemoryFileAperture` answers a basis the site has left as stale, one it never issued for the site as unknown, and a proposal for a host file site that resolves to no causal site as unresolved. It never answers with the other three reasons.

`verify_materialization` checks the basis first in the same way. A basis that is not valid for the site gives the `BasisNotCurrent` posture, whatever the host bytes are.

## What a receipt carries

A `FileContentIntentReceipt` accounts for every field the contract names for a receipt. A piece of evidence is a `FileEvidence`: `Available` with its value, or `Unavailable` with a `FileEvidenceGap` that says why. No field is left out, and none is filled with a zero or an empty value.

- **Operation ID, site and previous basis.** As the proposal gave them.
- **Input digest.** The digest of the proposed bytes. A refusal has one too.
- **Decision.** The disposition, with the obstruction's reason when there is one.
- **Result digest and updated basis.** `result_digest()` and `updated_basis()`. They are read from the decision and not stored beside it, so they cannot contradict it. A refusal has neither.
- **Prior and settled revisions.** A `FileContentRevision` names one revision of one causal site's content. A site gets a new one each time it is written, so a site that returned to the same bytes is at another revision. The prior revision is the one the proposal asked to replace. The settled one is where the decision left the site: it equals the prior one for `Unchanged`, and a refusal has none. A revision is not a basis, and a proposal never names one.
- **Runtime evidence.** `FileRuntimeEvidence`: a reference to the record the runtime retained, and the runtime's submission, commit, state roots and tick. For a refusal the commit and the tick are those that recorded the refusal, and the commit holds none of the proposed bytes.

`InMemoryFileAperture` has no runtime. It marks all of the runtime evidence unavailable with `FileEvidenceGap::NoRuntime`, whatever it decided. A refusal on a stale basis names the revision that basis was read at as the prior one. For an unknown basis and an unresolved site the prior revision is unavailable, with `FileEvidenceGap::UnverifiedBasis`.

No constructor in this crate produces a runtime identifier from nothing. Each identifier is built only from bytes or a number the caller hands in, and none implements `Default`. `FileRuntimeEvidence::unavailable` is the one constructor that takes no identifiers, and it supplies none.

## What a request carries

A `FileContentProposal` is a request. `FileContentProposal::new` takes the operation ID, the capability, the site, the basis and the bytes, and stamps the contract version. `acknowledging` adds what the caller is finished with. A proposal without it acknowledges nothing.

- **Contract version.** `FileContractVersion`, a number. This crate states version 2, `FileContractVersion::CURRENT`. An aperture reads the version before anything else in a request. One it does not support is refused as `FileProposalError::MalformedRequest(FileApertureError::UnsupportedContractVersion)`: an error, so no caller can read it as an obstruction. Nothing is decided or remembered for it. `InMemoryFileAperture` supports the current version and no other.
- **Capability or session.** The session here is one that grants authority. It is not a `FileSessionId`, which confers none. `FileCapabilityRef`, thirty-two opaque bytes that whoever grants authority issued. A request names the authority it is made under, and an aperture never deduces one from a path. `InMemoryFileAperture` holds no policy and enforces nothing by it. The type does not print its bytes, because a reference to a session that grants authority can be enough to act under it: its `Debug` output is the same for every value, and it has no `Display`. That guards the type's own output and nothing else. A runtime that is handed the bytes may log and print them.
- **Site.** A `FileSiteId`: a host file site in the scope of the aperture the request is made to. The request names no causal site. The aperture resolves one through a declared binding.
- **Operation ID, basis and bytes.** As before.
- **Requested revision.** A proposal has no field for it. It names the revision it asks to replace through its basis: a basis is the evidence of one read of one site, and that read saw one revision. A revision carried beside the basis could only repeat it or contradict it.

## Operation IDs

Every `FileContentProposal` carries a `FileOperationId`: a `FileSessionId` that the aperture issued, and a number the caller gave the operation in that session, counted from one. One ID names one input, which is every other field of the request but the acknowledgement: the contract version, the capability, the site, the basis and the bytes.

A caller goes through these steps:

1. `open_session` returns a session. The caller writes it down, then calls `confirm_session`. If that says the session is not live, it gave way to another, and the caller opens a new one. Nothing was decided in it.
2. It gives each save the next number and writes that down before it proposes the save. After a failure it proposes the same save under the same number.
3. Once it has durably recorded what it needs of an answer, it counts that operation as finished. Its next proposals say so with `acknowledging(through)`, where `through` is the highest number that it and every lower one are finished.
4. When every operation is finished and it needs no more, it calls `close_session`.

What the aperture answers:

- The same ID with the same input is a retry. It gets the decision the operation first got, and nothing is written a second time. That is true of an obstruction as well.
- The same ID with a different capability, site, basis or bytes is refused as `FileProposalError::MalformedRequest(FileApertureError::OperationIdReused)`. It is never answered with the earlier success. While the aperture remembers the operation, a request under another capability is therefore never told what the first one was told.
- An operation is forgotten only when its caller acknowledged it, its session was closed, or the aperture was started again. A request that still arrives for it is answered `FileProposalError::OutcomeUnknown`. That is not a refusal: the operation may have committed, so proposing the same content under a new ID can write it twice.
- An operation numbered further past the last acknowledged one than the window is wide gets `FileProposalError::WindowFull`. Nothing was decided. The caller proposes it again, under the same ID, once it can acknowledge more.
- `open_session` answers `FileSessionError::NoRoom` when every session is confirmed. No session is taken away to make room. A host whose issuers can disappear for good has to close their sessions itself. That gives up the outcome of every operation such an issuer still waited for: if it comes back, it is answered `OutcomeUnknown`.
- `InMemoryFileAperture` keeps at most `sessions` × `window` decisions, one acknowledgement for each live session and one counter. `FileSessionLimits::DEFAULT` is 16 sessions of 64, and `with_session_limits` takes other numbers.
- `InMemoryFileAperture` has no storage. Its host gives it a `FileApertureIncarnation` that no other aperture is ever given, so that it never issues a session of an earlier life again. It answers `OutcomeUnknown` for an operation of one, unless the request is malformed.
- A session confers no authority. `InMemoryFileAperture` enforces no policy, so whoever can name a session can acknowledge in it or close it.
- `InMemoryFileAperture` supports one contract version, so every operation it remembers is in that version. No test can show it refusing a remembered ID for its version: a request in another version is refused before the ID is looked up.

The full rules are under [Identity and retries](../../docs/topics/FileAperture.md#identity-and-retries) and [Forgotten decisions](../../docs/topics/FileAperture.md#forgotten-decisions).

## Running the contract's cases

`FileAperture` is the trait a reader and a writer use an aperture through: sessions, `resolve`, `projection` and `propose_content`. `InMemoryFileAperture` implements it. How an aperture comes to hold a file, `declare_binding` and `observe` in the reference, is not in the trait, because a mount over a runtime declares its files when it opens. `verify_materialization` is not in it either: it is a check a host makes of its own bytes.

`conformance` holds the behavioral cases as functions over that trait. An implementation's tests supply a `Subject`, which opens an aperture over given files, and expect `failures(&subject)` to be empty. The reference runs them in `tests/conformance_tests.rs`. The same file puts a set of faults in front of the reference, one at a time, and shows that every case fails for at least one of them. One of the faults skips the basis when the bytes match. The runtime does not run the cases yet: that is flyingrobots/echo#1752.

A case leaves open what the contract leaves open. An acknowledged operation may be answered with its first receipt or as `OutcomeUnknown`, a coordinate may move when a refusal is recorded, and a receipt may leave evidence unavailable. Where the reference has one answer, its own tests pin that one.

The table maps each rule of [the accepted contract](../../docs/topics/FileAperture.md#the-accepted-contract) to what asserts it. A name alone is a shared case. A name after a file is a test in that file, because the rule needs something a shared case does not have: a restart, a policy, storage, or two proposals settled in one step. A test in this crate checks that every name exists and that every case is in the table.

| Rule                                                                                 | Asserted by                                                                                                                                                                                                                                                   |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A stale basis is obstructed, also when the bytes equal what was read or what is held | `a_proposal_on_a_basis_the_site_left_is_obstructed_and_nothing_changes`                                                                                                                                                                                       |
| A site that returned to the same bytes has left the older basis                      | `a_site_that_returned_to_the_same_bytes_still_refuses_the_older_token`                                                                                                                                                                                        |
| A valid proposal of the current bytes is `Unchanged`                                 | `a_proposal_of_the_current_bytes_is_unchanged_and_its_basis_stays_valid`                                                                                                                                                                                      |
| `Unchanged` leaves a competing basis valid                                           | `an_unchanged_proposal_leaves_a_competing_basis_valid`                                                                                                                                                                                                        |
| Recording a decision need not advance the content revision                           | `an_unchanged_receipt_settles_the_revision_it_was_made_on`                                                                                                                                                                                                    |
| Admission checks the basis itself, with no window before a submission                | `tests/file-aperture-host-consumer/conformance.rs`: `saves_to_two_sites_share_one_commit_and_a_same_site_rival_is_a_footprint_conflict`                                                                                                                       |
| A clean handle needs no proposal                                                     | None. It is a rule for the host, and an aperture cannot see it kept                                                                                                                                                                                           |
| Several tokens may be valid for one site                                             | `tokens_read_at_different_coordinates_are_both_valid_for_an_unwritten_site`                                                                                                                                                                                   |
| A change to another site leaves a basis valid                                        | `a_commit_to_one_site_leaves_a_token_for_another_valid`                                                                                                                                                                                                       |
| A stale basis is told apart from an unknown one                                      | `a_token_never_issued_for_the_site_is_unknown_and_nothing_changes`                                                                                                                                                                                            |
| After a restart a basis is valid only on recovered evidence                          | `tests/file-aperture-host-consumer/conformance.rs`: `a_token_from_before_a_restart_is_unknown_until_the_site_is_read_again`, `a_token_the_site_left_before_a_restart_stays_unknown`                                                                           |
| A second read at one coordinate issues the same token                                | `a_read_at_the_same_coordinate_reissues_the_same_token`                                                                                                                                                                                                       |
| A decision answers with a basis the next save can use                                | `the_basis_a_commit_answers_with_needs_no_read_to_be_valid`, `an_unchanged_proposal_keeps_the_basis_it_was_made_on`                                                                                                                                           |
| A reading names its causal site, coordinate, law and aperture                        | `a_reading_names_its_causal_site_coordinate_law_and_aperture`, `two_causal_sites_holding_identical_bytes_yield_different_readings_and_tokens`                                                                                                                 |
| A decision is `Committed`, `Unchanged` or `Obstructed`                               | `a_proposal_on_the_current_basis_that_changes_content_is_committed`, `an_obstruction_has_a_reason_and_no_projection`                                                                                                                                          |
| An obstruction keeps its reason: an unresolved site                                  | `a_proposal_for_a_site_the_aperture_never_saw_is_obstructed_as_unresolved`                                                                                                                                                                                    |
| An obstruction keeps its reason: a footprint conflict, a policy denial               | `tests/file-aperture-host-consumer/conformance.rs`: `a_same_tick_rival_is_refused_as_a_footprint_conflict_in_the_contracts_type`, `a_request_under_a_capability_the_host_did_not_grant_is_a_policy_denial`                                                    |
| An obstruction keeps its reason: missing evidence                                    | `tests/file_aperture_tests.rs`: `the_six_accepted_obstruction_reasons_are_distinct`. No implementation answers with it yet                                                                                                                                    |
| A proposal without a decision is told apart from a refusal                           | `tests/file_aperture_tests.rs`: `a_proposal_error_is_never_a_refusal`                                                                                                                                                                                         |
| The aperture issues the session and never issues one twice                           | `a_full_aperture_refuses_a_session_and_keeps_every_answer`; across lives, `tests/session_tests.rs`: `an_operation_of_an_earlier_life_is_unknown`                                                                                                              |
| A session never issued is malformed                                                  | `a_session_that_was_never_issued_is_malformed`                                                                                                                                                                                                                |
| An unconfirmed session gives way and a confirmed one never does                      | `a_session_nobody_confirmed_gives_way`, `a_full_aperture_refuses_a_session_and_keeps_every_answer`                                                                                                                                                            |
| An acknowledgement covers only settled operations and takes nothing back             | `an_unsettled_operation_cannot_be_acknowledged`, `an_acknowledgement_only_moves_forward`, `a_reused_identity_acknowledges_nothing`                                                                                                                            |
| A closed session decides nothing more                                                | `a_closed_session_decides_nothing_more`, `an_unconfirmed_session_can_be_closed`                                                                                                                                                                               |
| A session grants no authority                                                        | None. An aperture with a policy has to show it, flyingrobots/echo#1752                                                                                                                                                                                        |
| An operation is one ID with one input                                                | `two_writers_with_one_basis_and_the_same_bytes_get_two_decisions`, `one_number_in_two_sessions_is_two_operations`, `operations_of_one_session_are_decided_in_any_order`                                                                                       |
| A retry is answered with the first decision                                          | `a_retry_with_the_same_operation_id_and_input_returns_the_first_decision`, `a_retry_gets_the_first_receipt_field_for_field`                                                                                                                                   |
| An obstruction is answered again, also when it would now be decided differently      | `tests/file_aperture_tests.rs`: `a_retry_of_an_obstructed_operation_returns_the_same_obstruction`                                                                                                                                                             |
| Reuse with different input is malformed and changes nothing                          | `an_operation_id_reused_with_different_input_is_refused_and_nothing_changes`, `the_same_operation_id_on_a_second_site_is_refused_as_reuse`, `the_same_operation_id_under_another_capability_is_never_answered_as_a_retry`                                     |
| No unacknowledged decision is forgotten, and a full window refuses new work          | `a_full_window_refuses_new_work_and_forgets_nothing`; the bound, `tests/session_tests.rs`: `what_is_remembered_stays_within_the_limits`                                                                                                                       |
| A forgotten operation is recovered or `OutcomeUnknown`, and never decided again      | `a_forgotten_save_is_recovered_or_unknown_and_never_decided_again`, `a_forgotten_identity_is_not_decided_with_other_input_either`; in any order of arrival, `tests/session_tests.rs`: `no_delivery_order_gives_one_operation_two_settlements`                 |
| With storage, a decision and its record are durable together                         | `tests/file-aperture-host-consumer/conformance.rs`: `an_operation_sent_again_after_a_restart_gets_the_receipt_it_first_got`, `an_operation_accepted_before_a_restart_is_decided_once_after_it`                                                                |
| After a storage failure, a missing record is `OutcomeUnknown`                        | None yet, flyingrobots/echo#1752                                                                                                                                                                                                                              |
| The contract version is read first, and another one is malformed                     | `a_request_built_with_the_current_contract_version_is_accepted`, `a_request_in_an_unsupported_contract_version_is_malformed_and_decides_nothing`, `an_unsupported_contract_version_is_reported_before_anything_else_is_read`                                  |
| A capability is never printed                                                        | `tests/file_aperture_tests.rs`: `a_capability_reference_keeps_its_bytes_and_never_prints_them`                                                                                                                                                                |
| A proposal without authority learns nothing but the denial                           | Not kept today. `tests/file-aperture-host-consumer/characterization.rs`: `the_binding_answers_a_missing_site_token_or_used_id_before_the_runtime_sees_the_capability` pins the gap, flyingrobots/echo#1752                                                    |
| A read without authority learns nothing but the denial                               | None. Nothing keeps it, flyingrobots/echo#1752                                                                                                                                                                                                                |
| A receipt names the operation, both digests, both revisions and the next basis       | `a_committed_receipt_accounts_for_what_was_replaced_and_what_replaced_it`, `an_unchanged_receipt_settles_the_revision_it_was_made_on`                                                                                                                         |
| A refusal has no result, no settled revision and no basis                            | `an_obstructed_receipt_says_there_is_no_result`                                                                                                                                                                                                               |
| A revision names one state of one causal site                                        | `a_site_that_returned_to_the_same_bytes_is_at_another_revision`, `a_revision_names_its_causal_site_and_is_not_a_basis`                                                                                                                                        |
| Runtime evidence is present, or unavailable for a stated reason, and never made up   | `tests/receipt_tests.rs`: `a_reference_receipt_marks_every_runtime_identifier_unavailable_with_a_reason`; with a runtime, `tests/file-aperture-host-consumer/conformance.rs`: `a_committed_receipt_holds_the_runtimes_submission_commit_state_roots_and_tick` |

## Runtime binding witness

No Echo crate binds this contract to the runtime. `tests/file-aperture-host-consumer/` is a downstream consumer that does, using only `warp-core`'s `trusted_runtime` feature. It is a test package, not an API.

The binding is one mount in one scope. Echo holds each file's content as a typed atom on a node of its own in one worldline. The node is named by a number the mount gives it, and by nothing the host knows: not the path and not the host file site. The mount declares one binding for each file, from its host file site to the causal site held on that node, and reaches the node only through that causal site. A projection names that causal site, the coordinate of the read, and the contract's optic law and optic aperture, and it retains the evaluation basis Echo named at that read. A proposal is the fixed `AnchoredNodeAttachmentCompareAndSet` Action submitted on that retained basis, so Echo decides whether the site was written since the read. The binding compares nothing itself.

The binding answers in the contract's `FileContentDecision` and keeps what the runtime retained beside each answer, so a test can show which of the two decided. It translates the runtime's `BasisChanged` and `PreconditionMismatch` to a stale basis, `RejectedFootprintConflict` to a footprint conflict, and `AuthorityGrantMismatch` to a policy denial. It decides four things itself, and submits nothing for any of them: a request in a contract version it does not support is malformed, so is one that reuses an operation ID with other input, a host file site the mount declared no binding for is unresolved, and a token it retained no read under is unknown. It panics on any other runtime outcome, because no test here produces one. Mapping every outcome belongs to the Echo-owned binding.

The binding identifies a submission by its operation. It gives the runtime an occurrence: a digest of the operation ID as its key, and a digest of the rest of the request as what it is bound to. It keeps no record of operations itself, and answers one the log already holds from what Echo retained for it, before it looks at the token. A site the mount no longer holds is still unresolved, also for an operation that committed there, because the binding looks the site up before it answers from the log. No test here takes a binding away. It knows no sessions, so it issues none, holds no window and never answers `OutcomeUnknown`. An operation it refused without the runtime is in no log, and is decided afresh when it is sent again.

The binding answers a reused operation ID, an unresolved site and an unknown token before the runtime sees the request's capability. A proposal under a capability the host did not grant is therefore still told that an operation ID was used, that a site is not in the mount, or that no read of the site was retained under its token. The contract forbids that: a caller without the necessary authority is denied without learning whether the resource it named exists. The witness does not keep the rule, and `characterization.rs` pins that as a disagreement. Keeping it for proposals belongs to the Echo-owned binding, flyingrobots/echo#1752. A read does not keep the rule either: `projection` names no capability, in the witness and in the reference, so any caller can read any bound site. [The topic](../../docs/topics/FileAperture.md#requests-and-receipts) records what is required under "Authority to read", and the same issue tracks it.

The binding fills a receipt's runtime evidence from what Echo reports for the submission, and marks the rest unavailable. For a commit it has all of it, with the digest of Echo's own receipt as the reference. A refusal that Echo evaluated names its submission and the commit, the number and the receipt digest of the Tick that recorded it. Echo's record of such a refusal holds no state roots, so those are not reported. One that Echo's admission policy refused has a submission and no commit, state root or tick. Echo can keep a durable record of that refusal and gives the binding no name for it, so its reference is not reported. A proposal the binding answered itself was not submitted, and the receipt says so. A commit's projection, and so its result digest and updated basis, is built from the commit the receipt names and not from a read made when the binding answers. A retry after another writer has replaced the content therefore gets its own save's receipt, and its updated basis is stale. The prior revision is not reported for any of them: the binding knows the coordinate a basis was read at, and Echo does not tell it which commit last wrote the site before that. A receipt's evidence is part of what a caller observes, so it falls under the same authority rule as the decision, and the Echo-owned binding has to keep a denial's evidence from telling two cases apart.

The binding does not give Echo the capability a proposal carries. Echo treats an authority grant as an identity: it writes the grant to its log and prints it in the receipts it retains. So the binding sends a digest of the capability as the invocation's authority grant. The host is opened with the digest of one capability in its admission policy, and a test that names no other capability makes its requests under that one.

A proposal runs one Tick, and a Tick is one scheduler pass over the whole host. Echo applies its admission policy in that pass, not when an Action is submitted, and the same pass settles every other submission still pending.

Its tests are in two modules, and a failure means something different in each. The intended contract is [the accepted contract](../../docs/topics/FileAperture.md#the-accepted-contract) in the file-aperture topic, which uses this package as characterization evidence.

### Conformance

`conformance.rs` pins behavior the contract intends and Echo already has. A failure there is a regression. It shows that:

- a save on the basis its writer read commits, and its receipt names the commit the next read is taken at;
- a retry of a save that committed gets the same receipt after another writer has replaced the content, and a save on the updated basis in it is obstructed as stale;
- the receipt of a commit holds the runtime's submission, commit, state roots and tick, and names the receipt Echo retained. They match the coordinates read before and after the save. The receipt of a stale save or a footprint rival names the Tick that refused it, and has no result. The receipt of a save the admission policy refused, and of one the binding never submitted, says which identifiers there are none of;
- a save on a basis the site has left is obstructed as a stale basis, on the runtime's `BasisChanged`. That holds when the site has returned to the same bytes, and when the proposed bytes equal what the writer read or what the site holds now;
- a commit to one site leaves a basis for another site valid;
- an obstruction for a stale basis is recorded history: the worldline advances by one Tick, and every basis stays valid;
- saves to different sites submitted before one Tick share one commit. Of two saves to the same site in that Tick one commits and the other is a footprint conflict, on the runtime's `RejectedFootprintConflict`, and not a stale basis. Which one commits does not depend on which was submitted first: the same save wins in either order of submission;
- a token the host retained no read of the site under is an unknown basis, a different reason from a stale one, and nothing is submitted for it. That covers a token nobody issued and a token issued for another site;
- a host file site the mount declared no binding for is unresolved, for the binding and the reference alike, and nothing is submitted for it. Both report the binding as missing;
- the mount binds each of its files to a causal site of its own, and each file still resolves to it after commits to both. A reading names its causal site, its coordinate and the contract's optic law and optic aperture. After a commit to another site, a reading of an unchanged site is another reading under the same law and optic aperture, and the token read before the commit is still valid;
- two files holding identical bytes are two causal sites. Read at one coordinate, their readings differ in the causal site and in nothing else, and a token for one is unknown for the other;
- a reading the mount's host cached at one coordinate is not served at another, nor for another site that holds the same bytes;
- the binding and the reference give the same decision for a fresh save and for a stale one;
- two writers that read at one coordinate and propose the same bytes are two operations. The first commits and the second is obstructed as stale, right after the first and also after a third writer has replaced the bytes. The reference agrees. When two such operations wait for one Tick, one commits and the other is a footprint conflict, or both settle if they change nothing;
- an operation submitted twice before its Tick, and proposed again after it, is one submission, one commit and one receipt;
- an operation keeps its decision across a restart. A fresh host on the same filesystem WAL, which has read nothing and knows none of the tokens, answers a commit, an unchanged save, an obstruction and a policy denial with the receipt each first got. An operation the first host accepted and did not decide is decided once;
- an operation ID that comes back with other bytes, another basis, another site or another capability is a malformed request for both, and nothing is submitted for it. The binding refuses it after a restart too;
- a request in a contract version neither supports is a malformed request for both. Each supports version 2 and refuses 0, 1 and the largest number. The binding submits nothing for such a request, and it reads the version before the site, the token and the capability;
- a request under a capability the host did not grant is refused by the runtime's admission policy, on its `AuthorityGrantMismatch`, as a policy denial. Submission alone refuses nothing: the refusal is retained after the next Tick's pass, with no outcome beside it. The worldline does not advance, and the basis stays valid for a request under the granted capability. The reference has no such refusal, because it holds no policy;
- the Tick of a request refused that way settles a save another writer had left pending;
- under a capability the host did not grant, a stale basis is answered with the policy denial, because the runtime applies its admission policy before it evaluates the basis. The same request under the granted capability is answered as a stale basis;
- the receipt Echo retains for a commit, and Echo's log, hold the digest the binding sent and not the capability's bytes. The log also holds the proposed bytes of a request Echo refused, because Echo logs a submission before its admission policy reads it;
- Echo returns the request of a save it did not commit. For a save it obstructed on a basis the site left, and for one its admission policy refused, the runtime returns the envelope it witnessed, and the canonical bytes of the invocation in it hold the proposed bytes. The decoded invocation names the grant the save was made under and does not carry the proposed bytes as application input. A fresh host on the same filesystem WAL returns the same bytes, and after a Tick of its own still reports both saves as not committed. Returning a request says nothing about its outcome: the runtime returns one for a save that committed as well;
- a fresh host on the same filesystem WAL holds the saved bytes, still reports the save's outcome and keeps saving, while a second live host cannot open that WAL;
- content above the 64 KiB input ceiling of an authored effect package commits;
- a valid save of the bytes the site holds is `Unchanged`. Echo evaluates it in a Tick and commits it with an empty patch, so the site's other valid bases stay valid and a competing writer then commits on its own. A fresh host on the same filesystem WAL recovers it. In its own Tick such a save is a reader of the site: two of them settle together, and one beside a save that changes the site conflicts with it. The runtime's receipt does not say that a commit wrote nothing. The binding tells it from the content of the read the basis names, after the runtime has decided that the basis still holds.

The tests show that the order of submission does not pick the save that commits. They do not show what does. That is in the runtime's source: the head inbox holds a Tick's Actions under their ingress IDs, each a hash of its envelope (`crates/warp-core/src/head_inbox.rs`), settlement takes them in that order, and the first to claim a footprint keeps it (`crates/warp-core/src/echo_operation/settlement.rs` and `settlement/selection.rs`).

It also pins what a basis token is. The binding derives a token from the causal site, the coordinate of the read (tick, commit and state root) and the content digest. That it is the causal site and not the host file site holds by construction, and no test here can tell the two apart, because each of the mount's files has one host file site and one causal site. It does not mint one for each read:

- two reads at one coordinate reissue the same token, so two writers that read there hold one token;
- reads of unchanged content at different coordinates issue different tokens, and both stay valid until the site is written. For the runtime, validity is a question about history, not token equality;
- a token issued before a restart is unknown to a fresh host until that host reads the site at the same coordinate, which reissues the identical token;
- a token for a coordinate the site left before a restart stays unknown. The host cannot show the token was ever valid, so it does not call it stale.

### Characterization

`characterization.rs` pins where today's Echo, or this test binding, disagrees with the intended contract. Each test passes while its disagreement exists. When one fails, the disagreement moved: rewrite the test as a conformance test or delete it. Do not adjust it to pass. There is one:

- **What a proposal without authority is told.** Intended: a denial that does not disclose whether the host file site is bound, or whether a read of it was retained under the basis token. The witness binding answers an unbound site as unresolved, and a token it retained no read of that site under as unknown, before the runtime reads the capability. That holds for a token nobody issued and for a token issued for another site. It also looks up the operation ID first, so such a caller that names an operation somebody else submitted is told the ID was used. So a caller under a capability the host did not grant can tell four answers apart: three reasons in receipts, and the error for a used ID. The in-memory reference holds no policy and denies nothing, so it neither keeps nor breaks the rule. This disagreement is in the binding and not in the runtime.
