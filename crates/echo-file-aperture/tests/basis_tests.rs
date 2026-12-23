// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Which basis tokens the in-memory reference issues, and which it accepts.
//!
//! A token names one read of one causal site at one coordinate. It is valid
//! while the site has not been written since that read. The runtime binding's
//! conformance tests assert the same rules in
//! `tests/file-aperture-host-consumer/`.

use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileBasisToken, FileBindingScope, FileCapabilityRef,
    FileContentDecision, FileContentDigest, FileContentProjection, FileContentProposal,
    FileObstructionReason, FileOperationId, FileSessionId, FileSiteBinding, FileSiteId,
    HostFileIdentity, HostFileSnapshot, InMemoryFileAperture, MaterializationVerificationPosture,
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
/// The file these tests are about.
const FILE: &str = "/tmp/file.txt";
/// A second file, written to move the coordinate and leave [`FILE`] alone.
const OTHER: &str = "/tmp/other.txt";

fn site(path: &str) -> Result<FileSiteId, Box<dyn std::error::Error>> {
    Ok(HostFileIdentity::new(path.as_bytes(), None)?.site_id()?)
}

fn host_file(path: &str, bytes: &[u8]) -> Result<HostFileSnapshot, Box<dyn std::error::Error>> {
    Ok(HostFileSnapshot::new(
        HostFileIdentity::new(path.as_bytes(), None)?,
        bytes.to_vec(),
    )?)
}

/// An aperture in `scope` that binds both files. [`FILE`] holds `bytes` and
/// [`OTHER`] holds `other`.
fn aperture(
    scope: FileBindingScope,
    bytes: &[u8],
) -> Result<InMemoryFileAperture, Box<dyn std::error::Error>> {
    let mut aperture = InMemoryFileAperture::new(scope, INCARNATION);
    assert_eq!(aperture.open_session()?, SESSION);
    aperture.confirm_session(SESSION)?;
    for (path, causal_site) in [(FILE, 0xA1), (OTHER, 0xA2)] {
        aperture.declare_binding(FileSiteBinding {
            scope,
            host_site: site(path)?,
            causal_site: CausalSiteId::from_bytes([causal_site; 32]),
        })?;
    }
    aperture.observe(host_file(FILE, bytes)?)?;
    aperture.observe(host_file(OTHER, b"other")?)?;
    Ok(aperture)
}

fn read(
    aperture: &mut InMemoryFileAperture,
    path: &str,
) -> Result<FileContentProjection, Box<dyn std::error::Error>> {
    Ok(aperture.projection(site(path)?)?)
}

/// Proposes `bytes` for the file at `path` on `basis` under operation
/// `number`.
fn decide(
    aperture: &mut InMemoryFileAperture,
    number: u8,
    path: &str,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<FileContentDecision, Box<dyn std::error::Error>> {
    let proposal =
        FileContentProposal::new(operation(number), CAPABILITY, site(path)?, basis, bytes)?;
    Ok(aperture.propose_content(proposal)?.decision)
}

/// Saves `bytes` to the file at `path` on a basis read now.
fn save(aperture: &mut InMemoryFileAperture, number: u8, path: &str, bytes: &[u8]) -> TestResult {
    let basis = read(aperture, path)?.basis;
    let decision = decide(aperture, number, path, basis, bytes)?;
    if matches!(decision, FileContentDecision::Committed { .. }) {
        Ok(())
    } else {
        Err(format!("a commit, got {decision:?}").into())
    }
}

fn refused(reason: FileObstructionReason) -> FileContentDecision {
    FileContentDecision::Obstructed { reason }
}

/// Two reads at two coordinates get two tokens. Nobody wrote the site between
/// them, so both are valid, and either can be proposed on.
#[test]
fn tokens_read_at_different_coordinates_are_both_valid_for_an_unwritten_site() -> TestResult {
    for use_first in [true, false] {
        let mut aperture = aperture(SCOPE, b"one")?;
        let first = read(&mut aperture, FILE)?;
        save(&mut aperture, 1, OTHER, b"moved")?;
        let second = read(&mut aperture, FILE)?;
        assert_ne!(first.reading.coordinate, second.reading.coordinate);
        assert_ne!(first.basis, second.basis);

        let basis = if use_first { first.basis } else { second.basis };
        // A proposal that changes nothing leaves both valid.
        assert!(matches!(
            decide(&mut aperture, 2, FILE, second.basis, b"one")?,
            FileContentDecision::Unchanged { .. }
        ));
        assert!(matches!(
            decide(&mut aperture, 3, FILE, basis, b"two")?,
            FileContentDecision::Committed { .. }
        ));
        // Now the site was written, and it has left them both.
        for (number, left) in [(4, first.basis), (5, second.basis)] {
            assert_eq!(
                decide(&mut aperture, number, FILE, left, b"three")?,
                refused(FileObstructionReason::StaleBasis)
            );
        }
    }
    Ok(())
}

/// A commit to one site leaves a token for another valid.
#[test]
fn a_commit_to_one_site_leaves_a_token_for_another_valid() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let before = read(&mut aperture, FILE)?.basis;

    save(&mut aperture, 1, OTHER, b"moved")?;

    let decision = decide(&mut aperture, 2, FILE, before, b"two")?;
    assert!(matches!(decision, FileContentDecision::Committed { .. }));
    Ok(())
}

/// A site that was written and came back to the same bytes has still left the
/// token. Validity is about writes and not about bytes.
#[test]
fn a_site_that_returned_to_the_same_bytes_still_refuses_the_older_token() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?;
    save(&mut aperture, 1, FILE, b"two")?;
    save(&mut aperture, 2, FILE, b"one")?;
    let now = read(&mut aperture, FILE)?;
    assert_eq!(now.bytes, first.bytes);

    for (number, bytes) in (3..).zip([b"one".as_slice(), b"three"]) {
        assert_eq!(
            decide(&mut aperture, number, FILE, first.basis, bytes)?,
            refused(FileObstructionReason::StaleBasis)
        );
    }
    assert_eq!(read(&mut aperture, FILE)?, now);
    Ok(())
}

/// A change the host made to the file is a write like any other.
#[test]
fn an_external_change_makes_a_token_stale() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?.basis;
    aperture.observe(host_file(FILE, b"edited")?)?;

    assert_eq!(
        decide(&mut aperture, 1, FILE, first, b"two")?,
        refused(FileObstructionReason::StaleBasis)
    );
    Ok(())
}

/// A token the aperture never issued for the site is unknown, whatever it is
/// made of, and nothing changes: not one that nobody derived, not one issued
/// for another site, and not the right token for a coordinate nobody read the
/// site at.
#[test]
fn a_token_never_issued_for_the_site_is_unknown_and_nothing_changes() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    save(&mut aperture, 1, OTHER, b"moved")?;
    let other = read(&mut aperture, OTHER)?;
    let unread = FileBasisToken::derive(
        CausalSiteId::from_bytes([0xA1; 32]),
        other.reading.coordinate,
        FileContentDigest::for_bytes(b"one"),
    );
    let made_up = FileBasisToken::from_bytes([0xEE; 32]);

    for (number, basis) in (2..).zip([made_up, other.basis, unread]) {
        for (step, bytes) in [(0, b"one".as_slice()), (10, b"two")] {
            assert_eq!(
                decide(&mut aperture, number + step, FILE, basis, bytes)?,
                refused(FileObstructionReason::UnknownBasis)
            );
        }
    }

    let now = read(&mut aperture, FILE)?;
    assert_eq!(now.bytes, b"one");
    assert_eq!(now.reading.coordinate, other.reading.coordinate);
    // Reading the site there issues the token that was unknown before.
    assert_eq!(now.basis, unread);
    assert!(matches!(
        decide(&mut aperture, 30, FILE, unread, b"two")?,
        FileContentDecision::Committed { .. }
    ));
    Ok(())
}

/// A token is not minted for each read. Two writers that read at one
/// coordinate hold one token.
#[test]
fn a_read_at_the_same_coordinate_reissues_the_same_token() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?;
    let observed_again = aperture.observe(host_file(FILE, b"one")?)?.projection;

    assert_eq!(read(&mut aperture, FILE)?, first);
    assert_eq!(observed_again, first);
    Ok(())
}

/// The basis a commit answers with is issued by the commit. The next save can
/// be made on it with no read in between.
#[test]
fn the_basis_a_commit_answers_with_needs_no_read_to_be_valid() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let mut basis = read(&mut aperture, FILE)?.basis;
    for (number, bytes) in (1..).zip([b"two".as_slice(), b"three"]) {
        let decision = decide(&mut aperture, number, FILE, basis, bytes)?;
        let FileContentDecision::Committed { projection } = decision else {
            return Err(format!("a commit, got {decision:?}").into());
        };
        basis = projection.basis;
    }
    assert_eq!(read(&mut aperture, FILE)?.bytes, b"three");
    Ok(())
}

/// A fresh aperture in the same scope that repeats the changes and then reads
/// the site at the same coordinate issues the token again. Until it reads,
/// the token is unknown to it. After, it holds the bytes the token was read
/// at, so a save on it replaces what its writer saw.
#[test]
fn a_fresh_aperture_issues_the_same_token_once_it_has_read_there() -> TestResult {
    let mut old = aperture(SCOPE, b"one")?;
    save(&mut old, 1, OTHER, b"moved")?;
    let issued = read(&mut old, FILE)?.basis;
    drop(old);

    let mut fresh = aperture(SCOPE, b"one")?;
    save(&mut fresh, 1, OTHER, b"moved")?;
    assert_eq!(
        decide(&mut fresh, 2, FILE, issued, b"two")?,
        refused(FileObstructionReason::UnknownBasis)
    );
    assert_eq!(read(&mut fresh, FILE)?.basis, issued);
    assert!(matches!(
        decide(&mut fresh, 3, FILE, issued, b"two")?,
        FileContentDecision::Committed { .. }
    ));
    Ok(())
}

/// The reference keeps nothing when it is dropped. A token from one aperture
/// is unknown to another whose history is not the same, also in one scope,
/// and also when both hold the same bytes.
#[test]
fn a_token_from_one_aperture_is_unknown_to_a_fresh_one() -> TestResult {
    let mut old = aperture(SCOPE, b"one")?;
    save(&mut old, 1, OTHER, b"moved")?;
    let issued = read(&mut old, FILE)?;
    drop(old);

    let elsewhere = FileBindingScope::from_bytes([0x5D; 32]);
    for scope in [SCOPE, elsewhere] {
        let mut fresh = aperture(scope, b"one")?;
        assert_eq!(read(&mut fresh, FILE)?.bytes, issued.bytes);
        assert_eq!(
            decide(&mut fresh, 1, FILE, issued.basis, b"two")?,
            refused(FileObstructionReason::UnknownBasis)
        );
    }
    Ok(())
}

/// The proposal that changed nothing keeps the basis it was made on, also
/// when that was read at an earlier coordinate. Its receipt offers that basis
/// for the next proposal, and a retry says the same. The reading it answers
/// with is the one that basis was issued with. So a reading taken now, which
/// has a basis of its own, is never another reading under the same key.
#[test]
fn an_unchanged_proposal_keeps_the_basis_it_was_made_on() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let read_first = read(&mut aperture, FILE)?;
    let first = read_first.basis;
    save(&mut aperture, 1, OTHER, b"moved")?;

    let decision = decide(&mut aperture, 2, FILE, first, b"one")?;
    let retried = decide(&mut aperture, 2, FILE, first, b"one")?;
    let read_now = read(&mut aperture, FILE)?;

    let FileContentDecision::Unchanged { projection } = &decision else {
        return Err(format!("nothing to change, got {decision:?}").into());
    };
    assert_eq!(projection, &read_first);
    assert_ne!(projection.reading, read_now.reading);
    assert_eq!(retried, decision);
    assert!(matches!(
        decide(&mut aperture, 3, FILE, first, b"two")?,
        FileContentDecision::Committed { .. }
    ));
    Ok(())
}

/// Checking what a host wrote accepts every token that is still valid, and
/// not only the one a read would issue now.
#[test]
fn a_materialization_is_checked_against_any_valid_token() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?.basis;
    save(&mut aperture, 1, OTHER, b"moved")?;
    let posture = |aperture: &InMemoryFileAperture, basis| {
        let checked = aperture.verify_materialization(site(FILE)?, basis, host_file(FILE, b"one")?);
        Ok::<_, Box<dyn std::error::Error>>(checked?.posture)
    };

    assert_eq!(
        posture(&aperture, first)?,
        MaterializationVerificationPosture::Verified
    );
    save(&mut aperture, 2, FILE, b"two")?;
    let never_issued = FileBasisToken::from_bytes([0xEE; 32]);
    for basis in [first, never_issued] {
        assert_eq!(
            posture(&aperture, basis)?,
            MaterializationVerificationPosture::BasisNotCurrent
        );
    }
    Ok(())
}
