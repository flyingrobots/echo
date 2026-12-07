// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A trusted host that commits one text atom through Echo's scheduler.
//!
//! This is a demo artifact, not an app-safe package: it owns the runtime and
//! calls `tick_once`. One worldline holds one atom. Each change is Echo's
//! fixed `AnchoredNodeAttachmentCompareAndSet` operation, submitted as an
//! executable-operation Action with a WAL acknowledgement against the
//! in-memory runtime WAL, and committed by `tick_once`. The compare against
//! the current atom's digest is Echo's, so a stale edit is refused by the
//! runtime, not by the caller. State lives only as long as the host.
//!
//! The operation is the one Jim's native host commits; it is not
//! Ambyte-compiled authored effects (flyingrobots/echo#1226).

use std::fmt::Write as _;

use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_anchored_node_application_basis_v1,
    echo_operation_atom_value_digest_v1, echo_operation_package_id_v1,
    echo_operation_target_profile_identity_v1, make_head_id, make_node_id, make_type_id,
    make_warp_id, AtomPayload, AttachmentValue, EchoOperationActionOutcomeV1,
    EchoOperationAdmissionPolicy, EchoOperationBudgetV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionPolicy, EchoOperationProgram, EchoOperationSemanticClosure,
    EchoOperationTerminalPostureV1, EngineBuilder, ExecutableOperationPackage, GraphStore,
    InboxPolicy, IngressTarget, InstalledEchoOperation, NodeKey, NodeRecord, PlaybackMode,
    ProvenanceStore, SchedulerKind, TrustedRuntimeHost, TrustedRuntimeWalConfig, TypeId,
    WorldlineId, WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
};

const WARP_LABEL: &str = "echo.trusted-edit.warp";
const ROOT_LABEL: &str = "echo.trusted-edit.root";
const NODE_TYPE_LABEL: &str = "echo.trusted-edit.node";
const ATOM_TYPE_LABEL: &str = "echo.trusted-edit.atom";
const WORLDLINE_LABEL: &str = "echo.trusted-edit.worldline";
const HEAD_LABEL: &str = "echo.trusted-edit.writer";
const ENGINE_ROOT_LABEL: &str = "echo.trusted-edit.engine-root";
const COORDINATE: &str = "echo.trusted-edit.SetAtom.v1";
const OBSTRUCTION: &str = "echo.trusted-edit.Obstruction/v1";
const AUTHORITY_PROFILE: &str = "echo.trusted-edit.authority-profile";
const AUTHORITY_GRANT: &str = "echo.trusted-edit.authority-grant";
const STEPS: u64 = 16;

/// The largest text, in bytes, the host holds or commits.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;

/// Why the host could not complete a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditHostError {
    /// The text is larger than [`MAX_TEXT_BYTES`].
    TooLarge {
        /// The offered length.
        len: usize,
    },
    /// Echo rejected a step; the message names the step.
    Echo(String),
}

impl std::fmt::Display for EditHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { len } => {
                write!(f, "text of {len} bytes exceeds {MAX_TEXT_BYTES} bytes")
            }
            Self::Echo(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for EditHostError {}

fn echo<E: std::fmt::Debug>(step: &str) -> impl FnOnce(E) -> EditHostError + '_ {
    move |error| EditHostError::Echo(format!("{step}: {error:?}"))
}

fn label_digest(label: &str) -> [u8; 32] {
    *blake3::hash(label.as_bytes()).as_bytes()
}

/// Lower-case hexadecimal of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a String cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn budget() -> EchoOperationBudgetV1 {
    let bytes = (MAX_TEXT_BYTES as u64) * 4;
    EchoOperationBudgetV1::new(STEPS, bytes, bytes)
}

fn atom_type() -> TypeId {
    make_type_id(ATOM_TYPE_LABEL)
}

fn target() -> NodeKey {
    NodeKey {
        warp_id: make_warp_id(WARP_LABEL),
        local_id: make_node_id(ROOT_LABEL),
    }
}

fn package() -> ExecutableOperationPackage {
    ExecutableOperationPackage::new(
        COORDINATE,
        OBSTRUCTION,
        EchoOperationSemanticClosure::new(
            label_digest("echo.trusted-edit.source"),
            label_digest("echo.trusted-edit.meaning"),
            label_digest("echo.trusted-edit.core"),
            label_digest("echo.trusted-edit.target-ir"),
            "echo.trusted-edit.GraphSchema.v1",
            label_digest("echo.trusted-edit.graph-schema"),
            "echo.trusted-edit.Lawpack.v1",
            label_digest("echo.trusted-edit.lawpack"),
        ),
        echo_operation_target_profile_identity_v1(),
        label_digest(AUTHORITY_PROFILE),
        budget(),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id(NODE_TYPE_LABEL),
            atom_type(),
            MAX_TEXT_BYTES as u64,
        ),
    )
}

/// What Echo reported for one submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Committed; the receipt facts follow.
    Committed(Receipt),
    /// Echo obstructed the Action; the text is unchanged.
    Obstructed(String),
    /// Echo has no committed or obstructed outcome for the submission.
    Unresolved(String),
}

/// The receipt fields that bind a change to its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// Terminal posture of the commit.
    pub posture: String,
    /// Hex commit id.
    pub commit_id: String,
    /// Hex state root before the commit.
    pub state_root_before: String,
    /// Hex state root after the commit.
    pub state_root_after: String,
    /// The worldline tick the commit produced.
    pub worldline_tick_after: u64,
}

/// One worldline holding one text atom, its writer head and the installed
/// change operation, over an in-memory runtime WAL.
pub struct EditHost {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: InstalledEchoOperation,
}

impl EditHost {
    /// Builds the worldline holding `text`, enables the in-memory WAL and
    /// installs the change operation.
    ///
    /// # Errors
    ///
    /// Returns [`EditHostError::TooLarge`] for oversized text, or the Echo
    /// step that failed.
    pub fn open(text: &[u8]) -> Result<Self, EditHostError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(EditHostError::TooLarge { len: text.len() });
        }
        let node = target();
        let mut store = GraphStore::new(node.warp_id);
        store.insert_node(
            node.local_id,
            NodeRecord {
                ty: make_type_id(NODE_TYPE_LABEL),
            },
        );
        store.set_node_attachment(
            node.local_id,
            Some(AttachmentValue::Atom(AtomPayload::new(
                atom_type(),
                text.to_vec().into(),
            ))),
        );
        let worldline_id = WorldlineId::from_bytes(label_digest(WORLDLINE_LABEL));
        let head = WriterHeadKey {
            worldline_id,
            head_id: make_head_id(HEAD_LABEL),
        };
        let mut runtime = WorldlineRuntime::new();
        runtime
            .register_worldline(
                worldline_id,
                WorldlineState::from_root_store(store, node.local_id)
                    .map_err(echo("worldline state"))?,
            )
            .map_err(echo("worldline"))?;
        runtime
            .register_writer_head(WriterHead::with_routing(
                head,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .map_err(echo("writer head"))?;
        let engine_root = make_node_id(ENGINE_ROOT_LABEL);
        let mut engine_store = GraphStore::default();
        engine_store.insert_node(
            engine_root,
            NodeRecord {
                ty: make_type_id(ENGINE_ROOT_LABEL),
            },
        );
        // One worker: wasm32 std cannot spawn threads.
        let engine = EngineBuilder::new(engine_store, engine_root)
            .scheduler(SchedulerKind::Radix)
            .workers(1)
            .build();
        let mut host = TrustedRuntimeHost::new(runtime, engine).map_err(echo("host"))?;
        host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
            .map_err(echo("runtime WAL"))?;
        let bytes = package().to_canonical_bytes().map_err(echo("package"))?;
        let policy = EchoOperationAdmissionPolicy::exact(
            echo_operation_package_id_v1(&bytes).as_hash(),
            COORDINATE,
            label_digest(AUTHORITY_PROFILE),
            budget(),
        );
        let admitted = host
            .admit_echo_operation_package(&policy, bytes)
            .map_err(echo("package admission"))?;
        let installed = host
            .install_admitted_echo_operation_package(admitted)
            .map_err(echo("package installation"))?;
        host.install_echo_operation_action_admission_policy_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                label_digest(AUTHORITY_PROFILE),
                label_digest(AUTHORITY_GRANT),
                budget(),
            ),
        );
        Ok(Self {
            host,
            head,
            installed,
        })
    }

    /// Submits "replace `current` with `replacement`" as an Action; Echo
    /// acknowledges after the acceptance is in the WAL. Returns the
    /// submission id.
    ///
    /// # Errors
    ///
    /// Returns [`EditHostError::TooLarge`] for an oversized replacement, or
    /// the Echo step that failed.
    pub fn submit(
        &mut self,
        current: &[u8],
        replacement: &[u8],
    ) -> Result<[u8; 32], EditHostError> {
        if replacement.len() > MAX_TEXT_BYTES {
            return Err(EditHostError::TooLarge {
                len: replacement.len(),
            });
        }
        let node = target();
        let basis = self
            .host
            .echo_operation_evaluation_basis_v1(
                self.head,
                echo_operation_anchored_node_application_basis_v1(node, atom_type(), current),
            )
            .map_err(echo("evaluation basis"))?;
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.installed.package_id(),
            self.installed.operation_coordinate(),
            basis,
            label_digest(AUTHORITY_GRANT),
            budget(),
            node,
            echo_operation_atom_value_digest_v1(atom_type(), current),
            replacement.to_vec(),
        )
        .to_canonical_bytes()
        .map_err(echo("invocation"))?;
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: self.head },
            invocation,
        )
        .map_err(echo("action envelope"))?;
        Ok(self
            .host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .map_err(echo("durable submission"))?
            .submission_id)
    }

    /// Runs one scheduler tick and returns how many steps it ran.
    ///
    /// # Errors
    ///
    /// Returns the Echo error from `tick_once`.
    pub fn tick(&mut self) -> Result<usize, EditHostError> {
        Ok(self.host.tick_once().map_err(echo("tick_once"))?.len())
    }

    /// The atom bytes the worldline holds now.
    pub fn atom(&self) -> Option<Vec<u8>> {
        let node = target();
        let state = self
            .host
            .runtime()
            .worldlines()
            .get(&self.head.worldline_id)?
            .state();
        match state
            .store(&node.warp_id)?
            .node_attachment(&node.local_id)?
        {
            AttachmentValue::Atom(atom) if atom.type_id == atom_type() => Some(atom.bytes.to_vec()),
            _ => None,
        }
    }

    /// Echo's outcome for `submission`.
    pub fn outcome(&self, submission: &[u8; 32]) -> Outcome {
        match self.host.echo_operation_action_outcome_v1(submission) {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => Outcome::Committed(Receipt {
                posture: match receipt.terminal_posture() {
                    EchoOperationTerminalPostureV1::Committed => "committed".to_owned(),
                    other => format!("{other:?}").to_lowercase(),
                },
                commit_id: hex(&receipt.commit_id()),
                state_root_before: hex(&receipt.state_root_before()),
                state_root_after: hex(&receipt.state_root_after()),
                worldline_tick_after: receipt.worldline_tick_after().as_u64(),
            }),
            Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) => {
                Outcome::Obstructed(format!("{:?}", obstruction.kind()))
            }
            Some(_) => Outcome::Unresolved("other".to_owned()),
            None => Outcome::Unresolved("pending".to_owned()),
        }
    }

    /// Echo's current worldline tick and committed history length.
    ///
    /// # Errors
    ///
    /// Returns the Echo error for a missing worldline or history.
    pub fn position(&self) -> Result<(u64, u64), EditHostError> {
        let worldline = self.head.worldline_id;
        let frontier = self
            .host
            .runtime()
            .worldlines()
            .get(&worldline)
            .ok_or_else(|| EditHostError::Echo("the worldline is missing".to_owned()))?;
        let len = self
            .host
            .provenance()
            .len(worldline)
            .map_err(echo("history length"))?;
        Ok((frontier.state().current_tick().as_u64(), len))
    }
}

/// Opens a host over `before`, commits a change to `after` through one
/// scheduler tick, and returns the receipt and the atom Echo then holds.
///
/// # Errors
///
/// Returns the failing host step, or an error if the tick did not commit.
pub fn commit_one_edit(before: &[u8], after: &[u8]) -> Result<(Receipt, Vec<u8>), EditHostError> {
    let mut host = EditHost::open(before)?;
    let submission = host.submit(before, after)?;
    host.tick()?;
    match host.outcome(&submission) {
        Outcome::Committed(receipt) => Ok((receipt, host.atom().unwrap_or_default())),
        Outcome::Obstructed(kind) => Err(EditHostError::Echo(format!("obstructed: {kind}"))),
        Outcome::Unresolved(state) => Err(EditHostError::Echo(format!("unresolved: {state}"))),
    }
}

/// How many bases (a text digest at a worldline tick) a session keeps, so a
/// stale proposal is recognised as stale. A refusal advances the worldline, so
/// it adds a basis too; once more than this many have passed, the oldest are
/// dropped and a proposal on one gets `unknown_basis` instead of `stale_basis`.
const RETAINED_VERSIONS: usize = 64;

/// Why a proposed edit or read was not carried out. The text is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The basis names no text this session has held (or it was dropped).
    UnknownBasis,
    /// The basis is not the current head: Echo's compare refused changed
    /// text, or the host saw the same text at an earlier worldline tick.
    StaleBasis(String),
    /// The range is reversed, past the end, or splits a character.
    BadRange {
        /// Range start in bytes.
        start: usize,
        /// Range end in bytes.
        end: usize,
        /// The text length in bytes.
        len: usize,
    },
    /// An offset or limit was not a whole number within `0..=u32::MAX`.
    BadOffset,
    /// The edit would make the text larger than [`MAX_TEXT_BYTES`].
    TooLarge {
        /// The resulting length in bytes.
        len: usize,
    },
    /// Echo failed a step for a reason other than a stale basis.
    Echo(String),
}

impl Refusal {
    /// A stable machine-readable kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::UnknownBasis => "unknown_basis",
            Self::StaleBasis(_) => "stale_basis",
            Self::BadRange { .. } | Self::BadOffset => "bad_range",
            Self::TooLarge { .. } => "too_large",
            Self::Echo(_) => "echo",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadOffset => {
                f.write_str("an offset or limit is not a whole number within 0..=4294967295")
            }
            Self::UnknownBasis => f.write_str("the basis names no text this session has held"),
            Self::StaleBasis(detail) => write!(f, "stale basis refused: {detail}"),
            Self::BadRange { start, end, len } => {
                write!(
                    f,
                    "range {start}..{end} is invalid for a text of {len} bytes"
                )
            }
            Self::TooLarge { len } => {
                write!(f, "text of {len} bytes exceeds {MAX_TEXT_BYTES} bytes")
            }
            Self::Echo(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Refusal {}

/// The observed head an edit is proposed against: the text's digest and the
/// worldline tick at which Echo held it. The tick is what separates a text the
/// document has returned to (A, B, A) from the one the proposer saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    /// Hex digest of the whole text.
    pub digest: String,
    /// Echo's worldline tick when it held that text.
    pub worldline_tick: u64,
}

/// A committed edit: Echo's receipt and the text identities around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    /// Echo's receipt facts for the commit.
    pub receipt: Receipt,
    /// The basis the edit was proposed against.
    pub basis_before: Basis,
    /// The basis after the edit: the head to propose against next.
    pub basis_after: Basis,
    /// Edit range start in bytes of the earlier text.
    pub start: usize,
    /// Edit range end in bytes of the earlier text.
    pub end: usize,
    /// Length of the inserted bytes.
    pub inserted: usize,
}

/// What a bounded read returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// The observed head Echo holds: the basis for the next edit.
    pub basis: Basis,
    /// The requested window, ending on a character boundary.
    pub text: String,
    /// Window start in bytes.
    pub offset: usize,
    /// Whether the window ends before the end of the text.
    pub truncated: bool,
    /// The whole text's length in bytes.
    pub total_len: usize,
}

/// A text held by Echo, edited by proposals. The session holds no text
/// authority: every view is read from the atom Echo holds, and every change
/// is committed by Echo's compare-and-set through `tick_once`.
pub struct EditSession {
    host: EditHost,
    /// Recently held texts by basis, so a stale proposal reaches Echo.
    versions: Vec<(Basis, Vec<u8>)>,
    history: Vec<Committed>,
}

fn basis_of(bytes: &[u8]) -> String {
    hex(&echo_operation_atom_value_digest_v1(atom_type(), bytes))
}

impl EditSession {
    /// Opens a session over `text`.
    ///
    /// # Errors
    ///
    /// Returns the host error for oversized text or a failed Echo step.
    pub fn open(text: &str) -> Result<Self, EditHostError> {
        let host = EditHost::open(text.as_bytes())?;
        let held = host.atom().unwrap_or_default();
        let mut session = Self {
            versions: Vec::new(),
            host,
            history: Vec::new(),
        };
        let basis = session.current_basis(&held)?;
        session.versions.push((basis, held));
        Ok(session)
    }

    fn current_basis(&self, held: &[u8]) -> Result<Basis, EditHostError> {
        Ok(Basis {
            digest: basis_of(held),
            worldline_tick: self.host.position()?.0,
        })
    }

    /// Keeps the head Echo holds now, so the next read's basis is accepted.
    /// A tick advances the worldline even when it settles a refusal.
    fn remember_head(&mut self) -> Result<(), EditHostError> {
        let held = self.held();
        let basis = self.current_basis(&held)?;
        if !self.versions.iter().any(|(known, _)| *known == basis) {
            if self.versions.len() == RETAINED_VERSIONS {
                self.versions.remove(0);
            }
            self.versions.push((basis, held));
        }
        Ok(())
    }

    fn held(&self) -> Vec<u8> {
        self.host.atom().unwrap_or_default()
    }

    /// Reads up to `limit` bytes of the text Echo holds from `offset`.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadRange`] when `offset` is past the end or inside a
    /// character.
    pub fn read(&self, offset: usize, limit: usize) -> Result<View, Refusal> {
        let held = self.held();
        let text = String::from_utf8_lossy(&held);
        let total_len = held.len();
        let bad = Refusal::BadRange {
            start: offset,
            end: offset.saturating_add(limit),
            len: total_len,
        };
        if offset > total_len || !text.is_char_boundary(offset) {
            return Err(bad);
        }
        let mut end = offset.saturating_add(limit).min(total_len);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Ok(View {
            basis: self
                .current_basis(&held)
                .map_err(|error| Refusal::Echo(error.to_string()))?,
            text: text[offset..end].to_owned(),
            offset,
            truncated: end < total_len,
            total_len,
        })
    }

    /// Proposes replacing bytes `start..end` of the text named by `basis`
    /// with `replacement`. Echo compares the basis text against what it holds
    /// and commits through one scheduler tick, or refuses.
    ///
    /// # Errors
    ///
    /// A [`Refusal`]; the text is unchanged.
    pub fn propose(
        &mut self,
        basis: &Basis,
        start: usize,
        end: usize,
        replacement: &str,
    ) -> Result<Committed, Refusal> {
        let base = self
            .versions
            .iter()
            .find(|(known, _)| known == basis)
            .map(|(_, bytes)| bytes.clone())
            .ok_or(Refusal::UnknownBasis)?;
        let text = String::from_utf8_lossy(&base).into_owned();
        if start > end
            || end > base.len()
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            return Err(Refusal::BadRange {
                start,
                end,
                len: base.len(),
            });
        }
        let resulting = base.len() - (end - start) + replacement.len();
        if resulting > MAX_TEXT_BYTES {
            return Err(Refusal::TooLarge { len: resulting });
        }
        let mut next = Vec::with_capacity(resulting);
        next.extend_from_slice(&base[..start]);
        next.extend_from_slice(replacement.as_bytes());
        next.extend_from_slice(&base[end..]);

        let current = self
            .current_basis(&self.held())
            .map_err(|error| Refusal::Echo(error.to_string()))?;
        let stale = current != *basis;
        if stale && current.digest == basis.digest {
            // The same text, held at an earlier tick: the document changed
            // and came back. Echo's operation compares content only, so the
            // host refuses on the observed tick.
            return Err(Refusal::StaleBasis(format!(
                "the document moved from worldline tick {} to {} since this basis",
                basis.worldline_tick, current.worldline_tick
            )));
        }
        let submission = self
            .host
            .submit(&base, &next)
            .map_err(|error| Refusal::Echo(error.to_string()))?;
        self.host
            .tick()
            .map_err(|error| Refusal::Echo(error.to_string()))?;
        let outcome = self.host.outcome(&submission);
        let head = self.remember_head();
        let committed_but = |error: &EditHostError| {
            Refusal::Echo(format!(
                "the edit committed but the new head could not be read: {error}"
            ))
        };
        match outcome {
            Outcome::Committed(receipt) => {
                head.as_ref().map_err(committed_but)?;
                let held = self.held();
                let committed = Committed {
                    receipt,
                    basis_before: basis.clone(),
                    basis_after: self.current_basis(&held).map_err(|e| committed_but(&e))?,
                    start,
                    end,
                    inserted: replacement.len(),
                };
                self.history.push(committed.clone());
                Ok(committed)
            }
            _ if head.is_err() => Err(Refusal::Echo(
                head.err()
                    .map(|error| error.to_string())
                    .unwrap_or_default(),
            )),
            // Echo's own compare reports a basis that is not the current
            // text as a precondition mismatch.
            Outcome::Obstructed(kind) if stale && kind == "PreconditionMismatch" => {
                Err(Refusal::StaleBasis(format!("obstructed: {kind}")))
            }
            Outcome::Obstructed(kind) => Err(Refusal::Echo(format!("obstructed: {kind}"))),
            Outcome::Unresolved(state) => Err(Refusal::Echo(format!(
                "unresolved after the tick ({state}); the submission may still be queued"
            ))),
        }
    }

    /// The receipts of every edit this session committed, oldest first.
    pub fn history(&self) -> &[Committed] {
        &self.history
    }

    /// Echo's worldline tick and committed history length, for cross-checks.
    ///
    /// # Errors
    ///
    /// Returns the host error for a missing worldline or history.
    pub fn position(&self) -> Result<(u64, u64), EditHostError> {
        self.host.position()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn one_tick_commits_and_the_atom_changes() {
        let (receipt, atom) = commit_one_edit(b"before", b"after").expect("commit");
        assert_eq!(receipt.posture, "committed");
        assert_eq!(atom, b"after");
        assert_ne!(receipt.state_root_before, receipt.state_root_after);
        assert_eq!(receipt.worldline_tick_after, 1);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod session_tests {
    use super::*;

    fn session(text: &str) -> EditSession {
        EditSession::open(text).expect("open")
    }

    #[test]
    fn an_edit_commits_and_reads_back_with_a_new_basis() {
        let mut s = session("fn main() {}\n");
        let basis = s.read(0, 1024).expect("read").basis;
        let done = s.propose(&basis, 3, 7, "start").expect("commit");
        assert_eq!(done.receipt.posture, "committed");
        assert_ne!(done.basis_after, basis);
        let view = s.read(0, 1024).expect("read");
        assert_eq!(view.text, "fn start() {}\n");
        assert_eq!(view.basis, done.basis_after);
        assert!(!view.truncated);
    }

    #[test]
    fn a_stale_basis_is_refused_by_echo_and_the_text_is_unchanged() {
        let mut s = session("abc");
        let stale = s.read(0, 16).expect("read").basis;
        s.propose(&stale, 0, 0, "x").expect("first");
        let refusal = s.propose(&stale, 0, 0, "y").expect_err("stale");
        assert!(matches!(refusal, Refusal::StaleBasis(_)), "{refusal:?}");
        assert_eq!(s.read(0, 16).expect("read").text, "xabc");
        assert_eq!(s.history().len(), 1);
    }

    #[test]
    fn an_unknown_basis_a_bad_range_and_an_oversized_edit_are_refused() {
        let mut s = session("héllo");
        let basis = s.read(0, 16).expect("read").basis;
        assert!(matches!(
            s.propose(
                &Basis {
                    digest: "0".repeat(64),
                    worldline_tick: 0
                },
                0,
                0,
                "x"
            ),
            Err(Refusal::UnknownBasis)
        ));
        assert!(matches!(
            s.propose(&basis, 3, 2, "x"),
            Err(Refusal::BadRange { .. })
        ));
        assert!(matches!(
            s.propose(&basis, 0, 99, "x"),
            Err(Refusal::BadRange { .. })
        ));
        // Byte 2 is inside the two-byte "é".
        assert!(matches!(
            s.propose(&basis, 2, 3, "x"),
            Err(Refusal::BadRange { .. })
        ));
        let big = "z".repeat(MAX_TEXT_BYTES + 1);
        assert!(matches!(
            s.propose(&basis, 0, 0, &big),
            Err(Refusal::TooLarge { .. })
        ));
        assert_eq!(s.read(0, 16).expect("read").text, "héllo");
        assert!(s.history().is_empty());
    }

    #[test]
    fn a_bounded_read_truncates_on_a_character_boundary() {
        let s = session("aé€z");
        let view = s.read(0, 2).expect("read");
        assert_eq!(view.text, "a");
        assert!(view.truncated);
        assert_eq!(view.total_len, 7);
        let tail = s.read(1, 64).expect("read");
        assert_eq!(tail.text, "é€z");
        assert!(matches!(s.read(2, 4), Err(Refusal::BadRange { .. })));
    }

    #[test]
    fn history_lists_every_committed_receipt_in_order() {
        let mut s = session("a");
        for ch in ["b", "c"] {
            let basis = s.read(0, 8).expect("read").basis;
            s.propose(&basis, 0, 0, ch).expect("commit");
        }
        let history = s.history();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].receipt.worldline_tick_after, 1);
        assert_eq!(history[1].receipt.worldline_tick_after, 2);
        assert_eq!(history[0].basis_after, history[1].basis_before);
        assert_eq!(s.read(0, 8).expect("read").text, "cba");
    }

    #[test]
    fn a_proposal_on_a_text_the_document_returned_to_is_stale() {
        // A, then B, then A again: the digest matches but the state moved.
        let mut s = session("A");
        let first_a = s.read(0, 8).expect("read").basis;
        assert_eq!(first_a.worldline_tick, 0);
        s.propose(&first_a, 0, 1, "B").expect("to B");
        let b = s.read(0, 8).expect("read").basis;
        s.propose(&b, 0, 1, "A").expect("back to A");
        let second_a = s.read(0, 8).expect("read").basis;
        assert_eq!(second_a.digest, first_a.digest);
        assert_eq!(second_a.worldline_tick, 2);
        let refusal = s.propose(&first_a, 0, 1, "Z").expect_err("ABA");
        assert!(matches!(refusal, Refusal::StaleBasis(_)), "{refusal:?}");
        assert_eq!(s.read(0, 8).expect("read").text, "A");
        assert_eq!(s.history().len(), 2);
        // The current observed head still commits.
        s.propose(&second_a, 0, 1, "Z").expect("current head");
    }

    #[test]
    fn refusals_advance_the_worldline_and_the_oldest_bases_are_dropped() {
        let mut s = session("abc");
        let first = s.read(0, 16).expect("read").basis;
        let second = s.propose(&first, 0, 0, "x").expect("commit").basis_after;
        for _ in 0..RETAINED_VERSIONS {
            s.propose(&first, 0, 0, "y").expect_err("stale");
        }
        // The original basis aged out: still a refusal, but no longer
        // recognised as stale. The current head keeps working.
        assert!(matches!(
            s.propose(&first, 0, 0, "y"),
            Err(Refusal::UnknownBasis)
        ));
        let head = s.read(0, 16).expect("read").basis;
        assert_ne!(head, second);
        s.propose(&head, 0, 0, "z").expect("head");
    }

    #[test]
    fn the_session_still_edits_after_echo_refuses_a_stale_proposal() {
        let mut s = session("abc");
        let stale = s.read(0, 16).expect("read").basis;
        s.propose(&stale, 0, 0, "x").expect("first");
        s.propose(&stale, 0, 0, "y").expect_err("stale");
        // A refusal may itself advance the worldline; the head read next
        // must still be a basis the session accepts.
        let head = s.read(0, 16).expect("read").basis;
        s.propose(&head, 0, 0, "z").expect("edit after a refusal");
        assert_eq!(s.read(0, 16).expect("read").text, "zxabc");
    }
}
