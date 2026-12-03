// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Effect programs under the shared-read Core cost schedule (echo#1016).
//!
//! Requiring `core.cost.shared-reads/v1` changes how an effect program's
//! expressions are metered, never what it computes. Oracle: the same package
//! without the capability, run by the copying executor on the same input and
//! graph (a differential).
use super::*;

const SHARED: &str = "core.cost.shared-reads/v1";

/// The package with its Core requiring one more capability, repinned.
fn requiring(package: &V, capability: &str) -> V {
    rebuild(package, |core, _, _| {
        let V::Array(capabilities) = value_field_mut(core, "requiredCoreCapabilities") else {
            panic!("capabilities are a list")
        };
        capabilities.push(text(capability));
    })
}

/// The package with its Core requiring the shared-read schedule, repinned.
pub(super) fn shared(package: &V) -> V {
    requiring(package, SHARED)
}

/// Control for the repinning itself: an unused capability added the same way
/// still prepares, so a refusal below is the schedule's, not the edit's.
#[test]
fn an_unused_capability_added_by_the_same_edit_still_prepares() {
    let package = requiring(&retained("slice-proven"), "core.variant/v1");
    prepare(&package).expect("the repinned control prepares");
}

/// Both schedules reach the same result, obstruction and mutations.
fn assert_same_effect(name: &str, package: &V, input: &[u8], frame: &Frame) {
    let (copying, copying_mutations, _, _) = run_traced(package, input, frame);
    let (sharing, sharing_mutations, _, _) = run_traced(&shared(package), input, frame);
    assert_eq!(sharing, copying, "{name}: result");
    assert_eq!(sharing_mutations, copying_mutations, "{name}: mutations");
}

#[test]
fn a_read_whose_require_fails_obstructs_as_under_the_copying_schedule() {
    assert_same_effect(
        "read-control",
        &retained("read-control"),
        &read_input(),
        &Frame::widest(Some(64)),
    );
}

/// Byte operations under the shared schedule (echo#1016, family 5): each
/// program, given exactly the lowerer's shared minimum (as
/// `byte_operation_minimums_under_each_schedule` in
/// `echo-edict-provider-lowerer` pins it), runs to the copying schedule's
/// result. `typed-failure-control` runs both ways through its `attempt`.
#[test]
fn byte_effects_run_within_the_lowerer_minimum() {
    let slice = encoded(&map([
        ("at", V::Integer(1)),
        ("other", V::Bytes(b"xy".to_vec())),
        ("text", V::Bytes(b"hello".to_vec())),
    ]));
    for (name, input, steps, bytes) in [
        ("slice-proven", slice, 873, 971),
        ("typed-failure-control", typed_failure_input(0), 374, 1231),
        ("typed-failure-control", typed_failure_input(2), 374, 1231),
        ("typed-failure-control", typed_failure_input(9), 374, 1231),
    ] {
        let package = retained(name);
        let frame = Frame::widest(None);
        let (copying, copying_mutations, _, _) = run_traced(&package, &input, &frame);
        let exact = with_allocation(&with_budget(&shared(&package), steps), bytes);
        let (sharing, sharing_mutations, charged_steps, charged_bytes) =
            run_traced(&exact, &input, &frame);
        assert_eq!(sharing_mutations, copying_mutations, "{name}: mutations");
        assert_eq!(sharing, copying, "{name}");
        assert_sound(name, (charged_steps, charged_bytes), (steps, bytes));
    }
}

#[test]
fn structured_loops_emit_the_same_mutations_as_the_copying_schedule() {
    assert_same_effect(
        "structured-loop-control",
        &retained("structured-loop-control"),
        &largest_structured_loop_input(),
        &Frame::widest(None),
    );
}

#[test]
fn a_node_ensure_emits_the_same_mutation_as_the_copying_schedule() {
    assert_same_effect(
        "ensure-node-control",
        &retained("ensure-node-control"),
        &largest_ensure_node_input(),
        &Frame::widest(None),
    );
}

#[test]
fn structured_branches_and_nesting_match_the_copying_schedule() {
    for name in ["structured-branch-control", "structured-nested-control"] {
        assert_same_effect(
            name,
            &retained(name),
            &largest_structured_loop_input(),
            &Frame::widest(None),
        );
    }
}

/// The provider lowerer's minimum budgets for each program under the shared
/// schedule, as `effect_program_minimums_under_each_schedule` in
/// `echo-edict-provider-lowerer` measures and pins them: (steps, bytes).
const LOWERER_SHARED_MINIMUMS: [(&str, u64, u64); 5] = [
    ("read-control", 2_097_261, 4_195_841),
    ("ensure-node-control", 34, 2301),
    ("structured-loop-control", 122, 6903),
    ("structured-branch-control", 192, 7031),
    ("structured-nested-control", 284, 13_742),
];

/// The runtime never charges more than the lowerer's bound: each
/// program, given exactly the lowerer's shared minimum as its Core budget,
/// runs its largest input here to the copying schedule's result. The read
/// runs a 400,000-byte atom: a large sample, not the boundary. The copying
/// schedule spends two steps a byte, so the frame's step ceiling stops a read
/// near 524,000 bytes.
#[test]
fn effect_runs_never_exceed_the_lowerer_minimum() {
    for (name, steps, bytes) in LOWERER_SHARED_MINIMUMS {
        let (input, frame) = match name {
            "read-control" => (read_input(), Frame::widest(Some(400_000))),
            "ensure-node-control" => (largest_ensure_node_input(), Frame::widest(None)),
            "structured-nested-control" => (largest_nested_input(), Frame::widest(None)),
            _ => (largest_structured_loop_input(), Frame::widest(None)),
        };
        let package = retained(name);
        let exact = with_allocation(&with_budget(&shared(&package), steps), bytes);
        let (copying, copying_mutations, _, _) = run_traced(&package, &input, &frame);
        assert!(
            matches!(
                copying,
                Ok(_) | Err(EffectFrameError::AuthoredObstruction { .. })
            ),
            "{name}: the input reaches the program: {copying:?}"
        );
        let (sharing, sharing_mutations, charged_steps, charged_bytes) =
            run_traced(&exact, &input, &frame);
        assert_eq!(sharing_mutations, copying_mutations, "{name}: mutations");
        assert_eq!(sharing, copying, "{name}");
        assert_sound(name, (charged_steps, charged_bytes), (steps, bytes));
    }
}

/// The least delegated step budget at which `package` runs on `input` under
/// the shared schedule, checked to refuse at one step less, and the steps the
/// run consumed there.
fn least_shared_steps(package: &V, input: &[u8]) -> u64 {
    let package = with_allocation(&with_budget(&shared(package), AMPLE), AMPLE);
    let runs = |steps: u64| {
        let frame = Frame {
            steps,
            ..Frame::widest(None)
        };
        run_traced(&package, input, &frame)
    };
    let (result, _, consumed, _) = runs(AMPLE);
    result.expect("the program runs with an ample budget");
    let (at_least, _, again, _) = runs(consumed);
    at_least.expect("the program runs with exactly the steps it consumed");
    assert_eq!(
        again, consumed,
        "the charge does not depend on the allowance"
    );
    assert!(
        runs(consumed - 1).0.is_err(),
        "one step below the consumed steps refuses"
    );
    consumed
}

/// `core.bytes.isUtf8<Bytes<max=64>>` over `value`.
fn is_utf8(value: V) -> V {
    map([
        ("kind", text("call")),
        ("callee", text("core.bytes.isUtf8")),
        ("typeArgs", V::Array(vec![text("Bytes<max=64>")])),
        ("args", V::Array(vec![value])),
    ])
}

/// `core.bytes.length` under the shared schedule keeps its copying call
/// charge. Amblicit's `edict.core-cost/v2` (`fold_work/shared_reads.rs` at
/// the pinned compiler): "every operation without a rule here keeps its
/// copying (`v1`) charge"; `core.bytes.length` has no shared rule, and the
/// v1 `call` rule (`fold_work.rs`) charges one step per operand cell plus
/// the bytes of each operand and of the result. So the input constraint
/// `at <= len(text)` costs exactly one more step per byte of `text`: the
/// runtime's least step allowance for the program with that constraint,
/// less that of the same program without it, grows by one per byte.
#[test]
fn shared_byte_length_charges_one_step_per_operand_byte() {
    let measured = |constraints: Vec<V>, width: usize| {
        let bytes = encoded(&map([
            ("at", V::Integer(0)),
            ("other", V::Bytes(Vec::new())),
            ("text", V::Bytes(vec![b'a'; width])),
        ]));
        let program = package(
            constraints,
            vec![Node::Let(ok_binding(), is_utf8(input("text")))],
            local(&ok_binding()),
        );
        least_shared_steps(&program, &bytes)
    };
    let extra = |width| {
        measured(vec![at_most(input("at"), len(input("text")))], width)
            - measured(Vec::new(), width)
    };
    for (narrow, wide) in [(8_usize, 16_usize), (0, 64)] {
        assert_eq!(
            extra(wide) - extra(narrow),
            u64::try_from(wide - narrow).expect("width"),
            "one step per operand byte between widths {narrow} and {wide}"
        );
    }
}

/// At exact width (every byte operand at its declared 64-byte maximum, so the
/// static sizes are the actual ones) `slice-proven` consumes the lowerer's
/// shared minimum of 873 steps (`byte_effects_run_within_the_lowerer_minimum`)
/// less one: its single `let` binding's `Bool` validation. The hosting
/// document prices `let = (1, 0) + value expression + validations(binding
/// type)` and states "Under the shared schedule the runtime validates neither
/// `let` nor `attempt` bindings, so the `let` validations both sides charge
/// are safe but not tight." A `Bool` validation is one step. Before the byte
/// calls kept their copying charge the runtime consumed 232.
#[test]
fn exact_width_byte_program_consumes_the_lowerer_minimum_less_the_let_allowance() {
    let input = encoded(&map([
        ("at", V::Integer(64)),
        ("other", V::Bytes(vec![b'a'; 64])),
        ("text", V::Bytes(vec![b'a'; 64])),
    ]));
    assert_eq!(
        least_shared_steps(&retained("slice-proven"), &input),
        873 - 1
    );
}

/// The nested program's largest input: two groups of three items, each item
/// as large as `largest_structured_loop_input` makes it.
fn largest_nested_input() -> Vec<u8> {
    let V::Array(group) =
        echo_edict_canonical::decode_canonical_cbor_v1(&largest_structured_loop_input())
            .expect("loop input")
    else {
        panic!("the loop input is a list")
    };
    encoded(&V::Array(vec![V::Array(group.clone()), V::Array(group)]))
}
