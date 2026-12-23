// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Which basis tokens the in-memory reference issues, and which it accepts.
//!
//! A token names one read of one causal site at one coordinate. It is valid
//! while the site has not been written since that read. The rules any
//! implementation keeps are cases in `echo_file_aperture::conformance`. The
//! runtime binding's conformance tests assert the same rules in
//! `tests/file-aperture-host-consumer/`.

use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileBasisToken, FileBindingScope, FileCapabilityRef,
    FileContentDecision, FileContentDigest, FileContentProjection, FileContentProposal,
    FileObstructionReason, FileOperationId, FileSessionAuthority, FileSessionId, FileSiteBinding,
    FileSiteId, HostFileIdentity, HostFileSnapshot, InMemoryFileAperture,
    MaterializationVerificationPosture,
};
use std::num::NonZeroU64;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
/// The session every operation here is numbered in.
const SESSION: FileSessionId =
    FileSessionId::from_parts(FileSessionAuthority::UNBOUND, INCARNATION, 0);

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

/// A change the host made to the file is a write like any other.
#[test]
fn an_external_change_makes_a_token_stale() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?.basis;
    aperture.observe(host_file(FILE, b"edited")?)?;

    for (number, bytes) in (1..).zip([b"two".as_slice(), b"one", b"edited"]) {
        assert_eq!(
            decide(&mut aperture, number, FILE, first, bytes)?,
            refused(FileObstructionReason::StaleBasis)
        );
    }
    Ok(())
}

/// An observation that changes nothing moves no coordinate, so it issues the
/// token a read there got.
#[test]
fn an_observation_that_changes_nothing_reissues_the_same_token() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?;
    let observed_again = aperture.observe(host_file(FILE, b"one")?)?.projection;

    assert_eq!(read(&mut aperture, FILE)?, first);
    assert_eq!(observed_again, first);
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

/// The reference answers a save that changed nothing with the very reading
/// its basis was issued with, also when that was at an earlier coordinate.
/// So a reading taken now is never another reading under the same key.
#[test]
fn an_unchanged_proposal_is_answered_with_the_reading_it_was_made_on() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let read_first = read(&mut aperture, FILE)?;
    save(&mut aperture, 1, OTHER, b"moved")?;

    let decision = decide(&mut aperture, 2, FILE, read_first.basis, b"one")?;

    let read_now = read(&mut aperture, FILE)?;
    assert_ne!(read_now.reading, read_first.reading);
    assert_eq!(
        decision,
        FileContentDecision::Unchanged {
            projection: read_first
        }
    );
    Ok(())
}

/// The token is the public derivation of the causal site, the coordinate and
/// the content. It is unknown until the site is read there, and that read
/// issues it.
#[test]
fn a_correctly_derived_token_is_unknown_until_a_read_issues_it() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    save(&mut aperture, 1, OTHER, b"moved")?;
    let coordinate = read(&mut aperture, OTHER)?.reading.coordinate;
    let derived = FileBasisToken::derive(
        CausalSiteId::from_bytes([0xA1; 32]),
        coordinate,
        FileContentDigest::for_bytes(b"one"),
    );

    let early = decide(&mut aperture, 2, FILE, derived, b"two")?;
    assert_eq!(early, refused(FileObstructionReason::UnknownBasis));
    assert_eq!(read(&mut aperture, FILE)?.basis, derived);
    let decision = decide(&mut aperture, 3, FILE, derived, b"two")?;
    assert!(matches!(decision, FileContentDecision::Committed { .. }));
    Ok(())
}

/// Neither a refusal nor a save that changes nothing moves a coordinate in
/// the reference, so a reading taken after one is the reading taken before.
#[test]
fn a_decision_that_writes_nothing_leaves_the_reading_as_it_was() -> TestResult {
    let mut aperture = aperture(SCOPE, b"one")?;
    let first = read(&mut aperture, FILE)?.basis;
    save(&mut aperture, 1, FILE, b"two")?;
    let now = read(&mut aperture, FILE)?;
    let never_issued = FileBasisToken::from_bytes([0xEE; 32]);

    for (number, basis) in (2..).zip([first, never_issued]) {
        decide(&mut aperture, number, FILE, basis, b"three")?;
        assert_eq!(read(&mut aperture, FILE)?, now);
    }
    let same = decide(&mut aperture, 4, FILE, now.basis, b"two")?;
    assert!(matches!(same, FileContentDecision::Unchanged { .. }));
    assert_eq!(read(&mut aperture, FILE)?, now);
    Ok(())
}
