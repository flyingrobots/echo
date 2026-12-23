// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The aperture on a runtime: what it creates, what it opens again, and how
//! it decides. The contract's shared cases do not run here yet, because they
//! need sessions.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingScope,
    FileCapabilityRef, FileContentDecision, FileContentIntentReceipt, FileContentProposal,
    FileEvidence, FileObstructionReason, FileOperationId, FileProposalError, FileSessionId,
    FileSiteId, FileSiteIdentityPosture,
};
use echo_file_aperture_runtime::{
    FileGenesis, FileGenesisError, GenesisFile, OpenError, RuntimeFileAperture, GENESIS_FILE,
    LOG_DIRECTORY, MAX_CONTENT_BYTES, UNFINISHED_GENESIS_FILE,
};

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const FILE: FileSiteId = FileSiteId::from_bytes([0xF1; 32]);
const OTHER: FileSiteId = FileSiteId::from_bytes([0xF2; 32]);
const ABSENT: FileSiteId = FileSiteId::from_bytes([0xF3; 32]);
const GRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xCA; 32]);

fn file(host_site: FileSiteId, causal: u8, bytes: &[u8]) -> GenesisFile {
    GenesisFile {
        host_site,
        posture: FileSiteIdentityPosture::PlatformStable,
        causal_site: CausalSiteId::from_bytes([causal; 32]),
        bytes: bytes.to_vec(),
    }
}

fn genesis_with(first: &[u8]) -> FileGenesis {
    FileGenesis::new(
        SCOPE,
        vec![file(FILE, 0xA1, first), file(OTHER, 0xA2, b"other")],
    )
    .unwrap()
}

fn genesis() -> FileGenesis {
    genesis_with(b"one")
}

/// A new empty directory. Nothing removes it; `cargo clean` does.
fn empty_directory(label: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    (0..1_000_000)
        .map(|ordinal| root.join(format!("{label}-{}-{ordinal}", std::process::id())))
        .find(|path| match fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => panic!("{error}"),
        })
        .unwrap()
}

fn operation(number: u64) -> FileOperationId {
    let session = FileSessionId::from_parts(FileApertureIncarnation::from_bytes([0x1A; 16]), 0);
    FileOperationId::new(session, NonZeroU64::new(number).unwrap())
}

fn proposal(
    number: u64,
    site: FileSiteId,
    basis: FileBasisToken,
    bytes: &[u8],
) -> FileContentProposal {
    FileContentProposal::new(operation(number), GRANTED, site, basis, bytes).unwrap()
}

fn bytes(aperture: &mut RuntimeFileAperture, site: FileSiteId) -> Vec<u8> {
    aperture.projection(site).unwrap().bytes
}

/// Saves `bytes` on a read made now.
fn save(
    aperture: &mut RuntimeFileAperture,
    number: u64,
    site: FileSiteId,
    bytes: &[u8],
) -> FileContentIntentReceipt {
    let basis = aperture.projection(site).unwrap().basis;
    let receipt = aperture
        .propose_content(&proposal(number, site, basis, bytes))
        .unwrap();
    assert!(
        matches!(receipt.decision, FileContentDecision::Committed { .. }),
        "{receipt:?}"
    );
    receipt
}

/// The names in `directory`, in order.
fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_restart_keeps_the_saved_bytes_and_the_aperture_keeps_saving() {
    let directory = empty_directory("restart");
    let mut first = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    let saved = save(&mut first, 1, FILE, b"two");
    let before = first.projection(FILE).unwrap();
    drop(first);

    let mut second = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(second.genesis(), genesis().id());
    assert_eq!(second.projection(FILE).unwrap(), before);
    assert_eq!(bytes(&mut second, OTHER), b"other");
    let again = proposal(1, FILE, saved.previous_basis, b"two");
    assert_eq!(second.propose_content(&again).unwrap(), saved, "a retry");
    save(&mut second, 2, FILE, b"three");
    drop(second);

    let mut third = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut third, FILE), b"three");
}

#[test]
fn a_token_from_before_a_restart_is_unknown_until_the_site_is_read_again() {
    let directory = empty_directory("token");
    let mut first = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    let basis = first.projection(FILE).unwrap().basis;
    drop(first);

    let mut second = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    let early = second
        .propose_content(&proposal(1, FILE, basis, b"two"))
        .unwrap();
    assert_eq!(
        early.decision.obstruction(),
        Some(FileObstructionReason::UnknownBasis)
    );
    assert_eq!(second.projection(FILE).unwrap().basis, basis);
    let late = second
        .propose_content(&proposal(2, FILE, basis, b"two"))
        .unwrap();
    assert!(matches!(
        late.decision,
        FileContentDecision::Committed { .. }
    ));
}

#[test]
fn a_second_live_aperture_on_one_log_is_refused() {
    let directory = empty_directory("second");
    let mut first = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    let refused = RuntimeFileAperture::open(&directory, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::InUse), "{refused:?}");
    assert!(refused.to_string().contains("WriterEpochLeaseUnavailable"));

    save(&mut first, 1, FILE, b"two");
    drop(first);
    let mut second = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut second, FILE), b"two");
}

/// Each directory gets the other's genesis record. It is whole and valid, so
/// only what the log holds can tell.
#[test]
fn a_log_is_refused_beside_the_genesis_of_another() {
    for saves in [0, 1] {
        let ours = empty_directory("ours");
        let mut aperture = RuntimeFileAperture::create(&ours, &genesis(), GRANTED).unwrap();
        for number in 1..=saves {
            save(&mut aperture, number, FILE, b"two");
        }
        drop(aperture);
        let theirs = empty_directory("theirs");
        drop(RuntimeFileAperture::create(&theirs, &genesis_with(b"uno"), GRANTED).unwrap());

        let own = fs::read(ours.join(GENESIS_FILE)).unwrap();
        fs::copy(theirs.join(GENESIS_FILE), ours.join(GENESIS_FILE)).unwrap();
        let refused = RuntimeFileAperture::open(&ours, GRANTED).unwrap_err();
        assert!(
            matches!(
                refused,
                OpenError::LogOfAnotherGenesis | OpenError::Runtime { .. }
            ),
            "{refused:?}"
        );

        fs::write(ours.join(GENESIS_FILE), own).unwrap();
        let mut aperture = RuntimeFileAperture::open(&ours, GRANTED).unwrap();
        let want: &[u8] = if saves == 0 { b"one" } else { b"two" };
        assert_eq!(bytes(&mut aperture, FILE), want, "the refusal changed it");
    }
}

#[test]
fn a_damaged_genesis_record_is_refused() {
    let directory = empty_directory("damaged");
    drop(RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap());
    let path = directory.join(GENESIS_FILE);
    let whole = fs::read(&path).unwrap();
    for at in 0..whole.len() {
        let mut damaged = whole.clone();
        damaged[at] ^= 1;
        let cut = whole[..at].to_vec();
        for stored in [damaged, cut] {
            fs::write(&path, stored).unwrap();
            let refused = RuntimeFileAperture::open(&directory, GRANTED).unwrap_err();
            assert!(
                matches!(refused, OpenError::Genesis(FileGenesisError::Unreadable)),
                "byte {at}: {refused:?}"
            );
        }
    }
    fs::write(&path, whole).unwrap();
    RuntimeFileAperture::open(&directory, GRANTED).unwrap();
}

#[test]
fn opening_creates_nothing() {
    let empty = empty_directory("empty");
    let refused = RuntimeFileAperture::open(&empty, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotCreated), "{refused:?}");
    assert_eq!(names(&empty), Vec::<String>::new());

    let missing = empty.join("missing");
    let refused = RuntimeFileAperture::open(&missing, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotCreated), "{refused:?}");
    assert!(!missing.exists());

    // The record is there and the log is not.
    let whole = empty_directory("whole");
    drop(RuntimeFileAperture::create(&whole, &genesis(), GRANTED).unwrap());
    fs::copy(whole.join(GENESIS_FILE), empty.join(GENESIS_FILE)).unwrap();
    let refused = RuntimeFileAperture::open(&empty, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::LogMissing), "{refused:?}");
    assert_eq!(names(&empty), [GENESIS_FILE]);

    // The log's directory is there and holds nothing.
    fs::create_dir(empty.join(LOG_DIRECTORY)).unwrap();
    let refused = RuntimeFileAperture::open(&empty, GRANTED).unwrap_err();
    assert!(
        matches!(refused, OpenError::LogOfAnotherGenesis),
        "{refused:?}"
    );
}

#[test]
fn creating_needs_an_empty_directory_and_changes_no_other() {
    let directory = empty_directory("twice");
    let mut first = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    save(&mut first, 1, FILE, b"two");
    drop(first);
    let refused = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
    let mut again = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut again, FILE), b"two");

    let foreign = empty_directory("foreign");
    fs::write(foreign.join("notes"), b"mine").unwrap();
    let refused = RuntimeFileAperture::create(&foreign, &genesis(), GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
    assert_eq!(names(&foreign), ["notes"]);
}

/// A creation that stopped at its last step. The record still has its
/// unfinished name.
#[test]
fn an_unfinished_creation_is_neither_opened_nor_continued() {
    let directory = empty_directory("unfinished");
    drop(RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap());
    fs::rename(
        directory.join(GENESIS_FILE),
        directory.join(UNFINISHED_GENESIS_FILE),
    )
    .unwrap();
    let refused = RuntimeFileAperture::open(&directory, GRANTED).unwrap_err();
    assert!(
        matches!(refused, OpenError::CreationUnfinished),
        "{refused:?}"
    );
    let refused = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
}

#[test]
fn a_site_holds_up_to_the_limit_and_nothing_is_submitted_above_it() {
    let directory = empty_directory("large");
    let mut aperture = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    let largest = vec![0x2A; MAX_CONTENT_BYTES];
    save(&mut aperture, 1, FILE, &vec![0x2A; 300 * 1024]);
    save(&mut aperture, 2, FILE, &largest);

    let before = aperture.projection(FILE).unwrap();
    let above = proposal(3, FILE, before.basis, &vec![0; MAX_CONTENT_BYTES + 1]);
    assert_eq!(
        aperture.propose_content(&above),
        Err(FileProposalError::MalformedRequest(
            FileApertureError::ContentTooLarge {
                len: MAX_CONTENT_BYTES as u64 + 1,
                limit: MAX_CONTENT_BYTES as u64,
            }
        ))
    );
    assert_eq!(aperture.projection(FILE).unwrap(), before);
    drop(aperture);

    let mut aperture = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut aperture, FILE), largest);
    // Nothing holds the ID, so it is free for a proposal that fits.
    save(&mut aperture, 3, FILE, b"small");
}

#[test]
fn a_genesis_names_each_site_once_and_nothing_too_large() {
    let twice = vec![file(FILE, 0xA1, b"one"), file(FILE, 0xA2, b"two")];
    assert_eq!(
        FileGenesis::new(SCOPE, twice),
        Err(FileGenesisError::HostSiteTwice(FILE))
    );
    let shared = vec![file(FILE, 0xA1, b"one"), file(OTHER, 0xA1, b"two")];
    assert_eq!(
        FileGenesis::new(SCOPE, shared),
        Err(FileGenesisError::CausalSiteTwice(CausalSiteId::from_bytes(
            [0xA1; 32]
        )))
    );
    let large = vec![file(FILE, 0xA1, &vec![0; MAX_CONTENT_BYTES + 1])];
    assert_eq!(
        FileGenesis::new(SCOPE, large),
        Err(FileGenesisError::ContentTooLarge {
            host_site: FILE,
            len: MAX_CONTENT_BYTES + 1
        })
    );
    let turned = vec![file(OTHER, 0xA2, b"other"), file(FILE, 0xA1, b"one")];
    assert_eq!(FileGenesis::new(SCOPE, turned).unwrap(), genesis());
    assert_ne!(genesis_with(b"uno").id(), genesis().id());
}

#[test]
fn each_refusal_has_its_reason_and_changes_no_content() {
    let mut aperture = RuntimeFileAperture::ephemeral(&genesis(), GRANTED).unwrap();
    let first = aperture.projection(FILE).unwrap().basis;
    let elsewhere = aperture.projection(OTHER).unwrap().basis;
    save(&mut aperture, 1, FILE, b"two");
    let now = aperture.projection(FILE).unwrap().basis;
    let denied = FileContentProposal::new(
        operation(6),
        FileCapabilityRef::from_bytes([0xBA; 32]),
        FILE,
        now,
        b"three",
    )
    .unwrap();

    for (proposal, reason) in [
        (
            proposal(2, FILE, first, b"three"),
            FileObstructionReason::StaleBasis,
        ),
        // The first save wrote these very bytes.
        (
            proposal(3, FILE, first, b"two"),
            FileObstructionReason::StaleBasis,
        ),
        (
            proposal(4, FILE, elsewhere, b"three"),
            FileObstructionReason::UnknownBasis,
        ),
        (
            proposal(5, ABSENT, now, b"three"),
            FileObstructionReason::UnresolvedSite,
        ),
        (denied, FileObstructionReason::PolicyDenied),
    ] {
        let receipt = aperture.propose_content(&proposal).unwrap();
        assert_eq!(receipt.decision.obstruction(), Some(reason));
        assert_eq!(receipt.settled_revision.available(), None);
        assert_eq!(bytes(&mut aperture, FILE), b"two");
    }
}

#[test]
fn a_save_of_the_current_bytes_is_unchanged_and_leaves_the_basis_valid() {
    let mut aperture = RuntimeFileAperture::ephemeral(&genesis(), GRANTED).unwrap();
    let read = aperture.projection(FILE).unwrap();
    let same = aperture
        .propose_content(&proposal(1, FILE, read.basis, b"one"))
        .unwrap();
    assert_eq!(
        same.decision,
        FileContentDecision::Unchanged {
            projection: read.clone()
        }
    );
    let next = aperture
        .propose_content(&proposal(2, FILE, read.basis, b"two"))
        .unwrap();
    assert!(matches!(
        next.decision,
        FileContentDecision::Committed { .. }
    ));
}

/// The receipt carries the basis of the state its commit left, so the next
/// save needs no read. A retry gets that receipt also when somebody saved
/// since.
#[test]
fn a_receipt_is_of_its_own_commit_also_on_a_retry() {
    let mut aperture = RuntimeFileAperture::ephemeral(&genesis(), GRANTED).unwrap();
    let basis = aperture.projection(FILE).unwrap().basis;
    let first = proposal(1, FILE, basis, b"two");
    let receipt = aperture.propose_content(&first).unwrap();
    let next = *receipt.updated_basis().available().unwrap();
    let second = aperture
        .propose_content(&proposal(2, FILE, next, b"three"))
        .unwrap();
    assert_ne!(second.runtime.commit, receipt.runtime.commit);

    assert_eq!(aperture.propose_content(&first).unwrap(), receipt);
    assert_eq!(bytes(&mut aperture, FILE), b"three");
    for revision in [&receipt.settled_revision, &second.settled_revision] {
        assert!(matches!(revision, FileEvidence::Available(_)));
    }
    assert_ne!(receipt.settled_revision, second.settled_revision);
}

#[test]
fn an_operation_id_with_other_input_is_malformed_also_after_a_restart() {
    let directory = empty_directory("reuse");
    let mut aperture = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    save(&mut aperture, 1, FILE, b"two");
    let reused = Err(FileProposalError::MalformedRequest(
        FileApertureError::OperationIdReused {
            operation_id: operation(1),
        },
    ));
    let basis = aperture.projection(FILE).unwrap().basis;
    let other = proposal(1, FILE, basis, b"three");
    assert_eq!(aperture.propose_content(&other), reused);
    drop(aperture);

    let mut aperture = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.propose_content(&other), reused);
    assert_eq!(bytes(&mut aperture, FILE), b"two");
}
