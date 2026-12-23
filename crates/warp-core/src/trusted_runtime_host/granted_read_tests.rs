// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Reads under a grant: who gets the atom, and what everybody else is told.
//! That a compare-and-set accepts the basis, and that a read leaves a log and
//! a worldline with history as they were, is in
//! `tests/file-aperture-host-consumer/granted_read.rs`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use std::error::Error;

use super::*;
use crate::{
    echo_operation_anchored_node_application_basis_v1, make_head_id, make_node_id, make_type_id,
    make_warp_id, AtomPayload, AttachmentValue, EchoBoundedReadAuthorizationV1,
    EchoBoundedReadCapabilityV1, EchoOperationBudgetV1, EngineBuilder, GraphStore, InboxPolicy,
    NodeKey, NodeRecord, PlaybackMode, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead,
    WriterHeadKey,
};

const CONTENT: &[u8] = b"the content";
const PROFILE: Hash = [4; 32];

fn node(label: &str) -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("warp"),
        local_id: make_node_id(label),
    }
}

fn head() -> WriterHeadKey {
    WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([1; 32]),
        head_id: make_head_id("head"),
    }
}

/// A head of the same worldline that the runtime does not hold.
fn unknown_head() -> WriterHeadKey {
    WriterHeadKey {
        head_id: make_head_id("nobody"),
        ..head()
    }
}

fn atom(bytes: Vec<u8>) -> AttachmentValue {
    AttachmentValue::Atom(AtomPayload::new(make_type_id("content"), bytes.into()))
}

/// A host over one worldline, with no policy and no grant.
fn host() -> TrustedRuntimeHost {
    let root = make_node_id("root");
    let mut store = GraphStore::new(make_warp_id("warp"));
    let record = NodeRecord {
        ty: make_type_id("node"),
    };
    for present in ["root", "file", "unlisted", "bare", "portal", "full", "over"] {
        store.insert_node(make_node_id(present), record.clone());
    }
    for (holder, value) in [
        ("file", atom(CONTENT.to_vec())),
        ("unlisted", atom(CONTENT.to_vec())),
        ("portal", AttachmentValue::Descend(make_warp_id("warp"))),
        ("orphan", atom(CONTENT.to_vec())),
        ("full", atom(vec![7; MAX_GRANTED_ATOM_READ_BYTES])),
        ("over", atom(vec![7; MAX_GRANTED_ATOM_READ_BYTES + 1])),
    ] {
        store.set_node_attachment(make_node_id(holder), Some(value));
    }
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(
            head().worldline_id,
            WorldlineState::from_root_store(store.clone(), root).unwrap(),
        )
        .unwrap();
    runtime
        .register_writer_head(WriterHead::with_routing(
            head(),
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .unwrap();
    TrustedRuntimeHost::new(runtime, EngineBuilder::new(store, root).build()).unwrap()
}

fn nodes(worldline_id: WorldlineId, labels: &[&str]) -> EchoBoundedReadAuthorizationV1 {
    let mut nodes: Vec<_> = labels.iter().map(|label| node(label)).collect();
    nodes.sort_by_key(|key| (key.warp_id, key.local_id));
    EchoBoundedReadAuthorizationV1::Nodes {
        worldline_id,
        nodes,
    }
}

fn grant(
    capabilities: &[EchoBoundedReadCapabilityV1],
    authorization: EchoBoundedReadAuthorizationV1,
) -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(capabilities.to_vec(), vec![authorization]).unwrap()
}

const READ: &[EchoBoundedReadCapabilityV1] = &[EchoBoundedReadCapabilityV1::ReadAtoms];

/// Lists every node of the fixture but `unlisted`, and two that do not exist.
fn listing() -> EchoBoundedReadAuthorizationV1 {
    let listed = ["file", "bare", "portal", "orphan", "full", "over", "absent"];
    nodes(head().worldline_id, &listed)
}

fn policy(grant: Hash) -> EchoOperationInvocationAdmissionPolicy {
    EchoOperationInvocationAdmissionPolicy::new(PROFILE, grant, EchoOperationBudgetV1::new(1, 1, 1))
}

/// Installs `grant` with its policy, and returns the identity it is
/// presented by.
fn install(host: &mut TrustedRuntimeHost, grant: EchoBoundedReadGrantV1) -> Hash {
    let identity = grant.identity();
    host.install_bounded_read_admission_v1(policy(identity), grant)
        .unwrap();
    identity
}

fn reader() -> (TrustedRuntimeHost, Hash) {
    let mut host = host();
    let grant = install(&mut host, grant(READ, listing()));
    (host, grant)
}

/// All a caller can observe of a denied read.
fn denial(read: Result<GrantedAtomRead, GrantedAtomReadError>) -> (String, String) {
    let error = read.expect_err("the read is denied");
    assert!(matches!(error, GrantedAtomReadError::Denied), "{error:?}");
    assert!(error.source().is_none());
    (format!("{error:?}"), error.to_string())
}

fn resolutions(host: &TrustedRuntimeHost) -> usize {
    host.runtime().frontier_basis_resolution_count_for_test()
}

#[test]
fn a_covered_node_is_read_with_the_basis_the_host_names_for_it() {
    let (host, grant) = reader();
    let read = host
        .read_atom_under_grant(&grant, head(), node("file"))
        .unwrap();
    assert_eq!(AttachmentValue::Atom(read.atom), atom(CONTENT.to_vec()));
    assert_eq!(read.authority_grant_identity, grant);
    let basis = host
        .echo_operation_evaluation_basis_v1(
            head(),
            echo_operation_anchored_node_application_basis_v1(
                node("file"),
                make_type_id("content"),
                CONTENT,
            ),
        )
        .unwrap();
    assert_eq!(read.evaluation_basis, basis);
}

#[test]
fn a_whole_worldline_grant_covers_every_node_of_that_worldline_and_no_other() {
    let mut host = host();
    let whole = |worldline_id| EchoBoundedReadAuthorizationV1::WholeWorldline { worldline_id };
    let here = install(&mut host, grant(READ, whole(head().worldline_id)));
    host.read_atom_under_grant(&here, head(), node("unlisted"))
        .unwrap();
    denial(host.read_atom_under_grant(&here, head(), node("never")));

    let elsewhere = install(
        &mut host,
        grant(READ, whole(WorldlineId::from_bytes([2; 32]))),
    );
    denial(host.read_atom_under_grant(&elsewhere, head(), node("file")));
}

/// Each reason a read is refused for, on its own host. The contract is that
/// a caller cannot tell them apart.
#[test]
fn every_denial_is_the_same_answer() {
    let (reader, listed) = reader();
    let read = |label: &str| reader.read_atom_under_grant(&listed, head(), node(label));
    let mut denials = vec![
        ("not listed", denial(read("unlisted"))),
        ("neither listed nor there", denial(read("never"))),
        ("listed and not there", denial(read("absent"))),
        ("no attachment", denial(read("bare"))),
        ("no atom", denial(read("portal"))),
        ("an atom without its node", denial(read("orphan"))),
    ];
    for label in ["file", "unlisted", "absent", "over", "never"] {
        let other = reader.read_atom_under_grant(&[8; 32], head(), node(label));
        denials.push(("another grant", denial(other)));
    }

    let mut without_capability = host();
    let powerless = install(&mut without_capability, grant(&[], listing()));
    for label in ["file", "unlisted", "absent", "over", "never"] {
        let refused = without_capability.read_atom_under_grant(&powerless, head(), node(label));
        denials.push(("no ReadAtoms", denial(refused)));
    }

    let without_policy = host();
    let refused = without_policy.read_atom_under_grant(&listed, head(), node("file"));
    denials.push(("no policy", denial(refused)));

    let mut without_document = host();
    without_document.install_echo_operation_action_admission_policy_v1(policy(listed));
    let refused = without_document.read_atom_under_grant(&listed, head(), node("file"));
    denials.push(("a policy without the grant", denial(refused)));

    for (reason, answer) in &denials {
        assert_eq!(answer, &denials[0].1, "{reason}");
    }
}

#[test]
fn authority_is_decided_before_the_state_is_looked_at() {
    let (host, grant) = reader();
    let before = resolutions(&host);
    denial(host.read_atom_under_grant(&grant, head(), node("unlisted")));
    denial(host.read_atom_under_grant(&[8; 32], head(), node("file")));
    // Nor is a failure of the runtime told to a caller without authority.
    denial(host.read_atom_under_grant(&grant, unknown_head(), node("unlisted")));
    denial(host.read_atom_under_grant(&[8; 32], unknown_head(), node("file")));
    assert_eq!(resolutions(&host), before);

    host.read_atom_under_grant(&grant, head(), node("file"))
        .unwrap();
    assert_eq!(resolutions(&host), before + 1);
}

#[test]
fn a_failure_of_the_runtime_is_no_denial_and_does_not_depend_on_the_node() {
    let (host, grant) = reader();
    let failure = |label| {
        let error = host
            .read_atom_under_grant(&grant, unknown_head(), node(label))
            .unwrap_err();
        assert!(
            matches!(&error, GrantedAtomReadError::Runtime(error)
                if matches!(**error, RuntimeError::UnknownHead(_))),
            "{error:?}"
        );
        (format!("{error:?}"), error.to_string())
    };
    assert_eq!(failure("file"), failure("absent"));
    assert_eq!(failure("file"), failure("over"));
}

#[test]
fn an_atom_of_the_limit_is_read_and_a_longer_one_is_refused() {
    let (host, grant) = reader();
    let read = |label| host.read_atom_under_grant(&grant, head(), node(label));
    let full = read("full").unwrap();
    assert_eq!(full.atom.bytes.len(), 1024 * 1024);
    let error = read("over").unwrap_err();
    assert!(
        matches!(error, GrantedAtomReadError::TooLarge { limit } if limit == 1024 * 1024),
        "{error:?}"
    );
}

#[test]
fn the_policy_admits_the_grant_it_names_and_no_other() {
    let mut host = host();
    assert!(!host.admits_authority_grant(&[8; 32]));
    // The grant of a fixed operation is an identity without a document.
    host.install_echo_operation_action_admission_policy_v1(policy([8; 32]));
    assert!(host.admits_authority_grant(&[8; 32]));
    assert!(!host.admits_authority_grant(&[9; 32]));

    // A policy that replaces another takes the earlier grant with it.
    let listed = install(&mut host, grant(READ, listing()));
    assert!(host.admits_authority_grant(&listed));
    assert!(!host.admits_authority_grant(&[8; 32]));
    host.install_echo_operation_action_admission_policy_v1(policy([8; 32]));
    assert!(!host.admits_authority_grant(&listed));
    denial(host.read_atom_under_grant(&listed, head(), node("file")));
    denial(host.read_atom_under_grant(&[8; 32], head(), node("file")));
}
