// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! `EOACT004` tag 12 and the pending tag 130 (flyingrobots/echo#1258), read
//! by the production reader.
//!
//! Oracle: the layout one-admission-path.md states ("Effects in the Tick,
//! second step": tag 12 is the invocation, the admission evidence (#1279
//! Baker Street F-6), a sub-tag 1 to 7, the sub-tag's
//! fields and the charge `{tariff, exact or overflow}`; sub-tag 1 needs a Commit
//! coordinate and sub-tag 7 an abort record; tag 130 is the invocation, the
//! admission evidence and the completed output). One vector per rule is assembled here byte by
//! byte; the round trips check the writer and the reader agree on every
//! sub-tag.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::super::super::effect_outcome::{
    EchoOperationEffectAdmissionV1, EchoOperationEffectDerivationKindV1 as Kind,
    EchoOperationEffectEvaluationStageV1 as Stage,
};
use super::super::*;

const SUBMISSION: Hash = [0x11; 32];
const INGRESS: Hash = [0x22; 32];
const INVOCATION: Hash = [0x44; 32];
const TARIFF: &str = "ambyte-tariff/3";

/// The admission evidence every fixture records.
fn admission() -> EchoOperationEffectAdmissionV1 {
    EchoOperationEffectAdmissionV1 {
        policy_id: [0x61; 32],
        maximum_budget: EchoOperationBudgetV1 {
            steps: 7,
            read_bytes: 8,
            write_bytes: 9,
        },
        admission_id: EchoOperationInvocationAdmissionIdV1::from_recorded([0x62; 32]),
    }
}

/// The admission evidence's bytes, as FE lays them out.
fn admission_bytes() -> Vec<u8> {
    let mut out = [0x61; 32].to_vec();
    out.extend_from_slice(&u64le(7));
    out.extend_from_slice(&u64le(8));
    out.extend_from_slice(&u64le(9));
    out.extend_from_slice(&[0x62; 32]);
    out
}

fn head() -> WriterHeadKey {
    WriterHeadKey {
        worldline_id: crate::WorldlineId::from_bytes([0x66; 32]),
        head_id: HeadId::from_bytes([0x77; 32]),
    }
}

fn commit() -> EchoOperationActionCoordinateV1 {
    EchoOperationActionCoordinateV1::Commit(EchoOperationActionDecisionCoordinateV1 {
        writer_head: head(),
        worldline_tick_after: WorldlineTick::from_raw(4),
        commit_global_tick: GlobalTick::from_raw(9),
        commit_id: [0xc1; 32],
        tick_receipt_digest: [0xc2; 32],
        member_index: 1,
    })
}

fn attempt() -> EchoOperationActionCoordinateV1 {
    EchoOperationActionCoordinateV1::Attempt(EchoOperationActionAttemptCoordinateV1 {
        writer_head: head(),
        parent_commit_id: [0x88; 32],
        parent_frontier_tick: WorldlineTick::from_raw(3),
        attempt_sequence: 7,
        member_index: 0,
    })
}

fn derivation(kind: Kind) -> EchoOperationEffectDerivationRefusalV1 {
    EchoOperationEffectDerivationRefusalV1 {
        kind,
        detail: format!("{kind:?}"),
    }
}

/// One arm per sub-tag, 1 to 7, in sub-tag order.
fn every_arm() -> [EchoOperationEffectArmV1; 8] {
    [
        EchoOperationEffectArmV1::Committed {
            patch_digest: [0xd1; 32],
            footprint_digest: [0xd2; 32],
            observation_digest: [0xd3; 32],
        },
        EchoOperationEffectArmV1::RefusedOutsideKeys {
            detail: "slot outside the keys".to_owned(),
        },
        EchoOperationEffectArmV1::EvaluationRefused(EchoOperationEffectEvaluationRefusalV1 {
            stage: Stage::Completion,
            detail: "output too large".to_owned(),
            observation: None,
        }),
        EchoOperationEffectArmV1::DerivationRefused(derivation(Kind::NodeMissing)),
        EchoOperationEffectArmV1::BudgetExceeded {
            operations: 129,
            limit: 128,
        },
        EchoOperationEffectArmV1::PackageChanged,
        EchoOperationEffectArmV1::Violated(derivation(Kind::FootprintMismatch)),
        EchoOperationEffectArmV1::RefusedStale {
            evaluation_basis_id: [0xd3; 32],
        },
    ]
}

fn outcome(
    arm: EchoOperationEffectArmV1,
    coordinate: EchoOperationActionCoordinateV1,
) -> EchoOperationActionOutcomeV1 {
    EchoOperationActionOutcomeV1::Effect(Box::new(EchoOperationEffectResultV1 {
        invocation_id: INVOCATION,
        admission: admission(),
        arm,
        charge: EchoOperationEffectChargeV2 {
            tariff: TARIFF.to_owned(),
            units: Some(37),
        },
        coordinate: Some(coordinate),
    }))
}

fn u64le(value: u64) -> [u8; 8] {
    value.to_le_bytes()
}

fn string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&u64le(text.len() as u64));
    out.extend_from_slice(text.as_bytes());
}

/// The outer record: magic, submission, ingress, then `body`, then the
/// coordinate as the production writer emits it.
fn outer(body: &[u8], coordinate: EchoOperationActionCoordinateV1) -> Vec<u8> {
    let mut out = b"EOACT004".to_vec();
    out.extend_from_slice(&SUBMISSION);
    out.extend_from_slice(&INGRESS);
    out.extend_from_slice(body);
    push_coordinate(&mut out, coordinate);
    out
}

/// Tag 12 with `sub` and its `fields`, then the charge.
fn tag_12(sub: u8, fields: &[u8]) -> Vec<u8> {
    let mut out = vec![12];
    out.extend_from_slice(&INVOCATION);
    out.extend_from_slice(&admission_bytes());
    out.push(sub);
    out.extend_from_slice(fields);
    string(&mut out, TARIFF);
    out.push(0);
    out.extend_from_slice(&u64le(37));
    out
}

fn decode(bytes: &[u8]) -> Result<EchoOperationActionOutcomeV1, RecordError> {
    decode_outcome_record(bytes).map(|(submission, ingress, outcome, member)| {
        assert_eq!((submission, ingress, member), (SUBMISSION, INGRESS, None));
        outcome
    })
}

/// Every sub-tag 1 to 7 round-trips at each site where it is legal:
/// sub-tag 1 under a Commit coordinate, sub-tag 7 under an Attempt
/// coordinate, and sub-tags 2 to 6 under both.
#[test]
fn every_effect_sub_tag_round_trips_where_it_is_legal() {
    let mut witnesses = 0;
    for (sub_tag, arm) in (1_u8..).zip(every_arm()) {
        let sites: &[EchoOperationActionCoordinateV1] = match sub_tag {
            1 => &[commit()],
            7 => &[attempt()],
            _ => &[commit(), attempt()],
        };
        for coordinate in sites {
            let expected = outcome(arm.clone(), *coordinate);
            let bytes = encode_outcome_record(SUBMISSION, INGRESS, &expected, None)
                .unwrap_or_else(|error| panic!("sub-tag {sub_tag} writes: {error:?}"));
            assert_eq!(bytes[72], 12, "tag 12");
            assert_eq!(bytes[105 + 88], sub_tag, "sub-tag {sub_tag}");
            assert_eq!(decode(&bytes), Ok(expected), "sub-tag {sub_tag}");
            witnesses += 1;
        }
    }
    assert_eq!(witnesses, 14, "every legal sub-tag and site");
}

/// The bytes of sub-tag 5, assembled from the stated layout, are what the
/// writer writes and what the reader reads.
#[test]
fn a_budget_exceeded_vector_matches_the_stated_layout() {
    let mut fields = u64le(129).to_vec();
    fields.extend_from_slice(&u64le(128));
    let bytes = outer(&tag_12(5, &fields), commit());
    let expected = outcome(
        EchoOperationEffectArmV1::BudgetExceeded {
            operations: 129,
            limit: 128,
        },
        commit(),
    );
    assert_eq!(decode(&bytes), Ok(expected.clone()));
    assert_eq!(
        encode_outcome_record(SUBMISSION, INGRESS, &expected, None).unwrap(),
        bytes
    );
}

/// Sub-tag 3 fields: the stage, the detail, then the presence byte and, at
/// the evaluation stage, the kept observation (flyingrobots/echo#1290).
fn sub_tag_3(stage: u8, observation: Option<(Hash, Hash, u32)>) -> Vec<u8> {
    let mut fields = vec![stage];
    string(&mut fields, "fx.SourceMissing");
    match observation {
        None => fields.push(0),
        Some((reads, staged, count)) => {
            fields.push(1);
            fields.extend_from_slice(&reads);
            fields.extend_from_slice(&staged);
            fields.extend_from_slice(&count.to_le_bytes());
        }
    }
    fields
}

/// A failed authored evaluation keeps its observation (Table 11, #1290):
/// the bytes assembled from the stated layout are what the writer writes
/// and what the reader reads, at both sites.
#[test]
fn an_evaluation_failure_vector_keeps_its_observation() {
    let arm = EchoOperationEffectArmV1::EvaluationRefused(EchoOperationEffectEvaluationRefusalV1 {
        stage: Stage::Evaluation,
        detail: "fx.SourceMissing".to_owned(),
        observation: Some(crate::EchoOperationEffectFailedObservationV1 {
            reads_digest: [0xe1; 32],
            staged_digest: [0xe2; 32],
            staged_count: 1,
        }),
    });
    let fields = sub_tag_3(Stage::Evaluation.code(), Some(([0xe1; 32], [0xe2; 32], 1)));
    for coordinate in [commit(), attempt()] {
        let bytes = outer(&tag_12(3, &fields), coordinate);
        let expected = outcome(arm.clone(), coordinate);
        assert_eq!(decode(&bytes), Ok(expected.clone()));
        assert_eq!(
            encode_outcome_record(SUBMISSION, INGRESS, &expected, None).unwrap(),
            bytes
        );
    }
}

/// The observation is kept exactly at the evaluation stage: an evaluation
/// failure without one, a setup or completion refusal with one, and an
/// unknown presence byte are each refused by the reader and the writer.
#[test]
fn an_observation_off_the_evaluation_stage_is_refused() {
    let observed = Some(([0xe1; 32], [0xe2; 32], 1));
    for (stage, observation) in [
        (Stage::Evaluation, None),
        (Stage::Setup, observed),
        (Stage::Completion, observed),
    ] {
        let bytes = outer(&tag_12(3, &sub_tag_3(stage.code(), observation)), commit());
        assert!(decode(&bytes).is_err(), "{stage:?} with {observation:?}");
        let arm =
            EchoOperationEffectArmV1::EvaluationRefused(EchoOperationEffectEvaluationRefusalV1 {
                stage,
                detail: "fx.SourceMissing".to_owned(),
                observation: observation.map(|(reads, staged, count)| {
                    crate::EchoOperationEffectFailedObservationV1 {
                        reads_digest: reads,
                        staged_digest: staged,
                        staged_count: count,
                    }
                }),
            });
        assert!(
            encode_outcome_record(SUBMISSION, INGRESS, &outcome(arm, commit()), None).is_err(),
            "the writer refuses {stage:?} with {observation:?}"
        );
    }
    let mut fields = sub_tag_3(Stage::Evaluation.code(), None);
    *fields.last_mut().unwrap() = 2;
    assert!(
        decode(&outer(&tag_12(3, &fields), commit())).is_err(),
        "presence 2"
    );
}

/// Sub-tag 1 needs a Commit coordinate: under an Attempt coordinate the
/// reader refuses it.
#[test]
fn a_committed_effect_under_an_attempt_coordinate_is_refused() {
    let mut fields = [0xd1; 32].to_vec();
    fields.extend_from_slice(&[0xd2; 32]);
    fields.extend_from_slice(&[0xd3; 32]);
    assert!(
        decode(&outer(&tag_12(1, &fields), commit())).is_ok(),
        "control"
    );
    assert_eq!(
        decode(&outer(&tag_12(1, &fields), attempt())),
        Err(RecordError("an effect arm is illegal at its site"))
    );
}

/// Sub-tag 7 appears only in an abort record: under a Commit coordinate the
/// reader refuses it.
#[test]
fn a_violated_effect_under_a_commit_coordinate_is_refused() {
    let mut fields = vec![15];
    string(&mut fields, "mismatch");
    assert!(
        decode(&outer(&tag_12(7, &fields), attempt())).is_ok(),
        "control"
    );
    assert_eq!(
        decode(&outer(&tag_12(7, &fields), commit())),
        Err(RecordError("an effect arm is illegal at its site"))
    );
}

/// A derivation refusal (sub-tag 4) never holds a violation kind, and a
/// violation (sub-tag 7) never holds a refusal kind: the reader refuses
/// both, and the writer refuses to write either.
#[test]
fn a_derivation_refusal_holding_a_violation_kind_is_refused() {
    let refused = |kind: u8| {
        let mut fields = vec![kind];
        string(&mut fields, "detail");
        fields
    };
    // 11 NodeMissing is a refusal; 15 FootprintMismatch, 3 OriginMismatch
    // and 1 AuthorityMismatch are violations.
    assert!(
        decode(&outer(&tag_12(4, &refused(11)), commit())).is_ok(),
        "control"
    );
    for violation in [1, 3, 15] {
        assert_eq!(
            decode(&outer(&tag_12(4, &refused(violation)), commit())),
            Err(RecordError("a violation is not a derivation refusal")),
            "kind {violation}"
        );
    }
    assert_eq!(
        decode(&outer(&tag_12(7, &refused(11)), attempt())),
        Err(RecordError("a derivation refusal is not a violation"))
    );
    let mislabelled = outcome(
        EchoOperationEffectArmV1::DerivationRefused(derivation(Kind::FootprintMismatch)),
        commit(),
    );
    assert!(encode_outcome_record(SUBMISSION, INGRESS, &mislabelled, None).is_err());
}

fn member(seed: u8, arm: AttemptArmV1) -> AttemptMemberV1 {
    AttemptMemberV1 {
        submission_id: [seed; 32],
        ingress_id: [seed; 32],
        admission_id: [seed ^ 0x80; 32],
        grant_digest: [0; 32],
        evaluation_basis_id: [0x55; 32],
        arm,
    }
}

fn abort_record(peer: AttemptArmV1) -> AttemptRecordV1 {
    let violator = EchoOperationEffectResultV1 {
        invocation_id: INVOCATION,
        admission: admission(),
        arm: EchoOperationEffectArmV1::Violated(derivation(Kind::FootprintMismatch)),
        charge: EchoOperationEffectChargeV2 {
            tariff: TARIFF.to_owned(),
            units: Some(37),
        },
        coordinate: None,
    };
    AttemptRecordV1 {
        writer_head: head(),
        parent_commit_id: [0x88; 32],
        parent_frontier_tick: WorldlineTick::from_raw(3),
        pass_global_tick: GlobalTick::from_raw(4),
        attempt_sequence: 7,
        members: vec![
            member(
                0x01,
                AttemptArmV1::Terminal {
                    arm: TerminalArmV1::Effect(Box::new(violator)),
                    ticket_digest: [0x99; 32],
                    contract: None,
                },
            ),
            member(0x02, peer),
        ],
    }
}

/// Tag 130, an evaluated effect held pending by an abort, round-trips
/// inside an attempt record beside its violator, with its output.
#[test]
fn an_aborted_effect_round_trips_inside_an_attempt_record() {
    let record = abort_record(AttemptArmV1::Pending(PendingArmV1::AbortedEffect {
        invocation_id: [0x45; 32],
        admission: admission(),
        output: b"completed output".to_vec(),
    }));
    let bytes = record.encode().expect("an abort record writes");
    // The peer's arm: tag 130, the invocation, the admission evidence, then the output's length
    // and bytes (after the members' fixed 4 + 5 * 32 byte prefix).
    let mut tail = vec![130];
    tail.extend_from_slice(&[0x45; 32]);
    tail.extend_from_slice(&admission_bytes());
    tail.extend_from_slice(&u64le(16));
    tail.extend_from_slice(b"completed output");
    assert!(
        bytes.windows(tail.len()).any(|window| window == tail),
        "tag 130 is written as stated"
    );
    assert_eq!(AttemptRecordV1::decode(&bytes), Ok(record));
}

/// The outcome reader refuses tag 130: a pending arm is never a terminal
/// outcome.
#[test]
fn the_outcome_reader_refuses_tag_130() {
    let mut body = vec![130];
    body.extend_from_slice(&[0x45; 32]);
    body.extend_from_slice(&u64le(0));
    assert_eq!(
        decode(&outer(&body, attempt())),
        Err(RecordError("the outcome reader refuses a pending arm"))
    );
}

/// An M1 record whose patch does not exceed the limit contradicts M1: the
/// writer refuses it and the reader refuses its bytes.
#[test]
fn a_budget_exceeded_record_within_the_limit_is_refused() {
    let within = outcome(
        EchoOperationEffectArmV1::BudgetExceeded {
            operations: 128,
            limit: 128,
        },
        commit(),
    );
    assert!(encode_outcome_record(SUBMISSION, INGRESS, &within, None).is_err());
    let valid = outcome(
        EchoOperationEffectArmV1::BudgetExceeded {
            operations: 129,
            limit: 128,
        },
        commit(),
    );
    let mut bytes = encode_outcome_record(SUBMISSION, INGRESS, &valid, None).expect("M1 writes");
    let at = bytes
        .windows(16)
        .position(|window| {
            window[..8] == 129_u64.to_le_bytes() && window[8..] == 128_u64.to_le_bytes()
        })
        .expect("the M1 fields");
    bytes[at..at + 8].copy_from_slice(&0_u64.to_le_bytes());
    assert!(
        decode(&bytes).is_err(),
        "operations 0 under limit 128 is refused"
    );
}

#[cfg(feature = "trusted_runtime")]
#[test]
fn exact_max_and_overflow_have_distinct_receipts() {
    use crate::echo_operation::effect_tick::{overflowed_tariff_refusal, EffectTickResultV1};
    let EffectTickResultV1::Refused { arm, units, .. } =
        overflowed_tariff_refusal(crate::EchoOperationEffectFailedObservationV1 {
            reads_digest: [1; 32],
            staged_digest: [2; 32],
            staged_count: 0,
        })
    else {
        panic!("expected refusal")
    };
    let record = |value| {
        let mut expected = outcome(arm.clone(), commit());
        let EchoOperationActionOutcomeV1::Effect(result) = &mut expected else {
            unreachable!()
        };
        result.charge.units = value;
        let bytes = encode_outcome_record(SUBMISSION, INGRESS, &expected, None).unwrap();
        assert_eq!(decode(&bytes).unwrap(), expected);
        bytes
    };
    let exact = record(Some(u64::MAX));
    let overflow = record(units);
    assert_ne!(exact, overflow);
    // Commit coordinate occupies 153 bytes after the charge.
    let at = exact.len() - 153 - 9;
    assert_eq!(
        &exact[at..at + 9],
        &[0, 255, 255, 255, 255, 255, 255, 255, 255]
    );
    assert_eq!(overflow.len(), at + 1 + 153);
    assert_eq!(overflow[at], 1);
    for value in [0, 1, u64::MAX - 1] {
        assert_ne!(record(Some(value)), overflow);
    }
    let mut malformed = overflow;
    malformed[at] = 2;
    assert!(decode(&malformed).is_err());
    malformed[at] = 0;
    assert!(decode(&malformed).is_err());
    let mut historical = exact;
    historical.remove(at);
    historical[72] = 11;
    assert!(decode(&historical).is_err());
}

#[test]
fn committed_effect_cannot_report_overflow() {
    let mut body = tag_12(1, &[0; 96]);
    body.truncate(body.len() - 9);
    body.push(1);
    assert!(decode(&outer(&body, commit())).is_err());
}
