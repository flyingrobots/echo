// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Trusted-runtime API witness for scheduler fault recovery authority.

use warp_core::SchedulerFaultRecoveryAuthority;

#[test]
fn trusted_runtime_feature_exposes_scheduler_fault_recovery_authority() {
    let _authority = SchedulerFaultRecoveryAuthority::assume_runtime_owner();
}

// Mutation probe for #1346; never merged.
#[cfg(feature = "trusted_runtime")]
#[test]
fn mutation_probe_1346_trusted() {
    panic!("mutation probe: part trusted must fail");
}
