// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Measurement harness only (echo#1124): attributes the shared-read meter's
//! steps and cumulative allocated bytes to the scope that charged them.
//!
//! A scope is a helper call (`call:<helper>`), a fold's loop
//! (`fold:<step helper>`), or an effect instruction (`effect.<kind>:<name>`).
//! Each scope records its inclusive charge, its self charge (inclusive minus
//! its children's) and how often it ran. Without the `cost_profile` feature
//! every hook is empty and nothing is recorded. The profile changes no charge.
#[cfg(feature = "cost_profile")]
mod enabled {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// The charge one scope label accumulated.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ScopeCharge {
        /// Times the scope was entered.
        pub count: u64,
        /// Steps charged while the scope was open, children included.
        pub inclusive_steps: u64,
        /// Allocated bytes charged while the scope was open, children included.
        pub inclusive_bytes: u64,
        /// Steps charged by the scope itself.
        pub self_steps: u64,
        /// Allocated bytes charged by the scope itself.
        pub self_bytes: u64,
    }

    struct Open {
        label: String,
        start: (u64, u64),
        children: (u64, u64),
        recursive: bool,
    }

    #[derive(Default)]
    struct Profile {
        stack: Vec<Open>,
        scopes: BTreeMap<String, ScopeCharge>,
    }

    thread_local! {
        static PROFILE: RefCell<Profile> = RefCell::new(Profile::default());
    }

    /// Opens a profile scope.
    pub fn enter(label: impl FnOnce() -> String, usage: (u64, u64)) {
        PROFILE.with(|profile| {
            let mut profile = profile.borrow_mut();
            let label = label();
            let recursive = profile.stack.iter().any(|open| open.label == label);
            profile.stack.push(Open {
                label,
                start: usage,
                children: (0, 0),
                recursive,
            });
        });
    }

    /// Closes a profile scope.
    pub fn exit(usage: (u64, u64)) {
        PROFILE.with(|profile| {
            let mut profile = profile.borrow_mut();
            let Some(open) = profile.stack.pop() else {
                return;
            };
            let steps = usage.0.saturating_sub(open.start.0);
            let bytes = usage.1.saturating_sub(open.start.1);
            if let Some(parent) = profile.stack.last_mut() {
                parent.children.0 = parent.children.0.saturating_add(steps);
                parent.children.1 = parent.children.1.saturating_add(bytes);
            }
            let entry = profile.scopes.entry(open.label).or_default();
            entry.count = entry.count.saturating_add(1);
            // A recursive re-entry is already inside an open scope of the same
            // label; adding it again would count its charge twice.
            if !open.recursive {
                entry.inclusive_steps = entry.inclusive_steps.saturating_add(steps);
                entry.inclusive_bytes = entry.inclusive_bytes.saturating_add(bytes);
            }
            entry.self_steps = entry
                .self_steps
                .saturating_add(steps.saturating_sub(open.children.0));
            entry.self_bytes = entry
                .self_bytes
                .saturating_add(bytes.saturating_sub(open.children.1));
        });
    }

    /// Takes this thread's profile and starts a new one. A scope still open
    /// (an evaluation that ended in a refusal) is closed at `usage`.
    pub fn take(usage: (u64, u64)) -> BTreeMap<String, ScopeCharge> {
        while PROFILE.with(|profile| !profile.borrow().stack.is_empty()) {
            exit(usage);
        }
        PROFILE.with(|profile| std::mem::take(&mut profile.borrow_mut().scopes))
    }
}

#[cfg(feature = "cost_profile")]
pub use enabled::{enter, exit};
#[cfg(feature = "cost_profile")]
pub use enabled::{take, ScopeCharge};

#[cfg(not(feature = "cost_profile"))]
#[inline(always)]
/// Opens a profile scope (no-op).
pub fn enter(_label: impl FnOnce() -> String, _usage: (u64, u64)) {}

#[cfg(not(feature = "cost_profile"))]
#[inline(always)]
/// Closes a profile scope (no-op).
pub fn exit(_usage: (u64, u64)) {}
