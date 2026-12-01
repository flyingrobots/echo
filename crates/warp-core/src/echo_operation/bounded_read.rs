// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns installation of the bounded-read program kind
//! `compiler-produced-bounded-read/v1` (ruling C006 of
//! `docs/architecture/one-admission-path.md`, "Variant and package layout").
//!
//! The package arm is decoded by the unchanged standalone read decoder.
//! Installation adds the outer dispatch on `package_kind`, the error mapping of
//! C006 Table 30, the refusal of `graphReads`, the installed identities and the
//! five execution ceilings. It installs; it does not make the kind invocable:
//! the invocation decoder still refuses every invocation of this kind.
use super::*;

/// The canonical kind string of the bounded-read program arm.
pub(super) const BOUNDED_READ_KIND: &str = "compiler-produced-bounded-read/v1";
const PACKAGE_FIELDS: [&str; 11] = [
    "authority_profile_identity",
    "budget_ceiling",
    "footprint_contract_identity",
    "interpreter_profile_identity",
    "operation_coordinate",
    "package_kind",
    "program",
    "schema",
    "semantic_bound",
    "semantic_closure",
    "target_profile_identity",
];

/// The five execution ceilings of an installed bounded read (C006 rule 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationBoundedReadCeilingsV1 {
    steps: u64,
    allocated_bytes: u64,
    output_bytes: u64,
    reads: u64,
    read_bytes: u64,
}

impl EchoOperationBoundedReadCeilingsV1 {
    /// Creates explicit ceilings for steps, allocated bytes, output bytes,
    /// read attempts and aggregate read bytes.
    #[must_use]
    pub const fn new(
        steps: u64,
        allocated_bytes: u64,
        output_bytes: u64,
        reads: u64,
        read_bytes: u64,
    ) -> Self {
        Self {
            steps,
            allocated_bytes,
            output_bytes,
            reads,
            read_bytes,
        }
    }

    /// Step ceiling.
    #[must_use]
    pub const fn steps(self) -> u64 {
        self.steps
    }

    /// Cumulative allocation ceiling in bytes.
    #[must_use]
    pub const fn allocated_bytes(self) -> u64 {
        self.allocated_bytes
    }

    /// Canonical output ceiling in bytes.
    #[must_use]
    pub const fn output_bytes(self) -> u64 {
        self.output_bytes
    }

    /// Read-attempt ceiling.
    #[must_use]
    pub const fn reads(self) -> u64 {
        self.reads
    }

    /// Aggregate read-byte ceiling.
    #[must_use]
    pub const fn read_bytes(self) -> u64 {
        self.read_bytes
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            steps: self.steps.min(other.steps),
            allocated_bytes: self.allocated_bytes.min(other.allocated_bytes),
            output_bytes: self.output_bytes.min(other.output_bytes),
            reads: self.reads.min(other.reads),
            read_bytes: self.read_bytes.min(other.read_bytes),
        }
    }

    fn to_value(self) -> CanonicalValueV1 {
        map_value([
            ("allocated_bytes", uint_value(self.allocated_bytes)),
            ("output_bytes", uint_value(self.output_bytes)),
            ("read_bytes", uint_value(self.read_bytes)),
            ("reads", uint_value(self.reads)),
            ("steps", uint_value(self.steps)),
        ])
    }

    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields = exact_text_map(
            value,
            &[
                "allocated_bytes",
                "output_bytes",
                "read_bytes",
                "reads",
                "steps",
            ],
        )?;
        Ok(Self {
            steps: take_u64(&mut fields, "steps")?,
            allocated_bytes: take_u64(&mut fields, "allocated_bytes")?,
            output_bytes: take_u64(&mut fields, "output_bytes")?,
            reads: take_u64(&mut fields, "reads")?,
            read_bytes: take_u64(&mut fields, "read_bytes")?,
        })
    }
}

/// The most target-profile identities one bounded-read host policy may name.
///
/// A stated policy limit, far below the canonical decoder's node budget
/// (`MAX_CANONICAL_DECODE_NODES_V1`, 1,048,576 nodes for the whole retained
/// installation): each identity is one node of the retained form, so this
/// bound keeps every retained installation decodable by recovery, and keeps
/// admission's policy hashing and encoding small. A host names one identity
/// per supported compiler target, so 256 leaves ample room.
pub const MAX_SUPPORTED_TARGET_PROFILES: usize = 256;

fn too_many_targets() -> EchoOperationArtifactErrorV1 {
    invalid_structure(format!(
        "a bounded-read host policy names at most {MAX_SUPPORTED_TARGET_PROFILES} target-profile identities"
    ))
}

/// Host policy for installing bounded-read packages: the target-profile
/// identities the host supports for `compiler-produced-bounded-read/v1`, and
/// the host's five execution ceilings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationBoundedReadHostPolicyV1 {
    supported_target_profile_identities: BTreeSet<Hash>,
    ceilings: EchoOperationBoundedReadCeilingsV1,
}

impl EchoOperationBoundedReadHostPolicyV1 {
    /// Names the supported target-profile identities and the host ceilings.
    ///
    /// # Errors
    ///
    /// Refuses more than [`MAX_SUPPORTED_TARGET_PROFILES`] distinct
    /// identities, on the first distinct identity past the limit. The bound
    /// is on what is stored, and so on what is hashed, encoded and retained;
    /// repeated identities are deduplicated and do not count, so the input
    /// iterator is consumed until it ends or a distinct identity exceeds the
    /// limit. The input is trusted host configuration, not caller data.
    pub fn new(
        supported_target_profile_identities: impl IntoIterator<Item = Hash>,
        ceilings: EchoOperationBoundedReadCeilingsV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut identities = BTreeSet::new();
        for identity in supported_target_profile_identities {
            identities.insert(identity);
            // Stops at the first distinct identity over the limit, so an
            // oversized set is never stored, hashed or encoded.
            if identities.len() > MAX_SUPPORTED_TARGET_PROFILES {
                return Err(too_many_targets());
            }
        }
        Ok(Self {
            supported_target_profile_identities: identities,
            ceilings,
        })
    }

    /// The host's five execution ceilings.
    #[must_use]
    pub const fn ceilings(&self) -> EchoOperationBoundedReadCeilingsV1 {
        self.ceilings
    }

    pub(super) fn hash_into(&self, hasher: &mut Hasher) {
        hasher.update(b"bounded-read-host:v1\0");
        hasher.update(&(self.supported_target_profile_identities.len() as u64).to_le_bytes());
        for identity in &self.supported_target_profile_identities {
            hasher.update(identity);
        }
        for value in [
            self.ceilings.steps,
            self.ceilings.allocated_bytes,
            self.ceilings.output_bytes,
            self.ceilings.reads,
            self.ceilings.read_bytes,
        ] {
            hasher.update(&value.to_le_bytes());
        }
    }

    pub(super) fn to_value(&self) -> CanonicalValueV1 {
        map_value([
            ("ceilings", self.ceilings.to_value()),
            (
                "supported_target_profile_identities",
                CanonicalValueV1::Array(
                    self.supported_target_profile_identities
                        .iter()
                        .map(|identity| hash_value(*identity))
                        .collect(),
                ),
            ),
        ])
    }

    pub(super) fn from_value(
        value: CanonicalValueV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields =
            exact_text_map(value, &["ceilings", "supported_target_profile_identities"])?;
        let ceilings =
            EchoOperationBoundedReadCeilingsV1::from_value(take_field(&mut fields, "ceilings")?)?;
        let CanonicalValueV1::Array(entries) =
            take_field(&mut fields, "supported_target_profile_identities")?
        else {
            return Err(invalid_structure(
                "supported target-profile identities must be an array",
            ));
        };
        if entries.len() > MAX_SUPPORTED_TARGET_PROFILES {
            return Err(too_many_targets());
        }
        let mut identities = BTreeSet::new();
        for entry in entries {
            let CanonicalValueV1::Bytes(bytes) = entry else {
                return Err(invalid_structure("target-profile identity must be bytes"));
            };
            let identity: Hash = bytes
                .try_into()
                .map_err(|_| invalid_structure("target-profile identity must be 32 bytes"))?;
            // Strictly ascending, as `to_value` writes them, so one policy
            // has exactly one encoding.
            if identities.last().is_some_and(|last| *last >= identity) {
                return Err(invalid_structure(
                    "target-profile identities must be strictly ascending",
                ));
            }
            identities.insert(identity);
        }
        Ok(Self {
            supported_target_profile_identities: identities,
            ceilings,
        })
    }
}

/// An installed bounded-read program: the exact embedded program bytes, the
/// canonical package digest the read decoder is pinned to, and the five
/// effective execution ceilings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationBoundedReadProgramV1 {
    package_bytes: Arc<[u8]>,
    program_bytes: Arc<[u8]>,
    package_digest: Hash,
    semantic_bound: u64,
    ceilings: EchoOperationBoundedReadCeilingsV1,
}

impl EchoOperationBoundedReadProgramV1 {
    /// The canonical digest `P` of the package (frame `edict.digest/v1`,
    /// domain `echo.operation-package/v1`), used as the read decoder's pin.
    #[must_use]
    pub const fn package_digest(&self) -> Hash {
        self.package_digest
    }

    /// The checked bound `U`, in units of `ambyte-tariff/2`, that both carried
    /// fields equal (ruling C008, Table 51). Admission reads this value.
    #[must_use]
    pub const fn semantic_bound(&self) -> u64 {
        self.semantic_bound
    }

    /// The tariff `T` of the installed bound. Installation refuses a bound
    /// under any tariff Echo's Ambyte profile does not implement (ruling C015,
    /// rule 5, step 3), and `ambyte-tariff/2` is the only one (ruling C005).
    #[must_use]
    pub const fn semantic_tariff(&self) -> &'static str {
        echo_edict_semantic_bound::AMBYTE_TARIFF_2
    }

    /// The five ceilings: before admission the package's own, after admission
    /// each the minimum of the package's value and the host's.
    #[must_use]
    pub const fn ceilings(&self) -> EchoOperationBoundedReadCeilingsV1 {
        self.ceilings
    }

    pub(super) fn program_bytes(&self) -> &[u8] {
        &self.program_bytes
    }

    pub(super) fn package_bytes(&self) -> &[u8] {
        &self.package_bytes
    }
}

/// Labels formed as `EdictEffect`'s are, with `compiler-produced-bounded-read`
/// in place of `edict-effect` (C006 rule 5).
pub(super) mod labels {
    pub(in super::super) const INTERPRETER: &str =
        "echo.operation-interpreter.compiler-produced-bounded-read/v1";
    pub(in super::super) const INTRINSICS: &str =
        "echo.operation-intrinsics.compiler-produced-bounded-read/v1";
    pub(in super::super) const INPUT: &str =
        "echo.operation.input.compiler-produced-bounded-read/v1";
    pub(in super::super) const RESULT: &str =
        "echo.operation.result.compiler-produced-bounded-read/v1";
    pub(in super::super) const OBSTRUCTION: &str =
        "echo.operation.obstruction.compiler-produced-bounded-read/v1";
    pub(in super::super) const RESULT_INTERPRETATION: &str =
        "echo.operation.result-interpretation.compiler-produced-bounded-read/v1";
    pub(in super::super) const OBSTRUCTION_INTERPRETATION: &str =
        "echo.operation.obstruction-interpretation.compiler-produced-bounded-read/v1";
    pub(in super::super) const BASIS: &str =
        "echo.operation.basis.compiler-produced-bounded-read/v1";
    pub(in super::super) const FOOTPRINT: &str =
        "echo.operation.footprint.explicit-node-read-aperture/v1";
    /// Not a label the package is checked against: the bounded read's target
    /// identity is accepted only when host policy names it.
    pub(in super::super) const TARGET: &str =
        "echo.operation-target.compiler-produced-bounded-read/v1";
}

/// C006 Table 30: read decoder results to installation error kinds.
fn installation_error(error: crate::edict_pure::EvaluationError) -> EchoOperationArtifactErrorV1 {
    use crate::edict_pure::EvaluationError as E;
    match error {
        E::UnsupportedProgram => artifact_error(
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
            "bounded-read package names unsupported semantics",
        ),
        // `InvalidArtifact` (structure and embedded-artifact decode failures)
        // and `PackageTooLarge` are structural; every other decoder result is
        // unreachable for bytes already pinned and refused the same way.
        _ => invalid_structure(format!(
            "bounded-read package refused by the read decoder: {error:?}"
        )),
    }
}

/// Decodes the bounded-read arm of `echo.operation-package/v1`.
///
/// `value` is the already decoded canonical package; a CBOR failure of the
/// outer bytes has been reported as `MalformedCanonicalBytes` before this.
pub(super) fn decode_package(
    bytes: &[u8],
    value: CanonicalValueV1,
) -> Result<ExecutableOperationPackage, EchoOperationArtifactErrorV1> {
    // The kind first, by borrowed comparison: any other `package_kind` is
    // `UnsupportedProgram` whatever its size (rule 2).
    let CanonicalValueV1::Map(entries) = &value else {
        return Err(invalid_structure("artifact root must be a map"));
    };
    let kind = entries
        .iter()
        .find_map(|(key, kind)| {
            matches!(key, CanonicalValueV1::Text(key) if key == "package_kind").then_some(kind)
        })
        .ok_or_else(|| invalid_structure("package_kind is required"))?;
    if !matches!(kind, CanonicalValueV1::Text(kind) if kind == BOUNDED_READ_KIND) {
        return Err(artifact_error(
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
            "package_kind names no installable program kind",
        ));
    }
    // Then the read arm's raw-byte ceiling, before the read arm's own
    // digest, decoding and copies. Pin hashing and the shared outer decode
    // precede this function.
    if bytes.len() > crate::edict_pure::model::MAX_ARTIFACT_BYTES {
        return Err(installation_error(
            crate::edict_pure::EvaluationError::PackageTooLarge,
        ));
    }
    let package_digest =
        digest_canonical_value_bytes_v1(PACKAGE_SCHEMA, &value).map_err(canonical_error)?;
    let shape =
        crate::edict_read::installation_shape(bytes, package_digest).map_err(installation_error)?;
    if shape.graph_reads {
        return Err(artifact_error(
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
            "graphReads is outside the installable node-atom read subset",
        ));
    }
    let semantic_bound = check_semantic_bound(&value)?;
    let mut fields = exact_text_map(value, &PACKAGE_FIELDS)?;
    let _ = take_field(&mut fields, "semantic_bound")?;
    let program_bytes = take_bytes(&mut fields, "program")?;
    let semantic_closure =
        EchoOperationSemanticClosure::from_value(take_field(&mut fields, "semantic_closure")?)?;
    semantic_closure.validate()?;
    let program = EchoOperationProgram::BoundedRead(Arc::new(EchoOperationBoundedReadProgramV1 {
        package_bytes: bytes.into(),
        program_bytes: program_bytes.into(),
        package_digest,
        semantic_bound,
        ceilings: EchoOperationBoundedReadCeilingsV1::new(
            shape.max_steps,
            shape.max_allocated_bytes,
            shape.max_output_bytes,
            shape.max_reads,
            shape.max_read_bytes,
        ),
    }));
    Ok(ExecutableOperationPackage {
        operation_coordinate: take_text(&mut fields, "operation_coordinate")?,
        obstruction_coordinate: None,
        semantic_closure,
        target_profile_identity: take_hash(&mut fields, "target_profile_identity")?,
        interpreter_profile_identity: take_hash(&mut fields, "interpreter_profile_identity")?,
        intrinsic_profile_identity: profile_digest(labels::INTRINSICS),
        authority_profile_identity: take_hash(&mut fields, "authority_profile_identity")?,
        input_schema_identity: profile_digest(labels::INPUT),
        result_schema_identity: profile_digest(labels::RESULT),
        obstruction_schema_identity: profile_digest(labels::OBSTRUCTION),
        result_interpretation_identity: profile_digest(labels::RESULT_INTERPRETATION),
        obstruction_interpretation_identity: profile_digest(labels::OBSTRUCTION_INTERPRETATION),
        application_basis_schema_identity: profile_digest(labels::BASIS),
        evaluation_basis_schema_identity: profile_digest(BASIS_SCHEMA),
        footprint_contract_identity: take_hash(&mut fields, "footprint_contract_identity")?,
        // The delegated-budget projection (C006 rule 6): `max_steps`,
        // `maxReadBytes`, no writes.
        budget_ceiling: EchoOperationBudgetV1::new(shape.max_steps, shape.max_read_bytes, 0),
        program,
        application_result_projection: None,
    })
}

/// The installation state of a package at admission: the program and the
/// budget ceiling the installed operation keeps.
///
/// The package stays exactly what its bytes say. For a bounded read the target
/// identity must be one the host names (C006 rule 5), each of the five ceilings
/// becomes the minimum of the package's and the host's, and the delegated
/// budget is `{ steps, read_bytes, 0 }` of those effective ceilings (rule 6).
/// Every other program installs as declared.
pub(super) fn installation_state(
    package: &ExecutableOperationPackage,
    host: Option<&EchoOperationBoundedReadHostPolicyV1>,
) -> Result<(EchoOperationProgram, EchoOperationBudgetV1), EchoOperationArtifactErrorV1> {
    let EchoOperationProgram::BoundedRead(program) = &package.program else {
        return Ok((package.program.clone(), package.budget_ceiling));
    };
    let Some(host) = host.filter(|host| {
        host.supported_target_profile_identities
            .contains(&package.target_profile_identity)
    }) else {
        return Err(artifact_error(
            EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile,
            "host policy names no such bounded-read target profile identity",
        ));
    };
    let mut installed = EchoOperationBoundedReadProgramV1::clone(program);
    installed.ceilings = installed.ceilings.intersect(host.ceilings);
    let budget =
        EchoOperationBudgetV1::new(installed.ceilings.steps, installed.ceilings.read_bytes, 0);
    Ok((
        EchoOperationProgram::BoundedRead(Arc::new(installed)),
        budget,
    ))
}

/// Refuses to publish a bounded-read package whose fields are not exactly the
/// ones its retained bytes decode to (for example a decoded program paired
/// with other fields through `ExecutableOperationPackage::new`).
pub(super) fn check_publishable(
    package: &ExecutableOperationPackage,
    program: &EchoOperationBoundedReadProgramV1,
) -> Result<(), EchoOperationArtifactErrorV1> {
    if ExecutableOperationPackage::from_canonical_bytes(program.package_bytes())? != *package {
        return Err(invalid_structure(
            "bounded-read package fields differ from its exact package bytes",
        ));
    }
    Ok(())
}

/// Installation's check of the two bound fields (ruling C008, Table 51 and
/// Table 56's installation rows), after the read decoder has accepted their
/// structure and refused graph-read packages: tariff support (embedded,
/// then top-level), Echo's own computation, then the comparisons (embedded,
/// then top-level). Returns the checked `U`.
fn check_semantic_bound(package: &CanonicalValueV1) -> Result<u64, EchoOperationArtifactErrorV1> {
    use crate::echo_operation::{
        EchoOperationSemanticBoundFieldV1 as Field,
        EchoOperationSemanticBoundUnavailableV1 as Reason,
    };
    use echo_edict_semantic_bound::{
        bounded_read_semantic_bound, SemanticBoundRefusal, SemanticBoundUnavailable,
    };
    let structure = |_| invalid_structure("bounded-read bound fields are malformed");
    let get = |value: &CanonicalValueV1, name: &str| {
        crate::edict_pure::values::field(value, name)
            .map(Clone::clone)
            .map_err(structure)
    };
    let embedded_artifact = |program: &CanonicalValueV1, name: &str| {
        let CanonicalValueV1::Bytes(bytes) = get(program, name)? else {
            return Err(invalid_structure("embedded artifact must be bytes"));
        };
        echo_edict_canonical::decode_canonical_cbor_v1(&bytes)
            .map_err(|_| invalid_structure("embedded artifact is not canonical"))
    };
    let program = embedded_artifact(package, "program")?;
    let core = embedded_artifact(&program, "core_artifact")?;
    let target = embedded_artifact(&program, "target_ir_artifact")?;
    let configuration = embedded_artifact(&program, "target_configuration_artifact")?;
    let CanonicalValueV1::Text(name) = get(&program, "intent")? else {
        return Err(invalid_structure("intent must be text"));
    };
    let intent = get(&get(&target, "intents")?, &name)?;
    let carried_package = get(package, "semantic_bound")?;
    let carried_embedded = get(&intent, "semanticBound")?;
    let package_bound =
        crate::edict_read::semantic_bound_value(&carried_package).map_err(structure)?;
    let embedded_bound =
        crate::edict_read::semantic_bound_value(&carried_embedded).map_err(structure)?;
    let compute =
        |tariff: &str| bounded_read_semantic_bound(tariff, &intent, &configuration, &core);
    let kind_error = |kind, detail: &str| artifact_error(kind, detail);
    let result = compute(embedded_bound.0);
    if result == Err(SemanticBoundRefusal::UnsupportedTariff) {
        return Err(kind_error(
            EchoOperationArtifactErrorKindV1::UnsupportedTariff {
                field: Field::Embedded,
            },
            "semanticBound names an unsupported tariff",
        ));
    }
    if compute(package_bound.0) == Err(SemanticBoundRefusal::UnsupportedTariff) {
        return Err(kind_error(
            EchoOperationArtifactErrorKindV1::UnsupportedTariff {
                field: Field::Package,
            },
            "semantic_bound names an unsupported tariff",
        ));
    }
    let computed = result.map_err(|refused| {
        let reason = match refused {
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::Overflow { .. }) => {
                Reason::Overflow
            }
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::MissingPrice {
                ..
            }) => Reason::MissingPrice,
            _ => Reason::UnsupportedConstruct,
        };
        kind_error(
            EchoOperationArtifactErrorKindV1::SemanticBoundUnavailable { reason },
            "Echo could not compute the bound",
        )
    })?;
    for (field, (tariff, units)) in [
        (Field::Embedded, embedded_bound),
        (Field::Package, package_bound),
    ] {
        if tariff != computed.tariff || units != computed.units {
            return Err(kind_error(
                EchoOperationArtifactErrorKindV1::SemanticBoundMismatch { field },
                "a carried bound differs from Echo's own result",
            ));
        }
    }
    Ok(computed.units)
}
