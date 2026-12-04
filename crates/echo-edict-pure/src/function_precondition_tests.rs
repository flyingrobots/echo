// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! warp-core's verdicts on the shared function-precondition corpus, which the
//! provider lowerer and verifier must match. warp-core judges every helper
//! body and every call to a precondition-bearing function in the module when
//! it decodes the module's helpers.
#![allow(clippy::expect_used, reason = "test code fails loudly")]
#![allow(clippy::panic, reason = "test code fails loudly")]
use super::{
    functions::decode, model::MAX_PROGRAM_NODES, syntax::Parser, values::field,
    EvaluationError as Error,
};
use echo_edict_canonical::CanonicalValueV1 as Value;

#[path = "../../echo-edict-provider-lowerer/tests/fixtures/function_precondition_corpus.rs"]
mod corpus;
use corpus::cases;

fn judged(core: &Value, exports: &Value) -> Result<(), Error> {
    let mut parser = Parser {
        types: field(core, "types")?,
        coordinate: "preconditions.example@1",
        remaining: MAX_PROGRAM_NODES,
        certified: None,
    };
    decode(core, exports, &mut parser).map(|_| ())
}

#[test]
fn warp_core_reaches_every_shared_function_precondition_verdict() {
    let all = cases();
    let mismatched: Vec<_> = all
        .iter()
        .filter(|case| judged(&case.core, &case.exports).is_ok() != case.accepted)
        .map(|case| (case.name.as_str(), case.accepted))
        .collect();
    assert_eq!(mismatched, Vec::<(&str, bool)>::new(), "(case, expected)");
    assert!(all.len() > 80, "the corpus has {} cases", all.len());
}

/// Every call-site leaf names one fact and one conjunct (#1241), so a leaf
/// that names another fact is refused. Tried on each accepted corpus module
/// that records a call to a precondition-bearing helper.
#[test]
fn a_call_site_leaf_naming_another_fact_is_refused() {
    let mut tried = 0;
    for case in cases().into_iter().filter(|case| case.accepted) {
        let coordinate = "preconditions.example@1";
        let (_, untampered) = super::byte_count_tests::record_and_check(
            &case.core,
            &case.exports,
            coordinate,
            |_| {},
        );
        assert!(untampered.is_ok(), "{}: {untampered:?}", case.name);
        let mut changed = false;
        let (_, checked) = super::byte_count_tests::record_and_check(
            &case.core,
            &case.exports,
            coordinate,
            |certificate| {
                let Value::Map(fields) = certificate else {
                    panic!("map")
                };
                let Some((_, calls)) = fields
                    .iter_mut()
                    .find(|(k, _)| k == &Value::Text("calls".into()))
                else {
                    return;
                };
                changed = first_leaf(calls);
            },
        );
        if changed {
            tried += 1;
            assert!(
                checked.is_err(),
                "{}: a wrong call-site leaf was accepted",
                case.name
            );
        }
    }
    assert!(tried > 0, "no accepted module records a call-site leaf");
}

/// Points the first `[fact, conjunct path]` leaf in `value` at the next
/// fact.
fn first_leaf(value: &mut Value) -> bool {
    match value {
        Value::Array(leaf)
            if leaf.len() == 2
                && matches!(leaf[0], Value::Integer(_))
                && matches!(leaf[1], Value::Array(_)) =>
        {
            let Value::Integer(fact) = leaf[0] else {
                return false;
            };
            leaf[0] = Value::Integer(fact + 1);
            true
        }
        Value::Array(items) => items.iter_mut().any(first_leaf),
        Value::Map(fields) => fields.iter_mut().any(|(_, item)| first_leaf(item)),
        _ => false,
    }
}
