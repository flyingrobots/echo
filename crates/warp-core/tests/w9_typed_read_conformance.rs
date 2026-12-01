// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Early integration harness for Ambyte witness W9 (flyingrobots/echo#1056).
//!
//! W9: one compiler-produced typed read runs through the reference oracle and
//! through Echo's production tick, and the whole observation and
//! `C_oracle = C_Echo = C_specified <= U_compiler <= B` agree.
//!
//! This file is written before its prerequisites merge, as the owner allowed
//! on 2026-11-30 (flyingrobots/echo#1056 and #1048). It drives only the public
//! path a trusted host uses: package admission and installation, the Action
//! envelope, durable submission, `tick_once`, the Action outcome and WAL
//! recovery. Where a public entry point does not exist yet the case stops
//! there and names the missing step; it never calls an internal helper
//! instead.
//!
//! Every conformance case is ignored with the issue that blocks it. One test
//! is not ignored: `w9_frontier_every_case_stops_at_the_action_envelope`
//! asserts the exact boundary where every case stops today. When a
//! prerequisite lands it fails, and must be advanced to the new boundary.
//! An early stop of this kind shows incomplete integration; it is not the
//! behavioural RED the final test records (flyingrobots/echo#1056).
//!
//! The oracle side is not here: Echo has no dependency on `ambyte-oracle`.
//! flyingrobots/echo#1056 places the final comparison in a package outside
//! the workspace that depends on both. The expected values below are derived
//! from the published tariff `ambyte-tariff/2` and the rulings, never from
//! running code.
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::fmt;

use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as Value,
};
use sha2::{Digest, Sha256};
use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_anchored_node_application_basis_v1,
    echo_operation_package_id_v1, make_head_id, make_node_id, make_type_id, make_warp_id,
    AtomPayload, AttachmentValue, EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy,
    EchoOperationArtifactErrorKindV1, EchoOperationBoundedReadCeilingsV1,
    EchoOperationBoundedReadHostPolicyV1, EchoOperationBudgetV1, EchoOperationInvocation,
    EngineBuilder, GraphStore, InboxPolicy, IngressTarget, InstalledEchoOperation, NodeKey,
    NodeRecord, PlaybackMode, SchedulerKind, TrustedRuntimeHost, WorldlineId, WorldlineRuntime,
    WorldlineState, WriterHead, WriterHeadKey,
};

// ---------------------------------------------------------------------------
// The retained compiler-produced package (G0).
// ---------------------------------------------------------------------------

/// The retained package; flyingrobots/echo#1052 replaces it with a package
/// that carries `U`. Provenance: the fixture's `MANIFEST.json`.
const PACKAGE_HEX: &str =
    include_str!("fixtures/ambyte-node-atom-read/executable-operation-package.hex");

/// `MANIFEST.json`, `/package/sha256`.
const PACKAGE_SHA256: &str = "afd931700018312d6c0d1e249871313d2c21c0ece1ae41d1f17f2be7af9e5284";

/// The package's `operation_coordinate`.
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";

/// The package's `target_profile_identity` (C006 rule 5).
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

// ---------------------------------------------------------------------------
// Expected numbers, from `ambyte-tariff/2` (Ambyte
// `docs/design/ambyte-tariff-2-decision.md`, Table 1) and the owner's ruling
// on flyingrobots/echo#1056. Nothing here was produced by the code under test.
// ---------------------------------------------------------------------------

/// Tariff: a typed atom read costs `5 + n` for `n` bytes delivered.
const READ_LOOKUP: u64 = 5;
/// Tariff: the per-byte coefficient of a typed atom read.
const READ_PER_BYTE: u64 = 1;
/// Tariff: one comparison (`local.0 == expected`, manifest site 2).
const COMPARISON: u64 = 2;
/// Tariff: one guard (manifest site 3).
const GUARD: u64 = 1;
/// `M`: the read binding's declared maximum, `jedit.text@1.FactBytes`
/// (manifest `/declared_ceilings/read_max_bytes`).
const M: u64 = 1_048_576;

/// `U_compiler = (5 + M) + 2 + 1` (ruling on flyingrobots/echo#1056).
const U_COMPILER: u64 = (READ_LOOKUP + READ_PER_BYTE * M) + COMPARISON + GUARD;
const _: () = assert!(U_COMPILER == 1_048_584);

/// The five-byte success: `(5 + 5) + 2 + 1`.
const C_FIVE_BYTES: u64 = (READ_LOOKUP + READ_PER_BYTE * 5) + COMPARISON + GUARD;
const _: () = assert!(C_FIVE_BYTES == 13);

/// The empty success: `(5 + 0) + 2 + 1`.
const C_EMPTY: u64 = READ_LOOKUP + COMPARISON + GUARD;
const _: () = assert!(C_EMPTY == 8);

/// A read failure: the attempt delivers nothing and costs 5; the comparison
/// and the guard do not run.
const C_READ_FAILURE: u64 = READ_LOOKUP;
const _: () = assert!(C_READ_FAILURE == 5);

/// A capability violation charges nothing and records no reads
/// (flyingrobots/echo#1056, acceptance).
const C_CAPABILITY_VIOLATION: u64 = 0;

/// The authority profile of the retained package.
const AUTHORITY_PROFILE: &str = "echo.operation.authority.explicit-read-view/v1";

/// The atom type the package reads.
const DOCUMENT: &str = "document";

// ---------------------------------------------------------------------------
// The public path and where it stops.
// ---------------------------------------------------------------------------

/// A stage of the public path, in the order a trusted host runs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// `TrustedRuntimeHost::admit_echo_operation_package`.
    PackageAdmission,
    /// `TrustedRuntimeHost::install_admitted_echo_operation_package`.
    Installation,
    /// `echo_operation_action_envelope_v1`: the client wraps the invocation.
    ActionEnvelope,
    /// `TrustedRuntimeApp::submit_intent_with_runtime_wal_ack`.
    Submission,
    /// `TrustedRuntimeHost::tick_once`.
    Tick,
    /// `TrustedRuntimeHost::echo_operation_action_outcome_v1`.
    Outcome,
    /// The Ambyte observation of the read: outcome, proposal, reads, charge,
    /// its encoding and SHA-256 digest.
    Observation,
}

/// Why the path stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Refusal {
    /// A typed artifact refusal.
    Artifact(EchoOperationArtifactErrorKindV1),
    /// A refusal Echo reports only as text today.
    Text(String),
    /// No public entry point exists for the next step.
    NoPublicEntryPoint(&'static str),
}

/// The furthest public boundary a case reached.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stop {
    stage: Stage,
    refusal: Refusal,
}

impl fmt::Display for Stop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "stopped at {:?}: {:?}", self.stage, self.refusal)
    }
}

fn stop(stage: Stage, refusal: Refusal) -> Stop {
    Stop { stage, refusal }
}

/// What the node in the store holds.
#[derive(Clone, Debug)]
enum Stored {
    /// A `document` atom with these bytes.
    Document(Vec<u8>),
    /// An atom of another type.
    OtherAtom(Vec<u8>),
    /// A non-atom attachment.
    NonAtom,
    /// No node at the address.
    Absent,
}

/// One case's inputs.
#[derive(Clone, Debug)]
struct Case {
    stored: Stored,
    /// The input's `expected` field.
    expected: Vec<u8>,
    /// `B`, the invocation's `semantic_budget`.
    budget: u64,
    /// Whether the invocation's grant carries the read capability.
    capability: bool,
}

impl Case {
    fn reads(stored: Stored, expected: &[u8]) -> Self {
        Self {
            stored,
            expected: expected.to_vec(),
            budget: U_COMPILER,
            capability: true,
        }
    }
}

/// A host on one worldline whose store holds `stored` at node `target`.
struct Fixture {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    target: NodeKey,
}

impl Fixture {
    fn new(stored: &Stored) -> Self {
        let warp_id = make_warp_id("w9-typed-read");
        let root = make_node_id("w9-root");
        let target = NodeKey {
            warp_id,
            local_id: make_node_id("w9-target"),
        };
        let mut store = GraphStore::new(warp_id);
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("w9-root"),
            },
        );
        let attachment = match stored {
            Stored::Document(bytes) => Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id(DOCUMENT),
                bytes.clone().into(),
            ))),
            Stored::OtherAtom(bytes) => Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id("other"),
                bytes.clone().into(),
            ))),
            Stored::NonAtom => Some(AttachmentValue::Descend(warp_id)),
            Stored::Absent => None,
        };
        if !matches!(stored, Stored::Absent) {
            store.insert_node(
                target.local_id,
                NodeRecord {
                    ty: make_type_id("node"),
                },
            );
            store.set_node_attachment(target.local_id, attachment);
        }
        let worldline_id = WorldlineId::from_bytes([9; 32]);
        let head = WriterHeadKey {
            worldline_id,
            head_id: make_head_id("w9-head"),
        };
        let mut runtime = WorldlineRuntime::new();
        runtime
            .register_worldline(
                worldline_id,
                WorldlineState::from_root_store(store, root).expect("root state"),
            )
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
        let mut engine_store = GraphStore::default();
        engine_store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("w9-engine-root"),
            },
        );
        let engine = EngineBuilder::new(engine_store, root)
            .scheduler(SchedulerKind::Radix)
            .workers(1)
            .build();
        let mut host = TrustedRuntimeHost::new(runtime, engine).expect("host");
        // flyingrobots/echo#1056 acceptance: Echo runs with a WAL.
        host.enable_in_memory_runtime_wal().expect("in-memory WAL");
        Self { host, head, target }
    }
}

fn unhex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        use fmt::Write as _;
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

fn package_bytes() -> Vec<u8> {
    let bytes = unhex(PACKAGE_HEX);
    assert_eq!(
        hex(&Sha256::digest(&bytes)),
        PACKAGE_SHA256,
        "pinned package"
    );
    bytes
}

/// BLAKE3 over `echo:operation-profile:v1\0`, the label length as 8
/// little-endian bytes, and the label (C006, Table 29 caption).
fn profile_digest(label: &str) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:operation-profile:v1\0");
    hasher.update(&(label.len() as u64).to_le_bytes());
    hasher.update(label.as_bytes());
    *hasher.finalize().as_bytes()
}

fn admission_policy(bytes: &[u8]) -> EchoOperationAdmissionPolicy {
    let open =
        EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    let target: [u8; 32] = unhex(FIXTURE_TARGET).try_into().unwrap();
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        COORDINATE,
        profile_digest(AUTHORITY_PROFILE),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new([target], open).expect("one target"),
    )
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (text(key), value))
            .collect(),
    )
}

fn field(value: &Value, key: &str) -> Value {
    let Value::Map(entries) = value else {
        panic!("expected a map around {key}");
    };
    entries
        .iter()
        .find_map(|(name, value)| (name == &text(key)).then(|| value.clone()))
        .unwrap_or_else(|| panic!("missing field {key}"))
}

/// The ten-field invocation of ruling C006. Echo has no public constructor
/// for the kind yet (flyingrobots/echo#1074), so the client encodes it. The
/// `evaluation_basis` and `delegated_budget` values are taken from a public
/// encoding Echo already produces for the same head; the bounded read's own
/// application basis is owned by flyingrobots/echo#1074.
fn invocation_bytes(fixture: &Fixture, installed: &InstalledEchoOperation, case: &Case) -> Vec<u8> {
    let current = match &case.stored {
        Stored::Document(bytes) | Stored::OtherAtom(bytes) => bytes.clone(),
        Stored::NonAtom | Stored::Absent => Vec::new(),
    };
    let basis = fixture
        .host
        .echo_operation_evaluation_basis_v1(
            fixture.head,
            echo_operation_anchored_node_application_basis_v1(
                fixture.target,
                make_type_id(DOCUMENT),
                &current,
            ),
        )
        .expect("Echo resolves the current parent basis");
    let carrier = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        basis,
        profile_digest("w9-grant"),
        installed.budget_ceiling(),
        fixture.target,
        [0; 32],
        Vec::new(),
    )
    .to_canonical_bytes()
    .expect("public encoding");
    let carrier = decode_canonical_cbor_v1(&carrier).unwrap();
    let address = record([
        ("warpId", Value::Bytes(fixture.target.warp_id.0.to_vec())),
        ("nodeId", Value::Bytes(fixture.target.local_id.0.to_vec())),
        ("typeId", Value::Bytes(make_type_id(DOCUMENT).0.to_vec())),
    ]);
    let input = encode_canonical_cbor_v1(&record([
        ("address", address),
        ("expected", Value::Bytes(case.expected.clone())),
    ]))
    .unwrap();
    let grant = if case.capability {
        "w9-grant"
    } else {
        "w9-grant-without-read"
    };
    encode_canonical_cbor_v1(&record([
        ("schema", text("echo.operation-invocation/v1")),
        ("kind", text("compiler-produced-bounded-read/v1")),
        (
            "authority_grant_identity",
            Value::Bytes(profile_digest(grant).to_vec()),
        ),
        ("delegated_budget", field(&carrier, "delegated_budget")),
        ("evaluation_basis", field(&carrier, "evaluation_basis")),
        ("operation_coordinate", text(COORDINATE)),
        (
            "package_id",
            Value::Bytes(installed.package_id().as_hash().to_vec()),
        ),
        ("application_input_bytes", Value::Bytes(input)),
        ("semantic_budget", Value::Integer(case.budget.into())),
        (
            "read_aperture",
            Value::Array(vec![record([
                ("node_id", Value::Bytes(fixture.target.local_id.0.to_vec())),
                ("warp_id", Value::Bytes(fixture.target.warp_id.0.to_vec())),
            ])]),
        ),
    ]))
    .unwrap()
}

/// What the public path returned once every stage ran.
struct Reached {
    fixture: Fixture,
    outcome: EchoOperationActionOutcomeV1,
}

/// Runs `case` through the public path and returns where it stopped.
fn drive(case: &Case) -> Result<Reached, Stop> {
    let mut fixture = Fixture::new(&case.stored);
    let bytes = package_bytes();
    let admitted = fixture
        .host
        .admit_echo_operation_package(&admission_policy(&bytes), bytes)
        .map_err(|error| {
            stop(
                Stage::PackageAdmission,
                error.artifact().map_or_else(
                    || Refusal::Text(format!("{:?}", error.kind())),
                    |artifact| Refusal::Artifact(artifact.kind()),
                ),
            )
        })?;
    let installed = fixture
        .host
        .install_admitted_echo_operation_package(admitted)
        .map_err(|error| stop(Stage::Installation, Refusal::Text(error.to_string())))?;
    let invocation = invocation_bytes(&fixture, &installed, case);
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: fixture.head },
        invocation,
    )
    .map_err(|error| stop(Stage::ActionEnvelope, Refusal::Artifact(error.kind())))?;
    let submission = fixture
        .host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .map_err(|error| stop(Stage::Submission, Refusal::Text(error.to_string())))?
        .submission_id;
    fixture
        .host
        .tick_once()
        .map_err(|error| stop(Stage::Tick, Refusal::Text(error.to_string())))?;
    let outcome = fixture
        .host
        .echo_operation_action_outcome_v1(&submission)
        .cloned()
        .ok_or_else(|| stop(Stage::Outcome, Refusal::Text("no outcome recorded".into())))?;
    Ok(Reached { fixture, outcome })
}

/// The whole observation W9 compares, as the specification defines it.
#[derive(Debug)]
struct ExpectedObservation {
    /// `value` with the bytes read, or the failure code.
    outcome: &'static str,
    /// A read-only operation proposes nothing.
    proposal_is_empty: bool,
    /// The dependency recorded in the reads, kept on failure too.
    reads: &'static str,
    /// `C_specified`, from the tariff.
    charge: u64,
}

/// Runs `case` and checks the whole observation. Each step that has no
/// public entry point yet stops with the issue that owns it.
fn assert_observation(case: &Case, expected: &ExpectedObservation) {
    assert!(expected.charge <= U_COMPILER, "C_specified <= U_compiler");
    assert!(U_COMPILER <= case.budget, "U_compiler <= B");
    let reached = drive(case).unwrap_or_else(|stopped| panic!("{stopped}"));
    // A committed read-only Action (flyingrobots/echo#1047, #1102) or a
    // terminal language failure (flyingrobots/echo#1065).
    assert!(
        matches!(
            reached.outcome,
            EchoOperationActionOutcomeV1::Committed(_)
                | EchoOperationActionOutcomeV1::Obstructed(_)
        ),
        "unexpected outcome {:?} for {expected:?}",
        reached.outcome
    );
    // The observation (outcome, proposal, reads, charge), its encoding and
    // SHA-256 digest have no public accessor: flyingrobots/echo#1054 owns
    // them, flyingrobots/echo#1053 the charge. The final comparison with
    // the oracle lives in the out-of-workspace package of
    // flyingrobots/echo#1056.
    panic!(
        "{}; expected outcome {}, empty proposal {}, reads {}, charge {}",
        stop(
            Stage::Observation,
            Refusal::NoPublicEntryPoint(
                "flyingrobots/echo#1054: no public Ambyte observation for a bounded read"
            ),
        ),
        expected.outcome,
        expected.proposal_is_empty,
        expected.reads,
        expected.charge
    );
}

// ---------------------------------------------------------------------------
// The frontier: the one test that runs today.
// ---------------------------------------------------------------------------

fn every_case() -> Vec<(&'static str, Case)> {
    vec![
        (
            "five bytes",
            Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha"),
        ),
        (
            "empty value",
            Case::reads(Stored::Document(Vec::new()), b""),
        ),
        ("missing", Case::reads(Stored::Absent, b"alpha")),
        (
            "atom of another type",
            Case::reads(Stored::OtherAtom(b"alpha".to_vec()), b"alpha"),
        ),
        (
            "non-atom attachment",
            Case::reads(Stored::NonAtom, b"alpha"),
        ),
        (
            "too large",
            Case::reads(Stored::Document(vec![b'a'; 1_048_577]), b"alpha"),
        ),
        (
            "B = U - 1",
            Case {
                budget: U_COMPILER - 1,
                ..Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha")
            },
        ),
        (
            "no capability",
            Case {
                capability: false,
                ..Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha")
            },
        ),
    ]
}

/// The furthest public boundary every case reaches at this revision: the
/// package admits and installs, and the client cannot wrap a bounded-read
/// invocation, because the invocation decoder knows no
/// `compiler-produced-bounded-read/v1` kind
/// (`echo_operation.rs`, `EchoOperationInvocation::from_canonical_bytes`).
/// flyingrobots/echo#1074 owns the next step. When this test fails, advance
/// it to the new boundary and re-read the frontier table.
#[test]
fn w9_frontier_every_case_stops_at_the_action_envelope() {
    let cases = every_case();
    for (name, case) in &cases {
        let stopped = drive(case)
            .err()
            .unwrap_or_else(|| panic!("{name} ran past the frontier"));
        assert_eq!(
            stopped,
            stop(
                Stage::ActionEnvelope,
                Refusal::Artifact(EchoOperationArtifactErrorKindV1::InvalidStructure)
            ),
            "{name}"
        );
    }
    assert_eq!(cases.len(), 8, "every driven case was checked");
}

// ---------------------------------------------------------------------------
// The conformance cases. Each states its final assertion.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "flyingrobots/echo#1074, #1046, #1047, #1053, #1054: no bounded-read invocation decoding, tick evaluation, commit or observation"]
fn w9_typed_read_conformance_five_bytes_commits_with_charge_13() {
    assert_observation(
        &Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha"),
        &ExpectedObservation {
            outcome: "value alpha",
            proposal_is_empty: true,
            reads: "atom(w, n, document)",
            charge: C_FIVE_BYTES,
        },
    );
}

#[test]
#[ignore = "flyingrobots/echo#1074, #1046, #1047, #1053, #1054: no bounded-read invocation decoding, tick evaluation, commit or observation"]
fn w9_typed_read_conformance_empty_value_commits_with_charge_8() {
    assert_observation(
        &Case::reads(Stored::Document(Vec::new()), b""),
        &ExpectedObservation {
            outcome: "value (empty)",
            proposal_is_empty: true,
            reads: "atom(w, n, document)",
            charge: C_EMPTY,
        },
    );
}

#[test]
#[ignore = "flyingrobots/echo#1074, #1046, #1065, #1053, #1054: no bounded-read invocation decoding, evaluation, non-commit record or observation"]
fn w9_typed_read_conformance_missing_atom_fails_with_charge_5_and_keeps_its_read() {
    assert_observation(
        &Case::reads(Stored::Absent, b"alpha"),
        &ExpectedObservation {
            outcome: "failure missing at site 1",
            proposal_is_empty: true,
            reads: "atom_absent(w, n, document)",
            charge: C_READ_FAILURE,
        },
    );
}

#[test]
#[ignore = "flyingrobots/echo#1074, #1046, #1065, #1053, #1054: no bounded-read invocation decoding, evaluation, non-commit record or observation"]
fn w9_typed_read_conformance_atom_of_another_type_is_wrong_type() {
    assert_observation(
        &Case::reads(Stored::OtherAtom(b"alpha".to_vec()), b"alpha"),
        &ExpectedObservation {
            outcome: "failure wrong_type at site 1",
            proposal_is_empty: true,
            reads: "atom(w, n, document) dependency kept",
            charge: C_READ_FAILURE,
        },
    );
}

#[test]
#[ignore = "flyingrobots/echo#1074, #1046, #1065, #1053, #1054: no bounded-read invocation decoding, evaluation, non-commit record or observation"]
fn w9_typed_read_conformance_non_atom_attachment_is_wrong_type() {
    assert_observation(
        &Case::reads(Stored::NonAtom, b"alpha"),
        &ExpectedObservation {
            outcome: "failure wrong_type at site 1",
            proposal_is_empty: true,
            reads: "atom(w, n, document) dependency kept",
            charge: C_READ_FAILURE,
        },
    );
}

#[test]
#[ignore = "flyingrobots/echo#1074, #1046, #1065, #1053, #1054: no bounded-read invocation decoding, evaluation, non-commit record or observation"]
fn w9_typed_read_conformance_atom_above_m_is_too_large() {
    assert_observation(
        &Case::reads(Stored::Document(vec![b'a'; 1_048_577]), b"alpha"),
        &ExpectedObservation {
            outcome: "failure too_large at site 1",
            proposal_is_empty: true,
            reads: "atom(w, n, document) dependency kept",
            charge: C_READ_FAILURE,
        },
    );
}

/// Goal condition 5: Echo admits at `B = U_compiler`.
#[test]
#[ignore = "flyingrobots/echo#1074, #1055: no bounded-read invocation decoding or U admission"]
fn w9_typed_read_conformance_admits_at_b_equal_u() {
    let case = Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha");
    assert_eq!(case.budget, U_COMPILER);
    let reached = drive(&case).unwrap_or_else(|stopped| panic!("{stopped}"));
    assert!(matches!(
        reached.outcome,
        EchoOperationActionOutcomeV1::Committed(_)
    ));
}

/// Goal condition 5: Echo refuses at `B = U_compiler - 1`, terminally, with a
/// WAL (flyingrobots/echo#1056 acceptance). Lowering the caller's budget is
/// a different negative from falsifying the package's `U` (below).
#[test]
#[ignore = "flyingrobots/echo#1074, #1055: no bounded-read invocation decoding or U admission refusal"]
fn w9_typed_read_conformance_refuses_at_b_equal_u_minus_one() {
    let case = Case {
        budget: U_COMPILER - 1,
        ..Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha")
    };
    let stopped = drive(&case)
        .err()
        .expect("B = U - 1 is refused at admission");
    // Ruling C007: `OperationalRequirementExceeded`, no evaluation, no
    // observation. The variant does not exist yet (flyingrobots/echo#1055).
    assert_eq!(stopped.stage, Stage::Submission, "{stopped}");
}

/// Goal condition 4 and flyingrobots/echo#1085: an artificially low `U` is a
/// violation, shown by the labelled mutation run. The mutation removes the
/// guard event from the shared bound calculation of the compiler and Echo:
/// `U' = (5 + M) + 2 = 1,048,583`. A successful `n = M` read then charges
/// `(5 + M) + 2 + 1 = 1,048,584 > U'`, which must be a violation reporting
/// the completed charge and the admitted `U'`, with no reads and no
/// proposal (specification section 4.3). This is mutation evidence, kept
/// apart from the conformance run; never commit the mutation.
#[test]
#[ignore = "flyingrobots/echo#1085 labelled mutation run: needs the U-carrying package (#1052), U enforcement (#1055) and the mutated build; run by hand, never in CI"]
fn w9_mutation_artificially_low_u_is_a_violation() {
    const U_MUTATED: u64 = (READ_LOOKUP + READ_PER_BYTE * M) + COMPARISON;
    const C_AT_M: u64 = (READ_LOOKUP + READ_PER_BYTE * M) + COMPARISON + GUARD;
    const _: () = assert!(U_MUTATED == 1_048_583 && C_AT_M == 1_048_584 && C_AT_M > U_MUTATED);
    panic!(
        "{}",
        stop(
            Stage::PackageAdmission,
            Refusal::NoPublicEntryPoint(
                "flyingrobots/echo#1052: no package carries U; the mutated package cannot be built"
            ),
        )
    );
}

/// Goal condition 4: a read without the capability is the violation
/// `CapabilityNotGranted`, charge 0, no reads, settled `RefusedViolation`,
/// under an authorized aperture.
#[test]
#[ignore = "flyingrobots/echo#1074, #1077 grant installation, #1046, #1054: no bounded-read invocation, grant or violation outcome"]
fn w9_typed_read_conformance_read_without_capability_is_a_violation() {
    let case = Case {
        capability: false,
        ..Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha")
    };
    assert_eq!(C_CAPABILITY_VIOLATION, 0);
    let reached = drive(&case).unwrap_or_else(|stopped| panic!("{stopped}"));
    panic!(
        "outcome {:?}: Echo has no `RefusedViolation` or `CapabilityNotGranted` (flyingrobots/echo#1054, #1065)",
        reached.outcome
    );
}

/// Goal condition 4, the narrower v0 form the owner accepted on
/// flyingrobots/echo#1056: a read against a stale basis is refused before
/// it is evaluated, and a fresh peer in the same tick still commits.
#[test]
#[ignore = "flyingrobots/echo#1074, #1047: no bounded-read invocation or stale refusal through the tick"]
fn w9_typed_read_conformance_stale_read_is_refused_and_fresh_peer_commits() {
    let reached = drive(&Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha"))
        .unwrap_or_else(|stopped| panic!("{stopped}"));
    panic!(
        "outcome {:?}: a second submission on the old parent must be `RefusedStale` with no observation, \
         and a fresh peer in the same tick must commit (flyingrobots/echo#1047)",
        reached.outcome
    );
}

/// The commit and durability facts of flyingrobots/echo#1047 and #1048: one
/// read committed; the state root unchanged; a new commit identity naming
/// the previous one as parent; the frontier one tick higher; the tick
/// receipt bound into the commit identity; recovery reproduces the receipt.
#[test]
#[ignore = "flyingrobots/echo#1047, #1048: no bounded-read commit, receipt or replay"]
fn w9_typed_read_conformance_commit_is_durable_and_recovers() {
    let reached = drive(&Case::reads(Stored::Document(b"alpha".to_vec()), b"alpha"))
        .unwrap_or_else(|stopped| panic!("{stopped}"));
    let EchoOperationActionOutcomeV1::Committed(receipt) = &reached.outcome else {
        panic!("the read must commit: {:?}", reached.outcome);
    };
    assert_eq!(
        receipt.state_root_before(),
        receipt.state_root_after(),
        "a read-only commit leaves the state root unchanged"
    );
    assert_eq!(
        receipt.worldline_tick_after().as_u64(),
        1,
        "frontier increment"
    );
    let recovery = reached
        .fixture
        .host
        .runtime_wal()
        .expect("WAL")
        .recover_read_only()
        .expect("recovery");
    assert!(
        recovery.recomputed_indexes_root().expect("indexes")
            == recovery.certificate.recovered_indexes_root,
        "recovered identity"
    );
}
