// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Pins Action commit authority (flyingrobots/echo#1044).
//!
//! Scope. What enforces the single authority is Rust privacy: the two
//! commit authorizations (`BatchCommitAuthorization`,
//! `DirectSeamCommitAuthorization`) and the direct-seam witness are
//! constructible only inside two leaf files,
//! `echo_operation/settlement/authority.rs` and
//! `trusted_runtime_host/direct_seam.rs`, and each commit primitive takes its
//! own authorization type. What this guard adds: those two files are pinned
//! whole (a BLAKE3 digest of their exact bytes, with a readable item
//! listing), and the declarations that select them, in the four ancestor
//! files, are checked on raw bytes for a second declaration in the ordinary
//! spellings listed below, an inline module, a `path` attribute in attribute
//! position, and any new or changed `cfg_attr` (pinned in full, with the
//! line it is attached to). The declaration checks are line-based on raw
//! bytes; a declaration deliberately written with a comment or line break
//! between `mod` and the name is not detected; such a declaration is inert
//! unless it also redirects compilation, which is the residual tracked as
//! flyingrobots/echo#1195.
//!
//! What it is not: a defence against an author who deliberately redirects
//! module selection, by a wrapping macro defined in another file or any
//! construct that changes which file is compiled without tripping these
//! checks. Such an author can equally edit the pins. That residual is
//! tracked as flyingrobots/echo#1195 (a CI proof of the compiled module tree
//! from the compiler's own output) and until then rests on review.
//!
//! Reviewer checklist:
//! - When a commit changes a pinned leaf, its diff adds no construction of
//!   either authorization or of `DirectSeamWitness`, no call of a minting
//!   function outside the authorized entry points, no widened visibility,
//!   attribute, derive, trait impl, macro or child module, and keeps the
//!   test adapter under `#[cfg(test)]`.
//! - When a commit changes any ancestor file's `mod` declarations, the
//!   attributes on them, or macro invocations enclosing them, the reviewer
//!   confirms the compiled file is the pinned one.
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
            "# [ expect ( clippy : : too_many_arguments , reason = \" \" ) ] pub ( crate ) fn settle_action_batch_v1 ( candidates : Vec < SchedulerEchoOperationCandidateV1 > , writer_head : WriterHeadKey , state : & mut WorldlineState , journal : & mut crate : : tick_patch : : StateJournal , state_root_before : Hash , commit_global_tick : GlobalTick , policy_id : u32 , unit_holds_bounded_read : bool , ) - > Result < EchoOperationActionBatchSettlementV1 , EchoOperationCommitErrorV1 >",
            "# [ cfg ( feature = \" \" ) ] pub ( crate ) fn commit_direct_seam_prepared_until_g6 ( _witness : crate : : trusted_runtime_host : : direct_seam : : DirectSeamWitness , prepared : & PreparedEchoOperationV1 , state : & mut WorldlineState , commit_global_tick : GlobalTick , ) - > Result < EchoOperationCommitMaterialV1 , EchoOperationCommitErrorV1 >",
            "# [ cfg ( test ) ] pub ( crate ) fn commit_prepared_for_test ( prepared : & PreparedEchoOperationV1 , state : & mut WorldlineState , commit_global_tick : GlobalTick , ) - > Result < EchoOperationCommitMaterialV1 , EchoOperationCommitErrorV1 >",
        ],
        "authority.rs items"
    );
    assert_eq!(
        pin(AUTHORITY_BYTES),
        "a36e147a0cecbc943ba1e162bfa25e4128db8a87c30e6b249da5c04e2fc044b1",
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
/// The checks, on raw bytes with no parsing of Rust or of comments, deny
/// by default: the word `path` may follow, past whitespace, only an
/// identifier byte or one of `" & ( , - = { |`, so `#[path`, `# [ path`, a
/// comment inside the attribute and `r#path` fail, in comments and strings
/// too (a false alarm is preferred to a parse); every `cfg_attr` is pinned
/// in full, from the line it starts on through its closing parenthesis's
/// line, plus the one line after, which covers a `path` inside it; and each
/// module on the path to the leaves appears on exactly one line holding both
/// the word `mod` and its name, equal to a pinned line, and no `mod` line is
/// left unterminated. See the module header for the scope.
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
    is_identifier_byte(byte) || b"\"&(,-={|".contains(&byte)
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

/// Each `cfg_attr` in full: from the start of its line, through the line
/// holding the parenthesis that closes the one after `cfg_attr`, plus the
/// next line (what it is attached to). Raw bracket matching over `(` and
/// `)`; quotes are not interpreted.
fn cfg_attr_spans(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    text.match_indices("cfg_attr")
        .map(|(at, _)| {
            let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
            let mut depth = 0_usize;
            let mut close = text.len();
            for (offset, &byte) in bytes[at..].iter().enumerate() {
                match byte {
                    b'(' => depth += 1,
                    b')' if depth == 1 => {
                        close = at + offset;
                        break;
                    }
                    b')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            let mut end = close;
            for _ in 0..2 {
                end = text[end..]
                    .find('\n')
                    .map_or(text.len(), |newline| end + newline + 1);
            }
            text[start..end].trim_end_matches('\n')
        })
        .collect()
}

/// Every `cfg_attr` in the ancestors, in count and full content. On a
/// deliberate change, update the list after checking the attribute selects
/// no file.
#[test]
fn ancestor_cfg_attrs_are_pinned() {
    for (file, text, expected) in [
        (
            "lib.rs",
            CRATE_ROOT,
            &[
                "#[cfg_attr(not(feature = \"trusted_runtime\"), allow(dead_code))]\nmod echo_operation;",
                "#[cfg_attr(docsrs, doc(cfg(feature = \"delta_validate\")))]\npub use parallel::{merge_deltas, merge_deltas_ok, MergeError};",
            ][..],
        ),
        ("echo_operation.rs", ECHO_OPERATION, &[][..]),
        (
            "echo_operation/settlement.rs",
            SETTLEMENT,
            &["#[cfg_attr(\n    not(feature = \"trusted_runtime\"),\n    allow(unused_imports, reason = \"its production callers need trusted_runtime\")\n)]\npub(crate) use authority::settle_action_batch_v1;"][..],
        ),
        ("trusted_runtime_host.rs", HOST, &[][..]),
    ] {
        assert_eq!(cfg_attr_spans(text), expected, "`cfg_attr` attributes in {file}");
    }
}

/// Every line of `text` holding both the word `mod` and the word `name`,
/// in any order and with anything between them. `r#name` contains the word,
/// since `#` is not an identifier byte.
fn declaration_lines<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    text.lines()
        .filter(|line| !word_offsets(line, "mod").is_empty())
        .filter(|line| !word_offsets(line, name).is_empty())
        .collect()
}

/// No ancestor line holds the word `mod` with no `;` or `{` after its last
/// occurrence, so the ordinary split spellings (`mod` at a line end, or
/// before a block comment that continues on the next line) fail. A line
/// comment after `mod` that contains `;` or `{` is not detected; see the
/// module header.
#[test]
fn ancestor_mod_lines_are_terminated() {
    for (file, text) in ANCESTORS {
        let open: Vec<&str> = text
            .lines()
            .filter(|line| {
                word_offsets(line, "mod")
                    .last()
                    .is_some_and(|&at| !line[at..].contains([';', '{']))
            })
            .collect();
        assert!(
            open.is_empty(),
            "{file} has an unterminated `mod` line: {open:?}"
        );
    }
}

/// Each module on the path from the crate root to the two leaves is
/// declared on the one line that holds both words `mod` and the name, and
/// that line equals its pinned line, so an inline `mod name { … }`, a second
/// declaration in the ordinary spellings listed (plain, `r#name`, a comment
/// between the words on one line), or a macro invocation in its place fails. A comment or string mentioning
/// both words on one line also fails: a false alarm is preferred to a parse.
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
        assert_eq!(
            declaration_lines(parent, name),
            [expected],
            "the declaration of `{name}`"
        );
    }
}
