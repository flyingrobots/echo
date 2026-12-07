// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ambyte's slot artifact vectors decode under Echo's independent codec.
//!
//! Oracle: `tests/fixtures/slot-artifact-vectors.txt`, copied byte-exactly
//! from ambyte-lang/ambyte, whose digests the compiler's codec pins and that
//! were cross-checked there with Python hashlib.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code fails loudly"
)]

use echo_collections_slot::{ArtifactKind, SlotArtifact};

const VECTORS: &str = include_str!("fixtures/slot-artifact-vectors.txt");

fn vector(name: &str) -> (Vec<u8>, String) {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .expect("vector is present");
    let mut fields = line.split(' ');
    fields.next();
    let bytes = hex::decode(fields.next().expect("bytes field")).expect("hex bytes");
    let digest = fields.next().expect("digest field").to_owned();
    (bytes, digest)
}

fn decoded(name: &str) -> (SlotArtifact, String) {
    let (bytes, digest) = vector(name);
    let artifact = SlotArtifact::decode(&bytes, bytes.len()).expect("golden vector decodes");
    (artifact, digest)
}

#[test]
fn description_vector_decodes_with_its_digest() {
    let (artifact, digest) = decoded("description");
    assert_eq!(artifact.kind(), ArtifactKind::Description);
    assert_eq!(artifact.digest_text(), digest);
}

#[test]
fn reading_vector_decodes_with_its_digest() {
    let (artifact, digest) = decoded("reading");
    assert_eq!(artifact.kind(), ArtifactKind::Reading);
    assert_eq!(artifact.digest_text(), digest);
}

#[test]
fn candidate_vector_decodes_with_its_digest() {
    let (artifact, digest) = decoded("candidate");
    assert_eq!(artifact.kind(), ArtifactKind::Candidate);
    assert_eq!(artifact.digest_text(), digest);
}

#[test]
fn outcome_vector_decodes_with_its_digest() {
    let (artifact, digest) = decoded("outcome");
    assert_eq!(artifact.kind(), ArtifactKind::Outcome);
    assert_eq!(artifact.digest_text(), digest);
}

#[test]
fn the_four_vectors_are_the_complete_corpus() {
    let names: Vec<&str> = VECTORS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert_eq!(names, ["description", "reading", "candidate", "outcome"]);
}
