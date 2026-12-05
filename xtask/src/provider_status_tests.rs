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
