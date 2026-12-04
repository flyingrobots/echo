// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The static `ambyte-tariff/3` bound of an effect intent (echo#1299).
//!
//! Oracle: the compiler's `Meter::{block, node}` in Amblicit
//! `crates/amblicit-syntax/src/target_ir/effect_bound.rs` at `a448baf2`: a
//! block is its nodes then its result; a read touches what it delivers at
//! its maximum, a write the value it stores; a loop is its iterable plus,
//! per round, a loop-round event and its body; a `require` and an attempt
//! add a guard event `5 + 1`; a branch is its predicate, a selection event
//! and its costliest arm. An external action and input constraints are
//! refused. Expected values are computed by hand above each assertion.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    certificate::Recorder,
    effect_bound::{effect_bound, EffectArm, EffectBlock, EffectIntent, EffectNode},
    model::{Binding, Comparison, Expr, Helper, Parameter, Predicate, RuntimeType, StaticType},
    static_bound::BoundError,
};
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const U8: RuntimeType = RuntimeType::Unsigned(u8::MAX as u64);
const KEY: RuntimeType = RuntimeType::Bytes { min: 32, max: 32 };

fn u8_const(value: i128) -> Expr {
    Expr::Constant(Value::Integer(value), Some(1))
}

fn typed(id: &str, ty: RuntimeType) -> Expr {
    Expr::Local(id.into(), StaticType::of(ty))
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::UnsignedAdd {
        max: u8::MAX.into(),
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn null() -> Expr {
    Expr::constant(Value::Null)
}

fn block(nodes: Vec<EffectNode>) -> EffectBlock {
    EffectBlock {
        nodes,
        result: null(),
    }
}

fn bind(id: &str, ty: RuntimeType, value: Expr) -> Binding {
    Binding {
        id: id.into(),
        ty,
        value,
    }
}

fn intent(nodes: Vec<EffectNode>) -> EffectIntent {
    EffectIntent {
        input_id: "in".into(),
        input_type: RuntimeType::Record(Arc::from(vec![("key".into(), KEY)])),
        constraints: Vec::new(),
        body: block(nodes),
    }
}

/// The bound of an intent with no loop or fold: the certificate names no
/// rounds.
fn bound(intent: &EffectIntent) -> Result<u64, BoundError> {
    effect_bound(intent, &BTreeMap::new(), &BTreeMap::new(), &[])
}

fn a_equals_one() -> Predicate {
    Predicate::Compare {
        op: Comparison::Equal,
        left: typed("a", U8),
        right: u8_const(1),
    }
}

#[test]
fn a_read_touches_what_it_delivers_at_its_maximum() {
    // The input `key` is a local, no event. The read delivers at most 100
    // bytes: 5 + 100 = 105. The body's `null` result: 5. Total 110.
    let read = intent(vec![EffectNode::Effect {
        binding: bind(
            "atom",
            RuntimeType::Bytes { min: 0, max: 100 },
            typed("key", KEY),
        ),
        writes: false,
        arms: Vec::new(),
    }]);
    assert_eq!(bound(&read).unwrap(), 110);
}

#[test]
fn a_write_touches_the_value_it_stores() {
    // The stored input is the 32-byte key: 5 + 32 = 37, then the result 5.
    let write = intent(vec![EffectNode::Effect {
        binding: bind("done", RuntimeType::Bool, typed("key", KEY)),
        writes: true,
        arms: Vec::new(),
    }]);
    assert_eq!(bound(&write).unwrap(), 42);
}

fn counting_loop(rounds: u64) -> EffectIntent {
    let list = RuntimeType::List {
        item: Some(Arc::new(U8)),
        max: rounds,
    };
    intent(vec![EffectNode::For {
        binder: "i".into(),
        item: U8,
        iterable: typed("xs", list),
        bound: rounds,
        body: block(vec![EffectNode::Let(bind(
            "y",
            U8,
            add(Expr::local("i".into()), Expr::local("i".into())),
        ))]),
    }])
}

#[test]
fn a_loop_is_its_iterable_and_each_round_at_its_bound() {
    // Per round: the round event 5, the add 5 + 3 = 8, the body's `null`
    // result 5: 18. Four rounds 72; the iterable is a local, 0; the
    // intent's result 5. Total 77.
    assert_eq!(
        effect_bound(&counting_loop(4), &BTreeMap::new(), &BTreeMap::new(), &[4]).unwrap(),
        77
    );
}

#[test]
fn a_require_is_its_predicate_and_a_guard_event() {
    // `a == 1u8`: the constant 6 and the comparison 5 + 3 = 8: 14; the
    // guard 5 + 1 = 6; the result 5. Total 25.
    let require = intent(vec![EffectNode::Require {
        predicate: a_equals_one(),
        payload: Vec::new(),
    }]);
    assert_eq!(bound(&require).unwrap(), 25);
}

#[test]
fn an_attempt_is_its_call_and_a_guard_event() {
    // `double(x: u8) = x + x` called on `7u8`: overhead 5, argument 6, body
    // 8: 19. Guard 6, result 5. Total 30.
    let helpers = BTreeMap::from([(
        "double".to_owned(),
        Helper {
            source_owned: true,
            fold_capability: false,
            params: vec![Parameter {
                id: "x".into(),
                ty: U8,
            }],
            bindings: Vec::new(),
            result: add(typed("x", U8), typed("x", U8)),
            ty: U8,
        },
    )]);
    let attempt = intent(vec![EffectNode::Attempt {
        binding: bind("y", U8, Expr::Call("double".into(), vec![u8_const(7)])),
        failures: Vec::new(),
    }]);
    assert_eq!(
        effect_bound(&attempt, &helpers, &BTreeMap::new(), &[]).unwrap(),
        30
    );
}

#[test]
fn a_branch_is_its_predicate_a_selection_and_its_costliest_arm() {
    // Predicate 14, selection 6. Then-arm: `a + a` 8 and its `null` 5: 13;
    // else-arm: its `null` 5. 14 + 6 + 13 = 33, then the result 5: 38.
    let branch = intent(vec![EffectNode::Branch {
        condition: a_equals_one(),
        then_body: block(vec![EffectNode::Let(bind(
            "b",
            U8,
            add(typed("a", U8), typed("a", U8)),
        ))]),
        else_body: block(Vec::new()),
    }]);
    assert_eq!(bound(&branch).unwrap(), 38);
}

#[test]
fn an_external_action_and_input_constraints_are_refused() {
    assert!(matches!(
        bound(&intent(vec![EffectNode::ExternalAction])),
        Err(BoundError::Unsupported(_))
    ));
    let mut constrained = intent(Vec::new());
    constrained.constraints.push(("c".into(), a_equals_one()));
    assert!(matches!(
        bound(&constrained),
        Err(BoundError::Unsupported(_))
    ));
}

/// A certificate whose intent body certifies one loop of `rounds` rounds.
fn certificate(rounds: u64) -> Vec<u8> {
    let text = |s: &str| Value::Text(s.into());
    let node = Value::Array(vec![Value::Null, Value::Array(Vec::new()), Value::Null]);
    let body = Value::Array(vec![
        text("intent:write"),
        Value::Array(vec![node]),
        Value::Array(vec![Value::Array(vec![
            Value::Integer(rounds.into()),
            Value::Integer(0),
        ])]),
        Value::Array(Vec::new()),
    ]);
    encode(&Value::Map(vec![
        (text("schema"), text("echo.typing-certificate/v1")),
        (text("types"), Value::Array(Vec::new())),
        (text("names"), Value::Array(Vec::new())),
        (text("helpers"), Value::Array(Vec::new())),
        (text("bodies"), Value::Array(vec![body])),
        (text("calls"), Value::Array(Vec::new())),
    ]))
    .unwrap()
}

#[test]
fn loop_bounds_are_the_ones_the_certificate_names() {
    // The certificate's `rounds` for the intent body agree: priced as
    // before. They disagree: refused, never priced at the authored bound.
    let checked = Recorder::checking(&certificate(4)).unwrap();
    let rounds = checked.certified_rounds("intent:write").unwrap();
    assert_eq!(rounds, vec![4]);
    let looping = counting_loop(4);
    assert_eq!(
        effect_bound(&looping, &BTreeMap::new(), &BTreeMap::new(), &rounds).unwrap(),
        77
    );
    assert!(matches!(
        effect_bound(&looping, &BTreeMap::new(), &BTreeMap::new(), &[5]),
        Err(BoundError::Unsupported(_))
    ));
}

#[test]
fn a_loop_without_a_certified_bound_is_refused() {
    // flyingrobots/echo#1262: no certified round bound for the loop, so no
    // `U`; installation refuses the carried bound as `bound-mismatch`.
    assert!(matches!(
        effect_bound(&counting_loop(4), &BTreeMap::new(), &BTreeMap::new(), &[]),
        Err(BoundError::Unsupported(_))
    ));
}

fn list_of(max: u64) -> RuntimeType {
    RuntimeType::List {
        item: Some(Arc::new(U8)),
        max,
    }
}

fn empty_loop(iterable: Expr, bound: u64) -> EffectNode {
    EffectNode::For {
        binder: "i".into(),
        item: U8,
        iterable,
        bound,
        body: block(Vec::new()),
    }
}

#[test]
fn loop_bounds_are_compared_in_the_certificate_order_not_as_a_set() {
    // Two loops of 3 and 5 rounds. Certified in that order: priced (each
    // round 5 + its `null` 5 = 10; 30 + 50 + the result 5 = 85). Certified
    // swapped: refused (Baker Street finding 1 on #1301).
    let two = intent(vec![
        empty_loop(typed("xs", list_of(3)), 3),
        empty_loop(typed("ys", list_of(5)), 5),
    ]);
    let none = BTreeMap::new();
    assert_eq!(
        effect_bound(&two, &BTreeMap::new(), &none, &[3, 5]).unwrap(),
        85
    );
    assert!(matches!(
        effect_bound(&two, &BTreeMap::new(), &none, &[5, 3]),
        Err(BoundError::Unsupported(_))
    ));
}

#[test]
fn a_fold_in_a_loop_iterable_is_certified_before_the_loop() {
    // The judgment types the iterable before it records the loop's bound,
    // so a fold there comes first. Iterable: `fold([1u8], grow, 2)` with
    // `grow(s) = s`: the list literal 6 + (5 + 1) = 12, two rounds of 5 +
    // 5 + 0: 20; 32. Loop: three rounds of 5 + 5 = 30. Result 5. Total 67.
    let helpers = BTreeMap::from([(
        "grow".to_owned(),
        Helper {
            source_owned: true,
            fold_capability: true,
            params: vec![Parameter {
                id: "s".into(),
                ty: list_of(3),
            }],
            bindings: Vec::new(),
            result: Expr::local("s".into()),
            ty: list_of(3),
        },
    )]);
    let fold = Expr::Fold {
        initial: Box::new(Expr::List(vec![u8_const(1)])),
        step: "grow".into(),
        bound: 2,
        state: list_of(3),
    };
    let looping = intent(vec![empty_loop(fold, 3)]);
    let none = BTreeMap::new();
    assert_eq!(
        effect_bound(&looping, &helpers, &none, &[2, 3]).unwrap(),
        67
    );
    assert!(matches!(
        effect_bound(&looping, &helpers, &none, &[3, 2]),
        Err(BoundError::Unsupported(_))
    ));
}

const U64: RuntimeType = RuntimeType::Unsigned(u64::MAX);

fn u64_const(value: i128) -> Expr {
    Expr::Constant(Value::Integer(value), Some(8))
}

/// `n < 9u64`.
fn n_below_nine() -> Predicate {
    Predicate::Compare {
        op: Comparison::Less,
        left: typed("n", U64),
        right: u64_const(9),
    }
}

/// The compiler's `with_require_reason` delta over `link`: `let n: U64 =
/// 7u64;` then `require n < 9u64 else fx.SourceMissing<payload>`.
fn require_reason(payload: Vec<Expr>) -> EffectIntent {
    intent(vec![
        EffectNode::Let(bind("n", U64, u64_const(7))),
        EffectNode::Require {
            predicate: n_below_nine(),
            payload,
        },
    ])
}

/// `step(n: U64) -> U64 = if n < 9u64 then n else 0u64`.
fn step() -> BTreeMap<String, Helper> {
    BTreeMap::from([(
        "step".to_owned(),
        Helper {
            source_owned: true,
            fold_capability: true,
            params: vec![Parameter {
                id: "n".into(),
                ty: U64,
            }],
            bindings: Vec::new(),
            result: Expr::If(
                Box::new(n_below_nine()),
                Box::new(typed("n", U64)),
                Box::new(u64_const(0)),
            ),
            ty: U64,
        },
    )])
}

#[test]
fn a_require_reason_payload_is_priced() {
    // Amblicit `a448baf2` `a_require_reason_payload_is_priced`: the `let`
    // 5 + 8 = 13, the comparison 13 + 22 = 35 and the guard 6: 41, so the
    // compiler's `link` goes 2,674 -> 2,728 (+54). The reason `{ at: n, k:
    // 3u64 }` adds the local 0 and the constant 13: 2,741 (+13). This model
    // mirrors those increments, not the `link` total: with the body's
    // `null` result 5, 59 without the payload and 72 with it.
    assert_eq!(bound(&require_reason(Vec::new())).unwrap(), 59);
    assert_eq!(
        bound(&require_reason(vec![typed("n", U64), u64_const(3)])).unwrap(),
        72
    );
}

#[test]
fn a_fold_in_a_require_reason_is_priced_round_by_round() {
    // Amblicit `a448baf2`: `{ at: fold(0u64, step, 3u64) }` is 205, so
    // `link` is 2,728 + 205 = 2,933. The fold: the initial value 13, and
    // per round 5 + 5 + the body (predicate 35, selection 6, costliest arm
    // `0u64` 13: 54) = 64, three rounds 192: 205, the compiler's increment.
    // 59 + 205 = 264. The
    // reason's fold is certified after the predicate, so the certificate
    // names its 3 rounds; any other rounds are refused.
    let fold = Expr::Fold {
        initial: Box::new(u64_const(0)),
        step: "step".into(),
        bound: 3,
        state: U64,
    };
    let none = BTreeMap::new();
    let program = require_reason(vec![fold]);
    assert_eq!(effect_bound(&program, &step(), &none, &[3]).unwrap(), 264);
    assert!(matches!(
        effect_bound(&program, &step(), &none, &[]),
        Err(BoundError::Unsupported(_))
    ));
}

#[test]
fn an_attempt_failure_payload_is_priced_at_its_costliest_arm() {
    // Amblicit `a448baf2` `an_attempt_failure_payload_is_priced`: `{ at:
    // 4u64, k: 5u64 }` adds two constants, 13 + 13 = 26, to the attempt
    // (30 above). At most one arm runs: a second arm `{ k: 3u64 }` (13)
    // does not add. 30 + 26 = 56.
    let helpers = BTreeMap::from([(
        "double".to_owned(),
        Helper {
            source_owned: true,
            fold_capability: false,
            params: vec![Parameter {
                id: "x".into(),
                ty: U8,
            }],
            bindings: Vec::new(),
            result: add(typed("x", U8), typed("x", U8)),
            ty: U8,
        },
    )]);
    let attempt = |failures| {
        intent(vec![EffectNode::Attempt {
            binding: bind("y", U8, Expr::Call("double".into(), vec![u8_const(7)])),
            failures,
        }])
    };
    let none = BTreeMap::new();
    let bare = effect_bound(&attempt(vec![Vec::new()]), &helpers, &none, &[]).unwrap();
    assert_eq!(bare, 30);
    let priced = effect_bound(
        &attempt(vec![vec![u64_const(3)], vec![u64_const(4), u64_const(5)]]),
        &helpers,
        &none,
        &[],
    )
    .unwrap();
    assert_eq!(priced, bare + 26);
}

/// flyingrobots/echo#1312: a read whose failure arms build payloads adds,
/// after its own event, the costliest arm's payload fields, as the compiler
/// does for Amblicit #448 (`the_costliest_arm_payload_is_priced`: a payload
/// `{ k: 3u64 }` raises `U` by 13). A field may read the arm binder.
#[test]
fn a_read_adds_its_costliest_arm_payload() {
    let read = |arms: Vec<EffectArm>| {
        intent(vec![EffectNode::Effect {
            binding: bind(
                "atom",
                RuntimeType::Bytes { min: 0, max: 100 },
                typed("key", KEY),
            ),
            writes: false,
            arms,
        }])
    };
    let counted = || EffectArm {
        binder: "query".into(),
        binder_type: KEY,
        payload: vec![u64_const(3)],
    };
    // The bare read: 110 (above). The `3u64` constant: 5 + 8 = 13.
    assert_eq!(bound(&read(vec![counted()])).unwrap(), 110 + 13);
    // The binder itself is a local, no event; the costliest arm is charged.
    let echoed = EffectArm {
        binder: "query".into(),
        binder_type: KEY,
        payload: vec![typed("query", KEY)],
    };
    assert_eq!(bound(&read(vec![echoed, counted()])).unwrap(), 110 + 13);
}
