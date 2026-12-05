// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Fixtures for the embedded-input scan (flyingrobots/echo#1393).

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// A throwaway repository root holding crate `crates/a`.
struct Tree {
    root: PathBuf,
}

impl Tree {
    fn new(name: &str) -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "echo-embedded-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    fn write(&self, path: &str, text: &str) -> Result<&Self> {
        let path = self.root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)?;
        Ok(self)
    }

    fn scan(&self) -> Result<Vec<String>> {
        Ok(embedded_outside(&self.root, Path::new("crates/a"))?
            .into_iter()
            .collect())
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn finds_includes_outside_the_crate_and_ignores_inside_ones() -> Result<()> {
    let tree = Tree::new("basic")?;
    tree.write(
        "crates/a/src/lib.rs",
        "const A: &[u8] = include_bytes!(\n    \"../../../schemas/x.cbor\"\n);\n\
         const B: &str = include_str!(\"../resources/y.txt\");\n\
         #[path = \"../../b/src/m.rs\"]\nmod m;\n",
    )?
    .write("crates/b/src/m.rs", "pub fn m() {}\n")?;
    assert_eq!(
        tree.scan()?,
        vec!["crates/b/src/m.rs".to_owned(), "schemas/x.cbor".to_owned()]
    );
    Ok(())
}

#[test]
fn a_plain_include_is_an_input() -> Result<()> {
    let tree = Tree::new("include")?;
    tree.write(
        "crates/a/src/lib.rs",
        "include!(\"../../../shared/generated.rs\");\n",
    )?
    .write("shared/generated.rs", "pub const X: u8 = 1;\n")?;
    assert_eq!(tree.scan()?, vec!["shared/generated.rs".to_owned()]);
    Ok(())
}

#[test]
fn a_non_literal_include_outside_tests_is_refused() -> Result<()> {
    let tree = Tree::new("bad")?;
    tree.write(
        "crates/a/src/lib.rs",
        "include!(concat!(env!(\"OUT_DIR\"), \"/x.rs\"));\n",
    )?;
    assert!(tree.scan().is_err());
    let tree = Tree::new("bad-bytes")?;
    tree.write(
        "crates/a/src/lib.rs",
        "const A: &[u8] = include_bytes!(concat!(\"x\"));\n",
    )?;
    assert!(tree.scan().is_err());
    Ok(())
}

#[test]
fn a_file_reached_through_path_is_scanned_too() -> Result<()> {
    let tree = Tree::new("recursive")?;
    tree.write(
        "crates/a/src/lib.rs",
        "#[path = \"../../../shared/m.rs\"]\npub mod m;\n",
    )?
    .write(
        "shared/m.rs",
        "pub const D: &[u8] = include_bytes!(\"data.bin\");\nmod child;\n",
    )?
    .write(
        "shared/child.rs",
        "pub const E: &str = include_str!(\"../more/e.txt\");\n",
    )?;
    assert_eq!(
        tree.scan()?,
        vec![
            "more/e.txt".to_owned(),
            "shared/child.rs".to_owned(),
            "shared/data.bin".to_owned(),
            "shared/m.rs".to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn test_only_modules_and_fixtures_are_not_inputs() -> Result<()> {
    let tree = Tree::new("cfg-test")?;
    tree.write(
        "crates/a/src/lib.rs",
        "pub fn f() {}\n\
         #[cfg(test)]\nmod tests;\n\
         #[cfg(test)]\n#[path = \"../../../fixtures/corpus.rs\"]\nmod corpus;\n\
         #[cfg(test)]\nmod inline {\n    const H: &str = include_str!(\"../../../fixtures/h.hex\");\n    \
         include!(concat!(\"x\", \"y\"));\n}\n\
         #[cfg(test)]\nconst T: &[u8] = include_bytes!(\"../../../fixtures/t.bin\");\n",
    )?
    .write(
        "crates/a/src/tests.rs",
        "const F: &str = include_str!(\"../../../fixtures/f.hex\");\n",
    )?;
    assert_eq!(tree.scan()?, Vec::<String>::new());
    Ok(())
}

#[test]
fn path_inside_an_inline_module_resolves_from_that_module() -> Result<()> {
    // In `src/lib.rs`, `#[path]` inside `mod inner { .. }` is relative to
    // `src/inner/`, not `src/`.
    let tree = Tree::new("inline")?;
    tree.write(
        "crates/a/src/lib.rs",
        "mod inner {\n    #[path = \"../../../shared/p.rs\"]\n    mod p;\n}\n",
    )?
    .write("crates/shared/p.rs", "pub fn p() {}\n")?;
    assert_eq!(tree.scan()?, vec!["crates/shared/p.rs".to_owned()]);
    Ok(())
}

#[test]
fn comments_and_strings_are_not_scanned() -> Result<()> {
    let tree = Tree::new("lexer")?;
    tree.write(
        "crates/a/src/lib.rs",
        "// include_bytes!(\"../../../nope.bin\")\n\
         /* include!(\"../../../nope.rs\") */\n\
         const S: &str = \"include_str!(\\\"../../../nope.txt\\\")\";\n\
         const C: char = '\"';\n\
         fn life<'a>(x: &'a str) -> &'a str { x }\n",
    )?;
    assert_eq!(tree.scan()?, Vec::<String>::new());
    Ok(())
}
