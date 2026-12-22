// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Where today's Echo, or this test binding, disagrees with the intended
//! file-aperture contract.
//!
//! These tests pass while a disagreement exists. Each one says what the
//! contract intends and pins what happens instead. The first two follow the
//! owner's ruling on flyingrobots/echo#719 and are disagreements in the
//! runtime. The third follows the ruling quoted on flyingrobots/echo#1752
//! and is a disagreement in this binding. When the runtime or the binding
//! changes, the test for that disagreement fails. It is then rewritten as a
//! conformance test or deleted. It is never adjusted to keep passing.

use echo_file_aperture::{
    FileBasisToken, FileContentDecision, FileContentProposal, FileObstructionReason,
};

use crate::support::{
    mount, proposal, reference, site, ungranted, Retained, BASIS_CHANGED, NOTES, POLICY_DENIED,
    README, README_AT_GENESIS, UNKNOWN_BASIS, UNRESOLVED_SITE,
};

/// Intended: a valid proposal whose bytes equal the current content is
/// `Unchanged`, and it leaves a competing writer's valid basis valid.
///
/// The reference does that. The runtime commits the proposal as a Tick whose
/// state root does not move, and counts the site as written: the binding
/// answers `Committed`, and the competing writer's basis is then stale.
/// Closing this needs a runtime change, not a comparison in the binding
/// before it submits.
#[test]
fn a_valid_identical_write_commits_and_stales_a_competing_basis() {
    let (mut reference, readme, reference_basis) = reference();
    let unchanged = reference
        .propose_content(proposal(readme, reference_basis, README_AT_GENESIS))
        .expect("decided");
    let FileContentDecision::Unchanged { projection } = &unchanged.decision else {
        panic!("the reference answers Unchanged, got {unchanged:?}");
    };
    assert_eq!(projection.basis, reference_basis);
    let edited = reference
        .propose_content(proposal(readme, reference_basis, b"edited\n"))
        .expect("decided");
    assert!(
        matches!(edited.decision, FileContentDecision::Committed { .. }),
        "the reference still accepts the basis: {edited:?}"
    );

    let mut runtime = mount();
    let writer = runtime.projection(readme).expect("projection");
    let identical = runtime.propose_content(&proposal(readme, writer.basis, README_AT_GENESIS));
    assert!(
        matches!(
            identical.receipt.decision,
            FileContentDecision::Committed { .. }
        ),
        "the binding reports the runtime's commit: {identical:?}"
    );
    let evidence = identical.evidence().expect("the runtime's commit facts");
    assert_eq!(evidence.state_root_after, evidence.state_root_before);
    assert_eq!(evidence.tick_after, 1, "a Tick was committed all the same");

    // The competing writer read at the same coordinate and holds the same
    // token. The runtime now refuses it.
    assert_eq!(
        runtime
            .propose_content(&proposal(readme, writer.basis, b"edited\n"))
            .refusal(),
        BASIS_CHANGED
    );
}

/// Intended: two logical operations are two operations, and every staged
/// proposal on a stale basis is obstructed, including one whose bytes equal
/// the current content.
///
/// The reference does that. Each proposal carries an operation ID its caller
/// issued, and the reference tells the two writers apart by it.
///
/// The runtime identifies a submission by the bytes of its envelope, and
/// the binding puts no operation ID in the envelope. A writer that read at
/// the same coordinate as a save that already committed, and proposes the
/// same bytes under an operation ID of its own, sends the same submission.
/// Echo runs nothing and answers with the earlier save's receipt. The second
/// writer's basis was stale and it is told `Committed`, with a receipt for a
/// commit it did not cause. It is told so even after a third writer has
/// replaced those bytes, when the site no longer holds what it proposed.
/// Closing this needs the runtime to identify a submission by its operation
/// ID, flyingrobots/echo#1750.
#[test]
fn an_identical_proposal_on_a_stale_basis_is_answered_with_the_earlier_commit() {
    let (mut reference, reference_site, reference_basis) = reference();
    let first = proposal(reference_site, reference_basis, b"changed\n");
    let second = proposal(reference_site, reference_basis, b"changed\n");
    assert_ne!(
        second.operation_id, first.operation_id,
        "the second writer's proposal is another operation"
    );
    let told_first = reference.propose_content(first).expect("decided");
    let told_second = reference.propose_content(second).expect("decided");
    assert!(
        matches!(told_first.decision, FileContentDecision::Committed { .. }),
        "the reference commits the first writer: {told_first:?}"
    );
    assert_eq!(
        told_second.decision.obstruction(),
        Some(FileObstructionReason::StaleBasis),
        "the reference refuses the second writer: {told_second:?}"
    );

    let mut aperture = mount();
    let readme = site(README);
    let held = aperture.projection(readme).expect("projection").basis;
    let first = proposal(readme, held, b"changed\n");
    let answer = aperture.propose_content(&first);
    let saved = answer
        .evidence()
        .unwrap_or_else(|| panic!("a commit, got {answer:?}"));

    let again = proposal(readme, held, b"changed\n");
    assert_ne!(
        again.operation_id, first.operation_id,
        "the second writer's proposal is another operation"
    );
    assert_eq!(
        aperture.submit(&again),
        Some(saved.submission),
        "the same bytes are the same submission"
    );
    let told = aperture.propose_content(&again);
    assert!(matches!(
        told.receipt.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(told.retained, Some(Retained::Committed(saved)));
    assert_eq!(
        aperture.tick_now(readme),
        saved.tick_after,
        "no history was recorded for the second writer"
    );

    // A third writer replaces the bytes. The stale writer is still told its
    // save committed, and the site does not hold what it proposed.
    let next = aperture.projection(readme).expect("projection").basis;
    aperture.committed(readme, next, b"replaced\n");
    let told = aperture.propose_content(&again);
    assert!(matches!(
        told.receipt.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(told.retained, Some(Retained::Committed(saved)));
    assert_eq!(aperture.bytes(readme), b"replaced\n");
}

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
/// This one is in the binding and not in the runtime. Closing it for
/// proposals belongs to the Echo-owned binding, flyingrobots/echo#1752.
///
/// The caller here got its tokens from a read, and a read names no
/// capability at all. That is a second way the rule is not kept, it is not
/// a matter of the order of answers, and no test pins it: the contract's
/// topic records it under "Capability or session" and the rule for it under
/// "Authority to read".
#[test]
fn the_binding_answers_a_missing_site_or_token_before_the_runtime_sees_the_capability() {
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

    // A bound site and a token of a read of it, under the same capability:
    // the only answer here that the contract intends.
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
}
