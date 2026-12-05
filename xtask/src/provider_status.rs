// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the provider components' promotion state.
//!
//! A commit is `current` when the `inputs` digest in its `promotion.json`
//! equals the digest of its own input projection, and `pending` otherwise.
//! The projection is read from git objects alone: every tracked entry whose
//! path matches a `path` glob of the commit's `inputs.paths`, as
//! `<mode> <oid>\t<path>`, plus that list's `lock` lines verbatim. No build
//! and no working tree are involved, so `scripts/component-promotion-status.sh`
//! computes the same digest with git and a shell.

use crate::provider_inputs::INPUTS_PATH;
use crate::provider_promotion::{PromotionRecord, PROMOTION_RECORD_PATH};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;

/// First line of every projection; names the digest algorithm.
const PROJECTION_VERSION: &str = "echo.provider-component-inputs/v1";

/// Whether a commit's component bytes are promoted for its inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PromotionState {
    /// The record's `inputs` digest equals the commit's input projection.
    Current,
    /// The inputs changed since the recorded promotion.
    Pending,
}

impl PromotionState {
    /// The word `status` prints.
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Pending => "pending",
        }
    }
}

/// Runs git in `repository_root` and returns its stdout.
fn git(repository_root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .current_dir(repository_root)
        .args(args)
        .output()
        .context("failed to start git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

/// Reads one file of commit `rev` as UTF-8.
fn read_at(repository_root: &Path, rev: &str, path: &str) -> Result<String> {
    let bytes = git(
        repository_root,
        &["cat-file", "blob", &format!("{rev}:{path}")],
    )
    .with_context(|| format!("{path} is missing at {rev}"))?;
    String::from_utf8(bytes).with_context(|| format!("{path} at {rev} is not UTF-8"))
}

/// Resolves `rev` to a full commit id.
fn resolve_commit(repository_root: &Path, rev: &str) -> Result<String> {
    let spec = format!("{rev}^{{commit}}");
    let out = git(
        repository_root,
        &["rev-parse", "--verify", "--quiet", &spec],
    )
    .with_context(|| format!("{rev} is not a commit"))?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// Whether `path` matches `glob` under the generator's grammar: `**` matches
/// any characters including `/`, `*` any characters except `/`, everything
/// else itself; the whole path must match.
pub(crate) fn glob_matches(glob: &[u8], path: &[u8]) -> bool {
    match glob {
        [] => path.is_empty(),
        [b'*', b'*', rest @ ..] => {
            (0..=path.len()).any(|at| path.get(at..).is_some_and(|tail| glob_matches(rest, tail)))
        }
        [b'*', rest @ ..] => {
            let segment = path
                .iter()
                .position(|byte| *byte == b'/')
                .unwrap_or(path.len());
            (0..=segment).any(|at| path.get(at..).is_some_and(|tail| glob_matches(rest, tail)))
        }
        [literal, rest @ ..] => match path {
            [first, tail @ ..] if first == literal => glob_matches(rest, tail),
            _ => false,
        },
    }
}

/// The input projection of tree `rev`, under the list `inputs`.
///
/// The text is the version line, then the sorted, deduplicated entry and
/// `lock` lines, joined by `\n` with no final newline.
///
/// # Errors
///
/// Fails when git fails, a list line is not `path` or `lock`, or a matching
/// path holds a newline.
pub(crate) fn projection(repository_root: &Path, rev: &str, inputs: &str) -> Result<String> {
    let mut globs = Vec::new();
    let mut lines = Vec::new();
    for line in inputs.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(glob) = line.strip_prefix("path ") {
            globs.push(glob.as_bytes());
        } else if line.starts_with("lock ") {
            lines.push(line.to_owned());
        } else {
            bail!("{INPUTS_PATH}: unknown line {line:?}");
        }
    }
    let tree = git(
        repository_root,
        &["ls-tree", "-r", "-z", "--full-tree", rev],
    )?;
    for entry in tree
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let text = std::str::from_utf8(entry).context("git ls-tree entry is not UTF-8")?;
        let (meta, path) = text
            .split_once('\t')
            .with_context(|| format!("git ls-tree entry {text:?} has no path"))?;
        if !globs.iter().any(|glob| glob_matches(glob, path.as_bytes())) {
            continue;
        }
        if path.contains('\n') {
            bail!("input path {path:?} holds a newline");
        }
        let mut fields = meta.split(' ');
        let (Some(mode), Some(_kind), Some(oid)) = (fields.next(), fields.next(), fields.next())
        else {
            bail!("git ls-tree entry {text:?} is malformed");
        };
        lines.push(format!("{mode} {oid}\t{path}"));
    }
    lines.sort_unstable();
    lines.dedup();
    let mut text = PROJECTION_VERSION.to_owned();
    for line in lines {
        text.push('\n');
        text.push_str(&line);
    }
    Ok(text)
}

/// SHA-256 of [`projection`] for commit `rev` under its own `inputs.paths`.
///
/// # Errors
///
/// Fails when `rev` is not a commit, has no input list, or git fails.
pub(crate) fn inputs_digest(repository_root: &Path, rev: &str) -> Result<String> {
    let commit = resolve_commit(repository_root, rev)?;
    let inputs = read_at(repository_root, &commit, INPUTS_PATH)?;
    let text = projection(repository_root, &commit, &inputs)?;
    Ok(hex::encode(Sha256::digest(text.as_bytes())))
}

/// The promotion state of commit `rev`.
///
/// # Errors
///
/// Fails when `rev` is not a commit, or its record or list is missing or
/// malformed. A broken record is an error, never `current`.
pub(crate) fn promotion_status(repository_root: &Path, rev: &str) -> Result<PromotionState> {
    let commit = resolve_commit(repository_root, rev)?;
    let record = PromotionRecord::parse(&read_at(repository_root, &commit, PROMOTION_RECORD_PATH)?)
        .with_context(|| format!("{PROMOTION_RECORD_PATH} at {commit}"))?;
    if record.inputs == inputs_digest(repository_root, &commit)? {
        Ok(PromotionState::Current)
    } else {
        Ok(PromotionState::Pending)
    }
}

#[cfg(test)]
#[path = "provider_status_tests.rs"]
mod tests;
