// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Core rewrite engine implementation.
use std::collections::{BTreeMap, BTreeSet};

use blake3::Hasher;
use thiserror::Error;

use crate::attachment::{AttachmentKey, AttachmentValue};
#[cfg(feature = "native_rule_bootstrap")]
use crate::contract_registry::{
    prepare_installed_contract_package, ContractMutationHandler, InstalledContractPackage,
    InstalledContractPackageError,
};
use crate::contract_registry::{InstalledContractPackageId, InstalledContractPackageRecord};
use crate::echo_operation::{
    restore_operation_catalog_entry, EchoOperationInstallationErrorV1, EchoOperationPackageIdV1,
    InstalledEchoOperation,
};
use crate::execution_evidence::ExecutionFootprintEvidence;
use crate::graph::GraphStore;
use crate::graph_view::GraphView;
use crate::head_inbox::{IngressEnvelope, IngressPayload, IntentKind};
use crate::ident::{
    make_edge_id, make_node_id, make_type_id, CompactRuleId, Hash, NodeId, NodeKey, WarpId,
};
use crate::inbox::{INBOX_EVENT_TYPE, INBOX_PATH, INTENT_ATTACHMENT_TYPE, PENDING_EDGE_TYPE};
use crate::materialization::{ChannelConflict, FinalizedChannel, MaterializationBus};
use crate::observation::ContractQueryObserver;
#[cfg(any(test, feature = "delta_validate"))]
use crate::parallel::merge_deltas;
use crate::parallel::{build_work_units, execute_work_queue, ExecItem, WorkerResult, NUM_SHARDS};
#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
use crate::provider_contract::{
    prepare_installed_provider_contract_package_v1, InstalledProviderContractPackageIdV1,
    InstalledProviderContractPackageRecordV1, ProviderContractInstallationError,
    ProviderContractInstallationErrorKind, ProviderPackageReferenceV1,
};
use crate::receipt::{
    TickReceipt, TickReceiptDisposition, TickReceiptEntry, TickReceiptRejection,
    TickSubmissionAttribution, TickSubmissionDecision,
};
use crate::record::NodeRecord;
use crate::rule::{ConflictPolicy, RewriteRule, RuleExecutor};
use crate::scheduler::{DeterministicScheduler, PendingRewrite, RewritePhase, SchedulerKind};
use crate::snapshot::{compute_commit_hash_v2, compute_state_root, Snapshot};
use crate::telemetry::{NullTelemetrySink, TelemetrySink};
use crate::tick_delta::OpOrigin;
use crate::tick_patch::{SlotId, TickCommitStatus, WarpOp, WarpTickPatchV1};
use crate::tx::TxId;
use crate::warp_state::{WarpInstance, WarpState};
use crate::worldline_state::WorldlineState;
use crate::ContractInverseHandler;

#[cfg(test)]
#[path = "engine_impl/blocker_index_tests.rs"]
mod blocker_index_tests;
#[cfg(test)]
#[path = "engine_impl/overlap_slot_tests.rs"]
mod overlap_slot_tests;
#[cfg(test)]
#[path = "engine_impl/range_tests.rs"]
mod range_tests;
use std::sync::Arc;

const RUNTIME_INGRESS_EVENT_TYPE: &str = "runtime/ingress/event";
const RUNTIME_INGRESS_KIND_EDGE_TYPE: &str = "runtime/ingress/intent_kind";
const RUNTIME_INGRESS_KIND_NODE_TYPE: &str = "runtime/ingress/intent_kind_node";

/// Outcome of calling [`Engine::apply`].
///
/// This is a *match-status* indicator, not a `Result<_, ApplyError>` type alias.
/// `ApplyResult` tells the caller whether the rewrite rule's pattern matched the
/// given scope, independent of any storage-level errors (which are reported via
/// [`EngineError`]).
#[derive(Debug)]
pub enum ApplyResult {
    /// The rewrite matched and was enqueued for execution.
    Applied,
    /// The rewrite did not match the provided scope.
    NoMatch,
}

/// Result of calling [`Engine::ingest_intent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestDisposition {
    /// The intent was already present in the ledger (idempotent retry).
    Duplicate {
        /// Content hash of the canonical intent bytes (`intent_id = H(intent_bytes)`).
        intent_id: Hash,
    },
    /// The intent was accepted and added to the pending inbox set.
    Accepted {
        /// Content hash of the canonical intent bytes (`intent_id = H(intent_bytes)`).
        intent_id: Hash,
    },
}

/// Result of calling [`Engine::dispatch_next_intent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchDisposition {
    /// No pending intent was present in the inbox.
    NoPending,
    /// A pending intent was consumed (pending edge removed).
    ///
    /// `handler_matched` indicates whether a `cmd/*` rule matched the intent in this tick.
    Consumed {
        /// Content hash of the canonical intent bytes (`intent_id = H(intent_bytes)`).
        intent_id: Hash,
        /// Whether a command handler (`cmd/*`) matched and was enqueued.
        handler_matched: bool,
    },
}

/// Result of committing admitted ingress against a worldline frontier state.
#[derive(Debug, Clone)]
pub struct CommitOutcome {
    /// Snapshot after the commit.
    pub snapshot: Snapshot,
    /// Tick receipt emitted by the commit.
    pub receipt: TickReceipt,
    /// Tick patch emitted by the commit.
    pub patch: WarpTickPatchV1,
}

/// Errors emitted by the engine.
#[derive(Debug, Error)]
pub enum EngineError {
    /// The supplied transaction identifier did not exist or was already closed.
    #[error("transaction not active")]
    UnknownTx,
    /// A rule was requested that has not been registered with the engine.
    #[error("rule not registered: {0}")]
    UnknownRule(String),
    /// Attempted to register a rule with a duplicate name.
    #[error("duplicate rule name: {0}")]
    DuplicateRuleName(&'static str),
    /// Attempted to register a rule with a duplicate ID.
    #[error("duplicate rule id: {0:?}")]
    DuplicateRuleId(Hash),
    /// Attempted to register a contract query observer for a duplicate query id.
    #[error("duplicate contract query observer for query id: {0}")]
    DuplicateContractQueryObserver(u32),
    /// Attempted to register an operation identifier already owned by a provider package.
    #[error("operation id already owned by provider package: {0}")]
    ProviderOperationConflict(u32),
    /// Conflict policy Join requires a join function.
    #[error("missing join function for ConflictPolicy::Join")]
    MissingJoinFn,
    /// Internal invariant violated (engine state corruption).
    #[error("internal invariant violated: {0}")]
    InternalCorruption(&'static str),
    /// Attempted to access a warp instance that does not exist.
    #[error("unknown warp instance: {0:?}")]
    UnknownWarp(WarpId),
    /// Tick index is out of bounds (exceeds ledger length).
    #[error("tick index {0} exceeds ledger length {1}")]
    InvalidTickIndex(usize, usize),
    /// A runtime commit's decisions do not match its admitted submissions
    /// exactly, so the tick cannot be sealed with complete attribution (#873).
    #[error("tick attribution does not account for the admitted submissions: {0}")]
    TickAttributionMismatch(&'static str),
    /// A runtime commit built a malformed attribution section.
    #[error(transparent)]
    InvalidTickAttribution(#[from] crate::receipt::TickAttributionError),
}

// ============================================================================
// Engine Builder
// ============================================================================

/// Source for building an engine from a fresh [`GraphStore`].
pub struct FreshStore {
    store: GraphStore,
    root: NodeId,
}

/// Source for building an engine from an existing [`WarpState`].
pub struct ExistingState {
    state: WarpState,
    root: NodeKey,
}

/// Returns the deterministic default worker count for parallel execution.
///
/// Callers that want parallel execution must choose it explicitly with
/// [`EngineBuilder::workers`] or the `with_*_and_workers` constructors. The
/// default path must not read ambient host state.
const fn default_worker_count() -> usize {
    1
}

/// Fluent builder for constructing [`Engine`] instances.
///
/// Use [`EngineBuilder::new`] to start from a fresh [`GraphStore`], or
/// [`EngineBuilder::from_state`] to start from an existing [`WarpState`].
///
/// # Example
///
/// ```rust
/// use warp_core::{
///     make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord, SchedulerKind,
/// };
///
/// let mut store = GraphStore::default();
/// let root = make_node_id("root");
/// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
///
/// let _engine = EngineBuilder::new(store, root)
///     .scheduler(SchedulerKind::Radix)
///     .policy_id(42)
///     .build();
/// ```
///
/// # Dependency Injection
///
/// For testing or custom configurations, you can inject a pre-configured
/// [`MaterializationBus`]:
///
/// ```rust
/// use warp_core::{make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord};
/// use warp_core::materialization::{make_channel_id, ChannelPolicy, MaterializationBus};
///
/// let mut store = GraphStore::default();
/// let root = make_node_id("root");
/// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
///
/// let ch = make_channel_id("demo:ch");
/// let mut bus = MaterializationBus::new();
/// bus.register_channel(ch, ChannelPolicy::StrictSingle);
///
/// let _engine = EngineBuilder::new(store, root)
///     .with_materialization_bus(bus)
///     .build();
/// ```
pub struct EngineBuilder<Source> {
    source: Source,
    scheduler: SchedulerKind,
    policy_id: u32,
    worker_count: usize,
    telemetry: Option<Arc<dyn TelemetrySink>>,
    bus: Option<MaterializationBus>,
}

impl EngineBuilder<FreshStore> {
    /// Creates a builder for a new engine with the given store and root node.
    ///
    /// Defaults:
    /// - Scheduler: [`SchedulerKind::Radix`]
    /// - Policy ID: [`crate::POLICY_ID_NO_POLICY_V0`]
    /// - Worker count: deterministic serial default (`1`)
    /// - Telemetry: [`NullTelemetrySink`]
    /// - `MaterializationBus`: A fresh bus with no pre-registered channels
    pub fn new(store: GraphStore, root: NodeId) -> Self {
        Self {
            source: FreshStore { store, root },
            scheduler: SchedulerKind::Radix,
            policy_id: crate::POLICY_ID_NO_POLICY_V0,
            worker_count: default_worker_count(),
            telemetry: None,
            bus: None,
        }
    }

    /// Builds the engine. This operation is infallible for fresh stores.
    #[must_use]
    pub fn build(self) -> Engine {
        let telemetry = self
            .telemetry
            .unwrap_or_else(|| Arc::new(NullTelemetrySink));
        let bus = self.bus.unwrap_or_default();
        Engine::with_telemetry_bus_and_workers(
            self.source.store,
            self.source.root,
            self.scheduler,
            self.policy_id,
            telemetry,
            bus,
            self.worker_count,
        )
    }
}

impl EngineBuilder<ExistingState> {
    /// Creates a builder for an engine from an existing [`WarpState`].
    ///
    /// Defaults:
    /// - Scheduler: [`SchedulerKind::Radix`]
    /// - Policy ID: [`crate::POLICY_ID_NO_POLICY_V0`]
    /// - Worker count: deterministic serial default (`1`)
    /// - Telemetry: [`NullTelemetrySink`]
    /// - `MaterializationBus`: A fresh bus with no pre-registered channels
    pub fn from_state(state: WarpState, root: NodeKey) -> Self {
        Self {
            source: ExistingState { state, root },
            scheduler: SchedulerKind::Radix,
            policy_id: crate::POLICY_ID_NO_POLICY_V0,
            worker_count: default_worker_count(),
            telemetry: None,
            bus: None,
        }
    }

    /// Builds the engine.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::UnknownWarp`] if the root warp instance is missing.
    /// Returns [`EngineError::InternalCorruption`] if the root is invalid.
    pub fn build(self) -> Result<Engine, EngineError> {
        let telemetry = self
            .telemetry
            .unwrap_or_else(|| Arc::new(NullTelemetrySink));
        let bus = self.bus.unwrap_or_default();
        Engine::with_state_telemetry_bus_and_workers(
            self.source.state,
            self.source.root,
            self.scheduler,
            self.policy_id,
            telemetry,
            bus,
            self.worker_count,
        )
    }
}

impl<S> EngineBuilder<S> {
    /// Sets the scheduler variant.
    #[must_use]
    pub fn scheduler(mut self, kind: SchedulerKind) -> Self {
        self.scheduler = kind;
        self
    }

    /// Sets the policy identifier.
    ///
    /// The policy ID is committed into `patch_digest` and `commit_id` v2.
    #[must_use]
    pub fn policy_id(mut self, id: u32) -> Self {
        self.policy_id = id;
        self
    }

    /// Sets the worker count for parallel execution.
    ///
    /// Default: deterministic serial execution (`1` worker).
    ///
    /// # Notes
    ///
    /// - Workers are clamped to `1..=NUM_SHARDS` (256), then capped per tick at
    ///   the number of work units (one per occupied warp shard); a tick with one
    ///   unit always runs one worker
    /// - Use explicit worker counts in benchmarks to compare parallelism levels
    /// - With one worker (configured, or after the per-tick unit-count cap
    ///   above), rules execute on the thread that calls commit, on its stack;
    ///   no thread is spawned. With two or more, each worker runs on its own
    ///   scoped thread. Native rules must not rely on a fresh thread-local
    ///   environment per tick.
    #[must_use]
    pub fn workers(mut self, n: usize) -> Self {
        self.worker_count = n.max(1);
        self
    }

    /// Sets the telemetry sink for observability events.
    #[must_use]
    pub fn telemetry(mut self, sink: Arc<dyn TelemetrySink>) -> Self {
        self.telemetry = Some(sink);
        self
    }

    /// Injects a custom [`MaterializationBus`] for dependency injection.
    ///
    /// This is useful for:
    /// - Testing: Pre-registering channels with specific policies
    /// - Custom configurations: Setting up channel policies before engine construction
    ///
    /// If not called, a fresh bus with no pre-registered channels is created.
    ///
    /// # Example
    ///
    /// ```rust
    /// use warp_core::{make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord};
    /// use warp_core::materialization::{make_channel_id, ChannelPolicy, MaterializationBus};
    ///
    /// let mut store = GraphStore::default();
    /// let root = make_node_id("root");
    /// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
    ///
    /// let ch = make_channel_id("demo:ch");
    /// let mut bus = MaterializationBus::new();
    /// bus.register_channel(ch, ChannelPolicy::StrictSingle);
    ///
    /// let _engine = EngineBuilder::new(store, root)
    ///     .with_materialization_bus(bus)
    ///     .build();
    /// ```
    #[must_use]
    pub fn with_materialization_bus(mut self, bus: MaterializationBus) -> Self {
        self.bus = Some(bus);
        self
    }
}

// ============================================================================
// Engine
// ============================================================================

/// Core rewrite engine used by the spike.
///
/// It owns a `GraphStore`, the registered rules, and the deterministic
/// scheduler. Snapshot determinism is provided by the snapshot hashing routine:
/// includes the root id, all nodes in ascending `NodeId` order, and all
/// outbound edges per node sorted by `EdgeId`. All length prefixes are 8-byte
/// little-endian and ids are raw 32-byte values. Changing any of these rules is
/// a breaking change to snapshot identity and must be recorded in the
/// determinism spec and tests.
///
/// # Construction
///
/// Use [`EngineBuilder`] for fluent configuration:
///
/// ```rust
/// use warp_core::{
///     make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord, SchedulerKind,
/// };
///
/// let mut store = GraphStore::default();
/// let root = make_node_id("root");
/// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
///
/// let _engine = EngineBuilder::new(store, root)
///     .scheduler(SchedulerKind::Radix)
///     .policy_id(42)
///     .build();
/// ```
///
/// For testing or custom configurations, inject a pre-configured
/// [`MaterializationBus`]:
///
/// ```rust
/// use warp_core::{make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord};
/// use warp_core::materialization::{make_channel_id, ChannelPolicy, MaterializationBus};
///
/// let mut store = GraphStore::default();
/// let root = make_node_id("root");
/// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
///
/// let ch = make_channel_id("demo:ch");
/// let mut bus = MaterializationBus::new();
/// bus.register_channel(ch, ChannelPolicy::StrictSingle);
///
/// let _engine = EngineBuilder::new(store, root)
///     .with_materialization_bus(bus)
///     .build();
/// ```
///
/// Legacy constructors are also available for backward compatibility.
pub struct Engine {
    state: WarpState,
    rules: BTreeMap<&'static str, RewriteRule>,
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    rules_by_id: BTreeMap<Hash, &'static str>,
    compact_rule_ids: BTreeMap<Hash, CompactRuleId>,
    rules_by_compact: BTreeMap<CompactRuleId, &'static str>,
    canonical_cmd_rules: Vec<(Hash, &'static str)>,
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    installed_contract_packages:
        BTreeMap<InstalledContractPackageId, InstalledContractPackageRecord>,
    installed_echo_operation_packages: BTreeMap<EchoOperationPackageIdV1, InstalledEchoOperation>,
    #[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
    installed_echo_operations_by_coordinate: BTreeMap<String, EchoOperationPackageIdV1>,
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    installed_provider_contract_packages:
        BTreeMap<InstalledProviderContractPackageIdV1, InstalledProviderContractPackageRecordV1>,
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    installed_provider_contract_package_references:
        BTreeMap<ProviderPackageReferenceV1, InstalledProviderContractPackageIdV1>,
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    provider_contract_mutation_packages: BTreeMap<u32, InstalledProviderContractPackageIdV1>,
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    contract_mutation_handlers: BTreeMap<u32, InstalledContractPackageId>,
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    contract_inverse_handlers: BTreeMap<u32, ContractInverseHandler>,
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    contract_query_observer_packages: BTreeMap<u32, InstalledContractPackageId>,
    contract_query_observers: BTreeMap<u32, ContractQueryObserver>,
    scheduler: DeterministicScheduler,
    scheduler_kind: SchedulerKind,
    telemetry: Arc<dyn TelemetrySink>,
    /// Policy identifier committed into `patch_digest` (tick patches) and
    /// `commit_id` (commit hash v2).
    ///
    /// This is part of the deterministic boundary. Callers select it explicitly
    /// via constructors like [`Engine::with_policy_id`].
    policy_id: u32,
    /// Worker count for parallel execution.
    ///
    /// Clamped to `1..=NUM_SHARDS`, then capped per tick at the work-unit count.
    /// Use [`EngineBuilder::workers`] to opt into parallel execution.
    worker_count: usize,
    tx_counter: u64,
    live_txs: BTreeSet<u64>,
    current_root: NodeKey,
    last_snapshot: Option<Snapshot>,
    /// Sequential history of all committed ticks (Snapshot, Receipt, Patch).
    tick_history: Vec<(Snapshot, TickReceipt, WarpTickPatchV1)>,
    /// Canonically ordered per-Action footprints from the latest execution
    /// whose changes merged. Part of the worldline's retained state.
    last_execution_footprints: std::sync::Arc<[ExecutionFootprintEvidence]>,
    /// Per-Action footprints from the latest execution attempt that unwound
    /// or whose commit failed after its changes merged. It committed nothing;
    /// this is a failure artifact, never history.
    last_aborted_execution_footprints: std::sync::Arc<[ExecutionFootprintEvidence]>,
    /// Whether a runtime batch's guard owns the state's touch log. A commit
    /// outside a runtime batch always starts a fresh log, so a log left behind
    /// by an aborted commit never leaks into a later patch.
    runtime_batch_touch_log: bool,
    /// During a runtime batch for an application-profile worldline (M2): the
    /// worldline's current application trie, to be advanced by the commit.
    #[cfg(feature = "application_root_profile")]
    runtime_application_trie: Option<crate::application_root::ApplicationTrie>,
    /// The trie the commit advanced, handed back to the worldline state.
    #[cfg(feature = "application_root_profile")]
    runtime_application_trie_after: Option<crate::application_root::ApplicationTrie>,
    /// Working memory for the state root, kept across commits so hashing the
    /// reachable graph allocates nothing once it has grown to fit.
    state_root_scratch: crate::snapshot::StateRootScratch,
    intent_log: Vec<(u64, crate::attachment::AtomPayload)>,
    /// Initial state (U0) snapshot preserved for replay.
    initial_state: Arc<WarpState>,
    /// Materialization bus for tick-scoped channel emissions.
    ///
    /// Rules emit to channels via [`ScopedEmitter`](crate::materialization::ScopedEmitter) during execution. The bus
    /// collects emissions and finalizes them post-commit according to each
    /// channel's policy.
    bus: MaterializationBus,
    /// Last finalized materialization channels (populated by commit, cleared by abort).
    last_materialization: Vec<FinalizedChannel>,
    /// Materialization errors from the last commit (e.g., `StrictSingle` conflicts).
    ///
    /// This is populated alongside `last_materialization` by [`Engine::commit_with_receipt`].
    /// A non-empty list indicates boundary errors: state committed successfully, but
    /// some materialization channels failed to finalize.
    last_materialization_errors: Vec<ChannelConflict>,
}

struct ReserveOutcome {
    receipt: TickReceipt,
    reserved: Vec<PendingRewrite>,
    /// Sorted, each slot once: read back from the scheduler's conflict sets.
    in_slots: Vec<SlotId>,
    /// The written slots only, sorted, each slot once: read back from the
    /// scheduler's conflict sets.
    out_slots: Vec<SlotId>,
}

enum SavedField<T> {
    Present(T),
    Taken,
}

impl<T> SavedField<T> {
    fn new(value: T) -> Self {
        Self::Present(value)
    }

    fn take(&mut self, label: &'static str) -> T {
        match std::mem::replace(self, Self::Taken) {
            Self::Present(value) => value,
            Self::Taken => unreachable!("{label}"),
        }
    }

    #[cfg(any(test, feature = "delta_validate"))]
    fn as_ref(&self, label: &'static str) -> &T {
        match self {
            Self::Present(value) => value,
            Self::Taken => unreachable!("{label}"),
        }
    }
}

struct RuntimeCommitStateGuard<'a> {
    engine: &'a mut Engine,
    state: &'a mut WorldlineState,
    saved_engine_state: SavedField<WarpState>,
    /// Validation builds keep a full copy to check the delta and the restore.
    #[cfg(any(test, feature = "delta_validate"))]
    state_before_runtime_commit: SavedField<WarpState>,
    saved_state_root: NodeKey,
    saved_root: NodeKey,
    saved_initial_state: SavedField<Arc<WarpState>>,
    saved_last_snapshot: SavedField<Option<Snapshot>>,
    saved_tick_history: SavedField<Vec<(Snapshot, TickReceipt, WarpTickPatchV1)>>,
    saved_last_execution_footprints: SavedField<std::sync::Arc<[ExecutionFootprintEvidence]>>,
    saved_last_materialization: SavedField<Vec<FinalizedChannel>>,
    saved_last_materialization_errors: SavedField<Vec<ChannelConflict>>,
    committed_ingress: SavedField<BTreeSet<(crate::head::WriterHeadKey, Hash)>>,
    #[cfg(feature = "application_root_shadow")]
    saved_application_root: SavedField<crate::worldline_state::ApplicationRootShadow>,
    saved_tx_counter: u64,
    original_worldline_tx_counter: u64,
    saved_scheduler: SavedField<DeterministicScheduler>,
    saved_live_txs: SavedField<BTreeSet<u64>>,
    armed: bool,
}

impl<'a> RuntimeCommitStateGuard<'a> {
    fn enter(engine: &'a mut Engine, state: &'a mut WorldlineState) -> Self {
        // Taken before the graph is borrowed mutably, so it keeps whether it
        // described the pre-commit graph.
        #[cfg(feature = "application_root_profile")]
        {
            engine.runtime_application_trie = state.committing_application_trie();
            engine.runtime_application_trie_after = None;
        }
        #[cfg(feature = "application_root_shadow")]
        let saved_application_root = state.take_application_root();
        let saved_engine_state =
            std::mem::replace(&mut engine.state, std::mem::take(state.warp_state_mut()));
        #[cfg(any(test, feature = "delta_validate"))]
        let state_before_runtime_commit = engine.state.clone();
        // The tick's delta and its undo point both come from the slots it
        // touches, from here on. The guard always starts a fresh log.
        engine.state.begin_touch_log();
        engine.runtime_batch_touch_log = true;
        let saved_state_root = state.root;
        let saved_root = engine.current_root;
        engine.current_root = state.root;
        let saved_initial_state = std::mem::replace(
            &mut engine.initial_state,
            std::mem::take(&mut state.initial_state),
        );
        let saved_last_snapshot =
            std::mem::replace(&mut engine.last_snapshot, state.last_snapshot.take());
        let saved_tick_history = std::mem::replace(
            &mut engine.tick_history,
            std::mem::take(&mut state.tick_history),
        );
        let saved_last_execution_footprints = std::mem::replace(
            &mut engine.last_execution_footprints,
            std::mem::take(&mut state.last_execution_footprints),
        );
        let saved_last_materialization = std::mem::replace(
            &mut engine.last_materialization,
            std::mem::take(&mut state.last_materialization),
        );
        let saved_last_materialization_errors = std::mem::replace(
            &mut engine.last_materialization_errors,
            std::mem::take(&mut state.last_materialization_errors),
        );
        let committed_ingress = std::mem::take(&mut state.committed_ingress);
        let saved_tx_counter = engine.tx_counter;
        let original_worldline_tx_counter = state.tx_counter;
        engine.tx_counter = original_worldline_tx_counter;
        let fresh_scheduler = engine.fresh_scheduler();
        let saved_scheduler = std::mem::replace(&mut engine.scheduler, fresh_scheduler);
        let saved_live_txs = std::mem::take(&mut engine.live_txs);
        engine.bus.clear();

        Self {
            engine,
            state,
            saved_engine_state: SavedField::new(saved_engine_state),
            #[cfg(any(test, feature = "delta_validate"))]
            state_before_runtime_commit: SavedField::new(state_before_runtime_commit),
            saved_state_root,
            saved_root,
            saved_initial_state: SavedField::new(saved_initial_state),
            saved_last_snapshot: SavedField::new(saved_last_snapshot),
            saved_tick_history: SavedField::new(saved_tick_history),
            saved_last_execution_footprints: SavedField::new(saved_last_execution_footprints),
            saved_last_materialization: SavedField::new(saved_last_materialization),
            saved_last_materialization_errors: SavedField::new(saved_last_materialization_errors),
            #[cfg(feature = "application_root_shadow")]
            saved_application_root: SavedField::new(saved_application_root),
            committed_ingress: SavedField::new(committed_ingress),
            saved_tx_counter,
            original_worldline_tx_counter,
            saved_scheduler: SavedField::new(saved_scheduler),
            saved_live_txs: SavedField::new(saved_live_txs),
            armed: true,
        }
    }

    #[cfg(any(test, feature = "delta_validate"))]
    fn state_before_runtime_commit(&self) -> &WarpState {
        self.state_before_runtime_commit
            .as_ref("runtime commit guard missing pre-commit state")
    }

    /// The worldline's application trie after a successful commit: the trie
    /// the commit advanced for an application-profile worldline, otherwise
    /// the saved trie marked stale for the caller to advance.
    #[cfg(feature = "application_root_shadow")]
    fn application_root_after_success(&mut self) -> crate::worldline_state::ApplicationRootShadow {
        let saved = self
            .saved_application_root
            .take("runtime commit guard missing application root");
        #[cfg(feature = "application_root_profile")]
        {
            self.engine.runtime_application_trie = None;
            if let Some(trie) = self.engine.runtime_application_trie_after.take() {
                return saved.advanced_to(trie);
            }
        }
        saved.stale()
    }

    fn finish_success(&mut self) -> crate::warp_state::WarpStateTouches {
        // The touch log is the tick's undo record: hand it to the caller.
        self.engine.runtime_batch_touch_log = false;
        let touches = self.engine.state.take_touches();
        *self.state = WorldlineState::from_parts(crate::worldline_state::WorldlineStateParts {
            warp_state: std::mem::replace(
                &mut self.engine.state,
                self.saved_engine_state
                    .take("runtime commit guard missing saved engine state"),
            ),
            root: self.engine.current_root,
            initial_state: std::mem::replace(
                &mut self.engine.initial_state,
                self.saved_initial_state
                    .take("runtime commit guard missing saved initial state"),
            ),
            last_snapshot: std::mem::replace(
                &mut self.engine.last_snapshot,
                self.saved_last_snapshot
                    .take("runtime commit guard missing saved last snapshot"),
            ),
            tick_history: std::mem::replace(
                &mut self.engine.tick_history,
                self.saved_tick_history
                    .take("runtime commit guard missing saved tick history"),
            ),
            last_execution_footprints: std::mem::replace(
                &mut self.engine.last_execution_footprints,
                self.saved_last_execution_footprints
                    .take("runtime commit guard missing saved execution footprints"),
            ),
            last_materialization: std::mem::replace(
                &mut self.engine.last_materialization,
                self.saved_last_materialization
                    .take("runtime commit guard missing saved materialization"),
            ),
            last_materialization_errors: std::mem::replace(
                &mut self.engine.last_materialization_errors,
                self.saved_last_materialization_errors
                    .take("runtime commit guard missing saved materialization errors"),
            ),
            tx_counter: self.engine.tx_counter,
            committed_ingress: self
                .committed_ingress
                .take("runtime commit guard missing committed ingress"),
            // The graph changed: the caller advances the trie from the
            // commit's write set.
            #[cfg(feature = "application_root_shadow")]
            application_root: Some(self.application_root_after_success()),
        });
        self.engine.current_root = self.saved_root;
        self.engine.tx_counter = self.saved_tx_counter;
        self.engine.scheduler = self
            .saved_scheduler
            .take("runtime commit guard missing saved scheduler");
        self.engine.live_txs = self
            .saved_live_txs
            .take("runtime commit guard missing saved live transactions");
        self.engine.bus.clear();
        self.armed = false;
        touches
    }

    fn restore_error(&mut self) {
        if !self.armed {
            return;
        }
        self.engine.runtime_batch_touch_log = false;

        *self.state = WorldlineState::from_parts(crate::worldline_state::WorldlineStateParts {
            warp_state: {
                // Undo this tick's writes from its touch log, exactly.
                self.engine.state.restore_touches();
                #[cfg(any(test, feature = "delta_validate"))]
                assert_eq!(
                    format!("{:?}", self.engine.state),
                    format!(
                        "{:?}",
                        self.state_before_runtime_commit
                            .take("runtime commit guard missing pre-commit state")
                    ),
                    "a restored touch log must give back the exact pre-commit state"
                );
                std::mem::take(&mut self.engine.state)
            },
            root: self.saved_state_root,
            initial_state: std::mem::replace(
                &mut self.engine.initial_state,
                self.saved_initial_state
                    .take("runtime commit guard missing saved initial state"),
            ),
            last_snapshot: std::mem::replace(
                &mut self.engine.last_snapshot,
                self.saved_last_snapshot
                    .take("runtime commit guard missing saved last snapshot"),
            ),
            tick_history: std::mem::replace(
                &mut self.engine.tick_history,
                self.saved_tick_history
                    .take("runtime commit guard missing saved tick history"),
            ),
            last_execution_footprints: std::mem::replace(
                &mut self.engine.last_execution_footprints,
                self.saved_last_execution_footprints
                    .take("runtime commit guard missing saved execution footprints"),
            ),
            last_materialization: std::mem::replace(
                &mut self.engine.last_materialization,
                self.saved_last_materialization
                    .take("runtime commit guard missing saved materialization"),
            ),
            last_materialization_errors: std::mem::replace(
                &mut self.engine.last_materialization_errors,
                self.saved_last_materialization_errors
                    .take("runtime commit guard missing saved materialization errors"),
            ),
            tx_counter: self.original_worldline_tx_counter,
            committed_ingress: self
                .committed_ingress
                .take("runtime commit guard missing committed ingress"),
            // The graph is restored exactly, so the trie keeps whatever it
            // described before the commit.
            #[cfg(feature = "application_root_shadow")]
            application_root: Some({
                #[cfg(feature = "application_root_profile")]
                {
                    self.engine.runtime_application_trie = None;
                    self.engine.runtime_application_trie_after = None;
                }
                self.saved_application_root
                    .take("runtime commit guard missing application root")
            }),
        });
        self.engine.state = self
            .saved_engine_state
            .take("runtime commit guard missing saved engine state");
        self.engine.current_root = self.saved_root;
        self.engine.tx_counter = self.saved_tx_counter;
        self.engine.scheduler = self
            .saved_scheduler
            .take("runtime commit guard missing saved scheduler");
        self.engine.live_txs = self
            .saved_live_txs
            .take("runtime commit guard missing saved live transactions");
        self.engine.bus.clear();
        self.armed = false;
    }
}

impl Drop for RuntimeCommitStateGuard<'_> {
    fn drop(&mut self) {
        self.restore_error();
    }
}

impl Engine {
    fn fresh_scheduler(&self) -> DeterministicScheduler {
        DeterministicScheduler::new(self.scheduler_kind, Arc::clone(&self.telemetry))
    }

    /// Constructs a new engine with the supplied backing store and root node id.
    ///
    /// Uses the default scheduler (Radix) and the default policy id
    /// [`crate::POLICY_ID_NO_POLICY_V0`].
    pub fn new(store: GraphStore, root: NodeId) -> Self {
        Self::with_scheduler_and_policy_id(
            store,
            root,
            SchedulerKind::Radix,
            crate::POLICY_ID_NO_POLICY_V0,
        )
    }

    /// Constructs a new engine with an explicit scheduler kind (radix vs. legacy).
    ///
    /// Uses the default policy id [`crate::POLICY_ID_NO_POLICY_V0`].
    pub fn with_scheduler(store: GraphStore, root: NodeId, kind: SchedulerKind) -> Self {
        Self::with_scheduler_and_policy_id(store, root, kind, crate::POLICY_ID_NO_POLICY_V0)
    }

    /// Constructs a new engine with an explicit policy identifier.
    ///
    /// `policy_id` is committed into both `patch_digest` (tick patches) and
    /// `commit_id` (commit hash v2). Callers must treat it as part of the
    /// deterministic boundary.
    pub fn with_policy_id(store: GraphStore, root: NodeId, policy_id: u32) -> Self {
        Self::with_scheduler_and_policy_id(store, root, SchedulerKind::Radix, policy_id)
    }

    /// Constructs a new engine with explicit scheduler kind and policy identifier.
    ///
    /// Uses a null telemetry sink (events are discarded).
    ///
    /// # Parameters
    /// - `store`: Backing graph store.
    ///   The supplied store is assigned to the canonical root warp instance; any pre-existing
    ///   `warp_id` on the store is overwritten.
    /// - `root`: Root node id for snapshot hashing.
    /// - `kind`: Scheduler variant (currently only `Radix`).
    /// - `policy_id`: Policy identifier committed into `patch_digest` and `commit_id` v2.
    pub fn with_scheduler_and_policy_id(
        store: GraphStore,
        root: NodeId,
        kind: SchedulerKind,
        policy_id: u32,
    ) -> Self {
        Self::with_telemetry(store, root, kind, policy_id, Arc::new(NullTelemetrySink))
    }

    /// Constructs a new engine with explicit telemetry sink.
    ///
    /// This constructor delegates to [`Engine::with_telemetry_and_bus`] with a fresh bus.
    ///
    /// # Parameters
    /// - `store`: Backing graph store.
    ///   The supplied store is assigned to the canonical root warp instance; any pre-existing
    ///   `warp_id` on the store is overwritten.
    /// - `root`: Root node id for snapshot hashing.
    /// - `kind`: Scheduler variant (currently only `Radix`).
    /// - `policy_id`: Policy identifier committed into `patch_digest` and `commit_id` v2.
    /// - `telemetry`: Telemetry sink for observability events.
    pub fn with_telemetry(
        store: GraphStore,
        root: NodeId,
        kind: SchedulerKind,
        policy_id: u32,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Self {
        Self::with_telemetry_and_bus(
            store,
            root,
            kind,
            policy_id,
            telemetry,
            MaterializationBus::new(),
        )
    }

    /// Constructs a new engine with explicit telemetry sink and materialization bus.
    ///
    /// This constructor delegates to [`Engine::with_telemetry_bus_and_workers`] with
    /// the default worker count.
    ///
    /// # Parameters
    /// - `store`: Backing graph store.
    ///   The supplied store is assigned to the canonical root warp instance; any pre-existing
    ///   `warp_id` on the store is overwritten.
    /// - `root`: Root node id for snapshot hashing.
    /// - `kind`: Scheduler variant (currently only `Radix`).
    /// - `policy_id`: Policy identifier committed into `patch_digest` and `commit_id` v2.
    /// - `telemetry`: Telemetry sink for observability events.
    /// - `bus`: Pre-configured materialization bus for dependency injection.
    pub fn with_telemetry_and_bus(
        store: GraphStore,
        root: NodeId,
        kind: SchedulerKind,
        policy_id: u32,
        telemetry: Arc<dyn TelemetrySink>,
        bus: MaterializationBus,
    ) -> Self {
        Self::with_telemetry_bus_and_workers(
            store,
            root,
            kind,
            policy_id,
            telemetry,
            bus,
            default_worker_count(),
        )
    }

    /// Constructs a new engine with explicit telemetry sink, materialization bus, and worker count.
    ///
    /// This is the canonical constructor; all other constructors delegate here.
    ///
    /// # Parameters
    /// - `store`: Backing graph store.
    ///   The supplied store is assigned to the canonical root warp instance; any pre-existing
    ///   `warp_id` on the store is overwritten.
    /// - `root`: Root node id for snapshot hashing.
    /// - `kind`: Scheduler variant (currently only `Radix`).
    /// - `policy_id`: Policy identifier committed into `patch_digest` and `commit_id` v2.
    /// - `telemetry`: Telemetry sink for observability events.
    /// - `bus`: Pre-configured materialization bus for dependency injection.
    /// - `worker_count`: Number of workers for parallel execution (clamped to
    ///   `1..=NUM_SHARDS`; capped per tick at the work-unit count).
    pub fn with_telemetry_bus_and_workers(
        store: GraphStore,
        root: NodeId,
        kind: SchedulerKind,
        policy_id: u32,
        telemetry: Arc<dyn TelemetrySink>,
        bus: MaterializationBus,
        worker_count: usize,
    ) -> Self {
        // NOTE: The supplied `GraphStore` is assigned to the canonical root warp instance.
        // Any pre-existing `warp_id` on the store is overwritten.
        let root_warp = crate::ident::make_warp_id("root");
        let mut state = WarpState::new();
        let mut store = store;
        store.warp_id = root_warp;
        state.upsert_instance(
            WarpInstance {
                warp_id: root_warp,
                root_node: root,
                parent: None,
            },
            store,
        );
        // Preserve the initial state (U0) for replay.
        let initial_state = Arc::new(state.clone());
        Self {
            state,
            rules: BTreeMap::new(),
            rules_by_id: BTreeMap::new(),
            compact_rule_ids: BTreeMap::new(),
            rules_by_compact: BTreeMap::new(),
            canonical_cmd_rules: Vec::new(),
            installed_contract_packages: BTreeMap::new(),
            installed_echo_operation_packages: BTreeMap::new(),
            installed_echo_operations_by_coordinate: BTreeMap::new(),
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            installed_provider_contract_packages: BTreeMap::new(),
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            installed_provider_contract_package_references: BTreeMap::new(),
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            provider_contract_mutation_packages: BTreeMap::new(),
            contract_mutation_handlers: BTreeMap::new(),
            contract_inverse_handlers: BTreeMap::new(),
            contract_query_observer_packages: BTreeMap::new(),
            contract_query_observers: BTreeMap::new(),
            scheduler: DeterministicScheduler::new(kind, Arc::clone(&telemetry)),
            scheduler_kind: kind,
            telemetry,
            policy_id,
            worker_count: worker_count.clamp(1, NUM_SHARDS),
            tx_counter: 0,
            live_txs: BTreeSet::new(),
            current_root: NodeKey {
                warp_id: root_warp,
                local_id: root,
            },
            last_snapshot: None,
            tick_history: Vec::new(),
            last_execution_footprints: std::sync::Arc::default(),
            last_aborted_execution_footprints: std::sync::Arc::default(),
            runtime_batch_touch_log: false,
            #[cfg(feature = "application_root_profile")]
            runtime_application_trie: None,
            #[cfg(feature = "application_root_profile")]
            runtime_application_trie_after: None,
            state_root_scratch: crate::snapshot::StateRootScratch::default(),
            intent_log: Vec::new(),
            initial_state,
            bus,
            last_materialization: Vec::new(),
            last_materialization_errors: Vec::new(),
        }
    }

    /// Constructs an engine from an existing multi-instance [`WarpState`] (Stage B1).
    ///
    /// This constructor is primarily intended for:
    /// - replaying a sequence of tick patches into a `WarpState`, then continuing execution,
    /// - building multi-instance fixtures for tests/tools without exposing `WarpState` internals, and
    /// - running rules against an externally-authored state (imported or synthesized).
    ///
    /// **Important**: `Engine::with_state` initializes a clean execution environment:
    /// the scheduler starts empty (no pending rewrites), there are no live transactions,
    /// and `tx_counter` is reset to `0`. Transaction/scheduler state from any original
    /// execution is intentionally not preserved.
    ///
    /// # Parameters
    /// - `state`: pre-constructed multi-instance state.
    /// - `root`: the root node for snapshot hashing and commits. This must refer to the root instance.
    /// - `kind`: scheduler variant (currently only `Radix`).
    /// - `policy_id`: policy identifier committed into `patch_digest` and `commit_id` v2.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the root warp instance is not present
    /// (missing store or missing instance metadata).
    ///
    /// Returns [`EngineError::InternalCorruption`] if the supplied `root` does not
    /// match the root instance metadata (`WarpInstance.root_node`), or if the root
    /// instance declares a `parent` (root instances must have `parent = None`).
    pub fn with_state(
        state: WarpState,
        root: NodeKey,
        kind: SchedulerKind,
        policy_id: u32,
    ) -> Result<Self, EngineError> {
        let Some(root_instance) = state.instance(&root.warp_id) else {
            return Err(EngineError::UnknownWarp(root.warp_id));
        };
        if root_instance.parent.is_some() {
            return Err(EngineError::InternalCorruption(
                "root warp instance must not declare a parent",
            ));
        }
        if root_instance.root_node != root.local_id {
            return Err(EngineError::InternalCorruption(
                "Engine root must match WarpInstance.root_node",
            ));
        }
        if state.store(&root.warp_id).is_none() {
            return Err(EngineError::UnknownWarp(root.warp_id));
        }

        Self::with_state_and_telemetry(state, root, kind, policy_id, Arc::new(NullTelemetrySink))
    }

    /// Constructs an engine from an existing multi-instance [`WarpState`] with telemetry.
    ///
    /// This constructor delegates to [`Engine::with_state_telemetry_and_bus`] with a fresh bus.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::UnknownWarp`] if the root warp ID is not present in the state.
    /// Returns [`EngineError::InternalCorruption`] if the root instance declares a parent
    /// or if the root node does not match the instance's `root_node`.
    pub fn with_state_and_telemetry(
        state: WarpState,
        root: NodeKey,
        kind: SchedulerKind,
        policy_id: u32,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Result<Self, EngineError> {
        Self::with_state_telemetry_and_bus(
            state,
            root,
            kind,
            policy_id,
            telemetry,
            MaterializationBus::new(),
        )
    }

    /// Constructs an engine from an existing multi-instance [`WarpState`] with telemetry and bus.
    ///
    /// This constructor delegates to [`Engine::with_state_telemetry_bus_and_workers`] with
    /// the default worker count.
    ///
    /// # Parameters
    /// - `state`: Pre-constructed multi-instance state.
    /// - `root`: The root node for snapshot hashing and commits.
    /// - `kind`: Scheduler variant (currently only `Radix`).
    /// - `policy_id`: Policy identifier committed into `patch_digest` and `commit_id` v2.
    /// - `telemetry`: Telemetry sink for observability events.
    /// - `bus`: Pre-configured materialization bus for dependency injection.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::UnknownWarp`] if the root warp ID is not present in the state.
    /// Returns [`EngineError::InternalCorruption`] if the root instance declares a parent
    /// or if the root node does not match the instance's `root_node`.
    pub fn with_state_telemetry_and_bus(
        state: WarpState,
        root: NodeKey,
        kind: SchedulerKind,
        policy_id: u32,
        telemetry: Arc<dyn TelemetrySink>,
        bus: MaterializationBus,
    ) -> Result<Self, EngineError> {
        Self::with_state_telemetry_bus_and_workers(
            state,
            root,
            kind,
            policy_id,
            telemetry,
            bus,
            default_worker_count(),
        )
    }

    /// Constructs an engine from an existing multi-instance [`WarpState`] with telemetry, bus, and worker count.
    ///
    /// This is the canonical constructor for existing state; [`Engine::with_state`] and
    /// [`Engine::with_state_and_telemetry`] delegate here.
    ///
    /// # Parameters
    /// - `state`: Pre-constructed multi-instance state.
    /// - `root`: The root node for snapshot hashing and commits.
    /// - `kind`: Scheduler variant (currently only `Radix`).
    /// - `policy_id`: Policy identifier committed into `patch_digest` and `commit_id` v2.
    /// - `telemetry`: Telemetry sink for observability events.
    /// - `bus`: Pre-configured materialization bus for dependency injection.
    /// - `worker_count`: Number of workers for parallel execution (clamped to
    ///   `1..=NUM_SHARDS`; capped per tick at the work-unit count).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::UnknownWarp`] if the root warp ID is not present in the state.
    /// Returns [`EngineError::InternalCorruption`] if the root instance declares a parent
    /// or if the root node does not match the instance's `root_node`.
    pub fn with_state_telemetry_bus_and_workers(
        state: WarpState,
        root: NodeKey,
        kind: SchedulerKind,
        policy_id: u32,
        telemetry: Arc<dyn TelemetrySink>,
        bus: MaterializationBus,
        worker_count: usize,
    ) -> Result<Self, EngineError> {
        let Some(root_instance) = state.instance(&root.warp_id) else {
            return Err(EngineError::UnknownWarp(root.warp_id));
        };
        if root_instance.parent.is_some() {
            return Err(EngineError::InternalCorruption(
                "root warp instance must not declare a parent",
            ));
        }
        if root_instance.root_node != root.local_id {
            return Err(EngineError::InternalCorruption(
                "Engine root must match WarpInstance.root_node",
            ));
        }
        if state.store(&root.warp_id).is_none() {
            return Err(EngineError::UnknownWarp(root.warp_id));
        }

        // Preserve the initial state (U0) for replay.
        let initial_state = Arc::new(state.clone());
        Ok(Self {
            state,
            rules: BTreeMap::new(),
            rules_by_id: BTreeMap::new(),
            compact_rule_ids: BTreeMap::new(),
            rules_by_compact: BTreeMap::new(),
            canonical_cmd_rules: Vec::new(),
            installed_contract_packages: BTreeMap::new(),
            installed_echo_operation_packages: BTreeMap::new(),
            installed_echo_operations_by_coordinate: BTreeMap::new(),
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            installed_provider_contract_packages: BTreeMap::new(),
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            installed_provider_contract_package_references: BTreeMap::new(),
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            provider_contract_mutation_packages: BTreeMap::new(),
            contract_mutation_handlers: BTreeMap::new(),
            contract_inverse_handlers: BTreeMap::new(),
            contract_query_observer_packages: BTreeMap::new(),
            contract_query_observers: BTreeMap::new(),
            scheduler: DeterministicScheduler::new(kind, Arc::clone(&telemetry)),
            scheduler_kind: kind,
            telemetry,
            policy_id,
            worker_count: worker_count.clamp(1, NUM_SHARDS),
            tx_counter: 0,
            live_txs: BTreeSet::new(),
            current_root: root,
            last_snapshot: None,
            tick_history: Vec::new(),
            last_execution_footprints: std::sync::Arc::default(),
            last_aborted_execution_footprints: std::sync::Arc::default(),
            runtime_batch_touch_log: false,
            #[cfg(feature = "application_root_profile")]
            runtime_application_trie: None,
            #[cfg(feature = "application_root_profile")]
            runtime_application_trie_after: None,
            state_root_scratch: crate::snapshot::StateRootScratch::default(),
            intent_log: Vec::new(),
            initial_state,
            bus,
            last_materialization: Vec::new(),
            last_materialization_errors: Vec::new(),
        })
    }

    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    fn register_rule_impl(&mut self, rule: RewriteRule) -> Result<(), EngineError> {
        if self.rules.contains_key(rule.name) {
            return Err(EngineError::DuplicateRuleName(rule.name));
        }
        if self.rules_by_id.contains_key(&rule.id) {
            return Err(EngineError::DuplicateRuleId(rule.id));
        }
        if matches!(rule.conflict_policy, ConflictPolicy::Join) && rule.join_fn.is_none() {
            return Err(EngineError::MissingJoinFn);
        }
        let canonical_cmd = rule
            .name
            .starts_with("cmd/")
            .then_some((rule.id, rule.name));
        self.rules_by_id.insert(rule.id, rule.name);
        debug_assert!(
            self.compact_rule_ids.len() < u32::MAX as usize,
            "too many rules to assign a compact id"
        );
        #[allow(clippy::cast_possible_truncation)]
        let next = CompactRuleId(self.compact_rule_ids.len() as u32);
        let compact = *self.compact_rule_ids.entry(rule.id).or_insert(next);
        self.rules_by_compact.insert(compact, rule.name);
        self.rules.insert(rule.name, rule);
        if let Some(cmd_rule) = canonical_cmd {
            self.canonical_cmd_rules.push(cmd_rule);
            self.canonical_cmd_rules
                .sort_unstable_by(|(a_id, a_name), (b_id, b_name)| {
                    a_id.cmp(b_id).then_with(|| a_name.cmp(b_name))
                });
        }
        Ok(())
    }

    /// Registers a native rewrite rule so it can be referenced by name.
    ///
    /// This bootstrap surface exists only for Echo's internal fixtures, tests,
    /// and transitional engine code. It is intentionally hidden behind the
    /// `native_rule_bootstrap` feature so external Rust consumers do not gain a
    /// supported handwritten rewrite-authoring API.
    ///
    /// # Errors
    /// Returns [`EngineError::DuplicateRuleName`] if a rule with the same
    /// name has already been registered, or [`EngineError::DuplicateRuleId`]
    /// if a rule with the same id was previously registered.
    #[cfg(feature = "native_rule_bootstrap")]
    #[doc(hidden)]
    pub fn register_rule(&mut self, rule: RewriteRule) -> Result<(), EngineError> {
        self.register_rule_impl(rule)
    }

    #[cfg(not(feature = "native_rule_bootstrap"))]
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    pub(crate) fn register_rule(&mut self, rule: RewriteRule) -> Result<(), EngineError> {
        self.register_rule_impl(rule)
    }

    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    fn register_contract_query_observer_impl(
        &mut self,
        observer: ContractQueryObserver,
    ) -> Result<(), EngineError> {
        #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
        if self
            .provider_contract_mutation_packages
            .contains_key(&observer.query_id)
        {
            return Err(EngineError::ProviderOperationConflict(observer.query_id));
        }
        match self.contract_query_observers.entry(observer.query_id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(observer);
                Ok(())
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                Err(EngineError::DuplicateContractQueryObserver(*entry.key()))
            }
        }
    }

    /// Registers a native installed contract query observer.
    ///
    /// This bootstrap surface exists for Echo-owned host fixtures and generated
    /// contract observer adapters. It does not grant application code query
    /// execution authority; callers still reach observers through
    /// [`ObservationService`](crate::ObservationService).
    ///
    /// # Errors
    /// Returns [`EngineError::DuplicateContractQueryObserver`] if a handler for
    /// the same generated query id is already installed. Returns
    /// [`EngineError::ProviderOperationConflict`] if an installed provider
    /// mutation already owns that operation id.
    #[cfg(feature = "native_rule_bootstrap")]
    #[doc(hidden)]
    pub fn register_contract_query_observer(
        &mut self,
        observer: ContractQueryObserver,
    ) -> Result<(), EngineError> {
        self.register_contract_query_observer_impl(observer)
    }

    #[cfg(not(feature = "native_rule_bootstrap"))]
    #[cfg_attr(not(feature = "native_rule_bootstrap"), allow(dead_code))]
    pub(crate) fn register_contract_query_observer(
        &mut self,
        observer: ContractQueryObserver,
    ) -> Result<(), EngineError> {
        self.register_contract_query_observer_impl(observer)
    }

    pub(crate) fn contract_query_observer(&self, query_id: u32) -> Option<&ContractQueryObserver> {
        self.contract_query_observers.get(&query_id)
    }

    pub(crate) fn contract_query_observer_package_evidence(
        &self,
        query_id: u32,
    ) -> Option<crate::ContractEvidenceIdentity> {
        let package_id = self.contract_query_observer_packages.get(&query_id)?;
        self.installed_contract_packages
            .get(package_id)
            .map(|record| record.evidence_identity(query_id, crate::ContractOperationKind::Query))
    }

    /// Registers a generated contract package through the package registry
    /// boundary.
    ///
    /// This runtime-owner bootstrap surface verifies the generated registry,
    /// confirms that mutation handlers and query observers correspond to
    /// supported operations, and only then registers scheduler-owned rules and
    /// read-only observers. Application dispatch does not call this method and
    /// does not gain tick authority through it.
    ///
    /// # Errors
    ///
    /// Returns [`InstalledContractPackageError`] if registry verification fails,
    /// any handler/observer names an unsupported operation, or the package would
    /// conflict with an already-registered package, rule, mutation op, or query op.
    #[cfg(feature = "native_rule_bootstrap")]
    #[doc(hidden)]
    pub fn register_contract_package<'a>(
        &mut self,
        package: InstalledContractPackage<'a>,
    ) -> Result<InstalledContractPackageRecord, InstalledContractPackageError<'a>> {
        let prepared = prepare_installed_contract_package(package)?;
        self.preflight_installed_contract_package(&prepared.record, &prepared.mutation_handlers)?;

        for handler in prepared.mutation_handlers {
            self.register_rule_impl(handler.rule)
                .map_err(Self::installed_contract_registration_error)?;
            self.contract_mutation_handlers
                .insert(handler.op_id, prepared.record.package_id);
        }
        for handler in prepared.inverse_handlers {
            self.contract_inverse_handlers
                .insert(handler.target_op_id, handler);
        }
        for observer in prepared.query_observers {
            let query_id = observer.query_id;
            self.register_contract_query_observer_impl(observer)
                .map_err(Self::installed_contract_registration_error)?;
            self.contract_query_observer_packages
                .insert(query_id, prepared.record.package_id);
        }
        self.installed_contract_packages
            .insert(prepared.record.package_id, prepared.record.clone());
        Ok(prepared.record)
    }

    /// Returns one installed executable operation package by exact package id.
    #[must_use]
    pub fn installed_echo_operation_package(
        &self,
        package_id: EchoOperationPackageIdV1,
    ) -> Option<&InstalledEchoOperation> {
        self.installed_echo_operation_packages.get(&package_id)
    }

    /// Removes one installed package, as if it left between an Action's
    /// admission and its Tick (flyingrobots/echo#1258). No production path
    /// uninstalls a package.
    #[cfg(all(test, feature = "trusted_runtime"))]
    pub(crate) fn remove_echo_operation_package_for_test(
        &mut self,
        package_id: EchoOperationPackageIdV1,
    ) -> Option<InstalledEchoOperation> {
        self.installed_echo_operation_packages.remove(&package_id)
    }

    #[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
    pub(crate) fn preflight_recovered_echo_operation_packages(
        &self,
        recovered: &[InstalledEchoOperation],
    ) -> Result<(), EchoOperationInstallationErrorV1> {
        let mut packages = self.installed_echo_operation_packages.clone();
        let mut operations = self.installed_echo_operations_by_coordinate.clone();
        for installed in recovered {
            restore_operation_catalog_entry(&mut packages, &mut operations, installed.clone())?;
        }
        Ok(())
    }

    #[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
    pub(crate) fn restore_recovered_echo_operation_packages(
        &mut self,
        recovered: &[InstalledEchoOperation],
    ) -> Result<(), EchoOperationInstallationErrorV1> {
        let mut packages = self.installed_echo_operation_packages.clone();
        let mut operations = self.installed_echo_operations_by_coordinate.clone();
        for installed in recovered {
            restore_operation_catalog_entry(&mut packages, &mut operations, installed.clone())?;
        }
        self.installed_echo_operation_packages = packages;
        self.installed_echo_operations_by_coordinate = operations;
        Ok(())
    }

    #[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
    pub(crate) fn installed_echo_operation_packages(
        &self,
    ) -> impl Iterator<Item = &InstalledEchoOperation> {
        self.installed_echo_operation_packages.values()
    }

    /// Returns the engine-owned policy id used by operation patches.
    #[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
    pub(crate) const fn echo_operation_policy_id(&self) -> u32 {
        self.policy_id
    }

    /// Installs one provider-native contract package through the trusted runtime owner.
    ///
    /// The caller supplies an already admitted proposal and a package-root claim.
    /// This lower boundary validates a nonempty coordinate, strict digest
    /// rendering, and digest/occurrence hash equality. It does not load, hash,
    /// or authenticate package bytes. The proof-owning adapter must perform
    /// exact-byte corroboration before invoking it.
    ///
    /// # Errors
    ///
    /// Returns a structured provider installation failure when preparation
    /// fails or any package root, operation, or scheduler rule conflicts with
    /// existing Engine-owned registry state.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub(crate) fn install_admitted_provider_contract_package_v1_trusted(
        &mut self,
        package_reference: ProviderPackageReferenceV1,
        admitted: crate::AdmittedProviderContractPackageV1<'_>,
    ) -> Result<InstalledProviderContractPackageRecordV1, ProviderContractInstallationError> {
        let prepared = prepare_installed_provider_contract_package_v1(package_reference, admitted)?;
        self.preflight_installed_provider_contract_package_v1(
            &prepared.record,
            &prepared.mutation_handler,
        )?;

        let package_id = prepared.record.package_id();
        let package_reference = prepared.record.package_reference().clone();
        let operation_id = prepared.mutation_handler.op_id;
        self.register_rule_impl(prepared.mutation_handler.rule)
            .map_err(Self::provider_contract_registration_error)?;
        self.provider_contract_mutation_packages
            .insert(operation_id, package_id);
        self.installed_provider_contract_package_references
            .insert(package_reference, package_id);
        self.installed_provider_contract_packages
            .insert(package_id, prepared.record.clone());
        Ok(prepared.record)
    }

    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    fn provider_contract_registration_error(
        error: EngineError,
    ) -> ProviderContractInstallationError {
        match error {
            EngineError::DuplicateRuleName(name) => ProviderContractInstallationError::new(
                ProviderContractInstallationErrorKind::DuplicateRuleName,
                "provider.mutation.rule.name",
                name,
            ),
            EngineError::DuplicateRuleId(_) => {
                ProviderContractInstallationError::without_reference(
                    ProviderContractInstallationErrorKind::DuplicateRuleId,
                    "provider.mutation.rule.id",
                )
            }
            EngineError::MissingJoinFn => ProviderContractInstallationError::without_reference(
                ProviderContractInstallationErrorKind::InvalidMutationRule,
                "provider.mutation.rule.join",
            ),
            _ => ProviderContractInstallationError::without_reference(
                ProviderContractInstallationErrorKind::InternalRegistrationFailure,
                "provider.engine.registration",
            ),
        }
    }

    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    fn preflight_installed_provider_contract_package_v1(
        &self,
        record: &InstalledProviderContractPackageRecordV1,
        mutation_handler: &ContractMutationHandler,
    ) -> Result<(), ProviderContractInstallationError> {
        if self
            .installed_provider_contract_packages
            .contains_key(&record.package_id())
        {
            return Err(ProviderContractInstallationError::without_reference(
                ProviderContractInstallationErrorKind::DuplicatePackageId,
                "provider.package.id",
            ));
        }
        if self
            .installed_provider_contract_package_references
            .contains_key(record.package_reference())
        {
            return Err(ProviderContractInstallationError::new(
                ProviderContractInstallationErrorKind::DuplicatePackageReference,
                "provider.package.reference",
                record.package_reference().digest(),
            ));
        }

        for operation_id in record.mutation_operation_ids() {
            if self
                .provider_contract_mutation_packages
                .contains_key(&operation_id)
            {
                return Err(ProviderContractInstallationError::new(
                    ProviderContractInstallationErrorKind::DuplicateProviderOperationId,
                    "provider.operation.id",
                    operation_id.to_string(),
                ));
            }
            if self.contract_mutation_handlers.contains_key(&operation_id)
                || self
                    .contract_query_observer_packages
                    .contains_key(&operation_id)
                || self.contract_query_observers.contains_key(&operation_id)
            {
                return Err(ProviderContractInstallationError::new(
                    ProviderContractInstallationErrorKind::LegacyOperationConflict,
                    "legacy.contract.operation.id",
                    operation_id.to_string(),
                ));
            }
        }

        if self.rules.contains_key(mutation_handler.rule.name) {
            return Err(ProviderContractInstallationError::new(
                ProviderContractInstallationErrorKind::DuplicateRuleName,
                "provider.mutation.rule.name",
                mutation_handler.rule.name,
            ));
        }
        if self.rules_by_id.contains_key(&mutation_handler.rule.id) {
            return Err(ProviderContractInstallationError::without_reference(
                ProviderContractInstallationErrorKind::DuplicateRuleId,
                "provider.mutation.rule.id",
            ));
        }
        if matches!(mutation_handler.rule.conflict_policy, ConflictPolicy::Join)
            && mutation_handler.rule.join_fn.is_none()
        {
            return Err(ProviderContractInstallationError::without_reference(
                ProviderContractInstallationErrorKind::InvalidMutationRule,
                "provider.mutation.rule.join",
            ));
        }
        Ok(())
    }

    #[cfg(feature = "native_rule_bootstrap")]
    fn installed_contract_registration_error<'a>(
        error: EngineError,
    ) -> InstalledContractPackageError<'a> {
        match error {
            EngineError::DuplicateRuleName(name) => {
                InstalledContractPackageError::DuplicateRuleName { name }
            }
            EngineError::DuplicateRuleId(rule_id) => {
                InstalledContractPackageError::DuplicateRuleId { rule_id }
            }
            EngineError::DuplicateContractQueryObserver(op_id) => {
                InstalledContractPackageError::DuplicateInstalledQueryOperation { op_id }
            }
            EngineError::ProviderOperationConflict(op_id) => {
                InstalledContractPackageError::ProviderOperationConflict { op_id }
            }
            EngineError::MissingJoinFn => InstalledContractPackageError::MissingJoinFn,
            _ => InstalledContractPackageError::InternalRegistrationFailure {
                reason: "unexpected engine registration error after package preflight",
            },
        }
    }

    #[cfg(feature = "native_rule_bootstrap")]
    fn preflight_installed_contract_package<'a>(
        &self,
        record: &InstalledContractPackageRecord,
        mutation_handlers: &[ContractMutationHandler],
    ) -> Result<(), InstalledContractPackageError<'a>> {
        if self
            .installed_contract_packages
            .contains_key(&record.package_id)
        {
            return Err(InstalledContractPackageError::DuplicatePackage {
                package_id: record.package_id,
            });
        }
        for op_id in &record.mutation_op_ids {
            #[cfg(feature = "trusted_runtime")]
            if self.provider_contract_mutation_packages.contains_key(op_id) {
                return Err(InstalledContractPackageError::ProviderOperationConflict {
                    op_id: *op_id,
                });
            }
            if self.contract_mutation_handlers.contains_key(op_id) {
                return Err(
                    InstalledContractPackageError::DuplicateInstalledMutationOperation {
                        op_id: *op_id,
                    },
                );
            }
        }
        for op_id in &record.query_op_ids {
            #[cfg(feature = "trusted_runtime")]
            if self.provider_contract_mutation_packages.contains_key(op_id) {
                return Err(InstalledContractPackageError::ProviderOperationConflict {
                    op_id: *op_id,
                });
            }
            if self.contract_query_observers.contains_key(op_id)
                || self.contract_query_observer_packages.contains_key(op_id)
            {
                return Err(
                    InstalledContractPackageError::DuplicateInstalledQueryOperation {
                        op_id: *op_id,
                    },
                );
            }
        }
        for handler in mutation_handlers {
            if self.rules.contains_key(handler.rule.name) {
                return Err(InstalledContractPackageError::DuplicateRuleName {
                    name: handler.rule.name,
                });
            }
            if self.rules_by_id.contains_key(&handler.rule.id) {
                return Err(InstalledContractPackageError::DuplicateRuleId {
                    rule_id: handler.rule.id,
                });
            }
            if matches!(handler.rule.conflict_policy, ConflictPolicy::Join)
                && handler.rule.join_fn.is_none()
            {
                return Err(InstalledContractPackageError::MissingJoinFn);
            }
        }
        Ok(())
    }

    /// Returns the package id that installed a mutation operation id.
    #[cfg(feature = "native_rule_bootstrap")]
    #[must_use]
    pub fn installed_contract_mutation_package_id(
        &self,
        op_id: u32,
    ) -> Option<&InstalledContractPackageId> {
        self.contract_mutation_handlers.get(&op_id)
    }

    /// Returns contract evidence for the installed package that owns a mutation op id.
    #[cfg(feature = "native_rule_bootstrap")]
    #[must_use]
    pub fn installed_contract_mutation_evidence(
        &self,
        op_id: u32,
    ) -> Option<crate::ContractEvidenceIdentity> {
        let package_id = self.contract_mutation_handlers.get(&op_id)?;
        self.installed_contract_packages
            .get(package_id)
            .map(|record| record.evidence_identity(op_id, crate::ContractOperationKind::Mutation))
    }

    /// Returns the provider-native package id that installed a mutation operation.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    #[must_use]
    pub fn installed_provider_contract_mutation_package_id(
        &self,
        op_id: u32,
    ) -> Option<InstalledProviderContractPackageIdV1> {
        self.provider_contract_mutation_packages
            .get(&op_id)
            .copied()
    }

    /// Returns provider-native evidence for the installed package that owns a mutation.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    #[must_use]
    pub fn installed_provider_contract_mutation_evidence_v1(
        &self,
        op_id: u32,
    ) -> Option<crate::ProviderContractEvidenceIdentityV1> {
        let package_id = self.provider_contract_mutation_packages.get(&op_id)?;
        self.installed_provider_contract_packages
            .get(package_id)?
            .mutation_evidence_v1(op_id)
    }

    /// Returns one installed provider-native package by its deterministic id.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    #[must_use]
    pub fn installed_provider_contract_package(
        &self,
        package_id: &InstalledProviderContractPackageIdV1,
    ) -> Option<&InstalledProviderContractPackageRecordV1> {
        self.installed_provider_contract_packages.get(package_id)
    }

    /// Returns the installed provider-native package for an exact package root.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    #[must_use]
    pub fn installed_provider_contract_package_by_reference(
        &self,
        package_reference: &ProviderPackageReferenceV1,
    ) -> Option<&InstalledProviderContractPackageRecordV1> {
        let package_id = self
            .installed_provider_contract_package_references
            .get(package_reference)?;
        self.installed_provider_contract_packages.get(package_id)
    }

    /// Returns the installed read-only inverse law for a mutation operation.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub(crate) fn installed_contract_inverse_handler(
        &self,
        op_id: u32,
    ) -> Option<&ContractInverseHandler> {
        self.contract_inverse_handlers.get(&op_id)
    }

    /// Returns the package id that installed a query operation id.
    #[cfg(feature = "native_rule_bootstrap")]
    #[must_use]
    pub fn installed_contract_query_package_id(
        &self,
        op_id: u32,
    ) -> Option<&InstalledContractPackageId> {
        self.contract_query_observer_packages.get(&op_id)
    }

    /// Begins a new transaction and returns its identifier.
    #[must_use]
    pub fn begin(&mut self) -> TxId {
        // Increment with wrap and ensure we never produce 0 (reserved invalid).
        self.tx_counter = self.tx_counter.wrapping_add(1);
        if self.tx_counter == 0 {
            self.tx_counter = 1;
        }
        self.live_txs.insert(self.tx_counter);
        TxId::from_raw(self.tx_counter)
    }

    /// Queues a rewrite for execution if it matches the provided scope.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownTx`] if the transaction is invalid, or
    /// [`EngineError::UnknownRule`] if the named rule is not registered.
    ///
    /// # Panics
    /// Panics only if internal rule tables are corrupted (should not happen
    /// when rules are registered via `register_rule`).
    pub fn apply(
        &mut self,
        tx: TxId,
        rule_name: &str,
        scope: &NodeId,
    ) -> Result<ApplyResult, EngineError> {
        self.apply_in_warp(tx, self.current_root.warp_id, rule_name, scope, &[])
    }

    /// Queues a rewrite for execution within a specific warp instance.
    ///
    /// `descent_stack` is the chain of attachment slots (root → … → current)
    /// that establishes reachability for this instance. For Stage B1
    /// determinism, any match/exec inside a descended instance must record
    /// READs of every `AttachmentKey` in this stack so that changing a descent
    /// pointer deterministically invalidates the match.
    ///
    /// # Errors
    /// Returns:
    /// - [`EngineError::UnknownTx`] if `tx` is invalid or already closed.
    /// - [`EngineError::UnknownRule`] if `rule_name` was not registered.
    /// - [`EngineError::UnknownWarp`] if `warp_id` does not exist.
    /// - [`EngineError::InternalCorruption`] if an internal rule table invariant is violated
    ///   (should not occur when using the public registration APIs).
    pub fn apply_in_warp(
        &mut self,
        tx: TxId,
        warp_id: WarpId,
        rule_name: &str,
        scope: &NodeId,
        descent_stack: &[AttachmentKey],
    ) -> Result<ApplyResult, EngineError> {
        if tx.value() == 0 || !self.live_txs.contains(&tx.value()) {
            return Err(EngineError::UnknownTx);
        }
        let Some(rule) = self.rules.get(rule_name) else {
            return Err(EngineError::UnknownRule(rule_name.to_owned()));
        };
        let Some(store) = self.state.store(&warp_id) else {
            return Err(EngineError::UnknownWarp(warp_id));
        };
        let view = GraphView::new(store);
        let matches = (rule.matcher)(view, scope);
        if !matches {
            return Ok(ApplyResult::NoMatch);
        }

        let scope_key = NodeKey {
            warp_id,
            local_id: *scope,
        };
        let scope_fp = scope_hash(&rule.id, &scope_key);
        let mut footprint = (rule.compute_footprint)(view, scope);
        // Stage B1 law: any match/exec inside a descended instance must READ
        // every attachment slot in the descent chain.
        for key in descent_stack {
            footprint.a_read.insert(*key);
        }
        let Some(&compact_rule) = self.compact_rule_ids.get(&rule.id) else {
            return Err(EngineError::InternalCorruption(
                "missing compact rule id for a registered rule",
            ));
        };
        self.scheduler.enqueue(
            tx,
            PendingRewrite {
                rule_id: rule.id,
                compact_rule,
                scope_hash: scope_fp,
                scope: scope_key,
                footprint,
                phase: RewritePhase::Matched,
                origin: OpOrigin {
                    intent_id: 0,
                    rule_id: compact_rule.0,
                    match_ix: 0,
                    op_ix: 0,
                },
            },
        );

        Ok(ApplyResult::Applied)
    }

    /// Executes all pending rewrites for the transaction and produces a snapshot.
    ///
    /// # Errors
    /// - Returns [`EngineError::UnknownTx`] if `tx` does not refer to a live transaction.
    /// - Returns [`EngineError::InternalCorruption`] if internal rule tables are
    ///   corrupted (e.g., a reserved rewrite references a missing rule).
    pub fn commit(&mut self, tx: TxId) -> Result<Snapshot, EngineError> {
        let (snapshot, _receipt, _patch) = self.commit_with_receipt(tx)?;
        Ok(snapshot)
    }

    /// Commits a batch of admitted ingress envelopes against a worldline frontier state.
    ///
    /// This uses a fresh scheduler/transaction context for the commit while
    /// temporarily swapping the supplied worldline's mutable state into the
    /// engine. Rules, identifiers, policy, worker configuration, and bus
    /// configuration remain engine-owned.
    pub fn commit_with_state(
        &mut self,
        state: &mut WorldlineState,
        admitted: &[IngressEnvelope],
    ) -> Result<CommitOutcome, EngineError> {
        // No undo journal is kept here, so the commit's touch log is dropped.
        self.commit_runtime_batch(state, admitted, None)
            .map(|(outcome, _touches)| outcome)
    }

    /// Commits a batch of admitted submissions and seals the tick's
    /// attribution section (#873).
    ///
    /// `submission_ids[i]` is the accepted submission behind `admitted[i]`.
    /// The section records, for each distinct submission, the receipt entries
    /// that carry its decision, or that no command rule matched it. Sealing
    /// fails when a decision and the receipt disagree, or when a receipt
    /// entry belongs to no admitted submission.
    pub(crate) fn commit_attributed_with_state(
        &mut self,
        state: &mut WorldlineState,
        admitted: &[IngressEnvelope],
        submission_ids: &[Hash],
    ) -> Result<(CommitOutcome, crate::warp_state::WarpStateTouches), EngineError> {
        if admitted.len() != submission_ids.len() {
            return Err(EngineError::TickAttributionMismatch(
                "the submission list is not parallel to the admitted batch",
            ));
        }
        self.commit_runtime_batch(state, admitted, Some(submission_ids))
    }

    fn commit_runtime_batch(
        &mut self,
        state: &mut WorldlineState,
        admitted: &[IngressEnvelope],
        submission_ids: Option<&[Hash]>,
    ) -> Result<(CommitOutcome, crate::warp_state::WarpStateTouches), EngineError> {
        let mut guard = RuntimeCommitStateGuard::enter(self, state);

        let result = (|| {
            let tx = guard.engine.begin();
            let mut seen_ingress = BTreeSet::new();
            let mut decided = Vec::with_capacity(admitted.len());

            for (index, envelope) in admitted.iter().enumerate() {
                if !seen_ingress.insert(envelope.ingress_id()) {
                    continue;
                }
                let event_id = guard.engine.materialize_runtime_ingress_event(envelope)?;
                let matched = guard.engine.enqueue_first_matching_command(tx, &event_id)?;
                if let Some(submission_ids) = submission_ids {
                    decided.push(RuntimeSubmissionDecision {
                        submission_id: submission_ids[index],
                        event_id,
                        matched,
                    });
                }
            }

            // The touch log began when the guard entered, so this patch's ops
            // are the whole runtime batch's delta: ingress materialization
            // and the commit together.
            let (mut snapshot, mut receipt, combined_patch) =
                guard.engine.commit_with_receipt(tx)?;
            #[cfg(any(test, feature = "delta_validate"))]
            assert_eq!(
                combined_patch.ops(),
                crate::tick_patch::diff_state(
                    guard.state_before_runtime_commit(),
                    &guard.engine.state
                )
                .as_slice(),
                "the touched-slot delta must equal the full-state diff"
            );
            if submission_ids.is_some() {
                receipt = seal_runtime_attribution(receipt, &decided)?;
                snapshot.decision_digest = receipt.digest();
            }
            snapshot.patch_digest = combined_patch.digest();
            // An attributed tick's commit hash binds its receipt (v3); an
            // engine-direct commit has no section and keeps v2 (#873).
            snapshot.hash = crate::snapshot::compute_commit_hash_for_receipt(
                &snapshot.state_root,
                &snapshot.parents,
                &snapshot.patch_digest,
                snapshot.policy_id,
                Some(&receipt),
            );
            guard.engine.last_snapshot = Some(snapshot.clone());
            if let Some((recorded_snapshot, recorded_receipt, recorded_patch)) =
                guard.engine.tick_history.last_mut()
            {
                *recorded_snapshot = snapshot.clone();
                *recorded_receipt = receipt.clone();
                *recorded_patch = combined_patch.clone();
            }
            Ok(CommitOutcome {
                snapshot,
                receipt,
                patch: combined_patch,
            })
        })();

        match result {
            Ok(outcome) => {
                let touches = guard.finish_success();
                Ok((outcome, touches))
            }
            Err(err) => Err(err),
        }
    }

    /// Executes all pending rewrites for the transaction, producing both a snapshot and a tick receipt.
    ///
    /// The receipt records (in canonical plan order) which candidates were accepted vs rejected.
    /// For rejected candidates, it also records which earlier applied candidates blocked them
    /// (a minimal blocking-causality witness / poset edge list, per Paper II).
    ///
    /// This method also produces a delta tick patch (Paper III): a replayable boundary artifact
    /// whose digest is committed into the v2 commit hash.
    ///
    /// A commit that fails closes its transaction. Whether it returns an error
    /// or a rule panics out of it, `tx` is no longer live afterwards: applying
    /// to it or committing it again returns [`EngineError::UnknownTx`], and new
    /// work needs a new transaction. Committing a transaction again after a
    /// failed attempt is unsupported, so it is refused rather than judged
    /// against what the failed attempt left behind.
    ///
    /// # Errors
    /// - Returns [`EngineError::UnknownTx`] if `tx` does not refer to a live
    ///   transaction, including one whose earlier commit failed.
    /// - Returns [`EngineError::InternalCorruption`] if internal rule tables are
    ///   corrupted (e.g., a reserved rewrite references a missing rule), or if
    ///   the tick's ops cannot be applied to the state.
    ///
    /// # Panics
    ///
    /// Panics if delta validation is enabled and the `SnapshotAccumulator` produces
    /// a different `state_root` than the legacy computation, and propagates a
    /// panic raised by a rule. Either way the transaction is closed first.
    pub fn commit_with_receipt(
        &mut self,
        tx: TxId,
    ) -> Result<(Snapshot, TickReceipt, WarpTickPatchV1), EngineError> {
        if tx.value() == 0 || !self.live_txs.contains(&tx.value()) {
            return Err(EngineError::UnknownTx);
        }
        // Unwind safety is asserted, not inferred: a panic inside the commit
        // can leave the engine part-way through the tick. The transaction is
        // closed below either way, and the panic is resumed to the caller.
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.commit_live_tx(tx)));
        match outcome {
            Ok(Ok(committed)) => Ok(committed),
            Ok(Err(err)) => {
                self.close_failed_tx(tx);
                Err(err)
            }
            Err(panic) => {
                self.close_failed_tx(tx);
                std::panic::resume_unwind(panic)
            }
        }
    }

    /// Closes a transaction whose commit failed, releasing its reservations.
    ///
    /// Unlike [`Self::abort`], it leaves the rest of the engine as the failed
    /// attempt left it. The attempt's footprint evidence stays readable
    /// through [`Self::last_aborted_execution_footprints`]. The materialization
    /// bus and the cached materialization results are not cleared: they hold
    /// the previous successful commit's results unless the attempt failed
    /// after finalizing its own.
    fn close_failed_tx(&mut self, tx: TxId) {
        self.live_txs.remove(&tx.value());
        self.scheduler.finalize_tx(tx);
    }

    /// The body of [`Self::commit_with_receipt`] for a transaction known to be live.
    fn commit_live_tx(
        &mut self,
        tx: TxId,
    ) -> Result<(Snapshot, TickReceipt, WarpTickPatchV1), EngineError> {
        self.last_execution_footprints = std::sync::Arc::default();
        self.last_aborted_execution_footprints = std::sync::Arc::default();
        let policy_id = self.policy_id;
        let rule_pack_id = self.compute_rule_pack_id();
        // Drain pending to form the ready set and compute a plan digest over its canonical order.
        let drained = self.scheduler.drain_for_tx(tx);
        let plan_digest = compute_plan_digest(&drained);

        let ReserveOutcome {
            receipt,
            reserved: reserved_rewrites,
            in_slots,
            out_slots,
        } = self.reserve_for_receipt(tx, drained)?;

        // Deterministic digest of the ordered rewrites we will apply.
        let rewrites_digest = compute_rewrites_digest(&reserved_rewrites);

        // The delta is computed from the slots this tick touches. A runtime
        // batch's guard has already begun the log, so its delta also covers
        // the batch's ingress materialization. Otherwise this commit owns the
        // log and starts it fresh, discarding anything an aborted commit left.
        let owns_touch_log = !self.runtime_batch_touch_log;
        if owns_touch_log {
            self.state.begin_touch_log();
        }
        // Validation builds compare the delta against a full copy.
        #[cfg(any(test, feature = "delta_validate"))]
        let state_before = self.state.clone();

        // Rule executors run here. If one panics, the recording ends with
        // this scope, before the panic leaves the commit, so no store log
        // keeps capturing priors for writes made outside any tick.
        let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(any(test, feature = "delta_validate"))]
            let applied = self.apply_reserved_rewrites(reserved_rewrites, &state_before);
            #[cfg(not(any(test, feature = "delta_validate")))]
            let applied = self.apply_reserved_rewrites(reserved_rewrites);
            applied
        }));
        let applied = match applied {
            Ok(applied) => applied,
            Err(panic) => {
                if owns_touch_log {
                    self.state.end_touch_log();
                }
                std::panic::resume_unwind(panic);
            }
        };
        if applied.is_err() && owns_touch_log {
            self.state.end_touch_log();
        }
        #[cfg(feature = "delta_validate")]
        let delta_ops = applied?;
        #[cfg(not(feature = "delta_validate"))]
        let _ = applied?;

        // Finalize materialization bus and store results.
        // Note: Rules don't emit yet (requires executor signature change), but the
        // bus is wired in and ready. When rules do emit, this will capture their output.
        //
        // The FinalizeReport partitions channels into successes and errors:
        // - `channels`: Successfully finalized outputs
        // - `errors`: Channels that failed (e.g., StrictSingle conflicts)
        //
        // We store both. A non-empty `errors` list indicates boundary errors:
        // state committed successfully, but some materialization channels failed.
        // Callers can inspect `last_materialization_errors()` to handle this.
        let mat_report = self.bus.finalize();
        self.last_materialization = mat_report.channels;
        self.last_materialization_errors = mat_report.errors;

        // Delta tick patch (Paper III boundary artifact).
        let ops = crate::tick_patch::touched_diff(&self.state);
        #[cfg(any(test, feature = "delta_validate"))]
        if owns_touch_log {
            assert_eq!(
                ops,
                crate::tick_patch::diff_state(&state_before, &self.state),
                "the touched-slot delta must equal the full-state diff"
            );
        }
        if owns_touch_log {
            self.state.end_touch_log();
        }
        let patch = WarpTickPatchV1::new(
            policy_id,
            rule_pack_id,
            TickCommitStatus::Committed,
            in_slots,
            out_slots,
            ops,
        );
        let patch_digest = patch.digest();

        // An application-profile worldline (M2) commits its advanced
        // application trie, and does not walk the graph.
        #[cfg(feature = "application_root_profile")]
        let application_state_root = self.runtime_application_trie.take().map(|trie| {
            let advanced = trie
                .advanced(&self.state, patch.ops(), patch.out_slots())
                .unwrap_or_else(|| crate::application_root::ApplicationTrie::rebuild(&self.state));
            #[cfg(feature = "delta_validate")]
            assert_eq!(
                advanced.root(),
                crate::application_root::ApplicationTrie::rebuild(&self.state).root(),
                "the incremental application root must equal its full rebuild"
            );
            let root = crate::application_root::profile_tagged_state_root(&advanced.root());
            self.runtime_application_trie_after = Some(advanced);
            root
        });
        #[cfg(all(feature = "delta_validate", feature = "application_root_profile"))]
        let legacy_profile = application_state_root.is_none();
        #[cfg(all(feature = "delta_validate", not(feature = "application_root_profile")))]
        let legacy_profile = true;
        #[cfg(feature = "application_root_profile")]
        let state_root = match application_state_root {
            Some(root) => root,
            None => crate::snapshot::compute_state_root_with(
                &self.state,
                &self.current_root,
                &mut self.state_root_scratch,
            ),
        };
        #[cfg(not(feature = "application_root_profile"))]
        let state_root = crate::snapshot::compute_state_root_with(
            &self.state,
            &self.current_root,
            &mut self.state_root_scratch,
        );

        #[cfg(feature = "delta_validate")]
        if legacy_profile {
            use crate::snapshot_accum::SnapshotAccumulator;

            let mut accumulator = SnapshotAccumulator::from_warp_state(&state_before);
            accumulator.apply_ops(delta_ops);

            // Use placeholder values for schema_hash and tick since WSC bytes aren't used yet
            let schema_hash = [0u8; 32];
            let tick = tx.value();

            let accum_output = accumulator.build(&self.current_root, schema_hash, tick);

            assert_eq!(
                state_root, accum_output.state_root,
                "SnapshotAccumulator state_root mismatch: legacy={:?} vs accumulator={:?}",
                state_root, accum_output.state_root
            );
        }

        let parents: Vec<Hash> = self
            .last_snapshot
            .as_ref()
            .map(|s| vec![s.hash])
            .unwrap_or_default();
        // `decision_digest` is reserved for Aion tie-breaks; in the spike we use the tick receipt digest
        // to commit to accepted/rejected decisions in a deterministic way.
        let decision_digest: Hash = receipt.digest();
        let hash = crate::snapshot::compute_commit_hash_v2(
            &state_root,
            &parents,
            &patch_digest,
            policy_id,
        );
        let snapshot = Snapshot {
            root: self.current_root,
            hash,
            state_root,
            parents,
            plan_digest,
            decision_digest,
            rewrites_digest,
            patch_digest,
            policy_id,
            tx,
        };
        self.last_snapshot = Some(snapshot.clone());
        self.tick_history
            .push((snapshot.clone(), receipt.clone(), patch.clone()));
        // The tick is sealed: its patch applied and its snapshot, receipt and
        // history entry exist. Only now does its execution evidence become
        // retained evidence.
        self.last_execution_footprints =
            std::mem::take(&mut self.last_aborted_execution_footprints);
        // Mark transaction as closed/inactive and finalize scheduler accounting.
        self.live_txs.remove(&tx.value());
        self.scheduler.finalize_tx(tx);
        Ok((snapshot, receipt, patch))
    }

    /// Aborts a transaction without committing a tick.
    ///
    /// This closes the transaction and releases any resources reserved in the scheduler.
    /// Also clears pending materialization emissions (`bus`), as well as the cached results
    /// from the previous successful commit (`last_materialization` and `last_materialization_errors`).
    /// This invalidation ensures that stale materialization state is not observed after an abort.
    pub fn abort(&mut self, tx: TxId) {
        self.live_txs.remove(&tx.value());
        self.scheduler.finalize_tx(tx);
        self.bus.clear();
        self.last_execution_footprints = std::sync::Arc::default();
        self.last_aborted_execution_footprints = std::sync::Arc::default();
        self.last_materialization.clear();
        self.last_materialization_errors.clear();
    }

    fn reserve_for_receipt(
        &mut self,
        tx: TxId,
        drained: Vec<PendingRewrite>,
    ) -> Result<ReserveOutcome, EngineError> {
        // Reserve phase: enforce independence against active frontier.
        let mut receipt_entries: Vec<TickReceiptEntry> = Vec::with_capacity(drained.len());
        let mut blocked_by: Vec<Vec<u32>> = Vec::with_capacity(drained.len());
        let mut reserved: Vec<PendingRewrite> = Vec::new();
        let mut reserved_entry_indices: Vec<u32> = Vec::new();
        // Built on the first rejection, so an uncontended tick pays nothing.
        let mut owners: Option<BlockerIndex> = None;

        for (entry_idx, mut rewrite) in drained.into_iter().enumerate() {
            let entry_idx_u32 = u32::try_from(entry_idx).map_err(|_| {
                EngineError::InternalCorruption("too many receipt entries to index")
            })?;
            let accepted = self.scheduler.reserve(tx, &mut rewrite);
            let blockers = if accepted {
                if let Some(owners) = owners.as_mut() {
                    owners.insert(entry_idx_u32, &rewrite.footprint);
                }
                Vec::new()
            } else {
                let owners = owners.get_or_insert_with(|| {
                    let mut index = BlockerIndex::default();
                    for (prior, prior_idx) in reserved.iter().zip(&reserved_entry_indices) {
                        index.insert(*prior_idx, &prior.footprint);
                    }
                    index
                });
                let blockers = owners.blockers(&rewrite.footprint);
                if blockers.is_empty() {
                    // `reserve()` currently returns `false` exclusively on footprint
                    // conflicts (see scheduler reserve rustdoc). If additional rejection
                    // reasons are added, update the scheduler contract and this attribution
                    // logic accordingly.
                    return Err(EngineError::InternalCorruption(
                        "scheduler rejected rewrite but no blockers were found",
                    ));
                }
                blockers
            };
            receipt_entries.push(TickReceiptEntry {
                rule_id: rewrite.rule_id,
                scope_hash: rewrite.scope_hash,
                scope: rewrite.scope,
                disposition: if accepted {
                    TickReceiptDisposition::Applied
                } else {
                    // NOTE: reserve() currently returns `false` exclusively on
                    // footprint conflicts (see scheduler reserve rustdoc).
                    // If additional rejection reasons are added, update this mapping.
                    TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict)
                },
            });
            if accepted {
                reserved.push(rewrite);
                reserved_entry_indices.push(entry_idx_u32);
            }
            blocked_by.push(blockers);
        }
        // The scheduler's conflict sets already hold the union of the
        // reserved footprints, once each; the tick's slots are read from them.
        let (in_slots, out_slots) = self.scheduler.take_reserved_slots(tx);

        Ok(ReserveOutcome {
            receipt: TickReceipt::new(tx, receipt_entries, blocked_by),
            reserved,
            in_slots,
            out_slots,
        })
    }

    fn apply_reserved_rewrites(
        &mut self,
        rewrites: Vec<PendingRewrite>,
        #[cfg(any(test, feature = "delta_validate"))] state_before: &WarpState,
    ) -> Result<Vec<WarpOp>, EngineError> {
        use crate::tick_patch::WarpTickPatchV1;

        // Defensive guardrail: clamp workers to valid range
        let workers = self.worker_count.clamp(1, NUM_SHARDS);

        // Phase 6 parallel execution: Group by warp_id and execute in parallel per warp.
        // BTreeMap ensures deterministic iteration order (WarpId: Ord from [u8; 32]).

        // 1. Pre-validate all rewrites and group by warp_id
        let mut by_warp: BTreeMap<WarpId, Vec<(PendingRewrite, RuleExecutor, &'static str, u32)>> =
            BTreeMap::new();
        for (evidence_sequence, rewrite) in rewrites.into_iter().enumerate() {
            let evidence_sequence = u32::try_from(evidence_sequence).map_err(|_| {
                EngineError::InternalCorruption("too many execution records to index")
            })?;
            let id = rewrite.compact_rule;
            let (executor, rule_name) = {
                let Some(rule) = self.rule_by_compact(id) else {
                    debug_assert!(false, "missing rule for compact id: {id:?}");
                    return Err(EngineError::InternalCorruption(
                        "missing rule for compact id during commit",
                    ));
                };
                (rule.executor, rule.name)
            };
            // Validate store exists for this warp
            if self.state.store(&rewrite.scope.warp_id).is_none() {
                debug_assert!(
                    false,
                    "missing store for warp id: {:?}",
                    rewrite.scope.warp_id
                );
                return Err(EngineError::UnknownWarp(rewrite.scope.warp_id));
            }
            by_warp.entry(rewrite.scope.warp_id).or_default().push((
                rewrite,
                executor,
                rule_name,
                evidence_sequence,
            ));
        }

        // Collect per-item guard metadata (cfg-gated) for post-shard guard construction
        #[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
        #[cfg(not(feature = "unsafe_graph"))]
        let guard_meta = collect_guard_metadata(&by_warp);

        // 2. Convert to ExecItems and build work units (cross-warp parallelism)
        let items_by_warp = by_warp.into_iter().map(|(warp_id, warp_rewrites)| {
            let items: Vec<ExecItem> = warp_rewrites
                .into_iter()
                .map(|(rw, exec, name, evidence_sequence)| {
                    #[cfg(all(
                        any(debug_assertions, feature = "footprint_enforce_release"),
                        not(feature = "unsafe_graph")
                    ))]
                    {
                        let is_system = matches!(
                            name,
                            crate::inbox::DISPATCH_INBOX_RULE_NAME
                                | crate::inbox::ACK_PENDING_RULE_NAME
                        );
                        if is_system {
                            ExecItem::new_system(
                                evidence_sequence,
                                exec,
                                rw.scope.local_id,
                                rw.origin,
                            )
                        } else {
                            ExecItem::from_rule_executor(
                                evidence_sequence,
                                exec,
                                rw.scope.local_id,
                                rw.origin,
                            )
                        }
                    }
                    #[cfg(any(
                        not(any(debug_assertions, feature = "footprint_enforce_release")),
                        feature = "unsafe_graph"
                    ))]
                    {
                        let _ = name;
                        ExecItem::from_rule_executor(
                            evidence_sequence,
                            exec,
                            rw.scope.local_id,
                            rw.origin,
                        )
                    }
                })
                .collect();
            (warp_id, items)
        });

        // Build (warp, shard) work units - canonical ordering preserved
        // mut required when footprint enforcement is active (cfg-gated below).
        #[allow(unused_mut)]
        let mut units = build_work_units(items_by_warp);

        // Attach guards to work units (cfg-gated)
        #[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
        #[cfg(not(feature = "unsafe_graph"))]
        attach_footprint_guards(&mut units, &guard_meta)?;

        // Cap workers at unit count (no point spawning more threads than work)
        let capped_workers = workers.min(units.len().max(1));

        // Execute all units across warps (the only cross-warp spawn site; one
        // worker runs inline on this thread). Views are resolved per unit and
        // dropped before the next unit.
        let worker_results =
            execute_work_queue(&units, capped_workers, |warp_id| self.state.store(warp_id));

        // 3. Merge deltas into canonical op sequence
        let ops = merge_parallel_deltas(
            worker_results,
            &mut self.last_execution_footprints,
            &mut self.last_aborted_execution_footprints,
        )?;

        // 4. Apply the merged ops to the state
        let patch = WarpTickPatchV1::new(
            self.policy_id,
            self.compute_rule_pack_id(),
            crate::tick_patch::TickCommitStatus::Committed,
            Vec::new(), // in_slots
            Vec::new(), // out_slots
            ops.clone(),
        );
        patch.apply_to_state(&mut self.state).map_err(|_| {
            EngineError::InternalCorruption("apply_reserved_rewrites: failed to apply ops")
        })?;

        #[cfg(any(test, feature = "delta_validate"))]
        {
            use crate::tick_delta::{assert_delta_matches_diff, effective_ops};
            use crate::tick_patch::diff_state;

            // Filter delta to only ops that actually changed state (removes no-ops
            // like SetAttachment with same value already present).
            let eff = effective_ops(state_before, &ops);
            let diff_ops = diff_state(state_before, &self.state);
            assert_delta_matches_diff(&eff, &diff_ops);
        }

        Ok(ops)
    }

    /// Returns a snapshot for the current graph state without executing rewrites.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        // Build a lightweight snapshot view of the current state using the
        // same v2 commit hash shape (parents + state_root + patch_digest) but
        // with empty diagnostic digests. This makes it explicit that no rewrites
        // were applied while keeping the structure stable for callers/tools.
        let state_root = compute_state_root(&self.state, &self.current_root);
        let parents: Vec<Hash> = self
            .last_snapshot
            .as_ref()
            .map(|s| vec![s.hash])
            .unwrap_or_default();
        // Canonical empty digests match commit() behaviour when no rewrites are pending.
        let zero_digest: Hash = crate::constants::digest_len0_u64();
        let empty_digest: Hash = zero_digest;
        let decision_empty: Hash = zero_digest;
        let policy_id = self.policy_id;
        let rule_pack_id = self.compute_rule_pack_id();
        let patch_digest = WarpTickPatchV1::new(
            policy_id,
            rule_pack_id,
            TickCommitStatus::Committed,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .digest();
        let hash = compute_commit_hash_v2(&state_root, &parents, &patch_digest, policy_id);
        Snapshot {
            root: self.current_root,
            hash,
            state_root,
            parents,
            plan_digest: empty_digest,
            decision_digest: decision_empty,
            rewrites_digest: empty_digest,
            patch_digest,
            policy_id,
            tx: TxId::from_raw(self.tx_counter),
        }
    }

    /// Returns a snapshot view over an external worldline frontier state.
    #[must_use]
    pub fn snapshot_for_state(&self, state: &WorldlineState) -> Snapshot {
        // The worldline's own recipe: the legacy reachable root, or under an
        // application profile (M2) the tagged application root.
        let state_root = state.recomputed_state_root();
        let parents: Vec<Hash> = state
            .last_snapshot
            .as_ref()
            .map(|s| vec![s.hash])
            .unwrap_or_default();
        let zero_digest: Hash = crate::constants::digest_len0_u64();
        let patch_digest = WarpTickPatchV1::new(
            self.policy_id,
            self.compute_rule_pack_id(),
            TickCommitStatus::Committed,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .digest();
        let hash = compute_commit_hash_v2(&state_root, &parents, &patch_digest, self.policy_id);
        Snapshot {
            root: state.root,
            hash,
            state_root,
            parents,
            plan_digest: zero_digest,
            decision_digest: zero_digest,
            rewrites_digest: zero_digest,
            patch_digest,
            policy_id: self.policy_id,
            tx: TxId::from_raw(state.tx_counter),
        }
    }

    /// Returns the stored snapshot for a historical worldline tick.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidTickIndex`] if the tick does not exist in
    /// the worldline's local history.
    pub fn snapshot_at_state(
        &self,
        state: &WorldlineState,
        tick_index: usize,
    ) -> Result<Snapshot, EngineError> {
        let ledger_len = state.tick_history.len();
        state
            .tick_history
            .get(tick_index)
            .map(|(snapshot, _, _)| snapshot.clone())
            .ok_or(EngineError::InvalidTickIndex(tick_index, ledger_len))
    }

    /// Returns the root key used by the engine's default state.
    #[must_use]
    pub fn root_key(&self) -> NodeKey {
        self.current_root
    }

    /// Returns a cloned view of the current warp's graph store (for tests/tools).
    ///
    /// This is a snapshot-only view; mutations must go through engine APIs.
    ///
    /// # Panics
    ///
    /// Panics if the root warp store doesn't exist, which indicates a bug in
    /// engine construction (the root store should always be present).
    #[must_use]
    #[allow(clippy::expect_used)] // Documented panic: root store missing is a construction bug
    pub fn store_clone(&self) -> GraphStore {
        let warp_id = self.current_root.warp_id;
        self.state
            .store(&warp_id)
            .cloned()
            .expect("root warp store missing - engine construction bug")
    }

    /// Legacy ingest helper: ingests an inbox event from a [`crate::attachment::AtomPayload`].
    ///
    /// This method exists for older call sites that pre-wrap intent bytes in an
    /// atom payload and/or provide an arrival `seq`.
    ///
    /// Canonical semantics:
    /// - `payload.bytes` are treated as `intent_bytes` and forwarded to [`Engine::ingest_intent`].
    /// - `seq` is ignored for identity; event nodes are content-addressed by `intent_id`.
    /// - Invalid intent envelopes are ignored deterministically (no graph mutation).
    ///
    /// For debugging only, the provided `(seq, payload)` is recorded in an in-memory
    /// log when the intent is newly accepted.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the current warp store is missing.
    pub fn ingest_inbox_event(
        &mut self,
        seq: u64,
        payload: &crate::attachment::AtomPayload,
    ) -> Result<(), EngineError> {
        // Legacy API retained for compatibility with older call sites. The new
        // canonical ingress is content-addressed (`intent_id = H(intent_bytes)`)
        // via [`Engine::ingest_intent`]; the `seq` input is ignored for identity.
        //
        // We still record the provided `seq` in the in-memory intent log for
        // debugging, but it has no effect on graph identity or hashing.
        let intent_bytes = payload.bytes.as_ref();
        let disposition = self.ingest_intent(intent_bytes)?;
        if let IngestDisposition::Accepted { .. } = disposition {
            self.intent_log.push((seq, payload.clone()));
        }
        Ok(())
    }

    /// Ingest a canonical intent envelope (`intent_bytes`) into the runtime inbox.
    ///
    /// This is the causality-first boundary for writes:
    /// - `intent_id = H(intent_bytes)` is computed immediately (domain-separated).
    /// - The event node id is derived from `intent_id` (content-addressed), not arrival order.
    /// - Ingress is idempotent: re-ingesting identical `intent_bytes` returns `Duplicate` and
    ///   does not create additional ledger entries or pending edges.
    ///
    /// Inbox mechanics (pending vs. applied) are tracked via edges:
    /// - While pending, an edge of type `edge:pending` exists from `sim/inbox` to the event node.
    /// - When consumed, the pending edge is deleted as queue maintenance; the event node remains
    ///   as an append-only ledger entry.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the current warp store is missing.
    pub fn ingest_intent(&mut self, intent_bytes: &[u8]) -> Result<IngestDisposition, EngineError> {
        let intent_id = crate::inbox::compute_intent_id(intent_bytes);
        let event_id = NodeId(intent_id);

        let warp_id = self.current_root.warp_id;
        let store = self
            .state
            .store_mut(&warp_id)
            .ok_or(EngineError::UnknownWarp(warp_id))?;

        let root_id = self.current_root.local_id;

        let sim_id = make_node_id("sim");
        let inbox_id = make_node_id(INBOX_PATH);

        let sim_ty = make_type_id("sim");
        let inbox_ty = make_type_id(INBOX_PATH);
        let event_ty = make_type_id(INBOX_EVENT_TYPE);

        // Structural nodes/edges (idempotent).
        store.insert_node(sim_id, NodeRecord { ty: sim_ty });
        store.insert_node(inbox_id, NodeRecord { ty: inbox_ty });

        store.insert_edge(
            root_id,
            crate::record::EdgeRecord {
                id: make_edge_id("edge:root/sim"),
                from: root_id,
                to: sim_id,
                ty: make_type_id("edge:sim"),
            },
        );
        store.insert_edge(
            sim_id,
            crate::record::EdgeRecord {
                id: make_edge_id("edge:sim/inbox"),
                from: sim_id,
                to: inbox_id,
                ty: make_type_id("edge:inbox"),
            },
        );

        if store.node(&event_id).is_some() {
            return Ok(IngestDisposition::Duplicate { intent_id });
        }

        // Ledger entry: immutable event node keyed by content hash.
        store.insert_node(event_id, NodeRecord { ty: event_ty });
        let payload = crate::attachment::AtomPayload::new(
            make_type_id(INTENT_ATTACHMENT_TYPE),
            bytes::Bytes::copy_from_slice(intent_bytes),
        );
        store.set_node_attachment(event_id, Some(AttachmentValue::Atom(payload)));

        // Pending queue membership (edge id derived from inbox_id + intent_id).
        store.insert_edge(
            inbox_id,
            crate::record::EdgeRecord {
                id: crate::inbox::pending_edge_id(&inbox_id, &intent_id),
                from: inbox_id,
                to: event_id,
                ty: make_type_id(PENDING_EDGE_TYPE),
            },
        );

        Ok(IngestDisposition::Accepted { intent_id })
    }

    /// Returns the number of currently pending intents in `sim/inbox`.
    ///
    /// This counts `edge:pending` edges from the inbox node; ledger nodes are
    /// append-only and are not required to remain reachable once their pending
    /// edge is removed.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the current warp store is missing.
    pub fn pending_intent_count(&self) -> Result<usize, EngineError> {
        let warp_id = self.current_root.warp_id;
        let store = self
            .state
            .store(&warp_id)
            .ok_or(EngineError::UnknownWarp(warp_id))?;
        let inbox_id = make_node_id(INBOX_PATH);
        let pending_ty = make_type_id(PENDING_EDGE_TYPE);
        Ok(store
            .edges_from(&inbox_id)
            .filter(|e| e.ty == pending_ty)
            .count())
    }

    /// Dispatches exactly one pending intent (if any) in canonical `intent_id` order.
    ///
    /// Canonical ordering is defined by ascending byte order over `intent_id`.
    ///
    /// Mechanically:
    /// - Select the pending event node with the smallest `intent_id`.
    /// - Attempt to enqueue exactly one `cmd/*` rule for that node, using stable
    ///   rule id order as the tie-break when multiple handlers exist.
    /// - Enqueue `sys/ack_pending` to delete the pending edge (queue maintenance).
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownTx`] if `tx` is invalid, or
    /// [`EngineError::UnknownWarp`] if the current warp store is missing.
    pub fn dispatch_next_intent(&mut self, tx: TxId) -> Result<DispatchDisposition, EngineError> {
        let warp_id = self.current_root.warp_id;
        let store = self
            .state
            .store(&warp_id)
            .ok_or(EngineError::UnknownWarp(warp_id))?;
        let inbox_id = make_node_id(INBOX_PATH);
        let pending_ty = make_type_id(PENDING_EDGE_TYPE);

        let mut next: Option<NodeId> = None;
        for edge in store.edges_from(&inbox_id) {
            if edge.ty != pending_ty {
                continue;
            }
            let cand = edge.to;
            next = Some(next.map_or(cand, |current| current.min(cand)));
        }

        let Some(event_id) = next else {
            return Ok(DispatchDisposition::NoPending);
        };

        let handler_matched = self.enqueue_first_matching_command(tx, &event_id)?;

        // Always consume one pending intent per tick (queue maintenance).
        let _ = self.apply(tx, crate::inbox::ACK_PENDING_RULE_NAME, &event_id)?;

        Ok(DispatchDisposition::Consumed {
            intent_id: event_id.0,
            handler_matched,
        })
    }

    /// Returns the sequence of all committed ticks (Snapshot, Receipt, Patch).
    #[must_use]
    pub fn get_ledger(&self) -> &[(Snapshot, TickReceipt, WarpTickPatchV1)] {
        &self.tick_history
    }

    /// Returns canonically ordered per-Action footprints from the latest
    /// scheduler execution whose changes merged.
    ///
    /// An execution that unwinds publishes nothing here; see
    /// [`Self::last_aborted_execution_footprints`]. Posture remains part of
    /// every record and decides what it may claim.
    #[must_use]
    pub fn last_execution_footprints(&self) -> &[ExecutionFootprintEvidence] {
        &self.last_execution_footprints
    }

    /// Returns per-Action footprints from the latest execution attempt that
    /// unwound or whose commit failed after its changes merged, for a caller
    /// that deliberately catches the ordinary panic or the error and needs
    /// the exact access that caused it.
    ///
    /// The attempt committed nothing. These records are a failure artifact:
    /// they are not part of worldline state, checkpoints or history, and are
    /// cleared when the next execution starts.
    #[must_use]
    pub fn last_aborted_execution_footprints(&self) -> &[ExecutionFootprintEvidence] {
        &self.last_aborted_execution_footprints
    }

    /// Returns a shared view of the current warp state.
    #[must_use]
    pub fn state(&self) -> &WarpState {
        &self.state
    }

    /// Returns `true` when the engine has no accumulated runtime history.
    ///
    /// Fresh engines have no committed snapshots, no tick history, no live
    /// transactions, no materialization residue, no legacy inbox ingress, and
    /// a zero transaction counter. Boundary adapters that snapshot the engine
    /// into a separate runtime should reject non-fresh engines unless they can
    /// export and preserve the full runtime history.
    #[must_use]
    pub fn is_fresh_runtime_state(&self) -> bool {
        self.last_snapshot.is_none()
            && self.tick_history.is_empty()
            && self.last_execution_footprints.is_empty()
            && self.last_materialization.is_empty()
            && self.last_materialization_errors.is_empty()
            && self.live_txs.is_empty()
            && self.intent_log.is_empty()
            && !self.has_legacy_pending_ingress()
            && self.tx_counter == 0
    }

    /// Returns a mutable view of the current warp state.
    pub fn state_mut(&mut self) -> &mut WarpState {
        &mut self.state
    }

    /// Returns a shared reference to the materialization bus.
    ///
    /// The bus collects emissions from rewrite rules during a tick. Rules emit
    /// via [`ScopedEmitter`](crate::materialization::ScopedEmitter) adapters that auto-construct [`EmitKey`](crate::materialization::EmitKey)s from
    /// execution context.
    #[must_use]
    pub fn materialization_bus(&self) -> &MaterializationBus {
        &self.bus
    }

    /// Returns a mutable reference to the materialization bus.
    ///
    /// Use this to register channels with custom policies before commit:
    /// ```rust
    /// use warp_core::{make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord};
    /// use warp_core::materialization::{make_channel_id, ChannelPolicy};
    ///
    /// let mut store = GraphStore::default();
    /// let root = make_node_id("root");
    /// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
    ///
    /// let mut engine = EngineBuilder::new(store, root).build();
    /// let ch = make_channel_id("demo:ch");
    ///
    /// engine
    ///     .materialization_bus_mut()
    ///     .register_channel(ch, ChannelPolicy::StrictSingle);
    /// ```
    pub fn materialization_bus_mut(&mut self) -> &mut MaterializationBus {
        &mut self.bus
    }

    /// Returns the finalized materialization channels from the last commit.
    ///
    /// This is populated by [`Engine::commit_with_receipt`] and cleared by
    /// [`Engine::abort`]. Returns an empty slice before the first commit.
    #[must_use]
    pub fn last_materialization(&self) -> &[FinalizedChannel] {
        &self.last_materialization
    }

    /// Returns materialization errors from the last commit.
    ///
    /// # WARNING: Callers MUST check this after every commit!
    ///
    /// **Ignoring errors can lead to silent data loss.** When materialization
    /// channels fail (e.g., `StrictSingle` conflicts), the intended output is
    /// discarded. If you don't check for errors, your application may appear
    /// to work while silently dropping critical data.
    ///
    /// A non-empty list indicates boundary errors: the tick committed successfully
    /// (graph state updated, receipt generated), but one or more materialization
    /// channels failed to finalize. Common causes:
    ///
    /// - `StrictSingle` channel received multiple emissions (rule authoring bug)
    ///
    /// This is populated by [`Engine::commit_with_receipt`] and cleared by
    /// [`Engine::abort`]. Returns an empty slice if the last commit had no errors.
    #[must_use]
    pub fn last_materialization_errors(&self) -> &[ChannelConflict] {
        &self.last_materialization_errors
    }

    /// Returns `true` if the last commit had materialization boundary errors.
    ///
    /// # WARNING: Callers MUST check this after every commit!
    ///
    /// **Ignoring errors can lead to silent data loss.** When this returns `true`,
    /// one or more materialization channels failed to produce output. The graph
    /// state committed successfully, but the boundary output is incomplete.
    ///
    /// Typical usage:
    /// ```rust
    /// use warp_core::{make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord};
    /// use warp_core::materialization::{make_channel_id, ChannelPolicy};
    ///
    /// # fn main() -> Result<(), warp_core::EngineError> {
    /// let mut store = GraphStore::default();
    /// let root = make_node_id("root");
    /// store.insert_node(root, NodeRecord { ty: make_type_id("world") });
    ///
    /// let mut engine = EngineBuilder::new(store, root).build();
    /// let ch = make_channel_id("demo:ch");
    /// engine
    ///     .materialization_bus_mut()
    ///     .register_channel(ch, ChannelPolicy::StrictSingle);
    ///
    /// let tx = engine.begin();
    /// let _ = engine.commit_with_receipt(tx)?;
    ///
    /// if engine.has_materialization_errors() {
    ///     // Handle or log errors - do NOT ignore!
    ///     for err in engine.last_materialization_errors() {
    ///         let _ = err;
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// This is a convenience method equivalent to `!last_materialization_errors().is_empty()`.
    #[must_use]
    pub fn has_materialization_errors(&self) -> bool {
        !self.last_materialization_errors.is_empty()
    }

    fn enqueue_first_matching_command(
        &mut self,
        tx: TxId,
        event_id: &NodeId,
    ) -> Result<bool, EngineError> {
        for index in 0..self.canonical_cmd_rules.len() {
            let (_id, name) = self.canonical_cmd_rules[index];
            if matches!(self.apply(tx, name, event_id)?, ApplyResult::Applied) {
                return Ok(true);
            }
        }

        Ok(false)
    }

    fn materialize_runtime_ingress_event(
        &mut self,
        envelope: &IngressEnvelope,
    ) -> Result<NodeId, EngineError> {
        let event_id = NodeId(envelope.ingress_id());
        let warp_id = self.current_root.warp_id;
        let store = self
            .state
            .store_mut(&warp_id)
            .ok_or(EngineError::UnknownWarp(warp_id))?;

        if store.node(&event_id).is_none() {
            store.insert_node(
                event_id,
                NodeRecord {
                    ty: make_type_id(RUNTIME_INGRESS_EVENT_TYPE),
                },
            );
        }

        match envelope.payload() {
            IngressPayload::LocalIntent {
                intent_kind,
                intent_bytes,
            } => {
                let payload = crate::attachment::AtomPayload::new(
                    make_type_id(INTENT_ATTACHMENT_TYPE),
                    bytes::Bytes::copy_from_slice(intent_bytes),
                );
                store.set_node_attachment(event_id, Some(AttachmentValue::Atom(payload)));
                let kind_node_id = runtime_ingress_kind_node_id(intent_kind);
                if store.node(&kind_node_id).is_none() {
                    store.insert_node(
                        kind_node_id,
                        NodeRecord {
                            ty: make_type_id(RUNTIME_INGRESS_KIND_NODE_TYPE),
                        },
                    );
                }
                store.insert_edge(
                    event_id,
                    crate::record::EdgeRecord {
                        id: runtime_ingress_kind_edge_id(&event_id, &kind_node_id),
                        from: event_id,
                        to: kind_node_id,
                        ty: make_type_id(RUNTIME_INGRESS_KIND_EDGE_TYPE),
                    },
                );
                Ok(event_id)
            }
        }
    }

    fn has_legacy_pending_ingress(&self) -> bool {
        self.pending_intent_count().is_ok_and(|count| count > 0)
    }

    /// Returns a shared view of a node when it exists.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the root warp store is missing.
    pub fn node(&self, id: &NodeId) -> Result<Option<&NodeRecord>, EngineError> {
        let Some(store) = self.state.store(&self.current_root.warp_id) else {
            return Err(EngineError::UnknownWarp(self.current_root.warp_id));
        };
        Ok(store.node(id))
    }

    /// Returns the node's attachment value (if any) in the root instance.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the root warp store is missing.
    pub fn node_attachment(&self, id: &NodeId) -> Result<Option<&AttachmentValue>, EngineError> {
        let Some(store) = self.state.store(&self.current_root.warp_id) else {
            return Err(EngineError::UnknownWarp(self.current_root.warp_id));
        };
        Ok(store.node_attachment(id))
    }

    /// Inserts or replaces a node directly inside the store.
    ///
    /// The spike uses this to create motion entities prior to executing rewrites.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the root warp store is missing.
    /// This indicates internal state corruption: the root warp store is expected
    /// to exist after engine construction.
    pub fn insert_node(&mut self, id: NodeId, record: NodeRecord) -> Result<(), EngineError> {
        let Some(store) = self.state.store_mut(&self.current_root.warp_id) else {
            return Err(EngineError::UnknownWarp(self.current_root.warp_id));
        };
        store.insert_node(id, record);
        Ok(())
    }

    /// Sets the node's attachment value (if any) in the root instance.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the root warp store is missing.
    /// This indicates internal state corruption: the root warp store is expected
    /// to exist after engine construction.
    pub fn set_node_attachment(
        &mut self,
        id: NodeId,
        value: Option<AttachmentValue>,
    ) -> Result<(), EngineError> {
        let Some(store) = self.state.store_mut(&self.current_root.warp_id) else {
            return Err(EngineError::UnknownWarp(self.current_root.warp_id));
        };
        store.set_node_attachment(id, value);
        Ok(())
    }

    /// Inserts or replaces a node and sets its attachment value (if any) in the root instance.
    ///
    /// This is a convenience for bootstrapping/demo callers that want to avoid
    /// partially-initialized nodes (node record inserted without its attachment)
    /// if an engine invariant is violated.
    ///
    /// # Errors
    /// Returns [`EngineError::UnknownWarp`] if the root warp store is missing.
    /// This indicates internal state corruption: the root warp store is expected
    /// to exist after engine construction.
    pub fn insert_node_with_attachment(
        &mut self,
        id: NodeId,
        record: NodeRecord,
        attachment: Option<AttachmentValue>,
    ) -> Result<(), EngineError> {
        let Some(store) = self.state.store_mut(&self.current_root.warp_id) else {
            return Err(EngineError::UnknownWarp(self.current_root.warp_id));
        };
        store.insert_node(id, record);
        store.set_node_attachment(id, attachment);
        Ok(())
    }
}

/// Merges parallel execution deltas into a canonical op sequence.
///
/// Every build runs the canonical merge in `parallel::merge`. Builds with
/// `test` or `delta_validate` reach it through `merge_deltas`, which also names the writers.
///
/// # Errors
///
/// Returns `EngineError::InternalCorruption` if conflicting ops share the same `sort_key`.
///
/// # Panics
///
/// Panics (via `resume_unwind`) if any delta was poisoned by an executor or enforcement panic.
fn merge_parallel_deltas(
    worker_results: Vec<WorkerResult>,
    retained_evidence: &mut std::sync::Arc<[ExecutionFootprintEvidence]>,
    aborted_evidence: &mut std::sync::Arc<[ExecutionFootprintEvidence]>,
) -> Result<Vec<WarpOp>, EngineError> {
    // Convert WorkerResult to the format expected by merge paths
    let mut all_deltas = Vec::with_capacity(worker_results.len());
    let mut evidence = Vec::new();
    let mut missing_store = None;
    for result in worker_results {
        match result {
            WorkerResult::Success(execution) => {
                let (delta, mut worker_evidence) = execution.into_parts();
                evidence.append(&mut worker_evidence);
                all_deltas.push(Ok(delta));
            }
            WorkerResult::Poisoned(poisoned) => {
                evidence.extend(poisoned.evidence().iter().cloned());
                all_deltas.push(Err(poisoned));
            }
            WorkerResult::MissingStore(warp_id) => {
                missing_store.get_or_insert(warp_id);
            }
        }
    }
    evidence.sort_by_key(ExecutionFootprintEvidence::key);
    // Evidence waits in the aborted slot until the tick seals. The commit
    // promotes it to retained evidence only after the patch applied and the
    // snapshot, receipt and history entry exist; an attempt that unwinds or
    // fails anywhere before that leaves it as a failure artifact.
    *retained_evidence = std::sync::Arc::default();
    *aborted_evidence = evidence.into();
    if let Some(warp_id) = missing_store {
        return Err(EngineError::UnknownWarp(warp_id));
    }
    merge_worker_deltas(all_deltas)
}

fn merge_worker_deltas(
    all_deltas: Vec<Result<crate::TickDelta, crate::parallel::PoisonedDelta>>,
) -> Result<Vec<WarpOp>, EngineError> {
    // Builds that record origins merge through `merge_deltas`, which keeps the
    // writers for diagnostics. Both paths run the same canonical merge.
    #[cfg(any(test, feature = "delta_validate"))]
    {
        merge_deltas(all_deltas).map_err(|conflict| {
            if let crate::MergeError::PoisonedDelta(poisoned) = conflict {
                std::panic::resume_unwind(poisoned.into_panic());
            }
            debug_assert!(false, "merge conflict: {conflict:?}");
            EngineError::InternalCorruption("merge_parallel_deltas: merge conflict")
        })
    }

    #[cfg(not(any(test, feature = "delta_validate")))]
    {
        let flat: Vec<_> = all_deltas
            .into_iter()
            .map(|delta| match delta {
                Ok(delta) => delta,
                Err(poisoned) => std::panic::resume_unwind(poisoned.into_panic()),
            })
            .flat_map(crate::TickDelta::into_ops_unsorted)
            .map(|op| (op.sort_key(), (), op))
            .collect();
        crate::parallel::merge_canonical(flat).map_err(|fault| match fault {
            crate::parallel::MergeFault::Conflict { .. } => EngineError::InternalCorruption(
                "merge_parallel_deltas: conflicting ops share sort_key",
            ),
            crate::parallel::MergeFault::WriteToNewWarp { .. } => {
                EngineError::InternalCorruption("merge_parallel_deltas: write to new warp")
            }
        })
    }
}

/// Result of validating and grouping rewrites by warp.
#[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
#[cfg(not(feature = "unsafe_graph"))]
type RewritesByWarp = BTreeMap<WarpId, Vec<(PendingRewrite, RuleExecutor, &'static str, u32)>>;

/// Collects guard metadata from grouped rewrites for footprint enforcement.
#[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
#[cfg(not(feature = "unsafe_graph"))]
fn collect_guard_metadata(
    by_warp: &RewritesByWarp,
) -> BTreeMap<(crate::tick_delta::OpOrigin, NodeKey), (crate::footprint::Footprint, &'static str)> {
    by_warp
        .values()
        .flatten()
        .map(|(rw, _exec, name, _evidence_sequence)| {
            (
                (
                    rw.origin,
                    NodeKey {
                        warp_id: rw.scope.warp_id,
                        local_id: rw.scope.local_id,
                    },
                ),
                (rw.footprint.clone(), *name),
            )
        })
        .collect()
}

/// Attaches footprint guards to work units based on pre-collected metadata.
///
/// Each item in each unit is matched to its footprint via `(OpOrigin, NodeKey)` key.
#[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
#[cfg(not(feature = "unsafe_graph"))]
fn attach_footprint_guards(
    units: &mut [crate::parallel::WorkUnit],
    guard_meta: &BTreeMap<
        (crate::tick_delta::OpOrigin, NodeKey),
        (crate::footprint::Footprint, &'static str),
    >,
) -> Result<(), EngineError> {
    for unit in units {
        unit.guards = unit
            .items
            .iter()
            .map(|item| {
                let key = (
                    item.origin,
                    NodeKey {
                        warp_id: unit.warp_id,
                        local_id: item.scope,
                    },
                );
                let (footprint, rule_name) = guard_meta.get(&key).cloned().ok_or_else(|| {
                    debug_assert!(false, "missing guard metadata for {key:?}");
                    EngineError::InternalCorruption(
                        "attach_footprint_guards: missing guard metadata",
                    )
                })?;
                let is_system = item.kind == crate::parallel::ExecItemKind::System;
                Ok(crate::footprint_guard::FootprintGuard::new(
                    &footprint,
                    unit.warp_id,
                    rule_name,
                    is_system,
                ))
            })
            .collect::<Result<Vec<_>, EngineError>>()?;
    }
    Ok(())
}

/// The accepted rewrites of one tick, indexed by the keys they claim.
///
/// [`Self::blockers`] returns exactly the accepted entries `prior` for which
/// [`footprints_conflict`]`(candidate, prior)` holds, in ascending order, by
/// looking up the candidate's keys instead of comparing it with every accepted
/// footprint. Each arm mirrors one arm of `footprints_conflict` (and of
/// `RadixScheduler::has_conflict`); a change to one must change the others.
/// The differential test in `engine_impl/blocker_index_tests.rs` checks this
/// index against the pairwise scan.
#[derive(Default)]
struct BlockerIndex {
    nodes_written: BTreeMap<crate::ident::NodeKey, Vec<u32>>,
    nodes_read: BTreeMap<crate::ident::NodeKey, Vec<u32>>,
    edges_written: BTreeMap<crate::ident::EdgeKey, Vec<u32>>,
    edges_read: BTreeMap<crate::ident::EdgeKey, Vec<u32>>,
    ranges_written: BTreeMap<crate::footprint::OutgoingEdgeRange, Vec<u32>>,
    ranges_read: BTreeMap<crate::footprint::OutgoingEdgeRange, Vec<u32>>,
    attachments_written: BTreeMap<crate::attachment::AttachmentKey, Vec<u32>>,
    attachments_read: BTreeMap<crate::attachment::AttachmentKey, Vec<u32>>,
    /// Boundary ports, `b_in` and `b_out` together: any shared port conflicts.
    ports: BTreeMap<crate::footprint::WarpScopedPortKey, Vec<u32>>,
}

impl BlockerIndex {
    /// Records accepted entry `entry` as an owner of every key it claims.
    fn insert(&mut self, entry: u32, footprint: &crate::footprint::Footprint) {
        fn own<K: Ord + Copy>(map: &mut BTreeMap<K, Vec<u32>>, key: &K, entry: u32) {
            let owners = map.entry(*key).or_default();
            // `b_in` and `b_out` may name one port; record the entry once.
            if owners.last() != Some(&entry) {
                owners.push(entry);
            }
        }
        for key in footprint.n_write.iter() {
            own(&mut self.nodes_written, key, entry);
        }
        for key in footprint.n_read.iter() {
            own(&mut self.nodes_read, key, entry);
        }
        for key in footprint.e_write.iter() {
            own(&mut self.edges_written, key, entry);
        }
        for key in footprint.e_read.iter() {
            own(&mut self.edges_read, key, entry);
        }
        for key in footprint.r_write.iter() {
            own(&mut self.ranges_written, key, entry);
        }
        for key in footprint.r_read.iter() {
            own(&mut self.ranges_read, key, entry);
        }
        for key in footprint.a_write.iter() {
            own(&mut self.attachments_written, key, entry);
        }
        for key in footprint.a_read.iter() {
            own(&mut self.attachments_read, key, entry);
        }
        for key in footprint.b_in.keys().chain(footprint.b_out.keys()) {
            own(&mut self.ports, key, entry);
        }
    }

    /// The indexed entries whose footprints conflict with `footprint`,
    /// ascending and without repeats.
    fn blockers(&self, footprint: &crate::footprint::Footprint) -> Vec<u32> {
        fn hits<'a, K: Ord + 'a>(
            out: &mut Vec<u32>,
            keys: impl Iterator<Item = &'a K>,
            maps: &[&BTreeMap<K, Vec<u32>>],
        ) {
            for key in keys {
                for map in maps {
                    if let Some(owners) = map.get(key) {
                        out.extend_from_slice(owners);
                    }
                }
            }
        }
        let mut out = Vec::new();
        // A write conflicts with a prior write or read; a read with a prior write.
        hits(
            &mut out,
            footprint.n_write.iter(),
            &[&self.nodes_written, &self.nodes_read],
        );
        hits(&mut out, footprint.n_read.iter(), &[&self.nodes_written]);
        hits(
            &mut out,
            footprint.e_write.iter(),
            &[&self.edges_written, &self.edges_read],
        );
        hits(&mut out, footprint.e_read.iter(), &[&self.edges_written]);
        hits(
            &mut out,
            footprint.r_write.iter(),
            &[&self.ranges_written, &self.ranges_read],
        );
        hits(&mut out, footprint.r_read.iter(), &[&self.ranges_written]);
        hits(
            &mut out,
            footprint.a_write.iter(),
            &[&self.attachments_written, &self.attachments_read],
        );
        hits(
            &mut out,
            footprint.a_read.iter(),
            &[&self.attachments_written],
        );
        hits(
            &mut out,
            footprint.b_in.keys().chain(footprint.b_out.keys()),
            &[&self.ports],
        );
        out.sort_unstable();
        out.dedup();
        out
    }
}

pub(crate) fn footprints_conflict(
    a: &crate::footprint::Footprint,
    b: &crate::footprint::Footprint,
) -> bool {
    // IMPORTANT: do not use `Footprint::independent` here yet.
    //
    // This logic MUST remain consistent with the scheduler’s footprint conflict
    // predicate (`RadixScheduler::has_conflict` in `scheduler.rs`). If one
    // changes, the other must change too, or receipts will attribute blockers
    // differently than the scheduler rejects candidates.
    //
    // `Footprint::independent` includes a `factor_mask` fast-path that assumes
    // populated masks are a conservative superset. It ignores the zero
    // placeholder that many engine-spike footprints still carry, but a wrongly
    // populated mask would still classify conflicting rewrites as independent,
    // and the radix scheduler never consults the mask at all.
    //
    // The scheduler’s conflict logic is defined by explicit overlap checks on
    // nodes/edges/ports; this mirrors that behavior exactly and stays correct
    // while factor masks are still being wired through.
    if a.b_in.intersects(&b.b_in)
        || a.b_in.intersects(&b.b_out)
        || a.b_out.intersects(&b.b_in)
        || a.b_out.intersects(&b.b_out)
    {
        return true;
    }
    if a.e_write.intersects(&b.e_write)
        || a.e_write.intersects(&b.e_read)
        || b.e_write.intersects(&a.e_read)
    {
        return true;
    }
    if a.r_write.intersects(&b.r_write)
        || a.r_write.intersects(&b.r_read)
        || b.r_write.intersects(&a.r_read)
    {
        return true;
    }
    if a.a_write.intersects(&b.a_write)
        || a.a_write.intersects(&b.a_read)
        || b.a_write.intersects(&a.a_read)
    {
        return true;
    }
    a.n_write.intersects(&b.n_write)
        || a.n_write.intersects(&b.n_read)
        || b.n_write.intersects(&a.n_read)
}

fn compute_plan_digest(plan: &[PendingRewrite]) -> Hash {
    if plan.is_empty() {
        return crate::constants::digest_len0_u64();
    }
    let mut hasher = Hasher::new();
    hasher.update(&(plan.len() as u64).to_le_bytes());
    for pr in plan {
        hasher.update(&pr.scope_hash);
        hasher.update(&pr.rule_id);
    }
    hasher.finalize().into()
}

fn compute_rewrites_digest(rewrites: &[PendingRewrite]) -> Hash {
    if rewrites.is_empty() {
        return crate::constants::digest_len0_u64();
    }
    let mut hasher = Hasher::new();
    hasher.update(&(rewrites.len() as u64).to_le_bytes());
    for r in rewrites {
        hasher.update(&r.rule_id);
        hasher.update(&r.scope_hash);
        hasher.update(r.scope.warp_id.as_bytes());
        hasher.update(r.scope.local_id.as_bytes());
    }
    hasher.finalize().into()
}

impl Engine {
    fn rule_by_compact(&self, id: CompactRuleId) -> Option<&RewriteRule> {
        let name = self.rules_by_compact.get(&id)?;
        self.rules.get(name)
    }

    fn compute_rule_pack_id(&self) -> Hash {
        let mut ids: Vec<Hash> = self.rules.values().map(|r| r.id).collect();
        ids.sort_unstable();
        ids.dedup();

        let mut h = Hasher::new();
        // Version tag for future evolution.
        h.update(&1u16.to_le_bytes());
        h.update(&(ids.len() as u64).to_le_bytes());
        for id in ids {
            h.update(&id);
        }
        h.finalize().into()
    }
}

impl Engine {
    /// Returns a reference to the intent log.
    ///
    /// Each entry is a `(seq, crate::attachment::AtomPayload)` pair where:
    /// - `seq` is the ingest sequence number provided to [`Engine::ingest_inbox_event`].
    /// - `AtomPayload` is the stored payload associated with the ingested intent.
    ///
    /// This log is populated by [`Engine::ingest_inbox_event`] for debugging purposes;
    /// it does not affect graph identity or deterministic hashing.
    pub fn get_intent_log(&self) -> &[(u64, crate::attachment::AtomPayload)] {
        &self.intent_log
    }
}
/// Computes the canonical scope hash used for deterministic scheduler ordering.
///
/// This value is the first component of the scheduler’s canonical ordering key
/// (`scope_hash`, then `rule_id`, then nonce), and is used to domain-separate
/// candidates by both the producing rule and the scoped node.
///
/// Stable definition (v0):
/// - `scope_hash := blake3(rule_id || warp_id || scope_node_id)`
pub fn scope_hash(rule_id: &Hash, scope: &NodeKey) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(rule_id);
    hasher.update(scope.warp_id.as_bytes());
    hasher.update(scope.local_id.as_bytes());
    hasher.finalize().into()
}

fn runtime_ingress_kind_node_id(intent_kind: &IntentKind) -> NodeId {
    NodeId(*intent_kind.as_hash())
}

fn runtime_ingress_kind_edge_id(event_id: &NodeId, kind_node_id: &NodeId) -> crate::ident::EdgeId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"runtime/ingress/intent_kind:");
    hasher.update(event_id.as_bytes());
    hasher.update(kind_node_id.as_bytes());
    crate::ident::EdgeId(hasher.finalize().into())
}

/// One distinct admitted submission and how the tick's decision process
/// treated it, recorded while the batch is enqueued.
struct RuntimeSubmissionDecision {
    submission_id: Hash,
    event_id: NodeId,
    matched: bool,
}

/// Seals a runtime tick's attribution section from its own decision process
/// (#873).
///
/// A submission's receipt entries are those scoped to its ingress node,
/// where its command rule ran. A matched submission must have at least one; an
/// unmatched one must have none and is recorded as `NoMatchingRule`. Every
/// receipt entry must belong to an admitted submission.
fn seal_runtime_attribution(
    receipt: TickReceipt,
    decided: &[RuntimeSubmissionDecision],
) -> Result<TickReceipt, EngineError> {
    // Group entries by scope node once: O(r log s) to build for r entries
    // and s scopes, then O(log s) per submission, instead of a pass over every
    // entry per submission.
    let mut by_scope: BTreeMap<NodeId, Vec<u32>> = BTreeMap::new();
    for (index, entry) in receipt.entries().iter().enumerate() {
        let index = u32::try_from(index)
            .map_err(|_| EngineError::TickAttributionMismatch("receipt entry index overflow"))?;
        by_scope
            .entry(entry.scope.local_id)
            .or_default()
            .push(index);
    }
    let mut owned = 0_usize;
    let mut attribution = Vec::with_capacity(decided.len());
    for decision in decided {
        let entries = by_scope.remove(&decision.event_id).unwrap_or_default();
        owned += entries.len();
        let decision_record = match (decision.matched, entries.is_empty()) {
            (true, false) => TickSubmissionDecision::ReceiptEntries(entries),
            (false, true) => TickSubmissionDecision::NoMatchingRule,
            (true, true) => {
                return Err(EngineError::TickAttributionMismatch(
                    "a matched submission has no receipt entry",
                ))
            }
            (false, false) => {
                return Err(EngineError::TickAttributionMismatch(
                    "an unmatched submission has receipt entries",
                ))
            }
        };
        attribution.push(TickSubmissionAttribution {
            submission_id: decision.submission_id,
            decision: decision_record,
        });
    }
    if owned != receipt.entries().len() {
        return Err(EngineError::TickAttributionMismatch(
            "a receipt entry belongs to no admitted submission",
        ));
    }
    attribution.sort_by_key(|record| record.submission_id);
    Ok(receipt.with_bound_attribution(attribution)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachment::{AtomPayload, AttachmentKey, AttachmentValue};
    use crate::ident::{make_node_id, make_type_id};
    use crate::payload::encode_motion_atom_payload;
    use crate::record::NodeRecord;
    use crate::tick_patch::WarpOp;

    const TEST_RULE_NAME: &str = "test/motion";

    fn test_motion_rule() -> RewriteRule {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"rule:");
        hasher.update(TEST_RULE_NAME.as_bytes());
        let id: Hash = hasher.finalize().into();
        RewriteRule {
            id,
            name: TEST_RULE_NAME,
            left: crate::rule::PatternGraph { nodes: vec![] },
            matcher: |view: GraphView<'_>, scope| {
                matches!(
                    view.node_attachment(scope),
                    Some(AttachmentValue::Atom(payload)) if crate::payload::decode_motion_atom_payload(payload).is_some()
                )
            },
            executor: RuleExecutor::observed(
                |view: &mut crate::ExecutionGraphView<'_, '_>, scope, delta| {
                    // Phase 5: read from view, emit ops to delta (no direct mutation).
                    let warp_id = view.warp_id();

                    let Some(AttachmentValue::Atom(payload)) = view.node_attachment(scope) else {
                        return;
                    };
                    let Some((pos_raw, vel_raw)) =
                        crate::payload::decode_motion_atom_payload_q32_32(payload)
                    else {
                        return;
                    };

                    // Compute the new position
                    let new_pos_raw = [
                        pos_raw[0].saturating_add(vel_raw[0]),
                        pos_raw[1].saturating_add(vel_raw[1]),
                        pos_raw[2].saturating_add(vel_raw[2]),
                    ];

                    // Build new bytes
                    let new_bytes =
                        crate::payload::encode_motion_payload_q32_32(new_pos_raw, vel_raw);

                    // Only emit if bytes actually changed
                    if payload.bytes != new_bytes {
                        let key = AttachmentKey::node_alpha(NodeKey {
                            warp_id,
                            local_id: *scope,
                        });
                        delta.push(WarpOp::SetAttachment {
                            key,
                            value: Some(AttachmentValue::Atom(AtomPayload {
                                type_id: crate::payload::motion_payload_type_id(),
                                bytes: new_bytes,
                            })),
                        });
                    }
                },
            ),
            compute_footprint: |view: GraphView<'_>, scope| {
                let mut a_read = crate::AttachmentSet::default();
                let mut a_write = crate::AttachmentSet::default();
                if view.node(scope).is_some() {
                    let key = AttachmentKey::node_alpha(NodeKey {
                        warp_id: view.warp_id(),
                        local_id: *scope,
                    });
                    // Declare both read and write: executors typically read current
                    // value before writing (read-modify-write pattern).
                    a_read.insert(key);
                    a_write.insert(key);
                }
                crate::Footprint {
                    r_read: crate::footprint::OutgoingEdgeRangeSet::default(),
                    r_write: crate::footprint::OutgoingEdgeRangeSet::default(),
                    n_read: crate::NodeSet::default(),
                    n_write: crate::NodeSet::default(),
                    e_read: crate::EdgeSet::default(),
                    e_write: crate::EdgeSet::default(),
                    a_read,
                    a_write,
                    b_in: crate::PortSet::default(),
                    b_out: crate::PortSet::default(),
                    factor_mask: 0,
                }
            },
            factor_mask: 0,
            conflict_policy: crate::rule::ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    fn runtime_cmd_rule_id(name: &'static str) -> Hash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"rule:runtime:");
        hasher.update(name.as_bytes());
        hasher.finalize().into()
    }

    fn runtime_event_matches(view: GraphView<'_>, scope: &NodeId) -> bool {
        matches!(view.node_attachment(scope), Some(AttachmentValue::Atom(_)))
    }

    fn runtime_event_attachment_footprint(view: GraphView<'_>, scope: &NodeId) -> crate::Footprint {
        let mut a_read = crate::AttachmentSet::default();
        let mut a_write = crate::AttachmentSet::default();
        if view.node(scope).is_some() {
            let key = AttachmentKey::node_alpha(NodeKey {
                warp_id: view.warp_id(),
                local_id: *scope,
            });
            a_read.insert(key);
            a_write.insert(key);
        }
        crate::Footprint {
            r_read: crate::footprint::OutgoingEdgeRangeSet::default(),
            r_write: crate::footprint::OutgoingEdgeRangeSet::default(),
            n_read: crate::NodeSet::default(),
            n_write: crate::NodeSet::default(),
            e_read: crate::EdgeSet::default(),
            e_write: crate::EdgeSet::default(),
            a_read,
            a_write,
            b_in: crate::PortSet::default(),
            b_out: crate::PortSet::default(),
            factor_mask: 0,
        }
    }

    fn runtime_marker_rule(rule_name: &'static str) -> RewriteRule {
        RewriteRule {
            id: runtime_cmd_rule_id(rule_name),
            name: rule_name,
            left: crate::rule::PatternGraph { nodes: vec![] },
            matcher: runtime_event_matches,
            executor: RuleExecutor::observed(|view, scope, delta| {
                let key = AttachmentKey::node_alpha(NodeKey {
                    warp_id: view.warp_id(),
                    local_id: *scope,
                });
                delta.push(WarpOp::SetAttachment {
                    key,
                    value: Some(AttachmentValue::Atom(AtomPayload::new(
                        make_type_id("test/runtime-marker"),
                        bytes::Bytes::from_static(b"marker"),
                    ))),
                });
            }),
            compute_footprint: runtime_event_attachment_footprint,
            factor_mask: 0,
            conflict_policy: crate::rule::ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    #[allow(clippy::panic)]
    fn runtime_panicking_rule(rule_name: &'static str) -> RewriteRule {
        RewriteRule {
            id: runtime_cmd_rule_id(rule_name),
            name: rule_name,
            left: crate::rule::PatternGraph { nodes: vec![] },
            matcher: runtime_event_matches,
            executor: RuleExecutor::observed(|_view, _scope, _delta| {
                std::panic::panic_any("runtime-commit-panic")
            }),
            compute_footprint: runtime_event_attachment_footprint,
            factor_mask: 0,
            conflict_policy: crate::rule::ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    #[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
    #[cfg(not(feature = "unsafe_graph"))]
    fn guard_meta_rule(rule_name: &'static str) -> RewriteRule {
        let rule_id = {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"rule:test:");
            hasher.update(rule_name.as_bytes());
            hasher.finalize().into()
        };

        RewriteRule {
            id: rule_id,
            name: rule_name,
            left: crate::rule::PatternGraph { nodes: vec![] },
            matcher: |_view, _scope| true,
            executor: RuleExecutor::observed(|view, scope, delta| {
                let _ = view.node(scope);
                let key = AttachmentKey::node_alpha(NodeKey {
                    warp_id: view.warp_id(),
                    local_id: *scope,
                });
                delta.push(WarpOp::SetAttachment {
                    key,
                    value: Some(AttachmentValue::Atom(AtomPayload::new(
                        make_type_id("guard-meta/atom"),
                        bytes::Bytes::from_static(b"guard-meta"),
                    ))),
                });
            }),
            compute_footprint: |view, scope| {
                let warp_id = view.warp_id();
                let mut n_read = crate::NodeSet::default();
                n_read.insert_with_warp(warp_id, *scope);
                let mut a_write = crate::AttachmentSet::default();
                a_write.insert(AttachmentKey::node_alpha(NodeKey {
                    warp_id,
                    local_id: *scope,
                }));
                crate::Footprint {
                    r_read: crate::footprint::OutgoingEdgeRangeSet::default(),
                    r_write: crate::footprint::OutgoingEdgeRangeSet::default(),
                    n_read,
                    n_write: crate::NodeSet::default(),
                    e_read: crate::EdgeSet::default(),
                    e_write: crate::EdgeSet::default(),
                    a_read: crate::AttachmentSet::default(),
                    a_write,
                    b_in: crate::PortSet::default(),
                    b_out: crate::PortSet::default(),
                    factor_mask: 0,
                }
            },
            factor_mask: 0,
            conflict_policy: crate::rule::ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    #[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
    #[cfg(not(feature = "unsafe_graph"))]
    fn build_guard_meta_engine(scope: NodeId) -> Result<(Engine, WarpId, WarpId), EngineError> {
        let warp_a = crate::ident::make_warp_id("guard-meta-warp-a");
        let warp_b = crate::ident::make_warp_id("guard-meta-warp-b");
        let node_ty = make_type_id("test/guard-meta");

        let mut store_a = GraphStore::new(warp_a);
        store_a.insert_node(scope, NodeRecord { ty: node_ty });
        let mut store_b = GraphStore::new(warp_b);
        store_b.insert_node(scope, NodeRecord { ty: node_ty });

        let mut state = WarpState::new();
        state.upsert_instance(
            WarpInstance {
                warp_id: warp_a,
                root_node: scope,
                parent: None,
            },
            store_a,
        );
        state.upsert_instance(
            WarpInstance {
                warp_id: warp_b,
                root_node: scope,
                parent: None,
            },
            store_b,
        );

        let root = NodeKey {
            warp_id: warp_a,
            local_id: scope,
        };
        Engine::with_state(
            state,
            root,
            SchedulerKind::Radix,
            crate::POLICY_ID_NO_POLICY_V0,
        )
        .map(|engine| (engine, warp_a, warp_b))
    }

    #[allow(clippy::unwrap_used)]
    mod attribution_seal {
        use super::super::{seal_runtime_attribution, RuntimeSubmissionDecision};
        use crate::ident::{make_node_id, make_warp_id, NodeId, NodeKey};
        use crate::receipt::{
            TickReceipt, TickReceiptDisposition, TickReceiptEntry, TickSubmissionDecision,
        };
        use crate::tx::TxId;
        use crate::EngineError;

        fn receipt_scoped_to(nodes: &[NodeId]) -> TickReceipt {
            let warp_id = make_warp_id("attribution-seal");
            let entries = nodes
                .iter()
                .map(|node| TickReceiptEntry {
                    rule_id: [1; 32],
                    scope_hash: [2; 32],
                    scope: NodeKey {
                        warp_id,
                        local_id: *node,
                    },
                    disposition: TickReceiptDisposition::Applied,
                })
                .collect::<Vec<_>>();
            let blocked_by = vec![Vec::new(); entries.len()];
            TickReceipt::new(TxId::from_raw(1), entries, blocked_by)
        }

        fn decided(submission: u8, event_id: NodeId, matched: bool) -> RuntimeSubmissionDecision {
            RuntimeSubmissionDecision {
                submission_id: [submission; 32],
                event_id,
                matched,
            }
        }

        #[test]
        fn a_consistent_tick_seals_in_submission_order() {
            let a = make_node_id("a");
            let b = make_node_id("b");
            let unmatched = make_node_id("unmatched");
            let sealed = seal_runtime_attribution(
                receipt_scoped_to(&[a, b]),
                &[
                    decided(3, a, true),
                    decided(1, b, true),
                    decided(2, unmatched, false),
                ],
            )
            .unwrap();
            let attribution = sealed.attribution().unwrap();
            assert_eq!(
                attribution
                    .iter()
                    .map(|record| (record.submission_id[0], record.decision.clone()))
                    .collect::<Vec<_>>(),
                vec![
                    (1, TickSubmissionDecision::ReceiptEntries(vec![1])),
                    (2, TickSubmissionDecision::NoMatchingRule),
                    (3, TickSubmissionDecision::ReceiptEntries(vec![0])),
                ]
            );
        }

        #[test]
        fn a_matched_submission_without_a_receipt_entry_is_not_sealed() {
            let a = make_node_id("a");
            assert!(matches!(
                seal_runtime_attribution(receipt_scoped_to(&[]), &[decided(1, a, true)]),
                Err(EngineError::TickAttributionMismatch(_))
            ));
        }

        #[test]
        fn an_unmatched_submission_with_receipt_entries_is_not_sealed() {
            let a = make_node_id("a");
            assert!(matches!(
                seal_runtime_attribution(receipt_scoped_to(&[a]), &[decided(1, a, false)]),
                Err(EngineError::TickAttributionMismatch(_))
            ));
        }

        #[test]
        fn a_receipt_entry_with_no_admitted_submission_is_not_sealed() {
            let a = make_node_id("a");
            let stray = make_node_id("stray");
            assert!(matches!(
                seal_runtime_attribution(receipt_scoped_to(&[a, stray]), &[decided(1, a, true)]),
                Err(EngineError::TickAttributionMismatch(_))
            ));
        }
    }

    #[test]
    fn scope_hash_stable_for_rule_and_scope() {
        let rule = test_motion_rule();
        let warp_id = crate::ident::make_warp_id("scope-hash-test-warp");
        let scope_node = make_node_id("scope-hash-entity");
        let scope = NodeKey {
            warp_id,
            local_id: scope_node,
        };
        let h1 = super::scope_hash(&rule.id, &scope);
        // Recompute expected value manually using the same inputs.
        let mut hasher = blake3::Hasher::new();
        hasher.update(&rule.id);
        hasher.update(warp_id.as_bytes());
        hasher.update(scope_node.as_bytes());
        let expected: Hash = hasher.finalize().into();
        assert_eq!(h1, expected);
    }

    #[test]
    fn register_rule_join_requires_join_fn() {
        // Build a rule that declares Join but provides no join_fn.
        let bad = RewriteRule {
            id: [0u8; 32],
            name: "bad/join",
            left: crate::rule::PatternGraph { nodes: vec![] },
            matcher: |_s: GraphView<'_>, _n| true,
            executor: RuleExecutor::observed(|_view, _scope, _delta| {}),
            compute_footprint: |_s: GraphView<'_>, _n| crate::footprint::Footprint::default(),
            factor_mask: 0,
            conflict_policy: crate::rule::ConflictPolicy::Join,
            join_fn: None,
        };
        let mut engine = Engine::new(GraphStore::default(), make_node_id("r"));
        let res = engine.register_rule(bad);
        assert!(
            matches!(res, Err(EngineError::MissingJoinFn)),
            "expected MissingJoinFn, got {res:?}"
        );
    }

    #[test]
    fn register_rule_caches_canonical_command_order() {
        fn cmd_rule(id: u8, name: &'static str) -> RewriteRule {
            RewriteRule {
                id: [id; 32],
                name,
                left: crate::rule::PatternGraph { nodes: vec![] },
                matcher: |_s: GraphView<'_>, _n| true,
                executor: RuleExecutor::observed(|_view, _scope, _delta| {}),
                compute_footprint: |_s: GraphView<'_>, _n| crate::footprint::Footprint::default(),
                factor_mask: 0,
                conflict_policy: crate::rule::ConflictPolicy::Abort,
                join_fn: None,
            }
        }

        let mut engine = Engine::new(GraphStore::default(), make_node_id("root"));
        let register = engine.register_rule(cmd_rule(9, "cmd/zeta"));
        assert!(
            register.is_ok(),
            "cmd/zeta registration failed: {register:?}"
        );
        let register = engine.register_rule(cmd_rule(1, "cmd/alpha"));
        assert!(
            register.is_ok(),
            "cmd/alpha registration failed: {register:?}"
        );
        let register = engine.register_rule(cmd_rule(5, "view/not-a-command"));
        assert!(
            register.is_ok(),
            "view/not-a-command registration failed: {register:?}"
        );
        let register = engine.register_rule(cmd_rule(2, "cmd/beta"));
        assert!(
            register.is_ok(),
            "cmd/beta registration failed: {register:?}"
        );

        assert_eq!(
            engine.canonical_cmd_rules,
            vec![
                ([1; 32], "cmd/alpha"),
                ([2; 32], "cmd/beta"),
                ([9; 32], "cmd/zeta")
            ]
        );
    }

    #[cfg(any(debug_assertions, feature = "footprint_enforce_release"))]
    #[cfg(not(feature = "unsafe_graph"))]
    #[test]
    fn guard_meta_scoped_per_warp() {
        let scope = make_node_id("guard-meta-scope");
        let rule_name = "test/guard-meta-warp-scoped";
        let rule = guard_meta_rule(rule_name);
        let engine_result = build_guard_meta_engine(scope);
        let engine_err = engine_result.as_ref().err();
        assert!(engine_err.is_none(), "engine: {engine_err:?}");
        let Ok((mut engine, warp_a, warp_b)) = engine_result else {
            return;
        };
        let register_result = engine.register_rule(rule);
        let register_err = register_result.as_ref().err();
        assert!(register_err.is_none(), "register rule: {register_err:?}");
        if register_result.is_err() {
            return;
        }

        let tx = engine.begin();
        let apply_a = engine.apply_in_warp(tx, warp_a, rule_name, &scope, &[]);
        assert!(
            apply_a.as_ref().err().is_none(),
            "apply warp a: {apply_a:?}"
        );
        if apply_a.is_err() {
            return;
        }
        let apply_b = engine.apply_in_warp(tx, warp_b, rule_name, &scope, &[]);
        assert!(
            apply_b.as_ref().err().is_none(),
            "apply warp b: {apply_b:?}"
        );
        if apply_b.is_err() {
            return;
        }

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let commit_result = engine.commit(tx);
            let commit_err = commit_result.as_ref().err();
            assert!(commit_err.is_none(), "commit failed: {commit_err:?}");
        }));
        assert!(
            result.is_ok(),
            "commit panicked; guard metadata should be warp-scoped"
        );
    }

    #[test]
    fn tick_patch_replay_matches_post_state() {
        let entity = make_node_id("tick-patch-entity");
        let entity_type = make_type_id("entity");
        let payload = encode_motion_atom_payload([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);

        let mut store = GraphStore::default();
        store.insert_node(entity, NodeRecord { ty: entity_type });
        store.set_node_attachment(entity, Some(AttachmentValue::Atom(payload)));

        let mut engine = Engine::new(store, entity);
        let register = engine.register_rule(test_motion_rule());
        assert!(register.is_ok(), "rule registration failed: {register:?}");

        let tx = engine.begin();
        let applied = engine.apply(tx, TEST_RULE_NAME, &entity);
        assert!(
            matches!(applied, Ok(ApplyResult::Applied)),
            "expected ApplyResult::Applied, got {applied:?}"
        );

        let state_before = engine.state.clone();
        let committed = engine.commit_with_receipt(tx);
        assert!(
            committed.is_ok(),
            "commit_with_receipt failed: {committed:?}"
        );
        let Ok((snapshot, _receipt, patch)) = committed else {
            return;
        };
        let state_after = engine.state.clone();

        // Replay patch delta from the captured pre-state and compare the resulting state root.
        let mut state_replay = state_before;
        let replay = patch.apply_to_state(&mut state_replay);
        assert!(replay.is_ok(), "patch replay failed: {replay:?}");

        let root = engine.current_root;
        let state_after = compute_state_root(&state_after, &root);
        let state_replay = compute_state_root(&state_replay, &root);
        assert_eq!(
            state_after, state_replay,
            "patch replay must match post-state"
        );

        // Patch digest is the committed boundary artifact in commit hash v2.
        assert_eq!(snapshot.patch_digest, patch.digest());
        assert_eq!(
            snapshot.hash,
            compute_commit_hash_v2(
                &state_after,
                &snapshot.parents,
                &snapshot.patch_digest,
                snapshot.policy_id
            ),
            "commit hash v2 must commit to state_root + patch_digest (+ parents/policy)"
        );

        // Conservative slots from footprint: motion writes the scoped node attachment (α plane).
        let slot = SlotId::Attachment(AttachmentKey::node_alpha(NodeKey {
            warp_id: root.warp_id,
            local_id: entity,
        }));
        assert!(patch.in_slots().contains(&slot));
        assert!(patch.out_slots().contains(&slot));
    }

    #[test]
    fn commit_with_state_error_preserves_worldline_root() {
        let mut store = GraphStore::default();
        let engine_root = make_node_id("engine-root");
        store.insert_node(
            engine_root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = Engine::new(store, engine_root);

        let mut state = WorldlineState::empty();
        let original_worldline_root = *state.root();
        let missing_worldline_root = NodeKey {
            warp_id: crate::ident::make_warp_id("missing-worldline"),
            local_id: make_node_id("missing-root"),
        };
        state.root = missing_worldline_root;

        let admitted = [IngressEnvelope::local_intent(
            crate::head_inbox::IngressTarget::DefaultWriter {
                worldline_id: crate::worldline::WorldlineId::from_bytes([7; 32]),
            },
            crate::head_inbox::make_intent_kind("test/runtime"),
            b"rollback-root".to_vec(),
        )];

        let result = engine.commit_with_state(&mut state, &admitted);
        assert!(
            matches!(
                result,
                Err(EngineError::UnknownWarp(warp_id)) if warp_id == missing_worldline_root.warp_id
            ),
            "expected UnknownWarp for the temporary worldline root, got {result:?}"
        );
        assert_eq!(
            *state.root(),
            missing_worldline_root,
            "rollback must preserve the worldline root key that was supplied for the runtime commit"
        );
        assert_eq!(
            engine.root_key().local_id,
            engine_root,
            "engine root must be restored after a failed runtime commit"
        );
        assert_ne!(
            *state.root(),
            original_worldline_root,
            "test precondition: the temporary worldline root must differ from the original root"
        );
    }

    #[test]
    fn commit_with_state_panics_restore_engine_and_worldline_state() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = EngineBuilder::new(store, root).workers(1).build();
        let register = engine.register_rule(runtime_panicking_rule("cmd/runtime-panic"));
        assert!(register.is_ok(), "rule registration failed: {register:?}");
        let state_result = WorldlineState::try_from(engine.state().clone());
        assert!(
            state_result.is_ok(),
            "engine state should convert to worldline state: {state_result:?}"
        );
        let Ok(mut state) = state_result else {
            return;
        };
        let original_root = *state.root();
        let env = IngressEnvelope::local_intent(
            crate::head_inbox::IngressTarget::DefaultWriter {
                worldline_id: crate::worldline::WorldlineId::from_bytes([5; 32]),
            },
            crate::head_inbox::make_intent_kind("test/runtime-panic"),
            b"panic".to_vec(),
        );

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = engine.commit_with_state(&mut state, std::slice::from_ref(&env));
        }));
        assert!(
            result.is_err(),
            "runtime commit should panic through the rule"
        );
        assert_eq!(
            *state.root(),
            original_root,
            "panic unwind must restore the original worldline root"
        );
        assert!(
            state.last_snapshot().is_none(),
            "panic unwind must not leave a committed worldline snapshot behind"
        );
        assert!(
            state.tick_history().is_empty(),
            "panic unwind must restore the worldline tick history"
        );
        let store = state.warp_state().store(&state.root().warp_id);
        assert!(
            store.is_some(),
            "worldline store should remain available after panic rollback"
        );
        let Some(store) = store else {
            return;
        };
        assert!(
            store.node(&NodeId(env.ingress_id())).is_none(),
            "panic unwind must roll back the materialized runtime ingress event"
        );
        assert!(
            engine.is_fresh_runtime_state(),
            "engine-owned runtime metadata must be restored after panic unwind"
        );
        assert_eq!(
            engine.root_key().local_id,
            root,
            "engine root must be restored after panic unwind"
        );
    }

    #[test]
    fn commit_with_state_deduplicates_duplicate_admitted_ingress() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut single_engine = EngineBuilder::new(store.clone(), root).workers(1).build();
        let register_single =
            single_engine.register_rule(runtime_marker_rule("cmd/runtime-marker"));
        assert!(
            register_single.is_ok(),
            "single-engine rule registration failed: {register_single:?}"
        );
        let single_state_result = WorldlineState::try_from(single_engine.state().clone());
        assert!(
            single_state_result.is_ok(),
            "single-engine state should convert to worldline state: {single_state_result:?}"
        );
        let Ok(mut single_state) = single_state_result else {
            return;
        };

        let mut duplicate_engine = EngineBuilder::new(store, root).workers(1).build();
        let register_duplicate =
            duplicate_engine.register_rule(runtime_marker_rule("cmd/runtime-marker"));
        assert!(
            register_duplicate.is_ok(),
            "duplicate-engine rule registration failed: {register_duplicate:?}"
        );
        let duplicate_state_result = WorldlineState::try_from(duplicate_engine.state().clone());
        assert!(
            duplicate_state_result.is_ok(),
            "duplicate-engine state should convert to worldline state: {duplicate_state_result:?}"
        );
        let Ok(mut duplicate_state) = duplicate_state_result else {
            return;
        };

        let env = IngressEnvelope::local_intent(
            crate::head_inbox::IngressTarget::DefaultWriter {
                worldline_id: crate::worldline::WorldlineId::from_bytes([6; 32]),
            },
            crate::head_inbox::make_intent_kind("test/runtime-marker"),
            b"duplicate-ingress".to_vec(),
        );

        let single = single_engine.commit_with_state(&mut single_state, std::slice::from_ref(&env));
        assert!(
            single.is_ok(),
            "single runtime commit should succeed: {single:?}"
        );
        let Ok(single) = single else {
            return;
        };

        let duplicate =
            duplicate_engine.commit_with_state(&mut duplicate_state, &[env.clone(), env.clone()]);
        assert!(
            duplicate.is_ok(),
            "duplicate runtime commit should succeed: {duplicate:?}"
        );
        let Ok(duplicate) = duplicate else {
            return;
        };

        assert_eq!(
            duplicate.receipt.entries().len(),
            1,
            "duplicate admitted ingress must enqueue at most one candidate"
        );
        assert_eq!(
            duplicate.receipt.digest(),
            single.receipt.digest(),
            "duplicate admitted ingress must preserve receipt determinism"
        );
        assert_eq!(
            duplicate.snapshot.patch_digest, single.snapshot.patch_digest,
            "duplicate admitted ingress must not perturb the committed patch"
        );
    }

    #[test]
    fn fresh_runtime_state_rejects_legacy_ingest_paths() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = Engine::new(store, root);
        assert!(
            engine.is_fresh_runtime_state(),
            "fresh engine should start clean"
        );

        let ingest = engine.ingest_intent(b"legacy-pending");
        assert!(matches!(ingest, Ok(IngestDisposition::Accepted { .. })));
        assert!(
            !engine.is_fresh_runtime_state(),
            "legacy pending intents must block runtime migration"
        );

        let mut store = GraphStore::default();
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = Engine::new(store, root);
        let payload = AtomPayload::new(
            make_type_id(INTENT_ATTACHMENT_TYPE),
            bytes::Bytes::from_static(b"legacy-envelope"),
        );
        let ingest = engine.ingest_inbox_event(7, &payload);
        assert!(
            ingest.is_ok(),
            "legacy inbox event should ingest: {ingest:?}"
        );
        assert!(
            !engine.is_fresh_runtime_state(),
            "legacy inbox events must block runtime migration"
        );
    }

    #[test]
    fn commit_with_state_persists_runtime_intent_kind_metadata() {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        let mut engine = Engine::new(store, root);
        let state_result = WorldlineState::try_from(engine.state().clone());
        let state_err = state_result.as_ref().err();
        assert!(
            state_err.is_none(),
            "engine state should convert to worldline state: {state_err:?}"
        );
        let Ok(mut state) = state_result else {
            return;
        };
        let worldline_id = crate::worldline::WorldlineId::from_bytes([9; 32]);
        let kind_a = crate::head_inbox::make_intent_kind("test/runtime-a");
        let kind_b = crate::head_inbox::make_intent_kind("test/runtime-b");
        let bytes = b"same-bytes".to_vec();
        let env_a = IngressEnvelope::local_intent(
            crate::head_inbox::IngressTarget::DefaultWriter { worldline_id },
            kind_a,
            bytes.clone(),
        );
        let env_b = IngressEnvelope::local_intent(
            crate::head_inbox::IngressTarget::DefaultWriter { worldline_id },
            kind_b,
            bytes.clone(),
        );

        let outcome = engine.commit_with_state(&mut state, &[env_a.clone(), env_b.clone()]);
        assert!(
            outcome.is_ok(),
            "runtime commit should succeed for same bytes / different kinds: {outcome:?}"
        );

        let store_option = state.warp_state().store(&state.root().warp_id);
        assert!(
            store_option.is_some(),
            "worldline store should exist for runtime metadata inspection"
        );
        let Some(store) = store_option else {
            return;
        };
        let kind_edge_ty = make_type_id(RUNTIME_INGRESS_KIND_EDGE_TYPE);
        let kind_node_ty = make_type_id(RUNTIME_INGRESS_KIND_NODE_TYPE);

        for (env, expected_kind) in [(&env_a, kind_a), (&env_b, kind_b)] {
            let event_id = NodeId(env.ingress_id());
            let attachment_option = store.node_attachment(&event_id);
            assert!(
                attachment_option.is_some(),
                "runtime event should retain intent attachment"
            );
            assert!(
                matches!(attachment_option, Some(AttachmentValue::Atom(_))),
                "runtime ingress attachment must stay atom payload"
            );
            let Some(AttachmentValue::Atom(payload)) = attachment_option else {
                return;
            };
            assert_eq!(
                payload.type_id,
                make_type_id(INTENT_ATTACHMENT_TYPE),
                "runtime ingress should preserve the intent attachment type"
            );
            assert_eq!(
                payload.bytes.as_ref(),
                bytes.as_slice(),
                "runtime ingress should preserve raw intent bytes"
            );

            let kind_edges: Vec<_> = store
                .edges_from(&event_id)
                .filter(|edge| edge.ty == kind_edge_ty)
                .collect();
            assert_eq!(
                kind_edges.len(),
                1,
                "runtime ingress event should expose exactly one intent-kind edge"
            );
            let kind_node_id = runtime_ingress_kind_node_id(&expected_kind);
            assert_eq!(
                kind_edges[0].to, kind_node_id,
                "runtime ingress event should point at the canonical intent-kind node"
            );
            let kind_node_option = store.node(&kind_node_id);
            assert!(
                kind_node_option.is_some(),
                "intent-kind node should exist for runtime ingress"
            );
            let Some(kind_node) = kind_node_option else {
                return;
            };
            assert_eq!(
                kind_node.ty, kind_node_ty,
                "intent-kind metadata should be materialized as a typed node"
            );
        }

        let event_a = NodeId(env_a.ingress_id());
        let event_b = NodeId(env_b.ingress_id());
        let kind_a_edge = store
            .edges_from(&event_a)
            .find(|edge| edge.ty == kind_edge_ty);
        assert!(
            kind_a_edge.is_some(),
            "event a should expose a runtime intent-kind edge"
        );
        let Some(kind_a_edge) = kind_a_edge else {
            return;
        };
        let kind_b_edge = store
            .edges_from(&event_b)
            .find(|edge| edge.ty == kind_edge_ty);
        assert!(
            kind_b_edge.is_some(),
            "event b should expose a runtime intent-kind edge"
        );
        let Some(kind_b_edge) = kind_b_edge else {
            return;
        };
        let kind_a_to = kind_a_edge.to;
        let kind_b_to = kind_b_edge.to;
        assert_ne!(
            kind_a_to, kind_b_to,
            "same bytes with different kinds must remain distinguishable after materialization"
        );
    }
}
