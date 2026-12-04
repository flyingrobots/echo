// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Rewrites every retained executable-operation package under
//! `tests/fixtures` that carries a compiled program with the typing certificate the shared judgment records
//! now (C020, #1241), and prints each changed package identity as
//! `old new`, so the identity pins can follow. Run explicitly after a
//! certificate layout change:
//! `cargo test -p warp-core --features trusted_runtime --test recertify_retained_packages -- --ignored`.
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, reason = "test code fails loudly")]

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};

fn walk(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("directory") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            walk(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "hex") {
            found.push(path);
        }
    }
}

fn slot<'a>(value: &'a mut V, key: &str) -> Option<&'a mut V> {
    let V::Map(fields) = value else { return None };
    fields
        .iter_mut()
        .find(|(k, _)| k == &V::Text(key.into()))
        .map(|(_, v)| v)
}

/// The package bytes with the program's certificate recorded again, when
/// `bytes` is a package carrying a certified compiled program.
fn recertified(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut package = decode(bytes).ok()?;
    let V::Bytes(program) = slot(&mut package, "program")? else {
        return None;
    };
    let mut program = decode(program).ok()?;
    let V::Bytes(compiled) = slot(&mut program, "compiled_program")?.clone() else {
        return None;
    };
    let certificate = V::Bytes(warp_core::edict_effects::typing_certificate(&compiled).ok()?);
    // A package retained before certificates were required gains one.
    if let Some(current) = slot(&mut program, "typing_certificate") {
        *current = certificate;
    } else {
        let V::Map(fields) = &mut program else {
            return None;
        };
        fields.push((V::Text("typing_certificate".into()), certificate));
    }
    *slot(&mut package, "program")? = V::Bytes(encode(&program).ok()?);
    encode(&package).ok()
}

#[test]
#[ignore = "explicit fixture regeneration only"]
#[allow(
    clippy::print_stderr,
    reason = "the regeneration reports the pins to update"
)]
fn recertify_the_retained_packages() {
    let mut found = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
        &mut found,
    );
    found.sort();
    for path in found {
        let text = std::fs::read_to_string(&path).expect("hex");
        let Ok(bytes) = hex::decode(text.trim()) else {
            continue;
        };
        let Some(fresh) = recertified(&bytes) else {
            continue;
        };
        if fresh == bytes {
            continue;
        }
        let id = |b: &[u8]| hex::encode(warp_core::echo_operation_package_id_v1(b).as_hash());
        // The old and new identities, for updating the pins by hand.
        eprintln!("PIN {} {} {}", id(&bytes), id(&fresh), path.display());
        std::fs::write(&path, format!("{}\n", hex::encode(&fresh))).expect("written");
    }
}
