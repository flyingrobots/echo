// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1829: a recorded refusal keeps what the caller claimed,
//! also when the claim is wrong, and the log that holds it opens again.
//!
//! Each test writes a unit through the real Tick to a filesystem WAL, drops
//! the host, opens the WAL in a fresh one and compares the two. The oracle
//! is the live host: the fresh one must report the same outcomes and the
//! same parent. A list of cases shares one log ([`Logs`]), and the first case
//! of each unit has a log of its own as well.
//!
//! The list of refusals is complete because the lists here are walked with
//! `match`es that name every variant and have no wildcard. A new outcome,
//! obstruction kind, cause, read arm, effect arm, evaluation stage or
//! derivation kind does not compile until it has its place in this file.
//! Where no input reaches a refusal, a fault makes the evaluation report it,
//! in the live host and in recovery alike.

use super::*;
use crate::echo_operation::{
    clear_settlement_faults_for_test, inject_effect_arm_for_test, inject_fixed_cause_for_test,
    inject_outside_keys_for_test, inject_oversized_patch_for_test, inject_uncovered_read_for_test,
    EchoOperationObservationV1, FixedOperationCause as Cause, OutcomeClass, ProjectionCause,
};
use crate::{
    EchoOperationBoundedReadArmV1 as ReadArm, EchoOperationEffectArmV1 as EffectArm,
    EchoOperationEffectDerivationKindV1 as DerivationKind,
    EchoOperationEffectEvaluationStageV1 as Stage, EchoOperationInvocation,
    EchoOperationObstructionKindV1 as Kind,
};

const CREATE_COORDINATE: &str = "echo.fixture.EffectWal.CreateIfAbsent.v1";
const CHILD_WARP: WarpId = WarpId([0x81; 32]);
const INNER: NodeId = NodeId([0x82; 32]);
const NOWHERE: NodeId = NodeId([0x83; 32]);
const COMPANION: NodeId = NodeId([0x84; 32]);
const WARM: NodeId = NodeId([0x85; 32]);

const fn in_root(local_id: NodeId) -> NodeKey {
    NodeKey {
        warp_id: ROOT_WARP,
        local_id,
    }
}

/// The `index`th node of a series that starts at `first`.
fn numbered(first: NodeId, index: u32) -> NodeId {
    let mut bytes = first.0;
    bytes[28..].copy_from_slice(&index.to_le_bytes());
    NodeId(bytes)
}

const fn inner() -> NodeKey {
    NodeKey {
        warp_id: CHILD_WARP,
        local_id: INNER,
    }
}

/// Builds a request against the rig's current parent.
type Request = fn(&Rig) -> Vec<u8>;

/// Makes settlement refuse one effect.
type SettlementFault = fn(Hash);

fn atom(ty: TypeId, bytes: &'static [u8]) -> crate::AttachmentValue {
    crate::AttachmentValue::Atom(crate::AtomPayload::new(
        ty,
        bytes::Bytes::from_static(bytes),
    ))
}

/// [`mixed_state`] with `SOURCE` holding `attachment`.
fn source_holding(attachment: Option<crate::AttachmentValue>) -> WorldlineState {
    let mut store = mixed_state().store(&ROOT_WARP).expect("root store").clone();
    store.set_node_attachment(SOURCE, attachment);
    WorldlineState::from_root_store(store, ROOT).expect("root state")
}

fn source_of_another_type() -> WorldlineState {
    source_holding(Some(atom(crate::make_type_id("another"), b"hello")))
}

/// [`mixed_state`] with a child warp whose parent portal is `SOURCE`'s
/// attachment. With `portal_holds` unset that attachment does not descend.
fn with_child(portal_holds: bool) -> WorldlineState {
    let root = source_holding(portal_holds.then_some(crate::AttachmentValue::Descend(CHILD_WARP)));
    let mut warps = root.warp_state().clone();
    let mut child = GraphStore::new(CHILD_WARP);
    child.insert_node(INNER, NodeRecord { ty: NODE_TYPE });
    child.set_node_attachment(INNER, Some(atom(document(), b"hello")));
    warps.upsert_instance(
        crate::WarpInstance {
            warp_id: CHILD_WARP,
            root_node: INNER,
            parent: Some(crate::AttachmentKey::node_alpha(in_root(SOURCE))),
        },
        child,
    );
    WorldlineState::new(warps, in_root(ROOT)).expect("a state with a child warp")
}

fn descending() -> WorldlineState {
    with_child(true)
}

fn severed() -> WorldlineState {
    with_child(false)
}

/// A host with the link, the bounded read and both fixed operations, under
/// one Action policy.
struct Rig {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    link: InstalledEchoOperation,
    write: InstalledEchoOperation,
    create: InstalledEchoOperation,
    /// Whether the state has a child warp to write in.
    descends: bool,
    /// How many commits [`Rig::warm`] made, and how many peers
    /// [`Rig::companion`] built.
    warmed: u32,
    companions: u32,
}

impl Rig {
    fn new(dir: &std::path::Path, state: WorldlineState) -> Self {
        let descends = matches!(
            state
                .store(&ROOT_WARP)
                .and_then(|store| store.node_attachment(&SOURCE)),
            Some(crate::AttachmentValue::Descend(_))
        );
        let (mut host, head, link) = read_host_on(dir, state);
        let open = EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX);
        let write = install_fixed(&mut host, read_authority(), open);
        let create = install_anchored(
            &mut host,
            CREATE_COORDINATE,
            crate::echo_operation_create_if_absent_target_profile_identity_v1(),
            crate::EchoOperationProgram::anchored_node_attachment_create_if_absent(
                NODE_TYPE,
                document(),
                1_024,
            ),
            read_authority(),
            open,
        );
        Self {
            host,
            head,
            link,
            write,
            create,
            descends,
            warmed: 0,
            companions: 0,
        }
    }

    /// The peer that commits beside a subject, on a node no subject touches.
    /// The effect claims a write of the whole root warp, so its peer writes
    /// in the child warp, over what the peer before it wrote.
    fn companion(&mut self) -> Vec<u8> {
        let index = self.companions;
        self.companions += 1;
        if self.descends {
            let held = match index.checked_sub(1) {
                None => "hello".to_owned(),
                Some(last) => format!("beside {last}"),
            };
            let next = format!("beside {index}");
            let claim = claims(inner(), held.as_bytes());
            encoded(&self.write(inner(), claim, held.as_bytes(), next.as_bytes()))
        } else {
            self.create_fresh(in_root(numbered(COMPANION, index)))
        }
    }

    fn create_fresh(&self, node: NodeKey) -> Vec<u8> {
        self.create(
            node,
            crate::echo_operation_anchored_node_absent_application_basis_v1(node),
        )
    }

    /// Commits a Tick of its own, so that the parent has a commit before it
    /// and no request made before it is made again.
    fn warm(&mut self) {
        let bytes = self.create_fresh(in_root(numbered(WARM, self.warmed)));
        self.warmed += 1;
        self.commit(bytes);
    }

    fn parent(&self, claim: EchoOperationApplicationBasisV1) -> EchoOperationEvaluationBasisV1 {
        self.host
            .echo_operation_evaluation_basis_v1(self.head, claim)
            .expect("the parent's basis")
    }

    fn grant(&self) -> Hash {
        read_grant(self.head).identity()
    }

    /// A compare-and-set on the current parent.
    fn write_under(
        &self,
        node: NodeKey,
        claim: EchoOperationApplicationBasisV1,
        expected: &[u8],
        replacement: &[u8],
        budget: EchoOperationBudgetV1,
    ) -> EchoOperationInvocation {
        EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.write.package_id(),
            self.write.operation_coordinate(),
            self.parent(claim),
            self.grant(),
            budget,
            node,
            crate::echo_operation_atom_value_digest_v1(document(), expected),
            replacement.to_vec(),
        )
    }

    fn write(
        &self,
        node: NodeKey,
        claim: EchoOperationApplicationBasisV1,
        expected: &[u8],
        replacement: &[u8],
    ) -> EchoOperationInvocation {
        self.write_under(node, claim, expected, replacement, roomy())
    }

    /// The write every fault is injected into: it holds at its parent.
    fn honest_write(&self) -> Vec<u8> {
        encoded(&self.write(doc(), holds(doc()), b"hello", b"world"))
    }

    fn create(&self, node: NodeKey, claim: EchoOperationApplicationBasisV1) -> Vec<u8> {
        encoded(
            &EchoOperationInvocation::anchored_node_attachment_create_if_absent(
                self.create.package_id(),
                self.create.operation_coordinate(),
                self.parent(claim),
                self.grant(),
                roomy(),
                node,
                b"created".to_vec(),
            ),
        )
    }

    fn effect(&self) -> Vec<u8> {
        naming(
            &invocation_with_steps(&self.host, self.head, &self.link, 16_384),
            self.grant(),
        )
    }

    fn outcome(&self, id: &Hash) -> EchoOperationActionOutcomeV1 {
        self.host
            .echo_operation_action_outcome_v1(id)
            .cloned()
            .expect("the Action is decided")
    }

    fn commit(&mut self, bytes: Vec<u8>) {
        let id = durable(&mut self.host, self.head, bytes);
        self.host.tick_once().expect("the Tick runs");
        assert!(
            matches!(
                self.outcome(&id),
                EchoOperationActionOutcomeV1::Committed(_)
            ),
            "{:?}",
            self.outcome(&id)
        );
    }
}

fn roomy() -> EchoOperationBudgetV1 {
    EchoOperationBudgetV1::new(64, 65_536, 65_536)
}

fn encoded(invocation: &EchoOperationInvocation) -> Vec<u8> {
    invocation
        .to_canonical_bytes()
        .expect("the invocation encodes")
}

/// The claim that `node` holds `bytes`.
fn claims(node: NodeKey, bytes: &[u8]) -> EchoOperationApplicationBasisV1 {
    crate::echo_operation_anchored_node_application_basis_v1(node, document(), bytes)
}

fn holds(node: NodeKey) -> EchoOperationApplicationBasisV1 {
    claims(node, b"hello")
}

fn invented(node: NodeKey) -> EchoOperationApplicationBasisV1 {
    claims(node, b"never held")
}

/// `bytes` naming `basis`'s coordinates; its application basis stays.
fn rebased(bytes: &[u8], basis: EchoOperationEvaluationBasisV1) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(bytes).expect("canonical");
    let fields = field(&mut value, "evaluation_basis");
    *field(fields, "worldline_id") = id(basis.writer_head().worldline_id.as_bytes());
    *field(fields, "head_id") = id(basis.writer_head().head_id.as_bytes());
    *field(fields, "worldline_tick") = Value::Integer(basis.worldline_tick().as_u64().into());
    *field(fields, "commit_global_tick") = basis
        .commit_global_tick()
        .map_or(Value::Null, |tick| Value::Integer(tick.as_u64().into()));
    *field(fields, "commit_id") = id(basis.commit_id());
    *field(fields, "state_root") = id(basis.state_root());
    encode_canonical_cbor_v1(&value).expect("the invocation re-encodes")
}

/// Every way a claimed basis can differ from `parent` in one coordinate:
/// what no history holds, and what history holds somewhere else.
fn forged_bases(
    parent: EchoOperationEvaluationBasisV1,
) -> Vec<(&'static str, EchoOperationEvaluationBasisV1)> {
    let head = parent.writer_head();
    let with = |head, tick, global, root, commit| {
        EchoOperationEvaluationBasisV1::new(
            head,
            crate::WorldlineTick::from_raw(tick),
            global,
            root,
            commit,
            parent.application_basis(),
        )
    };
    let (tick, global, root, commit) = (
        parent.worldline_tick().as_u64(),
        parent.commit_global_tick(),
        parent.state_root(),
        parent.commit_id(),
    );
    assert!(
        tick > 0,
        "the parent is a commit, so an earlier tick exists"
    );
    let other_worldline = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x5b; 32]),
        ..head
    };
    let other_head = WriterHeadKey {
        head_id: make_head_id("no-such-head"),
        ..head
    };
    vec![
        (
            "worldline",
            with(other_worldline, tick, global, root, commit),
        ),
        ("head", with(other_head, tick, global, root, commit)),
        ("later tick", with(head, tick + 9, global, root, commit)),
        ("earlier tick", with(head, tick - 1, global, root, commit)),
        ("no global tick", with(head, tick, None, root, commit)),
        (
            "global tick",
            with(
                head,
                tick,
                Some(crate::GlobalTick::from_raw(1_000)),
                root,
                commit,
            ),
        ),
        ("state root", with(head, tick, global, [0x5a; 32], commit)),
        ("commit", with(head, tick, global, root, [0x5c; 32])),
    ]
}

/// The names of [`forged_bases`], in its order.
const FORGED: [&str; 8] = [
    "worldline",
    "head",
    "later tick",
    "earlier tick",
    "no global tick",
    "global tick",
    "state root",
    "commit",
];

/// The basis of [`forged_bases`] called `name`, on the rig's parent.
fn forged_basis(rig: &Rig, name: &str) -> EchoOperationEvaluationBasisV1 {
    let bases = forged_bases(rig.parent(holds(doc())));
    assert!(
        bases.iter().map(|(name, _)| *name).eq(FORGED),
        "the list of names is complete"
    );
    bases
        .into_iter()
        .find_map(|(candidate, basis)| (candidate == name).then_some(basis))
        .expect("a forged basis")
}

/// Where a refusal is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    /// The unit holds nothing else.
    Alone,
    /// A creation of an unrelated node commits in the same Tick.
    BesideACommit,
    /// A failing bounded read keeps the unit from committing, so an attempt
    /// record holds the refusal.
    Attempt,
}

const UNITS: [Unit; 3] = [Unit::Alone, Unit::BesideACommit, Unit::Attempt];

/// What a host reports: each submission's outcome, how many attempts there
/// were, and the parent, whose tick is the number of commits.
#[derive(Debug, PartialEq)]
struct Report {
    outcomes: Vec<Option<EchoOperationActionOutcomeV1>>,
    attempts: u64,
    parent: EchoOperationEvaluationBasisV1,
}

fn report(host: &TrustedRuntimeHost, head: WriterHeadKey, ids: &[Hash]) -> Report {
    Report {
        outcomes: ids
            .iter()
            .map(|id| host.echo_operation_action_outcome_v1(id).cloned())
            .collect(),
        attempts: host.next_action_attempt_sequence,
        parent: host
            .echo_operation_evaluation_basis_v1(head, holds(doc()))
            .expect("the parent's basis"),
    }
}

/// Submits `subject` and what `unit` puts beside it, and returns every
/// submission, the subject first.
fn submit(rig: &mut Rig, unit: Unit, subject: Vec<u8>) -> Vec<Hash> {
    let head = rig.head;
    let mut ids = vec![durable(&mut rig.host, head, subject)];
    let companion = match unit {
        Unit::Alone => None,
        Unit::BesideACommit => Some(rig.companion()),
        Unit::Attempt => Some(read_expecting(&rig.host, head, b"not this either")),
    };
    ids.extend(companion.map(|bytes| durable(&mut rig.host, head, bytes)));
    ids
}

/// Decides `subject` in `unit` on `rig` and returns every submission of it,
/// the subject first.
fn decide(rig: &mut Rig, unit: Unit, subject: Vec<u8>) -> Vec<Hash> {
    let ids = submit(rig, unit, subject);
    // The attempts and the Ticks so far, as the host counts them. The host
    // that opens the log has to find the same number of each ([`Report`]).
    let recorded = |rig: &Rig| {
        (
            rig.host.next_action_attempt_sequence,
            rig.parent(holds(doc())).worldline_tick().as_u64(),
        )
    };
    let before = recorded(rig);
    rig.host.tick_once().expect("the Tick runs");
    let after = recorded(rig);
    match unit {
        // A violated effect aborts its unit, and the companion stays pending.
        Unit::BesideACommit
            if matches!(
                rig.outcome(&ids[0]),
                EchoOperationActionOutcomeV1::Effect(result)
                    if matches!(result.arm(), EffectArm::Violated(_))
            ) =>
        {
            assert_eq!(after, (before.0 + 1, before.1), "one attempt is recorded");
        }
        Unit::BesideACommit => {
            assert!(
                matches!(
                    rig.outcome(&ids[1]),
                    EchoOperationActionOutcomeV1::Committed(_)
                ),
                "the companion commits"
            );
            assert_eq!(after, (before.0, before.1 + 1), "one Tick is recorded");
        }
        Unit::Attempt => assert_eq!(after, (before.0 + 1, before.1), "one attempt is recorded"),
        Unit::Alone => assert_eq!(after.0 + after.1, before.0 + before.1 + 1, "one record"),
    }
    ids
}

fn reopen(
    dir: &std::path::Path,
    state: WorldlineState,
) -> Result<(TrustedRuntimeHost, WriterHeadKey), String> {
    try_bare_host_on(Some(TrustedRuntimeWalConfig::filesystem(dir)), state)
        .map_err(|error| format!("{error:?}"))
}

/// Runs `subject` in `unit`, and returns its live outcome with what a fresh
/// host says of the same log: that it agrees, or why it does not.
fn differential(
    state: fn() -> WorldlineState,
    unit: Unit,
    subject: impl FnOnce(&mut Rig) -> Vec<u8>,
) -> (EchoOperationActionOutcomeV1, Result<(), String>) {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), state());
    let subject = subject(&mut rig);
    let ids = decide(&mut rig, unit, subject);
    let outcome = rig.outcome(&ids[0]);
    let live = report(&rig.host, rig.head, &ids);
    drop(rig);
    let agreed = reopened_as(dir.path(), state(), &live, &ids);
    (outcome, agreed)
}

/// Opens the log in `dir` in a fresh host, which has to report `live`.
fn reopened_as(
    dir: &std::path::Path,
    state: WorldlineState,
    live: &Report,
    ids: &[Hash],
) -> Result<(), String> {
    let (fresh, head) = reopen(dir, state)?;
    let recovered = report(&fresh, head, ids);
    if recovered == *live {
        Ok(())
    } else {
        Err(format!("live {live:?}, recovered {recovered:?}"))
    }
}

/// Failures of one differential test, all reported together.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    fn note(&mut self, name: impl std::fmt::Debug, agreed: Result<(), String>) {
        if let Err(error) = agreed {
            self.0.push(format!("{name:?}: {error}"));
        }
    }

    fn none(self) {
        assert!(
            self.0.is_empty(),
            "{} logs do not open as they were written:\n{}",
            self.0.len(),
            self.0.join("\n")
        );
    }
}

/// Prepares the rig for a case and builds its request.
type Preparation = Box<dyn Fn(&mut Rig) -> Vec<u8>>;

/// One case of a list: what it is called and how its request is made.
struct Case {
    name: String,
    unit: Unit,
    subject: Preparation,
    ids: Vec<Hash>,
}

/// A log that the cases of a list share, one after another.
struct SharedLog {
    state: fn() -> WorldlineState,
    dir: super::super::wal_recovery::WalDir,
    rig: Rig,
    cases: Vec<Case>,
}

/// The cases of one list. Those on the same state share a log, which is
/// opened once with all of them in it. The first case of each unit also has
/// a log of its own. If a shared log does not open as it was written, every
/// case of it gets its own, so that the failure names the case.
#[derive(Default)]
struct Logs {
    shared: Vec<SharedLog>,
    on_their_own: Vec<Unit>,
    failures: Failures,
}

impl Logs {
    /// Decides `subject` in `unit`, and returns its live outcome.
    fn decide(
        &mut self,
        name: impl std::fmt::Debug,
        state: fn() -> WorldlineState,
        unit: Unit,
        subject: impl Fn(&mut Rig) -> Vec<u8> + 'static,
    ) -> EchoOperationActionOutcomeV1 {
        if !self.on_their_own.contains(&unit) {
            self.on_their_own.push(unit);
            let (_, agreed) = differential(state, unit, &subject);
            self.failures.note((&name, unit), agreed);
        }
        let index = self
            .shared
            .iter()
            .position(|log| std::ptr::fn_addr_eq(log.state, state));
        let index = index.unwrap_or_else(|| {
            let dir = wal_dir();
            let rig = Rig::new(dir.path(), state());
            self.shared.push(SharedLog {
                state,
                dir,
                rig,
                cases: Vec::new(),
            });
            self.shared.len() - 1
        });
        let SharedLog { rig, cases, .. } = &mut self.shared[index];
        rig.warm();
        let bytes = subject(rig);
        let ids = decide(rig, unit, bytes);
        // A peer that an abort left pending is decided before the next case.
        let undecided = |rig: &Rig| {
            ids.iter()
                .any(|id| rig.host.echo_operation_action_outcome_v1(id).is_none())
        };
        if undecided(rig) {
            rig.host.tick_once().expect("the Tick runs");
            assert!(!undecided(rig), "a pending peer is decided");
        }
        let outcome = rig.outcome(&ids[0]);
        cases.push(Case {
            name: format!("{name:?}"),
            unit,
            subject: Box::new(subject),
            ids,
        });
        outcome
    }

    /// Opens every shared log and reports all failures together.
    fn agree(self) {
        let Self {
            shared,
            mut failures,
            ..
        } = self;
        assert!(!shared.is_empty(), "a list has cases");
        for log in shared {
            let SharedLog {
                state,
                dir,
                rig,
                cases,
            } = log;
            let ids = cases
                .iter()
                .flat_map(|case| case.ids.iter().copied())
                .collect::<Vec<_>>();
            let live = report(&rig.host, rig.head, &ids);
            drop(rig);
            let agreed = reopened_as(dir.path(), state(), &live, &ids);
            if agreed.is_err() {
                for case in cases {
                    let (_, agreed) = differential(state, case.unit, case.subject);
                    failures.note((case.name, case.unit), agreed);
                }
            }
            failures.note("the shared log", agreed);
        }
        failures.none();
    }
}

fn obstruction(outcome: &EchoOperationActionOutcomeV1) -> &crate::EchoOperationObstructionV1 {
    match outcome {
        EchoOperationActionOutcomeV1::Obstructed(obstruction) => obstruction,
        other => panic!("an obstruction, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// The lists
// ---------------------------------------------------------------------------

/// Walks a list whose order `next` gives, from `first`.
fn walk<T: Copy>(first: T, next: impl Fn(T) -> Option<T>) -> Vec<T> {
    std::iter::successors(Some(first), |item| next(*item)).collect()
}

/// Every cause a fixed operation's evaluation can stop with.
fn fixed_causes() -> Vec<Cause> {
    use ProjectionCause as P;
    walk(Cause::ProgramInvocationKindMismatch, |cause| {
        Some(match cause {
            Cause::ProgramInvocationKindMismatch => Cause::MissingAnchor,
            Cause::MissingAnchor => Cause::ReplacementTooLarge,
            Cause::ReplacementTooLarge => Cause::ObservationChanged,
            Cause::ObservationChanged => Cause::ObservationUnavailable,
            Cause::ObservationUnavailable => Cause::BudgetExhausted,
            Cause::BudgetExhausted => Cause::InvocationWarpMissing,
            Cause::InvocationWarpMissing => Cause::ObservedWarpMissing,
            Cause::ObservedWarpMissing => Cause::AncestorWarpMissing,
            Cause::AncestorWarpMissing => Cause::MalformedDescent,
            Cause::MalformedDescent => Cause::FootprintMismatch,
            Cause::FootprintMismatch => Cause::NodeMissing,
            Cause::NodeMissing => Cause::NodeTypeMismatch,
            Cause::NodeTypeMismatch => Cause::AttachmentMissing,
            Cause::AttachmentMissing => Cause::AttachmentNotAtom,
            Cause::AttachmentNotAtom => Cause::AttachmentTypeMismatch,
            Cause::AttachmentTypeMismatch => Cause::PreconditionMismatch,
            Cause::PreconditionMismatch => Cause::Projection(P::InputNotCanonical),
            Cause::Projection(P::InputNotCanonical) => Cause::Projection(P::BoundUnrepresentable),
            Cause::Projection(P::BoundUnrepresentable) => Cause::Projection(P::OutputRefused),
            Cause::Projection(P::OutputRefused) => Cause::Projection(P::ExpressionFailed),
            Cause::Projection(P::ExpressionFailed) => Cause::Projection(P::ResultNotCanonical),
            Cause::Projection(P::ResultNotCanonical) => Cause::Projection(P::LengthUnrepresentable),
            Cause::Projection(P::LengthUnrepresentable) => Cause::Projection(P::ResultExceedsBound),
            Cause::Projection(P::ResultExceedsBound) => Cause::Projection(P::ResultInvalid),
            Cause::Projection(P::ResultInvalid) => return None,
        })
    })
}

/// How each obstruction kind comes about.
#[derive(Debug, PartialEq, Eq)]
enum From {
    /// A cause of [`fixed_causes`].
    ACause,
    /// The basis rule, before evaluation.
    TheBasis,
    /// The evaluation belongs to another host.
    TheOwner,
}

const fn origin_of(kind: Kind) -> From {
    match kind {
        Kind::BasisChanged => From::TheBasis,
        // Every admission of a Tick is made by the host that runs it, so
        // only a fault gives this one.
        Kind::EvaluationAuthorityMismatch => From::TheOwner,
        // `OperationUnavailable` also stands for a package that left after
        // admission, and `BudgetExceeded` for a Tick too large to compose.
        // No package can leave (`remove_echo_operation_package_for_test` is
        // the only removal), and 64 candidates that write at most two slots
        // each cannot pass the limits of 128 operations and 2,016
        // comparisons.
        Kind::OperationUnavailable
        | Kind::BudgetExceeded
        | Kind::NodeMissing
        | Kind::NodeTypeMismatch
        | Kind::AttachmentMissing
        | Kind::AttachmentNotAtom
        | Kind::AttachmentTypeMismatch
        | Kind::PreconditionMismatch
        | Kind::FootprintViolation
        | Kind::ReplacementTooLarge
        | Kind::ResultProjectionInvalid
        | Kind::ObservationChanged
        | Kind::ObservationUnavailable => From::ACause,
    }
}

/// Every kind of derivation refusal.
fn derivation_kinds() -> Vec<DerivationKind> {
    walk(DerivationKind::AuthorityMismatch, |kind| {
        Some(match kind {
            DerivationKind::AuthorityMismatch => DerivationKind::OperationUnavailable,
            DerivationKind::OperationUnavailable => DerivationKind::OriginMismatch,
            DerivationKind::OriginMismatch => DerivationKind::BasisChanged,
            DerivationKind::BasisChanged => DerivationKind::BudgetExceeded,
            DerivationKind::BudgetExceeded => DerivationKind::UnreachableWarp,
            DerivationKind::UnreachableWarp => DerivationKind::DuplicateEffectTarget,
            DerivationKind::DuplicateEffectTarget => DerivationKind::SchemaViolation,
            DerivationKind::SchemaViolation => DerivationKind::IdentityLawViolation,
            DerivationKind::IdentityLawViolation => DerivationKind::FootprintLawViolation,
            DerivationKind::FootprintLawViolation => DerivationKind::NodeMissing,
            DerivationKind::NodeMissing => DerivationKind::PreconditionMismatch,
            DerivationKind::PreconditionMismatch => DerivationKind::ContentIdentityConflict,
            DerivationKind::ContentIdentityConflict => DerivationKind::DanglingReference,
            DerivationKind::DanglingReference => DerivationKind::FootprintMismatch,
            DerivationKind::FootprintMismatch => return None,
        })
    })
}

/// Every stage an effect's evaluation can refuse at.
fn stages() -> Vec<Stage> {
    walk(Stage::Setup, |stage| match stage {
        Stage::Setup => Some(Stage::Evaluation),
        Stage::Evaluation => Some(Stage::Completion),
        Stage::Completion => None,
    })
}

/// Every refusal arm the effect pass itself can give: one per evaluation
/// stage and one per derivation kind.
fn effect_pass_arms() -> Vec<EffectArm> {
    let evaluation = stages().into_iter().map(|stage| {
        EffectArm::EvaluationRefused(crate::EchoOperationEffectEvaluationRefusalV1 {
            stage,
            detail: "injected".to_owned(),
            observation: (stage == Stage::Evaluation).then_some(
                crate::EchoOperationEffectFailedObservationV1 {
                    reads_digest: [0x31; 32],
                    staged_digest: [0x32; 32],
                    staged_count: 1,
                },
            ),
        })
    });
    let derivation = derivation_kinds().into_iter().map(|kind| {
        let refusal = crate::EchoOperationEffectDerivationRefusalV1 {
            kind,
            detail: "injected".to_owned(),
        };
        if refusal.is_violation() {
            EffectArm::Violated(refusal)
        } else {
            EffectArm::DerivationRefused(refusal)
        }
    });
    evaluation.chain(derivation).collect()
}

/// The test that drives each outcome a Tick can record. This function is the
/// completeness check: it names every variant.
const fn driven_by(outcome: &EchoOperationActionOutcomeV1) -> &'static str {
    match outcome {
        EchoOperationActionOutcomeV1::Committed(_) => "not a refusal",
        EchoOperationActionOutcomeV1::Obstructed(_) => "fixed causes, bases and the owner",
        EchoOperationActionOutcomeV1::RejectedFootprintConflict(_) => "conflict",
        // In an attempt only: a unit that holds a violation does not commit.
        EchoOperationActionOutcomeV1::Violated(_) => "invariant causes in an attempt",
        EchoOperationActionOutcomeV1::BoundedRead(result) => match result.arm() {
            ReadArm::RefusedStale { .. } => "stale read",
            ReadArm::Failed { .. } => "failed read",
            ReadArm::RefusedOutsideKeys { .. } => "uncovered read",
            ReadArm::ReadOutsideAperture { .. } => "read outside the aperture",
        },
        EchoOperationActionOutcomeV1::Effect(result) => match result.arm() {
            EffectArm::Committed { .. } => "not a refusal",
            EffectArm::RefusedOutsideKeys { .. } => "effect outside its keys",
            EffectArm::BudgetExceeded { .. } => "effect over the Tick's limit",
            EffectArm::EvaluationRefused(_)
            | EffectArm::DerivationRefused(_)
            | EffectArm::Violated(_) => "effect pass",
            EffectArm::RefusedStale { .. } => "stale effect",
            // Needs a package that left after admission. None can, and the
            // log shows that none did, so recovery refuses the record
            // (`a_refusal_rewritten_to_package_changed_is_refused`).
            EffectArm::PackageChanged => "unreachable",
        },
    }
}

// ---------------------------------------------------------------------------
// Fixed operations
// ---------------------------------------------------------------------------

/// An input that reaches a cause through the production evaluator.
struct Natural {
    cause: Cause,
    state: fn() -> WorldlineState,
    node: NodeKey,
    write: fn(&Rig, NodeKey, EchoOperationApplicationBasisV1) -> EchoOperationInvocation,
}

fn world(
    rig: &Rig,
    node: NodeKey,
    claim: EchoOperationApplicationBasisV1,
) -> EchoOperationInvocation {
    rig.write(node, claim, b"hello", b"world")
}

/// `world` carrying an observation of `observed` as `state` holds it.
fn observing(
    rig: &Rig,
    node: NodeKey,
    claim: EchoOperationApplicationBasisV1,
    state: &WorldlineState,
    observed: NodeKey,
) -> EchoOperationInvocation {
    let parent = rig.parent(claim);
    let seen = EchoOperationEvaluationBasisV1::new(
        parent.writer_head(),
        parent.worldline_tick(),
        parent.commit_global_tick(),
        state.state_root(),
        parent.commit_id(),
        claim,
    );
    let observation =
        EchoOperationObservationV1::capture(state, seen, &[observed]).expect("it is observed");
    world(rig, node, claim).with_observation(observation)
}

fn natural_causes() -> Vec<Natural> {
    let case = |cause, state, node, write| Natural {
        cause,
        state,
        node,
        write,
    };
    vec![
        case(
            Cause::ReplacementTooLarge,
            mixed_state,
            doc(),
            |rig, node, claim| rig.write(node, claim, b"hello", &[7; 1_025]),
        ),
        case(
            Cause::ObservationChanged,
            mixed_state,
            doc(),
            |rig, node, claim| {
                observing(rig, node, claim, &source_of_another_type(), in_root(SOURCE))
            },
        ),
        case(
            Cause::ObservationUnavailable,
            descending,
            doc(),
            |rig, node, claim| observing(rig, node, claim, &mixed_state(), in_root(SOURCE)),
        ),
        case(
            Cause::BudgetExhausted,
            mixed_state,
            doc(),
            |rig, node, claim| {
                rig.write_under(
                    node,
                    claim,
                    b"hello",
                    b"world",
                    EchoOperationBudgetV1::new(4, 4_096, 36),
                )
            },
        ),
        case(Cause::InvocationWarpMissing, mixed_state, inner(), world),
        case(
            Cause::ObservedWarpMissing,
            mixed_state,
            doc(),
            |rig, node, claim| observing(rig, node, claim, &descending(), inner()),
        ),
        case(Cause::MalformedDescent, severed, inner(), world),
        case(Cause::NodeMissing, mixed_state, in_root(NOWHERE), world),
        case(Cause::NodeTypeMismatch, mixed_state, in_root(ROOT), world),
        case(
            Cause::AttachmentMissing,
            mixed_state,
            in_root(SOURCE),
            world,
        ),
        case(Cause::AttachmentNotAtom, descending, in_root(SOURCE), world),
        case(
            Cause::AttachmentTypeMismatch,
            source_of_another_type,
            in_root(SOURCE),
            world,
        ),
        case(
            Cause::PreconditionMismatch,
            mixed_state,
            doc(),
            |rig, node, claim| rig.write(node, claim, b"not stored", b"world"),
        ),
    ]
}

/// Checks that `outcome` records `cause` as the writer does in `unit`: as an
/// obstruction, or as a violation in the attempt that it aborts.
fn records_cause(outcome: &EchoOperationActionOutcomeV1, cause: Cause, unit: Unit) {
    if unit == Unit::Attempt && cause.class() == OutcomeClass::Invariant {
        assert!(
            matches!(outcome, EchoOperationActionOutcomeV1::Violated(_)),
            "{cause:?}: {outcome:?}"
        );
    } else {
        assert_eq!(obstruction(outcome).kind(), cause.kind(), "{cause:?}");
    }
}

/// The issue's first case and its siblings: a write that is refused opens
/// again, whether the value it claims is what a node holds or was never held.
#[test]
fn a_refused_write_reopens_whatever_value_it_claims() {
    let mut logs = Logs::default();
    for natural in natural_causes() {
        let Natural {
            cause,
            state,
            node,
            write,
        } = natural;
        for (claim, value) in [("held", holds(node)), ("invented", invented(node))] {
            for unit in UNITS {
                let outcome = logs.decide((cause, claim), state, unit, move |rig| {
                    encoded(&write(rig, node, value))
                });
                records_cause(&outcome, cause, unit);
            }
        }
    }
    logs.agree();
}

/// A creation is refused because its node exists. It claims that the node is
/// absent, as a caller that lost a race does, or something else again.
#[test]
fn a_refused_creation_reopens_whatever_occupancy_it_claims() {
    use crate::EchoOperationAnchoredNodeOccupancyV1 as Occupancy;
    let mut logs = Logs::default();
    for occupancy in [
        Occupancy::Absent,
        Occupancy::NodeOnly,
        Occupancy::AttachmentOnly,
        Occupancy::NodeAndAttachment,
    ] {
        for unit in UNITS {
            let outcome = logs.decide(occupancy, mixed_state, unit, move |rig| {
                rig.create(
                    doc(),
                    crate::echo_operation_anchored_node_creation_application_basis_v1(
                        doc(),
                        occupancy,
                    ),
                )
            });
            records_cause(&outcome, Cause::PreconditionMismatch, unit);
        }
    }
    logs.agree();
}

/// Every cause, reached or not: the live host records it and a fresh one
/// recovers it. `AncestorWarpMissing`, `FootprintMismatch`, the two causes
/// admission rules out and the projection's causes have no input here.
#[test]
fn every_fixed_cause_reopens_as_it_was_decided() {
    let mut logs = Logs::default();
    let mut kinds = BTreeSet::new();
    for cause in fixed_causes() {
        for unit in UNITS {
            let outcome = logs.decide(cause, mixed_state, unit, move |rig| {
                let bytes = encoded(&world(rig, doc(), invented(doc())));
                inject_fixed_cause_for_test(invocation_id(&bytes), Some(cause));
                bytes
            });
            records_cause(&outcome, cause, unit);
        }
        assert_eq!(origin_of(cause.kind()), From::ACause);
        kinds.insert(format!("{:?}", cause.kind()));
    }
    assert_eq!(kinds.len(), 13, "every kind but the basis and the owner");
    logs.agree();
}

/// The one obstruction kind that comes from neither a cause nor the basis.
#[test]
fn a_foreign_evaluation_reopens_as_it_was_decided() {
    let mut logs = Logs::default();
    for unit in UNITS {
        let outcome = logs.decide("foreign", mixed_state, unit, |rig| {
            let bytes = rig.honest_write();
            inject_fixed_invariant_for_test(invocation_id(&bytes));
            bytes
        });
        if unit == Unit::Attempt {
            assert!(matches!(outcome, EchoOperationActionOutcomeV1::Violated(_)));
        } else {
            let kind = obstruction(&outcome).kind();
            assert_eq!(kind, Kind::EvaluationAuthorityMismatch);
            assert_eq!(origin_of(kind), From::TheOwner);
        }
    }
    logs.agree();
}

/// A write that is refused for its basis reopens, whatever basis it names.
#[test]
fn a_write_on_a_basis_that_never_was_reopens() {
    let mut logs = Logs::default();
    for forged in FORGED {
        for unit in UNITS {
            let outcome = logs.decide(forged, mixed_state, unit, move |rig| {
                rig.warm();
                let bytes = rig.honest_write();
                rebased(&bytes, forged_basis(rig, forged))
            });
            let kind = obstruction(&outcome).kind();
            assert_eq!(kind, Kind::BasisChanged, "{forged}");
            assert_eq!(origin_of(kind), From::TheBasis);
        }
    }
    logs.agree();
}

/// A write built before another changed its node, and one that names a true
/// origin and a value the origin never held.
#[test]
fn a_write_on_an_earlier_basis_reopens() {
    let mut logs = Logs::default();
    for unit in UNITS {
        // These change the node that every case writes to, so each has a log
        // of its own.
        for value in [holds(doc()), invented(doc())] {
            let (outcome, agreed) = differential(mixed_state, unit, |rig| {
                let late = encoded(&rig.write(doc(), value, b"hello", b"late"));
                let first = rig.honest_write();
                rig.commit(first);
                late
            });
            assert_eq!(obstruction(&outcome).kind(), Kind::BasisChanged);
            logs.failures.note(("overtaken", unit), agreed);
        }
        let outcome = logs.decide("invented at a true origin", mixed_state, unit, |rig| {
            let late = encoded(&rig.write(doc(), invented(doc()), b"hello", b"late"));
            rig.warm();
            late
        });
        assert_eq!(obstruction(&outcome).kind(), Kind::BasisChanged);
        // Nothing touched the node since, so the earlier basis still holds
        // (#837) and the write is refused for its expected value.
        let outcome = logs.decide("scoped", mixed_state, unit, |rig| {
            let late = encoded(&rig.write(doc(), holds(doc()), b"not stored", b"late"));
            rig.warm();
            late
        });
        assert_eq!(obstruction(&outcome).kind(), Kind::PreconditionMismatch);
    }
    logs.agree();
}

/// The loser of a conflict claims a value its node never held.
#[test]
fn a_conflict_reopens_whatever_value_the_loser_claims() {
    let mut failures = Failures::default();
    for value in [holds(doc()), invented(doc())] {
        let dir = wal_dir();
        let mut rig = Rig::new(dir.path(), mixed_state());
        let head = rig.head;
        let winner = rig.honest_write();
        let loser = (0_u8..=255)
            .map(|byte| encoded(&rig.write(doc(), value, b"hello", &[b'w', byte])))
            .find(|bytes| ingress(head, bytes) > ingress(head, &winner))
            .expect("some replacement sorts after the winner");
        let ids = [loser, winner].map(|bytes| durable(&mut rig.host, head, bytes));
        rig.host.tick_once().expect("the Tick runs");
        let outcome = rig.outcome(&ids[0]);
        assert_eq!(driven_by(&outcome), "conflict", "{outcome:?}");
        let live = report(&rig.host, head, &ids);
        drop(rig);
        let agreed = reopen(dir.path(), mixed_state()).and_then(|(fresh, head)| {
            (report(&fresh, head, &ids) == live)
                .then_some(())
                .ok_or_else(|| "the outcomes differ".to_owned())
        });
        failures.note(value, agreed);
    }
    failures.none();
}

// ---------------------------------------------------------------------------
// Bounded reads and effects
// ---------------------------------------------------------------------------

/// The three arms of a bounded read that its evaluation decides. Alone, a
/// refused read makes no commit, so that unit records an attempt.
#[test]
fn every_evaluated_read_refusal_reopens_as_it_was_decided() {
    let cases: [(&str, Request); 3] = [
        ("failed read", |rig| failing_read(&rig.host, rig.head)),
        ("read outside the aperture", |rig| {
            let bytes = read_expecting(&rig.host, rig.head, b"hello");
            let mut value = decode_canonical_cbor_v1(&bytes).expect("canonical");
            *field(&mut value, "read_aperture") = Value::Array(vec![map(vec![
                ("node_id", id(SOURCE.0)),
                ("warp_id", id(ROOT_WARP.0)),
            ])]);
            encode_canonical_cbor_v1(&value).expect("the read re-encodes")
        }),
        ("uncovered read", |rig| {
            let bytes = read_expecting(&rig.host, rig.head, b"hello");
            inject_uncovered_read_for_test(invocation_id(&bytes), true);
            bytes
        }),
    ];
    let mut logs = Logs::default();
    for (name, subject) in cases {
        for unit in UNITS {
            let outcome = logs.decide(name, mixed_state, unit, move |rig| subject(rig));
            assert_eq!(driven_by(&outcome), name, "{outcome:?}");
        }
    }
    logs.agree();
}

/// A read or an effect that is refused stale reopens, whatever basis it
/// names. Neither can claim an application basis of its own choice:
/// admission compares it with the input.
#[test]
fn a_read_and_an_effect_on_a_basis_that_never_was_reopen() {
    let cases: [(&str, Request); 2] = [
        ("stale read", |rig| {
            read_expecting(&rig.host, rig.head, b"hello")
        }),
        ("stale effect", Rig::effect),
    ];
    let mut logs = Logs::default();
    for (arm, subject) in cases {
        for forged in FORGED {
            for unit in UNITS {
                let outcome = logs.decide((arm, forged), descending, unit, move |rig| {
                    rig.warm();
                    rebased(&subject(rig), forged_basis(rig, forged))
                });
                assert_eq!(driven_by(&outcome), arm, "{forged}: {outcome:?}");
            }
        }
    }
    logs.agree();
}

/// The refusals of an evaluated effect that settlement decides: outside its
/// keys, and over the Tick's limit.
#[test]
fn every_settled_effect_refusal_reopens_as_it_was_decided() {
    let mut logs = Logs::default();
    let faults: [(&str, SettlementFault); 2] = [
        ("effect outside its keys", inject_outside_keys_for_test),
        (
            "effect over the Tick's limit",
            inject_oversized_patch_for_test,
        ),
    ];
    for (name, fault) in faults {
        for unit in UNITS {
            let outcome = logs.decide(name, descending, unit, move |rig| {
                let bytes = rig.effect();
                fault(invocation_id(&bytes));
                bytes
            });
            assert_eq!(driven_by(&outcome), name, "{outcome:?}");
        }
    }
    logs.agree();
}

/// The refusals of the effect pass itself: at each stage of the evaluation,
/// and for each kind of derivation refusal.
#[test]
fn every_effect_pass_refusal_reopens_as_it_was_decided() {
    let mut logs = Logs::default();
    for arm in effect_pass_arms() {
        for unit in UNITS {
            let injected = arm.clone();
            let outcome = logs.decide(&arm, descending, unit, move |rig| {
                let bytes = rig.effect();
                inject_effect_arm_for_test(invocation_id(&bytes), Some(injected.clone()));
                bytes
            });
            assert_eq!(driven_by(&outcome), "effect pass");
            assert!(
                matches!(&outcome, EchoOperationActionOutcomeV1::Effect(result) if *result.arm() == arm),
                "{arm:?}: {outcome:?}"
            );
        }
    }
    logs.agree();
}

/// A violated effect aborts its unit and leaves its peer pending. The log is
/// opened while the peer still waits: a shared log decides it first
/// ([`Logs::decide`]), so these have logs of their own.
#[test]
fn a_violated_effect_beside_a_pending_peer_reopens_as_it_was_decided() {
    let peers: [(&str, Request); 2] = [
        ("write", |rig| {
            encoded(&rig.write(inner(), holds(inner()), b"hello", b"beside"))
        }),
        ("read", |rig| read_expecting(&rig.host, rig.head, b"hello")),
    ];
    let violations = effect_pass_arms()
        .into_iter()
        .filter(|arm| matches!(arm, EffectArm::Violated(_)))
        .collect::<Vec<_>>();
    assert_eq!(violations.len(), 3, "each kind of violation");
    let mut failures = Failures::default();
    for violated in &violations {
        for (name, peer) in &peers {
            let dir = wal_dir();
            let mut rig = Rig::new(dir.path(), descending());
            let effect = rig.effect();
            inject_effect_arm_for_test(invocation_id(&effect), Some(violated.clone()));
            let peer = peer(&rig);
            let head = rig.head;
            let ids = [effect, peer].map(|bytes| durable(&mut rig.host, head, bytes));
            rig.host.tick_once().expect("the Tick runs");
            assert!(matches!(
                rig.outcome(&ids[0]),
                EchoOperationActionOutcomeV1::Effect(result) if result.arm() == violated
            ));
            let live = report(&rig.host, head, &ids);
            assert_eq!(live.outcomes[1], None, "the {name} is still pending");
            assert_eq!(live.attempts, 1, "the abort is recorded");
            drop(rig);
            failures.note(
                format!("{violated:?} beside a {name}"),
                reopened_as(dir.path(), descending(), &live, &ids),
            );
        }
    }
    failures.none();
}

// ---------------------------------------------------------------------------
// What recovery still refuses
// ---------------------------------------------------------------------------

/// A refusal that the parent does not warrant, and the fault that makes the
/// writer record it: `fault(invocation, on)`.
struct Unwarranted {
    name: String,
    subject: Request,
    fault: Box<dyn Fn(Hash, bool)>,
    attested_in_an_attempt: bool,
}

fn unwarranted_writes() -> Vec<Unwarranted> {
    let mut cases = Vec::new();
    for cause in fixed_causes() {
        cases.push(Unwarranted {
            name: format!("{cause:?}"),
            subject: Rig::honest_write,
            fault: Box::new(move |id, on| inject_fixed_cause_for_test(id, on.then_some(cause))),
            attested_in_an_attempt: cause.class() == OutcomeClass::Invariant,
        });
    }
    cases.push(Unwarranted {
        name: "a false claim on an unwarranted refusal".to_owned(),
        subject: |rig| encoded(&world(rig, doc(), invented(doc()))),
        fault: Box::new(|id, on| {
            inject_fixed_cause_for_test(id, on.then_some(Cause::PreconditionMismatch));
        }),
        attested_in_an_attempt: false,
    });
    cases
}

fn unwarranted_reads() -> Vec<Unwarranted> {
    vec![Unwarranted {
        name: "uncovered read".to_owned(),
        subject: |rig| read_expecting(&rig.host, rig.head, b"hello"),
        fault: Box::new(inject_uncovered_read_for_test),
        attested_in_an_attempt: false,
    }]
}

fn unwarranted_effects() -> Vec<Unwarranted> {
    let mut cases = Vec::new();
    for arm in effect_pass_arms() {
        cases.push(Unwarranted {
            name: format!("{arm:?}"),
            subject: Rig::effect,
            fault: Box::new(move |id, on| inject_effect_arm_for_test(id, on.then(|| arm.clone()))),
            attested_in_an_attempt: false,
        });
    }
    let settlement: [(&str, SettlementFault); 2] = [
        ("effect outside its keys", inject_outside_keys_for_test),
        ("effect over the limit", inject_oversized_patch_for_test),
    ];
    for (name, inject) in settlement {
        cases.push(Unwarranted {
            name: name.to_owned(),
            subject: Rig::effect,
            fault: Box::new(move |id, on| {
                if on {
                    inject(id);
                } else {
                    clear_settlement_faults_for_test(id);
                }
            }),
            attested_in_an_attempt: false,
        });
    }
    cases
}

/// Each of `cases` would commit; a fault makes the writer refuse it, and the
/// fresh host has no such fault. It decides the unit again and does not open.
/// A log that stays closed can hold only one case, so nothing is shared here.
///
/// One kind is outside this rule, before and after flyingrobots/echo#1829:
/// ruling C016 (N4 rule 1) makes a violation in an attempt record a statement
/// of the log, which recovery binds to its member and does not derive again.
/// For a fixed operation that holds of every invariant cause.
fn no_unwarranted_refusal_opens(cases: Vec<Unwarranted>, unit: Unit) {
    let mut wrong = Vec::new();
    for case in cases {
        let dir = wal_dir();
        let mut rig = Rig::new(dir.path(), descending());
        let bytes = (case.subject)(&rig);
        let faulted = invocation_id(&bytes);
        (case.fault)(faulted, true);
        decide(&mut rig, unit, bytes);
        drop(rig);
        (case.fault)(faulted, false);
        let opens = reopen(dir.path(), descending()).is_ok();
        if opens != (case.attested_in_an_attempt && unit == Unit::Attempt) {
            wrong.push((case.name, opens));
        }
    }
    assert!(wrong.is_empty(), "these logs opened, or did not: {wrong:?}");
}

#[test]
fn an_unwarranted_refusal_of_a_write_alone_keeps_the_log_closed() {
    no_unwarranted_refusal_opens(unwarranted_writes(), Unit::Alone);
}

#[test]
fn an_unwarranted_refusal_of_a_write_beside_a_commit_keeps_the_log_closed() {
    no_unwarranted_refusal_opens(unwarranted_writes(), Unit::BesideACommit);
}

#[test]
fn an_unwarranted_refusal_of_a_write_in_an_attempt_keeps_the_log_closed() {
    no_unwarranted_refusal_opens(unwarranted_writes(), Unit::Attempt);
}

#[test]
fn an_unwarranted_refusal_of_a_read_keeps_the_log_closed() {
    for unit in UNITS {
        no_unwarranted_refusal_opens(unwarranted_reads(), unit);
    }
}

#[test]
fn an_unwarranted_refusal_of_an_effect_alone_keeps_the_log_closed() {
    no_unwarranted_refusal_opens(unwarranted_effects(), Unit::Alone);
}

#[test]
fn an_unwarranted_refusal_of_an_effect_beside_a_commit_keeps_the_log_closed() {
    no_unwarranted_refusal_opens(unwarranted_effects(), Unit::BesideACommit);
}

#[test]
fn an_unwarranted_refusal_of_an_effect_in_an_attempt_keeps_the_log_closed() {
    no_unwarranted_refusal_opens(unwarranted_effects(), Unit::Attempt);
}

/// The recovery of a log with `subject` decided beside a commit, and its host.
fn recovered_log(
    subject: impl FnOnce(&mut Rig) -> Vec<u8>,
) -> (Rig, TrustedRuntimeWalRecovery, Hash) {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), descending());
    rig.warm();
    let subject = subject(&mut rig);
    let ids = decide(&mut rig, Unit::BesideACommit, subject);
    let recovery = rig
        .host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("the records are whole");
    parent_states(&rig, &recovery).expect("the untouched records are accepted");
    (rig, recovery, ids[0])
}

fn parent_states(rig: &Rig, recovery: &TrustedRuntimeWalRecovery) -> Result<(), String> {
    recovery
        .validate_echo_operation_parent_states_for_test(rig.host.runtime(), rig.host.provenance())
        .map_err(|error| error.to_string())
}

/// `recovery` with the retained request of submission `id` replaced.
fn resubmitted(
    rig: &Rig,
    recovery: &TrustedRuntimeWalRecovery,
    id: Hash,
    bytes: &[u8],
) -> TrustedRuntimeWalRecovery {
    let mut forged = recovery.clone();
    let mut records = forged.witnessed_submissions.into_records();
    let record = records
        .iter_mut()
        .find(|record| record.submission.submission_id == id)
        .expect("the retained request");
    record.envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: rig.head },
        bytes.to_vec(),
    )
    .expect("an Action");
    forged.witnessed_submissions = crate::WitnessedSubmissionPersistenceSnapshot::new(records);
    forged
}

fn refused_for(outcome: Result<(), String>, reason: &str, context: impl std::fmt::Debug) {
    match outcome {
        Ok(()) => panic!("{context:?}: the forged record is accepted"),
        Err(error) => assert!(error.contains(reason), "{context:?}: {error}"),
    }
}

/// Two refusals exchanged: one for the basis, on a write whose basis holds,
/// and one for the precondition, on a write whose basis does not.
#[test]
fn a_refusal_for_the_wrong_reason_is_refused() {
    let mut bases = Vec::new();
    let (rig, recovery, id) = recovered_log(|rig| {
        let bytes = encoded(&rig.write(doc(), invented(doc()), b"not stored", b"world"));
        bases = forged_bases(rig.parent(holds(doc())))
            .into_iter()
            .map(|(name, basis)| (name, rebased(&bytes, basis)))
            .collect();
        bytes
    });
    let mut stale = recovery.clone();
    stale.replace_echo_operation_action_obstruction_kind_for_test(id, Kind::BasisChanged);
    refused_for(parent_states(&rig, &stale), "posture", "the parent's basis");
    for (name, bytes) in bases {
        let forged = resubmitted(&rig, &recovery, id, &bytes);
        refused_for(parent_states(&rig, &forged), "posture", name);
    }
}

/// A refusal recorded as stale whose request names the parent's basis is
/// refused, for each kind of member.
#[test]
fn a_stale_refusal_on_the_parents_basis_is_refused() {
    let subjects: [Request; 3] = [
        Rig::honest_write,
        |rig| read_expecting(&rig.host, rig.head, b"hello"),
        Rig::effect,
    ];
    for (index, subject) in subjects.into_iter().enumerate() {
        let mut honest = Vec::new();
        let (rig, recovery, id) = recovered_log(|rig| {
            honest = subject(rig);
            rebased(&honest, forged_bases(rig.parent(holds(doc())))[0].1)
        });
        let forged = resubmitted(&rig, &recovery, id, &honest);
        refused_for(parent_states(&rig, &forged), "posture", index);
    }
}

/// No package leaves after admission, and the log shows that none did, so a
/// record of `PackageChanged` is refused.
#[test]
fn a_refusal_rewritten_to_package_changed_is_refused() {
    let (rig, mut recovery, id) = recovered_log(|rig| {
        let bytes = rig.effect();
        inject_outside_keys_for_test(invocation_id(&bytes));
        bytes
    });
    let (_, _, outcome) = recovery
        .echo_operation_action_outcomes
        .iter_mut()
        .find(|(submission, _, _)| *submission == id)
        .expect("the effect's record");
    let EchoOperationActionOutcomeV1::Effect(result) = outcome else {
        panic!("an effect");
    };
    result.arm = EffectArm::PackageChanged;
    refused_for(
        parent_states(&rig, &recovery),
        "PackageChanged",
        "the effect",
    );
}

/// An invariant obstruction is compared with its re-evaluation like any
/// other: one that stops with another invariant cause does not confirm it.
#[test]
fn an_invariant_obstruction_with_another_cause_is_refused() {
    let mut faulted = [0; 32];
    let (rig, recovery, _) = recovered_log(|rig| {
        let bytes = rig.honest_write();
        faulted = invocation_id(&bytes);
        inject_fixed_cause_for_test(faulted, Some(Cause::MissingAnchor));
        bytes
    });
    // The first has the same kind, the second another one.
    for other in [
        Cause::ProgramInvocationKindMismatch,
        Cause::FootprintMismatch,
    ] {
        inject_fixed_cause_for_test(faulted, Some(other));
        refused_for(
            parent_states(&rig, &recovery),
            "obstruction evidence disagrees",
            other,
        );
    }
}

/// An invariant cause settles as an obstruction in a unit of fixed operations
/// only. Beside a bounded read it aborts the unit, so a commit that holds
/// both is refused, however well the obstruction matches its re-evaluation.
#[test]
fn an_invariant_obstruction_beside_a_committed_read_is_refused() {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), mixed_state());
    let write = encoded(&rig.write(doc(), holds(doc()), b"not stored", b"world"));
    let faulted = invocation_id(&write);
    let read = read_expecting(&rig.host, rig.head, b"hello");
    let head = rig.head;
    let ids = [write, read].map(|bytes| durable(&mut rig.host, head, bytes));
    rig.host.tick_once().expect("the Tick runs");
    assert_eq!(
        obstruction(&rig.outcome(&ids[0])).kind(),
        Kind::PreconditionMismatch
    );
    assert!(matches!(
        rig.outcome(&ids[1]),
        EchoOperationActionOutcomeV1::Committed(_)
    ));
    let mut recovery = rig
        .host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("the records are whole");
    parent_states(&rig, &recovery).expect("the untouched records are accepted");
    inject_fixed_invariant_for_test(faulted);
    recovery.replace_echo_operation_action_obstruction_kind_for_test(
        ids[0],
        Kind::EvaluationAuthorityMismatch,
    );
    refused_for(
        parent_states(&rig, &recovery),
        "composition cannot be reconstructed",
        "the unit",
    );
}

/// A commit whose retained request names a basis that never was is refused,
/// for each kind of member and each coordinate.
#[test]
fn a_commit_on_a_forged_basis_is_refused() {
    let subjects: [Request; 3] = [
        Rig::honest_write,
        |rig| read_expecting(&rig.host, rig.head, b"hello"),
        Rig::effect,
    ];
    for subject in subjects {
        let mut requests = Vec::new();
        // The first Tick leaves the effect's warp as the effect needs it.
        let (rig, recovery, id) = recovered_log(|rig| {
            let bytes = subject(rig);
            requests = forged_bases(rig.parent(holds(doc())))
                .into_iter()
                .map(|(name, basis)| (name, rebased(&bytes, basis)))
                .collect();
            bytes
        });
        assert_eq!(driven_by(&rig.outcome(&id)), "not a refusal");
        for (name, bytes) in requests {
            let forged = resubmitted(&rig, &recovery, id, &bytes);
            refused_for(parent_states(&rig, &forged), "Action basis", name);
        }
    }
}

/// A write that commits is checked as before, its claimed value included.
/// The writer does not check that value (a write compares its expected
/// digest, a creation looks at the node), so it writes this commit and the
/// log does not open again. The issue leaves requests that commit alone; this
/// pins what happens to them.
#[test]
fn known_defect_a_commit_with_an_invented_value_keeps_the_log_closed() {
    let subjects: [Request; 2] = [
        |rig| encoded(&world(rig, doc(), invented(doc()))),
        |rig| {
            let node = in_root(NOWHERE);
            let claim = crate::echo_operation_anchored_node_creation_application_basis_v1(
                node,
                crate::EchoOperationAnchoredNodeOccupancyV1::NodeAndAttachment,
            );
            rig.create(node, claim)
        },
    ];
    for (subject, unit) in subjects
        .into_iter()
        .flat_map(|subject| [Unit::Alone, Unit::BesideACommit].map(|unit| (subject, unit)))
    {
        let (outcome, agreed) = differential(mixed_state, unit, |rig| subject(rig));
        assert!(matches!(
            outcome,
            EchoOperationActionOutcomeV1::Committed(_)
        ));
        let error = agreed.expect_err("the log does not open");
        assert!(
            error.contains("Action basis disagrees with reconstructed"),
            "{error}"
        );
    }
}

#[path = "mislabelled_refusals.rs"]
mod mislabelled;
