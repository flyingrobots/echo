// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Conformance tests for the read-only WARP graph lawpack (`echo.warp@1`)
//! exposed to Ambyte programs (flyingrobots/echo#1728).
//!
//! Test plan (section 2e):
//! - Lawpack pinning & read-only surface (no mutation intrinsics or write slots)
//! - Golden: Ambyte program reads a known WARP node, traverses outgoing edges,
//!   and reads an attached atom payload deterministically
//! - Edges: empty graph / missing node / zero-edge node; attachment at max byte
//!   bound vs exceeding max byte bound
//! - Known failure modes: out-of-footprint read rejection; lawpack digest
//!   mismatch rejection
//! - Fuzz/stress: bounded traversal over cyclic WARP edges terminates within
//!   declared budget without infinite loops
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, clippy::panic)]

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode,
    CanonicalValueV1 as Value,
};
use sha2::{Digest, Sha256};
use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError, TypedNodeRead};
use warp_core::edict_pure::EvaluationLimits;
use warp_core::{
    make_head_id, AtomPayload, AttachmentValue, EchoOperationAdmissionPolicy,
    EchoOperationApplicationBasisV1, EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy,
    EdgeId, EdgeRecord, EffectPackageHost, EngineBuilder, GraphStore, InboxPolicy, NodeId, NodeKey,
    NodeRecord, PlaybackMode, TypeId, WarpId, WorldlineId, WorldlineRuntime, WorldlineState,
    WriterHead, WriterHeadKey,
};

const INSPECT_PACKAGE_HEX: &str =
    include_str!("../../../lawpacks/echo.warp@1/witness/inspect-executable-operation-package.hex");
const CLOSURE_PACKAGE_HEX: &str =
    include_str!("../../../lawpacks/echo.warp@1/witness/closure-executable-operation-package.hex");
const READ_ATOM_ONLY_PACKAGE_HEX: &str = include_str!(
    "../../../lawpacks/echo.warp.atom@1/witness/read-atom-only-executable-operation-package.hex"
);

const PINNED_MANIFEST_SHA256: &str =
    "sha256:ee9ac24b0389113a764e5eeba5b14ea0b798cad01c4410ff015113bfebfa3430";
const PINNED_MANIFEST_RAW_SHA256: &str =
    "sha256:66f215ee72dcd4933ea014280d8c1b00c61ff29962762f4666f7cd4df5325339";
const PINNED_ATOM_MANIFEST_SHA256: &str =
    "sha256:d4a01dfde41b406d08cc8da6d3bf88a8fdf7050651fc37ebe3637ae293005145";

const INSPECT_OPERATION: &str = "echo.warp.witness.inspect@1.inspect";
const CLOSURE_OPERATION: &str = "echo.warp.witness.closure@1.readClosure";
const READ_ATOM_ONLY_OPERATION: &str = "echo.warp.atom.witness.read@1.readAtomOnly";
const AUTHORITY_LABEL: &[u8] = b"echo.warp.authority/v1";
const ATOM_AUTHORITY_LABEL: &[u8] = b"echo.warp.atom.authority/v1";

const WARP: WarpId = WarpId([0x61; 32]);
const NODE_TYPE: TypeId = TypeId([0x6b; 32]);
const EDGE_TYPE: TypeId = TypeId([0x6d; 32]);
const ATOM_TYPE: TypeId = TypeId([0x02; 32]);
const UNDECLARED_NODE_TYPE: TypeId = TypeId([0xee; 32]);
const UNDECLARED_EDGE_TYPE: TypeId = TypeId([0xef; 32]);

const PINNED_MANIFEST_CBOR: &[u8] =
    include_bytes!("../../../lawpacks/echo.warp@1/pinned/manifest.cbor");
const PINNED_EXPORTS_CBOR: &[u8] =
    include_bytes!("../../../lawpacks/echo.warp@1/pinned/exports.cbor");
const PINNED_ADAPTER_CBOR: &[u8] =
    include_bytes!("../../../lawpacks/echo.warp@1/pinned/adapter.cbor");
const PINNED_CONFIG_CBOR: &[u8] =
    include_bytes!("../../../lawpacks/echo.warp@1/pinned/echo-operation-configuration.cbor");
const PINNED_MANIFEST_SHA256_FILE: &str =
    include_str!("../../../lawpacks/echo.warp@1/pinned/manifest.sha256");
const PINNED_ATOM_MANIFEST_SHA256_FILE: &str =
    include_str!("../../../lawpacks/echo.warp.atom@1/pinned/manifest.sha256");
const PINNED_ATOM_CONFIG_CBOR: &[u8] =
    include_bytes!("../../../lawpacks/echo.warp.atom@1/pinned/echo-operation-configuration.cbor");

const MAX_ATOM_BYTES: usize = 4096;

fn domain_hash(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

fn authority() -> [u8; 32] {
    domain_hash(b"echo:operation-profile:v1\0", AUTHORITY_LABEL)
}

fn budget() -> EchoOperationBudgetV1 {
    EchoOperationBudgetV1::new(1_048_576, 65_536, 0)
}

fn limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1_048_576,
        max_input_bytes: 65_536,
        max_steps: 1_048_576,
        max_allocated_bytes: 16_777_216,
        max_output_bytes: 65_536,
    }
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn bytes_val(b: &[u8]) -> Value {
    Value::Bytes(b.to_vec())
}

fn map(entries: Vec<(&str, Value)>) -> Value {
    Value::Map(entries.into_iter().map(|(k, v)| (text(k), v)).collect())
}

fn map_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Map(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find_map(|(k, v)| (k == &text(key)).then_some(v))
}

fn decode_package(hex_str: &str) -> (Vec<u8>, [u8; 32]) {
    let bytes = hex::decode(hex_str.trim()).expect("package hex");
    let identity = domain_hash(b"echo:operation-package:v1\0", &bytes);
    (bytes, identity)
}

fn host_for_store(store: GraphStore, root: NodeId) -> (EffectPackageHost, WriterHeadKey) {
    let state = WorldlineState::from_root_store(store.clone(), root).expect("root state");
    let head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x6a; 32]),
        head_id: make_head_id("echo-warp-lawpack-test"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(head.worldline_id, state)
        .expect("worldline");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .expect("head");
    let engine = EngineBuilder::new(store, root).build();
    (EffectPackageHost::new(runtime, engine).expect("host"), head)
}

fn application_basis(input: &[u8]) -> EchoOperationApplicationBasisV1 {
    EchoOperationApplicationBasisV1::new(
        domain_hash(
            b"echo:operation-profile:v1\0",
            b"echo.operation.basis.edict-effect/v1",
        ),
        domain_hash(b"echo:operation-edict-effect-basis:v1\0", input),
    )
}

fn build_invocation(
    installed: &warp_core::InstalledEchoOperation,
    head: WriterHeadKey,
    basis: warp_core::EchoOperationEvaluationBasisV1,
    input: &[u8],
) -> Vec<u8> {
    let app = basis.application_basis();
    let semantic_budget = installed
        .program()
        .as_effect_program()
        .and_then(|program| program.effect_profile())
        .map(|profile| {
            let warp_core::edict_effects::EffectBoundV1::Constant { units } = profile.bound()
            else {
                panic!("expected constant bound");
            };
            map(vec![
                ("units", Value::Integer(i128::from(units))),
                ("tariff", text(profile.tariff())),
            ])
        });
    let mut fields = vec![
        ("schema", text("echo.operation-invocation/v1")),
        ("kind", text("edict-effect-program/v1")),
        ("package_id", bytes_val(&installed.package_identity())),
        (
            "operation_coordinate",
            text(installed.operation_coordinate()),
        ),
        ("authority_grant_identity", bytes_val(&[9; 32])),
        (
            "delegated_budget",
            map(vec![
                ("steps", Value::Integer(1_048_576)),
                ("read_bytes", Value::Integer(65_536)),
                ("write_bytes", Value::Integer(0)),
            ]),
        ),
        ("application_input_bytes", Value::Bytes(input.to_vec())),
        (
            "evaluation_basis",
            map(vec![
                ("worldline_id", bytes_val(head.worldline_id.as_bytes())),
                ("head_id", bytes_val(head.head_id.as_bytes())),
                (
                    "worldline_tick",
                    Value::Integer(i128::from(basis.worldline_tick().as_u64())),
                ),
                ("commit_global_tick", Value::Null),
                ("state_root", bytes_val(&basis.state_root())),
                ("commit_id", bytes_val(&basis.commit_id())),
                (
                    "application_basis_schema_identity",
                    bytes_val(&app.schema_identity()),
                ),
                (
                    "application_basis_value_identity",
                    bytes_val(&app.value_identity()),
                ),
            ]),
        ),
    ];
    if let Some(sb) = semantic_budget {
        fields.push(("semantic_budget", sb));
    }
    encode(&map(fields)).expect("encode invocation")
}

fn eval_package(
    package_hex: &str,
    operation: &str,
    store: GraphStore,
    root: NodeId,
    input: &[u8],
    start_reads: &[TypedNodeRead],
    allowed_edges: &[TypeId],
) -> (Result<Vec<u8>, EffectFrameError>, warp_core::Footprint) {
    let (bytes, identity) = decode_package(package_hex);
    let (mut host, head) = host_for_store(store, root);
    let policy = EchoOperationAdmissionPolicy::exact(identity, operation, authority(), budget());
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("package admitted");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("package installed");
    let program = installed
        .program()
        .as_effect_program()
        .expect("effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis(input))
        .expect("basis");
    let invocation = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(authority(), [9; 32], budget()),
            &build_invocation(&installed, head, parent, input),
        )
        .expect("invocation admitted");
    let _ = invocation;
    let mut frame = host
        .effect_evaluation_frame_v1(parent, allowed_edges, 64, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("footprint law");
    let result = frame
        .evaluate_effect(&program, input, start_reads)
        .map(<[u8]>::to_vec);
    let footprint = frame.footprint().clone();
    (result, footprint)
}

fn inspect_input(warp: WarpId, node: NodeId, edge_type: TypeId, atom_type: TypeId) -> Vec<u8> {
    encode(&map(vec![
        ("anchor", bytes_val(&[0x5a; 32])),
        ("atomType", bytes_val(&atom_type.0)),
        (
            "edgeQuery",
            map(vec![
                ("edgeType", bytes_val(&edge_type.0)),
                ("nodeId", bytes_val(&node.0)),
                ("warpId", bytes_val(&warp.0)),
            ]),
        ),
    ]))
    .expect("encode inspect input")
}

#[test]
fn echo_warp_lawpack_is_pinned_and_read_only() {
    let manifest_bytes = PINNED_MANIFEST_CBOR;
    let exports_bytes = PINNED_EXPORTS_CBOR;
    let adapter_bytes = PINNED_ADAPTER_CBOR;
    let config_bytes = PINNED_CONFIG_CBOR;
    let manifest_pin = PINNED_MANIFEST_SHA256_FILE.trim();

    let computed_sha = format!("sha256:{}", hex::encode(Sha256::digest(manifest_bytes)));
    assert_eq!(computed_sha, PINNED_MANIFEST_RAW_SHA256);
    assert_eq!(manifest_pin, PINNED_MANIFEST_SHA256);

    let exports = decode(exports_bytes).expect("canonical exports");
    let Some(Value::Array(effects)) = map_get(&exports, "effects") else {
        panic!("exports.effects must be an array");
    };
    for required in [
        "echo.warp@1.readAtom",
        "echo.warp@1.outgoingEdges",
        "echo.warp@1.closure",
    ] {
        assert!(
            effects
                .iter()
                .any(|entry| map_get(entry, "coordinate") == Some(&text(required))),
            "missing exported read effect {required}"
        );
    }

    let adapter = decode(adapter_bytes).expect("canonical adapter");
    let impls = map_get(&adapter, "effectImplementations").expect("effectImplementations");
    let Value::Map(impl_entries) = impls else {
        panic!("effectImplementations must be a map");
    };
    assert_eq!(impl_entries.len(), 3, "only the 3 read-only effects");
    for (_, entry) in impl_entries {
        assert_eq!(
            map_get(entry, "writeClass"),
            Some(&text("read")),
            "every effect implementation must have writeClass=read"
        );
        let Some(Value::Text(intrinsic)) = map_get(entry, "targetIntrinsic") else {
            panic!("missing targetIntrinsic");
        };
        for forbidden in [
            "create-node",
            "ensure-node",
            "replace-atom",
            "ensure-edge",
            "replace-edge",
        ] {
            assert!(
                !intrinsic.contains(forbidden),
                "read-only lawpack must not expose mutation intrinsic {forbidden}"
            );
        }
    }

    let config = decode(config_bytes).expect("canonical config");
    let ceiling = map_get(&config, "budgetCeiling").expect("budgetCeiling");
    assert_eq!(map_get(ceiling, "writeBytes"), Some(&Value::Integer(0)));

    let Some(Value::Bytes(law_bytes)) = map_get(&config, "footprintLaw") else {
        panic!("footprintLaw bytes");
    };
    let law_val = decode(law_bytes).expect("footprintLaw cbor");
    assert_eq!(map_get(&law_val, "max_writes"), Some(&Value::Integer(0)));
    assert_eq!(
        map_get(&law_val, "write_node_types"),
        Some(&Value::Array(vec![]))
    );
    assert_eq!(
        map_get(&law_val, "write_edge_types"),
        Some(&Value::Array(vec![]))
    );
}

#[test]
fn golden_ambyte_program_reads_node_edges_and_atom_deterministically() {
    let root = NodeId([0x70; 32]);
    let child = NodeId([0x71; 32]);
    let edge_id = EdgeId([0x90; 32]);
    let payload = b"hello-echo-warp-v1";

    let mut store = GraphStore::new(WARP);
    store.insert_node(root, NodeRecord { ty: NODE_TYPE });
    store.insert_node(child, NodeRecord { ty: NODE_TYPE });
    store.insert_edge(
        root,
        EdgeRecord {
            id: edge_id,
            from: root,
            to: child,
            ty: EDGE_TYPE,
        },
    );
    store.set_node_attachment(
        child,
        Some(AttachmentValue::Atom(AtomPayload {
            type_id: ATOM_TYPE,
            bytes: payload.to_vec().into(),
        })),
    );

    let input = inspect_input(WARP, root, EDGE_TYPE, ATOM_TYPE);
    let starts = [
        TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: root,
            },
            absent_node_type: NODE_TYPE,
        },
        TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: child,
            },
            absent_node_type: NODE_TYPE,
        },
    ];

    let (res1, fp1) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store.clone(),
        root,
        &input,
        &starts,
        &[EDGE_TYPE],
    );
    let (res2, fp2) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store,
        root,
        &input,
        &starts,
        &[EDGE_TYPE],
    );

    let out1 = res1.expect("first golden run succeeds");
    let out2 = res2.expect("second golden run succeeds");
    assert_eq!(out1, out2, "deterministic output across runs");
    assert_eq!(fp1, fp2, "deterministic footprint across runs");
    assert!(fp1.n_write.is_empty(), "read-only: no node writes");
    assert!(fp1.e_write.is_empty(), "read-only: no edge writes");

    let decoded = decode(&out1).expect("canonical output");
    assert_eq!(map_get(&decoded, "edgeCount"), Some(&Value::Integer(1)));
    assert_eq!(map_get(&decoded, "targetId"), Some(&bytes_val(&child.0)));
    assert_eq!(map_get(&decoded, "atom"), Some(&bytes_val(payload)));
}

#[test]
fn empty_graph_missing_node_and_zero_edges_return_well_typed_results() {
    let root = NodeId([0x70; 32]);
    let missing = NodeId([0x7f; 32]);

    // 1. Missing node on outgoingEdges -> well-typed EdgeSourceMissing obstruction.
    let mut store = GraphStore::new(WARP);
    store.insert_node(root, NodeRecord { ty: NODE_TYPE });
    let missing_input = inspect_input(WARP, missing, EDGE_TYPE, ATOM_TYPE);
    let (res_missing, _) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store.clone(),
        root,
        &missing_input,
        &[TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: missing,
            },
            absent_node_type: NODE_TYPE,
        }],
        &[EDGE_TYPE],
    );
    assert!(
        matches!(
            res_missing,
            Err(EffectFrameError::AuthoredObstruction { ref reason_kind, .. })
                if reason_kind == "warp.EdgeSourceMissing"
        ),
        "missing node must return EdgeSourceMissing obstruction, got {res_missing:?}"
    );

    // 2. Present node with zero edges and attached atom -> edgeCount == 0, returns own atom.
    let leaf_payload = b"leaf-without-edges";
    store.set_node_attachment(
        root,
        Some(AttachmentValue::Atom(AtomPayload {
            type_id: ATOM_TYPE,
            bytes: leaf_payload.to_vec().into(),
        })),
    );
    let zero_edge_input = inspect_input(WARP, root, EDGE_TYPE, ATOM_TYPE);
    let (res_zero, _) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store,
        root,
        &zero_edge_input,
        &[TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: root,
            },
            absent_node_type: NODE_TYPE,
        }],
        &[EDGE_TYPE],
    );
    let out_zero = res_zero.expect("zero-edge node with atom succeeds");
    let decoded = decode(&out_zero).expect("canonical output");
    assert_eq!(map_get(&decoded, "edgeCount"), Some(&Value::Integer(0)));
    assert_eq!(map_get(&decoded, "targetId"), Some(&bytes_val(&root.0)));
    assert_eq!(map_get(&decoded, "atom"), Some(&bytes_val(leaf_payload)));
}

#[test]
fn reading_attachment_at_max_byte_bound_succeeds_and_exceeding_fails_cleanly() {
    let root = NodeId([0x70; 32]);
    let input = inspect_input(WARP, root, EDGE_TYPE, ATOM_TYPE);
    let starts = [TypedNodeRead {
        node: NodeKey {
            warp_id: WARP,
            local_id: root,
        },
        absent_node_type: NODE_TYPE,
    }];

    // At exact MAX_ATOM_BYTES (4096): succeeds.
    let exact_bytes = vec![0x42u8; MAX_ATOM_BYTES];
    let mut store_ok = GraphStore::new(WARP);
    store_ok.insert_node(root, NodeRecord { ty: NODE_TYPE });
    store_ok.set_node_attachment(
        root,
        Some(AttachmentValue::Atom(AtomPayload {
            type_id: ATOM_TYPE,
            bytes: exact_bytes.clone().into(),
        })),
    );
    let (res_ok, _) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store_ok,
        root,
        &input,
        &starts,
        &[EDGE_TYPE],
    );
    let out_ok = res_ok.expect("attachment at exact max byte bound succeeds");
    let decoded = decode(&out_ok).expect("canonical output");
    assert_eq!(map_get(&decoded, "atom"), Some(&bytes_val(&exact_bytes)));

    // Exceeding MAX_ATOM_BYTES (4097): fails cleanly with Obstruction.
    let over_bytes = vec![0x42u8; MAX_ATOM_BYTES + 1];
    let mut store_over = GraphStore::new(WARP);
    store_over.insert_node(root, NodeRecord { ty: NODE_TYPE });
    store_over.set_node_attachment(
        root,
        Some(AttachmentValue::Atom(AtomPayload {
            type_id: ATOM_TYPE,
            bytes: over_bytes.into(),
        })),
    );
    let (res_over, _) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store_over,
        root,
        &input,
        &starts,
        &[EDGE_TYPE],
    );
    assert!(
        matches!(
            res_over,
            Err(EffectFrameError::AuthoredObstruction { ref reason_kind, .. })
                if reason_kind == "warp.AtomByteBoundExceeded"
        ),
        "exceeding max byte bound must fail cleanly with AtomByteBoundExceeded, got {res_over:?}"
    );
}

#[test]
fn out_of_footprint_node_or_edge_read_is_rejected() {
    let root = NodeId([0x70; 32]);
    let mut store = GraphStore::new(WARP);
    // Node has UNDECLARED_NODE_TYPE, outside echo.warp@1's footprintLaw.read_node_types.
    store.insert_node(
        root,
        NodeRecord {
            ty: UNDECLARED_NODE_TYPE,
        },
    );

    let bad_node_input = inspect_input(WARP, root, EDGE_TYPE, ATOM_TYPE);
    let (res_bad_node, _) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store.clone(),
        root,
        &bad_node_input,
        &[TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: root,
            },
            absent_node_type: NODE_TYPE,
        }],
        &[EDGE_TYPE],
    );
    assert!(
        matches!(
            res_bad_node,
            Err(EffectFrameError::Read(
                EffectRangeReadError::FootprintLawViolation
            ))
        ),
        "out-of-footprint node type must be rejected, got {res_bad_node:?}"
    );

    // Edge type outside footprintLaw.range_edge_types must also be rejected.
    let mut store2 = GraphStore::new(WARP);
    store2.insert_node(root, NodeRecord { ty: NODE_TYPE });
    let bad_edge_input = inspect_input(WARP, root, UNDECLARED_EDGE_TYPE, ATOM_TYPE);
    let (res_bad_edge, _) = eval_package(
        INSPECT_PACKAGE_HEX,
        INSPECT_OPERATION,
        store2,
        root,
        &bad_edge_input,
        &[TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: root,
            },
            absent_node_type: NODE_TYPE,
        }],
        &[EDGE_TYPE],
    );
    assert!(
        matches!(
            res_bad_edge,
            Err(EffectFrameError::Read(
                EffectRangeReadError::FootprintLawViolation
            ))
        ),
        "out-of-footprint edge type must be rejected, got {res_bad_edge:?}"
    );
}

#[test]
fn lawpack_digest_mismatch_between_ambyte_module_and_runtime_is_rejected() {
    let (mut bytes, identity) = decode_package(INSPECT_PACKAGE_HEX);
    let root = NodeId([0x70; 32]);
    let mut store = GraphStore::new(WARP);
    store.insert_node(root, NodeRecord { ty: NODE_TYPE });
    let (host, _) = host_for_store(store, root);
    let policy =
        |id| EchoOperationAdmissionPolicy::exact(id, INSPECT_OPERATION, authority(), budget());
    host.admit_echo_operation_package(&policy(identity), bytes.clone())
        .expect("unchanged manifest agrees with the module import");

    // Change only the embedded manifest's verifier ruleset digest. Its canonical
    // encoding stays the same size. Core, exports and target IR stay byte-identical.
    let manifest = decode(PINNED_MANIFEST_CBOR).expect("manifest");
    let digest = map_get(&manifest, "verifier")
        .and_then(|v| map_get(v, "ruleset"))
        .and_then(|r| map_get(r, "digest"))
        .expect("ruleset digest");
    let encoded = encode(digest).expect("encode ruleset digest");
    let offset = |wrapper: &[u8], needle: &[u8]| {
        let mut positions = wrapper
            .windows(needle.len())
            .enumerate()
            .filter_map(|(index, window)| (window == needle).then_some(index));
        let index = positions.next().expect("embedded artifact");
        assert_eq!(positions.next(), None, "unique occurrence");
        index
    };
    let last = offset(&bytes, PINNED_MANIFEST_CBOR)
        + offset(PINNED_MANIFEST_CBOR, &encoded)
        + encoded.len()
        - 1;
    *bytes.get_mut(last).expect("digest byte") ^= 1;
    let changed = domain_hash(b"echo:operation-package:v1\0", &bytes);
    let refusal = host
        .admit_echo_operation_package(&policy(changed), bytes)
        .expect_err("stale module pin must refuse the changed manifest");
    assert_eq!(refusal.reason_code(), "effect-program.compiled-binding");
}

#[test]
fn bounded_closure_over_cyclic_warp_edges_terminates_within_budget() {
    let n0 = NodeId([0x70; 32]);
    let n1 = NodeId([0x71; 32]);
    let n2 = NodeId([0x72; 32]);
    let mut store = GraphStore::new(WARP);
    for (idx, node) in [n0, n1, n2].into_iter().enumerate() {
        store.insert_node(node, NodeRecord { ty: NODE_TYPE });
        store.set_node_attachment(
            node,
            Some(AttachmentValue::Atom(AtomPayload {
                type_id: ATOM_TYPE,
                bytes: vec![0x30 + u8::try_from(idx).expect("idx"); 16].into(),
            })),
        );
    }
    // Cyclic graph: n0 -> n1 -> n2 -> n0, plus n1 -> n0.
    for (idx, (from, to)) in [(n0, n1), (n1, n2), (n2, n0), (n1, n0)]
        .into_iter()
        .enumerate()
    {
        store.insert_edge(
            from,
            EdgeRecord {
                id: EdgeId([0x90 + u8::try_from(idx).expect("idx"); 32]),
                from,
                to,
                ty: EDGE_TYPE,
            },
        );
    }

    let input = encode(&map(vec![
        ("anchor", bytes_val(&[0x5a; 32])),
        (
            "read",
            map(vec![
                ("edgeTypes", Value::Array(vec![bytes_val(&EDGE_TYPE.0)])),
                (
                    "guide",
                    map(vec![
                        ("a", Value::Integer(0)),
                        ("b", Value::Integer(0)),
                        ("followA", Value::Bool(true)),
                        ("followB", Value::Bool(true)),
                        ("reach", Value::Integer(8)),
                    ]),
                ),
                ("maxDepth", Value::Integer(4)),
                ("maxNodes", Value::Integer(8)),
                ("nodeId", bytes_val(&n0.0)),
                ("warpId", bytes_val(&WARP.0)),
            ]),
        ),
    ]))
    .expect("encode closure input");

    let (res, fp) = eval_package(
        CLOSURE_PACKAGE_HEX,
        CLOSURE_OPERATION,
        store,
        n0,
        &input,
        &[TypedNodeRead {
            node: NodeKey {
                warp_id: WARP,
                local_id: n0,
            },
            absent_node_type: NODE_TYPE,
        }],
        &[EDGE_TYPE],
    );
    assert!(fp.n_write.is_empty(), "read-only: no node writes");
    assert!(fp.e_write.is_empty(), "read-only: no edge writes");
    assert!(
        matches!(
            res,
            Err(EffectFrameError::AuthoredObstruction { ref reason_kind, .. })
                if reason_kind == "warp.ClosureDepthBoundExceeded"
        ),
        "cyclic closure must terminate within maxDepth budget, got {res:?}"
    );
}

#[test]
fn read_atom_only_program_succeeds_without_graph_traversal() {
    assert_eq!(
        PINNED_ATOM_MANIFEST_SHA256_FILE.trim(),
        PINNED_ATOM_MANIFEST_SHA256
    );
    let atom_config = decode(PINNED_ATOM_CONFIG_CBOR).expect("canonical atom config");
    assert!(
        map_get(&atom_config, "graphReads").is_none(),
        "echo.warp.atom@1 configuration must omit graphReads for atom-only intents"
    );

    let root = NodeId([0x70; 32]);
    let payload = b"atom-only-read-payload";
    let mut store = GraphStore::new(WARP);
    store.insert_node(root, NodeRecord { ty: NODE_TYPE });
    store.set_node_attachment(
        root,
        Some(AttachmentValue::Atom(AtomPayload {
            type_id: ATOM_TYPE,
            bytes: payload.to_vec().into(),
        })),
    );

    let input = encode(&map(vec![
        ("anchor", bytes_val(&[0x5a; 32])),
        (
            "atomQuery",
            map(vec![
                ("nodeId", bytes_val(&root.0)),
                ("typeId", bytes_val(&ATOM_TYPE.0)),
                ("warpId", bytes_val(&WARP.0)),
            ]),
        ),
    ]))
    .expect("encode atom-only input");

    let (bytes, identity) = decode_package(READ_ATOM_ONLY_PACKAGE_HEX);
    let (mut host, head) = host_for_store(store, root);
    let atom_authority = domain_hash(b"echo:operation-profile:v1\0", ATOM_AUTHORITY_LABEL);
    let policy = EchoOperationAdmissionPolicy::exact(
        identity,
        READ_ATOM_ONLY_OPERATION,
        atom_authority,
        budget(),
    );
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("atom-only package admitted");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("atom-only package installed");
    let program = installed
        .program()
        .as_effect_program()
        .expect("effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis(&input))
        .expect("basis");
    let denied = host.admit_echo_operation_invocation(
        &EchoOperationInvocationAdmissionPolicy::new(atom_authority, [8; 32], budget()),
        &build_invocation(&installed, head, parent, &input),
    );
    assert!(
        matches!(denied, Err(error) if error.kind() == warp_core::EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch)
    );
    let _invocation = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(atom_authority, [9; 32], budget()),
            &build_invocation(&installed, head, parent, &input),
        )
        .expect("invocation admitted");
    let mut frame = host
        .effect_evaluation_frame_v1(parent, &[], 0, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("footprint law");
    let out = frame
        .evaluate_effect(
            &program,
            &input,
            &[TypedNodeRead {
                node: NodeKey {
                    warp_id: WARP,
                    local_id: root,
                },
                absent_node_type: NODE_TYPE,
            }],
        )
        .expect("atom-only read succeeds without outgoingEdges or closure")
        .to_vec();
    let fp = frame.footprint();
    assert!(fp.n_write.is_empty(), "read-only: no node writes");
    assert!(fp.e_write.is_empty(), "read-only: no edge writes");
    assert_eq!(decode(&out).expect("canonical output"), bytes_val(payload));
}

#[test]
fn read_only_profiles_project_revelation_optics() {
    let atom = include_bytes!("../../../lawpacks/echo.warp.atom@1/pinned/exports.cbor");
    for (name, bytes) in [
        ("echo.warp@1.readOnly", PINNED_EXPORTS_CBOR),
        ("echo.warp.atom@1.readOnly", atom.as_slice()),
    ] {
        let exports = decode(bytes).expect("canonical exports");
        let profile = map_get(&exports, "operationProfiles")
            .and_then(|profiles| map_get(profiles, name))
            .expect("read profile");
        let optic = map_get(profile, "opticTemplate").expect("optic");
        assert_eq!(map_get(optic, "opticKind"), Some(&text("revelation")));
        assert_eq!(map_get(optic, "boundaryKind"), Some(&text("projection")));
    }
}
