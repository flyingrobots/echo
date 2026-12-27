// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo's provider judgment of one slot artifact for one target (echo#1125).
//!
//! The codec checks what an artifact can prove about itself. This module
//! checks it against Echo:
//! - the package requirement against Echo's capability offer, in the order
//!   of ruling W5 of Ambyte's `collections-wire-v1.md`;
//! - every root against the offered target profile;
//! - the declared limits against Echo's per-operation ceilings.
//!
//! Support evidence values need runtime state, so admission judges them
//! (echo#1126), not this module. A passing judgment grants no authority. It
//! only says that Echo would consider the artifact.

use std::fmt;

use crate::model::{
    Body, Collection, Feature, Limits, OutcomeStatus, Place, ReadingStatus, Request, ResourceRef,
    RootOccurrence, Subject, SupportSubject,
};
use crate::{
    SlotArtifact, SlotArtifactError, COLLECTIONS_ARTIFACT_API_VERSION, COLLECTIONS_SEMANTICS_ID,
};

/// The `ambyte.collections@1` lawpack manifest digest (ruling W7).
pub const COLLECTIONS_SEMANTICS_DIGEST: [u8; 32] =
    hex32("c73dd8eb5ce053453ed1b3ca9d32762450945819292f2acbd567e908c1a08816");

/// Coordinate of the target profile Echo offers collections on.
pub const ECHO_DPO_2_PROFILE_ID: &str = "echo.dpo@2";

/// Digest of the `echo.dpo@2` target profile.
pub const ECHO_DPO_2_PROFILE_DIGEST: [u8; 32] =
    hex32("4e60b1297d4d5e38bb9029d225a7074c9e0a7932792cb8644276cdf7ceeb173c");

/// Echo's per-operation ceilings: the semantic contract's finite model
/// envelope. Content is not offered, so its ceilings are zero.
pub const ECHO_SLOT_CEILINGS: Limits = Limits {
    work: 4096,
    scan: 64,
    results: 64,
    requests: 64,
    owner_depth: 4,
    group_depth: 4,
    content_nodes: 0,
    content_links: 0,
};

const fn nibble(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        // A malformed constant fails compilation through the array bound below.
        _ => 16,
    }
}

pub(crate) const fn hex32(text: &str) -> [u8; 32] {
    let bytes = text.as_bytes();
    let mut out = [0_u8; 32];
    let mut index = 0;
    while index < 32 {
        let high = nibble(bytes[2 * index]);
        let low = nibble(bytes[2 * index + 1]);
        // Index 16 is out of range for a 16-entry table: a compile-time error.
        let table = [0_u8; 16];
        let _ = table[high as usize];
        let _ = table[low as usize];
        out[index] = (high << 4) | low;
        index += 1;
    }
    out
}

/// A contract header, as a package requirement states it. Untrusted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractHeader {
    /// Expected `ambyte.collections.artifact/v1`.
    pub api_version: String,
    /// Expected `ambyte.collections/v1`.
    pub semantics_id: String,
    /// Expected 32 SHA-256 bytes.
    pub semantics_digest: Vec<u8>,
    /// Expected sorted, unique, known feature names.
    pub features: Vec<String>,
}

/// A target's capability offer: a header plus the profile it applies to.
///
/// The offer is a trusted, digest-locked target resource (ruling W5); it is
/// built in code, never decoded from a package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotOffer {
    semantics_digest: [u8; 32],
    features: Vec<Feature>,
    target_profile: ResourceRef,
}

impl SlotOffer {
    /// The offer Echo publishes: `slot` on `echo.dpo@2` (ruling W7).
    #[must_use]
    pub fn echo() -> Self {
        Self {
            semantics_digest: COLLECTIONS_SEMANTICS_DIGEST,
            features: vec![Feature::Slot],
            target_profile: ResourceRef {
                id: ECHO_DPO_2_PROFILE_ID.to_owned(),
                digest: ECHO_DPO_2_PROFILE_DIGEST,
            },
        }
    }

    /// An offer for tests and other targets. Features must be sorted and unique.
    #[must_use]
    pub fn new(
        semantics_digest: [u8; 32],
        features: Vec<Feature>,
        target_profile: ResourceRef,
    ) -> Self {
        Self {
            semantics_digest,
            features,
            target_profile,
        }
    }

    /// The offer's review rendering, byte-identical to Ambyte's
    /// `fixtures/lang/collections-slot/echo-collections-offer.json`.
    #[must_use]
    pub fn review_json(&self) -> String {
        let features = self
            .features
            .iter()
            .map(|feature| format!("\"{}\"", feature_name(*feature)))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{{\n  \"apiVersion\": \"{COLLECTIONS_ARTIFACT_API_VERSION}\",\n  \"semantics\": {{\n    \"id\": \"{COLLECTIONS_SEMANTICS_ID}\",\n    \"digest\": \"sha256:{}\"\n  }},\n  \"features\": [{features}],\n  \"targetProfile\": {{\n    \"id\": \"{}\",\n    \"digest\": \"sha256:{}\"\n  }}\n}}\n",
            hex(&self.semantics_digest),
            json_escaped(&self.target_profile.id),
            hex(&self.target_profile.digest),
        )
    }
}

const fn feature_name(feature: Feature) -> &'static str {
    match feature {
        Feature::Content => "content",
        Feature::Slot => "slot",
        Feature::Traversal => "traversal",
    }
}

/// `text` as the inside of a JSON string: quotes, backslashes and control
/// characters escaped, everything else unchanged.
fn json_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                use core::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|byte| {
            [
                DIGITS[usize::from(byte >> 4)],
                DIGITS[usize::from(byte & 0x0f)],
            ]
        })
        .map(char::from)
        .collect()
}

/// Why Echo refused to consider an artifact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JudgmentError {
    /// The artifact bytes break the wire contract.
    Artifact(SlotArtifactError),
    /// The requirement header is malformed; the wire contract code names why.
    Requirement(&'static str),
    /// The artifact binds another semantic digest than the requirement.
    ArtifactSemanticsMismatch,
    /// The artifact declares a feature the requirement does not.
    UndeclaredFeature,
    /// The requirement declares a feature the artifact does not use.
    OverdeclaredFeature,
    /// Wire code `semanticsMismatch`: requirement and offer digests differ.
    SemanticsMismatch,
    /// Wire code `unsupportedFeature`: the offer lacks a required feature.
    UnsupportedFeature,
    /// A root names another target profile than the offer's.
    TargetProfileMismatch,
    /// A declared limit exceeds Echo's ceiling; the field is named.
    BudgetExceeded(&'static str),
}

impl fmt::Display for JudgmentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Artifact(error) => write!(formatter, "artifact refused: {error}"),
            Self::Requirement(code) => write!(formatter, "requirement refused: {code}"),
            Self::BudgetExceeded(field) => write!(formatter, "{field} exceeds Echo's ceiling"),
            other => write!(formatter, "{other:?}"),
        }
    }
}

impl std::error::Error for JudgmentError {}

impl From<SlotArtifactError> for JudgmentError {
    fn from(error: SlotArtifactError) -> Self {
        Self::Artifact(error)
    }
}

/// Validate a requirement header in contract order.
fn requirement_features(
    header: &ContractHeader,
) -> Result<(Vec<Feature>, [u8; 32]), JudgmentError> {
    if header.api_version != COLLECTIONS_ARTIFACT_API_VERSION {
        return Err(JudgmentError::Requirement("unsupportedVersion"));
    }
    if header.semantics_id != COLLECTIONS_SEMANTICS_ID {
        return Err(JudgmentError::Requirement("unknownSemantics"));
    }
    let digest = <[u8; 32]>::try_from(header.semantics_digest.as_slice())
        .map_err(|_| JudgmentError::Requirement("invalidDigestLength"))?;
    if header.features.len() > 3 {
        return Err(JudgmentError::Requirement("tooManyFeatures"));
    }
    let features = header
        .features
        .iter()
        .map(|name| match name.as_str() {
            "content" => Ok(Feature::Content),
            "slot" => Ok(Feature::Slot),
            "traversal" => Ok(Feature::Traversal),
            _ => Err(JudgmentError::Requirement("unknownFeature")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if features.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(JudgmentError::Requirement("nonCanonicalFeatures"));
    }
    if features.contains(&Feature::Traversal) && !features.contains(&Feature::Slot) {
        return Err(JudgmentError::Requirement("traversalNeedsSlot"));
    }
    Ok((features, digest))
}

/// Judge `bytes` as a one-artifact package with `requirement`, for the
/// target that publishes `offer` with per-operation `ceilings`.
///
/// Order: the requirement header, then the artifact (codec), its semantic
/// digest and its features against the requirement, then the offer, then
/// target roots, then budget. The first failure wins.
///
/// # Errors
///
/// Returns the first [`JudgmentError`] in that order.
pub fn judge_slot_artifact(
    bytes: &[u8],
    max_bytes: usize,
    requirement: &ContractHeader,
    offer: &SlotOffer,
    ceilings: &Limits,
) -> Result<SlotArtifact, JudgmentError> {
    let (required, required_digest) = requirement_features(requirement)?;
    let artifact = SlotArtifact::decode(bytes, max_bytes)?;
    if artifact.semantics_digest() != &required_digest {
        return Err(JudgmentError::ArtifactSemanticsMismatch);
    }
    if artifact.features().iter().any(|f| !required.contains(f)) {
        return Err(JudgmentError::UndeclaredFeature);
    }
    if required.iter().any(|f| !artifact.features().contains(f)) {
        return Err(JudgmentError::OverdeclaredFeature);
    }
    if offer.semantics_digest != required_digest {
        return Err(JudgmentError::SemanticsMismatch);
    }
    if required.iter().any(|f| !offer.features.contains(f)) {
        return Err(JudgmentError::UnsupportedFeature);
    }
    let mut roots = Vec::new();
    collect_roots(artifact.body(), &mut roots);
    if roots
        .iter()
        .any(|root| root.target_profile != offer.target_profile)
    {
        return Err(JudgmentError::TargetProfileMismatch);
    }
    if let Some(limits) = declared_limits(artifact.body()) {
        budget(limits, ceilings)?;
    }
    Ok(artifact)
}

pub(crate) fn budget(limits: &Limits, ceilings: &Limits) -> Result<(), JudgmentError> {
    let pairs = [
        ("work", limits.work, ceilings.work),
        ("scan", limits.scan, ceilings.scan),
        ("results", limits.results, ceilings.results),
        ("requests", limits.requests, ceilings.requests),
        ("ownerDepth", limits.owner_depth, ceilings.owner_depth),
        ("groupDepth", limits.group_depth, ceilings.group_depth),
        ("contentNodes", limits.content_nodes, ceilings.content_nodes),
        ("contentLinks", limits.content_links, ceilings.content_links),
    ];
    match pairs
        .iter()
        .find(|(_, declared, ceiling)| declared > ceiling)
    {
        Some((field, _, _)) => Err(JudgmentError::BudgetExceeded(field)),
        None => Ok(()),
    }
}

fn declared_limits(body: &Body) -> Option<&Limits> {
    match body {
        Body::Description(d) => Some(&d.limits),
        Body::Reading(r) => Some(&r.description.limits),
        Body::Candidate(c) => Some(&c.limits),
        Body::Outcome(_) => None,
    }
}

fn collection_roots<'a>(collection: &'a Collection, roots: &mut Vec<&'a RootOccurrence>) {
    roots.push(&collection.root);
}

fn place_roots<'a>(place: &'a Place, roots: &mut Vec<&'a RootOccurrence>) {
    collection_roots(&place.collection, roots);
}

fn support_roots<'a>(subject: &'a SupportSubject, roots: &mut Vec<&'a RootOccurrence>) {
    match subject {
        SupportSubject::Place(place) => place_roots(place, roots),
        SupportSubject::Collection(c) => collection_roots(c, roots),
    }
}

fn subject_roots<'a>(subject: &'a Subject, roots: &mut Vec<&'a RootOccurrence>) {
    match subject {
        Subject::Operation => {}
        Subject::Place(place) => place_roots(place, roots),
        Subject::Collection(c) => collection_roots(c, roots),
        Subject::Support(key) => support_roots(&key.subject, roots),
    }
}

fn request_roots<'a>(requests: &'a [Request], roots: &mut Vec<&'a RootOccurrence>) {
    for request in requests {
        match request {
            Request::Group(children) => request_roots(children, roots),
            Request::Get(place)
            | Request::Add(place, _)
            | Request::Replace(place, _)
            | Request::Remove(place) => place_roots(place, roots),
        }
    }
}

/// Every root occurrence the body names, so none escapes the profile check.
fn collect_roots<'a>(body: &'a Body, roots: &mut Vec<&'a RootOccurrence>) {
    match body {
        Body::Description(d) => place_roots(&d.place, roots),
        Body::Reading(r) => {
            roots.push(&r.basis.root);
            place_roots(&r.description.place, roots);
            r.support
                .iter()
                .for_each(|f| support_roots(&f.subject, roots));
            if let ReadingStatus::Unavailable(s) | ReadingStatus::Incomplete(s) = &r.status {
                subject_roots(s, roots);
            }
        }
        Body::Candidate(c) => {
            roots.push(&c.basis.root);
            request_roots(&c.requests, roots);
            request_roots(&c.mutations, roots);
            c.support
                .iter()
                .for_each(|f| support_roots(&f.subject, roots));
        }
        Body::Outcome(o) => {
            roots.push(&o.basis.root);
            if let OutcomeStatus::Refused(failure) = &o.status {
                subject_roots(&failure.subject, roots);
            }
        }
    }
}
