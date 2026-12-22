<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# File aperture

**Status:** Current boundary and accepted contract. The contract in [The accepted contract](#the-accepted-contract) is decided and not yet implemented; [What exists today](#what-exists-today) says what is.
**Depends on:** [WARP optics](WarpOptics.md) for what a reading is, and [Obstructions](Obstructions.md) for what a typed refusal is.
**Related:** [Runtime constellation](RuntimeConstellation.md) owns the ownership map this page's boundary sits in, and the condition that retires the WARP DRIVE scaffold.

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

No executable test covers a binding failure, distinct readings of identical bytes, or cache isolation yet. That coverage belongs to the implementation of the contract below.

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
- What a second read at an identical coordinate issues is specified and tested.

### Typed outcomes

A proposal has one of three decisions: `Committed`, `Unchanged` or `Obstructed`.

An obstruction keeps its reason. The reasons include a stale basis, an unknown basis, a footprint conflict, a policy denial, missing evidence and an unresolved site.

A malformed request, an infrastructure failure and an indeterminate settlement are each distinguishable from a definitive refusal.

### Identity and retries

A logical operation ID, a runtime submission ID and a commit ID are three different things. The contract states the scope of a retry, how duplicates are detected, how long that record is retained, and what happens after it expires.

Reusing an operation ID with different input never silently succeeds.

### Requests and receipts

A request accounts for the contract version, the operation ID, the capability or session, the site, the requested revision, the basis and the proposed bytes.

A receipt reports the disposition, the operation ID, the input and result digests, the prior and settled revisions, the updated basis, an evidence reference and the runtime identifiers that apply.

Evidence that is unavailable is represented as unavailable. Runtime evidence is never fabricated.

### Conformance

Each normative rule above has an executable assertion. Shared behavioral cases run against both the in-memory reference and the runtime binding, as that binding lands. Tests that describe a current disagreement are kept apart from tests of the intended contract, and each runtime change the contract requires is tracked.

## What exists today

`crates/echo-file-aperture` holds the contract types and `InMemoryFileAperture`, an in-memory reference. It keeps the accepted contract's typed outcomes and not yet the rest:

- a proposal is answered with a `FileContentIntentReceipt` whose `FileContentDecision` is `Committed`, `Unchanged` or `Obstructed`, as the contract requires. An obstruction carries a `FileObstructionReason`, one of the six the contract names;
- a proposal that got no decision is a `FileProposalError`: a malformed request, an infrastructure failure or an indeterminate settlement. The error type has no variant for a refusal;
- the reference validates the basis before it compares bytes, as the contract requires;
- the reference answers a proposal for a site it does not hold as `Obstructed` with the unresolved-site reason;
- the reference reports every basis that is not the site's current one as a stale basis, whether it is stale or was never issued. It never answers with the unknown-basis reason;
- the reference derives one token for each generation of a site, so one basis is valid for a site at a time;
- the reference decides one proposal at a time and holds no policy, so it never answers with the footprint-conflict, policy-denial or missing-evidence reason;
- the only malformed request the reference can report is one whose bytes are too long to encode, which no 64-bit host can build;
- a request has no operation ID, and `FileContentIntentReceipt` has no field for runtime evidence.

No Echo crate binds the contract to the runtime. `tests/file-aperture-host-consumer/` is a test package that does, with `warp-core`'s `trusted_runtime` feature alone. It answers in the contract's decision type and keeps what the runtime retained beside each answer. Its `conformance` tests pin the parts of the accepted contract Echo already keeps. Its `characterization` tests pin two places where Echo does not:

- a valid write of identical bytes commits a Tick and makes a competing writer's basis stale, where the contract says `Unchanged`;
- a submission is identified by the bytes of its envelope, so a second writer that read at the same coordinate and proposes the same bytes is answered with the first writer's receipt.

The crate's [runtime binding witness](../../crates/echo-file-aperture/README.md#runtime-binding-witness) lists every test in both groups.

Both disagreements are in the runtime, not in the binding. Closing them needs a runtime change. A binding that reads the current content and compares it before submitting would reopen the window the contract forbids.

## Evidence anchors

- Contract types and reference: `crates/echo-file-aperture/src/lib.rs`
- Reference behavior: `cargo test -p echo-file-aperture`
- Runtime binding, conformance and characterization: `cargo test --manifest-path tests/file-aperture-host-consumer/Cargo.toml --locked`
- The fixed operation the binding submits: `EchoOperationInvocation::anchored_node_attachment_compare_and_set` in `warp-core`
