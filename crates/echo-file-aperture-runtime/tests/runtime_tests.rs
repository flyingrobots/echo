// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The aperture on a runtime: what it creates, what it opens again, and how
//! it decides. The contract's shared cases run in `conformance_tests.rs`, and
//! what a restart does to a session is in `session_tests.rs`.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr
)]

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingScope,
    FileCapabilityRef, FileContentDecision, FileContentIntentReceipt, FileContentProjection,
    FileContentProposal, FileContractVersion, FileEvidence, FileObstructionReason, FileOperationId,
    FileProposalError, FileSessionAuthority, FileSessionId, FileSessionLimits, FileSiteId,
    FileSiteIdentityPosture,
};
use echo_file_aperture_runtime::{
    FileGenesis, FileGenesisError, GenesisFile, OpenError, RuntimeFileAperture, GENESIS_FILE,
    LOG_DIRECTORY, MAX_CONTENT_BYTES, UNFINISHED_GENESIS_FILE,
};
use warp_core::causal_wal::{read_filesystem_store_identity, WalStoreIdentity};
use warp_core::StorageObservation;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const FILE: FileSiteId = FileSiteId::from_bytes([0xF1; 32]);
const OTHER: FileSiteId = FileSiteId::from_bytes([0xF2; 32]);
const ABSENT: FileSiteId = FileSiteId::from_bytes([0xF3; 32]);
const GRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xCA; 32]);
/// Capabilities the host did not grant.
const UNGRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBA; 32]);
const ANOTHER: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBB; 32]);
/// The name the host gave the store.
const STORE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);
/// A token nobody issued.
const MADE_UP: FileBasisToken = FileBasisToken::from_bytes([0xEE; 32]);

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
    let authority = FileSessionAuthority::for_capability(GRANTED);
    numbered(FileSessionId::from_parts(authority, STORE, 0), number)
}

fn numbered(session: FileSessionId, number: u64) -> FileOperationId {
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

/// The aperture of `genesis` in `directory`, with the session of
/// [`operation`] open.
fn create(
    directory: &Path,
    genesis: &FileGenesis,
    granted: FileCapabilityRef,
) -> Result<RuntimeFileAperture, OpenError> {
    let limits = FileSessionLimits::DEFAULT;
    RuntimeFileAperture::create(directory, genesis, STORE, granted, limits).map(with_a_session)
}

fn open(directory: &Path, granted: FileCapabilityRef) -> Result<RuntimeFileAperture, OpenError> {
    RuntimeFileAperture::open(directory, granted, FileSessionLimits::DEFAULT)
}

fn ephemeral(
    genesis: &FileGenesis,
    granted: FileCapabilityRef,
) -> Result<RuntimeFileAperture, OpenError> {
    let limits = FileSessionLimits::DEFAULT;
    RuntimeFileAperture::ephemeral(genesis, STORE, granted, limits).map(with_a_session)
}

fn with_a_session(mut aperture: RuntimeFileAperture) -> RuntimeFileAperture {
    assert_eq!(session(&mut aperture), operation(1).session());
    aperture
}

/// A session that is open and confirmed.
fn session(aperture: &mut RuntimeFileAperture) -> FileSessionId {
    let session = aperture.open_session().unwrap();
    aperture.confirm_session(session).unwrap();
    session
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
    let mut first = create(&directory, &genesis(), GRANTED).unwrap();
    let saved = save(&mut first, 1, FILE, b"two");
    let before = first.projection(FILE).unwrap();
    drop(first);

    let mut second = open(&directory, GRANTED).unwrap();
    assert_eq!(second.genesis(), genesis().id());
    assert_eq!(second.projection(FILE).unwrap(), before);
    assert_eq!(bytes(&mut second, OTHER), b"other");
    let again = proposal(1, FILE, saved.previous_basis, b"two");
    assert_eq!(second.propose_content(&again).unwrap(), saved, "a retry");
    save(&mut second, 2, FILE, b"three");
    drop(second);

    let mut third = open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut third, FILE), b"three");
}

#[test]
fn a_token_from_before_a_restart_is_unknown_until_the_site_is_read_again() {
    let directory = empty_directory("token");
    let mut first = create(&directory, &genesis(), GRANTED).unwrap();
    let basis = first.projection(FILE).unwrap().basis;
    drop(first);

    let mut second = open(&directory, GRANTED).unwrap();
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
    let mut first = create(&directory, &genesis(), GRANTED).unwrap();
    let refused = open(&directory, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::InUse), "{refused:?}");
    assert!(refused.to_string().contains("WriterEpochLeaseUnavailable"));

    save(&mut first, 1, FILE, b"two");
    drop(first);
    let mut second = open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut second, FILE), b"two");
}

/// Each directory gets the other's genesis record. It is whole and valid, so
/// only what the log holds can tell.
#[test]
fn a_log_is_refused_beside_the_genesis_of_another() {
    for saves in [0, 1] {
        let ours = empty_directory("ours");
        let mut aperture = create(&ours, &genesis(), GRANTED).unwrap();
        for number in 1..=saves {
            save(&mut aperture, number, FILE, b"two");
        }
        drop(aperture);
        let theirs = empty_directory("theirs");
        drop(create(&theirs, &genesis_with(b"uno"), GRANTED).unwrap());

        let own = fs::read(ours.join(GENESIS_FILE)).unwrap();
        fs::copy(theirs.join(GENESIS_FILE), ours.join(GENESIS_FILE)).unwrap();
        let refused = open(&ours, GRANTED).unwrap_err();
        assert!(matches!(refused, OpenError::LogMismatch), "{refused:?}");

        fs::write(ours.join(GENESIS_FILE), own).unwrap();
        let mut aperture = open(&ours, GRANTED).unwrap();
        let want: &[u8] = if saves == 0 { b"one" } else { b"two" };
        assert_eq!(bytes(&mut aperture, FILE), want, "the refusal changed it");
    }
}

/// The name of the log in `directory`.
fn log_identity(directory: &Path) -> StorageObservation<WalStoreIdentity> {
    read_filesystem_store_identity(directory.join(LOG_DIRECTORY))
}

/// Two stores with the same genesis hold the same history, so only the name of
/// the log can tell that it is not the one of this store.
#[test]
fn the_log_of_another_store_with_the_same_genesis_is_refused() {
    let limits = FileSessionLimits::DEFAULT;
    let other = FileApertureIncarnation::from_bytes([0x77; 16]);
    let ours = empty_directory("same-genesis-ours");
    drop(create(&ours, &genesis(), GRANTED).unwrap());
    let theirs = empty_directory("same-genesis-theirs");
    drop(RuntimeFileAperture::create(&theirs, &genesis(), other, GRANTED, limits).unwrap());
    for (directory, store) in [(&ours, STORE), (&theirs, other)] {
        let name = WalStoreIdentity::from_bytes(*store.as_bytes());
        assert_eq!(log_identity(directory), StorageObservation::Present(name));
    }

    let own = fs::read(ours.join(GENESIS_FILE)).unwrap();
    fs::copy(theirs.join(GENESIS_FILE), ours.join(GENESIS_FILE)).unwrap();
    let before = contents(&ours);
    let refused = open(&ours, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::LogMismatch), "{refused:?}");
    assert_eq!(contents(&ours), before);

    fs::write(ours.join(GENESIS_FILE), own).unwrap();
    assert_eq!(bytes(&mut open(&ours, GRANTED).unwrap(), FILE), b"one");
}

/// A log from before logs had names gets the one of its store. An aperture of
/// another genesis is refused, and does not leave its name there. Without a
/// save the runtime opens the log, and only the check of the genesis refuses.
#[test]
fn a_log_without_a_name_gets_that_of_its_own_store_only() {
    let other = FileApertureIncarnation::from_bytes([0x77; 16]);
    let limits = FileSessionLimits::DEFAULT;
    let theirs = empty_directory("no-name-theirs");
    let genesis_of_theirs = genesis_with(b"uno");
    drop(RuntimeFileAperture::create(&theirs, &genesis_of_theirs, other, GRANTED, limits).unwrap());
    for saves in [0, 1] {
        let ours = empty_directory("no-name");
        let mut aperture = create(&ours, &genesis(), GRANTED).unwrap();
        for number in 1..=saves {
            save(&mut aperture, number, FILE, b"two");
        }
        drop(aperture);
        fs::remove_file(ours.join(LOG_DIRECTORY).join("store-identity.ecwal")).unwrap();

        let own = fs::read(ours.join(GENESIS_FILE)).unwrap();
        fs::copy(theirs.join(GENESIS_FILE), ours.join(GENESIS_FILE)).unwrap();
        let refused = open(&ours, GRANTED).unwrap_err();
        assert!(matches!(refused, OpenError::LogMismatch), "{refused:?}");
        assert_eq!(log_identity(&ours), StorageObservation::Absent);

        fs::write(ours.join(GENESIS_FILE), own).unwrap();
        let want: &[u8] = if saves == 0 { b"one" } else { b"two" };
        for _ in 0..2 {
            assert_eq!(bytes(&mut open(&ours, GRANTED).unwrap(), FILE), want);
            let name = WalStoreIdentity::from_bytes(*STORE.as_bytes());
            assert_eq!(log_identity(&ours), StorageObservation::Present(name));
        }
    }
}

#[test]
fn a_damaged_genesis_record_is_refused() {
    let directory = empty_directory("damaged");
    drop(create(&directory, &genesis(), GRANTED).unwrap());
    let path = directory.join(GENESIS_FILE);
    let whole = fs::read(&path).unwrap();
    for at in 0..whole.len() {
        let mut damaged = whole.clone();
        damaged[at] ^= 1;
        let cut = whole[..at].to_vec();
        for stored in [damaged, cut] {
            fs::write(&path, stored).unwrap();
            let refused = open(&directory, GRANTED).unwrap_err();
            assert!(
                matches!(refused, OpenError::Genesis(FileGenesisError::Unreadable)),
                "byte {at}: {refused:?}"
            );
        }
    }
    fs::write(&path, whole).unwrap();
    open(&directory, GRANTED).unwrap();
}

#[test]
fn opening_creates_nothing() {
    let empty = empty_directory("empty");
    let refused = open(&empty, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotCreated), "{refused:?}");
    assert_eq!(names(&empty), Vec::<String>::new());

    let missing = empty.join("missing");
    let refused = open(&missing, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotCreated), "{refused:?}");
    assert!(!missing.exists());

    // The record is there and the log is not.
    let whole = empty_directory("whole");
    drop(create(&whole, &genesis(), GRANTED).unwrap());
    fs::copy(whole.join(GENESIS_FILE), empty.join(GENESIS_FILE)).unwrap();
    let refused = open(&empty, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::LogMissing), "{refused:?}");
    assert_eq!(names(&empty), [GENESIS_FILE]);

    // The log's directory is there and holds nothing.
    fs::create_dir(empty.join(LOG_DIRECTORY)).unwrap();
    let refused = open(&empty, GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::LogMismatch), "{refused:?}");
}

#[test]
fn creating_needs_an_empty_directory_and_changes_no_other() {
    let directory = empty_directory("twice");
    let mut first = create(&directory, &genesis(), GRANTED).unwrap();
    save(&mut first, 1, FILE, b"two");
    drop(first);
    let refused = create(&directory, &genesis(), GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
    let mut again = open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut again, FILE), b"two");

    let foreign = empty_directory("foreign");
    fs::write(foreign.join("notes"), b"mine").unwrap();
    let refused = create(&foreign, &genesis(), GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
    assert_eq!(names(&foreign), ["notes"]);
}

/// A creation that stopped at its last step. The record still has its
/// unfinished name.
#[test]
fn an_unfinished_creation_is_neither_opened_nor_continued() {
    let directory = empty_directory("unfinished");
    drop(create(&directory, &genesis(), GRANTED).unwrap());
    fs::rename(
        directory.join(GENESIS_FILE),
        directory.join(UNFINISHED_GENESIS_FILE),
    )
    .unwrap();
    let refused = open(&directory, GRANTED).unwrap_err();
    assert!(
        matches!(refused, OpenError::CreationUnfinished),
        "{refused:?}"
    );
    let refused = create(&directory, &genesis(), GRANTED).unwrap_err();
    assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
}

/// A creation that stopped before its first sync. A power loss can leave
/// either name without the other.
#[test]
fn a_directory_with_a_part_of_a_creation_is_an_unfinished_one() {
    for name in [LOG_DIRECTORY, UNFINISHED_GENESIS_FILE] {
        let directory = empty_directory("claimed");
        if name == LOG_DIRECTORY {
            fs::create_dir(directory.join(name)).unwrap();
        } else {
            fs::write(directory.join(name), b"").unwrap();
        }
        let refused = open(&directory, GRANTED).unwrap_err();
        assert!(
            matches!(refused, OpenError::CreationUnfinished),
            "{refused:?}"
        );
        let refused = create(&directory, &genesis(), GRANTED).unwrap_err();
        assert!(matches!(refused, OpenError::NotEmpty), "{refused:?}");
        assert_eq!(names(&directory), [name]);
    }
}

/// The record's name can be there and not be durable. A directory that can
/// be searched and not read has a record that is readable and a sync that
/// fails, so this shows that opening does not go on without the sync.
#[cfg(unix)]
#[test]
fn opening_fails_when_it_cannot_sync_the_directory() {
    use std::os::unix::fs::PermissionsExt;

    let directory = empty_directory("unsynced");
    drop(create(&directory, &genesis(), GRANTED).unwrap());
    let set = |mode| fs::set_permissions(&directory, fs::Permissions::from_mode(mode)).unwrap();
    set(0o300);
    let can_read_anyway = fs::read_dir(&directory).is_ok();
    let opened = open(&directory, GRANTED).map(drop);
    set(0o700);
    // The superuser reads every directory, so there the sync succeeds.
    if can_read_anyway {
        assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
        eprintln!("skipped: this user reads every directory");
    } else {
        assert!(matches!(opened, Err(OpenError::Io(_))), "{opened:?}");
    }
    open(&directory, GRANTED).unwrap();
}

/// Every file below `directory`.
fn files_below(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_below(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn the_log_holds_the_saved_bytes_and_not_the_capability() {
    let directory = empty_directory("capability");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    save(&mut aperture, 1, FILE, b"bytes to look for");
    drop(aperture);
    let holds = |wanted: &[u8]| {
        files_below(&directory).iter().any(|path| {
            fs::read(path)
                .unwrap()
                .windows(wanted.len())
                .any(|window| window == wanted)
        })
    };
    assert!(holds(b"bytes to look for"), "the search finds nothing");
    assert!(!holds(GRANTED.as_bytes()));
}

#[test]
fn another_contract_version_is_malformed_and_uses_no_operation_id() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let basis = aperture.projection(FILE).unwrap().basis;
    let mut other = proposal(1, FILE, basis, b"two");
    other.contract_version = FileContractVersion::from_u32(2);
    assert_eq!(
        aperture.propose_content(&other),
        Err(FileProposalError::MalformedRequest(
            FileApertureError::UnsupportedContractVersion {
                version: FileContractVersion::from_u32(2)
            }
        ))
    );
    assert_eq!(bytes(&mut aperture, FILE), b"one");
    save(&mut aperture, 1, FILE, b"two");
}

#[test]
fn a_binding_keeps_how_strong_its_identity_is() {
    let mut bound = file(FILE, 0xA1, b"one");
    bound.posture = FileSiteIdentityPosture::PathBound;
    let genesis = FileGenesis::new(SCOPE, vec![bound, file(OTHER, 0xA2, b"other")]).unwrap();
    let directory = empty_directory("posture");
    drop(create(&directory, &genesis, GRANTED).unwrap());
    let mut aperture = open(&directory, GRANTED).unwrap();
    let posture = |projection: FileContentProjection| projection.site_identity_posture;
    assert_eq!(
        posture(aperture.projection(FILE).unwrap()),
        FileSiteIdentityPosture::PathBound
    );
    assert_eq!(
        posture(aperture.projection(OTHER).unwrap()),
        FileSiteIdentityPosture::PlatformStable
    );
}

/// The runtime cannot write its log. It may have written a part before it
/// found out, so the answer is never that nothing happened.
#[cfg(unix)]
#[test]
fn a_save_the_log_cannot_take_has_no_known_settlement() {
    use std::os::unix::fs::PermissionsExt;

    let directory = empty_directory("full");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let basis = aperture.projection(FILE).unwrap().basis;
    let log = files_below(&directory.join(LOG_DIRECTORY));
    let set = |mode| {
        for path in &log {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o400);
    let writes_anyway = fs::OpenOptions::new().append(true).open(&log[0]).is_ok();
    let answer = aperture.propose_content(&proposal(1, FILE, basis, b"two"));
    set(0o600);
    if writes_anyway {
        assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
        eprintln!("skipped: this user writes to a read-only file");
    } else {
        assert!(
            matches!(
                answer,
                Err(FileProposalError::IndeterminateSettlement { .. })
            ),
            "{answer:?}"
        );
    }
}

#[test]
fn a_site_holds_up_to_the_limit_and_nothing_is_submitted_above_it() {
    let directory = empty_directory("large");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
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

    let mut aperture = open(&directory, GRANTED).unwrap();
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
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let first = aperture.projection(FILE).unwrap().basis;
    let elsewhere = aperture.projection(OTHER).unwrap().basis;
    save(&mut aperture, 1, FILE, b"two");
    let now = aperture.projection(FILE).unwrap().basis;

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
    ] {
        let receipt = aperture.propose_content(&proposal).unwrap();
        assert_eq!(receipt.decision.obstruction(), Some(reason));
        assert_eq!(receipt.settled_revision.available(), None);
        assert_eq!(bytes(&mut aperture, FILE), b"two");
    }
}

#[test]
fn a_save_of_the_current_bytes_is_unchanged_and_leaves_the_basis_valid() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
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
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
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
fn each_part_of_the_input_counts_and_the_acknowledgement_does_not() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let basis = aperture.projection(FILE).unwrap().basis;
    let elsewhere = aperture.projection(OTHER).unwrap().basis;
    let made = proposal(2, FILE, basis, b"two");
    let receipt = aperture.propose_content(&made).unwrap();
    // The capability counts too, and it is asked about before the operation
    // is looked up. So another one is denied and not told of a reuse.
    let denied = aperture.propose_content(&claiming(UNGRANTED, &made));
    assert_eq!(denied, Err(FileProposalError::Denied));
    for other in [
        proposal(2, OTHER, basis, b"two"),
        proposal(2, FILE, elsewhere, b"two"),
        proposal(2, FILE, basis, b"three"),
    ] {
        assert_eq!(
            aperture.propose_content(&other),
            Err(FileProposalError::MalformedRequest(
                FileApertureError::OperationIdReused {
                    operation_id: operation(2)
                }
            ))
        );
    }
    save(&mut aperture, 1, OTHER, b"four");
    let acknowledging = made.acknowledging(1);
    assert_eq!(aperture.propose_content(&acknowledging).unwrap(), receipt);

    // The same number in another session is another operation.
    let another = session(&mut aperture);
    let mut next = proposal(2, FILE, aperture.projection(FILE).unwrap().basis, b"three");
    next.operation_id = numbered(another, 2);
    assert!(matches!(
        aperture.propose_content(&next).unwrap().decision,
        FileContentDecision::Committed { .. }
    ));
}

#[test]
fn an_operation_id_with_other_input_is_malformed_also_after_a_restart() {
    let directory = empty_directory("reuse");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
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

    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.propose_content(&other), reused);
    assert_eq!(bytes(&mut aperture, FILE), b"two");
}

/// The log's one segment.
fn segment_of(directory: &Path) -> PathBuf {
    let segments = directory.join(LOG_DIRECTORY).join("segments");
    let names = names(&segments);
    assert_eq!(names.len(), 1, "{names:?}");
    segments.join(&names[0])
}

/// flyingrobots/echo#1788. One flipped bit in the length of any record opened
/// the aperture without the saves behind it, and cut them from the log.
#[test]
fn a_damaged_length_in_the_log_is_refused_and_nothing_is_lost() {
    let directory = empty_directory("damaged-length");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    for (number, content) in [(1, &b"s1"[..]), (2, b"s2"), (3, b"s3")] {
        save(&mut aperture, number, FILE, content);
    }
    drop(aperture);
    let segment = segment_of(&directory);
    let whole = fs::read(&segment).unwrap();
    let mut start = 0;
    while start < whole.len() {
        let mut damaged = whole.clone();
        damaged[start + 11] ^= 1;
        fs::write(&segment, damaged).unwrap();
        let before = contents(&directory);
        for _ in 0..2 {
            let refused = open(&directory, GRANTED).unwrap_err();
            let text = refused.to_string();
            assert!(
                text.contains(&format!("WAL segment 1 is damaged at byte {start}:")),
                "{text}"
            );
            assert_eq!(contents(&directory), before);
        }
        let length = whole[start + 9..].first_chunk().unwrap();
        start += 17 + usize::try_from(u64::from_le_bytes(*length)).unwrap() + 32;
    }
    fs::write(&segment, whole).unwrap();
    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut aperture, FILE), b"s3");
}

/// `proposal`, claiming the authority of `capability`.
fn claiming(capability: FileCapabilityRef, proposal: &FileContentProposal) -> FileContentProposal {
    FileContentProposal {
        capability,
        ..proposal.clone()
    }
}

/// What every file below `directory` holds.
fn contents(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files_below(directory)
        .into_iter()
        .map(|path| (path.clone(), fs::read(path).unwrap()))
        .collect()
}

/// A bound site with a token of a read of it, an unbound site, a token
/// nobody issued, a token of another site, and a used operation ID. Each is
/// sent twice, in both orders, under two capabilities, and again after a
/// restart. The log is compared byte for byte, so nothing of an attempt is
/// in it.
#[test]
fn a_proposal_without_authority_gets_one_denial_whatever_it_names() {
    let directory = empty_directory("denied");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let used = save(&mut aperture, 1, FILE, b"two");
    let refused = proposal(2, FILE, used.previous_basis, b"three");
    let stale = aperture.propose_content(&refused).unwrap();
    let now = aperture.projection(FILE).unwrap();
    let elsewhere = aperture.projection(OTHER).unwrap().basis;
    let attempts = [
        proposal(3, FILE, now.basis, b"mine"),
        proposal(3, ABSENT, now.basis, b"mine"),
        proposal(3, FILE, MADE_UP, b"mine"),
        proposal(3, FILE, elsewhere, b"mine"),
        proposal(1, FILE, used.previous_basis, b"two"),
        // The used ID with other input, one that was refused, a stale token,
        // the bytes that are there, more than a site can hold, and an
        // acknowledgement.
        proposal(1, FILE, now.basis, b"mine"),
        refused.clone(),
        proposal(3, FILE, used.previous_basis, b"mine"),
        proposal(3, FILE, now.basis, b"two"),
        proposal(3, FILE, now.basis, &vec![0; MAX_CONTENT_BYTES + 1]),
        proposal(3, FILE, now.basis, b"mine").acknowledging(2),
    ];
    let every_one_is_denied = |aperture: &mut RuntimeFileAperture| {
        let there_and_back = attempts.iter().chain(attempts.iter().rev());
        for capability in [UNGRANTED, ANOTHER] {
            for attempt in there_and_back.clone() {
                let attempt = claiming(capability, attempt);
                assert_eq!(
                    aperture.propose_content(&attempt),
                    Err(FileProposalError::Denied)
                );
            }
        }
    };

    let (log, printed) = (contents(&directory), format!("{aperture:?}"));
    every_one_is_denied(&mut aperture);
    assert_eq!(aperture.projection(FILE).unwrap(), now);
    assert_eq!(format!("{aperture:?}"), printed);
    assert!(contents(&directory) == log, "an attempt is in the log");
    drop(aperture);

    let mut aperture = open(&directory, GRANTED).unwrap();
    let log = contents(&directory);
    every_one_is_denied(&mut aperture);
    assert_eq!(aperture.projection(FILE).unwrap(), now);
    assert!(contents(&directory) == log, "an attempt is in the log");
    let again = proposal(1, FILE, used.previous_basis, b"two");
    assert_eq!(aperture.propose_content(&again).unwrap(), used);
    assert_eq!(aperture.propose_content(&refused).unwrap(), stale);
    save(&mut aperture, 3, FILE, b"mine");
}

/// The version is read first, and it says nothing of what is held.
#[test]
fn another_contract_version_is_malformed_with_and_without_authority() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let basis = aperture.projection(FILE).unwrap().basis;
    let version = FileContractVersion::from_u32(2);
    for site in [FILE, ABSENT] {
        let mut attempt = claiming(UNGRANTED, &proposal(1, site, basis, b"two"));
        attempt.contract_version = version;
        assert_eq!(
            aperture.propose_content(&attempt),
            Err(FileProposalError::MalformedRequest(
                FileApertureError::UnsupportedContractVersion { version }
            ))
        );
    }
}

/// Whoever owns the session still has the ID, for any input, and what it is
/// decided once it keeps. Naming its session gives nobody its answer.
#[test]
fn an_admitted_operation_has_one_settlement_whatever_is_denied_under_its_id() {
    let directory = empty_directory("one-settlement");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let basis = aperture.projection(FILE).unwrap().basis;
    let theirs = claiming(UNGRANTED, &proposal(1, FILE, basis, b"theirs"));
    let same = claiming(UNGRANTED, &proposal(1, FILE, basis, b"mine"));
    let denied = |aperture: &mut RuntimeFileAperture| {
        for attempt in [&theirs, &same] {
            let answer = aperture.propose_content(attempt);
            assert_eq!(answer, Err(FileProposalError::Denied));
        }
    };
    denied(&mut aperture);
    drop(aperture);

    let mut aperture = open(&directory, GRANTED).unwrap();
    denied(&mut aperture);
    let mine = proposal(1, FILE, aperture.projection(FILE).unwrap().basis, b"mine");
    let settled = aperture.propose_content(&mine).unwrap();
    assert!(matches!(
        settled.decision,
        FileContentDecision::Committed { .. }
    ));
    denied(&mut aperture);
    assert_eq!(aperture.propose_content(&mine).unwrap(), settled);
    drop(aperture);

    // The host grants another authority now. Its owner is denied, also for
    // what it once did, and gets its answer again when its grant is back.
    let mut aperture = open(&directory, UNGRANTED).unwrap();
    assert_eq!(
        aperture.propose_content(&mine),
        Err(FileProposalError::Denied)
    );
    drop(aperture);
    let mut aperture = open(&directory, GRANTED).unwrap();
    denied(&mut aperture);
    assert_eq!(aperture.propose_content(&mine).unwrap(), settled);
}

/// The save landed, and its retry is denied while the host grants another
/// authority. That denial says nothing of the save, so the number is not free
/// once the grant is back: other content under it is a reuse, and the same
/// input gets the receipt of the save.
#[test]
fn a_denied_retry_does_not_free_the_number_of_its_operation() {
    let directory = empty_directory("denied-retry");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let landed = save(&mut aperture, 1, FILE, b"two");
    let made = proposal(1, FILE, landed.previous_basis, b"two");
    drop(aperture);

    let mut aperture = open(&directory, UNGRANTED).unwrap();
    assert_eq!(
        aperture.propose_content(&made),
        Err(FileProposalError::Denied)
    );
    drop(aperture);

    let mut aperture = open(&directory, GRANTED).unwrap();
    let now = aperture.projection(FILE).unwrap().basis;
    assert_eq!(
        aperture.propose_content(&proposal(1, FILE, now, b"three")),
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: operation(1)
            }
        ))
    );
    assert_eq!(bytes(&mut aperture, FILE), b"two");
    assert_eq!(aperture.propose_content(&made).unwrap(), landed);
    save(&mut aperture, 2, FILE, b"three");
}

/// The runtime obstructs both, so the log holds them and what they
/// proposed. Reading the site afterwards makes the first token a known one,
/// and that changes no decision.
#[test]
fn an_operation_refused_for_its_site_or_its_token_is_kept_across_a_restart() {
    let directory = empty_directory("refused");
    let first = create(&directory, &genesis(), GRANTED)
        .unwrap()
        .projection(FILE)
        .unwrap()
        .basis;
    let mut aperture = open(&directory, GRANTED).unwrap();
    let elsewhere = aperture.projection(OTHER).unwrap().basis;
    let refused = [
        (1, FILE, first, FileObstructionReason::UnknownBasis),
        (2, FILE, MADE_UP, FileObstructionReason::UnknownBasis),
        (3, FILE, elsewhere, FileObstructionReason::UnknownBasis),
        (4, ABSENT, elsewhere, FileObstructionReason::UnresolvedSite),
        (5, ABSENT, MADE_UP, FileObstructionReason::UnresolvedSite),
    ]
    .map(|(number, site, basis, reason)| {
        let made = proposal(number, site, basis, b"refused bytes");
        let receipt = aperture.propose_content(&made).unwrap();
        assert_eq!(receipt.decision.obstruction(), Some(reason));
        assert!(receipt.runtime.submission.available().is_some());
        assert_eq!(aperture.propose_content(&made).unwrap(), receipt);
        (made, receipt)
    });
    assert_eq!(aperture.projection(FILE).unwrap().basis, first);
    let kept = |aperture: &mut RuntimeFileAperture| {
        for (made, receipt) in &refused {
            assert_eq!(&aperture.propose_content(made).unwrap(), receipt);
            let operation_id = made.operation_id;
            let valid = FileContentProposal::new(operation_id, GRANTED, FILE, first, b"valid");
            assert_eq!(
                aperture.propose_content(&valid.unwrap()),
                Err(FileProposalError::MalformedRequest(
                    FileApertureError::OperationIdReused { operation_id }
                ))
            );
        }
        assert_eq!(bytes(aperture, FILE), b"one");
    };
    kept(&mut aperture);
    drop(aperture);
    let bytes_kept = contents(&directory).into_values().any(|held| {
        let wanted = b"refused bytes";
        held.windows(wanted.len()).any(|window| window == wanted)
    });
    assert!(bytes_kept, "the log holds what was refused");

    let mut aperture = open(&directory, GRANTED).unwrap();
    kept(&mut aperture);
    save(&mut aperture, 6, FILE, b"two");
    drop(aperture);
    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(bytes(&mut aperture, FILE), b"two");
    let (made, receipt) = &refused[0];
    assert_eq!(&aperture.propose_content(made).unwrap(), receipt);
}
