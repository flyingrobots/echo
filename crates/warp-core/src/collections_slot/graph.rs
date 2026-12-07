// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Slot state held in an Echo graph (echo#1677). Stub.

use super::{SlotCollection, SlotCommit, SlotPlace, SlotState, SupportKey};
use crate::{GraphStore, WarpId};

/// Committed slot state stored as graph nodes, attachments and edges.
#[derive(Clone, Debug)]
pub struct GraphState {
    graph: GraphStore,
}

impl GraphState {
    /// An empty slot state in a new graph for `warp_id`.
    #[must_use]
    pub fn new(warp_id: WarpId) -> Self {
        Self {
            graph: GraphStore::new(warp_id),
        }
    }

    /// The graph that holds the state.
    #[must_use]
    pub const fn graph(&self) -> &GraphStore {
        &self.graph
    }
}

impl SlotState for GraphState {
    fn snapshot(&self) -> u64 {
        0
    }
    fn value(&self, _place: &SlotPlace) -> Option<Vec<u8>> {
        None
    }
    fn version(&self, _key: &SupportKey) -> u64 {
        0
    }
    fn members(&self, _collection: &SlotCollection) -> Vec<SlotPlace> {
        Vec::new()
    }
    fn children(&self, _owner: &SlotPlace) -> Vec<SlotPlace> {
        Vec::new()
    }
    fn commit(&mut self, _commit: &SlotCommit) {}
}
