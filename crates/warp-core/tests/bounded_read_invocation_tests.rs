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
    echo_operation_action_envelope_v1, echo_operation_read_aperture_digest_v1, make_head_id,
    make_node_id, make_type_id, make_warp_id, EchoBoundedReadAdmissionPairMismatchV1,
    EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1,
    EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationArtifactErrorKindV1, EchoOperationBoundedReadCeilingsV1,
    EchoOperationBoundedReadHostPolicyV1, EchoOperationBudgetV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy,
    EchoOperationOperationalRequirementReasonV1, EchoOperationReadApertureV1, EffectPackageHost,
    EngineBuilder, ExecutableOperationPackage, GraphStore, InboxPolicy, IngressTarget, NodeId,
    NodeKey, NodeRecord, PlaybackMode, SchedulerKind, TrustedRuntimeHost, WarpId, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey, MAX_READ_APERTURE_ENTRIES,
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
    "37030e1a8acd5223af894b3ae238e48c916bfd098914a61ae22c43ecff5cd400",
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

/// The package-admission policy pinning `package_id`, under host ceilings
/// `host`.
fn package_policy_for(
    package_id: [u8; 32],
    host: EchoOperationBoundedReadCeilingsV1,
) -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(
        package_id,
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

/// The worldline of the test host's one writer head (`W` of C009, "Worked
/// example").
fn host_worldline() -> WorldlineId {
    WorldlineId::from_bytes(*blake3::hash(b"bounded-read-worldline").as_bytes())
}

/// The grant the shared host installs: `ReadAtoms` and the whole of `W`
/// (C009 Table 61, grant A′), so tests of the earlier checks never stop at
/// the aperture.
fn fixture_grant() -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: host_worldline(),
        }],
    )
    .expect("a lawful grant")
}

/// The invocation policy for `grant_identity`, with the golden's authority
/// profile and an open maximum.
fn policy_for_grant(grant_identity: [u8; 32]) -> EchoOperationInvocationAdmissionPolicy {
    EchoOperationInvocationAdmissionPolicy::new(
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        grant_identity,
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
}

/// `invocation` naming `grant_identity` as its `authority_grant_identity`.
fn naming_grant(invocation: &[u8], grant_identity: [u8; 32]) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(invocation).unwrap();
    set(
        &mut value,
        "authority_grant_identity",
        Value::Bytes(grant_identity.to_vec()),
    );
    encode_canonical_cbor_v1(&value).unwrap()
}

/// A runtime-owner host with one writer head, the retained package
/// installed under host ceilings `host`, and [`fixture_grant`] installed
/// with its policy through the paired installer (C009).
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
    runtime_host_seeded(host, wal, None)
}

/// As `runtime_host_with`, with `root_alpha` as the root node's alpha
/// attachment.
fn runtime_host_seeded(
    host: EchoOperationBoundedReadCeilingsV1,
    wal: Wal,
    root_alpha: Option<warp_core::AttachmentValue>,
) -> (TrustedRuntimeHost, WriterHeadKey) {
    runtime_host_installing(fixture_bytes(), host, wal, root_alpha)
}

/// A runtime-owner host with one writer head and `package` installed under
/// host ceilings `host`.
fn runtime_host_installing(
    package: Vec<u8>,
    host: EchoOperationBoundedReadCeilingsV1,
    wal: Wal,
    root_alpha: Option<warp_core::AttachmentValue>,
) -> (TrustedRuntimeHost, WriterHeadKey) {
    let worldline_id = WorldlineId::from_bytes(*blake3::hash(b"bounded-read-worldline").as_bytes());
    let head_key = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("bounded-read-writer"),
    };
    let owner = runtime_host_installing_on(package, host, wal, root_alpha, &[head_key]);
    (owner, head_key)
}

/// As [`runtime_host_installing`], with one worldline and writer head per
/// key of `heads`, each worldline holding the same root and `root_alpha`.
fn runtime_host_installing_on(
    package: Vec<u8>,
    host: EchoOperationBoundedReadCeilingsV1,
    wal: Wal,
    root_alpha: Option<warp_core::AttachmentValue>,
    heads: &[WriterHeadKey],
) -> TrustedRuntimeHost {
    let warp_id = make_warp_id("bounded-read-invocation");
    let root_id = make_node_id("bounded-read-invocation-root");
    let mut store = GraphStore::new(warp_id);
    store.insert_node(
        root_id,
        NodeRecord {
            ty: make_type_id("bounded-read-invocation-node"),
        },
    );
    store.set_node_attachment(root_id, root_alpha);
    let mut runtime = WorldlineRuntime::new();
    for head_key in heads {
        runtime
            .register_worldline(
                head_key.worldline_id,
                WorldlineState::from_root_store(store.clone(), root_id).expect("one lawful root"),
            )
            .expect("the worldline registers");
        runtime
            .register_writer_head(WriterHead::with_routing(
                *head_key,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .expect("the writer registers");
    }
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
        .admit_echo_operation_package(
            &package_policy_for(domain_hash(b"echo:operation-package:v1\0", &package), host),
            package,
        )
        .expect("the package is admitted");
    owner
        .install_admitted_echo_operation_package(admitted)
        .expect("the retained package installs");
    let grant = fixture_grant();
    owner
        .install_bounded_read_admission_v1(policy_for_grant(grant.identity()), grant)
        .expect("the policy names the grant");
    owner
}

/// Submits `invocation` as an Action and runs one admission pass. Returns
/// the typed admission refusal, if any.
fn submit_as_action(
    host: EchoOperationBoundedReadCeilingsV1,
    invocation: Vec<u8>,
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    submit_installed(runtime_host(host), invocation)
}

/// Submits `invocation`, rebound to name the installed [`fixture_grant`]
/// (C009, "Constructing a grant", step 3), as an Action to an installed host
/// and runs one admission pass. Returns the typed admission refusal, if any.
fn submit_installed(
    (mut owner, head_key): (TrustedRuntimeHost, WriterHeadKey),
    invocation: Vec<u8>,
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    let invocation = naming_grant(&invocation, fixture_grant().identity());
    let submission_id = submit_only(&mut owner, head_key, invocation);
    tick_admission(&mut owner, submission_id)
}

/// Submits `invocation` unchanged as an Action and returns its submission id.
fn submit_only(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    invocation: Vec<u8>,
) -> [u8; 32] {
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head_key }, invocation)
            .expect("public invocation decoding accepts the invocation");
    owner
        .app()
        .submit_intent(envelope)
        .expect("the Action is submitted")
        .submission_id
}

/// Runs one admission pass, asserts nothing executed or settled, and
/// returns `submission_id`'s typed admission refusal, if any.
fn tick_admission(
    owner: &mut TrustedRuntimeHost,
    submission_id: [u8; 32],
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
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

fn aperture_key(warp: u8, node: u8) -> NodeKey {
    NodeKey {
        warp_id: WarpId([warp; 32]),
        local_id: NodeId([node; 32]),
    }
}

/// The package declares 1,048,576 steps; a host ceiling of 100 lowers the
/// installed effective budget to `{100, read_bytes, 0}` (C006 rule 6).
const LOWERED_HOST: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(100, u64::MAX, u64::MAX, u64::MAX, u64::MAX);

fn with_steps(steps: u64) -> Vec<u8> {
    mutated(|value| {
        *field_mut(field_mut(value, "delegated_budget"), "steps") = Value::Integer(steps.into());
    })
}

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

#[path = "bounded_read_invocation/decoding.rs"]
mod decoding;

#[path = "bounded_read_invocation/grant_decoding.rs"]
mod grant_decoding;

#[path = "bounded_read_invocation/grant_admission.rs"]
mod grant_admission;

#[path = "bounded_read_invocation/operational_admission.rs"]
mod operational_admission;

#[path = "bounded_read_invocation/refusing_paths.rs"]
mod refusing_paths;

#[path = "bounded_read_invocation/tick.rs"]
mod tick;

#[cfg(feature = "host_test")]
#[path = "bounded_read_invocation/attempt_record.rs"]
mod attempt_record;

#[path = "bounded_read_invocation/size_characterization.rs"]
mod size_characterization;

#[path = "bounded_read_invocation/semantic_admission.rs"]
mod semantic_admission;
