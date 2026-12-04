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
use replace_range_request::link_arm_payload;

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
