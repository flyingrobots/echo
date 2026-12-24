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

/// Clears both settlement faults of `invocation` on this thread.
pub(crate) fn clear_settlement_faults_for_test(invocation: Hash) {
    OUTSIDE_KEYS_FAULTS.with(|faults| faults.borrow_mut().remove(&invocation));
    OVERSIZED_PATCH_FAULTS.with(|faults| faults.borrow_mut().remove(&invocation));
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

thread_local! {
    /// Fixed invocations whose evaluation stops with a given cause, whatever
    /// the parent holds (flyingrobots/echo#1829: the causes that no input
    /// reaches through a host's Tick are still recorded and recovered).
    static FIXED_CAUSE_FAULTS: core::cell::RefCell<
        std::collections::BTreeMap<Hash, super::super::admitted_evaluator::FixedOperationCause>,
    > = const { core::cell::RefCell::new(std::collections::BTreeMap::new()) };
    /// Effects whose pass refuses with a given arm and no charge
    /// (flyingrobots/echo#1829).
    static EFFECT_ARM_FAULTS: core::cell::RefCell<
        std::collections::BTreeMap<Hash, super::EchoOperationEffectArmV1>,
    > = const { core::cell::RefCell::new(std::collections::BTreeMap::new()) };
    /// Bounded reads whose completed reads all count as uncovered
    /// (flyingrobots/echo#1829): the evaluator stops before it reads outside
    /// the aperture, so no input gives `RefusedOutsideKeys`.
    static UNCOVERED_READ_FAULTS: core::cell::RefCell<std::collections::BTreeSet<Hash>> =
        const { core::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// Makes the evaluation of `invocation` stop with `cause` on this thread;
/// `None` clears it.
pub(crate) fn inject_fixed_cause_for_test(
    invocation: Hash,
    cause: Option<super::super::admitted_evaluator::FixedOperationCause>,
) {
    FIXED_CAUSE_FAULTS.with(|faults| match cause {
        Some(cause) => faults.borrow_mut().insert(invocation, cause),
        None => faults.borrow_mut().remove(&invocation),
    });
}

pub(crate) fn injected_fixed_cause(
    invocation: Hash,
) -> Option<super::super::admitted_evaluator::FixedOperationCause> {
    FIXED_CAUSE_FAULTS.with(|faults| faults.borrow().get(&invocation).copied())
}

/// Makes the effect pass refuse `invocation` with `arm` on this thread;
/// `None` clears it.
pub(crate) fn inject_effect_arm_for_test(
    invocation: Hash,
    arm: Option<super::EchoOperationEffectArmV1>,
) {
    EFFECT_ARM_FAULTS.with(|faults| match arm {
        Some(arm) => faults.borrow_mut().insert(invocation, arm),
        None => faults.borrow_mut().remove(&invocation),
    });
}

pub(super) fn injected_effect_arm(invocation: Hash) -> Option<super::EchoOperationEffectArmV1> {
    EFFECT_ARM_FAULTS.with(|faults| faults.borrow().get(&invocation).cloned())
}

/// Makes every completed read of `invocation` count as uncovered on this
/// thread; `false` clears it.
pub(crate) fn inject_uncovered_read_for_test(invocation: Hash, injected: bool) {
    UNCOVERED_READ_FAULTS.with(|faults| {
        let mut faults = faults.borrow_mut();
        if injected {
            faults.insert(invocation);
        } else {
            faults.remove(&invocation);
        }
    });
}

pub(crate) fn injected_uncovered_read(invocation: Hash) -> bool {
    UNCOVERED_READ_FAULTS.with(|faults| faults.borrow().contains(&invocation))
}

thread_local! {
    /// Invocations that the writer records as a fixed operation's refusal of
    /// a given kind, whatever they are and however they were decided
    /// (flyingrobots/echo#1829: a log written by a host that labels a
    /// bounded read or an effect wrongly).
    static MISLABEL_FAULTS: core::cell::RefCell<
        std::collections::BTreeMap<Hash, super::super::EchoOperationObstructionKindV1>,
    > = const { core::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

/// Makes the writer record `invocation` as an obstruction of `kind` on this
/// thread; `None` clears it.
pub(crate) fn inject_mislabel_for_test(
    invocation: Hash,
    kind: Option<super::super::EchoOperationObstructionKindV1>,
) {
    MISLABEL_FAULTS.with(|faults| match kind {
        Some(kind) => faults.borrow_mut().insert(invocation, kind),
        None => faults.borrow_mut().remove(&invocation),
    });
}

pub(crate) fn injected_mislabel(
    invocation: Hash,
) -> Option<super::super::EchoOperationObstructionKindV1> {
    MISLABEL_FAULTS.with(|faults| faults.borrow().get(&invocation).copied())
}
