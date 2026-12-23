// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The contract's reads and proposals, answered from the runtime.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileBasisToken, FileBindingFailure, FileCapabilityRef,
    FileCommitId, FileContentDecision, FileContentDigest, FileContentIntentReceipt,
    FileContentProjection, FileContentProposal, FileContractVersion, FileEvidence, FileEvidenceGap,
    FileEvidenceRef, FileObstructionReason, FileOpticAperture, FileOpticLaw, FileProposalError,
    FileReadingKey, FileRuntimeEvidence, FileSettlementTick, FileSiteId, FileSiteIdentityPosture,
    FileStateRoot, FileSubmissionId,
};
use warp_core::{EchoOperationEvaluationBasisV1, Hash};

use crate::directory::{self, Creation};
use crate::genesis::{FileGenesis, FileGenesisId};
use crate::names::{authority_grant, operation_key, request_digest, revision, Point};
use crate::runtime::{
    atom_digest, point_of, Commit, Decided, Failure, Log, NoRead, Runtime, Settlement,
};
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
pub struct RuntimeFileAperture {
    runtime: Runtime,
    genesis: FileGenesisId,
    /// The bindings that are held.
    bindings: BTreeMap<FileSiteId, Bound>,
    /// Every binding the genesis declared, held or not. An operation the log
    /// holds is answered with the one it was made through.
    declared: BTreeMap<FileSiteId, Bound>,
    origins: BTreeMap<FileBasisToken, Origin>,
}

impl fmt::Debug for RuntimeFileAperture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeFileAperture")
            .field("genesis", &self.genesis)
            .field("files", &self.bindings.len())
            .finish_non_exhaustive()
    }
}

impl RuntimeFileAperture {
    /// Creates an aperture in `directory`, which has to exist and be empty,
    /// and opens it. Proposals are admitted under `granted` and no other
    /// capability.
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
        granted: FileCapabilityRef,
    ) -> Result<Self, OpenError> {
        let creation = Creation::start(directory, genesis)?;
        let aperture = Self::start(genesis, granted, Log::New(&creation.log()))?;
        creation.finish()?;
        Ok(aperture)
    }

    /// Opens the aperture that was created in `directory`, and recovers
    /// everything it accepted. It creates none.
    ///
    /// A proposal the log holds without a decision is decided here, under
    /// `granted`, before anybody reads or proposes. So no later proposal
    /// shares its Tick. Under another capability than the one it was made
    /// with, it is denied, and stays denied.
    ///
    /// `granted` is not stored. The host names it each time.
    ///
    /// # Errors
    ///
    /// Returns an [`OpenError`] when the directory holds no complete
    /// aperture, another process has it open, or its log and genesis cannot
    /// both be used.
    pub fn open(directory: &Path, granted: FileCapabilityRef) -> Result<Self, OpenError> {
        let (genesis, log) = directory::read(directory)?;
        let mut aperture = Self::start(&genesis, granted, Log::Existing(&log))?;
        aperture
            .runtime
            .settle_undecided()
            .map_err(|detail| OpenError::Runtime { detail })?;
        Ok(aperture)
    }

    /// An aperture whose log is in memory. Everything it accepts is gone
    /// when it is dropped.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::Runtime`] when the runtime refuses the genesis.
    pub fn ephemeral(genesis: &FileGenesis, granted: FileCapabilityRef) -> Result<Self, OpenError> {
        Self::start(genesis, granted, Log::InMemory)
    }

    fn start(
        genesis: &FileGenesis,
        granted: FileCapabilityRef,
        log: Log<'_>,
    ) -> Result<Self, OpenError> {
        let runtime = Runtime::start(genesis, granted, log)?;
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
        })
    }

    /// The identity of what the files first held.
    #[must_use]
    pub fn genesis(&self) -> FileGenesisId {
        self.genesis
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
    /// Returns [`FileProposalError::MalformedRequest`] for a site no file
    /// has, and [`FileProposalError::InfrastructureFailure`] when the runtime
    /// cannot show the content.
    pub fn projection(
        &mut self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileProposalError> {
        let bound = *self
            .bindings
            .get(&site_id)
            .ok_or(FileProposalError::MalformedRequest(
                FileApertureError::UnresolvedFileSite {
                    site_id,
                    failure: FileBindingFailure::Missing,
                },
            ))?;
        let read = self
            .runtime
            .read(bound.causal_site)
            .map_err(infrastructure)?;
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
    /// with. If not, the proposal is denied. It is then no operation: nothing
    /// it names is looked at, and nothing is submitted or remembered.
    ///
    /// Otherwise it submits the proposal and runs one Tick. When an earlier
    /// Tick failed, it first decides the proposal of that one. A proposal for
    /// a site or on a token this aperture does not know is submitted too, for
    /// the runtime to obstruct. An operation the log holds is not submitted
    /// again. It gets the decision it first got.
    ///
    /// The session a proposal names is part of its identity and is not
    /// checked. The crate's README names what fills that gap.
    ///
    /// # Errors
    ///
    /// - [`FileProposalError::MalformedRequest`] for another contract
    ///   version, an operation that was submitted with other input, or more
    ///   than [`MAX_CONTENT_BYTES`]. Nothing is submitted.
    /// - [`FileProposalError::InfrastructureFailure`] when the runtime failed
    ///   before it was given the proposal, or refused it for a reason that is
    ///   not the caller's. The site is as it was.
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
        if !self.runtime.admits(proposal.capability) {
            let nothing = FileRuntimeEvidence::unavailable(FileEvidenceGap::NotSubmitted);
            let denial = refusal(FileObstructionReason::PolicyDenied);
            return Ok(receipt(proposal, denial, nothing));
        }
        let occurrence = (
            operation_key(proposal.operation_id),
            request_digest(proposal),
        );
        let recorded = match self.runtime.recorded(occurrence.0) {
            Ok(Some((_, input))) if input != occurrence.1 => {
                return Err(malformed(FileApertureError::OperationIdReused {
                    operation_id: proposal.operation_id,
                }));
            }
            Ok(recorded) => recorded.map(|(submission, _)| submission),
            Err(detail) => return Err(infrastructure(detail)),
        };
        if proposal.bytes.len() > MAX_CONTENT_BYTES {
            return Err(malformed(FileApertureError::ContentTooLarge {
                len: proposal.bytes.len() as u64,
                limit: MAX_CONTENT_BYTES as u64,
            }));
        }
        let submission = if let Some(submission) = recorded {
            submission
        } else {
            // An earlier proposal can be in the log undecided, when its Tick
            // failed. This one is not submitted before that one is decided.
            self.runtime.settle_undecided().map_err(infrastructure)?;
            self.submit(proposal, occurrence).map_err(indeterminate)?
        };
        self.settle(proposal, submission)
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
                    infrastructure("the log holds a save of a site nobody declared".to_owned())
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
mod shared_tick_tests;
