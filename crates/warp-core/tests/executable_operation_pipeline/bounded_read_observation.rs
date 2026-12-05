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
#[cfg(feature = "host_test")]
use warp_core::causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget};
use warp_core::{
    echo_operation_action_envelope_v1, make_head_id, make_node_id, make_type_id,
    AmbyteObservationV1, EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1,
    EchoBoundedReadGrantV1, EchoBoundedReadObservationLookupV1, EchoOperationActionOutcomeV1,
    EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy, EchoOperationReceiptV1,
    EngineBuilder, GraphStore, InboxPolicy, IngressTarget, NodeId, NodeRecord, PlaybackMode,
    SchedulerKind, TrustedRuntimeHost, TrustedRuntimeWalConfig, TypeId, WarpId, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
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

/// What the host serves by submission, checked equal to what it serves by
/// receipt.
fn lookup_of(
    owner: &TrustedRuntimeHost,
    submission_id: &[u8; 32],
    receipt: &EchoOperationReceiptV1,
) -> EchoBoundedReadObservationLookupV1 {
    let by_submission = owner
        .echo_operation_bounded_read_observation_v1(submission_id)
        .expect("a committed read's observation is served by submission");
    let by_receipt = owner
        .echo_operation_bounded_read_observation_by_receipt_v1(receipt)
        .expect("a committed read's observation is served by receipt");
    assert_eq!(by_receipt, by_submission);
    by_submission
}

/// The full observation of a cache hit.
fn observation_of(
    owner: &TrustedRuntimeHost,
    submission_id: &[u8; 32],
    receipt: &EchoOperationReceiptV1,
) -> AmbyteObservationV1 {
    match lookup_of(owner, submission_id, receipt) {
        EchoBoundedReadObservationLookupV1::Retained(observation) => observation,
        other @ EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(_) => {
            panic!("the observation is retained: {other:?}")
        }
    }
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

/// T1's canonical length (Appendix A.1): the size one retained observation
/// of the five-byte success takes in the cache.
fn t1_length() -> u64 {
    u64::try_from(vector("T1").0).expect("a small length")
}

/// Commits `count` reads of `a` on successive bases and returns each
/// submission and receipt, oldest first.
fn commit_many(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    count: usize,
) -> Vec<([u8; 32], EchoOperationReceiptV1)> {
    (0..count)
        .map(|_| commit_read(owner, head_key, b"alpha"))
        .collect()
}

/// Many commits exceed a ceiling of two T1 observations: the cache stays at
/// or under it, the two most recent are served in full, and every evicted
/// one still serves T1's digest and charge 13 with `ObservationBytesNotRetained`.
#[test]
fn cache_stays_within_its_ceiling_and_evicted_reads_keep_digest_and_charge() {
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    let ceiling = 2 * t1_length();
    owner.set_echo_operation_bounded_read_observation_cache_ceiling_v1(ceiling);
    let commits = commit_many(&mut owner, head_key, 5);
    assert!(owner.echo_operation_bounded_read_observation_cache_bytes_v1() <= ceiling);
    let (_, digest, bytes) = vector("T1");
    let (evicted, recent) = commits.split_at(3);
    for (submission_id, receipt) in evicted {
        match lookup_of(&owner, submission_id, receipt) {
            EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(facts) => {
                assert_eq!(hex::encode(facts.digest()), hex::encode(digest));
                assert_eq!(facts.charge(), 13);
                assert_eq!(
                    facts.outcome_kind(),
                    warp_core::EchoBoundedReadObservationOutcomeKindV1::Value
                );
            }
            other @ EchoBoundedReadObservationLookupV1::Retained(_) => {
                panic!("an evicted read keeps only its facts: {other:?}")
            }
        }
    }
    for (submission_id, receipt) in recent {
        let observation = observation_of(&owner, submission_id, receipt);
        assert_eq!(hex::encode(observation.encode()), hex::encode(&bytes));
    }
    assert!(owner.echo_operation_bounded_read_observation_cache_bytes_v1() <= ceiling);
}

/// A host reopened under a ceiling of one T1 observation rebuilds only the
/// most recent read in full; the older ones keep digest and charge.
#[test]
fn reopen_rebuilds_only_the_most_recent_within_the_ceiling() {
    let wal_dir = super::TempWalDir::new();
    let commits = {
        let (mut owner, head_key) = bare_host(b"alpha");
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
        commit_many(&mut owner, head_key, 3)
    };
    let (mut reopened, _) = bare_host(b"alpha");
    reopened.set_echo_operation_bounded_read_observation_cache_ceiling_v1(t1_length());
    reopened
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh writer host activates against the WAL");
    assert!(reopened.echo_operation_bounded_read_observation_cache_bytes_v1() <= t1_length());
    let (_, digest, bytes) = vector("T1");
    let (older, latest) = commits.split_at(2);
    for (submission_id, receipt) in older {
        let EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(facts) =
            lookup_of(&reopened, submission_id, receipt)
        else {
            panic!("an older read is not rebuilt in full");
        };
        assert_eq!(hex::encode(facts.digest()), hex::encode(digest));
        assert_eq!(facts.charge(), 13);
    }
    let (submission_id, receipt) = &latest[0];
    let observation = observation_of(&reopened, submission_id, receipt);
    assert_eq!(hex::encode(observation.encode()), hex::encode(bytes));
}

/// The retained observation of an evaluated read, committed or not.
fn retained(owner: &TrustedRuntimeHost, submission_id: &[u8; 32]) -> AmbyteObservationV1 {
    match owner.echo_operation_bounded_read_observation_v1(submission_id) {
        Some(EchoBoundedReadObservationLookupV1::Retained(observation)) => observation,
        other => panic!("the observation is published and retained: {other:?}"),
    }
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
    let observation = retained(owner, &submission_id);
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
                retained(&owner, &submission_id),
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
        let recovered = retained(&reopened, &submission_id);
        assert_eq!(recovered.encode(), observation.encode());
        assert_eq!(recovered.digest(), observation.digest());
        assert_eq!(recovered.charge(), 5);
    }
}

/// C016 N1 rule 6: recovery sets the global tick to the maximum over
/// commits and attempts. Failures at pass ticks 1 and 2 on a fresh
/// worldline, a reopen, one more pass, and a second reopen succeed.
#[test]
fn reopen_restores_the_global_tick_of_durable_attempts() {
    let wal_dir = super::TempWalDir::new();
    let open = |stored_type| {
        let (mut owner, head_key) = bare_host_typed(b"alpha", stored_type);
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        (owner, head_key)
    };
    let wrong = || make_type_id("not-the-read-type");
    {
        let (mut owner, head_key) = open(wrong());
        install_package(&mut owner);
        assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
        assert_failed_without_commit(&mut owner, head_key, NODE, "T4");
        assert_eq!(owner.runtime().global_tick().as_u64(), 2);
    }
    {
        let (mut owner, head_key) = open(wrong());
        assert_eq!(
            owner.runtime().global_tick().as_u64(),
            2,
            "the reopened global tick is the last durable attempt's"
        );
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            read_invocation_of(&owner, head_key, [0x0a; 32], b"alpha"),
        )
        .expect("public invocation decoding accepts the read");
        owner
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the read is durably submitted");
        owner.tick_once().expect("the third pass runs");
        assert_eq!(owner.runtime().global_tick().as_u64(), 3);
    }
    let _reopened = open(wrong());
}

/// C016 N4 rule 2, pending custody: activation over a runtime that holds a
/// durably accepted Action with its retained ticket and its envelope in the
/// inbox, and no terminal outcome, succeeds; the Action is re-admitted from
/// its durable acceptance and settles once its head runs. Public admission cannot make a bounded read void (it refuses an
/// under-delegated read first), so the pending Action here is one admitted
/// to a dormant head: it holds its ticket in that head's inbox.
#[cfg(feature = "host_test")]
#[test]
fn activation_accepts_a_pending_ticketed_action() {
    let wal_dir = super::TempWalDir::new();
    let (owner, head_key) = bare_host(b"alpha");
    let dormant = WriterHeadKey {
        worldline_id: head_key.worldline_id,
        head_id: make_head_id("bounded-read-observation-dormant"),
    };
    let mut parts = owner.into_parts();
    parts
        .runtime_mut()
        .register_writer_head(WriterHead::with_routing(
            dormant,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            false,
        ))
        .expect("the second head registers");
    let mut owner = TrustedRuntimeHost::from_parts(parts);
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    install_package(&mut owner);
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: dormant },
        read_invocation_of(&owner, dormant, NODE, b"alpha"),
    )
    .expect("public invocation decoding accepts the read");
    let read = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    let set = |owner: TrustedRuntimeHost, eligibility| {
        let mut parts = owner.into_parts();
        parts
            .runtime_mut()
            .set_head_eligibility(dormant, eligibility)
            .expect("the head's eligibility changes");
        TrustedRuntimeHost::from_parts(parts)
    };
    let mut owner = set(owner, warp_core::HeadEligibility::Dormant);
    // The same pass commits a read on the running head, so the pass is
    // durable (an unrecorded pass's global tick predates C016, N1 rule 6).
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_invocation(&owner, head_key, b"alpha"),
    )
    .expect("public invocation decoding accepts the read");
    owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted");
    assert_eq!(owner.tick_once().expect("the pass runs").len(), 1);
    assert!(owner.echo_operation_action_outcome_v1(&read).is_none());
    assert!(owner
        .echo_operation_action_admission_obstruction_v1(&read)
        .is_none());
    drop(owner.detach_runtime_wal_for_test());
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("pending custody activates");
    let mut owner = set(owner, warp_core::HeadEligibility::Admitted);
    owner.run_until_idle(8).expect("the head drains");
    // Re-admitted on the reopened runtime, it is decided against the parent
    // the running head's commit made: its claimed basis no longer holds, so
    // it is refused stale (C016 Table 66 tag 5) in an attempt record.
    let Some(EchoOperationActionOutcomeV1::BoundedRead(result)) =
        owner.echo_operation_action_outcome_v1(&read)
    else {
        panic!("the re-admitted Action settles");
    };
    assert!(matches!(
        result.arm(),
        warp_core::EchoOperationBoundedReadArmV1::RefusedStale { .. }
    ));
}

/// Activates a WAL over `owner`'s runtime as it stands: the runtime keeps
/// its tickets and inbox, and activation must find custody for each.
#[cfg(feature = "host_test")]
fn reactivate(owner: &mut TrustedRuntimeHost, wal_dir: &super::TempWalDir) {
    drop(owner.detach_runtime_wal_for_test());
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("activation finds custody for every ticket and inbox envelope");
}

/// C016 N4 rule 2, pending custody on the real path: a durably accepted
/// read whose pass was void (an injected infrastructure interruption) keeps
/// its ticket and its inbox envelope; activation accepts them and the read
/// settles on a later pass.
#[cfg(feature = "host_test")]
#[test]
fn activation_accepts_a_void_read_with_its_ticket() {
    let wal_dir = super::TempWalDir::new();
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    install_package(&mut owner);
    // Two reads in one unit: the injected interruption voids one, and the
    // other commits, so the pass is durable (an unrecorded pass's global
    // tick predates C016, N1 rule 6).
    let reads = [b"alpha".as_slice(), b"omega".as_slice()].map(|expected| {
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            read_invocation(&owner, head_key, expected),
        )
        .expect("public invocation decoding accepts the read");
        owner
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the read is durably submitted")
            .submission_id
    });
    owner.inject_bounded_read_void_for_test();
    assert_eq!(owner.tick_once().expect("the pass runs").len(), 1);
    let pending = reads
        .into_iter()
        .filter(|read| owner.echo_operation_action_outcome_v1(read).is_none())
        .collect::<Vec<_>>();
    let [void] = pending[..] else {
        panic!("exactly one read is void: {pending:?}");
    };
    assert_eq!(
        owner.runtime().ticketed_runtime_ingress_count(),
        2,
        "the void read keeps its ticket beside the committed read's"
    );
    reactivate(&mut owner, &wal_dir);
    owner.run_until_idle(8).expect("the head drains");
    // Re-admitted after the commit moved its parent, it is decided stale.
    assert!(
        owner.echo_operation_action_outcome_v1(&void).is_some(),
        "the re-admitted read settles"
    );
}

/// C016 N4 rule 2, terminal-by-attempt custody: a failed read's ticket has
/// no receipt correlation; its validated attempt record is its custody.
#[cfg(feature = "host_test")]
#[test]
fn activation_accepts_an_attempt_terminal_ticket() {
    let wal_dir = super::TempWalDir::new();
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    install_package(&mut owner);
    let read = assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
    assert_eq!(owner.runtime().ticketed_runtime_ingress_count(), 1);
    let before = owner.echo_operation_action_outcome_v1(&read).cloned();
    reactivate(&mut owner, &wal_dir);
    assert_eq!(
        owner.echo_operation_action_outcome_v1(&read).cloned(),
        before
    );
}

/// Copies the WAL directory `from` into the fresh directory `to`, file by
/// file: a snapshot of the log as it stood.
#[cfg(feature = "host_test")]
fn copy_wal(from: &std::path::Path, to: &std::path::Path) {
    for entry in std::fs::read_dir(from).expect("the WAL directory lists") {
        let entry = entry.expect("a WAL entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a file type").is_dir() {
            std::fs::create_dir_all(&target).expect("the subdirectory is creatable");
            copy_wal(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("the WAL file copies");
        }
    }
}

/// C016 N4 rule 2, an orphan ticket: a runtime that holds a ticket with no
/// custody in the log is refused at activation. The read is durably
/// accepted, the log is snapshotted, and the read then fails in an attempt
/// record that only the original log holds. Over the snapshot, the ticket
/// has no receipt correlation, no attempt member and no envelope in its
/// head's inbox, so activation refuses with `TicketedIngress`. The same
/// runtime activates over the original log (the control).
#[cfg(feature = "host_test")]
#[test]
fn activation_refuses_an_orphan_ticket() {
    let wal_dir = super::TempWalDir::new();
    let snapshot = super::TempWalDir::new();
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    install_package(&mut owner);
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_invocation_of(&owner, head_key, GONE, b"alpha"),
    )
    .expect("public invocation decoding accepts the read");
    let read = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    copy_wal(wal_dir.path(), snapshot.path());
    assert!(owner.tick_once().expect("the pass runs").is_empty());
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&read),
        Some(EchoOperationActionOutcomeV1::BoundedRead(_))
    ));
    assert_eq!(owner.runtime().ticketed_runtime_ingress_count(), 1);

    drop(owner.detach_runtime_wal_for_test());
    let refusal = owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(snapshot.path()))
        .expect_err("a ticket with no custody is refused");
    assert!(
        matches!(
            refusal,
            warp_core::TrustedRuntimeHostError::Wal(
                warp_core::TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                    gap: warp_core::RuntimeWalActivationGap::TicketedIngress,
                }
            )
        ),
        "{refusal:?}"
    );
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the ticket's attempt record is its custody");
}

// =============================================================================
// flyingrobots/echo#1073: a static admission refusal becomes terminal once its
// record is durable (ruling C007 M5; C016 tag 10).
// =============================================================================

/// The basis Echo resolves now for a read of `node`.
fn current_basis(
    owner: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
    node: [u8; 32],
) -> warp_core::EchoOperationEvaluationBasisV1 {
    let schema = profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1");
    owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            EchoOperationApplicationBasisV1::new(schema, node),
        )
        .expect("Echo resolves the basis")
}

/// Installs the bounded-read admission policy and grant only, with no
/// package, so an invocation naming the retained package is refused
/// `OperationUnavailable` (tag 10 code 2).
fn install_admission_only(owner: &mut TrustedRuntimeHost) {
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

/// The baseline RED of #1073: on a filesystem WAL, a read refused
/// `OperationUnavailable` because its package is not installed stays
/// refused once its record is durable. Installing the package later does
/// not revive it: the next pass neither admits nor commits it, and a
/// reopened host still holds the refusal as terminal.
#[test]
fn later_installation_does_not_revive_refusal() {
    let wal_dir = super::TempWalDir::new();
    let (submission_id, before) = {
        let (mut owner, head_key) = bare_host(b"alpha");
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        install_admission_only(&mut owner);
        let invocation = read_invocation(&owner, head_key, b"alpha");
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("public invocation decoding accepts the read");
        let submission_id = owner
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the read is durably submitted")
            .submission_id;
        owner.tick_once().expect("the pass runs");
        let refused = owner.echo_operation_action_admission_obstruction_v1(&submission_id);
        assert_eq!(
            refused,
            Some(warp_core::EchoOperationInvocationAdmissionErrorKind::OperationUnavailable),
            "the read is refused at admission"
        );

        install_package(&mut owner);
        assert_eq!(owner.tick_once().expect("the next pass runs").len(), 0);
        assert_eq!(
            owner.echo_operation_action_admission_obstruction_v1(&submission_id),
            refused,
            "a later installation does not revive a durable refusal"
        );
        assert!(
            owner
                .echo_operation_action_outcome_v1(&submission_id)
                .is_none(),
            "the revived read never commits"
        );
        (submission_id, current_basis(&owner, head_key, NODE))
    };
    let (mut reopened, head_key) = bare_host(b"alpha");
    reopened
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh writer host activates against the WAL");
    assert_eq!(
        reopened.echo_operation_action_admission_obstruction_v1(&submission_id),
        Some(warp_core::EchoOperationInvocationAdmissionErrorKind::OperationUnavailable),
        "the refusal recovers terminal"
    );
    reopened
        .tick_once()
        .expect("a pass on the reopened host runs");
    assert!(reopened
        .echo_operation_action_outcome_v1(&submission_id)
        .is_none());
    assert_eq!(
        current_basis(&reopened, head_key, NODE).commit_id(),
        before.commit_id()
    );
}

/// Submits `invocation` as an Action on `head_key` with a durable
/// acknowledgement and returns its submission.
fn submit_action(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    invocation: Vec<u8>,
) -> [u8; 32] {
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head_key }, invocation)
            .expect("public invocation decoding accepts the invocation");
    owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the Action is durably submitted")
        .submission_id
}

/// A fresh host on `alpha` writing to the WAL at `dir`.
fn reopen(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey) {
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(dir))
        .expect("a fresh writer host activates against the WAL");
    (owner, head_key)
}

/// A host on a filesystem WAL with the admission policy and no package,
/// holding one durably accepted read of `alpha` that admission will refuse
/// `OperationUnavailable`.
fn refusable_read(dir: &std::path::Path) -> (TrustedRuntimeHost, [u8; 32]) {
    let (mut owner, head_key) = reopen(dir);
    install_admission_only(&mut owner);
    let invocation = read_invocation(&owner, head_key, b"alpha");
    let submission_id = submit_action(&mut owner, head_key, invocation);
    (owner, submission_id)
}

/// After reopening, installing the package and running a pass, a terminal
/// refusal stays refused and the read never commits.
fn assert_recovers_terminal(dir: &std::path::Path, submission_id: &[u8; 32]) {
    let (mut reopened, _) = reopen(dir);
    assert_eq!(
        reopened.echo_operation_action_admission_obstruction_v1(submission_id),
        Some(warp_core::EchoOperationInvocationAdmissionErrorKind::OperationUnavailable)
    );
    assert!(reopened.echo_operation_action_admission_refusal_is_terminal_v1(submission_id));
    install_package(&mut reopened);
    reopened
        .tick_once()
        .expect("a pass on the reopened host runs");
    assert!(reopened
        .echo_operation_action_outcome_v1(submission_id)
        .is_none());
    assert!(reopened.echo_operation_action_admission_refusal_is_terminal_v1(submission_id));
}

/// C007 Table 46, first witness: the process stops before the refusal
/// record is durable. The live host never publishes the refusal, and the
/// reopened host finds the read pending and admits it again against the
/// installation then current, so it commits.
#[cfg(feature = "host_test")]
#[test]
fn refusal_interrupted_before_durable_is_admitted_again() {
    let wal_dir = super::TempWalDir::new();
    let submission_id = {
        let (mut owner, submission_id) = refusable_read(wal_dir.path());
        owner
            .inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
                FilesystemWalFaultTarget::FlushCommit,
            ))
            .expect("the fault plan installs");
        assert!(
            owner.tick_once().is_err(),
            "the pass returns the write error"
        );
        assert_eq!(
            owner.echo_operation_action_admission_obstruction_v1(&submission_id),
            None,
            "a refusal that is not durable is not published"
        );
        submission_id
    };
    let (mut reopened, _) = reopen(wal_dir.path());
    assert_eq!(
        reopened.echo_operation_action_admission_obstruction_v1(&submission_id),
        None
    );
    install_package(&mut reopened);
    reopened.tick_once().expect("the pass runs");
    assert!(matches!(
        reopened.echo_operation_action_outcome_v1(&submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}

/// C007 Table 46, second witness: the record is durable but the live host
/// does not publish it, because its sync failed and the store cannot show
/// it durable. The live host keeps the read pending; the reopened host
/// reads the refusal as terminal.
#[cfg(feature = "host_test")]
#[test]
fn durable_unpublished_refusal_recovers_terminal() {
    let wal_dir = super::TempWalDir::new();
    let submission_id = {
        let (mut owner, submission_id) = refusable_read(wal_dir.path());
        owner
            .inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
                FilesystemWalFaultTarget::CommitMarkerSync,
            ))
            .expect("the fault plan installs");
        assert!(
            owner.tick_once().is_err(),
            "the pass returns the sync error"
        );
        assert_eq!(
            owner.echo_operation_action_admission_obstruction_v1(&submission_id),
            None,
            "a refusal not known durable is not published"
        );
        submission_id
    };
    assert_recovers_terminal(wal_dir.path(), &submission_id);
}

/// C007 Table 46, third witness: the refusal is published, then the
/// process stops. It is terminal live and after reopening.
#[test]
fn published_refusal_recovers_terminal() {
    let wal_dir = super::TempWalDir::new();
    let submission_id = {
        let (mut owner, submission_id) = refusable_read(wal_dir.path());
        owner.tick_once().expect("the pass runs");
        assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
        submission_id
    };
    assert_recovers_terminal(wal_dir.path(), &submission_id);
}

/// C007 Table 46, fourth witness: the write reaches durable storage and
/// then reports an error. The live host publishes the refusal only once
/// the store shows it durable, and it recovers terminal.
#[cfg(feature = "host_test")]
#[test]
fn refusal_write_reporting_an_error_publishes_once_durable() {
    let wal_dir = super::TempWalDir::new();
    let submission_id = {
        let (mut owner, submission_id) = refusable_read(wal_dir.path());
        owner
            .inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
                FilesystemWalFaultTarget::CommitMarkerSynced,
            ))
            .expect("the fault plan installs");
        owner
            .tick_once()
            .expect("the store shows the record durable, so the pass succeeds");
        assert_eq!(
            owner.echo_operation_action_admission_obstruction_v1(&submission_id),
            Some(warp_core::EchoOperationInvocationAdmissionErrorKind::OperationUnavailable)
        );
        assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
        submission_id
    };
    assert_recovers_terminal(wal_dir.path(), &submission_id);
}

/// `invocation` with the top-level field `key` replaced by `value`.
fn with_field(invocation: &[u8], key: &str, value: Value) -> Vec<u8> {
    let Value::Map(mut fields) =
        echo_edict_canonical::decode_canonical_cbor_v1(invocation).expect("the invocation decodes")
    else {
        panic!("an invocation is a map");
    };
    let field = fields
        .iter_mut()
        .find(|(name, _)| *name == text(key))
        .expect("the field exists");
    field.1 = value;
    encode_canonical_cbor_v1(&Value::Map(fields)).expect("the invocation encodes")
}

/// C007 Table 46, last row: every refusal published as terminal recovers
/// terminal, across codes with each identity form: code 1 (the raw-envelope
/// digest), code 8 (policy), code 13 (semantic budget) and code 2.
#[test]
fn every_refusal_published_as_terminal_recovers_terminal() {
    use warp_core::EchoOperationInvocationAdmissionErrorKind as Kind;
    let wal_dir = super::TempWalDir::new();
    let refused = {
        let (mut owner, head_key) = reopen(wal_dir.path());
        install_package(&mut owner);
        let valid = read_invocation(&owner, head_key, b"alpha");
        let malformed = warp_core::IngressEnvelope::local_intent(
            IngressTarget::ExactHead { key: head_key },
            warp_core::echo_operation_action_intent_kind_v1(),
            vec![0xff],
        );
        let malformed = owner
            .app()
            .submit_intent_with_runtime_wal_ack(malformed)
            .expect("the raw Action is durably submitted")
            .submission_id;
        let grant = submit_action(
            &mut owner,
            head_key,
            with_field(&valid, "authority_grant_identity", bytes32([7; 32])),
        );
        let semantic = submit_action(
            &mut owner,
            head_key,
            with_field(
                &valid,
                "semantic_budget",
                Value::Map(vec![
                    (text("units"), Value::Integer(1.into())),
                    (text("tariff"), text("ambyte-tariff/2")),
                ]),
            ),
        );
        let unavailable = submit_action(
            &mut owner,
            head_key,
            with_field(&valid, "package_id", bytes32([9; 32])),
        );
        owner.tick_once().expect("the pass runs");
        let refused = [
            (malformed, Kind::MalformedInvocation),
            (grant, Kind::AuthorityGrantMismatch),
            (semantic, Kind::SemanticBudgetExceeded),
            (unavailable, Kind::OperationUnavailable),
        ];
        for (submission_id, kind) in refused {
            assert_eq!(
                owner.echo_operation_action_admission_obstruction_v1(&submission_id),
                Some(kind)
            );
            assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
        }
        refused
    };
    let (mut reopened, _) = reopen(wal_dir.path());
    for (submission_id, kind) in refused {
        assert_eq!(
            reopened.echo_operation_action_admission_obstruction_v1(&submission_id),
            Some(kind),
            "{kind:?} recovers with its kind"
        );
        assert!(reopened.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
    }
    install_package(&mut reopened);
    reopened.tick_once().expect("the pass runs");
    for (submission_id, _) in refused {
        assert!(reopened
            .echo_operation_action_outcome_v1(&submission_id)
            .is_none());
    }
}

/// C007 M5 item 5: without a WAL nothing is durable, so a refusal is never
/// terminal; a later installation requeues it and it commits, as before.
#[test]
fn refusal_without_a_wal_is_requeued_by_installation() {
    let (mut owner, head_key) = bare_host(b"alpha");
    install_admission_only(&mut owner);
    let invocation = read_invocation(&owner, head_key, b"alpha");
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head_key }, invocation)
            .expect("public invocation decoding accepts the read");
    let submission_id = owner
        .app()
        .submit_intent(envelope)
        .expect("the read is submitted")
        .submission_id;
    owner.tick_once().expect("the pass runs");
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&submission_id),
        Some(warp_core::EchoOperationInvocationAdmissionErrorKind::OperationUnavailable)
    );
    assert!(!owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
    install_package(&mut owner);
    owner.tick_once().expect("the pass runs");
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}

/// A durable refusal whose identity differs from its envelope fails WAL
/// activation, and the host is left as it was: it holds none of the
/// log's submissions and no WAL.
#[cfg(feature = "host_test")]
#[test]
fn rejected_refusal_record_leaves_the_host_unchanged() {
    let wal_dir = super::TempWalDir::new();
    let submission_id = {
        let (mut owner, head_key) = reopen(wal_dir.path());
        let invocation = read_invocation(&owner, head_key, b"alpha");
        let submission_id = submit_action(&mut owner, head_key, invocation);
        let ingress_id = owner
            .runtime()
            .witnessed_submission(&submission_id)
            .expect("the read is accepted")
            .ingress_id;
        owner
            .append_admission_refusal_record_for_test(submission_id, ingress_id, [1; 32])
            .expect("the tampered refusal is written");
        submission_id
    };
    let (mut fresh, _) = bare_host(b"alpha");
    let error = fresh
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect_err("activation refuses the record");
    assert!(
        error
            .to_string()
            .contains("identity differs from its envelope"),
        "{error}"
    );
    assert!(fresh
        .runtime()
        .witnessed_submission(&submission_id)
        .is_none());
    assert!(fresh.runtime_wal().is_none());
}

/// A refusal is a `SubmissionIntake` transaction but not an acceptance.
#[test]
fn acceptance_count_excludes_refusals() {
    let wal_dir = super::TempWalDir::new();
    let (mut owner, _) = refusable_read(wal_dir.path());
    owner.tick_once().expect("the pass runs");
    assert_eq!(
        owner
            .runtime_wal()
            .expect("the WAL is enabled")
            .submission_acceptance_count(),
        1
    );
}

// =============================================================================
// flyingrobots/echo#1065 acceptance, within ruling C016 N6-b's interim scope
// (units that hold a bounded read). A fixed-only unit keeps its empty commit
// (`fixed_only_refused_unit_keeps_its_empty_commit`); flyingrobots/echo#1205
// changes that.
// =============================================================================

/// The basis Echo resolves now for a read of `node`.
fn basis_now(
    owner: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
    node: [u8; 32],
) -> warp_core::EchoOperationEvaluationBasisV1 {
    let schema = profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1");
    owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            EchoOperationApplicationBasisV1::new(schema, node),
        )
        .expect("Echo resolves the basis")
}

/// Submits `invocation` durably and returns its submission.
fn submit(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    invocation: Vec<u8>,
) -> [u8; 32] {
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head_key }, invocation)
            .expect("public invocation decoding accepts the read");
    owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id
}

/// The published bounded-read result of `submission_id` and its Attempt
/// coordinate.
fn attempt_result(
    owner: &TrustedRuntimeHost,
    submission_id: &[u8; 32],
) -> (
    warp_core::EchoOperationBoundedReadArmV1,
    warp_core::EchoOperationActionAttemptCoordinateV1,
) {
    let outcome = owner.echo_operation_action_outcome_v1(submission_id);
    let Some(EchoOperationActionOutcomeV1::BoundedRead(result)) = outcome else {
        panic!("a bounded-read result is published: {outcome:?}");
    };
    let Some(warp_core::EchoOperationActionCoordinateV1::Attempt(coordinate)) = result.coordinate()
    else {
        panic!("a unit with no commit gives an Attempt coordinate: {result:?}");
    };
    (result.arm().clone(), coordinate)
}

/// An in-memory WAL host with the package installed, on the stored `alpha`.
fn read_host() -> (TrustedRuntimeHost, WriterHeadKey) {
    let (mut owner, head_key) = bare_host(b"alpha");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    (owner, head_key)
}

/// #1065 acceptance 1: one refused Action through `tick_once`. A read
/// admitted on the genesis basis reaches a later parent and is refused
/// stale (C016 Table 66 tag 5). The state root, parent and frontier are
/// unchanged, and the refusal is recorded and terminal: the next pass
/// leaves it as it was and does not reconsider it.
#[test]
fn all_refused_tick_does_not_advance_the_parent() {
    let (mut owner, head_key) = read_host();
    let stale = read_invocation_of(&owner, head_key, [0x0a; 32], b"alpha");
    commit_read(&mut owner, head_key, b"alpha");
    let before = basis_now(&owner, head_key, [0x0a; 32]);

    let submission_id = submit(&mut owner, head_key, stale);
    let steps = owner.tick_once().expect("the pass runs").len();
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&submission_id),
        None,
        "admission accepts the read; preparation refuses it"
    );
    let after = basis_now(&owner, head_key, [0x0a; 32]);
    assert_eq!(steps, 0, "no commit: the pass makes no step");
    assert_eq!(after.state_root(), before.state_root());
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

    let (arm, coordinate) = attempt_result(&owner, &submission_id);
    assert!(
        matches!(
            arm,
            warp_core::EchoOperationBoundedReadArmV1::RefusedStale { .. }
        ),
        "the read is refused stale: {arm:?}"
    );
    assert_eq!(coordinate.parent_commit_id(), before.commit_id());
    assert_eq!(coordinate.parent_frontier_tick(), before.worldline_tick());
    assert_eq!(coordinate.member_index(), 0);

    let recorded = owner
        .echo_operation_action_outcome_v1(&submission_id)
        .cloned();
    assert_eq!(owner.tick_once().expect("the next pass runs").len(), 0);
    assert_eq!(
        owner
            .echo_operation_action_outcome_v1(&submission_id)
            .cloned(),
        recorded,
        "the refusal is terminal"
    );
    assert_eq!(
        basis_now(&owner, head_key, [0x0a; 32]).commit_id(),
        before.commit_id()
    );
}

/// #1065 acceptance 2, `tick_once` half: a language failure (`Failed`, vector
/// T3) leaves the parent and frontier unchanged, keeps its observation, and
/// is terminal on the next pass. The settlement-function half is
/// `failed_candidate_does_not_advance_the_parent` in
/// `src/echo_operation/bounded_read_tick_tests.rs`.
#[test]
fn failed_candidate_does_not_advance_the_parent() {
    let (mut owner, head_key) = read_host();
    let submission_id = assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
    let before = basis_now(&owner, head_key, GONE);
    let recorded = owner
        .echo_operation_action_outcome_v1(&submission_id)
        .cloned();
    assert_eq!(owner.tick_once().expect("the next pass runs").len(), 0);
    assert_eq!(
        owner
            .echo_operation_action_outcome_v1(&submission_id)
            .cloned(),
        recorded,
        "the failure is terminal"
    );
    assert_eq!(
        basis_now(&owner, head_key, GONE).commit_id(),
        before.commit_id()
    );
    assert_eq!(retained(&owner, &submission_id).charge(), 5);
}

/// #1065 acceptance 3 (C003 witness 6): two all-refused attempts against
/// one parent, each with member zero and a different submission. Each
/// stays attributable to its own attempt, and neither is reconsidered.
#[test]
fn successive_refused_attempts_stay_separately_attributable() {
    let (mut owner, head_key) = read_host();
    let first = assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
    // The same missing read expecting other bytes: a different invocation
    // and submission, on the same unchanged parent.
    let parent = basis_now(&owner, head_key, GONE);
    let other = read_invocation_of(&owner, head_key, GONE, b"other");
    let second = submit(&mut owner, head_key, other);
    assert_eq!(owner.tick_once().expect("the second pass runs").len(), 0);
    assert_eq!(
        basis_now(&owner, head_key, GONE).commit_id(),
        parent.commit_id()
    );
    assert_ne!(first, second);
    let (first_arm, first_at) = attempt_result(&owner, &first);
    let (second_arm, second_at) = attempt_result(&owner, &second);
    assert_eq!(first_at.member_index(), 0);
    assert_eq!(second_at.member_index(), 0);
    assert_eq!(
        first_at.parent_commit_id(),
        second_at.parent_commit_id(),
        "one parent"
    );
    assert!(
        second_at.attempt_sequence() > first_at.attempt_sequence(),
        "each attempt has its own sequence: {first_at:?} {second_at:?}"
    );
    assert_ne!(
        first_arm, second_arm,
        "each result names its own invocation"
    );
    owner.tick_once().expect("a further pass runs");
    assert_eq!(attempt_result(&owner, &first), (first_arm, first_at));
    assert_eq!(attempt_result(&owner, &second), (second_arm, second_at));
}

/// #1065 acceptance 4: after an all-refused pass, a fresh intent naming the
/// unchanged parent is still eligible and commits, and the refused
/// submission stays terminal on that next pass.
#[test]
fn fresh_intent_on_the_unchanged_parent_is_still_eligible() {
    let (mut owner, head_key) = read_host();
    let refused = assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
    let recorded = owner.echo_operation_action_outcome_v1(&refused).cloned();
    let (_, receipt) = commit_read(&mut owner, head_key, b"alpha");
    assert_eq!(
        receipt.evaluation_basis().worldline_tick().as_u64(),
        0,
        "the fresh intent named the unchanged genesis parent"
    );
    assert_eq!(
        owner.echo_operation_action_outcome_v1(&refused).cloned(),
        recorded,
        "the refused submission stays terminal"
    );
}

/// #1065 acceptance 5 (C003 I1): a committed bounded read has no effects.
/// The state root is unchanged, the parent and frontier advance, and the
/// receipt is bound to the commit (served by receipt).
#[test]
fn committed_empty_proposal_advances_the_parent() {
    let (mut owner, head_key) = read_host();
    let before = basis_now(&owner, head_key, NODE);
    let (submission_id, receipt) = commit_read(&mut owner, head_key, b"alpha");
    let after = basis_now(&owner, head_key, NODE);
    assert_eq!(after.state_root(), before.state_root(), "no effects");
    assert_ne!(after.commit_id(), before.commit_id(), "the parent advances");
    assert_eq!(
        after.worldline_tick().as_u64(),
        before.worldline_tick().as_u64() + 1,
        "the frontier advances"
    );
    assert_eq!(receipt.evaluation_basis().commit_id(), before.commit_id());
    // The receipt is bound into the new commit: the retained Tick at the
    // old frontier is that commit, and it holds the Tick receipt.
    let entry = warp_core::ProvenanceStore::entry(
        owner.provenance(),
        head_key.worldline_id,
        before.worldline_tick(),
    )
    .expect("the Tick is retained");
    assert_eq!(entry.expected.commit_hash, after.commit_id());
    assert_eq!(
        entry
            .tick_receipt
            .expect("a scheduler Tick retains its receipt")
            .entries()
            .len(),
        1
    );
    observation_of(&owner, &submission_id, &receipt);
}

/// #1065 acceptance 6: a recovered host reproduces the recorded refusal and
/// does not advance the parent for it.
#[test]
fn recovered_host_reproduces_the_refusal_without_a_commit() {
    let wal_dir = super::TempWalDir::new();
    let (submission_id, outcome, before) = {
        let (mut owner, head_key) = bare_host(b"alpha");
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
        let submission_id = assert_failed_without_commit(&mut owner, head_key, GONE, "T3");
        (
            submission_id,
            owner
                .echo_operation_action_outcome_v1(&submission_id)
                .cloned()
                .expect("published"),
            basis_now(&owner, head_key, GONE),
        )
    };
    let (mut reopened, head_key) = bare_host(b"alpha");
    reopened
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh writer host activates against the WAL");
    assert_eq!(
        reopened.echo_operation_action_outcome_v1(&submission_id),
        Some(&outcome)
    );
    let recovered = basis_now(&reopened, head_key, GONE);
    assert_eq!(
        recovered.commit_id(),
        before.commit_id(),
        "no commit recovered"
    );
    assert_eq!(recovered.worldline_tick(), before.worldline_tick());
    assert_eq!(recovered.state_root(), before.state_root());
}

/// Resending an Action whose refusal is durable does not make it pending
/// again (review of #1388): whether or not its package is installed before
/// the resend, the next pass writes no second refusal and no outcome, and
/// the reopened host still holds the one terminal refusal.
#[test]
fn resending_a_terminally_refused_action_does_not_revive_it() {
    for install_before_resend in [false, true] {
        let wal_dir = super::TempWalDir::new();
        let submission_id = {
            let (mut owner, head_key) = reopen(wal_dir.path());
            install_admission_only(&mut owner);
            let invocation = read_invocation(&owner, head_key, b"alpha");
            let submission_id = submit_action(&mut owner, head_key, invocation.clone());
            owner.tick_once().expect("the pass runs");
            assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
            if install_before_resend {
                install_package(&mut owner);
            }
            assert_eq!(
                submit_action(&mut owner, head_key, invocation),
                submission_id,
                "the resend names the same submission"
            );
            owner.tick_once().expect("the pass after the resend runs");
            assert!(
                owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id),
                "installed before resend: {install_before_resend}"
            );
            assert!(owner
                .echo_operation_action_outcome_v1(&submission_id)
                .is_none());
            submission_id
        };
        let (reopened, _) = reopen(wal_dir.path());
        assert!(reopened.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id));
        assert!(reopened
            .echo_operation_action_outcome_v1(&submission_id)
            .is_none());
    }
}

/// C016 "Required outcomes": a tag 5 stale refusal under a Commit coordinate
/// beside a committing peer, reopened. A read admitted on the genesis basis
/// shares a unit with a fresh read after a commit has moved the parent; the
/// fresh read commits, so the stale refusal takes the commit's coordinate.
/// A host reopened from the log validates it (V4 against the deciding parent
/// from the correlation's commit) and reports the same outcome.
#[test]
fn a_stale_refusal_beside_a_committing_peer_reopens() {
    let wal_dir = super::TempWalDir::new();
    let (stale, fresh, recorded) = {
        let (mut owner, head_key) = bare_host(b"alpha");
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
        let stale_invocation = read_invocation_of(&owner, head_key, [0x0a; 32], b"alpha");
        commit_read(&mut owner, head_key, b"alpha");
        let deciding_parent = basis_now(&owner, head_key, [0x0a; 32]);
        let stale = submit(&mut owner, head_key, stale_invocation);
        let fresh_invocation = read_invocation(&owner, head_key, b"alpha");
        let fresh = submit(&mut owner, head_key, fresh_invocation);
        assert_eq!(owner.tick_once().expect("the pass runs").len(), 1);
        assert!(matches!(
            owner.echo_operation_action_outcome_v1(&fresh),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ));
        let outcome = owner.echo_operation_action_outcome_v1(&stale).cloned();
        let Some(EchoOperationActionOutcomeV1::BoundedRead(result)) = &outcome else {
            panic!("the stale read is a bounded-read arm: {outcome:?}");
        };
        assert!(
            matches!(
                result.arm(),
                warp_core::EchoOperationBoundedReadArmV1::RefusedStale { .. }
            ),
            "{result:?}"
        );
        let Some(warp_core::EchoOperationActionCoordinateV1::Commit(coordinate)) =
            result.coordinate()
        else {
            panic!("a Commit coordinate beside the committing peer: {result:?}");
        };
        let committed = basis_now(&owner, head_key, [0x0a; 32]);
        assert_eq!(coordinate.commit_id(), committed.commit_id());
        assert_ne!(coordinate.commit_id(), deciding_parent.commit_id());
        assert_eq!(
            coordinate.worldline_tick_after().as_u64(),
            deciding_parent.worldline_tick().as_u64() + 1
        );
        (stale, fresh, outcome)
    };

    let (reopened, _) = {
        let (mut reopened, head_key) = bare_host(b"alpha");
        reopened
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("recovery validates the stale refusal against its deciding parent");
        (reopened, head_key)
    };
    assert_eq!(
        reopened.echo_operation_action_outcome_v1(&stale).cloned(),
        recorded
    );
    assert!(matches!(
        reopened.echo_operation_action_outcome_v1(&fresh),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}
