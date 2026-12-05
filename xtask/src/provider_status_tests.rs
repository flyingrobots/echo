// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Tests for the promotion state, on throwaway git repositories.

use super::*;
use crate::provider_promotion::G4Run;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const LIST: &str = "\
# fixture list
path crates/lowerer/**
path rust-toolchain*
lock serde 1.0.0 aaaa
";

const FILLER: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// A throwaway repository holding a fixture list and record.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "echo-status-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root)?;
        let fixture = Self { root };
        fixture.git(&["init", "-q", "-b", "main"])?;
        fixture.git(&["config", "user.email", "fixture@example.invalid"])?;
        fixture.git(&["config", "user.name", "fixture"])?;
        fixture.git(&["config", "commit.gpgsign", "false"])?;
        fixture.write(INPUTS_PATH, LIST)?;
        fixture.write("crates/lowerer/src/lib.rs", "pub fn lower() {}\n")?;
        fixture.write("crates/lowerer/tests/t.rs", "#[test] fn t() {}\n")?;
        fixture.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.96.0\"\n")?;
        fixture.write("docs/guide.md", "# Guide\n")?;
        fixture.commit("base")?;
        fixture.promote()?;
        Ok(fixture)
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(git(&self.root, args)?)?.trim().to_owned())
    }

    fn write(&self, path: &str, text: &str) -> Result<()> {
        let path = self.root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)?;
        Ok(())
    }

    fn commit(&self, message: &str) -> Result<String> {
        self.git(&["add", "-A"])?;
        self.git(&["commit", "-q", "--allow-empty", "-m", message])?;
        self.git(&["rev-parse", "HEAD"])
    }

    /// Records the head's projection digest and commits the record.
    fn promote(&self) -> Result<String> {
        let record = PromotionRecord {
            api_version: "echo.provider-component-promotion/v1".to_owned(),
            g4: G4Run {
                run_id: 1,
                source_commit: self.git(&["rev-parse", "HEAD"])?,
                lowerer_candidate_sha256: [FILLER.to_owned(), FILLER.to_owned()],
                verifier_candidate_sha256: [FILLER.to_owned(), FILLER.to_owned()],
            },
            inputs: inputs_digest(&self.root, "HEAD")?,
            lowerer_sha256: FILLER.to_owned(),
            verifier_sha256: FILLER.to_owned(),
            package_artifact_sha256: FILLER.to_owned(),
            manifest_raw_sha256: FILLER.to_owned(),
        };
        self.write(PROMOTION_RECORD_PATH, &record.render()?)?;
        self.commit("promote")
    }

    fn status(&self, rev: &str) -> Result<PromotionState> {
        promotion_status(&self.root, rev)
    }

    /// Runs the shell twin with `args` and returns its trimmed stdout and exit code.
    fn script(&self, args: &[&str]) -> Result<(String, Option<i32>)> {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/component-promotion-status.sh");
        let output = Command::new("bash")
            .arg(script)
            .args(args)
            .current_dir(&self.root)
            .output()?;
        Ok((
            String::from_utf8(output.stdout)?.trim().to_owned(),
            output.status.code(),
        ))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_promoted_commit_is_current() -> Result<()> {
    let fixture = Fixture::new("promoted")?;
    assert_eq!(fixture.status("HEAD")?, PromotionState::Current);
    Ok(())
}

#[test]
fn a_lowerer_source_change_is_pending() -> Result<()> {
    let fixture = Fixture::new("lowerer")?;
    fixture.write(
        "crates/lowerer/src/lib.rs",
        "pub fn lower() { let _ = 1; }\n",
    )?;
    let commit = fixture.commit("change the lowerer")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Pending);
    Ok(())
}

#[test]
fn a_docs_only_change_stays_current() -> Result<()> {
    let fixture = Fixture::new("docs")?;
    fixture.write("docs/guide.md", "# Guide\n\nMore.\n")?;
    let commit = fixture.commit("docs")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Current);
    Ok(())
}

#[test]
fn a_lock_entry_change_is_pending() -> Result<()> {
    let fixture = Fixture::new("lock")?;
    fixture.write(INPUTS_PATH, &LIST.replace("aaaa", "bbbb"))?;
    let commit = fixture.commit("re-resolve serde")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Pending);
    Ok(())
}

#[test]
fn a_removed_input_file_is_pending() -> Result<()> {
    let fixture = Fixture::new("removed")?;
    fixture.git(&["rm", "-q", "crates/lowerer/tests/t.rs"])?;
    let commit = fixture.commit("drop a lowerer file")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Pending);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_mode_change_of_an_input_is_pending() -> Result<()> {
    let fixture = Fixture::new("mode")?;
    let source = fixture.root.join("crates/lowerer/src/lib.rs");
    let mut permissions = fs::metadata(&source)?.permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&source, permissions)?;
    let commit = fixture.commit("make a source executable")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Pending);
    Ok(())
}

#[test]
fn a_malformed_record_is_an_error_not_current() -> Result<()> {
    let fixture = Fixture::new("malformed")?;
    fixture.write(PROMOTION_RECORD_PATH, "{\"inputs\": \"broken\"}\n")?;
    let commit = fixture.commit("break the record")?;
    assert!(fixture.status(&commit).is_err());
    let (_, code) = fixture.script(&[&commit])?;
    assert_eq!(code, Some(1), "the script fails on a malformed record");
    Ok(())
}

#[test]
fn the_script_and_xtask_agree_on_state_and_digest() -> Result<()> {
    let fixture = Fixture::new("agree")?;
    let promoted = fixture.git(&["rev-parse", "HEAD"])?;
    fixture.write("docs/guide.md", "# Guide\n\nMore.\n")?;
    let docs = fixture.commit("docs")?;
    fixture.write(
        "crates/lowerer/src/lib.rs",
        "pub fn lower() { let _ = 2; }\n",
    )?;
    let lowerer = fixture.commit("change the lowerer")?;
    fixture.write("crates/lowerer/src/added.rs", "pub fn added() {}\n")?;
    let added = fixture.commit("add a lowerer file")?;
    fixture.git(&["rm", "-q", "crates/lowerer/tests/t.rs"])?;
    let removed = fixture.commit("remove a lowerer file")?;
    fixture.write(INPUTS_PATH, &LIST.replace("aaaa", "dddd"))?;
    let lock = fixture.commit("re-resolve serde")?;
    let mut witnesses = 0;
    for (commit, code) in [
        (&promoted, 0),
        (&docs, 0),
        (&lowerer, 3),
        (&added, 3),
        (&removed, 3),
        (&lock, 3),
    ] {
        let state = fixture.status(commit)?;
        assert_eq!(
            fixture.script(&[commit])?,
            (state.word().to_owned(), Some(code))
        );
        let digest = fixture.script(&["--digest", commit])?;
        assert_eq!(digest, (inputs_digest(&fixture.root, commit)?, Some(0)));
        witnesses += 1;
    }
    assert_eq!(witnesses, 6);
    Ok(())
}

#[test]
fn globs_follow_the_generator_grammar() {
    let cases: [(&str, &str, bool); 10] = [
        ("crates/a/**", "crates/a/src/lib.rs", true),
        ("crates/a/**", "crates/a", false),
        ("crates/a/**", "crates/ab/src/lib.rs", false),
        ("rust-toolchain*", "rust-toolchain.toml", true),
        ("rust-toolchain*", "rust-toolchain", true),
        ("rust-toolchain*", "sub/rust-toolchain.toml", false),
        (".cargo/config*", ".cargo/config.toml", true),
        (".cargo/config*", ".cargo/config.d/x.toml", false),
        ("Cargo.toml", "Cargo.toml", true),
        ("Cargo.toml", "crates/a/Cargo.toml", false),
    ];
    for (glob, path, expected) in cases {
        assert_eq!(
            glob_matches(glob.as_bytes(), path.as_bytes()),
            expected,
            "{glob} vs {path}"
        );
    }
}

// Provenance checks of `regenerate --write` (provider_provenance), which bind
// the recorded digest to the commit G4 built.

#[test]
fn a_g4_source_with_the_same_inputs_is_accepted() -> Result<()> {
    let fixture = Fixture::new("source-same")?;
    let source = fixture.git(&["rev-parse", "HEAD"])?;
    fixture.write("docs/guide.md", "# Guide\n\nLater.\n")?;
    fixture.commit("docs after the G4 run")?;
    let inputs = crate::provider_provenance::promoted_inputs(&fixture.root, &source)?;
    assert_eq!(inputs, inputs_digest(&fixture.root, "HEAD")?);
    Ok(())
}

#[test]
fn a_g4_source_with_other_inputs_is_refused() -> Result<()> {
    let fixture = Fixture::new("source-other")?;
    let source = fixture.git(&["rev-parse", "HEAD"])?;
    fixture.write(
        "crates/lowerer/src/lib.rs",
        "pub fn lower() { let _ = 3; }\n",
    )?;
    fixture.commit("lowerer changed after the G4 run")?;
    let error = crate::provider_provenance::promoted_inputs(&fixture.root, &source)
        .err()
        .map(|error| format!("{error:#}"));
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("are not HEAD's")),
        "{error:?}"
    );
    Ok(())
}

#[test]
fn a_g4_source_with_another_lock_resolution_is_refused() -> Result<()> {
    let fixture = Fixture::new("source-lock")?;
    let source = fixture.git(&["rev-parse", "HEAD"])?;
    fixture.write(INPUTS_PATH, &LIST.replace("aaaa", "cccc"))?;
    fixture.commit("re-resolved after the G4 run")?;
    assert!(crate::provider_provenance::promoted_inputs(&fixture.root, &source).is_err());
    Ok(())
}

#[test]
fn g4_hash_files_must_name_the_candidate() -> Result<()> {
    let fixture = Fixture::new("hash-files")?;
    let directory = fixture.root.join("candidates");
    fs::create_dir_all(&directory)?;
    let check = || crate::provider_provenance::check_hash_files(&directory, "lowerer", FILLER);
    assert!(check().is_err(), "missing hash files are refused");
    fixture.write(
        "candidates/lowerer-hash1.txt",
        &format!("{FILLER}  x.wasm\n"),
    )?;
    fixture.write(
        "candidates/lowerer-hash2.txt",
        &format!("{}  x.wasm\n", "2".repeat(64)),
    )?;
    assert!(
        check().is_err(),
        "a hash file naming another digest is refused"
    );
    fixture.write(
        "candidates/lowerer-hash2.txt",
        &format!("{FILLER}  x.wasm\n"),
    )?;
    check()?;
    Ok(())
}

// Inputs outside the contract: both entry points must refuse them alike
// (Baker Street round 1 on PR #1394).

impl Fixture {
    /// Adds a blob at a raw byte path through the index and commits it.
    #[cfg(unix)]
    fn commit_raw_path(&self, path: &[u8], message: &str) -> Result<String> {
        use std::os::unix::ffi::OsStrExt;
        // `git` runs with a null stdin, so this hashes the empty blob.
        let oid = self.git(&["hash-object", "-w", "--stdin"])?;
        let mut cacheinfo = std::ffi::OsString::from(format!("100644,{oid},"));
        cacheinfo.push(std::ffi::OsStr::from_bytes(path));
        let status = Command::new("git")
            .current_dir(&self.root)
            .args(["update-index", "--add", "--cacheinfo"])
            .arg(cacheinfo)
            .status()?;
        assert!(status.success(), "git update-index failed");
        self.git(&["commit", "-q", "-m", message])?;
        self.git(&["rev-parse", "HEAD"])
    }

    /// Asserts that xtask and the script both refuse `commit`.
    fn assert_both_refuse(&self, commit: &str) -> Result<()> {
        let xtask = self.status(commit);
        assert!(xtask.is_err(), "xtask accepted {commit}: {xtask:?}");
        assert_eq!(
            self.script(&[commit])?.1,
            Some(1),
            "the script accepted {commit}"
        );
        Ok(())
    }
}

#[test]
fn a_record_not_in_canonical_form_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("noncanonical")?;
    let record = fs::read_to_string(fixture.root.join(PROMOTION_RECORD_PATH))?;
    fixture.write(
        PROMOTION_RECORD_PATH,
        &record.replace("\"runId\": 1,", "\"runId\": 1.0e0,"),
    )?;
    let float = fixture.commit("a float run id")?;
    fixture.assert_both_refuse(&float)?;
    fixture.write(PROMOTION_RECORD_PATH, record.trim_end())?;
    let unterminated = fixture.commit("no final newline")?;
    fixture.assert_both_refuse(&unterminated)?;
    Ok(())
}

#[test]
fn a_run_id_of_two_to_the_fifty_three_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("runid")?;
    let record = fs::read_to_string(fixture.root.join(PROMOTION_RECORD_PATH))?;
    fixture.write(
        PROMOTION_RECORD_PATH,
        &record.replace("\"runId\": 1,", "\"runId\": 9007199254740992,"),
    )?;
    let commit = fixture.commit("a run id jq cannot hold exactly")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

#[test]
fn a_list_with_carriage_returns_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("crlf")?;
    fixture.write(INPUTS_PATH, &LIST.replace('\n', "\r\n"))?;
    let commit = fixture.commit("CRLF list")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_path_holding_the_record_separator_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("separator")?;
    let commit = fixture.commit_raw_path(b"docs/odd\x1ename.md", "odd path")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_utf8_paths_are_refused_only_when_they_are_inputs() -> Result<()> {
    let fixture = Fixture::new("non-utf8")?;
    let outside = fixture.commit_raw_path(b"docs/caf\xe9.md", "non-UTF-8 docs path")?;
    assert_eq!(fixture.status(&outside)?, PromotionState::Current);
    assert_eq!(
        fixture.script(&[&outside])?,
        ("current".to_owned(), Some(0))
    );
    let inside = fixture.commit_raw_path(b"crates/lowerer/caf\xe9.rs", "non-UTF-8 input")?;
    fixture.assert_both_refuse(&inside)?;
    Ok(())
}

#[test]
fn a_record_with_reordered_keys_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("reordered")?;
    let record = fs::read_to_string(fixture.root.join(PROMOTION_RECORD_PATH))?;
    let api = "  \"apiVersion\": \"echo.provider-component-promotion/v1\",\n";
    let reordered =
        record
            .replacen(api, "", 1)
            .replacen("  \"inputs\"", &format!("{api}  \"inputs\""), 1);
    assert_ne!(reordered, record);
    fixture.write(PROMOTION_RECORD_PATH, &reordered)?;
    let commit = fixture.commit("apiVersion after g4")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

#[test]
fn a_source_commit_that_is_not_an_object_id_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("source-id")?;
    let record = fs::read_to_string(fixture.root.join(PROMOTION_RECORD_PATH))?;
    let source = fixture.git(&["rev-parse", "HEAD~1"])?;
    fixture.write(PROMOTION_RECORD_PATH, &record.replace(&source, "main"))?;
    let commit = fixture.commit("a branch name as the source")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

#[test]
fn a_g4_hash_file_with_extra_lines_is_refused() -> Result<()> {
    let fixture = Fixture::new("hash-extra")?;
    for build in [1, 2] {
        fixture.write(
            &format!("candidates/lowerer-hash{build}.txt"),
            &format!("{FILLER}  x.wasm\n{}  y.wasm\n", "2".repeat(64)),
        )?;
    }
    let directory = fixture.root.join("candidates");
    assert!(crate::provider_provenance::check_hash_files(&directory, "lowerer", FILLER).is_err());
    Ok(())
}

#[test]
fn a_list_holding_a_nul_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("nul")?;
    fixture.write(INPUTS_PATH, &LIST.replace("aaaa", "aa\0aa"))?;
    let commit = fixture.commit("NUL in the list")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

#[test]
fn a_list_that_is_not_utf8_is_refused_by_both() -> Result<()> {
    let fixture = Fixture::new("list-utf8")?;
    let mut bytes = LIST.as_bytes().to_vec();
    bytes.extend_from_slice(b"lock foo\xff 1.0.0 aaaa\n");
    fs::write(fixture.root.join(INPUTS_PATH), bytes)?;
    let commit = fixture.commit("non-UTF-8 list")?;
    fixture.assert_both_refuse(&commit)?;
    Ok(())
}

/// The repository's committed input list.
fn committed_list() -> Result<String> {
    Ok(fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(INPUTS_PATH),
    )?)
}

#[test]
fn a_build_driver_only_edit_under_the_committed_list_is_pending() -> Result<()> {
    // echo#1395: G4 builds with the whole xtask binary, so editing xtask's
    // entry point must not leave `status` at a false `current`.
    let fixture = Fixture::new("driver")?;
    fixture.write(INPUTS_PATH, &committed_list()?)?;
    fixture.write("xtask/src/main.rs", "fn main() {}\n")?;
    fixture.commit("adopt the committed list")?;
    fixture.promote()?;
    fixture.write("xtask/src/main.rs", "fn main() { let _ = 1; }\n")?;
    let commit = fixture.commit("edit the build driver")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Pending);
    assert_eq!(fixture.script(&[&commit])?.1, Some(3));
    Ok(())
}

#[test]
fn a_lock_source_change_with_the_same_checksum_is_pending() -> Result<()> {
    // echo#1395: a re-resolution to another source keeps name, version and
    // checksum; only the source field of the lock line differs.
    let fixture = Fixture::new("lock-source")?;
    let list = LIST.replace(
        "lock serde 1.0.0 aaaa",
        "lock serde 1.0.0 registry+https://a.example/index aaaa",
    );
    fixture.write(INPUTS_PATH, &list)?;
    fixture.commit("name the source")?;
    fixture.promote()?;
    fixture.write(INPUTS_PATH, &list.replace("a.example", "b.example"))?;
    let commit = fixture.commit("re-resolve serde from another source")?;
    assert_eq!(fixture.status(&commit)?, PromotionState::Pending);
    assert_eq!(fixture.script(&[&commit])?.1, Some(3));
    Ok(())
}
