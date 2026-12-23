// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Static admission against the operational requirement `R`
//! (flyingrobots/echo#1081; ruling C006 rule 4; `R` from the derivation of
//! flyingrobots/echo#1080, Table 31g).
//!
//! The installed package is the retained compiler-produced package. A
//! refusal is observed through one public pass (`tick_admission`, which
//! asserts nothing executed or settled). An invocation that passes every
//! admission check is the root read of `tick::read_root_invocation`, on the
//! host's current basis, and the same pass evaluates and commits it.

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
        runtime_host_installing(candidate_bytes(), host, Wal::Off, None),
        invocation,
    )
}

type Kind = EchoOperationInvocationAdmissionErrorKind;

#[allow(clippy::unnecessary_wraps)] // compared with `Option` refusals
fn short(reason: EchoOperationOperationalRequirementReasonV1) -> Option<Kind> {
    Some(Kind::OperationalRequirementExceeded { reason })
}

/// The root read of `tick::read_root_invocation` at `B = units`,
/// delegating `steps` and `read_bytes`, naming `grant`, on a host whose
/// root holds the `document` atom `hello`, the package installed under
/// `host`, and `grant` installed with its policy. Runs one public pass and
/// returns the admission refusal and the settled outcome.
fn read_root_under(
    host: EchoOperationBoundedReadCeilingsV1,
    grant: &EchoBoundedReadGrantV1,
    units: u64,
    steps: u64,
    read_bytes: u64,
) -> (
    Option<Kind>,
    Option<warp_core::EchoOperationActionOutcomeV1>,
) {
    read_root_changed(host, grant, units, steps, read_bytes, |_| {})
}

/// As `read_root_under`, with `change` applied to the invocation last.
fn read_root_changed(
    host: EchoOperationBoundedReadCeilingsV1,
    grant: &EchoBoundedReadGrantV1,
    units: u64,
    steps: u64,
    read_bytes: u64,
    change: impl FnOnce(&mut Value),
) -> (
    Option<Kind>,
    Option<warp_core::EchoOperationActionOutcomeV1>,
) {
    let (mut owner, head_key) = runtime_host_installing(
        candidate_bytes(),
        host,
        Wal::Off,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(
                super::tick::document(),
                bytes::Bytes::from_static(b"hello"),
            ),
        )),
    );
    owner
        .install_bounded_read_admission_v1(policy_for_grant(grant.identity()), grant.clone())
        .unwrap();
    let mut value =
        decode_canonical_cbor_v1(&super::tick::read_root_invocation(&owner, head_key)).unwrap();
    with_units(units)(&mut value);
    set(
        &mut value,
        "delegated_budget",
        Value::Map(vec![
            (text("steps"), Value::Integer(steps.into())),
            (text("read_bytes"), Value::Integer(read_bytes.into())),
            (text("write_bytes"), Value::Integer(0.into())),
        ]),
    );
    set(
        &mut value,
        "authority_grant_identity",
        Value::Bytes(grant.identity().to_vec()),
    );
    change(&mut value);
    let submission = submit_only(
        &mut owner,
        head_key,
        encode_canonical_cbor_v1(&value).unwrap(),
    );
    owner.tick_once().expect("the pass runs");
    (
        owner.echo_operation_action_admission_obstruction_v1(&submission),
        owner.echo_operation_action_outcome_v1(&submission).cloned(),
    )
}

fn committed(
    result: &(
        Option<Kind>,
        Option<warp_core::EchoOperationActionOutcomeV1>,
    ),
) -> bool {
    matches!(
        result,
        (
            None,
            Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
        )
    )
}

/// Grant A of C009 Table 61 for the root read: `["ReadAtoms"]`, `[root]`
/// on the host's worldline.
fn root_grant(read_atoms: bool) -> EchoBoundedReadGrantV1 {
    grant(read_atoms, nodes_on(host_worldline(), vec![fixture_root()]))
}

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
/// `B = U` passes every admission check, and the same public pass commits
/// it: no allowance at `R` stops the run.
#[test]
fn retained_program_admitted_at_exactly_r_and_b_equal_u() {
    let result = read_root_under(R_HOST, &root_grant(true), U, R_STEPS, R_READ_BYTES);
    assert!(committed(&result), "{result:?}");
}

/// The same read at `B = U - 1`: refused as `SemanticBudgetExceeded` (N7
/// code 13 of C016 Table 72), nothing evaluated.
#[test]
fn root_read_at_u_minus_one_is_refused() {
    let result = read_root_under(R_HOST, &root_grant(true), U - 1, R_STEPS, R_READ_BYTES);
    assert_eq!(result, (Some(Kind::SemanticBudgetExceeded), None));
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
    let (mut owner, head_key) = runtime_host_installing(candidate_bytes(), R_HOST, Wal::Off, None);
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

/// No combination of labels stands in for the authorized aperture, and the
/// refusal is the same under each (the amendment of C009, flyingrobots/echo#1794).
#[test]
fn an_unauthorized_aperture_gets_one_refusal_under_every_combination_of_labels() {
    use EchoBoundedReadCapabilityV1::{Discover, ReadAtoms};
    for capabilities in [
        vec![],
        vec![Discover],
        vec![ReadAtoms],
        vec![Discover, ReadAtoms],
    ] {
        let elsewhere = nodes_on(host_worldline(), vec![aperture_key(0x31, 0x43)]);
        let grant = EchoBoundedReadGrantV1::new(capabilities, vec![elsewhere]).unwrap();
        assert_eq!(submit_with_grant(&grant), unauthorized(), "{grant:?}");
    }
}

/// C009 Table 61, grant A and grant A′ (whole worldline): admitted.
#[test]
fn authorized_and_whole_worldline_grants_admit() {
    let a = root_grant(true);
    let a_prime = grant(
        true,
        EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: host_worldline(),
        },
    );
    for grant in [a, a_prime] {
        let result = read_root_under(R_HOST, &grant, U, R_STEPS, R_READ_BYTES);
        assert!(committed(&result), "{result:?}");
    }
}

/// C009 Table 61, grant B: admission does not check the capability (C006).
#[test]
fn admission_does_not_refuse_missing_capability() {
    let b = root_grant(false);
    let (refusal, outcome) = read_root_under(R_HOST, &b, U, R_STEPS, R_READ_BYTES);
    assert_eq!(refusal, None, "admission does not refuse it");
    // Evaluation reports `CapabilityNotGranted(ReadAtoms)` (C009
    // "Evaluation"); a violation never commits.
    assert!(
        !matches!(
            outcome,
            Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
        ),
        "{outcome:?}"
    );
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
    let result = read_root_under(R_HOST, &root_grant(true), U, R_STEPS, R_READ_BYTES);
    assert!(committed(&result), "{result:?}");
}

/// C009 boundary vector 4 with two submission heads: one host holds two
/// worldlines, each with a writer head and the same root atom, and one
/// grant authorizes the root only on the first. The same read, built on
/// each head's own exact basis, commits on the first worldline and is
/// refused on the second. Admission therefore checks each submission
/// against its own head's worldline, not a fixed one.
#[test]
fn each_submission_is_checked_against_its_own_heads_worldline() {
    let first = WriterHeadKey {
        worldline_id: host_worldline(),
        head_id: make_head_id("bounded-read-writer"),
    };
    let second = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x77; 32]),
        head_id: make_head_id("bounded-read-second-writer"),
    };
    let mut owner = runtime_host_installing_on(
        candidate_bytes(),
        R_HOST,
        Wal::Off,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(
                super::tick::document(),
                bytes::Bytes::from_static(b"hello"),
            ),
        )),
        &[first, second],
    );
    let grant = root_grant(true);
    owner
        .install_bounded_read_admission_v1(policy_for_grant(grant.identity()), grant.clone())
        .unwrap();
    let read_on = |owner: &TrustedRuntimeHost, head| {
        let mut value =
            decode_canonical_cbor_v1(&super::tick::read_root_invocation(owner, head)).unwrap();
        with_units(U)(&mut value);
        set(
            &mut value,
            "delegated_budget",
            Value::Map(vec![
                (text("steps"), Value::Integer(R_STEPS.into())),
                (text("read_bytes"), Value::Integer(R_READ_BYTES.into())),
                (text("write_bytes"), Value::Integer(0.into())),
            ]),
        );
        set(
            &mut value,
            "authority_grant_identity",
            Value::Bytes(grant.identity().to_vec()),
        );
        encode_canonical_cbor_v1(&value).unwrap()
    };
    let on_first = read_on(&owner, first);
    let on_second = read_on(&owner, second);
    let first_submission = submit_only(&mut owner, first, on_first);
    let second_submission = submit_only(&mut owner, second, on_second);
    owner.tick_once().expect("the pass runs");
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&first_submission),
        None
    );
    assert!(
        matches!(
            owner.echo_operation_action_outcome_v1(&first_submission),
            Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
        ),
        "the read on the authorized worldline commits"
    );
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&second_submission),
        Some(Kind::ReadApertureUnauthorized {
            aperture_digest: echo_operation_read_aperture_digest_v1(
                &EchoOperationReadApertureV1::new(vec![fixture_root()]).unwrap()
            ),
        })
    );
    assert_eq!(
        owner.echo_operation_action_outcome_v1(&second_submission),
        None
    );
}

/// Ruling C016 N10 rule 4 step 4 at public admission: the root read whose
/// claimed application basis is not its selection (`address.nodeId`) is
/// refused as `BasisMismatch`, with no evaluation and no outcome, though
/// every earlier check passes and its aperture and capacity would admit it.
#[test]
fn stale_application_basis_is_refused_at_public_admission() {
    let result = read_root_changed(
        R_HOST,
        &root_grant(true),
        U,
        R_STEPS,
        R_READ_BYTES,
        |value| {
            let Value::Map(fields) = field_mut(value, "evaluation_basis") else {
                panic!("the basis is a map");
            };
            for (key, field) in fields.iter_mut() {
                if *key == text("application_basis_value_identity") {
                    *field = Value::Bytes(vec![0x22; 32]);
                }
            }
        },
    );
    assert_eq!(result, (Some(Kind::BasisMismatch), None));
}
