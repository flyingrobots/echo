// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The Silent Scheduler Experiment.
//!
//! A scheduler pass that finds no work commits nothing and writes nothing.
//! It should therefore change nothing that a later causal decision can see.
//! Today it does: each pass advances `GlobalTick`, and when a head has both
//! executable Actions and other ingress pending, the parity of `GlobalTick`
//! chooses which of them runs first. The passes are not in the log, so a
//! restart forgets them and can choose the other category.
//!
//! Every workload runs on a real host with a real filesystem log, with
//! 0, 1, 2 and 1000 silent passes at one place, and with a random number of
//! passes at each place from fixed seeds, each time with and without a
//! restart. A run is compared with the run that has no silent pass and no
//! restart.
//!
//! [`KNOWN_VIOLATIONS`] is the present, defective behavior. An implementation
//! of `docs/architecture/scheduler-and-causal-time.md` empties the entries it
//! repairs; the comparison itself does not change. The tests named
//! `known_defect_*` describe that behavior in detail and are replaced then.
//!
//! `ECHO_SILENT_SCHEDULER_OUT=<file>` writes every observation as JSON, for a
//! judge that is not this program.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use echo_registry_api::{
    ArgDef, ContractArtifactVerificationPolicy, ObjectDef, OpDef, OpKind, RegistryInfo,
    RegistryProvider,
};
use warp_core::{
    make_intent_kind, AttachmentKey, ContractMutationHandler, ContractPackageIdentity, GraphView,
    IngressEnvelope, NodeId, PatternGraph, ProvenanceStore as _, TickDelta, WarpOp, WorldlineTick,
};

use super::bounded_read_abort::{expecting, grant_without_capability, install_grant};
use super::bounded_read_reopen::install_package;
use super::*;

const SCHEMA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const MIX: u32 = 6001;
const MIX_RULE: &str =
    "cmd/contract/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef/6001/mix";
const MIX_RULE_ID: &str =
    "rule:cmd/contract/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef/6001/mix";

type Id = [u8; 32];

// =============================================================================
// Ingress that is not an Action: a native rule that does not commute
// =============================================================================

static OPS: &[OpDef] = &[OpDef {
    kind: OpKind::Mutation,
    name: "mix",
    op_id: MIX,
    args: &[ArgDef {
        name: "input",
        ty: "MixInput",
        required: true,
        list: false,
    }],
    result_ty: "MixValue",
    directives_json: "{}",
    footprint_certificate: None,
}];

struct Registry;

impl RegistryProvider for Registry {
    fn info(&self) -> RegistryInfo {
        RegistryInfo {
            echo_abi_version: 1,
            codec_id: "cbor-canon-v1",
            registry_version: 1,
            schema_sha256_hex: SCHEMA,
            wesley_generator_version: "echo-wesley-gen/0.1.0",
            helper_api_version: 1,
        }
    }

    fn op_by_id(&self, op_id: u32) -> Option<&'static OpDef> {
        OPS.iter().find(|op| op.op_id == op_id)
    }

    fn all_ops(&self) -> &'static [OpDef] {
        OPS
    }

    fn all_enums(&self) -> &'static [echo_registry_api::EnumDef] {
        &[]
    }

    fn all_objects(&self) -> &'static [ObjectDef] {
        &[]
    }
}

/// The node a `mix` intent names: the first 32 bytes of its variables.
fn mix_target(vars: Option<&[u8]>) -> Option<NodeId> {
    Some(NodeId(vars?.get(..32)?.try_into().ok()?))
}

fn mix_matches(view: GraphView<'_>, scope: &NodeId) -> bool {
    mix_target(warp_core::eint_vars_for_op(view, scope, MIX)).is_some()
}

fn mix_footprint(view: GraphView<'_>, scope: &NodeId) -> warp_core::Footprint {
    let mut footprint = warp_core::runtime_ingress_eint_read_footprint(view, scope);
    if let Some(target) = mix_target(warp_core::eint_vars_for_op(view, scope, MIX)) {
        let warp_id = view.warp_id();
        let slot = AttachmentKey::node_alpha(NodeKey {
            warp_id,
            local_id: target,
        });
        footprint.n_read.insert_with_warp(warp_id, target);
        footprint.a_read.insert(slot);
        footprint.a_write.insert(slot);
    }
    footprint
}

/// Replaces the target's atom by a hash of the atom and the intent, so the
/// result depends on everything that ran before.
fn mix_execute(
    view: &mut warp_core::ExecutionGraphView<'_, '_>,
    scope: &NodeId,
    delta: &mut TickDelta,
) {
    let Some(vars) = warp_core::observed_eint_vars_for_op(view, scope, MIX) else {
        return;
    };
    let Some(target) = mix_target(Some(vars)) else {
        return;
    };
    let warp_id = view.warp_id();
    let Some(AttachmentValue::Atom(atom)) = view.node_attachment(&target) else {
        return;
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(&atom.bytes);
    hasher.update(vars);
    delta.push(WarpOp::SetAttachment {
        key: AttachmentKey::node_alpha(NodeKey {
            warp_id,
            local_id: target,
        }),
        value: Some(AttachmentValue::Atom(AtomPayload::new(
            atom.type_id,
            Bytes::copy_from_slice(hasher.finalize().as_bytes()),
        ))),
    });
}

fn mix_package() -> warp_core::InstalledContractPackage<'static> {
    warp_core::InstalledContractPackage {
        identity: ContractPackageIdentity {
            package_name: "silent-scheduler-mix",
            package_version: "0.1.0",
            artifact_hash_hex: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        },
        registry: &Registry,
        verification_policy: ContractArtifactVerificationPolicy {
            echo_abi_version: 1,
            codec_id: "cbor-canon-v1",
            registry_version: 1,
            schema_sha256_hex: SCHEMA,
            wesley_generator_version: "echo-wesley-gen/0.1.0",
            helper_api_version: 1,
            footprint_certificates: &[],
            require_mutation_footprint_certificates: false,
        },
        mutation_handlers: vec![ContractMutationHandler {
            op_id: MIX,
            rule: warp_core::RewriteRule {
                id: make_type_id(MIX_RULE_ID).0,
                name: MIX_RULE,
                left: PatternGraph { nodes: vec![] },
                matcher: mix_matches,
                executor: warp_core::RuleExecutor::observed(mix_execute),
                compute_footprint: mix_footprint,
                factor_mask: 0,
                conflict_policy: warp_core::ConflictPolicy::Abort,
                join_fn: None,
            },
        }],
        inverse_handlers: vec![],
        query_observers: vec![],
    }
}

// =============================================================================
// The rig: one host, its log, and what an observer records
// =============================================================================

/// Silent passes and restarts, by place. A workload has at most
/// [`Schedule::PLACES`] places.
#[derive(Clone)]
struct Schedule {
    name: String,
    passes: [u32; Self::PLACES],
    restart: [bool; Self::PLACES],
}

impl Schedule {
    const PLACES: usize = 4;

    /// `passes` at `place`, then a restart if `restart`.
    fn at(place: usize, passes: u32, restart: bool) -> Self {
        let mut schedule = Self {
            name: format!("{passes}{}", if restart { "+restart" } else { "" }),
            passes: [0; Self::PLACES],
            restart: [false; Self::PLACES],
        };
        schedule.passes[place] = passes;
        schedule.restart[place] = restart;
        schedule
    }

    /// 0 to 7 passes at every place, and a restart at about half of them if
    /// `restarts`. xorshift64, so a seed is the whole description of a run.
    fn random(seed: u64, restarts: bool) -> Self {
        let mut word = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = || {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            word >> 32
        };
        Self {
            name: format!("random-{seed}{}", if restarts { "+restarts" } else { "" }),
            passes: std::array::from_fn(|_| u32::try_from(next() % 8).expect("below 8")),
            restart: std::array::from_fn(|_| next() % 2 == 0 && restarts),
        }
    }
}

/// Which host a rig builds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// One worldline, one head, four nodes.
    Single,
    /// As `Single`, with one envelope admitted per pass.
    Budgeted,
    /// One worldline with two heads.
    SharedWorldline,
    /// Two worldlines with one head each.
    TwoWorldlines,
    /// One worldline with the bounded-read package, for attempts.
    Reads,
    /// As `Reads`, with one envelope admitted per pass.
    BudgetedReads,
}

#[derive(Clone, Copy)]
struct Contest {
    /// The number of the pass, as the experiment counts.
    pass: u64,
    /// `GlobalTick` before it.
    tick: u64,
    /// `A` for Actions, `N` for the other category.
    ran: char,
    /// An Action was still to be void, so the turn may have passed to `N`.
    void: bool,
}

#[derive(Clone, Default)]
struct Observed {
    /// The members decided by each pass that decided any, in ingress order.
    admission: Vec<Vec<String>>,
    /// Each pass that decided something while both categories waited.
    contested: Vec<Contest>,
    /// The kind of each member's outcome.
    decisions: BTreeMap<String, String>,
    commits: Vec<Id>,
    tick_receipts: Vec<Id>,
    /// What an operation receipt or a causal receipt reference hashes to.
    receipts: BTreeMap<String, Id>,
    /// The state roots after each commit, then the final ones.
    state_roots: Vec<Id>,
    /// The state root of each worldline, then a hash of the atoms of each
    /// head: a root does not cover a node that is not reachable from it.
    final_state: Vec<Id>,
    clock: u64,
    /// Operational traces. `silent` is what the schedule inserted; the host
    /// shows it only through `global_tick`, and only until a restart.
    silent: u64,
    restarts: u64,
    passes: u64,
    global_tick: u64,
    commit_global_ticks: Vec<u64>,
    /// `affected_frontiers_root` of each tick transaction.
    frontiers: Vec<Id>,
    wal_commits: Vec<Id>,
}

/// The worldline of `host` in a new host whose head admits one envelope per
/// pass.
fn budgeted(host: &TrustedRuntimeHost, head: WriterHeadKey) -> TrustedRuntimeHost {
    let state = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("the worldline is registered")
        .state()
        .clone();
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(head.worldline_id, state)
        .expect("the worldline registers");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head,
            PlaybackMode::Play,
            InboxPolicy::Budgeted { max_per_tick: 1 },
            None,
            true,
        ))
        .expect("the head registers");
    let mut store = GraphStore::default();
    let root = make_node_id("root");
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("world"),
        },
    );
    let engine = EngineBuilder::new(store, root)
        .scheduler(SchedulerKind::Radix)
        .workers(1)
        .build();
    TrustedRuntimeHost::new(runtime, engine).expect("the host initializes")
}

struct Rig {
    shape: Shape,
    host: Option<TrustedRuntimeHost>,
    wal: Option<TempWalDir>,
    heads: Vec<WriterHeadKey>,
    nodes: Vec<NodeKey>,
    installed: Option<InstalledEchoOperation>,
    schedule: Schedule,
    place: usize,
    /// Submissions that wait for a decision: label, id, and whether Action.
    waiting: Vec<(String, Id, bool)>,
    /// Native submissions that a restart left accepted and not staged.
    unstaged: Vec<Id>,
    /// The next Action that is evaluated will be void.
    void_next: bool,
    submitted: Vec<(String, Id, bool)>,
    seen: Observed,
}

impl Rig {
    fn bare(shape: Shape) -> (TrustedRuntimeHost, Vec<WriterHeadKey>, Vec<NodeKey>) {
        match shape {
            Shape::Single => {
                let (host, head, nodes) = fixture_host_with_independent_nodes(4);
                (host, vec![head], nodes)
            }
            Shape::Budgeted => {
                let (host, head, nodes) = fixture_host_with_independent_nodes(4);
                (budgeted(&host, head), vec![head], nodes)
            }
            Shape::SharedWorldline => {
                let (host, first, second, nodes) = fixture_host_with_holding_head();
                (host, vec![first, second], nodes)
            }
            Shape::TwoWorldlines => {
                let (host, first, second, node) = fixture_host_with_two_worldlines();
                (host, vec![first, second], vec![node, node])
            }
            Shape::Reads => {
                let (host, head) = bounded_read_reopen::bare_host(b"hello");
                (host, vec![head], vec![bounded_read_reopen::root()])
            }
            Shape::BudgetedReads => {
                let (host, head) = bounded_read_reopen::bare_host(b"hello");
                (
                    budgeted(&host, head),
                    vec![head],
                    vec![bounded_read_reopen::root()],
                )
            }
        }
    }

    fn new(shape: Shape, schedule: Schedule, filesystem: bool) -> Self {
        let (mut host, heads, nodes) = Self::bare(shape);
        let wal = filesystem.then(TempWalDir::new);
        host.enable_runtime_wal(
            wal.as_ref()
                .map_or_else(TrustedRuntimeWalConfig::in_memory, |wal| {
                    TrustedRuntimeWalConfig::filesystem(wal.path())
                }),
        )
        .expect("the log opens");
        let installed = if matches!(shape, Shape::Reads | Shape::BudgetedReads) {
            install_package(&mut host);
            None
        } else {
            let installed = install_fixture_operation(&mut host);
            host.install_echo_operation_action_admission_policy_v1(invocation_policy());
            Some(installed)
        };
        host.register_contract_package(mix_package())
            .expect("the native package installs");
        Self {
            shape,
            host: Some(host),
            wal,
            heads,
            nodes,
            installed,
            schedule,
            place: 0,
            waiting: Vec::new(),
            unstaged: Vec::new(),
            void_next: false,
            submitted: Vec::new(),
            seen: Observed::default(),
        }
    }

    fn host(&self) -> &TrustedRuntimeHost {
        self.host.as_ref().expect("the host is open")
    }

    fn host_mut(&mut self) -> &mut TrustedRuntimeHost {
        self.host.as_mut().expect("the host is open")
    }

    fn global_tick(&self) -> u64 {
        self.host().runtime().global_tick().as_u64()
    }

    /// One pass that finds no work.
    fn silent_pass(&mut self) {
        let steps = self.host_mut().tick_once().expect("a silent pass runs");
        assert!(steps.is_empty(), "a silent pass commits nothing");
        self.seen.passes += 1;
        self.seen.silent += 1;
    }

    /// The process ends and a new one opens the same log.
    fn restart(&mut self) {
        drop(self.host.take());
        let (mut host, _, _) = Self::bare(self.shape);
        let wal = self.wal.as_ref().expect("only a filesystem log restarts");
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal.path()))
            .unwrap_or_else(|error| {
                panic!(
                    "the log of {:?} opens again: {error:?}",
                    self.seen.decisions
                )
            });
        if matches!(self.shape, Shape::Reads | Shape::BudgetedReads) {
            install_grant(&mut host, &bounded_read_reopen::grant());
        } else {
            host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        }
        host.register_contract_package(mix_package())
            .expect("the native package installs again");
        self.host = Some(host);
        self.seen.restarts += 1;
        self.void_next = false;
    }

    /// A place where nothing is pending: the schedule may insert silent
    /// passes and a restart here, and they must write nothing.
    fn gap(&mut self) {
        assert!(self.waiting.is_empty(), "nothing is pending at a gap");
        let place = self.place;
        self.place += 1;
        let before = self.wal_digests();
        for _ in 0..self.schedule.passes[place] {
            self.silent_pass();
        }
        assert_eq!(self.wal_digests(), before, "a silent pass writes nothing");
        if self.schedule.restart[place] {
            self.restart();
        }
    }

    /// A place where work is pending. No silent pass fits here, but a restart
    /// does. The new process admits Actions by itself, and the host stages
    /// native work again only after the first pass.
    fn interruption(&mut self) {
        let place = self.place;
        self.place += 1;
        if self.schedule.restart[place] {
            self.restart();
            self.unstaged = self
                .waiting
                .iter()
                .filter(|(_, _, action)| !action)
                .map(|(_, id, _)| *id)
                .collect();
        }
    }

    /// Makes the next bounded read that is evaluated void, as an operational
    /// limit or a failed allocation does.
    fn void_once(&mut self) {
        self.host_mut().inject_bounded_read_void_for_test();
        self.void_next = true;
    }

    fn wal_digests(&self) -> Vec<Id> {
        self.host()
            .runtime_wal()
            .expect("the log is open")
            .commits()
            .iter()
            .map(|commit| commit.commit_digest)
            .collect()
    }

    fn atom(&self, head: usize, node: usize) -> Vec<u8> {
        let node = self.nodes[node];
        let frontier = self
            .host()
            .runtime()
            .worldlines()
            .get(&self.heads[head].worldline_id)
            .expect("the worldline is registered");
        let store = frontier
            .state()
            .store(&node.warp_id)
            .expect("the warp has a store");
        let Some(AttachmentValue::Atom(atom)) = store.node_attachment(&node.local_id) else {
            panic!("the node holds an atom");
        };
        atom.bytes.to_vec()
    }

    fn submitted(&mut self, label: &str, id: Id, action: bool) {
        self.waiting.push((label.to_owned(), id, action));
        self.submitted.push((label.to_owned(), id, action));
    }

    /// Submits a compare-and-set Action from the value now stored.
    fn act(&mut self, head: usize, node: usize, replacement: &[u8], label: &str) {
        let current = self.atom(head, node);
        self.act_expecting(head, node, &current, replacement, label);
    }

    fn act_expecting(
        &mut self,
        head: usize,
        node: usize,
        expected: &[u8],
        replacement: &[u8],
        label: &str,
    ) {
        let invocation = self.invocation(head, node, expected, replacement);
        self.send(head, invocation, label);
    }

    fn invocation(&self, head: usize, node: usize, expected: &[u8], replacement: &[u8]) -> Vec<u8> {
        let installed = self.installed.as_ref().expect("the fixed operation");
        action_invocation(
            self.host(),
            installed,
            self.heads[head],
            self.nodes[node],
            expected,
            replacement,
        )
    }

    fn send(&mut self, head: usize, invocation: Vec<u8>, label: &str) {
        let head = self.heads[head];
        let id = submit_action(self.host_mut(), head, invocation);
        self.submitted(label, id, true);
    }

    /// Submits an Action whose package is not installed. The host refuses it
    /// at admission, records the refusal, and no head sees it.
    fn act_unavailable(&mut self, label: &str) {
        let head = self.heads[0];
        let node = self.nodes[0];
        let coordinate = "echo.fixture.Unavailable.v1";
        let package = operation_package_at(
            coordinate,
            make_type_id("operation-fixture-node"),
            make_type_id("operation-fixture-atom"),
        )
        .to_canonical_bytes()
        .expect("the package encodes");
        let basis = self
            .host()
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("the basis resolves");
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            warp_core::echo_operation_package_id_v1(&package),
            coordinate,
            basis,
            digest("fixture-authority-grant"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            node,
            digest("any"),
            b"never".to_vec(),
        )
        .to_canonical_bytes()
        .expect("the invocation encodes");
        let id = submit_action(self.host_mut(), head, invocation);
        self.submitted(label, id, true);
    }

    /// Submits a bounded read, under a grant that lets it run or one that
    /// makes it violate and leaves an attempt record.
    fn read(&mut self, expected: &[u8], lawful: bool, label: &str) {
        let head = self.heads[0];
        let grant = if lawful {
            bounded_read_reopen::grant()
        } else {
            grant_without_capability()
        };
        install_grant(self.host_mut(), &grant);
        let read = bounded_read_reopen::naming(
            &bounded_read_reopen::read_root_invocation(self.host(), head),
            grant.identity(),
        );
        let id = bounded_read_reopen::submit(self.host_mut(), head, expecting(&read, expected));
        self.submitted(label, id, true);
    }

    /// Submits and stages the native intent, which is not an Action.
    fn mix(&mut self, head: usize, node: usize, label: &str) {
        let mut vars = self.nodes[node].local_id.0.to_vec();
        vars.extend_from_slice(label.as_bytes());
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::ExactHead {
                key: self.heads[head],
            },
            make_intent_kind("echo.intent/eint-v1"),
            echo_wasm_abi::pack_intent_v1(MIX, &vars).expect("the intent packs"),
        );
        let host = self.host_mut();
        let id = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the native intent is durable")
            .submission_id;
        host.admit_installed_contract_submission(id)
            .expect("the native intent is staged");
        self.submitted(label, id, false);
    }

    /// A commit no submission asked for: the host commits a prepared
    /// operation directly.
    fn commit_unsubmitted(&mut self, node: usize, replacement: &[u8]) {
        let current = self.atom(0, node);
        let (head, node) = (self.heads[0], self.nodes[node]);
        let installed = self.installed.clone().expect("the fixed operation");
        let invocation =
            action_invocation(self.host(), &installed, head, node, &current, replacement);
        let host = self.host_mut();
        let admitted = host
            .admit_echo_operation_invocation(&invocation_policy(), &invocation)
            .expect("the invocation is admitted");
        let EchoOperationPreparationV1::Prepared(prepared) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the operation prepares");
        };
        host.commit_prepared_echo_operation_v1(prepared)
            .expect("the host commits it");
    }

    fn decision(&mut self, id: &Id, action: bool) -> Option<String> {
        let host = self.host_mut();
        if action {
            if let Some(outcome) = host.echo_operation_action_outcome_v1(id) {
                let shown = format!("{outcome:?}");
                return Some(shown.split('(').next().expect("a variant").to_owned());
            }
            return host
                .echo_operation_action_admission_obstruction_v1(id)
                .map(|_| "RefusedAtAdmission".to_owned());
        }
        match host.app().observe_intent_outcome(id) {
            warp_core::IntentOutcome::Pending { .. } => None,
            outcome => {
                let shown = format!("{outcome:?}");
                Some(shown.split(' ').next().expect("a variant").to_owned())
            }
        }
    }

    /// Runs passes until every submission is decided, and none after that.
    fn settle(&mut self) {
        for _ in 0..64 {
            if self.waiting.is_empty() {
                return;
            }
            let tick = self.global_tick();
            let both = self.waiting.iter().any(|(_, _, action)| *action)
                && self
                    .waiting
                    .iter()
                    .any(|(_, id, action)| !action && !self.unstaged.contains(id));
            self.host_mut().tick_once().expect("the pass runs");
            self.seen.passes += 1;
            for id in std::mem::take(&mut self.unstaged) {
                self.host_mut()
                    .admit_installed_contract_submission(id)
                    .expect("the native intent is staged again");
            }
            let mut decided = Vec::new();
            let mut category = None;
            for (label, id, action) in std::mem::take(&mut self.waiting) {
                if let Some(decision) = self.decision(&id, action) {
                    self.seen.decisions.insert(label.clone(), decision);
                    decided.push(label);
                    category = Some(if action { 'A' } else { 'N' });
                } else {
                    self.waiting.push((label, id, action));
                }
            }
            if let (true, Some(category)) = (both, category) {
                self.seen.contested.push(Contest {
                    pass: self.seen.passes,
                    tick,
                    ran: category,
                    void: self.void_next,
                });
            }
            if category != Some('N') {
                self.void_next = false;
            }
            if !decided.is_empty() {
                self.seen.admission.push(decided);
            }
        }
        panic!("undecided after 64 passes: {:?}", self.waiting);
    }

    fn finish(mut self) -> Observed {
        assert!(self.place <= Schedule::PLACES);
        if self.shape == Shape::Single {
            let clock = self.atom(0, 3);
            self.seen.clock = String::from_utf8(clock)
                .ok()
                .and_then(|text| text.strip_prefix("t=")?.parse().ok())
                .unwrap_or(0);
        }
        // What an operator can read. A repair that gives passes a counter of
        // their own reads that one here, and changes nothing else.
        self.seen.global_tick = self.global_tick();
        let worldlines = self
            .heads
            .iter()
            .map(|head| head.worldline_id)
            .collect::<BTreeSet<_>>();
        for (label, id, action) in self.submitted.clone() {
            let receipt = if action {
                match self.host().echo_operation_action_outcome_v1(&id) {
                    Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                        Some(receipt.digest())
                    }
                    _ => None,
                }
            } else {
                match self.host_mut().app().observe_intent_outcome(&id) {
                    warp_core::IntentOutcome::Applied { receipt, .. } => {
                        Some(receipt.causal_receipt_ref.identity_digest())
                    }
                    _ => None,
                }
            };
            if let Some(receipt) = receipt {
                self.seen.receipts.insert(label, receipt);
            }
        }
        let atoms = (0..self.heads.len())
            .map(|head| {
                let mut hasher = blake3::Hasher::new();
                for node in 0..self.nodes.len() {
                    hasher.update(blake3::hash(&self.atom(head, node)).as_bytes());
                }
                *hasher.finalize().as_bytes()
            })
            .collect::<Vec<_>>();
        let host = self.host.as_ref().expect("the host is open");
        for worldline in worldlines {
            let length = host.provenance().len(worldline).expect("a history");
            for tick in 0..length {
                let entry = host
                    .provenance()
                    .entry(worldline, WorldlineTick::from_raw(tick))
                    .expect("an entry");
                self.seen.commits.push(entry.expected.commit_hash);
                self.seen.state_roots.push(entry.expected.state_root);
                self.seen
                    .commit_global_ticks
                    .push(entry.commit_global_tick.as_u64());
                self.seen
                    .tick_receipts
                    .extend(entry.tick_receipt.map(|receipt| receipt.digest()));
            }
            self.seen.final_state.push(
                host.runtime()
                    .worldlines()
                    .get(&worldline)
                    .expect("the worldline is registered")
                    .state()
                    .state_root(),
            );
        }
        self.seen.final_state.extend(atoms);
        let log = host.runtime_wal().expect("the log is open").commits();
        self.seen.frontiers = log
            .iter()
            .filter(|commit| {
                matches!(
                    commit.transaction_kind,
                    WalTransactionKind::SchedulerTick | WalTransactionKind::ExecutableOperationTick
                )
            })
            .map(|commit| commit.affected_frontiers_root)
            .collect();
        self.seen.wal_commits = log.iter().map(|commit| commit.commit_digest).collect();
        self.seen
    }
}

// =============================================================================
// The workloads
// =============================================================================

struct Workload {
    name: &'static str,
    shape: Shape,
    /// The place where the uniform schedules put their passes.
    place: usize,
    run: fn(&mut Rig),
}

/// Contested work on one node, whose two orders give different states.
fn contest(rig: &mut Rig, head: usize, node: usize, suffix: &str) {
    rig.act(head, node, b"contested", &format!("A{suffix}"));
    rig.mix(head, node, &format!("N{suffix}"));
    rig.settle();
}

/// One commit first, so that the contest has a parent that is in the log.
fn warm(rig: &mut Rig) {
    rig.act(0, 0, b"warm", "warm");
    rig.settle();
}

const WORKLOADS: &[Workload] = &[
    Workload {
        name: "one intent, then one that follows it",
        shape: Shape::Single,
        place: 0,
        run: |rig| {
            rig.gap();
            rig.act(0, 0, b"one", "A1");
            rig.settle();
            rig.gap();
            rig.act(0, 0, b"two", "A2");
            rig.settle();
        },
    },
    Workload {
        name: "two competing categories",
        shape: Shape::Single,
        place: 1,
        run: |rig| {
            rig.gap();
            warm(rig);
            rig.gap();
            contest(rig, 0, 0, "1");
            rig.gap();
            // Elsewhere, so that the state still shows the contest.
            rig.act(0, 1, b"after", "A2");
            rig.settle();
        },
    },
    Workload {
        name: "two heads on one worldline",
        shape: Shape::SharedWorldline,
        place: 1,
        run: |rig| {
            rig.gap();
            warm(rig);
            rig.gap();
            contest(rig, 0, 0, "1");
            rig.gap();
            contest(rig, 1, 1, "2");
        },
    },
    Workload {
        name: "two heads on two worldlines",
        shape: Shape::TwoWorldlines,
        place: 1,
        run: |rig| {
            rig.gap();
            warm(rig);
            rig.gap();
            contest(rig, 0, 0, "1");
            rig.gap();
            contest(rig, 1, 1, "2");
        },
    },
    Workload {
        name: "refusals",
        shape: Shape::Single,
        place: 1,
        run: |rig| {
            warm(rig);
            // Stale, so refused inside a tick: it commits without an effect.
            let current = rig.atom(0, 1);
            let stale = rig.invocation(0, 1, &current, b"never");
            rig.act(0, 1, b"first", "first");
            rig.settle();
            rig.send(0, stale, "refused");
            rig.settle();
            rig.gap();
            // Refused at admission: durable, but the pass writes no tick.
            rig.act_unavailable("unavailable");
            rig.settle();
            rig.gap();
            contest(rig, 0, 0, "1");
        },
    },
    Workload {
        name: "deferred work",
        shape: Shape::Budgeted,
        place: 0,
        run: |rig| {
            warm(rig);
            rig.gap();
            for node in 1..4 {
                rig.act(0, node, b"contested", &format!("A{node}"));
                rig.mix(0, node, &format!("N{node}"));
            }
            rig.settle();
        },
    },
    Workload {
        name: "a commit nobody submitted",
        shape: Shape::Single,
        place: 0,
        run: |rig| {
            rig.commit_unsubmitted(1, b"by the host");
            rig.gap();
            contest(rig, 0, 0, "1");
        },
    },
    Workload {
        name: "simulation time as application state",
        shape: Shape::Single,
        place: 1,
        run: |rig| {
            rig.act(0, 3, b"t=1", "clock-1");
            rig.settle();
            rig.gap();
            rig.act(0, 3, b"t=2", "clock-2");
            rig.settle();
            rig.gap();
            contest(rig, 0, 0, "1");
            rig.gap();
            rig.act(0, 3, b"t=3", "clock-3");
            rig.settle();
        },
    },
    Workload {
        name: "attempts without a commit",
        shape: Shape::Reads,
        place: 1,
        run: |rig| {
            rig.read(b"hello", false, "attempt-1");
            rig.settle();
            rig.gap();
            rig.read(b"hellp", false, "attempt-2");
            rig.settle();
            rig.gap();
            rig.read(b"hello", true, "A1");
            rig.mix(0, 0, "N1");
            rig.settle();
        },
    },
    Workload {
        name: "two Actions for one node",
        shape: Shape::Single,
        place: 0,
        run: |rig| {
            rig.gap();
            warm(rig);
            // Two pairs, since the order inside a category is that of a hash.
            for (node, x, y) in [(1, "X1", "Y1"), (2, "X2", "Y2")] {
                rig.gap();
                rig.act(0, node, x.as_bytes(), x);
                rig.act(0, node, y.as_bytes(), y);
                rig.settle();
            }
        },
    },
    Workload {
        name: "a stop while both categories wait",
        shape: Shape::Single,
        place: 1,
        run: |rig| {
            rig.gap();
            warm(rig);
            rig.act(0, 0, b"contested", "A1");
            rig.mix(0, 0, "N1");
            rig.interruption();
            rig.settle();
        },
    },
    Workload {
        name: "a turn that is only void",
        shape: Shape::Reads,
        place: 0,
        run: |rig| {
            rig.gap();
            rig.read(b"hello", true, "A1");
            rig.void_once();
            rig.mix(0, 0, "N1");
            rig.settle();
        },
    },
];

const SEEDS: [u64; 4] = [1, 2, 3, 4];

fn schedules(workload: &Workload) -> Vec<Schedule> {
    let mut all = Vec::new();
    for restart in [false, true] {
        for passes in [0, 1, 2, 1000] {
            all.push(Schedule::at(workload.place, passes, restart));
        }
        for seed in SEEDS {
            all.push(Schedule::random(seed, restart));
        }
    }
    all
}

fn run(workload: &Workload, schedule: Schedule) -> Observed {
    let mut rig = Rig::new(workload.shape, schedule, true);
    (workload.run)(&mut rig);
    rig.finish()
}

// =============================================================================
// The obligations
// =============================================================================

/// The obligations of a run beside the run with no silent pass and no
/// restart, and whether each is met.
///
/// - `admission-order`: the same members are decided in the same passes.
/// - `semantic-commitments`: the same worldline commits and tick receipts.
/// - `state`: the same final state.
/// - `decisions`: each member has the same kind of outcome.
/// - `fairness`: while both categories wait, neither runs in two passes in a
///   row, unless the other one had only void work to offer.
/// - `simulation-time`: the application's own clock shows the same time.
/// - `traces`: a host that did not restart still counts every pass it ran.
fn obligations(base: &Observed, run: &Observed) -> [(&'static str, bool); 7] {
    [
        ("admission-order", run.admission == base.admission),
        (
            "semantic-commitments",
            run.commits == base.commits && run.tick_receipts == base.tick_receipts,
        ),
        ("state", run.final_state == base.final_state),
        ("decisions", run.decisions == base.decisions),
        (
            "fairness",
            run.contested.windows(2).all(|pair| {
                pair[1].pass != pair[0].pass + 1 || pair[1].ran != pair[0].ran || pair[1].void
            }),
        ),
        ("simulation-time", run.clock == base.clock),
        (
            "traces",
            run.restarts > 0 || run.global_tick + base.passes == base.global_tick + run.passes,
        ),
    ]
}

const ALL_FOUR: &[&str] = &[
    "admission-order",
    "semantic-commitments",
    "state",
    "decisions",
];

/// KNOWN DEFECT: the obligations that some schedule breaks today.
///
/// Three causes are behind them: the parity that chooses the category, the tick
/// in the basis that an Action names, and staging that a restart forgets. The
/// design says which step repairs which entry.
const KNOWN_VIOLATIONS: &[(&str, &[&str])] = &[
    (
        "one intent, then one that follows it",
        &["semantic-commitments"],
    ),
    ("two competing categories", ALL_FOUR),
    ("two heads on one worldline", ALL_FOUR),
    ("two heads on two worldlines", ALL_FOUR),
    ("refusals", ALL_FOUR),
    ("deferred work", ALL_FOUR),
    ("a commit nobody submitted", ALL_FOUR),
    ("simulation time as application state", ALL_FOUR),
    // The Action only reads, so either order leaves the same state.
    (
        "attempts without a commit",
        &["admission-order", "semantic-commitments", "decisions"],
    ),
    // Both are decided in one pass, so only the winner changes.
    (
        "two Actions for one node",
        &["semantic-commitments", "state", "decisions"],
    ),
    ("a stop while both categories wait", ALL_FOUR),
    ("a turn that is only void", &[]),
];

fn json_ids(ids: &[Id]) -> String {
    let ids = ids
        .iter()
        .map(|id| format!("\"{}\"", hex::encode(id)))
        .collect::<Vec<_>>();
    format!("[{}]", ids.join(","))
}

fn json_row(workload: &Workload, schedule: &Schedule, run: &Observed) -> String {
    let contested = run
        .contested
        .iter()
        .map(|contest| {
            format!(
                "[{},{},\"{}\",{}]",
                contest.pass, contest.tick, contest.ran, contest.void
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let mut out = String::new();
    write!(
        out,
        "{{\"workload\":{:?},\"schedule\":{:?},\"silent\":{},\"restarts\":{},\"admission\":{:?},\
         \"contested\":[{contested}],\"decisions\":{:?},\"commits\":{},\"tick_receipts\":{},\"receipts\":{},\
         \"state_roots\":{},\"final_state\":{},\"clock\":{},\"passes\":{},\"global_tick\":{},\
         \"commit_global_ticks\":{:?},\"frontiers\":{},\"wal_commits\":{}}}",
        workload.name,
        schedule.name,
        run.silent,
        run.restarts,
        run.admission,
        run.decisions,
        json_ids(&run.commits),
        json_ids(&run.tick_receipts),
        json_ids(&run.receipts.values().copied().collect::<Vec<_>>()),
        json_ids(&run.state_roots),
        json_ids(&run.final_state),
        run.clock,
        run.passes,
        run.global_tick,
        run.commit_global_ticks,
        json_ids(&run.frontiers),
        json_ids(&run.wal_commits),
    )
    .expect("a string takes text");
    out
}

/// Every workload under every schedule. The obligations that are broken are
/// exactly those of [`KNOWN_VIOLATIONS`]: a new breach fails here, and so
/// does a repair that leaves its entry behind.
#[test]
fn silent_passes_and_restarts_break_exactly_the_known_obligations() {
    let mut rows = Vec::new();
    let mut found = Vec::new();
    for (workload, (name, _)) in WORKLOADS.iter().zip(KNOWN_VIOLATIONS) {
        assert_eq!(workload.name, *name);
        let all = schedules(workload);
        let base = run(workload, all[0].clone());
        let mut broken = BTreeSet::new();
        for schedule in &all {
            let seen = run(workload, schedule.clone());
            for (obligation, met) in obligations(&base, &seen) {
                if !met {
                    broken.insert(obligation);
                }
            }
            rows.push(json_row(workload, schedule, &seen));
        }
        found.push((*name, broken));
    }
    if let Ok(path) = std::env::var("ECHO_SILENT_SCHEDULER_OUT") {
        fs::write(path, format!("[{}]\n", rows.join(",\n"))).expect("the observations are written");
    }
    let known = KNOWN_VIOLATIONS
        .iter()
        .map(|(name, expected)| (*name, expected.iter().copied().collect::<BTreeSet<_>>()))
        .collect::<Vec<_>>();
    assert_eq!(found, known);
}

// =============================================================================
// The present behavior in detail
// =============================================================================

fn competing(passes: u32, restart: bool) -> Observed {
    run(&WORKLOADS[1], Schedule::at(1, passes, restart))
}

/// KNOWN DEFECT. An odd number of silent passes reverses the order of two
/// competing categories, and with it the decision, the history and the
/// state. An even number leaves the order, but the next request already has
/// another identity, because the basis it names holds the global tick.
#[test]
fn known_defect_silent_passes_choose_the_order() {
    let [none, one, two, thousand] = [0, 1, 2, 1000].map(|passes| competing(passes, false));

    let order = |run: &Observed| run.admission[1..3].concat();
    assert_eq!(order(&none), ["N1", "A1"]);
    assert_eq!(order(&one), ["A1", "N1"]);
    assert_eq!(order(&two), ["N1", "A1"]);
    assert_eq!(order(&thousand), ["N1", "A1"]);

    assert_eq!(none.decisions["A1"], "Obstructed");
    assert_eq!(one.decisions["A1"], "Committed");
    assert_ne!(one.final_state, none.final_state);

    for even in [&two, &thousand] {
        // The commits up to the contest are equal, the one after it is not.
        assert_eq!(even.commits[..3], none.commits[..3]);
        assert_ne!(even.commits[3], none.commits[3]);
        assert_ne!(even.tick_receipts[3], none.tick_receipts[3]);
        // The state is the same, the evidence about it is not.
        assert_eq!(even.state_roots, none.state_roots);
        assert_ne!(even.receipts, none.receipts);
        assert_ne!(even.frontiers, none.frontiers);
        assert_ne!(even.wal_commits, none.wal_commits);
    }
}

/// KNOWN DEFECT. A restart forgets the silent passes: the global tick goes
/// back to the largest one in the log, and the contest is decided as if they
/// had not run. A run with an odd number of them is therefore decided one way
/// by a process that lives on and the other way by one that restarts.
#[test]
fn known_defect_a_restart_reverses_the_order() {
    let reference = competing(0, false);
    for passes in [0, 1, 2, 1000] {
        let live = competing(passes, false);
        let restarted = competing(passes, true);
        assert_eq!(live.contested[0].tick, 1 + u64::from(passes));
        assert_eq!(restarted.contested[0].tick, 1, "the passes are forgotten");
        assert_eq!(restarted.commits, reference.commits);
        assert_eq!(restarted.tick_receipts, reference.tick_receipts);
        assert_eq!(restarted.receipts, reference.receipts);
        assert_eq!(restarted.final_state, reference.final_state);
        assert_eq!(live.admission != restarted.admission, passes % 2 == 1);
        // A new writer epoch changes the storage commitment in any case.
        assert_ne!(restarted.wal_commits, reference.wal_commits);
        assert_eq!(restarted.frontiers, reference.frontiers);
    }
}

/// KNOWN DEFECT. No unusual schedule is needed: `run_until_idle` always ends
/// with a pass that finds nothing, so an ordinary drain followed by a restart
/// is enough.
#[test]
fn known_defect_an_ordinary_drain_ends_with_a_forgotten_pass() {
    let first = |restart: bool| {
        let mut rig = Rig::new(Shape::Single, Schedule::at(0, 0, false), true);
        rig.act(0, 0, b"warm", "warm");
        let report = rig.host_mut().run_until_idle(8).expect("the drain ends");
        assert_eq!((report.scheduler_passes, report.committed_steps), (2, 1));
        rig.waiting.clear();
        assert_eq!(rig.global_tick(), 2);
        if restart {
            rig.restart();
            assert_eq!(rig.global_tick(), 1);
        }
        contest(&mut rig, 0, 0, "1");
        rig.finish().admission[0].clone()
    };
    assert_eq!(first(false), ["A1"]);
    assert_eq!(first(true), ["N1"]);
}

/// KNOWN DEFECT. Two heads with work in the same pass, in memory: each head
/// chooses by the same parity, so one silent pass reverses both. (A
/// filesystem log refuses such a pass; see the next test.)
#[test]
fn known_defect_one_silent_pass_reverses_every_head() {
    let run = |shape: Shape, passes: u32| {
        let mut rig = Rig::new(shape, Schedule::at(0, passes, false), false);
        warm(&mut rig);
        rig.gap();
        for (head, node) in [(0, 0), (1, 1)] {
            rig.act(head, node, b"contested", &format!("A{head}"));
            rig.mix(head, node, &format!("N{head}"));
        }
        rig.settle();
        rig.finish().admission[1..].to_vec()
    };
    for shape in [Shape::SharedWorldline, Shape::TwoWorldlines] {
        assert_eq!(run(shape, 0), [["N0", "N1"], ["A0", "A1"]]);
        assert_eq!(run(shape, 1), [["A0", "A1"], ["N0", "N1"]]);
        assert_eq!(run(shape, 2), run(shape, 0));
    }
}

/// Scope of today's fairness between heads. A pass visits every head, so no
/// head waits for another. On a filesystem log that pass is refused as a
/// whole when two heads have work, each time it is tried.
#[test]
fn a_filesystem_log_never_serves_two_heads_that_have_work_together() {
    let mut rig = Rig::new(Shape::TwoWorldlines, Schedule::at(0, 0, false), true);
    rig.mix(0, 0, "N0");
    rig.mix(1, 1, "N1");
    for _ in 0..4 {
        assert!(matches!(
            rig.host_mut().tick_once(),
            Err(TrustedRuntimeHostError::Wal(
                TrustedRuntimeWalError::FilesystemAtomicBatchUnsupported { .. }
            ))
        ));
        assert_eq!(rig.global_tick(), 0, "a failed pass is undone");
    }
}

/// KNOWN DEFECT. A pass whose Actions are all void records nothing. If the
/// process restarts after each such pass, the parity is the same each time,
/// the Action is chosen each time, and the native intent never runs. A
/// process that lives on serves it in the next pass.
#[test]
fn known_defect_a_void_choice_starves_the_other_category_across_restarts() {
    let mut rig = Rig::new(Shape::Reads, Schedule::at(0, 0, false), true);
    rig.read(b"hello", true, "A");
    rig.mix(0, 0, "N");
    let native = rig.waiting[1].1;
    for _ in 0..5 {
        assert_eq!(rig.global_tick(), 0);
        rig.host_mut().inject_bounded_read_void_for_test();
        let steps = rig.host_mut().tick_once().expect("the void pass runs");
        assert!(steps.is_empty());
        assert_eq!(rig.decision(&native, false), None, "the intent still waits");
        rig.restart();
        rig.host_mut()
            .admit_installed_contract_submission(native)
            .expect("the native intent is staged again");
    }
    rig.host_mut().inject_bounded_read_void_for_test();
    rig.host_mut().tick_once().expect("the void pass runs");
    rig.host_mut().tick_once().expect("the next pass runs");
    assert_eq!(rig.decision(&native, false).as_deref(), Some("Applied"));
}

/// KNOWN DEFECT. The counter is one for the whole runtime, so a commit on
/// another worldline chooses the order here as well.
#[test]
fn known_defect_work_on_another_worldline_chooses_the_order_here() {
    let first = |elsewhere: bool| {
        let schedule = Schedule::at(0, 0, false);
        let mut rig = Rig::new(Shape::TwoWorldlines, schedule, true);
        warm(&mut rig);
        if elsewhere {
            rig.act(1, 1, b"elsewhere", "elsewhere");
            rig.settle();
        }
        contest(&mut rig, 0, 0, "1");
        let order = rig.finish().admission.concat();
        order.into_iter().rev().take(2).collect::<Vec<_>>()
    };
    assert_eq!(first(false), ["A1", "N1"], "N1 ran first");
    assert_eq!(first(true), ["N1", "A1"], "A1 ran first");
}

/// KNOWN DEFECT. A host that ran one silent pass holds nothing a log could
/// miss, and yet it may no longer open one: the tick it reached is not in the
/// log.
#[test]
fn known_defect_a_silent_pass_keeps_a_host_from_opening_a_log() {
    let (mut host, _, _) = fixture_host();
    assert!(host.tick_once().expect("a silent pass runs").is_empty());
    assert!(matches!(
        host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory()),
        Err(TrustedRuntimeHostError::Wal(
            TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                gap: RuntimeWalActivationGap::GlobalTick
            }
        ))
    ));
}

/// KNOWN DEFECT, found on the way and independent of scheduler passes. An
/// Action that names a value its basis never held is refused and the refusal
/// is recorded. Recovery then refuses the whole log, each time and without changing it. The
/// records themselves stay whole and can still be read.
#[test]
fn known_defect_a_recorded_refusal_can_keep_the_log_from_opening() {
    let mut rig = Rig::new(Shape::Single, Schedule::at(0, 0, false), true);
    warm(&mut rig);
    rig.act_expecting(0, 1, b"not stored", b"never", "refused");
    let id = rig.waiting[0].1;
    rig.settle();
    let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
        rig.host().echo_operation_action_outcome_v1(&id)
    else {
        panic!("the Action is refused");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );
    let commits = rig.wal_digests();
    drop(rig.host.take());
    let path = rig.wal.as_ref().expect("a filesystem log").path();
    let recovered = || {
        warp_core::causal_wal::recover_filesystem_store(
            path,
            warp_core::causal_wal::RecoveryAccessMode::ReadOnly,
        )
        .expect("the records are whole")
    };
    let before = recovered();
    for _ in 0..3 {
        let (mut host, _, _) = Rig::bare(Shape::Single);
        let error = host
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(path))
            .expect_err("the log does not open");
        assert!(format!("{error:?}").contains("Action basis disagrees with reconstructed"));
        drop(host);
        assert_eq!(recovered(), before, "nothing in the log changed");
    }
    assert_eq!(before.transactions.len(), commits.len());
}

/// KNOWN DEFECT. A restart changes the order also when no pass was silent. A
/// pass that only refuses at admission records the refusal and not its tick,
/// so a restart keeps the refusal and forgets the pass.
#[test]
fn known_defect_a_restart_forgets_a_pass_that_recorded_a_refusal() {
    let workload = &WORKLOADS[4];
    assert_eq!(workload.name, "refusals");
    let live = run(workload, Schedule::at(1, 0, false));
    let restarted = run(workload, Schedule::at(1, 0, true));
    assert_eq!((live.silent, restarted.silent), (0, 0));
    assert_eq!(live.decisions["unavailable"], "RefusedAtAdmission");
    assert_eq!(restarted.decisions["unavailable"], "RefusedAtAdmission");
    assert_eq!(
        (live.contested[0].ran, restarted.contested[0].ran),
        ('A', 'N')
    );
    assert_ne!(live.final_state, restarted.final_state);
}

/// KNOWN DEFECT, and the negative control of the experiment. The parity of
/// `GlobalTick` alone predicts the category of every contested pass.
#[test]
fn known_defect_parity_predicts_every_choice() {
    for workload in WORKLOADS
        .iter()
        .filter(|workload| workload.shape == Shape::Budgeted)
    {
        for schedule in schedules(workload) {
            for contest in run(workload, schedule).contested {
                let predicted = if contest.tick % 2 == 0 { 'A' } else { 'N' };
                assert_eq!(contest.ran, predicted, "{}", workload.name);
            }
        }
    }
}

/// KNOWN DEFECT. Silent passes before a commit choose the winner between two
/// Actions formed on it. The Actions name its tick, their ids hash that name,
/// and the smaller id wins. So the count matters and not its parity, and a
/// restart after the passes gives the result without them.
#[test]
fn known_defect_silent_passes_choose_the_winner_of_two_actions() {
    let winner = |passes: u32, restart: bool| {
        let mut rig = Rig::new(Shape::Single, Schedule::at(0, passes, restart), true);
        rig.gap();
        warm(&mut rig);
        rig.act(0, 1, b"X", "X");
        rig.act(0, 1, b"Y", "Y");
        rig.settle();
        let seen = rig.finish();
        assert!(seen.contested.is_empty(), "there is only one category");
        let won = |label: &str| seen.decisions[label] == "Committed";
        assert_ne!(won("X"), won("Y"));
        if won("X") {
            'X'
        } else {
            'Y'
        }
    };
    let passes = [0, 1, 2, 3, 4, 6, 8, 1000];
    assert_eq!(
        passes.map(|count| winner(count, false)),
        ['Y', 'X', 'Y', 'X', 'Y', 'X', 'X', 'X']
    );
    assert_eq!(passes.map(|count| winner(count, true)), ['Y'; 8]);
}

/// KNOWN DEFECT. The log holds an accepted native request and not that it was
/// staged. After a restart the Action is offered at once and the native
/// request only when the host has staged it again. A host that stages first
/// gets the live order.
#[test]
fn known_defect_a_restart_forgets_what_was_waiting() {
    let first = |restart: bool, host_stages_first: bool| {
        let mut rig = Rig::new(Shape::Single, Schedule::at(0, 0, restart), true);
        warm(&mut rig);
        rig.act(0, 0, b"contested", "A");
        rig.mix(0, 0, "N");
        rig.interruption();
        if host_stages_first {
            for id in std::mem::take(&mut rig.unstaged) {
                rig.host_mut()
                    .admit_installed_contract_submission(id)
                    .expect("the native intent is staged again");
            }
        }
        rig.settle();
        let seen = rig.finish();
        (seen.admission[1].clone(), seen.decisions["A"].clone())
    };
    let live = (vec!["N".to_owned()], "Obstructed".to_owned());
    let other = (vec!["A".to_owned()], "Committed".to_owned());
    assert_eq!(first(false, false), live);
    assert_eq!(first(true, false), other);
    assert_eq!(first(true, true), live);
}

/// KNOWN DEFECT. The order inside a category is that of the ids, and work
/// that is void goes back to its place. With a budget of one, a request that
/// is void each time keeps every larger id waiting.
#[test]
fn known_defect_void_work_starves_its_own_category() {
    let mut rig = Rig::new(Shape::BudgetedReads, Schedule::at(0, 0, false), false);
    rig.read(b"hello", true, "R1");
    rig.read(b"hellp", true, "R2");
    for _ in 0..16 {
        rig.void_once();
        rig.host_mut().tick_once().expect("the void pass runs");
        for (_, id, action) in rig.waiting.clone() {
            assert_eq!(rig.decision(&id, action), None, "nothing is decided");
        }
    }
    rig.settle();
    assert_eq!(rig.finish().admission.len(), 2, "one is decided per pass");
}

/// KNOWN DEFECT. Both categories always have work, and the host commits once
/// directly between two passes. The tick then moves by two from pass to pass,
/// its parity stays, and the native category never runs.
#[test]
fn known_defect_direct_commits_starve_a_category() {
    let ran = |direct: bool| {
        let mut rig = Rig::new(Shape::Budgeted, Schedule::at(0, 0, false), true);
        for round in 0..8 {
            rig.act(0, 1, format!("a{round}").as_bytes(), &format!("A{round}"));
            rig.mix(0, 0, &format!("N{round}"));
            rig.host_mut().tick_once().expect("the pass runs");
            for (label, id, action) in std::mem::take(&mut rig.waiting) {
                if let Some(decision) = rig.decision(&id, action) {
                    rig.seen.decisions.insert(label, decision);
                } else {
                    rig.waiting.push((label, id, action));
                }
            }
            if direct {
                rig.commit_unsubmitted(2, format!("d{round}").as_bytes());
            }
        }
        let native = |label: &&String| label.starts_with('N');
        let decided = &rig.seen.decisions;
        (decided.len(), decided.keys().filter(native).count())
    };
    assert_eq!(ran(false), (8, 4), "the categories take turns");
    assert_eq!(ran(true), (8, 0), "every turn goes to the Actions");
}
