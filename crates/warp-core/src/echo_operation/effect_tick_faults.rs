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

thread_local! {
    /// Invocations whose derived footprint gains a written node outside the
    /// selected keys, so settlement refuses them `RefusedOutsideKeys`
    /// (flyingrobots/echo#1227).
    static OUTSIDE_KEYS_FAULTS: core::cell::RefCell<std::collections::BTreeSet<Hash>> =
        const { core::cell::RefCell::new(std::collections::BTreeSet::new()) };
    /// Invocations whose derived patch gains operations past the Tick's
    /// operation limit, so settlement refuses them `BudgetExceeded`
    /// (flyingrobots/echo#1227).
    static OVERSIZED_PATCH_FAULTS: core::cell::RefCell<std::collections::BTreeSet<Hash>> =
        const { core::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn inject_outside_keys_for_test(invocation: Hash) {
    OUTSIDE_KEYS_FAULTS.with(|faults| faults.borrow_mut().insert(invocation));
}

pub(super) fn injected_outside_keys(invocation: Hash) -> bool {
    OUTSIDE_KEYS_FAULTS.with(|faults| faults.borrow().contains(&invocation))
}

pub(crate) fn inject_oversized_patch_for_test(invocation: Hash) {
    OVERSIZED_PATCH_FAULTS.with(|faults| faults.borrow_mut().insert(invocation));
}

pub(super) fn injected_oversized_patch(invocation: Hash) -> bool {
    OVERSIZED_PATCH_FAULTS.with(|faults| faults.borrow().contains(&invocation))
}

thread_local! {
    /// Fixed invocations whose preparation reports an invariant cause, so
    /// they are violators (C016 N2 rule 5a), as no honest fixed input is
    /// (#1279 review: an effect-bearing unit aborted by a fixed violator).
    static FIXED_INVARIANT_FAULTS: core::cell::RefCell<std::collections::BTreeSet<Hash>> =
        const { core::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn inject_fixed_invariant_for_test(invocation: Hash) {
    FIXED_INVARIANT_FAULTS.with(|faults| faults.borrow_mut().insert(invocation));
}

pub(crate) fn injected_fixed_invariant(invocation: Hash) -> bool {
    FIXED_INVARIANT_FAULTS.with(|faults| faults.borrow().contains(&invocation))
}
