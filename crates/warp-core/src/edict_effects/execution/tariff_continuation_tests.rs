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
//! meter, so it asserts only what the continuation adds.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::tariff_continuation::{AtomPeek, Continuation};
use super::{Binding, Instruction};
use crate::edict_pure::{
    evaluate::Meter,
    model::{Comparison, Expr, Predicate, RuntimeType},
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

/// Delivers `bytes` for any address but `missing`, which delivers nothing.
struct Atoms {
    bytes: Vec<u8>,
}

impl AtomPeek for Atoms {
    fn peek_atom(&self, address: &Value, _max_bytes: u64) -> Option<Vec<u8>> {
        (*address != Value::Text("missing".into())).then(|| self.bytes.clone())
    }
}

fn meter() -> Meter {
    Meter::new(EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    })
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
    let atoms = Atoms { bytes: vec![0; 8] };
    let mut continuation = Continuation::new(&helpers, locals, "failed", meter(), &atoms);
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
