// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Slot commit-boundary assertions invoked by the WAL filesystem harness.
use super::{finish_slot_fixture, run_slot_recovery, slot_fixture::*, temp_wal_root};
use super::{must_ok, must_some};
use echo_collections_slot::SlotArtifact;
use echo_collections_slot::{Body, OutcomeStatus};
use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as V};
use warp_core::collections_slot::{SlotClaim, SlotRequest, SupportKey};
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
    let mut host = must_ok(TrustedRuntimeHost::new(WorldlineRuntime::new(), engine));
    must_ok(host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(path)));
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
    let path = temp_wal_root(&format!("slot-first-{fault:?}"));
    let mut host = open(&path);
    let value = if fault.is_some() {
        owner_add()
    } else {
        echo_candidate(1)
    };
    let artifact = decode(&value);
    let grant = binding(&decode(&echo_candidate(1)));
    let candidate = must_ok(grant.candidate(&artifact));
    let key = SupportKey::Slot(candidate.requests[0].place().clone());
    assert_eq!(host.slot_observe(&key), None);
    must_ok(host.stage_slot_candidate(&grant, &must_ok(encode_canonical_cbor_v1(&value))));
    if let Some(target) = fault {
        must_ok(host.inject_runtime_wal_filesystem_fault_for_test(
            FilesystemWalFaultPlan::fail_next(target),
        ));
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
    drop(reopened);
    finish_slot_fixture(&path);
}
fn owner_add() -> V {
    let mut value = echo_candidate(0);
    let body = field(&mut value, "body");
    let facts = items(field(body, "support"));
    let owner = must_some(facts.pop(), "owner");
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

fn check_history(host: &TrustedRuntimeHost, candidates: &[V]) {
    let commits = must_some(host.runtime_wal(), "WAL").commits();
    let history = host.slot_receipt_history();
    assert_eq!(history.len(), candidates.len());
    assert_eq!(commits.len(), candidates.len());
    for ((entry, candidate), commit) in history.zip(candidates).zip(commits) {
        assert_eq!(entry.candidate, *decode(candidate).digest());
        assert_eq!(entry.transaction, commit.transaction_id.as_hash());
        assert_eq!(
            host.slot_result(&entry.candidate),
            Some((entry.outcome, entry.transaction))
        );
    }
}

pub(super) fn check_recovery(path: &std::path::Path, committed: bool) {
    let artifact = decode(&echo_candidate(1));
    let grant = binding(&artifact);
    let bound = must_ok(grant.candidate(&artifact));
    let SlotRequest::Add(place, value) = &bound.requests[0] else {
        panic!()
    };
    let key = SupportKey::Slot(place.clone());
    let bytes = must_ok(encode_canonical_cbor_v1(&echo_candidate(1)));
    let mut host = open(path);
    assert_eq!(host.slot_snapshot(), if committed { 2 } else { 1 });
    assert_eq!(host.slot_result(&bound.id).is_some(), committed);
    let expected = [owner_add(), echo_candidate(1), echo_candidate(3)];
    check_history(&host, &expected[..if committed { 2 } else { 1 }]);
    must_ok(host.stage_slot_candidate(&grant, &bytes));
    must_ok(host.tick_once());
    check_history(&host, &expected[..2]);
    assert_eq!(host.slot_snapshot(), 2);
    assert_eq!(
        host.slot_observe(&key),
        Some(SlotClaim::Present(value.clone()))
    );
    let (receipt, commit) = must_some(host.slot_result(&bound.id), "slot outcome");
    assert_eq!(
        must_some(
            must_some(host.runtime_wal(), "WAL").commits().last(),
            "commit"
        )
        .transaction_id
        .as_hash(),
        commit
    );
    let decoded = must_ok(SlotArtifact::decode(receipt, receipt.len()));
    let Body::Outcome(outcome) = decoded.body() else {
        panic!()
    };
    let OutcomeStatus::Admitted(typed) = &outcome.status else {
        panic!()
    };
    assert_eq!(get(&typed.value, "transaction"), &V::Bytes(commit.to_vec()));
    assert_eq!(
        must_some(host.runtime_wal(), "WAL").scheduler_tick_count(),
        2
    );
    let refused = echo_candidate(3);
    must_ok(host.stage_slot_candidate(&grant, &must_ok(encode_canonical_cbor_v1(&refused))));
    must_ok(host.tick_once());
    check_history(&host, &expected);
    drop(host);
    let host = open(path);
    check_history(&host, &expected);
    let (receipt, _) = must_some(host.slot_result(decode(&refused).digest()), "slot outcome");
    let decoded = must_ok(SlotArtifact::decode(receipt, receipt.len()));
    let Body::Outcome(outcome) = decoded.body() else {
        panic!()
    };
    assert!(matches!(outcome.status, OutcomeStatus::Refused(_)));
    assert_eq!(host.slot_snapshot(), 2);
    assert_eq!(
        host.slot_observe(&key),
        Some(SlotClaim::Present(value.clone()))
    );
}
#[test]
fn tick_restarts_at_commit_boundary() {
    let artifact = decode(&echo_candidate(1));
    let grant = binding(&artifact);
    let bound = must_ok(grant.candidate(&artifact));
    let bytes = must_ok(encode_canonical_cbor_v1(&echo_candidate(1)));
    for (fault, committed) in [
        (Fault::AppendFrame, false),
        (Fault::FlushCommit, false),
        (Fault::CommitMarkerSync, true),
        (Fault::CommitMarkerSynced, true),
        (Fault::PublishManifest, true),
    ] {
        let path = temp_wal_root(&format!("slot-{fault:?}"));
        let mut host = open(&path);
        must_ok(
            host.stage_slot_candidate(&grant, &must_ok(encode_canonical_cbor_v1(&owner_add()))),
        );
        must_ok(host.tick_once());
        must_ok(host.stage_slot_candidate(&grant, &bytes));
        must_ok(host.inject_runtime_wal_filesystem_fault_for_test(
            FilesystemWalFaultPlan::fail_next(fault),
        ));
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
        run_slot_recovery(&path, committed);
        finish_slot_fixture(&path);
    }
}
