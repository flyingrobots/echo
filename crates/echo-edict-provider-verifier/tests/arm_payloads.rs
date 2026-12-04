// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The verifier admits, independently of the lowerer, the package the lowerer
//! builds for `link` whose read arms build obstruction payloads
//! (flyingrobots/echo#1312).
use echo_edict_provider_verifier::effect_package::verify_effect_package;

const PACKAGE: &str = include_str!(
    "../../warp-core/tests/fixtures/edict-effect-v2-admission/link-arm-payload-executable-operation-package.hex"
);

fn package() -> Vec<u8> {
    hex::decode(PACKAGE.trim()).expect("hex")
}

#[test]
fn the_verifier_admits_an_arm_payload_package() {
    assert_eq!(verify_effect_package(&package()), Ok(()));
}
