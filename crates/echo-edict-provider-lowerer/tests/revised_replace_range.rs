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

fn field<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn embedded(value: &V, key: &str) -> Vec<u8> {
    let V::Bytes(bytes) = field(value, key) else {
        panic!("bytes {key}")
    };
    bytes.clone()
}

/// The lowered package bytes and its program envelope.
fn lowered() -> (Vec<u8>, V) {
    let success = lower(revised_replace_range()).expect("lowered");
    let package = success.outputs[0].artifact.bytes.clone();
    let program = decode(&embedded(&decode(&package).expect("package"), "program"))
        .expect("program envelope");
    (package, program)
}

/// C020: the package carries a typing certificate beside `compiled_program`
/// that decodes against `echo.typing-certificate/v1`, and lowering is
/// deterministic.
#[test]
fn the_revised_replace_range_carries_a_typing_certificate() {
    let (package, program) = lowered();
    let certificate = decode(&embedded(&program, "typing_certificate")).expect("canonical");
    let V::Map(fields) = &certificate else {
        panic!("map")
    };
    let keys: Vec<&V> = fields.iter().map(|(key, _)| key).collect();
    for key in ["schema", "types", "names", "helpers", "bodies"] {
        assert!(keys.contains(&&V::Text(key.into())), "{key}");
    }
    assert_eq!(
        field(&certificate, "schema"),
        &V::Text("echo.typing-certificate/v1".into())
    );
    let V::Array(bodies) = field(&certificate, "bodies") else {
        panic!("bodies")
    };
    let V::Array(last) = bodies.last().expect("a body") else {
        panic!("body")
    };
    assert_eq!(last[0], V::Text("intent:replaceRange".into()));
    assert_eq!(lowered().0, package, "lowering twice gives identical bytes");
}

/// C020 T6: the certificate grows with the Core artifact, not with type
/// references times expanded type size. The bound is the Core's own size;
/// measured at this commit, the certificate is 100,471 bytes against a Core
/// artifact of 598,007.
#[test]
fn the_typing_certificate_is_linear_in_the_core_artifact() {
    let (_, program) = lowered();
    let certificate = embedded(&program, "typing_certificate");
    let core = fixture!("core");
    assert!(certificate.len() <= core.len());
}

/// The certificate's records, gathered over every body: each node's
/// `[type, proofs, ceiling]` and each body's carried `let` ceilings
/// (`[node, cap]`, without their witness).
struct Records {
    proofs: Vec<(i128, i128)>,
    nodes: Vec<Vec<V>>,
    ceilings: Vec<(i128, i128)>,
}

fn records(certificate: &V) -> Records {
    let pair = |value: &V| {
        let V::Array(pair) = value else {
            panic!("pair")
        };
        let (V::Integer(a), V::Integer(b)) = (&pair[0], &pair[1]) else {
            panic!("integers")
        };
        assert_eq!(pair.len(), 2, "a pair has two entries");
        (*a, *b)
    };
    let mut records = Records {
        proofs: Vec::new(),
        nodes: Vec::new(),
        ceilings: Vec::new(),
    };
    let V::Array(bodies) = field(certificate, "bodies") else {
        panic!("bodies")
    };
    for body in bodies {
        let V::Array(body) = body else { panic!("body") };
        assert_eq!(body.len(), 4, "[label, nodes, rounds, ceilings]");
        let V::Array(nodes) = &body[1] else {
            panic!("nodes")
        };
        for node in nodes {
            let V::Array(node) = node else { panic!("node") };
            assert_eq!(node.len(), 3, "[type, proofs, ceiling]");
            let V::Array(proofs) = &node[1] else {
                panic!("proofs")
            };
            records.proofs.extend(proofs.iter().map(pair));
            records.nodes.push(node.clone());
        }
        let V::Array(ceilings) = &body[3] else {
            panic!("ceilings")
        };
        records.ceilings.extend(ceilings.iter().map(|ceiling| {
            let V::Array(ceiling) = ceiling else {
                panic!("ceiling")
            };
            assert_eq!(ceiling.len(), 3, "[node, cap, witness]");
            pair(&V::Array(ceiling[..2].to_vec()))
        }));
    }
    records
}

/// Layout v1 closes the three proof gaps of the linear check (#1241): a
/// byte lookup, list or option operation names the signed path fact that
/// proves it (source 3) and each unsigned operand of `+`, `min` or `max`
/// carries its proven ceiling. The `let` ceilings are pinned in
/// `echo-edict-pure`'s `byte_count_tests`.
#[test]
fn the_certificate_records_path_facts_operand_ceilings_and_let_ceilings() {
    let (_, program) = lowered();
    let certificate = decode(&embedded(&program, "typing_certificate")).expect("canonical");
    let records = records(&certificate);
    assert!(
        records
            .proofs
            .iter()
            .all(|(source, _)| (0..=3).contains(source)),
        "sources are 0 to 3"
    );
    assert!(
        records.proofs.iter().any(|(source, _)| *source == 3),
        "a path fact discharges an obligation"
    );
    assert!(
        records
            .nodes
            .iter()
            .any(|node| matches!(&node[2], V::Array(ceiling) if ceiling.len() == 2)),
        "an addition operand carries its ceiling as [cap, witness]"
    );
    assert!(
        matches!(field(&certificate, "calls"), V::Array(_)),
        "the certificate carries the call-site table"
    );
    // Each carried `let` ceiling names a node of its body's range.
    let nodes = i128::try_from(records.nodes.len()).expect("count");
    assert!(records.ceilings.iter().all(|(node, _)| *node < nodes));
}
