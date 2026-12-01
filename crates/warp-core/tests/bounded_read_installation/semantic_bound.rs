// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Installation rows of ruling C008 Table 56 (as amended by A1), through
//! public package admission, on the PROVISIONAL eleven-field package.
//!
//! `provisional-native-package.hex` is what Echo's native lowerer produces
//! from the captured request with the compiler `E` target IR (75f78f51). It
//! is not component-built and is not the retained fixture; it exists only on
//! the provisional branch. Each mutation recomputes every identity it touches
//! (the target IR identity in `semantic_closure`, the package pin), so no
//! identity refusal stands in for the bound check.

use super::{fixture_bytes, refusal, supported, unhex};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value,
};
use warp_core::{
    EchoOperationArtifactErrorKindV1 as K, EchoOperationSemanticBoundFieldV1 as Field,
    EchoOperationSemanticBoundUnavailableV1 as Reason,
};

const NATIVE_HEX: &str =
    include_str!("../fixtures/ambyte-node-atom-read/provisional-native-package.hex");

fn native() -> Vec<u8> {
    unhex(NATIVE_HEX)
}

fn entry<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    let Value::Map(entries) = value else {
        panic!("map")
    };
    &mut entries
        .iter_mut()
        .find(|(name, _)| name == &Value::Text(key.to_owned()))
        .expect("field")
        .1
}

fn set(value: &mut Value, key: &str, to: Option<Value>) {
    let Value::Map(entries) = value else {
        panic!("map")
    };
    entries.retain(|(name, _)| name != &Value::Text(key.to_owned()));
    if let Some(to) = to {
        entries.push((Value::Text(key.to_owned()), to));
    }
}

/// C008 Table 55.
fn bound(tariff: &str, units: i128) -> Value {
    Value::Map(vec![
        (
            Value::Text("tariff".to_owned()),
            Value::Text(tariff.to_owned()),
        ),
        (Value::Text("units".to_owned()), Value::Integer(units)),
    ])
}

fn with_package_bound(to: Option<Value>) -> Vec<u8> {
    let mut package = decode(&native()).expect("package");
    set(&mut package, "semantic_bound", to);
    encode(&package).expect("package bytes")
}

/// Changes the embedded intent's `semanticBound` and re-identifies the target
/// IR in `semantic_closure`.
fn with_embedded_bound(to: Option<Value>) -> Vec<u8> {
    let mut package = decode(&native()).expect("package");
    let Value::Bytes(program_bytes) = entry(&mut package, "program").clone() else {
        panic!("program")
    };
    let mut program = decode(&program_bytes).expect("program");
    let Value::Bytes(target_bytes) = entry(&mut program, "target_ir_artifact").clone() else {
        panic!("target")
    };
    let mut target = decode(&target_bytes).expect("target");
    let intents = entry(&mut target, "intents");
    set(entry(intents, "replaceRange"), "semanticBound", to);
    let identity = digest("edict.target-ir.artifact/v1", &target).expect("identity");
    *entry(&mut program, "target_ir_artifact") = Value::Bytes(encode(&target).expect("target"));
    *entry(&mut package, "program") = Value::Bytes(encode(&program).expect("program"));
    *entry(
        entry(&mut package, "semantic_closure"),
        "target_ir_identity",
    ) = Value::Bytes(identity.to_vec());
    encode(&package).expect("package bytes")
}

fn refused(bytes: Vec<u8>) -> K {
    let policy = supported(&bytes);
    refusal(bytes, &policy)
}

#[test]
fn eleven_field_package_installs_with_its_checked_bound() {
    let bytes = native();
    assert_eq!(
        bytes.len(),
        10_473 + 50 + 49,
        "C008: the 50- and 49-byte entries"
    );
    let policy = supported(&bytes);
    super::host()
        .admit_echo_operation_package(&policy, bytes)
        .expect("the eleven-field package installs");
}

/// C010 test-replacement rule 4: the ten-field package under its own
/// correct pin is `InvalidStructure`, not `PackageIdentityMismatch`.
#[test]
fn ten_field_package_is_refused_structurally() {
    assert_eq!(refused(fixture_bytes()), K::InvalidStructure);
}

#[test]
fn each_isolated_omission_or_malformed_field_is_invalid_structure() {
    assert_eq!(refused(with_package_bound(None)), K::InvalidStructure);
    assert_eq!(refused(with_embedded_bound(None)), K::InvalidStructure);
    for malformed in [
        bound("", 1_048_584),
        bound("ambyte-tariff/2", -1),
        Value::Null,
    ] {
        assert_eq!(
            refused(with_package_bound(Some(malformed.clone()))),
            K::InvalidStructure
        );
        assert_eq!(
            refused(with_embedded_bound(Some(malformed))),
            K::InvalidStructure
        );
    }
}

#[test]
fn unsupported_package_tariff_is_refused_at_installation() {
    assert_eq!(
        refused(with_package_bound(Some(bound(
            "ambyte-oracle-tariff/1",
            1_048_584
        )))),
        K::UnsupportedTariff {
            field: Field::Package
        }
    );
    assert_eq!(
        refused(with_embedded_bound(Some(bound(
            "ambyte-oracle-tariff/1",
            1_048_584
        )))),
        K::UnsupportedTariff {
            field: Field::Embedded
        }
    );
}

/// C008's owed witness: a correct top-level bound and a wrong embedded one,
/// through public admission with no verifier.
#[test]
fn embedded_bound_mismatch_is_refused_bypassing_verifier() {
    for units in [1_048_583, 1_048_585] {
        assert_eq!(
            refused(with_embedded_bound(Some(bound("ambyte-tariff/2", units)))),
            K::SemanticBoundMismatch {
                field: Field::Embedded
            }
        );
        assert_eq!(
            refused(with_package_bound(Some(bound("ambyte-tariff/2", units)))),
            K::SemanticBoundMismatch {
                field: Field::Package
            }
        );
    }
}

/// The stable codes of the three new variants (C008: each variant and
/// payload has its own code).
#[test]
fn new_artifact_error_variants_have_distinct_stable_codes() {
    let codes = [
        K::UnsupportedTariff {
            field: Field::Embedded,
        }
        .code(),
        K::UnsupportedTariff {
            field: Field::Package,
        }
        .code(),
        K::SemanticBoundUnavailable {
            reason: Reason::Overflow,
        }
        .code(),
        K::SemanticBoundUnavailable {
            reason: Reason::MissingPrice,
        }
        .code(),
        K::SemanticBoundUnavailable {
            reason: Reason::UnsupportedConstruct,
        }
        .code(),
        K::SemanticBoundMismatch {
            field: Field::Embedded,
        }
        .code(),
        K::SemanticBoundMismatch {
            field: Field::Package,
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<_> = codes.iter().collect();
    assert_eq!(unique.len(), codes.len());
}
