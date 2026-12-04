// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Closed source/imported helper authority, lexical scopes, and runtime apertures.
use super::certificate::{Cite, Discharge, Mark, Recorder, Witness};
use super::function_preconditions;
use super::proven_order::{length_of, proven_by, upper_limit};
use super::{
    model::{
        Binding, Expr, Helper, IdentityIntrinsic, IntegerOperation, Parameter, Predicate,
        RuntimeType, MAX_DEPTH, MAX_PROGRAM_NODES,
    },
    syntax::Parser,
    values::{array, bytes, exact_fields, field, map, number, require_text, text, text_field},
    EvaluationError as Error,
};
use echo_edict_canonical::{CanonicalValueV1 as Value, MAX_CANONICAL_DECODE_NODES_V1};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

pub struct Definition<'a> {
    params: &'a [Value],
    /// Static preconditions over `params`; empty for imported helpers and
    /// for source functions without them.
    preconditions: &'a [Value],
    body: &'a Value,
    result_type: &'a str,
    source_owned: bool,
    fold_capability: bool,
}

/// Core capability selecting the shared-read cost schedule, `edict.core-cost/v2`.
pub const SHARED_READS_CAPABILITY: &str = "core.cost.shared-reads/v1";

/// The Core work schedule a module requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostSchedule {
    /// `edict.core-cost/v1`: every read is metered as a full copy.
    Copying,
    /// `edict.core-cost/v2`: reads share values; construction pays its shell.
    SharedReads,
}

/// Whether a caller has a meter for the shared-read schedule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SharedReadAdmission {
    Refuse,
    Admit,
}

/// Collect the one current source/imported helper signature authority, for
/// the effect route's typing relation. Typing does not depend on the cost
/// schedule, so the shared-read capability is admitted here.
pub fn definitions<'a>(
    core: &'a Value,
    exports: &'a Value,
    coordinate: &str,
) -> Result<BTreeMap<String, Definition<'a>>, Error> {
    Ok(admitted_definitions(core, exports, coordinate, SharedReadAdmission::Admit)?.0)
}

fn admitted_definitions<'a>(
    core: &'a Value,
    exports: &'a Value,
    coordinate: &str,
    admission: SharedReadAdmission,
) -> Result<(BTreeMap<String, Definition<'a>>, CostSchedule), Error> {
    let mut definitions = BTreeMap::new();
    let mut capabilities = BTreeSet::new();
    if let Ok(required) = field(core, "requiredCoreCapabilities") {
        for capability in array(required)? {
            let capability = text(capability)?;
            let known = matches!(
                capability,
                "core.fold/v1"
                    | "core.variant/v1"
                    | "core.list/v1"
                    | "core.option/v1"
                    | super::failure_sets::CAPABILITY
            ) || (admission == SharedReadAdmission::Admit
                && capability == SHARED_READS_CAPABILITY);
            if !known || !capabilities.insert(capability) {
                return Err(Error::UnsupportedProgram);
            }
        }
    }
    let schedule = if capabilities.contains(SHARED_READS_CAPABILITY) {
        CostSchedule::SharedReads
    } else {
        CostSchedule::Copying
    };
    let fold_capability = capabilities.contains("core.fold/v1");
    // Each input was separately admitted by the canonical decoder. Scan under
    // those wire budgets; the parser keeps its shared program budget.
    for (capability, gated) in [
        (
            "core.list/v1",
            super::list_operations::is_operation as fn(&str) -> bool,
        ),
        (super::option_operations::CAPABILITY, |name: &str| {
            super::option_operations::is_operation(name)
                || super::integer_operations::is_checked(name)
        }),
    ] {
        if !capabilities.contains(capability) {
            for artifact in [core, exports] {
                let mut remaining = MAX_CANONICAL_DECODE_NODES_V1;
                super::list_operations::without_capability(artifact, gated, &mut remaining, 0)?;
            }
        }
    }
    for item in array(field(exports, "pureFunctions")?)? {
        require_text(item, "source", "edict")?;
        let implementation = field(item, "body")?;
        let body = field(implementation, "body")?;
        // This publication preserves the previous imported helper subset. It
        // does not upgrade imported authority merely because source fn exists.
        for (value, name) in [
            (item, "parameterTypes"),
            (item, "typeParameters"),
            (implementation, "params"),
            (body, "locals"),
            (body, "bindings"),
        ] {
            if !array(field(value, name)?)?.is_empty() {
                return Err(Error::UnsupportedProgram);
            }
        }
        let name = text_field(item, "coordinate")?;
        if name.starts_with("core.")
            || IdentityIntrinsic::named(name).is_some()
            || definitions
                .insert(
                    name.to_owned(),
                    Definition {
                        params: array(field(implementation, "params")?)?,
                        preconditions: &[],
                        body,
                        result_type: text_field(item, "returnType")?,
                        source_owned: false,
                        fold_capability,
                    },
                )
                .is_some()
        {
            return Err(Error::InvalidArtifact);
        }
    }
    if let Ok(functions) = field(core, "functions") {
        // Imported effect names remain reserved authority, including when the
        // colliding source definition is unused. They are never pure helpers.
        let effect_names = array(field(exports, "effects")?)?
            .iter()
            .map(|effect| text_field(effect, "coordinate"))
            .collect::<Result<BTreeSet<_>, Error>>()?;
        for (name, value) in map(functions)? {
            let name = text(name)?;
            if name.is_empty()
                || name.len() > 1024
                || !name.bytes().enumerate().all(|(i, c)| {
                    c == b'_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit())
                })
            {
                return Err(Error::InvalidArtifact);
            }
            if field(field(core, "intents")?, name).is_ok()
                || field(field(core, "types")?, name).is_ok()
            {
                return Err(Error::InvalidArtifact);
            }
            let preconditions = function_preconditions::declared(value, coordinate, functions)
                .map_err(|_| Error::InvalidArtifact)?;
            let coordinate = format!("{coordinate}.{name}");
            if coordinate.starts_with("core.")
                || IdentityIntrinsic::named(&coordinate).is_some()
                || effect_names.contains(coordinate.as_str())
                || definitions
                    .insert(
                        coordinate,
                        Definition {
                            params: array(field(value, "params")?)?,
                            preconditions,
                            body: field(value, "body")?,
                            result_type: text_field(value, "returnType")?,
                            source_owned: true,
                            fold_capability,
                        },
                    )
                    .is_some()
            {
                return Err(Error::InvalidArtifact);
            }
        }
    }
    Ok((definitions, schedule))
}

/// Decodes and checks every pure helper definition, used or not. A helper
/// frame starts with its own preconditions and no caller facts, and every
/// call to a precondition-bearing helper is re-proven from the facts that
/// dominate it. An unsigned binding proven below its width carries that
/// ceiling to the later bindings of the same body.
///
/// The read route uses this entry and has no shared-read meter, so it refuses
/// `core.cost.shared-reads/v1`.
pub fn decode(
    core: &Value,
    exports: &Value,
    parser: &mut Parser<'_>,
) -> Result<BTreeMap<String, Helper>, Error> {
    let (definitions, _) = admitted_definitions(
        core,
        exports,
        parser.coordinate,
        SharedReadAdmission::Refuse,
    )?;
    decode_definitions(core, exports, &definitions, parser, None)
}

/// The pure-package and effect-program entry: also admits the shared-read
/// schedule and returns the schedule the module requires.
pub fn decode_pure(
    core: &Value,
    exports: &Value,
    parser: &mut Parser<'_>,
) -> Result<(BTreeMap<String, Helper>, CostSchedule), Error> {
    decode_pure_recorded(core, exports, parser, None)
}

/// As [`decode_pure`], recording each helper body's typing certificate
/// records into `recorder` when one is given.
pub fn decode_pure_recorded(
    core: &Value,
    exports: &Value,
    parser: &mut Parser<'_>,
    recorder: Option<&RefCell<Recorder>>,
) -> Result<(BTreeMap<String, Helper>, CostSchedule), Error> {
    let (definitions, schedule) =
        admitted_definitions(core, exports, parser.coordinate, SharedReadAdmission::Admit)?;
    Ok((
        decode_definitions(core, exports, &definitions, parser, recorder)?,
        schedule,
    ))
}

fn decode_definitions(
    core: &Value,
    exports: &Value,
    definitions: &BTreeMap<String, Definition<'_>>,
    parser: &mut Parser<'_>,
    recorder: Option<&RefCell<Recorder>>,
) -> Result<BTreeMap<String, Helper>, Error> {
    // Declared failure sets, `fail` and `attempt` are judged over the whole
    // module before any body is typed.
    super::failure_sets::judge(core, exports, parser.coordinate)
        .map_err(|()| Error::InvalidArtifact)?;
    let mut helpers = BTreeMap::new();
    // Collect all signatures before resolving calls: definition order carries
    // no execution meaning. Every body is checked, including unused functions.
    for (name, definition) in definitions {
        parser.enter(0)?;
        if let Some(recorder) = recorder {
            recorder.borrow_mut().begin_body(format!("helper:{name}"));
        }
        exact_fields(definition.body, &["locals", "bindings", "result"])?;
        let mut scope = BTreeMap::new();
        let mut caps = Caps::new();
        let mut params = Vec::new();
        for parameter in definition.params {
            local(parameter)?;
            let id = text_field(parameter, "id")?;
            if scope.insert(id, parameter).is_some() {
                return Err(Error::InvalidArtifact);
            }
            params.push(Parameter {
                id: id.to_owned(),
                ty: parser.ty(text_field(parameter, "type")?, 0)?,
            });
        }
        // Each precondition is a typed predicate over the parameters alone,
        // judged assuming the ones before it. The body may assume them all:
        // every call re-proves them (`check_calls`).
        let facts: Vec<&Value> = definition.preconditions.iter().collect();
        for (index, precondition) in definition.preconditions.iter().enumerate() {
            check_predicate(
                precondition,
                &scope,
                Proof {
                    caps: &caps,
                    facts: &facts[..index],
                    branch: &[],
                    reads_branch: true,
                    path: &[],
                    recorder,
                },
                definitions,
                definition.source_owned,
                parser,
                0,
            )?;
        }
        let mut pending = BTreeMap::new();
        for declaration in array(field(definition.body, "locals")?)? {
            local(declaration)?;
            let id = text_field(declaration, "id")?;
            if scope.contains_key(id) || pending.insert(id, declaration).is_some() {
                return Err(Error::InvalidArtifact);
            }
        }
        let mut bindings = Vec::new();
        for binding in array(field(definition.body, "bindings")?)? {
            exact_fields(binding, &["kind", "binding", "value"])?;
            require_text(binding, "kind", "let")?;
            let declaration = field(binding, "binding")?;
            let id = text_field(declaration, "id")?;
            if pending.remove(id) != Some(declaration) {
                return Err(Error::InvalidArtifact);
            }
            let value = field(binding, "value")?;
            let ty = parser.ty(text_field(declaration, "type")?, 0)?;
            let value_node = recorder.map(|recorder| recorder.borrow().mark());
            let actual = typed(
                value,
                &ty,
                &scope,
                Proof {
                    caps: &caps,
                    facts: &facts,
                    branch: &[],
                    reads_branch: true,
                    path: &[],
                    recorder,
                },
                definitions,
                definition.source_owned,
                parser,
            )?;
            if !accepts(&ty, &actual) {
                return Err(Error::InvalidArtifact);
            }
            if let (RuntimeType::Unsigned(max), Some(recorder), Some(node)) = (
                &ty,
                recorder.filter(|r| r.borrow().is_checking()),
                value_node,
            ) {
                if let Some(cap) =
                    check_carried(value, node, *max, &caps, &facts, recorder, parser)?
                {
                    caps.insert(id, cap);
                }
            } else if let RuntimeType::Unsigned(max) = ty {
                let cap = unsigned_ceiling(value, max, &caps, &facts, parser, 0)?;
                if cap < max {
                    caps.insert(id, cap);
                    if let (Some(recorder), Some(node)) = (recorder, value_node) {
                        let witness = bound_witness(value, cap, &facts, parser)?.map(Witness::Fact);
                        recorder.borrow_mut().carried(node, cap, witness);
                    }
                }
            }
            bindings.push(Binding {
                id: id.to_owned(),
                ty,
                value: parser.expr(value, 0)?,
            });
            scope.insert(id, declaration);
        }
        if !pending.is_empty() {
            return Err(Error::InvalidArtifact);
        }
        let result = field(definition.body, "result")?;
        let ty = parser.ty(definition.result_type, 0)?;
        let actual = typed(
            result,
            &ty,
            &scope,
            Proof {
                caps: &caps,
                facts: &facts,
                branch: &[],
                reads_branch: true,
                path: &[],
                recorder,
            },
            definitions,
            definition.source_owned,
            parser,
        )?;
        if !accepts(&ty, &actual) {
            return Err(Error::InvalidArtifact);
        }
        helpers.insert(
            name.clone(),
            Helper {
                source_owned: definition.source_owned,
                fold_capability: definition.fold_capability,
                params,
                bindings,
                result: parser.expr(result, 0)?,
                ty,
            },
        );
    }
    let mut basis_roots = Vec::new();
    if field(core, "functions").is_ok() {
        for (_, intent) in map(field(core, "intents")?)? {
            let Some(basis) = map(intent)?
                .iter()
                .find_map(|(key, value)| (text(key) == Ok("basis")).then_some(value))
            else {
                continue;
            };
            let input = array(field(field(intent, "body")?, "locals")?)?
                .iter()
                .find(|value| text_field(value, "id") == Ok("arg.0"))
                .ok_or(Error::InvalidArtifact)?;
            local(input)?;
            let scope = BTreeMap::from([("arg.0", input)]);
            let caps = Caps::new();
            // A pure basis is retained authority, not executed work. Admit its
            // input-only scope, calls and combined depth without spending Meter.
            infer(
                basis,
                &scope,
                Proof {
                    caps: &caps,
                    facts: &[],
                    branch: &[],
                    reads_branch: true,
                    path: &[],
                    recorder: None,
                },
                definitions,
                true,
                parser,
                0,
            )?;
            basis_roots.push(parser.expr(basis, 0)?);
        }
    }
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
    let refused = |refusal| match refusal {
        function_preconditions::Refusal::Malformed => Error::InvalidArtifact,
        function_preconditions::Refusal::Unproven => Error::UnsupportedProgram,
    };
    let cited = recorder.and_then(|recorder| recorder.borrow_mut().take_calls());
    if let Some(cited) = cited {
        // Checking: each call-site obligation tests only its cited fact.
        function_preconditions::check_calls_cited(core, &contracts, cited)
            .map_err(|_| Error::InvalidArtifact)?;
    } else {
        let calls = function_preconditions::check_calls(core, &contracts).map_err(refused)?;
        if let Some(recorder) = recorder {
            recorder.borrow_mut().calls(calls);
        }
    }
    check_roots(&helpers, basis_roots.iter(), std::iter::empty())?;
    Ok(helpers)
}

/// Infers an `if` or `match` arm, or `None` for a `fail`, which returns no
/// value and takes its type from a peer arm.
pub(super) fn infer_arm<'v>(
    value: &'v Value,
    scope: &Scope<'_>,
    proof: Proof<'_, 'v>,
    definitions: &BTreeMap<String, Definition<'_>>,
    source: bool,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<Option<RuntimeType>, Error> {
    if text_field(value, "kind")? != "fail" {
        return infer(value, scope, proof, definitions, source, parser, depth).map(Some);
    }
    // A `fail` is an expression node too: it has a record, with no type
    // (#1284).
    let judge = |parser: &mut Parser<'_>| {
        parser.enter(depth)?;
        exact_fields(value, &["kind", "failure"])?;
        text_field(value, "failure").map(drop)
    };
    let Some(recorder) = proof.recorder else {
        return judge(parser).map(|()| None);
    };
    let mark = recorder.borrow_mut().open();
    let judged = judge(parser);
    match &judged {
        Ok(()) => recorder.borrow_mut().close(None),
        Err(_) => recorder.borrow_mut().rollback(mark),
    }
    judged.map(|()| None)
}

/// Infers a helper binding or result, where `expected` types a `fail`.
#[allow(
    clippy::too_many_arguments,
    reason = "The same judgment context as `infer`, plus the declared type."
)]
fn typed<'v>(
    value: &'v Value,
    expected: &RuntimeType,
    scope: &Scope<'_>,
    proof: Proof<'_, 'v>,
    definitions: &BTreeMap<String, Definition<'_>>,
    source: bool,
    parser: &mut Parser<'_>,
) -> Result<RuntimeType, Error> {
    if text_field(value, "kind")? == "orderedRecord" {
        // Typed by `expected`, outside `infer`, so it opens its own record
        // (#1284).
        let mark = proof.recorder.map(|recorder| recorder.borrow_mut().open());
        let judged = parser.enter(0).and_then(|()| {
            super::ordered_records::infer(
                value,
                Some(expected),
                scope,
                proof,
                definitions,
                source,
                parser,
                0,
            )
        });
        if let (Some(recorder), Some(mark)) = (proof.recorder, mark) {
            match &judged {
                Ok(ty) => recorder.borrow_mut().close(Some(ty)),
                Err(_) => recorder.borrow_mut().rollback(mark),
            }
        }
        return judged;
    }
    Ok(
        infer_arm(value, scope, proof, definitions, source, parser, 0)?
            .unwrap_or_else(|| expected.clone()),
    )
}

/// Checks the one current complete Core local identity.
pub fn local(value: &Value) -> Result<(), Error> {
    exact_fields(value, &["id", "type", "alphaName"])?;
    for name in ["id", "type", "alphaName"] {
        let value = text_field(value, name)?;
        if value.is_empty() || value.len() > 1024 {
            return Err(Error::InvalidArtifact);
        }
    }
    Ok(())
}

pub fn accepts(expected: &RuntimeType, actual: &RuntimeType) -> bool {
    match (expected, actual) {
        (RuntimeType::Bytes { min, max }, RuntimeType::Bytes { min: a, max: b }) => {
            min <= a && b <= max
        }
        (
            RuntimeType::List { item: a, max },
            RuntimeType::List {
                item: b,
                max: count,
            },
        ) => {
            count <= max
                && match (a, b) {
                    (_, None) => *count == 0,
                    (Some(a), Some(b)) => accepts(a, b),
                    _ => false,
                }
        }
        (RuntimeType::Option(expected), RuntimeType::Option(actual)) => accepts(expected, actual),
        (RuntimeType::Record(left), RuntimeType::Record(right)) => {
            left.len() == right.len()
                && left.iter().all(|(key, ty)| {
                    right
                        .iter()
                        .find(|(name, _)| name == key)
                        .is_some_and(|(_, value)| accepts(ty, value))
                })
        }
        _ => expected == actual,
    }
}

pub(super) fn join(left: RuntimeType, right: RuntimeType) -> Result<RuntimeType, Error> {
    match (left, right) {
        (RuntimeType::Bytes { min: a, max: b }, RuntimeType::Bytes { min: c, max: d }) => {
            Ok(RuntimeType::Bytes {
                min: a.min(c),
                max: b.max(d),
            })
        }
        (RuntimeType::List { item: a, max: n }, RuntimeType::List { item: b, max: m }) => {
            Ok(RuntimeType::List {
                item: match (a, b) {
                    (Some(a), Some(b)) => Some(std::sync::Arc::new(join(
                        std::sync::Arc::unwrap_or_clone(a),
                        std::sync::Arc::unwrap_or_clone(b),
                    )?)),
                    (a, b) => a.or(b),
                },
                max: n.max(m),
            })
        }
        (RuntimeType::Option(left), RuntimeType::Option(right)) => {
            Ok(RuntimeType::Option(std::sync::Arc::new(join(
                std::sync::Arc::unwrap_or_clone(left),
                std::sync::Arc::unwrap_or_clone(right),
            )?)))
        }
        (RuntimeType::Record(left), RuntimeType::Record(right)) if left.len() == right.len() => {
            let mut fields = Vec::new();
            for (name, ty) in left.iter() {
                let other = right
                    .iter()
                    .find(|(key, _)| key == name)
                    .ok_or(Error::UnsupportedProgram)?;
                fields.push((name.clone(), join(ty.clone(), other.1.clone())?));
            }
            Ok(RuntimeType::Record(fields.into()))
        }
        (left, right) if left == right => Ok(left),
        _ => Err(Error::UnsupportedProgram),
    }
}

pub(super) type Scope<'a> = BTreeMap<&'a str, &'a Value>;
/// What is proven at one evaluation point: carried binding caps and the
/// dominating facts (an intent's input constraints and earlier conjuncts of
/// enclosing `all`s), the predicates of the enclosing `if`s whose `then` arm
/// this point is in, plus signed branch/lazy-prefix truths used only by the
/// strict lookup judgment.
#[derive(Clone, Copy)]
pub struct Proof<'c, 'v> {
    caps: &'c Caps<'c>,
    facts: &'c [&'v Value],
    /// `then`-arm predicates, outermost first. An addition, subtraction or
    /// slice reads them only when it is refused without them, so a node that
    /// needs no branch fact pays nothing for one.
    branch: &'c [&'v Value],
    /// Whether this judgment may read `branch`. A judgment that is retried
    /// with more facts after a refusal reads branch facts only in its last
    /// attempt, so an earlier attempt costs what it cost before branch facts.
    reads_branch: bool,
    path: &'c [(&'v Value, bool)],
    /// Where the judgment records the typing certificate, if anywhere.
    recorder: Option<&'c RefCell<Recorder>>,
}
impl<'c, 'v> Proof<'c, 'v> {
    /// What a caller has proven: binding caps it owns and dominating facts.
    /// The judgment does not read branch facts.
    pub const fn new(caps: &'c Caps<'c>, facts: &'c [&'v Value]) -> Self {
        Self {
            caps,
            facts,
            branch: &[],
            reads_branch: false,
            path: &[],
            recorder: None,
        }
    }
    /// The same proof, recording the typing certificate into `recorder`.
    #[must_use]
    pub const fn recording(self, recorder: Option<&'c RefCell<Recorder>>) -> Self {
        Self { recorder, ..self }
    }
    fn prove(&self, witness: Witness) {
        if let Some(recorder) = self.recorder {
            recorder.borrow_mut().prove(witness);
        }
    }
    /// What this node may cite for its next obligation: every fact when
    /// recording or judging, only the certified witness when checking.
    pub(crate) fn cite(&self) -> Cite {
        self.recorder
            .map_or(Cite::Any, |recorder| recorder.borrow().cite())
    }
    /// The dominating facts and signed path facts a strict site may scan,
    /// with the offsets that map an index in them back: all of them when
    /// recording or judging, only the cited one when checking.
    fn cited_views(&self) -> (&'c [&'v Value], usize, &'c [(&'v Value, bool)], usize) {
        match self.cite() {
            Cite::Any => (self.facts, 0, self.path, 0),
            Cite::Only(Some(Witness::Fact(at))) if at < self.facts.len() => {
                (&self.facts[at..=at], at, &[], 0)
            }
            Cite::Only(Some(Witness::Path(at))) if at < self.path.len() => {
                (&[], 0, &self.path[at..=at], at)
            }
            Cite::Only(_) => (&[], 0, &[], 0),
        }
    }
    /// Records `witness`, found in [`Proof::cited_views`], at its index in
    /// the full facts or path.
    fn prove_cited(&self, witness: Witness, facts: usize, path: usize) {
        self.prove(match witness {
            Witness::Fact(at) => Witness::Fact(at + facts),
            Witness::Path(at) => Witness::Path(at + path),
            other => other,
        });
    }
    /// Whether this judgment checks a certificate.
    pub(crate) fn checking(&self) -> bool {
        self.recorder
            .is_some_and(|recorder| recorder.borrow().is_checking())
    }
    /// As [`Proof::new`], for a judgment's last attempt: an addition,
    /// subtraction or slice that the facts do not prove also reads the
    /// predicates of its enclosing `then` arms.
    pub const fn with_branch_facts(caps: &'c Caps<'c>, facts: &'c [&'v Value]) -> Self {
        Self {
            reads_branch: true,
            ..Self::new(caps, facts)
        }
    }
    /// The `then`-arm predicates this judgment may read.
    const fn branch_facts(&self) -> &'c [&'v Value] {
        if self.reads_branch {
            self.branch
        } else {
            &[]
        }
    }
    /// Whether `left >= right` holds here: first from the dominating facts,
    /// then, only if they do not prove it, from the `then`-arm predicates.
    fn ordered(
        &self,
        left: &Value,
        right: &Value,
        parser: &mut Parser<'_>,
        depth: usize,
    ) -> Result<bool, Error> {
        let branch = self.branch_facts();
        if let Cite::Only(cited) = self.cite() {
            // Checking: the cited fact or branch predicate alone, or none.
            let (facts, source): (&[&Value], fn(usize) -> Witness) = match cited {
                Some(Witness::Branch(_)) => (branch, Witness::Branch),
                _ => (self.facts, Witness::Fact),
            };
            let range = Cite::Only(cited).indices(source, facts.len());
            let start = range.start;
            return Ok(
                match proven_by(left, right, &facts[range], parser, depth)? {
                    Some(Some(at)) => {
                        self.prove(source(start + at));
                        true
                    }
                    Some(None) => true,
                    None => false,
                },
            );
        }
        if let Some(by) = proven_by(left, right, self.facts, parser, depth)? {
            if let Some(index) = by {
                self.prove(Witness::Fact(index));
            }
            return Ok(true);
        }
        if branch.is_empty() {
            return Ok(false);
        }
        Ok(match proven_by(left, right, branch, parser, depth)? {
            Some(by) => {
                if let Some(index) = by {
                    self.prove(Witness::Branch(index));
                }
                true
            }
            None => false,
        })
    }
}
/// Proven upper bounds of earlier unsigned bindings in the same helper or
/// effect-program body. Local identities are unique and immutable, so a cap
/// names exactly the bound value. Bounds never cross helper results, record
/// fields or helper frames, and they narrow additions only; an order proof
/// for a slice or subtraction still needs a fact over the same term.
pub type Caps<'a> = BTreeMap<&'a str, u64>;
/// Infers the runtime type of one Core expression. An unsigned addition is
/// refused unless the proven ceilings of its operands sum within the type's
/// width.
pub fn infer<'v>(
    value: &'v Value,
    scope: &Scope<'_>,
    proof: Proof<'_, 'v>,
    definitions: &BTreeMap<String, Definition<'_>>,
    source: bool,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<RuntimeType, Error> {
    let Some(recorder) = proof.recorder else {
        return infer_node(value, scope, proof, definitions, source, parser, depth);
    };
    let mark = recorder.borrow_mut().open();
    let judged = infer_node(value, scope, proof, definitions, source, parser, depth);
    if let Ok(RuntimeType::Unsigned(max)) = &judged {
        operand_ceilings(value, *max, proof, recorder, parser)?;
    }
    match &judged {
        Ok(ty) => recorder.borrow_mut().close(Some(ty)),
        Err(_) => recorder.borrow_mut().rollback(mark),
    }
    judged
}

/// One expression node's judgment, without opening its certificate record.
fn infer_node<'v>(
    value: &'v Value,
    scope: &Scope<'_>,
    proof: Proof<'_, 'v>,
    definitions: &BTreeMap<String, Definition<'_>>,
    source: bool,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<RuntimeType, Error> {
    parser.enter(depth)?;
    match text_field(value, "kind")? {
        "fold" => {
            exact_fields(value, &["kind", "initial", "step", "bound", "stateType"])?;
            let rounds = number(field(value, "bound")?)?;
            if let Some(recorder) = proof.recorder {
                recorder.borrow_mut().fold_round(rounds);
            }
            let state = text_field(value, "stateType")?;
            let definition = definitions
                .get(text_field(value, "step")?)
                .ok_or(Error::InvalidArtifact)?;
            if !source
                || !definition.fold_capability
                || !definition.source_owned
                || definition.params.len() != 1
                || definition.result_type != state
                || text_field(&definition.params[0], "type")? != state
            {
                return Err(Error::InvalidArtifact);
            }
            let ty = parser.ty(state, 0)?;
            let initial = infer(
                field(value, "initial")?,
                scope,
                proof,
                definitions,
                source,
                parser,
                depth + 1,
            )?;
            if !accepts(&ty, &initial) {
                return Err(Error::InvalidArtifact);
            }
            Ok(ty)
        }
        "match" => {
            super::matches::infer_match(value, scope, proof, definitions, source, parser, depth)
        }
        "variant" => {
            let (ty, tag, payload) = super::variants::constructor(parser, value)?;
            let RuntimeType::Variant { cases, .. } = &ty else {
                return Err(Error::InvalidArtifact);
            };
            if let (Some(expected), Some(payload)) = (&cases[tag], payload) {
                let actual = infer(
                    payload,
                    scope,
                    proof,
                    definitions,
                    source,
                    parser,
                    depth + 1,
                )?;
                if !accepts(expected, &actual) {
                    return Err(Error::InvalidArtifact);
                }
            }
            Ok(ty)
        }
        "local" => {
            exact_fields(value, &["kind", "ref"])?;
            let reference = field(value, "ref")?;
            if scope.get(text_field(reference, "id")?).copied() != Some(reference) {
                return Err(Error::InvalidArtifact);
            }
            parser.ty(text_field(reference, "type")?, 0)
        }
        "const" => {
            exact_fields(value, &["kind", "value"])?;
            let literal = field(value, "value")?;
            if text_field(literal, "kind")? == "bytes" {
                exact_fields(literal, &["kind", "value"])?;
                let length = u64::try_from(bytes(field(literal, "value")?)?.len())
                    .map_err(|_| Error::InvalidArtifact)?;
                return Ok(RuntimeType::Bytes {
                    min: length,
                    max: length,
                });
            }
            if text_field(literal, "kind")? == "bool" {
                exact_fields(literal, &["kind", "value"])?;
                if !matches!(field(literal, "value")?, Value::Bool(_)) {
                    return Err(Error::InvalidArtifact);
                }
                return Ok(RuntimeType::Bool);
            }
            exact_fields(literal, &["kind", "value", "width"])?;
            require_text(literal, "kind", "int")?;
            let ty = parser.ty(text_field(literal, "width")?, 0)?;
            if !matches!(ty, RuntimeType::Unsigned(max) if number(field(literal, "value")?)? <= max)
            {
                return Err(Error::UnsupportedProgram);
            }
            Ok(ty)
        }
        "field" => {
            exact_fields(value, &["kind", "base", "field"])?;
            let RuntimeType::Record(fields) = infer(
                field(value, "base")?,
                scope,
                proof,
                definitions,
                source,
                parser,
                depth + 1,
            )?
            else {
                return Err(Error::InvalidArtifact);
            };
            fields
                .iter()
                .find_map(|(name, ty)| {
                    (text_field(value, "field") == Ok(name.as_str())).then(|| ty.clone())
                })
                .ok_or(Error::InvalidArtifact)
        }
        "list" => {
            exact_fields(value, &["kind", "values"])?;
            let values = array(field(value, "values")?)?;
            let mut item: Option<std::sync::Arc<RuntimeType>> = None;
            for value in values {
                let next = infer(value, scope, proof, definitions, source, parser, depth + 1)?;
                item = Some(std::sync::Arc::new(match item {
                    Some(previous) => join(std::sync::Arc::unwrap_or_clone(previous), next)?,
                    None => next,
                }));
            }
            Ok(RuntimeType::List {
                item,
                max: u64::try_from(values.len()).map_err(|_| Error::UnsupportedProgram)?,
            })
        }
        "record" => {
            exact_fields(value, &["kind", "fields"])?;
            let fields = map(field(value, "fields")?)?
                .iter()
                .map(|(name, expression)| {
                    Ok((
                        text(name)?.to_owned(),
                        infer(
                            expression,
                            scope,
                            proof,
                            definitions,
                            source,
                            parser,
                            depth + 1,
                        )?,
                    ))
                })
                .collect::<Result<Vec<_>, Error>>()?;
            Ok(RuntimeType::Record(fields.into()))
        }
        "orderedRecord" => super::ordered_records::infer(
            value,
            None,
            scope,
            proof,
            definitions,
            source,
            parser,
            depth,
        ),
        "if" => {
            exact_fields(value, &["kind", "predicate", "then", "else"])?;
            check_predicate(
                field(value, "predicate")?,
                scope,
                proof,
                definitions,
                source,
                parser,
                depth + 1,
            )?;
            let mut path = proof.path.to_vec();
            path.push((field(value, "predicate")?, true));
            // As in Edict, the predicate is a fact inside the `then` arm.
            let mut branch = proof.branch.to_vec();
            branch.push(field(value, "predicate")?);
            let left = infer_arm(
                field(value, "then")?,
                scope,
                Proof {
                    branch: &branch,
                    path: &path,
                    ..proof
                },
                definitions,
                source,
                parser,
                depth + 1,
            )?;
            path.pop();
            path.push((field(value, "predicate")?, false));
            let right = infer_arm(
                field(value, "else")?,
                scope,
                Proof {
                    path: &path,
                    ..proof
                },
                definitions,
                source,
                parser,
                depth + 1,
            )?;
            match (left, right) {
                (Some(left), Some(right)) => join(left, right),
                (Some(only), None) | (None, Some(only)) => Ok(only),
                (None, None) => Err(Error::UnsupportedProgram),
            }
        }
        "call" => {
            exact_fields(value, &["kind", "callee", "args", "typeArgs"])?;
            let name = text_field(value, "callee")?;
            let arguments = array(field(value, "args")?)?;
            let types = array(field(value, "typeArgs")?)?;
            if let Some(callee) = definitions.get(name) {
                if (!source && callee.source_owned)
                    || !types.is_empty()
                    || arguments.len() != callee.params.len()
                {
                    return Err(Error::InvalidArtifact);
                }
                for (argument, parameter) in arguments.iter().zip(callee.params) {
                    let actual = infer(
                        argument,
                        scope,
                        proof,
                        definitions,
                        source,
                        parser,
                        depth + 1,
                    )?;
                    let expected = parser.ty(text_field(parameter, "type")?, 0)?;
                    if !accepts(&expected, &actual) {
                        return Err(Error::InvalidArtifact);
                    }
                }
                return parser.ty(callee.result_type, 0);
            }
            if let Some(intrinsic) = IdentityIntrinsic::named(name) {
                let ceilings = intrinsic.parameter_types();
                if !types.is_empty() || arguments.len() != ceilings.len() {
                    return Err(Error::UnsupportedProgram);
                }
                for (argument, ceiling) in arguments.iter().zip(&ceilings) {
                    let actual = infer(
                        argument,
                        scope,
                        proof,
                        definitions,
                        source,
                        parser,
                        depth + 1,
                    )?;
                    if !super::identity::fits(ceiling, &actual) {
                        return Err(Error::InvalidArtifact);
                    }
                }
                return Ok(super::identity::id_type());
            }
            if name == "core.bytes.count" {
                let ([operand, needle], [coordinate]) = (arguments, types) else {
                    return Err(Error::UnsupportedProgram);
                };
                super::syntax::count_needle(needle)?;
                let actual = infer(
                    operand,
                    scope,
                    proof,
                    definitions,
                    source,
                    parser,
                    depth + 1,
                )?;
                let expected = parser.ty(text(coordinate)?, depth + 1)?;
                if !matches!(expected, RuntimeType::Bytes { .. }) || expected != actual {
                    return Err(Error::UnsupportedProgram);
                }
                return Ok(RuntimeType::Unsigned(u64::MAX));
            }
            let actual = arguments
                .iter()
                .map(|argument| {
                    infer(
                        argument,
                        scope,
                        proof,
                        definitions,
                        source,
                        parser,
                        depth + 1,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            let declared = types
                .iter()
                .map(|coordinate| parser.ty(text(coordinate)?, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            if super::integer_operations::is_operation(name) {
                return super::integer_operations::infer(name, types, &actual);
            }
            if super::option_operations::is_operation(name) {
                let [item] = declared.as_slice() else {
                    return Err(Error::InvalidArtifact);
                };
                let (facts, fact_at, path, path_at) = proof.cited_views();
                return super::option_operations::infer(
                    value,
                    &actual,
                    item,
                    facts,
                    path,
                    &|witness| proof.prove_cited(witness, fact_at, path_at),
                );
            }
            if super::list_operations::is_operation(name) {
                let (facts, fact_at, path, path_at) = proof.cited_views();
                return super::list_operations::infer(
                    value,
                    &actual,
                    &declared,
                    facts,
                    path,
                    parser,
                    &|witness| proof.prove_cited(witness, fact_at, path_at),
                );
            }
            match (name, actual.as_slice(), declared.as_slice()) {
                ("core.bytes.isUtf8", [actual], [expected @ RuntimeType::Bytes { .. }])
                    if expected == actual =>
                {
                    Ok(RuntimeType::Bool)
                }
                (
                    "core.bytes.at",
                    [actual, RuntimeType::Unsigned(index_max)],
                    [expected @ RuntimeType::Bytes { min, .. }],
                ) if *index_max == u64::MAX && accepts(expected, actual) => {
                    let (facts, fact_at, path, path_at) = proof.cited_views();
                    match super::proven_order::strict_index(
                        &types[0],
                        arguments,
                        *min,
                        facts,
                        path,
                        parser,
                        depth + 1,
                    )? {
                        None => return Err(Error::UnsupportedProgram),
                        Some(Discharge::By(witness)) => {
                            proof.prove_cited(witness, fact_at, path_at);
                        }
                        Some(Discharge::Free) => {}
                    }
                    Ok(RuntimeType::Unsigned(u64::from(u8::MAX)))
                }
                ("core.bytes.length", [actual], [expected @ RuntimeType::Bytes { .. }])
                    if accepts(expected, actual) =>
                {
                    Ok(RuntimeType::Unsigned(u64::MAX))
                }
                (
                    "core.bytes.concat",
                    [left, right],
                    [a @ RuntimeType::Bytes {
                        min: a_min,
                        max: a_max,
                    }, b @ RuntimeType::Bytes {
                        min: b_min,
                        max: b_max,
                    }],
                ) if accepts(a, left) && accepts(b, right) => Ok(RuntimeType::Bytes {
                    min: a_min.checked_add(*b_min).ok_or(Error::InvalidArtifact)?,
                    max: a_max.checked_add(*b_max).ok_or(Error::InvalidArtifact)?,
                }),
                ("core.integer.add", [left, right], [expected @ RuntimeType::Unsigned(max)])
                    if left == expected && right == expected =>
                {
                    if proof.checking() {
                        // Checking: the operands' certified ceilings, each
                        // verified from its own shape or one cited witness.
                        let sum = proof
                            .recorder
                            .map(|recorder| {
                                check_operand_ceilings(value, *max, proof, recorder, parser)
                            })
                            .transpose()?
                            .flatten();
                        if sum.is_none_or(|sum| sum > *max) {
                            return Err(Error::UnsupportedProgram);
                        }
                        return Ok(expected.clone());
                    }
                    // Judge the sum without facts first, at exactly the depth
                    // and cost it had before facts bounded additions; read the
                    // facts only when that does not fit.
                    let fits = |facts: &[&Value], parser: &mut Parser<'_>| -> Result<bool, Error> {
                        let left = unsigned_ceiling(
                            &arguments[0],
                            *max,
                            proof.caps,
                            facts,
                            parser,
                            depth + 1,
                        )?;
                        let right = unsigned_ceiling(
                            &arguments[1],
                            *max,
                            proof.caps,
                            facts,
                            parser,
                            depth + 1,
                        )?;
                        Ok(left.checked_add(right).is_some_and(|sum| sum <= *max))
                    };
                    // A nested sum that overflows without facts is refused
                    // as `UnsupportedProgram`; that is "does not fit", not a
                    // final answer.
                    let fits_or_not =
                        |facts: &[&Value], parser: &mut Parser<'_>| match fits(facts, parser) {
                            Err(Error::UnsupportedProgram) => Ok(false),
                            judged => judged,
                        };
                    // Then with the dominating facts, and only when those do
                    // not suffice, with the `then`-arm predicates as well.
                    let branch = proof.branch_facts();
                    let tier = if fits_or_not(&[], parser)? {
                        0
                    } else if !proof.facts.is_empty() && fits_or_not(proof.facts, parser)? {
                        1
                    } else if !branch.is_empty()
                        && fits(
                            &proof
                                .facts
                                .iter()
                                .chain(branch)
                                .copied()
                                .collect::<Vec<_>>(),
                            parser,
                        )?
                    {
                        2
                    } else {
                        return Err(Error::UnsupportedProgram);
                    };
                    if proof.recorder.is_some() {
                        addition_witnesses(arguments, *max, proof, tier, parser)?;
                    }
                    Ok(expected.clone())
                }
                // Partial intrinsics need a dominating order proof. A helper frame
                // starts with no caller facts; only its own conjunct prefixes and
                // enclosing `then` arms count.
                ("core.integer.subtract", [left, right], [expected @ RuntimeType::Unsigned(_)])
                    if accepts(expected, left) && accepts(expected, right) =>
                {
                    if !proof.ordered(&arguments[0], &arguments[1], parser, depth + 1)? {
                        return Err(Error::UnsupportedProgram);
                    }
                    Ok(expected.clone())
                }
                (
                    "core.bytes.slice",
                    [actual, RuntimeType::Unsigned(a), RuntimeType::Unsigned(b)],
                    [expected @ RuntimeType::Bytes { min, max }],
                ) if *a == u64::MAX && *b == u64::MAX && accepts(expected, actual) => {
                    // Literal offsets within the guaranteed minimum length need no
                    // fact; any other offsets need start <= end <= len(bytes).
                    let literal = matches!(
                        (unsigned_literal(&arguments[1]), unsigned_literal(&arguments[2])),
                        (Ok(start), Ok(end)) if start <= end && end <= *min
                    );
                    let length = length_of(&types[0], &arguments[0]);
                    if !literal
                        && (!proof.ordered(&arguments[2], &arguments[1], parser, depth + 1)?
                            || !proof.ordered(&length, &arguments[2], parser, depth + 1)?)
                    {
                        return Err(Error::UnsupportedProgram);
                    }
                    // As in Edict, a slice keeps its operand's maximum and no minimum.
                    Ok(RuntimeType::Bytes { min: 0, max: *max })
                }
                _ => Err(Error::UnsupportedProgram),
            }
        }
        _ => Err(Error::UnsupportedProgram),
    }
}

/// The index of the first of `facts` that alone bounds `value` by `bound`,
/// `None` when none does (the bound then comes from the value's shape or
/// its operands' own ceilings). It judges on a scratch parser, so recording
/// spends none of the judgment's own work budget.
pub(crate) fn bound_witness(
    value: &Value,
    bound: u64,
    facts: &[&Value],
    parser: &Parser<'_>,
) -> Result<Option<usize>, Error> {
    let mut scratch = Parser {
        types: parser.types,
        coordinate: parser.coordinate,
        remaining: MAX_PROGRAM_NODES,
        certified: None,
    };
    for (index, fact) in facts.iter().enumerate() {
        match upper_limit(value, &[*fact], &mut scratch, 0) {
            Ok(Some(limit)) if limit <= bound => return Ok(Some(index)),
            Ok(_) | Err(Error::UnsupportedProgram) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

/// Records, when `value` is an unsigned `+`, `min` or `max`, the proven
/// ceiling of each operand on the operand's own node, from the carried
/// ceilings and the facts visible here. It judges on a scratch parser, so
/// recording spends none of the judgment's own work budget.
fn operand_ceilings(
    value: &Value,
    max: u64,
    proof: Proof<'_, '_>,
    recorder: &RefCell<Recorder>,
    parser: &mut Parser<'_>,
) -> Result<(), Error> {
    if text_field(value, "kind")? != "call"
        || !matches!(
            text_field(value, "callee")?,
            "core.integer.add" | "core.integer.min" | "core.integer.max"
        )
    {
        return Ok(());
    }
    if proof.checking() {
        check_operand_ceilings(value, max, proof, recorder, parser)?;
        return Ok(());
    }
    let arguments = array(field(value, "args")?)?;
    let children = recorder.borrow().children();
    if children.len() != arguments.len() {
        return Err(Error::InvalidArtifact);
    }
    let mut scratch = Parser {
        types: parser.types,
        coordinate: parser.coordinate,
        remaining: MAX_PROGRAM_NODES,
        certified: None,
    };
    let facts = proof
        .facts
        .iter()
        .chain(proof.branch_facts())
        .copied()
        .collect::<Vec<_>>();
    for (operand, node) in arguments.iter().zip(children) {
        match unsigned_ceiling(operand, max, proof.caps, &facts, &mut scratch, 0) {
            Ok(bound) => {
                let local = proof.facts.len();
                let witness = bound_witness(operand, bound, &facts, &scratch)?.map(|at| {
                    if at < local {
                        Witness::Fact(at)
                    } else {
                        Witness::Branch(at - local)
                    }
                });
                recorder.borrow_mut().ceiling(node, bound, witness);
            }
            Err(Error::UnsupportedProgram) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Checking: verifies the certified ceiling of each operand of the unsigned
/// `+`, `min` or `max` at `value` (the innermost open node) and returns the
/// node's own ceiling from them: the sum, the smaller or the larger.
///
/// An operand's ceiling is verified from its shape (a carried cap, a
/// literal, a count's byte maximum, or a nested `+`, `min` or `max` from its
/// own verified operands) or from the one witness the node cites for it.
/// A bound neither gives is verified from the one fact or branch predicate
/// the certificate cites for the operand's ceiling, with no search.
/// A claim that neither its shape nor its cited witness proves is refused.
/// Runs once per node; a second call returns the stored result.
fn check_operand_ceilings(
    value: &Value,
    max: u64,
    proof: Proof<'_, '_>,
    recorder: &RefCell<Recorder>,
    parser: &mut Parser<'_>,
) -> Result<Option<u64>, Error> {
    let callee = text_field(value, "callee")?;
    let arguments = array(field(value, "args")?)?;
    let (children, own) = {
        let recorder = recorder.borrow();
        let children = recorder.children();
        let own = recorder
            .open_node()
            .and_then(|node| recorder.own_ceiling(node));
        (children, own)
    };
    if let Some(own) = own {
        return Ok(Some(own));
    }
    if children.len() != arguments.len() {
        return Err(Error::InvalidArtifact);
    }
    let mut ceilings = Vec::with_capacity(arguments.len());
    for (operand, node) in arguments.iter().zip(children) {
        let shape = shape_ceiling(operand, node, max, proof.caps, recorder, parser)?;
        let (claim, bounded_by) = recorder
            .borrow()
            .claimed_ceiling(node)
            .unwrap_or((max, None));
        let mut ceiling = shape;
        // The witness the addition cites for this operand, if it applies.
        if callee == "core.integer.add" {
            let cited = recorder.borrow().cite();
            let limit = match cited {
                Cite::Only(Some(Witness::Ceiling(at))) => (text_field(operand, "kind")? == "local")
                    .then(|| {
                        let id = text_field(field(operand, "ref")?, "id")?;
                        Ok::<_, Error>(
                            proof
                                .caps
                                .iter()
                                .position(|(key, _)| *key == id)
                                .filter(|&position| position == at)
                                .map(|_| proof.caps[id]),
                        )
                    })
                    .transpose()?
                    .flatten(),
                Cite::Only(Some(Witness::Fact(at))) => match proof.facts.get(at) {
                    Some(fact) => upper_limit(operand, &[*fact], parser, 0)?,
                    None => None,
                },
                Cite::Only(Some(Witness::Branch(at))) => match proof.branch_facts().get(at) {
                    Some(fact) => upper_limit(operand, &[*fact], parser, 0)?,
                    None => None,
                },
                _ => None,
            };
            if let (Some(limit), Cite::Only(Some(witness))) = (limit, cited) {
                if limit < max {
                    proof.prove(witness);
                    ceiling = ceiling.min(limit);
                }
            }
        }
        // The one fact or branch predicate the certificate cites for this
        // bound, and no other, is read. A cited witness must prove it.
        if let Some(witness) = bounded_by {
            let fact = match witness {
                Witness::Fact(at) => proof.facts.get(at),
                Witness::Branch(at) => proof.branch_facts().get(at),
                Witness::Ceiling(_) | Witness::Path(_) => None,
            }
            .ok_or(Error::InvalidArtifact)?;
            recorder.borrow_mut().spend(1);
            if upper_limit(operand, &[*fact], parser, 0)?.is_none_or(|limit| limit > claim) {
                return Err(Error::InvalidArtifact);
            }
            ceiling = ceiling.min(claim);
        } else if ceiling > claim {
            // Nothing the certificate cites proves the claimed ceiling.
            return Err(Error::InvalidArtifact);
        }
        recorder.borrow_mut().set_effective(node, ceiling);
        ceilings.push(ceiling);
    }
    let own = match (callee, ceilings.as_slice()) {
        ("core.integer.add", [left, right]) => left.checked_add(*right),
        ("core.integer.min", [left, right]) => Some((*left).min(*right)),
        ("core.integer.max", [left, right]) => Some((*left).max(*right)),
        _ => return Err(Error::InvalidArtifact),
    };
    if let Some(own) = own {
        let mut recorder = recorder.borrow_mut();
        if let Some(node) = recorder.open_node() {
            recorder.set_own_ceiling(node, own);
        }
    }
    Ok(own)
}

/// Checking: the ceiling of the closed node at `node` from its shape alone.
fn shape_ceiling(
    value: &Value,
    node: Mark,
    max: u64,
    caps: &Caps<'_>,
    recorder: &RefCell<Recorder>,
    parser: &mut Parser<'_>,
) -> Result<u64, Error> {
    parser.enter(0)?;
    Ok(match text_field(value, "kind")? {
        "local" => {
            let id = text_field(field(value, "ref")?, "id")?;
            caps.get(id).map_or(max, |cap| (*cap).min(max))
        }
        "const" => unsigned_literal(value)?,
        "call" => match text_field(value, "callee")? {
            "core.bytes.count" => {
                let [coordinate] = array(field(value, "typeArgs")?)? else {
                    return Err(Error::InvalidArtifact);
                };
                let RuntimeType::Bytes { max: bytes, .. } = parser.ty(text(coordinate)?, 1)? else {
                    return Err(Error::InvalidArtifact);
                };
                bytes.min(max)
            }
            "core.integer.add" | "core.integer.min" | "core.integer.max" => {
                recorder.borrow().own_ceiling(node).unwrap_or(max)
            }
            _ => max,
        },
        _ => max,
    })
}

/// Checking: verifies a `let`'s certified carried ceiling. `value` is the
/// bound value at node `node`, of an unsigned type that holds at most
/// `max`. Returns the verified cap, `None` when the certificate carries
/// none, or refuses a claim that nothing verifies.
pub(crate) fn check_carried(
    value: &Value,
    node: Mark,
    max: u64,
    caps: &Caps<'_>,
    facts: &[&Value],
    recorder: &RefCell<Recorder>,
    parser: &mut Parser<'_>,
) -> Result<Option<u64>, Error> {
    let Some((cap, bounded_by)) = recorder.borrow_mut().take_carried(node) else {
        return Ok(None);
    };
    if cap >= max {
        return Err(Error::InvalidArtifact);
    }
    // The one fact the certificate cites for this cap, and no other, is
    // read; a cited fact must prove it. Without one, the shape must.
    let Some(witness) = bounded_by else {
        if shape_ceiling(value, node, max, caps, recorder, parser)? <= cap {
            return Ok(Some(cap));
        }
        return Err(Error::InvalidArtifact);
    };
    let Witness::Fact(at) = witness else {
        return Err(Error::InvalidArtifact);
    };
    let fact = facts.get(at).ok_or(Error::InvalidArtifact)?;
    recorder.borrow_mut().spend(1);
    if upper_limit(value, &[*fact], parser, 0)?.is_some_and(|limit| limit <= cap) {
        return Ok(Some(cap));
    }
    Err(Error::InvalidArtifact)
}

/// Records, for each operand of an addition proven at `tier` (0: no facts,
/// 1: dominating facts, 2: and branch predicates), the one carried ceiling,
/// fact or branch predicate that gives its smallest bound below `max`.
/// It judges on a scratch parser, so recording spends none of the
/// judgment's own work budget.
fn addition_witnesses(
    arguments: &[Value],
    max: u64,
    proof: Proof<'_, '_>,
    tier: u8,
    parser: &Parser<'_>,
) -> Result<(), Error> {
    let mut scratch = Parser {
        types: parser.types,
        coordinate: parser.coordinate,
        remaining: MAX_PROGRAM_NODES,
        certified: None,
    };
    for operand in arguments {
        let mut best: Option<(u64, Witness)> = None;
        let mut offer = |bound: u64, witness: Witness| {
            if bound < max && best.is_none_or(|(current, _)| bound < current) {
                best = Some((bound, witness));
            }
        };
        if text_field(operand, "kind")? == "local" {
            let id = text_field(field(operand, "ref")?, "id")?;
            if let Some(index) = proof.caps.keys().position(|key| *key == id) {
                offer(proof.caps[id], Witness::Ceiling(index));
            }
        }
        if tier >= 1 {
            for (index, fact) in proof.facts.iter().enumerate() {
                if let Some(limit) = upper_limit(operand, &[*fact], &mut scratch, 0)? {
                    offer(limit, Witness::Fact(index));
                }
            }
        }
        if tier >= 2 {
            for (index, fact) in proof.branch_facts().iter().enumerate() {
                if let Some(limit) = upper_limit(operand, &[*fact], &mut scratch, 0)? {
                    offer(limit, Witness::Branch(index));
                }
            }
        }
        if let Some((_, witness)) = best {
            proof.prove(witness);
        }
    }
    Ok(())
}

/// The proven upper bound of the unsigned term `value`, whose type holds at
/// most `max`. Constants, counts, carried binding caps and already checked
/// nested additions can narrow a bound, and so can a dominating fact comparing
/// the term with a constant; every other term has its full declared width.
/// Fresh helper frames receive no caller facts. The parser's combined
/// work/depth ceiling covers this walk.
pub fn unsigned_ceiling(
    value: &Value,
    max: u64,
    caps: &Caps<'_>,
    facts: &[&Value],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<u64, Error> {
    let structural = structural_ceiling(value, max, caps, facts, parser, depth)?;
    Ok(upper_limit(value, facts, parser, depth + 1)?
        .map_or(structural, |limit| structural.min(limit)))
}

/// The upper bound of `value` from its own shape, before any fact about the
/// whole term is applied. `facts` are only forwarded to the nested-addition
/// recursion; the structural ceiling itself comes from caps, counts and
/// widths.
fn structural_ceiling(
    value: &Value,
    max: u64,
    caps: &Caps<'_>,
    facts: &[&Value],
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<u64, Error> {
    parser.enter(depth)?;
    if text_field(value, "kind")? == "local" {
        let id = text_field(field(value, "ref")?, "id")?;
        return Ok(caps.get(id).map_or(max, |cap| (*cap).min(max)));
    }
    if text_field(value, "kind")? == "call" && text_field(value, "callee")? == "core.bytes.count" {
        // A count never exceeds its operand's byte maximum.
        let [coordinate] = array(field(value, "typeArgs")?)? else {
            return Err(Error::InvalidArtifact);
        };
        let RuntimeType::Bytes { max: bytes, .. } = parser.ty(text(coordinate)?, depth + 1)? else {
            return Err(Error::InvalidArtifact);
        };
        return Ok(bytes.min(max));
    }
    if text_field(value, "kind")? == "const" {
        return unsigned_literal(value);
    }
    if text_field(value, "kind")? == "call" {
        let callee = text_field(value, "callee")?;
        if callee == "core.integer.min" || callee == "core.integer.max" {
            // `min` is at most either operand's ceiling; `max` at most the larger.
            let [left, right] = array(field(value, "args")?)? else {
                return Err(Error::InvalidArtifact);
            };
            let left = unsigned_ceiling(left, max, caps, facts, parser, depth + 1)?;
            let right = unsigned_ceiling(right, max, caps, facts, parser, depth + 1)?;
            return Ok(if callee == "core.integer.min" {
                left.min(right)
            } else {
                left.max(right)
            });
        }
    }
    if text_field(value, "kind")? == "call" && text_field(value, "callee")? == "core.integer.add" {
        let [left, right] = array(field(value, "args")?)? else {
            return Err(Error::InvalidArtifact);
        };
        return unsigned_ceiling(left, max, caps, facts, parser, depth + 1)?
            .checked_add(unsigned_ceiling(
                right,
                max,
                caps,
                facts,
                parser,
                depth + 1,
            )?)
            .ok_or(Error::UnsupportedProgram);
    }
    Ok(max)
}

fn unsigned_literal(value: &Value) -> Result<u64, Error> {
    if text_field(value, "kind")? != "const" {
        return Err(Error::UnsupportedProgram);
    }
    number(field(field(value, "value")?, "value")?)
}
pub fn check_predicate<'v>(
    value: &'v Value,
    scope: &Scope<'_>,
    proof: Proof<'_, 'v>,
    definitions: &BTreeMap<String, Definition<'_>>,
    source: bool,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<(), Error> {
    let Some(recorder) = proof.recorder else {
        return check_predicate_node(value, scope, proof, definitions, source, parser, depth);
    };
    let mark = recorder.borrow_mut().open();
    let judged = check_predicate_node(value, scope, proof, definitions, source, parser, depth);
    match &judged {
        Ok(()) => recorder.borrow_mut().close(None),
        Err(_) => recorder.borrow_mut().rollback(mark),
    }
    judged
}

/// One predicate node's judgment, without opening its certificate record.
fn check_predicate_node<'v>(
    value: &'v Value,
    scope: &Scope<'_>,
    proof: Proof<'_, 'v>,
    definitions: &BTreeMap<String, Definition<'_>>,
    source: bool,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<(), Error> {
    parser.enter(depth)?;
    match text_field(value, "kind")? {
        "any" => {
            exact_fields(value, &["kind", "values"])?;
            let values = array(field(value, "values")?)?;
            if values.is_empty() {
                return Err(Error::InvalidArtifact);
            }
            let mut path = proof.path.to_vec();
            for value in values {
                check_predicate(
                    value,
                    scope,
                    Proof {
                        path: &path,
                        ..proof
                    },
                    definitions,
                    source,
                    parser,
                    depth + 1,
                )?;
                path.push((value, false));
            }
            return Ok(());
        }
        "all" => {
            exact_fields(value, &["kind", "values"])?;
            let values = array(field(value, "values")?)?;
            if values.is_empty() {
                return Err(Error::InvalidArtifact);
            }
            // Each conjunct is proven only by the conjuncts before it.
            let mut prefix = proof.facts.to_vec();
            for value in values {
                check_predicate(
                    value,
                    scope,
                    Proof {
                        caps: proof.caps,
                        facts: &prefix,
                        branch: proof.branch,
                        reads_branch: proof.reads_branch,
                        path: proof.path,
                        recorder: proof.recorder,
                    },
                    definitions,
                    source,
                    parser,
                    depth + 1,
                )?;
                prefix.push(value);
            }
            return Ok(());
        }
        "not" => {
            exact_fields(value, &["kind", "value"])?;
            return check_predicate(
                field(value, "value")?,
                scope,
                proof,
                definitions,
                source,
                parser,
                depth + 1,
            );
        }
        _ => {}
    }
    exact_fields(value, &["kind", "op", "left", "right"])?;
    require_text(value, "kind", "compare")?;
    let left = infer(
        field(value, "left")?,
        scope,
        proof,
        definitions,
        source,
        parser,
        depth + 1,
    )?;
    let right = infer(
        field(value, "right")?,
        scope,
        proof,
        definitions,
        source,
        parser,
        depth + 1,
    )?;
    // Compare opaque values only within the exact same nominal contract. The
    // scalar representation determines supported operators and runtime cost.
    let (left, right) =
        if matches!(left, RuntimeType::Nominal(..)) || matches!(right, RuntimeType::Nominal(..)) {
            if left != right {
                return Err(Error::InvalidArtifact);
            }
            (
                left.representation().clone(),
                right.representation().clone(),
            )
        } else {
            (left, right)
        };
    match (text_field(value, "op")?, left, right) {
        ("==" | "!=", RuntimeType::Bool, RuntimeType::Bool)
        | ("==" | "!=", RuntimeType::Bytes { .. }, RuntimeType::Bytes { .. }) => Ok(()),
        (
            "==" | "!=" | "<" | "<=" | ">" | ">=",
            RuntimeType::Unsigned(left),
            RuntimeType::Unsigned(right),
        ) if left == right => Ok(()),
        _ => Err(Error::UnsupportedProgram),
    }
}

/// Prove the actual combined expression/predicate/call aperture before running
/// any instruction. Suffix height is intrinsic, independent of traversal order.
///
/// The walk visits each decoded node once, so its budget only has to cover
/// the largest decode budget: [`CERTIFIED_WORK`](super::model::CERTIFIED_WORK),
/// under which an effect program's helpers are judged at installation
/// (flyingrobots/echo#1243). It never refuses a program its decoder accepted.
pub fn check_roots<'a>(
    helpers: &BTreeMap<String, Helper>,
    expressions: impl IntoIterator<Item = &'a Expr>,
    predicates: impl IntoIterator<Item = &'a Predicate>,
) -> Result<(), Error> {
    let mut heights = Heights {
        helpers,
        completed: BTreeMap::new(),
        visiting: BTreeSet::new(),
        remaining: super::model::CERTIFIED_WORK,
    };
    for name in helpers.keys() {
        if heights.helper(name, 1)? + 1 > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
    }
    for expression in expressions {
        heights.expr(expression, 0)?;
    }
    for predicate in predicates {
        heights.predicate(predicate, 0)?;
    }
    Ok(())
}
struct Heights<'a> {
    helpers: &'a BTreeMap<String, Helper>,
    completed: BTreeMap<String, usize>,
    visiting: BTreeSet<String>,
    remaining: usize,
}
impl Heights<'_> {
    fn enter(&mut self, depth: usize) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(Error::UnsupportedProgram)?;
        Ok(())
    }
    fn helper(&mut self, name: &str, prefix: usize) -> Result<usize, Error> {
        self.enter(prefix)?;
        if self.visiting.contains(name) {
            return Err(Error::InvalidArtifact);
        }
        if let Some(height) = self.completed.get(name) {
            if prefix + height > MAX_DEPTH {
                return Err(Error::UnsupportedProgram);
            }
            return Ok(*height);
        }
        let helper = self.helpers.get(name).ok_or(Error::UnsupportedProgram)?;
        self.visiting.insert(name.to_owned());
        let mut height = type_height(&helper.ty);
        for parameter in &helper.params {
            height = height.max(type_height(&parameter.ty));
        }
        for binding in &helper.bindings {
            height = height
                .max(self.expr(&binding.value, prefix)?)
                .max(type_height(&binding.ty));
        }
        height = height.max(self.expr(&helper.result, prefix)?);
        if prefix + height > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        self.visiting.remove(name);
        self.completed.insert(name.to_owned(), height);
        Ok(height)
    }
    fn expr(&mut self, expression: &Expr, depth: usize) -> Result<usize, Error> {
        self.enter(depth)?;
        let height = match expression {
            Expr::Constant(..) | Expr::Local(..) | Expr::Fail(_) => 0,
            Expr::Variant { payload, .. } => match payload {
                Some(payload) => self.expr(payload, depth + 1)? + 1,
                None => 1,
            },
            Expr::Match(scrutinee, arms) => {
                let mut height = self.expr(scrutinee, depth + 1)?;
                for arm in arms {
                    height = height.max(self.expr(&arm.body, depth + 1)?);
                }
                height + 1
            }
            Expr::Field(base, _) => self.expr(base, depth + 1)? + 1,
            Expr::List(values) => {
                let mut maximum = 0;
                for value in values {
                    maximum = maximum.max(self.expr(value, depth + 1)? + 1);
                }
                maximum
            }
            Expr::Record(fields) | Expr::OrderedRecord(fields) => {
                let mut maximum = 0;
                for (_, value) in fields {
                    maximum = maximum.max(self.expr(value, depth + 1)? + 1);
                }
                maximum
            }
            Expr::If(condition, yes, no) => {
                self.predicate(condition, depth + 1)?
                    .max(self.expr(yes, depth + 1)?)
                    .max(self.expr(no, depth + 1)?)
                    + 1
            }
            Expr::Fold {
                initial,
                step,
                state,
                ..
            } => {
                let helper = self.helpers.get(step).ok_or(Error::UnsupportedProgram)?;
                if !helper.source_owned
                    || !helper.fold_capability
                    || helper.params.len() != 1
                    || helper.params[0].ty != *state
                    || helper.ty != *state
                    || self
                        .visiting
                        .iter()
                        .any(|owner| !self.helpers[owner].source_owned)
                {
                    return Err(Error::InvalidArtifact);
                }
                // Zero iterations still retain a closed, acyclic helper graph.
                self.helper(step, depth + 1)?
                    .max(self.expr(initial, depth + 1)?)
                    .max(type_height(state))
                    + 1
            }
            Expr::Call(name, args) => {
                let helper = self.helpers.get(name).ok_or(Error::UnsupportedProgram)?;
                if helper.params.len() != args.len() {
                    return Err(Error::InvalidArtifact);
                }
                if helper.source_owned
                    && self
                        .visiting
                        .iter()
                        .any(|owner| !self.helpers[owner].source_owned)
                {
                    return Err(Error::InvalidArtifact);
                }
                let mut maximum = self.helper(name, depth + 1)?;
                for argument in args {
                    maximum = maximum.max(self.expr(argument, depth + 1)?);
                }
                maximum + 1
            }
            Expr::Integer {
                operation,
                left,
                right,
                ..
            } => {
                // A checked result is an Option cell around the word.
                let shell = usize::from(!matches!(
                    operation,
                    IntegerOperation::Min | IntegerOperation::Max
                ));
                self.expr(left, depth + 1)?
                    .max(self.expr(right, depth + 1)?)
                    .max(shell)
                    + 1
            }
            Expr::Option { item, args, .. } => {
                // A present Option nests its item one level below the value.
                let mut maximum = type_height(item) + 1;
                for argument in args {
                    maximum = maximum.max(self.expr(argument, depth + 1)?);
                }
                maximum + 1
            }
            Expr::ListLength { ty, value } => self.expr(value, depth + 1)?.max(type_height(ty)) + 1,
            Expr::ListAt { ty, value, index }
            | Expr::ListAppend {
                ty,
                value,
                item: index,
            } => {
                self.expr(value, depth + 1)?
                    .max(self.expr(index, depth + 1)?)
                    .max(type_height(ty))
                    + 1
            }
            Expr::ListConcat {
                left_type,
                right_type,
                left,
                right,
            } => {
                self.expr(left, depth + 1)?
                    .max(self.expr(right, depth + 1)?)
                    .max(type_height(left_type))
                    .max(type_height(right_type))
                    + 1
            }
            Expr::Identity(intrinsic, args) => {
                let mut maximum = 0;
                for ty in intrinsic.parameter_types() {
                    maximum = maximum.max(type_height(&ty));
                }
                for argument in args {
                    maximum = maximum.max(self.expr(argument, depth + 1)?);
                }
                maximum + 1
            }
            Expr::ByteUtf8 { value, .. }
            | Expr::ByteLength { value, .. }
            | Expr::ByteCount { value, .. } => self.expr(value, depth + 1)? + 1,
            Expr::ByteAt { value, index, .. } => {
                self.expr(value, depth + 1)?
                    .max(self.expr(index, depth + 1)?)
                    + 1
            }
            Expr::ByteSlice {
                value, start, end, ..
            } => {
                self.expr(value, depth + 1)?
                    .max(self.expr(start, depth + 1)?)
                    .max(self.expr(end, depth + 1)?)
                    + 1
            }
            Expr::ByteConcat { left, right, .. }
            | Expr::UnsignedSubtract { left, right, .. }
            | Expr::UnsignedAdd { left, right, .. } => {
                self.expr(left, depth + 1)?
                    .max(self.expr(right, depth + 1)?)
                    + 1
            }
        };
        if depth + height > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        Ok(height)
    }
    fn predicate(&mut self, predicate: &Predicate, depth: usize) -> Result<usize, Error> {
        self.enter(depth)?;
        let height = match predicate {
            Predicate::Compare { left, right, .. } => {
                self.expr(left, depth + 1)?
                    .max(self.expr(right, depth + 1)?)
                    + 1
            }
            Predicate::Not(value) => self.predicate(value, depth + 1)? + 1,
            Predicate::All(values) | Predicate::Any(values) => {
                let mut maximum = 0;
                for value in values {
                    maximum = maximum.max(self.predicate(value, depth + 1)?);
                }
                maximum + 1
            }
        };
        if depth + height > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        Ok(height)
    }
}
fn type_height(ty: &RuntimeType) -> usize {
    match ty {
        RuntimeType::Nominal(_, representation) => type_height(representation),
        RuntimeType::Option(item) => type_height(item) + 1,
        RuntimeType::Variant { cases, .. } => {
            1 + cases
                .values()
                .filter_map(Option::as_ref)
                .map(type_height)
                .max()
                .unwrap_or(0)
        }
        RuntimeType::List { item, max } => {
            if *max == 0 {
                0
            } else {
                item.as_ref().map_or(0, |ty| type_height(ty) + 1)
            }
        }
        RuntimeType::Record(fields) => fields
            .iter()
            .map(|(_, ty)| type_height(ty) + 1)
            .max()
            .unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod byte_literals_tests;

#[cfg(test)]
mod predicate_validation_tests {
    use super::*;
    fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        Value::Map(
            fields
                .into_iter()
                .map(|(k, v)| (Value::Text(k.into()), v))
                .collect(),
        )
    }
    fn boolean(value: bool) -> Value {
        map([
            ("kind", Value::Text("const".into())),
            (
                "value",
                map([
                    ("kind", Value::Text("bool".into())),
                    ("value", Value::Bool(value)),
                ]),
            ),
        ])
    }
    fn compare() -> Value {
        map([
            ("kind", Value::Text("compare".into())),
            ("op", Value::Text("==".into())),
            ("left", boolean(true)),
            ("right", boolean(false)),
        ])
    }
    fn wrapper(kind: &str, value: Value) -> Value {
        if kind == "all" {
            map([
                ("kind", Value::Text(kind.into())),
                ("values", Value::Array(vec![value])),
            ])
        } else {
            map([("kind", Value::Text(kind.into())), ("value", value)])
        }
    }
    fn checked(wire: &Value) -> Result<(), Error> {
        let types = Value::Map(vec![]);
        let mut parser = Parser {
            types: &types,
            coordinate: "generic.predicates@1",
            remaining: MAX_PROGRAM_NODES,
            certified: None,
        };
        check_predicate(
            wire,
            &BTreeMap::new(),
            Proof {
                caps: &BTreeMap::new(),
                facts: &[],
                branch: &[],
                reads_branch: true,
                path: &[],
                recorder: None,
            },
            &BTreeMap::new(),
            true,
            &mut parser,
            0,
        )
    }
    #[test]
    fn source_helper_predicates_validate_closed_conjunction_negation_and_combined_depth() {
        for (wrappers, accepted) in [(0, true), (63, true), (64, false)] {
            let mut wire = compare();
            for index in 0..wrappers {
                wire = wrapper(if index % 2 == 0 { "all" } else { "not" }, wire);
            }
            if accepted {
                assert_eq!(checked(&wire), Ok(()));
            } else {
                assert_eq!(checked(&wire), Err(Error::UnsupportedProgram));
            }
        }
        assert_eq!(
            checked(&map([
                ("kind", Value::Text("all".into())),
                ("values", Value::Array(vec![]))
            ])),
            Err(Error::InvalidArtifact)
        );
        let wire = map([
            ("kind", Value::Text("all".into())),
            (
                "values",
                Value::Array(vec![
                    compare(),
                    map([("kind", Value::Text("unknown".into()))]),
                ]),
            ),
        ]);
        assert_eq!(checked(&wire), Err(Error::InvalidArtifact));
    }
    #[test]
    fn source_helper_utf8_requires_exact_operand_coordinate() {
        let local = map([
            ("id", Value::Text("arg.0".into())),
            ("alphaName", Value::Text("$arg0".into())),
            ("type", Value::Text("Bytes<max=32>".into())),
        ]);
        let scope = BTreeMap::from([("arg.0", &local)]);
        for (declared, accepted) in [("Bytes<max=32>", true), ("Bytes<max=64>", false)] {
            let call = map([
                ("kind", Value::Text("call".into())),
                ("callee", Value::Text("core.bytes.isUtf8".into())),
                (
                    "args",
                    Value::Array(vec![map([
                        ("kind", Value::Text("local".into())),
                        ("ref", local.clone()),
                    ])]),
                ),
                ("typeArgs", Value::Array(vec![Value::Text(declared.into())])),
            ]);
            let types = Value::Map(vec![]);
            let mut parser = Parser {
                types: &types,
                coordinate: "generic.predicates@1",
                remaining: MAX_PROGRAM_NODES,
                certified: None,
            };
            let result = infer(
                &call,
                &scope,
                Proof {
                    caps: &BTreeMap::new(),
                    facts: &[],
                    branch: &[],
                    reads_branch: true,
                    path: &[],
                    recorder: None,
                },
                &BTreeMap::new(),
                true,
                &mut parser,
                0,
            );
            if accepted {
                assert_eq!(result, Ok(RuntimeType::Bool));
            } else {
                assert_eq!(result, Err(Error::UnsupportedProgram));
            }
        }
    }
    #[test]
    fn source_helper_addition_proves_identity_without_borrowing_caller_bounds() {
        for (width, max) in [("U32", u64::from(u32::MAX)), ("U64", u64::MAX)] {
            let local = map([
                ("id", Value::Text("arg.0".into())),
                ("alphaName", Value::Text("$arg0".into())),
                ("type", Value::Text(width.into())),
            ]);
            for extra in [0, 1] {
                let call = map([
                    ("kind", Value::Text("call".into())),
                    ("callee", Value::Text("core.integer.add".into())),
                    ("typeArgs", Value::Array(vec![Value::Text(width.into())])),
                    (
                        "args",
                        Value::Array(vec![
                            map([
                                ("kind", Value::Text("local".into())),
                                ("ref", local.clone()),
                            ]),
                            map([
                                ("kind", Value::Text("const".into())),
                                (
                                    "value",
                                    map([
                                        ("kind", Value::Text("int".into())),
                                        ("width", Value::Text(width.into())),
                                        ("value", Value::Integer(extra)),
                                    ]),
                                ),
                            ]),
                        ]),
                    ),
                ]);
                let types = Value::Map(vec![]);
                let mut parser = Parser {
                    types: &types,
                    coordinate: "generic.addition@1",
                    remaining: MAX_PROGRAM_NODES,
                    certified: None,
                };
                let result = infer(
                    &call,
                    &BTreeMap::from([("arg.0", &local)]),
                    Proof {
                        caps: &BTreeMap::new(),
                        facts: &[],
                        branch: &[],
                        reads_branch: true,
                        path: &[],
                        recorder: None,
                    },
                    &BTreeMap::new(),
                    true,
                    &mut parser,
                    0,
                );
                assert_eq!(
                    result,
                    if extra == 0 {
                        Ok(RuntimeType::Unsigned(max))
                    } else {
                        Err(Error::UnsupportedProgram)
                    }
                );
            }
        }
    }
}
