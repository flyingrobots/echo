// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Current compiler-artifact binding and ordered or structured instruction
//! correspondence.
use crate::edict_pure::{
    values::{array, exact_fields, field, map, number, require_text, text, text_field},
    EvaluationError as Error,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    CanonicalValueV1 as Value,
};

/// The ordered Target IR contract.
const ORDERED_TARGET_IR: &str = "echo.span-ir/v2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CompiledProgram {
    module: Value,
    identity: [u8; 32],
    target: Value,
    target_identity: [u8; 32],
    exports_identity: [u8; 32],
    intent: String,
    exports: Value,
    lowering: Value,
}
/// What admission learns from a checked binding: the checked certificate,
/// the recomputed `U` when the intent carries one, and the static allocation
/// bound in bytes when the shared core-cost judgment prices the program
/// (flyingrobots/echo#1325).
pub(super) type CheckedBinding = (
    crate::edict_pure::instruction_relation::Checked,
    Option<Result<u64, crate::edict_pure::static_bound::BoundError>>,
    Option<u64>,
);

impl CompiledProgram {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let bundle = decode(bytes).map_err(|_| Error::InvalidArtifact)?;
        exact_fields(
            &bundle,
            &[
                "schema",
                "intent",
                "core_artifact",
                "target_ir_artifact",
                "lawpack_exports_artifact",
                "lowering_artifacts",
            ],
        )?;
        require_text(
            &bundle,
            "schema",
            "echo.compiler-produced-effect-program/v1",
        )?;
        let intent = text_field(&bundle, "intent")?.to_owned();
        if intent.is_empty() {
            return Err(Error::InvalidArtifact);
        }
        let embedded = |key| {
            decode(crate::edict_pure::values::bytes(field(&bundle, key)?)?)
                .map_err(|_| Error::InvalidArtifact)
        };
        let module = embedded("core_artifact")?;
        let target = embedded("target_ir_artifact")?;
        let exports = embedded("lawpack_exports_artifact")?;
        exact_fields(
            &target,
            &[
                "domain",
                "kind",
                "intents",
                "targetProfile",
                "semanticClosure",
                "sourceCoreCoordinate",
            ],
        )?;
        // The ordered contract admits only a flat order of instruction ids;
        // the structured one adds `for` and `branch` entries, and the
        // lowering relation admits it only under `echo.dpo@2`.
        match (text_field(&target, "domain")?, text_field(&target, "kind")?) {
            (ORDERED_TARGET_IR, "orderedTargetIrArtifact") => {
                for (_, intent) in map(field(&target, "intents")?)? {
                    for entry in array(field(intent, "executionOrder")?)? {
                        text(entry)?;
                    }
                }
            }
            (
                crate::edict_pure::control_order::STRUCTURED_TARGET_IR,
                "structuredTargetIrArtifact",
            ) => {}
            _ => return Err(Error::UnsupportedProgram),
        }
        exact_fields(
            &exports,
            &[
                "types",
                "effects",
                "constants",
                "obstructions",
                "pureFunctions",
                "operationProfiles",
            ],
        )?;
        array(field(&exports, "types")?)?;
        map(field(&exports, "operationProfiles")?)?;
        for key in ["effects", "constants", "obstructions", "pureFunctions"] {
            array(field(&exports, key)?)?;
        }
        let target_identity =
            digest("edict.target-ir.artifact/v1", &target).map_err(|_| Error::InvalidArtifact)?;
        let exports_identity =
            digest("edict.lawpack-exports/v1", &exports).map_err(|_| Error::InvalidArtifact)?;
        let mut fields = vec![
            "apiVersion",
            "coordinate",
            "imports",
            "types",
            "intents",
            "requiredCoreCapabilities",
        ];
        if field(&module, "functions").is_ok() {
            fields.push("functions");
        }
        exact_fields(&module, &fields)?;
        require_text(&module, "apiVersion", "edict.core/v1")?;
        if text_field(&module, "coordinate")?.is_empty()
            || map(field(&module, "intents")?)?.is_empty()
        {
            return Err(Error::InvalidArtifact);
        }
        array(field(&module, "imports")?)?;
        map(field(&module, "types")?)?;
        if let Ok(functions) = field(&module, "functions") {
            if map(functions)?.is_empty() {
                return Err(Error::InvalidArtifact);
            }
        }
        for capability in array(field(&module, "requiredCoreCapabilities")?)? {
            text(capability)?;
        }
        let identity =
            digest("edict.core.module/v1", &module).map_err(|_| Error::InvalidArtifact)?;
        require_text(
            &target,
            "sourceCoreCoordinate",
            text_field(&module, "coordinate")?,
        )?;
        let source = field(field(&target, "semanticClosure")?, "sourceCore")?;
        exact_fields(source, &["id", "digest"])?;
        require_text(source, "id", text_field(&module, "coordinate")?)?;
        let [algorithm, claimed] = array(field(source, "digest")?)? else {
            return Err(Error::InvalidArtifact);
        };
        if text(algorithm)? != "sha256" || crate::edict_pure::values::bytes(claimed)? != identity {
            return Err(Error::InvalidArtifact);
        }
        Ok(Self {
            module,
            identity,
            target,
            target_identity,
            exports_identity,
            intent,
            exports,
            lowering: field(&bundle, "lowering_artifacts")?.clone(),
        })
    }
    pub(super) fn execution(
        &self,
        limits: crate::edict_pure::EvaluationLimits,
        graph_reads: Option<&crate::edict_read::GraphReads>,
        checked: crate::edict_pure::instruction_relation::Checked,
    ) -> Result<super::execution::Program, Error> {
        super::execution::Program::prepare(
            &self.module,
            field(field(&self.module, "intents")?, &self.intent)?,
            field(field(&self.target, "intents")?, &self.intent)?,
            limits,
            graph_reads,
            checked,
        )
    }
    /// Records the program's typing certificate with the shared judgment,
    /// under the lowerer's work limit, as canonical CBOR.
    pub(super) fn certify(&self) -> Result<Vec<u8>, Error> {
        let (certificate, _) = self.certify_spending()?;
        echo_edict_canonical::encode_canonical_cbor_v1(&certificate)
            .map_err(|_| Error::InvalidArtifact)
    }
    /// The recorded certificate, and the recording judgment's node budget
    /// spent on it.
    pub(super) fn certify_spending(
        &self,
    ) -> Result<(echo_edict_canonical::CanonicalValueV1, usize), Error> {
        /// The recording pass's node budget (the lowerer's host limit).
        const WORK: usize = crate::edict_pure::model::CERTIFIED_WORK;
        let intent = field(field(&self.module, "intents")?, &self.intent)?;
        let target = field(field(&self.target, "intents")?, &self.intent)?;
        let relation = super::lowering_relation::validate(
            &self.module,
            intent,
            &self.target,
            target,
            &self.exports,
            &self.lowering,
        )?;
        crate::edict_pure::instruction_relation::certify_spending(
            &self.module,
            &self.intent,
            target,
            &self.exports,
            &relation.signatures,
            WORK,
        )
    }
    /// The Core module coordinate that qualifies the module's own helpers.
    pub(super) fn module_coordinate(&self) -> Result<&str, Error> {
        text_field(&self.module, "coordinate")
    }
    /// The lowered steps that read the graph, and how many of those are
    /// closure reads.
    pub(super) fn graph_read_steps(&self) -> Result<(usize, usize), Error> {
        let target = field(field(&self.target, "intents")?, &self.intent)?;
        let mut reads = 0_usize;
        let mut closures = 0_usize;
        for step in array(field(target, "steps")?)? {
            match super::intrinsic_names::operation(text_field(step, "targetIntrinsic")?) {
                Some("outgoing-edge-read") => reads = reads.saturating_add(1),
                Some("closure-read") => {
                    reads = reads.saturating_add(1);
                    closures = closures.saturating_add(1);
                }
                _ => {}
            }
        }
        Ok((reads, closures))
    }
    /// Whether `qualified`, a `<module>.<name>` coordinate, names one of the
    /// module's own source helpers.
    pub(super) fn declares_helper(&self, qualified: &str) -> bool {
        let Ok(module) = self.module_coordinate() else {
            return false;
        };
        qualified
            .strip_prefix(module)
            .and_then(|rest| rest.strip_prefix('.'))
            .is_some_and(|name| {
                field(&self.module, "functions")
                    .is_ok_and(|functions| field(functions, name).is_ok())
            })
    }
    /// The Target IR intent's `effectBound` and `effectKeys` bytes, when it
    /// carries them (ruling C022 rule 6; the compiler's `effect-bound-v1`
    /// contract).
    pub(super) fn effect_carriage(&self) -> Result<Option<(&Value, &[u8])>, Error> {
        let intent = field(field(&self.target, "intents")?, &self.intent)?;
        match (field(intent, "effectBound"), field(intent, "effectKeys")) {
            (Ok(bound), Ok(keys)) => Ok(Some((bound, crate::edict_pure::values::bytes(keys)?))),
            (Err(_), Err(_)) => Ok(None),
            _ => Err(Error::InvalidArtifact),
        }
    }
    /// The binding checks and the typing certificate, then the recomputed
    /// `U` (when the intent carries one) and the static allocation bound in
    /// bytes (when the shared core-cost judgment prices the program).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn validate_binding(
        &self,
        operation: &str,
        expected_core: [u8; 32],
        expected_target: [u8; 32],
        expected_exports: [u8; 32],
        output_type: &str,
        certificate: Option<&[u8]>,
        graph_reads: Option<&crate::edict_read::GraphReads>,
    ) -> Result<CheckedBinding, super::EffectProgramRefusal> {
        use super::EffectProgramRefusal as R;
        let (target, relation) = self
            .bind(
                operation,
                expected_core,
                expected_target,
                expected_exports,
                output_type,
            )
            .map_err(|_| R::CompiledBinding)?;
        // One path (C020 cut-over): the certificate is required, and the
        // linear check replaces the runtime judgment at admission.
        let certificate = certificate.ok_or(R::TypingCertificate)?;
        let checked = crate::edict_pure::instruction_relation::check(
            &self.module,
            &self.intent,
            target,
            &self.exports,
            &relation.signatures,
            certificate,
        )
        .map_err(|_| R::TypingCertificate)?;
        // Runtime installation and the verifier share the static allocation
        // judgment (flyingrobots/echo#1325). The lowerer computes the bound
        // independently, with parity checked by shared_bound_tests (#1332).
        // Installation computes the bound after the lowering relation,
        // which holds each effect's binding type equal to its `outputType`,
        // as the bound's effect sites assume.
        // The judgment also refuses a program whose Core evaluation budget
        // it cannot meet; installation still admits that program and meters
        // it at run time, as before (`REFUSED_WHEN_RUN` in the verifier's
        // `runtime_admission_agreement`), so that case yields no bound here.
        let allocation = self.allocation_bound(target, &relation, graph_reads).ok();
        // C022 rule 2: a carried `U` is recomputed from the checked
        // certificate in the same pass, with the one shared calculation the
        // lowerer uses (flyingrobots/echo#1262). Preparation requires the
        // carriage and the package's `effect_profile` together.
        let priced = matches!(self.effect_carriage(), Ok(Some(_)));
        let bound = priced.then(|| {
            crate::edict_pure::certified_bound::checked_bound(
                &self.module,
                &self.intent,
                target,
                &checked,
                certificate,
            )
        });
        Ok((checked, bound, allocation))
    }
    /// The program's static allocation bound in bytes
    /// (`echo_edict_pure::core_cost::allocation_bound`), under the package's
    /// graph-read declaration with its selector made module-local again.
    fn allocation_bound(
        &self,
        target: &Value,
        relation: &super::lowering_relation::Relation<'_>,
        graph_reads: Option<&crate::edict_read::GraphReads>,
    ) -> Result<u64, ()> {
        let graph = match graph_reads {
            None => None,
            Some(graph) => {
                let selector = match graph.selector.as_deref() {
                    None => None,
                    Some(qualified) => Some(
                        qualified
                            .strip_prefix(self.module_coordinate().map_err(|_| ())?)
                            .and_then(|rest| rest.strip_prefix('.'))
                            .ok_or(())?,
                    ),
                };
                Some(crate::edict_pure::core_cost::GraphReads {
                    max_edge_scans: graph.max_edge_scans,
                    selector,
                })
            }
        };
        crate::edict_pure::core_cost::allocation_bound(
            &self.module,
            &self.exports,
            &self.intent,
            target,
            &relation.signatures,
            graph,
            relation.identity,
        )
    }
    /// The binding checks that come before the typing certificate: the
    /// identities, the selected intent and its Target form, and the lowering
    /// relation. Returns the intent's Target form and the signatures.
    fn bind(
        &self,
        operation: &str,
        expected_core: [u8; 32],
        expected_target: [u8; 32],
        expected_exports: [u8; 32],
        output_type: &str,
    ) -> Result<(&Value, super::lowering_relation::Relation<'_>), Error> {
        if self.identity != expected_core
            || self.target_identity != expected_target
            || self.exports_identity != expected_exports
        {
            return Err(Error::InvalidArtifact);
        }
        let module = text_field(&self.module, "coordinate")?;
        let name = operation
            .strip_prefix(module)
            .and_then(|suffix| suffix.strip_prefix('.'))
            .filter(|name| !name.is_empty())
            .ok_or(Error::InvalidArtifact)?;
        if name != self.intent {
            return Err(Error::InvalidArtifact);
        }
        let intent = field(field(&self.module, "intents")?, name)?;
        let target = field(field(&self.target, "intents")?, name)?;
        for key in ["inputConstraints", "coreEvaluationBudget"] {
            if field(target, key)? != field(intent, key)? {
                return Err(Error::InvalidArtifact);
            }
        }
        require_text(
            target,
            "operationProfile",
            text_field(intent, "requiredOperationProfile")?,
        )?;
        match (field(target, "basis"), field(intent, "basis")) {
            (Ok(a), Ok(b)) if a == b => {}
            (Err(_), Err(_)) => {}
            _ => return Err(Error::InvalidArtifact),
        }
        let mut fields = vec![
            "input",
            "output",
            "requiredOperationProfile",
            "inputConstraints",
            "coreEvaluationBudget",
            "body",
        ];
        if field(intent, "basis").is_ok() {
            fields.push("basis");
        }
        if field(intent, "optic").is_ok() {
            fields.push("optic");
        }
        // The Core intent never carries the Ambyte effect profile: the
        // compiler writes it on the Target IR intent (`effect_carriage`).
        exact_fields(intent, &fields)?;
        if text_field(intent, "input")?.is_empty()
            || text_field(intent, "requiredOperationProfile")?.is_empty()
            || text_field(intent, "output")? != output_type
        {
            return Err(Error::InvalidArtifact);
        }
        array(field(intent, "inputConstraints")?)?;
        let budget = field(intent, "coreEvaluationBudget")?;
        exact_fields(budget, &["maxSteps", "maxAllocatedBytes", "maxOutputBytes"])?;
        if number(field(budget, "maxSteps")?)? == 0 {
            return Err(Error::InvalidArtifact);
        }
        number(field(budget, "maxAllocatedBytes")?)?;
        number(field(budget, "maxOutputBytes")?)?;
        let body = field(intent, "body")?;
        exact_fields(body, &["locals", "nodes", "result"])?;
        array(field(body, "locals")?)?;
        array(field(body, "nodes")?)?;
        map(field(body, "result")?)?;
        if field(target, "result")? != field(body, "result")? {
            return Err(Error::InvalidArtifact);
        }
        let relation = super::lowering_relation::validate(
            &self.module,
            intent,
            &self.target,
            target,
            &self.exports,
            &self.lowering,
        )?;
        Ok((target, relation))
    }
}
