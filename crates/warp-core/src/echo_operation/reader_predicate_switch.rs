// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Test-only switch of the reader-predicate gate (flyingrobots/echo#1372):
//! one predicate of ruling C016 Table 70 switched off on this thread.

use super::ReaderPredicateV1;

thread_local! {
    static DISABLED: core::cell::Cell<Option<ReaderPredicateV1>> =
        const { core::cell::Cell::new(None) };
}

pub(crate) fn enforced(predicate: ReaderPredicateV1) -> bool {
    DISABLED.with(|disabled| disabled.get() != Some(predicate))
}

/// Switches `predicate` back on when dropped, also on a panic.
#[derive(Debug)]
#[must_use = "the predicate is switched off only while the guard lives"]
pub struct ReaderPredicateDisabledForTest {
    previous: Option<ReaderPredicateV1>,
}

impl Drop for ReaderPredicateDisabledForTest {
    fn drop(&mut self) {
        DISABLED.with(|disabled| disabled.set(self.previous));
    }
}

/// Switches off one predicate on this thread while the guard lives. Only
/// one predicate is off at a time: a mutation test removes one check.
pub fn disable_reader_predicate_for_test(
    predicate: ReaderPredicateV1,
) -> ReaderPredicateDisabledForTest {
    let previous = DISABLED.with(|disabled| disabled.replace(Some(predicate)));
    assert!(
        previous.is_none(),
        "one reader predicate is switched off at a time"
    );
    ReaderPredicateDisabledForTest { previous }
}
