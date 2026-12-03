// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo-owned order proofs for slicing/subtraction and strict byte lookup,
//! and constant upper limits for unsigned addition from the same facts.
//!
//! `left >= right` holds for equal terms, a zero right side, ordered
//! constants, or a dominating fact: an earlier conjunct of an enclosing
//! `all`, an authored effect program's input constraint, or, inside the
//! `then` arm of an `if`, its predicate. The `else` arm, negations,
//! disjunctions and later conjuncts prove nothing for this order judgment,
//! and a `require` adds no fact for the nodes after it.
//! The separate strict lookup judgment below also uses signed conditional and
//! lazy-prefix truths. Neither judgment trusts annotations in the artifact.
use crate::certificate::{Discharge, Witness};
use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};

use super::syntax::Parser;
use super::values::{array, field, number, text_field};
use super::EvaluationError as Error;

/// Whether `left >= right` is established at this evaluation point.
pub fn proven(
    left: &Value,
    right: &Value,
    facts: &[&Value],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<bool, Error> {
    Ok(proven_by(left, right, facts, parser, depth)?.is_some())
}

/// As [`proven`], naming what proves it: `None` when nothing does,
/// `Some(None)` when it holds without a fact, and `Some(Some(index))` for
/// the first fact in `facts` that supports it. It does the same work and
/// spends the same budget as [`proven`].
pub fn proven_by(
    left: &Value,
    right: &Value,
    facts: &[&Value],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<Option<Option<usize>>, Error> {
    parser.enter(depth)?;
    let left_key = key(left, parser)?;
    let right_key = key(right, parser)?;
    if left_key == right_key || constant(right) == Some(0) {
        return Ok(Some(None));
    }
    if let (Some(a), Some(b)) = (constant(left), constant(right)) {
        return Ok((a >= b).then_some(None));
    }
    for (index, fact) in facts.iter().enumerate() {
        if supports(fact, &left_key, &right_key, parser, depth + 1)? {
            return Ok(Some(Some(index)));
        }
    }
    Ok(None)
}

/// The smallest constant upper bound a dominating fact gives `term`:
/// `term <= c`, `c >= term`, `term == c` and `c == term` give `c`; the strict
/// `term < c` and `c > term` give `c - 1`, or 0 when `c` is 0, where the fact
/// cannot hold. Conjunctions contribute every conjunct. A lower bound gives
/// nothing. Native Target, the checked lowerer and the verifier read the same
/// six forms (#1010).
pub fn upper_limit(
    term: &Value,
    facts: &[&Value],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<Option<u64>, Error> {
    if facts.is_empty() {
        return Ok(None);
    }
    parser.enter(depth)?;
    let term = key(term, parser)?;
    let mut limit = None;
    for fact in facts {
        limit_from(fact, &term, &mut limit, parser, depth + 1)?;
    }
    Ok(limit)
}

/// Lowers `limit` to the smallest constant bound that `fact` gives the
/// canonically encoded `term`. It reads conjunctions and the six comparison
/// forms that `upper_limit` names, and ignores every other predicate.
fn limit_from(
    fact: &Value,
    term: &[u8],
    limit: &mut Option<u64>,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<(), Error> {
    parser.enter(depth)?;
    match text_field(fact, "kind")? {
        "all" => {
            for item in array(field(fact, "values")?)? {
                limit_from(item, term, limit, parser, depth + 1)?;
            }
        }
        "compare" => {
            let op = text_field(fact, "op")?;
            let left = field(fact, "left")?;
            let right = field(fact, "right")?;
            let mut bound = |value: u64| {
                *limit = Some(limit.map_or(value, |current| current.min(value)));
            };
            // As native Target: `x < n` bounds x by n - 1, saturating at 0
            // (a branch that never runs); `n > x` and `n >= x` mirror them.
            let strict = matches!(op, "<" | ">");
            let limit = |value: u64| {
                if strict {
                    value.saturating_sub(1)
                } else {
                    value
                }
            };
            if matches!(op, "<=" | "<" | "==") {
                if let Some(value) = constant(right) {
                    if key(left, parser)? == term {
                        bound(limit(value));
                    }
                }
            }
            if matches!(op, ">=" | ">" | "==") {
                if let Some(value) = constant(left) {
                    if key(right, parser)? == term {
                        bound(limit(value));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// The Core term `core.bytes.length<coordinate>(bytes)`, for slice end proofs.
pub fn length_of(coordinate: &Value, bytes: &Value) -> Value {
    Value::Map(vec![
        (Value::Text("kind".into()), Value::Text("call".into())),
        (
            Value::Text("callee".into()),
            Value::Text("core.bytes.length".into()),
        ),
        (
            Value::Text("typeArgs".into()),
            Value::Array(vec![coordinate.clone()]),
        ),
        (
            Value::Text("args".into()),
            Value::Array(vec![bytes.clone()]),
        ),
    ])
}

fn supports(
    fact: &Value,
    left: &[u8],
    right: &[u8],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<bool, Error> {
    parser.enter(depth)?;
    match text_field(fact, "kind")? {
        "all" => {
            for item in array(field(fact, "values")?)? {
                if supports(item, left, right, parser, depth + 1)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        "compare" => {
            let a = key(field(fact, "left")?, parser)?;
            let b = key(field(fact, "right")?, parser)?;
            Ok(match text_field(fact, "op")? {
                ">=" | ">" => a == left && b == right,
                "<=" | "<" => a == right && b == left,
                "==" => (a == left && b == right) || (a == right && b == left),
                _ => false,
            })
        }
        _ => Ok(false),
    }
}

/// Terms compare by canonical encoding, independent of in-memory map order.
pub(super) fn key(value: &Value, parser: &mut Parser<'_>) -> Result<Vec<u8>, Error> {
    let bytes = encode_canonical_cbor_v1(value).map_err(|_| Error::InvalidArtifact)?;
    parser.remaining = parser
        .remaining
        .checked_sub(bytes.len())
        .ok_or(Error::UnsupportedProgram)?;
    Ok(bytes)
}

fn constant(value: &Value) -> Option<u64> {
    if text_field(value, "kind").ok()? != "const" {
        return None;
    }
    let literal = field(value, "value").ok()?;
    if text_field(literal, "kind").ok()? != "int" {
        return None;
    }
    number(field(literal, "value").ok()?).ok()
}

/// Strict proof for a byte lookup, including signed branch/lazy-path facts:
/// how it is discharged, or `None` when nothing proves it.
pub fn strict_index(
    coordinate: &Value,
    args: &[Value],
    minimum: u64,
    facts: &[&Value],
    path: &[(&Value, bool)],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<Option<Discharge>, Error> {
    let [bytes, index] = args else {
        return Err(Error::InvalidArtifact);
    };
    if constant(index).is_some_and(|i| i < minimum) {
        return Ok(Some(Discharge::Free));
    }
    let length = length_of(coordinate, bytes);
    let a = key(index, parser)?;
    let b = key(&length, parser)?;
    for (at, p) in facts.iter().enumerate() {
        if strict_fact(p, true, &a, &b, parser, depth)? {
            return Ok(Some(Discharge::By(Witness::Fact(at))));
        }
    }
    for (at, (p, truth)) in path.iter().enumerate() {
        if strict_fact(p, *truth, &a, &b, parser, depth)? {
            return Ok(Some(Discharge::By(Witness::Path(at))));
        }
    }
    Ok(None)
}
pub(super) fn strict_fact(
    p: &Value,
    truth: bool,
    index: &[u8],
    length: &[u8],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<bool, Error> {
    parser.enter(depth)?;
    match text_field(p, "kind")? {
        "not" => strict_fact(field(p, "value")?, !truth, index, length, parser, depth + 1),
        "all" if truth => {
            for p in array(field(p, "values")?)? {
                if strict_fact(p, true, index, length, parser, depth + 1)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        "any" if !truth => {
            for p in array(field(p, "values")?)? {
                if strict_fact(p, false, index, length, parser, depth + 1)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        "compare" => {
            let a = key(field(p, "left")?, parser)?;
            let b = key(field(p, "right")?, parser)?;
            Ok(match (text_field(p, "op")?, truth) {
                ("<", true) | (">=", false) => a == index && b == length,
                (">", true) | ("<=", false) => b == index && a == length,
                _ => false,
            })
        }
        _ => Ok(false),
    }
}
