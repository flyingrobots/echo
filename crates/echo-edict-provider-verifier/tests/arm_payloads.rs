// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The verifier admits, independently of the lowerer, the package the lowerer
//! builds for `link` whose read arms build obstruction payloads
//! (flyingrobots/echo#1312), and refuses one whose payload does not match
//! its obstruction's `payloadSchema` (flyingrobots/echo#1327).
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1,
    encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_provider_verifier::effect_package::{verify_effect_package, EffectPackageRefusal};

const PACKAGE: &str = include_str!(
    "../../warp-core/tests/fixtures/edict-effect-v2-admission/link-arm-payload-executable-operation-package.hex"
);

fn package() -> Vec<u8> {
    hex::decode(PACKAGE.trim()).expect("hex")
}

#[test]
fn the_verifier_admits_an_arm_payload_package() {
    assert_eq!(verify_effect_package(&package()), Ok(()));
}

fn field_mut<'a>(value: &'a mut V, key: &str) -> &'a mut V {
    let V::Map(fields) = value else { panic!("map") };
    &mut fields
        .iter_mut()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn bytes_of(value: &V) -> Vec<u8> {
    let V::Bytes(bytes) = value else {
        panic!("bytes")
    };
    bytes.clone()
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

/// Applies `edit` to the payload of every arm whose obstruction value calls
/// `callee`.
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

/// The retained package with `edit` applied to `callee`'s arm payload in
/// Core and Target IR alike and their Core budget widened, every Core and
/// Target IR pin recomputed and its
/// typing certificate recorded again, as the lowerer would.
fn edited(callee: &str, edit: impl Fn(&mut Payload)) -> Vec<u8> {
    let mut package = decode(&package()).expect("package");
    let mut program = decode(&bytes_of(field_mut(&mut package, "program"))).expect("program");
    let mut bundle =
        decode(&bytes_of(field_mut(&mut program, "compiled_program"))).expect("compiler bundle");
    let mut module = decode(&bytes_of(field_mut(&mut bundle, "core_artifact"))).expect("Core");
    let mut target =
        decode(&bytes_of(field_mut(&mut bundle, "target_ir_artifact"))).expect("Target IR");
    edit_payload(&mut module, callee, &edit);
    edit_payload(&mut target, callee, &edit);
    widen_budget(&mut module, 1 << 16);
    widen_budget(&mut target, 1 << 16);
    let core_identity =
        digest_canonical_value_bytes_v1("edict.core.module/v1", &module).expect("Core identity");
    *field_mut(
        field_mut(field_mut(&mut target, "semanticClosure"), "sourceCore"),
        "digest",
    ) = V::Array(vec![
        V::Text("sha256".into()),
        V::Bytes(core_identity.to_vec()),
    ]);
    let target_identity = digest_canonical_value_bytes_v1("edict.target-ir.artifact/v1", &target)
        .expect("Target IR identity");
    *field_mut(&mut bundle, "core_artifact") = V::Bytes(encode(&module).expect("Core"));
    *field_mut(&mut bundle, "target_ir_artifact") = V::Bytes(encode(&target).expect("Target IR"));
    let compiled = encode(&bundle).expect("compiler bundle");
    recertify(&mut program, &compiled);
    *field_mut(&mut program, "compiled_program") = V::Bytes(compiled);
    *field_mut(&mut program, "target_ir_identity") = V::Bytes(target_identity.to_vec());
    *field_mut(&mut package, "program") = V::Bytes(encode(&program).expect("program"));
    let closure = field_mut(&mut package, "semantic_closure");
    *field_mut(closure, "core_identity") = V::Bytes(core_identity.to_vec());
    *field_mut(closure, "canonical_meaning_identity") = V::Bytes(core_identity.to_vec());
    *field_mut(closure, "target_ir_identity") = V::Bytes(target_identity.to_vec());
    encode(&package).expect("package")
}

fn recertify(program: &mut V, compiled: &[u8]) {
    let V::Map(fields) = program else {
        panic!("program")
    };
    let graph_reads = fields
        .iter()
        .find(|(field, _)| field == &V::Text("graph_reads".into()))
        .map(|(_, reads)| reads.clone());
    // A program the lowerer refuses to certify keeps its old certificate,
    // so the verifier reaches its own typing judgment.
    if let Ok(certificate) =
        echo_edict_provider_lowerer::effect_publication::typing_certificate_with_graph_reads(
            compiled,
            graph_reads.as_ref(),
        )
    {
        let (_, value) = fields
            .iter_mut()
            .find(|(field, _)| field == &V::Text("typing_certificate".into()))
            .expect("typing certificate");
        *value = V::Bytes(certificate);
    }
}

/// What the verifier's typing judgment (`echo_edict_pure`'s
/// `instruction_relation::certify`, which the verifier runs to check the
/// carried certificate) says of `package`'s program, judged directly: a
/// refusal here is the judgment's own, not a stale certificate's.
fn judged(package: &[u8]) -> Result<(), echo_edict_pure::EvaluationError> {
    let package = decode(package).expect("package");
    let program = decode(&bytes_of(map_field(&package, "program"))).expect("program");
    let bundle = decode(&bytes_of(map_field(&program, "compiled_program"))).expect("bundle");
    let module = decode(&bytes_of(map_field(&bundle, "core_artifact"))).expect("Core");
    let target = decode(&bytes_of(map_field(&bundle, "target_ir_artifact"))).expect("Target IR");
    let exports =
        decode(&bytes_of(map_field(&bundle, "lawpack_exports_artifact"))).expect("exports");
    let lowered = map_field(map_field(&target, "intents"), "link");
    let signature =
        |input: &str| V::Map(vec![(V::Text("inputType".into()), V::Text(input.into()))]);
    let (query, write) = (
        signature("consumer.links@1.EdgeQuery"),
        signature("consumer.links@1.EdgeWrite"),
    );
    let signatures =
        std::collections::BTreeMap::from([("link.step.0", &query), ("link.step.1", &write)]);
    echo_edict_pure::instruction_relation::certify(
        &module,
        "link",
        lowered,
        &exports,
        &signatures,
        echo_edict_pure::model::CERTIFIED_WORK,
    )
    .map(drop)
}

fn map_field<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

/// Control for the edit and repinning: a payload changed the same way that
/// still matches its schema verifies.
#[test]
fn a_payload_edited_within_its_schema_still_verifies() {
    let package = edited("fx.SourceMissing", |payload| {
        set(payload, "check", bytes_const(b"absent!!"));
    });
    assert_eq!(verify_effect_package(&package), Ok(()));
    assert_eq!(judged(&package), Ok(()));
}

/// The verifier refuses an arm payload that does not match its
/// obstruction's `payloadSchema`: `SourceMissing` declares
/// `Record<check:Bytes<max=24>>` and `EdgeBoundExceeded` declares
/// `Record<anchor:Bytes<exact=32>,node:Bytes<exact=32>>`. Each package is
/// refused at the typing certificate, not for its budget or bound. The
/// carried certificate is stale whenever the lowerer refused to record a new
/// one, so the judgment the verifier runs is also asked directly, and must
/// refuse each program itself.
#[test]
fn a_payload_outside_its_schema_is_refused() {
    let cases = [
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
    ];
    let verdicts: Vec<_> = cases
        .iter()
        .map(|(name, package)| {
            let verdict = match verify_effect_package(package) {
                Ok(()) => "admitted".to_owned(),
                Err(EffectPackageRefusal::UnsupportedProgram(refusal)) => {
                    refusal.reason().code().to_owned()
                }
                Err(other) => format!("{other:?}"),
            };
            (*name, verdict)
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|(name, _)| (*name, "effect-program.typing-certificate".to_owned()))
        .collect();
    assert_eq!(verdicts, expected);
    let judged: Vec<_> = cases
        .iter()
        .filter(|(_, package)| judged(package).is_ok())
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(judged, Vec::<&str>::new(), "programs the judgment admitted");
}
