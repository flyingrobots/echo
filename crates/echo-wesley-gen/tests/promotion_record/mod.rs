// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Promoted digests, read from `schemas/edict-provider/components/v1/promotion.json`.
//!
//! `cargo xtask provider-components regenerate` writes that record; the goldens
//! here read it instead of repeating its digests.

const RECORD: &str =
    include_str!("../../../../schemas/edict-provider/components/v1/promotion.json");

/// The provider package digest, without its `sha256:` prefix.
pub const PACKAGE_ARTIFACT_SHA256: &str = sha256(b"packageArtifactSha256");

/// The provider manifest's raw SHA-256.
pub const MANIFEST_RAW_SHA256: &str = sha256(b"manifestRawSha256");

/// Returns the 64 lowercase hex digits after `"key": "`; a missing or malformed
/// value fails compilation.
const fn sha256(key: &[u8]) -> &'static str {
    let bytes = RECORD.as_bytes();
    let mut at = 0;
    while at + key.len() + 5 + 64 < bytes.len() {
        if matches_key(bytes, at, key) {
            let Some((_, rest)) = RECORD.split_at_checked(at + key.len() + 5) else {
                panic!("promotion record value is out of range");
            };
            let Some((value, _)) = rest.split_at_checked(64) else {
                panic!("promotion record value is short");
            };
            assert!(
                is_lowercase_hex(value.as_bytes()),
                "promotion record value is not lowercase SHA-256"
            );
            assert!(
                rest.as_bytes()[64] == b'"',
                "promotion record value is not 64 digits"
            );
            return value;
        }
        at += 1;
    }
    panic!("promotion record has no such key");
}

const fn matches_key(bytes: &[u8], at: usize, key: &[u8]) -> bool {
    if bytes[at] != b'"' {
        return false;
    }
    let mut index = 0;
    while index < key.len() {
        if bytes[at + 1 + index] != key[index] {
            return false;
        }
        index += 1;
    }
    let tail = at + 1 + key.len();
    bytes[tail] == b'"'
        && bytes[tail + 1] == b':'
        && bytes[tail + 2] == b' '
        && bytes[tail + 3] == b'"'
}

const fn is_lowercase_hex(bytes: &[u8]) -> bool {
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if !(byte.is_ascii_digit() || (byte >= b'a' && byte <= b'f')) {
            return false;
        }
        index += 1;
    }
    true
}
