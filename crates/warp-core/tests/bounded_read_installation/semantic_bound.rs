// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ruling C015 Table 56e, the installation column, through public package
//! admission on both public hosts (`EffectPackageHost` and
//! `TrustedRuntimeHost`), one fault per row, each named by its row number.
//!
//! "Inside" is the retained eleven-field package (its program satisfies
//! C008 D1 to D8; `U` = 1,048,584, C008 Table 54). "Outside" is the retained
//! two-read same-atom package (`ambyte-two-reads`), which the lowerer reproduces
//! byte for byte and which carries neither field. Every mutation recomputes
//! each identity it touches (`repin`) and the admission pin, so no identity
//! refusal stands in for the bound check. Admission receives the bytes
//! directly, so every row is also a refusal with provider verification
//! bypassed.

use super::{field_mut, fixture_bytes, host, supported, unhex};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value,
};
use warp_core::{
    make_node_id, make_type_id, EchoOperationAdmissionErrorKind,
    EchoOperationArtifactErrorKindV1 as K, EchoOperationSemanticBoundFieldV1 as Field,
    EchoOperationSemanticBoundUnavailableV1 as Reason, EngineBuilder, GraphStore, NodeRecord,
    SchedulerKind, TrustedRuntimeHost, WorldlineRuntime,
};

/// C008 Table 54: `(5 + 1 × 1,048,576) + 2 + 1`.
const RETAINED_U: i128 = 1_048_584;

const PAIR_HEX: &str =
    include_str!("../fixtures/ambyte-two-reads/same-atom-executable-operation-package.hex");

fn trusted() -> TrustedRuntimeHost {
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
    TrustedRuntimeHost::new(WorldlineRuntime::new(), engine).expect("the trusted host initializes")
}

/// The artifact refusal of `bytes` under its own pin, the same on both
/// public hosts. A refusal returns no admitted package, so nothing can be
/// installed from it and no admission evidence exists (C015 rule 5).
fn refused(bytes: &[u8]) -> K {
    let policy = supported(bytes);
    let effect = host()
        .admit_echo_operation_package(&policy, bytes.to_vec())
        .expect_err("the effect-package host refuses");
    let owner = trusted()
        .admit_echo_operation_package(&policy, bytes.to_vec())
        .expect_err("the trusted host refuses");
    for error in [&effect, &owner] {
        assert_eq!(
            error.kind(),
            EchoOperationAdmissionErrorKind::ArtifactInvalid
        );
    }
    let kind = effect.artifact().expect("an artifact refusal").kind();
    assert_eq!(owner.artifact().expect("an artifact refusal").kind(), kind);
    kind
}

fn entry<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    field_mut(value, key)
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

fn supported_bound(units: i128) -> Value {
    bound("ambyte-tariff/2", units)
}

/// Edits the decoded package, its embedded program, Core, target IR intent
/// and configuration, then recomputes the closure identities of the Core and
/// the target IR.
struct Edit<'a> {
    package: Option<&'a dyn Fn(&mut Value)>,
    intent: Option<&'a dyn Fn(&mut Value)>,
    core: Option<&'a dyn Fn(&mut Value)>,
    configuration: Option<&'a dyn Fn(&mut Value)>,
}

const NONE: Edit<'static> = Edit {
    package: None,
    intent: None,
    core: None,
    configuration: None,
};

fn embedded(parent: &mut Value, key: &str) -> Value {
    let Value::Bytes(bytes) = entry(parent, key).clone() else {
        panic!("{key} bytes")
    };
    decode(&bytes).expect("embedded artifact")
}

fn repin(base: &[u8], edit: &Edit<'_>) -> Vec<u8> {
    let mut package = decode(base).expect("package");
    let mut program = embedded(&mut package, "program");
    let mut core = embedded(&mut program, "core_artifact");
    let mut target = embedded(&mut program, "target_ir_artifact");
    let mut configuration = embedded(&mut program, "target_configuration_artifact");
    if let Some(change) = edit.core {
        change(&mut core);
    }
    if let Some(change) = edit.intent {
        let Value::Map(intents) = entry(&mut target, "intents") else {
            panic!("intents")
        };
        for (_, intent) in intents.iter_mut() {
            change(intent);
        }
    }
    if let Some(change) = edit.configuration {
        change(&mut configuration);
    }
    let core_identity = digest("edict.core.module/v1", &core).expect("Core identity");
    let target_identity = digest("edict.target-ir.artifact/v1", &target).expect("target identity");
    *entry(&mut program, "core_artifact") = Value::Bytes(encode(&core).expect("Core"));
    *entry(&mut program, "target_ir_artifact") = Value::Bytes(encode(&target).expect("target"));
    *entry(&mut program, "target_configuration_artifact") =
        Value::Bytes(encode(&configuration).expect("configuration"));
    *entry(&mut package, "program") = Value::Bytes(encode(&program).expect("program"));
    let closure = entry(&mut package, "semantic_closure");
    *entry(closure, "target_ir_identity") = Value::Bytes(target_identity.to_vec());
    *entry(closure, "core_identity") = Value::Bytes(core_identity.to_vec());
    if let Some(change) = edit.package {
        change(&mut package);
    }
    encode(&package).expect("package bytes")
}

/// The inside package with each field set as given.
fn inside(embedded: Option<Value>, top_level: Option<Value>) -> Vec<u8> {
    let set_embedded = move |intent: &mut Value| set(intent, "semanticBound", embedded.clone());
    let set_top = move |package: &mut Value| set(package, "semantic_bound", top_level.clone());
    repin(
        &fixture_bytes(),
        &Edit {
            package: Some(&set_top),
            intent: Some(&set_embedded),
            ..NONE
        },
    )
}

fn pair(embedded: Option<Value>, top_level: Option<Value>) -> Vec<u8> {
    let set_embedded = move |intent: &mut Value| set(intent, "semanticBound", embedded.clone());
    let set_top = move |package: &mut Value| set(package, "semantic_bound", top_level.clone());
    repin(
        &unhex(PAIR_HEX),
        &Edit {
            package: Some(&set_top),
            intent: Some(&set_embedded),
            ..NONE
        },
    )
}

/// Row 1 and rule 5: the eleven-field package installs on both hosts and
/// records Echo's own `U`.
#[test]
fn row_1_inside_with_both_fields_equal_installs_and_records_u() {
    let bytes = fixture_bytes();
    let policy = supported(&bytes);
    let admitted = host()
        .admit_echo_operation_package(&policy, bytes.clone())
        .expect("the eleven-field package is admitted");
    let installed = host()
        .install_admitted_echo_operation_package(admitted)
        .expect("it installs");
    assert_eq!(
        installed
            .program()
            .as_bounded_read()
            .expect("a bounded read")
            .semantic_bound(),
        1_048_584
    );
    let mut owner = trusted();
    let admitted = owner
        .admit_echo_operation_package(&policy, bytes)
        .expect("the trusted host admits it");
    let installed = owner
        .install_admitted_echo_operation_package(admitted)
        .expect("the trusted host installs it");
    assert_eq!(
        installed
            .program()
            .as_bounded_read()
            .expect("a bounded read")
            .semantic_bound(),
        1_048_584
    );
}

/// Row 2 and rule 8: inside the domain without either field (the superseded
/// ten-field encoding of this program) is refused at step 7.
#[test]
fn row_2_inside_without_either_field_is_invalid_structure() {
    assert_eq!(refused(&inside(None, None)), K::InvalidStructure);
}

/// C010 test-replacement rule 4: the ten-field package, under its own
/// correct pin, is refused as `InvalidStructure`, not as
/// `PackageIdentityMismatch`.
#[test]
fn ten_field_package_under_its_own_pin_is_invalid_structure() {
    let ten = unhex(include_str!("ten-field-package.hex"));
    assert_eq!(ten.len(), 10_473, "C006 Table 32's former Accepted row");
    assert_eq!(refused(&ten), K::InvalidStructure);
}

/// Rows 3 and 4: a malformed field (step 3).
#[test]
fn row_3_and_4_malformed_fields_are_invalid_structure() {
    for malformed in [
        Value::Null,
        bound("", RETAINED_U),
        bound("ambyte-tariff/2", -1),
        Value::Integer(RETAINED_U),
    ] {
        assert_eq!(
            refused(&inside(
                Some(malformed.clone()),
                Some(supported_bound(RETAINED_U))
            )),
            K::InvalidStructure
        );
        assert_eq!(
            refused(&inside(Some(supported_bound(RETAINED_U)), Some(malformed))),
            K::InvalidStructure
        );
    }
}

/// Rows 5 and 6: exactly one field (step 3).
#[test]
fn row_5_and_6_one_field_absent_is_invalid_structure() {
    assert_eq!(
        refused(&inside(Some(supported_bound(RETAINED_U)), None)),
        K::InvalidStructure
    );
    assert_eq!(
        refused(&inside(None, Some(supported_bound(RETAINED_U)))),
        K::InvalidStructure
    );
}

/// Row 7: the embedded field names another tariff (step 5).
#[test]
fn row_7_unsupported_embedded_tariff_is_refused() {
    assert_eq!(
        refused(&inside(
            Some(bound("ambyte-oracle-tariff/1", RETAINED_U)),
            Some(supported_bound(RETAINED_U))
        )),
        K::UnsupportedTariff {
            field: Field::Embedded
        }
    );
}

/// Row 8: the package field names another tariff (step 5).
#[test]
fn unsupported_package_tariff_is_refused_at_installation() {
    assert_eq!(
        refused(&inside(
            Some(supported_bound(RETAINED_U)),
            Some(bound("ambyte-oracle-tariff/1", RETAINED_U))
        )),
        K::UnsupportedTariff {
            field: Field::Package
        }
    );
}

/// Row 9: the embedded `units` one off in each direction (step 9), with the
/// provider verifier bypassed: the bytes go straight to admission.
#[test]
fn embedded_bound_mismatch_is_refused_bypassing_verifier() {
    for units in [RETAINED_U - 1, RETAINED_U + 1] {
        assert_eq!(
            refused(&inside(
                Some(supported_bound(units)),
                Some(supported_bound(RETAINED_U))
            )),
            K::SemanticBoundMismatch {
                field: Field::Embedded
            }
        );
    }
}

/// Row 10: the package `units` one off in each direction (step 9).
#[test]
fn row_10_package_bound_mismatch_is_refused() {
    for units in [RETAINED_U - 1, RETAINED_U + 1] {
        assert_eq!(
            refused(&inside(
                Some(supported_bound(RETAINED_U)),
                Some(supported_bound(units))
            )),
            K::SemanticBoundMismatch {
                field: Field::Package
            }
        );
    }
}

/// Rows 12 and 13: outside the domain, with neither field or both, has no
/// bound and does not install (step 6; rule 5).
#[test]
fn row_12_and_13_outside_has_no_bound() {
    let unavailable = K::SemanticBoundUnavailable {
        reason: Reason::UnsupportedConstruct,
    };
    assert_eq!(refused(&unhex(PAIR_HEX)), unavailable);
    assert_eq!(refused(&pair(None, None)), unavailable);
    assert_eq!(
        refused(&pair(
            Some(supported_bound(RETAINED_U)),
            Some(supported_bound(RETAINED_U))
        )),
        unavailable
    );
}

/// The inside program under a configuration that declares `graphReads`, with
/// the footprint the decoder requires of a graph-read package (as
/// `graph_reads_configuration_is_unsupported` builds it).
fn graph(embedded: Option<Value>, top_level: Option<Value>) -> Vec<u8> {
    graph_with_max(embedded, top_level, None)
}

fn graph_with_max(embedded: Option<Value>, top_level: Option<Value>, max: Option<i128>) -> Vec<u8> {
    let set_embedded = move |intent: &mut Value| set(intent, "semanticBound", embedded.clone());
    let set_top = move |package: &mut Value| {
        set(package, "semantic_bound", top_level.clone());
        *entry(package, "footprint_contract_identity") = Value::Bytes(
            super::profile_digest("echo.operation.footprint.typed-graph-read-aperture/v1").to_vec(),
        );
    };
    let declare = |configuration: &mut Value| {
        set(
            configuration,
            "graphReads",
            Some(Value::Map(vec![
                (Value::Text("maxEdgeScans".to_owned()), Value::Integer(1)),
                (Value::Text("maxClosureNodes".to_owned()), Value::Integer(0)),
                (Value::Text("maxClosureDepth".to_owned()), Value::Integer(0)),
            ])),
        );
    };
    let change_max = move |core: &mut Value| {
        if let Some(max) = max {
            let types = entry(core, "types");
            *entry(entry(types, "jedit.text@1.FactBytes"), "max") = Value::Integer(max);
        }
    };
    repin(
        &fixture_bytes(),
        &Edit {
            package: Some(&set_top),
            intent: Some(&set_embedded),
            core: Some(&change_max),
            configuration: Some(&declare),
        },
    )
}

/// Row 19: a graph read whose read maximum is 0 or 67,108,865 is
/// `UnsupportedProgram` (steps 2 then 4).
#[test]
fn row_19_graph_read_maximum_out_of_range_is_unsupported_program() {
    for max in [0, 67_108_865] {
        assert_eq!(
            refused(&graph_with_max(None, None, Some(max))),
            K::UnsupportedProgram,
            "max {max}"
        );
    }
}

/// Rows 14 to 16: a graph read without either field is `UnsupportedProgram`
/// (C006 rule 4); with either field, whatever its value, `InvalidStructure`
/// (step 2).
#[test]
fn row_14_to_16_graph_reads() {
    assert_eq!(refused(&graph(None, None)), K::UnsupportedProgram);
    for value in [supported_bound(RETAINED_U), Value::Null] {
        assert_eq!(
            refused(&graph(Some(value.clone()), None)),
            K::InvalidStructure
        );
        assert_eq!(refused(&graph(None, Some(value))), K::InvalidStructure);
    }
}

/// Rows 17 and 18: a read maximum of 0 or 67,108,865 is the decoder's
/// validity refusal, mapped to `UnsupportedProgram` (step 4), with neither
/// field or both. The control re-pins the retained maximum and installs.
#[test]
fn row_17_and_18_read_maximum_out_of_range_is_unsupported_program() {
    let with_max = |base: &[u8], max: i128, fields: Option<Value>| {
        let change = move |core: &mut Value| {
            let types = entry(core, "types");
            *entry(entry(types, "jedit.text@1.FactBytes"), "max") = Value::Integer(max);
        };
        let set_embedded = {
            let fields = fields.clone();
            move |intent: &mut Value| set(intent, "semanticBound", fields.clone())
        };
        let set_top = move |package: &mut Value| set(package, "semantic_bound", fields.clone());
        repin(
            base,
            &Edit {
                package: Some(&set_top),
                intent: Some(&set_embedded),
                core: Some(&change),
                ..NONE
            },
        )
    };
    let control = with_max(
        &fixture_bytes(),
        1_048_576,
        Some(supported_bound(RETAINED_U)),
    );
    host()
        .admit_echo_operation_package(&supported(&control), control)
        .expect("the re-pinned control installs");
    for base in [fixture_bytes(), unhex(PAIR_HEX)] {
        for max in [0, 67_108_865] {
            for fields in [None, Some(supported_bound(RETAINED_U))] {
                assert_eq!(
                    refused(&with_max(&base, max, fields)),
                    K::UnsupportedProgram,
                    "max {max}"
                );
            }
        }
    }
}

/// C015 rule 4 step 1 precedes step 3: a wrong outer `package_kind` with a
/// malformed top-level field is `UnsupportedProgram`, the kind refusal.
#[test]
fn envelope_kind_fault_precedes_a_malformed_bound_field() {
    let kind = |package: &mut Value| {
        set(package, "semantic_bound", Some(Value::Null));
        *entry(package, "package_kind") =
            Value::Text("compiler-produced-bounded-pure/v1".to_owned());
    };
    let bytes = repin(
        &fixture_bytes(),
        &Edit {
            package: Some(&kind),
            ..NONE
        },
    );
    assert_eq!(refused(&bytes), K::UnsupportedProgram);
}

/// C015 rule 4 step 1 is the whole envelope: an unknown outer key, or an
/// invalid embedded program `kind`, with a malformed top-level field, gives
/// the same refusal as the envelope fault alone.
#[test]
fn whole_envelope_precedes_a_malformed_bound_field() {
    for unknown in [true, false] {
        let build = |top_level: Value| {
            let change = move |package: &mut Value| {
                set(package, "semantic_bound", Some(top_level.clone()));
                if unknown {
                    set(package, "unknown_field", Some(Value::Integer(0)));
                } else {
                    let mut program = embedded(package, "program");
                    *entry(&mut program, "kind") =
                        Value::Text("compiler-produced-bounded-pure/v1".to_owned());
                    *entry(package, "program") = Value::Bytes(encode(&program).expect("program"));
                }
            };
            repin(
                &fixture_bytes(),
                &Edit {
                    package: Some(&change),
                    ..NONE
                },
            )
        };
        let control = refused(&build(supported_bound(RETAINED_U)));
        assert_eq!(refused(&build(Value::Null)), control, "{unknown}");
    }
}

/// `U` of the compiler's two-read program (flyingrobots/amblicit#411):
/// `2 * (5 + 1,048,576) + 2 * (2 + 1)`, summed from the tariff by hand.
const TWO_READ_U: i128 = 2 * (5 + 1_048_576) + 2 * (2 + 1);

const TWO_READ_HEX: &str =
    include_str!("../fixtures/ambyte-two-reads/executable-operation-package.hex");

fn two_reads(embedded: Option<Value>, top_level: Option<Value>) -> Vec<u8> {
    let set_embedded = move |intent: &mut Value| set(intent, "semanticBound", embedded.clone());
    let set_top = move |package: &mut Value| set(package, "semantic_bound", top_level.clone());
    repin(
        &unhex(TWO_READ_HEX),
        &Edit {
            package: Some(&set_top),
            intent: Some(&set_embedded),
            ..NONE
        },
    )
}

/// The admission policy for the two-read package: `supported`, at the
/// two-read program's operation coordinate.
fn two_read_policy(bytes: &[u8]) -> warp_core::EchoOperationAdmissionPolicy {
    use warp_core::{echo_operation_package_id_v1, EchoOperationAdmissionPolicy};
    let open = warp_core::EchoOperationBoundedReadCeilingsV1::new(
        u64::MAX,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        u64::MAX,
    );
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        "jedit.text.replace_two_ranges@1.replaceRange",
        super::profile_digest("echo.operation.authority.explicit-read-view/v1"),
        warp_core::EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        warp_core::EchoOperationBoundedReadHostPolicyV1::new(
            [super::hash32(super::FIXTURE_TARGET)],
            open,
        )
        .expect("one target"),
    )
}

fn two_read_refusal(bytes: &[u8]) -> K {
    trusted()
        .admit_echo_operation_package(&two_read_policy(bytes), bytes.to_vec())
        .expect_err("the trusted host refuses")
        .artifact()
        .expect("an artifact refusal")
        .kind()
}

/// Two typed reads of distinct atoms are inside the domain: the package
/// installs on the trusted host and records `U` = 2,097,168, and a bound one
/// less in either field is refused.
#[test]
fn two_reads_install_at_u_and_are_refused_at_u_minus_one() {
    assert_eq!(TWO_READ_U, 2_097_168);
    let bytes = unhex(TWO_READ_HEX);
    let mut owner = trusted();
    let admitted = owner
        .admit_echo_operation_package(&two_read_policy(&bytes), bytes)
        .expect("the two-read package is admitted");
    let installed = owner
        .install_admitted_echo_operation_package(admitted)
        .expect("it installs");
    assert_eq!(
        installed
            .program()
            .as_bounded_read()
            .expect("a bounded read")
            .semantic_bound(),
        2_097_168
    );
    assert_eq!(
        two_read_refusal(&two_reads(
            Some(supported_bound(TWO_READ_U - 1)),
            Some(supported_bound(TWO_READ_U))
        )),
        K::SemanticBoundMismatch {
            field: Field::Embedded
        }
    );
    assert_eq!(
        two_read_refusal(&two_reads(
            Some(supported_bound(TWO_READ_U)),
            Some(supported_bound(TWO_READ_U - 1))
        )),
        K::SemanticBoundMismatch {
            field: Field::Package
        }
    );
}
