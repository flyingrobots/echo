// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! MUTATION EVIDENCE, not conformance: an artificially low admitted bound
//! `U` is a violation through the public tick (flyingrobots/echo#1087,
//! flyingrobots/echo#1085 option 3; ruling C016 Table 68, class 5 code 1;
//! specification Section 4.3, F5).
//!
//! Installation recomputes `U` and refuses a package whose bound differs
//! (C008 U1), so no unmodified build installs a low `U`; the ordinary
//! conformance run still rejects it (`bounded_read_installation`,
//! `semantic_bound.rs`). The test therefore carries `#[ignore]` and runs
//! only in the labelled mutation run:
//!
//! 1. in `crates/echo-edict-semantic-bound/src/lib.rs`, change the guard's
//!    price in `TARIFF_2` from `Price::Fixed(TARIFF_2_REQUIRE)` to
//!    `Price::Fixed(0)`, so that `U' = M + 7` (the bound counts no guard);
//! 2. run this test with `--ignored`;
//! 3. restore the file.
//!
//! The package is the retained compiler-produced eleven-field package with
//! its two bound fields set to `U'` and every identity recomputed, the same
//! construction `semantic_bound.rs` uses for its rows. Only the bound
//! calculation is mutated: the run's charge still prices the guard, so a
//! successful read of `M` bytes charges `5 + M + 2 + 1 = M + 8`, one more
//! than `U'`. The expected values come from the specification, Section 4.3
//! and Table 6b: read `a + b*n` with `a = 5`, `b = 1`, comparison 2, guard
//! 1. They are the values the Ambyte oracle reports for the same plan.

#![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]

use super::bounded_read_reopen::{
    application_basis, bare_host, document, install_package_bytes, naming,
    read_root_invocation_under, root, submit, unhex,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value,
};
use warp_core::{
    EchoOperationActionOutcomeV1, EchoOperationViolationV1, TrustedRuntimeHost, WriterHeadKey,
};

const PACKAGE_HEX: &str =
    include_str!("../fixtures/ambyte-node-atom-read/executable-operation-package.hex");

/// The read's declared maximum `M` (C008 Table 54).
const M: u64 = 1_048_576;

fn entry<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    let Value::Map(entries) = value else {
        panic!("a map")
    };
    let (_, field) = entries
        .iter_mut()
        .find(|(name, _)| *name == Value::Text(key.to_owned()))
        .unwrap_or_else(|| panic!("no field {key}"));
    field
}

fn embedded(parent: &mut Value, key: &str) -> Value {
    let Value::Bytes(bytes) = entry(parent, key).clone() else {
        panic!("{key} is bytes")
    };
    decode(&bytes).expect("an embedded artifact")
}

fn bound(units: u64) -> Value {
    Value::Map(vec![
        (
            Value::Text("tariff".to_owned()),
            Value::Text("ambyte-tariff/2".to_owned()),
        ),
        (
            Value::Text("units".to_owned()),
            Value::Integer(units.into()),
        ),
    ])
}

/// The retained package with both bound fields set to `units` and the
/// Core, target IR and closure identities recomputed.
fn package_with_bound(units: u64) -> Vec<u8> {
    let mut package = decode(&unhex(PACKAGE_HEX)).expect("the retained package");
    let mut program = embedded(&mut package, "program");
    let core = embedded(&mut program, "core_artifact");
    let mut target = embedded(&mut program, "target_ir_artifact");
    let Value::Map(intents) = entry(&mut target, "intents") else {
        panic!("intents")
    };
    for (_, intent) in intents.iter_mut() {
        *entry(intent, "semanticBound") = bound(units);
    }
    let core_identity = digest("edict.core.module/v1", &core).expect("Core identity");
    let target_identity = digest("edict.target-ir.artifact/v1", &target).expect("target identity");
    *entry(&mut program, "target_ir_artifact") = Value::Bytes(encode(&target).expect("target"));
    *entry(&mut package, "program") = Value::Bytes(encode(&program).expect("program"));
    let closure = entry(&mut package, "semantic_closure");
    *entry(closure, "target_ir_identity") = Value::Bytes(target_identity.to_vec());
    *entry(closure, "core_identity") = Value::Bytes(core_identity.to_vec());
    *entry(&mut package, "semantic_bound") = bound(units);
    encode(&package).expect("the package encodes")
}

/// A host whose root `document` atom is `M` bytes, with `package` installed.
fn host_with_full_atom(package: &[u8]) -> (TrustedRuntimeHost, WriterHeadKey) {
    // One allocation, kept for the life of the test process: the host
    // fixture takes its stored bytes as a static slice.
    let stored: &'static [u8] =
        Box::leak(vec![b'a'; usize::try_from(M).unwrap()].into_boxed_slice());
    let (mut owner, head_key) = bare_host(stored);
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    install_package_bytes(&mut owner, package.to_vec());
    (owner, head_key)
}

/// The read of the root's `document` atom expecting `hello`, with its input's
/// `typeId` replaced by `type_id` when given.
fn read(
    owner: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
    units: u64,
    package: &[u8],
    type_id: Option<[u8; 32]>,
) -> Vec<u8> {
    let bytes = read_root_invocation_under(owner, head_key, units, package);
    let Some(type_id) = type_id else {
        return bytes;
    };
    let mut value = decode(&bytes).unwrap();
    let Value::Bytes(input) = entry(&mut value, "application_input_bytes").clone() else {
        panic!("the input is bytes");
    };
    let mut input = decode(&input).unwrap();
    let Value::Map(address) = entry(&mut input, "address") else {
        panic!("the address is a map");
    };
    for (key, field) in address.iter_mut() {
        if *key == Value::Text("typeId".to_owned()) {
            *field = Value::Bytes(type_id.to_vec());
        }
    }
    *entry(&mut value, "application_input_bytes") = Value::Bytes(encode(&input).unwrap());
    encode(&value).unwrap()
}

/// F5 through the public tick, under the labelled mutation of the module
/// documentation: the read of `M` bytes completes with charge `M + 8`, above
/// the admitted `U' = M + 7`. The read is a violation reporting the
/// completed charge and the admitted bound (the oracle's
/// `ChargeExceedsBound { charge: 1048584, bound: 1048583 }`), its unit aborts,
/// and a peer read that fails on its type (charge 5) stays pending with its
/// observation.
#[test]
#[ignore = "mutation evidence: run only with the guard's price removed from the bound (see the module documentation)"]
fn under_bound_run_is_a_violation_through_the_tick() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    // Specification Section 4.3 and Table 6b: 5 + 1*M + 2 + 1, and U' = M + 7.
    let charge = 5 + M + 2 + 1;
    let admitted_bound = M + 7;
    let package = package_with_bound(admitted_bound);
    let (mut owner, head_key) = host_with_full_atom(&package);
    let grant = super::bounded_read_reopen::grant();
    let full_read = naming(
        &read(&owner, head_key, admitted_bound, &package, None),
        grant.identity(),
    );
    let wrong_type_read = naming(
        &read(&owner, head_key, admitted_bound, &package, Some([0x42; 32])),
        grant.identity(),
    );
    let full = submit(&mut owner, head_key, full_read);
    let wrong_type = submit(&mut owner, head_key, wrong_type_read);
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("the basis before");

    assert!(owner.tick_once().expect("the pass runs").is_empty());

    let Some(EchoOperationActionOutcomeV1::Violated(result)) =
        owner.echo_operation_action_outcome_v1(&full)
    else {
        panic!(
            "a violation: {:?} / {:?}",
            owner.echo_operation_action_outcome_v1(&full),
            owner.echo_operation_action_admission_obstruction_v1(&full)
        );
    };
    assert_eq!(
        result.violation(),
        &EchoOperationViolationV1::ChargeExceedsBound {
            charge,
            bound: admitted_bound,
        }
    );
    assert!(owner
        .echo_operation_action_outcome_v1(&wrong_type)
        .is_none());
    assert_eq!(
        owner
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .unwrap(),
        before
    );
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    let mut arms = recovered.action_attempt_member_arms_for_test(0);
    arms.sort();
    assert_eq!(arms, ["128", "9"]);
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("recovery attests the abort record: V13 holds");

    // V13: a bound that is not the admitted bound is refused.
    let mut tampered = recovered;
    tampered.tamper_action_attempt_for_test(
        0,
        Tamper::ViolationChargeExceedsBound {
            charge,
            bound: admitted_bound - 1,
        },
    );
    let error = tampered
        .validate_action_attempts_for_test(&owner)
        .expect_err("the bound is not U'");
    assert!(error.to_string().contains("V13"), "{error}");
    let _ = (document(), root());
}
