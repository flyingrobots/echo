// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Characterization of the two fixed operations' preparation, batch
//! settlement and recovery.
//!
//! Oracle: change detection. Every pinned digest below was captured from the
//! unchanged code at `origin/main` `de5c1e80`, before preparation moved behind
//! the common evaluator (flyingrobots/echo#1043). They are not specified
//! values; they pin the existing fixed-operation behaviour byte for byte, so
//! that refactoring the preparation cannot change an outcome, a receipt, an
//! identity or the order of outcomes without failing here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::*;
use std::fmt::Write as _;

pub(super) const NODE_TYPE: &str = "characterization-node";
pub(super) const ATOM_TYPE: &str = "characterization-atom";
const CAS_COORDINATE: &str = "echo.fixture.Characterization.CompareAndSet.v1";
const CREATE_COORDINATE: &str = "echo.fixture.Characterization.CreateIfAbsent.v1";

pub(super) fn digest(byte: u8) -> Hash {
    [byte; 32]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub(super) fn package_budget() -> EchoOperationBudgetV1 {
    EchoOperationBudgetV1::new(16, 4_096, 4_096)
}

fn install(
    coordinate: &str,
    program: EchoOperationProgram,
    profile: Hash,
) -> InstalledEchoOperation {
    let authority_profile = digest(91);
    let package = ExecutableOperationPackage::new(
        coordinate,
        "echo.fixture.Characterization.Obstruction/v1",
        EchoOperationSemanticClosure::new(
            digest(92),
            digest(93),
            digest(94),
            digest(95),
            "echo.fixture.CharacterizationSchema.v1",
            digest(96),
            "echo.fixture.CharacterizationLawpack.v1",
            digest(97),
        ),
        profile,
        authority_profile,
        package_budget(),
        program,
    );
    let package_bytes = package.to_canonical_bytes().expect("package encodes");
    let package_id = echo_operation_package_id_v1(&package_bytes);
    installed_from_admitted(
        admit_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                coordinate,
                authority_profile,
                package_budget(),
            ),
            package_bytes,
        )
        .expect("package admits"),
    )
}

pub(super) fn compare_and_set_installation() -> InstalledEchoOperation {
    install(
        CAS_COORDINATE,
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            crate::make_type_id(NODE_TYPE),
            crate::make_type_id(ATOM_TYPE),
            16,
        ),
        echo_operation_target_profile_identity_v1(),
    )
}

pub(super) fn create_installation() -> InstalledEchoOperation {
    install(
        CREATE_COORDINATE,
        EchoOperationProgram::anchored_node_attachment_create_if_absent(
            crate::make_type_id(NODE_TYPE),
            crate::make_type_id(ATOM_TYPE),
            16,
        ),
        echo_operation_create_if_absent_target_profile_identity_v1(),
    )
}

pub(super) fn warp() -> crate::WarpId {
    crate::make_warp_id("characterization-warp")
}

pub(super) fn node(label: &str) -> NodeKey {
    NodeKey {
        warp_id: warp(),
        local_id: crate::make_node_id(label),
    }
}

/// A one-warp state holding `existing` nodes, each with an atom `before`.
pub(super) fn state_with(existing: &[NodeKey]) -> WorldlineState {
    let root_node = crate::make_node_id("characterization-root");
    let mut store = crate::GraphStore::new(warp());
    store.insert_node(
        root_node,
        NodeRecord {
            ty: crate::make_type_id("characterization-root-type"),
        },
    );
    for key in existing {
        store.insert_node(
            key.local_id,
            NodeRecord {
                ty: crate::make_type_id(NODE_TYPE),
            },
        );
        store.set_node_attachment(
            key.local_id,
            Some(AttachmentValue::Atom(AtomPayload::new(
                crate::make_type_id(ATOM_TYPE),
                Bytes::from_static(b"before"),
            ))),
        );
    }
    let mut warp_state = crate::WarpState::new();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id: warp(),
            root_node,
            parent: None,
        },
        store,
    );
    WorldlineState::new(
        warp_state,
        NodeKey {
            warp_id: warp(),
            local_id: root_node,
        },
    )
    .expect("fixture state is lawful")
}

pub(super) fn writer_head() -> WriterHeadKey {
    WriterHeadKey {
        worldline_id: crate::WorldlineId::from_bytes(digest(81)),
        head_id: crate::HeadId::from_bytes(digest(82)),
    }
}

pub(super) fn basis(
    state: &WorldlineState,
    application: EchoOperationApplicationBasisV1,
) -> EchoOperationEvaluationBasisV1 {
    EchoOperationEvaluationBasisV1::new(
        writer_head(),
        WorldlineTick::ZERO,
        None,
        state.state_root(),
        digest(83),
        application,
    )
}

pub(super) fn policy(installed: &InstalledEchoOperation) -> EchoOperationInvocationAdmissionPolicy {
    EchoOperationInvocationAdmissionPolicy::new(
        installed.authority_profile_identity,
        digest(84),
        package_budget(),
    )
}

pub(super) fn compare_and_set_invocation(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
    target: NodeKey,
    expected: &[u8],
    replacement: &[u8],
    budget: EchoOperationBudgetV1,
) -> EchoOperationInvocation {
    let atom = crate::make_type_id(ATOM_TYPE);
    EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        CAS_COORDINATE,
        basis(
            state,
            echo_operation_anchored_node_application_basis_v1(target, atom, b"before"),
        ),
        digest(84),
        budget,
        target,
        echo_operation_atom_value_digest_v1(atom, expected),
        replacement.to_vec(),
    )
}

pub(super) fn create_invocation(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
    target: NodeKey,
    replacement: &[u8],
    budget: EchoOperationBudgetV1,
) -> EchoOperationInvocation {
    EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        CREATE_COORDINATE,
        basis(
            state,
            echo_operation_anchored_node_absent_application_basis_v1(target),
        ),
        digest(84),
        budget,
        target,
        replacement.to_vec(),
    )
}

pub(super) fn prepare(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    admission_state: &WorldlineState,
    evaluation_state: &WorldlineState,
) -> EchoOperationPreparationV1 {
    let authority = EchoOperationEvaluationAuthorityV1::new();
    let admitted = admit_invocation_v1(
        Some(installed),
        policy(installed),
        &invocation.to_canonical_bytes().expect("invocation encodes"),
        invocation.evaluation_basis,
        admission_state,
        authority.clone(),
        None,
    )
    .expect("fixture invocation admits");
    prepare_operation_v1(
        Some(installed),
        admitted,
        invocation.evaluation_basis,
        evaluation_state,
        crate::POLICY_ID_NO_POLICY_V0,
        &authority,
        false,
    )
}

fn render_preparation(label: &str, preparation: &EchoOperationPreparationV1) -> String {
    match preparation {
        EchoOperationPreparationV1::Prepared(prepared) => format!(
            "{label}: prepared preparation={} evaluation={} result={} patch={} declared={} actual={} consumed={:?}\n",
            hex(&prepared.preparation_id().as_hash()),
            hex(&prepared.private_evaluation_id().as_hash()),
            hex(&prepared.result_id().as_hash()),
            hex(&prepared.prepared_patch_digest()),
            hex(&prepared.declared_footprint_digest()),
            hex(&prepared.actual_footprint_digest()),
            prepared.consumed_budget(),
        ),
        EchoOperationPreparationV1::Obstructed(obstruction) => {
            format!("{label}: obstructed {:?}\n", obstruction.kind())
        }
        EchoOperationPreparationV1::Void(_) => format!("{label}: void\n"),
        EchoOperationPreparationV1::Effect(_) => format!("{label}: effect\n"),
        EchoOperationPreparationV1::Violated(violator) => {
            format!("{label}: violated {:?}\n", violator.obstruction.kind())
        }
        EchoOperationPreparationV1::BoundedRead(prepared) => {
            format!("{label}: bounded read {:?}\n", prepared.arm())
        }
    }
}

/// Every fixed-operation preparation outcome reachable from an admitted
/// invocation in this fixture, one line each.
fn render_preparations() -> String {
    let cas = compare_and_set_installation();
    let create = create_installation();
    let present = node("present");
    let absent = node("absent");
    let state = state_with(&[present]);
    let budget = package_budget();
    let mut out = String::new();

    let commit = compare_and_set_invocation(&cas, &state, present, b"before", b"after", budget);
    out += &render_preparation("cas commits", &prepare(&cas, &commit, &state, &state));
    let mismatch = compare_and_set_invocation(&cas, &state, present, b"other", b"after", budget);
    out += &render_preparation(
        "cas precondition mismatch",
        &prepare(&cas, &mismatch, &state, &state),
    );
    let too_large = compare_and_set_invocation(&cas, &state, present, b"before", &[7; 17], budget);
    out += &render_preparation(
        "cas replacement too large",
        &prepare(&cas, &too_large, &state, &state),
    );
    let starved = compare_and_set_invocation(
        &cas,
        &state,
        present,
        b"before",
        b"after",
        EchoOperationBudgetV1::new(4, 4_096, 36),
    );
    out += &render_preparation(
        "cas budget exceeded",
        &prepare(&cas, &starved, &state, &state),
    );
    // Admitted against one state, evaluated against another with the same
    // basis value: the graph preconditions are reached only this way.
    let emptied = state_with(&[]);
    out += &render_preparation(
        "cas node missing",
        &prepare(&cas, &commit, &state, &emptied),
    );

    let empty = state_with(&[]);
    let created = create_invocation(&create, &empty, absent, b"created", budget);
    out += &render_preparation(
        "create commits",
        &prepare(&create, &created, &empty, &empty),
    );
    let occupied = state_with(&[absent]);
    out += &render_preparation(
        "create precondition mismatch",
        &prepare(&create, &created, &empty, &occupied),
    );
    let starved_create = create_invocation(
        &create,
        &empty,
        absent,
        b"created",
        EchoOperationBudgetV1::new(3, 64, 64),
    );
    out += &render_preparation(
        "create budget exceeded",
        &prepare(&create, &starved_create, &empty, &empty),
    );
    out
}

/// A mixed batch of both kinds, settled by the scheduler's batch commit, with
/// each outcome in ingress order.
pub(super) fn render_batch() -> String {
    let cas = compare_and_set_installation();
    let create = create_installation();
    let present = node("present");
    let absent = node("absent");
    let state = state_with(&[present]);
    let budget = package_budget();
    let commit = compare_and_set_invocation(&cas, &state, present, b"before", b"after", budget);
    let mismatch = compare_and_set_invocation(&cas, &state, present, b"other", b"x", budget);
    let created = create_invocation(&create, &state, absent, b"created", budget);
    render_batch_of(
        state,
        vec![
            (&cas, commit, present),
            (&cas, mismatch, present),
            (&create, created, absent),
        ],
    )
}

/// A fixed-only batch in which the second write of one node conflicts with
/// the first (ruling C021 rule 5: fixed-only batches are unchanged).
pub(super) fn render_conflict_batch() -> String {
    let cas = compare_and_set_installation();
    let create = create_installation();
    let present = node("present");
    let absent = node("absent");
    let state = state_with(&[present]);
    let budget = package_budget();
    let first = compare_and_set_invocation(&cas, &state, present, b"before", b"after", budget);
    let second = compare_and_set_invocation(&cas, &state, present, b"before", b"later", budget);
    let created = create_invocation(&create, &state, absent, b"created", budget);
    render_batch_of(
        state,
        vec![
            (&cas, first, present),
            (&cas, second, present),
            (&create, created, absent),
        ],
    )
}

fn render_batch_of(
    mut state: WorldlineState,
    candidates: Vec<(&InstalledEchoOperation, EchoOperationInvocation, NodeKey)>,
) -> String {
    let preparations = candidates
        .into_iter()
        .enumerate()
        .map(|(ordinal, (installed, invocation, scope))| {
            let ordinal = u8::try_from(ordinal).expect("three candidates");
            SchedulerEchoOperationCandidateV1 {
                submission_id: digest(100 + ordinal),
                ingress_id: digest(110 + ordinal),
                scope,
                rule_id: installed.installed_operation_id().as_hash(),
                preparation: prepare(installed, &invocation, &state, &state),
            }
        })
        .collect();
    let state_root_before = state.state_root();
    let material = settlement::settle_action_batch_v1(
        preparations,
        writer_head(),
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        false,
    )
    .expect("mixed batch commits")
    .into_commit()
    .expect("a fixed-only unit commits");
    let mut out = format!(
        "batch: commit={} state_root={} tick_receipt={} patch={}\n",
        hex(&material.snapshot.hash),
        hex(&material.snapshot.state_root),
        hex(&material.tick_receipt.digest()),
        hex(&material.patch.digest()),
    );
    for (submission, outcome) in &material.outcomes {
        let line = match outcome {
            EchoOperationActionOutcomeV1::Committed(receipt) => format!(
                "committed receipt_bytes={} at {:?}",
                hex(
                    blake3::hash(&receipt.to_canonical_bytes().expect("receipt encodes"))
                        .as_bytes()
                ),
                receipt.decision_coordinate()
            ),
            EchoOperationActionOutcomeV1::Obstructed(obstruction) => format!(
                "obstructed {:?} at {:?}",
                obstruction.kind(),
                obstruction.decision_coordinate()
            ),
            EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                if conflict.blocked_by().is_empty() {
                    "conflict".to_owned()
                } else {
                    format!(
                        "conflict blocked_by={:?} preparation={}",
                        conflict.blocked_by(),
                        hex(&conflict.preparation_id().as_hash())
                    )
                }
            }
            EchoOperationActionOutcomeV1::BoundedRead(_) => "bounded read".to_owned(),
            EchoOperationActionOutcomeV1::Violated(_) => "violated".to_owned(),
            EchoOperationActionOutcomeV1::Effect(_) => "effect".to_owned(),
        };
        let _ = writeln!(out, "  {}: {line}", hex(&submission[..1]));
    }
    out
}

const PINNED_PREPARATIONS: &str = r"cas commits: prepared preparation=9f2f447dd321df221a30fde8835b8e8b48d6438ca65956dbae326566cb034a5e evaluation=4fd97fe11f02740aa6c00c952c624bce2d84f83b5af905697e3c7a8110d8e51a result=94698070f1748408c5208e1aa8f3b5d25141fd5f008e583248268381fa3e76c2 patch=308f1e277ef36544f2c00aaa4664661ba25590eed4f8f4d166f58f174ad5ac48 declared=c7caddfc12f9883aec8f53d8449e5748d4833db3cbaa0ed084a4c246aab00356 actual=c7caddfc12f9883aec8f53d8449e5748d4833db3cbaa0ed084a4c246aab00356 consumed=EchoOperationBudgetV1 { steps: 4, read_bytes: 70, write_bytes: 37 }
cas precondition mismatch: obstructed PreconditionMismatch
cas replacement too large: obstructed ReplacementTooLarge
cas budget exceeded: obstructed BudgetExceeded
cas node missing: obstructed NodeMissing
create commits: prepared preparation=d63eda3f6889beb0f54978b13cc36ef2d695c8e974d62cbf8f2f06f67c6a4193 evaluation=cc177384b428cd0ab191c061191818e38bb81aae3fd894b23c1eec87d78f11c6 result=c9997bf4d713a5903b4624a216444e74fcaf0366631bae1f422c22fd4ad0b207 patch=5bd05ca4338c8ceb0cb0e476e355c2e8b8c5962166dc08eba55f02ba3aea2333 declared=9270aef82f3bb16792b06cb92d2c76ee986f2955ec989a38ad0aa90a65030d7e actual=9270aef82f3bb16792b06cb92d2c76ee986f2955ec989a38ad0aa90a65030d7e consumed=EchoOperationBudgetV1 { steps: 3, read_bytes: 64, write_bytes: 71 }
create precondition mismatch: obstructed PreconditionMismatch
create budget exceeded: obstructed BudgetExceeded
";
pub(super) const PINNED_BATCH: &str = r"batch: commit=7e05524ffdd11cb5f59ade079850b9bddfd0bbe570ef2f87f1c61a45ef836d07 state_root=98f36e538036c5590f1b05eba5eb01891a28edba7e1f785de31d2ef1e695bed7 tick_receipt=10899e1ece93281ce064f30014f8d6e526965ba3ecf6a4027e90edb062b00256 patch=a3df20ec400305de310d497237ebd754ce3dd91bfbf6804b4b95900c5b482862
  64: committed receipt_bytes=248265597a07a69fd15119729fe5c711abfcd7402ee7d39449bdd0693ce48703 at Some(EchoOperationActionDecisionCoordinateV1 { writer_head: WriterHeadKey { worldline_id: WorldlineId([81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81]), head_id: HeadId([82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82]) }, worldline_tick_after: WorldlineTick(1), commit_global_tick: GlobalTick(1), commit_id: [126, 5, 82, 79, 253, 209, 28, 181, 245, 154, 222, 7, 152, 80, 185, 189, 223, 208, 187, 229, 112, 239, 47, 135, 241, 198, 26, 69, 239, 131, 109, 7], tick_receipt_digest: [16, 137, 158, 30, 206, 147, 40, 28, 224, 100, 243, 0, 20, 248, 214, 229, 38, 150, 91, 163, 236, 246, 164, 2, 126, 144, 237, 176, 98, 176, 2, 86], member_index: 0 })
  65: obstructed PreconditionMismatch at Some(EchoOperationActionDecisionCoordinateV1 { writer_head: WriterHeadKey { worldline_id: WorldlineId([81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81]), head_id: HeadId([82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82]) }, worldline_tick_after: WorldlineTick(1), commit_global_tick: GlobalTick(1), commit_id: [126, 5, 82, 79, 253, 209, 28, 181, 245, 154, 222, 7, 152, 80, 185, 189, 223, 208, 187, 229, 112, 239, 47, 135, 241, 198, 26, 69, 239, 131, 109, 7], tick_receipt_digest: [16, 137, 158, 30, 206, 147, 40, 28, 224, 100, 243, 0, 20, 248, 214, 229, 38, 150, 91, 163, 236, 246, 164, 2, 126, 144, 237, 176, 98, 176, 2, 86], member_index: 1 })
  66: committed receipt_bytes=3d5df9fd69f0eab2acee3e57f4a05dfd89bcd0d945922d908328e15284a759bc at Some(EchoOperationActionDecisionCoordinateV1 { writer_head: WriterHeadKey { worldline_id: WorldlineId([81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81]), head_id: HeadId([82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82]) }, worldline_tick_after: WorldlineTick(1), commit_global_tick: GlobalTick(1), commit_id: [126, 5, 82, 79, 253, 209, 28, 181, 245, 154, 222, 7, 152, 80, 185, 189, 223, 208, 187, 229, 112, 239, 47, 135, 241, 198, 26, 69, 239, 131, 109, 7], tick_receipt_digest: [16, 137, 158, 30, 206, 147, 40, 28, 224, 100, 243, 0, 20, 248, 214, 229, 38, 150, 91, 163, 236, 246, 164, 2, 126, 144, 237, 176, 98, 176, 2, 86], member_index: 2 })
";

pub(super) const PINNED_CONFLICT_BATCH: &str = r"batch: commit=777655d83c293a20c93159c08e23fb4e94cdef76e79b8203d5955edd56d8af1e state_root=98f36e538036c5590f1b05eba5eb01891a28edba7e1f785de31d2ef1e695bed7 tick_receipt=8a35b9c66a3e1d4f429fb762fe803d93b1db6be766512446d1c77fd79d0552f2 patch=a3df20ec400305de310d497237ebd754ce3dd91bfbf6804b4b95900c5b482862
  64: committed receipt_bytes=015a1af0c0234bb24e01d25d439a6eb4d2673ac94874058a08f28dcf02e6525a at Some(EchoOperationActionDecisionCoordinateV1 { writer_head: WriterHeadKey { worldline_id: WorldlineId([81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81]), head_id: HeadId([82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82]) }, worldline_tick_after: WorldlineTick(1), commit_global_tick: GlobalTick(1), commit_id: [119, 118, 85, 216, 60, 41, 58, 32, 201, 49, 89, 192, 142, 35, 251, 78, 148, 205, 239, 118, 231, 155, 130, 3, 213, 149, 94, 221, 86, 216, 175, 30], tick_receipt_digest: [138, 53, 185, 198, 106, 62, 29, 79, 66, 159, 183, 98, 254, 128, 61, 147, 177, 219, 107, 231, 102, 81, 36, 70, 209, 199, 127, 215, 157, 5, 82, 242], member_index: 0 })
  65: conflict blocked_by=[0] preparation=d3938c3c99d4d4d6ced9d1f0224305a1baee8baca229461b4cab1b809bda9288
  66: committed receipt_bytes=74f48d7f6326acd2392baddf00acbd25744d792ba77df7bcf977ce73e4364ebf at Some(EchoOperationActionDecisionCoordinateV1 { writer_head: WriterHeadKey { worldline_id: WorldlineId([81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81]), head_id: HeadId([82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82, 82]) }, worldline_tick_after: WorldlineTick(1), commit_global_tick: GlobalTick(1), commit_id: [119, 118, 85, 216, 60, 41, 58, 32, 201, 49, 89, 192, 142, 35, 251, 78, 148, 205, 239, 118, 231, 155, 130, 3, 213, 149, 94, 221, 86, 216, 175, 30], tick_receipt_digest: [138, 53, 185, 198, 106, 62, 29, 79, 66, 159, 183, 98, 254, 128, 61, 147, 177, 219, 107, 231, 102, 81, 36, 70, 209, 199, 127, 215, 157, 5, 82, 242], member_index: 2 })
";

/// Characterization (change detection): each fixed-operation preparation
/// outcome is byte-identical to the one captured before the refactoring.
#[test]
fn fixed_operation_preparations_are_unchanged() {
    assert_eq!(render_preparations(), PINNED_PREPARATIONS);
}

/// Characterization (change detection): a mixed batch of both fixed kinds
/// commits the same Tick, receipts and outcome order as before.
#[test]
fn fixed_operation_batch_settlement_is_unchanged() {
    assert_eq!(render_batch(), PINNED_BATCH);
}

/// Characterization (change detection): a fixed-only batch with a footprint
/// conflict decides, records and blocks exactly as before ruling C021.
#[test]
fn fixed_only_conflict_batch_is_unchanged() {
    assert_eq!(render_conflict_batch(), PINNED_CONFLICT_BATCH);
}

/// Characterization (change detection): recovery rebuilds, from a recorded
/// invocation, the preparation captured before the refactoring.
#[test]
fn recovery_reconstructs_the_pinned_preparation() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation =
        compare_and_set_invocation(&cas, &state, present, b"before", b"after", package_budget());
    let invocation_bytes = invocation.to_canonical_bytes().expect("invocation encodes");
    let admitted = admit_action_invocation_v1(
        Some(&cas),
        policy(&cas),
        &invocation_bytes,
        EchoOperationEvaluationAuthorityV1::new(),
        None,
    )
    .expect("recorded invocation admits");
    let EchoOperationActionAdmissionV1::Admitted(admitted) = admitted else {
        panic!("a fixed operation takes no grant");
    };
    let reconstructed = reconstruct_action_preparation_v1(
        &cas,
        &invocation_bytes,
        package_budget(),
        admitted.admission_policy_id,
        admitted.admission_id(),
        &state,
        crate::POLICY_ID_NO_POLICY_V0,
        RecordedBoundedReadGrantsV1 {
            grants: &BTreeMap::new(),
            attempt_position: 0,
            worldline: invocation.evaluation_basis.writer_head().worldline_id,
        },
    )
    .expect("recorded batch member reconstructs");
    let line = render_preparation(
        "cas commits",
        &EchoOperationPreparationV1::Prepared(reconstructed),
    );
    assert!(
        PINNED_PREPARATIONS
            .lines()
            .any(|pinned| pinned == line.trim_end()),
        "reconstructed preparation differs from the pinned one: {line}"
    );
}

/// A replacement that equals the value writes nothing. The attachment is a
/// read in both footprints, the patch has no operation and no output, and
/// the budget consumed is that of a write of the same length.
#[test]
fn a_replacement_equal_to_the_value_prepares_no_write() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let prepared = |replacement: &[u8]| {
        let invocation = compare_and_set_invocation(
            &cas,
            &state,
            present,
            b"before",
            replacement,
            package_budget(),
        );
        match prepare(&cas, &invocation, &state, &state) {
            EchoOperationPreparationV1::Prepared(prepared) => prepared,
            other => panic!("the operation prepares, got {other:?}"),
        }
    };
    let slot = AttachmentKey::node_alpha(present);
    let equal = prepared(b"before");
    let other = prepared(b"beforf");

    assert!(equal.patch().ops().is_empty());
    assert!(equal.patch().out_slots().is_empty());
    assert_eq!(equal.patch().in_slots(), other.patch().in_slots());
    assert_eq!(equal.declared_footprint(), equal.actual_footprint());
    assert!(equal
        .actual_footprint()
        .a_read
        .iter()
        .any(|key| *key == slot));
    assert!(equal.actual_footprint().a_write.is_empty());
    assert!(other
        .actual_footprint()
        .a_write
        .iter()
        .any(|key| *key == slot));
    assert_eq!(equal.consumed_budget(), other.consumed_budget());
}

/// 64 independent create-if-absent preparations, one per node, ready for one
/// batch. The count is the literal fixture size, not the candidate limit.
fn sixty_four_creates(
    create: &InstalledEchoOperation,
    state: &WorldlineState,
) -> Vec<SchedulerEchoOperationCandidateV1> {
    (0_u8..64)
        .map(|ordinal| {
            let target = node(&format!("composed-{ordinal}"));
            let invocation = create_invocation(create, state, target, b"created", package_budget());
            SchedulerEchoOperationCandidateV1 {
                submission_id: [ordinal; 32],
                ingress_id: [ordinal; 32],
                scope: target,
                rule_id: create.installed_operation_id().as_hash(),
                preparation: prepare(create, &invocation, state, state),
            }
        })
        .collect()
}

fn settle_batch(
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
    state: &mut WorldlineState,
) -> EchoOperationActionBatchCommitMaterialV1 {
    let state_root_before = state.state_root();
    settlement::settle_action_batch_v1(
        candidates,
        writer_head(),
        state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        false,
    )
    .expect("the batch commits")
    .into_commit()
    .expect("a fixed-only unit commits")
}

fn committed_count(material: &EchoOperationActionBatchCommitMaterialV1) -> usize {
    material
        .outcomes
        .iter()
        .filter(|(_, outcome)| matches!(outcome, EchoOperationActionOutcomeV1::Committed(_)))
        .count()
}

/// 64 independent create-if-absent Actions, each writing a node and its
/// attachment, settle in one Tick as 128 composed operations. Oracle: the
/// specified candidate limit (64) and the create-if-absent patch shape (two
/// writes), as literals. 129 is unreachable through the scheduler: a batch
/// holds at most 64 candidates and a fixed operation writes at most two.
#[test]
fn sixty_four_creates_compose_one_hundred_twenty_eight_operations() {
    let create = create_installation();
    let mut state = state_with(&[]);
    let candidates = sixty_four_creates(&create, &state);
    let material = settle_batch(candidates, &mut state);
    assert_eq!(committed_count(&material), 64);
    assert_eq!(material.patch.ops().len(), 128);
}

/// The defensive operation limit: a synthetic preparation whose patch has
/// three operations, last of 64, would make 129; it is obstructed with
/// `BudgetExceeded` and the Tick composes the other 126.
#[test]
fn operation_one_hundred_twenty_nine_is_refused() {
    let create = create_installation();
    let mut state = state_with(&[]);
    let mut candidates = sixty_four_creates(&create, &state);
    let last = candidates.last_mut().expect("64 candidates");
    let EchoOperationPreparationV1::Prepared(prepared) = &mut last.preparation else {
        panic!("the fixture prepares");
    };
    let mut ops = prepared.patch.ops().to_vec();
    ops.push(WarpOp::UpsertNode {
        node: node("synthetic-third-operation"),
        record: NodeRecord {
            ty: crate::make_type_id(NODE_TYPE),
        },
    });
    prepared.patch = WarpTickPatchV1::new(
        prepared.patch.policy_id(),
        prepared.patch.rule_pack_id(),
        TickCommitStatus::Committed,
        prepared.patch.in_slots().to_vec(),
        prepared.patch.out_slots().to_vec(),
        ops,
    );
    let material = settle_batch(candidates, &mut state);
    assert_eq!(committed_count(&material), 63);
    assert_eq!(material.patch.ops().len(), 126);
    assert!(matches!(
        material.outcomes.last(),
        Some((_, EchoOperationActionOutcomeV1::Obstructed(obstruction)))
            if obstruction.kind() == EchoOperationObstructionKindV1::BudgetExceeded
    ));
}

/// The direct seam's single commit of one prepared compare-and-set.
fn render_direct_commit() -> String {
    let cas = compare_and_set_installation();
    let present = node("present");
    let mut state = state_with(&[present]);
    let invocation =
        compare_and_set_invocation(&cas, &state, present, b"before", b"after", package_budget());
    let EchoOperationPreparationV1::Prepared(prepared) = prepare(&cas, &invocation, &state, &state)
    else {
        panic!("fixture prepares");
    };
    let material =
        settlement::commit_prepared_for_test(&prepared, &mut state, GlobalTick::from_raw(1))
            .expect("prepared consequence commits");
    format!(
        "direct: commit={} state_root={} tick_receipt={} patch={} receipt_bytes={}\n",
        hex(&material.snapshot.hash),
        hex(&material.snapshot.state_root),
        hex(&material.tick_receipt.digest()),
        hex(&material.patch.digest()),
        hex(blake3::hash(
            &material
                .evidence
                .receipt()
                .to_canonical_bytes()
                .expect("receipt encodes")
        )
        .as_bytes()),
    )
}

const PINNED_DIRECT_COMMIT: &str = "direct: commit=f946fc6f5e5312087be0cd16d0827bd721e9384bd0bc092b1f3b1b368a1f528a state_root=98f36e538036c5590f1b05eba5eb01891a28edba7e1f785de31d2ef1e695bed7 tick_receipt=f161740135864431ff0945aef96cfb0a79e2e1d289642fcba2308dec5ba09d58 patch=308f1e277ef36544f2c00aaa4664661ba25590eed4f8f4d166f58f174ad5ac48 receipt_bytes=0adaafef9303cab9f94860033ab404e375bce89424956599fa716324ec69e445\n";

/// Characterization (change detection): the direct seam's single-commit
/// receipt is byte-identical to the one captured before settlement moved
/// (flyingrobots/echo#1044).
#[test]
fn direct_seam_commit_is_unchanged() {
    assert_eq!(render_direct_commit(), PINNED_DIRECT_COMMIT);
}

/// One refused compare-and-set (`PreconditionMismatch`) as a candidate.
fn refused_candidate(state: &WorldlineState) -> SchedulerEchoOperationCandidateV1 {
    let cas = compare_and_set_installation();
    let present = node("present");
    let mismatch =
        compare_and_set_invocation(&cas, state, present, b"other", b"after", package_budget());
    let preparation = prepare(&cas, &mismatch, state, state);
    assert!(matches!(
        preparation,
        EchoOperationPreparationV1::Obstructed(ref obstruction)
            if obstruction.kind() == EchoOperationObstructionKindV1::PreconditionMismatch
    ));
    SchedulerEchoOperationCandidateV1 {
        submission_id: digest(120),
        ingress_id: digest(121),
        scope: present,
        rule_id: cas.installed_operation_id().as_hash(),
        preparation,
    }
}

fn settle_unit(
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
    state: &mut WorldlineState,
    unit_holds_bounded_read: bool,
) -> EchoOperationActionBatchSettlementV1 {
    let state_root_before = state.state_root();
    settlement::settle_action_batch_v1(
        candidates,
        writer_head(),
        state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        unit_holds_bounded_read,
    )
    .expect("the unit settles")
}

/// Characterization pin of ruling C016 N6-b: a fixed-only unit in which no
/// candidate commits keeps today's empty commit: a new commit identity, the
/// frontier tick advanced by one, the refusal's receipt entry bound into the
/// commit, and a Commit coordinate. flyingrobots/echo#1205 changes this.
#[test]
fn fixed_only_refused_unit_keeps_its_empty_commit() {
    let mut state = state_with(&[node("present")]);
    let tick_before = state.current_tick();
    let root_before = state.state_root();
    let candidate = refused_candidate(&state);
    let EchoOperationActionBatchSettlementV1::Commit(material) =
        settle_unit(vec![candidate], &mut state, false)
    else {
        panic!("a fixed-only unit keeps its empty commit");
    };
    assert_eq!(state.current_tick().as_u64(), tick_before.as_u64() + 1);
    assert_eq!(state.state_root(), root_before, "the commit is empty");
    assert!(material.patch.ops().is_empty());
    assert_eq!(
        material.tick_receipt.entries()[0].disposition,
        TickReceiptDisposition::Rejected(TickReceiptRejection::ExecutableOperationObstruction)
    );
    let [(_, EchoOperationActionOutcomeV1::Obstructed(obstruction))] = &material.outcomes[..]
    else {
        panic!("one refused outcome: {:?}", material.outcomes);
    };
    let coordinate = obstruction
        .decision_coordinate()
        .expect("a Commit coordinate");
    assert_eq!(coordinate.commit_id(), material.snapshot.hash);
    assert_eq!(
        coordinate.worldline_tick_after().as_u64(),
        tick_before.as_u64() + 1
    );
    assert_eq!(coordinate.member_index(), 0);
}

/// The N6-b comparison: the same fixed refusal in a unit that holds a
/// bounded read, with no candidate committing, makes no commit: its state
/// and frontier tick are unchanged and the refusal is a no-commit decision.
#[test]
fn the_same_refusal_beside_a_bounded_read_makes_no_commit() {
    let mut state = state_with(&[node("present")]);
    let tick_before = state.current_tick();
    let root_before = state.state_root();
    let candidate = refused_candidate(&state);
    let EchoOperationActionBatchSettlementV1::NoCommit(decided) =
        settle_unit(vec![candidate], &mut state, true)
    else {
        panic!("a unit with a bounded read and no commit makes no commit");
    };
    assert_eq!(state.current_tick(), tick_before);
    assert_eq!(state.state_root(), root_before);
    let [(submission, ingress, EchoOperationNoCommitDecisionV1::Fixed(obstruction))] = &decided[..]
    else {
        panic!("one fixed decision: {decided:?}");
    };
    assert_eq!((*submission, *ingress), (digest(120), digest(121)));
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );
    assert!(
        obstruction.coordinate().is_none(),
        "the host gives the coordinate"
    );
}
