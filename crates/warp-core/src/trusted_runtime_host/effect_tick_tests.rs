// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! An effect Action through the trusted runtime host's Tick
//! (flyingrobots/echo#1258, second step): package admission and
//! installation under an effect host policy, Action submission, one
//! `tick_once`, and the outcome the host retains.
//!
//! The package is the public `link` program as the compiler built it
//! (`tests/fixtures/edict-effect-link-keys`, flyingrobots/echo#1260): Ambyte
//! wrote `effectBound` and `effectKeys` and Echo's lowerer wrote the
//! program envelope's `effect_profile` and `key_declaration`. Tests that
//! need a profile no pinned compiler writes (the staged-then-failed program,
//! a tampered bound or carriage, a whole-warp write key) still add it by
//! hand to the older retained package (`tests/fixtures/edict-effect-graph-read`)
//! as ruling C022 rule 3 lays it out, recomputing the package identity.
//! The link reads `SOURCE`'s `E` edges and links `FROM` to the target of the
//! first one. Oracles: the host's own evaluation and derivation seam
//! (`effect_evaluation_frame_v1`, `derive_echo_operation_effects`) on the
//! same parent for the patch digest; the program's law, written by hand, for
//! the edge; the profile for the tariff; one-admission-path.md ("Effects in
//! the Tick, second step") for every disposition.
//!
//! For an `attempt` failure arm, compare the live receipt with an independent
//! unit count. Compare its encoded charge with the one a fresh host reads
//! from the WAL so a shared pricing error cannot pass by round trip alone.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::*;
use crate::echo_operation::{
    echo_operation_action_envelope_v1, inject_footprint_mismatch_for_test,
    inject_host_allocation_failure_for_test, recover_action_outcome_v1, retain_action_outcome_v1,
    EchoOperationEffectHostPolicyV1,
};
use crate::edict_effects::TypedNodeRead;
use crate::edict_pure::EvaluationLimits;
use crate::{
    make_head_id, EchoOperationActionCoordinateV1, EchoOperationBudgetV1, EchoOperationEffectArmV1,
    EdgeId, EdgeRecord, EngineBuilder, GraphStore, InboxPolicy, IngressTarget, NodeId, NodeKey,
    NodeRecord, PlaybackMode, TypeId, WarpId, WorldlineId, WorldlineRuntime, WorldlineState,
    WriterHead, WriterHeadKey,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as Value,
};

const PACKAGE: &str = include_str!(
    "../../tests/fixtures/edict-effect-graph-read/link-executable-operation-package.hex"
);
/// The `link` package as Ambyte `bdf320bb` built it through Echo's checked
/// provider, with the compiler's `effectBound` and `effectKeys` and the
/// lowerer's `effect_profile` and `key_declaration` (flyingrobots/echo#1260).
const COMPILER_PACKAGE: &str = include_str!(
    "../../tests/fixtures/edict-effect-link-keys/link-keys-executable-operation-package.hex"
);
const OPERATION: &str = "consumer.links.program@1.link";
const AUTHORITY_LABEL: &[u8] = b"consumer.links.authority/v1";
const GRANT: Hash = [9; 32];
const TARIFF: &str = "ambyte-tariff/3";
/// The profile's constant bound `U`, and the invocation's budget `B = U`.
/// Installation recomputes `U` and refuses any other carried value (C022
/// rule 2). Oracle: the compiler's `effectBound` for `link`, 2,674
/// `ambyte-tariff/3` units (Amblicit `11dcb097`; the lowerer's
/// `echo_prices_link_as_the_compiler_does`).
const BOUND: u64 = 2_674;
/// The staged-then-failed program's `U`. No pinned compiler emits a bound
/// for it (see its fixture README), so this is Echo's shared calculation
/// (`echo_edict_pure::certified_bound`), pinned so a pricing change shows.
const STAGED_BOUND: u64 = 2_615;
const NODE_TYPE: TypeId = TypeId([0x6b; 32]);
const PORTAL_TYPE: TypeId = TypeId([0x6c; 32]);
const EDGE_TYPE: TypeId = TypeId([0x6d; 32]);
const ROOT_WARP: WarpId = WarpId([0x61; 32]);
const ROOT: NodeId = NodeId([0x62; 32]);
const SOURCE: NodeId = NodeId([0x63; 32]);
const TARGET: NodeId = NodeId([0x64; 32]);
const FROM: NodeId = NodeId([0x65; 32]);
const READ_EDGE: EdgeId = EdgeId([0x66; 32]);
const MAX_RANGE_EDGES: u64 = 8;

fn hash(domain: &[u8], bytes: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    hasher.finalize().into()
}

fn t(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn map(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(fields.into_iter().map(|(k, v)| (t(k), v)).collect())
}

fn id(bytes: impl AsRef<[u8]>) -> Value {
    Value::Bytes(bytes.as_ref().to_vec())
}

fn input_path(path: &[&str]) -> Value {
    map(vec![(
        "input",
        Value::Array(path.iter().map(|segment| t(segment)).collect()),
    )])
}

fn new_edge() -> EdgeId {
    crate::content_address_v1::slot_edge_id(ROOT_WARP, FROM, EDGE_TYPE)
}

fn authority() -> Hash {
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

/// The link's keys (ruling C019): a write of the whole warp it reads, the
/// source node as a read (its aperture entry, C023 rule 1) and the
/// source's `E` range as a read (its range edge type).
fn key_declaration() -> Vec<u8> {
    let warp = input_path(&["read", "warpId"]);
    let source = input_path(&["read", "nodeId"]);
    encode_canonical_cbor_v1(&map(vec![(
        "keys",
        Value::Array(vec![
            map(vec![("mode", Value::Integer(1)), ("warp", warp.clone())]),
            map(vec![
                ("mode", Value::Integer(0)),
                ("warp", warp.clone()),
                ("class", Value::Integer(0)),
                ("local", source.clone()),
            ]),
            map(vec![
                ("mode", Value::Integer(0)),
                ("warp", warp),
                ("class", Value::Integer(4)),
                ("local", source),
                ("sub", input_path(&["read", "edgeType"])),
            ]),
        ]),
    )]))
    .unwrap()
}

/// The field `name` of a canonical map.
fn field<'a>(value: &'a mut Value, name: &str) -> &'a mut Value {
    let Value::Map(fields) = value else {
        panic!("{name}: not a map");
    };
    fields
        .iter_mut()
        .find_map(|(key, value)| (*key == t(name)).then_some(value))
        .unwrap_or_else(|| panic!("no field {name}"))
}

fn insert(value: &mut Value, name: &str, new: Value) {
    let Value::Map(fields) = value else {
        panic!("{name}: not a map");
    };
    fields.push((t(name), new));
}

/// Decodes the embedded canonical bytes at `name`, applies `edit`, and
/// writes them back.
fn edit_embedded(value: &mut Value, name: &str, edit: impl FnOnce(&mut Value)) {
    let slot = field(value, name);
    let Value::Bytes(bytes) = slot else {
        panic!("{name}: not bytes");
    };
    let mut inner = decode_canonical_cbor_v1(bytes).expect("canonical");
    edit(&mut inner);
    *slot = Value::Bytes(encode_canonical_cbor_v1(&inner).unwrap());
}

fn digest(domain: &str, value: &Value) -> Hash {
    echo_edict_canonical::digest_canonical_value_bytes_v1(domain, value).unwrap()
}

/// The compiler-built link package (flyingrobots/echo#1260): Ambyte wrote
/// `effectBound` and `effectKeys`, and Echo's lowerer wrote `effect_profile`
/// and `key_declaration`; no profile byte is added here. `authority` replaces its
/// authority profile, so one Action admission policy admits it beside
/// another package; under the link's own authority the bytes are the
/// retained ones. Returns the bytes and the package identity.
fn profiled_package_under(authority: Hash) -> (Vec<u8>, Hash) {
    let mut bytes = hex::decode(COMPILER_PACKAGE.trim()).expect("retained hex");
    if authority != self::authority() {
        let mut package = decode_canonical_cbor_v1(&bytes).expect("canonical package");
        *field(&mut package, "authority_profile_identity") = id(authority);
        bytes = encode_canonical_cbor_v1(&package).unwrap();
    }
    let identity = hash(b"echo:operation-package:v1\0", &bytes);
    (bytes, identity)
}

/// The retained link package carrying `units` as its bound, in both the
/// Target IR intent's `effectBound` and the package's `effect_profile`.
fn profiled_package_carrying(units: u64) -> (Vec<u8>, Hash) {
    profiled_package_with(
        PACKAGE,
        key_declaration(),
        None,
        "target_ir_artifact",
        units,
    )
}

/// As [`profiled_package_under`], for any retained effect package hex and
/// key declaration, keeping the package's own authority profile.
fn profiled_package_from(package_hex: &str, declaration: Vec<u8>, units: u64) -> (Vec<u8>, Hash) {
    profiled_package_with(package_hex, declaration, None, "target_ir_artifact", units)
}

/// The retained package with the carriage on the intent of the embedded
/// artifact `carrier` (`core_artifact`, `target_ir_artifact`, or `both`).
fn profiled_package_carried_in(carrier: &str) -> (Vec<u8>, Hash) {
    profiled_package_with(PACKAGE, key_declaration(), None, carrier, BOUND)
}

/// The older retained link package with the profile added by hand, as the
/// lowerer lays it out (ruling C022 rules 3 and 6): the compiled Target IR
/// intent carries `effectBound` and `effectKeys`, the program envelope
/// carries `effect_profile` and `key_declaration`, and every identity that
/// binds the changed Target IR is recomputed. Kept for the programs no
/// pinned compiler profiles and for tampered carriage.
fn profiled_package_with(
    package_hex: &str,
    declaration: Vec<u8>,
    authority: Option<Hash>,
    carrier: &str,
    units: u64,
) -> (Vec<u8>, Hash) {
    let bytes = hex::decode(package_hex.trim()).expect("retained hex");
    let mut package = decode_canonical_cbor_v1(&bytes).expect("canonical package");
    let keys = crate::edict_effects::EffectKeyDeclaration::from_canonical_bytes(&declaration)
        .expect("the declaration decodes")
        .identity();
    let mut core_identity = [0; 32];
    let mut target_identity = [0; 32];
    edit_embedded(&mut package, "program", |envelope| {
        edit_embedded(envelope, "compiled_program", |bundle| {
            let Value::Text(intent) = field(bundle, "intent").clone() else {
                panic!("the intent is text");
            };
            let carry = |artifact: &mut Value| {
                let carried = field(field(artifact, "intents"), &intent);
                insert(
                    carried,
                    "effectBound",
                    map(vec![
                        ("tariff", t(TARIFF)),
                        ("form", t("constant")),
                        ("units", Value::Integer(i128::from(units))),
                    ]),
                );
                insert(carried, "effectKeys", Value::Bytes(declaration.clone()));
            };
            edit_embedded(bundle, "core_artifact", |module| {
                if carrier != "target_ir_artifact" {
                    carry(module);
                }
                core_identity = digest("edict.core.module/v1", module);
            });
            edit_embedded(bundle, "target_ir_artifact", |target| {
                if carrier != "core_artifact" {
                    carry(target);
                }
                *field(
                    field(field(target, "semanticClosure"), "sourceCore"),
                    "digest",
                ) = Value::Array(vec![t("sha256"), id(core_identity)]);
                target_identity = digest("edict.target-ir.artifact/v1", target);
            });
        });
        *field(envelope, "target_ir_identity") = id(target_identity);
        insert(
            envelope,
            "effect_profile",
            map(vec![
                ("profile", t("ambyte.effect/v1")),
                ("tariff", t(TARIFF)),
                (
                    "bound",
                    map(vec![
                        ("form", t("constant")),
                        ("units", Value::Integer(i128::from(units))),
                    ]),
                ),
                ("keys", id(keys)),
            ]),
        );
        insert(
            envelope,
            "key_declaration",
            Value::Bytes(declaration.clone()),
        );
    });
    if let Some(authority) = authority {
        *field(&mut package, "authority_profile_identity") = id(authority);
    }
    let closure = field(&mut package, "semantic_closure");
    *field(closure, "core_identity") = id(core_identity);
    *field(closure, "target_ir_identity") = id(target_identity);
    let bytes = encode_canonical_cbor_v1(&package).unwrap();
    let identity = hash(b"echo:operation-package:v1\0", &bytes);
    (bytes, identity)
}

/// `SOURCE` with one `E` edge to `TARGET`, and `FROM` to link from.
fn state() -> WorldlineState {
    let mut store = GraphStore::new(ROOT_WARP);
    store.insert_node(ROOT, NodeRecord { ty: PORTAL_TYPE });
    for node in [SOURCE, TARGET, FROM] {
        store.insert_node(node, NodeRecord { ty: NODE_TYPE });
    }
    store.insert_edge(
        SOURCE,
        EdgeRecord {
            id: READ_EDGE,
            from: SOURCE,
            to: TARGET,
            ty: EDGE_TYPE,
        },
    );
    WorldlineState::from_root_store(store, ROOT).expect("root state")
}

/// A host with no WAL, the profiled package installed under an effect host
/// policy, and the Action admission policy installed.
fn host() -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    host_with(false)
}

/// As [`host`], with an in-memory runtime WAL opened before installation
/// when `wal` is set.
fn host_with(wal: bool) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    host_on(wal.then(TrustedRuntimeWalConfig::in_memory))
}

/// A host on the link fixture's state and head, before any package is
/// installed, with `wal` enabled when given.
fn bare_host(wal: Option<TrustedRuntimeWalConfig>) -> (TrustedRuntimeHost, WriterHeadKey) {
    try_bare_host(wal).expect("the WAL opens")
}

/// As [`bare_host`], returning the WAL's refusal to open instead.
fn try_bare_host(
    wal: Option<TrustedRuntimeWalConfig>,
) -> Result<(TrustedRuntimeHost, WriterHeadKey), TrustedRuntimeHostError> {
    try_bare_host_on(wal, state())
}

/// As [`try_bare_host`], on `state`.
fn try_bare_host_on(
    wal: Option<TrustedRuntimeWalConfig>,
    state: WorldlineState,
) -> Result<(TrustedRuntimeHost, WriterHeadKey), TrustedRuntimeHostError> {
    let store = state.store(&ROOT_WARP).expect("root store").clone();
    let head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x6a; 32]),
        head_id: make_head_id("effect-tick"),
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
    let engine = EngineBuilder::new(store, ROOT).build();
    let mut host = TrustedRuntimeHost::new(runtime, engine).expect("host");
    if let Some(config) = wal {
        host.enable_runtime_wal(config)?;
    }
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    Ok((host, head))
}

/// As [`host_with`], on the given WAL configuration.
fn host_on(
    wal: Option<TrustedRuntimeWalConfig>,
) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    host_under(wal, None)
}

/// As [`host_on`], with the admission policy's scalar effect maximum `B`
/// (C022 rule 2) set to `maximum`, when given.
fn host_under(
    wal: Option<TrustedRuntimeWalConfig>,
    maximum: Option<u64>,
) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    let (mut host, head) = bare_host(wal);
    let (policy, bytes) = link_policy_with_maximum(maximum);
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("the profiled package is admitted");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installation");
    (host, head, installed)
}

/// Admits and installs the profiled link package under `authority`, with
/// `maximum` as its admission policy's budget.
fn install_link(
    host: &mut TrustedRuntimeHost,
    authority: Hash,
    maximum: EchoOperationBudgetV1,
) -> InstalledEchoOperation {
    install_link_package(host, profiled_package_under(authority), authority, maximum)
}

/// The older link package under `authority` with the hand-written
/// whole-warp write key ([`key_declaration`]). The compiler's keys name
/// only the edge and its range, so a fixed atom write elsewhere in the warp
/// does not interfere with them; this declaration makes it interfere.
fn whole_warp_link_under(authority: Hash) -> (Vec<u8>, Hash) {
    profiled_package_with(
        PACKAGE,
        key_declaration(),
        Some(authority),
        "target_ir_artifact",
        BOUND,
    )
}

/// Admits and installs the link package `(bytes, identity)` under
/// `authority`, with `maximum` as its admission policy's budget.
fn install_link_package(
    host: &mut TrustedRuntimeHost,
    (bytes, identity): (Vec<u8>, Hash),
    authority: Hash,
    maximum: EchoOperationBudgetV1,
) -> InstalledEchoOperation {
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority, maximum)
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
            MAX_RANGE_EDGES,
            NODE_TYPE,
            limits(),
        ));
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("the profiled package is admitted");
    host.install_admitted_echo_operation_package(admitted)
        .expect("installation")
}

fn invocation_policy() -> EchoOperationInvocationAdmissionPolicy {
    EchoOperationInvocationAdmissionPolicy::new(authority(), GRANT, budget())
}

/// The link's input: read `SOURCE`'s `E` edges and link `FROM`.
fn input() -> Vec<u8> {
    encode_canonical_cbor_v1(&map(vec![
        ("anchor", Value::Bytes(vec![0x5a; 32])),
        (
            "read",
            map(vec![
                ("edgeType", id(EDGE_TYPE.0)),
                ("nodeId", id(SOURCE.0)),
                ("warpId", id(ROOT_WARP.0)),
            ]),
        ),
        ("edgeId", id(new_edge().0)),
        ("fromId", id(FROM.0)),
    ]))
    .unwrap()
}

fn application_basis() -> EchoOperationApplicationBasisV1 {
    basis_for(&input())
}

fn basis_for(input: &[u8]) -> EchoOperationApplicationBasisV1 {
    EchoOperationApplicationBasisV1::new(
        hash(
            b"echo:operation-profile:v1\0",
            b"echo.operation.basis.edict-effect/v1",
        ),
        hash(b"echo:operation-edict-effect-basis:v1\0", input),
    )
}

/// The canonical effect invocation on the host's current parent, with its
/// semantic budget `B = U`.
fn invocation(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
) -> Vec<u8> {
    invocation_with_steps(host, head, installed, 16_384)
}

/// As [`invocation`], with `steps` as its delegated step budget, so two
/// invocations of the same input differ.
fn invocation_with_steps(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    steps: i128,
) -> Vec<u8> {
    invocation_of(host, head, installed, steps, &input())
}

/// As [`invocation_with_steps`], with `input` as its application input.
fn invocation_of(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    steps: i128,
    input: &[u8],
) -> Vec<u8> {
    let basis = host
        .echo_operation_evaluation_basis_v1(head, basis_for(input))
        .expect("basis");
    let app = basis.application_basis();
    encode_canonical_cbor_v1(&map(vec![
        ("schema", t("echo.operation-invocation/v1")),
        ("kind", t("edict-effect-program/v1")),
        ("package_id", id(installed.package_identity())),
        ("operation_coordinate", t(installed.operation_coordinate())),
        ("authority_grant_identity", id(GRANT)),
        (
            "delegated_budget",
            map(vec![
                ("steps", Value::Integer(steps)),
                ("read_bytes", Value::Integer(4096)),
                ("write_bytes", Value::Integer(4096)),
            ]),
        ),
        (
            "semantic_budget",
            map(vec![
                ("tariff", t(TARIFF)),
                ("units", Value::Integer(i128::from(BOUND))),
            ]),
        ),
        ("application_input_bytes", Value::Bytes(input.to_vec())),
        (
            "evaluation_basis",
            map(vec![
                ("worldline_id", id(head.worldline_id.as_bytes())),
                ("head_id", id(head.head_id.as_bytes())),
                (
                    "worldline_tick",
                    Value::Integer(i128::from(basis.worldline_tick().as_u64())),
                ),
                (
                    "commit_global_tick",
                    basis
                        .commit_global_tick()
                        .map_or(Value::Null, |tick| Value::Integer(tick.as_u64().into())),
                ),
                ("state_root", id(basis.state_root())),
                ("commit_id", id(basis.commit_id())),
                (
                    "application_basis_schema_identity",
                    id(app.schema_identity()),
                ),
                ("application_basis_value_identity", id(app.value_identity())),
            ]),
        ),
    ]))
    .unwrap()
}

fn submit(host: &mut TrustedRuntimeHost, head: WriterHeadKey, bytes: Vec<u8>) -> Hash {
    let envelope = echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
        .expect("the effect invocation is a canonical Action");
    host.app()
        .submit_intent(envelope)
        .expect("submitted")
        .submission_id
}

/// The oracle: the host's own evaluation and derivation seam on the same
/// parent, with the C023 parameters the keys and policy name. Returns the
/// invocation's identity and its derived patch digest.
fn oracle(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    bytes: &[u8],
) -> (Hash, Hash) {
    let admitted = host
        .admit_echo_operation_invocation(&invocation_policy(), bytes)
        .expect("the invocation is admitted");
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let completed = {
        let mut frame = host
            .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], MAX_RANGE_EDGES, budget(), limits())
            .expect("frame")
            .with_footprint_law(program.footprint_law().clone())
            .expect("law");
        frame
            .evaluate_effect(
                &program,
                &input(),
                &[TypedNodeRead {
                    node: NodeKey {
                        warp_id: ROOT_WARP,
                        local_id: SOURCE,
                    },
                    absent_node_type: NODE_TYPE,
                }],
            )
            .expect("the link evaluates");
        frame.into_effect_evaluation(1 << 20).expect("completed")
    };
    let derived = host
        .derive_echo_operation_effects(&admitted, completed)
        .expect("the link derives");
    (
        admitted
            .invocation()
            .identity()
            .expect("identity")
            .as_hash(),
        derived.patch().digest(),
    )
}

/// The completed evaluation's output, as the oracle's frame produces it on
/// the host's current parent.
fn oracle_output(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
) -> Vec<u8> {
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let mut frame = host
        .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], MAX_RANGE_EDGES, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("law");
    frame
        .evaluate_effect(
            &program,
            &input(),
            &[TypedNodeRead {
                node: NodeKey {
                    warp_id: ROOT_WARP,
                    local_id: SOURCE,
                },
                absent_node_type: NODE_TYPE,
            }],
        )
        .expect("the link evaluates");
    frame
        .into_effect_evaluation(1 << 20)
        .expect("completed")
        .output()
        .to_vec()
}

fn root_store(host: &TrustedRuntimeHost, head: WriterHeadKey) -> GraphStore {
    host.runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("worldline")
        .state()
        .store(&ROOT_WARP)
        .expect("root store")
        .clone()
}

fn effect_outcome(
    host: &TrustedRuntimeHost,
    submission: &Hash,
) -> Box<crate::EchoOperationEffectResultV1> {
    match host.echo_operation_action_outcome_v1(submission) {
        Some(EchoOperationActionOutcomeV1::Effect(result)) => result.clone(),
        other => panic!("an effect outcome, got {other:?}"),
    }
}

/// The headline acceptance test: one effect Action, admitted and installed
/// on a host without a WAL, commits in one real Tick. Its outcome is
/// `Committed` with the derived patch's digest, its receipt entry is
/// `Applied`, the graph holds the link, and its `EOACT004` record
/// round-trips with the profile's tariff.
#[test]
fn an_admitted_effect_commits_in_one_tick() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let (invocation_id, patch_digest) = oracle(&host, head, &installed, &bytes);
    let before = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let submission = submit(&mut host, head, bytes);
    host.tick_once().expect("the Tick runs");

    assert_eq!(
        host.echo_operation_action_admission_obstruction_v1(&submission),
        None
    );
    let result = effect_outcome(&host, &submission);
    assert_eq!(result.invocation_id(), invocation_id);
    let EchoOperationEffectArmV1::Committed {
        patch_digest: committed,
        ..
    } = *result.arm()
    else {
        panic!("the effect commits: {result:?}");
    };
    assert_eq!(committed, patch_digest, "the derived patch committed");
    assert_eq!(result.charge().tariff(), TARIFF, "the profile's tariff");
    let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) = result.coordinate() else {
        panic!("a Commit coordinate: {result:?}");
    };
    let after = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(coordinate.commit_id(), after.commit_id());
    assert_eq!(
        after.worldline_tick().as_u64(),
        before.worldline_tick().as_u64() + 1
    );

    let receipt = crate::ProvenanceStore::entry(
        host.provenance(),
        head.worldline_id,
        crate::WorldlineTick::ZERO,
    )
    .expect("the Tick is retained")
    .tick_receipt
    .expect("a scheduler Tick retains its receipt");
    let entry = receipt.entries()[coordinate.member_index() as usize];
    assert_eq!(entry.disposition, crate::TickReceiptDisposition::Applied);

    // The program's law: `FROM`'s `E` slot now links to what it read.
    let store = root_store(&host, head);
    assert!(
        store
            .edges_from(&FROM)
            .any(|edge| edge.id == new_edge() && edge.to == TARGET && edge.ty == EDGE_TYPE),
        "the graph holds the link edge"
    );

    let ingress = host
        .runtime()
        .witnessed_submission(&submission)
        .expect("witnessed")
        .ingress_id;
    let outcome = EchoOperationActionOutcomeV1::Effect(result);
    let retained =
        retain_action_outcome_v1(submission, ingress, &outcome, None).expect("the outcome writes");
    assert_eq!(&retained[..8], b"EOACT004");
    assert_eq!(retained[72], 11, "tag 11");
    let (recovered_submission, recovered_ingress, recovered, _) =
        recover_action_outcome_v1(&retained).expect("the outcome reads");
    assert_eq!(
        (recovered_submission, recovered_ingress),
        (submission, ingress)
    );
    assert_eq!(recovered, outcome);
}

/// C021 rule 7 on the host: with the C021 rule 8 fault injected, the lone
/// effect's derivation reports `FootprintMismatch`; it is refused
/// terminally as `Violated` under an Attempt coordinate, no patch settles
/// and the parent does not advance.
#[test]
fn a_faulted_effect_is_violated_and_nothing_commits() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
    let before = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    inject_footprint_mismatch_for_test(invocation_id);
    let submission = submit(&mut host, head, bytes);
    host.tick_once().expect("the Tick runs");

    let result = effect_outcome(&host, &submission);
    assert!(
        matches!(
            result.arm(),
            EchoOperationEffectArmV1::Violated(refusal)
                if refusal.kind() == crate::EchoOperationEffectDerivationKindV1::FootprintMismatch
        ),
        "the violator is refused terminally: {result:?}"
    );
    assert!(
        matches!(
            result.coordinate(),
            Some(EchoOperationActionCoordinateV1::Attempt(_))
        ),
        "an abort record's coordinate"
    );
    let after = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(after, before, "the parent does not advance");
    assert!(root_store(&host, head).edges_from(&FROM).next().is_none());
}

/// #1258 review, finding 2: an effect admitted under its package, whose
/// package leaves before the Tick, is refused alone as `PackageChanged`;
/// the Tick does not fail.
#[test]
fn an_effect_whose_package_left_after_admission_is_package_changed() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let submission = submit(&mut host, head, bytes);
    let admitted = host
        .admit_pending_echo_operation_actions_v1(&mut TicketedIngressStagingRollback::default())
        .expect("admission runs");
    assert!(
        admitted.contains_key(&submission),
        "admitted before the Tick"
    );
    assert!(host
        .engine
        .remove_echo_operation_package_for_test(installed.package_id())
        .is_some());
    host.tick_once()
        .expect("a changed package is no runtime error");
    let result = effect_outcome(&host, &submission);
    assert_eq!(result.arm(), &EchoOperationEffectArmV1::PackageChanged);
    assert!(root_store(&host, head).edges_from(&FROM).next().is_none());
}

/// #1258 review, P1: two effects of one input on one parent hold the same
/// keys. The first in ingress order commits; the second is deferred (D3) and
/// stays pending. At the next Tick it names a parent that is no longer the
/// frontier, so it is refused `RefusedStale` before it reserves or is
/// evaluated, never rebased onto the new parent (exact basis, O4).
#[test]
fn a_deferred_effect_on_an_old_parent_is_refused_stale() {
    let (mut host, head, installed) = host();
    let first = invocation_with_steps(&host, head, &installed, 16_384);
    let second = invocation_with_steps(&host, head, &installed, 16_383);
    let named = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let submissions = [
        submit(&mut host, head, first),
        submit(&mut host, head, second),
    ];
    host.tick_once().expect("the first Tick runs");
    let decided = submissions
        .iter()
        .filter(|submission| host.echo_operation_action_outcome_v1(submission).is_some())
        .collect::<Vec<_>>();
    let [committed] = decided[..] else {
        panic!("exactly one effect is decided in the first Tick: {decided:?}");
    };
    assert!(matches!(
        effect_outcome(&host, committed).arm(),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    let deferred = submissions
        .iter()
        .find(|submission| *submission != committed)
        .expect("the deferred effect");
    let advanced = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    host.tick_once().expect("the second Tick runs");
    let result = effect_outcome(&host, deferred);
    assert_eq!(
        result.arm(),
        &EchoOperationEffectArmV1::RefusedStale {
            evaluation_basis_id: named.identity().as_hash(),
        },
        "the deferred effect is refused stale"
    );
    assert_eq!(result.charge().units(), 0, "it is never evaluated");
    let after = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(
        after.state_root(),
        advanced.state_root(),
        "the stale effect writes nothing"
    );
}

/// #1258 review: a host allocation failure during a selected effect's
/// evaluation is an infrastructure fault, not a terminal effect outcome.
/// The Tick fails as an infrastructure fault: the pass restores its head,
/// records a scheduler fault, decides nothing, and the submission stays
/// pending, as for any other host fault of a pass.
#[test]
fn a_host_allocation_failure_leaves_the_effect_undecided() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
    let before = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let submission = submit(&mut host, head, bytes);
    inject_host_allocation_failure_for_test(invocation_id, true);
    let failed = host.tick_once();
    inject_host_allocation_failure_for_test(invocation_id, false);
    assert!(
        matches!(
            &failed,
            Err(TrustedRuntimeHostError::Runtime(error))
                if matches!(
                    error.as_ref(),
                    RuntimeError::EchoOperationCommit(
                        crate::EchoOperationCommitErrorV1::EffectHostAllocationFailed {
                            invocation_id: faulted,
                        }
                    ) if *faulted == invocation_id
                )
        ),
        "a host fault fails the Tick: {:?}",
        failed.map(|_| ())
    );
    assert!(matches!(
        host.runtime().observe_intent_outcome(&submission),
        crate::IntentOutcomeObservation::Pending { .. }
    ));
    assert!(
        host.echo_operation_action_outcome_v1(&submission).is_none(),
        "no Action decision is retained"
    );
    let after = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(after, before, "nothing commits");
    assert!(root_store(&host, head).edges_from(&FROM).next().is_none());
}

/// The tariff/3 charge the frame reports for the link, evaluated as
/// [`oracle`] does.
fn oracle_tariff(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
) -> u64 {
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let mut frame = host
        .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], MAX_RANGE_EDGES, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("law");
    frame
        .evaluate_effect(
            &program,
            &input(),
            &[TypedNodeRead {
                node: NodeKey {
                    warp_id: ROOT_WARP,
                    local_id: SOURCE,
                },
                absent_node_type: NODE_TYPE,
            }],
        )
        .expect("the link evaluates");
    frame.tariff_charge().expect("no overflow")
}

/// The receipt's charge is the frame's `ambyte-tariff/3` charge, labelled
/// with the admitted tariff (echo#1263), not the step reading.
#[test]
fn a_committed_effect_records_its_tariff_charge() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let tariff = oracle_tariff(&host, head, &installed);
    let submission = submit(&mut host, head, bytes);
    host.tick_once().expect("the Tick runs");
    let result = effect_outcome(&host, &submission);
    assert_eq!(result.charge().tariff(), "ambyte-tariff/3");
    assert_eq!(result.charge().units(), tariff);
}

/// A tariff/3 charge that overflowed `u64` is above every ceiling: the
/// effect is refused as over budget, and its units are the saturated
/// reading, never a smaller made-up charge (echo#1263).
#[test]
fn an_overflowed_tariff_charge_refuses_the_effect_as_over_budget() {
    let crate::echo_operation::effect_tick::EffectTickResultV1::Refused { arm, units, .. } =
        crate::echo_operation::effect_tick::overflowed_tariff_refusal(
            crate::EchoOperationEffectFailedObservationV1 {
                reads_digest: [0; 32],
                staged_digest: crate::edict_effects::staged_proposal_digest(&[]),
                staged_count: 0,
            },
        )
    else {
        panic!("an overflow is refused");
    };
    assert_eq!(units, u64::MAX);
    let EchoOperationEffectArmV1::EvaluationRefused(refusal) = arm else {
        panic!("an evaluation refusal: {arm:?}");
    };
    assert!(
        refusal.detail.contains("BudgetExceeded"),
        "{}",
        refusal.detail
    );
}

/// flyingrobots/echo#1251, batch-order fuzz through the real Tick: four
/// distinct link invocations (they differ only in their step budget), all
/// writing `FROM`'s `E` slot, are submitted to fresh hosts in every arrival
/// order and settled by one `tick_once` each. Each order must give the same
/// parent state root after the Tick, the same single committed member (the
/// first in ingress order, C021 rule 1), and the same three key deferrals
/// that stay pending with no outcome (C021 rules 2 and 4).
///
/// This is an end-to-end witness, not a test of the effect pass in
/// isolation: the head inbox is keyed by ingress identity, so arrival order
/// does not reach the pass, and no single-line break of the pass turns it
/// RED. The calibrated settlement-order fuzz is
/// `mixed_batch_decisions_are_independent_of_arrival_order`.
#[test]
fn effect_batch_decisions_are_independent_of_submission_order() {
    const STEPS: [i128; 4] = [16_384, 16_385, 16_386, 16_387];
    let mut expected: Option<(Hash, Vec<Option<bool>>)> = None;
    let mut orders = Vec::new();
    for a in 0..4 {
        for b in 0..4 {
            for c in 0..4 {
                for d in 0..4 {
                    let order = [a, b, c, d];
                    let mut seen = [false; 4];
                    if order
                        .iter()
                        .all(|&i| !std::mem::replace(&mut seen[i], true))
                    {
                        orders.push(order);
                    }
                }
            }
        }
    }
    assert_eq!(orders.len(), 24, "every permutation of four");
    for order in orders {
        let (mut host, head, installed) = host();
        // Submission identities by invocation, whatever the arrival order.
        let mut submissions = [[0_u8; 32]; 4];
        for index in order {
            let bytes = invocation_with_steps(&host, head, &installed, STEPS[index]);
            submissions[index] = submit(&mut host, head, bytes);
        }
        host.tick_once().expect("the Tick runs");
        let root = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis")
            .state_root();
        // Per invocation: Some(true) committed, Some(false) another
        // outcome, None no outcome (pending).
        let decided = submissions
            .iter()
            .map(
                |submission| match host.echo_operation_action_outcome_v1(submission) {
                    None => None,
                    Some(EchoOperationActionOutcomeV1::Effect(result)) => Some(matches!(
                        result.arm(),
                        EchoOperationEffectArmV1::Committed { .. }
                    )),
                    Some(other) => panic!("an effect outcome or none, got {other:?}"),
                },
            )
            .collect::<Vec<_>>();
        assert_eq!(
            decided.iter().filter(|d| **d == Some(true)).count(),
            1,
            "exactly one link commits: {decided:?}"
        );
        assert_eq!(
            decided.iter().filter(|d| d.is_none()).count(),
            3,
            "the three interfering links stay pending: {decided:?}"
        );
        match &expected {
            None => expected = Some((root, decided)),
            Some(first) => assert_eq!(
                (&root, &decided),
                (&first.0, &first.1),
                "arrival order {order:?} changed the Tick"
            ),
        }
    }
}

/// The compiler-built `stageThenRead` program (flyingrobots/echo#1283): it
/// stages `ensureEdge(fromId -> toId)` and then reads `read.nodeId`'s `E`
/// edges, mapping a missing source to the authored `SourceMissing`
/// obstruction. Built by Ambyte `bdf320bb` through Echo's checked provider
/// package; see the fixture's README.
const STAGED_PACKAGE: &str = include_str!(
    "../../tests/fixtures/edict-effect-staged-then-failed/staged-then-failed-executable-operation-package.hex"
);
const STAGED_OPERATION: &str = "consumer.links.program@1.stageThenRead";
/// A node that never exists, so the read after the staged write fails.
const MISSING: NodeId = NodeId([0x67; 32]);
/// Where the failing program stages its edge.
const STAGED_FROM: NodeId = NodeId([0x68; 32]);
const STAGED_EDGE: EdgeId = EdgeId([0x69; 32]);

/// A C019 key over `read.warpId`.
fn key(mode: i128, class: i128, local: Value, sub: Option<Value>) -> Value {
    let mut fields = vec![
        ("mode", Value::Integer(mode)),
        ("warp", input_path(&["read", "warpId"])),
        ("class", Value::Integer(class)),
        ("local", local),
    ];
    if let Some(sub) = sub {
        fields.push(("sub", sub));
    }
    map(fields)
}

/// Narrow keys for the committing `link` peer (as `link_declaration` in
/// `edict_effects/keys_tests.rs`): reads the source, its `E` range and
/// every node (the link target comes from graph data), and writes its edge
/// and `fromId`'s `E` range.
fn narrow_link_declaration() -> Vec<u8> {
    let edge_type = || Some(input_path(&["read", "edgeType"]));
    encode_canonical_cbor_v1(&map(vec![(
        "keys",
        Value::Array(vec![
            key(0, 0, input_path(&["read", "nodeId"]), None),
            key(0, 4, input_path(&["read", "nodeId"]), edge_type()),
            map(vec![
                ("mode", Value::Integer(0)),
                ("warp", input_path(&["read", "warpId"])),
                ("class", Value::Integer(0)),
            ]),
            key(1, 1, input_path(&["edgeId"]), None),
            key(1, 4, input_path(&["fromId"]), edge_type()),
        ]),
    )]))
    .unwrap()
}

/// The staged program's keys: it reads the source and its `E` range, and
/// writes its edge and `fromId`'s `E` range. Disjoint from the peer's
/// writes and reads.
fn staged_declaration() -> Vec<u8> {
    let edge_type = || Some(input_path(&["read", "edgeType"]));
    encode_canonical_cbor_v1(&map(vec![(
        "keys",
        Value::Array(vec![
            key(0, 0, input_path(&["read", "nodeId"]), None),
            key(0, 4, input_path(&["read", "nodeId"]), edge_type()),
            key(1, 1, input_path(&["edgeId"]), None),
            key(1, 4, input_path(&["fromId"]), edge_type()),
        ]),
    )]))
    .unwrap()
}

/// The failing program's input: stage `STAGED_FROM -> TARGET`, then read
/// the `E` edges of `MISSING`.
fn staged_input() -> Vec<u8> {
    encode_canonical_cbor_v1(&map(vec![
        ("anchor", Value::Bytes(vec![0x5a; 32])),
        (
            "read",
            map(vec![
                ("edgeType", id(EDGE_TYPE.0)),
                ("nodeId", id(MISSING.0)),
                ("warpId", id(ROOT_WARP.0)),
            ]),
        ),
        ("edgeId", id(STAGED_EDGE.0)),
        ("fromId", id(STAGED_FROM.0)),
        ("toId", id(TARGET.0)),
    ]))
    .unwrap()
}

/// The link fixture's state with `STAGED_FROM`, where the failing program
/// stages its edge.
fn staged_state() -> WorldlineState {
    let mut store = state().store(&ROOT_WARP).expect("root store").clone();
    store.insert_node(STAGED_FROM, NodeRecord { ty: NODE_TYPE });
    WorldlineState::from_root_store(store, ROOT).expect("root state")
}

/// A host holding the `link` peer and the staged-then-failed program, both
/// with narrow, disjoint keys, so neither defers the other.
fn mixed_host() -> (
    TrustedRuntimeHost,
    WriterHeadKey,
    InstalledEchoOperation,
    InstalledEchoOperation,
) {
    staged_host(None)
}

/// As [`mixed_host`], on the WAL configuration `wal`
/// (flyingrobots/echo#1292).
fn staged_host(
    wal: Option<TrustedRuntimeWalConfig>,
) -> (
    TrustedRuntimeHost,
    WriterHeadKey,
    InstalledEchoOperation,
    InstalledEchoOperation,
) {
    let (mut host, head) = try_bare_host_on(wal, staged_state()).expect("the host opens");
    let mut install = |hex: &str, declaration: Vec<u8>, operation: &str, units: u64| {
        let (bytes, identity) = profiled_package_from(hex, declaration, units);
        let policy =
            EchoOperationAdmissionPolicy::exact(identity, operation, authority(), budget())
                .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
                    MAX_RANGE_EDGES,
                    NODE_TYPE,
                    limits(),
                ));
        let admitted = host
            .admit_echo_operation_package(&policy, bytes)
            .expect("the profiled package is admitted");
        host.install_admitted_echo_operation_package(admitted)
            .expect("installation")
    };
    let link = install(PACKAGE, narrow_link_declaration(), OPERATION, BOUND);
    let staged = install(
        STAGED_PACKAGE,
        staged_declaration(),
        STAGED_OPERATION,
        STAGED_BOUND,
    );
    (host, head, link, staged)
}

/// The staged program evaluated as the Tick does, on the same parent: it
/// must fail with the authored `SourceMissing` obstruction, which only the
/// read after its `ensureEdge` can raise. Returns the frame's tariff/3
/// charge and the observation Table 11 keeps: the digest of its read
/// footprint and of the one intent it staged (flyingrobots/echo#1290).
fn staged_oracle(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
) -> (u64, crate::EchoOperationEffectFailedObservationV1) {
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, basis_for(&staged_input()))
        .expect("basis");
    let mut frame = host
        .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], MAX_RANGE_EDGES, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("law");
    let error = frame
        .evaluate_effect(
            &program,
            &staged_input(),
            &[TypedNodeRead {
                node: NodeKey {
                    warp_id: ROOT_WARP,
                    local_id: MISSING,
                },
                absent_node_type: NODE_TYPE,
            }],
        )
        .expect_err("the program fails after staging");
    assert!(
        format!("{error:?}").contains("fx.SourceMissing"),
        "the authored obstruction: {error:?}"
    );
    // The package's structured IR binds `fx.ensureEdge` before `fx.outgoing`,
    // and only the read's failure map produces `SourceMissing`, so the write
    // was staged before the failure, and the frame keeps it.
    let staged = frame.failed_staging();
    assert!(
        matches!(
            staged,
            [crate::edict_effects::EffectMutation::EnsureEdge { edge, from, to, .. }]
                if edge.local_id == STAGED_EDGE && *from == STAGED_FROM && *to == TARGET
        ),
        "the one staged intent is the edge write: {staged:?}"
    );
    assert!(frame.buffered_mutations().is_empty(), "nothing is proposed");
    let observation = crate::EchoOperationEffectFailedObservationV1 {
        reads_digest: crate::echo_operation::footprint_digest(frame.footprint()),
        staged_digest: crate::edict_effects::staged_proposal_digest(staged),
        staged_count: 1,
    };
    (frame.tariff_charge().expect("no overflow"), observation)
}

/// flyingrobots/echo#1283, Table 11's language-failure row through a real
/// Tick: a compiler-built program stages an edge write and then fails its
/// read. It is terminal (`EvaluationRefused` at the evaluation stage with
/// the authored `SourceMissing`, its charge and an obstruction receipt
/// entry), and its staged edge is not published, while a `link` peer in the
/// same Tick commits. Its outcome keeps Table 11's whole observation: the
/// charge, the read digest and the staged-proposal digest and count
/// (flyingrobots/echo#1290), and the record round-trips them.
#[test]
fn a_staged_then_failed_effect_is_terminal_and_publishes_nothing() {
    let (mut host, head, link, staged) = mixed_host();
    let link_bytes = invocation(&host, head, &link);
    let staged_bytes = invocation_of(&host, head, &staged, 16_384, &staged_input());
    let (charge, observation) = staged_oracle(&host, head, &staged);
    let before = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let link_submission = submit(&mut host, head, link_bytes);
    let staged_submission = submit(&mut host, head, staged_bytes);
    host.tick_once().expect("the Tick runs");

    let failed = effect_outcome(&host, &staged_submission);
    assert!(
        matches!(
            failed.arm(),
            EchoOperationEffectArmV1::EvaluationRefused(refusal)
                if refusal.stage() == crate::EchoOperationEffectEvaluationStageV1::Evaluation
                    && refusal.detail().contains("fx.SourceMissing")
        ),
        "the authored failure is terminal: {failed:?}"
    );
    assert_eq!(failed.charge().tariff(), TARIFF);
    assert_eq!(failed.charge().units(), charge, "the frame's charge");
    let EchoOperationEffectArmV1::EvaluationRefused(refusal) = failed.arm() else {
        unreachable!("matched above");
    };
    assert_eq!(
        refusal.observation(),
        Some(&observation),
        "the failure keeps its reads and its staged proposal"
    );
    assert_ne!(
        observation.staged_digest(),
        crate::edict_effects::staged_proposal_digest(&[]),
        "the staged write is in the evidence"
    );
    let kept = EchoOperationActionOutcomeV1::Effect(failed.clone());
    let record = crate::echo_operation::action_record::encode_outcome_record(
        [0x11; 32], [0x22; 32], &kept, None,
    )
    .expect("the failure's record writes");
    let (_, _, decoded, _) = crate::echo_operation::action_record::decode_outcome_record(&record)
        .expect("the failure's record reads");
    assert_eq!(decoded, kept, "the record keeps the observation");

    let committed = effect_outcome(&host, &link_submission);
    assert!(
        matches!(committed.arm(), EchoOperationEffectArmV1::Committed { .. }),
        "the peer commits: {committed:?}"
    );
    let after = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(
        after.worldline_tick().as_u64(),
        before.worldline_tick().as_u64() + 1,
        "the Tick commits"
    );
    let receipt = crate::ProvenanceStore::entry(
        host.provenance(),
        head.worldline_id,
        crate::WorldlineTick::ZERO,
    )
    .expect("the Tick is retained")
    .tick_receipt
    .expect("a scheduler Tick retains its receipt");
    let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) = failed.coordinate() else {
        panic!("the failure is decided in the committing Tick: {failed:?}");
    };
    assert_eq!(
        receipt.entries()[coordinate.member_index() as usize].disposition,
        crate::TickReceiptDisposition::Rejected(
            crate::TickReceiptRejection::ExecutableOperationObstruction
        ),
        "the failing member's entry is an obstruction"
    );

    let store = root_store(&host, head);
    assert!(
        store.edges_from(&STAGED_FROM).next().is_none(),
        "the staged edge is not published"
    );
    assert!(store.node(&MISSING).is_none());
    assert!(
        store
            .edges_from(&FROM)
            .any(|edge| edge.id == new_edge() && edge.to == TARGET),
        "the peer's link is published"
    );
}

mod attempt_payload;
mod compiler_link;
mod effect_sequence;
mod require_payload;
mod tag10_refusals;
mod wal_recovery;
mod wal_recovery_mixed;

/// The link package's admission policy with the scalar effect maximum `B`
/// (C022 rule 2) set to `maximum`, when given.
fn link_policy_with_maximum(maximum: Option<u64>) -> (EchoOperationAdmissionPolicy, Vec<u8>) {
    let (bytes, identity) = profiled_package_under(authority());
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
            MAX_RANGE_EDGES,
            NODE_TYPE,
            limits(),
        ));
    let policy = match maximum {
        Some(units) => policy.with_maximum_effect_units(units),
        None => policy,
    };
    (policy, bytes)
}

/// C022 rule 2: `U == B` installs and `U == B + 1` is refused at
/// installation, under its own `effect-program.*` code.
#[test]
fn an_effect_bound_above_the_policy_maximum_is_refused_at_installation() {
    let (mut host, _head) = bare_host(None);
    let (at, bytes) = link_policy_with_maximum(Some(BOUND));
    let admitted = host
        .admit_echo_operation_package(&at, bytes)
        .expect("U == B is admitted");
    host.install_admitted_echo_operation_package(admitted)
        .expect("U == B installs");

    let (below, bytes) = link_policy_with_maximum(Some(BOUND - 1));
    let error = host
        .admit_echo_operation_package(&below, bytes)
        .expect_err("U == B + 1 is refused");
    assert_eq!(
        error.kind(),
        crate::echo_operation::EchoOperationAdmissionErrorKind::ArtifactInvalid
    );
    let artifact = error.artifact().expect("an artifact refusal");
    assert_eq!(
        artifact.reason(),
        Some(crate::edict_effects::EffectProgramRefusal::BoundAboveMaximum)
    );
    assert_eq!(artifact.reason_code(), "effect-program.bound-above-maximum");
}

/// C022 rule 2: installation recomputes `U` from the certified program and
/// refuses a carried bound one unit off either way, under its own code,
/// before `B` is consulted (no policy maximum is set here).
#[test]
fn a_carried_bound_that_differs_from_the_recomputed_one_is_refused() {
    for units in [BOUND - 1, BOUND + 1] {
        let (host, _head) = bare_host(None);
        let (bytes, identity) = profiled_package_carrying(units);
        let policy =
            EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
                .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
                    MAX_RANGE_EDGES,
                    NODE_TYPE,
                    limits(),
                ));
        let error = host
            .admit_echo_operation_package(&policy, bytes)
            .expect_err(&format!("a carried U of {units} is refused"));
        let artifact = error.artifact().expect("an artifact refusal");
        assert_eq!(
            artifact.reason_code(),
            "effect-program.bound-mismatch",
            "carried U {units}"
        );
    }
}

/// A package whose carried `U` is both wrong and above `B` is refused as
/// `bound-mismatch`: `B` only ever judges a recomputed `U`.
#[test]
fn a_mismatch_is_reported_before_the_policy_maximum() {
    let (host, _head) = bare_host(None);
    let (bytes, identity) = profiled_package_carrying(BOUND + 1);
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
            MAX_RANGE_EDGES,
            NODE_TYPE,
            limits(),
        ))
        .with_maximum_effect_units(BOUND);
    let error = host
        .admit_echo_operation_package(&policy, bytes)
        .expect_err("refused");
    assert_eq!(
        error.artifact().expect("an artifact refusal").reason_code(),
        "effect-program.bound-mismatch"
    );
}

/// A policy without `B` keeps today's behaviour, and its identity is
/// unchanged by the new field's absence.
#[test]
fn a_policy_without_an_effect_maximum_installs_as_before() {
    let (mut host, _head) = bare_host(None);
    let (policy, bytes) = link_policy_with_maximum(None);
    assert_eq!(policy.maximum_effect_units(), None);
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("no B: admitted as before");
    host.install_admitted_echo_operation_package(admitted)
        .expect("installs");
    let (with_b, _) = link_policy_with_maximum(Some(BOUND));
    assert_ne!(policy.identity(), with_b.identity(), "B is in the identity");
    let (other_b, _) = link_policy_with_maximum(Some(BOUND + 1));
    assert_ne!(with_b.identity(), other_b.identity());
}

/// Recovery from the retained installation preserves `B`.
#[test]
fn recovery_of_a_retained_installation_preserves_the_effect_maximum() {
    let (mut host, _head) = bare_host(None);
    let (policy, bytes) = link_policy_with_maximum(Some(BOUND));
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("admitted");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installs");
    let retained =
        crate::echo_operation::retain_operation_installation(&installed).expect("retained");
    let recovered =
        crate::echo_operation::recover_operation_installation(&retained).expect("recovered");
    assert_eq!(
        recovered.admission_policy().maximum_effect_units(),
        Some(BOUND)
    );
    assert_eq!(recovered.admission_policy(), &policy);
}

/// flyingrobots/echo#1277: the compiler writes the C022 carriage on the
/// Target IR intent. The same package that also carries it on the Core
/// intent, every identity recomputed, is refused at preparation: the envelope
/// profile still matches the Target IR carriage, so the Core carriage is the
/// only defect.
#[test]
fn a_carriage_on_the_core_intent_is_refused_at_preparation() {
    let (bytes, identity) = profiled_package_carried_in("target_ir_artifact");
    crate::ExecutableOperationPackage::prepare(&bytes, identity)
        .expect("control: the Target IR carriage prepares");
    let (bytes, identity) = profiled_package_carried_in("both");
    let refusal = crate::ExecutableOperationPackage::prepare(&bytes, identity)
        .expect_err("a Core carriage is refused");
    assert!(
        format!("{refusal:?}") == "InvalidPackage",
        "unexpected refusal: {refusal:?}"
    );
}

/// flyingrobots/echo#1072: a coordinator error inside the attempt leaves the
/// host's admission staging and admitted-Action map as they were before the
/// pass, as the host's other error exits do. The next `tick_once` admits
/// and decides the same Action once.
#[test]
fn coordinator_error_restores_host_admission_state() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let submission = submit(&mut host, head, bytes);
    let ingress = host
        .runtime()
        .witnessed_submission(&submission)
        .expect("witnessed")
        .ingress_id;
    let admitted_before = host
        .admitted_echo_operation_actions
        .keys()
        .copied()
        .collect::<Vec<_>>();
    let pending_before = host.pending_echo_operation_actions.clone();
    assert!(admitted_before.is_empty());
    assert!(pending_before.contains(&submission));
    assert!(host
        .runtime
        .ticketed_runtime_ingress_for_target(head, ingress)
        .is_none());

    host.inject_echo_operation_action_tick_construction_failure_for_test();
    let error = host
        .tick_once()
        .expect_err("the injected failure is an error");
    assert!(
        matches!(
            &error,
            TrustedRuntimeHostError::Runtime(error)
                if matches!(
                    error.as_ref(),
                    RuntimeError::EchoOperationCommit(
                        EchoOperationCommitErrorV1::InjectedTickConstructionFailure
                    )
                )
        ),
        "unexpected error: {error:?}"
    );
    assert_eq!(
        host.admitted_echo_operation_actions
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        admitted_before,
        "the admitted-Action map is restored"
    );
    assert_eq!(host.pending_echo_operation_actions, pending_before);
    assert!(
        host.runtime
            .ticketed_runtime_ingress_for_target(head, ingress)
            .is_none(),
        "the admission staging is rolled back"
    );
    assert!(host.echo_operation_action_outcome_v1(&submission).is_none());

    // The coordinator quarantines the head on the error; the runtime owner
    // resolves the fault before the head runs again.
    let fault = host
        .runtime()
        .scheduler_fault_for_head(&head)
        .expect("the error faults the head")
        .fault_id;
    host.runtime
        .resolve_scheduler_fault(
            &crate::SchedulerFaultRecoveryAuthority::assume_runtime_owner(),
            fault,
            [7; 32],
        )
        .expect("the fault resolves");
    host.tick_once().expect("the next Tick runs");
    let result = effect_outcome(&host, &submission);
    assert!(
        matches!(result.arm(), EchoOperationEffectArmV1::Committed { .. }),
        "decided once and committed: {result:?}"
    );
    assert!(host.admitted_echo_operation_actions.is_empty());
    assert!(!host.pending_echo_operation_actions.contains(&submission));
    let commits = crate::ProvenanceStore::len(host.provenance(), head.worldline_id)
        .expect("the worldline is retained");
    assert_eq!(commits, 1, "exactly one commit for the Action");
}
