// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! One authoritative filesystem log, two candidates and a terminal resolver.
use super::*;
use crate::fenced_realm::{Conflict, Decision, Fence, Genesis, Realm};

const A: Hash = [1; 32];
const B: Hash = [2; 32];
const REALM: Hash = [3; 32];

fn genesis() -> Genesis {
    let (host, head) = bare_host(None);
    let sequence = policy().with_effect_sequence(components()).unwrap();
    let resolver = EchoOperationAdmissionPolicy::exact(
        pinned(RESOLVE).0,
        "consumer.links.program@1.resolve",
        authority(),
        budget(),
    )
    .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
        MAX_RANGE_EDGES,
        NODE_TYPE,
        limits(),
    ));
    Genesis {
        realm: REALM,
        head,
        state: state(),
        admission: invocation_policy(),
        candidate: host
            .admit_echo_operation_package(&sequence, ENTRY.to_vec())
            .unwrap(),
        resolver: host
            .admit_echo_operation_package(&resolver, RESOLVE.to_vec())
            .unwrap(),
    }
}

fn action(realm: &Realm, anchor: Hash, resolver: bool) -> Vec<u8> {
    let g = genesis();
    let release = g.candidate.admission_policy_identity();
    let (mut host, _) = bare_host(None);
    let installed = host
        .install_admitted_echo_operation_package(if resolver { g.resolver } else { g.candidate })
        .unwrap();
    let mut event = decode_canonical_cbor_v1(&input()).unwrap();
    insert(&mut event, "release", id(release));
    *field(&mut event, "anchor") = id(anchor);
    if resolver || anchor == realm.fence().anchor(B) {
        *field(&mut event, "fromId") = id(TARGET.0);
        *field(&mut event, "edgeId") =
            id(crate::content_address_v1::slot_edge_id(ROOT_WARP, TARGET, EDGE_TYPE).0);
    }
    request_for(
        realm.host(),
        g.head,
        &installed,
        event,
        if resolver { 847 } else { TOTAL },
    )
}

fn race(realm: &mut Realm) -> Conflict {
    let fence = realm.fence();
    let a = realm
        .prepare(fence, A, action(realm, fence.anchor(A), false))
        .unwrap();
    let b = realm
        .prepare(fence, B, action(realm, fence.anchor(B), false))
        .unwrap();
    let candidate = b.identity();
    assert!(matches!(realm.settle(a).unwrap(), Decision::Terminal(_)));
    let state_after = realm.position();
    let Decision::Pending(conflict) = realm.settle(b).unwrap() else {
        panic!("lost race")
    };
    assert_eq!(realm.position(), state_after);
    assert_eq!(conflict.attempt, B);
    assert_eq!(conflict.candidate, candidate);
    assert_eq!(conflict.fence, fence);
    assert_eq!(conflict.order, fence.epoch + 2);
    assert_ne!(conflict.expected, conflict.current);
    assert_ne!(conflict.read_set, [0; 32]);
    assert!(realm.terminal(B).is_none());
    assert!(root_store(realm.host(), genesis().head)
        .edges_from(&FROM)
        .any(|edge| edge.id == new_edge()));
    assert!(root_store(realm.host(), genesis().head)
        .edges_from(&TARGET)
        .next()
        .is_none());
    *conflict
}

#[test]
fn a_stale_candidate_never_publishes_and_only_the_resolver_settles_it() {
    let dir = wal_dir("conflict");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    assert!(Realm::recover(dir.path(), genesis()).is_err());
    let c = race(&mut realm);
    let old = realm.fence();
    let request = action(&realm, c.outcome, true);
    drop(realm);
    let mut realm = Realm::recover(dir.path(), genesis()).unwrap();
    assert_eq!(realm.pending().collect::<Vec<_>>(), vec![&c]);
    let expected = crate::EchoOperationInvocation::from_canonical_bytes(&request).unwrap();
    assert_eq!(
        realm.resolver_input(c.outcome).unwrap(),
        expected.application_input_bytes().unwrap()
    );
    assert!(realm.resolver_input(A).is_err());
    let next = realm.transfer(old).unwrap();
    assert_eq!(next.epoch, old.epoch + 1);
    assert!(realm.resolve(old, c.outcome, request.clone()).is_err());
    assert!(realm.resolve(next, A, request.clone()).is_err());
    assert!(realm
        .resolve(next, c.outcome, action(&realm, A, true))
        .is_err());
    assert!(realm
        .resolve(next, c.outcome, action(&realm, c.outcome, false))
        .is_err());
    assert!(realm.terminal(B).is_none());
    let terminal = realm.resolve(next, c.outcome, request.clone()).unwrap();
    assert_eq!(
        terminal.observation,
        hash(
            b"echo:effect-observation:v1\0",
            &encode_canonical_cbor_v1(&id(c.outcome)).unwrap()
        )
    );
    drop(realm);
    let mut realm = Realm::recover(dir.path(), genesis()).unwrap();
    let epoch = realm.transfer(next).unwrap();
    assert_eq!(realm.terminal(B), Some(&terminal));
    assert_eq!(realm.pending().count(), 0);
    assert!(realm.resolve(epoch, c.outcome, request).is_err());
    assert!(realm
        .prepare(epoch, B, action(&realm, epoch.anchor(B), false))
        .is_err());
    assert_eq!(realm.terminal(B), Some(&terminal));
}

#[test]
fn transfer_fences_prepared_candidates_and_recovery_requires_exact_evidence() {
    let dir = wal_dir("fence");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    let old = realm.fence();
    let other = Fence { realm: A, ..old };
    let bytes = action(&realm, old.anchor(A), false);
    assert!(realm.prepare(other, A, bytes.clone()).is_err());
    assert!(realm.prepare(old, B, bytes.clone()).is_err());
    let a = realm.prepare(old, A, bytes).unwrap();
    realm.transfer(old).unwrap();
    assert!(realm.settle(a).is_err());
    let c = race(&mut realm);
    drop(realm);
    let mut wrong = genesis();
    wrong.resolver = wrong.candidate.clone();
    assert!(Realm::recover(dir.path(), wrong).is_err());
    dir.truncate_realm(dir.realm_len() - 1);
    assert!(Realm::recover(dir.path(), genesis()).is_err());
    assert_ne!(c.outcome, A);
}

#[test]
fn a_failed_resolver_write_does_not_consume_or_publish() {
    let dir = wal_dir("failed-resolve");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    let c = race(&mut realm);
    let request = action(&realm, c.outcome, true);
    dir.block_realm_write();
    assert!(matches!(
        realm.resolve(c.fence, c.outcome, request.clone()),
        Err(crate::fenced_realm::Error::Storage(_))
    ));
    assert_eq!(realm.position(), 1);
    assert!(realm.terminal(B).is_none());
    drop(realm);
    dir.unblock_realm_write();
    let mut recovered = Realm::recover(dir.path(), genesis()).unwrap();
    assert_eq!(recovered.pending().next(), Some(&c));
    recovered.resolve(c.fence, c.outcome, request).unwrap();
    assert_eq!(recovered.position(), 2);
}

#[test]
fn recovery_does_not_accept_a_record_aligned_truncation() {
    let dir = wal_dir("truncated-realm");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    let c = race(&mut realm);
    let len = dir.realm_len();
    realm
        .resolve(c.fence, c.outcome, action(&realm, c.outcome, true))
        .unwrap();
    drop(realm);
    dir.truncate_realm(len);
    assert!(Realm::recover(dir.path(), genesis()).is_err());
}

#[test]
fn detached_material_is_part_of_the_genesis_identity() {
    let dir = wal_dir("detached");
    let g = genesis();
    let root = g.state.state_root();
    drop(Realm::create(dir.path(), g).unwrap());
    let mut altered = genesis();
    let mut store = altered.state.store(&ROOT_WARP).unwrap().clone();
    store.insert_node(FROM, NodeRecord { ty: PORTAL_TYPE });
    altered.state = WorldlineState::from_root_store(store, ROOT).unwrap();
    assert_eq!(root, altered.state.state_root());
    assert!(Realm::recover(dir.path(), altered).is_err());
}

#[test]
fn a_relative_path_cannot_redirect_a_locked_writer() {
    let dir = wal_dir("realm-relative");
    dir.cwd_child(
        "trusted_runtime_host::effect_tick_tests::effect_sequence::fenced_realm::redirect_child",
    );
    assert_eq!(
        Realm::recover(dir.path(), genesis()).unwrap().fence().epoch,
        1
    );
}

#[test]
#[ignore = "invoked by a_relative_path_cannot_redirect_a_locked_writer in a separate process"]
fn redirect_child() {
    use super::super::wal_recovery::WalDir;
    WalDir::enter_child_root();
    let mut realm = Realm::create(std::path::Path::new("."), genesis()).unwrap();
    WalDir::change_child_directory();
    realm.transfer(realm.fence()).unwrap();
}

#[test]
fn a_fresh_resolver_progresses_after_an_intervening_tick() {
    let dir = wal_dir("fresh-resolver");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    let c = race(&mut realm);
    let stale = action(&realm, c.outcome, true);
    let third = [9; 32];
    let proposal = realm
        .prepare(c.fence, third, action(&realm, c.fence.anchor(third), false))
        .unwrap();
    assert!(matches!(
        realm.settle(proposal).unwrap(),
        Decision::Terminal(_)
    ));
    assert!(realm.resolve(c.fence, c.outcome, stale).is_err());
    assert!(realm.terminal(B).is_none());
    assert_eq!(realm.pending().next(), Some(&c));
    let request = action(&realm, c.outcome, true);
    let settlement = realm.resolve(c.fence, c.outcome, request).unwrap();
    assert_eq!(realm.terminal(B), Some(&settlement));
}

#[test]
fn a_visible_resolver_rename_requires_a_durable_directory_before_recovery() {
    use crate::causal_wal::LockedImage;
    use crate::fenced_realm::Error;

    let dir = wal_dir("resolver-sync");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    let c = race(&mut realm);
    let request = action(&realm, c.outcome, true);
    let before = dir.realm_len();
    LockedImage::inject_sync_fault(dir.path(), true).unwrap();
    assert!(matches!(
        realm.resolve(c.fence, c.outcome, request.clone()),
        Err(Error::Storage(_))
    ));
    assert!(
        dir.realm_len() > before,
        "the replacement is already visible"
    );
    assert!(realm.terminal(B).is_none());
    drop(realm);

    assert!(
        matches!(
            Realm::recover(dir.path(), genesis()),
            Err(Error::Storage(_))
        ),
        "a visible rename alone cannot authorize recovery"
    );
    LockedImage::inject_sync_fault(dir.path(), false).unwrap();
    let mut fresh = Realm::recover(dir.path(), genesis()).unwrap();
    assert_eq!(fresh.position(), 2);
    assert_eq!(fresh.terminal(B).unwrap().order, 3);
    assert_eq!(fresh.pending().count(), 0);
    assert!(matches!(
        fresh.resolve(c.fence, c.outcome, request),
        Err(Error::Unavailable)
    ));
}

#[test]
fn recovering_an_empty_log_cannot_import_a_post_tick_history() {
    let origin = wal_dir("post-tick");
    let mut source = Realm::create(origin.path(), genesis()).unwrap();
    race(&mut source);
    let mut g = genesis();
    let post = source
        .host()
        .runtime()
        .worldlines()
        .get(&g.head.worldline_id)
        .unwrap()
        .state()
        .clone();
    assert_eq!(post.tick_history().len(), 1);
    assert!(post.last_snapshot().is_some());
    let head = g.head;
    let dir = wal_dir("fresh-genesis");
    g.state = WorldlineState::new(post.warp_state().clone(), *post.root()).unwrap();
    let fresh = Realm::create(dir.path(), g).unwrap();
    let expected = fresh
        .host()
        .echo_operation_evaluation_basis_v1(head, basis_for(&input()))
        .unwrap();
    drop(fresh);

    let mut supplied = genesis();
    supplied.state = post;
    let recovered = Realm::recover(dir.path(), supplied).unwrap();
    assert_eq!(recovered.position(), 0);
    let frontier = recovered
        .host()
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .unwrap();
    let state = frontier.state();
    assert_eq!(frontier.frontier_tick(), crate::WorldlineTick::ZERO);
    assert!(state.tick_history().is_empty());
    assert!(state.last_snapshot().is_none());
    assert!(state.committed_ingress.is_empty());
    assert_eq!(state.tx_counter, 0);
    assert!(state
        .initial_state()
        .store(&ROOT_WARP)
        .unwrap()
        .edges_from(&FROM)
        .any(|edge| edge.id == new_edge()));
    assert_eq!(
        recovered
            .host()
            .echo_operation_evaluation_basis_v1(head, basis_for(&input()))
            .unwrap(),
        expected
    );
}

#[test]
fn failed_initial_replacement_can_retry_only_under_the_exclusive_lease() {
    let dir = wal_dir("interrupted-create");
    dir.block_realm_write();
    assert!(Realm::create(dir.path(), genesis()).is_err());
    dir.unblock_realm_write();
    assert!(Realm::recover(dir.path(), genesis()).is_err());

    let lease = dir.hold_realm_lease();
    assert!(Realm::create(dir.path(), genesis()).is_err());
    drop(lease);
    let mut realm = Realm::create(dir.path(), genesis()).expect("no image was published");
    realm.transfer(realm.fence()).unwrap();
    drop(realm);
    assert!(Realm::create(dir.path(), genesis()).is_err());
    assert_eq!(
        Realm::recover(dir.path(), genesis()).unwrap().fence().epoch,
        1
    );
}

#[test]
fn an_established_realm_cannot_be_recreated_after_evidence_loss() {
    let dir = wal_dir("lost-image");
    let mut realm = Realm::create(dir.path(), genesis()).unwrap();
    realm.transfer(realm.fence()).unwrap();
    drop(realm);
    dir.truncate_realm(0);
    assert!(Realm::create(dir.path(), genesis()).is_err());
    assert!(Realm::recover(dir.path(), genesis()).is_err());
    dir.remove_realm_image();
    assert!(Realm::create(dir.path(), genesis()).is_err());
    assert!(Realm::recover(dir.path(), genesis()).is_err());
}

#[test]
fn an_interrupted_first_directory_sync_requires_recovery_instead_of_recreation() {
    use crate::causal_wal::LockedImage;
    let dir = wal_dir("interrupted-first-sync");
    LockedImage::inject_sync_fault(dir.path(), true).unwrap();
    assert!(Realm::create(dir.path(), genesis()).is_err());
    assert!(dir.realm_len() > 0);
    LockedImage::inject_sync_fault(dir.path(), false).unwrap();
    assert!(Realm::create(dir.path(), genesis()).is_err());
    let mut recovered = Realm::recover(dir.path(), genesis()).unwrap();
    recovered.transfer(recovered.fence()).unwrap();
    drop(recovered);
    dir.remove_realm_image();
    assert!(Realm::create(dir.path(), genesis()).is_err());
}

#[test]
fn refused_creation_never_reconstructs_a_missing_lease_for_an_existing_wal() {
    let dir = wal_dir("missing-lease");
    drop(Realm::create(dir.path(), genesis()).unwrap());
    dir.remove_realm_lease();
    assert!(Realm::recover(dir.path(), genesis()).is_err());
    assert!(Realm::create(dir.path(), genesis()).is_err());
    assert!(Realm::recover(dir.path(), genesis()).is_err());
}
