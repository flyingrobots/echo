// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What a proposal gets that was accepted and not decided when the process
//! stopped, and what two proposals of one Tick get. No public call leaves a
//! proposal undecided, so these tests submit one by hand.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::num::NonZeroU64;
use std::path::PathBuf;

use echo_file_aperture::{
    FileApertureIncarnation, FileBindingScope, FileOperationId, FileSessionId,
};

use super::*;
use crate::GenesisFile;

const FILE: FileSiteId = FileSiteId::from_bytes([0xF1; 32]);
const OTHER: FileSiteId = FileSiteId::from_bytes([0xF2; 32]);
const GRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xCA; 32]);

fn genesis() -> FileGenesis {
    let file = |host_site, causal: u8, bytes: &[u8]| GenesisFile {
        host_site,
        posture: FileSiteIdentityPosture::PlatformStable,
        causal_site: CausalSiteId::from_bytes([causal; 32]),
        bytes: bytes.to_vec(),
    };
    FileGenesis::new(
        FileBindingScope::from_bytes([0x5C; 32]),
        vec![file(FILE, 0xA1, b"one"), file(OTHER, 0xA2, b"other")],
    )
    .unwrap()
}

/// A new empty directory outside the repository. Nothing removes it.
fn empty_directory(label: &str) -> PathBuf {
    let root = std::env::temp_dir();
    (0..1_000_000)
        .map(|ordinal| {
            root.join(format!(
                "echo-file-aperture-runtime-{label}-{}-{ordinal}",
                std::process::id()
            ))
        })
        .find(|path| match fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => panic!("{error}"),
        })
        .unwrap()
}

/// A proposal on a read made now.
fn proposal(
    aperture: &mut RuntimeFileAperture,
    number: u64,
    site: FileSiteId,
    bytes: &[u8],
) -> FileContentProposal {
    let session = FileSessionId::from_parts(FileApertureIncarnation::from_bytes([0x1A; 16]), 0);
    let operation = FileOperationId::new(session, NonZeroU64::new(number).unwrap());
    let basis = aperture.projection(site).unwrap().basis;
    FileContentProposal::new(operation, GRANTED, site, basis, bytes).unwrap()
}

/// Everything `propose_content` does before its Tick.
fn submit_alone(aperture: &mut RuntimeFileAperture, proposal: &FileContentProposal) -> Hash {
    let origin = aperture.origins[&proposal.basis];
    aperture
        .runtime
        .submit(
            origin.causal_site,
            origin.basis,
            origin.atom_digest,
            authority_grant(proposal.capability),
            (
                operation_key(proposal.operation_id),
                request_digest(proposal),
            ),
            proposal.bytes.clone(),
        )
        .unwrap()
}

/// An aperture that was closed with `bytes` accepted for `FILE` and not
/// decided, and the proposal that carried them.
fn closed_with_one_undecided(
    label: &str,
    number: u64,
    bytes: &[u8],
) -> (PathBuf, FileContentProposal) {
    let directory = empty_directory(label);
    let mut aperture = RuntimeFileAperture::create(&directory, &genesis(), GRANTED).unwrap();
    let undecided = proposal(&mut aperture, number, FILE, bytes);
    submit_alone(&mut aperture, &undecided);
    (directory, undecided)
}

#[test]
fn opening_decides_what_was_accepted_before_anybody_reads() {
    let (directory, undecided) = closed_with_one_undecided("visible", 1, b"accepted");
    let mut aperture = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.projection(FILE).unwrap().bytes, b"accepted");

    let decided = aperture.propose_content(&undecided).unwrap();
    assert!(
        matches!(decided.decision, FileContentDecision::Committed { .. }),
        "{decided:?}"
    );
    drop(aperture);
    let mut again = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
    assert_eq!(again.propose_content(&undecided).unwrap(), decided);
}

/// The runtime picks the winner of a Tick by a digest, so one number proves
/// little.
#[test]
fn an_undecided_save_of_the_same_bytes_obstructs_no_later_save() {
    for number in 1..=8 {
        let (directory, _) = closed_with_one_undecided("unchanged", number, b"one");
        let mut aperture = RuntimeFileAperture::open(&directory, GRANTED).unwrap();
        let next = proposal(&mut aperture, 100, FILE, b"two");
        let receipt = aperture.propose_content(&next).unwrap();
        assert!(
            matches!(receipt.decision, FileContentDecision::Committed { .. }),
            "operation {number}: {receipt:?}"
        );
    }
}

#[test]
fn two_saves_of_one_site_in_one_tick_give_one_commit_and_one_conflict() {
    let mut aperture = RuntimeFileAperture::ephemeral(&genesis(), GRANTED).unwrap();
    let first = proposal(&mut aperture, 1, FILE, b"two");
    let second = proposal(&mut aperture, 2, FILE, b"three");
    submit_alone(&mut aperture, &first);
    submit_alone(&mut aperture, &second);
    let receipts = [&first, &second].map(|made| aperture.propose_content(made).unwrap());
    let conflicts = receipts
        .iter()
        .filter(|receipt| {
            receipt.decision.obstruction() == Some(FileObstructionReason::FootprintConflict)
        })
        .count();
    let commits = receipts
        .iter()
        .filter(|receipt| matches!(receipt.decision, FileContentDecision::Committed { .. }))
        .count();
    assert_eq!((commits, conflicts), (1, 1), "{receipts:?}");
}

#[test]
fn two_sites_written_by_one_commit_have_revisions_of_their_own() {
    let mut aperture = RuntimeFileAperture::ephemeral(&genesis(), GRANTED).unwrap();
    let first = proposal(&mut aperture, 1, FILE, b"two");
    let second = proposal(&mut aperture, 2, OTHER, b"two");
    submit_alone(&mut aperture, &first);
    submit_alone(&mut aperture, &second);
    let [first, second] = [&first, &second].map(|made| aperture.propose_content(made).unwrap());
    assert_eq!(first.runtime.commit, second.runtime.commit);
    assert!(first.settled_revision.available().is_some());
    assert_ne!(first.settled_revision, second.settled_revision);
}
