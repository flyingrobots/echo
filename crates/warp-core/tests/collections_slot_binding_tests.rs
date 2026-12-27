// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Decoded slot candidates bind to the warp-core slot kernel (echo#1452).
//!
//! Oracle: Ambyte's candidate vector (copied in `echo-collections-slot`),
//! with its support evidence rewritten into Echo's slot claim type, and the
//! binding rulings recorded on echo#1452.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use std::collections::BTreeSet;

use echo_collections_slot::{Body, ResourceRef, RootOccurrence, SlotArtifact};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as V,
};
use warp_core::collections_slot::binding::{slot_claim_type, SlotBinding, SlotBindingError};
use warp_core::collections_slot::{
    required_support, SlotCandidate, SlotClaim, SlotOutcome, SlotRequest, SlotStore, SupportKey,
};

const VECTORS: &str =
    include_str!("../../echo-collections-slot/tests/fixtures/slot-artifact-vectors.txt");

fn golden(name: &str) -> V {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .expect("vector is present");
    let bytes = hex::decode(line.split(' ').nth(1).expect("bytes")).expect("hex");
    decode_canonical_cbor_v1(&bytes).expect("canonical")
}

fn text(value: &str) -> V {
    V::Text(value.to_owned())
}

fn field<'a>(value: &'a mut V, key: &str) -> &'a mut V {
    let V::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter_mut()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

fn items(value: &mut V) -> &mut Vec<V> {
    let V::Array(items) = value else {
        panic!("expected an array");
    };
    items
}

fn resource_value(resource: &ResourceRef) -> V {
    V::Map(vec![
        (text("id"), text(&resource.id)),
        (
            text("digest"),
            V::Array(vec![text("sha256"), V::Bytes(resource.digest.to_vec())]),
        ),
    ])
}

/// An Echo slot claim as typed evidence.
fn claim(form: V) -> V {
    V::Map(vec![
        (text("type"), resource_value(&slot_claim_type())),
        (text("value"), form),
    ])
}

fn form(kind: &str, extra: Option<(&str, V)>) -> V {
    let mut entries = vec![(text("kind"), text(kind))];
    entries.extend(extra.map(|(k, v)| (text(k), v)));
    V::Map(entries)
}

fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

/// The owner `docs/1`'s key as Ambyte's golden types it, reused as its value.
fn owner_value() -> V {
    let candidate = golden("candidate");
    let V::Array(support) = get(get(&candidate, "body"), "support") else {
        panic!("support is an array");
    };
    let owner = support
        .iter()
        .find(|fact| *get(fact, "kind") == text("owner"))
        .expect("owner fact");
    get(get(owner, "subject"), "key").clone()
}

/// The golden candidate, made Echo-profile: an 8-byte snapshot `basis`,
/// and claims an honest producer would make when `docs/1` holds the owner
/// value and `lines/3` is empty.
fn echo_candidate(basis: u64) -> V {
    let mut value = golden("candidate");
    let body = field(&mut value, "body");
    *field(field(body, "basis"), "snapshot") = V::Bytes(basis.to_be_bytes().to_vec());
    for fact in items(field(body, "support")) {
        let kind = field(fact, "kind").clone();
        let evidence = if kind == text("slot") {
            claim(form("absent", None))
        } else if kind == text("range") {
            claim(form("members", Some(("count", V::Integer(0)))))
        } else {
            claim(form("present", Some(("value", owner_value()))))
        };
        *field(fact, "evidence") = evidence;
    }
    value
}

fn decode(value: &V) -> SlotArtifact {
    let bytes = encode_canonical_cbor_v1(value).expect("encodes");
    SlotArtifact::decode(&bytes, bytes.len()).expect("valid slot artifact")
}

fn wire_candidate(artifact: &SlotArtifact) -> &echo_collections_slot::Candidate {
    let Body::Candidate(candidate) = artifact.body() else {
        panic!("expected a candidate");
    };
    candidate
}

/// A binding to the golden's namespace and root, granting every collection
/// the golden candidate touches.
fn binding(artifact: &SlotArtifact) -> SlotBinding {
    let candidate = wire_candidate(artifact);
    let place = match &candidate.requests[0] {
        echo_collections_slot::Request::Add(place, _) => place,
        other => panic!("expected the golden add, got {other:?}"),
    };
    let mut binding = SlotBinding::new(
        place.collection.namespace.clone(),
        candidate.basis.root.clone(),
    );
    let lines = binding.collection(&place.collection).expect("lines binds");
    let docs = lines.owner().expect("owned").collection().clone();
    binding.grant(lines);
    binding.grant(docs);
    binding
}

fn refusal(value: &V, binding_for: &SlotArtifact) -> SlotBindingError {
    let artifact = decode(value);
    binding(binding_for)
        .candidate(&artifact)
        .expect_err("binding must refuse")
}

/// A store at snapshot 1 where `docs/1` holds the owner value.
fn seeded_store(bound: &SlotCandidate) -> SlotStore {
    let owner = bound.requests[0]
        .place()
        .collection()
        .owner()
        .expect("owned")
        .clone();
    let mut store = SlotStore::new();
    let requests = vec![SlotRequest::Add(
        owner.clone(),
        encode_canonical_cbor_v1(&owner_value()).expect("encodes"),
    )];
    let claims = required_support(&requests)
        .into_iter()
        .map(|key| {
            let claim = store.observe(&key);
            (key, claim)
        })
        .collect();
    let seed = SlotCandidate {
        id: [0; 32],
        basis: 0,
        authority: BTreeSet::from([owner.collection().clone()]),
        requests,
        claims,
    };
    assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
    store
}

#[test]
fn the_echo_profile_golden_candidate_binds_admits_and_reads_back() {
    let artifact = decode(&echo_candidate(1));
    let bound = binding(&artifact).candidate(&artifact).expect("binds");
    assert_eq!(bound.id, *artifact.digest());
    assert_eq!(bound.basis, 1);
    let mut store = seeded_store(&bound);

    let outcome = store.admit(&bound);

    assert!(matches!(outcome, SlotOutcome::Admitted(_)), "{outcome:?}");
    let SlotRequest::Add(place, written) = &bound.requests[0] else {
        panic!("expected the bound add");
    };
    assert_eq!(
        store.observe(&SupportKey::Slot(place.clone())),
        SlotClaim::Present(written.clone())
    );
}

#[test]
fn authority_comes_from_the_binding_not_the_artifact() {
    let artifact = decode(&echo_candidate(1));
    let mut narrow = SlotBinding::new(
        binding(&artifact).namespace().clone(),
        binding(&artifact).root().clone(),
    );
    let full = binding(&artifact).candidate(&artifact).expect("binds");
    let docs = full.requests[0]
        .place()
        .collection()
        .owner()
        .expect("owned")
        .collection()
        .clone();
    narrow.grant(docs);
    let bound = narrow.candidate(&artifact).expect("binds");
    let mut store = seeded_store(&bound);

    let outcome = store.admit(&bound);

    let SlotOutcome::Refused(refusal) = outcome else {
        panic!("expected a refusal");
    };
    assert_eq!(refusal.failure.code(), "unavailable");
}

#[test]
fn a_foreign_namespace_refuses() {
    let artifact = decode(&echo_candidate(1));
    let mut other = binding(&artifact);
    let mut namespace = other.namespace().clone();
    namespace.id.push_str("-other");
    let foreign = SlotBinding::new(namespace, other.root().clone());
    other = foreign;
    assert_eq!(
        other.candidate(&artifact).expect_err("refuses"),
        SlotBindingError::ForeignNamespace
    );
}

#[test]
fn a_foreign_root_refuses() {
    let artifact = decode(&echo_candidate(1));
    let mut root: RootOccurrence = binding(&artifact).root().clone();
    root.world = b"other".to_vec();
    let foreign = SlotBinding::new(binding(&artifact).namespace().clone(), root);
    assert_eq!(
        foreign.candidate(&artifact).expect_err("refuses"),
        SlotBindingError::ForeignRoot
    );
}

#[test]
fn a_snapshot_that_is_not_eight_bytes_refuses() {
    let reference = decode(&echo_candidate(1));
    let mut value = echo_candidate(1);
    *field(field(field(&mut value, "body"), "basis"), "snapshot") = V::Bytes(b"s1".to_vec());
    assert_eq!(refusal(&value, &reference), SlotBindingError::Snapshot);
}

#[test]
fn ambyte_test_evidence_is_not_an_echo_claim() {
    let reference = decode(&echo_candidate(1));
    let mut value = golden("candidate");
    *field(field(field(&mut value, "body"), "basis"), "snapshot") =
        V::Bytes(1_u64.to_be_bytes().to_vec());
    assert_eq!(refusal(&value, &reference), SlotBindingError::ClaimType);
}

#[test]
fn a_claim_form_that_does_not_fit_its_kind_refuses() {
    let reference = decode(&echo_candidate(1));
    let mut value = echo_candidate(1);
    for fact in items(field(field(&mut value, "body"), "support")) {
        if *field(fact, "kind") == text("range") {
            *field(fact, "evidence") = claim(form("absent", None));
        }
    }
    assert_eq!(refusal(&value, &reference), SlotBindingError::ClaimShape);
}

#[test]
fn a_reading_is_not_a_candidate() {
    let reference = decode(&echo_candidate(1));
    assert_eq!(
        refusal(&golden("reading"), &reference),
        SlotBindingError::NotACandidate
    );
}

#[cfg(all(feature = "trusted_runtime", feature = "host_test"))]
mod durable {
    use super::*;
    use echo_collections_slot::OutcomeStatus;
    use warp_core::{
        causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget as Fault},
        make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord, TrustedRuntimeHost,
        TrustedRuntimeWalConfig, WorldlineRuntime,
    };

    fn open(path: &std::path::Path) -> TrustedRuntimeHost {
        let root = make_node_id("root");
        let mut graph = GraphStore::default();
        graph.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let engine = EngineBuilder::new(graph, root).workers(1).build();
        let mut host = TrustedRuntimeHost::new(WorldlineRuntime::new(), engine).unwrap();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(path))
            .unwrap();
        host
    }

    fn owner_add() -> V {
        let mut value = echo_candidate(0);
        let body = field(&mut value, "body");
        let facts = items(field(body, "support"));
        let owner = facts.pop().unwrap();
        let place = get(&owner, "subject").clone();
        *field(&mut facts[0], "subject") = place.clone();
        *field(&mut facts[1], "subject") = get(&place, "collection").clone();
        for name in ["requests", "mutations"] {
            let add = &mut items(field(body, name))[0];
            *field(add, "place") = place.clone();
            *field(add, "value") = owner_value();
        }
        value
    }

    #[test]
    fn tick_restarts_at_commit_boundary() {
        let artifact = decode(&echo_candidate(1));
        let grant = binding(&artifact);
        let bound = grant.candidate(&artifact).unwrap();
        let SlotRequest::Add(place, value) = &bound.requests[0] else {
            panic!()
        };
        let key = SupportKey::Slot(place.clone());
        let bytes = encode_canonical_cbor_v1(&echo_candidate(1)).unwrap();
        if let Some(path) = std::env::var_os("ECHO_SLOT_RECOVERY_CHILD") {
            let mut host = open(path.as_ref());
            let committed = std::env::var_os("ECHO_SLOT_COMMITTED").is_some();
            assert_eq!(host.slot_snapshot(), if committed { 2 } else { 1 });
            assert_eq!(host.slot_result(&bound.id).is_some(), committed);
            host.stage_slot_candidate(&grant, &bytes).unwrap();
            host.tick_once().unwrap();
            assert_eq!(host.slot_snapshot(), 2);
            assert_eq!(
                host.slot_observe(&key),
                Some(SlotClaim::Present(value.clone()))
            );
            let (receipt, commit) = host.slot_result(&bound.id).unwrap();
            assert_eq!(
                host.runtime_wal()
                    .unwrap()
                    .commits()
                    .last()
                    .unwrap()
                    .transaction_id
                    .as_hash(),
                commit
            );
            let decoded = SlotArtifact::decode(receipt, receipt.len()).unwrap();
            let Body::Outcome(outcome) = decoded.body() else {
                panic!()
            };
            let OutcomeStatus::Admitted(typed) = &outcome.status else {
                panic!()
            };
            assert_eq!(get(&typed.value, "transaction"), &V::Bytes(commit.to_vec()));
            assert_eq!(host.runtime_wal().unwrap().scheduler_tick_count(), 2);
            let refused = echo_candidate(3);
            host.stage_slot_candidate(&grant, &encode_canonical_cbor_v1(&refused).unwrap())
                .unwrap();
            host.tick_once().unwrap();
            drop(host);
            let host = open(path.as_ref());
            let (receipt, _) = host.slot_result(decode(&refused).digest()).unwrap();
            let decoded = SlotArtifact::decode(receipt, receipt.len()).unwrap();
            let Body::Outcome(outcome) = decoded.body() else {
                panic!()
            };
            assert!(matches!(outcome.status, OutcomeStatus::Refused(_)));
            assert_eq!(host.slot_snapshot(), 2);
            assert_eq!(
                host.slot_observe(&key),
                Some(SlotClaim::Present(value.clone()))
            );
            return;
        }
        for (fault, committed) in [
            (Fault::AppendFrame, false),
            (Fault::FlushCommit, false),
            (Fault::CommitMarkerSync, true),
            (Fault::CommitMarkerSynced, true),
            (Fault::PublishManifest, true),
        ] {
            let path =
                std::env::temp_dir().join(format!("echo-slot-{}-{fault:?}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            let mut host = open(&path);
            host.stage_slot_candidate(&grant, &encode_canonical_cbor_v1(&owner_add()).unwrap())
                .unwrap();
            host.tick_once().unwrap();
            host.stage_slot_candidate(&grant, &bytes).unwrap();
            host.inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
                fault,
            ))
            .unwrap();
            let result = host.tick_once();
            if !committed {
                assert!(result.is_err());
            }
            if result.is_err() {
                assert!(host.slot_result(&bound.id).is_none());
                assert_eq!(host.slot_snapshot(), 1);
                assert!(host.stage_slot_candidate(&grant, &bytes).is_err());
            }
            drop(host);
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "durable::tick_restarts_at_commit_boundary"])
                .env("ECHO_SLOT_RECOVERY_CHILD", &path);
            if committed {
                child.env("ECHO_SLOT_COMMITTED", "1");
            }
            assert!(child.status().unwrap().success(), "{fault:?}");
        }
    }
}
