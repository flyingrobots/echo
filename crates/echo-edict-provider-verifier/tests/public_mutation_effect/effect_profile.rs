// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A Target IR intent carrying `effectBound` and `effectKeys` (ruling C022 rules 3
//! and 6): the package the lowerer writes for it is accepted by the package
//! judgment and by the full verification route, and a package whose
//! carriage disagrees with the intent is refused.

use super::{bound, field, lower, lowering_request, verification_request, verifier};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode,
    CanonicalValueV1 as Value,
};
use echo_edict_provider_lowerer::LoweringRequestV1;

fn mutate(value: &mut Value, key: &str, edit: impl FnOnce(&mut Value)) {
    let Value::Map(entries) = value else {
        panic!("map")
    };
    edit(
        &mut entries
            .iter_mut()
            .find(|(name, _)| name == &text(key))
            .expect("field")
            .1,
    );
}

fn accepted(request: verifier::VerificationRequestV1) -> bool {
    verifier::verify(request).is_ok_and(|response| {
        response.outputs.iter().any(|output| {
            field(&decode(&output.artifact.bytes).expect("report"), "outcome") == &text("accepted")
        })
    })
}

/// The lowerer's package for `source` and the verification request for it.
fn request(source: LoweringRequestV1) -> verifier::VerificationRequestV1 {
    let package = lower(source.clone())
        .expect("the lowerer publishes the carried intent")
        .outputs
        .remove(0)
        .artifact
        .bytes;
    verification_request(source, package)
}

fn change_package(request: &mut verifier::VerificationRequestV1, edit: impl FnOnce(&mut Value)) {
    let artifact = &mut request
        .semantic_inputs
        .last_mut()
        .expect("package input")
        .artifact;
    let mut package = decode(&artifact.artifact.bytes).expect("package");
    edit(&mut package);
    *artifact = super::transport(bound(
        "executable-operation-package.echo",
        super::PACKAGE_DOMAIN,
        encode(&package).expect("changed package"),
    ));
}
use echo_edict_provider_verifier::effect_package::verify_effect_package;

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn key_declaration() -> Vec<u8> {
    let template = Value::Map(vec![
        (text("mode"), Value::Integer(1)),
        (
            text("warp"),
            Value::Map(vec![(text("const"), Value::Bytes(vec![7; 32]))]),
        ),
    ]);
    encode(&Value::Map(vec![(
        text("keys"),
        Value::Array(vec![template]),
    )]))
    .expect("declaration")
}

fn effect_bound(units: i128) -> Value {
    Value::Map(vec![
        (text("tariff"), text("ambyte-tariff/3")),
        (text("form"), text("constant")),
        (text("units"), Value::Integer(units)),
    ])
}

/// The fixture with `carriage` added to its Target IR intent, where the
/// compiler's `effect-bound-v1` contract puts it.
fn with_carriage(carriage: &[(&str, Value)]) -> LoweringRequestV1 {
    let mut source = lowering_request();
    let target = &mut source.semantic_inputs[5].artifact;
    let mut ir = decode(&target.artifact.bytes).expect("target");
    mutate(&mut ir, "intents", |intents| {
        let Value::Map(entries) = intents else {
            panic!("intents")
        };
        let Value::Map(fields) = &mut entries[0].1 else {
            panic!("intent map")
        };
        for (key, value) in carriage {
            fields.push((text(key), value.clone()));
        }
    });
    *target = bound(
        &target.reference.coordinate,
        &target.artifact.domain,
        encode(&ir).expect("target bytes"),
    );
    source
}

/// `U` for the fixture, from Echo's shared calculation: the only bound the
/// lowerer carries (flyingrobots/echo#1296).
fn shared_units() -> i128 {
    let package = lower(lowering_request())
        .expect("the lowerer publishes the fixture")
        .outputs
        .remove(0)
        .artifact
        .bytes;
    let package = decode(&package).expect("package");
    let Value::Bytes(program) = field(&package, "program") else {
        panic!("program bytes")
    };
    let program = decode(program).expect("program");
    let Value::Bytes(compiled) = field(&program, "compiled_program") else {
        panic!("compiled program bytes")
    };
    let Value::Map(fields) = &program else {
        panic!("program map")
    };
    let graph_reads = fields
        .iter()
        .find(|(key, _)| key == &text("graph_reads"))
        .map(|(_, value)| value);
    echo_edict_provider_lowerer::effect_publication::effect_bound_units(compiled, graph_reads)
        .expect("the fixture is priced")
        .into()
}

fn carried() -> LoweringRequestV1 {
    with_carriage(&[
        ("effectBound", effect_bound(shared_units())),
        ("effectKeys", Value::Bytes(key_declaration())),
    ])
}

fn package_of(request: &verifier::VerificationRequestV1) -> Vec<u8> {
    request
        .semantic_inputs
        .last()
        .expect("package input")
        .artifact
        .artifact
        .bytes
        .clone()
}

#[test]
fn the_verifier_accepts_the_lowerers_effect_profile_package() {
    let verification = request(carried());
    let package = package_of(&verification);
    let program = decode(
        match field(&decode(&package).expect("package"), "program") {
            Value::Bytes(bytes) => bytes,
            _ => panic!("program bytes"),
        },
    )
    .expect("program");
    field(&program, "effect_profile");
    field(&program, "key_declaration");
    verify_effect_package(&package).expect("the package judgment accepts the carriage");
    assert!(
        accepted(verification),
        "the verification route accepts the lowerer's package"
    );
}

#[test]
fn a_carriage_that_differs_from_the_intent_is_refused() {
    // Control: the unchanged carried request is accepted.
    assert!(accepted(request(carried())));
    let mut verification = request(carried());
    change_package(&mut verification, |package| {
        mutate(package, "program", |program| {
            let Value::Bytes(encoded) = program else {
                panic!("program bytes")
            };
            let mut body = decode(encoded).expect("program");
            mutate(&mut body, "effect_profile", |profile| {
                mutate(profile, "bound", |bound| {
                    mutate(bound, "units", |units| *units = Value::Integer(4_097));
                });
            });
            *program = Value::Bytes(encode(&body).expect("changed program"));
        });
    });
    assert!(!accepted(verification));
}

#[test]
fn a_package_with_half_the_carriage_is_refused_by_the_judgment() {
    let verification = request(carried());
    let mut package = decode(&package_of(&verification)).expect("package");
    mutate(&mut package, "program", |program| {
        let Value::Bytes(encoded) = program else {
            panic!("program bytes")
        };
        let Value::Map(mut fields) = decode(encoded).expect("program") else {
            panic!("program map")
        };
        fields.retain(|(key, _)| key != &text("key_declaration"));
        *program = Value::Bytes(encode(&Value::Map(fields)).expect("changed program"));
    });
    assert!(verify_effect_package(&encode(&package).expect("package")).is_err());
}
