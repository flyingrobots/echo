// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! Echo's installation check of the typing certificate (C020 T6, #1241):
//! `instruction_relation::check` runs the shared judgment once against the
//! certificate, reading only the fact each obligation cites.
//!
//! Oracle: the reference check (`check_certificate`, which records again and
//! compares bytes) on the retained corpus. Every program the judgment
//! accepts has a certificate the linear check accepts; any one changed
//! entry is refused.
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_pure::{instruction_relation, EvaluationError};
use std::collections::BTreeMap;

fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

/// The embedded Core, Target IR and exports, and the intent's name.
fn program(hex: &str) -> (V, V, V, String) {
    let package = decode(&hex::decode(hex.trim()).expect("hex")).expect("package");
    let unwrap = |value: &V, key| {
        let V::Bytes(bytes) = get(value, key) else {
            panic!("bytes {key}")
        };
        decode(bytes).expect(key)
    };
    let program = unwrap(&package, "program");
    let bundle = unwrap(&program, "compiled_program");
    let embedded = |key| unwrap(&bundle, key);
    let V::Text(name) = get(&bundle, "intent") else {
        panic!("intent")
    };
    (
        embedded("core_artifact"),
        embedded("target_ir_artifact"),
        embedded("lawpack_exports_artifact"),
        name.clone(),
    )
}

fn certify(hex: &str) -> Result<V, EvaluationError> {
    let (module, target, exports, name) = program(hex);
    instruction_relation::certify(
        &module,
        &name,
        get(get(&target, "intents"), &name),
        &exports,
        &BTreeMap::new(),
        65_536,
    )
}

fn check(hex: &str, certificate: &V) -> Result<u64, EvaluationError> {
    let (module, target, exports, name) = program(hex);
    instruction_relation::check(
        &module,
        &name,
        get(get(&target, "intents"), &name),
        &exports,
        &BTreeMap::new(),
        &encode(certificate).expect("canonical"),
    )
    .map(|checked| checked.work)
}

/// Every retained effect program fixture, by name.
fn corpus() -> Vec<(String, String)> {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/effect-programs"
    );
    let mut programs = std::fs::read_dir(directory)
        .expect("fixtures")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "hex"))
        .map(|path| {
            (
                path.file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read_to_string(&path).expect("hex"),
            )
        })
        .collect::<Vec<_>>();
    programs.sort();
    programs
}

#[test]
fn the_linear_check_accepts_every_certificate_the_judgment_records() {
    let mut accepted = 0;
    for (name, hex) in corpus() {
        // Fixtures that are not effect packages or that the judgment refuses
        // have no certificate to check.
        let Ok(Ok(certificate)) = std::panic::catch_unwind(|| certify(&hex)) else {
            continue;
        };
        accepted += 1;
        assert!(
            check(&hex, &certificate).is_ok(),
            "{name}: {:?}",
            check(&hex, &certificate)
        );
    }
    assert!(accepted >= 10, "{accepted} accepted programs");
}

/// Replaces the first value in `value` for which `change` returns a
/// replacement, in pre-order.
fn tamper(value: &mut V, change: &mut dyn FnMut(&V) -> Option<V>) -> bool {
    if let Some(replacement) = change(value) {
        *value = replacement;
        return true;
    }
    match value {
        V::Array(items) => items.iter_mut().any(|item| tamper(item, change)),
        V::Map(fields) => fields.iter_mut().any(|(_, item)| tamper(item, change)),
        _ => false,
    }
}

fn with(certificate: &V, key: &str, change: &mut dyn FnMut(&V) -> Option<V>) -> V {
    let mut tampered = certificate.clone();
    let V::Map(entries) = &mut tampered else {
        panic!("map")
    };
    let at = entries
        .iter()
        .position(|(k, _)| k == &V::Text(key.into()))
        .expect(key);
    assert!(tamper(&mut entries[at].1, change), "{key} changed");
    assert_ne!(&tampered, certificate);
    tampered
}

const SLICE_PROVEN: &str = include_str!("fixtures/effect-programs/slice-proven.hex");

/// A tampered certificate is refused: as not the judgment's certificate, or
/// because the judgment, reading only what it cites, refuses the program.
fn refused(checked: Result<u64, EvaluationError>) {
    assert!(
        matches!(
            checked,
            Err(EvaluationError::InvalidArtifact | EvaluationError::UnsupportedProgram)
        ),
        "{checked:?}"
    );
}

#[test]
fn a_certificate_with_one_wrong_entry_is_refused() {
    let certificate = certify(SLICE_PROVEN).expect("certified");
    let cases = [
        // One wrong type index on a node.
        with(&certificate, "bodies", &mut |value| match value {
            V::Array(node) if node.len() == 3 && matches!(node[0], V::Integer(_)) => {
                let V::Integer(ty) = node[0] else { return None };
                Some(V::Array(vec![
                    V::Integer(ty + 1),
                    node[1].clone(),
                    node[2].clone(),
                ]))
            }
            _ => None,
        }),
        // One wrong witness: another fact index.
        with(&certificate, "bodies", &mut |value| match value {
            V::Array(proof)
                if proof.len() == 2
                    && matches!(proof[0], V::Integer(0..=3))
                    && matches!(proof[1], V::Integer(_)) =>
            {
                let V::Integer(index) = proof[1] else {
                    return None;
                };
                Some(V::Array(vec![proof[0].clone(), V::Integer(index + 1)]))
            }
            _ => None,
        }),
        // A missing citation.
        with(&certificate, "bodies", &mut |value| match value {
            V::Array(node)
                if node.len() == 3
                    && matches!(&node[1], V::Array(proofs) if !proofs.is_empty()) =>
            {
                Some(V::Array(vec![
                    node[0].clone(),
                    V::Array(Vec::new()),
                    node[2].clone(),
                ]))
            }
            _ => None,
        }),
        // A changed type entry.
        with(&certificate, "types", &mut |value| match value {
            V::Integer(max) if *max > 0 => Some(V::Integer(max - 1)),
            _ => None,
        }),
        // Another schema.
        with(&certificate, "schema", &mut |_| {
            Some(V::Text("echo.typing-certificate/v0".into()))
        }),
    ];
    for tampered in cases {
        refused(check(SLICE_PROVEN, &tampered));
    }
}
