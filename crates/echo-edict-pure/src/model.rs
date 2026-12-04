// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use std::collections::BTreeMap;
use std::sync::Arc;

use echo_edict_canonical::CanonicalValueV1 as Value;

use super::EvaluationLimits;

pub const MAX_DEPTH: usize = 64;
pub const MAX_PROGRAM_NODES: usize = 65_536;
/// The typing judgment's node budget when a package's typing certificate is
/// recorded (by the lowerer) or checked (by Echo at installation): one unit
/// per node judged, per type-text byte parsed and per type node copied. A
/// host safety limit, not a tariff: no charge derives from it, and
/// exhausting it refuses the package. Twice the largest measured need (the
/// whole revised ReplaceRange, helpers and effect body, needs 645,516),
/// rounded up to a power of two. Recording and checking share it, so a
/// certificate the lowerer records is never refused for budget alone.
pub const CERTIFIED_WORK: usize = 2_097_152;
pub const MAX_ARTIFACT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Expr {
    /// A literal and, for an integer literal, its type's byte width (1, 2, 4
    /// or 8), which sizes it under `ambyte-tariff/3` (echo#1263).
    Constant(Value, Option<u64>),
    Variant {
        identity: String,
        case: String,
        payload: Option<Box<Expr>>,
    },
    Match(Box<Expr>, Vec<MatchArm>),
    /// A local reference and its static type when the Target IR's `ref`
    /// carries one this parser knows; it sizes the value under
    /// `ambyte-tariff/3` (echo#1263).
    Local(String, StaticType),
    Field(Box<Expr>, String),
    List(Vec<Expr>),
    ListLength {
        ty: RuntimeType,
        value: Box<Expr>,
    },
    ListAt {
        ty: RuntimeType,
        value: Box<Expr>,
        index: Box<Expr>,
    },
    ListAppend {
        ty: RuntimeType,
        value: Box<Expr>,
        item: Box<Expr>,
    },
    ListConcat {
        left_type: Box<RuntimeType>,
        right_type: Box<RuntimeType>,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Record(Vec<(String, Expr)>),
    /// A record whose fields evaluate in this authored order, so the first
    /// field to fail decides the failure. Its value is the canonical record.
    OrderedRecord(Vec<(String, Expr)>),
    If(Box<Predicate>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Fold {
        initial: Box<Expr>,
        step: String,
        bound: u64,
        state: RuntimeType,
    },
    ByteUtf8 {
        min: u64,
        max: u64,
        value: Box<Expr>,
    },
    ByteAt {
        min: u64,
        max: u64,
        value: Box<Expr>,
        index: Box<Expr>,
    },
    ByteLength {
        min: u64,
        max: u64,
        value: Box<Expr>,
    },
    ByteCount {
        min: u64,
        max: u64,
        value: Box<Expr>,
        needle: u8,
    },
    ByteSlice {
        min: u64,
        max: u64,
        value: Box<Expr>,
        start: Box<Expr>,
        end: Box<Expr>,
    },
    ByteConcat {
        left_min: u64,
        left_max: u64,
        right_min: u64,
        right_max: u64,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    UnsignedSubtract {
        max: u64,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    UnsignedAdd {
        max: u64,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// A checked integer call or `min`/`max` at the width whose maximum is `max`.
    Integer {
        operation: IntegerOperation,
        max: u64,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// Ends the enclosing source helper with this declared failure.
    Fail(String),
    /// A `core.option.*` call; `item` is its one type argument.
    Option {
        operation: OptionOperation,
        item: RuntimeType,
        args: Vec<Expr>,
    },
    /// One of Echo's pure identity intrinsics over its operands, in call order.
    Identity(IdentityIntrinsic, Vec<Expr>),
}

/// A local's static type, when the Target IR's `ref` carries one. It sizes
/// the local's value under `ambyte-tariff/3` and is an annotation, not part
/// of the expression's structure: it never affects equality, so a structural
/// matcher that compares with an untyped local still recognises a typed one.
#[derive(Debug, Default)]
pub struct StaticType(pub Option<RuntimeType>);

impl StaticType {
    /// A known static type.
    pub const fn of(ty: RuntimeType) -> Self {
        Self(Some(ty))
    }
}

impl PartialEq for StaticType {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for StaticType {}

impl Expr {
    /// A local reference with no static type.
    pub const fn local(id: String) -> Self {
        Self::Local(id, StaticType(None))
    }

    /// A literal with no recorded integer width.
    pub const fn constant(value: Value) -> Self {
        Self::Constant(value, None)
    }
}

/// The closed set of checked integer calls and `min`/`max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegerOperation {
    CheckedAdd,
    CheckedSub,
    CheckedMul,
    CheckedDiv,
    CheckedRem,
    Min,
    Max,
}

/// The closed `core.option/v1` operation set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionOperation {
    Some,
    None,
    IsSome,
    Default,
    Unwrap,
}

/// The `ContentAddressV1` identity a pure call computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityIntrinsic {
    /// `echo.dpo@2.contentAddress`: a content node id.
    ContentAddress,
    /// `echo.dpo@2.contentEdgeId`: the id of an edge from a content node.
    ContentEdgeId,
    /// `echo.dpo@2.slotEdgeId`: the id of an edge from a mutable node.
    SlotEdgeId,
    /// `echo.dpo@2.attachmentValueDigest`: the attachment value digest of an
    /// atom, which a `ReplaceAtom` names as its expected current value.
    AttachmentValueDigest,
}

#[derive(Debug, PartialEq, Eq)]
pub struct MatchArm {
    pub case: String,
    pub binder: Option<String>,
    pub body: Expr,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Predicate {
    Compare {
        op: Comparison,
        left: Expr,
        right: Expr,
    },
    All(Vec<Predicate>),
    Any(Vec<Predicate>),
    Not(Box<Predicate>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    LessOrEqual,
    Less,
    Greater,
    GreaterOrEqual,
    NotEqual,
}

/// A runtime type. Its parts are shared (`Arc`), so a type that names the
/// same part many times, such as a chain of records each holding two copies
/// of the one before, takes memory linear in its distinct parts, and
/// cloning it is constant time (#1241). Equality compares shared parts by
/// pointer first and by structure only when the pointers differ.
#[derive(Clone, Debug, Eq)]
pub enum RuntimeType {
    Bool,
    Unsigned(u64),
    Bytes {
        min: u64,
        max: u64,
    },
    List {
        item: Option<Arc<RuntimeType>>,
        max: u64,
    },
    Record(Arc<[(String, RuntimeType)]>),
    Nominal(String, Arc<RuntimeType>),
    Variant {
        identity: String,
        cases: Arc<BTreeMap<String, Option<RuntimeType>>>,
    },
    /// `Option<T>`: a runtime `null` when absent, a one-item array when present.
    Option(Arc<RuntimeType>),
}

/// Whether two shared parts are equal: the same allocation, or equal parts.
fn same<T: PartialEq + ?Sized>(left: &Arc<T>, right: &Arc<T>) -> bool {
    Arc::ptr_eq(left, right) || **left == **right
}

impl PartialEq for RuntimeType {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bool, Self::Bool) => true,
            (Self::Unsigned(left), Self::Unsigned(right)) => left == right,
            (
                Self::Bytes { min, max },
                Self::Bytes {
                    min: other_min,
                    max: other_max,
                },
            ) => min == other_min && max == other_max,
            (
                Self::List { item, max },
                Self::List {
                    item: other_item,
                    max: other_max,
                },
            ) => {
                max == other_max
                    && match (item, other_item) {
                        (None, None) => true,
                        (Some(left), Some(right)) => same(left, right),
                        _ => false,
                    }
            }
            (Self::Record(left), Self::Record(right)) => same(left, right),
            (Self::Nominal(name, left), Self::Nominal(other, right)) => {
                name == other && same(left, right)
            }
            (
                Self::Variant { identity, cases },
                Self::Variant {
                    identity: other,
                    cases: other_cases,
                },
            ) => identity == other && same(cases, other_cases),
            (Self::Option(left), Self::Option(right)) => same(left, right),
            _ => false,
        }
    }
}

impl RuntimeType {
    /// Nominal identity is static; the wire value uses its representation.
    pub fn representation(&self) -> &Self {
        let mut ty = self;
        while let Self::Nominal(_, inner) = ty {
            ty = inner;
        }
        ty
    }

    /// Whether an `Option` occurs anywhere in this type.
    pub fn holds_option(&self) -> bool {
        match self {
            Self::Option(_) => true,
            Self::List { item, .. } => item.as_deref().is_some_and(Self::holds_option),
            Self::Record(fields) => fields.iter().any(|(_, ty)| ty.holds_option()),
            Self::Nominal(_, inner) => inner.holds_option(),
            Self::Variant { cases, .. } => cases.values().flatten().any(Self::holds_option),
            Self::Bool | Self::Unsigned(_) | Self::Bytes { .. } => false,
        }
    }
}

pub struct Binding {
    pub id: String,
    pub ty: RuntimeType,
    pub value: Expr,
}

pub struct Parameter {
    pub id: String,
    pub ty: RuntimeType,
}

pub struct Helper {
    pub source_owned: bool,
    pub fold_capability: bool,
    pub params: Vec<Parameter>,
    pub bindings: Vec<Binding>,
    pub result: Expr,
    pub ty: RuntimeType,
}

pub struct Program {
    pub input_id: String,
    pub input_type: RuntimeType,
    pub output_type: RuntimeType,
    pub constraints: Vec<(String, Predicate)>,
    pub bindings: Vec<Binding>,
    pub helpers: BTreeMap<String, Helper>,
    pub result: Expr,
    pub limits: EvaluationLimits,
    /// The Core work schedule the program is metered under.
    pub schedule: super::functions::CostSchedule,
}
