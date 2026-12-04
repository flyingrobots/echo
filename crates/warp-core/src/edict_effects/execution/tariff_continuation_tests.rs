// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The charge-only continuation after a failed read (echo#1263, gap 3 of
//! #1268): later independent reads, branches and loops are charged as the
//! specified semantics run them.
//!
//! Oracle: Tables 1 and 2 of amblicit `docs/design/ambyte-tariff-3-decision.md`
//! and the Ambyte oracle's cases in `crates/ambyte-oracle/src/tests/tariff3.rs`
//! (amblicit#436, a154e7e8): after a failed read (5), an independent u64 read
//! adds 5 + 8, a loop of three rounds with a Bool body adds 3 * (5 + 6), and a
//! dependent read adds 0. Each case below starts the continuation from a zero
//! meter, so it asserts only what the continuation adds. An independent
//! graph read is charged as a typed atom read is: what it delivers, `5 + n`,
//! or 5 when it fails (Table 1).
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::tariff_continuation::{AtomPeek, Continuation, GraphPeek};
use super::{Binding, GraphRead, Instruction};
use crate::edict_pure::{
    evaluate::Meter,
    model::{Comparison, Expr, Predicate, RuntimeType},
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

/// Delivers `bytes` for any address but `missing`, which delivers nothing,
/// and `refused`, which would end the frame.
struct Atoms {
    bytes: Vec<u8>,
}

impl AtomPeek for Atoms {
    fn peek_atom(&mut self, address: &Value, _max_bytes: u64, _meter: &mut Meter) -> GraphPeek {
        match address {
            Value::Text(text) if text == "missing" => GraphPeek::Failed("echo.atom-missing/v1"),
            Value::Text(text) if text == "refused" => GraphPeek::Unknown,
            _ => GraphPeek::Delivered(Value::Bytes(self.bytes.clone())),
        }
    }
    /// Delivers two Bools for any input but `missing`, which fails, and
    /// `refused`, which would end the frame.
    fn peek_graph(&mut self, _read: &GraphRead, input: &Value, _meter: &mut Meter) -> GraphPeek {
        match input {
            Value::Text(text) if text == "missing" => {
                GraphPeek::Failed("echo.edge-source-missing/v1")
            }
            Value::Text(text) if text == "refused" => GraphPeek::Unknown,
            _ => GraphPeek::Delivered(Value::Array(vec![Value::Bool(true); 2])),
        }
    }
}

fn meter_limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    }
}

fn meter() -> Meter {
    Meter::new(meter_limits())
}

fn binding(name: &str, value: Expr) -> Binding {
    Binding {
        name: name.into(),
        ty: RuntimeType::Bool,
        value,
    }
}

fn read(name: &str, address: Expr) -> Instruction {
    Instruction::Read {
        binding: binding(name, address),
        failures: BTreeMap::new(),
        max_bytes: 64,
    }
}

fn address(text: &str) -> Expr {
    Expr::constant(Value::Text(text.into()))
}

fn constant_bool() -> Expr {
    Expr::constant(Value::Bool(true))
}

/// The tariff charge the continuation adds after `failed` failed.
fn continuation_charge(rest: &[Instruction], locals: BTreeMap<&str, Value>) -> u64 {
    let helpers = BTreeMap::new();
    let mut atoms = Atoms { bytes: vec![0; 8] };
    let mut continuation = Continuation::new(&helpers, locals, "failed", meter(), &mut atoms);
    continuation.block(rest);
    continuation.meter().tariff_charge().unwrap()
}

#[test]
fn an_independent_read_is_charged_what_it_delivers() {
    // Oracle (tariff3.rs): an independent u64 read 5 + 8. The address is a
    // text constant here, 5 + 5 ("node1").
    assert_eq!(
        continuation_charge(&[read("x", address("node1"))], BTreeMap::new()),
        10 + 13
    );
}

#[test]
fn a_dependent_read_costs_nothing() {
    // Oracle (tariff3.rs): a read whose address depends on the failure is
    // inactive, 0.
    assert_eq!(
        continuation_charge(&[read("x", Expr::local("failed".into()))], BTreeMap::new()),
        0
    );
}

#[test]
fn a_nested_failed_read_costs_the_lookup_and_disables_its_dependents() {
    let rest = [
        read("x", address("missing")),
        Instruction::Let(binding("y", Expr::local("x".into()))),
        read("z", Expr::local("x".into())),
    ];
    // Address 5 + 7 ("missing"); the failed read 5; its dependents 0.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 12 + 5);
}

#[test]
fn an_independent_branch_charges_condition_selection_and_taken_arm() {
    let rest = [Instruction::Branch {
        condition: Predicate::Compare {
            op: Comparison::Equal,
            left: constant_bool(),
            right: constant_bool(),
        },
        then_body: vec![Instruction::Let(binding(
            "y",
            Expr::Constant(Value::Integer(1), Some(8)),
        ))],
        else_body: vec![read("z", address("node1"))],
    }];
    // Condition: two Bool constants 6 + 6 and the compare 5 + 1 + 1 + 1;
    // selection 5 + 1; the taken arm's u64 constant 5 + 8 (oracle: selection
    // 6, a const u64 arm 13). The untaken arm costs 0.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 20 + 6 + 13);
}

#[test]
fn a_dependent_branch_costs_nothing() {
    let rest = [Instruction::Branch {
        condition: Predicate::Compare {
            op: Comparison::Equal,
            left: Expr::local("failed".into()),
            right: Expr::local("failed".into()),
        },
        then_body: vec![Instruction::Let(binding("y", constant_bool()))],
        else_body: vec![Instruction::Let(binding("y", constant_bool()))],
    }];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 0);
}

#[test]
fn an_independent_loop_charges_each_round_and_its_body() {
    let rest = [Instruction::For {
        binder: "item".into(),
        item: RuntimeType::Bool,
        iterable: Expr::local("items".into()),
        bound: 3,
        body: vec![Instruction::Let(binding("y", constant_bool()))],
    }];
    let items = Value::Array(vec![Value::Bool(true); 3]);
    // Oracle (tariff3.rs): 3 * (5 + 6): a round event and a Bool constant
    // per round; the local iterable is no event.
    assert_eq!(
        continuation_charge(&rest, BTreeMap::from([("items", items)])),
        33
    );
}

fn graph_read(name: &str, input: Expr) -> Instruction {
    Instruction::GraphRead {
        binding: Binding {
            name: name.into(),
            ty: RuntimeType::List {
                item: Some(std::sync::Arc::new(RuntimeType::Bool)),
                max: 2,
            },
            value: input,
        },
        failures: BTreeMap::new(),
        read: GraphRead::Edges { max_edges: 2 },
    }
}

#[test]
fn an_independent_graph_read_is_charged_what_it_delivers_and_the_walk_goes_on() {
    let rest = [
        graph_read("edges", address("node1")),
        Instruction::Let(binding("y", constant_bool())),
    ];
    // Input 5 + 5 ("node1"); the scan delivers two Bools, 5 + 2; the later
    // Bool constant 5 + 1.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 10 + 7 + 6);
}

#[test]
fn a_failed_independent_graph_read_costs_the_lookup_and_disables_its_dependents() {
    let rest = [
        graph_read("edges", address("missing")),
        Instruction::Let(binding("y", Expr::local("edges".into()))),
        Instruction::Let(binding("z", constant_bool())),
    ];
    // Input 5 + 7 ("missing"); the failed scan 5; its dependent 0; the
    // independent Bool constant 6.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 12 + 5 + 6);
}

#[test]
fn a_dependent_graph_read_costs_nothing() {
    let rest = [
        graph_read("edges", Expr::local("failed".into())),
        Instruction::Let(binding("y", Expr::local("edges".into()))),
    ];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 0);
}

#[test]
fn a_graph_read_that_would_end_the_frame_stops_the_walk() {
    let rest = [
        graph_read("edges", address("refused")),
        Instruction::Let(binding("y", constant_bool())),
    ];
    // Only the input, 5 + 7 ("refused"), is charged.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 12);
}

#[test]
fn an_atom_read_that_would_end_the_frame_stops_the_walk() {
    // F5 of #1268: a read the footprint law or schema refuses ends the
    // frame on the recording path, so the walk charges nothing after it.
    let rest = [
        read("x", address("refused")),
        Instruction::Let(binding("y", constant_bool())),
    ];
    // Only the address, 5 + 7 ("refused"), is charged.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 12);
}

#[test]
fn an_independent_guard_charges_its_condition_and_the_guard_event() {
    let rest = [Instruction::Require {
        condition: Predicate::Compare {
            op: Comparison::Equal,
            left: constant_bool(),
            right: constant_bool(),
        },
        reason: super::Reason {
            name: "text.Guard".into(),
            payload: Expr::constant(Value::Map(Vec::new())),
        },
    }];
    // Oracle (tariff3.rs, a_comparison_and_guard_charge_operands_and_condition):
    // the guard is 5 + 1 beyond its condition. Condition: two Bool constants
    // 6 + 6 and the compare 5 + 1 + 1 + 1.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 20 + 6);
}

/// The rounds that remain after a read failed in a loop body still run in
/// the specified semantics; a later round's rebinding of the failed name
/// is independent again.
#[test]
fn remaining_rounds_charge_each_round_and_rebind_the_failed_name() {
    let helpers = BTreeMap::new();
    let mut atoms = Atoms { bytes: vec![0; 8] };
    let mut continuation =
        Continuation::new(&helpers, BTreeMap::new(), "failed", meter(), &mut atoms);
    let body = [
        read("failed", address("node1")),
        Instruction::Let(binding("y", Expr::local("failed".into()))),
    ];
    assert!(continuation.rounds("item", vec![Value::Bool(true); 2], &body));
    // Per round: the round 5, the address 5 + 5, the u64-sized read 5 + 8,
    // and the now-independent local (no event): 28.
    assert_eq!(continuation.meter().tariff_charge().unwrap(), 2 * 28);
}

/// The continuation runs under the frame's step ceiling (safety review of
/// #1268): an authored program cannot fail a read on purpose and then spend
/// unbounded host work. The walk stops at the ceiling and reports it, so the
/// frame refuses as over budget.
#[test]
fn the_continuation_stops_at_the_frames_step_ceiling() {
    let helpers = BTreeMap::new();
    let mut atoms = Atoms { bytes: vec![0; 8] };
    let tight = Meter::new(EvaluationLimits {
        max_steps: 16,
        ..meter_limits()
    })
    .for_tariff_continuation();
    let items = Value::Array(vec![Value::Bool(true); 1000]);
    let mut continuation = Continuation::new(
        &helpers,
        BTreeMap::from([("items", items)]),
        "failed",
        tight,
        &mut atoms,
    );
    let rest = [Instruction::For {
        binder: "item".into(),
        item: RuntimeType::Bool,
        iterable: Expr::local("items".into()),
        bound: 1000,
        body: vec![Instruction::Let(binding("y", constant_bool()))],
    }];
    assert!(!continuation.block(&rest));
    assert!(continuation.meter().exceeded());
    // Far fewer than the 1000 rounds' 11 each were charged.
    assert!(continuation.meter().tariff_charge().unwrap() < 11 * 100);
}

fn u64c(value: i128) -> Expr {
    Expr::Constant(Value::Integer(value), Some(8))
}

/// `match V.a { a => yes, b => no }`, where `V.a` has no payload.
fn match_on(scrutinee: Expr, yes: Expr, no: Expr) -> Expr {
    use crate::edict_pure::model::MatchArm;
    Expr::Match(
        Box::new(scrutinee),
        vec![
            MatchArm {
                case: "a".into(),
                binder: None,
                body: yes,
            },
            MatchArm {
                case: "b".into(),
                binder: None,
                body: no,
            },
        ],
    )
}

fn variant_a() -> Expr {
    Expr::Variant {
        identity: "V".into(),
        case: "a".into(),
        payload: None,
    }
}

#[test]
fn a_match_on_the_failed_value_costs_nothing() {
    // R3-F1 of #1268. Oracle: a branch whose scrutinee depends on the
    // failure is inactive, and so are both its arms: 0.
    let rest = [Instruction::Let(binding(
        "y",
        match_on(Expr::local("failed".into()), u64c(1), u64c(2)),
    ))];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 0);
}

#[test]
fn a_match_whose_taken_arm_depends_on_the_failure_charges_only_its_selection() {
    // R3-F1 of #1268. Oracle: the variant 5, the selection 5 (no payload),
    // the dependent taken arm 0; the untaken arm is not charged: 10.
    let rest = [Instruction::Let(binding(
        "y",
        match_on(variant_a(), Expr::local("failed".into()), u64c(2)),
    ))];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 10);
}

fn require(left: Expr, right: Expr) -> Instruction {
    Instruction::Require {
        condition: Predicate::Compare {
            op: Comparison::Equal,
            left,
            right,
        },
        reason: super::Reason {
            name: "text.Guard".into(),
            payload: Expr::constant(Value::Map(Vec::new())),
        },
    }
}

#[test]
fn a_false_guard_stops_the_rest_of_its_region() {
    // R3-F3 of #1268. Oracle (`evaluator/structure.rs`, `instantiate`):
    // every later step of the region waits on the guard, and a blocked
    // step is not charged. The guard: two Bool constants 6 + 6, the
    // compare 8, the guard event 6: 26. The read after it: 0.
    let rest = [
        require(constant_bool(), Expr::constant(Value::Bool(false))),
        read("x", address("node1")),
    ];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 26);
}

#[test]
fn a_dependent_guard_stops_the_rest_of_its_region() {
    // R3-F3 of #1268. Oracle: the guard is inactive, so every later step of
    // its region is too. Only its independent operand is charged: 6.
    let rest = [
        require(Expr::local("failed".into()), constant_bool()),
        read("x", address("node1")),
    ];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 6);
}

#[test]
fn a_false_guard_in_a_branch_stops_only_that_branch() {
    // Oracle: a guard gates the steps of its own region. The branch: its
    // condition 20 and selection 6, the false guard 26, and not the `let`
    // after it; the read after the branch, 10 + 13: 75.
    let rest = [
        Instruction::Branch {
            condition: Predicate::Compare {
                op: Comparison::Equal,
                left: constant_bool(),
                right: constant_bool(),
            },
            then_body: vec![
                require(constant_bool(), Expr::constant(Value::Bool(false))),
                Instruction::Let(binding("z", u64c(1))),
            ],
            else_body: Vec::new(),
        },
        read("x", address("node1")),
    ];
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 75);
}

/// echo#1311, on the Ambyte oracle at `a448baf2` (#1307): a failing
/// `require` or `attempt` charges its reason payload's fields, and the reason
/// envelope is no event (`docs/design/ambyte-tariff-3-decision.md`; the static
/// bound's `payload` in `effect_bound.rs` sums the fields only). The oracle
/// cross-check `a_failing_require_charges_its_reason_payload_at_the_compiler_bound`
/// prices a `3u64` field at 13 of its 67. The decoder hands the payload over
/// as one `Expr::Record` (`reason` in `execution.rs`), so the tests do too.
fn payload_record(fields: Vec<(&str, Expr)>) -> Expr {
    Expr::Record(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn copying_payload_charge(payload: &Expr) -> Option<u64> {
    let mut meter = meter();
    let value = super::reason_payload(payload, &BTreeMap::new(), &BTreeMap::new(), &mut meter);
    assert!(value.is_ok());
    meter.tariff_charge()
}

fn shared_payload_charge(payload: &Expr) -> Option<u64> {
    let helpers = BTreeMap::new();
    let mut meter = meter();
    let mut locals = BTreeMap::new();
    let value = super::shared::reason_payload(&helpers, &mut meter, &mut locals, payload);
    assert!(value.is_ok());
    meter.tariff_charge()
}

#[test]
fn a_terminal_reasons_payload_fields_are_charged_on_both_paths() {
    let payload = payload_record(vec![("k", u64c(3))]);
    assert_eq!(copying_payload_charge(&payload), Some(13));
    assert_eq!(shared_payload_charge(&payload), Some(13));
}

#[test]
fn an_empty_reason_payload_costs_nothing_on_both_paths() {
    let payload = payload_record(Vec::new());
    assert_eq!(copying_payload_charge(&payload), Some(0));
    assert_eq!(shared_payload_charge(&payload), Some(0));
}

#[test]
fn a_two_field_reason_payload_charges_each_field_on_both_paths() {
    let payload = payload_record(vec![("a", u64c(3)), ("b", constant_bool())]);
    // 5 + 8 for the integer, 5 + 1 for the Bool, nothing for the envelope.
    assert_eq!(copying_payload_charge(&payload), Some(19));
    assert_eq!(shared_payload_charge(&payload), Some(19));
}

/// The refusal the frame reports for a continuation that passed the
/// allocation ceiling only (echo#1285, the `malformed-buffer` row of
/// jedit#448/#452): the allocation dimension, not steps. Both executors,
/// the copying (recording) one and the shared-read one in the Tick, report
/// through `continuation_refusal`.
#[test]
fn a_continuation_past_the_allocation_ceiling_reports_allocation() {
    let helpers = BTreeMap::new();
    let mut atoms = Atoms { bytes: vec![0; 8] };
    let tight = Meter::new(EvaluationLimits {
        max_allocated_bytes: 64,
        ..meter_limits()
    })
    .for_tariff_continuation();
    let rest = [Instruction::Let(Binding {
        name: "big".into(),
        ty: RuntimeType::Bytes { min: 0, max: 1024 },
        value: Expr::constant(Value::Bytes(vec![0; 1024])),
    })];
    let mut continuation =
        Continuation::new(&helpers, BTreeMap::new(), "failed", tight, &mut atoms);
    continuation.block(&rest);
    let (steps, allocated) = continuation.meter().usage();
    assert!(
        steps <= meter_limits().max_steps && allocated > 64,
        "{steps} {allocated}"
    );
    assert_eq!(
        super::continuation_refusal(continuation.meter()),
        Some(crate::edict_pure::EvaluationError::AllocationBudgetExceeded)
    );
}

/// A continuation past the step ceiling still reports steps, and one within
/// both ceilings reports nothing.
#[test]
fn a_continuation_past_the_step_ceiling_reports_steps_and_one_within_reports_none() {
    let tight = Meter::new(EvaluationLimits {
        max_steps: 1,
        ..meter_limits()
    })
    .for_tariff_continuation();
    let mut over = tight;
    let _ = over.charge_steps(2);
    assert_eq!(
        super::continuation_refusal(&over),
        Some(crate::edict_pure::EvaluationError::StepBudgetExceeded)
    );
    assert_eq!(super::continuation_refusal(&tight), None);
}

/// `failures` with one arm for `tag` whose payload record is `fields`, its
/// binder `cause`.
fn paid_arm(tag: &str, fields: Vec<(&str, Expr)>) -> BTreeMap<String, super::Arm> {
    BTreeMap::from([(
        tag.to_owned(),
        super::Arm {
            name: "SourceMissing".to_owned(),
            payload: Some(super::ArmPayload {
                binder: "cause".to_owned(),
                record: payload_record(fields),
            }),
        },
    )])
}

/// flyingrobots/echo#1312 (#1320 review): a later independent read that
/// fails through an arm with a payload charges that payload's fields in the
/// continuation, as the recording path does.
#[test]
fn a_failed_independent_read_charges_its_arm_payload_fields() {
    let Instruction::Read {
        binding, max_bytes, ..
    } = read("x", address("missing"))
    else {
        unreachable!()
    };
    let rest = [Instruction::Read {
        binding,
        failures: paid_arm("echo.atom-missing/v1", vec![("k", u64c(3))]),
        max_bytes,
    }];
    // Address 5 + 7 ("missing"); the failed read 5; the `3u64` field 13.
    assert_eq!(continuation_charge(&rest, BTreeMap::new()), 12 + 5 + 13);
}

/// The graph-read twin; the arm's fields read the binder (the input), and
/// are charged exactly what the recording path charges them.
#[test]
fn a_failed_independent_graph_read_charges_its_arm_payload_fields() {
    let fields = || vec![("source", Expr::local("cause".into())), ("k", u64c(3))];
    let Instruction::GraphRead { binding, read, .. } = graph_read("edges", address("missing"))
    else {
        unreachable!()
    };
    let rest = [Instruction::GraphRead {
        binding,
        failures: paid_arm("echo.edge-source-missing/v1", fields()),
        read,
    }];
    let mut recording = meter();
    let locals = BTreeMap::from([("cause", Value::Text("missing".into()))]);
    let built = super::reason_payload(
        &payload_record(fields()),
        &locals,
        &BTreeMap::new(),
        &mut recording,
    );
    assert!(built.is_ok(), "the binder is bound");
    let fields_charge = recording.tariff_charge().unwrap();
    assert!(fields_charge >= 13, "the `3u64` field is charged");
    // Input 5 + 7 ("missing"); the failed scan 5; the payload's fields.
    assert_eq!(
        continuation_charge(&rest, BTreeMap::new()),
        12 + 5 + fields_charge
    );
}

/// The shared schedule's admission visits a read's arm payloads itself
/// (#1320 review): a text constant, which its evaluator cannot run, is
/// refused there, and a bytes constant is admitted.
#[test]
fn shared_admission_visits_read_arm_payloads() {
    let paid_read = |field: Expr| {
        let Instruction::Read {
            binding, max_bytes, ..
        } = read("x", Expr::constant(Value::Bytes(vec![1; 32])))
        else {
            unreachable!()
        };
        [Instruction::Read {
            binding,
            failures: paid_arm("echo.atom-missing/v1", vec![("check", field)]),
            max_bytes,
        }]
    };
    let text = paid_read(Expr::constant(Value::Text("presence".into())));
    let bytes = paid_read(Expr::constant(Value::Bytes(b"presence".to_vec())));
    assert!(super::shared::admit_block(&text).is_err());
    assert!(super::shared::admit_block(&bytes).is_ok());
}
