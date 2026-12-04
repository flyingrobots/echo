// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Effect-profile admission (ruling C018 rule 2; C022 rule 4; C019 rule 3):
//! `B` exactly with the profile, the tariff checks, `U <= B`, and key
//! selection from the input before evaluation.

use super::*;
use crate::edict_effects::EffectProfileV1;
use echo_edict_canonical::encode_canonical_cbor_v1 as encode;

const U: u64 = 1_000;

fn t(value: &str) -> CanonicalValueV1 {
    CanonicalValueV1::Text(value.to_owned())
}

fn obj(fields: Vec<(&str, CanonicalValueV1)>) -> CanonicalValueV1 {
    let mut fields: Vec<_> = fields.into_iter().map(|(k, v)| (t(k), v)).collect();
    // Canonical CBOR orders map keys by encoded length, then bytes.
    fields.sort_by_key(|(key, _)| encode(key).unwrap());
    CanonicalValueV1::Map(fields)
}

/// One write key whose node comes from the input field `target`.
fn declaration() -> Vec<u8> {
    let key = obj(vec![
        ("mode", CanonicalValueV1::Integer(1)),
        (
            "warp",
            obj(vec![("const", CanonicalValueV1::Bytes(vec![7; 32]))]),
        ),
        ("class", CanonicalValueV1::Integer(0)),
        (
            "local",
            obj(vec![("input", CanonicalValueV1::Array(vec![t("target")]))]),
        ),
    ]);
    encode(&obj(vec![("keys", CanonicalValueV1::Array(vec![key]))])).unwrap()
}

fn profile() -> EffectProfileV1 {
    let declaration = declaration();
    let identity = crate::edict_effects::EffectKeyDeclaration::from_canonical_bytes(&declaration)
        .unwrap()
        .identity();
    let value = obj(vec![
        ("profile", t("ambyte.effect/v1")),
        ("tariff", t("ambyte-tariff/3")),
        (
            "bound",
            obj(vec![
                ("form", t("constant")),
                ("units", CanonicalValueV1::Integer(i128::from(U))),
            ]),
        ),
        ("keys", CanonicalValueV1::Bytes(identity.to_vec())),
    ]);
    EffectProfileV1::decode(&value, &declaration).unwrap()
}

fn invocation(budget: Option<(&str, u64)>, input: &CanonicalValueV1) -> EchoOperationInvocation {
    EchoOperationInvocation {
        observation: None,
        package_id: EchoOperationPackageIdV1([1; 32]),
        operation_coordinate: "consumer.effects.program@1.write".to_owned(),
        evaluation_basis: EchoOperationEvaluationBasisV1::new(
            WriterHeadKey {
                worldline_id: crate::WorldlineId::from_bytes([2; 32]),
                head_id: crate::HeadId::from_bytes([3; 32]),
            },
            crate::WorldlineTick::from_raw(0),
            None,
            [4; 32],
            [5; 32],
            EchoOperationApplicationBasisV1::new([6; 32], [6; 32]),
        ),
        authority_grant_identity: [8; 32],
        delegated_budget: EchoOperationBudgetV1::new(1, 0, 0),
        node: None,
        kind: EchoOperationInvocationKind::EdictEffect,
        replacement_bytes: Vec::new(),
        application_input_bytes: Some(encode(input).unwrap()),
        bounded_read: None,
        effect_budget: budget
            .map(|(tariff, units)| EchoOperationSemanticBudgetV1::new(tariff, units).unwrap()),
    }
}

fn with_target() -> CanonicalValueV1 {
    obj(vec![("target", CanonicalValueV1::Bytes(vec![9; 32]))])
}

fn kind(
    result: Result<(), EchoOperationInvocationAdmissionError>,
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    result.err().map(|error| error.kind())
}

#[test]
fn a_profiled_invocation_within_its_budget_is_admitted() {
    let profile = profile();
    let invocation = invocation(Some(("ambyte-tariff/3", U)), &with_target());
    assert_eq!(
        kind(admit_effect_profile_v1(&invocation, Some(&profile))),
        None
    );
}

#[test]
fn a_profiled_invocation_without_a_budget_is_refused() {
    let profile = profile();
    let invocation = invocation(None, &with_target());
    assert_eq!(
        kind(admit_effect_profile_v1(&invocation, Some(&profile))),
        Some(EchoOperationInvocationAdmissionErrorKind::MalformedInvocation)
    );
}

#[test]
fn a_budget_without_a_profile_is_refused() {
    let invocation = invocation(Some(("ambyte-tariff/3", U)), &with_target());
    assert_eq!(
        kind(admit_effect_profile_v1(&invocation, None)),
        Some(EchoOperationInvocationAdmissionErrorKind::MalformedInvocation)
    );
}

#[test]
fn a_bound_above_the_budget_or_another_tariff_is_refused() {
    let profile = profile();
    for (budget, expected) in [
        (
            ("ambyte-tariff/3", U - 1),
            EchoOperationInvocationAdmissionErrorKind::SemanticBudgetExceeded,
        ),
        (
            ("ambyte-tariff/2", U),
            EchoOperationInvocationAdmissionErrorKind::TariffMismatch,
        ),
    ] {
        let invocation = invocation(Some(budget), &with_target());
        assert_eq!(
            kind(admit_effect_profile_v1(&invocation, Some(&profile))),
            Some(expected)
        );
    }
}

#[test]
fn keys_that_cannot_be_selected_from_the_input_are_refused_before_evaluation() {
    let profile = profile();
    let invocation = invocation(Some(("ambyte-tariff/3", U)), &obj(vec![]));
    assert_eq!(
        kind(admit_effect_profile_v1(&invocation, Some(&profile))),
        Some(EchoOperationInvocationAdmissionErrorKind::EffectKeysUnavailable)
    );
}

#[test]
fn an_effect_invocation_round_trips_with_and_without_its_budget() {
    for budget in [Some(("ambyte-tariff/3", U)), None] {
        let invocation = invocation(budget, &with_target());
        let bytes = invocation.to_canonical_bytes().unwrap();
        let decoded = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
        assert_eq!(decoded, invocation, "budget {budget:?}");
        assert_eq!(decoded.to_canonical_bytes().unwrap(), bytes);
    }
}

#[test]
fn a_fixed_invocation_carrying_a_semantic_budget_is_refused() {
    let fixed = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        EchoOperationPackageIdV1([1; 32]),
        "consumer.fixed@1.cas",
        invocation(None, &with_target()).evaluation_basis,
        [8; 32],
        EchoOperationBudgetV1::new(1, 0, 0),
        NodeKey {
            warp_id: crate::WarpId([7; 32]),
            local_id: crate::NodeId([9; 32]),
        },
        [10; 32],
        b"after".to_vec(),
    );
    let value = decode_canonical_cbor_v1(&fixed.to_canonical_bytes().unwrap()).unwrap();
    let CanonicalValueV1::Map(mut fields) = value else {
        unreachable!("an invocation is a map")
    };
    fields.push((
        t("semantic_budget"),
        obj(vec![
            ("tariff", t("ambyte-tariff/3")),
            ("units", CanonicalValueV1::Integer(1)),
        ]),
    ));
    fields.sort_by_key(|(key, _)| encode(key).unwrap());
    let bytes = encode(&CanonicalValueV1::Map(fields.clone())).unwrap();
    let error = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap_err();
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
    // Control: the same map without the stray field decodes, so the refusal
    // is the field, not the ordering of the rebuilt map.
    fields.retain(|(key, _)| key != &t("semantic_budget"));
    let control = encode(&CanonicalValueV1::Map(fields)).unwrap();
    assert!(EchoOperationInvocation::from_canonical_bytes(&control).is_ok());
}

#[test]
fn a_profiled_effect_executes_in_a_tick_only_under_an_effect_host_policy() {
    let effect = EchoOperationInvocationKind::EdictEffect;
    assert_eq!(effect_tick_execution_v1(effect, false, true, true), Ok(()));
    assert!(effect_tick_execution_v1(effect, false, true, false)
        .is_err_and(|detail| detail.contains("C023 rule 3")));
    assert!(effect_tick_execution_v1(effect, false, false, true).is_err());
    assert_eq!(
        effect_tick_execution_v1(
            EchoOperationInvocationKind::BoundedRead,
            false,
            false,
            false
        ),
        Ok(())
    );
}

#[test]
fn an_effect_settles_under_the_synthetic_scope_of_its_invocation() {
    let invocation_id = EchoOperationInvocationIdV1([3; 32]);
    let root = crate::WarpId([4; 32]);
    assert_eq!(
        action_settlement_scope_v1(
            EchoOperationInvocationKind::EdictEffect,
            None,
            invocation_id,
            root
        ),
        Some(bounded_read_commit::synthetic_scope(root, invocation_id))
    );
}

fn plain_policy() -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact([1; 32], "op", [2; 32], EchoOperationBudgetV1::new(1, 0, 0))
}

/// A policy without `B` keeps the identity it had before `B` existed
/// (pinned), so retained installations under it still recover.
#[test]
fn a_policy_without_an_effect_maximum_keeps_its_identity() {
    assert_eq!(
        hex::encode(plain_policy().identity()),
        "bc79ca749b14c3e8a0af2748adeaaa4218e28cfe5cc118428114af125a3342b3"
    );
}

/// A retained `maximum_effect_units` that is negative, above `u64` or not an
/// integer is refused; an integer round-trips.
#[test]
fn a_malformed_retained_effect_maximum_is_refused() {
    let with_b = plain_policy().with_maximum_effect_units(7);
    assert_eq!(
        EchoOperationAdmissionPolicy::from_value(with_b.to_value()),
        Ok(with_b.clone())
    );
    for bad in [
        CanonicalValueV1::Integer(-1),
        CanonicalValueV1::Integer(i128::from(u64::MAX) + 1),
        t("7"),
    ] {
        let CanonicalValueV1::Map(mut fields) = with_b.to_value() else {
            unreachable!("a policy is a map")
        };
        for (key, value) in &mut fields {
            if key == &t("maximum_effect_units") {
                *value = bad.clone();
            }
        }
        assert!(
            EchoOperationAdmissionPolicy::from_value(CanonicalValueV1::Map(fields)).is_err(),
            "{bad:?} is refused"
        );
    }
}
