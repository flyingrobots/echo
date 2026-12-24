// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The trusted runtime host of one aperture, and what is asked of it.
//!
//! Everything that names a type of `warp-core` is here, in
//! [`crate::names`] or in [`crate::disk`]. A failure is reported as text,
//! because the runtime's error types are not part of this crate's interface.

use std::num::NonZeroUsize;

use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileCapabilityRef, FileSessionError, FileSiteId,
};
use warp_core::causal_wal::{WalStoreError, WalStoreIdentity};
use warp_core::{
    echo_operation_action_occurrence_envelope_v1,
    echo_operation_anchored_node_application_basis_v1, echo_operation_atom_value_digest_v1,
    echo_operation_package_id_v1, echo_operation_target_profile_identity_v1, make_edge_id,
    make_head_id, make_node_id, make_type_id, make_warp_id, AtomPayload, AttachmentValue,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy, EchoOperationApplicationBasisV1,
    EchoOperationBudgetV1, EchoOperationEvaluationBasisV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy,
    EchoOperationObstructionKindV1, EchoOperationProgram, EchoOperationSemanticClosure, EdgeRecord,
    EngineBuilder, ExecutableOperationPackage, GraphStore, Hash, HostSessionError, HostSessionId,
    InboxPolicy, IngressEnvelope, IngressOccurrence, IngressPayload, IngressTarget,
    InstalledEchoOperation, NodeId, NodeKey, NodeRecord, PlaybackMode, TrustedRuntimeHost,
    TrustedRuntimeHostError, TrustedRuntimeWalConfig, TrustedRuntimeWalError, TypeId, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
};

pub(crate) use warp_core::HostSessionState as SessionState;

use crate::genesis::{FileGenesis, FileGenesisId};
use crate::names::{authority_grant, fixed, node_label, of_genesis, unbound_label, Point};
use crate::{OpenError, MAX_CONTENT_BYTES};

const WARP: &str = "echo.file-aperture-runtime.warp";
const ROOT: &str = "echo.file-aperture-runtime.root";
const ROOT_TYPE: &str = "echo.file-aperture-runtime.root-type";
const FILE_TYPE: &str = "echo.file-aperture-runtime.file";
const ENTRY_TYPE: &str = "echo.file-aperture-runtime.entry";
const CONTENT_TYPE: &str = "echo.file-aperture-runtime.content";
const HEAD: &str = "echo.file-aperture-runtime.writer";
const COORDINATE: &str = "echo.file-aperture-runtime.ReplaceContent.v1";
const OBSTRUCTION: &str = "echo.file-aperture-runtime.Obstruction/v1";
const STEPS: u64 = 16;

/// Why the runtime gave no answer, in its own words.
pub(crate) type Failure = String;

fn failure(error: impl std::fmt::Display) -> Failure {
    error.to_string()
}

/// What a read of one causal site found, and the basis the runtime named.
#[derive(Clone, Debug)]
pub(crate) struct Read {
    pub(crate) basis: EchoOperationEvaluationBasisV1,
    pub(crate) bytes: Vec<u8>,
}

/// Why a proposal is submitted without a read that it was made on.
///
/// The runtime obstructs such a submission at admission: its basis is stated
/// under a schema that is not the installed operation's. The log holds the
/// request, so the reason is read from there and does not depend on what
/// this process knows.
#[derive(Clone, Copy, Debug)]
pub(crate) enum NoRead {
    /// No binding is held for the site.
    UnresolvedSite(FileSiteId),
    /// The site is bound, and its token names no read of it known here.
    UnknownBasis(CausalSiteId),
}

/// The schemas a basis is stated under when there is none. A log holds them.
const UNRESOLVED_SITE: &str = "no-read.unresolved-site";
const UNKNOWN_BASIS: &str = "no-read.unknown-basis";

/// How the runtime settled one submission.
#[derive(Clone, Debug)]
pub(crate) enum Settlement {
    Committed(Commit),
    /// The site was written since the read the submission names.
    Stale(Option<Decided>),
    /// Another submission of the same Tick wrote the site.
    Conflict(Option<Decided>),
    /// It was submitted for a site that was not bound. No Tick settled it.
    UnresolvedSite,
    /// It was submitted on a token of no known read. No Tick settled it.
    UnknownBasis,
    /// The admission policy did not grant the capability. No Tick settled it.
    Denied,
    /// The runtime refused it for a reason that says this crate or its log
    /// is wrong, and not the proposal.
    Broken(Failure),
}

/// A commit, and what it was made on.
#[derive(Clone, Debug)]
pub(crate) struct Commit {
    pub(crate) receipt_digest: Hash,
    pub(crate) id: Hash,
    pub(crate) state_root_before: Hash,
    pub(crate) state_root_after: Hash,
    pub(crate) tick: u64,
    /// The point the submission's basis was read at, when the read found the
    /// bytes it proposes. The commit then wrote nothing.
    pub(crate) unchanged_since: Option<Point>,
}

/// The Tick that decided a refusal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Decided {
    pub(crate) receipt_digest: Hash,
    pub(crate) commit: Hash,
    pub(crate) tick: u64,
}

/// One worldline that holds the files of one genesis.
pub(crate) struct Runtime {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: InstalledEchoOperation,
    /// Whether the log can hold a submission that no Tick has decided.
    undecided: bool,
    /// Why the log is not used any more. It failed to take a record, and may
    /// hold it. The host then does not know everything that its log holds, and
    /// says so only while the log cannot be read. A Tick with nothing to
    /// decide succeeds all the same. So this stays until the log is opened
    /// again.
    failed: Option<Failure>,
}

/// Where the runtime's log is, and whether it has to hold something.
#[derive(Clone, Debug)]
pub(crate) enum Log {
    InMemory,
    New(TrustedRuntimeWalConfig),
    Existing(TrustedRuntimeWalConfig),
}

impl Runtime {
    /// Builds the genesis worldline, recovers the log onto it, and installs
    /// the one operation this crate submits.
    pub(crate) fn start(
        genesis: &FileGenesis,
        identity: FileApertureIncarnation,
        granted: FileCapabilityRef,
        log: Log,
    ) -> Result<Self, OpenError> {
        let id = genesis.id();
        let (store, root) = genesis_graph(genesis);
        let head = WriterHeadKey {
            // A log that holds a submission names its worldline. One written
            // for another genesis names another, and the runtime refuses it.
            worldline_id: WorldlineId::from_bytes(of_genesis("worldline", id)),
            head_id: make_head_id(HEAD),
        };
        let mut runtime = WorldlineRuntime::new();
        let state = WorldlineState::from_root_store(store.clone(), root).map_err(refused)?;
        runtime
            .register_worldline(head.worldline_id, state)
            .map_err(refused)?;
        runtime
            .register_writer_head(WriterHead::with_routing(
                head,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .map_err(refused)?;
        let engine = EngineBuilder::new(store, root).build();
        let mut host = TrustedRuntimeHost::new(runtime, engine).map_err(refused)?;
        let exists = matches!(log, Log::Existing(_));
        let on_disk = !matches!(log, Log::InMemory);
        let identity = WalStoreIdentity::from_bytes(*identity.as_bytes());
        host.enable_runtime_wal(match log {
            Log::InMemory => TrustedRuntimeWalConfig::in_memory(),
            Log::New(config) | Log::Existing(config) => config.expecting_store_identity(identity),
        })
        .map_err(log_refused)?;

        let package = package(id).to_canonical_bytes().map_err(refused)?;
        let package_id = echo_operation_package_id_v1(&package);
        // The package belongs to one genesis, and creation writes it to the
        // log. So a log without it was not created here, also when it holds
        // no submission that names a worldline.
        if exists
            && host
                .engine()
                .installed_echo_operation_package(package_id)
                .is_none()
        {
            return Err(OpenError::LogMismatch);
        }
        // Not before the check above. The log of another genesis would get the
        // name of this store, and its own one could not open it any more.
        if on_disk {
            host.name_runtime_wal(identity).map_err(log_refused)?;
        }
        let policy = EchoOperationAdmissionPolicy::exact(
            package_id.as_hash(),
            COORDINATE,
            fixed("authority-profile"),
            budget(),
        );
        let admitted = host
            .admit_echo_operation_package(&policy, package)
            .map_err(refused)?;
        let installed = host
            .install_admitted_echo_operation_package(admitted)
            .map_err(refused)?;
        host.install_echo_operation_action_admission_policy_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                fixed("authority-profile"),
                authority_grant(granted),
                budget(),
            ),
        );
        // The runtime counts a submission it refused at admission too. One pass more than
        // needed changes nothing.
        let undecided = host.runtime().pending_witnessed_submission_count() > 0;
        Ok(Self {
            host,
            head,
            installed,
            undecided,
            failed: None,
        })
    }

    /// Makes the log fail as `plan` says.
    #[cfg(test)]
    pub(crate) fn fail_for_test(&mut self, plan: warp_core::causal_wal::FilesystemWalFaultPlan) {
        let injected = self.host.inject_runtime_wal_filesystem_fault_for_test(plan);
        assert!(injected.is_ok(), "{injected:?}");
    }

    /// Whether the runtime's policy admits the authority `capability` claims.
    /// It admits the one the host bound this runtime to, and it is Echo that
    /// compares them.
    pub(crate) fn admits(&self, capability: FileCapabilityRef) -> bool {
        self.host
            .admits_authority_grant(&authority_grant(capability))
    }

    /// Refuses while it is not known whether this host shows everything that its
    /// log holds.
    fn in_step_with_the_log(&self) -> Result<(), Failure> {
        self.failed.clone().map_or(Ok(()), Err)
    }

    /// Uses the log no more after a write to it `failed`.
    fn give_up<T>(&mut self, written: Result<T, Failure>) -> Result<T, Failure> {
        if let Err(detail) = &written {
            self.failed.get_or_insert_with(|| detail.clone());
        }
        written
    }

    /// The content of `causal_site` now, and the basis of this read.
    ///
    /// Fails after the log failed. What this host holds could be older than
    /// what its log holds, and the next host shows that.
    pub(crate) fn read(&self, causal_site: CausalSiteId) -> Result<Read, Failure> {
        self.in_step_with_the_log()?;
        let node = node(causal_site);
        let frontier = self
            .host
            .runtime()
            .worldlines()
            .get(&self.head.worldline_id)
            .ok_or("the runtime does not hold the worldline")?;
        let bytes = match frontier
            .state()
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id))
        {
            Some(AttachmentValue::Atom(atom)) if atom.type_id == content_type() => {
                atom.bytes.to_vec()
            }
            _ => return Err("the runtime holds no content for the site".to_owned()),
        };
        let basis = self
            .host
            .echo_operation_evaluation_basis_v1(
                self.head,
                echo_operation_anchored_node_application_basis_v1(node, content_type(), &bytes),
            )
            .map_err(failure)?;
        Ok(Read { basis, bytes })
    }

    /// The sessions of `owner` that are not closed, the oldest first.
    pub(crate) fn live_sessions(&self, owner: Hash) -> Result<Vec<(u64, SessionState)>, Failure> {
        self.in_step_with_the_log()?;
        let live = self.host.live_host_sessions().map_err(failure)?;
        Ok(live
            .into_iter()
            .filter(|(session, _)| session.owner() == owner)
            .map(|(session, state)| (session.ordinal(), state))
            .collect())
    }

    /// Issues a session to `owner` and returns its ordinal, once the log
    /// durably holds it.
    pub(crate) fn issue_session(&mut self, owner: Hash) -> Result<u64, FileSessionError> {
        let issued = self.host.issue_host_session(owner);
        issued
            .map(HostSessionId::ordinal)
            .map_err(|error| self.session_failure(error))
    }

    /// Records that `owner` has session `ordinal`, which waits for that.
    pub(crate) fn confirm_session(
        &mut self,
        owner: Hash,
        ordinal: u64,
    ) -> Result<(), FileSessionError> {
        let session = HostSessionId::from_parts(owner, ordinal);
        let changed = self.host.confirm_host_session(session);
        changed.map_err(|error| self.session_failure(error))
    }

    /// Ends session `ordinal` of `owner`, which the log issued.
    pub(crate) fn close_session(
        &mut self,
        owner: Hash,
        ordinal: u64,
    ) -> Result<(), FileSessionError> {
        let session = HostSessionId::from_parts(owner, ordinal);
        let changed = self.host.close_host_session(session);
        changed.map_err(|error| self.session_failure(error))
    }

    /// What a caller is told of a change to sessions that failed.
    fn session_failure(&mut self, error: HostSessionError) -> FileSessionError {
        match error {
            // The log's own bound. A log of no sessions has no bound to state.
            HostSessionError::NoRoom { limit } => FileSessionError::NoRoom {
                limit: NonZeroUsize::new(limit).unwrap_or(NonZeroUsize::MIN),
            },
            HostSessionError::Exhausted => FileSessionError::Exhausted,
            // The host read its log again, and the change is not in it.
            HostSessionError::NotRecorded { .. } => FileSessionError::NotRecorded,
            error => {
                self.failed.get_or_insert_with(|| failure(error));
                FileSessionError::NotRecorded
            }
        }
    }

    /// How session `ordinal` of `owner` stands, or `None` when the log never
    /// issued it.
    pub(crate) fn session_state(
        &self,
        owner: Hash,
        ordinal: u64,
    ) -> Result<Option<SessionState>, Failure> {
        self.in_step_with_the_log()?;
        let session = HostSessionId::from_parts(owner, ordinal);
        self.host.host_session_state(session).map_err(failure)
    }

    /// Whether the log holds an operation under `operation_key` and what it
    /// was decided. One whose Tick failed is in the log undecided.
    pub(crate) fn is_decided(&self, operation_key: Hash) -> Result<bool, Failure> {
        let Some((submission, _)) = self.recorded(operation_key)? else {
            return Ok(false);
        };
        let host = &self.host;
        Ok(host
            .echo_operation_action_admission_obstruction_v1(&submission)
            .is_some()
            || host.echo_operation_action_outcome_v1(&submission).is_some())
    }

    /// The submission the log holds under `operation_key`, and the digest of
    /// its input. The runtime opens no log that lacks the request of a
    /// submission it holds, so the lookup is complete.
    pub(crate) fn recorded(&self, operation_key: Hash) -> Result<Option<(Hash, Hash)>, Failure> {
        let runtime = self.host.runtime();
        let submission = runtime
            .occurrence_submission(self.head.worldline_id, operation_key)
            .map_err(failure)?;
        let Some(submission) = submission else {
            return Ok(None);
        };
        let occurrence = runtime
            .witnessed_submission_envelope(&submission)
            .and_then(IngressEnvelope::occurrence)
            .ok_or("the runtime does not show a submission it holds")?;
        Ok(Some((submission, occurrence.applied_digest())))
    }

    /// Submits the replacement of what `basis` read by `bytes`, and returns
    /// once the log holds it.
    ///
    /// After an error the log may hold it nevertheless.
    pub(crate) fn submit(
        &mut self,
        causal_site: CausalSiteId,
        basis: EchoOperationEvaluationBasisV1,
        atom_digest: Hash,
        grant: Hash,
        occurrence: (Hash, Hash),
        bytes: Vec<u8>,
    ) -> Result<Hash, Failure> {
        self.send(
            node(causal_site),
            basis,
            atom_digest,
            grant,
            occurrence,
            bytes,
        )
    }

    /// Submits the replacement of what nobody read, for the runtime to
    /// obstruct, and returns once the log holds it.
    ///
    /// The frontier it names is a real one. Its statement of what was read is
    /// not one the operation accepts, so the runtime refuses it before it
    /// looks at the node, and writes no commit.
    ///
    /// After an error the log may hold it nevertheless.
    pub(crate) fn submit_unread(
        &mut self,
        why: NoRead,
        grant: Hash,
        occurrence: (Hash, Hash),
        bytes: Vec<u8>,
    ) -> Result<Hash, Failure> {
        let (node, schema) = match why {
            NoRead::UnresolvedSite(site) => (unbound_node(site), UNRESOLVED_SITE),
            NoRead::UnknownBasis(causal_site) => (node(causal_site), UNKNOWN_BASIS),
        };
        let nothing = fixed("no-read");
        let basis = self
            .host
            .echo_operation_evaluation_basis_v1(
                self.head,
                EchoOperationApplicationBasisV1::new(fixed(schema), nothing),
            )
            .map_err(failure)?;
        self.send(node, basis, nothing, grant, occurrence, bytes)
    }

    fn send(
        &mut self,
        node: NodeKey,
        basis: EchoOperationEvaluationBasisV1,
        atom_digest: Hash,
        grant: Hash,
        occurrence: (Hash, Hash),
        bytes: Vec<u8>,
    ) -> Result<Hash, Failure> {
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.installed.package_id(),
            self.installed.operation_coordinate(),
            basis,
            grant,
            budget(),
            node,
            atom_digest,
            bytes,
        )
        .to_canonical_bytes()
        .map_err(failure)?;
        let (operation_key, request_digest) = occurrence;
        let envelope = echo_operation_action_occurrence_envelope_v1(
            IngressTarget::ExactHead { key: self.head },
            invocation,
            IngressOccurrence::new(operation_key, request_digest),
        )
        .map_err(failure)?;
        self.undecided = true;
        let sent = self.host.app().submit_intent_with_runtime_wal_ack(envelope);
        self.give_up(sent.map(|handle| handle.submission_id).map_err(failure))
    }

    /// Runs one Tick, which settles everything that was submitted. Runs none
    /// after the log failed.
    pub(crate) fn tick(&mut self) -> Result<(), Failure> {
        self.in_step_with_the_log()?;
        let ran = self.host.tick_once().map(drop).map_err(failure);
        self.give_up(ran)
    }

    /// Notes that the one submission without a decision has one now.
    pub(crate) fn all_decided(&mut self) {
        self.undecided = false;
    }

    /// Decides what the log holds without a decision, so that nothing shares
    /// a Tick with the next proposal. A restart leaves such a submission.
    /// Decides nothing after the log failed.
    pub(crate) fn settle_undecided(&mut self) -> Result<(), Failure> {
        if !self.undecided {
            return Ok(());
        }
        self.in_step_with_the_log()?;
        let pending = self.host.runtime().pending_witnessed_submission_count() as u64;
        // Each pass decides something or is the last one.
        let passes = pending.saturating_mul(2).saturating_add(2);
        let ran = self.host.run_until_idle(passes).map(drop).map_err(failure);
        self.give_up(ran)?;
        self.undecided = false;
        Ok(())
    }

    /// How `submission` was settled, or `None` when it was not. `proposed`
    /// is the content it proposes.
    pub(crate) fn settlement(
        &self,
        submission: &Hash,
        proposed: &[u8],
    ) -> Result<Option<Settlement>, Failure> {
        if let Some(kind) = self
            .host
            .echo_operation_action_admission_obstruction_v1(submission)
        {
            return Ok(Some(match kind {
                EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch => {
                    Settlement::Denied
                }
                EchoOperationInvocationAdmissionErrorKind::BasisMismatch => {
                    self.without_a_read(submission)?
                }
                kind => Settlement::Broken(format!("refused at admission: {kind:?}")),
            }));
        }
        let Some(outcome) = self.host.echo_operation_action_outcome_v1(submission) else {
            return Ok(None);
        };
        Ok(Some(match outcome {
            EchoOperationActionOutcomeV1::Committed(receipt) => Settlement::Committed(Commit {
                receipt_digest: receipt.digest(),
                id: receipt.commit_id(),
                state_root_before: receipt.state_root_before(),
                state_root_after: receipt.state_root_after(),
                tick: receipt.worldline_tick_after().as_u64(),
                unchanged_since: self.unchanged_since(submission, proposed)?,
            }),
            EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
                let decided = obstruction.decision_coordinate().map(|at| Decided {
                    receipt_digest: at.tick_receipt_digest(),
                    commit: at.commit_id(),
                    tick: at.worldline_tick_after().as_u64(),
                });
                match obstruction.kind() {
                    EchoOperationObstructionKindV1::BasisChanged
                    | EchoOperationObstructionKindV1::PreconditionMismatch => {
                        Settlement::Stale(decided)
                    }
                    kind => Settlement::Broken(format!("obstructed: {kind:?}")),
                }
            }
            EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                Settlement::Conflict(conflict.decision_coordinate().map(|at| Decided {
                    receipt_digest: at.tick_receipt_digest(),
                    commit: at.commit_id(),
                    tick: at.worldline_tick_after().as_u64(),
                }))
            }
            // It does not show that nothing was written.
            other => return Err(format!("an outcome no save has: {other:?}")),
        }))
    }

    /// How a submission was settled that the runtime refused for its basis.
    fn without_a_read(&self, submission: &Hash) -> Result<Settlement, Failure> {
        let stated = self
            .request(submission)?
            .evaluation_basis()
            .application_basis()
            .schema_identity();
        Ok(if stated == fixed(UNRESOLVED_SITE) {
            Settlement::UnresolvedSite
        } else if stated == fixed(UNKNOWN_BASIS) {
            Settlement::UnknownBasis
        } else {
            Settlement::Broken("refused at admission: BasisMismatch".to_owned())
        })
    }

    /// The request of `submission`, as the log holds it.
    fn request(&self, submission: &Hash) -> Result<EchoOperationInvocation, Failure> {
        let envelope = self
            .host
            .runtime()
            .witnessed_submission_envelope(submission)
            .ok_or("the runtime does not show a submission it settled")?;
        let IngressPayload::LocalIntent { intent_bytes, .. } = envelope.payload();
        EchoOperationInvocation::from_canonical_bytes(intent_bytes).map_err(failure)
    }

    /// The point the submission's basis was read at, when that read found
    /// `proposed`. Both are in the request the log holds, so this does not
    /// depend on what this process has read.
    fn unchanged_since(
        &self,
        submission: &Hash,
        proposed: &[u8],
    ) -> Result<Option<Point>, Failure> {
        let request = self.request(submission)?;
        let read = request.evaluation_basis();
        let node = request
            .anchor_node()
            .ok_or("a settled request names no node")?;
        let of_proposed =
            echo_operation_anchored_node_application_basis_v1(node, content_type(), proposed);
        Ok((read.application_basis() == of_proposed).then(|| point_of(&read)))
    }
}

/// The point `basis` was read at.
pub(crate) fn point_of(basis: &EchoOperationEvaluationBasisV1) -> Point {
    Point {
        tick: basis.worldline_tick().as_u64(),
        commit: basis.commit_id(),
        state_root: basis.state_root(),
    }
}

/// The runtime's digest of `bytes` as a site's content.
pub(crate) fn atom_digest(bytes: &[u8]) -> Hash {
    echo_operation_atom_value_digest_v1(content_type(), bytes)
}

fn content_type() -> TypeId {
    make_type_id(CONTENT_TYPE)
}

fn node(causal_site: CausalSiteId) -> NodeKey {
    NodeKey {
        warp_id: make_warp_id(WARP),
        local_id: make_node_id(&node_label(causal_site)),
    }
}

/// A node no genesis holds, to name in a request about a host file site that
/// is bound to nothing.
fn unbound_node(site: FileSiteId) -> NodeKey {
    NodeKey {
        warp_id: make_warp_id(WARP),
        local_id: make_node_id(&unbound_label(site)),
    }
}

fn budget() -> EchoOperationBudgetV1 {
    let bytes = (MAX_CONTENT_BYTES as u64) * 4;
    EchoOperationBudgetV1::new(STEPS, bytes, bytes)
}

/// The operation that replaces a file's content if nothing wrote it since
/// the read. Its source digest names the genesis, so each genesis has a
/// package of its own.
fn package(genesis: FileGenesisId) -> ExecutableOperationPackage {
    ExecutableOperationPackage::new(
        COORDINATE,
        OBSTRUCTION,
        EchoOperationSemanticClosure::new(
            of_genesis("source", genesis),
            fixed("meaning"),
            fixed("core"),
            fixed("target-ir"),
            "echo.file-aperture-runtime.GraphSchema.v1",
            fixed("graph-schema"),
            "echo.file-aperture-runtime.Lawpack.v1",
            fixed("lawpack"),
        ),
        echo_operation_target_profile_identity_v1(),
        fixed("authority-profile"),
        budget(),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id(FILE_TYPE),
            content_type(),
            MAX_CONTENT_BYTES as u64,
        ),
    )
}

/// A root with an edge to one node for each file, which holds the file's
/// content. The edges matter: a state root covers what the root reaches.
fn genesis_graph(genesis: &FileGenesis) -> (GraphStore, NodeId) {
    let root = make_node_id(ROOT);
    let mut store = GraphStore::new(make_warp_id(WARP));
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id(ROOT_TYPE),
        },
    );
    for file in genesis.files() {
        let label = node_label(file.causal_site);
        let node = make_node_id(&label);
        store.insert_node(
            node,
            NodeRecord {
                ty: make_type_id(FILE_TYPE),
            },
        );
        store.set_node_attachment(
            node,
            Some(AttachmentValue::Atom(AtomPayload::new(
                content_type(),
                file.bytes.clone().into(),
            ))),
        );
        store.insert_edge(
            root,
            EdgeRecord {
                id: make_edge_id(&label),
                from: root,
                to: node,
                ty: make_type_id(ENTRY_TYPE),
            },
        );
    }
    (store, root)
}

fn refused(error: impl std::fmt::Display) -> OpenError {
    OpenError::Runtime {
        detail: error.to_string(),
    }
}

fn log_refused(error: TrustedRuntimeHostError) -> OpenError {
    match error {
        TrustedRuntimeHostError::Wal(TrustedRuntimeWalError::Store(
            WalStoreError::WriterEpochLeaseUnavailable,
        )) => OpenError::InUse,
        // The runtime holds a worldline the log does not know, or the log has
        // the name of another store.
        TrustedRuntimeHostError::Wal(
            TrustedRuntimeWalError::RuntimeAuthorityNotDurable { .. }
            | TrustedRuntimeWalError::Store(WalStoreError::StoreIdentityMismatch { .. }),
        ) => OpenError::LogMismatch,
        error => refused(error),
    }
}
