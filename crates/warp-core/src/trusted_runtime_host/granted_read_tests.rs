// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Reads under a grant: who gets the atom, what everybody else is told, and
//! how far the basis of a read carries. [`discovery`] has the same for
//! whether a node is there. That a read leaves a log and a
//! worldline with history as they were is in
//! `tests/file-aperture-host-consumer/granted_read.rs`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

mod discovery;

use std::error::Error;

use super::host_session_tests::LogDir;
use super::*;
use crate::causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget};
use crate::{
    echo_operation_action_envelope_v1, echo_operation_anchored_node_application_basis_v1,
    echo_operation_atom_value_digest_v1,
    echo_operation_create_if_absent_target_profile_identity_v1, echo_operation_package_id_v1,
    echo_operation_target_profile_identity_v1, make_head_id, make_node_id, make_type_id,
    make_warp_id, AtomPayload, AttachmentKey, AttachmentValue, EchoBoundedReadAuthorizationV1,
    EchoBoundedReadCapabilityV1, EchoOperationBudgetV1, EchoOperationInvocation,
    EchoOperationObstructionKindV1, EchoOperationProgram, EchoOperationSemanticClosure,
    EngineBuilder, ExecutableOperationPackage, GraphStore, InboxPolicy, IngressTarget, NodeKey,
    NodeRecord, PlaybackMode, WarpInstance, WarpState, WorldlineId, WorldlineRuntime,
    WorldlineState, WriterHead, WriterHeadKey,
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
        let source = error.source().expect("what failed").to_string();
        assert!(
            !error.to_string().contains(&source),
            "{error} says {source}"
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

const OPERATION: &str = "granted-read.Replace.v1";
const CREATION: &str = "granted-read.Create.v1";

/// The two worldlines of [`operating_host`], and what `file` holds in the
/// root warp and in the child warp of each.
const WORLDLINES: [([u8; 32], &[u8], &[u8]); 2] = [
    ([1; 32], b"first root", b"first child"),
    ([2; 32], b"second root", b"second child"),
];

fn in_child(label: &str) -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("child"),
        local_id: make_node_id(label),
    }
}

/// A second writer head of the first worldline.
fn other_head() -> WriterHeadKey {
    WriterHeadKey {
        head_id: make_head_id("second"),
        ..head()
    }
}

/// A root warp with a portal to a child warp. Both have a node `file`.
fn two_warps(in_root: &[u8], in_child: &[u8]) -> (WarpState, GraphStore) {
    let record = NodeRecord {
        ty: make_type_id("node"),
    };
    let mut store = GraphStore::new(make_warp_id("warp"));
    for present in ["root", "file", "other", "foreign", "portal"] {
        store.insert_node(make_node_id(present), record.clone());
    }
    let foreign = AtomPayload::new(make_type_id("another type"), CONTENT.to_vec().into());
    for (holder, value) in [
        ("file", atom(in_root.to_vec())),
        ("other", atom(CONTENT.to_vec())),
        ("foreign", AttachmentValue::Atom(foreign)),
        ("portal", AttachmentValue::Descend(make_warp_id("child"))),
        ("orphan", atom(CONTENT.to_vec())),
    ] {
        store.set_node_attachment(make_node_id(holder), Some(value));
    }
    let mut inner = GraphStore::new(make_warp_id("child"));
    for present in ["child root", "file"] {
        inner.insert_node(make_node_id(present), record.clone());
    }
    inner.set_node_attachment(make_node_id("file"), Some(atom(in_child.to_vec())));
    let mut state = WarpState::new();
    state.upsert_instance(
        WarpInstance {
            warp_id: make_warp_id("warp"),
            root_node: make_node_id("root"),
            parent: None,
        },
        store.clone(),
    );
    state.upsert_instance(
        WarpInstance {
            warp_id: make_warp_id("child"),
            root_node: make_node_id("child root"),
            parent: Some(AttachmentKey::node_alpha(node("portal"))),
        },
        inner,
    );
    (state, store)
}

/// A host over two worldlines that can run a compare-and-set, with a grant
/// for all of both.
struct Operating {
    host: TrustedRuntimeHost,
    grant: Hash,
    operation: InstalledEchoOperation,
    creation: InstalledEchoOperation,
}

fn operation_budget() -> EchoOperationBudgetV1 {
    EchoOperationBudgetV1::new(64, 65_536, 65_536)
}

/// Installs a package of one operation, `program` at `coordinate`.
fn install_operation(
    host: &mut TrustedRuntimeHost,
    coordinate: &str,
    target_profile: Hash,
    program: EchoOperationProgram,
) -> InstalledEchoOperation {
    let package = ExecutableOperationPackage::new(
        coordinate,
        "granted-read.Obstruction/v1",
        EchoOperationSemanticClosure::new(
            [1; 32],
            [2; 32],
            [3; 32],
            [5; 32],
            "granted-read.Schema.v1",
            [6; 32],
            "granted-read.Lawpack.v1",
            [7; 32],
        ),
        target_profile,
        PROFILE,
        operation_budget(),
        program,
    )
    .to_canonical_bytes()
    .unwrap();
    let admission = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&package).as_hash(),
        coordinate,
        PROFILE,
        operation_budget(),
    );
    let admitted = host
        .admit_echo_operation_package(&admission, package)
        .unwrap();
    host.install_admitted_echo_operation_package(admitted)
        .unwrap()
}

fn operating_host(log: TrustedRuntimeWalConfig) -> Operating {
    let mut runtime = WorldlineRuntime::new();
    for (worldline, in_root, in_child) in WORLDLINES {
        let (state, _) = two_warps(in_root, in_child);
        runtime
            .register_worldline(
                WorldlineId::from_bytes(worldline),
                WorldlineState::new(state, node("root")).unwrap(),
            )
            .unwrap();
    }
    let second_worldline = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes([2; 32]),
        ..head()
    };
    for (key, default) in [
        (head(), true),
        (other_head(), false),
        (second_worldline, true),
    ] {
        runtime
            .register_writer_head(WriterHead::with_routing(
                key,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                default,
            ))
            .unwrap();
    }
    let (_, store) = two_warps(WORLDLINES[0].1, WORLDLINES[0].2);
    let engine = EngineBuilder::new(store, make_node_id("root")).build();
    let mut host = TrustedRuntimeHost::new(runtime, engine).unwrap();
    host.enable_runtime_wal(log).unwrap();

    let operation = install_operation(
        &mut host,
        OPERATION,
        echo_operation_target_profile_identity_v1(),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id("node"),
            make_type_id("content"),
            1024,
        ),
    );
    let creation = install_operation(
        &mut host,
        CREATION,
        echo_operation_create_if_absent_target_profile_identity_v1(),
        EchoOperationProgram::anchored_node_attachment_create_if_absent(
            make_type_id("node"),
            make_type_id("content"),
            1024,
        ),
    );

    let mut operating = Operating {
        host,
        grant: [0; 32],
        operation,
        creation,
    };
    operating.present(READ);
    operating
}

impl Operating {
    /// Installs a grant of `capabilities` over both worldlines, and presents
    /// it from here on.
    fn present(&mut self, capabilities: &[EchoBoundedReadCapabilityV1]) {
        let whole =
            WORLDLINES.map(
                |(worldline, _, _)| EchoBoundedReadAuthorizationV1::WholeWorldline {
                    worldline_id: WorldlineId::from_bytes(worldline),
                },
            );
        let document = EchoBoundedReadGrantV1::new(capabilities.to_vec(), whole.to_vec()).unwrap();
        self.grant = document.identity();
        let policy =
            EchoOperationInvocationAdmissionPolicy::new(PROFILE, self.grant, operation_budget());
        self.host
            .install_bounded_read_admission_v1(policy, document)
            .unwrap();
    }

    fn read(&self, head: WriterHeadKey, node: NodeKey) -> GrantedAtomRead {
        self.host
            .read_atom_under_grant(&self.grant, head, node)
            .unwrap()
    }

    /// Submits a compare-and-set of `node` to `head` on the basis of `read`.
    fn submit(&mut self, head: WriterHeadKey, node: NodeKey, read: &GrantedAtomRead) -> Hash {
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.operation.package_id(),
            self.operation.operation_coordinate(),
            read.evaluation_basis,
            read.authority_grant_identity,
            operation_budget(),
            node,
            echo_operation_atom_value_digest_v1(read.atom.type_id, &read.atom.bytes),
            b"replaced".to_vec(),
        )
        .to_canonical_bytes()
        .unwrap();
        self.submit_invocation(head, invocation)
    }

    fn submit_invocation(&mut self, head: WriterHeadKey, invocation: Vec<u8>) -> Hash {
        let target = IngressTarget::ExactHead { key: head };
        let envelope = echo_operation_action_envelope_v1(target, invocation).unwrap();
        self.host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .unwrap()
            .submission_id
    }

    /// As [`Self::submit`], settled by one Tick. `None` when it committed.
    fn refusal(
        &mut self,
        head: WriterHeadKey,
        node: NodeKey,
        read: &GrantedAtomRead,
    ) -> Option<EchoOperationObstructionKindV1> {
        let submission = self.submit(head, node, read);
        self.settled(submission)
    }

    /// Settles `submission` by one Tick. `None` when it committed.
    fn settled(&mut self, submission: Hash) -> Option<EchoOperationObstructionKindV1> {
        self.host.tick_once().unwrap();
        match self.host.echo_operation_action_outcome_v1(&submission) {
            Some(EchoOperationActionOutcomeV1::Committed(_)) => None,
            Some(EchoOperationActionOutcomeV1::Obstructed(refused)) => Some(refused.kind()),
            other => panic!("{other:?}"),
        }
    }

    fn write_another_node(&mut self) {
        let other = self.read(head(), node("other"));
        assert_eq!(self.refusal(head(), node("other"), &other), None);
    }

    fn root_hashes(&self) -> usize {
        let frontier = self.host.runtime().worldlines().get(&head().worldline_id);
        frontier
            .unwrap()
            .state()
            .state_root_computation_count_for_test()
    }
}

#[test]
fn a_node_is_read_in_its_own_warp_of_the_heads_own_worldline() {
    let operating = operating_host(TrustedRuntimeWalConfig::in_memory());
    for (worldline, in_root, in_the_child) in WORLDLINES {
        let head = WriterHeadKey {
            worldline_id: WorldlineId::from_bytes(worldline),
            ..head()
        };
        for (key, bytes) in [(node("file"), in_root), (in_child("file"), in_the_child)] {
            let read = operating.read(head, key);
            assert_eq!(&read.atom.bytes[..], bytes);
            let basis = operating
                .host
                .echo_operation_evaluation_basis_v1(
                    head,
                    echo_operation_anchored_node_application_basis_v1(
                        key,
                        make_type_id("content"),
                        bytes,
                    ),
                )
                .unwrap();
            assert_eq!(read.evaluation_basis, basis);
        }
    }
}

/// Another node's commit leaves the basis of a root-warp node valid. For a
/// node of a child warp any Tick of the worldline ends it.
#[test]
fn a_basis_in_a_child_warp_ends_with_the_next_commit_of_its_worldline() {
    let changed = Some(EchoOperationObstructionKindV1::BasisChanged);
    for (key, after_another_commit) in [(node("file"), None), (in_child("file"), changed)] {
        let mut at_once = operating_host(TrustedRuntimeWalConfig::in_memory());
        let read = at_once.read(head(), key);
        assert_eq!(at_once.refusal(head(), key, &read), None);

        let mut later = operating_host(TrustedRuntimeWalConfig::in_memory());
        let read = later.read(head(), key);
        later.write_another_node();
        assert_eq!(later.refusal(head(), key, &read), after_another_commit);
    }
}

#[test]
fn a_basis_is_refused_under_another_writer_head_than_it_was_read_under() {
    let mut operating = operating_host(TrustedRuntimeWalConfig::in_memory());
    let read = operating.read(other_head(), node("file"));
    assert_eq!(
        operating.refusal(head(), node("file"), &read),
        Some(EchoOperationObstructionKindV1::BasisChanged)
    );
}

/// The read returns an atom of any type. An operation replaces only its own.
#[test]
fn an_atom_of_another_type_is_read_and_the_operation_still_refuses_it() {
    let mut operating = operating_host(TrustedRuntimeWalConfig::in_memory());
    let read = operating.read(head(), node("foreign"));
    assert_eq!(read.atom.type_id, make_type_id("another type"));
    assert_eq!(
        operating.refusal(head(), node("foreign"), &read),
        Some(EchoOperationObstructionKindV1::AttachmentTypeMismatch)
    );
}

/// The commit is in the log, and the host that failed to sync it took it back.
#[test]
fn after_a_failed_sync_the_live_host_and_the_next_one_read_different_bytes() {
    let log = LogDir::new("granted-read");
    let open = || operating_host(TrustedRuntimeWalConfig::filesystem(&log.0));
    let mut live = open();
    let before = live.read(head(), node("file"));
    live.submit(head(), node("file"), &before);
    live.host
        .inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
            FilesystemWalFaultTarget::CommitMarkerSync,
        ))
        .unwrap();
    live.host.tick_once().unwrap_err();
    assert_eq!(live.read(head(), node("file")), before);
    drop(live);

    let next = open().read(head(), node("file"));
    assert_eq!(&next.atom.bytes[..], b"replaced");
}

/// Only a state without the root of a last commit is hashed, and then for
/// every authorized read, whatever its answer.
#[test]
fn an_authorized_read_hashes_the_state_only_when_no_commit_left_its_root() {
    let (host, grant) = reader();
    let hashes = || {
        let frontier = host.runtime().worldlines().get(&head().worldline_id);
        frontier
            .unwrap()
            .state()
            .state_root_computation_count_for_test()
    };
    let at_first = hashes();
    for (reads, label) in (1..).zip(["file", "absent", "over"]) {
        drop(host.read_atom_under_grant(&grant, head(), node(label)));
        assert_eq!(hashes(), at_first + reads, "{label}");
    }
    denial(host.read_atom_under_grant(&grant, head(), node("unlisted")));
    assert_eq!(hashes(), at_first + 3);

    let mut operating = operating_host(TrustedRuntimeWalConfig::in_memory());
    operating.write_another_node();
    let after_commit = operating.root_hashes();
    operating.read(head(), node("file"));
    assert_eq!(operating.root_hashes(), after_commit);
}
