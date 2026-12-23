<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Canonical Inbox Sequencing

_Define intent identity and tick-boundary ordering so arrival order does not become causality._

Depends on:

- [WARP Rewrite Scheduler](scheduler-warp-core.md)
- [WARP Tick Patch](warp-tick-patch.md)
- [Merkle Commit](merkle-commit.md)

## Purpose

Echo admits intents from outside the kernel. Arrival order is an observer phenomenon; it must not silently become causal order inside a deterministic tick. The inbox contract turns submitted bytes into content-addressed ingress entries and settles pending work in canonical order.

Retries and shuffled submissions must converge. Submitting the same set of
intent bytes in any order produces the same pending set, canonical tick order,
and committed state when tick membership is held fixed.

Intake is idempotent for automated clients: retrying a submitted envelope
returns the same identity without duplicating ledger state.

## Decision 1: Intent identity is content identity

Two intents are the same when their canonical bytes are byte-identical: `intent_id = H(intent_bytes)`. Sequence numbers, arrival time, and transport metadata are not identity.

Refined by Decisions 6 and 8: a declared occurrence is not transport metadata, and it is part of ingress identity. Local intents keep this rule unchanged.

Refined by Decision 7 for causal intents: the ingress id of an intent that cites causal parents uses a versioned recipe that a plain intent cannot alias.

## Decision 2: Ingress is idempotent per resolved writer head

The pending inbox is keyed by `ingress_id` for the resolved writer head. Re-ingesting an already pending or already committed intent must not create a second live entry.

## Decision 3: Tick membership is a causality boundary

Permutation-invariance claims require the same set of intents to belong to the same tick. If tick membership differs, the causal history differs.

## Decision 4: Pending work is ordered at the tick boundary

For a pending set: deduplicate by content identity, sort by ingress/id byte order, and derive audit sequence numbers from that sorted order. The runtime must not use arrival order, hash-map iteration, thread scheduling, or platform timing.

## Decision 5: Ledgers are append-only; queues are maintenance state

Ingress event records are immutable once committed. Processing an event removes or updates pending membership; it does not delete the historical event.

## Decision 6: An occurrence is part of ingress identity

Decision 1 makes content the identity of a local intent. Continuum separates
_what_ is intended from _which happening_ it is: an `AppliedIntent` has an
`appliedDigest`, and an `OccurredIntent` adds an `OccurrenceRef` whose
`occurrenceKeyDigest = hash({ issuer, localId })`. Two occurrences of identical
content are two acts, and Echo must not collapse them into one submission.

An envelope built with `IngressEnvelope::occurred_intent` carries an
`IngressOccurrence`: Continuum's occurrence key digest and applied digest,
exactly as Continuum computed them. Its ingress identity wraps the content
identity of Decision 1:

```text
content_id = ingress id of the same kind, bytes and causal parents
ingress_id = BLAKE3("echo.ingress.continuum-occurrence.v1\0" || occurrence_key || content_id)
```

The occurrence domain deliberately does not begin with `"ingress:"`. A local
intent hashes `"ingress:" || kind || bytes`, and its kind may be any 32 bytes,
so a domain with that prefix could be reproduced exactly by a crafted local
intent and give it an occurrence's ingress ID.

The submission ID keeps its formula,
`H("echo.intent-submission.v0", worldline, head, ingress_id)`, so it remains
Echo's local submission identity, and attribution and outcome lookup name it
as before. Envelopes without an occurrence keep their ingress and submission
IDs unchanged; a local submission is never matched to an occurrence.

Admission applies Continuum's binding law within the target worldline, which
is the coordinate lineage an occurrence may be admitted to only once:

| Presented again                                                       | Echo's answer                                                                                    |
| --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| Same occurrence key, same content, applied digest and writer head     | Retry: the existing submission (`Duplicate`)                                                     |
| Different occurrence key, identical content                           | A separate submission, decided and attributed on its own                                         |
| Same occurrence key, different content, applied digest or writer head | `RuntimeError::OccurrenceConflict`; nothing is admitted and the existing submission is unchanged |

The admission mapping from `(worldline, occurrence key)` to submission is
derived from retained envelope material. Retained envelopes with an occurrence
use format `EINGR003` (the `EINGR002` layout followed by the two digests);
envelopes without one are still written as `EINGR002`. Restoring witnessed
submissions rebuilds the mapping and refuses two retained submissions that
claim one occurrence. The trusted host refuses to reopen a WAL with missing
envelope material, so a recovered mapping is complete.

`IngressOccurrence::from_occurred_digests` also checks a presented
`occurredDigest` against Continuum's law, SHA-256 of
`{"appliedDigest":"sha256:…","occurrenceKeyDigest":"sha256:…"}`. That check
covers only the relationship between the three digests: it does not
authenticate the issuer, and it does not prove that the applied digest
describes the intent bytes being admitted. Echo does not recompute the
occurrence key; issuer and local id stay with Continuum, which validates them
when it builds the reference. Echo adds no nonce.

Retained occurrence material is immutable. Because the applied digest is not
part of the ingress ID, a restored record can carry the submission ID of an
existing submission with a different applied digest; restore refuses it, as
it refuses two records in one snapshot that disagree, and changes nothing.
Record-only replay (`replay_witnessed_submissions`) restores submissions
without envelopes, so the mapping cannot be known complete. Until their
envelopes are restored, admitting any occurrence on that worldline fails with
`RuntimeError::OccurrenceCoverageUnavailable`: unknown coverage is
not an unused key. Ingress without an occurrence is unaffected.

**Strands inherit occurrences ([#886](https://github.com/flyingrobots/echo/issues/886)).**
A strand's causal past is the prefix it copied at its fork basis
(`ForkBasisRef`: source worldline and fork tick). An act already present in
that past does not become a new act because the worldline changed, so the
occurrence lineage of a strand includes its inherited prefix:

| Presented on the strand                                           | Echo's answer                                                                                                                                              |
| ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Occurrence decided in the inherited prefix, same binding          | `AlreadyPresentInInheritedHistory`, naming the original submission, its head, the fork basis and its receipt when ticketed; nothing is admitted or written |
| Same inherited occurrence key, different binding                  | `RuntimeError::OccurrenceConflict`                                                                                                                         |
| Occurrence absent from the inherited prefix                       | Ordinary admission on the strand                                                                                                                           |
| Occurrence decided on the source after the fork basis             | Not inherited                                                                                                                                              |
| Occurrence accepted on the source but undecided at the fork basis | Not inherited: acceptance before the fork is not part of its causal past                                                                                   |

When a strand forks, live or while recovery replays the fork, Echo records the
submissions its copied ticks attribute. Admission on a strand with no binding of
its own walks the fork ancestry, and an ancestor's binding counts only when its
submission is in that set, so nested forks inherit through every level with
each level's fork tick as the bound. Unknown coverage on an ancestor obstructs
admission. A prefix tick older than attribution does not say what it decided, so
there the evidence is the submission's receipt correlation, from the decision
log the trusted host attests complete (#887): it counts only when it lies on the
ancestor at or before the last tick the child inherits, and a bound submission
without one was not decided. Final graph state is never treated as evidence. (An
occurrence cannot have been decided by such a tick in practice: occurrence
envelopes exist only since #880, and every writer since #873 attributes its
ticks.) A strand registered without forking has no recorded prefix and
obstructs occurrence admission (`AdmissionCoverageUnestablished`): an unknown
causal past is not an empty one. Redelivery returns the same original decision
however the parent advances, and changes no retained receipt on either lane. Reconciling occurrences admitted independently on divergent
branches is a separate merge question.

Decision record: [#880](https://github.com/flyingrobots/echo/issues/880).

## Decision 7: Identity recipes are versioned and unambiguous

The original recipes hash a plain intent as `"ingress:" || kind || bytes` and a
causal intent as `"ingress:causal:v2\0" || kind || len || bytes || count ||
parents`. The causal domain begins with the plain one and a kind is any 32
bytes, so a plain intent can reproduce a causal intent's hash input byte for
byte. That is an **encoding alias**, not a hash collision: the construction is
direct and costs nothing (`a_plain_intent_aliases_the_original_causal_recipe_but_not_the_separated_one`).
The planted plain intent then takes the causal request's ingress and submission
IDs, and the genuine request is treated as its duplicate.

Every envelope now records its `IngressIdentityVersion`:

| Recipe                              | Version                | Domain                                   | Retained as                                |
| ----------------------------------- | ---------------------- | ---------------------------------------- | ------------------------------------------ |
| Plain intent                        | `Original` (unchanged) | `ingress:`                               | `EINGR002` (`EINGR003` with an occurrence) |
| Causal intent, accepted before #885 | `Original`             | `ingress:causal:v2\0`                    | `EINGR002` / `EINGR003`                    |
| Causal intent, new                  | `SeparatedCausal`      | `echo.ingress.causal.v3\0`               | `EINGR004`                                 |
| Occurrence                          | as its content         | `echo.ingress.continuum-occurrence.v1\0` | per content                                |

`EINGR001` to `EINGR003` are retention formats whose identity interpretation is
frozen: they decode to `Original`, including ordinary plain intents, and keep
their bytes and IDs exactly. `EINGR004` is the `EINGR002` layout followed by an
occurrence flag and, when set, the two occurrence digests. Every recipe's input
begins with a domain no other input can begin with, and every later field has a
fixed length or a length prefix; the separated recipe tags parent roles with one
byte over fixed-length receipt references.

Every newly constructed causal intent uses the separated recipe. A causal
request in the original recipe can only name an existing submission; admitting
it as new fails with `RuntimeError::OriginalCausalIdentityNotAdmissible`.
Historical decoding and new admission policy are separate: retained records are
never rejected because a new admission rule would refuse them.

**Transition rule.** A resend of a causal request accepted under the original
recipe arrives in the separated form, with a different ingress id. Exact legacy
matches take precedence over creating a separated submission, so a resend never
becomes a second act:

| Found for the request's original-recipe id on its head                                                                        | Echo's answer                                                                                   |
| ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| A retained submission whose envelope states the same kind, bytes, causal parents, occurrence (both digests) and resolved head | That submission (`Duplicate`, with its original ingress id); staging uses its retained envelope |
| A retained submission whose envelope states something else (an alias)                                                         | Not a retry and no reservation: ordinary separated admission                                    |
| A submission without retained envelope material, or committed ingress without a submission                                    | `RuntimeError::OriginalIngressIdentityUnverifiable`                                             |
| Both a legacy and a separated submission of the same request                                                                  | `RuntimeError::IngressIdentityAmbiguous`                                                        |

The same comparison applies to occurrence retries and to occurrences a strand
inherits. The recipe, the retention layout and this lookup are Echo's own; any
identity version or outcome exposed through Continuum must first be authored in
Continuum's contracts.

Decision record: [#885](https://github.com/flyingrobots/echo/issues/885).

## Decision 8: A host binding can issue occurrences

Continuum is one issuer of occurrences. A trusted host binding whose callers number their own operations is another. Two of its callers can make the same request, byte for byte, and each has to get its own decision, so content cannot be the identity of what they submit.

Such a binding builds the envelope of an executable-operation Action with `echo_operation_action_occurrence_envelope_v1`. It gives an `IngressOccurrence` of its own:

- the occurrence key is a digest, under a domain of the binding's, of an operation identity the binding never uses for two operations;
- the applied digest is a digest of everything the operation is bound to, so that the same operation with other input is a conflict and not a retry.

Everything under Decision 6 then holds without change: the identity recipe, the retention format, the binding law, recovery and what a strand inherits. No encoded form differs by issuer. Echo cannot tell one issuer's keys from another's and does not try, which is why each derives its keys with a collision-resistant hash. An occurrence grants no authority and names no worldline, writer or basis.

`WorldlineRuntime::occurrence_submission` returns the submission that admitted an occurrence on a worldline. The runtime drops no submission it accepted, so when its coverage is complete, an occurrence with no submission was never admitted there. That holds for a host that has recovered its log and has had no storage failure since. When the sync of a submission's record fails, the host takes the submission back, although the record can still be in the log and a later recovery then admits it. Between the two, the lookup finds nothing and the outcome is not known. When coverage is not complete the lookup fails with the errors admission gives, and does not report the occurrence as unused.

An Action without an occurrence keeps Decision 1: its content is its identity.

The first such binding is the test binding of the file-aperture contract, `tests/file-aperture-host-consumer/`, where an operation is a number in a session ([Identity and retries](../topics/FileAperture.md#identity-and-retries)).

Decision record: [#1750](https://github.com/flyingrobots/echo/issues/1750).
