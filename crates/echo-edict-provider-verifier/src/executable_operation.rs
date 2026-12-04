// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Independent verification for generic bounded executable-operation packages.

mod bounded_read;
mod capabilities;
pub(crate) mod effect_program;
mod effect_verification;
use echo_edict_pure::core_cost::record_type;
use echo_edict_pure::intrinsic_names;
mod source_functions;
mod source_modules;

use std::collections::BTreeSet;

use blake3::Hasher;
use echo_edict_canonical::{
    digest_canonical_value_bytes_v1, encode_canonical_cbor_v1, CanonicalValueV1,
};

use super::{
    array_field, as_map, as_text, canonical_sorted_map, canonical_text, invalid_artifact,
    map_field, resource_ref_value, text_field, validate_binding, validate_target_profile, Artifact,
    BoundArtifact, Diagnostic, DiagnosticSeverity, DigestAlgorithm, ProviderRefusalKind,
    ProviderRefusalV1, SemanticInput, SemanticInputKind, VerificationOutputArtifact,
    VerificationOutputKind, VerificationRequestV1, VerificationSuccessV1,
};

const CORE_DOMAIN: &str = "edict.core.module/v1";
const CORE_ABI: &str = "edict.core/v1";
const SOURCE_DOMAIN: &str = "edict.source/v1";
const SOURCE_CLOSURE_DOMAIN: &str = "edict.source-closure/v1";
const LAWPACK_DOMAIN: &str = "edict.lawpack/v1";
const EXPORTS_DOMAIN: &str = "edict.lawpack-exports/v1";
const ADAPTER_DOMAIN: &str = "edict.lawpack-adapter/v1";
const ADAPTER_ABI: &str = "edict.lawpack-adapter/v1";
const CONFIGURATION_DOMAIN: &str = "echo.operation-lowering-configuration/v1";
const CONFIGURATION_ABI: &str = "echo.operation-lowering-configuration/v1";
const TARGET_IR_DOMAIN: &str = "edict.target-ir.artifact/v1";
const TARGET_IR_COORDINATE: &str = "echo.span-ir/v1";
const TARGET_IR_PAYLOAD_DOMAIN: &str = "echo.span-ir/v1";
const RESULT_PROJECTION_DOMAIN: &str = "edict.result-projection.artifact/v1";
const RESULT_PROJECTION_ABI: &str = "edict.result-projection/v1";
const PACKAGE_DOMAIN: &str = "echo.operation-package/v1";
const PACKAGE_COORDINATE: &str = "executable-operation-package.echo";
const EXECUTABLE_SUBJECT_DOMAIN: &str = "echo.executable-subject/v1";
const EXECUTABLE_SUBJECT_COORDINATE: &str = "echo.executable-subject/v1";
const REPORT_DOMAIN: &str = "echo.operation-package-verifier-report/v1";
const REPORT_ROLE: &str = "verifier-report.echo-operation";
const REPORT_ABI: &str = "echo.operation-package-verifier-report/v1";

const PURE_PROGRAM_KIND: &str = "compiler-produced-bounded-pure/v1";
const PURE_PROGRAM_SCHEMA: &str = "echo.compiler-produced-pure-program/v1";
const PURE_INTERPRETER_PROFILE: &str =
    "echo.operation-interpreter.compiler-produced-bounded-pure/v1";
const PURE_AUTHORITY_PROFILE: &str = "echo.operation.authority.no-effects/v1";
const PURE_FOOTPRINT_CONTRACT: &str = "echo.operation.footprint.empty/v1";

const TARGET_INTRINSIC: &str = "echo.dpo@1.anchored-node-attachment-create-if-absent";
const OPERATION_PROFILE: &str = "continuum.profile.create/v1";
const PROGRAM_KIND: &str = "anchored-node-attachment-create-if-absent/v1";
const PROGRAM_SCHEMA: &str = "echo.operation-program/v1";
const PACKAGE_SCHEMA: &str = "echo.operation-package/v1";
const INTERPRETER_PROFILE: &str = "echo.operation-interpreter/v1";
const INTRINSIC_PROFILE: &str = "echo.operation-attachment-algebra/v1";
const INPUT_SCHEMA: &str = "echo.operation.input.anchored-node-alpha-create-if-absent/v1";
const RESULT_SCHEMA: &str = "echo.operation.result.anchored-node-alpha-create-if-absent/v1";
const OBSTRUCTION_SCHEMA: &str =
    "echo.operation.obstruction.anchored-node-alpha-create-if-absent/v1";
const RESULT_INTERPRETATION: &str =
    "echo.operation.result-interpretation.anchored-node-alpha-create-if-absent/v1";
const OBSTRUCTION_INTERPRETATION: &str =
    "echo.operation.obstruction-interpretation.anchored-node-alpha-create-if-absent/v1";
const APPLICATION_BASIS_SCHEMA: &str =
    "echo.operation.basis.anchored-node-alpha-create-if-absent/v1";
const EVALUATION_BASIS_SCHEMA: &str = "echo.operation.evaluation-basis/v1";
const FOOTPRINT_CONTRACT: &str = "anchored-node-alpha-create-if-absent-exact/v1";
const TARGET_PROFILE: &str = "echo.operation-target.anchored-node-alpha-create-if-absent/v1";
const PRECONDITION_MISMATCH: &str = "echo.executable-operation/precondition-mismatch/v1";
pub(super) const MAX_RESULT_PROJECTION_NODES: usize = 256;
pub(super) const MAX_RESULT_PROJECTION_PATH_SEGMENTS: usize = 32;
pub(super) const MAX_RESULT_PROJECTION_TEXT_BYTES: usize = 1_024;
const MAX_RESULT_PROJECTION_ARTIFACT_BYTES: usize = 64 * 1_024;
const MAX_APPLICATION_RESULT_BYTES: u64 = 64 * 1_024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OperationProgram {
    Create,
    CompareAndSet,
}

impl OperationProgram {
    const fn select(self, create: &'static str, cas: &'static str) -> &'static str {
        match self {
            Self::Create => create,
            Self::CompareAndSet => cas,
        }
    }
    const fn write_class(self) -> &'static str {
        self.select("create", "replace")
    }
    const fn kind(self) -> &'static str {
        self.select(PROGRAM_KIND, "anchored-node-attachment-compare-and-set/v1")
    }
    const fn operation_profile(self) -> &'static str {
        self.select(OPERATION_PROFILE, "continuum.profile.write/v1")
    }
    const fn intrinsic(self) -> &'static str {
        self.select(
            TARGET_INTRINSIC,
            "echo.dpo@1.anchored-node-attachment-compare-and-set",
        )
    }
    const fn input_schema(self) -> &'static str {
        self.select(
            INPUT_SCHEMA,
            "echo.operation.input.anchored-node-alpha-cas/v1",
        )
    }
    const fn result_schema(self) -> &'static str {
        self.select(
            RESULT_SCHEMA,
            "echo.operation.result.anchored-node-alpha-cas/v1",
        )
    }
    const fn obstruction_schema(self) -> &'static str {
        self.select(
            OBSTRUCTION_SCHEMA,
            "echo.operation.obstruction.anchored-node-alpha-cas/v1",
        )
    }
    const fn result_interpretation(self) -> &'static str {
        self.select(
            RESULT_INTERPRETATION,
            "echo.operation.result-interpretation.anchored-node-alpha-cas/v1",
        )
    }
    const fn obstruction_interpretation(self) -> &'static str {
        self.select(
            OBSTRUCTION_INTERPRETATION,
            "echo.operation.obstruction-interpretation.anchored-node-alpha-cas/v1",
        )
    }
    const fn basis_schema(self) -> &'static str {
        self.select(
            APPLICATION_BASIS_SCHEMA,
            "echo.operation.basis.anchored-node-alpha/v1",
        )
    }
    const fn footprint(self) -> &'static str {
        self.select(FOOTPRINT_CONTRACT, "anchored-node-alpha-exact/v1")
    }
    const fn target_profile(self) -> &'static str {
        self.select(
            TARGET_PROFILE,
            "echo.operation-target.anchored-node-alpha-cas/v1",
        )
    }
}

#[derive(Clone, Copy)]
struct ProgramConfiguration<'a> {
    program: OperationProgram,
    expected_value_digest_field: Option<&'a str>,
    authority_profile: &'a str,
    required_node_type_profile: &'a str,
    required_attachment_type_profile: &'a str,
    max_replacement_bytes: u64,
    steps: u64,
    read_bytes: u64,
    write_bytes: u64,
    node_key_field: &'a str,
    replacement_field: &'a str,
    key_max_scalars: Option<u64>,
}

struct ApplicationIntent<'a> {
    program: OperationProgram,
    name: &'a str,
    operation_coordinate: String,
    obstruction_coordinate: &'a str,
    effect_coordinate: &'a str,
    failure_name: &'a str,
}

struct ClosureInputs<'a> {
    adapter: &'a SemanticInput,
    package: &'a SemanticInput,
    exports: &'a SemanticInput,
    lawpack: &'a SemanticInput,
    source: &'a SemanticInput,
    configuration: &'a SemanticInput,
    result_projection: &'a SemanticInput,
}

struct ResultProjectionPlan {
    runtime_expression: CanonicalValueV1,
    node_key_path: Vec<String>,
    replacement_path: Vec<String>,
}

pub(super) fn is_requested(request: &VerificationRequestV1) -> bool {
    request
        .requested_outputs
        .iter()
        .any(|output| output.role == REPORT_ROLE || output.domain == REPORT_DOMAIN)
        || request.semantic_inputs.iter().any(|input| {
            input.kind == SemanticInputKind::Auxiliary("executable-operation-package".to_owned())
        })
}

pub(super) fn verify(
    request: &VerificationRequestV1,
    recomputed: &mut Option<echo_edict_semantic_bound::SemanticBound>,
) -> Result<VerificationSuccessV1, ProviderRefusalV1> {
    let profile = validate_target_profile(&request.target_profile)?;
    validate_requested_output(request)?;
    let core = validate_bound(&request.core, CORE_DOMAIN)?;
    let target_ir = validate_bound(&request.target_ir, TARGET_IR_DOMAIN)?;
    let closure = select_closure(&request.semantic_inputs)?;

    let adapter = validate_bound(&closure.adapter.artifact, ADAPTER_DOMAIN)?;
    let package = validate_bound(&closure.package.artifact, PACKAGE_DOMAIN)?;
    let exports = validate_bound(&closure.exports.artifact, EXPORTS_DOMAIN)?;
    let lawpack = validate_bound(&closure.lawpack.artifact, LAWPACK_DOMAIN)?;
    let source = validate_bound(&closure.source.artifact, source_domain(closure.source)?)?;
    let configuration = validate_bound(&closure.configuration.artifact, CONFIGURATION_DOMAIN)?;
    let result_projection = validate_bound(
        &closure.result_projection.artifact,
        RESULT_PROJECTION_DOMAIN,
    )?;
    let source = validate_source(&source, closure.source, &request.core)?;

    if effect_verification::is_configuration(&configuration) {
        let bound = effect_verification::Bound {
            core: &core,
            target: &target_ir,
            exports: &exports,
            lawpack: &lawpack,
            adapter: &adapter,
            configuration: &configuration,
        };
        return effect_verification::verify(
            request,
            &closure,
            &bound,
            source_domain(closure.source)?,
        );
    }
    // `echo.dpo@2` exists only for authored effect programs.
    if profile != super::SelectedTargetProfile::Dpo {
        return Err(super::effect_profile_only(&request.target_profile));
    }

    if bounded_read::selected(&configuration) {
        return bounded_read::verify(request, &closure, recomputed);
    }

    if is_pure_configuration(&configuration) {
        return verify_compiler_produced_pure(
            request,
            &core,
            &target_ir,
            &closure,
            &package,
            &exports,
            &lawpack,
            &adapter,
            &configuration,
            &result_projection,
        );
    }

    let intent = validate_core(&core, &request.core)?;

    let semantic_effect =
        semantic_lawpack_member_coordinate(source, closure.lawpack, intent.effect_coordinate)?;
    let semantic_obstruction =
        semantic_lawpack_member_coordinate(source, closure.lawpack, intent.obstruction_coordinate)?;
    validate_exports(&exports, &intent, &semantic_effect)?;
    validate_lawpack(
        &lawpack,
        &exports,
        &adapter,
        closure.lawpack,
        closure.exports,
        closure.adapter,
        &request.target_profile,
    )?;
    validate_adapter(&adapter, closure.configuration, &intent, &semantic_effect)?;
    validate_target_ir(&target_ir, request, closure.lawpack, &intent)?;
    let configuration = validate_configuration(&configuration, &core, &intent)?;
    if configuration.program != intent.program {
        return Err(super::unsupported_semantics(
            "target-configuration.operation-profile",
            "target configuration program kind differs from the Core operation profile",
        ));
    }
    let result_projection = validate_result_projection(
        &result_projection,
        closure.result_projection,
        &target_ir,
        &intent,
        configuration,
    )?;
    let expected = encode_expected_package(
        request,
        &closure,
        &intent,
        &semantic_obstruction,
        configuration,
        &result_projection,
    )?;
    let actual = encode_canonical_cbor_v1(&package)
        .map_err(|_| invalid_artifact(PACKAGE_COORDINATE, "package could not be re-encoded"))?;

    let (outcome, diagnostics, diagnostic_bytes) = if actual == expected {
        ("accepted", Vec::new(), Vec::new())
    } else {
        let diagnostic = Diagnostic {
            code: "echo.verifier.executable-operation-package-mismatch".to_owned(),
            severity: DiagnosticSeverity::Error,
            message:
                "Executable package does not preserve the compiler and target-adapter relation"
                    .to_owned(),
            repair: None,
        };
        (
            "rejected",
            vec![diagnostic],
            b"echo.verifier.executable-operation-package-mismatch".to_vec(),
        )
    };
    let report = build_report(
        &closure.package.artifact.reference,
        &request.target_ir.reference,
        &closure.result_projection.artifact.reference,
        outcome,
        diagnostic_bytes,
    )?;
    let _ = request.limits;
    Ok(VerificationSuccessV1 {
        outputs: vec![VerificationOutputArtifact {
            role: REPORT_ROLE.to_owned(),
            kind: VerificationOutputKind::VerifierReport,
            artifact: Artifact {
                domain: REPORT_DOMAIN.to_owned(),
                bytes: report,
            },
            logical_path: None,
        }],
        diagnostics,
    })
}

#[allow(clippy::too_many_arguments)]
fn verify_compiler_produced_pure(
    request: &VerificationRequestV1,
    core: &CanonicalValueV1,
    target_ir: &CanonicalValueV1,
    closure: &ClosureInputs<'_>,
    package: &CanonicalValueV1,
    exports: &CanonicalValueV1,
    lawpack: &CanonicalValueV1,
    adapter: &CanonicalValueV1,
    configuration: &CanonicalValueV1,
    result_projection: &CanonicalValueV1,
) -> Result<VerificationSuccessV1, ProviderRefusalV1> {
    validate_pure_configuration(configuration)?;
    let (intent_name, intent, operation_coordinate) = validate_pure_core(core, &request.core)?;
    validate_pure_lawpack(
        lawpack,
        exports,
        adapter,
        closure,
        &request.target_profile,
        intent,
        request,
    )?;
    validate_pure_target_ir(target_ir, request, closure.lawpack, intent_name, intent)?;
    source_functions::validate(core, exports, false, 0)?;
    if !crate::pure_relation::preserves(intent, target_ir, intent_name) {
        return Err(super::unsupported_semantics(
            "target-ir.echo-pure-relation",
            "pure target IR does not preserve the Core pure relation",
        ));
    }
    validate_pure_result_projection(
        result_projection,
        closure.result_projection,
        target_ir,
        intent_name,
        &operation_coordinate,
    )?;
    if !crate::pure_projection::preserves(intent, target_ir, intent_name, result_projection) {
        return Err(super::unsupported_semantics(
            "result-projection.echo-pure-relation",
            "pure result projection does not preserve the Core result relation",
        ));
    }
    let expected =
        encode_expected_pure_package(request, closure, intent_name, intent, &operation_coordinate)?;
    let actual = encode_canonical_cbor_v1(package)
        .map_err(|_| invalid_artifact(PACKAGE_COORDINATE, "package could not be re-encoded"))?;
    let (outcome, diagnostics, diagnostic_bytes) = if actual == expected {
        ("accepted", Vec::new(), Vec::new())
    } else {
        let diagnostic = Diagnostic {
            code: "echo.verifier.executable-operation-package-mismatch".to_owned(),
            severity: DiagnosticSeverity::Error,
            message: "Executable package does not preserve the compiler and pure target relation"
                .to_owned(),
            repair: None,
        };
        (
            "rejected",
            vec![diagnostic],
            b"echo.verifier.executable-operation-package-mismatch".to_vec(),
        )
    };
    let report = build_report(
        &closure.package.artifact.reference,
        &request.target_ir.reference,
        &closure.result_projection.artifact.reference,
        outcome,
        diagnostic_bytes,
    )?;
    Ok(VerificationSuccessV1 {
        outputs: vec![VerificationOutputArtifact {
            role: REPORT_ROLE.to_owned(),
            kind: VerificationOutputKind::VerifierReport,
            artifact: Artifact {
                domain: REPORT_DOMAIN.to_owned(),
                bytes: report,
            },
            logical_path: None,
        }],
        diagnostics,
    })
}

fn is_pure_configuration(value: &CanonicalValueV1) -> bool {
    text_field(value, "apiVersion") == Some(CONFIGURATION_ABI)
        && text_field(value, "programKind") == Some(PURE_PROGRAM_KIND)
}

fn validate_pure_configuration(value: &CanonicalValueV1) -> Result<(), ProviderRefusalV1> {
    require_exact_fields(
        value,
        &["apiVersion", "programKind"],
        "target-configuration.echo-operation",
    )?;
    if is_pure_configuration(value) {
        Ok(())
    } else {
        Err(super::unsupported_semantics(
            "target-configuration.echo-operation",
            "target configuration is not the compiler-produced bounded pure program",
        ))
    }
}

fn validate_pure_core<'a>(
    value: &'a CanonicalValueV1,
    core: &BoundArtifact,
) -> Result<(&'a str, &'a CanonicalValueV1, String), ProviderRefusalV1> {
    capabilities::validate(value)?;
    let coordinate = required_nonempty_text(value, "coordinate", "core.echo-pure-operation")?;
    if text_field(value, "apiVersion") != Some(CORE_ABI) || coordinate != core.reference.coordinate
    {
        return Err(super::unsupported_semantics(
            "core.echo-pure-operation",
            "pure Core API version or coordinate differs from the bound Core",
        ));
    }
    let (intent_name, intent) =
        single_text_map_entry(required_map(value, "intents", "core.echo-pure-operation")?)
            .ok_or_else(|| {
                super::unsupported_semantics(
                    "core.echo-pure-operation",
                    "pure Core must declare exactly one text-named intent",
                )
            })?;
    required_nonempty_text(
        intent,
        "requiredOperationProfile",
        "core.echo-pure-operation",
    )?;
    required_map(intent, "coreEvaluationBudget", "core.echo-pure-operation")?;
    let body = required_map(intent, "body", "core.echo-pure-operation")?;
    if required_array(body, "nodes", "core.echo-pure-operation")?
        .iter()
        .any(|node| text_field(node, "kind") != Some("let"))
    {
        return Err(super::unsupported_semantics(
            "core.echo-pure-operation",
            "pure Core body may contain only let nodes",
        ));
    }
    Ok((intent_name, intent, format!("{coordinate}.{intent_name}")))
}

#[allow(clippy::too_many_arguments)]
fn validate_pure_lawpack(
    value: &CanonicalValueV1,
    exports_value: &CanonicalValueV1,
    adapter_value: &CanonicalValueV1,
    closure: &ClosureInputs<'_>,
    target_profile: &BoundArtifact,
    intent: &CanonicalValueV1,
    request: &VerificationRequestV1,
) -> Result<(), ProviderRefusalV1> {
    validate_compiler_lawpack(
        value,
        exports_value,
        adapter_value,
        closure,
        target_profile,
        intent,
        request,
    )?;
    let profiles = required_map(
        adapter_value,
        "operationProfiles",
        "adapter.echo-pure-operation",
    )?;
    let (_, profile) = single_text_map_entry(profiles).ok_or_else(|| {
        super::unsupported_semantics(
            "adapter.echo-pure-operation",
            "pure adapter must declare exactly one operation profile",
        )
    })?;
    if !required_array(profile, "semanticEffects", "adapter.echo-pure-operation")?.is_empty() {
        return Err(super::unsupported_semantics(
            "adapter.echo-pure-operation",
            "pure adapter operation profile declares semantic effects",
        ));
    }
    Ok(())
}

fn validate_compiler_lawpack(
    value: &CanonicalValueV1,
    exports_value: &CanonicalValueV1,
    adapter_value: &CanonicalValueV1,
    closure: &ClosureInputs<'_>,
    target_profile: &BoundArtifact,
    intent: &CanonicalValueV1,
    _request: &VerificationRequestV1,
) -> Result<(), ProviderRefusalV1> {
    let id = required_text(value, "id", "lawpack.echo-pure-operation")?;
    let version = required_text(value, "version", "lawpack.echo-pure-operation")?;
    if text_field(value, "apiVersion") != Some(LAWPACK_DOMAIN)
        || format!("{id}@{version}") != closure.lawpack.artifact.reference.coordinate
    {
        return Err(super::unsupported_semantics(
            "lawpack.echo-pure-operation",
            "compiler lawpack API version or id@version differs from the bound lawpack",
        ));
    }
    require_owner_resource_ref(
        required_map(value, "exports", "lawpack.echo-pure-operation")?,
        &closure.exports.artifact,
        exports_value,
        "lawpack.echo-pure-operation",
        "compiler lawpack exports reference",
    )?;
    let adapters = required_array(value, "targetAdapters", "lawpack.echo-pure-operation")?;
    let selected = adapters
        .iter()
        .find(|candidate| {
            required_map(
                candidate,
                "acceptedTargetProfile",
                "lawpack.echo-pure-operation",
            )
            .is_ok_and(|reference| resource_ref_matches(reference, target_profile))
        })
        .ok_or_else(|| {
            super::unsupported_semantics(
                "lawpack.echo-pure-operation",
                "compiler lawpack has no target adapter accepting the requested target profile",
            )
        })?;
    require_owner_resource_ref(
        required_map(selected, "adapter", "lawpack.echo-pure-operation")?,
        &closure.adapter.artifact,
        adapter_value,
        "lawpack.echo-pure-operation",
        "compiler lawpack target adapter reference",
    )?;
    if text_field(adapter_value, "apiVersion") != Some(ADAPTER_ABI)
        || text_field(adapter_value, "class") != Some("declarative")
    {
        return Err(super::unsupported_semantics(
            "adapter.echo-pure-operation",
            "compiler adapter is not a declarative lawpack adapter",
        ));
    }
    let profiles = required_map(
        adapter_value,
        "operationProfiles",
        "adapter.echo-pure-operation",
    )?;
    let (_, profile) = single_text_map_entry(profiles).ok_or_else(|| {
        super::unsupported_semantics(
            "adapter.echo-pure-operation",
            "compiler adapter must declare exactly one operation profile",
        )
    })?;
    if text_field(profile, "core") != text_field(intent, "requiredOperationProfile") {
        return Err(super::unsupported_semantics(
            "adapter.echo-pure-operation",
            "compiler adapter profile core differs from the intent operation profile",
        ));
    }
    required_nonempty_text(profile, "budgetObligation", "adapter.echo-pure-operation")?;
    require_resource_ref(
        required_map(
            profile,
            "targetConfiguration",
            "adapter.echo-pure-operation",
        )?,
        &closure.configuration.artifact,
        "adapter.echo-pure-operation",
        "compiler adapter target configuration reference",
    )
}

fn validate_pure_target_ir(
    value: &CanonicalValueV1,
    request: &VerificationRequestV1,
    lawpack: &SemanticInput,
    intent_name: &str,
    core_intent: &CanonicalValueV1,
) -> Result<(), ProviderRefusalV1> {
    if request.target_ir.reference.coordinate != TARGET_IR_COORDINATE
        || text_field(value, "domain") != Some(TARGET_IR_PAYLOAD_DOMAIN)
        || text_field(value, "sourceCoreCoordinate")
            != Some(request.core.reference.coordinate.as_str())
    {
        return Err(super::unsupported_semantics(
            "target-ir.echo-pure-operation",
            "pure target IR domain or source Core coordinate differs from the request",
        ));
    }
    require_resource_ref(
        required_map(value, "targetProfile", "target-ir.echo-pure-operation")?,
        &request.target_profile,
        "target-ir.echo-pure-operation",
        "pure target IR target profile reference",
    )?;
    let semantic_closure = required_map(value, "semanticClosure", "target-ir.echo-pure-operation")?;
    require_resource_ref(
        required_map(
            semantic_closure,
            "sourceCore",
            "target-ir.echo-pure-operation",
        )?,
        &request.core,
        "target-ir.echo-pure-operation",
        "pure target IR source Core reference",
    )?;
    let [lawpack_reference] = required_array(
        semantic_closure,
        "lawpacks",
        "target-ir.echo-pure-operation",
    )?
    .as_slice() else {
        return Err(super::unsupported_semantics(
            "target-ir.echo-pure-operation",
            "pure target IR semantic closure must name exactly one lawpack",
        ));
    };
    require_resource_ref(
        lawpack_reference,
        &lawpack.artifact,
        "target-ir.echo-pure-operation",
        "pure target IR lawpack reference",
    )?;
    let target_intent = required_map_field(
        required_map(value, "intents", "target-ir.echo-pure-operation")?,
        intent_name,
        "target-ir.echo-pure-operation",
    )?;
    if !required_array(target_intent, "steps", "target-ir.echo-pure-operation")?.is_empty()
        || map_field(target_intent, "externalActionRequests").is_some_and(
            |requests| !matches!(requests, CanonicalValueV1::Array(values) if values.is_empty()),
        )
        || map_field(target_intent, "coreEvaluationBudget")
            != map_field(core_intent, "coreEvaluationBudget")
        || text_field(target_intent, "operationProfile")
            != text_field(core_intent, "requiredOperationProfile")
    {
        return Err(super::unsupported_semantics(
            "target-ir.echo-pure-operation",
            "pure target IR intent has steps, external actions, or a differing budget or profile",
        ));
    }
    Ok(())
}

fn validate_pure_result_projection(
    value: &CanonicalValueV1,
    input: &SemanticInput,
    target_ir: &CanonicalValueV1,
    intent_name: &str,
    operation_coordinate: &str,
) -> Result<(), ProviderRefusalV1> {
    if input.artifact.artifact.bytes.len() > MAX_RESULT_PROJECTION_ARTIFACT_BYTES {
        return Err(invalid_artifact(
            &input.role,
            "result projection exceeds the canonical byte bound",
        ));
    }
    validate_projection_text(operation_coordinate, &input.role)?;
    validate_projection_text(
        required_nonempty_text(value, "outputType", &input.role)?,
        &input.role,
    )?;
    require_exact_fields(
        value,
        &[
            "expression",
            "maxOutputBytes",
            "operationCoordinate",
            "outputType",
            "schema",
        ],
        &input.role,
    )?;
    if text_field(value, "schema") != Some(RESULT_PROJECTION_ABI)
        || text_field(value, "operationCoordinate") != Some(operation_coordinate)
        || input.artifact.reference.coordinate != operation_coordinate
        || required_u64(value, "maxOutputBytes", &input.role)? == 0
    {
        return Err(invalid_artifact(
            &input.role,
            "pure result projection is rebound or unbounded",
        ));
    }
    let target_intent = required_map_field(
        required_map(target_ir, "intents", &input.role)?,
        intent_name,
        &input.role,
    )?;
    let binding_ids = map_field(target_intent, "pureBindings")
        .and_then(|value| match value {
            CanonicalValueV1::Array(values) => Some(values),
            _ => None,
        })
        .map(|bindings| {
            bindings
                .iter()
                .filter_map(|binding| text_field(binding, "id"))
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default();
    let mut nodes = 0;
    validate_pure_projection_expression(
        required_map(value, "expression", &input.role)?,
        &binding_ids,
        &mut nodes,
        &input.role,
    )
}

fn validate_pure_projection_expression(
    value: &CanonicalValueV1,
    binding_ids: &BTreeSet<&str>,
    nodes: &mut usize,
    subject: &str,
) -> Result<(), ProviderRefusalV1> {
    if *nodes == MAX_RESULT_PROJECTION_NODES {
        return Err(invalid_artifact(
            subject,
            "result projection exceeds the expression-node bound",
        ));
    }
    *nodes += 1;
    match required_text(value, "kind", subject)? {
        "record" => {
            require_exact_fields(value, &["fields", "kind"], subject)?;
            for (name, expression) in as_map(required_map(value, "fields", subject)?)
                .ok_or_else(|| invalid_artifact(subject, "projection fields must be a map"))?
            {
                let Some(name) = as_text(name) else {
                    return Err(invalid_artifact(
                        subject,
                        "projection field names must be text",
                    ));
                };
                validate_projection_text(name, subject)?;
                validate_pure_projection_expression(expression, binding_ids, nodes, subject)?;
            }
            Ok(())
        }
        "source" => {
            require_exact_fields(value, &["kind", "path", "source"], subject)?;
            let path = required_array(value, "path", subject)?;
            if path.len() > MAX_RESULT_PROJECTION_PATH_SEGMENTS {
                return Err(invalid_artifact(
                    subject,
                    "result projection path exceeds the segment bound",
                ));
            }
            for segment in path {
                let Some(segment) = as_text(segment) else {
                    return Err(invalid_artifact(
                        subject,
                        "projection path segment must be text",
                    ));
                };
                validate_projection_text(segment, subject)?;
            }
            let source = required_map(value, "source", subject)?;
            match required_text(source, "kind", subject)? {
                "applicationInput" => require_exact_fields(source, &["kind"], subject),
                "pureBinding" => {
                    require_exact_fields(source, &["bindingId", "kind"], subject)?;
                    let id = required_nonempty_text(source, "bindingId", subject)?;
                    validate_projection_text(id, subject)?;
                    if binding_ids.contains(id) {
                        Ok(())
                    } else {
                        Err(invalid_artifact(
                            subject,
                            "projection references an undeclared pure binding",
                        ))
                    }
                }
                _ => Err(invalid_artifact(
                    subject,
                    "pure projection names an effect result",
                )),
            }
        }
        _ => Err(invalid_artifact(
            subject,
            "pure projection has an unsupported expression",
        )),
    }
}

fn encode_expected_pure_package(
    request: &VerificationRequestV1,
    closure: &ClosureInputs<'_>,
    intent_name: &str,
    intent: &CanonicalValueV1,
    operation_coordinate: &str,
) -> Result<Vec<u8>, ProviderRefusalV1> {
    let program = canonical_map([
        (
            "core_artifact",
            CanonicalValueV1::Bytes(request.core.artifact.bytes.clone()),
        ),
        (
            "lawpack_exports_artifact",
            CanonicalValueV1::Bytes(closure.exports.artifact.artifact.bytes.clone()),
        ),
        ("intent", canonical_text(intent_name)),
        ("kind", canonical_text(PURE_PROGRAM_KIND)),
        (
            "result_projection_artifact",
            CanonicalValueV1::Bytes(closure.result_projection.artifact.artifact.bytes.clone()),
        ),
        ("schema", canonical_text(PURE_PROGRAM_SCHEMA)),
        (
            "target_ir_artifact",
            CanonicalValueV1::Bytes(request.target_ir.artifact.bytes.clone()),
        ),
    ]);
    let program = encode_canonical_cbor_v1(&program)
        .map_err(|_| invalid_artifact(PACKAGE_COORDINATE, "pure program could not be encoded"))?;
    let core_identity = hash_from_bound(&request.core)?;
    let budget = required_map(intent, "coreEvaluationBudget", operation_coordinate)?;
    let semantic_closure = canonical_map([
        (
            "application_schema_coordinate",
            canonical_text(&closure.exports.artifact.reference.coordinate),
        ),
        (
            "application_schema_identity",
            hash_value(hash_from_bound(&closure.exports.artifact)?),
        ),
        ("canonical_meaning_identity", hash_value(core_identity)),
        ("core_identity", hash_value(core_identity)),
        (
            "edict_source_identity",
            hash_value(hash_from_bound(&closure.source.artifact)?),
        ),
        (
            "lawpack_coordinate",
            canonical_text(&closure.lawpack.artifact.reference.coordinate),
        ),
        (
            "lawpack_identity",
            hash_value(hash_from_bound(&closure.lawpack.artifact)?),
        ),
        (
            "target_ir_identity",
            hash_value(hash_from_bound(&request.target_ir)?),
        ),
    ]);
    let package = canonical_map([
        (
            "authority_profile_identity",
            hash_value(profile_digest(PURE_AUTHORITY_PROFILE)),
        ),
        (
            "budget_ceiling",
            canonical_map([
                (
                    "max_allocated_bytes",
                    map_field(budget, "maxAllocatedBytes")
                        .cloned()
                        .ok_or_else(|| {
                            super::unsupported_semantics(
                                operation_coordinate,
                                "Core evaluation budget lacks maxAllocatedBytes",
                            )
                        })?,
                ),
                (
                    "max_output_bytes",
                    map_field(budget, "maxOutputBytes")
                        .cloned()
                        .ok_or_else(|| {
                            super::unsupported_semantics(
                                operation_coordinate,
                                "Core evaluation budget lacks maxOutputBytes",
                            )
                        })?,
                ),
                (
                    "max_steps",
                    map_field(budget, "maxSteps").cloned().ok_or_else(|| {
                        super::unsupported_semantics(
                            operation_coordinate,
                            "Core evaluation budget lacks maxSteps",
                        )
                    })?,
                ),
            ]),
        ),
        (
            "footprint_contract_identity",
            hash_value(profile_digest(PURE_FOOTPRINT_CONTRACT)),
        ),
        (
            "interpreter_profile_identity",
            hash_value(profile_digest(PURE_INTERPRETER_PROFILE)),
        ),
        ("operation_coordinate", canonical_text(operation_coordinate)),
        ("package_kind", canonical_text(PURE_PROGRAM_KIND)),
        ("program", CanonicalValueV1::Bytes(program)),
        ("schema", canonical_text(PACKAGE_SCHEMA)),
        ("semantic_closure", semantic_closure),
        (
            "target_profile_identity",
            hash_value(hash_from_bound(&request.target_profile)?),
        ),
    ]);
    encode_canonical_cbor_v1(&package)
        .map_err(|_| invalid_artifact(PACKAGE_COORDINATE, "pure package could not be encoded"))
}

fn validate_requested_output(request: &VerificationRequestV1) -> Result<(), ProviderRefusalV1> {
    let [output] = request.requested_outputs.as_slice() else {
        return Err(unsupported_output(REPORT_ROLE));
    };
    if output.role != REPORT_ROLE
        || output.kind != VerificationOutputKind::VerifierReport
        || output.domain != REPORT_DOMAIN
    {
        return Err(unsupported_output(&output.role));
    }
    Ok(())
}

fn unsupported_output(subject: &str) -> ProviderRefusalV1 {
    super::refusal(
        ProviderRefusalKind::UnsupportedOutputRole,
        subject,
        "echo.verifier.unsupported-output-role",
        "executable-operation verification emits only the generic relation report",
    )
}

fn select_closure(inputs: &[SemanticInput]) -> Result<ClosureInputs<'_>, ProviderRefusalV1> {
    if inputs.len() != 7 {
        return Err(super::unsupported_semantics(
            "semantic-inputs.echo-operation",
            "executable-operation closure requires exactly seven semantic inputs",
        ));
    }
    Ok(ClosureInputs {
        adapter: unique_input(
            inputs,
            &SemanticInputKind::Auxiliary("lawpack-adapter".to_owned()),
        )?,
        package: unique_input(
            inputs,
            &SemanticInputKind::Auxiliary("executable-operation-package".to_owned()),
        )?,
        exports: unique_input(
            inputs,
            &SemanticInputKind::Auxiliary("lawpack-exports".to_owned()),
        )?,
        lawpack: unique_input(inputs, &SemanticInputKind::Lawpack)?,
        source: unique_source_input(inputs)?,
        configuration: unique_input(
            inputs,
            &SemanticInputKind::Auxiliary("target-configuration".to_owned()),
        )?,
        result_projection: unique_input(
            inputs,
            &SemanticInputKind::Auxiliary("result-projection".to_owned()),
        )?,
    })
}

fn unique_source_input(inputs: &[SemanticInput]) -> Result<&SemanticInput, ProviderRefusalV1> {
    let mut sources = inputs.iter().filter(|input| matches!(&input.kind, SemanticInputKind::Auxiliary(kind) if kind == "edict-source" || kind == "edict-source-closure"));
    let Some(source) = sources.next() else {
        return Err(super::unsupported_semantics(
            "semantic-inputs.echo-operation",
            "exactly one supported source artifact is required",
        ));
    };
    if sources.next().is_some() {
        return Err(super::unsupported_semantics(
            "semantic-inputs.echo-operation",
            "multiple source artifact forms are ambiguous",
        ));
    }
    Ok(source)
}

fn source_domain(source: &SemanticInput) -> Result<&'static str, ProviderRefusalV1> {
    match &source.kind {
        SemanticInputKind::Auxiliary(kind) if kind == "edict-source" => Ok(SOURCE_DOMAIN),
        SemanticInputKind::Auxiliary(kind) if kind == "edict-source-closure" => {
            Ok(SOURCE_CLOSURE_DOMAIN)
        }
        _ => Err(invalid_artifact(
            &source.role,
            "unsupported source artifact kind",
        )),
    }
}

fn unique_input<'a>(
    inputs: &'a [SemanticInput],
    kind: &SemanticInputKind,
) -> Result<&'a SemanticInput, ProviderRefusalV1> {
    let mut matching = inputs.iter().filter(|input| &input.kind == kind);
    let Some(input) = matching.next() else {
        return Err(super::unsupported_semantics(
            "semantic-inputs.echo-operation",
            &format!("semantic input kind {kind:?} is absent"),
        ));
    };
    if matching.next().is_some() {
        return Err(super::unsupported_semantics(
            "semantic-inputs.echo-operation",
            &format!("semantic input kind {kind:?} is repeated"),
        ));
    }
    Ok(input)
}

fn validate_bound(
    bound: &BoundArtifact,
    domain: &str,
) -> Result<CanonicalValueV1, ProviderRefusalV1> {
    if bound.artifact.domain != domain {
        return Err(super::unsupported_semantics(
            &bound.reference.coordinate,
            &format!("bound artifact domain is not {domain}"),
        ));
    }
    validate_binding(bound).map_err(|()| {
        invalid_artifact(
            &bound.reference.coordinate,
            "canonical artifact binding is invalid",
        )
    })
}

fn validate_core<'a>(
    value: &'a CanonicalValueV1,
    core: &BoundArtifact,
) -> Result<ApplicationIntent<'a>, ProviderRefusalV1> {
    let coordinate = required_text(value, "coordinate", "core.echo-operation")?;
    if text_field(value, "apiVersion") != Some(CORE_ABI) || coordinate != core.reference.coordinate
    {
        return Err(super::unsupported_semantics(
            "core.echo-operation",
            "operation Core API version or coordinate differs from the bound Core",
        ));
    }
    let (intent_name, intent) =
        single_text_map_entry(required_map(value, "intents", "core.echo-operation")?).ok_or_else(
            || {
                super::unsupported_semantics(
                    "core.echo-operation",
                    "operation Core must declare exactly one text-named intent",
                )
            },
        )?;
    let program = match text_field(intent, "requiredOperationProfile") {
        Some(OPERATION_PROFILE) => OperationProgram::Create,
        Some("continuum.profile.write/v1") => OperationProgram::CompareAndSet,
        _ => {
            return Err(super::unsupported_semantics(
                coordinate,
                "operation Core intent profile is neither create nor write",
            ))
        }
    };
    let body = required_map(intent, "body", coordinate)?;
    let [node] = required_array(body, "nodes", coordinate)?.as_slice() else {
        return Err(super::unsupported_semantics(
            coordinate,
            "operation Core body must contain exactly one node",
        ));
    };
    if text_field(node, "kind") != Some("effect") {
        return Err(super::unsupported_semantics(
            coordinate,
            "operation Core body node is not an effect",
        ));
    }
    validate_application_argument(intent, body, node, coordinate)?;
    let effect_coordinate = required_text(node, "effect", coordinate)?;
    let (failure_name, obstruction_arm) =
        single_text_map_entry(required_map(node, "obstructionMap", coordinate)?).ok_or_else(
            || {
                super::unsupported_semantics(
                    coordinate,
                    "operation Core effect must map exactly one text-named obstruction",
                )
            },
        )?;
    let obstruction_value = required_map(obstruction_arm, "value", coordinate)?;
    let obstruction_coordinate = required_text(obstruction_value, "callee", coordinate)?;
    if obstruction_coordinate.is_empty() {
        return Err(super::unsupported_semantics(
            coordinate,
            "operation Core obstruction callee is empty",
        ));
    }
    Ok(ApplicationIntent {
        program,
        name: intent_name,
        operation_coordinate: format!("{coordinate}.{intent_name}"),
        obstruction_coordinate,
        effect_coordinate,
        failure_name,
    })
}

fn validate_application_argument(
    intent: &CanonicalValueV1,
    body: &CanonicalValueV1,
    effect: &CanonicalValueV1,
    subject: &str,
) -> Result<(), ProviderRefusalV1> {
    // This program binds invocation fields directly to application input. It
    // cannot evaluate a transformed effect argument; accepting one would bind
    // a different mutation than the authored program describes.
    let input_type = required_nonempty_text(intent, "input", subject)?;
    let argument = required_map(effect, "input", subject)?;
    if text_field(argument, "kind") != Some("local") {
        return Err(super::unsupported_semantics(
            "core.echo-operation.effect-input",
            "effect input argument is not a local reference",
        ));
    }
    require_exact_fields(argument, &["kind", "ref"], subject)?;
    let reference = required_map(argument, "ref", subject)?;
    require_exact_fields(reference, &["id", "alphaName", "type"], subject)?;
    if text_field(reference, "id") != Some("arg.0")
        || text_field(reference, "type") != Some(input_type)
    {
        return Err(super::unsupported_semantics(
            "core.echo-operation.effect-input",
            "effect input reference is not arg.0 of the intent input type",
        ));
    }
    let alpha_name = required_nonempty_text(reference, "alphaName", subject)?;
    let locals = required_array(body, "locals", subject)?;
    let mut inputs = locals
        .iter()
        .filter(|local| text_field(local, "id") == Some("arg.0"));
    let Some(input) = inputs.next() else {
        return Err(super::unsupported_semantics(
            "core.echo-operation.input-local",
            "Core locals declare no arg.0 input local",
        ));
    };
    if inputs.next().is_some()
        || text_field(input, "type") != Some(input_type)
        || text_field(input, "alphaName") != Some(alpha_name)
    {
        return Err(super::unsupported_semantics(
            "core.echo-operation.input-local",
            "arg.0 input local is repeated or differs in type or alpha name",
        ));
    }
    require_exact_fields(input, &["id", "alphaName", "type"], subject)?;
    Ok(())
}

fn validate_source<'a>(
    value: &'a CanonicalValueV1,
    source: &SemanticInput,
    core: &BoundArtifact,
) -> Result<&'a str, ProviderRefusalV1> {
    if source.artifact.reference.coordinate != core.reference.coordinate {
        return Err(super::unsupported_semantics(
            &source.role,
            "Edict source coordinate differs from the Core coordinate",
        ));
    }
    if source_domain(source)? == SOURCE_CLOSURE_DOMAIN {
        return echo_edict_canonical::source_closure::source_closure_root_v1(
            value,
            &core.reference.coordinate,
        )
        .map_err(|error| {
            invalid_artifact(
                &source.role,
                &format!("invalid source-closure encoding: {error:?}"),
            )
        });
    }
    let CanonicalValueV1::Bytes(source_bytes) = value else {
        return Err(invalid_artifact(
            &source.role,
            "Edict source artifact must be one canonical byte string",
        ));
    };
    std::str::from_utf8(source_bytes)
        .map_err(|_| invalid_artifact(&source.role, "Edict source must be valid UTF-8"))
}

fn validate_exports(
    value: &CanonicalValueV1,
    intent: &ApplicationIntent<'_>,
    semantic_effect: &str,
) -> Result<(), ProviderRefusalV1> {
    let effect = required_array(value, "effects", "exports.echo-operation")?
        .iter()
        .find(|effect| text_field(effect, "coordinate") == Some(semantic_effect))
        .ok_or_else(|| {
            super::unsupported_semantics(
                "exports.echo-operation",
                "exports declare no effect with the semantic effect coordinate",
            )
        })?;
    if text_field(effect, "executionClass") != Some("runtime") {
        return Err(super::unsupported_semantics(
            "exports.echo-operation",
            "exported effect execution class is not runtime",
        ));
    }
    let (failure_name, _) = single_text_map_entry(required_map(
        effect,
        "effectFailures",
        "exports.echo-operation",
    )?)
    .ok_or_else(|| {
        super::unsupported_semantics(
            "exports.echo-operation",
            "exported effect must declare exactly one text-named failure",
        )
    })?;
    if failure_name != intent.failure_name {
        return Err(super::unsupported_semantics(
            "exports.echo-operation",
            "exported effect failure differs from the Core obstruction failure",
        ));
    }
    Ok(())
}

fn validate_lawpack(
    value: &CanonicalValueV1,
    exports_value: &CanonicalValueV1,
    adapter_value: &CanonicalValueV1,
    lawpack: &SemanticInput,
    exports: &SemanticInput,
    adapter: &SemanticInput,
    target_profile: &BoundArtifact,
) -> Result<(), ProviderRefusalV1> {
    let id = required_text(value, "id", "lawpack.echo-operation")?;
    let version = required_text(value, "version", "lawpack.echo-operation")?;
    if text_field(value, "apiVersion") != Some(LAWPACK_DOMAIN)
        || format!("{id}@{version}") != lawpack.artifact.reference.coordinate
    {
        return Err(super::unsupported_semantics(
            "lawpack.echo-operation",
            "lawpack API version or id@version differs from the bound lawpack",
        ));
    }
    require_owner_resource_ref(
        required_map(value, "exports", "lawpack.echo-operation")?,
        &exports.artifact,
        exports_value,
        "lawpack.echo-operation",
        "lawpack exports reference",
    )?;
    let selected = required_array(value, "targetAdapters", "lawpack.echo-operation")?
        .iter()
        .find(|candidate| {
            required_map(candidate, "acceptedTargetProfile", "lawpack.echo-operation")
                .is_ok_and(|reference| resource_ref_matches(reference, target_profile))
        })
        .ok_or_else(|| {
            super::unsupported_semantics(
                "lawpack.echo-operation",
                "lawpack has no target adapter accepting the requested target profile",
            )
        })?;
    require_owner_resource_ref(
        required_map(selected, "adapter", "lawpack.echo-operation")?,
        &adapter.artifact,
        adapter_value,
        "lawpack.echo-operation",
        "lawpack target adapter reference",
    )
}

fn validate_adapter(
    value: &CanonicalValueV1,
    configuration: &SemanticInput,
    intent: &ApplicationIntent<'_>,
    semantic_effect: &str,
) -> Result<(), ProviderRefusalV1> {
    if text_field(value, "apiVersion") != Some(ADAPTER_ABI)
        || text_field(value, "class") != Some("declarative")
    {
        return Err(super::unsupported_semantics(
            "adapter.echo-operation",
            "adapter is not a declarative lawpack adapter",
        ));
    }
    let implementation = required_map_field(
        required_map(value, "effectImplementations", "adapter.echo-operation")?,
        semantic_effect,
        "adapter.echo-operation",
    )?;
    if text_field(implementation, "targetIntrinsic") != Some(intent.program.intrinsic())
        || text_field(implementation, "writeClass") != Some(intent.program.write_class())
    {
        return Err(super::unsupported_semantics(
            "adapter.echo-operation",
            "adapter effect intrinsic or write class differs from the operation program",
        ));
    }
    require_resource_ref(
        required_map(
            implementation,
            "targetConfiguration",
            "adapter.echo-operation",
        )?,
        &configuration.artifact,
        "adapter.echo-operation",
        "adapter effect target configuration reference",
    )?;
    if text_field(
        required_map(implementation, "failureMappings", "adapter.echo-operation")?,
        intent.failure_name,
    ) != Some(PRECONDITION_MISMATCH)
    {
        return Err(super::unsupported_semantics(
            "adapter.echo-operation",
            "adapter failure mapping is not the precondition-mismatch obstruction",
        ));
    }
    Ok(())
}

fn semantic_lawpack_member_coordinate(
    source: &str,
    lawpack: &SemanticInput,
    core_effect: &str,
) -> Result<String, ProviderRefusalV1> {
    let lawpack_coordinate = lawpack.artifact.reference.coordinate.as_str();
    if core_effect
        .strip_prefix(lawpack_coordinate)
        .is_some_and(|suffix| suffix.starts_with('.') && suffix.len() > 1)
    {
        return Ok(core_effect.to_owned());
    }
    let expected_digest = super::digest_review(&lawpack.artifact.reference.digest)
        .ok_or_else(|| invalid_artifact(&lawpack.role, "lawpack digest is malformed"))?;
    for line in source.lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let [use_keyword, kind, coordinate, digest_keyword, digest, as_keyword, alias] =
            fields.as_slice()
        else {
            continue;
        };
        let alias = alias.strip_suffix(';').unwrap_or(alias);
        let digest = digest
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'));
        if *use_keyword == "use"
            && *kind == "lawpack"
            && *coordinate == lawpack_coordinate
            && *digest_keyword == "digest"
            && digest == Some(expected_digest.as_str())
            && *as_keyword == "as"
        {
            let prefix = format!("{alias}.");
            if let Some(member) = core_effect
                .strip_prefix(&prefix)
                .filter(|member| !member.is_empty())
            {
                return Ok(format!("{lawpack_coordinate}.{member}"));
            }
        }
    }
    Err(super::unsupported_semantics(
        "source.lawpack-alias",
        "Core effect is neither a lawpack member nor a declared lawpack alias member",
    ))
}

fn validate_target_ir(
    value: &CanonicalValueV1,
    request: &VerificationRequestV1,
    lawpack: &SemanticInput,
    intent: &ApplicationIntent<'_>,
) -> Result<(), ProviderRefusalV1> {
    if request.target_ir.reference.coordinate != TARGET_IR_COORDINATE
        || text_field(value, "domain") != Some(TARGET_IR_PAYLOAD_DOMAIN)
        || text_field(value, "sourceCoreCoordinate")
            != Some(request.core.reference.coordinate.as_str())
    {
        return Err(super::unsupported_semantics(
            "target-ir.echo-operation",
            "target IR coordinate, domain, or source Core coordinate differs from the request",
        ));
    }
    require_resource_ref(
        required_map(value, "targetProfile", "target-ir.echo-operation")?,
        &request.target_profile,
        "target-ir.echo-operation",
        "target IR target profile reference",
    )?;
    let closure = required_map(value, "semanticClosure", "target-ir.echo-operation")?;
    require_resource_ref(
        required_map(closure, "sourceCore", "target-ir.echo-operation")?,
        &request.core,
        "target-ir.echo-operation",
        "target IR source Core reference",
    )?;
    let [lawpack_reference] =
        required_array(closure, "lawpacks", "target-ir.echo-operation")?.as_slice()
    else {
        return Err(super::unsupported_semantics(
            "target-ir.echo-operation",
            "target IR semantic closure must name exactly one lawpack",
        ));
    };
    require_resource_ref(
        lawpack_reference,
        &lawpack.artifact,
        "target-ir.echo-operation",
        "target IR lawpack reference",
    )?;
    let (intent_name, target_intent) =
        single_text_map_entry(required_map(value, "intents", "target-ir.echo-operation")?)
            .ok_or_else(|| {
                super::unsupported_semantics(
                    "target-ir.echo-operation",
                    "target IR must declare exactly one text-named intent",
                )
            })?;
    if intent_name != intent.name
        || text_field(target_intent, "operationProfile") != Some(intent.program.operation_profile())
    {
        return Err(super::unsupported_semantics(
            "target-ir.echo-operation",
            "target IR intent name or operation profile differs from the Core intent",
        ));
    }
    let [step] = required_array(target_intent, "steps", "target-ir.echo-operation")?.as_slice()
    else {
        return Err(super::unsupported_semantics(
            "target-ir.echo-operation",
            "target IR intent must contain exactly one step",
        ));
    };
    let [failure] =
        required_array(step, "obstructionFailures", "target-ir.echo-operation")?.as_slice()
    else {
        return Err(super::unsupported_semantics(
            "target-ir.echo-operation",
            "target IR step must declare exactly one obstruction failure",
        ));
    };
    if text_field(step, "targetIntrinsic") != Some(intent.program.intrinsic())
        || as_text(failure) != Some(PRECONDITION_MISMATCH)
    {
        return Err(super::unsupported_semantics(
            "target-ir.echo-operation",
            "target IR step intrinsic or obstruction failure differs from the operation program",
        ));
    }
    Ok(())
}

fn validate_configuration<'a>(
    value: &'a CanonicalValueV1,
    core: &CanonicalValueV1,
    intent: &ApplicationIntent<'_>,
) -> Result<ProgramConfiguration<'a>, ProviderRefusalV1> {
    let bounded_keys =
        text_field(value, "apiVersion") == Some("echo.operation-lowering-configuration/v2");
    if !bounded_keys && text_field(value, "apiVersion") != Some(CONFIGURATION_ABI) {
        return Err(super::unsupported_semantics(
            "target-configuration.echo-operation",
            "target configuration API version is neither v1 nor v2",
        ));
    }
    let program = match text_field(value, "programKind") {
        Some(PROGRAM_KIND) => OperationProgram::Create,
        Some("anchored-node-attachment-compare-and-set/v1") => OperationProgram::CompareAndSet,
        _ => {
            return Err(super::unsupported_semantics(
                "target-configuration.program-kind",
                "target configuration program kind is neither create nor compare-and-set",
            ))
        }
    };
    // The v2 selector derives a key bound for the create operation only.
    if bounded_keys && !matches!(program, OperationProgram::Create) {
        return Err(super::unsupported_semantics(
            "target-configuration.echo-operation",
            "v2 key-bound selector is only allowed for the create operation",
        ));
    }
    let invocation = required_map(
        value,
        "invocationBinding",
        "target-configuration.echo-operation",
    )?;
    let node_key_field = required_nonempty_text(
        invocation,
        "nodeKeyField",
        "target-configuration.echo-operation",
    )?;
    let replacement_field = required_nonempty_text(
        invocation,
        "replacementField",
        "target-configuration.echo-operation",
    )?;
    validate_projection_text(node_key_field, "target-configuration.echo-operation")?;
    validate_projection_text(replacement_field, "target-configuration.echo-operation")?;
    if node_key_field == replacement_field
        || text_field(invocation, "nodeIdDerivation") != Some("sha256-utf8/v1")
        || text_field(invocation, "warpIdSource") != Some("action-lane/v1")
    {
        return Err(super::unsupported_semantics(
            "target-configuration.echo-operation",
            "invocation binding fields coincide or name an unsupported derivation",
        ));
    }
    let expected_value_digest_field = match program {
        OperationProgram::CompareAndSet => {
            let field = required_nonempty_text(
                invocation,
                "expectedValueDigestField",
                "target-configuration.echo-operation",
            )?;
            validate_projection_text(field, "target-configuration.echo-operation")?;
            if field == node_key_field || field == replacement_field {
                return Err(super::unsupported_semantics(
                    "target-configuration.expected-digest-field",
                    "expected digest field coincides with the node key or replacement field",
                ));
            }
            Some(field)
        }
        OperationProgram::Create => {
            if map_field(invocation, "expectedValueDigestField").is_some() {
                return Err(super::unsupported_semantics(
                    "target-configuration.expected-digest-field",
                    "create configuration declares an expected digest field",
                ));
            }
            None
        }
    };
    let budget = required_map(
        value,
        "budgetCeiling",
        "target-configuration.echo-operation",
    )?;
    let configuration = ProgramConfiguration {
        program,
        expected_value_digest_field,
        authority_profile: required_nonempty_text(
            value,
            "authorityProfile",
            "target-configuration.echo-operation",
        )?,
        required_node_type_profile: required_nonempty_text(
            value,
            "requiredNodeTypeProfile",
            "target-configuration.echo-operation",
        )?,
        required_attachment_type_profile: required_nonempty_text(
            value,
            "requiredAttachmentTypeProfile",
            "target-configuration.echo-operation",
        )?,
        max_replacement_bytes: required_u64(
            value,
            "maxReplacementBytes",
            "target-configuration.echo-operation",
        )?,
        steps: required_u64(budget, "steps", "target-configuration.echo-operation")?,
        read_bytes: required_u64(budget, "readBytes", "target-configuration.echo-operation")?,
        write_bytes: required_u64(budget, "writeBytes", "target-configuration.echo-operation")?,
        node_key_field,
        replacement_field,
        key_max_scalars: if bounded_keys {
            Some(derive_key_scalar_limit(core, intent.name, node_key_field)?)
        } else {
            None
        },
    };
    if configuration.max_replacement_bytes == 0
        || configuration.steps
            < if program == OperationProgram::CompareAndSet {
                4
            } else {
                3
            }
        || configuration.read_bytes < 64
        || configuration.write_bytes < 64
    {
        return Err(super::unsupported_semantics(
            "target-configuration.echo-operation",
            "replacement bound is zero or the budget is below the program minimum",
        ));
    }
    Ok(configuration)
}

fn derive_key_scalar_limit(
    core: &CanonicalValueV1,
    intent_name: &str,
    field: &str,
) -> Result<u64, ProviderRefusalV1> {
    let subject = "core.echo-operation.key-bound";
    let coordinate = required_text(core, "coordinate", subject)?;
    let prefix = format!("{coordinate}.");
    let types = required_map(core, "types", subject)?;
    let intents = required_map(core, "intents", subject)?;
    let intent = required_map(intents, intent_name, subject)?;
    let input = required_text(intent, "input", subject)?;
    let input_name = input.strip_prefix(&prefix).unwrap_or(input);
    let input = required_map(types, input_name, subject)?;
    if text_field(input, "kind") != Some("Record") {
        return Err(super::unsupported_semantics(
            subject,
            "intent input type is not a record",
        ));
    }
    let fields = required_map(input, "fields", subject)?;
    let key_type = required_text(fields, field, subject)?;
    let max = if let Some(spec) = key_type
        .strip_prefix("String<max=")
        .and_then(|s| s.strip_suffix('>'))
    {
        let (max, canonical) = spec.split_once(",canonical=").ok_or_else(|| {
            super::unsupported_semantics(subject, "inline key string type lacks a canonical form")
        })?;
        if !matches!(canonical, "raw-utf8" | "unicode-scalar-nfc") {
            return Err(super::unsupported_semantics(
                subject,
                "inline key string canonical form is unsupported",
            ));
        }
        let parsed = max.parse::<u64>().map_err(|_| {
            super::unsupported_semantics(subject, "inline key string max is not an integer")
        })?;
        if parsed.to_string() != max {
            return Err(super::unsupported_semantics(
                subject,
                "inline key string max is not in canonical decimal form",
            ));
        }
        parsed
    } else {
        let key_name = key_type.strip_prefix(&prefix).unwrap_or(key_type);
        let key = required_map(types, key_name, subject)?;
        if text_field(key, "kind") != Some("String")
            || !matches!(
                text_field(key, "canonical"),
                Some("raw-utf8" | "unicode-scalar-nfc")
            )
        {
            return Err(super::unsupported_semantics(
                subject,
                "named key type is not a string with a supported canonical form",
            ));
        }
        required_u64(key, "max", subject)?
    };
    if max == 0 || max > 65_536 {
        return Err(super::unsupported_semantics(
            subject,
            "key scalar bound is zero or exceeds 65536",
        ));
    }
    Ok(max)
}

fn validate_result_projection(
    value: &CanonicalValueV1,
    input: &SemanticInput,
    target_ir: &CanonicalValueV1,
    intent: &ApplicationIntent<'_>,
    configuration: ProgramConfiguration<'_>,
) -> Result<ResultProjectionPlan, ProviderRefusalV1> {
    if input.artifact.artifact.bytes.len() > MAX_RESULT_PROJECTION_ARTIFACT_BYTES {
        return Err(invalid_artifact(
            &input.role,
            "result projection exceeds the canonical byte bound",
        ));
    }
    require_exact_fields(
        value,
        &[
            "expression",
            "maxOutputBytes",
            "operationCoordinate",
            "outputType",
            "schema",
        ],
        &input.role,
    )?;
    if text_field(value, "schema") != Some(RESULT_PROJECTION_ABI)
        || text_field(value, "operationCoordinate") != Some(intent.operation_coordinate.as_str())
        || input.artifact.reference.coordinate != intent.operation_coordinate
    {
        return Err(invalid_artifact(
            &input.role,
            "result projection is rebound from the application operation",
        ));
    }
    validate_projection_text(
        required_nonempty_text(value, "outputType", &input.role)?,
        &input.role,
    )?;
    let max_output_bytes = required_u64(value, "maxOutputBytes", &input.role)?;
    if max_output_bytes == 0 || max_output_bytes > MAX_APPLICATION_RESULT_BYTES {
        return Err(invalid_artifact(
            &input.role,
            "result projection output bound is outside the Echo runtime ceiling",
        ));
    }
    let target_intents = required_map(target_ir, "intents", &input.role)?;
    let target_intent = required_map_field(
        target_intents,
        intent.name,
        "result-projection.target-intent",
    )?;
    let [target_step] = required_array(target_intent, "steps", &input.role)?.as_slice() else {
        return Err(super::unsupported_semantics(
            "result-projection.target-steps",
            "result projection target intent must contain exactly one step",
        ));
    };
    let target_step_id = required_nonempty_text(target_step, "id", &input.role)?;
    let mut nodes = 0;
    let runtime_expression = lower_projection_expression(
        required_map(value, "expression", &input.role)?,
        target_step_id,
        configuration.node_key_field,
        &mut nodes,
        &input.role,
    )?;
    Ok(ResultProjectionPlan {
        runtime_expression,
        node_key_path: vec![configuration.node_key_field.to_owned()],
        replacement_path: vec![configuration.replacement_field.to_owned()],
    })
}

fn lower_projection_expression(
    value: &CanonicalValueV1,
    target_step_id: &str,
    node_key_field: &str,
    nodes: &mut usize,
    subject: &str,
) -> Result<CanonicalValueV1, ProviderRefusalV1> {
    *nodes = nodes
        .checked_add(1)
        .ok_or_else(|| invalid_artifact(subject, "result projection node count overflowed"))?;
    if *nodes > MAX_RESULT_PROJECTION_NODES {
        return Err(invalid_artifact(
            subject,
            "result projection exceeds the expression-node bound",
        ));
    }
    match required_text(value, "kind", subject)? {
        "record" => {
            require_exact_fields(value, &["fields", "kind"], subject)?;
            let entries = as_map(required_map(value, "fields", subject)?)
                .ok_or_else(|| invalid_artifact(subject, "projection fields must be a map"))?;
            let mut lowered = Vec::with_capacity(entries.len());
            for (name, expression) in entries {
                let Some(name) = as_text(name) else {
                    return Err(invalid_artifact(
                        subject,
                        "projection field names must be text",
                    ));
                };
                validate_projection_text(name, subject)?;
                lowered.push((
                    name.to_owned(),
                    lower_projection_expression(
                        expression,
                        target_step_id,
                        node_key_field,
                        nodes,
                        subject,
                    )?,
                ));
            }
            Ok(canonical_map([
                ("kind", canonical_text("record")),
                (
                    "fields",
                    CanonicalValueV1::Map(
                        lowered
                            .into_iter()
                            .map(|(name, value)| (canonical_text(&name), value))
                            .collect(),
                    ),
                ),
            ]))
        }
        "source" => {
            require_exact_fields(value, &["kind", "path", "source"], subject)?;
            let source = required_map(value, "source", subject)?;
            let source_kind = required_text(source, "kind", subject)?;
            let path = required_array(value, "path", subject)?;
            if path.len() > MAX_RESULT_PROJECTION_PATH_SEGMENTS {
                return Err(invalid_artifact(
                    subject,
                    "result projection path exceeds the segment bound",
                ));
            }
            let mut lowered_path = Vec::with_capacity(path.len());
            for segment in path {
                let Some(segment) = as_text(segment) else {
                    return Err(invalid_artifact(
                        subject,
                        "result projection path segment must be text",
                    ));
                };
                validate_projection_text(segment, subject)?;
                lowered_path.push(segment.to_owned());
            }
            match source_kind {
                "applicationInput" => {
                    require_exact_fields(source, &["kind"], subject)?;
                }
                "capabilityResult" => {
                    require_exact_fields(source, &["kind", "stepId"], subject)?;
                    if required_text(source, "stepId", subject)? != target_step_id
                        || lowered_path != [node_key_field]
                    {
                        return Err(super::unsupported_semantics(
                            "result-projection.capability-result",
                            "capability result names another step or a non-node-key path",
                        ));
                    }
                    lowered_path = vec![node_key_field.to_owned()];
                }
                _ => {
                    return Err(invalid_artifact(
                        subject,
                        "result projection names an unsupported source kind",
                    ));
                }
            }
            Ok(canonical_map([
                ("kind", canonical_text("source")),
                (
                    "path",
                    CanonicalValueV1::Array(
                        lowered_path
                            .into_iter()
                            .map(|segment| canonical_text(&segment))
                            .collect(),
                    ),
                ),
                (
                    "source",
                    canonical_map([("kind", canonical_text("applicationInput"))]),
                ),
            ]))
        }
        _ => Err(invalid_artifact(
            subject,
            "result projection names an unsupported expression kind",
        )),
    }
}

fn require_exact_fields(
    value: &CanonicalValueV1,
    expected: &[&str],
    subject: &str,
) -> Result<(), ProviderRefusalV1> {
    let entries = as_map(value)
        .ok_or_else(|| invalid_artifact(subject, "result projection node must be a map"))?;
    let mut actual = BTreeSet::new();
    for (key, _) in entries {
        let Some(key) = as_text(key) else {
            return Err(invalid_artifact(
                subject,
                "result projection map key must be text",
            ));
        };
        if !actual.insert(key) {
            return Err(invalid_artifact(
                subject,
                "result projection repeats a map field",
            ));
        }
    }
    let expected = expected.iter().copied().collect::<BTreeSet<_>>();
    if actual != expected {
        return Err(invalid_artifact(
            subject,
            "result projection has an unexpected field set",
        ));
    }
    Ok(())
}

fn validate_projection_text(value: &str, subject: &str) -> Result<(), ProviderRefusalV1> {
    if value.is_empty() || value.len() > MAX_RESULT_PROJECTION_TEXT_BYTES {
        return Err(invalid_artifact(
            subject,
            "result projection text is empty or exceeds its byte bound",
        ));
    }
    Ok(())
}

fn encode_expected_package(
    request: &VerificationRequestV1,
    closure: &ClosureInputs<'_>,
    intent: &ApplicationIntent<'_>,
    obstruction_coordinate: &str,
    configuration: ProgramConfiguration<'_>,
    result_projection: &ResultProjectionPlan,
) -> Result<Vec<u8>, ProviderRefusalV1> {
    let program = canonical_map([
        (
            "interpreter_profile_identity",
            hash_value(profile_digest(INTERPRETER_PROFILE)),
        ),
        (
            "intrinsic_profile_identity",
            hash_value(profile_digest(INTRINSIC_PROFILE)),
        ),
        ("kind", canonical_text(configuration.program.kind())),
        (
            "max_replacement_bytes",
            CanonicalValueV1::Integer(i128::from(configuration.max_replacement_bytes)),
        ),
        (
            "required_attachment_type",
            hash_value(profile_digest(
                configuration.required_attachment_type_profile,
            )),
        ),
        (
            "required_node_type",
            hash_value(profile_digest(configuration.required_node_type_profile)),
        ),
        ("schema", canonical_text(PROGRAM_SCHEMA)),
    ]);
    let program_bytes = encode_canonical_cbor_v1(&program).map_err(|_| {
        invalid_artifact(PACKAGE_COORDINATE, "expected program could not be encoded")
    })?;
    let core_identity = hash_from_bound(&request.core)?;
    let semantic_closure = canonical_map([
        (
            "application_schema_coordinate",
            canonical_text(&closure.exports.artifact.reference.coordinate),
        ),
        (
            "application_schema_identity",
            hash_value(hash_from_bound(&closure.exports.artifact)?),
        ),
        ("canonical_meaning_identity", hash_value(core_identity)),
        ("core_identity", hash_value(core_identity)),
        (
            "edict_source_identity",
            hash_value(hash_from_bound(&closure.source.artifact)?),
        ),
        (
            "lawpack_coordinate",
            canonical_text(&closure.lawpack.artifact.reference.coordinate),
        ),
        (
            "lawpack_identity",
            hash_value(hash_from_bound(&closure.lawpack.artifact)?),
        ),
        (
            "target_ir_identity",
            hash_value(hash_from_bound(&request.target_ir)?),
        ),
    ]);
    let mut projection_value = canonical_map([
        (
            "application_input_node_key_path",
            CanonicalValueV1::Array(
                result_projection
                    .node_key_path
                    .iter()
                    .map(|segment| canonical_text(segment))
                    .collect(),
            ),
        ),
        (
            "application_input_replacement_path",
            CanonicalValueV1::Array(
                result_projection
                    .replacement_path
                    .iter()
                    .map(|segment| canonical_text(segment))
                    .collect(),
            ),
        ),
        (
            "artifact_bytes",
            CanonicalValueV1::Bytes(closure.result_projection.artifact.artifact.bytes.clone()),
        ),
        (
            "artifact_identity",
            hash_value(hash_from_bound(&closure.result_projection.artifact)?),
        ),
        (
            "runtime_expression",
            result_projection.runtime_expression.clone(),
        ),
    ]);
    if let (Some(field), CanonicalValueV1::Map(fields)) = (
        configuration.expected_value_digest_field,
        &mut projection_value,
    ) {
        fields.push((
            canonical_text("application_input_expected_value_digest_path"),
            CanonicalValueV1::Array(vec![canonical_text(field)]),
        ));
    }
    if let (Some(max), CanonicalValueV1::Map(fields)) =
        (configuration.key_max_scalars, &mut projection_value)
    {
        fields.push((
            canonical_text("application_input_key_bound"),
            canonical_map([
                (
                    "schema",
                    canonical_text("echo.application-input-key-bound/v1"),
                ),
                (
                    "max_unicode_scalars",
                    CanonicalValueV1::Integer(i128::from(max)),
                ),
                (
                    "max_utf8_bytes",
                    CanonicalValueV1::Integer(i128::from((max * 4).min(65_536))),
                ),
            ]),
        ));
    }
    let package = canonical_map([
        ("application_result_projection", projection_value),
        (
            "application_basis_schema_identity",
            hash_value(profile_digest(configuration.program.basis_schema())),
        ),
        (
            "authority_profile_identity",
            hash_value(profile_digest(configuration.authority_profile)),
        ),
        (
            "budget_ceiling",
            canonical_map([
                (
                    "read_bytes",
                    CanonicalValueV1::Integer(i128::from(configuration.read_bytes)),
                ),
                (
                    "steps",
                    CanonicalValueV1::Integer(i128::from(configuration.steps)),
                ),
                (
                    "write_bytes",
                    CanonicalValueV1::Integer(i128::from(configuration.write_bytes)),
                ),
            ]),
        ),
        (
            "evaluation_basis_schema_identity",
            hash_value(profile_digest(EVALUATION_BASIS_SCHEMA)),
        ),
        (
            "footprint_contract_identity",
            hash_value(profile_digest(configuration.program.footprint())),
        ),
        (
            "interpreter_profile_identity",
            hash_value(profile_digest(INTERPRETER_PROFILE)),
        ),
        (
            "input_schema_identity",
            hash_value(profile_digest(configuration.program.input_schema())),
        ),
        (
            "intrinsic_profile_identity",
            hash_value(profile_digest(INTRINSIC_PROFILE)),
        ),
        (
            "obstruction_schema_identity",
            hash_value(profile_digest(configuration.program.obstruction_schema())),
        ),
        (
            "obstruction_interpretation_identity",
            hash_value(profile_digest(
                configuration.program.obstruction_interpretation(),
            )),
        ),
        (
            "obstruction_coordinate",
            canonical_text(obstruction_coordinate),
        ),
        (
            "operation_coordinate",
            canonical_text(&intent.operation_coordinate),
        ),
        ("program", CanonicalValueV1::Bytes(program_bytes)),
        (
            "result_schema_identity",
            hash_value(profile_digest(configuration.program.result_schema())),
        ),
        (
            "result_interpretation_identity",
            hash_value(profile_digest(
                configuration.program.result_interpretation(),
            )),
        ),
        ("schema", canonical_text(PACKAGE_SCHEMA)),
        ("semantic_closure", semantic_closure),
        (
            "target_profile_identity",
            hash_value(profile_digest(configuration.program.target_profile())),
        ),
    ]);
    encode_canonical_cbor_v1(&package)
        .map_err(|_| invalid_artifact(PACKAGE_COORDINATE, "expected package could not be encoded"))
}

fn build_report(
    package: &super::ResourceRef,
    target_ir: &super::ResourceRef,
    result_projection: &super::ResourceRef,
    outcome: &str,
    diagnostic_bytes: Vec<u8>,
) -> Result<Vec<u8>, ProviderRefusalV1> {
    let executable_subject = canonical_sorted_map([
        ("apiVersion", canonical_text(EXECUTABLE_SUBJECT_DOMAIN)),
        (
            "applicationResultProjection",
            resource_ref_value(result_projection).map_err(|()| {
                invalid_artifact(
                    REPORT_ROLE,
                    "executable subject result projection reference could not be encoded",
                )
            })?,
        ),
        (
            "package",
            resource_ref_value(package).map_err(|()| {
                invalid_artifact(
                    REPORT_ROLE,
                    "executable subject package reference could not be encoded",
                )
            })?,
        ),
        (
            "targetIr",
            resource_ref_value(target_ir).map_err(|()| {
                invalid_artifact(
                    REPORT_ROLE,
                    "executable subject Target IR reference could not be encoded",
                )
            })?,
        ),
    ])
    .map_err(|()| {
        invalid_artifact(
            REPORT_ROLE,
            "executable subject map could not be constructed",
        )
    })?;
    let executable_subject_bytes = encode_canonical_cbor_v1(&executable_subject)
        .map_err(|_| invalid_artifact(REPORT_ROLE, "executable subject could not be encoded"))?;
    let executable_subject_digest =
        digest_canonical_value_bytes_v1(EXECUTABLE_SUBJECT_DOMAIN, &executable_subject).map_err(
            |_| {
                invalid_artifact(
                    REPORT_ROLE,
                    "executable subject digest could not be computed",
                )
            },
        )?;
    let executable_subject_binding = canonical_sorted_map([
        (
            "reference",
            resource_ref_value(&super::ResourceRef {
                coordinate: EXECUTABLE_SUBJECT_COORDINATE.to_owned(),
                digest: super::Digest {
                    algorithm: DigestAlgorithm::Sha256,
                    bytes: executable_subject_digest.to_vec(),
                },
            })
            .map_err(|()| {
                invalid_artifact(
                    REPORT_ROLE,
                    "executable subject reference could not be encoded",
                )
            })?,
        ),
        ("bytes", CanonicalValueV1::Bytes(executable_subject_bytes)),
    ])
    .map_err(|()| {
        invalid_artifact(
            REPORT_ROLE,
            "executable subject binding could not be constructed",
        )
    })?;
    let report = canonical_sorted_map([
        ("apiVersion", canonical_text(REPORT_ABI)),
        (
            "applicationResultProjection",
            resource_ref_value(result_projection).map_err(|()| {
                invalid_artifact(
                    REPORT_ROLE,
                    "result projection reference could not be encoded",
                )
            })?,
        ),
        ("executableSubject", executable_subject_binding),
        (
            "package",
            resource_ref_value(package).map_err(|()| {
                invalid_artifact(REPORT_ROLE, "package reference could not be encoded")
            })?,
        ),
        (
            "targetIr",
            resource_ref_value(target_ir).map_err(|()| {
                invalid_artifact(REPORT_ROLE, "Target IR reference could not be encoded")
            })?,
        ),
        ("outcome", canonical_text(outcome)),
        (
            "diagnosticAbi",
            resource_ref_value(&super::ResourceRef {
                coordinate: super::DIAGNOSTIC_ABI.coordinate.to_owned(),
                digest: super::Digest {
                    algorithm: DigestAlgorithm::Sha256,
                    bytes: super::DIAGNOSTIC_ABI.framed_sha256.to_vec(),
                },
            })
            .map_err(|()| {
                invalid_artifact(REPORT_ROLE, "diagnostic ABI reference could not be encoded")
            })?,
        ),
        ("diagnosticBytes", CanonicalValueV1::Bytes(diagnostic_bytes)),
    ])
    .map_err(|()| invalid_artifact(REPORT_ROLE, "report map could not be constructed"))?;
    encode_canonical_cbor_v1(&report)
        .map_err(|_| invalid_artifact(REPORT_ROLE, "report could not be canonically encoded"))
}

/// Require `value` to reference `artifact`; `reference` names the checked reference.
fn require_resource_ref(
    value: &CanonicalValueV1,
    artifact: &BoundArtifact,
    subject: &str,
    reference: &str,
) -> Result<(), ProviderRefusalV1> {
    if resource_ref_matches(value, artifact) {
        Ok(())
    } else {
        Err(super::unsupported_semantics(
            subject,
            &format!("{reference} does not match the bound artifact"),
        ))
    }
}

/// Require an owner-framed reference; `reference` names the checked reference.
fn require_owner_resource_ref(
    value: &CanonicalValueV1,
    artifact: &BoundArtifact,
    artifact_value: &CanonicalValueV1,
    subject: &str,
    reference: &str,
) -> Result<(), ProviderRefusalV1> {
    let Some(coordinate) = text_field(value, "id") else {
        return Err(super::unsupported_semantics(
            subject,
            &format!("{reference} has no text id"),
        ));
    };
    let Some(digest) = array_field(value, "digest")
        .and_then(|values| <&[CanonicalValueV1; 2]>::try_from(values.as_slice()).ok())
    else {
        return Err(super::unsupported_semantics(
            subject,
            &format!("{reference} digest is not a two-element array"),
        ));
    };
    let expected = digest_canonical_value_bytes_v1(coordinate, artifact_value)
        .map_err(|_| invalid_artifact(coordinate, "owner-framed digest could not be computed"))?;
    if coordinate == artifact.reference.coordinate
        && digest[0] == canonical_text("sha256")
        && digest[1] == CanonicalValueV1::Bytes(expected.to_vec())
    {
        Ok(())
    } else {
        Err(super::unsupported_semantics(
            subject,
            &format!("{reference} does not match the owner-framed artifact digest"),
        ))
    }
}

fn resource_ref_matches(value: &CanonicalValueV1, artifact: &BoundArtifact) -> bool {
    let Some(digest) = array_field(value, "digest")
        .and_then(|values| <&[CanonicalValueV1; 2]>::try_from(values.as_slice()).ok())
    else {
        return false;
    };
    text_field(value, "id") == Some(&artifact.reference.coordinate)
        && digest[0] == canonical_text("sha256")
        && digest[1] == CanonicalValueV1::Bytes(artifact.reference.digest.bytes.clone())
}

fn single_text_map_entry(value: &CanonicalValueV1) -> Option<(&str, &CanonicalValueV1)> {
    let [(key, value)] = as_map(value)?.as_slice() else {
        return None;
    };
    Some((as_text(key)?, value))
}

fn required_map<'a>(
    value: &'a CanonicalValueV1,
    field: &str,
    subject: &str,
) -> Result<&'a CanonicalValueV1, ProviderRefusalV1> {
    let value = map_field(value, field).ok_or_else(|| {
        super::unsupported_semantics(subject, &format!("field `{field}` is absent"))
    })?;
    as_map(value).is_some().then_some(value).ok_or_else(|| {
        super::unsupported_semantics(subject, &format!("field `{field}` is not a map"))
    })
}

fn required_map_field<'a>(
    value: &'a CanonicalValueV1,
    field: &str,
    subject: &str,
) -> Result<&'a CanonicalValueV1, ProviderRefusalV1> {
    let value = map_field(value, field).ok_or_else(|| {
        super::unsupported_semantics(subject, &format!("map entry `{field}` is absent"))
    })?;
    as_map(value).is_some().then_some(value).ok_or_else(|| {
        super::unsupported_semantics(subject, &format!("map entry `{field}` is not a map"))
    })
}

fn required_array<'a>(
    value: &'a CanonicalValueV1,
    field: &str,
    subject: &str,
) -> Result<&'a Vec<CanonicalValueV1>, ProviderRefusalV1> {
    array_field(value, field).ok_or_else(|| {
        super::unsupported_semantics(
            subject,
            &format!("field `{field}` is absent or not an array"),
        )
    })
}

fn required_text<'a>(
    value: &'a CanonicalValueV1,
    field: &str,
    subject: &str,
) -> Result<&'a str, ProviderRefusalV1> {
    text_field(value, field).ok_or_else(|| {
        super::unsupported_semantics(subject, &format!("field `{field}` is absent or not text"))
    })
}

fn required_nonempty_text<'a>(
    value: &'a CanonicalValueV1,
    field: &str,
    subject: &str,
) -> Result<&'a str, ProviderRefusalV1> {
    required_text(value, field, subject).and_then(|value| {
        (!value.is_empty()).then_some(value).ok_or_else(|| {
            super::unsupported_semantics(subject, &format!("field `{field}` is empty text"))
        })
    })
}

fn required_u64(
    value: &CanonicalValueV1,
    field: &str,
    subject: &str,
) -> Result<u64, ProviderRefusalV1> {
    match map_field(value, field) {
        Some(CanonicalValueV1::Integer(value)) => u64::try_from(*value).map_err(|_| {
            super::unsupported_semantics(
                subject,
                &format!("field `{field}` is negative or exceeds u64"),
            )
        }),
        _ => Err(super::unsupported_semantics(
            subject,
            &format!("field `{field}` is absent or not an integer"),
        )),
    }
}

fn hash_from_bound(bound: &BoundArtifact) -> Result<[u8; 32], ProviderRefusalV1> {
    bound
        .reference
        .digest
        .bytes
        .as_slice()
        .try_into()
        .map_err(|_| invalid_artifact(&bound.reference.coordinate, "digest must be 32 bytes"))
}

fn profile_digest(label: &str) -> [u8; 32] {
    let mut hasher = Hasher::new();
    hasher.update(b"echo:operation-profile:v1\0");
    hasher.update(&(label.len() as u64).to_le_bytes());
    hasher.update(label.as_bytes());
    hasher.finalize().into()
}

fn hash_value(hash: [u8; 32]) -> CanonicalValueV1 {
    CanonicalValueV1::Bytes(hash.to_vec())
}

fn canonical_map<const N: usize>(entries: [(&str, CanonicalValueV1); N]) -> CanonicalValueV1 {
    CanonicalValueV1::Map(
        entries
            .into_iter()
            .map(|(key, value)| (canonical_text(key), value))
            .collect(),
    )
}

#[cfg(test)]
mod key_bound_tests {
    use super::*;

    #[test]
    fn compiler_produced_imported_key_type_resolves_scalar_bound() -> Result<(), String> {
        let core = echo_edict_canonical::decode_canonical_cbor_v1(include_bytes!(
            "../../echo-edict-provider-verifier/tests/fixtures/compiler-produced-key-bound/create-greeting.core.cbor"
        )).map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            derive_key_scalar_limit(&core, "createGreeting", "key")
                .map_err(|error| format!("{error:?}"))?,
            64
        );
        Ok(())
    }
}
