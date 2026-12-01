// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Pins Action commit authority to the settlement module
//! (flyingrobots/echo#1044).
//!
//! Privacy carries the rule. `CommitAuthorization`, its constructor and the
//! two commit functions are private to `echo_operation::settlement`. The
//! seam-only function requires a `DirectSeamWitness` whose field and
//! constructor are private to `trusted_runtime_host::direct_seam`. Rust
//! extends privacy to a module's descendants, so both modules must stay
//! leaves.
//!
//! This guard checks the two files at the token level: comments, strings
//! and character literals are removed, and each remaining identifier is
//! located by the function that encloses it. Every occurrence of the
//! authority identifiers is pinned, by count, to its allowed enclosing
//! item, and no `mod` item may appear. A call through a function value, an
//! alias, a struct literal split across lines or an attributed `mod`
//! changes those counts.
#![allow(clippy::panic, reason = "test fixtures fail loudly")]

use std::collections::BTreeMap;

const SETTLEMENT: &str = include_str!("settlement.rs");
const SEAM: &str = include_str!("../trusted_runtime_host/direct_seam.rs");

/// The enclosing item of a token outside every function body.
const ITEM: &str = "<item>";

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
                    out.push('r');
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

/// For each occurrence of `ident`, the function whose body encloses it.
fn locations(text: &str, ident: &str) -> BTreeMap<String, usize> {
    let tokens = tokens(text);
    let mut stack: Vec<(String, usize)> = Vec::new();
    let mut depth = 0_usize;
    let mut pending: Option<String> = None;
    let mut found = BTreeMap::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "fn" => pending = tokens.get(index + 1).cloned(),
            ";" => pending = None,
            "{" => {
                depth += 1;
                if let Some(name) = pending.take() {
                    stack.push((name, depth));
                }
            }
            "}" => {
                if stack.last().is_some_and(|(_, open)| *open == depth) {
                    stack.pop();
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        if token == ident {
            let enclosing = stack.last().map_or(ITEM, |(name, _)| name.as_str());
            *found.entry(enclosing.to_owned()).or_insert(0) += 1;
        }
    }
    found
}

fn pinned(entries: &[(&str, usize)]) -> BTreeMap<String, usize> {
    entries
        .iter()
        .map(|(name, count)| ((*name).to_owned(), *count))
        .collect()
}

/// Neither module that holds a private constructor declares a child
/// module, whatever its attributes or visibility.
#[test]
fn authority_modules_are_leaves() {
    assert_eq!(locations(SETTLEMENT, "mod"), pinned(&[]), "settlement");
    assert_eq!(locations(SEAM, "mod"), pinned(&[]), "direct_seam");
}

/// The commit authorization: its field is written only in its definition
/// and `mint`, and `mint` is named only by its definition and the three
/// settlement entry points.
#[test]
fn action_commit_authority_has_one_production_caller() {
    assert_eq!(
        locations(SETTLEMENT, "mint"),
        pinned(&[
            ("commit_direct_seam_prepared_until_g6", 1),
            ("commit_prepared_for_test", 1),
            ("settle_action_batch_v1", 1),
            (ITEM, 1),
        ]),
        "mint"
    );
    assert_eq!(
        locations(SETTLEMENT, "_private"),
        pinned(&[("mint", 1), (ITEM, 1)]),
        "the commit authorization's field"
    );
    assert_eq!(
        locations(SETTLEMENT, "CommitAuthorization"),
        pinned(&[
            ("commit_direct_seam_prepared_until_g6", 1),
            ("commit_prepared_for_test", 1),
            ("settle_action_batch_v1", 1),
            (ITEM, 4),
        ]),
        "CommitAuthorization"
    );
}

/// The direct-seam witness: built only by `issue`, which only the seam
/// calls, and the seam-only function is called only by the seam.
#[test]
fn direct_seam_witness_is_built_only_by_the_seam() {
    assert_eq!(
        locations(SEAM, "issue"),
        pinned(&[("commit_prepared_echo_operation_v1", 1), (ITEM, 1)]),
        "issue"
    );
    assert_eq!(
        locations(SEAM, "_private"),
        pinned(&[("issue", 1), (ITEM, 1)]),
        "the witness's field"
    );
    assert_eq!(
        locations(SEAM, "DirectSeamWitness"),
        pinned(&[("commit_prepared_echo_operation_v1", 1), (ITEM, 2)]),
        "DirectSeamWitness"
    );
    assert_eq!(
        locations(SEAM, "commit_direct_seam_prepared_until_g6"),
        pinned(&[("commit_prepared_echo_operation_v1", 1), (ITEM, 1)]),
        "the seam-only function"
    );
}
