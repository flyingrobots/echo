// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the study frontmatter check (`cargo xtask lint-studies`).

use anyhow::{bail, Context, Result};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use yaml_rust2::yaml::Hash;
use yaml_rust2::{Yaml, YamlLoader};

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

/// Every field a study's frontmatter may carry, in schema order.
const FIELDS: [&str; 12] = [
    "kind",
    "title",
    "date",
    "commit",
    "machine",
    "toolchain",
    "reproduce",
    "data",
    "spec",
    "status",
    "superseded_by",
    "variants",
];

/// Fields every study must carry.
const REQUIRED: [&str; 10] = [
    "kind",
    "title",
    "date",
    "commit",
    "machine",
    "toolchain",
    "reproduce",
    "data",
    "spec",
    "status",
];

/// Collects the problems found in one study.
struct Problems<'a> {
    study: &'a Path,
    found: Vec<StudyProblem>,
}

impl Problems<'_> {
    fn add(&mut self, field: &str, detail: impl Into<String>) {
        self.found.push(StudyProblem {
            study: self.study.to_path_buf(),
            field: field.to_owned(),
            detail: detail.into(),
        });
    }
}

/// Returns the YAML text between the opening and closing `---` lines, when the
/// file starts with a frontmatter block.
fn frontmatter_text(markdown: &str) -> Option<String> {
    let mut lines = markdown.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut yaml = String::new();
    for line in lines {
        if line.trim_end() == "---" {
            return Some(yaml);
        }
        yaml.push_str(line);
        yaml.push('\n');
    }
    None
}

fn text_field<'y>(map: &'y Hash, field: &str) -> Option<&'y str> {
    map.get(&Yaml::String(field.to_owned()))
        .and_then(Yaml::as_str)
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_calendar_date(value: &str) -> bool {
    let mut parts = value.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (year.parse(), month.parse::<u8>(), day.parse()) else {
        return false;
    };
    time::Month::try_from(month)
        .is_ok_and(|month| time::Date::from_calendar_date(year, month, day).is_ok())
}

/// Returns `entry` as a path when it has only plain components: no root, no
/// `.` or `..`, so joining it to a directory stays below that directory.
fn plain_relative(entry: &str) -> Option<&Path> {
    let relative = Path::new(entry);
    let plain = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    (plain && !entry.is_empty()).then_some(relative)
}

/// Checks one study's frontmatter. `study` is relative to `repo_root`.
pub(crate) fn check_study(repo_root: &Path, study: &Path) -> Result<Vec<StudyProblem>> {
    let path = repo_root.join(study);
    let markdown = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut problems = Problems {
        study,
        found: Vec::new(),
    };
    let Some(yaml) = frontmatter_text(&markdown) else {
        problems.add("frontmatter", "the file must start with a `---` YAML block");
        return Ok(problems.found);
    };
    let map = match YamlLoader::load_from_str(&yaml) {
        Ok(documents) => {
            if let Some(Yaml::Hash(map)) = documents.into_iter().next() {
                map
            } else {
                problems.add("frontmatter", "the YAML block must be a mapping");
                return Ok(problems.found);
            }
        }
        Err(error) => {
            problems.add("frontmatter", format!("invalid YAML: {error}"));
            return Ok(problems.found);
        }
    };

    for key in map.keys() {
        match key.as_str() {
            Some(name) if FIELDS.contains(&name) => {}
            Some(name) => problems.add(name, "unknown field"),
            None => problems.add("frontmatter", "every key must be a string"),
        }
    }
    for field in REQUIRED {
        if !map.contains_key(&Yaml::String(field.to_owned())) {
            problems.add(field, "required field is missing");
        }
    }

    let present = |field: &str| map.contains_key(&Yaml::String(field.to_owned()));
    if present("kind") && text_field(&map, "kind") != Some("study") {
        problems.add("kind", "must be `study`");
    }
    for field in ["title", "machine", "toolchain"] {
        if present(field) && text_field(&map, field).is_none_or(|text| text.trim().is_empty()) {
            problems.add(field, "must be a non-empty string");
        }
    }
    if present("date") && !text_field(&map, "date").is_some_and(is_calendar_date) {
        problems.add("date", "must be a quoted calendar date, \"YYYY-MM-DD\"");
    }
    if present("commit") && !text_field(&map, "commit").is_some_and(is_full_sha) {
        problems.add(
            "commit",
            "must be the full 40-character lowercase commit SHA",
        );
    }

    if present("reproduce") {
        let commands = string_list(&map, "reproduce");
        if commands.as_ref().is_none_or(Vec::is_empty) {
            problems.add("reproduce", "must be a non-empty list of command strings");
        }
    }

    let study_dir = path.parent().unwrap_or(repo_root);
    let data = string_list(&map, "data");
    if present("data") {
        match &data {
            None => problems.add("data", "must be a list of paths relative to the study"),
            Some(entries) => {
                for entry in entries {
                    match plain_relative(entry).map(|relative| study_dir.join(relative)) {
                        Some(file) if file.is_file() => {}
                        Some(_) => problems.add("data", format!("`{entry}` does not exist")),
                        None => problems.add(
                            "data",
                            format!(
                                "`{entry}` must be a relative path below the study's directory"
                            ),
                        ),
                    }
                }
            }
        }
    }

    if present("spec") {
        match text_field(&map, "spec") {
            Some(spec) => match plain_relative(spec) {
                Some(relative) if repo_root.join(relative).exists() => {}
                Some(_) => problems.add("spec", format!("`{spec}` does not exist")),
                None => problems.add(
                    "spec",
                    format!("`{spec}` must be a repository-relative path"),
                ),
            },
            None => problems.add("spec", "must be a repository-relative path"),
        }
    }

    let status = text_field(&map, "status");
    if present("status") && !matches!(status, Some("current" | "superseded")) {
        problems.add("status", "must be `current` or `superseded`");
    }
    let successor = text_field(&map, "superseded_by");
    match (status, present("superseded_by")) {
        (Some("superseded"), false) => {
            problems.add("superseded_by", "required when `status` is `superseded`");
        }
        (Some("superseded"), true) => match successor {
            Some(next)
                if plain_relative(next).is_some_and(|relative| {
                    is_topic_study(relative) && repo_root.join(relative).is_file()
                }) => {}
            _ => problems.add("superseded_by", "must name an existing successor study"),
        },
        (_, true) => problems.add(
            "superseded_by",
            "allowed only when `status` is `superseded`",
        ),
        (_, false) => {}
    }

    if present("variants") {
        check_variants(&map, data.as_deref().unwrap_or_default(), &mut problems);
    }
    Ok(problems.found)
}

fn string_list(map: &Hash, field: &str) -> Option<Vec<String>> {
    map.get(&Yaml::String(field.to_owned()))?
        .as_vec()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn check_variants(map: &Hash, data: &[String], problems: &mut Problems<'_>) {
    let Some(variants) = map
        .get(&Yaml::String("variants".to_owned()))
        .and_then(Yaml::as_vec)
    else {
        problems.add("variants", "must be a list of mappings");
        return;
    };
    for (index, variant) in variants.iter().enumerate() {
        let Some(variant) = variant.as_hash() else {
            problems.add("variants", format!("entry {index} must be a mapping"));
            continue;
        };
        for field in ["name", "revision"] {
            if text_field(variant, field).is_none_or(|text| text.trim().is_empty()) {
                problems.add(
                    "variants",
                    format!("entry {index} needs a non-empty `{field}`"),
                );
            }
        }
        match string_list(variant, "data") {
            Some(files) => {
                for file in files.iter().filter(|file| !data.contains(file)) {
                    problems.add(
                        "variants",
                        format!("entry {index} names `{file}`, which is not in `data`"),
                    );
                }
            }
            None => problems.add("variants", format!("entry {index} needs a `data` list")),
        }
    }
}

/// Returns true when `name` is a lowercase-kebab directory name.
fn is_kebab(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Finds study files under `docs/`: every Markdown file whose parent directory
/// is named `studies`.
pub(crate) fn find_studies(repo_root: &Path) -> Result<FoundStudies> {
    let mut found = FoundStudies::default();
    let mut pending = vec![PathBuf::from("docs")];
    while let Some(relative) = pending.pop() {
        let dir = repo_root.join(&relative);
        let entries =
            std::fs::read_dir(&dir).with_context(|| format!("failed to read {}", dir.display()))?;
        for entry in entries {
            let entry = entry.with_context(|| format!("failed to read {}", dir.display()))?;
            let child = relative.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                pending.push(child);
            } else if child.extension() == Some(OsStr::new("md"))
                && relative.file_name() == Some(OsStr::new("studies"))
            {
                if is_topic_study(&child) {
                    found.studies.push(child);
                } else {
                    found.misplaced.push(child);
                }
            }
        }
    }
    found.studies.sort();
    found.misplaced.sort();
    Ok(found)
}

/// True for `docs/topics/<kebab-topic>/studies/<study>.md`.
fn is_topic_study(path: &Path) -> bool {
    let parts: Vec<_> = path.components().map(Component::as_os_str).collect();
    matches!(
        parts.as_slice(),
        [docs, topics, topic, studies, _]
            if *docs == "docs"
                && *topics == "topics"
                && *studies == "studies"
                && topic.to_str().is_some_and(is_kebab)
    )
}

/// Arguments for `cargo xtask lint-studies`.
#[derive(clap::Args, Debug)]
pub(crate) struct LintStudiesArgs {
    /// Repository root to check (default: the current directory).
    #[arg(long, default_value = ".")]
    pub(crate) root: PathBuf,
}

/// Checks every study under `docs/` and fails when any problem is found.
pub(crate) fn run_lint_studies(args: &LintStudiesArgs) -> Result<()> {
    let found = find_studies(&args.root)?;
    let mut failures = 0_usize;
    for misplaced in &found.misplaced {
        println!(
            "lint-studies: {}: a study must live at docs/topics/<lowercase-kebab-topic>/studies/<study>.md",
            misplaced.display()
        );
        failures += 1;
    }
    for study in &found.studies {
        for problem in check_study(&args.root, study)? {
            println!(
                "lint-studies: {}: `{}`: {}",
                problem.study.display(),
                problem.field,
                problem.detail
            );
            failures += 1;
        }
    }
    if failures > 0 {
        bail!("lint-studies: {failures} problem(s)");
    }
    println!("lint-studies: {} study file(s) valid", found.studies.len());
    Ok(())
}

#[cfg(test)]
#[path = "study_frontmatter_tests.rs"]
mod tests;
