<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# File aperture

**Status:** Current boundary and accepted contract. The contract in [The accepted contract](#the-accepted-contract) is decided and implemented in part; [What exists today](#what-exists-today) says which part.
**Depends on:** [WARP optics](WarpOptics.md) for what a reading is, and [Obstructions](Obstructions.md) for what a typed refusal is.
**Related:** [Runtime constellation](RuntimeConstellation.md) owns the ownership map this page's boundary sits in, and the condition that retires the WARP DRIVE scaffold. [How the file-aperture contract names files](../architecture/file-names.md) is the accepted design for names. It is not implemented, and nothing on this page describes it as current.

A file aperture lets a host that works in files read content Echo holds as causal history, and propose changes to it. The host sees files, bytes and saves. Echo sees sites, readings and admitted operations. This page records how one becomes the other.

The decisions here were made by the owner on [the identity question (#447)](https://github.com/flyingrobots/echo/issues/447#issuecomment-7937243892) and [the contract boundary question (#719)](https://github.com/flyingrobots/echo/issues/719#issuecomment-7937250168).

## Ownership

| Part                                                                       | Owner                                            |
| -------------------------------------------------------------------------- | ------------------------------------------------ |
| The pure contract, its in-memory reference and its trusted runtime binding | Echo                                             |
| FUSE presentation and host I/O                                             | WARP DRIVE, which receives an application handle |

WARP DRIVE is the first confirmed external consumer. No confirmed consumer needs a cross-process or non-Rust transport.

Filesystem I/O, scheduling and WAL mechanics stay outside the pure contract crate. The number and order of internal WAL records are implementation details.

## The translation law

Three identities are kept distinct.

| Identity       | What it identifies                                                                              |
| -------------- | ----------------------------------------------------------------------------------------------- |
| Host file site | A local object within its host aperture                                                         |
| Causal site    | The logical target of an operation                                                              |
| Optic reading  | A projection of a causal site at one worldline coordinate, under one optic law and one aperture |

A **host file site** carries the evidence it was identified by. Platform-stable evidence and path-bound evidence stay distinguishable, and a path alone grants no authority.

A **causal site** is what an operation is about. Echo can represent one as a node and a content attachment. That representation is Echo's and is not imposed on other runtimes.

An **optic reading** is what a host holds after a read. Two readings of the same causal site at different coordinates, or under different laws or apertures, are different readings.

The law that connects them:

1. A host file site resolves to a causal site through an explicit, scoped binding.
2. The binding is reproducible within its declared context.
3. A missing, ambiguous or invalid binding produces a typed obstruction.
4. The resolved site is projected at the requested coordinate under the named optic law and aperture, and the witness basis of that projection is retained.
5. Equal paths do not establish causal identity. Equal bytes do not establish causal identity.
6. Reusing a cached reading across coordinates, laws or apertures requires demonstrated equivalence.
7. Basis tokens are opaque to the host. The aperture decides whether one is valid.

The contract crate keeps the three identities as three types: `FileSiteId` inside a `FileBindingScope`, `CausalSiteId`, and a `FileContentProjection` whose `FileReadingKey` names the causal site, the coordinate, the optic law and the optic aperture. The "aperture" in rules 4 and 6 is the aperture of an optic, the bounded part of a site a projection covers. It is not the file aperture this page is named for.

The in-memory reference keeps rules 1, 2, 3, 5, 6 and 7, and keeps rule 4 in part. The tests are the shared cases in `crates/echo-file-aperture/src/conformance.rs`, and `file_aperture_tests.rs`, `binding_tests.rs`, `transition_tests.rs`, `binding_model_tests.rs` and, for rule 7, `basis_tests.rs` in `crates/echo-file-aperture/tests/`:

| Rule | What the tests show                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ---- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1    | A declared binding resolves, and a save through it commits. An aperture refuses a binding declared for another scope, and a binding of a second host file site to a causal site that has one, or had one that ended. Only an explicit transition moves a binding to another host file site.                                                                                                                                                                                                                                      |
| 2    | A host file site resolves to the same causal site after a save through it, and after a binding, an observation and a save for another site. Declaring one binding twice is one binding. A binding declared again after it ended resolves to the same causal site, which holds what it held.                                                                                                                                                                                                                                      |
| 3    | A host file site with no binding, with one that ended, with two candidate bindings, or with a binding to a causal site that holds nothing is unresolved. The aperture does not fall back to the path, and it chooses neither candidate, also when the site was already read through the first.                                                                                                                                                                                                                                   |
| 4    | In part. A reading names its causal site, coordinate, law and aperture, and two apertures give two readings one name only when they were opened in one scope and have seen the same changes, when the readings are equal. A caller cannot ask for a coordinate, a law or an aperture: `projection` reads at the aperture's current coordinate, under the contract's one law and one optic aperture. No test here shows a witness basis being retained. The runtime binding retains the evaluation basis Echo named at each read. |
| 5    | The same path in two scopes resolves to the causal site each scope's binding names, and a binding from one scope is refused in the other. Two causal sites holding identical bytes, read at one coordinate, yield readings that differ in the causal site and in nothing else, and a token for one is not a token for the other.                                                                                                                                                                                                 |
| 6    | A cached reading is served for the key it was taken under and for no other: not at another coordinate, where the bytes are the same, and not for another causal site, law or aperture. Declaring a binding, ending one and moving one each move the coordinate, so a reading cached before any of them is not served after it. The contract defines no way to show equivalence yet, so nothing is reused.                                                                                                                        |
| 7    | A token is accepted because the aperture issued it, and for nothing it is made of. A token derived correctly with the public `FileBasisToken::derive`, for a coordinate nobody read the site at, is unknown. One read through a binding that ended is stale once the binding is declared again, and one read before a transition is stale after it. The rules under [Opaque bases](#opaque-bases) are tested against the reference, and against the runtime binding in `tests/file-aperture-host-consumer/conformance.rs`.       |

The crate's [Sites, bindings and readings](../../crates/echo-file-aperture/README.md#sites-bindings-and-readings) describes the types. Two things are decided there and not here. A binding's scope is the aperture a host opens, so a request names no scope. And no equivalence between readings is defined, so a cached reading is never reused at another coordinate. The aperture's word that a basis is still valid would be the evidence for one, and no request asks for it alone.

### Binding lifetimes

A binding is a versioned relationship with a witnessed lifetime. The owner ruled this on 2026-12-22, and the ruling is quoted on flyingrobots/echo#1760. The in-memory reference ends a binding, and moves one through a transition that a host asks for. The runtime bindings do neither: they declare theirs once. No implementation permits aliases, and the restrictions described below stay until a replacement keeps every rule here: "Keep the current conservative reference restrictions until a replacement implementation satisfies these invariants."

What is ruled for each event, beside what the reference does today:

| Event              | Ruling                                                                                                 | The reference today                                                                                                                                                                                                                                                                   |
| ------------------ | ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Rename             | Causal identity is preserved when continuity is established.                                           | A file identified by a platform identity keeps its host file site, and so its binding. One identified by its path alone is another host file site at another path. A declaration that binds that site to the file's causal site is refused, and a transition moves the binding there. |
| Atomic replacement | The new host object may represent the same logical content, through an explicit witnessed transition.  | A new object with a platform identity of its own is another host file site. A declaration that binds it is refused, and a transition moves the binding there. At a path-bound site, the new object's bytes are read as an external change.                                            |
| Hard link          | Aliases are permitted only with demonstrated coherent logical content authority.                       | Two names for one object are one host file site under a platform identity. Under paths they are two, and the second is refused. No alias is permitted, because nothing demonstrates coherence.                                                                                        |
| Identity upgrade   | The prior evidence is preserved and the transition is recorded.                                        | A file that gains a platform identity is another host file site, and a transition moves the binding there. An upgrade to evidence that is not stronger is refused. The records of both bindings and of the transition are kept.                                                       |
| Rebinding          | The affected outstanding bases and cached readings are invalidated, unless equivalence is established. | Kept. A transition makes every basis read before it stale, and moves the coordinate. A second binding of one host file site to another causal site makes the site ambiguous, and it then resolves to neither until one of the two has ended.                                          |
| Unbinding          | The relationship ends. Its historical evidence and the causal content are retained.                    | Kept. `end_binding` ends the version of a binding it is given, and the aperture keeps its record and the causal content. A basis read through it is stale once the binding is declared again. The causal site is still refused to every other host file site.                         |

One rule holds for all of them: "No implicit rebinding based solely on matching path names." The reference moves no binding and declares none again by itself. A host file site at the path of a bound one is not bound to that one's causal site. A path-bound host file site is its path, though, so another file that appears at that path is read through the binding the path already has.

What this topic reads the ruling as asking of an aperture and of a host:

- **What an aperture retains.** The record of each binding that ended, each transition with both host file sites and the strength of the evidence for each, and the causal content, which a change to a binding does not touch. The ruling states no bound for the records.
- **What a host guarantees.** That two host file sites are one file, when it asks for a transition between them. The aperture reads host evidence and cannot check that. What counts as established continuity is not settled further than this.
- **Bases and cached readings.** No way to show equivalence is defined, so until one is, the end of a binding or a transition invalidates every basis and every cached reading taken through the binding it changes.

What the reference records of a binding is a `FileBindingRecord`: the binding, its version, and the coordinates its declaration and its end moved the aperture to. A version counts the bindings of one causal site, from one. A host learns it when it declares the binding and names it to end the binding, so a late repeat of that request does not end a later version. The record of an ended binding stays readable for as long as the aperture lives, also after the binding is declared again. An operation decided before the end keeps its decision, and a retry gets the receipt it first got. A basis read through a binding that ended is reported as stale and not as unknown, because the aperture can still name the revision it was read at. The ruling asks for it to be invalid, and which of the two reasons it gets is the reference's choice. The tests are in `crates/echo-file-aperture/tests/binding_tests.rs`.

A binding moves through `move_binding`. It is one operation for three events, each of which gives a file another host file site: the file is found at another path, another object took its place at its path, or the host identifies it by stronger evidence. The host says which event it was and names the version to end. The event is the host's claim, and the aperture does not check it against the paths. The transition is one change, with one coordinate: the version it ends holds until there, and the version it begins holds from there. So there is no coordinate at which both host file sites are bound, or neither. The causal site keeps its content and its count of versions goes on.

- **The record.** A `FileBindingTransition` names the event, the scope, the causal site, both host file sites with the strength of the evidence for each, both versions and the coordinate. A host file site is a digest of the evidence that identified it, so the record keeps that and not the evidence itself. It shows no path, and one identified by a platform identity does not depend on a path at all. Each of the two versions keeps its `FileBindingRecord`.
- **Strength.** A platform identity is stronger than a path, and two pieces of evidence of one kind are equally strong. The aperture reads the strength from the evidence and not from what the host says of it. An identity upgrade has to be to stronger evidence. The other two events may be to weaker evidence, and the record shows it.
- **Ambiguity.** A binding does not move from a host file site that holds more than one, because the one left behind would then resolve and nobody decided between them. It does not move to a host file site that holds any. The host ends the bindings that are wrong first.
- **Moving over a bound file.** The host first moves the displaced file's binding to where that file is now, or ends it when the file is gone, and then moves the other. These are two changes, and at the coordinate between them the host file site is unresolved. The README says what a host does when it ended the binding and the file turns up after all.
- **Bases and operations.** A basis read before is stale through the new host file site, also after a second transition back, and gets the answer for an unresolved site through the old one. An operation decided before keeps its first receipt. The host file site is part of an operation's input, so a retry names the old one. The same operation ID at the new one is a malformed request.
- **Repeats.** A transition that names a version which is no longer held changes nothing. So one that arrives again does nothing, also after the binding came back. A host whose first answer was lost finds it as the transition of that causal site that ended that version. If there is none, or it names another event or other host file sites, the request was not carried out.

These are the design of flyingrobots/echo#1768. The ruling asks for an explicit witnessed transition and does not say how an ambiguity or weaker evidence is treated. The tests are in `transition_tests.rs`, and `binding_model_tests.rs` compares random sequences of all these steps with a model of the rules. Both are in `crates/echo-file-aperture/tests/`.

Two things the ruling does not mention are how flyingrobots/echo#1767 reads it, and not the ruling:

- A host file site can be declared to another causal site after its binding ended, because a declaration is explicit.
- When an ambiguity ends, an old basis read through the binding that survives is valid again if its site was not written, because that binding never ended.

Why a second host file site is refused today: a save through the first leaves the second's file unwritten. An observation through the second then carries the old bytes, the aperture reads them as an external change, and the old bytes replace the save. The restriction prevents that lost save. It outlives the binding for the same reason: otherwise a host could move a binding by ending it, without the transition the ruling requires. A transition does not lift it: the old host file site is no longer bound when the new one is. A host that observes the new file before it has written the last save to it still puts the old bytes back, as with any observation. The owner ruled that it is not to be read as a permanent rule of one host file site for each causal site.

Tests that pin today's restrictions are `a_causal_site_is_bound_to_one_host_site_and_a_second_is_refused`, `a_host_site_with_two_candidate_bindings_is_unresolved_and_neither_is_chosen` and `a_host_site_with_no_binding_is_unresolved_and_the_path_is_no_fallback`, at `94e49c8c5b4c` in `crates/echo-file-aperture/tests/file_aperture_tests.rs`.

The ruling requires an explicit transition for a replacement and for an identity upgrade. For a rename it requires established continuity. That a rename to another host file site also goes through an explicit transition is the design of flyingrobots/echo#1768 and not the ruling. No task permits aliases. Refusing every alias is consistent with the ruling, and no host needs one yet.

## Representation

The contract is a versioned, in-process Rust API. A consumer links it directly and uses its types.

A consumer depends on it through a Git dependency pinned to a revision. Publication and the compatibility policy are decided under [package publishing and versioning (#523)](https://github.com/flyingrobots/echo/issues/523).

No wire format is defined. One is added when a concrete consumer requires it.

Domain semantics, runtime admission and durable settlement are established before any transport is standardized.

## The accepted contract

This section is the contract the owner accepted. It is implemented in part. [What exists today](#what-exists-today) lists what is, and where today's code disagrees.

### Validate before comparing bytes

- A clean handle, one the host never staged a write on, needs no proposal.
- Every explicitly staged proposal has its basis validated, including when its bytes equal the content the writer read or the content the site holds now.
- A proposal on a stale basis is obstructed. That includes a site that changed and returned to the same bytes.
- A valid proposal whose bytes equal the current content is `Unchanged`. It leaves every competing writer's valid basis valid.
- Recording a decision need not advance the content revision.
- Admission enforces all of this itself. There is no window between a check and a submission.

### Opaque bases

- Several tokens may be valid for one site at the same time.
- A change to an unrelated site leaves a basis valid.
- A basis known to be stale is distinguished from one that is unknown or cannot be verified.
- After a restart, a basis is valid only on evidence the runtime can recover.
- What a second read at an identical coordinate issues is specified and tested. It issues the same token again.

The in-memory reference keeps each of these except the one about a restart, which it does not have: it holds nothing when it is dropped. The tests are the shared cases in `crates/echo-file-aperture/src/conformance.rs`, and `crates/echo-file-aperture/tests/basis_tests.rs` for what only the reference does. The runtime's are in `tests/file-aperture-host-consumer/conformance.rs`.

### Typed outcomes

A proposal has one of three decisions: `Committed`, `Unchanged` or `Obstructed`.

An obstruction keeps its reason. The reasons include a stale basis, an unknown basis, a footprint conflict, a policy denial, missing evidence and an unresolved site.

A malformed request, an infrastructure failure and an indeterminate settlement are each distinguishable from a definitive refusal.

### Identity and retries

A logical operation ID, a runtime submission ID and a commit ID are three different things.

Reusing an operation ID with different input never silently succeeds.

The owner ruled on 2026-12-23 that an operation is named by a session and a number in it, with explicit acknowledgement. The evidence is under flyingrobots/echo#1765. The rules follow. What the in-memory reference can show of them has a shared case in `crates/echo-file-aperture/src/conformance.rs`, or a test in `file_aperture_tests.rs` or `session_tests.rs` in `crates/echo-file-aperture/tests/`. It has no storage, and the one policy it has is the authority it can be bound to, so what a rule says beyond those is not tested there:

- **Who issues it.** The aperture issues the session, `FileSessionId`. The caller numbers its operations in it from one, because only the caller knows whether two requests are one save sent twice or two saves. Together they are the `FileOperationId`.
- **What a session is.** A mechanism of this protocol and nothing else. It confers no authority: an aperture that enforces a policy decides by the capability who may use, acknowledge in or close a session, and never by who can name it. It is not a worldline, a writer or a basis. Its identity is never issued twice, across restarts too. An aperture without storage is told which life of it this is, `FileApertureIncarnation`, by a host that never uses one twice.
- **Opening one.** The issuer opens a session, writes its identity down and confirms it, and only then proposes anything in it. The number of live sessions is bounded. When every one is taken, one that was never confirmed gives way, because nothing was decided in it and its issuer may never have heard of it. When every one is confirmed, the aperture refuses to open another. It never takes a confirmed session away to make room.
- **Acknowledgement.** Each proposal says up to which number its caller is finished with the session. A caller acknowledges an operation only once it has durably recorded everything it needs of the answer. An acknowledgement that covers an operation that was never decided, or the one proposed, is a malformed request. One that arrives late takes nothing back.
- **Closing one.** An issuer that is finished with every operation closes the session. An issuer that gives up on an operation it cannot get decided does the same, once it is finished with the others. With storage, a close is durable before its place is given to another session. A host may close a session whose issuer is gone for good. That gives up the outcome of every operation the issuer still waited for: if it comes back, it is answered `OutcomeUnknown`. Nothing closes a session to make room.
- **What makes it unique.** An ID is unique across the aperture, not for each site. The aperture guarantees the session is, and the caller guarantees that it never uses one number of a session for two different inputs. A caller that has lost its last number opens another session. Reuse with different input is refused while the decision is remembered, and is `OutcomeUnknown` afterwards. It is never decided.
- **What an operation is.** One ID with one input, which is every other field of the request but the acknowledgement: the contract version, the capability, the site, the basis and the bytes. Two writers that read the same content and propose the same bytes under two IDs are two operations and get two decisions. The second is obstructed as stale.
- **Scope of a retry.** A retry is the same ID with the same input. It is answered with the decision the operation first got, and nothing is decided or written a second time. That holds for an obstruction too: a retry of an obstructed operation returns the same obstruction, even when the aperture would now decide the proposal differently.
- **What a denied request is.** An authorization attempt, and not an operation. The owner ruled on 2026-12-23: "Distinguish authorization attempts from admitted operations. A denial is stable within its authority context and cannot reserve, consume, acknowledge or advance another caller's operation sequence. Preserve one settlement per admitted operation. Session identity alone conveys no authority." So a denied proposal takes no operation ID, also when it names one, and that ID can still be used for an operation. Its acknowledgement is not taken, and it uses no room in a window. The denial depends on the capability that was claimed and on what the host granted, and on nothing else, so the same request gets it again for as long as those are the same. It is not the settlement of an operation, so the rules here on retries and forgotten decisions do not cover it. A caller must not count a denied number as finished. Nothing settled it, so an acknowledgement that covers it is malformed, and the caller gives that number to its next proposal. An operation that was submitted with authority is another matter. If the host grants another authority before its Tick, the runtime refuses it as a policy denial. That is the one settlement of an admitted operation, it holds after the grant is back, and its receipt names a submission, which a denial never does. The reference keeps the rule when it is bound to an authority, and the Echo-owned binding keeps it. The test binding does not: it records a denied proposal under its operation ID and answers it from that record afterwards.
- **How a duplicate is detected.** The aperture keeps, for each remembered ID, the contract version, the capability, the site, the basis, a digest of the bytes and their length, with the decision. A proposal whose ID it remembers is compared with that record before anything else is decided. An aperture that enforces a policy answers a caller without authority with the denial before that comparison, as "Capability or session" under [Requests and receipts](#requests-and-receipts) says. The contract version is still read before either.
- **Reuse with different input.** The same ID with another capability, another site, another basis or other bytes is a malformed request. It is never answered with the earlier success, nothing is decided for it, and the record of the first decision stays as it was. So, while the aperture remembers the ID, a request under another capability is never told what the first one was told. The aperture can only refuse a reuse while it remembers the ID, which is why uniqueness is the caller's guarantee and not something the aperture enforces.
- **Retention.** The aperture remembers every decision its caller has not acknowledged. It forgets no other to make room. A session has a window: an operation numbered further past the last acknowledged one than the window is wide gets no decision, `WindowFull`, and can be proposed again under the same ID after an acknowledgement. So at most sessions × window decisions are kept, with one acknowledgement for each session and one counter. The in-memory reference holds 16 sessions of 64 unless it is built with other numbers. A proposal that got no decision is not remembered.
- **After a decision is forgotten.** The rule is under [Forgotten decisions](#forgotten-decisions).

A caller retries when a proposal ended with no decision and it cannot tell whether the save landed. Until it acknowledges the operation, the retry gets the decision the first submission reached, if it reached one.

#### Forgotten decisions

An operation's settlement does not change because an aperture forgot it. The owner ruled on 2026-12-22 that this table is normative. The ruling is quoted on flyingrobots/echo#1756.

| Condition                          | Result                    | The reference today                                                                                                     |
| ---------------------------------- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Known operation, identical request | Replay original decision  | Kept.                                                                                                                   |
| Known operation, different request | Reject identity reuse     | Kept, as a malformed request.                                                                                           |
| Provably new operation             | Evaluate                  | Kept. A number that is not acknowledged and has no record was never decided.                                            |
| Forgotten decision, recoverable    | Recover original decision | Does not arise. The reference has no history to recover a decision from. The runtime binding keeps it, from Echo's log. |
| Forgotten decision, unrecoverable  | `OutcomeUnknown`          | Kept, for an acknowledged number and for a session that is closed or of an earlier life.                                |

A forgotten operation is not evaluated again merely because its record expired. `OutcomeUnknown` is the answer when the original decision cannot be established. This topic reads the ruling as meaning that `OutcomeUnknown` is not a refusal: it says nothing about what the original decision was. A new attempt after a definitive refusal is a new operation and gets a new operation identity.

`OutcomeUnknown` is not a decision and not a malformed request. Nothing was submitted for the proposal it answers. A caller that keeps the rules above sees it for an operation it still waits for in two cases: an aperture without storage was started again, or somebody else closed its session. A caller must not read it as a refusal. The operation may have committed, and proposing the same content under a new identity can then write it twice.

An aperture with storage has more to keep, which a model of the protocol found and flyingrobots/echo#1765 records. The reference has no storage, so nothing here tests them:

- A decision, its record and the session's acknowledgement at that point become durable in one step. If the acknowledgement does not, a restart brings back more records than the window holds.
- An acknowledgement is durable before the records it covers are dropped. If a record goes first, a restart finds no record of an operation that is not acknowledged, and decides it a second time.

Echo's runtime meets both by dropping nothing. A submission carries its operation as an [occurrence](../spec/canonical-inbox-sequencing.md#decision-8-a-host-binding-can-issue-occurrences), and the runtime keeps every submission it accepted and what it decided. An operation its log does not hold was therefore never submitted, and it needs no acknowledgement to know that. That is true of a host that has recovered its log and has had no storage failure since. After a failed sync the record of an operation can be in the log while the host no longer shows it, so a binding must answer `OutcomeUnknown` there and not that the operation is new. The two rules bind whatever first drops a submission from the log, and any binding that keeps records of its own beside it.

### Requests and receipts

A request accounts for the contract version, the operation ID, the capability or session, the site, the requested revision, the basis and the proposed bytes.

How a content request accounts for each. The tests are the shared cases in `crates/echo-file-aperture/src/conformance.rs`, and `crates/echo-file-aperture/tests/file_aperture_tests.rs`, unless a rule says otherwise:

- **Contract version.** A request names the version of this contract it was written against. The version is a number, and this is version 2. An aperture reads it before anything else in the request, because nothing else in a request of another version has to mean what the aperture takes it to mean. A request in a version the aperture does not support is a malformed request. It is an error and never an obstruction, and nothing is decided or remembered for it.
- **Capability or session.** The session here is one that grants authority. It is not a `FileSessionId`, which confers none. A request names the authority it is made under, as an opaque reference that whoever grants authority issued. Authority is never deduced from a path, and holding an aperture confers none by itself. A request refused for its authority is `Obstructed` as a policy denial, which the runtime binding's conformance tests pin for a grant the runtime did not admit. The capability is part of an operation's input, so a retry under another capability that gives authority is refused as a reused operation ID. One under a capability that gives none is denied before that. `FileCapabilityRef` does not print its bytes, because a reference to a session that grants authority can be enough to act under it: its `Debug` output is the same for every value, and it has no `Display`. That guards the type's own output. It does not reach a runtime that is handed the bytes, so the test binding gives Echo a digest of the capability and its conformance tests show that Echo's log and the receipt Echo retains hold the digest and not the capability. The owner ruled on 2026-12-22 what a caller without authority is told: "A caller without the necessary authority receives a denial without learning whether the requested resource exists. The implementation may perform internal work in whatever order is appropriate. The observable outcome must respect the authority boundary." Echo owns policy evaluation. The ruling is quoted in full on flyingrobots/echo#1752. For a proposal the ruling means the denial is the same whether or not the host file site is bound, whether or not the aperture retained a read of that site under the basis token, and whether or not the session and the operation ID it names were used. The Echo-owned binding keeps that for proposals: it asks Echo's policy whether it admits the claimed capability before it looks at anything else but the contract version. The answers are equal, and the time they take may differ. Two gaps are left, and one accepted rule that would conflict:
    - The test binding answers a proposal for a site the mount does not hold, one on a token it retained no read of that site under, and one that reuses an operation ID, before the runtime sees the capability. Two characterization tests pin that, and that it records a denial under an operation ID, as disagreements.
    - A read names no authority. `projection` takes a host file site and nothing else, in the reference and in both bindings, so any caller learns whether a site is bound and is handed its bytes and a valid basis token. The reference's `resolve` and `verify_materialization` name no authority either, and each tells any caller whether a site is bound. The rule covers reads, as below, and nothing keeps it for one. No test pins this, because there is no request to make under another authority. The contract's types can answer a read with a denial, and no aperture in Echo gives one.
    - The rule that would conflict: a proposal whose operation ID the aperture remembers is compared with that record before anything else is decided, under [Identity and retries](#identity-and-retries). An aperture that enforces a policy must not let that comparison tell a caller without authority that an ID was used. This topic reads the ruling as settling which rule governs what such a caller observes: the denial comes before that comparison. The Echo-owned binding and a reference that is bound to an authority deny first. The test binding compares first, from Echo's log, which is part of the gap in the first item. A reference that is not bound enforces nothing and compares first for every caller.

- **Authority to read.** The owner ruled later on 2026-12-22 that the rule above covers reads: "Capability-first applies to reads as well as saves." and "The absence of a current read policy does not exempt reads from the authority model." The ruling is quoted in full on flyingrobots/echo#1752, which tracks the work. The runtime can answer a read under a grant, as "What the runtime offers a read" below says. No aperture uses it yet. The contract has the answers for reads and the shared cases about them, and no aperture in Echo enforces a policy to give them under.
    - **How a read carries authority.** A capability-scoped aperture or session can supply it. The authority is then the grant the aperture was scoped to, and not the fact of holding it. Naming a capability on each read is optional. A proposal still names its own, and the owner ruled on 2026-12-23 that it has to agree with the authority its handle is bound to. The Echo-owned binding is opened with one capability, and Echo's policy admits that one and no other, so a proposal that claims another is denied.
    - **Discovering a site and reading it are separate authorities.** A caller that may discover a site and may not read it can be told that the site exists. A caller that may not discover it gets a denial that is the same for a site that is absent and for one it may not reach. Metadata and enumeration follow the same rule, so a listing does not reveal such a site by an entry, a count or an error.
    - **What each authority shows.** The owner ruled on 2026-12-23 that a grant without capabilities shows nothing about existence, one to discover shows presence or absence within its scope, one to read content shows the authorized content, and both show both. "A grant containing no capabilities should continue to confer no capabilities." Neither implies the other. In the contract's types, for a site within the scope of the grant:

        | The grant gives         | `resolve`, file there | `resolve`, none there | `projection`, file there | `projection`, none there |
        | ----------------------- | --------------------- | --------------------- | ------------------------ | ------------------------ |
        | Neither                 | `Denied`              | `Denied`              | `Denied`                 | `Denied`                 |
        | To discover             | The causal site       | `Absent`              | `ContentDenied`          | `Absent`                 |
        | To read content         | `Denied`              | `Denied`              | The reading              | `Denied`                 |
        | To discover and to read | The causal site       | `Absent`              | The reading              | `Absent`                 |

        Outside its scope every grant gets `Denied`. The two rows that a caller could misread are deliberate. A caller that may read content and not discover is not told that a file is absent, so its denial does not say which of the two it is. And one that may discover and not read is told by `ContentDenied` that a file is there, which `resolve` would tell it as well. The causal site is an identity that whoever owns the history issues. It says nothing of the content.

    - **What a denial carries.** Nothing: not the site, not a reason and not whether a file is there. It is one value, and it prints the same each time. What a caller knows of its own grant can still tell it something. One that knows that the grant covers the site and lets it read content can infer from a denied read that nothing it could read is there. That follows from the ruling: such a caller gets the content of a file that is there, and is told of no absence.
    - **An unresolved site is another answer than an absent one.** `Unresolved` says that the aperture cannot tell which causal site is meant, and an aperture without a policy tells it to every caller. An aperture with a policy answers a caller that may discover with `Absent` when no binding is held for the site or the binding names a causal site that holds nothing. It answers that caller `Unresolved` when more than one binding is declared, and every other caller with the denial. This is how the topic reads the ruling, which names presence and absence and no third case.
    - **A read that storage failed.** `StorageFailed` is an error and tells no absence. Authority is decided first, so a caller without it gets the denial also when storage has failed. A caller that may read content and not discover gets the denial when the aperture knows that the file is absent, whatever else failed. So `StorageFailed` tells that caller that the aperture did not know the file to be absent. The detail of the error names neither the site nor whether it is bound.
    - **Room for more.** The contract leaves room to grant authority to discover a site, read its metadata, read its content, propose, inspect historical evidence and retrieve a rejected proposal, each apart from the others. The contract's types have answers for the authority to discover and to read content, and they name a capability only on a proposal. The runtime has a grant to read content, and is to have one to discover under flyingrobots/echo#1794. This topic reads the ruling as also asking that no interface assume one of them implies another.
    - **Echo enforces it.** An application or a mount does not evaluate the policy.
    - **What the runtime offers a read.** `TrustedRuntimeHost::read_atom_under_grant` in `warp-core` takes the identity of a grant, a writer head and a node. It returns the node's atom, the evaluation basis of the read and the grant's identity, and the bytes and the basis are of one state. The grant is the `EchoBoundedReadGrantV1` the host installed with its policy, as [the direct read](../architecture/one-admission-path.md#the-direct-read-of-one-atom) describes. That section also says how long a proposal can be made on the basis, which is not always until the site is written, and what the read answers after the log failed. Another grant, a node the grant does not list, a grant without `ReadAtoms`, a node that does not exist and a node that holds no atom all get `Denied`, which carries no reason. So a denial tells no caller that a site exists. A grant cannot carry the authority to discover yet: the [label `Discover`](../architecture/one-admission-path.md#amendment-of-2026-12-23-the-label-discover) is accepted and not implemented. An atom longer than 1 MiB is refused as too large, and only to a caller whose grant covers it. The answers are equal, and the time they take may differ. `admits_authority_grant` says whether the policy admits a grant, for an aperture that has to know before it looks at what a request names. The tests are `tests/file-aperture-host-consumer/granted_read.rs` and `crates/warp-core/src/trusted_runtime_host/granted_read_tests.rs`.

- **Requested revision.** A content request carries no revision of its own. It names the revision it asks to replace through its basis. A basis is the evidence of one read of one site, and that read saw one revision, so a revision carried beside the basis could only repeat it or contradict it. The test is the one for a stale basis: a request on a basis whose revision the site has left is obstructed. No request yet asks for a revision by name, because a read returns the site's current one.
- **Operation ID, site, basis and proposed bytes.** Each is a field of the request, under the rules above.

A receipt reports the disposition, the operation ID, the input and result digests, the prior and settled revisions, the updated basis, an evidence reference and the runtime identifiers that apply.

Evidence that is unavailable is represented as unavailable. Runtime evidence is never fabricated.

How a receipt accounts for each. The tests are the shared cases in `crates/echo-file-aperture/src/conformance.rs`, `crates/echo-file-aperture/tests/receipt_tests.rs` for what the reference marks unavailable, and for the runtime's evidence `tests/file-aperture-host-consumer/conformance.rs`:

- **Unavailable evidence.** Each piece of evidence is a value, or a stated reason there is none. A receipt never leaves a field out.
- **Digests.** The input digest is the digest of the proposed bytes. The result digest is the digest of the content the decision left the site with. A refusal has an input digest and no result digest.
- **Revisions.** A revision names one state of one causal site's content. A site that changed and returned to the same bytes is at another revision. The prior revision is the one the proposal asked to replace, and the settled one is where the decision left the site. They are equal when nothing changed. A refusal settles none.
- **Updated basis.** The basis the next proposal is made on. A refusal has none.
- **Runtime identifiers.** The submission, the commit, the state roots before and after, and the tick. For a refusal the runtime recorded in history, the commit and the tick are those that recorded it.
- **Evidence reference.** It names the record the runtime retained of the decision.

A receipt's evidence is part of what a caller observes. This topic reads the owner's ruling on authority, under "Capability or session" above, as covering it.

### Conformance

Each normative rule above is to have an executable assertion. Shared behavioral cases run against both the in-memory reference and the runtime binding, as that binding lands. The cases exist, in `echo_file_aperture::conformance`, and the reference passes them. The runtime does not run them yet, flyingrobots/echo#1752. The crate's [rules table](../../crates/echo-file-aperture/README.md#running-the-contracts-cases) maps each rule to what asserts it, and names the rules that nothing asserts yet. Tests that describe a current disagreement are kept apart from tests of the intended contract, and each runtime change the contract requires is tracked.

## What exists today

`crates/echo-file-aperture` holds the contract types and `InMemoryFileAperture`, an in-memory reference. It keeps the accepted contract's typed outcomes and not yet the rest:

- a proposal is answered with a `FileContentIntentReceipt` whose `FileContentDecision` is `Committed`, `Unchanged` or `Obstructed`, as the contract requires. An obstruction carries a `FileObstructionReason`, one of the six the contract names;
- a proposal that got no decision is a `FileProposalError`: a malformed request, an infrastructure failure, an indeterminate settlement, an outcome that is not known or a full window. The error type has no variant for a refusal;
- the reference validates the basis before it compares bytes, as the contract requires;
- the reference keeps most of [the translation law](#the-translation-law), and the table there says which rules. It is opened in one scope, it reaches a causal site only through a binding declared to it and not ended, and it answers a proposal for a host file site that resolves to no causal site as `Obstructed` with the unresolved-site reason. Its readings name their causal site, coordinate, optic law and optic aperture. It reads at its current coordinate under one law and one optic aperture, so a caller cannot ask for another and no test shows it taking two readings that differ in either;
- the reference keeps the rules under [Opaque bases](#opaque-bases). It derives a token from a causal site, the coordinate of the read and the content, and a token is valid while its site has not been written since that read and the binding it was read through is held. So several can be valid for a site at once, and a commit to another site leaves them valid. It reports a basis the site has left as stale, one read through a binding that ended and was declared again, or that moved, as stale too, and one it never issued for the site as unknown. It remembers every token it issued, without a bound, and it has no storage;
- the reference decides one proposal at a time, so it never answers with the footprint-conflict or missing-evidence reason. It can be bound to one authority, and then it denies a proposal that claims another;
- a read through the `FileAperture` trait that gives no reading is answered with a `FileReadError`, and a site that does not resolve with a `FileDiscoveryError`, as "Authority to read" under [Requests and receipts](#requests-and-receipts) describes. The reference holds no policy on reads and has no storage, so it answers `Unresolved` with the reason and gives none of the other answers;
- the reference reports six malformed requests: a contract version it does not support, an operation ID reused with different input, a session it never issued, a session its issuer did not confirm, an acknowledgement of an operation that is not settled, and bytes too long to encode, which no 64-bit host can build;
- a proposal carries a `FileOperationId` and an acknowledgement, and the reference keeps the rules under [Identity and retries](#identity-and-retries) and [Forgotten decisions](#forgotten-decisions). It has no storage, so it recovers no decision it has forgotten;
- a proposal carries a `FileContractVersion` and a `FileCapabilityRef`, as [Requests and receipts](#requests-and-receipts) requires. The reference supports version 2 and no other, so every operation it remembers is in that version and no test can show a remembered ID refused for its version. It enforces the capability on proposals when it is bound to one. Otherwise a request under any capability is decided on its basis alone;
- a `FileContentIntentReceipt` accounts for every field [Requests and receipts](#requests-and-receipts) names. The reference has no runtime, so its receipts mark every runtime identifier and the evidence reference unavailable, with that reason. A refusal on a stale basis names the revision that basis was read at. For an unknown basis and an unresolved site there is none to name, and the receipt says so.

`crates/echo-file-aperture-runtime` is the start of the Echo-owned binding. It creates an aperture in a directory, opens it again with everything it accepted, and has the runtime decide each proposal. It denies a proposal without authority before it is an operation, and it submits an operation for an unbound site or on an unknown token too, so Echo's log holds every refusal of an operation. An operation the log holds is answered from it, also when its site is no longer bound. It has no sessions yet, although Echo's log can record them ([Host sessions](WAL.md#host-sessions)). It reads without authority and does not implement the contract's trait, so it does not run the shared cases yet. [Its README](../../crates/echo-file-aperture-runtime/README.md#what-is-missing) lists what is missing, and flyingrobots/echo#1752 tracks it.

`tests/file-aperture-host-consumer/` is a test package that binds the contract to the runtime with `warp-core`'s `trusted_runtime` feature alone. It answers in the contract's decision type and keeps what the runtime retained beside each answer. Its `conformance` tests pin the parts of the accepted contract Echo already keeps. One of those is authority: the binding sends a digest of a request's capability to Echo as the invocation's authority grant, and the runtime's admission policy refuses a grant it did not admit, which the binding answers as a policy denial. Echo applies that policy in the pass of the next Tick and not at submission. It retains the refusal and no outcome, and the worldline does not advance. Another is that a valid save of identical bytes is `Unchanged`: the runtime validates its basis, commits it in a Tick with an empty patch, and leaves every other valid basis for the site valid. No binding compares the bytes before it submits. Another is the translation law: the binding is one mount in one scope, it declares a binding for each of its files, and a reading names its causal site and coordinate. Another is operation identity: the binding gives the runtime a digest of the operation ID and one of the rest of the request, so two operations are two submissions whatever bytes they propose, and an operation sent again gets the receipt it first got, from a fresh host on the same log too. The package's `characterization` tests pin two places where the contract is not kept:

- a proposal under a capability the host did not grant is told that a host file site is not bound, that no read of the site was retained under its basis token, or that the operation ID it names was used, where the contract says it is denied without learning any of them;
- a denied proposal is recorded under the operation ID it names, so the owner of that ID can no longer use it for another input, where the contract says a denial takes no operation ID.

The crate's [runtime binding witness](../../crates/echo-file-aperture/README.md#runtime-binding-witness) lists every test in both groups. A third module, `granted_read`, tests the runtime's own read under a grant, which this binding does not use.

Both are in the test binding, which answers for a used operation ID, a site or a token before the runtime reads the capability, and submits a proposal before anybody reads it. The Echo-owned binding has neither. That a read names no authority at all is a separate gap with no test. The rule for it is recorded under "Authority to read" in [Requests and receipts](#requests-and-receipts), and flyingrobots/echo#1752 tracks it too.

The test binding does not know sessions. It issues none, holds no window and reads no acknowledgement, so it answers neither `OutcomeUnknown` nor `WindowFull`. It also keeps no record of an answer it gives without the runtime: an operation refused for an unresolved site or an unknown token is decided afresh when it is sent again. The Echo-owned binding keeps the record. Sessions belong to it too and are not there yet, flyingrobots/echo#1752.

## Evidence anchors

- Contract types and reference: `crates/echo-file-aperture/src/lib.rs`
- The trait and the shared cases: `crates/echo-file-aperture/src/aperture.rs` and `crates/echo-file-aperture/src/conformance.rs`
- The answers to a read: `crates/echo-file-aperture/src/read.rs`
- Reference behavior: `cargo test -p echo-file-aperture`
- The Echo-owned binding, as far as it is: `cargo test -p echo-file-aperture-runtime`
- Test binding, conformance and characterization: `cargo test --manifest-path tests/file-aperture-host-consumer/Cargo.toml --locked`
- The fixed operation the binding submits: `EchoOperationInvocation::anchored_node_attachment_compare_and_set` in `warp-core`
