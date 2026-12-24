// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The count of scheduler passes, for operators only.

/// How many scheduler passes a trusted host has started, also those that found
/// no work or failed.
///
/// It is telemetry. It starts at zero with each host that opens a log, and it
/// is in no log and in no digest. What Echo decides must not depend on how
/// often it looked for work, so this type gives its number to nothing but a
/// display: it cannot be hashed or encoded, and it has no accessor for an
/// integer.
///
/// ```compile_fail
/// fn hashed<T: std::hash::Hash>() {}
/// hashed::<warp_core::SchedulerPass>();
/// ```
///
/// ```compile_fail
/// fn number<T: Into<u64>>() {}
/// number::<warp_core::SchedulerPass>();
/// ```
///
/// ```
/// let none = warp_core::SchedulerPass::default();
/// assert_eq!(none.to_string(), "0");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct SchedulerPass(u64);

impl SchedulerPass {
    /// Counts one more pass. At its end the count stays where it is, since a
    /// number for operators must not stop the scheduler.
    pub(super) fn count_one(&mut self) {
        self.0 = self.0.saturating_add(1);
    }
}

impl std::fmt::Display for SchedulerPass {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::SchedulerPass;

    #[test]
    fn the_count_stays_at_its_end() {
        let mut passes = SchedulerPass(u64::MAX - 1);
        passes.count_one();
        passes.count_one();
        assert_eq!(passes, SchedulerPass(u64::MAX));
    }
}
