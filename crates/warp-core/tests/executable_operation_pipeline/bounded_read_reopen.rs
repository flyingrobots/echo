// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A host that commits a bounded read reopens it (flyingrobots/echo#1047),
//! on the retained compiler-produced package, admitted through public
//! admission under a durably recorded grant (flyingrobots/echo#1081,
//! flyingrobots/echo#1135). It runs in CI's `host_test` lane of this target,
//! because the recovery checks it calls exist only under `host_test`.

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};
use warp_core::{
    echo_operation_action_envelope_v1, make_head_id, make_node_id, make_type_id, make_warp_id,
    EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1,
    EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy, EngineBuilder, GraphStore,
    InboxPolicy, IngressTarget, NodeKey, NodeRecord, PlaybackMode, SchedulerKind,
    TrustedRuntimeHost, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
};

pub(super) const PACKAGE_HEX: &str =
    include_str!("../fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

pub(super) fn unhex(text: &str) -> Vec<u8> {
    hex::decode(text.trim()).expect("fixture hex")
}

/// Echo's domain hash: domain, length as 8 little-endian bytes, bytes.
pub(super) fn domain_hash(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

pub(super) fn profile_digest(label: &str) -> [u8; 32] {
    domain_hash(b"echo:operation-profile:v1\0", label.as_bytes())
}

pub(super) fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

pub(super) fn bytes32(value: [u8; 32]) -> Value {
    Value::Bytes(value.to_vec())
}

pub(super) fn document() -> warp_core::TypeId {
    make_type_id("document")
}

pub(super) fn root() -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("bounded-read-reopen"),
        local_id: make_node_id("bounded-read-reopen-root"),
    }
}

/// A runtime-owner host with an in-memory WAL, one writer head, the root's
/// `document` atom `hello`, and the retained package installed.
pub(super) fn runtime_host() -> (TrustedRuntimeHost, WriterHeadKey) {
    let (mut owner, head_key) = bare_host(b"hello");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    (owner, head_key)
}

/// A host with one writer head and the root's `document` atom `stored`,
/// with no WAL and no package installed.
pub(super) fn bare_host(stored: &'static [u8]) -> (TrustedRuntimeHost, WriterHeadKey) {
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
            warp_core::AtomPayload::new(document(), bytes::Bytes::from_static(stored)),
        )),
    );
    let worldline_id = worldline();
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
    (
        TrustedRuntimeHost::new(runtime, engine).expect("the host initializes"),
        head_key,
    )
}

/// Installs the retained package and the Action admission policy.
pub(super) fn install_package(owner: &mut TrustedRuntimeHost) {
    install_package_bytes(owner, unhex(PACKAGE_HEX));
}

/// Installs `package` and the Action admission policy.
pub(super) fn install_package_bytes(owner: &mut TrustedRuntimeHost, package: Vec<u8>) {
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

/// Grant A′ of ruling C009 Table 61: `["ReadAtoms"]` over the whole
/// worldline of the writer head.
pub(super) fn grant() -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: worldline(),
        }],
    )
    .expect("grant A′ is valid")
}

pub(super) fn worldline() -> WorldlineId {
    WorldlineId::from_bytes(*blake3::hash(b"bounded-read-reopen").as_bytes())
}

/// The ten-field bounded-read invocation on the host's current basis,
/// reading the root's `document` atom and expecting `hello`.
pub(super) fn read_root_invocation(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Vec<u8> {
    read_root_invocation_under(owner, head_key, 1_048_584, &unhex(PACKAGE_HEX))
}

/// As [`read_root_invocation`], naming `package` and declaring the semantic
/// budget `units`.
pub(super) fn read_root_invocation_under(
    owner: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
    units: u64,
    package: &[u8],
) -> Vec<u8> {
    let root = root();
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
    // The authored application-basis selection, `address.nodeId` (ruling
    // C016 N10; tariff decision, "Invocation unpacking and basis selection").
    let value = root.local_id.0;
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
            bytes32(domain_hash(b"echo:operation-package:v1\0", package)),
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
                (text("units"), Value::Integer(units.into())),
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
        (
            text("authority_grant_identity"),
            bytes32(grant().identity()),
        ),
    ]))
    .expect("the invocation encodes")
}

/// A host that commits a bounded read reopens it (flyingrobots/echo#1047).
/// Public admission admits the read under the installed grant, which the
/// host records durably; `tick_once` settles it through
/// `settle_action_batch_v1` and its WAL writers record the Tick; the log
/// scan (`recover_read_only`) and the writer's parent-state validation,
/// which replays the Tick from the reconstructed parent, both accept it and
/// reach the same receipt.
#[test]
fn committed_read_reopens() {
    let (mut owner, head_key) = runtime_host();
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

pub(super) fn application_basis() -> EchoOperationApplicationBasisV1 {
    EchoOperationApplicationBasisV1::new(
        profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
        root().local_id.0,
    )
}

/// A bounded read committed on a filesystem WAL is recovered by a fresh
/// writer host through the production activation boundary,
/// `enable_runtime_wal`, which validates parent states and installs the
/// restored runtime.
#[test]
fn committed_read_reopens_from_a_filesystem_wal() {
    let wal_dir = super::TempWalDir::new();
    let (submission_id, head_key, receipt, after) = {
        let (mut owner, head_key) = bare_host(b"hello");
        owner
            .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
                wal_dir.path(),
            ))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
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
            panic!("the read commits");
        };
        let receipt = receipt.clone();
        let after = owner
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .expect("the basis after the read");
        (submission_id, head_key, receipt, after)
    };

    let (mut reopened, reopened_head) = bare_host(b"hello");
    reopened
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect("a fresh writer host activates against the WAL");
    assert_eq!(reopened_head, head_key);
    let Some(warp_core::EchoOperationActionOutcomeV1::Committed(recovered)) =
        reopened.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!("the committed read is recovered");
    };
    assert_eq!(*recovered, receipt);
    let basis = reopened
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("the reopened writer head resolves its basis");
    assert_eq!(basis.writer_head(), head_key);
    assert_eq!(basis.state_root(), after.state_root());
    assert_eq!(basis.commit_id(), after.commit_id());
    assert_eq!(basis.worldline_tick(), after.worldline_tick());

    // A fresh host whose parent state differs from the one the read
    // observed (another five-byte value) is refused at activation.
    // The reopened writer holds the WAL lease; release it first.
    drop(reopened);
    let (mut diverged, _) = bare_host(b"jello");
    let refusal = diverged
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect_err("a diverged parent state is refused");
    // Parent-state validation refuses it: the read's frozen basis is not
    // the reconstructed parent.
    assert_eq!(
        format!("{refusal:?}"),
        "Wal(EchoOperationExecutionMismatch { detail: \"Action basis disagrees with reconstructed causal state\" })"
    );
}

/// Ruling C016 V8: recovery resolves the grant a read was admitted under
/// from the log's grant records as of the attempt's position. The same
/// committed read whose grant record is placed after its attempt record is
/// refused at parent-state validation; in place, it is accepted.
#[test]
fn grant_recorded_after_the_attempt_is_refused() {
    let (mut owner, head_key) = runtime_host();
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
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&submission_id),
        Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
    ));
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the log scan accepts the committed read");
    recovered
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .expect("the grant recorded before the attempt resolves");
    let mut late = recovered;
    late.place_bounded_read_grant_for_test(grant().identity(), submission_id);
    assert_eq!(
        format!(
            "{:?}",
            late.validate_echo_operation_parent_states_for_test(
                owner.runtime(),
                owner.provenance()
            )
        ),
        "Err(EchoOperationExecutionMismatch { detail: \"committed Action preparation cannot be reconstructed\" })"
    );
}

/// Grant B of this module: `["ReadAtoms"]` over the root alone, so its
/// identity differs from [`grant`]'s.
fn root_grant() -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: worldline(),
            nodes: vec![root()],
        }],
    )
    .expect("grant B is valid")
}

/// `invocation` naming `identity` as its `authority_grant_identity`.
pub(super) fn naming(invocation: &[u8], identity: [u8; 32]) -> Vec<u8> {
    let Value::Map(mut fields) =
        echo_edict_canonical::decode_canonical_cbor_v1(invocation).expect("canonical invocation")
    else {
        panic!("an invocation is a map");
    };
    for (key, value) in &mut fields {
        if *key == text("authority_grant_identity") {
            *value = bytes32(identity);
        }
    }
    encode_canonical_cbor_v1(&Value::Map(fields)).expect("the invocation encodes")
}

pub(super) fn submit(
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

/// A log holding a committed read under [`grant`], then a stale read
/// admitted under [`root_grant`] on the parent the first read replaced: a
/// `RefusedStale` member of an attempt record (ruling C016 Table 66 tag 5;
/// N6-b: its unit makes no commit). Returns the host and the stale read's
/// submission.
fn stale_read_log() -> (TrustedRuntimeHost, [u8; 32]) {
    let (mut owner, head_key) = runtime_host();
    let old = read_root_invocation(&owner, head_key);
    let first = submit(&mut owner, head_key, old.clone());
    owner.tick_once().expect("the first pass runs");
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&first),
        Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
    ));
    let b = root_grant();
    owner
        .install_bounded_read_admission_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                profile_digest("echo.operation.authority.explicit-read-view/v1"),
                b.identity(),
                EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
            ),
            b.clone(),
        )
        .expect("the policy and grant agree");
    let stale = submit(&mut owner, head_key, naming(&old, b.identity()));
    owner.tick_once().expect("the second pass runs");
    let Some(warp_core::EchoOperationActionOutcomeV1::BoundedRead(result)) =
        owner.echo_operation_action_outcome_v1(&stale)
    else {
        panic!("the read on the replaced parent is stale");
    };
    assert!(matches!(
        result.arm(),
        warp_core::EchoOperationBoundedReadArmV1::RefusedStale { .. }
    ));
    assert!(matches!(
        result.coordinate(),
        Some(warp_core::EchoOperationActionCoordinateV1::Attempt(_))
    ));
    (owner, stale)
}

/// C016 V8 on the stale branch: a recorded stale read's grant digest
/// resolves to a grant record that precedes its attempt record, failing
/// closed. With its grant record absent, or placed after its attempt, the
/// attempt-record check refuses it; in place, it and parent-state
/// validation accept it.
#[test]
fn stale_read_without_a_prior_grant_is_refused() {
    let (owner, stale) = stale_read_log();
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the log scan accepts both reads");
    recovered
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .expect("the committed read validates");
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("in place, the stale read's grant resolves");
    let identity = root_grant().identity();

    let mut missing = recovered.clone();
    missing.remove_bounded_read_grant_for_test(identity);
    assert!(missing.validate_action_attempts_for_test(&owner).is_err());

    let mut late = recovered;
    late.place_bounded_read_grant_for_test(identity, stale);
    assert!(late.validate_action_attempts_for_test(&owner).is_err());
}

/// A fixed compare-and-set on the root's `document` atom (`hello` to
/// `world`), under the read's authority profile, installed on `owner`.
pub(super) fn install_fixed_on_root(
    owner: &mut TrustedRuntimeHost,
) -> warp_core::InstalledEchoOperation {
    let profile = profile_digest("echo.operation.authority.explicit-read-view/v1");
    let budget = EchoOperationBudgetV1::new(16, 4_096, 4_096);
    let package = warp_core::ExecutableOperationPackage::new(
        "fixture.fixed.root@1.cas",
        "echo.fixture.OperationObstruction/v1",
        super::semantic_closure(),
        warp_core::echo_operation_target_profile_identity_v1(),
        profile,
        budget,
        warp_core::EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id("bounded-read-reopen-node"),
            document(),
            1_024,
        ),
    )
    .to_canonical_bytes()
    .expect("the fixed package encodes");
    let admitted = owner
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                warp_core::echo_operation_package_id_v1(&package).as_hash(),
                "fixture.fixed.root@1.cas",
                profile,
                budget,
            ),
            package,
        )
        .expect("the fixed package is admitted");
    owner
        .install_admitted_echo_operation_package(admitted)
        .expect("the fixed package installs")
}

/// Review of #1211, P1: a full candidate window of reads that await a grant
/// does not hold back an eligible Action behind it. 64 reads that name the
/// policy's grant identity, with no grant installed, sort before one fixed
/// compare-and-set on the same head. The window counts only admitted
/// submissions, so the fixed operation commits within two passes; the reads
/// stay pending without a code.
#[test]
fn reads_awaiting_a_grant_do_not_starve_a_fixed_operation() {
    let (mut owner, head_key) = runtime_host();
    let fixed = install_fixed_on_root(&mut owner);
    let identity = blake3::hash(b"policy-grant-without-a-grant").into();
    owner.install_echo_operation_action_admission_policy_v1(
        EchoOperationInvocationAdmissionPolicy::new(
            profile_digest("echo.operation.authority.explicit-read-view/v1"),
            identity,
            EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
        ),
    );
    let basis = owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            warp_core::echo_operation_anchored_node_application_basis_v1(
                root(),
                document(),
                b"hello",
            ),
        )
        .expect("Echo resolves the fixed operation's basis");
    let fixed_invocation =
        warp_core::EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            fixed.package_id(),
            fixed.operation_coordinate(),
            basis,
            identity,
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            root(),
            warp_core::echo_operation_atom_value_digest_v1(document(), b"hello"),
            b"world".to_vec(),
        )
        .to_canonical_bytes()
        .expect("the fixed invocation encodes");
    let fixed_envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        fixed_invocation.clone(),
    )
    .expect("the fixed Action encodes");
    // Reads whose ingress sorts before the fixed operation's, so that under
    // a window charged before eligibility they would fill it.
    let template = naming(&read_root_invocation(&owner, head_key), identity);
    let mut reads = Vec::new();
    let mut units = 1_048_584_u64;
    while reads.len() < 64 {
        let Value::Map(mut fields) =
            echo_edict_canonical::decode_canonical_cbor_v1(&template).expect("canonical")
        else {
            panic!("an invocation is a map");
        };
        for (key, value) in &mut fields {
            if *key == text("semantic_budget") {
                *value = Value::Map(vec![
                    (text("units"), Value::Integer(units.into())),
                    (text("tariff"), text("ambyte-tariff/2")),
                ]);
            }
        }
        units += 1;
        let bytes = encode_canonical_cbor_v1(&Value::Map(fields)).expect("encodes");
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            bytes.clone(),
        )
        .expect("the read Action encodes");
        if envelope.ingress_id() < fixed_envelope.ingress_id() {
            reads.push(submit(&mut owner, head_key, bytes));
        }
    }
    let fixed_submission = submit(&mut owner, head_key, fixed_invocation);
    for _ in 0..2 {
        owner.tick_once().expect("the pass runs");
    }
    assert!(
        matches!(
            owner.echo_operation_action_outcome_v1(&fixed_submission),
            Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
        ),
        "the fixed operation commits within two passes"
    );
    assert!(reads.iter().all(|read| {
        owner.echo_operation_action_outcome_v1(read).is_none()
            && owner.echo_operation_action_awaits_bounded_read_grant_v1(read)
    }));
}

/// Review of #1211, second round: a read cached as awaiting a grant under
/// one policy is not skipped under a replacement policy. Under grantless
/// policy 1 the read waits; after grantless policy 2 replaces it, the
/// cached read and a fresh copy of it both get Step A's
/// `AuthorityGrantMismatch` (C009), not a wait.
#[test]
fn cached_grant_wait_does_not_survive_a_policy_replacement() {
    let (mut owner, head_key) = runtime_host();
    let policy = |label: &[u8]| {
        EchoOperationInvocationAdmissionPolicy::new(
            profile_digest("echo.operation.authority.explicit-read-view/v1"),
            blake3::hash(label).into(),
            EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
        )
    };
    owner.install_echo_operation_action_admission_policy_v1(policy(b"grantless-policy-1"));
    let read = naming(
        &read_root_invocation(&owner, head_key),
        blake3::hash(b"grantless-policy-1").into(),
    );
    let cached = submit(&mut owner, head_key, read.clone());
    owner.tick_once().expect("the first pass runs");
    assert!(owner.echo_operation_action_awaits_bounded_read_grant_v1(&cached));

    owner.install_echo_operation_action_admission_policy_v1(policy(b"grantless-policy-2"));
    let Value::Map(mut fields) =
        echo_edict_canonical::decode_canonical_cbor_v1(&read).expect("canonical")
    else {
        panic!("an invocation is a map");
    };
    for (key, value) in &mut fields {
        if *key == text("semantic_budget") {
            *value = Value::Map(vec![
                (text("units"), Value::Integer(1_048_585.into())),
                (text("tariff"), text("ambyte-tariff/2")),
            ]);
        }
    }
    let fresh = submit(
        &mut owner,
        head_key,
        encode_canonical_cbor_v1(&Value::Map(fields)).expect("encodes"),
    );
    owner.tick_once().expect("the second pass runs");
    for submission in [cached, fresh] {
        assert_eq!(
            owner.echo_operation_action_admission_obstruction_v1(&submission),
            Some(warp_core::EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch)
        );
        assert!(!owner.echo_operation_action_awaits_bounded_read_grant_v1(&submission));
    }
}
