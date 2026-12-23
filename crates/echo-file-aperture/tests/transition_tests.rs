// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! How the in-memory reference moves a binding to another host file site.
//!
//! The owner ruled on flyingrobots/echo#1760 that a replacement and an
//! identity upgrade each need an explicit witnessed transition, that prior
//! evidence is kept, and that nothing is rebound because path names match.

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingFailure,
    FileBindingNotHeld, FileBindingRecord, FileBindingScope, FileBindingTransition,
    FileBindingVersion, FileCapabilityRef, FileContentDecision, FileContentIntentReceipt,
    FileContentProjection, FileContentProposal, FileObstructionReason, FileOperationId,
    FileProposalError, FileReadingCache, FileReadingCoordinate, FileSessionAuthority,
    FileSessionId, FileSiteBinding, FileSiteId, FileSiteIdentityPosture, FileTransitionError,
    FileTransitionEvent, HostFileIdentity, HostFileSnapshot, HostObservationPosture,
    InMemoryFileAperture, MaterializationVerificationPosture,
};
use std::num::NonZeroU64;

type TestError = Box<dyn std::error::Error>;
type TestResult = Result<(), TestError>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
const SESSION: FileSessionId =
    FileSessionId::from_parts(FileSessionAuthority::UNBOUND, INCARNATION, 0);
/// The causal site whose binding these tests move.
const CAUSAL: CausalSiteId = CausalSiteId::from_bytes([0xA1; 32]);
const SPARE_CAUSAL: CausalSiteId = CausalSiteId::from_bytes([0xA3; 32]);
/// A file whose binding never changes. A reading of it tells which
/// coordinate the aperture is at.
const WITNESS_CAUSAL: CausalSiteId = CausalSiteId::from_bytes([0xA2; 32]);

/// One of the three events, with a file's evidence before and after it.
struct Moved {
    event: FileTransitionEvent,
    from: HostFileIdentity,
    to: HostFileIdentity,
}

fn by_path(path: &str) -> Result<HostFileIdentity, FileApertureError> {
    HostFileIdentity::new(path.as_bytes(), None)
}

fn by_platform(path: &str, object: &[u8]) -> Result<HostFileIdentity, FileApertureError> {
    HostFileIdentity::new(path.as_bytes(), Some(object.to_vec()))
}

/// Each event as it reaches an aperture: a file known by its path under
/// another one, another object at one path, and a file known by its path
/// that is now known by its object.
fn events() -> Result<[Moved; 3], FileApertureError> {
    Ok([
        Moved {
            event: FileTransitionEvent::Rename,
            from: by_path("/a")?,
            to: by_path("/b")?,
        },
        Moved {
            event: FileTransitionEvent::Replacement,
            from: by_platform("/a", b"object 1")?,
            to: by_platform("/a", b"object 2")?,
        },
        Moved {
            event: FileTransitionEvent::IdentityUpgrade,
            from: by_path("/a")?,
            to: by_platform("/a", b"object 1")?,
        },
    ])
}

fn binding(
    host: &HostFileIdentity,
    causal_site: CausalSiteId,
) -> Result<FileSiteBinding, FileApertureError> {
    Ok(FileSiteBinding {
        scope: SCOPE,
        host_site: host.site_id()?,
        causal_site,
    })
}

fn witness() -> Result<HostFileIdentity, FileApertureError> {
    by_path("/witness")
}

/// An aperture that holds the witness file and nothing else.
fn aperture() -> Result<InMemoryFileAperture, TestError> {
    let mut aperture = InMemoryFileAperture::new(SCOPE, INCARNATION);
    assert_eq!(aperture.open_session()?, SESSION);
    aperture.confirm_session(SESSION)?;
    aperture.declare_binding(binding(&witness()?, WITNESS_CAUSAL)?)?;
    observe(&mut aperture, &witness()?, b"witness")?;
    Ok(aperture)
}

fn observe(
    aperture: &mut InMemoryFileAperture,
    host: &HostFileIdentity,
    bytes: &[u8],
) -> Result<FileContentProjection, TestError> {
    let snapshot = HostFileSnapshot::new(host.clone(), bytes)?;
    Ok(aperture.observe(snapshot)?.projection)
}

/// An aperture that also binds `host` to [`CAUSAL`], with `one` in it, the
/// version of that binding and the reading.
fn aperture_with(
    host: &HostFileIdentity,
) -> Result<
    (
        InMemoryFileAperture,
        FileBindingVersion,
        FileContentProjection,
    ),
    TestError,
> {
    let mut aperture = aperture()?;
    let version = aperture.declare_binding(binding(host, CAUSAL)?)?;
    let read = observe(&mut aperture, host, b"one")?;
    Ok((aperture, version, read))
}

/// The coordinate the aperture is at now.
fn coordinate(aperture: &mut InMemoryFileAperture) -> Result<FileReadingCoordinate, TestError> {
    Ok(aperture
        .projection(witness()?.site_id()?)?
        .reading
        .coordinate)
}

/// Everything the aperture shows of its bindings, to compare before and
/// after a call that changes nothing.
fn shown(
    aperture: &mut InMemoryFileAperture,
) -> Result<
    (
        FileReadingCoordinate,
        Vec<FileBindingRecord>,
        Vec<FileBindingTransition>,
    ),
    TestError,
> {
    Ok((
        coordinate(aperture)?,
        aperture.binding_records().copied().collect(),
        aperture.binding_transitions().copied().collect(),
    ))
}

fn propose(
    aperture: &mut InMemoryFileAperture,
    number: u64,
    host_site: FileSiteId,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<FileContentIntentReceipt, TestError> {
    let number = NonZeroU64::new(number).ok_or("operations are numbered from one")?;
    let operation = FileOperationId::new(SESSION, number);
    let proposal = FileContentProposal::new(operation, CAPABILITY, host_site, basis, bytes)?;
    Ok(aperture.propose_content(proposal)?)
}

fn committed(receipt: &FileContentIntentReceipt) -> Result<FileContentProjection, TestError> {
    match &receipt.decision {
        FileContentDecision::Committed { projection } => Ok(projection.clone()),
        other => Err(format!("a commit, got {other:?}").into()),
    }
}

const fn refused(reason: FileObstructionReason) -> FileContentDecision {
    FileContentDecision::Obstructed { reason }
}

/// After each event the new host file site reads what the causal site holds,
/// at the strength of its own evidence, and a save through it commits. The
/// old one resolves to nothing. The move is no write, and a basis for another
/// site stays valid.
#[test]
fn a_moved_binding_reads_and_saves_through_the_new_host_file_site() -> TestResult {
    for Moved { event, from, to } in events()? {
        let (mut aperture, version, read) = aperture_with(&from)?;
        let first = propose(&mut aperture, 1, from.site_id()?, read.basis, b"two")?;
        committed(&first)?;
        let elsewhere = aperture.projection(witness()?.site_id()?)?;

        aperture.move_binding(event, CAUSAL, version, &from, &to)?;

        assert_eq!(aperture.resolve(to.site_id()?), Ok(CAUSAL), "{event:?}");
        let moved = aperture.projection(to.site_id()?)?;
        assert_eq!(moved.bytes, b"two");
        assert_eq!(moved.site_id, to.site_id()?);
        assert_eq!(moved.site_identity_posture, to.site_resolution()?.posture);
        assert_eq!(
            aperture.resolve(from.site_id()?),
            Err(FileBindingFailure::Missing)
        );
        let saved = propose(&mut aperture, 2, to.site_id()?, moved.basis, b"three")?;
        assert_eq!(committed(&saved)?.bytes, b"three");
        // The move wrote nothing, and left a basis for another site valid.
        assert_eq!(saved.prior_revision, first.settled_revision);
        let other = propose(
            &mut aperture,
            3,
            elsewhere.site_id,
            elsewhere.basis,
            b"changed",
        )?;
        committed(&other)?;
    }
    Ok(())
}

/// The record names the event, both host file sites with the strength of the
/// evidence for each, both versions and the coordinate the move led to. Both
/// versions have a record of their own, and one ends at the coordinate the
/// other begins at.
#[test]
fn the_record_of_a_transition_links_the_version_it_ended_to_the_one_it_began() -> TestResult {
    for Moved { event, from, to } in events()? {
        let (mut aperture, version, _) = aperture_with(&from)?;
        let declared = aperture
            .binding_records()
            .find(|record| record.binding.causal_site == CAUSAL)
            .copied()
            .ok_or("the binding has a record")?;

        let moved = aperture.move_binding(event, CAUSAL, version, &from, &to)?;

        let at = coordinate(&mut aperture)?;
        assert_eq!(moved.event, event);
        assert_eq!((moved.scope, moved.causal_site), (SCOPE, CAUSAL));
        assert_eq!(moved.from, from.site_resolution()?);
        assert_eq!(moved.to, to.site_resolution()?);
        assert_eq!((moved.ended.as_u64(), moved.began.as_u64()), (1, 2));
        assert_eq!(moved.at, at);
        assert_eq!(
            aperture.binding_transitions().copied().collect::<Vec<_>>(),
            [moved]
        );
        let records = aperture
            .binding_records()
            .filter(|record| record.binding.causal_site == CAUSAL)
            .map(|record| {
                (
                    record.binding,
                    record.version,
                    record.declared_at,
                    record.ended_at,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            records,
            [
                (declared.binding, version, declared.declared_at, Some(at)),
                (binding(&to, CAUSAL)?, moved.began, at, None),
            ]
        );
    }
    Ok(())
}

/// A basis read before a move is good through neither host file site after
/// it: the old one is unresolved, and through the new one it is stale.
#[test]
fn a_basis_read_before_a_move_is_obstructed_through_either_host_file_site() -> TestResult {
    for Moved { event, from, to } in events()? {
        let (mut aperture, version, read) = aperture_with(&from)?;

        aperture.move_binding(event, CAUSAL, version, &from, &to)?;

        for (number, host, bytes, reason) in [
            (1, &from, b"two", FileObstructionReason::UnresolvedSite),
            (2, &to, b"two", FileObstructionReason::StaleBasis),
            (3, &to, b"one", FileObstructionReason::StaleBasis),
        ] {
            let receipt = propose(&mut aperture, number, host.site_id()?, read.basis, bytes)?;
            assert_eq!(receipt.decision, refused(reason), "{event:?} {number}");
        }
        let checked = aperture.verify_materialization(
            to.site_id()?,
            read.basis,
            HostFileSnapshot::new(to.clone(), b"one")?,
        )?;
        assert_eq!(
            checked.posture,
            MaterializationVerificationPosture::BasisNotCurrent
        );
    }
    Ok(())
}

/// A reading cached before a move is not served after it, neither for the
/// causal site that moved nor for another.
#[test]
fn a_reading_cached_before_a_move_is_not_served_after_it() -> TestResult {
    for Moved { event, from, to } in events()? {
        let (mut aperture, version, read) = aperture_with(&from)?;
        let mut cache = FileReadingCache::default();
        cache.insert(read);
        cache.insert(aperture.projection(witness()?.site_id()?)?);

        aperture.move_binding(event, CAUSAL, version, &from, &to)?;

        for host in [to, witness()?] {
            let now = aperture.projection(host.site_id()?)?;
            assert_eq!(cache.get(&now.reading), None, "{event:?}");
        }
    }
    Ok(())
}

/// Without a transition, a host file site at the path of a bound one is not
/// bound, and a declaration cannot make it so.
#[test]
fn an_equal_path_without_a_transition_binds_nothing() -> TestResult {
    let (bound, same_path) = (by_path("/a")?, by_platform("/a", b"object 1")?);
    let (mut aperture, _, _) = aperture_with(&bound)?;

    assert_eq!(
        aperture.resolve(same_path.site_id()?),
        Err(FileBindingFailure::Missing)
    );
    assert_eq!(
        aperture.declare_binding(binding(&same_path, CAUSAL)?),
        Err(FileApertureError::CausalSiteAlreadyBound {
            causal_site: CAUSAL,
            host_site: bound.site_id()?
        })
    );
    Ok(())
}

/// A move from a binding that is not held is an error and changes nothing:
/// one never declared, one that ended, and one whose host file site is not
/// the one named.
#[test]
fn a_move_from_a_binding_that_is_not_held_changes_nothing() -> TestResult {
    let (a, b, c) = (by_path("/a")?, by_path("/b")?, by_path("/c")?);
    let (mut aperture, version, _) = aperture_with(&a)?;
    let not_held = |from: &HostFileIdentity, causal, version| {
        Ok::<_, TestError>(FileTransitionError::NotHeld(FileBindingNotHeld {
            binding: binding(from, causal)?,
            version,
        }))
    };
    let later = FileBindingVersion::from_u64(2);
    let before = shown(&mut aperture)?;
    for (from, causal, version) in [
        (&a, SPARE_CAUSAL, version),
        (&b, CAUSAL, version),
        (&a, CAUSAL, later),
    ] {
        assert_eq!(
            aperture.move_binding(FileTransitionEvent::Rename, causal, version, from, &c),
            Err(not_held(from, causal, version)?)
        );
        assert_eq!(shown(&mut aperture)?, before);
    }

    aperture.end_binding(binding(&a, CAUSAL)?, version)?;
    let before = shown(&mut aperture)?;
    assert_eq!(
        aperture.move_binding(FileTransitionEvent::Rename, CAUSAL, version, &a, &c),
        Err(not_held(&a, CAUSAL, version)?)
    );
    assert_eq!(shown(&mut aperture)?, before);
    Ok(())
}

/// A request to move that arrives again changes nothing, also after the
/// binding came back to the host file site it names. The host finds the
/// answer it lost as the one transition that ended that version. An end that names the
/// version the move ended changes nothing either.
#[test]
fn a_late_repeat_of_a_move_changes_nothing() -> TestResult {
    let (a, b) = (by_path("/a")?, by_path("/b")?);
    let (mut aperture, first, _) = aperture_with(&a)?;
    let rename = FileTransitionEvent::Rename;
    let answer = aperture.move_binding(rename, CAUSAL, first, &a, &b)?;
    let second = answer.began;

    let before = shown(&mut aperture)?;
    assert!(aperture
        .move_binding(rename, CAUSAL, first, &a, &b)
        .is_err());
    assert_eq!(shown(&mut aperture)?, before);

    aperture.move_binding(rename, CAUSAL, second, &b, &a)?;
    let before = shown(&mut aperture)?;
    assert!(aperture
        .move_binding(rename, CAUSAL, first, &a, &b)
        .is_err());
    assert!(aperture.end_binding(binding(&a, CAUSAL)?, first).is_err());
    assert_eq!(shown(&mut aperture)?, before);
    let ended_first = aperture
        .binding_transitions()
        .filter(|moved| moved.causal_site == CAUSAL && moved.ended == first)
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(ended_first, [answer]);
    Ok(())
}

/// A move to a host file site that holds a binding is an error and changes
/// nothing. That covers one with two candidates, one whose causal site holds
/// nothing, and the host file site the binding is at. A host file site whose
/// binding ended takes one.
#[test]
fn a_move_to_a_host_file_site_with_a_binding_changes_nothing() -> TestResult {
    let (a, b) = (by_path("/a")?, by_path("/b")?);
    let (mut aperture, version, _) = aperture_with(&a)?;
    let rename = FileTransitionEvent::Rename;
    let taken = |to: &HostFileIdentity| {
        Ok::<_, TestError>(FileTransitionError::HostSiteBound {
            host_site: to.site_id()?,
        })
    };
    let before = shown(&mut aperture)?;
    assert_eq!(
        aperture.move_binding(rename, CAUSAL, version, &a, &a),
        Err(taken(&a)?)
    );
    assert_eq!(shown(&mut aperture)?, before);

    let other = CausalSiteId::from_bytes([0xA4; 32]);
    let mut held = Vec::new();
    for causal_site in [SPARE_CAUSAL, other] {
        let bound = binding(&b, causal_site)?;
        held.push((bound, aperture.declare_binding(bound)?));
        let before = shown(&mut aperture)?;
        assert_eq!(
            aperture.move_binding(rename, CAUSAL, version, &a, &b),
            Err(taken(&b)?)
        );
        assert_eq!(shown(&mut aperture)?, before);
    }

    for (bound, version) in held {
        aperture.end_binding(bound, version)?;
    }
    aperture.move_binding(rename, CAUSAL, version, &a, &b)?;
    assert_eq!(aperture.resolve(b.site_id()?), Ok(CAUSAL));
    Ok(())
}

/// A file is moved over a bound one in two changes: the displaced file's
/// binding goes to where that file is, and then the other takes its place.
/// Both keep their content. In between the host file site is unresolved.
#[test]
fn a_file_is_moved_over_a_bound_one_after_that_one_moved_away() -> TestResult {
    let (a, b, backup) = (by_path("/a")?, by_path("/b")?, by_path("/b~")?);
    let (mut aperture, version, _) = aperture_with(&a)?;
    let displaced = aperture.declare_binding(binding(&b, SPARE_CAUSAL)?)?;
    observe(&mut aperture, &b, b"displaced")?;
    let rename = FileTransitionEvent::Rename;

    aperture.move_binding(rename, SPARE_CAUSAL, displaced, &b, &backup)?;
    assert_eq!(
        aperture.resolve(b.site_id()?),
        Err(FileBindingFailure::Missing)
    );
    aperture.move_binding(rename, CAUSAL, version, &a, &b)?;

    assert_eq!(aperture.projection(b.site_id()?)?.bytes, b"one");
    assert_eq!(aperture.projection(backup.site_id()?)?.bytes, b"displaced");
    Ok(())
}

/// A displaced file whose binding was ended turns up elsewhere. It cannot be
/// declared there, and declared again where it was it makes that site
/// ambiguous. Once the other file's binding ended, the displaced one moves, and
/// the other is declared again.
#[test]
fn a_displaced_file_whose_binding_ended_moves_once_its_old_site_is_free() -> TestResult {
    let (a, b, found) = (by_path("/a")?, by_path("/b")?, by_path("/c")?);
    let (mut aperture, version, _) = aperture_with(&a)?;
    let displaced = binding(&b, SPARE_CAUSAL)?;
    let ended = aperture.declare_binding(displaced)?;
    observe(&mut aperture, &b, b"displaced")?;
    aperture.end_binding(displaced, ended)?;
    let rename = FileTransitionEvent::Rename;
    let over = aperture.move_binding(rename, CAUSAL, version, &a, &b)?;

    assert_eq!(
        aperture.declare_binding(binding(&found, SPARE_CAUSAL)?),
        Err(FileApertureError::CausalSiteAlreadyBound {
            causal_site: SPARE_CAUSAL,
            host_site: b.site_id()?
        })
    );
    let again = aperture.declare_binding(displaced)?;
    assert_eq!(
        aperture.move_binding(rename, SPARE_CAUSAL, again, &b, &found),
        Err(FileTransitionError::AmbiguousHostSite {
            host_site: b.site_id()?
        })
    );
    aperture.end_binding(displaced, again)?;

    aperture.end_binding(binding(&b, CAUSAL)?, over.began)?;
    let again = aperture.declare_binding(displaced)?;
    aperture.move_binding(rename, SPARE_CAUSAL, again, &b, &found)?;
    aperture.declare_binding(binding(&b, CAUSAL)?)?;

    assert_eq!(aperture.projection(b.site_id()?)?.bytes, b"one");
    assert_eq!(aperture.projection(found.site_id()?)?.bytes, b"displaced");
    Ok(())
}

/// A binding is not moved away from an ambiguous host file site: what is
/// left behind would resolve, and nobody decided between the two. Once the
/// host ended one of them, the other moves.
#[test]
fn a_move_from_an_ambiguous_host_file_site_changes_nothing() -> TestResult {
    let (a, b) = (by_path("/a")?, by_path("/b")?);
    let (mut aperture, version, _) = aperture_with(&a)?;
    let spare = binding(&a, SPARE_CAUSAL)?;
    let spare_version = aperture.declare_binding(spare)?;
    let rename = FileTransitionEvent::Rename;
    let before = shown(&mut aperture)?;

    for (causal_site, version) in [(CAUSAL, version), (SPARE_CAUSAL, spare_version)] {
        assert_eq!(
            aperture.move_binding(rename, causal_site, version, &a, &b),
            Err(FileTransitionError::AmbiguousHostSite {
                host_site: a.site_id()?
            })
        );
        assert_eq!(shown(&mut aperture)?, before);
    }
    assert_eq!(
        aperture.resolve(a.site_id()?),
        Err(FileBindingFailure::Ambiguous)
    );

    aperture.end_binding(spare, spare_version)?;
    aperture.move_binding(rename, CAUSAL, version, &a, &b)?;
    assert_eq!(aperture.resolve(b.site_id()?), Ok(CAUSAL));
    Ok(())
}

/// An upgrade is to stronger evidence. Weaker evidence and evidence of the
/// same strength are errors and change nothing. The strength is read from
/// the evidence, and not from what the caller says of it. A rename to weaker
/// evidence is a move, and its record says so.
#[test]
fn an_upgrade_to_evidence_that_is_not_stronger_changes_nothing() -> TestResult {
    use FileSiteIdentityPosture::{PathBound, PlatformStable};
    let (path, other_path) = (by_path("/a")?, by_path("/b")?);
    let (object, other_object) = (by_platform("/a", b"1")?, by_platform("/a", b"2")?);
    for (from, to, strengths) in [
        (&object, &path, (PlatformStable, PathBound)),
        (&object, &other_object, (PlatformStable, PlatformStable)),
        (&path, &other_path, (PathBound, PathBound)),
    ] {
        let (mut aperture, version, _) = aperture_with(from)?;
        let before = shown(&mut aperture)?;

        assert_eq!(
            aperture.move_binding(
                FileTransitionEvent::IdentityUpgrade,
                CAUSAL,
                version,
                from,
                to
            ),
            Err(FileTransitionError::NotStronger {
                from: strengths.0,
                to: strengths.1
            })
        );
        assert_eq!(shown(&mut aperture)?, before);

        let moved =
            aperture.move_binding(FileTransitionEvent::Rename, CAUSAL, version, from, to)?;
        assert_eq!((moved.from.posture, moved.to.posture), strengths);
    }
    Ok(())
}

/// Evidence that identifies nothing is an error and changes nothing.
#[test]
fn a_move_with_evidence_that_identifies_nothing_changes_nothing() -> TestResult {
    let a = by_path("/a")?;
    let (mut aperture, version, _) = aperture_with(&a)?;
    let empty = HostFileIdentity {
        path_evidence: b"/b".to_vec(),
        platform_identity: Some(Vec::new()),
    };
    let before = shown(&mut aperture)?;

    assert_eq!(
        aperture.move_binding(FileTransitionEvent::Rename, CAUSAL, version, &a, &empty),
        Err(FileTransitionError::Evidence(
            FileApertureError::EmptyPlatformIdentity
        ))
    );
    assert_eq!(shown(&mut aperture)?, before);
    Ok(())
}

/// Two moves out and back leave the content where it was and every earlier
/// basis stale. Versions go on, and each move has its record, in order.
#[test]
fn a_move_out_and_back_does_not_make_an_old_basis_valid_again() -> TestResult {
    let (a, b) = (by_path("/a")?, by_path("/b")?);
    let (mut aperture, first, at_a) = aperture_with(&a)?;
    let rename = FileTransitionEvent::Rename;
    let out = aperture.move_binding(rename, CAUSAL, first, &a, &b)?;
    let at_b = aperture.projection(b.site_id()?)?;
    let back = aperture.move_binding(rename, CAUSAL, out.began, &b, &a)?;

    assert_eq!(back.ended, out.began);
    assert_eq!(back.began.as_u64(), 3);
    assert_eq!(
        aperture.binding_transitions().copied().collect::<Vec<_>>(),
        [out, back]
    );
    for (number, basis) in [(1, at_a.basis), (2, at_b.basis)] {
        assert_eq!(
            propose(&mut aperture, number, a.site_id()?, basis, b"two")?.decision,
            refused(FileObstructionReason::StaleBasis)
        );
    }
    let now = aperture.projection(a.site_id()?)?;
    assert_eq!(now.bytes, b"one");
    committed(&propose(&mut aperture, 3, a.site_id()?, now.basis, b"two")?)?;
    Ok(())
}

/// A binding can move before anything was observed. The new host file site
/// then imports, at the strength of its own evidence.
#[test]
fn a_binding_can_move_before_anything_was_observed() -> TestResult {
    let (a, object) = (by_path("/a")?, by_platform("/a", b"1")?);
    let mut aperture = aperture()?;
    let version = aperture.declare_binding(binding(&a, CAUSAL)?)?;

    aperture.move_binding(
        FileTransitionEvent::IdentityUpgrade,
        CAUSAL,
        version,
        &a,
        &object,
    )?;

    assert_eq!(
        aperture.resolve(object.site_id()?),
        Err(FileBindingFailure::Invalid)
    );
    let observed = aperture.observe(HostFileSnapshot::new(object, b"one")?)?;
    assert_eq!(observed.posture, HostObservationPosture::InitialImport);
    assert_eq!(
        observed.projection.site_identity_posture,
        FileSiteIdentityPosture::PlatformStable
    );
    Ok(())
}

/// After a move the causal site belongs to the new host file site. A
/// declaration at the old one is refused, also once the binding has ended,
/// and one at the new one takes it up again. The old host file site is free
/// for another causal site.
#[test]
fn a_causal_site_belongs_to_the_host_file_site_it_moved_to() -> TestResult {
    let (a, b) = (by_path("/a")?, by_path("/b")?);
    let (mut aperture, version, _) = aperture_with(&a)?;
    let moved = aperture.move_binding(FileTransitionEvent::Rename, CAUSAL, version, &a, &b)?;
    let refused = Err(FileApertureError::CausalSiteAlreadyBound {
        causal_site: CAUSAL,
        host_site: b.site_id()?,
    });

    assert_eq!(aperture.declare_binding(binding(&a, CAUSAL)?), refused);
    aperture.end_binding(binding(&b, CAUSAL)?, moved.began)?;
    assert_eq!(aperture.declare_binding(binding(&a, CAUSAL)?), refused);
    assert_eq!(aperture.declare_binding(binding(&b, CAUSAL)?)?.as_u64(), 3);

    aperture.declare_binding(binding(&a, SPARE_CAUSAL)?)?;
    let imported = observe(&mut aperture, &a, b"another file")?;
    assert_eq!(imported.reading.causal_site, SPARE_CAUSAL);
    assert_eq!(aperture.projection(b.site_id()?)?.bytes, b"one");
    Ok(())
}

/// An operation keeps the receipt it first got. The site is part of what an
/// operation is, so a retry names the old host file site, though that no
/// longer resolves. The same ID at the new one is another request under a
/// used ID, and is malformed.
#[test]
fn a_retry_of_an_operation_decided_before_a_move_gets_its_first_receipt() -> TestResult {
    for Moved { event, from, to } in events()? {
        let (mut aperture, version, read) = aperture_with(&from)?;
        let old = from.site_id()?;
        let first = propose(&mut aperture, 1, old, read.basis, b"two")?;
        committed(&first)?;
        let stale = propose(&mut aperture, 2, old, read.basis, b"three")?;
        assert_eq!(stale.decision, refused(FileObstructionReason::StaleBasis));

        aperture.move_binding(event, CAUSAL, version, &from, &to)?;
        let before = shown(&mut aperture)?;

        assert_eq!(propose(&mut aperture, 1, old, read.basis, b"two")?, first);
        assert_eq!(propose(&mut aperture, 2, old, read.basis, b"three")?, stale);
        let operation_id = first.operation_id;
        let elsewhere =
            FileContentProposal::new(operation_id, CAPABILITY, to.site_id()?, read.basis, b"two")?;
        assert_eq!(
            aperture.propose_content(elsewhere),
            Err(FileProposalError::MalformedRequest(
                FileApertureError::OperationIdReused { operation_id }
            ))
        );
        assert_eq!(shown(&mut aperture)?, before);
        assert_eq!(aperture.projection(to.site_id()?)?.bytes, b"two");
    }
    Ok(())
}

/// A coordinate names the event of a move, the causal site that moved and
/// where to. Apertures in one scope that differ in one of them alone name
/// their readings apart.
#[test]
fn a_coordinate_names_the_event_the_causal_site_and_the_new_host_file_site() -> TestResult {
    use FileTransitionEvent::{Rename, Replacement};
    let (a, b) = (by_path("/a")?, by_path("/b")?);
    let (c, d) = (by_path("/c")?, by_path("/d")?);
    let mut coordinates = Vec::new();
    for (event, causal_site, from, to) in [
        (Rename, CAUSAL, &a, &c),
        (Replacement, CAUSAL, &a, &c),
        (Rename, SPARE_CAUSAL, &b, &c),
        (Rename, CAUSAL, &a, &d),
    ] {
        let mut aperture = aperture()?;
        aperture.declare_binding(binding(&a, CAUSAL)?)?;
        aperture.declare_binding(binding(&b, SPARE_CAUSAL)?)?;
        let first = FileBindingVersion::from_u64(1);
        aperture.move_binding(event, causal_site, first, from, to)?;
        let at = coordinate(&mut aperture)?;
        assert!(!coordinates.contains(&at), "{event:?}");
        coordinates.push(at);
    }
    Ok(())
}
