// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The observation encoder against the Ambyte specification's typed-atom
//! vectors (Appendix A.1, Table 15), imported verbatim as a fixture.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::*;
use proptest::prelude::*;

/// Table 15, copied from the specification (provenance in the file header).
const VECTORS: &str =
    include_str!("../../tests/fixtures/ambyte-typed-atom-vectors/appendix-a1-vectors.txt");

struct Vector {
    name: String,
    length: usize,
    digest: [u8; 32],
    bytes: Vec<u8>,
}

fn vectors() -> Vec<Vector> {
    VECTORS
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [name, length, digest, bytes] = fields[..] else {
                panic!("a vector line has four fields: {line}");
            };
            Vector {
                name: name.to_owned(),
                length: length.parse().unwrap(),
                digest: hex::decode(digest).unwrap().try_into().unwrap(),
                bytes: hex::decode(bytes).unwrap(),
            }
        })
        .collect()
}

fn vector(name: &str) -> Vector {
    vectors()
        .into_iter()
        .find(|vector| vector.name == name)
        .unwrap_or_else(|| panic!("the fixture lists {name}"))
}

/// Table 15's address `a` = (`01`^32, `02`^32, `03`^32).
fn address_a() -> AmbyteTypedAddress {
    AmbyteTypedAddress::new([0x01; 32], [0x02; 32], [0x03; 32])
}

/// Table 15's address `a'` = (`01`^32, `09`^32, `03`^32).
fn address_gone() -> AmbyteTypedAddress {
    AmbyteTypedAddress::new([0x01; 32], [0x09; 32], [0x03; 32])
}

/// The read of the retained program's shape is at site 1 (Table 15).
const READ_SITE: u64 = 1;

/// The five observations of Table 15, built from their descriptions in the
/// table's Observation column, never from an evaluator.
fn table_15(name: &str) -> AmbyteObservationV1 {
    let read_failure = |code| {
        AmbyteOutcome::Failure(AmbyteFailureOccurrence::new(
            AmbyteInstanceIdentity::top_level(READ_SITE),
            code,
        ))
    };
    match name {
        // T1: value Bytes `alpha`; read atom(a); C = (5 + 5) + 2 + 1 = 13.
        "T1" => AmbyteObservationV1::new(
            AmbyteOutcome::Value(AmbyteValue::Bytes(b"alpha".to_vec())),
            [AmbyteReadDependency::Atom(address_a())],
            13,
        ),
        // T2: value Bytes, empty; read atom(a); C = 5 + 2 + 1 = 8.
        "T2" => AmbyteObservationV1::new(
            AmbyteOutcome::Value(AmbyteValue::Bytes(Vec::new())),
            [AmbyteReadDependency::Atom(address_a())],
            8,
        ),
        // T3: failure ((), 1, ()) missing; read atom_absent(a'); C = 5.
        "T3" => AmbyteObservationV1::new(
            read_failure(AmbyteFailureCode::Missing),
            [AmbyteReadDependency::AtomAbsent(address_gone())],
            5,
        ),
        // T4: failure ((), 1, ()) wrong_type; read atom(a); C = 5.
        "T4" => AmbyteObservationV1::new(
            read_failure(AmbyteFailureCode::WrongType),
            [AmbyteReadDependency::Atom(address_a())],
            5,
        ),
        // T5: failure ((), 1, ()) too_large; read atom(a); C = 5.
        "T5" => AmbyteObservationV1::new(
            read_failure(AmbyteFailureCode::TooLarge),
            [AmbyteReadDependency::Atom(address_a())],
            5,
        ),
        other => panic!("Table 15 has no vector {other}"),
    }
}

/// flyingrobots/echo#1054, first test: the encoder reproduces every
/// typed-atom vector of the specification byte for byte, with its length
/// and SHA-256 digest.
#[test]
fn ambyte_observation_encodes_the_appendix_vectors() {
    let vectors = vectors();
    let names: Vec<&str> = vectors.iter().map(|vector| vector.name.as_str()).collect();
    assert_eq!(
        names,
        ["T1", "T2", "T3", "T4", "T5"],
        "the fixture is Table 15"
    );
    for vector in &vectors {
        let observation = table_15(&vector.name);
        let encoded = observation.encode();
        assert_eq!(
            hex::encode(&encoded),
            hex::encode(&vector.bytes),
            "{} bytes",
            vector.name
        );
        assert_eq!(encoded.len(), vector.length, "{} length", vector.name);
        assert_eq!(
            hex::encode(observation.digest()),
            hex::encode(vector.digest),
            "{} digest",
            vector.name
        );
    }
}

/// Flipping the low bit of any byte of an encoded vector changes the digest,
/// so no byte of outcome, proposal, reads or charge is outside it.
#[test]
fn every_encoded_byte_is_bound_by_the_digest() {
    for vector in vectors() {
        let observation = table_15(&vector.name);
        let bytes = observation.encode();
        let digest = observation.digest();
        for index in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[index] ^= 0x01;
            assert_ne!(
                sha256(&changed),
                digest,
                "{} byte {index} is not bound",
                vector.name
            );
        }
    }
}

/// Acceptance: changing the charge by one changes the digest.
#[test]
fn charge_plus_one_changes_the_digest() {
    for name in ["T1", "T2", "T3", "T4", "T5"] {
        let observation = table_15(name);
        let charged_one_more = AmbyteObservationV1::new(
            observation.outcome().clone(),
            observation.reads().iter().copied(),
            observation.charge() + 1,
        );
        assert_ne!(charged_one_more.digest(), observation.digest(), "{name}");
    }
}

/// Section 4.1 makes the reads a set: two reads of one address are one
/// dependency.
#[test]
fn two_reads_of_one_address_are_one_dependency() {
    let twice = AmbyteObservationV1::new(
        AmbyteOutcome::Value(AmbyteValue::Bytes(b"alpha".to_vec())),
        [
            AmbyteReadDependency::Atom(address_a()),
            AmbyteReadDependency::Atom(address_a()),
        ],
        13,
    );
    assert_eq!(twice.reads(), [AmbyteReadDependency::Atom(address_a())]);
    assert_eq!(twice.encode(), vector("T1").bytes);
}

/// Table 14: reads order by kind (`atom` before `atom_absent`), then by
/// address as unsigned bytes: warp, node, type.
#[test]
fn reads_are_sorted_by_kind_then_address() {
    let low = AmbyteTypedAddress::new([0x01; 32], [0x02; 32], [0xff; 32]);
    let high = AmbyteTypedAddress::new([0x01; 32], [0x03; 32], [0x00; 32]);
    let observation = AmbyteObservationV1::new(
        AmbyteOutcome::Value(AmbyteValue::Bytes(Vec::new())),
        [
            AmbyteReadDependency::AtomAbsent(low),
            AmbyteReadDependency::Atom(high),
            AmbyteReadDependency::Atom(low),
        ],
        0,
    );
    assert_eq!(
        observation.reads(),
        [
            AmbyteReadDependency::Atom(low),
            AmbyteReadDependency::Atom(high),
            AmbyteReadDependency::AtomAbsent(low),
        ]
    );
}

/// A failed guard is the occurrence code `01` (`require`) of Table 12, at
/// the guard's site.
#[test]
fn a_failed_guard_encodes_the_require_code() {
    let guard = AmbyteObservationV1::new(
        AmbyteOutcome::Failure(AmbyteFailureOccurrence::new(
            AmbyteInstanceIdentity::top_level(3),
            AmbyteFailureCode::Require,
        )),
        [AmbyteReadDependency::Atom(address_a())],
        13,
    );
    // T4 with code 04 replaced by 01 and site 1 by 3, charge 5 by 13
    // (Table 12: `01` require; identity seq() || u64(3) || seq()).
    let mut expected = vector("T4").bytes;
    let site = 9 + 1 + 8 + 8 + 7;
    assert_eq!(expected[site], 0x01, "T4's site byte");
    expected[site] = 0x03;
    let code = 9 + 1 + 8 + 24;
    assert_eq!(expected[code], 0x04, "T4's code byte");
    expected[code] = 0x01;
    let last = expected.len() - 1;
    assert_eq!(expected[last], 0x05, "T4's charge byte");
    expected[last] = 0x0d;
    assert_eq!(hex::encode(guard.encode()), hex::encode(expected));
}

fn arbitrary_address() -> impl Strategy<Value = AmbyteTypedAddress> {
    (0_u8..3, 0_u8..3, 0_u8..3)
        .prop_map(|(w, n, t)| AmbyteTypedAddress::new([w; 32], [n; 32], [t; 32]))
}

fn arbitrary_observation() -> impl Strategy<Value = AmbyteObservationV1> {
    let code = prop_oneof![
        Just(AmbyteFailureCode::Require),
        Just(AmbyteFailureCode::Missing),
        Just(AmbyteFailureCode::WrongType),
        Just(AmbyteFailureCode::TooLarge),
    ];
    let outcome = prop_oneof![
        proptest::collection::vec(any::<u8>(), 0..4)
            .prop_map(|bytes| AmbyteOutcome::Value(AmbyteValue::Bytes(bytes))),
        (1_u64..4, code).prop_map(|(site, code)| AmbyteOutcome::Failure(
            AmbyteFailureOccurrence::new(AmbyteInstanceIdentity::top_level(site), code)
        )),
    ];
    let read = prop_oneof![
        arbitrary_address().prop_map(AmbyteReadDependency::Atom),
        arbitrary_address().prop_map(AmbyteReadDependency::AtomAbsent),
    ];
    (outcome, proptest::collection::vec(read, 0..3), 0_u64..20)
        .prop_map(|(outcome, reads, charge)| AmbyteObservationV1::new(outcome, reads, charge))
}

proptest! {
    /// The encoding is injective over small observations: two observations
    /// encode equally exactly when they are equal.
    #[test]
    fn encoding_is_injective(left in arbitrary_observation(), right in arbitrary_observation()) {
        prop_assert_eq!(left.encode() == right.encode(), left == right);
    }
}

/// Acceptance: Echo's encoder is independent of the reference oracle, so the
/// crate takes no dependency on it; equality of the two encodings would
/// otherwise prove nothing.
#[test]
fn warp_core_takes_no_dependency_on_the_oracle() {
    let manifest = include_str!("../../Cargo.toml");
    assert!(!manifest.contains("ambyte-oracle"));
    assert!(!manifest.contains("ambyte_oracle"));
}

/// Table 14's order at the byte level: warp first, then node, then type.
/// Warp and node here imply opposite orders, and two addresses differ only
/// in type; each is a distinct dependency.
#[test]
fn reads_order_by_warp_then_node_then_type() {
    // Lower warp, higher node: first, because warp decides.
    let low_warp = AmbyteTypedAddress::new([0x01; 32], [0xff; 32], [0x00; 32]);
    let high_warp = AmbyteTypedAddress::new([0x02; 32], [0x00; 32], [0x00; 32]);
    // Same warp and node, distinct types.
    let type_low = AmbyteTypedAddress::new([0x03; 32], [0x03; 32], [0x01; 32]);
    let type_high = AmbyteTypedAddress::new([0x03; 32], [0x03; 32], [0x02; 32]);
    let observation = AmbyteObservationV1::new(
        AmbyteOutcome::Value(AmbyteValue::Bytes(Vec::new())),
        [
            AmbyteReadDependency::Atom(type_high),
            AmbyteReadDependency::Atom(high_warp),
            AmbyteReadDependency::Atom(type_low),
            AmbyteReadDependency::Atom(low_warp),
        ],
        0,
    );
    let order = [low_warp, high_warp, type_low, type_high];
    assert_eq!(
        observation.reads(),
        order.map(AmbyteReadDependency::Atom),
        "warp, then node, then type"
    );
    // The encoded reads: seq count 4, then `02` and the 96 address bytes each.
    let bytes = observation.encode();
    let reads_at = 9 + 1 + 1 + 8 + 8;
    assert_eq!(bytes[reads_at..reads_at + 8], 4_u64.to_be_bytes());
    for (index, address) in order.iter().enumerate() {
        let at = reads_at + 8 + index * 97;
        assert_eq!(bytes[at], 0x02);
        assert_eq!(bytes[at + 1..at + 33], address.warp());
        assert_eq!(bytes[at + 33..at + 65], address.node());
        assert_eq!(bytes[at + 65..at + 97], address.atom_type());
    }
}
