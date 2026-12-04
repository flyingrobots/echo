// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The revised ReplaceRange lowers under the raised helper work budget
//! (flyingrobots/echo#1231), and the effect-bound one carries its effect
//! profile into the package (flyingrobots/echo#1277).
//!
//! `fixtures/replace-range-revised` is the lowering request the public
//! compiler sent for jedit `67a85dc4` at Amblicit `b9e79c9c` with
//! flyingrobots/amblicit#416, retained by the native replay of
//! flyingrobots/echo#1124. Under the old budget of 65,536 the lowerer refused it
//! at `effect-program.helpers.function`; the whole package needs 645,516.

mod replace_range_request;

use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as V};
use echo_edict_provider_lowerer::{effect_publication::effect_bound_units, lower};
use replace_range_request::{
    effect_bound_replace_range, effect_bound_replace_range_as_sent, revised_replace_range,
    with_configured_allocation, ALLOCATION_CEILING,
};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/replace-range-revised/", $name, ".cbor")).to_vec()
    };
}

#[test]
fn the_revised_replace_range_lowers() {
    match lower(revised_replace_range()) {
        Ok(success) => assert_eq!(success.outputs.len(), 1),
        Err(refusal) => {
            let codes: Vec<&str> = refusal
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.as_str())
                .collect();
            panic!("the revised ReplaceRange is refused: {codes:?}");
        }
    }
}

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

/// The lowered package bytes and its program envelope.
fn lowered() -> (Vec<u8>, V) {
    let success = lower(revised_replace_range()).expect("lowered");
    let package = success.outputs[0].artifact.bytes.clone();
    let program = decode(&embedded(&decode(&package).expect("package"), "program"))
        .expect("program envelope");
    (package, program)
}

/// C020: the package carries a typing certificate beside `compiled_program`
/// that decodes against `echo.typing-certificate/v1`, and lowering is
/// deterministic.
#[test]
fn the_revised_replace_range_carries_a_typing_certificate() {
    let (package, program) = lowered();
    let certificate = decode(&embedded(&program, "typing_certificate")).expect("canonical");
    let V::Map(fields) = &certificate else {
        panic!("map")
    };
    let keys: Vec<&V> = fields.iter().map(|(key, _)| key).collect();
    for key in ["schema", "types", "names", "helpers", "bodies"] {
        assert!(keys.contains(&&V::Text(key.into())), "{key}");
    }
    assert_eq!(
        field(&certificate, "schema"),
        &V::Text("echo.typing-certificate/v1".into())
    );
    let V::Array(bodies) = field(&certificate, "bodies") else {
        panic!("bodies")
    };
    let V::Array(last) = bodies.last().expect("a body") else {
        panic!("body")
    };
    assert_eq!(last[0], V::Text("intent:replaceRange".into()));
    assert_eq!(lowered().0, package, "lowering twice gives identical bytes");
}

/// C020 T6: the certificate grows with the Core artifact, not with type
/// references times expanded type size. The bound is the Core's own size;
/// measured at this commit, the certificate is 100,471 bytes against a Core
/// artifact of 598,007.
#[test]
fn the_typing_certificate_is_linear_in_the_core_artifact() {
    let (_, program) = lowered();
    let certificate = embedded(&program, "typing_certificate");
    let core = fixture!("core");
    assert!(certificate.len() <= core.len());
}

/// The certificate's records, gathered over every body: each node's
/// `[type, proofs, ceiling]` and each body's carried `let` ceilings
/// (`[node, cap]`, without their witness).
struct Records {
    proofs: Vec<(i128, i128)>,
    nodes: Vec<Vec<V>>,
    ceilings: Vec<(i128, i128)>,
}

fn records(certificate: &V) -> Records {
    let pair = |value: &V| {
        let V::Array(pair) = value else {
            panic!("pair")
        };
        let (V::Integer(a), V::Integer(b)) = (&pair[0], &pair[1]) else {
            panic!("integers")
        };
        assert_eq!(pair.len(), 2, "a pair has two entries");
        (*a, *b)
    };
    let mut records = Records {
        proofs: Vec::new(),
        nodes: Vec::new(),
        ceilings: Vec::new(),
    };
    let V::Array(bodies) = field(certificate, "bodies") else {
        panic!("bodies")
    };
    for body in bodies {
        let V::Array(body) = body else { panic!("body") };
        assert_eq!(body.len(), 4, "[label, nodes, rounds, ceilings]");
        let V::Array(nodes) = &body[1] else {
            panic!("nodes")
        };
        for node in nodes {
            let V::Array(node) = node else { panic!("node") };
            assert_eq!(node.len(), 3, "[type, proofs, ceiling]");
            let V::Array(proofs) = &node[1] else {
                panic!("proofs")
            };
            records.proofs.extend(proofs.iter().map(pair));
            records.nodes.push(node.clone());
        }
        let V::Array(ceilings) = &body[3] else {
            panic!("ceilings")
        };
        records.ceilings.extend(ceilings.iter().map(|ceiling| {
            let V::Array(ceiling) = ceiling else {
                panic!("ceiling")
            };
            assert_eq!(ceiling.len(), 3, "[node, cap, witness]");
            pair(&V::Array(ceiling[..2].to_vec()))
        }));
    }
    records
}

/// Layout v1 closes the three proof gaps of the linear check (#1241): a
/// byte lookup, list or option operation names the signed path fact that
/// proves it (source 3) and each unsigned operand of `+`, `min` or `max`
/// carries its proven ceiling. The `let` ceilings are pinned in
/// `echo-edict-pure`'s `byte_count_tests`.
#[test]
fn the_certificate_records_path_facts_operand_ceilings_and_let_ceilings() {
    let (_, program) = lowered();
    let certificate = decode(&embedded(&program, "typing_certificate")).expect("canonical");
    let records = records(&certificate);
    assert!(
        records
            .proofs
            .iter()
            .all(|(source, _)| (0..=3).contains(source)),
        "sources are 0 to 3"
    );
    assert!(
        records.proofs.iter().any(|(source, _)| *source == 3),
        "a path fact discharges an obligation"
    );
    assert!(
        records
            .nodes
            .iter()
            .any(|node| matches!(&node[2], V::Array(ceiling) if ceiling.len() == 2)),
        "an addition operand carries its ceiling as [cap, witness]"
    );
    assert!(
        matches!(field(&certificate, "calls"), V::Array(_)),
        "the certificate carries the call-site table"
    );
    // Each carried `let` ceiling names a node of its body's range.
    let nodes = i128::try_from(records.nodes.len()).expect("count");
    assert!(records.ceilings.iter().all(|(node, _)| *node < nodes));
}

/// Where warp-core retains the lowered package, for admission through
/// `EffectPackageHost` (#1241).
fn retained_package_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../warp-core/tests/fixtures/replace-range-revised/executable-operation-package.hex")
}

/// warp-core's retained copy is exactly what the lowerer emits now.
#[test]
fn warp_cores_retained_package_is_the_lowered_one() {
    let retained = std::fs::read_to_string(retained_package_path()).expect("retained package");
    assert_eq!(
        retained.trim(),
        hex::encode(lowered().0),
        "regenerate with `retain_the_revised_replace_range_package -- --ignored`"
    );
}

/// Rewrites warp-core's retained copy. Run explicitly after a lowering
/// change: `cargo test ... retain_the_revised_replace_range_package -- --ignored`.
#[test]
#[ignore = "explicit fixture regeneration only"]
fn retain_the_revised_replace_range_package() {
    let path = retained_package_path();
    std::fs::create_dir_all(path.parent().expect("directory")).expect("fixture directory");
    std::fs::write(path, format!("{}\n", hex::encode(lowered().0))).expect("written");
}

/// flyingrobots/echo#1277: the ReplaceRange request the public compiler sent
/// at Amblicit `11dcb097` for jedit `cb32456` with the six key templates of
/// the flyingrobots/amblicit#439 ruling. Its Target IR intent carries
/// `effectBound` (`U` = 50,516,401,070 `ambyte-tariff/3` units) and
/// `effectKeys`; the package carries them as `effect_profile` and
/// `key_declaration` (ruling C022 rules 3 and 6).
#[test]
fn the_effect_bound_replace_range_package_carries_its_effect_profile() {
    let request = effect_bound_replace_range();
    let target = decode(&request.semantic_inputs[5].artifact.artifact.bytes).expect("target IR");
    let lowered = field(field(&target, "intents"), "replaceRange");
    let V::Bytes(effect_keys) = field(lowered, "effectKeys").clone() else {
        panic!("effectKeys is bytes");
    };
    let success = lower(request).unwrap_or_else(|refusal| {
        let codes: Vec<&str> = refusal
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect();
        panic!("the effect-bound ReplaceRange is refused: {codes:?}");
    });
    let [output] = success.outputs.as_slice() else {
        panic!("one package");
    };
    let package = decode(&output.artifact.bytes).expect("canonical package");
    let V::Bytes(program) = field(&package, "program") else {
        panic!("program is bytes");
    };
    let program = decode(program).expect("canonical program");
    let profile = field(&program, "effect_profile");
    assert_eq!(
        field(profile, "tariff"),
        &V::Text("ambyte-tariff/3".to_owned())
    );
    let bound = field(profile, "bound");
    assert_eq!(field(bound, "form"), &V::Text("constant".to_owned()));
    assert_eq!(field(bound, "units"), &V::Integer(50_516_401_070));
    assert_eq!(field(&program, "key_declaration"), &V::Bytes(effect_keys));
}

/// flyingrobots/echo#1296: Echo's shared calculation prices the
/// effect-bound ReplaceRange exactly as the compiler did (Amblicit
/// `11dcb097`): `U` = 50,516,401,070 `ambyte-tariff/3` units.
#[test]
fn echo_prices_the_effect_bound_replace_range_as_the_compiler_does() {
    let success = lower(effect_bound_replace_range()).expect("lowered");
    let package = decode(&success.outputs[0].artifact.bytes).expect("package");
    let program = decode(&embedded(&package, "program")).expect("program envelope");
    let compiled = embedded(&program, "compiled_program");
    let V::Map(fields) = &program else {
        panic!("map")
    };
    let graph_reads = fields
        .iter()
        .find(|(key, _)| key == &V::Text("graph_reads".into()))
        .map(|(_, value)| value);
    assert_eq!(
        effect_bound_units(&compiled, graph_reads),
        Ok(50_516_401_070)
    );
}

/// flyingrobots/echo#1313: a target configuration whose `maxAllocatedBytes`
/// is below the program's static allocation bound is refused at lowering,
/// naming both values. The effect-bound ReplaceRange request was sent with
/// 16 MiB (the echo#1275 case) and its verified bound is 139,937,630 bytes;
/// one byte below the bound refuses, and the bound and the 256 MiB ceiling
/// lower.
#[test]
fn a_configured_allocation_below_the_static_bound_is_refused() {
    const BOUND: u64 = 139_937_630;
    let message = |request| {
        let refusal = lower(request).expect_err("below the static allocation bound");
        refusal
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(message(effect_bound_replace_range_as_sent()).contains(&format!(
        "configured maxAllocatedBytes 16777216 is below the program's static allocation bound {BOUND}"
    )));
    assert!(message(with_configured_allocation(
        effect_bound_replace_range_as_sent(),
        BOUND - 1
    ))
    .contains(&format!("maxAllocatedBytes {} is below", BOUND - 1)));
    for allocation in [BOUND, ALLOCATION_CEILING] {
        let success = lower(with_configured_allocation(
            effect_bound_replace_range_as_sent(),
            allocation,
        ))
        .unwrap_or_else(|refusal| panic!("{allocation} lowers: {refusal:?}"));
        assert_eq!(success.outputs.len(), 1);
    }
}
