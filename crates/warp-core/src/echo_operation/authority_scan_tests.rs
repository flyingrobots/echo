// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Pins Action commit authority (flyingrobots/echo#1044).
//!
//! (i) Privacy confines construction of the two commit authorizations
//! (`BatchCommitAuthorization`, `DirectSeamCommitAuthorization`) to the
//! leaf file `echo_operation/settlement/authority.rs` and construction of the
//! direct-seam witness to the leaf file `trusted_runtime_host/direct_seam.rs`:
//! each type's field and constructor are private to its file, and neither
//! file declares a child module.
//! (ii) Both files are pinned whole, as the BLAKE3 digest of their exact
//! source bytes, so no second caller, constructor, attribute, item or literal
//! can be changed inside them unnoticed; an item listing, built by a small
//! tokenizer, makes a failure readable; and the four ancestor files that
//! select them are checked on raw bytes, with no parsing, deny by default: no
//! `path` after `[`, `#`, `/` or any byte outside an allow-list, every
//! `cfg_attr` line pinned, and each guarded `mod` declared once on its
//! pinned line.
//! (iii) A reviewer updating a pin checks that the diff of the pinned file
//! adds no construction of either authorization or of `DirectSeamWitness`, no
//! call of a minting function outside the authorized entry points, widens no
//! visibility, adds no attribute, derive, trait impl, macro or child module,
//! and keeps the test adapter under `#[cfg(test)]`; a reviewer of an ancestor
//! diff checks for a macro invocation wrapping a pinned declaration.
#![allow(clippy::panic, reason = "test fixtures fail loudly")]

const AUTHORITY: &str = include_str!("settlement/authority.rs");
const SEAM: &str = include_str!("../trusted_runtime_host/direct_seam.rs");
const AUTHORITY_BYTES: &[u8] = include_bytes!("settlement/authority.rs");
const SEAM_BYTES: &[u8] = include_bytes!("../trusted_runtime_host/direct_seam.rs");

/// Removes comments, string literals and character literals.
fn strip(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(&current) = chars.get(index) {
        let next = chars.get(index + 1).copied();
        match (current, next) {
            ('/', Some('/')) => {
                while chars.get(index).is_some_and(|c| *c != '\n') {
                    index += 1;
                }
            }
            ('/', Some('*')) => {
                index += 2;
                while index < chars.len()
                    && !(chars.get(index) == Some(&'*') && chars.get(index + 1) == Some(&'/'))
                {
                    index += 1;
                }
                index += 2;
                out.push(' ');
            }
            ('r', Some('#' | '"')) if !out.ends_with(|c: char| c.is_alphanumeric() || c == '_') => {
                let mut hashes = 0;
                index += 1;
                while chars.get(index) == Some(&'#') {
                    hashes += 1;
                    index += 1;
                }
                if chars.get(index) == Some(&'"') {
                    index += 1;
                    loop {
                        match chars.get(index) {
                            None => break,
                            Some('"')
                                if (1..=hashes)
                                    .all(|offset| chars.get(index + offset) == Some(&'#')) =>
                            {
                                index += 1 + hashes;
                                break;
                            }
                            Some(_) => index += 1,
                        }
                    }
                    out.push_str(" \"\" ");
                } else {
                    // A raw identifier, `r#name`, is the identifier `name`.
                    out.push(' ');
                }
            }
            ('"', _) => {
                index += 1;
                while let Some(&c) = chars.get(index) {
                    index += if c == '\\' { 2 } else { 1 };
                    if c == '"' {
                        break;
                    }
                }
                out.push_str(" \"\" ");
            }
            ('\'', _) => {
                // A character literal closes within three characters; a
                // lifetime does not.
                let close = (index + 2..=index + 3).find(|end| chars.get(*end) == Some(&'\''));
                match close {
                    Some(end) if chars.get(index + 1) == Some(&'\\') || end == index + 2 => {
                        index = end + 1;
                        out.push_str(" '' ");
                    }
                    _ => {
                        out.push('\'');
                        index += 1;
                    }
                }
            }
            _ => {
                out.push(current);
                index += 1;
            }
        }
    }
    out
}

/// Identifiers and single punctuation characters, in order.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for c in strip(text).chars() {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        if !c.is_whitespace() {
            out.push(c.to_string());
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The digest of a file's exact source bytes.
fn pin(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Each item at nesting depth zero: its attributes and header, up to its
/// body or terminator. A readable view of what the digest covers.
fn items(text: &str) -> Vec<String> {
    let tokens = tokens(text);
    let mut out = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut depth = 0_usize;
    let mut in_header = true;
    for token in &tokens {
        match token.as_str() {
            "{" | "(" | "[" => {
                if depth == 0 && token == "{" {
                    out.push(current.join(" "));
                    current.clear();
                    in_header = false;
                }
                depth += 1;
                if in_header {
                    current.push(token);
                }
            }
            "}" | ")" | "]" => {
                depth = depth.saturating_sub(1);
                if in_header {
                    current.push(token);
                }
                if depth == 0 && token == "}" {
                    in_header = true;
                }
            }
            ";" if depth == 0 => {
                current.push(";");
                out.push(current.join(" "));
                current.clear();
            }
            _ => {
                if in_header {
                    current.push(token);
                }
            }
        }
    }
    out
}

/// Neither file that holds a private constructor declares a child module.
#[test]
fn authority_files_are_leaves() {
    for (name, text) in [("authority", AUTHORITY), ("direct_seam", SEAM)] {
        assert!(
            !tokens(text).iter().any(|token| token == "mod"),
            "{name} declares a module"
        );
    }
}

/// The authorization's file, pinned whole. On a deliberate change, update
/// the listing and digest in the same commit after the checks in (iii).
#[test]
fn authority_file_is_pinned_whole() {
    assert_eq!(
        items(AUTHORITY),
        [
            "# [ cfg ( any ( test , feature = \" \" ) ) ] use super : :",
            ";",
            "use super : :",
            ";",
            "pub ( super ) struct BatchCommitAuthorization",
            "impl BatchCommitAuthorization",
            "pub ( super ) struct DirectSeamCommitAuthorization",
            "impl DirectSeamCommitAuthorization",
            "pub ( crate ) fn settle_action_batch_v1 ( candidates : Vec < SchedulerEchoOperationCandidateV1 > , writer_head : WriterHeadKey , state : & mut WorldlineState , journal : & mut crate : : tick_patch : : StateJournal , state_root_before : Hash , commit_global_tick : GlobalTick , policy_id : u32 , ) - > Result < EchoOperationActionBatchCommitMaterialV1 , EchoOperationCommitErrorV1 >",
            "# [ cfg ( feature = \" \" ) ] pub ( crate ) fn commit_direct_seam_prepared_until_g6 ( _witness : crate : : trusted_runtime_host : : direct_seam : : DirectSeamWitness , prepared : & PreparedEchoOperationV1 , state : & mut WorldlineState , commit_global_tick : GlobalTick , ) - > Result < EchoOperationCommitMaterialV1 , EchoOperationCommitErrorV1 >",
            "# [ cfg ( test ) ] pub ( crate ) fn commit_prepared_for_test ( prepared : & PreparedEchoOperationV1 , state : & mut WorldlineState , commit_global_tick : GlobalTick , ) - > Result < EchoOperationCommitMaterialV1 , EchoOperationCommitErrorV1 >",
        ],
        "authority.rs items"
    );
    assert_eq!(
        pin(AUTHORITY_BYTES),
        "124bee89e57bbce01f33744e0d10c90b40aa39a026e8d2ee603ecc51caa386c7",
        "authority.rs changed"
    );
}

/// The direct seam's file, pinned whole. On a deliberate change, update the
/// listing and digest in the same commit after the checks in (iii).
#[test]
fn direct_seam_file_is_pinned_whole() {
    assert_eq!(
        items(SEAM),
        [
            "use super : :",
            ";",
            "use crate : : echo_operation : : settlement : : commit_direct_seam_prepared_until_g6 ;",
            "use crate : : ProvenanceStore as _ ;",
            "pub ( crate ) struct DirectSeamWitness",
            "impl DirectSeamWitness",
            "impl TrustedRuntimeHost",
        ],
        "direct_seam.rs items"
    );
    assert_eq!(
        pin(SEAM_BYTES),
        "86c220102c5b3aeff453505f024b23a1c7ce9fb6a3bbbcfb03fd4f04dabedc75",
        "direct_seam.rs changed"
    );
}

/// The parent files whose declarations select the two compiled leaves.
/// `include_str!` resolves each path relative to this file,
/// `src/echo_operation/authority_scan_tests.rs`, so these are the crate root
/// `src/lib.rs` (the default library path; the manifest sets none),
/// `src/echo_operation.rs`, `src/echo_operation/settlement.rs` and
/// `src/trusted_runtime_host.rs`.
///
/// The rule, checked on raw bytes with no parsing of Rust or of comments:
/// in no ancestor is the word `path` preceded, past whitespace, by any byte
/// outside a small allow-list (identifier bytes and `" & ( , = { |`), so
/// `[`, `#`, `/`, `*` and `!` before it fail; every line containing
/// `cfg_attr` is pinned; and each module on the path to the leaves is
/// declared by exactly one `mod <name>` on a line equal to a pinned line.
/// With no `path` attribute, Rust's default module paths make
/// `src/echo_operation/settlement/authority.rs` and
/// `src/trusted_runtime_host/direct_seam.rs` the compiled leaves, which are
/// the files the whole-file pins read.
///
/// Deny by default: `#[path` in a comment or string, even one that hides
/// nothing, fails, because the guard prefers a false alarm to a parse. The
/// byte check covers `#[path`, `#![path`, `# [ path`, a line break or a
/// block comment between `#[` and `path`, and `r#path`; a `path` inside a
/// `cfg_attr` follows `(` or `,`, which the allow-list admits for prose, so
/// the `cfg_attr` pin covers it. Rust has no other spelling of the attribute
/// (identifiers take no escapes). A `macro_rules!` body in an ancestor would
/// contain the text literally.
///
/// Redirection without `path`: a `mod.rs` beside a `name.rs` is a compile
/// error, and an `include!` at the declaration site is not a `mod` item, so
/// the pinned declaration line would be missing or altered. A second
/// declaration produced by a macro defined elsewhere is a duplicate-module
/// error beside the pinned one.
///
/// Residual: a macro defined in another file, carrying a `path` attribute,
/// invoked in an ancestor so that its input wraps the unchanged pinned
/// declaration line (`m! {` above it, `}` below) would compile a different
/// file without failing this guard. A reviewer of an ancestor diff checks
/// for a macro invocation around these declarations.
const CRATE_ROOT: &str = include_str!("../lib.rs");
const ECHO_OPERATION: &str = include_str!("../echo_operation.rs");
const SETTLEMENT: &str = include_str!("settlement.rs");
const HOST: &str = include_str!("../trusted_runtime_host.rs");

const ANCESTORS: [(&str, &str); 4] = [
    ("lib.rs", CRATE_ROOT),
    ("echo_operation.rs", ECHO_OPERATION),
    ("echo_operation/settlement.rs", SETTLEMENT),
    ("trusted_runtime_host.rs", HOST),
];

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Byte offsets where `word` occurs bounded by non-identifier bytes. Any
/// non-ASCII byte counts as a boundary, so the check over-reports.
fn word_offsets(text: &str, word: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let needle = word.as_bytes();
    (0..=bytes.len().saturating_sub(needle.len()))
        .filter(|&at| {
            bytes[at..].starts_with(needle)
                && (at == 0 || !is_identifier_byte(bytes[at - 1]))
                && bytes
                    .get(at + needle.len())
                    .is_none_or(|&next| !is_identifier_byte(next))
        })
        .collect()
}

/// The full line containing byte offset `at`.
fn line_at(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[at..]
        .find('\n')
        .map_or(text.len(), |newline| at + newline);
    &text[start..end]
}

/// Bytes allowed, past whitespace, before the word `path`: those that
/// precede it in ancestor prose and code today, none of which can open an
/// attribute.
fn may_precede_path(byte: u8) -> bool {
    is_identifier_byte(byte) || b"\"&(,={|".contains(&byte)
}

/// No ancestor has the word `path` after `[`, `#`, `/`, `*`, `!` or any
/// other byte outside the allow-list, so no direct `path` attribute, in any
/// spacing or with a comment inside it, can select another file.
#[test]
fn ancestors_have_no_path_attribute() {
    for (file, text) in ANCESTORS {
        let bytes = text.as_bytes();
        let lines: Vec<&str> = word_offsets(text, "path")
            .into_iter()
            .filter(|&at| {
                let before = bytes[..at].iter().rev().find(|b| !b.is_ascii_whitespace());
                !before.is_some_and(|&byte| may_precede_path(byte))
            })
            .map(|at| line_at(text, at))
            .collect();
        assert!(
            lines.is_empty(),
            "{file} may carry a path attribute: {lines:?}"
        );
    }
}

/// Every line containing `cfg_attr`, in count and content. On a deliberate
/// change, update the list after checking the attribute selects no file.
#[test]
fn ancestor_cfg_attrs_are_pinned() {
    for (file, text, expected) in [
        (
            "lib.rs",
            CRATE_ROOT,
            &[
                "#[cfg_attr(not(feature = \"trusted_runtime\"), allow(dead_code))]",
                "#[cfg_attr(docsrs, doc(cfg(feature = \"delta_validate\")))]",
            ][..],
        ),
        ("echo_operation.rs", ECHO_OPERATION, &[][..]),
        (
            "echo_operation/settlement.rs",
            SETTLEMENT,
            &["#[cfg_attr("][..],
        ),
        ("trusted_runtime_host.rs", HOST, &[][..]),
    ] {
        let lines: Vec<&str> = text
            .match_indices("cfg_attr")
            .map(|(at, _)| line_at(text, at))
            .collect();
        assert_eq!(lines, expected, "`cfg_attr` lines in {file}");
    }
}

/// Byte offsets of `mod`, whitespace, then `name`, then a non-identifier
/// byte, with `mod` itself bounded on the left.
fn declaration_offsets(text: &str, name: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    word_offsets(text, "mod")
        .into_iter()
        .filter(|&at| {
            let mut next = at + 3;
            while bytes.get(next).is_some_and(u8::is_ascii_whitespace) {
                next += 1;
            }
            next > at + 3
                && bytes[next..].starts_with(name.as_bytes())
                && bytes
                    .get(next + name.len())
                    .is_none_or(|&after| !is_identifier_byte(after))
        })
        .collect()
}

/// Each module on the path from the crate root to the two leaves is
/// declared once, on a line equal to its pinned line, so an inline
/// `mod name { … }`, a second or split declaration, or a macro invocation in
/// its place fails.
#[test]
fn declarations_selecting_the_leaves_are_pinned() {
    for (parent, name, expected) in [
        (CRATE_ROOT, "echo_operation", "mod echo_operation;"),
        (
            CRATE_ROOT,
            "trusted_runtime_host",
            "mod trusted_runtime_host;",
        ),
        (ECHO_OPERATION, "settlement", "pub(crate) mod settlement;"),
        (SETTLEMENT, "authority", "mod authority;"),
        (HOST, "direct_seam", "pub(crate) mod direct_seam;"),
    ] {
        let lines: Vec<&str> = declaration_offsets(parent, name)
            .into_iter()
            .map(|at| line_at(parent, at))
            .collect();
        assert_eq!(lines, [expected], "the declaration of `{name}`");
    }
}
