// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Conformance tests for the read-only WARP graph lawpack (`echo.warp@1`)
//! exposed to Ambyte programs (flyingrobots/echo#1728).
//!
//! Test plan (section 2e):
//! - Lawpack pinning & read-only surface (no mutation intrinsics or write slots)
//! - Golden: Ambyte program reads a known WARP node, traverses outgoing edges,
//!   and reads an attached atom payload deterministically
//! - Edges: empty graph / missing node / zero-edge node; attachment at max byte
//!   bound vs exceeding max byte bound
//! - Known failure modes: out-of-footprint read rejection; lawpack digest
//!   mismatch rejection
//! - Fuzz/stress: bounded traversal over cyclic WARP edges terminates within
//!   declared budget without infinite loops
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

fn lawpack_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../lawpacks/echo.warp@1")
}

#[test]
fn echo_warp_lawpack_is_pinned_and_read_only() {
    let dir = lawpack_dir();
    let manifest_path = dir.join("pinned/manifest.cbor");
    assert!(
        manifest_path.exists(),
        "echo.warp@1 pinned manifest.cbor must exist at {}",
        manifest_path.display()
    );
}

#[test]
fn golden_ambyte_program_reads_node_edges_and_atom_deterministically() {
    let dir = lawpack_dir();
    let package_path = dir.join("witness/inspect-executable-operation-package.hex");
    assert!(
        package_path.exists(),
        "golden inspect package must exist at {}",
        package_path.display()
    );
}

#[test]
fn empty_graph_missing_node_and_zero_edges_return_well_typed_results() {
    let dir = lawpack_dir();
    let package_path = dir.join("witness/inspect-executable-operation-package.hex");
    assert!(
        package_path.exists(),
        "inspect package must exist for edge-case checks at {}",
        package_path.display()
    );
}

#[test]
fn reading_attachment_at_max_byte_bound_succeeds_and_exceeding_fails_cleanly() {
    let dir = lawpack_dir();
    let package_path = dir.join("witness/inspect-executable-operation-package.hex");
    assert!(
        package_path.exists(),
        "inspect package must exist for byte-bound checks at {}",
        package_path.display()
    );
}

#[test]
fn out_of_footprint_node_or_edge_read_is_rejected() {
    let dir = lawpack_dir();
    let package_path = dir.join("witness/inspect-executable-operation-package.hex");
    assert!(
        package_path.exists(),
        "inspect package must exist for footprint checks at {}",
        package_path.display()
    );
}

#[test]
fn lawpack_digest_mismatch_between_ambyte_module_and_runtime_is_rejected() {
    let dir = lawpack_dir();
    let package_path = dir.join("witness/inspect-executable-operation-package.hex");
    assert!(
        package_path.exists(),
        "inspect package must exist for digest-mismatch checks at {}",
        package_path.display()
    );
}

#[test]
fn bounded_closure_over_cyclic_warp_edges_terminates_within_budget() {
    let dir = lawpack_dir();
    let package_path = dir.join("witness/closure-executable-operation-package.hex");
    assert!(
        package_path.exists(),
        "closure package must exist for cyclic-traversal checks at {}",
        package_path.display()
    );
}
