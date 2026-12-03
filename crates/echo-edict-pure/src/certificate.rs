// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The typing certificate, `echo.typing-certificate/v1` (ruling C020, with
//! the round bounds of ruling C022).
//!
//! The typing judgment in [`crate::functions`] and
//! [`crate::instruction_relation`] fills a [`Recorder`] while it judges, so
//! the certificate is recorded by the same rules that check it (C020 T5).
//! With no recorder, the judgment, its results and its charges are unchanged.
//!
//! The certificate is a canonical CBOR map:
//!
//! - `schema`: `echo.typing-certificate/v1`.
//! - `types`: interned runtime types. An entry names its children by index,
//!   and only by lower indices.
//! - `names`: `[name, type]` for each type the Core module declares.
//! - `helpers`: `[name, [parameter types], result type]` for each helper.
//! - `bodies`: `[label, nodes, rounds]` for each helper (`helper:<name>`)
//!   and then the intent (`intent:<name>`).
//!   - `nodes`: one `[type, proofs, ceiling]` per expression or predicate
//!     node in the judgment's pre-order. `type` is a type index, or `null`
//!     for a predicate. `proofs` holds one `[source, index]` per proof
//!     obligation that a fact discharged: source 0 is a dominating fact (an
//!     input constraint, a helper precondition or an earlier conjunct), 1 an
//!     enclosing `then`-arm predicate, 2 a carried ceiling, 3 a signed path
//!     fact (an enclosing branch or lazy-operand predicate with the truth it
//!     holds at the node, outermost first). Each index names one entry of the
//!     facts, branch predicates, carried ceilings (in local-identity order)
//!     or path facts visible at that node. An obligation that holds without
//!     a fact has no entry. `ceiling` is the node's proven unsigned upper
//!     bound when the node is an unsigned operand of `+`, `min` or `max`,
//!     and `null` otherwise, so each operand bound is checked from its own
//!     children's ceilings or one cited fact.
//!   - `rounds`: one `[bound, node]` per loop or fold (C022 rule 2): its
//!     certified round bound and the node that certifies it, the loop's
//!     iterable (whose list maximum the bound covers) or the fold itself.
//!   - `ceilings`: one `[node, cap]` per `let` whose unsigned value carries a
//!     ceiling below its width to later nodes: the value's node and the cap.
use crate::model::RuntimeType;
use crate::values::{array, exact_fields, field, number, require_text, text as text_of};
use crate::EvaluationError as Error;
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode_value, encode_canonical_cbor_v1 as encode,
    CanonicalValueV1 as Value,
};
use std::collections::BTreeMap;

/// The certificate's schema identifier.
pub const SCHEMA: &str = "echo.typing-certificate/v1";

/// What discharged one proof obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Witness {
    /// A dominating fact, by index into the facts visible at the node.
    Fact(usize),
    /// An enclosing `then`-arm predicate, by index, outermost first.
    Branch(usize),
    /// A carried ceiling, by index in local-identity order.
    Ceiling(usize),
    /// A signed path fact, by index, outermost first.
    Path(usize),
}

/// How a judgment discharged an obligation it proved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discharge {
    /// The obligation holds without a fact.
    Free,
    /// One fact discharged it.
    By(Witness),
}

struct Node {
    ty: Option<u64>,
    proofs: Vec<Witness>,
    ceiling: Option<u64>,
}

struct Body {
    label: String,
    nodes: Vec<Node>,
    rounds: Vec<(u64, usize)>,
    ceilings: Vec<(usize, u64)>,
}

/// An open node and the nodes opened directly inside it, in order.
struct Open {
    node: usize,
    children: Vec<usize>,
}

/// Collects the certificate while the judgment runs, or, in check mode
/// ([`Recorder::checking`]), compares each record the judgment makes with
/// the certificate's entry at the same place.
#[derive(Default)]
pub struct Recorder {
    types: Vec<Value>,
    interned: BTreeMap<Vec<u8>, u64>,
    bodies: Vec<Body>,
    open: Vec<Open>,
    check: Option<Box<Check>>,
}

/// What a judgment site may read to discharge one obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cite {
    /// Recording: search every visible fact.
    Any,
    /// Checking: only the cited witness, or, when `None`, no fact at all.
    Only(Option<Witness>),
}

impl Cite {
    /// The indices of `source`'s `len` visible entries this site may test:
    /// all of them when recording, else at most the one cited.
    #[must_use]
    pub fn indices(self, source: fn(usize) -> Witness, len: usize) -> std::ops::Range<usize> {
        match self {
            Self::Any => 0..len,
            Self::Only(Some(witness)) => (0..len)
                .find(|&at| source(at) == witness)
                .map_or(0..0, |at| at..at + 1),
            Self::Only(None) => 0..0,
        }
    }
}

/// A decoded certificate and the check's place in it.
struct Check {
    types: Vec<RuntimeType>,
    names: Vec<(String, u64)>,
    helpers: Vec<(String, Vec<u64>, u64)>,
    bodies: Vec<Body>,
    /// The body being checked, or `None` before the first.
    body: Option<usize>,
    /// The next node record of the current body.
    next: usize,
    /// How many of each open node's proofs have been consumed.
    used: Vec<usize>,
    /// How many of the current body's rounds and ceilings have been consumed.
    rounds: usize,
    ceilings: usize,
    /// Each node's verified unsigned ceiling, once its parent has checked it.
    effective: Vec<Option<u64>>,
    /// Each `+`, `min` or `max` node's ceiling from its verified operands.
    own: Vec<Option<u64>>,
    /// Whether any record disagreed with the certificate.
    refused: bool,
    /// Work spent: one unit per certificate entry and per comparison.
    work: u64,
}

impl Check {
    fn current(&self) -> Option<&Body> {
        self.body.and_then(|body| self.bodies.get(body))
    }
}

/// A point to which a refused judgment attempt rolls its records back.
#[derive(Clone, Copy)]
pub struct Mark(usize);

impl Recorder {
    /// A recorder that checks the judgment against `certificate` instead of
    /// recording it. The types table is decoded once, each entry from lower
    /// entries only.
    ///
    /// # Errors
    /// [`Error::InvalidArtifact`] when the bytes are not a well-formed
    /// `echo.typing-certificate/v1` value.
    pub fn checking(certificate: &[u8]) -> Result<Self, Error> {
        let value = decode_value(certificate).map_err(|_| Error::InvalidArtifact)?;
        if encode(&value).map_err(|_| Error::InvalidArtifact)? != certificate {
            return Err(Error::InvalidArtifact);
        }
        exact_fields(&value, &["schema", "types", "names", "helpers", "bodies"])?;
        require_text(&value, "schema", SCHEMA).map_err(|_| Error::InvalidArtifact)?;
        let mut work = 0_u64;
        let mut types: Vec<RuntimeType> = Vec::new();
        for entry in array(field(&value, "types")?)? {
            work += 1;
            let ty = decode_type(entry, &types)?;
            types.push(ty);
        }
        let index = |value: &Value| -> Result<u64, Error> {
            let at = number(value)?;
            if usize::try_from(at).map_or(true, |at| at >= types.len()) {
                return Err(Error::InvalidArtifact);
            }
            Ok(at)
        };
        let mut names = Vec::new();
        for entry in array(field(&value, "names")?)? {
            work += 1;
            let [name, ty] = array(entry)? else {
                return Err(Error::InvalidArtifact);
            };
            names.push((text_of(name)?.to_owned(), index(ty)?));
        }
        let mut helpers = Vec::new();
        for entry in array(field(&value, "helpers")?)? {
            work += 1;
            let [name, params, result] = array(entry)? else {
                return Err(Error::InvalidArtifact);
            };
            let params = array(params)?
                .iter()
                .map(&index)
                .collect::<Result<Vec<_>, _>>()?;
            helpers.push((text_of(name)?.to_owned(), params, index(result)?));
        }
        let mut bodies = Vec::new();
        for entry in array(field(&value, "bodies")?)? {
            let [label, nodes, rounds, ceilings] = array(entry)? else {
                return Err(Error::InvalidArtifact);
            };
            let mut body = Body {
                label: text_of(label)?.to_owned(),
                nodes: Vec::new(),
                rounds: Vec::new(),
                ceilings: Vec::new(),
            };
            for node in array(nodes)? {
                work += 1;
                let [ty, proofs, ceiling] = array(node)? else {
                    return Err(Error::InvalidArtifact);
                };
                let ty = match ty {
                    Value::Null => None,
                    ty => Some(index(ty)?),
                };
                let proofs = array(proofs)?
                    .iter()
                    .map(|proof| {
                        let [source, at] = array(proof)? else {
                            return Err(Error::InvalidArtifact);
                        };
                        let at =
                            usize::try_from(number(at)?).map_err(|_| Error::InvalidArtifact)?;
                        Ok(match number(source)? {
                            0 => Witness::Fact(at),
                            1 => Witness::Branch(at),
                            2 => Witness::Ceiling(at),
                            3 => Witness::Path(at),
                            _ => return Err(Error::InvalidArtifact),
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                work += proofs.len() as u64;
                let ceiling = match ceiling {
                    Value::Null => None,
                    ceiling => Some(number(ceiling)?),
                };
                body.nodes.push(Node {
                    ty,
                    proofs,
                    ceiling,
                });
            }
            let node_index = |value: &Value, len: usize| -> Result<usize, Error> {
                usize::try_from(number(value)?)
                    .ok()
                    .filter(|&at| at < len)
                    .ok_or(Error::InvalidArtifact)
            };
            for round in array(rounds)? {
                work += 1;
                let [bound, node] = array(round)? else {
                    return Err(Error::InvalidArtifact);
                };
                body.rounds
                    .push((number(bound)?, node_index(node, body.nodes.len())?));
            }
            for ceiling in array(ceilings)? {
                work += 1;
                let [node, cap] = array(ceiling)? else {
                    return Err(Error::InvalidArtifact);
                };
                body.ceilings
                    .push((node_index(node, body.nodes.len())?, number(cap)?));
            }
            bodies.push(body);
        }
        Ok(Self {
            check: Some(Box::new(Check {
                types,
                names,
                helpers,
                bodies,
                body: None,
                next: 0,
                used: Vec::new(),
                rounds: 0,
                ceilings: 0,
                effective: Vec::new(),
                own: Vec::new(),
                refused: false,
                work,
            })),
            ..Self::default()
        })
    }

    /// Whether this recorder checks a certificate rather than recording one.
    #[must_use]
    pub fn is_checking(&self) -> bool {
        self.check.is_some()
    }

    /// The certified type of each declared Core type name, in the
    /// certificate's order (check mode only).
    #[must_use]
    pub fn certified_names(&self) -> Vec<(&str, &RuntimeType)> {
        self.check.as_ref().map_or_else(Vec::new, |check| {
            check
                .names
                .iter()
                .filter_map(|(name, ty)| {
                    let ty = check.types.get(usize::try_from(*ty).ok()?)?;
                    Some((name.as_str(), ty))
                })
                .collect()
        })
    }

    /// How many helper signatures the certificate holds (check mode only).
    #[must_use]
    pub fn certified_helper_count(&self) -> usize {
        self.check.as_ref().map_or(0, |check| check.helpers.len())
    }

    /// The certified signature of helper `name` (check mode only).
    #[must_use]
    pub fn certified_helper(&self, name: &str) -> Option<(Vec<&RuntimeType>, &RuntimeType)> {
        let check = self.check.as_ref()?;
        let (_, params, result) = check.helpers.iter().find(|(helper, ..)| helper == name)?;
        let ty = |at: &u64| check.types.get(usize::try_from(*at).ok()?);
        Some((
            params.iter().map(ty).collect::<Option<Vec<_>>>()?,
            ty(result)?,
        ))
    }

    /// What the innermost open node may cite for its next obligation.
    #[must_use]
    pub fn cite(&self) -> Cite {
        let Some(check) = &self.check else {
            return Cite::Any;
        };
        let (Some(open), Some(&used), Some(body)) =
            (self.open.last(), check.used.last(), check.current())
        else {
            return Cite::Only(None);
        };
        Cite::Only(
            body.nodes
                .get(open.node)
                .and_then(|node| node.proofs.get(used))
                .copied(),
        )
    }

    /// The certified unsigned ceiling claimed for the node at `node`.
    #[must_use]
    pub fn claimed_ceiling(&self, node: Mark) -> Option<u64> {
        let check = self.check.as_ref()?;
        check.current()?.nodes.get(node.0)?.ceiling
    }

    /// The verified ceiling of the node at `node`, once checked.
    #[must_use]
    pub fn effective_ceiling(&self, node: Mark) -> Option<u64> {
        self.check
            .as_ref()?
            .effective
            .get(node.0)
            .copied()
            .flatten()
    }

    /// Records the verified ceiling of the node at `node` (check mode).
    pub fn set_effective(&mut self, node: Mark, bound: u64) {
        if let Some(check) = &mut self.check {
            if check.effective.len() <= node.0 {
                check.effective.resize(node.0 + 1, None);
            }
            check.effective[node.0] = Some(bound);
        }
    }

    /// The innermost open node.
    #[must_use]
    pub fn open_node(&self) -> Option<Mark> {
        self.open.last().map(|open| Mark(open.node))
    }

    /// The ceiling of the `+`, `min` or `max` at `node` from its verified
    /// operands, once checked.
    #[must_use]
    pub fn own_ceiling(&self, node: Mark) -> Option<u64> {
        self.check.as_ref()?.own.get(node.0).copied().flatten()
    }

    /// Records the ceiling of the `+`, `min` or `max` at `node` (check mode).
    pub fn set_own_ceiling(&mut self, node: Mark, bound: u64) {
        if let Some(check) = &mut self.check {
            if check.own.len() <= node.0 {
                check.own.resize(node.0 + 1, None);
            }
            check.own[node.0] = Some(bound);
        }
    }

    /// The next certified `let` ceiling, if it names the value node at
    /// `value`; consuming it (check mode).
    pub fn take_carried(&mut self, value: Mark) -> Option<u64> {
        let check = self.check.as_mut()?;
        let body = check.body.and_then(|body| check.bodies.get(body))?;
        let &(node, cap) = body.ceilings.get(check.ceilings)?;
        if node != value.0 {
            return None;
        }
        check.ceilings += 1;
        check.work += 1;
        Some(cap)
    }

    /// Spends `units` of check work, for a bounded rescan the layout does
    /// not cite.
    pub fn spend(&mut self, units: u64) {
        if let Some(check) = &mut self.check {
            check.work = check.work.saturating_add(units);
        }
    }

    /// Marks the check refused.
    pub fn refuse(&mut self) {
        if let Some(check) = &mut self.check {
            check.refused = true;
        }
    }

    /// Ends a check: every body, node, round and ceiling consumed, nothing
    /// disagreed. Returns the work spent.
    ///
    /// # Errors
    /// [`Error::InvalidArtifact`] when the certificate is not the one the
    /// judgment records.
    pub fn finish_check(mut self) -> Result<u64, Error> {
        self.end_body();
        let check = self.check.ok_or(Error::InvalidArtifact)?;
        let all = check.body.map_or(0, |body| body + 1);
        if check.refused || all != check.bodies.len() {
            return Err(Error::InvalidArtifact);
        }
        Ok(check.work)
    }

    /// Checks that the current body was consumed whole.
    fn end_body(&mut self) {
        let Some(check) = &mut self.check else {
            return;
        };
        if let Some(body) = check.current() {
            if check.next != body.nodes.len()
                || check.rounds != body.rounds.len()
                || check.ceilings != body.ceilings.len()
                || !self.open.is_empty()
            {
                check.refused = true;
            }
        }
    }

    /// Starts the records of the next body.
    pub fn begin_body(&mut self, label: String) {
        if self.check.is_some() {
            self.end_body();
            self.open.clear();
            if let Some(check) = &mut self.check {
                let body = check.body.map_or(0, |body| body + 1);
                check.body = Some(body);
                check.next = 0;
                check.used.clear();
                check.rounds = 0;
                check.ceilings = 0;
                check.effective.clear();
                check.own.clear();
                check.work += 1;
                if check
                    .bodies
                    .get(body)
                    .is_none_or(|body| body.label != label)
                {
                    check.refused = true;
                }
            }
            return;
        }
        self.bodies.push(Body {
            label,
            nodes: Vec::new(),
            rounds: Vec::new(),
            ceilings: Vec::new(),
        });
        self.open.clear();
    }

    fn body(&mut self) -> Option<&mut Body> {
        self.bodies.last_mut()
    }

    /// The number of node records in the current body.
    pub fn mark(&self) -> Mark {
        if let Some(check) = &self.check {
            return Mark(check.next);
        }
        Mark(self.bodies.last().map_or(0, |body| body.nodes.len()))
    }

    /// Discards the records of a refused attempt and its loop bounds.
    pub fn rollback(&mut self, mark: Mark) {
        if let Some(check) = &mut self.check {
            check.next = check.next.min(mark.0);
            if let Some(body) = check.body.and_then(|body| check.bodies.get(body)) {
                while check.rounds > 0 && body.rounds[check.rounds - 1].1 >= mark.0 {
                    check.rounds -= 1;
                }
                while check.ceilings > 0 && body.ceilings[check.ceilings - 1].0 >= mark.0 {
                    check.ceilings -= 1;
                }
            }
            check.effective.truncate(mark.0);
            check.own.truncate(mark.0);
            let mut kept = 0;
            for open in &self.open {
                if open.node < mark.0 {
                    kept += 1;
                }
            }
            check.used.truncate(kept);
        }
        if let Some(body) = self.body() {
            body.nodes.truncate(mark.0);
            body.rounds.retain(|&(_, node)| node < mark.0);
            body.ceilings.retain(|&(node, _)| node < mark.0);
        }
        self.open.retain(|open| open.node < mark.0);
        for open in &mut self.open {
            open.children.retain(|&node| node < mark.0);
        }
    }

    /// Opens a node record in pre-order and returns where it began.
    pub(crate) fn open(&mut self) -> Mark {
        let mark = self.mark();
        if let Some(check) = &mut self.check {
            check.next += 1;
            check.work += 1;
            check.used.push(0);
            if check
                .current()
                .is_none_or(|body| mark.0 >= body.nodes.len())
            {
                check.refused = true;
            }
        }
        if let Some(body) = self.body() {
            body.nodes.push(Node {
                ty: None,
                proofs: Vec::new(),
                ceiling: None,
            });
        }
        if let Some(parent) = self.open.last_mut() {
            parent.children.push(mark.0);
        }
        self.open.push(Open {
            node: mark.0,
            children: Vec::new(),
        });
        mark
    }

    /// Closes the innermost node with its type, `None` for a predicate.
    pub(crate) fn close(&mut self, ty: Option<&RuntimeType>) {
        if let Some(check) = &mut self.check {
            let used = check.used.pop();
            let Some(open) = self.open.pop() else {
                check.refused = true;
                return;
            };
            let expected = check.current().and_then(|body| body.nodes.get(open.node));
            let agrees = expected.is_some_and(|node| {
                Some(node.proofs.len()) == used
                    && match (node.ty, ty) {
                        (None, None) => true,
                        (Some(at), Some(ty)) => usize::try_from(at)
                            .ok()
                            .and_then(|at| check.types.get(at))
                            .is_some_and(|certified| certified == ty),
                        _ => false,
                    }
            });
            if !agrees {
                check.refused = true;
            }
            return;
        }
        let ty = ty.map(|ty| self.intern(ty));
        if let (Some(open), Some(body)) = (self.open.pop(), self.bodies.last_mut()) {
            if let Some(record) = body.nodes.get_mut(open.node) {
                record.ty = ty;
            }
        }
    }

    /// The nodes opened directly inside the innermost open node, in order.
    pub(crate) fn children(&self) -> Vec<Mark> {
        self.open
            .last()
            .map(|open| open.children.iter().map(|&node| Mark(node)).collect())
            .unwrap_or_default()
    }

    /// Records the proven unsigned ceiling of the node at `node`.
    pub(crate) fn ceiling(&mut self, node: Mark, bound: u64) {
        if self.check.is_some() {
            return;
        }
        if let Some(record) = self.body().and_then(|body| body.nodes.get_mut(node.0)) {
            record.ceiling = Some(bound);
        }
    }

    /// Records that the `let` whose value is the node at `value` carries
    /// `cap` to later nodes.
    pub fn carried(&mut self, value: Mark, cap: u64) {
        if self.check.is_some() {
            return;
        }
        if let Some(body) = self.body() {
            body.ceilings.push((value.0, cap));
        }
    }

    /// Records that `witness` discharged an obligation of the innermost node.
    pub(crate) fn prove(&mut self, witness: Witness) {
        if let Some(check) = &mut self.check {
            let (Some(open), Some(used)) = (self.open.last(), check.used.last_mut()) else {
                check.refused = true;
                return;
            };
            let cited = check
                .body
                .and_then(|body| check.bodies.get(body))
                .and_then(|body| body.nodes.get(open.node))
                .and_then(|node| node.proofs.get(*used));
            if cited != Some(&witness) {
                check.refused = true;
            }
            *used += 1;
            check.work += 1;
            return;
        }
        if let (Some(open), Some(body)) = (self.open.last(), self.bodies.last_mut()) {
            if let Some(record) = body.nodes.get_mut(open.node) {
                record.proofs.push(witness);
            }
        }
    }

    /// Records a fold's round bound, certified by the innermost node.
    pub(crate) fn fold_round(&mut self, bound: u64) {
        if self.check.is_some() {
            let node = self.open.last().map(|open| open.node);
            self.round(bound, node);
            return;
        }
        if let (Some(open), Some(body)) = (self.open.last(), self.bodies.last_mut()) {
            body.rounds.push((bound, open.node));
        }
    }

    /// Records a loop's round bound, certified by the node at `iterable`.
    pub fn loop_round(&mut self, bound: u64, iterable: Mark) {
        if self.check.is_some() {
            self.round(bound, Some(iterable.0));
            return;
        }
        if let Some(body) = self.body() {
            body.rounds.push((bound, iterable.0));
        }
    }

    /// Checks the next certified round bound (check mode).
    fn round(&mut self, bound: u64, node: Option<usize>) {
        if let Some(check) = &mut self.check {
            let certified = check
                .body
                .and_then(|body| check.bodies.get(body))
                .and_then(|body| body.rounds.get(check.rounds))
                .copied();
            if node.is_none() || certified != node.map(|node| (bound, node)) {
                check.refused = true;
            }
            check.rounds += 1;
            check.work += 1;
        }
    }

    /// The table index of `ty`, interning its children first.
    pub fn intern(&mut self, ty: &RuntimeType) -> u64 {
        let entry = match ty {
            RuntimeType::Bool => Value::Array(vec![text("bool")]),
            RuntimeType::Unsigned(max) => Value::Array(vec![text("unsigned"), int(*max)]),
            RuntimeType::Bytes { min, max } => {
                Value::Array(vec![text("bytes"), int(*min), int(*max)])
            }
            RuntimeType::List { item, max } => {
                let item = item
                    .as_deref()
                    .map_or(Value::Null, |item| int(self.intern(item)));
                Value::Array(vec![text("list"), item, int(*max)])
            }
            RuntimeType::Record(fields) => {
                let fields = fields
                    .iter()
                    .map(|(name, ty)| Value::Array(vec![text(name), int(self.intern(ty))]))
                    .collect();
                Value::Array(vec![text("record"), Value::Array(fields)])
            }
            RuntimeType::Nominal(name, inner) => {
                let inner = int(self.intern(inner));
                Value::Array(vec![text("nominal"), text(name), inner])
            }
            RuntimeType::Variant { identity, cases } => {
                let cases = cases
                    .iter()
                    .map(|(name, payload)| {
                        let payload = payload
                            .as_ref()
                            .map_or(Value::Null, |payload| int(self.intern(payload)));
                        Value::Array(vec![text(name), payload])
                    })
                    .collect();
                Value::Array(vec![text("variant"), text(identity), Value::Array(cases)])
            }
            RuntimeType::Option(item) => {
                let item = int(self.intern(item));
                Value::Array(vec![text("option"), item])
            }
        };
        // Canonical encoding of a well-formed entry cannot fail; an empty key
        // would only merge entries, never produce a wrong certificate shape.
        let key = encode(&entry).unwrap_or_default();
        if let Some(&index) = self.interned.get(&key) {
            return index;
        }
        let index = self.types.len() as u64;
        self.types.push(entry);
        self.interned.insert(key, index);
        index
    }

    /// The certificate value.
    pub fn finish(self, names: Vec<(String, u64)>, helpers: Vec<(String, Vec<u64>, u64)>) -> Value {
        let names = names
            .into_iter()
            .map(|(name, ty)| Value::Array(vec![text(&name), int(ty)]))
            .collect();
        let helpers = helpers
            .into_iter()
            .map(|(name, params, result)| {
                Value::Array(vec![
                    text(&name),
                    Value::Array(params.into_iter().map(int).collect()),
                    int(result),
                ])
            })
            .collect();
        let bodies = self
            .bodies
            .into_iter()
            .map(|body| {
                let nodes = body
                    .nodes
                    .into_iter()
                    .map(|node| {
                        let proofs = node
                            .proofs
                            .into_iter()
                            .map(|witness| {
                                let (source, index) = match witness {
                                    Witness::Fact(index) => (0, index),
                                    Witness::Branch(index) => (1, index),
                                    Witness::Ceiling(index) => (2, index),
                                    Witness::Path(index) => (3, index),
                                };
                                Value::Array(vec![int(source), int(index as u64)])
                            })
                            .collect();
                        Value::Array(vec![
                            node.ty.map_or(Value::Null, int),
                            Value::Array(proofs),
                            node.ceiling.map_or(Value::Null, int),
                        ])
                    })
                    .collect();
                let rounds = body
                    .rounds
                    .into_iter()
                    .map(|(bound, node)| Value::Array(vec![int(bound), int(node as u64)]))
                    .collect();
                let ceilings = body
                    .ceilings
                    .into_iter()
                    .map(|(node, cap)| Value::Array(vec![int(node as u64), int(cap)]))
                    .collect();
                Value::Array(vec![
                    text(&body.label),
                    Value::Array(nodes),
                    Value::Array(rounds),
                    Value::Array(ceilings),
                ])
            })
            .collect();
        Value::Map(vec![
            (text("schema"), text(SCHEMA)),
            (text("types"), Value::Array(self.types)),
            (text("names"), Value::Array(names)),
            (text("helpers"), Value::Array(helpers)),
            (text("bodies"), Value::Array(bodies)),
        ])
    }
}

/// One `types` entry, whose children name lower entries only.
fn decode_type(entry: &Value, lower: &[RuntimeType]) -> Result<RuntimeType, Error> {
    let child = |value: &Value| -> Result<RuntimeType, Error> {
        usize::try_from(number(value)?)
            .ok()
            .and_then(|at| lower.get(at))
            .cloned()
            .ok_or(Error::InvalidArtifact)
    };
    let parts = array(entry)?;
    let (kind, rest) = parts.split_first().ok_or(Error::InvalidArtifact)?;
    Ok(match (text_of(kind)?, rest) {
        ("bool", []) => RuntimeType::Bool,
        ("unsigned", [max]) => RuntimeType::Unsigned(number(max)?),
        ("bytes", [min, max]) => RuntimeType::Bytes {
            min: number(min)?,
            max: number(max)?,
        },
        ("list", [item, max]) => RuntimeType::List {
            item: match item {
                Value::Null => None,
                item => Some(std::sync::Arc::new(child(item)?)),
            },
            max: number(max)?,
        },
        ("record", [fields]) => RuntimeType::Record(
            array(fields)?
                .iter()
                .map(|entry| {
                    let [name, ty] = array(entry)? else {
                        return Err(Error::InvalidArtifact);
                    };
                    Ok((text_of(name)?.to_owned(), child(ty)?))
                })
                .collect::<Result<_, _>>()?,
        ),
        ("nominal", [name, inner]) => {
            RuntimeType::Nominal(text_of(name)?.to_owned(), std::sync::Arc::new(child(inner)?))
        }
        ("variant", [identity, cases]) => RuntimeType::Variant {
            identity: text_of(identity)?.to_owned(),
            cases: array(cases)?
                .iter()
                .map(|entry| {
                    let [name, payload] = array(entry)? else {
                        return Err(Error::InvalidArtifact);
                    };
                    let payload = match payload {
                        Value::Null => None,
                        payload => Some(child(payload)?),
                    };
                    Ok((text_of(name)?.to_owned(), payload))
                })
                .collect::<Result<_, _>>()?,
        },
        ("option", [item]) => RuntimeType::Option(std::sync::Arc::new(child(item)?)),
        _ => return Err(Error::InvalidArtifact),
    })
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn int(value: u64) -> Value {
    Value::Integer(i128::from(value))
}
