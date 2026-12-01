// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! P5 through the evaluator: a projected result the preflight accepts but
//! the canonical encoder refuses for its nesting depth.
//!
//! The preflight measures each selected value from depth zero
//! (`echo_operation.rs`, `encoded_len_with_limit`), while the final encoding
//! checks container depth in the assembled result. An input field of
//! nested singleton arrays, selected into two nested output records, passes
//! admission and the preflight and fails the final encoding.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::super::*;
use super::{
    AdmittedEvaluator, CompletedEvaluation, CreateIfAbsentEvaluator, EvaluationVerdict,
    FixedOperationCause, FrozenParent, InvariantDiagnostic, LegacyEvaluation, ProgramResult,
    ProjectionCause,
};

fn digest(byte: u8) -> Hash {
    [byte; 32]
}

fn source(kind: &str, step_id: Option<&str>, path: &[&str]) -> CanonicalValueV1 {
    let source = match step_id {
        Some(step_id) => map_value([("kind", text_value(kind)), ("stepId", text_value(step_id))]),
        None => map_value([("kind", text_value(kind))]),
    };
    map_value([
        ("kind", text_value("source")),
        (
            "path",
            CanonicalValueV1::Array(path.iter().map(|value| text_value(value)).collect()),
        ),
        ("source", source),
    ])
}

fn record(fields: CanonicalValueV1) -> CanonicalValueV1 {
    map_value([("fields", fields), ("kind", text_value("record"))])
}

/// `depth` singleton arrays, one inside the next, around an integer.
fn nested_arrays(depth: usize) -> CanonicalValueV1 {
    (0..depth).fold(uint_value(0), |inner, _| {
        CanonicalValueV1::Array(vec![inner])
    })
}

/// A projected create whose result places the input's `deep` field two
/// records down, admitted against its fixture state.
fn deep_projection(
    depth: usize,
) -> (
    InstalledEchoOperation,
    WorldlineState,
    AdmittedEchoOperationInvocation,
) {
    let coordinate = "echo.fixture.DeepProjection.v1";
    let authored = record(map_value([
        (
            "address",
            source("capabilityResult", Some("create"), &["key"]),
        ),
        ("body", source("applicationInput", None, &["message"])),
        (
            "outer",
            record(map_value([(
                "inner",
                source("applicationInput", None, &["deep"]),
            )])),
        ),
    ]));
    let runtime = record(map_value([
        ("address", source("applicationInput", None, &["key"])),
        ("body", source("applicationInput", None, &["message"])),
        (
            "outer",
            record(map_value([(
                "inner",
                source("applicationInput", None, &["deep"]),
            )])),
        ),
    ]));
    let projection = map_value([
        ("expression", authored),
        ("maxOutputBytes", uint_value(4_096)),
        ("operationCoordinate", text_value(coordinate)),
        ("outputType", text_value("echo.fixture.DeepProjected/v1")),
        ("schema", text_value(RESULT_PROJECTION_SCHEMA)),
    ]);
    let projection_identity =
        digest_canonical_value_bytes_v1(RESULT_PROJECTION_DOMAIN, &projection)
            .expect("projection identity computes");
    let authority_profile = digest(41);
    let package = ExecutableOperationPackage::new(
        coordinate,
        "echo.fixture.DeepProjection.Obstruction/v1",
        EchoOperationSemanticClosure::new(
            digest(42),
            digest(43),
            digest(44),
            digest(45),
            "echo.fixture.DeepProjectionSchema.v1",
            digest(46),
            "echo.fixture.DeepProjectionLawpack.v1",
            digest(47),
        ),
        echo_operation_create_if_absent_target_profile_identity_v1(),
        authority_profile,
        EchoOperationBudgetV1::new(8, 1_024, 1_024),
        EchoOperationProgram::anchored_node_attachment_create_if_absent(
            crate::make_type_id("deep-node"),
            crate::make_type_id("deep-atom"),
            1_024,
        ),
    )
    .with_application_result_projection(
        encode_canonical_cbor_v1(&projection).expect("projection encodes"),
        projection_identity,
        vec!["key".to_owned()],
        vec!["message".to_owned()],
        &encode_canonical_cbor_v1(&runtime).expect("runtime expression encodes"),
    )
    .expect("projection attaches");
    let package_bytes = package.to_canonical_bytes().expect("package encodes");
    let package_id = echo_operation_package_id_v1(&package_bytes);
    let installed = installed_from_admitted(
        admit_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                coordinate,
                authority_profile,
                EchoOperationBudgetV1::new(8, 1_024, 1_024),
            ),
            package_bytes,
        )
        .expect("package admits"),
    );

    let warp_id = crate::make_warp_id("deep-warp");
    let root_node = crate::make_node_id("deep-root");
    let mut store = crate::GraphStore::new(warp_id);
    store.insert_node(
        root_node,
        NodeRecord {
            ty: crate::make_type_id("deep-root-type"),
        },
    );
    let mut warp_state = crate::WarpState::new();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id,
            root_node,
            parent: None,
        },
        store,
    );
    let state = WorldlineState::new(
        warp_state,
        NodeKey {
            warp_id,
            local_id: root_node,
        },
    )
    .expect("fixture state is lawful");
    let node = NodeKey {
        warp_id,
        local_id: crate::NodeId(Sha256::digest(b"deep-key").into()),
    };
    let input = map_value([
        ("deep", nested_arrays(depth)),
        ("key", text_value("deep-key")),
        ("message", text_value("deep-message")),
    ]);
    let basis = EchoOperationEvaluationBasisV1::new(
        WriterHeadKey {
            worldline_id: crate::WorldlineId::from_bytes(digest(48)),
            head_id: crate::HeadId::from_bytes(digest(49)),
        },
        WorldlineTick::ZERO,
        None,
        state.state_root(),
        digest(50),
        echo_operation_anchored_node_absent_application_basis_v1(node),
    );
    let invocation =
        EchoOperationInvocation::anchored_node_attachment_create_if_absent_with_application_input(
            package_id,
            coordinate,
            basis,
            digest(51),
            EchoOperationBudgetV1::new(3, 64, 76),
            node,
            b"deep-message".to_vec(),
            encode_canonical_cbor_v1(&input).expect("input encodes"),
        );
    let admitted = admit_invocation_v1(
        Some(&installed),
        EchoOperationInvocationAdmissionPolicy::new(
            authority_profile,
            digest(51),
            EchoOperationBudgetV1::new(8, 1_024, 1_024),
        ),
        &invocation.to_canonical_bytes().expect("invocation encodes"),
        basis,
        &state,
        EchoOperationEvaluationAuthorityV1::new(),
        None,
    )
    .expect("the deep input admits");
    (installed, state, admitted)
}

/// The invariant cause for an input field `depth` arrays deep, or `None`
/// when the evaluation prepares a consequence. Any other verdict fails.
fn deep_cause(depth: usize) -> Option<FixedOperationCause> {
    let (installed, state, admitted) = deep_projection(depth);
    let EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent {
        required_node_type,
        required_attachment_type,
        max_replacement_bytes,
    } = installed.program
    else {
        panic!("fixture installs create-if-absent");
    };
    let parent = FrozenParent {
        state: &state,
        basis: admitted.invocation.evaluation_basis,
        policy_id: crate::POLICY_ID_NO_POLICY_V0,
    };
    match CreateIfAbsentEvaluator::new(
        &installed,
        required_node_type,
        required_attachment_type,
        max_replacement_bytes,
    )
    .evaluate(&admitted, &parent)
    {
        Ok(EvaluationVerdict::Violated(InvariantDiagnostic::Fixed(cause))) => Some(cause),
        Ok(EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::Legacy(LegacyEvaluation::Prepared(_)),
        })) => None,
        Ok(EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::Legacy(LegacyEvaluation::Refused(cause)),
        })) => panic!("the projection must prepare or violate, not refuse with {cause:?}"),
        Ok(EvaluationVerdict::Obstructed(_)) => panic!("no host obstruction is expected"),
        other => panic!("unexpected verdict {other:?}"),
    }
}

/// P5 (C007 Table 39): an input field 127 arrays deep, within the canonical
/// limit of 128 in the input, lands one level deeper in the result. The
/// preflight accepts it; the final encoding refuses it. The evaluator
/// reports `Violated(Projection(ResultNotCanonical))`, and preparation still
/// records the old `ResultProjectionInvalid` obstruction. One array less
/// completes, which shows the depth, not the fixture, is the cause.
#[test]
fn projected_result_too_deep_to_encode_is_invariant_class() {
    assert_eq!(
        deep_cause(127),
        Some(FixedOperationCause::Projection(
            ProjectionCause::ResultNotCanonical
        ))
    );
    assert_eq!(deep_cause(126), None);

    let (installed, state, admitted) = deep_projection(127);
    let authority = admitted.evaluation_authority.clone();
    let basis = admitted.invocation.evaluation_basis;
    // P5 is an invariant cause: a violator, settled as its obstruction until
    // the O10 abort of flyingrobots/echo#1087 (ruling C016 N2 rule 5a).
    let EchoOperationPreparationV1::Violated(obstruction) = prepare_operation_v1(
        Some(&installed),
        admitted,
        basis,
        &state,
        crate::POLICY_ID_NO_POLICY_V0,
        &authority,
        false,
    ) else {
        panic!("a result that cannot be encoded prepares nothing");
    };
    assert_eq!(
        obstruction.obstruction.kind(),
        EchoOperationObstructionKindV1::ResultProjectionInvalid
    );
}
