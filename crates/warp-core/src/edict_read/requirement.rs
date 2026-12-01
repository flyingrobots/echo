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
    let local = |name: &str| Expr::Local(name.to_owned());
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

#[cfg(test)]
#[path = "requirement_tests.rs"]
mod tests;
