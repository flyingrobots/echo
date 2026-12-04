// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The call-site half of function preconditions: the facts at each Core
//! position, and the re-proof of every call to a precondition-bearing
//! function from them. See the parent module for the rules.
use super::{field, has_exactly, items, text, Contract, Judged, Refusal, MAX_NESTING, MAX_WORK};
use crate::certificate::Leaf;
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

/// A fact that dominates a Core position: a predicate known to hold, or one
/// known not to hold.
#[derive(Clone, Copy)]
enum Fact<'v> {
    Holds(&'v Value),
    Negated(&'v Value),
}

/// Re-proves every call to a function of `contracts` in `core`, and refuses a
/// precondition-bearing fold step. `contracts` holds, by callee coordinate,
/// exactly the functions whose preconditions are nonempty; with none, nothing
/// is walked and nothing is spent.
///
/// Returns, per call in walk order, how each leaf obligation was discharged
/// (the typing certificate's `calls` table).
pub fn check_calls(
    core: &Value,
    contracts: &BTreeMap<String, Contract<'_>>,
) -> Judged<Vec<Vec<Leaf>>> {
    walk_calls(core, contracts, None)
}

/// Checks every call to a function of `contracts` in `core` against the
/// certified leaves `cited` (one entry per call, in walk order): each leaf
/// obligation tests only the one fact and conjunct its leaf names, so the
/// check does no search. Refuses when a leaf does not prove its obligation
/// or the entries do not match the calls one for one.
pub fn check_calls_cited(
    core: &Value,
    contracts: &BTreeMap<String, Contract<'_>>,
    cited: Vec<Vec<Leaf>>,
) -> Judged<()> {
    walk_calls(core, contracts, Some(cited)).map(|_| ())
}

fn walk_calls(
    core: &Value,
    contracts: &BTreeMap<String, Contract<'_>>,
    cited: Option<Vec<Vec<Leaf>>>,
) -> Judged<Vec<Vec<Leaf>>> {
    if contracts.is_empty() {
        return match cited {
            Some(cited) if !cited.is_empty() => Err(Refusal::Unproven),
            _ => Ok(Vec::new()),
        };
    }
    let coordinate = text(core, "coordinate").ok_or(Refusal::Malformed)?;
    let mut walk = Walk {
        contracts,
        work: MAX_WORK,
        params: &[],
        args: &[],
        leaves: Vec::new(),
        calls: Vec::new(),
        cited: cited.map(Vec::into_iter),
        current: Vec::new().into_iter(),
    };
    if let Some(Value::Map(functions)) = field(core, "functions") {
        for (name, function) in functions {
            let Value::Text(name) = name else {
                return Err(Refusal::Malformed);
            };
            let mut facts: Vec<Fact<'_>> = contracts
                .get(&format!("{coordinate}.{name}"))
                .map_or(&[][..], |contract| contract.preconditions)
                .iter()
                .map(Fact::Holds)
                .collect();
            walk.position(
                field(function, "body").ok_or(Refusal::Malformed)?,
                &mut facts,
                0,
            )?;
        }
    }
    let Some(Value::Map(intents)) = field(core, "intents") else {
        return Err(Refusal::Malformed);
    };
    for (_, intent) in intents {
        if let Some(basis) = field(intent, "basis") {
            walk.position(basis, &mut Vec::new(), 0)?;
        }
        let constraints = items(intent, "inputConstraints")?
            .iter()
            .map(|constraint| field(constraint, "predicate").ok_or(Refusal::Malformed))
            .collect::<Judged<Vec<_>>>()?;
        for predicate in &constraints {
            walk.position(predicate, &mut Vec::new(), 0)?;
        }
        let mut facts = constraints.into_iter().map(Fact::Holds).collect();
        walk.position(
            field(intent, "body").ok_or(Refusal::Malformed)?,
            &mut facts,
            0,
        )?;
    }
    if walk
        .cited
        .as_mut()
        .is_some_and(|cited| cited.next().is_some())
    {
        return Err(Refusal::Unproven);
    }
    Ok(walk.calls)
}

/// One module's call-site walk, and the substitution of the call being
/// re-proven: `params[N]` reads as `args[N]`.
struct Walk<'c, 'v> {
    contracts: &'c BTreeMap<String, Contract<'v>>,
    work: usize,
    params: &'v [Value],
    args: &'v [Value],
    /// The leaves of the call being re-proven.
    leaves: Vec<Leaf>,
    /// The leaves of each call re-proven so far.
    calls: Vec<Vec<Leaf>>,
    /// Checking: the certified leaves of the calls not yet reached.
    cited: Option<std::vec::IntoIter<Vec<Leaf>>>,
    /// Checking: the certified leaves of the call being re-proven.
    current: std::vec::IntoIter<Leaf>,
}

/// A Core value read either as written or, inside a callee's precondition,
/// with the call's arguments for its parameters.
#[derive(Clone, Copy)]
struct View<'v> {
    value: &'v Value,
    substituted: bool,
}
impl<'v> View<'v> {
    const fn plain(value: &'v Value) -> Self {
        Self {
            value,
            substituted: false,
        }
    }
    const fn inside(self, value: &'v Value) -> Self {
        Self {
            value,
            substituted: self.substituted,
        }
    }
}

impl<'v> Walk<'_, 'v> {
    fn spend(&mut self, units: usize) -> Judged<()> {
        self.work = self.work.checked_sub(units).ok_or(Refusal::Unproven)?;
        Ok(())
    }

    /// Walks one Core position under `facts`, re-proving each call it holds.
    fn position(
        &mut self,
        value: &'v Value,
        facts: &mut Vec<Fact<'v>>,
        depth: usize,
    ) -> Judged<()> {
        self.spend(1)?;
        if depth > MAX_NESTING {
            return Err(Refusal::Malformed);
        }
        let fields = match value {
            Value::Array(values) => {
                return values
                    .iter()
                    .try_for_each(|item| self.position(item, facts, depth + 1));
            }
            Value::Map(fields) => fields,
            _ => return Ok(()),
        };
        match text(value, "kind") {
            Some("if") => {
                let (Some(predicate), Some(then), Some(otherwise)) = (
                    field(value, "predicate"),
                    field(value, "then"),
                    field(value, "else"),
                ) else {
                    return Err(Refusal::Malformed);
                };
                self.position(predicate, facts, depth + 1)?;
                facts.push(Fact::Holds(predicate));
                let then = self.position(then, facts, depth + 1);
                facts.pop();
                then?;
                facts.push(Fact::Negated(predicate));
                let otherwise = self.position(otherwise, facts, depth + 1);
                facts.pop();
                return otherwise;
            }
            Some(kind @ ("all" | "any")) => {
                let values = items(value, "values")?;
                let inherited = facts.len();
                let mut judged = Ok(());
                for item in values {
                    judged = self.position(item, facts, depth + 1);
                    if judged.is_err() {
                        break;
                    }
                    facts.push(if kind == "all" {
                        Fact::Holds(item)
                    } else {
                        Fact::Negated(item)
                    });
                }
                facts.truncate(inherited);
                return judged;
            }
            Some("call") => {
                if let Some(contract) =
                    text(value, "callee").and_then(|callee| self.contracts.get(callee))
                {
                    let contract = *contract;
                    self.call(contract, items(value, "args")?, facts)?;
                }
            }
            // `fold` calls its step with no call site to prove at.
            Some("fold")
                if text(value, "step").is_some_and(|step| self.contracts.contains_key(step)) =>
            {
                return Err(Refusal::Malformed);
            }
            _ => {}
        }
        fields
            .iter()
            .try_for_each(|(_, item)| self.position(item, facts, depth + 1))
    }

    /// Requires every precondition of `contract`, instantiated with `args`,
    /// to follow from `facts`.
    fn call(
        &mut self,
        contract: Contract<'v>,
        args: &'v [Value],
        facts: &[Fact<'v>],
    ) -> Judged<()> {
        if args.len() != contract.params.len() {
            return Err(Refusal::Malformed);
        }
        (self.params, self.args) = (contract.params, args);
        if let Some(cited) = &mut self.cited {
            self.current = cited.next().ok_or(Refusal::Unproven)?.into_iter();
        }
        let mut judged = Ok(());
        for precondition in contract.preconditions {
            let obligation = View {
                value: precondition,
                substituted: true,
            };
            match self.discharged(obligation, facts) {
                Ok(true) => {}
                Ok(false) => judged = Err(Refusal::Unproven),
                Err(refusal) => judged = Err(refusal),
            }
            if judged.is_err() {
                break;
            }
        }
        (self.params, self.args) = (&[], &[]);
        if judged.is_ok() && self.cited.is_some() && self.current.next().is_some() {
            judged = Err(Refusal::Unproven);
        }
        let leaves = std::mem::take(&mut self.leaves);
        self.calls.push(leaves);
        judged
    }

    /// The value a view reads: an argument where a substituted parameter is.
    fn resolve(&self, view: View<'v>) -> View<'v> {
        if view.substituted
            && text(view.value, "kind") == Some("local")
            && has_exactly(view.value, &["kind", "ref"])
        {
            if let Some(reference) = field(view.value, "ref") {
                if let Some(index) = self.params.iter().position(|param| param == reference) {
                    if let Some(argument) = self.args.get(index) {
                        return View::plain(argument);
                    }
                }
            }
        }
        view
    }

    /// Structural equality of two views, independent of map entry order.
    fn equal(&mut self, left: View<'v>, right: View<'v>) -> Judged<bool> {
        let (left, right) = (self.resolve(left), self.resolve(right));
        self.spend(1)?;
        match (left.value, right.value) {
            (Value::Map(a), Value::Map(b)) => {
                if a.len() != b.len() {
                    return Ok(false);
                }
                for (key, value) in a {
                    let Some((_, other)) = b.iter().find(|(other, _)| other == key) else {
                        return Ok(false);
                    };
                    if !self.equal(left.inside(value), right.inside(other))? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Value::Array(a), Value::Array(b)) => {
                if a.len() != b.len() {
                    return Ok(false);
                }
                for (value, other) in a.iter().zip(b) {
                    if !self.equal(left.inside(value), right.inside(other))? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (a, b) => Ok(a == b),
        }
    }

    /// Whether the instantiated `obligation` follows from `facts`.
    fn discharged(&mut self, obligation: View<'v>, facts: &[Fact<'v>]) -> Judged<bool> {
        let value = obligation.value;
        match (text(value, "kind"), text(value, "op")) {
            (Some("true"), _) => {
                if self.cited.is_some() {
                    return Ok(self.current.next() == Some(None));
                }
                self.leaves.push(None);
                Ok(true)
            }
            (Some("all"), _) => {
                for item in items(value, "values")? {
                    if !self.discharged(obligation.inside(item), facts)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Some("compare"), Some(op @ ("<=" | ">="))) => {
                let (Some(left), Some(right)) = (field(value, "left"), field(value, "right"))
                else {
                    return Err(Refusal::Malformed);
                };
                let (left, right) = (obligation.inside(left), obligation.inside(right));
                let (big, small) = if op == "<=" {
                    (right, left)
                } else {
                    (left, right)
                };
                if self.cited.is_some() {
                    let leaf = self.current.next().ok_or(Refusal::Unproven)?;
                    return self.ordered_cited(big, small, facts, leaf);
                }
                let leaf = if op == "<=" {
                    self.ordered(right, left, facts)?
                } else {
                    self.ordered(left, right, facts)?
                };
                Ok(leaf.map(|leaf| self.leaves.push(leaf)).is_some())
            }
            _ if self.cited.is_some() => {
                let Some(Some((at, path))) = self.current.next() else {
                    return Err(Refusal::Unproven);
                };
                let fact = *facts.get(at).ok_or(Refusal::Unproven)?;
                self.contains_cited(fact, obligation, &path)
            }
            _ => {
                for (index, fact) in facts.iter().enumerate() {
                    let mut path = Vec::new();
                    if self.contains(*fact, obligation, &mut path)? {
                        self.leaves.push(Some((index, path)));
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    /// The conjunct of `fact` that `path` names through nested `all`s.
    fn conjunct(&mut self, fact: &'v Value, path: &[usize]) -> Judged<&'v Value> {
        let mut at = fact;
        for &index in path {
            self.spend(1)?;
            if text(at, "kind") != Some("all") {
                return Err(Refusal::Unproven);
            }
            at = items(at, "values")?.get(index).ok_or(Refusal::Unproven)?;
        }
        Ok(at)
    }

    /// Checking: `big >= small` from its certified leaf alone: without a
    /// fact, or from the one comparison the leaf names.
    fn ordered_cited(
        &mut self,
        big: View<'v>,
        small: View<'v>,
        facts: &[Fact<'v>],
        leaf: Leaf,
    ) -> Judged<bool> {
        let Some((at, path)) = leaf else {
            if self.equal(big, small)? {
                return Ok(true);
            }
            let (high, low) = (self.literal(big), self.literal(small));
            return Ok(low == Some(0) || matches!((high, low), (Some(a), Some(b)) if a >= b));
        };
        let Some(Fact::Holds(fact)) = facts.get(at).copied() else {
            return Ok(false);
        };
        let comparison = self.conjunct(fact, &path)?;
        if text(comparison, "kind") != Some("compare") {
            return Ok(false);
        }
        self.orders(comparison, big, small, &mut Vec::new())
    }

    /// Checking: whether the one conjunct of `fact` that `path` names proves
    /// the non-order `wanted`.
    fn contains_cited(&mut self, fact: Fact<'v>, wanted: View<'v>, path: &[usize]) -> Judged<bool> {
        match fact {
            Fact::Negated(_) if !path.is_empty() => Ok(false),
            Fact::Negated(_) => self.contains(fact, wanted, &mut Vec::new()),
            Fact::Holds(fact) => {
                let conjunct = self.conjunct(fact, path)?;
                self.spend(1)?;
                Ok(self.equal(View::plain(conjunct), wanted)? || self.mirrors(conjunct, wanted)?)
            }
        }
    }

    /// The order proof of unsigned subtraction and `slice`: `big >= small`.
    /// Returns its leaf, or `None` when nothing proves it.
    fn ordered(
        &mut self,
        big: View<'v>,
        small: View<'v>,
        facts: &[Fact<'v>],
    ) -> Judged<Option<Leaf>> {
        if self.equal(big, small)? {
            return Ok(Some(None));
        }
        let (high, low) = (self.literal(big), self.literal(small));
        if low == Some(0) || matches!((high, low), (Some(a), Some(b)) if a >= b) {
            return Ok(Some(None));
        }
        for (index, fact) in facts.iter().enumerate() {
            self.spend(1)?;
            if let Fact::Holds(fact) = fact {
                let mut path = Vec::new();
                if self.orders(fact, big, small, &mut path)? {
                    return Ok(Some(Some((index, path))));
                }
            }
        }
        Ok(None)
    }

    /// Whether the fact, or a conjunct of it at any depth, orders
    /// `big >= small`; `path` receives the conjunct indices that lead there.
    fn orders(
        &mut self,
        fact: &'v Value,
        big: View<'v>,
        small: View<'v>,
        path: &mut Vec<usize>,
    ) -> Judged<bool> {
        self.spend(1)?;
        match (text(fact, "kind"), text(fact, "op")) {
            (Some("all"), _) => {
                for (at, item) in items(fact, "values")?.iter().enumerate() {
                    path.push(at);
                    if self.orders(item, big, small, path)? {
                        return Ok(true);
                    }
                    path.pop();
                }
                Ok(false)
            }
            (Some("compare"), Some(op)) => {
                let (Some(left), Some(right)) = (field(fact, "left"), field(fact, "right")) else {
                    return Err(Refusal::Malformed);
                };
                let (left, right) = (View::plain(left), View::plain(right));
                Ok(match op {
                    "<" | "<=" => self.equal(left, small)? && self.equal(right, big)?,
                    ">" | ">=" => self.equal(left, big)? && self.equal(right, small)?,
                    "==" => {
                        (self.equal(left, big)? && self.equal(right, small)?)
                            || (self.equal(left, small)? && self.equal(right, big)?)
                    }
                    _ => false,
                })
            }
            _ => Ok(false),
        }
    }

    /// Whether `fact` proves the non-order `wanted`: it is the same predicate,
    /// the same comparison mirrored, or, for a holding `all`, a conjunct of it
    /// does at any depth. A negated fact proves only the identical negation.
    /// `path` receives the conjunct indices that lead to the proving one.
    fn contains(
        &mut self,
        fact: Fact<'v>,
        wanted: View<'v>,
        path: &mut Vec<usize>,
    ) -> Judged<bool> {
        self.spend(1)?;
        match fact {
            Fact::Negated(fact) => {
                let negation = text(wanted.value, "kind") == Some("not")
                    && has_exactly(wanted.value, &["kind", "value"]);
                match field(wanted.value, "value") {
                    Some(inner) if negation => self.equal(View::plain(fact), wanted.inside(inner)),
                    _ => Ok(false),
                }
            }
            Fact::Holds(fact) => {
                if self.equal(View::plain(fact), wanted)? || self.mirrors(fact, wanted)? {
                    return Ok(true);
                }
                if text(fact, "kind") == Some("all") {
                    for (at, item) in items(fact, "values")?.iter().enumerate() {
                        path.push(at);
                        if self.contains(Fact::Holds(item), wanted, path)? {
                            return Ok(true);
                        }
                        path.pop();
                    }
                }
                Ok(false)
            }
        }
    }

    /// Whether `wanted` is the comparison `fact` with its operands swapped and
    /// its operator mirrored (`a < b` and `b > a`; `a == b` and `b == a`).
    fn mirrors(&mut self, fact: &'v Value, wanted: View<'v>) -> Judged<bool> {
        let compare = |value: &Value| {
            text(value, "kind") == Some("compare")
                && has_exactly(value, &["kind", "op", "left", "right"])
        };
        if !compare(fact) || !compare(wanted.value) {
            return Ok(false);
        }
        let mirrored = match text(fact, "op") {
            Some("<") => ">",
            Some(">") => "<",
            Some("<=") => ">=",
            Some(">=") => "<=",
            Some("==") => "==",
            Some("!=") => "!=",
            _ => return Ok(false),
        };
        let (Some(left), Some(right), Some(wanted_left), Some(wanted_right)) = (
            field(fact, "left"),
            field(fact, "right"),
            field(wanted.value, "left"),
            field(wanted.value, "right"),
        ) else {
            return Ok(false);
        };
        Ok(text(wanted.value, "op") == Some(mirrored)
            && self.equal(View::plain(left), wanted.inside(wanted_right))?
            && self.equal(View::plain(right), wanted.inside(wanted_left))?)
    }

    /// A `U32` or `U64` integer literal, read through a substitution.
    fn literal(&self, view: View<'v>) -> Option<u64> {
        let value = self.resolve(view).value;
        if text(value, "kind") != Some("const") {
            return None;
        }
        let literal = field(value, "value")?;
        if text(literal, "kind") != Some("int") {
            return None;
        }
        let Some(Value::Integer(number)) = field(literal, "value") else {
            return None;
        };
        match text(literal, "width")? {
            "U32" => u32::try_from(*number).ok().map(u64::from),
            "U64" => u64::try_from(*number).ok(),
            _ => None,
        }
    }
}
