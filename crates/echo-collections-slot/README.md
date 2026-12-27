<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo Collections Slot Codec

`echo-collections-slot` is Echo's own decoder and validator for Ambyte's
`ambyte.collections.artifact/v1` artifacts. The `SlotArtifact` decoder carries the `slot` feature
only. The contract is Ambyte's `docs/design/collections-wire-v1.md`, with
rulings W1-W7, and its schema `docs/abi/ambyte-collections-artifact.cddl`.

The compiler has its own codec. This crate shares no code with it, so the two
implementations check each other through Ambyte's golden vectors
(`tests/fixtures/slot-artifact-vectors.txt`, copied byte-exactly).

`SlotArtifact::encode_outcome(semantics_digest, &outcome)` is the one encoder:
it writes an outcome artifact (admitted or refused) as canonical bytes that
decode back to an equal outcome. It decodes the bytes before it returns them,
so it refuses an outcome that the decoder would refuse or read back unequal,
and a failure that is not a pair of the v1 failure table
(`SLOT_FAILURE_TABLE`). Re-encoding Ambyte's golden
outcome reproduces its bytes (echo#1676).

`SlotArtifact::decode(bytes, max_bytes)` checks these in order:

1. The byte limit, before anything is decoded.
2. `edict.canonical-cbor/v1`, through `echo-edict-canonical`.
3. The envelope, in contract order: version, semantic coordinate, digest,
   then features.
4. The closed record shapes.
5. The cross-field rules that need no target state:
    - support is sorted and unique, and is exactly what the requests or the
      reading's focus observe (W2);
    - mutations are the exclusive requests, in place order;
    - every subject lies under the basis root;
    - the declared limits hold.

It returns the decoded body and the artifact digest: SHA-256 over
`["edict.digest/v1", "ambyte.collections.artifact/v1", artifact]`. Each
refusal has a stable `SlotArtifactErrorKind`. Traversal and content forms
refuse as `UnsupportedFeature`.

Decoding grants no authority. A decoded reading does not make its
observation current. A decoded candidate, or an `admitted` outcome, is not
admission evidence.

## Judgment for Echo

`judgment::judge_slot_artifact` judges one artifact for Echo (echo#1125). It
checks, in order:

1. The package requirement header.
2. The artifact, through the codec.
3. The artifact's semantic digest and features against the requirement.
4. The requirement against the capability offer (ruling W5).
5. Every root occurrence against the offered target profile.
6. The declared limits against Echo's per-operation ceilings,
   `ECHO_SLOT_CEILINGS`.

`SlotOffer::echo()` is Echo's offer: `slot` on `echo.dpo@2`, bound to the
`ambyte.collections@1` lawpack digest. Its `review_json()` equals Ambyte's
`fixtures/lang/collections-slot/echo-collections-offer.json` byte for byte.
The verifier and the lowerer both call this judgment through their own
`collections_slot` modules, so they reach the same verdict on the same bytes.

Support evidence values need runtime state, so admission verifies them
(flyingrobots/echo#1126). The judgment does not. Both components run it at their
request boundary on a slot judgment request (flyingrobots/echo#1455; see their
READMEs). Publishing the capability in the provider package belongs to
flyingrobots/echo#948.

Run the tests with `cargo test -p echo-collections-slot`.

## Bounded traversal judgment

Both providers expose `collections_traversal::judge(source, snapshot, reading, candidate)`.
The caller supplies the resolved operation, mode, focus, basis and limits from
authenticated source, plus independent observations at that basis. The judgment
reconstructs both canonical records under the
[Ambyte traversal contract](https://github.com/ambyte-lang/ambyte/blob/374b58c787b953041fe07f7ae94e6b1f9025550d/docs/design/collections-wire-v1.md#bounded-traversal-profile).
It checks the traversal manifest and feature pair separately from the slot offer.

Supply the complete ordered membership and original key/value pairs. Supply
evidence for each inspected slot, then the range, the immediate owner if
present, and children of removed places in selection order. An empty range
still needs range evidence. Missing owner, unavailable observation and
incomplete coverage have distinct refusals. Equality compares payloads.
When key 7 holds 8 and key 8 holds 9, removing matches for 8 targets key 7
and retains support for key 8.

Success means the bytes agree with those inputs. It grants no observation or
execution authority. The component request route and published offer remain
slot-only. Run `cargo test -p echo-edict-provider-verifier --test collections_traversal`
to exercise the verifier against independently assembled records.

## Membership candidates

Both providers expose `collections_membership::judge(&source, &snapshot, &plan)`.
It checks a typed projection of the
[Ambyte membership plan](https://github.com/ambyte-lang/ambyte/blob/f2b1b93003c1d73b2dc7423f02ac2928db85467b/crates/ambyte-syntax/src/compiler/collections_lowering/membership.rs).
Resolve `Source` independently from authenticated Core, including the operation,
requirement, basis, limits, authored actions and digest of the commit handlers.
The caller supplies the same digest convention for both projections. Echo
compares those identities and does not interpret the handlers.

Supply complete, ordered field extents from one basis in `Snapshot`, including
every nonempty child and every accessed empty field. Supply corroborated
support facts in canonical order. The judgment reconstructs the required
subjects even when iteration returns nothing. It compares reads against the
original entries, charges work before coalescing evidence and orders exclusive
writes by canonical place. Removing an owner with children fails even if the
proposal removes those children. Adding a child requires an existing owner
that survives the proposal. Capacity applies to the final count, so removing
and adding one member of a full collection can succeed together.

Success grants no publication, observation or commit authority. The component
route stays slot-only. Run both native witnesses with
`cargo test -p echo-edict-provider-lowerer -p echo-edict-provider-verifier --test collections_membership`.
