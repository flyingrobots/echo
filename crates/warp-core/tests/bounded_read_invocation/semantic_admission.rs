// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The semantic checks of ruling C005 at public invocation admission
//! (flyingrobots/echo#1055), against the eleven-field package that carries
//! `U` (C008; installed only with a verified `U`, C015 rule 6).
//!
//! CANDIDATE STACK: the installed package is `provisional-native-package.hex`,
//! Echo's native lowerer's output for the compiler `E` (`75f78f51`) target
//! IR, from the provisional format branch. The final format change (#1052)
//! replaces it with the component-built retained fixture; these tests must
//! then be re-run against that fixture.

use super::*;

const CANDIDATE_HEX: &str =
    include_str!("../fixtures/ambyte-node-atom-read/provisional-native-package.hex");

/// `U` of the retained program under `ambyte-tariff/2`: `(5 + 1,048,576) +
/// 2 + 1` (C005, "What `B` is"; tariff decision, Table 4), the value the
/// package's two bound fields carry and installation verifies.
pub(super) const U: u64 = 5 + 1_048_576 + 2 + 1;

/// The package's declared `max_steps` (C005 Table 26, row "B = 1,048,576").
const MAX_STEPS: u64 = 1_048_576;

pub(super) fn candidate_bytes() -> Vec<u8> {
    unhex(CANDIDATE_HEX)
}

/// The golden, bound to the installed candidate package and changed once.
pub(super) fn invocation(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let package_id = domain_hash(b"echo:operation-package:v1\0", &candidate_bytes());
    mutated(|value| {
        set(value, "package_id", Value::Bytes(package_id.to_vec()));
        change(value);
    })
}

pub(super) fn with_units(units: u64) -> impl FnOnce(&mut Value) {
    move |value| {
        *field_mut(field_mut(value, "semantic_budget"), "units") = Value::Integer(units.into());
    }
}

fn with_tariff(tariff: &'static str) -> impl FnOnce(&mut Value) {
    move |value| {
        *field_mut(field_mut(value, "semantic_budget"), "tariff") = Value::Text(tariff.to_owned());
    }
}

fn submit(invocation: Vec<u8>) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    submit_installed(
        runtime_host_installing(candidate_bytes(), OPEN_HOST, Wal::Off),
        invocation,
    )
}

/// The operational check that follows the semantic ones (C005 step 4). The
/// golden delegates 1 step, below `R`'s 67 (Table 31g), so since
/// flyingrobots/echo#1081 compares `R` the refusal is a step shortfall, not
/// `NoProvedBound`.
#[allow(clippy::unnecessary_wraps)] // compared with `Option` refusals
pub(super) fn operational_refusal() -> Option<EchoOperationInvocationAdmissionErrorKind> {
    Some(
        EchoOperationInvocationAdmissionErrorKind::OperationalRequirementExceeded {
            reason: EchoOperationOperationalRequirementReasonV1::StepsShortfall,
        },
    )
}

const EXCEEDED: Option<EchoOperationInvocationAdmissionErrorKind> =
    Some(EchoOperationInvocationAdmissionErrorKind::SemanticBudgetExceeded);

/// echo#1055, first test: `B = U - 1` is refused for the semantic budget.
#[test]
fn bounded_read_refused_at_u_minus_one() {
    assert_eq!(submit(invocation(with_units(U - 1))), EXCEEDED);
}

/// C005 Table 26: `B = 0` and `B = max_steps` are below `U`.
#[test]
fn budgets_below_u_are_refused() {
    for units in [0, MAX_STEPS] {
        assert_eq!(
            submit(invocation(with_units(units))),
            EXCEEDED,
            "B = {units}"
        );
    }
}

/// C005 Table 26: `B = U` and `B = 2^64 - 1` pass the semantic checks and
/// reach the operational check, which has no proved bound to compare yet.
#[test]
fn budgets_at_or_above_u_reach_operational_refusal() {
    for units in [U, u64::MAX] {
        assert_eq!(
            submit(invocation(with_units(units))),
            operational_refusal(),
            "B = {units}"
        );
    }
}

/// C005, "The tariff that `B` is counted in", check 2.
#[test]
fn invocation_tariff_mismatch() {
    assert_eq!(
        submit(invocation(with_tariff("ambyte-oracle-tariff/1"))),
        Some(EchoOperationInvocationAdmissionErrorKind::TariffMismatch)
    );
}

/// C007 order: a tariff mismatch precedes `U > B`.
#[test]
fn tariff_mismatch_precedes_semantic_budget() {
    assert_eq!(
        submit(invocation(|value| {
            with_tariff("ambyte-oracle-tariff/1")(value);
            with_units(0)(value);
        })),
        Some(EchoOperationInvocationAdmissionErrorKind::TariffMismatch)
    );
}

/// C007 order: a step-A refusal precedes every C005 check. A delegated step
/// budget one above the package's declared `max_steps` exceeds the installed
/// effective budget (C006 rule 6), which is `BudgetExceeded` in step A.
#[test]
fn step_a_budget_refusal_precedes_semantic_budget() {
    assert_eq!(
        submit(invocation(|value| {
            *field_mut(field_mut(value, "delegated_budget"), "steps") =
                Value::Integer((MAX_STEPS + 1).into());
            with_units(0)(value);
        })),
        Some(EchoOperationInvocationAdmissionErrorKind::BudgetExceeded)
    );
}
