// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Contract tests for the Echo-owned file aperture.

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileBasisToken, FileBindingFailure, FileBindingScope,
    FileCapabilityRef, FileContentDecision, FileContentDigest, FileContentIntentReceipt,
    FileContentProjection, FileContentProposal, FileContractVersion, FileObstructionReason,
    FileOperationId, FileOpticAperture, FileOpticLaw, FileProposalError, FileReadingCache,
    FileReadingKey, FileSiteBinding, FileSiteId, FileSiteIdentityPosture, HostFileFingerprint,
    HostFileIdentity, HostFileObservationReceipt, HostFileSnapshot, HostObservationPosture,
    InMemoryFileAperture, MaterializationVerificationPosture,
};

/// The capability these tests make their requests under. The reference
/// enforces no capability, so one stands for all of them unless a test says
/// so.
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);

/// The scope these tests open an aperture in unless a test says so.
const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);

/// A test that asks for a decision can fail to build its evidence or fail to
/// get a decision. Both are errors, and neither is a refusal.
type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The causal site [`observe_bound`] binds a host site to: one for each host
/// site, and named apart from it, so no test passes by reading a host site's
/// bytes as a causal site's.
fn causal_site_for(site_id: FileSiteId) -> CausalSiteId {
    CausalSiteId::from_bytes(site_id.as_bytes().map(|byte| !byte))
}

/// What a reading saw at its causal site, apart from where the reading was
/// taken. Two readings at two coordinates are different readings and carry
/// different basis tokens, also when these are equal.
fn seen(reading: &FileContentProjection) -> (CausalSiteId, FileContentDigest, &[u8]) {
    (
        reading.reading.causal_site,
        reading.content_digest,
        &reading.bytes,
    )
}

/// Declares the binding of the host site `snapshot` names to
/// [`causal_site_for`] it, in the aperture's own scope, and observes the
/// snapshot. Declaring the same binding again changes nothing, so a test can
/// observe one host site as often as it likes.
fn observe_bound(
    aperture: &mut InMemoryFileAperture,
    snapshot: HostFileSnapshot,
) -> Result<HostFileObservationReceipt, FileApertureError> {
    let host_site = snapshot.identity.site_id()?;
    aperture.declare_binding(FileSiteBinding {
        scope: aperture.scope(),
        host_site,
        causal_site: causal_site_for(host_site),
    })?;
    aperture.observe(snapshot)
}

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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let snapshot = HostFileSnapshot::new(
        identity_with_platform("/tmp/demo.txt", b"host-a:dev-1:inode-42")?,
        b"one".to_vec(),
    )?;

    let receipt = observe_bound(&mut aperture, snapshot)?;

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
    let mut aperture = InMemoryFileAperture::new(SCOPE);

    let receipt = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;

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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let identity = HostFileIdentity::new(b"/tmp/demo.txt", None)?;
    let forged_metadata = echo_file_aperture::HostFileMetadata { byte_len: 3 };
    let forged_snapshot = HostFileSnapshot {
        identity,
        bytes: b"one".to_vec(),
        metadata: forged_metadata,
        fingerprint: HostFileFingerprint::from_parts(b"two", forged_metadata),
    };

    let receipt = observe_bound(&mut aperture, forged_snapshot)?;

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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let first = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;

    let second = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;

    assert_eq!(second.observation_id, 1);
    assert_eq!(second.posture, HostObservationPosture::Unchanged);
    assert_eq!(second.projection.basis, first.projection.basis);
    assert_eq!(second.projection.bytes, b"one");
    assert_eq!(second.projection.reading, first.projection.reading);
    Ok(())
}

#[test]
fn changed_host_file_admits_external_change_transition() -> Result<(), FileApertureError> {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let first = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;

    let second = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"two")?)?;

    assert_eq!(second.posture, HostObservationPosture::ExternalChange);
    assert_ne!(second.projection.basis, first.projection.basis);
    assert_eq!(second.projection.bytes, b"two");
    assert_ne!(
        second.projection.reading.coordinate,
        first.projection.reading.coordinate
    );
    Ok(())
}

/// An observation that changes what the aperture holds moves its coordinate,
/// for every site: an import of another site and an external change to it
/// each give a site that did not change a new reading. An observation that
/// changes nothing leaves the coordinate where it was.
#[test]
fn an_observation_moves_the_coordinate_only_when_it_changes_something() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let quiet = observe_bound(&mut aperture, snapshot("/tmp/quiet.txt", b"one")?)?;
    let at_start = quiet.projection.reading;

    let imported = observe_bound(&mut aperture, snapshot("/tmp/busy.txt", b"one")?)?;
    assert_eq!(imported.posture, HostObservationPosture::InitialImport);
    let after_import = aperture.projection(quiet.site_id)?.reading;
    assert_ne!(after_import.coordinate, at_start.coordinate);

    let unchanged = observe_bound(&mut aperture, snapshot("/tmp/busy.txt", b"one")?)?;
    assert_eq!(unchanged.posture, HostObservationPosture::Unchanged);
    assert_eq!(aperture.projection(quiet.site_id)?.reading, after_import);

    let changed = observe_bound(&mut aperture, snapshot("/tmp/busy.txt", b"two")?)?;
    assert_eq!(changed.posture, HostObservationPosture::ExternalChange);
    let after_change = aperture.projection(quiet.site_id)?.reading;
    assert_ne!(after_change.coordinate, after_import.coordinate);
    assert_ne!(after_change.coordinate, at_start.coordinate);
    assert_eq!(
        seen(&aperture.projection(quiet.site_id)?),
        seen(&quiet.projection)
    );
    Ok(())
}

#[test]
fn a_proposal_on_the_current_basis_that_changes_content_is_committed() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
    let changed = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"two")?)?;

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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let known = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    assert_eq!(
        aperture.projection(elsewhere),
        Err(FileApertureError::UnresolvedFileSite {
            site_id: elsewhere,
            failure: FileBindingFailure::Missing
        })
    );
    assert_eq!(aperture.projection(known.site_id)?, known.projection);
    Ok(())
}

/// Only a decision that accepted the proposal has a projection to read, and
/// only an obstruction has a reason.
#[test]
fn an_obstruction_has_a_reason_and_no_projection() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
    observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"two")?)?;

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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let readme = observe_bound(&mut aperture, snapshot("/tmp/readme.txt", b"one")?)?;
    let notes = observe_bound(&mut aperture, snapshot("/tmp/notes.txt", b"one")?)?;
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
    // The save to the first site moved the coordinate, so a reading of the
    // second site taken now is another reading. It is of the same content.
    assert_eq!(
        seen(&aperture.projection(notes.site_id)?),
        seen(&notes.projection)
    );
    Ok(())
}

/// Two writers that read the same content and propose the same bytes are two
/// operations. The second is told its basis is stale. It is not told the
/// first writer's save was its own.
#[test]
fn two_writers_with_one_basis_and_the_same_bytes_get_two_decisions() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let identity = HostFileIdentity::new(b"/tmp/later.txt", None)?;
    let site_id = identity.site_id()?;
    // A second aperture in the scope that has seen the same changes issues
    // the same tokens, so it can say which one this aperture will issue.
    let mut twin = InMemoryFileAperture::new(SCOPE);
    let basis_it_will_have = observe_bound(&mut twin, snapshot("/tmp/later.txt", b"one")?)?
        .projection
        .basis;

    let first = propose(&mut aperture, 1, site_id, basis_it_will_have, b"two")?;
    let observed = observe_bound(&mut aperture, snapshot("/tmp/later.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::with_operation_retention(SCOPE, 2);
    let readme = observe_bound(&mut aperture, snapshot("/tmp/readme.txt", b"one")?)?;
    let notes = observe_bound(&mut aperture, snapshot("/tmp/notes.txt", b"one")?)?;
    let other = observe_bound(&mut aperture, snapshot("/tmp/other.txt", b"one")?)?;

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
    let mut aperture = InMemoryFileAperture::with_operation_retention(SCOPE, 1);
    let other = observe_bound(&mut aperture, snapshot("/tmp/other.txt", b"one")?)?;
    let site_id = HostFileIdentity::new(b"/tmp/later.txt", None)?.site_id()?;
    // As above, and the other file is part of the history here.
    let mut twin = InMemoryFileAperture::new(SCOPE);
    observe_bound(&mut twin, snapshot("/tmp/other.txt", b"one")?)?;
    let basis_it_will_have = observe_bound(&mut twin, snapshot("/tmp/later.txt", b"one")?)?
        .projection
        .basis;

    let first = propose(&mut aperture, 1, site_id, basis_it_will_have, b"two")?;
    observe_bound(&mut aperture, snapshot("/tmp/later.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::with_operation_retention(SCOPE, 1);
    let readme = observe_bound(&mut aperture, snapshot("/tmp/readme.txt", b"one")?)?;
    let notes = observe_bound(&mut aperture, snapshot("/tmp/notes.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::with_operation_retention(SCOPE, 0);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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

    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
        let mut aperture = InMemoryFileAperture::new(SCOPE);
        let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::with_operation_retention(SCOPE, 1);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let initial = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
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

/// The host site of a file named by path alone.
fn path_site(path: &str) -> Result<FileSiteId, FileApertureError> {
    HostFileIdentity::new(path.as_bytes(), None)?.site_id()
}

/// Declares, in `SCOPE`, the binding of the path-bound host site at `path` to
/// `causal_site`, and returns the host site's id.
fn bind(
    aperture: &mut InMemoryFileAperture,
    path: &str,
    causal_site: CausalSiteId,
) -> Result<FileSiteId, FileApertureError> {
    let host_site = path_site(path)?;
    aperture.declare_binding(FileSiteBinding {
        scope: SCOPE,
        host_site,
        causal_site,
    })?;
    Ok(host_site)
}

const UNRESOLVED: FileContentDecision = FileContentDecision::Obstructed {
    reason: FileObstructionReason::UnresolvedSite,
};

/// A host file site resolves to a causal site through a binding someone
/// declared. A read through it names the causal site, and a save through it
/// commits there.
///
/// The binding goes on resolving to the same causal site: after a save
/// through it, after a binding is declared for another host site, and after
/// that other site is observed and saved to.
#[test]
fn a_declared_binding_resolves_and_a_save_through_it_commits() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    assert_eq!(aperture.scope(), SCOPE);
    let causal_site = CausalSiteId::from_bytes([0xA1; 32]);
    let site_id = bind(&mut aperture, "/tmp/demo.txt", causal_site)?;

    let initial = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;

    assert_eq!(aperture.resolve(site_id), Ok(causal_site));
    assert_eq!(initial.site_id, site_id);
    assert_eq!(initial.projection.reading.causal_site, causal_site);

    let receipt = propose(&mut aperture, 1, site_id, initial.projection.basis, b"two")?;

    let FileContentDecision::Committed { projection } = receipt.decision else {
        return Err(format!("a commit, got {:?}", receipt.decision).into());
    };
    assert_eq!(projection.reading.causal_site, causal_site);
    assert_eq!(projection.bytes, b"two");
    assert_eq!(aperture.projection(site_id)?, projection);
    assert_eq!(aperture.resolve(site_id), Ok(causal_site));

    let other = observe_bound(&mut aperture, snapshot("/tmp/other.txt", b"one")?)?;
    propose(
        &mut aperture,
        2,
        other.site_id,
        other.projection.basis,
        b"two",
    )?;
    assert_eq!(aperture.resolve(site_id), Ok(causal_site));
    assert_eq!(
        aperture.projection(site_id)?.reading.causal_site,
        causal_site
    );
    Ok(())
}

/// A binding states no strength of evidence. A reading reports the strength
/// the observation saw, for a site identified by its path alone and for one
/// identified by the platform, and a retry's reading reports it too.
#[test]
fn a_reading_reports_the_identity_posture_the_observation_saw() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let by_path = observe_bound(&mut aperture, snapshot("/tmp/by-path.txt", b"one")?)?;
    let by_platform = observe_bound(
        &mut aperture,
        HostFileSnapshot::new(
            identity_with_platform("/tmp/by-platform.txt", b"dev:1:inode:10")?,
            b"one".to_vec(),
        )?,
    )?;

    for (observed, posture) in [
        (&by_path, FileSiteIdentityPosture::PathBound),
        (&by_platform, FileSiteIdentityPosture::PlatformStable),
    ] {
        assert_eq!(observed.site_identity_posture, posture);
        assert_eq!(observed.projection.site_identity_posture, posture);
        assert_eq!(
            aperture.projection(observed.site_id)?.site_identity_posture,
            posture
        );
    }
    let saved = propose(
        &mut aperture,
        1,
        by_platform.site_id,
        by_platform.projection.basis,
        b"two",
    )?;
    let FileContentDecision::Committed { projection } = &saved.decision else {
        return Err(format!("a commit, got {:?}", saved.decision).into());
    };
    assert_eq!(
        projection.site_identity_posture,
        FileSiteIdentityPosture::PlatformStable
    );

    let retried = propose(
        &mut aperture,
        1,
        by_platform.site_id,
        by_platform.projection.basis,
        b"two",
    )?;
    assert_eq!(retried, saved);
    let FileContentDecision::Committed { projection } = &retried.decision else {
        return Err(format!("the first commit again, got {:?}", retried.decision).into());
    };
    assert_eq!(
        projection.site_identity_posture,
        FileSiteIdentityPosture::PlatformStable
    );
    Ok(())
}

/// Declaring the same binding twice is one binding, not two candidates.
#[test]
fn declaring_a_binding_twice_is_not_an_ambiguity() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let causal_site = CausalSiteId::from_bytes([0xA1; 32]);
    let site_id = bind(&mut aperture, "/tmp/demo.txt", causal_site)?;
    bind(&mut aperture, "/tmp/demo.txt", causal_site)?;
    aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;

    assert_eq!(aperture.resolve(site_id), Ok(causal_site));
    Ok(())
}

/// A host site with no binding is unresolved for a read, for an observation
/// and for a proposal. The aperture does not fall back to the path: here a
/// binding exists for the path-bound site at the same path, and the site
/// identified by its platform identity still resolves to nothing.
#[test]
fn a_host_site_with_no_binding_is_unresolved_and_the_path_is_no_fallback() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let causal_site = CausalSiteId::from_bytes([0xA1; 32]);
    let by_path = bind(&mut aperture, "/tmp/demo.txt", causal_site)?;
    let held = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    let identity = identity_with_platform("/tmp/demo.txt", b"dev:1:inode:10")?;
    let unbound = identity.site_id()?;
    assert_ne!(unbound, by_path);
    let missing = FileApertureError::UnresolvedFileSite {
        site_id: unbound,
        failure: FileBindingFailure::Missing,
    };

    assert_eq!(aperture.resolve(unbound), Err(FileBindingFailure::Missing));
    assert_eq!(aperture.projection(unbound), Err(missing.clone()));
    assert_eq!(
        aperture.observe(HostFileSnapshot::new(identity, b"other".to_vec())?),
        Err(missing)
    );
    let receipt = propose(&mut aperture, 1, unbound, held.projection.basis, b"two")?;
    assert_eq!(receipt.decision, UNRESOLVED);

    assert_eq!(aperture.projection(by_path)?, held.projection);
    Ok(())
}

/// A host site with two candidate bindings is ambiguous, and the aperture
/// chooses neither candidate.
///
/// Here the site was already read through its first binding, whose causal
/// site holds content, when the second is declared. From then on every call
/// through it is unresolved. A save on the basis that was valid a moment
/// ago is refused, so the first candidate is not chosen, and the failure is
/// `Ambiguous` and not `Invalid`, so the second, which holds nothing, is
/// not chosen either. An observation the aperture refuses takes no
/// observation ID.
#[test]
fn a_host_site_with_two_candidate_bindings_is_unresolved_and_neither_is_chosen() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let (first, second) = (
        CausalSiteId::from_bytes([0xA1; 32]),
        CausalSiteId::from_bytes([0xA2; 32]),
    );
    let site_id = bind(&mut aperture, "/tmp/demo.txt", first)?;
    let read = aperture.observe(snapshot("/tmp/demo.txt", b"one")?)?;
    assert_eq!(read.observation_id, 0);
    assert_eq!(aperture.resolve(site_id), Ok(first));

    bind(&mut aperture, "/tmp/demo.txt", second)?;

    let ambiguous = FileApertureError::UnresolvedFileSite {
        site_id,
        failure: FileBindingFailure::Ambiguous,
    };
    assert_eq!(
        aperture.resolve(site_id),
        Err(FileBindingFailure::Ambiguous)
    );
    assert_eq!(aperture.projection(site_id), Err(ambiguous.clone()));
    assert_eq!(
        aperture.observe(snapshot("/tmp/demo.txt", b"two")?),
        Err(ambiguous.clone())
    );
    assert_eq!(
        aperture.verify_materialization(
            site_id,
            read.projection.basis,
            snapshot("/tmp/demo.txt", b"one")?
        ),
        Err(ambiguous)
    );
    let refused = propose(&mut aperture, 1, site_id, read.projection.basis, b"two")?;
    assert_eq!(refused.decision, UNRESOLVED);

    // Declaring either candidate again does not make the site resolve.
    bind(&mut aperture, "/tmp/demo.txt", first)?;
    assert_eq!(
        aperture.resolve(site_id),
        Err(FileBindingFailure::Ambiguous)
    );
    // A candidate's causal site is spoken for: no other host site binds it.
    assert_eq!(
        bind(&mut aperture, "/tmp/elsewhere.txt", second),
        Err(FileApertureError::CausalSiteAlreadyBound {
            causal_site: second,
            host_site: site_id
        })
    );

    // The refused observation took no ID: the next one is numbered 1.
    let next = observe_bound(&mut aperture, snapshot("/tmp/other.txt", b"one")?)?;
    assert_eq!(next.observation_id, 1);
    Ok(())
}

/// A binding to a causal site that holds nothing is invalid. It is
/// unresolved for a read and for a proposal.
#[test]
fn a_binding_to_a_causal_site_that_holds_nothing_is_unresolved() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let held = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
    let dangling = bind(
        &mut aperture,
        "/tmp/dangling.txt",
        CausalSiteId::from_bytes([0xDD; 32]),
    )?;

    assert_eq!(aperture.resolve(dangling), Err(FileBindingFailure::Invalid));
    assert_eq!(
        aperture.projection(dangling),
        Err(FileApertureError::UnresolvedFileSite {
            site_id: dangling,
            failure: FileBindingFailure::Invalid
        })
    );
    let receipt = propose(&mut aperture, 1, dangling, held.projection.basis, b"two")?;
    assert_eq!(receipt.decision, UNRESOLVED);
    Ok(())
}

/// A binding holds in the scope it was declared for. An aperture refuses to
/// take one declared for another scope, and the host site stays unbound.
#[test]
fn a_binding_declared_for_another_scope_is_refused() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let elsewhere = FileBindingScope::from_bytes([0x0E; 32]);
    let host_site = path_site("/tmp/demo.txt")?;

    let declared = aperture.declare_binding(FileSiteBinding {
        scope: elsewhere,
        host_site,
        causal_site: CausalSiteId::from_bytes([0xA1; 32]),
    });

    assert_eq!(
        declared,
        Err(FileApertureError::BindingOutOfScope {
            binding_scope: elsewhere,
            aperture_scope: SCOPE
        })
    );
    assert_eq!(
        aperture.resolve(host_site),
        Err(FileBindingFailure::Missing)
    );
    Ok(())
}

/// Equal paths do not establish causal identity. The same path in two scopes
/// is the same host site ID, and in each scope it resolves to the causal
/// site that scope's binding names. A binding from one scope is refused in
/// the other, so neither scope's answer can reach the other.
#[test]
fn equal_paths_in_two_scopes_resolve_to_different_causal_sites() -> TestResult {
    let (left_scope, right_scope) = (
        FileBindingScope::from_bytes([0x01; 32]),
        FileBindingScope::from_bytes([0x02; 32]),
    );
    let (left_site, right_site) = (
        CausalSiteId::from_bytes([0xA1; 32]),
        CausalSiteId::from_bytes([0xA2; 32]),
    );
    let host_site = path_site("/README.md")?;
    let mut left = InMemoryFileAperture::new(left_scope);
    let mut right = InMemoryFileAperture::new(right_scope);
    let left_binding = FileSiteBinding {
        scope: left_scope,
        host_site,
        causal_site: left_site,
    };
    left.declare_binding(left_binding)?;
    right.declare_binding(FileSiteBinding {
        scope: right_scope,
        host_site,
        causal_site: right_site,
    })?;
    assert_eq!(
        right.declare_binding(left_binding),
        Err(FileApertureError::BindingOutOfScope {
            binding_scope: left_scope,
            aperture_scope: right_scope
        })
    );

    let in_left = left.observe(snapshot("/README.md", b"same")?)?;
    let in_right = right.observe(snapshot("/README.md", b"same")?)?;

    assert_eq!(in_left.site_id, in_right.site_id);
    assert_eq!(left.resolve(host_site), Ok(left_site));
    assert_eq!(right.resolve(host_site), Ok(right_site));
    assert_eq!(in_left.projection.reading.causal_site, left_site);
    assert_eq!(in_right.projection.reading.causal_site, right_site);
    assert_ne!(in_left.projection.basis, in_right.projection.basis);
    Ok(())
}

/// The scope is part of a reading's name. Two apertures in two scopes that
/// bind the same path to the same causal site ID, and have changed the same
/// number of times, name their readings apart. So a cache that holds both
/// serves each aperture its own bytes.
#[test]
fn two_apertures_in_two_scopes_never_give_two_readings_one_name() -> TestResult {
    let (left_scope, right_scope) = (
        FileBindingScope::from_bytes([0x01; 32]),
        FileBindingScope::from_bytes([0x02; 32]),
    );
    let causal_site = CausalSiteId::from_bytes([0xA1; 32]);
    let host_site = path_site("/README.md")?;
    let mut left = InMemoryFileAperture::new(left_scope);
    let mut right = InMemoryFileAperture::new(right_scope);
    for (aperture, scope) in [(&mut left, left_scope), (&mut right, right_scope)] {
        aperture.declare_binding(FileSiteBinding {
            scope,
            host_site,
            causal_site,
        })?;
    }

    let in_left = left.observe(snapshot("/README.md", b"left")?)?.projection;
    let in_right = right.observe(snapshot("/README.md", b"right")?)?.projection;

    assert_eq!(in_left.reading.causal_site, in_right.reading.causal_site);
    assert_eq!(in_left.reading.law, in_right.reading.law);
    assert_eq!(in_left.reading.aperture, in_right.reading.aperture);
    assert_ne!(in_left.reading.coordinate, in_right.reading.coordinate);
    assert_ne!(in_left.reading, in_right.reading);

    let mut cache = FileReadingCache::default();
    assert_eq!(cache.insert(in_left.clone()), None);
    assert_eq!(cache.insert(in_right.clone()), None);
    assert_eq!(cache.get(&in_left.reading), Some(&in_left));
    assert_eq!(cache.get(&in_right.reading), Some(&in_right));
    Ok(())
}

/// Opens an aperture in [`SCOPE`] that binds `/README.md` to one causal
/// site, and observes each of `contents` there in turn. Returns the last
/// reading.
fn readme_after(contents: &[&[u8]]) -> Result<FileContentProjection, Box<dyn std::error::Error>> {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let site_id = bind(
        &mut aperture,
        "/README.md",
        CausalSiteId::from_bytes([0xA1; 32]),
    )?;
    for bytes in contents {
        aperture.observe(snapshot("/README.md", bytes)?)?;
    }
    Ok(aperture.projection(site_id)?)
}

/// A coordinate names a history and not a count of changes. Two apertures
/// opened in one scope, binding one causal site, that have each changed
/// once or twice name their readings alike only when the changes were the
/// same, and then the readings are the same. So a cache that holds the
/// readings of both never serves one aperture another's bytes. A mount
/// opened again is such a second aperture.
#[test]
fn two_apertures_in_one_scope_share_a_reading_name_only_for_the_same_history() -> TestResult {
    let ours = readme_after(&[b"ours"])?;
    let theirs = readme_after(&[b"theirs"])?;
    assert_eq!(ours.reading.causal_site, theirs.reading.causal_site);
    assert_ne!(ours.reading.coordinate, theirs.reading.coordinate);

    let mut cache = FileReadingCache::default();
    assert_eq!(cache.insert(ours.clone()), None);
    assert_eq!(cache.insert(theirs.clone()), None);
    assert_eq!(cache.get(&ours.reading), Some(&ours));
    assert_eq!(cache.get(&theirs.reading), Some(&theirs));

    // The same content reached by another route is another history.
    let by_way_of_theirs = readme_after(&[b"theirs", b"ours"])?;
    assert_eq!(by_way_of_theirs.bytes, ours.bytes);
    assert_ne!(by_way_of_theirs.reading.coordinate, ours.reading.coordinate);

    // The same changes in the same order are the same history, and what
    // the two apertures read there is equal in every field.
    assert_eq!(readme_after(&[b"ours"])?, ours);
    assert_eq!(readme_after(&[b"theirs", b"ours"])?, by_way_of_theirs);
    Ok(())
}

/// Opens an aperture in [`SCOPE`] that binds `/x` and `/y` to a causal site
/// each. Returns it with the host file site of `/x`.
fn aperture_with_x_and_y() -> Result<(InMemoryFileAperture, FileSiteId), FileApertureError> {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let x = bind(&mut aperture, "/x", CausalSiteId::from_bytes([0xA1; 32]))?;
    bind(&mut aperture, "/y", CausalSiteId::from_bytes([0xA2; 32]))?;
    Ok((aperture, x))
}

/// A coordinate names every change and not the last one. Two apertures in
/// one scope whose last change is the same, after different earlier ones,
/// hold different bytes at the site that changed earlier and name its
/// readings apart.
#[test]
fn a_coordinate_names_the_changes_before_the_last_one() -> TestResult {
    let (mut left, x) = aperture_with_x_and_y()?;
    left.observe(snapshot("/x", b"one")?)?;
    left.observe(snapshot("/y", b"last")?)?;
    let (mut right, _) = aperture_with_x_and_y()?;
    right.observe(snapshot("/x", b"another")?)?;
    right.observe(snapshot("/y", b"last")?)?;

    let (in_left, in_right) = (left.projection(x)?, right.projection(x)?);
    assert_ne!(in_left.bytes, in_right.bytes);
    assert_eq!(in_left.reading.causal_site, in_right.reading.causal_site);
    assert_ne!(in_left.reading.coordinate, in_right.reading.coordinate);
    Ok(())
}

/// A coordinate names which site a change was to. Two apertures in one
/// scope that saw the same bytes arrive in the same order, at different
/// sites, hold different bytes at one site and name its readings apart.
#[test]
fn a_coordinate_names_the_site_each_change_was_to() -> TestResult {
    let (mut left, x) = aperture_with_x_and_y()?;
    let (mut right, _) = aperture_with_x_and_y()?;
    for aperture in [&mut left, &mut right] {
        aperture.observe(snapshot("/x", b"same")?)?;
        aperture.observe(snapshot("/y", b"same")?)?;
    }
    left.observe(snapshot("/x", b"changed")?)?;
    right.observe(snapshot("/y", b"changed")?)?;

    let (in_left, in_right) = (left.projection(x)?, right.projection(x)?);
    assert_eq!(in_left.bytes, b"changed");
    assert_eq!(in_right.bytes, b"same");
    assert_ne!(in_left.reading.coordinate, in_right.reading.coordinate);
    Ok(())
}

/// The host file site a change came through does not say which causal site
/// it was to: that is the binding's to say, and two apertures in one scope
/// can bind the same two paths the other way round. They then see the same
/// bytes arrive through the same host file sites, hold different bytes at
/// each causal site, and name its readings apart.
#[test]
fn a_coordinate_names_the_causal_site_and_not_only_the_host_site_it_came_through() -> TestResult {
    let (first, second) = (
        CausalSiteId::from_bytes([0xA1; 32]),
        CausalSiteId::from_bytes([0xA2; 32]),
    );
    let mut readings = Vec::new();
    for (at_x, at_y) in [(first, second), (second, first)] {
        let mut aperture = InMemoryFileAperture::new(SCOPE);
        let x = bind(&mut aperture, "/x", at_x)?;
        let y = bind(&mut aperture, "/y", at_y)?;
        aperture.observe(snapshot("/x", b"through x")?)?;
        aperture.observe(snapshot("/y", b"through y")?)?;
        // The reading of the causal site `first`, whichever path reaches it.
        let through = if at_x == first { x } else { y };
        readings.push(aperture.projection(through)?);
    }

    assert_eq!(readings[0].reading.causal_site, first);
    assert_eq!(readings[1].reading.causal_site, first);
    assert_eq!(readings[0].bytes, b"through x");
    assert_eq!(readings[1].bytes, b"through y");
    assert_ne!(
        readings[0].reading.coordinate,
        readings[1].reading.coordinate
    );
    Ok(())
}

/// A coordinate names what a commit saved. Two apertures in one scope that
/// imported the same bytes and committed different ones name the readings
/// of what they committed apart.
#[test]
fn a_coordinate_names_the_bytes_a_commit_saved() -> TestResult {
    let (mut left, x) = aperture_with_x_and_y()?;
    let (mut right, _) = aperture_with_x_and_y()?;
    let mut committed = Vec::new();
    for (aperture, bytes) in [(&mut left, b"left".as_slice()), (&mut right, b"right")] {
        let imported = aperture.observe(snapshot("/x", b"same")?)?;
        let saved = propose(aperture, 1, x, imported.projection.basis, bytes)?;
        let FileContentDecision::Committed { projection } = saved.decision else {
            return Err(format!("a commit, got {:?}", saved.decision).into());
        };
        assert_eq!(aperture.projection(x)?, projection);
        committed.push(projection);
    }

    assert_ne!(committed[0].bytes, committed[1].bytes);
    assert_ne!(
        committed[0].reading.coordinate,
        committed[1].reading.coordinate
    );
    Ok(())
}

/// A coordinate names the host file site a causal site was imported
/// through. Two apertures in one scope that bind one causal site, one to a
/// file by its path and one to the same file by a platform identity, read
/// the same bytes through different host file sites. The readings differ in
/// the host file site and its identity posture, so they are named apart, and
/// a cache that holds both serves each its own.
#[test]
fn a_coordinate_names_the_host_file_site_a_causal_site_was_imported_through() -> TestResult {
    let causal_site = CausalSiteId::from_bytes([0xA1; 32]);
    let mut readings = Vec::new();
    for identity in [
        HostFileIdentity::new(b"/README.md", None)?,
        identity_with_platform("/README.md", b"dev:1:inode:10")?,
    ] {
        let mut aperture = InMemoryFileAperture::new(SCOPE);
        aperture.declare_binding(FileSiteBinding {
            scope: SCOPE,
            host_site: identity.site_id()?,
            causal_site,
        })?;
        let observed = aperture.observe(HostFileSnapshot::new(identity, b"ours".to_vec())?)?;
        readings.push(observed.projection);
    }
    let (by_path, by_platform) = (&readings[0], &readings[1]);

    assert_eq!(by_path.bytes, by_platform.bytes);
    assert_ne!(by_path.basis, by_platform.basis);
    assert_ne!(by_path.site_id, by_platform.site_id);
    assert_ne!(
        by_path.site_identity_posture,
        by_platform.site_identity_posture
    );
    assert_ne!(by_path.reading.coordinate, by_platform.reading.coordinate);

    let mut cache = FileReadingCache::default();
    assert_eq!(cache.insert(by_path.clone()), None);
    assert_eq!(cache.insert(by_platform.clone()), None);
    assert_eq!(cache.get(&by_path.reading), Some(by_path));
    assert_eq!(cache.get(&by_platform.reading), Some(by_platform));
    Ok(())
}

/// Equal bytes do not establish causal identity. Two causal sites holding
/// identical bytes, read at one coordinate under one law and one aperture,
/// yield readings whose names differ in the causal site and in nothing
/// else. A token for one is not a token for the other.
#[test]
fn two_causal_sites_holding_identical_bytes_yield_different_readings_and_tokens() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let first = observe_bound(&mut aperture, snapshot("/tmp/first.txt", b"same")?)?;
    let second = observe_bound(&mut aperture, snapshot("/tmp/second.txt", b"same")?)?;
    let first = aperture.projection(first.site_id)?;
    let second = aperture.projection(second.site_id)?;

    assert_eq!(first.bytes, second.bytes);
    assert_eq!(first.content_digest, second.content_digest);
    assert_eq!(first.reading.coordinate, second.reading.coordinate);
    assert_eq!(first.reading.law, second.reading.law);
    assert_eq!(first.reading.aperture, second.reading.aperture);
    assert_ne!(first.reading.causal_site, second.reading.causal_site);
    assert_ne!(first.reading, second.reading);
    assert_ne!(first.basis, second.basis);

    let crossed = propose(&mut aperture, 1, second.site_id, first.basis, b"other")?;
    assert_eq!(
        crossed.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::UnknownBasis
        }
    );
    assert_eq!(aperture.projection(second.site_id)?.bytes, b"same");
    Ok(())
}

/// In one scope a causal site is bound to one host file site. A binding of a
/// second host site to it is refused, and the second site stays unbound.
///
/// What it would mean for two host files to be one causal site is not
/// decided: an observation through the second, whose file has not been
/// written since a save through the first, would read as an external change
/// and put the old bytes back. The save here survives because the second
/// site cannot observe.
#[test]
fn a_causal_site_is_bound_to_one_host_site_and_a_second_is_refused() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let causal_site = CausalSiteId::from_bytes([0xA1; 32]);
    let here = bind(&mut aperture, "/tmp/here.txt", causal_site)?;
    let read = aperture.observe(snapshot("/tmp/here.txt", b"one")?)?;
    let saved = propose(&mut aperture, 1, here, read.projection.basis, b"two")?;
    let FileContentDecision::Committed { projection: saved } = saved.decision else {
        return Err(format!("a commit, got {:?}", saved.decision).into());
    };
    let there = path_site("/tmp/there.txt")?;

    let second = bind(&mut aperture, "/tmp/there.txt", causal_site);

    assert_eq!(
        second,
        Err(FileApertureError::CausalSiteAlreadyBound {
            causal_site,
            host_site: here
        })
    );
    assert_eq!(aperture.resolve(there), Err(FileBindingFailure::Missing));
    let unbound = FileApertureError::UnresolvedFileSite {
        site_id: there,
        failure: FileBindingFailure::Missing,
    };
    assert_eq!(
        aperture.observe(snapshot("/tmp/there.txt", b"one")?),
        Err(unbound)
    );
    assert_eq!(aperture.projection(here)?, saved);
    // The one binding the site has can still be declared again.
    assert_eq!(bind(&mut aperture, "/tmp/here.txt", causal_site), Ok(here));
    Ok(())
}

/// A reading names the causal site it is of, the coordinate it was taken at,
/// and the optic law and aperture it was taken under. Two readings of one
/// site at two coordinates are different readings, even when the site did
/// not change between them and they carry the same bytes. Each carries a
/// basis token of its own.
#[test]
fn a_reading_names_its_causal_site_coordinate_law_and_aperture() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let quiet = observe_bound(&mut aperture, snapshot("/tmp/quiet.txt", b"one")?)?;
    let busy = observe_bound(&mut aperture, snapshot("/tmp/busy.txt", b"one")?)?;
    let before = aperture.projection(quiet.site_id)?;
    assert_eq!(
        before.reading,
        FileReadingKey {
            causal_site: causal_site_for(quiet.site_id),
            coordinate: before.reading.coordinate,
            law: FileOpticLaw::CONTENT,
            aperture: FileOpticAperture::WHOLE_SITE,
        }
    );
    assert_eq!(aperture.projection(quiet.site_id)?, before);

    propose(
        &mut aperture,
        1,
        busy.site_id,
        busy.projection.basis,
        b"two",
    )?;
    let after = aperture.projection(quiet.site_id)?;

    assert_ne!(after.reading.coordinate, before.reading.coordinate);
    assert_eq!(after.reading.causal_site, before.reading.causal_site);
    assert_eq!(after.reading.law, before.reading.law);
    assert_eq!(after.reading.aperture, before.reading.aperture);
    assert_ne!(after.basis, before.basis);
    assert_eq!(after.bytes, before.bytes);
    assert_ne!(after, before);
    Ok(())
}

/// A reading cached at one coordinate is not served for another coordinate.
/// That holds for the site that changed and for the site that did not: the
/// quiet site's bytes are the same at both coordinates, and the cache still
/// serves nothing there, because nothing has shown the two readings to be
/// equivalent.
#[test]
fn a_reading_cached_at_one_coordinate_is_not_served_for_another() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let quiet = observe_bound(&mut aperture, snapshot("/tmp/quiet.txt", b"one")?)?;
    let busy = observe_bound(&mut aperture, snapshot("/tmp/busy.txt", b"one")?)?;
    let cached_quiet = aperture.projection(quiet.site_id)?;
    let cached_busy = aperture.projection(busy.site_id)?;
    let mut cache = FileReadingCache::default();
    assert_eq!(cache.insert(cached_quiet.clone()), None);
    assert_eq!(cache.insert(cached_busy.clone()), None);
    assert_eq!(cache.get(&cached_quiet.reading), Some(&cached_quiet));
    assert_eq!(cache.get(&cached_busy.reading), Some(&cached_busy));

    propose(&mut aperture, 1, busy.site_id, cached_busy.basis, b"two")?;
    let quiet_now = aperture.projection(quiet.site_id)?;
    let busy_now = aperture.projection(busy.site_id)?;
    assert_ne!(
        quiet_now.reading.coordinate,
        cached_quiet.reading.coordinate
    );
    assert_eq!(seen(&quiet_now), seen(&cached_quiet));

    assert_eq!(cache.get(&quiet_now.reading), None);
    assert_eq!(cache.get(&busy_now.reading), None);
    // The readings kept at the first coordinate are still served for it.
    assert_eq!(cache.get(&cached_quiet.reading), Some(&cached_quiet));
    assert_eq!(cache.get(&cached_busy.reading), Some(&cached_busy));
    Ok(())
}

/// A cached reading is not served for another causal site, optic law or
/// optic aperture.
#[test]
fn a_cached_reading_is_not_reused_across_sites_laws_or_apertures() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let observed = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
    let cached = observed.projection;
    let mut cache = FileReadingCache::default();
    cache.insert(cached.clone());
    let key = cached.reading;

    let other_site = FileReadingKey {
        causal_site: CausalSiteId::from_bytes([0xA2; 32]),
        ..key
    };
    let other_law = FileReadingKey {
        law: FileOpticLaw::from_bytes([0x11; 32]),
        ..key
    };
    let other_aperture = FileReadingKey {
        aperture: FileOpticAperture::from_bytes([0x12; 32]),
        ..key
    };

    for other in [other_site, other_law, other_aperture] {
        assert_eq!(cache.get(&other), None);
    }
    assert_eq!(cache.get(&key), Some(&cached));
    Ok(())
}

/// A cache keeps one reading under one name. Keeping another under the same
/// name replaces the first and hands it back.
#[test]
fn keeping_a_reading_under_a_name_already_kept_replaces_it() -> TestResult {
    let mut aperture = InMemoryFileAperture::new(SCOPE);
    let observed = observe_bound(&mut aperture, snapshot("/tmp/demo.txt", b"one")?)?;
    let first = observed.projection;
    let second = FileContentProjection {
        bytes: b"other".to_vec(),
        ..first
    };
    let mut cache = FileReadingCache::default();

    assert_eq!(cache.insert(first.clone()), None);
    assert_eq!(cache.insert(second.clone()), Some(first));
    assert_eq!(cache.get(&second.reading), Some(&second));
    Ok(())
}
