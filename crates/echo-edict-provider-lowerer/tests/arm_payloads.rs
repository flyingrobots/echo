// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! Effect failure arms that build obstruction payloads (flyingrobots/echo#1312).
//!
//! `fixtures/link-arm-payload` is the lowering request the public compiler
//! sent at Amblicit `a4e17b69` (flyingrobots/amblicit#453) for `link` whose
//! outgoing read maps `sourceMissing(query)` to
//! `fx.SourceMissing({ check: b"presence" })` and `edgeBound(query)` to
//! `fx.EdgeBoundExceeded({ anchor: input.anchor, node: query.nodeId })`,
//! built at the compiler's shared-read minimum (257 steps, 8,836 bytes).
//! Its Core and Target IR arms carry `payload`.

mod replace_range_request;

use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as V};
use echo_edict_provider_lowerer::{effect_publication::effect_bound_units, lower};
use replace_range_request::{link_arm_payload, with_edited_ir};

fn field<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn embedded(value: &V, key: &str) -> Vec<u8> {
    let V::Bytes(bytes) = field(value, key) else {
        panic!("bytes {key}")
    };
    bytes.clone()
}

/// The units of the compiler's `effectBound` for `link`.
fn compiler_bound() -> i128 {
    let request = link_arm_payload();
    let target = decode(&request.semantic_inputs[5].artifact.artifact.bytes).expect("target IR");
    let bound = field(field(field(&target, "intents"), "link"), "effectBound");
    assert_eq!(
        field(bound, "tariff"),
        &V::Text("ambyte-tariff/3".to_owned())
    );
    let V::Integer(units) = field(bound, "units") else {
        panic!("units")
    };
    *units
}

/// The lowered package, or the refusal's diagnostic codes.
fn lowered() -> V {
    let success = lower(link_arm_payload()).unwrap_or_else(|refusal| {
        let codes: Vec<(&str, &str)> = refusal
            .diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.code.as_str(), diagnostic.message.as_str()))
            .collect();
        panic!("link with arm payloads is refused: {codes:?}");
    });
    let [output] = success.outputs.as_slice() else {
        panic!("one package");
    };
    decode(&output.artifact.bytes).expect("canonical package")
}

/// The request's arms carry payloads, and it lowers; the package's effect
/// profile is the compiler's `effectBound`, and Echo's shared calculation
/// prices the program to the same units.
#[test]
fn an_effect_arm_with_a_payload_lowers_at_the_compilers_bound() {
    let request = link_arm_payload();
    let core = decode(&request.core.artifact.bytes).expect("core");
    let V::Array(nodes) = field(
        field(field(field(&core, "intents"), "link"), "body"),
        "nodes",
    ) else {
        panic!("nodes")
    };
    let arms = field(&nodes[0], "obstructionMap");
    let payload = field(field(arms, "sourceMissing"), "payload");
    assert!(matches!(payload, V::Map(fields) if fields.len() == 1));

    let package = lowered();
    let program = decode(&embedded(&package, "program")).expect("program envelope");
    let profile = field(&program, "effect_profile");
    let bound = field(profile, "bound");
    assert_eq!(field(bound, "units"), &V::Integer(compiler_bound()));
    let compiled = embedded(&program, "compiled_program");
    let V::Map(fields) = &program else {
        panic!("map")
    };
    let graph_reads = fields
        .iter()
        .find(|(key, _)| key == &V::Text("graph_reads".into()))
        .map(|(_, value)| value);
    assert_eq!(
        effect_bound_units(&compiled, graph_reads).map(i128::from),
        Ok(compiler_bound())
    );
}

/// Where warp-core and the verifier read the lowered package.
fn retained_package_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../warp-core/tests/fixtures/edict-effect-v2-admission/link-arm-payload-executable-operation-package.hex",
    )
}

fn lowered_bytes() -> Vec<u8> {
    let success = lower(link_arm_payload()).expect("lowered");
    success.outputs[0].artifact.bytes.clone()
}

/// The retained copy is exactly what the lowerer emits now.
#[test]
fn the_retained_arm_payload_package_is_the_lowered_one() {
    let retained = include_str!(
        "../../warp-core/tests/fixtures/edict-effect-v2-admission/link-arm-payload-executable-operation-package.hex"
    );
    assert_eq!(
        retained.trim(),
        hex::encode(lowered_bytes()),
        "regenerate with `retain_the_arm_payload_package -- --ignored`"
    );
}

/// Rewrites the retained copy. Run explicitly after a lowering change:
/// `cargo test ... retain_the_arm_payload_package -- --ignored`.
#[test]
#[ignore = "explicit fixture regeneration only"]
fn retain_the_arm_payload_package() {
    std::fs::write(
        retained_package_path(),
        format!("{}\n", hex::encode(lowered_bytes())),
    )
    .expect("written");
}

/// An arm payload's fields, in canonical key order.
type Payload = Vec<(V, V)>;

/// Raises every `coreEvaluationBudget` by `slack` on both axes, so an edit
/// that adds a field is judged rather than refused for its budget.
fn widen_budget(value: &mut V, slack: i128) {
    match value {
        V::Map(fields) => {
            for (key, item) in fields.iter_mut() {
                if key == &V::Text("coreEvaluationBudget".into()) {
                    if let V::Map(axes) = item {
                        for (axis, limit) in axes.iter_mut() {
                            if axis == &V::Text("maxSteps".into())
                                || axis == &V::Text("maxAllocatedBytes".into())
                            {
                                if let V::Integer(limit) = limit {
                                    *limit += slack;
                                }
                            }
                        }
                    }
                } else {
                    widen_budget(item, slack);
                }
            }
        }
        V::Array(items) => items.iter_mut().for_each(|item| widen_budget(item, slack)),
        _ => {}
    }
}

/// Applies `edit` to the payload of every arm, in Core and Target IR alike,
/// whose obstruction value calls `callee`.
fn edit_payload(value: &mut V, callee: &str, edit: &dyn Fn(&mut Payload)) {
    match value {
        V::Map(fields) => {
            let calls = fields.iter().any(|(key, value)| {
                key == &V::Text("value".into())
                    && matches!(value, V::Map(call) if call.iter().any(|(k, v)| {
                        k == &V::Text("callee".into()) && v == &V::Text(callee.into())
                    }))
            });
            for (key, item) in fields.iter_mut() {
                match item {
                    V::Map(payload) if calls && key == &V::Text("payload".into()) => edit(payload),
                    _ => edit_payload(item, callee, edit),
                }
            }
        }
        V::Array(items) => items
            .iter_mut()
            .for_each(|item| edit_payload(item, callee, edit)),
        _ => {}
    }
}

/// A constant bytes expression of `bytes`.
fn bytes_const(bytes: &[u8]) -> V {
    let text = |s: &str| V::Text(s.into());
    V::Map(vec![
        (text("kind"), text("const")),
        (
            text("value"),
            V::Map(vec![
                (text("kind"), text("bytes")),
                (text("value"), V::Bytes(bytes.to_vec())),
            ]),
        ),
    ])
}

/// Sets `name`'s field expression, adding the field when it is absent.
fn set(payload: &mut Payload, name: &str, value: V) {
    let key = V::Text(name.into());
    match payload.iter_mut().find(|(k, _)| k == &key) {
        Some((_, item)) => *item = value,
        None => payload.push((key, value)),
    }
    payload.sort_by(|(a, _), (b, _)| {
        let (V::Text(a), V::Text(b)) = (a, b) else {
            panic!("text keys")
        };
        a.len().cmp(&b.len()).then_with(|| a.cmp(b))
    });
}

/// `link_arm_payload` with `edit` applied to the payload that `callee`'s arm
/// builds and its Core budget widened, repinned.
fn edited(
    callee: &str,
    edit: impl Fn(&mut Payload),
) -> echo_edict_provider_lowerer::LoweringRequestV1 {
    with_edited_ir(link_arm_payload(), |value| {
        edit_payload(value, callee, &edit);
        widen_budget(value, 1 << 16);
    })
}

/// The payloads that do not match their obstruction's `payloadSchema`
/// (flyingrobots/echo#1327): `SourceMissing` declares
/// `Record<check:Bytes<max=24>>` and `EdgeBoundExceeded` declares
/// `Record<anchor:Bytes<exact=32>,node:Bytes<exact=32>>`.
fn mismatched() -> Vec<(&'static str, echo_edict_provider_lowerer::LoweringRequestV1)> {
    vec![
        (
            "a renamed field",
            edited("fx.SourceMissing", |payload| {
                let value = payload.remove(0).1;
                set(payload, "wrong", value);
            }),
        ),
        (
            "a field of the wrong type",
            edited("fx.SourceMissing", |payload| {
                set(payload, "check", bytes_const(&[7; 30]));
            }),
        ),
        (
            "a missing field",
            edited("fx.EdgeBoundExceeded", |payload| {
                payload.retain(|(key, _)| key != &V::Text("node".into()));
            }),
        ),
        (
            "an extra field",
            edited("fx.SourceMissing", |payload| {
                set(payload, "extra", bytes_const(b"x"));
            }),
        ),
    ]
}

/// Control for the edit and repinning: a payload changed the same way that
/// still matches its schema lowers, at the same bound.
#[test]
fn a_payload_edited_within_its_schema_still_lowers() {
    let request = edited("fx.SourceMissing", |payload| {
        set(payload, "check", bytes_const(b"absent!!"));
    });
    let success = lower(request)
        .unwrap_or_else(|refusal| panic!("the control is refused: {:?}", refusal.diagnostics));
    let package = decode(&success.outputs[0].artifact.bytes).expect("package");
    let program = decode(&embedded(&package, "program")).expect("program envelope");
    let bound = field(field(&program, "effect_profile"), "bound");
    assert_eq!(field(bound, "units"), &V::Integer(compiler_bound()));
}

/// The lowerer refuses an arm payload that does not match its obstruction's
/// `payloadSchema` (flyingrobots/echo#1327), and refuses it as a typing
/// refusal, not for its bound: each edit is judged before its price. Before
/// the fix the renamed and mistyped fields were admitted, and the missing
/// field, which moves the price, was refused only at the effect bound (CI run
/// 47392775356); with the Core budget widened the extra field was admitted.
#[test]
fn a_payload_outside_its_schema_is_refused() {
    let verdicts: Vec<_> = mismatched()
        .into_iter()
        .map(|(name, request)| {
            // The refusal's stage: the part of its most specific code from
            // `effect-program.` on.
            let stage = match lower(request) {
                Ok(_) => "admitted".to_owned(),
                Err(refusal) => refusal
                    .diagnostics
                    .iter()
                    .filter_map(|diagnostic| {
                        diagnostic
                            .code
                            .find("effect-program.")
                            .map(|at| diagnostic.code[at..].to_owned())
                    })
                    .next_back()
                    .unwrap_or_else(|| format!("{:?}", refusal.diagnostics)),
            };
            (name, stage)
        })
        .collect();
    let expected: Vec<_> = verdicts
        .iter()
        .map(|(name, _)| (*name, "effect-program.typing-certificate".to_owned()))
        .collect();
    assert_eq!(verdicts, expected);
}

/// A bare arm builds the empty record and stays admitted against any
/// schema, as the compiler admits it (Amblicit `check_schema_payload`;
/// refusing it is flyingrobots/amblicit#450): `scanBound` maps to
/// `ScanBoundExceeded`, whose schema is a String, with no payload.
#[test]
fn a_bare_arm_is_admitted_against_any_schema() {
    let request = link_arm_payload();
    let core = decode(&request.core.artifact.bytes).expect("core");
    let V::Array(nodes) = field(
        field(field(field(&core, "intents"), "link"), "body"),
        "nodes",
    ) else {
        panic!("nodes")
    };
    let V::Map(arm) = field(field(&nodes[0], "obstructionMap"), "scanBound") else {
        panic!("arm")
    };
    assert!(arm.iter().all(|(key, _)| key != &V::Text("payload".into())));
    assert!(lower(request).is_ok());
}
