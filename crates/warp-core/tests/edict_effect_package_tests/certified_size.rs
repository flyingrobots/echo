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
    length_of(item, WIDE)
}

/// `core.list.length` of a literal holding `item` `width` times.
fn length_of(item: &V, width: u64) -> V {
    let items = (0..width).map(|_| item.clone()).collect();
    map([
        ("kind", text("call")),
        ("callee", text("core.list.length")),
        (
            "typeArgs",
            V::Array(vec![text(&format!("List<U32,max={width}>"))]),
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

/// The installation check's cost on `core`'s `update@1`: the work (one
/// unit per certificate entry and comparison) and the node budget spent,
/// the judgment's plus the reading of declared names, by Echo's linear check
/// (`instruction_relation::check`) of the certificate the lowerer's judgment
/// records for it.
fn check_work(core: &V) -> (u64, u64) {
    use warp_core::edict_pure::instruction_relation;
    let target = compiled_target(core);
    let exports = compiled_exports();
    let compiled = encoded(&compiled_bundle(core, &target, &exports, "update@1"));
    let certificate = warp_core::edict_effects::typing_certificate(&compiled).expect("certified");
    instruction_relation::check(
        core,
        "update@1",
        get(get(&target, "intents"), "update@1"),
        &exports,
        &std::collections::BTreeMap::new(),
        &certificate,
    )
    .map(|checked| {
        let nodes = checked.nodes + checked.declared_nodes;
        (checked.work, nodes as u64)
    })
    .expect("the recorded certificate checks")
}

/// Asserts that check costs measured at sizes `n`, `2n` and `4n` are
/// linear: the work grows by an exactly doubled step (affine, so doubling
/// the size doubles the work), and the judgment's node spend grows by no
/// more than a doubled step.
fn assert_linear(what: &str, costs: [(u64, u64); 3]) {
    let [one, two, four] = costs.map(|cost| cost.0);
    assert!(one < two && two < four, "{what} work: {one} {two} {four}");
    assert_eq!(
        four - two,
        2 * (two - one),
        "{what} work: {one} {two} {four}"
    );
    let [one, two, four] = costs.map(|cost| cost.1);
    assert!(
        one <= two && two <= four && four - two <= 2 * (two - one),
        "{what} nodes: {one} {two} {four}"
    );
}

/// `wide_core` whose intent returns the length of a `width`-item literal.
fn program_of_width(width: u64) -> V {
    let mut core = wide_core();
    let V::Array(locals) = get(core_body_mut(&mut core), "locals") else {
        panic!("locals")
    };
    let argument = read(&locals[0]);
    set(
        core_body_mut(&mut core),
        "result",
        length_of(&argument, width),
    );
    core
}

/// `wide_core` declaring `depth` named records, each with two fields of
/// the previous one: fully expanded, the last has 2^depth leaves.
fn program_with_type_chain(depth: usize) -> V {
    chain_named(depth, |at| at)
}

/// [`program_with_type_chain`] with the links named in reverse, so each
/// name reads one that comes after it in the module's key order.
fn program_with_reversed_type_chain(depth: usize) -> V {
    chain_named(depth, |at| depth - at)
}

fn chain_named(depth: usize, number: impl Fn(usize) -> usize) -> V {
    let mut core = program_of_width(1);
    let mut types = vec![
        ("Result".to_owned(), map([("kind", text("U64"))])),
        (
            format!("Tier{:02}", number(0)),
            map([("kind", text("U32"))]),
        ),
    ];
    for at in 1..=depth {
        let previous = text(&format!("app.Tier{:02}", number(at - 1)));
        types.push((
            format!("Tier{:02}", number(at)),
            map([
                ("kind", text("Record")),
                (
                    "fields",
                    map([("left", previous.clone()), ("right", previous)]),
                ),
            ]),
        ));
    }
    // Canonical CBOR key order: shorter keys first, then bytewise.
    types.sort_by(|(a, _), (b, _)| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    set(
        &mut core,
        "types",
        V::Map(types.into_iter().map(|(k, v)| (text(&k), v)).collect()),
    );
    core
}

/// The installation check is linear in the package (C020 T6, #1239): a
/// program twice as wide adds exactly twice the work.
#[test]
fn installation_check_work_is_linear_in_program_width() {
    assert_linear(
        "width",
        [1024, 2048, 4096].map(|width| check_work(&program_of_width(width))),
    );
}

/// A type chain whose full expansion doubles at each link costs check work
/// linear in its length, not in its expansion (C020 T6, #1239).
#[test]
fn a_doubling_type_chain_costs_linear_check_work() {
    assert_linear(
        "chain",
        [4, 8, 16].map(|depth| check_work(&program_with_type_chain(depth))),
    );
}

/// The node budget the lowerer's recording pass spends certifying
/// `core`'s `update@1` (`instruction_relation::certify_spending` under
/// `CERTIFIED_WORK`, as `typing_certificate` records it).
fn certify_spend(core: &V) -> u64 {
    use warp_core::edict_pure::{instruction_relation, model::CERTIFIED_WORK};
    let target = compiled_target(core);
    let exports = compiled_exports();
    let (_, spent) = instruction_relation::certify_spending(
        core,
        "update@1",
        get(get(&target, "intents"), "update@1"),
        &exports,
        &std::collections::BTreeMap::new(),
        CERTIFIED_WORK,
    )
    .expect("certified");
    spent as u64
}

/// Recording a typing certificate types each declared name once
/// (flyingrobots/echo#1305): a doubling record chain of depth 32, whose
/// full expansion has 2^32 leaves, is certified and Echo's check accepts
/// it, and the recording spend for depths 8, 16 and 32 grows by no more
/// than a doubled step. Named in reverse, so names are read before their
/// turn, it is certified too.
#[test]
fn a_doubling_type_chain_of_depth_32_is_certified_and_checked() {
    for deep in [
        program_with_type_chain(32),
        program_with_reversed_type_chain(32),
    ] {
        let (work, _) = check_work(&deep);
        assert!(work > 0);
    }
    let [one, two, four] = [8, 16, 32].map(|depth| certify_spend(&program_with_type_chain(depth)));
    assert!(
        one <= two && two <= four && four - two <= 2 * (two - one),
        "recording spend: {one} {two} {four}"
    );
}

/// Whether the lowerer certifies `core`'s `update@1` and Echo's check
/// accepts it: `Some(true)` both, `None` recording refuses.
fn certified_and_checked(core: &V) -> Option<bool> {
    use warp_core::edict_pure::instruction_relation;
    let target = compiled_target(core);
    let exports = compiled_exports();
    let compiled = encoded(&compiled_bundle(core, &target, &exports, "update@1"));
    let certificate = warp_core::edict_effects::typing_certificate(&compiled).ok()?;
    Some(
        instruction_relation::check(
            core,
            "update@1",
            get(get(&target, "intents"), "update@1"),
            &exports,
            &std::collections::BTreeMap::new(),
            &certificate,
        )
        .is_ok(),
    )
}

/// A declared type nests at most `MAX_DEPTH` + 1 = 65 levels in either
/// name order (#1309 safety review finding 1): a chain of 63 links (64
/// levels) is certified and checked; chains of 65, 131 and 200 links are
/// refused when recorded, never certified for the checker to reject.
#[test]
fn a_declared_chain_past_the_nesting_limit_is_refused_in_either_order() {
    for chain in [program_with_type_chain, program_with_reversed_type_chain] {
        assert_eq!(certified_and_checked(&chain(63)), Some(true));
        for depth in [65, 131, 200] {
            assert_eq!(certified_and_checked(&chain(depth)), None, "{depth}");
        }
    }
}
