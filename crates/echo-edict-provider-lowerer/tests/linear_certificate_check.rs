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

mod replace_range_request;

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
    let lowered = get(get(&target, "intents"), &name);
    let signatures = signatures(get(get(&module, "intents"), &name), lowered, &exports);
    instruction_relation::check(
        &module,
        &name,
        lowered,
        &exports,
        &signatures,
        &encode(certificate).expect("canonical"),
    )
    .map(|checked| checked.work)
}

/// Each effect step's declared effect, by step id: the export whose
/// coordinate ends in the Core effect's member name. A test stand-in for
/// warp-core's lowering relation, which resolves the name exactly.
fn signatures<'a>(intent: &'a V, lowered: &'a V, exports: &'a V) -> BTreeMap<&'a str, &'a V> {
    let V::Array(effects) = get(exports, "effects") else {
        panic!("effects")
    };
    let mut signatures = BTreeMap::new();
    for (core, step) in
        echo_edict_pure::control_order::instructions(intent, lowered).expect("pairs")
    {
        if get(core, "kind") != &V::Text("effect".into()) {
            continue;
        }
        let (V::Text(id), V::Text(effect)) = (get(step, "id"), get(core, "effect")) else {
            panic!("effect step")
        };
        let member = format!(".{}", effect.rsplit('.').next().expect("member"));
        let declared: Vec<&V> = effects
            .iter()
            .filter(|declared| {
                matches!(get(declared, "coordinate"), V::Text(c) if c.ends_with(&member))
            })
            .collect();
        assert_eq!(declared.len(), 1, "{effect}");
        signatures.insert(id.as_str(), declared[0]);
    }
    signatures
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

/// Changes, in every body of `certificate`, the first entry that `change`
/// rewrites, looking only at one part (`1` nodes, `2` rounds, `3` let
/// ceilings) of each body.
fn in_part(certificate: &V, part: usize, change: &mut dyn FnMut(&V) -> Option<V>) -> Option<V> {
    let mut tampered = certificate.clone();
    let V::Map(entries) = &mut tampered else {
        panic!("map")
    };
    let (_, V::Array(bodies)) = entries
        .iter_mut()
        .find(|(k, _)| k == &V::Text("bodies".into()))
        .expect("bodies")
    else {
        panic!("bodies")
    };
    let changed = bodies.iter_mut().any(|body| {
        let V::Array(body) = body else { panic!("body") };
        let V::Array(entries) = &mut body[part] else {
            panic!("part")
        };
        entries.iter_mut().any(|entry| tamper(entry, change))
    });
    changed.then_some(tampered)
}

/// The revised ReplaceRange's package, as hex, and the typing certificate
/// the lowerer embedded in it.
fn replace_range() -> (String, V) {
    let success =
        echo_edict_provider_lowerer::lower(replace_range_request::revised_replace_range())
            .expect("lowered");
    let package = success.outputs[0].artifact.bytes.clone();
    let package_value = decode(&package).expect("package");
    let V::Bytes(program) = get(&package_value, "program") else {
        panic!("program bytes")
    };
    let program = decode(program).expect("program");
    let V::Bytes(certificate) = get(&program, "typing_certificate") else {
        panic!("certificate bytes")
    };
    (
        hex::encode(&package),
        decode(certificate).expect("certificate"),
    )
}

/// The ceiling, round and call-site records each have one reading, so any
/// one changed entry is refused (#1241): a lower operand ceiling or `let`
/// cap than its shape or cited fact proves, a cited ceiling witness that
/// does not prove it, a round bound one more or one less than the judged
/// one, and a call-site leaf that names another fact. Each kind is tried on
/// every retained program that records one.
#[test]
fn a_wrong_ceiling_round_or_call_site_leaf_is_refused() {
    let mut tried: BTreeMap<&str, usize> = BTreeMap::new();
    let mut programs: Vec<(String, String, V)> = corpus()
        .into_iter()
        .filter_map(|(name, hex)| {
            let certificate = std::panic::catch_unwind(|| certify(&hex)).ok()?.ok()?;
            Some((name, hex, certificate))
        })
        .collect();
    // The revised ReplaceRange records operand ceilings and rounds, which
    // none of the retained corpus programs does.
    let (hex, certificate) = replace_range();
    let accepted = check(&hex, &certificate);
    assert!(accepted.is_ok(), "the untampered certificate: {accepted:?}");
    programs.push(("replace-range-revised".into(), hex, certificate));
    for (name, hex, certificate) in programs {
        let lower = |value: &V| match value {
            V::Integer(cap) if *cap > 0 => Some(V::Integer(cap - 1)),
            _ => None,
        };
        let cases = [
            (
                "operand ceiling",
                in_part(&certificate, 1, &mut |value| match value {
                    V::Array(node) if node.len() == 3 => {
                        let V::Array(ceiling) = &node[2] else {
                            return None;
                        };
                        let cap = lower(&ceiling[0])?;
                        Some(V::Array(vec![
                            node[0].clone(),
                            node[1].clone(),
                            V::Array(vec![cap, ceiling[1].clone()]),
                        ]))
                    }
                    _ => None,
                }),
            ),
            (
                "ceiling witness",
                in_part(&certificate, 1, &mut |value| match value {
                    V::Array(node) if node.len() == 3 => {
                        let V::Array(ceiling) = &node[2] else {
                            return None;
                        };
                        let V::Array(witness) = &ceiling[1] else {
                            return None;
                        };
                        let V::Integer(at) = witness[1] else {
                            return None;
                        };
                        Some(V::Array(vec![
                            node[0].clone(),
                            node[1].clone(),
                            V::Array(vec![
                                ceiling[0].clone(),
                                V::Array(vec![witness[0].clone(), V::Integer(at + 1)]),
                            ]),
                        ]))
                    }
                    _ => None,
                }),
            ),
            (
                "let cap",
                in_part(&certificate, 3, &mut |value| match value {
                    V::Array(entry) if entry.len() == 3 => Some(V::Array(vec![
                        entry[0].clone(),
                        lower(&entry[1])?,
                        entry[2].clone(),
                    ])),
                    _ => None,
                }),
            ),
            (
                "round bound up",
                in_part(&certificate, 2, &mut |value| match value {
                    V::Array(round) if round.len() == 2 => {
                        let V::Integer(bound) = round[0] else {
                            return None;
                        };
                        Some(V::Array(vec![V::Integer(bound + 1), round[1].clone()]))
                    }
                    _ => None,
                }),
            ),
            (
                "round bound down",
                in_part(&certificate, 2, &mut |value| match value {
                    V::Array(round) if round.len() == 2 => {
                        Some(V::Array(vec![lower(&round[0])?, round[1].clone()]))
                    }
                    _ => None,
                }),
            ),
            ("call-site leaf", {
                let mut tampered = certificate.clone();
                let V::Map(entries) = &mut tampered else {
                    panic!("map")
                };
                let (_, calls) = entries
                    .iter_mut()
                    .find(|(k, _)| k == &V::Text("calls".into()))
                    .expect("calls");
                tamper(calls, &mut |value| match value {
                    V::Array(leaf) if leaf.len() == 2 && matches!(leaf[1], V::Array(_)) => {
                        let V::Integer(fact) = leaf[0] else {
                            return None;
                        };
                        Some(V::Array(vec![V::Integer(fact + 1), leaf[1].clone()]))
                    }
                    _ => None,
                })
                .then_some(tampered)
            }),
        ];
        for (kind, tampered) in cases {
            let Some(tampered) = tampered else { continue };
            *tried.entry(kind).or_default() += 1;
            assert!(
                check(&hex, &tampered).is_err(),
                "{name}: a wrong {kind} was accepted"
            );
        }
    }
    // Neither the corpus nor the revised ReplaceRange records a `let` cap or
    // a call site; echo-edict-pure's `a_lowered_let_cap_is_refused` and
    // `a_call_site_leaf_naming_another_fact_is_refused` cover those.
    for kind in [
        "operand ceiling",
        "ceiling witness",
        "round bound up",
        "round bound down",
    ] {
        assert!(
            tried.get(kind).is_some_and(|n| *n > 0),
            "no program records a {kind}"
        );
    }
}

const ORDERED_RECORD_Z_FIRST: &str =
    include_str!("fixtures/effect-programs/ordered-record-z-first.hex");

/// The node table of the body named `name` in `certificate`.
fn body_nodes<'a>(certificate: &'a V, name: &str) -> &'a Vec<V> {
    let V::Array(bodies) = get(certificate, "bodies") else {
        panic!("bodies")
    };
    let body = bodies
        .iter()
        .find(|body| matches!(body, V::Array(body) if body[0] == V::Text(name.into())))
        .unwrap_or_else(|| panic!("body {name}"));
    let V::Array(body) = body else { panic!("body") };
    let V::Array(nodes) = &body[1] else {
        panic!("nodes")
    };
    nodes
}

/// A helper whose result is typed contextually (an `orderedRecord` result
/// typed by the declared result type) records its expression nodes like any
/// other body, and a certificate without them is refused (#1284).
#[test]
fn a_contextually_typed_helper_result_has_node_records() {
    let certificate = certify(ORDERED_RECORD_Z_FIRST).expect("certified");
    assert!(
        !body_nodes(&certificate, "helper:app.pair").is_empty(),
        "helper:app.pair has no node records"
    );
    let mut stripped = certificate;
    let V::Map(entries) = &mut stripped else {
        panic!("map")
    };
    let (_, V::Array(bodies)) = entries
        .iter_mut()
        .find(|(k, _)| k == &V::Text("bodies".into()))
        .expect("bodies")
    else {
        panic!("bodies")
    };
    for body in bodies.iter_mut() {
        let V::Array(body) = body else { panic!("body") };
        if body[0] == V::Text("helper:app.pair".into()) {
            body[1] = V::Array(Vec::new());
        }
    }
    refused(check(ORDERED_RECORD_Z_FIRST, &stripped));
}

/// Declared types are resolved under the caller's recording limit, not the
/// runtime's 65,536-node budget (#1284): five unused record types of ten
/// fields, each over the previous one, expand past 65,536 nodes, and the
/// program still certifies under 2,097,152.
#[test]
fn declared_types_resolve_under_the_recording_limit() {
    let (mut module, target, exports, name) = program(SLICE_PROVEN);
    let V::Map(entries) = &mut module else {
        panic!("module")
    };
    let (_, V::Map(types)) = entries
        .iter_mut()
        .find(|(k, _)| k == &V::Text("types".into()))
        .expect("types")
    else {
        panic!("types")
    };
    for level in 1..=5 {
        let item = if level == 1 {
            "U8".to_owned()
        } else {
            format!("Nested{}", level - 1)
        };
        let fields = (0..10)
            .map(|field| (V::Text(format!("f{field}")), V::Text(item.clone())))
            .collect();
        types.push((
            V::Text(format!("Nested{level}")),
            V::Map(vec![
                (V::Text("kind".into()), V::Text("Record".into())),
                (V::Text("fields".into()), V::Map(fields)),
            ]),
        ));
    }
    let key = |entry: &(V, V)| match &entry.0 {
        V::Text(text) => (text.len(), text.clone()),
        _ => panic!("text key"),
    };
    types.sort_by_key(key);
    // Canonical CBOR also orders the record's own keys.
    for (_, ty) in types.iter_mut() {
        if let V::Map(fields) = ty {
            fields.sort_by_key(key);
        }
    }
    let lowered = get(get(&target, "intents"), &name);
    let certified = instruction_relation::certify(
        &module,
        &name,
        lowered,
        &exports,
        &BTreeMap::new(),
        2_097_152,
    );
    assert!(certified.is_ok(), "{certified:?}");
    // Echo's linear check accepts the same certificate.
    let signatures = signatures(get(get(&module, "intents"), &name), lowered, &exports);
    let checked = instruction_relation::check(
        &module,
        &name,
        lowered,
        &exports,
        &signatures,
        &encode(&certified.expect("certified")).expect("canonical"),
    );
    assert!(checked.is_ok(), "{:?}", checked.map(|checked| checked.work));
}

/// Echo's check reads each declared type one level, under the budget the
/// lowerer recorded it under, not the runtime's 65,536-node budget (#1243):
/// one declared record of 65,537 fields certifies and is checked.
#[test]
fn a_declaration_wider_than_65536_nodes_is_checked_under_the_recording_limit() {
    let (mut module, target, exports, name) = program(SLICE_PROVEN);
    let V::Map(entries) = &mut module else {
        panic!("module")
    };
    let (_, V::Map(types)) = entries
        .iter_mut()
        .find(|(k, _)| k == &V::Text("types".into()))
        .expect("types")
    else {
        panic!("types")
    };
    // Same-length names, so their text order is the canonical order.
    let fields = (0..65_537)
        .map(|field| (V::Text(format!("f{field:05}")), V::Text("U8".into())))
        .collect();
    types.push((
        V::Text("WideRecord".into()),
        V::Map(vec![
            (V::Text("kind".into()), V::Text("Record".into())),
            (V::Text("fields".into()), V::Map(fields)),
        ]),
    ));
    types.sort_by_key(|entry: &(V, V)| match &entry.0 {
        V::Text(text) => (text.len(), text.clone()),
        _ => panic!("text key"),
    });
    let lowered = get(get(&target, "intents"), &name);
    let certified = instruction_relation::certify(
        &module,
        &name,
        lowered,
        &exports,
        &BTreeMap::new(),
        2_097_152,
    )
    .expect("certified under the recording limit");
    let signatures = signatures(get(get(&module, "intents"), &name), lowered, &exports);
    let checked = instruction_relation::check(
        &module,
        &name,
        lowered,
        &exports,
        &signatures,
        &encode(&certified).expect("canonical"),
    );
    assert!(checked.is_ok(), "{:?}", checked.map(|checked| checked.work));
}

/// A certificate's type table cannot build a type nested deeper than any
/// judgment produces: a chain of 50,000 `option` entries, each over the
/// previous one, is refused as an invalid artifact instead of being built
/// (and overflowing the stack when it is dropped).
#[test]
fn a_type_table_nested_past_the_judgment_depth_is_refused() {
    let mut certificate = certify(SLICE_PROVEN).expect("certified");
    let V::Map(entries) = &mut certificate else {
        panic!("map")
    };
    let (_, types) = entries
        .iter_mut()
        .find(|(k, _)| k == &V::Text("types".into()))
        .expect("types");
    let mut chain = vec![V::Array(vec![V::Text("bool".into())])];
    for at in 0..50_000_i128 {
        chain.push(V::Array(vec![V::Text("option".into()), V::Integer(at)]));
    }
    *types = V::Array(chain);
    assert!(matches!(
        check(SLICE_PROVEN, &certificate),
        Err(EvaluationError::InvalidArtifact)
    ));
}
