// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Decoding of the ten-field bounded-read invocation (echo#1074, rulings
//! C005 and C006 of `docs/architecture/one-admission-path.md`).
//!
//! The golden invocation's bytes were written by a hand encoder that follows
//! the `edict.canonical-cbor/v1` rules (definite lengths, minimal heads, map
//! keys sorted by their encoded bytes), not by Echo's encoder. Its
//! `semantic_budget` value is C005's 35-byte worked example, byte for byte.
//! Its `package_id` is the BLAKE3 package-id recipe over the retained
//! fixture, recomputed in this file. Every expected error class comes from a
//! ruling, cited beside the case.
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as Value,
};
use warp_core::{
    echo_operation_action_envelope_v1, make_head_id, make_node_id, make_type_id, make_warp_id,
    EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationArtifactErrorKindV1, EchoOperationBoundedReadCeilingsV1,
    EchoOperationBoundedReadHostPolicyV1, EchoOperationBudgetV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy,
    EffectPackageHost, EngineBuilder, ExecutableOperationPackage, GraphStore, InboxPolicy,
    IngressTarget, NodeId, NodeKey, NodeRecord, PlaybackMode, SchedulerKind, TrustedRuntimeHost,
    WarpId, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
    MAX_READ_APERTURE_ENTRIES,
};

const PACKAGE_HEX: &str =
    include_str!("fixtures/ambyte-node-atom-read/executable-operation-package.hex");

/// The retained package's `operation_coordinate` field.
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";

/// The retained package's `target_profile_identity` field.
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

/// The well-formed ten-field invocation (C006, "Invocation addressing,
/// authority and receipt scope"), 926 bytes. Field values:
/// `authority_grant_identity` = 32 x `11`; `delegated_budget` =
/// `{read_bytes: 1, steps: 1, write_bytes: 0}`; `evaluation_basis` = the
/// eight basis fields with identities 32 x `21` to `26`, `commit_global_tick`
/// null and `worldline_tick` 0; `operation_coordinate` = [`COORDINATE`];
/// `package_id` = the retained fixture's package id;
/// `application_input_bytes` = `a0` (the empty map); `semantic_budget` =
/// `{tariff: "ambyte-tariff/2", units: 1048584}` (C005); `read_aperture` =
/// `[{node_id: 32 x 41, warp_id: 32 x 31}, {node_id: 32 x 42, warp_id: 32 x 31}]`.
const GOLDEN_HEX: &str = concat!(
    "aa646b696e647821636f6d70696c65722d70726f64756365642d626f756e6465642d726561642f7631",
    "66736368656d61781c6563686f2e6f7065726174696f6e2d696e766f636174696f6e2f7631",
    "6a7061636b6167655f69645820",
    "8fdb576eb67d4dd9c0edd6f7267842e1ebe271471a4beed730908c54d56b8bff",
    "6d726561645f617065727475726582",
    "a2676e6f64655f69645820",
    "4141414141414141414141414141414141414141414141414141414141414141",
    "67776172705f69645820",
    "3131313131313131313131313131313131313131313131313131313131313131",
    "a2676e6f64655f69645820",
    "4242424242424242424242424242424242424242424242424242424242424242",
    "67776172705f69645820",
    "3131313131313131313131313131313131313131313131313131313131313131",
    "6f73656d616e7469635f627564676574",
    "a265756e6974731a00100008667461726966666f616d627974652d7461726966662f32",
    "7064656c6567617465645f627564676574a3657374657073016a726561645f6279746573016b77726974655f627974657300",
    "706576616c756174696f6e5f6261736973a8",
    "67686561645f69645820",
    "2424242424242424242424242424242424242424242424242424242424242424",
    "69636f6d6d69745f69645820",
    "2323232323232323232323232323232323232323232323232323232323232323",
    "6a73746174655f726f6f745820",
    "2525252525252525252525252525252525252525252525252525252525252525",
    "6c776f726c646c696e655f69645820",
    "2626262626262626262626262626262626262626262626262626262626262626",
    "6e776f726c646c696e655f7469636b00",
    "72636f6d6d69745f676c6f62616c5f7469636bf6",
    "78206170706c69636174696f6e5f62617369735f76616c75655f6964656e746974795820",
    "2222222222222222222222222222222222222222222222222222222222222222",
    "78216170706c69636174696f6e5f62617369735f736368656d615f6964656e746974795820",
    "2121212121212121212121212121212121212121212121212121212121212121",
    "746f7065726174696f6e5f636f6f7264696e61746578276a656469742e746578742e7265706c6163655f72616e676540312e7265706c61636552616e6765",
    "776170706c69636174696f6e5f696e7075745f627974657341a0",
    "7818617574686f726974795f6772616e745f6964656e746974795820",
    "1111111111111111111111111111111111111111111111111111111111111111",
);

/// Byte offset of the `package_id` value inside [`GOLDEN_HEX`]: 1 map head,
/// 5 + 35 bytes of `kind`, 7 + 30 bytes of `schema`, 11 bytes of key and
/// 2 bytes of byte-string head.
const GOLDEN_PACKAGE_ID_OFFSET: usize = 1 + 5 + 35 + 7 + 30 + 11 + 2;

fn unhex(text: &str) -> Vec<u8> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        use std::fmt::Write as _;
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

fn fixture_bytes() -> Vec<u8> {
    unhex(PACKAGE_HEX)
}

fn golden() -> Vec<u8> {
    unhex(GOLDEN_HEX)
}

/// BLAKE3 over a domain, the length as 8 little-endian bytes, and the bytes:
/// the recipe of Echo's package and profile identities (C006 Table 29
/// caption and rule 1).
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

fn fixture_package_id() -> [u8; 32] {
    domain_hash(b"echo:operation-package:v1\0", &fixture_bytes())
}

/// The package-admission policy for the retained fixture, under host
/// ceilings `host`.
fn package_policy(host: EchoOperationBoundedReadCeilingsV1) -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(
        fixture_package_id(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new(
            [unhex(FIXTURE_TARGET).try_into().unwrap()],
            host,
        )
        .expect("one target is within the limit"),
    )
}

const OPEN_HOST: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);

/// The invocation policy whose grant and authority profile the golden names.
fn invocation_policy() -> EchoOperationInvocationAdmissionPolicy {
    EchoOperationInvocationAdmissionPolicy::new(
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        [0x11; 32],
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
}

/// A runtime-owner host with one writer head and the retained package
/// installed under host ceilings `host`.
fn runtime_host(host: EchoOperationBoundedReadCeilingsV1) -> (TrustedRuntimeHost, WriterHeadKey) {
    runtime_host_with(host, Wal::Off)
}

/// Whether the runtime-owner host keeps an in-memory WAL, which observed
/// requests need.
enum Wal {
    Off,
    InMemory,
}

fn runtime_host_with(
    host: EchoOperationBoundedReadCeilingsV1,
    wal: Wal,
) -> (TrustedRuntimeHost, WriterHeadKey) {
    let warp_id = make_warp_id("bounded-read-invocation");
    let root_id = make_node_id("bounded-read-invocation-root");
    let mut store = GraphStore::new(warp_id);
    store.insert_node(
        root_id,
        NodeRecord {
            ty: make_type_id("bounded-read-invocation-node"),
        },
    );
    let worldline_id = WorldlineId::from_bytes(*blake3::hash(b"bounded-read-worldline").as_bytes());
    let head_key = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("bounded-read-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(
            worldline_id,
            WorldlineState::from_root_store(store, root_id).expect("one lawful root"),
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
    if matches!(wal, Wal::InMemory) {
        owner
            .enable_in_memory_runtime_wal()
            .expect("the in-memory WAL opens");
    }
    let admitted = owner
        .admit_echo_operation_package(&package_policy(host), fixture_bytes())
        .expect("the retained package is admitted");
    owner
        .install_admitted_echo_operation_package(admitted)
        .expect("the retained package installs");
    owner.install_echo_operation_action_admission_policy_v1(invocation_policy());
    (owner, head_key)
}

/// Submits `invocation` as an Action and runs one admission pass. Returns
/// the typed admission refusal, if any.
fn submit_as_action(
    host: EchoOperationBoundedReadCeilingsV1,
    invocation: Vec<u8>,
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    let (mut owner, head_key) = runtime_host(host);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head_key }, invocation)
            .expect("public invocation decoding accepts the invocation");
    let submission_id = owner
        .app()
        .submit_intent(envelope)
        .expect("the Action is submitted")
        .submission_id;
    let steps = owner.tick_once().expect("the admission pass runs");
    assert!(steps.is_empty(), "no bounded-read Action may execute");
    assert!(
        owner
            .echo_operation_action_outcome_v1(&submission_id)
            .is_none(),
        "no bounded-read Action may settle"
    );
    owner.echo_operation_action_admission_obstruction_v1(&submission_id)
}

#[test]
fn golden_package_id_is_the_fixture_package_id() {
    let golden = golden();
    assert_eq!(golden.len(), 926, "hand-encoded golden length");
    assert_eq!(
        hex(&golden[GOLDEN_PACKAGE_ID_OFFSET..GOLDEN_PACKAGE_ID_OFFSET + 32]),
        hex(&fixture_package_id()),
        "the golden names the retained package"
    );
}

/// Boundary: public invocation decoding through submission. The golden is
/// decoded, and the next stage refuses it with `ExecutionUnavailable`
/// (`admit_action_invocation_v1`), as it refuses every anchorless Action
/// until flyingrobots/echo#1055 admits the kind.
#[test]
fn bounded_read_invocation_golden_decodes() {
    assert_eq!(
        submit_as_action(OPEN_HOST, golden()),
        Some(EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable)
    );
}

// ---------------------------------------------------------------------------
// The decoded value.
// ---------------------------------------------------------------------------

/// Every field of the golden, as the doc comment of [`GOLDEN_HEX`] lists it.
#[test]
fn golden_decodes_to_every_field() {
    let invocation = EchoOperationInvocation::from_canonical_bytes(&golden()).unwrap();
    assert_eq!(invocation.kind(), "compiler-produced-bounded-read/v1");
    assert_eq!(invocation.package_id().as_hash(), fixture_package_id());
    assert_eq!(invocation.operation_coordinate(), COORDINATE);
    assert_eq!(invocation.authority_grant_identity(), [0x11; 32]);
    assert_eq!(
        invocation.delegated_budget(),
        EchoOperationBudgetV1::new(1, 1, 0)
    );
    let basis = invocation.evaluation_basis();
    assert_eq!(basis.application_basis().schema_identity(), [0x21; 32]);
    assert_eq!(basis.application_basis().value_identity(), [0x22; 32]);
    assert_eq!(basis.commit_global_tick(), None);
    assert_eq!(basis.commit_id(), [0x23; 32]);
    assert_eq!(*basis.writer_head().head_id.as_bytes(), [0x24; 32]);
    assert_eq!(basis.state_root(), [0x25; 32]);
    assert_eq!(*basis.writer_head().worldline_id.as_bytes(), [0x26; 32]);
    assert_eq!(basis.worldline_tick().as_u64(), 0);
    assert_eq!(invocation.application_input_bytes(), Some(&[0xa0][..]));
    let budget = invocation.semantic_budget().expect("a bounded read has B");
    assert_eq!(budget.tariff(), "ambyte-tariff/2");
    assert_eq!(budget.units(), 1_048_584);
    assert_eq!(
        invocation
            .read_aperture()
            .expect("a bounded read has an aperture")
            .entries(),
        &[aperture_key(0x31, 0x41), aperture_key(0x31, 0x42)]
    );
    assert_eq!(invocation.anchor_node(), None, "C006: no node anchor");
}

/// Identity is the domain hash of the exact bytes under
/// `echo:operation-invocation:v1\0` (C006, receipt scope), and the encoder
/// reproduces the hand-encoded bytes.
#[test]
fn golden_reencodes_exactly_and_has_the_recipe_identity() {
    let invocation = EchoOperationInvocation::from_canonical_bytes(&golden()).unwrap();
    assert_eq!(
        hex(&invocation.to_canonical_bytes().unwrap()),
        hex(&golden())
    );
    assert_eq!(
        invocation.identity().unwrap().as_hash(),
        domain_hash(b"echo:operation-invocation:v1\0", &golden())
    );
}

fn aperture_key(warp: u8, node: u8) -> NodeKey {
    NodeKey {
        warp_id: WarpId([warp; 32]),
        local_id: NodeId([node; 32]),
    }
}

// ---------------------------------------------------------------------------
// What stops a decoded invocation: the next stage.
// ---------------------------------------------------------------------------

/// The package declares 1,048,576 steps; a host ceiling of 100 lowers the
/// installed effective budget to `{100, read_bytes, 0}` (C006 rule 6).
const LOWERED_HOST: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(100, u64::MAX, u64::MAX, u64::MAX, u64::MAX);

fn with_steps(steps: u64) -> Vec<u8> {
    mutated(|value| {
        *field_mut(field_mut(value, "delegated_budget"), "steps") = Value::Integer(steps.into());
    })
}

/// Issue comment on echo#1074: the budget comparison uses the installed
/// operation's effective budget, never the package's declared values.
#[test]
fn budget_above_the_lowered_host_ceiling_is_refused() {
    assert_eq!(
        submit_as_action(LOWERED_HOST, with_steps(101)),
        Some(EchoOperationInvocationAdmissionErrorKind::BudgetExceeded)
    );
}

#[test]
fn budget_at_the_lowered_host_ceiling_stops_at_execution_unavailable() {
    assert_eq!(
        submit_as_action(LOWERED_HOST, with_steps(100)),
        Some(EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable)
    );
}

/// `EchoOperationInvocation::prepare` sees only a package, which carries the
/// declared budget and not the effective one, so it refuses the kind.
#[test]
fn prepare_against_a_package_refuses_a_bounded_read() {
    let package =
        ExecutableOperationPackage::prepare(&fixture_bytes(), fixture_package_id()).unwrap();
    let error = EchoOperationInvocation::prepare(&golden(), &package).unwrap_err();
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

// ---------------------------------------------------------------------------
// Malformed invocations: one mutation of the golden each.
// ---------------------------------------------------------------------------

fn host() -> EffectPackageHost {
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
    EffectPackageHost::new(WorldlineRuntime::new(), engine).expect("the public host initializes")
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn field_mut<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    let Value::Map(entries) = value else {
        panic!("not a map")
    };
    entries
        .iter_mut()
        .find_map(|(k, v)| (*k == text(key)).then_some(v))
        .unwrap_or_else(|| panic!("no field {key}"))
}

fn entries_mut(value: &mut Value) -> &mut Vec<(Value, Value)> {
    let Value::Map(entries) = value else {
        panic!("not a map")
    };
    entries
}

fn remove(value: &mut Value, key: &str) {
    let entries = entries_mut(value);
    let before = entries.len();
    entries.retain(|(k, _)| *k != text(key));
    assert_eq!(entries.len() + 1, before, "field {key} is removed");
}

fn insert(value: &mut Value, key: Value, field: Value) {
    entries_mut(value).push((key, field));
}

fn set(value: &mut Value, key: &str, field: Value) {
    *field_mut(value, key) = field;
}

/// The golden decoded, changed once, and encoded canonically.
fn mutated(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&golden()).unwrap();
    change(&mut value);
    encode_canonical_cbor_v1(&value).unwrap()
}

fn with_budget(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    mutated(|value| change(field_mut(value, "semantic_budget")))
}

fn with_aperture(entries: Vec<Value>) -> Vec<u8> {
    mutated(|value| set(value, "read_aperture", Value::Array(entries)))
}

fn aperture_entry(warp: [u8; 32], node: [u8; 32]) -> Value {
    Value::Map(vec![
        (text("node_id"), Value::Bytes(node.to_vec())),
        (text("warp_id"), Value::Bytes(warp.to_vec())),
    ])
}

/// `count` entries in strictly ascending order: one warp, node ids counting
/// up from 0 in big-endian.
fn ascending_aperture(count: usize) -> Vec<Value> {
    (0..count)
        .map(|index| {
            let mut node = [0; 32];
            node[24..].copy_from_slice(&(index as u64).to_be_bytes());
            aperture_entry([0x31; 32], node)
        })
        .collect()
}

/// The golden with one exact byte-level edit; `old` must occur once.
fn edited(old: &str, new: &str) -> Vec<u8> {
    let golden = hex(&golden());
    assert_eq!(
        golden.matches(old).count(),
        1,
        "edit target {old} is unique"
    );
    unhex(&golden.replacen(old, new, 1))
}

/// The golden with its `read_aperture` array head `82` replaced by the
/// indefinite-length head `9f` and a break byte `ff` after its two entries.
fn indefinite_aperture() -> Vec<u8> {
    let golden = hex(&golden());
    let key = "6d726561645f6170657274757265";
    let budget_key = "6f73656d616e7469635f627564676574";
    assert_eq!(golden.matches(&format!("{key}82")).count(), 1);
    assert_eq!(golden.matches(budget_key).count(), 1);
    unhex(
        &golden
            .replacen(&format!("{key}82"), &format!("{key}9f"), 1)
            .replacen(budget_key, &format!("ff{budget_key}"), 1),
    )
}

/// The encoded `kind` and `schema` entries of the golden, in order.
const KIND_ENTRY: &str =
    "646b696e647821636f6d70696c65722d70726f64756365642d626f756e6465642d726561642f7631";
const SCHEMA_ENTRY: &str =
    "66736368656d61781c6563686f2e6f7065726174696f6e2d696e766f636174696f6e2f7631";

/// Checks one malformed row: it changes the golden; public decoding refuses
/// it with `artifact`; invocation admission refuses it as
/// `MalformedInvocation`.
fn assert_malformed(bytes: &[u8], artifact: EchoOperationArtifactErrorKindV1, ruling: &str) {
    assert_ne!(hex(bytes), hex(&golden()), "the row mutates the golden");
    let error = EchoOperationInvocation::from_canonical_bytes(bytes)
        .expect_err(&format!("decoding must refuse: {ruling}"));
    assert_eq!(error.kind(), artifact, "{ruling}: {error}");
    let admission = host()
        .admit_echo_operation_invocation(&invocation_policy(), bytes)
        .expect_err("admission must refuse");
    assert_eq!(
        admission.kind(),
        EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
        "{ruling}"
    );
}

/// One test per row. Expected classes: a structural refusal is
/// `InvalidStructure` and admission's `MalformedInvocation`; an outer decode
/// failure follows the amended mapping of C006 Table 30 (only the decoder's
/// `NonCanonical` is `NonCanonical`, every other category
/// `MalformedCanonicalBytes`), which `from_canonical_bytes` shares.
macro_rules! malformed {
    ($($name:ident: $bytes:expr => $kind:ident, $ruling:literal;)*) => {$(
        #[test]
        fn $name() {
            assert_malformed(&$bytes, EchoOperationArtifactErrorKindV1::$kind, $ruling);
        }
    )*};
}

malformed! {
    // C006: exactly ten fields; each missing one is refused.
    missing_schema: mutated(|v| remove(v, "schema")) => InvalidStructure, "C006 ten fields";
    missing_kind: mutated(|v| remove(v, "kind")) => InvalidStructure, "C006 ten fields";
    missing_authority_grant_identity: mutated(|v| remove(v, "authority_grant_identity")) => InvalidStructure, "C006 ten fields";
    missing_delegated_budget: mutated(|v| remove(v, "delegated_budget")) => InvalidStructure, "C006 ten fields";
    missing_evaluation_basis: mutated(|v| remove(v, "evaluation_basis")) => InvalidStructure, "C006 ten fields";
    missing_operation_coordinate: mutated(|v| remove(v, "operation_coordinate")) => InvalidStructure, "C006 ten fields";
    missing_package_id: mutated(|v| remove(v, "package_id")) => InvalidStructure, "C006 ten fields";
    missing_application_input_bytes: mutated(|v| remove(v, "application_input_bytes")) => InvalidStructure, "C006 application_input_bytes required";
    missing_semantic_budget: mutated(|v| remove(v, "semantic_budget")) => InvalidStructure, "C005 Ambyte-profile invocation without semantic_budget";
    missing_read_aperture: mutated(|v| remove(v, "read_aperture")) => InvalidStructure, "C006 read_aperture required";

    // C006: any other field set is refused.
    eleventh_unknown_field: mutated(|v| insert(v, text("unknown_field"), Value::Integer(0))) => InvalidStructure, "C006 exact field set";
    bounded_read_invocation_with_node_id_is_refused: mutated(|v| insert(v, text("node_id"), Value::Bytes(vec![0x41; 32]))) => InvalidStructure, "C006 node_id must never appear";
    with_warp_id: mutated(|v| insert(v, text("warp_id"), Value::Bytes(vec![0x31; 32]))) => InvalidStructure, "C006 warp_id must never appear";
    with_replacement_bytes: mutated(|v| insert(v, text("replacement_bytes"), Value::Bytes(vec![]))) => InvalidStructure, "C006 replacement_bytes must never appear";

    // Each field with the wrong CBOR type.
    schema_not_text: mutated(|v| set(v, "schema", Value::Integer(1))) => InvalidStructure, "schema is text";
    kind_not_text: mutated(|v| set(v, "kind", Value::Integer(1))) => InvalidStructure, "kind is text";
    authority_grant_identity_not_bytes: mutated(|v| set(v, "authority_grant_identity", text("grant"))) => InvalidStructure, "32 bytes";
    delegated_budget_not_map: mutated(|v| set(v, "delegated_budget", Value::Bytes(vec![]))) => InvalidStructure, "budget map";
    evaluation_basis_not_map: mutated(|v| set(v, "evaluation_basis", Value::Array(vec![]))) => InvalidStructure, "basis map";
    operation_coordinate_not_text: mutated(|v| set(v, "operation_coordinate", Value::Bytes(vec![1]))) => InvalidStructure, "coordinate text";
    package_id_not_bytes: mutated(|v| set(v, "package_id", text("package"))) => InvalidStructure, "32 bytes";
    application_input_bytes_not_bytes: mutated(|v| set(v, "application_input_bytes", text("input"))) => InvalidStructure, "C006 input bytes";
    semantic_budget_not_map: mutated(|v| set(v, "semantic_budget", Value::Integer(1))) => InvalidStructure, "C005 Table 25 map";
    read_aperture_not_array: mutated(|v| set(v, "read_aperture", Value::Map(vec![]))) => InvalidStructure, "C006 aperture array";

    // C005: a missing, extra or mistyped key; an empty tariff; units out of range.
    semantic_budget_without_tariff: with_budget(|b| remove(b, "tariff")) => InvalidStructure, "C005 missing key";
    semantic_budget_without_units: with_budget(|b| remove(b, "units")) => InvalidStructure, "C005 missing key";
    semantic_budget_with_extra_key: with_budget(|b| insert(b, text("extra"), Value::Integer(0))) => InvalidStructure, "C005 extra key";
    semantic_budget_tariff_not_text: with_budget(|b| set(b, "tariff", Value::Integer(2))) => InvalidStructure, "C005 mistyped key";
    semantic_budget_units_not_integer: with_budget(|b| set(b, "units", text("1048584"))) => InvalidStructure, "C005 mistyped key";
    semantic_budget_key_not_text: with_budget(|b| { remove(b, "units"); insert(b, Value::Bytes(b"units".to_vec()), Value::Integer(1)); }) => InvalidStructure, "C005 mistyped key";
    semantic_budget_empty_tariff: with_budget(|b| set(b, "tariff", text(""))) => InvalidStructure, "C005 empty tariff";
    semantic_budget_negative_units: with_budget(|b| set(b, "units", Value::Integer(-1))) => InvalidStructure, "C005 units negative";
    // 2^64 is not a CBOR major-0 integer; the only encoding is a bignum tag,
    // which the canonical profile does not support (`UnsupportedCbor`).
    semantic_budget_units_above_u64: edited("65756e6974731a00100008", "65756e697473c249010000000000000000") => MalformedCanonicalBytes, "C005 units above 2^64 - 1; Table 30 UnsupportedCbor";

    // C006: strictly ascending NodeKey order (warp, then node), at most 65,536.
    aperture_out_of_order: with_aperture(vec![aperture_entry([0x31; 32], [0x42; 32]), aperture_entry([0x31; 32], [0x41; 32])]) => InvalidStructure, "C006 strictly ascending";
    aperture_out_of_order_by_warp: with_aperture(vec![aperture_entry([0x32; 32], [0x41; 32]), aperture_entry([0x31; 32], [0x42; 32])]) => InvalidStructure, "C006 warp first";
    aperture_duplicate: with_aperture(vec![aperture_entry([0x31; 32], [0x41; 32]), aperture_entry([0x31; 32], [0x41; 32])]) => InvalidStructure, "C006 strictly ascending";
    aperture_above_65536_entries: with_aperture(ascending_aperture(MAX_READ_APERTURE_ENTRIES + 1)) => InvalidStructure, "C006 at most 65,536";
    aperture_entry_without_warp_id: with_aperture(vec![Value::Map(vec![(text("node_id"), Value::Bytes(vec![0x41; 32]))])]) => InvalidStructure, "C006 {node_id, warp_id}";
    aperture_entry_with_extra_key: with_aperture(vec![Value::Map(vec![(text("node_id"), Value::Bytes(vec![0x41; 32])), (text("warp_id"), Value::Bytes(vec![0x31; 32])), (text("type_id"), Value::Bytes(vec![0; 32]))])]) => InvalidStructure, "C006 {node_id, warp_id}";
    aperture_entry_short_node_id: with_aperture(vec![Value::Map(vec![(text("node_id"), Value::Bytes(vec![0x41; 31])), (text("warp_id"), Value::Bytes(vec![0x31; 32]))])]) => InvalidStructure, "C006 32 bytes";
    aperture_entry_not_map: with_aperture(vec![Value::Bytes(vec![0x41; 32])]) => InvalidStructure, "C006 maps";

    // Non-canonical encodings (Table 30 as amended).
    non_minimal_integer: edited("65756e6974731a00100008", "65756e6974731b0000000000100008") => NonCanonical, "Table 30: NonCanonical";
    indefinite_length_array: indefinite_aperture() => MalformedCanonicalBytes, "Table 30: UnsupportedCbor";
    unsorted_map_keys: edited(&format!("aa{KIND_ENTRY}{SCHEMA_ENTRY}"), &format!("aa{SCHEMA_ENTRY}{KIND_ENTRY}")) => NonCanonical, "Table 30: NonCanonical";
    duplicate_map_keys: edited(&format!("aa{KIND_ENTRY}"), &format!("ab{KIND_ENTRY}{KIND_ENTRY}")) => MalformedCanonicalBytes, "Table 30: DuplicateMapKey";
}

#[test]
fn units_zero_decodes() {
    let bytes = with_budget(|b| set(b, "units", Value::Integer(0)));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(
        invocation.semantic_budget().unwrap().units(),
        0,
        "C005: units = 0 is well formed"
    );
}

#[test]
fn units_max_decodes() {
    let bytes = with_budget(|b| set(b, "units", Value::Integer(u64::MAX.into())));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(
        invocation.semantic_budget().unwrap().units(),
        u64::MAX,
        "C005: 0 ..= 2^64 - 1"
    );
}

#[test]
fn empty_aperture_decodes() {
    let invocation = EchoOperationInvocation::from_canonical_bytes(&with_aperture(vec![])).unwrap();
    assert!(
        invocation.read_aperture().unwrap().entries().is_empty(),
        "C006: possibly empty"
    );
}

#[test]
fn aperture_of_65536_entries_decodes() {
    let bytes = with_aperture(ascending_aperture(MAX_READ_APERTURE_ENTRIES));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(
        invocation.read_aperture().unwrap().entries().len(),
        65_536,
        "C006: at most 65,536"
    );
}

// ---------------------------------------------------------------------------
// Other kinds: unchanged bytes and identity; the new fields are malformed.
// ---------------------------------------------------------------------------

/// A compare-and-set invocation written by the same hand encoder: grant
/// 32 x `11`, budget `{16, 4096, 4096}`, the golden's basis identities with
/// `commit_global_tick` 7 and `worldline_tick` 3, coordinate
/// `echo.fixture.Op.v1`, package 32 x `51`, node 32 x `41`, warp 32 x `31`,
/// replacement `after`, expected digest 32 x `61`.
const COMPARE_AND_SET_HEX: &str = "ab646b696e64782b616e63686f7265642d6e6f64652d6174746163686d656e742d636f6d706172652d616e642d7365742f763166736368656d61781c6563686f2e6f7065726174696f6e2d696e766f636174696f6e2f7631676e6f64655f69645820414141414141414141414141414141414141414141414141414141414141414167776172705f6964582031313131313131313131313131313131313131313131313131313131313131316a7061636b6167655f6964582051515151515151515151515151515151515151515151515151515151515151517064656c6567617465645f627564676574a3657374657073106a726561645f62797465731910006b77726974655f6279746573191000706576616c756174696f6e5f6261736973a867686561645f69645820242424242424242424242424242424242424242424242424242424242424242469636f6d6d69745f6964582023232323232323232323232323232323232323232323232323232323232323236a73746174655f726f6f74582025252525252525252525252525252525252525252525252525252525252525256c776f726c646c696e655f6964582026262626262626262626262626262626262626262626262626262626262626266e776f726c646c696e655f7469636b0372636f6d6d69745f676c6f62616c5f7469636b0778206170706c69636174696f6e5f62617369735f76616c75655f6964656e746974795820222222222222222222222222222222222222222222222222222222222222222278216170706c69636174696f6e5f62617369735f736368656d615f6964656e7469747958202121212121212121212121212121212121212121212121212121212121212121717265706c6163656d656e745f6279746573456166746572746f7065726174696f6e5f636f6f7264696e617465726563686f2e666978747572652e4f702e76317565787065637465645f76616c75655f646967657374582061616161616161616161616161616161616161616161616161616161616161617818617574686f726974795f6772616e745f6964656e7469747958201111111111111111111111111111111111111111111111111111111111111111";

/// The same fields for create-if-absent, with `absence_precondition`
/// `node-and-alpha-attachment-absent/v1` in place of the expected digest.
const CREATE_IF_ABSENT_HEX: &str = "ab646b696e64782c616e63686f7265642d6e6f64652d6174746163686d656e742d6372656174652d69662d616273656e742f763166736368656d61781c6563686f2e6f7065726174696f6e2d696e766f636174696f6e2f7631676e6f64655f69645820414141414141414141414141414141414141414141414141414141414141414167776172705f6964582031313131313131313131313131313131313131313131313131313131313131316a7061636b6167655f6964582051515151515151515151515151515151515151515151515151515151515151517064656c6567617465645f627564676574a3657374657073106a726561645f62797465731910006b77726974655f6279746573191000706576616c756174696f6e5f6261736973a867686561645f69645820242424242424242424242424242424242424242424242424242424242424242469636f6d6d69745f6964582023232323232323232323232323232323232323232323232323232323232323236a73746174655f726f6f74582025252525252525252525252525252525252525252525252525252525252525256c776f726c646c696e655f6964582026262626262626262626262626262626262626262626262626262626262626266e776f726c646c696e655f7469636b0372636f6d6d69745f676c6f62616c5f7469636b0778206170706c69636174696f6e5f62617369735f76616c75655f6964656e746974795820222222222222222222222222222222222222222222222222222222222222222278216170706c69636174696f6e5f62617369735f736368656d615f6964656e7469747958202121212121212121212121212121212121212121212121212121212121212121717265706c6163656d656e745f627974657345616674657274616273656e63655f707265636f6e646974696f6e78236e6f64652d616e642d616c7068612d6174746163686d656e742d616273656e742f7631746f7065726174696f6e5f636f6f7264696e617465726563686f2e666978747572652e4f702e76317818617574686f726974795f6772616e745f6964656e7469747958201111111111111111111111111111111111111111111111111111111111111111";

/// The compare-and-set invocation turned into an authored-effect one: kind
/// `edict-effect-program/v1`, no anchor or replacement, input `a0`.
fn effect_invocation() -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&unhex(COMPARE_AND_SET_HEX)).unwrap();
    set(&mut value, "kind", text("edict-effect-program/v1"));
    for key in [
        "node_id",
        "warp_id",
        "replacement_bytes",
        "expected_value_digest",
    ] {
        remove(&mut value, key);
    }
    insert(
        &mut value,
        text("application_input_bytes"),
        Value::Bytes(vec![0xa0]),
    );
    encode_canonical_cbor_v1(&value).unwrap()
}

/// A fixed-kind invocation decodes, re-encodes to the same bytes and keeps
/// the recipe identity: its bytes and identity are as before this change.
fn assert_unchanged(bytes: &[u8], kind: &str) {
    let invocation = EchoOperationInvocation::from_canonical_bytes(bytes).unwrap();
    assert_eq!(invocation.kind(), kind);
    assert_eq!(invocation.semantic_budget(), None);
    assert_eq!(invocation.read_aperture(), None);
    assert_eq!(hex(&invocation.to_canonical_bytes().unwrap()), hex(bytes));
    assert_eq!(
        invocation.identity().unwrap().as_hash(),
        domain_hash(b"echo:operation-invocation:v1\0", bytes)
    );
}

#[test]
fn compare_and_set_invocation_is_unchanged() {
    assert_unchanged(
        &unhex(COMPARE_AND_SET_HEX),
        "anchored-node-attachment-compare-and-set/v1",
    );
}

#[test]
fn create_if_absent_invocation_is_unchanged() {
    assert_unchanged(
        &unhex(CREATE_IF_ABSENT_HEX),
        "anchored-node-attachment-create-if-absent/v1",
    );
}

#[test]
fn effect_invocation_is_unchanged() {
    assert_unchanged(&effect_invocation(), "edict-effect-program/v1");
}

/// One of the other kinds' invocations with a bounded-read field added.
fn other_kind_with(bytes: Vec<u8>, key: &str) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&bytes).unwrap();
    let golden = decode_canonical_cbor_v1(&golden()).unwrap();
    let Value::Map(entries) = golden else {
        panic!("map")
    };
    let field = entries
        .into_iter()
        .find(|(k, _)| *k == text(key))
        .unwrap()
        .1;
    insert(&mut value, text(key), field);
    let edited = encode_canonical_cbor_v1(&value).unwrap();
    assert_ne!(
        hex(&edited),
        hex(&bytes),
        "the row changes its own baseline"
    );
    edited
}

malformed! {
    // C005: an invocation under any other profile with `semantic_budget`;
    // C006: any other field set is refused.
    compare_and_set_with_semantic_budget: other_kind_with(unhex(COMPARE_AND_SET_HEX), "semantic_budget") => InvalidStructure, "C005 other kind";
    compare_and_set_with_read_aperture: other_kind_with(unhex(COMPARE_AND_SET_HEX), "read_aperture") => InvalidStructure, "C006 other kind";
    create_if_absent_with_semantic_budget: other_kind_with(unhex(CREATE_IF_ABSENT_HEX), "semantic_budget") => InvalidStructure, "C005 other kind";
    create_if_absent_with_read_aperture: other_kind_with(unhex(CREATE_IF_ABSENT_HEX), "read_aperture") => InvalidStructure, "C006 other kind";
    effect_with_semantic_budget: other_kind_with(effect_invocation(), "semantic_budget") => InvalidStructure, "C005 other kind";
    effect_with_read_aperture: other_kind_with(effect_invocation(), "read_aperture") => InvalidStructure, "C006 other kind";
}

/// Issue Test Plan, "mutated-golden run finds no panic": every truncation
/// of the golden and every single-byte change by XOR with `01`, `80` and
/// `ff` decodes to a value or a typed refusal. Exhaustive and deterministic.
#[test]
fn mutated_golden_never_panics() {
    let golden = golden();
    for length in 0..golden.len() {
        assert!(
            EchoOperationInvocation::from_canonical_bytes(&golden[..length]).is_err(),
            "truncation to {length} bytes is refused"
        );
    }
    for offset in 0..golden.len() {
        for mask in [0x01_u8, 0x80, 0xff] {
            let mut bytes = golden.clone();
            bytes[offset] ^= mask;
            // Decodes to a value or a typed refusal; neither panics.
            let _ = EchoOperationInvocation::from_canonical_bytes(&bytes);
        }
    }
}

// ---------------------------------------------------------------------------
// Review of #1104: observation wrappers, the direct route, round trips.
// ---------------------------------------------------------------------------

/// The node the runtime-owner fixture's root store holds.
fn fixture_root() -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("bounded-read-invocation"),
        local_id: make_node_id("bounded-read-invocation-root"),
    }
}

/// A WAL-backed host with one retained observation under `attempt-1`.
fn observed_host() -> (TrustedRuntimeHost, warp_core::EchoOperationObservationV1) {
    let (mut owner, head_key) = runtime_host_with(OPEN_HOST, Wal::InMemory);
    let observation = owner
        .retain_echo_operation_observation_v1("attempt-1", head_key, &[fixture_root()])
        .expect("the observation is retained");
    (owner, observation)
}

/// The decoder refuses an observation wrapper around an anchorless
/// invocation, so the encoder must refuse to emit one.
#[test]
fn observed_bounded_read_invocation_does_not_encode() {
    let (_, observation) = observed_host();
    let observed = EchoOperationInvocation::from_canonical_bytes(&golden())
        .unwrap()
        .with_observation(observation);
    let error = observed
        .to_canonical_bytes()
        .expect_err("no wrapper is emitted");
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

/// Request binding refuses before it retains anything, so a retry under the
/// same request identity is refused again rather than returning stored bytes.
#[test]
fn bounded_read_request_binding_is_refused() {
    let (mut owner, _) = observed_host();
    let invocation = EchoOperationInvocation::from_canonical_bytes(&golden()).unwrap();
    for _ in 0..2 {
        owner
            .bind_echo_operation_request_v1("request-1", "attempt-1", invocation.clone())
            .expect_err("a bounded-read request is not bound");
    }
}

/// Every bounded-read value a caller can construct comes from decoding,
/// optionally followed by `with_observation`. Each decoded value re-encodes
/// to its bytes and decodes to itself; with an observation, encoding refuses.
#[test]
fn every_constructible_bounded_read_value_round_trips_or_refuses() {
    let (_, observation) = observed_host();
    let well_formed = [
        golden(),
        with_budget(|b| set(b, "units", Value::Integer(0))),
        with_budget(|b| set(b, "units", Value::Integer(u64::MAX.into()))),
        with_aperture(vec![]),
        with_aperture(vec![aperture_entry([0x31; 32], [0x41; 32])]),
        with_steps(100),
    ];
    for bytes in well_formed {
        let decoded = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
        let encoded = decoded.to_canonical_bytes().unwrap();
        assert_eq!(hex(&encoded), hex(&bytes), "encode(decode(x)) == x");
        assert_eq!(
            EchoOperationInvocation::from_canonical_bytes(&encoded).unwrap(),
            decoded
        );
        assert!(decoded
            .with_observation(observation.clone())
            .to_canonical_bytes()
            .is_err());
    }
}

/// The golden rebound to the host's real current writer basis, with the
/// installed package's application-basis schema.
fn current_basis_invocation(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Vec<u8> {
    let basis = owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            EchoOperationApplicationBasisV1::new(
                profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
                [0x22; 32],
            ),
        )
        .expect("Echo resolves the current basis");
    let tick = basis
        .commit_global_tick()
        .map_or(Value::Null, |tick| Value::Integer(tick.as_u64().into()));
    let hash = |bytes: [u8; 32]| Value::Bytes(bytes.to_vec());
    mutated(|value| {
        set(
            value,
            "evaluation_basis",
            Value::Map(vec![
                (
                    text("application_basis_schema_identity"),
                    hash(basis.application_basis().schema_identity()),
                ),
                (
                    text("application_basis_value_identity"),
                    hash(basis.application_basis().value_identity()),
                ),
                (text("commit_global_tick"), tick),
                (text("commit_id"), hash(basis.commit_id())),
                (
                    text("head_id"),
                    hash(*basis.writer_head().head_id.as_bytes()),
                ),
                (text("state_root"), hash(basis.state_root())),
                (
                    text("worldline_id"),
                    hash(*basis.writer_head().worldline_id.as_bytes()),
                ),
                (
                    text("worldline_tick"),
                    Value::Integer(basis.worldline_tick().as_u64().into()),
                ),
            ]),
        );
    })
}

/// The public direct route: every earlier check passes on a real basis,
/// and the bounded-read refusal of `current_application_basis` answers.
#[test]
fn direct_route_refuses_a_well_formed_invocation_as_execution_unavailable() {
    let (owner, head_key) = runtime_host(OPEN_HOST);
    let bytes = current_basis_invocation(&owner, head_key);
    let error = owner
        .admit_echo_operation_invocation(&invocation_policy(), &bytes)
        .expect_err("no bounded-read invocation is admitted");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable
    );
}
