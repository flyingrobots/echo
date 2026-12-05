// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns installation of the bounded-read program kind
//! `compiler-produced-bounded-read/v1` (ruling C006 of
//! `docs/architecture/one-admission-path.md`, "Variant and package layout").
//!
//! The package arm is decoded by the read decoder's shared pass. Installation
//! adds the outer dispatch on `package_kind`, the error mapping of C006 Table
//! 30, its own bound refusals of ruling C015 rule 4 (steps 2 and 3 classified
//! by the shared pass, steps 5 to 9 here), the refusal of `graphReads`, the
//! installed identities, the five execution ceilings and the verified bound
//! `U`. It installs; it does not make the kind invocable:
//! the invocation decoder still refuses every invocation of this kind.
use super::*;

/// The canonical kind string of the bounded-read program arm.
pub(super) const BOUNDED_READ_KIND: &str = "compiler-produced-bounded-read/v1";
/// The installable envelope: C006 Table 29's ten fields and `semantic_bound`
/// (rulings C008 and C015). Only a package inside the bound's domain installs,
/// and it carries the bound; a graph read or a program outside the domain is
/// refused before this field set is read.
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

/// A capability of the bounded-read grant's vocabulary (ruling C009,
/// Table 59).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadCapability {
    /// The label `ReadAtoms`, the oracle's `Capability::ReadAtoms`: needed by
    /// a plan with a typed atom read.
    ReadAtoms,
}

/// A set of read capabilities: the capabilities a plan needs, or those an
/// admitted grant holds (ruling C009, "Evaluation").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReadCapabilities {
    read_atoms: bool,
}

impl ReadCapabilities {
    /// The empty set: a grant whose `capabilities` is `[]`.
    pub(crate) const fn none() -> Self {
        Self { read_atoms: false }
    }

    /// This set with `capability` added.
    pub(crate) const fn with(mut self, capability: ReadCapability) -> Self {
        match capability {
            ReadCapability::ReadAtoms => self.read_atoms = true,
        }
        self
    }

    /// Whether the set holds `capability`.
    pub(crate) const fn contains(self, capability: ReadCapability) -> bool {
        match capability {
            ReadCapability::ReadAtoms => self.read_atoms,
        }
    }

    /// The first capability of this set, in Table 59's order, that `held`
    /// lacks.
    pub(crate) const fn first_missing_from(self, held: Self) -> Option<ReadCapability> {
        if self.contains(ReadCapability::ReadAtoms) && !held.contains(ReadCapability::ReadAtoms) {
            return Some(ReadCapability::ReadAtoms);
        }
        None
    }
}

/// An installed bounded-read program: the exact embedded program bytes, the
/// canonical package digest the read decoder is pinned to, the five
/// effective execution ceilings and the capabilities the plan needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationBoundedReadProgramV1 {
    package_bytes: Arc<[u8]>,
    program_bytes: Arc<[u8]>,
    package_digest: Hash,
    ceilings: EchoOperationBoundedReadCeilingsV1,
    semantic_bound: u64,
    required_capabilities: ReadCapabilities,
}

impl EchoOperationBoundedReadProgramV1 {
    /// The canonical digest `P` of the package (frame `edict.digest/v1`,
    /// domain `echo.operation-package/v1`), used as the read decoder's pin.
    #[must_use]
    pub const fn package_digest(&self) -> Hash {
        self.package_digest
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

    /// The verified bound `U`, in units of `ambyte-tariff/2`: Echo's own
    /// result, which both carried fields equal (rulings C008 and C015 rule 5).
    #[must_use]
    pub const fn semantic_bound(&self) -> u64 {
        self.semantic_bound
    }

    /// This program with its admitted bound replaced by `bound`. Installation
    /// never admits such a program (C008); internal tests use it to reach the
    /// completed-run check against a bound below the true charge.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_semantic_bound_for_test(mut self, bound: u64) -> Self {
        self.semantic_bound = bound;
        self
    }

    /// The capabilities the plan needs, decided from the whole plan: a typed
    /// atom read anywhere in it needs `ReadAtoms` (C009 Table 59).
    pub(crate) const fn required_capabilities(&self) -> ReadCapabilities {
        self.required_capabilities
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

/// Installation's refusal of a bound-field fault of ruling C015 rule 4 steps
/// 2 and 3: `InvalidStructure`, installation's own (C008 Table 56).
fn bound_field_error(fault: crate::edict_read::bound::FieldFault) -> EchoOperationArtifactErrorV1 {
    use crate::edict_read::bound::FieldFault as F;
    invalid_structure(match fault {
        F::Unexpected(_) => "a graph-read package carries no bound field",
        F::Malformed(_) => "a bounded-read bound field is malformed",
        F::Missing(_) => "a bounded-read package carries both bound fields or neither",
    })
}

/// Installation's ruling C015 rule 4 steps 5 to 9 for a valid program whose
/// configuration declares no `graphReads`: returns the verified `U`.
fn verified_bound(
    checked: &crate::edict_read::decode::Checked,
) -> Result<u64, EchoOperationArtifactErrorV1> {
    use echo_edict_semantic_bound::{
        bounded_read_domain, bounded_read_semantic_bound, SemanticBoundRefusal,
        SemanticBoundUnavailable, AMBYTE_TARIFF_2,
    };
    use EchoOperationArtifactErrorKindV1 as K;
    use EchoOperationSemanticBoundFieldV1 as F;
    use EchoOperationSemanticBoundUnavailableV1 as R;
    let unavailable = |reason| {
        artifact_error(
            K::SemanticBoundUnavailable { reason },
            "Echo has no bound U for this bounded read",
        )
    };
    // Step 5: tariff support, embedded first.
    if let Some(carried) = &checked.carried {
        for (field, tariff) in [
            (F::Embedded, &carried.embedded.tariff),
            (F::Package, &carried.package.tariff),
        ] {
            if tariff != AMBYTE_TARIFF_2 {
                return Err(artifact_error(
                    K::UnsupportedTariff { field },
                    "a bound field names an unsupported tariff",
                ));
            }
        }
    }
    // Step 6: membership, with the one domain predicate.
    if bounded_read_domain(&checked.intent, &checked.configuration, &checked.core).is_err() {
        return Err(unavailable(R::UnsupportedConstruct));
    }
    // Step 7: presence.
    let Some(carried) = &checked.carried else {
        return Err(invalid_structure(
            "a bounded read inside the bound's domain must carry both bound fields",
        ));
    };
    // Step 8: the calculation.
    let computed = bounded_read_semantic_bound(
        AMBYTE_TARIFF_2,
        &checked.intent,
        &checked.configuration,
        &checked.core,
    )
    .map_err(|refused| match refused {
        SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::Overflow { .. }) => {
            unavailable(R::Overflow)
        }
        SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::MissingPrice { .. }) => {
            unavailable(R::MissingPrice)
        }
        SemanticBoundRefusal::UnsupportedTariff
        | SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::UnsupportedConstruct {
            ..
        }) => unavailable(R::UnsupportedConstruct),
    })?;
    // Step 9: the comparisons of the complete tagged value, embedded first.
    for (field, value) in [
        (F::Embedded, &carried.embedded),
        (F::Package, &carried.package),
    ] {
        if value.tariff != computed.tariff || value.units != computed.units {
            return Err(artifact_error(
                K::SemanticBoundMismatch { field },
                "a carried bound differs from Echo's own result",
            ));
        }
    }
    Ok(computed.units)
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
    let (shape, checked) =
        crate::edict_read::installation_shape(bytes, package_digest).map_err(|refusal| {
            match refusal {
                crate::edict_read::decode::PackageRefusal::Evaluation(error) => {
                    installation_error(error)
                }
                crate::edict_read::decode::PackageRefusal::Bound(fault) => bound_field_error(fault),
            }
        })?;
    if shape.graph_reads {
        return Err(artifact_error(
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
            "graphReads is outside the installable node-atom read subset",
        ));
    }
    let semantic_bound = verified_bound(&checked)?;
    let mut fields = exact_text_map(value, &PACKAGE_FIELDS)?;
    let program_bytes = take_bytes(&mut fields, "program")?;
    let semantic_closure =
        EchoOperationSemanticClosure::from_value(take_field(&mut fields, "semantic_closure")?)?;
    semantic_closure.validate()?;
    let program = EchoOperationProgram::BoundedRead(Arc::new(EchoOperationBoundedReadProgramV1 {
        package_bytes: bytes.into(),
        program_bytes: program_bytes.into(),
        package_digest,
        ceilings: EchoOperationBoundedReadCeilingsV1::new(
            shape.max_steps,
            shape.max_allocated_bytes,
            shape.max_output_bytes,
            shape.max_reads,
            shape.max_read_bytes,
        ),
        semantic_bound,
        required_capabilities: if shape.atom_reads {
            ReadCapabilities::none().with(ReadCapability::ReadAtoms)
        } else {
            ReadCapabilities::none()
        },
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
