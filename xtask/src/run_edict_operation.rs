// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Generic compiler-produced Edict operation witness over the real Echo host.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use blake3::Hasher;
use bytes::Bytes;
use echo_edict_canonical::{
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueV1,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_anchored_node_creation_application_basis_v1,
    echo_operation_atom_value_digest_v1,
    echo_operation_create_if_absent_target_profile_identity_v1, echo_operation_package_id_v1,
    make_head_id, make_node_id, make_type_id, make_warp_id, AtomPayload, AttachmentValue,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy,
    EchoOperationAnchoredNodeOccupancyV1, EchoOperationApplicationResultV1, EchoOperationBudgetV1,
    EchoOperationInvocation, EchoOperationInvocationAdmissionPolicy,
    EchoOperationObstructionKindV1, EngineBuilder, GraphStore, InboxPolicy, IngressTarget, NodeId,
    NodeKey, NodeRecord, PlaybackMode, SchedulerKind, TrustedRuntimeHost, TrustedRuntimeHostError,
    TrustedRuntimeWalConfig, TrustedRuntimeWalError, TypeId, WorldlineId, WorldlineRuntime,
    WorldlineState, WriterHead, WriterHeadKey,
};

const MAX_ARTIFACT_BYTES: u64 = 1_048_576;
const MAX_INPUT_BYTES: u64 = 65_536;
const PACKAGE_DOMAIN: &str = "echo.operation-package/v1";
const PACKAGE_ROLE: &str = "executable-operation-package.echo";
const MANIFEST_DOMAIN: &str = "edict.lawpack/v1";
const ADAPTER_DOMAIN: &str = "edict.lawpack-adapter/v1";
const CONFIGURATION_DOMAIN: &str = "echo.operation-lowering-configuration/v1";
const PROGRAM_KIND: &str = "anchored-node-attachment-create-if-absent/v1";
const TARGET_INTRINSIC: &str = "echo.dpo@1.anchored-node-attachment-create-if-absent";
const VERIFICATION_REPORT_ABI: &str = "echo.operation-package-verifier-report/v1";
const TARGET_IR_COORDINATE: &str = "echo.span-ir/v1";
const DIAGNOSTIC_ABI: &str = "edict.diagnostics/v1";
const NODE_ID_DERIVATION: &str = "sha256-utf8/v1";
const WARP_ID_SOURCE: &str = "action-lane/v1";

/// Inputs needed to run one exact compiler-produced package.
pub struct RunEdictOperationConfig {
    pub retained_alternatives: bool,
    pub package: PathBuf,
    pub verification_report: PathBuf,
    pub lawpack_manifest: PathBuf,
    pub lawpack_adapter: PathBuf,
    pub target_configuration: PathBuf,
    pub input: PathBuf,
    pub wal_dir: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEdictOperationReport {
    pub operation: String,
    pub artifacts: ArtifactReport,
    pub causal_site: CausalSiteReport,
    pub submission: SubmissionReport,
    pub scheduler: SchedulerReport,
    pub state: StateReport,
    pub application_result: ApplicationResultReport,
    pub recovery: RecoveryReport,
    pub duplicate: DuplicateReport,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactReport {
    pub package: ArtifactIdentity,
    pub verification_report: ArtifactIdentity,
    pub lawpack_manifest: ArtifactIdentity,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactIdentity {
    pub algorithm: &'static str,
    pub digest_hex: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CausalSiteReport {
    pub basis: String,
    pub node_key: String,
    pub worldline_id: String,
    pub warp_id: String,
    pub node_id: String,
    pub submission_id: String,
    pub tick_commit_id: String,
    pub receipt_digest: String,
    pub commit_global_tick: u64,
    pub worldline_tick_after: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionReport {
    pub wal_committed_before_ack: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerReport {
    pub action_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateReport {
    pub value_utf8: String,
}

#[derive(Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationResultReport {
    pub projection_identity: String,
    pub output_type: String,
    pub canonical_bytes_hex: String,
    pub result_identity: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReport {
    pub pending_action_recovered: bool,
    pub action_recovered: bool,
    pub tick_recovered: bool,
    pub state_recovered: bool,
    pub outcome_recovered: bool,
    pub receipt_recovered: bool,
    pub application_result_recovered: bool,
    pub fresh_host_application_result: ApplicationResultReport,
    pub wal_application_result: ApplicationResultReport,
    pub mutated_initial_state_refusal: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateReport {
    pub obstruction: String,
    pub application_state_root_before: String,
    pub application_state_root_after: String,
    pub target_value_digest_before: String,
    pub target_value_digest_after: String,
}

struct PackageMetadata {
    operation_coordinate: String,
    obstruction_coordinate: String,
    lawpack_coordinate: String,
    lawpack_identity: [u8; 32],
    authority_profile_identity: [u8; 32],
    target_profile_identity: [u8; 32],
    target_ir_identity: [u8; 32],
    result_projection_identity: [u8; 32],
    target_intrinsic: &'static str,
    budget: EchoOperationBudgetV1,
    required_node_type: TypeId,
    required_attachment_type: TypeId,
    maximum_replacement_bytes: u64,
}

struct TargetConfiguration {
    authority_profile: String,
    required_node_type_profile: String,
    required_attachment_type_profile: String,
    node_key_field: String,
    replacement_field: String,
    maximum_replacement_bytes: u64,
    budget: EchoOperationBudgetV1,
}

struct OperationInput {
    basis: String,
    key: String,
    replacement: Vec<u8>,
    canonical_bytes: Vec<u8>,
}

struct HostFixture {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    node: NodeKey,
}

mod session;
pub use session::serve;

/// Runs the exact package and returns its durable singleton scheduler witness.
pub fn run(config: RunEdictOperationConfig) -> Result<RunEdictOperationReport> {
    let package_bytes = read_bounded(&config.package, MAX_ARTIFACT_BYTES, "package")?;
    let package_sha256 = hex::encode(Sha256::digest(&package_bytes));
    let report_bytes = read_bounded(
        &config.verification_report,
        MAX_ARTIFACT_BYTES,
        "verification report",
    )?;
    let verification_report_sha256 = hex::encode(Sha256::digest(&report_bytes));
    let manifest_bytes = read_bounded(
        &config.lawpack_manifest,
        MAX_ARTIFACT_BYTES,
        "lawpack manifest",
    )?;
    let lawpack_manifest_sha256 = hex::encode(Sha256::digest(&manifest_bytes));
    let adapter_bytes = read_bounded(
        &config.lawpack_adapter,
        MAX_ARTIFACT_BYTES,
        "lawpack adapter",
    )?;
    let configuration_bytes = read_bounded(
        &config.target_configuration,
        MAX_ARTIFACT_BYTES,
        "target configuration",
    )?;
    let input_bytes = read_bounded(&config.input, MAX_INPUT_BYTES, "operation input")?;

    let package_value =
        decode_canonical_cbor_v1(&package_bytes).context("package is not canonical Edict CBOR")?;
    let package = parse_package(&package_value)?;
    validate_verification_report(
        &report_bytes,
        &package_value,
        &package.operation_coordinate,
        package.target_ir_identity,
        package.result_projection_identity,
    )?;
    let target_configuration = validate_closure(
        &manifest_bytes,
        &adapter_bytes,
        &configuration_bytes,
        &package.lawpack_coordinate,
        package.lawpack_identity,
        package.target_intrinsic,
    )?;
    validate_package_configuration(&package, &target_configuration)?;
    let input = parse_input(&input_bytes, &target_configuration)?;

    if config.wal_dir.exists() {
        let mut entries = fs::read_dir(&config.wal_dir)
            .with_context(|| format!("failed to inspect {}", config.wal_dir.display()))?;
        if entries.next().transpose()?.is_some() {
            bail!(
                "runtime WAL directory must be empty: {}",
                config.wal_dir.display()
            );
        }
    } else {
        fs::create_dir_all(&config.wal_dir)
            .with_context(|| format!("failed to create {}", config.wal_dir.display()))?;
    }

    let package_id = echo_operation_package_id_v1(&package_bytes);
    let authority_grant_identity = domain_hash(
        b"echo:edict-operation-runner-authority-grant:v1\0",
        &package_id.as_hash(),
    );
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        package.authority_profile_identity,
        authority_grant_identity,
        package.budget,
    );

    let first_submission_id;
    let initial_state_root;
    let committed_state_root;
    let scheduler_action_count;
    let wal_committed_before_ack;
    let pending_action_recovered;
    let worldline_id;
    let warp_id;
    let node_id;
    let tick_commit_id;
    let receipt_digest;
    let commit_global_tick;
    let worldline_tick_after;
    let application_result;

    {
        let mut fixture = build_host(&input.basis, &input.key, false)?;
        fixture
            .host
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(&config.wal_dir))?;
        install_package(&mut fixture.host, &package, package_id, package_bytes)?;

        initial_state_root = current_state(&fixture)?.state_root();
        worldline_id = hex::encode(fixture.head.worldline_id.as_bytes());
        warp_id = hex::encode(fixture.node.warp_id.0);
        node_id = hex::encode(fixture.node.local_id.0);
        let invocation = invocation(
            &fixture,
            &package,
            package_id,
            authority_grant_identity,
            &input,
            EchoOperationAnchoredNodeOccupancyV1::Absent,
        )?;
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: fixture.head },
            invocation,
        )
        .context("failed to encode the canonical Action envelope")?;
        first_submission_id = fixture
            .host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .context("Echo refused durable Action acceptance")?
            .submission_id;

        let accepted = fixture
            .host
            .runtime_wal()
            .context("runtime WAL disappeared after activation")?
            .recover_read_only()
            .context("failed to recover accepted-submission WAL evidence")?;
        wal_committed_before_ack = accepted
            .witnessed_submissions
            .records()
            .iter()
            .any(|record| record.submission.submission_id == first_submission_id);
        if !wal_committed_before_ack
            || !accepted.provenance_entries.is_empty()
            || current_state(&fixture)?.state_root() != initial_state_root
        {
            bail!("Action acknowledgement preceded durable acceptance or mutated pre-Tick state");
        }
    }

    {
        let mut pending = build_host(&input.basis, &input.key, false)?;
        pending
            .host
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(&config.wal_dir))?;
        let pending_wal = pending
            .host
            .runtime_wal()
            .context("pending-recovery runtime WAL is unavailable")?
            .recover_read_only()
            .context("failed to inspect pending-Action recovery")?;
        pending_action_recovered = pending_wal
            .witnessed_submissions
            .records()
            .iter()
            .any(|record| record.submission.submission_id == first_submission_id)
            && pending_wal.provenance_entries.is_empty()
            && pending_wal.receipt_correlations.is_empty()
            && pending
                .host
                .echo_operation_action_outcome_v1(&first_submission_id)
                .is_none()
            && pending.host.runtime().pending_witnessed_submission_count() == 1
            && pending
                .host
                .engine()
                .installed_echo_operation_package(package_id)
                .is_some()
            && current_state(&pending)?.state_root() == initial_state_root;
        if !pending_action_recovered {
            bail!("fresh host did not recover the accepted Action as pending work");
        }

        pending
            .host
            .install_echo_operation_action_admission_policy_v1(invocation_policy);
        let steps = pending
            .host
            .tick_once()
            .context("scheduler failed to construct the recovered executable-operation Tick")?;
        if steps.len() != 1 || steps[0].admitted_count != 1 {
            bail!("singleton proof produced an unexpected scheduler selection");
        }
        scheduler_action_count = steps[0].admitted_count;
        let committed_receipt = match pending
            .host
            .echo_operation_action_outcome_v1(&first_submission_id)
        {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => receipt,
            outcome => bail!(
                "scheduler did not publish a committed typed Action outcome: {}",
                action_outcome_summary(outcome)
            ),
        };
        tick_commit_id = hex::encode(committed_receipt.commit_id());
        receipt_digest = hex::encode(committed_receipt.digest());
        commit_global_tick = committed_receipt
            .commit_global_tick()
            .context("committed Action receipt has no global Tick coordinate")?
            .as_u64();
        worldline_tick_after = committed_receipt.worldline_tick_after().as_u64();
        application_result = application_result_report(
            committed_receipt
                .committed_application_result()
                .context("committed Action receipt has no typed application result")?,
        );
        let value = node_value(
            &pending,
            package.required_node_type,
            package.required_attachment_type,
        )?;
        if value != input.replacement {
            bail!("committed state does not contain the typed replacement bytes");
        }
        committed_state_root = current_state(&pending)?.state_root();
    }

    let action_recovered;
    let tick_recovered;
    let state_recovered;
    let outcome_recovered;
    let receipt_recovered;
    let recovered_application_results;
    let duplicate;

    {
        let mut recovered = build_host(&input.basis, &input.key, false)?;
        recovered
            .host
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(&config.wal_dir))?;
        let recovered_wal = recovered
            .host
            .runtime_wal()
            .context("recovered runtime WAL is unavailable")?
            .recover_read_only()
            .context("failed to inspect recovered runtime WAL")?;
        action_recovered = recovered_wal
            .witnessed_submissions
            .records()
            .iter()
            .any(|record| record.submission.submission_id == first_submission_id);
        tick_recovered = recovered_wal
            .receipt_correlations
            .iter()
            .any(|record| record.submission_id == first_submission_id);
        state_recovered = current_state(&recovered)?.state_root() == committed_state_root
            && node_value(
                &recovered,
                package.required_node_type,
                package.required_attachment_type,
            )? == input.replacement;
        let recovered_result = match recovered
            .host
            .echo_operation_action_outcome_v1(&first_submission_id)
        {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                Some(application_result_report(
                    receipt
                        .committed_application_result()
                        .context("recovered Action outcome has no typed application result")?,
                ))
            }
            _ => None,
        };
        outcome_recovered = recovered_result.is_some();
        let wal_result = recovered_wal
            .echo_operation_action_outcomes
            .iter()
            .find_map(|(submission_id, _, outcome)| {
                (*submission_id == first_submission_id)
                    .then_some(outcome)
                    .and_then(|outcome| match outcome {
                        EchoOperationActionOutcomeV1::Committed(receipt) => {
                            receipt.committed_application_result()
                        }
                        EchoOperationActionOutcomeV1::Obstructed(_)
                        | EchoOperationActionOutcomeV1::BoundedRead(_)
                        | EchoOperationActionOutcomeV1::Violated(_)
                        | EchoOperationActionOutcomeV1::RejectedFootprintConflict(_)
                        | EchoOperationActionOutcomeV1::Effect(_) => None,
                    })
                    .map(application_result_report)
            });
        receipt_recovered = wal_result.is_some()
            && recovered_wal
                .receipt_correlations
                .iter()
                .any(|record| record.submission_id == first_submission_id);
        recovered_application_results = comparable_recovered_application_results(
            &application_result,
            recovered_result,
            wal_result,
        )?;

        recovered
            .host
            .install_echo_operation_action_admission_policy_v1(invocation_policy);
        let state_before_duplicate = current_state(&recovered)?.state_root();
        let value_before_duplicate = node_value(
            &recovered,
            package.required_node_type,
            package.required_attachment_type,
        )?;
        let duplicate_invocation = invocation(
            &recovered,
            &package,
            package_id,
            authority_grant_identity,
            &input,
            EchoOperationAnchoredNodeOccupancyV1::NodeAndAttachment,
        )?;
        let duplicate_envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead {
                key: recovered.head,
            },
            duplicate_invocation,
        )
        .context("failed to encode duplicate Action envelope")?;
        let duplicate_submission_id = recovered
            .host
            .app()
            .submit_intent_with_runtime_wal_ack(duplicate_envelope)
            .context("Echo refused durable duplicate Action acceptance")?
            .submission_id;
        let duplicate_steps = recovered
            .host
            .tick_once()
            .context("scheduler failed to decide the duplicate Action")?;
        if duplicate_steps.len() != 1 || duplicate_steps[0].admitted_count != 1 {
            bail!("duplicate proof produced an unexpected scheduler selection");
        }
        let duplicate_obstruction = match recovered
            .host
            .echo_operation_action_outcome_v1(&duplicate_submission_id)
        {
            Some(EchoOperationActionOutcomeV1::Obstructed(obstruction))
                if obstruction.kind() == EchoOperationObstructionKindV1::PreconditionMismatch =>
            {
                package.obstruction_coordinate.clone()
            }
            outcome => bail!(
                "duplicate Action produced unexpected outcome: {}",
                action_outcome_summary(outcome)
            ),
        };
        duplicate = duplicate_report(
            duplicate_obstruction,
            state_before_duplicate,
            current_state(&recovered)?.state_root(),
            package.required_attachment_type,
            &value_before_duplicate,
            &node_value(
                &recovered,
                package.required_node_type,
                package.required_attachment_type,
            )?,
        )?;
    }
    if !action_recovered
        || !tick_recovered
        || !state_recovered
        || !outcome_recovered
        || !receipt_recovered
    {
        bail!("fresh host did not recover the complete Action/Tick/state/outcome/Receipt witness");
    }
    let mutated_initial_state_refusal = {
        let mut mutated = build_host(&input.basis, &input.key, true)?;
        match mutated
            .host
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(&config.wal_dir))
        {
            Err(TrustedRuntimeHostError::Wal(
                TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                    detail:
                        "Action basis disagrees with reconstructed causal state"
                        | "Action basis state cannot be reconstructed",
                },
            )) => "echo-operation-execution-mismatch/action-basis",
            Err(error) => {
                bail!("mutated initial state produced an unexpected recovery refusal: {error}")
            }
            Ok(()) => bail!("runtime WAL recovery accepted a mutated initial state"),
        }
    };

    Ok(RunEdictOperationReport {
        operation: package.operation_coordinate,
        artifacts: ArtifactReport {
            package: artifact_identity(package_sha256),
            verification_report: artifact_identity(verification_report_sha256),
            lawpack_manifest: artifact_identity(lawpack_manifest_sha256),
        },
        causal_site: CausalSiteReport {
            basis: input.basis,
            node_key: input.key,
            worldline_id,
            warp_id,
            node_id,
            submission_id: hex::encode(first_submission_id),
            tick_commit_id,
            receipt_digest,
            commit_global_tick,
            worldline_tick_after,
        },
        submission: SubmissionReport {
            wal_committed_before_ack,
        },
        scheduler: SchedulerReport {
            action_count: scheduler_action_count,
        },
        state: StateReport {
            value_utf8: String::from_utf8(input.replacement)
                .context("replacement value is not UTF-8")?,
        },
        application_result,
        recovery: RecoveryReport {
            pending_action_recovered,
            action_recovered,
            tick_recovered,
            state_recovered,
            outcome_recovered,
            receipt_recovered,
            application_result_recovered: true,
            fresh_host_application_result: recovered_application_results.fresh_host,
            wal_application_result: recovered_application_results.wal,
            mutated_initial_state_refusal,
        },
        duplicate,
    })
}

fn duplicate_report(
    obstruction: String,
    application_state_root_before: [u8; 32],
    application_state_root_after: [u8; 32],
    target_value_type: TypeId,
    target_value_before: &[u8],
    target_value_after: &[u8],
) -> Result<DuplicateReport> {
    if application_state_root_before != application_state_root_after
        || target_value_before != target_value_after
    {
        bail!("obstructed duplicate Action changed committed state");
    }
    Ok(DuplicateReport {
        obstruction,
        application_state_root_before: hex::encode(application_state_root_before),
        application_state_root_after: hex::encode(application_state_root_after),
        target_value_digest_before: hex::encode(echo_operation_atom_value_digest_v1(
            target_value_type,
            target_value_before,
        )),
        target_value_digest_after: hex::encode(echo_operation_atom_value_digest_v1(
            target_value_type,
            target_value_after,
        )),
    })
}

fn artifact_identity(digest_hex: String) -> ArtifactIdentity {
    ArtifactIdentity {
        algorithm: "sha256",
        digest_hex,
    }
}

fn application_result_report(result: &EchoOperationApplicationResultV1) -> ApplicationResultReport {
    ApplicationResultReport {
        projection_identity: hex::encode(result.projection_identity()),
        output_type: result.output_type().to_owned(),
        canonical_bytes_hex: hex::encode(result.canonical_bytes()),
        result_identity: hex::encode(result.identity()),
    }
}

struct ComparableRecoveredApplicationResults {
    fresh_host: ApplicationResultReport,
    wal: ApplicationResultReport,
}

fn comparable_recovered_application_results(
    expected: &ApplicationResultReport,
    fresh_host: Option<ApplicationResultReport>,
    wal: Option<ApplicationResultReport>,
) -> Result<ComparableRecoveredApplicationResults> {
    let (Some(fresh_host), Some(wal)) = (fresh_host, wal) else {
        bail!("fresh host or WAL is missing the recovered application result");
    };
    if fresh_host != *expected || wal != *expected {
        bail!("fresh host or WAL recovered substituted application result evidence");
    }
    Ok(ComparableRecoveredApplicationResults { fresh_host, wal })
}

fn read_bounded(path: &Path, maximum: u64, label: &str) -> Result<Vec<u8>> {
    let file =
        File::open(path).with_context(|| format!("failed to open {label} {}", path.display()))?;
    let metadata = file
        .metadata()
        .with_context(|| format!("failed to inspect {label} {}", path.display()))?;
    if !metadata.is_file() {
        bail!("{label} is not a regular file: {}", path.display());
    }
    let mut bytes = Vec::with_capacity(
        usize::try_from(metadata.len().min(maximum))
            .context("host byte bound does not fit this platform")?,
    );
    file.take(maximum.saturating_add(1))
        .read_to_end(&mut bytes)
        .with_context(|| format!("failed to read {label} {}", path.display()))?;
    if u64::try_from(bytes.len())? > maximum {
        bail!("{label} exceeds the {maximum}-byte host bound");
    }
    Ok(bytes)
}

fn parse_package(value: &CanonicalValueV1) -> Result<PackageMetadata> {
    require_text(value, "schema", "package", "echo.operation-package/v1")?;
    let result_projection = map_field(value, "application_result_projection", "package")?;
    let program_bytes = bytes_field(value, "program", "package")?;
    let program =
        decode_canonical_cbor_v1(program_bytes).context("package program is not canonical")?;
    require_text(
        &program,
        "schema",
        "package program",
        "echo.operation-program/v1",
    )?;
    let target_intrinsic = target_intrinsic_for_program_kind(nonempty_text_field(
        &program,
        "kind",
        "package program",
    )?)?;
    let budget = map_field(value, "budget_ceiling", "package")?;
    let semantic_closure = map_field(value, "semantic_closure", "package")?;
    Ok(PackageMetadata {
        operation_coordinate: nonempty_text_field(value, "operation_coordinate", "package")?
            .to_owned(),
        obstruction_coordinate: nonempty_text_field(value, "obstruction_coordinate", "package")?
            .to_owned(),
        lawpack_coordinate: nonempty_text_field(
            semantic_closure,
            "lawpack_coordinate",
            "semantic closure",
        )?
        .to_owned(),
        lawpack_identity: hash_field(semantic_closure, "lawpack_identity", "semantic closure")?,
        authority_profile_identity: hash_field(value, "authority_profile_identity", "package")?,
        target_profile_identity: hash_field(value, "target_profile_identity", "package")?,
        target_ir_identity: hash_field(semantic_closure, "target_ir_identity", "semantic closure")?,
        result_projection_identity: hash_field(
            result_projection,
            "artifact_identity",
            "application result projection",
        )?,
        target_intrinsic,
        budget: budget_value(
            budget,
            "steps",
            "read_bytes",
            "write_bytes",
            "package budget",
        )?,
        required_node_type: TypeId(hash_field(
            &program,
            "required_node_type",
            "package program",
        )?),
        required_attachment_type: TypeId(hash_field(
            &program,
            "required_attachment_type",
            "package program",
        )?),
        maximum_replacement_bytes: u64_field(&program, "max_replacement_bytes", "package program")?,
    })
}

fn target_intrinsic_for_program_kind(program_kind: &str) -> Result<&'static str> {
    match program_kind {
        PROGRAM_KIND => Ok(TARGET_INTRINSIC),
        unsupported => bail!("package program uses unsupported kind {unsupported}"),
    }
}

fn validate_verification_report(
    bytes: &[u8],
    package: &CanonicalValueV1,
    operation_coordinate: &str,
    expected_target_ir_identity: [u8; 32],
    expected_result_projection_identity: [u8; 32],
) -> Result<()> {
    let report = decode_canonical_cbor_v1(bytes)
        .context("verification report is not canonical Edict CBOR")?;
    require_text(
        &report,
        "apiVersion",
        "verification report",
        VERIFICATION_REPORT_ABI,
    )?;
    require_text(&report, "outcome", "verification report", "accepted")?;
    if !bytes_field(&report, "diagnosticBytes", "verification report")?.is_empty() {
        bail!("accepted verification report contains diagnostics");
    }
    let package_ref = map_field(&report, "package", "verification report")?;
    validate_resource_ref(package_ref, PACKAGE_ROLE, PACKAGE_DOMAIN, package)?;
    let result_projection = map_field(
        &report,
        "applicationResultProjection",
        "verification report",
    )?;
    require_resource_identity(result_projection, operation_coordinate)?;
    if resource_digest(result_projection)? != expected_result_projection_identity {
        bail!("verification report does not bind the package application-result projection");
    }
    let target_ir = map_field(&report, "targetIr", "verification report")?;
    require_resource_identity(target_ir, TARGET_IR_COORDINATE)?;
    if resource_digest(target_ir)? != expected_target_ir_identity {
        bail!("verification report Target IR does not bind the package semantic closure");
    }
    let diagnostic_abi = map_field(&report, "diagnosticAbi", "verification report")?;
    require_resource_identity(diagnostic_abi, DIAGNOSTIC_ABI)?;
    Ok(())
}

fn validate_closure(
    manifest_bytes: &[u8],
    adapter_bytes: &[u8],
    configuration_bytes: &[u8],
    package_lawpack_coordinate: &str,
    expected_lawpack_identity: [u8; 32],
    selected_target_intrinsic: &str,
) -> Result<TargetConfiguration> {
    let manifest =
        decode_canonical_cbor_v1(manifest_bytes).context("lawpack manifest is not canonical")?;
    let adapter =
        decode_canonical_cbor_v1(adapter_bytes).context("lawpack adapter is not canonical")?;
    let configuration = decode_canonical_cbor_v1(configuration_bytes)
        .context("target configuration is not canonical")?;

    require_text(
        &manifest,
        "apiVersion",
        "lawpack manifest",
        "edict.lawpack/v1",
    )?;
    let lawpack_coordinate = format!(
        "{}@{}",
        nonempty_text_field(&manifest, "id", "lawpack manifest")?,
        nonempty_text_field(&manifest, "version", "lawpack manifest")?
    );
    let manifest_identity = digest_canonical_value_bytes_v1(MANIFEST_DOMAIN, &manifest)?;
    if lawpack_coordinate != package_lawpack_coordinate {
        bail!("package lawpack coordinate does not bind the supplied manifest");
    }
    if manifest_identity != expected_lawpack_identity {
        bail!("package lawpack identity does not bind the supplied manifest");
    }

    let adapters = array_field(&manifest, "targetAdapters", "lawpack manifest")?;
    let matching_adapters = adapters
        .iter()
        .filter_map(|selection| {
            map_field(selection, "adapter", "target adapter selection")
                .ok()
                .filter(|resource| resource_ref_binds_declared_coordinate(resource, &adapter))
        })
        .count();
    if matching_adapters != 1 {
        bail!("lawpack manifest must bind the supplied adapter exactly once");
    }

    require_text(&adapter, "apiVersion", "lawpack adapter", ADAPTER_DOMAIN)?;
    let effects = map_field(&adapter, "effectImplementations", "lawpack adapter")?;
    let implementations = map_entries(effects, "lawpack adapter effect implementations")?;
    let selected_implementations = implementations
        .values()
        .filter(|implementation| {
            nonempty_text_field(
                implementation,
                "targetIntrinsic",
                "lawpack adapter effect implementation",
            )
            .is_ok_and(|intrinsic| intrinsic == selected_target_intrinsic)
        })
        .collect::<Vec<_>>();
    let [selected_implementation] = selected_implementations.as_slice() else {
        bail!("lawpack adapter must declare exactly one implementation for the selected package intrinsic");
    };
    let selected_configuration = map_field(
        selected_implementation,
        "targetConfiguration",
        "selected lawpack effect implementation",
    )?;
    if !resource_ref_binds_declared_coordinate(selected_configuration, &configuration) {
        bail!(
            "selected lawpack effect implementation does not bind the supplied target configuration"
        );
    }
    parse_target_configuration(&configuration)
}

fn parse_target_configuration(value: &CanonicalValueV1) -> Result<TargetConfiguration> {
    let api_version = nonempty_text_field(value, "apiVersion", "target configuration")?;
    if !matches!(
        api_version,
        CONFIGURATION_DOMAIN | "echo.operation-lowering-configuration/v2"
    ) {
        bail!("unsupported target configuration.apiVersion: {api_version}");
    }
    require_text(value, "programKind", "target configuration", PROGRAM_KIND)?;
    let binding = map_field(value, "invocationBinding", "target configuration")?;
    require_text(
        binding,
        "nodeIdDerivation",
        "invocation binding",
        NODE_ID_DERIVATION,
    )?;
    require_text(
        binding,
        "warpIdSource",
        "invocation binding",
        WARP_ID_SOURCE,
    )?;
    let budget = map_field(value, "budgetCeiling", "target configuration")?;
    Ok(TargetConfiguration {
        authority_profile: nonempty_text_field(value, "authorityProfile", "target configuration")?
            .to_owned(),
        required_node_type_profile: nonempty_text_field(
            value,
            "requiredNodeTypeProfile",
            "target configuration",
        )?
        .to_owned(),
        required_attachment_type_profile: nonempty_text_field(
            value,
            "requiredAttachmentTypeProfile",
            "target configuration",
        )?
        .to_owned(),
        node_key_field: nonempty_text_field(binding, "nodeKeyField", "invocation binding")?
            .to_owned(),
        replacement_field: nonempty_text_field(binding, "replacementField", "invocation binding")?
            .to_owned(),
        maximum_replacement_bytes: u64_field(value, "maxReplacementBytes", "target configuration")?,
        budget: budget_value(
            budget,
            "steps",
            "readBytes",
            "writeBytes",
            "target configuration budget",
        )?,
    })
}

fn validate_package_configuration(
    package: &PackageMetadata,
    configuration: &TargetConfiguration,
) -> Result<()> {
    if package.authority_profile_identity != profile_digest(&configuration.authority_profile)
        || package.required_node_type
            != TypeId(profile_digest(&configuration.required_node_type_profile))
        || package.required_attachment_type
            != TypeId(profile_digest(
                &configuration.required_attachment_type_profile,
            ))
        || package.maximum_replacement_bytes != configuration.maximum_replacement_bytes
        || package.budget != configuration.budget
        || package.target_profile_identity
            != echo_operation_create_if_absent_target_profile_identity_v1()
    {
        bail!("package meaning does not match the supplied target configuration");
    }
    Ok(())
}

fn action_outcome_summary(outcome: Option<&EchoOperationActionOutcomeV1>) -> String {
    match outcome {
        Some(EchoOperationActionOutcomeV1::Committed(_)) => "committed".to_owned(),
        Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) => {
            format!("obstructed: {:?}", obstruction.kind())
        }
        Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) => {
            format!(
                "footprint conflict ({} blockers)",
                conflict.blocked_by().len()
            )
        }
        Some(EchoOperationActionOutcomeV1::BoundedRead(result)) => {
            format!("bounded read: {:?}", result.arm())
        }
        Some(EchoOperationActionOutcomeV1::Violated(violated)) => {
            format!("refused violation: {:?}", violated.violation())
        }
        Some(EchoOperationActionOutcomeV1::Effect(effect)) => {
            format!("effect: {:?}", effect.arm())
        }
        None => "missing typed Action outcome".to_owned(),
    }
}

fn parse_input(bytes: &[u8], configuration: &TargetConfiguration) -> Result<OperationInput> {
    if configuration.node_key_field == configuration.replacement_field
        || configuration.node_key_field == "basis"
        || configuration.replacement_field == "basis"
    {
        bail!("target configuration input fields must be distinct");
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).context("operation input is not valid JSON")?;
    let mut nodes = 0_u64;
    let canonical_value = canonical_application_input(&value, &mut nodes)?;
    let canonical_bytes = encode_canonical_cbor_v1(&canonical_value)
        .context("operation input cannot be represented as canonical Edict CBOR")?;
    if u64::try_from(canonical_bytes.len())? > MAX_INPUT_BYTES {
        bail!("canonical operation input exceeds the host byte bound");
    }
    let object = value
        .as_object()
        .context("operation input must be one JSON object")?;
    let expected = BTreeSet::from([
        "basis",
        configuration.node_key_field.as_str(),
        configuration.replacement_field.as_str(),
    ]);
    let actual = object.keys().map(String::as_str).collect::<BTreeSet<_>>();
    if actual != expected {
        bail!("operation input fields do not match the target configuration");
    }
    let basis = object
        .get("basis")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .context("operation input basis must be a nonempty string")?;
    let key = object
        .get(&configuration.node_key_field)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .context("operation node key must be a nonempty string")?;
    let replacement = object
        .get(&configuration.replacement_field)
        .and_then(serde_json::Value::as_str)
        .context("operation replacement must be a string")?
        .as_bytes()
        .to_vec();
    if u64::try_from(replacement.len())? > configuration.maximum_replacement_bytes {
        bail!("operation replacement exceeds the configured byte bound");
    }
    Ok(OperationInput {
        basis: basis.to_owned(),
        key: key.to_owned(),
        replacement,
        canonical_bytes,
    })
}

fn canonical_application_input(
    value: &serde_json::Value,
    nodes: &mut u64,
) -> Result<CanonicalValueV1> {
    *nodes = nodes
        .checked_add(1)
        .context("operation input node count overflowed")?;
    if *nodes > 4_096 {
        bail!("operation input exceeds the canonical value-node bound");
    }
    match value {
        serde_json::Value::Null => Ok(CanonicalValueV1::Null),
        serde_json::Value::Bool(value) => Ok(CanonicalValueV1::Bool(*value)),
        serde_json::Value::Number(value) => value
            .as_u64()
            .map(|value| CanonicalValueV1::Integer(i128::from(value)))
            .or_else(|| {
                value
                    .as_i64()
                    .map(|value| CanonicalValueV1::Integer(i128::from(value)))
            })
            .context("operation input numbers must be integers"),
        serde_json::Value::String(value) => Ok(CanonicalValueV1::Text(value.clone())),
        serde_json::Value::Array(values) => values
            .iter()
            .map(|value| canonical_application_input(value, nodes))
            .collect::<Result<Vec<_>>>()
            .map(CanonicalValueV1::Array),
        serde_json::Value::Object(values) => values
            .iter()
            .map(|(key, value)| {
                Ok((
                    CanonicalValueV1::Text(key.clone()),
                    canonical_application_input(value, nodes)?,
                ))
            })
            .collect::<Result<Vec<_>>>()
            .map(CanonicalValueV1::Map),
    }
}

fn install_package(
    host: &mut TrustedRuntimeHost,
    package: &PackageMetadata,
    package_id: warp_core::EchoOperationPackageIdV1,
    package_bytes: Vec<u8>,
) -> Result<()> {
    let admitted = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                &package.operation_coordinate,
                package.authority_profile_identity,
                package.budget,
            ),
            package_bytes,
        )
        .context("Echo independently refused the compiler-produced package")?;
    host.install_admitted_echo_operation_package(admitted)
        .context("Echo failed to durably install the admitted package")?;
    Ok(())
}

fn build_host(basis: &str, key: &str, mutated: bool) -> Result<HostFixture> {
    let lane_label = format!("edict-operation-lane:{basis}");
    let warp_id = make_warp_id(&lane_label);
    let root_id = make_node_id(&format!("{lane_label}:root"));
    let target_id = NodeId(Sha256::digest(key.as_bytes()).into());
    if target_id == root_id {
        bail!("derived operation node collides with the action-lane root");
    }
    let node = NodeKey {
        warp_id,
        local_id: target_id,
    };
    let mut store = GraphStore::new(warp_id);
    store.insert_node(
        root_id,
        NodeRecord {
            ty: make_type_id("echo.edict-operation-runner/root/v1"),
        },
    );
    if mutated {
        store.set_node_attachment(
            root_id,
            Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id("echo.edict-operation-runner/mutated-basis/v1"),
                Bytes::from_static(b"mutated"),
            ))),
        );
    }
    let state = WorldlineState::from_root_store(store, root_id)?;
    let worldline_id = WorldlineId::from_bytes(domain_hash(
        b"echo:edict-operation-runner-worldline:v1\0",
        basis.as_bytes(),
    ));
    let head = WriterHeadKey {
        worldline_id,
        head_id: make_head_id(&format!("{lane_label}:head")),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime.register_worldline(worldline_id, state)?;
    runtime.register_writer_head(WriterHead::with_routing(
        head,
        PlaybackMode::Play,
        InboxPolicy::AcceptAll,
        None,
        true,
    ))?;

    let mut engine_store = GraphStore::default();
    let engine_root = make_node_id("edict-operation-runner-engine-root");
    engine_store.insert_node(
        engine_root,
        NodeRecord {
            ty: make_type_id("echo.edict-operation-runner/engine-root/v1"),
        },
    );
    let engine = EngineBuilder::new(engine_store, engine_root)
        .scheduler(SchedulerKind::Radix)
        .workers(1)
        .build();
    Ok(HostFixture {
        host: TrustedRuntimeHost::new(runtime, engine)?,
        head,
        node,
    })
}

fn invocation(
    fixture: &HostFixture,
    package: &PackageMetadata,
    package_id: warp_core::EchoOperationPackageIdV1,
    authority_grant_identity: [u8; 32],
    input: &OperationInput,
    occupancy: EchoOperationAnchoredNodeOccupancyV1,
) -> Result<Vec<u8>> {
    let application_basis =
        echo_operation_anchored_node_creation_application_basis_v1(fixture.node, occupancy);
    let evaluation_basis = fixture
        .host
        .echo_operation_evaluation_basis_v1(fixture.head, application_basis)?;
    EchoOperationInvocation::anchored_node_attachment_create_if_absent_with_application_input(
        package_id,
        &package.operation_coordinate,
        evaluation_basis,
        authority_grant_identity,
        package.budget,
        fixture.node,
        input.replacement.clone(),
        input.canonical_bytes.clone(),
    )
    .to_canonical_bytes()
    .context("failed to encode canonical executable-operation invocation")
}

fn current_state(fixture: &HostFixture) -> Result<&WorldlineState> {
    fixture
        .host
        .runtime()
        .worldlines()
        .get(&fixture.head.worldline_id)
        .map(warp_core::WorldlineFrontier::state)
        .context("operation worldline is unavailable")
}

fn node_value(
    fixture: &HostFixture,
    expected_node_type: TypeId,
    expected_attachment_type: TypeId,
) -> Result<Vec<u8>> {
    let store = current_state(fixture)?
        .store(&fixture.node.warp_id)
        .context("operation node store is absent")?;
    let node = store
        .node(&fixture.node.local_id)
        .context("operation node is absent")?;
    if node.ty != expected_node_type {
        bail!("operation node has the wrong declared type");
    }
    let attachment = store
        .node_attachment(&fixture.node.local_id)
        .context("operation node attachment is absent")?;
    let AttachmentValue::Atom(atom) = attachment else {
        bail!("operation node attachment is not an atom");
    };
    if atom.type_id != expected_attachment_type {
        bail!("operation node attachment has the wrong declared type");
    }
    Ok(atom.bytes.to_vec())
}

fn validate_resource_ref(
    resource: &CanonicalValueV1,
    expected_coordinate: &str,
    digest_domain: &str,
    value: &CanonicalValueV1,
) -> Result<()> {
    require_resource_identity(resource, expected_coordinate)?;
    let actual = resource_digest(resource)?;
    let expected = digest_canonical_value_bytes_v1(digest_domain, value)?;
    if actual != expected {
        bail!("resource {expected_coordinate} does not bind the supplied canonical artifact");
    }
    Ok(())
}

fn resource_ref_binds_declared_coordinate(
    resource: &CanonicalValueV1,
    value: &CanonicalValueV1,
) -> bool {
    // Edict lawpack-v1 resource references use their manifest-declared ID as
    // the canonical digest domain. The containing manifest or adapter is
    // independently digest-bound before this relation is evaluated.
    resource_coordinate(resource).is_ok_and(|coordinate| {
        resource_digest(resource).is_ok_and(|actual| {
            digest_canonical_value_bytes_v1(coordinate, value)
                .is_ok_and(|expected| actual == expected)
        })
    })
}

fn require_resource_identity(resource: &CanonicalValueV1, expected: &str) -> Result<()> {
    let coordinate = resource_coordinate(resource)?;
    if coordinate != expected {
        bail!("resource coordinate mismatch: expected {expected}, found {coordinate}");
    }
    let _ = resource_digest(resource)?;
    Ok(())
}

fn resource_coordinate(resource: &CanonicalValueV1) -> Result<&str> {
    nonempty_text_field(resource, "id", "resource reference")
}

fn resource_digest(resource: &CanonicalValueV1) -> Result<[u8; 32]> {
    let digest = array_field(resource, "digest", "resource reference")?;
    match digest {
        [CanonicalValueV1::Text(algorithm), CanonicalValueV1::Bytes(bytes)]
            if algorithm == "sha256" =>
        {
            bytes
                .as_slice()
                .try_into()
                .context("resource digest must contain exactly 32 bytes")
        }
        _ => bail!("resource digest must be [\"sha256\", bytes32]"),
    }
}

fn map_entries<'a>(
    value: &'a CanonicalValueV1,
    subject: &str,
) -> Result<BTreeMap<&'a str, &'a CanonicalValueV1>> {
    let CanonicalValueV1::Map(entries) = value else {
        bail!("{subject} must be a canonical map");
    };
    let mut fields = BTreeMap::new();
    for (key, value) in entries {
        let CanonicalValueV1::Text(key) = key else {
            bail!("{subject} contains a non-text map key");
        };
        if fields.insert(key.as_str(), value).is_some() {
            bail!("{subject} repeats field {key}");
        }
    }
    Ok(fields)
}

fn field<'a>(
    value: &'a CanonicalValueV1,
    name: &str,
    subject: &str,
) -> Result<&'a CanonicalValueV1> {
    map_entries(value, subject)?
        .get(name)
        .copied()
        .with_context(|| format!("{subject} is missing {name}"))
}

fn map_field<'a>(
    value: &'a CanonicalValueV1,
    name: &str,
    subject: &str,
) -> Result<&'a CanonicalValueV1> {
    let value = field(value, name, subject)?;
    if matches!(value, CanonicalValueV1::Map(_)) {
        Ok(value)
    } else {
        bail!("{subject}.{name} must be a map");
    }
}

fn array_field<'a>(
    value: &'a CanonicalValueV1,
    name: &str,
    subject: &str,
) -> Result<&'a [CanonicalValueV1]> {
    match field(value, name, subject)? {
        CanonicalValueV1::Array(values) => Ok(values),
        _ => bail!("{subject}.{name} must be an array"),
    }
}

fn nonempty_text_field<'a>(
    value: &'a CanonicalValueV1,
    name: &str,
    subject: &str,
) -> Result<&'a str> {
    match field(value, name, subject)? {
        CanonicalValueV1::Text(value) if !value.is_empty() => Ok(value),
        _ => bail!("{subject}.{name} must be nonempty text"),
    }
}

fn require_text(value: &CanonicalValueV1, name: &str, subject: &str, expected: &str) -> Result<()> {
    let actual = nonempty_text_field(value, name, subject)?;
    if actual != expected {
        bail!("{subject}.{name} must equal {expected}, found {actual}");
    }
    Ok(())
}

fn bytes_field<'a>(value: &'a CanonicalValueV1, name: &str, subject: &str) -> Result<&'a [u8]> {
    match field(value, name, subject)? {
        CanonicalValueV1::Bytes(bytes) => Ok(bytes),
        _ => bail!("{subject}.{name} must be bytes"),
    }
}

fn hash_field(value: &CanonicalValueV1, name: &str, subject: &str) -> Result<[u8; 32]> {
    bytes_field(value, name, subject)?
        .try_into()
        .with_context(|| format!("{subject}.{name} must contain exactly 32 bytes"))
}

fn u64_field(value: &CanonicalValueV1, name: &str, subject: &str) -> Result<u64> {
    match field(value, name, subject)? {
        CanonicalValueV1::Integer(value) => {
            u64::try_from(*value).with_context(|| format!("{subject}.{name} must be a uint"))
        }
        _ => bail!("{subject}.{name} must be a uint"),
    }
}

fn budget_value(
    value: &CanonicalValueV1,
    steps: &str,
    read_bytes: &str,
    write_bytes: &str,
    subject: &str,
) -> Result<EchoOperationBudgetV1> {
    let budget = EchoOperationBudgetV1::new(
        u64_field(value, steps, subject)?,
        u64_field(value, read_bytes, subject)?,
        u64_field(value, write_bytes, subject)?,
    );
    if budget.steps() == 0 {
        bail!("{subject} must grant at least one step");
    }
    Ok(budget)
}

fn profile_digest(label: &str) -> [u8; 32] {
    domain_hash(b"echo:operation-profile:v1\0", label.as_bytes())
}

fn domain_hash(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::{
        comparable_recovered_application_results, duplicate_report, ApplicationResultReport,
    };
    use warp_core::make_type_id;

    #[test]
    fn substituted_recovered_application_result_cannot_produce_a_passing_witness() {
        let expected = ApplicationResultReport {
            projection_identity: "11".repeat(32),
            output_type: "test.output/v1".to_owned(),
            canonical_bytes_hex: "a0".to_owned(),
            result_identity: "22".repeat(32),
        };

        let mut changed_fresh_host = expected.clone();
        changed_fresh_host.canonical_bytes_hex = "f6".to_owned();
        assert!(
            comparable_recovered_application_results(
                &expected,
                Some(changed_fresh_host),
                Some(expected.clone()),
            )
            .is_err(),
            "substituted fresh-host result bytes must fail closed"
        );

        let mut changed_wal = expected.clone();
        changed_wal.output_type = "test.other-output/v1".to_owned();
        assert!(
            comparable_recovered_application_results(
                &expected,
                Some(expected.clone()),
                Some(changed_wal),
            )
            .is_err(),
            "a substituted WAL result schema must fail closed"
        );
    }

    #[test]
    fn duplicate_mutation_cannot_produce_a_passing_witness() {
        let root = [0x11; 32];
        let target_value_type = make_type_id("test.target-value/v1");

        let root_mutation = duplicate_report(
            "test.obstruction".to_owned(),
            root,
            [0x22; 32],
            target_value_type,
            b"value",
            b"value",
        );
        assert!(
            root_mutation.is_err(),
            "a changed application-state root must fail closed"
        );

        let value_mutation = duplicate_report(
            "test.obstruction".to_owned(),
            root,
            root,
            target_value_type,
            b"value",
            b"changed",
        );
        assert!(
            value_mutation.is_err(),
            "a changed target value must fail closed"
        );
    }
    #[test]
    fn create_configuration_accepts_only_supported_version_selectors() -> Result<(), String> {
        use echo_edict_canonical::{decode_canonical_cbor_v1, CanonicalValueV1};
        let fixture = decode_canonical_cbor_v1(include_bytes!(
            "../../crates/echo-edict-provider-verifier/tests/fixtures/compiler-produced-key-bound/echo-operation-configuration.cbor"
        )).map_err(|error| error.to_string())?;
        for (version, supported) in [
            ("echo.operation-lowering-configuration/v1", true),
            ("echo.operation-lowering-configuration/v2", true),
            ("echo.operation-lowering-configuration/v3", false),
        ] {
            let mut value = fixture.clone();
            let CanonicalValueV1::Map(fields) = &mut value else {
                return Err("configuration must be a map".to_owned());
            };
            let (_, selector) = fields
                .iter_mut()
                .find(|(key, _)| key == &CanonicalValueV1::Text("apiVersion".to_owned()))
                .ok_or_else(|| "configuration selector must be present".to_owned())?;
            *selector = CanonicalValueV1::Text(version.to_owned());
            let result = super::parse_target_configuration(&value);
            if supported {
                result.map_err(|error| error.to_string())?;
            } else {
                assert_eq!(
                    result
                        .err()
                        .ok_or_else(|| "unknown selector must refuse".to_owned())?
                        .to_string(),
                    format!("unsupported target configuration.apiVersion: {version}")
                );
            }
        }
        Ok(())
    }
}
