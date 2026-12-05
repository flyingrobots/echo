// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Lowerer-owned forward type, totality, depth and deterministic cost judgment.
//! Applies to the complete source-function module, including unused definitions.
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
#[cfg(test)]
mod cost_templates;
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
mod read_cost;
#[cfg(test)]
mod read_cost_soundness_tests;
mod shared_reads;
#[cfg(test)]
mod shared_reads_tests;
#[cfg(test)]
mod u8_literals_tests;
mod unsigned_addition;
#[cfg(test)]
mod variant_tests;
mod variants;
#[cfg(test)]
mod work_budget_tests;
use super::ProviderRefusalV1;
use crate::refusal_reason::{RefusalReason as R, Trail};
use echo_edict_canonical::CanonicalValueV1 as Value;
pub(super) use effect_intent::{judge as judge_effect_intent, EffectSite};
use std::collections::{BTreeMap, BTreeSet};

type Check<T> = Result<T, ()>;
const DEPTH: usize = 64;
/// The helper judgment's work budget, shared with Echo's certificate check
/// ([`echo_edict_pure::model::CERTIFIED_WORK`]).
pub(super) const WORK: usize = echo_edict_pure::model::CERTIFIED_WORK;
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ty {
    Bool,
    Word(u64),
    Bytes(u64, u64),
    List(Option<Box<Ty>>, u64),
    Record(BTreeMap<String, Ty>),
    Nominal(String, Box<Ty>),
    Variant {
        identity: String,
        cases: BTreeMap<String, Option<Ty>>,
    },
    /// `Option<T>`: a runtime `null`, or a one-item array when present.
    Option(Box<Ty>),
}
impl Ty {
    fn representation(&self) -> &Self {
        match self {
            Self::Nominal(_, representation) => representation.representation(),
            _ => self,
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Cost {
    steps: u64,
    bytes: u64,
}
impl Cost {
    fn plus(self, other: Self) -> Check<Self> {
        Ok(Self {
            steps: self.steps.checked_add(other.steps).ok_or(())?,
            bytes: self.bytes.checked_add(other.bytes).ok_or(())?,
        })
    }
    fn maximum(self, other: Self) -> Self {
        Self {
            steps: self.steps.max(other.steps),
            bytes: self.bytes.max(other.bytes),
        }
    }
}
/// An `if` or `match` arm, or a helper binding or result. A `fail` has no
/// type of its own: it returns no value, and its context types it.
struct Arm {
    ty: Option<Ty>,
    cost: Cost,
    depth: usize,
}
#[derive(Clone)]
struct Fact {
    ty: Ty,
    cost: Cost,
    depth: usize,
}
#[derive(Clone, Copy)]
struct Function<'a> {
    params: &'a [Value],
    /// Static preconditions over `params`; empty for imported helpers and
    /// for source functions without them.
    preconditions: &'a [Value],
    body: &'a Value,
    result: &'a str,
    source: bool,
}
type Scope<'a> = BTreeMap<String, (&'a Value, Ty)>;
struct Judgment<'a> {
    core: &'a Value,
    functions: BTreeMap<String, Function<'a>>,
    completed: BTreeMap<String, Fact>,
    active: BTreeSet<String>,
    work: usize,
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
    /// The module requires the shared-read schedule, `edict.core-cost/v2`.
    shared: bool,
    /// Under the shared-read schedule, the type this judgment established for
    /// each expression, keyed by the node's address in the borrowed Core.
    types: BTreeMap<usize, Ty>,
    /// Shared-read list-length bounds and the call costs computed under them.
    shared_costs: shared_reads::Reachable,
    /// Whether the pinned `echo.dpo@2` catalog carries Echo's exact identity
    /// contracts, which alone admits calls to them.
    identity: bool,
}

/// `edge_scans` is the declared per-evaluation graph scan allowance; zero when
/// the module declares no graph reads.
pub(super) fn validate(
    core: &Value,
    exports: &Value,
    read: bool,
    edge_scans: u64,
) -> Result<(), ProviderRefusalV1> {
    run(core, exports, read, edge_scans).map_err(|()| {
        super::super::unsupported_semantics(
            "core.source-functions",
            "Core source functions are outside the checked pure-function profile",
        )
    })
}
fn run(core: &Value, exports: &Value, read: bool, edge_scans: u64) -> Check<()> {
    let mut proof = judged(core, exports, edge_scans, false, &mut Trail::new())?;
    if proof.shared {
        // Read and graph charges have no shared-read rules.
        if read || edge_scans != 0 {
            return Err(());
        }
        for (_, intent) in members(get(core, "intents")?)? {
            proof.shared_intent(intent)?;
        }
        return Ok(());
    }
    // A graph read always needs its whole-intent budget judged.
    if super::map_field(core, "functions").is_none()
        && !unsigned_addition::present(core)?
        && edge_scans == 0
    {
        return Ok(());
    }
    for (_, intent) in members(get(core, "intents")?)? {
        proof.intent(intent, read)?;
    }
    Ok(())
}
/// The worst-case cost of each read intent, for measuring it against the runtime.
#[cfg(test)]
fn read_intent_costs(core: &Value, exports: &Value, edge_scans: u64) -> Check<Vec<Cost>> {
    let mut proof = judged(core, exports, edge_scans, false, &mut Trail::new())?;
    members(get(core, "intents")?)?
        .iter()
        .map(|(_, intent)| Ok(proof.intent_cost(intent, true)?.0))
        .collect()
}
/// Inventories the module's helpers and judges every one of them.
fn judged<'a>(
    core: &'a Value,
    exports: &'a Value,
    edge_scans: u64,
    identity: bool,
    trail: &mut Trail,
) -> Check<Judgment<'a>> {
    // Declared failure sets, `fail` and `attempt` across the whole module.
    trail.at(R::FailureSets, &["core"]);
    let coordinate = super::map_field(core, "coordinate").map_or(Ok(""), string)?;
    failure_sets::judge(core, exports, coordinate)?;
    trail.at(R::HelperInventory, &["exports", "pureFunctions"]);
    let mut functions = BTreeMap::new();
    let imported_functions = super::map_field(exports, "pureFunctions")
        .map(list)
        .transpose()?
        .unwrap_or(&[]);
    for item in imported_functions {
        if string(get(item, "source")?)? != "edict" {
            return Err(());
        }
        let implementation = get(item, "body")?;
        let body = get(implementation, "body")?;
        for (value, key) in [
            (item, "parameterTypes"),
            (item, "typeParameters"),
            (implementation, "params"),
            (body, "locals"),
            (body, "bindings"),
        ] {
            if !list(get(value, key)?)?.is_empty() {
                return Err(());
            }
        }
        let name = string(get(item, "coordinate")?)?;
        if name.starts_with("core.")
            || functions
                .insert(
                    name.to_owned(),
                    Function {
                        params: list(get(implementation, "params")?)?,
                        preconditions: &[],
                        body,
                        result: string(get(item, "returnType")?)?,
                        source: false,
                    },
                )
                .is_some()
        {
            return Err(());
        }
    }
    // Exported effects own their coordinates even when no source body calls them.
    // This exclusion does not add effects to the pure-call inventory.
    let effect_names = list(get(exports, "effects")?)?
        .iter()
        .map(|effect| string(get(effect, "coordinate")?))
        .collect::<Check<BTreeSet<_>>>()?;
    trail.at(R::HelperInventory, &["core", "functions"]);
    let source_functions = super::map_field(core, "functions")
        .map(members)
        .transpose()?
        .unwrap_or(&[]);
    for (name, function) in source_functions {
        let name = string(name)?;
        if !identifier(name)
            || super::map_field(get(core, "intents")?, name).is_some()
            || super::map_field(get(core, "types")?, name).is_some()
        {
            return Err(());
        }
        let coordinate = string(get(core, "coordinate")?)?;
        let preconditions =
            function_preconditions::declared(function, coordinate, get(core, "functions")?)
                .map_err(|_| ())?;
        let name = format!("{coordinate}.{name}");
        if name.starts_with("core.")
            || effect_names.contains(name.as_str())
            || functions
                .insert(
                    name,
                    Function {
                        params: list(get(function, "params")?)?,
                        preconditions,
                        body: get(function, "body")?,
                        result: string(get(function, "returnType")?)?,
                        source: true,
                    },
                )
                .is_some()
        {
            return Err(());
        }
    }
    let mut proof = Judgment {
        core,
        functions,
        completed: BTreeMap::new(),
        active: BTreeSet::new(),
        work: WORK,
        proven: Vec::new(),
        branch: Vec::new(),
        path: Vec::new(),
        bound: Vec::new(),
        proven_sum: None,
        edge_scans,
        shared: shared_reads::required(core)?,
        types: BTreeMap::new(),
        shared_costs: shared_reads::Reachable::default(),
        identity,
    };
    // Imported helpers have no shared-read rule, so the schedule refuses a
    // module that imports one, called or not, exactly as the runtime does.
    if proof.shared && proof.functions.values().any(|function| !function.source) {
        trail.at(R::HelperInventory, &["exports", "pureFunctions"]);
        return Err(());
    }
    for name in proof.functions.keys().cloned().collect::<Vec<_>>() {
        let origin = helper_origin(core, exports, &name, proof.functions[&name].source);
        trail.at(
            R::HelperFunction,
            &origin.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        proof.function(&name, 1)?;
    }
    trail.at(R::HelperPreconditions, &["core"]);
    // Every call to a precondition-bearing function proves its preconditions
    // from the facts that dominate it, wherever it is in the module.
    let contracts = proof
        .functions
        .iter()
        .filter(|(_, function)| !function.preconditions.is_empty())
        .map(|(name, function)| {
            (
                name.clone(),
                function_preconditions::Contract {
                    params: function.params,
                    preconditions: function.preconditions,
                },
            )
        })
        .collect();
    function_preconditions::check_calls(core, &contracts).map_err(|_| ())?;
    Ok(proof)
}
/// Where a helper is declared, for refusal paths: a source function under
/// `/core/functions/<name>`, an imported one at its index in
/// `/exports/pureFunctions`. `name` is the qualified lookup name.
fn helper_origin(core: &Value, exports: &Value, name: &str, source: bool) -> Vec<String> {
    if source {
        let local = match super::map_field(core, "coordinate") {
            Some(Value::Text(coordinate)) => name
                .strip_prefix(coordinate.as_str())
                .and_then(|rest| rest.strip_prefix('.'))
                .unwrap_or(name),
            _ => name,
        };
        return vec!["core".to_owned(), "functions".to_owned(), local.to_owned()];
    }
    let index = match super::map_field(exports, "pureFunctions") {
        Some(Value::Array(items)) => items.iter().position(|item| {
            matches!(super::map_field(item, "coordinate"), Some(Value::Text(c)) if c == name)
        }),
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
impl<'a> Judgment<'a> {
    /// An unsigned binding carries its proven cap to later evaluation in the
    /// same body. Local identities are unique and immutable.
    fn record_bound(&mut self, local: &'a Value, value: &Value, ty: &Ty) -> Check<()> {
        let Ty::Word(max) = ty else { return Ok(()) };
        if !matches!(*max, 4_294_967_295 | 18_446_744_073_709_551_615) {
            return Ok(());
        }
        // `expression` already proved this addition and computed its cap.
        let proven = self.proven_sum.take();
        if let Some((node, cap)) = proven {
            if node == std::ptr::from_ref(value).addr() {
                if cap < *max {
                    self.bound.push((local, cap));
                }
                return Ok(());
            }
        }
        let counts = self.count_maxima(std::slice::from_ref(value))?;
        let facts = unsigned_addition::Facts {
            predicates: &self.proven,
            locals: &self.bound,
            counts: &counts,
        };
        let cap = unsigned_addition::ceiling(value, *max, &facts, &mut self.work)?;
        if cap < *max {
            self.bound.push((local, cap));
        }
        Ok(())
    }
    /// Whether `left >= right` holds here: first from the dominating facts,
    /// then, only if they do not prove it, from the `then`-arm predicates.
    fn ordered(&mut self, left: &Value, right: &Value) -> Check<bool> {
        Ok(order::proven(left, right, &self.proven, &mut self.work)?
            || (!self.branch.is_empty()
                && order::proven(left, right, &self.branch, &mut self.work)?))
    }
    /// The byte maximum of every counted operand an addition proof can reach,
    /// resolved through this module's type table so named byte types count.
    fn count_maxima(&mut self, exprs: &[Value]) -> Check<Vec<(String, u64)>> {
        let mut found = Vec::new();
        for expr in exprs {
            unsigned_addition::counted_coordinates(expr, &mut found, 0)?;
        }
        let mut counts = Vec::with_capacity(found.len());
        for coordinate in found {
            let Ty::Bytes(_, max) = self.ty(coordinate, 0)? else {
                return Err(());
            };
            counts.push((coordinate.to_owned(), max));
        }
        Ok(counts)
    }
    fn charge(&mut self, depth: usize) -> Check<()> {
        self.work = self.work.checked_sub(1).ok_or(())?;
        if depth > DEPTH {
            Err(())
        } else {
            Ok(())
        }
    }
    fn ty(&mut self, name: &str, depth: usize) -> Check<Ty> {
        self.charge(depth)?;
        if name == "Bool" {
            return Ok(Ty::Bool);
        }
        if let Some(max) = match name {
            "U8" => Some(u8::MAX.into()),
            "U16" => Some(u16::MAX.into()),
            "U32" => Some(u32::MAX.into()),
            "U64" => Some(u64::MAX),
            _ => None,
        } {
            return Ok(Ty::Word(max));
        }
        if let Some(bounds) = name
            .strip_prefix("Bytes<")
            .and_then(|value| value.strip_suffix('>'))
        {
            if let Some(n) = bounds.strip_prefix("exact=") {
                let n = decimal(n)?;
                return Ok(Ty::Bytes(n, n));
            }
            if let Some(n) = bounds.strip_prefix("max=") {
                return Ok(Ty::Bytes(0, decimal(n)?));
            }
            if let Some((min, max)) = bounds
                .strip_prefix("min=")
                .and_then(|v| v.split_once(",max="))
            {
                let (min, max) = (decimal(min)?, decimal(max)?);
                if min < max {
                    return Ok(Ty::Bytes(min, max));
                }
            }
            return Err(());
        }
        if let Some(spec) = name.strip_prefix("List<").and_then(|s| s.strip_suffix('>')) {
            let (item, max) = spec.rsplit_once(",max=").ok_or(())?;
            return Ok(Ty::List(
                Some(Box::new(self.ty(item, depth + 1)?)),
                decimal(max)?,
            ));
        }
        if let Some(item) = name
            .strip_prefix("Option<")
            .and_then(|s| s.strip_suffix('>'))
        {
            return Ok(Ty::Option(Box::new(self.ty(item, depth + 1)?)));
        }
        if let Some(spec) = name
            .strip_prefix("Record<")
            .and_then(|s| s.strip_suffix('>'))
        {
            self.work = self.work.checked_sub(spec.len()).ok_or(())?;
            let mut fields = BTreeMap::new();
            for (field, coordinate) in super::record_type::fields(spec)? {
                fields.insert(field.to_owned(), self.ty(coordinate, depth + 1)?);
            }
            return Ok(Ty::Record(fields));
        }
        let prefix = format!("{}.", string(get(self.core, "coordinate")?)?);
        let key = name.strip_prefix(&prefix).unwrap_or(name);
        // Text holding whitespace or any of `<>,:=` is not a `named-ref`;
        // it is refused, never looked up, as `warp-core`'s `Parser::ty`
        // refuses it (flyingrobots/echo#1101).
        if key.is_empty()
            || key
                .chars()
                .any(|c| c.is_whitespace() || "<>,:=".contains(c))
        {
            return Err(());
        }
        let definition = get(get(self.core, "types")?, key)?;
        match string(get(definition, "kind")?)? {
            "Bool" => Ok(Ty::Bool),
            "Int" => self.ty(string(get(definition, "width")?)?, depth + 1),
            // A table entry may also name an unsigned width directly, as Core does.
            kind @ ("U8" | "U16" | "U32" | "U64") => {
                exact(definition, &["kind"])?;
                self.ty(kind, depth + 1)
            }
            "Nominal" => {
                if string(get(definition, "contract")?)? != key {
                    return Err(());
                }
                Ok(Ty::Nominal(
                    key.to_owned(),
                    Box::new(self.ty(string(get(definition, "representation")?)?, depth + 1)?),
                ))
            }
            "Bytes" => {
                let min = super::map_field(definition, "min")
                    .map(number)
                    .transpose()?
                    .unwrap_or(0);
                let max = number(get(definition, "max")?)?;
                if min > max {
                    return Err(());
                }
                Ok(Ty::Bytes(min, max))
            }
            "List" => {
                exact(definition, &["kind", "item", "max"])?;
                Ok(Ty::List(
                    Some(Box::new(
                        self.ty(string(get(definition, "item")?)?, depth + 1)?,
                    )),
                    number(get(definition, "max")?)?,
                ))
            }
            "Record" => {
                let mut fields = BTreeMap::new();
                for (key, value) in members(get(definition, "fields")?)? {
                    if fields
                        .insert(string(key)?.to_owned(), self.ty(string(value)?, depth + 1)?)
                        .is_some()
                    {
                        return Err(());
                    }
                }
                Ok(Ty::Record(fields))
            }
            "Variant" => self.variant_type(definition, key, &prefix, depth),
            "Option" => {
                exact(definition, &["kind", "item"])?;
                Ok(Ty::Option(Box::new(
                    self.ty(string(get(definition, "item")?)?, depth + 1)?,
                )))
            }
            _ => Err(()),
        }
    }
    fn declaration(&mut self, value: &'a Value, scope: &mut Scope<'a>) -> Check<Ty> {
        exact(value, &["id", "type", "alphaName"])?;
        let id = string(get(value, "id")?)?;
        string(get(value, "alphaName")?)?;
        let ty = self.ty(string(get(value, "type")?)?, 0)?;
        if scope.insert(id.to_owned(), (value, ty.clone())).is_some() {
            return Err(());
        }
        Ok(ty)
    }
    fn function(&mut self, name: &str, prefix: usize) -> Check<Fact> {
        self.charge(prefix)?;
        if self.active.contains(name) {
            return Err(());
        }
        if let Some(fact) = self.completed.get(name) {
            if prefix.checked_add(fact.depth).ok_or(())? > DEPTH {
                return Err(());
            }
            self.work = self
                .work
                .checked_sub(variants::type_nodes(&fact.ty)?)
                .ok_or(())?;
            return Ok(fact.clone());
        }
        // A helper has a fresh proof scope. Restore the caller on success and
        // failure, so recursive checks cannot change enclosing all/not scopes.
        let caller_facts = std::mem::take(&mut self.proven);
        let caller_branch = std::mem::take(&mut self.branch);
        let caller_path = std::mem::take(&mut self.path);
        let caller_bounds = std::mem::take(&mut self.bound);
        let result = self.check_function_body(name, prefix);
        self.proven = caller_facts;
        self.branch = caller_branch;
        self.path = caller_path;
        self.bound = caller_bounds;
        self.active.remove(name);
        result
    }
    fn check_function_body(&mut self, name: &str, prefix: usize) -> Check<Fact> {
        let function = *self.functions.get(name).ok_or(())?;
        self.active.insert(name.to_owned());
        exact(function.body, &["locals", "bindings", "result"])?;
        let mut scope = BTreeMap::new();
        let mut depth = 0;
        for parameter in function.params {
            depth = depth.max(shape(&self.declaration(parameter, &mut scope)?)?.3);
        }
        // Each precondition is a typed predicate over the parameters alone,
        // judged assuming the ones before it. It is never evaluated, so it
        // adds no cost. The body may assume them all: every call re-proves
        // them.
        for precondition in function.preconditions {
            self.predicate(precondition, &scope, function.source, prefix)?;
            self.proven.push(precondition);
        }
        let mut pending = BTreeMap::new();
        for local in list(get(function.body, "locals")?)? {
            exact(local, &["id", "type", "alphaName"])?;
            let id = string(get(local, "id")?)?;
            if scope.contains_key(id) || pending.insert(id, local).is_some() {
                return Err(());
            }
        }
        let mut cost = Cost::default();
        for binding in list(get(function.body, "bindings")?)? {
            exact(binding, &["kind", "binding", "value"])?;
            if string(get(binding, "kind")?)? != "let" {
                return Err(());
            }
            let local = get(binding, "binding")?;
            if pending.remove(string(get(local, "id")?)?) != Some(local) {
                return Err(());
            }
            let fact = self.declared_arm(
                get(binding, "value")?,
                &scope,
                function.source,
                prefix,
                string(get(local, "type")?)?,
            )?;
            let expected = self.declaration(local, &mut scope)?;
            if !fact.ty.as_ref().is_none_or(|ty| includes(&expected, ty)) {
                return Err(());
            }
            self.record_bound(local, get(binding, "value")?, &expected)?;
            let (_, validations, _, ty_depth) = shape(&expected)?;
            cost = cost.plus(fact.cost)?.plus(Cost {
                steps: validations,
                bytes: 0,
            })?;
            depth = depth.max(fact.depth).max(ty_depth);
        }
        if !pending.is_empty() {
            return Err(());
        }
        let result = self.declared_arm(
            get(function.body, "result")?,
            &scope,
            function.source,
            prefix,
            function.result,
        )?;
        let ty = self.ty(function.result, 0)?;
        if !result
            .ty
            .as_ref()
            .is_none_or(|actual| includes(&ty, actual))
        {
            return Err(());
        }
        let (_, validations, _, ty_depth) = shape(&ty)?;
        let fact = Fact {
            ty,
            cost: cost.plus(result.cost)?.plus(Cost {
                steps: validations,
                bytes: 0,
            })?,
            depth: depth.max(result.depth).max(ty_depth),
        };
        if prefix.checked_add(fact.depth).ok_or(())? > DEPTH {
            return Err(());
        }
        self.completed.insert(name.to_owned(), fact.clone());
        Ok(fact)
    }
    /// Judges an arm, binding or result that may be a `fail`, which costs
    /// its one evaluation step and returns nothing.
    fn arm(
        &mut self,
        value: &'a Value,
        scope: &Scope<'a>,
        source: bool,
        prefix: usize,
    ) -> Check<Arm> {
        if string(get(value, "kind")?)? == "fail" {
            self.charge(prefix)?;
            exact(value, &["kind", "failure"])?;
            string(get(value, "failure")?)?;
            return Ok(Arm {
                ty: None,
                cost: Cost { steps: 1, bytes: 0 },
                depth: 0,
            });
        }
        let fact = self.expression(value, scope, source, prefix)?;
        Ok(Arm {
            ty: Some(fact.ty),
            cost: fact.cost,
            depth: fact.depth,
        })
    }
    fn expression(
        &mut self,
        value: &'a Value,
        scope: &Scope<'a>,
        source: bool,
        prefix: usize,
    ) -> Check<Fact> {
        let fact = self.judged_expression(value, scope, source, prefix)?;
        if self.shared {
            self.types
                .insert(std::ptr::from_ref(value).addr(), fact.ty.clone());
        }
        Ok(fact)
    }
    fn judged_expression(
        &mut self,
        value: &'a Value,
        scope: &Scope<'a>,
        source: bool,
        prefix: usize,
    ) -> Check<Fact> {
        self.charge(prefix)?;
        let mut cost = Cost { steps: 1, bytes: 0 };
        let mut depth = 0;
        let ty = match string(get(value, "kind")?)? {
            "fold" => return self.state_fold(value, scope, source, prefix),
            "match" => return self.variant_match(value, scope, source, prefix),
            "orderedRecord" => return self.ordered_record(value, scope, source, prefix, None),
            "variant" => return self.variant_constructor(value, scope, source, prefix),
            "local" => {
                exact(value, &["kind", "ref"])?;
                let local = get(value, "ref")?;
                let (declared, ty) = scope.get(string(get(local, "id")?)?).ok_or(())?;
                if *declared != local {
                    return Err(());
                }
                let copied = shape(ty)?.0;
                self.work = self.work.checked_sub(variants::type_nodes(ty)?).ok_or(())?;
                cost = cost.plus(copied)?;
                ty.clone()
            }
            "const" => {
                exact(value, &["kind", "value"])?;
                let literal = get(value, "value")?;
                if string(get(literal, "kind")?)? == "bytes" {
                    exact(literal, &["kind", "value"])?;
                    let Value::Bytes(bytes) = get(literal, "value")? else {
                        return Err(());
                    };
                    let length = u64::try_from(bytes.len()).map_err(|_| ())?;
                    return Ok(Fact {
                        ty: Ty::Bytes(length, length),
                        cost: cost.plus(Cost {
                            steps: 1,
                            bytes: length.checked_add(64).ok_or(())?,
                        })?,
                        depth: 0,
                    });
                }
                if string(get(literal, "kind")?)? == "bool" {
                    exact(literal, &["kind", "value"])?;
                    if !matches!(get(literal, "value")?, Value::Bool(_)) {
                        return Err(());
                    }
                    return Ok(Fact {
                        ty: Ty::Bool,
                        cost: cost.plus(Cost {
                            steps: 1,
                            bytes: 64,
                        })?,
                        depth: 0,
                    });
                }
                exact(literal, &["kind", "value", "width"])?;
                let width = string(get(literal, "width")?)?;
                if string(get(literal, "kind")?)? != "int" || !["U8", "U32", "U64"].contains(&width)
                {
                    return Err(());
                }
                let ty = self.ty(width, 0)?;
                let Ty::Word(max) = ty else {
                    return Err(());
                };
                if number(get(literal, "value")?)? > max {
                    return Err(());
                }
                cost = cost.plus(Cost {
                    steps: 1,
                    bytes: 64,
                })?;
                ty
            }
            "field" => {
                exact(value, &["kind", "base", "field"])?;
                let base = self.expression(get(value, "base")?, scope, source, prefix + 1)?;
                cost = cost.plus(base.cost)?;
                depth = base.depth + 1;
                let Ty::Record(mut fields) = base.ty else {
                    return Err(());
                };
                fields.remove(string(get(value, "field")?)?).ok_or(())?
            }
            "list" => {
                exact(value, &["kind", "values"])?;
                let values = list(get(value, "values")?)?;
                let mut item: Option<Box<Ty>> = None;
                cost.bytes = 64;
                for value in values {
                    let fact = self.expression(value, scope, source, prefix + 1)?;
                    cost = cost.plus(fact.cost)?;
                    depth = depth.max(fact.depth + 1);
                    item = Some(Box::new(match item {
                        None => fact.ty,
                        Some(previous) => union(*previous, fact.ty)?,
                    }));
                }
                Ty::List(item, u64::try_from(values.len()).map_err(|_| ())?)
            }
            "record" => {
                exact(value, &["kind", "fields"])?;
                cost.bytes = 64;
                let mut fields = BTreeMap::new();
                for (key, value) in members(get(value, "fields")?)? {
                    let key = string(key)?;
                    let fact = self.expression(value, scope, source, prefix + 1)?;
                    cost = cost.plus(fact.cost)?.plus(Cost {
                        steps: 0,
                        bytes: 64_u64.checked_add(key.len() as u64).ok_or(())?,
                    })?;
                    depth = depth.max(fact.depth + 1);
                    if fields.insert(key.to_owned(), fact.ty).is_some() {
                        return Err(());
                    }
                }
                Ty::Record(fields)
            }
            "if" => {
                exact(value, &["kind", "predicate", "then", "else"])?;
                let predicate =
                    self.predicate(get(value, "predicate")?, scope, source, prefix + 1)?;
                let checkpoint = self.path.len();
                self.path.push((get(value, "predicate")?, true));
                // As in Edict, the predicate is a fact inside the `then` arm.
                let branch = self.branch.len();
                self.branch.push(get(value, "predicate")?);
                let yes = self.arm(get(value, "then")?, scope, source, prefix + 1)?;
                self.branch.truncate(branch);
                self.path.truncate(checkpoint);
                self.path.push((get(value, "predicate")?, false));
                let no = self.arm(get(value, "else")?, scope, source, prefix + 1)?;
                self.path.truncate(checkpoint);
                cost = cost.plus(predicate.0)?.plus(yes.cost.maximum(no.cost))?;
                depth = predicate.1.max(yes.depth).max(no.depth) + 1;
                match (yes.ty, no.ty) {
                    (Some(yes), Some(no)) => union(yes, no)?,
                    (Some(only), None) | (None, Some(only)) => only,
                    (None, None) => return Err(()),
                }
            }
            "call" => {
                exact(value, &["kind", "callee", "args", "typeArgs"])?;
                let name = string(get(value, "callee")?)?;
                let arguments = list(get(value, "args")?)?;
                let types = list(get(value, "typeArgs")?)?;
                let mut actual = Vec::new();
                for argument in checked_arguments(name, arguments)? {
                    let fact = self.expression(argument, scope, source, prefix + 1)?;
                    cost = cost.plus(fact.cost)?;
                    depth = depth.max(fact.depth + 1);
                    actual.push(fact.ty);
                }
                if let Some(function) = self.functions.get(name).copied() {
                    if !types.is_empty()
                        || arguments.len() != function.params.len()
                        || (!source && function.source)
                    {
                        return Err(());
                    }
                    for (actual, parameter) in actual.iter().zip(function.params) {
                        let ty = self.ty(string(get(parameter, "type")?)?, 0)?;
                        if !includes(&ty, actual) {
                            return Err(());
                        }
                        let (_, validations, _, ty_depth) = shape(&ty)?;
                        cost = cost.plus(Cost {
                            steps: validations,
                            bytes: 0,
                        })?;
                        depth = depth.max(ty_depth + 1);
                    }
                    let result = self.function(name, prefix + 1)?;
                    cost = cost.plus(result.cost)?;
                    depth = depth.max(result.depth + 1);
                    result.ty
                } else {
                    let declared = types
                        .iter()
                        .map(|value| self.ty(string(value)?, prefix + 1))
                        .collect::<Check<Vec<_>>>()?;
                    depth = depth.max(1);
                    match (name, actual.as_slice(), declared.as_slice()) {
                        (name, actual, _) if integer_operations::is_operation(name) => {
                            let result = self.integer_operation(value, actual)?;
                            cost = cost.plus(result.cost)?;
                            depth = depth.max(result.depth + 1);
                            result.ty
                        }
                        (name, actual, declared) if option_operations::is_operation(name) => {
                            let result = self.option_operation(value, actual, declared)?;
                            cost = cost.plus(result.cost)?;
                            depth = depth.max(result.depth + 1);
                            result.ty
                        }
                        (name, actual, [])
                            if self.identity && identity::parameters(name).is_some() =>
                        {
                            let (result, charged) = identity::judge(name, actual)?;
                            cost = cost.plus(charged)?;
                            result
                        }
                        (name, actual, declared) if list_operations::is_operation(name) => {
                            let result = self.list_operation(value, actual, declared)?;
                            cost = cost.plus(result.cost)?;
                            depth = depth.max(result.depth + 1);
                            result.ty
                        }
                        ("core.bytes.isUtf8", [actual], [expected @ Ty::Bytes(_, max)])
                            if expected == actual =>
                        {
                            cost = cost.plus(Cost {
                                steps: max.checked_add(2).ok_or(())?,
                                bytes: 64,
                            })?;
                            Ty::Bool
                        }
                        ("core.bytes.count", [actual], [expected @ Ty::Bytes(_, max)])
                            if expected == actual =>
                        {
                            // One complete scan plus the materialized one-byte needle.
                            cost = cost.plus(Cost {
                                steps: max.checked_add(3).ok_or(())?,
                                bytes: 128,
                            })?;
                            Ty::Word(u64::MAX)
                        }
                        (
                            "core.bytes.at",
                            [actual, Ty::Word(index_max)],
                            [expected @ Ty::Bytes(min, _)],
                        ) if includes(expected, actual) && *index_max == u64::MAX => {
                            if !byte_at::valid(
                                &types[0],
                                arguments,
                                *min,
                                &self.proven,
                                &self.path,
                                &mut self.work,
                            )? {
                                return Err(());
                            }
                            cost = cost.plus(Cost {
                                steps: 3,
                                bytes: 64,
                            })?;
                            Ty::Word(u64::from(u8::MAX))
                        }
                        ("core.bytes.length", [actual], [expected @ Ty::Bytes(_, _)])
                            if includes(expected, actual) =>
                        {
                            cost = cost.plus(Cost {
                                steps: 2,
                                bytes: 64,
                            })?;
                            Ty::Word(u64::MAX)
                        }
                        (
                            "core.bytes.concat",
                            [left, right],
                            [a @ Ty::Bytes(a_min, a_max), b @ Ty::Bytes(b_min, b_max)],
                        ) if includes(a, left) && includes(b, right) => {
                            let min = a_min.checked_add(*b_min).ok_or(())?;
                            let max = a_max.checked_add(*b_max).ok_or(())?;
                            cost = cost.plus(Cost {
                                steps: max.checked_add(3).ok_or(())?,
                                bytes: max.checked_add(64).ok_or(())?,
                            })?;
                            Ty::Bytes(min, max)
                        }
                        ("core.integer.add", [left, right], [expected @ Ty::Word(max)])
                            if left == expected
                                && right == expected
                                && matches!(*max, 4_294_967_295 | 18_446_744_073_709_551_615) =>
                        {
                            let counts = self.count_maxima(arguments)?;
                            let facts = unsigned_addition::Facts {
                                predicates: &self.proven,
                                locals: &self.bound,
                                counts: &counts,
                            };
                            // The `then`-arm predicates are read only when the
                            // dominating facts do not prove the sum.
                            let cap =
                                match unsigned_addition::prove(value, *max, &facts, &mut self.work)
                                {
                                    Err(()) if !self.branch.is_empty() => {
                                        let predicates: Vec<&Value> = self
                                            .proven
                                            .iter()
                                            .chain(&self.branch)
                                            .copied()
                                            .collect();
                                        let facts = unsigned_addition::Facts {
                                            predicates: &predicates,
                                            locals: &self.bound,
                                            counts: &counts,
                                        };
                                        unsigned_addition::prove(
                                            value,
                                            *max,
                                            &facts,
                                            &mut self.work,
                                        )?
                                    }
                                    judged => judged?,
                                };
                            self.proven_sum = Some((std::ptr::from_ref(value).addr(), cap));
                            cost = cost.plus(Cost {
                                steps: 3,
                                bytes: 64,
                            })?;
                            expected.clone()
                        }
                        ("core.integer.subtract", [left, right], [expected @ Ty::Word(max)])
                            if includes(expected, left)
                                && includes(expected, right)
                                && matches!(*max, 4_294_967_295 | 18_446_744_073_709_551_615) =>
                        {
                            if !self.ordered(&arguments[0], &arguments[1])? {
                                return Err(());
                            }
                            cost = cost.plus(Cost {
                                steps: 3,
                                bytes: 64,
                            })?;
                            expected.clone()
                        }
                        (
                            "core.bytes.slice",
                            [actual, Ty::Word(a), Ty::Word(b)],
                            [expected @ Ty::Bytes(min, max)],
                        ) if *a == u64::MAX && *b == u64::MAX && includes(expected, actual) => {
                            // Literal offsets within the guaranteed minimum length need
                            // no fact; any other offsets need start <= end <= len(bytes).
                            let copied = match (literal(&arguments[1]), literal(&arguments[2])) {
                                (Ok(start), Ok(end)) if start <= end && end <= *min => end - start,
                                _ => {
                                    let length = order::length_of(&types[0], &arguments[0]);
                                    if !self.ordered(&arguments[2], &arguments[1])?
                                        || !self.ordered(&length, &arguments[2])?
                                    {
                                        return Err(());
                                    }
                                    *max
                                }
                            };
                            cost = cost.plus(Cost {
                                steps: copied.checked_add(4).ok_or(())?,
                                bytes: copied.checked_add(64).ok_or(())?,
                            })?;
                            // As in Edict, a slice keeps its operand's maximum and no minimum.
                            Ty::Bytes(0, *max)
                        }
                        _ => return Err(()),
                    }
                }
            }
            _ => return Err(()),
        };
        if prefix.checked_add(depth).ok_or(())? > DEPTH {
            return Err(());
        }
        Ok(Fact { ty, cost, depth })
    }
    fn predicate(
        &mut self,
        value: &'a Value,
        scope: &Scope<'a>,
        source: bool,
        prefix: usize,
    ) -> Check<(Cost, usize)> {
        self.charge(prefix)?;
        match string(get(value, "kind")?)? {
            "not" => {
                exact(value, &["kind", "value"])?;
                let (cost, height) =
                    self.predicate(get(value, "value")?, scope, source, prefix + 1)?;
                return Ok((cost.plus(Cost { steps: 1, bytes: 0 })?, height + 1));
            }
            "all" | "any" => {
                exact(value, &["kind", "values"])?;
                let values = list(get(value, "values")?)?;
                if values.is_empty() {
                    return Err(());
                }
                let mut cost = Cost { steps: 1, bytes: 0 };
                let mut height = 0;
                let inherited = self.proven.len();
                let path_start = self.path.len();
                let conjunction = string(get(value, "kind")?)? == "all";
                for value in values {
                    let (child, depth) = self.predicate(value, scope, source, prefix + 1)?;
                    cost = cost.plus(child)?;
                    height = height.max(depth);
                    if conjunction {
                        self.proven.push(value);
                    }
                    self.path.push((value, conjunction));
                }
                self.proven.truncate(inherited);
                self.path.truncate(path_start);
                return Ok((cost, height + 1));
            }
            _ => {}
        }
        exact(value, &["kind", "op", "left", "right"])?;
        if string(get(value, "kind")?)? != "compare" {
            return Err(());
        }
        let left = self.expression(get(value, "left")?, scope, source, prefix + 1)?;
        let right = self.expression(get(value, "right")?, scope, source, prefix + 1)?;
        match (&left.ty, &right.ty) {
            (Ty::Nominal(..), _) | (_, Ty::Nominal(..)) if left.ty != right.ty => return Err(()),
            _ => {}
        }
        let extra = match (
            string(get(value, "op")?)?,
            left.ty.representation(),
            right.ty.representation(),
        ) {
            ("==" | "!=", Ty::Bool, Ty::Bool) => 0,
            ("==" | "!=", Ty::Bytes(_, a), Ty::Bytes(_, b)) => (*a).max(*b),
            ("==" | "!=" | "<" | "<=" | ">" | ">=", Ty::Word(a), Ty::Word(b)) if a == b => 0,
            _ => return Err(()),
        };
        Ok((
            left.cost.plus(right.cost)?.plus(Cost {
                steps: extra.checked_add(1).ok_or(())?,
                bytes: 0,
            })?,
            left.depth.max(right.depth) + 1,
        ))
    }
    fn intent(&mut self, intent: &'a Value, read: bool) -> Check<()> {
        let (cost, output) = self.intent_cost(intent, read)?;
        let budget = get(intent, "coreEvaluationBudget")?;
        if cost.steps > number(get(budget, "maxSteps")?)?
            || cost.bytes > number(get(budget, "maxAllocatedBytes")?)?
            || output > number(get(budget, "maxOutputBytes")?)?
        {
            return Err(());
        }
        Ok(())
    }
    /// The worst-case whole-intent cost and output bytes, before the budget.
    fn intent_cost(&mut self, intent: &'a Value, read: bool) -> Check<(Cost, u64)> {
        self.proven.clear();
        self.branch.clear();
        self.path.clear();
        self.bound.clear();
        let body = get(intent, "body")?;
        exact(body, &["locals", "nodes", "result"])?;
        let mut pending = BTreeMap::new();
        for declaration in list(get(body, "locals")?)? {
            exact(declaration, &["id", "type", "alphaName"])?;
            string(get(declaration, "alphaName")?)?;
            self.ty(string(get(declaration, "type")?)?, 0)?;
            if pending
                .insert(string(get(declaration, "id")?)?, declaration)
                .is_some()
            {
                return Err(());
            }
        }
        let input = pending.remove("arg.0").ok_or(())?;
        if get(input, "type")? != get(intent, "input")? {
            return Err(());
        }
        let mut scope = BTreeMap::new();
        let ty = self.declaration(input, &mut scope)?;
        if option_operations::holds_option(&ty) {
            return Err(());
        }
        let (copy, validation, _, _) = shape(&ty)?;
        let mut cost = copy.plus(Cost {
            steps: validation,
            bytes: 0,
        })?;
        if let Some(basis) = super::map_field(intent, "basis") {
            let checked = self.expression(basis, &scope, true, 0)?;
            // The pure profile retains basis authority without executing it.
            if read {
                cost = cost.plus(checked.cost)?;
            }
        } else if read {
            return Err(());
        }
        for constraint in list(get(intent, "inputConstraints")?)? {
            cost = cost.plus(
                self.predicate(get(constraint, "predicate")?, &scope, true, 0)?
                    .0,
            )?;
            self.proven.push(get(constraint, "predicate")?);
        }
        for node in list(get(body, "nodes")?)? {
            if read {
                cost = cost.plus(Cost { steps: 1, bytes: 0 })?;
            }
            let kind = string(get(node, "kind")?)?;
            if kind == "let" || (read && kind == "effect") {
                let binding = get(node, "binding")?;
                if pending.remove(string(get(binding, "id")?)?) != Some(binding) {
                    return Err(());
                }
            }
            match kind {
                "let" => {
                    exact(node, &["kind", "binding", "value"])?;
                    let fact = self.expression(get(node, "value")?, &scope, true, 0)?;
                    let ty = self.declaration(get(node, "binding")?, &mut scope)?;
                    if !includes(&ty, &fact.ty) {
                        return Err(());
                    }
                    self.record_bound(get(node, "binding")?, get(node, "value")?, &ty)?;
                    cost = cost.plus(fact.cost)?.plus(Cost {
                        steps: shape(&ty)?.1,
                        bytes: 0,
                    })?;
                }
                "effect" if read => {
                    cost =
                        cost.plus(self.expression(get(node, "input")?, &scope, true, 0)?.cost)?;
                    let declared = self.declaration(get(node, "binding")?, &mut scope)?;
                    cost = cost.plus(read_cost::read_cost(
                        &declared,
                        &self.completed,
                        self.edge_scans,
                    )?)?;
                }
                "require" if read => {
                    cost =
                        cost.plus(self.predicate(get(node, "predicate")?, &scope, true, 0)?.0)?;
                }
                _ => return Err(()),
            }
        }
        // Failure-handler declarations on the read route are checked by its
        // full ordered relation; a pure intent has no other declaration owner.
        if !read && !pending.is_empty() {
            return Err(());
        }
        let result = self.expression(get(body, "result")?, &scope, true, 0)?;
        let expected = self.ty(string(get(intent, "output")?)?, 0)?;
        if option_operations::holds_option(&expected) || !includes(&expected, &result.ty) {
            return Err(());
        }
        let (scratch, validations, output, _) = shape(&expected)?;
        cost = cost.plus(result.cost)?.plus(scratch)?.plus(Cost {
            steps: validations,
            bytes: 0,
        })?;
        Ok((cost, output))
    }
}
fn shape(ty: &Ty) -> Check<(Cost, u64, u64, usize)> {
    match ty {
        // Nominal identity is static authority, not an extra runtime value cell.
        Ty::Nominal(_, representation) => shape(representation),
        Ty::Variant { identity, cases } => variants::shape(identity, cases),
        Ty::Option(item) => {
            // Absent is one cell; present is one cell holding the item.
            let (copy, validations, encoded, height) = shape(item)?;
            Ok((
                Cost {
                    steps: copy.steps.checked_add(1).ok_or(())?,
                    bytes: copy.bytes.checked_add(64).ok_or(())?,
                },
                validations.checked_add(1).ok_or(())?,
                encoded.checked_add(9).ok_or(())?,
                height + 1,
            ))
        }
        Ty::Bool => Ok((
            Cost {
                steps: 1,
                bytes: 64,
            },
            1,
            1,
            0,
        )),
        Ty::Word(_) => Ok((
            Cost {
                steps: 1,
                bytes: 64,
            },
            1,
            9,
            0,
        )),
        Ty::Bytes(_, max) => Ok((
            Cost {
                steps: 1,
                bytes: max.checked_add(64).ok_or(())?,
            },
            1,
            max.checked_add(9).ok_or(())?,
            0,
        )),
        Ty::List(item, max) => {
            let Some(item) = item else {
                if *max != 0 {
                    return Err(());
                }
                return Ok((
                    Cost {
                        steps: 1,
                        bytes: 64,
                    },
                    1,
                    9,
                    0,
                ));
            };
            let (copy, validations, encoded, height) = shape(item)?;
            Ok((
                Cost {
                    steps: copy
                        .steps
                        .checked_mul(*max)
                        .and_then(|v| v.checked_add(1))
                        .ok_or(())?,
                    bytes: copy
                        .bytes
                        .checked_mul(*max)
                        .and_then(|v| v.checked_add(64))
                        .ok_or(())?,
                },
                validations
                    .checked_mul(*max)
                    .and_then(|v| v.checked_add(1))
                    .ok_or(())?,
                encoded
                    .checked_mul(*max)
                    .and_then(|v| v.checked_add(9))
                    .ok_or(())?,
                if *max == 0 { 0 } else { height + 1 },
            ))
        }
        Ty::Record(fields) => {
            let mut cost = Cost {
                steps: 1,
                bytes: 64,
            };
            let mut validations = 1_u64;
            let mut encoded = 9_u64;
            let mut depth = 0;
            for (name, ty) in fields {
                let (child, validation, bytes, child_depth) = shape(ty)?;
                cost = cost.plus(child)?.plus(Cost {
                    steps: 1,
                    bytes: 64_u64.checked_add(name.len() as u64).ok_or(())?,
                })?;
                validations = validations.checked_add(validation).ok_or(())?;
                encoded = encoded
                    .checked_add(9)
                    .and_then(|v| v.checked_add(name.len() as u64))
                    .and_then(|v| v.checked_add(bytes))
                    .ok_or(())?;
                depth = depth.max(child_depth + 1);
            }
            Ok((cost, validations, encoded, depth))
        }
    }
}
fn includes(expected: &Ty, actual: &Ty) -> bool {
    match (expected, actual) {
        (Ty::Bytes(a, b), Ty::Bytes(c, d)) => a <= c && d <= b,
        (Ty::List(a, max), Ty::List(b, count)) => {
            count <= max
                && match (a, b) {
                    (_, None) => *count == 0,
                    (Some(a), Some(b)) => includes(a, b),
                    (None, Some(_)) => false,
                }
        }
        (Ty::Option(a), Ty::Option(b)) => includes(a, b),
        (Ty::Record(a), Ty::Record(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(name, ty)| b.get(name).is_some_and(|actual| includes(ty, actual)))
        }
        _ => expected == actual,
    }
}
fn union(left: Ty, right: Ty) -> Check<Ty> {
    match (left, right) {
        (Ty::Bytes(a, b), Ty::Bytes(c, d)) => Ok(Ty::Bytes(a.min(c), b.max(d))),
        (Ty::List(a, n), Ty::List(b, m)) => Ok(Ty::List(
            match (a, b) {
                (Some(a), Some(b)) => Some(Box::new(union(*a, *b)?)),
                (a, b) => a.or(b),
            },
            n.max(m),
        )),
        (Ty::Option(a), Ty::Option(b)) => Ok(Ty::Option(Box::new(union(*a, *b)?))),
        (Ty::Record(a), Ty::Record(mut b)) if a.keys().eq(b.keys()) => {
            let mut fields = BTreeMap::new();
            for (key, value) in a {
                let other = b.remove(&key).ok_or(())?;
                fields.insert(key, union(value, other)?);
            }
            Ok(Ty::Record(fields))
        }
        (a, b) if a == b => Ok(a),
        _ => Err(()),
    }
}
fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && value
            .bytes()
            .enumerate()
            .all(|(i, c)| c == b'_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()))
}
fn get<'a>(value: &'a Value, name: &str) -> Check<&'a Value> {
    super::map_field(value, name).ok_or(())
}
fn members(value: &Value) -> Check<&[(Value, Value)]> {
    if let Value::Map(values) = value {
        Ok(values)
    } else {
        Err(())
    }
}
fn list(value: &Value) -> Check<&[Value]> {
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
fn number(value: &Value) -> Check<u64> {
    if let Value::Integer(value) = value {
        u64::try_from(*value).map_err(|_| ())
    } else {
        Err(())
    }
}
fn decimal(value: &str) -> Check<u64> {
    let parsed: u64 = value.parse().map_err(|_| ())?;
    if parsed.to_string() != value {
        return Err(());
    }
    Ok(parsed)
}
/// A count's needle is a Core constant of exactly one byte, checked
/// structurally and excluded from ordinary expression typing.
pub(super) fn checked_arguments<'a>(name: &str, arguments: &'a [Value]) -> Check<&'a [Value]> {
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
fn literal(value: &Value) -> Check<u64> {
    if string(get(value, "kind")?)? != "const" {
        return Err(());
    }
    number(get(get(value, "value")?, "value")?)
}
fn exact(value: &Value, names: &[&str]) -> Check<()> {
    let fields = members(value)?;
    if fields.len() != names.len()
        || fields
            .iter()
            .any(|(key, _)| !names.contains(&string(key).unwrap_or("")))
    {
        return Err(());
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
    /// flyingrobots/echo#1101: text that cannot be a `named-ref` (whitespace
    /// or any of `<>,:=`) is never looked up in `types`, as `warp-core`'s
    /// `Parser::ty` refuses it; a well-formed name is the control.
    #[test]
    fn source_functions_refuse_type_text_that_is_not_a_named_ref() {
        let core_with = |name: &str| {
            let parameter = map([
                ("id", Value::Text("arg.0".into())),
                ("type", Value::Text(name.into())),
                ("alphaName", Value::Text("value".into())),
            ]);
            map([
                ("coordinate", Value::Text("example@1".into())),
                (
                    "types",
                    Value::Map(vec![(
                        Value::Text(name.trim_start_matches("example@1.").into()),
                        map([
                            ("kind", Value::Text("Bytes".into())),
                            ("max", Value::Integer(7)),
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
                            ("returnType", Value::Text(name.into())),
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
            ])
        };
        let exports = map([
            ("effects", Value::Array(vec![])),
            ("pureFunctions", Value::Array(vec![])),
        ]);
        assert!(validate(&core_with("Payload"), &exports, false, 0).is_ok());
        for name in [
            "Bytes<max=7",
            "Option<X",
            "example@1.Option<X>",
            "Foo:Bar",
            "A B",
        ] {
            assert!(
                validate(&core_with(name), &exports, false, 0).is_err(),
                "{name}"
            );
        }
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
