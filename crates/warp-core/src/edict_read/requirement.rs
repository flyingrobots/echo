// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The program shape the derivation of `R` covers (design
//! `docs/architecture/one-admission-path.md`, "The requirement `R`").
//!
//! Every row of that derivation depends on this shape: the input record's
//! exact field names (their lengths are allocated on each copy), the three
//! 32-byte address identifiers, the basis projection, the one read, the
//! guard's two operand forms and the result. Only the read's byte maximum
//! `M` and `expected`'s byte maximum `E` vary, and the formula is
//! parameterized by exactly those.

use super::model::{Instruction, Program, ReadKind};
use crate::edict_pure::model::{Comparison, Expr, Predicate, RuntimeType};

/// The parameters of a program of the retained shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetainedReadShape {
    /// `M`: the read binding's byte maximum, which is also the output's.
    pub read_max_bytes: u64,
    /// `E`: the byte maximum of the input field `expected`.
    pub expected_max_bytes: u64,
}

/// `Some` exactly when `program` has the retained shape. It compares, with
/// nominal types replaced by their representation:
///
/// - the input: local `arg.0`, a record of exactly `address` and `expected`;
///   `address` a record of exactly `nodeId`, `typeId` and `warpId`, each
///   bytes of exactly 32; `expected` bytes from 0 to `E`;
/// - no input constraint, no helper and no graph-read declaration;
/// - the basis `arg.0.address.nodeId`;
/// - exactly two instructions: a node-atom read of `arg.0.address` whose
///   binding is bytes from 0 to `M` with `max_bytes = M`, then a guard
///   `binding == arg.0.expected`;
/// - the result `binding`, and the output type bytes from 0 to `M`.
pub(super) fn retained_shape(program: &Program) -> Option<RetainedReadShape> {
    let local = |name: &str| Expr::local(name.to_owned());
    let field = |base: Expr, name: &str| Expr::Field(Box::new(base), name.to_owned());
    let bytes = |ty: &RuntimeType| match ty.representation() {
        RuntimeType::Bytes { min: 0, max } => Some(*max),
        _ => None,
    };
    let record = |ty: &RuntimeType, names: &[&str]| match ty.representation() {
        RuntimeType::Record(fields) if fields.len() == names.len() => {
            let mut sorted: Vec<&(String, RuntimeType)> = fields.iter().collect();
            sorted.sort_by(|left, right| left.0.cmp(&right.0));
            let mut wanted = names.to_vec();
            wanted.sort_unstable();
            sorted
                .iter()
                .zip(wanted)
                .all(|(field, name)| field.0 == name)
                .then(|| {
                    sorted
                        .into_iter()
                        .map(|field| field.1.clone())
                        .collect::<Vec<_>>()
                })
        }
        _ => None,
    };
    if program.input_id != "arg.0"
        || !program.constraints.is_empty()
        || !program.helpers.is_empty()
        || program.graph.is_some()
        || program.basis != field(field(local("arg.0"), "address"), "nodeId")
    {
        return None;
    }
    // Sorted by name: `address`, `expected`.
    let input = record(&program.input_type, &["address", "expected"])?;
    let identifiers = record(&input[0], &["nodeId", "typeId", "warpId"])?;
    if identifiers
        .iter()
        .any(|ty| *ty.representation() != RuntimeType::Bytes { min: 32, max: 32 })
    {
        return None;
    }
    let expected_max_bytes = bytes(&input[1])?;
    let [Instruction::Read(read), Instruction::Require { predicate, .. }] =
        program.instructions.as_slice()
    else {
        return None;
    };
    let read_max_bytes = bytes(&read.ty)?;
    let guard = Predicate::Compare {
        op: Comparison::Equal,
        left: local(&read.binding),
        right: field(local("arg.0"), "expected"),
    };
    (matches!(read.kind, ReadKind::NodeAtom { max_bytes } if max_bytes == read_max_bytes)
        && read.input == field(local("arg.0"), "address")
        && *predicate == guard
        && program.result == local(&read.binding)
        && bytes(&program.output_type) == Some(read_max_bytes))
    .then_some(RetainedReadShape {
        read_max_bytes,
        expected_max_bytes,
    })
}

/// `R` of a straight-line program of `N >= 1` reads, one component per
/// execution ceiling (Table 31g, generalized by the meter's own rule below).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadRequirement {
    /// Evaluation steps.
    pub steps: u64,
    /// Charged value storage, in bytes.
    pub allocated_bytes: u64,
    /// The canonical output's length, in bytes.
    pub output_bytes: u64,
    /// Read attempts.
    pub reads: u64,
    /// Delivered atom bytes.
    pub read_bytes: u64,
}

/// The parameters of a straight-line program of `N` node-atom reads, each
/// compared with one input field and guarded, in the order read, guard,
/// read, guard: the shape of `fixtures/lowering/bounded-two-reads/`
/// (flyingrobots/amblicit#411) and, for `N = 1`, the retained shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StraightLineReadShape {
    /// `(M_k, E_k)` of each read, in execution order: the read binding's byte
    /// maximum and the byte maximum of the input field it is compared with.
    reads: Vec<(u64, u64)>,
    /// The index of the read the program returns.
    result: usize,
    /// The total length of the input record's top-level field names.
    key_bytes: u64,
}

/// `Some` exactly when `program` is a straight-line sequence of `N >= 1`
/// reads over an input record of exactly `N` addresses (records of the three
/// 32-byte identifiers `nodeId`, `typeId`, `warpId`) and `N` bounded-bytes
/// fields, each used once: the address by a read, the bytes field by the
/// guard of that read. No input constraint, helper or graph read; the basis
/// is the first read's address `nodeId`; the result is one read's binding and
/// the output type that read's.
pub(super) fn straight_line_shape(program: &Program) -> Option<StraightLineReadShape> {
    let local = |name: &str| Expr::local(name.to_owned());
    let field = |base: Expr, name: &str| Expr::Field(Box::new(base), name.to_owned());
    let bytes = |ty: &RuntimeType| match ty.representation() {
        RuntimeType::Bytes { min: 0, max } => Some(*max),
        _ => None,
    };
    if program.input_id != "arg.0"
        || !program.constraints.is_empty()
        || !program.helpers.is_empty()
        || program.graph.is_some()
    {
        return None;
    }
    let RuntimeType::Record(fields) = program.input_type.representation() else {
        return None;
    };
    let count = program.instructions.len() / 2;
    if count == 0 || program.instructions.len() != count * 2 || fields.len() != count * 2 {
        return None;
    }
    let is_address = |ty: &RuntimeType| match ty.representation() {
        RuntimeType::Record(parts) if parts.len() == 3 => {
            let mut names: Vec<&str> = parts.iter().map(|part| part.0.as_str()).collect();
            names.sort_unstable();
            names == ["nodeId", "typeId", "warpId"]
                && parts
                    .iter()
                    .all(|part| *part.1.representation() == RuntimeType::Bytes { min: 32, max: 32 })
        }
        _ => false,
    };
    let find = |name: &str| fields.iter().find(|field| field.0 == name).map(|f| &f.1);
    let mut used: Vec<&str> = Vec::new();
    let mut reads = Vec::new();
    let mut bindings = Vec::new();
    let mut first_address = None;
    for pair in program.instructions.as_chunks::<2>().0 {
        let [Instruction::Read(read), Instruction::Require { predicate, .. }] = pair else {
            return None;
        };
        let Expr::Field(base, address) = &read.input else {
            return None;
        };
        let Predicate::Compare {
            op: Comparison::Equal,
            left,
            right,
        } = predicate
        else {
            return None;
        };
        let Expr::Field(right_base, expected) = right else {
            return None;
        };
        let read_max = bytes(&read.ty)?;
        let expected_max = bytes(find(expected)?)?;
        if **base != local("arg.0")
            || **right_base != local("arg.0")
            || *left != local(&read.binding)
            || !matches!(read.kind, ReadKind::NodeAtom { max_bytes } if max_bytes == read_max)
            || !is_address(find(address)?)
            || used.contains(&address.as_str())
            || used.contains(&expected.as_str())
            || address == expected
        {
            return None;
        }
        used.extend([address.as_str(), expected.as_str()]);
        first_address.get_or_insert(address.as_str());
        reads.push((read_max, expected_max));
        bindings.push(read.binding.as_str());
    }
    if program.basis != field(field(local("arg.0"), first_address?), "nodeId") {
        return None;
    }
    let result = bindings
        .iter()
        .position(|binding| program.result == local(binding))?;
    if bytes(&program.output_type) != Some(reads[result].0) {
        return None;
    }
    let key_bytes = fields
        .iter()
        .map(|field| field.0.len() as u64)
        .try_fold(0_u64, u64::checked_add)?;
    Some(StraightLineReadShape {
        reads,
        result,
        key_bytes,
    })
}

impl StraightLineReadShape {
    /// `(M_k, E_k)` of each read, in execution order.
    #[must_use]
    pub fn reads(&self) -> &[(u64, u64)] {
        &self.reads
    }

    /// The index of the read the program returns.
    #[must_use]
    pub fn result(&self) -> usize {
        self.result
    }

    /// `R`, from the meter's own charging rule rather than from a fitted
    /// number: `None` when a component overflows.
    ///
    /// The rule (`edict_pure/evaluate.rs`): `validate` takes one step per
    /// value node (`Meter::step`); `Meter::charge` takes one step and one
    /// cell of `VALUE_CELL_BYTES` (64) per node of a copied value, keys
    /// included, plus the byte length of each bytes or text node; a
    /// `Field(Local arg.0, f)` expression takes two steps and copies the
    /// whole input once. For the input record of `N` addresses (a record of
    /// three keys of 6 bytes and three 32-byte values) and `N` bounded-bytes
    /// fields:
    ///
    /// - validation `V = 1 + 5N` steps;
    /// - a whole-input copy `C = 1 + 10N` steps and `64 C + K + 114 N + E`
    ///   bytes, with `K` the top-level field names' length and `E` the
    ///   expected values' total length;
    /// - copies: the input charge, the basis, and per read its input and the
    ///   guard's right operand, `2 + 2N` in all;
    /// - per read: `C + 4` steps (instruction, input expression, validation)
    ///   and `64 + n` bytes of delivery; per guard `C + 6` steps (instruction,
    ///   predicate, the local copy of 2, the field expression) and `64 + n`
    ///   bytes for the local copy;
    /// - the result's local copy and its output charge: 3 steps in all
    ///   (2 and 1, with the output validation 1 more) and `2 (64 + n)` bytes.
    ///
    /// For `N = 1` this is Table 31g: 67 steps and `3,588 + 4M + 4E` bytes.
    pub fn requirement(&self) -> Option<ReadRequirement> {
        let n = u64::try_from(self.reads.len()).ok()?;
        let validate = 1 + 5 * n;
        let copy_steps = 1 + 10 * n;
        let expected: u64 = self
            .reads
            .iter()
            .try_fold(0_u64, |sum, (_, e)| sum.checked_add(*e))?;
        let copy_bytes = 64_u64
            .checked_mul(copy_steps)?
            .checked_add(self.key_bytes)?
            .checked_add(n.checked_mul(114)?)?
            .checked_add(expected)?;
        // basis: three expression steps and one copy.
        let steps = validate
            .checked_add(copy_steps)?
            .checked_add(3 + copy_steps)?
            .checked_add(n.checked_mul(2 * copy_steps + 10)?)?
            .checked_add(4)?;
        let copies = 2 + 2 * n;
        let (result_max, read_bytes) = (
            self.reads.get(self.result)?.0,
            self.reads
                .iter()
                .try_fold(0_u64, |sum, (m, _)| sum.checked_add(*m))?,
        );
        let delivery = self.reads.iter().try_fold(0_u64, |sum, (m, _)| {
            sum.checked_add(m.checked_add(64)?.checked_mul(2)?)
        })?;
        let allocated = copies
            .checked_mul(copy_bytes)?
            .checked_add(delivery)?
            .checked_add(result_max.checked_add(64)?.checked_mul(2)?)?;
        Some(ReadRequirement {
            steps,
            allocated_bytes: allocated,
            output_bytes: crate::edict_read::bytes_head_len(result_max).checked_add(result_max)?,
            reads: n,
            read_bytes,
        })
    }
}

#[cfg(test)]
#[path = "requirement_tests.rs"]
mod tests;
