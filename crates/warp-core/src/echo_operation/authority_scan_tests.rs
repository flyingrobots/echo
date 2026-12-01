// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Pins Action commit authority to the settlement module
//! (flyingrobots/echo#1044).
//!
//! Privacy carries most of the rule. The two commit functions and
//! `CommitAuthorization` are private to `echo_operation::settlement`. The
//! seam-only function requires a `DirectSeamWitness` that only the leaf
//! module `trusted_runtime_host::direct_seam` can construct. So no other
//! module, the host's other children included, can call either commit, by
//! any name or alias, without failing to compile.
//!
//! Rust extends privacy to a module's descendants, so the rule holds only
//! while both modules stay leaves. This scan pins what privacy cannot: both
//! modules declare no child module, the items stay private, only the
//! settlement entry points mint the authorization, and the witness is built
//! once, inside the direct seam's body. It reads the two files whole, test
//! code included.
#![allow(clippy::panic, reason = "test fixtures fail loudly")]

const SETTLEMENT: &str = include_str!("settlement.rs");
const SEAM: &str = include_str!("../trusted_runtime_host/direct_seam.rs");

/// The body of the item whose signature starts with `signature`, up to the
/// closing brace at `indent`.
fn body<'a>(text: &'a str, signature: &str, indent: &str) -> &'a str {
    let start = text
        .find(signature)
        .unwrap_or_else(|| panic!("{signature} is missing"));
    let close = format!("\n{indent}}}\n");
    let end = text[start..]
        .find(&close)
        .unwrap_or_else(|| panic!("{signature} has no closing brace"));
    &text[start..start + end]
}

/// Whether `text` declares a module: `mod name;` or `mod name {`, with any
/// visibility or attribute.
fn declares_module(text: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        let declaration = if first.starts_with("pub") {
            words.next().unwrap_or_default()
        } else {
            first
        };
        declaration == "mod"
    })
}

/// Both modules that hold a private constructor stay leaves.
#[test]
fn authority_modules_are_leaves() {
    assert!(
        !declares_module(SETTLEMENT),
        "settlement declares a child module"
    );
    assert!(
        !declares_module(SEAM),
        "direct_seam declares a child module"
    );
}

/// The private items that hold commit authority stay private.
#[test]
fn commit_authority_items_stay_private_to_settlement() {
    for item in [
        "\nstruct CommitAuthorization {",
        "\n    fn mint() -> Self {",
        "\nfn commit_scheduler_action_batch_to_state_v1(",
        "\nfn commit_prepared_to_state(",
    ] {
        assert!(SETTLEMENT.contains(item), "not private: {item:?}");
    }
    assert!(
        SEAM.contains("\n    fn issue() -> Self {"),
        "the direct-seam witness's constructor is not private to its module"
    );
    assert!(
        SEAM.contains("\n    _private: (),\n"),
        "the direct-seam witness's field is not private"
    );
}

/// Only the settlement entry points mint the commit authorization, and only
/// the direct seam constructs the witness the seam-only function requires.
#[test]
fn action_commit_authority_has_one_production_caller() {
    let minting: usize = [
        body(SETTLEMENT, "pub(crate) fn settle_action_batch_v1(", ""),
        body(
            SETTLEMENT,
            "pub(crate) fn commit_direct_seam_prepared_until_g6(",
            "",
        ),
        body(SETTLEMENT, "pub(crate) fn commit_prepared_for_test(", ""),
    ]
    .iter()
    .map(|entry| entry.matches("CommitAuthorization::mint()").count())
    .sum();
    assert_eq!(minting, 3, "each settlement entry point mints once");
    assert_eq!(
        SETTLEMENT.matches("CommitAuthorization::mint()").count(),
        minting,
        "the commit authorization is minted outside the settlement entry points"
    );
    assert_eq!(
        SETTLEMENT.matches("_private: ()").count(),
        2,
        "the commit authorization is built by struct literal outside mint"
    );

    let seam = body(
        SEAM,
        "    pub fn commit_prepared_echo_operation_v1(",
        "    ",
    );
    assert_eq!(
        seam.matches("DirectSeamWitness::issue()").count(),
        1,
        "the direct seam constructs the witness once"
    );
    assert_eq!(
        SEAM.matches("DirectSeamWitness::issue()").count(),
        1,
        "the direct-seam witness is constructed outside the direct seam"
    );
    assert_eq!(
        SEAM.matches("_private: ()").count(),
        2,
        "the direct-seam witness is built by struct literal outside its constructor"
    );
}
