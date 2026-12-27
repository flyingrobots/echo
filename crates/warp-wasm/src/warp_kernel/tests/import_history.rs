// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Compare real history on both sides of the receiver's admission boundary.

use super::*;
use echo_wasm_abi::kernel_port::{ImportSuffixResult, WitnessedSuffixAdmissionOutcome};
use warp_core::{import_suffix_result_node_id, AttachmentValue, TickReceiptDisposition};

#[derive(Debug, PartialEq, Eq)]
struct History {
    root: [u8; 32],
    attachments: Vec<(NodeId, AttachmentValue)>,
    entries: Vec<ProvenanceEntry>,
}

fn history(kernel: &WarpKernel, id: WorldlineId) -> History {
    let state = kernel.runtime.worldlines().get(&id).unwrap().state();
    let len = kernel.provenance.len(id).unwrap();
    History {
        root: state.state_root(),
        attachments: state
            .store(&state.root().warp_id)
            .unwrap()
            .iter_node_attachments()
            .map(|(id, a)| (*id, a.clone()))
            .collect(),
        entries: (0..len)
            .map(|i| kernel.provenance.entry(id, wt(i)).unwrap())
            .collect(),
    }
}

fn eligibility(kernel: &mut WarpKernel, receiver: WorldlineId, eligibility: AbiHeadEligibility) {
    kernel
        .dispatch_control_intent_trusted(ControlIntentV1::SetHeadEligibility {
            head: AbiWriterHeadKey {
                worldline_id: abi_worldline_id(receiver),
                head_id: abi_head_id(make_head_id("receiver")),
            },
            eligibility,
        })
        .unwrap();
}

#[test]
fn import_suffix_requires_an_admitted_intent_to_change_receiver_history() {
    let (mut kernel, receiver, request) = receiving_fixture();
    let source =
        WarpKernel::to_core_worldline_id(&request.bundle.source_suffix.source_worldline_id);
    let sender = history(&kernel, source);
    let default = history(&kernel, kernel.default_worldline);
    let before = history(&kernel, receiver);
    let intent = pack_import_suffix_intent_v1(&request).unwrap();

    // Merely transporting a valid proposal cannot append a commit. A
    // rejected submission must also leave no work behind on the next run.
    assert_eq!(unpack_import_suffix_intent_v1(&intent).unwrap(), request);
    start_until_idle(&mut kernel, Some(1));
    assert_eq!(history(&kernel, receiver), before);
    let mut stale = request.clone();
    stale.target_basis.commit_hash[0] ^= 1;
    let rejected = pack_import_suffix_intent_v1(&stale).unwrap();
    let count = kernel.runtime.witnessed_submission_count();
    assert_eq!(
        kernel.dispatch_intent(&rejected).unwrap_err().code,
        error_codes::INVALID_INTENT
    );
    start_until_idle(&mut kernel, Some(1));
    assert_eq!(history(&kernel, receiver), before);
    assert_eq!(kernel.runtime.witnessed_submission_count(), count);

    // Successful intake and an attempted scheduler run are each insufficient.
    let reply = kernel.dispatch_intent(&intent).unwrap();
    assert!(reply.accepted);
    let event = NodeId(reply.intent_id.try_into().unwrap());
    let submission: [u8; 32] = reply.submission_id.unwrap().try_into().unwrap();
    let result = import_suffix_result_node_id(&event);
    assert_eq!(history(&kernel, receiver), before);
    eligibility(&mut kernel, receiver, AbiHeadEligibility::Dormant);
    let blocked = start_until_idle(&mut kernel, None);
    assert_eq!(
        blocked.scheduler_status.last_run_completion,
        Some(RunCompletion::BlockedOnly)
    );
    assert_eq!(history(&kernel, receiver), before);
    let state = kernel.runtime.worldlines().get(&receiver).unwrap().state();
    let store = state.store(&state.root().warp_id).unwrap();
    assert!(store.node(&result).is_none());

    // Admit that same queued submission without sending the bytes again.
    eligibility(&mut kernel, receiver, AbiHeadEligibility::Admitted);
    start_until_idle(&mut kernel, Some(1));
    let after = history(&kernel, receiver);
    let [original, committed] = after.entries.as_slice() else {
        panic!("expected exactly one additional receiver entry")
    };
    assert_eq!(before.entries.as_slice(), std::slice::from_ref(original));
    assert_eq!(committed.parents, [original.as_ref()]);
    // Detached writes are bound by the patch and commit. The reachable
    // root alone can be identical before and after a staging tick.
    assert_ne!(
        committed.expected.commit_hash,
        original.expected.commit_hash
    );
    assert_eq!(after.root, committed.expected.state_root);
    let envelope = IngressEnvelope::local_intent(
        IngressTarget::DefaultWriter {
            worldline_id: receiver,
        },
        make_intent_kind("echo.intent/eint-v1"),
        intent,
    );
    assert_eq!(
        kernel.runtime.witnessed_submission_envelope(&submission),
        Some(&envelope)
    );
    let record = kernel.runtime.witnessed_submission(&submission).unwrap();
    assert_eq!(record.ingress_id, event.0);
    assert_eq!(record.head_key.worldline_id, receiver);
    assert_eq!(committed.head_key, Some(record.head_key));
    assert_admission(committed, submission, event);
    let state = kernel.runtime.worldlines().get(&receiver).unwrap().state();
    assert_staged(state, committed, result, &request);
    assert_eq!(history(&kernel, source), sender);
    assert_eq!(history(&kernel, kernel.default_worldline), default);
}

fn assert_admission(committed: &ProvenanceEntry, submission: [u8; 32], event: NodeId) {
    let receipt = committed.tick_receipt.as_ref().unwrap();
    let [attribution] = receipt.attribution().unwrap() else {
        panic!("expected the sole queued import")
    };
    assert_eq!(attribution.submission_id, submission);
    let warp_core::TickSubmissionDecision::ReceiptEntries(indices) = &attribution.decision else {
        panic!("the import must match the staging rule")
    };
    assert!(indices.iter().any(|index| {
        let entry = &receipt.entries()[usize::try_from(*index).unwrap()];
        entry.scope.local_id == event
            && entry.rule_id == warp_core::import_suffix_intent_rule().id
            && entry.disposition == TickReceiptDisposition::Applied
    }));
}

fn assert_staged(
    state: &WorldlineState,
    committed: &ProvenanceEntry,
    result: NodeId,
    request: &AbiImportSuffixRequest,
) {
    let graph = state.store(&state.root().warp_id).unwrap();
    let Some(AttachmentValue::Atom(atom)) = graph.node_attachment(&result) else {
        panic!("no staging witness on the admitted receiver")
    };
    let expected_key = AttachmentKey::node_alpha(NodeKey {
        warp_id: state.root().warp_id,
        local_id: result,
    });
    let patch = committed.patch.as_ref().unwrap();
    assert!(patch.ops.iter().any(|op| matches!(
        op,
        WarpOp::SetAttachment { key, value: Some(AttachmentValue::Atom(saved)) }
            if *key == expected_key && saved == atom
    )));
    let witnessed: ImportSuffixResult = echo_wasm_abi::decode_cbor(&atom.bytes).unwrap();
    assert_eq!(witnessed.admission.target_basis, request.target_basis);
    assert_eq!(witnessed.bundle_digest, request.bundle.bundle_digest);
    assert!(matches!(
        witnessed.admission.outcome,
        WitnessedSuffixAdmissionOutcome::Staged { .. }
    ));
}
