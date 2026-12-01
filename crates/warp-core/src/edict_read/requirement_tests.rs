// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The retained shape: true for the retained package and for a different
//! `M`; false for variants whose costs the derivation does not cover. Each
//! variant is the decoded retained program changed in one place.
#![allow(clippy::unwrap_used, clippy::panic, reason = "test code fails loudly")]

use super::super::meter_tests::{frontier, input, program};
use super::super::model::{Instruction, ReadKind};
use super::super::{evaluate, ReadBasis, ReadView};
use super::{retained_shape, RetainedReadShape};
use crate::edict_pure::model::{Expr, Predicate, RuntimeType};
use echo_edict_canonical::CanonicalValueV1 as Value;

/// `M = E = 1,048,576`, the retained package's `jedit.text@1.FactBytes`.
const M: u64 = 1_048_576;

fn input_fields(program: &mut super::Program) -> &mut Vec<(String, RuntimeType)> {
    let mut ty = &mut program.input_type;
    while let RuntimeType::Nominal(_, inner) = ty {
        ty = inner;
    }
    let RuntimeType::Record(fields) = ty else {
        panic!("the retained input is a record")
    };
    fields
}

#[test]
fn retained_package_has_the_shape() {
    assert_eq!(
        retained_shape(&program()),
        Some(RetainedReadShape {
            read_max_bytes: M,
            expected_max_bytes: M,
        })
    );
}

/// A different `M` keeps the shape, with the formula's `M`.
#[test]
fn a_different_read_maximum_keeps_the_shape() {
    let mut program = program();
    let small = 1024;
    let Some(Instruction::Read(read)) = program.instructions.first_mut() else {
        panic!("the first instruction is the read")
    };
    read.ty = RuntimeType::Bytes { min: 0, max: small };
    read.kind = ReadKind::NodeAtom { max_bytes: small };
    program.output_type = RuntimeType::Bytes { min: 0, max: small };
    assert_eq!(
        retained_shape(&program),
        Some(RetainedReadShape {
            read_max_bytes: small,
            expected_max_bytes: M,
        })
    );
}

/// The reviewer's variant: one unused one-character bounded-bytes field.
fn with_extra_field() -> super::Program {
    let mut program = program();
    input_fields(&mut program).push(("z".to_owned(), RuntimeType::Bytes { min: 0, max: 1 }));
    program
}

#[test]
fn an_extra_input_field_leaves_the_shape() {
    assert_eq!(retained_shape(&with_extra_field()), None);
}

/// A renamed field of a different name length (`expected` to `expect`),
/// renamed where the guard reads it too.
#[test]
fn a_renamed_input_field_leaves_the_shape() {
    let mut program = program();
    for field in input_fields(&mut program).iter_mut() {
        if field.0 == "expected" {
            field.0 = "expect".to_owned();
        }
    }
    let Some(Instruction::Require {
        predicate: Predicate::Compare { right, .. },
        ..
    }) = program.instructions.get_mut(1)
    else {
        panic!("the second instruction is the guard")
    };
    *right = Expr::Field(
        Box::new(Expr::Local("arg.0".to_owned())),
        "expect".to_owned(),
    );
    assert_eq!(retained_shape(&program), None);
}

/// The refusal is necessary: the extra-field variant needs 76 steps and
/// `4,104 + 4M + 4E` allocation bytes, above the retained `R` (67 and
/// `3,588 + 4M + 4E`). The field costs one validation step, and on each of
/// the four whole-input copies one step for its key and one for its value,
/// a cell and the key's byte (`64 + 1`), and a cell for its empty value.
#[test]
fn the_extra_field_needs_more_than_r() {
    let program = with_extra_field();
    let payload = vec![b'a'; usize::try_from(M).unwrap()];
    let (frontier, key) = frontier(&payload);
    let aperture = [key];
    let view = ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
    let Value::Map(mut fields) = input(key, &payload) else {
        panic!("the input is a map")
    };
    fields.push((Value::Text("z".to_owned()), Value::Bytes(Vec::new())));
    let result = evaluate::run(&program, Value::Map(fields), &mut &view).unwrap();
    assert_eq!(
        (result.steps, result.allocated_bytes),
        (67 + 1 + 4 * 2, 3_588 + 4 * ((64 + 1) + 64) + 4 * M + 4 * M)
    );
}
