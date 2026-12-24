// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Reports the commits of a log that rest on a false statement of what they
//! read (flyingrobots/echo#1859).

use super::{Hash, TrustedRuntimeHost};
use crate::echo_operation::{EchoOperationActionInvocationEvidenceV1, InstalledEchoOperation};
use crate::{
    EchoOperationActionDecisionCoordinateV1, EchoOperationActionOutcomeV1,
    EchoOperationApplicationBasisV1, EchoOperationPackageIdV1, NodeKey,
};

/// A recorded commit whose application basis its parent did not hold.
///
/// Until flyingrobots/echo#1859 the writer compared only the expected value of
/// a write, or the absence that a creation needs, and not the application
/// basis that says the same again. So a request could commit with a false one.
/// Recovery derives such a commit again as it does every other. The
/// application basis is the only part of the basis that may be false.
///
/// The log has no mark that tells which version wrote a commit, so this does
/// not say that an older version made it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FalseBasisCommit {
    /// The submission that committed.
    pub submission_id: Hash,
    /// Where it committed.
    pub decided_at: EchoOperationActionDecisionCoordinateV1,
    /// The package of its operation.
    pub package_id: EchoOperationPackageIdV1,
    /// The coordinate of its operation.
    pub operation_coordinate: String,
    /// The node that it wrote or created.
    pub node: NodeKey,
    /// The application basis that the request states, which was false.
    pub stated_application_basis: EchoOperationApplicationBasisV1,
    /// The application basis that the parent held.
    pub held_application_basis: EchoOperationApplicationBasisV1,
}

impl FalseBasisCommit {
    /// The report of `outcome`, whose parent held `held`. `None` if it is no
    /// commit of a fixed operation with a decision.
    pub(super) fn of(
        submission_id: Hash,
        outcome: &EchoOperationActionOutcomeV1,
        installed: &InstalledEchoOperation,
        invocation: &EchoOperationActionInvocationEvidenceV1,
        held: EchoOperationApplicationBasisV1,
    ) -> Option<Self> {
        let EchoOperationActionOutcomeV1::Committed(receipt) = outcome else {
            return None;
        };
        Some(Self {
            submission_id,
            decided_at: receipt.decision_coordinate()?,
            package_id: installed.package_id(),
            operation_coordinate: installed.operation_coordinate().to_owned(),
            node: invocation.anchor?,
            stated_application_basis: invocation.evaluation_basis.application_basis(),
            held_application_basis: held,
        })
    }
}

impl TrustedRuntimeHost {
    /// The commits in the runtime WAL that rest on a false application basis,
    /// as the opening of that log found them.
    ///
    /// Each opening derives them again from the records, which stay as they
    /// are, so the same log gives the same report each time. The commits of
    /// one worldline are in the order of its ticks. A request with a false
    /// application basis that lost a conflict changed nothing and is not
    /// listed. The host itself makes no such commit. Without a runtime WAL
    /// there is nothing to report.
    #[must_use]
    pub fn commits_on_false_basis(&self) -> &[FalseBasisCommit] {
        &self.commits_on_false_basis
    }
}
