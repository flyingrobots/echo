// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Independently authored byte vectors for `EOACT004` and `EATT0001`
//! (ruling C016 N1 and N2), decoded by the production reader.
//!
//! Every vector is assembled here byte by byte from the layout C016 states
//! (Tables 65 and 66, rules 2 to 9), and the member-binding digest is
//! computed here from N1 rule 3. None is taken from the writer: where the
//! writer is exercised, its output is compared with these bytes. Each
//! rejection vector violates one predicate alone.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    reason = "test fixtures fail loudly; vector counts are small"
)]

use super::*;

const SUBMISSION: [u8; 32] = [0x11; 32];
const INGRESS: [u8; 32] = [0x22; 32];
const POLICY: [u8; 32] = [0x33; 32];
const INVOCATION: [u8; 32] = [0x44; 32];
const BASIS: [u8; 32] = [0x55; 32];
const WORLDLINE: [u8; 32] = [0x66; 32];
const HEAD: [u8; 32] = [0x77; 32];
const PARENT: [u8; 32] = [0x88; 32];
const TICKET: [u8; 32] = [0x99; 32];

/// The specification's vector T3 (Appendix A.1): `missing`, read
/// `atom_absent(a′)`, charge 5.
const T3: &str =
    include_str!("../../tests/fixtures/ambyte-typed-atom-vectors/appendix-a1-vectors.txt");

fn t3_bytes() -> Vec<u8> {
    let line = T3
        .lines()
        .find(|line| line.starts_with("T3 "))
        .expect("T3 is listed");
    hex::decode(line.split_whitespace().nth(3).expect("four fields")).expect("hex")
}

fn u64le(value: u64) -> [u8; 8] {
    value.to_le_bytes()
}

fn u32le(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn h(byte: u8) -> [u8; 32] {
    [byte; 32]
}

/// FE (216 bytes): package, installed operation, policy, budget × 3,
/// admission, invocation, basis.
fn fe() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&h(0xa1));
    out.extend_from_slice(&h(0xa2));
    out.extend_from_slice(&POLICY);
    out.extend_from_slice(&u64le(4));
    out.extend_from_slice(&u64le(70));
    out.extend_from_slice(&u64le(37));
    out.extend_from_slice(&h(0xa3));
    out.extend_from_slice(&INVOCATION);
    out.extend_from_slice(&BASIS);
    assert_eq!(out.len(), 216);
    out
}

/// Coordinate tag 2, Attempt.
fn attempt_coordinate(sequence: u64, member: u64) -> Vec<u8> {
    let mut out = vec![0x02];
    out.extend_from_slice(&WORLDLINE);
    out.extend_from_slice(&HEAD);
    out.extend_from_slice(&PARENT);
    out.extend_from_slice(&u64le(3));
    out.extend_from_slice(&u64le(sequence));
    out.extend_from_slice(&u64le(member));
    out
}

/// Coordinate tag 1, Commit (152 bytes after the tag).
fn commit_coordinate() -> Vec<u8> {
    let mut out = vec![0x01];
    out.extend_from_slice(&WORLDLINE);
    out.extend_from_slice(&HEAD);
    out.extend_from_slice(&u64le(4));
    out.extend_from_slice(&u64le(9));
    out.extend_from_slice(&h(0xc1));
    out.extend_from_slice(&h(0xc2));
    out.extend_from_slice(&u64le(1));
    assert_eq!(out.len(), 1 + 152);
    out
}

fn outer(tag: u8, body: &[u8], coordinate: &[u8]) -> Vec<u8> {
    let mut out = b"EOACT004".to_vec();
    out.extend_from_slice(&SUBMISSION);
    out.extend_from_slice(&INGRESS);
    out.push(tag);
    out.extend_from_slice(body);
    out.extend_from_slice(coordinate);
    out
}

fn failed_body(coverage: &[([u8; 32], [u8; 32], [u8; 32])]) -> Vec<u8> {
    let observation = t3_bytes();
    let mut out = INVOCATION.to_vec();
    out.extend_from_slice(&u64le(observation.len() as u64));
    out.extend_from_slice(&observation);
    out.extend_from_slice(&u32le(coverage.len() as u32));
    for (warp, node, ty) in coverage {
        out.extend_from_slice(warp);
        out.extend_from_slice(node);
        out.extend_from_slice(ty);
    }
    out
}

fn decode(bytes: &[u8]) -> Result<EchoOperationActionOutcomeV1, RecordError> {
    decode_outcome_record(bytes).map(|(submission, ingress, outcome, member)| {
        assert_eq!((submission, ingress, member), (SUBMISSION, INGRESS, None));
        outcome
    })
}

fn attempt_coordinate_value(sequence: u64, member: u32) -> EchoOperationActionCoordinateV1 {
    EchoOperationActionCoordinateV1::Attempt(EchoOperationActionAttemptCoordinateV1 {
        writer_head: WriterHeadKey {
            worldline_id: crate::WorldlineId::from_bytes(WORLDLINE),
            head_id: HeadId::from_bytes(HEAD),
        },
        parent_commit_id: PARENT,
        parent_frontier_tick: WorldlineTick::from_raw(3),
        attempt_sequence: sequence,
        member_index: member,
    })
}

// ---------------------------------------------------------------------------
// Outer records
// ---------------------------------------------------------------------------

/// Tag 6 `Failed` under an Attempt coordinate, carrying vector T3 as its
/// OBS: decoded by the production reader, and written byte for byte by the
/// production writer.
#[test]
fn failed_arm_vector_round_trips() {
    let bytes = outer(6, &failed_body(&[]), &attempt_coordinate(7, 0));
    let outcome = decode(&bytes).expect("a valid Failed record");
    let expected =
        EchoOperationActionOutcomeV1::BoundedRead(Box::new(EchoOperationBoundedReadResultV1 {
            arm: EchoOperationBoundedReadArmV1::Failed {
                invocation_id: EchoOperationInvocationIdV1(INVOCATION),
                observation: t3_bytes(),
                coverage: Vec::new(),
            },
            coordinate: Some(attempt_coordinate_value(7, 0)),
        }));
    assert_eq!(outcome, expected);
    assert_eq!(
        encode_outcome_record(SUBMISSION, INGRESS, &expected, None).expect("writes"),
        bytes
    );
}

/// Tag 5 `RefusedStale` under a Commit coordinate.
#[test]
fn refused_stale_vector_decodes() {
    let mut body = INVOCATION.to_vec();
    body.extend_from_slice(&BASIS);
    let bytes = outer(5, &body, &commit_coordinate());
    let EchoOperationActionOutcomeV1::BoundedRead(result) = decode(&bytes).expect("valid") else {
        panic!("a bounded-read arm");
    };
    assert_eq!(
        result.arm,
        EchoOperationBoundedReadArmV1::RefusedStale {
            invocation_id: EchoOperationInvocationIdV1(INVOCATION),
            evaluation_basis_id: EchoOperationEvaluationBasisIdV1(BASIS),
        }
    );
    assert!(matches!(
        result.coordinate,
        Some(EchoOperationActionCoordinateV1::Commit(coordinate))
            if coordinate.member_index == 1 && coordinate.commit_id == h(0xc1)
    ));
}

/// Tag 7 `RefusedOutsideKeys` needs at least one uncovered read.
#[test]
fn refused_outside_keys_vector_needs_coverage() {
    let entry = (h(0x01), h(0x09), h(0x03));
    let bytes = outer(7, &failed_body(&[entry]), &attempt_coordinate(1, 0));
    let EchoOperationActionOutcomeV1::BoundedRead(result) = decode(&bytes).expect("valid") else {
        panic!("a bounded-read arm");
    };
    let EchoOperationBoundedReadArmV1::RefusedOutsideKeys { coverage, .. } = result.arm else {
        panic!("tag 7");
    };
    assert_eq!(coverage.len(), 1);
    assert_eq!(coverage[0].address.local_id.0, h(0x09));
    assert_eq!(coverage[0].requested_type.0, h(0x03));
    let empty = outer(7, &failed_body(&[]), &attempt_coordinate(1, 0));
    assert!(decode(&empty).is_err(), "count ≥ 1");
}

/// Tag 8 `ReadOutsideAperture`.
#[test]
fn read_outside_aperture_vector_decodes() {
    let mut body = INVOCATION.to_vec();
    body.extend_from_slice(&BASIS);
    body.extend_from_slice(&h(0xd1));
    body.extend_from_slice(&h(0xd2));
    body.extend_from_slice(&h(0x01));
    body.extend_from_slice(&h(0x09));
    let bytes = outer(8, &body, &attempt_coordinate(2, 0));
    let EchoOperationActionOutcomeV1::BoundedRead(result) = decode(&bytes).expect("valid") else {
        panic!("a bounded-read arm");
    };
    assert_eq!(
        result.arm,
        EchoOperationBoundedReadArmV1::ReadOutsideAperture {
            invocation_id: EchoOperationInvocationIdV1(INVOCATION),
            evaluation_basis_id: EchoOperationEvaluationBasisIdV1(BASIS),
            input_digest: h(0xd1),
            aperture_digest: h(0xd2),
            address: NodeKey {
                warp_id: crate::WarpId(h(0x01)),
                local_id: crate::NodeId(h(0x09)),
            },
        }
    );
}

/// Rule 5a: a vector on each side of the tag 2 and tag 4 boundary for
/// codes 10 and 13 under each cause (code 13 under every projection
/// sub-code: 3 is language class, 1, 2 and 4 to 8 invariant), and the refusal of each illegal
/// pairing (V1). An invariant cause in tag 2 is legal only under a Commit
/// coordinate.
#[test]
fn rule_5a_boundary_vectors() {
    let fixed = |tag: u8, cause: &[u8], coordinate: &[u8]| {
        let mut body = cause.to_vec();
        body.extend_from_slice(&fe());
        decode(&outer(tag, &body, coordinate))
    };
    let attempt = attempt_coordinate(1, 0);
    let commit = commit_coordinate();
    // Language class: tag 4.
    for cause in [
        &[0x04][..],
        &[0x05],
        &[0x06],
        &[0x07],
        &[0x08],
        &[0x09],
        &[0x0b],
        &[0x0a, 0x07],
        &[0x0d, 0x12, 0x03],
    ] {
        assert!(fixed(4, cause, &attempt).is_ok(), "tag 4 {cause:02x?}");
        assert!(fixed(2, cause, &commit).is_err(), "V1: tag 2 {cause:02x?}");
    }
    // Host refusals: tag 2, under either coordinate.
    for cause in [
        &[0x01, 0x00][..],
        &[0x02],
        &[0x03],
        &[0x0a, 0x08],
        &[0x0e],
        &[0x0f],
    ] {
        assert!(fixed(2, cause, &attempt).is_ok(), "tag 2 {cause:02x?}");
        assert!(fixed(2, cause, &commit).is_ok(), "tag 2 {cause:02x?}");
        assert!(fixed(4, cause, &attempt).is_err(), "V1: tag 4 {cause:02x?}");
    }
    // Invariant causes: tag 2 under a Commit coordinate only.
    for cause in [
        &[0x01, 0x01][..],
        &[0x01, 0x02],
        &[0x0a, 0x09],
        &[0x0a, 0x0a],
        &[0x0a, 0x0b],
        &[0x0c],
        &[0x0d, 0x12, 0x01],
        &[0x0d, 0x12, 0x02],
        &[0x0d, 0x12, 0x04],
        &[0x0d, 0x12, 0x05],
        &[0x0d, 0x12, 0x06],
        &[0x0d, 0x12, 0x07],
        &[0x0d, 0x12, 0x08],
    ] {
        assert!(
            fixed(2, cause, &commit).is_ok(),
            "tag 2 commit {cause:02x?}"
        );
        assert!(
            fixed(2, cause, &attempt).is_err(),
            "V1: tag 2 attempt {cause:02x?}"
        );
        assert!(fixed(4, cause, &commit).is_err(), "V1: tag 4 {cause:02x?}");
    }
    // A cause no writer pairs with its code.
    assert!(fixed(2, &[0x0a, 0x01], &commit).is_err());
    assert!(fixed(2, &[0x01, 0x07], &commit).is_err());
    // A projection sub-code outside P1 to P8.
    for projection in [0x00, 0x09] {
        assert!(fixed(2, &[0x0d, 0x12, projection], &commit).is_err());
        assert!(fixed(4, &[0x0d, 0x12, projection], &attempt).is_err());
    }
}

/// The reader refuses a pending arm, an attempt-only arm and an admission
/// refusal through the outcome reader, a trailing byte, and an unknown
/// coordinate tag.
#[test]
fn outcome_reader_refusals() {
    let fe_body = {
        let mut body = vec![0x04];
        body.extend_from_slice(&fe());
        body
    };
    // A pending arm through the outcome reader.
    let mut pending = INVOCATION.to_vec();
    pending.extend_from_slice(&u64le(0));
    pending.extend_from_slice(&u32le(0));
    assert!(decode(&outer(128, &pending, &attempt_coordinate(1, 0))).is_err());
    // A violation (tag 9) is attempt-only (C016 N2 rule 6, V1): an outer
    // record with a Commit coordinate refuses it; an Attempt coordinate
    // (the abort's) carries it.
    let mut violation = INVOCATION.to_vec();
    violation.extend_from_slice(&[0x05, 0x02]);
    assert!(decode(&outer(9, &violation, &attempt_coordinate(1, 0))).is_ok());
    assert!(decode(&outer(9, &violation, &commit_coordinate())).is_err());
    // A trailing byte after the coordinate.
    let mut trailing = outer(4, &fe_body, &attempt_coordinate(1, 0));
    assert!(decode(&trailing).is_ok());
    trailing.push(0);
    assert!(decode(&trailing).is_err());
    // An unknown coordinate tag.
    let mut unknown = attempt_coordinate(1, 0);
    unknown[0] = 0x03;
    assert!(decode(&outer(4, &fe_body, &unknown)).is_err());
    // A footprint conflict (tag 3) under an Attempt coordinate.
    let mut conflict = Vec::new();
    for seed in 0..3 {
        conflict.extend_from_slice(&h(seed));
    }
    for value in [1_u64, 2, 3] {
        conflict.extend_from_slice(&u64le(value));
    }
    for seed in 3..11 {
        conflict.extend_from_slice(&h(seed));
    }
    conflict.extend_from_slice(&u32le(1));
    conflict.extend_from_slice(&u32le(0));
    assert!(decode(&outer(3, &conflict, &commit_coordinate())).is_ok());
    assert!(
        decode(&outer(3, &conflict, &attempt_coordinate(1, 0))).is_err(),
        "V3: a conflict is decided only in a commit"
    );
}

/// C016 "Required outcomes", an attempt-only arm under a Commit coordinate.
/// Tags 6 (`Failed`), 7 (`RefusedOutsideKeys`) and 8
/// (`ReadOutsideAperture`) are not attempt-only: a unit in which a peer
/// commits records them with the commit's coordinate, so each decodes under
/// either coordinate. Tag 9 is attempt-only and is refused under a Commit
/// coordinate (`outcome_reader_refusals`).
#[test]
fn bounded_read_terminal_arms_decode_under_either_coordinate() {
    let mut aperture = INVOCATION.to_vec();
    aperture.extend_from_slice(&BASIS);
    for seed in [0xd1, 0xd2, 0x01, 0x09] {
        aperture.extend_from_slice(&h(seed));
    }
    for (tag, body) in [
        (6, failed_body(&[])),
        (7, failed_body(&[(h(0x01), h(0x09), h(0x03))])),
        (8, aperture),
    ] {
        for coordinate in [attempt_coordinate(1, 0), commit_coordinate()] {
            let bytes = outer(tag, &body, &coordinate);
            let outcome = decode(&bytes).unwrap_or_else(|error| {
                panic!("tag {tag} under {:#04x}: {error:?}", coordinate[0])
            });
            assert_eq!(
                encode_outcome_record(SUBMISSION, INGRESS, &outcome, None).expect("writes"),
                bytes,
                "tag {tag} round-trips"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Tag 10
// ---------------------------------------------------------------------------

fn tag10(code_and_cause: &[u8], detail: &[u8], flag: u8) -> Vec<u8> {
    let mut out = b"EOACT004".to_vec();
    out.extend_from_slice(&SUBMISSION);
    out.extend_from_slice(&INGRESS);
    out.push(0x0a);
    out.extend_from_slice(code_and_cause);
    out.extend_from_slice(&u16::try_from(detail.len()).expect("fits").to_le_bytes());
    out.extend_from_slice(detail);
    out.extend_from_slice(&POLICY);
    out.push(flag);
    out.extend_from_slice(&INVOCATION);
    out
}

/// The pinned tag 10 vector of C016 N2 rule 7, byte for byte.
#[test]
fn pinned_admission_refusal_vector_decodes() {
    let bytes = tag10(&[0x06, 0x01], b"input", 0x01);
    let after_tag = &bytes[8 + 32 + 32 + 1..][..5];
    assert_eq!(after_tag, [0x06, 0x01, 0x05, 0x00, 0x69]);
    let record = decode_admission_refusal_record(&bytes).expect("the pinned vector");
    assert_eq!(
        record,
        AdmissionRefusalRecordV1 {
            submission_id: SUBMISSION,
            ingress_id: INGRESS,
            code: 6,
            cause: Some(1),
            aperture_digest: None,
            detail: "input".to_owned(),
            admission_policy_id: POLICY,
            identity_flag: 1,
            identity: INVOCATION,
        }
    );
    // A trailing coordinate is refused: tag 10 is coordinate-free.
    let mut with_coordinate = bytes.clone();
    with_coordinate.extend_from_slice(&attempt_coordinate(1, 0));
    assert!(decode_admission_refusal_record(&with_coordinate).is_err());
    // The outcome reader refuses tag 10.
    assert!(decode_outcome_record(&bytes).is_err());
}

/// flyingrobots/echo#1389: the three effect refusals recovery can prove
/// from retained data, byte for byte after tag 10. Codes 16 and 17 carry no
/// cause byte; code 3 cause 3 is the missing effect host policy. Each
/// carries flag 1 and the invocation identity.
#[test]
fn pinned_effect_refusal_vectors_decode() {
    for (code_and_cause, code, cause) in [
        (&[0x10][..], 16, None),
        (&[0x11][..], 17, None),
        (&[0x03, 0x03][..], 3, Some(3)),
    ] {
        let bytes = tag10(code_and_cause, b"", 0x01);
        let after_tag = &bytes[8 + 32 + 32 + 1..][..code_and_cause.len() + 2];
        let mut expected = code_and_cause.to_vec();
        expected.extend_from_slice(&[0x00, 0x00]);
        assert_eq!(after_tag, expected, "code {code}");
        let record = decode_admission_refusal_record(&bytes).expect("the pinned vector");
        assert_eq!(
            record,
            AdmissionRefusalRecordV1 {
                submission_id: SUBMISSION,
                ingress_id: INGRESS,
                code,
                cause,
                aperture_digest: None,
                detail: String::new(),
                admission_policy_id: POLICY,
                identity_flag: 1,
                identity: INVOCATION,
            }
        );
        assert_eq!(encode_admission_refusal_record(&record), bytes);
        // V15: flag 2 is code 1's alone.
        assert!(decode_admission_refusal_record(&tag10(code_and_cause, b"", 0x02)).is_err());
    }
    // Code 18 is unassigned, and code 3 has no cause 4.
    assert!(decode_admission_refusal_record(&tag10(&[0x12], b"", 0x01)).is_err());
    assert!(decode_admission_refusal_record(&tag10(&[0x03, 0x04], b"", 0x01)).is_err());
}

/// V15, V16 and V18.
#[test]
fn admission_refusal_predicates() {
    // V15: flag 2 exactly for code 1.
    assert!(decode_admission_refusal_record(&tag10(&[0x01], b"", 0x02)).is_ok());
    assert!(decode_admission_refusal_record(&tag10(&[0x01], b"", 0x01)).is_err());
    assert!(decode_admission_refusal_record(&tag10(&[0x06, 0x01], b"", 0x02)).is_err());
    // V16: code 14's reason is 1 to 6.
    assert!(decode_admission_refusal_record(&tag10(&[0x0e, 0x02], b"", 0x01)).is_ok());
    assert!(decode_admission_refusal_record(&tag10(&[0x0e, 0x07], b"", 0x01)).is_err());
    // V18: valid UTF-8 of at most 1024 bytes.
    assert!(decode_admission_refusal_record(&tag10(&[0x02], &[b'a'; 1024], 0x01)).is_ok());
    assert!(decode_admission_refusal_record(&tag10(&[0x02], &[b'a'; 1025], 0x01)).is_err());
    assert!(decode_admission_refusal_record(&tag10(&[0x02], &[0xff], 0x01)).is_err());
    // Code 15 carries the aperture digest after its code.
    let mut aperture = vec![0x0f];
    aperture.extend_from_slice(&h(0xe1));
    let record = decode_admission_refusal_record(&tag10(&aperture, b"", 0x01)).expect("code 15");
    assert_eq!(record.aperture_digest, Some(h(0xe1)));
}

/// The tag 10 writer reproduces every pinned reader vector byte for byte.
#[test]
fn admission_refusal_encoder_round_trips_pinned_vectors() {
    let mut aperture = vec![0x0f];
    aperture.extend_from_slice(&h(0xe1));
    let vectors = [
        tag10(&[0x06, 0x01], b"input", 0x01),
        tag10(&[0x01], b"", 0x02),
        tag10(&[0x0e, 0x02], b"", 0x01),
        tag10(&[0x02], &[b'a'; 1024], 0x01),
        tag10(&aperture, b"", 0x01),
    ];
    for bytes in vectors {
        let record = decode_admission_refusal_record(&bytes).expect("a pinned vector");
        assert_eq!(encode_admission_refusal_record(&record), bytes);
    }
    // The writer truncates an over-long detail on a character boundary.
    let mut long = decode_admission_refusal_record(&tag10(&[0x02], b"", 0x01)).expect("code 2");
    long.detail = format!("{}é", "a".repeat(1023));
    let decoded = decode_admission_refusal_record(&encode_admission_refusal_record(&long))
        .expect("a truncated detail decodes");
    assert_eq!(decoded.detail, "a".repeat(1023));
}

/// The writer's code and cause for each admission error kind tag 10
/// encodes (C016 N2 rule 7, Table 72) are read back as the same kind.
#[test]
fn every_encodable_admission_kind_round_trips_through_tag_10() {
    use EchoOperationInvocationAdmissionErrorKind as Kind;
    use EchoOperationOperationalRequirementReasonV1 as Reason;
    let cases = [
        (Kind::MalformedInvocation, None, 1, 2),
        (Kind::OperationUnavailable, None, 2, 1),
        (Kind::ExecutionUnavailable, Some(2), 3, 1),
        (Kind::OperationCoordinateMismatch, None, 4, 1),
        (Kind::OperationProfileMismatch, None, 5, 1),
        (Kind::ApplicationInputMismatch, Some(3), 6, 1),
        (Kind::AuthorityProfileMismatch, None, 7, 1),
        (Kind::AuthorityGrantMismatch, None, 8, 1),
        (Kind::BudgetExceeded, Some(2), 9, 1),
        (Kind::BasisMismatch, Some(1), 10, 1),
        (Kind::UnsupportedTariff, None, 11, 1),
        (Kind::TariffMismatch, None, 12, 1),
        (Kind::SemanticBudgetExceeded, None, 13, 1),
        (
            Kind::OperationalRequirementExceeded {
                reason: Reason::ReadBytesShortfall,
            },
            None,
            14,
            1,
        ),
        (
            Kind::ReadApertureUnauthorized {
                aperture_digest: h(0xe1),
            },
            None,
            15,
            1,
        ),
        (Kind::ExecutionUnavailable, Some(3), 3, 1),
        (Kind::EffectProfileMetadataMissing, None, 16, 1),
        (Kind::EffectKeysUnavailable, None, 17, 1),
    ];
    for (kind, cause, code, flag) in cases {
        let mut error = invocation_admission_error(kind, "refused");
        if let Some(cause) = cause {
            error = error.with_cause(cause);
        }
        let record =
            admission_refusal_record_v1(SUBMISSION, INGRESS, &error, POLICY, &[0xff], b"envelope")
                .expect("the kind has a tag 10 encoding");
        assert_eq!(
            (record.code, record.identity_flag),
            (code, flag),
            "{kind:?}"
        );
        let decoded = decode_admission_refusal_record(&encode_admission_refusal_record(&record))
            .expect("the writer's record decodes");
        assert_eq!(admission_refusal_kind_v1(&decoded), Some(kind));
        assert!(admission_refusal_identity_matches_v1(
            &decoded,
            &[0xff],
            b"envelope"
        ));
    }
}

/// A refusal with no tag 10 encoding is not written: a code with causes
/// raised where none is assigned.
#[test]
fn unencodable_admission_refusals_have_no_record() {
    use EchoOperationInvocationAdmissionErrorKind as Kind;
    for kind in [Kind::ExecutionUnavailable, Kind::BudgetExceeded] {
        let error = invocation_admission_error(kind, "refused");
        assert_eq!(
            admission_refusal_record_v1(SUBMISSION, INGRESS, &error, POLICY, &[0xff], b""),
            None,
            "{kind:?}"
        );
    }
}

/// A 1025-byte detail whose 1024th byte falls inside a multi-byte
/// character is stored as its longest prefix that ends on a boundary.
#[test]
fn detail_truncates_on_a_character_boundary() {
    let exact = "a".repeat(1024);
    assert_eq!(truncated_detail(&exact), exact);
    let mut split = "a".repeat(1023);
    split.push('é'); // bytes 1024 and 1025
    assert_eq!(split.len(), 1025);
    assert_eq!(truncated_detail(&split), "a".repeat(1023));
}

// ---------------------------------------------------------------------------
// Attempt records
// ---------------------------------------------------------------------------

/// One member: its binding fields, then `arm` (tag, body and, for a
/// terminal arm, the custody fields).
struct Member {
    submission: [u8; 32],
    ingress: [u8; 32],
    arm: Vec<u8>,
}

fn terminal(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(body);
    out.extend_from_slice(&TICKET);
    out.push(0x00); // contract evidence: none
    out
}

/// An attempt record, its digest computed here from C016 N1 rule 3.
fn attempt(members: &[Member]) -> Vec<u8> {
    attempt_with(members, |_| {})
}

fn attempt_with(members: &[Member], tamper: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut out = b"EATT0001".to_vec();
    out.extend_from_slice(&WORLDLINE);
    out.extend_from_slice(&HEAD);
    out.extend_from_slice(&PARENT);
    out.extend_from_slice(&u64le(3)); // parent frontier tick
    out.extend_from_slice(&u64le(5)); // pass global tick
    out.extend_from_slice(&u64le(7)); // attempt sequence
    out.extend_from_slice(&u32le(members.len() as u32));
    let mut digest = blake3::Hasher::new();
    digest.update(b"echo:action-attempt-members:v1\0");
    digest.update(&WORLDLINE);
    digest.update(&HEAD);
    digest.update(&PARENT);
    digest.update(&u64le(3));
    digest.update(&u64le(5));
    digest.update(&u64le(7));
    digest.update(&u32le(members.len() as u32));
    for (index, member) in members.iter().enumerate() {
        let index = u32le(index as u32);
        let fields = [member.submission, member.ingress, h(0xa3), h(0xab), BASIS];
        out.extend_from_slice(&index);
        digest.update(&index);
        for field in fields {
            out.extend_from_slice(&field);
            digest.update(&field);
        }
        out.extend_from_slice(&member.arm);
    }
    tamper(&mut out);
    out.extend_from_slice(digest.finalize().as_bytes());
    out
}

fn member(seed: u8, arm: Vec<u8>) -> Member {
    Member {
        submission: h(seed),
        ingress: h(seed),
        arm,
    }
}

fn violation_f5(charge: u64, bound: u64) -> Vec<u8> {
    let mut body = INVOCATION.to_vec();
    body.extend_from_slice(&[0x05, 0x01]);
    body.extend_from_slice(&u64le(charge));
    body.extend_from_slice(&u64le(bound));
    terminal(9, &body)
}

/// An attempt record with a terminal member (`Failed`) and a member with no
/// arm (a void attempt, tag 0 cause 1), decoded by the production reader.
#[test]
fn attempt_record_with_a_terminal_and_a_void_member_decodes() {
    let bytes = attempt(&[
        member(0x01, terminal(6, &failed_body(&[]))),
        member(0x02, vec![0x00, 0x01]),
    ]);
    let record = AttemptRecordV1::decode(&bytes).expect("a valid attempt record");
    assert_eq!(record.attempt_sequence, 7);
    assert_eq!(record.pass_global_tick, GlobalTick::from_raw(5));
    assert_eq!(record.parent_frontier_tick, WorldlineTick::from_raw(3));
    assert_eq!(record.members.len(), 2);
    assert!(matches!(
        &record.members[0].arm,
        AttemptArmV1::Terminal {
            arm: TerminalArmV1::BoundedRead(EchoOperationBoundedReadArmV1::Failed { .. }),
            ticket_digest,
            contract: None,
        } if *ticket_digest == TICKET
    ));
    assert_eq!(
        record.members[1].arm,
        AttemptArmV1::NoArm(NO_ARM_VOID_LIMIT)
    );
    // The writer writes the same bytes.
    assert_eq!(record.encode().expect("writes"), bytes);
}

/// N1 rule 7's intra-record checks: indexes run `0..n`, ingress ids
/// strictly increase, no submission repeats, and the digest recomputes.
#[test]
fn attempt_record_refusals() {
    let good = [
        member(0x01, terminal(6, &failed_body(&[]))),
        member(0x02, vec![0x00, 0x01]),
    ];
    assert!(AttemptRecordV1::decode(&attempt(&good)).is_ok());
    // A repeated index: the second member claims index 0.
    let repeated = attempt_with(&good, |out| {
        let second = out.len() - (4 + 32 * 5 + 2);
        out[second..second + 4].copy_from_slice(&u32le(0));
    });
    assert!(AttemptRecordV1::decode(&repeated).is_err());
    // Ingress out of order.
    let swapped = [
        member(0x02, vec![0x00, 0x01]),
        member(0x01, terminal(6, &failed_body(&[]))),
    ];
    assert!(AttemptRecordV1::decode(&attempt(&swapped)).is_err());
    // A substituted ingress id leaves the digest unrecomputable.
    let mut substituted = attempt(&good);
    let first_ingress = 8 + 32 * 3 + 8 * 3 + 4 + 4 + 32;
    substituted[first_ingress] ^= 1;
    assert!(AttemptRecordV1::decode(&substituted).is_err());
    // A repeated submission under distinct ingress ids.
    let twice = [
        Member {
            submission: h(0x01),
            ingress: h(0x01),
            arm: vec![0x00, 0x01],
        },
        Member {
            submission: h(0x01),
            ingress: h(0x02),
            arm: vec![0x00, 0x01],
        },
    ];
    assert!(AttemptRecordV1::decode(&attempt(&twice)).is_err());
    // An embedded arm with an inserted coordinate.
    let mut inserted = terminal(6, &failed_body(&[]));
    let custody = inserted.split_off(inserted.len() - 33);
    inserted.extend_from_slice(&attempt_coordinate(7, 0));
    inserted.extend_from_slice(&custody);
    assert!(AttemptRecordV1::decode(&attempt(&[member(0x01, inserted)])).is_err());
    // An empty record.
    assert!(AttemptRecordV1::decode(&attempt(&[])).is_err());
    // A committed arm is never a member.
    assert!(AttemptRecordV1::decode(&attempt(&[member(0x01, vec![0x01])])).is_err());
}

/// V19 and V20: tag 0 cause 3 only in an abort record; cause 4, an
/// effect's key deferral, in any attempt record (V20 as amended by #1258).
#[test]
fn no_arm_cause_predicates() {
    assert!(AttemptRecordV1::decode(&attempt(&[member(0x01, vec![0x00, 0x02])])).is_ok());
    assert!(
        AttemptRecordV1::decode(&attempt(&[member(0x01, vec![0x00, 0x03])])).is_err(),
        "V19"
    );
    assert!(AttemptRecordV1::decode(&attempt(&[
        member(0x01, vec![0x00, 0x03]),
        member(0x02, violation_f5(11, 10)),
    ]))
    .is_ok());
    assert!(
        AttemptRecordV1::decode(&attempt(&[member(0x01, vec![0x00, 0x04])])).is_ok(),
        "V20 as amended: an effect deferred under D3"
    );
    assert!(
        AttemptRecordV1::decode(&attempt(&[member(0x01, vec![0x00, 0x05])])).is_err(),
        "no cause beyond the key deferral"
    );
}

/// V21, the abort legality of C016 Table 67: in an abort record the legal
/// terminal tags are 2 (host causes only), 5 and 9; 6, 7, 8 and 4 are
/// refused; pending arms appear only there.
#[test]
fn abort_legality_predicates() {
    let violator = || member(0xf0, violation_f5(11, 10));
    let fixed = |tag: u8, cause: &[u8]| {
        let mut body = cause.to_vec();
        body.extend_from_slice(&fe());
        terminal(tag, &body)
    };
    let stale = {
        let mut body = INVOCATION.to_vec();
        body.extend_from_slice(&BASIS);
        terminal(5, &body)
    };
    let pending_ambyte = {
        let mut arm = vec![128];
        arm.extend_from_slice(&INVOCATION);
        let observation = t3_bytes();
        arm.extend_from_slice(&u64le(observation.len() as u64));
        arm.extend_from_slice(&observation);
        arm.extend_from_slice(&u32le(0));
        arm
    };
    // The F1 peer body of rule 9: `02 0a 07` then FE.
    let pending_fixed = {
        let mut arm = vec![129, 0x02, 0x0a, 0x07];
        arm.extend_from_slice(&fe());
        arm
    };
    for legal in [
        fixed(2, &[0x0a, 0x08]),
        stale.clone(),
        pending_ambyte.clone(),
        pending_fixed.clone(),
        vec![0x00, 0x01],
    ] {
        assert!(
            AttemptRecordV1::decode(&attempt(&[member(0x01, legal), violator()])).is_ok(),
            "legal beside a violator"
        );
    }
    for illegal in [
        fixed(2, &[0x0a, 0x09]),
        fixed(4, &[0x0a, 0x07]),
        terminal(6, &failed_body(&[])),
    ] {
        assert!(
            AttemptRecordV1::decode(&attempt(&[member(0x01, illegal), violator()])).is_err(),
            "V21 or V1"
        );
    }
    // Pending arms appear only in an abort record.
    assert!(AttemptRecordV1::decode(&attempt(&[member(0x01, pending_ambyte)])).is_err());
    assert!(AttemptRecordV1::decode(&attempt(&[member(0x01, pending_fixed)])).is_err());
    // Without an abort, a language failure and a stale refusal are terminal.
    assert!(AttemptRecordV1::decode(&attempt(&[
        member(0x01, terminal(6, &failed_body(&[]))),
        member(0x02, stale),
    ]))
    .is_ok());
}

/// The violation details of rule 6: the F5 entry and the complete
/// `AdapterExceededBound` arm decode; V9, V11 and V12 refuse their false
/// conditions.
#[test]
fn violation_vectors_and_predicates() {
    let alone = |arm: Vec<u8>| AttemptRecordV1::decode(&attempt(&[member(0x01, arm)]));
    // F5: charge 11 against bound 10; V12 refuses charge == bound.
    let record = alone(violation_f5(11, 10)).expect("F5");
    assert!(matches!(
        &record.members[0].arm,
        AttemptArmV1::Terminal {
            arm: TerminalArmV1::Violation {
                violation: EchoOperationViolationV1::ChargeExceedsBound {
                    charge: 11,
                    bound: 10
                },
                ..
            },
            ..
        }
    ));
    assert!(alone(violation_f5(10, 10)).is_err(), "V12");
    // The complete class 2 arm: `09 <invocation> 02 <site> <maximum> <warp>
    // <node> <delivered> <breach hash>`.
    let adapter = |maximum: u64, delivered: u64| {
        let mut body = INVOCATION.to_vec();
        body.push(0x02);
        body.extend_from_slice(&u64le(1));
        body.extend_from_slice(&u64le(maximum));
        body.extend_from_slice(&h(0x01));
        body.extend_from_slice(&h(0x02));
        body.extend_from_slice(&u64le(delivered));
        body.extend_from_slice(&h(0xbb));
        terminal(9, &body)
    };
    assert!(alone(adapter(4, 5)).is_ok());
    assert!(alone(adapter(5, 5)).is_err(), "V9");
    // Class 4: an invariant cause; Projection P3 is language class (V11).
    let class4 = |cause: &[u8]| {
        let mut body = INVOCATION.to_vec();
        body.push(0x04);
        body.extend_from_slice(cause);
        body.extend_from_slice(&fe());
        terminal(9, &body)
    };
    assert!(
        alone(class4(&[0x07])).is_ok(),
        "EvaluationAuthorityMismatch"
    );
    assert!(alone(class4(&[0x06, 0x01])).is_ok());
    assert!(alone(class4(&[0x06, 0x03])).is_err(), "V11");
    // Class 1: `CapabilityNotGranted(ReadAtoms)`.
    let mut capability = INVOCATION.to_vec();
    capability.extend_from_slice(&[0x01, 0x03]);
    assert!(alone(terminal(9, &capability)).is_ok());
}

// ---------------------------------------------------------------------------
// Rule 5a's cause bytes come from the production causes
// ---------------------------------------------------------------------------

/// The writer's cause bytes for each cause that shares a code, in
/// `FixedOperationCause` declaration order (rule 5a, "Cause byte").
#[test]
fn shared_codes_carry_their_cause_ordinal() {
    use admitted_evaluator::{FixedOperationCause as C, ProjectionCause as P};
    let bytes = |cause| {
        let cause = ObstructionCauseV1::of(cause);
        (cause.cause, cause.projection)
    };
    assert_eq!(bytes(C::ProgramInvocationKindMismatch), (1, 0));
    assert_eq!(bytes(C::MissingAnchor), (2, 0));
    assert_eq!(bytes(C::InvocationWarpMissing), (7, 0));
    assert_eq!(bytes(C::ObservedWarpMissing), (8, 0));
    assert_eq!(bytes(C::AncestorWarpMissing), (9, 0));
    assert_eq!(bytes(C::MalformedDescent), (10, 0));
    assert_eq!(bytes(C::FootprintMismatch), (11, 0));
    assert_eq!(bytes(C::Projection(P::OutputRefused)), (18, 3));
    assert_eq!(bytes(C::Projection(P::ResultInvalid)), (18, 8));
    // Codes with one class carry no cause byte.
    assert_eq!(bytes(C::NodeMissing), (0, 0));
    assert_eq!(bytes(C::BudgetExhausted), (0, 0));
    // Each cause's class under rule 5a is the class C007 assigns it.
    for cause in [
        C::ProgramInvocationKindMismatch,
        C::MissingAnchor,
        C::ReplacementTooLarge,
        C::ObservationChanged,
        C::ObservationUnavailable,
        C::BudgetExhausted,
        C::InvocationWarpMissing,
        C::ObservedWarpMissing,
        C::AncestorWarpMissing,
        C::MalformedDescent,
        C::FootprintMismatch,
        C::NodeMissing,
        C::NodeTypeMismatch,
        C::AttachmentMissing,
        C::AttachmentNotAtom,
        C::AttachmentTypeMismatch,
        C::PreconditionMismatch,
        C::Projection(P::InputNotCanonical),
        C::Projection(P::OutputRefused),
        C::Projection(P::ResultExceedsBound),
    ] {
        assert_eq!(
            fixed_cause_class(
                obstruction_kind_code(cause.kind()),
                ObstructionCauseV1::of(cause)
            ),
            Some(cause.class()),
            "{cause:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// The reader-predicate gate (flyingrobots/echo#1372; C016 N4 rule 6)
// ---------------------------------------------------------------------------

mod reader_predicate_gate {
    use super::*;
    use crate::echo_operation::reader_predicate::{
        disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
    };

    /// Which production reader a vector goes through.
    enum Reader {
        Outcome,
        Attempt,
        AdmissionRefusal,
    }

    fn read(reader: &Reader, bytes: &[u8]) -> Result<(), RecordError> {
        match reader {
            Reader::Outcome => decode_outcome_record(bytes).map(drop),
            Reader::Attempt => AttemptRecordV1::decode(bytes).map(drop),
            Reader::AdmissionRefusal => decode_admission_refusal_record(bytes).map(drop),
        }
    }

    fn fixed_body(cause: &[u8]) -> Vec<u8> {
        let mut body = cause.to_vec();
        body.extend_from_slice(&fe());
        body
    }

    fn conflict_body() -> Vec<u8> {
        let mut conflict = Vec::new();
        for seed in 0..3 {
            conflict.extend_from_slice(&h(seed));
        }
        for value in [1_u64, 2, 3] {
            conflict.extend_from_slice(&u64le(value));
        }
        for seed in 3..11 {
            conflict.extend_from_slice(&h(seed));
        }
        conflict.extend_from_slice(&u32le(1));
        conflict.extend_from_slice(&u32le(0));
        conflict
    }

    fn violation(class_and_detail: &[u8]) -> Vec<u8> {
        let mut body = INVOCATION.to_vec();
        body.extend_from_slice(class_and_detail);
        terminal(9, &body)
    }

    fn adapter_breach(maximum: u64, delivered: u64) -> Vec<u8> {
        let mut detail = vec![0x02];
        detail.extend_from_slice(&u64le(1));
        detail.extend_from_slice(&u64le(maximum));
        detail.extend_from_slice(&h(0x01));
        detail.extend_from_slice(&h(0x02));
        detail.extend_from_slice(&u64le(delivered));
        detail.extend_from_slice(&h(0xbb));
        violation(&detail)
    }

    fn class4(cause: &[u8]) -> Vec<u8> {
        let mut detail = vec![0x04];
        detail.extend_from_slice(cause);
        detail.extend_from_slice(&fe());
        violation(&detail)
    }

    /// One rejection vector per predicate the production reader enforces,
    /// each produced under that predicate's false condition alone.
    fn reader_vectors() -> Vec<(Pred, Reader, Vec<u8>)> {
        let alone = |arm: Vec<u8>| attempt(&[member(0x01, arm)]);
        let beside_violator =
            |arm: Vec<u8>| attempt(&[member(0x01, arm), member(0xf0, violation_f5(11, 10))]);
        vec![
            // A language-class cause under tag 2.
            (
                Pred::V1,
                Reader::Outcome,
                outer(2, &fixed_body(&[0x04]), &attempt_coordinate(1, 0)),
            ),
            // A footprint conflict under an Attempt coordinate.
            (
                Pred::V3,
                Reader::Outcome,
                outer(3, &conflict_body(), &attempt_coordinate(1, 0)),
            ),
            // An adapter breach that delivers no more than its maximum.
            (Pred::V9, Reader::Attempt, alone(adapter_breach(5, 5))),
            // Class 4 with the language-class `Projection` sub-code 3.
            (Pred::V11, Reader::Attempt, alone(class4(&[0x06, 0x03]))),
            // F5 with charge equal to bound.
            (Pred::V12, Reader::Attempt, alone(violation_f5(10, 10))),
            // Code 1 with identity flag 1.
            (
                Pred::V15,
                Reader::AdmissionRefusal,
                tag10(&[0x01], b"", 0x01),
            ),
            // Code 14 with reason 7.
            (
                Pred::V16,
                Reader::AdmissionRefusal,
                tag10(&[0x0e, 0x07], b"", 0x01),
            ),
            // A 1025-byte detail.
            (
                Pred::V18,
                Reader::AdmissionRefusal,
                tag10(&[0x02], &[b'a'; 1025], 0x01),
            ),
            // An aperture stop in a record that does not abort.
            (Pred::V19, Reader::Attempt, alone(vec![0x00, 0x03])),
            // A language-class result (tag 4) beside a violator.
            (
                Pred::V21,
                Reader::Attempt,
                beside_violator(terminal(4, &fixed_body(&[0x0a, 0x07]))),
            ),
        ]
    }

    /// The mutation gate at the production reader: each vector is refused
    /// for its own predicate, and accepted with only that check removed.
    #[test]
    fn each_reader_predicate_is_proved_by_a_mutation() {
        let mut predicates: Vec<Pred> = reader_vectors().into_iter().map(|(p, _, _)| p).collect();
        predicates.dedup();
        for predicate in predicates {
            prove_reader_predicate(predicate);
        }
    }

    /// Proves `predicate` by a mutation on its reader vectors; a predicate
    /// with no reader vector fails.
    fn prove_reader_predicate(predicate: Pred) {
        let mut proved = false;
        for (_, reader, bytes) in reader_vectors()
            .into_iter()
            .filter(|(of, _, _)| *of == predicate)
        {
            proved = true;
            let error = read(&reader, &bytes).expect_err("the false condition is refused");
            assert!(
                error.0.starts_with(predicate.label()),
                "{predicate:?} refuses its vector, got {:?}",
                error.0
            );
            let _off = disable_reader_predicate_for_test(predicate);
            assert_eq!(
                read(&reader, &bytes),
                Ok(()),
                "{predicate:?} is the only check that refuses its vector"
            );
        }
        assert!(proved, "{predicate:?} has a reader vector");
    }

    /// V18's UTF-8 half: an invalid detail is refused, and accepted with the
    /// check removed.
    #[test]
    fn v18_utf8_is_proved_by_a_mutation() {
        let bytes = tag10(&[0x02], &[0xff], 0x01);
        let error = decode_admission_refusal_record(&bytes).expect_err("not UTF-8");
        assert!(error.0.starts_with("V18:"), "{error:?}");
        let _off = disable_reader_predicate_for_test(Pred::V18);
        assert!(decode_admission_refusal_record(&bytes).is_ok());
    }

    /// V2 at `validate_fixed_arm`, the narrowest boundary where it fails
    /// alone: at the host, the unit replay of flyingrobots/echo#1289 also
    /// refuses a `BasisChanged` whose basis holds. A compare-and-set
    /// recorded as tag 2 code 2 at the parent its basis names is refused for
    /// V2, and accepted with only that check removed.
    #[test]
    fn basis_refusal_predicate_is_proved_by_a_mutation() {
        use crate::echo_operation::fixed_characterization_tests as fixture;
        let installed = fixture::compare_and_set_installation();
        let target = fixture::node("v2-target");
        let state = fixture::state_with(&[target]);
        let invocation = fixture::compare_and_set_invocation(
            &installed,
            &state,
            target,
            b"before",
            b"after",
            fixture::package_budget(),
        );
        let bytes = invocation.to_canonical_bytes().expect("encodes");
        let admitted = admit_invocation_v1(
            Some(&installed),
            fixture::policy(&installed),
            &bytes,
            invocation.evaluation_basis,
            &state,
            EchoOperationEvaluationAuthorityV1::new(),
            None,
        )
        .expect("the fixture admits");
        let recorded = EchoOperationObstructionV1 {
            kind: EchoOperationObstructionKindV1::BasisChanged,
            cause: ObstructionCauseV1::NONE,
            package_id: admitted.invocation.package_id,
            installed_operation_id: admitted.installed_operation_id,
            invocation_admission: Box::new(EchoOperationObstructionAdmissionEvidenceV1 {
                policy_id: admitted.admission_policy_id,
                maximum_budget: admitted.admission_policy.maximum_delegated_budget,
                admission_id: admitted.admission_id,
            }),
            invocation_id: admitted.invocation_id,
            evaluation_basis_id: invocation.evaluation_basis.identity(),
            decision_coordinate: None,
        };
        let grants = std::collections::BTreeMap::new();
        let check = || {
            validate_fixed_arm(
                &recorded,
                &installed,
                &bytes,
                invocation.evaluation_basis,
                &state,
                crate::POLICY_ID_NO_POLICY_V0,
                RecordedBoundedReadGrantsV1 {
                    grants: &grants,
                    attempt_position: 0,
                    worldline: invocation.evaluation_basis.writer_head().worldline_id,
                },
                false,
            )
        };
        let error = check().expect_err("the basis holds at its parent");
        assert!(error.0.starts_with(Pred::V2.label()), "{error:?}");
        let _off = disable_reader_predicate_for_test(Pred::V2);
        assert_eq!(check(), Ok(()), "V2 is the only check that refuses it");
    }

    /// How a predicate of Table 70 is proved by a mutation.
    enum Proof {
        /// Runs the predicate's vectors: each is refused for the predicate,
        /// and accepted with only its check removed.
        Run(fn(Pred)),
        /// The vectors need runtime features this build lacks.
        #[cfg_attr(
            feature = "trusted_runtime",
            allow(dead_code, reason = "every host proof runs with the runtime")
        )]
        NeedsFeature(&'static str),
        /// The task that owns the check.
        Owner(&'static str),
    }

    /// A proof that needs the trusted runtime host.
    #[cfg(feature = "trusted_runtime")]
    fn host(proof: fn(Pred)) -> Proof {
        Proof::Run(proof)
    }
    #[cfg(not(feature = "trusted_runtime"))]
    fn host(_proof: fn(Pred)) -> Proof {
        Proof::NeedsFeature("trusted_runtime")
    }

    /// V1 at `validate_fixed_arm`, recovery's class check of a fixed arm:
    /// an obstruction of the invariant class (code 12) recorded as a fixed
    /// arm is refused for V1, and accepted with only that check removed.
    #[test]
    fn fixed_arm_class_predicate_is_proved_by_a_mutation() {
        use crate::echo_operation::fixed_characterization_tests as fixture;
        let installed = fixture::compare_and_set_installation();
        let target = fixture::node("v1-target");
        let state = fixture::state_with(&[target]);
        let invocation = fixture::compare_and_set_invocation(
            &installed,
            &state,
            target,
            b"before",
            b"after",
            fixture::package_budget(),
        );
        let bytes = invocation.to_canonical_bytes().expect("encodes");
        let admitted = admit_invocation_v1(
            Some(&installed),
            fixture::policy(&installed),
            &bytes,
            invocation.evaluation_basis,
            &state,
            EchoOperationEvaluationAuthorityV1::new(),
            None,
        )
        .expect("the fixture admits");
        let recorded = EchoOperationObstructionV1 {
            kind: obstruction_kind_from_code(12).expect("code 12 is a kind"),
            cause: ObstructionCauseV1::NONE,
            package_id: admitted.invocation.package_id,
            installed_operation_id: admitted.installed_operation_id,
            invocation_admission: Box::new(EchoOperationObstructionAdmissionEvidenceV1 {
                policy_id: admitted.admission_policy_id,
                maximum_budget: admitted.admission_policy.maximum_delegated_budget,
                admission_id: admitted.admission_id,
            }),
            invocation_id: admitted.invocation_id,
            evaluation_basis_id: invocation.evaluation_basis.identity(),
            decision_coordinate: None,
        };
        let grants = std::collections::BTreeMap::new();
        let check = || {
            validate_fixed_arm(
                &recorded,
                &installed,
                &bytes,
                invocation.evaluation_basis,
                &state,
                crate::POLICY_ID_NO_POLICY_V0,
                RecordedBoundedReadGrantsV1 {
                    grants: &grants,
                    attempt_position: 0,
                    worldline: invocation.evaluation_basis.writer_head().worldline_id,
                },
                false,
            )
        };
        let error = check().expect_err("an invariant cause is not a fixed arm's class");
        assert!(error.0.starts_with(Pred::V1.label()), "{error:?}");
        let _off = disable_reader_predicate_for_test(Pred::V1);
        assert_eq!(check(), Ok(()), "V1 is the only check that refuses it");
    }

    /// A cause outside its code's range is V16 only for code 14 (an
    /// operational reason); for codes 3, 6, 9 and 10 it is a grammar error,
    /// which no predicate switch accepts.
    #[test]
    fn only_code_14_causes_are_v16() {
        let bytes = tag10(&[0x03, 0x07], b"", 0x01);
        let error = decode_admission_refusal_record(&bytes).expect_err("cause 7 of code 3");
        assert_eq!(error.0, "an admission cause outside its code's range");
        let _off = disable_reader_predicate_for_test(Pred::V16);
        assert!(decode_admission_refusal_record(&bytes).is_err());
    }

    /// Unknown and unpaired cause bytes are grammar errors, not V1 or V11:
    /// no predicate switch accepts them.
    #[test]
    fn unpaired_causes_are_grammar_errors() {
        let error = read(
            &Reader::Outcome,
            &outer(2, &fixed_body(&[0x0a, 0x05]), &attempt_coordinate(1, 0)),
        )
        .expect_err("code 10 with cause 5 has no class");
        assert_eq!(error.0, "an obstruction code and cause no writer pairs");
        let v1_off = disable_reader_predicate_for_test(Pred::V1);
        assert!(read(
            &Reader::Outcome,
            &outer(2, &fixed_body(&[0x0a, 0x05]), &attempt_coordinate(1, 0)),
        )
        .is_err());
        drop(v1_off);
        // An unknown class 4 sub-code (a Projection cause with sub-code 9).
        let unknown = attempt(&[member(0x01, class4(&[0x06, 0x09]))]);
        let error = AttemptRecordV1::decode(&unknown).expect_err("no cause has sub-code 9");
        assert_eq!(error.0, "tag 9 class 4 carries an unknown cause byte");
        let _v11 = disable_reader_predicate_for_test(Pred::V11);
        assert!(AttemptRecordV1::decode(&unknown).is_err());
    }

    /// Where each predicate of Table 70 is proved, in table order.
    fn gate() -> [(Pred, Proof); 21] {
        use crate::echo_operation::{bounded_read_tick_tests, violation_record_tests};
        #[cfg(feature = "trusted_runtime")]
        use crate::trusted_runtime_host::tests as host_tests;
        [
            (
                Pred::V1,
                Proof::Run(|predicate| {
                    prove_reader_predicate(predicate);
                    fixed_arm_class_predicate_is_proved_by_a_mutation();
                }),
            ),
            (
                Pred::V2,
                Proof::Run(|_| basis_refusal_predicate_is_proved_by_a_mutation()),
            ),
            // The Commit coordinate at the reader; the blocker order,
            // footprint and receipt agreement at their helpers. The host
            // test of the outcome validator is in
            // `executable_operation_pipeline_tests`.
            (Pred::V3, {
                #[cfg(feature = "trusted_runtime")]
                {
                    host(|predicate| {
                        prove_reader_predicate(predicate);
                        host_tests::conflict_blocker_predicate_is_proved_by_a_mutation();
                    })
                }
                // Without the host, only the reader's part runs.
                #[cfg(not(feature = "trusted_runtime"))]
                {
                    Proof::Run(prove_reader_predicate)
                }
            }),
            (
                Pred::V4,
                Proof::Run(|_| {
                    bounded_read_tick_tests::stale_refusal_predicate_is_proved_by_a_mutation();
                }),
            ),
            (
                Pred::V5,
                Proof::Run(|_| {
                    violation_record_tests::aperture_membership_predicate_is_proved_by_a_mutation();
                }),
            ),
            (
                Pred::V6,
                Proof::Run(|_| {
                    violation_record_tests::aperture_stop_predicates_are_proved_by_mutations();
                }),
            ),
            (
                Pred::V7,
                Proof::Run(|_| {
                    violation_record_tests::aperture_stop_predicates_are_proved_by_mutations();
                }),
            ),
            (
                Pred::V8,
                Proof::Run(violation_record_tests::prove_retained_data_predicate),
            ),
            (Pred::V9, Proof::Run(prove_reader_predicate)),
            (
                Pred::V10,
                Proof::Run(violation_record_tests::prove_retained_data_predicate),
            ),
            (Pred::V11, Proof::Run(prove_reader_predicate)),
            (Pred::V12, Proof::Run(prove_reader_predicate)),
            (
                Pred::V13,
                Proof::Run(violation_record_tests::prove_retained_data_predicate),
            ),
            (
                Pred::V14,
                Proof::Run(violation_record_tests::prove_retained_data_predicate),
            ),
            (Pred::V15, Proof::Run(prove_reader_predicate)),
            (Pred::V16, Proof::Run(prove_reader_predicate)),
            // No recovery validator of tag 10 exists yet.
            (Pred::V17, Proof::Owner("flyingrobots/echo#1371")),
            (
                Pred::V18,
                Proof::Run(|predicate| {
                    prove_reader_predicate(predicate);
                    v18_utf8_is_proved_by_a_mutation();
                }),
            ),
            (Pred::V19, Proof::Run(prove_reader_predicate)),
            (Pred::V20, {
                #[cfg(feature = "trusted_runtime")]
                {
                    host(|_| host_tests::key_deferral_predicate_is_proved_by_a_mutation())
                }
                #[cfg(not(feature = "trusted_runtime"))]
                {
                    host(|_| {})
                }
            }),
            (Pred::V21, Proof::Run(prove_reader_predicate)),
        ]
    }

    /// The gate's inventory: every predicate of Table 70 is listed once, in
    /// table order; each one proved here has a check the switch can remove
    /// in the production sources, and its vectors run here, so a predicate
    /// whose vectors are missing fails this test.
    #[test]
    fn every_predicate_is_gated() {
        let sources = [
            include_str!("action_record.rs"),
            include_str!("violation_record.rs"),
            include_str!("../trusted_runtime_host.rs"),
        ];
        let gate = gate();
        assert_eq!(
            gate.iter()
                .map(|(predicate, _)| *predicate)
                .collect::<Vec<_>>(),
            Pred::ALL
        );
        for (predicate, proof) in gate {
            match proof {
                Proof::Owner(owner) => {
                    assert!(owner.starts_with("flyingrobots/echo#"), "{predicate:?}");
                }
                Proof::NeedsFeature(feature) => {
                    assert_eq!(feature, "trusted_runtime", "{predicate:?}");
                }
                Proof::Run(run) => {
                    let name = format!("{predicate:?}");
                    let guarded = sources.iter().any(|source| {
                        source.contains(&format!("enforced(Pred::{name})"))
                            || source.contains(&format!("ReaderPredicateV1::{name},"))
                    });
                    assert!(guarded, "{predicate:?} has a removable check");
                    run(predicate);
                }
            }
        }
    }

    /// The switch is scoped: dropping the guard restores the check, also
    /// after a panic.
    #[test]
    fn the_switch_restores_the_predicate() {
        let bytes = attempt(&[member(0x01, violation_f5(10, 10))]);
        let caught = std::panic::catch_unwind(|| {
            let _off = disable_reader_predicate_for_test(Pred::V12);
            panic!("unwinds with the predicate off");
        });
        assert!(caught.is_err());
        assert!(AttemptRecordV1::decode(&bytes).is_err());
    }

    /// A nested disable is refused before it touches the switch, so a
    /// caught panic from it leaves the outer guard in charge, and the
    /// predicate is back on once the outer guard drops.
    #[test]
    fn a_refused_nested_disable_leaves_the_switch_intact() {
        let bytes = attempt(&[member(0x01, violation_f5(10, 10))]);
        {
            let _outer = disable_reader_predicate_for_test(Pred::V12);
            let nested = std::panic::catch_unwind(|| {
                let _inner = disable_reader_predicate_for_test(Pred::V9);
            });
            assert!(nested.is_err(), "a second predicate is refused");
            let breach = attempt(&[member(0x01, adapter_breach(5, 5))]);
            assert!(
                AttemptRecordV1::decode(&breach).is_err(),
                "the refused nested disable switched nothing off"
            );
            assert_eq!(AttemptRecordV1::decode(&bytes).map(drop), Ok(()));
        }
        assert!(AttemptRecordV1::decode(&bytes).is_err());
    }
}
