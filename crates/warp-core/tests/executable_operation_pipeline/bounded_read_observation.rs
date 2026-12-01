// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A committed bounded read's Ambyte observation, digest and charge,
//! through the public host API only (flyingrobots/echo#1047: "The receipt
//! records the observation digest of flyingrobots/echo#1054, the
//! dependencies, the charge and the versions"; read by
//! flyingrobots/echo#1048).
//!
//! The host retains the observation its committed run produced and serves
//! it by submission and by receipt. The stored graph reproduces the typed
//! address `a` = (`01`^32, `02`^32, `03`^32) of Table 15 of the Ambyte
//! specification, so the five-byte success is vector T1 and the empty
//! success is vector T2. Expected digests are the specification's, from
//! `tests/fixtures/ambyte-typed-atom-vectors/appendix-a1-vectors.txt`; they
//! are never taken from Echo's output.

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};
use warp_core::{
    echo_operation_action_envelope_v1, make_head_id, make_node_id, make_type_id,
    AmbyteObservationV1, EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1,
    EchoBoundedReadGrantV1, EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy,
    EchoOperationApplicationBasisV1, EchoOperationBoundedReadCeilingsV1,
    EchoOperationBoundedReadHostPolicyV1, EchoOperationBudgetV1,
    EchoOperationInvocationAdmissionPolicy, EchoOperationReceiptV1, EngineBuilder, GraphStore,
    InboxPolicy, IngressTarget, NodeId, NodeRecord, PlaybackMode, SchedulerKind,
    TrustedRuntimeHost, TrustedRuntimeWalConfig, TypeId, WarpId, WorldlineId, WorldlineRuntime,
    WorldlineState, WriterHead, WriterHeadKey,
};

const PACKAGE_HEX: &str =
    include_str!("../fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const VECTORS: &str = include_str!("../fixtures/ambyte-typed-atom-vectors/appendix-a1-vectors.txt");
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

/// Table 15's address `a`: warp `01`^32, node `02`^32, type `03`^32.
const WARP: [u8; 32] = [0x01; 32];
const NODE: [u8; 32] = [0x02; 32];
const TYPE: [u8; 32] = [0x03; 32];

fn unhex(text: &str) -> Vec<u8> {
    hex::decode(text.trim()).expect("fixture hex decodes")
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

/// The specification's vector `name`: (length, SHA-256 digest, `enc_1`).
fn vector(name: &str) -> (usize, [u8; 32], Vec<u8>) {
    let line = VECTORS
        .lines()
        .find(|line| line.split_whitespace().next() == Some(name))
        .expect("the vector is listed");
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [_, length, digest, bytes] = fields[..] else {
        panic!("a vector line has four fields: {line}");
    };
    (
        length.parse().expect("a length"),
        unhex(digest).try_into().expect("32 bytes"),
        unhex(bytes),
    )
}

fn worldline() -> WorldlineId {
    WorldlineId::from_bytes(*blake3::hash(b"bounded-read-observation").as_bytes())
}

/// A host whose root node is `a`'s node in `a`'s warp, carrying `stored`
/// as an atom of `a`'s type, with no WAL and no package installed.
fn bare_host(stored: &'static [u8]) -> (TrustedRuntimeHost, WriterHeadKey) {
    bare_host_typed(stored, TypeId(TYPE))
}

/// As [`bare_host`], with the stored atom typed `stored_type`.
fn bare_host_typed(
    stored: &'static [u8],
    stored_type: TypeId,
) -> (TrustedRuntimeHost, WriterHeadKey) {
    let mut store = GraphStore::new(WarpId(WARP));
    store.insert_node(
        NodeId(NODE),
        NodeRecord {
            ty: make_type_id("bounded-read-observation-node"),
        },
    );
    store.set_node_attachment(
        NodeId(NODE),
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(stored_type, bytes::Bytes::from_static(stored)),
        )),
    );
    let head_key = WriterHeadKey {
        worldline_id: worldline(),
        head_id: make_head_id("bounded-read-observation-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(
            worldline(),
            WorldlineState::from_root_store(store, NodeId(NODE)).expect("one lawful root"),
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
    (
        TrustedRuntimeHost::new(runtime, engine).expect("the host initializes"),
        head_key,
    )
}

/// Grant A′ of ruling C009 Table 61 over the writer's worldline.
fn grant() -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: worldline(),
        }],
    )
    .expect("grant A′ is valid")
}

/// Installs the retained package and the bounded-read admission policy.
fn install_package(owner: &mut TrustedRuntimeHost) {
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
    let grant = grant();
    owner
        .install_bounded_read_admission_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                profile_digest("echo.operation.authority.explicit-read-view/v1"),
                grant.identity(),
                EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
            ),
            grant,
        )
        .expect("the policy and grant agree");
}

/// The bounded-read invocation on the host's current basis, reading `a`
/// and expecting `expected`.
fn read_invocation(
    owner: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
    expected: &[u8],
) -> Vec<u8> {
    read_invocation_of(owner, head_key, NODE, expected)
}

/// The bounded-read invocation on the host's current basis, reading the
/// node `node` of `a`'s warp at `a`'s type, with that node as its aperture
/// and its application basis, expecting `expected`.
fn read_invocation_of(
    owner: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
    node: [u8; 32],
    expected: &[u8],
) -> Vec<u8> {
    let package = unhex(PACKAGE_HEX);
    let input = encode_canonical_cbor_v1(&Value::Map(vec![
        (
            text("address"),
            Value::Map(vec![
                (text("nodeId"), bytes32(node)),
                (text("typeId"), bytes32(TYPE)),
                (text("warpId"), bytes32(WARP)),
            ]),
        ),
        (text("expected"), Value::Bytes(expected.to_vec())),
    ]))
    .expect("the input encodes");
    let schema = profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1");
    // The authored application-basis selection, `address.nodeId` (C016 N10).
    let basis = owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            EchoOperationApplicationBasisV1::new(schema, node),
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
                (text("node_id"), bytes32(node)),
                (text("warp_id"), bytes32(WARP)),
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
                (text("application_basis_value_identity"), bytes32(node)),
                (text("application_basis_schema_identity"), bytes32(schema)),
            ]),
        ),
        (text("operation_coordinate"), text(COORDINATE)),
        (text("application_input_bytes"), Value::Bytes(input)),
        (
            text("authority_grant_identity"),
            bytes32(grant().identity()),
        ),
    ]))
    .expect("the invocation encodes")
}

/// Submits the read of `a` expecting `expected`, ticks once, and returns
/// the submission and its committed receipt.
fn commit_read(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    expected: &[u8],
) -> ([u8; 32], EchoOperationReceiptV1) {
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_invocation(owner, head_key, expected),
    )
    .expect("public invocation decoding accepts the read");
    let submission_id = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    owner.tick_once().expect("the pass runs");
    let Some(EchoOperationActionOutcomeV1::Committed(receipt)) =
        owner.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!(
            "the read commits: {:?}",
            owner.echo_operation_action_admission_obstruction_v1(&submission_id)
        );
    };
    (submission_id, (**receipt).clone())
}

/// The observation served by submission, checked equal to the one served
/// by receipt.
fn observation_of(
    owner: &TrustedRuntimeHost,
    submission_id: &[u8; 32],
    receipt: &EchoOperationReceiptV1,
) -> AmbyteObservationV1 {
    let by_submission = owner
        .echo_operation_bounded_read_observation_v1(submission_id)
        .expect("a committed read's observation is served by submission")
        .clone();
    let by_receipt = owner
        .echo_operation_bounded_read_observation_by_receipt_v1(receipt)
        .expect("a committed read's observation is served by receipt");
    assert_eq!(*by_receipt, by_submission);
    by_submission
}

/// The five-byte success is vector T1: `value(Bytes "alpha")`, read
/// `atom(a)`, `C = (5 + 5) + 2 + 1 = 13` (Table 15).
#[test]
fn five_byte_success_serves_vector_t1_with_charge_13() {
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    let (submission_id, receipt) = commit_read(&mut owner, head_key, b"alpha");
    let observation = observation_of(&owner, &submission_id, &receipt);
    let (length, digest, bytes) = vector("T1");
    assert_eq!(observation.charge(), 13);
    assert_eq!(observation.encode().len(), length);
    assert_eq!(hex::encode(observation.encode()), hex::encode(bytes));
    assert_eq!(hex::encode(observation.digest()), hex::encode(digest));
}

/// The empty success is vector T2: `value(Bytes "")`, read `atom(a)`,
/// `C = 5 + 2 + 1 = 8` (Table 15).
#[test]
fn empty_success_serves_vector_t2_with_charge_8() {
    let (mut owner, head_key) = bare_host(b"");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    let (submission_id, receipt) = commit_read(&mut owner, head_key, b"");
    let observation = observation_of(&owner, &submission_id, &receipt);
    let (_, digest, bytes) = vector("T2");
    assert_eq!(observation.charge(), 8);
    assert_eq!(hex::encode(observation.encode()), hex::encode(bytes));
    assert_eq!(hex::encode(observation.digest()), hex::encode(digest));
}

/// A fresh writer host reopening the filesystem WAL serves the identical
/// observation bytes, digest and charge for the committed read.
#[test]
fn reopened_host_serves_identical_observation() {
    let wal_dir = super::TempWalDir::new();
    let (submission_id, receipt, before) = {
        let (mut owner, head_key) = bare_host(b"alpha");
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
        let (submission_id, receipt) = commit_read(&mut owner, head_key, b"alpha");
        let before = observation_of(&owner, &submission_id, &receipt);
        (submission_id, receipt, before)
    };
    let (mut reopened, _) = bare_host(b"alpha");
    reopened
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh writer host activates against the WAL");
    let after = observation_of(&reopened, &submission_id, &receipt);
    assert_eq!(after.encode(), before.encode());
    assert_eq!(after.digest(), before.digest());
    assert_eq!(after.charge(), before.charge());
    assert_eq!(hex::encode(after.digest()), hex::encode(vector("T1").1));
}

/// Table 15's address `a′`: node `09`^32 in `a`'s warp, which the stored
/// graph does not hold.
const GONE: [u8; 32] = [0x09; 32];

/// Submits a read of `node` expecting `expected` and ticks once. Returns
/// the submission, the basis before and after the pass, and the steps.
fn attempt_read(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    node: [u8; 32],
) -> (
    [u8; 32],
    warp_core::EchoOperationEvaluationBasisV1,
    warp_core::EchoOperationEvaluationBasisV1,
    usize,
) {
    let schema = profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1");
    let application_basis = EchoOperationApplicationBasisV1::new(schema, node);
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the basis before the read");
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_invocation_of(owner, head_key, node, b"alpha"),
    )
    .expect("public invocation decoding accepts the read");
    let submission_id = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    let steps = owner.tick_once().expect("the pass runs").len();
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&submission_id),
        None,
        "admission accepts the read"
    );
    let after = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the basis after the read");
    (submission_id, before, after, steps)
}

/// A language failure through the public `tick_once` (ruling C016, Table
/// 66 tag 6): `Failed`, with the observation the specification's vector
/// `name` lists and charge 5, and no commit: no step, and the parent and
/// frontier unchanged (C016 N6-b).
fn assert_failed_without_commit(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    node: [u8; 32],
    name: &str,
) -> [u8; 32] {
    let (submission_id, before, after, steps) = attempt_read(owner, head_key, node);
    let outcome = owner.echo_operation_action_outcome_v1(&submission_id);
    let Some(EchoOperationActionOutcomeV1::BoundedRead(result)) = outcome else {
        panic!("a language failure is published as Failed, not the interim refusal: {outcome:?}");
    };
    let warp_core::EchoOperationBoundedReadArmV1::Failed {
        observation: recorded,
        coverage,
        ..
    } = result.arm()
    else {
        panic!("the arm is Failed (C016 Table 66 tag 6): {result:?}");
    };
    // The aperture holds the read's node, so no read is uncovered (C014 K4).
    assert!(coverage.is_empty(), "{coverage:?}");
    // An Attempt coordinate naming the unchanged parent (C016 N2 rule 3).
    let Some(warp_core::EchoOperationActionCoordinateV1::Attempt(coordinate)) = result.coordinate()
    else {
        panic!("a unit with no commit gives an Attempt coordinate: {result:?}");
    };
    assert_eq!(coordinate.writer_head(), head_key);
    assert_eq!(coordinate.parent_commit_id(), before.commit_id());
    assert_eq!(coordinate.parent_frontier_tick(), before.worldline_tick());
    assert_eq!(coordinate.member_index(), 0);
    let recorded = recorded.clone();
    assert_eq!(steps, 0, "no commit: the pass makes no step");
    assert_eq!(
        after.commit_id(),
        before.commit_id(),
        "the parent is unchanged"
    );
    assert_eq!(
        after.worldline_tick(),
        before.worldline_tick(),
        "the frontier is unchanged"
    );
    assert_eq!(after.state_root(), before.state_root());
    let observation = owner
        .echo_operation_bounded_read_observation_v1(&submission_id)
        .expect("the failed read's observation is published");
    let (length, digest, bytes) = vector(name);
    assert_eq!(observation.charge(), 5, "one failed read is charged 5");
    assert_eq!(observation.encode().len(), length);
    assert_eq!(hex::encode(observation.encode()), hex::encode(bytes));
    assert_eq!(hex::encode(observation.digest()), hex::encode(digest));
    // The record carries the same canonical bytes the accessor serves.
    assert_eq!(recorded, observation.encode());
    submission_id
}

/// The missing slot: `a′` holds nothing, so the read fails `missing` and
/// records `atom_absent(a′)`: vector T3, charge 5 (Table 15).
#[test]
fn missing_slot_publishes_failed_t3_without_commit() {
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
}

/// The wrong type: `a`'s node holds an atom of another type, so the read
/// fails `wrong_type` and records `atom(a)`: vector T4, charge 5.
#[test]
fn wrong_type_publishes_failed_t4_without_commit() {
    let (mut owner, head_key) = bare_host_typed(b"alpha", make_type_id("not-the-read-type"));
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    assert_failed_without_commit(&mut owner, head_key, NODE, "T4");
}

/// A fresh writer host reopening the filesystem WAL recovers the identical
/// outcomes and observations of both failures (C016 N4: the language
/// results are re-derived at the frozen parent).
#[test]
fn reopened_host_recovers_identical_failed_outcomes() {
    let wal_dir = super::TempWalDir::new();
    let recorded = {
        let (mut owner, head_key) = bare_host_typed(b"alpha", make_type_id("not-the-read-type"));
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
        let missing = assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
        let wrong_type = assert_failed_without_commit(&mut owner, head_key, NODE, "T4");
        [missing, wrong_type].map(|submission_id| {
            (
                submission_id,
                owner
                    .echo_operation_action_outcome_v1(&submission_id)
                    .cloned()
                    .expect("published"),
                owner
                    .echo_operation_bounded_read_observation_v1(&submission_id)
                    .cloned()
                    .expect("published"),
            )
        })
    };
    let (reopened, _) = bare_host_typed(b"alpha", make_type_id("not-the-read-type"));
    let mut reopened = reopened;
    reopened
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh writer host activates against the WAL");
    for (submission_id, outcome, observation) in recorded {
        assert_eq!(
            reopened.echo_operation_action_outcome_v1(&submission_id),
            Some(&outcome)
        );
        let recovered = reopened
            .echo_operation_bounded_read_observation_v1(&submission_id)
            .expect("the recovered observation is published");
        assert_eq!(recovered.encode(), observation.encode());
        assert_eq!(recovered.digest(), observation.digest());
        assert_eq!(recovered.charge(), 5);
    }
}
