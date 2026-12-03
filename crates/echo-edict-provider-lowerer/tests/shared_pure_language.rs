// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer links Echo's pure Core language, `echo-edict-pure`, the same
//! crate `warp-core` re-exports as `edict_pure` (flyingrobots/echo#1245).
//!
//! Oracle: `warp-core::content_address_v1`, Echo's typed face of identity
//! law `1`, and the crate's raw implementation give the same ids.
use warp_core::{content_address_v1 as typed, NodeId, TypeId, WarpId};

#[test]
fn the_lowerer_and_warp_core_share_one_identity_law() {
    let (warp, node_type, atom_type, to) = ([1; 32], [2; 32], [3; 32], [4; 32]);
    let raw = echo_edict_pure::content_address::content_node_id(
        warp,
        node_type,
        atom_type,
        b"atom",
        &[echo_edict_pure::content_address::OutgoingEdge {
            edge_type: atom_type,
            to,
        }],
    );
    let echo = typed::content_node_id(
        WarpId(warp),
        TypeId(node_type),
        TypeId(atom_type),
        b"atom",
        &[typed::OutgoingEdge {
            edge_type: TypeId(atom_type),
            to: NodeId(to),
        }],
    )
    .map(|id| id.0);
    assert_eq!(raw.ok(), echo.ok());
}
