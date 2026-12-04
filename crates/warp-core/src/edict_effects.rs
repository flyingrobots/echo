// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Authored-effect preparation, private recording reads and current effect program preparation.
//!
//! Current publications and effect invocations can be prepared, and the runtime
//! owner can admit package policy and retain/install its catalog evidence. None
//! of those package crossings grants invocation rights or enables effect execution.
//! The common owner invocation API separately checks grants and exact parents.
//! Private frames bind immutable runtime frontiers, typed read laws and shared
//! logical meters. Private ordered read/let/require evaluation uses those frames.
//! Five mutation instructions buffer intents without modifying the frontier.
//! The runtime owner can validate mutations and derive a counterfactual patch at
//! one exact full parent. Physical arena guarantees, scheduler integration and
//! Action/receipt/WAL decision recovery remain unfinished.
mod compiled_program;
mod execution;
mod failure_names;
mod imported_types;
mod intrinsic_contract;
mod intrinsic_names;
mod lowering_relation;
mod mutations;
mod source_modules;
#[cfg(feature = "trusted_runtime")]
pub(crate) use mutations::staged_proposal_digest;
pub use mutations::EffectMutation;
mod package;
mod program_refusal;
pub use program_refusal::EffectProgramRefusal;
mod runtime_abi;
pub use package::{EffectPackageError, EffectProgram};

/// The typing certificate (`echo.typing-certificate/v1`, ruling C020) that
/// the shared judgment records for compiler-produced effect-program bytes,
/// as canonical CBOR: what a package carries beside `compiled_program`.
///
/// This is the recording judgment, for tools and tests that assemble
/// packages; admission never records, it checks (#1241).
///
/// # Errors
/// Any refusal of the compiled program or of the judgment.
pub fn typing_certificate(
    compiled_program: &[u8],
) -> Result<Vec<u8>, crate::edict_pure::EvaluationError> {
    compiled_program::CompiledProgram::parse(compiled_program)?.certify()
}

/// The node budget the recording pass of [`typing_certificate`] spends on
/// `compiled_program`: the judgment's spend, refused attempts included, plus
/// typing the declared names. An exact measure for tests that compare costs.
///
/// # Errors
/// As [`typing_certificate`].
pub fn typing_certificate_spend(
    compiled_program: &[u8],
) -> Result<usize, crate::edict_pure::EvaluationError> {
    compiled_program::CompiledProgram::parse(compiled_program)?
        .certify_spending()
        .map(|(_, spent)| spent)
}
mod completion;
#[cfg(feature = "trusted_runtime")]
pub(crate) mod derive;
#[cfg(feature = "trusted_runtime")]
pub use derive::{DerivedEffectPatch, EffectDerivationError, EffectDerivationKind};
mod frame;
pub use completion::{CompletedEffectEvaluation, EffectCompletionError};
mod read_image;
pub use read_image::{
    EffectEdgePairRow, EffectReadImageError, EffectReadRow, EffectReadSetImage, EffectReadSetView,
    EffectSlotRow,
};
mod schema;
pub use schema::{EffectGraphSchema, EffectGraphSchemaError, EffectNodeAddressing};
mod keys;
mod profile;
pub use keys::{
    DeclaredEffectKeys, EffectKeyClass, EffectKeyCoverageError, EffectKeyDeclaration,
    EffectKeyError, EffectKeyMode, EffectKeyPath, EFFECT_KEY_BYTES_LIMIT_V1,
    EFFECT_KEY_INPUT_PATH_LIMIT_V1, EFFECT_KEY_TEMPLATE_LIMIT_V1,
};
pub use profile::{
    EffectBoundV1, EffectProfileV1, EFFECT_PROFILE_ID_V1, EFFECT_PROFILE_TARIFFS_V1,
};
mod law;
mod typed_reads;
pub use law::{EffectFootprintLaw, EffectLawError};
pub use typed_reads::TypedNodeRead;
mod graph_reads;
mod node_reads;
pub use frame::{EffectEvaluationFrame, EffectFrameError, EffectFrameSetupError};
pub(crate) use node_reads::{NodeAperture, RecordedNodeAccess};

use crate::edict_pure::evaluate::Meter;
use std::collections::{BTreeMap, BTreeSet};

use crate::echo_operation::EchoOperationBudgetMeterV1;
use crate::edict_read::ReadBasis;
use crate::{
    EchoOperationBudgetV1, EdgeRecord, Footprint, OutgoingEdgeRange, SlotId, SlotReading, TypeId,
    WorldlineFrontier,
};

/// Maximum declared value-storage reservation for this read primitive.
///
/// This is a deterministic logical storage ceiling, not an OS memory limit.
pub const EFFECT_READ_STORAGE_CEILING_V1: u64 = 16 * 1024 * 1024;
/// Maximum declared cumulative logical allocation of one authored effect
/// program: 256 MiB.
///
/// This is the owner's allowance of 2026-11-19, set exactly by the ruling on
/// flyingrobots/echo#1123. It counts cumulative logical allocation
/// (flyingrobots/amblicit#328), not peak memory, and is separate from the
/// 16 MiB ceiling on one stored or read value ([`EFFECT_READ_STORAGE_CEILING_V1`])
/// and from the provider component's memory limit. Exhaustion stays a
/// deterministic budget refusal.
pub const EFFECT_ALLOCATION_CEILING_V1: u64 = 256 * 1024 * 1024;
/// Maximum delegated step budget of one authored effect frame: 2^29.
///
/// Set by the ruling on flyingrobots/echo#1123: the next power of two at or
/// above the verified static minimum of the authored rope's ReplaceRange.
pub const EFFECT_STEP_CEILING_V1: u64 = 1 << 29;
/// Maximum emitted effects per whole authored operation, whether or not they write.
pub const EFFECT_COUNT_CEILING_V1: usize = 1024;
const OBSERVATION_STORAGE_BYTES: u64 = 128;
const EDGE_RECORD_STORAGE_BYTES: u64 = 128;

/// Invalid trusted-host preparation, before any read is evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EffectReadSetupError {
    /// The declared reservation exceeds [`EFFECT_ALLOCATION_CEILING_V1`].
    #[error("declared allocation exceeds the authored-effect ceiling")]
    AllocationLimitTooLarge,
}

/// A read failure, without an Action outcome or any mutation authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EffectRangeReadError {
    /// A resolved type or distinct read count is outside the selected read law.
    #[error("range edge type is outside the footprint law")]
    FootprintLawViolation,
    /// No authorized root-to-target portal chain reaches the requested warp.
    #[error("requested warp is unreachable from the bound root")]
    UnreachableWarp,
    /// Read work, I/O or storage cannot fit within the remaining limits.
    #[error("range read exceeds its budget")]
    BudgetExceeded,
    /// Host storage could not be provisioned despite a successful reservation.
    ///
    /// This is a host fault. It must never become an Action obstruction or a
    /// retained decision; an integrating host must stop the evaluation.
    #[error("host could not provision reserved read storage")]
    HostAllocationFailed,
}

/// Immutable frontier plus an owned, runtime-recorded dependency transcript.
///
/// Reads resolve by full WARP/source/type keys, including unreachable records.
/// The caller cannot supply or alter the transcript. Values are host-owned
/// materializations; this API does not claim a bounded interpreter arena.
#[derive(Debug, Clone)]
pub struct EffectRangeReadSession<'a> {
    frontier: &'a WorldlineFrontier,
    basis: ReadBasis,
    allowed_types: BTreeSet<TypeId>,
    max_range_edges: u64,
    meter: EchoOperationBudgetMeterV1,
    max_allocated_bytes: u64,
    allocated_bytes: u64,
    readings: BTreeMap<SlotId, SlotReading>,
    footprint: Footprint,
    law: Option<EffectFootprintLaw>,
    authorized_reads: BTreeSet<(SlotId, TypeId)>,
    validated_warps: BTreeSet<crate::WarpId>,
    /// Length of every present source bucket whose size decided a recorded
    /// read's bound or charge, whether the read then scanned it or refused it
    /// unscanned. The read
    /// image witnesses each on its source node row; the node's observation
    /// reservation covers it.
    observed_buckets: BTreeMap<crate::NodeKey, u64>,
}

impl<'a> EffectRangeReadSession<'a> {
    /// Prepares a trusted-host view, hashing the real frontier and indexing policy.
    ///
    /// This setup cost precedes the read budget; the immutable borrow binds all
    /// subsequent observations to the same state. This is not package admission.
    #[must_use]
    pub fn new(
        frontier: &'a WorldlineFrontier,
        allowed_types: &[TypeId],
        max_range_edges: u64,
        budget: EchoOperationBudgetV1,
    ) -> Self {
        Self::prepare(
            frontier,
            allowed_types,
            max_range_edges,
            budget,
            EFFECT_ALLOCATION_CEILING_V1,
        )
    }

    /// Prepares a view with an explicit cumulative allocation reservation.
    ///
    /// # Errors
    ///
    /// Refuses a declaration above the fixed ceiling before preparing the basis.
    pub fn with_allocation_limit(
        frontier: &'a WorldlineFrontier,
        allowed_types: &[TypeId],
        max_range_edges: u64,
        budget: EchoOperationBudgetV1,
        max_allocated_bytes: u64,
    ) -> Result<Self, EffectReadSetupError> {
        if max_allocated_bytes > EFFECT_ALLOCATION_CEILING_V1 {
            return Err(EffectReadSetupError::AllocationLimitTooLarge);
        }
        Ok(Self::prepare(
            frontier,
            allowed_types,
            max_range_edges,
            budget,
            max_allocated_bytes,
        ))
    }

    fn prepare(
        frontier: &'a WorldlineFrontier,
        allowed_types: &[TypeId],
        max_range_edges: u64,
        budget: EchoOperationBudgetV1,
        max_allocated_bytes: u64,
    ) -> Self {
        Self {
            frontier,
            basis: ReadBasis::at(frontier),
            allowed_types: allowed_types.iter().copied().collect(),
            max_range_edges,
            meter: EchoOperationBudgetMeterV1::new(budget),
            max_allocated_bytes,
            allocated_bytes: 0,
            readings: BTreeMap::new(),
            footprint: Footprint::default(),
            law: None,
            authorized_reads: BTreeSet::new(),
            validated_warps: BTreeSet::new(),
            observed_buckets: BTreeMap::new(),
        }
    }

    /// Resolves a typed outgoing range after authorizing and precharging its scan.
    ///
    /// Source presence costs one step and 64 read bytes, present or absent.
    /// Every edge in the entire source bucket then costs one step and 64 read
    /// bytes, including nonmatching types. A failed charge is never added.
    /// Source absence is distinct from a present source with no matching edges.
    ///
    /// # Errors
    ///
    /// A forbidden type is refused before state lookup or charging. A scan that
    /// exceeds the whole-bucket limit or remaining budget is refused before any
    /// edge is inspected; its already-resolved node dependency remains visible.
    /// Storage and I/O reservations are atomic. Host allocation failure is
    /// separately reported as a host fault, never as budget exhaustion.
    pub fn read(
        &mut self,
        range: OutgoingEdgeRange,
    ) -> Result<Option<Vec<EdgeRecord>>, EffectRangeReadError> {
        self.read_with_meter(range, None)
    }

    fn read_with_meter(
        &mut self,
        range: OutgoingEdgeRange,
        shared: Option<&mut Meter>,
    ) -> Result<Option<Vec<EdgeRecord>>, EffectRangeReadError> {
        self.read_range_inner(range, shared, None)
    }

    fn read_range_inner(
        &mut self,
        range: OutgoingEdgeRange,
        mut shared: Option<&mut Meter>,
        absent_type: Option<TypeId>,
    ) -> Result<Option<Vec<EdgeRecord>>, EffectRangeReadError> {
        if !self.allowed_types.contains(&range.edge_type) {
            return Err(EffectRangeReadError::FootprintLawViolation);
        }
        if absent_type.is_some() {
            let law = self
                .law
                .as_ref()
                .ok_or(EffectRangeReadError::FootprintLawViolation)?;
            if !law.ranges.contains(&range.edge_type) {
                return Err(EffectRangeReadError::FootprintLawViolation);
            }
            self.reachable(
                range.source.warp_id,
                shared
                    .as_deref_mut()
                    .ok_or(EffectRangeReadError::FootprintLawViolation)?,
            )?;
        }
        if !self.charge(1, 64, OBSERVATION_STORAGE_BYTES, shared.as_deref_mut()) {
            return Err(EffectRangeReadError::BudgetExceeded);
        }
        let frontier = self.frontier;
        let store = frontier.state().store(&range.source.warp_id);
        let node = store.and_then(|store| store.node(&range.source.local_id));
        if let Some(absent_type) = absent_type {
            self.authorize(
                SlotId::Node(range.source),
                node.map_or(absent_type, |node| node.ty),
                typed_reads::ReadPermission::Node,
                shared
                    .as_deref_mut()
                    .ok_or(EffectRangeReadError::FootprintLawViolation)?,
            )?;
        }
        self.readings
            .insert(SlotId::Node(range.source), SlotReading::Node(node.cloned()));
        self.footprint.n_read.insert(range.source);
        let bucket = store
            .filter(|_| node.is_some())
            .map(|store| store.edges_from(&range.source.local_id));
        let capacity = bucket.as_ref().map_or(0, ExactSizeIterator::len);
        let count = u64::try_from(capacity).map_err(|_| EffectRangeReadError::BudgetExceeded)?;
        if bucket.is_some() {
            // The length decides the bound and the charge below, so it is
            // witnessed whether the scan then proceeds or is refused.
            self.observed_buckets.insert(range.source, count);
        }
        let bytes = count
            .checked_mul(64)
            .ok_or(EffectRangeReadError::BudgetExceeded)?;
        let storage = count
            .checked_mul(2 * EDGE_RECORD_STORAGE_BYTES)
            .and_then(|rows| rows.checked_add(OBSERVATION_STORAGE_BYTES))
            .ok_or(EffectRangeReadError::BudgetExceeded)?;
        let limit = self
            .law
            .as_ref()
            .filter(|_| absent_type.is_some())
            .map_or(self.max_range_edges, |law| {
                self.max_range_edges.min(law.max_range_edges)
            });
        if count > limit || !self.charge(count, bytes, storage, shared.as_deref_mut()) {
            return Err(EffectRangeReadError::BudgetExceeded);
        }
        if absent_type.is_some() {
            self.retain_authorization(
                SlotId::OutgoingEdges(range),
                TypeId([0; 32]),
                shared.ok_or(EffectRangeReadError::FootprintLawViolation)?,
            )?;
        }
        let (value, observed) = if let Some(bucket) = bucket {
            // Provision both worst-case row buffers before inspecting any edge.
            // Host inability to provide these bytes is not a semantic refusal.
            let mut rows = Vec::new();
            rows.try_reserve_exact(capacity)
                .map_err(|_| EffectRangeReadError::HostAllocationFailed)?;
            let mut observed = Vec::new();
            observed
                .try_reserve_exact(capacity)
                .map_err(|_| EffectRangeReadError::HostAllocationFailed)?;
            rows.extend(bucket.filter(|edge| edge.ty == range.edge_type).cloned());
            // Edge IDs are unique; unstable sorting is canonical and allocates
            // no additional temporary buffer.
            rows.sort_unstable_by_key(|edge| edge.id);
            observed.extend_from_slice(&rows);
            (Some(rows), Some(observed))
        } else {
            (None, None)
        };
        self.readings.insert(
            SlotId::OutgoingEdges(range),
            SlotReading::OutgoingEdges(observed),
        );
        self.footprint.r_read.insert(range);
        Ok(value)
    }

    fn charge(
        &mut self,
        steps: u64,
        read_bytes: u64,
        storage: u64,
        shared: Option<&mut Meter>,
    ) -> bool {
        let Some(allocated) = self.allocated_bytes.checked_add(storage) else {
            return false;
        };
        let mut meter = self.meter;
        if allocated > self.max_allocated_bytes || !meter.charge(steps, read_bytes, 0) {
            return false;
        }
        if let Some(shared) = shared {
            let mut candidate = *shared;
            if candidate.charge_steps(steps).is_err() || candidate.allocate(storage).is_err() {
                return false;
            }
            *shared = candidate;
        }
        self.meter = meter;
        self.allocated_bytes = allocated;
        true
    }

    /// Cumulative reserved value storage, including both worst-case row buffers.
    ///
    /// Each node/range observation reserves 128 logical bytes. Each bucket edge
    /// reserves 128 bytes in each of the returned and recorded row buffers,
    /// including nonmatching edges. Index/allocator overhead and trusted-host
    /// preparation are separate; this is not a complete interpreter arena.
    #[must_use]
    pub const fn allocated_bytes(&self) -> u64 {
        self.allocated_bytes
    }

    /// Reading coordinate computed from the borrowed frontier during preparation.
    ///
    /// This is not the complete commit-parent basis: its state root covers the
    /// reachable graph, while by-key reads may observe unreachable records.
    /// Admission must separately bind the writer head and commit identity.
    #[must_use]
    pub const fn basis(&self) -> ReadBasis {
        self.basis
    }

    /// Successful charges, including reads resolved before a later refusal.
    #[must_use]
    pub const fn consumed(&self) -> EchoOperationBudgetV1 {
        self.meter.consumed()
    }

    /// Real values observed at this basis, including absence and empty ranges.
    #[must_use]
    pub const fn readings(&self) -> &BTreeMap<SlotId, SlotReading> {
        &self.readings
    }

    /// Runtime-derived read claims. No writes or application claims are inserted.
    #[must_use]
    pub const fn footprint(&self) -> &Footprint {
        &self.footprint
    }
}
