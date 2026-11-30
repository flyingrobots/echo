<!-- SPDX-License-Identifier: Apache-2.0 OR LicenseRef-MIND-UCAL-1.0 -->
<!-- © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots> -->

# Bridge Action byte vectors

These vectors give exact expected bytes or digests for the identities,
digests and retained encodings that phase 2 of
[Authored Operation Effects](../authored-operation-effects.md#phase-2-acceptance-plan)
writes. They pin layouts the owner has not yet approved. If a layout in the
document changes, regenerate the vectors.

They are proposal evidence, not a requirement. Several of them, the `:v1`
digests and receipt digest version 4 beside their `:v2` and version 5
counterparts, show two versions of one format side by side. Echo keeps one
current version of each format (`AGENTS.md`, "One Current Version"), and that
rule prevails over these vectors as it does over the proposal
([version policy](../authored-operation-effects.md#executing-bridge-actions-on-generic-echo)).
[flyingrobots/echo#1037](https://github.com/flyingrobots/echo/issues/1037)
reconciles the formats; no implementation may add a version-dispatch branch
on the strength of these vectors.

- `generate_bridge_vectors.py` builds every value from the layouts written in
  the document. It uses only the Python standard library, lives outside
  `warp-core` and shares no code with it.
- `blake3_reference.py` is a BLAKE3 implementation written from the BLAKE3
  specification. The generator checks it against the official BLAKE3 test
  vectors (lengths 0, 1024, 1025 and 2048) and emits nothing if a check fails.
- `bridge-vectors.json` is the generator's output. Each vector records its
  inputs and the source of its expected value.

Regenerate and check that nothing changed:

```sh
python3 -I docs/architecture/authored-operation-effects-vectors/generate_bridge_vectors.py \
  | cmp - docs/architecture/authored-operation-effects-vectors/bridge-vectors.json
```

## Validity

Each vector is one of two kinds:

- **A, valid instance.** A conforming encoder or evaluator produces these
  bytes from the stated inputs. Every field is either computed from a rule
  the generator implements, or is an opaque identity input (a 32-byte id or
  digest whose preimage is outside this file, such as an invocation digest
  or a patch digest). Declared inputs that no rule fixes are named below.
- **B, framing only.** The bytes check a layout, but they are not a valid
  instance, and no encoder or recovery test may treat them as one.

| Vector                                                                           | Kind | Rules checked, or why it is framing only                                                                                                                                                                                                                                                                                                                                                    |
| -------------------------------------------------------------------------------- | ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `synthetic_scope_node_key`, `synthetic_scope_hash`                               | A    | Decision 1 scope; `scope_hash` as `engine_impl.rs` (BLAKE3 over rule id, warp id, local id)                                                                                                                                                                                                                                                                                                 |
| `value_digest_{node,atom,portal,edge}`                                           | A    | value-digest domains and fields of Evidence                                                                                                                                                                                                                                                                                                                                                 |
| `edge_pair_row`                                                                  | A    | `EdgePairRow` layout (64 bytes); an encoding check, used by no read set                                                                                                                                                                                                                                                                                                                     |
| `read_row_0` to `read_row_2`                                                     | A    | `ReadRow` layout and sort order; the reads a range read and an atom read record (`edict_effects.rs` range read, `node_reads.rs` `record_atom`); an empty range is a range entry with count zero                                                                                                                                                                                             |
| `read_set_digest`, `read_set_digest_empty`                                       | A    | read-set domain, counts and row order                                                                                                                                                                                                                                                                                                                                                       |
| `effect_row_0`, `effect_row_1`                                                   | A    | `EffectRow` layout; the `ReplaceAtom` expected value digest; the edge id is `slot_edge_id` for a mutable source (`content_address_v1.rs:155`)                                                                                                                                                                                                                                               |
| `proposal_image_EBPRP001`, `proposal_identity`                                   | A    | header layout; `read_bytes` and `write_bytes` computed from the charging rules; `steps` and `allocated_bytes` are the rule-derived charges plus the declared program-expression inputs; identity domain                                                                                                                                                                                     |
| `target_set_digest`, `write_set_digest`                                          | A    | target-set and write-set rules, the identity law (no alias, slot edge id) and the footprint of a creating `EnsureEdge`                                                                                                                                                                                                                                                                      |
| `authored_id`, `result_identity`                                                 | A    | their domains and fields                                                                                                                                                                                                                                                                                                                                                                    |
| `bridge_entry_row_not_bridge`, `bridge_entry_row_D_basis_changed`                | A    | `BridgeEntryRow` layout; a whole-frontier `BasisChanged` records the empty read set and zero budget                                                                                                                                                                                                                                                                                         |
| `bridge_entry_row_G_authored`                                                    | A    | `NoProposal` posture; evaluation-only charges of the same reads without emissions                                                                                                                                                                                                                                                                                                           |
| `bridge_entry_row_N_conflict`, `bridge_entry_row_O_committed`                    | A    | `Proposed`, `Derived`; evaluation plus validation charges, both computed from the fixture's accesses; `committed_patch` is an opaque patch digest                                                                                                                                                                                                                                           |
| `bridge_entry_row_K_dangling_reference`, `bridge_entry_row_L_footprint_mismatch` | B    | they reuse the committed proposal's identity and basis, and a deterministic validation cannot both refuse and commit one proposal at one basis                                                                                                                                                                                                                                              |
| `outcome_row_*`                                                                  | A    | `OutcomeRow` layout; outcome, code and authored id only                                                                                                                                                                                                                                                                                                                                     |
| `receipt_digest_v4_same_entries`                                                 | A    | `receipt.rs` digest recipe, version 4; the fixed entry's `scope_hash` is computed. Joint rules: the fixed Action anchors on `f`, disjoint from the bridge's complete footprint, so both entries can be applied together; entries follow ingress order (the generator asserts it); attribution members match entry indices. It is the side-by-side version, which the version policy governs |
| `EPRV0004_record`                                                                | B    | the `EPRV0003` payload is a placeholder, not an encoded provenance entry; the existing decoder refuses it at the event tag (`provenance_codec.rs:163`). A valid payload needs a tick receipt, patch and state hashes consistent with receipt version 5, which the proposal does not specify                                                                                                 |
| `receipt_digest_v5_preimage`, `receipt_digest_v5`                                | A    | the version-4 preimage, then the bridge table (row 0 `NotBridge` for the fixed entry, row 1 the committed row) and the result blob; the joint rules of the version-4 entries                                                                                                                                                                                                                |
| `decision_coordinate`                                                            | A    | the 152-byte layout of `retain_action_decision_coordinate_v1`, binding `receipt_digest_v5`; member index 1 is the bridge entry                                                                                                                                                                                                                                                              |
| `EOACT004_committed`                                                             | A    | `EOACT004` layout; its submission, ingress, row, result and coordinate are the bridge entry's                                                                                                                                                                                                                                                                                               |
| `EOACT004_obstructed_dangling_reference`, `EOACT004_conflict`                    | B    | they reuse the committed Tick's coordinate, whose receipt binds the committed row                                                                                                                                                                                                                                                                                                           |
| `rewrites_v1_fixed_only`, `composition_v1_fixed_only`                            | A    | the `:v1` recipes of `echo_operation.rs`; the fixed tuple and the composite patch are opaque inputs. Side-by-side version                                                                                                                                                                                                                                                                   |
| `rewrites_v2_*`, `composition_v2_*`                                              | A    | Decision 3's `:v2` recipes; members in entry order; the bridge tuple is the committed row's; each Tick has its own opaque composite patch digest                                                                                                                                                                                                                                            |

Declared inputs that no rule fixes, in the generator:

- `PROGRAM_EXPRESSION_STEPS` and `PROGRAM_EXPRESSION_ALLOCATED`. These cover
  the evaluator charges that depend on the program's compiled expressions:
  the address expressions of the two reads, the type validation of the read
  binding (`edict_pure/evaluate.rs:626`, priced by the binding's declared
  type), the expressions that build the two mutation values, and the result
  value. The proposal gives no program text, so the vectors cannot fix them.
  The generator adds them to the charges the rules fix: the three witnessed
  reads, the copied atom value, two emissions (`write_bytes` 73 + 128 = 201,
  `mutations.rs:127`; 280 allocated bytes each, `frame.rs:70`) and each
  emission's empty-map result (`execution.rs:349-350`).

Validation charges are computed, not declared. Evaluation already witnessed
node `a` and its atom, so they cost nothing. The fresh edge slot costs 1 step
and 128 bytes. The fresh endpoint `c` costs 1 step and 64 bytes. The empty
bucket costs nothing, and so does root-warp reachability
(`edict_effects/derive/context.rs`, `checks.rs`).

The opaque identity inputs are not checked for joint consistency with each
other. Two examples: the fixed and bridge evaluation-basis identities of one
Tick, and the composite patch digests.

The committed example's basis: `a` is a mutable node whose atom the proposal
replaces. Its outgoing bucket of `edge_type` is witnessed empty, and `c`
exists. The proposal's `EnsureEdge a -> c` carries the slot edge id
`slot_edge_id(root_warp, a, edge_type)`, so it creates the edge without an
alias. The write set is the atom, the edge and the range `(a, edge_type)`.

Some encodings are out of scope:

- Scoped-validity rows (`DependencyRow`, and the `origin_basis`,
  `dependency_set`, `compared_values` and `changed_dependency` fields) are
  zero in this profile. Phase 2 does not write them.
- Content-address ids, package, program and profile identities, and the
  application-basis value identity already exist and keep their own vectors
  (for example `crates/warp-core/tests/fixtures/content-address-v1/`).

## Status

The planned warp-core test `bridge_encodings_match_independent_vectors` will
compare the production encoders against the kind-A values of this file that
belong to the one current format settled by #1037. Kind-B vectors are layout
checks only. The side-by-side `:v1` and receipt-version-4 values are not
encoder targets. That test does not exist yet. No production encoder has been
checked against these vectors.
