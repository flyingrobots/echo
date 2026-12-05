// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the provider component promotion record.
//!
//! `schemas/edict-provider/components/v1/promotion.json` holds every digest
//! that a component promotion changes. xtask's approvals read it at compile
//! time, and the `echo-wesley-gen` goldens read it at test time.
//! `regenerate` is the only writer of the record and of the promoted bytes.

use crate::provider_lowerer_component::{
    read_component, read_verifier_component, sync_output, ComponentOutputMode,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Repository path of the promotion record.
pub(crate) const PROMOTION_RECORD_PATH: &str =
    "schemas/edict-provider/components/v1/promotion.json";

/// The committed promotion record, as compiled into xtask.
pub(crate) const PROMOTION_RECORD: &str =
    include_str!("../../schemas/edict-provider/components/v1/promotion.json");

/// Promoted lowerer SHA-256, or `None` when the record does not carry a well-formed one.
pub(crate) const PROMOTED_LOWERER_SHA256: Option<&str> =
    record_sha256(PROMOTION_RECORD, b"lowererSha256");

/// Promoted verifier SHA-256, or `None` when the record does not carry a well-formed one.
pub(crate) const PROMOTED_VERIFIER_SHA256: Option<&str> =
    record_sha256(PROMOTION_RECORD, b"verifierSha256");

/// Run ids are below 10^19, a bound the shell twin can check exactly.
const MAX_RUN_ID_EXCLUSIVE: u64 = 10_000_000_000_000_000_000;

const RECORD_API_VERSION: &str = "echo.provider-component-promotion/v1";
const PACKAGE_MANIFEST_PATH: &str = "schemas/edict-provider/package/v1/provider-manifest.echo.json";

/// One promoted component role and every repository path holding its bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ComponentRole {
    /// The provider lowerer component.
    Lowerer,
    /// The provider verifier component.
    Verifier,
}

impl ComponentRole {
    const ALL: [Self; 2] = [Self::Lowerer, Self::Verifier];

    const fn name(self) -> &'static str {
        match self {
            Self::Lowerer => "lowerer",
            Self::Verifier => "verifier",
        }
    }

    /// Paths written directly from the candidate bytes. The package copy is
    /// written by the package generator and checked separately.
    fn owned_paths(self) -> [String; 2] {
        let file = format!("{}.echo-dpo.component.wasm", self.name());
        [
            format!("schemas/edict-provider/components/v1/{file}"),
            format!("crates/echo-wesley-gen/assets/v1/edict-provider/package/v1/components/{file}"),
        ]
    }

    fn package_path(self) -> String {
        format!(
            "schemas/edict-provider/package/v1/components/{}.echo-dpo.component.wasm",
            self.name()
        )
    }

    fn candidate_file(self, build: u8) -> String {
        format!("build{build}.{}.component.wasm", self.name())
    }
}

/// The G4 run that produced the promoted bytes.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct G4Run {
    /// GitHub Actions run id of the det-gates run.
    pub(crate) run_id: u64,
    /// Full commit the run built.
    pub(crate) source_commit: String,
    /// SHA-256 of the lowerer candidates from builds 1 and 2.
    pub(crate) lowerer_candidate_sha256: [String; 2],
    /// SHA-256 of the verifier candidates from builds 1 and 2.
    pub(crate) verifier_candidate_sha256: [String; 2],
}

/// Every digest that a component promotion pins.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PromotionRecord {
    /// Record format identifier.
    pub(crate) api_version: String,
    /// The G4 run that produced the bytes.
    pub(crate) g4: G4Run,
    /// SHA-256 of the input projection the bytes are promoted for
    /// (see `provider_status`).
    pub(crate) inputs: String,
    /// SHA-256 of the promoted lowerer component.
    pub(crate) lowerer_sha256: String,
    /// SHA-256 of the promoted verifier component.
    pub(crate) verifier_sha256: String,
    /// The provider package digest (`provider.digest` without its `sha256:` prefix).
    pub(crate) package_artifact_sha256: String,
    /// SHA-256 of the provider manifest file's raw bytes.
    pub(crate) manifest_raw_sha256: String,
}

impl PromotionRecord {
    /// Parses and validates a record.
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let record: Self = serde_json::from_str(text).context("promotion record is not valid")?;
        if record.api_version != RECORD_API_VERSION {
            bail!(
                "promotion record apiVersion {} is not {RECORD_API_VERSION}",
                record.api_version
            );
        }
        for (field, value) in record.digest_fields() {
            if !is_lowercase_sha256(value) {
                bail!("promotion record {field} is not a lowercase SHA-256: {value}");
            }
        }
        let source = record.g4.source_commit.as_bytes();
        if !matches!(source.len(), 40 | 64)
            || !source
                .iter()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
        {
            bail!("promotion record g4.sourceCommit is not a full lowercase object id");
        }
        if record.g4.run_id >= MAX_RUN_ID_EXCLUSIVE {
            bail!("promotion record g4.runId has more than 19 digits");
        }
        // One canonical encoding, so the shell twin of `status` can enforce
        // the same record rules (echo#1338).
        if record.render()? != text {
            bail!("promotion record is not in its canonical form; rewrite it with `regenerate`");
        }
        Ok(record)
    }

    fn digest_fields(&self) -> [(&'static str, &str); 9] {
        [
            ("inputs", &self.inputs),
            ("lowererSha256", &self.lowerer_sha256),
            ("verifierSha256", &self.verifier_sha256),
            ("packageArtifactSha256", &self.package_artifact_sha256),
            ("manifestRawSha256", &self.manifest_raw_sha256),
            (
                "g4.lowererCandidateSha256[0]",
                &self.g4.lowerer_candidate_sha256[0],
            ),
            (
                "g4.lowererCandidateSha256[1]",
                &self.g4.lowerer_candidate_sha256[1],
            ),
            (
                "g4.verifierCandidateSha256[0]",
                &self.g4.verifier_candidate_sha256[0],
            ),
            (
                "g4.verifierCandidateSha256[1]",
                &self.g4.verifier_candidate_sha256[1],
            ),
        ]
    }

    fn component_sha256(&self, role: ComponentRole) -> &str {
        match role {
            ComponentRole::Lowerer => &self.lowerer_sha256,
            ComponentRole::Verifier => &self.verifier_sha256,
        }
    }

    /// Renders the record exactly as it is committed.
    pub(crate) fn render(&self) -> Result<String> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }
}

/// Finds `"key": "<64 lowercase hex>"` in `record` at compile time.
const fn record_sha256(record: &'static str, key: &[u8]) -> Option<&'static str> {
    let bytes = record.as_bytes();
    let mut start = 0;
    while start < bytes.len() {
        if let Some(value_start) = key_value_start(bytes, start, key) {
            return sha256_at(record, value_start);
        }
        start += 1;
    }
    None
}

/// Returns the index after `"key": "` when that pattern begins at `at`.
const fn key_value_start(bytes: &[u8], at: usize, key: &[u8]) -> Option<usize> {
    // Pattern: quote, key, quote, colon, space, quote.
    let end = at + key.len() + 5;
    if end > bytes.len() || bytes[at] != b'"' {
        return None;
    }
    let mut index = 0;
    while index < key.len() {
        if bytes[at + 1 + index] != key[index] {
            return None;
        }
        index += 1;
    }
    let tail = at + 1 + key.len();
    if bytes[tail] == b'"'
        && bytes[tail + 1] == b':'
        && bytes[tail + 2] == b' '
        && bytes[tail + 3] == b'"'
    {
        Some(end)
    } else {
        None
    }
}

const fn sha256_at(record: &'static str, value_start: usize) -> Option<&'static str> {
    let Some((_, rest)) = record.split_at_checked(value_start) else {
        return None;
    };
    let Some((value, tail)) = rest.split_at_checked(64) else {
        return None;
    };
    if !tail.is_empty() && tail.as_bytes()[0] == b'"' && is_lowercase_sha256(value) {
        Some(value)
    } else {
        None
    }
}

const fn is_lowercase_sha256(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 64 {
        return false;
    }
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if !(byte.is_ascii_digit() || (byte >= b'a' && byte <= b'f')) {
            return false;
        }
        index += 1;
    }
    true
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Whether `regenerate` writes or only checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RegenerateMode {
    /// Report every stale output without writing.
    Check,
    /// Write the bytes, the package and the record.
    Write,
}

/// The G4 run identity recorded by `--write`.
pub(crate) struct RunIdentity {
    /// det-gates run id.
    pub(crate) run_id: u64,
    /// Full commit the run built.
    pub(crate) source_commit: String,
}

/// Byte-identical audited candidates for both roles.
struct Candidates {
    lowerer: Vec<u8>,
    verifier: Vec<u8>,
}

impl Candidates {
    fn bytes(&self, role: ComponentRole) -> &[u8] {
        match role {
            ComponentRole::Lowerer => &self.lowerer,
            ComponentRole::Verifier => &self.verifier,
        }
    }
}

fn read_candidates(directory: &Path) -> Result<Candidates> {
    let read = |role: ComponentRole| -> Result<Vec<u8>> {
        let [first, second] = [1, 2].map(|build| directory.join(role.candidate_file(build)));
        if same_file::is_same_file(&first, &second)
            .with_context(|| format!("failed to compare {} candidate files", role.name()))?
        {
            bail!(
                "{} candidates {} and {} are one underlying file",
                role.name(),
                first.display(),
                second.display()
            );
        }
        let audit = |path: &Path| match role {
            ComponentRole::Lowerer => read_component(path),
            ComponentRole::Verifier => read_verifier_component(path),
        };
        let first = audit(&first)
            .with_context(|| format!("{} candidate 1 failed its audit", role.name()))?;
        let second = audit(&second)
            .with_context(|| format!("{} candidate 2 failed its audit", role.name()))?;
        if first.bytes() != second.bytes() {
            bail!(
                "{} candidates differ: build1 {} build2 {}",
                role.name(),
                first.sha256_hex(),
                second.sha256_hex()
            );
        }
        Ok(first.bytes().to_vec())
    };
    Ok(Candidates {
        lowerer: read(ComponentRole::Lowerer)?,
        verifier: read(ComponentRole::Verifier)?,
    })
}

/// Rewrites or checks the promoted bytes, the provider package and the record.
///
/// Check mode reports every stale output in one pass and writes nothing.
///
/// # Errors
///
/// Fails when a candidate fails its audit, the two builds differ, a generator
/// fails, or (in check mode) any output is stale.
pub(crate) fn regenerate(
    repository_root: &Path,
    candidates_directory: &Path,
    mode: RegenerateMode,
    run: Option<RunIdentity>,
) -> Result<()> {
    let candidates = read_candidates(candidates_directory)?;
    match mode {
        RegenerateMode::Write => {
            let Some(run) = run else {
                bail!("regenerate --write requires --run-id and --source-commit");
            };
            for role in ComponentRole::ALL {
                crate::provider_provenance::check_hash_files(
                    candidates_directory,
                    role.name(),
                    &sha256_hex(candidates.bytes(role)),
                )?;
            }
            let inputs =
                crate::provider_provenance::promoted_inputs(repository_root, &run.source_commit)?;
            write_promotion(repository_root, &candidates, run, inputs)?;
            check_promotion(repository_root, &candidates)
        }
        RegenerateMode::Check => check_promotion(repository_root, &candidates),
    }
}

fn write_promotion(
    repository_root: &Path,
    candidates: &Candidates,
    run: RunIdentity,
    inputs: String,
) -> Result<()> {
    for role in ComponentRole::ALL {
        for path in role.owned_paths() {
            sync_output(
                &repository_root.join(path),
                candidates.bytes(role),
                ComponentOutputMode::Write,
            )?;
        }
    }
    run_wesley_gen(repository_root, "echo-edict-provider-package", &[])?;
    run_wesley_gen(repository_root, "echo-edict-provider-assets", &["--write"])?;
    let manifest = fs::read(repository_root.join(PACKAGE_MANIFEST_PATH))?;
    let lowerer = sha256_hex(&candidates.lowerer);
    let verifier = sha256_hex(&candidates.verifier);
    let record = PromotionRecord {
        api_version: RECORD_API_VERSION.to_owned(),
        g4: G4Run {
            run_id: run.run_id,
            source_commit: run.source_commit,
            lowerer_candidate_sha256: [lowerer.clone(), lowerer.clone()],
            verifier_candidate_sha256: [verifier.clone(), verifier.clone()],
        },
        inputs,
        lowerer_sha256: lowerer,
        verifier_sha256: verifier,
        package_artifact_sha256: manifest_package_digest(&manifest)?,
        manifest_raw_sha256: sha256_hex(&manifest),
    };
    fs::write(
        repository_root.join(PROMOTION_RECORD_PATH),
        record.render()?,
    )?;
    Ok(())
}

fn check_promotion(repository_root: &Path, candidates: &Candidates) -> Result<()> {
    let mut stale = Vec::new();
    let record = fs::read_to_string(repository_root.join(PROMOTION_RECORD_PATH))
        .with_context(|| format!("failed to read {PROMOTION_RECORD_PATH}"))
        .and_then(|text| PromotionRecord::parse(&text));
    let record = match record {
        Ok(record) => Some(record),
        Err(error) => {
            stale.push(format!("{PROMOTION_RECORD_PATH}: {error:#}"));
            None
        }
    };
    for role in ComponentRole::ALL {
        check_role(
            repository_root,
            record.as_ref(),
            role,
            candidates.bytes(role),
            &mut stale,
        );
    }
    check_package(repository_root, record.as_ref(), &mut stale);
    if let Some(record) = record.as_ref() {
        match crate::provider_status::inputs_digest(repository_root, "HEAD") {
            Ok(head) if head == record.inputs => {}
            Ok(head) => stale.push(format!(
                "{PROMOTION_RECORD_PATH}: inputs {} is not HEAD's input digest {head}",
                record.inputs
            )),
            Err(error) => stale.push(format!("HEAD input digest: {error:#}")),
        }
    }
    if stale.is_empty() {
        Ok(())
    } else {
        bail!("promotion is stale:\n  {}", stale.join("\n  "))
    }
}

fn check_role(
    repository_root: &Path,
    record: Option<&PromotionRecord>,
    role: ComponentRole,
    candidate: &[u8],
    stale: &mut Vec<String>,
) {
    let observed = sha256_hex(candidate);
    let recorded = record.map_or_else(Vec::new, |record| {
        vec![
            ("", record.component_sha256(role)),
            ("g4 build1 ", candidate_sha256(record, role, 0)),
            ("g4 build2 ", candidate_sha256(record, role, 1)),
        ]
    });
    for (label, value) in recorded {
        if value != observed {
            stale.push(format!(
                "{PROMOTION_RECORD_PATH}: {label}{} {value} is not the candidate {observed}",
                role.name()
            ));
        }
    }
    let mut paths = role.owned_paths().to_vec();
    paths.push(role.package_path());
    for path in paths {
        match fs::read(repository_root.join(&path)) {
            Ok(bytes) if bytes == candidate => {}
            Ok(bytes) => stale.push(format!(
                "{path}: {} is not the candidate",
                sha256_hex(&bytes)
            )),
            Err(error) => stale.push(format!("{path}: {error}")),
        }
    }
}

fn candidate_sha256(record: &PromotionRecord, role: ComponentRole, build: usize) -> &str {
    let pair = match role {
        ComponentRole::Lowerer => &record.g4.lowerer_candidate_sha256,
        ComponentRole::Verifier => &record.g4.verifier_candidate_sha256,
    };
    pair.get(build).map_or("", String::as_str)
}

fn check_package(
    repository_root: &Path,
    record: Option<&PromotionRecord>,
    stale: &mut Vec<String>,
) {
    for (bin, args) in [
        ("echo-edict-provider-package", &["--check"][..]),
        ("echo-edict-provider-assets", &[][..]),
    ] {
        if let Err(error) = run_wesley_gen(repository_root, bin, args) {
            stale.push(format!("{bin}: {error:#}"));
        }
    }
    let manifest = match fs::read(repository_root.join(PACKAGE_MANIFEST_PATH)) {
        Ok(manifest) => manifest,
        Err(error) => {
            stale.push(format!("{PACKAGE_MANIFEST_PATH}: {error}"));
            return;
        }
    };
    let Some(record) = record else {
        return;
    };
    let raw = sha256_hex(&manifest);
    if raw != record.manifest_raw_sha256 {
        stale.push(format!(
            "{PROMOTION_RECORD_PATH}: manifestRawSha256 {} is not {raw}",
            record.manifest_raw_sha256
        ));
    }
    match manifest_package_digest(&manifest) {
        Ok(package) if package == record.package_artifact_sha256 => {}
        Ok(package) => stale.push(format!(
            "{PROMOTION_RECORD_PATH}: packageArtifactSha256 {} is not {package}",
            record.package_artifact_sha256
        )),
        Err(error) => stale.push(format!("{PACKAGE_MANIFEST_PATH}: {error:#}")),
    }
}

/// Whether the compiled record parses whole; the compile-time digests are
/// approvals only when it does.
pub(crate) fn compiled_record_is_valid() -> bool {
    PromotionRecord::parse(PROMOTION_RECORD).is_ok()
}

fn manifest_package_digest(manifest: &[u8]) -> Result<String> {
    let value: serde_json::Value =
        serde_json::from_slice(manifest).context("provider manifest is not JSON")?;
    let digest = value["provider"]["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("provider manifest has no provider.digest sha256")?;
    Ok(digest.to_owned())
}

fn run_wesley_gen(repository_root: &Path, bin: &str, args: &[&str]) -> Result<()> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let output = Command::new(cargo)
        .current_dir(repository_root)
        .args([
            "run",
            "--quiet",
            "--locked",
            "-p",
            "echo-wesley-gen",
            "--bin",
            bin,
            "--",
        ])
        .args(args)
        .output()
        .with_context(|| format!("failed to start {bin}"))?;
    if !output.status.success() {
        bail!(
            "{bin} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_digests_equal_the_parsed_record() -> Result<()> {
        let record = PromotionRecord::parse(PROMOTION_RECORD)?;
        assert_eq!(
            PROMOTED_LOWERER_SHA256,
            Some(record.lowerer_sha256.as_str())
        );
        assert_eq!(
            PROMOTED_VERIFIER_SHA256,
            Some(record.verifier_sha256.as_str())
        );
        assert_eq!(record.render()?, PROMOTION_RECORD);
        Ok(())
    }

    #[test]
    fn compiled_digests_refuse_a_malformed_or_missing_value() {
        let short = "{\n  \"lowererSha256\": \"abc\"\n}";
        let upper = concat!(
            "{\"lowererSha256\": \"",
            "4559A84F5E003EF1B3EAE1452869A7CD41F03E8115A30E7049DC325AA2103E2E",
            "\"}"
        );
        let long = concat!(
            "{\"lowererSha256\": \"",
            "4559a84f5e003ef1b3eae1452869a7cd41f03e8115a30e7049dc325aa2103e2e0",
            "\"}"
        );
        let good = concat!(
            "{\"lowererSha256\": \"",
            "4559a84f5e003ef1b3eae1452869a7cd41f03e8115a30e7049dc325aa2103e2e",
            "\"}"
        );
        assert_eq!(record_sha256(short, b"lowererSha256"), None);
        assert_eq!(record_sha256(upper, b"lowererSha256"), None);
        assert_eq!(record_sha256(long, b"lowererSha256"), None);
        assert_eq!(record_sha256(good, b"verifierSha256"), None);
        assert_eq!(
            record_sha256(good, b"lowererSha256"),
            Some("4559a84f5e003ef1b3eae1452869a7cd41f03e8115a30e7049dc325aa2103e2e")
        );
    }

    #[test]
    fn parse_refuses_a_tampered_record() {
        let tampered =
            PROMOTION_RECORD.replacen("\"lowererSha256\": \"", "\"lowererSha256\": \"X", 1);
        assert!(PromotionRecord::parse(&tampered).is_err());
        let unknown = PROMOTION_RECORD.replacen('{', "{\n  \"extra\": 1,", 1);
        assert!(PromotionRecord::parse(&unknown).is_err());
    }

    #[test]
    fn a_record_with_intact_digests_but_broken_json_is_refused() {
        let truncated = PROMOTION_RECORD.trim_end().trim_end_matches('}');
        assert!(record_sha256_is_present(truncated));
        assert!(PromotionRecord::parse(truncated).is_err());
        assert!(compiled_record_is_valid());
    }

    fn record_sha256_is_present(text: &str) -> bool {
        text.contains("\"lowererSha256\": \"")
    }

    #[test]
    fn check_reports_a_missing_record_and_keeps_checking() -> Result<()> {
        let root =
            std::env::temp_dir().join(format!("echo-promotion-missing-{}", std::process::id()));
        fs::create_dir_all(&root)?;
        let candidate = include_bytes!(
            "../../schemas/edict-provider/components/v1/verifier.echo-dpo.component.wasm"
        );
        let mut stale = Vec::new();
        check_role(&root, None, ComponentRole::Verifier, candidate, &mut stale);
        assert_eq!(
            stale.len(),
            3,
            "each missing byte path is reported: {stale:?}"
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn one_file_offered_as_both_builds_is_refused() -> Result<()> {
        let directory =
            std::env::temp_dir().join(format!("echo-promotion-alias-{}", std::process::id()));
        fs::create_dir_all(&directory)?;
        let bytes = include_bytes!(
            "../../schemas/edict-provider/components/v1/lowerer.echo-dpo.component.wasm"
        );
        fs::write(directory.join("build1.lowerer.component.wasm"), bytes)?;
        fs::hard_link(
            directory.join("build1.lowerer.component.wasm"),
            directory.join("build2.lowerer.component.wasm"),
        )?;
        let error = read_candidates(&directory)
            .err()
            .map(|error| format!("{error:#}"));
        assert!(
            error
                .as_deref()
                .is_some_and(|text| text.contains("one underlying file")),
            "{error:?}"
        );
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn check_reports_a_tampered_record_digest() -> Result<()> {
        let root =
            std::env::temp_dir().join(format!("echo-promotion-check-{}", std::process::id()));
        let record_path = root.join(PROMOTION_RECORD_PATH);
        fs::create_dir_all(record_path.parent().context("record has a parent")?)?;
        let mut record = PromotionRecord::parse(PROMOTION_RECORD)?;
        record.verifier_sha256 = "0".repeat(64);
        fs::write(&record_path, record.render()?)?;
        let mut stale = Vec::new();
        let candidate = include_bytes!(
            "../../schemas/edict-provider/components/v1/verifier.echo-dpo.component.wasm"
        );
        check_role(
            &root,
            Some(&record),
            ComponentRole::Verifier,
            candidate,
            &mut stale,
        );
        assert!(stale
            .iter()
            .any(|line| line.contains("verifier 0000") && line.contains(PROMOTION_RECORD_PATH)));
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
