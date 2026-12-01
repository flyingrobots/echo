// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A host that commits a bounded read reopens it (flyingrobots/echo#1047),
//! on the retained compiler-produced package. This module runs in CI's
//! `host_test` lane of this target, because the seam it uses exists only
//! under `host_test`.

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};
use warp_core::{
    echo_operation_action_envelope_v1, make_head_id, make_node_id, make_type_id, make_warp_id,
    EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy, EngineBuilder, GraphStore,
    InboxPolicy, IngressTarget, NodeKey, NodeRecord, PlaybackMode, SchedulerKind,
    TrustedRuntimeHost, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
};

const PACKAGE_HEX: &str =
    include_str!("../fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

fn unhex(text: &str) -> Vec<u8> {
    hex::decode(text.trim()).expect("fixture hex")
}

/// Echo's domain hash: domain, length as 8 little-endian bytes, bytes.
fn domain_hash(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

fn profile_digest(label: &str) -> [u8; 32] {
    domain_hash(b"echo:operation-profile:v1\0", label.as_bytes())
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn bytes32(value: [u8; 32]) -> Value {
    Value::Bytes(value.to_vec())
}

fn document() -> warp_core::TypeId {
    make_type_id("document")
}

fn root() -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("bounded-read-reopen"),
        local_id: make_node_id("bounded-read-reopen-root"),
    }
}

/// A runtime-owner host with an in-memory WAL, one writer head, the root's
/// `document` atom `hello`, and the retained package installed.
fn runtime_host() -> (TrustedRuntimeHost, WriterHeadKey) {
    let root = root();
    let mut store = GraphStore::new(root.warp_id);
    store.insert_node(
        root.local_id,
        NodeRecord {
            ty: make_type_id("bounded-read-reopen-node"),
        },
    );
    store.set_node_attachment(
        root.local_id,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(document(), bytes::Bytes::from_static(b"hello")),
        )),
    );
    let worldline_id = WorldlineId::from_bytes(*blake3::hash(b"bounded-read-reopen").as_bytes());
    let head_key = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("bounded-read-reopen-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(
            worldline_id,
            WorldlineState::from_root_store(store, root.local_id).expect("one lawful root"),
        )
        .expect("the worldline registers");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head_key,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .expect("the writer registers");
    let mut engine_store = GraphStore::default();
    let engine_root = make_node_id("root");
    engine_store.insert_node(
        engine_root,
        NodeRecord {
            ty: make_type_id("world"),
        },
    );
    let engine = EngineBuilder::new(engine_store, engine_root)
        .scheduler(SchedulerKind::Radix)
        .workers(1)
        .build();
    let mut owner = TrustedRuntimeHost::new(runtime, engine).expect("the host initializes");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    let package = unhex(PACKAGE_HEX);
    let open =
        EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    let policy = EchoOperationAdmissionPolicy::exact(
        domain_hash(b"echo:operation-package:v1\0", &package),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new(
            [unhex(FIXTURE_TARGET).try_into().expect("32 bytes")],
            open,
        )
        .expect("one target"),
    );
    let admitted = owner
        .admit_echo_operation_package(&policy, package)
        .expect("the retained package is admitted");
    owner
        .install_admitted_echo_operation_package(admitted)
        .expect("the retained package installs");
    owner.install_echo_operation_action_admission_policy_v1(
        EchoOperationInvocationAdmissionPolicy::new(
            profile_digest("echo.operation.authority.explicit-read-view/v1"),
            [0x11; 32],
            EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
        ),
    );
    (owner, head_key)
}

/// The ten-field bounded-read invocation on the host's current basis,
/// reading the root's `document` atom and expecting `hello`.
fn read_root_invocation(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Vec<u8> {
    let root = root();
    let package = unhex(PACKAGE_HEX);
    let input = encode_canonical_cbor_v1(&Value::Map(vec![
        (
            text("address"),
            Value::Map(vec![
                (text("nodeId"), bytes32(root.local_id.0)),
                (text("typeId"), bytes32(document().0)),
                (text("warpId"), bytes32(root.warp_id.0)),
            ]),
        ),
        (text("expected"), Value::Bytes(b"hello".to_vec())),
    ]))
    .expect("the input encodes");
    let schema = profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1");
    // The application basis recovery derives for a bounded read: the
    // domain hash of its canonical input (flyingrobots/echo#1047).
    let value = domain_hash(b"echo:operation-bounded-read-basis:v1\0", &input);
    let basis = owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            EchoOperationApplicationBasisV1::new(schema, value),
        )
        .expect("Echo resolves the current basis");
    let tick = basis
        .commit_global_tick()
        .map_or(Value::Null, |tick| Value::Integer(tick.as_u64().into()));
    encode_canonical_cbor_v1(&Value::Map(vec![
        (text("kind"), text("compiler-produced-bounded-read/v1")),
        (text("schema"), text("echo.operation-invocation/v1")),
        (
            text("package_id"),
            bytes32(domain_hash(b"echo:operation-package:v1\0", &package)),
        ),
        (
            text("read_aperture"),
            Value::Array(vec![Value::Map(vec![
                (text("node_id"), bytes32(root.local_id.0)),
                (text("warp_id"), bytes32(root.warp_id.0)),
            ])]),
        ),
        (
            text("semantic_budget"),
            Value::Map(vec![
                (text("units"), Value::Integer(1_048_584.into())),
                (text("tariff"), text("ambyte-tariff/2")),
            ]),
        ),
        (
            text("delegated_budget"),
            Value::Map(vec![
                (text("steps"), Value::Integer(1_048_576.into())),
                (text("read_bytes"), Value::Integer(1_048_576.into())),
                (text("write_bytes"), Value::Integer(0.into())),
            ]),
        ),
        (
            text("evaluation_basis"),
            Value::Map(vec![
                (
                    text("head_id"),
                    bytes32(*basis.writer_head().head_id.as_bytes()),
                ),
                (text("commit_id"), bytes32(basis.commit_id())),
                (text("state_root"), bytes32(basis.state_root())),
                (
                    text("worldline_id"),
                    bytes32(*basis.writer_head().worldline_id.as_bytes()),
                ),
                (
                    text("worldline_tick"),
                    Value::Integer(basis.worldline_tick().as_u64().into()),
                ),
                (text("commit_global_tick"), tick),
                (text("application_basis_value_identity"), bytes32(value)),
                (text("application_basis_schema_identity"), bytes32(schema)),
            ]),
        ),
        (text("operation_coordinate"), text(COORDINATE)),
        (text("application_input_bytes"), Value::Bytes(input)),
        (text("authority_grant_identity"), bytes32([0x11; 32])),
    ]))
    .expect("the invocation encodes")
}

/// A host that commits a bounded read reopens it (flyingrobots/echo#1047).
/// The host-test seam admits the read as a durably admitted record; every
/// other step is production: `tick_once` settles it through
/// `settle_action_batch_v1` and its WAL writers record the Tick; the log
/// scan (`recover_read_only`) and the writer's parent-state validation,
/// which replays the Tick from the reconstructed parent, both accept it and
/// reach the same receipt.
#[test]
fn committed_read_reopens() {
    let (mut owner, head_key) = runtime_host();
    owner.open_bounded_read_admission_for_test();
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_root_invocation(&owner, head_key),
    )
    .expect("public invocation decoding accepts the read");
    let submission_id = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    owner.tick_once().expect("the pass runs");
    let Some(warp_core::EchoOperationActionOutcomeV1::Committed(receipt)) =
        owner.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!(
            "the read commits: {:?}",
            owner.echo_operation_action_admission_obstruction_v1(&submission_id)
        );
    };
    let receipt = receipt.clone();
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the log scan accepts the committed read");
    assert!(recovered
        .echo_operation_action_outcomes
        .iter()
        .any(|(submission, _, outcome)| *submission == submission_id
            && matches!(outcome, warp_core::EchoOperationActionOutcomeV1::Committed(recovered) if **recovered == *receipt)));
    recovered
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .expect("the writer's parent-state validation replays the committed read");

    // A scope on another root warp, with a recomputed hash and every digest
    // rebound: the log scan accepts it (C006 as clarified), parent-state
    // validation refuses it.
    let mut other_root = recovered;
    other_root.forge_echo_operation_action_scope_for_test(submission_id, |scope| {
        warp_core::NodeKey {
            warp_id: make_warp_id("not-the-root"),
            local_id: scope.local_id,
        }
    });
    other_root
        .validate_echo_operation_action_outcomes_for_test()
        .expect("the log scan does not attest the root warp");
    assert!(other_root
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .is_err());
}
