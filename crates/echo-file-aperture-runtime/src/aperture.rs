// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The contract's reads and proposals, answered from the runtime.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU64;
use std::path::Path;

use echo_file_aperture::{
    CausalSiteId, FileAperture, FileApertureError, FileApertureIncarnation, FileBasisToken,
    FileBindingFailure, FileCapabilityRef, FileCommitId, FileContentDecision, FileContentDigest,
    FileContentIntentReceipt, FileContentProjection, FileContentProposal, FileContractVersion,
    FileDiscoveryError, FileEvidence, FileEvidenceGap, FileEvidenceRef, FileName,
    FileNameReadError, FileNameReading, FileObstructionReason, FileOperationId, FileOpticAperture,
    FileOpticLaw, FileProposalError, FileReadError, FileReadingKey, FileRuntimeEvidence,
    FileSessionError, FileSessionId, FileSessionLimits, FileSettlementTick, FileSiteId,
    FileSiteIdentityPosture, FileStateRoot, FileSubmissionId,
};
use warp_core::{EchoOperationEvaluationBasisV1, Hash};

use crate::directory::{self, Creation};
use crate::disk::Disk;
use crate::genesis::{FileGenesis, FileGenesisId};
use crate::names::{authority_grant, operation_key, request_digest, revision, Point};
use crate::runtime::{
    atom_digest, point_of, Commit, Decided, Failure, Log, NoRead, Runtime, SessionState, Settlement,
};
use crate::sessions::{LiveSessionState, Sessions, SessionsUnavailable, Standing};
use crate::{OpenError, MAX_CONTENT_BYTES};

/// The site a host file site is bound to.
#[derive(Clone, Copy, Debug)]
struct Bound {
    causal_site: CausalSiteId,
    posture: FileSiteIdentityPosture,
}

/// What a basis token stands for: the site that was read, the basis the
/// runtime named, and the digest of what the site held.
#[derive(Clone, Copy, Debug)]
struct Origin {
    causal_site: CausalSiteId,
    basis: EchoOperationEvaluationBasisV1,
    atom_digest: Hash,
}

/// Files held in one worldline of a trusted runtime.
///
/// It remembers the origin of every basis token it issued while it is open.
/// It does not remember them across a restart. A token from before one is
/// answered as an unknown basis until the site is read again at the same
/// coordinate, which issues the same token.
///
/// When the log fails to take a proposal or a Tick, nobody here knows whether
/// it has the record. From then on the aperture answers for the operations it
/// holds, calls every other one unknown, and neither reads nor changes
/// anything, until the host opens it again.
///
/// Known gap: the next host decides an operation whose outcome the log does
/// not establish, which should stay unknown. That is so when a part of its
/// submission or of its decision is in the log, and when the submission is
/// whole and nothing of a decision is there. The README says more.
pub struct RuntimeFileAperture {
    runtime: Runtime,
    genesis: FileGenesisId,
    /// The bindings that are held.
    bindings: BTreeMap<FileSiteId, Bound>,
    /// Every binding the genesis declared, held or not. An operation the log
    /// holds is answered with the one it was made through.
    declared: BTreeMap<FileSiteId, Bound>,
    origins: BTreeMap<FileBasisToken, Origin>,
    sessions: Sessions,
}

impl fmt::Debug for RuntimeFileAperture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeFileAperture")
            .field("genesis", &self.genesis)
            .field("files", &self.bindings.len())
            .field("sessions", &self.sessions)
            .finish_non_exhaustive()
    }
}

impl RuntimeFileAperture {
    /// Creates an aperture in `directory`, which has to exist and be empty,
    /// and opens it. Proposals are admitted under `granted` and no other
    /// capability.
    ///
    /// `store` names what is created, in sixteen bytes that the host gives no
    /// other store. It is kept in the directory, once beside the genesis and once
    /// in the log, and is part of every session identity, so two stores never
    /// issue the same one. A copy of the
    /// directory has the same name, and nothing here notices that.
    ///
    /// `limits` are those of `granted`. Each authority has its own, and a
    /// host names them each time it opens the aperture.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::NotEmpty`] when the directory holds anything, and
    /// changes nothing then. After any other error the directory can hold a
    /// part of a creation, which is not repaired. When only the last step
    /// failed, it holds an aperture that opens.
    pub fn create(
        directory: &Path,
        genesis: &FileGenesis,
        store: FileApertureIncarnation,
        granted: FileCapabilityRef,
        limits: FileSessionLimits,
    ) -> Result<Self, OpenError> {
        Self::create_on(&Disk::default(), directory, genesis, store, granted, limits)
    }

    fn create_on(
        disk: &Disk,
        directory: &Path,
        genesis: &FileGenesis,
        store: FileApertureIncarnation,
        granted: FileCapabilityRef,
        limits: FileSessionLimits,
    ) -> Result<Self, OpenError> {
        let creation = Creation::start(disk, directory, genesis, store)?;
        let sessions = Sessions::new(store, granted, limits);
        let aperture = Self::start(
            genesis,
            store,
            granted,
            sessions,
            Log::New((disk.log)(&creation.log())),
        )?;
        creation.finish()?;
        Ok(aperture)
    }

    /// Opens the aperture that was created in `directory`, and recovers
    /// everything it accepted. It creates none.
    ///
    /// A proposal the log holds without a decision is decided here, under
    /// `granted`, before anybody reads or proposes. So no later proposal
    /// shares its Tick. Under another capability than the one it was made
    /// with, it is denied, and stays denied. That is a known gap, whether the
    /// log had an unfinished decision of it or none: its outcome should be
    /// unknown. flyingrobots/echo#1838 corrects it.
    ///
    /// `granted` and `limits` are not stored. The host names them each time.
    /// A session belongs to the authority it was opened under and waits for
    /// it: one of another is denied here, and takes no place among `limits`.
    ///
    /// # Errors
    ///
    /// Returns an [`OpenError`] when the directory holds no complete
    /// aperture, another process has it open, or its log and genesis cannot
    /// both be used.
    pub fn open(
        directory: &Path,
        granted: FileCapabilityRef,
        limits: FileSessionLimits,
    ) -> Result<Self, OpenError> {
        Self::open_on(&Disk::default(), directory, granted, limits)
    }

    fn open_on(
        disk: &Disk,
        directory: &Path,
        granted: FileCapabilityRef,
        limits: FileSessionLimits,
    ) -> Result<Self, OpenError> {
        let (genesis, store, log) = directory::read(disk, directory)?;
        let sessions = Sessions::new(store, granted, limits);
        let mut aperture = Self::start(
            &genesis,
            store,
            granted,
            sessions,
            Log::Existing((disk.log)(&log)),
        )?;
        aperture
            .runtime
            .settle_undecided()
            .map_err(|detail| OpenError::Runtime { detail })?;
        Ok(aperture)
    }

    /// An aperture whose log is in memory. Everything it accepts is gone
    /// when it is dropped, its sessions too. So the next one needs another
    /// `store`.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::Runtime`] when the runtime refuses the genesis.
    pub fn ephemeral(
        genesis: &FileGenesis,
        store: FileApertureIncarnation,
        granted: FileCapabilityRef,
        limits: FileSessionLimits,
    ) -> Result<Self, OpenError> {
        let sessions = Sessions::new(store, granted, limits);
        Self::start(genesis, store, granted, sessions, Log::InMemory)
    }

    fn start(
        genesis: &FileGenesis,
        store: FileApertureIncarnation,
        granted: FileCapabilityRef,
        sessions: Sessions,
        log: Log,
    ) -> Result<Self, OpenError> {
        let runtime = Runtime::start(genesis, store, granted, log)?;
        let bindings: BTreeMap<_, _> = genesis
            .files()
            .iter()
            .map(|file| {
                let bound = Bound {
                    causal_site: file.causal_site,
                    posture: file.posture,
                };
                (file.host_site, bound)
            })
            .collect();
        Ok(Self {
            runtime,
            genesis: genesis.id(),
            declared: bindings.clone(),
            bindings,
            origins: BTreeMap::new(),
            sessions,
        })
    }

    /// The identity of what the files first held.
    #[must_use]
    pub fn genesis(&self) -> FileGenesisId {
        self.genesis
    }

    /// Opens a session for one issuer to number its operations in, and
    /// returns once the log durably holds that it was issued.
    ///
    /// When the authority has as many as its limit, its oldest one that was
    /// never confirmed is closed for it. A session of another authority never
    /// gives way.
    ///
    /// # Errors
    ///
    /// - [`FileSessionError::NoRoom`] when every session of this authority is
    ///   confirmed. It names the limit of this authority. If it names 1024 and
    ///   that is not the limit the host gave, the log is full: it holds 1024
    ///   sessions of all authorities together. That is the one answer in
    ///   which the sessions of others show.
    /// - [`FileSessionError::NotRecorded`] when the log did not take it. An
    ///   unconfirmed one can have given way by then.
    pub fn open_session(&mut self) -> Result<FileSessionId, FileSessionError> {
        self.sessions.open(&mut self.runtime)
    }

    /// The sessions of this aperture's authority that are not closed, in the
    /// order they were opened. An issuer that lost the identities it was
    /// given finds them here, to close them. Sessions of other authorities
    /// are not in it, and nothing says that there are any.
    ///
    /// A session in the list can belong to another user of the same authority
    /// that is still running. Closing it gives up every outcome that one
    /// waits for, so it is for the owner of the authority to decide. No
    /// confirmed session closes by itself.
    ///
    /// # Errors
    ///
    /// [`SessionsUnavailable`] when the log cannot say.
    pub fn live_sessions(
        &self,
    ) -> Result<Vec<(FileSessionId, LiveSessionState)>, SessionsUnavailable> {
        self.sessions.live(&self.runtime)
    }

    /// Records that the issuer of `session` has written it down.
    ///
    /// # Errors
    ///
    /// - [`FileSessionError::Denied`] when it was opened under another
    ///   authority. Nothing of it is looked at.
    /// - [`FileSessionError::NotLive`] when it is closed, was never issued,
    ///   or is of another store.
    /// - [`FileSessionError::NotRecorded`] when the log did not take it.
    pub fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        self.sessions.confirm(&mut self.runtime, session)
    }

    /// Ends a session whose issuer is finished with every operation in it.
    /// One the log holds undecided is decided first.
    ///
    /// # Errors
    ///
    /// [`FileSessionError::Denied`] and [`FileSessionError::NotRecorded`], as
    /// [`RuntimeFileAperture::confirm_session`] says.
    pub fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        self.sessions.close(&mut self.runtime, session)
    }

    /// Resolves a host file site to the causal site it is bound to.
    ///
    /// # Errors
    ///
    /// Returns [`FileBindingFailure::Missing`] when no file has that site.
    pub fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileBindingFailure> {
        self.bindings
            .get(&site_id)
            .map(|bound| bound.causal_site)
            .ok_or(FileBindingFailure::Missing)
    }

    /// Reads what the site holds now, and issues the token for this read.
    ///
    /// # Errors
    ///
    /// Returns [`FileReadError::Unresolved`] for a site no file has, and
    /// [`FileReadError::StorageFailed`] when the runtime cannot show the
    /// content, and for every site after the log failed. What is in memory can
    /// then be older than what the next host finds.
    pub fn projection(
        &mut self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileReadError> {
        let bound = *self
            .bindings
            .get(&site_id)
            .ok_or(FileReadError::Unresolved(FileBindingFailure::Missing))?;
        let read = self
            .runtime
            .read(bound.causal_site)
            .map_err(|detail| FileReadError::StorageFailed { detail })?;
        let origin = Origin {
            causal_site: bound.causal_site,
            basis: read.basis,
            atom_digest: atom_digest(&read.bytes),
        };
        let projection = reading(site_id, bound, point_of(&read.basis), read.bytes);
        self.origins.insert(projection.basis, origin);
        Ok(projection)
    }

    /// Decides a proposal to replace a site's content.
    ///
    /// Echo's policy is asked first whether it admits the capability the
    /// proposal claims, which has to be the one this aperture was opened
    /// with. The session has to be one of that authority too. If not, the
    /// proposal is denied. It is then no operation: nothing it names is looked
    /// at, and nothing is submitted or remembered.
    ///
    /// Then the session is looked up in the log, and what the proposal
    /// acknowledges in it is checked and taken.
    ///
    /// Otherwise it submits the proposal and runs one Tick. A proposal for
    /// a site or on a token this aperture does not know is submitted too, for
    /// the runtime to obstruct. An operation the log holds is not submitted
    /// again. It gets the decision it first got.
    ///
    /// # Errors
    ///
    /// - [`FileProposalError::Denied`] when the policy does not admit the
    ///   capability, or the session was opened under another authority. It
    ///   says nothing of an earlier submission.
    /// - [`FileProposalError::MalformedRequest`] for another contract
    ///   version, more than [`MAX_CONTENT_BYTES`], an acknowledgement of an
    ///   operation that was not decided, a session that was never issued or
    ///   never confirmed, or an operation that was submitted with other
    ///   input. Nothing is submitted.
    /// - [`FileProposalError::OutcomeUnknown`] in a session of another store,
    ///   for an operation the log does not hold in a session that is closed,
    ///   and for one this host does not hold after the log failed or while it
    ///   cannot be read. One it holds gets its receipt.
    /// - [`FileProposalError::WindowFull`] for a new operation that is too far
    ///   past the last one the caller acknowledged since the aperture was
    ///   opened.
    /// - [`FileProposalError::InfrastructureFailure`] when the runtime was
    ///   never given the operation, because an earlier one could not be
    ///   decided, or when it refused it for a reason that is not the
    ///   caller's. The operation changed nothing.
    /// - [`FileProposalError::IndeterminateSettlement`] when the proposal may
    ///   be in the log and its decision is not known.
    pub fn propose_content(
        &mut self,
        proposal: &FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        if proposal.contract_version != FileContractVersion::CURRENT {
            return Err(malformed(FileApertureError::UnsupportedContractVersion {
                version: proposal.contract_version,
            }));
        }
        // Everything below looks at what the proposal names.
        let operation_id = proposal.operation_id;
        let session = operation_id.session();
        if !self.runtime.admits(proposal.capability) || !self.sessions.owns(session) {
            return Err(FileProposalError::Denied);
        }
        if proposal.bytes.len() > MAX_CONTENT_BYTES {
            return Err(malformed(FileApertureError::ContentTooLarge {
                len: proposal.bytes.len() as u64,
                limit: MAX_CONTENT_BYTES as u64,
            }));
        }
        let number = operation_id.number();
        let acknowledged = proposal.acknowledged_through;
        if acknowledged >= number.get() {
            return Err(malformed(FileApertureError::UnsettledAcknowledged {
                session,
                number,
            }));
        }
        let unknown = FileProposalError::OutcomeUnknown { operation_id };
        let occurrence = (operation_key(operation_id), request_digest(proposal));
        let Ok(standing) = self.sessions.standing(&self.runtime, session) else {
            // The log failed or cannot be read. What this host holds of the
            // operation is still true. It proves nothing of one that it does
            // not hold.
            let submission = self.recorded(operation_id, occurrence)?.ok_or(unknown)?;
            return self.settle(proposal, submission);
        };
        let decides = match standing {
            Standing::Elsewhere => return Err(unknown),
            Standing::NeverIssued => {
                return Err(malformed(FileApertureError::UnknownSession { session }));
            }
            Standing::Here(SessionState::Closed) => false,
            Standing::Here(state) => {
                self.check_acknowledgement(operation_id, acknowledged)?;
                if state != SessionState::Confirmed {
                    return Err(malformed(FileApertureError::UnconfirmedSession { session }));
                }
                true
            }
        };
        let recorded = self.recorded(operation_id, occurrence)?;
        // The proposal is well formed, so its acknowledgement is taken, also
        // when it gets no decision itself.
        let last = decides.then(|| self.sessions.acknowledge(session, acknowledged));
        let submission = if let Some(submission) = recorded {
            submission
        } else {
            // The log holds every operation that was submitted. So this one is
            // new, and it is not among the acknowledged ones.
            let Some(last) = last else {
                return Err(unknown);
            };
            if number.get() > last {
                return Err(FileProposalError::WindowFull { operation_id, last });
            }
            // An earlier proposal can be in the log undecided. This one is not
            // submitted before that one is decided.
            // If that fails, this host has sent nothing for this one: its log
            // was in order and did not hold it. An earlier host may have, and
            // left an unfinished piece. The report of the log names it, and
            // is not asked here.
            self.runtime.settle_undecided().map_err(infrastructure)?;
            self.submit(proposal, occurrence).map_err(indeterminate)?
        };
        self.settle(proposal, submission)
    }

    /// The submission this host holds for an operation, if it holds one.
    fn recorded(
        &self,
        operation_id: FileOperationId,
        (key, input): (Hash, Hash),
    ) -> Result<Option<Hash>, FileProposalError> {
        match self.runtime.recorded(key) {
            Ok(Some((_, held))) if held != input => {
                Err(malformed(FileApertureError::OperationIdReused {
                    operation_id,
                }))
            }
            Ok(recorded) => Ok(recorded.map(|(submission, _)| submission)),
            Err(_) => Err(FileProposalError::OutcomeUnknown { operation_id }),
        }
    }

    /// Refuses an acknowledgement of an operation that was not decided. The
    /// log answers for each, so the first one after a restart looks at every
    /// operation of the session it covers.
    fn check_acknowledgement(
        &self,
        proposed: FileOperationId,
        through: u64,
    ) -> Result<(), FileProposalError> {
        let session = proposed.session();
        // It ends at the first number the log has no decision for, so it
        // takes no more steps than the session has operations.
        let mut next = NonZeroU64::MIN.saturating_add(self.sessions.acknowledged(session));
        while next.get() <= through {
            let key = operation_key(FileOperationId::new(session, next));
            let decided =
                self.runtime
                    .is_decided(key)
                    .map_err(|_| FileProposalError::OutcomeUnknown {
                        operation_id: proposed,
                    })?;
            if !decided {
                return Err(malformed(FileApertureError::UnsettledAcknowledged {
                    session,
                    number: next,
                }));
            }
            next = next.saturating_add(1);
        }
        Ok(())
    }

    /// Submits a proposal the log does not hold.
    fn submit(
        &mut self,
        proposal: &FileContentProposal,
        occurrence: (Hash, Hash),
    ) -> Result<Hash, Failure> {
        let grant = authority_grant(proposal.capability);
        let bytes = proposal.bytes.clone();
        match self.origin(proposal) {
            Ok(origin) => self.runtime.submit(
                origin.causal_site,
                origin.basis,
                origin.atom_digest,
                grant,
                occurrence,
                bytes,
            ),
            Err(why) => self.runtime.submit_unread(why, grant, occurrence, bytes),
        }
    }

    /// The read `proposal` was made on, or why there is none.
    fn origin(&self, proposal: &FileContentProposal) -> Result<Origin, NoRead> {
        let site_id = proposal.site_id;
        let bound = self.bindings.get(&site_id);
        let causal_site = bound.ok_or(NoRead::UnresolvedSite(site_id))?.causal_site;
        self.origins
            .get(&proposal.basis)
            .copied()
            .filter(|from| from.causal_site == causal_site)
            .ok_or(NoRead::UnknownBasis(causal_site))
    }

    /// Runs a Tick when `submission` still needs one, and answers with how it
    /// was settled.
    fn settle(
        &mut self,
        proposal: &FileContentProposal,
        submission: Hash,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        let settlement = |runtime: &Runtime| {
            runtime
                .settlement(&submission, &proposal.bytes)
                .map_err(indeterminate)
        };
        let settled = if let Some(settled) = settlement(&self.runtime)? {
            settled
        } else {
            self.runtime.tick().map_err(indeterminate)?;
            let settled = settlement(&self.runtime)?.ok_or_else(|| {
                indeterminate("the runtime ran a Tick and did not decide it".to_owned())
            })?;
            self.runtime.all_decided();
            settled
        };
        let evidence = |decided| refused_in(submission, decided);
        // The log holds a record of a refusal at admission. The runtime gives
        // its host no name for that record.
        let refused_at_admission = |reason| {
            let runtime = FileRuntimeEvidence {
                reference: FileEvidence::Unavailable(FileEvidenceGap::NotReported),
                submission: FileEvidence::Available(FileSubmissionId::from_bytes(submission)),
                ..FileRuntimeEvidence::unavailable(FileEvidenceGap::Refused)
            };
            receipt(proposal, refusal(reason), runtime)
        };
        Ok(match settled {
            Settlement::Committed(commit) => {
                let bound = *self.declared.get(&proposal.site_id).ok_or_else(|| {
                    indeterminate("the log holds a save of a site nobody declared".to_owned())
                })?;
                self.accept(proposal, bound, submission, &commit)
            }
            Settlement::Stale(decided) => receipt(
                proposal,
                refusal(FileObstructionReason::StaleBasis),
                evidence(decided),
            ),
            Settlement::Conflict(decided) => receipt(
                proposal,
                refusal(FileObstructionReason::FootprintConflict),
                evidence(decided),
            ),
            Settlement::UnresolvedSite => {
                refused_at_admission(FileObstructionReason::UnresolvedSite)
            }
            Settlement::UnknownBasis => refused_at_admission(FileObstructionReason::UnknownBasis),
            // It had authority when it was submitted, and the host granted
            // another one by the time it was decided.
            Settlement::Denied => refused_at_admission(FileObstructionReason::PolicyDenied),
            Settlement::Broken(detail) => return Err(infrastructure(detail)),
        })
    }

    /// The receipt of a commit. The operation has one input, so the commit
    /// wrote the proposed bytes or found them there.
    fn accept(
        &mut self,
        proposal: &FileContentProposal,
        bound: Bound,
        submission: Hash,
        commit: &Commit,
    ) -> FileContentIntentReceipt {
        // This read keeps the origin of the token the receipt carries, when
        // the site is still where the commit left it. The answer does not
        // depend on it: on a retry the site can hold what somebody saved
        // since. If it fails, the token is unknown until the site is read.
        let _ = self.projection(proposal.site_id);
        let bytes = proposal.bytes.clone();
        let after = Point {
            tick: commit.tick,
            commit: commit.id,
            state_root: commit.state_root_after,
        };
        let (decision, settled) = match commit.unchanged_since {
            Some(read) => (
                FileContentDecision::Unchanged {
                    projection: reading(proposal.site_id, bound, read, bytes),
                },
                // The revision is the one the site had, which the runtime
                // does not name.
                FileEvidence::Unavailable(FileEvidenceGap::NotReported),
            ),
            None => (
                FileContentDecision::Committed {
                    projection: reading(proposal.site_id, bound, after, bytes),
                },
                FileEvidence::Available(revision(bound.causal_site, &commit.id)),
            ),
        };
        let root = |root| FileEvidence::Available(FileStateRoot::from_bytes(root));
        let runtime = FileRuntimeEvidence {
            reference: FileEvidence::Available(FileEvidenceRef::from_bytes(commit.receipt_digest)),
            submission: FileEvidence::Available(FileSubmissionId::from_bytes(submission)),
            commit: FileEvidence::Available(FileCommitId::from_bytes(commit.id)),
            state_root_before: root(commit.state_root_before),
            state_root_after: root(commit.state_root_after),
            tick: FileEvidence::Available(FileSettlementTick::from_u64(commit.tick)),
        };
        FileContentIntentReceipt {
            settled_revision: settled,
            ..receipt(proposal, decision, runtime)
        }
    }
}

impl FileAperture for RuntimeFileAperture {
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
        Self::projection(self, site_id)
    }

    /// A genesis cannot state names yet, so no aperture here has any.
    fn read_name(&mut self, _: &FileName) -> Result<FileNameReading, FileNameReadError> {
        Err(FileNameReadError::WithoutNames)
    }

    fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        Self::propose_content(self, &proposal)
    }
}

/// A receipt with no settled revision, as a refusal has none.
fn receipt(
    proposal: &FileContentProposal,
    decision: FileContentDecision,
    runtime: FileRuntimeEvidence,
) -> FileContentIntentReceipt {
    FileContentIntentReceipt {
        operation_id: proposal.operation_id,
        site_id: proposal.site_id,
        previous_basis: proposal.basis,
        input_digest: FileContentDigest::for_bytes(&proposal.bytes),
        decision,
        // The runtime does not say which commit last wrote the site before
        // the read, so there is no name for that revision.
        prior_revision: FileEvidence::Unavailable(FileEvidenceGap::NotReported),
        settled_revision: FileEvidence::Unavailable(FileEvidenceGap::Refused),
        runtime,
    }
}

/// What the runtime reports about a refusal it evaluated. It names the Tick
/// that decided it and that Tick's commit, and not its state roots.
fn refused_in(submission: Hash, decided: Option<Decided>) -> FileRuntimeEvidence {
    let unnamed = FileRuntimeEvidence {
        submission: FileEvidence::Available(FileSubmissionId::from_bytes(submission)),
        ..FileRuntimeEvidence::unavailable(FileEvidenceGap::NotReported)
    };
    match decided {
        None => unnamed,
        Some(at) => FileRuntimeEvidence {
            reference: FileEvidence::Available(FileEvidenceRef::from_bytes(at.receipt_digest)),
            commit: FileEvidence::Available(FileCommitId::from_bytes(at.commit)),
            tick: FileEvidence::Available(FileSettlementTick::from_u64(at.tick)),
            ..unnamed
        },
    }
}

/// The reading of `bound` through `site_id` at `point`, where it held
/// `bytes`.
fn reading(
    site_id: FileSiteId,
    bound: Bound,
    point: Point,
    bytes: Vec<u8>,
) -> FileContentProjection {
    let coordinate = point.coordinate();
    let content_digest = FileContentDigest::for_bytes(&bytes);
    FileContentProjection {
        site_id,
        site_identity_posture: bound.posture,
        reading: FileReadingKey {
            causal_site: bound.causal_site,
            coordinate,
            law: FileOpticLaw::CONTENT,
            aperture: FileOpticAperture::WHOLE_SITE,
        },
        basis: FileBasisToken::derive(bound.causal_site, coordinate, content_digest),
        content_digest,
        byte_len: bytes.len() as u64,
        bytes,
    }
}

fn refusal(reason: FileObstructionReason) -> FileContentDecision {
    FileContentDecision::Obstructed { reason }
}

fn malformed(error: FileApertureError) -> FileProposalError {
    FileProposalError::MalformedRequest(error)
}

fn infrastructure(detail: Failure) -> FileProposalError {
    FileProposalError::InfrastructureFailure { detail }
}

fn indeterminate(detail: Failure) -> FileProposalError {
    FileProposalError::IndeterminateSettlement { detail }
}

#[cfg(test)]
mod failed_sync_tests;
#[cfg(test)]
mod shared_tick_tests;
