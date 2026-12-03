// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! echo#1124 measurement harness.
//!
//! Runs an exact ReplaceRange executable operation package over jedit's
//! schema-2 runtime cases on Echo's public `EffectPackageHost` (package
//! admission, invocation admission, recording frame, metered shared-read
//! evaluation), twice per case:
//!
//! - under today's frame ceilings (1,048,576 steps, 16 MiB allocation), to
//!   see whether the case fits them;
//! - under the package's own static bound, with the frame ceilings lifted by
//!   the `measurement_ceilings` feature, so the case runs to completion and
//!   its whole charge is attributed by `cost_profile`.
//!
//! Usage: `replace-range-cost <package.cbor> <cases.json> <out.json> <bound steps> <bound bytes>`.
//! The output holds, per case, the outcome under each budget, the total
//! charge, the charge per scope (helper call, fold, effect instruction), the
//! proposed effects in canonical order, and whether Echo derives a patch from
//! them.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use serde_json::{json, Value as Json};
use std::fs;
use warp_core::edict_effects::TypedNodeRead;
use warp_core::edict_pure::{cost_profile, EvaluationLimits};
use warp_core::{
    make_head_id, AtomPayload, AttachmentValue, EchoOperationAdmissionPolicy,
    EchoOperationApplicationBasisV1, EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy,
    EdgeId, EdgeRecord, EffectPackageHost, EngineBuilder, GraphStore, InboxPolicy, NodeId, NodeKey,
    NodeRecord, PlaybackMode, TypeId, WarpId, WorldlineId, WorldlineRuntime, WorldlineState,
    WriterHead, WriterHeadKey,
};

const OPERATION: &str = "jedit.text.replace_range@2.replaceRange";
const AUTHORITY: &[u8] = b"jedit.text.authority/v2";
const AUTHORITY_GRANT: [u8; 32] = [9; 32];
/// The admission policy's ceiling, as jedit's row runner sets it.
const REFERENCE_STEPS: u64 = 9_007_199_254_740_991;
const READ_WRITE: u64 = 4_194_304;
/// Today's effect frame ceilings (`frame.rs`, `EFFECT_READ_STORAGE_CEILING_V1`).
const TODAY_STEPS: u64 = 1_048_576;
const TODAY_ALLOCATION: u64 = 16_777_216;

fn hash(domain: &[u8], data: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(data.len() as u64).to_le_bytes());
    hasher.update(data);
    hasher.finalize().into()
}

fn id(text: &str) -> [u8; 32] {
    hex::decode(text)
        .expect("id hex")
        .try_into()
        .expect("32-byte id")
}

fn field<'a>(value: &'a Json, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("case field {key}"))
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (text(key), value))
            .collect(),
    )
}

/// The authored intent's canonical input, as jedit's row runner encodes it.
fn input(fields: &Json) -> Vec<u8> {
    // The case carries the exact canonical input, with Jim's edit schedule (jedit#432).
    if let Some(encoded) = fields["inputHex"].as_str() {
        let bytes = hex::decode(encoded).expect("input hex");
        let value = echo_edict_canonical::decode_canonical_cbor_v1(&bytes).expect("canonical input");
        assert_eq!(echo_edict_canonical::encode_canonical_cbor_v1(&value).expect("input"), bytes, "input is canonical");
        return bytes;
    }
    let string = |key: &str| fields[key].as_str().expect("input field").to_owned();
    let integer = |key: &str| Value::Integer(string(key).parse::<u64>().expect("u64").into());
    encode(&Value::Map(vec![
        (text("warpId"), Value::Bytes(id(&string("warpId")).to_vec())),
        (
            text("bufferId"),
            Value::Bytes(id(&string("bufferId")).to_vec()),
        ),
        (
            text("basisHeadId"),
            Value::Bytes(id(&string("basisHeadId")).to_vec()),
        ),
        (text("startByte"), integer("startByte")),
        (text("endByte"), integer("endByte")),
        (
            text("replacement"),
            Value::Bytes(hex::decode(string("replacementHex")).expect("replacement hex")),
        ),
    ]))
    .expect("canonical input")
}

struct Graph {
    warp: WarpId,
    root: NodeId,
    store: GraphStore,
    nodes: Vec<(NodeId, TypeId)>,
}

fn graph(case: &Json, root: NodeId) -> Graph {
    let graph = &case["graph"];
    let warp = WarpId(id(field(graph, "warpId")));
    let mut store = GraphStore::new(warp);
    let mut nodes = Vec::new();
    for node in graph["nodes"].as_array().expect("nodes") {
        let node_id = NodeId(id(field(node, "id")));
        let ty = TypeId(id(field(node, "nodeType")));
        nodes.push((node_id, ty));
        store.insert_node(node_id, NodeRecord { ty });
        store.set_node_attachment(
            node_id,
            Some(AttachmentValue::Atom(AtomPayload {
                type_id: TypeId(id(field(node, "atomType"))),
                bytes: hex::decode(field(node, "atomHex"))
                    .expect("atom hex")
                    .into(),
            })),
        );
    }
    for record in graph["edges"].as_array().expect("edges") {
        let from = NodeId(id(field(record, "from")));
        store.insert_edge(
            from,
            EdgeRecord {
                id: EdgeId(id(field(record, "id"))),
                from,
                to: NodeId(id(field(record, "to"))),
                ty: TypeId(id(field(record, "edgeType"))),
            },
        );
    }
    Graph {
        warp,
        root,
        store,
        nodes,
    }
}

fn host(graph: &Graph) -> (EffectPackageHost, WriterHeadKey) {
    let state =
        WorldlineState::from_root_store(graph.store.clone(), graph.root).expect("case state");
    let head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x6a; 32]),
        head_id: make_head_id("echo-1124-replace-range-cost"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(head.worldline_id, state)
        .expect("worldline");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .expect("writer head");
    let engine = EngineBuilder::new(graph.store.clone(), graph.root).build();
    (EffectPackageHost::new(runtime, engine).expect("host"), head)
}

struct Budget {
    steps: u64,
    allocation: u64,
}

/// One admitted invocation of the package over the case graph, evaluated in a
/// recording frame under `budget`.
fn run(
    package: &[u8],
    graph: &Graph,
    input: &[u8],
    edge_types: &[TypeId],
    budget: &Budget,
) -> Json {
    let pin = hash(b"echo:operation-package:v1\0", package);
    let (mut host, head) = host(graph);
    let authority = hash(b"echo:operation-profile:v1\0", AUTHORITY);
    let policy = EchoOperationAdmissionPolicy::exact(
        pin,
        OPERATION,
        authority,
        EchoOperationBudgetV1::new(REFERENCE_STEPS, READ_WRITE, READ_WRITE),
    );
    let admitted = host
        .admit_echo_operation_package(&policy, package.to_vec())
        .expect("the exact policy admits the package");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installation");
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let application = EchoOperationApplicationBasisV1::new(
        hash(
            b"echo:operation-profile:v1\0",
            b"echo.operation.basis.edict-effect/v1",
        ),
        hash(b"echo:operation-edict-effect-basis:v1\0", input),
    );
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application)
        .expect("evaluation basis");
    let delegated = EchoOperationBudgetV1::new(budget.steps, READ_WRITE, READ_WRITE);
    let app = parent.application_basis();
    let invocation = encode(&map([
        ("schema", text("echo.operation-invocation/v1")),
        ("kind", text("edict-effect-program/v1")),
        (
            "package_id",
            Value::Bytes(installed.package_identity().to_vec()),
        ),
        (
            "operation_coordinate",
            text(installed.operation_coordinate()),
        ),
        (
            "authority_grant_identity",
            Value::Bytes(AUTHORITY_GRANT.to_vec()),
        ),
        (
            "delegated_budget",
            map([
                ("steps", Value::Integer(budget.steps.into())),
                ("read_bytes", Value::Integer(READ_WRITE.into())),
                ("write_bytes", Value::Integer(READ_WRITE.into())),
            ]),
        ),
        ("application_input_bytes", Value::Bytes(input.to_vec())),
        (
            "evaluation_basis",
            map([
                (
                    "worldline_id",
                    Value::Bytes(head.worldline_id.as_bytes().to_vec()),
                ),
                ("head_id", Value::Bytes(head.head_id.as_bytes().to_vec())),
                (
                    "worldline_tick",
                    Value::Integer(i128::from(parent.worldline_tick().as_u64())),
                ),
                ("commit_global_tick", Value::Null),
                ("state_root", Value::Bytes(parent.state_root().to_vec())),
                ("commit_id", Value::Bytes(parent.commit_id().to_vec())),
                (
                    "application_basis_schema_identity",
                    Value::Bytes(app.schema_identity().to_vec()),
                ),
                (
                    "application_basis_value_identity",
                    Value::Bytes(app.value_identity().to_vec()),
                ),
            ]),
        ),
    ]))
    .expect("canonical invocation");
    let admitted_invocation = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(authority, AUTHORITY_GRANT, delegated),
            &invocation,
        )
        .expect("invocation admission");
    let limits = EvaluationLimits {
        max_package_bytes: 4_194_304,
        max_input_bytes: 65_536,
        max_steps: budget.steps,
        max_allocated_bytes: budget.allocation,
        max_output_bytes: 4096,
    };
    // The aperture is every node of the case graph, each under its own type,
    // so a read the program makes is never refused for the harness's sake.
    let reads: Vec<TypedNodeRead> = graph
        .nodes
        .iter()
        .map(|(node, ty)| TypedNodeRead {
            node: NodeKey {
                warp_id: graph.warp,
                local_id: *node,
            },
            absent_node_type: *ty,
        })
        .collect();
    let (outcome, consumed, allocated, profile, completed) = {
        let mut frame = host
            .effect_evaluation_frame_v1(parent, edge_types, 64, delegated, limits)
            .expect("frame")
            .with_footprint_law(program.footprint_law().clone())
            .expect("footprint law");
        let _ = cost_profile::take((0, 0));
        let outcome = frame
            .evaluate_effect(&program, input, &reads)
            .map(<[u8]>::to_vec);
        let consumed = frame.consumed();
        let allocated = frame.allocated_bytes();
        let profile = cost_profile::take((consumed.steps(), allocated));
        let completed = outcome
            .is_ok()
            .then(|| frame.into_effect_evaluation(1 << 20).expect("completed evidence"));
        (outcome, consumed, allocated, profile, completed)
    };
    // The proposed effects in Echo's canonical order (the order the program
    // emits them in is not observable: derivation sorts them), and whether
    // Echo derives a patch from them, with its operation count.
    let mut effects: Vec<String> = completed
        .as_ref()
        .map(|completed| completed.mutations().iter().map(|m| format!("{m:?}")).collect())
        .unwrap_or_default();
    effects.sort();
    let derived = completed.map(|completed| {
        match host.derive_echo_operation_effects(&admitted_invocation, completed) {
            Ok(derived) => json!({ "operations": derived.patch().ops().len() }),
            Err(error) => json!({ "refused": format!("{error:?}") }),
        }
    });
    let scopes: serde_json::Map<String, Json> = profile
        .into_iter()
        .map(|(label, charge)| {
            (
                label,
                json!({
                    "count": charge.count,
                    "inclusiveSteps": charge.inclusive_steps,
                    "inclusiveBytes": charge.inclusive_bytes,
                    "selfSteps": charge.self_steps,
                    "selfBytes": charge.self_bytes,
                }),
            )
        })
        .collect();
    json!({
        "outcome": match &outcome {
            Ok(bytes) => json!({ "completed": hex::encode(bytes) }),
            Err(error) => json!({ "refused": format!("{error:?}") }),
        },
        "steps": consumed.steps(),
        "allocatedBytes": allocated,
        "readBytes": consumed.read_bytes(),
        "writeBytes": consumed.write_bytes(),
        "scopes": scopes,
        "effects": effects,
        "derived": derived,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, package, cases, out, bound_steps, bound_allocation] = args.as_slice() else {
        panic!("usage: replace-range-cost <package.cbor> <cases.json> <out.json> <bound steps> <bound bytes>");
    };
    // The package's exact static minimums, which the compiler reports.
    let bound_steps: u64 = bound_steps.parse().expect("bound steps");
    let bound_allocation: u64 = bound_allocation.parse().expect("bound bytes");
    let package = fs::read(package).expect("package");
    let cases: Vec<Json> =
        serde_json::from_str(&fs::read_to_string(cases).expect("cases")).expect("cases json");
    let edge_types: Vec<TypeId> = cases[0]["edgeTypeIds"]
        .as_array()
        .expect("edge type ids")
        .iter()
        .map(|value| TypeId(id(value.as_str().expect("edge type id"))))
        .collect();
    let mut results = Vec::new();
    for case in &cases {
        let buffer = NodeId(id(case["input"]["bufferId"].as_str().expect("bufferId")));
        let graph = graph(case, buffer);
        if graph.store.node(&buffer).is_none() {
            results.push(json!({ "id": case["id"], "executed": false, "reason": "no Buffer node to root the case" }));
            continue;
        }
        let typed_input = input(&case["input"]);
        let today = run(
            &package,
            &graph,
            &typed_input,
            &edge_types,
            &Budget {
                steps: TODAY_STEPS,
                allocation: TODAY_ALLOCATION,
            },
        );
        let bound = run(
            &package,
            &graph,
            &typed_input,
            &edge_types,
            &Budget {
                steps: bound_steps,
                allocation: bound_allocation,
            },
        );
        println!(
            "{} today={} bound={} steps={} allocatedBytes={}",
            case["id"].as_str().unwrap_or("?"),
            today["outcome"]
                .as_object()
                .and_then(|o| o.keys().next().cloned())
                .unwrap_or_default(),
            bound["outcome"]
                .as_object()
                .and_then(|o| o.keys().next().cloned())
                .unwrap_or_default(),
            bound["steps"],
            bound["allocatedBytes"],
        );
        results.push(json!({
            "id": case["id"],
            "executed": true,
            "replacementBytes": case["input"]["replacementHex"].as_str().map_or(0, |h| h.len() / 2),
            "today": today,
            "bound": bound,
        }));
    }
    fs::write(out, serde_json::to_string_pretty(&results).expect("json")).expect("write");
}
