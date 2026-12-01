// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The bounded-read grant at public invocation admission and on the public
//! host (flyingrobots/echo#1078; ruling C009, "Installation, consistency and
//! revocation" and "Admission", Table 60).
//!
//! CANDIDATE STACK: the installed package is the provisional eleven-field
//! package of `semantic_admission`; re-run on the final format (#1052).
//!
//! The golden delegates 1 step, below `R`, so every case here stops at the
//! operational check, which precedes the aperture check (C007). The public
//! aperture and admission forms are in `operational_admission`
//! (flyingrobots/echo#1081).

use super::semantic_admission::{candidate_bytes, invocation, operational_refusal, with_units, U};
use super::*;

/// `N'`: a key outside the golden's aperture `[(0x31, 0x41), (0x31, 0x42)]`.
fn n_prime() -> NodeKey {
    aperture_key(0x31, 0x43)
}

/// C009 Table 61, grant C: `ReadAtoms`, authorizing only `[N']` on `W`.
fn grant_c() -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: host_worldline(),
            nodes: vec![n_prime()],
        }],
    )
    .expect("a lawful grant")
}

/// A host with the candidate package and no grant, then `grant` installed
/// with its policy by the paired installer.
fn host_with(grant: EchoBoundedReadGrantV1) -> (TrustedRuntimeHost, WriterHeadKey) {
    let (mut owner, head_key) = runtime_host_installing(candidate_bytes(), OPEN_HOST, Wal::Off);
    owner
        .install_bounded_read_admission_v1(policy_for_grant(grant.identity()), grant)
        .expect("the policy names the grant");
    (owner, head_key)
}

/// Submits `invocation` naming `grant` to `owner` and runs one pass.
fn submit_naming(
    (mut owner, head_key): (TrustedRuntimeHost, WriterHeadKey),
    grant: &EchoBoundedReadGrantV1,
    invocation: Vec<u8>,
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    let submission_id = submit_only(
        &mut owner,
        head_key,
        naming_grant(&invocation, grant.identity()),
    );
    tick_admission(&mut owner, submission_id)
}

/// Acceptance: `U > B` with an unauthorized aperture (grant C) reports
/// `SemanticBudgetExceeded` (C005 checks precede the aperture, C007).
#[test]
fn semantic_refusal_precedes_aperture_refusal() {
    assert_eq!(
        submit_naming(
            host_with(grant_c()),
            &grant_c(),
            invocation(with_units(U - 1))
        ),
        Some(EchoOperationInvocationAdmissionErrorKind::SemanticBudgetExceeded)
    );
}

/// Acceptance: an unauthorized aperture (grant C) with `B = U` reports
/// `OperationalRequirementExceeded` (a step shortfall since #1081; `NoProvedBound` before it) (C009 Table 60, row 3).
#[test]
fn operational_refusal_precedes_aperture_refusal() {
    assert_eq!(
        submit_naming(host_with(grant_c()), &grant_c(), invocation(with_units(U))),
        operational_refusal()
    );
}

/// Acceptance, public half: a whole-worldline grant (A′) at public
/// admission still stops at the operational check, which precedes the aperture.
#[test]
fn whole_worldline_grant_reaches_the_operational_check() {
    assert_eq!(
        submit_naming(
            host_with(fixture_grant()),
            &fixture_grant(),
            invocation(with_units(U))
        ),
        operational_refusal()
    );
}

/// C009 installation witness, case 2: a policy naming another grant's
/// identity is refused with its grant, and the host is unchanged: the grant
/// installed before still admits to the same step, and the refused pair's
/// identity is still a mismatch.
#[test]
fn mismatched_pair_is_refused_and_leaves_the_host_unchanged() {
    let (mut owner, head_key) = host_with(fixture_grant());
    assert_eq!(
        owner.install_bounded_read_admission_v1(
            policy_for_grant(grant_c().identity()),
            fixture_grant()
        ),
        Err(EchoBoundedReadAdmissionPairMismatchV1)
    );
    let still_a = submit_only(
        &mut owner,
        head_key,
        naming_grant(&invocation(with_units(U)), fixture_grant().identity()),
    );
    assert_eq!(tick_admission(&mut owner, still_a), operational_refusal());
    let refused_c = submit_only(
        &mut owner,
        head_key,
        naming_grant(&invocation(with_units(U)), grant_c().identity()),
    );
    assert_eq!(
        tick_admission(&mut owner, refused_c),
        Some(EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch)
    );
}

/// C009 installation witness, case 3 and its continuation: with policy A
/// and no grant, a bounded read is skipped, pending without a code, with no
/// outcome, and the diagnostic says it awaits a grant; installing grant A
/// lets the same submission pass the skip on a later pass without
/// resubmission. It then stops at the operational check; admission is shown by
/// flyingrobots/echo#1081.
#[test]
fn policy_without_grant_skips_until_the_grant_is_installed() {
    let (mut owner, head_key) = runtime_host_installing(candidate_bytes(), OPEN_HOST, Wal::Off);
    let grant = fixture_grant();
    owner.install_echo_operation_action_admission_policy_v1(policy_for_grant(grant_c().identity()));
    owner.install_echo_operation_action_admission_policy_v1(policy_for_grant(grant.identity()));
    let submission = submit_only(
        &mut owner,
        head_key,
        naming_grant(&invocation(with_units(U)), grant.identity()),
    );
    for _ in 0..2 {
        assert_eq!(tick_admission(&mut owner, submission), None);
        assert!(owner.echo_operation_action_awaits_bounded_read_grant_v1(&submission));
    }
    owner
        .install_bounded_read_admission_v1(policy_for_grant(grant.identity()), grant)
        .expect("the policy names the grant");
    assert_eq!(
        tick_admission(&mut owner, submission),
        operational_refusal()
    );
    assert!(!owner.echo_operation_action_awaits_bounded_read_grant_v1(&submission));
}

/// C009 installation witness, case 5: a grant-identity mismatch with no
/// grant installed is `AuthorityGrantMismatch`, not skipped.
#[test]
fn grant_mismatch_without_an_installed_grant_is_refused_not_skipped() {
    let (mut owner, head_key) = runtime_host_installing(candidate_bytes(), OPEN_HOST, Wal::Off);
    owner.install_echo_operation_action_admission_policy_v1(policy_for_grant(grant_c().identity()));
    let submission = submit_only(
        &mut owner,
        head_key,
        naming_grant(&invocation(with_units(U)), [0x11; 32]),
    );
    assert_eq!(
        tick_admission(&mut owner, submission),
        Some(EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch)
    );
    assert!(!owner.echo_operation_action_awaits_bounded_read_grant_v1(&submission));
}

/// The existing installer removes an installed grant that disagrees with
/// the new policy (C009): after policy C replaces pair A, reinstalling
/// policy A alone finds no grant, so a submission naming A is skipped.
#[test]
fn policy_installer_removes_a_disagreeing_grant() {
    let (mut owner, head_key) = host_with(fixture_grant());
    let a = fixture_grant().identity();
    owner.install_echo_operation_action_admission_policy_v1(policy_for_grant(grant_c().identity()));
    owner.install_echo_operation_action_admission_policy_v1(policy_for_grant(a));
    let submission = submit_only(
        &mut owner,
        head_key,
        naming_grant(&invocation(with_units(U)), a),
    );
    assert_eq!(tick_admission(&mut owner, submission), None);
    assert!(owner.echo_operation_action_awaits_bounded_read_grant_v1(&submission));
}

/// C009 Table 60 witness: an earlier step-A failure (an operation
/// coordinate the package does not have) combined with a grant mismatch
/// reports the earlier failure.
#[test]
fn earlier_step_a_failure_precedes_grant_mismatch() {
    let (mut owner, head_key) = host_with(fixture_grant());
    let both = naming_grant(
        &invocation(|value| set(value, "operation_coordinate", text("other.coordinate@1.op"))),
        grant_c().identity(),
    );
    let submission = submit_only(&mut owner, head_key, both);
    assert_eq!(
        tick_admission(&mut owner, submission),
        Some(EchoOperationInvocationAdmissionErrorKind::OperationCoordinateMismatch)
    );
}

/// The refusal evidence's digest is public and stable for the golden's
/// aperture, so a refusal record can name it.
#[test]
fn aperture_digest_is_public_and_depends_on_the_aperture() {
    let golden_aperture =
        EchoOperationReadApertureV1::new(vec![aperture_key(0x31, 0x41), aperture_key(0x31, 0x42)])
            .unwrap();
    let other = EchoOperationReadApertureV1::new(vec![n_prime()]).unwrap();
    assert_ne!(
        echo_operation_read_aperture_digest_v1(&golden_aperture),
        echo_operation_read_aperture_digest_v1(&other)
    );
}
