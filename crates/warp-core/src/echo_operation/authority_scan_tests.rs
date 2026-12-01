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
//! The CLOSED-WORLD rule this guard enforces, deny by default:
//! (a) the two files may contain only the attributes and item keywords
//!     listed in `guarded_files_are_a_closed_world`, and no trait
//!     implementation; anything else fails. Allowed attributes: in
//!     settlement, `#[cfg(feature = ...)]` on the seam-only function,
//!     `#[cfg(test)]` on the test adapter and the one `#[expect]` on the
//!     batch commit; in direct_seam, `#[doc(hidden)]` on the seam method.
//!     Neither type nor its impl block carries an attribute, so no `derive`
//!     can construct either. Allowed items: settlement one `use`, one
//!     `struct`, one `impl` and functions; direct_seam three `use`, one
//!     `struct`, two `impl` and functions.
//! (b) every occurrence of a guarded name is pinned by count per enclosing
//!     function;
//! (c) the declarations of both types, their impl blocks with the
//!     constructors, and the seam function's and seam method's signatures
//!     are compared as full normalized token sequences against pinned
//!     expectations, so any change to them fails until the pin is updated.
//! A trait implementation in another file of the crate (for example
//! `impl Default for DirectSeamWitness`) cannot construct either type: it
//! would need the private field, which only the declaring module can name;
//! (c) keeps the field private.
//!
//! The principle: this guard pins EVERY occurrence of each guarded name, in
//! any syntactic position, to an allowed count per enclosing function, and
//! forbids the constructs that can introduce a guarded name without
//! spelling it. It works on tokens: comments, strings and character
//! literals are removed and raw identifiers (`r#name`) are read as `name`.
//! Unicode escapes are not valid in Rust identifiers, so a guarded name
//! cannot be spelled another way.
//!
//! Spelled occurrences that the counts catch: calls through a function value
//! (`(DirectSeamWitness::issue)()`), qualified paths
//! (`<DirectSeamWitness>::issue()`), `Self::issue()` and `Self { _private }`
//! inside the type's impl (the `issue` and `_private` tokens are counted),
//! struct literals split across lines, and a type alias
//! (`type W = DirectSeamWitness;` adds an occurrence). Method-call syntax
//! does not apply: neither constructor takes `self`.
//!
//! Forbidden, because they can introduce a guarded name unspelled: a `use`
//! or path renaming a guarded name (`as` after it), macro definitions
//! (`macro_rules`), any macro invocation whose tokens contain a guarded name,
//! `include!`-family macros, `#[path]` attributes, and `mod` items.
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

/// The guarded names.
const GUARDED: [&str; 7] = [
    "mint",
    "CommitAuthorization",
    "_private",
    "issue",
    "DirectSeamWitness",
    "commit_direct_seam_prepared_until_g6",
    "commit_prepared_to_state",
];

/// The constructs that could introduce a guarded name without spelling it.
fn forbidden_constructs(text: &str) -> Vec<String> {
    let tokens = tokens(text);
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let next = tokens.get(index + 1).map(String::as_str);
        if token == "macro_rules" {
            found.push("a macro definition".to_owned());
        }
        if token.starts_with("include") && next == Some("!") {
            found.push(format!("{token}!"));
        }
        if token == "#"
            && next == Some("[")
            && tokens.get(index + 2).map(String::as_str) == Some("path")
        {
            found.push("a #[path] attribute".to_owned());
        }
        if GUARDED.contains(&token.as_str()) && next == Some("as") {
            found.push(format!("a rename of {token}"));
        }
        if next == Some("!")
            && matches!(
                tokens.get(index + 2).map(String::as_str),
                Some("(" | "[" | "{")
            )
        {
            let mut depth = 0_usize;
            for inner in tokens.iter().skip(index + 2) {
                match inner.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    name if GUARDED.contains(&name) => {
                        found.push(format!("{token}! naming {name}"));
                    }
                    _ => {}
                }
            }
        }
    }
    found
}

/// Neither file uses a construct that could hide a guarded name.
#[test]
fn no_construct_introduces_a_guarded_name_unspelled() {
    assert_eq!(
        forbidden_constructs(SETTLEMENT),
        Vec::<String>::new(),
        "settlement"
    );
    assert_eq!(
        forbidden_constructs(SEAM),
        Vec::<String>::new(),
        "direct_seam"
    );
}

/// The tokens directly before `fn name` or the field `name`: a visibility
/// qualifier ends in `pub` or in the `)` of `pub(...)`.
fn declaration_is_private(text: &str, introducer: &str, name: &str) -> bool {
    let tokens = tokens(text);
    (0..tokens.len()).all(|index| {
        let declares = if introducer.is_empty() {
            tokens[index] == name && tokens.get(index + 1).map(String::as_str) == Some(":")
        } else {
            tokens[index] == introducer && tokens.get(index + 1).map(String::as_str) == Some(name)
        };
        if !declares {
            return true;
        }
        // Back over the qualifiers a declaration may carry before its
        // visibility: `const`, `unsafe`, `async` and `extern`.
        let mut before = index;
        while before > 0
            && matches!(
                tokens[before - 1].as_str(),
                "const" | "unsafe" | "async" | "extern"
            )
        {
            before -= 1;
        }
        !matches!(
            tokens.get(before.wrapping_sub(1)).map(String::as_str),
            Some("pub" | ")")
        )
    })
}

/// Each constructor and each private field is declared without a visibility
/// qualifier.
#[test]
fn constructors_and_fields_stay_private() {
    assert!(
        declaration_is_private(SETTLEMENT, "fn", "mint"),
        "mint is widened"
    );
    assert!(
        declaration_is_private(SEAM, "fn", "issue"),
        "issue is widened"
    );
    assert!(
        declaration_is_private(SETTLEMENT, "", "_private"),
        "the commit authorization's field is widened"
    );
    assert!(
        declaration_is_private(SEAM, "", "_private"),
        "the witness's field is widened"
    );
}

/// Item and attribute keywords pinned by count (closed world, rule a).
const ITEM_KEYWORDS: [&str; 14] = [
    "use",
    "struct",
    "enum",
    "union",
    "trait",
    "impl",
    "type",
    "mod",
    "static",
    "const",
    "extern",
    "unsafe",
    "async",
    "macro_rules",
];

/// Every attribute, as its normalized token text, in order.
fn attributes(text: &str) -> Vec<String> {
    let tokens = tokens(text);
    let mut out = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if tokens[index] == "#" {
            let mut start = index + 1;
            if tokens.get(start).map(String::as_str) == Some("!") {
                start += 1;
            }
            if tokens.get(start).map(String::as_str) == Some("[") {
                let mut depth = 0_usize;
                let mut end = start;
                for (offset, token) in tokens[start..].iter().enumerate() {
                    match token.as_str() {
                        "[" | "(" | "{" => depth += 1,
                        "]" | ")" | "}" => {
                            depth -= 1;
                            if depth == 0 {
                                end = start + offset;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                out.push(tokens[index..=end].join(" "));
                index = end + 1;
                continue;
            }
        }
        index += 1;
    }
    out
}

/// The count of each item keyword in the file, at any depth.
fn item_keywords(text: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for token in tokens(text) {
        if ITEM_KEYWORDS.contains(&token.as_str()) {
            *counts.entry(token).or_insert(0) += 1;
        }
    }
    counts
}

/// Whether an `impl` header names a trait (`impl ... for ...`).
fn trait_impls(text: &str) -> usize {
    let tokens = tokens(text);
    tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| *token == "impl")
        .filter(|(index, _)| {
            tokens[index + 1..]
                .iter()
                .take_while(|token| !matches!(token.as_str(), "{" | ";" | "(" | ")"))
                .any(|token| token == "for")
        })
        .count()
}

/// The full normalized token sequence of the declaration that starts with
/// `head` (its attributes and visibility included) up to and including the
/// token `end` at nesting depth zero after it.
fn declaration(text: &str, head: &[&str], end: &str) -> String {
    let tokens = tokens(text);
    let at = tokens
        .windows(head.len())
        .position(|window| window.iter().zip(head).all(|(a, b)| a == b))
        .unwrap_or_else(|| panic!("{head:?} is missing"));
    // Back over visibility and attributes.
    let mut start = at;
    loop {
        match tokens.get(start.wrapping_sub(1)).map(String::as_str) {
            Some("pub" | "const" | "unsafe" | "async" | "extern") => start -= 1,
            Some(")")
                if tokens.get(start.wrapping_sub(4)).map(String::as_str) == Some("pub")
                    || tokens.get(start.wrapping_sub(3)).map(String::as_str) == Some("(") =>
            {
                while tokens[start - 1] != "pub" {
                    start -= 1;
                }
                start -= 1;
            }
            Some("]") => {
                let mut depth = 0_usize;
                while start > 0 {
                    start -= 1;
                    match tokens[start].as_str() {
                        "]" => depth += 1,
                        "[" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if tokens.get(start.wrapping_sub(1)).map(String::as_str) == Some("#") {
                    start -= 1;
                }
            }
            _ => break,
        }
    }
    let mut depth = 0_usize;
    let mut finish = at;
    for (offset, token) in tokens[at..].iter().enumerate() {
        if token == end && depth == 0 {
            finish = at + offset;
            break;
        }
        match token.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 && token == end {
                    finish = at + offset;
                    break;
                }
            }
            _ => {}
        }
    }
    tokens[start..=finish].join(" ")
}

fn texts(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// Rule (a): the two files hold only the allow-listed attributes and item
/// keywords, and no trait implementation.
#[test]
fn guarded_files_are_a_closed_world() {
    assert_eq!(
        attributes(SETTLEMENT),
        texts(&[
            "# [ cfg ( feature = \" \" ) ]",
            "# [ cfg ( test ) ]",
            "# [ expect ( clippy : : too_many_arguments , reason = \" \" ) ]",
        ]),
        "settlement attributes"
    );
    assert_eq!(
        attributes(SEAM),
        texts(&["# [ doc ( hidden ) ]"]),
        "direct_seam attributes"
    );
    assert_eq!(
        item_keywords(SETTLEMENT),
        pinned(&[("impl", 1), ("struct", 1), ("use", 1)]),
        "settlement item keywords"
    );
    assert_eq!(
        item_keywords(SEAM),
        pinned(&[("impl", 2), ("struct", 1), ("use", 3)]),
        "direct_seam item keywords"
    );
    assert_eq!(trait_impls(SETTLEMENT), 0, "settlement trait impls");
    assert_eq!(trait_impls(SEAM), 0, "direct_seam trait impls");
}

/// Rule (c): the declarations of the two types, their constructors and the
/// seam's two signatures are pinned as full normalized token sequences.
#[test]
fn authority_declarations_are_pinned() {
    for (text, head, end, expected) in [
        (
            SETTLEMENT,
            &["struct", "CommitAuthorization"][..],
            "}",
            "struct CommitAuthorization { _private : ( ) , }",
        ),
        (
            SETTLEMENT,
            &["impl", "CommitAuthorization"][..],
            "}",
            "impl CommitAuthorization { fn mint ( ) - > Self { Self { _private : ( ) } } }",
        ),
        (
            SEAM,
            &["struct", "DirectSeamWitness"][..],
            "}",
            "pub ( crate ) struct DirectSeamWitness { _private : ( ) , }",
        ),
        (
            SEAM,
            &["impl", "DirectSeamWitness"][..],
            "}",
            "impl DirectSeamWitness { fn issue ( ) - > Self { Self { _private : ( ) } } }",
        ),
        (
            SETTLEMENT,
            &["fn", "commit_direct_seam_prepared_until_g6"][..],
            "{",
            "# [ cfg ( feature = \" \" ) ] pub ( crate ) fn commit_direct_seam_prepared_until_g6 ( _witness : crate : : trusted_runtime_host : : direct_seam : : DirectSeamWitness , prepared : & PreparedEchoOperationV1 , state : & mut WorldlineState , commit_global_tick : GlobalTick , ) - > Result < EchoOperationCommitMaterialV1 , EchoOperationCommitErrorV1 > {",
        ),
        (
            SEAM,
            &["fn", "commit_prepared_echo_operation_v1"][..],
            "{",
            "# [ doc ( hidden ) ] pub fn commit_prepared_echo_operation_v1 ( & mut self , prepared : Box < PreparedEchoOperationV1 > , ) - > Result < EchoOperationExecutionEvidenceV1 , TrustedRuntimeHostError > {",
        ),
    ] {
        assert_eq!(declaration(text, head, end), expected, "{head:?}");
    }
}
