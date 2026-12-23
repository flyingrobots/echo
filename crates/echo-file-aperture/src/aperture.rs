// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The operations every implementation of the contract answers.

use crate::{
    CausalSiteId, FileApertureError, FileBindingFailure, FileContentIntentReceipt,
    FileContentProjection, FileContentProposal, FileProposalError, FileSessionError, FileSessionId,
    FileSiteId, InMemoryFileAperture,
};

/// An implementation of the file-aperture contract.
///
/// It holds what a caller that reads and saves files asks an aperture for.
/// How an aperture comes to hold a file is not in it: the in-memory
/// reference observes host material through a declared binding, and a mount
/// over a runtime declares its files when it opens. What an implementation
/// has to do in each method is what [`crate::conformance`] asserts.
pub trait FileAperture {
    /// Opens a session for one issuer to number its operations in. The
    /// issuer writes it down and confirms it before it proposes anything.
    ///
    /// # Errors
    ///
    /// Returns a [`FileSessionError`] when no session was opened. A session
    /// that is confirmed is never taken away to make room. This method and
    /// the next two return [`FileSessionError::NotRecorded`] when an
    /// implementation with storage cannot record the change.
    fn open_session(&mut self) -> Result<FileSessionId, FileSessionError>;

    /// Confirms that the issuer of `session` has written it down.
    ///
    /// # Errors
    ///
    /// Returns [`FileSessionError::NotLive`] when the session gave way, was
    /// closed or was never issued.
    fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError>;

    /// Ends a session whose issuer is finished with every operation in it.
    /// Closing one that is not live changes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`FileSessionError::NotRecorded`] when it could not be recorded.
    /// An implementation with storage records a close durably before it
    /// gives the session's place away. One without has nothing to fail.
    fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError>;

    /// Resolves a host file site to the causal site its binding names.
    ///
    /// # Errors
    ///
    /// Returns a [`FileBindingFailure`] when it resolves to none.
    fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileBindingFailure>;

    /// Reads the causal site `site_id` resolves to, and issues the basis
    /// token of that reading.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::UnresolvedFileSite`] when `site_id`
    /// resolves to no causal site.
    fn projection(
        &mut self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileApertureError>;

    /// Decides desired content against the basis its writer read. A refusal
    /// is a decision and arrives in the receipt.
    ///
    /// # Errors
    ///
    /// Returns a [`FileProposalError`] when the proposal got no decision.
    fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError>;
}

impl FileAperture for InMemoryFileAperture {
    fn open_session(&mut self) -> Result<FileSessionId, FileSessionError> {
        Self::open_session(self)
    }

    fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        Self::confirm_session(self, session)
    }

    fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        Self::close_session(self, session);
        Ok(())
    }

    fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileBindingFailure> {
        Self::resolve(self, site_id)
    }

    fn projection(
        &mut self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileApertureError> {
        Self::projection(self, site_id)
    }

    fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        Self::propose_content(self, proposal)
    }
}
