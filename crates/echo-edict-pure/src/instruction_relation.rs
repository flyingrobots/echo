// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ordered or structured Core/Target correspondence and exact lexical local
//! identities, with nested loop and branch scopes.
use crate::{
    certificate::{Mark, Recorder},
    functions,
    model::{Expr, Helper, Predicate, RuntimeType, CERTIFIED_WORK, MAX_DEPTH, MAX_PROGRAM_NODES},
    syntax::Parser,
    values::{array, exact_fields, field, map, number, require_text, text, text_field},
    EvaluationError as Error,
};
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Checks one authored effect intent against its Target form: the ordered
/// Core/Target correspondence, the lexical local identities and the range
/// proofs of its expressions. Each input constraint is checked with no facts.
/// All of them then hold for the whole body, and an unsigned `let` carries
/// its proven ceiling to later nodes. A `require` adds no fact.
pub fn validate<'a>(
    module: &'a Value,
    intent: &'a Value,
    target: &Value,
    exports: &Value,
    signatures: &BTreeMap<&str, &Value>,
) -> Result<(), Error> {
    validate_recorded(
        module,
        intent,
        target,
        exports,
        signatures,
        MAX_PROGRAM_NODES,
        None,
        None,
    )
    .map(drop)
}

/// Judges the intent named `intent_name` as [`validate`] does and returns
/// the typing certificate (`echo.typing-certificate/v1`, ruling C020) that
/// the same judgment recorded: the helper bodies, then the intent body.
///
/// `work` replaces the runtime's node budget ([`MAX_PROGRAM_NODES`]) for
/// this recording pass. The lowerer records under its own host work limit;
/// Echo checks the certificate in one judgment pass (C020 T6) and does not
/// repeat this judgment at that budget.
///
/// # Errors
/// Any refusal of [`validate`] under `work`.
pub fn certify<'a>(
    module: &'a Value,
    intent_name: &str,
    target: &Value,
    exports: &'a Value,
    signatures: &BTreeMap<&str, &Value>,
    work: usize,
) -> Result<Value, Error> {
    certify_spending(module, intent_name, target, exports, signatures, work)
        .map(|(certificate, _)| certificate)
}

/// [`certify`], also returning the recording pass's node budget spent: the
/// judgment's spend against `work`, refused attempts included, plus the
/// spend typing the declared names on their own scratch parser. Tests
/// measure recording costs with it.
///
/// # Errors
/// As [`certify`].
pub fn certify_spending<'a>(
    module: &'a Value,
    intent_name: &str,
    target: &Value,
    exports: &'a Value,
    signatures: &BTreeMap<&str, &Value>,
    work: usize,
) -> Result<(Value, usize), Error> {
    let intent = field(field(module, "intents")?, intent_name)?;
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let scope = validate_recorded(
        module,
        intent,
        target,
        exports,
        signatures,
        work,
        Some((Rc::clone(&recorder), intent_name)),
        None,
    )?;
    let mut recorder = recorder.take();
    // Each declared Core type, typed on a scratch parser so the record
    // spends none of the judgment's budget. The scratch parser has the
    // recording limit `work`, not the runtime's node budget (#1284). As in
    // `check`, the names are typed in the module's order, each against the
    // names already typed, so each is expanded once (#1305); a name read
    // before its turn is typed where it is read and kept.
    let mut parser = Parser {
        types: field(module, "types")?,
        coordinate: text_field(module, "coordinate")?,
        remaining: work,
        certified: Some(std::sync::Arc::new(BTreeMap::new())),
    };
    let mut names = Vec::new();
    for (name, _) in map(parser.types)? {
        let name = text(name)?;
        let index = recorder.intern(&parser.ty(name, 0)?);
        // A declared type nests at most `MAX_DEPTH` + 1 levels, whatever
        // order its names are typed in: the bound the checker's type table
        // assumes (`certificate::MAX_TYPE_DEPTH`).
        if recorder.interned_depth(index) > MAX_DEPTH + 1 {
            return Err(Error::UnsupportedProgram);
        }
        names.push((name.to_owned(), index));
    }
    let helpers = scope
        .helpers
        .iter()
        .map(|(name, helper)| {
            let params = helper
                .params
                .iter()
                .map(|param| recorder.intern(&param.ty))
                .collect();
            (name.clone(), params, recorder.intern(&helper.ty))
        })
        .collect();
    // The judgment's spend plus the declared names' typing (#1305), each
    // under its own `work`.
    let spent = (work - scope.parser.remaining) + (work - parser.remaining);
    Ok((recorder.finish(names, helpers), spent))
}

/// Checks `certificate` by recording it again with the same judgment and
/// comparing canonical bytes (C020 T5). This is the reference check: Echo's
/// linear check at installation (flyingrobots/echo#1241) must agree with it.
///
/// # Errors
/// Any refusal of [`validate`], or [`Error::InvalidArtifact`] when the
/// certificate is not the one the judgment records.
pub fn check_certificate<'a>(
    module: &'a Value,
    intent_name: &str,
    target: &Value,
    exports: &'a Value,
    signatures: &BTreeMap<&str, &Value>,
    work: usize,
    certificate: &[u8],
) -> Result<(), Error> {
    let recorded = certify(module, intent_name, target, exports, signatures, work)?;
    if encode(&recorded).map_err(|_| Error::InvalidArtifact)? != certificate {
        return Err(Error::InvalidArtifact);
    }
    Ok(())
}

/// What a checked certificate leaves for preparation: the judged helpers,
/// the module's cost schedule and the certified declared types, so the
/// executable program is prepared without judging or expanding again.
pub struct Checked {
    /// The check's work: one unit per certificate entry and comparison.
    pub work: u64,
    /// The judged helpers, as [`functions::decode_pure`] returns them.
    pub helpers: BTreeMap<String, Helper>,
    /// The module's Core cost schedule.
    pub schedule: functions::CostSchedule,
    /// Each declared Core type name's certified type.
    pub types: std::sync::Arc<BTreeMap<String, RuntimeType>>,
    /// The judgment's node budget spent.
    pub nodes: usize,
    /// The node budget spent reading the declared Core type names one level
    /// each against their certified types: linear in the declarations, never
    /// in their full expansion (#1239).
    pub declared_nodes: usize,
}

impl std::fmt::Debug for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checked")
            .field("work", &self.work)
            .field("nodes", &self.nodes)
            .field("declared_nodes", &self.declared_nodes)
            .field("helpers", &self.helpers.len())
            .finish_non_exhaustive()
    }
}

/// Checks the typing certificate `certificate` of the intent named
/// `intent_name` in one pass of the shared judgment (C020 T6, #1241): each
/// record the judgment makes is compared with the certificate's entry at the
/// same place, and each proof obligation reads only the fact the certificate
/// cites for it, so no fact is searched and no judgment is retried. The
/// declared names and helper signatures must be the certificate's.
///
/// Returns what preparation needs ([`Checked`]): the check's work, one unit
/// per certificate entry and comparison, and the judgment's node budget
/// spent. The judgment runs under [`CERTIFIED_WORK`], the budget the
/// certificate was recorded under, not the runtime's [`MAX_PROGRAM_NODES`].
///
/// # Errors
/// [`Error::InvalidArtifact`] when the certificate is malformed or is not the
/// one the judgment records; any refusal of the judgment itself.
pub fn check<'a>(
    module: &'a Value,
    intent_name: &str,
    target: &Value,
    exports: &'a Value,
    signatures: &BTreeMap<&str, &Value>,
    certificate: &[u8],
) -> Result<Checked, Error> {
    let intent = field(field(module, "intents")?, intent_name)?;
    let recorder = Recorder::checking(certificate)?;
    // The declared names, in the module's order, each certified: a name's
    // declaration, read one level with the certified types of the names it
    // reads, is its certified type. Nothing is expanded twice.
    let declared = map(field(module, "types")?)?;
    let names = recorder.certified_names();
    if names.len() != declared.len() {
        return Err(Error::InvalidArtifact);
    }
    let certified = std::sync::Arc::new(
        names
            .iter()
            .map(|(name, ty)| ((*name).to_owned(), (*ty).clone()))
            .collect::<BTreeMap<_, _>>(),
    );
    // Recording typed these names under `CERTIFIED_WORK`; reading them one
    // level here never costs more, so the same budget never refuses what
    // the lowerer certified (#1243).
    let mut parser = Parser {
        types: field(module, "types")?,
        coordinate: text_field(module, "coordinate")?,
        remaining: CERTIFIED_WORK,
        certified: Some(std::sync::Arc::clone(&certified)),
    };
    // Each declaration is read from the entry in hand, never looked up again
    // by name, so the pass is linear in the declarations.
    for ((name, definition), (certified, ty)) in declared.iter().zip(&names) {
        let name = text(name)?;
        if name != *certified || parser.definition_of(name, definition, 0)? != **ty {
            return Err(Error::InvalidArtifact);
        }
    }
    drop(names);
    let declared_nodes = CERTIFIED_WORK - parser.remaining;
    let recorder = Rc::new(RefCell::new(recorder));
    let scope = validate_recorded(
        module,
        intent,
        target,
        exports,
        signatures,
        CERTIFIED_WORK,
        Some((Rc::clone(&recorder), intent_name)),
        Some(std::sync::Arc::clone(&certified)),
    )?;
    let recorder = recorder.take();
    check_helpers(&recorder, &scope.helpers)?;
    let work = recorder.finish_check()?;
    Ok(Checked {
        work,
        nodes: CERTIFIED_WORK - scope.parser.remaining,
        declared_nodes,
        helpers: scope.helpers,
        schedule: scope.schedule,
        types: certified,
    })
}

fn check_helpers(recorder: &Recorder, helpers: &BTreeMap<String, Helper>) -> Result<(), Error> {
    if recorder.certified_helper_count() != helpers.len() {
        return Err(Error::InvalidArtifact);
    }
    // Recording emits rows in the same BTreeMap order.
    for (position, (name, helper)) in helpers.iter().enumerate() {
        let (params, result) = recorder
            .certified_helper(position, name)
            .ok_or(Error::InvalidArtifact)?;
        if params.len() != helper.params.len()
            || params
                .iter()
                .zip(&helper.params)
                .any(|(ty, param)| **ty != param.ty)
            || *result != helper.ty
        {
            return Err(Error::InvalidArtifact);
        }
    }
    Ok(())
}

/// Where a recorded judgment writes its certificate, and the intent's name.
type Recording<'n> = Option<(Rc<RefCell<Recorder>>, &'n str)>;

#[allow(
    clippy::too_many_arguments,
    reason = "The judgment's inputs, its node budget, and the record or check mode."
)]
fn validate_recorded<'a>(
    module: &'a Value,
    intent: &'a Value,
    target: &Value,
    exports: &'a Value,
    signatures: &BTreeMap<&str, &Value>,
    work: usize,
    recording: Recording<'_>,
    certified: Option<std::sync::Arc<BTreeMap<String, RuntimeType>>>,
) -> Result<Scope<'a>, Error> {
    let mut fields = vec![
        "operationProfile",
        "inputConstraints",
        "coreEvaluationBudget",
        "steps",
        "requirements",
        "result",
        "executionOrder",
    ];
    for key in ["basis", "pureBindings"] {
        if field(target, key).is_ok() {
            fields.push(key);
        }
    }
    // The Ambyte effect profile's carriage (ruling C022 rule 6; the
    // compiler's `effect-bound-v1` contract): both fields or neither. The
    // package's `effect_profile` check judges their contents.
    match (field(target, "effectBound"), field(target, "effectKeys")) {
        (Ok(_), Ok(_)) => fields.extend(["effectBound", "effectKeys"]),
        (Err(_), Err(_)) => {}
        _ => return Err(Error::InvalidArtifact),
    }
    exact_fields(target, &fields)?;
    if field(intent, "optic").is_ok() {
        return Err(Error::UnsupportedProgram);
    }
    let body = field(intent, "body")?;
    let mut scope = Scope::new(
        module,
        exports,
        array(field(body, "locals")?)?,
        text_field(intent, "input")?,
        work,
        recording,
        certified,
    )?;
    scope.parser.ty(text_field(intent, "output")?, 0)?;
    if let Ok(basis) = field(intent, "basis") {
        scope.expression(basis, None)?;
        scope.data_type(basis)?;
    }
    // As in Edict, each input constraint is checked without facts, and all of
    // them then dominate the whole body.
    let constraints = array(field(intent, "inputConstraints")?)?;
    for constraint in constraints {
        scope.predicate(field(constraint, "predicate")?)?;
    }
    for constraint in constraints {
        scope.facts.push(field(constraint, "predicate")?);
    }
    // The order tree corresponds to Core node for node; this pairs each Core
    // instruction with its Target instruction by identity.
    let lowered = crate::control_order::instructions(intent, target)?
        .into_iter()
        .map(|(node, target)| (std::ptr::from_ref(node), target))
        .collect::<BTreeMap<_, _>>();
    validate_block(body, &mut scope, &lowered, signatures, 0)?;
    scope.typed_expression(field(body, "result")?, text_field(intent, "output")?)?;
    functions::check_roots(
        &scope.helpers,
        scope.expressions.iter(),
        scope.predicates.iter(),
    )?;
    Ok(scope)
}
/// Each Core instruction's Target instruction, keyed by the node's address.
type Lowered<'a> = BTreeMap<*const Value, &'a Value>;
/// Checks one block's nodes in order. A loop body or branch arm is checked
/// in a child scope: its locals are claimed from its own table and are not
/// available after the block.
fn validate_block<'a>(
    body: &'a Value,
    scope: &mut Scope<'a>,
    lowered: &Lowered<'_>,
    signatures: &BTreeMap<&str, &Value>,
    depth: usize,
) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(Error::UnsupportedProgram);
    }
    for node in array(field(body, "nodes")?)? {
        scope.parser.enter(depth)?;
        match text_field(node, "kind")? {
            "for" => validate_loop(node, scope, lowered, signatures, depth)?,
            "branch" => {
                // A branch predicate is not a fact for either arm; a missing
                // fact only refuses more programs.
                scope.predicate(field(node, "predicate")?)?;
                for arm in ["then", "else"] {
                    validate_child(field(node, arm)?, None, scope, lowered, signatures, depth)?;
                }
            }
            _ => {
                let target = *lowered
                    .get(&std::ptr::from_ref(node))
                    .ok_or(Error::InvalidArtifact)?;
                validate_instruction(node, target, scope, signatures)?;
            }
        }
    }
    if scope.inventory.keys().any(|id| !scope.used.contains(id)) {
        return Err(Error::InvalidArtifact);
    }
    Ok(())
}
/// A bounded loop: a literal bound that covers the iterable's list type, and
/// a binder that accepts its items, fresh in the body's own scope.
fn validate_loop<'a>(
    node: &'a Value,
    scope: &mut Scope<'a>,
    lowered: &Lowered<'_>,
    signatures: &BTreeMap<&str, &Value>,
    depth: usize,
) -> Result<(), Error> {
    let iterable = field(node, "iter")?;
    scope.expression(iterable, None)?;
    let certified = scope.recorder.as_ref().map(|r| r.borrow().mark());
    let RuntimeType::List { item, max } = scope.data_type(iterable)?.representation().clone()
    else {
        return Err(Error::InvalidArtifact);
    };
    let bound = field(node, "bound")?;
    exact_fields(bound, &["kind", "value"])?;
    require_text(bound, "kind", "literal")?;
    let rounds = number(field(bound, "value")?)?;
    if max > rounds {
        return Err(Error::InvalidArtifact);
    }
    // C022 rule 2: the round bound, certified by the iterable's list type.
    if let (Some(recorder), Some(iterable)) = (&scope.recorder, certified) {
        recorder.borrow_mut().loop_round(rounds, iterable);
    }
    let binder = field(node, "binder")?;
    let expected = scope.parser.ty(text_field(binder, "type")?, 0)?;
    if item.is_some_and(|item| !functions::accepts(&expected, &item)) {
        return Err(Error::InvalidArtifact);
    }
    validate_child(
        field(node, "body")?,
        Some(binder),
        scope,
        lowered,
        signatures,
        depth,
    )
}
/// Checks a nested statement block in a child scope and restores the
/// enclosing scope afterwards, so no local leaks out of the block.
fn validate_child<'a>(
    body: &'a Value,
    binder: Option<&'a Value>,
    scope: &mut Scope<'a>,
    lowered: &Lowered<'_>,
    signatures: &BTreeMap<&str, &Value>,
    depth: usize,
) -> Result<(), Error> {
    let mut inventory = BTreeMap::new();
    for local in array(field(body, "locals")?)? {
        scope.parser.enter(depth)?;
        functions::local(local)?;
        scope.parser.ty(text_field(local, "type")?, 0)?;
        let id = text_field(local, "id")?;
        // Local identities are unique across the whole intent.
        if inventory.insert(id, local).is_some() || scope.used.contains(id) {
            return Err(Error::InvalidArtifact);
        }
    }
    let parent_inventory = std::mem::replace(&mut scope.inventory, inventory);
    let parent_available = scope.available.clone();
    if let Some(binder) = binder {
        scope.introduce(binder)?;
    }
    validate_block(body, scope, lowered, signatures, depth + 1)?;
    scope.inventory = parent_inventory;
    scope.available = parent_available;
    Ok(())
}
fn validate_instruction<'a>(
    node: &'a Value,
    target: &Value,
    scope: &mut Scope<'a>,
    signatures: &BTreeMap<&str, &Value>,
) -> Result<(), Error> {
    {
        let kind = text_field(node, "kind")?;
        match kind {
            "attempt" => {
                exact_fields(node, &["kind", "binding", "value", "failureMap"])?;
                exact_fields(target, &["id", "binding", "value", "failureArms"])?;
                equal(node, target, "binding")?;
                equal(node, target, "value")?;
                if field(node, "failureMap")? != field(target, "failureArms")? {
                    return Err(Error::InvalidArtifact);
                }
                scope.typed_expression(
                    field(node, "value")?,
                    text_field(field(node, "binding")?, "type")?,
                )?;
                // Each arm's payload reads only what precedes the attempt.
                for (_, reason) in map(field(node, "failureMap")?)? {
                    exact_fields(reason, &["reasonKind", "payload"])?;
                    if text_field(reason, "reasonKind")?.is_empty() {
                        return Err(Error::InvalidArtifact);
                    }
                    for (_, value) in map(field(reason, "payload")?)? {
                        scope.expression(value, None)?;
                        scope.data_type(value)?;
                    }
                }
                scope.introduce(field(node, "binding")?)?;
            }
            "let" => {
                exact_fields(node, &["kind", "binding", "value"])?;
                exact_fields(target, &["id", "binding", "value"])?;
                equal(node, target, "binding")?;
                equal(node, target, "value")?;
                let value_node = scope.recorder.as_ref().map(|r| r.borrow().mark());
                scope.typed_expression(
                    field(node, "value")?,
                    text_field(field(node, "binding")?, "type")?,
                )?;
                scope
                    .lets
                    .push((field(node, "binding")?, field(node, "value")?, value_node));
                scope.introduce(field(node, "binding")?)?;
            }
            // Deliberately pushed to neither `facts` nor `caps`: a require ends
            // evaluation on failure, but it is not a dominating fact for the
            // nodes after it (Edict totality).
            "require" => {
                exact_fields(node, &["kind", "predicate", "onFailure"])?;
                exact_fields(target, &["id", "predicate", "onFailure"])?;
                equal(node, target, "predicate")?;
                equal(node, target, "onFailure")?;
                scope.predicate(field(node, "predicate")?)?;
                let failure = field(node, "onFailure")?;
                exact_fields(failure, &["kind", "reason"])?;
                require_text(failure, "kind", "terminal")?;
                let reason = field(failure, "reason")?;
                exact_fields(reason, &["reasonKind", "payload"])?;
                if text_field(reason, "reasonKind")?.is_empty() {
                    return Err(Error::InvalidArtifact);
                }
                for (_, value) in map(field(reason, "payload")?)? {
                    scope.expression(value, None)?;
                    scope.data_type(value)?;
                }
            }
            "effect" => effect(
                node,
                target,
                scope,
                signatures
                    .get(text_field(target, "id")?)
                    .copied()
                    .ok_or(Error::InvalidArtifact)?,
            )?,
            _ => return Err(Error::UnsupportedProgram),
        }
    }
    Ok(())
}
fn equal(core: &Value, target: &Value, key: &str) -> Result<(), Error> {
    if field(core, key)? != field(target, key)? {
        return Err(Error::InvalidArtifact);
    }
    Ok(())
}
fn effect(
    core: &Value,
    target: &Value,
    scope: &mut Scope<'_>,
    signature: &Value,
) -> Result<(), Error> {
    exact_fields(
        core,
        &["kind", "binding", "effect", "input", "obstructionMap"],
    )?;
    exact_fields(
        target,
        &[
            "id",
            "binding",
            "effect",
            "input",
            "targetIntrinsic",
            "obstructionArms",
            "obstructionFailures",
        ],
    )?;
    for key in ["binding", "effect", "input"] {
        equal(core, target, key)?;
    }
    if text_field(target, "targetIntrinsic")?.is_empty() || text_field(core, "effect")?.is_empty() {
        return Err(Error::InvalidArtifact);
    }
    scope.typed_expression(field(core, "input")?, text_field(signature, "inputType")?)?;
    let mut arms = BTreeSet::new();
    for (_, arm) in map(field(core, "obstructionMap")?)? {
        let payload = map(arm)?
            .iter()
            .find_map(|(key, value)| (key == &Value::Text("payload".into())).then_some(value));
        if payload.is_some() {
            exact_fields(arm, &["binder", "value", "payload"])?;
        } else {
            exact_fields(arm, &["binder", "value"])?;
        }
        let binder = scope.claim(field(arm, "binder")?)?;
        scope.expression(field(arm, "value")?, Some(binder))?;
        // An arm's payload fields (Amblicit #448, flyingrobots/echo#1312) read
        // the arm binder and what precedes the effect; the binder is
        // available to them alone.
        if let Some(payload) = payload {
            let fields = map(payload)?;
            if fields.is_empty() {
                return Err(Error::InvalidArtifact);
            }
            let id = text_field(binder, "id")?;
            scope.available.insert(id, binder);
            let typed = fields
                .iter()
                .map(|(name, value)| {
                    scope.expression(value, None)?;
                    Ok((text(name)?.to_owned(), scope.data_type(value)?))
                })
                .collect::<Result<Vec<_>, Error>>();
            scope.available.remove(id);
            let mut typed = typed?;
            // The record must be the obstruction's `payloadSchema`: exactly
            // its fields, each of a type the schema's field type accepts
            // (flyingrobots/echo#1327). A bare arm builds the empty record
            // and stays admitted against any schema, as the compiler admits
            // it (flyingrobots/amblicit#450 refuses it later).
            typed.sort_by(|(a, _), (b, _)| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
            let schema = payload_schema(scope.exports, field(arm, "value")?)?;
            let expected = scope.parser.ty(schema, 0)?;
            if !functions::accepts(&expected, &RuntimeType::Record(typed.into())) {
                return Err(Error::InvalidArtifact);
            }
        }
        if !arms.insert(encode(arm).map_err(|_| Error::InvalidArtifact)?) {
            return Err(Error::InvalidArtifact);
        }
    }
    let mut failures = BTreeSet::new();
    for failure in array(field(target, "obstructionFailures")?)? {
        let failure = text(failure)?;
        if failure.is_empty() || !failures.insert(failure) {
            return Err(Error::InvalidArtifact);
        }
    }
    for (name, arm) in map(field(target, "obstructionArms")?)? {
        if !failures.remove(text(name)?)
            || !arms.remove(&encode(arm).map_err(|_| Error::InvalidArtifact)?)
        {
            return Err(Error::InvalidArtifact);
        }
    }
    if !arms.is_empty() || !failures.is_empty() {
        return Err(Error::InvalidArtifact);
    }
    scope.introduce(field(core, "binding")?)?;
    Ok(())
}
/// The `payloadSchema` of the exported obstruction that an arm's value
/// calls: the one obstruction whose member name is the callee's. The
/// providers also resolve the callee under the lawpack's alias first; at
/// runtime installation this match is the only resolution. The exports are
/// one lawpack's, so a member name names at most one obstruction, and an
/// ambiguous or missing one is refused.
fn payload_schema<'a>(exports: &'a Value, value: &Value) -> Result<&'a str, Error> {
    let member = |coordinate: &str| {
        coordinate
            .rsplit_once('.')
            .map(|(_, member)| member.to_owned())
    };
    let callee = member(text_field(value, "callee")?).ok_or(Error::InvalidArtifact)?;
    let mut matches = array(field(exports, "obstructions")?)?
        .iter()
        .filter(|item| {
            text_field(item, "coordinate").is_ok_and(|c| member(c).as_ref() == Some(&callee))
        });
    let obstruction = matches.next().ok_or(Error::InvalidArtifact)?;
    if matches.next().is_some() {
        return Err(Error::InvalidArtifact);
    }
    text_field(obstruction, "payloadSchema")
}
struct Scope<'a> {
    exports: &'a Value,
    inventory: BTreeMap<&'a str, &'a Value>,
    available: BTreeMap<&'a str, &'a Value>,
    used: BTreeSet<&'a str>,
    parser: Parser<'a>,
    remaining_references: usize,
    definitions: BTreeMap<String, functions::Definition<'a>>,
    helpers: BTreeMap<String, Helper>,
    schedule: functions::CostSchedule,
    /// Input constraints, which dominate the whole body.
    facts: Vec<&'a Value>,
    /// Earlier `let` bindings and their values, in body order. Their
    /// ceilings are carried into `caps` only when a judgment needs them.
    lets: Vec<(&'a Value, &'a Value, Option<Mark>)>,
    /// How many of `lets` have been carried into `caps`.
    carried: usize,
    /// Proven ceilings of earlier unsigned bindings.
    caps: functions::Caps<'a>,
    expressions: Vec<Expr>,
    predicates: Vec<Predicate>,
    /// Where the judgment records the typing certificate, if anywhere.
    recorder: Option<Rc<RefCell<Recorder>>>,
}
impl<'a> Scope<'a> {
    fn new(
        module: &'a Value,
        exports: &'a Value,
        locals: &'a [Value],
        input_type: &str,
        work: usize,
        recording: Recording<'_>,
        certified: Option<std::sync::Arc<BTreeMap<String, RuntimeType>>>,
    ) -> Result<Self, Error> {
        let mut parser = Parser {
            types: field(module, "types")?,
            coordinate: text_field(module, "coordinate")?,
            remaining: work,
            certified,
        };
        // Typing is schedule-independent; the executor meters the schedule.
        let recorder = recording.as_ref().map(|(recorder, _)| Rc::clone(recorder));
        let (helpers, schedule) =
            functions::decode_pure_recorded(module, exports, &mut parser, recorder.as_deref())?;
        if let Some((recorder, name)) = &recording {
            recorder.borrow_mut().begin_body(format!("intent:{name}"));
        }
        let definitions = functions::definitions(module, exports, parser.coordinate)?;
        let mut inventory = BTreeMap::new();
        for local in locals {
            functions::local(local)?;
            parser.ty(text_field(local, "type")?, 0)?;
            if inventory.insert(text_field(local, "id")?, local).is_some() {
                return Err(Error::InvalidArtifact);
            }
        }
        let input = *inventory.get("arg.0").ok_or(Error::InvalidArtifact)?;
        if text_field(input, "type")? != input_type {
            return Err(Error::InvalidArtifact);
        }
        Ok(Self {
            exports,
            inventory,
            available: BTreeMap::from([("arg.0", input)]),
            used: BTreeSet::from(["arg.0"]),
            parser,
            remaining_references: work,
            definitions,
            helpers,
            schedule,
            expressions: Vec::new(),
            predicates: Vec::new(),
            facts: Vec::new(),
            lets: Vec::new(),
            carried: 0,
            caps: functions::Caps::new(),
            recorder,
        })
    }
    fn claim(&mut self, reference: &Value) -> Result<&'a Value, Error> {
        let id = text_field(reference, "id")?;
        let declared = *self.inventory.get(id).ok_or(Error::InvalidArtifact)?;
        let id = text_field(declared, "id")?;
        if declared != reference || self.available.contains_key(id) || !self.used.insert(id) {
            return Err(Error::InvalidArtifact);
        }
        Ok(declared)
    }
    fn introduce(&mut self, reference: &Value) -> Result<(), Error> {
        let declared = self.claim(reference)?;
        self.available.insert(text_field(declared, "id")?, declared);
        Ok(())
    }
    fn expression(&mut self, value: &Value, binder: Option<&Value>) -> Result<(), Error> {
        self.parser.expr(value, 0)?;
        self.references(value, binder, 0)
    }
    /// Infers the runtime type of `value` and records its parsed expression.
    ///
    /// The judgment first runs with no facts and no carried ceilings. Only
    /// when that refuses does it carry the earlier ceilings and run again
    /// with the input constraints, so a node that needs no fact spends no
    /// proof budget on facts. Only when that also refuses does a last run
    /// read the predicates of enclosing `then` arms, so a node that needs no
    /// branch fact spends nothing on them.
    fn data_type(&mut self, value: &Value) -> Result<RuntimeType, Error> {
        let actual = self.judged(|scope, proof| {
            functions::infer(
                value,
                &scope.available,
                proof,
                &scope.definitions,
                true,
                &mut scope.parser,
                0,
            )
        })?;
        self.expressions.push(self.parser.expr(value, 0)?);
        Ok(actual)
    }
    /// Runs `judge` without facts, then, after a refusal, with the carried
    /// ceilings and input constraints, then, after another refusal, with the
    /// branch facts as well. An earlier attempt never reads what a later one
    /// adds.
    fn judged<T>(
        &mut self,
        judge: impl Fn(&mut Self, functions::Proof<'_, '_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let recorder = self.recorder.clone();
        let recorder = recorder.as_deref();
        // A refused attempt leaves no records; only the accepted one counts.
        let attempt = |scope: &mut Self, proof: functions::Proof<'_, '_>| {
            let mark = recorder.map(|r| r.borrow().mark());
            let judged = judge(scope, proof.recording(recorder));
            if let (Err(_), Some(r), Some(mark)) = (&judged, recorder, mark) {
                r.borrow_mut().rollback(mark);
            }
            judged
        };
        if recorder.is_some_and(|r| r.borrow().is_checking()) {
            // Checking: one attempt, with everything visible here; each
            // obligation reads only the witness the certificate cites.
            self.carry_ceilings()?;
            let (caps, facts) = (self.caps.clone(), self.facts.clone());
            return attempt(self, functions::Proof::with_branch_facts(&caps, &facts));
        }
        let none = functions::Caps::new();
        let facts = match attempt(self, functions::Proof::new(&none, &[])) {
            Err(Error::UnsupportedProgram) if !self.facts.is_empty() || !self.lets.is_empty() => {
                self.carry_ceilings()?;
                let (caps, facts) = (self.caps.clone(), self.facts.clone());
                match attempt(self, functions::Proof::new(&caps, &facts)) {
                    Err(Error::UnsupportedProgram) => Some((caps, facts)),
                    judged => return judged,
                }
            }
            Err(Error::UnsupportedProgram) => None,
            judged => return judged,
        };
        let (caps, facts) = facts.unwrap_or_default();
        attempt(self, functions::Proof::with_branch_facts(&caps, &facts))
    }
    /// Carries the ceilings of the `let` bindings not yet carried, in body
    /// order. An unsigned binding whose value is proven below its width
    /// carries that ceiling to later nodes. Local identities are unique and
    /// immutable, so the cap names exactly the bound value.
    fn carry_ceilings(&mut self) -> Result<(), Error> {
        while let Some(&(binding, value, node)) = self.lets.get(self.carried) {
            self.carried += 1;
            let RuntimeType::Unsigned(max) = self.parser.ty(text_field(binding, "type")?, 0)?
            else {
                continue;
            };
            if let (Some(recorder), Some(node)) = (
                self.recorder.clone().filter(|r| r.borrow().is_checking()),
                node,
            ) {
                if let Some(cap) = functions::check_carried(
                    value,
                    node,
                    max,
                    &self.caps,
                    &self.facts,
                    &recorder,
                    &mut self.parser,
                )? {
                    self.caps.insert(text_field(binding, "id")?, cap);
                }
                continue;
            }
            let cap = functions::unsigned_ceiling(
                value,
                max,
                &self.caps,
                &self.facts,
                &mut self.parser,
                0,
            )?;
            if cap < max {
                self.caps.insert(text_field(binding, "id")?, cap);
                if let (Some(recorder), Some(node)) = (&self.recorder, node) {
                    let witness = functions::bound_witness(value, cap, &self.facts, &self.parser)?
                        .map(crate::certificate::Witness::Fact);
                    recorder.borrow_mut().carried(node, cap, witness);
                }
            }
        }
        Ok(())
    }
    fn typed_expression(&mut self, value: &Value, expected: &str) -> Result<(), Error> {
        self.expression(value, None)?;
        let actual = self.data_type(value)?;
        let expected = self.parser.ty(expected, 0)?;
        if !functions::accepts(&expected, &actual) {
            return Err(Error::InvalidArtifact);
        }
        Ok(())
    }
    /// Checks `value` as a predicate, records its parsed form and claims the
    /// references it reads. As in `data_type`, the facts and carried ceilings
    /// are used only when the judgment without them refuses.
    fn predicate(&mut self, value: &Value) -> Result<(), Error> {
        self.judged(|scope, proof| {
            functions::check_predicate(
                value,
                &scope.available,
                proof,
                &scope.definitions,
                true,
                &mut scope.parser,
                0,
            )
        })?;
        self.predicates.push(self.parser.predicate(value, 0)?);
        self.references(value, None, 0)
    }
    fn references(
        &mut self,
        value: &Value,
        binder: Option<&Value>,
        depth: usize,
    ) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        self.remaining_references = self
            .remaining_references
            .checked_sub(1)
            .ok_or(Error::UnsupportedProgram)?;
        match value {
            Value::Map(fields) => {
                if text_field(value, "kind") == Ok("local") {
                    let reference = field(value, "ref")?;
                    let id = text_field(reference, "id")?;
                    let declared = binder
                        .filter(|binder| text_field(binder, "id") == Ok(id))
                        .or_else(|| self.available.get(id).copied());
                    if declared != Some(reference) {
                        return Err(Error::InvalidArtifact);
                    }
                }
                for (_, value) in fields {
                    self.references(value, binder, depth + 1)?;
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.references(value, binder, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod helper_tests {
    use super::*;
    use crate::certificate::HELPER_COMPARISONS;

    fn compare(count: usize, reverse: bool) -> Result<usize, Error> {
        let helpers: BTreeMap<_, _> = (0..count)
            .map(|i| {
                (
                    format!("helper{i}"),
                    Helper {
                        source_owned: true,
                        fold_capability: false,
                        params: vec![],
                        bindings: vec![],
                        result: Expr::Constant(Value::Bool(true), None),
                        ty: RuntimeType::Bool,
                    },
                )
            })
            .collect();
        let mut recorder = Recorder::default();
        let ty = recorder.intern(&RuntimeType::Bool);
        let mut rows: Vec<_> = helpers
            .keys()
            .map(|name| (name.clone(), vec![], ty))
            .collect();
        if reverse {
            rows.reverse();
        }
        let bytes = encode(&recorder.finish(vec![], rows)).map_err(|_| Error::InvalidArtifact)?;
        let checker = Recorder::checking(&bytes)?;
        HELPER_COMPARISONS.set(0);
        check_helpers(&checker, &helpers)?;
        Ok(HELPER_COMPARISONS.get())
    }

    #[test]
    fn one_name_comparison_per_helper() {
        assert_eq!([compare(16, false), compare(32, false)], [Ok(16), Ok(32)]);
    }

    #[test]
    fn reordered_helper_rows_are_invalid() {
        assert_eq!(compare(2, true), Err(Error::InvalidArtifact));
    }
}
