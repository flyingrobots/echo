// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The operations every implementation of the contract answers.

use crate::{
    CausalSiteId, FileContentIntentReceipt, FileContentProjection, FileContentProposal,
    FileDiscoveryError, FileName, FileNameReadError, FileNameReading, FileProposalError,
    FileReadError, FileSessionError, FileSessionId, FileSiteId, InMemoryFileAperture,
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
    /// closed, was never issued or is of another life of the aperture, and
    /// [`FileSessionError::Denied`] when it was opened under another
    /// authority than the caller's aperture is bound to. That is compared
    /// before anything else is looked at.
    fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError>;

    /// Ends a session whose issuer is finished with every operation in it.
    /// Closing one that is not live changes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`FileSessionError::NotRecorded`] when it could not be recorded.
    /// An implementation with storage records a close durably before it
    /// gives the session's place away. One without has nothing to fail.
    /// Returns [`FileSessionError::Denied`] as
    /// [`FileAperture::confirm_session`] does.
    fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError>;

    /// Resolves a host file site to the causal site its binding names.
    ///
    /// A caller learns from the answer whether a file is there, so an
    /// aperture that enforces a policy asks for the authority to discover the
    /// site. The authority to read its content is not enough. A caller
    /// supplies its authority with the aperture it holds, and an aperture
    /// decides it before it looks at whether the site is there.
    ///
    /// # Errors
    ///
    /// Returns a [`FileDiscoveryError`] when it names no causal site.
    /// [`FileDiscoveryError::Denied`] is the same for a site that is there
    /// and for one that is not.
    fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileDiscoveryError>;

    /// Reads the causal site `site_id` resolves to, and issues the basis
    /// token of that reading.
    ///
    /// An aperture that enforces a policy asks for the authority to read the
    /// site's content. A caller that has it and may not discover the site is
    /// told of no absence.
    ///
    /// # Errors
    ///
    /// Returns a [`FileReadError`] when there is no reading for the caller.
    /// [`FileReadError::Denied`] is the same for a site that is there and for
    /// one that is not. No basis token is issued with any error.
    fn projection(&mut self, site_id: FileSiteId) -> Result<FileContentProjection, FileReadError>;

    /// Reads what `name` leads to, and issues the basis token of that reading.
    ///
    /// That it leads to nothing is an answer like the others, with a basis. A
    /// vacated name and one that was never used both lead to nothing, and their
    /// bases differ. A caller can work out from the basis which of the two it is.
    /// Reading a name makes none, and gives no file one.
    ///
    /// An aperture that enforces a policy asks for the authority to discover the
    /// name before it looks at the name, its group or whether it has names. The
    /// authority to read content is not enough.
    ///
    /// # Errors
    ///
    /// Returns a [`FileNameReadError`] when there is no reading for the caller.
    /// [`FileNameReadError::Denied`] is the same whatever the name leads to. An
    /// aperture without names answers every caller that may discover the name
    /// with [`FileNameReadError::WithoutNames`].
    fn read_name(&mut self, name: &FileName) -> Result<FileNameReading, FileNameReadError>;

    /// Decides desired content against the basis its writer read. The refusal
    /// of an operation is a decision and arrives in the receipt.
    ///
    /// An aperture that enforces a policy asks for the authority the proposal
    /// claims before it looks at what the proposal names: the site, the
    /// token, the session or the operation. The authority has to be the one
    /// the caller's aperture is bound to, and the one the session was opened
    /// under. Knowing the identity of a session gives nobody the use of it. A
    /// proposal without that authority gets
    /// [`FileProposalError::Denied`]. It is no operation then: it takes no
    /// operation ID, acknowledges nothing, and is denied for as long as the
    /// authority is what it is. The denial says nothing of an earlier
    /// submission under that ID.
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
        Self::close_session(self, session)
    }

    fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileDiscoveryError> {
        Self::resolve(self, site_id).map_err(FileDiscoveryError::Unresolved)
    }

    fn projection(&mut self, site_id: FileSiteId) -> Result<FileContentProjection, FileReadError> {
        self.issue_reading(site_id)
            .map_err(FileReadError::Unresolved)
    }

    fn read_name(&mut self, name: &FileName) -> Result<FileNameReading, FileNameReadError> {
        Self::read_name(self, name)
    }

    fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        Self::propose_content(self, proposal)
    }
}
