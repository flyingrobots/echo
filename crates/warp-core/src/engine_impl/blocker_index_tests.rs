// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used)] // Test assertions may abort the witness.
//! The blocker index names exactly the blockers the pairwise scan named.
use super::*;
use crate::attachment::AttachmentKey;
use crate::footprint::{pack_port_key, OutgoingEdgeRange};
use crate::ident::{make_warp_id, EdgeKey, NodeKey};
use crate::{EdgeRecord, Footprint, PatternGraph, TickDelta};

/// A small deterministic generator, so a failing seed can be replayed.
struct Draw(u64);

impl Draw {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }

    fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }
}

/// The scan a tick ran before the index: every accepted entry whose
/// footprint conflicts with `candidate`, in ascending order.
fn pairwise(accepted: &[(u32, Footprint)], candidate: &Footprint) -> Vec<u32> {
    accepted
        .iter()
        .filter(|(_, prior)| footprints_conflict(candidate, prior))
        .map(|(index, _)| *index)
        .collect()
}

/// A footprint over a small key space in two warps, so keys collide often,
/// the same local id recurs across warps, and every claim kind appears.
fn random_footprint(draw: &mut Draw) -> Footprint {
    let warps = [make_warp_id("test/index-a"), make_warp_id("test/index-b")];
    let mut footprint = Footprint::default();
    for _ in 0..=draw.below(4) {
        let warp_id = warps[usize::from(draw.chance(2))];
        let slot = draw.below(6);
        let node = make_node_id(&format!("test/index-node-{slot}"));
        let node_key = NodeKey {
            warp_id,
            local_id: node,
        };
        match draw.below(11) {
            0 => footprint.n_write.insert(node_key),
            1 | 2 => footprint.n_read.insert(node_key),
            3 => footprint.e_write.insert(EdgeKey {
                warp_id,
                local_id: make_edge_id(&format!("test/index-edge-{slot}")),
            }),
            4 => footprint.e_read.insert(EdgeKey {
                warp_id,
                local_id: make_edge_id(&format!("test/index-edge-{slot}")),
            }),
            // Range claims hold whether or not any edge exists (empty range).
            5 => footprint.r_write.insert(OutgoingEdgeRange {
                source: node_key,
                edge_type: make_type_id("test/index-range"),
            }),
            6 => footprint.r_read.insert(OutgoingEdgeRange {
                source: node_key,
                edge_type: make_type_id("test/index-range"),
            }),
            7 => footprint
                .a_write
                .insert(AttachmentKey::node_alpha(node_key)),
            8 => footprint.a_read.insert(AttachmentKey::node_alpha(node_key)),
            9 => footprint
                .b_in
                .insert(warp_id, pack_port_key(&node, 0, true)),
            // The same port may appear as input of one entry and output of another.
            _ => footprint
                .b_out
                .insert(warp_id, pack_port_key(&node, 0, true)),
        }
    }
    footprint
}

/// Replays one random tick through the index and returns its rejections.
fn check_index_seed(seed: u64) -> usize {
    let mut draw = Draw::new(seed);
    let mut accepted: Vec<(u32, Footprint)> = Vec::new();
    let mut index: Option<BlockerIndex> = None;
    let mut rejected = 0;
    for entry in 0..=draw.below(30) {
        let entry = u32::try_from(entry).expect("small");
        let footprint = random_footprint(&mut draw);
        let expected = pairwise(&accepted, &footprint);
        if expected.is_empty() {
            if let Some(index) = index.as_mut() {
                index.insert(entry, &footprint);
            }
            accepted.push((entry, footprint));
        } else {
            let index = index.get_or_insert_with(|| {
                let mut index = BlockerIndex::default();
                for (prior, footprint) in &accepted {
                    index.insert(*prior, footprint);
                }
                index
            });
            assert_eq!(
                index.blockers(&footprint),
                expected,
                "seed {seed} entry {entry}"
            );
            rejected += 1;
        }
    }
    rejected
}

#[test]
fn the_index_names_exactly_the_pairwise_blockers() {
    let rejected: usize = (0..2_000).map(check_index_seed).sum();
    assert!(
        rejected > 2_000,
        "only {rejected} rejections across all seeds"
    );
}

#[test]
fn many_accepted_readers_all_block_one_writer() {
    let warp_id = make_warp_id("test/index-a");
    let shared = NodeKey {
        warp_id,
        local_id: make_node_id("test/index-shared"),
    };
    let mut index = BlockerIndex::default();
    for entry in 0..50 {
        let mut reader = Footprint::default();
        reader.n_read.insert(shared);
        index.insert(entry, &reader);
    }
    let mut writer = Footprint::default();
    writer.n_write.insert(shared);
    writer.n_read.insert(shared);
    assert_eq!(index.blockers(&writer), (0..50).collect::<Vec<u32>>());
}

const WIDE: &str = "test/blame-wide";
const NARROW: &str = "test/blame-narrow";
const WRITES: &str = "test/blame-writes";
const READS: &str = "test/blame-reads";

/// Writes its scope, and writes or reads each node its scope points at.
fn wide_footprint(view: GraphView<'_>, scope: &NodeId) -> Footprint {
    let warp_id = view.warp_id();
    let mut footprint = Footprint::default();
    footprint.n_write.insert_with_warp(warp_id, *scope);
    for edge in view.edges_from(scope) {
        if edge.ty == make_type_id(WRITES) {
            footprint.n_write.insert_with_warp(warp_id, edge.to);
        } else if edge.ty == make_type_id(READS) {
            footprint.n_read.insert_with_warp(warp_id, edge.to);
        }
    }
    footprint
}

/// Reads its scope and every node its scope points at.
fn narrow_footprint(view: GraphView<'_>, scope: &NodeId) -> Footprint {
    let warp_id = view.warp_id();
    let mut footprint = Footprint::default();
    footprint.n_read.insert_with_warp(warp_id, *scope);
    for edge in view.edges_from(scope) {
        footprint.n_read.insert_with_warp(warp_id, edge.to);
    }
    footprint
}

fn nothing(_: GraphView<'_>, _: &NodeId, _: &mut TickDelta) {}

fn rule(name: &'static str, footprint: fn(GraphView<'_>, &NodeId) -> Footprint) -> RewriteRule {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"rule:");
    hasher.update(name.as_bytes());
    RewriteRule {
        id: hasher.finalize().into(),
        name,
        left: PatternGraph { nodes: vec![] },
        matcher: |_, _| true,
        executor: RuleExecutor::legacy(nothing),
        compute_footprint: footprint,
        factor_mask: 0,
        conflict_policy: ConflictPolicy::Abort,
        join_fn: None,
    }
}

/// Commits a random contended engine tick and checks every recorded blocker
/// list against the pairwise scan over the tick's footprints.
fn check_engine_seed(seed: u64) -> usize {
    let mut draw = Draw::new(seed);
    let ty = make_type_id("test/blame-node");
    let root = make_node_id("test/blame-root");
    let mut store = GraphStore::default();
    store.insert_node(root, NodeRecord { ty });
    let groups: Vec<NodeId> = (0..=draw.below(5))
        .map(|group| make_node_id(&format!("test/blame-group-{group}")))
        .collect();
    for group in &groups {
        store.insert_node(*group, NodeRecord { ty });
    }
    let entities: Vec<NodeId> = (0..=draw.below(40))
        .map(|entity| make_node_id(&format!("test/blame-entity-{entity}")))
        .collect();
    for (entity_index, entity) in entities.iter().enumerate() {
        store.insert_node(*entity, NodeRecord { ty });
        for edge_index in 0..draw.below(4) {
            let group = groups[usize::try_from(draw.below(groups.len() as u64)).expect("index")];
            let kind = if draw.chance(2) { WRITES } else { READS };
            store.insert_edge(
                *entity,
                EdgeRecord {
                    id: make_edge_id(&format!("test/blame-edge-{entity_index}-{edge_index}")),
                    from: *entity,
                    to: group,
                    ty: make_type_id(kind),
                },
            );
        }
    }
    let mut engine = Engine::new(store, root);
    engine
        .register_rule(rule(WIDE, wide_footprint))
        .expect("wide");
    engine
        .register_rule(rule(NARROW, narrow_footprint))
        .expect("narrow");
    let tx = engine.begin();
    for entity in &entities {
        if !draw.chance(3) {
            assert!(matches!(
                engine.apply(tx, WIDE, entity),
                Ok(ApplyResult::Applied)
            ));
        }
        if draw.chance(3) {
            assert!(matches!(
                engine.apply(tx, NARROW, entity),
                Ok(ApplyResult::Applied)
            ));
        }
    }
    let state_before = engine.state.clone();
    let (_, receipt, _) = engine.commit_with_receipt(tx).expect("the tick commits");
    let mut accepted: Vec<(u32, Footprint)> = Vec::new();
    let mut rejected = 0;
    for (index, entry) in receipt.entries().iter().enumerate() {
        let name = engine.rules_by_id[&entry.rule_id];
        let store = state_before
            .store(&entry.scope.warp_id)
            .expect("the tick's warp");
        let footprint =
            (engine.rules[name].compute_footprint)(GraphView::new(store), &entry.scope.local_id);
        let expected = pairwise(&accepted, &footprint);
        assert_eq!(
            receipt.blocked_by(index),
            expected,
            "seed {seed} entry {index}"
        );
        if entry.disposition == TickReceiptDisposition::Applied {
            assert!(expected.is_empty(), "seed {seed}: applied entry conflicts");
            accepted.push((u32::try_from(index).expect("small"), footprint));
        } else {
            assert!(
                !expected.is_empty(),
                "seed {seed}: a rejection has no blocker"
            );
            rejected += 1;
        }
    }
    rejected
}

#[test]
fn recorded_blockers_equal_the_pairwise_scan_over_random_ticks() {
    let rejected: usize = (0..400).map(check_engine_seed).sum();
    // The generator must actually produce contention, or the check is empty.
    assert!(
        rejected > 400,
        "only {rejected} rejections across all seeds"
    );
}
