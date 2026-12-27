// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A downstream consumer runs Echo's retained public `link` package on
//! generic Echo, with `trusted_runtime` and without `native_rule_bootstrap`
//! (echo#1017).
//!
//! The consumer builds a graph, admits the exact package under an exact
//! policy, admits one invocation, evaluates it in a recording frame and
//! derives the proposal, all through [`EffectPackageHost`]. Oracles: the
//! package identity is pinned independently of the bytes, and the expected
//! mutation is the `link` program's own law written by hand (it links
//! `fromId` to the target of the first `E` edge it reads from the source).
//!
//! Through [`TrustedRuntimeHost`] the consumer also commits the
//! compiler-built `link` package in a real `tick_once`, reads its receipt,
//! and recovers it from a filesystem WAL in a fresh host (echo#1315).
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "test code fails loudly"
)]

use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use warp_core::edict_effects::{
    CompletedEffectEvaluation, EffectDerivationKind, EffectKeyClass, EffectKeyCoverageError,
    EffectKeyDeclaration, EffectKeyMode, EffectMutation, TypedNodeRead,
};
use warp_core::edict_pure::EvaluationLimits;
use warp_core::{
    make_head_id, AdmittedEchoOperationInvocation, EchoOperationActionCoordinateV1,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionErrorKind, EchoOperationAdmissionPolicy,
    EchoOperationApplicationBasisV1, EchoOperationBudgetV1, EchoOperationEffectArmV1,
    EchoOperationEffectHostPolicyV1, EchoOperationEffectResultV1, EchoOperationEvaluationBasisV1,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy, EdgeId,
    EdgeKey, EdgeRecord, EffectPackageHost, EngineBuilder, GraphStore, InboxPolicy, IngressTarget,
    InstalledEchoOperation, NodeId, NodeKey, NodeRecord, PlaybackMode, ProvenanceStore,
    TickReceiptDisposition, TrustedRuntimeHost, TrustedRuntimeWalConfig, TypeId, WarpId, WarpOp,
    WorldlineId, WorldlineRuntime, WorldlineState, WorldlineTick, WriterHead, WriterHeadKey,
};

const PACKAGE: &str = include_str!(
    "../../crates/warp-core/tests/fixtures/edict-effect-graph-read/link-executable-operation-package.hex"
);
const OTHER_PACKAGE: &str = include_str!(
    "../../crates/warp-core/tests/fixtures/edict-effect-step/read-executable-operation-package.hex"
);
/// `echo:operation-package:v1` identity of the retained package bytes,
/// recorded when the package was published (echo#982).
const PACKAGE_PIN: &str = "a99b94b381afe32a8efc869346413f4c2949c318893659759d83885f359ae786";
const OPERATION: &str = "consumer.links.program@1.link";
const AUTHORITY_LABEL: &[u8] = b"consumer.links.authority/v1";
const GRANT: [u8; 32] = [9; 32];

const WARP: WarpId = WarpId([0x61; 32]);
const NODE_TYPE: TypeId = TypeId([0x6b; 32]);
const PORTAL_TYPE: TypeId = TypeId([0x6c; 32]);
const EDGE_TYPE: TypeId = TypeId([0x6d; 32]);
const ROOT: NodeId = NodeId([0x62; 32]);
const SOURCE: NodeId = NodeId([0x63; 32]);
const TARGET: NodeId = NodeId([0x64; 32]);
const FROM: NodeId = NodeId([0x65; 32]);

fn hash(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&u64::try_from(bytes.len()).unwrap().to_le_bytes());
    hasher.update(bytes);
    hasher.finalize().into()
}

fn bytes(value: impl AsRef<[u8]>) -> Value {
    Value::Bytes(value.as_ref().to_vec())
}

fn map<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (Value::Text(key.into()), value))
            .collect(),
    )
}

fn authority() -> [u8; 32] {
    hash(b"echo:operation-profile:v1\0", AUTHORITY_LABEL)
}

fn budget() -> EchoOperationBudgetV1 {
    EchoOperationBudgetV1::new(16_384, 4096, 4096)
}

fn limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1_048_576,
        max_input_bytes: 65_536,
        max_steps: 16_384,
        max_allocated_bytes: 1_048_576,
        max_output_bytes: 65_536,
    }
}

fn link_edge() -> EdgeId {
    warp_core::content_address_v1::slot_edge_id(WARP, FROM, EDGE_TYPE)
}

/// A portal-typed root, the source with one `E` edge to the target, and the
/// node the program links from.
fn parts() -> (WorldlineRuntime, warp_core::Engine, WriterHeadKey) {
    let mut store = GraphStore::new(WARP);
    store.insert_node(ROOT, NodeRecord { ty: PORTAL_TYPE });
    for node in [SOURCE, TARGET, FROM] {
        store.insert_node(node, NodeRecord { ty: NODE_TYPE });
    }
    store.insert_edge(
        SOURCE,
        EdgeRecord {
            id: EdgeId([0x66; 32]),
            from: SOURCE,
            to: TARGET,
            ty: EDGE_TYPE,
        },
    );
    let state = WorldlineState::from_root_store(store.clone(), ROOT).expect("state");
    let head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x6a; 32]),
        head_id: make_head_id("public-effect-host-consumer"),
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
        .expect("writer head");
    let engine = EngineBuilder::new(store, ROOT).build();
    (runtime, engine, head)
}

fn host() -> (EffectPackageHost, WriterHeadKey) {
    let (runtime, engine, head) = parts();
    (EffectPackageHost::new(runtime, engine).expect("host"), head)
}

fn input() -> Vec<u8> {
    encode(&map([
        ("anchor", bytes([0x5a; 32])),
        (
            "read",
            map([
                ("edgeType", bytes(EDGE_TYPE.0)),
                ("nodeId", bytes(SOURCE.0)),
                ("warpId", bytes(WARP.0)),
            ]),
        ),
        ("edgeId", bytes(link_edge().0)),
        ("fromId", bytes(FROM.0)),
    ]))
    .expect("canonical input")
}

fn application_basis(input: &[u8]) -> EchoOperationApplicationBasisV1 {
    EchoOperationApplicationBasisV1::new(
        hash(
            b"echo:operation-profile:v1\0",
            b"echo.operation.basis.edict-effect/v1",
        ),
        hash(b"echo:operation-edict-effect-basis:v1\0", input),
    )
}

fn invocation(
    installed: &InstalledEchoOperation,
    head: WriterHeadKey,
    basis: EchoOperationEvaluationBasisV1,
    input: &[u8],
    semantic_units: Option<u64>,
) -> Vec<u8> {
    let app = basis.application_basis();
    let mut fields = vec![
        ("schema", Value::Text("echo.operation-invocation/v1".into())),
        ("kind", Value::Text("edict-effect-program/v1".into())),
        ("package_id", bytes(installed.package_identity())),
        (
            "operation_coordinate",
            Value::Text(installed.operation_coordinate().into()),
        ),
        ("authority_grant_identity", bytes(GRANT)),
        (
            "delegated_budget",
            map([
                ("steps", Value::Integer(16_384)),
                ("read_bytes", Value::Integer(4096)),
                ("write_bytes", Value::Integer(4096)),
            ]),
        ),
        ("application_input_bytes", Value::Bytes(input.to_vec())),
        (
            "evaluation_basis",
            map([
                ("worldline_id", bytes(head.worldline_id.as_bytes())),
                ("head_id", bytes(head.head_id.as_bytes())),
                (
                    "worldline_tick",
                    Value::Integer(i128::from(basis.worldline_tick().as_u64())),
                ),
                ("commit_global_tick", Value::Null),
                ("state_root", bytes(basis.state_root())),
                ("commit_id", bytes(basis.commit_id())),
                (
                    "application_basis_schema_identity",
                    bytes(app.schema_identity()),
                ),
                (
                    "application_basis_value_identity",
                    bytes(app.value_identity()),
                ),
            ]),
        ),
    ];
    // C022 rule 2: an effect package with a verified bound needs the
    // invocation's scalar budget `B` in the profile's tariff.
    if let Some(units) = semantic_units {
        fields.push((
            "semantic_budget",
            map([
                ("tariff", Value::Text(TARIFF.into())),
                ("units", Value::Integer(units.into())),
            ]),
        ));
    }
    encode(&Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (Value::Text(key.into()), value))
            .collect(),
    ))
    .expect("canonical invocation")
}

fn retained() -> Vec<u8> {
    let package = hex::decode(PACKAGE.trim()).expect("package hex");
    assert_eq!(
        hex::encode(hash(b"echo:operation-package:v1\0", &package)),
        PACKAGE_PIN,
        "retained package identity"
    );
    package
}

fn link_policy() -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(
        hex::decode(PACKAGE_PIN).unwrap().try_into().unwrap(),
        OPERATION,
        authority(),
        budget(),
    )
}

/// Admits and installs the link package in `host`, admits one invocation
/// and evaluates it in a recording frame at the current parent.
fn evaluate_link(
    host: &mut EffectPackageHost,
    head: WriterHeadKey,
) -> (AdmittedEchoOperationInvocation, CompletedEffectEvaluation) {
    let admitted = host
        .admit_echo_operation_package(&link_policy(), retained())
        .expect("the exact policy admits the package");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installation");
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let input = input();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis(&input))
        .expect("basis");
    let admitted_invocation = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(authority(), GRANT, budget()),
            &invocation(&installed, head, parent, &input, None),
        )
        .expect("invocation admission");
    let mut frame = host
        .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], 8, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("footprint law");
    frame
        .evaluate_effect(
            &program,
            &input,
            &[TypedNodeRead {
                node: NodeKey {
                    warp_id: WARP,
                    local_id: SOURCE,
                },
                absent_node_type: NODE_TYPE,
            }],
        )
        .expect("evaluation");
    let completed = frame.into_effect_evaluation(1 << 20).expect("evidence");
    (admitted_invocation, completed)
}

#[test]
fn a_trusted_runtime_consumer_runs_the_admitted_link_package_to_a_derived_proposal() {
    let (mut host, head) = host();
    let (admitted_invocation, completed) = evaluate_link(&mut host, head);
    let link = EffectMutation::EnsureEdge {
        edge: EdgeKey {
            warp_id: WARP,
            local_id: link_edge(),
        },
        from: FROM,
        to: TARGET,
        ty: EDGE_TYPE,
    };
    assert_eq!(completed.mutations(), [link]);
    let derived = host
        .derive_echo_operation_effects(&admitted_invocation, completed)
        .expect("the runtime owner derives the proposal");
    let expected = WarpOp::UpsertEdge {
        warp_id: WARP,
        record: EdgeRecord {
            id: link_edge(),
            from: FROM,
            to: TARGET,
            ty: EDGE_TYPE,
        },
    };
    assert!(
        derived.patch().ops().contains(&expected),
        "the derived patch writes the link: {:?}",
        derived.patch().ops()
    );
}

#[test]
fn a_trusted_runtime_consumer_cannot_admit_another_package_under_the_link_policy() {
    let (host, _) = host();
    let policy = link_policy();
    // A different, valid public package (echo#982's read step).
    let other = hex::decode(OTHER_PACKAGE.trim()).expect("other package hex");
    let refusal = host
        .admit_echo_operation_package(&policy, other)
        .expect_err("a different package is refused");
    assert_eq!(
        refusal.kind(),
        EchoOperationAdmissionErrorKind::PackageIdentityMismatch
    );
}

// Each host owns its evaluation authority, so the public route cannot
// launder another runtime owner's work.
#[test]
fn a_trusted_runtime_consumer_cannot_derive_work_evaluated_by_another_host() {
    let (mut producing, head) = host();
    let (admitted_invocation, completed) = evaluate_link(&mut producing, head);
    let (mut other, other_head) = host();
    drop(evaluate_link(&mut other, other_head));
    let refusal = other
        .derive_echo_operation_effects(&admitted_invocation, completed)
        .expect_err("another host's evidence is refused");
    assert_eq!(refusal.kind(), EffectDerivationKind::AuthorityMismatch);
}

/// An effect Action reaches admission through the runtime owner's Tick and
/// stops there. The compiler-produced `link` package carries no Ambyte
/// effect profile metadata (ruling C017, condition 1), so the refusal names
/// that absence. It is not `ExecutionUnavailable`, which would conflate a
/// missing contract with a missing execution path (echo#1223).
#[test]
fn a_link_action_is_refused_for_its_missing_profile_metadata() {
    let (runtime, engine, head) = parts();
    let mut owner = TrustedRuntimeHost::new(runtime, engine).expect("host");
    let admitted = owner
        .admit_echo_operation_package(&link_policy(), retained())
        .expect("the exact policy admits the package");
    let installed = owner
        .install_admitted_echo_operation_package(admitted)
        .expect("installation");
    owner.install_echo_operation_action_admission_policy_v1(
        EchoOperationInvocationAdmissionPolicy::new(authority(), GRANT, budget()),
    );
    let input = input();
    let parent = owner
        .echo_operation_evaluation_basis_v1(head, application_basis(&input))
        .expect("basis");
    let envelope = warp_core::echo_operation_action_envelope_v1(
        warp_core::IngressTarget::ExactHead { key: head },
        invocation(&installed, head, parent, &input, None),
    )
    .expect("public decoding accepts the invocation");
    let submission_id = owner
        .app()
        .submit_intent(envelope)
        .expect("the Action is submitted")
        .submission_id;
    let steps = owner.tick_once().expect("the admission pass runs");
    assert!(steps.is_empty(), "nothing executes");
    assert!(owner
        .echo_operation_action_outcome_v1(&submission_id)
        .is_none());
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&submission_id),
        Some(EchoOperationInvocationAdmissionErrorKind::EffectProfileMetadataMissing)
    );
}

fn component(path: &[&str]) -> Value {
    map([(
        "input",
        Value::Array(path.iter().map(|s| Value::Text((*s).into())).collect()),
    )])
}

fn key_template(mode: u8, class: u8, local: Option<&[&str]>, sub: Option<&[&str]>) -> Value {
    let mut fields = vec![
        (Value::Text("mode".into()), Value::Integer(mode.into())),
        (Value::Text("warp".into()), component(&["read", "warpId"])),
        (Value::Text("class".into()), Value::Integer(class.into())),
    ];
    if let Some(local) = local {
        fields.push((Value::Text("local".into()), component(local)));
    }
    if let Some(sub) = sub {
        fields.push((Value::Text("sub".into()), component(sub)));
    }
    Value::Map(fields)
}

/// The `link` key declaration, written by hand until the compiler emits one
/// (ruling C019): read the source node and its outgoing range of the read
/// edge type; read every node of the WARP, because the link target is graph
/// data; write the link edge and the `fromId` range it lands in.
fn link_keys(with_node_prefix: bool) -> EffectKeyDeclaration {
    let mut keys = vec![
        key_template(0, 0, Some(&["read", "nodeId"]), None),
        key_template(0, 4, Some(&["read", "nodeId"]), Some(&["read", "edgeType"])),
        key_template(1, 1, Some(&["edgeId"]), None),
        key_template(1, 4, Some(&["fromId"]), Some(&["read", "edgeType"])),
    ];
    if with_node_prefix {
        keys.push(key_template(0, 0, None, None));
    }
    let bytes = encode(&map([("keys", Value::Array(keys))])).expect("canonical declaration");
    EffectKeyDeclaration::from_canonical_bytes(&bytes).expect("declaration")
}

/// echo#1224: the `link` invocation's keys are selected from its input with
/// no host in scope, and they cover the derived footprint: the recorded
/// source and range reads, the validation reads and the proposal targets.
#[test]
fn link_declared_keys_cover_the_derived_footprint() {
    let keys = link_keys(true)
        .select(&input())
        .expect("selection needs only the input");
    let (mut host, head) = host();
    let (admitted_invocation, completed) = evaluate_link(&mut host, head);
    let derived = host
        .derive_echo_operation_effects(&admitted_invocation, completed)
        .expect("derivation");
    assert_eq!(keys.check_coverage(derived.footprint()), Ok(()));
}

/// An under-declared `link` key set (no key over the link target, which the
/// program learns from the graph) is refused at coverage, never conflicted.
#[test]
fn an_undeclared_link_dependency_is_refused() {
    let keys = link_keys(false).select(&input()).expect("selection");
    let (mut host, head) = host();
    let (admitted_invocation, completed) = evaluate_link(&mut host, head);
    let derived = host
        .derive_echo_operation_effects(&admitted_invocation, completed)
        .expect("derivation");
    let Err(EffectKeyCoverageError::Uncovered { slot, mode }) =
        keys.check_coverage(derived.footprint())
    else {
        panic!("an undeclared read is refused");
    };
    assert_eq!(mode, EffectKeyMode::Read);
    assert_eq!(slot.class, Some(EffectKeyClass::Node));
    assert!(
        [FROM.0, TARGET.0].contains(&slot.local.expect("a node")),
        "the uncovered read is an endpoint the input does not name: {slot:?}"
    );
}

/// The `link` package exactly as the compiler built it, with its
/// `effectBound` and `effectKeys` (echo#1260, Ambyte `bdf320bb`).
const LINK_KEYS_PACKAGE: &str = include_str!(
    "../../crates/warp-core/tests/fixtures/edict-effect-link-keys/link-keys-executable-operation-package.hex"
);
/// `echo:operation-package:v1` identity of [`LINK_KEYS_PACKAGE`], recorded
/// when #1314 retained the bytes.
const LINK_KEYS_PIN: &str = "7135fb62ae564c06135d5fb39eef917b2737ad1a18a6401a4a3f487e31eb7a5e";
/// The compiler's constant `effectBound`, in `ambyte-tariff/3` units.
const LINK_KEYS_BOUND: u64 = 2_674;
/// One matching edge selects `listAt`. The Ambyte oracle hand sum for
/// tariff/3 Tables 1 and 2 is recorded in `public_graph_read_effect.rs`
/// (`link_charges_what_the_oracle_charges_under_tariff_three`).
const LINK_CHARGE: u64 = 2_247;
const TARIFF: &str = "ambyte-tariff/3";

fn link_keys_package() -> (Vec<u8>, [u8; 32]) {
    let package = hex::decode(LINK_KEYS_PACKAGE.trim()).expect("package hex");
    let identity = hash(b"echo:operation-package:v1\0", &package);
    assert_eq!(hex::encode(identity), LINK_KEYS_PIN, "retained identity");
    (package, identity)
}

/// The fixture's graph and head on a [`TrustedRuntimeHost`], with the
/// runtime WAL on `wal` and the Action admission policy installed.
fn owner(wal: Option<&std::path::Path>) -> (TrustedRuntimeHost, WriterHeadKey) {
    let (runtime, engine, head) = parts();
    let mut owner = TrustedRuntimeHost::new(runtime, engine).expect("host");
    if let Some(dir) = wal {
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(dir))
            .expect("the WAL opens");
    }
    owner.install_echo_operation_action_admission_policy_v1(
        EchoOperationInvocationAdmissionPolicy::new(authority(), GRANT, budget()),
    );
    (owner, head)
}

/// Admits and installs the compiler-built package unchanged under its exact
/// policy, with the effect host policy and the scalar maximum `B`.
fn install_link_keys(owner: &mut TrustedRuntimeHost) -> InstalledEchoOperation {
    let (bytes, identity) = link_keys_package();
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(8, NODE_TYPE, limits()))
        .with_maximum_effect_units(LINK_KEYS_BOUND);
    let admitted = owner
        .admit_echo_operation_package(&policy, bytes)
        .expect("the compiler-built package is admitted unchanged");
    owner
        .install_admitted_echo_operation_package(admitted)
        .expect("installation")
}

/// Submits the link Action durably and returns its submission identity.
fn submit_link(
    owner: &mut TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    durable: bool,
) -> [u8; 32] {
    let input = input();
    let parent = owner
        .echo_operation_evaluation_basis_v1(head, application_basis(&input))
        .expect("basis");
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head },
        invocation(installed, head, parent, &input, Some(LINK_KEYS_BOUND)),
    )
    .expect("the invocation decodes");
    let mut app = owner.app();
    if durable {
        app.submit_intent_with_runtime_wal_ack(envelope)
            .expect("durably submitted")
            .submission_id
    } else {
        app.submit_intent(envelope)
            .expect("submitted")
            .submission_id
    }
}

fn effect_outcome(
    owner: &TrustedRuntimeHost,
    submission: &[u8; 32],
) -> EchoOperationEffectResultV1 {
    match owner.echo_operation_action_outcome_v1(submission) {
        Some(EchoOperationActionOutcomeV1::Effect(result)) => (**result).clone(),
        other => panic!("an effect outcome, got {other:?}"),
    }
}

/// Link edges from `FROM` in the head's committed graph.
fn links(owner: &TrustedRuntimeHost, head: WriterHeadKey) -> usize {
    owner
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("worldline")
        .state()
        .store(&WARP)
        .expect("root store")
        .edges_from(&FROM)
        .filter(|edge| edge.id == link_edge() && edge.to == TARGET && edge.ty == EDGE_TYPE)
        .count()
}

/// A fresh, uniquely named WAL directory, removed on drop.
struct WalDir(std::path::PathBuf);

impl WalDir {
    fn new(label: &str) -> Self {
        for ordinal in 0_u64.. {
            let path = std::env::temp_dir().join(format!(
                "echo-consumer-wal-{label}-{}-{ordinal}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("the WAL directory is creatable: {error}"),
            }
        }
        unreachable!("some ordinal is free")
    }
}

impl Drop for WalDir {
    fn drop(&mut self) {
        // Best effort: a leftover directory fails no test.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Commits the link in one real Tick and checks the outcome against the
/// receipt and the graph. Returns the outcome and the commit's basis.
fn commit_link(
    owner: &mut TrustedRuntimeHost,
    head: WriterHeadKey,
    durable: bool,
) -> (
    [u8; 32],
    EchoOperationEffectResultV1,
    EchoOperationEvaluationBasisV1,
) {
    let installed = install_link_keys(owner);
    let submission = submit_link(owner, head, &installed, durable);
    owner.tick_once().expect("the Tick runs");
    let obstruction = owner.echo_operation_action_admission_obstruction_v1(&submission);
    assert_eq!(obstruction, None, "the Action is admitted");
    let outcome = effect_outcome(owner, &submission);
    assert!(
        matches!(outcome.arm(), EchoOperationEffectArmV1::Committed { .. }),
        "the compiler-built link commits: {outcome:?}"
    );
    assert_eq!(outcome.charge().tariff(), TARIFF);
    assert_eq!(
        outcome.charge().units(),
        LINK_CHARGE,
        "committed link charge"
    );
    let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) = outcome.coordinate() else {
        panic!("a Commit coordinate: {outcome:?}");
    };
    let receipt =
        ProvenanceStore::entry(owner.provenance(), head.worldline_id, WorldlineTick::ZERO)
            .expect("the Tick is retained")
            .tick_receipt
            .expect("a scheduler Tick retains its receipt");
    assert_eq!(
        receipt.entries()[usize::try_from(coordinate.member_index()).unwrap()].disposition,
        TickReceiptDisposition::Applied
    );
    let after = owner
        .echo_operation_evaluation_basis_v1(head, application_basis(&input()))
        .expect("basis");
    assert_eq!(
        coordinate.commit_id(),
        after.commit_id(),
        "the receipt names the commit"
    );
    assert_eq!(links(owner, head), 1, "the graph holds the link edge");
    (submission, outcome, after)
}

/// echo#1315: with `trusted_runtime` only, the compiler-built link commits
/// through one real `tick_once`, and its receipt entry is `Applied`.
#[test]
fn a_trusted_runtime_consumer_commits_the_compiler_built_link() {
    let (mut owner, head) = owner(None);
    assert_eq!(links(&owner, head), 0);
    commit_link(&mut owner, head, false);
}

/// echo#1315: a fresh host on the same filesystem WAL recovers exactly the
/// committed outcome and state, and an idle Tick applies nothing twice.
#[test]
fn a_fresh_consumer_host_recovers_the_committed_link_from_its_wal() {
    let dir = WalDir::new("link");
    let (submission, outcome, after, head) = {
        let (mut owner, head) = owner(Some(&dir.0));
        let (submission, outcome, after) = commit_link(&mut owner, head, true);
        (submission, outcome, after, head)
    };
    let (mut fresh, fresh_head) = owner(Some(&dir.0));
    assert_eq!(fresh_head, head);
    let recovered = effect_outcome(&fresh, &submission);
    assert_eq!(
        recovered.charge().units(),
        LINK_CHARGE,
        "recovered link charge"
    );
    assert_eq!(recovered, outcome);
    let basis = fresh
        .echo_operation_evaluation_basis_v1(head, application_basis(&input()))
        .expect("basis");
    assert_eq!(basis.state_root(), after.state_root());
    assert_eq!(basis.commit_id(), after.commit_id());
    assert_eq!(links(&fresh, head), 1);
    fresh.tick_once().expect("an idle Tick runs");
    assert_eq!(links(&fresh, head), 1, "never applied twice");
    let idle = fresh
        .echo_operation_evaluation_basis_v1(head, application_basis(&input()))
        .expect("basis");
    assert_eq!(
        idle.state_root(),
        after.state_root(),
        "the idle Tick changes nothing"
    );
    // The link edge has a fixed id, so a re-apply would leave the count and
    // the root unchanged: the commit and the history must not move either.
    assert_eq!(idle.commit_id(), after.commit_id(), "no new commit");
    assert_eq!(
        ProvenanceStore::len(fresh.provenance(), head.worldline_id).expect("history"),
        1,
        "exactly one retained Tick"
    );
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
}
