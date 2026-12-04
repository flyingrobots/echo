// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Public verification of a compiler-produced authored effect package.
//!
//! This module owns the component route that judges an
//! `edict-effect-program/v1` package against the compiler request it claims
//! to lower. It binds the request's lawpack, adapter and configuration to the
//! compiled program, rebuilds the exact package that request determines, and
//! accepts only that package, and only when the verifier's own effect-program
//! judgment in [`crate::effect_package`] also accepts it. It shares no code
//! with the lowerer.
use super::{
    build_report, canonical_map, canonical_text, encode_canonical_cbor_v1, map_field,
    profile_digest, require_resource_ref, required_array, required_map, single_text_map_entry,
    text_field, validate_bound, validate_compiler_lawpack, Artifact, BoundArtifact,
    CanonicalValueV1 as Value, ClosureInputs, Diagnostic, DiagnosticSeverity, ProviderRefusalV1,
    VerificationOutputArtifact, VerificationOutputKind, VerificationRequestV1,
    VerificationSuccessV1, CORE_ABI, CORE_DOMAIN, EXPORTS_DOMAIN, PACKAGE_SCHEMA, REPORT_DOMAIN,
    REPORT_ROLE, TARGET_IR_DOMAIN,
};
use crate::effect_package::{EffectPackageRefusal, ProgramRefusal};
use echo_edict_canonical::{decode_canonical_cbor_v1, digest_canonical_value_bytes_v1};

const SUBJECT: &str = "edict-effect-program";
const BUNDLE_SCHEMA: &str = "echo.compiler-produced-effect-program/v1";
/// The ordered and the structured Target IR contracts; the judgment decides
/// which one a program's profile admits.
const EFFECT_TARGET_IRS: [&str; 2] = ["echo.span-ir/v2", "echo.span-ir/v3"];
const PROGRAM_KIND: &str = "edict-effect-program/v1";
const MAX_POLICY_BYTES: usize = 16 * 1024 * 1024;
const MISMATCH: &str = "echo.verifier.effect-package-mismatch";
const REFUSED: &str = "echo.verifier.effect-program-refused";

/// Every fixed profile and schema identity an effect package carries.
const PACKAGE_PROFILES: [(&str, &str); 10] = [
    (
        "target_profile_identity",
        "echo.operation-target.edict-effect/v1",
    ),
    (
        "interpreter_profile_identity",
        "echo.operation-interpreter.edict-effect/v1",
    ),
    (
        "intrinsic_profile_identity",
        "echo.operation-intrinsics.edict-effect/v1",
    ),
    (
        "application_basis_schema_identity",
        "echo.operation.basis.edict-effect/v1",
    ),
    (
        "input_schema_identity",
        "echo.operation.input.edict-effect/v1",
    ),
    (
        "result_schema_identity",
        "echo.operation.result.edict-effect/v1",
    ),
    (
        "obstruction_schema_identity",
        "echo.operation.obstruction.edict-effect/v1",
    ),
    (
        "result_interpretation_identity",
        "echo.operation.result-interpretation.edict-effect/v1",
    ),
    (
        "obstruction_interpretation_identity",
        "echo.operation.obstruction-interpretation.edict-effect/v1",
    ),
    (
        "evaluation_basis_schema_identity",
        "echo.operation.evaluation-basis/v1",
    ),
];

pub(super) fn is_configuration(value: &Value) -> bool {
    text_field(value, "apiVersion") == Some(super::CONFIGURATION_ABI)
        && text_field(value, "programKind") == Some(PROGRAM_KIND)
}

fn unsupported(check: &str) -> ProviderRefusalV1 {
    crate::unsupported_semantics(SUBJECT, check)
}

/// The configuration fields that shape the package.
struct Configuration<'a> {
    catalog: &'a [u8],
    graph_schema: &'a [u8],
    footprint_law: &'a [u8],
    max_input: u64,
    max_result: u64,
    max_allocated: u64,
    steps: u64,
    read_bytes: u64,
    write_bytes: u64,
    authority: &'a str,
    /// The graph-read declaration, which the package carries verbatim.
    graph_reads: Option<&'a Value>,
}

/// The request's artifacts, each already decoded and checked against its
/// bound digest under its domain by the executable-operation route, so the
/// effect route neither decodes nor digests them again.
#[derive(Clone, Copy)]
pub(super) struct Bound<'v> {
    pub(super) core: &'v Value,
    pub(super) target: &'v Value,
    pub(super) exports: &'v Value,
    pub(super) lawpack: &'v Value,
    pub(super) adapter: &'v Value,
    pub(super) configuration: &'v Value,
}

/// Verifies one effect package against the compiler request it lowers.
///
/// # Errors
/// Refuses a Core, Target IR, lawpack, adapter or configuration that is not
/// bound to the request. A bound request receives a report: `accepted` only
/// for the exact package the request determines, when the effect judgment
/// also accepts it, and `rejected` otherwise.
pub(super) fn verify(
    request: &VerificationRequestV1,
    closure: &ClosureInputs<'_>,
    bound: &Bound<'_>,
    source_domain: &str,
) -> Result<VerificationSuccessV1, ProviderRefusalV1> {
    let Bound {
        core,
        target,
        exports,
        lawpack,
        adapter,
        configuration: configuration_value,
    } = *bound;
    let configuration = configuration(configuration_value, &request.target_profile)?;
    let module = text_field(core, "coordinate");
    if text_field(core, "apiVersion") != Some(CORE_ABI)
        || module != Some(request.core.reference.coordinate.as_str())
    {
        return Err(unsupported("Core is not the bound edict.core/v1 module"));
    }
    let (intent_name, intent) = single_text_map_entry(required_map(core, "intents", SUBJECT)?)
        .ok_or_else(|| unsupported("an effect program has exactly one intent"))?;
    validate_compiler_lawpack(
        lawpack,
        exports,
        adapter,
        closure,
        &request.target_profile,
        intent,
        request,
    )?;
    bind_closure(core, target, request, closure)?;
    let (target_name, lowered) = single_text_map_entry(required_map(target, "intents", SUBJECT)?)
        .ok_or_else(|| unsupported("Target IR has exactly one intent"))?;
    if target_name != intent_name {
        return Err(unsupported("Target IR lowers a different intent"));
    }
    let has_steps = !required_array(lowered, "steps", SUBJECT)?.is_empty();
    let actual = &closure.package.artifact.artifact.bytes;
    let certificate = carried_certificate(actual);
    let expected = expected_package(
        request,
        closure,
        source_domain,
        (intent_name, intent, lowered),
        has_steps,
        &configuration,
        certificate.as_deref(),
    )?;
    let judged = crate::effect_package::verify_effect_package(actual);
    let refusal = if judged.is_err() {
        Some((REFUSED, "the effect-program judgment refuses the package"))
    } else if actual != &expected {
        Some((
            MISMATCH,
            "the package is not the one this compiler request determines",
        ))
    } else {
        None
    };
    let reason = match judged {
        Err(EffectPackageRefusal::UnsupportedProgram(program)) => Some(program),
        _ => None,
    };
    report(request, closure, refusal, reason.as_ref())
}

/// The diagnostic naming the check that refused the program: its code extends
/// [`REFUSED`], so the list stays strictly ascending. Like every provider
/// result it is independent of the host's response limits; its path is
/// bounded, so it never exceeds a few hundred bytes.
fn reason_diagnostic(program: &ProgramRefusal) -> Diagnostic {
    Diagnostic {
        code: format!("{REFUSED}.{}", program.reason().code()),
        severity: DiagnosticSeverity::Error,
        message: format!("refused at {}", program.path()),
        repair: None,
    }
}

fn report(
    request: &VerificationRequestV1,
    closure: &ClosureInputs<'_>,
    refusal: Option<(&str, &str)>,
    reason: Option<&ProgramRefusal>,
) -> Result<VerificationSuccessV1, ProviderRefusalV1> {
    let (outcome, diagnostics, bytes) = match refusal {
        None => ("accepted", Vec::new(), Vec::new()),
        Some((code, message)) => {
            let first = Diagnostic {
                code: code.to_owned(),
                severity: DiagnosticSeverity::Error,
                message: message.to_owned(),
                repair: None,
            };
            let second = reason.map(reason_diagnostic);
            (
                "rejected",
                std::iter::once(first).chain(second).collect(),
                code.as_bytes().to_vec(),
            )
        }
    };
    let report = build_report(
        &closure.package.artifact.reference,
        &request.target_ir.reference,
        &closure.result_projection.artifact.reference,
        outcome,
        bytes,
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

fn policy<'a>(value: &'a Value, key: &str) -> Result<&'a [u8], ProviderRefusalV1> {
    match map_field(value, key) {
        Some(Value::Bytes(bytes))
            if !bytes.is_empty()
                && bytes.len() <= MAX_POLICY_BYTES
                && decode_canonical_cbor_v1(bytes).is_ok() =>
        {
            Ok(bytes)
        }
        _ => Err(unsupported(
            "configuration policy bytes are not bounded canonical CBOR",
        )),
    }
}

fn number(value: &Value, key: &str, max: u64) -> Result<u64, ProviderRefusalV1> {
    match map_field(value, key) {
        Some(Value::Integer(number)) => u64::try_from(*number)
            .ok()
            .filter(|number| *number <= max)
            .ok_or_else(|| unsupported("configuration limit is out of range")),
        _ => Err(unsupported("configuration limit is not an integer")),
    }
}

fn exact_keys(value: &Value, keys: &[&str]) -> bool {
    matches!(value, Value::Map(entries)
        if entries.len() == keys.len()
            && entries.iter().all(|(key, _)| matches!(key, Value::Text(key) if keys.contains(&key.as_str()))))
}

/// The effect configuration, whose catalog must be the one the selected
/// target profile pins.
fn configuration<'a>(
    value: &'a Value,
    profile: &BoundArtifact,
) -> Result<Configuration<'a>, ProviderRefusalV1> {
    let mut keys = vec![
        "apiVersion",
        "programKind",
        "identityLaw",
        "intrinsicCatalog",
        "graphSchema",
        "footprintLaw",
        "maxInputBytes",
        "maxResultBytes",
        "maxAllocatedBytes",
        "budgetCeiling",
        "authorityProfile",
    ];
    // Graph reads are declared with the bounded-read configuration's record.
    let graph_reads = map_field(value, "graphReads");
    if let Some(declared) = graph_reads {
        keys.push("graphReads");
        super::effect_program::graph_reads(declared)
            .map_err(|()| unsupported("configuration graph-read declaration is invalid"))?;
    }
    let budget = map_field(value, "budgetCeiling");
    if !exact_keys(value, &keys)
        || !is_configuration(value)
        || map_field(value, "identityLaw") != Some(&Value::Integer(1))
        || !budget.is_some_and(|budget| exact_keys(budget, &["steps", "readBytes", "writeBytes"]))
    {
        return Err(unsupported(
            "configuration is not the current effect configuration",
        ));
    }
    let budget = budget.ok_or_else(|| unsupported("configuration has no budget ceiling"))?;
    let authority = text_field(value, "authorityProfile")
        .filter(|label| !label.is_empty())
        .ok_or_else(|| unsupported("configuration has no authority profile label"))?;
    let configuration = Configuration {
        catalog: policy(value, "intrinsicCatalog")?,
        graph_schema: policy(value, "graphSchema")?,
        footprint_law: policy(value, "footprintLaw")?,
        max_input: number(value, "maxInputBytes", 65_536)?,
        max_result: number(value, "maxResultBytes", 65_536)?,
        max_allocated: number(
            value,
            "maxAllocatedBytes",
            crate::effect_package::MAX_ALLOCATED_BYTES,
        )?,
        steps: number(budget, "steps", u64::MAX)?,
        read_bytes: number(budget, "readBytes", u64::MAX)?,
        write_bytes: number(budget, "writeBytes", u64::MAX)?,
        authority,
        graph_reads,
    };
    if configuration.steps == 0 {
        return Err(unsupported("configuration step ceiling is zero"));
    }
    let profile = validate_bound(profile, "edict.target-profile/v1")?;
    // The catalog coordinate, which is also its digest domain, is the one the
    // selected profile's namespace pins.
    let coordinate = format!(
        "{}@{}",
        text_field(&profile, "id").unwrap_or_default(),
        text_field(&profile, "version").unwrap_or_default()
    );
    let catalog_domain = super::intrinsic_names::namespace(&coordinate)
        .ok_or_else(|| unsupported("the target profile names no effect intrinsic namespace"))?
        .catalog;
    let catalog = decode_canonical_cbor_v1(configuration.catalog)
        .map_err(|_| unsupported("configuration catalog is not canonical"))?;
    let identity = digest_canonical_value_bytes_v1(catalog_domain, &catalog)
        .map_err(|_| unsupported("configuration catalog identity cannot be computed"))?;
    let pinned = canonical_map([
        ("id", canonical_text(catalog_domain)),
        (
            "digest",
            Value::Array(vec![
                canonical_text("sha256"),
                Value::Bytes(identity.to_vec()),
            ]),
        ),
    ]);
    if map_field(&profile, "intrinsics") != Some(&pinned) {
        return Err(unsupported(
            "configuration catalog is not the one the target profile pins",
        ));
    }
    Ok(configuration)
}

/// The Target IR names this Core, profile and lawpack, and the Core imports
/// exactly that lawpack.
fn bind_closure(
    core: &Value,
    target: &Value,
    request: &VerificationRequestV1,
    closure: &ClosureInputs<'_>,
) -> Result<(), ProviderRefusalV1> {
    if !EFFECT_TARGET_IRS.contains(&request.target_ir.reference.coordinate.as_str()) {
        return Err(unsupported(
            "Target IR is not bound as the ordered echo.span-ir/v2 or the structured echo.span-ir/v3",
        ));
    }
    if text_field(target, "sourceCoreCoordinate")
        != Some(request.core.reference.coordinate.as_str())
    {
        return Err(unsupported("Target IR lowers a different Core coordinate"));
    }
    let field = |value: &Value, key: &str| {
        map_field(value, key)
            .cloned()
            .ok_or_else(|| unsupported("a closure reference is missing"))
    };
    require_resource_ref(
        &field(target, "targetProfile")?,
        &request.target_profile,
        SUBJECT,
        "effect Target IR target profile reference",
    )?;
    let profile = validate_bound(&request.target_profile, "edict.target-profile/v1")?;
    // @1 is frozen: authored flat v2 artifacts historically use its v1 profile.
    if request.target_profile.reference.coordinate == "echo.dpo@2"
        && text_field(required_map(&profile, "targetIr", SUBJECT)?, "id")
            != Some(request.target_ir.reference.coordinate.as_str())
    {
        return Err(unsupported(
            "Target IR domain does not match the bound target profile",
        ));
    }
    let semantic = field(target, "semanticClosure")?;
    require_resource_ref(
        &field(&semantic, "sourceCore")?,
        &request.core,
        SUBJECT,
        "effect Target IR source Core reference",
    )?;
    let lawpacks = required_array(&semantic, "lawpacks", SUBJECT)?;
    let [lawpack] = lawpacks.as_slice() else {
        return Err(unsupported("Target IR names exactly one lawpack"));
    };
    require_resource_ref(
        lawpack,
        &closure.lawpack.artifact,
        SUBJECT,
        "effect Target IR lawpack reference",
    )?;
    let imports: Vec<&Value> = required_array(core, "imports", SUBJECT)?
        .iter()
        .filter(|import| text_field(import, "kind") == Some("lawpack"))
        .collect();
    let [import] = imports.as_slice() else {
        return Err(unsupported("Core imports exactly one lawpack"));
    };
    require_resource_ref(
        &field(import, "ref")?,
        &closure.lawpack.artifact,
        SUBJECT,
        "effect Core lawpack import reference",
    )
}

fn raw(artifact: &BoundArtifact) -> Value {
    Value::Bytes(artifact.artifact.bytes.clone())
}

/// The identity of an artifact the executable-operation route has already
/// bound: its reference digest, which that route checked equals the digest of
/// the decoded artifact under exactly this domain.
fn identity(artifact: &BoundArtifact, domain: &str) -> Result<Value, ProviderRefusalV1> {
    if artifact.artifact.domain != domain || artifact.reference.digest.bytes.len() != 32 {
        return Err(unsupported(
            "an artifact identity is not bound under its domain",
        ));
    }
    Ok(Value::Bytes(artifact.reference.digest.bytes.clone()))
}

fn label(value: &str) -> Value {
    Value::Bytes(profile_digest(value).to_vec())
}

fn integer(value: u64) -> Value {
    Value::Integer(i128::from(value))
}

/// The program envelope with the Target IR intent's `effectBound` and `effectKeys`
/// carried as `effect_profile` and `key_declaration`, exactly as the lowerer
/// writes them (ruling C022 rules 3 and 6). An intent without the carriage
/// leaves the envelope unchanged.
fn with_effect_profile(program: Value, intent: &Value) -> Result<Value, ProviderRefusalV1> {
    let refuse = || unsupported("the intent's effect carriage is malformed");
    let field = |value: &Value, key: &str| match value {
        Value::Map(fields) => fields
            .iter()
            .find_map(|(k, v)| (k == &canonical_text(key)).then_some(v.clone())),
        _ => None,
    };
    let (bound, keys) = match (field(intent, "effectBound"), field(intent, "effectKeys")) {
        (None, None) => return Ok(program),
        (Some(bound), Some(Value::Bytes(keys))) => (bound, keys),
        _ => return Err(refuse()),
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:effect-key-declaration:v1\0");
    hasher.update(&keys);
    let profile = canonical_map([
        ("profile", canonical_text("ambyte.effect/v1")),
        ("tariff", field(&bound, "tariff").ok_or_else(refuse)?),
        (
            "bound",
            canonical_map([
                ("form", field(&bound, "form").ok_or_else(refuse)?),
                ("units", field(&bound, "units").ok_or_else(refuse)?),
            ]),
        ),
        ("keys", Value::Bytes(hasher.finalize().as_bytes().to_vec())),
    ]);
    let Value::Map(mut fields) = program else {
        return Err(refuse());
    };
    fields.push((canonical_text("effect_profile"), profile));
    fields.push((canonical_text("key_declaration"), Value::Bytes(keys)));
    Ok(Value::Map(fields))
}

/// The typing certificate (ruling C020) the submitted package's program
/// carries, if it decodes to one. [`verify_effect_package`] checks it with the
/// shared judgment that records it, so the expected package carries the same
/// bytes only when that check accepts; a package without one is refused
/// (flyingrobots/echo#1241).
///
/// [`verify_effect_package`]: crate::effect_package::verify_effect_package
fn carried_certificate(package: &[u8]) -> Option<Vec<u8>> {
    let field = |value: &Value, key: &str| match value {
        Value::Map(fields) => fields
            .iter()
            .find(|(k, _)| matches!(k, Value::Text(text) if text == key))
            .map(|(_, v)| v.clone()),
        _ => None,
    };
    let Some(Value::Bytes(program)) = field(&decode_canonical_cbor_v1(package).ok()?, "program")
    else {
        return None;
    };
    match field(
        &decode_canonical_cbor_v1(&program).ok()?,
        "typing_certificate",
    )? {
        Value::Bytes(certificate) => Some(certificate),
        _ => None,
    }
}

/// The exact package the request determines, carrying `certificate` beside
/// the compiled program when the submitted package carries one.
#[allow(
    clippy::too_many_lines,
    reason = "The expected wire projection is kept in one place, field for field."
)]
#[allow(
    clippy::too_many_arguments,
    reason = "The package inputs plus the submitted typing certificate it carries."
)]
fn expected_package(
    request: &VerificationRequestV1,
    closure: &ClosureInputs<'_>,
    source_domain: &str,
    (intent, core_intent, carriage): (&str, &Value, &Value),
    has_steps: bool,
    configuration: &Configuration<'_>,
    certificate: Option<&[u8]>,
) -> Result<Vec<u8>, ProviderRefusalV1> {
    let output = text_field(core_intent, "output")
        .ok_or_else(|| unsupported("intent has no output type"))?;
    let encode = |value: &Value| {
        encode_canonical_cbor_v1(value)
            .map_err(|_| unsupported("the expected package cannot be encoded"))
    };
    let lowering = if has_steps {
        canonical_map([
            ("source_artifact", raw(&closure.source.artifact)),
            ("lawpack_artifact", raw(&closure.lawpack.artifact)),
            ("adapter_artifact", raw(&closure.adapter.artifact)),
            ("target_profile_artifact", raw(&request.target_profile)),
            (
                "intrinsics_artifact",
                Value::Bytes(configuration.catalog.to_vec()),
            ),
        ])
    } else {
        Value::Null
    };
    let bundle = encode(&canonical_map([
        ("schema", canonical_text(BUNDLE_SCHEMA)),
        ("intent", canonical_text(intent)),
        ("core_artifact", raw(&request.core)),
        ("target_ir_artifact", raw(&request.target_ir)),
        ("lawpack_exports_artifact", raw(&closure.exports.artifact)),
        ("lowering_artifacts", lowering),
    ]))?;
    let core_identity = identity(&request.core, CORE_DOMAIN)?;
    let target_identity = identity(&request.target_ir, TARGET_IR_DOMAIN)?;
    let mut footprint = blake3::Hasher::new();
    footprint.update(b"echo:operation-footprint-law:v1\0");
    footprint.update(configuration.footprint_law);
    let program = canonical_map([
        ("schema", canonical_text("echo.operation-program/v1")),
        ("kind", canonical_text(PROGRAM_KIND)),
        (
            "interpreter_profile_identity",
            label("echo.operation-interpreter.edict-effect/v1"),
        ),
        (
            "intrinsic_profile_identity",
            label("echo.operation-intrinsics.edict-effect/v1"),
        ),
        ("compiled_program", Value::Bytes(bundle)),
        ("target_ir_identity", target_identity.clone()),
        ("identity_law", Value::Integer(1)),
        (
            "graph_schema",
            Value::Bytes(configuration.graph_schema.to_vec()),
        ),
        (
            "footprint_law",
            Value::Bytes(configuration.footprint_law.to_vec()),
        ),
        ("max_input_bytes", integer(configuration.max_input)),
        ("max_result_bytes", integer(configuration.max_result)),
        ("max_allocated_bytes", integer(configuration.max_allocated)),
        ("output_type", canonical_text(output)),
    ]);
    // A graph-reading program carries its configuration's declaration.
    let program = match (program, configuration.graph_reads) {
        (Value::Map(mut fields), Some(declared)) => {
            fields.push((canonical_text("graph_reads"), declared.clone()));
            Value::Map(fields)
        }
        (program, _) => program,
    };
    let program = with_effect_profile(program, carriage)?;
    let program = match (program, certificate) {
        (Value::Map(mut fields), Some(certificate)) => {
            fields.push((
                canonical_text("typing_certificate"),
                Value::Bytes(certificate.to_vec()),
            ));
            Value::Map(fields)
        }
        (program, _) => program,
    };
    let program = encode(&program)?;
    let mut package = vec![
        (canonical_text("schema"), canonical_text(PACKAGE_SCHEMA)),
        (
            canonical_text("operation_coordinate"),
            canonical_text(&format!("{}.{intent}", request.core.reference.coordinate)),
        ),
        (
            canonical_text("authority_profile_identity"),
            label(configuration.authority),
        ),
        (
            canonical_text("semantic_closure"),
            canonical_map([
                (
                    "edict_source_identity",
                    identity(&closure.source.artifact, source_domain)?,
                ),
                ("canonical_meaning_identity", core_identity.clone()),
                ("core_identity", core_identity),
                ("target_ir_identity", target_identity),
                (
                    "application_schema_coordinate",
                    canonical_text(&closure.exports.artifact.reference.coordinate),
                ),
                (
                    "application_schema_identity",
                    identity(&closure.exports.artifact, EXPORTS_DOMAIN)?,
                ),
            ]),
        ),
        (canonical_text("program"), Value::Bytes(program)),
        (
            canonical_text("budget_ceiling"),
            canonical_map([
                ("steps", integer(configuration.steps)),
                ("read_bytes", integer(configuration.read_bytes)),
                ("write_bytes", integer(configuration.write_bytes)),
            ]),
        ),
        (
            canonical_text("footprint_contract_identity"),
            Value::Bytes(footprint.finalize().as_bytes().to_vec()),
        ),
    ];
    package.extend(
        PACKAGE_PROFILES
            .into_iter()
            .map(|(key, profile)| (canonical_text(key), label(profile))),
    );
    encode(&Value::Map(package))
}
