// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A public slot operation through the checked components and the Echo kernel.
//! The lawpack fixture is byte-exact from Ambyte d5f02438, fixtures/lang/collections-slot.

use super::*;
use amblicit_syntax::{
    author_lawpack,
    collections_artifact::{
        Basis, Limits, ResourceRef as WireRef, RootOccurrence, SupportKind, TypedValue,
    },
    collections_capability::CollectionsContractHeader,
    collections_lowering::{lower_slot_candidate, SlotCandidateBinding},
    decode_lawpack_adapter, decode_lawpack_bundle, prepare_lawpack_compilation,
    LawpackArtifactKind,
};
use echo_collections_slot::{
    judgment::{COLLECTIONS_SEMANTICS_DIGEST, ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID},
    SlotArtifact,
};
use warp_core::collections_slot::{
    binding::{slot_claim_type, SlotBinding},
    SlotClaim, SlotEffect, SlotFailure, SlotObservation, SlotOutcome, SlotRequest, SlotStore,
    SupportKey,
};

const SOURCE: &str = r#"
package consumer.inventory@1;
use lawpack ambyte.collections@1 digest "sha256:c73dd8eb5ce053453ed1b3ca9d32762450945819292f2acbd567e908c1a08816" as coll;
type Input = { anchor: Bytes<exact=32>, shelf: coll.Owner, key: Bytes<max=32>, payload: Bytes<max=256> };
intent stock(input: Input) returns coll.Done
  profile coll.slotOperation
  basis input.anchor
  budget <= coll.budget
{
  let slot: coll.Place = { owner: input.shelf, field: "items", key: input.key };
  let read: coll.Reading = coll.get(slot)
    else {
      ownerMissing(place) => coll.OwnerUnavailable,
      unavailable(place) => coll.Unavailable,
      incomplete(place) => coll.Incomplete,
    };
  let added: coll.Done = coll.add({ place: slot, seen: read.seen, value: input.payload })
    else {
      ownerMissing(place) => coll.OwnerUnavailable,
      alreadyPresent(place) => coll.AlreadyPresent,
    };
  let settled: coll.Done = coll.commit({})
    else {
      capacity(done) => coll.Capacity,
      ownerSurvival(done) => coll.OwnerSurvival,
      duplicateMutation(done) => coll.DuplicateMutation,
    };
  return settled;
}
"#;
const OFFER: &[u8] = include_bytes!(
    "../../../../schemas/edict-provider/package/v1/resources/resource.collections-offer.json"
);
const DOMAIN: &str = "ambyte.collections.artifact/v1";

fn compile() -> (CompilerContext, CoreModule) {
    let lawpack = include_bytes!("../../fixtures/collections-slot/collections.lawpack.json");
    let authored = author_lawpack(&serde_json::from_slice(lawpack).unwrap(), &[]).unwrap();
    let part = |kind| authored.artifact(kind).unwrap().bytes();
    let bundle = decode_lawpack_bundle(
        part(LawpackArtifactKind::Manifest),
        part(LawpackArtifactKind::Exports),
    )
    .unwrap();
    let adapter = decode_lawpack_adapter(
        &bundle,
        ECHO_DPO_2_PROFILE_ID,
        part(LawpackArtifactKind::Adapter),
    )
    .unwrap();
    let module = parse_module(SOURCE).unwrap();
    let prep = prepare_lawpack_compilation(&module, &bundle, &adapter).unwrap();
    let context = prep.compiler_context().clone();
    let core = compile_to_core(&module, &context).expect("public slot source");
    (context, core)
}

fn published_offer(manifest: &TargetProviderManifest) -> CollectionsContractHeader {
    let reference = routed_resource(manifest, "capability-offer.echo-collections");
    assert_eq!(reference.coordinate, "echo.collections-offer@1");
    assert_eq!(reference.digest, Some(raw_digest(OFFER)));
    let offer: serde_json::Value = serde_json::from_slice(OFFER).unwrap();
    let profile = routed_resource(manifest, "target-profile.echo-dpo-2");
    assert_eq!(offer["targetProfile"]["id"], profile.coordinate);
    assert_eq!(
        offer["targetProfile"]["digest"],
        profile.digest.as_ref().unwrap().as_str()
    );
    assert_eq!(
        offer["semantics"]["digest"],
        format!("sha256:{}", hex(&COLLECTIONS_SEMANTICS_DIGEST))
    );
    CollectionsContractHeader {
        api_version: offer["apiVersion"].as_str().unwrap().to_owned(),
        semantics_id: offer["semantics"]["id"].as_str().unwrap().to_owned(),
        semantics_digest: COLLECTIONS_SEMANTICS_DIGEST.to_vec(),
        features: serde_json::from_value(offer["features"].clone()).unwrap(),
    }
}

fn binding(input: &CanonicalValue) -> SlotCandidateBinding<'_> {
    let anchor = map_field(input, "anchor").unwrap().clone();
    SlotCandidateBinding {
        input,
        basis: Basis {
            root: RootOccurrence {
                target_profile: WireRef {
                    id: ECHO_DPO_2_PROFILE_ID.into(),
                    digest: ECHO_DPO_2_PROFILE_DIGEST,
                },
                world: b"stock".to_vec(),
                root: b"inventory".to_vec(),
            },
            snapshot: 0_u64.to_be_bytes().to_vec(),
            evidence: TypedValue {
                ty: WireRef {
                    id: "inventory.anchor@1".into(),
                    digest: [7; 32],
                },
                value: anchor,
            },
        },
        limits: Limits {
            work: 64,
            scan: 0,
            results: 0,
            requests: 4,
            owner_depth: 4,
            group_depth: 4,
            content_nodes: 0,
            content_links: 0,
        },
        // Empty root collection at snapshot zero. Echo rechecks both claims.
        evidence: &|key| {
            let ty = slot_claim_type();
            let value = match key.kind {
                SupportKind::Slot => map([("kind", text("absent"))]),
                SupportKind::Range => map([
                    ("kind", text("members")),
                    ("count", CanonicalValue::Integer(0)),
                ]),
                _ => panic!("no owner or removal in stock"),
            };
            TypedValue {
                ty: WireRef {
                    id: ty.id,
                    digest: ty.digest,
                },
                value,
            }
        },
    }
}

fn semantic_inputs(bytes: &[u8], header: &CollectionsContractHeader) -> Vec<ProviderSemanticInput> {
    let requirement = encode_canonical_cbor(&map([
        ("apiVersion", text(&header.api_version)),
        ("semanticsId", text(&header.semantics_id)),
        (
            "semanticsDigest",
            CanonicalValue::Bytes(header.semantics_digest.clone()),
        ),
        (
            "features",
            CanonicalValue::Array(header.features.iter().map(|f| text(f)).collect()),
        ),
    ]))
    .unwrap();
    vec![
        ProviderSemanticInput {
            role: "collections-slot.package".into(),
            kind: ProviderSemanticInputKind::Auxiliary("collections-slot-package".into()),
            artifact: bound_artifact("collections.slot@1", DOMAIN, bytes),
        },
        ProviderSemanticInput {
            role: "collections-slot.requirement".into(),
            kind: ProviderSemanticInputKind::Auxiliary("collections-slot-requirement".into()),
            artifact: bound_artifact(
                "collections.slot.requirement@1",
                "echo.collections-slot-requirement/v1",
                &requirement,
            ),
        },
    ]
}

fn invoke_components(
    manifest: &TargetProviderManifest,
    core: &CoreModule,
    inputs: Vec<ProviderSemanticInput>,
) {
    let proof = bind_target_provider_manifest(manifest).unwrap();
    let registry = package_registry(manifest);
    let host = ProviderComponentHost::new().unwrap();
    let lowerer =
        select_provider_component(&proof, LOWERER_ROLE, ProviderInvocationKind::Lowering).unwrap();
    let lowerer = ResolvedProviderComponent::new(lowerer, Arc::<[u8]>::from(LOWERER_BYTES));
    let prepared = host.prepare(&lowerer).unwrap();
    let request = ProviderLoweringRequest {
        protocol_version: TARGET_PROVIDER_PROTOCOL_VERSION,
        core: bound_artifact(
            &core.coordinate,
            CORE_MODULE_DIGEST_DOMAIN,
            &encode_core_module(core).unwrap(),
        ),
        target_profile: bound_artifact(
            ECHO_DPO_2_PROFILE_ID,
            TARGET_PROFILE_API_VERSION,
            EFFECT_TARGET_PROFILE_BYTES,
        ),
        semantic_inputs: inputs,
        requested_outputs: vec![],
        limits: response_limits(),
    };
    assert_bound_matches_routed(
        manifest,
        "target-profile.echo-dpo-2",
        &request.target_profile,
    );
    let contract = ProviderLoweringInvocationContract {
        core: artifact_binding(&request.core),
        target_profile: artifact_binding(&request.target_profile),
        semantic_inputs: request
            .semantic_inputs
            .iter()
            .map(|input| ProviderSemanticInputBinding {
                role: input.role.clone(),
                kind: input.kind.clone(),
                artifact: artifact_binding(&input.artifact),
            })
            .collect(),
    };
    let checked = validate_provider_lowering_request(&registry, &contract, &request).unwrap();
    let outcome = host
        .invoke_lowerer(&prepared, &checked, &registry, host_limits())
        .unwrap();
    assert!(outcome.refusal().is_none(), "{:?}", outcome.refusal());
    let response = outcome.response().unwrap();
    assert!(response.outputs.is_empty() && response.diagnostics.is_empty());

    let verifier =
        select_provider_component(&proof, VERIFIER_ROLE, ProviderInvocationKind::Verification)
            .unwrap();
    let verifier = ResolvedProviderComponent::new(verifier, Arc::<[u8]>::from(VERIFIER_BYTES));
    let prepared = host.prepare(&verifier).unwrap();
    let verification = verification_envelope(manifest, request);
    let contract = ProviderVerificationInvocationContract {
        core: contract.core,
        target_profile: contract.target_profile,
        semantic_inputs: contract.semantic_inputs,
        target_ir: artifact_binding(&verification.target_ir),
    };
    let checked =
        validate_provider_verification_request(&registry, &contract, &verification).unwrap();
    let outcome = host
        .invoke_verifier(&prepared, &checked, &registry, host_limits())
        .unwrap();
    assert!(outcome.refusal().is_none(), "{:?}", outcome.refusal());
    let response = outcome.response().unwrap();
    assert!(response.outputs.is_empty() && response.diagnostics.is_empty());
}

fn verification_envelope(
    manifest: &TargetProviderManifest,
    request: ProviderLoweringRequest,
) -> ProviderVerificationRequest {
    // The WIT requires a bound Target IR envelope. The slot judgment reads the
    // two auxiliary inputs. There are no graph operations in this invocation.
    let coordinate = request.core.reference.coordinate.clone();
    let envelope = TargetIrArtifact {
        domain: DOMAIN.into(),
        target_profile: routed_resource(manifest, "target-profile.echo-dpo-2").clone(),
        source_core_coordinate: coordinate.clone(),
        semantic_closure: Some(TargetIrSemanticClosure {
            source_core: ResourceRef {
                coordinate,
                digest: Some(rendered_provider_digest(&request.core.reference.digest)),
            },
            lawpacks: vec![ResourceRef {
                coordinate: "ambyte.collections@1".into(),
                digest: Some(format!("sha256:{}", hex(&COLLECTIONS_SEMANTICS_DIGEST))),
            }],
            capabilities: vec![],
        }),
        intents: BTreeMap::new(),
    };
    ProviderVerificationRequest {
        protocol_version: request.protocol_version,
        core: request.core,
        target_profile: request.target_profile,
        target_ir: bound_artifact(
            "consumer.inventory.ir@1",
            TARGET_IR_ARTIFACT_DIGEST_DOMAIN,
            &encode_target_ir_artifact(&envelope).unwrap(),
        ),
        semantic_inputs: request.semantic_inputs,
        requested_outputs: vec![],
        limits: response_limits(),
    }
}

fn admit(bytes: &[u8]) {
    let artifact = SlotArtifact::decode(bytes, 1 << 20).unwrap();
    let mut binding = SlotBinding::new(
        echo_collections_slot::ResourceRef {
            id: "ambyte.collections@1".into(),
            digest: COLLECTIONS_SEMANTICS_DIGEST,
        },
        echo_collections_slot::RootOccurrence {
            target_profile: echo_collections_slot::ResourceRef {
                id: ECHO_DPO_2_PROFILE_ID.into(),
                digest: ECHO_DPO_2_PROFILE_DIGEST,
            },
            world: b"stock".to_vec(),
            root: b"inventory".to_vec(),
        },
    );
    let items = warp_core::collections_slot::SlotCollection::root(
        encode_canonical_cbor(&text("items")).unwrap(),
    );
    binding.grant(items.clone());
    let candidate = binding.candidate(&artifact).unwrap();
    let [SlotRequest::Get(place), SlotRequest::Add(destination, payload)] =
        candidate.requests.as_slice()
    else {
        panic!("stock reads before adding")
    };
    assert_eq!(place, destination);
    assert_eq!(place.collection(), &items);
    let slot = SupportKey::Slot(place.clone());
    let range = SupportKey::Range(items);
    assert_eq!(candidate.claims.len(), 2);
    assert!(candidate
        .claims
        .contains(&(slot.clone(), SlotClaim::Absent)));
    assert!(candidate
        .claims
        .contains(&(range.clone(), SlotClaim::Members(0))));
    let mut store = SlotStore::new();
    let mut incomplete = candidate.clone();
    incomplete.claims.retain(|(key, _)| key != &range);
    let SlotOutcome::Refused(refusal) = store.admit(&incomplete) else {
        panic!("missing range must refuse")
    };
    assert_eq!(refusal.failure, SlotFailure::Incomplete);
    assert_eq!(store.snapshot(), 0);
    assert_eq!(store.observe(&slot), SlotClaim::Absent);
    let SlotOutcome::Admitted(receipt) = store.admit(&candidate) else {
        panic!("complete support admits")
    };
    assert_eq!(receipt.candidate, *artifact.digest());
    assert_eq!((receipt.basis, receipt.snapshot), (0, 1));
    assert_eq!(receipt.reads, [(place.clone(), SlotObservation::Absent)]);
    assert_eq!(receipt.effects, [(place.clone(), SlotEffect::Inserted)]);
    assert_eq!(store.observe(&slot), SlotClaim::Present(payload.clone()));
    assert_eq!(store.observe(&range), SlotClaim::Members(1));
    let value = decode_canonical_cbor(payload).unwrap();
    assert_eq!(
        map_field(&value, "value"),
        Some(&CanonicalValue::Bytes(b"apples".to_vec()))
    );
}

#[test]
fn public_slot_source_crosses_both_checked_components_and_atomic_admission() {
    let manifest = checked_manifest();
    let (context, core) = compile();
    let input = map([
        ("anchor", CanonicalValue::Bytes(vec![7; 32])),
        ("shelf", CanonicalValue::Array(vec![])),
        ("key", CanonicalValue::Bytes(b"fresh".to_vec())),
        ("payload", CanonicalValue::Bytes(b"apples".to_vec())),
    ]);
    let lowered = lower_slot_candidate(&context, &core, "stock", &binding(&input)).unwrap();
    assert!(lowered.admit(None).is_err());
    let package = lowered.admit(Some(&published_offer(&manifest))).unwrap();
    let encoded = package.encode().unwrap();
    let [bytes] = encoded.as_slice() else {
        panic!("one slot candidate")
    };
    invoke_components(
        &manifest,
        &core,
        semantic_inputs(bytes, lowered.requirement()),
    );
    admit(bytes);
}
