// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Static admission against the operational requirement `R`
//! (flyingrobots/echo#1081; ruling C006 rule 4; `R` from the derivation of
//! flyingrobots/echo#1080, Table 31g).
//!
//! CANDIDATE STACK: the installed package is the provisional eleven-field
//! package of `semantic_admission`; re-run on the final format (#1052).
//!
//! An invocation that passes every admission check reaches the Action
//! route's execution frontier and is refused there as `ExecutionUnavailable`
//! until flyingrobots/echo#1047 dispatches bounded reads; nothing executes
//! or settles (asserted by `tick_admission`).

use super::semantic_admission::{candidate_bytes, invocation, with_units, U};
use super::*;

/// `M` = `E` = 1,048,576 for the retained package (Table 31g).
const M: u64 = 1_048_576;

/// Table 31g's `R` of the retained package, derived from its formulas:
/// steps 67; allocation `3,588 + 4M + 4E`; output `h(M) + M` with `h(M)` =
/// 5, the CBOR head of a length above `2^16 - 1`; one read; `M` read bytes.
const R_STEPS: u64 = 67;
const R_ALLOCATED: u64 = 3_588 + 4 * M + 4 * M;
const R_OUTPUT: u64 = 5 + M;
const R_READS: u64 = 1;
const R_READ_BYTES: u64 = M;

const R_HOST: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(R_STEPS, R_ALLOCATED, R_OUTPUT, R_READS, R_READ_BYTES);

/// The golden at `B = U`, delegating `steps` and `read_bytes`.
fn delegating(units: u64, steps: u64, read_bytes: u64) -> Vec<u8> {
    invocation(move |value| {
        with_units(units)(value);
        set(
            value,
            "delegated_budget",
            Value::Map(vec![
                (text("steps"), Value::Integer(steps.into())),
                (text("read_bytes"), Value::Integer(read_bytes.into())),
                (text("write_bytes"), Value::Integer(0.into())),
            ]),
        );
    })
}

fn submit_under(host: EchoOperationBoundedReadCeilingsV1, invocation: Vec<u8>) -> Option<Kind> {
    submit_installed(
        runtime_host_installing(candidate_bytes(), host, Wal::Off),
        invocation,
    )
}

type Kind = EchoOperationInvocationAdmissionErrorKind;

#[allow(clippy::unnecessary_wraps)] // compared with `Option` refusals
fn short(reason: EchoOperationOperationalRequirementReasonV1) -> Option<Kind> {
    Some(Kind::OperationalRequirementExceeded { reason })
}

/// The frontier after full admission (module docs).
const ADMITTED: Option<Kind> = Some(Kind::ExecutionUnavailable);

/// First test of the plan: the delegated steps one below `R`.
#[test]
fn delegated_allowance_one_below_r_is_refused() {
    assert_eq!(
        submit_under(OPEN_HOST, delegating(U, R_STEPS - 1, R_READ_BYTES)),
        short(EchoOperationOperationalRequirementReasonV1::StepsShortfall)
    );
}

/// The delegated read bytes one below `R`.
#[test]
fn delegated_read_bytes_one_below_r_is_refused() {
    assert_eq!(
        submit_under(OPEN_HOST, delegating(U, R_STEPS, R_READ_BYTES - 1)),
        short(EchoOperationOperationalRequirementReasonV1::ReadBytesShortfall)
    );
}

/// Each host ceiling one below `R`, with every other allowance at `R`:
/// allocation, output (the projection's output ceiling enters the same
/// three-way minimum) and read count.
#[test]
fn each_host_ceiling_one_below_r_is_refused() {
    use EchoOperationOperationalRequirementReasonV1 as Reason;
    let cases = [
        (
            EchoOperationBoundedReadCeilingsV1::new(
                R_STEPS,
                R_ALLOCATED - 1,
                R_OUTPUT,
                R_READS,
                R_READ_BYTES,
            ),
            Reason::AllocatedBytesShortfall,
        ),
        (
            EchoOperationBoundedReadCeilingsV1::new(
                R_STEPS,
                R_ALLOCATED,
                R_OUTPUT - 1,
                R_READS,
                R_READ_BYTES,
            ),
            Reason::OutputBytesShortfall,
        ),
        (
            EchoOperationBoundedReadCeilingsV1::new(
                R_STEPS,
                R_ALLOCATED,
                R_OUTPUT,
                R_READS - 1,
                R_READ_BYTES,
            ),
            Reason::ReadsShortfall,
        ),
    ];
    for (host, reason) in cases {
        assert_eq!(
            submit_under(host, delegating(U, R_STEPS, R_READ_BYTES)),
            short(reason),
            "{reason:?}"
        );
    }
}

/// The retained package with every effective allowance at exactly `R` and
/// `B = U` passes every admission check.
#[test]
fn retained_program_admitted_at_exactly_r_and_b_equal_u() {
    assert_eq!(
        submit_under(R_HOST, delegating(U, R_STEPS, R_READ_BYTES)),
        ADMITTED
    );
}

/// `U <= B` is still checked independently, and first: at `B = U - 1`
/// with allowances at `R` the refusal is the semantic one (#1190).
#[test]
fn b_one_below_u_is_still_refused() {
    assert_eq!(
        submit_under(R_HOST, delegating(U - 1, R_STEPS, R_READ_BYTES)),
        Some(Kind::SemanticBudgetExceeded)
    );
}

/// The golden's declared aperture, `N` of C009's worked example.
fn golden_aperture() -> EchoOperationReadApertureV1 {
    EchoOperationReadApertureV1::new(vec![aperture_key(0x31, 0x41), aperture_key(0x31, 0x42)])
        .unwrap()
}

fn grant(
    read_atoms: bool,
    authorization: EchoBoundedReadAuthorizationV1,
) -> EchoBoundedReadGrantV1 {
    let capabilities = if read_atoms {
        vec![EchoBoundedReadCapabilityV1::ReadAtoms]
    } else {
        Vec::new()
    };
    EchoBoundedReadGrantV1::new(capabilities, vec![authorization]).unwrap()
}

fn nodes_on(worldline_id: WorldlineId, nodes: Vec<NodeKey>) -> EchoBoundedReadAuthorizationV1 {
    EchoBoundedReadAuthorizationV1::Nodes {
        worldline_id,
        nodes,
    }
}

/// Installs the candidate under `R_HOST` with `grant` by the paired
/// installer, submits the admissible invocation naming it, and runs a pass.
fn submit_with_grant(grant: &EchoBoundedReadGrantV1) -> Option<Kind> {
    let (mut owner, head_key) = runtime_host_installing(candidate_bytes(), R_HOST, Wal::Off);
    owner
        .install_bounded_read_admission_v1(policy_for_grant(grant.identity()), grant.clone())
        .unwrap();
    let bytes = naming_grant(&delegating(U, R_STEPS, R_READ_BYTES), grant.identity());
    let submission = submit_only(&mut owner, head_key, bytes);
    tick_admission(&mut owner, submission)
}

#[allow(clippy::unnecessary_wraps)] // compared with `Option` refusals
fn unauthorized() -> Option<Kind> {
    Some(Kind::ReadApertureUnauthorized {
        aperture_digest: echo_operation_read_aperture_digest_v1(&golden_aperture()),
    })
}

/// Public form owed by #1078 (C009 Table 61, grant C): `[N']` on `W`
/// refuses the declared `[N]` with the declared aperture's digest; nothing
/// is evaluated or settled.
#[test]
fn unauthorized_aperture_is_refused_before_selection() {
    let c = grant(
        true,
        nodes_on(host_worldline(), vec![aperture_key(0x31, 0x43)]),
    );
    assert_eq!(submit_with_grant(&c), unauthorized());
}

/// C009 Table 61, grant C′ (no `ReadAtoms`): the same refusal. The public
/// tick form `aperture_refusal_without_read_capability_aborts_no_peer` is
/// owed by flyingrobots/echo#1047, which enables the tick route.
#[test]
fn aperture_refusal_without_read_capability_is_refused_at_public_admission() {
    let c_prime = grant(
        false,
        nodes_on(host_worldline(), vec![aperture_key(0x31, 0x43)]),
    );
    assert_eq!(submit_with_grant(&c_prime), unauthorized());
}

/// C009 Table 61, grant A and grant A′ (whole worldline): admitted.
#[test]
fn authorized_and_whole_worldline_grants_admit() {
    let a = grant(
        true,
        nodes_on(host_worldline(), golden_aperture().entries().to_vec()),
    );
    let a_prime = grant(
        true,
        EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: host_worldline(),
        },
    );
    assert_eq!(submit_with_grant(&a), ADMITTED);
    assert_eq!(submit_with_grant(&a_prime), ADMITTED);
}

/// C009 Table 61, grant B: admission does not check the capability (C006).
#[test]
fn admission_does_not_refuse_missing_capability() {
    let b = grant(
        false,
        nodes_on(host_worldline(), golden_aperture().entries().to_vec()),
    );
    assert_eq!(submit_with_grant(&b), ADMITTED);
}

/// C009 boundary vector 4: admission checks the aperture against the
/// worldline of the submission's writer head. A grant authorizing only
/// another worldline refuses on this host's head; one authorizing this
/// head's worldline admits.
#[test]
fn admission_receives_the_submissions_worldline() {
    let other = WorldlineId::from_bytes([0x77; 32]);
    let elsewhere = grant(true, nodes_on(other, golden_aperture().entries().to_vec()));
    assert_eq!(submit_with_grant(&elsewhere), unauthorized());
    let here = grant(
        true,
        nodes_on(host_worldline(), golden_aperture().entries().to_vec()),
    );
    assert_eq!(submit_with_grant(&here), ADMITTED);
}
