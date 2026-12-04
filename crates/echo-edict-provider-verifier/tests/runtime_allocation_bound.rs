// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! warp-core's runtime admission refuses an authored-effect package whose
//! program `max_allocated_bytes` is one byte below its static allocation
//! bound, and admits it at the bound, with the lowerer's and the verifier's
//! values and message (flyingrobots/echo#1325).
//!
//! The package is Jim's effect-bound ReplaceRange, lowered at its bound
//! (flyingrobots/echo#1319). The policy is built from the re-encoded bytes,
//! so the package id is recomputed and only the program's contents refuse.
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_provider_lowerer::{effect_publication::EffectPublicationError, lower};
use echo_edict_provider_verifier::effect_package::EffectPackageRefusal;
use warp_core::{
    echo_operation_package_id_v1, make_head_id, EchoOperationAdmissionError,
    EchoOperationAdmissionPolicy, EchoOperationBudgetV1, EffectPackageHost, EngineBuilder,
    GraphStore, InboxPolicy, NodeId, NodeRecord, PlaybackMode, TypeId, WarpId, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
};

#[path = "../../echo-edict-provider-lowerer/tests/replace_range_request/mod.rs"]
#[allow(dead_code, unreachable_pub)]
mod replace_range_request;
use replace_range_request::{effect_bound_replace_range_as_sent, with_configured_allocation};

/// The lowerer's verified static allocation bound for the request; the
/// lowerer and the verifier agree on it (`replace_range_allocation_bound.rs`).
const BOUND: u64 = 139_937_630;

fn host() -> EffectPackageHost {
    let warp = WarpId([0x71; 32]);
    let root = NodeId([0x72; 32]);
    let mut store = GraphStore::new(warp);
    store.insert_node(
        root,
        NodeRecord {
            ty: TypeId([0x73; 32]),
        },
    );
    let state = WorldlineState::from_root_store(store.clone(), root).expect("root state");
    let head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([0x74; 32]),
        head_id: make_head_id("runtime-allocation-bound"),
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
        .expect("head");
    EffectPackageHost::new(runtime, EngineBuilder::new(store, root).build()).expect("host")
}

fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    fields
        .iter()
        .find_map(|(k, v)| (k == &V::Text(key.into())).then_some(v))
        .unwrap_or_else(|| panic!("field {key}"))
}
fn unsigned(value: &V) -> u64 {
    let V::Integer(n) = value else {
        panic!("integer")
    };
    u64::try_from(*n).expect("unsigned")
}
fn field_mut<'a>(value: &'a mut V, name: &str) -> &'a mut V {
    let V::Map(entries) = value else {
        panic!("map")
    };
    &mut entries
        .iter_mut()
        .find(|(key, _)| key == &V::Text(name.to_owned()))
        .expect("field")
        .1
}

/// The ReplaceRange package, lowered with `maxAllocatedBytes` at the bound.
fn lowered_at_bound() -> Vec<u8> {
    let mut lowered = lower(with_configured_allocation(
        effect_bound_replace_range_as_sent(),
        BOUND,
    ))
    .expect("the lowerer publishes at its bound");
    lowered.outputs.remove(0).artifact.bytes
}

/// `package` with its program's `max_allocated_bytes` re-encoded.
fn with_program_allocation(package: &[u8], allocation: u64) -> Vec<u8> {
    let mut package = decode(package).expect("package");
    let slot = field_mut(&mut package, "program");
    let V::Bytes(program) = slot else {
        panic!("program bytes")
    };
    let mut program = decode(program).expect("program");
    *field_mut(&mut program, "max_allocated_bytes") = V::Integer(i128::from(allocation));
    *slot = V::Bytes(encode(&program).expect("program"));
    encode(&package).expect("package")
}

/// Admits `bytes` under the exact policy its own pins and ceiling name.
fn admit(bytes: &[u8]) -> Result<(), EchoOperationAdmissionError> {
    let package = decode(bytes).expect("canonical package");
    let V::Text(operation) = get(&package, "operation_coordinate") else {
        panic!("operation")
    };
    let V::Bytes(authority) = get(&package, "authority_profile_identity") else {
        panic!("authority")
    };
    let ceiling = get(&package, "budget_ceiling");
    let budget = EchoOperationBudgetV1::new(
        unsigned(get(ceiling, "steps")),
        unsigned(get(ceiling, "read_bytes")),
        unsigned(get(ceiling, "write_bytes")),
    );
    let policy = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        operation.clone(),
        authority.as_slice().try_into().expect("32-byte authority"),
        budget,
    );
    host()
        .admit_echo_operation_package(&policy, bytes.to_vec())
        .map(drop)
}

#[test]
fn admission_admits_replace_range_at_its_allocation_bound() {
    let package = lowered_at_bound();
    assert_eq!(admit(&package), Ok(()));
}

#[test]
fn admission_refuses_replace_range_one_byte_below_its_allocation_bound() {
    let below = with_program_allocation(&lowered_at_bound(), BOUND - 1);
    let refusal = admit(&below).expect_err("one byte below the bound is refused");
    let artifact = refusal.artifact().expect("the program refused");
    // Oracle: the lowerer's and the verifier's own refusal messages for the
    // same two values (flyingrobots/echo#1313, flyingrobots/echo#1319).
    let lowerer = EffectPublicationError::AllocationBelowBound {
        configured: BOUND - 1,
        bound: BOUND,
    }
    .to_string();
    let verifier = EffectPackageRefusal::AllocationBelowBound {
        configured: BOUND - 1,
        bound: BOUND,
    }
    .to_string();
    assert_eq!(lowerer, verifier);
    assert_eq!(
        (
            refusal.reason_code(),
            artifact.reason().map(|reason| reason.to_string())
        ),
        ("effect-program.allocation-below-bound", Some(verifier)),
    );
}
