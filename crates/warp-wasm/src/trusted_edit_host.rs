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
