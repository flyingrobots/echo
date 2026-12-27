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

use echo_collections_slot::{RootOccurrence, SlotArtifact};
use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as V};
use warp_core::collections_slot::binding::{SlotBinding, SlotBindingError};
use warp_core::collections_slot::{
    required_support, SlotCandidate, SlotClaim, SlotOutcome, SlotRequest, SlotStore, SupportKey,
};

#[path = "support/slot_fixture.rs"]
mod slot_fixture;
use slot_fixture::*;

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
    use echo_collections_slot::{Body, OutcomeStatus};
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

    #[test]
    fn slot_first_refusal_preserves_uninitialized_graph() {
        first_decision(None);
    }
    #[test]
    fn slot_first_append_failure_preserves_uninitialized_graph() {
        first_decision(Some(Fault::AppendFrame));
    }
    fn first_decision(fault: Option<Fault>) {
        let path =
            std::env::temp_dir().join(format!("slot-first-{}-{fault:?}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let mut host = open(&path);
        let value = if fault.is_some() {
            owner_add()
        } else {
            echo_candidate(1)
        };
        let artifact = decode(&value);
        let grant = binding(&decode(&echo_candidate(1)));
        let candidate = grant.candidate(&artifact).unwrap();
        let key = SupportKey::Slot(candidate.requests[0].place().clone());
        assert_eq!(host.slot_observe(&key), None);
        host.stage_slot_candidate(&grant, &encode_canonical_cbor_v1(&value).unwrap())
            .unwrap();
        if let Some(target) = fault {
            host.inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
                target,
            ))
            .unwrap();
        }
        assert_eq!(host.tick_once().is_err(), fault.is_some());
        assert_eq!(host.slot_observe(&key), None);
        drop(host);
        let reopened = open(&path);
        assert_eq!(reopened.slot_observe(&key), None);
        assert_eq!(
            reopened.slot_result(artifact.digest()).is_some(),
            fault.is_none()
        );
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
