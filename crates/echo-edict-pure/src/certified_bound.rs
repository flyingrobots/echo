// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns `U` for a certified effect program (echo#1296): it
//! checks the typing certificate, builds the effect-intent model from the
//! Core intent with the certified types and helpers, and prices it with
//! [`crate::effect_bound::effect_bound`] at the certificate's round bounds.
//!
//! Echo's provider lowerer calls it to refuse a carried `effectBound` the
//! shared function disagrees with; installation (echo#1262) calls it too.
//! Nested blocks keep their Core result, which the compiler prices. An
//! effect writes when its step's target intrinsic is one of Echo's five
//! mutation operations (`warp-core`'s `MutationKind`); every other effect
//! is a read, priced at what it delivers. The compiler decides writes from
//! the adapter's `writes` fact instead; where the two disagree, the carried
//! bound disagrees too and the lowerer refuses, never accepts a wrong bound.
//! Agreement with a compiler number is shown only where the compiler emits
//! one (an intent whose effects all have key templates): ReplaceRange and
//! `link`. Input constraints are refused, as the compiler refuses them.
use crate::certificate::Recorder;
use crate::control_order;
use crate::effect_bound::{effect_bound, EffectArm, EffectBlock, EffectIntent, EffectNode};
use crate::instruction_relation;
use crate::model::{Binding, Expr, MAX_DEPTH, MAX_PROGRAM_NODES};
use crate::static_bound::BoundError;
use crate::syntax::Parser;
use crate::values::{array, field, map, number, text_field};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

/// The operations of Echo's mutation intrinsics, which write.
const WRITE_OPERATIONS: [&str; 5] = [
    "ensure-node",
    "create-node",
    "replace-atom",
    "ensure-edge",
    "replace-edge",
];

/// The Core application input local's id (as `decode` reads it).
const CORE_INPUT_LOCAL: &str = "arg.0";

fn refused(what: &str) -> BoundError {
    BoundError::Unsupported(what.to_owned())
}

/// `U` for intent `intent_name` of Core `module`, lowered as `target` (the
/// Target IR intent), whose typing certificate is `certificate`. The
/// arguments are those of [`instruction_relation::check`], which runs
/// first: an uncertified program has no bound.
///
/// # Errors
/// [`BoundError`] when the certificate does not check, the intent's body is
/// outside the model, or the intent cannot be priced.
pub fn certified_bound(
    module: &Value,
    intent_name: &str,
    target: &Value,
    exports: &Value,
    signatures: &BTreeMap<&str, &Value>,
    certificate: &[u8],
) -> Result<u64, BoundError> {
    let checked = instruction_relation::check(
        module,
        intent_name,
        target,
        exports,
        signatures,
        certificate,
    )
    .map_err(|_| refused("the typing certificate does not check"))?;
    checked_bound(module, intent_name, target, &checked, certificate)
}

/// `U` from a certificate [`instruction_relation::check`] has already
/// accepted as `checked`, so installation prices the program in the same
/// pass as its certificate check, never checking it twice (C022 rule 2,
/// flyingrobots/echo#1262). The arguments are those `checked` came from.
///
/// # Errors
/// As [`certified_bound`], except that the certificate is not re-checked.
pub fn checked_bound(
    module: &Value,
    intent_name: &str,
    target: &Value,
    checked: &instruction_relation::Checked,
    certificate: &[u8],
) -> Result<u64, BoundError> {
    let rounds = Recorder::checking(certificate)
        .map_err(|_| refused("the typing certificate"))?
        .certified_rounds(&format!("intent:{intent_name}"))
        .ok_or_else(|| refused("the certificate has no body for the intent"))?;
    let intent = field(
        field(module, "intents").map_err(|_| refused("intents"))?,
        intent_name,
    )
    .map_err(|_| refused("intent"))?;
    let intent = build(module, intent, target, &checked.types)?;
    effect_bound(&intent, &checked.helpers, &checked.types, &rounds)
}

fn build(
    module: &Value,
    intent: &Value,
    target: &Value,
    types: &std::sync::Arc<BTreeMap<String, crate::model::RuntimeType>>,
) -> Result<EffectIntent, BoundError> {
    let invalid = |_| refused("the Core intent");
    let mut parser = Parser {
        types: field(module, "types").map_err(invalid)?,
        coordinate: text_field(module, "coordinate").map_err(invalid)?,
        remaining: MAX_PROGRAM_NODES,
        certified: Some(std::sync::Arc::clone(types)),
    };
    let steps = control_order::instructions(intent, target)
        .map_err(invalid)?
        .into_iter()
        .map(|(node, step)| (std::ptr::from_ref(node), step))
        .collect::<BTreeMap<_, _>>();
    let mut constraints = Vec::new();
    for constraint in array(field(intent, "inputConstraints").map_err(invalid)?).map_err(invalid)? {
        constraints.push((
            text_field(constraint, "coordinate")
                .map_err(invalid)?
                .to_owned(),
            parser
                .predicate(field(constraint, "predicate").map_err(invalid)?, 0)
                .map_err(invalid)?,
        ));
    }
    let input = parser
        .ty(text_field(intent, "input").map_err(invalid)?, 0)
        .map_err(invalid)?;
    let body = block(
        field(intent, "body").map_err(invalid)?,
        &steps,
        &mut parser,
        0,
    )?;
    Ok(EffectIntent {
        input_id: CORE_INPUT_LOCAL.to_owned(),
        input_type: input,
        constraints,
        body,
    })
}

fn block(
    body: &Value,
    steps: &BTreeMap<*const Value, &Value>,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<EffectBlock, BoundError> {
    if depth > MAX_DEPTH {
        return Err(refused("nesting"));
    }
    let invalid = |_| refused("the Core body");
    let mut nodes = Vec::new();
    for node in array(field(body, "nodes").map_err(invalid)?).map_err(invalid)? {
        let kind = text_field(node, "kind").map_err(invalid)?;
        nodes.push(match kind {
            "let" => EffectNode::Let(binding(node, "value", parser)?),
            "attempt" => {
                let mut failures = Vec::new();
                for (_, reason) in
                    map(field(node, "failureMap").map_err(invalid)?).map_err(invalid)?
                {
                    failures.push(payload(reason, parser)?);
                }
                EffectNode::Attempt {
                    binding: binding(node, "value", parser)?,
                    failures,
                }
            }
            "effect" => {
                let step = steps
                    .get(&std::ptr::from_ref(node))
                    .ok_or_else(|| refused("an effect without its step"))?;
                let intrinsic = text_field(step, "targetIntrinsic").map_err(invalid)?;
                // Only Echo's two intrinsic namespaces name mutations, as in
                // `warp-core`'s `intrinsic_names::operation`.
                let operation = ["echo.dpo@1.", "echo.dpo@2."]
                    .iter()
                    .find_map(|namespace| intrinsic.strip_prefix(namespace))
                    .unwrap_or_default();
                let mut arms = Vec::new();
                for (_, arm) in
                    map(field(node, "obstructionMap").map_err(invalid)?).map_err(invalid)?
                {
                    let has_payload = map(arm)
                        .map_err(invalid)?
                        .iter()
                        .any(|(key, _)| key == &Value::Text("payload".into()));
                    if has_payload {
                        let binder = field(arm, "binder").map_err(invalid)?;
                        arms.push(EffectArm {
                            binder: text_field(binder, "id").map_err(invalid)?.to_owned(),
                            binder_type: parser
                                .ty(text_field(binder, "type").map_err(invalid)?, 0)
                                .map_err(invalid)?,
                            payload: payload(arm, parser)?,
                        });
                    }
                }
                EffectNode::Effect {
                    binding: binding(node, "input", parser)?,
                    writes: WRITE_OPERATIONS.contains(&operation),
                    arms,
                }
            }
            "require" => EffectNode::Require {
                predicate: parser
                    .predicate(field(node, "predicate").map_err(invalid)?, 0)
                    .map_err(invalid)?,
                payload: payload(
                    field(field(node, "onFailure").map_err(invalid)?, "reason").map_err(invalid)?,
                    parser,
                )?,
            },
            "for" => {
                let binder = field(node, "binder").map_err(invalid)?;
                let bound = field(node, "bound").map_err(invalid)?;
                if text_field(bound, "kind").map_err(invalid)? != "literal" {
                    return Err(refused("a loop bound by coordinate"));
                }
                EffectNode::For {
                    binder: text_field(binder, "id").map_err(invalid)?.to_owned(),
                    item: parser
                        .ty(text_field(binder, "type").map_err(invalid)?, 0)
                        .map_err(invalid)?,
                    iterable: parser
                        .expr(field(node, "iter").map_err(invalid)?, 0)
                        .map_err(invalid)?,
                    bound: number(field(bound, "value").map_err(invalid)?).map_err(invalid)?,
                    body: block(
                        field(node, "body").map_err(invalid)?,
                        steps,
                        parser,
                        depth + 1,
                    )?,
                }
            }
            "branch" => EffectNode::Branch {
                condition: parser
                    .predicate(field(node, "predicate").map_err(invalid)?, 0)
                    .map_err(invalid)?,
                then_body: block(
                    field(node, "then").map_err(invalid)?,
                    steps,
                    parser,
                    depth + 1,
                )?,
                else_body: block(
                    field(node, "else").map_err(invalid)?,
                    steps,
                    parser,
                    depth + 1,
                )?,
            },
            _ => return Err(refused(&format!("a {kind} node"))),
        });
    }
    Ok(EffectBlock {
        nodes,
        result: result(field(body, "result").map_err(invalid)?, parser)?,
    })
}

/// A block's result. A statement block's result is Core's `null` constant,
/// which Echo's expression parser does not admit (no value is built from
/// it); the compiler prices it as a constant of 0 bytes, so it is kept as
/// one.
fn result(value: &Value, parser: &mut Parser<'_>) -> Result<Expr, BoundError> {
    let null = field(value, "value")
        .ok()
        .and_then(|constant| text_field(constant, "kind").ok());
    if text_field(value, "kind") == Ok("const") && null == Some("null") {
        return Ok(Expr::constant(Value::Null));
    }
    parser.expr(value, 0).map_err(|_| refused("a block result"))
}

/// A failure reason's payload fields, in Core's key order.
fn payload(reason: &Value, parser: &mut Parser<'_>) -> Result<Vec<Expr>, BoundError> {
    let invalid = |_| refused("a failure reason's payload");
    map(field(reason, "payload").map_err(invalid)?)
        .map_err(invalid)?
        .iter()
        .map(|(_, value)| parser.expr(value, 0).map_err(invalid))
        .collect()
}

fn binding(node: &Value, key: &str, parser: &mut Parser<'_>) -> Result<Binding, BoundError> {
    let invalid = |_| refused("a Core binding");
    let local = field(node, "binding").map_err(invalid)?;
    Ok(Binding {
        id: text_field(local, "id").map_err(invalid)?.to_owned(),
        ty: parser
            .ty(text_field(local, "type").map_err(invalid)?, 0)
            .map_err(invalid)?,
        value: parser
            .expr(field(node, key).map_err(invalid)?, 0)
            .map_err(invalid)?,
    })
}
