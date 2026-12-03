// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ruling C016 N10 rule 4 step 5, the authored input predicate, at the
//! shared input check's own boundary (`bounded_read_input_check_v1`, the
//! body of `bounded_read_input_admission_v1`).
//!
//! The package is compiler-produced: the retained `node-atom-read` source
//! with one clause, `where len(input.expected) > 0`, compiled by the pinned
//! Ambyte compiler `E` (fixture `ambyte-node-atom-read-constrained`). This
//! is a function-level witness. The public path cannot reach step 5 with
//! this package: `R` is proved only for the retained shape, which has no
//! input constraint, so static admission refuses a constrained package as
//! `OperationalRequirementExceeded { NoProvedBound }` before N10's later
//! steps run (C016 N10, "Checks before the recorded one").

use super::bounded_read_evaluator::tests::{basis, document, input, state, COORDINATE};
use super::*;
use crate::{make_node_id, make_warp_id};

const CONSTRAINED_HEX: &str = include_str!(
    "../../tests/fixtures/ambyte-node-atom-read-constrained/executable-operation-package.hex"
);

/// The basis schema both cases claim; the check compares it with the
/// package's (here the same value), then selects the basis.
const SCHEMA: Hash = [10; 32];

fn package_bytes() -> Vec<u8> {
    hex::decode(CONSTRAINED_HEX.trim()).expect("fixture hex")
}

fn package_digest(bytes: &[u8]) -> Hash {
    let value = decode_canonical_cbor_v1(bytes).expect("canonical package");
    digest_canonical_value_bytes_v1(PACKAGE_SCHEMA, &value).expect("package digest")
}

fn address() -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("constrained-read"),
        local_id: make_node_id("constrained-read-node"),
    }
}

/// The shared check on the constrained package for `expected`, with the
/// invocation claiming the application basis `claimed`.
fn check(expected: &[u8], claimed: Hash) -> Result<(), EchoOperationInvocationAdmissionError> {
    let bytes = package_bytes();
    let state = state(None, None);
    let fixture = basis(&state);
    let invocation = EchoOperationInvocation {
        observation: None,
        package_id: echo_operation_package_id_v1(&bytes),
        operation_coordinate: COORDINATE.to_owned(),
        evaluation_basis: EchoOperationEvaluationBasisV1::new(
            fixture.writer_head(),
            fixture.worldline_tick(),
            None,
            fixture.state_root(),
            fixture.commit_id(),
            EchoOperationApplicationBasisV1::new(SCHEMA, claimed),
        ),
        authority_grant_identity: [12; 32],
        delegated_budget: EchoOperationBudgetV1::new(u64::MAX, u64::MAX, 0),
        node: None,
        kind: EchoOperationInvocationKind::BoundedRead,
        replacement_bytes: Vec::new(),
        application_input_bytes: Some(input(address(), document(), expected)),
        bounded_read: None,
        effect_budget: None,
    };
    let open =
        EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    bounded_read_input_check_v1(
        BoundedReadInputPackageV1 {
            package_digest: package_digest(&bytes),
            package_bytes: &bytes,
            limits: crate::edict_read::ReadLimits {
                evaluation: crate::edict_pure::EvaluationLimits {
                    max_package_bytes: usize::MAX,
                    max_input_bytes: usize::MAX,
                    max_steps: open.steps(),
                    max_allocated_bytes: open.allocated_bytes(),
                    max_output_bytes: open.output_bytes(),
                },
                max_reads: open.reads(),
                max_read_bytes: open.read_bytes(),
            },
            schema_identity: SCHEMA,
        },
        &invocation,
    )
}

/// Control: a true predicate with a current basis passes every step.
#[test]
fn true_predicate_on_a_current_basis_is_admitted() {
    assert_eq!(
        check(b"hello", address().local_id.0).map_err(|e| e.kind()),
        Ok(())
    );
}

/// N10 rule 4 step 5: a false authored predicate (`expected` is empty) on a
/// current basis is `ApplicationInputMismatch`, flag 1 (C016 N2 rule 7).
#[test]
fn false_predicate_is_application_input_mismatch() {
    let error = check(b"", address().local_id.0).expect_err("the predicate is false");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
    );
    assert!(!error.is_void());
}

/// N10 rule 4: step 4 precedes step 5, so an input that is both stale and
/// predicate-false is `BasisMismatch`.
#[test]
fn stale_and_false_predicate_is_basis_mismatch() {
    let error = check(b"", [0x22; 32]).expect_err("the basis is stale");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );
}
