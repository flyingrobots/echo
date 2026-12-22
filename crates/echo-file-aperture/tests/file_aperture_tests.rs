// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Contract tests for the Echo-owned file aperture.

use echo_file_aperture::{
    FileApertureError, FileContentDecision, FileContentDigest, FileContentProposal,
    FileObstructionReason, FileProposalError, FileSiteId, FileSiteIdentityPosture,
    HostFileFingerprint, HostFileIdentity, HostFileSnapshot, HostObservationPosture,
    InMemoryFileAperture, MaterializationVerificationPosture,
};

/// A test that asks for a decision can fail to build its evidence or fail to
/// get a decision. Both are errors, and neither is a refusal.
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn snapshot(path: &str, bytes: &[u8]) -> Result<HostFileSnapshot, FileApertureError> {
    HostFileSnapshot::new(
        HostFileIdentity::new(path.as_bytes(), None)?,
        bytes.to_vec(),
    )
}

fn identity_with_platform(
    path: &str,
    platform_identity: &[u8],
) -> Result<HostFileIdentity, FileApertureError> {
    HostFileIdentity::new(path.as_bytes(), Some(platform_identity.to_vec()))
}

#[test]
fn platform_identity_keeps_file_site_stable_across_path_move() -> Result<(), FileApertureError> {
    let before_move = identity_with_platform("/tmp/a/demo.txt", b"host-a:dev-1:inode-42")?;
    let after_move = identity_with_platform("/tmp/b/demo.txt", b"host-a:dev-1:inode-42")?;
    let before_resolution = before_move.site_resolution()?;
    let after_resolution = after_move.site_resolution()?;

    assert_eq!(
        before_resolution.file_site_id,
        after_resolution.file_site_id
    );
    assert_eq!(
        before_resolution.posture,
        FileSiteIdentityPosture::PlatformStable
    );
    assert_eq!(
        after_resolution.posture,
        FileSiteIdentityPosture::PlatformStable
    );
    Ok(())
}

#[test]
fn different_platform_identity_wins_over_same_path() -> Result<(), FileApertureError> {
    let first = identity_with_platform("/tmp/demo.txt", b"host-a:dev-1:inode-42")?;
    let second = identity_with_platform("/tmp/demo.txt", b"host-a:dev-1:inode-43")?;

    assert_ne!(first.site_id()?, second.site_id()?);
    assert_eq!(
        first.site_resolution()?.posture,
        FileSiteIdentityPosture::PlatformStable
    );
    Ok(())
}

#[test]
fn path_only_identity_is_explicitly_path_bound() -> Result<(), FileApertureError> {
    let first = HostFileIdentity::new(b"/tmp/demo.txt", None)?;
    let second = HostFileIdentity::new(b"/tmp/demo.txt", None)?;
    let resolution = first.site_resolution()?;

    assert_eq!(resolution.file_site_id, second.site_id()?);
    assert_eq!(resolution.posture, FileSiteIdentityPosture::PathBound);
    Ok(())
}

#[test]
fn path_only_move_creates_distinct_path_bound_sites() -> Result<(), FileApertureError> {
    let before_move = HostFileIdentity::new(b"/tmp/a/demo.txt", None)?;
    let after_move = HostFileIdentity::new(b"/tmp/b/demo.txt", None)?;

    assert_ne!(before_move.site_id()?, after_move.site_id()?);
    assert_eq!(
        before_move.site_resolution()?.posture,
        FileSiteIdentityPosture::PathBound
    );
    assert_eq!(
        after_move.site_resolution()?.posture,
        FileSiteIdentityPosture::PathBound
    );
    Ok(())
}

#[test]
fn platform_site_derivation_does_not_include_path_bytes() -> Result<(), FileApertureError> {
    let identity = identity_with_platform("/tmp/demo.txt", b"host-a:dev-1:inode-42")?;
    let platform_site = FileSiteId::from_platform_identity(b"host-a:dev-1:inode-42")?;
    let path_bound_site = FileSiteId::from_path_bound_evidence(b"/tmp/demo.txt")?;

    assert_eq!(identity.site_id()?, platform_site);
    assert_ne!(identity.site_id()?, path_bound_site);
    Ok(())
}

#[test]
fn host_observation_receipt_exposes_identity_posture() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::default();
    let snapshot = HostFileSnapshot::new(
        identity_with_platform("/tmp/demo.txt", b"host-a:dev-1:inode-42")?,
        b"one".to_vec(),
    )?;

    let receipt = aperture.observe(snapshot)?;

    assert_eq!(
        receipt.site_identity_posture,
        FileSiteIdentityPosture::PlatformStable
    );
    assert_eq!(
        receipt.projection.site_identity_posture,
        FileSiteIdentityPosture::PlatformStable
    );
    Ok(())
}

#[test]
fn empty_platform_identity_is_invalid() {
    let error = HostFileIdentity::new(b"/tmp/demo.txt", Some(Vec::new()));

    assert!(matches!(
        error,
        Err(FileApertureError::EmptyPlatformIdentity)
    ));
}

#[test]
fn unknown_host_file_admits_initial_import_before_projection() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::default();

    let receipt = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;

    assert_eq!(receipt.observation_id, 0);
    assert_eq!(receipt.posture, HostObservationPosture::InitialImport);
    assert_eq!(
        receipt.site_identity_posture,
        FileSiteIdentityPosture::PathBound
    );
    assert_eq!(
        receipt.projection.site_identity_posture,
        FileSiteIdentityPosture::PathBound
    );
    assert_eq!(receipt.projection.bytes, b"one");
    assert_eq!(
        receipt.projection.content_digest,
        receipt.fingerprint.content_digest
    );
    Ok(())
}

#[test]
fn forged_snapshot_fingerprint_cannot_override_observed_bytes() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::default();
    let identity = HostFileIdentity::new(b"/tmp/demo.txt", None)?;
    let forged_metadata = echo_file_aperture::HostFileMetadata { byte_len: 3 };
    let forged_snapshot = HostFileSnapshot {
        identity,
        bytes: b"one".to_vec(),
        metadata: forged_metadata,
        fingerprint: HostFileFingerprint::from_parts(b"two", forged_metadata),
    };

    let receipt = aperture.observe(forged_snapshot)?;

    assert_eq!(receipt.projection.bytes, b"one");
    assert_eq!(
        receipt.projection.content_digest,
        FileContentDigest::for_bytes(b"one")
    );
    assert_eq!(
        receipt.fingerprint.content_digest,
        FileContentDigest::for_bytes(b"one")
    );
    Ok(())
}

#[test]
fn unchanged_host_file_records_no_change_projection() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::default();
    let first = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;

    let second = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;

    assert_eq!(second.observation_id, 1);
    assert_eq!(second.posture, HostObservationPosture::Unchanged);
    assert_eq!(second.projection.basis, first.projection.basis);
    assert_eq!(second.projection.bytes, b"one");
    Ok(())
}

#[test]
fn changed_host_file_admits_external_change_transition() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::default();
    let first = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;

    let second = aperture.observe(snapshot("/tmp/demo.txt", b"two")?)?;

    assert_eq!(second.posture, HostObservationPosture::ExternalChange);
    assert_ne!(second.projection.basis, first.projection.basis);
    assert_eq!(second.projection.bytes, b"two");
    Ok(())
}

#[test]
fn a_proposal_on_the_current_basis_that_changes_content_is_committed() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let proposal =
        FileContentProposal::new(initial.site_id, initial.projection.basis, b"three".to_vec())?;

    let receipt = aperture.propose_content(proposal)?;

    let current = aperture.projection(initial.site_id)?;
    assert_eq!(current.bytes, b"three");
    assert_ne!(current.basis, initial.projection.basis);
    assert_eq!(receipt.site_id, initial.site_id);
    assert_eq!(receipt.previous_basis, initial.projection.basis);
    assert_eq!(
        receipt.decision,
        FileContentDecision::Committed {
            projection: current
        }
    );
    Ok(())
}

/// A valid proposal whose bytes equal the current content changes nothing,
/// and the basis it was made on stays valid for the next proposal.
#[test]
fn a_proposal_of_the_current_bytes_is_unchanged_and_its_basis_stays_valid() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let basis = initial.projection.basis;

    let receipt = aperture.propose_content(FileContentProposal::new(
        initial.site_id,
        basis,
        b"one".to_vec(),
    )?)?;

    assert_eq!(
        receipt.decision,
        FileContentDecision::Unchanged {
            projection: initial.projection.clone()
        }
    );
    let next = aperture.propose_content(FileContentProposal::new(
        initial.site_id,
        basis,
        b"two".to_vec(),
    )?)?;
    assert!(matches!(
        next.decision,
        FileContentDecision::Committed { .. }
    ));
    Ok(())
}

/// A refusal is a decision, not an error. The basis is validated before the
/// bytes are compared, so a stale proposal is obstructed when its bytes equal
/// what its writer read and when they equal what the site holds now.
#[test]
fn a_proposal_on_a_basis_the_site_left_is_obstructed_and_nothing_changes() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let changed = aperture.observe(snapshot("/tmp/demo.txt", b"two")?)?;

    for bytes in [b"three".as_slice(), b"one", b"two"] {
        let receipt = aperture.propose_content(FileContentProposal::new(
            initial.site_id,
            initial.projection.basis,
            bytes.to_vec(),
        )?)?;

        assert_eq!(
            receipt.decision,
            FileContentDecision::Obstructed {
                reason: FileObstructionReason::StaleBasis
            }
        );
        assert_eq!(receipt.previous_basis, initial.projection.basis);
        assert_eq!(aperture.projection(changed.site_id)?, changed.projection);
    }
    Ok(())
}

#[test]
fn a_proposal_for_a_site_the_aperture_never_saw_is_obstructed_as_unresolved() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let known = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let elsewhere = HostFileIdentity::new(b"/tmp/other.txt", None)?.site_id()?;

    let receipt = aperture.propose_content(FileContentProposal::new(
        elsewhere,
        known.projection.basis,
        b"x".to_vec(),
    )?)?;

    assert_eq!(receipt.site_id, elsewhere);
    assert_eq!(
        receipt.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::UnresolvedSite
        }
    );
    assert!(matches!(
        aperture.projection(elsewhere),
        Err(FileApertureError::UnknownFileSite { .. })
    ));
    assert_eq!(aperture.projection(known.site_id)?, known.projection);
    Ok(())
}

/// Only a decision that accepted the proposal has a projection to read, and
/// only an obstruction has a reason.
#[test]
fn an_obstruction_has_a_reason_and_no_projection() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let basis = initial.projection.basis;
    let site_id = initial.site_id;

    let unchanged =
        aperture.propose_content(FileContentProposal::new(site_id, basis, b"one".to_vec())?)?;
    let committed =
        aperture.propose_content(FileContentProposal::new(site_id, basis, b"two".to_vec())?)?;
    let obstructed =
        aperture.propose_content(FileContentProposal::new(site_id, basis, b"three".to_vec())?)?;

    assert_eq!(unchanged.decision.obstruction(), None);
    assert_eq!(unchanged.decision.projection(), Some(&initial.projection));
    assert_eq!(committed.decision.obstruction(), None);
    assert_eq!(
        committed.decision.projection(),
        Some(&aperture.projection(site_id)?)
    );
    assert_eq!(
        obstructed.decision.obstruction(),
        Some(FileObstructionReason::StaleBasis)
    );
    assert_eq!(obstructed.decision.projection(), None);
    Ok(())
}

/// A proposal that got no decision is an error, and the error type has no
/// way to say "refused". The match has no wildcard on purpose: a new variant
/// does not compile until it is classified here.
#[test]
fn a_proposal_error_is_never_a_refusal() {
    let errors = [
        FileProposalError::MalformedRequest(FileApertureError::LengthOverflow),
        FileProposalError::InfrastructureFailure {
            detail: "the log is unavailable".to_owned(),
        },
        FileProposalError::IndeterminateSettlement {
            detail: "no outcome was retained".to_owned(),
        },
    ];

    let kinds: Vec<&str> = errors
        .iter()
        .map(|error| match error {
            FileProposalError::MalformedRequest(_) => "malformed request",
            FileProposalError::InfrastructureFailure { .. } => "infrastructure failure",
            FileProposalError::IndeterminateSettlement { .. } => "indeterminate settlement",
        })
        .collect();

    assert_eq!(
        kinds,
        [
            "malformed request",
            "infrastructure failure",
            "indeterminate settlement"
        ]
    );
}

/// Every reason the accepted contract names is a distinct value.
#[test]
fn the_six_accepted_obstruction_reasons_are_distinct() {
    let reasons = [
        FileObstructionReason::StaleBasis,
        FileObstructionReason::UnknownBasis,
        FileObstructionReason::FootprintConflict,
        FileObstructionReason::PolicyDenied,
        FileObstructionReason::MissingEvidence,
        FileObstructionReason::UnresolvedSite,
    ];

    let distinct: std::collections::BTreeSet<_> = reasons.iter().copied().collect();

    assert_eq!(distinct.len(), reasons.len());
}

#[test]
fn a_committed_proposal_verifies_against_matching_host_material() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let proposal =
        FileContentProposal::new(initial.site_id, initial.projection.basis, b"three".to_vec())?;
    aperture.propose_content(proposal)?;
    let admitted = aperture.projection(initial.site_id)?;

    let materialized = aperture.verify_materialization(
        admitted.site_id,
        admitted.basis,
        snapshot("/tmp/demo.txt", b"three")?,
    )?;

    assert_eq!(
        materialized.posture,
        MaterializationVerificationPosture::Verified
    );
    assert_eq!(materialized.expected_digest, materialized.observed_digest);
    Ok(())
}

#[test]
fn verification_digest_mismatch_returns_materialization_obstruction() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let proposal =
        FileContentProposal::new(initial.site_id, initial.projection.basis, b"three".to_vec())?;
    aperture.propose_content(proposal)?;
    let admitted = aperture.projection(initial.site_id)?;

    let materialized = aperture.verify_materialization(
        admitted.site_id,
        admitted.basis,
        snapshot("/tmp/demo.txt", b"not-three")?,
    )?;

    assert_eq!(
        materialized.posture,
        MaterializationVerificationPosture::DigestMismatch
    );
    assert_ne!(materialized.expected_digest, materialized.observed_digest);
    Ok(())
}

/// Verification checks the basis before it compares digests, as a proposal
/// does. Host material that matches the current content is still not
/// verified against a basis the site has left.
#[test]
fn verification_on_a_basis_the_site_left_reports_the_basis_not_current() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    aperture.observe(snapshot("/tmp/demo.txt", b"two")?)?;

    let checked = aperture.verify_materialization(
        initial.site_id,
        initial.projection.basis,
        snapshot("/tmp/demo.txt", b"two")?,
    )?;

    assert_eq!(
        checked.posture,
        MaterializationVerificationPosture::BasisNotCurrent
    );
    assert_eq!(checked.basis, initial.projection.basis);
    assert_eq!(checked.expected_digest, checked.observed_digest);
    Ok(())
}
