// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The provider verifier checks the typing certificate (ruling C020) with the
//! shared judgment in `echo-edict-pure`, the one the lowerer records it with
//! (T5), and refuses a wrong one with the runtime's reason (T2).
//!
//! Oracle: the lowerer's own certificate for each accepted program is
//! accepted; the same certificate changed in one entry is refused as
//! `effect-program.typing-certificate`, and so is a package without one, as
//! admission refuses it since the cut-over (flyingrobots/echo#1241).
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_provider_lowerer::effect_publication::typing_certificate;
use echo_edict_provider_verifier::effect_package::{verify_effect_package, EffectPackageRefusal};

const REFUSAL: &str = "effect-program.typing-certificate";

/// Accepted retained programs with proofs and loop rounds to certify.
const ACCEPTED: &[(&str, &str)] = &[
    (
        "slice-proven",
        include_str!("../../echo-edict-provider-lowerer/tests/fixtures/effect-programs/slice-proven.hex"),
    ),
    (
        "structured-loop-control",
        include_str!(
            "../../echo-edict-provider-lowerer/tests/fixtures/effect-programs/structured-loop-control.hex"
        ),
    ),
    (
        "read-and-return-control",
        include_str!(
            "../../echo-edict-provider-lowerer/tests/fixtures/effect-programs/read-and-return-control.hex"
        ),
    ),
];

fn field<'a>(value: &'a V, key: &str) -> Option<&'a V> {
    let V::Map(fields) = value else { panic!("map") };
    fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .map(|(_, v)| v)
}

fn embedded(value: &V, key: &str) -> Vec<u8> {
    let Some(V::Bytes(bytes)) = field(value, key) else {
        panic!("bytes {key}")
    };
    bytes.clone()
}

/// The package with its program's certificate set to `certificate`, or
/// removed when it is `None`.
fn with_certificate(package: &[u8], certificate: Option<&[u8]>) -> Vec<u8> {
    let mut package = decode(package).expect("package");
    let mut program = decode(&embedded(&package, "program")).expect("program");
    let V::Map(fields) = &mut program else {
        panic!("map")
    };
    fields.retain(|(k, _)| k != &V::Text("typing_certificate".into()));
    if let Some(certificate) = certificate {
        fields.push((
            V::Text("typing_certificate".into()),
            V::Bytes(certificate.to_vec()),
        ));
    }
    let program = encode(&program).expect("program");
    let V::Map(fields) = &mut package else {
        panic!("map")
    };
    for (k, v) in fields.iter_mut() {
        if k == &V::Text("program".into()) {
            *v = V::Bytes(program.clone());
        }
    }
    encode(&package).expect("package")
}

/// The package and the lowerer's certificate for its program.
fn certified(hex: &str) -> (Vec<u8>, Vec<u8>) {
    let package = hex::decode(hex.trim()).expect("hex");
    let program =
        decode(&embedded(&decode(&package).expect("package"), "program")).expect("program");
    let certificate =
        typing_certificate(&embedded(&program, "compiled_program")).expect("lowerer certificate");
    (package, certificate)
}

/// Replaces the first value in `value` for which `change` returns a
/// replacement, in pre-order.
fn tamper(value: &mut V, change: &mut dyn FnMut(&V) -> Option<V>) -> bool {
    if let Some(replacement) = change(value) {
        *value = replacement;
        return true;
    }
    match value {
        V::Array(items) => items.iter_mut().any(|item| tamper(item, change)),
        V::Map(fields) => fields.iter_mut().any(|(_, item)| tamper(item, change)),
        _ => false,
    }
}

fn tampered(certificate: &[u8], key: &str, change: &mut dyn FnMut(&V) -> Option<V>) -> Vec<u8> {
    let mut value = decode(certificate).expect("certificate");
    let V::Map(fields) = &mut value else {
        panic!("map")
    };
    let (_, entry) = fields
        .iter_mut()
        .find(|(k, _)| k == &V::Text(key.into()))
        .expect(key);
    assert!(tamper(entry, change), "{key} changed");
    let bytes = encode(&value).expect("canonical");
    assert_ne!(bytes, certificate);
    bytes
}

fn refused_as_certificate(package: &[u8]) -> bool {
    matches!(
        verify_effect_package(package),
        Err(EffectPackageRefusal::UnsupportedProgram(refusal)) if refusal.reason().code() == REFUSAL
    )
}

#[test]
fn the_verifier_accepts_the_lowerers_certificate() {
    for (name, hex) in ACCEPTED {
        let (package, certificate) = certified(hex);
        assert_eq!(
            verify_effect_package(&with_certificate(&package, Some(&certificate))),
            Ok(()),
            "{name}"
        );
    }
}

/// The cut-over (flyingrobots/echo#1241): admission refuses a package
/// without a certificate as `effect-program.typing-certificate`, and so does
/// the verifier.
#[test]
fn a_package_without_a_certificate_is_refused_with_the_runtime_reason() {
    for (name, hex) in ACCEPTED {
        let (package, _) = certified(hex);
        assert!(
            matches!(
                verify_effect_package(&with_certificate(&package, None)),
                Err(EffectPackageRefusal::UnsupportedProgram(refusal))
                    if refusal.reason().code() == REFUSAL
            ),
            "{name}"
        );
    }
}

#[test]
fn the_verifier_refuses_a_tampered_certificate_with_the_runtime_reason() {
    let mut cases = 0_usize;
    for (name, hex) in ACCEPTED {
        let (package, certificate) = certified(hex);
        let mut variants = vec![
            // One wrong type index on a node.
            tampered(&certificate, "bodies", &mut |value| match value {
                // Layout v1 node: `[type, proofs, ceiling]` (c1e5a408).
                V::Array(node) if node.len() == 3 && matches!(node[0], V::Integer(_)) => {
                    let V::Integer(ty) = node[0] else { return None };
                    let mut node = node.clone();
                    node[0] = V::Integer(ty + 1);
                    Some(V::Array(node))
                }
                _ => None,
            }),
            // A changed type entry.
            tampered(&certificate, "types", &mut |value| match value {
                V::Integer(max) if *max > 0 => Some(V::Integer(max - 1)),
                _ => None,
            }),
            // Another schema.
            tampered(&certificate, "schema", &mut |_| {
                Some(V::Text("echo.typing-certificate/v0".into()))
            }),
            // Not canonical CBOR.
            vec![0xff],
        ];
        // Another program's certificate.
        for (other, other_hex) in ACCEPTED {
            if other != name {
                variants.push(certified(other_hex).1);
            }
        }
        for (index, variant) in variants.iter().enumerate() {
            assert!(
                refused_as_certificate(&with_certificate(&package, Some(variant))),
                "{name} variant {index}: {:?}",
                verify_effect_package(&with_certificate(&package, Some(variant)))
            );
            cases += 1;
        }
    }
    assert!(cases >= 12, "{cases} tampered certificates");
}

#[test]
fn a_certificate_that_is_not_bytes_is_an_invalid_envelope() {
    let (package, _) = certified(ACCEPTED[0].1);
    let mut package = decode(&package).expect("package");
    let mut program = decode(&embedded(&package, "program")).expect("program");
    let V::Map(fields) = &mut program else {
        panic!("map")
    };
    fields.retain(|(k, _)| k != &V::Text("typing_certificate".into()));
    fields.push((V::Text("typing_certificate".into()), V::Text("x".into())));
    let program = encode(&program).expect("program");
    let V::Map(fields) = &mut package else {
        panic!("map")
    };
    for (k, v) in fields.iter_mut() {
        if k == &V::Text("program".into()) {
            *v = V::Bytes(program.clone());
        }
    }
    assert_eq!(
        verify_effect_package(&encode(&package).expect("package")),
        Err(EffectPackageRefusal::InvalidEnvelope)
    );
}
