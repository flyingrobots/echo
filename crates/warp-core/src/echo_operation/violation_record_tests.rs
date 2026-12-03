// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Recovery's checks of a bounded read's recorded violation and of a pending
//! peer's observation (flyingrobots/echo#1087; ruling C016 Table 70: V8,
//! V10, V13 and V14), on the retained compiler-produced package.
//!
//! Each predicate is shown with one record that satisfies it and with one
//! record per way to break it alone (the rejection vectors of C016
//! "Required outcomes"). The expected values come from the ruling: the bound
//! `U` is C008 Table 54's 1,048,584; the read is plan site 1 (Appendix A.1)
//! with maximum `M` = 1,048,576; the capability the plan needs is
//! `ReadAtoms`; `ambyte-tariff/2` prices `Cmp`, `Require` and `ReadAtom`,
//! the three primitives the plan fires.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::bounded_read_evaluator::tests::{
    admitted_on, atom, basis as fixture_basis, document, input, installed, key, state,
    whole_worldline_grant, M,
};
use super::violation_record::{
    validate_bounded_read_violation, validate_pending_observation, RecordedReadMember,
};
use super::*;
use std::collections::BTreeMap;

/// C008 Table 54: `(5 + 1 x 1,048,576) + 2 + 1`.
const U: u64 = 1_048_584;

/// A grant identity the log never recorded.
const UNKNOWN: Hash = [0x5a; 32];

/// Everything recovery holds for one read of `first` expecting `hello`.
struct Fixture {
    installed: InstalledEchoOperation,
    state: WorldlineState,
    invocation_bytes: Vec<u8>,
    /// The same read, naming the grant without the capability.
    naming_lacking: Vec<u8>,
    /// The same read, naming a grant the log never held.
    naming_unknown: Vec<u8>,
    /// The same read, naming a grant that authorizes another node.
    naming_narrow: Vec<u8>,
    narrow: Hash,
    basis: EchoOperationEvaluationBasisV1,
    first: NodeKey,
    second: NodeKey,
    grants: BTreeMap<Hash, (usize, EchoBoundedReadGrantV1)>,
    held: Hash,
    lacking: Hash,
}

fn fixture(stored: &[u8], expected: &[u8]) -> Fixture {
    let installed = installed();
    let state = state(atom(document(), stored), atom(document(), b"other"));
    let first = key(&state, "first");
    // The frozen application basis is the authored selection (C016 N10).
    let origin = fixture_basis(&state);
    let on = EchoOperationEvaluationBasisV1::new(
        origin.writer_head(),
        origin.worldline_tick(),
        None,
        state.state_root(),
        origin.commit_id(),
        EchoOperationApplicationBasisV1::new(
            installed.application_basis_schema_identity,
            first.local_id.0,
        ),
    );
    let read = admitted_on(
        &installed,
        on,
        input(first, document(), expected),
        vec![first],
    );
    let worldline = read.invocation.evaluation_basis.writer_head().worldline_id;
    let holding = whole_worldline_grant(worldline);
    let without = EchoBoundedReadGrantV1::new(
        vec![],
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: worldline,
        }],
    )
    .unwrap();
    let (held, lacking) = (holding.identity(), without.identity());
    let grants = BTreeMap::from([(held, (0, holding)), (lacking, (0, without))]);
    let mut naming_lacking = read.invocation.clone();
    naming_lacking.authority_grant_identity = lacking;
    let mut naming_unknown = read.invocation.clone();
    naming_unknown.authority_grant_identity = UNKNOWN;
    // A grant with no capability that authorizes the other node only, so
    // admission refuses the read's aperture (`first`).
    let narrow_grant = EchoBoundedReadGrantV1::new(
        vec![],
        vec![EchoBoundedReadAuthorizationV1::Nodes {
            worldline_id: worldline,
            nodes: vec![key(&state, "second")],
        }],
    )
    .unwrap();
    let narrow = narrow_grant.identity();
    let mut naming_narrow = read.invocation.clone();
    naming_narrow.authority_grant_identity = narrow;
    let mut grants = grants;
    grants.insert(narrow, (0, narrow_grant));
    Fixture {
        naming_lacking: naming_lacking.to_canonical_bytes().unwrap(),
        naming_unknown: naming_unknown.to_canonical_bytes().unwrap(),
        naming_narrow: naming_narrow.to_canonical_bytes().unwrap(),
        narrow,
        invocation_bytes: read.invocation.to_canonical_bytes().unwrap(),
        basis: read.invocation.evaluation_basis,
        second: key(&state, "second"),
        installed,
        state,
        first,
        grants,
        held,
        lacking,
    }
}

impl Fixture {
    fn member(&self, grant_digest: Hash, attempt_position: usize) -> RecordedReadMember<'_> {
        RecordedReadMember {
            installed: &self.installed,
            // A record names the grant its invocation named.
            invocation_bytes: if grant_digest == self.lacking {
                &self.naming_lacking
            } else if grant_digest == UNKNOWN {
                &self.naming_unknown
            } else if grant_digest == self.narrow {
                &self.naming_narrow
            } else {
                &self.invocation_bytes
            },
            grant_digest,
            deciding_basis: self.basis,
            state: &self.state,
            policy_id: crate::POLICY_ID_NO_POLICY_V0,
            grants: RecordedBoundedReadGrantsV1 {
                grants: &self.grants,
                attempt_position,
                worldline: self.basis.writer_head().worldline_id,
            },
            origin_corroborated: false,
        }
    }
}

fn adapter(site: u64, maximum: u64, address: NodeKey) -> EchoOperationViolationV1 {
    EchoOperationViolationV1::AdapterExceededBound {
        site,
        maximum,
        address,
        delivered: maximum + 1,
        breach_hash: [0x77; 32],
    }
}

fn refusal(result: Result<(), action_record::RecordError>) -> &'static str {
    result.expect_err("the record is refused").0
}

/// V8: the capability is required by the plan and is the first the grant
/// lacks, resolved by the member's grant digest at the record's position.
#[test]
fn v8_capability_is_the_first_the_grant_lacks() {
    let fixture = fixture(b"hello", b"hello");
    let missing = EchoOperationViolationV1::CapabilityNotGranted {
        capability: EchoOperationViolationCapabilityV1::ReadAtoms,
    };
    validate_bounded_read_violation(&missing, &fixture.member(fixture.lacking, 1))
        .expect("grant B lacks ReadAtoms, which the plan needs");

    // The substitution: an invocation naming grant A (which holds
    // ReadAtoms) with grant B's digest (which lacks it) is refused, with
    // both grants in the log.
    let mut substituted = fixture.member(fixture.lacking, 1);
    substituted.invocation_bytes = &fixture.invocation_bytes;
    assert_eq!(
        refusal(validate_bounded_read_violation(&missing, &substituted)),
        "V8: the grant digest is not the one its invocation names"
    );
    // A grant that holds ReadAtoms lacks nothing.
    assert!(refusal(validate_bounded_read_violation(
        &missing,
        &fixture.member(fixture.held, 1)
    ))
    .starts_with("V8"));
    // A capability the plan does not need.
    for other in [
        EchoOperationViolationCapabilityV1::ReadSlots,
        EchoOperationViolationCapabilityV1::WriteSlots,
    ] {
        let violation = EchoOperationViolationV1::CapabilityNotGranted { capability: other };
        assert!(refusal(validate_bounded_read_violation(
            &violation,
            &fixture.member(fixture.lacking, 1)
        ))
        .starts_with("V8"));
    }
    // A grant recorded at or after the attempt does not resolve (fails
    // closed), and neither does a digest the log never held.
    assert!(refusal(validate_bounded_read_violation(
        &missing,
        &fixture.member(fixture.lacking, 0)
    ))
    .starts_with("V8"));
    assert_eq!(
        refusal(validate_bounded_read_violation(
            &missing,
            &fixture.member(UNKNOWN, 1)
        )),
        "V8: the member's grant does not resolve"
    );
}

/// V10: site, address and maximum are one read step of the retained plan,
/// and the address is in the retained aperture.
#[test]
fn v10_breach_is_a_read_step_inside_the_aperture() {
    let fixture = fixture(b"hello", b"hello");
    let member = fixture.member(fixture.held, 1);
    validate_bounded_read_violation(&adapter(1, M, fixture.first), &member)
        .expect("site 1, maximum M, the aperture's node");

    for (broken, what) in [
        (adapter(2, M, fixture.first), "another site"),
        (adapter(1, M - 1, fixture.first), "another maximum"),
        (adapter(1, M, fixture.second), "outside the aperture"),
    ] {
        assert!(
            refusal(validate_bounded_read_violation(&broken, &member)).starts_with("V10"),
            "{what}"
        );
    }
}

/// V13: the bound equals the admitted bound `U` of the installation.
#[test]
fn v13_bound_is_the_admitted_bound() {
    let fixture = fixture(b"hello", b"hello");
    let member = fixture.member(fixture.held, 1);
    let exceeds = |charge, bound| EchoOperationViolationV1::ChargeExceedsBound { charge, bound };
    validate_bounded_read_violation(&exceeds(U + 1, U), &member)
        .expect("the completed charge above the admitted bound");
    for (broken, what) in [
        (exceeds(U + 1, U - 1), "a bound below U"),
        (exceeds(U + 2, U + 1), "a bound above U"),
    ] {
        assert!(
            refusal(validate_bounded_read_violation(&broken, &member)).starts_with("V13"),
            "{what}"
        );
    }
}

/// V14: the primitive is used by the retained plan and has no price in the
/// tariff the invocation pins. `ambyte-tariff/2` prices every primitive the
/// plan fires (`Cmp` 3, `Require` 5, `ReadAtom` 12), so no `Unpriced` record
/// is true of this plan; each one fails one half of the predicate.
#[test]
fn v14_unpriced_primitive_is_used_and_unpriced() {
    let fixture = fixture(b"hello", b"hello");
    let member = fixture.member(fixture.held, 1);
    for (primitive, what) in [
        (3, "Cmp is used and priced"),
        (5, "Require is used and priced"),
        (12, "ReadAtom is used and priced"),
        (1, "Const is unpriced but the plan does not use it"),
        (9, "ReadSlot is unpriced but the plan does not use it"),
    ] {
        let violation = EchoOperationViolationV1::Unpriced {
            primitive,
            integer_type: 0,
        };
        assert!(
            refusal(validate_bounded_read_violation(&violation, &member)).starts_with("V14"),
            "{what}"
        );
    }
}

/// An evaluated Ambyte peer held pending by an abort (tag 128) records the
/// observation and coverage its re-derivation at the frozen parent gives.
#[test]
fn pending_observation_is_the_re_derivation() {
    // The stored atom is `hello`; the read expects `world`, so it fails.
    let fixture = fixture(b"hello", b"world");
    let member = fixture.member(fixture.held, 1);
    let Some(EchoOperationPreparationV1::BoundedRead(prepared)) = rederive_bounded_read_v1(
        member.installed,
        member.invocation_bytes,
        member.deciding_basis,
        member.state,
        member.policy_id,
        member.grants,
    ) else {
        panic!("the read is evaluated");
    };
    let EchoOperationBoundedReadArmV1::Failed {
        observation,
        coverage,
        ..
    } = &prepared.arm
    else {
        panic!("a language failure: {:?}", prepared.arm);
    };
    validate_pending_observation(observation, coverage, &member)
        .expect("the re-derived observation");

    let mut changed = observation.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert_eq!(
        refusal(validate_pending_observation(&changed, coverage, &member)),
        "a pending observation differs from its re-derivation"
    );
}

/// The writer re-admits a read against its grant before evaluation, so a
/// read whose declared address the grant does not authorize is refused at
/// admission and can never be recorded as a violation. Recovery re-admits
/// the retained read under the grant it names before it accepts any
/// violation (V8; C009 "Recovery").
#[test]
fn a_violation_for_a_read_outside_the_grants_aperture_is_refused() {
    let fixture = fixture(b"hello", b"hello");
    let missing = EchoOperationViolationV1::CapabilityNotGranted {
        capability: EchoOperationViolationCapabilityV1::ReadAtoms,
    };
    let narrow = fixture.member(fixture.narrow, 1);
    assert_eq!(
        refusal(validate_bounded_read_violation(&missing, &narrow)),
        "a violator's read does not re-admit under its grant"
    );
    // The same refusal for a class that never touched the grant.
    let exceeds = EchoOperationViolationV1::ChargeExceedsBound {
        charge: U + 1,
        bound: U,
    };
    assert_eq!(
        refusal(validate_bounded_read_violation(&exceeds, &narrow)),
        "a violator's read does not re-admit under its grant"
    );
}

/// TA-Viol: a violation reports charge 0 except F5, which reports its field.
/// The expected values are the specification's, not the code's output.
#[test]
fn violation_charge_is_zero_except_charge_exceeds_bound() {
    let exceeds = EchoOperationViolationV1::ChargeExceedsBound {
        charge: 41,
        bound: 40,
    };
    assert_eq!(exceeds.charge(), 41);
    for other in [
        EchoOperationViolationV1::CapabilityNotGranted {
            capability: EchoOperationViolationCapabilityV1::ReadAtoms,
        },
        EchoOperationViolationV1::ChargeOverflow,
        EchoOperationViolationV1::BasisMismatch,
        EchoOperationViolationV1::MalformedPlan(String::from("x")),
    ] {
        assert_eq!(other.charge(), 0, "{other:?}");
    }
}
