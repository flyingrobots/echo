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
//! - `bodies`: `[label, nodes, rounds, ceilings]` for each helper (`helper:<name>`)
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
//!     a fact has no entry. `ceiling` is `[cap, witness]` when the node is
//!     an unsigned operand of `+`, `min` or `max`: its proven upper bound,
//!     and `null` when the operand's shape gives it (a carried cap, a
//!     literal, a count, or a nested `+`, `min` or `max` from its own
//!     operands' ceilings), else `[source, index]` (source 0 or 1) naming
//!     the one fact or branch predicate that bounds it. It is `null` for
//!     every other node. Each operand bound is so checked without a search.
//!   - `rounds`: one `[bound, node]` per loop or fold (C022 rule 2): its
//!     certified round bound and the node that certifies it, the loop's
//!     iterable (whose list maximum the bound covers) or the fold itself.
//!   - `ceilings`: one `[node, cap, witness]` per `let` whose unsigned value
//!     carries a ceiling below its width to later nodes: the value's node,
//!     the cap, and `null` or the `[0, index]` of the one fact that bounds it.
//! - `calls`: one entry per call to a helper with preconditions, in the
//!   call-site walk's order (helper bodies, then each intent's basis, input
//!   constraints and body). An entry holds one leaf per precondition
//!   obligation in proof order: `null` when it holds without a fact (`true`,
//!   equal operands, ordered literals), else `[fact, path]`, the index of the
//!   dominating fact at the call and the conjunct indices, outermost first,
//!   that lead through nested `all`s to the comparison that proves it.
use crate::model::RuntimeType;
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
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
    ceiling: Option<(u64, Option<Witness>)>,
}

struct Body {
    label: String,
    nodes: Vec<Node>,
    rounds: Vec<(u64, usize)>,
    ceilings: Vec<(usize, u64, Option<Witness>)>,
}

/// An open node and the nodes opened directly inside it, in order.
struct Open {
    node: usize,
    children: Vec<usize>,
}

/// Collects the certificate while the judgment runs.
#[derive(Default)]
pub struct Recorder {
    types: Vec<Value>,
    interned: BTreeMap<Vec<u8>, u64>,
    bodies: Vec<Body>,
    open: Vec<Open>,
    calls: Vec<Vec<Leaf>>,
}

/// How one leaf obligation of a helper call-site precondition is
/// discharged: `None` when it holds without a fact, else the index of the
/// dominating fact and the conjunct path inside it (one index per nested
/// `all`, outermost first).
pub type Leaf = Option<(usize, Vec<usize>)>;

/// A point to which a refused judgment attempt rolls its records back.
#[derive(Clone, Copy)]
pub struct Mark(usize);

impl Recorder {
    /// Starts the records of the next body.
    pub fn begin_body(&mut self, label: String) {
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
        Mark(self.bodies.last().map_or(0, |body| body.nodes.len()))
    }

    /// Discards the records of a refused attempt and its loop bounds.
    pub fn rollback(&mut self, mark: Mark) {
        if let Some(body) = self.body() {
            body.nodes.truncate(mark.0);
            body.rounds.retain(|&(_, node)| node < mark.0);
            body.ceilings.retain(|&(node, ..)| node < mark.0);
        }
        self.open.retain(|open| open.node < mark.0);
        for open in &mut self.open {
            open.children.retain(|&node| node < mark.0);
        }
    }

    /// Opens a node record in pre-order and returns where it began.
    pub(crate) fn open(&mut self) -> Mark {
        let mark = self.mark();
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

    /// Records the proven unsigned ceiling of the node at `node`, and the
    /// one fact or branch predicate that bounds it, `None` when its shape
    /// alone does.
    pub(crate) fn ceiling(&mut self, node: Mark, bound: u64, witness: Option<Witness>) {
        if let Some(record) = self.body().and_then(|body| body.nodes.get_mut(node.0)) {
            record.ceiling = Some((bound, witness));
        }
    }

    /// Records that the `let` whose value is the node at `value` carries
    /// `cap` to later nodes, and the one fact that bounds it, `None` when
    /// its shape alone does.
    pub fn carried(&mut self, value: Mark, cap: u64, witness: Option<Witness>) {
        if let Some(body) = self.body() {
            body.ceilings.push((value.0, cap, witness));
        }
    }

    /// Records the leaf witnesses of every helper call-site re-proof, one
    /// entry per call in the call-site walk's order.
    pub fn calls(&mut self, calls: Vec<Vec<Leaf>>) {
        self.calls = calls;
    }

    /// Records that `witness` discharged an obligation of the innermost node.
    pub(crate) fn prove(&mut self, witness: Witness) {
        if let (Some(open), Some(body)) = (self.open.last(), self.bodies.last_mut()) {
            if let Some(record) = body.nodes.get_mut(open.node) {
                record.proofs.push(witness);
            }
        }
    }

    /// Records a fold's round bound, certified by the innermost node.
    pub(crate) fn fold_round(&mut self, bound: u64) {
        if let (Some(open), Some(body)) = (self.open.last(), self.bodies.last_mut()) {
            body.rounds.push((bound, open.node));
        }
    }

    /// Records a loop's round bound, certified by the node at `iterable`.
    pub fn loop_round(&mut self, bound: u64, iterable: Mark) {
        if let Some(body) = self.body() {
            body.rounds.push((bound, iterable.0));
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
                            .map(witness_value)
                            .collect();
                        Value::Array(vec![
                            node.ty.map_or(Value::Null, int),
                            Value::Array(proofs),
                            node.ceiling.map_or(Value::Null, |(cap, witness)| {
                                Value::Array(vec![int(cap), witness.map_or(Value::Null, witness_value)])
                            }),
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
                    .map(|(node, cap, witness)| {
                        Value::Array(vec![
                            int(node as u64),
                            int(cap),
                            witness.map_or(Value::Null, witness_value),
                        ])
                    })
                    .collect();
                Value::Array(vec![
                    text(&body.label),
                    Value::Array(nodes),
                    Value::Array(rounds),
                    Value::Array(ceilings),
                ])
            })
            .collect();
        let calls = self
            .calls
            .into_iter()
            .map(|leaves| Value::Array(leaves.into_iter().map(leaf_value).collect()))
            .collect();
        Value::Map(vec![
            (text("schema"), text(SCHEMA)),
            (text("types"), Value::Array(self.types)),
            (text("names"), Value::Array(names)),
            (text("helpers"), Value::Array(helpers)),
            (text("bodies"), Value::Array(bodies)),
            (text("calls"), Value::Array(calls)),
        ])
    }
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn int(value: u64) -> Value {
    Value::Integer(i128::from(value))
}

/// A witness as `[source, index]`.
fn witness_value(witness: Witness) -> Value {
    let (source, index) = match witness {
        Witness::Fact(index) => (0, index),
        Witness::Branch(index) => (1, index),
        Witness::Ceiling(index) => (2, index),
        Witness::Path(index) => (3, index),
    };
    Value::Array(vec![int(source), int(index as u64)])
}

/// A call-site leaf as `null` or `[fact, [path...]]`.
fn leaf_value(leaf: Leaf) -> Value {
    leaf.map_or(Value::Null, |(fact, path)| {
        Value::Array(vec![
            int(fact as u64),
            Value::Array(path.into_iter().map(|at| int(at as u64)).collect()),
        ])
    })
}
