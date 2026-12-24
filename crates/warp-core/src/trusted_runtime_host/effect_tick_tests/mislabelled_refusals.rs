// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1829: a record whose label its kind of member cannot
//! have is refused, also where everything else in it is right.
//!
//! The writer records a bounded read and an effect with outcomes of their
//! own. A log that gives one of them a fixed operation's refusal was not
//! written by it. The logs here are, by a writer with a fault that labels a
//! member wrongly and leaves its evidence as it is.

use super::*;
use crate::echo_operation::inject_mislabel_for_test;

/// Every obstruction kind.
fn obstruction_kinds() -> Vec<Kind> {
    walk(Kind::OperationUnavailable, |kind| {
        Some(match kind {
            Kind::OperationUnavailable => Kind::EvaluationAuthorityMismatch,
            Kind::EvaluationAuthorityMismatch => Kind::BasisChanged,
            Kind::BasisChanged => Kind::BudgetExceeded,
            Kind::BudgetExceeded => Kind::NodeMissing,
            Kind::NodeMissing => Kind::NodeTypeMismatch,
            Kind::NodeTypeMismatch => Kind::AttachmentMissing,
            Kind::AttachmentMissing => Kind::AttachmentNotAtom,
            Kind::AttachmentNotAtom => Kind::AttachmentTypeMismatch,
            Kind::AttachmentTypeMismatch => Kind::PreconditionMismatch,
            Kind::PreconditionMismatch => Kind::FootprintViolation,
            Kind::FootprintViolation => Kind::ReplacementTooLarge,
            Kind::ReplacementTooLarge => Kind::ResultProjectionInvalid,
            Kind::ResultProjectionInvalid => Kind::ObservationChanged,
            Kind::ObservationChanged => Kind::ObservationUnavailable,
            Kind::ObservationUnavailable => return None,
        })
    })
}

fn read(rig: &Rig) -> Vec<u8> {
    read_expecting(&rig.host, rig.head, b"hello")
}

/// How a member stands to the parent that decides it.
#[derive(Clone, Copy, Debug)]
enum Standing {
    /// Its basis names a state root that no history holds.
    Invented,
    /// Its basis was the parent once, and a commit came after it.
    Earlier,
    /// It would commit.
    Sound,
}

impl Standing {
    /// `member`'s request with this standing, and the label that a fixed
    /// operation would have for it.
    fn request(self, rig: &mut Rig, member: Request) -> (Vec<u8>, Kind) {
        match self {
            Self::Invented => {
                let basis = forged_bases(rig.parent(holds(doc())))[6].1;
                (rebased(&member(rig), basis), Kind::BasisChanged)
            }
            Self::Earlier => {
                let bytes = member(rig);
                let other = rig.create_fresh(in_root(NOWHERE));
                rig.commit(other);
                (bytes, Kind::BasisChanged)
            }
            Self::Sound => (member(rig), Kind::OperationUnavailable),
        }
    }
}

/// Writes `member` under a fixed operation's label, in every standing and
/// every unit, and opens each log in a host that has no such fault.
fn no_fixed_label_opens(member: Request) {
    let mut opened = Vec::new();
    for standing in [Standing::Invented, Standing::Earlier, Standing::Sound] {
        for unit in UNITS {
            let dir = wal_dir();
            let mut rig = Rig::new(dir.path(), descending());
            rig.warm();
            let (bytes, label) = standing.request(&mut rig, member);
            let wrong = invocation_id(&bytes);
            inject_mislabel_for_test(wrong, Some(label));
            let ids = submit(&mut rig, unit, bytes);
            rig.host.tick_once().expect("the Tick runs");
            inject_mislabel_for_test(wrong, None);
            assert_eq!(obstruction(&rig.outcome(&ids[0])).kind(), label);
            drop(rig);
            match reopen(dir.path(), descending()) {
                Ok(_) => opened.push((standing, unit, label)),
                // An attempt is refused by the replay of its whole unit.
                Err(error) => assert!(
                    unit != Unit::BesideACommit || error.contains("its kind of member can have"),
                    "{standing:?}: {error}"
                ),
            }
        }
    }
    assert!(opened.is_empty(), "these logs opened: {opened:?}");
}

#[test]
fn a_read_recorded_as_a_fixed_refusal_keeps_the_log_closed() {
    no_fixed_label_opens(read);
}

#[test]
fn an_effect_recorded_as_a_fixed_refusal_keeps_the_log_closed() {
    no_fixed_label_opens(Rig::effect);
}

/// `BudgetExceeded` is the one label that a fixed operation and a bounded
/// read share: a Tick too large to compose refuses what it prepared. A Tick
/// that composes does not, so a member that would commit is refused under it,
/// where the Tick is put together again.
#[test]
fn a_sound_member_recorded_as_over_budget_keeps_the_log_closed() {
    for member in [read, Rig::honest_write] {
        for unit in UNITS {
            let dir = wal_dir();
            let mut rig = Rig::new(dir.path(), descending());
            let bytes = member(&rig);
            let wrong = invocation_id(&bytes);
            inject_mislabel_for_test(wrong, Some(Kind::BudgetExceeded));
            let ids = submit(&mut rig, unit, bytes);
            rig.host.tick_once().expect("the Tick runs");
            inject_mislabel_for_test(wrong, None);
            let kind = obstruction(&rig.outcome(&ids[0])).kind();
            assert_eq!(kind, Kind::BudgetExceeded);
            drop(rig);
            if let Ok((_, head)) = reopen(dir.path(), descending()) {
                panic!("{unit:?}: the log opened on {head:?}");
            }
        }
    }
}

/// One outcome of each form, as a live host reports them.
fn sample_outcomes() -> Vec<(&'static str, EchoOperationActionOutcomeV1)> {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), mixed_state());
    let mut samples = Vec::new();
    let mut sample = |rig: &Rig, name, id: &Hash| {
        let outcome = rig.outcome(id);
        let named = match &outcome {
            EchoOperationActionOutcomeV1::Committed(_) => "committed",
            EchoOperationActionOutcomeV1::RejectedFootprintConflict(_) => "conflict",
            EchoOperationActionOutcomeV1::Obstructed(_) => "obstructed",
            EchoOperationActionOutcomeV1::Violated(_) => "violated",
            EchoOperationActionOutcomeV1::BoundedRead(_) => "read",
            EchoOperationActionOutcomeV1::Effect(_) => "effect",
        };
        assert_eq!(named, name, "{outcome:?}");
        samples.push((name, outcome));
    };
    let violator = rig.honest_write();
    inject_fixed_invariant_for_test(invocation_id(&violator));
    let ids = decide(&mut rig, Unit::Attempt, violator);
    sample(&rig, "violated", &ids[0]);
    let failing = failing_read(&rig.host, rig.head);
    let ids = decide(&mut rig, Unit::BesideACommit, failing);
    sample(&rig, "read", &ids[0]);
    sample(&rig, "committed", &ids[1]);
    let effect = rebased(&rig.effect(), forged_bases(rig.parent(holds(doc())))[6].1);
    let ids = decide(&mut rig, Unit::Alone, effect);
    sample(&rig, "effect", &ids[0]);
    let refused = encoded(&rig.write(doc(), holds(doc()), b"not stored", b"world"));
    let ids = decide(&mut rig, Unit::Alone, refused);
    sample(&rig, "obstructed", &ids[0]);
    let head = rig.head;
    let mut rivals = [b"one", b"two"].map(|bytes| {
        let bytes = encoded(&rig.write(doc(), holds(doc()), b"hello", bytes));
        (ingress(head, &bytes), bytes)
    });
    rivals.sort_unstable();
    let ids = rivals.map(|(_, bytes)| durable(&mut rig.host, head, bytes));
    rig.host.tick_once().expect("the Tick runs");
    sample(&rig, "conflict", &ids[1]);
    samples
}

/// The whole table: every kind of member with every form of outcome, and
/// with every kind of obstruction. A fixed operation can have each kind of
/// obstruction. A bounded read can have one: a Tick too large to compose
/// refuses what it prepared. An effect can have none.
#[test]
fn a_commit_holds_only_what_each_kind_of_member_can_come_to() {
    use crate::echo_operation::EchoOperationInvocationKind as Member;
    let write = Member::AnchoredNodeAttachmentCompareAndSet {
        expected_value_digest: [0; 32],
    };
    let members = walk(write, |member| match member {
        Member::AnchoredNodeAttachmentCompareAndSet { .. } => {
            Some(Member::AnchoredNodeAttachmentCreateIfAbsent)
        }
        Member::AnchoredNodeAttachmentCreateIfAbsent => Some(Member::BoundedRead),
        Member::BoundedRead => Some(Member::EdictEffect),
        Member::EdictEffect => None,
    });
    let samples = sample_outcomes();
    assert_eq!((members.len(), samples.len()), (4, 6));
    let kinds = obstruction_kinds();
    assert_eq!(kinds.len(), 15);
    let mut wrong = Vec::new();
    for member in members {
        let (forms, obstructions): (&[&str], &[Kind]) = match member {
            Member::BoundedRead => (&["committed", "conflict", "read"], &[Kind::BudgetExceeded]),
            Member::EdictEffect => (&["effect"], &[]),
            _ => (&["committed", "conflict"], &kinds),
        };
        for (name, outcome) in &samples {
            if *name != "obstructed" {
                let holds = commit_can_hold_v1(member, outcome);
                if holds != forms.contains(name) {
                    wrong.push(format!("{member:?}: {name}: {holds}"));
                }
                continue;
            }
            for kind in &kinds {
                let mut outcome = outcome.clone();
                outcome.replace_obstruction_kind_for_test(*kind);
                let holds = commit_can_hold_v1(member, &outcome);
                if holds != obstructions.contains(kind) {
                    wrong.push(format!("{member:?}: {kind:?}: {holds}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
