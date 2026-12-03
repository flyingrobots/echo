// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use std::collections::BTreeMap;

use echo_edict_canonical::CanonicalValueV1 as Value;

use super::EvaluationLimits;

pub(crate) const MAX_DEPTH: usize = 64;
pub(crate) const MAX_PROGRAM_NODES: usize = 65_536;
pub(crate) const MAX_ARTIFACT_BYTES: usize = 16 * 1024 * 1024;

/// The program node budget for typing a compiled effect program whose Core
/// artifact is `core_artifact_bytes` long (echo#1237).
///
/// Typing materializes a program node for every expression, predicate and
/// type it reads, and expands a named type again at every reference. One
/// node per byte of the Core artifact keeps that work linear in the package
/// the runtime already decoded, while a type expansion that outgrows its
/// source is still refused. The budget is never below
/// [`MAX_PROGRAM_NODES`], so a program typed today is typed the same, and
/// never above [`MAX_ARTIFACT_BYTES`].
pub(crate) fn effect_program_node_budget(core_artifact_bytes: usize) -> usize {
    core_artifact_bytes.clamp(MAX_PROGRAM_NODES, MAX_ARTIFACT_BYTES)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Expr {
    Constant(Value),
    Variant {
        identity: String,
        case: String,
        payload: Option<Box<Expr>>,
    },
    Match(Box<Expr>, Vec<MatchArm>),
    Local(String),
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

/// The closed set of checked integer calls and `min`/`max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IntegerOperation {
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
pub(crate) enum OptionOperation {
    Some,
    None,
    IsSome,
    Default,
    Unwrap,
}

/// The `ContentAddressV1` identity a pure call computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdentityIntrinsic {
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
pub(crate) struct MatchArm {
    pub case: String,
    pub binder: Option<String>,
    pub body: Expr,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Predicate {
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
pub(crate) enum Comparison {
    Equal,
    LessOrEqual,
    Less,
    Greater,
    GreaterOrEqual,
    NotEqual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuntimeType {
    Bool,
    Unsigned(u64),
    Bytes {
        min: u64,
        max: u64,
    },
    List {
        item: Option<Box<RuntimeType>>,
        max: u64,
    },
    Record(Vec<(String, RuntimeType)>),
    Nominal(String, Box<RuntimeType>),
    Variant {
        identity: String,
        cases: BTreeMap<String, Option<RuntimeType>>,
    },
    /// `Option<T>`: a runtime `null` when absent, a one-item array when present.
    Option(Box<RuntimeType>),
}

impl RuntimeType {
    /// Nominal identity is static; the wire value uses its representation.
    pub(crate) fn representation(&self) -> &Self {
        let mut ty = self;
        while let Self::Nominal(_, inner) = ty {
            ty = inner;
        }
        ty
    }

    /// Whether an `Option` occurs anywhere in this type.
    pub(crate) fn holds_option(&self) -> bool {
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

pub(crate) struct Binding {
    pub id: String,
    pub ty: RuntimeType,
    pub value: Expr,
}

pub(crate) struct Parameter {
    pub id: String,
    pub ty: RuntimeType,
}

pub(crate) struct Helper {
    pub source_owned: bool,
    pub fold_capability: bool,
    pub params: Vec<Parameter>,
    pub bindings: Vec<Binding>,
    pub result: Expr,
    pub ty: RuntimeType,
}

pub(crate) struct Program {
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
