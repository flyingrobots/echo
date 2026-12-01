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
use super::{
    AtomStore, BoundedReadEvaluation, BoundedReadEvaluator, BoundedReadObstruction,
    BoundedReadOutcome, BoundedReadViolation, InternalCounters, OperationalLimit, ReadDependency,
    ReadFailure, RecordedRead, RecordingAccess,
};
use crate::edict_read::ReadObstruction;

const PACKAGE_HEX: &str =
    include_str!("../../../tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";
/// The retained package's declared read maximum `M` (MANIFEST.json).
const M: u64 = 1_048_576;

fn package_bytes() -> Vec<u8> {
    hex::decode(PACKAGE_HEX.trim()).unwrap()
}

/// The retained package installed under an open host policy.
fn installed() -> InstalledEchoOperation {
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

fn program(installed: &InstalledEchoOperation) -> &EchoOperationBoundedReadProgramV1 {
    installed.program.as_bounded_read().expect("a bounded read")
}

fn document() -> TypeId {
    crate::make_type_id("document")
}

/// One node `first` whose alpha attachment is `alpha`; node `absent` and its
/// neighbour `second` are as given.
fn state(alpha: Option<AttachmentValue>, second: Option<AttachmentValue>) -> WorldlineState {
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
fn atom(ty: TypeId, bytes: &[u8]) -> Option<AttachmentValue> {
    Some(AttachmentValue::Atom(AtomPayload::new(
        ty,
        Bytes::copy_from_slice(bytes),
    )))
}

fn key(state: &WorldlineState, label: &str) -> NodeKey {
    NodeKey {
        warp_id: state.root().warp_id,
        local_id: crate::make_node_id(label),
    }
}

fn input(address: NodeKey, ty: TypeId, expected: &[u8]) -> Vec<u8> {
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

fn basis(state: &WorldlineState) -> EchoOperationEvaluationBasisV1 {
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
/// `aperture`, bound to an admitted context. Admission of the kind is not
/// implemented (it refuses as `ExecutionUnavailable`), so the admitted
/// record is built the way admission builds it.
fn admitted(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
    input: Vec<u8>,
    aperture: Vec<NodeKey>,
) -> AdmittedEchoOperationInvocation {
    let invocation = EchoOperationInvocation {
        observation: None,
        package_id: installed.package_id(),
        operation_coordinate: COORDINATE.to_owned(),
        evaluation_basis: basis(state),
        authority_grant_identity: [12; 32],
        delegated_budget: installed.budget_ceiling,
        node: None,
        kind: EchoOperationInvocationKind::BoundedRead,
        replacement_bytes: Vec::new(),
        application_input_bytes: Some(input),
        bounded_read: Some(bounded_read_invocation::BoundedReadInvocationFieldsV1 {
            semantic_budget: EchoOperationSemanticBudgetV1::new("ambyte-tariff/2", 1_048_581)
                .unwrap(),
            read_aperture: EchoOperationReadApertureV1::new(aperture).unwrap(),
        }),
    };
    let bytes = invocation
        .to_canonical_bytes()
        .expect("the invocation encodes");
    build_admitted_invocation_v1(
        invocation,
        installed,
        EchoOperationInvocationAdmissionPolicy::new(
            installed.authority_profile_identity,
            [12; 32],
            installed.budget_ceiling,
        ),
        &bytes,
        EchoOperationEvaluationAuthorityV1::new(),
    )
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

fn present(address: NodeKey, delivered: u64) -> RecordedRead {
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

fn absent(address: NodeKey) -> RecordedRead {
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

/// C006 Table 31, row 2: an attachment that is not an atom is `wrong_type`,
/// with dependency `atom(address)`.
#[test]
fn not_an_atom_is_wrong_type() {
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
    assert!(matches!(
        verdict,
        Ok(EvaluationVerdict::Violated(InvariantDiagnostic::BoundedRead(
            BoundedReadViolation::AdapterExceededBound { address, delivered, maximum }
        ))) if address == first && delivered == M + 1 && maximum == M
    ));
}

/// A read outside the accepted aperture stops before the read attempt:
/// `ReadOutsideAperture`, no reads, no charge (C007, "Aperture codes").
#[test]
fn read_outside_aperture_stops_before_the_read() {
    let state = state(atom(document(), b"hello"), atom(document(), b"hello"));
    let first = key(&state, "first");
    let second = key(&state, "second");
    let verdict = read(&state, first, document(), b"hello", Some(vec![second]));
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
/// on flyingrobots/echo#1112 at `82ef9abd` (branch
/// `feat/bounded-read-requirement`; not yet in this stack, so the literals
/// are asserted here). They are operational counts, never the semantic
/// charge.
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

/// The adapter's `contains` and `atom` charge nothing to the meter, and an
/// atom longer than `M` is refused before delivery.
#[test]
fn adapter_charges_nothing_and_refuses_before_delivery() {
    let long = vec![b'a'; usize::try_from(M + 1).unwrap()];
    let state = state(atom(document(), &long), None);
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
    assert!(matches!(found, Ok(Err(ReadObstruction::AtomTooLarge))));
    assert_eq!(meter.usage(), before);
    assert_eq!(access.reads, [present(first, 0)]);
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
