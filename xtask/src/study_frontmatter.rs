// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the study frontmatter check (`cargo xtask lint-studies`).

use anyhow::Result;
use std::path::{Path, PathBuf};

/// One frontmatter problem in one study.
#[derive(Debug)]
pub(crate) struct StudyProblem {
    /// Repository-relative study path.
    pub(crate) study: PathBuf,
    /// The frontmatter field at fault, or `frontmatter` for the block itself.
    pub(crate) field: String,
    /// What was expected and what was found.
    pub(crate) detail: String,
}

/// Study files found under `docs/`.
#[derive(Debug, Default)]
pub(crate) struct FoundStudies {
    /// Files at `docs/topics/<topic>/studies/<study>.md`.
    pub(crate) studies: Vec<PathBuf>,
    /// Markdown files in a `studies` directory anywhere else.
    pub(crate) misplaced: Vec<PathBuf>,
}

/// Checks one study's frontmatter.
pub(crate) fn check_study(_repo_root: &Path, _study: &Path) -> Result<Vec<StudyProblem>> {
    Ok(Vec::new())
}

/// Finds study files under `docs/`.
pub(crate) fn find_studies(_repo_root: &Path) -> Result<FoundStudies> {
    Ok(FoundStudies::default())
}

#[cfg(test)]
#[path = "study_frontmatter_tests.rs"]
mod tests;
