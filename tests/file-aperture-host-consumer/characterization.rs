// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Where today's Echo, or this test binding, disagrees with the intended
//! file-aperture contract.
//!
//! These tests pass while a disagreement exists. Each one says what the
//! contract intends and pins what happens instead. There are two. They follow
//! the owner's rulings on flyingrobots/echo#1752 and are disagreements in this
//! binding. The Echo-owned binding, `echo-file-aperture-runtime`, has neither.
//! When the runtime or the binding changes, the test for a
//! disagreement fails. It is then rewritten as a conformance test or
//! deleted. It is never adjusted to keep passing.

use echo_file_aperture::{
    FileApertureError, FileBasisToken, FileContentDecision, FileContentProposal,
    FileObstructionReason, FileProposalError,
};

use crate::support::{
    mount, proposal, site, ungranted, wal_dir, RuntimeFileAperture, NOTES, POLICY_DENIED, README,
    README_AT_GENESIS, UNKNOWN_BASIS, UNRESOLVED_SITE,
};

/// Intended, in the owner's words of 2026-12-22, quoted in full on
/// flyingrobots/echo#1752: "A caller without the necessary authority receives
/// a denial without learning whether the requested resource exists." The
/// binding may do its own work in any order. What the caller observes must
/// respect the authority boundary.
///
/// This witness answers two things itself, before the runtime sees a
/// request: a site the mount does not hold, and a token it retained no read
/// of that site under. The second covers a token nobody issued and a token
/// issued for another site alike. It gives those answers to a request under
/// a capability the host did not grant as well. So the receipts such a
/// caller is handed name three different reasons, and from them it learns
/// which host file sites the mount binds and which tokens belong to a read
/// of which site. Only a request the binding can submit reaches the
/// runtime's admission policy.
///
/// It also looks up the operation ID before the policy is asked. A caller
/// under a capability the host did not grant, that names an operation
/// somebody else submitted, is told the ID was used and is not denied.
///
/// This one is in the binding and not in the runtime. The Echo-owned binding
/// asks for authority first and does not have it for proposals.
///
/// The caller here got its tokens from a read, and a read names no
/// capability at all. That is a second way the rule is not kept, it is not
/// a matter of the order of answers, and no test pins it: the contract's
/// topic records it under "Capability or session" and the rule for it under
/// "Authority to read".
#[test]
fn the_binding_answers_a_missing_site_token_or_used_id_before_the_runtime_sees_the_capability() {
    let under_no_grant = |mut request: FileContentProposal| {
        request.capability = ungranted();
        request
    };
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;
    let read_of_notes = runtime.projection(site(NOTES)).expect("projection").basis;

    let absent_site = under_no_grant(proposal(site("/no/such/file"), basis, b"x\n"));
    let for_the_site = runtime.propose_content(&absent_site);
    assert_eq!(for_the_site.refusal(), UNRESOLVED_SITE);

    let nobody_issued = under_no_grant(proposal(
        readme,
        FileBasisToken::from_bytes([7; 32]),
        b"x\n",
    ));
    let for_no_token = runtime.propose_content(&nobody_issued);
    assert_eq!(for_no_token.refusal(), UNKNOWN_BASIS);

    let issued_for_notes = under_no_grant(proposal(readme, read_of_notes, b"x\n"));
    let for_another_sites_token = runtime.propose_content(&issued_for_notes);
    assert_eq!(for_another_sites_token.refusal(), UNKNOWN_BASIS);

    // A bound site and a token of a read of it, under the same capability.
    // The policy refuses this one, though in a receipt: see the next test.
    let bound_and_read = under_no_grant(proposal(readme, basis, b"x\n"));
    let denied = runtime.propose_content(&bound_and_read);
    assert_eq!(denied.refusal(), POLICY_DENIED);

    // What the caller is handed is the receipt. The four receipts name three
    // reasons, and that the caller can tell them apart is the disclosure.
    let told = [
        &for_the_site,
        &for_no_token,
        &for_another_sites_token,
        &denied,
    ]
    .map(|answer| answer.receipt.decision.obstruction());
    assert_eq!(
        told,
        [
            Some(FileObstructionReason::UnresolvedSite),
            Some(FileObstructionReason::UnknownBasis),
            Some(FileObstructionReason::UnknownBasis),
            Some(FileObstructionReason::PolicyDenied),
        ]
    );
    assert_eq!(runtime.bytes(readme), README_AT_GENESIS);

    let granted = proposal(readme, basis, b"y\n");
    runtime.propose_content(&granted);
    let operation_id = granted.operation_id;
    assert_eq!(
        runtime.try_propose_content(&under_no_grant(granted)),
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused { operation_id }
        ))
    );
}

/// Intended, in the owner's words of 2026-12-23: "A denial is stable within
/// its authority context and cannot reserve, consume, acknowledge or advance
/// another caller's operation sequence."
///
/// The contract's answer is `FileProposalError::Denied`, which has no receipt.
///
/// This binding submits a proposal before anybody has read its capability,
/// so the runtime records the refusal under the operation ID it names, and
/// the caller gets it in a receipt, as `Obstructed` for `PolicyDenied`. The
/// owner of that ID can then not use it for its own save.
///
/// The Echo-owned binding asks the policy first and submits nothing.
#[test]
fn a_denied_proposal_takes_the_operation_id_it_names() {
    let mut runtime = mount();
    let readme = site(README);
    let basis = runtime.projection(readme).expect("projection").basis;
    let mine = proposal(readme, basis, b"mine\n");
    let mut theirs = proposal(readme, basis, b"theirs\n");
    theirs.operation_id = mine.operation_id;
    theirs.capability = ungranted();

    assert_eq!(runtime.propose_content(&theirs).refusal(), POLICY_DENIED);
    assert_eq!(
        runtime.try_propose_content(&mine),
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: mine.operation_id
            }
        ))
    );
    assert_eq!(runtime.bytes(readme), README_AT_GENESIS);

    // The save itself is a good one: under a free ID it commits.
    let under_a_free_id = proposal(readme, basis, b"mine\n");
    assert!(matches!(
        runtime.propose_content(&under_a_free_id).receipt.decision,
        FileContentDecision::Committed { .. }
    ));
}

/// The first disagreement holds after a restart too. A fresh host finds the
/// used ID in Echo's log, so it tells a caller without authority of the reuse,
/// where the contract denies it.
#[test]
fn a_fresh_host_tells_a_caller_without_authority_that_an_id_was_used() {
    let dir = wal_dir("ungranted-reuse");
    let files: [(&str, &[u8]); 1] = [(README, README_AT_GENESIS)];
    let mut runtime = RuntimeFileAperture::open(&files, Some(&dir));
    let basis = runtime.projection(site(README)).expect("projection").basis;
    let request = proposal(site(README), basis, b"changed\n");
    let first = runtime.propose_content(&request);
    drop(runtime);

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    let mut other = request.clone();
    other.capability = ungranted();
    assert_eq!(
        fresh.try_propose_content(&other),
        Err(FileProposalError::MalformedRequest(
            FileApertureError::OperationIdReused {
                operation_id: request.operation_id
            }
        ))
    );
    assert_eq!(fresh.propose_content(&request), first);
    assert_eq!(fresh.tick_now(site(README)), 1, "no history was added");
}
