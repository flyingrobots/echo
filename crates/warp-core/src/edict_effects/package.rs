// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The authored-effect payload of the single current operation program.
use super::{EffectFootprintLaw, EffectGraphSchema, EFFECT_ALLOCATION_CEILING_V1};
use crate::edict_pure::{
    values::{bytes, exact_fields, field, number, require_text, text},
    EvaluationError,
};
use echo_edict_canonical::CanonicalValueV1 as Value;

/// Refusal while preparing a pinned effect publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EffectPackageError {
    /// The exact bytes differ from the requested current package identity.
    #[error("effect package identity mismatch")]
    IdentityMismatch,
    /// The publication has malformed or inconsistent fields or profiles.
    #[error("invalid effect package")]
    InvalidPackage,
}
/// Prepared authored-effect program payload, without execution authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectProgram {
    value: Value,
    identity: crate::Hash,
    compiled: Vec<u8>,
    compiled_contract: super::compiled_program::CompiledProgram,
    schema: EffectGraphSchema,
    law: EffectFootprintLaw,
    target_ir: [u8; 32],
    footprint: [u8; 32],
    output_type: String,
    max_input_bytes: u64,
    max_result_bytes: u64,
    max_allocated_bytes: u64,
    /// The graph-read declaration, present exactly when a step reads the graph.
    graph_reads: Option<crate::edict_read::GraphReads>,
    /// The typing certificate (C020), required at admission.
    certificate: Option<Vec<u8>>,
    /// The executable program, prepared once when admission validates the
    /// compiled binding (C020 T6). Derived from the fields above.
    prepared: PreparedProgram,
    /// The Ambyte effect profile (C022), present with its key declaration.
    profile: Option<super::EffectProfileV1>,
}
/// The admitted program's executable form. Equality and identity come from
/// the package bytes it was prepared from, so it compares equal always.
#[derive(Clone, Default)]
struct PreparedProgram(std::sync::OnceLock<super::execution::Program>);
impl PartialEq for PreparedProgram {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for PreparedProgram {}
impl std::fmt::Debug for PreparedProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PreparedProgram")
            .field(&self.0.get().is_some())
            .finish()
    }
}
impl EffectProgram {
    /// Whether the package carries the Ambyte effect profile metadata of
    /// ruling C017, condition 1, in the layout of ruling C022 rule 3.
    /// Execution must not begin without it.
    #[must_use]
    pub(crate) const fn has_profile_metadata(&self) -> bool {
        self.profile.is_some()
    }

    /// The decoded effect profile, when the package carries one.
    #[must_use]
    pub const fn effect_profile(&self) -> Option<&super::EffectProfileV1> {
        self.profile.as_ref()
    }

    /// Prepares the program payload, naming the check that refuses it.
    pub(crate) fn from_value(value: &Value) -> Result<Self, super::EffectProgramRefusal> {
        use super::EffectProgramRefusal as R;
        let envelope = |_: EvaluationError| R::ProgramEnvelope;
        let limits = |_: EvaluationError| R::ResourceLimits;
        program_envelope(value).map_err(envelope)?;
        let schema = EffectGraphSchema::from_canonical_bytes(
            bytes(field(value, "graph_schema").map_err(envelope)?).map_err(envelope)?,
        )
        .map_err(|_| R::GraphSchema)?;
        let law_bytes =
            bytes(field(value, "footprint_law").map_err(envelope)?).map_err(envelope)?;
        let law = EffectFootprintLaw::from_canonical_bytes(law_bytes)?;
        let mut footprint = blake3::Hasher::new();
        footprint.update(b"echo:operation-footprint-law:v1\0");
        footprint.update(law_bytes);
        let limit = |name: &str| number(field(value, name)?);
        let max_input_bytes = limit("max_input_bytes").map_err(limits)?;
        let max_result_bytes = limit("max_result_bytes").map_err(limits)?;
        let max_allocated_bytes = limit("max_allocated_bytes").map_err(limits)?;
        let output_type =
            coordinate(field(value, "output_type").map_err(limits)?).map_err(limits)?;
        if max_input_bytes > 65536
            || max_result_bytes > 65536
            || max_allocated_bytes > EFFECT_ALLOCATION_CEILING_V1
            || output_type.len() > 1024
        {
            return Err(R::ResourceLimits);
        }
        let compiled =
            bytes(field(value, "compiled_program").map_err(envelope)?).map_err(envelope)?;
        let compiled_contract = super::compiled_program::CompiledProgram::parse(compiled)
            .map_err(|_| R::CompiledProgram)?;
        let graph_reads = field(value, "graph_reads")
            .ok()
            .map(|declared| {
                crate::edict_read::graph_declaration(
                    declared,
                    compiled_contract.module_coordinate()?,
                )
            })
            .transpose()
            .map_err(|_| R::GraphReadDeclaration)?;
        let profile = match (
            field(value, "effect_profile"),
            field(value, "key_declaration"),
        ) {
            (Err(_), Err(_)) => None,
            (Ok(profile), Ok(declaration)) => Some(super::EffectProfileV1::decode(
                profile,
                bytes(declaration).map_err(|_| R::EffectProfile)?,
            )?),
            _ => return Err(R::EffectProfile),
        };
        Ok(Self {
            profile,
            value: value.clone(),
            identity: crate::echo_operation::program_identity_bytes(
                &echo_edict_canonical::encode_canonical_cbor_v1(value)
                    .map_err(|_| R::ProgramEnvelope)?,
            ),
            compiled: compiled.to_vec(),
            compiled_contract,
            graph_reads,
            schema,
            law,
            target_ir: hash(field(value, "target_ir_identity").map_err(envelope)?)
                .map_err(envelope)?,
            footprint: footprint.finalize().into(),
            output_type: output_type.to_owned(),
            max_input_bytes,
            max_result_bytes,
            max_allocated_bytes,
            certificate: field(value, "typing_certificate")
                .ok()
                .map(|certificate| bytes(certificate).map(<[u8]>::to_vec))
                .transpose()
                .map_err(envelope)?,
            prepared: PreparedProgram::default(),
        })
    }
    pub(crate) fn validate_compiled_binding(
        &self,
        operation: &str,
        core_identity: [u8; 32],
        exports_identity: [u8; 32],
    ) -> Result<(), super::EffectProgramRefusal> {
        let (checked, recomputed, bound) = self.compiled_contract.validate_binding(
            operation,
            core_identity,
            self.target_ir,
            exports_identity,
            &self.output_type,
            self.certificate.as_deref(),
            self.graph_reads.as_ref(),
        )?;
        // flyingrobots/echo#1325: a program that cannot hold its own
        // worst-case allocation is refused here, as the lowerer
        // (flyingrobots/echo#1313) and the verifier (flyingrobots/echo#1319)
        // refuse it, rather than at run time with `BudgetExceeded`.
        let configured = self.max_allocated_bytes;
        if let Some(bound) = bound.filter(|bound| configured < *bound) {
            return Err(super::EffectProgramRefusal::AllocationBelowBound { configured, bound });
        }
        // C022 rule 2: the carried `U` must be the recomputed one.
        if let Some(profile) = &self.profile {
            let super::EffectBoundV1::Constant { units } = profile.bound();
            carried_bound_agrees(units, recomputed)?;
        }
        self.prepare(checked)
            .map_err(|_| super::EffectProgramRefusal::CompiledBinding)
    }
    /// The graph-read declaration check and the one preparation of the
    /// executable program, from the checked certificate.
    fn prepare(
        &self,
        checked: crate::edict_pure::instruction_relation::Checked,
    ) -> Result<(), EvaluationError> {
        // A graph read is a declared capability: admission refuses a graph
        // read without the declaration, a declaration no step uses, and a
        // closure without a declared selector among the module's helpers.
        // Decoding the body before a run also checks the selector's types.
        let (reads, closures) = self.compiled_contract.graph_read_steps()?;
        let admitted = match &self.graph_reads {
            None => reads == 0,
            Some(graph) => {
                reads > 0
                    && (closures == 0
                        || graph
                            .selector
                            .as_deref()
                            .is_some_and(|name| self.compiled_contract.declares_helper(name)))
            }
        };
        if !admitted {
            return Err(EvaluationError::UnsupportedProgram);
        }
        // The package's effect profile is the compiled intent's carriage,
        // copied by the lowerer (ruling C022 rule 6): neither without the
        // other, and the same bound, tariff and declaration bytes.
        match (self.compiled_contract.effect_carriage()?, &self.profile) {
            (None, None) => {}
            (Some((bound, keys)), Some(profile)) => {
                let tariff = text(field(bound, "tariff")?)?;
                let form = text(field(bound, "form")?)?;
                let units = number(field(bound, "units")?)?;
                exact_fields(bound, &["tariff", "form", "units"])?;
                let super::EffectBoundV1::Constant { units: declared } = profile.bound();
                if !(tariff == profile.tariff()
                    && form == "constant"
                    && units == declared
                    && keys == profile.declaration_bytes())
                {
                    return Err(EvaluationError::InvalidArtifact);
                }
            }
            _ => return Err(EvaluationError::InvalidArtifact),
        }
        // Prepare the executable program once, here at admission; every
        // evaluation shares it and types nothing (C020 T6).
        if self.prepared.0.get().is_none() {
            let unbounded = crate::edict_pure::EvaluationLimits {
                max_package_bytes: usize::MAX,
                max_input_bytes: usize::MAX,
                max_steps: u64::MAX,
                max_allocated_bytes: self.max_allocated_bytes,
                max_output_bytes: self.max_result_bytes,
            };
            let program =
                self.compiled_contract
                    .execution(unbounded, self.graph_reads.as_ref(), checked)?;
            let _ = self.prepared.0.set(program);
        }
        Ok(())
    }
    pub(super) const fn identity(&self) -> crate::Hash {
        self.identity
    }
    /// The program prepared at admission, under `limits`. Parses and types
    /// nothing; a program that admission did not prepare is refused.
    pub(super) fn execution(
        &self,
        limits: crate::edict_pure::EvaluationLimits,
    ) -> Result<super::execution::Program, EvaluationError> {
        self.prepared
            .0
            .get()
            .map(|program| program.within(limits))
            .ok_or(EvaluationError::UnsupportedProgram)
    }
    pub(crate) fn to_value(&self) -> Value {
        self.value.clone()
    }
    pub(crate) const fn target_ir_identity(&self) -> [u8; 32] {
        self.target_ir
    }
    pub(crate) const fn footprint_identity(&self) -> [u8; 32] {
        self.footprint
    }
    /// Canonical Core/Target IR/exports bundle bound to the selected intent.
    /// Private read/let/require evaluation and mutation emission use a bound frame.
    /// Mutation validation and installed Action execution remain unfinished.
    #[must_use]
    pub fn compiled_program(&self) -> &[u8] {
        &self.compiled
    }
    /// Executable graph schema from the exact program.
    #[must_use]
    pub const fn graph_schema(&self) -> &EffectGraphSchema {
        &self.schema
    }
    /// Exact footprint law paired with the executable schema.
    #[must_use]
    pub const fn footprint_law(&self) -> &EffectFootprintLaw {
        &self.law
    }
    /// Compiler-declared output type coordinate.
    #[must_use]
    pub fn output_type(&self) -> &str {
        &self.output_type
    }
    /// Maximum canonical input bytes, including framing.
    #[must_use]
    pub const fn max_input_bytes(&self) -> u64 {
        self.max_input_bytes
    }
    /// Maximum canonical result bytes.
    #[must_use]
    pub const fn max_result_bytes(&self) -> u64 {
        self.max_result_bytes
    }
    /// Maximum declared evaluation allocation bytes.
    #[must_use]
    pub const fn max_allocated_bytes(&self) -> u64 {
        self.max_allocated_bytes
    }
}
pub(super) fn hash(value: &Value) -> Result<[u8; 32], EvaluationError> {
    bytes(value)?
        .try_into()
        .map_err(|_| EvaluationError::InvalidArtifact)
}
fn coordinate(value: &Value) -> Result<&str, EvaluationError> {
    let value = text(value)?;
    if value.is_empty() {
        return Err(EvaluationError::InvalidArtifact);
    }
    Ok(value)
}
pub(super) fn domain_hash(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    h.finalize().into()
}

/// The program's exact fields, schema, kind, identity law and profile pins.
fn program_envelope(value: &Value) -> Result<(), EvaluationError> {
    let mut fields = vec![
        "schema",
        "kind",
        "interpreter_profile_identity",
        "intrinsic_profile_identity",
        "compiled_program",
        "target_ir_identity",
        "identity_law",
        "graph_schema",
        "footprint_law",
        "max_input_bytes",
        "max_result_bytes",
        "max_allocated_bytes",
        "output_type",
    ];
    // A program whose steps read the graph declares their ceilings, as
    // the bounded-read configuration does; any other keeps its fields.
    if field(value, "graph_reads").is_ok() {
        fields.push("graph_reads");
    }
    // The typing certificate (ruling C020) is bytes beside
    // `compiled_program`; admission requires it and checks it when it binds
    // the program (#1241).
    if let Ok(certificate) = field(value, "typing_certificate") {
        bytes(certificate)?;
        fields.push("typing_certificate");
    }
    // The Ambyte effect profile and its key declaration (ruling C022 rule 3).
    // Their pairing and contents are checked by `EffectProfileV1::decode`.
    for optional in ["effect_profile", "key_declaration"] {
        if field(value, optional).is_ok() {
            fields.push(optional);
        }
    }
    exact_fields(value, &fields)?;
    require_text(value, "schema", "echo.operation-program/v1")?;
    require_text(value, "kind", "edict-effect-program/v1")?;
    if number(field(value, "identity_law")?)? != 1 {
        return Err(EvaluationError::InvalidArtifact);
    }
    for (key, label) in [
        (
            "interpreter_profile_identity",
            "echo.operation-interpreter.edict-effect/v1",
        ),
        (
            "intrinsic_profile_identity",
            "echo.operation-intrinsics.edict-effect/v1",
        ),
    ] {
        if hash(field(value, key)?)?
            != domain_hash(b"echo:operation-profile:v1\0", label.as_bytes())
        {
            return Err(EvaluationError::InvalidArtifact);
        }
    }
    Ok(())
}

/// C022 rule 2: a profiled package's carried `U` agrees with the bound
/// installation recomputed. A program the shared calculation cannot price
/// (for example a loop without a certified round bound), and a profile
/// without a carriage to price, are refused as `bound-mismatch`: a carried
/// `U` is never admitted unverified.
fn carried_bound_agrees(
    carried: u64,
    recomputed: Option<Result<u64, crate::edict_pure::static_bound::BoundError>>,
) -> Result<(), super::EffectProgramRefusal> {
    match recomputed {
        Some(Ok(units)) if units == carried => Ok(()),
        _ => Err(super::EffectProgramRefusal::BoundMismatch),
    }
}

#[cfg(test)]
mod carried_bound_tests {
    use super::carried_bound_agrees;
    use crate::edict_effects::EffectProgramRefusal;
    use crate::edict_pure::static_bound::BoundError;

    #[test]
    fn only_an_equal_recomputed_bound_agrees() {
        assert_eq!(carried_bound_agrees(2_674, Some(Ok(2_674))), Ok(()));
        for recomputed in [
            Some(Ok(2_673)),
            Some(Ok(2_675)),
            // A loop without a certified bound: the calculation refuses it.
            Some(Err(BoundError::Unsupported("uncertified loop".to_owned()))),
            // A profile whose program carries no bound to price.
            None,
        ] {
            assert_eq!(
                carried_bound_agrees(2_674, recomputed.clone()),
                Err(EffectProgramRefusal::BoundMismatch),
                "{recomputed:?}"
            );
        }
    }
}
