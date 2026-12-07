// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns finding files a component crate compiles in from outside
//! its own directory (flyingrobots/echo#1393).
//!
//! It walks the module tree from each build target the way rustc does:
//! `mod name;` and `#[path = "..."] mod name;` (including inside inline
//! `mod name { .. }` blocks) lead to further files, and `include!`,
//! `include_bytes!` and `include_str!` name embedded files; `mod name;` in
//! an `include!`d file resolves beside that file. Items marked
//! `#[cfg(test)]` are skipped with everything they reach, so test-only
//! fixtures are not build inputs. Comments and string literals are never
//! read as code.

use anyhow::{bail, Context, Result};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Repository-relative files outside `crate_dir` that its build targets
/// (as `cargo metadata` resolves them: lib, bin, proc-macro, build script)
/// compile in.
///
/// # Errors
///
/// Fails when a source cannot be read or lexed, a module file is missing, a
/// non-test include is not a string literal, or a target resolves outside the
/// repository.
pub(crate) fn embedded_outside(
    repository_root: &Path,
    crate_dir: &Path,
) -> Result<BTreeSet<String>> {
    let crate_root = repository_root.join(crate_dir);
    let mut walk = Walk {
        repository_root,
        crate_dir,
        visited: BTreeSet::new(),
        found: BTreeSet::new(),
    };
    for entry in build_targets(&crate_root)? {
        let directory = entry.parent().context("target has a parent")?.to_owned();
        walk.file(&entry, directory)?;
    }
    Ok(walk.found)
}

/// The crate's build-target root files, as Cargo resolves them: every
/// `lib`, `bin`, `proc-macro` and `custom-build` target of the package whose
/// manifest is `crate_root/Cargo.toml`. Tests, benches and examples never
/// reach the component bytes.
fn build_targets(crate_root: &Path) -> Result<Vec<PathBuf>> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }
    #[derive(serde::Deserialize)]
    struct Package {
        manifest_path: PathBuf,
        targets: Vec<Target>,
    }
    #[derive(serde::Deserialize)]
    struct Target {
        kind: Vec<String>,
        src_path: PathBuf,
    }
    let manifest = crate_root.join("Cargo.toml");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .arg("--manifest-path")
        .arg(&manifest)
        .output()
        .context("failed to start cargo metadata")?;
    if !output.status.success() {
        bail!(
            "cargo metadata for {} failed: {}",
            manifest.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let metadata: Metadata =
        serde_json::from_slice(&output.stdout).context("cargo metadata output is not valid")?;
    let manifest = fs::canonicalize(&manifest)?;
    let package = metadata
        .packages
        .into_iter()
        .find(|package| fs::canonicalize(&package.manifest_path).ok().as_ref() == Some(&manifest))
        .with_context(|| format!("cargo metadata has no package at {}", manifest.display()))?;
    let canonical_root = manifest.parent().context("manifest has a parent")?;
    let mut targets: Vec<PathBuf> = package
        .targets
        .into_iter()
        .filter(|target| {
            target.kind.iter().any(|kind| {
                matches!(
                    kind.as_str(),
                    "lib"
                        | "rlib"
                        | "cdylib"
                        | "dylib"
                        | "staticlib"
                        | "bin"
                        | "proc-macro"
                        | "custom-build"
                )
            })
        })
        // Report paths under the caller's root, not the canonical one.
        .map(|target| -> Result<PathBuf> {
            // rustc resolves includes beside the path it is given, not the
            // symlink's referent, so the scan's base would differ.
            if fs::symlink_metadata(&target.src_path)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
            {
                bail!(
                    "build target {} is a symlink: its include base cannot be derived",
                    target.src_path.display()
                );
            }
            let canonical = fs::canonicalize(&target.src_path)
                .with_context(|| format!("failed to resolve {}", target.src_path.display()))?;
            Ok(match canonical.strip_prefix(canonical_root) {
                Ok(relative) => crate_root.join(relative),
                Err(_) => canonical,
            })
        })
        .collect::<Result<_>>()?;
    targets.sort();
    targets.dedup();
    if targets.is_empty() {
        bail!("{} has no build target", manifest.display());
    }
    Ok(targets)
}

struct Walk<'a> {
    repository_root: &'a Path,
    crate_dir: &'a Path,
    /// Each file with its child-module base: one file reached under two
    /// bases (`mod shared;` and `#[path = "shared.rs"] mod alias;`)
    /// resolves its `mod child;` differently each time.
    visited: BTreeSet<(PathBuf, PathBuf)>,
    found: BTreeSet<String>,
}

impl Walk<'_> {
    /// Records `path` when it lies outside the crate.
    fn record(&mut self, path: &Path, from: &Path) -> Result<()> {
        let relative = path.strip_prefix(self.repository_root).with_context(|| {
            format!(
                "{}: {} resolves outside the repository",
                from.display(),
                path.display()
            )
        })?;
        if !relative.starts_with(self.crate_dir) {
            self.found.insert(relative.display().to_string());
        }
        Ok(())
    }

    /// Scans module file `file`, whose child modules live in `children`.
    fn file(&mut self, file: &Path, children: PathBuf) -> Result<()> {
        let file = normalize(file);
        if !self.visited.insert((file.clone(), children.clone())) {
            return Ok(());
        }
        self.record(&file, &file)?;
        let source = fs::read_to_string(&file)
            .with_context(|| format!("failed to read {}", file.display()))?;
        let tokens = lex(&source).with_context(|| format!("failed to lex {}", file.display()))?;
        let directory = file.parent().context("source file has a parent")?;
        self.items(&file, directory, &children, &tokens)
    }

    fn items(
        &mut self,
        file: &Path,
        directory: &Path,
        children: &Path,
        tokens: &[Token],
    ) -> Result<()> {
        // Inline `mod name {` blocks open at a brace depth; `#[path]` and
        // `mod name;` inside them resolve below `children/name`.
        let mut inline: Vec<(usize, String)> = Vec::new();
        let mut depth = 0usize;
        let mut index = 0;
        // Where inner attributes may stand: the file start, or just inside an
        // inline module's brace (its index).
        let mut inner_scope: Option<Option<usize>> = Some(None);
        // Closing indices of the macro calls and `macro_rules!` bodies
        // around `index`: a macro consumes `#[cfg(test)]` as plain tokens,
        // so it hides nothing there.
        let mut macros: Vec<usize> = Vec::new();
        while index < tokens.len() {
            while macros.last().is_some_and(|close| *close < index) {
                macros.pop();
            }
            let in_macro = !macros.is_empty();
            if let Some((attribute, next)) = attribute(tokens, index, true) {
                if matches!(inner_scope, Some(Some(_)))
                    && (path_of(attribute).is_some() || is_conditional_path(attribute))
                {
                    // `#![path]` moves the inline module's children, like
                    // the outer form (flyingrobots/echo#1444).
                    bail!(
                        "{}: `#[path]` inside an inline module: its module files cannot be derived",
                        file.display()
                    );
                }
                if is_cfg_test(attribute) && !in_macro {
                    match inner_scope {
                        // `#![cfg(test)]` at the file start: the file is test-only.
                        Some(None) => return Ok(()),
                        // Inside an inline module: skip to that module's `}`.
                        Some(Some(open)) => {
                            index = matching(tokens, open).unwrap_or(tokens.len());
                            continue;
                        }
                        None => {}
                    }
                } else {
                    self.includes(file, directory, attribute)?;
                }
                index = next;
                continue;
            }
            inner_scope = None;
            let mut attributes = Vec::new();
            while let Some((attribute, next)) = attribute(tokens, index, false) {
                attributes.push(attribute);
                index = next;
            }
            if !in_macro && attributes.iter().any(|attribute| is_cfg_test(attribute)) {
                index = skip_item(tokens, index);
                continue;
            }
            if attributes
                .iter()
                .any(|attribute| is_conditional_path(attribute))
            {
                bail!(
                    "{}: `cfg_attr(.., path = ..)`: the module file cannot be derived",
                    file.display()
                );
            }
            for attribute in &attributes {
                self.includes(file, directory, attribute)?;
            }
            if !attributes.is_empty() {
                index = skip_visibility(tokens, index);
            }
            let Some(token) = tokens.get(index) else {
                break;
            };
            let base = base_of(children, &inline);
            match token {
                Token::Ident(word) if word == "mod" => {
                    let Some(Token::Ident(name)) = tokens.get(index + 1) else {
                        bail!("{}: `mod` without a name", file.display());
                    };
                    match tokens.get(index + 2) {
                        Some(Token::Punct(';')) => {
                            let path = attributes.iter().find_map(|attribute| path_of(attribute));
                            self.module(file, directory, &base, &inline, name, path)?;
                            index += 3;
                        }
                        Some(Token::Punct('{')) => {
                            // `#[path]` on an inline module moves its children;
                            // refuse rather than resolve them from the wrong
                            // directory (flyingrobots/echo#1444).
                            if attributes
                                .iter()
                                .any(|attribute| path_of(attribute).is_some())
                            {
                                bail!(
                                    "{}: `#[path]` on inline `mod {name}`: its module files cannot be derived",
                                    file.display()
                                );
                            }
                            depth += 1;
                            inline.push((depth, name.clone()));
                            inner_scope = Some(Some(index + 2));
                            index += 3;
                        }
                        _ => bail!("{}: malformed `mod {name}`", file.display()),
                    }
                    continue;
                }
                Token::Ident(word) if is_include(word) => {
                    if let Some(next) = self.include(file, directory, tokens, index)? {
                        index = next;
                        continue;
                    }
                }
                Token::Ident(word) if tokens.get(index + 1) == Some(&Token::Punct('!')) => {
                    // `name!(..)`, or `macro_rules! name {..}`.
                    let open = if word == "macro_rules" {
                        index + 3
                    } else {
                        index + 2
                    };
                    if matches!(tokens.get(open), Some(Token::Punct('(' | '[' | '{'))) {
                        if let Some(close) = matching(tokens, open) {
                            macros.push(close);
                        }
                    }
                }
                Token::Punct('{') => depth += 1,
                Token::Punct('}') => {
                    if inline.last().is_some_and(|(open, _)| *open == depth) {
                        inline.pop();
                    }
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
            index += 1;
        }
        Ok(())
    }

    /// Scans every include macro in `tokens` (an attribute's contents).
    fn includes(&mut self, file: &Path, directory: &Path, tokens: &[Token]) -> Result<()> {
        for index in 0..tokens.len() {
            if matches!(&tokens[index], Token::Ident(word) if is_include(word)) {
                self.include(file, directory, tokens, index)?;
            }
        }
        Ok(())
    }

    /// Follows the include macro call at `index`, if it is one, and returns
    /// the index after its literal.
    fn include(
        &mut self,
        file: &Path,
        directory: &Path,
        tokens: &[Token],
        index: usize,
    ) -> Result<Option<usize>> {
        let Some(Token::Ident(word)) = tokens.get(index) else {
            return Ok(None);
        };
        if tokens.get(index + 1) != Some(&Token::Punct('!'))
            || !matches!(tokens.get(index + 2), Some(Token::Punct('(' | '[' | '{')))
        {
            return Ok(None);
        }
        match (tokens.get(index + 3), tokens.get(index + 4)) {
            (Some(Token::Str(literal)), Some(Token::Punct(')' | ']' | '}' | ','))) => {
                if literal.contains(UNDECODED) {
                    bail!(
                        "{}: `{word}!` literal has an escape the scan does not decode",
                        file.display()
                    );
                }
                let target = normalize(&directory.join(literal));
                if word == "include" {
                    // Included source is compiled into this module, but rustc
                    // resolves its `mod name;` beside the included file.
                    let beside = target.parent().context("include has a parent")?.to_owned();
                    self.file(&target, beside)?;
                } else {
                    self.record(&target, file)?;
                }
                Ok(Some(index + 4))
            }
            _ => bail!(
                "{}: `{word}!` without a string literal; inputs cannot be derived",
                file.display()
            ),
        }
    }

    /// Follows `mod name;`, declared in `file` with child base `base`.
    fn module(
        &mut self,
        file: &Path,
        directory: &Path,
        base: &Path,
        inline: &[(usize, String)],
        name: &str,
        path: Option<&str>,
    ) -> Result<()> {
        if let Some(path) = path {
            // Outside inline blocks `#[path]` is relative to the declaring
            // file's directory; inside them, to the inline module's directory.
            let anchor = if inline.is_empty() { directory } else { base };
            let target = normalize(&anchor.join(path));
            let children = target.parent().context("module has a parent")?.to_owned();
            return self.file(&target, children);
        }
        let flat = base.join(format!("{name}.rs"));
        let nested = base.join(name).join("mod.rs");
        let target = if flat.is_file() {
            flat
        } else if nested.is_file() {
            nested
        } else {
            bail!(
                "{}: no file for `mod {name}` under {}",
                file.display(),
                base.display()
            );
        };
        self.file(&target, base.join(name))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Ident(String),
    Str(String),
    Punct(char),
}

/// The attribute at `index` (`#[..]`, or `#![..]` when `inner`), as its
/// inner tokens, and the index after it.
fn attribute(tokens: &[Token], index: usize, inner: bool) -> Option<(&[Token], usize)> {
    if tokens.get(index) != Some(&Token::Punct('#')) {
        return None;
    }
    let open = if inner {
        (tokens.get(index + 1) == Some(&Token::Punct('!'))).then_some(index + 2)?
    } else {
        index + 1
    };
    if tokens.get(open) != Some(&Token::Punct('[')) {
        return None;
    }
    let close = matching(tokens, open)?;
    Some((&tokens[open + 1..close], close + 1))
}

/// The index of the bracket closing the one at `open`.
fn matching(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The directory for child modules inside the `inline` blocks.
fn base_of(children: &Path, inline: &[(usize, String)]) -> PathBuf {
    inline
        .iter()
        .fold(children.to_owned(), |base, (_, name)| base.join(name))
}

/// `cfg_attr(.., path = ..)`.
fn is_conditional_path(attribute: &[Token]) -> bool {
    attribute.first() == Some(&Token::Ident("cfg_attr".to_owned()))
        && attribute
            .windows(2)
            .any(|pair| pair[0] == Token::Ident("path".to_owned()) && pair[1] == Token::Punct('='))
}

fn is_include(word: &str) -> bool {
    matches!(word, "include" | "include_bytes" | "include_str")
}

/// `cfg(test)` or `cfg(all(.., test, ..))`.
fn is_cfg_test(attribute: &[Token]) -> bool {
    let ident = |word: &str| Token::Ident(word.to_owned());
    match attribute {
        [cfg, Token::Punct('('), test, Token::Punct(')')] => {
            *cfg == ident("cfg") && *test == ident("test")
        }
        [cfg, Token::Punct('('), all, Token::Punct('('), rest @ .., Token::Punct(')'), Token::Punct(')')]
            if *cfg == ident("cfg") && *all == ident("all") =>
        {
            // Split only at `all`'s own depth: `test` inside a nested
            // `any(..)` does not make the item test-only.
            let mut depth = 0usize;
            let mut parts = vec![Vec::new()];
            for token in rest {
                match token {
                    Token::Punct('(' | '[' | '{') => depth += 1,
                    Token::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
                    Token::Punct(',') if depth == 0 => {
                        parts.push(Vec::new());
                        continue;
                    }
                    _ => {}
                }
                if let Some(part) = parts.last_mut() {
                    part.push(token);
                }
            }
            parts.iter().any(|part| *part == [&ident("test")])
        }
        _ => false,
    }
}

/// The literal of `path = "..."`.
fn path_of(attribute: &[Token]) -> Option<&str> {
    match attribute {
        [Token::Ident(path), Token::Punct('='), Token::Str(literal)] if path == "path" => {
            Some(literal)
        }
        _ => None,
    }
}

/// The index after `pub`, `pub(..)` at `index`.
fn skip_visibility(tokens: &[Token], index: usize) -> usize {
    if tokens.get(index) != Some(&Token::Ident("pub".to_owned())) {
        return index;
    }
    if tokens.get(index + 1) == Some(&Token::Punct('(')) {
        return matching(tokens, index + 1).map_or(index + 1, |close| close + 1);
    }
    index + 1
}

/// Keywords that start an item, whose generics may hold commas.
const ITEM_KEYWORDS: [&str; 14] = [
    "async",
    "const",
    "enum",
    "extern",
    "fn",
    "impl",
    "macro_rules",
    "mod",
    "static",
    "struct",
    "trait",
    "type",
    "unsafe",
    "use",
];

/// The index after the item starting at `index`: its first `;` or braced
/// body at bracket depth zero. A field, variant or match arm also ends at a
/// `,` or the enclosing closing bracket.
fn skip_item(tokens: &[Token], index: usize) -> usize {
    // `pub a: u8,` is a field, not an item: decide after the visibility.
    let mut index = skip_visibility(tokens, index);
    let item = matches!(tokens.get(index), Some(Token::Ident(word)) if ITEM_KEYWORDS.contains(&word.as_str()));
    while let Some(token) = tokens.get(index) {
        match token {
            Token::Punct(';') => return index + 1,
            Token::Punct(',') if !item => return index + 1,
            Token::Punct('}' | ')' | ']') => return index,
            // A match arm: `pattern => body`.
            Token::Punct('=') if tokens.get(index + 1) == Some(&Token::Punct('>')) => {
                index += 2;
                if tokens.get(index) == Some(&Token::Punct('{')) {
                    return matching(tokens, index).map_or(tokens.len(), |close| close + 1);
                }
            }
            Token::Punct('{') => {
                return matching(tokens, index).map_or(tokens.len(), |close| close + 1)
            }
            Token::Punct('(' | '[') => {
                index = matching(tokens, index).map_or(tokens.len(), |close| close + 1);
            }
            _ => index += 1,
        }
    }
    index
}

/// Rust tokens, coarsely: identifiers (and numbers), string literal bodies
/// and single punctuation characters. Comments, char literals and lifetimes
/// are dropped.
fn lex(source: &str) -> Result<Vec<Token>> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while let Some(&c) = chars.get(index) {
        let next = chars.get(index + 1).copied();
        if c.is_whitespace() {
            index += 1;
        } else if c == '/' && next == Some('/') {
            while chars.get(index).is_some_and(|c| *c != '\n') {
                index += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0usize;
            loop {
                match (chars.get(index), chars.get(index + 1)) {
                    (Some('/'), Some('*')) => {
                        depth += 1;
                        index += 2;
                    }
                    (Some('*'), Some('/')) => {
                        depth -= 1;
                        index += 2;
                        if depth == 0 {
                            break;
                        }
                    }
                    (Some(_), _) => index += 1,
                    (None, _) => bail!("unterminated block comment"),
                }
            }
        } else if let Some((literal, end)) = raw_string(&chars, index) {
            tokens.push(Token::Str(literal));
            index = end;
        } else if c == '"'
            || (matches!(c, 'b' | 'c') && next == Some('"') && !ident_before(&chars, index))
        {
            let start = if c == '"' { index + 1 } else { index + 2 };
            let (literal, end) = quoted(&chars, start)?;
            tokens.push(Token::Str(literal));
            index = end;
        } else if c == '\'' || (c == 'b' && next == Some('\'')) {
            index = char_or_lifetime(&chars, if c == 'b' { index + 1 } else { index });
        } else if c.is_alphanumeric() || c == '_' {
            let start = index;
            while chars
                .get(index)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                index += 1;
            }
            tokens.push(Token::Ident(chars[start..index].iter().collect()));
        } else {
            tokens.push(Token::Punct(c));
            index += 1;
        }
    }
    Ok(tokens)
}

/// Stands in for an escape [`quoted`] does not decode.
const UNDECODED: char = '\0';

/// A `"..."` body starting after the opening quote, unescaped, and the index
/// after the closing quote.
fn quoted(chars: &[char], mut index: usize) -> Result<(String, usize)> {
    let mut literal = String::new();
    loop {
        match chars.get(index) {
            Some('"') => return Ok((literal, index + 1)),
            Some('\\') => {
                match chars.get(index + 1) {
                    Some('n') => literal.push('\n'),
                    Some('t') => literal.push('\t'),
                    Some(other @ ('\\' | '"' | '\'')) => literal.push(*other),
                    // An escape not decoded here (`\x..`, `\u{..}`, `\r`,
                    // `\0`, a line continuation) marks the literal with NUL,
                    // which no path holds, so an include of it is refused.
                    Some(_) => literal.push(UNDECODED),
                    None => bail!("unterminated string literal"),
                }
                index += 2;
            }
            Some(c) => {
                literal.push(*c);
                index += 1;
            }
            None => bail!("unterminated string literal"),
        }
    }
}

/// An `r"..."`, `r#"..."#` or `br#"..."#` literal at `index`.
fn raw_string(chars: &[char], index: usize) -> Option<(String, usize)> {
    let mut cursor = index;
    if matches!(chars.get(cursor), Some('b' | 'c')) {
        cursor += 1;
    }
    if chars.get(cursor) != Some(&'r') {
        return None;
    }
    if ident_before(chars, index) {
        return None;
    }
    cursor += 1;
    let hashes = chars[cursor..].iter().take_while(|c| **c == '#').count();
    cursor += hashes;
    if chars.get(cursor) != Some(&'"') {
        return None;
    }
    let start = cursor + 1;
    let mut end = start;
    while end < chars.len() {
        if chars[end] == '"'
            && chars[end + 1..]
                .iter()
                .take(hashes)
                .filter(|c| **c == '#')
                .count()
                == hashes
        {
            return Some((chars[start..end].iter().collect(), end + 1 + hashes));
        }
        end += 1;
    }
    None
}

/// Whether `index` continues an identifier.
fn ident_before(chars: &[char], index: usize) -> bool {
    index > 0
        && chars
            .get(index - 1)
            .is_some_and(|c| c.is_alphanumeric() || *c == '_')
}

/// The index after a char literal or lifetime starting at the quote `index`.
fn char_or_lifetime(chars: &[char], index: usize) -> usize {
    match (chars.get(index + 1), chars.get(index + 2)) {
        (Some('\\'), _) => {
            let mut end = index + 2;
            while chars.get(end).is_some_and(|c| *c != '\'') {
                end += 1;
            }
            end + 1
        }
        (Some(_), Some('\'')) => index + 3,
        _ => {
            // A lifetime or label: skip its name.
            let mut end = index + 1;
            while chars
                .get(end)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                end += 1;
            }
            end
        }
    }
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
#[path = "provider_embedded_inputs_tests.rs"]
mod tests;
