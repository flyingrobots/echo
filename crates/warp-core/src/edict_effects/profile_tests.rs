// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ruling C022 rule 3: the `effect_profile` layout and its refusals.

use super::*;
use echo_edict_canonical::encode_canonical_cbor_v1 as encode;

fn t(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn declaration() -> Vec<u8> {
    let key = Value::Map(vec![
        (t("mode"), Value::Integer(1)),
        (
            t("warp"),
            Value::Map(vec![(t("const"), Value::Bytes(vec![7; 32]))]),
        ),
    ]);
    encode(&Value::Map(vec![(t("keys"), Value::Array(vec![key]))])).unwrap()
}

fn profile(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(fields.into_iter().map(|(k, v)| (t(k), v)).collect())
}

fn bound(units: u64) -> Value {
    profile(vec![
        ("form", t("constant")),
        ("units", Value::Integer(units.into())),
    ])
}

fn valid(declaration: &[u8]) -> Value {
    let identity = EffectKeyDeclaration::from_canonical_bytes(declaration)
        .unwrap()
        .identity();
    profile(vec![
        ("profile", t(EFFECT_PROFILE_ID_V1)),
        ("tariff", t("ambyte-tariff/3")),
        ("bound", bound(1_234)),
        ("keys", Value::Bytes(identity.to_vec())),
    ])
}

fn replace(value: &Value, name: &str, new: Value) -> Value {
    let Value::Map(fields) = value else {
        unreachable!()
    };
    Value::Map(
        fields
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    if *k == t(name) {
                        new.clone()
                    } else {
                        v.clone()
                    },
                )
            })
            .collect(),
    )
}

#[test]
fn a_constant_profile_decodes_with_its_declaration() {
    let declaration = declaration();
    let decoded = EffectProfileV1::decode(&valid(&declaration), &declaration).unwrap();
    assert_eq!(decoded.bound(), EffectBoundV1::Constant { units: 1_234 });
    assert_eq!(decoded.tariff(), "ambyte-tariff/3");
}

#[test]
fn keys_that_are_not_the_declaration_identity_are_refused() {
    let declaration = declaration();
    let wrong = replace(&valid(&declaration), "keys", Value::Bytes(vec![0; 32]));
    assert_eq!(
        EffectProfileV1::decode(&wrong, &declaration),
        Err(EffectProgramRefusal::EffectProfile)
    );
}

#[test]
fn an_unknown_bound_form_is_refused() {
    let declaration = declaration();
    let affine = profile(vec![("form", t("affine")), ("units", Value::Integer(1))]);
    let value = replace(&valid(&declaration), "bound", affine);
    assert_eq!(
        EffectProfileV1::decode(&value, &declaration),
        Err(EffectProgramRefusal::EffectProfile)
    );
}

#[test]
fn an_unsupported_tariff_or_profile_is_refused() {
    let declaration = declaration();
    for (name, value) in [
        ("tariff", "ambyte-tariff/2"),
        ("profile", "ambyte.effect/v0"),
    ] {
        let changed = replace(&valid(&declaration), name, t(value));
        assert_eq!(
            EffectProfileV1::decode(&changed, &declaration),
            Err(EffectProgramRefusal::EffectProfile),
            "{name} = {value}"
        );
    }
}

#[test]
fn an_unknown_field_is_refused() {
    let declaration = declaration();
    let Value::Map(mut fields) = valid(&declaration) else {
        unreachable!()
    };
    fields.push((t("extra"), Value::Integer(0)));
    assert_eq!(
        EffectProfileV1::decode(&Value::Map(fields), &declaration),
        Err(EffectProgramRefusal::EffectProfile)
    );
}
