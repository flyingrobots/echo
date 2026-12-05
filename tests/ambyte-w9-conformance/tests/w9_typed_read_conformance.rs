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
//! per case (Echo's invocation bytes; wherever both runtimes run, the
//! oracle's arguments, budget and atom-read declarations are read back from
//! those exact bytes by [`oracle_case`], flyingrobots/echo#1114) and one
//! [`Stored`] state (Echo's graph and the oracle's basis). No oracle plan is
//! written by hand: the oracle's own package translator produces it.
//!
//! Expected numbers come from the published tariff `ambyte-tariff/2` and the
//! specification's Section 7.3, never from running code.

#[path = "support/two_reads.rs"]
mod two_reads;
#[path = "support/verifier_run.rs"]
mod verifier_run;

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
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueV1 as Cbor,
};
use echo_edict_semantic_bound::{bounded_read_semantic_bound, AMBYTE_TARIFF_2};
use sha2::{Digest, Sha256};
use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_package_id_v1, make_head_id, make_node_id,
    make_type_id, make_warp_id, AmbyteFailureCode, AmbyteFailureOccurrence, AmbyteInstanceIdentity,
    AmbyteObservationV1, AmbyteOutcome, AmbyteReadDependency, AmbyteTypedAddress, AmbyteValue,
    AtomPayload, AttachmentValue, EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1,
    EchoBoundedReadGrantV1, EchoBoundedReadObservationLookupV1, EchoOperationActionCoordinateV1,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationBoundedReadArmV1, EchoOperationBoundedReadCeilingsV1,
    EchoOperationBoundedReadHostPolicyV1, EchoOperationBudgetV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy,
    EchoOperationProgram, EchoOperationViolationCapabilityV1, EchoOperationViolationV1,
    EngineBuilder, GraphStore, InboxPolicy, IngressTarget, InstalledEchoOperation, NodeKey,
    NodeRecord, PlaybackMode, SchedulerKind, TrustedRuntimeHost, TrustedRuntimeWalConfig,
    WorldlineId, WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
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

/// THE PROGRESS REPORT: every part that does not yet finish, where it stops,
/// and what unblocks it. Removing an entry is how a part is advanced.
const FRONTIERS: &[Frontier] = &[];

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
    ("read_outside_aperture", read_outside_aperture),
    ("low_u_violation", low_u_violation),
    ("stale_basis_refused", stale_basis_refused),
    ("admits_at_b_equal_u", admits_at_b_equal_u),
    ("refuses_at_b_below_u", refuses_at_b_below_u),
    (
        "b_below_u_refusal_is_terminal",
        b_below_u_refusal_is_terminal,
    ),
    ("u_agreement", u_agreement),
    ("commit_and_reopen", commit_and_reopen),
];

/// The two-read parts (flyingrobots/amblicit#411, ceilings from #415), in
/// their own aggregate `w9_two_read_conformance`. The charge-`U` case (both
/// atoms of `M` bytes, charge 2,097,168) is not run through `tick_once`:
/// its guards compare 1 MiB expectations and application input is capped at
/// 64 KiB, and the single-read W9 does not run its `U` case either; `U` is
/// shown by the verifier, by installation, by admission at `B = U` and
/// refusal at `B = U - 1`, and by the oracle's static bound.
const TWO_PARTS: &[NamedPart] = &[
    ("two_both_succeed", two_reads::two_both_succeed),
    ("two_both_empty", two_reads::two_both_empty),
    ("two_second_missing", two_reads::two_second_missing),
    ("two_second_wrong_type", two_reads::two_second_wrong_type),
    ("two_first_guard_fails", two_reads::two_first_guard_fails),
    (
        "two_admits_at_b_equal_u",
        two_reads::two_admits_at_b_equal_u,
    ),
    (
        "two_refuses_at_b_below_u",
        two_reads::two_refuses_at_b_below_u,
    ),
    ("two_u_agreement", two_reads::two_u_agreement),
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
        .chain(TWO_PARTS)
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
    /// Whether the invocation's `read_aperture` names a node other than the
    /// one the read addresses, under a grant that authorizes exactly that
    /// other node (ruling C007, `ReadOutsideAperture`).
    outside_aperture: bool,
}

impl Input {
    fn new(expected: &[u8]) -> Self {
        Self {
            expected: expected.to_vec(),
            budget: U,
            capability: true,
            outside_aperture: false,
        }
    }
}

/// The read address: one warp, node and atom type, as 32-byte identities.
#[derive(Clone, Copy)]
struct Ids {
    warp: [u8; 32],
    node: [u8; 32],
    /// A node of the same warp that the read does not address.
    outside: [u8; 32],
    document: [u8; 32],
    other: [u8; 32],
}

fn ids() -> Ids {
    Ids {
        warp: make_warp_id("w9-typed-read").0,
        node: make_node_id("w9-target").0,
        outside: make_node_id("w9-outside").0,
        document: make_type_id(DOCUMENT).0,
        other: make_type_id("other").0,
    }
}

/// The node the grant authorizes in the outside-aperture case: not the node
/// the read addresses.
fn outside_node() -> NodeKey {
    NodeKey {
        warp_id: warp_core::WarpId(ids().warp),
        local_id: warp_core::NodeId(ids().outside),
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

/// What the oracle receives for one case, read from the exact invocation
/// bytes Echo admits (flyingrobots/echo#1114).
struct OracleCase {
    /// The arguments, by the translation's own parameter paths, and `basis`.
    invocation: Invocation,
    /// `B`: `semantic_budget.units`.
    budget: u64,
    /// The atom-read declarations Echo admits: `read_aperture`'s
    /// `(warp_id, node_id)` pairs. The oracle's declaration function is a
    /// function of the arguments alone (`AtomReadsFn`), so it cannot carry
    /// the aperture; [`OracleCase::declarations`] requires the two to agree.
    aperture: BTreeSet<(OWarp, ONode)>,
}

impl OracleCase {
    /// The oracle's atom-read declarations for this case, required equal to
    /// the aperture in Echo's bytes, so an aperture change cannot pass
    /// unnoticed on the oracle side.
    fn declarations(&self) -> BTreeSet<(OWarp, ONode)> {
        let declared = declared_atom_reads(&self.invocation.args);
        assert_eq!(
            declared, self.aperture,
            "the oracle's atom-read declarations are the aperture Echo admitted"
        );
        declared
    }
}

/// The oracle's reader of Echo's C006 ten-field bounded-read invocation. It
/// lives in the conformance package, so the oracle never depends on Echo.
/// Each translation parameter is the `application_input_bytes` field its
/// path names: a `{warpId, nodeId, typeId}` record is a typed address, a byte
/// string is bytes. The atom-read declarations follow from the decoded
/// addresses ([`declared_atom_reads`]).
fn oracle_case(t: &Translation, invocation: &[u8], basis: u64) -> OracleCase {
    let decoded = decode_canonical_cbor_v1(invocation)
        .unwrap_or_else(|e| panic!("Echo's invocation bytes decode: {e:?}"));
    // Exactly the C006 ten fields; the canonical decoder already refuses
    // malformed, non-canonical and trailing bytes.
    let Cbor::Map(entries) = &decoded else {
        panic!("the invocation is a map")
    };
    let mut keys: Vec<&Cbor> = entries.iter().map(|(k, _)| k).collect();
    keys.sort_by_key(|k| format!("{k:?}"));
    let mut want: Vec<Cbor> = [
        "application_input_bytes",
        "authority_grant_identity",
        "delegated_budget",
        "evaluation_basis",
        "kind",
        "operation_coordinate",
        "package_id",
        "read_aperture",
        "schema",
        "semantic_budget",
    ]
    .into_iter()
    .map(text)
    .collect();
    want.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(keys, want.iter().collect::<Vec<_>>(), "the ten C006 fields");
    let Some(Cbor::Bytes(app)) = field(&decoded, "application_input_bytes") else {
        panic!("the invocation carries application_input_bytes")
    };
    let app = decode_canonical_cbor_v1(&app)
        .unwrap_or_else(|e| panic!("the application input decodes: {e:?}"));
    let id = |value: &Cbor, key: &str| -> [u8; 32] {
        match field(value, key) {
            Some(Cbor::Bytes(bytes)) => bytes
                .try_into()
                .unwrap_or_else(|b: Vec<u8>| panic!("{key} is {} bytes", b.len())),
            other => panic!("{key} is {other:?}"),
        }
    };
    let args = t
        .parameters
        .iter()
        .map(|p| {
            let name = p.path.last().map_or("", String::as_str);
            let value = match field(&app, name) {
                Some(Cbor::Bytes(bytes)) => OValue::Bytes(bytes),
                Some(address @ Cbor::Map(_)) => OValue::Address(TypedAddress {
                    warp: OWarp(id(&address, "warpId")),
                    node: ONode(id(&address, "nodeId")),
                    ty: AtomTypeId(id(&address, "typeId")),
                }),
                other => panic!("the package projects input field {name:?}, found {other:?}"),
            };
            (p.name.clone(), value)
        })
        .collect();
    let units = field(&decoded, "semantic_budget")
        .and_then(|budget| field(&budget, "units"))
        .and_then(|units| match units {
            Cbor::Integer(n) => u64::try_from(n).ok(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the invocation carries semantic_budget.units"));
    let Some(Cbor::Array(entries)) = field(&decoded, "read_aperture") else {
        panic!("the invocation carries read_aperture")
    };
    let aperture = entries
        .iter()
        .map(|entry| (OWarp(id(entry, "warp_id")), ONode(id(entry, "node_id"))))
        .collect();
    OracleCase {
        invocation: Invocation {
            args,
            basis: BasisId(basis),
        },
        budget: units,
        aperture,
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
    oracle_tick_recorded(t, ctx, intents).map(|(report, _)| report)
}

/// [`oracle_tick`], also returning the sequence numbers the evaluator was
/// called for, in order.
fn oracle_tick_recorded(
    t: &Translation,
    ctx: &AdmittedContext,
    intents: &[(Invocation, Stored)],
) -> Result<(TickReport, Vec<u64>), Stop> {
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
    let mut evaluated: Vec<u64> = Vec::new();
    let mut evaluator = |intent: &Intent<'_>, _: &MemoryBasis| {
        evaluated.push(intent.seq);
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
    Ok((report, evaluated))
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

/// An invocation's identity: BLAKE3 over `echo:operation-invocation:v1\0`, the
/// byte length as 8 little-endian bytes, and the canonical invocation bytes.
fn invocation_identity(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:operation-invocation:v1\0");
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

/// The public evaluation basis of the head, as the identity a record names.
fn echo_basis_identity(echo: &Echo) -> warp_core::EchoOperationEvaluationBasisIdV1 {
    echo.host
        .echo_operation_evaluation_basis_v1(
            echo.head,
            EchoOperationApplicationBasisV1::new(
                profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
                ids().node,
            ),
        )
        .unwrap_or_else(|e| panic!("{e:?}"))
        .identity()
}

/// The public evaluation basis of the head: parent commit and frontier.
fn echo_basis(echo: &Echo) -> Vec<u8> {
    let basis = echo
        .host
        .echo_operation_evaluation_basis_v1(
            echo.head,
            EchoOperationApplicationBasisV1::new(
                profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
                ids().node,
            ),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    format!("{basis:?}").into_bytes()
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
    grant_identity: [u8; 32],
) -> Vec<u8> {
    let _ = stored;
    // The bounded read's application basis: the installed package's basis
    // schema, and as value the authored selection `address.nodeId` (ruling
    // C016 N10).
    let basis = echo
        .host
        .echo_operation_evaluation_basis_v1(
            echo.head,
            EchoOperationApplicationBasisV1::new(
                profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
                ids().node,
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
    encode_canonical_cbor_v1(&record([
        ("schema", text("echo.operation-invocation/v1")),
        ("kind", text("compiler-produced-bounded-read/v1")),
        (
            "authority_grant_identity",
            Cbor::Bytes(grant_identity.to_vec()),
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
                (
                    "node_id",
                    Cbor::Bytes(
                        if input.outside_aperture {
                            ids.outside
                        } else {
                            ids.node
                        }
                        .to_vec(),
                    ),
                ),
                ("warp_id", Cbor::Bytes(ids.warp.to_vec())),
            ])]),
        ),
    ]))
    .unwrap_or_else(|e| panic!("{e:?}"))
}

/// What Echo's public path returned.
struct Reached {
    echo: Echo,
    installed: InstalledEchoOperation,
    grant_identity: [u8; 32],
    submission: [u8; 32],
    outcome: EchoOperationActionOutcomeV1,
    /// The invocation bytes submitted, naming the basis they were built on.
    invocation: Vec<u8>,
}

/// Admit, install, wrap, submit durably, `tick_once`, read the Action outcome.
fn echo_drive(
    stored: &Stored,
    input: &Input,
    wal: &TrustedRuntimeWalConfig,
) -> Result<Reached, Stop> {
    echo_drive_package(package(), stored, input, wal)
}

/// One Action submitted durably and one `tick_once` run, before its outcome
/// is read.
struct Submitted {
    echo: Echo,
    installed: InstalledEchoOperation,
    grant_identity: [u8; 32],
    submission: [u8; 32],
    invocation: Vec<u8>,
}

/// [`echo_drive`] for the given package bytes.
fn echo_drive_package(
    bytes: Vec<u8>,
    stored: &Stored,
    input: &Input,
    wal: &TrustedRuntimeWalConfig,
) -> Result<Reached, Stop> {
    let Submitted {
        mut echo,
        installed,
        grant_identity,
        submission,
        invocation,
    } = echo_submit_and_tick(bytes, stored, input, wal)?;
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
            // A pre-evaluation obstruction leaves no settlement: no outcome
            // (this branch) and no observation.
            assert!(
                echo.host
                    .echo_operation_bounded_read_observation_v1(&submission)
                    .is_none(),
                "an obstructed submission has no observation"
            );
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
        installed,
        grant_identity,
        submission,
        outcome,
        invocation,
    })
}

/// Echo's bounded-read admission policy and the runtime owner's grant for
/// `input`, installed together through the public installer.
fn install_read_admission(echo: &mut Echo, input: &Input) -> Result<[u8; 32], Stop> {
    // The runtime owner's bounded-read grant (C009) and invocation policy,
    // installed together through the public installer. Without the
    // capability the grant holds no `ReadAtoms` (C009 grant B).
    let capabilities = if input.capability {
        vec![EchoBoundedReadCapabilityV1::ReadAtoms]
    } else {
        Vec::new()
    };
    let authorization = if input.outside_aperture {
        EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: echo.head.worldline_id,
            nodes: vec![outside_node()],
        }
    } else {
        EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: echo.head.worldline_id,
        }
    };
    let grant = EchoBoundedReadGrantV1::new(capabilities, vec![authorization])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let grant_identity = grant.identity();
    at(
        Step::EchoAdmission,
        echo.host.install_bounded_read_admission_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                profile_digest(AUTHORITY_PROFILE),
                grant_identity,
                EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
            ),
            grant,
        ),
    )?;
    Ok(grant_identity)
}

/// Admit, install, wrap, submit durably and run `tick_once`.
fn echo_submit_and_tick(
    bytes: Vec<u8>,
    stored: &Stored,
    input: &Input,
    wal: &TrustedRuntimeWalConfig,
) -> Result<Submitted, Stop> {
    let mut echo = echo_host(stored, wal);
    let admitted = at(
        Step::EchoPackageAdmission,
        echo.host
            .admit_echo_operation_package(&admission_policy(&bytes), bytes),
    )?;
    let installed = at(
        Step::EchoInstallation,
        echo.host.install_admitted_echo_operation_package(admitted),
    )?;
    let grant_identity = install_read_admission(&mut echo, input)?;
    let invocation = echo_invocation(&echo, &installed, stored, input, grant_identity);
    let envelope = at(
        Step::EchoEnvelope,
        echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: echo.head },
            invocation.clone(),
        ),
    )?;
    let submission = at(
        Step::EchoSubmission,
        echo.host.app().submit_intent_with_runtime_wal_ack(envelope),
    )?
    .submission_id;
    at(Step::EchoTick, echo.host.tick_once())?;
    Ok(Submitted {
        echo,
        installed,
        grant_identity,
        submission,
        invocation,
    })
}

/// Echo's Ambyte observation: outcome, proposal, reads, charge, and the
/// SHA-256 digest of its canonical encoding. No public accessor exists.
fn echo_observation(reached: &Reached) -> Result<AmbyteObservationV1, Stop> {
    match reached
        .echo
        .host
        .echo_operation_bounded_read_observation_v1(&reached.submission)
    {
        Some(EchoBoundedReadObservationLookupV1::Retained(observation)) => Ok(observation),
        Some(EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained(facts)) => {
            Err(refused(Step::EchoObservation)(&facts))
        }
        None => Err(missing(
            Step::EchoObservation,
            "echo_operation_bounded_read_observation_v1 has no observation for the submission",
        )),
    }
}

/// The oracle's observation in Echo's public types, field by field. Only
/// the shapes a straight-line typed read produces are mapped; any other
/// shape fails the test.
fn oracle_as_echo(oracle: &Observation) -> (AmbyteOutcome, Vec<AmbyteReadDependency>) {
    let outcome = match oracle.outcome() {
        Outcome::Value(OValue::Bytes(bytes)) => {
            AmbyteOutcome::Value(AmbyteValue::Bytes(bytes.clone()))
        }
        Outcome::Failures(occurrences) => {
            let [occurrence] = occurrences.as_slice() else {
                panic!("one failure occurrence, got {occurrences:?}")
            };
            assert!(
                occurrence.id.path.is_empty() && occurrence.id.iters.is_empty(),
                "a top-level occurrence"
            );
            let code = match &occurrence.code {
                FailureCode::Missing => AmbyteFailureCode::Missing,
                FailureCode::WrongType => AmbyteFailureCode::WrongType,
                FailureCode::TooLarge => AmbyteFailureCode::TooLarge,
                FailureCode::Require => AmbyteFailureCode::Require,
                other => panic!("no typed-read failure code {other:?}"),
            };
            AmbyteOutcome::Failure(AmbyteFailureOccurrence::new(
                AmbyteInstanceIdentity::top_level(u64::from(occurrence.id.site.0)),
                code,
            ))
        }
        other => panic!("no comparable observation for {other:?}"),
    };
    let address = |a: &TypedAddress| AmbyteTypedAddress::new(a.warp.0, a.node.0, a.ty.0);
    let reads = oracle
        .reads()
        .iter()
        .map(|dep| match dep {
            ReadDep::Atom(a) => AmbyteReadDependency::Atom(address(a)),
            ReadDep::AtomAbsent(a) => AmbyteReadDependency::AtomAbsent(address(a)),
            other => panic!("a typed read makes no {other:?} dependency"),
        })
        .collect();
    (outcome, reads)
}

/// Conditions 2 and 3: the whole observation and its digest are equal, and
/// `C_oracle = C_Echo = C_specified <= U <= B`. The oracle's digest is over the
/// canonical encoding of all four parts, so digest equality is equality of
/// the whole observation.
fn compare(
    oracle: &Observation,
    echo: &AmbyteObservationV1,
    specified: u64,
    u_compiler: u64,
    budget: u64,
) {
    let (outcome, reads) = oracle_as_echo(oracle);
    assert_eq!(echo.outcome(), &outcome, "outcome");
    assert!(oracle.proposal().is_empty(), "the oracle proposes nothing");
    assert_eq!(echo.reads(), reads.as_slice(), "reads");
    assert_eq!(oracle.charge(), specified, "C_oracle = C_specified");
    assert_eq!(echo.charge(), specified, "C_Echo = C_specified");
    // Echo's digest is SHA-256 of its encoding; the oracle's is SHA-256 of
    // its own, independent encoding (it exposes no encoding bytes). Equal
    // digests are equal encodings.
    assert_eq!(
        hex(&echo.digest()),
        hex(&Sha256::digest(echo.encode())),
        "Echo's digest is SHA-256 of its encoding"
    );
    assert_eq!(
        hex(&echo.digest()),
        hex(&oracle.observation_digest()),
        "SHA-256 observation digests"
    );
    assert!(specified <= u_compiler, "C <= U_compiler");
    assert!(u_compiler <= budget, "U_compiler <= B");
}

/// The Action outcome a value or a language failure settles as: a commit,
/// or the terminal `Failed` record carrying the same observation bytes.
fn require_settled(reached: &Reached, decision: &Decision, echo: &AmbyteObservationV1) -> Part {
    match (&reached.outcome, decision) {
        (EchoOperationActionOutcomeV1::Committed(_), Decision::Committed) => Ok(()),
        (EchoOperationActionOutcomeV1::BoundedRead(result), Decision::Failed) => {
            match result.arm() {
                EchoOperationBoundedReadArmV1::Failed { observation, .. } => {
                    assert_eq!(
                        hex(observation),
                        hex(&echo.encode()),
                        "the Failed record's observation"
                    );
                    Ok(())
                }
                other => Err(refused(Step::EchoOutcome)(other)),
            }
        }
        (other, _) => Err(refused(Step::EchoOutcome)(other)),
    }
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
    // Echo first: the oracle reads the exact invocation bytes Echo admitted.
    let reached = echo_drive(stored, input, &memory_wal())?;
    let case = oracle_case(&t, &reached.invocation, 0);
    case.declarations();
    let inv = case.invocation;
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
    let echo = echo_observation(&reached)?;
    require_settled(&reached, decision, &echo)?;
    compare(
        &obs,
        &echo,
        specified,
        t.claimed_bound.target_ir.units,
        case.budget,
    );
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
    let reached = echo_drive(&stored, &input, &memory_wal())?;
    let case = oracle_case(&t, &reached.invocation, 0);
    case.declarations();
    let inv = case.invocation;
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
    // A violation has no observation (C007 Table 45; specification 4.3): the
    // outcome is the terminal violation of #1087, the oracle's structured
    // fields (capability, charge 0), no reads, no proposal. Digests are not
    // compared.
    let EchoOperationActionOutcomeV1::Violated(result) = &reached.outcome else {
        return Err(refused(Step::EchoOutcome)(&reached.outcome));
    };
    // Field by field against the oracle's violation for the same plan: the
    // oracle's capability, mapped into Echo's code, and nothing else (the
    // violation carries no charge, reads or proposal).
    let Outcome::Violation(Violation::CapabilityNotGranted(oracle_capability)) = obs.outcome()
    else {
        panic!("the oracle's violation")
    };
    let expected_capability = match oracle_capability {
        Capability::ReadAtoms => EchoOperationViolationCapabilityV1::ReadAtoms,
        other => panic!("not a typed-read capability: {other:?}"),
    };
    assert_eq!(
        result.violation(),
        &EchoOperationViolationV1::CapabilityNotGranted {
            capability: expected_capability
        },
        "Echo's violation equals the oracle's"
    );
    // The charge: the specification's TA-Cap comparison requires "charge 0"
    // of each runtime (TA-Viol: every violation other than F5 reports 0).
    // Echo reports it through the public `EchoOperationViolationV1::charge`,
    // which it computes from the recorded violation; the oracle's is its
    // observation's charge.
    assert_eq!(
        (
            result.violation().charge(),
            obs.reads().len(),
            obs.proposal().len()
        ),
        (obs.charge(), 0, 0),
        "Echo's violation charge equals the oracle's"
    );
    assert_eq!(result.violation().charge(), 0, "TA-Viol: charge 0");
    // The unit aborts: no commit; the parent and frontier are those of an
    // untouched host.
    assert_eq!(
        echo_basis(&reached.echo),
        echo_basis(&echo_host(&stored, &memory_wal())),
        "the parent and frontier are unchanged"
    );
    assert!(
        reached
            .echo
            .host
            .echo_operation_bounded_read_observation_v1(&reached.submission)
            .is_none(),
        "a violation has no reads, proposal or charge record"
    );
    Ok(())
}

fn entry_mut<'a>(value: &'a mut Cbor, key: &str) -> &'a mut Cbor {
    let Cbor::Map(entries) = value else {
        panic!("a map")
    };
    let (_, found) = entries
        .iter_mut()
        .find(|(name, _)| *name == text(key))
        .unwrap_or_else(|| panic!("no field {key}"));
    found
}

fn embedded_mut(parent: &mut Cbor, key: &str) -> Cbor {
    let Cbor::Bytes(bytes) = entry_mut(parent, key).clone() else {
        panic!("{key} is bytes")
    };
    decode_canonical_cbor_v1(&bytes).unwrap_or_else(|e| panic!("{e:?}"))
}

/// `{tariff, units}` as C005 carries a bound.
fn bound_record(units: u64) -> Cbor {
    record([
        ("tariff", text(AMBYTE_TARIFF_2)),
        ("units", Cbor::Integer(units.into())),
    ])
}

/// The retained package with both bound fields (the intent's `semanticBound`
/// and the top-level `semantic_bound`) set to `units` and the Core, target IR
/// and closure identities recomputed: the bytes a compiler and lowerer that
/// computed `units` would have produced. No byte is edited by hand.
fn package_with_bound(units: u64) -> Vec<u8> {
    package_with_bounds(units, units)
}

/// [`package_with_bound`] with the intent's `semanticBound` (`embedded`) and
/// the top-level `semantic_bound` (`top`) set separately.
fn package_with_bounds(embedded: u64, top: u64) -> Vec<u8> {
    let mut root = decode_canonical_cbor_v1(&package()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut program = embedded_mut(&mut root, "program");
    let core = embedded_mut(&mut program, "core_artifact");
    let mut target = embedded_mut(&mut program, "target_ir_artifact");
    let Cbor::Map(intents) = entry_mut(&mut target, "intents") else {
        panic!("intents")
    };
    for (_, intent) in intents.iter_mut() {
        *entry_mut(intent, "semanticBound") = bound_record(embedded);
    }
    let core_identity = digest_canonical_value_bytes_v1("edict.core.module/v1", &core)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let target_identity = digest_canonical_value_bytes_v1("edict.target-ir.artifact/v1", &target)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let encoded_target = encode_canonical_cbor_v1(&target).unwrap_or_else(|e| panic!("{e:?}"));
    *entry_mut(&mut program, "target_ir_artifact") = Cbor::Bytes(encoded_target);
    let encoded_program = encode_canonical_cbor_v1(&program).unwrap_or_else(|e| panic!("{e:?}"));
    *entry_mut(&mut root, "program") = Cbor::Bytes(encoded_program);
    let closure = entry_mut(&mut root, "semantic_closure");
    *entry_mut(closure, "target_ir_identity") = Cbor::Bytes(target_identity.to_vec());
    *entry_mut(closure, "core_identity") = Cbor::Bytes(core_identity.to_vec());
    *entry_mut(&mut root, "semantic_bound") = bound_record(top);
    encode_canonical_cbor_v1(&root).unwrap_or_else(|e| panic!("{e:?}"))
}

/// An artificially low `U` is a violation, not an outcome (#1085, option 3).
///
/// Ordinary run: Echo's calculation gives `U`, and a package whose two bound
/// fields carry `U - 1` (identities recomputed) is refused at admission or
/// installation (C008): the ordinary run rejects unequal independent bounds.
/// The oracle's violation for `U - 1` at `n = M` is asserted here too.
///
/// Mutation run: `scripts/ambyte-w9-low-u-mutation.sh` removes the guard's
/// price from the shared calculation in a scratch copy, so the calculation
/// gives `U - 1`. That is mutation evidence of runtime detection of an
/// under-bound defect, never normal conformance evidence.
fn low_u_violation() -> Part {
    let stored = Stored::Document(vec![b'a'; usize::try_from(M).unwrap_or(0)]);
    let t = oracle_translation()?;
    let ctx =
        AdmittedContext::with_bound_unchecked(read_grant(), versions(), Tariff::ambyte_v2(), U_LOW);
    let inv = oracle_invocation(&t, &Input::new(b"hello"), 0);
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
    assert!(obs.reads().is_empty(), "a violation has no reads");
    assert!(obs.proposal().is_empty(), "a violation has no proposal");
    let (_, _, calculated) = calculated_bound()?;
    // The mode is set only by `scripts/ambyte-w9-low-u-mutation.sh`. In that
    // mode the test must PROVE the mutation's effect; with the guard's price
    // intact it fails, so the mutation job cannot pass on the ordinary path.
    if std::env::var_os("W9_LOW_U_MUTATION").is_some() {
        return low_u_mutation_run(&stored, obs.outcome(), calculated.units);
    }
    assert_eq!(
        calculated.units, U,
        "the ordinary run uses the specified calculation"
    );
    // Echo's specific comparison of C008 U1, for each carried field alone and
    // for both: embedded first, so a package whose only fault is the
    // top-level field proves that field is checked on its own.
    for (embedded, top, field) in [
        (U_LOW, U_LOW, "Embedded"),
        (U_LOW, U, "Embedded"),
        (U, U_LOW, "Package"),
    ] {
        let refusal = echo_drive_package(
            package_with_bounds(embedded, top),
            &stored,
            &Input::new(b"hello"),
            &memory_wal(),
        );
        match refusal {
            Err(stop)
                if matches!(stop.at, Step::EchoPackageAdmission | Step::EchoInstallation)
                    && stop.error.contains("SemanticBoundMismatch")
                    && stop.error.contains(&format!("field: {field}")) => {}
            Err(stop) => panic!(
                "bounds (embedded {embedded}, package {top}) were not refused as a {field} mismatch: {stop}"
            ),
            Ok(reached) => panic!(
                "bounds (embedded {embedded}, package {top}) were installed and ran: {:?}",
                reached.outcome
            ),
        }
    }
    Ok(())
}

/// The mutation run's half (#1085 option 3), run only in mutation mode. It
/// proves the effect, not merely that the source changed: (a) the shared
/// calculation gives `M + 7`; (b) the package rebuilt from it INSTALLS; (c)
/// `tick_once` produces `Violated(ChargeExceedsBound { M + 8, M + 7 })`, with
/// the fields of the oracle's violation for the same plan.
fn low_u_mutation_run(stored: &Stored, oracle: &Outcome, calculated: u64) -> Part {
    assert_eq!(
        calculated,
        M + 7,
        "(a) mutation mode, but the calculation is not the mutated M + 7: the guard's price is intact"
    );
    let Outcome::Violation(Violation::ChargeExceedsBound { charge, bound }) = oracle else {
        panic!("the oracle's violation: {oracle:?}")
    };
    assert_eq!((*charge, *bound), (M + 8, M + 7), "the oracle's fields");
    let input = Input {
        budget: calculated,
        ..Input::new(b"hello")
    };
    let reached = match echo_drive_package(
        package_with_bound(calculated),
        stored,
        &input,
        &memory_wal(),
    ) {
        Err(stop) if matches!(stop.at, Step::EchoPackageAdmission | Step::EchoInstallation) => {
            panic!("(b) the rewritten package must install: {stop}")
        }
        other => other?,
    };
    // The oracle again, on the exact invocation bytes Echo admitted
    // (flyingrobots/echo#1114): the same violation.
    let t = oracle_translation()?;
    let ctx =
        AdmittedContext::with_bound_unchecked(read_grant(), versions(), Tariff::ambyte_v2(), U_LOW);
    let case = oracle_case(&t, &reached.invocation, 0);
    case.declarations();
    let again = ambyte_oracle::evaluate(
        &t.plan,
        &case.invocation,
        &ctx,
        &oracle_basis(stored),
        &MemoryIntrinsics,
        &mut Standard::Source,
    );
    assert_eq!(
        again.outcome(),
        oracle,
        "the oracle on Echo's admitted bytes"
    );
    let EchoOperationActionOutcomeV1::Violated(result) = &reached.outcome else {
        return Err(refused(Step::EchoOutcome)(&reached.outcome));
    };
    // Echo's completed charge and admitted bound, equal to the oracle's;
    // violation digests are not compared (4.3).
    assert_eq!(
        result.violation(),
        &EchoOperationViolationV1::ChargeExceedsBound {
            charge: *charge,
            bound: *bound
        },
        "(c) Echo's violation equals the oracle's"
    );
    assert!(
        reached
            .echo
            .host
            .echo_operation_bounded_read_observation_v1(&reached.submission)
            .is_none(),
        "a violation has no reads and no proposal"
    );
    Ok(())
}

/// A stale basis is refused before it is evaluated (narrower v0 form, owner
/// ruling on #1056), and a fresh peer in the same tick commits.
fn stale_basis_refused() -> Part {
    let stored = Stored::Document(b"alpha".to_vec());
    let input = Input::new(b"alpha");
    let t = oracle_translation()?;
    let ctx = oracle_admit(&t)?;
    let mut reached = echo_drive(&stored, &input, &memory_wal())?;
    // Echo: one read commits and advances the parent; the same
    // compiler-produced read, built on the OLD basis, is then submitted
    // through the public path and ticked.
    // The basis the stale reads are built on: an untouched host's, before
    // any commit moves the parent (the same world as the one `echo_drive`
    // builds its first read on).
    let old_basis = echo_basis_identity(&echo_host(&stored, &memory_wal()));
    require_committed_read(&reached)?;
    assert_ne!(
        echo_basis_identity(&reached.echo),
        old_basis,
        "the commit moved the public basis"
    );
    // Submit BOTH before the next tick: one on the OLD basis (only
    // `semantic_budget` changes, U + 1, so it is not the ingress duplicate of
    // the committed one) and one built on the CURRENT basis, which the first
    // commit advanced. One tick settles both, as the oracle's does.
    let mut stale =
        decode_canonical_cbor_v1(&reached.invocation).unwrap_or_else(|e| panic!("{e:?}"));
    let Cbor::Map(entries) = &mut stale else {
        panic!("the invocation is a map")
    };
    for (key, value) in entries.iter_mut() {
        if *key == text("semantic_budget") {
            *value = record([
                ("tariff", text(AMBYTE_TARIFF_2)),
                ("units", Cbor::Integer((U + 1).into())),
            ]);
        }
    }
    // The same stale read again, but addressing a node OUTSIDE its declared
    // aperture (and a third budget, so it is no duplicate of either): were it
    // evaluated, it would stop as `ReadOutsideAperture` (tag 8, see
    // `read_outside_aperture`). The stale check precedes evaluation, so its
    // published record must be `RefusedStale` instead.
    let mut stale_outside = stale.clone();
    let Cbor::Map(entries) = &mut stale_outside else {
        panic!("the invocation is a map")
    };
    for (key, value) in entries.iter_mut() {
        if *key == text("semantic_budget") {
            *value = record([
                ("tariff", text(AMBYTE_TARIFF_2)),
                ("units", Cbor::Integer((U + 2).into())),
            ]);
        }
        if *key == text("read_aperture") {
            *value = Cbor::Array(vec![record([
                ("node_id", Cbor::Bytes(ids().outside.to_vec())),
                ("warp_id", Cbor::Bytes(ids().warp.to_vec())),
            ])]);
        }
    }
    let stale_outside =
        encode_canonical_cbor_v1(&stale_outside).unwrap_or_else(|e| panic!("{e:?}"));
    let stale = encode_canonical_cbor_v1(&stale).unwrap_or_else(|e| panic!("{e:?}"));
    let fresh = echo_invocation(
        &reached.echo,
        &reached.installed,
        &stored,
        &input,
        reached.grant_identity,
    );
    let head = reached.echo.head;
    let host = &mut reached.echo.host;
    let mut submit = |bytes: Vec<u8>| -> Result<[u8; 32], Stop> {
        let envelope = at(
            Step::EchoEnvelope,
            echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes),
        )?;
        Ok(at(
            Step::EchoSubmission,
            host.app().submit_intent_with_runtime_wal_ack(envelope),
        )?
        .submission_id)
    };
    let (stale_bytes, fresh_bytes) = (stale.clone(), fresh.clone());
    // The oracle's tick over the exact stale and fresh bytes Echo is given:
    // the stale one on the old basis (1), the fresh one on the current (0).
    let stale_case = oracle_case(&t, &stale_bytes, 1);
    let fresh_case = oracle_case(&t, &fresh_bytes, 0);
    stale_case.declarations();
    fresh_case.declarations();
    let (report, evaluated) = oracle_tick_recorded(
        &t,
        &ctx,
        &[
            (stale_case.invocation, stored.clone()),
            (fresh_case.invocation, stored.clone()),
        ],
    )?;
    let decisions = report.decisions;
    // Refused before evaluation: the evaluator was never called for the
    // stale intent (sequence 0), only for its fresh peer (sequence 1).
    assert_eq!(evaluated, [1], "the oracle evaluated only the fresh intent");
    require_decision(decisions.get(&0), &Decision::RefusedStale)?;
    require_decision(decisions.get(&1), &Decision::Committed)?;
    let submission = submit(stale)?;
    let fresh_submission = submit(fresh)?;
    let outside_submission = submit(stale_outside.clone())?;
    at(Step::EchoTick, host.tick_once())?;
    // The fresh peer committed in the same tick (the oracle's decision 1).
    let fresh_outcome = host
        .echo_operation_action_outcome_v1(&fresh_submission)
        .cloned();
    if !matches!(
        fresh_outcome,
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ) {
        return Err(refused(Step::EchoOutcome)(&fresh_outcome));
    }
    // Public counterparts of #1211's `stale_candidate_does_not_reach_evaluation`
    // (`bounded_read_tick_tests.rs`): the refusal is C016 tag 5
    // `RefusedStale`; it has no observation (that test's
    // `prepared.observation().is_none()`, here the public observation route
    // and `observation_bytes`); and it carries the fresh peer's commit
    // coordinate, so the batch authority assigned it no member slot or
    // reservation. Its `calls == 0` (the evaluator never ran) has no public
    // counter and this part does not prove it: that invariant is the
    // internal test's. What this part shows publicly is refusal PRECEDENCE
    // in the published outcome: a stale read that would stop at the aperture
    // if it were evaluated is published as `RefusedStale`, not as
    // `ReadOutsideAperture`. No public API reports key coverage or
    // reservations for a submission; the arm carries none by type.
    if let Some(kind) = host.echo_operation_action_admission_obstruction_v1(&submission) {
        return Err(refused(Step::EchoAdmission)(&kind));
    }
    let outcome = host.echo_operation_action_outcome_v1(&submission).cloned();
    let Some(EchoOperationActionOutcomeV1::BoundedRead(result)) = outcome else {
        return Err(refused(Step::EchoOutcome)(&outcome));
    };
    let EchoOperationBoundedReadArmV1::RefusedStale { invocation_id, .. } = result.arm() else {
        return Err(refused(Step::EchoOutcome)(result.arm()));
    };
    // The record names the STALE read: the invocation identity is the
    // domain-framed BLAKE3 of the canonical bytes submitted (C006), and is
    // not the fresh peer's.
    assert_eq!(
        invocation_id.as_hash(),
        invocation_identity(&stale_bytes),
        "the RefusedStale record names the stale invocation"
    );
    assert_ne!(
        invocation_id.as_hash(),
        invocation_identity(&fresh_bytes),
        "and not the fresh peer's"
    );
    // In a unit with a committing peer the stale record is published under
    // that unit's commit decision coordinate (a lone stale read would carry
    // an `Attempt` coordinate): the commit the fresh peer made.
    let Some(EchoOperationActionOutcomeV1::Committed(fresh_receipt)) = &fresh_outcome else {
        return Err(refused(Step::EchoOutcome)(&fresh_outcome));
    };
    let Some(EchoOperationActionCoordinateV1::Commit(stale_coordinate)) = result.coordinate()
    else {
        panic!(
            "a stale read in a committing unit carries the Commit coordinate: {:?}",
            result.coordinate()
        )
    };
    assert_eq!(
        stale_coordinate.commit_id(),
        fresh_receipt.commit_id(),
        "the stale record carries the fresh peer's commit"
    );
    assert!(
        host.echo_operation_bounded_read_observation_v1(&submission)
            .is_none(),
        "a stale read has no observation"
    );
    // The public observable of "refused before keys or capacity": the
    // published record of each stale read is the `RefusedStale` arm, which by
    // type holds only the invocation and basis identities (no observation, no
    // coverage evidence, no digests of an evaluated input), and its
    // observation accessor is empty.
    assert!(
        result.arm().observation_bytes().is_none(),
        "the RefusedStale arm carries no observation bytes"
    );
    // Refusal precedence: the stale read that would have stopped at the
    // aperture if evaluated is published as `RefusedStale`, naming its own
    // invocation and the submitted old basis, and not as
    // `ReadOutsideAperture`. That the evaluator is not called at all is the
    // internal `stale_candidate_does_not_reach_evaluation` (`calls == 0`).
    if let Some(kind) = host.echo_operation_action_admission_obstruction_v1(&outside_submission) {
        return Err(refused(Step::EchoAdmission)(&kind));
    }
    let outside_outcome = host
        .echo_operation_action_outcome_v1(&outside_submission)
        .cloned();
    let Some(EchoOperationActionOutcomeV1::BoundedRead(outside)) = outside_outcome else {
        return Err(refused(Step::EchoOutcome)(&outside_outcome));
    };
    let EchoOperationBoundedReadArmV1::RefusedStale {
        invocation_id: outside_id,
        evaluation_basis_id: outside_basis,
    } = outside.arm()
    else {
        return Err(refused(Step::EchoOutcome)(outside.arm()));
    };
    let EchoOperationBoundedReadArmV1::RefusedStale {
        evaluation_basis_id: stale_basis,
        ..
    } = result.arm()
    else {
        return Err(refused(Step::EchoOutcome)(result.arm()));
    };
    assert_eq!(
        outside_id.as_hash(),
        invocation_identity(&stale_outside),
        "the second RefusedStale names the stale read that addressed outside its aperture"
    );
    assert_eq!(
        *stale_basis, old_basis,
        "the first stale record names the submitted old basis"
    );
    assert_eq!(
        *outside_basis, old_basis,
        "the second stale record names the submitted old basis"
    );
    assert!(outside.arm().observation_bytes().is_none());
    assert!(
        host.echo_operation_bounded_read_observation_v1(&outside_submission)
            .is_none(),
        "no observation was produced for it"
    );
    // Stale before evaluation's first act. The specification decides the
    // capability violation "for the whole plan before any step fires": it is
    // the first act of evaluation. Replace the grant with one that LACKS
    // `ReadAtoms`, then submit the read on the OLD basis and, as
    // calibration, the same read on the CURRENT basis, in one tick. The
    // current-basis read is evaluated and published
    // `Violated(CapabilityNotGranted)`; the old-basis read is published
    // `RefusedStale`, anchored to the submitted old basis, with no
    // observation. This public witness shows the published outcome: the
    // stale refusal takes precedence over evaluation's first act. It cannot
    // show call order (an evaluate-and-discard regression would pass it);
    // that the evaluator is never called is witnessed inside Echo by
    // `stale_candidate_does_not_reach_evaluation` (`calls == 0`).
    let lacking = EchoBoundedReadGrantV1::new(
        Vec::new(),
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: head.worldline_id,
        }],
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let lacking_identity = lacking.identity();
    at(
        Step::EchoAdmission,
        reached.echo.host.install_bounded_read_admission_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                profile_digest(AUTHORITY_PROFILE),
                lacking_identity,
                EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
            ),
            lacking,
        ),
    )?;
    // The stale read of the first stale submission, naming the lacking
    // grant and a fresh budget (U + 3) so it duplicates no earlier intent.
    let mut stale_lacking =
        decode_canonical_cbor_v1(&stale_bytes).unwrap_or_else(|e| panic!("{e:?}"));
    let Cbor::Map(entries) = &mut stale_lacking else {
        panic!("the invocation is a map")
    };
    for (key, value) in entries.iter_mut() {
        if *key == text("semantic_budget") {
            *value = record([
                ("tariff", text(AMBYTE_TARIFF_2)),
                ("units", Cbor::Integer((U + 3).into())),
            ]);
        }
        if *key == text("authority_grant_identity") {
            *value = Cbor::Bytes(lacking_identity.to_vec());
        }
    }
    let stale_lacking =
        encode_canonical_cbor_v1(&stale_lacking).unwrap_or_else(|e| panic!("{e:?}"));
    let current_lacking = echo_invocation(
        &reached.echo,
        &reached.installed,
        &stored,
        &input,
        lacking_identity,
    );
    let host = &mut reached.echo.host;
    let mut submit = |bytes: Vec<u8>| -> Result<[u8; 32], Stop> {
        let envelope = at(
            Step::EchoEnvelope,
            echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes),
        )?;
        Ok(at(
            Step::EchoSubmission,
            host.app().submit_intent_with_runtime_wal_ack(envelope),
        )?
        .submission_id)
    };
    let stale_lacking_submission = submit(stale_lacking.clone())?;
    let current_lacking_submission = submit(current_lacking)?;
    at(Step::EchoTick, host.tick_once())?;
    let host = &reached.echo.host;
    let current_outcome = host
        .echo_operation_action_outcome_v1(&current_lacking_submission)
        .cloned();
    let Some(EchoOperationActionOutcomeV1::Violated(violated)) = current_outcome else {
        return Err(refused(Step::EchoOutcome)(&current_outcome));
    };
    assert_eq!(
        violated.violation(),
        &EchoOperationViolationV1::CapabilityNotGranted {
            capability: EchoOperationViolationCapabilityV1::ReadAtoms
        },
        "calibration: on the current basis the read violates the capability"
    );
    let stale_outcome = host
        .echo_operation_action_outcome_v1(&stale_lacking_submission)
        .cloned();
    let Some(EchoOperationActionOutcomeV1::BoundedRead(stale_result)) = stale_outcome else {
        return Err(refused(Step::EchoOutcome)(&stale_outcome));
    };
    let EchoOperationBoundedReadArmV1::RefusedStale {
        invocation_id: lacking_id,
        evaluation_basis_id: lacking_basis,
    } = stale_result.arm()
    else {
        return Err(refused(Step::EchoOutcome)(stale_result.arm()));
    };
    assert_eq!(
        lacking_id.as_hash(),
        invocation_identity(&stale_lacking),
        "the RefusedStale record names the stale read that lacks the capability"
    );
    assert_eq!(
        *lacking_basis, old_basis,
        "anchored to the submitted old basis"
    );
    assert!(stale_result.arm().observation_bytes().is_none());
    assert!(
        host.echo_operation_bounded_read_observation_v1(&stale_lacking_submission)
            .is_none(),
        "no observation"
    );
    Ok(())
}

/// The first read of a case committed.
fn require_committed_read(reached: &Reached) -> Part {
    match &reached.outcome {
        EchoOperationActionOutcomeV1::Committed(_) => Ok(()),
        other => Err(refused(Step::EchoOutcome)(other)),
    }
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

/// Echo refuses the submission at `B = U - 1` at admission, before
/// evaluation, with a WAL: no settlement, outcome or observation exists for
/// it. That the refusal is terminal is `b_below_u_refusal_is_terminal`.
fn refuses_at_b_below_u() -> Part {
    let mut input = Input::new(b"alpha");
    input.budget = U - 1;
    // C005: `U <= B` is checked at public invocation admission, before
    // evaluation; `B = U - 1` is refused as `SemanticBudgetExceeded`.
    match echo_drive(&Stored::Document(b"alpha".to_vec()), &input, &memory_wal()) {
        Err(stop) if stop.at == Step::EchoAdmission && stop.error == "SemanticBudgetExceeded" => {
            Ok(())
        }
        Err(stop) => Err(stop),
        Ok(reached) => Err(refused(Step::EchoOutcome)(&reached.outcome)),
    }
}

fn embedded(value: &Cbor, key: &str) -> Option<Cbor> {
    match field(value, key)? {
        Cbor::Bytes(bytes) => decode_canonical_cbor_v1(&bytes).ok(),
        other => Some(other),
    }
}

/// The package, its intent, and the bound Echo's one calculation gives for
/// them. In the labelled mutation run (#1085 option 3) this calculation is
/// the mutated one.
fn calculated_bound() -> Result<(Cbor, Cbor, echo_edict_semantic_bound::SemanticBound), Stop> {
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
    let calculated = at(
        Step::EchoBound,
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core),
    )?;
    Ok((root, intent, calculated))
}

/// Condition 6: the oracle's calculation, Echo's one calculation, and the
/// compiler's value carried in the package agree on `U`.
fn u_agreement() -> Part {
    // Condition 5, the LOWERER: its public lowering function, given the
    // compiler-produced target IR (with the compiler's `semanticBound`),
    // emits a package whose `semantic_bound` is `U` now.
    let lowered: Cbor = decode_canonical_cbor_v1(&verifier_run::lower_package(&package()))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        field(&lowered, "semantic_bound"),
        Some(record([
            ("units", Cbor::Integer(U.into())),
            ("tariff", text(AMBYTE_TARIFF_2)),
        ])),
        "U_lowerer (emitted by running the lowerer)"
    );
    let verdict = verifier_run::verify_package(package());
    // Condition 5, the VERIFIER: Echo's verifier component logic
    // (`echo_edict_provider_verifier::verify`) recomputes `U` over the
    // package's own closure and compares it with both carried fields.
    // `verify_reporting_bound` is that one path and returns the number it
    // recomputed, so the accepted package's `U` is read from the verifier
    // itself, not inferred from its verdict.
    assert_eq!(
        verdict,
        verifier_run::Verdict::Accepted {
            recomputed: Some((AMBYTE_TARIFF_2.to_owned(), U)),
        },
        "U_verifier: the verifier accepts the retained package and reports the \
         bound it recomputed"
    );
    // Its specific refusal of the embedded field's mismatch (the bound
    // comparison, after the relation audit passed) when the package carries
    // `U - 1` in both fields: any other verdict, such as a broken identity or
    // a missing report, fails here.
    assert_eq!(
        verifier_run::verify_package(package_with_bound(U_LOW)),
        verifier_run::Verdict::Refused {
            subject: Some("semanticBound".to_owned()),
            codes: vec!["echo.provider.semantic-bound-mismatch-embedded".to_owned()],
        },
        "the verifier refuses a package carrying U - 1"
    );
    let t = oracle_translation()?;
    assert_eq!(oracle_admit(&t)?.static_bound(), U, "U_oracle");
    let (root, intent, echo) = calculated_bound()?;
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

/// The refusal `B = U - 1` must carry: `SemanticBudgetExceeded`, C016 tag 10
/// code 13.
const BUDGET_REFUSAL: EchoOperationInvocationAdmissionErrorKind =
    EchoOperationInvocationAdmissionErrorKind::SemanticBudgetExceeded;

/// The `B = U - 1` refusal is terminal (flyingrobots/echo#1141; ruling C007
/// M5, activated by flyingrobots/echo#1073). On a filesystem WAL, admission
/// refuses the read `SemanticBudgetExceeded` (tag 10 code 13) and the
/// refusal is terminal. It stays terminal and unsettled through a further
/// `tick_once`, a later installation of the admission policy (which requeues
/// a refusal that is not terminal) and its next pass, and a fresh host
/// reopened on the same WAL, before and after it installs the package and
/// policy again and runs a pass.
///
/// The oracle has no refusal to compare (specification §4.3: a violation
/// negative is compared by outcome identity and charge rule). Its admission
/// does not check the delegated budget (oracle `context.rs`, "It does not
/// check ... the delegated budget"), so the comparison is of the charge
/// rule: the oracle's static bound is `U`, which `B` falls short of by one,
/// and Echo evaluates nothing, so neither side has an observation or charge.
fn b_below_u_refusal_is_terminal() -> Part {
    let dir = fresh_dir("w9-terminal-refusal");
    let result = b_below_u_refusal_is_terminal_in(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn b_below_u_refusal_is_terminal_in(dir: &std::path::Path) -> Part {
    let mut input = Input::new(b"alpha");
    input.budget = U - 1;
    let t = oracle_translation()?;
    let bound = oracle_admit(&t)?.static_bound();
    assert_eq!(bound, U, "the oracle's static bound");
    assert!(input.budget < bound, "B is below the oracle's bound");

    let wal = TrustedRuntimeWalConfig::filesystem(dir);
    let stored = Stored::Document(b"alpha".to_vec());
    let Submitted {
        mut echo,
        submission,
        ..
    } = echo_submit_and_tick(package(), &stored, &input, &wal)?;
    require_terminal_refusal(&echo, &submission, Step::EchoAdmission)?;

    at(Step::EchoTick, echo.host.tick_once())?;
    require_terminal_refusal(&echo, &submission, Step::EchoTick)?;

    install_read_admission(&mut echo, &input)?;
    at(Step::EchoTick, echo.host.tick_once())?;
    require_terminal_refusal(&echo, &submission, Step::EchoInstallation)?;
    drop(echo);

    let mut reopened = echo_host(&stored, &wal);
    require_terminal_refusal(&reopened, &submission, Step::EchoReopen)?;
    let bytes = package();
    let admitted = at(
        Step::EchoPackageAdmission,
        reopened
            .host
            .admit_echo_operation_package(&admission_policy(&bytes), bytes),
    )?;
    at(
        Step::EchoInstallation,
        reopened
            .host
            .install_admitted_echo_operation_package(admitted),
    )?;
    install_read_admission(&mut reopened, &input)?;
    at(Step::EchoTick, reopened.host.tick_once())?;
    require_terminal_refusal(&reopened, &submission, Step::EchoReopen)
}

/// `submission` is refused [`BUDGET_REFUSAL`] at admission, the refusal is
/// terminal, and nothing settled: no outcome and no observation.
fn require_terminal_refusal(echo: &Echo, submission: &[u8; 32], step: Step) -> Part {
    if let Some(outcome) = echo.host.echo_operation_action_outcome_v1(submission) {
        return Err(refused(step)(outcome));
    }
    assert!(
        echo.host
            .echo_operation_bounded_read_observation_v1(submission)
            .is_none(),
        "a refused submission has no observation"
    );
    match echo
        .host
        .echo_operation_action_admission_obstruction_v1(submission)
    {
        Some(BUDGET_REFUSAL) => {}
        other => return Err(refused(step)(&other)),
    }
    if echo
        .host
        .echo_operation_action_admission_refusal_is_terminal_v1(submission)
    {
        Ok(())
    } else {
        Err(Stop {
            at: step,
            error: format!("{BUDGET_REFUSAL:?} is not terminal"),
        })
    }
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
    let dir = fresh_dir("w9-commit-and-reopen");
    let result = commit_and_reopen_in(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// A new directory of this invocation alone for a filesystem WAL: the part
/// test and the aggregate test may run in parallel, and each removes only
/// its own.
fn fresh_dir(label: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{label}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    dir
}

fn commit_and_reopen_in(dir: &std::path::Path) -> Part {
    let wal = TrustedRuntimeWalConfig::filesystem(dir);
    let stored = Stored::Document(b"alpha".to_vec());
    let reached = echo_drive(&stored, &Input::new(b"alpha"), &wal)?;
    if !matches!(reached.outcome, EchoOperationActionOutcomeV1::Committed(_)) {
        return Err(refused(Step::EchoOutcome)(&reached.outcome));
    }
    let Reached {
        echo,
        submission,
        outcome,
        ..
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

/// BLAKE3 with a domain, the input's length as 8 little-endian bytes, and the
/// input (C016 Table 69 recipe for tag 8's input digest).
fn framed_digest(domain: &[u8], input: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(input.len() as u64).to_le_bytes());
    hasher.update(input);
    *hasher.finalize().as_bytes()
}

/// A read of an address OUTSIDE the grant's authorized aperture (ruling C007,
/// `ReadOutsideAperture`; C016 tag 8). The grant authorizes exactly one node
/// and the invocation declares that aperture, which admission accepts; its
/// application input addresses another node, so evaluation stops before the
/// read. Echo publishes the terminal record with the stopped address, no
/// observation and no commit. The oracle does not model this stop: C007 makes
/// it a host obstruction, "neither an Ambyte observation nor a coverage
/// refusal", so there is no oracle outcome to compare and none is invented.
fn read_outside_aperture() -> Part {
    let stored = Stored::Document(b"alpha".to_vec());
    let mut input = Input::new(b"alpha");
    input.outside_aperture = true;
    let reached = echo_drive(&stored, &input, &memory_wal())?;
    let EchoOperationActionOutcomeV1::BoundedRead(result) = &reached.outcome else {
        return Err(refused(Step::EchoOutcome)(&reached.outcome));
    };
    let EchoOperationBoundedReadArmV1::ReadOutsideAperture {
        invocation_id,
        input_digest,
        aperture_digest,
        address,
        ..
    } = result.arm()
    else {
        return Err(refused(Step::EchoOutcome)(result.arm()));
    };
    // The record names this invocation (C006: the domain-framed BLAKE3 of
    // the canonical bytes submitted).
    assert_eq!(
        invocation_id.as_hash(),
        invocation_identity(&reached.invocation),
        "the record names the submitted invocation"
    );
    // The address the read was about to take: the node the input names, not
    // the node the aperture authorizes.
    assert_eq!(*address, reached.echo.target, "the stopped address");
    assert_ne!(*address, outside_node(), "and not the authorized node");
    // Tag 8's digests, recomputed here from the submitted bytes by the
    // recipes of C016 Table 69 and N8, not read from Echo.
    let ids = ids();
    let application_input = encode_canonical_cbor_v1(&record([
        (
            "address",
            record([
                ("warpId", Cbor::Bytes(ids.warp.to_vec())),
                ("nodeId", Cbor::Bytes(ids.node.to_vec())),
                ("typeId", Cbor::Bytes(ids.document.to_vec())),
            ]),
        ),
        ("expected", Cbor::Bytes(input.expected.clone())),
    ]))
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        *input_digest,
        framed_digest(b"echo:operation-input:v1\0", &application_input),
        "the input digest of C016 Table 69"
    );
    let mut aperture = blake3::Hasher::new();
    aperture.update(b"echo:bounded-read-aperture:v1\0");
    aperture.update(&1_u64.to_le_bytes());
    aperture.update(&ids.warp);
    aperture.update(&ids.outside);
    assert_eq!(
        *aperture_digest,
        *aperture.finalize().as_bytes(),
        "the digest of the one-entry aperture the invocation declared (C016 N8)"
    );
    // A lone read that does not commit is recorded as an attempt (C016 N1):
    // its coordinate is the Attempt arm, on the parent the host still has.
    let Some(EchoOperationActionCoordinateV1::Attempt(coordinate)) = result.coordinate() else {
        panic!(
            "a lone aperture stop carries an Attempt coordinate: {:?}",
            result.coordinate()
        )
    };
    assert_eq!(coordinate.writer_head(), reached.echo.head);
    // An aperture stop has no observation, no commit and no charge record.
    assert!(
        result.arm().observation_bytes().is_none(),
        "the record carries no observation"
    );
    assert!(
        reached
            .echo
            .host
            .echo_operation_bounded_read_observation_v1(&reached.submission)
            .is_none(),
        "no observation is published for the submission"
    );
    assert_eq!(
        echo_basis(&reached.echo),
        echo_basis(&echo_host(&stored, &memory_wal())),
        "no commit: the parent and frontier are those of an untouched host"
    );
    Ok(())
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
        read_outside_aperture,
        low_u_violation,
        stale_basis_refused,
        admits_at_b_equal_u,
        refuses_at_b_below_u,
        b_below_u_refusal_is_terminal,
        u_agreement,
        commit_and_reopen,
        two_both_succeed,
        two_both_empty,
        two_second_missing,
        two_second_wrong_type,
        two_first_guard_fails,
        two_admits_at_b_equal_u,
        two_refuses_at_b_below_u,
        two_u_agreement,
    );
}

/// W9, two reads: passes only when every two-read part finishes for real.
#[test]
fn w9_two_read_conformance() {
    let stopped: Vec<String> = TWO_PARTS
        .iter()
        .filter_map(|(name, run)| run().err().map(|stop| format!("{name}: {stop}")))
        .collect();
    assert!(stopped.is_empty(), "{}", stopped.join("\n"));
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

/// flyingrobots/echo#1114: the oracle reads the exact invocation bytes Echo
/// admits, so a one-field change to those bytes changes what both runtimes
/// receive: each changed buffer is submitted through Echo's public ingress
/// (a new submission identity), and the oracle receives the changed field
/// (its arguments, budget or atom-read declarations).
fn one_field_change_reaches_both_runtimes() {
    let stored = Stored::Document(b"alpha".to_vec());
    let input = Input::new(b"alpha");
    let t = oracle_translation().unwrap_or_else(|e| panic!("{e}"));
    let mut reached = echo_drive(&stored, &input, &memory_wal()).unwrap_or_else(|e| panic!("{e}"));
    let base = oracle_case(&t, &reached.invocation, 0);
    assert_eq!(base.budget, input.budget, "the budget Echo admits");
    assert_eq!(
        base.invocation.args,
        oracle_invocation(&t, &input, 0).args,
        "the arguments Echo admits"
    );
    assert_eq!(
        base.declarations(),
        [(address().warp, address().node)].into(),
        "the declarations Echo admits"
    );
    let decoded = decode_canonical_cbor_v1(&reached.invocation).unwrap_or_else(|e| panic!("{e:?}"));
    let rewrite = |key: &str, f: &dyn Fn(Cbor) -> Cbor| -> Vec<u8> {
        let Cbor::Map(entries) = decoded.clone() else {
            panic!("the invocation is a map")
        };
        let entries = entries
            .into_iter()
            .map(|(k, v)| if k == text(key) { (k, f(v)) } else { (k, v) })
            .collect();
        encode_canonical_cbor_v1(&Cbor::Map(entries)).unwrap_or_else(|e| panic!("{e:?}"))
    };
    let input_field = |name: &'static str, value: Cbor| {
        move |v: Cbor| {
            let Cbor::Bytes(bytes) = v else {
                panic!("application_input_bytes")
            };
            let app = decode_canonical_cbor_v1(&bytes).unwrap_or_else(|e| panic!("{e:?}"));
            let Cbor::Map(entries) = app else {
                panic!("the application input is a map")
            };
            let entries = entries
                .into_iter()
                .map(|(k, old)| {
                    if k == text(name) {
                        (k, value.clone())
                    } else {
                        (k, old)
                    }
                })
                .collect();
            Cbor::Bytes(
                encode_canonical_cbor_v1(&Cbor::Map(entries)).unwrap_or_else(|e| panic!("{e:?}")),
            )
        }
    };
    let ids = ids();
    let moved = record([
        ("warpId", Cbor::Bytes(ids.warp.to_vec())),
        ("nodeId", Cbor::Bytes(ids.outside.to_vec())),
        ("typeId", Cbor::Bytes(ids.document.to_vec())),
    ]);
    let changes = [
        (
            "expected",
            rewrite(
                "application_input_bytes",
                &input_field("expected", Cbor::Bytes(b"alphb".to_vec())),
            ),
        ),
        (
            "address",
            rewrite("application_input_bytes", &input_field("address", moved)),
        ),
        (
            "semantic_budget",
            rewrite("semantic_budget", &|_| {
                record([
                    ("tariff", text(AMBYTE_TARIFF_2)),
                    ("units", Cbor::Integer((U + 1).into())),
                ])
            }),
        ),
        (
            "read_aperture",
            rewrite("read_aperture", &|_| {
                Cbor::Array(vec![record([
                    ("node_id", Cbor::Bytes(ids.outside.to_vec())),
                    ("warp_id", Cbor::Bytes(ids.warp.to_vec())),
                ])])
            }),
        ),
    ];
    let head = reached.echo.head;
    let mut submissions = BTreeSet::from([reached.submission]);
    for (name, changed) in changes {
        // Echo receives the changed bytes through its public ingress.
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head },
            changed.clone(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let submission = reached
            .echo
            .host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .unwrap_or_else(|e| panic!("{name}: Echo ingress: {e:?}"))
            .submission_id;
        assert!(
            submissions.insert(submission),
            "{name}: Echo receives a different invocation"
        );
        // The oracle receives the changed field.
        let got = oracle_case(&t, &changed, 0);
        match name {
            "expected" => assert_ne!(got.invocation.args, base.invocation.args, "{name}"),
            "address" => {
                assert_ne!(got.invocation.args, base.invocation.args, "{name}");
                assert_ne!(
                    declared_atom_reads(&got.invocation.args),
                    declared_atom_reads(&base.invocation.args),
                    "address: the oracle's atom-read declarations change"
                );
            }
            "semantic_budget" => assert_eq!(got.budget, U + 1, "{name}"),
            _ => assert_ne!(got.aperture, base.aperture, "{name}"),
        }
    }
}

/// Tests of the conformance harness itself, run apart from the W9 parts.
mod reader {
    #[test]
    fn one_field_change_reaches_both_runtimes() {
        super::one_field_change_reaches_both_runtimes();
    }
}
