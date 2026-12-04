// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The `edict.core-cost` judgment of a module's source functions and
//! intents: inventory authority, eliminate dependency leaves, then audit
//! ordered lexical frames and conservative whole-operation charges.
//!
//! It moved here from Echo's provider verifier (flyingrobots/echo#1331) so
//! the verifier computes the static allocation bound in bytes
//! ([`allocation_bound`]) with the same walk, as [`crate::certified_bound`]
//! does for `U`; runtime installation is to call it too
//! (flyingrobots/echo#1325).
//! The provider lowerer keeps its own copy, held equal to this one by a test
//! (flyingrobots/echo#1332). A branch arm's statement result (Core's
//! `null`) costs nothing: the runtime drops it when it decodes the arm
//! (ruling on flyingrobots/echo#1326).
#[cfg(test)]
mod branch_fact_tests;
mod byte_at;
#[cfg(test)]
mod byte_at_tests;
#[cfg(test)]
mod byte_literals_tests;
#[cfg(test)]
mod bytes_not_equal_tests;
#[cfg(test)]
mod checked_integer_tests;
mod effect_block;
mod effect_intent;
mod failure_sets;
mod fold;
#[cfg(test)]
mod fold_tests;
#[cfg(test)]
mod function_precondition_tests;
mod function_preconditions;
mod identity;
mod integer_operations;
mod list_operations;
#[cfg(test)]
mod list_tests;
mod matches;
mod option_operations;
#[cfg(test)]
mod option_value_tests;
mod order;
mod ordered_records;
mod read_charge;
pub mod record_type;
mod shared_charge;
#[cfg(test)]
mod shared_reads_tests;
mod types;
#[cfg(test)]
mod u8_literals_tests;
mod unsigned_addition;
#[cfg(test)]
mod variant_tests;
mod variants;
#[cfg(test)]
mod work_budget_tests;
use crate::refusal_reason::{RefusalReason as R, Trail};
use echo_edict_canonical::CanonicalValueV1 as Value;
pub use effect_intent::{judge as judge_effect_intent, EffectSite};
use std::collections::{BTreeMap, BTreeSet};
/// The lowerer records the typing certificate under the same work limit.
pub use types::PROOF_WORK;
use types::{Charge, Schema, Types};
type Check<T> = Result<T, ()>;

struct Definition<'a> {
    source: bool,
    params: &'a [Value],
    /// Static preconditions over `params`; empty for imported helpers and
    /// for source functions without them.
    preconditions: &'a [Value],
    body: &'a Value,
    parameter_types: Vec<Schema>,
    result: Schema,
}
#[derive(Clone, Copy)]
struct Summary {
    charge: Charge,
    height: usize,
}
struct Expression {
    schema: Schema,
    charge: Charge,
    height: usize,
}
/// An `if` or `match` arm, or a helper binding or result. A `fail` has no
/// schema of its own: it returns no value, and its context types it.
struct Arm {
    schema: Option<Schema>,
    charge: Charge,
    height: usize,
}
struct Frame<'a> {
    declared: BTreeMap<&'a str, &'a Value>,
    values: BTreeMap<&'a str, (&'a Value, Schema)>,
}
impl<'a> Frame<'a> {
    fn new(
        declarations: impl IntoIterator<Item = &'a Value>,
        types: &mut Types<'_>,
    ) -> Check<Self> {
        let mut declared = BTreeMap::new();
        for local in declarations {
            types.local(local)?;
            if declared.insert(string(get(local, "id")?)?, local).is_some() {
                return Err(());
            }
        }
        Ok(Self {
            declared,
            values: BTreeMap::new(),
        })
    }
    fn define(&mut self, local: &'a Value, schema: Schema) -> Check<()> {
        let id = string(get(local, "id")?)?;
        if self.declared.get(id).copied() != Some(local)
            || self.values.insert(id, (local, schema)).is_some()
        {
            return Err(());
        }
        Ok(())
    }
    fn complete(&self) -> Check<()> {
        if self.values.len() == self.declared.len() {
            Ok(())
        } else {
            Err(())
        }
    }
}

/// A graph-read declaration: the record both the bounded-read and the
/// authored-effect configurations carry (echo#982).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphReads<'a> {
    /// Bucket edges one evaluation may inspect, matching or not.
    pub max_edge_scans: u64,
    /// Module-local name of the source helper deciding each closure child.
    pub selector: Option<&'a str>,
}

/// The value of `key` in the canonical map `value`, if it is one.
fn map_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Map(entries) => entries.iter().find_map(|(name, value)| {
            matches!(name, Value::Text(name) if name == key).then_some(value)
        }),
        _ => None,
    }
}

/// Audits the module's source functions and, where the module needs one,
/// each intent's whole-intent charge. `edge_scans` is the declared
/// per-evaluation graph scan allowance; zero when the module declares no
/// graph reads.
///
/// # Errors
/// `()` when a source function or an intent is outside the checked profile.
#[allow(clippy::result_unit_err, reason = "The verifier names the refusal.")]
pub fn audit(core: &Value, exports: &Value, read: bool, edge_scans: u64) -> Check<()> {
    each_intent(core, exports, edge_scans, |checker, intent| {
        checker.intent(intent, read)
    })
}
/// The conservative `(ticks, bytes)` charge of each read intent, for
/// measuring it at runtime in the verifier's soundness tests.
///
/// # Errors
/// `()` when the module is outside the checked profile.
#[doc(hidden)]
#[allow(clippy::result_unit_err, reason = "Test support.")]
pub fn read_intent_charges(
    core: &Value,
    exports: &Value,
    edge_scans: u64,
) -> Check<Vec<(u128, u128)>> {
    let mut charges = Vec::new();
    each_intent(core, exports, edge_scans, |checker, intent| {
        let charge = checker.intent_charge(intent, true)?.0;
        charges.push((charge.ticks, charge.storage));
        Ok(())
    })?;
    Ok(charges)
}
/// Audits every helper, then hands each intent that needs a whole-intent
/// judgment to `judge`.
fn each_intent<'a>(
    core: &'a Value,
    exports: &'a Value,
    edge_scans: u64,
    mut judge: impl for<'b> FnMut(&mut Checker<'a, 'b>, &'a Value) -> Check<()>,
) -> Check<()> {
    let mut types = Types::new(core);
    let (definitions, summaries) = prepare(
        core,
        exports,
        &mut types,
        edge_scans,
        false,
        &mut Trail::new(),
    )?;
    let mut checker = Checker {
        types: &mut types,
        definitions: &definitions,
        summaries: &summaries,
        proven: Vec::new(),
        branch: Vec::new(),
        path: Vec::new(),
        bound: Vec::new(),
        proven_sum: None,
        edge_scans,
        identity: false,
    };
    // A graph read always needs its whole-intent charge judged, and so does
    // every intent under the shared-read schedule.
    if !checker.types.shared
        && map_field(core, "functions").is_none()
        && !unsigned_addition::present(core)?
        && edge_scans == 0
    {
        return Ok(());
    }
    for (_, intent) in members(get(core, "intents")?)? {
        judge(&mut checker, intent)?;
    }
    Ok(())
}
/// Inventories every helper and summarizes each one after its dependencies.
type Prepared<'a> = (BTreeMap<String, Definition<'a>>, BTreeMap<String, Summary>);
fn prepare<'a>(
    core: &'a Value,
    exports: &'a Value,
    types: &mut Types<'a>,
    edge_scans: u64,
    identity_admitted: bool,
    trail: &mut Trail,
) -> Check<Prepared<'a>> {
    // Declared failure sets, `fail` and `attempt` across the whole module.
    trail.at(R::FailureSets, &["core"]);
    let coordinate = map_field(core, "coordinate").map_or(Ok(""), string)?;
    failure_sets::judge(core, exports, coordinate)?;
    trail.at(R::HelperInventory, &["exports", "pureFunctions"]);
    let definitions = inventory(core, exports, types, trail)?;
    // Imported helpers have no shared-read rule, so the schedule refuses a
    // module that imports one, called or not, exactly as the runtime does.
    if types.shared && definitions.values().any(|definition| !definition.source) {
        trail.at(R::HelperInventory, &["exports", "pureFunctions"]);
        return Err(());
    }
    let mut pending = BTreeMap::new();
    let mut callers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let origins = definitions
        .iter()
        .map(|(name, definition)| {
            (
                name.as_str(),
                helper_origin(core, exports, name, definition.source),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mark = |trail: &mut Trail, name: &str| {
        let origin = origins.get(name).map_or_else(
            || vec!["functions".to_owned(), name.to_owned()],
            Clone::clone,
        );
        trail.at(
            R::HelperFunction,
            &origin.iter().map(String::as_str).collect::<Vec<_>>(),
        );
    };
    for (name, definition) in &definitions {
        mark(trail, name);
        let mut edges = BTreeSet::new();
        let mut expressions = Vec::new();
        for binding in sequence(get(definition.body, "bindings")?)? {
            expressions.push((get(binding, "value")?, 0));
        }
        expressions.push((get(definition.body, "result")?, 0));
        while let Some((expression, depth)) = expressions.pop() {
            types.step(depth)?;
            match string(get(expression, "kind")?)? {
                "const" | "local" | "fail" => {}
                "field" => expressions.push((get(expression, "base")?, depth + 1)),
                "variant" => {
                    if let Some(payload) = map_field(expression, "payload") {
                        expressions.push((payload, depth + 1));
                    }
                }
                "match" => {
                    expressions.push((get(expression, "scrutinee")?, depth + 1));
                    for arm in sequence(get(expression, "arms")?)? {
                        types.step(depth + 1)?;
                        expressions.push((get(arm, "body")?, depth + 1));
                    }
                }
                "list" => {
                    for value in sequence(get(expression, "values")?)? {
                        expressions.push((value, depth + 1));
                    }
                }
                "record" => {
                    for (_, value) in members(get(expression, "fields")?)? {
                        expressions.push((value, depth + 1));
                    }
                }
                "orderedRecord" => {
                    for entry in sequence(get(expression, "fields")?)? {
                        expressions.push((get(entry, "value")?, depth + 1));
                    }
                }
                "if" => {
                    let predicate = get(expression, "predicate")?;
                    predicate_expressions(predicate, depth + 1, types, &mut expressions)?;
                    expressions.push((get(expression, "then")?, depth + 1));
                    expressions.push((get(expression, "else")?, depth + 1));
                }
                "fold" => {
                    let callee = string(get(expression, "step")?)?;
                    if !definition.source || !definitions.get(callee).is_some_and(|f| f.source) {
                        return Err(());
                    }
                    edges.insert(callee);
                    expressions.push((get(expression, "initial")?, depth + 1));
                }
                "call" => {
                    let callee = string(get(expression, "callee")?)?;
                    if let Some(target) = definitions.get(callee) {
                        if !definition.source && target.source {
                            return Err(());
                        }
                        edges.insert(callee);
                    } else if identity_admitted && identity::is_identity(callee) {
                        // A pinned identity constructor is an intrinsic here
                        // exactly as in an intent body; its arguments and
                        // charge are judged with the helper's summary.
                    } else if ![
                        "core.bytes.count",
                        "core.bytes.at",
                        "core.bytes.isUtf8",
                        "core.bytes.length",
                        "core.bytes.concat",
                        "core.bytes.slice",
                        "core.integer.subtract",
                        "core.integer.add",
                        "core.list.length",
                        "core.list.at",
                        "core.list.append",
                        "core.list.concat",
                        "core.option.some",
                        "core.option.none",
                        "core.option.isSome",
                        "core.option.default",
                        "core.option.unwrap",
                        "core.integer.checkedAdd",
                        "core.integer.checkedSub",
                        "core.integer.checkedMul",
                        "core.integer.checkedDiv",
                        "core.integer.checkedRem",
                        "core.integer.min",
                        "core.integer.max",
                    ]
                    .contains(&callee)
                    {
                        return Err(());
                    }
                    for argument in sequence(get(expression, "args")?)? {
                        expressions.push((argument, depth + 1));
                    }
                }
                _ => return Err(()),
            }
        }
        pending.insert(name.as_str(), edges.len());
        for edge in edges {
            callers.entry(edge).or_default().push(name);
        }
    }
    let summaries = summarize(
        &definitions,
        types,
        (pending, &callers),
        edge_scans,
        identity_admitted,
        &mut |name| mark(trail, name),
    )?;
    trail.at(R::HelperInventory, &["core", "functions"]);
    if summaries.len() != definitions.len() {
        return Err(());
    }
    trail.at(R::HelperPreconditions, &["core"]);
    preconditions_are_typed(&definitions, &summaries, types, identity_admitted)?;
    // Every call to a precondition-bearing function proves its preconditions
    // from the facts that dominate it, wherever it is in the module.
    let contracts = definitions
        .iter()
        .filter(|(_, definition)| !definition.preconditions.is_empty())
        .map(|(name, definition)| {
            (
                name.clone(),
                function_preconditions::Contract {
                    params: definition.params,
                    preconditions: definition.preconditions,
                },
            )
        })
        .collect();
    function_preconditions::check_calls(core, &contracts).map_err(|_| ())?;
    Ok((definitions, summaries))
}
/// Each precondition is a typed predicate over its function's parameters
/// alone, judged assuming the ones before it, after every summary exists so
/// that an imported call in one is judged like any other. Preconditions are
/// never evaluated, so they add no charge.
fn preconditions_are_typed<'a>(
    definitions: &BTreeMap<String, Definition<'a>>,
    summaries: &BTreeMap<String, Summary>,
    types: &mut Types<'a>,
    identity_admitted: bool,
) -> Check<()> {
    for definition in definitions.values() {
        if definition.preconditions.is_empty() {
            continue;
        }
        let mut frame = Frame::new(definition.params, types)?;
        for (local, schema) in definition.params.iter().zip(&definition.parameter_types) {
            frame.define(local, types.copy_type(schema)?)?;
        }
        let mut checker = Checker {
            types: &mut *types,
            definitions,
            summaries,
            proven: Vec::new(),
            branch: Vec::new(),
            path: Vec::new(),
            bound: Vec::new(),
            proven_sum: None,
            edge_scans: 0,
            identity: identity_admitted,
        };
        for precondition in definition.preconditions {
            checker.predicate(precondition, &frame, 0)?;
            checker.proven.push(precondition);
        }
    }
    Ok(())
}
/// Where a helper is declared, for refusal paths: a source function under
/// `/core/functions/<name>`, an imported one at its index in
/// `/exports/pureFunctions`. `name` is the qualified lookup name.
fn helper_origin(core: &Value, exports: &Value, name: &str, source: bool) -> Vec<String> {
    if source {
        let local = match map_field(core, "coordinate") {
            Some(Value::Text(coordinate)) => name
                .strip_prefix(coordinate.as_str())
                .and_then(|rest| rest.strip_prefix('.'))
                .unwrap_or(name),
            _ => name,
        };
        return vec!["core".to_owned(), "functions".to_owned(), local.to_owned()];
    }
    let index = match map_field(exports, "pureFunctions") {
        Some(Value::Array(items)) => items.iter().position(
            |item| matches!(map_field(item, "coordinate"), Some(Value::Text(c)) if c == name),
        ),
        _ => None,
    };
    index.map_or_else(
        || vec!["functions".to_owned(), name.to_owned()],
        |index| {
            vec![
                "exports".to_owned(),
                "pureFunctions".to_owned(),
                index.to_string(),
            ]
        },
    )
}
/// Summarizes every helper after its dependencies, so callers see complete
/// summaries. No native recursion crosses a function edge.
fn summarize<'a, 'n>(
    definitions: &BTreeMap<String, Definition<'a>>,
    types: &mut Types<'a>,
    (mut pending, callers): (BTreeMap<&'n str, usize>, &BTreeMap<&'n str, Vec<&'n str>>),
    edge_scans: u64,
    identity_admitted: bool,
    mark: &mut dyn FnMut(&str),
) -> Check<BTreeMap<String, Summary>> {
    let mut ready: BTreeSet<&'n str> = pending
        .iter()
        .filter_map(|(name, degree)| (*degree == 0).then_some(*name))
        .collect();
    let mut summaries = BTreeMap::new();
    // Dependencies receive their own complete summary before any caller can
    // use it, in either name order.
    while let Some(name) = ready.pop_first() {
        mark(name);
        types.step(0)?;
        let definition = definitions.get(name).ok_or(())?;
        let summary = Checker {
            types: &mut *types,
            definitions,
            summaries: &summaries,
            proven: Vec::new(),
            branch: Vec::new(),
            path: Vec::new(),
            bound: Vec::new(),
            proven_sum: None,
            edge_scans,
            identity: identity_admitted,
        }
        .function(definition)?;
        if summary.height + 1 > 64 {
            return Err(());
        }
        summaries.insert(name.to_owned(), summary);
        if let Some(users) = callers.get(name) {
            for user in users {
                let degree = pending.get_mut(user).ok_or(())?;
                *degree = degree.checked_sub(1).ok_or(())?;
                if *degree == 0 {
                    ready.insert(user);
                }
            }
        }
    }
    Ok(summaries)
}
fn inventory<'a>(
    core: &'a Value,
    exports: &'a Value,
    types: &mut Types<'_>,
    trail: &mut Trail,
) -> Check<BTreeMap<String, Definition<'a>>> {
    let mut definitions = BTreeMap::new();
    let imported_functions = map_field(exports, "pureFunctions")
        .map(sequence)
        .transpose()?
        .unwrap_or(&[]);
    for export in imported_functions {
        if string(get(export, "source")?)? != "edict" {
            return Err(());
        }
        let implementation = get(export, "body")?;
        let body = get(implementation, "body")?;
        for (value, key) in [
            (export, "parameterTypes"),
            (export, "typeParameters"),
            (implementation, "params"),
            (body, "locals"),
            (body, "bindings"),
        ] {
            if !sequence(get(value, key)?)?.is_empty() {
                return Err(());
            }
        }
        exact(body, &["locals", "bindings", "result"])?;
        let name = string(get(export, "coordinate")?)?;
        if name.starts_with("core.")
            || definitions
                .insert(
                    name.to_owned(),
                    Definition {
                        source: false,
                        params: sequence(get(implementation, "params")?)?,
                        preconditions: &[],
                        body,
                        parameter_types: vec![],
                        result: types.resolve(string(get(export, "returnType")?)?, 0)?,
                    },
                )
                .is_some()
        {
            return Err(());
        }
    }
    // Exported effects own their coordinates even when no source body calls them.
    // This exclusion does not add effects to the pure-call inventory.
    let effect_names = sequence(get(exports, "effects")?)?
        .iter()
        .map(|effect| string(get(effect, "coordinate")?))
        .collect::<Check<BTreeSet<_>>>()?;
    trail.at(R::HelperInventory, &["core", "functions"]);
    let source_functions = map_field(core, "functions")
        .map(members)
        .transpose()?
        .unwrap_or(&[]);
    for (name, definition) in source_functions {
        types.step(0)?;
        let name = string(name)?;
        if !name.bytes().enumerate().all(|(index, byte)| {
            byte == b'_' || byte.is_ascii_alphabetic() || (index > 0 && byte.is_ascii_digit())
        }) || map_field(get(core, "types")?, name).is_some()
            || map_field(get(core, "intents")?, name).is_some()
        {
            return Err(());
        }
        let coordinate = string(get(core, "coordinate")?)?;
        let preconditions =
            function_preconditions::declared(definition, coordinate, get(core, "functions")?)
                .map_err(|_| ())?;
        let body = get(definition, "body")?;
        exact(body, &["locals", "bindings", "result"])?;
        let params = sequence(get(definition, "params")?)?;
        let mut parameter_types = Vec::new();
        for parameter in params {
            parameter_types.push(types.local(parameter)?);
        }
        let name = format!("{coordinate}.{name}");
        if name.starts_with("core.")
            || effect_names.contains(name.as_str())
            || definitions
                .insert(
                    name,
                    Definition {
                        source: true,
                        params,
                        preconditions,
                        body,
                        parameter_types,
                        result: types.resolve(string(get(definition, "returnType")?)?, 0)?,
                    },
                )
                .is_some()
        {
            return Err(());
        }
    }
    Ok(definitions)
}

struct Checker<'a, 'b> {
    types: &'b mut Types<'a>,
    definitions: &'b BTreeMap<String, Definition<'a>>,
    summaries: &'b BTreeMap<String, Summary>,
    proven: Vec<&'a Value>,
    /// Predicates of the enclosing `if`s whose `then` arm is being judged,
    /// outermost first. A range proof reads them only when it is refused
    /// without them.
    branch: Vec<&'a Value>,
    path: Vec<(&'a Value, bool)>,
    /// Proven caps of earlier unsigned let bindings in the current body.
    bound: Vec<(&'a Value, u64)>,
    /// The refined cap of the addition `expression` last proved, keyed by the
    /// node's address, so the binding that holds it reuses the proof.
    proven_sum: Option<(usize, u64)>,
    /// Declared graph scan allowance charged by every graph read.
    edge_scans: u64,
    /// Whether the pinned `echo.dpo@2` catalog was bound to Echo's exact
    /// identity contracts; only then are identity calls admitted.
    identity: bool,
}
impl<'a> Checker<'a, '_> {
    /// An unsigned binding carries its proven cap to later evaluation in the
    /// same body. Local identities are unique and immutable.
    fn record_bound(&mut self, local: &'a Value, value: &Value, schema: &Schema) -> Check<()> {
        let Schema::Word(max) = schema else {
            return Ok(());
        };
        if !matches!(*max, 4_294_967_295 | 18_446_744_073_709_551_615) {
            return Ok(());
        }
        // `expression` already proved this addition and computed its cap.
        if let Some((node, cap)) = self.proven_sum.take() {
            if node == std::ptr::from_ref(value).addr() {
                if cap < *max {
                    self.bound.push((local, cap));
                }
                return Ok(());
            }
        }
        let cap =
            unsigned_addition::ceiling_of(value, *max, &self.proven, &self.bound, self.types)?;
        if cap < *max {
            self.bound.push((local, cap));
        }
        Ok(())
    }
    /// The dominating facts followed by the `then`-arm predicates.
    fn with_branch(&self) -> Vec<&'a Value> {
        self.proven.iter().chain(&self.branch).copied().collect()
    }
    fn function(&mut self, definition: &Definition<'a>) -> Check<Summary> {
        let declarations = sequence(get(definition.body, "locals")?)?;
        let mut frame = Frame::new(definition.params.iter().chain(declarations), self.types)?;
        let mut height = definition.result.measure()?.height;
        for (local, schema) in definition.params.iter().zip(&definition.parameter_types) {
            height = height.max(schema.measure()?.height);
            frame.define(local, self.types.copy_type(schema)?)?;
        }
        // The body may assume its preconditions: every call re-proves them,
        // and `preconditions_are_typed` judges them.
        self.proven.extend(definition.preconditions);
        let mut charge = Charge::default();
        for binding in sequence(get(definition.body, "bindings")?)? {
            exact(binding, &["kind", "binding", "value"])?;
            if string(get(binding, "kind")?)? != "let" {
                return Err(());
            }
            let local = get(binding, "binding")?;
            let declared = self.types.local(local)?;
            let value = self.declared_arm(get(binding, "value")?, &frame, &declared)?;
            if !value
                .schema
                .as_ref()
                .is_none_or(|schema| declared.encloses(schema))
            {
                return Err(());
            }
            self.record_bound(local, get(binding, "value")?, &declared)?;
            let size = declared.measure()?;
            charge.append(value.charge)?;
            charge.append(Charge {
                ticks: size.checks,
                storage: 0,
            })?;
            height = height.max(value.height).max(size.height);
            frame.define(local, declared)?;
        }
        frame.complete()?;
        let value =
            self.declared_arm(get(definition.body, "result")?, &frame, &definition.result)?;
        if !value
            .schema
            .as_ref()
            .is_none_or(|schema| definition.result.encloses(schema))
        {
            return Err(());
        }
        charge.append(value.charge)?;
        charge.append(Charge {
            ticks: definition.result.measure()?.checks,
            storage: 0,
        })?;
        Ok(Summary {
            charge,
            height: height.max(value.height),
        })
    }
    /// Audits an arm, binding or result that may be a `fail`, which costs its
    /// one evaluation tick and returns nothing.
    fn arm(&mut self, value: &'a Value, frame: &Frame<'a>, depth: usize) -> Check<Arm> {
        if string(get(value, "kind")?)? == "fail" {
            self.types.step(depth)?;
            exact(value, &["kind", "failure"])?;
            string(get(value, "failure")?)?;
            return Ok(Arm {
                schema: None,
                charge: Charge {
                    ticks: 1,
                    storage: 0,
                },
                height: 0,
            });
        }
        let value = self.expression(value, frame, depth)?;
        Ok(Arm {
            schema: Some(value.schema),
            charge: value.charge,
            height: value.height,
        })
    }
    fn expression(
        &mut self,
        value: &'a Value,
        frame: &Frame<'a>,
        depth: usize,
    ) -> Check<Expression> {
        let audited = self.audited_expression(value, frame, depth)?;
        if self.types.shared {
            self.types
                .audited
                .insert(std::ptr::from_ref(value).addr(), audited.schema.clone());
        }
        Ok(audited)
    }
    fn audited_expression(
        &mut self,
        value: &'a Value,
        frame: &Frame<'a>,
        depth: usize,
    ) -> Check<Expression> {
        self.types.step(depth)?;
        let mut charge = Charge {
            ticks: 1,
            storage: 0,
        };
        let mut height = 0;
        let schema = match string(get(value, "kind")?)? {
            "fold" => return self.state_fold(value, frame, depth),
            "match" => return self.audit_match(value, frame, depth),
            "orderedRecord" => return self.ordered_record(value, frame, depth, None),
            "variant" => return self.variant_constructor(value, frame, depth),
            "const" => {
                exact(value, &["kind", "value"])?;
                let literal = get(value, "value")?;
                if string(get(literal, "kind")?)? == "bytes" {
                    exact(literal, &["kind", "value"])?;
                    let Value::Bytes(octets) = get(literal, "value")? else {
                        return Err(());
                    };
                    let size = u64::try_from(octets.len()).map_err(|_| ())?;
                    charge.append(Charge {
                        ticks: 1,
                        storage: u128::from(size) + 64,
                    })?;
                    return Ok(Expression {
                        schema: Schema::Blob {
                            low: size,
                            high: size,
                        },
                        charge,
                        height: 0,
                    });
                }
                if string(get(literal, "kind")?)? == "bool" {
                    exact(literal, &["kind", "value"])?;
                    if !matches!(get(literal, "value")?, Value::Bool(_)) {
                        return Err(());
                    }
                    charge.append(Charge {
                        ticks: 1,
                        storage: 64,
                    })?;
                    return Ok(Expression {
                        schema: Schema::Truth,
                        charge,
                        height: 0,
                    });
                }
                exact(literal, &["kind", "value", "width"])?;
                let width = string(get(literal, "width")?)?;
                if string(get(literal, "kind")?)? != "int" || !["U8", "U32", "U64"].contains(&width)
                {
                    return Err(());
                }
                let Schema::Word(max) = self.types.resolve(width, 0)? else {
                    return Err(());
                };
                if unsigned(get(literal, "value")?)? > max {
                    return Err(());
                }
                charge.append(Charge {
                    ticks: 1,
                    storage: 64,
                })?;
                Schema::Word(max)
            }
            "local" => {
                exact(value, &["kind", "ref"])?;
                let local = get(value, "ref")?;
                let (declared, schema) = frame.values.get(string(get(local, "id")?)?).ok_or(())?;
                if *declared != local {
                    return Err(());
                }
                charge.append(schema.measure()?.copy)?;
                self.types.copy_type(schema)?
            }
            "field" => {
                exact(value, &["kind", "base", "field"])?;
                let base = self.expression(get(value, "base")?, frame, depth + 1)?;
                charge.append(base.charge)?;
                height = base.height + 1;
                let Schema::Fields(mut fields) = base.schema else {
                    return Err(());
                };
                fields.remove(string(get(value, "field")?)?).ok_or(())?
            }
            "list" => {
                exact(value, &["kind", "values"])?;
                let values = sequence(get(value, "values")?)?;
                charge.storage = 64;
                let mut element: Option<Box<Schema>> = None;
                for value in values {
                    let next = self.expression(value, frame, depth + 1)?;
                    charge.append(next.charge)?;
                    height = height.max(next.height + 1);
                    element = Some(Box::new(match element {
                        Some(previous) => previous.choice(next.schema)?,
                        None => next.schema,
                    }));
                }
                Schema::Sequence {
                    element,
                    bound: u64::try_from(values.len()).map_err(|_| ())?,
                }
            }

            "record" => {
                exact(value, &["kind", "fields"])?;
                charge.storage = 64;
                let mut fields = BTreeMap::new();
                for (name, child) in members(get(value, "fields")?)? {
                    let name = string(name)?;
                    let child = self.expression(child, frame, depth + 1)?;
                    height = height.max(child.height + 1);
                    charge.append(child.charge)?;
                    charge.append(Charge {
                        ticks: 0,
                        storage: 64 + name.len() as u128,
                    })?;
                    if fields.insert(name.to_owned(), child.schema).is_some() {
                        return Err(());
                    }
                }
                Schema::Fields(fields)
            }
            "if" => {
                exact(value, &["kind", "predicate", "then", "else"])?;
                let (predicate, predicate_height) =
                    self.predicate(get(value, "predicate")?, frame, depth + 1)?;
                let boundary = self.path.len();
                self.path.push((get(value, "predicate")?, true));
                // As in Edict, the predicate is a fact inside the `then` arm.
                let branch = self.branch.len();
                self.branch.push(get(value, "predicate")?);
                let yes = self.arm(get(value, "then")?, frame, depth + 1)?;
                self.branch.truncate(branch);
                self.path.truncate(boundary);
                self.path.push((get(value, "predicate")?, false));
                let no = self.arm(get(value, "else")?, frame, depth + 1)?;
                self.path.truncate(boundary);
                height = predicate_height.max(yes.height).max(no.height) + 1;
                charge.append(predicate)?;
                charge.append(Charge::choice(yes.charge, no.charge))?;
                match (yes.schema, no.schema) {
                    (Some(yes), Some(no)) => yes.choice(no)?,
                    (Some(only), None) | (None, Some(only)) => only,
                    (None, None) => return Err(()),
                }
            }
            "call" => {
                exact(value, &["kind", "callee", "args", "typeArgs"])?;
                let name = string(get(value, "callee")?)?;
                let arguments = sequence(get(value, "args")?)?;
                let types = sequence(get(value, "typeArgs")?)?;
                let mut argument_schemas = Vec::new();
                for argument in checked_arguments(name, arguments)? {
                    let argument = self.expression(argument, frame, depth + 1)?;
                    charge.append(argument.charge)?;
                    height = height.max(argument.height + 1);
                    argument_schemas.push(argument.schema);
                }
                if let Some(definition) = self.definitions.get(name) {
                    if !types.is_empty() || arguments.len() != definition.parameter_types.len() {
                        return Err(());
                    }
                    for (expected, actual) in
                        definition.parameter_types.iter().zip(&argument_schemas)
                    {
                        if !expected.encloses(actual) {
                            return Err(());
                        }
                        let size = expected.measure()?;
                        charge.append(Charge {
                            ticks: size.checks,
                            storage: 0,
                        })?;
                        height = height.max(size.height + 1);
                    }
                    let summary = self.summaries.get(name).ok_or(())?;
                    charge.append(summary.charge)?;
                    height = height.max(summary.height + 1);
                    self.types.copy_type(&definition.result)?
                } else {
                    let mut declared = Vec::new();
                    for coordinate in types {
                        declared.push(self.types.resolve(string(coordinate)?, depth + 1)?);
                    }
                    if integer_operations::is_operation(name) {
                        let (schema, cost, result_height) = integer_operations::infer(
                            self.types.module,
                            name,
                            types,
                            &argument_schemas,
                        )?;
                        height = height.max(result_height + 1);
                        charge.append(cost)?;
                        schema
                    } else if option_operations::is_operation(name) {
                        option_operations::authority(self.types.module)?;
                        let present = name == "core.option.unwrap"
                            && option_operations::present(
                                arguments,
                                &self.proven,
                                &self.path,
                                self.types,
                            )?;
                        let (schema, cost, option_height) =
                            option_operations::infer(name, &argument_schemas, &declared, present)?;
                        height = height.max(option_height + 1);
                        charge.append(cost)?;
                        schema
                    } else {
                        if list_operations::is_operation(name) {
                            list_operations::authority(self.types.module, name, types)?;
                            for operand in &declared {
                                height = height.max(operand.measure()?.height + 1);
                            }
                        }
                        height = height.max(1);
                        let addition_proven = if name == "core.integer.add" {
                            let [Schema::Word(max)] = declared.as_slice() else {
                                return Err(());
                            };
                            if !matches!(*max, 4_294_967_295 | 18_446_744_073_709_551_615) {
                                return Err(());
                            }
                            // The `then`-arm predicates are read only when the
                            // dominating facts do not prove the sum.
                            let cap = match unsigned_addition::prove(
                                value,
                                *max,
                                &self.proven,
                                &self.bound,
                                self.types,
                            ) {
                                Err(()) if !self.branch.is_empty() => unsigned_addition::prove(
                                    value,
                                    *max,
                                    &self.with_branch(),
                                    &self.bound,
                                    self.types,
                                )?,
                                judged => judged?,
                            };
                            self.proven_sum = Some((std::ptr::from_ref(value).addr(), cap));
                            true
                        } else {
                            false
                        };
                        let order_proven = match name {
                            "core.list.at" | "core.list.append" => {
                                self.list_domain(value, &declared)?
                            }
                            "core.integer.subtract" => {
                                let [left, right] = arguments else {
                                    return Err(());
                                };
                                order::proven(left, right, &self.proven, self.types)?
                                    || (!self.branch.is_empty()
                                        && order::proven(left, right, &self.branch, self.types)?)
                            }
                            "core.bytes.at" => {
                                let ([coordinate], [Schema::Blob { low, .. }]) =
                                    (types, declared.as_slice())
                                else {
                                    return Err(());
                                };
                                byte_at::valid(
                                    coordinate,
                                    arguments,
                                    *low,
                                    &self.proven,
                                    &self.path,
                                    self.types,
                                )?
                            }
                            "core.bytes.slice" => {
                                let [coordinate] = types else {
                                    return Err(());
                                };
                                order::slice_in_range(
                                    coordinate,
                                    arguments,
                                    &self.proven,
                                    self.types,
                                )? || (!self.branch.is_empty()
                                    && order::slice_in_range(
                                        coordinate,
                                        arguments,
                                        &self.with_branch(),
                                        self.types,
                                    )?)
                            }
                            _ => false,
                        };
                        let (schema, intrinsic) = if self.identity && identity::is_identity(name) {
                            if !declared.is_empty() {
                                return Err(());
                            }
                            identity::infer(name, &argument_schemas)?
                        } else {
                            intrinsic(
                                name,
                                arguments,
                                &argument_schemas,
                                &declared,
                                addition_proven,
                                order_proven,
                            )?
                        };
                        charge.append(intrinsic)?;
                        schema
                    }
                }
            }
            _ => return Err(()),
        };
        if depth.checked_add(height).ok_or(())? > 64 {
            return Err(());
        }
        Ok(Expression {
            schema,
            charge,
            height,
        })
    }
    fn predicate(
        &mut self,
        predicate: &'a Value,
        frame: &Frame<'a>,
        depth: usize,
    ) -> Check<(Charge, usize)> {
        self.types.step(depth)?;
        match string(get(predicate, "kind")?)? {
            "all" | "any" => {
                exact(predicate, &["kind", "values"])?;
                let values = sequence(get(predicate, "values")?)?;
                if values.is_empty() {
                    return Err(());
                }
                let mut total = Charge {
                    ticks: 1,
                    storage: 0,
                };
                let mut height = 0;
                let inherited = self.proven.len();
                let boundary = self.path.len();
                let conjunction = string(get(predicate, "kind")?)? == "all";
                for child in values {
                    let (charge, child_height) = self.predicate(child, frame, depth + 1)?;
                    total.append(charge)?;
                    height = height.max(child_height);
                    if conjunction {
                        self.proven.push(child);
                    }
                    self.path.push((child, conjunction));
                }
                self.proven.truncate(inherited);
                self.path.truncate(boundary);
                return Ok((total, height + 1));
            }
            "not" => {
                exact(predicate, &["kind", "value"])?;
                let (mut charge, height) =
                    self.predicate(get(predicate, "value")?, frame, depth + 1)?;
                charge.append(Charge {
                    ticks: 1,
                    storage: 0,
                })?;
                return Ok((charge, height + 1));
            }
            _ => {}
        }
        exact(predicate, &["kind", "op", "left", "right"])?;
        if string(get(predicate, "kind")?)? != "compare" {
            return Err(());
        }
        let left = self.expression(get(predicate, "left")?, frame, depth + 1)?;
        let right = self.expression(get(predicate, "right")?, frame, depth + 1)?;
        let mut charge = left.charge;
        charge.append(right.charge)?;
        if (matches!(left.schema, Schema::Nominal { .. })
            || matches!(right.schema, Schema::Nominal { .. }))
            && left.schema != right.schema
        {
            return Err(());
        }
        let compare = match (
            string(get(predicate, "op")?)?,
            left.schema.representation(),
            right.schema.representation(),
        ) {
            ("==" | "!=", Schema::Truth, Schema::Truth) => 0,
            ("==" | "!=", Schema::Blob { high: a, .. }, Schema::Blob { high: b, .. }) => {
                u128::from((*a).max(*b))
            }
            ("==" | "!=" | "<" | "<=" | ">" | ">=", Schema::Word(a), Schema::Word(b)) if a == b => {
                0
            }
            _ => return Err(()),
        };
        charge.append(Charge {
            ticks: compare + 1,
            storage: 0,
        })?;
        let height = left.height.max(right.height) + 1;
        if depth.checked_add(height).ok_or(())? > 64 {
            return Err(());
        }
        Ok((charge, height))
    }
    fn intent(&mut self, intent: &'a Value, read: bool) -> Check<()> {
        let (mut charge, encoded) = self.intent_charge(intent, read)?;
        if self.types.shared {
            // Read and graph charges have no shared-read rules.
            if read || self.edge_scans != 0 {
                return Err(());
            }
            charge = self.shared_charge(intent)?;
        }
        let ceiling = get(intent, "coreEvaluationBudget")?;
        if charge.ticks > u128::from(unsigned(get(ceiling, "maxSteps")?)?)
            || charge.storage > u128::from(unsigned(get(ceiling, "maxAllocatedBytes")?)?)
            || encoded > u128::from(unsigned(get(ceiling, "maxOutputBytes")?)?)
        {
            return Err(());
        }
        Ok(())
    }
    /// The conservative whole-intent charge and encoded output, before the budget.
    fn intent_charge(&mut self, intent: &'a Value, read: bool) -> Check<(Charge, u128)> {
        self.proven.clear();
        self.branch.clear();
        self.path.clear();
        self.bound.clear();
        let body = get(intent, "body")?;
        exact(body, &["locals", "nodes", "result"])?;
        let mut frame = Frame::new(sequence(get(body, "locals")?)?, self.types)?;
        let input = *frame.declared.get("arg.0").ok_or(())?;
        if get(input, "type")? != get(intent, "input")? {
            return Err(());
        }
        let input_type = self.types.local(input)?;
        if option_operations::contains_option(&input_type) {
            return Err(());
        }
        let size = input_type.measure()?;
        let mut charge = size.copy;
        charge.append(Charge {
            ticks: size.checks,
            storage: 0,
        })?;
        frame.define(input, input_type)?;
        if let Some(basis) = map_field(intent, "basis") {
            let checked = self.expression(basis, &frame, 0)?;
            if read {
                charge.append(checked.charge)?;
            }
        } else if read {
            return Err(());
        }
        for constraint in sequence(get(intent, "inputConstraints")?)? {
            charge.append(self.predicate(get(constraint, "predicate")?, &frame, 0)?.0)?;
            self.proven.push(get(constraint, "predicate")?);
        }
        for node in sequence(get(body, "nodes")?)? {
            if read {
                charge.append(Charge {
                    ticks: 1,
                    storage: 0,
                })?;
            }
            match string(get(node, "kind")?)? {
                "let" => {
                    let value = self.expression(get(node, "value")?, &frame, 0)?;
                    let local = get(node, "binding")?;
                    let expected = self.types.local(local)?;
                    if !expected.encloses(&value.schema) {
                        return Err(());
                    }
                    self.record_bound(local, get(node, "value")?, &expected)?;
                    charge.append(value.charge)?;
                    charge.append(Charge {
                        ticks: expected.measure()?.checks,
                        storage: 0,
                    })?;
                    frame.define(local, expected)?;
                }
                "require" if read => {
                    charge.append(self.predicate(get(node, "predicate")?, &frame, 0)?.0)?;
                }
                "effect" if read => {
                    charge.append(self.expression(get(node, "input")?, &frame, 0)?.charge)?;
                    let local = get(node, "binding")?;
                    let expected = self.types.local(local)?;
                    charge.append(read_charge::read_charge(
                        &expected,
                        self.summaries,
                        self.edge_scans,
                    )?)?;
                    frame.define(local, expected)?;
                }
                _ => return Err(()),
            }
        }
        if !read {
            frame.complete()?;
        }
        let output = self.expression(get(body, "result")?, &frame, 0)?;
        let expected = self.types.resolve(string(get(intent, "output")?)?, 0)?;
        if option_operations::contains_option(&expected) || !expected.encloses(&output.schema) {
            return Err(());
        }
        let size = expected.measure()?;
        charge.append(output.charge)?;
        charge.append(size.copy)?;
        charge.append(Charge {
            ticks: size.checks,
            storage: 0,
        })?;
        Ok((charge, size.encoded))
    }
}
/// A count's needle is a Core constant of exactly one byte, checked
/// structurally and excluded from ordinary expression typing.
///
/// # Errors
/// `()` when the arguments are malformed.
#[allow(clippy::result_unit_err, reason = "One cause.")]
pub fn checked_arguments<'v>(name: &str, arguments: &'v [Value]) -> Check<&'v [Value]> {
    if name != "core.bytes.count" {
        return Ok(arguments);
    }
    let [operand, needle] = arguments else {
        return Err(());
    };
    exact(needle, &["kind", "value"])?;
    let literal = get(needle, "value")?;
    exact(literal, &["kind", "value"])?;
    if string(get(needle, "kind")?)? != "const" || string(get(literal, "kind")?)? != "bytes" {
        return Err(());
    }
    let Value::Bytes(byte) = get(literal, "value")? else {
        return Err(());
    };
    if byte.len() != 1 {
        return Err(());
    }
    Ok(std::slice::from_ref(operand))
}
fn intrinsic(
    name: &str,
    arguments: &[Value],
    actual: &[Schema],
    declared: &[Schema],
    addition_proven: bool,
    order_proven: bool,
) -> Check<(Schema, Charge)> {
    if list_operations::is_operation(name) {
        return list_operations::infer(name, actual, declared, order_proven);
    }
    let literal = |value: &Value| -> Check<u64> {
        if string(get(value, "kind")?)? != "const" {
            return Err(());
        }
        unsigned(get(get(value, "value")?, "value")?)
    };
    match (name, actual, declared) {
        ("core.bytes.isUtf8", [actual], [expected @ Schema::Blob { high, .. }])
            if expected == actual =>
        {
            Ok((
                Schema::Truth,
                Charge {
                    ticks: u128::from(*high) + 2,
                    storage: 64,
                },
            ))
        }
        ("core.bytes.count", [actual], [expected @ Schema::Blob { high, .. }])
            if expected == actual =>
        {
            // One complete scan plus the materialized one-byte needle.
            Ok((
                Schema::Word(u64::MAX),
                Charge {
                    ticks: u128::from(*high) + 3,
                    storage: 128,
                },
            ))
        }
        ("core.bytes.at", [actual, Schema::Word(index_max)], [expected @ Schema::Blob { .. }])
            if *index_max == u64::MAX && expected.encloses(actual) && order_proven =>
        {
            Ok((
                Schema::Word(u64::from(u8::MAX)),
                Charge {
                    ticks: 3,
                    storage: 64,
                },
            ))
        }
        ("core.bytes.length", [actual], [expected @ Schema::Blob { .. }])
            if expected.encloses(actual) =>
        {
            Ok((
                Schema::Word(u64::MAX),
                Charge {
                    ticks: 2,
                    storage: 64,
                },
            ))
        }
        (
            "core.bytes.concat",
            [left, right],
            [a @ Schema::Blob {
                low: a_low,
                high: a_high,
            }, b @ Schema::Blob {
                low: b_low,
                high: b_high,
            }],
        ) if a.encloses(left) && b.encloses(right) => {
            let low = a_low.checked_add(*b_low).ok_or(())?;
            let high = a_high.checked_add(*b_high).ok_or(())?;
            Ok((
                Schema::Blob { low, high },
                Charge {
                    ticks: u128::from(high) + 3,
                    storage: u128::from(high) + 64,
                },
            ))
        }
        ("core.integer.add", [left, right], [expected @ Schema::Word(_)])
            if addition_proven && expected == left && expected == right =>
        {
            Ok((
                expected.clone(),
                Charge {
                    ticks: 3,
                    storage: 64,
                },
            ))
        }
        ("core.integer.subtract", [left, right], [expected @ Schema::Word(max)])
            if expected.encloses(left)
                && expected.encloses(right)
                && matches!(*max, 4_294_967_295 | 18_446_744_073_709_551_615) =>
        {
            if !order_proven {
                return Err(());
            }
            Ok((
                expected.clone(),
                Charge {
                    ticks: 3,
                    storage: 64,
                },
            ))
        }
        (
            "core.bytes.slice",
            [actual, Schema::Word(a), Schema::Word(b)],
            [expected @ Schema::Blob { low, high }],
        ) if *a == u64::MAX && *b == u64::MAX && expected.encloses(actual) => {
            // Literal offsets within the guaranteed minimum length need no
            // fact; any other offsets need start <= end <= len(bytes).
            let copied = match (literal(&arguments[1]), literal(&arguments[2])) {
                (Ok(start), Ok(end)) if start <= end && end <= *low => end - start,
                _ if order_proven => *high,
                _ => return Err(()),
            };
            // As in Edict, a slice keeps its operand's maximum and no minimum.
            Ok((
                Schema::Blob {
                    low: 0,
                    high: *high,
                },
                Charge {
                    ticks: u128::from(copied) + 4,
                    storage: u128::from(copied) + 64,
                },
            ))
        }
        _ => Err(()),
    }
}
fn get<'a>(value: &'a Value, name: &str) -> Check<&'a Value> {
    map_field(value, name).ok_or(())
}
fn members(value: &Value) -> Check<&[(Value, Value)]> {
    if let Value::Map(values) = value {
        Ok(values)
    } else {
        Err(())
    }
}
fn sequence(value: &Value) -> Check<&[Value]> {
    if let Value::Array(values) = value {
        Ok(values)
    } else {
        Err(())
    }
}
fn string(value: &Value) -> Check<&str> {
    if let Value::Text(value) = value {
        if !value.is_empty() && value.len() <= 1024 {
            return Ok(value);
        }
    }
    Err(())
}
fn unsigned(value: &Value) -> Check<u64> {
    if let Value::Integer(value) = value {
        u64::try_from(*value).map_err(|_| ())
    } else {
        Err(())
    }
}
fn exact(value: &Value, fields: &[&str]) -> Check<()> {
    let values = members(value)?;
    if values.len() != fields.len() {
        return Err(());
    }
    for (name, _) in values {
        if !fields.contains(&string(name)?) {
            return Err(());
        }
    }
    Ok(())
}

fn predicate_expressions<'a>(
    predicate: &'a Value,
    depth: usize,
    types: &mut Types<'_>,
    expressions: &mut Vec<(&'a Value, usize)>,
) -> Check<()> {
    let mut pending = vec![(predicate, depth)];
    while let Some((predicate, depth)) = pending.pop() {
        types.step(depth)?;
        match string(get(predicate, "kind")?)? {
            "compare" => {
                expressions.push((get(predicate, "left")?, depth + 1));
                expressions.push((get(predicate, "right")?, depth + 1));
            }
            "not" => pending.push((get(predicate, "value")?, depth + 1)),
            "all" | "any" => {
                for child in sequence(get(predicate, "values")?)? {
                    pending.push((child, depth + 1));
                }
            }
            _ => return Err(()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        Value::Map(
            fields
                .into_iter()
                .map(|(key, value)| (Value::Text(key.into()), value))
                .collect(),
        )
    }

    #[test]
    fn imported_inventory_is_audited_without_source_functions() {
        let core = map([("types", map([])), ("intents", map([]))]);
        let exports = map([
            ("effects", Value::Array(vec![])),
            (
                "pureFunctions",
                Value::Array(vec![map([("source", Value::Text("component".into()))])]),
            ),
        ]);
        assert!(validate(&core, &exports, true, 0).is_err());
    }

    #[test]
    fn empty_inventory_without_source_functions_is_valid() {
        let core = map([("types", map([])), ("intents", map([]))]);
        let exports = map([
            ("effects", Value::Array(vec![])),
            ("pureFunctions", Value::Array(vec![])),
        ]);
        assert!(validate(&core, &exports, true, 0).is_ok());
    }
    #[test]
    fn source_functions_accept_named_unsigned_int_aliases() {
        let parameter = map([
            ("id", Value::Text("arg.0".into())),
            ("type", Value::Text("Count".into())),
            ("alphaName", Value::Text("count".into())),
        ]);
        let core = map([
            ("coordinate", Value::Text("example@1".into())),
            (
                "types",
                map([(
                    "Count",
                    map([
                        ("kind", Value::Text("Int".into())),
                        ("width", Value::Text("U64".into())),
                    ]),
                )]),
            ),
            ("intents", map([])),
            (
                "functions",
                map([(
                    "identity",
                    map([
                        ("params", Value::Array(vec![parameter.clone()])),
                        ("returnType", Value::Text("Count".into())),
                        (
                            "body",
                            map([
                                ("locals", Value::Array(vec![])),
                                ("bindings", Value::Array(vec![])),
                                (
                                    "result",
                                    map([
                                        ("kind", Value::Text("local".into())),
                                        ("ref", parameter),
                                    ]),
                                ),
                            ]),
                        ),
                    ]),
                )]),
            ),
        ]);
        let exports = map([
            ("effects", Value::Array(vec![])),
            ("pureFunctions", Value::Array(vec![])),
        ]);
        assert!(validate(&core, &exports, false, 0).is_ok());
    }
}

#[cfg(test)]
mod helper_origin_tests {
    use super::{helper_origin, Value};

    fn text(value: &str) -> Value {
        Value::Text(value.to_owned())
    }

    #[test]
    fn a_helper_is_located_where_it_is_declared() {
        let core = Value::Map(vec![(text("coordinate"), text("pkg@1"))]);
        let exports = Value::Map(vec![(
            text("pureFunctions"),
            Value::Array(vec![
                Value::Map(vec![(text("coordinate"), text("lib@1.a"))]),
                Value::Map(vec![(text("coordinate"), text("lib@1.b"))]),
            ]),
        )]);
        // Oracle: the artifact shapes. Source helpers live under
        // `core.functions` by local name; imports in `exports.pureFunctions`.
        assert_eq!(
            (
                helper_origin(&core, &exports, "pkg@1.f", true),
                helper_origin(&core, &exports, "lib@1.b", false)
            ),
            (
                vec!["core".to_owned(), "functions".to_owned(), "f".to_owned()],
                vec![
                    "exports".to_owned(),
                    "pureFunctions".to_owned(),
                    "1".to_owned()
                ]
            )
        );
    }
}
#[cfg(test)]
mod identity_charge_tests;

/// What [`judge_effect_intent`] needs about each effect node, from the
/// inputs [`crate::instruction_relation::check`] takes: the node's place in
/// the pre-order walk of the body ([`crate::control_order::instructions`]),
/// its step's `targetIntrinsic`, its signature's `inputType` and its
/// binding's type. It does not check that the binding's type is the effect's
/// declared `outputType`: `instruction_relation::check` does not either, so
/// the caller's lowering relation must (`warp-core`'s
/// `lowering_relation::validate`, or the verifier's relation).
///
/// # Errors
/// `()` when an effect node has no step, signature or binding type.
#[allow(
    clippy::result_unit_err,
    reason = "The certificate check names the cause."
)]
pub fn effect_sites(
    intent: &Value,
    target: &Value,
    signatures: &BTreeMap<&str, &Value>,
) -> Check<BTreeMap<usize, EffectSite>> {
    let mut sites = BTreeMap::new();
    let instructions = crate::control_order::instructions(intent, target).map_err(|_| ())?;
    for (index, (node, step)) in instructions.into_iter().enumerate() {
        if string(get(node, "kind")?)? != "effect" {
            continue;
        }
        let signature = signatures.get(string(get(step, "id")?)?).ok_or(())?;
        sites.insert(
            index,
            EffectSite {
                intrinsic: string(get(step, "targetIntrinsic")?)?.to_owned(),
                input: string(get(signature, "inputType")?)?.to_owned(),
                output: string(get(get(node, "binding")?, "type")?)?.to_owned(),
            },
        );
    }
    Ok(sites)
}

/// The static allocation bound in bytes of effect intent `intent_name` of
/// Core `core`: `charge.storage` of its `edict.core-cost` judgment, the
/// figure the verifier refuses a package's `maxAllocatedBytes` below
/// (flyingrobots/echo#1319). `target`, `exports` and `signatures` are the
/// arguments of [`crate::instruction_relation::check`], which the caller runs
/// first, after its lowering relation (see [`effect_sites`]). Two inputs are
/// not the check's: `graph`, the package's graph-read declaration, and
/// `identity`, whether the target profile's catalog admits identity
/// contracts, which must mean what the verifier's identity binding means. The verifier judges with
/// the same walk ([`judge_effect_intent`]); runtime installation does not
/// call this yet and is to under flyingrobots/echo#1325.
///
/// For Jim's effect-bound ReplaceRange it is 139,937,630 bytes. A branch
/// arm's statement result costs nothing, since the runtime drops it
/// (ruling on flyingrobots/echo#1326).
///
/// # Errors
/// `()` when the intent is outside the judged profile or exceeds its declared
/// Core evaluation budget.
#[allow(clippy::result_unit_err, reason = "The verifier names the refusal.")]
pub fn allocation_bound(
    core: &Value,
    exports: &Value,
    intent_name: &str,
    target: &Value,
    signatures: &BTreeMap<&str, &Value>,
    graph: Option<GraphReads<'_>>,
    identity: bool,
) -> Check<u64> {
    let intent = get(get(core, "intents")?, intent_name)?;
    let sites = effect_sites(intent, target, signatures)?;
    judge_effect_intent(
        core,
        exports,
        (intent_name, intent),
        &sites,
        graph,
        identity,
        &mut Trail::new(),
    )
}

/// The verifier's refusal kind, as the moved tests match it.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
enum ProviderRefusalKind {
    UnsupportedSemantics,
}

/// The verifier's refusal, as the moved tests match it.
#[cfg(test)]
#[derive(Debug)]
struct ProviderRefusal {
    kind: ProviderRefusalKind,
}

/// [`audit`] refused as the verifier refuses it.
#[cfg(test)]
fn validate(
    core: &Value,
    exports: &Value,
    read: bool,
    edge_scans: u64,
) -> Result<(), ProviderRefusal> {
    audit(core, exports, read, edge_scans).map_err(|()| ProviderRefusal {
        kind: ProviderRefusalKind::UnsupportedSemantics,
    })
}
