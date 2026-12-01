// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A source scan of `crates/warp-core/src` that pins Action-batch commit
//! authority to the settlement module (flyingrobots/echo#1044).
//!
//! Aperture: the production source files listed in `SOURCES` (every `.rs`
//! file under `src` except test-module files), each with its trailing
//! `#[cfg(test)] mod tests` block removed. A new source file is scanned only
//! once it is added here; `sources_cover_the_settlement_route_files` checks
//! that the files that hold commit routes today are present.
#![allow(clippy::panic, reason = "test fixtures fail loudly")]

const SETTLEMENT: &str = "echo_operation/settlement.rs";
const SEAM_FILE: &str = "trusted_runtime_host.rs";

/// The two Action commit functions; only the settlement module may define
/// or call them.
const COMMIT_FUNCTIONS: [&str; 2] = [
    "commit_scheduler_action_batch_to_state_v1(",
    "commit_prepared_to_state(",
];
/// The seam-only function, whose one permitted caller is the direct seam.
const SEAM_ONLY: &str = "commit_direct_seam_prepared_until_g6(";

const SOURCES: &[(&str, &str)] = &[
    (
        "actual_footprint.rs",
        include_str!("../actual_footprint.rs"),
    ),
    ("admission.rs", include_str!("../admission.rs")),
    (
        "application_root.rs",
        include_str!("../application_root.rs"),
    ),
    ("attachment.rs", include_str!("../attachment.rs")),
    ("braid_shell.rs", include_str!("../braid_shell.rs")),
    ("braid.rs", include_str!("../braid.rs")),
    ("causal_anchor.rs", include_str!("../causal_anchor.rs")),
    ("causal_facts.rs", include_str!("../causal_facts.rs")),
    (
        "causal_receipt_history.rs",
        include_str!("../causal_receipt_history.rs"),
    ),
    ("causal_receipt.rs", include_str!("../causal_receipt.rs")),
    ("causal_wal.rs", include_str!("../causal_wal.rs")),
    ("clock.rs", include_str!("../clock.rs")),
    ("cmd.rs", include_str!("../cmd.rs")),
    ("constants.rs", include_str!("../constants.rs")),
    (
        "content_address_v1.rs",
        include_str!("../content_address_v1.rs"),
    ),
    ("contract_host.rs", include_str!("../contract_host.rs")),
    (
        "contract_inverse.rs",
        include_str!("../contract_inverse.rs"),
    ),
    (
        "contract_obstruction.rs",
        include_str!("../contract_obstruction.rs"),
    ),
    (
        "contract_registry.rs",
        include_str!("../contract_registry.rs"),
    ),
    ("coordinator.rs", include_str!("../coordinator.rs")),
    ("domain.rs", include_str!("../domain.rs")),
    ("echo_operation.rs", include_str!("../echo_operation.rs")),
    (
        "echo_operation/admitted_evaluator.rs",
        include_str!("../echo_operation/admitted_evaluator.rs"),
    ),
    (
        "echo_operation/bounded_read.rs",
        include_str!("../echo_operation/bounded_read.rs"),
    ),
    (
        "echo_operation/observed.rs",
        include_str!("../echo_operation/observed.rs"),
    ),
    (
        "echo_operation/settlement.rs",
        include_str!("../echo_operation/settlement.rs"),
    ),
    ("edict_effects.rs", include_str!("../edict_effects.rs")),
    (
        "edict_effects/compiled_program.rs",
        include_str!("../edict_effects/compiled_program.rs"),
    ),
    (
        "edict_effects/completion.rs",
        include_str!("../edict_effects/completion.rs"),
    ),
    (
        "edict_effects/control_order.rs",
        include_str!("../edict_effects/control_order.rs"),
    ),
    (
        "edict_effects/derive.rs",
        include_str!("../edict_effects/derive.rs"),
    ),
    (
        "edict_effects/derive/checks.rs",
        include_str!("../edict_effects/derive/checks.rs"),
    ),
    (
        "edict_effects/derive/context.rs",
        include_str!("../edict_effects/derive/context.rs"),
    ),
    (
        "edict_effects/execution.rs",
        include_str!("../edict_effects/execution.rs"),
    ),
    (
        "edict_effects/failure_names.rs",
        include_str!("../edict_effects/failure_names.rs"),
    ),
    (
        "edict_effects/frame.rs",
        include_str!("../edict_effects/frame.rs"),
    ),
    (
        "edict_effects/graph_reads.rs",
        include_str!("../edict_effects/graph_reads.rs"),
    ),
    (
        "edict_effects/imported_types.rs",
        include_str!("../edict_effects/imported_types.rs"),
    ),
    (
        "edict_effects/instruction_relation.rs",
        include_str!("../edict_effects/instruction_relation.rs"),
    ),
    (
        "edict_effects/intrinsic_contract.rs",
        include_str!("../edict_effects/intrinsic_contract.rs"),
    ),
    (
        "edict_effects/intrinsic_names.rs",
        include_str!("../edict_effects/intrinsic_names.rs"),
    ),
    (
        "edict_effects/law.rs",
        include_str!("../edict_effects/law.rs"),
    ),
    (
        "edict_effects/lowering_relation.rs",
        include_str!("../edict_effects/lowering_relation.rs"),
    ),
    (
        "edict_effects/mutations.rs",
        include_str!("../edict_effects/mutations.rs"),
    ),
    (
        "edict_effects/node_reads.rs",
        include_str!("../edict_effects/node_reads.rs"),
    ),
    (
        "edict_effects/package.rs",
        include_str!("../edict_effects/package.rs"),
    ),
    (
        "edict_effects/program_refusal.rs",
        include_str!("../edict_effects/program_refusal.rs"),
    ),
    (
        "edict_effects/read_image.rs",
        include_str!("../edict_effects/read_image.rs"),
    ),
    (
        "edict_effects/read_image/encode.rs",
        include_str!("../edict_effects/read_image/encode.rs"),
    ),
    (
        "edict_effects/read_image/rows.rs",
        include_str!("../edict_effects/read_image/rows.rs"),
    ),
    (
        "edict_effects/read_image/validate.rs",
        include_str!("../edict_effects/read_image/validate.rs"),
    ),
    (
        "edict_effects/runtime_abi.rs",
        include_str!("../edict_effects/runtime_abi.rs"),
    ),
    (
        "edict_effects/schema.rs",
        include_str!("../edict_effects/schema.rs"),
    ),
    (
        "edict_effects/source_modules.rs",
        include_str!("../edict_effects/source_modules.rs"),
    ),
    (
        "edict_effects/typed_reads.rs",
        include_str!("../edict_effects/typed_reads.rs"),
    ),
    ("edict_pure.rs", include_str!("../edict_pure.rs")),
    (
        "edict_pure/decode.rs",
        include_str!("../edict_pure/decode.rs"),
    ),
    (
        "edict_pure/evaluate.rs",
        include_str!("../edict_pure/evaluate.rs"),
    ),
    (
        "edict_pure/failure_sets.rs",
        include_str!("../edict_pure/failure_sets.rs"),
    ),
    (
        "edict_pure/function_preconditions.rs",
        include_str!("../edict_pure/function_preconditions.rs"),
    ),
    (
        "edict_pure/function_preconditions/call_sites.rs",
        include_str!("../edict_pure/function_preconditions/call_sites.rs"),
    ),
    (
        "edict_pure/functions.rs",
        include_str!("../edict_pure/functions.rs"),
    ),
    (
        "edict_pure/identity.rs",
        include_str!("../edict_pure/identity.rs"),
    ),
    (
        "edict_pure/integer_operations.rs",
        include_str!("../edict_pure/integer_operations.rs"),
    ),
    (
        "edict_pure/list_operations.rs",
        include_str!("../edict_pure/list_operations.rs"),
    ),
    (
        "edict_pure/list_operations/evaluate.rs",
        include_str!("../edict_pure/list_operations/evaluate.rs"),
    ),
    (
        "edict_pure/matches.rs",
        include_str!("../edict_pure/matches.rs"),
    ),
    (
        "edict_pure/model.rs",
        include_str!("../edict_pure/model.rs"),
    ),
    (
        "edict_pure/option_operations.rs",
        include_str!("../edict_pure/option_operations.rs"),
    ),
    (
        "edict_pure/ordered_records.rs",
        include_str!("../edict_pure/ordered_records.rs"),
    ),
    (
        "edict_pure/proven_order.rs",
        include_str!("../edict_pure/proven_order.rs"),
    ),
    (
        "edict_pure/shared_reads.rs",
        include_str!("../edict_pure/shared_reads.rs"),
    ),
    (
        "edict_pure/shared_reads/expression.rs",
        include_str!("../edict_pure/shared_reads/expression.rs"),
    ),
    (
        "edict_pure/shared_reads/value.rs",
        include_str!("../edict_pure/shared_reads/value.rs"),
    ),
    (
        "edict_pure/syntax.rs",
        include_str!("../edict_pure/syntax.rs"),
    ),
    (
        "edict_pure/values.rs",
        include_str!("../edict_pure/values.rs"),
    ),
    (
        "edict_pure/variants.rs",
        include_str!("../edict_pure/variants.rs"),
    ),
    ("edict_read.rs", include_str!("../edict_read.rs")),
    (
        "edict_read/access.rs",
        include_str!("../edict_read/access.rs"),
    ),
    (
        "edict_read/decode.rs",
        include_str!("../edict_read/decode.rs"),
    ),
    (
        "edict_read/evaluate.rs",
        include_str!("../edict_read/evaluate.rs"),
    ),
    (
        "edict_read/graph.rs",
        include_str!("../edict_read/graph.rs"),
    ),
    (
        "edict_read/instructions.rs",
        include_str!("../edict_read/instructions.rs"),
    ),
    (
        "edict_read/model.rs",
        include_str!("../edict_read/model.rs"),
    ),
    ("edict_read/view.rs", include_str!("../edict_read/view.rs")),
    ("edict_target_ir.rs", include_str!("../edict_target_ir.rs")),
    (
        "effect_package_host.rs",
        include_str!("../effect_package_host.rs"),
    ),
    ("engine_impl.rs", include_str!("../engine_impl.rs")),
    ("evidence.rs", include_str!("../evidence.rs")),
    (
        "execution_evidence.rs",
        include_str!("../execution_evidence.rs"),
    ),
    (
        "execution_graph_view.rs",
        include_str!("../execution_graph_view.rs"),
    ),
    (
        "external_action_adapter.rs",
        include_str!("../external_action_adapter.rs"),
    ),
    ("external_action.rs", include_str!("../external_action.rs")),
    ("fixed.rs", include_str!("../fixed.rs")),
    ("footprint_guard.rs", include_str!("../footprint_guard.rs")),
    ("footprint.rs", include_str!("../footprint.rs")),
    ("graph_view.rs", include_str!("../graph_view.rs")),
    ("graph.rs", include_str!("../graph.rs")),
    ("head_inbox.rs", include_str!("../head_inbox.rs")),
    ("head.rs", include_str!("../head.rs")),
    ("ident.rs", include_str!("../ident.rs")),
    ("inbox.rs", include_str!("../inbox.rs")),
    ("lib.rs", include_str!("../lib.rs")),
    (
        "materialization/bus.rs",
        include_str!("../materialization/bus.rs"),
    ),
    (
        "materialization/channel.rs",
        include_str!("../materialization/channel.rs"),
    ),
    (
        "materialization/emission_port.rs",
        include_str!("../materialization/emission_port.rs"),
    ),
    (
        "materialization/emit_key.rs",
        include_str!("../materialization/emit_key.rs"),
    ),
    (
        "materialization/frame_v2.rs",
        include_str!("../materialization/frame_v2.rs"),
    ),
    (
        "materialization/frame.rs",
        include_str!("../materialization/frame.rs"),
    ),
    (
        "materialization/mod.rs",
        include_str!("../materialization/mod.rs"),
    ),
    (
        "materialization/port.rs",
        include_str!("../materialization/port.rs"),
    ),
    (
        "materialization/reduce_op.rs",
        include_str!("../materialization/reduce_op.rs"),
    ),
    (
        "materialization/scoped_emitter.rs",
        include_str!("../materialization/scoped_emitter.rs"),
    ),
    ("neighborhood.rs", include_str!("../neighborhood.rs")),
    ("observation.rs", include_str!("../observation.rs")),
    ("optic_artifact.rs", include_str!("../optic_artifact.rs")),
    ("optic.rs", include_str!("../optic.rs")),
    ("parallel/exec.rs", include_str!("../parallel/exec.rs")),
    ("parallel/merge.rs", include_str!("../parallel/merge.rs")),
    ("parallel/mod.rs", include_str!("../parallel/mod.rs")),
    ("parallel/shard.rs", include_str!("../parallel/shard.rs")),
    ("payload.rs", include_str!("../payload.rs")),
    ("playback.rs", include_str!("../playback.rs")),
    ("plurality_law.rs", include_str!("../plurality_law.rs")),
    ("proof.rs", include_str!("../proof.rs")),
    (
        "provenance_codec.rs",
        include_str!("../provenance_codec.rs"),
    ),
    (
        "provenance_store.rs",
        include_str!("../provenance_store.rs"),
    ),
    (
        "provider_contract.rs",
        include_str!("../provider_contract.rs"),
    ),
    ("receipt.rs", include_str!("../receipt.rs")),
    ("record.rs", include_str!("../record.rs")),
    (
        "retained_evidence.rs",
        include_str!("../retained_evidence.rs"),
    ),
    ("revelation.rs", include_str!("../revelation.rs")),
    ("rule.rs", include_str!("../rule.rs")),
    ("sandbox.rs", include_str!("../sandbox.rs")),
    ("scheduler.rs", include_str!("../scheduler.rs")),
    (
        "sealed_membership.rs",
        include_str!("../sealed_membership.rs"),
    ),
    ("settlement.rs", include_str!("../settlement.rs")),
    ("slot_reading.rs", include_str!("../slot_reading.rs")),
    ("snapshot_accum.rs", include_str!("../snapshot_accum.rs")),
    ("snapshot.rs", include_str!("../snapshot.rs")),
    ("strand.rs", include_str!("../strand.rs")),
    ("telemetry.rs", include_str!("../telemetry.rs")),
    ("tick_delta.rs", include_str!("../tick_delta.rs")),
    ("tick_patch.rs", include_str!("../tick_patch.rs")),
    (
        "tick_patch/compat_vectors.rs",
        include_str!("../tick_patch/compat_vectors.rs"),
    ),
    (
        "trusted_runtime_host.rs",
        include_str!("../trusted_runtime_host.rs"),
    ),
    (
        "trusted_runtime_host/observed_context.rs",
        include_str!("../trusted_runtime_host/observed_context.rs"),
    ),
    (
        "trusted_runtime_host/retained_strands.rs",
        include_str!("../trusted_runtime_host/retained_strands.rs"),
    ),
    ("tx.rs", include_str!("../tx.rs")),
    (
        "validated_workspace_patch.rs",
        include_str!("../validated_workspace_patch.rs"),
    ),
    ("warp_state.rs", include_str!("../warp_state.rs")),
    ("witness.rs", include_str!("../witness.rs")),
    (
        "witnessed_suffix.rs",
        include_str!("../witnessed_suffix.rs"),
    ),
    (
        "worldline_registry.rs",
        include_str!("../worldline_registry.rs"),
    ),
    ("worldline_state.rs", include_str!("../worldline_state.rs")),
    ("worldline.rs", include_str!("../worldline.rs")),
    ("wsc/build.rs", include_str!("../wsc/build.rs")),
    ("wsc/mod.rs", include_str!("../wsc/mod.rs")),
    ("wsc/read.rs", include_str!("../wsc/read.rs")),
    ("wsc/store.rs", include_str!("../wsc/store.rs")),
    ("wsc/types.rs", include_str!("../wsc/types.rs")),
    ("wsc/validate.rs", include_str!("../wsc/validate.rs")),
    ("wsc/view.rs", include_str!("../wsc/view.rs")),
    ("wsc/write.rs", include_str!("../wsc/write.rs")),
];

fn production(text: &str) -> &str {
    text.find("\n#[cfg(test)]\nmod tests")
        .map_or(text, |end| &text[..end])
}

fn files_mentioning(needle: &str) -> Vec<&'static str> {
    SOURCES
        .iter()
        .filter(|(_, text)| production(text).contains(needle))
        .map(|(path, _)| *path)
        .collect()
}

#[test]
fn sources_cover_the_settlement_route_files() {
    for required in [SETTLEMENT, SEAM_FILE, "coordinator.rs", "echo_operation.rs"] {
        assert!(
            SOURCES.iter().any(|(path, _)| *path == required),
            "{required} is not scanned"
        );
    }
}

/// Only the settlement module defines or calls the Action commit functions
/// and names the commit authorization; its constructor stays private to the
/// module; the seam-only function has the direct seam as its one caller.
#[test]
fn action_commit_authority_has_one_production_caller() {
    for name in COMMIT_FUNCTIONS {
        assert_eq!(files_mentioning(name), [SETTLEMENT], "{name}");
    }
    assert_eq!(
        files_mentioning("CommitAuthorization"),
        [SETTLEMENT],
        "the commit authorization is named outside settlement"
    );
    let settlement = SOURCES
        .iter()
        .find(|(path, _)| *path == SETTLEMENT)
        .map_or("", |(_, text)| production(text));
    assert!(
        settlement.contains("\n    fn mint() -> Self {"),
        "the commit authorization's constructor is not private to settlement"
    );
    assert!(
        !settlement.contains("pub fn mint")
            && !settlement.contains("pub(crate) fn mint")
            && !settlement.contains("pub(super) fn mint"),
        "the commit authorization's constructor is widened"
    );
    let seam_callers: Vec<_> = SOURCES
        .iter()
        .filter(|(path, _)| *path != SETTLEMENT)
        .flat_map(|(path, text)| {
            std::iter::repeat_n(*path, production(text).matches(SEAM_ONLY).count())
        })
        .collect();
    assert_eq!(
        seam_callers,
        [SEAM_FILE],
        "callers of the seam-only function"
    );
}
