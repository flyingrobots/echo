// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verifier's source-function and core-cost judgment, which lives in
//! `echo_edict_pure::core_cost` so installation computes the same static
//! allocation bound (flyingrobots/echo#1331). The lowerer keeps its own copy.
use super::ProviderRefusalV1;
use echo_edict_canonical::CanonicalValueV1 as Value;

pub(super) use echo_edict_pure::core_cost::{
    checked_arguments, judge_effect_intent, EffectSite, PROOF_WORK,
};

/// `edge_scans` is the declared per-evaluation graph scan allowance; zero when
/// the module declares no graph reads.
pub(super) fn validate(
    core: &Value,
    exports: &Value,
    read: bool,
    edge_scans: u64,
) -> Result<(), ProviderRefusalV1> {
    echo_edict_pure::core_cost::audit(core, exports, read, edge_scans).map_err(|()| {
        super::super::unsupported_semantics(
            "core.source-functions-verification",
            "Core source functions are outside the checked pure-function profile",
        )
    })
}

#[cfg(test)]
#[path = "read_charge_soundness_tests.rs"]
mod read_charge_soundness_tests;
