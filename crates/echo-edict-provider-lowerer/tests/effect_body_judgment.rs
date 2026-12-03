// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The lowerer reaches the effect-body typing judgment through
//! `echo-edict-pure`, the crate `warp-core` calls it from
//! (flyingrobots/echo#1246). One judgment can then record and check the
//! typing certificate (ruling C020).
//!
//! Oracle: the retained corpus verdicts. `two-let-control` and
//! `slice-proven` are accepted, and
//! `slice-unproven` is refused as unsupported (reason
//! `effect-program.body.expression`): its slice bound is
//! unproven. Neither body names an effect step, so no lowering
//! signatures are needed.
use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as V};
use echo_edict_pure::{instruction_relation, EvaluationError};
use std::collections::BTreeMap;

fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(fields) = value else { panic!("map") };
    &fields
        .iter()
        .find(|(k, _)| k == &V::Text(key.into()))
        .unwrap_or_else(|| panic!("field {key}"))
        .1
}

fn judge(hex: &str) -> Result<(), EvaluationError> {
    let package = decode(&hex::decode(hex.trim()).expect("hex")).expect("package");
    let unwrap = |value: &V, key| {
        let V::Bytes(bytes) = get(value, key) else {
            panic!("bytes {key}")
        };
        decode(bytes).expect(key)
    };
    let program = unwrap(&package, "program");
    let bundle = unwrap(&program, "compiled_program");
    let embedded = |key| unwrap(&bundle, key);
    let (module, target, exports) = (
        embedded("core_artifact"),
        embedded("target_ir_artifact"),
        embedded("lawpack_exports_artifact"),
    );
    let V::Text(name) = get(&bundle, "intent") else {
        panic!("intent")
    };
    instruction_relation::validate(
        &module,
        get(get(&module, "intents"), name),
        get(get(&target, "intents"), name),
        &exports,
        &BTreeMap::new(),
    )
}

#[test]
fn the_lowerer_judges_an_effect_body_with_the_shared_judgment() {
    assert_eq!(
        judge(include_str!("fixtures/effect-programs/two-let-control.hex")),
        Ok(())
    );
}

#[test]
fn the_shared_judgment_refuses_an_unproven_range() {
    // The accepted sibling differs only by the proof of the slice bound.
    assert_eq!(
        judge(include_str!("fixtures/effect-programs/slice-proven.hex")),
        Ok(())
    );
    assert_eq!(
        judge(include_str!("fixtures/effect-programs/slice-unproven.hex")),
        Err(EvaluationError::UnsupportedProgram)
    );
}
