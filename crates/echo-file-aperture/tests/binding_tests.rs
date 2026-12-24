// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! How the in-memory reference ends a binding, and what outlives it.
//!
//! The owner ruled on flyingrobots/echo#1760 that a binding is versioned and
//! has a witnessed lifetime. Ending one ends the relationship, and keeps its
//! evidence and the causal content. No operation of the `FileAperture` trait
//! declares or ends a binding, so none of these is a shared case.

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingFailure,
    FileBindingNotHeld, FileBindingRecord, FileBindingScope, FileBindingVersion, FileCapabilityRef,
    FileContentDecision, FileContentIntentReceipt, FileContentProjection, FileContentProposal,
    FileEvidence, FileObstructionReason, FileOperationId, FileReadingCache, FileReadingCoordinate,
    FileSessionAuthority, FileSessionId, FileSiteBinding, FileSiteId, HostFileIdentity,
    HostFileSnapshot, HostObservationPosture, InMemoryFileAperture,
    MaterializationVerificationPosture,
};
use std::num::NonZeroU64;

type TestError = Box<dyn std::error::Error>;
type TestResult = Result<(), TestError>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
/// The session every operation here is numbered in.
const SESSION: FileSessionId =
    FileSessionId::from_parts(FileSessionAuthority::UNBOUND, INCARNATION, 0);

/// The file whose binding these tests end.
const FILE: &str = "/tmp/file.txt";
/// The causal site [`FILE`] is bound to.
const CAUSAL: CausalSiteId = CausalSiteId::from_bytes([0xA1; 32]);
/// A file whose binding is held throughout. A reading of it tells which
/// coordinate the aperture is at, also while [`FILE`] resolves to nothing.
const WITNESS: &str = "/tmp/witness.txt";
const WITNESS_CAUSAL: CausalSiteId = CausalSiteId::from_bytes([0xA2; 32]);
/// A causal site nothing is bound to unless a test does so.
const SPARE_CAUSAL: CausalSiteId = CausalSiteId::from_bytes([0xA3; 32]);

fn site(path: &str) -> Result<FileSiteId, FileApertureError> {
    HostFileIdentity::new(path.as_bytes(), None)?.site_id()
}

fn host_file(path: &str, bytes: &[u8]) -> Result<HostFileSnapshot, FileApertureError> {
    HostFileSnapshot::new(HostFileIdentity::new(path.as_bytes(), None)?, bytes)
}

fn binding(path: &str, causal_site: CausalSiteId) -> Result<FileSiteBinding, FileApertureError> {
    Ok(FileSiteBinding {
        scope: SCOPE,
        host_site: site(path)?,
        causal_site,
    })
}

/// An aperture that holds [`WITNESS`] and binds nothing else.
fn aperture() -> Result<InMemoryFileAperture, TestError> {
    let mut aperture = InMemoryFileAperture::new(SCOPE, INCARNATION);
    assert_eq!(aperture.open_session()?, SESSION);
    aperture.confirm_session(SESSION)?;
    aperture.declare_binding(binding(WITNESS, WITNESS_CAUSAL)?)?;
    aperture.observe(host_file(WITNESS, b"witness")?)?;
    Ok(aperture)
}

/// An aperture that also binds [`FILE`], with `one` in it, and the reading
/// of it.
fn aperture_with_file() -> Result<(InMemoryFileAperture, FileContentProjection), TestError> {
    let mut aperture = aperture()?;
    aperture.declare_binding(binding(FILE, CAUSAL)?)?;
    let read = aperture.observe(host_file(FILE, b"one")?)?.projection;
    Ok((aperture, read))
}

/// The coordinate the aperture is at now.
fn coordinate(aperture: &mut InMemoryFileAperture) -> Result<FileReadingCoordinate, TestError> {
    Ok(aperture.projection(site(WITNESS)?)?.reading.coordinate)
}

/// Every record of a binding to `causal_site`, oldest first.
fn records(aperture: &InMemoryFileAperture, causal_site: CausalSiteId) -> Vec<FileBindingRecord> {
    aperture
        .binding_records()
        .filter(|record| record.binding.causal_site == causal_site)
        .copied()
        .collect()
}

/// Ends the version of `bound` that the aperture holds, and returns its
/// record.
fn end(
    aperture: &mut InMemoryFileAperture,
    bound: FileSiteBinding,
) -> Result<FileBindingRecord, TestError> {
    let version = aperture
        .binding_records()
        .find(|record| record.binding == bound && record.ended_at.is_none())
        .ok_or("the binding is held")?
        .version;
    Ok(aperture.end_binding(bound, version)?)
}

/// Proposes `bytes` for the file at `path` on `basis` under operation
/// `number`. Zero is not a number, and stands for one here.
fn propose(
    aperture: &mut InMemoryFileAperture,
    number: u64,
    path: &str,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<FileContentIntentReceipt, TestError> {
    let number = NonZeroU64::new(number).unwrap_or(NonZeroU64::MIN);
    let proposal = FileContentProposal::new(
        FileOperationId::new(SESSION, number),
        CAPABILITY,
        site(path)?,
        basis,
        bytes,
    )?;
    Ok(aperture.propose_content(proposal)?)
}

/// The reading a proposal that committed settled at.
fn committed(receipt: &FileContentIntentReceipt) -> Result<FileContentProjection, TestError> {
    match &receipt.decision {
        FileContentDecision::Committed { projection } => Ok(projection.clone()),
        other => Err(format!("a commit, got {other:?}").into()),
    }
}

const fn refused(reason: FileObstructionReason) -> FileContentDecision {
    FileContentDecision::Obstructed { reason }
}

/// Once its binding ended, a host file site resolves to nothing, for every
/// call that takes one. A proposal through it is obstructed as unresolved,
/// also on the basis that was valid a moment ago.
#[test]
fn a_host_file_site_whose_binding_ended_is_unresolved() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let site_id = site(FILE)?;

    end(&mut aperture, binding(FILE, CAUSAL)?)?;

    let missing = FileApertureError::UnresolvedFileSite {
        site_id,
        failure: FileBindingFailure::Missing,
    };
    assert_eq!(aperture.resolve(site_id), Err(FileBindingFailure::Missing));
    assert_eq!(aperture.projection(site_id), Err(missing.clone()));
    assert_eq!(
        aperture.observe(host_file(FILE, b"two")?),
        Err(missing.clone())
    );
    assert_eq!(
        aperture.verify_materialization(site_id, read.basis, host_file(FILE, b"one")?),
        Err(missing)
    );
    assert_eq!(
        propose(&mut aperture, 1, FILE, read.basis, b"two")?.decision,
        refused(FileObstructionReason::UnresolvedSite)
    );
    Ok(())
}

/// Declare, save, end, declare again, save. The causal site keeps its
/// content and its revision while nothing is bound to it, and the binding
/// declared again has the next version.
#[test]
fn a_binding_declared_again_reads_the_kept_content_at_a_later_version() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let first = propose(&mut aperture, 1, FILE, read.basis, b"two")?;
    let saved = committed(&first)?;

    end(&mut aperture, binding(FILE, CAUSAL)?)?;
    aperture.declare_binding(binding(FILE, CAUSAL)?)?;

    assert_eq!(aperture.resolve(site(FILE)?), Ok(CAUSAL));
    let again = aperture.projection(site(FILE)?)?;
    assert_eq!(again.bytes, b"two");
    assert_eq!(again.content_digest, saved.content_digest);
    assert_eq!(again.site_identity_posture, saved.site_identity_posture);

    let second = propose(&mut aperture, 2, FILE, again.basis, b"three")?;
    assert_eq!(committed(&second)?.bytes, b"three");
    assert_eq!(second.prior_revision, first.settled_revision);

    let versions = records(&aperture, CAUSAL)
        .iter()
        .map(|record| record.version.as_u64())
        .collect::<Vec<_>>();
    assert_eq!(versions, [1, 2]);
    Ok(())
}

/// The record of an ended binding names its scope, both sites, its version
/// and the coordinates its declaration and its end moved the aperture to. It
/// is what ending the binding answers with, and it reads the same after the
/// binding is declared again.
#[test]
fn the_record_of_an_ended_binding_is_kept_after_it_is_declared_again() -> TestResult {
    let mut aperture = aperture()?;
    let bound = binding(FILE, CAUSAL)?;
    let version = aperture.declare_binding(bound)?;
    let declared_at = coordinate(&mut aperture)?;
    let held = records(&aperture, CAUSAL);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].binding, bound);
    assert_eq!(held[0].version, version);
    assert_eq!(held[0].declared_at, declared_at);
    assert_eq!(held[0].ended_at, None);
    aperture.observe(host_file(FILE, b"one")?)?;

    let ended = aperture.end_binding(bound, version)?;

    let ended_at = coordinate(&mut aperture)?;
    assert_eq!(ended.binding.scope, SCOPE);
    assert_eq!(ended.binding.host_site, site(FILE)?);
    assert_eq!(ended.binding.causal_site, CAUSAL);
    assert_eq!(ended.version.as_u64(), 1);
    assert_eq!(ended.declared_at, declared_at);
    assert_eq!(ended.ended_at, Some(ended_at));
    assert_eq!(records(&aperture, CAUSAL), [ended]);

    aperture.declare_binding(bound)?;

    let redeclared_at = coordinate(&mut aperture)?;
    let both = records(&aperture, CAUSAL);
    assert_eq!(both.len(), 2);
    assert_eq!(both[0], ended);
    assert_eq!(both[1].binding, bound);
    assert_eq!(both[1].declared_at, redeclared_at);
    assert_eq!(both[1].ended_at, None);
    assert!(both[1].version > ended.version);
    Ok(())
}

/// A basis is good for the binding it was read through. One read before the
/// end is stale after the binding is declared again, whatever bytes are
/// proposed on it, though nobody wrote the site. That holds for the basis a
/// commit answered with too. A read through the new binding gives one that
/// is valid.
#[test]
fn a_basis_read_before_a_binding_ended_is_stale_once_it_is_declared_again() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let first = propose(&mut aperture, 1, FILE, read.basis, b"two")?;
    let from_commit = committed(&first)?.basis;
    // Another site's change, so that this read is at a coordinate of its own.
    aperture.observe(host_file(WITNESS, b"moved")?)?;
    let from_read = aperture.projection(site(FILE)?)?.basis;
    assert_ne!(from_commit, from_read);

    end(&mut aperture, binding(FILE, CAUSAL)?)?;
    aperture.declare_binding(binding(FILE, CAUSAL)?)?;

    let mut number = 2;
    for basis in [from_commit, from_read] {
        for bytes in [b"two".as_slice(), b"three"] {
            let receipt = propose(&mut aperture, number, FILE, basis, bytes)?;
            assert_eq!(
                receipt.decision,
                refused(FileObstructionReason::StaleBasis),
                "operation {number}"
            );
            // The basis is one the aperture knows: it names what was read.
            assert_eq!(receipt.prior_revision, first.settled_revision);
            number += 1;
        }
        assert_eq!(
            aperture
                .verify_materialization(site(FILE)?, basis, host_file(FILE, b"two")?)?
                .posture,
            MaterializationVerificationPosture::BasisNotCurrent
        );
    }

    let now = aperture.projection(site(FILE)?)?;
    assert_eq!(now.bytes, b"two");
    committed(&propose(&mut aperture, number, FILE, now.basis, b"three")?)?;
    Ok(())
}

/// Each declaration and each end moves the coordinate, so a reading cached
/// before one is not served after it. A basis for a site whose own binding
/// did not change stays valid.
#[test]
fn declaring_a_binding_and_ending_one_each_move_the_coordinate() -> TestResult {
    let mut aperture = aperture()?;
    let bound = binding(FILE, CAUSAL)?;
    let mut cache = FileReadingCache::default();
    let before = aperture.projection(site(WITNESS)?)?;
    cache.insert(before.clone());

    aperture.declare_binding(bound)?;
    let declared = aperture.projection(site(WITNESS)?)?;
    assert_eq!(cache.get(&declared.reading), None);
    cache.insert(declared);

    end(&mut aperture, bound)?;
    let ended = aperture.projection(site(WITNESS)?)?;
    assert_eq!(cache.get(&ended.reading), None);
    cache.insert(ended);

    aperture.declare_binding(bound)?;
    let again = aperture.projection(site(WITNESS)?)?;
    assert_eq!(cache.get(&again.reading), None);

    assert_eq!(again.bytes, before.bytes);
    committed(&propose(&mut aperture, 1, WITNESS, before.basis, b"two")?)?;
    Ok(())
}

/// A reading of the file itself, cached before its binding ended, is not
/// served after the binding is declared again.
#[test]
fn a_reading_cached_before_a_binding_ended_is_not_served_after_it_is_declared_again() -> TestResult
{
    let (mut aperture, read) = aperture_with_file()?;
    let mut cache = FileReadingCache::default();
    cache.insert(read.clone());

    end(&mut aperture, binding(FILE, CAUSAL)?)?;
    aperture.declare_binding(binding(FILE, CAUSAL)?)?;

    let again = aperture.projection(site(FILE)?)?;
    assert_eq!(again.bytes, read.bytes);
    assert_eq!(again.reading.causal_site, read.reading.causal_site);
    assert_eq!(cache.get(&again.reading), None);
    Ok(())
}

/// Declaring a binding that is held changes nothing: not the coordinate, and
/// not its version. A declaration the aperture refuses changes nothing
/// either.
#[test]
fn a_declaration_that_changes_nothing_moves_no_coordinate_and_no_version() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let held = aperture.binding_records().copied().collect::<Vec<_>>();

    let version = aperture.declare_binding(binding(FILE, CAUSAL)?)?;
    let refused = aperture.declare_binding(binding("/tmp/elsewhere.txt", CAUSAL)?);

    assert!(refused.is_err());
    assert_eq!(records(&aperture, CAUSAL)[0].version, version);
    assert_eq!(aperture.projection(site(FILE)?)?, read);
    assert_eq!(
        aperture.binding_records().copied().collect::<Vec<_>>(),
        held
    );
    Ok(())
}

/// A coordinate names which binding changed, and not only that one did. Two
/// apertures in one scope that declared, or ended, different bindings name
/// their readings apart.
#[test]
fn a_coordinate_names_the_binding_that_was_declared_or_ended() -> TestResult {
    let bindings = [
        binding(FILE, CAUSAL)?,
        binding(FILE, SPARE_CAUSAL)?,
        binding("/tmp/elsewhere.txt", CAUSAL)?,
    ];
    let mut declared = Vec::new();
    for bound in bindings {
        let mut aperture = aperture()?;
        aperture.declare_binding(bound)?;
        declared.push(coordinate(&mut aperture)?);
    }
    assert_ne!(declared[0], declared[1]);
    assert_ne!(declared[0], declared[2]);

    let mut ended = Vec::new();
    for bound in [bindings[0], bindings[1]] {
        let mut aperture = aperture()?;
        aperture.declare_binding(bindings[0])?;
        aperture.declare_binding(bindings[1])?;
        end(&mut aperture, bound)?;
        ended.push(coordinate(&mut aperture)?);
    }
    assert_ne!(ended[0], ended[1]);
    Ok(())
}

/// Ending a binding is no way to move one. The causal site is still refused
/// to every other host file site, and the save made before the end is still
/// there for the site it was bound to.
#[test]
fn a_causal_site_whose_binding_ended_is_refused_to_another_host_file_site() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    committed(&propose(&mut aperture, 1, FILE, read.basis, b"two")?)?;
    end(&mut aperture, binding(FILE, CAUSAL)?)?;
    let elsewhere = "/tmp/elsewhere.txt";

    assert_eq!(
        aperture.declare_binding(binding(elsewhere, CAUSAL)?),
        Err(FileApertureError::CausalSiteAlreadyBound {
            causal_site: CAUSAL,
            host_site: site(FILE)?
        })
    );
    assert_eq!(
        aperture.resolve(site(elsewhere)?),
        Err(FileBindingFailure::Missing)
    );

    aperture.declare_binding(binding(FILE, CAUSAL)?)?;
    assert_eq!(aperture.projection(site(FILE)?)?.bytes, b"two");
    Ok(())
}

/// Ending a binding the aperture does not hold is an error and changes
/// nothing. That covers one of the same host file site to another causal
/// site, one of another host file site, one of another scope, and one that
/// already ended.
#[test]
fn ending_a_binding_that_is_not_held_is_an_error_and_changes_nothing() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let held = aperture.binding_records().copied().collect::<Vec<_>>();
    let bound = binding(FILE, CAUSAL)?;
    let version = held[0].version;
    assert_eq!(held[0].binding, bound);
    for not_held in [
        binding(FILE, SPARE_CAUSAL)?,
        binding("/tmp/elsewhere.txt", CAUSAL)?,
        FileSiteBinding {
            scope: FileBindingScope::from_bytes([0x0E; 32]),
            ..bound
        },
    ] {
        assert_eq!(
            aperture.end_binding(not_held, version),
            Err(FileBindingNotHeld {
                binding: not_held,
                version
            })
        );
        assert_eq!(aperture.projection(site(FILE)?)?, read);
        assert_eq!(
            aperture.binding_records().copied().collect::<Vec<_>>(),
            held
        );
    }

    let ended = aperture.end_binding(bound, version)?;
    let at = coordinate(&mut aperture)?;
    assert_eq!(
        aperture.end_binding(bound, version),
        Err(FileBindingNotHeld {
            binding: bound,
            version
        })
    );
    assert_eq!(coordinate(&mut aperture)?, at);
    assert_eq!(records(&aperture, CAUSAL), [ended]);
    Ok(())
}

/// The caller names the version it ends. A request to end the first version
/// that arrives again after the binding was declared again ends nothing: the
/// second version is held, and a basis read through it stays valid. Its own
/// version, which its declaration answered with, ends it.
#[test]
fn a_late_repeat_of_an_end_does_not_end_the_binding_declared_again() -> TestResult {
    let mut aperture = aperture()?;
    let bound = binding(FILE, CAUSAL)?;
    let first = aperture.declare_binding(bound)?;
    aperture.observe(host_file(FILE, b"one")?)?;
    aperture.end_binding(bound, first)?;
    let second = aperture.declare_binding(bound)?;
    assert!(second > first);
    let read = aperture.projection(bound.host_site)?;
    let before = records(&aperture, CAUSAL);

    assert_eq!(
        aperture.end_binding(bound, first),
        Err(FileBindingNotHeld {
            binding: bound,
            version: first
        })
    );

    assert_eq!(records(&aperture, CAUSAL), before);
    assert_eq!(aperture.projection(bound.host_site)?, read);
    committed(&propose(&mut aperture, 1, FILE, read.basis, b"two")?)?;
    assert_eq!(aperture.end_binding(bound, second)?.version, second);
    assert_eq!(
        aperture.resolve(bound.host_site),
        Err(FileBindingFailure::Missing)
    );
    Ok(())
}

/// A host that stored the number of a version names that version with it.
#[test]
fn a_version_is_named_by_the_number_a_host_stored() -> TestResult {
    let (mut aperture, _) = aperture_with_file()?;
    let bound = binding(FILE, CAUSAL)?;
    let stored = aperture.declare_binding(bound)?.as_u64();

    let ended = aperture.end_binding(bound, FileBindingVersion::from_u64(stored))?;

    assert_eq!(ended.version.as_u64(), stored);
    Ok(())
}

/// The records come by causal site and for one causal site by version, each
/// once. Here one binding ended twice and is held again, and its host file
/// site holds a second candidate.
#[test]
fn the_records_list_each_binding_once_by_causal_site_and_version() -> TestResult {
    let mut aperture = aperture()?;
    let (bound, spare) = (binding(FILE, CAUSAL)?, binding(FILE, SPARE_CAUSAL)?);
    aperture.declare_binding(spare)?;
    let first = aperture.declare_binding(bound)?;
    let first = aperture.end_binding(bound, first)?;
    let second = aperture.declare_binding(bound)?;
    let second = aperture.end_binding(bound, second)?;
    aperture.declare_binding(bound)?;

    let listed = aperture.binding_records().copied().collect::<Vec<_>>();

    assert_eq!(
        listed
            .iter()
            .map(|record| (
                record.binding,
                record.version.as_u64(),
                record.ended_at.is_some()
            ))
            .collect::<Vec<_>>(),
        [
            (bound, 1, true),
            (bound, 2, true),
            (bound, 3, false),
            (binding(WITNESS, WITNESS_CAUSAL)?, 1, false),
            (spare, 1, false),
        ]
    );
    assert_eq!(listed[..2], [first, second]);
    Ok(())
}

/// A binding can end before anything was observed through it. Its record is
/// kept, the causal site still holds nothing once the binding is declared
/// again, and the first observation then imports.
#[test]
fn a_binding_that_ends_before_an_observation_leaves_its_causal_site_empty() -> TestResult {
    let mut aperture = aperture()?;
    let bound = binding(FILE, CAUSAL)?;
    aperture.declare_binding(bound)?;
    let ended = end(&mut aperture, bound)?;

    aperture.declare_binding(bound)?;

    assert_eq!(
        aperture.resolve(bound.host_site),
        Err(FileBindingFailure::Invalid)
    );
    let observed = aperture.observe(host_file(FILE, b"one")?)?;
    assert_eq!(observed.posture, HostObservationPosture::InitialImport);
    let both = records(&aperture, CAUSAL);
    assert_eq!(both.len(), 2);
    assert_eq!(both[0], ended);
    Ok(())
}

/// Ending one of two candidates ends the ambiguity: the site resolves to the
/// other. The other's binding was held all along, so a basis read through it
/// before the site was ambiguous is still valid.
#[test]
fn ending_one_of_two_candidate_bindings_leaves_the_other() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let spare = binding(FILE, SPARE_CAUSAL)?;
    aperture.declare_binding(spare)?;
    assert_eq!(
        aperture.resolve(site(FILE)?),
        Err(FileBindingFailure::Ambiguous)
    );

    end(&mut aperture, spare)?;

    assert_eq!(aperture.resolve(site(FILE)?), Ok(CAUSAL));
    committed(&propose(&mut aperture, 1, FILE, read.basis, b"two")?)?;

    // Ending the first candidate leaves the second, which holds nothing.
    aperture.declare_binding(spare)?;
    end(&mut aperture, binding(FILE, CAUSAL)?)?;
    assert_eq!(
        aperture.resolve(site(FILE)?),
        Err(FileBindingFailure::Invalid)
    );
    Ok(())
}

/// A host file site whose binding ended can be declared to another causal
/// site. That site starts empty, a basis for the first is unknown there, and
/// the first keeps its content.
#[test]
fn a_host_file_site_can_be_bound_to_another_causal_site_after_the_end() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    end(&mut aperture, binding(FILE, CAUSAL)?)?;

    aperture.declare_binding(binding(FILE, SPARE_CAUSAL)?)?;

    let observed = aperture.observe(host_file(FILE, b"one")?)?;
    assert_eq!(observed.posture, HostObservationPosture::InitialImport);
    assert_eq!(observed.projection.reading.causal_site, SPARE_CAUSAL);
    assert_eq!(
        propose(&mut aperture, 1, FILE, read.basis, b"two")?.decision,
        refused(FileObstructionReason::UnknownBasis)
    );
    committed(&propose(
        &mut aperture,
        2,
        FILE,
        observed.projection.basis,
        b"two",
    )?)?;

    end(&mut aperture, binding(FILE, SPARE_CAUSAL)?)?;
    aperture.declare_binding(binding(FILE, CAUSAL)?)?;
    assert_eq!(aperture.projection(site(FILE)?)?.bytes, b"one");
    Ok(())
}

/// An operation keeps the receipt it first got. A retry of a commit, of an
/// unchanged save and of an obstruction, each decided before the binding
/// ended, is answered with that receipt while nothing is bound and after the
/// binding is declared again, and nothing is written. So is a retry of a
/// proposal that was refused because the binding had ended.
#[test]
fn a_retry_of_an_operation_decided_before_the_end_gets_its_first_receipt() -> TestResult {
    let (mut aperture, read) = aperture_with_file()?;
    let first = propose(&mut aperture, 1, FILE, read.basis, b"two")?;
    let saved = committed(&first)?.basis;
    let unchanged = propose(&mut aperture, 2, FILE, saved, b"two")?;
    assert!(matches!(
        unchanged.decision,
        FileContentDecision::Unchanged { .. }
    ));
    let stale = propose(&mut aperture, 3, FILE, read.basis, b"three")?;
    assert_eq!(stale.decision, refused(FileObstructionReason::StaleBasis));
    assert!(matches!(stale.prior_revision, FileEvidence::Available(_)));

    end(&mut aperture, binding(FILE, CAUSAL)?)?;
    let unresolved = propose(&mut aperture, 4, FILE, saved, b"three")?;
    assert_eq!(
        unresolved.decision,
        refused(FileObstructionReason::UnresolvedSite)
    );

    for declared_again in [false, true] {
        if declared_again {
            aperture.declare_binding(binding(FILE, CAUSAL)?)?;
        }
        let at = coordinate(&mut aperture)?;
        for (number, basis, bytes, receipt) in [
            (1, read.basis, b"two".as_slice(), &first),
            (2, saved, b"two", &unchanged),
            (3, read.basis, b"three", &stale),
            (4, saved, b"three", &unresolved),
        ] {
            assert_eq!(
                &propose(&mut aperture, number, FILE, basis, bytes)?,
                receipt,
                "operation {number}, declared again: {declared_again}"
            );
        }
        assert_eq!(coordinate(&mut aperture)?, at);
    }
    assert_eq!(aperture.projection(site(FILE)?)?.bytes, b"two");
    Ok(())
}
