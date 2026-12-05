// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Tests for the study frontmatter check.

#![allow(clippy::unwrap_used, reason = "test code fails loudly")]

use super::*;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

const SHA: &str = "3a5ff0fdefbed5527659858da4b38deaf75c8163";

struct Repo {
    root: PathBuf,
}

impl Repo {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "xtask-studies-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("docs/spec")).unwrap();
        fs::write(root.join("docs/spec/scheduler.md"), "# Scheduler\n").unwrap();
        fs::create_dir_all(root.join("docs/topics/scheduler/studies/fast")).unwrap();
        fs::write(
            root.join("docs/topics/scheduler/studies/fast/bench.txt"),
            "row\n",
        )
        .unwrap();
        Self { root }
    }

    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        PathBuf::from(relative)
    }

    fn study(&self, frontmatter: &str) -> PathBuf {
        self.write(
            "docs/topics/scheduler/studies/fast.md",
            &format!("---\n{frontmatter}---\n\n# Study\n"),
        )
    }

    fn fields(&self, study: &Path) -> Vec<String> {
        check_study(&self.root, study)
            .unwrap()
            .into_iter()
            .map(|problem| problem.field)
            .collect()
    }
}

fn valid() -> String {
    format!(
        "kind: study\n\
         title: Fast blockers\n\
         date: \"2026-10-21\"\n\
         commit: {SHA}\n\
         machine: Apple M5 Pro, macOS\n\
         toolchain: Rust 1.96.0\n\
         reproduce:\n  - cargo bench -p warp-benches --bench scheduler_conflict_blame\n\
         data:\n  - fast/bench.txt\n\
         spec: docs/spec/scheduler.md\n\
         status: current\n"
    )
}

#[test]
fn a_valid_study_has_no_problems() {
    let repo = Repo::new("valid");
    let study = repo.study(&valid());
    assert_eq!(repo.fields(&study), Vec::<String>::new());
}

#[test]
fn a_study_without_frontmatter_is_reported() {
    let repo = Repo::new("none");
    let study = repo.write("docs/topics/scheduler/studies/fast.md", "# Study\n");
    assert_eq!(repo.fields(&study), vec!["frontmatter".to_owned()]);
}

#[test]
fn each_missing_required_field_is_named() {
    for field in [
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
    ] {
        let repo = Repo::new(&format!("missing-{field}"));
        let kept: String = valid()
            .split_inclusive('\n')
            .filter(|line| !line.starts_with(&format!("{field}:")))
            .filter(|line| !(field == "reproduce" && line.starts_with("  - cargo")))
            .filter(|line| !(field == "data" && line.starts_with("  - fast/")))
            .collect();
        let study = repo.study(&kept);
        assert_eq!(repo.fields(&study), vec![field.to_owned()], "{field}");
    }
}

#[test]
fn a_wrong_kind_is_reported() {
    let repo = Repo::new("kind");
    let study = repo.study(&valid().replace("kind: study", "kind: report"));
    assert_eq!(repo.fields(&study), vec!["kind".to_owned()]);
}

#[test]
fn an_abbreviated_commit_is_reported() {
    let repo = Repo::new("short-commit");
    let study = repo.study(&valid().replace(SHA, "3a5ff0fd"));
    assert_eq!(repo.fields(&study), vec!["commit".to_owned()]);
}

#[test]
fn a_date_that_is_not_a_calendar_date_is_reported() {
    let repo = Repo::new("date");
    let study = repo.study(&valid().replace("2026-10-21", "2026-13-01"));
    assert_eq!(repo.fields(&study), vec!["date".to_owned()]);
}

#[test]
fn an_empty_reproduce_list_is_reported() {
    let repo = Repo::new("reproduce");
    let text = valid().replace(
        "reproduce:\n  - cargo bench -p warp-benches --bench scheduler_conflict_blame\n",
        "reproduce: []\n",
    );
    let study = repo.study(&text);
    assert_eq!(repo.fields(&study), vec!["reproduce".to_owned()]);
}

#[test]
fn a_missing_data_file_is_reported() {
    let repo = Repo::new("data");
    let study = repo.study(&valid().replace("fast/bench.txt", "fast/absent.txt"));
    assert_eq!(repo.fields(&study), vec!["data".to_owned()]);
}

#[test]
fn a_data_path_that_leaves_the_study_directory_is_reported() {
    let repo = Repo::new("escape");
    let study = repo.study(&valid().replace("fast/bench.txt", "../../../spec/scheduler.md"));
    assert_eq!(repo.fields(&study), vec!["data".to_owned()]);
}

#[test]
fn an_empty_data_list_is_allowed() {
    let repo = Repo::new("no-data");
    let study = repo.study(&valid().replace("data:\n  - fast/bench.txt\n", "data: []\n"));
    assert_eq!(repo.fields(&study), Vec::<String>::new());
}

#[test]
fn a_missing_spec_is_reported() {
    let repo = Repo::new("spec");
    let study = repo.study(&valid().replace("docs/spec/scheduler.md", "docs/spec/absent.md"));
    assert_eq!(repo.fields(&study), vec!["spec".to_owned()]);
}

#[test]
fn an_unknown_status_is_reported() {
    let repo = Repo::new("status");
    let study = repo.study(&valid().replace("status: current", "status: draft"));
    assert_eq!(repo.fields(&study), vec!["status".to_owned()]);
}

#[test]
fn superseded_without_a_successor_is_reported() {
    let repo = Repo::new("superseded");
    let study = repo.study(&valid().replace("status: current", "status: superseded"));
    assert_eq!(repo.fields(&study), vec!["superseded_by".to_owned()]);
}

#[test]
fn superseded_with_an_existing_successor_passes() {
    let repo = Repo::new("successor");
    repo.write("docs/topics/scheduler/studies/faster.md", "# Successor\n");
    let study = repo.study(&valid().replace(
        "status: current",
        "status: superseded\nsuperseded_by: docs/topics/scheduler/studies/faster.md",
    ));
    assert_eq!(repo.fields(&study), Vec::<String>::new());
}

#[test]
fn a_current_study_with_a_successor_is_reported() {
    let repo = Repo::new("current-successor");
    let study = repo.study(&valid().replace(
        "status: current",
        "status: current\nsuperseded_by: docs/spec/scheduler.md",
    ));
    assert_eq!(repo.fields(&study), vec!["superseded_by".to_owned()]);
}

#[test]
fn an_unknown_field_is_reported() {
    let repo = Repo::new("unknown");
    let study = repo.study(&format!("{}verified: true\n", valid()));
    assert_eq!(repo.fields(&study), vec!["verified".to_owned()]);
}

#[test]
fn variants_must_name_a_revision_and_listed_data() {
    let repo = Repo::new("variants");
    let good = format!(
        "{}variants:\n  - name: main\n    revision: {SHA}\n    data: [fast/bench.txt]\n",
        valid()
    );
    let study = repo.study(&good);
    assert_eq!(repo.fields(&study), Vec::<String>::new());

    let unlisted = good.replace("data: [fast/bench.txt]", "data: [fast/other.txt]");
    let study = repo.study(&unlisted);
    assert_eq!(repo.fields(&study), vec!["variants".to_owned()]);

    let unnamed = good.replace("  - name: main\n    revision", "  - revision");
    let study = repo.study(&unnamed);
    assert_eq!(repo.fields(&study), vec!["variants".to_owned()]);
}

#[test]
fn studies_are_found_only_under_topic_study_directories() {
    let repo = Repo::new("find");
    repo.study(&valid());
    repo.write("docs/studies/old.md", "# Old\n");
    repo.write("docs/topics/BlockerIndex/studies/camel.md", "# Camel\n");
    repo.write("docs/topics/scheduler/studies/fast/notes.md", "# Nested\n");
    let found = find_studies(&repo.root).unwrap();
    assert_eq!(
        found.studies,
        vec![PathBuf::from("docs/topics/scheduler/studies/fast.md")]
    );
    assert_eq!(
        found.misplaced,
        vec![
            PathBuf::from("docs/studies/old.md"),
            PathBuf::from("docs/topics/BlockerIndex/studies/camel.md"),
        ]
    );
}

#[test]
fn a_spec_outside_the_repository_is_reported() {
    for outside in ["/etc", "../outside.md"] {
        let repo = Repo::new("spec-outside");
        let study = repo.study(&valid().replace("docs/spec/scheduler.md", outside));
        assert_eq!(repo.fields(&study), vec!["spec".to_owned()], "{outside}");
    }
}

#[test]
fn a_successor_outside_the_study_directories_is_reported() {
    let repo = Repo::new("successor-outside");
    let study = repo.study(&valid().replace(
        "status: current",
        "status: superseded\nsuperseded_by: docs/spec/scheduler.md",
    ));
    assert_eq!(repo.fields(&study), vec!["superseded_by".to_owned()]);
}

#[test]
fn yaml_outside_the_supported_subset_is_reported() {
    for text in [
        "kind: study\ntitle: &anchor Fast\n",
        "kind: study\n  title: indented\n",
        "kind: study\nkind: study\n",
        "kind:\n\tstudy\n",
    ] {
        let repo = Repo::new("subset");
        let study = repo.study(text);
        assert_eq!(
            repo.fields(&study),
            vec!["frontmatter".to_owned()],
            "{text}"
        );
    }
}
