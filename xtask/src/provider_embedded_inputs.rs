// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns finding files a component crate compiles in from outside
//! its own directory: `include_bytes!`, `include_str!` and `#[path = ...]`
//! targets that resolve elsewhere in the repository.

use anyhow::{bail, Context, Result};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

const MARKERS: [&str; 3] = ["include_bytes!(", "include_str!(", "#[path = "];

/// Repository-relative files outside `crate_dir` that its library sources
/// (`src/` and `build.rs`) embed. Integration tests, benches and examples
/// never reach the component bytes, so they are not scanned.
///
/// # Errors
///
/// Fails when a source cannot be read, an include is not a string literal,
/// or a target resolves outside the repository.
pub(crate) fn embedded_outside(
    repository_root: &Path,
    crate_dir: &Path,
) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let build_script = repository_root.join(crate_dir).join("build.rs");
    if build_script.is_file() {
        scan_file(repository_root, crate_dir, &build_script, &mut found)?;
    }
    let mut pending = vec![repository_root.join(crate_dir).join("src")];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)
            .with_context(|| format!("failed to list {}", directory.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "target") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                scan_file(repository_root, crate_dir, &path, &mut found)?;
            }
        }
    }
    Ok(found)
}

fn scan_file(
    repository_root: &Path,
    crate_dir: &Path,
    file: &Path,
    found: &mut BTreeSet<String>,
) -> Result<()> {
    let source =
        fs::read_to_string(file).with_context(|| format!("failed to read {}", file.display()))?;
    let base = file.parent().context("source file has a parent")?;
    for marker in MARKERS {
        for (offset, _) in source.match_indices(marker) {
            let rest = source.get(offset + marker.len()..).unwrap_or_default();
            let Some(literal) = leading_literal(rest) else {
                if marker.starts_with("#[") {
                    continue;
                }
                bail!(
                    "{}: `{marker}` without a string literal; inputs cannot be derived",
                    file.display()
                );
            };
            let target = normalize(&base.join(literal));
            let relative = target.strip_prefix(repository_root).with_context(|| {
                format!(
                    "{}: {literal} resolves outside the repository",
                    file.display()
                )
            })?;
            if !relative.starts_with(crate_dir) {
                found.insert(relative.display().to_string());
            }
        }
    }
    Ok(())
}

/// The string literal at the start of `text`, after whitespace.
fn leading_literal(text: &str) -> Option<&str> {
    let text = text.trim_start().strip_prefix('"')?;
    text.split_once('"').map(|(literal, _)| literal)
}

fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_includes_outside_the_crate_and_ignores_inside_ones() -> Result<()> {
        let root = std::env::temp_dir().join(format!("echo-embedded-{}", std::process::id()));
        let source = root.join("crates/a/src");
        fs::create_dir_all(&source)?;
        fs::write(
            source.join("lib.rs"),
            "const A: &[u8] = include_bytes!(\n    \"../../../schemas/x.cbor\"\n);\n\
             const B: &str = include_str!(\"../resources/y.txt\");\n\
             #[path = \"../../b/tests/m.rs\"]\nmod m;\n",
        )?;
        let found = embedded_outside(&root, Path::new("crates/a"))?;
        fs::remove_dir_all(&root)?;
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            vec![
                "crates/b/tests/m.rs".to_owned(),
                "schemas/x.cbor".to_owned()
            ]
        );
        Ok(())
    }

    #[test]
    fn a_non_literal_include_is_refused() -> Result<()> {
        let root = std::env::temp_dir().join(format!("echo-embedded-bad-{}", std::process::id()));
        let source = root.join("crates/a/src");
        fs::create_dir_all(&source)?;
        fs::write(
            source.join("lib.rs"),
            "const A: &[u8] = include_bytes!(concat!(\"x\"));\n",
        )?;
        let result = embedded_outside(&root, Path::new("crates/a"));
        fs::remove_dir_all(&root)?;
        assert!(result.is_err());
        Ok(())
    }
}
