// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

#![allow(
    missing_docs,
    clippy::expect_used,
    clippy::panic,
    clippy::items_after_statements
)]

use echo_dry_tests::{motion_rule, MOTION_RULE_NAME};
use warp_core::{
    encode_motion_atom_payload, make_node_id, make_type_id, scope_hash, AttachmentValue,
    ConflictPolicy, Engine, ExecutionGraphView, Footprint, GraphStore, GraphView, Hash, NodeId,
    NodeKey, NodeRecord, PatternGraph, RewriteRule, RuleExecutor, TickDelta, TickReceipt,
    TickReceiptDisposition, TickReceiptEntry, TickReceiptPartsError, TickReceiptRejection, TxId,
    WarpId,
};

fn rule_id(name: &str) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"rule:");
    hasher.update(name.as_bytes());
    hasher.finalize().into()
}

fn compute_plan_digest(entries: &[TickReceiptEntry]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(entries.len() as u64).to_le_bytes());
    for entry in entries {
        hasher.update(&entry.scope_hash);
        hasher.update(&entry.rule_id);
    }
    hasher.finalize().into()
}

fn compute_rewrites_digest(entries: &[TickReceiptEntry]) -> Hash {
    let applied: Vec<TickReceiptEntry> = entries
        .iter()
        .copied()
        .filter(|e| e.disposition == TickReceiptDisposition::Applied)
        .collect();

    let mut hasher = blake3::Hasher::new();
    hasher.update(&(applied.len() as u64).to_le_bytes());
    for entry in applied {
        hasher.update(&entry.rule_id);
        hasher.update(&entry.scope_hash);
        hasher.update(&(entry.scope.warp_id).0);
        hasher.update(&(entry.scope.local_id).0);
    }
    hasher.finalize().into()
}

fn always_match(_: GraphView<'_>, _: &NodeId) -> bool {
    true
}

fn exec_noop(_: &mut ExecutionGraphView<'_, '_>, _: &NodeId, _delta: &mut TickDelta) {}

fn other_of(scope: &NodeId) -> NodeId {
    NodeId(blake3::hash(&scope.0).into())
}

fn fp_write_scope(view: GraphView<'_>, scope: &NodeId) -> Footprint {
    let warp_id = view.warp_id();
    let mut fp = Footprint::default();
    fp.n_write.insert_with_warp(warp_id, *scope);
    fp.factor_mask = 1;
    fp
}

fn fp_write_scope_and_other(view: GraphView<'_>, scope: &NodeId) -> Footprint {
    let warp_id = view.warp_id();
    let mut fp = Footprint::default();
    fp.n_write.insert_with_warp(warp_id, *scope);
    fp.n_write.insert_with_warp(warp_id, other_of(scope));
    fp.factor_mask = 1;
    fp
}

fn root_warp_id() -> WarpId {
    warp_core::make_warp_id("root")
}

#[test]
fn retained_receipt_parts_reject_every_noncanonical_blocker_shape() {
    let scope = NodeKey {
        warp_id: root_warp_id(),
        local_id: make_node_id("retained-receipt-blockers"),
    };
    let entries = vec![
        TickReceiptEntry {
            rule_id: rule_id("retained-applied-0"),
            scope_hash: [1; 32],
            scope,
            disposition: TickReceiptDisposition::Applied,
        },
        TickReceiptEntry {
            rule_id: rule_id("retained-applied-1"),
            scope_hash: [2; 32],
            scope,
            disposition: TickReceiptDisposition::Applied,
        },
        TickReceiptEntry {
            rule_id: rule_id("retained-rejected-2"),
            scope_hash: [3; 32],
            scope,
            disposition: TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict),
        },
    ];
    let tx = TxId::from_raw(41);

    for (blocked_by, expected) in [
        (
            vec![vec![], vec![], vec![0, 0]],
            TickReceiptPartsError::BlockersNotStrictlyIncreasing {
                entry: 2,
                previous: 0,
                blocker: 0,
            },
        ),
        (
            vec![vec![], vec![], vec![1, 0]],
            TickReceiptPartsError::BlockersNotStrictlyIncreasing {
                entry: 2,
                previous: 1,
                blocker: 0,
            },
        ),
        (
            vec![vec![], vec![], vec![2]],
            TickReceiptPartsError::BlockerNotEarlier {
                entry: 2,
                blocker: 2,
            },
        ),
        (
            vec![vec![], vec![0], vec![0]],
            TickReceiptPartsError::AppliedEntryHasBlockers {
                entry: 1,
                blocker_count: 1,
            },
        ),
        (
            vec![vec![], vec![], vec![]],
            TickReceiptPartsError::RejectedEntryMissingBlockers { entry: 2 },
        ),
    ] {
        assert_eq!(
            TickReceipt::try_from_retained_parts(tx, entries.clone(), blocked_by),
            Err(expected)
        );
    }

    TickReceipt::try_from_retained_parts(tx, entries, vec![vec![], vec![], vec![0, 1]])
        .expect("canonical retained blockers should reconstruct");

    let entries = vec![
        TickReceiptEntry {
            rule_id: rule_id("retained-applied-0"),
            scope_hash: [1; 32],
            scope,
            disposition: TickReceiptDisposition::Applied,
        },
        TickReceiptEntry {
            rule_id: rule_id("retained-rejected-1"),
            scope_hash: [2; 32],
            scope,
            disposition: TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict),
        },
        TickReceiptEntry {
            rule_id: rule_id("retained-rejected-2"),
            scope_hash: [3; 32],
            scope,
            disposition: TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict),
        },
    ];
    assert_eq!(
        TickReceipt::try_from_retained_parts(tx, entries, vec![vec![], vec![0], vec![1]]),
        Err(TickReceiptPartsError::BlockerNotApplied {
            entry: 2,
            blocker: 1,
        })
    );
    // A refused effect's reservation blocks (ruling C021 rules 2 and 4): an
    // obstruction is a valid blocker. The check is structural; the receipt
    // names no kinds (#1258, ruling R12).
    let entries = vec![
        TickReceiptEntry {
            rule_id: rule_id("retained-refused-effect-0"),
            scope_hash: [1; 32],
            scope,
            disposition: TickReceiptDisposition::Rejected(
                TickReceiptRejection::ExecutableOperationObstruction,
            ),
        },
        TickReceiptEntry {
            rule_id: rule_id("retained-rejected-1"),
            scope_hash: [2; 32],
            scope,
            disposition: TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict),
        },
    ];
    TickReceipt::try_from_retained_parts(tx, entries, vec![vec![], vec![0]])
        .expect("a refused holder is a retained blocker");
}

/// Finds three synthetic rule ids (A, B, C) such that when applied to
/// `(scope_a, scope_b, scope_a)` the deterministic scheduler order is `[A, B, C]`
/// with `C` last.
///
/// This ensures the first two candidates are accepted and the last candidate is
/// rejected with two blockers for stable multi-blocker assertions.
fn pick_rule_ids_for_blocker_test(scope_a: &NodeKey, scope_b: &NodeKey) -> (Hash, Hash, Hash) {
    // Pick three distinct synthetic ids such that:
    // - the combined-write rule (C) sorts last by scope_hash
    // - the two single-write rules (A, B) sort before it
    //
    // This ensures the first two candidates are accepted and the last candidate
    // is rejected with *two* blockers, making the test stable even if rule IDs
    // or scope hashing semantics evolve.
    let mut candidates: Vec<(Hash, u8)> = (0u8..=255)
        .map(|b| {
            let id = [b; 32];
            (scope_hash(&id, scope_a), b)
        })
        .collect();
    candidates.sort_by(|(ha, ba), (hb, bb)| ha.cmp(hb).then(ba.cmp(bb)));

    for (_, c_byte) in candidates.iter().rev() {
        let c_id: Hash = [*c_byte; 32];
        let h_c = scope_hash(&c_id, scope_a);

        let Some((_, a_byte)) = candidates.iter().find(|(h, b)| *b != *c_byte && *h < h_c) else {
            continue;
        };
        let a_id: Hash = [*a_byte; 32];

        let b_byte = (0u8..=255)
            .find(|b| *b != *c_byte && *b != *a_byte && scope_hash(&[*b; 32], scope_b) < h_c);
        let Some(b_byte) = b_byte else {
            continue;
        };
        let b_id: Hash = [b_byte; 32];

        return (a_id, b_id, c_id);
    }

    panic!("failed to find stable test ids for blocker ordering");
}

#[test]
fn commit_with_receipt_records_accept_reject_and_matches_snapshot_digests() {
    let entity = make_node_id("tick-receipt-entity");
    let entity_type = make_type_id("entity");
    let payload = encode_motion_atom_payload([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);

    let mut store = GraphStore::default();
    store.insert_node(entity, NodeRecord { ty: entity_type });
    store.set_node_attachment(entity, Some(AttachmentValue::Atom(payload)));

    let mut engine = Engine::new(store, entity);
    engine
        .register_rule(motion_rule())
        .expect("motion rule registers");

    // Register a second rule with a distinct id and name but the same matcher/executor/footprint.
    // This lets us generate two candidates that touch the same node without being de-duped by
    // the scheduler’s last-wins key.
    let rule2_name: &'static str = "motion/update-alt";
    let base = motion_rule();
    let rule2 = RewriteRule {
        id: rule_id(rule2_name),
        name: rule2_name,
        left: warp_core::PatternGraph { nodes: vec![] },
        matcher: base.matcher,
        executor: base.executor,
        compute_footprint: base.compute_footprint,
        factor_mask: base.factor_mask,
        conflict_policy: base.conflict_policy,
        join_fn: base.join_fn,
    };
    engine.register_rule(rule2).expect("alt rule registers");

    let tx: TxId = engine.begin();
    engine
        .apply(tx, MOTION_RULE_NAME, &entity)
        .expect("first apply succeeds");
    engine
        .apply(tx, rule2_name, &entity)
        .expect("second apply succeeds");

    let (snapshot, receipt, patch) = engine.commit_with_receipt(tx).expect("commit_with_receipt");

    let entries = receipt.entries();
    assert_eq!(
        entries.len(),
        2,
        "expected two candidates in the tick receipt"
    );
    assert_eq!(entries[0].disposition, TickReceiptDisposition::Applied);
    assert_eq!(
        entries[1].disposition,
        TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict)
    );
    assert!(
        receipt.blocked_by(0).is_empty(),
        "applied entries should not have blockers"
    );
    assert_eq!(
        receipt.blocked_by(1),
        &[0],
        "the rejected candidate should be blocked by the applied candidate"
    );

    assert_eq!(snapshot.plan_digest, compute_plan_digest(entries));
    assert_eq!(snapshot.rewrites_digest, compute_rewrites_digest(entries));
    assert_eq!(snapshot.decision_digest, receipt.digest());
    assert_eq!(
        snapshot.patch_digest,
        patch.digest(),
        "snapshot should carry the canonical patch digest committed into commit hash v2"
    );
    assert_ne!(
        snapshot.decision_digest,
        warp_core::digest_len0_u64(),
        "non-empty tick receipt should not use the canonical empty digest"
    );
}

#[test]
fn commit_with_receipt_records_multi_blocker_causality() {
    let scope_a = make_node_id("tick-receipt-poset-a");
    let scope_b = other_of(&scope_a);
    assert_ne!(scope_a, scope_b, "expected distinct nodes for the test");

    let ty = make_type_id("entity");
    let mut store = GraphStore::default();
    store.insert_node(scope_a, NodeRecord { ty });
    store.insert_node(scope_b, NodeRecord { ty });

    let mut engine = Engine::new(store, scope_a);

    let warp_id = root_warp_id();
    let scope_a_key = NodeKey {
        warp_id,
        local_id: scope_a,
    };
    let scope_b_key = NodeKey {
        warp_id,
        local_id: scope_b,
    };
    let (id_a, id_b, id_c) = pick_rule_ids_for_blocker_test(&scope_a_key, &scope_b_key);

    const RULE_A: &str = "test/write-scope-a";
    const RULE_B: &str = "test/write-scope-b";
    const RULE_C: &str = "test/write-scope-a-and-b";

    engine
        .register_rule(RewriteRule {
            id: id_a,
            name: RULE_A,
            left: PatternGraph { nodes: vec![] },
            matcher: always_match,
            executor: RuleExecutor::observed(exec_noop),
            compute_footprint: fp_write_scope,
            factor_mask: 1,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        })
        .expect("rule A registers");
    engine
        .register_rule(RewriteRule {
            id: id_b,
            name: RULE_B,
            left: PatternGraph { nodes: vec![] },
            matcher: always_match,
            executor: RuleExecutor::observed(exec_noop),
            compute_footprint: fp_write_scope,
            factor_mask: 1,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        })
        .expect("rule B registers");
    engine
        .register_rule(RewriteRule {
            id: id_c,
            name: RULE_C,
            left: PatternGraph { nodes: vec![] },
            matcher: always_match,
            executor: RuleExecutor::observed(exec_noop),
            compute_footprint: fp_write_scope_and_other,
            factor_mask: 1,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        })
        .expect("rule C registers");

    let tx = engine.begin();
    engine.apply(tx, RULE_A, &scope_a).expect("apply A");
    engine.apply(tx, RULE_B, &scope_b).expect("apply B");
    engine.apply(tx, RULE_C, &scope_a).expect("apply C");

    let (_snapshot, receipt, _patch) = engine.commit_with_receipt(tx).expect("commit_with_receipt");
    let entries = receipt.entries();
    assert_eq!(entries.len(), 3);

    assert_eq!(entries[2].rule_id, id_c, "combined write should sort last");
    assert_eq!(entries[0].disposition, TickReceiptDisposition::Applied);
    assert_eq!(entries[1].disposition, TickReceiptDisposition::Applied);
    assert_eq!(
        entries[2].disposition,
        TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict)
    );

    assert!(receipt.blocked_by(0).is_empty());
    assert!(receipt.blocked_by(1).is_empty());
    assert_eq!(
        receipt.blocked_by(2),
        &[0, 1],
        "combined write should be blocked by both prior applied candidates"
    );
}
