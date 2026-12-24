// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Outcome artifacts encode canonically and decode back (echo#1676).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code fails loudly"
)]

use echo_collections_slot::{
    Body, Failure, FailureCategory, OutcomeStatus, Place, SlotArtifact, SlotArtifactErrorKind,
    Subject, SupportKey, SupportKind, SupportSubject, TypedValue, SLOT_FAILURE_TABLE,
};

const VECTORS: &str = include_str!("fixtures/slot-artifact-vectors.txt");

fn golden_bytes() -> Vec<u8> {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some("outcome"))
        .expect("outcome vector");
    hex::decode(line.split(' ').nth(1).expect("bytes")).expect("hex")
}

fn golden() -> SlotArtifact {
    let bytes = golden_bytes();
    SlotArtifact::decode(&bytes, bytes.len()).expect("golden decodes")
}

fn outcome_of(artifact: &SlotArtifact) -> echo_collections_slot::Outcome {
    match artifact.body() {
        Body::Outcome(o) => Some((**o).clone()),
        _ => None,
    }
    .expect("an outcome body")
}

#[test]
fn reencoding_the_golden_outcome_reproduces_its_bytes() {
    let artifact = golden();
    let bytes = SlotArtifact::encode_outcome(*artifact.semantics_digest(), &outcome_of(&artifact))
        .expect("encodes");
    assert_eq!(bytes, golden_bytes());
}

#[test]
fn an_admitted_outcome_round_trips() {
    let artifact = golden();
    let mut outcome = outcome_of(&artifact);
    outcome.status = OutcomeStatus::Admitted(TypedValue {
        ty: outcome.basis.evidence.ty.clone(),
        value: echo_edict_canonical::CanonicalValueV1::Bytes(vec![9, 9]),
    });
    outcome.work_used = 77;
    let bytes =
        SlotArtifact::encode_outcome(*artifact.semantics_digest(), &outcome).expect("encodes");
    let back = SlotArtifact::decode(&bytes, bytes.len()).expect("decodes");
    assert_eq!(outcome_of(&back), outcome);
}

#[test]
fn every_failure_code_round_trips_for_an_operation_subject() {
    let artifact = golden();
    for (code, category) in SLOT_FAILURE_TABLE {
        let mut outcome = outcome_of(&artifact);
        outcome.status = OutcomeStatus::Refused(Box::new(Failure {
            category,
            code,
            subject: Subject::Operation,
        }));
        let bytes =
            SlotArtifact::encode_outcome(*artifact.semantics_digest(), &outcome).expect("encodes");
        let back = SlotArtifact::decode(&bytes, bytes.len()).expect(code);
        assert_eq!(outcome_of(&back), outcome, "{code}");
    }
    assert_eq!(SLOT_FAILURE_TABLE.len(), 26);
    assert!(SLOT_FAILURE_TABLE
        .iter()
        .any(|(code, category)| *code == "conflict" && *category == FailureCategory::Conflict));
}

#[test]
fn a_failure_whose_category_disagrees_with_its_code_is_not_encoded() {
    let artifact = golden();
    let mut outcome = outcome_of(&artifact);
    outcome.status = OutcomeStatus::Refused(Box::new(Failure {
        category: FailureCategory::Resource,
        code: "conflict",
        subject: Subject::Operation,
    }));
    assert_eq!(
        refusal_kind(&outcome),
        SlotArtifactErrorKind::FailureCategoryMismatch
    );
}

#[test]
fn a_failure_code_outside_the_table_is_refused_as_the_decoder_refuses_it() {
    let mut outcome = outcome_of(&golden());
    outcome.status = OutcomeStatus::Refused(Box::new(Failure {
        category: FailureCategory::Conflict,
        code: "futureFailure",
        subject: Subject::Operation,
    }));
    assert_eq!(
        refusal_kind(&outcome),
        SlotArtifactErrorKind::UnknownFailureCode
    );
}

#[test]
fn every_subject_kind_round_trips_in_a_refusal() {
    let artifact = golden();
    let base = outcome_of(&artifact);
    let collection = match &base.status {
        OutcomeStatus::Refused(f) => match &f.subject {
            Subject::Collection(c) => Some(c.clone()),
            _ => None,
        },
        OutcomeStatus::Admitted(_) => None,
    }
    .expect("the golden outcome refuses on a collection");
    let place = Place {
        collection: collection.clone(),
        key: base.basis.evidence.clone(),
    };
    let subjects = [
        Subject::Operation,
        Subject::Place(place.clone()),
        Subject::Collection(collection.clone()),
        Subject::Support(SupportKey {
            kind: SupportKind::Slot,
            subject: SupportSubject::Place(place.clone()),
        }),
        Subject::Support(SupportKey {
            kind: SupportKind::Owner,
            subject: SupportSubject::Place(place.clone()),
        }),
        Subject::Support(SupportKey {
            kind: SupportKind::Children,
            subject: SupportSubject::Place(place),
        }),
        Subject::Support(SupportKey {
            kind: SupportKind::Range,
            subject: SupportSubject::Collection(collection),
        }),
    ];
    for subject in subjects {
        let mut outcome = base.clone();
        outcome.status = OutcomeStatus::Refused(Box::new(Failure {
            category: FailureCategory::Conflict,
            code: "conflict",
            subject,
        }));
        let bytes =
            SlotArtifact::encode_outcome(*artifact.semantics_digest(), &outcome).expect("encodes");
        let back = SlotArtifact::decode(&bytes, bytes.len()).expect("decodes");
        assert_eq!(outcome_of(&back), outcome);
    }
}

fn refusal_kind(outcome: &echo_collections_slot::Outcome) -> SlotArtifactErrorKind {
    SlotArtifact::encode_outcome(*golden().semantics_digest(), outcome)
        .expect_err("an outcome that does not read back is not encoded")
        .kind()
}

#[test]
fn an_outcome_that_would_not_decode_is_not_encoded() {
    let mut empty_intent = outcome_of(&golden());
    empty_intent.operation.intent.clear();
    assert_eq!(refusal_kind(&empty_intent), SlotArtifactErrorKind::Shape);

    let mut foreign = outcome_of(&golden());
    foreign.basis.root.world.push(1);
    assert_eq!(refusal_kind(&foreign), SlotArtifactErrorKind::ForeignRoot);
}

#[test]
fn an_outcome_that_would_decode_to_another_value_is_not_encoded() {
    use echo_edict_canonical::CanonicalValueV1 as Value;
    let entry = |key: &str| (Value::Text(key.to_owned()), Value::Integer(1));
    let mut outcome = outcome_of(&golden());
    // Canonical CBOR sorts "a" before "b", so this map would read back changed.
    outcome.basis.evidence.value = Value::Map(vec![entry("b"), entry("a")]);
    assert_eq!(refusal_kind(&outcome), SlotArtifactErrorKind::Canonical);
}
