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

/// The member bindings a capability violation is read against.
const GRANT_DIGEST_UNBOUND: &str = "a violator's grant digest is not the one its invocation names";
const GRANT_UNRESOLVED: &str = "a violator's grant does not resolve at its position";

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
        GRANT_DIGEST_UNBOUND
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
    // closed), and neither does a digest the log never held. These are the
    // member's bindings, which V8 needs to be evaluated at all; they are not
    // V8 and no predicate switch removes them (flyingrobots/echo#1372).
    assert_eq!(
        refusal(validate_bounded_read_violation(
            &missing,
            &fixture.member(fixture.lacking, 0)
        )),
        GRANT_UNRESOLVED
    );
    assert_eq!(
        refusal(validate_bounded_read_violation(
            &missing,
            &fixture.member(UNKNOWN, 1)
        )),
        GRANT_UNRESOLVED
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

/// The reader-predicate gate for the predicates checked against retained
/// data (flyingrobots/echo#1372; C016 N4 rule 6): each vector violates one
/// predicate alone, is refused for it, and is accepted with only that check
/// removed.
#[test]
fn each_retained_data_predicate_is_proved_by_a_mutation() {
    use crate::echo_operation::reader_predicate::ReaderPredicateV1 as Pred;
    for predicate in [Pred::V8, Pred::V10, Pred::V13, Pred::V14] {
        prove_retained_data_predicate(predicate);
    }
}

/// Proves `predicate` by a mutation on its retained-data vectors; a
/// predicate with no vector here fails.
pub(crate) fn prove_retained_data_predicate(
    predicate: crate::echo_operation::reader_predicate::ReaderPredicateV1,
) {
    use crate::echo_operation::reader_predicate::{
        disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
    };
    let fixture = fixture(b"hello", b"hello");
    let held = fixture.member(fixture.held, 1);
    let vectors = [
        // A grant that holds ReadAtoms lacks nothing.
        (
            Pred::V8,
            EchoOperationViolationV1::CapabilityNotGranted {
                capability: EchoOperationViolationCapabilityV1::ReadAtoms,
            },
        ),
        // Another site than the plan's read step.
        (Pred::V10, adapter(2, M, fixture.first)),
        // A bound below the admitted bound.
        (
            Pred::V13,
            EchoOperationViolationV1::ChargeExceedsBound {
                charge: U + 1,
                bound: U - 1,
            },
        ),
        // A primitive the plan uses and the tariff prices.
        (
            Pred::V14,
            EchoOperationViolationV1::Unpriced {
                primitive: 12,
                integer_type: 0,
            },
        ),
    ];
    let mut proved = false;
    for (_, violation) in vectors.into_iter().filter(|(of, _)| *of == predicate) {
        proved = true;
        assert!(
            refusal(validate_bounded_read_violation(&violation, &held))
                .starts_with(predicate.label()),
            "{predicate:?} refuses its vector"
        );
        let _off = disable_reader_predicate_for_test(predicate);
        assert_eq!(
            validate_bounded_read_violation(&violation, &held),
            Ok(()),
            "{predicate:?} is the only check that refuses its vector"
        );
    }
    assert!(proved, "{predicate:?} has a retained-data vector");
}

/// The reader-predicate gate for the aperture stop (tag 8) at
/// `validate_bounded_read_arm`, the narrowest boundary where V5, V6 and V7
/// fail alone (flyingrobots/echo#1372; C016 N4 rule 6). At the host, the
/// unit replay of flyingrobots/echo#1289 also refuses each of these
/// records. V5's vector, an address inside the aperture, is never the
/// address the plan's read stops at (that read would not stop), so V6 also
/// refuses it: with V5 removed the record is still refused, for V6.
#[test]
pub(crate) fn aperture_stop_predicates_are_proved_by_mutations() {
    use crate::echo_operation::reader_predicate::{
        disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
    };
    let base = fixture(b"hello", b"hello");
    let (first, second) = (base.first, base.second);
    // The aperture holding both nodes, in its canonical order.
    let both = if first < second {
        vec![first, second]
    } else {
        vec![second, first]
    };
    // The fixture's read with `second` as its aperture: it stops before it
    // reads `first`.
    let stopped = |aperture: Vec<NodeKey>| {
        let read = admitted_on(
            &base.installed,
            base.basis,
            input(first, document(), b"hello"),
            aperture,
        );
        read.invocation.to_canonical_bytes().unwrap()
    };
    let outside = stopped(vec![second]);
    let check = |recorded: &EchoOperationBoundedReadArmV1, bytes: &[u8]| {
        action_record::validate_bounded_read_arm(
            recorded,
            &base.installed,
            bytes,
            base.basis,
            &base.state,
            crate::POLICY_ID_NO_POLICY_V0,
            RecordedBoundedReadGrantsV1 {
                grants: &base.grants,
                attempt_position: 1,
                worldline: base.basis.writer_head().worldline_id,
            },
        )
    };
    let Some(EchoOperationPreparationV1::BoundedRead(prepared)) = rederive_bounded_read_v1(
        &base.installed,
        &outside,
        base.basis,
        &base.state,
        crate::POLICY_ID_NO_POLICY_V0,
        RecordedBoundedReadGrantsV1 {
            grants: &base.grants,
            attempt_position: 1,
            worldline: base.basis.writer_head().worldline_id,
        },
    ) else {
        panic!("the read stops at its aperture");
    };
    let stop = prepared.arm.clone();
    assert!(
        matches!(
            stop,
            EchoOperationBoundedReadArmV1::ReadOutsideAperture { .. }
        ),
        "{stop:?}"
    );
    assert_eq!(check(&stop, &outside), Ok(None), "the recorded stop");
    let with = |change: &dyn Fn(&mut Hash, &mut NodeKey)| {
        let mut arm = stop.clone();
        if let EchoOperationBoundedReadArmV1::ReadOutsideAperture {
            input_digest,
            address,
            ..
        } = &mut arm
        {
            change(input_digest, address);
        }
        arm
    };
    let unrelated_node = NodeKey {
        warp_id: first.warp_id,
        local_id: crate::NodeId([0x0e; 32]),
    };
    for (predicate, arm) in [
        // V7: a changed input digest.
        (Pred::V7, with(&|digest, _| digest[0] ^= 1)),
        // V6: an address outside the aperture that is not the plan's read.
        (Pred::V6, with(&|_, address| *address = unrelated_node)),
    ] {
        assert!(
            refusal(check(&arm, &outside).map(drop)).starts_with(predicate.label()),
            "{predicate:?} refuses its vector"
        );
        let _off = disable_reader_predicate_for_test(predicate);
        assert_eq!(
            check(&arm, &outside),
            Ok(None),
            "{predicate:?} is the only check that refuses its vector"
        );
    }
    // V5: the stop's address, `first`, inside the aperture of the record's
    // own invocation (with its digests recomputed, so V7 holds).
    let inside_bytes = stopped(both.clone());
    let EchoOperationBoundedReadArmV1::ReadOutsideAperture {
        evaluation_basis_id,
        input_digest,
        ..
    } = stop
    else {
        unreachable!("tag 8");
    };
    let inside = EchoOperationBoundedReadArmV1::ReadOutsideAperture {
        invocation_id: admitted_on(
            &base.installed,
            base.basis,
            input(first, document(), b"hello"),
            both.clone(),
        )
        .invocation_id,
        evaluation_basis_id,
        input_digest,
        aperture_digest: action_record::aperture_digest(&both),
        address: first,
    };
    assert!(refusal(check(&inside, &inside_bytes).map(drop)).starts_with("V5:"));
    let _off = disable_reader_predicate_for_test(Pred::V5);
    assert!(
        refusal(check(&inside, &inside_bytes).map(drop)).starts_with("V6:"),
        "with V5 removed, V6 refuses an address the plan's read does not stop at"
    );
}

/// V5 alone, at `aperture_stop_address_outside_v1`, the aperture-membership
/// check recovery runs for every aperture stop (flyingrobots/echo#1372):
/// an address inside the aperture is refused for V5, and accepted with only
/// that check removed. An address outside it is accepted either way.
#[test]
pub(crate) fn aperture_membership_predicate_is_proved_by_a_mutation() {
    use crate::echo_operation::reader_predicate::{
        disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
    };
    let base = fixture(b"hello", b"hello");
    let aperture = [base.second];
    assert_eq!(
        action_record::aperture_stop_address_outside_v1(&aperture, &base.first),
        Ok(()),
        "an address outside the aperture"
    );
    let error = action_record::aperture_stop_address_outside_v1(&aperture, &base.second)
        .expect_err("an address inside the aperture");
    assert!(error.0.starts_with(Pred::V5.label()), "{error:?}");
    let _off = disable_reader_predicate_for_test(Pred::V5);
    assert_eq!(
        action_record::aperture_stop_address_outside_v1(&aperture, &base.second),
        Ok(()),
        "V5 is the only check that refuses it"
    );
}

/// C016 Required outcomes (flyingrobots/echo#1372): `prepare_action_typed_v1`
/// returns the same typed result to the writer, on the invocation its
/// admission admitted, and to recovery, which re-admits the read from its
/// retained bytes and the grant recorded before the attempt: for each
/// bounded-read disposition, with its observation and uncovered reads, and
/// for a stale basis. `RefusedOutsideKeys` has no public path (the
/// aperture check precedes every read; C014 K3), so its vector injects one
/// step: the production evaluator runs the same read with an aperture that
/// covers its node, and its completed success is handed to preparation for
/// the record's narrower aperture, which leaves that read uncovered.
#[cfg(feature = "trusted_runtime")]
#[test]
fn prepare_action_typed_v1_gives_writer_and_recovery_the_same_read_disposition() {
    /// How a vector's pass runs.
    enum Run {
        /// The production evaluation step at the read's own parent.
        Production,
        /// The evaluator reports a host allocation failure.
        Void,
        /// A parent whose state changed since the read's basis.
        Stale,
        /// The production evaluator's completed success under a wider
        /// aperture (`RefusedOutsideKeys`).
        Wide,
    }
    /// Evaluates `wide` with the production evaluator in place of the
    /// invocation preparation hands it.
    struct WideCall<'a>(&'a AdmittedEchoOperationInvocation);
    impl admitted_evaluator::EvaluationCall for WideCall<'_> {
        fn call(
            &mut self,
            evaluator: &dyn admitted_evaluator::AdmittedEvaluator,
            _: &AdmittedEchoOperationInvocation,
            parent: &admitted_evaluator::FrozenParent<'_>,
        ) -> Result<admitted_evaluator::EvaluationVerdict, admitted_evaluator::InfrastructureFault>
        {
            evaluator.evaluate(self.0, parent)
        }
    }
    type Case = (&'static str, Vec<u8>, Run, fn(&TypedCauseV1) -> bool);
    let base = fixture(b"hello", b"hello");
    let grants = RecordedBoundedReadGrantsV1 {
        grants: &base.grants,
        attempt_position: 1,
        worldline: base.basis.writer_head().worldline_id,
    };
    // The writer's admission of `bytes` under the grant it names.
    let writer = |bytes: &[u8]| {
        let invocation = EchoOperationInvocation::from_canonical_bytes(bytes).unwrap();
        let grant = grants.resolve(&invocation.authority_grant_identity);
        let EchoOperationActionAdmissionV1::Admitted(admitted) = admit_action_invocation_v1(
            Some(&base.installed),
            EchoOperationInvocationAdmissionPolicy::new(
                base.installed.authority_profile_identity,
                invocation.authority_grant_identity,
                // The policy recovery rebuilds for a record that keeps no
                // admission evidence: the delegated budget as its maximum.
                invocation.delegated_budget,
            ),
            bytes,
            EchoOperationEvaluationAuthorityV1::new(),
            Some(BoundedReadAdmissionAuthorityV1 {
                grant,
                worldline: grants.worldline,
            }),
        )
        .unwrap() else {
            panic!("the writer admits the read");
        };
        admitted
    };
    let recovery = |bytes: &[u8]| {
        readmit_bounded_read_v1(&base.installed, bytes, grants).expect("recovery re-admits")
    };
    let typed = |admitted: &AdmittedEchoOperationInvocation,
                 state: &WorldlineState,
                 deciding: EchoOperationEvaluationBasisV1,
                 step: &mut dyn admitted_evaluator::EvaluationCall| {
        prepare_action_typed_v1(
            Some(&base.installed),
            admitted,
            deciding,
            state,
            crate::POLICY_ID_NO_POLICY_V0,
            &admitted.evaluation_authority,
            false,
            step,
        )
        .cause()
    };
    let read = |aperture: Vec<NodeKey>, expected: &[u8]| {
        let mut invocation =
            EchoOperationInvocation::from_canonical_bytes(&base.invocation_bytes).unwrap();
        let fields = invocation.bounded_read.as_mut().unwrap();
        fields.read_aperture = EchoOperationReadApertureV1::new(aperture).unwrap();
        invocation.application_input_bytes = Some(input(base.first, document(), expected));
        invocation.to_canonical_bytes().unwrap()
    };
    let other_state = state(atom(document(), b"changed"), atom(document(), b"other"));
    let stale_basis = EchoOperationEvaluationBasisV1::new(
        base.basis.writer_head(),
        base.basis.worldline_tick(),
        None,
        other_state.state_root(),
        base.basis.commit_id(),
        base.basis.application_basis(),
    );
    let both = if base.first < base.second {
        vec![base.first, base.second]
    } else {
        vec![base.second, base.first]
    };
    let wide = writer(&read(both, b"hello"));
    let cases: [Case; 7] = [
        (
            "commit",
            base.invocation_bytes.clone(),
            Run::Production,
            |cause| matches!(cause, TypedCauseV1::ReadCommit(..)),
        ),
        (
            "failed",
            read(vec![base.first], b"other"),
            Run::Production,
            |cause| matches!(cause, TypedCauseV1::ReadFailed(..)),
        ),
        (
            "aperture stop",
            read(vec![base.second], b"hello"),
            Run::Production,
            |cause| matches!(cause, TypedCauseV1::ReadObstructed(_)),
        ),
        (
            "violation",
            base.naming_lacking.clone(),
            Run::Production,
            |cause| matches!(cause, TypedCauseV1::ReadViolated(_)),
        ),
        ("void", base.invocation_bytes.clone(), Run::Void, |cause| {
            matches!(cause, TypedCauseV1::ReadVoid(_))
        }),
        (
            "stale",
            base.invocation_bytes.clone(),
            Run::Stale,
            |cause| matches!(cause, TypedCauseV1::BasisInvalid),
        ),
        (
            "outside keys",
            read(vec![base.second], b"hello"),
            Run::Wide,
            |cause| matches!(cause, TypedCauseV1::ReadOutsideKeys(_, uncovered) if !uncovered.is_empty()),
        ),
    ];
    for (label, bytes, run, expected) in cases {
        let (writer, recovery) = (writer(&bytes), recovery(&bytes));
        let (written, recovered) = match run {
            Run::Production => (
                typed(
                    &writer,
                    &base.state,
                    base.basis,
                    &mut admitted_evaluator::ProductionCall,
                ),
                typed(
                    &recovery,
                    &base.state,
                    base.basis,
                    &mut admitted_evaluator::ProductionCall,
                ),
            ),
            Run::Void => (
                typed(
                    &writer,
                    &base.state,
                    base.basis,
                    &mut HostAllocationFailureCall,
                ),
                typed(
                    &recovery,
                    &base.state,
                    base.basis,
                    &mut HostAllocationFailureCall,
                ),
            ),
            Run::Stale => (
                typed(
                    &writer,
                    &other_state,
                    stale_basis,
                    &mut admitted_evaluator::ProductionCall,
                ),
                typed(
                    &recovery,
                    &other_state,
                    stale_basis,
                    &mut admitted_evaluator::ProductionCall,
                ),
            ),
            Run::Wide => (
                typed(&writer, &base.state, base.basis, &mut WideCall(&wide)),
                typed(&recovery, &base.state, base.basis, &mut WideCall(&wide)),
            ),
        };
        assert!(expected(&written), "{label}: {written:?}");
        assert_eq!(written, recovered, "{label}");
    }
}
