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
            let ids = decide(&mut rig, unit, bytes);
            inject_mislabel_for_test(wrong, None);
            assert_eq!(obstruction(&rig.outcome(&ids[0])).kind(), label);
            drop(rig);
            if reopen(dir.path(), descending()).is_ok() {
                opened.push((standing, unit, label));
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

/// Every obstruction kind on every kind of member, against the check that
/// sees only the log. A fixed operation can have each of them. A bounded
/// read can have one: a Tick too large to compose refuses what it prepared.
/// An effect can have none.
#[test]
fn the_log_alone_shows_which_obstructions_a_member_can_have() {
    let members: [(&str, Request, fn(Kind) -> bool); 4] = [
        ("write", Rig::honest_write, |_| true),
        (
            "creation",
            |rig| rig.create_fresh(in_root(NOWHERE)),
            |_| true,
        ),
        ("read", read, |kind| kind == Kind::BudgetExceeded),
        ("effect", Rig::effect, |_| false),
    ];
    let kinds = obstruction_kinds();
    assert_eq!(kinds.len(), 15);
    let mut wrong = Vec::new();
    for (name, member, lawful) in members {
        let (_, recovery, id) = recovered_log(|rig| {
            let (bytes, label) = Standing::Invented.request(rig, member);
            inject_mislabel_for_test(invocation_id(&bytes), Some(label));
            bytes
        });
        for kind in &kinds {
            let mut relabelled = recovery.clone();
            relabelled.replace_echo_operation_action_obstruction_kind_for_test(id, *kind);
            let accepted = relabelled
                .validate_echo_operation_action_outcomes_for_test()
                .is_ok();
            if accepted != lawful(*kind) {
                wrong.push((name, *kind, accepted));
            }
        }
    }
    assert!(wrong.is_empty(), "accepted, or refused: {wrong:?}");
}
