// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use super::bound::{CarriedPair, FieldFault};
use super::{
    instructions,
    model::{GraphReads, Program, MAX_ARTIFACT_BYTES},
    ReadLimits,
};
use crate::edict_pure::{
    model::MAX_PROGRAM_NODES,
    syntax::Parser,
    values::{array, bytes, exact_fields, field, map, number, require_text, text_field},
    EvaluationError as Error, EvaluationLimits,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    CanonicalValueV1 as Value,
};
use echo_edict_semantic_bound::{bounded_read_domain, AMBYTE_TARIFF_2};

const KIND: &str = "compiler-produced-bounded-read/v1";
const PACKAGE_DOMAIN: &str = "echo.operation-package/v1";

/// A refusal of the shared decoding pass: the read decoder's own error, or a
/// bound-field fault of ruling C015 rule 4 steps 2 and 3, which each boundary
/// maps to its own refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PackageRefusal {
    /// The read decoder's error (rule 4 step 1, or step 4 validity).
    Evaluation(Error),
    /// A fault of the bound fields (steps 2 and 3).
    Bound(FieldFault),
}

impl From<Error> for PackageRefusal {
    fn from(error: Error) -> Self {
        Self::Evaluation(error)
    }
}

/// What the shared pass leaves for the later bound steps (5 to 9): the
/// paired fields, if any, and the embedded intent, configuration and Core
/// the domain predicate and the calculation read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Checked {
    /// Both fields, well formed, or `None` when neither is present.
    pub carried: Option<CarriedPair>,
    /// The embedded target IR intent.
    pub intent: Value,
    /// The embedded lowering configuration.
    pub configuration: Value,
    /// The embedded Core artifact.
    pub core: Value,
}

/// The standalone decoder: the shared pass, then C015 rule 4 steps 5 to 7.
/// Every bound refusal is `InvalidArtifact`. It decides membership with the
/// shared domain predicate, before evaluation and without pricing (rule 7),
/// and neither prices nor compares a carried bound.
pub(super) fn package(raw: &[u8], pin: [u8; 32], host: ReadLimits) -> Result<Program, Error> {
    let (program, checked) = decode_inner(raw, pin, host).map_err(|refusal| match refusal {
        PackageRefusal::Evaluation(error) => error,
        PackageRefusal::Bound(_) => Error::InvalidArtifact,
    })?;
    // A graph read takes A1's path at step 2 and runs no membership check.
    if program.graph.is_some() {
        return Ok(program);
    }
    // Step 5: tariff support.
    if checked.carried.as_ref().is_some_and(|carried| {
        carried.embedded.tariff != AMBYTE_TARIFF_2 || carried.package.tariff != AMBYTE_TARIFF_2
    }) {
        return Err(Error::InvalidArtifact);
    }
    // Step 6: membership. Outside the domain, a carried field is refused and
    // a package without either field is accepted (rule 6).
    if bounded_read_domain(&checked.intent, &checked.configuration, &checked.core).is_err() {
        return match checked.carried {
            Some(_) => Err(Error::InvalidArtifact),
            None => Ok(program),
        };
    }
    // Step 7: inside the domain the package must carry its bound.
    if checked.carried.is_none() {
        return Err(Error::InvalidArtifact);
    }
    Ok(program)
}

/// The shared pass for installation, which runs C015 rule 4 steps 5 to 9
/// itself and maps every refusal to its own error.
pub(super) fn package_for_installation(
    raw: &[u8],
    pin: [u8; 32],
    host: ReadLimits,
) -> Result<(Program, Checked), PackageRefusal> {
    decode_inner(raw, pin, host)
}

fn decode_inner(
    raw: &[u8],
    pin: [u8; 32],
    host: ReadLimits,
) -> Result<(Program, Checked), PackageRefusal> {
    if raw.len() > host.evaluation.max_package_bytes.min(MAX_ARTIFACT_BYTES) {
        return Err(Error::PackageTooLarge.into());
    }
    let package = decode(raw).map_err(|_| Error::InvalidArtifact)?;
    if digest(PACKAGE_DOMAIN, &package).map_err(|_| Error::InvalidArtifact)? != pin {
        return Err(Error::PackageIdentityMismatch.into());
    }
    let program = embedded(&package, "program")?;
    exact_fields(
        &program,
        &[
            "schema",
            "kind",
            "intent",
            "core_artifact",
            "target_ir_artifact",
            "lawpack_exports_artifact",
            "lawpack_artifact",
            "lawpack_adapter_artifact",
            "target_configuration_artifact",
            "result_projection_artifact",
            "source_artifact",
        ],
    )?;
    require_text(&program, "schema", "echo.compiler-produced-read-program/v1")?;
    require_text(&program, "kind", KIND)?;
    let core = embedded(&program, "core_artifact")?;
    let target = embedded(&program, "target_ir_artifact")?;
    let exports = embedded(&program, "lawpack_exports_artifact")?;
    let lawpack = embedded(&program, "lawpack_artifact")?;
    let source = embedded(&program, "source_artifact")?;
    let projection = embedded(&program, "result_projection_artifact")?;
    let configuration = embedded(&program, "target_configuration_artifact")?;
    let adapter = embedded(&program, "lawpack_adapter_artifact")?;
    closure(&package, &core, &target, &exports, &lawpack, &source)?;
    require_text(&core, "apiVersion", "edict.core/v1")?;
    require_text(&target, "domain", "echo.span-ir/v2")?;
    require_text(&target, "kind", "orderedTargetIrArtifact")?;
    require_text(&projection, "schema", "edict.result-projection/v1")?;
    let graph = graph_reads(&configuration, text_field(&core, "coordinate")?)?;
    envelope(&package, graph.is_some())?;
    require_text(
        &configuration,
        "apiVersion",
        "echo.operation-lowering-configuration/v1",
    )?;
    require_text(&configuration, "programKind", KIND)?;
    // Ruling C015 rule 4, steps 2 and 3, after the envelope and kind (step 1) and before the program's validity
    // (step 4). Without a single named intent there is no field to check;
    // validity refuses such a program below.
    let carried = match field(field(&target, "intents")?, text_field(&program, "intent")?) {
        Ok(intent) => super::bound::structure(&package, intent, graph.is_some())
            .map_err(PackageRefusal::Bound)?,
        Err(_) => None,
    };
    let reads = number(field(&configuration, "maxReads")?)?;
    let read_bytes = number(field(&configuration, "maxReadBytes")?)?;
    if !(1..=65_536).contains(&reads) || !(1..=67_108_864).contains(&read_bytes) {
        return Err(Error::InvalidArtifact.into());
    }
    let name = text_field(&program, "intent")?;
    if map(field(&core, "intents")?)?.len() != 1 || map(field(&target, "intents")?)?.len() != 1 {
        return Err(Error::UnsupportedProgram.into());
    }
    let intent = field(field(&core, "intents")?, name)?;
    let target_intent = field(field(&target, "intents")?, name)?;
    require_text(
        intent,
        "requiredOperationProfile",
        "continuum.profile.read-only/v1",
    )?;
    require_text(
        target_intent,
        "operationProfile",
        "continuum.profile.read-only/v1",
    )?;
    if field(target_intent, "externalActionRequests").is_ok() {
        return Err(Error::UnsupportedProgram.into());
    }
    let coordinate = format!("{}.{}", text_field(&core, "coordinate")?, name);
    require_text(&package, "operation_coordinate", &coordinate)?;
    require_text(&projection, "operationCoordinate", &coordinate)?;
    let body = field(intent, "body")?;
    // Provider scopes identify the input by identity, not declaration order.
    let input_local = array(field(body, "locals")?)?
        .iter()
        .find(|local| text_field(local, "id") == Ok("arg.0"))
        .ok_or(Error::InvalidArtifact)?;
    let input_id = text_field(input_local, "id")?.to_owned();
    if text_field(input_local, "type")? != text_field(intent, "input")? {
        return Err(Error::InvalidArtifact.into());
    }
    let mut parser = Parser {
        types: field(&core, "types")?,
        coordinate: text_field(&core, "coordinate")?,
        remaining: MAX_PROGRAM_NODES,
        certified: None,
    };
    let input_type = parser.ty(text_field(intent, "input")?, 0)?;
    let output_type = parser.ty(text_field(intent, "output")?, 0)?;
    let ordered = instructions::parse(target_intent, &mut parser, &input_id, graph.is_some())?;
    if ordered.read_producers.len() as u64 > reads {
        return Err(Error::InvalidArtifact.into());
    }
    let result = parser.expr(field(target_intent, "result")?, 0)?;
    if result != parser.expr(field(body, "result")?, 0)?
        || result
            != parser.projection(
                field(&projection, "expression")?,
                &input_id,
                &ordered.pure_producers,
                &ordered.read_producers,
                0,
            )?
    {
        return Err(Error::InvalidArtifact.into());
    }
    if field(target_intent, "basis")? != field(intent, "basis")?
        || field(target_intent, "inputConstraints")? != field(intent, "inputConstraints")?
    {
        return Err(Error::InvalidArtifact.into());
    }
    let basis = parser.expr(field(intent, "basis")?, 0)?;
    let mut constraints = Vec::new();
    for constraint in array(field(target_intent, "inputConstraints")?)? {
        constraints.push((
            text_field(constraint, "coordinate")?.to_owned(),
            parser.predicate(field(constraint, "predicate")?, 0)?,
        ));
    }
    let evaluation = budget(
        &package,
        intent,
        target_intent,
        &adapter,
        &projection,
        host.evaluation,
    )?;
    let helpers = crate::edict_pure::functions::decode(&core, &exports, &mut parser)?;
    let mut expressions = vec![&basis, &result];
    let mut predicates: Vec<_> = constraints.iter().map(|(_, predicate)| predicate).collect();
    for instruction in &ordered.ordered {
        match instruction {
            super::model::Instruction::Read(read) => expressions.push(&read.input),
            super::model::Instruction::Let { value, .. } => expressions.push(value),
            super::model::Instruction::Require { predicate, .. } => predicates.push(predicate),
        }
    }
    crate::edict_pure::functions::check_roots(&helpers, expressions, predicates)?;
    for instruction in &ordered.ordered {
        let super::model::Instruction::Read(read) = instruction else {
            continue;
        };
        if let super::model::ReadKind::Closure(shape) = &read.kind {
            // The selector is the declared source helper, never a shape match.
            let selector = graph
                .as_ref()
                .and_then(|graph| graph.selector.as_deref())
                .and_then(|name| helpers.get(name))
                .ok_or(Error::UnsupportedProgram)?;
            super::graph::selector_conforms(selector, shape)?;
        }
    }
    let checked = Checked {
        carried,
        intent: target_intent.clone(),
        configuration,
        core: core.clone(),
    };
    let program = Program {
        input_id,
        input_type,
        output_type,
        basis,
        constraints,
        instructions: ordered.ordered,
        result,
        helpers,
        limits: ReadLimits {
            evaluation,
            max_reads: host.max_reads.min(reads),
            max_read_bytes: host.max_read_bytes.min(read_bytes),
        },
        graph,
    };
    Ok((program, checked))
}

/// The optional graph-read declaration of the lowering configuration.
///
/// Its absence is the node-atom-only configuration, whose packages keep their
/// explicit node aperture contract unchanged. Its presence declares the scan,
/// node and depth ceilings and, for closure reads, the selector helper.
fn graph_reads(configuration: &Value, coordinate: &str) -> Result<Option<GraphReads>, Error> {
    let Ok(declared) = field(configuration, "graphReads") else {
        exact_fields(
            configuration,
            &["apiVersion", "programKind", "maxReads", "maxReadBytes"],
        )?;
        return Ok(None);
    };
    exact_fields(
        configuration,
        &[
            "apiVersion",
            "programKind",
            "maxReads",
            "maxReadBytes",
            "graphReads",
        ],
    )?;
    graph_declaration(declared, coordinate).map(Some)
}

/// One `graphReads` record: the scan, node and depth ceilings and, when
/// declared, the selector helper, qualified by the module `coordinate`.
///
/// The bounded-read configuration and the authored-effect package carry the
/// same record, so both routes bound graph reads identically.
pub(crate) fn graph_declaration(declared: &Value, coordinate: &str) -> Result<GraphReads, Error> {
    let mut names = vec!["maxEdgeScans", "maxClosureNodes", "maxClosureDepth"];
    let selector = if let Ok(name) = field(declared, "closureSelector") {
        names.push("closureSelector");
        let name = crate::edict_pure::values::text(name)?;
        if name.is_empty() || name.len() > 1024 {
            return Err(Error::InvalidArtifact);
        }
        Some(format!("{coordinate}.{name}"))
    } else {
        None
    };
    exact_fields(declared, &names)?;
    let graph = GraphReads {
        max_edge_scans: number(field(declared, "maxEdgeScans")?)?,
        max_closure_nodes: number(field(declared, "maxClosureNodes")?)?,
        max_closure_depth: number(field(declared, "maxClosureDepth")?)?,
        selector,
    };
    if !(1..=65_536).contains(&graph.max_edge_scans)
        || graph.max_closure_nodes > 4096
        || graph.max_closure_depth > 256
    {
        return Err(Error::InvalidArtifact);
    }
    Ok(graph)
}

fn envelope(package: &Value, graph_reads: bool) -> Result<(), Error> {
    // `semantic_bound` is a known key (C015 rule 4 step 1); its presence and
    // value are decided by the bound steps, never by this key set.
    let mut fields = vec![
        "schema",
        "program",
        "package_kind",
        "budget_ceiling",
        "semantic_closure",
        "operation_coordinate",
        "target_profile_identity",
        "authority_profile_identity",
        "footprint_contract_identity",
        "interpreter_profile_identity",
    ];
    if field(package, super::bound::PACKAGE).is_ok() {
        fields.push(super::bound::PACKAGE);
    }
    exact_fields(package, &fields)?;
    require_text(package, "schema", PACKAGE_DOMAIN)?;
    require_text(package, "package_kind", KIND)?;
    for (key, profile) in [
        (
            "authority_profile_identity",
            "echo.operation.authority.explicit-read-view/v1",
        ),
        (
            "footprint_contract_identity",
            // Discovered graph material cannot be named by an explicit node
            // aperture, so a graph-read package declares the typed contract.
            if graph_reads {
                "echo.operation.footprint.typed-graph-read-aperture/v1"
            } else {
                "echo.operation.footprint.explicit-node-read-aperture/v1"
            },
        ),
        (
            "interpreter_profile_identity",
            "echo.operation-interpreter.compiler-produced-bounded-read/v1",
        ),
    ] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"echo:operation-profile:v1\0");
        hash.update(&(profile.len() as u64).to_le_bytes());
        hash.update(profile.as_bytes());
        if bytes(field(package, key)?)? != hash.finalize().as_bytes() {
            return Err(Error::UnsupportedProgram);
        }
    }
    Ok(())
}

fn closure(
    package: &Value,
    core: &Value,
    target: &Value,
    exports: &Value,
    lawpack: &Value,
    source: &Value,
) -> Result<(), Error> {
    let closure = field(package, "semantic_closure")?;
    let source_domain = if matches!(source, Value::Bytes(_)) {
        "edict.source/v1"
    } else {
        echo_edict_canonical::source_closure::source_closure_root_v1(
            source,
            text_field(core, "coordinate")?,
        )
        .map_err(|_| Error::InvalidArtifact)?;
        "edict.source-closure/v1"
    };
    for (key, domain, value) in [
        ("core_identity", "edict.core.module/v1", core),
        ("target_ir_identity", "edict.target-ir.artifact/v1", target),
        (
            "application_schema_identity",
            "edict.lawpack-exports/v1",
            exports,
        ),
        ("lawpack_identity", "edict.lawpack/v1", lawpack),
        ("edict_source_identity", source_domain, source),
    ] {
        if bytes(field(closure, key)?)?
            != digest(domain, value).map_err(|_| Error::InvalidArtifact)?
        {
            return Err(Error::InvalidArtifact);
        }
    }
    Ok(())
}

fn embedded(program: &Value, key: &str) -> Result<Value, Error> {
    decode(bytes(field(program, key)?)?).map_err(|_| Error::InvalidArtifact)
}

fn budget(
    package: &Value,
    intent: &Value,
    target: &Value,
    adapter: &Value,
    projection: &Value,
    host: EvaluationLimits,
) -> Result<EvaluationLimits, Error> {
    let budget = field(package, "budget_ceiling")?;
    let core = field(intent, "coreEvaluationBudget")?;
    if field(target, "coreEvaluationBudget")? != core {
        return Err(Error::InvalidArtifact);
    }
    let profiles = map(field(adapter, "operationProfiles")?)?;
    let [(_, profile)] = profiles else {
        return Err(Error::UnsupportedProgram);
    };
    if field(
        field(adapter, "budgets")?,
        text_field(profile, "budgetObligation")?,
    )? != core
    {
        return Err(Error::InvalidArtifact);
    }
    for (key, name) in [
        ("max_steps", "maxSteps"),
        ("max_allocated_bytes", "maxAllocatedBytes"),
        ("max_output_bytes", "maxOutputBytes"),
    ] {
        if field(budget, key)? != field(core, name)? {
            return Err(Error::InvalidArtifact);
        }
    }
    Ok(EvaluationLimits {
        max_steps: host.max_steps.min(number(field(budget, "max_steps")?)?),
        max_allocated_bytes: host
            .max_allocated_bytes
            .min(number(field(budget, "max_allocated_bytes")?)?),
        max_output_bytes: host
            .max_output_bytes
            .min(number(field(budget, "max_output_bytes")?)?)
            .min(number(field(projection, "maxOutputBytes")?)?),
        ..host
    })
}
