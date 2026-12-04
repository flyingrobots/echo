// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The verifier and the lowerer judge the same static allocation bound for
//! Jim's effect-bound ReplaceRange (flyingrobots/echo#1319): the verifier
//! refuses its package one byte below the bound the lowerer refuses its
//! configuration under (flyingrobots/echo#1313), and verifies it at the bound.
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode, CanonicalValueV1 as V,
};
use echo_edict_provider_lowerer::lower;
use echo_edict_provider_verifier::effect_package::{verify_effect_package, EffectPackageRefusal};

#[path = "../../echo-edict-provider-lowerer/tests/replace_range_request/mod.rs"]
#[allow(dead_code, unreachable_pub)]
mod replace_range_request;
use replace_range_request::{effect_bound_replace_range_as_sent, with_configured_allocation};

/// The lowerer's verified static allocation bound for the request.
const BOUND: u64 = 139_937_630;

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

#[test]
fn the_verifier_and_lowerer_agree_on_replace_ranges_allocation_bound() {
    let mut lowered = lower(with_configured_allocation(
        effect_bound_replace_range_as_sent(),
        BOUND,
    ))
    .expect("the lowerer publishes at its bound");
    let package = lowered.outputs.remove(0).artifact.bytes;
    assert_eq!(verify_effect_package(&package), Ok(()));
    assert_eq!(
        verify_effect_package(&with_program_allocation(&package, BOUND - 1)),
        Err(EffectPackageRefusal::AllocationBelowBound {
            configured: BOUND - 1,
            bound: BOUND,
        })
    );
}
