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

/// Applies `change` to the retained input record's fields, under any
/// nominal wrappers.
fn with_input_fields(
    program: &mut super::Program,
    change: impl FnOnce(&mut Vec<(String, RuntimeType)>),
) {
    let mut ty = &mut program.input_type;
    while let RuntimeType::Nominal(_, inner) = ty {
        ty = std::sync::Arc::make_mut(inner);
    }
    let RuntimeType::Record(fields) = ty else {
        panic!("the retained input is a record")
    };
    let mut changed = fields.to_vec();
    change(&mut changed);
    *fields = changed.into();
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
    with_input_fields(&mut program, |fields| {
        fields.push(("z".to_owned(), RuntimeType::Bytes { min: 0, max: 1 }));
    });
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
    with_input_fields(&mut program, |fields| {
        for field in fields.iter_mut() {
            if field.0 == "expected" {
                field.0 = "expect".to_owned();
            }
        }
    });
    let Some(Instruction::Require {
        predicate: Predicate::Compare { right, .. },
        ..
    }) = program.instructions.get_mut(1)
    else {
        panic!("the second instruction is the guard")
    };
    *right = Expr::Field(
        Box::new(Expr::local("arg.0".to_owned())),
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

// ---------------------------------------------------------------------------
// N reads: `R` from the meter's own charging rule (`StraightLineReadShape`).
// ---------------------------------------------------------------------------

mod straight_line {
    use super::super::super::meter_tests::limits;
    use super::super::super::{decode, evaluate, ReadBasis, ReadView};
    use super::super::{straight_line_shape, ReadRequirement};
    use super::{input, program, M};
    use crate::edict_pure::evaluate::Meter;
    use crate::{
        make_node_id, make_type_id, AtomPayload, AttachmentValue, GraphStore, NodeKey, NodeRecord,
        WorldlineFrontier, WorldlineId, WorldlineState,
    };
    use echo_edict_canonical::{digest_canonical_value_bytes_v1, CanonicalValueV1 as Value};

    const TWO_HEX: &str =
        include_str!("../../tests/fixtures/ambyte-two-reads/executable-operation-package.hex");

    fn two_program() -> super::super::Program {
        let bytes = hex::decode(TWO_HEX.trim()).unwrap();
        let pin = digest_canonical_value_bytes_v1(
            "echo.operation-package/v1",
            &echo_edict_canonical::decode_canonical_cbor_v1(&bytes).unwrap(),
        )
        .unwrap();
        // The package declares `maxReadBytes` 1,048,576; the measured runs
        // lift that ceiling, and the 16 MiB allocation ceiling, to meter both reads.
        let mut program = decode::package(&bytes, pin, limits()).unwrap();
        program.limits.max_read_bytes = 2 * M;
        program.limits.evaluation.max_allocated_bytes = 32 * M;
        program
    }

    /// `h(n)` of Table 31i, written out for the test's two sizes.
    fn head(n: u64) -> u64 {
        if n < 24 {
            1
        } else if n <= 0xffff {
            3
        } else {
            5
        }
    }

    /// The one-read program, as the general rule computes it, equals Table
    /// 31g exactly: 67 steps and `3,588 + 4M + 4E` bytes.
    #[test]
    fn the_rule_reproduces_the_one_read_requirement() {
        let shape = straight_line_shape(&program()).unwrap();
        assert_eq!(shape.reads(), [(M, M)]);
        assert_eq!(
            shape.requirement(),
            Some(ReadRequirement {
                steps: 67,
                allocated_bytes: 3_588 + 4 * M + 4 * M,
                output_bytes: head(M) + M,
                reads: 1,
                read_bytes: M,
            })
        );
    }

    fn two_nodes(payloads: [&[u8]; 2]) -> (WorldlineFrontier, [NodeKey; 2]) {
        let mut store = GraphStore::default();
        let root = make_node_id("first");
        let mut keys = Vec::new();
        for (name, payload) in ["first", "second"].into_iter().zip(payloads) {
            let id = make_node_id(name);
            store.insert_node(
                id,
                NodeRecord {
                    ty: make_type_id("node"),
                },
            );
            store.set_node_attachment(
                id,
                Some(AttachmentValue::Atom(AtomPayload {
                    type_id: make_type_id("document"),
                    bytes: payload.to_vec().into(),
                })),
            );
            keys.push(id);
        }
        let warp_id = store.warp_id();
        let state = WorldlineState::from_root_store(store, root).unwrap();
        (
            WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
            [
                NodeKey {
                    warp_id,
                    local_id: keys[0],
                },
                NodeKey {
                    warp_id,
                    local_id: keys[1],
                },
            ],
        )
    }

    fn two_input(keys: [NodeKey; 2], expected: [&[u8]; 2]) -> Value {
        let text = |name: &str| Value::Text(name.into());
        let address = |key: NodeKey| {
            Value::Map(vec![
                (text("warpId"), Value::Bytes(key.warp_id.0.to_vec())),
                (text("nodeId"), Value::Bytes(key.local_id.0.to_vec())),
                (
                    text("typeId"),
                    Value::Bytes(make_type_id("document").0.to_vec()),
                ),
            ])
        };
        Value::Map(vec![
            (text("first"), address(keys[0])),
            (text("firstExpected"), Value::Bytes(expected[0].to_vec())),
            (text("second"), address(keys[1])),
            (text("secondExpected"), Value::Bytes(expected[1].to_vec())),
        ])
    }

    /// The measured counters of a successful run, under this kind's meter.
    fn measured(payloads: [&[u8]; 2]) -> (u64, u64, u64, u64, u64) {
        let program = two_program();
        let (frontier, keys) = two_nodes(payloads);
        let mut aperture = keys.to_vec();
        aperture.sort();
        let mut view = &ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
        let mut meter = Meter::new(program.limits.evaluation);
        let result =
            evaluate::run_component(&program, two_input(keys, payloads), &mut view, &mut meter)
                .unwrap();
        (
            result.steps,
            result.allocated_bytes,
            result.output.len() as u64,
            result.reads,
            result.read_bytes,
        )
    }

    /// The two-read program's `R`, from the rule: `N = 2` gives 164 steps,
    /// 21 steps and `1,610 + e1 + e2` bytes per whole-input copy, and
    /// `2 + 2N = 6` copies.
    #[test]
    fn the_two_read_requirement_follows_the_rule() {
        let shape = straight_line_shape(&two_program()).unwrap();
        assert_eq!(shape.reads(), [(M, M), (M, M)]);
        assert_eq!(shape.result(), 1);
        // 6 copies of (1,610 + 2E), delivery and left copies 2 (64 + M) per
        // read, the result's two charges 2 (64 + M).
        let allocated = 6 * (1_610 + 2 * M) + 2 * (64 + M) + 2 * (64 + M) + 2 * (64 + M);
        assert_eq!(
            shape.requirement(),
            Some(ReadRequirement {
                steps: 164,
                allocated_bytes: allocated,
                output_bytes: head(M) + M,
                reads: 2,
                read_bytes: 2 * M,
            })
        );
    }

    /// Soundness: every measured run stays at or below `R`; the run at the
    /// maxima meets it exactly (so halving `R` fails the same check); and
    /// each run's allocation is the rule's with the actual lengths.
    #[test]
    fn every_measured_run_is_at_or_below_r_and_the_maximum_meets_it() {
        let r = straight_line_shape(&two_program())
            .unwrap()
            .requirement()
            .unwrap();
        let big = vec![b'a'; usize::try_from(M).unwrap()];
        let cases: [[&[u8]; 2]; 5] = [
            [b"", b""],
            [b"alpha", b"abc"],
            [&big, b"abc"],
            [b"abc", &big],
            [&big, &big],
        ];
        for payloads in cases {
            let (steps, allocated, output, reads, read_bytes) = measured(payloads);
            let (n1, n2) = (payloads[0].len() as u64, payloads[1].len() as u64);
            assert_eq!(steps, 164, "steps are independent of the payloads");
            assert_eq!(
                allocated,
                6 * (1_610 + n1 + n2) + 2 * (64 + n1) + 2 * (64 + n2) + 2 * (64 + n2),
                "the rule with the actual lengths"
            );
            assert!(steps <= r.steps && allocated <= r.allocated_bytes);
            assert!(output <= r.output_bytes && reads <= r.reads && read_bytes <= r.read_bytes);
        }
        let (steps, allocated, output, reads, read_bytes) = measured([&big, &big]);
        assert_eq!(
            (steps, allocated, reads, read_bytes),
            (r.steps, r.allocated_bytes, r.reads, r.read_bytes),
            "the run at the maxima meets R"
        );
        assert_eq!(output, r.output_bytes);
        // Halving R fails soundness: the run at the maxima needs more.
        assert!(steps > r.steps / 2 && allocated > r.allocated_bytes / 2);
        assert!(read_bytes > r.read_bytes / 2 && output > r.output_bytes / 2);
    }

    /// The shape is refused when the program is not the straight-line one:
    /// an extra input field (a cost the rule does not count).
    #[test]
    fn an_extra_input_field_leaves_the_straight_line_shape() {
        let mut program = two_program();
        let super::super::RuntimeType::Record(fields) = program.input_type.clone() else {
            panic!("record")
        };
        let mut fields = fields.to_vec();
        fields.push((
            "z".to_owned(),
            super::super::RuntimeType::Bytes { min: 0, max: 1 },
        ));
        program.input_type = super::super::RuntimeType::Record(fields.into());
        assert_eq!(straight_line_shape(&program), None);
        let _ = input;
    }
}
