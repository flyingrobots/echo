// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! Deterministic primary artifact generation for the Echo Edict provider.

use echo_wesley_gen::provider_artifacts::{
    generate_provider_primary_artifacts_v1, ProviderPrimaryArtifactsV1,
};
use echo_wesley_gen::provider_canonical::{encode_canonical_cbor_v1, CanonicalValueV1};
use echo_wesley_gen::provider_contract_pack::{
    admit_provider_contract_pack_v1, AdmittedProviderContractPackV1,
};
use echo_wesley_gen::provider_generation::{
    build_provider_generation_input_v1, ProviderGenerationInputV1,
};

const SOURCE: &[u8] = include_bytes!("../assets/v1/edict-provider/echo-provider-semantics-v1.json");
const SETTINGS: &[u8] = include_bytes!("../assets/v1/edict-provider/generation-settings-v1.json");
const CONTRACT_CDDL: &[u8] =
    include_bytes!("../assets/v1/edict-provider/contracts/v1/edict-provider-contracts.cddl");
const CONTRACT_MANIFEST: &[u8] =
    include_bytes!("../assets/v1/edict-provider/contracts/v1/manifest.json");

fn admitted_pack() -> AdmittedProviderContractPackV1 {
    admit_provider_contract_pack_v1(CONTRACT_CDDL, CONTRACT_MANIFEST)
        .expect("checked Edict provider contract pack is admitted")
}

fn build_input(source: &[u8], pack: &AdmittedProviderContractPackV1) -> ProviderGenerationInputV1 {
    build_provider_generation_input_v1(source, pack, SETTINGS)
        .expect("checked provider generation input builds")
}

fn generate(
    source: &[u8],
    pack: &AdmittedProviderContractPackV1,
) -> (ProviderGenerationInputV1, ProviderPrimaryArtifactsV1) {
    let input = build_input(source, pack);
    let artifacts = generate_provider_primary_artifacts_v1(&input, pack)
        .expect("checked primary provider artifacts generate");
    (input, artifacts)
}

fn configuration(max_reads: i128, max_bytes: i128) -> CanonicalValueV1 {
    CanonicalValueV1::Map(vec![
        (
            CanonicalValueV1::Text("apiVersion".to_owned()),
            CanonicalValueV1::Text("echo.operation-lowering-configuration/v1".to_owned()),
        ),
        (
            CanonicalValueV1::Text("programKind".to_owned()),
            CanonicalValueV1::Text("compiler-produced-bounded-read/v1".to_owned()),
        ),
        (
            CanonicalValueV1::Text("maxReads".to_owned()),
            CanonicalValueV1::Integer(max_reads),
        ),
        (
            CanonicalValueV1::Text("maxReadBytes".to_owned()),
            CanonicalValueV1::Integer(max_bytes),
        ),
    ])
}

#[test]
fn read_configuration_requires_explicit_bounded_limits() {
    let pack = admitted_pack();
    let (_, generated) = generate(SOURCE, &pack);
    for (reads, bytes) in [(1, 1), (64, 1_048_576), (65_536, 67_108_864)] {
        let encoded =
            encode_canonical_cbor_v1(&configuration(reads, bytes)).expect("canonical limits");
        generated
            .schema()
            .validate_root_bytes("echo-operation-lowering-configuration", &encoded)
            .expect("supported read bounds");
    }
    for (reads, bytes) in [(0, 1), (1, 0), (65_537, 1), (1, 67_108_865), (-1, 1)] {
        let encoded = encode_canonical_cbor_v1(&configuration(reads, bytes))
            .expect("canonical invalid limits");
        generated
            .schema()
            .validate_root_bytes("echo-operation-lowering-configuration", &encoded)
            .expect_err("unsupported read bounds");
    }
    let CanonicalValueV1::Map(fields) = configuration(64, 1_048_576) else {
        panic!("map");
    };
    for missing in ["maxReads", "maxReadBytes"] {
        let incomplete = CanonicalValueV1::Map(
            fields
                .iter()
                .filter(|(key, _)| *key != CanonicalValueV1::Text(missing.to_owned()))
                .cloned()
                .collect(),
        );
        let encoded =
            encode_canonical_cbor_v1(&incomplete).expect("canonical incomplete configuration");
        generated
            .schema()
            .validate_root_bytes("echo-operation-lowering-configuration", &encoded)
            .expect_err("read bounds cannot be implicit");
    }
    let mut specialized = fields;
    specialized.push((
        CanonicalValueV1::Text("operation".to_owned()),
        CanonicalValueV1::Text("consumer.operation@1".to_owned()),
    ));
    let encoded = encode_canonical_cbor_v1(&CanonicalValueV1::Map(specialized))
        .expect("canonical extra field");
    generated
        .schema()
        .validate_root_bytes("echo-operation-lowering-configuration", &encoded)
        .expect_err("application vocabulary is not provider configuration");
}

/// A structurally valid bounded-read package; `program` is opaque to the
/// schema's read arm.
fn read_package_fields() -> Vec<(CanonicalValueV1, CanonicalValueV1)> {
    let hash = || CanonicalValueV1::Bytes(vec![0x42; 32]);
    vec![
        (
            CanonicalValueV1::Text("authority_profile_identity".to_owned()),
            hash(),
        ),
        (
            CanonicalValueV1::Text("budget_ceiling".to_owned()),
            CanonicalValueV1::Map(vec![
                (
                    CanonicalValueV1::Text("max_allocated_bytes".to_owned()),
                    CanonicalValueV1::Integer(1024),
                ),
                (
                    CanonicalValueV1::Text("max_output_bytes".to_owned()),
                    CanonicalValueV1::Integer(1024),
                ),
                (
                    CanonicalValueV1::Text("max_steps".to_owned()),
                    CanonicalValueV1::Integer(64),
                ),
            ]),
        ),
        (
            CanonicalValueV1::Text("footprint_contract_identity".to_owned()),
            hash(),
        ),
        (
            CanonicalValueV1::Text("interpreter_profile_identity".to_owned()),
            hash(),
        ),
        (
            CanonicalValueV1::Text("operation_coordinate".to_owned()),
            CanonicalValueV1::Text("consumer.operation@1.run".to_owned()),
        ),
        (
            CanonicalValueV1::Text("package_kind".to_owned()),
            CanonicalValueV1::Text("compiler-produced-bounded-read/v1".to_owned()),
        ),
        (
            CanonicalValueV1::Text("program".to_owned()),
            CanonicalValueV1::Bytes(vec![0xa0]),
        ),
        (
            CanonicalValueV1::Text("schema".to_owned()),
            CanonicalValueV1::Text("echo.operation-package/v1".to_owned()),
        ),
        (
            CanonicalValueV1::Text("semantic_closure".to_owned()),
            CanonicalValueV1::Map(vec![
                (
                    CanonicalValueV1::Text("application_schema_coordinate".to_owned()),
                    CanonicalValueV1::Text("consumer.schema@1".to_owned()),
                ),
                (
                    CanonicalValueV1::Text("application_schema_identity".to_owned()),
                    hash(),
                ),
                (
                    CanonicalValueV1::Text("canonical_meaning_identity".to_owned()),
                    hash(),
                ),
                (CanonicalValueV1::Text("core_identity".to_owned()), hash()),
                (
                    CanonicalValueV1::Text("edict_source_identity".to_owned()),
                    hash(),
                ),
                (
                    CanonicalValueV1::Text("lawpack_coordinate".to_owned()),
                    CanonicalValueV1::Text("consumer.law@1".to_owned()),
                ),
                (
                    CanonicalValueV1::Text("lawpack_identity".to_owned()),
                    hash(),
                ),
                (
                    CanonicalValueV1::Text("target_ir_identity".to_owned()),
                    hash(),
                ),
            ]),
        ),
        (
            CanonicalValueV1::Text("target_profile_identity".to_owned()),
            hash(),
        ),
    ]
}

#[test]
fn compiler_produced_read_package_is_a_distinct_generic_package_variant() {
    let pack = admitted_pack();
    let (_, generated) = generate(SOURCE, &pack);
    let package_bytes = encode_canonical_cbor_v1(&CanonicalValueV1::Map(read_package_fields()))
        .expect("compiler-produced read package is canonical CBOR");

    generated
        .schema()
        .validate_root_bytes("echo-operation-package", &package_bytes)
        .expect("the generic bounded-read executable package variant is admitted");
}

/// The bound value of C008 Table 55 for the retained program: `ambyte-tariff/2`
/// and `U` = 1,048,584 (C008 Table 54).
fn semantic_bound(tariff: &str, units: CanonicalValueV1) -> CanonicalValueV1 {
    CanonicalValueV1::Map(vec![
        (CanonicalValueV1::Text("units".to_owned()), units),
        (
            CanonicalValueV1::Text("tariff".to_owned()),
            CanonicalValueV1::Text(tariff.to_owned()),
        ),
    ])
}

fn package_with_bound(bound: CanonicalValueV1) -> Vec<u8> {
    let mut fields = read_package_fields();
    fields.push((CanonicalValueV1::Text("semantic_bound".to_owned()), bound));
    encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields)).expect("canonical package")
}

/// C008 "In the package", as amended by A1: the read arm gains an optional
/// `semantic_bound`; whether it is required depends on the configuration
/// inside `program`, which the arm does not decode.
#[test]
fn read_package_arm_admits_an_optional_semantic_bound() {
    let pack = admitted_pack();
    let (_, generated) = generate(SOURCE, &pack);
    let schema = generated.schema();
    let accepted = package_with_bound(semantic_bound(
        "ambyte-tariff/2",
        CanonicalValueV1::Integer(1_048_584),
    ));
    schema
        .validate_root_bytes("echo-operation-package", &accepted)
        .expect("a read package with the Table 55 bound passes the structural arm");
    // C008 Table 55: the 50-byte entry for the retained program.
    let entry = "6e73656d616e7469635f626f756e64\
                 a265756e6974731a00100008667461726966666f616d627974652d7461726966662f32";
    assert!(hex::encode(&accepted).contains(entry));
    // C015 Table 56e, published-schema column: the arm is structural. A
    // well-formed bound with an unsupported tariff (rows 7, 8) or wrong
    // `units` (rows 9, 10) passes; so does a package without it (rows 2, 12,
    // 14; `compiler_produced_read_package_is_a_distinct_generic_package_variant`).
    for (name, bound) in [
        (
            "unsupported tariff",
            semantic_bound("ambyte-tariff/1", CanonicalValueV1::Integer(1_048_584)),
        ),
        (
            "units off by one",
            semantic_bound("ambyte-tariff/2", CanonicalValueV1::Integer(1_048_585)),
        ),
    ] {
        schema
            .validate_root_bytes("echo-operation-package", &package_with_bound(bound))
            .expect(name);
    }
    for (name, malformed) in [
        (
            "empty tariff",
            semantic_bound("", CanonicalValueV1::Integer(8)),
        ),
        (
            "negative units",
            semantic_bound("ambyte-tariff/2", CanonicalValueV1::Integer(-1)),
        ),
        (
            "units as text",
            semantic_bound("ambyte-tariff/2", CanonicalValueV1::Text("8".to_owned())),
        ),
        (
            "extra key",
            CanonicalValueV1::Map(vec![
                (
                    CanonicalValueV1::Text("units".to_owned()),
                    CanonicalValueV1::Integer(8),
                ),
                (
                    CanonicalValueV1::Text("extra".to_owned()),
                    CanonicalValueV1::Integer(0),
                ),
                (
                    CanonicalValueV1::Text("tariff".to_owned()),
                    CanonicalValueV1::Text("ambyte-tariff/2".to_owned()),
                ),
            ]),
        ),
    ] {
        schema
            .validate_root_bytes("echo-operation-package", &package_with_bound(malformed))
            .expect_err(name);
    }
}

/// The compiler candidate's target IR golden for the retained read
/// (`fixtures/semantic-bound/README.md` names the commit). Its intent carries
/// the 49-byte `semanticBound` entry of C008 ("In the target IR").
const BOUNDED_READ_TARGET_IR_HEX: &str =
    include_str!("fixtures/semantic-bound/echo-bounded-read.target-ir.hex");

/// C008 "In the target IR": `? semanticBound: semantic-bound` in
/// `target-ir-intent-common`, from the compiler's regenerated contract pack.
#[test]
fn target_ir_intent_admits_an_optional_semantic_bound() {
    let pack = admitted_pack();
    let with = hex::decode(BOUNDED_READ_TARGET_IR_HEX.trim()).expect("hex");
    let entry = hex::decode(
        "6d73656d616e746963426f756e64\
         a265756e6974731a00100008667461726966666f616d627974652d7461726966662f32",
    )
    .expect("entry hex");
    let at = with
        .windows(entry.len())
        .position(|window| window == entry.as_slice())
        .expect("the golden carries the C008 entry");
    pack.validate_contract_bytes("target-ir-artifact", &with)
        .expect("an intent with semanticBound passes");
    // The same intent without the entry: one pair fewer in the intent map,
    // whose header `a9` is the only other byte that changes.
    let mut without = with[..at].to_vec();
    without.extend_from_slice(&with[at + entry.len()..]);
    let header = without
        .iter()
        .rposition(|byte| *byte == 0xa9)
        .filter(|position| *position < at)
        .expect("intent map header");
    without[header] = 0xa8;
    pack.validate_contract_bytes("target-ir-artifact", &without)
        .expect("an intent without semanticBound passes the schema");
    // C015 rule 4, schema paragraph: the root refuses a present, malformed
    // `semanticBound`. The key is the first 14 bytes of the entry; each value
    // below breaks the `semantic-bound` rule of the pack in one way.
    let key = &entry[..14];
    for (name, value) in [
        ("null", "f6"),
        (
            "units as text",
            "a265756e6974736138667461726966666f616d627974652d7461726966662f32",
        ),
        ("empty tariff", "a265756e697473086674617269666660"),
        (
            "missing units",
            "a1667461726966666f616d627974652d7461726966662f32",
        ),
    ] {
        let mut malformed = with[..at].to_vec();
        malformed.extend_from_slice(key);
        malformed.extend_from_slice(&hex::decode(value).expect("value hex"));
        malformed.extend_from_slice(&with[at + entry.len()..]);
        pack.validate_contract_bytes("target-ir-artifact", &malformed)
            .expect_err(name);
    }
}

fn graph_reads(scans: i128, nodes: i128, depth: i128, selector: Option<&str>) -> CanonicalValueV1 {
    let mut fields = vec![
        (
            CanonicalValueV1::Text("maxEdgeScans".to_owned()),
            CanonicalValueV1::Integer(scans),
        ),
        (
            CanonicalValueV1::Text("maxClosureNodes".to_owned()),
            CanonicalValueV1::Integer(nodes),
        ),
        (
            CanonicalValueV1::Text("maxClosureDepth".to_owned()),
            CanonicalValueV1::Integer(depth),
        ),
    ];
    if let Some(selector) = selector {
        fields.push((
            CanonicalValueV1::Text("closureSelector".to_owned()),
            CanonicalValueV1::Text(selector.to_owned()),
        ));
    }
    CanonicalValueV1::Map(fields)
}

fn graph_configuration(graph: CanonicalValueV1) -> Vec<u8> {
    let CanonicalValueV1::Map(mut fields) = configuration(64, 1_048_576) else {
        panic!("map");
    };
    fields.push((CanonicalValueV1::Text("graphReads".to_owned()), graph));
    encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields)).expect("canonical graph configuration")
}

#[test]
fn read_configuration_admits_an_optional_bounded_graph_read_declaration() {
    let pack = admitted_pack();
    let (_, generated) = generate(SOURCE, &pack);
    for graph in [
        graph_reads(1, 0, 0, None),
        graph_reads(64, 16, 8, Some("select")),
        graph_reads(65_536, 4096, 256, Some("select")),
        graph_reads(1, 0, 0, Some(&"s".repeat(1024))),
    ] {
        generated
            .schema()
            .validate_root_bytes(
                "echo-operation-lowering-configuration",
                &graph_configuration(graph),
            )
            .expect("declared graph reads within their ceilings");
    }
}

#[test]
fn graph_read_declaration_refuses_values_one_above_each_ceiling_and_unknown_fields() {
    let pack = admitted_pack();
    let (_, generated) = generate(SOURCE, &pack);
    let mut unknown = graph_reads(1, 1, 1, None);
    if let CanonicalValueV1::Map(fields) = &mut unknown {
        fields.push((
            CanonicalValueV1::Text("structure".to_owned()),
            CanonicalValueV1::Text("consumer.tree@1".to_owned()),
        ));
    }
    let CanonicalValueV1::Map(complete) = graph_reads(1, 1, 1, None) else {
        panic!("map");
    };
    let incomplete = CanonicalValueV1::Map(complete.into_iter().skip(1).collect());
    for graph in [
        graph_reads(0, 0, 0, None),
        graph_reads(65_537, 0, 0, None),
        graph_reads(1, 4097, 0, None),
        graph_reads(1, 0, 257, None),
        graph_reads(1, -1, 0, None),
        graph_reads(1, 1, 1, Some("")),
        graph_reads(1, 1, 1, Some(&"s".repeat(1025))),
        unknown,
        incomplete,
    ] {
        generated
            .schema()
            .validate_root_bytes(
                "echo-operation-lowering-configuration",
                &graph_configuration(graph),
            )
            .expect_err("graph read declaration outside its closed bounded shape");
    }
}
