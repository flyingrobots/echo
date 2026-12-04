// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1260: the `link` package exactly as the compiler built
//! it, with no byte added by hand. Ambyte `bdf320bb` wrote `effectBound` and
//! `effectKeys` on its Target IR intent, and Echo's checked lowerer copied
//! them into the program envelope as `effect_profile` and `key_declaration`
//! (`tests/fixtures/edict-effect-link-keys`). It is admitted and installed
//! unchanged, commits through one real `tick_once` with an `Applied` receipt
//! entry, and a fresh host recovers it from the WAL without applying it
//! twice.

use super::wal_recovery::wal_dir;
use super::*;

/// The retained bytes, decoded once, with their framed package identity.
fn compiler_package() -> (Vec<u8>, Hash) {
    let bytes = hex::decode(COMPILER_PACKAGE.trim()).expect("retained hex");
    let identity = hash(b"echo:operation-package:v1\0", &bytes);
    (bytes, identity)
}

/// The compiler wrote the profile: the envelope's `effect_profile` carries
/// the compiler's constant bound and the identity of the compiler's key
/// declaration, which the envelope also carries.
#[test]
fn the_compiler_built_link_carries_its_own_profile() {
    let (bytes, _) = compiler_package();
    let mut package = decode_canonical_cbor_v1(&bytes).expect("canonical package");
    let Value::Bytes(envelope) = field(&mut package, "program").clone() else {
        panic!("the program envelope is bytes");
    };
    let mut envelope = decode_canonical_cbor_v1(&envelope).expect("canonical envelope");
    let Value::Bytes(declaration) = field(&mut envelope, "key_declaration").clone() else {
        panic!("the key declaration is bytes");
    };
    let keys = crate::edict_effects::EffectKeyDeclaration::from_canonical_bytes(&declaration)
        .expect("the compiler's declaration decodes")
        .identity();
    let profile = field(&mut envelope, "effect_profile").clone();
    // Canonical bytes compare the maps without regard to field order.
    assert_eq!(
        encode_canonical_cbor_v1(&profile).unwrap(),
        encode_canonical_cbor_v1(&map(vec![
            ("profile", t("ambyte.effect/v1")),
            ("tariff", t(TARIFF)),
            (
                "bound",
                map(vec![
                    ("form", t("constant")),
                    ("units", Value::Integer(i128::from(BOUND))),
                ]),
            ),
            ("keys", id(keys)),
        ]))
        .unwrap()
    );
}

/// The retained package, unchanged, under the link's exact policy.
fn compiler_host(
    wal: Option<TrustedRuntimeWalConfig>,
) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    let (mut host, head) = bare_host(wal);
    let (bytes, identity) = compiler_package();
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
            MAX_RANGE_EDGES,
            NODE_TYPE,
            limits(),
        ))
        .with_maximum_effect_units(BOUND);
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("the compiler-built package is admitted unchanged");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installation recomputes the compiler's U");
    assert_eq!(installed.package_identity(), identity);
    (host, head, installed)
}

/// One real Tick commits the compiler-built link: the derived patch commits,
/// the receipt entry is `Applied`, the graph holds the link, and a fresh host
/// on the same WAL recovers the outcome and commit and applies nothing twice.
#[test]
fn the_compiler_built_link_commits_and_recovers() {
    let dir = wal_dir("compiler-link");
    let (outcome, after, submission, head) = {
        let (mut host, head, installed) =
            compiler_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let bytes = invocation(&host, head, &installed);
        let (invocation_id, patch_digest) = oracle(&host, head, &installed, &bytes);
        let envelope =
            echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                .unwrap();
        let submission = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("durably submitted")
            .submission_id;
        host.tick_once().expect("the Tick runs");

        let outcome = effect_outcome(&host, &submission);
        assert_eq!(outcome.invocation_id(), invocation_id);
        let EchoOperationEffectArmV1::Committed {
            patch_digest: committed,
            ..
        } = *outcome.arm()
        else {
            panic!("the compiler-built link commits: {outcome:?}");
        };
        assert_eq!(committed, patch_digest, "the derived patch committed");
        assert_eq!(outcome.charge().tariff(), TARIFF);
        let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) = outcome.coordinate() else {
            panic!("a Commit coordinate: {outcome:?}");
        };
        let receipt = crate::ProvenanceStore::entry(
            host.provenance(),
            head.worldline_id,
            crate::WorldlineTick::ZERO,
        )
        .expect("the Tick is retained")
        .tick_receipt
        .expect("a scheduler Tick retains its receipt");
        assert_eq!(
            receipt.entries()[coordinate.member_index() as usize].disposition,
            crate::TickReceiptDisposition::Applied
        );
        let after = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis");
        assert_eq!(coordinate.commit_id(), after.commit_id());
        assert!(
            root_store(&host, head)
                .edges_from(&FROM)
                .any(|edge| edge.id == new_edge() && edge.to == TARGET && edge.ty == EDGE_TYPE),
            "the graph holds the link edge"
        );
        (outcome, after, submission, head)
    };

    let (mut fresh, fresh_head) = bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    assert_eq!(fresh_head, head);
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    let basis = fresh
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(basis.state_root(), after.state_root());
    assert_eq!(basis.commit_id(), after.commit_id());
    let links = |host: &TrustedRuntimeHost| {
        root_store(host, head)
            .edges_from(&FROM)
            .filter(|edge| edge.id == new_edge())
            .count()
    };
    assert_eq!(links(&fresh), 1);
    fresh.tick_once().expect("an idle Tick runs");
    assert_eq!(links(&fresh), 1, "never applied twice");
}
