// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The validity predicates of log-attested arms (ruling C016 N4 rule 6,
//! Table 70), and the reader-predicate gate of flyingrobots/echo#1372.
//!
//! A log-attested arm is accepted without replay, so these predicates are
//! its only protection. Every check that enforces one asks
//! [`enforced`] first. Outside test builds that is the constant `true`; a
//! test may switch off one predicate on its thread to show that the
//! predicate's rejection vector is then accepted (a mutation test).

/// One predicate of ruling C016 Table 70.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReaderPredicateV1 {
    /// Tags 2, 4: the cause is of the tag's class (rule 5a); an invariant
    /// cause appears in tag 2 only under a Commit coordinate.
    V1,
    /// Tag 2 code 2: the writer's basis-validity decision fails.
    V2,
    /// Tag 3: a Commit coordinate, an ordered blocker list of earlier
    /// conflicting members, equal to the receipt's.
    V3,
    /// Tag 5: the bounded read's basis-validity decision fails.
    V4,
    /// Tag 8: the address is not in the retained aperture.
    V5,
    /// Tag 8: the address is the operand of the plan's next atom read.
    V6,
    /// Tag 8: the input and aperture digests recompute.
    V7,
    /// Tag 9 class 1: the capability is the first the member's grant lacks.
    V8,
    /// Tag 9 class 2: delivered exceeds the maximum.
    V9,
    /// Tag 9 class 2: site, address and maximum are a read step of the plan
    /// inside the aperture.
    V10,
    /// Tag 9 class 4: an invariant cause; a `Projection` sub-code is not 3.
    V11,
    /// Tag 9 class 5 code 1: charge exceeds bound.
    V12,
    /// Tag 9 class 5 code 1: the bound is the admitted bound.
    V13,
    /// Tag 9 class 6 code 2: a primitive the plan uses and the tariff
    /// leaves unpriced.
    V14,
    /// Tag 10: identity flag 2 if and only if code 1.
    V15,
    /// Tag 10 code 14: the reason code is 1 to 6.
    V16,
    /// Tag 10 code 15: the aperture digest is the retained invocation's.
    /// Checked by the tag 10 recovery validator of flyingrobots/echo#1371.
    #[allow(dead_code, reason = "no tag 10 recovery validator exists yet (#1371)")]
    V17,
    /// Tag 10: the detail is UTF-8 of at most 1024 bytes.
    V18,
    /// Tag 0 cause 3: only in an abort record.
    V19,
    /// Tag 0: the cause fits the member's kind. Causes 1 to 3 for a bounded
    /// read only; cause 4 for an effect, or for a fixed member in a record
    /// that does not abort and whose unit holds an effect.
    V20,
    /// Every attested arm: the abort legality matrix (Table 67).
    V21,
}

// The inventory and labels serve the gate's tests only.
#[cfg(any(test, feature = "host_test"))]
impl ReaderPredicateV1 {
    /// Every predicate of Table 70, in table order.
    pub const ALL: [Self; 21] = [
        Self::V1,
        Self::V2,
        Self::V3,
        Self::V4,
        Self::V5,
        Self::V6,
        Self::V7,
        Self::V8,
        Self::V9,
        Self::V10,
        Self::V11,
        Self::V12,
        Self::V13,
        Self::V14,
        Self::V15,
        Self::V16,
        Self::V17,
        Self::V18,
        Self::V19,
        Self::V20,
        Self::V21,
    ];

    /// The label the predicate's refusal begins with (`"V1:"` ...).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::V1 => "V1:",
            Self::V2 => "V2:",
            Self::V3 => "V3:",
            Self::V4 => "V4:",
            Self::V5 => "V5:",
            Self::V6 => "V6:",
            Self::V7 => "V7:",
            Self::V8 => "V8:",
            Self::V9 => "V9:",
            Self::V10 => "V10:",
            Self::V11 => "V11:",
            Self::V12 => "V12:",
            Self::V13 => "V13:",
            Self::V14 => "V14:",
            Self::V15 => "V15:",
            Self::V16 => "V16:",
            Self::V17 => "V17:",
            Self::V18 => "V18:",
            Self::V19 => "V19:",
            Self::V20 => "V20:",
            Self::V21 => "V21:",
        }
    }
}

/// Whether `predicate` is checked. Always, outside test builds.
#[cfg(not(any(test, feature = "host_test")))]
#[inline]
pub(crate) const fn enforced(_predicate: ReaderPredicateV1) -> bool {
    true
}

// The mutation switch lives in a test-only file, so this production source
// declares no global state.
#[cfg(any(test, feature = "host_test"))]
#[path = "reader_predicate_switch.rs"]
mod switch;
#[cfg(any(test, feature = "host_test"))]
pub use switch::disable_reader_predicate_for_test;
#[cfg(any(test, feature = "host_test"))]
pub(crate) use switch::enforced;
#[cfg(feature = "host_test")]
pub use switch::ReaderPredicateDisabledForTest;
