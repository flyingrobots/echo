<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Echo Collections Slot Codec

`echo-collections-slot` is Echo's own decoder and validator for Ambyte's
`ambyte.collections.artifact/v1` artifacts. It carries the `slot` feature
only. The contract is Ambyte's `docs/design/collections-wire-v1.md`, with
rulings W1-W7, and its schema `docs/abi/ambyte-collections-artifact.cddl`.

The compiler has its own codec. This crate shares no code with it, so the two
implementations check each other through Ambyte's golden vectors
(`tests/fixtures/slot-artifact-vectors.txt`, copied byte-exactly).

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
admission evidence. Echo still has to verify the support evidence and the
basis against its own state. That happens later in the chain:

- flyingrobots/echo#1125 judges the artifacts against a target;
- flyingrobots/echo#1126 executes them;
- flyingrobots/echo#948 publishes the capability offer.

No component or runtime code calls this crate yet, so adding it changes no
component bytes.

Run the tests with `cargo test -p echo-collections-slot`.
