// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ambyte witness W9 (flyingrobots/echo#1056): one compiler-produced typed read
//! runs through the reference oracle and through Echo's production tick, and
//! the whole observation, its SHA-256 digest and
//! `C_oracle = C_Echo = C_specified <= U_compiler <= B` agree.
//!
//! Written before its prerequisites merge, as the owner allowed on 2026-11-30.
//! Every part asserts the FINAL behaviour. A part that cannot finish yet stops
//! at a named frontier: the first runtime step that refuses, or has no public
//! entry point, returns a [`Stop`] with the exact error. [`FRONTIERS`] records
//! where each part stops today. A part's test passes only if the part finishes
//! for real, or stops exactly at its recorded frontier with exactly the
//! recorded error; moving past the frontier fails the test until the frontier
//! is removed and the part is advanced. The top-level
//! `w9_typed_read_conformance` passes only when no part stops.
//!
//! Inputs are formed once: the package bytes (both runtimes), one [`Input`]
//! per case (Echo's invocation bytes and the oracle's arguments) and one
//! [`Stored`] state (Echo's graph and the oracle's basis). No oracle plan is
//! written by hand: the oracle's own package translator produces it.
//!
//! Expected numbers come from the published tariff `ambyte-tariff/2` and the
//! specification's Section 7.3, never from running code.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Debug, Write as _};

use ambyte_oracle::atom::{AtomTypeId, NodeId as ONode, TypedAddress, WarpId as OWarp};
use ambyte_oracle::context::{AdmittedContext, Capability, Invocation};
use ambyte_oracle::harness::{
    run_tick, CompletionOrder, Decision, InfrastructureFault, Intent, MemoryBasis,
    MemoryIntrinsics, MemoryStore, Operation, Status, TickReport,
};
use ambyte_oracle::ir::Value as OValue;
use ambyte_oracle::observation::{FailureCode, Observation, Outcome, ReadDep, Violation};
use ambyte_oracle::package::{package_digest, translate, CarriedBound, Translation};
use ambyte_oracle::ports::BasisId;
use ambyte_oracle::profile::Profile;
use ambyte_oracle::schedule::Standard;
use ambyte_oracle::tariff::Tariff;
use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as Cbor,
};
use echo_edict_semantic_bound::{bounded_read_semantic_bound, AMBYTE_TARIFF_2};
use sha2::{Digest, Sha256};
use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_anchored_node_application_basis_v1,
    echo_operation_package_id_v1, make_head_id, make_node_id, make_type_id, make_warp_id,
    AtomPayload, AttachmentValue, EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy,
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBudgetV1, EchoOperationInvocation, EchoOperationInvocationAdmissionPolicy,
    EchoOperationProgram, EngineBuilder, GraphStore, InboxPolicy, IngressTarget,
    InstalledEchoOperation, NodeKey, NodeRecord, PlaybackMode, SchedulerKind, TrustedRuntimeHost,
    TrustedRuntimeWalConfig, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead,
    WriterHeadKey,
};

// ---------------------------------------------------------------------------
// The one plan: the retained compiler-produced package.
// ---------------------------------------------------------------------------

/// The eleven-field package carrying `semantic_bound` (flyingrobots/echo#1052,
/// merged as #1208): Echo's lowerer over the target IR of compiler merge
/// `fe87531d` (flyingrobots/amblicit#401), per the fixture's `MANIFEST.json`.
/// The oracle reads it only after flyingrobots/amblicit#376.
const PACKAGE_HEX: &str = include_str!(
    "../../../crates/warp-core/tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex"
);
/// `MANIFEST.json`, `/package/sha256`: SHA-256 of the 10,572 package bytes.
const PACKAGE_SHA256: &str = "a38f1b6694a577d71ce7ff89903a8a014fd8670ab2367bc1f75b93a4d72c0e84";
/// Echo's pin for the package, its `echo.operation-package/v1` domain-framed
/// digest, as Echo records it (the oracle's fixture test quotes the same).
const PACKAGE_PIN: &str = "8daf204e17c3dfd695043d009f15222aea2b3063164f867b9b5a22003ad7e4ed";
/// The package's `operation_coordinate`.
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
/// The package's `target_profile_identity` (C006 rule 5).
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";
/// The package's authority profile.
const AUTHORITY_PROFILE: &str = "echo.operation.authority.explicit-read-view/v1";
/// The atom type the package reads.
const DOCUMENT: &str = "document";

// ---------------------------------------------------------------------------
// Expected numbers: `ambyte-tariff/2` (Table 1 of the tariff record) and
// Section 7.3 of `docs/SPEC_ambyte-core-semantics-v0.md`. Not produced by code.
// ---------------------------------------------------------------------------

/// Read lookup fee `a`.
const READ_LOOKUP: u64 = 5;
/// Read per-byte price `b`.
const READ_PER_BYTE: u64 = 1;
/// One comparison (`local.0 == expected`).
const COMPARISON: u64 = 2;
/// One guard.
const GUARD: u64 = 1;
/// `M`, the read's declared maximum: `jedit.text@1.FactBytes`.
const M: u64 = 1_048_576;
/// `U = (5 + M) + 2 + 1` (Section 7.3).
const U: u64 = (READ_LOOKUP + READ_PER_BYTE * M) + COMPARISON + GUARD;
const _: () = assert!(U == 1_048_584);
/// Five-byte success: `(5 + 5) + 2 + 1`.
const C_FIVE: u64 = (READ_LOOKUP + READ_PER_BYTE * 5) + COMPARISON + GUARD;
const _: () = assert!(C_FIVE == 13);
/// Empty success: `(5 + 0) + 2 + 1`.
const C_EMPTY: u64 = READ_LOOKUP + COMPARISON + GUARD;
const _: () = assert!(C_EMPTY == 8);
/// Each read failure: the lookup fee; comparison and guard inactive (A3).
const C_FAILURE: u64 = READ_LOOKUP;
const _: () = assert!(C_FAILURE == 5);
/// The artificially low bound of the low-`U` negative (#1085, option 3).
const U_LOW: u64 = U - 1;
/// The charge at which a run of the retained program with `n = M` passes
/// `U_LOW`: the read `5 + M` = 1,048,581, the comparison to 1,048,583 (not
/// above `U_LOW`), the guard to 1,048,584, which is.
const C_AT_M: u64 = (READ_LOOKUP + READ_PER_BYTE * M) + COMPARISON + GUARD;

// ---------------------------------------------------------------------------
// The frontier mechanism.
// ---------------------------------------------------------------------------

/// A runtime step of the witness, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    OraclePackage,
    OracleAdmission,
    OracleTick,
    EchoBound,
    PackageBound,
    EchoPackageAdmission,
    EchoInstallation,
    EchoEnvelope,
    EchoSubmission,
    EchoTick,
    EchoAdmission,
    EchoOutcome,
    EchoObservation,
    EchoReopen,
}

/// Where a part stopped and the exact error.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stop {
    at: Step,
    error: String,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.at, self.error)
    }
}

type Part = Result<(), Stop>;

/// The step refused: keep its exact `Debug` text.
fn refused(at: Step) -> impl FnOnce(&dyn Debug) -> Stop {
    move |error| Stop {
        at,
        error: format!("{error:?}"),
    }
}

fn at<T, E: Debug>(step: Step, result: Result<T, E>) -> Result<T, Stop> {
    result.map_err(|error| refused(step)(&error))
}

/// No public entry point exists for the step.
fn missing(at: Step, what: &str) -> Stop {
    Stop {
        at,
        error: format!("no public entry point: {what}"),
    }
}

/// A recorded frontier: where the part stops today, the exact error, and
/// the task that moves it.
struct Frontier {
    part: &'static str,
    at: Step,
    error: &'static str,
    task: &'static str,
}

/// The public invocation admission refusal every Echo case reaches today,
/// recorded at Echo `origin/main` 11128f3a: decoding (#1104) and tick
/// dispatch (#1194) exist, but admission refuses the kind until #1081.
const ADMISSION_REFUSAL: &str = "ExecutionUnavailable";

/// THE PROGRESS REPORT: every part that does not yet finish, where it stops,
/// and what unblocks it. Removing an entry is how a part is advanced.
const FRONTIERS: &[Frontier] = &[
    Frontier {
        part: "five_byte_success",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081 (public admission); then #1047's receipt with #1053, #1054",
    },
    Frontier {
        part: "empty_success",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1047's receipt with #1053, #1054",
    },
    Frontier {
        part: "missing_slot",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1065 (non-commit record), #1053, #1054",
    },
    Frontier {
        part: "wrong_type_atom",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1065, #1053, #1054",
    },
    Frontier {
        part: "wrong_type_non_atom",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1065, #1053, #1054",
    },
    Frontier {
        part: "too_large",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1065, #1053, #1054",
    },
    Frontier {
        part: "capability_violation",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; grant document #1135, capability check #1082, settlement #1087",
    },
    Frontier {
        part: "low_u_violation",
        at: Step::PackageBound,
        error: "no public entry point: installation recomputes U and refuses a package whose semantic_bound differs (C008), so a falsified U is reachable only by the labelled mutation run of #1085 option 3, which is not built",
        task: "echo#1085 option 3 (labelled mutation run), #1083",
    },
    Frontier {
        part: "stale_basis_refused",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1047 (stale refusal through the tick)",
    },
    Frontier {
        part: "admits_at_b_equal_u",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1055 (U against B), #1081",
    },
    Frontier {
        part: "refuses_at_b_below_u",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1055 (SemanticBudgetExceeded), #1081",
    },
    Frontier {
        part: "commit_and_reopen",
        at: Step::EchoAdmission,
        error: ADMISSION_REFUSAL,
        task: "echo#1081; then #1047, #1048",
    },
];

/// Every part, by name.
/// A part: its name and its function.
type NamedPart = (&'static str, fn() -> Part);

const PARTS: &[NamedPart] = &[
    ("five_byte_success", five_byte_success),
    ("empty_success", empty_success),
    ("missing_slot", missing_slot),
    ("wrong_type_atom", wrong_type_atom),
    ("wrong_type_non_atom", wrong_type_non_atom),
    ("too_large", too_large),
    ("capability_violation", capability_violation),
    ("low_u_violation", low_u_violation),
    ("stale_basis_refused", stale_basis_refused),
    ("admits_at_b_equal_u", admits_at_b_equal_u),
    ("refuses_at_b_below_u", refuses_at_b_below_u),
    ("u_agreement", u_agreement),
    ("commit_and_reopen", commit_and_reopen),
];

fn frontier_of(part: &str) -> Option<&'static Frontier> {
    FRONTIERS.iter().find(|f| f.part == part)
}

/// Whether `stop` is exactly the recorded frontier. A recorded error ending
/// in `[` is a prefix (the rest is an address the test chose).
fn is_recorded(frontier: &Frontier, stop: &Stop) -> bool {
    frontier.at == stop.at
        && if frontier.error.ends_with('[') {
            stop.error.starts_with(frontier.error)
        } else {
            stop.error == frontier.error
        }
}

/// The test of one part. See the module documentation.
fn check(part: &str) {
    let (_, run) = PARTS
        .iter()
        .find(|(name, _)| *name == part)
        .unwrap_or_else(|| panic!("no part {part}"));
    match (run(), frontier_of(part)) {
        (Ok(()), None) => {}
        (Ok(()), Some(f)) => panic!(
            "{part} advanced past its frontier {:?} ({}): remove it from FRONTIERS and advance the part",
            f.at, f.task
        ),
        (Err(stop), Some(f)) if is_recorded(f, &stop) => {
            println!("\nW9-FRONTIER {part} {:?} [{}] {}", stop.at, f.task, stop.error);
        }
        (Err(stop), Some(f)) => panic!(
            "{part} stopped at {stop}, not at its recorded frontier {:?}: {}",
            f.at, f.error
        ),
        (Err(stop), None) => panic!("{part} failed: {stop}"),
    }
}

// ---------------------------------------------------------------------------
// One input, one stored state.
// ---------------------------------------------------------------------------

/// What the node at the read address holds.
#[derive(Clone, Debug)]
enum Stored {
    Document(Vec<u8>),
    OtherAtom(Vec<u8>),
    NonAtom,
    Absent,
}

/// One case's invocation, formed once for both runtimes.
#[derive(Clone, Debug)]
struct Input {
    expected: Vec<u8>,
    /// `B`, in units of `ambyte-tariff/2`.
    budget: u64,
    /// Whether the grant carries the atom-read capability.
    capability: bool,
}

impl Input {
    fn new(expected: &[u8]) -> Self {
        Self {
            expected: expected.to_vec(),
            budget: U,
            capability: true,
        }
    }
}

/// The read address: one warp, node and atom type, as 32-byte identities.
#[derive(Clone, Copy)]
struct Ids {
    warp: [u8; 32],
    node: [u8; 32],
    document: [u8; 32],
    other: [u8; 32],
}

fn ids() -> Ids {
    Ids {
        warp: make_warp_id("w9-typed-read").0,
        node: make_node_id("w9-target").0,
        document: make_type_id(DOCUMENT).0,
        other: make_type_id("other").0,
    }
}

fn address() -> TypedAddress {
    let ids = ids();
    TypedAddress {
        warp: OWarp(ids.warp),
        node: ONode(ids.node),
        ty: AtomTypeId(ids.document),
    }
}

// ---------------------------------------------------------------------------
// The oracle side.
// ---------------------------------------------------------------------------

fn unhex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap_or_default())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn package() -> Vec<u8> {
    let bytes = unhex(PACKAGE_HEX);
    assert_eq!(
        hex(&Sha256::digest(&bytes)),
        PACKAGE_SHA256,
        "the pinned package"
    );
    bytes
}

/// The oracle's plan, from the oracle's own translator of the same bytes.
fn oracle_translation() -> Result<Translation, Stop> {
    let bytes = package();
    let pin = package_digest(&bytes);
    assert_eq!(
        hex(&pin),
        PACKAGE_PIN,
        "the oracle's package digest is Echo's pin"
    );
    at(Step::OraclePackage, translate(&bytes, pin))
}

fn versions() -> BTreeMap<String, String> {
    Profile::TypedAtoms
        .versions()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn read_grant() -> BTreeSet<Capability> {
    [Capability::ReadAtoms].into()
}

/// The oracle's public admission under `ambyte-tariff/2`.
fn oracle_admit(t: &Translation) -> Result<AdmittedContext, Stop> {
    at(
        Step::OracleAdmission,
        AdmittedContext::admit(&t.plan, read_grant(), versions(), Tariff::ambyte_v2()),
    )
}

/// The oracle's arguments, by the translation's own parameter paths.
fn oracle_invocation(t: &Translation, input: &Input, basis: u64) -> Invocation {
    let args = t
        .parameters
        .iter()
        .map(|p| {
            let value = match p.path.last().map(String::as_str) {
                Some("address") => OValue::Address(address()),
                Some("expected") => OValue::Bytes(input.expected.clone()),
                other => panic!("the package projects an unknown input field {other:?}"),
            };
            (p.name.clone(), value)
        })
        .collect();
    Invocation {
        args,
        basis: BasisId(basis),
    }
}

/// The oracle's basis 0, holding `stored`.
fn oracle_basis(stored: &Stored) -> MemoryBasis {
    let ids = ids();
    let basis = MemoryBasis::new(BasisId(0), BTreeMap::new());
    let at = |ty| TypedAddress {
        ty: AtomTypeId(ty),
        ..address()
    };
    match stored {
        Stored::Document(bytes) => basis.with_atoms([(at(ids.document), bytes.clone())]),
        Stored::OtherAtom(bytes) => basis.with_atoms([(at(ids.other), bytes.clone())]),
        Stored::NonAtom => basis.with_non_atom_attachments([(OWarp(ids.warp), ONode(ids.node))]),
        Stored::Absent => basis,
    }
}

/// Evaluate under the eight standard schedules and require one observation.
fn oracle_observe(
    t: &Translation,
    ctx: &AdmittedContext,
    stored: &Stored,
    inv: &Invocation,
) -> Observation {
    let basis = oracle_basis(stored);
    let mut runs = Standard::eight().into_iter().map(|(name, mut schedule)| {
        let obs =
            ambyte_oracle::evaluate(&t.plan, inv, ctx, &basis, &MemoryIntrinsics, &mut schedule);
        (name, obs)
    });
    let (_, first) = runs.next().unwrap_or_else(|| panic!("no schedules"));
    for (name, obs) in runs {
        assert_eq!(obs, first, "schedule {name} disagrees");
    }
    first
}

/// The operation's atom-read declarations (rule P7): the (warp, node) of the
/// typed address it is invoked with. The package carries no declaration the
/// oracle reads, so the host model's declaration is formed here from the
/// invocation's own address argument, as its key function is.
fn declared_atom_reads(args: &BTreeMap<String, OValue>) -> BTreeSet<(OWarp, ONode)> {
    args.values()
        .filter_map(|value| match value {
            OValue::Address(a) => Some((a.warp, a.node)),
            _ => None,
        })
        .collect()
}

/// One oracle tick over `intents` (each `(invocation, stored)`), at parent 0,
/// capacity `U`, no slot keys, the read address declared (rule P7). A tick the
/// oracle refuses before evaluating stops the part at the oracle tick.
fn oracle_tick(
    t: &Translation,
    ctx: &AdmittedContext,
    intents: &[(Invocation, Stored)],
) -> Result<TickReport, Stop> {
    let op = Operation {
        plan: t.plan.clone(),
        context: ctx.clone(),
        keys: |_| BTreeSet::new(),
        atom_reads: declared_atom_reads,
    };
    let ingress: Vec<Intent<'_>> = intents
        .iter()
        .zip(0u64..)
        .map(|((inv, _), seq)| Intent {
            seq,
            op: &op,
            invocation: inv.clone(),
        })
        .collect();
    let mut store = MemoryStore::new(BTreeMap::new());
    let mut status: BTreeMap<u64, Status> = BTreeMap::new();
    // The in-memory store holds slots only, so each evaluation reads a
    // snapshot of the same parent (basis 0) that holds the case's atom.
    let mut evaluator = |intent: &Intent<'_>, _: &MemoryBasis| {
        let (_, stored) = usize::try_from(intent.seq)
            .ok()
            .and_then(|i| intents.get(i))
            .ok_or(InfrastructureFault)?;
        Ok(ambyte_oracle::evaluate(
            &intent.op.plan,
            &intent.invocation,
            &intent.op.context,
            &oracle_basis(stored),
            &MemoryIntrinsics,
            &mut Standard::Source,
        ))
    };
    let report = run_tick(
        &mut store,
        &ingress,
        &mut status,
        U,
        CompletionOrder::Ingress,
        &mut evaluator,
    );
    let report = at(Step::OracleTick, report)?;
    // Every atom dependency is declared, so no coverage evidence remains.
    assert_eq!(
        report.uncovered,
        BTreeMap::new(),
        "uncovered atom dependencies"
    );
    Ok(report)
}

fn require_decision(decision: Option<&Decision>, want: &Decision) -> Result<(), Stop> {
    match decision {
        Some(got) if got == want => Ok(()),
        got => Err(Stop {
            at: Step::OracleTick,
            error: format!(
                "the oracle tick decided {}",
                got.map_or_else(|| "nothing".to_owned(), |d| format!("{d:?}"))
            ),
        }),
    }
}

// ---------------------------------------------------------------------------
// The Echo side: the public trusted-host path only.
// ---------------------------------------------------------------------------

struct Echo {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    target: NodeKey,
}

fn echo_host(stored: &Stored, wal: &TrustedRuntimeWalConfig) -> Echo {
    let ids = ids();
    let warp_id = warp_core::WarpId(ids.warp);
    let root = make_node_id("w9-root");
    let target = NodeKey {
        warp_id,
        local_id: warp_core::NodeId(ids.node),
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
            warp_core::TypeId(ids.document),
            bytes.clone().into(),
        ))),
        Stored::OtherAtom(bytes) => Some(AttachmentValue::Atom(AtomPayload::new(
            warp_core::TypeId(ids.other),
            bytes.clone().into(),
        ))),
        Stored::NonAtom => Some(AttachmentValue::Descend(warp_id)),
        Stored::Absent => None,
    };
    if attachment.is_some() {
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
            WorldlineState::from_root_store(store, root).unwrap_or_else(|e| panic!("{e:?}")),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    runtime
        .register_writer_head(WriterHead::with_routing(
            head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .unwrap_or_else(|e| panic!("{e:?}"));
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
    let mut host = TrustedRuntimeHost::new(runtime, engine).unwrap_or_else(|e| panic!("{e:?}"));
    // flyingrobots/echo#1056 acceptance: Echo runs with a WAL.
    host.enable_runtime_wal(wal.clone())
        .unwrap_or_else(|e| panic!("{e:?}"));
    Echo { host, head, target }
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
    let target: [u8; 32] = unhex(FIXTURE_TARGET).try_into().unwrap_or([0; 32]);
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        COORDINATE,
        profile_digest(AUTHORITY_PROFILE),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new([target], open)
            .unwrap_or_else(|e| panic!("{e:?}")),
    )
}

fn text(value: &str) -> Cbor {
    Cbor::Text(value.to_owned())
}

fn record(fields: impl IntoIterator<Item = (&'static str, Cbor)>) -> Cbor {
    Cbor::Map(fields.into_iter().map(|(k, v)| (text(k), v)).collect())
}

fn field(value: &Cbor, key: &str) -> Option<Cbor> {
    let Cbor::Map(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find_map(|(name, value)| (name == &text(key)).then(|| value.clone()))
}

/// The C006 ten-field invocation of `input`. Echo has no public constructor
/// for the kind, so the client encodes it; the evaluation basis and the
/// delegated budget are taken from a public encoding Echo produces for the
/// same head. `semantic_budget` is C005's `{tariff, units}`.
fn echo_invocation(
    echo: &Echo,
    installed: &InstalledEchoOperation,
    stored: &Stored,
    input: &Input,
) -> Vec<u8> {
    let current = match stored {
        Stored::Document(bytes) | Stored::OtherAtom(bytes) => bytes.clone(),
        Stored::NonAtom | Stored::Absent => Vec::new(),
    };
    let basis = echo
        .host
        .echo_operation_evaluation_basis_v1(
            echo.head,
            echo_operation_anchored_node_application_basis_v1(
                echo.target,
                warp_core::TypeId(ids().document),
                &current,
            ),
        )
        .unwrap_or_else(|e| panic!("Echo resolves the current parent basis: {e:?}"));
    let carrier = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        basis,
        profile_digest("w9-grant"),
        installed.budget_ceiling(),
        echo.target,
        [0; 32],
        Vec::new(),
    )
    .to_canonical_bytes()
    .unwrap_or_else(|e| panic!("{e:?}"));
    let carrier = decode_canonical_cbor_v1(&carrier).unwrap_or_else(|e| panic!("{e:?}"));
    let ids = ids();
    let address = record([
        ("warpId", Cbor::Bytes(ids.warp.to_vec())),
        ("nodeId", Cbor::Bytes(ids.node.to_vec())),
        ("typeId", Cbor::Bytes(ids.document.to_vec())),
    ]);
    let application_input = encode_canonical_cbor_v1(&record([
        ("address", address),
        ("expected", Cbor::Bytes(input.expected.clone())),
    ]))
    .unwrap_or_else(|e| panic!("{e:?}"));
    // Main has no grant document (flyingrobots/echo#1193, #1135), so a grant
    // without `ReadAtoms` cannot be expressed: the invocation names the one
    // installed grant, and `input.capability` reaches only the oracle.
    let grant = "w9-grant";
    encode_canonical_cbor_v1(&record([
        ("schema", text("echo.operation-invocation/v1")),
        ("kind", text("compiler-produced-bounded-read/v1")),
        (
            "authority_grant_identity",
            Cbor::Bytes(profile_digest(grant).to_vec()),
        ),
        (
            "delegated_budget",
            field(&carrier, "delegated_budget").unwrap_or(Cbor::Null),
        ),
        (
            "evaluation_basis",
            field(&carrier, "evaluation_basis").unwrap_or(Cbor::Null),
        ),
        ("operation_coordinate", text(COORDINATE)),
        (
            "package_id",
            Cbor::Bytes(installed.package_id().as_hash().to_vec()),
        ),
        ("application_input_bytes", Cbor::Bytes(application_input)),
        (
            "semantic_budget",
            record([
                ("tariff", text(AMBYTE_TARIFF_2)),
                ("units", Cbor::Integer(input.budget.into())),
            ]),
        ),
        (
            "read_aperture",
            Cbor::Array(vec![record([
                ("node_id", Cbor::Bytes(ids.node.to_vec())),
                ("warp_id", Cbor::Bytes(ids.warp.to_vec())),
            ])]),
        ),
    ]))
    .unwrap_or_else(|e| panic!("{e:?}"))
}

/// What Echo's public path returned.
struct Reached {
    echo: Echo,
    submission: [u8; 32],
    outcome: EchoOperationActionOutcomeV1,
}

/// Admit, install, wrap, submit durably, `tick_once`, read the Action outcome.
fn echo_drive(
    stored: &Stored,
    input: &Input,
    wal: &TrustedRuntimeWalConfig,
) -> Result<Reached, Stop> {
    let mut echo = echo_host(stored, wal);
    let bytes = package();
    let admitted = at(
        Step::EchoPackageAdmission,
        echo.host
            .admit_echo_operation_package(&admission_policy(&bytes), bytes),
    )?;
    let installed = at(
        Step::EchoInstallation,
        echo.host.install_admitted_echo_operation_package(admitted),
    )?;
    // The runtime owner's public invocation admission policy: the package's
    // authority profile and the grant identity the invocation names.
    echo.host.install_echo_operation_action_admission_policy_v1(
        EchoOperationInvocationAdmissionPolicy::new(
            profile_digest(AUTHORITY_PROFILE),
            profile_digest("w9-grant"),
            EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
        ),
    );
    let invocation = echo_invocation(&echo, &installed, stored, input);
    let envelope = at(
        Step::EchoEnvelope,
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: echo.head }, invocation),
    )?;
    let submission = at(
        Step::EchoSubmission,
        echo.host.app().submit_intent_with_runtime_wal_ack(envelope),
    )?
    .submission_id;
    at(Step::EchoTick, echo.host.tick_once())?;
    let Some(outcome) = echo
        .host
        .echo_operation_action_outcome_v1(&submission)
        .cloned()
    else {
        // Public invocation admission: a typed pending posture when runtime
        // admission cannot authorize the Action.
        if let Some(kind) = echo
            .host
            .echo_operation_action_admission_obstruction_v1(&submission)
        {
            return Err(refused(Step::EchoAdmission)(&kind));
        }
        // No Action outcome: record what the host says happened to the intent.
        let intent = echo.host.app().observe_intent_outcome(&submission);
        return Err(Stop {
            at: Step::EchoOutcome,
            error: format!("no Action outcome; intent outcome {intent:?}"),
        });
    };
    Ok(Reached {
        echo,
        submission,
        outcome,
    })
}

/// Echo's Ambyte observation: outcome, proposal, reads, charge, and the
/// SHA-256 digest of its canonical encoding. No public accessor exists.
fn echo_observation(_reached: &Reached) -> Result<([u8; 32], u64), Stop> {
    Err(missing(
        Step::EchoObservation,
        "no public accessor returns a committed or failed read's AmbyteObservationV1 or its charge: BoundedReadEvaluation::observation and semantic_charge are pub(crate), and EchoOperationReceiptV1 does not carry them (echo#1047, #1065)",
    ))
}

/// Conditions 2 and 3: the whole observation and its digest are equal, and
/// `C_oracle = C_Echo = C_specified <= U <= B`. The oracle's digest is over the
/// canonical encoding of all four parts, so digest equality is equality of
/// the whole observation.
fn compare(oracle: &Observation, echo: ([u8; 32], u64), specified: u64, budget: u64) {
    let (echo_digest, echo_charge) = echo;
    assert_eq!(
        hex(&echo_digest),
        hex(&oracle.observation_digest()),
        "SHA-256 observation digests"
    );
    assert_eq!(oracle.charge(), specified, "C_oracle = C_specified");
    assert_eq!(echo_charge, specified, "C_Echo = C_specified");
    assert!(specified <= U, "C_specified <= U");
    assert!(U <= budget, "U <= B");
}

/// The in-memory WAL configuration for cases that do not reopen.
fn memory_wal() -> TrustedRuntimeWalConfig {
    TrustedRuntimeWalConfig::in_memory()
}

// ---------------------------------------------------------------------------
// The cases.
// ---------------------------------------------------------------------------

/// A value or a language failure: oracle observation and tick, then Echo.
fn value_or_failure(
    stored: &Stored,
    input: &Input,
    outcome: &Outcome,
    reads: &[ReadDep],
    specified: u64,
    decision: &Decision,
) -> Part {
    let t = oracle_translation()?;
    let ctx = oracle_admit(&t)?;
    assert_eq!(ctx.static_bound(), U, "U_oracle");
    let inv = oracle_invocation(&t, input, 0);
    let obs = oracle_observe(&t, &ctx, stored, &inv);
    assert_eq!(obs.outcome(), outcome, "oracle outcome");
    assert!(
        obs.proposal().is_empty(),
        "a read-only operation proposes nothing"
    );
    assert_eq!(obs.reads(), reads, "oracle reads");
    assert_eq!(obs.charge(), specified, "C_oracle = C_specified");
    require_decision(
        oracle_tick(&t, &ctx, &[(inv, stored.clone())])?
            .decisions
            .get(&0),
        decision,
    )?;
    let reached = echo_drive(stored, input, &memory_wal())?;
    let echo = echo_observation(&reached)?;
    compare(&obs, echo, specified, input.budget);
    Ok(())
}

fn failure(code: &FailureCode) -> impl Fn(&Outcome) -> bool + '_ {
    move |outcome| matches!(outcome, Outcome::Failures(f) if f.len() == 1 && &f[0].code == code)
}

/// A language failure: the single occurrence's code is checked, the rest of
/// the observation as for a value.
fn language_failure(stored: &Stored, code: &FailureCode, reads: &[ReadDep]) -> Part {
    let input = Input::new(b"alpha");
    let t = oracle_translation()?;
    let ctx = oracle_admit(&t)?;
    let inv = oracle_invocation(&t, &input, 0);
    let obs = oracle_observe(&t, &ctx, stored, &inv);
    assert!(
        failure(code)(obs.outcome()),
        "oracle outcome {:?}, want {code:?}",
        obs.outcome()
    );
    value_or_failure(
        stored,
        &input,
        obs.outcome(),
        reads,
        C_FAILURE,
        &Decision::Failed,
    )
}

/// Five-byte success, committed: charge 13.
fn five_byte_success() -> Part {
    value_or_failure(
        &Stored::Document(b"alpha".to_vec()),
        &Input::new(b"alpha"),
        &Outcome::Value(OValue::Bytes(b"alpha".to_vec())),
        &[ReadDep::Atom(address())],
        C_FIVE,
        &Decision::Committed,
    )
}

/// Empty success, committed: charge 8.
fn empty_success() -> Part {
    value_or_failure(
        &Stored::Document(Vec::new()),
        &Input::new(b""),
        &Outcome::Value(OValue::Bytes(Vec::new())),
        &[ReadDep::Atom(address())],
        C_EMPTY,
        &Decision::Committed,
    )
}

/// Missing atom: `missing`, charge 5, `atom_absent` kept in the reads.
fn missing_slot() -> Part {
    language_failure(
        &Stored::Absent,
        &FailureCode::Missing,
        &[ReadDep::AtomAbsent(address())],
    )
}

/// An atom of another type: `wrong_type`, charge 5, the read kept.
fn wrong_type_atom() -> Part {
    language_failure(
        &Stored::OtherAtom(b"alpha".to_vec()),
        &FailureCode::WrongType,
        &[ReadDep::Atom(address())],
    )
}

/// A non-atom attachment: `wrong_type`, charge 5, the read kept.
fn wrong_type_non_atom() -> Part {
    language_failure(
        &Stored::NonAtom,
        &FailureCode::WrongType,
        &[ReadDep::Atom(address())],
    )
}

/// An atom of the right type one byte longer than `M`: `too_large`,
/// charge 5, the read kept.
fn too_large() -> Part {
    let over = usize::try_from(M + 1).unwrap_or(0);
    language_failure(
        &Stored::Document(vec![b'a'; over]),
        &FailureCode::TooLarge,
        &[ReadDep::Atom(address())],
    )
}

/// A read without the capability is the violation `CapabilityNotGranted`,
/// charge 0, no reads, settled `RefusedViolation`; the aperture is authorized.
fn capability_violation() -> Part {
    let stored = Stored::Document(b"alpha".to_vec());
    let mut input = Input::new(b"alpha");
    input.capability = false;
    let t = oracle_translation()?;
    let admitted = oracle_admit(&t)?;
    // The oracle's public admission refuses a plan whose grant lacks the
    // capability, so the evaluator's own check is reached through its
    // unchecked entry, with the bound the admission computed.
    let ctx = AdmittedContext::with_bound_unchecked(
        BTreeSet::new(),
        versions(),
        Tariff::ambyte_v2(),
        admitted.static_bound(),
    );
    let inv = oracle_invocation(&t, &input, 0);
    let obs = oracle_observe(&t, &ctx, &stored, &inv);
    assert_eq!(
        (
            obs.outcome(),
            obs.reads(),
            obs.proposal().len(),
            obs.charge()
        ),
        (
            &Outcome::Violation(Violation::CapabilityNotGranted(Capability::ReadAtoms)),
            &[][..],
            0,
            0
        ),
        "oracle capability violation"
    );
    require_decision(
        oracle_tick(&t, &ctx, &[(inv, stored.clone())])?
            .decisions
            .get(&0),
        &Decision::RefusedViolation,
    )?;
    let reached = echo_drive(&stored, &input, &memory_wal())?;
    let (_, echo_charge) = echo_observation(&reached)?;
    assert_eq!(echo_charge, 0, "C_Echo of a violation");
    Err(missing(
        Step::EchoOutcome,
        "no RefusedViolation Action outcome (echo#1054, #1065)",
    ))
}

/// An artificially low `U` is a violation, not an outcome (#1085, option 3:
/// a labelled mutation run of the package's `U` to `U - 1`, run at `n = M`).
fn low_u_violation() -> Part {
    let stored = Stored::Document(vec![b'a'; usize::try_from(M).unwrap_or(0)]);
    let input = Input {
        expected: vec![b'a'; usize::try_from(M).unwrap_or(0)],
        budget: U,
        capability: true,
    };
    let t = oracle_translation()?;
    let ctx =
        AdmittedContext::with_bound_unchecked(read_grant(), versions(), Tariff::ambyte_v2(), U_LOW);
    let inv = oracle_invocation(&t, &input, 0);
    let obs = ambyte_oracle::evaluate(
        &t.plan,
        &inv,
        &ctx,
        &oracle_basis(&stored),
        &MemoryIntrinsics,
        &mut Standard::Source,
    );
    assert_eq!(
        obs.outcome(),
        &Outcome::Violation(Violation::ChargeExceedsBound {
            charge: C_AT_M,
            bound: U_LOW
        }),
        "oracle low-U violation"
    );
    Err(missing(
        Step::PackageBound,
        "installation recomputes U and refuses a package whose semantic_bound differs (C008), so a falsified U is reachable only by the labelled mutation run of #1085 option 3, which is not built",
    ))
}

/// A stale basis is refused before it is evaluated (narrower v0 form, owner
/// ruling on #1056), and a fresh peer in the same tick commits.
fn stale_basis_refused() -> Part {
    let stored = Stored::Document(b"alpha".to_vec());
    let input = Input::new(b"alpha");
    let t = oracle_translation()?;
    let ctx = oracle_admit(&t)?;
    let stale = oracle_invocation(&t, &input, 1);
    let fresh = oracle_invocation(&t, &input, 0);
    let decisions = oracle_tick(
        &t,
        &ctx,
        &[(stale, stored.clone()), (fresh, stored.clone())],
    )?
    .decisions;
    require_decision(decisions.get(&0), &Decision::RefusedStale)?;
    require_decision(decisions.get(&1), &Decision::Committed)?;
    let reached = echo_drive(&stored, &input, &memory_wal())?;
    drop(reached);
    Err(missing(
        Step::EchoSubmission,
        "no stale bounded-read refusal through the tick (echo#1047)",
    ))
}

/// Echo admits at `B = U`.
fn admits_at_b_equal_u() -> Part {
    let reached = echo_drive(
        &Stored::Document(b"alpha".to_vec()),
        &Input::new(b"alpha"),
        &memory_wal(),
    )?;
    if matches!(reached.outcome, EchoOperationActionOutcomeV1::Committed(_)) {
        Ok(())
    } else {
        Err(refused(Step::EchoOutcome)(&reached.outcome))
    }
}

/// Echo refuses at `B = U - 1`, terminally, before evaluation, with a WAL.
fn refuses_at_b_below_u() -> Part {
    let mut input = Input::new(b"alpha");
    input.budget = U - 1;
    let reached = echo_drive(&Stored::Document(b"alpha".to_vec()), &input, &memory_wal())?;
    drop(reached);
    Err(missing(
        Step::EchoOutcome,
        "no semantic-budget refusal outcome (echo#1055, #1081)",
    ))
}

fn embedded(value: &Cbor, key: &str) -> Option<Cbor> {
    match field(value, key)? {
        Cbor::Bytes(bytes) => decode_canonical_cbor_v1(&bytes).ok(),
        other => Some(other),
    }
}

/// Condition 6: the oracle's calculation, Echo's one calculation, and the
/// compiler's value carried in the package agree on `U`.
fn u_agreement() -> Part {
    let t = oracle_translation()?;
    assert_eq!(oracle_admit(&t)?.static_bound(), U, "U_oracle");
    let root = decode_canonical_cbor_v1(&package()).unwrap_or_else(|e| panic!("{e:?}"));
    let program = embedded(&root, "program").unwrap_or_else(|| panic!("program"));
    let core = embedded(&program, "core_artifact").unwrap_or_else(|| panic!("core"));
    let target = embedded(&program, "target_ir_artifact").unwrap_or_else(|| panic!("target IR"));
    let configuration = embedded(&program, "target_configuration_artifact")
        .unwrap_or_else(|| panic!("configuration"));
    let Some(Cbor::Text(name)) = field(&program, "intent") else {
        panic!("the program names its intent")
    };
    let intent = field(&target, "intents")
        .and_then(|intents| field(&intents, &name))
        .unwrap_or_else(|| panic!("intent {name}"));
    let echo = at(
        Step::EchoBound,
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core),
    )?;
    assert_eq!((echo.tariff, echo.units), (AMBYTE_TARIFF_2, U), "U_Echo");
    let carried = (
        field(&root, "semantic_bound"),
        field(&intent, "semanticBound"),
    );
    let (Some(package_bound), Some(compiler_bound)) = carried else {
        return Err(missing(
            Step::PackageBound,
            "the package has no semantic_bound field or its intent no semanticBound (echo#1052)",
        ));
    };
    // Canonical key order (length first): `units`, then `tariff`.
    let want = record([
        ("units", Cbor::Integer(U.into())),
        ("tariff", text(AMBYTE_TARIFF_2)),
    ]);
    // The compiler's U: `semanticBound` in the target IR intent it emitted.
    assert_eq!(
        compiler_bound, want,
        "U_compiler (the intent's semanticBound)"
    );
    // The lowerer's U: the package's top-level `semantic_bound`, which the
    // lowerer writes only after recomputing it and comparing (C015, Table 51).
    assert_eq!(
        package_bound, want,
        "U_lowerer (the package's semantic_bound)"
    );
    // The oracle reads both claims and computes its own U, independently.
    let report = t
        .bound_report(&Tariff::ambyte_v2())
        .unwrap_or_else(|e| panic!("{e:?}"));
    let tagged = CarriedBound {
        units: U,
        tariff: AMBYTE_TARIFF_2.to_owned(),
    };
    assert_eq!(
        report.claimed.target_ir, tagged,
        "the oracle reads U_compiler"
    );
    assert_eq!(report.claimed.package, tagged, "the oracle reads U_lowerer");
    assert_eq!(report.computed, tagged, "U_oracle (computed)");
    assert!(report.differences.is_empty(), "{:?}", report.differences);
    // Echo's installed U: installation recomputes it with Echo's one
    // calculation and refuses either field if it differs (Table 51).
    let installed = echo_installed_bound()?;
    assert_eq!(installed, U, "U_Echo (installed)");
    Ok(())
}

/// The `U` Echo records for the installed package, through the public
/// admission and installation path. Installation accepts only
/// `ambyte-tariff/2`; `main` exposes no accessor for the recorded tariff.
fn echo_installed_bound() -> Result<u64, Stop> {
    let mut echo = echo_host(&Stored::Absent, &memory_wal());
    let bytes = package();
    let admitted = at(
        Step::EchoPackageAdmission,
        echo.host
            .admit_echo_operation_package(&admission_policy(&bytes), bytes),
    )?;
    let installed = at(
        Step::EchoInstallation,
        echo.host.install_admitted_echo_operation_package(admitted),
    )?;
    match installed.program() {
        EchoOperationProgram::BoundedRead(program) => Ok(program.semantic_bound()),
        other => Err(refused(Step::EchoInstallation)(other)),
    }
}

/// The five-byte read commits durably: a filesystem WAL, then a fresh host
/// reopened on the same WAL recovers the same committed outcome.
fn commit_and_reopen() -> Part {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("w9-commit-and-reopen");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let wal = TrustedRuntimeWalConfig::filesystem(&dir);
    let stored = Stored::Document(b"alpha".to_vec());
    let reached = echo_drive(&stored, &Input::new(b"alpha"), &wal)?;
    if !matches!(reached.outcome, EchoOperationActionOutcomeV1::Committed(_)) {
        return Err(refused(Step::EchoOutcome)(&reached.outcome));
    }
    let Reached {
        echo,
        submission,
        outcome,
    } = reached;
    drop(echo);
    let reopened = echo_host(&stored, &wal);
    let recovered = reopened
        .host
        .echo_operation_action_outcome_v1(&submission)
        .cloned();
    if recovered.as_ref() == Some(&outcome) {
        Ok(())
    } else {
        Err(refused(Step::EchoReopen)(&recovered))
    }
}

// ---------------------------------------------------------------------------
// Tests.
// ---------------------------------------------------------------------------

macro_rules! parts {
    ($($name:ident),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                check(stringify!($name));
            }
        )*
    };
}

mod part {
    use super::check;
    parts!(
        five_byte_success,
        empty_success,
        missing_slot,
        wrong_type_atom,
        wrong_type_non_atom,
        too_large,
        capability_violation,
        low_u_violation,
        stale_basis_refused,
        admits_at_b_equal_u,
        refuses_at_b_below_u,
        u_agreement,
        commit_and_reopen,
    );
}

// ---------------------------------------------------------------------------
// Echo-only probes. NOT counted toward W9: they show how far Echo's public
// path goes for each case while the oracle side is stopped. Same rules as the
// parts: each passes only if it reaches the end or stops exactly where
// ECHO_PROBES records.
// ---------------------------------------------------------------------------

/// The Echo path of one case: public admission, `tick_once`, the Action
/// outcome, then the observation and charge.
fn echo_probe_case(stored: &Stored, input: &Input) -> Part {
    let reached = echo_drive(stored, input, &memory_wal())?;
    echo_observation(&reached).map(drop)
}

const ECHO_PROBE_CASES: &[NamedPart] = &[
    ("five_byte", || {
        echo_probe_case(&Stored::Document(b"alpha".to_vec()), &Input::new(b"alpha"))
    }),
    ("empty", || {
        echo_probe_case(&Stored::Document(Vec::new()), &Input::new(b""))
    }),
    ("missing", || {
        echo_probe_case(&Stored::Absent, &Input::new(b"alpha"))
    }),
    ("wrong_type_atom", || {
        echo_probe_case(&Stored::OtherAtom(b"alpha".to_vec()), &Input::new(b"alpha"))
    }),
    ("wrong_type_non_atom", || {
        echo_probe_case(&Stored::NonAtom, &Input::new(b"alpha"))
    }),
    ("too_large", || {
        let over = usize::try_from(M + 1).unwrap_or(0);
        echo_probe_case(&Stored::Document(vec![b'a'; over]), &Input::new(b"alpha"))
    }),
];

/// Where each Echo probe stops today.
type ProbeStop = (&'static str, Step, &'static str);
const ECHO_PROBES: &[ProbeStop] = &[
    ("five_byte", Step::EchoAdmission, ADMISSION_REFUSAL),
    ("empty", Step::EchoAdmission, ADMISSION_REFUSAL),
    ("missing", Step::EchoAdmission, ADMISSION_REFUSAL),
    ("wrong_type_atom", Step::EchoAdmission, ADMISSION_REFUSAL),
    (
        "wrong_type_non_atom",
        Step::EchoAdmission,
        ADMISSION_REFUSAL,
    ),
    ("too_large", Step::EchoAdmission, ADMISSION_REFUSAL),
];

fn check_echo_probe(case: &str) {
    let (_, run) = ECHO_PROBE_CASES
        .iter()
        .find(|(name, _)| *name == case)
        .unwrap_or_else(|| panic!("no probe {case}"));
    let recorded = ECHO_PROBES.iter().find(|(name, _, _)| *name == case);
    match (run(), recorded) {
        (Ok(()), None) => {}
        (Ok(()), Some((_, at, _))) => {
            panic!("echo probe {case} advanced past {at:?}: update ECHO_PROBES")
        }
        (Err(stop), Some((_, at, error))) if stop.at == *at && stop.error == *error => {
            println!("\nW9-ECHO-PROBE {case} {:?} {}", stop.at, stop.error);
        }
        (Err(stop), _) => panic!("echo probe {case} stopped at {stop}, not where recorded"),
    }
}

mod echo_probe {
    use super::check_echo_probe;
    macro_rules! probes {
        ($($name:ident),* $(,)?) => {
            $(
                #[test]
                fn $name() {
                    check_echo_probe(stringify!($name));
                }
            )*
        };
    }
    probes!(
        five_byte,
        empty,
        missing,
        wrong_type_atom,
        wrong_type_non_atom,
        too_large
    );
}

/// W9: passes only when every part finishes for real.
#[test]
fn w9_typed_read_conformance() {
    let stopped: Vec<String> = PARTS
        .iter()
        .filter_map(|(name, run)| run().err().map(|stop| format!("{name}: {stop}")))
        .collect();
    assert!(
        stopped.is_empty(),
        "W9 not met: {} frontier assertion(s) remain:\n{}",
        stopped.len(),
        stopped.join("\n")
    );
}
