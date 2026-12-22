// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Contract tests for the Echo-owned file aperture.

use echo_file_aperture::{
    FileApertureError, FileBasisToken, FileCapabilityRef, FileContentDecision, FileContentDigest,
    FileContentIntentReceipt, FileContentProposal, FileContractVersion, FileObstructionReason,
    FileOperationId, FileProposalError, FileSiteId, FileSiteIdentityPosture, HostFileFingerprint,
    HostFileIdentity, HostFileSnapshot, HostObservationPosture, InMemoryFileAperture,
    MaterializationVerificationPosture,
};

/// The capability these tests make their requests under. The reference
/// enforces no capability, so one stands for all of them unless a test says
/// so.
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);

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

/// The caller issues operation IDs. These tests number theirs.
fn operation(number: u8) -> FileOperationId {
    FileOperationId::from_bytes([number; 16])
}

/// Proposes `bytes` for `site_id` on `basis` under operation `number`.
fn propose(
    aperture: &mut InMemoryFileAperture,
    number: u8,
    site_id: FileSiteId,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<FileContentIntentReceipt, Box<dyn std::error::Error>> {
    let proposal = FileContentProposal::new(
        operation(number),
        CAPABILITY,
        site_id,
        basis,
        bytes.to_vec(),
    )?;
    Ok(aperture.propose_content(proposal)?)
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
    let proposal = FileContentProposal::new(
        operation(1),
        CAPABILITY,
        initial.site_id,
        initial.projection.basis,
        b"three".to_vec(),
    )?;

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
        operation(1),
        CAPABILITY,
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
        operation(2),
        CAPABILITY,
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

    for (number, bytes) in (1..).zip([b"three".as_slice(), b"one", b"two"]) {
        let receipt = aperture.propose_content(FileContentProposal::new(
            operation(number),
            CAPABILITY,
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
        operation(1),
        CAPABILITY,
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

    let unchanged = propose(&mut aperture, 1, site_id, basis, b"one")?;
    let committed = propose(&mut aperture, 2, site_id, basis, b"two")?;
    let obstructed = propose(&mut aperture, 3, site_id, basis, b"three")?;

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
    let proposal = FileContentProposal::new(
        operation(1),
        CAPABILITY,
        initial.site_id,
        initial.projection.basis,
        b"three".to_vec(),
    )?;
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
    let proposal = FileContentProposal::new(
        operation(1),
        CAPABILITY,
        initial.site_id,
        initial.projection.basis,
        b"three".to_vec(),
    )?;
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

/// A caller that cannot tell whether its proposal landed sends it again
/// under the same operation ID. It gets the first decision, and the site is
/// not written a second time, even after another operation has moved it on.
#[test]
fn a_retry_with_the_same_operation_id_and_input_returns_the_first_decision() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let site_id = initial.site_id;

    let first = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;
    let after_first = aperture.projection(site_id)?;
    let retried_at_once = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;

    assert!(matches!(
        first.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(retried_at_once, first);
    assert_eq!(aperture.projection(site_id)?, after_first);

    let later = propose(&mut aperture, 2, site_id, after_first.basis, b"three")?;
    let after_later = aperture.projection(site_id)?;
    let retried_later = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;

    assert!(matches!(
        later.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(retried_later, first);
    assert_eq!(aperture.projection(site_id)?, after_later);
    assert_eq!(after_later.bytes, b"three");
    Ok(())
}

/// One operation ID names one input. The same ID with other bytes or another
/// basis is refused as a malformed request, is never answered with the
/// earlier success, and does not replace the record of the first decision.
#[test]
fn an_operation_id_reused_with_different_input_is_refused_and_nothing_changes() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let site_id = initial.site_id;
    let first = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;
    let after_first = aperture.projection(site_id)?;

    let other_bytes = aperture.propose_content(FileContentProposal::new(
        operation(1),
        CAPABILITY,
        site_id,
        initial.projection.basis,
        b"other".to_vec(),
    )?);
    let other_basis = aperture.propose_content(FileContentProposal::new(
        operation(1),
        CAPABILITY,
        site_id,
        after_first.basis,
        b"two".to_vec(),
    )?);

    for refused in [other_bytes, other_basis] {
        assert_eq!(
            refused,
            Err(FileProposalError::MalformedRequest(
                FileApertureError::OperationIdReused {
                    operation_id: operation(1)
                }
            ))
        );
    }
    assert_eq!(aperture.projection(site_id)?, after_first);
    let retried = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;
    assert_eq!(retried, first);
    Ok(())
}

/// An operation ID is unique across the aperture, not for each site. The
/// same ID on a second site is the same operation with different input.
#[test]
fn the_same_operation_id_on_a_second_site_is_refused_as_reuse() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let readme = aperture.observe(snapshot("/tmp/readme.txt", b"one")?)?;
    let notes = aperture.observe(snapshot("/tmp/notes.txt", b"one")?)?;
    propose(
        &mut aperture,
        1,
        readme.site_id,
        readme.projection.basis,
        b"two",
    )?;

    let on_notes = aperture.propose_content(FileContentProposal::new(
        operation(1),
        CAPABILITY,
        notes.site_id,
        notes.projection.basis,
        b"two".to_vec(),
    )?);

    assert_eq!(
        on_notes,
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: operation(1)
            }
        ))
    );
    assert_eq!(aperture.projection(notes.site_id)?, notes.projection);
    Ok(())
}

/// Two writers that read the same content and propose the same bytes are two
/// operations. The second is told its basis is stale. It is not told the
/// first writer's save was its own.
#[test]
fn two_writers_with_one_basis_and_the_same_bytes_get_two_decisions() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let site_id = initial.site_id;
    let basis = initial.projection.basis;

    let first = propose(&mut aperture, 1, site_id, basis, b"two")?;
    let second = propose(&mut aperture, 2, site_id, basis, b"two")?;

    assert!(matches!(
        first.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(
        second.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::StaleBasis
        }
    );
    Ok(())
}

/// A retry of an obstructed operation returns the obstruction it got. The
/// aperture does not decide it again, even when it would now decide it
/// differently. Here the site did not resolve when the operation was first
/// proposed, and by the retry it resolves and the proposal's basis is the
/// current one.
#[test]
fn a_retry_of_an_obstructed_operation_returns_the_same_obstruction() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let identity = HostFileIdentity::new(b"/tmp/later.txt", None)?;
    let site_id = identity.site_id()?;
    let basis_it_will_have =
        FileBasisToken::derive(site_id, 0, FileContentDigest::for_bytes(b"one"));

    let first = propose(&mut aperture, 1, site_id, basis_it_will_have, b"two")?;
    let observed = aperture.observe(snapshot("/tmp/later.txt", b"one")?)?;
    let retried = propose(&mut aperture, 1, site_id, basis_it_will_have, b"two")?;

    assert_eq!(observed.site_id, site_id);
    assert_eq!(observed.projection.basis, basis_it_will_have);
    assert_eq!(
        first.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::UnresolvedSite
        }
    );
    assert_eq!(retried, first);
    assert_eq!(aperture.projection(site_id)?, observed.projection);
    Ok(())
}

/// The aperture remembers a bounded number of decided operations and forgets
/// the oldest first. A retry does not renew a record. Once a record is gone,
/// a retry is decided as a new operation: a save that committed is told its
/// basis is stale, because its own commit moved the basis, and it is not
/// applied twice.
#[test]
fn a_retry_after_its_record_expired_is_decided_as_a_new_operation() -> TestResult {
    let mut aperture = InMemoryFileAperture::with_operation_retention(2);
    let readme = aperture.observe(snapshot("/tmp/readme.txt", b"one")?)?;
    let notes = aperture.observe(snapshot("/tmp/notes.txt", b"one")?)?;
    let other = aperture.observe(snapshot("/tmp/other.txt", b"one")?)?;

    let first = propose(
        &mut aperture,
        1,
        readme.site_id,
        readme.projection.basis,
        b"two",
    )?;
    let second = propose(
        &mut aperture,
        2,
        notes.site_id,
        notes.projection.basis,
        b"two",
    )?;
    let retried_while_kept = propose(
        &mut aperture,
        1,
        readme.site_id,
        readme.projection.basis,
        b"two",
    )?;
    propose(
        &mut aperture,
        3,
        other.site_id,
        other.projection.basis,
        b"two",
    )?;
    let after_three = aperture.projection(readme.site_id)?;
    // The second operation is asked about first. The expired retry below is
    // decided as a new operation, and remembering it forgets the second.
    let second_retried = propose(
        &mut aperture,
        2,
        notes.site_id,
        notes.projection.basis,
        b"two",
    )?;
    let retried_after_expiry = propose(
        &mut aperture,
        1,
        readme.site_id,
        readme.projection.basis,
        b"two",
    )?;

    assert_eq!(retried_while_kept, first);
    assert_eq!(
        retried_after_expiry.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::StaleBasis
        }
    );
    assert_eq!(aperture.projection(readme.site_id)?, after_three);
    assert_eq!(after_three.bytes, b"two");
    assert_eq!(second_retried, second);
    Ok(())
}

/// After its record is gone, a retry of an obstructed operation is decided
/// afresh, and commits when what obstructed it has gone.
#[test]
fn a_retry_of_an_obstruction_after_its_record_expired_is_decided_afresh() -> TestResult {
    let mut aperture = InMemoryFileAperture::with_operation_retention(1);
    let other = aperture.observe(snapshot("/tmp/other.txt", b"one")?)?;
    let site_id = HostFileIdentity::new(b"/tmp/later.txt", None)?.site_id()?;
    let basis_it_will_have =
        FileBasisToken::derive(site_id, 0, FileContentDigest::for_bytes(b"one"));

    let first = propose(&mut aperture, 1, site_id, basis_it_will_have, b"two")?;
    aperture.observe(snapshot("/tmp/later.txt", b"one")?)?;
    propose(
        &mut aperture,
        2,
        other.site_id,
        other.projection.basis,
        b"two",
    )?;
    let retried = propose(&mut aperture, 1, site_id, basis_it_will_have, b"two")?;

    assert_eq!(
        first.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::UnresolvedSite
        }
    );
    assert!(matches!(
        retried.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(aperture.projection(site_id)?.bytes, b"two");
    Ok(())
}

/// The aperture refuses a reused operation ID only while it remembers the
/// ID. After that it cannot tell the reuse from a new operation, which is
/// why uniqueness is the caller's guarantee.
#[test]
fn a_reused_operation_id_is_refused_only_while_its_record_is_kept() -> TestResult {
    let mut aperture = InMemoryFileAperture::with_operation_retention(1);
    let readme = aperture.observe(snapshot("/tmp/readme.txt", b"one")?)?;
    let notes = aperture.observe(snapshot("/tmp/notes.txt", b"one")?)?;
    let first = propose(
        &mut aperture,
        1,
        readme.site_id,
        readme.projection.basis,
        b"two",
    )?;
    let current = aperture.projection(readme.site_id)?.basis;

    let while_kept = aperture.propose_content(FileContentProposal::new(
        operation(1),
        CAPABILITY,
        readme.site_id,
        current,
        b"three".to_vec(),
    )?);
    propose(
        &mut aperture,
        2,
        notes.site_id,
        notes.projection.basis,
        b"two",
    )?;
    let after_expiry = propose(&mut aperture, 1, readme.site_id, current, b"three")?;

    assert!(matches!(
        first.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(
        while_kept,
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: operation(1)
            }
        ))
    );
    assert!(matches!(
        after_expiry.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(aperture.projection(readme.site_id)?.bytes, b"three");
    Ok(())
}

/// An aperture built to remember nothing decides every proposal as a new
/// operation. A retry of a save that committed is then stale at once.
#[test]
fn an_aperture_that_remembers_nothing_decides_every_retry_as_new() -> TestResult {
    let mut aperture = InMemoryFileAperture::with_operation_retention(0);
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let site_id = initial.site_id;

    let first = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;
    let after_first = aperture.projection(site_id)?;
    let retried = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;

    assert!(matches!(
        first.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(
        retried.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::StaleBasis
        }
    );
    assert_eq!(aperture.projection(site_id)?, after_first);
    Ok(())
}

/// The default retention is the number the contract document states.
#[test]
fn the_default_operation_retention_is_the_documented_number() -> TestResult {
    assert_eq!(InMemoryFileAperture::DEFAULT_OPERATION_RETENTION, 1024);

    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let first = propose(
        &mut aperture,
        1,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;
    let retried = propose(
        &mut aperture,
        1,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;

    assert_eq!(retried, first);
    Ok(())
}

/// An operation ID is sixteen opaque bytes, shown as hexadecimal.
#[test]
fn an_operation_id_keeps_its_bytes_and_prints_as_hex() {
    let bytes = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0xff,
    ];

    let id = FileOperationId::from_bytes(bytes);

    assert_eq!(id.as_bytes(), &bytes);
    assert_eq!(id.to_string(), "000102030405060708090a0b0c0d0eff");
    assert_ne!(id, operation(1));
}

/// What a request in contract version `version` is answered with by an
/// aperture that does not support it.
fn unsupported(
    version: FileContractVersion,
) -> Result<FileContentIntentReceipt, FileProposalError> {
    Err(FileProposalError::MalformedRequest(
        FileApertureError::UnsupportedContractVersion { version },
    ))
}

/// The contract version is a number, and this crate states version 1.
#[test]
fn the_current_contract_version_is_the_documented_number() {
    assert_eq!(FileContractVersion::CURRENT.as_u32(), 1);
    assert_eq!(
        FileContractVersion::from_u32(1),
        FileContractVersion::CURRENT
    );
    assert_eq!(FileContractVersion::CURRENT.to_string(), "1");
}

/// A request names the contract version it was written against. The
/// constructor stamps the version this crate states, and a request in that
/// version is decided.
#[test]
fn a_request_built_with_the_current_contract_version_is_accepted() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let proposal = FileContentProposal::new(
        operation(1),
        CAPABILITY,
        initial.site_id,
        initial.projection.basis,
        b"two".to_vec(),
    )?;

    assert_eq!(proposal.contract_version, FileContractVersion::CURRENT);
    let receipt = aperture.propose_content(proposal)?;

    assert!(
        matches!(receipt.decision, FileContentDecision::Committed { .. }),
        "a request in the current version is decided, got {:?}",
        receipt.decision
    );
    Ok(())
}

/// A request in a version the aperture does not support gets no decision. It
/// is a malformed request, which is an error, so no caller can read it as an
/// obstruction. Nothing changed and nothing was remembered: the same
/// operation ID in the supported version is then decided as a new operation.
#[test]
fn a_request_in_an_unsupported_contract_version_is_malformed_and_decides_nothing() -> TestResult {
    for number in [0, 2, u32::MAX] {
        let version = FileContractVersion::from_u32(number);
        assert_ne!(version, FileContractVersion::CURRENT);
        let mut aperture = InMemoryFileAperture::default();
        let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
        let mut proposal = FileContentProposal::new(
            operation(1),
            CAPABILITY,
            initial.site_id,
            initial.projection.basis,
            b"two".to_vec(),
        )?;
        proposal.contract_version = version;

        let refused = aperture.propose_content(proposal.clone());

        assert_eq!(refused, unsupported(version));
        assert_eq!(aperture.projection(initial.site_id)?, initial.projection);

        proposal.contract_version = FileContractVersion::CURRENT;
        let receipt = aperture.propose_content(proposal)?;
        assert!(
            matches!(receipt.decision, FileContentDecision::Committed { .. }),
            "the refused request left no record under its operation ID, got {:?}",
            receipt.decision
        );
    }
    Ok(())
}

/// The version is read before anything else in a request, because nothing
/// else in a request of another version has to mean what this aperture takes
/// it to mean. A request that would otherwise be obstructed, or refused as a
/// reused operation ID, is refused for its version.
#[test]
fn an_unsupported_contract_version_is_reported_before_anything_else_is_read() -> TestResult {
    let version = FileContractVersion::from_u32(2);
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let elsewhere = HostFileIdentity::new(b"/tmp/other.txt", None)?.site_id()?;

    // In the current version this is obstructed: the aperture holds no such
    // site.
    let mut unresolved = FileContentProposal::new(
        operation(1),
        CAPABILITY,
        elsewhere,
        initial.projection.basis,
        b"two".to_vec(),
    )?;
    unresolved.contract_version = version;
    assert_eq!(aperture.propose_content(unresolved), unsupported(version));

    // In the current version this is refused as a reused operation ID: the
    // aperture remembers operation 2 with other bytes.
    propose(
        &mut aperture,
        2,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;
    let mut reused = FileContentProposal::new(
        operation(2),
        CAPABILITY,
        initial.site_id,
        initial.projection.basis,
        b"three".to_vec(),
    )?;
    reused.contract_version = version;
    assert_eq!(aperture.propose_content(reused), unsupported(version));
    Ok(())
}

/// A request carries the capability or session it is made under. The
/// reference enforces none: requests under two capabilities are each decided
/// on their bases alone. One on the site's current basis commits, and one on
/// a basis the site left is obstructed as stale.
#[test]
fn a_request_carries_its_capability_and_the_reference_enforces_none() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let another = FileCapabilityRef::from_bytes([0x5E; 32]);
    assert_ne!(another, CAPABILITY);

    let first = FileContentProposal::new(
        operation(1),
        CAPABILITY,
        initial.site_id,
        initial.projection.basis,
        b"two".to_vec(),
    )?;
    assert_eq!(first.capability, CAPABILITY);
    let first = aperture.propose_content(first)?;
    let after_first = first
        .decision
        .projection()
        .ok_or("the first request commits")?
        .basis;

    let second = FileContentProposal::new(
        operation(2),
        another,
        initial.site_id,
        after_first,
        b"three".to_vec(),
    )?;
    assert_eq!(second.capability, another);
    let second = aperture.propose_content(second)?;

    assert!(
        matches!(second.decision, FileContentDecision::Committed { .. }),
        "a request under another capability is decided on its basis, got {:?}",
        second.decision
    );

    let late = aperture.propose_content(FileContentProposal::new(
        operation(3),
        another,
        initial.site_id,
        after_first,
        b"four".to_vec(),
    )?)?;
    assert_eq!(
        late.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::StaleBasis
        }
    );
    Ok(())
}

/// The capability is part of what an operation ID names. The same ID, site,
/// basis and bytes under another capability is not a retry. It is refused as
/// a reused operation ID and never answered with the first decision, which
/// stays as it was.
#[test]
fn the_same_operation_id_under_another_capability_is_refused_as_reuse() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let first = propose(
        &mut aperture,
        1,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;

    let under_another = aperture.propose_content(FileContentProposal::new(
        operation(1),
        FileCapabilityRef::from_bytes([0x5E; 32]),
        initial.site_id,
        initial.projection.basis,
        b"two".to_vec(),
    )?);

    assert_eq!(
        under_another,
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: operation(1)
            }
        ))
    );
    let retried = propose(
        &mut aperture,
        1,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;
    assert_eq!(retried, first);
    Ok(())
}

/// The refusal of a reused ID lasts as long as the record of the operation.
/// Once the aperture has forgotten the operation, the same ID under another
/// capability is decided as a new operation, on its basis like any other. It
/// is not refused as reuse, and it is not answered with the first decision.
#[test]
fn a_forgotten_operation_id_under_another_capability_is_decided_anew() -> TestResult {
    let mut aperture = InMemoryFileAperture::with_operation_retention(1);
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let first = propose(
        &mut aperture,
        1,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;
    let after_first = first
        .decision
        .projection()
        .ok_or("the first request commits")?
        .basis;
    propose(&mut aperture, 2, initial.site_id, after_first, b"three")?;

    let under_another = aperture.propose_content(FileContentProposal::new(
        operation(1),
        FileCapabilityRef::from_bytes([0x5E; 32]),
        initial.site_id,
        initial.projection.basis,
        b"two".to_vec(),
    )?)?;

    assert_eq!(
        under_another.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::StaleBasis
        }
    );
    Ok(())
}

/// The aperture remembers the capability each operation was proposed under,
/// and its own `Debug` output prints none of them.
#[test]
fn an_aperture_that_remembers_a_capability_does_not_print_it() -> TestResult {
    let mut aperture = InMemoryFileAperture::default();
    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    propose(
        &mut aperture,
        1,
        initial.site_id,
        initial.projection.basis,
        b"two",
    )?;
    assert_eq!(CAPABILITY.as_bytes(), &[196; 32]);

    let printed = format!("{aperture:?}");

    assert!(
        printed.contains("capability: FileCapabilityRef(..)"),
        "{printed}"
    );
    assert!(!printed.contains("196, 196, 196, 196"), "{printed}");
    assert!(!printed.contains("c4c4c4c4"), "{printed}");
    Ok(())
}

/// A capability reference is thirty-two opaque bytes. It keeps them and
/// never prints them, alone or inside a request, because a reference to a
/// session can be enough to act under it.
#[test]
fn a_capability_reference_keeps_its_bytes_and_never_prints_them() -> TestResult {
    let bytes = [0x5E; 32];
    let capability = FileCapabilityRef::from_bytes(bytes);

    assert_eq!(capability.as_bytes(), &bytes);
    assert_eq!(format!("{capability:?}"), "FileCapabilityRef(..)");

    let proposal = FileContentProposal::new(
        operation(1),
        capability,
        FileSiteId::from_bytes([1; 32]),
        FileBasisToken::from_bytes([2; 32]),
        b"two".to_vec(),
    )?;
    let printed = format!("{proposal:?}");
    assert!(
        printed.contains("capability: FileCapabilityRef(..)"),
        "{printed}"
    );
    assert!(!printed.contains("94, 94"), "{printed}");
    assert!(!printed.contains("5e5e"), "{printed}");
    Ok(())
}
