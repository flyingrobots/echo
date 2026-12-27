// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Evaluate the release's fixed stages without exposing an intermediate patch.
use super::super::{effect_input_basis, effect_sequence::Stage, EchoOperationCommitErrorV1};
use super::{
    evaluation_refusal_arm, EchoOperationEffectEvaluationStageV1, EffectTickResultV1, Evaluation,
    Footprint, Hash, WarpTickPatchV1,
};
use crate::edict_effects::EffectProgram;

#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Observation,
    Effect,
}
fn refuse(reason: &str, units: Option<u64>, output: Vec<u8>) -> EffectTickResultV1 {
    EffectTickResultV1::Refused {
        arm: evaluation_refusal_arm(
            EchoOperationEffectEvaluationStageV1::Completion,
            &reason,
            None,
        ),
        units,
        output,
    }
}

impl Evaluation<'_> {
    pub(super) fn sequence(
        &mut self,
        event: &[u8],
        entry: &EffectProgram,
        stages: &[Stage; 4],
    ) -> Result<EffectTickResultV1, EchoOperationCommitErrorV1> {
        let mut candidate = Candidate::default();
        let mut input = event.to_vec();
        let programs = std::iter::once(Some(entry))
            .chain(stages.iter().map(|s| s.package.program.as_effect_program()));
        for (index, program) in programs.enumerate() {
            let Some(program) = program else {
                return Ok(EffectTickResultV1::package_changed());
            };
            let Some(profile) = program.effect_profile() else {
                return Ok(EffectTickResultV1::package_changed());
            };
            let Ok(keys) = profile.declaration().select(&input) else {
                return Ok(refuse(
                    "invalid stage input",
                    Some(candidate.units),
                    Vec::new(),
                ));
            };
            self.basis.application_basis = effect_input_basis(&input);
            let purpose = if index < 3 {
                Purpose::Observation
            } else {
                Purpose::Effect
            };
            // A peer can abort the unit after evaluation. Only the continuation
            // completes the sequence and supplies output for pending tag 130.
            let completed = |output| {
                if index == stages.len() {
                    output
                } else {
                    Vec::new()
                }
            };
            match self.evaluate(program, &input, &keys, purpose)? {
                EffectTickResultV1::Derived {
                    patch,
                    footprint,
                    units,
                    output,
                } => {
                    let Some(total) = candidate.units.checked_add(units) else {
                        return Ok(refuse("tariff overflow", None, completed(output)));
                    };
                    candidate.units = total;
                    if keys.check_coverage(&footprint).is_err() {
                        return Ok(refuse(
                            "stage exceeded its declaration",
                            Some(total),
                            completed(output),
                        ));
                    }
                    if !candidate.append(patch, footprint) {
                        return Ok(refuse("overlapping writes", Some(total), completed(output)));
                    }
                    input = output;
                }
                EffectTickResultV1::Refused { arm, units, output } => {
                    return Ok(EffectTickResultV1::Refused {
                        arm,
                        units: units.and_then(|n| n.checked_add(candidate.units)),
                        output: completed(output),
                    })
                }
                EffectTickResultV1::Deferred => return Ok(EffectTickResultV1::Deferred),
            }
        }
        Ok(candidate.finish(self.policy_id, self.installed.identity(), input))
    }
}

#[derive(Default)]
struct Candidate {
    units: u64,
    footprint: Footprint,
    reads: std::collections::BTreeSet<crate::SlotId>,
    writes: std::collections::BTreeSet<crate::SlotId>,
    ops: Vec<crate::WarpOp>,
}
impl Candidate {
    fn append(&mut self, patch: WarpTickPatchV1, footprint: Footprint) -> bool {
        if patch
            .out_slots()
            .iter()
            .any(|slot| !self.writes.insert(*slot))
        {
            return false;
        }
        self.reads.extend(patch.in_slots());
        self.footprint.union_assign(&footprint);
        self.ops.extend_from_slice(patch.ops());
        true
    }
    fn finish(self, policy: u32, installed: Hash, output: Vec<u8>) -> EffectTickResultV1 {
        let count = self.ops.len();
        let patch = WarpTickPatchV1::new(
            policy,
            installed,
            crate::TickCommitStatus::Committed,
            self.reads.into_iter().collect(),
            self.writes.into_iter().collect(),
            self.ops,
        );
        if count != patch.ops().len() {
            return refuse("duplicate operations", Some(self.units), output);
        }
        EffectTickResultV1::Derived {
            patch,
            footprint: self.footprint,
            units: self.units,
            output,
        }
    }
}
