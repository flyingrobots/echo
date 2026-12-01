// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Installation of the bounded-read program kind (echo#1045, ruling C006).
//!
//! Every test goes through public package admission, the route a trusted
//! host uses. Lengths, SHA-256 digests and canonical digests `P` come from
//! ruling C006's Table 32 in `docs/architecture/one-admission-path.md`; the
//! ceilings come from the values the retained package declares. None is a
//! value the code under test produced.
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use echo_edict_canonical::{
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueV1 as Value,
};
use sha2::{Digest, Sha256};
use warp_core::{
    echo_operation_package_id_v1, make_node_id, make_type_id, EchoOperationAdmissionErrorKind,
    EchoOperationAdmissionPolicy, EchoOperationArtifactErrorKindV1,
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionErrorKind,
    EchoOperationInvocationAdmissionPolicy, EffectPackageHost, EngineBuilder, GraphStore,
    InstalledEchoOperation, NodeRecord, SchedulerKind, TrustedRuntimeHost, WorldlineRuntime,
};

#[path = "bounded_read_installation/semantic_bound.rs"]
mod semantic_bound;

const PACKAGE_HEX: &str =
    include_str!("fixtures/ambyte-node-atom-read/executable-operation-package.hex");

/// The retained package's `operation_coordinate` field.
const COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";

/// The retained package's `target_profile_identity` field: the identity a
/// supporting host names (C006 rule 5).
const FIXTURE_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

/// C006, Table 32, row "Accepted".
const ACCEPTED: Expected = Expected {
    length: 10_473,
    sha256: "afd931700018312d6c0d1e249871313d2c21c0ece1ae41d1f17f2be7af9e5284",
    digest: "a2ae35d39ae74a26da916544464529bc6c7af32a76b6e6f354ef79c5063ab109",
};

/// The ceilings the retained package declares: `budget_ceiling`
/// (`max_steps` 1,048,576, `max_allocated_bytes` 16,777,216,
/// `max_output_bytes` 8,388,608, equal to the result projection's
/// `maxOutputBytes`) and the lowering configuration (`maxReads` 64,
/// `maxReadBytes` 1,048,576).
const DECLARED: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(1_048_576, 16_777_216, 8_388_608, 64, 1_048_576);

const OPEN_HOST: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);

struct Expected {
    length: usize,
    sha256: &'static str,
    digest: &'static str,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        use std::fmt::Write as _;
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

fn unhex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn hash32(text: &str) -> [u8; 32] {
    unhex(text).try_into().unwrap()
}

fn fixture_bytes() -> Vec<u8> {
    unhex(PACKAGE_HEX)
}

/// Checks a vector against its row of Table 32 before it is used. `P` is the
/// canonical digest of installation rule 1: frame `edict.digest/v1`, domain
/// `echo.operation-package/v1`.
fn check_row(bytes: &[u8], row: &Expected) {
    assert_eq!(bytes.len(), row.length, "Table 32 length");
    assert_eq!(hex(&Sha256::digest(bytes)), row.sha256, "Table 32 SHA-256");
    let value = decode_canonical_cbor_v1(bytes).expect("vector is canonical CBOR");
    let digest = digest_canonical_value_bytes_v1("echo.operation-package/v1", &value).unwrap();
    assert_eq!(hex(&digest), row.digest, "Table 32 canonical digest P");
}

/// BLAKE3 over `echo:operation-profile:v1\0`, the label length as 8
/// little-endian bytes, and the label (C006, Table 29 caption).
fn profile_digest(label: &str) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:operation-profile:v1\0");
    hasher.update(&(label.len() as u64).to_le_bytes());
    hasher.update(label.as_bytes());
    *hasher.finalize().as_bytes()
}

fn host() -> EffectPackageHost {
    let mut engine_store = GraphStore::default();
    let engine_root = make_node_id("root");
    engine_store.insert_node(
        engine_root,
        NodeRecord {
            ty: make_type_id("world"),
        },
    );
    let engine = EngineBuilder::new(engine_store, engine_root)
        .scheduler(SchedulerKind::Radix)
        .workers(1)
        .build();
    EffectPackageHost::new(WorldlineRuntime::new(), engine).expect("the public host initializes")
}

/// A host policy the test knows to be within the target-set limit.
fn host_policy(
    targets: impl IntoIterator<Item = [u8; 32]>,
    ceilings: EchoOperationBoundedReadCeilingsV1,
) -> EchoOperationBoundedReadHostPolicyV1 {
    EchoOperationBoundedReadHostPolicyV1::new(targets, ceilings).expect("within the target limit")
}

/// The five ceilings a package declares, read from its bytes by the
/// canonical decoder in this test, not by the code under test:
/// `budget_ceiling`, the result projection's `maxOutputBytes` (the output
/// ceiling is the smaller of the two) and the lowering configuration's
/// `maxReads` and `maxReadBytes`.
fn declared_ceilings(bytes: &[u8]) -> EchoOperationBoundedReadCeilingsV1 {
    let number = |value: &mut Value| -> u64 {
        let Value::Integer(value) = value else {
            panic!("expected an integer");
        };
        u64::try_from(*value).unwrap()
    };
    let embedded = |value: &mut Value| -> Value {
        let Value::Bytes(bytes) = value else {
            panic!("expected bytes");
        };
        decode_canonical_cbor_v1(bytes).unwrap()
    };
    let mut package = decode_canonical_cbor_v1(bytes).unwrap();
    let budget = field_mut(&mut package, "budget_ceiling");
    let steps = number(field_mut(budget, "max_steps"));
    let allocated = number(field_mut(budget, "max_allocated_bytes"));
    let output = number(field_mut(budget, "max_output_bytes"));
    let mut program = embedded(field_mut(&mut package, "program"));
    let mut projection = embedded(field_mut(&mut program, "result_projection_artifact"));
    let mut configuration = embedded(field_mut(&mut program, "target_configuration_artifact"));
    EchoOperationBoundedReadCeilingsV1::new(
        steps,
        allocated,
        output.min(number(field_mut(&mut projection, "maxOutputBytes"))),
        number(field_mut(&mut configuration, "maxReads")),
        number(field_mut(&mut configuration, "maxReadBytes")),
    )
}

/// Rule 6: each ceiling is the minimum of the host's and the package's.
fn expected_effective(
    host: EchoOperationBoundedReadCeilingsV1,
    declared: EchoOperationBoundedReadCeilingsV1,
) -> EchoOperationBoundedReadCeilingsV1 {
    EchoOperationBoundedReadCeilingsV1::new(
        host.steps().min(declared.steps()),
        host.allocated_bytes().min(declared.allocated_bytes()),
        host.output_bytes().min(declared.output_bytes()),
        host.reads().min(declared.reads()),
        host.read_bytes().min(declared.read_bytes()),
    )
}

/// A policy pinning `bytes` by their Echo package id (BLAKE3, computed here
/// with `echo_operation_package_id_v1`), whose host names `target` and has
/// the ceilings `host`.
fn policy(
    bytes: &[u8],
    target: [u8; 32],
    host: EchoOperationBoundedReadCeilingsV1,
) -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(host_policy([target], host))
}

fn supported(bytes: &[u8]) -> EchoOperationAdmissionPolicy {
    policy(bytes, hash32(FIXTURE_TARGET), OPEN_HOST)
}

fn refusal(
    bytes: Vec<u8>,
    policy: &EchoOperationAdmissionPolicy,
) -> EchoOperationArtifactErrorKindV1 {
    let error = host()
        .admit_echo_operation_package(policy, bytes)
        .expect_err("the vector must be refused");
    assert_eq!(
        error.kind(),
        EchoOperationAdmissionErrorKind::ArtifactInvalid
    );
    error.artifact().expect("an artifact refusal").kind()
}

fn installed_ceilings(
    bytes: Vec<u8>,
    policy: &EchoOperationAdmissionPolicy,
) -> EchoOperationBoundedReadCeilingsV1 {
    let admitted = host()
        .admit_echo_operation_package(policy, bytes)
        .expect("the package installs");
    let mut host = host();
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("the admitted package installs");
    let ceilings = installed
        .program()
        .as_bounded_read()
        .expect("a bounded read")
        .ceilings();
    // The delegated budget is the projection of the same effective ceilings.
    assert_eq!(
        installed.budget_ceiling(),
        EchoOperationBudgetV1::new(ceilings.steps(), ceilings.read_bytes(), 0)
    );
    ceilings
}

/// Replaces `old` with `new` at `offset`, checking the bytes it replaces.
fn edit(mut bytes: Vec<u8>, offset: usize, old: &[u8], new: &[u8]) -> Vec<u8> {
    assert_eq!(
        &bytes[offset..offset + old.len()],
        old,
        "edit site at {offset}"
    );
    bytes[offset..offset + old.len()].copy_from_slice(new);
    bytes
}

fn field_mut<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    let Value::Map(entries) = value else {
        panic!("expected a map around {key}");
    };
    entries
        .iter_mut()
        .find(|(name, _)| name == &Value::Text(key.to_owned()))
        .map_or_else(|| panic!("missing field {key}"), |(_, value)| value)
}

/// Decodes the embedded artifact `key` of `parent`, lets `change` edit it,
/// and stores it back canonically.
fn edit_embedded(parent: &mut Value, key: &str, change: impl FnOnce(&mut Value)) {
    let slot = field_mut(parent, key);
    let Value::Bytes(bytes) = slot else {
        panic!("{key} is not bytes");
    };
    let mut inner = decode_canonical_cbor_v1(bytes).unwrap();
    change(&mut inner);
    *slot = Value::Bytes(encode_canonical_cbor_v1(&inner).unwrap());
}

fn edit_package(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut package = decode_canonical_cbor_v1(&fixture_bytes()).unwrap();
    change(&mut package);
    encode_canonical_cbor_v1(&package).unwrap()
}

#[test]
fn retained_bounded_read_package_installs() {
    let bytes = fixture_bytes();
    check_row(&bytes, &ACCEPTED);
    let admitted = host()
        .admit_echo_operation_package(&supported(&bytes), bytes)
        .expect("the retained bounded-read package must be admitted");
    let mut host = host();
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("the admitted package installs");
    assert_eq!(
        installed.program().kind(),
        "compiler-produced-bounded-read/v1"
    );
    assert_eq!(
        hex(&installed
            .program()
            .as_bounded_read()
            .expect("a bounded read")
            .package_digest()),
        ACCEPTED.digest,
        "the read decoder is pinned to P"
    );
}

#[test]
fn bounded_read_decode_vectors() {
    let fixture = fixture_bytes();
    check_row(&fixture, &ACCEPTED);

    // Row "Unknown field": byte 0 `aa` becomes `ab`; `"unknown_field": 0`
    // is inserted at offset 9650, before the `budget_ceiling` key.
    let mut unknown = edit(fixture.clone(), 0, &[0xaa], &[0xab]);
    let inserted = unhex("6d756e6b6e6f776e5f6669656c6400");
    unknown.splice(9650..9650, inserted);
    check_row(
        &unknown,
        &Expected {
            length: 10_488,
            sha256: "6d406f033ea3221395809c4cf00ad92dfdc560ed6e5c804604e4344d55564dfb",
            digest: "5a9769b9a0610e268306ddedd6fb7e515d7dc98b47c586aef758e58bc2191df3",
        },
    );
    // Rows "Wrong envelope kind", "Wrong program kind", "Wrong configuration
    // kind": the `1` of `/v1` becomes `2`.
    let envelope = edit(fixture.clone(), 9649, b"1", b"2");
    check_row(
        &envelope,
        &Expected {
            length: 10_473,
            sha256: "c54875e10fd47647c5c143dd7dcafb362ea9460711ad7223545fd0a0f6b4c33e",
            digest: "79be0e90c0f188db16ddc7a5fde353bdb426f2ed811b174029db44cfd4353772",
        },
    );
    let program = edit(fixture.clone(), 86, b"1", b"2");
    check_row(
        &program,
        &Expected {
            length: 10_473,
            sha256: "26ddc79e39b430cc9bbd3fae45ca76e1e4e7bcc7b162a09708922e914d9a6146",
            digest: "ec49813749515b071077a644013d0842dc4036c744ebeec3ad6d6f593ce77291",
        },
    );
    let configuration = edit(fixture, 9583, b"1", b"2");
    check_row(
        &configuration,
        &Expected {
            length: 10_473,
            sha256: "cd970a7a95b925ba1c1f7124e0c0fc6cda3cdfdb1fc2741cc3b175d85d01a85b",
            digest: "9779d3e092c50b3e1e25414eb99c2e5a41607247669b11567fd4f8ba5c40e1e1",
        },
    );

    // Each under its own pin; expected results from Table 32 via Table 30.
    let cases = [
        (unknown, EchoOperationArtifactErrorKindV1::InvalidStructure),
        (
            envelope,
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
        ),
        (
            program,
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
        ),
        (
            configuration,
            EchoOperationArtifactErrorKindV1::UnsupportedProgram,
        ),
    ];
    for (vector, expected) in cases {
        let pinned = supported(&vector);
        assert_eq!(refusal(vector, &pinned), expected);
    }
}

#[test]
fn edited_vector_under_the_fixture_pin_is_an_identity_mismatch() {
    let fixture = fixture_bytes();
    let pinned = supported(&fixture);
    let edited = edit(fixture, 9649, b"1", b"2");
    let error = host()
        .admit_echo_operation_package(&pinned, edited)
        .expect_err("the pin is checked first");
    assert_eq!(
        error.kind(),
        EchoOperationAdmissionErrorKind::PackageIdentityMismatch
    );
}

#[test]
fn pure_arm_kind_is_unsupported() {
    // `package_kind` `compiler-produced-bounded-read/v1` becomes
    // `compiler-produced-bounded-pure/v1`: same length, still canonical.
    let vector = edit(fixture_bytes(), 9643, b"read", b"pure");
    let pinned = supported(&vector);
    assert_eq!(
        refusal(vector, &pinned),
        EchoOperationArtifactErrorKindV1::UnsupportedProgram
    );
}

#[test]
fn graph_reads_configuration_is_unsupported() {
    // A configuration the read decoder accepts: `graphReads` added, and the
    // footprint the decoder requires of a graph-read package.
    let vector = edit_package(|package| {
        edit_embedded(package, "program", |program| {
            edit_embedded(program, "target_configuration_artifact", |configuration| {
                let Value::Map(entries) = configuration else {
                    panic!("configuration is a map");
                };
                entries.push((
                    Value::Text("graphReads".to_owned()),
                    Value::Map(vec![
                        (Value::Text("maxEdgeScans".to_owned()), Value::Integer(1)),
                        (Value::Text("maxClosureNodes".to_owned()), Value::Integer(0)),
                        (Value::Text("maxClosureDepth".to_owned()), Value::Integer(0)),
                    ]),
                ));
            });
        });
        *field_mut(package, "footprint_contract_identity") = Value::Bytes(
            profile_digest("echo.operation.footprint.typed-graph-read-aperture/v1").to_vec(),
        );
    });
    let pinned = supported(&vector);
    let error = host()
        .admit_echo_operation_package(&pinned, vector)
        .expect_err("graphReads is refused at installation");
    let artifact = error.artifact().expect("an artifact refusal");
    assert_eq!(
        artifact.kind(),
        EchoOperationArtifactErrorKindV1::UnsupportedProgram
    );
    assert!(
        artifact.detail().contains("graphReads"),
        "refused for graphReads, not by the decoder: {artifact:?}"
    );
}

#[test]
fn target_identity_host_policy_does_not_name_is_unsupported() {
    let bytes = fixture_bytes();
    let pinned = policy(
        &bytes,
        profile_digest("echo.operation-target.some-other-profile/v1"),
        OPEN_HOST,
    );
    assert_eq!(
        refusal(bytes, &pinned),
        EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile
    );
}

#[test]
fn open_host_installs_the_declared_ceilings() {
    let bytes = fixture_bytes();
    let pinned = supported(&bytes);
    assert_eq!(installed_ceilings(bytes, &pinned), DECLARED);
}

#[test]
fn host_ceilings_lower_every_installed_ceiling() {
    let bytes = fixture_bytes();
    let lower = EchoOperationBoundedReadCeilingsV1::new(100, 200, 300, 4, 500);
    let pinned = policy(&bytes, hash32(FIXTURE_TARGET), lower);
    assert_eq!(installed_ceilings(bytes, &pinned), lower);
}

#[test]
fn projection_output_ceiling_lowers_the_installed_output_ceiling() {
    // The projection's `maxOutputBytes` one below the package's 8,388,608.
    let vector = edit_package(|package| {
        edit_embedded(package, "program", |program| {
            edit_embedded(program, "result_projection_artifact", |projection| {
                *field_mut(projection, "maxOutputBytes") = Value::Integer(8_388_607);
            });
        });
    });
    let pinned = supported(&vector);
    assert_eq!(
        installed_ceilings(vector, &pinned).output_bytes(),
        8_388_607
    );
}

#[test]
fn delegated_budget_projection_is_steps_and_read_bytes() {
    let bytes = fixture_bytes();
    let admitted = host()
        .admit_echo_operation_package(&supported(&bytes), bytes)
        .expect("the package is admitted");
    // C006 rule 6: `{ steps: max_steps, read_bytes: maxReadBytes, write_bytes: 0 }`.
    assert_eq!(
        admitted.package().budget_ceiling(),
        EchoOperationBudgetV1::new(1_048_576, 1_048_576, 0)
    );
}

#[test]
fn installed_bounded_read_survives_retention() {
    let bytes = fixture_bytes();
    let admitted = host()
        .admit_echo_operation_package(&supported(&bytes), bytes)
        .expect("the package is admitted");
    let installed = host()
        .install_admitted_echo_operation_package(admitted)
        .expect("the package installs");
    let retained = installed.retained_bytes().expect("installation retains");
    assert_eq!(
        warp_core::InstalledEchoOperation::from_retained_bytes(&retained)
            .expect("the retained installation recovers"),
        installed
    );
}

#[test]
fn invocation_of_the_kind_is_still_malformed() {
    let bytes = fixture_bytes();
    let package_id = echo_operation_package_id_v1(&bytes).as_hash();
    let admitted = host()
        .admit_echo_operation_package(&supported(&bytes), bytes)
        .expect("the package is admitted");
    let mut host = host();
    host.install_admitted_echo_operation_package(admitted)
        .expect("the package installs");
    // The ten fields of C006's bounded-read invocation; the decoder refuses
    // on `kind` before it reads the others.
    let text = |value: &str| Value::Text(value.to_owned());
    let invocation = encode_canonical_cbor_v1(&Value::Map(vec![
        (text("schema"), text("echo.operation-invocation/v1")),
        (text("kind"), text("compiler-produced-bounded-read/v1")),
        (text("authority_grant_identity"), Value::Bytes(vec![0; 32])),
        (text("delegated_budget"), Value::Map(vec![])),
        (text("evaluation_basis"), Value::Map(vec![])),
        (text("operation_coordinate"), text(COORDINATE)),
        (text("package_id"), Value::Bytes(package_id.to_vec())),
        (text("application_input_bytes"), Value::Bytes(vec![0xa0])),
        (text("semantic_budget"), Value::Integer(1)),
        (text("read_aperture"), Value::Array(vec![])),
    ]))
    .unwrap();
    let error = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(
                profile_digest("echo.operation.authority.explicit-read-view/v1"),
                [0; 32],
                EchoOperationBudgetV1::new(1, 1, 1),
            ),
            &invocation,
        )
        .expect_err("no invocation of the kind is decoded");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::MalformedInvocation
    );
}

/// The read arm's package-byte ceiling, 16 MiB (`edict_pure/model.rs`,
/// `MAX_ARTIFACT_BYTES`), which the read decoder checks first.
const PACKAGE_CEILING: usize = 16 * 1024 * 1024;

/// The fixture with an `unknown_field` byte string sized so that the whole
/// package is `length` bytes: 14 bytes of key and a 5-byte string header.
fn padded_to(length: usize) -> Vec<u8> {
    let padding = length - ACCEPTED.length - 14 - 5;
    let bytes = edit_package(|package| {
        let Value::Map(entries) = package else {
            panic!("package is a map");
        };
        entries.push((
            Value::Text("unknown_field".to_owned()),
            Value::Bytes(vec![0; padding]),
        ));
    });
    assert_eq!(bytes.len(), length);
    bytes
}

fn refusal_detail(bytes: Vec<u8>) -> (EchoOperationArtifactErrorKindV1, String) {
    let pinned = supported(&bytes);
    let error = host()
        .admit_echo_operation_package(&pinned, bytes)
        .expect_err("the vector must be refused");
    let artifact = error.artifact().expect("an artifact refusal");
    (artifact.kind(), artifact.detail().to_owned())
}

#[test]
fn package_at_the_byte_ceiling_passes_the_size_check() {
    // At the ceiling the size check passes; the unknown field then fails
    // the decoder's structure check (Table 30: `InvalidArtifact`).
    let (kind, detail) = refusal_detail(padded_to(PACKAGE_CEILING));
    assert_eq!(kind, EchoOperationArtifactErrorKindV1::InvalidStructure);
    assert!(detail.contains("InvalidArtifact"), "{detail}");
}

#[test]
fn package_over_the_byte_ceiling_is_too_large() {
    // Table 30: `PackageTooLarge` installs as `InvalidStructure`.
    let (kind, detail) = refusal_detail(padded_to(PACKAGE_CEILING + 1));
    assert_eq!(kind, EchoOperationArtifactErrorKindV1::InvalidStructure);
    assert!(detail.contains("PackageTooLarge"), "{detail}");
}

#[test]
fn malformed_outer_bytes_are_malformed_canonical_bytes() {
    // Table 30: a CBOR failure of the outer bytes. The fixture cut short by
    // one byte, under its own pin.
    let mut bytes = fixture_bytes();
    bytes.pop();
    let pinned = supported(&bytes);
    assert_eq!(
        refusal(bytes, &pinned),
        EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
    );
}

#[test]
fn malformed_embedded_artifact_is_invalid_structure() {
    // Table 30: an embedded artifact that does not decode. The `program`
    // byte string starts at offset 46 with its map header `ab`; `ff` is
    // not a CBOR item start, and the outer bytes stay canonical.
    let vector = edit(fixture_bytes(), 46, &[0xab], &[0xff]);
    let pinned = supported(&vector);
    assert_eq!(
        refusal(vector, &pinned),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

#[test]
fn policy_without_host_policy_is_unsupported_target() {
    let bytes = fixture_bytes();
    let pinned = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&bytes).as_hash(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    );
    assert_eq!(
        refusal(bytes, &pinned),
        EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile
    );
}

/// Recorded at the base commit `2e11d01a` (before this change) by running
/// the same fixed package and policy through that commit's code: the policy
/// identity, and the canonical encoding of the `admission_policy` entry of
/// the retained installation.
const BASE_POLICY_IDENTITY: &str =
    "f5f1bddd05af2faf1793e076798f9e09c35de27c1fe7b3fdba2bf18df71dbdbb";
const BASE_POLICY_ENCODING: &str = "a46e6d6178696d756d5f627564676574a3657374657073046a726561645f627974657318406b77726974655f627974657318207365787065637465645f7061636b6167655f69645820de97093bc2b0282d515e3b7fd40b45b4db137a1c76c48daeefe62d19e3186141781d65787065637465645f6f7065726174696f6e5f636f6f7264696e6174656c6170702e7570646174654031782365787065637465645f617574686f726974795f70726f66696c655f6964656e7469747958200808080808080808080808080808080808080808080808080808080808080808";

#[test]
fn policy_without_host_policy_keeps_its_base_identity_and_encoding() {
    use warp_core::{
        echo_operation_target_profile_identity_v1, EchoOperationProgram,
        EchoOperationSemanticClosure, ExecutableOperationPackage, TypeId,
    };
    let fixed = ExecutableOperationPackage::new(
        "app.update@1",
        "app.Refusal",
        EchoOperationSemanticClosure::new(
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            "app.Schema",
            [5; 32],
            "app.Law",
            [6; 32],
        ),
        echo_operation_target_profile_identity_v1(),
        [8; 32],
        EchoOperationBudgetV1::new(4, 64, 32),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            TypeId([1; 32]),
            TypeId([2; 32]),
            16,
        ),
    )
    .to_canonical_bytes()
    .unwrap();
    let policy = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&fixed).as_hash(),
        "app.update@1",
        [8; 32],
        EchoOperationBudgetV1::new(4, 64, 32),
    );
    assert_eq!(hex(&policy.identity()), BASE_POLICY_IDENTITY);
    let admitted = host()
        .admit_echo_operation_package(&policy, fixed)
        .expect("the fixed package is admitted");
    let installed = host()
        .install_admitted_echo_operation_package(admitted)
        .expect("the fixed package installs");
    let Value::Map(entries) =
        decode_canonical_cbor_v1(&installed.retained_bytes().unwrap()).unwrap()
    else {
        panic!("retained installation is a map");
    };
    let (_, retained_policy) = entries
        .into_iter()
        .find(|(key, _)| key == &Value::Text("admission_policy".to_owned()))
        .expect("the installation retains its policy");
    assert_eq!(
        hex(&encode_canonical_cbor_v1(&retained_policy).unwrap()),
        BASE_POLICY_ENCODING
    );
}

#[test]
fn installation_under_lowered_host_ceilings_recovers() {
    let bytes = fixture_bytes();
    let lower = EchoOperationBoundedReadCeilingsV1::new(100, 200, 300, 4, 500);
    let pinned = policy(&bytes, hash32(FIXTURE_TARGET), lower);
    let admitted = host()
        .admit_echo_operation_package(&pinned, bytes)
        .expect("the package is admitted");
    let installed = host()
        .install_admitted_echo_operation_package(admitted)
        .expect("the package installs");
    let recovered = warp_core::InstalledEchoOperation::from_retained_bytes(
        &installed.retained_bytes().unwrap(),
    )
    .expect("the retained installation recovers");
    assert_eq!(
        recovered.program().as_bounded_read().unwrap().ceilings(),
        lower
    );
    assert_eq!(
        recovered.budget_ceiling(),
        EchoOperationBudgetV1::new(100, 500, 0)
    );
    // The retained package bytes are the fixture's, unchanged.
    assert_eq!(
        recovered.canonical_package_bytes(),
        fixture_bytes().as_slice()
    );
    assert_eq!(recovered, installed);
}

fn closure_identity(key: &str) -> [u8; 32] {
    let mut package = decode_canonical_cbor_v1(&fixture_bytes()).unwrap();
    let Value::Bytes(bytes) = field_mut(field_mut(&mut package, "semantic_closure"), key).clone()
    else {
        panic!("{key} is bytes");
    };
    bytes.try_into().unwrap()
}

#[test]
fn installed_identities_follow_rule_5() {
    let bytes = fixture_bytes();
    let admitted = host()
        .admit_echo_operation_package(&supported(&bytes), bytes)
        .expect("the package is admitted");
    let package = admitted.package();
    // Copied from the package; the labels are Table 29's.
    let copied = [
        (package.target_profile_identity(), hash32(FIXTURE_TARGET)),
        (
            package.interpreter_profile_identity(),
            profile_digest("echo.operation-interpreter.compiler-produced-bounded-read/v1"),
        ),
        (
            package.authority_profile_identity(),
            profile_digest("echo.operation.authority.explicit-read-view/v1"),
        ),
        (
            package.footprint_contract_identity(),
            profile_digest("echo.operation.footprint.explicit-node-read-aperture/v1"),
        ),
    ];
    // From `semantic_closure`.
    let closure = [
        (
            package.semantic_identity(),
            closure_identity("canonical_meaning_identity"),
        ),
        (
            package.lawpack_identity().expect("a lawpack identity"),
            closure_identity("lawpack_identity"),
        ),
    ];
    // Rule 5's labels, and the shared evaluation-basis schema.
    let labelled = [
        (
            package.intrinsic_profile_identity(),
            profile_digest("echo.operation-intrinsics.compiler-produced-bounded-read/v1"),
        ),
        (
            package.input_schema_identity(),
            profile_digest("echo.operation.input.compiler-produced-bounded-read/v1"),
        ),
        (
            package.result_schema_identity(),
            profile_digest("echo.operation.result.compiler-produced-bounded-read/v1"),
        ),
        (
            package.obstruction_schema_identity(),
            profile_digest("echo.operation.obstruction.compiler-produced-bounded-read/v1"),
        ),
        (
            package.result_interpretation_identity(),
            profile_digest(
                "echo.operation.result-interpretation.compiler-produced-bounded-read/v1",
            ),
        ),
        (
            package.obstruction_interpretation_identity(),
            profile_digest(
                "echo.operation.obstruction-interpretation.compiler-produced-bounded-read/v1",
            ),
        ),
        (
            package.application_basis_schema_identity(),
            profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
        ),
        (
            package.evaluation_basis_schema_identity(),
            profile_digest("echo.operation.evaluation-basis/v1"),
        ),
    ];
    for (index, (actual, expected)) in copied.iter().chain(&closure).chain(&labelled).enumerate() {
        assert_eq!(hex(actual), hex(expected), "identity {index}");
    }
}

const LOWER_HOST: EchoOperationBoundedReadCeilingsV1 =
    EchoOperationBoundedReadCeilingsV1::new(100, 200, 300, 4, 500);

/// A policy whose contract maximum is `maximum` and whose host has the
/// ceilings `LOWER_HOST`.
fn lowered_policy(bytes: &[u8], maximum: EchoOperationBudgetV1) -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(bytes).as_hash(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        maximum,
    )
    .with_bounded_read_host_policy(host_policy([hash32(FIXTURE_TARGET)], LOWER_HOST))
}

#[test]
fn contract_check_sees_the_host_lowered_budget() {
    // C006 rule 6: the delegated budget is `{ max_steps, maxReadBytes, 0 }`
    // of the effective ceilings, here the host's 100 steps and 500 read
    // bytes, which fit a contract allowing exactly that.
    let bytes = fixture_bytes();
    let pinned = lowered_policy(&bytes, EchoOperationBudgetV1::new(100, 500, 0));
    let admitted = host().admit_echo_operation_package(&pinned, bytes);
    assert!(admitted.is_ok(), "{admitted:?}");
}

#[test]
fn installed_delegated_budget_is_the_host_lowered_budget() {
    let bytes = fixture_bytes();
    let pinned = lowered_policy(&bytes, EchoOperationBudgetV1::new(u64::MAX, u64::MAX, 0));
    let admitted = host()
        .admit_echo_operation_package(&pinned, bytes)
        .expect("the package is admitted");
    let installed = host()
        .install_admitted_echo_operation_package(admitted)
        .expect("the package installs");
    assert_eq!(
        installed.budget_ceiling(),
        EchoOperationBudgetV1::new(100, 500, 0)
    );
}

#[test]
fn package_rebuilt_with_other_fields_does_not_publish() {
    use warp_core::{EchoOperationSemanticClosure, ExecutableOperationPackage};
    let bytes = fixture_bytes();
    let admitted = host()
        .admit_echo_operation_package(&supported(&bytes), bytes.clone())
        .expect("the package is admitted");
    let decoded = admitted.package();
    // The decoded package publishes its exact bytes.
    assert_eq!(decoded.to_canonical_bytes().unwrap(), bytes);
    // The same program paired with another coordinate must not publish the
    // original bytes under the new fields.
    let rebuilt = ExecutableOperationPackage::new(
        "jedit.text.other@1.other",
        "jedit.text.Refusal",
        EchoOperationSemanticClosure::new(
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            "app.Schema",
            [5; 32],
            "app.Law",
            [6; 32],
        ),
        decoded.target_profile_identity(),
        decoded.authority_profile_identity(),
        decoded.budget_ceiling(),
        decoded.program().clone(),
    );
    let published = rebuilt.to_canonical_bytes();
    assert!(
        published.is_err(),
        "published {} bytes",
        published.map_or(0, |b| b.len())
    );
}

/// Installs `bytes` under `policy` through the in-memory public host, then
/// recovers the installation from its retained bytes.
fn install_in_memory(
    bytes: Vec<u8>,
    policy: &EchoOperationAdmissionPolicy,
) -> Result<InstalledEchoOperation, String> {
    let admitted = host()
        .admit_echo_operation_package(policy, bytes)
        .map_err(|error| refusal_label(&error))?;
    host()
        .install_admitted_echo_operation_package(admitted)
        .map_err(|error| format!("install: {error}"))
}

/// The same through the runtime-owner host with its in-memory WAL, which
/// revalidates the retained installation before it appends it.
fn install_with_wal(
    bytes: Vec<u8>,
    policy: &EchoOperationAdmissionPolicy,
) -> Result<InstalledEchoOperation, String> {
    let mut graph = GraphStore::default();
    let root = make_node_id("root");
    graph.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("world"),
        },
    );
    let mut owner = TrustedRuntimeHost::new(
        WorldlineRuntime::new(),
        EngineBuilder::new(graph, root).build(),
    )
    .expect("the runtime owner initializes");
    owner
        .enable_in_memory_runtime_wal()
        .expect("the in-memory WAL opens");
    let admitted = owner
        .admit_echo_operation_package(policy, bytes)
        .map_err(|error| refusal_label(&error))?;
    owner
        .install_admitted_echo_operation_package(admitted)
        .map_err(|error| format!("install: {error}"))
}

fn refusal_label(error: &warp_core::EchoOperationAdmissionError) -> String {
    match error.artifact() {
        Some(artifact) => format!("{:?}", artifact.kind()),
        None => format!("{:?}", error.kind()),
    }
}

#[test]
fn zero_step_policy_is_refused_at_admission() {
    // Host steps 0 and a policy maximum of `{0, 500, 0}`: the effective
    // budget `{0, 500, 0}` fits componentwise, but the retained policy
    // decoder refuses a zero-step maximum.
    let bytes = fixture_bytes();
    let pinned = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&bytes).as_hash(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(0, 500, 0),
    )
    .with_bounded_read_host_policy(host_policy(
        [hash32(FIXTURE_TARGET)],
        EchoOperationBoundedReadCeilingsV1::new(0, 200, 300, 4, 500),
    ));
    let result = host().admit_echo_operation_package(&pinned, bytes);
    if let Ok(admitted) = &result {
        let installed = host()
            .install_admitted_echo_operation_package(admitted.clone())
            .expect("the admitted package installs");
        let recovered =
            InstalledEchoOperation::from_retained_bytes(&installed.retained_bytes().unwrap());
        panic!("admitted an installation; recovering it gives {recovered:?}");
    }
    assert_eq!(
        result.expect_err("refused").kind(),
        EchoOperationAdmissionErrorKind::BudgetExceedsPolicy
    );
}

#[test]
fn admitted_installations_recover_and_both_hosts_agree() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
    // Pinned seed and no persistence file, as `proptest_seed_pinning.rs`
    // shows. The runner is built from `SEED` directly, so the environment
    // cannot change the corpus: edit `SEED` to exercise another one.
    const SEED: [u8; 32] = [0x45; 32];
    const CASES: u32 = 256;
    let config = Config {
        cases: CASES,
        failure_persistence: None,
        // `Config::default()` reads `PROPTEST_FORK` and `PROPTEST_TIMEOUT`
        // from the environment; pin both so the run cannot depend on it.
        fork: false,
        timeout: 0,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::from_seed(RngAlgorithm::ChaCha, &SEED));
    let fixture = fixture_bytes();
    // Boundary values around each declared value of the fixture (0, 1, one
    // below, the value, one above, the maximum).
    let around = |declared: u64| {
        prop::sample::select(vec![0, 1, declared - 1, declared, declared + 1, u64::MAX])
    };
    let host_ceilings = (
        around(DECLARED.steps()),
        around(DECLARED.allocated_bytes()),
        around(DECLARED.output_bytes()),
        around(DECLARED.reads()),
        around(DECLARED.read_bytes()),
    );
    let maximum = (
        around(DECLARED.steps()),
        around(DECLARED.read_bytes()),
        prop::sample::select(vec![0_u64, 1, u64::MAX]),
    );
    // Half the cases keep the package unedited, so policy boundaries are reached.
    let edits = prop::collection::vec((0..fixture.len(), any::<u8>()), 0..=1);
    let outcomes = std::cell::RefCell::new(std::collections::BTreeMap::<String, u32>::new());
    runner
        .run(
            &(edits, host_ceilings, maximum),
            |(edits, ceilings, maximum)| {
                let mut vector = fixture.clone();
                for (offset, byte) in &edits {
                    vector[*offset] = *byte;
                }
                let host_ceilings = EchoOperationBoundedReadCeilingsV1::new(
                    ceilings.0, ceilings.1, ceilings.2, ceilings.3, ceilings.4,
                );
                let pinned = EchoOperationAdmissionPolicy::exact(
                    echo_operation_package_id_v1(&vector).as_hash(),
                    COORDINATE,
                    profile_digest("echo.operation.authority.explicit-read-view/v1"),
                    EchoOperationBudgetV1::new(maximum.0, maximum.1, maximum.2),
                )
                .with_bounded_read_host_policy(host_policy(
                    [hash32(FIXTURE_TARGET)],
                    host_ceilings,
                ));
                let in_memory = install_in_memory(vector.clone(), &pinned);
                let with_wal = install_with_wal(vector.clone(), &pinned);
                // Both hosts give the same answer for the same inputs.
                prop_assert_eq!(&in_memory, &with_wal);
                match in_memory {
                    Ok(installed) => {
                        // Every admitted installation reproduces through retention.
                        let recovered = InstalledEchoOperation::from_retained_bytes(
                            &installed.retained_bytes().unwrap(),
                        );
                        prop_assert_eq!(recovered.as_ref(), Ok(&installed));
                        // Expected from the vector's own bytes, read by the test,
                        // never from the installed operation.
                        let expected =
                            expected_effective(host_ceilings, declared_ceilings(&vector));
                        prop_assert_eq!(
                            installed.program().as_bounded_read().unwrap().ceilings(),
                            expected
                        );
                        prop_assert_eq!(
                            installed.budget_ceiling(),
                            EchoOperationBudgetV1::new(expected.steps(), expected.read_bytes(), 0)
                        );
                        *outcomes
                            .borrow_mut()
                            .entry("installed".to_owned())
                            .or_default() += 1;
                    }
                    Err(label) => {
                        prop_assert!(
                            [
                                "MalformedCanonicalBytes",
                                "NonCanonical",
                                "InvalidStructure",
                                "UnsupportedProgram",
                                "UnsupportedTargetProfile",
                                "OperationCoordinateMismatch",
                                "BudgetExceedsPolicy",
                            ]
                            .contains(&label.as_str()),
                            "unexpected refusal {}",
                            label
                        );
                        *outcomes.borrow_mut().entry(label).or_default() += 1;
                    }
                }
                Ok(())
            },
        )
        .expect("every admitted installation recovers, and both hosts agree");
    // Witness count: every generated case reached one recorded outcome.
    let outcomes = outcomes.into_inner();
    assert_eq!(
        outcomes.values().sum::<u32>(),
        CASES,
        "outcomes: {outcomes:?}"
    );
    assert!(outcomes.contains_key("installed"), "outcomes: {outcomes:?}");
}

#[test]
fn every_step_and_read_byte_boundary_recovers_or_is_refused_by_both_hosts() {
    // Exhaustive sweep of the unedited package over the boundary values of
    // the host's steps and read bytes and the policy maximum's steps and
    // read bytes: 0, 1, one below the declared value, the declared value,
    // one above, and the maximum.
    let bytes = fixture_bytes();
    let around = |declared: u64| [0, 1, declared - 1, declared, declared + 1, u64::MAX];
    let mut disagreements = Vec::new();
    let mut installed_count = 0;
    for host_steps in around(DECLARED.steps()) {
        for host_read_bytes in around(DECLARED.read_bytes()) {
            for maximum_steps in around(DECLARED.steps()) {
                for maximum_read_bytes in around(DECLARED.read_bytes()) {
                    let case = (
                        host_steps,
                        host_read_bytes,
                        maximum_steps,
                        maximum_read_bytes,
                    );
                    let pinned = EchoOperationAdmissionPolicy::exact(
                        echo_operation_package_id_v1(&bytes).as_hash(),
                        COORDINATE,
                        profile_digest("echo.operation.authority.explicit-read-view/v1"),
                        EchoOperationBudgetV1::new(maximum_steps, maximum_read_bytes, 0),
                    )
                    .with_bounded_read_host_policy(host_policy(
                        [hash32(FIXTURE_TARGET)],
                        EchoOperationBoundedReadCeilingsV1::new(
                            host_steps,
                            u64::MAX,
                            u64::MAX,
                            u64::MAX,
                            host_read_bytes,
                        ),
                    ));
                    let in_memory = install_in_memory(bytes.clone(), &pinned);
                    let with_wal = install_with_wal(bytes.clone(), &pinned);
                    if in_memory != with_wal {
                        disagreements.push((case, "hosts differ"));
                        continue;
                    }
                    if let Ok(installed) = in_memory {
                        installed_count += 1;
                        let recovered = InstalledEchoOperation::from_retained_bytes(
                            &installed.retained_bytes().unwrap(),
                        );
                        if recovered.as_ref() != Ok(&installed) {
                            disagreements.push((case, "recovery differs"));
                        }
                        let expected = expected_effective(
                            EchoOperationBoundedReadCeilingsV1::new(
                                host_steps,
                                u64::MAX,
                                u64::MAX,
                                u64::MAX,
                                host_read_bytes,
                            ),
                            DECLARED,
                        );
                        if installed.program().as_bounded_read().unwrap().ceilings() != expected
                            || installed.budget_ceiling()
                                != EchoOperationBudgetV1::new(
                                    expected.steps(),
                                    expected.read_bytes(),
                                    0,
                                )
                        {
                            disagreements.push((case, "ceilings differ from rule 6"));
                        }
                    }
                }
            }
        }
    }
    assert!(disagreements.is_empty(), "{disagreements:?}");
    assert!(installed_count > 0);
}

/// `count` distinct target identities, the fixture's among them.
fn target_identities(count: usize) -> Vec<[u8; 32]> {
    let mut identities = vec![hash32(FIXTURE_TARGET)];
    identities.extend((1..count as u64).map(|index| {
        let mut identity = [0xee; 32];
        identity[..8].copy_from_slice(&index.to_le_bytes());
        identity
    }));
    identities
}

#[test]
fn target_set_beyond_the_decoder_node_budget_is_refused_when_built() {
    // 1,048,577 identities: one more than the canonical decoder's whole
    // node budget (`MAX_CANONICAL_DECODE_NODES_V1`), so a retained
    // installation naming them could never be decoded by recovery. Before
    // the bound, admission accepted this policy. The constructor now stops
    // one identity past `MAX_SUPPORTED_TARGET_PROFILES`.
    let refused =
        EchoOperationBoundedReadHostPolicyV1::new(target_identities(1_048_577), OPEN_HOST);
    assert_eq!(
        refused.expect_err("the policy is refused").kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

#[test]
fn target_set_at_the_limit_installs_and_recovers_on_both_hosts() {
    // The stated limit, 256 identities, the fixture's among them.
    let bytes = fixture_bytes();
    let pinned = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&bytes).as_hash(),
        COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, 0),
    )
    .with_bounded_read_host_policy(host_policy(target_identities(256), OPEN_HOST));
    let in_memory = install_in_memory(bytes.clone(), &pinned).expect("installs");
    assert_eq!(install_with_wal(bytes, &pinned), Ok(in_memory.clone()));
    assert_eq!(
        InstalledEchoOperation::from_retained_bytes(&in_memory.retained_bytes().unwrap()),
        Ok(in_memory)
    );
}

#[test]
fn target_set_one_over_the_limit_is_refused_when_built() {
    let refused = EchoOperationBoundedReadHostPolicyV1::new(target_identities(257), OPEN_HOST);
    assert_eq!(
        refused.expect_err("the policy is refused").kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

#[test]
fn oversized_package_of_another_kind_is_unsupported_program() {
    // C006 rule 2: any other `package_kind` is `UnsupportedProgram`,
    // whatever its size. `unknown_field` sorts after `package_kind`, so the
    // kind text keeps its offset.
    let vector = edit(padded_to(PACKAGE_CEILING + 1), 9643, b"read", b"pure");
    let pinned = supported(&vector);
    assert_eq!(
        refusal(vector, &pinned),
        EchoOperationArtifactErrorKindV1::UnsupportedProgram
    );
}

#[test]
fn non_minimal_outer_map_length_is_non_canonical_as_ruled() {
    // Pins the ruled mapping of C006 Table 30, as amended during the first
    // implementation: well-formed outer bytes that are not canonical are
    // `NonCanonical`, through the mapping every package kind shares. Here the
    // outer map header `aa` (ten entries) is written in its non-minimal
    // two-byte form `b8 0a`.
    let mut vector = fixture_bytes();
    vector.splice(0..1, [0xb8, 0x0a]);
    let pinned = supported(&vector);
    assert_eq!(
        refusal(vector, &pinned),
        EchoOperationArtifactErrorKindV1::NonCanonical
    );
}

/// Admits `vector` under its own pin and returns the artifact refusal's kind
/// and detail; the detail starts with the outer decoder's category label.
fn outer_refusal(vector: Vec<u8>) -> (EchoOperationArtifactErrorKindV1, String) {
    let pinned = supported(&vector);
    let error = host()
        .admit_echo_operation_package(&pinned, vector)
        .expect_err("the outer bytes are refused");
    let artifact = error.artifact().expect("an artifact refusal");
    (artifact.kind(), artifact.detail().to_owned())
}

// C006 Table 30, as amended: only the outer decoder's `NonCanonical`
// category maps to `NonCanonical`; every other category maps to
// `MalformedCanonicalBytes`. One witness per category a small edit of the
// fixture can produce.

#[test]
fn indefinite_length_outer_map_is_malformed_as_ruled() {
    // `aa` (definite map of ten) becomes `bf` (indefinite map), terminated by
    // `ff`: well-formed CBOR outside the canonical profile, which the decoder
    // reports as `UnsupportedCbor`.
    let mut vector = edit(fixture_bytes(), 0, &[0xaa], &[0xbf]);
    vector.push(0xff);
    let (kind, detail) = outer_refusal(vector);
    assert_eq!(
        kind,
        EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
    );
    assert!(detail.starts_with("unsupported-cbor"), "{detail}");
}

#[test]
fn trailing_outer_byte_is_malformed_as_ruled() {
    let mut vector = fixture_bytes();
    vector.push(0x00);
    let (kind, detail) = outer_refusal(vector);
    assert_eq!(
        kind,
        EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
    );
    assert!(detail.starts_with("trailing-data"), "{detail}");
}

#[test]
fn duplicate_outer_key_is_malformed_as_ruled() {
    // An eleventh entry repeating `"schema": "echo.operation-package/v1"`
    // (bytes 1 to 34) right after the first.
    let fixture = fixture_bytes();
    let mut vector = edit(fixture.clone(), 0, &[0xaa], &[0xab]);
    vector.splice(35..35, fixture[1..35].iter().copied());
    let (kind, detail) = outer_refusal(vector);
    assert_eq!(
        kind,
        EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
    );
    assert!(detail.starts_with("duplicate-map-key"), "{detail}");
}

#[test]
fn invalid_utf8_outer_key_is_malformed_as_ruled() {
    // The first byte of the key text `schema` (offset 2) becomes `ff`.
    let vector = edit(fixture_bytes(), 2, b"s", &[0xff]);
    let (kind, detail) = outer_refusal(vector);
    assert_eq!(
        kind,
        EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
    );
    assert!(detail.starts_with("invalid-utf8"), "{detail}");
}
