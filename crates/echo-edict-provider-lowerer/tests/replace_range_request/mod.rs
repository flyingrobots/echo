// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowering requests for the revised ReplaceRange (flyingrobots/echo#1231)
//! and the effect-bound one (flyingrobots/echo#1277), shared by the tests that
//! lower them.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_provider_lowerer::{
    Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringOutputKind, LoweringOutputRequest,
    LoweringRequestV1, ProtocolVersionV1, ResourceRef, ResponseLimitsV1, SemanticInput,
    SemanticInputKind,
};

macro_rules! fixture {
    ($dir:literal, $name:literal) => {
        include_bytes!(concat!("../fixtures/", $dir, "/", $name, ".cbor")).to_vec()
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

macro_rules! replace_range_request {
    ($dir:literal) => {
        lowering_request!(
            $dir,
            "jedit.text.replace_range@2",
            "jedit.text.echo-adapter/v2",
            "jedit.text.exports/v2",
            "jedit.text@2",
            "jedit.text.replace_range@2.replaceRange",
            ("edict-source-closure", "edict.source-closure/v1")
        )
    };
}

/// A dumped lowering request (`index.tsv` names each coordinate): the
/// program, adapter, exports, lawpack and result-projection coordinates, and
/// the source input's kind and domain (a module closure, or one source file).
macro_rules! lowering_request {
    ($dir:literal, $program:literal, $adapter:literal, $exports:literal, $lawpack:literal, $projection:literal, ($source_kind:literal, $source_domain:literal)) => {{
        LoweringRequestV1 {
            protocol_version: ProtocolVersionV1 {
                major: 1,
                minor: 0,
                patch: 0,
            },
            core: bound($program, "edict.core.module/v1", fixture!($dir, "core")),
            target_profile: bound(
                "echo.dpo@2",
                "edict.target-profile/v1",
                fixture!($dir, "profile"),
            ),
            semantic_inputs: vec![
                input(
                    "01-lawpack-adapter",
                    auxiliary("lawpack-adapter"),
                    bound(
                        $adapter,
                        "edict.lawpack-adapter/v1",
                        fixture!($dir, "01-lawpack-adapter"),
                    ),
                ),
                input(
                    "02-lawpack-exports",
                    auxiliary("lawpack-exports"),
                    bound(
                        $exports,
                        "edict.lawpack-exports/v1",
                        fixture!($dir, "02-lawpack-exports"),
                    ),
                ),
                input(
                    "03-lawpack",
                    SemanticInputKind::Lawpack,
                    bound($lawpack, "edict.lawpack/v1", fixture!($dir, "03-lawpack")),
                ),
                input(
                    "04-source",
                    auxiliary($source_kind),
                    bound($program, $source_domain, fixture!($dir, "04-source")),
                ),
                input(
                    "05-target-configuration",
                    auxiliary("target-configuration"),
                    bound(
                        "echo.operation-lowering-configuration/v1",
                        "echo.operation-lowering-configuration/v1",
                        fixture!($dir, "05-target-configuration"),
                    ),
                ),
                input(
                    "06-target-ir",
                    auxiliary("target-ir"),
                    bound(
                        "echo.span-ir/v3",
                        "edict.target-ir.artifact/v1",
                        fixture!($dir, "06-target-ir"),
                    ),
                ),
                input(
                    "07-result-projection",
                    auxiliary("result-projection"),
                    bound(
                        $projection,
                        "edict.result-projection.artifact/v1",
                        fixture!($dir, "07-result-projection"),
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
    }};
}

/// The authored-effect allocation ceiling, `EFFECT_ALLOCATION_CEILING_V1`
/// (flyingrobots/echo#1123).
pub const ALLOCATION_CEILING: u64 = 256 * 1024 * 1024;

/// The request the public compiler sent for jedit `67a85dc4` (echo#1231),
/// with its configuration's `maxAllocatedBytes` raised from the 16 MiB it was
/// sent with to the allocation ceiling: the program's static allocation
/// bound is 266,671,600 bytes, and echo#1313 refuses a configuration below it.
#[allow(dead_code)]
pub fn revised_replace_range() -> LoweringRequestV1 {
    with_configured_allocation(
        replace_range_request!("replace-range-revised"),
        ALLOCATION_CEILING,
    )
}

/// The request the public compiler sent at Amblicit `11dcb097` for jedit
/// `cb32456`, whose Target IR intent carries `effectBound` and `effectKeys`
/// (echo#1277), exactly as sent: its configuration declares 16 MiB, below
/// its static allocation bound (echo#1313).
#[allow(dead_code)]
pub fn effect_bound_replace_range_as_sent() -> LoweringRequestV1 {
    replace_range_request!("replace-range-effect-bound")
}

/// The request the public compiler sent at Amblicit `a4e17b69`
/// (flyingrobots/amblicit#453) for `link` whose read arms build obstruction
/// payloads (flyingrobots/echo#1312).
#[allow(dead_code)]
pub fn link_arm_payload() -> LoweringRequestV1 {
    lowering_request!(
        "link-arm-payload",
        "consumer.links.program@1",
        "consumer.links.echo-adapter/v1",
        "consumer.links.exports/v1",
        "consumer.links@1",
        "consumer.links.program@1.link",
        ("edict-source", "edict.source/v1")
    )
}

/// [`effect_bound_replace_range_as_sent`] with its configuration at the
/// allocation ceiling.
#[allow(dead_code)]
pub fn effect_bound_replace_range() -> LoweringRequestV1 {
    with_configured_allocation(effect_bound_replace_range_as_sent(), ALLOCATION_CEILING)
}

/// Replaces `old` with `new` wherever it occurs, as bytes or as the hex
/// that source text pins; a source-closure unit whose source changed gets
/// its new source digest, and the digest change is queued in `more`.
fn replace(value: &mut V, old: &[u8], new: &[u8], more: &mut Vec<(Vec<u8>, Vec<u8>)>) -> bool {
    let (old_hex, new_hex) = (hex::encode(old), hex::encode(new));
    match value {
        V::Bytes(b) if b.as_slice() == old => {
            *b = new.to_vec();
            true
        }
        V::Text(t) if t.contains(&old_hex) => {
            *t = t.replace(&old_hex, &new_hex);
            true
        }
        V::Bytes(b) => match std::str::from_utf8(b) {
            Ok(t) if t.contains(&old_hex) => {
                *b = t.replace(&old_hex, &new_hex).into_bytes();
                true
            }
            _ => false,
        },
        V::Array(items) => items.iter_mut().fold(false, |changed, item| {
            replace(item, old, new, more) | changed
        }),
        V::Map(fields) => {
            let mut changed = false;
            let mut source_changed = false;
            for (key, item) in fields.iter_mut() {
                let hit = replace(item, old, new, more);
                changed |= hit;
                source_changed |= hit && key == &V::Text("source".to_owned());
            }
            if source_changed {
                let source = fields
                    .iter()
                    .find(|(key, _)| key == &V::Text("source".to_owned()))
                    .map(|(_, source)| source.clone())
                    .expect("source");
                let fresh = digest("edict.source/v1", &source).expect("source identity");
                if let Some((_, V::Array(pair))) = fields
                    .iter_mut()
                    .find(|(key, _)| key == &V::Text("digest".to_owned()))
                {
                    if let [_, V::Bytes(hash)] = pair.as_mut_slice() {
                        more.push((hash.clone(), fresh.to_vec()));
                        *hash = fresh.to_vec();
                    }
                }
            }
            changed
        }
        _ => false,
    }
}

fn rebind(artifact: &mut BoundArtifact, value: &V) {
    *artifact = bound(
        &artifact.reference.coordinate.clone(),
        &artifact.artifact.domain.clone(),
        encode(value).expect("canonical artifact"),
    );
}

/// An artifact is named by its domain identity or, owner-framed, by its
/// coordinate identity; both change together.
fn identities(artifact: &BoundArtifact) -> [Vec<u8>; 2] {
    let value = decode(&artifact.artifact.bytes).expect("artifact");
    let framed = digest(&artifact.reference.coordinate, &value).expect("owner-framed identity");
    [artifact.reference.digest.bytes.clone(), framed.to_vec()]
}

/// `request` with its target configuration's `maxAllocatedBytes` set to
/// `bytes`. Every artifact that names a changed artifact's identity is
/// rewritten to the new identity and rebound in turn, as the compiler would
/// have bound them (flyingrobots/echo#1313).
#[allow(dead_code)]
pub fn with_configured_allocation(mut request: LoweringRequestV1, bytes: u64) -> LoweringRequestV1 {
    let configuration = request
        .semantic_inputs
        .iter_mut()
        .find(|input| input.role == "05-target-configuration")
        .expect("target configuration");
    let mut value = decode(&configuration.artifact.artifact.bytes).expect("configuration");
    let V::Map(fields) = &mut value else {
        panic!("configuration is a map")
    };
    fields
        .iter_mut()
        .find(|(key, _)| key == &V::Text("maxAllocatedBytes".to_owned()))
        .expect("maxAllocatedBytes")
        .1 = V::Integer(i128::from(bytes));
    let before = identities(&configuration.artifact);
    rebind(&mut configuration.artifact, &value);
    let pending = before
        .into_iter()
        .zip(identities(&configuration.artifact))
        .collect();
    repin(&mut request, pending);
    request
}

/// `request` with `edit` applied to its Core and then to its Target IR, each
/// repinned as [`with_configured_allocation`] repins: every artifact that
/// names a changed identity is rewritten and rebound in turn
/// (flyingrobots/echo#1327).
#[allow(dead_code)]
pub fn with_edited_ir(mut request: LoweringRequestV1, edit: impl Fn(&mut V)) -> LoweringRequestV1 {
    let mut core = decode(&request.core.artifact.bytes).expect("Core");
    edit(&mut core);
    let before = identities(&request.core);
    rebind(&mut request.core, &core);
    let pending = before.into_iter().zip(identities(&request.core)).collect();
    repin(&mut request, pending);
    let target = request
        .semantic_inputs
        .iter_mut()
        .find(|input| input.role == "06-target-ir")
        .expect("Target IR");
    let mut value = decode(&target.artifact.artifact.bytes).expect("Target IR");
    edit(&mut value);
    let before = identities(&target.artifact);
    rebind(&mut target.artifact, &value);
    let pending = before
        .into_iter()
        .zip(identities(&target.artifact))
        .collect();
    repin(&mut request, pending);
    request
}

/// Rewrites each `(old, new)` identity wherever an artifact names it, and
/// rebinds that artifact, until no identity changes.
fn repin(request: &mut LoweringRequestV1, mut pending: Vec<(Vec<u8>, Vec<u8>)>) {
    while let Some((old, new)) = pending.pop() {
        let artifacts = std::iter::once(&mut request.core)
            .chain(std::iter::once(&mut request.target_profile))
            .chain(
                request
                    .semantic_inputs
                    .iter_mut()
                    .map(|input| &mut input.artifact),
            );
        for artifact in artifacts {
            let mut value = decode(&artifact.artifact.bytes).expect("artifact");
            let mut more = Vec::new();
            if replace(&mut value, &old, &new, &mut more) {
                let before = identities(artifact);
                rebind(artifact, &value);
                pending.extend(before.into_iter().zip(identities(artifact)));
                pending.extend(more);
            }
        }
    }
}
