// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The revised ReplaceRange lowers under the raised helper work budget
//! (flyingrobots/echo#1231).
//!
//! `fixtures/replace-range-revised` is the lowering request the public
//! compiler sent for jedit `67a85dc4` at Amblicit `b9e79c9c` with
//! flyingrobots/amblicit#416, retained by the native replay of
//! flyingrobots/echo#1124. Under the old budget of 65,536 the lowerer refused it
//! at `effect-program.helpers.function`; the whole package needs 645,516.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    CanonicalValueV1 as V,
};
use echo_edict_provider_lowerer::{
    lower, Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringOutputKind,
    LoweringOutputRequest, LoweringRequestV1, ProtocolVersionV1, ResourceRef, ResponseLimitsV1,
    SemanticInput, SemanticInputKind,
};
use warp_core::{
    echo_operation_package_id_v1, make_head_id, EchoOperationAdmissionError,
    EchoOperationAdmissionPolicy, EchoOperationBudgetV1, EffectPackageHost, EngineBuilder,
    GraphStore, InboxPolicy, NodeId, NodeRecord, PlaybackMode, TypeId, WarpId, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/replace-range-revised/", $name, ".cbor")).to_vec()
    };
}

/// Bind canonical bytes under their recomputed identity.
fn bound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> BoundArtifact {
    let value = decode(&bytes).expect("fixture artifact is canonical");
    let identity = digest(domain, &value).expect("artifact identity").to_vec();
    BoundArtifact {
        reference: ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: Digest {
                algorithm: DigestAlgorithm::Sha256,
                bytes: identity,
            },
        },
        artifact: Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

fn input(role: &str, kind: SemanticInputKind, artifact: BoundArtifact) -> SemanticInput {
    SemanticInput {
        role: role.to_owned(),
        kind,
        artifact,
    }
}

fn auxiliary(name: &str) -> SemanticInputKind {
    SemanticInputKind::Auxiliary(name.to_owned())
}

fn revised_replace_range() -> LoweringRequestV1 {
    LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: bound(
            "jedit.text.replace_range@2",
            "edict.core.module/v1",
            fixture!("core"),
        ),
        target_profile: bound("echo.dpo@2", "edict.target-profile/v1", fixture!("profile")),
        semantic_inputs: vec![
            input(
                "01-lawpack-adapter",
                auxiliary("lawpack-adapter"),
                bound(
                    "jedit.text.echo-adapter/v2",
                    "edict.lawpack-adapter/v1",
                    fixture!("01-lawpack-adapter"),
                ),
            ),
            input(
                "02-lawpack-exports",
                auxiliary("lawpack-exports"),
                bound(
                    "jedit.text.exports/v2",
                    "edict.lawpack-exports/v1",
                    fixture!("02-lawpack-exports"),
                ),
            ),
            input(
                "03-lawpack",
                SemanticInputKind::Lawpack,
                bound("jedit.text@2", "edict.lawpack/v1", fixture!("03-lawpack")),
            ),
            input(
                "04-source",
                auxiliary("edict-source-closure"),
                bound(
                    "jedit.text.replace_range@2",
                    "edict.source-closure/v1",
                    fixture!("04-source"),
                ),
            ),
            input(
                "05-target-configuration",
                auxiliary("target-configuration"),
                bound(
                    "echo.operation-lowering-configuration/v1",
                    "echo.operation-lowering-configuration/v1",
                    fixture!("05-target-configuration"),
                ),
            ),
            input(
                "06-target-ir",
                auxiliary("target-ir"),
                bound(
                    "echo.span-ir/v3",
                    "edict.target-ir.artifact/v1",
                    fixture!("06-target-ir"),
                ),
            ),
            input(
                "07-result-projection",
                auxiliary("result-projection"),
                bound(
                    "jedit.text.replace_range@2.replaceRange",
                    "edict.result-projection.artifact/v1",
                    fixture!("07-result-projection"),
                ),
            ),
        ],
        requested_outputs: vec![LoweringOutputRequest {
            role: "executable-operation-package.echo".to_owned(),
            kind: LoweringOutputKind::GeneratedArtifact,
            domain: "echo.operation-package/v1".to_owned(),
        }],
        limits: ResponseLimitsV1 {
            max_output_count: 1,
            max_total_response_bytes: 1024 * 1024,
            max_diagnostic_count: 8,
        },
    }
}

#[test]
fn the_revised_replace_range_lowers() {
    match lower(revised_replace_range()) {
        Ok(success) => assert_eq!(success.outputs.len(), 1),
        Err(refusal) => {
            let codes: Vec<&str> = refusal
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.as_str())
                .collect();
            panic!("the revised ReplaceRange is refused: {codes:?}");
        }
    }
}

/// The one package the lowerer produces for the retained request.
fn revised_package() -> Vec<u8> {
    let success = lower(revised_replace_range()).expect("the lowerer admits the request");
    let [output] = <[_; 1]>::try_from(success.outputs).expect("one output");
    output.artifact.bytes
}

fn host() -> EffectPackageHost {
    let warp = WarpId([0x71; 32]);
    let root = NodeId([0x72; 32]);
    let mut store = GraphStore::new(warp);
    store.insert_node(
        root,
        NodeRecord {
            ty: TypeId([0x73; 32]),
        },
    );
    let state = WorldlineState::from_root_store(store.clone(), root).expect("root state");
    let head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x74; 32]),
        head_id: make_head_id("revised-replace-range"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(head.worldline_id, state)
        .expect("worldline");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .expect("head");
    EffectPackageHost::new(runtime, EngineBuilder::new(store, root).build()).expect("host")
}

fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    fields
        .iter()
        .find_map(|(k, v)| (k == &V::Text(key.into())).then_some(v))
        .unwrap_or_else(|| panic!("field {key}"))
}

fn unsigned(value: &V) -> u64 {
    let V::Integer(n) = value else {
        panic!("integer")
    };
    u64::try_from(*n).expect("unsigned")
}

/// Admits `bytes` under the exact policy its own pins and ceiling name, so
/// only the package's contents can refuse it.
fn admit(bytes: &[u8]) -> Result<(), EchoOperationAdmissionError> {
    let package = decode(bytes).expect("canonical package");
    let V::Text(operation) = get(&package, "operation_coordinate") else {
        panic!("operation")
    };
    let V::Bytes(authority) = get(&package, "authority_profile_identity") else {
        panic!("authority")
    };
    let ceiling = get(&package, "budget_ceiling");
    let budget = EchoOperationBudgetV1::new(
        unsigned(get(ceiling, "steps")),
        unsigned(get(ceiling, "read_bytes")),
        unsigned(get(ceiling, "write_bytes")),
    );
    let policy = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        operation.clone(),
        authority.as_slice().try_into().expect("32-byte authority"),
        budget,
    );
    host()
        .admit_echo_operation_package(&policy, bytes.to_vec())
        .map(drop)
}

/// Echo's runtime admits the lowered package: typing its pure helpers once
/// needed 176,081 program nodes against a budget of 65,536 (echo#1237).
#[test]
fn the_runtime_admits_the_revised_replace_range() {
    assert_eq!(admit(&revised_package()), Ok(()));
}
