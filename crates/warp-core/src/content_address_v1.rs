// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `ContentAddressV1`: the identities Echo admits for authored graph effects.
//!
//! This module is Echo's typed face of identity law `1`; its single
//! implementation is `echo_edict_pure::content_address`. Effect
//! admission recomputes every id a proposal creates with it, and authored
//! programs will compute the same ids through Echo's pure identity intrinsics.
//! Every value below is part of the law: changing any of them is a new law.
//!
//! Every hash is BLAKE3 over the listed fields, concatenated with no separators.
//! Ids, warps and type ids are their 32 raw bytes; lengths and counts are
//! unsigned 64-bit little-endian.
//!
//! - **Attachment digest** of an atom: [`ATTACHMENT_VALUE_DOMAIN`] (with its NUL
//!   terminator), the tag byte [`ATOM_ATTACHMENT_TAG`], the atom type id, the
//!   atom's byte length, then the atom bytes.
//! - **Content node id:** [`NODE_ID_DOMAIN`], the warp id, the node type id, the
//!   attachment digest of its atom, the number of outgoing edges, then for each
//!   outgoing edge in ascending byte order of (edge type id, target node id)
//!   the edge type id followed by the target node id.
//! - **Content edge id** (an edge whose source is a content node):
//!   [`CONTENT_EDGE_ID_DOMAIN`], the warp id, the source node id, the edge type
//!   id, the target node id.
//! - **Slot edge id** (an edge whose source is a mutable node):
//!   [`SLOT_EDGE_ID_DOMAIN`], the warp id, the source node id, the edge type id.
//!   The target is not part of it, so retargeting the slot keeps its id.
//!
//! **Duplicate outgoing edges.** A content node's outgoing edges are a set:
//! two edges with the same (edge type, target) from one content node would
//! have the same content edge id, which admission refuses as a duplicate
//! effect target. [`content_node_id`] therefore refuses a duplicate tuple
//! instead of hashing or silently dropping it, so it never names an edge set
//! admission could not accept. One edge type to several targets, or several
//! edge types to one target, are distinct edges.
//!
//! The law has no edge-count ceiling. Authoring interfaces may impose their
//! own; this module does not.
use crate::{EdgeId, Hash, NodeId, TypeId, WarpId};
use echo_edict_pure::content_address as law;
pub use law::{
    ATOM_ATTACHMENT_TAG, ATTACHMENT_VALUE_DOMAIN, CONTENT_EDGE_ID_DOMAIN, DESCEND_ATTACHMENT_TAG,
    NODE_ID_DOMAIN, SLOT_EDGE_ID_DOMAIN,
};


/// One outgoing edge of a content node, as it enters the node's identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutgoingEdge {
    /// The edge's type id.
    pub edge_type: TypeId,
    /// The edge's target node id.
    pub to: NodeId,
}

/// Inputs that name no content node admission could accept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentAddressError {
    /// The same (edge type, target) appears more than once.
    DuplicateOutgoingEdge {
        /// The repeated edge type id.
        edge_type: TypeId,
        /// The repeated target node id.
        to: NodeId,
    },
}

/// The attachment value digest of an atom.
#[must_use]
pub fn attachment_digest(atom_type: TypeId, atom_bytes: &[u8]) -> Hash {
    law::attachment_digest(atom_type.0, atom_bytes)
}

/// The attachment value digest of a descended warp, used by read evidence.
#[must_use]
pub fn descend_attachment_digest(warp: WarpId) -> Hash {
    law::descend_attachment_digest(warp.0)
}

/// The content address of a node with this atom and complete outgoing edge
/// set, in any order.
///
/// # Errors
///
/// [`ContentAddressError::DuplicateOutgoingEdge`] when two edges share an
/// (edge type, target).
pub fn content_node_id(
    warp: WarpId,
    node_type: TypeId,
    atom_type: TypeId,
    atom_bytes: &[u8],
    outgoing: &[OutgoingEdge],
) -> Result<NodeId, ContentAddressError> {
    let raw: Vec<law::OutgoingEdge> = outgoing
        .iter()
        .map(|edge| law::OutgoingEdge {
            edge_type: edge.edge_type.0,
            to: edge.to.0,
        })
        .collect();
    law::content_node_id(warp.0, node_type.0, atom_type.0, atom_bytes, &raw)
        .map(NodeId)
        .map_err(
            |law::ContentAddressError::DuplicateOutgoingEdge { edge_type, to }| {
                ContentAddressError::DuplicateOutgoingEdge {
                    edge_type: TypeId(edge_type),
                    to: NodeId(to),
                }
            },
        )
}

/// The id of an edge whose source is a content node.
#[must_use]
pub fn content_edge_id(warp: WarpId, from: NodeId, edge_type: TypeId, to: NodeId) -> EdgeId {
    EdgeId(law::content_edge_id(warp.0, from.0, edge_type.0, to.0))
}

/// The id of an edge whose source is a mutable node; it names the slot, not
/// the target.
#[must_use]
pub fn slot_edge_id(warp: WarpId, from: NodeId, edge_type: TypeId) -> EdgeId {
    EdgeId(law::slot_edge_id(warp.0, from.0, edge_type.0))
}
