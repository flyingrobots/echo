// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1371: recovery of a tag 10 record by code (C016 N10,
//! Table 71 and Table 72), at `admission_refusal_recovers_v1`, the function
//! WAL activation calls for every durable refusal.
//!
//! Each vector is a record, the retained invocation bytes and the
//! installation the invocation names. The expected verdicts come from the
//! "Required outcomes" list of C016, not from the code under test: a
//! reconstructable code is accepted exactly when the writer's own checks
//! emit it, and an attested code (7, 8, 9 cause 2, 15) exactly when every
//! reconstructable check before it passes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::bounded_read_evaluator::tests::{
    admitted_on, atom, basis, document, input, installed, key, state,
};
use super::fixed_characterization_tests::{
    compare_and_set_installation, compare_and_set_invocation, create_invocation, node,
    package_budget, state_with,
};
use super::*;

/// A tag 10 record of `(code, cause)`. Its identity is bound to the
/// envelope by a separate check, so it is not part of these vectors.
fn record(code: u8, cause: Option<u8>) -> AdmissionRefusalRecordV1 {
    AdmissionRefusalRecordV1 {
        submission_id: [1; 32],
        ingress_id: [2; 32],
        code,
        cause,
        aperture_digest: (code == 15).then_some([3; 32]),
        detail: String::new(),
        admission_policy_id: [4; 32],
        identity_flag: if code == 1 { 2 } else { 1 },
        identity: [5; 32],
    }
}

fn verdict(
    code: u8,
    cause: Option<u8>,
    installed: Option<&InstalledEchoOperation>,
    bytes: &[u8],
) -> Result<(), &'static str> {
    admission_refusal_recovers_v1(&record(code, cause), installed, bytes)
}

/// A compare-and-set of a present node under `budget`: every check passes.
fn cas_bytes(budget: EchoOperationBudgetV1) -> (InstalledEchoOperation, Vec<u8>) {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation = compare_and_set_invocation(&cas, &state, present, b"before", b"after", budget);
    let bytes = invocation.to_canonical_bytes().expect("invocation encodes");
    (cas, bytes)
}

/// The retained bounded read of `first` expecting `hello`, its application
/// basis `value`, under `delegated` steps and the fixture's other limits.
fn read_bytes(value: Option<Hash>, steps: u64) -> (InstalledEchoOperation, Vec<u8>) {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let fixture = basis(&state);
    let on = EchoOperationEvaluationBasisV1::new(
        fixture.writer_head(),
        fixture.worldline_tick(),
        None,
        state.state_root(),
        fixture.commit_id(),
        EchoOperationApplicationBasisV1::new(
            installed.application_basis_schema_identity,
            value.unwrap_or(first.local_id.0),
        ),
    );
    let mut read = admitted_on(
        &installed,
        on,
        input(first, document(), b"hello"),
        vec![first],
    );
    let ceiling = installed.budget_ceiling;
    read.invocation.delegated_budget =
        EchoOperationBudgetV1::new(steps, ceiling.read_bytes(), ceiling.write_bytes());
    let bytes = read.invocation.to_canonical_bytes().expect("encodes");
    (installed, bytes)
}

/// Item 42: code 6 for an input whose pure steps all pass is refused; the
/// control, a compare-and-set that passes every check, is admitted.
#[test]
fn code_6_for_a_passing_input_is_refused() {
    let (cas, bytes) = cas_bytes(package_budget());
    assert!(verdict(6, Some(1), Some(&cas), &bytes).is_err());
    let (read, bytes) = read_bytes(None, 67);
    for cause in 1..=3 {
        assert!(verdict(6, Some(cause), Some(&read), &bytes).is_err());
    }
}

/// Item 43: code 1 for an Action whose inner invocation bytes do not
/// decode is accepted; code 1 for one whose inner invocation decodes is
/// refused.
#[test]
fn code_1_is_accepted_exactly_for_bytes_that_do_not_decode() {
    let (cas, bytes) = cas_bytes(package_budget());
    assert_eq!(verdict(1, None, Some(&cas), &[0xff, 0x00]), Ok(()));
    assert!(verdict(1, None, Some(&cas), &bytes).is_err());
    // A record of another code for undecodable bytes is refused too.
    assert!(verdict(2, None, None, &[0xff, 0x00]).is_err());
}

/// Item 44: code 2 is accepted when no installation of the named package
/// precedes the record, and refused for a package installed there.
#[test]
fn code_2_follows_the_installation_at_the_record() {
    let (cas, bytes) = cas_bytes(package_budget());
    assert_eq!(verdict(2, None, None, &bytes), Ok(()));
    assert!(verdict(2, None, Some(&cas), &bytes).is_err());
}

/// Item 44: code 12 whose invocation tariff equals the installed tariff is
/// refused; code 12 for an unequal tariff is accepted. Code 11 is refused
/// for an installed tariff that is supported, and for a read whose checks
/// before the grant lookup fail.
#[test]
fn tariff_codes_are_re_evaluated() {
    let (read, bytes) = read_bytes(None, 67);
    assert!(verdict(12, None, Some(&read), &bytes).is_err());
    assert!(verdict(11, None, Some(&read), &bytes).is_err());
    let mut invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    let fields = invocation.bounded_read.as_mut().unwrap();
    fields.semantic_budget =
        EchoOperationSemanticBudgetV1::new("ambyte-tariff/1", fields.semantic_budget.units())
            .unwrap();
    let other_tariff = invocation.to_canonical_bytes().unwrap();
    assert_eq!(verdict(12, None, Some(&read), &other_tariff), Ok(()));
    // A coordinate mismatch (code 4) precedes the grant lookup.
    invocation.operation_coordinate = "another-coordinate".to_owned();
    let wrong_coordinate = invocation.to_canonical_bytes().unwrap();
    assert!(verdict(11, None, Some(&read), &wrong_coordinate).is_err());
    assert_eq!(verdict(4, None, Some(&read), &wrong_coordinate), Ok(()));
}

/// Item 45: code 9 cause 3, a compare-and-set delegated three steps under
/// its four-step minimum with a ceiling that admits it, is accepted; cause
/// 1 for a delegation that fits the package ceiling is refused.
#[test]
fn budget_causes_1_and_3_are_re_evaluated() {
    let (cas, short) = cas_bytes(EchoOperationBudgetV1::new(3, 4_096, 4_096));
    assert_eq!(verdict(9, Some(3), Some(&cas), &short), Ok(()));
    assert!(verdict(9, Some(1), Some(&cas), &short).is_err());
    let (cas, over) = cas_bytes(EchoOperationBudgetV1::new(17, 4_096, 4_096));
    assert_eq!(verdict(9, Some(1), Some(&cas), &over), Ok(()));
    assert!(verdict(9, Some(3), Some(&cas), &over).is_err());
}

/// Item 46: code 9 cause 2 attests the policy comparison only. With the
/// package ceiling passing it is accepted; a delegation that also exceeds
/// the package ceiling is refused (the writer would have emitted cause 1).
#[test]
fn budget_cause_2_requires_the_package_ceiling() {
    let (cas, fits) = cas_bytes(package_budget());
    assert_eq!(verdict(9, Some(2), Some(&cas), &fits), Ok(()));
    let (cas, over) = cas_bytes(EchoOperationBudgetV1::new(17, 4_096, 4_096));
    assert!(verdict(9, Some(2), Some(&cas), &over).is_err());
}

/// Item 46: each partly attested code with a preceding reconstructable
/// check that fails is refused, and accepted when every one passes.
#[test]
fn attested_codes_require_their_preceding_checks() {
    let (cas, bytes) = cas_bytes(package_budget());
    for code in [7, 8] {
        assert_eq!(verdict(code, None, Some(&cas), &bytes), Ok(()));
        // Not installed (code 2) precedes the policy.
        assert!(verdict(code, None, None, &bytes).is_err());
    }
    // A create-if-absent invocation names the compare-and-set package
    // under another coordinate: code 4 precedes the policy.
    let cas_installed = compare_and_set_installation();
    let mut create = create_invocation(
        &cas_installed,
        &state_with(&[]),
        node("absent"),
        b"after",
        package_budget(),
    );
    create.package_id = cas_installed.package_id();
    let create = create.to_canonical_bytes().unwrap();
    assert!(verdict(7, None, Some(&cas_installed), &create).is_err());
    assert!(verdict(9, Some(2), Some(&cas_installed), &create).is_err());
    // Code 15: the read's checks up to the aperture pass, so it is
    // accepted; with a 66-step delegation `StepsShortfall` precedes it.
    let (read, bytes) = read_bytes(None, 67);
    assert_eq!(verdict(15, None, Some(&read), &bytes), Ok(()));
    let (read, short) = read_bytes(None, 66);
    assert!(verdict(15, None, Some(&read), &short).is_err());
}

/// Item 29: code 14 reason 2 for a 66-step delegation under the 67-step
/// requirement, where the delegation-capped allowance is 66, is accepted,
/// re-evaluated by `operational_admission_v1`; for 67 steps it is refused.
#[test]
fn steps_shortfall_is_re_evaluated() {
    let (read, short) = read_bytes(None, 66);
    assert_eq!(verdict(14, Some(2), Some(&read), &short), Ok(()));
    assert!(verdict(14, Some(1), Some(&read), &short).is_err());
    let (read, exact) = read_bytes(None, 67);
    assert!(verdict(14, Some(2), Some(&read), &exact).is_err());
}

/// Item 25: a 31-byte selected field gives code 6 cause 2, flag 1, accepted
/// on recovery; code 10 cause 2 for an unequal selection is accepted, and
/// refused for an equal one.
#[test]
fn basis_selection_codes_are_re_evaluated() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let short = encode_canonical_cbor_v1(&map_value([
        (
            "address",
            map_value([
                ("nodeId", CanonicalValueV1::Bytes(vec![7; 31])),
                ("typeId", CanonicalValueV1::Bytes(document().0.to_vec())),
                ("warpId", CanonicalValueV1::Bytes(first.warp_id.0.to_vec())),
            ]),
        ),
        ("expected", CanonicalValueV1::Bytes(b"hello".to_vec())),
    ]))
    .unwrap();
    let fixture = basis(&state);
    let on = EchoOperationEvaluationBasisV1::new(
        fixture.writer_head(),
        fixture.worldline_tick(),
        None,
        state.state_root(),
        fixture.commit_id(),
        EchoOperationApplicationBasisV1::new(
            installed.application_basis_schema_identity,
            first.local_id.0,
        ),
    );
    let read = admitted_on(&installed, on, short, vec![first]);
    let short = read.canonical_invocation_bytes.clone();
    // The writer's record: code 6 cause 2 with flag 1.
    let error = admit_action_invocation_v1(
        Some(&installed),
        read.admission_policy,
        &short,
        EchoOperationEvaluationAuthorityV1::new(),
        Some(BoundedReadAdmissionAuthorityV1 {
            grant: read.bounded_read_grant(),
            worldline: read.evaluation_basis().writer_head().worldline_id,
        }),
    )
    .expect_err("a 31-byte node id selects no basis");
    let written = admission_refusal_record_v1([1; 32], [2; 32], &error, [4; 32], &short, &[])
        .expect("a tag 10 form");
    assert_eq!(
        (written.code, written.cause, written.identity_flag),
        (6, Some(2), 1)
    );
    assert_eq!(verdict(6, Some(2), Some(&installed), &short), Ok(()));
    assert!(verdict(6, Some(1), Some(&installed), &short).is_err());

    let (read, unequal) = read_bytes(Some([3; 32]), 67);
    assert_eq!(verdict(10, Some(2), Some(&read), &unequal), Ok(()));
    let (read, equal) = read_bytes(None, 67);
    assert!(verdict(10, Some(2), Some(&read), &equal).is_err());
}
