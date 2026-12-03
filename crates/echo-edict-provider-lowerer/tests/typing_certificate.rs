// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The typing certificate (ruling C020) is recorded by the shared judgment
//! in `echo-edict-pure`, and the same judgment checks it (T5).
//!
//! Oracle: the retained corpus programs, whose verdicts are fixed. Each
//! accepted program yields a certificate that names the proving fact of
//! every proven node (T4) and the round bound of every loop (C022 rule 2);
//! a certificate changed in any one entry is refused.
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_provider_lowerer::effect_publication::typing_certificate;
use echo_edict_pure::{certificate::SCHEMA, instruction_relation, EvaluationError};
use std::collections::BTreeMap;

fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn items(value: &V) -> &[V] {
    let V::Array(items) = value else {
        panic!("array")
    };
    items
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

fn check(hex: &str, certificate: &V) -> Result<(), EvaluationError> {
    let (module, target, exports, name) = program(hex);
    instruction_relation::check_certificate(
        &module,
        &name,
        get(get(&target, "intents"), &name),
        &exports,
        &BTreeMap::new(),
        65_536,
        &encode(certificate).expect("canonical"),
    )
}

/// The intent body's `[label, nodes, rounds]`.
fn intent_body(certificate: &V) -> &[V] {
    let body = items(get(certificate, "bodies"))
        .last()
        .expect("an intent body");
    let fields = items(body);
    let V::Text(label) = &fields[0] else {
        panic!("label")
    };
    assert!(label.starts_with("intent:"), "{label}");
    fields
}

const SLICE_PROVEN: &str = include_str!("fixtures/effect-programs/slice-proven.hex");
const LOOP: &str = include_str!("fixtures/effect-programs/structured-loop-control.hex");
const TWO_LETS: &str = include_str!("fixtures/effect-programs/two-let-control.hex");

#[test]
fn an_accepted_program_has_a_well_formed_certificate() {
    for hex in [SLICE_PROVEN, TWO_LETS] {
        let certificate = certify(hex).expect("certified");
        assert_eq!(get(&certificate, "schema"), &V::Text(SCHEMA.into()));
        // Every type entry names its children by lower indices only.
        for (index, entry) in items(get(&certificate, "types")).iter().enumerate() {
            assert!(children(entry)
                .iter()
                .all(|child| *child < i128::try_from(index).expect("index")));
        }
        assert!(!items(&intent_body(&certificate)[1]).is_empty());
        assert_eq!(check(hex, &certificate), Ok(()));
    }
}

/// The type indices a type entry names: list items, record fields, nominal
/// and option payloads, variant cases.
fn children(entry: &V) -> Vec<i128> {
    let entry = items(entry);
    let index = |value: &V| match value {
        V::Integer(index) => Some(*index),
        _ => None,
    };
    let pairs = |value: &V| {
        items(value)
            .iter()
            .filter_map(|pair| index(&items(pair)[1]))
            .collect()
    };
    match &entry[0] {
        V::Text(tag) if tag == "list" => index(&entry[1]).into_iter().collect(),
        V::Text(tag) if tag == "record" => pairs(&entry[1]),
        V::Text(tag) if tag == "nominal" => index(&entry[2]).into_iter().collect(),
        V::Text(tag) if tag == "variant" => pairs(&entry[2]),
        V::Text(tag) if tag == "option" => index(&entry[1]).into_iter().collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_refused_program_has_no_certificate() {
    assert_eq!(
        certify(include_str!("fixtures/effect-programs/slice-unproven.hex")),
        Err(EvaluationError::UnsupportedProgram)
    );
}

#[test]
fn a_proven_slice_names_its_one_proving_fact() {
    let certificate = certify(SLICE_PROVEN).expect("certified");
    let proofs: Vec<&V> = items(&intent_body(&certificate)[1])
        .iter()
        .flat_map(|node| items(&items(node)[1]))
        .collect();
    assert!(!proofs.is_empty(), "the slice's order proof is recorded");
    for proof in proofs {
        assert_eq!(items(proof).len(), 2, "one source and one index");
    }
}

/// The program's compiled-program bundle bytes.
fn compiled_program(hex: &str) -> Vec<u8> {
    let package = decode(&hex::decode(hex.trim()).expect("hex")).expect("package");
    let V::Bytes(program) = get(&package, "program") else {
        panic!("program")
    };
    let program = decode(program).expect("program");
    let V::Bytes(bundle) = get(&program, "compiled_program") else {
        panic!("bundle")
    };
    bundle.clone()
}

#[test]
fn a_loop_records_its_certified_round_bound() {
    // Through the lowerer's own route, which supplies the effect signatures.
    let certificate =
        decode(&typing_certificate(&compiled_program(LOOP)).expect("certified loop program"))
            .expect("canonical");
    let body = intent_body(&certificate);
    let rounds = items(&body[2]);
    assert_eq!(rounds.len(), 1);
    let round = items(&rounds[0]);
    let (V::Integer(bound), V::Integer(node)) = (&round[0], &round[1]) else {
        panic!("round")
    };
    assert!(*bound > 0);
    // The certifying node is the iterable, a list whose maximum the bound covers.
    let nodes = items(&body[1]);
    let V::Integer(ty) = &items(&nodes[usize::try_from(*node).expect("index")])[0] else {
        panic!("typed iterable")
    };
    let entry = items(&items(get(&certificate, "types"))[usize::try_from(*ty).expect("index")]);
    assert_eq!(entry[0], V::Text("list".into()));
    let V::Integer(max) = entry[2] else {
        panic!("max")
    };
    assert!(max <= *bound);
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

#[test]
fn a_tampered_certificate_is_refused() {
    let certificate = certify(SLICE_PROVEN).expect("certified");
    let fields = |key: &str| {
        let V::Map(fields) = &certificate else {
            panic!("map")
        };
        fields
            .iter()
            .position(|(k, _)| k == &V::Text(key.into()))
            .expect(key)
    };
    let with = |key: &str, change: &mut dyn FnMut(&V) -> Option<V>| {
        let mut tampered = certificate.clone();
        let V::Map(entries) = &mut tampered else {
            panic!("map")
        };
        assert!(tamper(&mut entries[fields(key)].1, change), "{key} changed");
        tampered
    };
    let cases = [
        // One wrong type index on a node.
        with("bodies", &mut |value| match value {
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
        with("bodies", &mut |value| match value {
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
        // A missing witness.
        with("bodies", &mut |value| match value {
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
        with("types", &mut |value| match value {
            V::Integer(max) if *max > 0 => Some(V::Integer(max - 1)),
            _ => None,
        }),
        // Another schema.
        with("schema", &mut |_| {
            Some(V::Text("echo.typing-certificate/v0".into()))
        }),
    ];
    for tampered in cases {
        assert_ne!(tampered, certificate);
        assert_eq!(
            check(SLICE_PROVEN, &tampered),
            Err(EvaluationError::InvalidArtifact)
        );
    }
}

#[test]
fn recording_leaves_the_judgment_unchanged() {
    for hex in [SLICE_PROVEN, TWO_LETS] {
        let (module, target, exports, name) = program(hex);
        let intent = get(get(&module, "intents"), &name);
        let lowered = get(get(&target, "intents"), &name);
        assert_eq!(
            instruction_relation::validate(&module, intent, lowered, &exports, &BTreeMap::new()),
            Ok(())
        );
        // Recording twice gives the same certificate.
        assert_eq!(certify(hex), certify(hex));
    }
}
