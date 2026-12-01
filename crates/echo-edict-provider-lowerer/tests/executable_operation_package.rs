// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! Generic executable-operation lowering witnesses.

use blake3::Hasher;
use echo_edict_canonical::{
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueV1,
};
use echo_edict_provider_lowerer::{
    lower, Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringOutputKind,
    LoweringOutputRequest, LoweringRequestV1, ProtocolVersionV1, ProviderRefusalV1, ResourceRef,
    ResponseLimitsV1, SemanticInput, SemanticInputKind,
};
use warp_core::{
    echo_operation_create_if_absent_target_profile_identity_v1,
    echo_operation_target_profile_identity_v1, EchoOperationBudgetV1, EchoOperationProgram,
    EchoOperationSemanticClosure, ExecutableOperationPackage, TypeId,
};

const TARGET_PROFILE: &[u8] = include_bytes!("../resources/target-profile.echo-dpo.cbor");
const PACKAGE_ROLE: &str = "executable-operation-package.echo";
const PACKAGE_DOMAIN: &str = "echo.operation-package/v1";
const RESULT_PROJECTION_DOMAIN: &str = "edict.result-projection.artifact/v1";
const TARGET_INTRINSIC: &str = "echo.dpo@1.anchored-node-attachment-create-if-absent";
const PRECONDITION_MISMATCH: &str = "echo.executable-operation/precondition-mismatch/v1";

#[derive(Clone, Copy)]
struct FixtureNames<'a> {
    application: &'a str,
    intent: &'a str,
    alias: &'a str,
    effect_member: &'a str,
    lawpack: &'a str,
    lawpack_id: &'a str,
    lawpack_version: &'a str,
    exports: &'a str,
    adapter: &'a str,
    configuration: &'a str,
    effect: &'a str,
    failure: &'a str,
    obstruction: &'a str,
    node_type: &'a str,
    attachment_type: &'a str,
    authority: &'a str,
}

const ALPHA: FixtureNames<'static> = FixtureNames {
    application: "examples.alpha@1",
    intent: "createGreeting",
    alias: "cell",
    effect_member: "createIfAbsent",
    lawpack: "causal.cell@1",
    lawpack_id: "causal.cell",
    lawpack_version: "1",
    exports: "causal.cell.exports/v1",
    adapter: "causal.cell.echo-adapter/v1",
    configuration: "causal.cell.echo-create-configuration/v1",
    effect: "causal.cell@1.createIfAbsent",
    failure: "alreadyExists",
    obstruction: "causal.cell@1.AlreadyExists",
    node_type: "examples.alpha.node.greeting/v1",
    attachment_type: "examples.alpha.attachment.message/v1",
    authority: "examples.alpha.authority.local/v1",
};

const BETA: FixtureNames<'static> = FixtureNames {
    application: "notes.beta@7",
    intent: "createNote",
    alias: "portable",
    effect_member: "createIfAbsent",
    lawpack: "portable.cell@3",
    lawpack_id: "portable.cell",
    lawpack_version: "3",
    exports: "portable.cell.exports/v3",
    adapter: "portable.cell.echo-adapter/v3",
    configuration: "portable.cell.echo-create-configuration/v3",
    effect: "portable.cell@3.createIfAbsent",
    failure: "occupied",
    obstruction: "portable.cell@3.Occupied",
    node_type: "notes.beta.node.note/v7",
    attachment_type: "notes.beta.attachment.body/v7",
    authority: "notes.beta.authority.local/v7",
};

#[test]
fn one_provider_binary_lowers_two_unrelated_application_vocabularies() {
    let alpha = lower(fixture_request(ALPHA)).expect("the alpha application lowers");
    let beta = lower(fixture_request(BETA)).expect("the beta application lowers");

    let alpha_package = &alpha.outputs[0];
    let beta_package = &beta.outputs[0];
    assert_eq!(alpha_package.role, PACKAGE_ROLE);
    assert_eq!(beta_package.role, PACKAGE_ROLE);
    assert_eq!(alpha_package.artifact.domain, PACKAGE_DOMAIN);
    assert_eq!(beta_package.artifact.domain, PACKAGE_DOMAIN);
    assert_ne!(alpha_package.artifact.bytes, beta_package.artifact.bytes);

    let alpha_decoded = decode_canonical_cbor_v1(&alpha_package.artifact.bytes)
        .expect("the alpha output is canonical");
    let beta_decoded = decode_canonical_cbor_v1(&beta_package.artifact.bytes)
        .expect("the beta output is canonical");
    assert_eq!(
        text_field(&alpha_decoded, "operation_coordinate"),
        Some("examples.alpha@1.createGreeting")
    );
    assert_eq!(
        text_field(&beta_decoded, "operation_coordinate"),
        Some("notes.beta@7.createNote")
    );
    assert_eq!(
        text_field(&alpha_decoded, "obstruction_coordinate"),
        Some(ALPHA.obstruction)
    );
    assert_eq!(
        text_field(&beta_decoded, "obstruction_coordinate"),
        Some(BETA.obstruction)
    );
}

#[test]
fn one_provider_binary_packages_two_unrelated_compiler_produced_pure_programs() {
    for names in [ALPHA, BETA] {
        let success = lower(pure_fixture_request(names))
            .expect("the compiler-produced pure program lowers generically");
        let package = decode_canonical_cbor_v1(&success.outputs[0].artifact.bytes)
            .expect("the pure package is canonical");
        assert_eq!(
            text_field(&package, "package_kind"),
            Some("compiler-produced-bounded-pure/v1")
        );
        assert_eq!(
            text_field(&package, "operation_coordinate"),
            Some(format!("{}.{}", names.application, names.intent).as_str())
        );
        let program = decode_canonical_cbor_v1(bytes_slice(&package, "program"))
            .expect("the embedded pure program is canonical");
        assert_eq!(
            text_field(&program, "schema"),
            Some("echo.compiler-produced-pure-program/v1")
        );
        assert_eq!(text_field(&program, "intent"), Some(names.intent));
    }
}

#[test]
fn generic_lowering_matches_the_independent_warp_core_package_model() {
    for names in [ALPHA, BETA] {
        let request = fixture_request(names);
        let expected = expected_package(&request, names)
            .to_canonical_bytes()
            .expect("warp-core encodes the independent package model");

        let success = lower(request).expect("the generic fixture lowers");

        assert!(success.diagnostics.is_empty());
        let [output] = success.outputs.as_slice() else {
            panic!("generic lowering must emit exactly one package");
        };
        assert_eq!(output.kind, LoweringOutputKind::GeneratedArtifact);
        assert_eq!(output.artifact.bytes, expected);
        assert_eq!(output.logical_path, None);
    }
}

#[test]
fn compare_and_set_lowering_matches_the_independent_warp_core_package_model() {
    for names in [ALPHA, BETA] {
        let request = fixture_request_with_configuration(names, cas_configuration(names));
        let expected = expected_package_for(&request, names, true)
            .to_canonical_bytes()
            .expect("warp-core encodes the independent compare-and-set package model");

        let success = lower(request).expect("the compare-and-set fixture lowers");

        assert!(success.diagnostics.is_empty());
        let [output] = success.outputs.as_slice() else {
            panic!("compare-and-set lowering must emit exactly one package");
        };
        assert_eq!(output.artifact.bytes, expected);
    }
}

#[test]
fn semantic_roles_do_not_encode_application_names() {
    let mut request = fixture_request(ALPHA);
    for (index, input) in request.semantic_inputs.iter_mut().enumerate() {
        input.role = format!("closure-member-{index}");
    }

    let success = lower(request).expect("structural input kinds and bindings are authoritative");

    assert_eq!(success.outputs.len(), 1);
}

#[test]
fn compiler_result_projection_is_bound_into_the_package_exactly() {
    let request = fixture_request(ALPHA);
    let projection = request
        .semantic_inputs
        .iter()
        .find(|input| input.kind == SemanticInputKind::Auxiliary("result-projection".to_owned()))
        .expect("fixture carries the compiler result projection")
        .clone();
    let expected_identity = hash(&projection.artifact.reference.digest);
    let expected_bytes = projection.artifact.artifact.bytes;

    let success = lower(request).expect("the projection-bearing closure lowers");
    let package = decode_canonical_cbor_v1(&success.outputs[0].artifact.bytes)
        .expect("the emitted package is canonical");
    let bound_projection = map_value(&package, "application_result_projection");

    assert_eq!(
        bytes_slice(bound_projection, "artifact_bytes"),
        expected_bytes.as_slice()
    );
    assert_eq!(
        bytes_value::<32>(bound_projection, "artifact_identity"),
        expected_identity
    );
}

#[test]
fn result_projection_is_a_mandatory_semantic_input() {
    let mut request = fixture_request(ALPHA);
    request
        .semantic_inputs
        .retain(|input| input.kind != SemanticInputKind::Auxiliary("result-projection".to_owned()));

    let refusal = lower(request).expect_err("a six-input closure must fail closed");

    assert_eq!(
        refusal.kind,
        echo_edict_provider_lowerer::ProviderRefusalKind::UnsupportedSemantics
    );
    assert_unsupported_check(
        &refusal,
        "executable-operation closure requires exactly seven semantic inputs",
    );
}

#[test]
fn rebound_result_projection_coordinate_is_an_invalid_artifact() {
    let mut request = fixture_request(ALPHA);
    let projection = request
        .semantic_inputs
        .iter_mut()
        .find(|input| input.kind == SemanticInputKind::Auxiliary("result-projection".to_owned()))
        .expect("fixture carries the compiler result projection");
    projection.artifact.reference.coordinate = "forged.application@9.otherResult".to_owned();

    let refusal = lower(request).expect_err("a rebound projection must fail closed");

    assert_eq!(
        refusal.kind,
        echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact
    );
}

#[test]
fn projection_output_ceiling_accepts_the_boundary_and_rejects_the_next_byte() {
    let mut boundary = fixture_request(ALPHA);
    replace_projection(
        &mut boundary,
        result_projection_with_max_output(ALPHA, 65_536),
    );
    lower(boundary).expect("the Echo runtime output ceiling is accepted");

    let mut over_limit = fixture_request(ALPHA);
    replace_projection(
        &mut over_limit,
        result_projection_with_max_output(ALPHA, 65_537),
    );
    let refusal =
        lower(over_limit).expect_err("a package above Echo's output ceiling must fail closed");
    assert_eq!(
        refusal.kind,
        echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact
    );
}

#[test]
fn invocation_binding_fields_must_be_distinct() {
    let request =
        fixture_request_with_configuration(ALPHA, configuration_with_fields(ALPHA, "key", "key"));

    let refusal =
        lower(request).expect_err("one input field cannot bind two distinct runtime values");

    assert_eq!(
        refusal.kind,
        echo_edict_provider_lowerer::ProviderRefusalKind::UnsupportedSemantics
    );
    assert_unsupported_check(
        &refusal,
        "invocation binding fields coincide or name an unsupported derivation",
    );
}

/// Assert that exactly the named unsupported-semantics check refused.
fn assert_unsupported_check(refusal: &ProviderRefusalV1, check: &str) {
    let [diagnostic] = refusal.diagnostics.as_slice() else {
        panic!("one diagnostic expected: {refusal:?}");
    };
    assert_eq!(
        diagnostic.message,
        format!("unsupported semantics: {check}")
    );
}

#[test]
fn invocation_binding_field_length_accepts_the_boundary_and_rejects_the_next_byte() {
    let boundary = "x".repeat(1_024);
    for (node_key_field, replacement_field) in
        [(boundary.as_str(), "value"), ("key", boundary.as_str())]
    {
        let mut request = fixture_request_with_configuration(
            ALPHA,
            configuration_with_fields(ALPHA, node_key_field, replacement_field),
        );
        replace_projection(
            &mut request,
            result_projection_with_binding_fields(ALPHA, node_key_field, replacement_field),
        );
        lower(request).expect("the exact invocation-binding field boundary is accepted");
    }

    let over_limit = "x".repeat(1_025);
    for (node_key_field, replacement_field) in
        [(over_limit.as_str(), "value"), ("key", over_limit.as_str())]
    {
        let request = fixture_request_with_configuration(
            ALPHA,
            configuration_with_fields(ALPHA, node_key_field, replacement_field),
        );
        let refusal =
            lower(request).expect_err("an oversized invocation-binding field must fail closed");
        assert_eq!(
            refusal.kind,
            echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact
        );
    }
}

#[test]
fn projection_node_limit_accepts_the_boundary_and_rejects_the_next_node() {
    let mut boundary = fixture_request(ALPHA);
    replace_projection(&mut boundary, result_projection_with_fields(ALPHA, 255));
    lower(boundary).expect("one root plus 255 source leaves is the exact boundary");

    let mut over_limit = fixture_request(ALPHA);
    replace_projection(&mut over_limit, result_projection_with_fields(ALPHA, 256));
    let refusal = lower(over_limit).expect_err("the 257th projection node must fail closed");
    assert_eq!(
        refusal.kind,
        echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact
    );
}

#[test]
fn repeated_projection_lowering_is_stable_under_bounded_stress() {
    let expected = lower(fixture_request(ALPHA))
        .expect("the first projection-bearing closure lowers")
        .outputs[0]
        .artifact
        .bytes
        .clone();

    for iteration in 0..128 {
        let actual = lower(fixture_request(ALPHA))
            .unwrap_or_else(|error| panic!("iteration {iteration} refused: {error:?}"))
            .outputs[0]
            .artifact
            .bytes
            .clone();
        assert_eq!(
            actual, expected,
            "iteration {iteration} changed package bytes"
        );
    }
}

#[test]
fn projection_field_order_is_canonical_for_fixed_seed_permutations() {
    const SEED: u64 = 0x0698_5eed_cafe_babe;
    let field_names = ["alpha", "beta", "delta", "gamma"];
    let mut expected_request = fixture_request(ALPHA);
    replace_projection(
        &mut expected_request,
        result_projection_with_field_order(ALPHA, &field_names),
    );
    let expected = lower(expected_request)
        .expect("the canonical field order lowers")
        .outputs[0]
        .artifact
        .bytes
        .clone();
    let mut state = SEED;

    for case in 0..64 {
        let mut permutation = field_names;
        for index in (1..permutation.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let swap = usize::try_from(state % u64::try_from(index + 1).expect("small bound"))
                .expect("small index");
            permutation.swap(index, swap);
        }
        let mut request = fixture_request(ALPHA);
        replace_projection(
            &mut request,
            result_projection_with_field_order(ALPHA, &permutation),
        );
        let actual = lower(request)
            .unwrap_or_else(|error| panic!("seed {SEED:#x}, case {case} refused: {error:?}"))
            .outputs[0]
            .artifact
            .bytes
            .clone();
        assert_eq!(
            actual, expected,
            "seed {SEED:#x}, case {case} changed package bytes"
        );
    }
}

fn fixture_request(names: FixtureNames<'_>) -> LoweringRequestV1 {
    fixture_request_with_configuration(names, configuration(names))
}

fn pure_fixture_request(names: FixtureNames<'_>) -> LoweringRequestV1 {
    let target_profile = bound(
        "echo.dpo@1",
        "edict.target-profile/v1",
        TARGET_PROFILE.to_vec(),
    );
    let exports = bound(
        names.exports,
        "edict.lawpack-exports/v1",
        canonical_bytes(&owned_map([(
            "effects",
            CanonicalValueV1::Array(Vec::new()),
        )])),
    );
    let configuration = bound(
        names.configuration,
        "echo.operation-lowering-configuration/v1",
        canonical_bytes(&owned_map([
            (
                "apiVersion",
                text("echo.operation-lowering-configuration/v1"),
            ),
            ("programKind", text("compiler-produced-bounded-pure/v1")),
        ])),
    );
    let adapter = bound(
        names.adapter,
        "edict.lawpack-adapter/v1",
        canonical_bytes(&owned_map([
            ("apiVersion", text("edict.lawpack-adapter/v1")),
            ("class", text("declarative")),
            (
                "operationProfiles",
                dynamic_map([(
                    names.effect,
                    owned_map([
                        ("core", text("continuum.profile.read-only/v1")),
                        ("semanticEffects", CanonicalValueV1::Array(Vec::new())),
                        ("budgetObligation", text("application.budget/v1")),
                        (
                            "targetConfiguration",
                            resource_ref(&configuration.reference),
                        ),
                    ]),
                )]),
            ),
        ])),
    );
    let lawpack = bound(
        names.lawpack,
        "edict.lawpack/v1",
        canonical_bytes(&lawpack(names, &exports, &adapter, &target_profile)),
    );
    let core = bound(
        names.application,
        "edict.core.module/v1",
        canonical_bytes(&pure_core(names)),
    );
    let source = bound(
        names.application,
        "edict.source/v1",
        canonical_bytes(&CanonicalValueV1::Bytes(
            format!("package {}; intent {};", names.application, names.intent).into_bytes(),
        )),
    );
    let target_ir = bound(
        "echo.span-ir/v1",
        "edict.target-ir.artifact/v1",
        canonical_bytes(&pure_target_ir(names, &core, &lawpack, &target_profile)),
    );
    let result_projection = bound(
        &format!("{}.{}", names.application, names.intent),
        RESULT_PROJECTION_DOMAIN,
        canonical_bytes(&pure_result_projection(names)),
    );
    LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core,
        target_profile,
        semantic_inputs: vec![
            semantic_input(
                "adapter",
                SemanticInputKind::Auxiliary("lawpack-adapter".to_owned()),
                adapter,
            ),
            semantic_input(
                "exports",
                SemanticInputKind::Auxiliary("lawpack-exports".to_owned()),
                exports,
            ),
            semantic_input("lawpack", SemanticInputKind::Lawpack, lawpack),
            semantic_input(
                "source",
                SemanticInputKind::Auxiliary("edict-source".to_owned()),
                source,
            ),
            semantic_input(
                "configuration",
                SemanticInputKind::Auxiliary("target-configuration".to_owned()),
                configuration,
            ),
            semantic_input(
                "target-ir",
                SemanticInputKind::Auxiliary("target-ir".to_owned()),
                target_ir,
            ),
            semantic_input(
                "result-projection",
                SemanticInputKind::Auxiliary("result-projection".to_owned()),
                result_projection,
            ),
        ],
        requested_outputs: vec![LoweringOutputRequest {
            role: PACKAGE_ROLE.to_owned(),
            kind: LoweringOutputKind::GeneratedArtifact,
            domain: PACKAGE_DOMAIN.to_owned(),
        }],
        limits: ResponseLimitsV1 {
            max_output_count: 1,
            max_diagnostic_count: 0,
            max_total_response_bytes: 64 * 1024,
        },
    }
}

fn pure_budget() -> CanonicalValueV1 {
    owned_map([
        ("maxSteps", integer(64)),
        ("maxAllocatedBytes", integer(4096)),
        ("maxOutputBytes", integer(1024)),
    ])
}

fn pure_core(names: FixtureNames<'_>) -> CanonicalValueV1 {
    owned_map([
        ("apiVersion", text("edict.core/v1")),
        ("coordinate", text(names.application)),
        (
            "requiredCoreCapabilities",
            CanonicalValueV1::Array(Vec::new()),
        ),
        ("types", dynamic_map([])),
        (
            "intents",
            dynamic_map([(
                names.intent,
                owned_map([
                    ("input", text(format!("{}.Input", names.application))),
                    ("output", text(format!("{}.Output", names.application))),
                    (
                        "requiredOperationProfile",
                        text("continuum.profile.read-only/v1"),
                    ),
                    ("coreEvaluationBudget", pure_budget()),
                    (
                        "body",
                        owned_map([(
                            "nodes",
                            CanonicalValueV1::Array(vec![owned_map([("kind", text("let"))])]),
                        )]),
                    ),
                ]),
            )]),
        ),
    ])
}

fn pure_target_ir(
    names: FixtureNames<'_>,
    core: &BoundArtifact,
    lawpack: &BoundArtifact,
    target_profile: &BoundArtifact,
) -> CanonicalValueV1 {
    owned_map([
        ("kind", text("targetIrArtifact")),
        ("domain", text("echo.span-ir/v1")),
        ("targetProfile", resource_ref(&target_profile.reference)),
        ("sourceCoreCoordinate", text(names.application)),
        (
            "semanticClosure",
            owned_map([
                ("sourceCore", resource_ref(&core.reference)),
                (
                    "lawpacks",
                    CanonicalValueV1::Array(vec![resource_ref(&lawpack.reference)]),
                ),
            ]),
        ),
        (
            "intents",
            dynamic_map([(
                names.intent,
                owned_map([
                    ("operationProfile", text("continuum.profile.read-only/v1")),
                    ("coreEvaluationBudget", pure_budget()),
                    ("steps", CanonicalValueV1::Array(Vec::new())),
                    (
                        "pureBindings",
                        CanonicalValueV1::Array(vec![owned_map([("id", text("binding.0"))])]),
                    ),
                ]),
            )]),
        ),
    ])
}

fn pure_result_projection(names: FixtureNames<'_>) -> CanonicalValueV1 {
    owned_map([
        ("schema", text("edict.result-projection/v1")),
        (
            "operationCoordinate",
            text(format!("{}.{}", names.application, names.intent)),
        ),
        ("outputType", text(format!("{}.Output", names.application))),
        ("maxOutputBytes", integer(1024)),
        (
            "expression",
            owned_map([
                ("kind", text("source")),
                (
                    "source",
                    owned_map([
                        ("kind", text("pureBinding")),
                        ("bindingId", text("binding.0")),
                    ]),
                ),
                ("path", CanonicalValueV1::Array(Vec::new())),
            ]),
        ),
    ])
}

fn fixture_request_with_configuration(
    names: FixtureNames<'_>,
    configuration_value: CanonicalValueV1,
) -> LoweringRequestV1 {
    let target_profile = bound(
        "echo.dpo@1",
        "edict.target-profile/v1",
        TARGET_PROFILE.to_vec(),
    );
    let exports = bound(
        names.exports,
        "edict.lawpack-exports/v1",
        canonical_bytes(&exports(names)),
    );
    let is_cas = is_compare_and_set(&configuration_value);
    let select_profile = |value| {
        if is_cas {
            cas_profile_value(value)
        } else {
            value
        }
    };
    let configuration = bound(
        names.configuration,
        "echo.operation-lowering-configuration/v1",
        canonical_bytes(&configuration_value),
    );
    let adapter = bound(
        names.adapter,
        "edict.lawpack-adapter/v1",
        canonical_bytes(&select_profile(adapter(names, &configuration))),
    );
    let lawpack = bound(
        names.lawpack,
        "edict.lawpack/v1",
        canonical_bytes(&lawpack(names, &exports, &adapter, &target_profile)),
    );
    let core = bound(
        names.application,
        "edict.core.module/v1",
        canonical_bytes(&select_profile(core(names))),
    );
    let source = bound(
        names.application,
        "edict.source/v1",
        canonical_bytes(&CanonicalValueV1::Bytes(
            format!(
                "package {};\n\nuse lawpack {} digest \"{}\" as {};\n\nintent {} uses {};",
                names.application,
                names.lawpack,
                digest_review(&lawpack.reference.digest.bytes),
                names.alias,
                names.intent,
                names.effect
            )
            .into_bytes(),
        )),
    );
    let target_ir = bound(
        "echo.span-ir/v1",
        "edict.target-ir.artifact/v1",
        canonical_bytes(&select_profile(target_ir(
            names,
            &core,
            &lawpack,
            &target_profile,
        ))),
    );
    let result_projection = bound(
        &format!("{}.{}", names.application, names.intent),
        RESULT_PROJECTION_DOMAIN,
        canonical_bytes(&result_projection(names)),
    );

    LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core,
        target_profile,
        semantic_inputs: vec![
            semantic_input(
                "adapter",
                SemanticInputKind::Auxiliary("lawpack-adapter".to_owned()),
                adapter,
            ),
            semantic_input(
                "exports",
                SemanticInputKind::Auxiliary("lawpack-exports".to_owned()),
                exports,
            ),
            semantic_input("lawpack", SemanticInputKind::Lawpack, lawpack),
            semantic_input(
                "source",
                SemanticInputKind::Auxiliary("edict-source".to_owned()),
                source,
            ),
            semantic_input(
                "configuration",
                SemanticInputKind::Auxiliary("target-configuration".to_owned()),
                configuration,
            ),
            semantic_input(
                "target-ir",
                SemanticInputKind::Auxiliary("target-ir".to_owned()),
                target_ir,
            ),
            semantic_input(
                "result-projection",
                SemanticInputKind::Auxiliary("result-projection".to_owned()),
                result_projection,
            ),
        ],
        requested_outputs: vec![LoweringOutputRequest {
            role: PACKAGE_ROLE.to_owned(),
            kind: LoweringOutputKind::GeneratedArtifact,
            domain: PACKAGE_DOMAIN.to_owned(),
        }],
        limits: ResponseLimitsV1 {
            max_output_count: 1,
            max_diagnostic_count: 0,
            max_total_response_bytes: 16 * 1024,
        },
    }
}

fn core(names: FixtureNames<'_>) -> CanonicalValueV1 {
    owned_map([
        ("apiVersion", text("edict.core/v1")),
        ("coordinate", text(names.application)),
        (
            "intents",
            dynamic_map([(
                names.intent,
                owned_map([
                    ("input", text(format!("{}.Input", names.application))),
                    ("output", text(format!("{}.Output", names.application))),
                    (
                        "requiredOperationProfile",
                        text("continuum.profile.create/v1"),
                    ),
                    (
                        "body",
                        owned_map([
                            (
                                "locals",
                                CanonicalValueV1::Array(vec![owned_map([
                                    ("id", text("arg.0")),
                                    ("alphaName", text("input")),
                                    ("type", text(format!("{}.Input", names.application))),
                                ])]),
                            ),
                            (
                                "nodes",
                                CanonicalValueV1::Array(vec![owned_map([
                                    ("kind", text("effect")),
                                    (
                                        "input",
                                        owned_map([
                                            ("kind", text("local")),
                                            (
                                                "ref",
                                                owned_map([
                                                    ("id", text("arg.0")),
                                                    ("alphaName", text("input")),
                                                    (
                                                        "type",
                                                        text(format!(
                                                            "{}.Input",
                                                            names.application
                                                        )),
                                                    ),
                                                ]),
                                            ),
                                        ]),
                                    ),
                                    (
                                        "effect",
                                        text(format!("{}.{}", names.alias, names.effect_member)),
                                    ),
                                    (
                                        "obstructionMap",
                                        dynamic_map([(
                                            names.failure,
                                            owned_map([(
                                                "value",
                                                owned_map([(
                                                    "callee",
                                                    text(format!(
                                                        "{}.{}",
                                                        names.alias,
                                                        names
                                                            .obstruction
                                                            .rsplit_once('.')
                                                            .expect(
                                                                "fixture obstruction has a member",
                                                            )
                                                            .1
                                                    )),
                                                )]),
                                            )]),
                                        )]),
                                    ),
                                ])]),
                            ),
                        ]),
                    ),
                ]),
            )]),
        ),
    ])
}

fn digest_review(bytes: &[u8]) -> String {
    let mut value = String::from("sha256:");
    for byte in bytes {
        use std::fmt::Write as _;
        write!(value, "{byte:02x}").expect("writing to a String cannot fail");
    }
    value
}

fn exports(names: FixtureNames<'_>) -> CanonicalValueV1 {
    owned_map([(
        "effects",
        CanonicalValueV1::Array(vec![owned_map([
            ("coordinate", text(names.effect)),
            ("executionClass", text("runtime")),
            (
                "effectFailures",
                dynamic_map([(
                    names.failure,
                    owned_map([("authorityClass", text("domainMappable"))]),
                )]),
            ),
        ])]),
    )])
}

fn configuration(names: FixtureNames<'_>) -> CanonicalValueV1 {
    configuration_with_fields(names, "key", "value")
}

const CAS_PROGRAM_KIND: &str = "anchored-node-attachment-compare-and-set/v1";

fn cas_configuration(names: FixtureNames<'_>) -> CanonicalValueV1 {
    let CanonicalValueV1::Map(mut entries) = configuration(names) else {
        panic!("configuration map");
    };
    for (key, value) in &mut entries {
        if key == &text("programKind") {
            *value = text(CAS_PROGRAM_KIND);
        }
        if key == &text("invocationBinding") {
            let CanonicalValueV1::Map(bindings) = value else {
                panic!("binding map");
            };
            bindings.push((text("expectedValueDigestField"), text("expected")));
        }
    }
    CanonicalValueV1::Map(entries)
}

fn is_compare_and_set(configuration: &CanonicalValueV1) -> bool {
    let CanonicalValueV1::Map(entries) = configuration else {
        return false;
    };
    entries
        .iter()
        .any(|(key, value)| key == &text("programKind") && value == &text(CAS_PROGRAM_KIND))
}

fn cas_profile_value(value: CanonicalValueV1) -> CanonicalValueV1 {
    match value {
        CanonicalValueV1::Text(text_value) => text(match text_value.as_str() {
            "continuum.profile.create/v1" => "continuum.profile.write/v1",
            "echo.dpo@1.anchored-node-attachment-create-if-absent" => {
                "echo.dpo@1.anchored-node-attachment-compare-and-set"
            }
            "create" => "replace",
            _ => return CanonicalValueV1::Text(text_value),
        }),
        CanonicalValueV1::Map(entries) => CanonicalValueV1::Map(
            entries
                .into_iter()
                .map(|(key, value)| (key, cas_profile_value(value)))
                .collect(),
        ),
        CanonicalValueV1::Array(values) => {
            CanonicalValueV1::Array(values.into_iter().map(cas_profile_value).collect())
        }
        other => other,
    }
}

fn configuration_with_fields(
    names: FixtureNames<'_>,
    node_key_field: &str,
    replacement_field: &str,
) -> CanonicalValueV1 {
    owned_map([
        (
            "apiVersion",
            text("echo.operation-lowering-configuration/v1"),
        ),
        (
            "programKind",
            text("anchored-node-attachment-create-if-absent/v1"),
        ),
        ("requiredNodeTypeProfile", text(names.node_type)),
        ("requiredAttachmentTypeProfile", text(names.attachment_type)),
        ("maxReplacementBytes", integer(256)),
        ("authorityProfile", text(names.authority)),
        (
            "budgetCeiling",
            owned_map([
                ("steps", integer(16)),
                ("readBytes", integer(64)),
                ("writeBytes", integer(320)),
            ]),
        ),
        (
            "invocationBinding",
            owned_map([
                ("nodeKeyField", text(node_key_field)),
                ("replacementField", text(replacement_field)),
                ("nodeIdDerivation", text("sha256-utf8/v1")),
                ("warpIdSource", text("action-lane/v1")),
            ]),
        ),
    ])
}

fn adapter(names: FixtureNames<'_>, configuration: &BoundArtifact) -> CanonicalValueV1 {
    owned_map([
        ("apiVersion", text("edict.lawpack-adapter/v1")),
        ("class", text("declarative")),
        (
            "effectImplementations",
            dynamic_map([(
                names.effect,
                owned_map([
                    ("targetIntrinsic", text(TARGET_INTRINSIC)),
                    (
                        "targetConfiguration",
                        resource_ref(&configuration.reference),
                    ),
                    ("writeClass", text("create")),
                    (
                        "failureMappings",
                        dynamic_map([(names.failure, text(PRECONDITION_MISMATCH))]),
                    ),
                ]),
            )]),
        ),
    ])
}

fn lawpack(
    names: FixtureNames<'_>,
    exports: &BoundArtifact,
    adapter: &BoundArtifact,
    target_profile: &BoundArtifact,
) -> CanonicalValueV1 {
    owned_map([
        ("apiVersion", text("edict.lawpack/v1")),
        ("id", text(names.lawpack_id)),
        ("version", text(names.lawpack_version)),
        ("exports", owner_resource_ref(exports)),
        (
            "targetAdapters",
            CanonicalValueV1::Array(vec![owned_map([
                ("adapter", owner_resource_ref(adapter)),
                (
                    "acceptedTargetProfile",
                    resource_ref(&target_profile.reference),
                ),
            ])]),
        ),
    ])
}

fn owner_resource_ref(artifact: &BoundArtifact) -> CanonicalValueV1 {
    let value =
        decode_canonical_cbor_v1(&artifact.artifact.bytes).expect("owner artifact is canonical");
    let digest = digest_canonical_value_bytes_v1(&artifact.reference.coordinate, &value)
        .expect("owner-framed digest is computable");
    owned_map([
        ("id", text(&artifact.reference.coordinate)),
        (
            "digest",
            CanonicalValueV1::Array(vec![
                text("sha256"),
                CanonicalValueV1::Bytes(digest.to_vec()),
            ]),
        ),
    ])
}

fn target_ir(
    names: FixtureNames<'_>,
    core: &BoundArtifact,
    lawpack: &BoundArtifact,
    target_profile: &BoundArtifact,
) -> CanonicalValueV1 {
    owned_map([
        ("kind", text("targetIrArtifact")),
        ("domain", text("echo.span-ir/v1")),
        ("targetProfile", resource_ref(&target_profile.reference)),
        ("sourceCoreCoordinate", text(names.application)),
        (
            "semanticClosure",
            owned_map([
                ("sourceCore", resource_ref(&core.reference)),
                (
                    "lawpacks",
                    CanonicalValueV1::Array(vec![resource_ref(&lawpack.reference)]),
                ),
            ]),
        ),
        (
            "intents",
            dynamic_map([(
                names.intent,
                owned_map([
                    ("operationProfile", text("continuum.profile.create/v1")),
                    (
                        "steps",
                        CanonicalValueV1::Array(vec![owned_map([
                            ("id", text("step.0")),
                            ("targetIntrinsic", text(TARGET_INTRINSIC)),
                            (
                                "obstructionFailures",
                                CanonicalValueV1::Array(vec![text(PRECONDITION_MISMATCH)]),
                            ),
                        ])]),
                    ),
                ]),
            )]),
        ),
    ])
}

fn result_projection(names: FixtureNames<'_>) -> CanonicalValueV1 {
    result_projection_with_max_output(names, 512)
}

fn result_projection_with_max_output(
    names: FixtureNames<'_>,
    max_output_bytes: u64,
) -> CanonicalValueV1 {
    result_projection_with_binding_fields_and_max_output(names, "key", "value", max_output_bytes)
}

fn result_projection_with_binding_fields(
    names: FixtureNames<'_>,
    node_key_field: &str,
    replacement_field: &str,
) -> CanonicalValueV1 {
    result_projection_with_binding_fields_and_max_output(
        names,
        node_key_field,
        replacement_field,
        512,
    )
}

fn result_projection_with_binding_fields_and_max_output(
    names: FixtureNames<'_>,
    node_key_field: &str,
    replacement_field: &str,
    max_output_bytes: u64,
) -> CanonicalValueV1 {
    owned_map([
        ("schema", text("edict.result-projection/v1")),
        (
            "operationCoordinate",
            text(format!("{}.{}", names.application, names.intent)),
        ),
        ("outputType", text(format!("{}.Output", names.application))),
        ("maxOutputBytes", integer(max_output_bytes)),
        (
            "expression",
            owned_map([
                ("kind", text("record")),
                (
                    "fields",
                    dynamic_map([
                        (
                            "first",
                            projection_source(
                                owned_map([
                                    ("kind", text("capabilityResult")),
                                    ("stepId", text("step.0")),
                                ]),
                                [node_key_field],
                            ),
                        ),
                        (
                            "second",
                            projection_source(
                                owned_map([("kind", text("applicationInput"))]),
                                [replacement_field],
                            ),
                        ),
                    ]),
                ),
            ]),
        ),
    ])
}

fn runtime_result_expression() -> CanonicalValueV1 {
    owned_map([
        ("kind", text("record")),
        (
            "fields",
            dynamic_map([
                (
                    "first",
                    projection_source(owned_map([("kind", text("applicationInput"))]), ["key"]),
                ),
                (
                    "second",
                    projection_source(owned_map([("kind", text("applicationInput"))]), ["value"]),
                ),
            ]),
        ),
    ])
}

fn result_projection_with_fields(names: FixtureNames<'_>, field_count: usize) -> CanonicalValueV1 {
    let fields = (0..field_count)
        .map(|index| {
            (
                format!("field-{index:03}"),
                projection_source(owned_map([("kind", text("applicationInput"))]), ["value"]),
            )
        })
        .collect::<Vec<_>>();
    owned_map([
        ("schema", text("edict.result-projection/v1")),
        (
            "operationCoordinate",
            text(format!("{}.{}", names.application, names.intent)),
        ),
        ("outputType", text(format!("{}.Output", names.application))),
        ("maxOutputBytes", integer(65_536)),
        (
            "expression",
            owned_map([
                ("kind", text("record")),
                (
                    "fields",
                    dynamic_map(
                        fields
                            .iter()
                            .map(|(name, expression)| (name.as_str(), expression.clone())),
                    ),
                ),
            ]),
        ),
    ])
}

fn result_projection_with_field_order(
    names: FixtureNames<'_>,
    field_names: &[&str],
) -> CanonicalValueV1 {
    owned_map([
        ("schema", text("edict.result-projection/v1")),
        (
            "operationCoordinate",
            text(format!("{}.{}", names.application, names.intent)),
        ),
        ("outputType", text(format!("{}.Output", names.application))),
        ("maxOutputBytes", integer(512)),
        (
            "expression",
            owned_map([
                ("kind", text("record")),
                (
                    "fields",
                    dynamic_map(field_names.iter().map(|name| {
                        (
                            *name,
                            projection_source(
                                owned_map([("kind", text("applicationInput"))]),
                                ["value"],
                            ),
                        )
                    })),
                ),
            ]),
        ),
    ])
}

fn projection_source<const N: usize>(
    source: CanonicalValueV1,
    path: [&str; N],
) -> CanonicalValueV1 {
    owned_map([
        ("kind", text("source")),
        ("source", source),
        (
            "path",
            CanonicalValueV1::Array(path.into_iter().map(text).collect()),
        ),
    ])
}

fn replace_projection(request: &mut LoweringRequestV1, value: CanonicalValueV1) {
    let input = request
        .semantic_inputs
        .iter_mut()
        .find(|input| input.kind == SemanticInputKind::Auxiliary("result-projection".to_owned()))
        .expect("fixture carries the compiler result projection");
    let coordinate = input.artifact.reference.coordinate.clone();
    input.artifact = bound(
        &coordinate,
        RESULT_PROJECTION_DOMAIN,
        canonical_bytes(&value),
    );
}

fn expected_package(
    request: &LoweringRequestV1,
    names: FixtureNames<'_>,
) -> ExecutableOperationPackage {
    expected_package_for(request, names, false)
}

fn expected_package_for(
    request: &LoweringRequestV1,
    names: FixtureNames<'_>,
    compare_and_set: bool,
) -> ExecutableOperationPackage {
    let input = |kind: &SemanticInputKind| {
        &request
            .semantic_inputs
            .iter()
            .find(|input| &input.kind == kind)
            .expect("fixture semantic input exists")
            .artifact
    };
    let source = input(&SemanticInputKind::Auxiliary("edict-source".to_owned()));
    let exports = input(&SemanticInputKind::Auxiliary("lawpack-exports".to_owned()));
    let lawpack = input(&SemanticInputKind::Lawpack);
    let target_ir = input(&SemanticInputKind::Auxiliary("target-ir".to_owned()));
    let result_projection = input(&SemanticInputKind::Auxiliary(
        "result-projection".to_owned(),
    ));
    let core_identity = hash(&request.core.reference.digest);
    let node_type = TypeId(profile_digest(names.node_type));
    let attachment_type = TypeId(profile_digest(names.attachment_type));
    let package = ExecutableOperationPackage::new(
        format!("{}.{}", names.application, names.intent),
        names.obstruction,
        EchoOperationSemanticClosure::new(
            hash(&source.reference.digest),
            core_identity,
            core_identity,
            hash(&target_ir.reference.digest),
            &exports.reference.coordinate,
            hash(&exports.reference.digest),
            &lawpack.reference.coordinate,
            hash(&lawpack.reference.digest),
        ),
        if compare_and_set {
            echo_operation_target_profile_identity_v1()
        } else {
            echo_operation_create_if_absent_target_profile_identity_v1()
        },
        profile_digest(names.authority),
        EchoOperationBudgetV1::new(16, 64, 320),
        if compare_and_set {
            EchoOperationProgram::anchored_node_attachment_compare_and_set(
                node_type,
                attachment_type,
                256,
            )
        } else {
            EchoOperationProgram::anchored_node_attachment_create_if_absent(
                node_type,
                attachment_type,
                256,
            )
        },
    );
    let artifact_bytes = result_projection.artifact.bytes.clone();
    let artifact_identity = hash(&result_projection.reference.digest);
    let key_path = vec!["key".to_owned()];
    let replacement_path = vec!["value".to_owned()];
    let expression = canonical_bytes(&runtime_result_expression());
    if compare_and_set {
        package.with_compare_and_set_application_result_projection(
            artifact_bytes,
            artifact_identity,
            key_path,
            replacement_path,
            vec!["expected".to_owned()],
            &expression,
        )
    } else {
        package.with_application_result_projection(
            artifact_bytes,
            artifact_identity,
            key_path,
            replacement_path,
            &expression,
        )
    }
    .expect("the independent package model accepts the fixture projection")
}

fn semantic_input(role: &str, kind: SemanticInputKind, artifact: BoundArtifact) -> SemanticInput {
    SemanticInput {
        role: role.to_owned(),
        kind,
        artifact,
    }
}

fn bound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> BoundArtifact {
    let value = decode_canonical_cbor_v1(&bytes).expect("fixture is canonical");
    let digest =
        digest_canonical_value_bytes_v1(domain, &value).expect("fixture identity is computable");
    BoundArtifact {
        reference: ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: Digest {
                algorithm: DigestAlgorithm::Sha256,
                bytes: digest.to_vec(),
            },
        },
        artifact: Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

fn resource_ref(reference: &ResourceRef) -> CanonicalValueV1 {
    owned_map([
        ("id", text(&reference.coordinate)),
        (
            "digest",
            CanonicalValueV1::Array(vec![
                text("sha256"),
                CanonicalValueV1::Bytes(reference.digest.bytes.clone()),
            ]),
        ),
    ])
}

fn canonical_bytes(value: &CanonicalValueV1) -> Vec<u8> {
    encode_canonical_cbor_v1(value).expect("fixture is canonical")
}

fn owned_map<const N: usize>(entries: [(&str, CanonicalValueV1); N]) -> CanonicalValueV1 {
    dynamic_map(entries)
}

fn dynamic_map<'a>(
    entries: impl IntoIterator<Item = (&'a str, CanonicalValueV1)>,
) -> CanonicalValueV1 {
    let mut entries = entries
        .into_iter()
        .map(|(key, value)| (text(key), value))
        .collect::<Vec<_>>();
    entries.sort_by_cached_key(|(key, _)| canonical_bytes(key));
    CanonicalValueV1::Map(entries)
}

fn text(value: impl Into<String>) -> CanonicalValueV1 {
    CanonicalValueV1::Text(value.into())
}

fn integer(value: u64) -> CanonicalValueV1 {
    CanonicalValueV1::Integer(i128::from(value))
}

fn hash(digest: &Digest) -> [u8; 32] {
    digest
        .bytes
        .as_slice()
        .try_into()
        .expect("fixture digest is 32 bytes")
}

fn profile_digest(label: &str) -> [u8; 32] {
    let mut hasher = Hasher::new();
    hasher.update(b"echo:operation-profile:v1\0");
    hasher.update(&(label.len() as u64).to_le_bytes());
    hasher.update(label.as_bytes());
    hasher.finalize().into()
}

fn text_field<'a>(value: &'a CanonicalValueV1, field: &str) -> Option<&'a str> {
    let CanonicalValueV1::Map(entries) = value else {
        return None;
    };
    entries.iter().find_map(|(key, value)| {
        if key == &text(field) {
            let CanonicalValueV1::Text(value) = value else {
                return None;
            };
            Some(value.as_str())
        } else {
            None
        }
    })
}

fn map_value<'a>(value: &'a CanonicalValueV1, field: &str) -> &'a CanonicalValueV1 {
    let CanonicalValueV1::Map(entries) = value else {
        panic!("expected canonical map");
    };
    entries
        .iter()
        .find_map(|(key, value)| (key == &text(field)).then_some(value))
        .unwrap_or_else(|| panic!("missing map field {field}"))
}

fn bytes_value<const N: usize>(value: &CanonicalValueV1, field: &str) -> [u8; N] {
    bytes_slice(value, field)
        .try_into()
        .unwrap_or_else(|_| panic!("field {field} has the wrong byte length"))
}

fn bytes_slice<'a>(value: &'a CanonicalValueV1, field: &str) -> &'a [u8] {
    let CanonicalValueV1::Bytes(bytes) = map_value(value, field) else {
        panic!("field {field} is not bytes");
    };
    bytes
}

fn closure_source_artifact(source: &SemanticInput) -> BoundArtifact {
    let value = decode_canonical_cbor_v1(&source.artifact.artifact.bytes).expect("legacy bytes");
    let digest = digest_canonical_value_bytes_v1("edict.source/v1", &value).expect("unit digest");
    let closure = owned_map([
        ("apiVersion", text("edict.source-closure/v1")),
        ("root", text(ALPHA.application)),
        (
            "modules",
            dynamic_map([(
                ALPHA.application,
                owned_map([
                    ("source", value),
                    (
                        "digest",
                        CanonicalValueV1::Array(vec![
                            text("sha256"),
                            CanonicalValueV1::Bytes(digest.to_vec()),
                        ]),
                    ),
                ]),
            )]),
        ),
    ]);

    bound(
        ALPHA.application,
        "edict.source-closure/v1",
        encode_canonical_cbor_v1(&closure).expect("canonical closure"),
    )
}

#[test]
fn source_closure_input_binds_the_exact_new_source_identity() {
    let mut request = fixture_request(ALPHA);
    let source = request
        .semantic_inputs
        .iter_mut()
        .find(|input| input.kind == SemanticInputKind::Auxiliary("edict-source".into()))
        .expect("legacy source");
    let artifact = closure_source_artifact(source);
    source.kind = SemanticInputKind::Auxiliary("edict-source-closure".into());
    source.artifact = artifact;
    let expected = source.artifact.reference.digest.bytes.clone();
    let result = lower(request).expect("explicit source-closure input must lower");
    let package = decode_canonical_cbor_v1(&result.outputs[0].artifact.bytes).expect("package");
    assert_eq!(
        map_value(
            map_value(&package, "semantic_closure"),
            "edict_source_identity"
        ),
        &CanonicalValueV1::Bytes(expected)
    );
}

#[test]
fn source_artifact_forms_refuse_relabelling_and_ambiguous_inputs() {
    for case in [
        "legacy-as-closure",
        "closure-as-legacy",
        "bytes-under-closure-domain",
        "both-forms",
    ] {
        let mut request = fixture_request(ALPHA);
        let index = request
            .semantic_inputs
            .iter()
            .position(|input| input.kind == SemanticInputKind::Auxiliary("edict-source".into()))
            .expect("source input");
        let original = request.semantic_inputs[index].clone();
        let closure = closure_source_artifact(&original);
        match case {
            "legacy-as-closure" => {
                request.semantic_inputs[index].kind =
                    SemanticInputKind::Auxiliary("edict-source-closure".into());
            }
            "closure-as-legacy" => request.semantic_inputs[index].artifact = closure,
            "bytes-under-closure-domain" => {
                request.semantic_inputs[index].kind =
                    SemanticInputKind::Auxiliary("edict-source-closure".into());
                request.semantic_inputs[index].artifact = bound(
                    ALPHA.application,
                    "edict.source-closure/v1",
                    original.artifact.artifact.bytes,
                );
            }
            "both-forms" => {
                let configuration = request
                    .semantic_inputs
                    .iter()
                    .position(|input| {
                        input.kind == SemanticInputKind::Auxiliary("target-configuration".into())
                    })
                    .expect("configuration input");
                request.semantic_inputs[configuration] = semantic_input(
                    "other-source",
                    SemanticInputKind::Auxiliary("edict-source-closure".into()),
                    closure,
                );
                assert_eq!(request.semantic_inputs.len(), 7);
            }
            _ => unreachable!(),
        }
        let error =
            lower(request).expect_err("source forms cannot be silently relabelled or combined");
        let expected = if case == "bytes-under-closure-domain" {
            echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact
        } else {
            echo_edict_provider_lowerer::ProviderRefusalKind::UnsupportedSemantics
        };
        assert_eq!(error.kind, expected, "{case}");
        if case == "both-forms" {
            assert!(
                error.diagnostics.iter().any(|diagnostic| diagnostic.message
                    == "unsupported semantics: multiple source artifact forms are ambiguous"),
                "{error:?}"
            );
        }
    }
}

/// Adds `semanticBound` (C008 Table 55's value for the retained read) to every
/// intent of the request's target IR and re-identifies it, so a refusal is
/// not a pin mismatch.
fn with_semantic_bound(mut request: LoweringRequestV1) -> LoweringRequestV1 {
    let input = request
        .semantic_inputs
        .iter_mut()
        .find(|input| input.artifact.artifact.domain == "edict.target-ir.artifact/v1")
        .expect("target IR input");
    let mut target =
        decode_canonical_cbor_v1(&input.artifact.artifact.bytes).expect("canonical target IR");
    let CanonicalValueV1::Map(fields) = &mut target else {
        panic!("target IR map")
    };
    let (_, CanonicalValueV1::Map(intents)) = fields
        .iter_mut()
        .find(|(key, _)| key == &text("intents"))
        .expect("intents")
    else {
        panic!("intents map")
    };
    for (_, intent) in intents.iter_mut() {
        let CanonicalValueV1::Map(entries) = intent else {
            panic!("intent map")
        };
        entries.push((
            text("semanticBound"),
            owned_map([
                ("tariff", text("ambyte-tariff/2")),
                ("units", CanonicalValueV1::Integer(1_048_584)),
            ]),
        ));
    }
    input.artifact = bound(
        &input.artifact.reference.coordinate,
        "edict.target-ir.artifact/v1",
        canonical_bytes(&target),
    );
    request.limits.max_diagnostic_count = 8;
    request
}

/// Ruling C015 rule 11: a fixed or pure intent under `echo.dpo@1` carrying
/// `semanticBound` is refused as `InvalidSemanticArtifact`,
/// `echo.provider.semantic-bound-unexpected`, subject `semanticBound`. The
/// controls without the field lower.
#[test]
fn semantic_bound_in_fixed_and_pure_intents_is_unexpected() {
    for (kind, request) in [
        ("fixed", fixture_request(ALPHA)),
        ("pure", pure_fixture_request(ALPHA)),
    ] {
        lower(request.clone()).unwrap_or_else(|refusal| panic!("{kind} control: {refusal:?}"));
        let refusal = lower(with_semantic_bound(request)).expect_err(kind);
        assert_eq!(
            refusal.kind,
            echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact,
            "{kind}: {refusal:?}"
        );
        assert_eq!(refusal.subject.as_deref(), Some("semanticBound"), "{kind}");
        assert!(
            refusal
                .diagnostics
                .iter()
                .any(|d| d.code == "echo.provider.semantic-bound-unexpected"),
            "{kind}: {refusal:?}"
        );
    }
}
