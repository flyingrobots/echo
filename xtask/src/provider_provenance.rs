// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the provenance checks `regenerate --write` makes before it
//! records a promotion.
//!
//! Two checks, kept apart from the promotion state itself (echo#1338):
//! - the G4 hash files (`<role>-hash{1,2}.txt`, `sha256sum` format) must name
//!   the SHA-256 of the candidate bytes being promoted;
//! - the commit G4 built must have the same input projection digest as `HEAD`,
//!   each under its own `inputs.paths`, so the bytes are recorded only for
//!   the inputs they were built from.
//!
//! det-gates does not yet record the commit in the candidate artifacts, so
//! `--source-commit` remains an operator assertion until echo#1339 binds it.

use crate::provider_status::inputs_digest;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

/// Checks that both G4 hash files of `role` name `sha256`.
///
/// # Errors
///
/// Fails when a hash file is missing, malformed or names another digest.
pub(crate) fn check_hash_files(directory: &Path, role: &str, sha256: &str) -> Result<()> {
    for build in [1, 2] {
        let path = directory.join(format!("{role}-hash{build}.txt"));
        let text = fs::read_to_string(&path)
            .with_context(|| format!("G4 hash file {} is missing", path.display()))?;
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        let (Some(line), None) = (lines.next(), lines.next()) else {
            bail!(
                "G4 hash file {} does not hold exactly one line",
                path.display()
            );
        };
        let attested = line.split_whitespace().next().unwrap_or_default();
        if attested != sha256 {
            bail!(
                "G4 hash file {} attests {attested:?}, not the {role} candidate {sha256}",
                path.display()
            );
        }
    }
    Ok(())
}

/// Returns `HEAD`'s input digest after checking that `source_commit` has the same one.
///
/// # Errors
///
/// Fails when either commit has no readable projection, or the digests differ.
pub(crate) fn promoted_inputs(repository_root: &Path, source_commit: &str) -> Result<String> {
    let head = inputs_digest(repository_root, "HEAD").context("HEAD has no input projection")?;
    let source = inputs_digest(repository_root, source_commit)
        .with_context(|| format!("G4 source {source_commit} has no input projection"))?;
    if source != head {
        bail!(
            "G4 built {source_commit}, whose inputs ({source}) are not HEAD's ({head}); \
             run G4 on a commit with HEAD's inputs"
        );
    }
    Ok(head)
}
