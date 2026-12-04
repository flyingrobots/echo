// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The shared static allocation bound
//! (`echo_edict_pure::core_cost::allocation_bound`, flyingrobots/echo#1331),
//! taking only what installation has after the certificate check, equals the
//! verifier's judged bound on every accepted retained-corpus package and on
//! Jim's effect-bound ReplaceRange, which is 139,937,630 bytes: a branch
//! arm's statement result costs no cell (ruling on flyingrobots/echo#1326).
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]
use super::{
    artifacts, bytes, correspondence, get, graph_reads, judge, nonempty, relation, Trail, Value,
};
use echo_edict_canonical::decode_canonical_cbor_v1 as decode;
use std::collections::BTreeMap;

#[path = "../../../echo-edict-provider-lowerer/tests/replace_range_request/mod.rs"]
#[allow(dead_code, unreachable_pub, reason = "shared request fixtures")]
mod replace_range_request;

/// Jim's effect-bound ReplaceRange, as Echo judges it (ruling on #1326).
const REPLACE_RANGE_BOUND: u64 = 139_937_630;

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    get(value, key).ok()
}

/// The verifier's judged bound and the shared function's bound for
/// `package`, or `None` when the verifier refuses the package.
fn bounds(package: &[u8]) -> Option<(u64, u64)> {
    let package = decode(package).expect("package");
    let program = decode(bytes(field(&package, "program")?).ok()?).expect("program");
    let compiled = bytes(field(&program, "compiled_program")?).ok()?;
    let graph = field(&program, "graph_reads")
        .map(graph_reads)
        .transpose()
        .ok()?;
    let certificate = field(&program, "typing_certificate").and_then(|c| bytes(c).ok());
    let judged = judge(compiled, graph, certificate).ok()?.allocation_bound;
    let shared = shared_bound(compiled, graph).expect("an accepted program has a shared bound");
    Some((judged, shared))
}

/// The shared function, given the certificate check's own inputs: the Core
/// module, the Target IR intent, the exports and each effect step's
/// signature.
fn shared_bound(compiled: &[u8], graph: Option<super::GraphReads<'_>>) -> Result<u64, ()> {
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
    let instructions = correspondence(intent, lowered, structured, &mut trail)?;
    let (sites, identity) = relation(
        &module,
        (intent_name, intent),
        &target,
        &instructions,
        &exports,
        get(&bundle, "lowering_artifacts")?,
        &mut trail,
    )?;
    // Each effect step's signature is its site's input type, as the
    // certificate is recorded and checked.
    let mut signatures = Vec::new();
    for (index, site) in &sites {
        let (_, step) = instructions.get(*index).ok_or(())?;
        signatures.push((
            super::string(get(step, "id")?)?,
            Value::Map(vec![(
                Value::Text("inputType".to_owned()),
                Value::Text(site.input.clone()),
            )]),
        ));
    }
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
        graph,
        identity,
    )
}

#[test]
fn the_shared_bound_equals_the_verifiers_on_the_retained_corpus() {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../echo-edict-provider-lowerer/tests/fixtures/effect-programs"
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
        if let Some((judged, shared)) = bounds(&package) {
            assert_eq!(shared, judged, "{}", path.display());
            let name = path.file_stem().expect("name").to_string_lossy();
            compared.insert(name.into_owned());
        }
    }
    // Every package the corpus accepts is compared. The program judgment
    // also accepts programs whose package is refused elsewhere (for example
    // on its footprint law), and those are compared too.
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
fn the_shared_bound_is_echos_figure_for_replace_range() {
    use replace_range_request::{effect_bound_replace_range_as_sent, with_configured_allocation};
    let mut lowered = echo_edict_provider_lowerer::lower(with_configured_allocation(
        effect_bound_replace_range_as_sent(),
        REPLACE_RANGE_BOUND,
    ))
    .expect("the lowerer publishes at its bound");
    let package = lowered.outputs.remove(0).artifact.bytes;
    assert_eq!(
        bounds(&package),
        Some((REPLACE_RANGE_BOUND, REPLACE_RANGE_BOUND))
    );
}
