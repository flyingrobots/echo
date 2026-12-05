// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The bounded-read kind through the common evaluator, on the retained
//! compiler-produced package (`tests/fixtures/ambyte-node-atom-read`).
//!
//! The package reads one typed atom, `document`, at the address its input
//! names, with maximum `M` = 1,048,576 bytes, and requires the value to equal
//! the input's `expected`. Expected outcomes and dependencies come from C006
//! Table 31; charges from `ambyte-tariff/2` (spec Table 6b), summed by hand
//! in each test.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::super::admitted_evaluator::{
    AdmittedEvaluator, CompletedEvaluation, EvaluationVerdict, FrozenParent, HostObstruction,
    InfrastructureFault, InvariantDiagnostic, ProgramResult,
};
use super::super::*;
use super::ObservationUnavailable;
use super::{
    AtomStore, BoundedReadEvaluation, BoundedReadEvaluator, BoundedReadObstruction,
    BoundedReadOutcome, BoundedReadViolation, InternalCounters, OperationalLimit, ReadDependency,
    ReadFailure, RecordedRead, RecordingAccess,
};
use crate::edict_read::ReadObstruction;

const PACKAGE_HEX: &str =
    include_str!("../../../tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex");
pub(crate) const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";
/// The retained package's declared read maximum `M` (MANIFEST.json).
pub(crate) const M: u64 = 1_048_576;

pub(crate) fn package_bytes() -> Vec<u8> {
    hex::decode(PACKAGE_HEX.trim()).unwrap()
}

/// The retained package installed under an open host policy.
pub(crate) fn installed() -> InstalledEchoOperation {
    let bytes = package_bytes();
    let target: [u8; 32] = hex::decode(FIXTURE_TARGET).unwrap().try_into().unwrap();
    let open =
        EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    let policy = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&bytes).as_hash(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new([target], open).unwrap(),
    );
    installed_from_admitted(
        admit_operation_package(&policy, bytes).expect("the retained package installs"),
    )
}

pub(crate) fn program(installed: &InstalledEchoOperation) -> &EchoOperationBoundedReadProgramV1 {
    installed.program.as_bounded_read().expect("a bounded read")
}

pub(crate) fn document() -> TypeId {
    crate::make_type_id("document")
}

/// One node `first` whose alpha attachment is `alpha`; node `absent` and its
/// neighbour `second` are as given.
pub(crate) fn state(
    alpha: Option<AttachmentValue>,
    second: Option<AttachmentValue>,
) -> WorldlineState {
    let mut store = crate::GraphStore::default();
    for (label, value) in [("first", alpha), ("second", second)] {
        let id = crate::make_node_id(label);
        store.insert_node(
            id,
            NodeRecord {
                ty: crate::make_type_id("node"),
            },
        );
        store.set_node_attachment(id, value);
    }
    WorldlineState::from_root_store(store, crate::make_node_id("first")).unwrap()
}

/// An atom attachment, as the optional alpha `state` takes.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the alpha attachment of `state` is optional"
)]
pub(crate) fn atom(ty: TypeId, bytes: &[u8]) -> Option<AttachmentValue> {
    Some(AttachmentValue::Atom(AtomPayload::new(
        ty,
        Bytes::copy_from_slice(bytes),
    )))
}

pub(crate) fn key(state: &WorldlineState, label: &str) -> NodeKey {
    NodeKey {
        warp_id: state.root().warp_id,
        local_id: crate::make_node_id(label),
    }
}

pub(crate) fn input(address: NodeKey, ty: TypeId, expected: &[u8]) -> Vec<u8> {
    let address = map_value([
        (
            "nodeId",
            CanonicalValueV1::Bytes(address.local_id.0.to_vec()),
        ),
        ("typeId", CanonicalValueV1::Bytes(ty.0.to_vec())),
        (
            "warpId",
            CanonicalValueV1::Bytes(address.warp_id.0.to_vec()),
        ),
    ]);
    encode_canonical_cbor_v1(&map_value([
        ("address", address),
        ("expected", CanonicalValueV1::Bytes(expected.to_vec())),
    ]))
    .unwrap()
}

pub(crate) fn basis(state: &WorldlineState) -> EchoOperationEvaluationBasisV1 {
    EchoOperationEvaluationBasisV1::new(
        WriterHeadKey {
            worldline_id: crate::WorldlineId::from_bytes([7; 32]),
            head_id: crate::HeadId::from_bytes([8; 32]),
        },
        WorldlineTick::ZERO,
        None,
        state.state_root(),
        [9; 32],
        EchoOperationApplicationBasisV1::new([10; 32], [11; 32]),
    )
}

/// A bounded-read invocation of the retained package with `input` and
/// `aperture`, bound to an admitted context built the way admission builds
/// it, under `whole_worldline_grant` (grant A′ of C009 Table 61) and the
/// installed bound `U` as its semantic budget.
pub(crate) fn admitted(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
    input: Vec<u8>,
    aperture: Vec<NodeKey>,
) -> AdmittedEchoOperationInvocation {
    admitted_on(installed, basis(state), input, aperture)
}

/// As `admitted`, on the evaluation basis `evaluation_basis`.
pub(crate) fn admitted_on(
    installed: &InstalledEchoOperation,
    evaluation_basis: EchoOperationEvaluationBasisV1,
    input: Vec<u8>,
    aperture: Vec<NodeKey>,
) -> AdmittedEchoOperationInvocation {
    let grant = whole_worldline_grant(evaluation_basis.writer_head().worldline_id);
    let invocation = EchoOperationInvocation {
        observation: None,
        package_id: installed.package_id(),
        operation_coordinate: COORDINATE.to_owned(),
        evaluation_basis,
        authority_grant_identity: grant.identity(),
        delegated_budget: installed.budget_ceiling,
        node: None,
        kind: EchoOperationInvocationKind::BoundedRead,
        replacement_bytes: Vec::new(),
        application_input_bytes: Some(input),
        bounded_read: Some(bounded_read_invocation::BoundedReadInvocationFieldsV1 {
            semantic_budget: EchoOperationSemanticBudgetV1::new(
                "ambyte-tariff/2",
                program(installed).semantic_bound(),
            )
            .unwrap(),
            read_aperture: EchoOperationReadApertureV1::new(aperture).unwrap(),
        }),
        effect_budget: None,
    };
    let bytes = invocation
        .to_canonical_bytes()
        .expect("the invocation encodes");
    build_admitted_invocation_v1(
        invocation,
        installed,
        EchoOperationInvocationAdmissionPolicy::new(
            installed.authority_profile_identity,
            grant.identity(),
            installed.budget_ceiling,
        ),
        &bytes,
        EchoOperationEvaluationAuthorityV1::new(),
        Some(grant),
    )
}

/// Grant A′ of C009 Table 61: `["ReadAtoms"]`, authorizing the whole of
/// `worldline_id`.
pub(crate) fn whole_worldline_grant(worldline_id: crate::WorldlineId) -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![super::super::EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![super::super::EchoBoundedReadAuthorizationV1::WholeWorldline { worldline_id }],
    )
    .expect("grant A′ is valid")
}

/// The capabilities of C009 Table 61's grant A: `["ReadAtoms"]`.
pub(crate) fn grant_a() -> bounded_read::ReadCapabilities {
    bounded_read::ReadCapabilities::none().with(bounded_read::ReadCapability::ReadAtoms)
}

/// The capabilities of C009 Table 61's grant B: `[]`.
pub(crate) fn grant_b() -> bounded_read::ReadCapabilities {
    bounded_read::ReadCapabilities::none()
}

fn evaluate_with(
    evaluator: &dyn AdmittedEvaluator,
    admitted: &AdmittedEchoOperationInvocation,
    state: &WorldlineState,
) -> Result<EvaluationVerdict, InfrastructureFault> {
    evaluator.evaluate(
        admitted,
        &FrozenParent {
            state,
            basis: admitted.invocation.evaluation_basis,
            policy_id: crate::POLICY_ID_NO_POLICY_V0,
        },
    )
}

/// Evaluates a read of `address` as `ty`, expecting `expected`, against
/// `state`, with `aperture` (the address alone when `None`).
fn read(
    state: &WorldlineState,
    address: NodeKey,
    ty: TypeId,
    expected: &[u8],
    aperture: Option<Vec<NodeKey>>,
) -> Result<EvaluationVerdict, InfrastructureFault> {
    let installed = installed();
    let program = program(&installed);
    let admitted = admitted(
        &installed,
        state,
        input(address, ty, expected),
        aperture.unwrap_or_else(|| vec![address]),
    );
    evaluate_with(
        &BoundedReadEvaluator::new(program, program.ceilings()),
        &admitted,
        state,
    )
}

fn complete(verdict: Result<EvaluationVerdict, InfrastructureFault>) -> BoundedReadEvaluation {
    match verdict {
        Ok(EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::BoundedRead(evaluation),
        })) => evaluation,
        other => panic!("expected a complete bounded-read evaluation, got {other:?}"),
    }
}

pub(crate) fn present(address: NodeKey, delivered: u64) -> RecordedRead {
    RecordedRead {
        address,
        atom_type: document(),
        maximum: M,
        dependency: ReadDependency::Present { delivered },
        site: 1,
    }
}

/// The retained package returns its five bytes and exactly the one typed
/// address it read, with an empty proposal (flyingrobots/echo#1046, first
/// test).
#[test]
fn bounded_read_returns_five_bytes_and_one_dependency() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"hello", None));
    let BoundedReadOutcome::Value(output) = &evaluation.outcome else {
        panic!("the read succeeds: {:?}", evaluation.outcome);
    };
    assert_eq!(
        decode_canonical_cbor_v1(output).unwrap(),
        CanonicalValueV1::Bytes(b"hello".to_vec())
    );
    assert!(evaluation.proposal.is_empty());
    assert_eq!(evaluation.reads, [present(first, 5)]);
}

pub(crate) fn absent(address: NodeKey) -> RecordedRead {
    RecordedRead {
        address,
        atom_type: document(),
        maximum: M,
        dependency: ReadDependency::Absent,
        site: 1,
    }
}

fn failure(evaluation: &BoundedReadEvaluation) -> &ReadFailure {
    match &evaluation.outcome {
        BoundedReadOutcome::Failed(failure) => failure,
        BoundedReadOutcome::Value(_) => panic!("expected a language failure"),
    }
}

/// The run's semantic charge under `ambyte-tariff/2`.
fn charge(evaluation: &BoundedReadEvaluation) -> u64 {
    evaluation.semantic_charge().expect("no overflow")
}

/// A read that delivers nothing charges the lookup fee `a` = 5 (Table 6b);
/// the comparison and guard after it are inactive.
const LOOKUP_ONLY: u64 = 5;

/// A state whose node `first` holds a non-atom (descended) attachment.
fn non_atom_state() -> WorldlineState {
    let mut state = state(None, None);
    let first = key(&state, "first");
    let child = crate::make_warp_id("characterization-child");
    let child_root = crate::make_node_id("child-root");
    let mut store = crate::GraphStore::new(child);
    store.insert_node(
        child_root,
        NodeRecord {
            ty: crate::make_type_id("node"),
        },
    );
    let warp_state = state.warp_state_mut();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id: child,
            root_node: child_root,
            parent: Some(AttachmentKey::node_alpha(first)),
        },
        store,
    );
    warp_state
        .store_mut(&first.warp_id)
        .unwrap()
        .set_node_attachment(first.local_id, Some(AttachmentValue::Descend(child)));
    state
}

/// C006 Table 31, row 2: an attachment that is not an atom is `wrong_type`,
/// with dependency `atom(address)`.
#[test]
fn not_an_atom_is_wrong_type() {
    let state = non_atom_state();
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert!(matches!(
        failure(&evaluation),
        ReadFailure::WrongType { .. }
    ));
    assert_eq!(evaluation.reads, [present(first, 0)]);
    assert_eq!(charge(&evaluation), LOOKUP_ONLY);
}

/// C006 Table 31, row 4: an atom of the right type longer than `M` is
/// `too_large`, priced at the lookup fee only (Table 6b).
#[test]
fn right_type_longer_than_m_is_too_large() {
    let long = vec![b'a'; usize::try_from(M + 1).unwrap()];
    let state = state(atom(document(), &long), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert!(matches!(failure(&evaluation), ReadFailure::TooLarge { .. }));
    assert_eq!(evaluation.reads, [present(first, 0)]);
    assert_eq!(charge(&evaluation), LOOKUP_ONLY);
}

/// C006 Table 31: an atom of the wrong type that is also longer than `M` is
/// `wrong_type`, because the type is checked first.
#[test]
fn wrong_type_longer_than_m_is_wrong_type() {
    let long = vec![b'a'; usize::try_from(M + 1).unwrap()];
    let state = state(atom(crate::make_type_id("other"), &long), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert!(matches!(
        failure(&evaluation),
        ReadFailure::WrongType { .. }
    ));
    assert_eq!(evaluation.reads, [present(first, 0)]);
}

/// C006 Table 31, row 1: nothing at the address is `missing`, with
/// dependency `atom_absent(address)`.
#[test]
fn missing_atom_is_missing_with_an_absent_dependency() {
    let state = state(None, None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert!(matches!(failure(&evaluation), ReadFailure::Missing { .. }));
    assert_eq!(evaluation.reads, [absent(first)]);
    assert_eq!(charge(&evaluation), LOOKUP_ONLY);
}

/// Identical payloads at two addresses price the same; the dependency tells
/// them apart.
#[test]
fn identical_payloads_differ_only_in_their_dependency() {
    let state = state(atom(document(), b"hello"), atom(document(), b"hello"));
    let first = key(&state, "first");
    let second = key(&state, "second");
    let at_first = complete(read(&state, first, document(), b"hello", None));
    let at_second = complete(read(&state, second, document(), b"hello", None));
    assert_eq!(charge(&at_first), charge(&at_second));
    assert_eq!(at_first.outcome, at_second.outcome);
    assert_eq!(at_first.reads, [present(first, 5)]);
    assert_eq!(at_second.reads, [present(second, 5)]);
}

/// A port that delivers more than `M` bytes.
struct OverDelivering(Vec<u8>);

impl AtomStore for OverDelivering {
    fn atom(&self, _: NodeKey, _: TypeId, _: u64) -> Result<&[u8], ReadObstruction> {
        Ok(&self.0)
    }
}

/// An adapter delivering more than `M` is `AdapterExceededBound`, with no
/// reads and so no charge (Table 14; C006).
#[test]
fn adapter_over_m_is_a_violation() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let installed = installed();
    let program = program(&installed);
    let admitted = admitted(
        &installed,
        &state,
        input(first, document(), b"hello"),
        vec![first],
    );
    let port = OverDelivering(vec![b'a'; usize::try_from(M + 1).unwrap()]);
    let verdict = evaluate_with(
        &BoundedReadEvaluator::reading(program, program.ceilings(), &port),
        &admitted,
        &state,
    );
    // C016 N2 rule 6: the read's site (Appendix A.1: the read is site 1)
    // and BLAKE3 over the domain, the delivered length and the bytes.
    let mut breach = blake3::Hasher::new();
    breach.update(b"echo:adapter-breach:v1\0");
    breach.update(&(M + 1).to_le_bytes());
    breach.update(&port.0);
    let expected_breach: [u8; 32] = breach.finalize().into();
    assert!(matches!(
        verdict,
        Ok(EvaluationVerdict::Violated(InvariantDiagnostic::BoundedRead(
            BoundedReadViolation::AdapterExceededBound { site, address, delivered, maximum, breach_hash }
        ))) if site == 1 && address == first && delivered == M + 1 && maximum == M
            && breach_hash == expected_breach
    ));
}

/// A port that fails the test if the evaluator reads through it.
struct NeverRead;

impl AtomStore for NeverRead {
    fn atom(&self, node: NodeKey, _: TypeId, _: u64) -> Result<&[u8], ReadObstruction> {
        panic!("the atom port was read at {node:?}, outside the aperture");
    }
}

/// A read outside the accepted aperture stops before the read attempt:
/// `ReadOutsideAperture`, no reads, no charge (C007, "Aperture codes"). The
/// port fails the test if it is called, so a lookup made before the
/// aperture check cannot pass.
#[test]
fn read_outside_aperture_stops_before_the_read() {
    let state = state(atom(document(), b"hello"), atom(document(), b"hello"));
    let first = key(&state, "first");
    let second = key(&state, "second");
    let installed = installed();
    let program = program(&installed);
    let admitted = admitted(
        &installed,
        &state,
        input(first, document(), b"hello"),
        vec![second],
    );
    let verdict = evaluate_with(
        &BoundedReadEvaluator::reading(program, program.ceilings(), &NeverRead),
        &admitted,
        &state,
    );
    assert!(matches!(
        verdict,
        Ok(EvaluationVerdict::Obstructed(HostObstruction::BoundedRead(
            BoundedReadObstruction::ReadOutsideAperture { address }
        ))) if address == first
    ));
}

/// Evaluates the five-byte success under `steps` as the step ceiling.
fn under_steps(steps: u64) -> Result<EvaluationVerdict, InfrastructureFault> {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let installed = installed();
    let program = program(&installed);
    let ceilings = program.ceilings();
    let lowered = EchoOperationBoundedReadCeilingsV1::new(
        steps,
        ceilings.allocated_bytes(),
        ceilings.output_bytes(),
        ceilings.reads(),
        ceilings.read_bytes(),
    );
    let admitted = admitted(
        &installed,
        &state,
        input(first, document(), b"hello"),
        vec![first],
    );
    evaluate_with(
        &BoundedReadEvaluator::new(program, lowered),
        &admitted,
        &state,
    )
}

/// The steps the five-byte success takes, from the evaluator's own counter.
fn success_steps() -> u64 {
    complete(under_steps(u64::MAX))
        .internal
        .expect("a value")
        .steps
}

/// An internal step limit reached after the read, mid-run, voids the
/// attempt: `Err(InfrastructureFault)`, with no observation and no charge
/// (C005 B4; C007 M7).
#[test]
fn internal_guard_mid_run_is_void() {
    assert!(matches!(
        under_steps(success_steps() - 1),
        Err(InfrastructureFault::OperationalLimit(
            OperationalLimit::Steps
        ))
    ));
}

/// The same interruption on the same input recurs, and is still void, not a
/// language failure.
#[test]
fn reproducible_guard_interruption_is_void() {
    let ceiling = success_steps() - 1;
    let first = under_steps(ceiling);
    let second = under_steps(ceiling);
    for attempt in [first, second] {
        assert!(matches!(
            attempt,
            Err(InfrastructureFault::OperationalLimit(
                OperationalLimit::Steps
            ))
        ));
    }
}

/// C007 Table 46 (`OAP:1953`; `OAP:1175`): an internal step counter that
/// overflows `u64` is class I. The shared meter reports the overflow as the
/// step limit, and the evaluator classifies that as void (no observation, no
/// authoritative charge, the intent left pending), never as the semantic
/// violation `ChargeOverflow`. No run can count `u64::MAX` steps, so the
/// counter is driven to its edge directly.
#[test]
fn step_counter_overflow_is_void_not_charge_overflow() {
    let mut meter = crate::edict_pure::evaluate::Meter::new(crate::edict_pure::EvaluationLimits {
        max_package_bytes: usize::MAX,
        max_input_bytes: usize::MAX,
        max_steps: u64::MAX,
        max_allocated_bytes: u64::MAX,
        max_output_bytes: u64::MAX,
    });
    meter
        .charge_steps(u64::MAX)
        .expect("u64::MAX steps fit the open limit");
    let overflow = meter
        .charge_steps(1)
        .expect_err("one more step overflows the counter");
    assert_eq!(
        overflow,
        crate::edict_pure::EvaluationError::StepBudgetExceeded
    );
    match super::classify(crate::edict_read::ReadError::Evaluation(overflow)) {
        Err(InfrastructureFault::OperationalLimit(OperationalLimit::Steps)) => {}
        Err(other) => panic!("expected the void step limit, got {other:?}"),
        Ok(_) => panic!("expected the void step limit, got a classified result"),
    }
}

/// The standalone evaluator returns the same output bytes and step count for
/// the same input: both run the one read core.
#[test]
fn standalone_evaluator_agrees_on_output_and_steps() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let installed = installed();
    let program = program(&installed);
    let evaluation = complete(read(&state, first, document(), b"hello", None));
    let frontier = crate::WorldlineFrontier::new(crate::WorldlineId::from_bytes([7; 32]), state);
    let aperture = [first];
    let view = crate::edict_read::ReadView::new(
        &frontier,
        crate::edict_read::ReadBasis::at(&frontier),
        &aperture,
    )
    .unwrap();
    let ceilings = program.ceilings();
    let standalone = crate::edict_read::evaluate(
        program.package_bytes(),
        program.package_digest(),
        &input(first, document(), b"hello"),
        &view,
        crate::edict_read::ReadLimits {
            evaluation: crate::edict_pure::EvaluationLimits {
                max_package_bytes: usize::MAX,
                max_input_bytes: usize::MAX,
                max_steps: ceilings.steps(),
                max_allocated_bytes: ceilings.allocated_bytes(),
                max_output_bytes: ceilings.output_bytes(),
            },
            max_reads: ceilings.reads(),
            max_read_bytes: ceilings.read_bytes(),
        },
    )
    .unwrap();
    assert_eq!(
        BoundedReadOutcome::Value(standalone.output),
        evaluation.outcome
    );
    let internal = evaluation.internal.expect("a value");
    assert_eq!(standalone.steps, internal.steps);
    assert_eq!(standalone.allocated_bytes, internal.allocated_bytes);
    assert_eq!(standalone.reads, internal.reads);
    assert_eq!(standalone.read_bytes, internal.read_bytes);
}

/// The derived requirement `R` and stop points, design Tables 31f to 31h,
/// derived in flyingrobots/echo#1112. That derivation exposes no constants
/// (`edict_read/requirement_tests.rs` reads the tables from the design), so
/// the table's literals are asserted here. They are operational counts,
/// never the semantic charge.
const SUCCESS_STEPS: u64 = 67;
const SUCCESS_ALLOCATION: u64 = 3_588;
const GUARD_STEPS: u64 = 63;
const GUARD_ALLOCATION: u64 = 3_460;

/// Evaluates a read of `payload` expecting `expected` under `ceilings`.
fn under(
    payload: &[u8],
    expected: &[u8],
    ceilings: EchoOperationBoundedReadCeilingsV1,
) -> Result<EvaluationVerdict, InfrastructureFault> {
    let state = state(atom(document(), payload), None);
    let first = key(&state, "first");
    let installed = installed();
    let program = program(&installed);
    let admitted = admitted(
        &installed,
        &state,
        input(first, document(), expected),
        vec![first],
    );
    evaluate_with(
        &BoundedReadEvaluator::new(program, ceilings),
        &admitted,
        &state,
    )
}

/// A success through the admitted evaluator consumes exactly Table 31h's
/// success row: 67 steps, `3,588 + 4n + 4e` allocation, one read and `n`
/// read bytes. Equal to the standalone figures, so the adapter adds nothing.
#[test]
fn admitted_success_consumes_the_derived_figures() {
    let open =
        EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    let evaluation = complete(under(b"hello", b"hello", open));
    assert_eq!(
        evaluation.internal,
        Some(InternalCounters {
            steps: SUCCESS_STEPS,
            allocated_bytes: SUCCESS_ALLOCATION + 4 * 5 + 4 * 5,
            reads: 1,
            read_bytes: 5,
        })
    );
}

/// At `n = M` (the invocation's input cannot carry `M` expected bytes, so
/// `e = 0` and the guard is false), the admitted run consumes exactly Table
/// 31h's guard row: under ceilings equal to `63` steps, `3,460 + 2M`
/// allocation, one read and `M` read bytes it completes, and one less of
/// any of them interrupts it. So the meter starts at zero under the
/// effective ceilings, nothing else charges it, and read bytes have no
/// margin.
#[test]
fn admitted_run_at_m_consumes_exactly_the_derived_figures() {
    let payload = vec![b'a'; usize::try_from(M).unwrap()];
    let exact = [GUARD_STEPS, GUARD_ALLOCATION + 2 * M, u64::MAX, 1, M];
    let with = |ceilings: [u64; 5]| {
        EchoOperationBoundedReadCeilingsV1::new(
            ceilings[0],
            ceilings[1],
            ceilings[2],
            ceilings[3],
            ceilings[4],
        )
    };
    let evaluation = complete(under(&payload, b"", with(exact)));
    assert!(matches!(
        evaluation.outcome,
        BoundedReadOutcome::Failed(ReadFailure::Guard { .. })
    ));
    for (index, limit) in [
        (0, OperationalLimit::Steps),
        (1, OperationalLimit::AllocatedBytes),
        (3, OperationalLimit::Reads),
        (4, OperationalLimit::ReadBytes),
    ] {
        let mut short = exact;
        short[index] -= 1;
        assert!(
            matches!(
                under(&payload, b"", with(short)),
                Err(InfrastructureFault::OperationalLimit(found)) if found == limit
            ),
            "{limit:?}"
        );
    }
}

/// The adapter's `contains` and `atom` charge no metered counter, on a
/// delivered value and on every failed lookup (missing, wrong type, not an
/// atom, too large), and an atom longer than `M`
/// is refused before delivery. The meter is the only counter the adapter
/// receives: read count and read bytes live in the core's usage, which the
/// `NodeAtomAccess` signature does not pass to it. The core checks the
/// aperture, charges the read attempt, calls the adapter, then charges the
/// delivered bytes (`edict_read/evaluate.rs`, `node_atom`).
#[test]
fn adapter_charges_nothing_and_refuses_before_delivery() {
    let long = vec![b'a'; usize::try_from(M + 1).unwrap()];
    for (label, state, dependency, outcome) in [
        (
            "delivered",
            state(atom(document(), b"hello"), None),
            ReadDependency::Present { delivered: 5 },
            Ok(5),
        ),
        (
            "missing",
            state(None, None),
            ReadDependency::Absent,
            Err(ReadObstruction::Missing),
        ),
        (
            "wrong type",
            state(atom(crate::make_type_id("other"), b"hello"), None),
            ReadDependency::Present { delivered: 0 },
            Err(ReadObstruction::TypeMismatch),
        ),
        (
            "not an atom",
            non_atom_state(),
            ReadDependency::Present { delivered: 0 },
            Err(ReadObstruction::AtomRequired),
        ),
        (
            "too large",
            state(atom(document(), &long), None),
            ReadDependency::Present { delivered: 0 },
            Err(ReadObstruction::AtomTooLarge),
        ),
    ] {
        let first = key(&state, "first");
        let aperture = [first];
        let mut access = RecordingAccess {
            store: &state,
            aperture: &aperture,
            basis: crate::edict_read::ReadBasis::from_parts(
                crate::WorldlineId::from_bytes([7; 32]),
                WorldlineTick::ZERO,
                state.state_root(),
            ),
            reads: Vec::new(),
            requirements: Vec::new(),
            next_site: 1,
        };
        let limits = crate::edict_pure::EvaluationLimits {
            max_package_bytes: usize::MAX,
            max_input_bytes: usize::MAX,
            max_steps: u64::MAX,
            max_allocated_bytes: u64::MAX,
            max_output_bytes: u64::MAX,
        };
        let mut meter = crate::edict_pure::evaluate::Meter::new(limits);
        let before = meter.usage();
        assert!(crate::edict_read::NodeAtomAccess::contains(&access, first));
        let found =
            crate::edict_read::NodeAtomAccess::atom(&mut access, first, document(), M, &mut meter)
                .map(|found| found.map(<[u8]>::len));
        assert!(
            matches!((&found, &outcome), (Ok(Ok(n)), Ok(m)) if n == m)
                || matches!((&found, &outcome), (Ok(Err(a)), Err(b)) if a == b),
            "{label}: {found:?}"
        );
        assert_eq!(meter.usage(), before, "{label}");
        assert_eq!(
            access.reads,
            [RecordedRead {
                address: first,
                atom_type: document(),
                maximum: M,
                dependency,
                site: 1,
            }],
            "{label}"
        );
        assert!(access.requirements.is_empty(), "{label}");
        assert_eq!(access.next_site, 2, "{label}");
    }
}

/// The encoded length of a CBOR byte string of `n` bytes (RFC 8949 §3.1:
/// the head is one byte below 24, then 2, 3 or 5 bytes).
fn cbor_bytes_len(n: u64) -> u64 {
    let head = match n {
        0..=23 => 1,
        24..=255 => 2,
        256..=65_535 => 3,
        _ => 5,
    };
    head + n
}

/// The largest `expected` an invocation can carry. The application input is
/// capped at `64 * 1,024` encoded bytes (`MAX_APPLICATION_INPUT_BYTES`). The
/// retained input is a two-entry map: `address` (a three-entry map of three
/// 32-byte strings under six-byte keys, 124 bytes) under a seven-byte key,
/// and `expected` under an eight-byte key: 1 + 8 + 124 + 9 = 142 bytes, plus
/// the byte string `cbor_bytes_len(e)`. With a three-byte head that is
/// `145 + e <= 65,536`, so `e <= 65,391`.
const MAX_EXPECTED: u64 = 65_536 - 145;

/// The input cap admits `e = 65,391` and refuses one byte more, so a
/// success, whose value equals `expected`, is reachable up to
/// `n = 65,391` and not at `n = M`.
#[test]
fn largest_expected_an_invocation_carries() {
    let state = state(None, None);
    let first = key(&state, "first");
    let fits = input(
        first,
        document(),
        &vec![b'a'; usize::try_from(MAX_EXPECTED).unwrap()],
    );
    assert_eq!(fits.len(), 64 * 1_024);
    let installed = installed();
    let invocation = |input: Vec<u8>| {
        let mut invocation = admitted(&installed, &state, b"\xa0".to_vec(), vec![first]).invocation;
        invocation.application_input_bytes = Some(input);
        invocation.to_canonical_bytes()
    };
    assert!(invocation(fits).is_ok());
    let over = input(
        first,
        document(),
        &vec![b'a'; usize::try_from(MAX_EXPECTED + 1).unwrap()],
    );
    assert!(invocation(over).is_err());
}

/// Ceilings from `[steps, allocation, output, reads, read bytes]`.
fn ceilings_of(figures: [u64; 5]) -> EchoOperationBoundedReadCeilingsV1 {
    EchoOperationBoundedReadCeilingsV1::new(
        figures[0], figures[1], figures[2], figures[3], figures[4],
    )
}

/// Under `exact` the read of `payload` expecting `expected` completes, and
/// one less of each finite figure interrupts it at that limit. A figure of
/// `u64::MAX` is left open, and a figure of 0 has no one-short value.
fn assert_exact(
    label: &str,
    payload: &[u8],
    expected: &[u8],
    exact: [u64; 5],
) -> BoundedReadEvaluation {
    let evaluation = complete(under(payload, expected, ceilings_of(exact)));
    for (index, limit) in [
        (0, OperationalLimit::Steps),
        (1, OperationalLimit::AllocatedBytes),
        (2, OperationalLimit::OutputBytes),
        (3, OperationalLimit::Reads),
        (4, OperationalLimit::ReadBytes),
    ] {
        if exact[index] == u64::MAX || exact[index] == 0 {
            continue;
        }
        let mut short = exact;
        short[index] -= 1;
        let found = under(payload, expected, ceilings_of(short));
        assert!(
            matches!(found, Err(InfrastructureFault::OperationalLimit(l)) if l == limit),
            "{label}, {limit:?} one short: {found:?}"
        );
    }
    evaluation
}

/// Successes through the admitted evaluator meet Table 31h's success row
/// exactly, with the output ceiling finite: 67 steps, `3,588 + 4n + 4e`
/// allocation, `cbor_bytes_len(n)` output bytes, one read, `n` read bytes.
/// One less of any of them interrupts the run. A success has `e = n` (its
/// value equals `expected`), so these rows pin only the SUM of the success
/// row's allocation coefficients (8 per byte). No success can separate
/// them: the split `4n + 4e` comes from the charge-site derivation of
/// flyingrobots/echo#1112, not from a test here. The largest row is the
/// largest success an invocation can carry.
#[test]
fn admitted_success_meets_every_derived_ceiling_exactly() {
    for n in [0, 1, 5, 24, 256, MAX_EXPECTED] {
        let value = vec![b'a'; usize::try_from(n).unwrap()];
        let label = format!("n = e = {n}");
        let evaluation = assert_exact(
            &label,
            &value,
            &value,
            [
                SUCCESS_STEPS,
                SUCCESS_ALLOCATION + 4 * n + 4 * n,
                cbor_bytes_len(n),
                1,
                n,
            ],
        );
        let BoundedReadOutcome::Value(output) = &evaluation.outcome else {
            panic!("{label}: the read succeeds: {:?}", evaluation.outcome);
        };
        assert_eq!(
            u64::try_from(output.len()).unwrap(),
            cbor_bytes_len(n),
            "{label}"
        );
    }
}

/// Unequal lengths (`n != e`, so the guard is false) meet Table 31h's guard
/// row exactly: 63 steps, `3,460 + 2n + 4e` allocation, one read, `n` read
/// bytes. Rows with `n = 0` and with `e = 0` pin each of the GUARD row's
/// coefficients separately. They end at the guard, so they say nothing
/// about the success row's split. The guard row writes no output, so its
/// output ceiling is open.
#[test]
fn admitted_unequal_lengths_pin_the_guard_coefficients() {
    for (n, e) in [(5, 0), (0, 5), (3, 11), (11, 3)] {
        let label = format!("n = {n}, e = {e}");
        let evaluation = assert_exact(
            &label,
            &vec![b'a'; n],
            &vec![b'b'; e],
            [
                GUARD_STEPS,
                GUARD_ALLOCATION + 2 * n as u64 + 4 * e as u64,
                u64::MAX,
                1,
                n as u64,
            ],
        );
        assert!(
            matches!(
                evaluation.outcome,
                BoundedReadOutcome::Failed(ReadFailure::Guard { .. })
            ),
            "{label}"
        );
    }
}

/// The Ambyte typed address of a read of `node` as `document`: Echo's warp,
/// node and type identities, 32 bytes each (TA-Values).
fn ambyte_address(node: NodeKey) -> crate::AmbyteTypedAddress {
    crate::AmbyteTypedAddress::new(node.warp_id.0, node.local_id.0, document().0)
}

/// The retained program's sites (spec Appendix A.1, Table 15): the read is
/// site 1, the comparison site 2, the guard site 3.
const READ_SITE: u64 = 1;
const GUARD_SITE: u64 = 3;

/// Table 6b: a read that delivers five bytes, then one comparison and one
/// guard, `(5 + 5) + 2 + 1 = 13`; a read that delivers nothing, 5.
const FIVE_BYTE_CHARGE: u64 = 13;
const EMPTY_CHARGE: u64 = 8;

fn read_failure_observation(
    code: crate::AmbyteFailureCode,
    read: crate::AmbyteReadDependency,
) -> crate::AmbyteObservationV1 {
    crate::AmbyteObservationV1::new(
        crate::AmbyteOutcome::Failure(crate::AmbyteFailureOccurrence::new(
            crate::AmbyteInstanceIdentity::top_level(READ_SITE),
            code,
        )),
        [read],
        LOOKUP_ONLY,
    )
}

fn observation_of(evaluation: &BoundedReadEvaluation) -> crate::AmbyteObservationV1 {
    evaluation
        .observation()
        .expect("a complete evaluation has an observation")
}

/// flyingrobots/echo#1054: a value's observation is the `Bytes` payload the
/// program returned, with the one `atom` dependency it read.
#[test]
fn value_observation_is_the_payload_and_its_read() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"hello", None));
    assert_eq!(
        observation_of(&evaluation),
        crate::AmbyteObservationV1::new(
            crate::AmbyteOutcome::Value(crate::AmbyteValue::Bytes(b"hello".to_vec())),
            [crate::AmbyteReadDependency::Atom(ambyte_address(first))],
            FIVE_BYTE_CHARGE,
        )
    );
}

/// An empty value is the empty `Bytes` payload (vector T2's shape).
#[test]
fn empty_value_observation_is_empty_bytes() {
    let state = state(atom(document(), b""), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert_eq!(
        observation_of(&evaluation).outcome(),
        &crate::AmbyteOutcome::Value(crate::AmbyteValue::Bytes(Vec::new()))
    );
    assert_eq!(observation_of(&evaluation).charge(), EMPTY_CHARGE);
}

/// Acceptance: a missing read keeps its slot in the reads, as
/// `atom_absent`, and fails at the read's site with `missing` (vector T3's
/// shape).
#[test]
fn missing_read_keeps_its_slot_in_the_reads() {
    let state = state(None, None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert_eq!(
        observation_of(&evaluation),
        read_failure_observation(
            crate::AmbyteFailureCode::Missing,
            crate::AmbyteReadDependency::AtomAbsent(ambyte_address(first)),
        )
    );
}

/// Acceptance: a wrong-type read keeps its slot in the reads, as `atom`
/// (vector T4's shape).
#[test]
fn wrong_type_read_keeps_its_slot_in_the_reads() {
    let state = state(atom(crate::make_type_id("other"), b"hello"), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert_eq!(
        observation_of(&evaluation),
        read_failure_observation(
            crate::AmbyteFailureCode::WrongType,
            crate::AmbyteReadDependency::Atom(ambyte_address(first)),
        )
    );
}

/// A too-large read fails at the read's site with `too_large` (tag `06`),
/// recording `atom` (vector T5's shape).
#[test]
fn too_large_read_observation() {
    let long = vec![b'a'; usize::try_from(M + 1).unwrap()];
    let state = state(atom(document(), &long), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    assert_eq!(
        observation_of(&evaluation),
        read_failure_observation(
            crate::AmbyteFailureCode::TooLarge,
            crate::AmbyteReadDependency::Atom(ambyte_address(first)),
        )
    );
}

/// A failed guard fails at the guard's site with `require`, keeping the
/// read it made.
#[test]
fn failed_guard_observation_is_require_at_the_guard_site() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"other", None));
    assert_eq!(
        observation_of(&evaluation),
        crate::AmbyteObservationV1::new(
            crate::AmbyteOutcome::Failure(crate::AmbyteFailureOccurrence::new(
                crate::AmbyteInstanceIdentity::top_level(GUARD_SITE),
                crate::AmbyteFailureCode::Require,
            )),
            [crate::AmbyteReadDependency::Atom(ambyte_address(first))],
            FIVE_BYTE_CHARGE,
        )
    );
}

/// Acceptance: Echo's runtime failure tag does not change the encoding. Not
/// an atom (`echo.atom-required/v1`) and an atom of another type
/// (`echo.atom-type-mismatch/v1`) encode identically, as vector T4 states.
#[test]
fn runtime_tag_does_not_change_the_encoding() {
    let other_type = state(atom(crate::make_type_id("other"), b"hello"), None);
    let first = key(&other_type, "first");
    let by_type = complete(read(&other_type, first, document(), b"", None));
    let mut not_atom = state(None, None);
    let child = crate::make_warp_id("observation-child");
    let child_root = crate::make_node_id("child-root");
    let mut store = crate::GraphStore::new(child);
    store.insert_node(
        child_root,
        NodeRecord {
            ty: crate::make_type_id("node"),
        },
    );
    let warp_state = not_atom.warp_state_mut();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id: child,
            root_node: child_root,
            parent: Some(AttachmentKey::node_alpha(first)),
        },
        store,
    );
    warp_state
        .store_mut(&first.warp_id)
        .unwrap()
        .set_node_attachment(first.local_id, Some(AttachmentValue::Descend(child)));
    let by_kind = complete(read(&not_atom, first, document(), b"", None));
    assert_eq!(
        observation_of(&by_type).encode(),
        observation_of(&by_kind).encode()
    );
}

/// Acceptance: the authored coordinate is host evidence, outside the
/// encoding and the digest.
#[test]
fn authored_coordinate_does_not_change_the_encoding() {
    let state = state(None, None);
    let first = key(&state, "first");
    let evaluation = complete(read(&state, first, document(), b"", None));
    let mut renamed = evaluation.clone();
    renamed.outcome = BoundedReadOutcome::Failed(ReadFailure::Missing {
        coordinate: "another.coordinate".to_owned(),
    });
    assert_ne!(renamed.outcome, evaluation.outcome);
    assert_eq!(
        observation_of(&renamed).digest(),
        observation_of(&evaluation).digest()
    );
}

/// The retained package reading `first` on `state`, admitted under a grant
/// holding `capabilities`, evaluated through `store` under `ceilings`.
fn with_capabilities<S: AtomStore>(
    capabilities: bounded_read::ReadCapabilities,
    store: &S,
    ceilings: Option<EchoOperationBoundedReadCeilingsV1>,
) -> Result<EvaluationVerdict, InfrastructureFault> {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let installed = installed();
    let program = program(&installed);
    let admitted = admitted(
        &installed,
        &state,
        input(first, document(), b"hello"),
        vec![first],
    )
    .holding(capabilities);
    evaluate_with(
        &BoundedReadEvaluator::reading(
            program,
            ceilings.unwrap_or_else(|| program.ceilings()),
            store,
        ),
        &admitted,
        &state,
    )
}

/// The retained package needs `ReadAtoms`: it has a typed atom read (C009
/// Table 59).
#[test]
fn retained_plan_needs_read_atoms() {
    let installed = installed();
    assert_eq!(program(&installed).required_capabilities(), grant_a());
}

/// C009 "Evaluation" and Table 61 row B (C014 K3 step 4): the retained plan
/// admitted under a grant whose `capabilities` is `[]` is the violation
/// `CapabilityNotGranted(ReadAtoms)`. A violation carries no observation, so
/// it has charge 0, no reads and no proposal; the port fails the test if the
/// evaluator reads through it. Control, row A: `["ReadAtoms"]` reaches the
/// read. This is agreement with the oracle under C006, not specification
/// conformance, until flyingrobots/amblicit#382 adopts the rule.
#[test]
fn read_without_capability_is_a_violation() {
    let verdict = with_capabilities(grant_b(), &NeverRead, None);
    match verdict {
        Ok(EvaluationVerdict::Violated(InvariantDiagnostic::BoundedRead(
            BoundedReadViolation::CapabilityNotGranted { capability },
        ))) => assert_eq!(capability, bounded_read::ReadCapability::ReadAtoms),
        other => panic!("expected CapabilityNotGranted(ReadAtoms), got {other:?}"),
    }

    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let control = complete(with_capabilities(grant_a(), &state, None));
    assert!(
        matches!(control.outcome, BoundedReadOutcome::Value(_)),
        "grant A reaches the read and delivers the value"
    );
    assert_eq!(control.reads, [present(first, 5)]);
}

/// C009 "Evaluation" (C014 K3 step 4): the check precedes every step. With a
/// step ceiling of zero any step stops the run as a void attempt, so a check
/// made after the first step would report `Steps`, not the violation. The
/// same ceiling under grant A shows the first step is reached.
#[test]
fn capability_checked_before_any_step() {
    let installed = installed();
    let ceilings = program(&installed).ceilings();
    let no_steps = EchoOperationBoundedReadCeilingsV1::new(
        0,
        ceilings.allocated_bytes(),
        ceilings.output_bytes(),
        ceilings.reads(),
        ceilings.read_bytes(),
    );
    assert!(matches!(
        with_capabilities(grant_b(), &NeverRead, Some(no_steps)),
        Ok(EvaluationVerdict::Violated(
            InvariantDiagnostic::BoundedRead(BoundedReadViolation::CapabilityNotGranted {
                capability: bounded_read::ReadCapability::ReadAtoms
            })
        ))
    ));
    let state = state(atom(document(), b"hello"), None);
    assert!(matches!(
        with_capabilities(grant_a(), &state, Some(no_steps)),
        Err(InfrastructureFault::OperationalLimit(
            OperationalLimit::Steps
        ))
    ));
}

/// A charge row: label, stored type, payload (`None` for missing), the
/// input's expected bytes, and the charge.
type ChargeRow<'a> = (&'a str, TypeId, Option<&'a [u8]>, &'a [u8], u64);

/// `ambyte-tariff/2` (spec Table 6b; tariff decision Table 2), written here
/// as literals so the test does not read the table it checks: lookup fee
/// `a = 5`, per delivered byte `b = 1`, `Cmp` 2, `Require` 1.
/// Each row's expected charge is summed by hand from those prices.
#[test]
fn bounded_read_charge_matches_the_published_tariff() {
    assert_eq!(BoundedReadEvaluation::tariff(), "ambyte-tariff/2");
    let m = usize::try_from(M).unwrap();
    let other = crate::make_type_id("other");
    let long = vec![b'a'; m + 1];
    let at_m = vec![b'a'; m];
    let rows: [ChargeRow<'_>; 9] = [
        // read 5 + 0, cmp 2, require 1
        ("empty", document(), Some(b""), b"", 8),
        // read 5 + 1, cmp 2, require 1
        ("one byte", document(), Some(b"a"), b"a", 9),
        // read 5 + 5, cmp 2, require 1 (vector T1's 13)
        ("five bytes", document(), Some(b"hello"), b"hello", 13),
        // read 5 + M, cmp 2, require 1 (the guard fires and fails)
        ("n = M", document(), Some(&at_m), b"", 1_048_584),
        // read 5 + 5, cmp 2, require 1 (fires, fails, still charged)
        ("failed guard", document(), Some(b"hello"), b"other", 13),
        // read 5; the comparison and guard are inactive
        ("missing", document(), None, b"", 5),
        ("wrong type", other, Some(b"hello"), b"", 5),
        ("wrong type, longer than M", other, Some(&long), b"", 5),
        ("too large", document(), Some(&long), b"", 5),
    ];
    for (label, ty, payload, expected, charge) in rows {
        let state = state(payload.and_then(|bytes| atom(ty, bytes)), None);
        let first = key(&state, "first");
        let evaluation = complete(read(&state, first, document(), expected, None));
        assert_eq!(evaluation.semantic_charge(), Some(charge), "{label}");
    }
}

/// Unit level (a two-read package is refused at installation): two reads,
/// five bytes and a wrong-type read, then one held requirement, charge
/// (5 + 5) + (5 + 0) + 2 + 1 = 18. A not-an-atom read charges `a` = 5.
#[test]
fn two_reads_and_not_an_atom_charge_from_the_tariff() {
    let state = state(None, None);
    let first = key(&state, "first");
    let mut second = present(first, 0);
    second.site = 2;
    let evaluation = BoundedReadEvaluation {
        outcome: BoundedReadOutcome::Value(Vec::new()),
        proposal: Vec::new(),
        reads: vec![present(first, 5), second],
        requirements: vec![super::RecordedRequirement {
            guard_site: 4,
            one_comparison: true,
            held: true,
        }],
        internal: None,
    };
    assert_eq!(evaluation.semantic_charge(), Some(18));
    let mut not_atom = state;
    let child = crate::make_warp_id("charge-child");
    let child_root = crate::make_node_id("child-root");
    let mut store = crate::GraphStore::new(child);
    store.insert_node(
        child_root,
        NodeRecord {
            ty: crate::make_type_id("node"),
        },
    );
    let warp_state = not_atom.warp_state_mut();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id: child,
            root_node: child_root,
            parent: Some(AttachmentKey::node_alpha(first)),
        },
        store,
    );
    warp_state
        .store_mut(&first.warp_id)
        .unwrap()
        .set_node_attachment(first.local_id, Some(AttachmentValue::Descend(child)));
    let evaluation = complete(read(&not_atom, first, document(), b"", None));
    assert_eq!(evaluation.semantic_charge(), Some(5));
}

proptest::proptest! {
    /// For one read delivering `n <= M` bytes and one held comparison guard,
    /// the charge is `a + b*n + 2 + 1` with `a = 5`, `b = 1`.
    #[test]
    fn charge_is_lookup_plus_bytes_plus_fixed_events(n in 0_u64..=M) {
        let state = state(None, None);
        let first = key(&state, "first");
        let evaluation = BoundedReadEvaluation {
            outcome: BoundedReadOutcome::Value(Vec::new()),
            proposal: Vec::new(),
            reads: vec![present(first, n)],
            requirements: vec![super::RecordedRequirement {
                guard_site: 3,
                one_comparison: true,
                held: true,
            }],
            internal: None,
        };
        proptest::prop_assert_eq!(evaluation.semantic_charge(), Some(5 + n + 2 + 1));
    }
}

/// A requirement that is not one comparison has no price, so its run has no
/// observation, and the refusal names that shape, not a charge overflow.
#[test]
fn requirement_shape_is_refused_before_pricing() {
    let state = state(None, None);
    let first = key(&state, "first");
    let evaluation = BoundedReadEvaluation {
        outcome: BoundedReadOutcome::Value(Vec::new()),
        proposal: Vec::new(),
        reads: vec![present(first, 0)],
        requirements: vec![super::RecordedRequirement {
            guard_site: 3,
            one_comparison: false,
            held: true,
        }],
        internal: None,
    };
    assert_eq!(
        evaluation.observation(),
        Err(super::ObservationUnavailable::RequirementNotOneComparison)
    );
}

/// The shared core's `HostAllocationFailed` is classified as the operational
/// limit `HostAllocation`, which preparation records as an infrastructure
/// void (tag 0 cause 2), and no other evaluation error is.
#[test]
fn host_allocation_failure_classifies_as_its_own_limit() {
    use crate::edict_pure::EvaluationError;
    use crate::edict_read::ReadError;
    let class = |error| super::classify(ReadError::Evaluation(error));
    assert!(matches!(
        class(EvaluationError::HostAllocationFailed),
        Err(InfrastructureFault::OperationalLimit(
            OperationalLimit::HostAllocation
        ))
    ));
    assert!(matches!(
        class(EvaluationError::StepBudgetExceeded),
        Err(InfrastructureFault::OperationalLimit(
            OperationalLimit::Steps
        ))
    ));
}

/// The production preparation of a read whose evaluator reports
/// `HostAllocationFailed` is a void attempt with the infrastructure cause.
#[cfg(feature = "trusted_runtime")]
#[test]
fn host_allocation_failure_prepares_an_infrastructure_void() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let installed = installed();
    let read = admitted(
        &installed,
        &state,
        input(first, document(), b"hello"),
        vec![first],
    );
    let preparation = crate::echo_operation::prepare_operation_with_host_allocation_failure_v1(
        Some(&installed),
        read.clone(),
        basis(&state),
        &state,
        crate::POLICY_ID_NO_POLICY_V0,
        &read.evaluation_authority,
    );
    assert!(matches!(
        preparation,
        EchoOperationPreparationV1::Void(EchoOperationVoidCauseV1::Infrastructure)
    ));
}

/// The charge the disposition compares with `U` is the observation's, with
/// the same precedence among the shape, the charge and the outcome, without
/// building the observation.
#[test]
fn observation_charge_agrees_with_the_observation() {
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let runs = [
        complete(read(&state, first, document(), b"hello", None)),
        complete(read(&state, first, document(), b"world", None)),
        complete(read(
            &state,
            first,
            crate::make_type_id("other"),
            b"hello",
            None,
        )),
        complete(read(
            &state,
            key(&state, "absent"),
            document(),
            b"hello",
            None,
        )),
    ];
    for run in &runs {
        assert_eq!(
            run.observation().map(|observation| observation.charge()),
            run.observation_charge()
        );
    }
    let mut unobservable = runs[0].clone();
    unobservable.outcome = BoundedReadOutcome::Value(vec![0x01]);
    assert_eq!(
        unobservable.observation_charge(),
        Err(ObservationUnavailable::OutputNotBytes)
    );
    assert_eq!(
        unobservable
            .observation()
            .map(|observation| observation.charge()),
        Err(ObservationUnavailable::OutputNotBytes)
    );
}
