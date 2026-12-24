// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Behavior the file-aperture contract intends and Echo already has.
//!
//! Every test here states one rule from the owner's rulings on
//! flyingrobots/echo#719 and flyingrobots/echo#447 and shows the runtime
//! keeps it. Where the in-memory reference can be asked the same question,
//! the test asks both.

use std::num::NonZeroU64;

use echo_file_aperture::{
    FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingFailure, FileCommitId,
    FileContentDecision, FileContentDigest, FileContentProposal, FileContractVersion, FileEvidence,
    FileEvidenceGap, FileObstructionReason, FileOperationId, FileOpticAperture, FileOpticLaw,
    FileProposalError, FileReadingCache, FileRuntimeEvidence, FileSessionAuthority, FileSessionId,
    FileSettlementTick, FileStateRoot, FileSubmissionId,
};
use warp_core::{
    EchoOperationInvocation, EchoOperationInvocationAdmissionErrorKind,
    EchoOperationObstructionKindV1,
};

use crate::support::{
    authority_grant, log_holds, mount, proposal, reference, rival_operation, site, ungranted,
    wal_dir, Answer, Retained, RuntimeFileAperture, BASIS_CHANGED, FOOTPRINT_CONFLICT, MAIN, NOTES,
    POLICY_DENIED, README, README_AT_GENESIS, UNKNOWN_BASIS, UNRESOLVED_SITE,
};

/// What both implementations answer for a proposal on a basis the site left.
const STALE: FileContentDecision = FileContentDecision::Obstructed {
    reason: FileObstructionReason::StaleBasis,
};

/// A save proposed on the basis its writer read commits through one real
/// Tick. The receipt names the commit, and the next read of the same
/// worldline returns the saved bytes at that commit.
#[test]
fn a_save_on_the_basis_it_read_commits_and_names_its_commit() {
    let mut aperture = mount();
    let readme = site(README);
    let before = aperture.projection(readme).expect("projection");
    assert_eq!(before.bytes, README_AT_GENESIS);

    let answer = aperture.propose_content(&proposal(readme, before.basis, b"# WARP DRIVE\n"));

    let FileContentDecision::Committed { projection: after } = &answer.receipt.decision else {
        panic!("a commit, got {answer:?}");
    };
    let evidence = answer.evidence().expect("the runtime's commit facts");
    assert_eq!(answer.receipt.previous_basis, before.basis);
    assert_eq!(after.bytes, b"# WARP DRIVE\n");
    assert_ne!(after.basis, before.basis);
    assert_ne!(evidence.state_root_after, evidence.state_root_before);

    // The read that follows is of the worldline the write committed to.
    let read = aperture.read_coordinate(after.basis);
    assert_eq!(read.commit_id(), evidence.commit_id);
    assert_eq!(read.state_root(), evidence.state_root_after);
    assert_eq!(read.worldline_tick().as_u64(), evidence.tick_after);
}

/// Two writers hold a basis for the same bytes. The second to save is
/// obstructed by the runtime and the site keeps the first writer's bytes.
#[test]
fn a_save_on_a_basis_the_site_left_is_obstructed_and_nothing_changes() {
    let mut aperture = mount();
    let readme = site(README);
    let first = aperture.projection(readme).expect("projection");
    let second = aperture.projection(readme).expect("projection");

    aperture.committed(readme, first.basis, b"first\n");

    assert_eq!(
        aperture
            .propose_content(&proposal(readme, second.basis, b"second\n"))
            .refusal(),
        BASIS_CHANGED,
        "the runtime, not this binding, decides the basis is stale"
    );
    assert_eq!(aperture.bytes(readme), b"first\n");
}

/// A site that changed and came back to the same bytes still refuses the
/// basis read before the change. Content equality is not basis validity, and
/// no comparison in this binding supplies the refusal.
#[test]
fn a_site_that_returned_to_the_same_bytes_still_refuses_the_older_basis() {
    let mut aperture = mount();
    let notes = site(NOTES);
    let original = aperture.projection(notes).expect("projection");

    aperture.committed(notes, original.basis, b"changed\n");
    let changed = aperture.projection(notes).expect("projection");
    aperture.committed(notes, changed.basis, b"notes\n");
    let restored = aperture.projection(notes).expect("projection");
    assert_eq!(restored.bytes, original.bytes);
    assert_eq!(restored.content_digest, original.content_digest);
    assert_ne!(restored.basis, original.basis);

    assert_eq!(
        aperture
            .propose_content(&proposal(notes, original.basis, b"late\n"))
            .refusal(),
        BASIS_CHANGED
    );
    assert_eq!(aperture.bytes(notes), b"notes\n");
}

/// A stale writer is never told a save happened, whatever bytes it proposes.
/// A proposal on a stale basis is obstructed when its bytes equal what the
/// writer read, and when they equal what the site holds now. The reference
/// and the runtime both validate the basis before they look at the bytes.
///
/// The writer that made the basis stale read at a later coordinate here.
/// The next test covers the case where both read at the same one.
#[test]
fn a_stale_save_of_identical_bytes_is_obstructed() {
    let mut runtime = mount();
    let (readme, main) = (site(README), site(MAIN));
    let held = runtime.projection(readme).expect("projection").basis;
    let main_read = runtime.projection(main).expect("projection").basis;
    runtime.committed(main, main_read, b"fn main() { run() }\n");
    let winner = runtime.projection(readme).expect("projection").basis;
    assert_ne!(winner, held);
    runtime.committed(readme, winner, b"changed\n");

    for bytes in [README_AT_GENESIS, b"changed\n".as_slice()] {
        let answer = runtime.propose_content(&proposal(readme, held, bytes));
        assert_eq!(answer.refusal(), BASIS_CHANGED);
        assert_eq!(answer.receipt.decision, STALE);
    }
    assert_eq!(runtime.bytes(readme), b"changed\n");

    let (mut reference, readme, held) = reference();
    let winner = reference
        .propose_content(proposal(readme, held, b"changed\n"))
        .expect("decided");
    assert!(matches!(
        winner.decision,
        FileContentDecision::Committed { .. }
    ));
    for bytes in [README_AT_GENESIS, b"changed\n".as_slice()] {
        let receipt = reference
            .propose_content(proposal(readme, held, bytes))
            .expect("decided");
        assert_eq!(receipt.decision, STALE);
        assert_eq!(receipt.previous_basis, held);
    }
    assert_eq!(
        reference.projection(readme).expect("projection").bytes,
        b"changed\n"
    );
}

/// Two writers that read at one coordinate and propose the same bytes are two
/// operations, and each gets its own decision. The first commits. The second
/// is obstructed as stale, right after the first and also once a third
/// writer has replaced the bytes. The reference and the runtime agree.
///
/// The two requests differ in nothing but the operation ID, so only it can
/// tell them apart. The runtime counts them as two submissions by it.
#[test]
fn a_stale_save_of_an_earlier_saves_bytes_is_obstructed_and_not_told_it_committed() {
    let (mut reference, readme, held) = reference();
    let told = [b"changed\n"; 2].map(|bytes| {
        reference
            .propose_content(proposal(readme, held, bytes))
            .expect("decided")
            .decision
    });
    assert!(matches!(told[0], FileContentDecision::Committed { .. }));
    assert_eq!(told[1], STALE);

    let mut runtime = mount();
    let held = runtime.projection(readme).expect("projection").basis;
    let first = runtime.committed(readme, held, b"changed\n");
    let second = runtime.propose_content(&proposal(readme, held, b"changed\n"));
    assert_eq!(second.refusal(), BASIS_CHANGED);
    assert_ne!(
        second.receipt.runtime.submission,
        FileEvidence::Available(FileSubmissionId::from_bytes(first.submission))
    );

    let next = runtime.projection(readme).expect("projection").basis;
    runtime.committed(readme, next, b"replaced\n");
    let third = runtime.propose_content(&proposal(readme, held, b"changed\n"));
    assert_eq!(third.refusal(), BASIS_CHANGED);
    assert_eq!(third.receipt.decision, STALE);
    assert_eq!(runtime.bytes(readme), b"replaced\n");
}

/// Two operations that differ only in their ID can wait for one Tick. Echo
/// decides each. When they change the site, one commits and the other is a
/// footprint conflict. When they change nothing, both settle.
#[test]
fn two_operations_with_one_request_in_one_tick_get_two_decisions() {
    let settle = |bytes: &[u8]| {
        let mut runtime = mount();
        let readme = site(README);
        let held = runtime.projection(readme).expect("projection").basis;
        let submitted = [(); 2].map(|()| {
            runtime
                .submit(&proposal(readme, held, bytes))
                .expect("a submission")
        });
        assert_ne!(submitted[0], submitted[1]);
        runtime.tick();
        assert_eq!(runtime.tick_now(readme), 1);
        assert_eq!(runtime.bytes(readme), bytes);
        submitted.map(|submission| runtime.outcome(&submission))
    };

    let changing = settle(b"changed\n");
    assert!(
        changing.contains(&Retained::RejectedFootprintConflict),
        "{changing:?}"
    );
    assert!(
        changing
            .iter()
            .any(|outcome| matches!(outcome, Retained::Committed(_))),
        "{changing:?}"
    );

    let [Retained::Committed(one), Retained::Committed(two)] = settle(README_AT_GENESIS) else {
        panic!("two unchanged saves settle in one Tick");
    };
    assert_eq!(one.commit_id, two.commit_id);
    assert_ne!(one.submission, two.submission);
}

/// The session is part of what names an operation. The same number and the
/// same request in two sessions of one aperture, and in the first session
/// of two apertures, are three operations with three submissions.
#[test]
fn one_number_in_three_sessions_is_three_operations() {
    let mut runtime = mount();
    let readme = site(README);
    let held = runtime.projection(readme).expect("projection").basis;
    let submissions: std::collections::BTreeSet<_> = [([1; 16], 0), ([1; 16], 1), ([2; 16], 0)]
        .map(|(incarnation, ordinal)| {
            let incarnation = FileApertureIncarnation::from_bytes(incarnation);
            let mut request = proposal(readme, held, b"changed\n");
            request.operation_id = FileOperationId::new(
                FileSessionId::from_parts(FileSessionAuthority::UNBOUND, incarnation, ordinal),
                NonZeroU64::MIN,
            );
            runtime.submit(&request).expect("a submission")
        })
        .into();
    assert_eq!(submissions.len(), 3);
}

/// One operation submitted twice before its Tick, and proposed again after
/// it, is one submission, one commit and one receipt.
#[test]
fn an_operation_submitted_again_is_one_submission_and_one_commit() {
    let mut runtime = mount();
    let readme = site(README);
    let held = runtime.projection(readme).expect("projection").basis;
    let request = proposal(readme, held, b"changed\n");

    let submitted = runtime.submit(&request).expect("a submission");
    assert_eq!(runtime.submit(&request), Some(submitted));
    let answer = runtime.propose_content(&request);
    let saved = answer.evidence().expect("a commit");
    assert_eq!((saved.submission, saved.tick_after), (submitted, 1));

    assert_eq!(runtime.propose_content(&request), answer);
    assert_eq!(runtime.tick_now(readme), 1, "no history was added");
}

/// An operation keeps its decision across a restart. The host that decided
/// it is gone, and with it every token that host retained a read under. The
/// caller sends each operation again to a fresh host on the same log, and is
/// answered with the receipt it first got, for a commit, an unchanged save,
/// an obstruction and a policy denial. Nothing is decided or written again.
///
/// The fresh host has not read the site, so to it the basis token of each
/// request is unknown. It answers from the log before it looks at the token.
#[test]
fn an_operation_sent_again_after_a_restart_gets_the_receipt_it_first_got() {
    let dir = wal_dir("operation-retry");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let readme = site(README);
    let (requests, told) = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let held = aperture.projection(readme).expect("projection").basis;
        let mut denied = proposal(readme, held, b"denied\n");
        denied.capability = ungranted();
        let requests = [
            proposal(readme, held, README_AT_GENESIS),
            denied,
            proposal(readme, held, b"changed\n"),
            proposal(readme, held, b"changed\n"),
        ];
        let told = requests
            .each_ref()
            .map(|request| aperture.propose_content(request));
        (requests, told)
    };
    assert!(matches!(
        told[0].receipt.decision,
        FileContentDecision::Unchanged { .. }
    ));
    assert_eq!(told[1].refusal(), POLICY_DENIED);
    assert!(matches!(
        told[2].receipt.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(told[3].refusal(), BASIS_CHANGED);

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    let again = requests
        .each_ref()
        .map(|request| fresh.propose_content(request));

    assert_eq!(again, told);
    assert_eq!(fresh.tick_now(readme), 3, "no history was added");
    assert_eq!(fresh.bytes(readme), b"changed\n");
}

/// A host that stops between accepting an operation and deciding it leaves
/// it pending in the log. The caller got no answer and sends it again. The
/// fresh host decides that submission, once.
#[test]
fn an_operation_accepted_before_a_restart_is_decided_once_after_it() {
    let dir = wal_dir("operation-pending");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let readme = site(README);
    let (request, submitted) = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let held = aperture.projection(readme).expect("projection").basis;
        let request = proposal(readme, held, b"changed\n");
        let submitted = aperture.submit(&request).expect("a submission");
        (request, submitted)
    };

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    let answer = fresh.propose_content(&request);
    let saved = answer.evidence().expect("a commit");
    assert_eq!((saved.submission, saved.tick_after), (submitted, 1));
    assert_eq!(fresh.propose_content(&request), answer);
    assert_eq!(fresh.tick_now(readme), 1);
    assert_eq!(fresh.bytes(readme), b"changed\n");
}

/// An operation ID that comes back with other input is a malformed request,
/// for the reference and for the binding alike: other bytes, another basis,
/// or another site. Another capability counts too, and only the reference is
/// asked about it here, one that enforces none. The request is not answered
/// with the first decision and nothing is submitted for it. The binding refuses it after a
/// restart too, because the log holds a digest of the whole first request.
#[test]
fn an_operation_id_reused_with_other_input_is_malformed_for_both() {
    let reused = |request: &FileContentProposal| {
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: request.operation_id,
            },
        ))
    };
    let with_other_input = |request: &FileContentProposal, other_basis| {
        let mut others = [(); 4].map(|()| request.clone());
        others[0].bytes = b"other\n".to_vec();
        others[1].basis = other_basis;
        others[2].site_id = site(NOTES);
        others[3].capability = ungranted();
        others
    };

    let (mut reference, readme, held) = reference();
    let request = proposal(readme, held, b"changed\n");
    let first = reference.propose_content(request.clone()).expect("decided");
    let FileEvidence::Available(after) = first.updated_basis() else {
        panic!("a commit, got {first:?}");
    };
    for other in with_other_input(&request, after) {
        assert_eq!(
            reference.propose_content(other),
            reused(&request).map(|()| first.clone())
        );
    }

    let dir = wal_dir("operation-reuse");
    let files: [(&str, &[u8]); 2] = [(README, README_AT_GENESIS), (NOTES, b"notes\n")];
    let mut runtime = RuntimeFileAperture::open(&files, Some(&dir));
    let held = runtime.projection(readme).expect("projection").basis;
    let request = proposal(readme, held, b"changed\n");
    let first = runtime.propose_content(&request);
    let after = runtime.projection(readme).expect("projection").basis;
    // The capability the host did not grant is left out for the runtime. The
    // contract denies it before the ID is looked up, and `characterization.rs`
    // pins that this binding does not.
    let [content, on_a_basis, for_a_site, _] = with_other_input(&request, after);
    let others = [content, on_a_basis, for_a_site];
    for other in others.clone() {
        assert_eq!(
            runtime.try_propose_content(&other),
            reused(&request).map(|()| first.clone())
        );
    }
    drop(runtime);

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    for other in others {
        assert_eq!(
            fresh.try_propose_content(&other),
            reused(&request).map(|()| first.clone())
        );
    }
    assert_eq!(fresh.propose_content(&request), first);
    assert_eq!(fresh.tick_now(readme), 1, "no history was added");
    assert_eq!(fresh.bytes(site(NOTES)), b"notes\n");
}

/// A valid save of the bytes the site already holds changes nothing. Two
/// writers read the site at one coordinate and hold one token. The first
/// saves what it read and is told the site is unchanged, and the second
/// then commits on the basis it has.
///
/// The runtime decides that, and not a comparison before the submission: the
/// save is submitted, takes a Tick, and writes nothing.
#[test]
fn a_valid_save_of_identical_bytes_is_unchanged_and_leaves_a_competing_basis_valid() {
    let (mut reference, readme, held) = reference();
    let unchanged = reference
        .propose_content(proposal(readme, held, README_AT_GENESIS))
        .expect("decided");
    let FileContentDecision::Unchanged { projection } = &unchanged.decision else {
        panic!("the reference answers Unchanged, got {unchanged:?}");
    };
    assert_eq!(projection.basis, held);
    let edited = reference
        .propose_content(proposal(readme, held, b"edited\n"))
        .expect("decided");
    assert!(
        matches!(edited.decision, FileContentDecision::Committed { .. }),
        "the reference still accepts the basis: {edited:?}"
    );

    let mut runtime = mount();
    let read = runtime.projection(readme).expect("projection");
    let unchanged = runtime.propose_content(&proposal(readme, read.basis, README_AT_GENESIS));
    assert_eq!(
        unchanged.receipt.decision,
        FileContentDecision::Unchanged {
            projection: read.clone()
        }
    );
    let evidence = unchanged
        .evidence()
        .expect("the runtime took a Tick for it");
    assert_eq!(evidence.state_root_after, evidence.state_root_before);
    assert_eq!(evidence.tick_after, 1);

    let edited = runtime.committed(readme, read.basis, b"edited\n");
    assert_eq!((edited.origin_tick, edited.tick_after), (0, 2));
    assert_eq!(runtime.bytes(readme), b"edited\n");
}

/// The unchanged save is recorded, so a fresh host on the same log recovers
/// it, and it still made no basis stale.
#[test]
fn an_unchanged_save_is_recovered_and_moves_no_basis_after_a_restart() {
    let dir = wal_dir("unchanged");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let readme = site(README);
    let (unchanged, edited) = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let read = aperture.projection(readme).expect("projection").basis;
        let unchanged = aperture
            .propose_content(&proposal(readme, read, README_AT_GENESIS))
            .evidence()
            .expect("the runtime took a Tick for it");
        (unchanged, aperture.committed(readme, read, b"edited\n"))
    };

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    assert_eq!(
        fresh.outcome(&unchanged.submission),
        Retained::Committed(unchanged)
    );
    assert_eq!(
        fresh.outcome(&edited.submission),
        Retained::Committed(edited)
    );
    assert_eq!(fresh.bytes(readme), b"edited\n");
}

/// A save that changes nothing in the same Tick as another is a reader of
/// the site. Two of them do not conflict. One beside a save that does change
/// the site conflicts with it, as any reader does, and one of the two is
/// refused for its footprint. Neither is told its basis is stale.
#[test]
fn an_unchanged_save_is_a_reader_in_its_tick() {
    let mut aperture = mount();
    let readme = site(README);
    let at_genesis = aperture.projection(readme).expect("projection").basis;
    let main_read = aperture.projection(site(MAIN)).expect("projection").basis;
    aperture.committed(site(MAIN), main_read, b"fn main() { run() }\n");
    let later = aperture.projection(readme).expect("projection").basis;
    let one = aperture
        .submit(&proposal(readme, at_genesis, README_AT_GENESIS))
        .expect("submitted");
    let two = aperture
        .submit(&proposal(readme, later, README_AT_GENESIS))
        .expect("submitted");
    assert_ne!(one, two);
    aperture.tick();
    let (Retained::Committed(one), Retained::Committed(two)) =
        (aperture.outcome(&one), aperture.outcome(&two))
    else {
        panic!("two unchanged saves settle in one Tick");
    };
    assert_eq!(one.commit_id, two.commit_id);
    aperture.committed(readme, at_genesis, b"edited\n");

    let (edit, no_edit) = ((b"edited\n".as_slice(), 1), (README_AT_GENESIS, 2));
    let (unchanged, held) = same_tick_rivals(edit, no_edit);
    let (edited, held_again) = same_tick_rivals(no_edit, edit);
    assert_eq!(held, held_again);
    let refused = [unchanged.refusal(), edited.refusal()];
    assert_eq!(
        refused.iter().filter(|refusal| refusal.is_some()).count(),
        1
    );
    assert!(refused.contains(&FOOTPRINT_CONFLICT));
}

/// A commit to one site does not make a basis for another site stale. The
/// reads here are taken at genesis and after history exists.
#[test]
fn a_save_commits_across_another_sites_commit() {
    let mut aperture = mount();
    let (readme, main, notes) = (site(README), site(MAIN), site(NOTES));

    // Both bases are read at genesis.
    let readme_at_genesis = aperture.projection(readme).expect("projection");
    let main_at_genesis = aperture.projection(main).expect("projection");
    let main_saved = aperture.committed(main, main_at_genesis.basis, b"fn main() { run() }\n");
    let across = aperture.committed(readme, readme_at_genesis.basis, b"# one\n");
    assert_eq!((main_saved.origin_tick, main_saved.tick_after), (0, 1));
    assert_eq!(
        (across.origin_tick, across.tick_after),
        (0, 2),
        "the receipt keeps the origin the bytes were read at"
    );

    // Both bases are read after two commits.
    let readme_later = aperture.projection(readme).expect("projection");
    let notes_later = aperture.projection(notes).expect("projection");
    aperture.committed(notes, notes_later.basis, b"more notes\n");
    let later = aperture.committed(readme, readme_later.basis, b"# two\n");
    assert_eq!((later.origin_tick, later.tick_after), (2, 4));

    assert_eq!(aperture.bytes(readme), b"# two\n");
    assert_eq!(aperture.bytes(main), b"fn main() { run() }\n");
    assert_eq!(aperture.bytes(notes), b"more notes\n");
}

/// Recording a decision is not advancing a content revision. An obstruction
/// for a stale basis is recorded history and takes a Tick, and it writes no
/// site, so it leaves every basis valid, on its own site and on others.
#[test]
fn an_obstruction_takes_a_tick_and_moves_no_basis() {
    let mut aperture = mount();
    let (readme, notes) = (site(README), site(NOTES));
    let held = aperture.projection(readme).expect("projection").basis;
    aperture.committed(readme, held, b"won\n");

    let same_site = aperture.projection(readme).expect("projection");
    let other_site = aperture.projection(notes).expect("projection");
    let before = aperture.tick_now(readme);
    assert_eq!(
        aperture
            .propose_content(&proposal(readme, held, b"lost\n"))
            .refusal(),
        BASIS_CHANGED
    );
    assert_eq!(aperture.tick_now(readme), before + 1);

    aperture.committed(readme, same_site.basis, b"next\n");
    aperture.committed(notes, other_site.basis, b"more notes\n");
}

/// Several submissions can share one commit. Saves to different sites
/// submitted before one Tick commit together. Of two saves to the same site
/// in that Tick one commits, and the other is a footprint conflict, which
/// Echo reports as its own kind of refusal and not as a changed basis.
///
/// Which of the two commits is Echo's to say, and the test does not assume
/// it is the one submitted first.
#[test]
fn saves_to_two_sites_share_one_commit_and_a_same_site_rival_is_a_footprint_conflict() {
    let mut aperture = mount();
    let (readme, main) = (site(README), site(MAIN));
    let readme_read = aperture.projection(readme).expect("projection");
    let main_read = aperture.projection(main).expect("projection");

    let first = aperture
        .submit(&proposal(readme, readme_read.basis, b"first\n"))
        .expect("submitted");
    let other = aperture
        .submit(&proposal(main, main_read.basis, b"fn main() { run() }\n"))
        .expect("submitted");
    let rival = aperture
        .submit(&proposal(readme, readme_read.basis, b"rival\n"))
        .expect("submitted");
    assert_ne!(first, rival, "each attempt is its own submission");
    aperture.tick();

    let (won, won_bytes, lost): (_, &[u8], _) =
        match (aperture.outcome(&first), aperture.outcome(&rival)) {
            (Retained::Committed(won), lost) => (won, b"first\n", lost),
            (lost, Retained::Committed(won)) => (won, b"rival\n", lost),
            neither => panic!("one of the two saves to the site commits, got {neither:?}"),
        };
    let Retained::Committed(other) = aperture.outcome(&other) else {
        panic!("the save to the other site commits");
    };
    assert_eq!(
        won.commit_id, other.commit_id,
        "one commit holds both saves"
    );
    assert_ne!(won.submission, other.submission);
    assert_eq!((won.tick_after, other.tick_after), (1, 1));
    assert_eq!(lost, Retained::RejectedFootprintConflict);
    assert_eq!(aperture.bytes(readme), won_bytes);
    assert_eq!(aperture.bytes(main), b"fn main() { run() }\n");
}

/// One mount, two saves of `pending` and `proposed` to one site on one
/// basis, waiting for the same Tick: `pending` is submitted and left, and
/// `proposed` is decided through the binding. Returns the binding's answer
/// and the bytes the site then holds.
///
/// Each save is given as its bytes and its operation number, and is the same
/// operation in every call that names both. Echo settles a Tick in the order
/// of ingress IDs, which hash the operation, so a save under another number
/// is another contender.
fn same_tick_rivals(pending: (&[u8], u64), proposed: (&[u8], u64)) -> (Answer, Vec<u8>) {
    let mut aperture = mount();
    let readme = site(README);
    let read = aperture.projection(readme).expect("projection").basis;
    let save = |(bytes, number)| {
        let mut request = proposal(readme, read, bytes);
        request.operation_id = rival_operation(number);
        request
    };
    aperture.submit(&save(pending)).expect("submitted");
    let answer = aperture.propose_content(&save(proposed));
    let held = aperture.bytes(readme);
    (answer, held)
}

/// The contract's decision keeps a footprint conflict apart from a stale
/// basis. Two saves to one site wait for the same Tick. The one Echo does
/// not commit is refused for its footprint, and the site keeps the other's
/// bytes.
///
/// Echo does not commit whichever was submitted first. The same save wins
/// in either order of submission, so the test runs both orders and finds the
/// loser decided through the binding in one of them.
#[test]
fn a_same_tick_rival_is_refused_as_a_footprint_conflict_in_the_contracts_type() {
    let (first, rival) = ((b"first\n".as_slice(), 1), (b"rival\n".as_slice(), 2));
    let (one, one_held) = same_tick_rivals(first, rival);
    let (other, other_held) = same_tick_rivals(rival, first);

    assert_eq!(
        one_held, other_held,
        "the same save wins in either order of submission"
    );
    let (lost, won) = if one.refusal().is_some() {
        (one, other)
    } else {
        (other, one)
    };
    assert_eq!(lost.refusal(), FOOTPRINT_CONFLICT);
    assert_ne!(lost.receipt.decision, STALE);
    let FileContentDecision::Committed { projection } = won.receipt.decision else {
        panic!("the other save commits, got {:?}", won.receipt.decision);
    };
    assert_eq!(projection.bytes, one_held);
}

/// An unknown basis is not a stale one. A token this host never issued, or
/// issued for another site, is refused without a submission.
#[test]
fn a_basis_the_host_never_issued_is_unknown_and_nothing_is_submitted() {
    let mut aperture = mount();
    let (readme, main) = (site(README), site(MAIN));
    let main_basis = aperture.projection(main).expect("projection").basis;

    let forged = proposal(readme, FileBasisToken::from_bytes([7; 32]), b"x");
    assert_eq!(aperture.propose_content(&forged).refusal(), UNKNOWN_BASIS);
    let crossed = proposal(readme, main_basis, b"x");
    assert_eq!(aperture.propose_content(&crossed).refusal(), UNKNOWN_BASIS);
    assert_eq!(aperture.tick_now(readme), 0, "nothing was submitted");
    assert_eq!(aperture.bytes(readme), README_AT_GENESIS);
}

/// A refusal is a decision, and its reason survives into the contract's
/// type. A basis the site left and a basis the host never issued are refused
/// for different reasons, and neither changes the site.
#[test]
fn a_stale_basis_and_an_unknown_basis_are_different_reasons_in_the_contracts_type() {
    let mut aperture = mount();
    let readme = site(README);
    let held = aperture.projection(readme).expect("projection").basis;
    aperture.committed(readme, held, b"first\n");

    let stale = aperture.propose_content(&proposal(readme, held, b"second\n"));
    let unknown = aperture.propose_content(&proposal(
        readme,
        FileBasisToken::from_bytes([7; 32]),
        b"second\n",
    ));

    assert_eq!(stale.receipt.decision, STALE);
    assert_eq!(
        unknown.receipt.decision,
        FileContentDecision::Obstructed {
            reason: FileObstructionReason::UnknownBasis
        }
    );
    assert_eq!(stale.receipt.previous_basis, held);
    assert_eq!(aperture.bytes(readme), b"first\n");
}

/// A site the mount does not hold is unresolved, for the runtime binding and
/// for the reference alike, and nothing is submitted for it.
#[test]
fn a_site_the_mount_does_not_hold_is_unresolved_and_nothing_is_submitted() {
    let mut aperture = mount();
    let readme = site(README);
    let held = aperture.projection(readme).expect("projection").basis;
    let absent = site("/no/such/file");

    let answer = aperture.propose_content(&proposal(absent, held, b"x"));

    assert_eq!(answer.refusal(), UNRESOLVED_SITE);
    assert_eq!(aperture.tick_now(readme), 0, "nothing was submitted");
    assert_eq!(aperture.resolve(absent), Err(FileBindingFailure::Missing));

    let (mut reference, _, reference_basis) = reference();
    assert_eq!(reference.resolve(absent), Err(FileBindingFailure::Missing));
    let receipt = reference
        .propose_content(proposal(absent, reference_basis, b"x"))
        .expect("decided");
    assert_eq!(receipt.decision, answer.receipt.decision);
}

/// The mount declares a binding for each of its files, and a host file site
/// reaches Echo only through one. Each site resolves to a causal site of its
/// own, and a reading names the causal site it is of, the coordinate it was
/// taken at, and the contract's optic law and aperture.
///
/// A commit to another site moves the coordinate. The reading taken after it
/// is another reading of the site, under the same law and aperture, and the
/// token read before it is still valid. Both sites go on resolving to the
/// causal sites they resolved to before the commits.
#[test]
fn the_mount_binds_each_site_and_a_reading_names_what_it_is_a_reading_of() {
    let mut aperture = mount();
    let (readme, main) = (site(README), site(MAIN));
    let readme_site = aperture.resolve(readme).expect("a binding");
    let main_site = aperture.resolve(main).expect("a binding");
    assert_ne!(readme_site, main_site);

    let before = aperture.projection(readme).expect("projection");
    let other = aperture.projection(main).expect("projection");
    assert_eq!(before.reading.causal_site, readme_site);
    assert_eq!(other.reading.causal_site, main_site);
    assert_eq!(before.reading.coordinate, other.reading.coordinate);
    for reading in [before.reading, other.reading] {
        assert_eq!(reading.law, FileOpticLaw::CONTENT);
        assert_eq!(reading.aperture, FileOpticAperture::WHOLE_SITE);
    }
    assert_eq!(aperture.projection(readme).expect("projection"), before);

    aperture.committed(main, other.basis, b"fn main() { run() }\n");
    let after = aperture.projection(readme).expect("projection");

    assert_eq!(after.reading.causal_site, readme_site);
    assert_ne!(after.reading.coordinate, before.reading.coordinate);
    assert_eq!(after.reading.law, FileOpticLaw::CONTENT);
    assert_eq!(after.reading.aperture, FileOpticAperture::WHOLE_SITE);
    assert_ne!(after.reading, before.reading);
    assert_eq!(after.bytes, before.bytes);
    aperture.committed(readme, before.basis, b"fresh\n");

    assert_eq!(aperture.resolve(readme), Ok(readme_site));
    assert_eq!(aperture.resolve(main), Ok(main_site));
    let written = aperture.projection(readme).expect("projection");
    assert_eq!(written.reading.causal_site, readme_site);
}

/// Equal bytes do not establish causal identity. Two files the mount holds
/// with identical bytes are two causal sites. Read at one coordinate, under
/// one law and one aperture, their readings differ in the causal site and
/// in nothing else, and a token for one is unknown for the other.
#[test]
fn two_files_holding_identical_bytes_are_two_causal_sites() {
    let mut aperture = RuntimeFileAperture::open(&[(README, b"same\n"), (NOTES, b"same\n")], None);
    let (readme, notes) = (site(README), site(NOTES));

    let one = aperture.projection(readme).expect("projection");
    let other = aperture.projection(notes).expect("projection");

    assert_eq!(one.bytes, other.bytes);
    assert_eq!(one.content_digest, other.content_digest);
    assert_eq!(one.reading.coordinate, other.reading.coordinate);
    assert_eq!(one.reading.law, other.reading.law);
    assert_eq!(one.reading.aperture, other.reading.aperture);
    assert_ne!(one.reading.causal_site, other.reading.causal_site);
    assert_ne!(one.reading, other.reading);
    assert_ne!(one.basis, other.basis);
    let crossed = aperture.propose_content(&proposal(notes, one.basis, b"other\n"));
    assert_eq!(crossed.refusal(), UNKNOWN_BASIS);
    assert_eq!(aperture.bytes(notes), b"same\n");
}

/// A host that caches the mount's readings is served one for the key it was
/// taken under and for no other. A reading cached before another site's
/// commit is not served after it, though the bytes are the same, because
/// nothing has shown the two readings to be equivalent. It is not served
/// for the other site either, whose bytes are the same too.
#[test]
fn a_reading_the_host_cached_is_not_served_at_another_coordinate_or_for_another_site() {
    let mut aperture = RuntimeFileAperture::open(
        &[
            (README, b"same\n"),
            (NOTES, b"same\n"),
            (MAIN, b"fn main() {}\n"),
        ],
        None,
    );
    let (readme, notes, main) = (site(README), site(NOTES), site(MAIN));
    let mut cache = FileReadingCache::default();

    let before = aperture.projection(readme).expect("projection");
    let other = aperture.projection(notes).expect("projection");
    assert_eq!(cache.insert(before.clone()), None);
    assert_eq!(cache.get(&before.reading), Some(&before));
    assert_eq!(cache.get(&other.reading), None);

    let main_read = aperture.projection(main).expect("projection");
    aperture.committed(main, main_read.basis, b"fn main() { run() }\n");
    let after = aperture.projection(readme).expect("projection");

    assert_eq!(after.bytes, before.bytes);
    assert_ne!(after.basis, before.basis);
    assert_eq!(cache.get(&after.reading), None);
    assert_eq!(cache.get(&before.reading), Some(&before));
}

/// Several tokens can be valid for one site at once. A site read before and
/// after another site's commit gets two different tokens for the same bytes,
/// and a save on either commits.
#[test]
fn tokens_read_at_different_coordinates_are_both_valid_for_an_unwritten_site() {
    let save_on = |later_token: bool| {
        let mut aperture = mount();
        let (readme, main) = (site(README), site(MAIN));
        let early = aperture.projection(readme).expect("projection");
        let main_read = aperture.projection(main).expect("projection");
        aperture.committed(main, main_read.basis, b"fn main() { run() }\n");
        let late = aperture.projection(readme).expect("projection");
        assert_eq!(early.bytes, late.bytes);
        assert_ne!(early.basis, late.basis);

        let chosen = if later_token { late.basis } else { early.basis };
        aperture.committed(readme, chosen, b"saved\n")
    };

    assert_eq!(save_on(false).origin_tick, 0);
    assert_eq!(save_on(true).origin_tick, 1);
}

/// A token is not minted anew for every read. Two reads at one coordinate
/// reissue the same token, so two writers that read there hold one token,
/// and the first save on it makes it stale for the other.
#[test]
fn a_read_at_the_same_coordinate_reissues_the_same_token() {
    let mut aperture = mount();
    let readme = site(README);
    let first = aperture.projection(readme).expect("projection").basis;
    let second = aperture.projection(readme).expect("projection").basis;
    assert_eq!(first, second);

    aperture.committed(readme, first, b"first\n");
    assert_eq!(
        aperture
            .propose_content(&proposal(readme, second, b"second\n"))
            .refusal(),
        BASIS_CHANGED
    );
}

/// Content above the 64 KiB input ceiling of an authored effect package
/// commits under the fixed operation.
#[test]
fn content_larger_than_the_authored_input_ceiling_commits() {
    let mut aperture = mount();
    let main = site(MAIN);
    let before = aperture.projection(main).expect("projection");
    let large: Vec<u8> = (0..300 * 1024_u32)
        .map(|index| u8::try_from(index % 251).expect("below 251"))
        .collect();

    aperture.committed(main, before.basis, &large);

    let after = aperture.projection(main).expect("projection");
    assert_eq!(after.byte_len, 300 * 1024);
    assert_eq!(after.content_digest, FileContentDigest::for_bytes(&large));
}

/// Settlement is durable. A fresh host on the same filesystem WAL holds the
/// saved bytes, still reports the outcome of the save, and keeps saving.
#[test]
fn a_fresh_host_on_the_same_wal_holds_the_saved_bytes_and_keeps_saving() {
    let dir = wal_dir("reopen");
    let files: [(&str, &[u8]); 2] = [(README, README_AT_GENESIS), (NOTES, b"notes\n")];
    let readme = site(README);

    let saved = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let before = aperture.projection(readme).expect("projection");
        aperture.committed(readme, before.basis, b"# saved before the restart\n")
    };

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    assert_eq!(fresh.outcome(&saved.submission), Retained::Committed(saved));
    let recovered = fresh.projection(readme).expect("projection");
    assert_eq!(recovered.bytes, b"# saved before the restart\n");
    let recovered_at = fresh.read_coordinate(recovered.basis);
    assert_eq!(recovered_at.commit_id(), saved.commit_id);
    assert_eq!(recovered_at.state_root(), saved.state_root_after);

    let next = fresh.committed(readme, recovered.basis, b"# saved after the restart\n");
    assert_eq!(next.state_root_before, saved.state_root_after);
    assert_eq!(fresh.bytes(readme), b"# saved after the restart\n");
}

/// After a restart a token is valid only on evidence the host can recover.
/// A token issued before the restart is unknown to a fresh host, which
/// submits nothing for it. Once the fresh host reads the site at the same
/// coordinate it reissues the identical token from the recovered history,
/// and a save on that token commits.
#[test]
fn a_token_from_before_a_restart_is_unknown_until_the_site_is_read_again() {
    let dir = wal_dir("reissue");
    let files: [(&str, &[u8]); 2] = [(README, README_AT_GENESIS), (NOTES, b"notes\n")];
    let (readme, notes) = (site(README), site(NOTES));

    let held = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let notes_read = aperture.projection(notes).expect("projection");
        aperture.committed(notes, notes_read.basis, b"more notes\n");
        aperture.projection(readme).expect("projection").basis
    };

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    let before = fresh.tick_now(notes);
    assert_eq!(
        fresh
            .propose_content(&proposal(readme, held, b"too early\n"))
            .refusal(),
        UNKNOWN_BASIS
    );
    assert_eq!(fresh.tick_now(notes), before, "nothing was submitted");

    let reissued = fresh.projection(readme).expect("projection").basis;
    assert_eq!(reissued, held, "the same coordinate yields the same token");
    fresh.committed(readme, held, b"saved after the restart\n");
    assert_eq!(fresh.bytes(readme), b"saved after the restart\n");
}

/// A token for a coordinate the site left before a restart cannot be
/// verified afterwards: the fresh host holds no read for it and its own read
/// issues a different token. The answer is unknown. It is never success, and
/// the host does not claim to know the token was once valid.
#[test]
fn a_token_the_site_left_before_a_restart_stays_unknown() {
    let dir = wal_dir("left");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let readme = site(README);

    let held = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let read = aperture.projection(readme).expect("projection").basis;
        aperture.committed(readme, read, b"changed\n");
        read
    };

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    let current = fresh.projection(readme).expect("projection").basis;
    assert_ne!(current, held);
    assert_eq!(
        fresh
            .propose_content(&proposal(readme, held, b"late\n"))
            .refusal(),
        UNKNOWN_BASIS
    );
    assert_eq!(fresh.bytes(readme), b"changed\n");
}

/// One live host owns a WAL directory. A second cannot open it, so two
/// processes share a worldline through its owner, never by opening the log
/// twice.
#[test]
fn a_second_live_host_cannot_open_the_same_wal() {
    let dir = wal_dir("lease");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let _owner = RuntimeFileAperture::open(&files, Some(&dir));

    let Err(refusal) = RuntimeFileAperture::try_open(&files, Some(&dir)).map(drop) else {
        panic!("a second live host opened the log");
    };
    assert!(
        refusal.contains("WriterEpochLeaseUnavailable"),
        "refused for the writer lease: {refusal}"
    );
}

/// The in-memory reference and the runtime binding give the same decision, in
/// the contract's type, for a fresh save and a stale one.
#[test]
fn the_reference_and_the_runtime_agree_on_a_fresh_and_a_stale_save() {
    let (mut reference, readme, reference_basis) = reference();
    let mut runtime = mount();
    let runtime_basis = runtime.projection(readme).expect("projection").basis;

    // A fresh save is committed by both, to the same bytes.
    let reference_receipt = reference
        .propose_content(proposal(readme, reference_basis, b"fresh\n"))
        .expect("decided");
    let runtime_receipt = runtime
        .propose_content(&proposal(readme, runtime_basis, b"fresh\n"))
        .receipt;
    let (
        FileContentDecision::Committed {
            projection: reference_after,
        },
        FileContentDecision::Committed {
            projection: runtime_after,
        },
    ) = (&reference_receipt.decision, &runtime_receipt.decision)
    else {
        panic!("both commit, got {reference_receipt:?} and {runtime_receipt:?}");
    };
    assert_eq!(reference_after.bytes, runtime_after.bytes);
    assert_eq!(reference_after.content_digest, runtime_after.content_digest);

    // The basis each handed out first is now stale for both, and each says
    // so as the same decision. Each receipt names the basis it refused.
    let reference_refusal = reference
        .propose_content(proposal(readme, reference_basis, b"stale\n"))
        .expect("decided");
    let runtime_refusal = runtime
        .propose_content(&proposal(readme, runtime_basis, b"stale\n"))
        .receipt;
    assert_eq!(reference_refusal.decision, STALE);
    assert_eq!(runtime_refusal.decision, reference_refusal.decision);
    assert_eq!(reference_refusal.previous_basis, reference_basis);
    assert_eq!(runtime_refusal.previous_basis, runtime_basis);
    assert_eq!(
        reference.projection(readme).expect("projection").bytes,
        b"fresh\n"
    );
    assert_eq!(runtime.bytes(readme), b"fresh\n");
}

/// What an implementation answers a request in contract version `version`
/// that it does not support.
fn unsupported(version: FileContractVersion) -> FileProposalError {
    FileProposalError::MalformedRequest(FileApertureError::UnsupportedContractVersion { version })
}

/// A request in a contract version an implementation does not support is a
/// malformed request, for the reference and for the binding alike. Both
/// support the current version and no other. Neither decides the request.
/// The binding submits nothing for it: a Tick run afterwards has nothing to
/// commit, so the site keeps its bytes and the worldline does not advance.
/// The same request in the current version is then decided by both.
#[test]
fn a_request_in_an_unsupported_contract_version_is_malformed_for_both() {
    for number in [0, 1, 2, u32::MAX] {
        let version = FileContractVersion::from_u32(number);
        assert_ne!(version, FileContractVersion::CURRENT);
        let (mut reference, readme, reference_basis) = reference();
        let mut runtime = mount();
        let runtime_basis = runtime.projection(readme).expect("projection").basis;
        let tick_before = runtime.tick_now(readme);

        let mut to_reference = proposal(readme, reference_basis, b"fresh\n");
        to_reference.contract_version = version;
        let mut to_runtime = proposal(readme, runtime_basis, b"fresh\n");
        to_runtime.contract_version = version;

        assert_eq!(
            reference.propose_content(to_reference.clone()),
            Err(unsupported(version))
        );
        assert_eq!(
            runtime.try_propose_content(&to_runtime),
            Err(unsupported(version))
        );
        assert_eq!(
            reference.projection(readme).expect("projection").bytes,
            README_AT_GENESIS
        );
        // Had the binding submitted the request, this Tick would commit it.
        runtime.tick();
        assert_eq!(runtime.bytes(readme), README_AT_GENESIS);
        assert_eq!(runtime.tick_now(readme), tick_before);

        to_reference.contract_version = FileContractVersion::CURRENT;
        to_runtime.contract_version = FileContractVersion::CURRENT;
        let reference_receipt = reference.propose_content(to_reference).expect("decided");
        let runtime_receipt = runtime
            .try_propose_content(&to_runtime)
            .expect("decided")
            .receipt;
        assert!(
            matches!(
                reference_receipt.decision,
                FileContentDecision::Committed { .. }
            ),
            "{reference_receipt:?}"
        );
        assert!(
            matches!(
                runtime_receipt.decision,
                FileContentDecision::Committed { .. }
            ),
            "{runtime_receipt:?}"
        );
    }
}

/// The binding reads the contract version before anything else in a request,
/// as the reference does. A request it would otherwise answer as an
/// unresolved site, an unknown basis, a policy denial or a stale basis is
/// malformed for its version.
#[test]
fn the_binding_reads_the_contract_version_before_anything_else() {
    let version = FileContractVersion::from_u32(2);
    let in_that_version = |mut request: FileContentProposal| {
        request.contract_version = version;
        request
    };
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;

    let absent_site = in_that_version(proposal(site("/no/such/file"), basis, b"x\n"));
    assert_eq!(
        runtime.try_propose_content(&absent_site),
        Err(unsupported(version))
    );
    let never_issued = in_that_version(proposal(
        readme,
        FileBasisToken::from_bytes([7; 32]),
        b"x\n",
    ));
    assert_eq!(
        runtime.try_propose_content(&never_issued),
        Err(unsupported(version))
    );
    let mut under_no_grant = in_that_version(proposal(readme, basis, b"x\n"));
    under_no_grant.capability = ungranted();
    assert_eq!(
        runtime.try_propose_content(&under_no_grant),
        Err(unsupported(version))
    );
    runtime.committed(readme, basis, b"fresh\n");
    let stale = in_that_version(proposal(readme, basis, b"x\n"));
    assert_eq!(
        runtime.try_propose_content(&stale),
        Err(unsupported(version))
    );
    assert_eq!(runtime.bytes(readme), b"fresh\n");
}

/// Authority comes from the capability a request names. The binding sends a
/// digest of that capability to Echo as the invocation's authority grant.
/// Echo applies its admission policy in the pass of the next Tick, not when
/// the Action is submitted, and there it refuses a grant the policy did not
/// admit. It retains the refusal and no outcome, and the worldline does not
/// advance, where an obstruction Echo evaluated advances it by one.
///
/// The contract's decision is a policy denial. The site keeps its bytes, and
/// the basis stays valid for a request under the granted capability.
#[test]
fn a_request_under_a_capability_the_host_did_not_grant_is_a_policy_denial() {
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;
    let tick_before = runtime.tick_now(readme);

    // Step by step. Submission alone refuses nothing.
    let mut request = proposal(readme, basis, b"fresh\n");
    request.capability = ungranted();
    let submission = runtime.submit(&request).expect("a submission");
    assert_eq!(runtime.admission_refusal(&submission), None);
    runtime.tick();
    assert_eq!(
        runtime.admission_refusal(&submission),
        Some(EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch)
    );
    assert_eq!(
        runtime.outcome(&submission),
        Retained::RefusedAtAdmission(
            EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch
        )
    );
    assert_eq!(runtime.tick_now(readme), tick_before);
    assert_eq!(runtime.bytes(readme), README_AT_GENESIS);

    // Through the contract's call. Other bytes make it another submission.
    let mut through_the_contract = proposal(readme, basis, b"other\n");
    through_the_contract.capability = ungranted();
    let refused = runtime.propose_content(&through_the_contract);
    assert_eq!(refused.refusal(), POLICY_DENIED);
    assert_eq!(runtime.bytes(readme), README_AT_GENESIS);
    assert_eq!(runtime.tick_now(readme), tick_before);

    runtime.committed(readme, basis, b"fresh\n");
    assert_eq!(runtime.bytes(readme), b"fresh\n");
}

/// Once a request reaches the runtime, its admission policy is applied before
/// the runtime evaluates the basis. A stale basis under a capability the host
/// did not grant is therefore answered with the policy denial and not as a
/// stale basis. The same request under the granted capability is answered as
/// stale, so the basis was stale and the denial did not say so.
///
/// What the binding answers before a request reaches the runtime is in
/// `characterization.rs`: there it tells such a caller more than the
/// contract allows.
#[test]
fn a_stale_basis_under_a_capability_the_host_did_not_grant_is_a_policy_denial() {
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;
    runtime.committed(readme, basis, b"fresh\n");

    let mut under_no_grant = proposal(readme, basis, b"x\n");
    under_no_grant.capability = ungranted();
    assert_eq!(
        runtime.propose_content(&under_no_grant).refusal(),
        POLICY_DENIED
    );

    let under_the_grant = proposal(readme, basis, b"x\n");
    assert_eq!(
        runtime.propose_content(&under_the_grant).refusal(),
        BASIS_CHANGED
    );
    assert_eq!(runtime.bytes(readme), b"fresh\n");
}

/// A capability reference can be enough to act under, and Echo treats an
/// authority grant as an identity it may print and keep. So the binding does
/// not hand Echo the capability. It sends a digest of the capability as the
/// invocation's authority grant, and the receipt Echo retains for a commit
/// names that digest and does not hold the capability's bytes.
#[test]
fn the_receipt_echo_retains_names_a_capability_without_holding_its_bytes() {
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;
    let request = proposal(readme, basis, b"fresh\n");

    let saved = runtime
        .propose_content(&request)
        .evidence()
        .expect("a commit");

    let retained = runtime.retained_text(&saved.submission);
    let held = format!("{:?}", request.capability.as_bytes());
    assert!(!retained.contains(&held), "{retained}");
    let named = format!(
        "authority_grant_identity: {:?}",
        authority_grant(request.capability)
    );
    assert!(retained.contains(&named), "{retained}");
}

/// The Tick a request runs is one scheduler pass over the whole host. A
/// request refused as a policy denial changes nothing of its own, and its
/// pass still settles a save another writer had submitted and left pending.
#[test]
fn the_tick_of_a_refused_request_settles_a_save_that_was_pending() {
    let mut runtime = mount();
    let (readme, main) = (site(README), site(MAIN));
    let readme_basis = runtime.projection(readme).expect("projection").basis;
    let main_basis = runtime.projection(main).expect("projection").basis;
    let tick_before = runtime.tick_now(main);
    let pending = runtime
        .submit(&proposal(main, main_basis, b"fn main() { run() }\n"))
        .expect("a submission");

    let mut refused = proposal(readme, readme_basis, b"fresh\n");
    refused.capability = ungranted();
    assert_eq!(runtime.propose_content(&refused).refusal(), POLICY_DENIED);

    assert!(
        matches!(runtime.outcome(&pending), Retained::Committed(_)),
        "{:?}",
        runtime.outcome(&pending)
    );
    assert_eq!(runtime.bytes(main), b"fn main() { run() }\n");
    assert_eq!(runtime.bytes(readme), README_AT_GENESIS);
    assert_eq!(runtime.tick_now(main), tick_before + 1);
}

/// Echo writes a submission to its log before its admission policy reads it.
/// The log therefore holds what the binding sent for a request Echo went on
/// to refuse, the proposed bytes included, as it does for a request Echo
/// committed. It holds neither request's capability.
#[test]
fn echos_log_holds_a_refused_requests_bytes_and_no_capability() {
    let dir = wal_dir("capability");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let readme = site(README);
    let mut runtime = RuntimeFileAperture::open(&files, Some(&dir));
    let basis = runtime.projection(readme).expect("projection").basis;

    let mut refused = proposal(readme, basis, b"proposed under no grant\n");
    refused.capability = ungranted();
    assert_eq!(runtime.propose_content(&refused).refusal(), POLICY_DENIED);
    let committed = proposal(readme, basis, b"saved under the grant\n");
    let under = committed.capability;
    assert!(runtime.propose_content(&committed).evidence().is_some());
    drop(runtime);

    assert!(log_holds(&dir, b"saved under the grant\n"));
    assert!(log_holds(&dir, b"proposed under no grant\n"));
    assert!(log_holds(&dir, &authority_grant(under)));
    assert!(log_holds(&dir, &authority_grant(ungranted())));
    assert!(!log_holds(&dir, under.as_bytes()));
    assert!(!log_holds(&dir, ungranted().as_bytes()));
}

/// Whether `haystack` holds `needle` as one run of bytes.
fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// A submission ID no host here was given.
const NEVER_SUBMITTED: [u8; 32] = [0xEE; 32];

/// Echo keeps the request of a save it did not commit, and returns it. For a
/// save it obstructed on a basis the site left, and for one its admission
/// policy refused, the envelope Echo witnessed holds the canonical bytes of
/// the invocation, and the proposed bytes are in them. A fresh host on the
/// same log returns the same bytes for both, so they outlive the host that
/// refused the saves, and after a Tick of its own it still reports both
/// saves as not committed. Echo returns nothing for a submission it never
/// saw, before the restart or after it.
///
/// What comes back is the whole invocation. Echo decodes it, and this test
/// finds the proposed bytes as a run of bytes inside the canonical encoding.
/// The decoded invocation does not carry them as application input, which
/// is asserted. That it has no accessor for them is read from `warp-core`'s
/// source and is not something a test here would notice changing. Its
/// `Debug` output does print them. A host that wanted them back would have
/// to read the encoding itself.
#[test]
fn echo_returns_the_request_of_a_save_it_did_not_commit_before_and_after_a_restart() {
    let dir = wal_dir("uncommitted-requests");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let readme = site(README);
    let (stale_bytes, denied_bytes) = (
        b"proposed on a basis the site left\n".as_slice(),
        b"proposed under no grant\n".as_slice(),
    );

    let (obstructed, denied, kept, granted) = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let left = aperture.projection(readme).expect("projection").basis;
        let saved = aperture.committed(readme, left, b"saved first\n");
        // Echo returns the request of a save that committed too, so a
        // returned request is no sign of a save that failed.
        let kept_saved = aperture
            .retained_invocation(&saved.submission)
            .expect("Echo returns the committed request");
        assert!(holds(&kept_saved, b"saved first\n"));

        let on_a_stale_basis = proposal(readme, left, stale_bytes);
        let granted = on_a_stale_basis.capability;
        let obstructed = aperture.submit(&on_a_stale_basis).expect("a submission");
        // Echo returns a request that is still waiting for its Tick as well.
        assert!(aperture.retained_invocation(&obstructed).is_some());
        aperture.tick();
        assert_eq!(
            aperture.outcome(&obstructed),
            Retained::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
        );

        let current = aperture.projection(readme).expect("projection").basis;
        let mut request = proposal(readme, current, denied_bytes);
        request.capability = ungranted();
        let denied = aperture.submit(&request).expect("a submission");
        aperture.tick();
        assert_eq!(
            aperture.outcome(&denied),
            Retained::RefusedAtAdmission(
                EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch
            )
        );

        assert_eq!(aperture.retained_invocation(&NEVER_SUBMITTED), None);
        let kept = [obstructed, denied].map(|submission| aperture.retained_invocation(&submission));
        (obstructed, denied, kept, granted)
    };
    let [kept_obstructed, kept_denied] = kept;
    let kept_obstructed = kept_obstructed.expect("Echo returns the obstructed request");
    let kept_denied = kept_denied.expect("Echo returns the refused request");
    assert!(holds(&kept_obstructed, stale_bytes));
    assert!(holds(&kept_denied, denied_bytes));
    assert!(!holds(&kept_obstructed, denied_bytes));
    assert!(!holds(&kept_denied, stale_bytes));

    // Each is the request that was made, and not only bytes that decode: it
    // names the grant its save was made under. It carries the proposed bytes
    // in the invocation itself and not as application input.
    for (kept, capability) in [(&kept_obstructed, granted), (&kept_denied, ungranted())] {
        let invocation = EchoOperationInvocation::from_canonical_bytes(kept).expect("it decodes");
        assert_eq!(&invocation.to_canonical_bytes().expect("it encodes"), kept);
        assert_eq!(
            invocation.authority_grant_identity(),
            authority_grant(capability)
        );
        assert_eq!(invocation.application_input_bytes(), None);
    }

    // A fresh host returns the same requests. Returning a request says
    // nothing about its outcome, since Echo returns one for a save that
    // committed and for one still waiting for its Tick. So the fresh host
    // runs a Tick, and neither save has committed after it.
    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    assert_eq!(
        fresh.retained_invocation(&obstructed),
        Some(kept_obstructed)
    );
    assert_eq!(fresh.retained_invocation(&denied), Some(kept_denied));
    assert_eq!(fresh.retained_invocation(&NEVER_SUBMITTED), None);
    fresh.tick();
    assert_eq!(
        fresh.outcome(&obstructed),
        Retained::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
    assert_eq!(
        fresh.outcome(&denied),
        Retained::RefusedAtAdmission(
            EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch
        )
    );
    assert_eq!(fresh.bytes(readme), b"saved first\n");
}

/// A committed save's receipt holds the runtime's identifiers for it. They
/// are checked against the coordinate a read is taken at before the save and
/// after it, and against the outcome Echo retained, so the receipt is not
/// compared with itself.
#[test]
fn a_committed_receipt_holds_the_runtimes_submission_commit_state_roots_and_tick() {
    let mut runtime = mount();
    let readme = site(README);
    let before = runtime.projection(readme).expect("projection");
    let from = runtime.read_coordinate(before.basis);
    let request = proposal(readme, before.basis, b"fresh\n");

    let answer = runtime.propose_content(&request);

    let after = runtime.projection(readme).expect("projection");
    let to = runtime.read_coordinate(after.basis);
    let retained = answer.evidence().expect("a commit");
    let receipt = answer.receipt;
    let held = receipt.runtime;
    assert_eq!(
        held.submission,
        FileEvidence::Available(FileSubmissionId::from_bytes(retained.submission))
    );
    assert_eq!(
        held.commit,
        FileEvidence::Available(FileCommitId::from_bytes(to.commit_id()))
    );
    assert_eq!(
        held.state_root_before,
        FileEvidence::Available(FileStateRoot::from_bytes(from.state_root()))
    );
    assert_eq!(
        held.state_root_after,
        FileEvidence::Available(FileStateRoot::from_bytes(to.state_root()))
    );
    assert_ne!(held.state_root_before, held.state_root_after);
    assert_eq!(
        held.tick,
        FileEvidence::Available(FileSettlementTick::from_u64(to.worldline_tick().as_u64()))
    );
    let reference = held.reference.available().expect("a reference");
    assert!(
        runtime
            .retained_text(&retained.submission)
            .contains(&format!("receipt_digest: {:?}", reference.as_bytes())),
        "the reference names the receipt Echo retained"
    );

    assert_eq!(receipt.operation_id, request.operation_id);
    assert_eq!(
        receipt.input_digest,
        FileContentDigest::for_bytes(b"fresh\n")
    );
    assert_eq!(
        receipt.result_digest(),
        FileEvidence::Available(after.content_digest)
    );
    assert_eq!(
        receipt.updated_basis(),
        FileEvidence::Available(after.basis)
    );
    assert!(receipt.settled_revision.available().is_some());
    // A read's coordinate is not the site's revision, and Echo does not say
    // which commit last wrote the site. The binding does not guess.
    assert_eq!(
        receipt.prior_revision.gap(),
        Some(FileEvidenceGap::NotReported)
    );
}

/// The runtime evaluates a stale save and a footprint rival inside a Tick, so
/// the receipt of each names the submission, that Tick and its commit. The
/// commit records the refusal. The receipt has no result.
#[test]
fn a_receipt_the_runtime_refused_in_a_tick_names_that_tick() {
    let mut runtime = mount();
    let readme = site(README);
    let held = runtime.projection(readme).expect("projection").basis;
    runtime.committed(readme, held, b"won\n");
    let stale = runtime.propose_content(&proposal(readme, held, b"lost\n"));
    assert_eq!(stale.refusal(), BASIS_CHANGED);
    let after = runtime.projection(readme).expect("projection").basis;
    let at = runtime.read_coordinate(after);
    let submission = stale.receipt.runtime.submission;
    let submission = submission.available().expect("a submission").as_bytes();
    let reference = stale.receipt.runtime.reference;
    let reference = reference.available().expect("a reference").as_bytes();
    assert!(
        runtime
            .retained_text(submission)
            .contains(&format!("tick_receipt_digest: {reference:?}")),
        "the reference names the receipt of the Tick that refused the save"
    );
    assert_ne!(reference, &at.commit_id());

    let (first, rival) = ((b"first\n".as_slice(), 1), (b"rival\n".as_slice(), 2));
    let (one, _) = same_tick_rivals(first, rival);
    let (other, _) = same_tick_rivals(rival, first);
    let rival = if one.refusal().is_some() { one } else { other };
    assert_eq!(rival.refusal(), FOOTPRINT_CONFLICT);

    assert_eq!(
        stale.receipt.runtime.commit,
        FileEvidence::Available(FileCommitId::from_bytes(at.commit_id()))
    );
    assert_eq!(
        stale.receipt.runtime.tick,
        FileEvidence::Available(FileSettlementTick::from_u64(at.worldline_tick().as_u64()))
    );
    assert_eq!(
        rival.receipt.runtime.tick,
        FileEvidence::Available(FileSettlementTick::from_u64(1))
    );
    for receipt in [stale.receipt, rival.receipt] {
        let evidence = receipt.runtime;
        assert!(evidence.submission.available().is_some());
        assert!(evidence.commit.available().is_some());
        assert!(evidence.reference.available().is_some());
        // Echo's record of a refusal does not carry the Tick's state roots.
        assert_eq!(
            evidence.state_root_before.gap(),
            Some(FileEvidenceGap::NotReported)
        );
        assert_eq!(
            evidence.state_root_after.gap(),
            Some(FileEvidenceGap::NotReported)
        );
        assert_eq!(
            receipt.result_digest().gap(),
            Some(FileEvidenceGap::Refused)
        );
        assert_eq!(
            receipt.updated_basis().gap(),
            Some(FileEvidenceGap::Refused)
        );
        assert_eq!(
            receipt.settled_revision.gap(),
            Some(FileEvidenceGap::Refused)
        );
    }
}

/// A receipt never fills in an identifier the runtime did not give. A
/// proposal the binding answered itself was not submitted, and its receipt
/// says so for every identifier. One the admission policy refused was
/// submitted and never evaluated, so it has a submission and no commit,
/// state root or tick.
#[test]
fn a_receipt_says_what_the_runtime_did_not_supply() {
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;

    let unresolved = runtime.propose_content(&proposal(site("/no/such/file"), basis, b"x"));
    let unknown =
        runtime.propose_content(&proposal(readme, FileBasisToken::from_bytes([7; 32]), b"x"));
    for receipt in [unresolved.receipt, unknown.receipt] {
        assert_eq!(
            receipt.runtime,
            FileRuntimeEvidence::unavailable(FileEvidenceGap::NotSubmitted)
        );
    }

    let mut under_no_grant = proposal(readme, basis, b"x");
    under_no_grant.capability = ungranted();
    let denied = runtime.propose_content(&under_no_grant);
    assert_eq!(denied.refusal(), POLICY_DENIED);
    let evidence = denied.receipt.runtime;
    assert!(evidence.submission.available().is_some());
    assert_eq!(evidence.reference.gap(), Some(FileEvidenceGap::NotReported));
    let refused = Some(FileEvidenceGap::Refused);
    assert_eq!(evidence.commit.gap(), refused);
    assert_eq!(evidence.state_root_before.gap(), refused);
    assert_eq!(evidence.state_root_after.gap(), refused);
    assert_eq!(evidence.tick.gap(), refused);
}

/// A retry of a save that committed gets that save's receipt, field for
/// field, after another writer has replaced the content. The projection in
/// it is of the commit the receipt names and not of what the site holds now.
/// The updated basis is therefore stale, and a save on it does not overwrite
/// the other writer.
#[test]
fn a_retried_commit_gets_the_receipt_of_its_own_commit() {
    let mut runtime = mount();
    let readme = site(README);
    let read = runtime.projection(readme).expect("projection").basis;
    let request = proposal(readme, read, b"changed\n");
    let first = runtime.propose_content(&request);
    let next = runtime.projection(readme).expect("projection").basis;
    runtime.committed(readme, next, b"replaced\n");

    let retried = runtime.propose_content(&request);

    assert_eq!(retried, first);
    assert_eq!(
        retried.receipt.result_digest(),
        FileEvidence::Available(FileContentDigest::for_bytes(b"changed\n"))
    );
    let FileEvidence::Available(updated) = retried.receipt.updated_basis() else {
        panic!("an updated basis, got {retried:?}");
    };
    assert_eq!(
        runtime
            .propose_content(&proposal(readme, updated, b"lost\n"))
            .refusal(),
        BASIS_CHANGED
    );
    assert_eq!(runtime.bytes(readme), b"replaced\n");
}

/// A settled revision names one site's content after one commit. Two sites
/// written by one commit are at two revisions, and so is one site after two
/// commits, also when it is back at the same bytes.
#[test]
fn a_settled_revision_names_one_site_after_one_commit() {
    let mut runtime = mount();
    let (readme, main) = (site(README), site(MAIN));
    let readme_read = runtime.projection(readme).expect("projection").basis;
    let main_read = runtime.projection(main).expect("projection").basis;
    let to_main = proposal(main, main_read, b"same\n");
    runtime.submit(&to_main).expect("submitted");
    let one = runtime.propose_content(&proposal(readme, readme_read, b"same\n"));
    let beside = runtime.propose_content(&to_main);
    assert_eq!(one.receipt.runtime.commit, beside.receipt.runtime.commit);

    let mut save = |bytes: &[u8]| {
        let basis = runtime.projection(readme).expect("projection").basis;
        runtime.propose_content(&proposal(readme, basis, bytes))
    };
    let away = save(b"away\n");
    let back = save(b"same\n");
    assert_eq!(back.receipt.result_digest(), one.receipt.result_digest());

    let revisions: std::collections::BTreeSet<_> = [&one, &beside, &away, &back]
        .map(|answer| {
            *answer
                .receipt
                .settled_revision
                .available()
                .expect("a settled revision")
        })
        .into();
    assert_eq!(revisions.len(), 4);
}

/// The state root before a save is the one its Tick started from. Another
/// site's commit between the writer's read and its save moves that root.
#[test]
fn a_receipts_first_state_root_is_the_ticks_and_not_the_reads() {
    let mut runtime = mount();
    let (readme, main) = (site(README), site(MAIN));
    let read = runtime.projection(readme).expect("projection").basis;
    let main_read = runtime.projection(main).expect("projection").basis;
    let between = runtime.committed(main, main_read, b"fn main() { run() }\n");
    assert_ne!(
        runtime.read_coordinate(read).state_root(),
        between.state_root_after
    );

    let saved = runtime.propose_content(&proposal(readme, read, b"fresh\n"));

    assert_eq!(
        saved.receipt.runtime.state_root_before,
        FileEvidence::Available(FileStateRoot::from_bytes(between.state_root_after))
    );
}
