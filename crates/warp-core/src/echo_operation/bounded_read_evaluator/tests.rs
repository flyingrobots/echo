// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The bounded-read kind through the common evaluator, on the retained
//! compiler-produced package (`tests/fixtures/ambyte-node-atom-read`).
//!
//! The package reads one typed atom, `document`, at the address its input
//! names, with maximum `M` = 1,048,576 bytes, and requires the value to equal
//! the input's `expected`. Expected outcomes and dependencies come from C006
//! Table 31; read prices from design Table 14 with its test-only
//! coefficients `a = 7`, `b = 3`, which are not a tariff.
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
    BoundedReadOutcome, BoundedReadViolation, OperationalLimit, ReadDependency, ReadFailure,
    RecordedRead,
};
use crate::edict_read::ReadObstruction;

const PACKAGE_HEX: &str =
    include_str!("../../../tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";
/// The retained package's declared read maximum `M` (MANIFEST.json).
const M: u64 = 1_048_576;
/// Design Table 14's test-only coefficients. Not a tariff.
const A: u64 = 7;
const B: u64 = 3;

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
