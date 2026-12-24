// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer's judgment of slot collections artifacts (echo#1125).
//!
//! Both provider crates call the one pure judgment in
//! `echo_collections_slot::judgment` with Echo's published offer and
//! ceilings, so they cannot reach different verdicts on the same bytes
//! (owner-delegated ruling J1, codex re-review queued). The component
//! boundary (`is_requested`, `judge_request`) runs it on a request (echo#1455);
//! publishing the capability is echo#948.

use crate::{
    refusal, BoundArtifact, LoweringRequestV1, LoweringSuccessV1, ProviderRefusalKind,
    ProviderRefusalV1, SelectedTargetProfile, SemanticInputKind,
};
use echo_collections_slot::judgment::{
    judge_slot_artifact, ContractHeader, JudgmentError, SlotOffer, ECHO_SLOT_CEILINGS,
};
use echo_collections_slot::SlotArtifact;
use echo_edict_canonical::{decode_canonical_cbor_v1, CanonicalValueV1};

/// Largest artifact the lowerer considers: the provider host's 1 MiB request cap.
pub const MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES: usize = 1024 * 1024;

/// Judge one slot artifact under `requirement` for Echo's `echo.dpo@2` offer.
///
/// # Errors
///
/// Returns the first refusal in the judgment's documented order.
pub fn judge_collections_slot_artifact(
    bytes: &[u8],
    requirement: &ContractHeader,
) -> Result<SlotArtifact, JudgmentError> {
    judge_slot_artifact(
        bytes,
        MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES,
        requirement,
        &SlotOffer::echo(),
        &ECHO_SLOT_CEILINGS,
    )
}

// ---- Component boundary (echo#1455) ----

/// Label of the auxiliary semantic input that carries the slot package.
const PACKAGE_LABEL: &str = "collections-slot-package";
/// Label of the auxiliary semantic input that carries the requirement header.
const REQUIREMENT_LABEL: &str = "collections-slot-requirement";
/// Domain of the slot package artifact.
const PACKAGE_DOMAIN: &str = "ambyte.collections.artifact/v1";
/// Domain of the requirement header artifact.
const REQUIREMENT_DOMAIN: &str = "echo.collections-slot-requirement/v1";

/// Whether the request asks for a slot judgment: it carries either slot input.
pub(crate) fn is_requested(request: &LoweringRequestV1) -> bool {
    request.semantic_inputs.iter().any(|input| {
        matches!(&input.kind, SemanticInputKind::Auxiliary(label)
            if label == PACKAGE_LABEL || label == REQUIREMENT_LABEL)
    })
}

/// Judge the slot package in `request` at the component boundary.
///
/// The request is a pure judgment: it needs `echo.dpo@2`, exactly one package
/// and one requirement header (each digest-bound), and no requested outputs.
/// Acceptance is a success with no outputs and no diagnostics.
pub(crate) fn judge_request(
    request: &LoweringRequestV1,
    profile: SelectedTargetProfile,
) -> Result<LoweringSuccessV1, ProviderRefusalV1> {
    if profile != SelectedTargetProfile::Effects {
        return Err(refusal(
            ProviderRefusalKind::UnsupportedTargetProfile,
            &request.target_profile.reference.coordinate,
            "echo.provider.collections-slot.profile-required",
            "a slot package is judged only under the checked target profile echo.dpo@2",
        ));
    }
    if !request.requested_outputs.is_empty() {
        return Err(refusal(
            ProviderRefusalKind::UnsupportedOutputRole,
            "requested-outputs",
            "echo.provider.collections-slot.no-outputs",
            "a slot judgment produces no outputs",
        ));
    }
    if request.semantic_inputs.len() != 2 {
        return Err(invalid(
            "semantic-inputs",
            "input-count",
            "a slot judgment carries exactly the package and the requirement header",
        ));
    }
    crate::artifact_binding::validate_binding(&request.core)
        .map_err(|failure| failure.refuse(bad_bind("core"), &request.core))?;
    let package = single_input(request, PACKAGE_LABEL, PACKAGE_DOMAIN, malformed_package)?;
    let header = single_input(
        request,
        REQUIREMENT_LABEL,
        REQUIREMENT_DOMAIN,
        malformed_requirement,
    )?;
    let requirement = requirement_header(header)?;
    judge_collections_slot_artifact(&package.artifact.bytes, &requirement)
        .map_err(refuse_judgment)?;
    Ok(LoweringSuccessV1 {
        outputs: Vec::new(),
        diagnostics: Vec::new(),
    })
}

fn invalid(subject: &str, code: &str, message: &str) -> ProviderRefusalV1 {
    refusal(
        ProviderRefusalKind::InvalidSemanticArtifact,
        subject,
        &format!("echo.provider.collections-slot.{code}"),
        message,
    )
}

fn single_input<'a>(
    request: &'a LoweringRequestV1,
    label: &str,
    domain: &str,
    oversize: fn() -> ProviderRefusalV1,
) -> Result<&'a BoundArtifact, ProviderRefusalV1> {
    let mut found = request
        .semantic_inputs
        .iter()
        .filter(|input| matches!(&input.kind, SemanticInputKind::Auxiliary(l) if l == label));
    let (Some(input), None) = (found.next(), found.next()) else {
        return Err(invalid(
            label,
            "input-count",
            "a slot judgment needs exactly one package and one requirement header",
        ));
    };
    if input.artifact.artifact.domain != domain {
        return Err(invalid(
            label,
            "input-domain",
            "the slot input has the wrong artifact domain",
        ));
    }
    // Refuse an oversize input before the binding check decodes and hashes it.
    if input.artifact.artifact.bytes.len() > MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES {
        return Err(oversize());
    }
    crate::artifact_binding::validate_binding(&input.artifact).map_err(|failure| {
        failure.refuse(
            invalid(
                label,
                "input-binding",
                "the slot input is not canonically digest-bound",
            ),
            &input.artifact,
        )
    })?;
    Ok(&input.artifact)
}

fn malformed_package() -> ProviderRefusalV1 {
    invalid(
        "collections-slot",
        "artifact",
        "the slot package is not a well-formed collections artifact",
    )
}

fn malformed_requirement() -> ProviderRefusalV1 {
    invalid(
        REQUIREMENT_LABEL,
        "requirement-shape",
        "the requirement header is not exactly apiVersion, semanticsId, semanticsDigest and features",
    )
}

fn requirement_header(bound: &BoundArtifact) -> Result<ContractHeader, ProviderRefusalV1> {
    let bad = malformed_requirement;
    let value = decode_canonical_cbor_v1(&bound.artifact.bytes).map_err(|_| bad())?;
    let CanonicalValueV1::Map(entries) = value else {
        return Err(bad());
    };
    let get = |name: &str| {
        entries
            .iter()
            .find(|(key, _)| *key == CanonicalValueV1::Text(name.to_owned()))
            .map(|(_, value)| value)
    };
    if entries.len() != 4 {
        return Err(bad());
    }
    let text = |name: &str| match get(name) {
        Some(CanonicalValueV1::Text(value)) => Ok(value.clone()),
        _ => Err(bad()),
    };
    let Some(CanonicalValueV1::Bytes(digest)) = get("semanticsDigest") else {
        return Err(bad());
    };
    let Some(CanonicalValueV1::Array(features)) = get("features") else {
        return Err(bad());
    };
    let features = features
        .iter()
        .map(|feature| match feature {
            CanonicalValueV1::Text(name) => Ok(name.clone()),
            _ => Err(bad()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ContractHeader {
        api_version: text("apiVersion")?,
        semantics_id: text("semanticsId")?,
        semantics_digest: digest.clone(),
        features,
    })
}

fn refuse_judgment(error: JudgmentError) -> ProviderRefusalV1 {
    let (kind, code, message) = match error {
        JudgmentError::Artifact(_) => return malformed_package(),
        JudgmentError::Requirement(_) => (
            ProviderRefusalKind::InvalidSemanticArtifact,
            "requirement",
            "the requirement header is not a valid contract header",
        ),
        JudgmentError::ArtifactSemanticsMismatch => (
            ProviderRefusalKind::InvalidSemanticArtifact,
            "artifact-semantics-mismatch",
            "the package semantics digest is not the required one",
        ),
        JudgmentError::UndeclaredFeature => (
            ProviderRefusalKind::InvalidSemanticArtifact,
            "undeclared-feature",
            "the package uses a feature the requirement does not declare",
        ),
        JudgmentError::OverdeclaredFeature => (
            ProviderRefusalKind::InvalidSemanticArtifact,
            "overdeclared-feature",
            "the requirement declares a feature the package does not carry",
        ),
        JudgmentError::SemanticsMismatch => (
            ProviderRefusalKind::UnsupportedSemantics,
            "semantics-mismatch",
            "Echo does not offer the required collections semantics",
        ),
        JudgmentError::UnsupportedFeature => (
            ProviderRefusalKind::UnsupportedSemantics,
            "unsupported-feature",
            "Echo does not offer a required collections feature",
        ),
        JudgmentError::BudgetExceeded(_) => (
            ProviderRefusalKind::UnsupportedSemantics,
            "budget-exceeded",
            "a declared limit is over Echo's slot ceiling",
        ),
        JudgmentError::TargetProfileMismatch => (
            ProviderRefusalKind::UnsupportedTargetProfile,
            "target-profile-mismatch",
            "the package targets a profile Echo does not publish",
        ),
    };
    refusal(
        kind,
        "collections-slot",
        &format!("echo.provider.collections-slot.{code}"),
        message,
    )
}

fn bad_bind(subject: &str) -> ProviderRefusalV1 {
    invalid(
        subject,
        "request-binding",
        "the request's Core must be canonically digest-bound",
    )
}
