// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer keeps its own static allocation bound, and this test holds it
//! equal to the shared one (`echo_edict_pure::core_cost::allocation_bound`,
//! flyingrobots/echo#1331) on every retained-corpus program the lowerer
//! accepts and on Jim's effect-bound ReplaceRange, 139,937,630 bytes
//! (flyingrobots/echo#1332; ruling on flyingrobots/echo#1326). Sharing one
//! function would make the two agree by construction, which the #1325 ruling
//! rejected.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]
use super::{
    artifacts, bytes, correspondence, get, graph_reads, judge, nonempty, relation, signatures,
    GraphReads, Trail, Value,
};
use echo_edict_canonical::decode_canonical_cbor_v1 as decode;
use echo_edict_pure::core_cost::GraphReads as SharedGraphReads;
use std::collections::BTreeMap;

#[path = "../../tests/replace_range_request/mod.rs"]
#[allow(dead_code, unreachable_pub, reason = "shared request fixtures")]
mod replace_range_request;

/// Jim's effect-bound ReplaceRange, as Echo judges it (ruling on #1326).
const REPLACE_RANGE_BOUND: u64 = 139_937_630;

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    get(value, key).ok()
}

/// The lowerer's bound and the shared bound of a compiled program, or
/// `None` when the lowerer refuses it.
fn bounds(compiled: &[u8], graph: Option<GraphReads<'_>>) -> Option<(u64, u64)> {
    let (_, lowered) = judge(compiled, graph).ok()?;
    let shared = shared_bound(compiled, graph).expect("an accepted program has a shared bound");
    Some((lowered, shared))
}

/// The shared function, given the certificate's own inputs.
fn shared_bound(compiled: &[u8], graph: Option<GraphReads<'_>>) -> Result<u64, ()> {
    let bundle = decode(compiled).map_err(|_| ())?;
    let intent_name = nonempty(get(&bundle, "intent")?)?;
    let embedded = |key| decode(bytes(get(&bundle, key)?)?).map_err(|_| ());
    let module = embedded("core_artifact")?;
    let target = embedded("target_ir_artifact")?;
    let exports = embedded("lawpack_exports_artifact")?;
    let mut trail = Trail::new();
    let structured = artifacts(&module, &target, &exports, &mut trail)?;
    let intent = get(get(&module, "intents")?, intent_name)?;
    let lowered = get(get(&target, "intents")?, intent_name)?;
    let pairs = correspondence(intent, lowered, structured, &mut trail)?;
    let (sites, identity) = relation(
        &module,
        (intent_name, intent),
        &target,
        &pairs,
        &exports,
        get(&bundle, "lowering_artifacts")?,
        &mut trail,
    )?;
    let signatures = signatures(&pairs, &sites)?;
    let signatures = signatures
        .iter()
        .map(|(id, signature)| (*id, signature))
        .collect::<BTreeMap<_, _>>();
    echo_edict_pure::core_cost::allocation_bound(
        &module,
        &exports,
        intent_name,
        lowered,
        &signatures,
        graph.map(|graph| SharedGraphReads {
            max_edge_scans: graph.max_edge_scans,
            selector: graph.selector,
        }),
        identity,
    )
}

/// The compiled program of an operation package and its graph reads.
fn program_of(package: &[u8]) -> Option<(Vec<u8>, Option<Value>)> {
    let package = decode(package).ok()?;
    let program = decode(bytes(field(&package, "program")?).ok()?).ok()?;
    let compiled = bytes(field(&program, "compiled_program")?).ok()?.to_vec();
    Some((compiled, field(&program, "graph_reads").cloned()))
}

#[test]
fn the_lowerers_bound_equals_the_shared_bound_on_the_retained_corpus() {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/effect-programs"
    );
    let mut entries = std::fs::read_dir(directory)
        .expect("the retained corpus")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "hex"))
        .collect::<Vec<_>>();
    entries.sort();
    let mut compared = std::collections::BTreeSet::new();
    for path in &entries {
        let hex = std::fs::read_to_string(path).expect("fixture");
        let package = hex::decode(hex.trim()).expect("every retained entry is hex");
        let (compiled, declared) =
            program_of(&package).expect("every retained entry has a program");
        // A malformed declaration is refused before the program is judged.
        let Ok(graph) = declared.as_ref().map(graph_reads).transpose() else {
            continue;
        };
        if let Some((lowered, shared)) = bounds(&compiled, graph) {
            assert_eq!(lowered, shared, "{}", path.display());
            let name = path.file_stem().expect("name").to_string_lossy();
            compared.insert(name.into_owned());
        }
    }
    // Every entry the verifier accepts is compared; the lowerer's program
    // judgment may accept more, since it checks no certificate or envelope.
    let verdicts = std::fs::read_to_string(format!("{directory}/verdicts.txt")).expect("verdicts");
    let missing = verdicts
        .lines()
        .filter_map(|line| line.strip_suffix(" accept"))
        .filter(|name| !compared.contains(*name))
        .collect::<Vec<_>>();
    assert!(
        missing.is_empty(),
        "accepted entries not compared: {missing:?}"
    );
}

#[test]
fn the_lowerers_bound_equals_the_shared_bound_for_replace_range() {
    use replace_range_request::{effect_bound_replace_range_as_sent, with_configured_allocation};
    let mut lowered = crate::lower(with_configured_allocation(
        effect_bound_replace_range_as_sent(),
        REPLACE_RANGE_BOUND,
    ))
    .expect("the lowerer publishes at its bound");
    let package = lowered.outputs.remove(0).artifact.bytes;
    let (compiled, declared) = program_of(&package).expect("program");
    let graph = declared
        .as_ref()
        .map(graph_reads)
        .transpose()
        .expect("graph reads");
    assert_eq!(
        bounds(&compiled, graph),
        Some((REPLACE_RANGE_BOUND, REPLACE_RANGE_BOUND))
    );
}
