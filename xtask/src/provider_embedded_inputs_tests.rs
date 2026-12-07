// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Fixtures for the embedded-input scan (flyingrobots/echo#1393).

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

const PACKAGE: &str = "[package]\nname = \"a\"\nversion = \"0.0.0\"\nedition = \"2021\"\n";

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
        fs::create_dir_all(root.join("crates/a"))?;
        fs::write(root.join("crates/a/Cargo.toml"), PACKAGE)?;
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

/// Asserts that `tree`'s scan fails with a diagnostic containing `refusal`.
fn assert_refused(tree: &Tree, refusal: &str) -> Result<()> {
    let error = tree.scan().err().context("the scan must refuse")?;
    assert!(format!("{error:#}").contains(refusal), "{error:#}");
    Ok(())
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
    assert_refused(&tree, "without a string literal")?;
    let tree = Tree::new("bad-bytes")?;
    tree.write(
        "crates/a/src/lib.rs",
        "const A: &[u8] = include_bytes!(concat!(\"x\"));\n",
    )?;
    assert_refused(&tree, "without a string literal")?;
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

const X: &str = "const X: &[u8] = include_bytes!(\"../../../x.bin\");\n";

/// Scans `crates/a/src/lib.rs` holding `prefix` followed by [`X`].
fn scan_before_x(prefix: &str) -> Result<Vec<String>> {
    let tree = Tree::new("before-x")?;
    tree.write("crates/a/src/lib.rs", &format!("{prefix}\n{X}"))?;
    tree.scan()
}

#[test]
fn a_test_only_field_or_variant_does_not_hide_later_items() -> Result<()> {
    for prefix in [
        "struct S { #[cfg(test)] a: u8 }",
        "struct S { #[cfg(test)] a: u8, b: u8 }",
        "enum E { #[cfg(test)] A, B }",
        "fn f(x: u8) { match x { #[cfg(test)] 0 => {} _ => {} } }",
    ] {
        assert_eq!(scan_before_x(prefix)?, vec!["x.bin".to_owned()], "{prefix}");
    }
    Ok(())
}

#[test]
fn an_inner_test_attribute_hides_only_its_own_module() -> Result<()> {
    assert_eq!(
        scan_before_x("mod t { #![cfg(test)] const H: &str = include_str!(\"../../../h.txt\"); }")?,
        vec!["x.bin".to_owned()]
    );
    Ok(())
}

#[test]
fn bracket_and_brace_macro_calls_are_scanned() -> Result<()> {
    let tree = Tree::new("delimiters")?;
    tree.write(
        "crates/a/src/lib.rs",
        "const A: &[u8] = include_bytes![\"../../../a.bin\"];\n\
         const B: &str = include_str! { \"../../../b.txt\" };\n",
    )?;
    assert_eq!(tree.scan()?, vec!["a.bin".to_owned(), "b.txt".to_owned()]);
    Ok(())
}

#[test]
fn includes_inside_attributes_are_inputs() -> Result<()> {
    let tree = Tree::new("attributes")?;
    tree.write(
        "crates/a/src/lib.rs",
        "#![doc = include_str!(\"../../../README.md\")]\n\
         #[cfg_attr(feature = \"x\", doc = include_str!(\"../../../d.md\"))]\npub fn f() {}\n",
    )?;
    assert_eq!(
        tree.scan()?,
        vec!["README.md".to_owned(), "d.md".to_owned()]
    );
    Ok(())
}

#[test]
fn c_string_literals_are_lexed() -> Result<()> {
    assert_eq!(
        scan_before_x(
            "const C: &core::ffi::CStr = cr#\"a\"b\"#; const D: &core::ffi::CStr = c\"q\\\"\";"
        )?,
        vec!["x.bin".to_owned()]
    );
    Ok(())
}

#[test]
fn a_test_only_function_with_generic_commas_is_skipped_whole() -> Result<()> {
    assert_eq!(
        scan_before_x(
            "#[cfg(test)]\nfn t() -> std::collections::BTreeMap<u8, u8> {\n    \
             let _ = include_bytes!(concat!(\"a\", \"b\"));\n    Default::default()\n}"
        )?,
        vec!["x.bin".to_owned()]
    );
    Ok(())
}

#[test]
fn a_raw_c_string_ending_in_a_backslash_is_lexed() -> Result<()> {
    assert_eq!(
        scan_before_x("const C: &core::ffi::CStr = cr\"a\\\";")?,
        vec!["x.bin".to_owned()]
    );
    Ok(())
}

#[test]
fn a_conditional_path_attribute_is_refused() -> Result<()> {
    let tree = Tree::new("cfg-attr-path")?;
    tree.write(
        "crates/a/src/lib.rs",
        "#[cfg_attr(not(test), path = \"real.rs\")]\nmod m;\n",
    )?
    .write("crates/a/src/m.rs", "")?
    .write("crates/a/src/real.rs", "")?;
    assert_refused(&tree, "`cfg_attr(.., path = ..)`")?;
    Ok(())
}

#[test]
fn build_targets_come_from_cargo_not_from_the_manifest_text() -> Result<()> {
    // Cargo resolves every TOML spelling of a target path; the scan starts
    // from the files Cargo builds (echo#1393 Baker Street rounds 2 and 3).
    for (manifest, root_file) in [
        ("[lib]\npath = \"src/other.rs\"\n", "src/other.rs"),
        ("[lib] # c\npath = \"src/other.rs\"\n", "src/other.rs"),
        ("[ lib ]\npath = \"src/other.rs\"\n", "src/other.rs"),
        ("lib = { path = \"src/other.rs\" }\n", "src/other.rs"),
        ("[lib]\n\"path\" = \"src/other.rs\"\n", "src/other.rs"),
        (
            "bin = [{ name = \"b\", path = \"src/other.rs\" }]\n",
            "src/other.rs",
        ),
    ] {
        let tree = Tree::new("targets")?;
        let package = if manifest.starts_with('[') {
            format!("{PACKAGE}{manifest}")
        } else {
            // A top-level key must precede the first table.
            format!("{manifest}{PACKAGE}")
        };
        tree.write("crates/a/Cargo.toml", &package)?
            .write("crates/a/src/lib.rs", "")?
            .write(
                &format!("crates/a/{root_file}"),
                "const O: &[u8] = include_bytes!(\"../../../o.bin\");\nfn main() {}\n",
            )?;
        assert_eq!(tree.scan()?, vec!["o.bin".to_owned()], "{manifest}");
    }
    let tree = Tree::new("build-script")?;
    tree.write(
        "crates/a/Cargo.toml",
        &PACKAGE.replace("edition", "build = \"gen.rs\"\nedition"),
    )?
    .write("crates/a/src/lib.rs", "")?
    .write(
        "crates/a/gen.rs",
        "const G: &[u8] = include_bytes!(\"../../g.bin\");\nfn main() {}\n",
    )?;
    assert_eq!(tree.scan()?, vec!["g.bin".to_owned()]);
    Ok(())
}

#[test]
fn a_file_reached_twice_resolves_children_from_each_base() -> Result<()> {
    // rustc compiles `shared.rs` twice: as `shared` (children under
    // `src/shared/`) and as `alias` (children beside it, under `src/`).
    let tree = Tree::new("twice")?;
    tree.write(
        "crates/a/src/lib.rs",
        "mod shared;\n#[path = \"shared.rs\"]\nmod alias;\n",
    )?
    .write("crates/a/src/shared.rs", "mod child;\n")?
    .write(
        "crates/a/src/shared/child.rs",
        "const A: &[u8] = include_bytes!(\"../../../../a.bin\");\n",
    )?
    .write(
        "crates/a/src/child.rs",
        "const B: &[u8] = include_bytes!(\"../../../b.bin\");\n",
    )?;
    assert_eq!(tree.scan()?, vec!["a.bin".to_owned(), "b.bin".to_owned()]);
    Ok(())
}

#[test]
fn test_inside_any_does_not_make_a_module_test_only() -> Result<()> {
    assert_eq!(
        scan_before_x(
            "#[cfg(all(any(unix, test, windows), feature = \"x\"))]\n\
             const H: &str = include_str!(\"../../../h.txt\");"
        )?,
        vec!["h.txt".to_owned(), "x.bin".to_owned()]
    );
    // A direct `all(test, ..)` stays test-only.
    assert_eq!(
        scan_before_x(
            "#[cfg(all(feature = \"x\", test))]\n\
             const H: &str = include_str!(\"../../../h.txt\");"
        )?,
        vec!["x.bin".to_owned()]
    );
    Ok(())
}

#[test]
fn a_module_declared_in_an_included_file_resolves_beside_that_file() -> Result<()> {
    // rustc resolves `mod child;` in an `include!`d file from the included
    // file's directory, whatever module invokes `include!`.
    let tree = Tree::new("included-mod")?;
    tree.write(
        "crates/a/src/lib.rs",
        "mod foo { include!(\"../../../shared/x.rs\"); }\n",
    )?
    .write("shared/x.rs", "mod child;\n")?
    .write("shared/child.rs", "pub fn c() {}\n")?;
    assert_eq!(
        tree.scan()?,
        vec!["shared/child.rs".to_owned(), "shared/x.rs".to_owned()]
    );
    Ok(())
}

#[test]
fn an_escape_the_scanner_cannot_decode_is_refused_not_misread() -> Result<()> {
    // `\x2e` decoded as `x2e` would record a path that is not the input.
    let tree = Tree::new("escape")?;
    tree.write(
        "crates/a/src/lib.rs",
        "const A: &[u8] = include_bytes!(\"\\x2e./../../a.bin\");\n",
    )?;
    assert_refused(&tree, "literal has an escape the scan does not decode")
}

#[test]
fn path_on_an_inline_module_is_refused_not_misresolved() -> Result<()> {
    // Both candidates exist, so resolving `nested/child.rs` would quietly
    // miss `alternate/child.rs`, the file rustc compiles.
    let tree = Tree::new("inline-path")?;
    tree.write(
        "crates/a/src/lib.rs",
        "#[path = \"alternate\"]\nmod nested { mod child; }\n",
    )?
    .write("crates/a/src/nested/child.rs", "")?
    .write("crates/a/src/alternate/child.rs", "")?;
    let error = tree
        .scan()
        .err()
        .context("`#[path]` on an inline module must be refused")?;
    assert!(format!("{error:#}").contains("#[path]"), "{error:#}");
    Ok(())
}

#[test]
fn an_inner_path_on_an_inline_module_is_refused_not_misresolved() -> Result<()> {
    // rustc applies `#![path]` to the inline module and compiles
    // `alternate/child.rs`; `nested/child.rs` would be the wrong file.
    let tree = Tree::new("inner-path")?;
    tree.write(
        "crates/a/src/lib.rs",
        "mod nested { #![path = \"alternate\"] mod child; }\n",
    )?
    .write("crates/a/src/nested/child.rs", "")?
    .write("crates/a/src/alternate/child.rs", "")?;
    let error = tree
        .scan()
        .err()
        .context("`#![path]` in an inline module must be refused")?;
    assert!(format!("{error:#}").contains("#[path]"), "{error:#}");
    Ok(())
}

#[test]
fn a_live_field_after_a_test_only_pub_field_is_an_input() -> Result<()> {
    // Only field `a` leaves the build; `b`'s array length still embeds b.bin.
    assert_eq!(
        scan_before_x(
            "struct S { #[cfg(test)] pub a: u8, \
             pub b: [u8; include_bytes!(\"../../../b.bin\").len()] }"
        )?,
        vec!["b.bin".to_owned(), "x.bin".to_owned()]
    );
    Ok(())
}

#[test]
fn cfg_test_inside_a_macro_call_does_not_hide_an_include() -> Result<()> {
    // The macro consumes `#[cfg(test)]` as tokens; the include is still
    // compiled into a non-test build.
    assert_eq!(
        scan_before_x(
            "macro_rules! pass { (#[cfg(test)] $e:expr) => { $e }; }\n\
             const P: &[u8] = pass!(#[cfg(test)] include_bytes!(\"../../../p.bin\"));"
        )?,
        vec!["p.bin".to_owned(), "x.bin".to_owned()]
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_symlinked_build_target_is_refused() -> Result<()> {
    // rustc resolves includes beside the symlink, not its referent.
    let tree = Tree::new("linked-target")?;
    tree.write("crates/a/real/deep/lib.rs", "")?;
    fs::create_dir_all(tree.root.join("crates/a/src"))?;
    std::os::unix::fs::symlink(
        tree.root.join("crates/a/real/deep/lib.rs"),
        tree.root.join("crates/a/src/lib.rs"),
    )?;
    let error = tree
        .scan()
        .err()
        .context("a symlinked build target must be refused")?;
    assert!(format!("{error:#}").contains("is a symlink"), "{error:#}");
    Ok(())
}
