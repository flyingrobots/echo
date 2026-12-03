// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Test-only fault injection for the C021 rule 8 witness (#1258).

use super::Hash;

thread_local! {
    /// Invocations whose derivation reports `FootprintMismatch` (the C021
    /// rule 8 fault witness).
    static FOOTPRINT_MISMATCH_FAULTS: core::cell::RefCell<std::collections::BTreeSet<Hash>> =
        const { core::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// Injects the C021 rule 8 fault: the derivation of `invocation` reports
/// `FootprintMismatch` on this thread.
pub(crate) fn inject_footprint_mismatch_for_test(invocation: Hash) {
    FOOTPRINT_MISMATCH_FAULTS.with(|faults| faults.borrow_mut().insert(invocation));
}

pub(super) fn injected_footprint_mismatch(invocation: Hash) -> bool {
    FOOTPRINT_MISMATCH_FAULTS.with(|faults| faults.borrow().contains(&invocation))
}

thread_local! {
    /// Invocations whose evaluation reports the host fault
    /// `EffectRangeReadError::HostAllocationFailed` (#1258 review).
    static HOST_ALLOCATION_FAULTS: core::cell::RefCell<std::collections::BTreeSet<Hash>> =
        const { core::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// Makes the evaluation of `invocation` report a host allocation failure on
/// this thread, as the read session reports one when reserved storage
/// cannot be provisioned; `false` clears it.
pub(crate) fn inject_host_allocation_failure_for_test(invocation: Hash, injected: bool) {
    HOST_ALLOCATION_FAULTS.with(|faults| {
        let mut faults = faults.borrow_mut();
        if injected {
            faults.insert(invocation);
        } else {
            faults.remove(&invocation);
        }
    });
}

pub(super) fn injected_host_allocation_failure(invocation: Hash) -> bool {
    HOST_ALLOCATION_FAULTS.with(|faults| faults.borrow().contains(&invocation))
}
