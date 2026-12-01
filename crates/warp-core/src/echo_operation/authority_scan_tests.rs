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
//! tokenizer, makes a failure readable.
//! (iii) A reviewer updating a pin checks that the diff of the pinned file
//! adds no construction of either authorization or of `DirectSeamWitness`, no
//! call of a minting function outside the authorized entry points, widens no
//! visibility, adds no attribute, derive, trait impl, macro or child module,
//! and keeps the test adapter under `#[cfg(test)]`.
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
