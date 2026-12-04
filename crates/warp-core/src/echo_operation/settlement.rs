// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns commit authority for executable-operation Actions
//! (design B1; ruling C004's settlement unit).
//!
//! The batch commit below requires a `BatchCommitAuthorization` and the
//! single commit a `DirectSeamCommitAuthorization`, which only the leaf
//! module `authority` can construct; neither accepts the other's. Its public surface is the
//! two authorized entry points, re-exported here: [`settle_action_batch_v1`],
//! the one function that settles an Action batch, called by the scheduler's
//! Action branch of `super_tick_inner` and by recovery; and
//! [`commit_direct_seam_prepared_until_g6`], the documented exception for the
//! hidden direct seam `TrustedRuntimeHost::commit_prepared_echo_operation_v1`
//! (census C11, route R3) until gate G6 removes it (O9; flyingrobots/echo#1044,
//! decision of 2026-11-30). This file holds no constructor of the
//! authorization, so no function in it can commit without one of those entry
//! points.

use super::*;

mod abort;
mod authority;
mod effect_members;
mod effects;
mod selection;

#[cfg(feature = "trusted_runtime")]
pub(crate) use selection::SelectionInputV1;
#[cfg(any(test, feature = "trusted_runtime"))]
pub(crate) use selection::{plan_v1, SelectionDecisionV1};

/// A candidate's input to the selection pass (ruling C021): a prepared
/// fixed operation by its footprint, an effect by its selected keys, and
/// every other candidate as already decided.
pub(crate) fn selection_input_v1(
    preparation: &EchoOperationPreparationV1,
) -> selection::SelectionInputV1<'_> {
    match preparation {
        EchoOperationPreparationV1::Prepared(prepared) => selection::SelectionInputV1::Fixed {
            footprint: prepared.actual_footprint(),
            operations: prepared.patch().ops().len(),
        },
        // A stale effect is refused before it reserves its keys (D2).
        EchoOperationPreparationV1::Effect(effect) if effect.result.is_stale() => {
            selection::SelectionInputV1::Decided
        }
        EchoOperationPreparationV1::Effect(effect) => {
            selection::SelectionInputV1::Effect(&effect.keys)
        }
        _ => selection::SelectionInputV1::Decided,
    }
}

/// The terminal result an effect member is decided with when it is settled
/// alone (flyingrobots/echo#1279): recovery's check of an effect refused in
/// a unit that made no commit and did not abort. A refusal depends on the
/// member alone: a stale basis is refused before selection (D2), and a
/// selected effect's evaluation, derivation, key coverage and operation
/// count above the Tick's limit (C021 rules 4 and 6, M1) never depend on
/// its peers. `None` for anything that is not a terminal refusal.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn settle_effect_alone_v1(
    effect: EchoOperationEffectPreparationV1,
) -> Option<EchoOperationEffectResultV1> {
    let selected = if effect.result.is_stale() {
        selection::SelectionDecisionV1::Decided
    } else {
        selection::SelectionDecisionV1::EffectSelected
    };
    let mut allowance =
        effects::OperationAllowanceV1::after_fixed(ACTION_BATCH_OPERATION_LIMIT_V1, 0);
    match effect_members::settle_effect(
        effect,
        &selected,
        &mut allowance,
        ACTION_BATCH_OPERATION_LIMIT_V1,
    ) {
        Ok(Some((
            _,
            SchedulerEchoOperationDecisionV1::Effect {
                result,
                patch: None,
            },
        ))) => Some(*result),
        _ => None,
    }
}

#[cfg(feature = "trusted_runtime")]
pub(crate) use authority::commit_direct_seam_prepared_until_g6;
#[cfg(test)]
pub(crate) use authority::commit_prepared_for_test;
#[cfg_attr(
    not(feature = "trusted_runtime"),
    allow(unused_imports, reason = "its production callers need trusted_runtime")
)]
pub(crate) use authority::settle_action_batch_v1;
use authority::{BatchCommitAuthorization, DirectSeamCommitAuthorization};

/// C014 K3 step 6: a void attempt is carried forward unchanged, with no
/// further settlement. Returns the candidates that settlement decides, in
/// their order, and the ingress identities of the void ones, which stay
/// pending and record nothing (C003 Table 22, "Void only").
#[cfg(any(test, feature = "trusted_runtime"))]
pub(crate) fn carry_void_forward_v1(
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
) -> (
    Vec<SchedulerEchoOperationCandidateV1>,
    Vec<(Hash, EchoOperationVoidCauseV1)>,
) {
    let mut settled = Vec::with_capacity(candidates.len());
    let mut void = Vec::new();
    for candidate in candidates {
        if let EchoOperationPreparationV1::Void(cause) = candidate.preparation {
            void.push((candidate.ingress_id, cause));
        } else {
            settled.push(candidate);
        }
    }
    (settled, void)
}

/// Decides one scheduler Action batch and commits its patch to `state`.
///
/// The patch is written to `state` in place. `journal` receives what is needed
/// to take it back, so a caller that abandons the commit later can restore the
/// state without having copied it. On error `state` is unchanged.
///
/// `state_root_before` is the state root of `state` on entry. A caller that
/// has already hashed this unchanged state passes that root, so the commit
/// hashes the state once, after applying the patch.
#[expect(
    clippy::too_many_arguments,
    reason = "the batch inputs plus the authorization that permits the commit"
)]
fn commit_scheduler_action_batch_to_state_v1(
    _authorization: BatchCommitAuthorization,
    mut candidates: Vec<SchedulerEchoOperationCandidateV1>,
    writer_head: WriterHeadKey,
    state: &mut WorldlineState,
    journal: &mut crate::tick_patch::StateJournal,
    state_root_before: Hash,
    commit_global_tick: GlobalTick,
    policy_id: u32,
    unit_holds_bounded_read: bool,
) -> Result<EchoOperationActionBatchSettlementV1, EchoOperationCommitErrorV1> {
    if candidates.len() > ACTION_BATCH_CANDIDATE_LIMIT_V1 {
        return Err(EchoOperationCommitErrorV1::TooManyCandidates);
    }
    // Entries are in ingress order. Outcome lookup for legacy Action Ticks,
    // which have no attribution section, maps the same Tick's ingress-sorted
    // correlations onto these entries by position, so the order is kept.
    candidates.sort_by_key(|candidate| candidate.ingress_id);
    if candidates
        .windows(2)
        .any(|pair| pair[0].ingress_id == pair[1].ingress_id)
    {
        return Err(EchoOperationCommitErrorV1::DuplicateCandidateIngress);
    }
    debug_assert_eq!(
        state_root_before,
        state.recomputed_state_root(),
        "the caller's state root must be the root of the state being committed"
    );
    // O10 (ruling C016 Table 67; ruling C021 rule 7): a unit that holds a
    // bounded read or an effect, and a violator, aborts. It settles nothing
    // and changes no state.
    let unit_holds_effect = candidates
        .iter()
        .any(|candidate| matches!(candidate.preparation, EchoOperationPreparationV1::Effect(_)));
    if abort::aborts(unit_holds_bounded_read || unit_holds_effect, &candidates) {
        return Ok(EchoOperationActionBatchSettlementV1::NoCommit(
            abort::abort_decisions(candidates)?,
        ));
    }
    let tx_raw = state
        .current_tick()
        .as_u64()
        .checked_add(1)
        .ok_or(EchoOperationCommitErrorV1::TransactionCoordinateOverflow)?;
    let tx = TxId::from_raw(tx_raw);

    let mut entries = Vec::with_capacity(candidates.len());
    let mut blocked_by = Vec::with_capacity(candidates.len());
    let mut decisions = Vec::with_capacity(candidates.len());
    // Ruling C021: one ingress-ordered selection pass for every kind, the
    // same pure function the coordinator runs before evaluation.
    let plan = {
        let inputs = candidates
            .iter()
            .map(|candidate| selection_input_v1(&candidate.preparation))
            .collect::<Vec<_>>();
        selection::plan_v1(
            &inputs,
            ACTION_BATCH_FOOTPRINT_COMPARISON_LIMIT_V1,
            ACTION_BATCH_BLOCKER_EVIDENCE_LIMIT_V1,
            ACTION_BATCH_OPERATION_LIMIT_V1,
        )
    };
    let mut plan_decisions = plan.decisions.into_iter();
    let mut ordered_rule_ids = Vec::with_capacity(candidates.len());
    // Effects settle against what the accepted fixed operations left (C021
    // rule 6). A deferred effect stays pending: it has no receipt entry, so
    // each plan position maps to its entry, if any (#1258).
    let mut allowance = effects::OperationAllowanceV1::after_fixed(
        ACTION_BATCH_OPERATION_LIMIT_V1,
        plan.fixed_operations,
    );
    let mut entry_of_position = Vec::with_capacity(candidates.len());
    let mut pending = Vec::new();
    let mut ingress_ids = Vec::with_capacity(candidates.len());
    let mut decided_submissions = Vec::with_capacity(candidates.len());

    for candidate in candidates {
        let selected = plan_decisions
            .next()
            .ok_or(EchoOperationCommitErrorV1::TooManyCandidates)?;
        // The entry this candidate takes if it is decided in this Tick.
        let entry_index = u32::try_from(entries.len())
            .map_err(|_| EchoOperationCommitErrorV1::TooManyCandidates)?;
        let selected = match selected {
            selection::SelectionDecisionV1::FixedConflict(blockers) => {
                let blockers = effect_members::entry_blockers(blockers, &entry_of_position);
                if blockers.is_empty() {
                    // Every holder stayed pending: so does this candidate.
                    entry_of_position.push(None);
                    pending.push((candidate.submission_id, candidate.ingress_id));
                    continue;
                }
                selection::SelectionDecisionV1::FixedConflict(blockers)
            }
            other => other,
        };
        let scope_hash = crate::scope_hash(&candidate.rule_id, &candidate.scope);
        if let EchoOperationPreparationV1::Effect(effect) = candidate.preparation {
            let Some((disposition, decision)) = effect_members::settle_effect(
                *effect,
                &selected,
                &mut allowance,
                ACTION_BATCH_OPERATION_LIMIT_V1,
            )?
            else {
                entry_of_position.push(None);
                pending.push((candidate.submission_id, candidate.ingress_id));
                continue;
            };
            entry_of_position.push(Some(entry_index));
            ordered_rule_ids.push(candidate.rule_id);
            ingress_ids.push(candidate.ingress_id);
            decided_submissions.push(candidate.submission_id);
            entries.push(TickReceiptEntry {
                rule_id: candidate.rule_id,
                scope_hash,
                scope: candidate.scope,
                disposition,
            });
            blocked_by.push(Vec::new());
            decisions.push((candidate.submission_id, decision));
            continue;
        }
        entry_of_position.push(Some(entry_index));
        ordered_rule_ids.push(candidate.rule_id);
        ingress_ids.push(candidate.ingress_id);
        decided_submissions.push(candidate.submission_id);
        match candidate.preparation {
            EchoOperationPreparationV1::Effect(_) => {
                return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                    decided: entries.len(),
                    entries: entries.len(),
                });
            }
            // C014 K3 step 6: a void attempt is carried forward unsettled.
            EchoOperationPreparationV1::Void(_) => {
                return Err(EchoOperationCommitErrorV1::VoidCandidateSettled);
            }
            EchoOperationPreparationV1::Violated(violator) => {
                // A fixed-only unit settles a fixed invariant cause as its
                // obstruction under a Commit coordinate (rule 5a); a unit
                // with a bounded read aborted above.
                let obstruction = violator.obstruction;
                entries.push(TickReceiptEntry {
                    rule_id: candidate.rule_id,
                    scope_hash,
                    scope: candidate.scope,
                    disposition: TickReceiptDisposition::Rejected(
                        TickReceiptRejection::ExecutableOperationObstruction,
                    ),
                });
                blocked_by.push(Vec::new());
                decisions.push((
                    candidate.submission_id,
                    SchedulerEchoOperationDecisionV1::Obstructed(obstruction),
                ));
            }
            EchoOperationPreparationV1::BoundedRead(prepared) => {
                entries.push(TickReceiptEntry {
                    rule_id: candidate.rule_id,
                    scope_hash,
                    scope: candidate.scope,
                    disposition: TickReceiptDisposition::Rejected(
                        TickReceiptRejection::ExecutableOperationObstruction,
                    ),
                });
                blocked_by.push(Vec::new());
                decisions.push((
                    candidate.submission_id,
                    SchedulerEchoOperationDecisionV1::BoundedRead(prepared),
                ));
            }
            EchoOperationPreparationV1::Obstructed(obstruction) => {
                entries.push(TickReceiptEntry {
                    rule_id: candidate.rule_id,
                    scope_hash,
                    scope: candidate.scope,
                    disposition: TickReceiptDisposition::Rejected(
                        TickReceiptRejection::ExecutableOperationObstruction,
                    ),
                });
                blocked_by.push(Vec::new());
                decisions.push((
                    candidate.submission_id,
                    SchedulerEchoOperationDecisionV1::Obstructed(obstruction),
                ));
            }
            EchoOperationPreparationV1::Prepared(prepared) => {
                let blockers = match selected {
                    selection::SelectionDecisionV1::FixedAccepted => Vec::new(),
                    selection::SelectionDecisionV1::FixedConflict(blockers) => blockers,
                    selection::SelectionDecisionV1::EffectSelected
                    | selection::SelectionDecisionV1::EffectDeferred(_)
                    | selection::SelectionDecisionV1::Decided => {
                        return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                            decided: decided_submissions.len(),
                            entries: entries.len(),
                        });
                    }
                    selection::SelectionDecisionV1::FixedOverBudget => {
                        entries.push(TickReceiptEntry {
                            rule_id: candidate.rule_id,
                            scope_hash,
                            scope: candidate.scope,
                            disposition: TickReceiptDisposition::Rejected(
                                TickReceiptRejection::ExecutableOperationObstruction,
                            ),
                        });
                        blocked_by.push(Vec::new());
                        decisions.push((
                            candidate.submission_id,
                            SchedulerEchoOperationDecisionV1::Obstructed(
                                scheduler_composition_budget_obstruction_v1(&prepared),
                            ),
                        ));
                        continue;
                    }
                };
                if blockers.is_empty() {
                    entries.push(TickReceiptEntry {
                        rule_id: candidate.rule_id,
                        scope_hash,
                        scope: candidate.scope,
                        disposition: TickReceiptDisposition::Applied,
                    });
                    blocked_by.push(Vec::new());
                    decisions.push((
                        candidate.submission_id,
                        SchedulerEchoOperationDecisionV1::Applied(prepared),
                    ));
                } else {
                    entries.push(TickReceiptEntry {
                        rule_id: candidate.rule_id,
                        scope_hash,
                        scope: candidate.scope,
                        disposition: TickReceiptDisposition::Rejected(
                            TickReceiptRejection::FootprintConflict,
                        ),
                    });
                    blocked_by.push(blockers.clone());
                    decisions.push((
                        candidate.submission_id,
                        SchedulerEchoOperationDecisionV1::RejectedFootprintConflict(Box::new(
                            EchoOperationFootprintConflictV1 {
                                package_id: prepared.package_id(),
                                installed_operation_id: prepared.installed_operation_id(),
                                invocation_admission_policy_id: prepared
                                    .invocation_admission_policy_id(),
                                invocation_admission_maximum_budget: prepared
                                    .invocation_admission_maximum_budget(),
                                invocation_admission_id: prepared.invocation_admission_id(),
                                invocation_id: prepared.invocation_id(),
                                evaluation_basis_id: prepared.evaluation_basis().identity(),
                                private_evaluation_id: prepared.private_evaluation_id(),
                                prepared_patch_digest: prepared.prepared_patch_digest(),
                                prepared_result_id: prepared.result_id(),
                                actual_footprint_digest: prepared.actual_footprint_digest(),
                                preparation_id: prepared.preparation_id(),
                                blocked_by: blockers,
                                decision_coordinate: None,
                            },
                        )),
                    ));
                }
            }
        }
    }

    let decided = decided_submissions.len();
    if entries.len() != decided {
        return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
            decided,
            entries: entries.len(),
        });
    }
    // Each decided candidate's decision is the receipt entry at its own
    // position. The attribution section records that from the batch itself,
    // not from any correlation index (#873).
    let mut attribution = decided_submissions
        .iter()
        .enumerate()
        .map(|(entry_index, submission_id)| {
            u32::try_from(entry_index)
                .map(|entry| TickSubmissionAttribution {
                    submission_id: *submission_id,
                    decision: TickSubmissionDecision::ReceiptEntries(vec![entry]),
                })
                .map_err(|_| EchoOperationCommitErrorV1::TooManyCandidates)
        })
        .collect::<Result<Vec<_>, _>>()?;
    attribution.sort_by_key(|record| record.submission_id);
    // Ruling C016 N6-b: a unit that holds a bounded read and in which no
    // candidate commits makes no commit. Nothing above changed the state.
    let commits = decisions.iter().any(|(_, decision)| {
        matches!(
            decision,
            SchedulerEchoOperationDecisionV1::Applied(_)
                | SchedulerEchoOperationDecisionV1::Effect { patch: Some(_), .. }
        )
    });
    if unit_holds_bounded_read && !commits {
        let mut members = decisions
            .into_iter()
            .zip(ingress_ids)
            .map(|((submission_id, decision), ingress_id)| {
                let decision = match decision {
                    SchedulerEchoOperationDecisionV1::Effect {
                        result,
                        patch: None,
                    } => EchoOperationNoCommitDecisionV1::Effect(result),
                    SchedulerEchoOperationDecisionV1::Obstructed(obstruction) => {
                        EchoOperationNoCommitDecisionV1::Fixed(obstruction)
                    }
                    SchedulerEchoOperationDecisionV1::BoundedRead(prepared) => {
                        EchoOperationNoCommitDecisionV1::BoundedRead(prepared)
                    }
                    // Blocked only by an effect that committed nothing (an
                    // applied blocker would have committed). No receipt
                    // carries its blockers, and the parent does not advance,
                    // so it stays pending as a key deferral (#1258 review).
                    SchedulerEchoOperationDecisionV1::RejectedFootprintConflict(_) => {
                        EchoOperationNoCommitDecisionV1::KeyDeferral
                    }
                    SchedulerEchoOperationDecisionV1::Applied(_)
                    | SchedulerEchoOperationDecisionV1::Effect { .. } => {
                        return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                            decided,
                            entries: 0,
                        })
                    }
                };
                Ok((submission_id, ingress_id, decision))
            })
            .collect::<Result<Vec<_>, _>>()?;
        // A pending effect is a key deferral in the attempt record.
        members.extend(pending.into_iter().map(|(submission_id, ingress_id)| {
            (
                submission_id,
                ingress_id,
                EchoOperationNoCommitDecisionV1::KeyDeferral,
            )
        }));
        members.sort_by_key(|(_, ingress_id, _)| *ingress_id);
        return Ok(EchoOperationActionBatchSettlementV1::NoCommit(members));
    }
    if entries.is_empty() {
        // Every member stayed pending; nothing is decided (unreachable: the
        // first effect in ingress order meets no holding).
        return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
            decided: 0,
            entries: 0,
        });
    }
    let tick_receipt =
        TickReceipt::new(tx, entries, blocked_by).with_bound_attribution(attribution)?;
    let plan_digest = action_batch_plan_digest(tick_receipt.entries());
    let applied = decisions
        .iter()
        .filter_map(|(_, decision)| match decision {
            SchedulerEchoOperationDecisionV1::Applied(prepared) => Some(prepared.as_ref()),
            SchedulerEchoOperationDecisionV1::Obstructed(_)
            | SchedulerEchoOperationDecisionV1::Effect { .. }
            | SchedulerEchoOperationDecisionV1::BoundedRead(_)
            | SchedulerEchoOperationDecisionV1::RejectedFootprintConflict(_) => None,
        })
        .collect::<Vec<_>>();
    // Every committing member's patch, fixed or effect, in ingress order.
    let member_patches = decisions
        .iter()
        .filter_map(|(_, decision)| match decision {
            SchedulerEchoOperationDecisionV1::Applied(prepared) => Some(prepared.patch()),
            SchedulerEchoOperationDecisionV1::Effect {
                patch: Some(patch), ..
            } => Some(patch),
            _ => None,
        })
        .collect::<Vec<_>>();
    let committed_effects = decisions
        .iter()
        .filter_map(|(_, decision)| match decision {
            SchedulerEchoOperationDecisionV1::Effect {
                result,
                patch: Some(_),
            } => Some(result.invocation_id),
            _ => None,
        })
        .collect::<Vec<_>>();
    let patch =
        action_batch_patch_from_member_patches_v1(policy_id, &ordered_rule_ids, &member_patches);
    let rewrites_digest = action_batch_rewrites_digest_with_effects(&applied, &committed_effects);
    let composition_digest = action_batch_composition_digest(&applied, patch.digest());

    // The patch is written to the caller's state, so every fallible step
    // comes first: nothing after this application may fail.
    let member_indexes = (0..decisions.len())
        .map(u32::try_from)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| EchoOperationCommitErrorV1::TooManyCandidates)?;
    state.apply_patch_journaled(&patch, journal)?;
    let state_root_after = state.state_root();
    // The next reading of this frontier's root, for example the basis of the
    // next tick, does not hash the state again.
    state.retain_state_root(state_root_after);
    let parents = state
        .last_snapshot
        .as_ref()
        .map(|snapshot| vec![snapshot.hash])
        .unwrap_or_default();
    let commit_id = crate::snapshot::compute_commit_hash_for_receipt(
        &state_root_after,
        &parents,
        &patch.digest(),
        patch.policy_id(),
        Some(&tick_receipt),
    );
    let snapshot = Snapshot {
        root: *state.root(),
        hash: commit_id,
        state_root: state_root_after,
        parents,
        plan_digest,
        decision_digest: tick_receipt.digest(),
        rewrites_digest,
        patch_digest: patch.digest(),
        policy_id: patch.policy_id(),
        tx,
    };

    debug_assert_action_member_alignment_v1(decisions.len(), tick_receipt.entries().len());
    let mut observations = BTreeMap::new();
    let outcomes = decisions
        .into_iter()
        .zip(member_indexes)
        .map(|((submission_id, decision), member_index)| {
            let decision_coordinate = EchoOperationActionDecisionCoordinateV1 {
                writer_head,
                worldline_tick_after: WorldlineTick::from_raw(tx_raw),
                commit_global_tick,
                commit_id,
                tick_receipt_digest: tick_receipt.digest(),
                member_index,
            };
            let outcome = match decision {
                SchedulerEchoOperationDecisionV1::Applied(prepared) => {
                    // The observation of the run that commits, retained from
                    // its own evaluation, never recomputed (flyingrobots/echo#1047).
                    if let Some(observation) = prepared
                        .bounded_read_evaluation()
                        .and_then(|evaluation| evaluation.observation().ok())
                    {
                        observations.insert(submission_id, observation);
                    }
                    let mut receipt = build_receipt(
                        &prepared,
                        EchoOperationTerminalMaterialV1 {
                            posture: EchoOperationTerminalPostureV1::Committed,
                            state_root_before,
                            state_root_after,
                            commit_id,
                            tick_receipt_digest: tick_receipt.digest(),
                            commit_global_tick: Some(commit_global_tick),
                            worldline_tick_after: WorldlineTick::from_raw(tx_raw),
                        },
                    );
                    receipt.committed_patch_digest = Some(patch.digest());
                    receipt.composition_digest = Some(composition_digest);
                    receipt.terminal_outcome_digest = terminal_outcome_digest(&receipt);
                    receipt.receipt_digest = receipt_digest(&receipt);
                    EchoOperationActionOutcomeV1::Committed(Box::new(receipt))
                }
                SchedulerEchoOperationDecisionV1::Obstructed(mut obstruction) => {
                    obstruction.decision_coordinate = Some(Box::new(
                        EchoOperationActionCoordinateV1::Commit(decision_coordinate),
                    ));
                    EchoOperationActionOutcomeV1::Obstructed(obstruction)
                }
                SchedulerEchoOperationDecisionV1::BoundedRead(prepared) => {
                    let EchoOperationBoundedReadPreparationV1 { arm, observation } = *prepared;
                    if let Some(observation) = observation {
                        observations.insert(submission_id, observation);
                    }
                    EchoOperationActionOutcomeV1::BoundedRead(Box::new(
                        EchoOperationBoundedReadResultV1 {
                            arm,
                            coordinate: Some(EchoOperationActionCoordinateV1::Commit(
                                decision_coordinate,
                            )),
                        },
                    ))
                }
                SchedulerEchoOperationDecisionV1::RejectedFootprintConflict(mut conflict) => {
                    conflict.decision_coordinate = Some(Box::new(decision_coordinate));
                    EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)
                }
                SchedulerEchoOperationDecisionV1::Effect { mut result, .. } => {
                    result.coordinate =
                        Some(EchoOperationActionCoordinateV1::Commit(decision_coordinate));
                    EchoOperationActionOutcomeV1::Effect(result)
                }
            };
            (submission_id, outcome)
        })
        .collect::<Vec<_>>();

    state.last_snapshot = Some(snapshot.clone());
    state
        .tick_history
        .push((snapshot.clone(), tick_receipt.clone(), patch.clone()));
    state.tx_counter = tx_raw;

    Ok(EchoOperationActionBatchSettlementV1::Commit(
        EchoOperationActionBatchCommitMaterialV1 {
            snapshot,
            tick_receipt,
            patch,
            outcomes,
            observations,
            pending: pending.into_iter().map(|(_, ingress)| ingress).collect(),
        },
    ))
}

fn commit_prepared_to_state(
    _authorization: DirectSeamCommitAuthorization,
    prepared: &PreparedEchoOperationV1,
    state: &mut WorldlineState,
    commit_global_tick: GlobalTick,
) -> Result<EchoOperationCommitMaterialV1, EchoOperationCommitErrorV1> {
    let state_root_before = state.state_root();
    let tx_raw = state
        .current_tick()
        .as_u64()
        .checked_add(1)
        .ok_or(EchoOperationCommitErrorV1::TransactionCoordinateOverflow)?;
    let tx = TxId::from_raw(tx_raw);
    let scope = prepared.scope;
    let rule_id = prepared.installed.installed_operation_id.as_hash();
    let tick_receipt = TickReceipt::new(
        tx,
        vec![TickReceiptEntry {
            rule_id,
            scope_hash: crate::scope_hash(&rule_id, &scope),
            scope,
            disposition: TickReceiptDisposition::Applied,
        }],
        vec![Vec::new()],
    )
    // A direct host commit decides no accepted submission. The empty section
    // records that explicitly, unlike a legacy receipt with no section (#873).
    .with_bound_attribution(Vec::new())?;
    // Nothing after this application can fail, so the journal is not kept.
    state.apply_patch_journaled(
        &prepared.patch,
        &mut crate::tick_patch::StateJournal::default(),
    )?;
    let state_root_after = state.state_root();
    state.retain_state_root(state_root_after);
    let parents = state
        .last_snapshot
        .as_ref()
        .map(|snapshot| vec![snapshot.hash])
        .unwrap_or_default();
    let patch_digest = prepared.patch.digest();
    let commit_id = crate::snapshot::compute_commit_hash_for_receipt(
        &state_root_after,
        &parents,
        &patch_digest,
        prepared.patch.policy_id(),
        Some(&tick_receipt),
    );
    let snapshot = Snapshot {
        root: *state.root(),
        hash: commit_id,
        state_root: state_root_after,
        parents,
        plan_digest: prepared_plan_digest(prepared),
        decision_digest: tick_receipt.digest(),
        rewrites_digest: prepared_rewrites_digest(prepared),
        patch_digest,
        policy_id: prepared.patch.policy_id(),
        tx,
    };
    let receipt = build_receipt(
        prepared,
        EchoOperationTerminalMaterialV1 {
            posture: EchoOperationTerminalPostureV1::Committed,
            state_root_before,
            state_root_after,
            commit_id,
            tick_receipt_digest: tick_receipt.digest(),
            commit_global_tick: Some(commit_global_tick),
            worldline_tick_after: WorldlineTick::from_raw(tx_raw),
        },
    );
    state.last_snapshot = Some(snapshot.clone());
    state.tick_history.push((
        snapshot.clone(),
        tick_receipt.clone(),
        prepared.patch.clone(),
    ));
    state.tx_counter = tx_raw;
    Ok(EchoOperationCommitMaterialV1 {
        evidence: EchoOperationExecutionEvidenceV1 {
            receipt,
            snapshot: Some(snapshot.clone()),
            tick_receipt: Some(tick_receipt.clone()),
            patch: Some(prepared.patch.clone()),
        },
        snapshot,
        tick_receipt,
        patch: prepared.patch.clone(),
    })
}
