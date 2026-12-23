// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What a file-content receipt from the in-memory reference accounts for.

use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileBasisToken, FileBindingScope, FileCapabilityRef,
    FileContentDecision, FileContentDigest, FileContentIntentReceipt, FileContentProjection,
    FileContentProposal, FileEvidence, FileEvidenceGap, FileObstructionReason, FileOperationId,
    FileRuntimeEvidence, FileSessionId, FileSiteBinding, FileSiteId, FileSubmissionId,
    HostFileIdentity, HostFileSnapshot, InMemoryFileAperture,
};
use std::num::NonZeroU64;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
/// The session every operation here is numbered in.
const SESSION: FileSessionId = FileSessionId::from_parts(INCARNATION, 0);

/// Operation `number`. Zero is not a number, and stands for one here.
fn operation(number: u8) -> FileOperationId {
    let number = NonZeroU64::new(u64::from(number)).unwrap_or(NonZeroU64::MIN);
    FileOperationId::new(SESSION, number)
}

/// An aperture whose one site holds `one`, and the reading of it.
fn aperture() -> Result<(InMemoryFileAperture, FileContentProjection), Box<dyn std::error::Error>> {
    let mut aperture = InMemoryFileAperture::new(SCOPE, INCARNATION);
    assert_eq!(aperture.open_session()?, SESSION);
    aperture.confirm_session(SESSION)?;
    let identity = HostFileIdentity::new(b"/tmp/demo.txt", None)?;
    aperture.declare_binding(FileSiteBinding {
        scope: SCOPE,
        host_site: identity.site_id()?,
        causal_site: CausalSiteId::from_bytes([0xCA; 32]),
    })?;
    let observed = aperture.observe(HostFileSnapshot::new(identity, b"one".to_vec())?)?;
    Ok((aperture, observed.projection))
}

/// Proposes `bytes` for `site_id` on `basis` under operation `number`.
fn propose(
    aperture: &mut InMemoryFileAperture,
    number: u8,
    site_id: FileSiteId,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<FileContentIntentReceipt, Box<dyn std::error::Error>> {
    Ok(aperture.propose_content(FileContentProposal::new(
        operation(number),
        CAPABILITY,
        site_id,
        basis,
        bytes,
    )?)?)
}

/// The reference has no runtime behind it. Whatever it decided, its receipt
/// says so for every runtime identifier. The pattern names every field and
/// has no `..`, so a field added later does not compile until it is
/// checked here.
#[test]
fn a_reference_receipt_marks_every_runtime_identifier_unavailable_with_a_reason() -> TestResult {
    let (mut aperture, read) = aperture()?;
    let unchanged = propose(&mut aperture, 1, read.site_id, read.basis, b"one")?;
    let committed = propose(&mut aperture, 2, read.site_id, read.basis, b"two")?;
    let obstructed = propose(&mut aperture, 3, read.site_id, read.basis, b"three")?;
    let retried = propose(&mut aperture, 2, read.site_id, read.basis, b"two")?;

    for receipt in [unchanged, committed, obstructed, retried] {
        let FileRuntimeEvidence {
            reference,
            submission,
            commit,
            state_root_before,
            state_root_after,
            tick,
        } = receipt.runtime;
        assert_eq!(reference.gap(), Some(FileEvidenceGap::NoRuntime));
        assert_eq!(submission.gap(), Some(FileEvidenceGap::NoRuntime));
        assert_eq!(commit.gap(), Some(FileEvidenceGap::NoRuntime));
        assert_eq!(state_root_before.gap(), Some(FileEvidenceGap::NoRuntime));
        assert_eq!(state_root_after.gap(), Some(FileEvidenceGap::NoRuntime));
        assert_eq!(tick.gap(), Some(FileEvidenceGap::NoRuntime));
    }
    Ok(())
}

/// A committed save's receipt names the operation, the bytes proposed and
/// held, the revision replaced and the one that replaced it, and the basis
/// the next save is made on.
#[test]
fn a_committed_receipt_accounts_for_what_was_replaced_and_what_replaced_it() -> TestResult {
    let (mut aperture, read) = aperture()?;

    let first = propose(&mut aperture, 1, read.site_id, read.basis, b"two")?;
    let after = aperture.projection(read.site_id)?;
    let second = propose(&mut aperture, 2, read.site_id, after.basis, b"three")?;

    assert_eq!(first.operation_id, operation(1));
    assert_eq!(first.input_digest, FileContentDigest::for_bytes(b"two"));
    assert_eq!(
        first.result_digest(),
        FileEvidence::Available(FileContentDigest::for_bytes(b"two"))
    );
    assert_eq!(first.updated_basis(), FileEvidence::Available(after.basis));
    assert!(first.prior_revision.available().is_some());
    assert!(first.settled_revision.available().is_some());
    assert_ne!(first.prior_revision, first.settled_revision);
    assert_eq!(
        second.prior_revision, first.settled_revision,
        "the second save replaced the revision the first one settled"
    );
    Ok(())
}

/// A save that changed nothing settles the revision it was made on.
#[test]
fn an_unchanged_receipt_settles_the_revision_it_was_made_on() -> TestResult {
    let (mut aperture, read) = aperture()?;

    let receipt = propose(&mut aperture, 1, read.site_id, read.basis, b"one")?;

    assert!(matches!(
        receipt.decision,
        FileContentDecision::Unchanged { .. }
    ));
    assert!(receipt.prior_revision.available().is_some());
    assert_eq!(receipt.settled_revision, receipt.prior_revision);
    assert_eq!(
        receipt.result_digest(),
        FileEvidence::Available(receipt.input_digest)
    );
    assert_eq!(receipt.updated_basis(), FileEvidence::Available(read.basis));
    Ok(())
}

/// A refusal settles nothing, and the receipt says that where a result would
/// be. The revision a stale proposal was made on is known, because the
/// aperture issued its basis. For a basis it never issued, and for a site
/// that resolves to nothing, there is none to name. The digest of the refused
/// bytes is known, and it is reported.
#[test]
fn an_obstructed_receipt_says_there_is_no_result() -> TestResult {
    let (mut aperture, read) = aperture()?;
    let saved = propose(&mut aperture, 1, read.site_id, read.basis, b"two")?;
    let unbound = HostFileIdentity::new(b"/tmp/other.txt", None)?.site_id()?;
    let never_issued = FileBasisToken::from_bytes([0xEE; 32]);

    let stale = propose(&mut aperture, 2, read.site_id, read.basis, b"three")?;
    let unresolved = propose(&mut aperture, 3, unbound, read.basis, b"three")?;
    let unknown = propose(&mut aperture, 4, read.site_id, never_issued, b"three")?;

    assert_eq!(
        stale.decision.obstruction(),
        Some(FileObstructionReason::StaleBasis)
    );
    assert_eq!(
        unresolved.decision.obstruction(),
        Some(FileObstructionReason::UnresolvedSite)
    );
    assert_eq!(
        unknown.decision.obstruction(),
        Some(FileObstructionReason::UnknownBasis)
    );
    assert!(stale.prior_revision.available().is_some());
    assert_eq!(stale.prior_revision, saved.prior_revision);
    for receipt in [&unresolved, &unknown] {
        assert_eq!(
            receipt.prior_revision.gap(),
            Some(FileEvidenceGap::UnverifiedBasis)
        );
    }
    for receipt in [stale, unresolved, unknown] {
        let refused = Some(FileEvidenceGap::Refused);
        assert_eq!(receipt.input_digest, FileContentDigest::for_bytes(b"three"));
        assert_eq!(receipt.result_digest().gap(), refused);
        assert_eq!(receipt.updated_basis().gap(), refused);
        assert_eq!(receipt.settled_revision.gap(), refused);
    }
    Ok(())
}

/// A revision is not its content. A site that changed and came back to the
/// same bytes is at another revision of them.
#[test]
fn a_site_that_returned_to_the_same_bytes_is_at_another_revision() -> TestResult {
    let (mut aperture, read) = aperture()?;
    let away = propose(&mut aperture, 1, read.site_id, read.basis, b"two")?;
    let changed = aperture.projection(read.site_id)?;

    let back = propose(&mut aperture, 2, read.site_id, changed.basis, b"one")?;

    assert_eq!(
        back.result_digest(),
        FileEvidence::Available(read.content_digest)
    );
    assert!(back.settled_revision.available().is_some());
    assert_ne!(back.settled_revision, away.prior_revision);
    Ok(())
}

/// A retry is answered with the first receipt, its revisions included, after
/// another save has moved the site on. A retry of an obstruction is too.
#[test]
fn a_retry_gets_the_first_receipt_field_for_field() -> TestResult {
    let (mut aperture, read) = aperture()?;
    let unchanged = propose(&mut aperture, 1, read.site_id, read.basis, b"one")?;
    let committed = propose(&mut aperture, 2, read.site_id, read.basis, b"two")?;
    let obstructed = propose(&mut aperture, 3, read.site_id, read.basis, b"three")?;
    let current = aperture.projection(read.site_id)?.basis;
    propose(&mut aperture, 4, read.site_id, current, b"four")?;

    for (number, bytes, first) in [
        (1, b"one".as_slice(), unchanged),
        (2, b"two", committed),
        (3, b"three", obstructed),
    ] {
        let retried = propose(&mut aperture, number, read.site_id, read.basis, bytes)?;
        assert_eq!(retried, first);
    }
    Ok(())
}

/// Evidence is a value or a reason there is none, and each reason reads
/// differently.
#[test]
fn evidence_is_a_value_or_a_stated_reason() {
    let submission = FileSubmissionId::from_bytes([0xAB; 32]);
    let available = FileEvidence::Available(submission);
    assert_eq!(available.available(), Some(&submission));
    assert_eq!(available.gap(), None);
    assert_eq!(submission.as_bytes(), &[0xAB; 32]);
    assert_eq!(submission.to_string(), "ab".repeat(32));

    let gaps = [
        FileEvidenceGap::NoRuntime,
        FileEvidenceGap::NotSubmitted,
        FileEvidenceGap::Refused,
        FileEvidenceGap::UnverifiedBasis,
        FileEvidenceGap::NotReported,
    ];
    let texts: std::collections::BTreeSet<String> = gaps
        .iter()
        .map(|gap| {
            let missing = FileEvidence::<FileSubmissionId>::Unavailable(*gap);
            assert_eq!(missing.available(), None);
            assert_eq!(missing.gap(), Some(*gap));
            gap.to_string()
        })
        .collect();
    assert_eq!(texts.len(), gaps.len());
}

/// A revision names its causal site: two sites that hold the same bytes and
/// were each written once are at two revisions. And it is not a basis under
/// another type, so its bytes are not those of the basis for the same content.
#[test]
fn a_revision_names_its_causal_site_and_is_not_a_basis() -> TestResult {
    let (mut aperture, read) = aperture()?;
    let identity = HostFileIdentity::new(b"/tmp/other.txt", None)?;
    aperture.declare_binding(FileSiteBinding {
        scope: SCOPE,
        host_site: identity.site_id()?,
        causal_site: CausalSiteId::from_bytes([0xCB; 32]),
    })?;
    let other = aperture
        .observe(HostFileSnapshot::new(identity, b"one".to_vec())?)?
        .projection;

    let here = propose(&mut aperture, 1, read.site_id, read.basis, b"one")?;
    let there = propose(&mut aperture, 2, other.site_id, other.basis, b"one")?;

    assert!(there.settled_revision.available().is_some());
    assert_ne!(here.settled_revision, there.settled_revision);
    let revision = here.settled_revision.available().map(|it| *it.as_bytes());
    let basis = here.updated_basis().available().map(|it| *it.as_bytes());
    assert_ne!(revision, basis);
    Ok(())
}
