// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Integration test for the echo-wesley-gen CLI (Wesley IR -> Rust code).

#[path = "generation/enums.rs"]
mod enums;

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

const TOY_COUNTER_IR: &str = include_str!("fixtures/toy-counter/echo-ir-v1.json");

// ---------------------------------------------------------------------------
// Test harness speedups.
//
// The integration tests in this file used to be 60-120s each because every
// one of them paid two avoidable costs:
//
//   1. `cargo run -p echo-wesley-gen --` on every invocation, which forced
//      cargo to re-check freshness across the whole dependency graph even
//      when the binary was already current.
//   2. Each generated consumer crate (under `target/echo-wesley-gen-*-smoke
//      /<PID>/...`) had its own independent `target/` directory, so
//      `echo-wasm-abi`, `echo-registry-api`, and `serde` were recompiled
//      from scratch for every test instead of shared across the suite.
//
// The two helpers below kill both costs:
//
//   * `wesley_gen_binary()` builds `echo-wesley-gen` once per test binary
//     (`OnceLock`) and returns the path to the compiled binary. All later
//     invocations exec the binary directly, skipping cargo's freshness check.
//   * `shared_consumer_target_dir()` returns a single stable path under the
//     workspace `target/` directory. Every cargo invocation against a
//     generated consumer crate runs with `CARGO_TARGET_DIR` set to that
//     path, so the heavy upstream dependencies compile exactly once for the
//     entire suite and stay cached across `cargo test` runs.
// ---------------------------------------------------------------------------

/// Build `echo-wesley-gen` once per test binary and reuse the compiled path.
///
/// The binary is built under the workspace's normal target directory so the
/// dev profile artifacts are shared with day-to-day workflows. Cargo is
/// still invoked once (the first call) so the binary is guaranteed fresh
/// against the current source; subsequent calls return immediately.
fn wesley_gen_binary() -> &'static Path {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY
        .get_or_init(|| {
            // Use `--message-format=json` so we can read the compiler-
            // executable path directly instead of guessing where the binary
            // landed (works across debug/release and custom profiles).
            let output = Command::new("cargo")
                .args([
                    "build",
                    "-p",
                    "echo-wesley-gen",
                    "--bin",
                    "echo-wesley-gen",
                    "--message-format=json-render-diagnostics",
                ])
                .stderr(Stdio::inherit())
                .output()
                .expect("failed to build echo-wesley-gen for tests");
            assert!(
                output.status.success(),
                "cargo build of echo-wesley-gen failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            for line in output.stdout.split(|b| *b == b'\n') {
                if line.is_empty() {
                    continue;
                }
                let msg: serde_json::Value = match serde_json::from_slice(line) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if msg.get("reason").and_then(|r| r.as_str()) != Some("compiler-artifact") {
                    continue;
                }
                let target = msg.get("target").and_then(|t| t.as_object());
                let is_bin = target
                    .and_then(|t| t.get("kind"))
                    .and_then(|k| k.as_array())
                    .is_some_and(|kinds| kinds.iter().any(|k| k.as_str() == Some("bin")));
                let name_matches = target.and_then(|t| t.get("name")).and_then(|n| n.as_str())
                    == Some("echo-wesley-gen");
                if !(is_bin && name_matches) {
                    continue;
                }
                if let Some(exe) = msg.get("executable").and_then(|e| e.as_str()) {
                    return PathBuf::from(exe);
                }
            }
            panic!(
                "cargo build produced no echo-wesley-gen bin artifact in JSON output:\n{}",
                String::from_utf8_lossy(&output.stdout)
            );
        })
        .as_path()
}

/// Returns the shared `CARGO_TARGET_DIR` path used for every generated
/// consumer crate. All consumer crates share this directory so upstream
/// deps (`echo-wasm-abi`, `echo-registry-api`, `serde`, …) compile once
/// for the whole suite instead of once per test, both within a single
/// `cargo test` run and across runs while the path stays warm.
fn shared_consumer_target_dir() -> PathBuf {
    let dir = workspace_root()
        .join("target")
        .join("echo-wesley-gen-test-consumer-cache");
    fs::create_dir_all(&dir).expect("failed to create shared consumer target dir");
    dir
}

/// Spawns the pre-built `echo-wesley-gen` binary, pipes `ir` to stdin, and
/// returns the output. Equivalent to the old `cargo run -p echo-wesley-gen
/// -- <args>` flow but without re-checking freshness per invocation.
fn run_wesley_gen(ir: &str) -> Output {
    run_wesley_gen_with_args(ir, &[])
}

/// Spawns the pre-built `echo-wesley-gen` binary with extra CLI args.
fn run_wesley_gen_with_args(ir: &str, args: &[&str]) -> Output {
    let mut child = Command::new(wesley_gen_binary())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn echo-wesley-gen");

    let mut stdin = child.stdin.take().expect("failed to get stdin");
    match stdin.write_all(ir.as_bytes()) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::BrokenPipe => {}
        Err(err) => panic!("failed to write to stdin: {err}"),
    }
    drop(stdin);

    child.wait_with_output().expect("failed to wait on child")
}

fn run_wesley_gen_schema(schema_path: &Path) -> Output {
    Command::new(wesley_gen_binary())
        .args(["--schema"])
        .arg(schema_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("failed to run echo-wesley-gen")
}

fn generated_str_const<'a>(source: &'a str, name: &str) -> &'a str {
    let prefix = format!("pub const {name}: &str = \"");
    let start = source.find(&prefix).expect("missing generated const") + prefix.len();
    let rest = &source[start..];
    let end = rest.find('"').expect("generated const is not closed");
    &rest[..end]
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root ancestor missing")
        .to_path_buf()
}

#[test]
fn test_generate_from_graphql_schema_uses_wesley_core() {
    let workspace = workspace_root();
    let fixture_dir = workspace
        .join("target")
        .join("echo-wesley-gen-schema-fixture")
        .join(std::process::id().to_string());
    fs::create_dir_all(&fixture_dir).expect("failed to create schema fixture dir");
    let schema_path = fixture_dir.join("counter.graphql");
    fs::write(
        &schema_path,
        r#"
directive @wes_op(name: String!) on FIELD_DEFINITION
directive @wes_footprint(reads: [String!], writes: [String!]) on FIELD_DEFINITION

type CounterValue {
  value: Int!
}

input IncrementInput {
  amount: Int!
}

type Query {
  counterValue: CounterValue! @wes_op(name: "counterValue")
}

type Mutation {
  increment(input: IncrementInput!): CounterValue!
    @wes_op(name: "increment")
    @wes_footprint(reads: ["CounterValue"], writes: ["CounterValue"])
}
"#,
    )
    .expect("failed to write schema fixture");

    let output = run_wesley_gen_schema(&schema_path);

    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("pub struct CounterValue"));
    assert!(stdout.contains("pub struct IncrementInput"));
    assert!(stdout.contains("pub const ECHO_CONTRACT_ABI_VERSION: u32 = 1"));
    assert!(stdout.contains("pub const CODEC_ID: &str = \"le-binary-v1\""));
    assert!(stdout.contains("pub const REGISTRY_VERSION: u32 = 1"));
    assert!(stdout.contains("pub const WESLEY_GENERATOR_VERSION: &str = \"echo-wesley-gen/0.1.0\""));
    assert!(stdout.contains("pub const CONTRACT_HOST_HELPER_API_VERSION: u32 = 1"));
    assert!(stdout.contains("pub const OP_COUNTER_VALUE: u32 ="));
    assert!(stdout.contains("pub const OP_INCREMENT: u32 ="));
    assert!(stdout.contains("pub struct CounterValueVars"));
    assert!(stdout.contains("pub struct IncrementVars"));
    assert!(stdout.contains("pub fn counter_value_observe_optic_request"));
    assert!(stdout.contains("pub fn increment_dispatch_optic_intent_request"));
    assert!(stdout.contains("directives_json:"));
    assert!(stdout.contains("\\\"wes_footprint\\\""));
    assert!(stdout.contains("OP_INCREMENT_FOOTPRINT_CERTIFICATE"));
    assert!(stdout.contains("footprint_certificate: Some(&OP_INCREMENT_FOOTPRINT_CERTIFICATE)"));
}

#[test]
fn test_schema_operation_id_collision_fails_closed() {
    let workspace = workspace_root();
    let fixture_dir = workspace
        .join("target")
        .join("echo-wesley-gen-schema-fixture")
        .join(format!("{}-collision", std::process::id()));
    fs::create_dir_all(&fixture_dir).expect("failed to create schema fixture dir");
    let schema_path = fixture_dir.join("counter.graphql");
    fs::write(
        &schema_path,
        r#"
directive @wes_op(name: String!) on FIELD_DEFINITION

type CounterValue {
  value: Int!
}

type Query {
  qbkxqtpuqmzm1zzt: CounterValue! @wes_op(name: "qbkxqtpuqmzm1zzt")
  qgcpfdz1bsy: CounterValue! @wes_op(name: "qgcpfdz1bsy")
}
"#,
    )
    .expect("failed to write schema fixture");

    let output = run_wesley_gen_schema(&schema_path);

    assert!(
        !output.status.success(),
        "schema op id collision should fail closed"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("operation id collision"),
        "stderr did not explain collision: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_consumer_smoke_crate(generated: &str) -> PathBuf {
    let workspace = workspace_root();
    let crate_dir = workspace
        .join("target")
        .join("echo-wesley-gen-consumer-smoke")
        .join(std::process::id().to_string());
    if crate_dir.exists() {
        fs::remove_dir_all(&crate_dir).expect("failed to remove old smoke crate");
    }
    fs::create_dir_all(crate_dir.join("src")).expect("failed to create smoke crate");

    let registry_path = workspace.join("crates/echo-registry-api");
    let wasm_abi_path = workspace.join("crates/echo-wasm-abi");
    let warp_wasm_path = workspace.join("crates/warp-wasm");
    fs::write(
        crate_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "echo-wesley-gen-consumer-smoke"
version = "0.0.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
echo-registry-api = {{ path = "{}" }}
echo-wasm-abi = {{ path = "{}" }}
warp-wasm = {{ path = "{}" }}
blake3 = "1"
serde = {{ version = "1.0", features = ["derive"] }}
    "#,
            registry_path.display(),
            wasm_abi_path.display(),
            warp_wasm_path.display()
        ),
    )
    .expect("failed to write smoke Cargo.toml");
    fs::write(crate_dir.join("src/generated.rs"), generated)
        .expect("failed to write generated module");
    fs::write(
        crate_dir.join("src/lib.rs"),
        r#"
mod generated;

#[cfg(test)]
mod tests {
    use super::generated::{
        __echo_wesley_generated::{CounterValueVars, IncrementVars},
        counter_value_observation_request, counter_value_observation_request_raw_vars,
        counter_value_observe_optic_request, counter_value_observe_optic_request_raw_vars,
        encode_counter_value_vars, increment_dispatch_optic_intent_request, pack_increment_intent,
        CONTRACT_HOST_HELPER_API_VERSION, ECHO_CONTRACT_ABI_VERSION, IncrementInput, CODEC_ID,
        OP_COUNTER_VALUE, OP_INCREMENT, OP_INCREMENT_FOOTPRINT_ARTIFACT_HASH,
        OP_INCREMENT_FOOTPRINT_CERTIFICATE_HASH, REGISTRY, REGISTRY_VERSION, SCHEMA_SHA256,
        WESLEY_GENERATOR_VERSION,
    };
    use echo_registry_api::{
        verify_contract_artifact, ContractArtifactTrustPosture, ContractArtifactVerificationPolicy,
        ExpectedFootprintCertificate, OpKind, RegistryProvider,
    };
    use echo_wasm_abi::kernel_port::{
        AbiError, AdmissionLawId, BuiltinObserverPlan, CoordinateAt, DispatchOpticIntentRequest,
        DispatchResponse, EchoCoordinate, IntentFamilyId, KernelPort, ObservationArtifact,
        ObservationAt, ObservationBasisPosture, ObservationFrame, ObservationPayload,
        ObservationProjection, ObserveOpticRequest, OpticActorId, OpticApertureShape,
        OpticCapability, OpticCapabilityId, OpticCause, OpticFocus, OpticIntentPayload,
        OpticReadBudget, ProjectionVersion, ReadingBudgetPosture, ReadingEnvelope,
        ReadingObserverBasis, ReadingObserverPlan, ReadingResidualPosture, ReadingRightsPosture,
        ReadingWitnessRef, RegistryInfo, ResolvedObservationCoordinate, RunCompletion, OkEnvelope,
        SchedulerState, SchedulerStatus, WorkState, WorldlineId, WorldlineTick, ABI_VERSION,
    };
    use echo_wasm_abi::{decode_cbor, encode_cbor, unpack_intent_v1};
    use echo_wasm_abi::codec::decode_from_bytes;

    #[derive(Default)]
    struct ToyKernel {
        accepted_intent_count: usize,
    }

    fn idle_status() -> SchedulerStatus {
        SchedulerStatus {
            state: SchedulerState::Inactive,
            active_mode: None,
            work_state: WorkState::Quiescent,
            run_id: None,
            latest_cycle_global_tick: None,
            latest_commit_global_tick: None,
            last_quiescent_global_tick: None,
            last_run_completion: Some(RunCompletion::Quiesced),
        }
    }

    impl KernelPort for ToyKernel {
        fn dispatch_intent(
            &mut self,
            intent_bytes: &[u8],
        ) -> Result<DispatchResponse, AbiError> {
            let (op_id, vars) = unpack_intent_v1(intent_bytes).map_err(|error| AbiError {
                code: 1,
                message: error.to_string(),
            })?;
            assert_eq!(op_id, OP_INCREMENT);
            let decoded: IncrementVars = decode_from_bytes(vars).map_err(|error| AbiError {
                code: 2,
                message: error.to_string(),
            })?;
            assert_eq!(decoded.input.amount, 42);
            self.accepted_intent_count += 1;
            Ok(DispatchResponse {
                accepted: true,
                intent_id: vec![7; 32],
                submission_id: Some(vec![17; 32]),
                submission_generation: Some(1),
                scheduler_status: idle_status(),
            })
        }

        fn observe(
            &self,
            request: echo_wasm_abi::kernel_port::ObservationRequest,
        ) -> Result<ObservationArtifact, AbiError> {
            assert_eq!(request.frame, ObservationFrame::QueryView);
            let ObservationProjection::Query {
                query_id,
                vars_bytes,
            } = &request.projection
            else {
                panic!("expected query projection");
            };
            assert_eq!(*query_id, OP_COUNTER_VALUE);
            let _decoded: CounterValueVars =
                decode_from_bytes(vars_bytes).map_err(|error| AbiError {
                    code: 3,
                    message: error.to_string(),
                })?;

            let worldline_id = request.coordinate.worldline_id;
            let state_root = vec![0; 32];
            let commit_hash = vec![1; 32];
            Ok(ObservationArtifact {
                resolved: ResolvedObservationCoordinate {
                    observation_version: 1,
                    worldline_id,
                    requested_at: ObservationAt::Frontier,
                    resolved_worldline_tick: WorldlineTick::ZERO,
                    commit_global_tick: None,
                    observed_after_global_tick: None,
                    state_root: state_root.clone(),
                    commit_hash: commit_hash.clone(),
                },
                reading: ReadingEnvelope {
                    observer_plan: ReadingObserverPlan::Builtin {
                        plan: BuiltinObserverPlan::QueryBytes,
                    },
                    observer_instance: None,
                    observer_basis: ReadingObserverBasis::QueryView,
                    contract: None,
                    query_identity: None,
                    witness_refs: vec![ReadingWitnessRef::EmptyFrontier {
                        worldline_id,
                        state_root,
                        commit_hash,
                    }],
                    parent_basis_posture: ObservationBasisPosture::Worldline,
                    budget_posture: ReadingBudgetPosture::UnboundedOneShot,
                    rights_posture: ReadingRightsPosture::KernelPublic,
                    residual_posture: ReadingResidualPosture::Complete,
                    retained_evidence: Vec::new(),
                },
                frame: request.frame,
                projection: request.projection,
                artifact_hash: vec![2; 32],
                payload: ObservationPayload::QueryBytes {
                    data: b"counter=42".to_vec(),
                },
            })
        }

        fn registry_info(&self) -> RegistryInfo {
            RegistryInfo {
                codec_id: Some(CODEC_ID.to_string()),
                registry_version: Some(REGISTRY_VERSION.to_string()),
                schema_sha256_hex: Some(SCHEMA_SHA256.to_string()),
                abi_version: ABI_VERSION,
            }
        }

        fn scheduler_status(&self) -> Result<SchedulerStatus, AbiError> {
            Ok(idle_status())
        }
    }

    #[test]
    fn generated_contract_dispatches_and_observes_through_kernel_port() {
        let registry_info = REGISTRY.info();
        assert_eq!(registry_info.codec_id, CODEC_ID);
        assert_eq!(registry_info.registry_version, REGISTRY_VERSION);
        assert_eq!(registry_info.schema_sha256_hex, SCHEMA_SHA256);
        assert_eq!(REGISTRY.op_by_id(OP_INCREMENT).unwrap().kind, OpKind::Mutation);
        assert!(
            REGISTRY
                .op_by_id(OP_INCREMENT)
                .unwrap()
                .directives_json
                .contains("\"wes_footprint\"")
        );
        let increment_certificate = REGISTRY
            .op_by_id(OP_INCREMENT)
            .unwrap()
            .footprint_certificate
            .expect("increment operation must carry a footprint certificate");
        assert_eq!(increment_certificate.op_id, OP_INCREMENT);
        assert_eq!(increment_certificate.op_name, "increment");
        assert_eq!(increment_certificate.schema_sha256_hex, SCHEMA_SHA256);
        assert_eq!(
            increment_certificate.certificate_hash_hex,
            OP_INCREMENT_FOOTPRINT_CERTIFICATE_HASH
        );
        assert!(REGISTRY
            .op_by_id(OP_INCREMENT)
            .unwrap()
            .footprint_certificate_matches(SCHEMA_SHA256, OP_INCREMENT_FOOTPRINT_CERTIFICATE_HASH));
        assert!(!REGISTRY
            .op_by_id(OP_INCREMENT)
            .unwrap()
            .footprint_certificate_matches(SCHEMA_SHA256, "wrong-hash"));
        assert_eq!(increment_certificate.reads, &["CounterValue"]);
        assert_eq!(increment_certificate.writes, &["CounterValue"]);
        let expected_certificates = [ExpectedFootprintCertificate {
            op_id: OP_INCREMENT,
            certificate_hash_hex: OP_INCREMENT_FOOTPRINT_CERTIFICATE_HASH,
            artifact_hash_hex: Some(OP_INCREMENT_FOOTPRINT_ARTIFACT_HASH),
        }];
        let artifact_policy = ContractArtifactVerificationPolicy {
            echo_abi_version: ECHO_CONTRACT_ABI_VERSION,
            codec_id: CODEC_ID,
            registry_version: REGISTRY_VERSION,
            schema_sha256_hex: SCHEMA_SHA256,
            wesley_generator_version: WESLEY_GENERATOR_VERSION,
            helper_api_version: CONTRACT_HOST_HELPER_API_VERSION,
            footprint_certificates: &expected_certificates,
            require_mutation_footprint_certificates: true,
        };
        let verified_artifact = verify_contract_artifact(&REGISTRY, &artifact_policy)
            .expect("generated contract artifact should verify");
        assert_eq!(
            verified_artifact.posture,
            ContractArtifactTrustPosture::CompileTimeCertified
        );
        assert_eq!(REGISTRY.op_by_id(OP_COUNTER_VALUE).unwrap().kind, OpKind::Query);
        assert_eq!(
            REGISTRY
                .op_by_id(OP_COUNTER_VALUE)
                .unwrap()
                .footprint_certificate,
            None
        );

        let intent = pack_increment_intent(&IncrementVars {
            input: IncrementInput { amount: 42 },
        })
        .unwrap();
        let (op_id, vars) = unpack_intent_v1(&intent).unwrap();
        assert_eq!(op_id, OP_INCREMENT);
        let decoded: IncrementVars = decode_from_bytes(vars).unwrap();
        assert_eq!(decoded.input.amount, 42);

        let mut kernel = ToyKernel::default();
        let response = KernelPort::dispatch_intent(&mut kernel, &intent).unwrap();
        assert!(response.accepted);
        assert_eq!(kernel.accepted_intent_count, 1);

        let host_registry = KernelPort::registry_info(&kernel);
        assert_eq!(host_registry.codec_id.as_deref(), Some(CODEC_ID));
        assert_eq!(
            host_registry.registry_version.as_deref(),
            Some(REGISTRY_VERSION.to_string().as_str())
        );
        assert_eq!(host_registry.schema_sha256_hex.as_deref(), Some(SCHEMA_SHA256));

        let worldline_id = WorldlineId::from_bytes([9; 32]);
        let query_vars = CounterValueVars {};
        let encoded_query_vars = encode_counter_value_vars(&query_vars).unwrap();
        let request = counter_value_observation_request(worldline_id, &query_vars).unwrap();
        let raw_request =
            counter_value_observation_request_raw_vars(worldline_id, &encoded_query_vars);
        assert_eq!(request, raw_request);
        let artifact = KernelPort::observe(&kernel, request).unwrap();
        assert_eq!(artifact.frame, ObservationFrame::QueryView);
        assert_eq!(
            artifact.payload,
            ObservationPayload::QueryBytes {
                data: b"counter=42".to_vec()
            }
        );

        let optic_id = echo_wasm_abi::kernel_port::OpticId::from_bytes([10; 32]);
        let capability_id = OpticCapabilityId::from_bytes([11; 32]);
        let actor = OpticActorId::from_bytes([12; 32]);
        let intent_family = IntentFamilyId::from_bytes([13; 32]);
        let focus = OpticFocus::Worldline { worldline_id };
        let coordinate = EchoCoordinate::Worldline {
            worldline_id,
            at: CoordinateAt::Frontier,
        };
        let budget = OpticReadBudget {
            max_bytes: Some(4096),
            max_nodes: Some(64),
            max_ticks: Some(8),
            max_attachments: Some(0),
        };
        let optic_read = counter_value_observe_optic_request(
            optic_id,
            focus.clone(),
            coordinate.clone(),
            capability_id,
            ProjectionVersion(1),
            None,
            budget,
            &query_vars,
        )
        .unwrap();
        let raw_optic_read = counter_value_observe_optic_request_raw_vars(
            optic_id,
            focus.clone(),
            coordinate.clone(),
            capability_id,
            ProjectionVersion(1),
            None,
            budget,
            &encoded_query_vars,
        );
        assert_eq!(optic_read, raw_optic_read);
        let mut expected_vars_hasher = blake3::Hasher::new();
        expected_vars_hasher.update(b"echo-wesley-query-vars/v1\0");
        expected_vars_hasher.update(&encoded_query_vars);
        let expected_vars_digest = expected_vars_hasher.finalize().as_bytes().to_vec();
        let decoded_read: ObserveOpticRequest =
            decode_cbor(&encode_cbor(&optic_read).unwrap()).unwrap();
        assert_eq!(decoded_read, optic_read);
        assert!(matches!(
            optic_read.aperture.shape,
            OpticApertureShape::QueryBytes { query_id, ref vars_digest }
                if query_id == OP_COUNTER_VALUE
                    && vars_digest == &expected_vars_digest
        ));

        let capability = OpticCapability {
            capability_id,
            actor,
            issuer_ref: None,
            policy_hash: vec![14; 32],
            allowed_focus: focus.clone(),
            projection_version: ProjectionVersion(1),
            reducer_version: None,
            allowed_intent_family: intent_family,
            max_budget: budget,
        };
        let cause = OpticCause {
            actor,
            cause_hash: vec![15; 32],
            label: Some("generated optic dispatch".into()),
        };
        let dispatch = increment_dispatch_optic_intent_request(
            optic_id,
            coordinate.clone(),
            intent_family,
            focus,
            cause,
            capability,
            AdmissionLawId::from_bytes([16; 32]),
            &IncrementVars {
                input: IncrementInput { amount: 42 },
            },
        )
        .unwrap();
        let decoded_dispatch: DispatchOpticIntentRequest =
            decode_cbor(&encode_cbor(&dispatch).unwrap()).unwrap();
        assert_eq!(decoded_dispatch, dispatch);
        assert_eq!(dispatch.base_coordinate, coordinate);
        let OpticIntentPayload::EintV1 { bytes } = &dispatch.payload;
        let (op_id, vars_bytes) = unpack_intent_v1(bytes).unwrap();
        assert_eq!(op_id, OP_INCREMENT);
        let decoded: IncrementVars = decode_from_bytes(vars_bytes).unwrap();
        assert_eq!(decoded.input.amount, 42);
    }

    #[test]
    fn generated_contract_runs_through_installed_warp_wasm_kernel() {
        let kernel = ToyKernel::default();
        warp_wasm::install_kernel(Box::new(kernel));

        let registry_envelope: OkEnvelope<RegistryInfo> =
            decode_cbor(&warp_wasm::get_registry_info_cbor()).unwrap();
        assert_eq!(registry_envelope.data.codec_id.as_deref(), Some(CODEC_ID));
        assert_eq!(
            registry_envelope.data.registry_version.as_deref(),
            Some(REGISTRY_VERSION.to_string().as_str())
        );
        assert_eq!(
            registry_envelope.data.schema_sha256_hex.as_deref(),
            Some(SCHEMA_SHA256)
        );

        let intent = pack_increment_intent(&IncrementVars {
            input: IncrementInput { amount: 42 },
        })
        .unwrap();
        let dispatch_envelope: OkEnvelope<DispatchResponse> =
            decode_cbor(&warp_wasm::dispatch_intent_cbor(&intent)).unwrap();
        assert!(dispatch_envelope.data.accepted);
        assert_eq!(dispatch_envelope.data.intent_id, vec![7; 32]);

        let worldline_id = WorldlineId::from_bytes([9; 32]);
        let request = counter_value_observation_request(worldline_id, &CounterValueVars {})
            .unwrap();
        let request_bytes = encode_cbor(&request).unwrap();
        let observe_envelope: OkEnvelope<ObservationArtifact> =
            decode_cbor(&warp_wasm::observe_cbor(&request_bytes)).unwrap();
        assert_eq!(observe_envelope.data.frame, ObservationFrame::QueryView);
        assert_eq!(
            observe_envelope.data.payload,
            ObservationPayload::QueryBytes {
                data: b"counter=42".to_vec()
            }
        );
    }
}
"#,
    )
    .expect("failed to write smoke lib.rs");

    crate_dir
}

fn write_contract_host_smoke_crate(generated: &str) -> PathBuf {
    let workspace = workspace_root();
    let crate_dir = workspace
        .join("target")
        .join("echo-wesley-gen-contract-host-smoke")
        .join(std::process::id().to_string());
    if crate_dir.exists() {
        fs::remove_dir_all(&crate_dir).expect("failed to remove old contract-host smoke crate");
    }
    fs::create_dir_all(crate_dir.join("src")).expect("failed to create contract-host smoke crate");

    let registry_path = workspace.join("crates/echo-registry-api");
    let wasm_abi_path = workspace.join("crates/echo-wasm-abi");
    let warp_core_path = workspace.join("crates/warp-core");
    fs::write(
        crate_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "echo-wesley-gen-contract-host-smoke"
version = "0.0.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
echo-registry-api = {{ path = "{}" }}
echo-wasm-abi = {{ path = "{}" }}
warp-core = {{ path = "{}", features = ["native_rule_bootstrap"] }}
bytes = "1"
serde = {{ version = "1.0", features = ["derive"] }}
"#,
            registry_path.display(),
            wasm_abi_path.display(),
            warp_core_path.display()
        ),
    )
    .expect("failed to write contract-host smoke Cargo.toml");
    fs::write(crate_dir.join("src/generated.rs"), generated)
        .expect("failed to write generated module");
    fs::write(
        crate_dir.join("src/lib.rs"),
        r#"
mod generated;

#[cfg(test)]
mod tests {
    use super::generated::{
        __echo_wesley_generated::{
            counter_value_observer_plan, counter_value_observer_vars, counter_value_query_observer,
            increment_contract_rule, increment_contract_runtime_ingress_footprint,
            increment_contract_vars, CounterValueVars, IncrementVars,
        },
        encode_counter_value_vars, pack_increment_intent, IncrementInput, OP_COUNTER_VALUE,
    };
    use warp_core::{
        make_edge_id, make_head_id, make_intent_kind, make_node_id, make_type_id, AttachmentKey,
        AttachmentValue, AtomPayload, ContractQueryObserverContext, ContractQueryObserverError,
        ContractQueryObserverResult, EdgeRecord, EngineBuilder, ExecutionGraphView, GraphStore,
        GraphView, InboxPolicy, IngressEnvelope, IngressTarget, NodeId, NodeKey, NodeRecord,
        ObservationAt, ObservationCoordinate, ObservationFrame, ObservationPayload,
        ObservationProjection, ObservationService, PlaybackMode, ProvenanceService,
        ReadingObserverBasis, ReadingObserverPlan, ReadingResidualPosture, SchedulerCoordinator,
        TickDelta, WarpOp, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead,
        WriterHeadKey,
    };

    const RESULT_BYTES: &[u8] = b"value=42";
    const RESULT_TYPE: &str = "test/generated-contract-host/result";

    fn result_node_id() -> NodeId {
        make_node_id("generated-contract-host/result")
    }

    fn result_edge_id() -> warp_core::EdgeId {
        make_edge_id("generated-contract-host/result-edge")
    }

    fn increment_executor(
        view: &mut ExecutionGraphView<'_, '_>,
        scope: &NodeId,
        delta: &mut TickDelta,
    ) {
        let Some(vars) = increment_contract_vars(view, scope) else {
            return;
        };
        if vars.input.amount != 42 {
            return;
        }

        let warp_id = view.warp_id();
        let result = result_node_id();
        delta.push(WarpOp::UpsertNode {
            node: NodeKey {
                warp_id,
                local_id: result,
            },
            record: NodeRecord {
                ty: make_type_id(RESULT_TYPE),
            },
        });
        delta.push(WarpOp::UpsertEdge {
            warp_id,
            record: EdgeRecord {
                id: result_edge_id(),
                from: *scope,
                to: result,
                ty: make_type_id("test/generated-contract-host/result-edge"),
            },
        });
        delta.push(WarpOp::SetAttachment {
            key: AttachmentKey::node_alpha(NodeKey {
                warp_id,
                local_id: result,
            }),
            value: Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id(RESULT_TYPE),
                bytes::Bytes::copy_from_slice(RESULT_BYTES),
            ))),
        });
    }

    fn increment_footprint(view: GraphView<'_>, scope: &NodeId) -> warp_core::Footprint {
        let mut footprint = increment_contract_runtime_ingress_footprint(view, scope);
        let warp_id = view.warp_id();
        let result = result_node_id();
        footprint.n_write.insert_with_warp(warp_id, *scope);
        footprint.n_write.insert_with_warp(warp_id, result);
        footprint.e_write.insert_with_warp(warp_id, result_edge_id());
        footprint.a_write.insert(AttachmentKey::node_alpha(NodeKey {
            warp_id,
            local_id: result,
        }));
        footprint
    }

    fn runtime_store(runtime: &WorldlineRuntime, worldline_id: WorldlineId) -> &GraphStore {
        let frontier = runtime.worldlines().get(&worldline_id).unwrap();
        frontier
            .state()
            .warp_state()
            .store(&frontier.state().root().warp_id)
            .unwrap()
    }

    fn counter_value_observe(
        context: &ContractQueryObserverContext<'_>,
        vars: CounterValueVars,
    ) -> Result<ContractQueryObserverResult, ContractQueryObserverError> {
        assert_eq!(context.query_id, OP_COUNTER_VALUE);
        assert_eq!(counter_value_observer_vars(context).unwrap(), vars);
        Ok(ContractQueryObserverResult::complete(b"value=42".to_vec()))
    }

    fn runtime_with_worldline() -> (WorldlineRuntime, ProvenanceService, WorldlineId) {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = WorldlineId::from_bytes([1; 32]);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let mut provenance = ProvenanceService::new();
        provenance
            .register_worldline(
                worldline_id,
                runtime.worldlines().get(&worldline_id).unwrap().state(),
            )
            .unwrap();
        (runtime, provenance, worldline_id)
    }

    fn query_request(
        worldline_id: WorldlineId,
        vars_bytes: Vec<u8>,
    ) -> warp_core::ObservationRequest {
        warp_core::ObservationRequest::builtin_one_shot(
            ObservationCoordinate {
                worldline_id,
                at: ObservationAt::Frontier,
            },
            ObservationFrame::QueryView,
            ObservationProjection::Query {
                query_id: OP_COUNTER_VALUE,
                vars_bytes,
            },
        )
        .unwrap()
    }

    #[test]
    fn generated_query_observer_installs_and_returns_query_bytes() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = EngineBuilder::new(store, root).workers(1).build();
        engine
            .register_contract_query_observer(counter_value_query_observer(counter_value_observe))
            .unwrap();
        let (runtime, provenance, worldline_id) = runtime_with_worldline();
        let vars = CounterValueVars {};
        let request = query_request(worldline_id, encode_counter_value_vars(&vars).unwrap());

        let artifact =
            ObservationService::observe(&runtime, &provenance, &engine, request).unwrap();

        assert_eq!(artifact.frame, ObservationFrame::QueryView);
        assert!(matches!(
            artifact.projection,
            ObservationProjection::Query { query_id: OP_COUNTER_VALUE, .. }
        ));
        assert_eq!(
            artifact.payload,
            ObservationPayload::QueryBytes(b"value=42".to_vec())
        );
        assert_eq!(
            artifact.reading.observer_basis,
            ReadingObserverBasis::QueryView
        );
        assert_eq!(
            artifact.reading.residual_posture,
            ReadingResidualPosture::Complete
        );
        assert_eq!(
            artifact.reading.observer_plan,
            ReadingObserverPlan::Authored {
                plan: Box::new(counter_value_observer_plan())
            }
        );
    }

    #[test]
    fn generated_query_observer_decode_failure_returns_typed_error() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = EngineBuilder::new(store, root).workers(1).build();
        engine
            .register_contract_query_observer(counter_value_query_observer(counter_value_observe))
            .unwrap();
        let (runtime, provenance, worldline_id) = runtime_with_worldline();
        let request = query_request(worldline_id, b"not cbor".to_vec());

        let err = ObservationService::observe(&runtime, &provenance, &engine, request)
            .expect_err("invalid query vars must fail as observer error");

        assert!(matches!(
            err,
            warp_core::ObservationError::ContractQueryObserverFailed {
                query_id: OP_COUNTER_VALUE,
                source: ContractQueryObserverError::InvalidVars { .. },
            }
        ));
    }

    #[test]
    fn generated_contract_host_rule_runs_during_scheduler_tick() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = EngineBuilder::new(store, root).workers(1).build();
        engine
            .register_rule(increment_contract_rule(
                increment_executor,
                increment_footprint,
            ))
            .unwrap();

        let mut runtime = WorldlineRuntime::new();
        let worldline_id = WorldlineId::from_bytes([1; 32]);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        runtime
            .register_writer_head(WriterHead::with_routing(
                WriterHeadKey {
                    worldline_id,
                    head_id: make_head_id("default"),
                },
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .unwrap();

        let intent = pack_increment_intent(&IncrementVars {
            input: IncrementInput { amount: 42 },
        })
        .unwrap();
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("echo.intent/eint-v1"),
                intent,
            ))
            .unwrap();
        assert!(runtime_store(&runtime, worldline_id)
            .node(&result_node_id())
            .is_none());

        let mut provenance = ProvenanceService::new();
        provenance
            .register_worldline(
                worldline_id,
                runtime.worldlines().get(&worldline_id).unwrap().state(),
            )
            .unwrap();
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(records.len(), 1);

        let store = runtime_store(&runtime, worldline_id);
        assert_eq!(
            store.node(&result_node_id()).map(|node| node.ty),
            Some(make_type_id(RESULT_TYPE))
        );
        assert!(matches!(
            store.node_attachment(&result_node_id()),
            Some(AttachmentValue::Atom(payload))
                if payload.type_id == make_type_id(RESULT_TYPE)
                    && payload.bytes.as_ref() == RESULT_BYTES
        ));
    }
}
"#,
    )
    .expect("failed to write contract-host smoke lib.rs");

    crate_dir
}

fn write_basic_generated_crate(generated: &str, label: &str, no_std: bool) -> PathBuf {
    let workspace = workspace_root();
    let crate_dir = workspace
        .join("target")
        .join("echo-wesley-gen-basic-smoke")
        .join(std::process::id().to_string())
        .join(label);
    if crate_dir.exists() {
        fs::remove_dir_all(&crate_dir).expect("failed to remove old generated crate");
    }
    fs::create_dir_all(crate_dir.join("src")).expect("failed to create generated crate");

    let registry_path = workspace.join("crates/echo-registry-api");
    let wasm_abi_path = workspace.join("crates/echo-wasm-abi");
    let registry_dependency = if no_std {
        format!(
            r#"echo-registry-api = {{ path = "{}", default-features = false }}"#,
            registry_path.display()
        )
    } else {
        format!(
            r#"echo-registry-api = {{ path = "{}" }}"#,
            registry_path.display()
        )
    };
    let wasm_abi_dependency = if no_std {
        format!(
            r#"echo-wasm-abi = {{ path = "{}", default-features = false, features = ["alloc"] }}"#,
            wasm_abi_path.display()
        )
    } else {
        format!(
            r#"echo-wasm-abi = {{ path = "{}" }}"#,
            wasm_abi_path.display()
        )
    };
    let serde_dependency = if no_std {
        r#"serde = { version = "1.0", default-features = false, features = ["derive", "alloc"] }"#
    } else {
        r#"serde = { version = "1.0", features = ["derive"] }"#
    };
    fs::write(
        crate_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "echo-wesley-gen-basic-smoke-{label}"
version = "0.0.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
{registry_dependency}
{wasm_abi_dependency}
{serde_dependency}
"#,
        ),
    )
    .expect("failed to write generated Cargo.toml");
    fs::write(crate_dir.join("src/generated.rs"), generated)
        .expect("failed to write generated module");
    let lib = if no_std {
        r"#![no_std]
extern crate alloc;

mod generated;
"
    } else {
        "mod generated;\n"
    };
    fs::write(crate_dir.join("src/lib.rs"), lib).expect("failed to write generated lib.rs");
    crate_dir
}

fn write_optic_binding_smoke_crate() -> PathBuf {
    let workspace = workspace_root();
    let crate_dir = workspace
        .join("target")
        .join("echo-wesley-gen-optic-binding-smoke")
        .join(std::process::id().to_string());
    if crate_dir.exists() {
        fs::remove_dir_all(&crate_dir).expect("failed to remove old optic smoke crate");
    }
    fs::create_dir_all(crate_dir.join("src")).expect("failed to create optic smoke crate");

    let wasm_abi_path = workspace.join("crates/echo-wasm-abi");
    fs::write(
        crate_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "echo-wesley-gen-optic-binding-smoke"
version = "0.0.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
echo-wasm-abi = {{ path = "{}" }}
serde = {{ version = "1.0", features = ["derive"] }}
"#,
            wasm_abi_path.display()
        ),
    )
    .expect("failed to write optic smoke Cargo.toml");

    fs::write(
        crate_dir.join("src/generated.rs"),
        r"
use echo_wasm_abi::kernel_port::{
    AdmissionLawId, AttachmentDescentPolicy, DispatchOpticIntentRequest, EchoCoordinate,
    IntentFamilyId, ObserveOpticRequest, OpticAperture, OpticApertureShape, OpticCapability,
    OpticCause, OpticFocus, OpticId, OpticIntentPayload, OpticReadBudget, ProjectionVersion,
    ReducerVersion,
};
use echo_wasm_abi::pack_intent_v1;

pub const OP_INCREMENT: u32 = 1001;
pub const OP_COUNTER_VALUE: u32 = 1002;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IncrementVars {
    pub amount: i32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CounterValueVars {}

#[derive(Debug)]
pub enum GeneratedOpticIntentError {
    EncodeVars(echo_wasm_abi::CanonError),
    PackEnvelope(echo_wasm_abi::EnvelopeError),
}

pub fn encode_increment_vars(vars: &IncrementVars) -> Result<Vec<u8>, echo_wasm_abi::CanonError> {
    echo_wasm_abi::encode_cbor(vars)
}

pub fn encode_counter_value_vars(
    vars: &CounterValueVars,
) -> Result<Vec<u8>, echo_wasm_abi::CanonError> {
    echo_wasm_abi::encode_cbor(vars)
}

fn generated_vars_digest(vars_bytes: &[u8]) -> Vec<u8> {
    let mut digest = vec![0u8; 32];
    for (index, byte) in vars_bytes.iter().enumerate() {
        digest[index % 32] ^= *byte;
    }
    digest
}

pub fn counter_value_observe_optic_request(
    optic_id: OpticId,
    focus: OpticFocus,
    coordinate: EchoCoordinate,
    capability: echo_wasm_abi::kernel_port::OpticCapabilityId,
    projection_version: ProjectionVersion,
    reducer_version: Option<ReducerVersion>,
    budget: OpticReadBudget,
    vars: &CounterValueVars,
) -> Result<ObserveOpticRequest, echo_wasm_abi::CanonError> {
    let vars_bytes = encode_counter_value_vars(vars)?;
    let vars_digest = generated_vars_digest(&vars_bytes);
    Ok(counter_value_observe_optic_request_raw_vars_digest(
        optic_id,
        focus,
        coordinate,
        capability,
        projection_version,
        reducer_version,
        budget,
        vars_digest,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn counter_value_observe_optic_request_raw_vars_digest(
    optic_id: OpticId,
    focus: OpticFocus,
    coordinate: EchoCoordinate,
    capability: echo_wasm_abi::kernel_port::OpticCapabilityId,
    projection_version: ProjectionVersion,
    reducer_version: Option<ReducerVersion>,
    budget: OpticReadBudget,
    vars_digest: Vec<u8>,
) -> ObserveOpticRequest {
    ObserveOpticRequest {
        optic_id,
        focus,
        coordinate,
        aperture: OpticAperture {
            shape: OpticApertureShape::QueryBytes {
                query_id: OP_COUNTER_VALUE,
                vars_digest,
            },
            budget,
            attachment_descent: AttachmentDescentPolicy::BoundaryOnly,
        },
        projection_version,
        reducer_version,
        capability,
    }
}

pub fn increment_dispatch_optic_intent_request(
    optic_id: OpticId,
    base_coordinate: EchoCoordinate,
    intent_family: IntentFamilyId,
    focus: OpticFocus,
    cause: OpticCause,
    capability: OpticCapability,
    admission_law: AdmissionLawId,
    vars: &IncrementVars,
) -> Result<DispatchOpticIntentRequest, GeneratedOpticIntentError> {
    let vars_bytes = encode_increment_vars(vars).map_err(GeneratedOpticIntentError::EncodeVars)?;
    let bytes =
        pack_intent_v1(OP_INCREMENT, &vars_bytes).map_err(GeneratedOpticIntentError::PackEnvelope)?;
    Ok(DispatchOpticIntentRequest {
        optic_id,
        base_coordinate,
        intent_family,
        focus,
        cause,
        capability,
        admission_law,
        payload: OpticIntentPayload::EintV1 { bytes },
    })
}
",
    )
    .expect("failed to write optic generated module");

    fs::write(
        crate_dir.join("src/lib.rs"),
        r#"
mod generated;

#[cfg(test)]
mod tests {
    use super::generated::{
        counter_value_observe_optic_request, encode_counter_value_vars,
        increment_dispatch_optic_intent_request, CounterValueVars, IncrementVars, OP_COUNTER_VALUE,
        OP_INCREMENT,
    };
    use echo_wasm_abi::kernel_port::{
        AdmissionLawId, CoordinateAt, DispatchOpticIntentRequest, EchoCoordinate, IntentFamilyId,
        ObserveOpticRequest, OpticActorId, OpticCapability, OpticCapabilityId, OpticCause,
        OpticFocus, OpticId, OpticIntentPayload, OpticReadBudget, OpticApertureShape,
        ProjectionVersion, WorldlineId,
    };
    use echo_wasm_abi::{decode_cbor, encode_cbor, unpack_intent_v1};

    #[test]
    fn generated_optic_helpers_build_abi_requests() {
        let worldline_id = WorldlineId::from_bytes([1; 32]);
        let optic_id = OpticId::from_bytes([2; 32]);
        let capability_id = OpticCapabilityId::from_bytes([3; 32]);
        let actor = OpticActorId::from_bytes([4; 32]);
        let intent_family = IntentFamilyId::from_bytes([5; 32]);
        let focus = OpticFocus::Worldline { worldline_id };
        let coordinate = EchoCoordinate::Worldline {
            worldline_id,
            at: CoordinateAt::Frontier,
        };
        let budget = OpticReadBudget {
            max_bytes: Some(4096),
            max_nodes: Some(64),
            max_ticks: Some(8),
            max_attachments: Some(0),
        };

        let query_vars = CounterValueVars {};
        let observe = counter_value_observe_optic_request(
            optic_id,
            focus.clone(),
            coordinate.clone(),
            capability_id,
            ProjectionVersion(1),
            None,
            budget,
            &query_vars,
        )
        .unwrap();
        let decoded: ObserveOpticRequest = decode_cbor(&encode_cbor(&observe).unwrap()).unwrap();
        assert_eq!(decoded, observe);
        assert_eq!(observe.optic_id, optic_id);
        assert!(matches!(
            observe.aperture.shape,
            OpticApertureShape::QueryBytes { query_id, ref vars_digest }
                if query_id == OP_COUNTER_VALUE
                    && vars_digest.len() == 32
                    && vars_digest != &encode_counter_value_vars(&query_vars).unwrap()
        ));

        let capability = OpticCapability {
            capability_id,
            actor,
            issuer_ref: None,
            policy_hash: vec![6; 32],
            allowed_focus: focus.clone(),
            projection_version: ProjectionVersion(1),
            reducer_version: None,
            allowed_intent_family: intent_family,
            max_budget: budget,
        };
        let cause = OpticCause {
            actor,
            cause_hash: vec![7; 32],
            label: Some("generated optic dispatch".into()),
        };
        let dispatch = increment_dispatch_optic_intent_request(
            optic_id,
            coordinate.clone(),
            intent_family,
            focus,
            cause,
            capability,
            AdmissionLawId::from_bytes([8; 32]),
            &IncrementVars { amount: 42 },
        )
        .unwrap();
        let decoded: DispatchOpticIntentRequest =
            decode_cbor(&encode_cbor(&dispatch).unwrap()).unwrap();
        assert_eq!(decoded, dispatch);
        assert_eq!(dispatch.base_coordinate, coordinate);
        let OpticIntentPayload::EintV1 { bytes } = &dispatch.payload;
        let (op_id, vars_bytes) = unpack_intent_v1(bytes).unwrap();
        assert_eq!(op_id, OP_INCREMENT);
        let vars: IncrementVars = decode_cbor(vars_bytes).unwrap();
        assert_eq!(vars.amount, 42);
    }
}
"#,
    )
    .expect("failed to write optic smoke lib.rs");

    crate_dir
}

fn assert_generated_crate_checks(crate_dir: &Path) {
    let output = Command::new("cargo")
        .env("CARGO_TARGET_DIR", shared_consumer_target_dir())
        .args(["check", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .output()
        .expect("failed to run generated crate check");

    assert!(
        output.status.success(),
        "generated crate check failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_reserved_echo_protocol_op_ids_fail_closed() {
    for op_id in [u32::MAX - 1, u32::MAX] {
        let ir = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [
            { "name": "RunStatus", "kind": "OBJECT", "fields": [
                { "name": "accepted", "type": "Boolean", "required": true }
            ] }
        ],
        "ops": [
            {
                "kind": "MUTATION",
                "name": "startScheduler",
                "op_id": __OP_ID__,
                "args": [],
                "result_type": "RunStatus"
            }
        ]
    }"#
        .replace("__OP_ID__", &op_id.to_string());

        let output = run_wesley_gen(&ir);
        assert!(
            !output.status.success(),
            "reserved Echo protocol op id {op_id} must fail closed"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("reserved Echo protocol op id"),
            "stderr did not explain reserved Echo protocol id {op_id}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn test_generated_optic_helper_shape_compiles_against_abi() {
    let crate_dir = write_optic_binding_smoke_crate();
    let output = Command::new("cargo")
        .env("CARGO_TARGET_DIR", shared_consumer_target_dir())
        .args(["test", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .output()
        .expect("failed to run optic generated smoke crate");

    assert!(
        output.status.success(),
        "optic generated smoke crate failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_generate_from_json() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 7,
        "types": [
            {
                "name": "AppState",
                "kind": "OBJECT",
                "fields": [
                    { "name": "theme", "type": "Theme", "required": true },
                    { "name": "tags", "type": "String", "required": false, "list": true }
                ]
            },
            {
                "name": "Theme",
                "kind": "ENUM",
                "values": ["LIGHT", "DARK"]
            },
            {
                "name": "Mutation",
                "kind": "OBJECT",
                "fields": [
                    { "name": "setTheme", "type": "AppState", "required": true }
                ]
            },
            {
                "name": "Query",
                "kind": "OBJECT",
                "fields": [
                    { "name": "appState", "type": "AppState", "required": true }
                ]
            }
        ],
        "ops": [
            { "kind": "MUTATION", "name": "setTheme", "op_id": 111, "args": [], "result_type": "AppState" },
            { "kind": "QUERY", "name": "appState", "op_id": 222, "args": [], "result_type": "AppState" }
        ]
    }"#;

    let output = run_wesley_gen(ir);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("pub struct AppState"));
    assert!(stdout.contains("pub enum Theme"));
    assert!(stdout.contains("pub theme: Theme"));
    assert!(stdout.contains("pub tags: Option<Vec<String>>"));
    assert!(stdout.contains("pub const SCHEMA_SHA256: &str = \"abc123\""));
    assert!(stdout.contains("pub const CODEC_ID: &str = \"le-binary-v1\""));
    assert!(stdout.contains("pub const REGISTRY_VERSION: u32 = 7"));
    assert!(stdout.contains("pub const OP_SET_THEME: u32 = 111"));
    assert!(stdout.contains("pub const OP_APP_STATE: u32 = 222"));
    assert!(stdout.contains("use echo_registry_api::{"));
    assert!(stdout.contains("pub const OPS: &[OpDef]"));
    assert!(stdout.contains("pub static REGISTRY: GeneratedRegistry"));
    assert!(stdout.contains("pub fn propose_set_theme_dispatch_optic_intent_request"));
    assert!(
        !stdout.contains("pub fn set_theme_dispatch_optic_intent_request"),
        "setter-like mutation names must be proposal builders, not set_* helpers"
    );
}

#[test]
fn test_ops_catalog_present() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "types": [],
        "ops": [
            { "kind": "MUTATION", "name": "setTheme", "op_id": 123, "args": [], "result_type": "AppState" },
            { "kind": "QUERY", "name": "appState", "op_id": 456, "args": [], "result_type": "AppState" }
        ]
    }"#;

    let output = run_wesley_gen(ir);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("pub const OP_SET_THEME: u32 = 123"));
    assert!(stdout.contains("pub const OP_APP_STATE: u32 = 456"));
    assert!(
        stdout.contains("pub const OPS: &[OpDef]"),
        "ops catalog not found in output"
    );
}

#[test]
fn test_toy_contract_generates_eint_and_observation_helpers() {
    let output = run_wesley_gen(TOY_COUNTER_IR);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("pub const OP_INCREMENT: u32 = 1001"));
    assert!(stdout.contains("pub const OP_COUNTER_VALUE: u32 = 1002"));
    assert!(stdout.contains("pub const GENERATED_RUST_ARTIFACT_HASH: &str"));
    assert!(stdout.contains("pub static REGISTRY: GeneratedRegistry"));
    assert!(stdout.contains("directives_json:"));
    assert!(stdout.contains("\\\"wes_footprint\\\""));
    assert!(stdout.contains("pub const OP_INCREMENT_FOOTPRINT_READS: &[&str]"));
    assert!(stdout.contains("pub const OP_INCREMENT_FOOTPRINT_WRITES: &[&str]"));
    assert!(stdout.contains("pub const OP_INCREMENT_FOOTPRINT_ARTIFACT_HASH: &str"));
    assert!(stdout.contains("pub const OP_INCREMENT_FOOTPRINT_CERTIFICATE_HASH: &str"));
    assert!(stdout.contains("pub const OP_INCREMENT_FOOTPRINT_CERTIFICATE: FootprintCertificate"));
    assert!(stdout.contains("footprint_certificate: Some(&OP_INCREMENT_FOOTPRINT_CERTIFICATE)"));
    assert!(stdout.contains("footprint_certificate: None"));

    for required in [
        "use echo_wasm_abi::pack_intent_v1;",
        "pub mod __echo_wesley_generated",
        "pub struct IncrementVars",
        "pub struct CounterValueVars",
        "pub fn encode_increment_vars",
        "pub fn encode_counter_value_vars",
        "pub fn pack_increment_intent",
        "pub fn pack_increment_intent_raw_vars",
        "pack_intent_v1(super::OP_INCREMENT",
        "pub fn counter_value_observation_request",
        "pub fn counter_value_observation_request_raw_vars",
        "pub fn counter_value_observe_optic_request",
        "pub fn counter_value_observe_optic_request_raw_vars",
        "pub fn increment_dispatch_optic_intent_request",
        "pub fn increment_dispatch_optic_intent_request_raw_vars",
        "DispatchOpticIntentRequest",
        "ObserveOpticRequest",
        "base_coordinate: EchoCoordinate",
    ] {
        assert!(
            stdout.contains(required),
            "generated toy contract output is missing first-consumer bridge: {required}"
        );
    }
    assert!(
        !stdout.contains("pub fn set_"),
        "generated optic helpers should not expose setter-style function names"
    );
}

#[test]
fn test_toy_contract_generated_contract_host_helpers_emit_query_observer_helpers() {
    let output = run_wesley_gen_with_args(TOY_COUNTER_IR, &["--contract-host"]);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    for required in [
        "pub const OP_COUNTER_VALUE_OBSERVER_PLAN_ID_LABEL",
        "pub const OP_COUNTER_VALUE_OBSERVER_ARTIFACT_HASH",
        "pub fn counter_value_observer_plan",
        "pub fn counter_value_observer_vars",
        "pub fn counter_value_query_observer",
        "ContractQueryObserverContext",
        "ContractQueryObserverError",
        "ContractQueryObserverResult",
    ] {
        assert!(
            stdout.contains(required),
            "generated contract-host output is missing query observer helper: {required}"
        );
    }
}

#[test]
fn test_footprint_artifact_hash_changes_when_generated_args_change() {
    let without_arg = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [
            { "name": "CounterValue", "kind": "OBJECT", "fields": [
                { "name": "value", "type": "Int", "required": true }
            ] }
        ],
        "ops": [
            {
                "kind": "MUTATION",
                "name": "increment",
                "op_id": 1001,
                "args": [],
                "result_type": "CounterValue",
                "directives": {
                    "wes_footprint": {
                        "reads": ["CounterValue"],
                        "writes": ["CounterValue"]
                    }
                }
            }
        ]
    }"#;
    let with_arg = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [
            { "name": "CounterValue", "kind": "OBJECT", "fields": [
                { "name": "value", "type": "Int", "required": true }
            ] },
            { "name": "IncrementInput", "kind": "INPUT_OBJECT", "fields": [
                { "name": "amount", "type": "Int", "required": true }
            ] }
        ],
        "ops": [
            {
                "kind": "MUTATION",
                "name": "increment",
                "op_id": 1001,
                "args": [
                    { "name": "input", "type": "IncrementInput", "required": true }
                ],
                "result_type": "CounterValue",
                "directives": {
                    "wes_footprint": {
                        "reads": ["CounterValue"],
                        "writes": ["CounterValue"]
                    }
                }
            }
        ]
    }"#;

    let without_output = run_wesley_gen(without_arg);
    assert!(
        without_output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&without_output.stderr)
    );
    let with_output = run_wesley_gen(with_arg);
    assert!(
        with_output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&with_output.stderr)
    );
    let without_stdout = String::from_utf8_lossy(&without_output.stdout);
    let with_stdout = String::from_utf8_lossy(&with_output.stdout);

    assert_ne!(
        generated_str_const(&without_stdout, "OP_INCREMENT_FOOTPRINT_ARTIFACT_HASH"),
        generated_str_const(&with_stdout, "OP_INCREMENT_FOOTPRINT_ARTIFACT_HASH"),
        "footprint artifact identity must change when generated operation args change"
    );
}

#[test]
fn test_query_only_contract_does_not_import_intent_packer() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [],
        "ops": [
            { "kind": "QUERY", "name": "counterValue", "op_id": 222, "args": [], "result_type": "Int" }
        ]
    }"#;

    let output = run_wesley_gen(ir);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("pub fn counter_value_observation_request"));
    assert!(stdout.contains("pub fn counter_value_observe_optic_request"));
    assert!(
        !stdout.contains("pack_intent_v1"),
        "query-only generated code should not import or use EINT packing"
    );
}

#[test]
fn test_operation_vars_type_collision_uses_helper_namespace() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [
            {
                "name": "IncrementVars",
                "kind": "OBJECT",
                "fields": [
                    { "name": "value", "type": "Int", "required": true }
                ]
            }
        ],
        "ops": [
            { "kind": "MUTATION", "name": "increment", "op_id": 111, "args": [], "result_type": "IncrementVars" }
        ]
    }"#;

    let output = run_wesley_gen(ir);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("pub struct IncrementVars"));
    assert!(stdout.contains("pub mod __echo_wesley_generated"));
    assert!(stdout.contains("pub use __echo_wesley_generated::"));
    assert_generated_crate_checks(&write_basic_generated_crate(
        stdout.as_ref(),
        "vars-collision",
        false,
    ));
}

#[test]
fn test_generated_intent_error_user_type_does_not_collide_with_helper_error() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [
            {
                "name": "GeneratedIntentError",
                "kind": "OBJECT",
                "fields": [
                    { "name": "message", "type": "String", "required": true }
                ]
            }
        ],
        "ops": [
            { "kind": "MUTATION", "name": "increment", "op_id": 111, "args": [], "result_type": "GeneratedIntentError" }
        ]
    }"#;

    let output = run_wesley_gen(ir);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("pub struct GeneratedIntentError"));
    assert!(stdout.contains("pub enum GeneratedIntentError"));
    assert!(stdout.contains("pub mod __echo_wesley_generated"));
    assert_generated_crate_checks(&write_basic_generated_crate(
        stdout.as_ref(),
        "intent-error-collision",
        false,
    ));
}

#[test]
fn test_query_mutation_operation_name_collision_fails_with_clear_diagnostic() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "schema_sha256": "abc123",
        "codec_id": "le-binary-v1",
        "registry_version": 1,
        "types": [],
        "ops": [
            { "kind": "MUTATION", "name": "value", "op_id": 111, "args": [], "result_type": "Int" },
            { "kind": "QUERY", "name": "value", "op_id": 222, "args": [], "result_type": "Int" }
        ]
    }"#;

    let output = run_wesley_gen(ir);
    assert!(
        !output.status.success(),
        "generator should reject duplicate generated operation item names"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("generated Rust item name collision"));
    assert!(stderr.contains("OP_VALUE"));
}

#[test]
fn test_toy_contract_generated_output_compiles_in_consumer_crate() {
    let output = run_wesley_gen(TOY_COUNTER_IR);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8_lossy(&output.stdout);
    let crate_dir = write_consumer_smoke_crate(&generated);
    let output = Command::new("cargo")
        .env("CARGO_TARGET_DIR", shared_consumer_target_dir())
        .args(["test", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .output()
        .expect("failed to run generated consumer smoke");

    assert!(
        output.status.success(),
        "generated consumer smoke failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_toy_contract_generated_contract_host_query_observer_compiles_in_consumer_crate() {
    let output = run_wesley_gen_with_args(TOY_COUNTER_IR, &["--contract-host"]);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8_lossy(&output.stdout);
    assert!(generated.contains("pub fn increment_contract_rule"));
    assert!(generated.contains("pub fn increment_contract_vars"));
    assert!(generated.contains("executor: RuleExecutor::observed(executor)"));
    assert!(generated.contains("pub fn increment_contract_runtime_ingress_footprint"));
    assert!(generated.contains("pub fn counter_value_query_observer"));
    assert!(generated.contains("pub fn counter_value_observer_vars"));
    let crate_dir = write_contract_host_smoke_crate(&generated);
    let output = Command::new("cargo")
        .env("CARGO_TARGET_DIR", shared_consumer_target_dir())
        .args(["test", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .output()
        .expect("failed to run generated contract-host smoke");

    assert!(
        output.status.success(),
        "generated contract-host smoke failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_toy_contract_no_std_generated_output_checks_in_consumer_crate() {
    let output = run_wesley_gen_with_args(TOY_COUNTER_IR, &["--no-std"]);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8_lossy(&output.stdout);
    assert!(generated.contains("extern crate alloc;"));
    assert!(generated.contains("pub mod __echo_wesley_generated"));
    assert!(generated.contains("use alloc::vec::Vec;"));
    assert!(generated.contains("pub fn counter_value_observe_optic_request"));
    assert!(generated.contains("pub fn increment_dispatch_optic_intent_request"));
    assert_generated_crate_checks(&write_basic_generated_crate(
        generated.as_ref(),
        "toy-no-std",
        true,
    ));
}

#[test]
fn test_no_std_id_list_field_compiles_in_consumer_crate() {
    // Regression: scalar_list_element_{encoder,decoder} used to treat ID as
    // String unconditionally, so under --no-std a [ID] field generated
    // v.as_str() on [u8; 32] (encode) and read_string into Vec<[u8; 32]>
    // (decode), neither of which compile. The list element helpers must
    // honor the same no_std ID -> [u8; 32] mapping as the scalar helpers.
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "types": [
            {
                "name": "TagBag",
                "kind": "INPUT_OBJECT",
                "fields": [
                    { "name": "tags", "type": "ID", "required": true, "list": true },
                    { "name": "optional_tags", "type": "ID", "required": false, "list": true }
                ]
            }
        ],
        "ops": []
    }"#;
    let output = run_wesley_gen_with_args(ir, &["--no-std"]);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8_lossy(&output.stdout);
    // The generated struct must declare list elements as [u8; 32], not String.
    assert!(
        generated.contains("pub tags: Vec<[u8; 32]>"),
        "expected Vec<[u8; 32]> for required [ID] under no_std, got:\n{generated}"
    );
    assert!(
        generated.contains("pub optional_tags: Option<Vec<[u8; 32]>>"),
        "expected Option<Vec<[u8; 32]>> for nullable [ID] under no_std, got:\n{generated}"
    );
    assert_generated_crate_checks(&write_basic_generated_crate(
        generated.as_ref(),
        "no-std-id-list",
        true,
    ));
}

#[test]
fn test_contract_host_generation_rejects_no_std() {
    let output = run_wesley_gen_with_args(TOY_COUNTER_IR, &["--no-std", "--contract-host"]);
    assert!(
        !output.status.success(),
        "contract-host generation should reject no_std output"
    );
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("--contract-host requires std and cannot be combined with --no-std"));
}

#[test]
fn test_generate_no_std_minicbor() {
    let ir = r#"{
        "ir_version": "echo-ir/v1",
        "types": [
            {
                "name": "Node",
                "kind": "OBJECT",
                "fields": [
                    { "name": "id", "type": "ID", "required": true },
                    { "name": "pos", "type": "Float", "required": true, "list": true }
                ]
            },
            {
                "name": "Status",
                "kind": "ENUM",
                "values": ["ACTIVE", "INACTIVE"]
            }
        ],
        "ops": []
    }"#;

    let output = run_wesley_gen_with_args(ir, &["--no-std", "--minicbor"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Verify no_std artifacts
    assert!(stdout.contains("extern crate alloc;"));
    assert!(stdout.contains("use alloc::string::String;"));
    assert!(stdout.contains("use alloc::vec::Vec;"));

    // Verify minicbor artifacts
    let compact = stdout.split_whitespace().collect::<String>();
    assert!(compact.contains(
        "#[derive(Debug,Clone,PartialEq,Serialize,Deserialize,minicbor::Encode,minicbor::Decode)]"
    ));
    assert!(stdout.contains("#[cbor(index_only)]"));
    assert!(stdout.contains("#[n(0u64)]"));
    assert!(stdout.contains("#[n(1u64)]"));

    // Verify ID -> [u8; 32] mapping for no_std
    assert!(stdout.contains("pub id: [u8; 32]"));
    assert!(stdout.contains("pub pos: Vec<f32>"));
}

#[test]
fn test_rejects_unknown_version() {
    let ir = r#"{
        "ir_version": "echo-ir/v2",
        "types": []
    }"#;

    let output = run_wesley_gen(ir);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unsupported ir_version"));
}

#[test]
fn test_rejects_missing_version() {
    let ir = r#"{
        "types": []
    }"#;

    let output = run_wesley_gen(ir);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Missing ir_version"));
}
