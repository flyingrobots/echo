// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The revised ReplaceRange, as the provider lowerer emits it, is admitted
//! and installed through [`warp_core::EffectPackageHost`], and a package
//! whose typing certificate is changed in one place is refused at admission
//! (C020 T6, flyingrobots/echo#1241).
//!
//! `fixtures/replace-range-revised/executable-operation-package.hex` is the
//! lowerer's output for its `replace-range-revised` request;
//! `echo-edict-provider-lowerer`'s `warp_cores_retained_package_is_the_lowered_one`
//! keeps it current. The admission policy names the package's own
//! coordinate, authority profile and budget, read here by the canonical
//! decoder, not by the code under test.
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use warp_core::{
    echo_operation_package_id_v1, make_node_id, make_type_id, EchoOperationAdmissionErrorKind,
    EchoOperationAdmissionPolicy, EchoOperationBudgetV1, EffectPackageHost, EngineBuilder,
    GraphStore, NodeRecord, SchedulerKind, WorldlineRuntime,
};

const PACKAGE_HEX: &str =
    include_str!("fixtures/replace-range-revised/executable-operation-package.hex");

fn host() -> EffectPackageHost {
    let mut store = GraphStore::default();
    let root = make_node_id("root");
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("world"),
        },
    );
    let engine = EngineBuilder::new(store, root)
        .scheduler(SchedulerKind::Radix)
        .workers(1)
        .build();
    EffectPackageHost::new(WorldlineRuntime::new(), engine).expect("the public host initializes")
}

fn field<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn field_mut<'a>(value: &'a mut V, key: &str) -> &'a mut V {
    let V::Map(fields) = value else { panic!("map") };
    &mut fields
        .iter_mut()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn integer(value: &V) -> u64 {
    let V::Integer(value) = value else {
        panic!("integer")
    };
    u64::try_from(*value).expect("u64")
}

/// The exact policy for `bytes`: its identity and the coordinate,
/// authority profile and budget the package declares.
fn policy(bytes: &[u8]) -> EchoOperationAdmissionPolicy {
    let package = decode(bytes).expect("canonical package");
    let V::Text(coordinate) = field(&package, "operation_coordinate") else {
        panic!("coordinate")
    };
    let V::Bytes(authority) = field(&package, "authority_profile_identity") else {
        panic!("authority")
    };
    let budget = field(&package, "budget_ceiling");
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        coordinate.clone(),
        authority.as_slice().try_into().expect("32 bytes"),
        EchoOperationBudgetV1::new(
            integer(field(budget, "steps")),
            integer(field(budget, "read_bytes")),
            integer(field(budget, "write_bytes")),
        ),
    )
}

fn retained() -> Vec<u8> {
    hex::decode(PACKAGE_HEX.trim()).expect("retained hex")
}

#[test]
fn the_revised_replace_range_is_admitted_and_installed() {
    let bytes = retained();
    let mut host = host();
    let admitted = host
        .admit_echo_operation_package(&policy(&bytes), bytes)
        .expect("the exact policy admits the lowered ReplaceRange");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installation");
    assert!(
        installed.program().as_effect_program().is_some(),
        "an effect program"
    );
}

/// The package with its typing certificate changed by `tamper`, re-encoded.
fn with_certificate(tamper: impl FnOnce(&mut V)) -> Vec<u8> {
    let mut package = decode(&retained()).expect("package");
    let V::Bytes(program) = field(&package, "program") else {
        panic!("program bytes")
    };
    let mut program = decode(program).expect("program");
    let V::Bytes(certificate) = field(&program, "typing_certificate") else {
        panic!("certificate bytes")
    };
    let mut certificate = decode(certificate).expect("certificate");
    tamper(&mut certificate);
    *field_mut(&mut program, "typing_certificate") =
        V::Bytes(encode(&certificate).expect("canonical"));
    *field_mut(&mut package, "program") = V::Bytes(encode(&program).expect("canonical"));
    encode(&package).expect("canonical")
}

/// Replaces the first value in pre-order for which `change` returns one.
fn first(value: &mut V, change: &mut dyn FnMut(&V) -> Option<V>) -> bool {
    if let Some(replacement) = change(value) {
        *value = replacement;
        return true;
    }
    match value {
        V::Array(items) => items.iter_mut().any(|item| first(item, change)),
        V::Map(fields) => fields.iter_mut().any(|(_, item)| first(item, change)),
        _ => false,
    }
}

/// Admission refuses each changed certificate, even under a policy that
/// names the changed package's own identity: the certificate, not the
/// identity pin, is what fails.
#[test]
fn a_tampered_typing_certificate_is_refused_at_admission() {
    let tamper_bodies = |change: fn(&V) -> Option<V>| {
        with_certificate(|certificate| {
            let mut change = change;
            assert!(
                first(field_mut(certificate, "bodies"), &mut change),
                "changed"
            );
        })
    };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "a node's type",
            tamper_bodies(|value| match value {
                V::Array(node) if node.len() == 3 && matches!(node[0], V::Integer(_)) => {
                    let V::Integer(ty) = node[0] else { return None };
                    Some(V::Array(vec![
                        V::Integer(ty + 1),
                        node[1].clone(),
                        node[2].clone(),
                    ]))
                }
                _ => None,
            }),
        ),
        (
            "an operand ceiling",
            tamper_bodies(|value| match value {
                V::Array(node) if node.len() == 3 => {
                    let V::Array(ceiling) = &node[2] else {
                        return None;
                    };
                    let V::Integer(cap) = ceiling[0] else {
                        return None;
                    };
                    (cap > 0).then(|| {
                        V::Array(vec![
                            node[0].clone(),
                            node[1].clone(),
                            V::Array(vec![V::Integer(cap - 1), ceiling[1].clone()]),
                        ])
                    })
                }
                _ => None,
            }),
        ),
        (
            "a round bound",
            with_certificate(|certificate| {
                let V::Array(bodies) = field_mut(certificate, "bodies") else {
                    panic!("bodies")
                };
                let changed = bodies.iter_mut().any(|body| {
                    let V::Array(body) = body else { panic!("body") };
                    let V::Array(rounds) = &mut body[2] else {
                        panic!("rounds")
                    };
                    rounds.iter_mut().any(|round| match round {
                        V::Array(round) if round.len() == 2 => {
                            let V::Integer(bound) = round[0] else {
                                return false;
                            };
                            round[0] = V::Integer(bound + 1);
                            true
                        }
                        _ => false,
                    })
                });
                assert!(changed, "a round");
            }),
        ),
        (
            "the schema",
            with_certificate(|certificate| {
                *field_mut(certificate, "schema") = V::Text("echo.typing-certificate/v0".into());
            }),
        ),
        ("no certificate", {
            let mut package = decode(&retained()).expect("package");
            let V::Bytes(program) = field(&package, "program") else {
                panic!("program bytes")
            };
            let mut program = decode(program).expect("program");
            let V::Map(fields) = &mut program else {
                panic!("map")
            };
            fields.retain(|(key, _)| key != &V::Text("typing_certificate".into()));
            *field_mut(&mut package, "program") = V::Bytes(encode(&program).expect("canonical"));
            encode(&package).expect("canonical")
        }),
    ];
    for (what, bytes) in cases {
        let refused = host()
            .admit_echo_operation_package(&policy(&bytes), bytes)
            .expect_err(what);
        assert_eq!(
            refused.kind(),
            EchoOperationAdmissionErrorKind::ArtifactInvalid,
            "{what}"
        );
    }
}
