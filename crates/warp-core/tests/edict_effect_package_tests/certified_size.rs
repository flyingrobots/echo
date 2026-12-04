// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A program the typing certificate accepts is not refused or faulted later
//! by a smaller fixed limit (flyingrobots/echo#1243).
//!
//! The certificate is recorded and checked under `CERTIFIED_WORK` (C020 T6).
//! Preparation and evaluation then read the same certified program, so they
//! are bounded by the same budget: a list literal one item wider than the
//! old 65,536-node limit, in the intent body or in a helper, installs and
//! evaluates to its length.
use super::execution::host;
use super::*;
use warp_core::edict_pure::EvaluationLimits;
use warp_core::EchoOperationBudgetV1;

/// One item past the runtime's old node budget and scratch bound.
const WIDE: u64 = 65_537;

/// `core.list.length` of a literal holding `item` `WIDE` times. Each item is
/// a local read, so the literal is evaluated item by item and holds one
/// scratch slot per item, not folded to one constant.
fn wide_length(item: &V) -> V {
    let items = (0..WIDE).map(|_| item.clone()).collect();
    map([
        ("kind", text("call")),
        ("callee", text("core.list.length")),
        (
            "typeArgs",
            V::Array(vec![text(&format!("List<U32,max={WIDE}>"))]),
        ),
        (
            "args",
            V::Array(vec![map([
                ("kind", text("list")),
                ("values", V::Array(items)),
            ])]),
        ),
    ])
}

fn read(reference: &V) -> V {
    map([("kind", text("local")), ("ref", reference.clone())])
}

/// `compiled_core`, returning `U64` under the shared-read schedule (whose evaluator holds
/// scratch slots) and the list capability, with a Core
/// budget large enough for the wide literal.
fn wide_core() -> V {
    let mut core = compiled_core();
    set(
        &mut core,
        "types",
        map([("Result", map([("kind", text("U64"))]))]),
    );
    set(
        &mut core,
        "requiredCoreCapabilities",
        V::Array(vec![
            text("core.cost.shared-reads/v1"),
            text("core.list/v1"),
        ]),
    );
    let intent = value_field_mut(value_field_mut(&mut core, "intents"), "update@1");
    set(
        intent,
        "coreEvaluationBudget",
        map([
            ("maxSteps", V::Integer(1 << 40)),
            ("maxAllocatedBytes", V::Integer(1 << 40)),
            ("maxOutputBytes", V::Integer(65536)),
        ]),
    );
    core
}

fn evaluate(package: &V) -> Vec<u8> {
    let package = prepare(package).expect("the certified program installs");
    let program = package.program().as_effect_program().expect("effect");
    let (host, head, _) = host();
    let basis = host
        .echo_operation_evaluation_basis_v1(
            head,
            warp_core::EchoOperationApplicationBasisV1::new([6; 32], [7; 32]),
        )
        .expect("basis");
    let limits = EvaluationLimits {
        max_package_bytes: 1 << 30,
        max_input_bytes: 65536,
        max_steps: 1_048_576,
        max_allocated_bytes: 16 * 1024 * 1024,
        max_output_bytes: 65536,
    };
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(1_048_576, 4096, 0),
            limits,
        )
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("law");
    frame
        .evaluate_effect(program, &encoded(&V::Integer(0)), &[])
        .map(<[u8]>::to_vec)
        .expect("the certified program evaluates")
}

#[test]
fn a_certified_intent_body_wider_than_65536_nodes_installs_and_evaluates() {
    let mut core = wide_core();
    let V::Array(locals) = get(core_body_mut(&mut core), "locals") else {
        panic!("locals")
    };
    let argument = read(&locals[0]);
    set(core_body_mut(&mut core), "result", wide_length(&argument));
    let package = bound_compiler_package(
        &core,
        &compiled_target(&core),
        &compiled_exports(),
        "update@1",
    );
    assert_eq!(evaluate(&package), encoded(&V::Integer(i128::from(WIDE))));
}

#[test]
fn a_certified_helper_wider_than_65536_nodes_installs_and_evaluates() {
    let mut core = wide_core();
    let parameter = map([
        ("id", text("param.0")),
        ("type", text("U32")),
        ("alphaName", text("$param0")),
    ]);
    add(
        &mut core,
        "functions",
        map([(
            "wide",
            map([
                ("params", V::Array(vec![parameter.clone()])),
                ("returnType", text("U64")),
                (
                    "body",
                    map([
                        ("locals", V::Array(vec![])),
                        ("bindings", V::Array(vec![])),
                        ("result", wide_length(&read(&parameter))),
                    ]),
                ),
            ]),
        )]),
    );
    let V::Array(locals) = get(core_body_mut(&mut core), "locals") else {
        panic!("locals")
    };
    let argument = read(&locals[0]);
    set(
        core_body_mut(&mut core),
        "result",
        map([
            ("kind", text("call")),
            ("callee", text("app.wide")),
            ("args", V::Array(vec![argument])),
            ("typeArgs", V::Array(vec![])),
        ]),
    );
    let package = bound_compiler_package(
        &core,
        &compiled_target(&core),
        &compiled_exports(),
        "update@1",
    );
    assert_eq!(evaluate(&package), encoded(&V::Integer(i128::from(WIDE))));
}
