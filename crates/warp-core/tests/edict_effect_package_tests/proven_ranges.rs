// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Effect programs carry Edict's proven-range facts: the intent's input
//! constraints dominate its whole body, and an unsigned `let` carries its
//! proven ceiling to later nodes. A `require` guard proves nothing after it.
use super::execution::{host, limits};
use super::*;
use warp_core::edict_effects::EffectFrameError;
use warp_core::edict_pure::EvaluationError;
use warp_core::edict_read::ReadError;
use warp_core::EchoOperationBudgetV1;

const BYTES: &str = "Bytes<max=64>";

fn int(value: u64) -> V {
    map([
        ("kind", text("const")),
        (
            "value",
            map([
                ("kind", text("int")),
                ("width", text("U64")),
                ("value", V::Integer(i128::from(value))),
            ]),
        ),
    ])
}
pub(super) fn declared(id: &str, ty: &str) -> V {
    map([
        ("id", text(id)),
        ("type", text(ty)),
        ("alphaName", text(&format!("${}", id.replace('.', "")))),
    ])
}
fn input_ref() -> V {
    map([
        ("id", text("arg.0")),
        ("type", text("app.Input")),
        ("alphaName", text("$arg0")),
    ])
}
pub(super) fn local(reference: &V) -> V {
    map([("kind", text("local")), ("ref", reference.clone())])
}
pub(super) fn input(name: &str) -> V {
    map([
        ("kind", text("field")),
        ("base", local(&input_ref())),
        ("field", text(name)),
    ])
}
fn call(callee: &str, types: &[&str], args: Vec<V>) -> V {
    map([
        ("kind", text("call")),
        ("callee", text(callee)),
        (
            "typeArgs",
            V::Array(types.iter().map(|ty| text(ty)).collect()),
        ),
        ("args", V::Array(args)),
    ])
}
pub(super) fn len(bytes: V) -> V {
    call("core.bytes.length", &[BYTES], vec![bytes])
}
pub(super) fn prefix_is_utf8(bytes: &str, at: V) -> V {
    call(
        "core.bytes.isUtf8",
        &[BYTES],
        vec![call(
            "core.bytes.slice",
            &[BYTES],
            vec![input(bytes), int(0), at],
        )],
    )
}
fn add(left: V, right: V) -> V {
    call("core.integer.add", &["U64"], vec![left, right])
}
pub(super) fn at_most(left: V, right: V) -> V {
    map([
        ("kind", text("compare")),
        ("op", text("<=")),
        ("left", left),
        ("right", right),
    ])
}
pub(super) fn is_true(value: V) -> V {
    map([
        ("kind", text("compare")),
        ("op", text("==")),
        ("left", value),
        (
            "right",
            map([
                ("kind", text("const")),
                (
                    "value",
                    map([("kind", text("bool")), ("value", V::Bool(true))]),
                ),
            ]),
        ),
    ])
}
pub(super) fn all(values: Vec<V>) -> V {
    map([("kind", text("all")), ("values", V::Array(values))])
}

pub(super) enum Node {
    Let(V, V),
    Require(V),
    /// A `require` whose failure payload is the given record fields.
    RequireWith(V, V),
    /// A typed-failure `attempt`: binding, call and failure map. Its lowered
    /// pure binding carries the same map as `failureArms`.
    Attempt(V, V, V),
}

/// An effect program with no graph effects over
/// `{ text, other: Bytes<max=64>, at: U64 }`, returning a `Bool`.
pub(super) fn package(constraints: Vec<V>, nodes: Vec<Node>, result: V) -> V {
    package_editing(constraints, nodes, result, |_| {}, |_| {})
}

/// `package`, after `core` edits the Core before it is lowered and
/// `target` edits the selected lowered intent.
pub(super) fn package_editing(
    constraints: Vec<V>,
    nodes: Vec<Node>,
    result: V,
    core_edit: impl FnOnce(&mut V),
    target_edit: impl FnOnce(&mut V),
) -> V {
    package_importing(
        constraints,
        nodes,
        result,
        core_edit,
        target_edit,
        compiled_exports(),
    )
}

/// The empty lawpack exports, exporting `functions` as pure helpers.
pub(super) fn compiled_exports_with(functions: Vec<V>) -> V {
    let mut exports = compiled_exports();
    set(&mut exports, "pureFunctions", V::Array(functions));
    exports
}

/// `package_editing`, judged against `exports` as the lawpack exports.
pub(super) fn package_importing(
    constraints: Vec<V>,
    nodes: Vec<Node>,
    result: V,
    core_edit: impl FnOnce(&mut V),
    target_edit: impl FnOnce(&mut V),
    exports: V,
) -> V {
    let (core, target) = lowered(constraints, nodes, result, core_edit, target_edit);
    bound_compiler_package(&core, &target, &exports, "update@1")
}

/// The node budget the recording judgment spends on the effect program
/// `package` builds, refused attempts included.
pub(super) fn recording_cost(constraints: Vec<V>, nodes: Vec<Node>, result: V) -> usize {
    let (core, target) = lowered(constraints, nodes, result, |_| {}, |_| {});
    let compiled = encoded(&compiled_bundle(
        &core,
        &target,
        &compiled_exports(),
        "update@1",
    ));
    warp_core::edict_effects::typing_certificate_spend(&compiled)
        .expect("the program records a certificate")
}

/// The Core and lowered target `package_importing` binds.
fn lowered(
    constraints: Vec<V>,
    nodes: Vec<Node>,
    result: V,
    core_edit: impl FnOnce(&mut V),
    target_edit: impl FnOnce(&mut V),
) -> (V, V) {
    let mut core = compiled_core();
    set(
        &mut core,
        "types",
        map([
            (
                "Input",
                map([
                    ("kind", text("Record")),
                    (
                        "fields",
                        map([
                            ("at", text("U64")),
                            ("other", text(BYTES)),
                            ("text", text(BYTES)),
                        ]),
                    ),
                ]),
            ),
            ("Result", map([("kind", text("Bool"))])),
        ]),
    );
    let constraints = V::Array(
        constraints
            .into_iter()
            .enumerate()
            .map(|(index, predicate)| {
                map([
                    ("coordinate", text(&format!("app.update@1.where.{index}"))),
                    // The compiler marks each authored `where` conjunct.
                    ("source", text("where")),
                    ("predicate", predicate),
                ])
            })
            .collect(),
    );
    let intent = value_field_mut(value_field_mut(&mut core, "intents"), "update@1");
    set(intent, "input", text("app.Input"));
    set(intent, "inputConstraints", constraints);
    set(
        value_field_mut(intent, "coreEvaluationBudget"),
        "maxSteps",
        V::Integer(10_000),
    );
    let mut locals = vec![input_ref()];
    let mut core_nodes = Vec::new();
    let mut bindings = Vec::new();
    let mut requirements = Vec::new();
    let mut order = Vec::new();
    for (index, node) in nodes.into_iter().enumerate() {
        let node_payload = match &node {
            Node::RequireWith(_, payload) => Some(payload.clone()),
            _ => None,
        };
        match node {
            Node::Let(binding, value) => {
                locals.push(binding.clone());
                core_nodes.push(map([
                    ("kind", text("let")),
                    ("binding", binding.clone()),
                    ("value", value.clone()),
                ]));
                let id = format!("binding.{index}");
                bindings.push(map([
                    ("id", text(&id)),
                    ("binding", binding),
                    ("value", value),
                ]));
                order.push(text(&id));
            }
            Node::Attempt(binding, value, arms) => {
                locals.push(binding.clone());
                core_nodes.push(map([
                    ("kind", text("attempt")),
                    ("binding", binding.clone()),
                    ("value", value.clone()),
                    ("failureMap", arms.clone()),
                ]));
                let id = format!("binding.{index}");
                bindings.push(map([
                    ("id", text(&id)),
                    ("binding", binding),
                    ("value", value),
                    ("failureArms", arms),
                ]));
                order.push(text(&id));
            }
            Node::Require(predicate) | Node::RequireWith(predicate, _) => {
                let payload = match &node_payload {
                    Some(payload) => payload.clone(),
                    None => map([("at", input("at"))]),
                };
                let failure = map([
                    ("kind", text("terminal")),
                    (
                        "reason",
                        map([("reasonKind", text("app.BadOffset")), ("payload", payload)]),
                    ),
                ]);
                core_nodes.push(map([
                    ("kind", text("require")),
                    ("predicate", predicate.clone()),
                    ("onFailure", failure.clone()),
                ]));
                let id = format!("require.{index}");
                requirements.push(map([
                    ("id", text(&id)),
                    ("predicate", predicate),
                    ("onFailure", failure),
                ]));
                order.push(text(&id));
            }
        }
    }
    let body = core_body_mut(&mut core);
    set(body, "locals", V::Array(locals));
    set(body, "nodes", V::Array(core_nodes));
    set(body, "result", result);
    core_edit(&mut core);
    let mut target = compiled_target(&core);
    let selected = selected_target_mut(&mut target);
    set(selected, "pureBindings", V::Array(bindings));
    set(selected, "requirements", V::Array(requirements));
    set(selected, "executionOrder", V::Array(order));
    target_edit(selected);
    (core, target)
}

pub(super) fn ok_binding() -> V {
    declared("local.ok", "Bool")
}
pub(super) fn slice_program(constraints: Vec<V>, bytes: &str) -> V {
    package(
        constraints,
        vec![Node::Let(ok_binding(), prefix_is_utf8(bytes, input("at")))],
        local(&ok_binding()),
    )
}

/// `at <= len(text)` as an input constraint proves `slice(text, 0, at)`.
#[test]
fn an_input_constraint_proves_a_runtime_prefix_slice() {
    prepare(&slice_program(
        vec![at_most(input("at"), len(input("text")))],
        "text",
    ))
    .expect("the constraint dominates the slice");
}

/// With no constraint, the same slice has no range proof and is refused.
#[test]
fn a_runtime_slice_without_its_range_proof_is_refused() {
    refused(&slice_program(Vec::new(), "text"));
}

/// A bound against `len(other)` does not prove a slice of `text`.
#[test]
fn a_constraint_on_another_operand_proves_nothing() {
    refused(&slice_program(
        vec![at_most(input("at"), len(input("other")))],
        "text",
    ));
}

/// A `require` before a slice adds no fact; the same shape prepares once the
/// bound is an input constraint.
#[test]
fn a_require_guard_does_not_prove_later_nodes() {
    // Edict's totality rule: only input constraints and earlier conjuncts of
    // the same predicate are facts. A require refuses later work at runtime,
    // but the judgment does not assume it.
    let guarded = |constraints: Vec<V>| {
        package(
            constraints,
            vec![
                Node::Require(at_most(input("at"), len(input("text")))),
                Node::Let(ok_binding(), prefix_is_utf8("text", input("at"))),
            ],
            local(&ok_binding()),
        )
    };
    refused(&guarded(Vec::new()));
    // The same shape is accepted once the bound is an input constraint, so the
    // refusal above is about the missing fact, not the require-then-let shape.
    prepare(&guarded(vec![at_most(input("at"), len(input("text")))]))
        .expect("the constraint proves the slice after the require");
}

/// A `let` alias of the constrained term is a different term, so the slice
/// over the alias is refused.
#[test]
fn a_let_alias_does_not_carry_an_order_fact() {
    // Order facts name terms by canonical encoding: `at2` is a different term
    // from `input.at`, and let ceilings narrow additions only.
    let at2 = declared("local.at2", "U64");
    refused(&package(
        vec![at_most(input("at"), len(input("text")))],
        vec![
            Node::Let(at2.clone(), input("at")),
            Node::Let(ok_binding(), prefix_is_utf8("text", local(&at2))),
        ],
        local(&ok_binding()),
    ));
}

/// `at <= len(text)` proves `len(text) - at`; without it the subtraction is
/// refused.
#[test]
fn an_input_constraint_proves_a_runtime_subtraction() {
    let rest = declared("local.rest", "U64");
    let program = |constraints: Vec<V>| {
        package(
            constraints,
            vec![
                Node::Let(
                    rest.clone(),
                    call(
                        "core.integer.subtract",
                        &["U64"],
                        vec![len(input("text")), input("at")],
                    ),
                ),
                Node::Let(
                    ok_binding(),
                    // Reads `rest` without bounding anything.
                    is_true_value(at_most(local(&rest), local(&rest))),
                ),
            ],
            local(&ok_binding()),
        )
    };
    prepare(&program(vec![at_most(input("at"), len(input("text")))]))
        .expect("the constraint proves len(text) >= at");
    refused(&program(Vec::new()));
}

/// A count over text of at most 64 bytes is at most 64, and a `let` carries that
/// ceiling: the addend `u64::MAX - 64` fits and one more is refused.
#[test]
fn a_let_carries_its_proven_ceiling_to_later_additions() {
    let count = declared("local.count", "U64");
    let total = declared("local.total", "U64");
    let program = |addend: u64| {
        package(
            Vec::new(),
            vec![
                Node::Let(
                    count.clone(),
                    call(
                        "core.bytes.count",
                        &[BYTES],
                        vec![
                            input("text"),
                            map([
                                ("kind", text("const")),
                                (
                                    "value",
                                    map([
                                        ("kind", text("bytes")),
                                        ("value", V::Bytes(vec![b'\n'])),
                                    ]),
                                ),
                            ]),
                        ],
                    ),
                ),
                Node::Let(total.clone(), add(local(&count), int(addend))),
                Node::Let(
                    ok_binding(),
                    // Every local must be used; this reads `total` without
                    // bounding anything.
                    is_true_value(at_most(local(&total), local(&total))),
                ),
            ],
            local(&ok_binding()),
        )
    };
    prepare(&program(u64::MAX - 64)).expect("the count is at most 64");
    refused(&program(u64::MAX - 63));
}

/// `at <= 10` reaches an addition through a `let` of `input.at`: the addend
/// `u64::MAX - 10` fits and one more is refused.
#[test]
fn an_input_constraint_bounds_a_let_and_its_later_additions() {
    let at = declared("local.at", "U64");
    let total = declared("local.total", "U64");
    let program = |addend: u64| {
        package(
            vec![at_most(input("at"), int(10))],
            vec![
                Node::Let(at.clone(), input("at")),
                Node::Let(total.clone(), add(local(&at), int(addend))),
                Node::Let(
                    ok_binding(),
                    // Every local must be used; this reads `total` without
                    // bounding anything.
                    is_true_value(at_most(local(&total), local(&total))),
                ),
            ],
            local(&ok_binding()),
        )
    };
    prepare(&program(u64::MAX - 10)).expect("at is at most 10");
    refused(&program(u64::MAX - 9));
}

/// A Bool-valued `if` of a predicate, so tests can bind a predicate result.
fn is_true_value(predicate: V) -> V {
    map([
        ("kind", text("if")),
        ("predicate", predicate),
        (
            "then",
            map([
                ("kind", text("const")),
                (
                    "value",
                    map([("kind", text("bool")), ("value", V::Bool(true))]),
                ),
            ]),
        ),
        (
            "else",
            map([
                ("kind", text("const")),
                (
                    "value",
                    map([("kind", text("bool")), ("value", V::Bool(false))]),
                ),
            ]),
        ),
    ])
}

/// A character-boundary check (the shape a text editor needs before cutting
/// at a byte offset): one conjunction whose first conjunct proves the slice
/// in the second.
fn boundary_program() -> V {
    package(
        Vec::new(),
        vec![Node::Require(all(vec![
            at_most(input("at"), len(input("text"))),
            is_true(prefix_is_utf8("text", input("at"))),
        ]))],
        map([
            ("kind", text("const")),
            (
                "value",
                map([("kind", text("bool")), ("value", V::Bool(true))]),
            ),
        ]),
    )
}

/// The headline path: an input constraint, not a conjunction, proves the
/// slice in a `let`, and the program returns what the prefix check says.
fn constrained_program() -> V {
    package(
        vec![at_most(input("at"), len(input("text")))],
        vec![Node::Let(ok_binding(), prefix_is_utf8("text", input("at")))],
        local(&ok_binding()),
    )
}

/// Prepares `source` and evaluates it on the text `"hé"` at byte offset
/// `at`, with an empty `other`.
fn run(source: &V, at: u64) -> Result<Vec<u8>, EffectFrameError> {
    let package = prepare(source).expect("the program prepares");
    let program = package.program().as_effect_program().expect("effect");
    let (host, head, _) = host();
    let basis = host
        .echo_operation_evaluation_basis_v1(
            head,
            warp_core::EchoOperationApplicationBasisV1::new([6; 32], [7; 32]),
        )
        .expect("basis");
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            limits(),
        )
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("law");
    let request = encoded(&map([
        ("at", V::Integer(i128::from(at))),
        ("other", V::Bytes(Vec::new())),
        ("text", V::Bytes("hé".as_bytes().to_vec())),
    ]));
    frame
        .evaluate_effect(program, &request, &[])
        .map(<[u8]>::to_vec)
}

/// The constraint-proven program answers the prefix check at every in-range
/// offset, and the input constraint fails before any node runs at an
/// out-of-range offset.
#[test]
fn an_input_constraint_proves_a_slice_that_runs() {
    // "hé" is h, then é as two bytes: offsets 0, 1 and 3 are boundaries and
    // offset 2 is inside é, so the prefix check itself answers false there.
    for (at, answer) in [(0, true), (1, true), (2, false), (3, true)] {
        assert_eq!(
            run(&constrained_program(), at),
            Ok(encoded(&V::Bool(answer))),
            "offset {at}"
        );
    }
    // Past the end and at the U64 maximum the input constraint fails before
    // any node runs, so the slice is never attempted out of range.
    for at in [4, u64::MAX] {
        assert_eq!(
            run(&constrained_program(), at),
            Err(EffectFrameError::BoundedRead(ReadError::Evaluation(
                EvaluationError::InputConstraintFailed("app.update@1.where.0".to_owned())
            ))),
            "offset {at}"
        );
    }
}

/// Guards the unchanged conjunct rule, which this PR did not touch: the first
/// conjunct of one `all` proves the slice in the second at runtime.
#[test]
fn a_guarded_conjunction_runs_and_takes_the_authored_path_outside_boundaries() {
    let accepted = encoded(&V::Bool(true));
    // "hé" is h, then é as two bytes: offsets 0, 1 and 3 are boundaries.
    for at in [0, 1, 3] {
        assert_eq!(
            run(&boundary_program(), at),
            Ok(accepted.clone()),
            "offset {at}"
        );
    }
    // Inside é, past the end, and at the U64 maximum: the authored obstruction.
    for at in [2, 4, u64::MAX] {
        assert!(
            matches!(
                run(&boundary_program(), at),
                Err(EffectFrameError::AuthoredObstruction { ref reason_kind, .. })
                    if reason_kind == "app.BadOffset"
            ),
            "offset {at}"
        );
    }
}

/// The prefix check alone in a `require`, with no guarding conjunct, is
/// refused at preparation.
#[test]
fn the_same_check_outside_its_conjunction_is_refused_before_it_runs() {
    refused(&package(
        Vec::new(),
        vec![Node::Require(is_true(prefix_is_utf8("text", input("at"))))],
        map([
            ("kind", text("const")),
            (
                "value",
                map([("kind", text("bool")), ("value", V::Bool(true))]),
            ),
        ]),
    ));
}

/// `at == 10` and `10 == at` bound an addition over `input.at`, and so do the
/// strict and reversed forms of the same bound; a lower bound bounds nothing.
#[test]
fn an_equality_constraint_bounds_a_term_from_either_side() {
    let total = declared("local.total", "U64");
    let compare = |op: &str, left: V, right: V| {
        map([
            ("kind", text("compare")),
            ("op", text(op)),
            ("left", left),
            ("right", right),
        ])
    };
    let program = |constraint: V, addend: u64| {
        package(
            vec![constraint],
            vec![
                Node::Let(total.clone(), add(input("at"), int(addend))),
                Node::Let(
                    ok_binding(),
                    // Every local must be used; this reads `total` without
                    // bounding anything.
                    is_true_value(at_most(local(&total), local(&total))),
                ),
            ],
            local(&ok_binding()),
        )
    };
    // As native Target, `term <= c`, `term < c` (as c - 1), `term == c` and
    // the reversed forms `c >= term`, `c > term`, `c == term` bound an addition
    // (#960 item 2, #1010). Each of these says `at <= 10`.
    for constraint in [
        compare("==", input("at"), int(10)),
        compare("==", int(10), input("at")),
        compare("<", input("at"), int(11)),
        compare(">", int(11), input("at")),
        compare(">=", int(10), input("at")),
    ] {
        prepare(&program(constraint.clone(), u64::MAX - 10)).expect("at is at most 10");
        refused(&program(constraint, u64::MAX - 9));
    }
    // A lower bound leaves `at` at its full width, so even the smallest
    // overflowing addend is refused.
    refused(&program(compare("<=", int(0), input("at")), u64::MAX - 10));
}

/// A chain of `lets` unsigned additions over a count, whose sum is never
/// bounded by `constraints` input constraints over `at`, which no node reads.
fn unread_constraint_chain(constraints: u64, lets: usize) -> V {
    let mut nodes = Vec::new();
    let mut previous = call(
        "core.bytes.count",
        &[BYTES],
        vec![
            input("text"),
            map([
                ("kind", text("const")),
                (
                    "value",
                    map([("kind", text("bytes")), ("value", V::Bytes(vec![b'\n']))]),
                ),
            ]),
        ],
    );
    for index in 0..lets {
        let binding = declared(&format!("local.t{index}"), "U64");
        nodes.push(Node::Let(binding.clone(), add(previous, int(0))));
        previous = local(&binding);
    }
    nodes.push(Node::Let(
        ok_binding(),
        is_true_value(at_most(previous.clone(), previous)),
    ));
    package(
        (0..constraints)
            .map(|index| at_most(input("at"), int(10 + index)))
            .collect(),
        nodes,
        local(&ok_binding()),
    )
}

/// The longest chain that prepares, by bisection over `1..=4096`.
fn longest_accepted_chain(constraints: u64) -> usize {
    let (mut accepted, mut refused) = (1, 4097);
    prepare(&unread_constraint_chain(constraints, accepted)).expect("a one-let chain prepares");
    while refused - accepted > 1 {
        let middle = accepted + (refused - accepted) / 2;
        if prepare(&unread_constraint_chain(constraints, middle)).is_ok() {
            accepted = middle;
        } else {
            refused = middle;
        }
    }
    accepted
}

/// The facts are consulted only when the judgment without them refuses, so
/// constraints a body never needs cost only their own size. Before that
/// rule, one unread constraint cut the longest accepted chain from 1281
/// lets to 80, and sixteen cut it to 9; `main` accepted 1269 with sixteen.
#[test]
fn unread_input_constraints_leave_the_proof_budget_to_the_body() {
    let unconstrained = longest_accepted_chain(0);
    assert!(unconstrained > 1, "the bisection found a real limit");
    let constrained = longest_accepted_chain(16);
    assert!(
        constrained >= unconstrained - unconstrained / 16,
        "16 unread constraints cut the longest chain from {unconstrained} to {constrained}"
    );
}

/// A program whose only node requires `predicate`.
fn requiring(predicate: V) -> V {
    package(
        Vec::new(),
        vec![Node::Require(predicate)],
        map([
            ("kind", text("const")),
            (
                "value",
                map([("kind", text("bool")), ("value", V::Bool(true))]),
            ),
        ]),
    )
}

/// The largest `size` in `1..=limit` for which `program(size)` prepares, by
/// bisection.
fn largest_accepted(limit: usize, program: impl Fn(usize) -> V) -> usize {
    let (mut accepted, mut refused) = (1, limit + 1);
    prepare(&program(accepted)).expect("the smallest program prepares");
    while refused - accepted > 1 {
        let middle = accepted + (refused - accepted) / 2;
        if prepare(&program(middle)).is_ok() {
            accepted = middle;
        } else {
            refused = middle;
        }
    }
    accepted
}

/// `guards` conjuncts bounding `at`, which no addition reads.
fn unread_guards(guards: u64) -> Vec<V> {
    (0..guards)
        .map(|index| at_most(input("at"), int(10 + index)))
        .collect()
}

/// `size` conjuncts, each a sum that fits by its own literals, either after
/// or before 64 guards it never needs. As earlier conjuncts the guards are
/// facts, but a sum that fits without them must not pay to read them.
fn wide_sums(guards_first: bool, size: usize) -> V {
    let sum = at_most(add(int(1), int(1)), int(2));
    let sums = std::iter::repeat_n(sum, size);
    let conjuncts = if guards_first {
        unread_guards(64).into_iter().chain(sums).collect()
    } else {
        sums.chain(unread_guards(64)).collect()
    };
    requiring(all(conjuncts))
}

/// The same sums and guards in either order fit the same proof budget.
#[test]
fn unneeded_earlier_conjuncts_cost_a_later_sum_nothing() {
    let guards_after = largest_accepted(4096, |size| wide_sums(false, size));
    assert!(guards_after > 1, "the bisection found a real limit");
    let guards_first = largest_accepted(4096, |size| wide_sums(true, size));
    assert!(
        guards_first >= guards_after,
        "unneeded guards cut the conjunction from {guards_after} sums to {guards_first}"
    );
}

/// One conjunct that judges the sum `1 + 0` under `depth` negations, either
/// after or before one guard it never needs.
fn deep_sum(guard_first: bool, depth: usize) -> V {
    let mut sum = at_most(add(int(1), int(0)), int(1));
    for _ in 0..depth {
        sum = map([("kind", text("not")), ("value", sum)]);
    }
    let guard = at_most(input("at"), int(10));
    requiring(all(if guard_first {
        vec![guard, sum]
    } else {
        vec![sum, guard]
    }))
}

/// An unneeded earlier conjunct neither deepens nor enlarges the judgment
/// of a deeply nested sum.
#[test]
fn an_unneeded_earlier_conjunct_leaves_a_deep_sum_its_depth() {
    let guard_after = largest_accepted(90, |depth| deep_sum(false, depth));
    assert!(
        (2..90).contains(&guard_after),
        "the bisection found a real limit below 90: {guard_after}"
    );
    let guard_first = largest_accepted(90, |depth| deep_sum(true, depth));
    assert!(
        guard_first >= guard_after,
        "an unneeded guard cut the nesting from {guard_after} to {guard_first}"
    );
}

/// Input constraints are facts for every proof the judgment makes, not only
/// slices and arithmetic: `at < len(text)` proves the byte lookup
/// `text[at]`, which is refused without it.
#[test]
fn an_input_constraint_proves_a_byte_lookup() {
    let below = |left: V, right: V| {
        map([
            ("kind", text("compare")),
            ("op", text("<")),
            ("left", left),
            ("right", right),
        ])
    };
    let byte = || call("core.bytes.at", &[BYTES], vec![input("text"), input("at")]);
    let program = |constraints: Vec<V>| {
        package(
            constraints,
            vec![Node::Let(
                ok_binding(),
                is_true_value(at_most(byte(), byte())),
            )],
            local(&ok_binding()),
        )
    };
    prepare(&program(vec![below(input("at"), len(input("text")))]))
        .expect("the constraint proves at < len(text)");
    refused(&program(Vec::new()));
}

/// A nested sum whose inner addition overflows without the facts is still
/// judged with them: under `at <= 10`, `(at + 1) + (u64::MAX - 11)` fits
/// and `(at + 1) + (u64::MAX - 10)` does not.
#[test]
fn an_input_constraint_bounds_a_nested_sum() {
    let total = declared("local.total", "U64");
    let program = |addend: u64| {
        package(
            vec![at_most(input("at"), int(10))],
            vec![
                Node::Let(total.clone(), add(add(input("at"), int(1)), int(addend))),
                Node::Let(
                    ok_binding(),
                    is_true_value(at_most(local(&total), local(&total))),
                ),
            ],
            local(&ok_binding()),
        )
    };
    prepare(&program(u64::MAX - 11)).expect("at + 1 is at most 11");
    refused(&program(u64::MAX - 10));
}

fn branch(predicate: V, then: V, otherwise: V) -> V {
    map([
        ("kind", text("if")),
        ("predicate", predicate),
        ("then", then),
        ("else", otherwise),
    ])
}
fn truth(value: bool) -> V {
    map([
        ("kind", text("const")),
        (
            "value",
            map([("kind", text("bool")), ("value", V::Bool(value))]),
        ),
    ])
}

/// A program whose one `let` computes `value` as a `U64` and returns whether
/// it equals itself.
fn computing(value: V) -> V {
    let n = declared("local.n", "U64");
    package(
        Vec::new(),
        vec![
            Node::Let(n.clone(), value),
            Node::Let(ok_binding(), is_true_value(at_most(local(&n), local(&n)))),
        ],
        local(&ok_binding()),
    )
}

/// As in Edict, an `if` predicate is a fact inside its `then` arm:
/// `if at <= 2 then at + 1 else at` is the Core of Jedit's
/// `intent-guarded-add.edict`. The `else` arm gains nothing.
#[test]
fn a_branch_predicate_bounds_an_addition_in_its_then_arm() {
    let bound = || at_most(input("at"), int(2));
    let incremented = || add(input("at"), int(1));
    prepare(&computing(branch(bound(), incremented(), input("at"))))
        .expect("at <= 2 bounds at + 1 in the then arm");
    refused(&computing(branch(bound(), input("at"), incremented())));
}

/// `if at <= len(text) then len(text) - at else 0` proves the subtraction in
/// its `then` arm only, and a bound on another operand proves nothing.
#[test]
fn a_branch_predicate_orders_a_subtraction_in_its_then_arm() {
    let rest = || {
        call(
            "core.integer.subtract",
            &["U64"],
            vec![len(input("text")), input("at")],
        )
    };
    prepare(&computing(branch(
        at_most(input("at"), len(input("text"))),
        rest(),
        int(0),
    )))
    .expect("at <= len(text) orders the subtraction in the then arm");
    refused(&computing(branch(
        at_most(input("at"), len(input("text"))),
        int(0),
        rest(),
    )));
    refused(&computing(branch(
        at_most(input("at"), len(input("other"))),
        rest(),
        int(0),
    )));
}

/// `size` sums that fit by their own literals, judged in an inner `if`
/// predicate that sits in the `then` arm of 64 bounds on `at` it never needs,
/// or in the `else` arm, where those bounds are not facts.
fn sums_under_a_branch(guarded: bool, size: usize) -> (Vec<V>, Vec<Node>, V) {
    let sums = branch(
        all(std::iter::repeat_n(at_most(add(int(1), int(1)), int(2)), size).collect()),
        truth(true),
        truth(false),
    );
    let guards = all(unread_guards(64));
    let value = if guarded {
        branch(guards, sums, truth(false))
    } else {
        branch(guards, truth(false), sums)
    };
    (
        Vec::new(),
        vec![Node::Let(ok_binding(), value)],
        local(&ok_binding()),
    )
}

/// A sum that fits without the branch facts never reads them, so each sum
/// costs the recording judgment the same in either arm.
#[test]
fn unneeded_branch_facts_cost_a_sum_nothing() {
    let per_sum = |guarded| {
        let cost = |size| {
            let (constraints, nodes, result) = sums_under_a_branch(guarded, size);
            recording_cost(constraints, nodes, result)
        };
        cost(65) - cost(64)
    };
    let outside = per_sum(false);
    assert!(outside > 0, "a sum costs something");
    assert_eq!(per_sum(true), outside, "unneeded branch facts cost a sum");
}

/// The sum `1 + 0` under `depth` negations, in the `then` arm of an unneeded
/// bound on `at` or in its `else` arm. The bound sits under 20 single-conjunct
/// `all`s, so reading it from the sum would reach past the depth ceiling long
/// before the sum itself does.
fn deep_sum_under_a_branch(guarded: bool, depth: usize) -> V {
    let mut sum = at_most(add(int(1), int(0)), int(1));
    for _ in 0..depth {
        sum = map([("kind", text("not")), ("value", sum)]);
    }
    let sum = branch(sum, truth(true), truth(false));
    let mut guard = at_most(input("at"), int(10));
    for _ in 0..20 {
        guard = all(vec![guard]);
    }
    let value = if guarded {
        branch(guard, sum, truth(false))
    } else {
        branch(guard, truth(false), sum)
    };
    package(
        Vec::new(),
        vec![Node::Let(ok_binding(), value)],
        local(&ok_binding()),
    )
}

/// An unneeded branch fact neither deepens nor enlarges the judgment of a
/// deeply nested sum.
#[test]
fn an_unneeded_branch_fact_leaves_a_deep_sum_its_depth() {
    let outside = largest_accepted(90, |depth| deep_sum_under_a_branch(false, depth));
    assert!(
        (2..90).contains(&outside),
        "the bisection found a real limit below 90: {outside}"
    );
    let inside = largest_accepted(90, |depth| deep_sum_under_a_branch(true, depth));
    assert_eq!(inside, outside, "an unneeded branch fact changed the depth");
}

/// `size` lets `at + 1`, each needing the input constraint `at <= 10`, inside
/// the `then` arm of `at != 5`, which bounds nothing, or inside its `else` arm.
fn constrained_sums_under_a_branch(guarded: bool, size: usize) -> (Vec<V>, Vec<Node>, V) {
    let mut nodes = Vec::new();
    for index in 0..size {
        let binding = declared(&format!("local.s{index}"), "U64");
        let sum = add(input("at"), int(1));
        let unrelated = map([
            ("kind", text("compare")),
            ("op", text("!=")),
            ("left", input("at")),
            ("right", int(5)),
        ]);
        let value = if guarded {
            branch(unrelated, sum, int(0))
        } else {
            branch(unrelated, int(0), sum)
        };
        nodes.push(Node::Let(binding, value));
    }
    nodes.push(Node::Let(ok_binding(), truth(true)));
    (
        vec![at_most(input("at"), int(10))],
        nodes,
        local(&ok_binding()),
    )
}

/// A node judged again with the input constraints never pays for branch
/// facts first: the sums need the constraint `at <= 10`, never the branch
/// fact `at != 5`, so a sum in the `then` arm costs what the same sum costs
/// in the `else` arm, less the judgment of the `0` there. Both arms are judged `then` first,
/// so the refused fact-free attempt reaches an `else` sum only after it has
/// judged the `then` arm's `0`, and a `then` sum before the `else` arm's.
#[test]
fn constraint_proven_sums_pay_nothing_for_branch_facts() {
    let per_sum = |guarded| {
        let cost = |size| {
            let (constraints, nodes, result) = constrained_sums_under_a_branch(guarded, size);
            recording_cost(constraints, nodes, result)
        };
        cost(65) - cost(64)
    };
    let zero = {
        let types = V::Map(Vec::new());
        let mut parser = warp_core::edict_pure::syntax::Parser {
            types: &types,
            coordinate: "app",
            remaining: 64,
            certified: None,
        };
        // The judgment spends a `U64` literal's node and its width.
        parser.enter(0).expect("the literal's node");
        parser.ty("U64", 0).expect("the literal's width");
        64 - parser.remaining
    };
    let outside = per_sum(false);
    assert!(zero > 0, "a literal costs something");
    assert_eq!(
        per_sum(true) + zero,
        outside,
        "branch facts changed what a constraint-proven sum costs"
    );
}

/// The last attempt keeps the input constraints: under `at <= 10`,
/// `if len(text) <= 5 then at + len(text) else 0` needs both the constraint
/// and the branch fact, and is refused without either.
#[test]
fn a_branch_fact_combines_with_an_input_constraint() {
    let program = |constraints: Vec<V>, predicate: V| {
        package(
            constraints,
            vec![
                Node::Let(
                    declared("local.n", "U64"),
                    branch(predicate, add(input("at"), len(input("text"))), int(0)),
                ),
                Node::Let(ok_binding(), truth(true)),
            ],
            local(&ok_binding()),
        )
    };
    let short = || at_most(len(input("text")), int(5));
    let bounded = || vec![at_most(input("at"), int(10))];
    prepare(&program(bounded(), short())).expect("the constraint and the branch fact");
    refused(&program(Vec::new(), short()));
    refused(&program(bounded(), at_most(len(input("other")), int(5))));
}

/// The last attempt keeps carried `let` ceilings: a newline count of text of
/// at most 64 bytes carries the ceiling 64, and under `at <= u64::MAX - 64`
/// the sum `count + at` fits. One more in the bound is refused.
#[test]
fn a_branch_fact_combines_with_a_carried_ceiling() {
    let count = declared("local.count", "U64");
    let program = |bound: u64| {
        package(
            Vec::new(),
            vec![
                Node::Let(
                    count.clone(),
                    call(
                        "core.bytes.count",
                        &[BYTES],
                        vec![
                            input("text"),
                            map([
                                ("kind", text("const")),
                                (
                                    "value",
                                    map([
                                        ("kind", text("bytes")),
                                        ("value", V::Bytes(vec![b'\n'])),
                                    ]),
                                ),
                            ]),
                        ],
                    ),
                ),
                Node::Let(
                    declared("local.n", "U64"),
                    branch(
                        at_most(input("at"), int(bound)),
                        add(local(&count), input("at")),
                        int(0),
                    ),
                ),
                Node::Let(ok_binding(), truth(true)),
            ],
            local(&ok_binding()),
        )
    };
    prepare(&program(u64::MAX - 64)).expect("the ceiling and the branch fact");
    refused(&program(u64::MAX - 63));
}

/// `if at <= len(text) then isUtf8(slice(text, 0, at)) else false` proves its
/// slice from the branch fact; the same slice in the `else` arm is refused.
#[test]
fn a_branch_predicate_proves_a_slice_in_its_then_arm() {
    let program = |then_arm: bool| {
        let bound = at_most(input("at"), len(input("text")));
        let checked = prefix_is_utf8("text", input("at"));
        package(
            Vec::new(),
            vec![Node::Let(
                ok_binding(),
                if then_arm {
                    branch(bound, checked, truth(false))
                } else {
                    branch(bound, truth(false), checked)
                },
            )],
            local(&ok_binding()),
        )
    };
    prepare(&program(true)).expect("the branch fact proves the slice");
    refused(&program(false));
}
