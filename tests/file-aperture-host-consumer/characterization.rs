// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Where today's Echo disagrees with the intended file-aperture contract.
//!
//! These tests pass while a disagreement exists. Each one says what the
//! contract intends, per the owner's ruling on flyingrobots/echo#719, and
//! pins what happens instead. When the runtime or the contract's types
//! change, the test for that disagreement fails. It is then rewritten as a
//! conformance test or deleted. It is never adjusted to keep passing.

use echo_file_aperture::{ContentAdmissionPosture, FileApertureError, FileBasisToken};
use warp_core::EchoOperationObstructionKindV1;

use crate::support::{mount, proposal, reference, site, Decided, README, README_AT_GENESIS};

/// Intended: a valid proposal whose bytes equal the current content is
/// `Unchanged`, and it leaves a competing writer's valid basis valid.
///
/// The reference does that. The runtime commits the proposal as a Tick whose
/// state root does not move, and counts the site as written: the competing
/// writer's basis is then stale. Closing this needs a runtime change, not a
/// comparison in the binding before it submits.
#[test]
fn a_valid_identical_write_commits_and_stales_a_competing_basis() {
    let (mut reference, readme, reference_basis) = reference();
    let unchanged = reference
        .propose_content(proposal(readme, reference_basis, README_AT_GENESIS))
        .expect("admitted");
    assert_eq!(unchanged.posture, ContentAdmissionPosture::Unchanged);
    assert_eq!(unchanged.projection.basis, reference_basis);
    reference
        .propose_content(proposal(readme, reference_basis, b"edited\n"))
        .expect("the reference still accepts the basis");

    let mut runtime = mount();
    let writer = runtime.projection(readme).expect("projection");
    let evidence = runtime.committed(readme, writer.basis, README_AT_GENESIS);
    assert_eq!(evidence.state_root_after, evidence.state_root_before);
    assert_eq!(evidence.tick_after, 1, "a Tick was committed all the same");

    // The competing writer read at the same coordinate and holds the same
    // token. The runtime now refuses it.
    assert_eq!(
        runtime.decide(&proposal(readme, writer.basis, b"edited\n")),
        Decided::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
}

/// Intended: two logical operations are two operations, and every staged
/// proposal on a stale basis is obstructed, including one whose bytes equal
/// the current content.
///
/// Today a submission is identified by its bytes alone. A writer that read
/// at the same coordinate as a save that already committed, and proposes the
/// same bytes, sends the same submission. Echo runs nothing and answers with
/// the earlier save's receipt. The second writer's basis was stale and it is
/// told `Committed`, with a receipt for a commit it did not cause. It is told
/// so even after a third writer has replaced those bytes, when the site no
/// longer holds what it proposed. Closing this needs an operation identity
/// in the request.
#[test]
fn an_identical_proposal_on_a_stale_basis_is_answered_with_the_earlier_commit() {
    let mut aperture = mount();
    let readme = site(README);
    let held = aperture.projection(readme).expect("projection").basis;
    let saved = aperture.committed(readme, held, b"changed\n");

    let again = proposal(readme, held, b"changed\n");
    assert_eq!(
        aperture.submit(&again),
        Some(saved.submission),
        "the same bytes are the same submission"
    );
    assert_eq!(aperture.decide(&again), Decided::Committed(saved));
    assert_eq!(
        aperture.tick_now(readme),
        saved.tick_after,
        "no history was recorded for the second writer"
    );

    // A third writer replaces the bytes. The stale writer is still told its
    // save committed, and the site does not hold what it proposed.
    let next = aperture.projection(readme).expect("projection").basis;
    aperture.committed(readme, next, b"replaced\n");
    assert_eq!(aperture.decide(&again), Decided::Committed(saved));
    assert_eq!(aperture.bytes(readme), b"replaced\n");
}

/// Intended: a refusal is a decision, and a stale basis, an unknown basis
/// and a footprint conflict stay distinguishable.
///
/// The runtime tells them apart. The contract's types today have one way to
/// refuse, the `StaleBasis` error, so a binding that speaks those types must
/// report a known stale basis and a basis it never issued as the same thing.
#[test]
fn todays_contract_types_cannot_tell_an_unknown_basis_from_a_stale_one() {
    let mut aperture = mount();
    let readme = site(README);
    let held = aperture.projection(readme).expect("projection").basis;
    aperture.committed(readme, held, b"first\n");

    let stale = proposal(readme, held, b"second\n");
    let unknown = proposal(readme, FileBasisToken::from_bytes([7; 32]), b"second\n");
    assert_eq!(
        aperture.decide(&stale),
        Decided::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
    assert_eq!(aperture.decide(&unknown), Decided::UnknownBasis);

    for refused in [&stale, &unknown] {
        let answer = aperture
            .propose_content(refused)
            .map(|(receipt, _)| receipt);
        assert!(matches!(
            answer,
            Err(FileApertureError::StaleBasis { site_id, actual, .. })
                if site_id == readme && actual == refused.basis
        ));
    }
    assert_eq!(aperture.bytes(readme), b"first\n");
}
