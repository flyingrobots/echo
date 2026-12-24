#![allow(clippy::expect_used, clippy::panic)]
// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! External-consumer witnesses for Echo-owned executable operation semantics.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use bytes::Bytes;
use echo_edict_canonical::{decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1};
use warp_core::causal_wal::{
    AffectedFrontier, AffectedFrontierKind, Lsn, PayloadCodecId, PayloadSchemaId,
    WalAppendAuthority, WalBuildError, WalDurabilityMode, WalRecordKind, WalSegmentId,
    WalTransactionBuilder, WalTransactionId, WalTransactionKind, WalValidationError, WriterEpochId,
};
#[cfg(feature = "host_test")]
use warp_core::causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget, WalTickDecision};
#[cfg(feature = "host_test")]
use warp_core::EchoOperationCommitErrorV1;
use warp_core::{
    make_head_id, make_node_id, make_type_id, make_warp_id, AdmittedExecutableOperationPackage,
    AtomPayload, AttachmentValue, EchoOperationActionOutcomeV1, EchoOperationAdmissionErrorKind,
    EchoOperationAdmissionPolicy, EchoOperationAnchoredNodeOccupancyV1,
    EchoOperationApplicationBasisV1, EchoOperationArtifactErrorKindV1, EchoOperationBudgetV1,
    EchoOperationInvocation, EchoOperationInvocationAdmissionErrorKind,
    EchoOperationInvocationAdmissionPolicy, EchoOperationObstructionKindV1,
    EchoOperationPreparationV1, EchoOperationProgram, EchoOperationSemanticClosure,
    EchoOperationTerminalPostureV1, EngineBuilder, ExecutableOperationPackage, GraphStore,
    HeadEligibility, InboxPolicy, IngressTarget, InstalledEchoOperation, NodeKey, NodeRecord,
    PlaybackMode, RuntimeError, RuntimeWalActivationGap, SchedulerKind, TrustedRuntimeHost,
    TrustedRuntimeHostError, TrustedRuntimeWalConfig, TrustedRuntimeWalError, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey, ACTION_BATCH_CANDIDATE_LIMIT_V1,
};

const OPERATION_COORDINATE: &str = "echo.fixture.SetAnchoredAtom.v1";
const CREATE_OPERATION_COORDINATE: &str = "echo.fixture.CreateAnchoredAtomIfAbsent.v1";
static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempWalDir(PathBuf);

impl TempWalDir {
    fn new() -> Self {
        let root = PathBuf::from("target").join("warp-core-test-tmp");
        fs::create_dir_all(&root).expect("the test WAL fixture root is creatable");
        for _ in 0..1024 {
            let ordinal = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("echo-executable-operation-wal-{ordinal}"));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!(
                    "failed to create executable-operation WAL fixture {}: {error}",
                    path.display()
                ),
            }
        }
        panic!("exhausted deterministic executable-operation WAL fixture attempts");
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Runs `act` while nobody can read the log's segment. It can be written.
    #[cfg(all(unix, feature = "host_test"))]
    fn while_unreadable<T>(&self, act: impl FnOnce() -> T) -> T {
        use std::os::unix::fs::PermissionsExt;
        let segment =
            warp_core::causal_wal::canonical_segment_path(self.path(), WalSegmentId::from_raw(1));
        let set_mode = |mode| {
            fs::set_permissions(&segment, fs::Permissions::from_mode(mode))
                .expect("the mode is set");
        };
        set_mode(0o200);
        assert!(
            fs::read(&segment).is_err(),
            "this test needs a user whom file modes bind"
        );
        let result = act();
        set_mode(0o600);
        result
    }

    /// Copies this WAL directory into the fresh directory `snapshot`, file
    /// by file: a snapshot of the log as it stands.
    #[cfg(feature = "host_test")]
    fn copy_into(&self, snapshot: &Self) {
        fn copy(from: &Path, to: &Path) {
            for entry in fs::read_dir(from).expect("the WAL directory lists") {
                let entry = entry.expect("a WAL entry");
                let target = to.join(entry.file_name());
                if entry.file_type().expect("a file type").is_dir() {
                    fs::create_dir_all(&target).expect("the subdirectory is creatable");
                    copy(&entry.path(), &target);
                } else {
                    fs::copy(entry.path(), &target).expect("the WAL file copies");
                }
            }
        }
        copy(self.path(), snapshot.path());
    }

    /// The length of the WAL's only segment file.
    #[cfg(feature = "host_test")]
    fn segment_length(&self) -> u64 {
        let mut files = fs::read_dir(self.0.join("segments"))
            .expect("the segment directory reads")
            .map(|entry| {
                entry
                    .and_then(|entry| entry.metadata())
                    .expect("the segment file has metadata")
                    .len()
            });
        let length = files.next().expect("one segment");
        assert!(files.next().is_none(), "one segment");
        length
    }
}

impl Drop for TempWalDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn digest(label: &str) -> [u8; 32] {
    *blake3::hash(label.as_bytes()).as_bytes()
}

fn operation_wal_builder(
    label: &str,
    kind: WalTransactionKind,
    authority: WalAppendAuthority,
) -> WalTransactionBuilder {
    WalTransactionBuilder::new(
        WriterEpochId::from_hash(digest("operation-wal-writer")),
        WalSegmentId::from_raw(1),
        WalTransactionId::from_hash(digest(label)),
        kind,
        authority,
        Lsn::from_raw(0),
        digest("operation-wal-previous-frame"),
        digest("operation-wal-previous-commit"),
        WalDurabilityMode::StrictFilesystem,
        PayloadCodecId::from_hash(digest("operation-wal-codec")),
        PayloadSchemaId::from_hash(digest("operation-wal-schema")),
        1,
        1,
        digest("operation-wal-domain"),
    )
}

fn operation_frontier(kind: AffectedFrontierKind, label: &str) -> AffectedFrontier {
    AffectedFrontier {
        kind,
        before_digest: digest(&format!("{label}:before")),
        after_digest: digest(&format!("{label}:after")),
    }
}

fn fixture_host() -> (TrustedRuntimeHost, WriterHeadKey, NodeKey) {
    let (host, head_key, nodes) = fixture_host_with_independent_nodes(1);
    (
        host,
        head_key,
        *nodes.first().expect("the fixture contains its root node"),
    )
}

fn fixture_host_with_independent_nodes(
    node_count: usize,
) -> (TrustedRuntimeHost, WriterHeadKey, Vec<NodeKey>) {
    fixture_host_with_independent_nodes_and_state(node_count, |state| state)
}

fn fixture_host_with_independent_nodes_and_state(
    node_count: usize,
    configure: impl FnOnce(WorldlineState) -> WorldlineState,
) -> (TrustedRuntimeHost, WriterHeadKey, Vec<NodeKey>) {
    fixture_host_with_attachment_and_state(
        node_count,
        Some(AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from_static(b"before"),
        ))),
        configure,
    )
}

fn fixture_host_with_attachment(
    node_count: usize,
    attachment: Option<AttachmentValue>,
) -> (TrustedRuntimeHost, WriterHeadKey, Vec<NodeKey>) {
    fixture_host_with_attachment_and_state(node_count, attachment, |state| state)
}

fn fixture_host_with_attachment_and_state(
    node_count: usize,
    attachment: Option<AttachmentValue>,
    configure: impl FnOnce(WorldlineState) -> WorldlineState,
) -> (TrustedRuntimeHost, WriterHeadKey, Vec<NodeKey>) {
    assert!(node_count > 0, "the fixture must retain one root node");
    let warp_id = make_warp_id("operation-fixture");
    let root_id = make_node_id("operation-fixture-root");
    let node_type = make_type_id("operation-fixture-node");
    let nodes = (0..node_count)
        .map(|index| NodeKey {
            warp_id,
            local_id: if index == 0 {
                root_id
            } else {
                make_node_id(&format!("operation-fixture-node-{index}"))
            },
        })
        .collect::<Vec<_>>();
    let mut store = GraphStore::new(warp_id);
    for node in &nodes {
        store.insert_node(node.local_id, NodeRecord { ty: node_type });
        store.set_node_attachment(node.local_id, attachment.clone());
    }
    let state = configure(
        WorldlineState::from_root_store(store, root_id)
            .expect("the fixture state has one lawful root"),
    );
    let (host, head_key) = fixture_runtime_host(state);
    (host, head_key, nodes)
}

fn fixture_runtime_host(state: WorldlineState) -> (TrustedRuntimeHost, WriterHeadKey) {
    let worldline_id = WorldlineId::from_bytes(digest("operation-fixture-worldline"));
    let head_key = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("operation-fixture-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(worldline_id, state)
        .expect("the fixture worldline registers");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head_key,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .expect("the fixture writer registers");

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
    let host = TrustedRuntimeHost::new(runtime, engine)
        .expect("the trusted Echo runtime host initializes");
    (host, head_key)
}

fn fixture_host_with_two_worldlines() -> (TrustedRuntimeHost, WriterHeadKey, WriterHeadKey, NodeKey)
{
    let warp_id = make_warp_id("operation-fixture");
    let node_id = make_node_id("operation-fixture-root");
    let node = NodeKey {
        warp_id,
        local_id: node_id,
    };
    let mut store = GraphStore::new(warp_id);
    store.insert_node(
        node_id,
        NodeRecord {
            ty: make_type_id("operation-fixture-node"),
        },
    );
    store.set_node_attachment(
        node_id,
        Some(AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from_static(b"before"),
        ))),
    );
    let state = WorldlineState::from_root_store(store, node_id)
        .expect("the fixture state has one lawful root");
    let first_head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes(digest("operation-fixture-worldline-first")),
        head_id: make_head_id("operation-fixture-writer"),
    };
    let second_head = WriterHeadKey {
        worldline_id: WorldlineId::from_bytes(digest("operation-fixture-worldline-second")),
        head_id: make_head_id("operation-fixture-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    for head in [first_head, second_head] {
        runtime
            .register_worldline(head.worldline_id, state.clone())
            .expect("the fixture worldline registers");
        runtime
            .register_writer_head(WriterHead::with_routing(
                head,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .expect("the fixture writer registers");
    }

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
    let host = TrustedRuntimeHost::new(runtime, engine)
        .expect("the trusted Echo runtime host initializes");
    (host, first_head, second_head, node)
}

/// Like [`fixture_host`], but the warp-scoped store also contains a second,
/// bare node -- present, but with no alpha attachment set -- at
/// `second_node_local_id`, typed `second_node_type`. Used to exercise
/// create-from-absence's ADR 0024 "existing node, absent attachment" and
/// "existing node, wrong type" refusal paths, which the standard fixture's
/// single fully-populated node cannot reach.
fn fixture_host_with_bare_node(
    second_node_local_id: warp_core::NodeId,
    second_node_type: warp_core::TypeId,
    second_attachment: Option<(warp_core::TypeId, &'static [u8])>,
) -> (TrustedRuntimeHost, WriterHeadKey, NodeKey, NodeKey) {
    fixture_host_with_bare_node_and_policy(
        second_node_local_id,
        second_node_type,
        second_attachment,
        InboxPolicy::AcceptAll,
    )
}

fn fixture_host_with_bare_node_and_policy(
    second_node_local_id: warp_core::NodeId,
    second_node_type: warp_core::TypeId,
    second_attachment: Option<(warp_core::TypeId, &'static [u8])>,
    inbox_policy: InboxPolicy,
) -> (TrustedRuntimeHost, WriterHeadKey, NodeKey, NodeKey) {
    let warp_id = make_warp_id("operation-fixture");
    let node_id = make_node_id("operation-fixture-root");
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let node = NodeKey {
        warp_id,
        local_id: node_id,
    };
    let second_node = NodeKey {
        warp_id,
        local_id: second_node_local_id,
    };
    let mut store = GraphStore::new(warp_id);
    store.insert_node(node_id, NodeRecord { ty: node_type });
    store.set_node_attachment(
        node_id,
        Some(AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"before"),
        ))),
    );
    store.insert_node(
        second_node_local_id,
        NodeRecord {
            ty: second_node_type,
        },
    );
    if let Some((second_attachment_type, second_attachment_bytes)) = second_attachment {
        store.set_node_attachment(
            second_node_local_id,
            Some(AttachmentValue::Atom(AtomPayload::new(
                second_attachment_type,
                Bytes::from_static(second_attachment_bytes),
            ))),
        );
    }
    let state = WorldlineState::from_root_store(store, node_id)
        .expect("the fixture state has one lawful root");
    let worldline_id = WorldlineId::from_bytes(digest("operation-fixture-worldline"));
    let head_key = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("operation-fixture-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(worldline_id, state)
        .expect("the fixture worldline registers");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head_key,
            PlaybackMode::Play,
            inbox_policy,
            None,
            true,
        ))
        .expect("the fixture writer registers");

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
    let host = TrustedRuntimeHost::new(runtime, engine)
        .expect("the trusted Echo runtime host initializes");
    (host, head_key, node, second_node)
}

/// Like [`fixture_host`], but the warp-scoped store also contains an
/// *orphaned* alpha attachment -- present at `orphan_local_id` with no
/// corresponding `NodeRecord` -- reachable because
/// `GraphStore::set_node_attachment` does not require the owning node to
/// exist. Used to exercise create-from-absence's PR #686 review finding #2
/// (CodeRabbit + Codex): a node that is absent must not be treated as fully
/// absent when its attachment slot is independently occupied.
fn fixture_host_with_orphan_attachment(
    orphan_local_id: warp_core::NodeId,
    orphan_attachment_type: warp_core::TypeId,
    orphan_bytes: &[u8],
) -> (TrustedRuntimeHost, WriterHeadKey, NodeKey, NodeKey) {
    let warp_id = make_warp_id("operation-fixture");
    let node_id = make_node_id("operation-fixture-root");
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let node = NodeKey {
        warp_id,
        local_id: node_id,
    };
    let orphan_node = NodeKey {
        warp_id,
        local_id: orphan_local_id,
    };
    let mut store = GraphStore::new(warp_id);
    store.insert_node(node_id, NodeRecord { ty: node_type });
    store.set_node_attachment(
        node_id,
        Some(AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"before"),
        ))),
    );
    store.set_node_attachment(
        orphan_local_id,
        Some(AttachmentValue::Atom(AtomPayload::new(
            orphan_attachment_type,
            Bytes::copy_from_slice(orphan_bytes),
        ))),
    );
    let state = WorldlineState::from_root_store(store, node_id)
        .expect("the fixture state has one lawful root");
    let worldline_id = WorldlineId::from_bytes(digest("operation-fixture-worldline"));
    let head_key = WriterHeadKey {
        worldline_id,
        head_id: make_head_id("operation-fixture-writer"),
    };
    let mut runtime = WorldlineRuntime::new();
    runtime
        .register_worldline(worldline_id, state)
        .expect("the fixture worldline registers");
    runtime
        .register_writer_head(WriterHead::with_routing(
            head_key,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        ))
        .expect("the fixture writer registers");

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
    let host = TrustedRuntimeHost::new(runtime, engine)
        .expect("the trusted Echo runtime host initializes");
    (host, head_key, node, orphan_node)
}

fn semantic_closure() -> EchoOperationSemanticClosure {
    EchoOperationSemanticClosure::new(
        digest("fixture-edict-source"),
        digest("edict-semantic-identity"),
        digest("fixture-edict-core"),
        digest("fixture-echo-target-ir"),
        "echo.fixture.GraphSchema.v1",
        digest("fixture-graph-schema"),
        "echo.fixture.Lawpack.v1",
        digest("fixture-lawpack"),
    )
}

fn operation_package(
    node_type: warp_core::TypeId,
    attachment_type: warp_core::TypeId,
) -> ExecutableOperationPackage {
    operation_package_at(OPERATION_COORDINATE, node_type, attachment_type)
}

fn operation_package_at(
    operation_coordinate: &str,
    node_type: warp_core::TypeId,
    attachment_type: warp_core::TypeId,
) -> ExecutableOperationPackage {
    ExecutableOperationPackage::new(
        operation_coordinate,
        "echo.fixture.OperationObstruction/v1",
        semantic_closure(),
        warp_core::echo_operation_target_profile_identity_v1(),
        digest("fixture-authority-profile"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            node_type,
            attachment_type,
            1_024,
        ),
    )
}

fn creation_operation_package(
    node_type: warp_core::TypeId,
    attachment_type: warp_core::TypeId,
) -> ExecutableOperationPackage {
    ExecutableOperationPackage::new(
        CREATE_OPERATION_COORDINATE,
        "echo.fixture.AlreadyExists/v1",
        semantic_closure(),
        warp_core::echo_operation_create_if_absent_target_profile_identity_v1(),
        digest("fixture-authority-profile"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        EchoOperationProgram::anchored_node_attachment_create_if_absent(
            node_type,
            attachment_type,
            1_024,
        ),
    )
}

fn install_fixture_operation(host: &mut TrustedRuntimeHost) -> InstalledEchoOperation {
    install_fixture_operation_at(host, OPERATION_COORDINATE)
}

fn install_fixture_operation_at(
    host: &mut TrustedRuntimeHost,
    operation_coordinate: &str,
) -> InstalledEchoOperation {
    let admitted = admit_fixture_operation_at(host, operation_coordinate);
    host.install_admitted_echo_operation_package(admitted)
        .expect("the admitted fixture package installs")
}

#[cfg(feature = "host_test")]
fn admit_fixture_operation(host: &TrustedRuntimeHost) -> AdmittedExecutableOperationPackage {
    admit_fixture_operation_at(host, OPERATION_COORDINATE)
}

fn admit_fixture_operation_at(
    host: &TrustedRuntimeHost,
    operation_coordinate: &str,
) -> AdmittedExecutableOperationPackage {
    let package_bytes = operation_package_at(
        operation_coordinate,
        make_type_id("operation-fixture-node"),
        make_type_id("operation-fixture-atom"),
    )
    .to_canonical_bytes()
    .expect("fixture package encodes");
    let package_id = warp_core::echo_operation_package_id_v1(&package_bytes);
    host.admit_echo_operation_package(
        &EchoOperationAdmissionPolicy::exact(
            package_id.as_hash(),
            operation_coordinate,
            digest("fixture-authority-profile"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
        ),
        package_bytes,
    )
    .expect("the exact fixture package is admitted")
}

fn install_fixture_creation_operation(host: &mut TrustedRuntimeHost) -> InstalledEchoOperation {
    let package_bytes = creation_operation_package(
        make_type_id("operation-fixture-node"),
        make_type_id("operation-fixture-atom"),
    )
    .to_canonical_bytes()
    .expect("fixture creation package encodes");
    let package_id = warp_core::echo_operation_package_id_v1(&package_bytes);
    let admitted = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                CREATE_OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            package_bytes,
        )
        .expect("the exact fixture creation package is admitted");
    host.install_admitted_echo_operation_package(admitted)
        .expect("the admitted fixture creation package installs")
}

fn application_basis() -> EchoOperationApplicationBasisV1 {
    warp_core::echo_operation_anchored_node_application_basis_v1(
        NodeKey {
            warp_id: make_warp_id("operation-fixture"),
            local_id: make_node_id("operation-fixture-root"),
        },
        make_type_id("operation-fixture-atom"),
        b"before",
    )
}

fn invocation_policy() -> EchoOperationInvocationAdmissionPolicy {
    EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    )
}

fn canonical_invocation(
    installed: &InstalledEchoOperation,
    basis: warp_core::EchoOperationEvaluationBasisV1,
    node: NodeKey,
    expected_value_digest: [u8; 32],
    replacement: Vec<u8>,
    budget: EchoOperationBudgetV1,
) -> Vec<u8> {
    EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        basis,
        digest("fixture-authority-grant"),
        budget,
        node,
        expected_value_digest,
        replacement,
    )
    .to_canonical_bytes()
    .expect("fixture invocation encodes canonically")
}

fn action_invocation(
    host: &TrustedRuntimeHost,
    installed: &InstalledEchoOperation,
    head_key: WriterHeadKey,
    node: NodeKey,
    current: &[u8],
    replacement: &[u8],
) -> Vec<u8> {
    let attachment_type = make_type_id("operation-fixture-atom");
    let application_basis = warp_core::echo_operation_anchored_node_application_basis_v1(
        node,
        attachment_type,
        current,
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the shared parent and candidate application basis");
    canonical_invocation(
        installed,
        evaluation_basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(attachment_type, current),
        replacement.to_vec(),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    )
}

fn replace_canonical_map_field(
    bytes: &[u8],
    field_name: &str,
    replacement: CanonicalValueV1,
) -> Vec<u8> {
    let value = decode_canonical_cbor_v1(bytes).expect("fixture bytes decode");
    let CanonicalValueV1::Map(mut fields) = value else {
        panic!("fixture value must be a canonical map");
    };
    let field = fields
        .iter_mut()
        .find(|(key, _)| key == &CanonicalValueV1::Text(field_name.to_owned()))
        .expect("fixture field exists");
    field.1 = replacement;
    encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields))
        .expect("modified fixture map re-encodes canonically")
}

fn canonical_map_bytes_field(bytes: &[u8], field_name: &str) -> Vec<u8> {
    let value = decode_canonical_cbor_v1(bytes).expect("fixture bytes decode");
    let CanonicalValueV1::Map(fields) = value else {
        panic!("fixture value must be a canonical map");
    };
    let value = fields
        .into_iter()
        .find_map(|(key, value)| {
            (key == CanonicalValueV1::Text(field_name.to_owned())).then_some(value)
        })
        .expect("fixture field exists");
    let CanonicalValueV1::Bytes(value) = value else {
        panic!("fixture field must carry canonical bytes");
    };
    value
}

#[test]
fn admitted_data_only_program_commits_one_typed_attachment_patch() {
    let (mut host, head_key, node) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let package = operation_package(node_type, attachment_type);
    let package_bytes = package
        .to_canonical_bytes()
        .expect("package has one canonical Edict encoding");
    let package_id = warp_core::echo_operation_package_id_v1(&package_bytes);
    let package_policy = EchoOperationAdmissionPolicy::exact(
        package_id.as_hash(),
        OPERATION_COORDINATE,
        digest("fixture-authority-profile"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_package = host
        .admit_echo_operation_package(&package_policy, package_bytes)
        .expect("the independently pinned package is admitted");
    let installed = host
        .install_admitted_echo_operation_package(admitted_package)
        .expect("admitted executable meaning installs without callbacks");

    let application_basis = application_basis();
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(4, 70, 37),
        node,
        warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
        b"after".to_vec(),
    );
    let invocation_id = invocation
        .identity()
        .expect("the generated-style invocation has one identity");
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the generated-style invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("Echo independently admits the installed operation invocation");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Prepared(prepared) = preparation else {
        panic!("the lawful fixture invocation must prepare");
    };
    assert_eq!(prepared.evaluation_basis(), &evaluation_basis);
    assert_eq!(prepared.declared_footprint(), prepared.actual_footprint());
    let invocation_admission_id = prepared.invocation_admission_id();
    let private_evaluation_id = prepared.private_evaluation_id();
    let preparation_id = prepared.preparation_id();
    let result_id = prepared.result_id();
    let prepared_patch_digest = prepared.patch().digest();

    let execution = host
        .commit_prepared_echo_operation_v1(prepared)
        .expect("Echo commits one privately evaluated patch");
    assert_eq!(
        execution.receipt().terminal_posture(),
        EchoOperationTerminalPostureV1::Committed
    );
    assert_eq!(execution.receipt().package_id(), package_id);
    assert_eq!(
        execution.receipt().package_admission_id(),
        installed.package_admission_id()
    );
    assert_eq!(
        execution.receipt().installed_operation_id(),
        installed.installed_operation_id()
    );
    assert_eq!(
        execution.receipt().operation_coordinate(),
        OPERATION_COORDINATE
    );
    assert_eq!(execution.receipt().invocation_id(), invocation_id);
    assert_ne!(
        execution.receipt().invocation_bytes_digest(),
        invocation_id.as_hash(),
        "the exact-bytes digest must remain domain-separated from invocation identity"
    );
    assert_ne!(
        execution.receipt().package_id().as_hash(),
        execution.receipt().program_id().as_hash(),
        "a subordinate program digest must not collapse package identity"
    );
    assert_eq!(
        execution.receipt().evaluation_basis_id(),
        evaluation_basis.identity()
    );
    assert_eq!(execution.receipt().evaluation_basis(), evaluation_basis);
    assert_eq!(execution.receipt().program_id(), installed.program_id());
    assert_eq!(
        execution
            .committed_patch()
            .expect("the committed outcome carries its exact patch")
            .rule_pack_id(),
        installed.installed_operation_id().as_hash(),
        "the causal patch must bind the admitted installation, not a naked program"
    );
    assert_eq!(
        execution
            .tick_receipt()
            .expect("the committed outcome carries its singleton tick receipt")
            .entries()[0]
            .rule_id,
        installed.installed_operation_id().as_hash(),
        "generic tick evidence must not promote a program digest to rule authority"
    );
    assert_eq!(
        execution.receipt().declared_footprint_digest(),
        execution.receipt().actual_footprint_digest()
    );
    assert_eq!(
        execution.receipt().delegated_budget(),
        EchoOperationBudgetV1::new(4, 70, 37)
    );
    assert_eq!(
        execution.receipt().consumed_budget(),
        EchoOperationBudgetV1::new(4, 70, 37)
    );
    assert_eq!(
        execution.receipt().invocation_admission_id(),
        invocation_admission_id
    );
    assert_eq!(
        execution.receipt().private_evaluation_id(),
        private_evaluation_id
    );
    assert_eq!(execution.receipt().preparation_id(), preparation_id);
    assert_eq!(execution.receipt().prepared_result_id(), result_id);
    assert_eq!(execution.receipt().committed_result_id(), Some(result_id));
    assert_eq!(
        execution.receipt().prepared_patch_digest(),
        prepared_patch_digest
    );
    assert_eq!(
        execution.receipt().committed_patch_digest(),
        Some(prepared_patch_digest)
    );
    assert!(execution.receipt().composition_digest().is_some());
    assert_ne!(execution.receipt().terminal_outcome_digest(), [0; 32]);
    assert_eq!(
        execution.receipt().state_root_before(),
        evaluation_basis.state_root()
    );
    assert_ne!(execution.receipt().commit_id(), [0; 32]);
    assert_eq!(
        execution
            .receipt()
            .commit_global_tick()
            .expect("a committed operation receives a global tick")
            .as_u64(),
        1
    );
    assert_eq!(execution.receipt().worldline_tick_after().as_u64(), 1);

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the committed worldline remains registered")
        .state();
    assert_eq!(state.current_tick().as_u64(), 1);
    assert_eq!(execution.receipt().state_root_after(), state.state_root());
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"after"),
        )))
    );
}

#[test]
fn a_prepared_operation_cannot_commit_after_its_parent_basis_changes() {
    let (mut host, head_key, node) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let package_bytes = operation_package(node_type, attachment_type)
        .to_canonical_bytes()
        .expect("package encodes");
    let package_id = warp_core::echo_operation_package_id_v1(&package_bytes);
    let admitted_package = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            package_bytes,
        )
        .expect("the exact package is admitted");
    let installed = host
        .install_admitted_echo_operation_package(admitted_package)
        .expect("the exact package installs");
    let application_basis = application_basis();

    let prepare = |host: &TrustedRuntimeHost, replacement: &[u8]| {
        let basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis)
            .expect("Echo resolves the current basis");
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            installed.package_id(),
            installed.operation_coordinate(),
            basis,
            digest("fixture-authority-grant"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            node,
            warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
            replacement.to_vec(),
        );
        let bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let admitted = host
            .admit_echo_operation_invocation(
                &EchoOperationInvocationAdmissionPolicy::new(
                    digest("fixture-authority-profile"),
                    digest("fixture-authority-grant"),
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                &bytes,
            )
            .expect("invocation is admitted");
        match host.prepare_echo_operation_v1(admitted) {
            EchoOperationPreparationV1::Prepared(prepared) => prepared,
            EchoOperationPreparationV1::Obstructed(obstruction) => {
                panic!("lawful invocation obstructed: {obstruction:?}")
            }
            other @ (EchoOperationPreparationV1::Void(_)
            | EchoOperationPreparationV1::Violated(_)
            | EchoOperationPreparationV1::BoundedRead(_)
            | EchoOperationPreparationV1::Effect(_)) => {
                panic!("a lawful fixed operation prepares: {other:?}")
            }
        }
    };

    let stale_preparation = prepare(&host, b"stale-result");
    let winning_preparation = prepare(&host, b"winning-result");
    host.commit_prepared_echo_operation_v1(winning_preparation)
        .expect("one exact-basis operation commits");
    let evidence = host
        .commit_prepared_echo_operation_v1(stale_preparation)
        .expect("basis refusal is typed evidence, not a host fault");
    assert_eq!(
        evidence.receipt().terminal_posture(),
        EchoOperationTerminalPostureV1::NotCommittedBasisChanged
    );
    assert_eq!(evidence.receipt().committed_patch_digest(), None);
    assert_eq!(evidence.receipt().committed_result_id(), None);
    assert_eq!(evidence.receipt().composition_digest(), None);

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the worldline remains registered")
        .state();
    assert_eq!(state.current_tick().as_u64(), 1);
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"winning-result"),
        )))
    );
}

#[test]
fn a_prepared_program_cannot_substitute_for_installation_authority() {
    let (mut evaluating_host, head_key, node) = fixture_host();
    let installed = install_fixture_operation(&mut evaluating_host);
    let basis = evaluating_host
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("Echo resolves the evaluation basis");
    let bytes = canonical_invocation(
        &installed,
        basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"uninstalled-after".to_vec(),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted = evaluating_host
        .admit_echo_operation_invocation(&invocation_policy(), &bytes)
        .expect("the installed operation invocation is admitted");
    let EchoOperationPreparationV1::Prepared(prepared) =
        evaluating_host.prepare_echo_operation_v1(admitted)
    else {
        panic!("the installed operation must prepare");
    };
    let foreign_prepared = prepared.clone();

    let (mut uninstalled_host, _, _) = fixture_host();
    let evidence = uninstalled_host
        .commit_prepared_echo_operation_v1(prepared)
        .expect("missing installation produces typed noncommit evidence");
    assert_eq!(
        evidence.receipt().terminal_posture(),
        EchoOperationTerminalPostureV1::NotCommittedInstallationUnavailable
    );
    assert_eq!(evidence.receipt().committed_patch_digest(), None);
    assert_eq!(evidence.receipt().committed_result_id(), None);
    assert_eq!(evidence.receipt().composition_digest(), None);
    let state = uninstalled_host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the parent worldline remains registered")
        .state();
    assert_eq!(state.current_tick().as_u64(), 0);
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from_static(b"before"),
        )))
    );

    let (mut foreign_host, _, _) = fixture_host();
    let foreign_installation = install_fixture_operation(&mut foreign_host);
    assert_eq!(
        foreign_installation.installed_operation_id(),
        installed.installed_operation_id(),
        "identical retained installation evidence must remain deterministic"
    );
    let evidence = foreign_host
        .commit_prepared_echo_operation_v1(foreign_prepared)
        .expect("foreign runtime ownership produces typed noncommit evidence");
    assert_eq!(
        evidence.receipt().terminal_posture(),
        EchoOperationTerminalPostureV1::NotCommittedEvaluationAuthorityMismatch
    );
    assert_eq!(evidence.receipt().committed_patch_digest(), None);
}

#[test]
fn identical_program_bytes_do_not_merge_admitted_operation_identities() {
    const ALTERNATE_COORDINATE: &str = "echo.fixture.SetAnchoredAtomAlternate.v1";

    let (mut first_host, first_head, first_node) = fixture_host();
    let first_installed = install_fixture_operation_at(&mut first_host, OPERATION_COORDINATE);
    let (mut second_host, second_head, second_node) = fixture_host();
    let second_installed = install_fixture_operation_at(&mut second_host, ALTERNATE_COORDINATE);

    assert_eq!(first_installed.program_id(), second_installed.program_id());
    assert_ne!(first_installed.package_id(), second_installed.package_id());
    assert_ne!(
        first_installed.installed_operation_id(),
        second_installed.installed_operation_id()
    );

    let execute =
        |host: &mut TrustedRuntimeHost, installed: &InstalledEchoOperation, head, node| {
            let basis = host
                .echo_operation_evaluation_basis_v1(head, application_basis())
                .expect("Echo resolves the exact package-specific basis");
            let invocation = canonical_invocation(
                installed,
                basis,
                node,
                warp_core::echo_operation_atom_value_digest_v1(
                    make_type_id("operation-fixture-atom"),
                    b"before",
                ),
                b"same-consequence".to_vec(),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            );
            let admitted = host
                .admit_echo_operation_invocation(&invocation_policy(), &invocation)
                .expect("the exact package-specific invocation is admitted");
            let EchoOperationPreparationV1::Prepared(prepared) =
                host.prepare_echo_operation_v1(admitted)
            else {
                panic!("the exact package-specific invocation must prepare");
            };
            host.commit_prepared_echo_operation_v1(prepared)
                .expect("the exact package-specific preparation commits")
        };

    let first = execute(&mut first_host, &first_installed, first_head, first_node);
    let second = execute(
        &mut second_host,
        &second_installed,
        second_head,
        second_node,
    );
    assert_eq!(
        first.receipt().state_root_after(),
        second.receipt().state_root_after()
    );
    assert_ne!(first.committed_patch(), second.committed_patch());
    assert_ne!(first.receipt().commit_id(), second.receipt().commit_id());
    assert_eq!(
        first
            .committed_patch()
            .expect("first operation committed")
            .rule_pack_id(),
        first_installed.installed_operation_id().as_hash()
    );
    assert_eq!(
        second
            .committed_patch()
            .expect("second operation committed")
            .rule_pack_id(),
        second_installed.installed_operation_id().as_hash()
    );
}

#[test]
fn package_admission_rejects_malformed_unsupported_mismatched_and_over_budget_bytes() {
    let (host, _, _) = fixture_host();
    let package = operation_package(
        make_type_id("operation-fixture-node"),
        make_type_id("operation-fixture-atom"),
    );
    let package_bytes = package
        .to_canonical_bytes()
        .expect("fixture package encodes");
    let package_id = warp_core::echo_operation_package_id_v1(&package_bytes);

    let digest_mismatch = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                warp_core::echo_operation_package_id_v1(b"different package bytes").as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            package_bytes.clone(),
        )
        .expect_err("a package digest cannot confer a match on different bytes");
    assert_eq!(
        digest_mismatch.kind(),
        EchoOperationAdmissionErrorKind::PackageIdentityMismatch
    );

    let malformed_bytes = vec![0xff];
    let malformed = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                warp_core::echo_operation_package_id_v1(&malformed_bytes).as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            malformed_bytes,
        )
        .expect_err("malformed canonical bytes fail before installation");
    assert_eq!(
        malformed.kind(),
        EchoOperationAdmissionErrorKind::ArtifactInvalid
    );

    let unsupported_target_bytes = ExecutableOperationPackage::new(
        OPERATION_COORDINATE,
        "echo.fixture.OperationObstruction/v1",
        semantic_closure(),
        digest("unsupported-target-profile"),
        digest("fixture-authority-profile"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id("operation-fixture-node"),
            make_type_id("operation-fixture-atom"),
            1_024,
        ),
    )
    .to_canonical_bytes()
    .expect("unsupported target package still has canonical source bytes");
    let unsupported_target = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                warp_core::echo_operation_package_id_v1(&unsupported_target_bytes).as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            unsupported_target_bytes,
        )
        .expect_err("an unimplemented target profile fails closed");
    assert_eq!(
        unsupported_target
            .artifact()
            .expect("the target refusal retains its artifact cause")
            .kind(),
        EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile
    );

    let program_bytes = canonical_map_bytes_field(&package_bytes, "program");
    let unsupported_program_bytes = replace_canonical_map_field(
        &program_bytes,
        "intrinsic_profile_identity",
        CanonicalValueV1::Bytes(digest("unsupported-program-intrinsics").to_vec()),
    );
    let unsupported_program_package = replace_canonical_map_field(
        &package_bytes,
        "program",
        CanonicalValueV1::Bytes(unsupported_program_bytes),
    );
    let unsupported_program = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                warp_core::echo_operation_package_id_v1(&unsupported_program_package).as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            unsupported_program_package,
        )
        .expect_err("program bytes must bind the supported intrinsic profile directly");
    assert_eq!(
        unsupported_program
            .artifact()
            .expect("the program-profile refusal retains its artifact cause")
            .kind(),
        EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile
    );

    let unsupported_schema_bytes = replace_canonical_map_field(
        &package_bytes,
        "input_schema_identity",
        CanonicalValueV1::Bytes(digest("unsupported-input-schema").to_vec()),
    );
    let unsupported_schema = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                warp_core::echo_operation_package_id_v1(&unsupported_schema_bytes).as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            unsupported_schema_bytes,
        )
        .expect_err("an unimplemented input schema fails closed");
    assert_eq!(
        unsupported_schema
            .artifact()
            .expect("the schema refusal retains its artifact cause")
            .kind(),
        EchoOperationArtifactErrorKindV1::UnsupportedSchema
    );

    let authority_mismatch = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                OPERATION_COORDINATE,
                digest("different-authority-profile"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            package_bytes.clone(),
        )
        .expect_err("package identity cannot substitute for authority policy");
    assert_eq!(
        authority_mismatch.kind(),
        EchoOperationAdmissionErrorKind::AuthorityProfileMismatch
    );

    let over_budget = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                OPERATION_COORDINATE,
                digest("fixture-authority-profile"),
                EchoOperationBudgetV1::new(15, 4_096, 4_096),
            ),
            package_bytes,
        )
        .expect_err("a package cannot widen the runtime-owned budget ceiling");
    assert_eq!(
        over_budget.kind(),
        EchoOperationAdmissionErrorKind::BudgetExceedsPolicy
    );

    let impossible_package = ExecutableOperationPackage::new(
        OPERATION_COORDINATE,
        "echo.fixture.OperationObstruction/v1",
        semantic_closure(),
        warp_core::echo_operation_target_profile_identity_v1(),
        digest("fixture-authority-profile"),
        EchoOperationBudgetV1::new(1, 1, 1),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id("operation-fixture-node"),
            make_type_id("operation-fixture-atom"),
            1_024,
        ),
    )
    .to_canonical_bytes()
    .expect_err("a package budget must permit the smallest lawful evaluation");
    assert_eq!(
        impossible_package.kind(),
        EchoOperationArtifactErrorKindV1::InvalidBudget
    );
}

#[test]
fn invocation_admission_keeps_contract_authority_budget_and_basis_separate() {
    let (mut host, head_key, node) = fixture_host();
    let installed = install_fixture_operation(&mut host);
    let basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("Echo resolves the exact invocation basis");
    let valid_bytes = canonical_invocation(
        &installed,
        basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"after".to_vec(),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );

    let malformed = host
        .admit_echo_operation_invocation(&invocation_policy(), &[0xff])
        .expect_err("malformed invocation bytes fail before routing");
    assert_eq!(
        malformed.kind(),
        EchoOperationInvocationAdmissionErrorKind::MalformedInvocation
    );

    let wrong_profile = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(
                digest("wrong-authority-profile"),
                digest("fixture-authority-grant"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            &valid_bytes,
        )
        .expect_err("runtime authority policy remains independent of package identity");
    assert_eq!(
        wrong_profile.kind(),
        EchoOperationInvocationAdmissionErrorKind::AuthorityProfileMismatch
    );

    let wrong_grant = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(
                digest("fixture-authority-profile"),
                digest("wrong-authority-grant"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            &valid_bytes,
        )
        .expect_err("the operation package does not confer an invocation grant");
    assert_eq!(
        wrong_grant.kind(),
        EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch
    );

    let over_budget_bytes = canonical_invocation(
        &installed,
        basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"after".to_vec(),
        EchoOperationBudgetV1::new(17, 4_096, 4_096),
    );
    let over_budget = host
        .admit_echo_operation_invocation(&invocation_policy(), &over_budget_bytes)
        .expect_err("delegation cannot exceed package or runtime policy");
    assert_eq!(
        over_budget.kind(),
        EchoOperationInvocationAdmissionErrorKind::BudgetExceeded
    );

    let below_minimum_bytes = canonical_invocation(
        &installed,
        basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"after".to_vec(),
        EchoOperationBudgetV1::new(1, 1, 1),
    );
    let below_minimum = host
        .admit_echo_operation_invocation(&invocation_policy(), &below_minimum_bytes)
        .expect_err("delegation below the program minimum fails during admission");
    assert_eq!(
        below_minimum.kind(),
        EchoOperationInvocationAdmissionErrorKind::BudgetExceeded
    );

    let unbounded_basis_read_bytes = canonical_invocation(
        &installed,
        basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        Vec::new(),
        EchoOperationBudgetV1::new(4, 64, 32),
    );
    let unbounded_basis_read = host
        .admit_echo_operation_invocation(&invocation_policy(), &unbounded_basis_read_bytes)
        .expect_err("basis corroboration must fit inside the delegated read budget");
    assert_eq!(
        unbounded_basis_read.kind(),
        EchoOperationInvocationAdmissionErrorKind::BudgetExceeded
    );

    let wrong_operation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        "echo.fixture.DifferentOperation.v1",
        basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"after".to_vec(),
    )
    .to_canonical_bytes()
    .expect("the structurally valid wrong operation invocation encodes");
    let wrong_operation = host
        .admit_echo_operation_invocation(&invocation_policy(), &wrong_operation)
        .expect_err("a package digest does not confer another operation coordinate");
    assert_eq!(
        wrong_operation.kind(),
        EchoOperationInvocationAdmissionErrorKind::OperationCoordinateMismatch
    );

    let uncorroborated_basis = host
        .echo_operation_evaluation_basis_v1(
            head_key,
            EchoOperationApplicationBasisV1::new(
                digest("invented-application-basis-schema"),
                digest("invented-application-basis-value"),
            ),
        )
        .expect("a client may claim basis bytes before invocation admission");
    let uncorroborated_basis_bytes = canonical_invocation(
        &installed,
        uncorroborated_basis,
        node,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"after".to_vec(),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let uncorroborated_basis = host
        .admit_echo_operation_invocation(&invocation_policy(), &uncorroborated_basis_bytes)
        .expect_err("Echo must corroborate the application basis from current graph state");
    assert_eq!(
        uncorroborated_basis.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );
}

#[test]
fn private_evaluation_returns_typed_obstructions_without_parent_mutation() {
    let (mut host, head_key, node) = fixture_host();
    let installed = install_fixture_operation(&mut host);
    let basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("Echo resolves the exact invocation basis");
    let state_root_before = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the fixture worldline exists")
        .state()
        .state_root();
    let attachment_type = make_type_id("operation-fixture-atom");

    let cases = [
        (
            canonical_invocation(
                &installed,
                basis,
                node,
                digest("wrong-value-precondition"),
                b"after".to_vec(),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            EchoOperationObstructionKindV1::PreconditionMismatch,
        ),
        (
            canonical_invocation(
                &installed,
                basis,
                node,
                warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
                vec![0x61; 1_025],
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            EchoOperationObstructionKindV1::ReplacementTooLarge,
        ),
        (
            canonical_invocation(
                &installed,
                basis,
                node,
                warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
                b"after".to_vec(),
                EchoOperationBudgetV1::new(4, 70, 32),
            ),
            EchoOperationObstructionKindV1::BudgetExceeded,
        ),
    ];

    for (invocation_bytes, expected_kind) in cases {
        let admitted = host
            .admit_echo_operation_invocation(&invocation_policy(), &invocation_bytes)
            .expect("structurally lawful input reaches private evaluation");
        let EchoOperationPreparationV1::Obstructed(obstruction) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the negative fixture must not prepare a patch");
        };
        assert_eq!(obstruction.kind(), expected_kind);
    }

    let unresolved_basis = canonical_invocation(
        &installed,
        basis,
        NodeKey {
            warp_id: node.warp_id,
            local_id: make_node_id("missing-operation-node"),
        },
        warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
        b"after".to_vec(),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let error = host
        .admit_echo_operation_invocation(&invocation_policy(), &unresolved_basis)
        .expect_err("Echo must independently resolve the claimed application basis");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the parent worldline remains registered")
        .state();
    assert_eq!(state.current_tick().as_u64(), 0);
    assert_eq!(state.state_root(), state_root_before);
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"before"),
        )))
    );
}

#[test]
fn obstruction_identity_binds_the_exact_invocation_admission() {
    let (mut host, head_key, node) = fixture_host();
    let installed = install_fixture_operation(&mut host);
    let basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("Echo resolves the exact invocation basis");
    let invocation_bytes = canonical_invocation(
        &installed,
        basis,
        node,
        digest("wrong-value-precondition"),
        b"after".to_vec(),
        EchoOperationBudgetV1::new(8, 512, 512),
    );
    let first_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let second_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(32, 8_192, 8_192),
    );

    let obstruct = |host: &mut TrustedRuntimeHost,
                    policy: &EchoOperationInvocationAdmissionPolicy| {
        let admitted = host
            .admit_echo_operation_invocation(policy, &invocation_bytes)
            .expect("both runtime policies admit the same invocation bytes");
        let EchoOperationPreparationV1::Obstructed(obstruction) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the false precondition must obstruct");
        };
        assert_eq!(
            obstruction.kind(),
            EchoOperationObstructionKindV1::PreconditionMismatch
        );
        obstruction
    };
    let first = obstruct(&mut host, &first_policy);
    let second = obstruct(&mut host, &second_policy);

    assert_eq!(
        first.installed_operation_id(),
        second.installed_operation_id()
    );
    assert_ne!(
        first.invocation_admission_id(),
        second.invocation_admission_id()
    );
    assert_ne!(
        first.identity(),
        second.identity(),
        "different invocation-admission evidence must not alias one obstruction identity"
    );
}

#[test]
fn identical_admitted_basis_and_inputs_produce_identical_consequences() {
    let execute = || {
        let (mut host, head_key, node) = fixture_host();
        let installed = install_fixture_operation(&mut host);
        let basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .expect("Echo resolves the exact invocation basis");
        let bytes = canonical_invocation(
            &installed,
            basis,
            node,
            warp_core::echo_operation_atom_value_digest_v1(
                make_type_id("operation-fixture-atom"),
                b"before",
            ),
            b"deterministic-after".to_vec(),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
        );
        let admitted = host
            .admit_echo_operation_invocation(&invocation_policy(), &bytes)
            .expect("the exact invocation is admitted");
        let EchoOperationPreparationV1::Prepared(prepared) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the deterministic fixture must prepare");
        };
        host.commit_prepared_echo_operation_v1(prepared)
            .expect("the deterministic fixture commits")
    };

    let first = execute();
    let second = execute();
    assert_eq!(first.receipt(), second.receipt());
    assert_eq!(first.snapshot(), second.snapshot());
    assert_eq!(first.tick_receipt(), second.tick_receipt());
    assert_eq!(first.committed_patch(), second.committed_patch());
}

#[test]
fn wal_activation_refuses_process_only_executable_installation_authority() {
    let (mut host, _, _) = fixture_host();
    install_fixture_operation(&mut host);
    let error = host
        .enable_in_memory_runtime_wal()
        .expect_err("WAL activation must not forget a process-only operation installation");
    assert!(matches!(
        error,
        TrustedRuntimeHostError::Wal(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::ExecutableOperationInstallation,
        })
    ));
}

#[test]
fn operation_wal_codes_append_without_renumbering_legacy_evidence() {
    assert_eq!(WalTransactionKind::SubmissionIntake.stable_code(), 1);
    assert_eq!(WalTransactionKind::SchedulerTick.stable_code(), 2);
    assert_eq!(WalTransactionKind::CausalAnchorAdmission.stable_code(), 7);
    assert_eq!(
        WalTransactionKind::ExecutableOperationInstallation.stable_code(),
        8
    );
    assert_eq!(WalTransactionKind::ExecutableOperationTick.stable_code(), 9);

    assert_eq!(WalRecordKind::TickReceiptRecorded.stable_code(), 6);
    assert_eq!(WalRecordKind::RuntimeStateDeltaRecorded.stable_code(), 7);
    assert_eq!(
        WalRecordKind::CausalAnchorAdmissionReceiptRecorded.stable_code(),
        24
    );
    assert_eq!(
        WalRecordKind::ExecutableOperationPackageInstalled.stable_code(),
        25
    );
    assert_eq!(
        WalRecordKind::ExecutableOperationExecutionRecorded.stable_code(),
        26
    );
    assert_eq!(
        WalRecordKind::ExecutableOperationStateDeltaRecorded.stable_code(),
        27
    );
    assert_eq!(
        WalRecordKind::ExecutableOperationActionOutcomeRecorded.stable_code(),
        28
    );

    assert_eq!(AffectedFrontierKind::RuntimeState.stable_code(), 2);
    assert_eq!(AffectedFrontierKind::CausalAnchorIndex.stable_code(), 8);
    assert_eq!(
        AffectedFrontierKind::ExecutableOperationCatalog.stable_code(),
        9
    );
    assert_eq!(
        AffectedFrontierKind::ExecutableOperationReceiptIndex.stable_code(),
        10
    );
}

#[test]
fn operation_wal_transactions_reject_noncanonical_shapes() {
    let mut duplicate_installation = operation_wal_builder(
        "duplicate-operation-installation",
        WalTransactionKind::ExecutableOperationInstallation,
        WalAppendAuthority::RuntimeControl,
    );
    for _ in 0..2 {
        duplicate_installation
            .push_record(
                WalRecordKind::ExecutableOperationPackageInstalled,
                b"retained-installation".to_vec(),
            )
            .expect("the raw fixture record has installation authority");
    }
    assert!(matches!(
        duplicate_installation.commit(vec![operation_frontier(
            AffectedFrontierKind::ExecutableOperationCatalog,
            "duplicate-operation-installation",
        )]),
        Err(WalBuildError::Validation(
            WalValidationError::ExecutableOperationInstallationFrameShapeMismatch
        ))
    ));

    let mut missing_installation_frontier = operation_wal_builder(
        "missing-operation-installation-frontier",
        WalTransactionKind::ExecutableOperationInstallation,
        WalAppendAuthority::RuntimeControl,
    );
    missing_installation_frontier
        .push_record(
            WalRecordKind::ExecutableOperationPackageInstalled,
            b"retained-installation".to_vec(),
        )
        .expect("the raw fixture record has installation authority");
    assert!(matches!(
        missing_installation_frontier.commit(Vec::new()),
        Err(WalBuildError::Validation(
            WalValidationError::ExecutableOperationInstallationFrontierShapeMismatch
        ))
    ));

    let mut reversed_tick = operation_wal_builder(
        "reversed-operation-tick",
        WalTransactionKind::ExecutableOperationTick,
        WalAppendAuthority::ExecutionKernel,
    );
    reversed_tick
        .push_record(
            WalRecordKind::ExecutableOperationStateDeltaRecorded,
            b"retained-state-delta".to_vec(),
        )
        .expect("the raw fixture record has execution-kernel authority");
    reversed_tick
        .push_record(
            WalRecordKind::ExecutableOperationExecutionRecorded,
            b"retained-receipt".to_vec(),
        )
        .expect("the raw fixture record has execution-kernel authority");
    assert!(matches!(
        reversed_tick.commit(vec![
            operation_frontier(
                AffectedFrontierKind::ExecutableOperationReceiptIndex,
                "reversed-operation-receipt",
            ),
            operation_frontier(
                AffectedFrontierKind::RuntimeState,
                "reversed-operation-runtime",
            ),
        ]),
        Err(WalBuildError::Validation(
            WalValidationError::ExecutableOperationTickFrameShapeMismatch
        ))
    ));

    let mut reversed_frontiers = operation_wal_builder(
        "reversed-operation-frontiers",
        WalTransactionKind::ExecutableOperationTick,
        WalAppendAuthority::ExecutionKernel,
    );
    reversed_frontiers
        .push_record(
            WalRecordKind::ExecutableOperationExecutionRecorded,
            b"retained-receipt".to_vec(),
        )
        .expect("the raw fixture record has execution-kernel authority");
    reversed_frontiers
        .push_record(
            WalRecordKind::ExecutableOperationStateDeltaRecorded,
            b"retained-state-delta".to_vec(),
        )
        .expect("the raw fixture record has execution-kernel authority");
    assert!(matches!(
        reversed_frontiers.commit(vec![
            operation_frontier(
                AffectedFrontierKind::RuntimeState,
                "reversed-frontier-runtime",
            ),
            operation_frontier(
                AffectedFrontierKind::ExecutableOperationReceiptIndex,
                "reversed-frontier-receipt",
            ),
        ]),
        Err(WalBuildError::Validation(
            WalValidationError::ExecutableOperationTickFrontierShapeMismatch
        ))
    ));
}

#[test]
fn filesystem_wal_recovers_installed_meaning_consequence_and_typed_receipt() {
    let wal_dir = TempWalDir::new();
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let package_bytes = operation_package(node_type, attachment_type)
        .to_canonical_bytes()
        .expect("package encodes");
    let package_id = warp_core::echo_operation_package_id_v1(&package_bytes);
    let application_basis = application_basis();
    let receipt_digests;

    {
        let (mut host, head_key, node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the fresh filesystem WAL opens");
        let admitted_package = host
            .admit_echo_operation_package(
                &EchoOperationAdmissionPolicy::exact(
                    package_id.as_hash(),
                    OPERATION_COORDINATE,
                    digest("fixture-authority-profile"),
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                package_bytes,
            )
            .expect("the package is admitted");
        let installed = host
            .install_admitted_echo_operation_package(admitted_package)
            .expect("installation enters the WAL before the live catalog");
        let evaluation_basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis)
            .expect("Echo resolves the exact basis");
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            installed.package_id(),
            installed.operation_coordinate(),
            evaluation_basis,
            digest("fixture-authority-grant"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            node,
            warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
            b"recovered-after".to_vec(),
        );
        let invocation_bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let admitted = host
            .admit_echo_operation_invocation(
                &EchoOperationInvocationAdmissionPolicy::new(
                    digest("fixture-authority-profile"),
                    digest("fixture-authority-grant"),
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                &invocation_bytes,
            )
            .expect("the invocation is independently admitted");
        let EchoOperationPreparationV1::Prepared(prepared) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the lawful invocation must prepare");
        };
        let evidence = host
            .commit_prepared_echo_operation_v1(prepared)
            .expect("the durable operation commits");
        let first_receipt_digest = evidence.receipt().digest();

        let second_application_basis = warp_core::echo_operation_anchored_node_application_basis_v1(
            node,
            attachment_type,
            b"recovered-after",
        );
        let second_evaluation_basis = host
            .echo_operation_evaluation_basis_v1(head_key, second_application_basis)
            .expect("Echo resolves the retained non-genesis parent basis");
        let second_invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            installed.package_id(),
            installed.operation_coordinate(),
            second_evaluation_basis,
            digest("fixture-authority-grant"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            node,
            warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"recovered-after"),
            b"recovered-twice".to_vec(),
        );
        let second_invocation_bytes = second_invocation
            .to_canonical_bytes()
            .expect("the second invocation encodes");
        let second_admitted = host
            .admit_echo_operation_invocation(
                &EchoOperationInvocationAdmissionPolicy::new(
                    digest("fixture-authority-profile"),
                    digest("fixture-authority-grant"),
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                &second_invocation_bytes,
            )
            .expect("the second invocation admits against the exact retained parent");
        let EchoOperationPreparationV1::Prepared(second_prepared) =
            host.prepare_echo_operation_v1(second_admitted)
        else {
            panic!("the second lawful invocation must prepare");
        };
        let second_evidence = host
            .commit_prepared_echo_operation_v1(second_prepared)
            .expect("the second durable operation commits");
        receipt_digests = vec![first_receipt_digest, second_evidence.receipt().digest()];

        let wal = host.runtime_wal().expect("the WAL remains enabled");
        assert_eq!(
            wal.commits()
                .iter()
                .map(|commit| commit.transaction_kind)
                .collect::<Vec<_>>(),
            vec![
                WalTransactionKind::ExecutableOperationInstallation,
                WalTransactionKind::ExecutableOperationTick,
                WalTransactionKind::ExecutableOperationTick,
            ]
        );
        let recovery = wal
            .recover_read_only()
            .expect("live read-only recovery works");
        assert_eq!(recovery.installed_echo_operations.len(), 1);
        assert_eq!(
            recovery
                .echo_operation_receipts
                .iter()
                .map(warp_core::EchoOperationReceiptV1::digest)
                .collect::<Vec<_>>(),
            receipt_digests
        );
        assert_eq!(
            recovery.recomputed_indexes_root().expect("indexes rehash"),
            recovery.certificate.recovered_indexes_root
        );
    }

    let (mut recovered, head_key, node) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh host recovers without executing application callbacks");
    assert!(recovered
        .engine()
        .installed_echo_operation_package(package_id)
        .is_some());
    let state = recovered
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the recovered worldline exists")
        .state();
    assert_eq!(state.current_tick().as_u64(), 2);
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"recovered-twice"),
        )))
    );
    let recovery = recovered
        .runtime_wal()
        .expect("the recovered WAL remains enabled")
        .recover_read_only()
        .expect("fresh-host read-only recovery remains stable");
    assert_eq!(
        recovery
            .echo_operation_receipts
            .iter()
            .map(warp_core::EchoOperationReceiptV1::digest)
            .collect::<Vec<_>>(),
        receipt_digests
    );
}

/// Commits one compare-and-set of `before` on a node the state root does not
/// reach, and opens the log on a host whose initial state holds
/// `recovered_node` there instead. The root is the same, so nothing but the
/// check of the parent state can tell. Returns what recovery said, and the
/// value the node then holds.
fn recover_a_detached_save(
    replacement: &[u8],
    recovered_type: &str,
    recovered_atom: Option<(warp_core::TypeId, &'static [u8])>,
) -> Result<Option<AttachmentValue>, String> {
    let wal_dir = TempWalDir::new();
    let atom_type = make_type_id("operation-fixture-atom");
    let detached = make_node_id("operation-fixture-detached");
    let budget = EchoOperationBudgetV1::new(16, 4_096, 4_096);
    {
        let (mut host, head_key, _, node) = fixture_host_with_bare_node(
            detached,
            make_type_id("operation-fixture-node"),
            Some((atom_type, b"before")),
        );
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the fresh filesystem WAL opens");
        let installed = install_fixture_operation(&mut host);
        let basis = host
            .echo_operation_evaluation_basis_v1(
                head_key,
                warp_core::echo_operation_anchored_node_application_basis_v1(
                    node, atom_type, b"before",
                ),
            )
            .expect("Echo resolves the exact basis");
        let invocation = canonical_invocation(
            &installed,
            basis,
            node,
            warp_core::echo_operation_atom_value_digest_v1(atom_type, b"before"),
            replacement.to_vec(),
            budget,
        );
        let admitted = host
            .admit_echo_operation_invocation(&invocation_policy(), &invocation)
            .expect("the invocation is admitted");
        let EchoOperationPreparationV1::Prepared(prepared) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the lawful invocation must prepare");
        };
        assert_eq!(
            prepared.patch().ops().is_empty(),
            replacement == b"before",
            "only a replacement equal to the value writes nothing"
        );
        host.commit_prepared_echo_operation_v1(prepared)
            .expect("the durable operation commits");
    }
    let (mut fresh, head_key, _, node) =
        fixture_host_with_bare_node(detached, make_type_id(recovered_type), recovered_atom);
    fresh
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .map_err(|error| error.to_string())?;
    Ok(fresh
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the recovered worldline exists")
        .state()
        .store(&node.warp_id)
        .and_then(|store| store.node_attachment(&node.local_id))
        .cloned())
}

/// Recovery checks a compare-and-set against the parent state it was made
/// on: the node, its type, and the value its receipt names. An unchanged
/// save writes nothing, so replaying its patch cannot show a difference.
#[test]
fn recovery_refuses_a_compare_and_set_its_parent_state_contradicts() {
    let atom_type = make_type_id("operation-fixture-atom");
    let node_type = "operation-fixture-node";
    for replacement in [b"before".as_slice(), b"after"] {
        assert_eq!(
            recover_a_detached_save(replacement, node_type, Some((atom_type, b"before"))),
            Ok(Some(AttachmentValue::Atom(AtomPayload::new(
                atom_type,
                Bytes::copy_from_slice(replacement),
            )))),
            "an honest log recovers"
        );
        for (contradiction, recovered_type, recovered_atom) in [
            (
                "another value",
                node_type,
                Some((atom_type, b"OTHER!".as_slice())),
            ),
            ("no attachment", node_type, None),
            (
                "another atom type",
                node_type,
                Some((
                    make_type_id("operation-fixture-other"),
                    b"before".as_slice(),
                )),
            ),
            (
                "another node type",
                "operation-fixture-other-node",
                Some((atom_type, b"before".as_slice())),
            ),
        ] {
            let recovered = recover_a_detached_save(replacement, recovered_type, recovered_atom);
            assert!(
                recovered.as_ref().is_err_and(|error| error.contains(
                    "operation receipt patch disagrees with its reconstructed parent state"
                )),
                "{contradiction}: {recovered:?}"
            );
        }
    }
}

/// ADR 0024: the create-if-absent program, invoked against a node and
/// attachment that genuinely do not exist yet, commits one atomic patch that
/// creates both using exactly the program's declared
/// `required_node_type`/`required_attachment_type`.
#[test]
fn create_from_absence_commits_one_new_node_and_attachment_patch() {
    let (mut host, head_key, _existing_node) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let installed = install_fixture_creation_operation(&mut host);

    let new_node = NodeKey {
        warp_id: make_warp_id("operation-fixture"),
        local_id: make_node_id("operation-fixture-created"),
    };
    let application_basis =
        warp_core::echo_operation_anchored_node_absent_application_basis_v1(new_node);
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(3, 64, 71),
        new_node,
        b"created".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("Echo independently admits the create-from-absence invocation");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Prepared(prepared) = preparation else {
        panic!("a lawful create-from-absence invocation must prepare");
    };
    assert_eq!(prepared.declared_footprint(), prepared.actual_footprint());

    let execution = host
        .commit_prepared_echo_operation_v1(prepared)
        .expect("Echo commits the create-from-absence patch");
    assert_eq!(
        execution.receipt().terminal_posture(),
        EchoOperationTerminalPostureV1::Committed
    );
    assert_eq!(
        execution.receipt().consumed_budget(),
        EchoOperationBudgetV1::new(3, 64, 71)
    );

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the committed worldline remains registered")
        .state();
    let store = state
        .store(&new_node.warp_id)
        .expect("the warp-scoped store exists");
    assert_eq!(
        store.node(&new_node.local_id),
        Some(&NodeRecord { ty: node_type })
    );
    assert_eq!(
        store.node_attachment(&new_node.local_id),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"created"),
        )))
    );
}

/// ADR 0024: create-from-absence is a precondition like any other -- it
/// refuses, rather than silently updating, when the node already exists.
#[test]
fn create_from_absence_refuses_when_the_node_already_exists() {
    let (mut host, head_key, node) = fixture_host();
    let attachment_type = make_type_id("operation-fixture-atom");
    let installed = install_fixture_creation_operation(&mut host);

    // The evaluation basis honestly reflects the real, present current value
    // ("before") so that admission's independent basis corroboration passes.
    // The creation program's total-absence precondition is the thing under
    // test: it must still refuse against real existing state,
    // exercising `prepare_operation_v1`'s defense-in-depth check rather than
    // the coarser admission-time basis check.
    let application_basis = warp_core::echo_operation_anchored_node_creation_application_basis_v1(
        node,
        EchoOperationAnchoredNodeOccupancyV1::NodeAndAttachment,
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        node,
        b"clobbered".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("Echo independently admits the invocation");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Obstructed(obstruction) = preparation else {
        panic!("create-from-absence against an existing node must not prepare a patch");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the untouched worldline remains registered")
        .state();
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"before"),
        ))),
        "an obstructed create-from-absence must leave the existing attachment untouched"
    );
}

/// ADR 0024: the legacy update profile still rejects a genuinely absent node
/// during admission; the separate creation profile must not widen update
/// admission.
#[test]
fn update_precondition_still_refuses_when_the_node_is_absent() {
    let (mut host, head_key, _existing_node) = fixture_host();
    let attachment_type = make_type_id("operation-fixture-atom");
    let installed = install_fixture_operation(&mut host);

    let absent_node = NodeKey {
        warp_id: make_warp_id("operation-fixture"),
        local_id: make_node_id("operation-fixture-never-created"),
    };
    let application_basis = warp_core::echo_operation_anchored_node_application_basis_v1(
        absent_node,
        attachment_type,
        b"before",
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        absent_node,
        warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
        b"after".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the update invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let error = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect_err("the update profile must reject a missing node at admission");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );
}

/// Regression for PR #686 review finding #4 (Codex, P2): create-from-absence
/// refuses with `PreconditionMismatch`, not `NodeTypeMismatch`, when a node
/// exists at the claimed-absent coordinate with a different `NodeRecord.ty`
/// than the installed package declares. ADR 0024 states every occupied
/// create target refuses as a precondition failure, regardless of what about
/// it differs -- `NodeTypeMismatch` is reserved for the update path, where a
/// caller who correctly expected the node to exist got its type wrong. The
/// node has no attachment set, so admission corroborates the honest
/// node-only occupancy proposition; `prepare_operation_v1`'s semantic check
/// is what classifies that occupancy as `PreconditionMismatch`.
#[test]
fn create_from_absence_refuses_when_the_node_exists_with_the_wrong_type() {
    let wrong_type_node_id = make_node_id("operation-fixture-wrong-type");
    let wrong_node_type = make_type_id("operation-fixture-wrong-node-type");
    let (mut host, head_key, _existing_node, bare_node) =
        fixture_host_with_bare_node(wrong_type_node_id, wrong_node_type, None);
    let installed = install_fixture_creation_operation(&mut host);

    let application_basis = warp_core::echo_operation_anchored_node_creation_application_basis_v1(
        bare_node,
        EchoOperationAnchoredNodeOccupancyV1::NodeOnly,
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        bare_node,
        b"created".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("Echo admits the invocation -- node type is not an admission-time check");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Obstructed(obstruction) = preparation else {
        panic!("create-from-absence against a wrong-typed existing node must not prepare a patch");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );
}

/// ADR 0024: create-from-absence refuses with `PreconditionMismatch`, not
/// silent success, when a node exists at the claimed-absent coordinate with
/// the correct type but no alpha attachment set yet. Creation is atomic over
/// both slots or it refuses -- there is no path that attaches onto a
/// pre-existing bare node.
#[test]
fn create_from_absence_refuses_when_the_node_exists_without_its_attachment() {
    let bare_node_id = make_node_id("operation-fixture-bare");
    let node_type = make_type_id("operation-fixture-node");
    let (mut host, head_key, _existing_node, bare_node) =
        fixture_host_with_bare_node(bare_node_id, node_type, None);
    let installed = install_fixture_creation_operation(&mut host);

    let application_basis = warp_core::echo_operation_anchored_node_creation_application_basis_v1(
        bare_node,
        EchoOperationAnchoredNodeOccupancyV1::NodeOnly,
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        bare_node,
        b"created".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("Echo admits the invocation -- a bare node still corroborates as absent");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Obstructed(obstruction) = preparation else {
        panic!("create-from-absence against a bare existing node must not prepare a patch");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );
}

/// ADR 0024: the existing basis-changed TOCTOU protection covers a prepared
/// create-from-absence patch exactly as it already covers a prepared update,
/// via the same generic exact-basis commit check -- not a create-specific
/// carve-out.
#[test]
fn create_from_absence_cannot_commit_after_its_parent_basis_changes() {
    let (mut host, head_key, _existing_node) = fixture_host();
    let installed = install_fixture_creation_operation(&mut host);
    let attachment_type = make_type_id("operation-fixture-atom");
    let new_node = NodeKey {
        warp_id: make_warp_id("operation-fixture"),
        local_id: make_node_id("operation-fixture-race-created"),
    };
    let application_basis =
        warp_core::echo_operation_anchored_node_absent_application_basis_v1(new_node);

    let prepare = |host: &TrustedRuntimeHost, replacement: &[u8]| {
        let basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis)
            .expect("Echo resolves the current basis");
        let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
            installed.package_id(),
            installed.operation_coordinate(),
            basis,
            digest("fixture-authority-grant"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            new_node,
            replacement.to_vec(),
        );
        let bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let admitted = host
            .admit_echo_operation_invocation(
                &EchoOperationInvocationAdmissionPolicy::new(
                    digest("fixture-authority-profile"),
                    digest("fixture-authority-grant"),
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                &bytes,
            )
            .expect("invocation is admitted");
        match host.prepare_echo_operation_v1(admitted) {
            EchoOperationPreparationV1::Prepared(prepared) => prepared,
            EchoOperationPreparationV1::Obstructed(obstruction) => {
                panic!("lawful create-from-absence invocation obstructed: {obstruction:?}")
            }
            other @ (EchoOperationPreparationV1::Void(_)
            | EchoOperationPreparationV1::Violated(_)
            | EchoOperationPreparationV1::BoundedRead(_)
            | EchoOperationPreparationV1::Effect(_)) => {
                panic!("a lawful fixed operation prepares: {other:?}")
            }
        }
    };

    let stale_preparation = prepare(&host, b"stale-created");
    let winning_preparation = prepare(&host, b"winning-created");
    host.commit_prepared_echo_operation_v1(winning_preparation)
        .expect("one exact-basis create-from-absence operation commits");
    let evidence = host
        .commit_prepared_echo_operation_v1(stale_preparation)
        .expect("basis refusal is typed evidence, not a host fault");
    assert_eq!(
        evidence.receipt().terminal_posture(),
        EchoOperationTerminalPostureV1::NotCommittedBasisChanged
    );
    assert_eq!(evidence.receipt().committed_patch_digest(), None);
    assert_eq!(evidence.receipt().committed_result_id(), None);
    assert_eq!(evidence.receipt().composition_digest(), None);

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the worldline remains registered")
        .state();
    assert_eq!(state.current_tick().as_u64(), 1);
    assert_eq!(
        state
            .store(&new_node.warp_id)
            .and_then(|store| store.node_attachment(&new_node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"winning-created"),
        )))
    );
}

/// Regression for PR #686 review finding #1 (Codex, P0): a durably committed
/// create-from-absence patch (WarpOp::UpsertNode + WarpOp::SetAttachment,
/// two-element out_slots) must be recoverable by a fresh host, exactly like
/// an update-shaped patch already is.
#[test]
fn filesystem_wal_recovers_a_create_from_absence_commit() {
    let wal_dir = TempWalDir::new();
    let node_type = make_type_id("operation-fixture-node");
    let attachment_type = make_type_id("operation-fixture-atom");
    let new_node = NodeKey {
        warp_id: make_warp_id("operation-fixture"),
        local_id: make_node_id("operation-fixture-wal-created"),
    };
    let application_basis =
        warp_core::echo_operation_anchored_node_absent_application_basis_v1(new_node);
    let committed_result_id;
    let committed_receipt_digest;
    let installed_package_id;

    {
        let (mut host, head_key, _existing_node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the fresh filesystem WAL opens");
        let installed = install_fixture_creation_operation(&mut host);
        let evaluation_basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis)
            .expect("Echo resolves the exact current parent basis");
        let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
            installed.package_id(),
            installed.operation_coordinate(),
            evaluation_basis,
            digest("fixture-authority-grant"),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            new_node,
            b"wal-created".to_vec(),
        );
        let invocation_bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let admitted = host
            .admit_echo_operation_invocation(
                &EchoOperationInvocationAdmissionPolicy::new(
                    digest("fixture-authority-profile"),
                    digest("fixture-authority-grant"),
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                &invocation_bytes,
            )
            .expect("the create-from-absence invocation is independently admitted");
        let EchoOperationPreparationV1::Prepared(prepared) =
            host.prepare_echo_operation_v1(admitted)
        else {
            panic!("the lawful create-from-absence invocation must prepare");
        };
        let execution = host
            .commit_prepared_echo_operation_v1(prepared)
            .expect("the durable create-from-absence operation commits");
        committed_result_id = execution.receipt().committed_result_id();
        committed_receipt_digest = execution.receipt().digest();
        installed_package_id = installed.package_id();
    }

    let (mut recovered, head_key, _existing_node) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect(
            "a fresh host recovers a create-from-absence commit without replaying application code",
        );
    let state = recovered
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the recovered worldline exists")
        .state();
    assert_eq!(
        state
            .store(&new_node.warp_id)
            .and_then(|store| store.node(&new_node.local_id)),
        Some(&NodeRecord { ty: node_type })
    );
    assert_eq!(
        state
            .store(&new_node.warp_id)
            .and_then(|store| store.node_attachment(&new_node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"wal-created"),
        )))
    );
    let recovery = recovered
        .runtime_wal()
        .expect("the recovered WAL remains enabled")
        .recover_read_only()
        .expect("fresh-host read-only recovery remains stable");
    assert_eq!(
        recovery
            .installed_echo_operations
            .iter()
            .map(InstalledEchoOperation::package_id)
            .collect::<Vec<_>>(),
        vec![installed_package_id],
        "the exact creation package installation must recover"
    );
    assert_eq!(recovery.echo_operation_receipts.len(), 1);
    let recovered_receipt = &recovery.echo_operation_receipts[0];
    assert_eq!(recovered_receipt.digest(), committed_receipt_digest);
    assert_eq!(recovered_receipt.committed_result_id(), committed_result_id);
    assert_eq!(
        recovered_receipt.terminal_posture(),
        EchoOperationTerminalPostureV1::Committed
    );
}

/// Regression for PR #686 review finding #2 (CodeRabbit, P0): create-from-
/// absence must not silently overwrite an orphaned attachment (present with
/// no owning `NodeRecord` -- reachable because `GraphStore::set_node_attachment`
/// never requires the node to exist). Exercised with a basis that honestly
/// reflects the orphan's real present value, so admission passes and the
/// evaluation-time check in `prepare_operation_v1` is isolated as the thing
/// under test.
#[test]
fn create_from_absence_refuses_when_the_attachment_exists_without_its_node() {
    let orphan_local_id = make_node_id("operation-fixture-orphan-attachment");
    let orphan_attachment_type = make_type_id("operation-fixture-atom");
    let (mut host, head_key, _existing_node, orphan_node) =
        fixture_host_with_orphan_attachment(orphan_local_id, orphan_attachment_type, b"orphaned");
    let installed = install_fixture_creation_operation(&mut host);

    let application_basis = warp_core::echo_operation_anchored_node_creation_application_basis_v1(
        orphan_node,
        EchoOperationAnchoredNodeOccupancyV1::AttachmentOnly,
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        orphan_node,
        b"clobbered".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect(
            "Echo admits the invocation -- the orphaned attachment honestly \
             corroborates as present, matching this invocation's claimed basis",
        );
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Obstructed(obstruction) = preparation else {
        panic!("create-from-absence against an orphaned attachment must not prepare a patch");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );

    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the untouched worldline remains registered")
        .state();
    assert_eq!(
        state
            .store(&orphan_node.warp_id)
            .and_then(|store| store.node_attachment(&orphan_node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            orphan_attachment_type,
            Bytes::from_static(b"orphaned"),
        ))),
        "an obstructed create-from-absence must leave the orphaned attachment untouched"
    );
}

/// Regression for PR #686 review finding #2 (Codex, P2): admission's
/// independent application-basis corroboration must not treat a node with an
/// orphaned attachment as absent. A create-from-absence invocation that
/// (incorrectly) claims absence against a real orphan must be refused at
/// admission with `BasisMismatch`, not let through to evaluation.
#[test]
fn create_from_absence_invocation_refuses_at_admission_against_an_orphaned_attachment() {
    let orphan_local_id = make_node_id("operation-fixture-orphan-admission");
    let orphan_attachment_type = make_type_id("operation-fixture-atom");
    let (mut host, head_key, _existing_node, orphan_node) =
        fixture_host_with_orphan_attachment(orphan_local_id, orphan_attachment_type, b"orphaned");
    let installed = install_fixture_creation_operation(&mut host);

    let claimed_absent_basis =
        warp_core::echo_operation_anchored_node_absent_application_basis_v1(orphan_node);
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, claimed_absent_basis)
        .expect("Echo resolves a basis for the claimed proposition");
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        orphan_node,
        b"clobbered".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let error = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect_err("a dishonest absence claim against a real orphaned attachment must refuse");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );
}

/// Regression for PR #686 review finding #3 (Codex, P2): the create-from-
/// absence write charge must account for the `UpsertNode` op's 32-byte
/// `NodeRecord.ty` in addition to the attachment atom's 32-byte type id and
/// its replacement bytes -- not `32 + replacement_len` alone, which
/// undercounts by exactly the node record's width and lets a caller commit
/// more bytes than it delegated.
#[test]
fn create_from_absence_charges_the_node_record_against_the_write_budget() {
    let (mut host, head_key, _existing_node) = fixture_host();
    let installed = install_fixture_creation_operation(&mut host);
    let new_node = NodeKey {
        warp_id: make_warp_id("operation-fixture"),
        local_id: make_node_id("operation-fixture-budget-created"),
    };
    let application_basis =
        warp_core::echo_operation_anchored_node_absent_application_basis_v1(new_node);
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let replacement = b"created".to_vec();
    // 32 (attachment type) + replacement.len() = 39: enough under the buggy
    // charge, which never counts the UpsertNode's own 32-byte NodeRecord.ty.
    // 64 (node type + attachment type) + replacement.len() = 71: the correct
    // requirement. This budget sits strictly between the two.
    let insufficient_for_node_record = EchoOperationBudgetV1::new(3, 64, 70);
    let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        insufficient_for_node_record,
        new_node,
        replacement,
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the create-from-absence invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("admission's coarser check does not itself meter the write charge");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Obstructed(obstruction) = preparation else {
        panic!(
            "a write budget that covers only the attachment, not the node record too, \
             must not prepare a patch"
        );
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::BudgetExceeded
    );
}

/// Companion to the PR #686 review finding #4 fix: `NodeTypeMismatch` is not
/// dead code after `expects_creation` is checked first in the `Some(record)`
/// arm -- it remains the correct obstruction for the update path, where a
/// caller who correctly expected the exact prior digest named the wrong type.
#[test]
fn update_precondition_refuses_when_the_node_has_the_wrong_type() {
    let wrong_type_node_id = make_node_id("operation-fixture-update-wrong-type");
    let wrong_node_type = make_type_id("operation-fixture-wrong-node-type");
    let attachment_type = make_type_id("operation-fixture-atom");
    let (mut host, head_key, _existing_node, wrong_type_node) = fixture_host_with_bare_node(
        wrong_type_node_id,
        wrong_node_type,
        Some((attachment_type, b"before")),
    );
    let installed = install_fixture_operation(&mut host);

    let application_basis = warp_core::echo_operation_anchored_node_application_basis_v1(
        wrong_type_node,
        attachment_type,
        b"before",
    );
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the exact current parent basis");
    let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        wrong_type_node,
        warp_core::echo_operation_atom_value_digest_v1(attachment_type, b"before"),
        b"after".to_vec(),
    );
    let invocation_bytes = invocation
        .to_canonical_bytes()
        .expect("the update invocation is canonical");
    let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
        digest("fixture-authority-profile"),
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
    );
    let admitted_invocation = host
        .admit_echo_operation_invocation(&invocation_policy, &invocation_bytes)
        .expect("Echo admits the invocation -- node type is not an admission-time check");
    let preparation = host.prepare_echo_operation_v1(admitted_invocation);
    let EchoOperationPreparationV1::Obstructed(obstruction) = preparation else {
        panic!("an update against a wrong-typed existing node must not prepare a patch");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::NodeTypeMismatch
    );
}

#[test]
/// Under dependency-scoped validity (#837), an Action deferred by the inbox
/// budget still commits in a later Tick, because the first Tick did not touch
/// the node it reads. The tests under "Dependency-scoped Action validity" cover
/// the obstruction when the read did change.
fn budget_deferred_independent_action_commits_in_a_later_tick() {
    let second_node_id = make_node_id("operation-fixture-budget-deferred");
    let attachment_type = make_type_id("operation-fixture-atom");
    let (mut host, head_key, first_node, second_node) = fixture_host_with_bare_node_and_policy(
        second_node_id,
        make_type_id("operation-fixture-node"),
        Some((attachment_type, b"second-before")),
        InboxPolicy::Budgeted { max_per_tick: 1 },
    );
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    let first = action_invocation(
        &host,
        &installed,
        head_key,
        first_node,
        b"before",
        b"first-after",
    );
    let second = action_invocation(
        &host,
        &installed,
        head_key,
        second_node,
        b"second-before",
        b"second-after",
    );
    let first_submission = host
        .app()
        .submit_intent(
            warp_core::echo_operation_action_envelope_v1(
                IngressTarget::ExactHead { key: head_key },
                first,
            )
            .expect("the first invocation is one canonical Action"),
        )
        .expect("the first Action is accepted");
    let second_submission = host
        .app()
        .submit_intent(
            warp_core::echo_operation_action_envelope_v1(
                IngressTarget::ExactHead { key: head_key },
                second,
            )
            .expect("the second invocation is one canonical Action"),
        )
        .expect("the second Action is accepted");
    let first_submission_id = first_submission.submission_id;
    let second_submission_id = second_submission.submission_id;

    let first_tick = host
        .tick_once()
        .expect("one Action is selected at the original basis");
    assert_eq!(first_tick.len(), 1);
    assert_eq!(first_tick[0].admitted_count, 1);

    let (committed_submission_id, deferred_submission_id) = match (
        host.echo_operation_action_outcome_v1(&first_submission_id),
        host.echo_operation_action_outcome_v1(&second_submission_id),
    ) {
        (Some(EchoOperationActionOutcomeV1::Committed(_)), None) => {
            (first_submission_id, second_submission_id)
        }
        (None, Some(EchoOperationActionOutcomeV1::Committed(_))) => {
            (second_submission_id, first_submission_id)
        }
        outcomes => panic!("exactly one Action must commit in the first Tick: {outcomes:?}"),
    };

    let second_tick = host
        .tick_once()
        .expect("the deferred Action reaches scheduler-owned private evaluation");
    assert_eq!(second_tick.len(), 1);
    assert_eq!(second_tick[0].admitted_count, 1);
    assert!(
        matches!(
            host.echo_operation_action_outcome_v1(&deferred_submission_id),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ),
        "the deferred Action read a node the first Tick did not touch"
    );
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&committed_submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}

#[test]
fn scheduler_commits_two_independent_executable_actions_in_one_durable_tick() {
    let wal_dir = TempWalDir::new();
    let second_node_id = make_node_id("operation-fixture-second");
    let attachment_type = make_type_id("operation-fixture-atom");
    let package_id;
    let first_submission_id;
    let second_submission_id;

    {
        let (mut host, head_key, first_node, second_node) = fixture_host_with_bare_node(
            second_node_id,
            make_type_id("operation-fixture-node"),
            Some((attachment_type, b"second-before")),
        );
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the scheduler fixture WAL opens");
        let installed = install_fixture_operation(&mut host);
        package_id = installed.package_id();
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());

        let first_invocation = action_invocation(
            &host,
            &installed,
            head_key,
            first_node,
            b"before",
            b"first-after",
        );
        let second_invocation = action_invocation(
            &host,
            &installed,
            head_key,
            second_node,
            b"second-before",
            b"second-after",
        );
        let first_envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            first_invocation,
        )
        .expect("the first invocation is one canonical Action envelope");
        let second_envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            second_invocation,
        )
        .expect("the second invocation is one canonical Action envelope");

        first_submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(first_envelope)
            .expect("the first Action is durable before acknowledgement")
            .submission_id;
        second_submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(second_envelope)
            .expect("the second Action is durable before acknowledgement")
            .submission_id;
        assert_eq!(host.runtime().pending_witnessed_submission_count(), 2);

        assert_eq!(
            host.runtime()
                .worldlines()
                .get(&head_key.worldline_id)
                .expect("the worldline remains live")
                .state()
                .current_tick()
                .as_u64(),
            0,
            "submission and runtime admission cannot evaluate the Action"
        );

        #[cfg(feature = "host_test")]
        {
            host.runtime()
                .reset_frontier_basis_resolution_count_for_test();
            host.runtime()
                .worldlines()
                .get(&head_key.worldline_id)
                .expect("the worldline remains live")
                .state()
                .reset_state_root_computation_count_for_test();
        }
        let steps = host
            .tick_once()
            .expect("the scheduler privately evaluates and commits both Actions");
        #[cfg(feature = "host_test")]
        assert_eq!(
            host.runtime().frontier_basis_resolution_count_for_test(),
            1,
            "one head's frontier basis is resolved once, not once per Action"
        );
        #[cfg(feature = "host_test")]
        assert_eq!(
            host.runtime()
                .worldlines()
                .get(&head_key.worldline_id)
                .expect("the worldline remains live")
                .state()
                .state_root_computation_count_for_test(),
            2,
            "a tick hashes the state for the frontier basis and after the commit; \
             the commit reuses the basis root as the root before it"
        );
        let host = TrustedRuntimeHost::from_parts(host.into_parts());
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].admitted_count, 2);
        assert_eq!(steps[0].worldline_tick_after.as_u64(), 1);
        assert_eq!(host.runtime().pending_witnessed_submission_count(), 0);

        for submission_id in [first_submission_id, second_submission_id] {
            let Some(EchoOperationActionOutcomeV1::Committed(receipt)) =
                host.echo_operation_action_outcome_v1(&submission_id)
            else {
                panic!("each Action has one typed committed outcome");
            };
            assert_eq!(receipt.worldline_tick_after().as_u64(), 1);
        }

        let state = host
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("the committed worldline remains available")
            .state();
        assert_eq!(
            state
                .store(&first_node.warp_id)
                .and_then(|store| store.node_attachment(&first_node.local_id)),
            Some(&AttachmentValue::Atom(AtomPayload::new(
                attachment_type,
                Bytes::from_static(b"first-after"),
            )))
        );
        assert_eq!(
            state
                .store(&second_node.warp_id)
                .and_then(|store| store.node_attachment(&second_node.local_id)),
            Some(&AttachmentValue::Atom(AtomPayload::new(
                attachment_type,
                Bytes::from_static(b"second-after"),
            )))
        );
        let runtime_wal = host
            .runtime_wal()
            .expect("the scheduler WAL remains enabled");
        let commits = runtime_wal.commits();
        assert_eq!(
            commits
                .iter()
                .map(|commit| commit.transaction_kind)
                .collect::<Vec<_>>(),
            vec![
                WalTransactionKind::ExecutableOperationInstallation,
                WalTransactionKind::SubmissionIntake,
                WalTransactionKind::SubmissionIntake,
                WalTransactionKind::SchedulerTick,
            ],
            "one scheduler-owned Tick must be one WAL transaction"
        );
        let scheduler_transaction_id = commits
            .last()
            .expect("the scheduler Tick has one commit marker")
            .transaction_id;
        assert_eq!(
            runtime_wal
                .frames()
                .into_iter()
                .filter(|frame| frame.header.transaction_id == scheduler_transaction_id)
                .map(|frame| frame.header.record_kind)
                .collect::<Vec<_>>(),
            vec![
                WalRecordKind::TickReceiptRecorded,
                WalRecordKind::ReceiptCorrelationRecorded,
                WalRecordKind::ExecutableOperationActionOutcomeRecorded,
                WalRecordKind::ReceiptCorrelationRecorded,
                WalRecordKind::ExecutableOperationActionOutcomeRecorded,
                WalRecordKind::RuntimeStateDeltaRecorded,
            ],
            "one composite Tick retains one decision record, per-Action outcomes, and one state delta"
        );

        #[cfg(feature = "host_test")]
        {
            assert!(matches!(
                runtime_wal.recover_with_repeated_scheduler_tick_for_test(),
                Err(TrustedRuntimeWalError::RuntimeStateDeltaConflict { .. })
            ));
            let mut adversarial = runtime_wal
                .recover_read_only()
                .expect("the honest composite Tick recovers");
            let (indexed_package_lookups, installation_order_lookups) = adversarial
                .echo_operation_action_installation_lookup_counts_for_test()
                .expect("the honest composite Tick outcomes validate");
            assert_eq!(
                indexed_package_lookups, 2,
                "recovery must perform one indexed package lookup per Action"
            );
            assert_eq!(
                installation_order_lookups, 4,
                "recovery must perform two indexed installation-order lookups per Action"
            );
            assert_eq!(
                adversarial
                    .echo_operation_parent_state_replay_count_for_test(
                        host.runtime(),
                        host.provenance()
                    )
                    .expect("the honest composite Tick parent states validate"),
                1,
                "one shared basis must be reconstructed once for the whole Action batch"
            );
            let mut missing_installation = adversarial.clone();
            missing_installation.installed_echo_operations.clear();
            assert!(matches!(
                missing_installation.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            let mut contradictory_decision = adversarial.clone();
            contradictory_decision.replace_echo_operation_action_decision_for_test(
                first_submission_id,
                WalTickDecision::Obstructed,
            );
            assert!(matches!(
                contradictory_decision.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            let mut forged_admission_ticket = adversarial.clone();
            let forged_ticket = digest("forged-Action-admission-ticket");
            forged_admission_ticket.receipt_correlations[0].ticket_digest = forged_ticket;
            forged_admission_ticket.receipt_correlations[0]
                .causal_receipt_ref
                .ticket_digest = forged_ticket;
            assert!(matches!(
                forged_admission_ticket.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            let mut retroactive_installation = adversarial.clone();
            retroactive_installation
                .clear_echo_operation_action_installations_before_tick_for_test(
                    first_submission_id,
                );
            assert!(matches!(
                retroactive_installation.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            // A coherent record whose entry scope does not derive from the
            // retained invocation: its scope hash and every digest naming
            // the tick receipt are recomputed, so only the scope check of
            // `validate_recovered_echo_operation_action_outcomes` can refuse
            // it (flyingrobots/echo#1047).
            let mut rebound = adversarial.clone();
            rebound.forge_echo_operation_action_scope_for_test(first_submission_id, |scope| scope);
            rebound
                .validate_echo_operation_action_outcomes_for_test()
                .expect("re-forging with the recorded scope keeps the record valid");
            let mut forged_scope = adversarial.clone();
            forged_scope.forge_echo_operation_action_scope_for_test(first_submission_id, |scope| {
                warp_core::NodeKey {
                    warp_id: scope.warp_id,
                    local_id: warp_core::make_node_id("not-the-invocation"),
                }
            });
            assert!(matches!(
                forged_scope.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            let mut forged_composition = adversarial.clone();
            let Some((_, _, EchoOperationActionOutcomeV1::Committed(receipt))) = forged_composition
                .echo_operation_action_outcomes
                .iter_mut()
                .find(|(_, _, outcome)| {
                    matches!(outcome, EchoOperationActionOutcomeV1::Committed(_))
                })
            else {
                panic!("the recovered composite Tick retains one committed Action receipt");
            };
            receipt.replace_composition_digest_for_test(digest("forged-composition"));
            assert!(matches!(
                forged_composition.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            let mut omitted_member_patch = runtime_wal
                .recover_read_only()
                .expect("the honest composite Tick recovers for membership mutation");
            let forged_patch_digest = digest("composite-patch-omits-an-applied-member");
            let transition = omitted_member_patch
                .provenance_entries
                .iter_mut()
                .find(|entry| entry.expected.commit_hash == steps[0].commit_hash)
                .expect("the recovered scheduler transition remains available");
            transition.expected.patch_digest = forged_patch_digest;
            transition
                .patch
                .as_mut()
                .expect("the scheduler transition retains its replay patch")
                .patch_digest = forged_patch_digest;
            assert!(matches!(
                omitted_member_patch.validate_echo_operation_parent_states_for_test(
                    host.runtime(),
                    host.provenance()
                ),
                Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch { .. })
            ));
            assert!(
                adversarial
                    .echo_operation_action_outcomes
                    .windows(2)
                    .all(|pair| pair[0].1 < pair[1].1),
                "Action outcome records are retained in canonical ingress order"
            );
            let (first, second) = adversarial.echo_operation_action_outcomes.split_at_mut(1);
            std::mem::swap(&mut first[0].2, &mut second[0].2);
            assert!(matches!(
                adversarial.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
        }
    }

    let (mut recovered, head_key, first_node, second_node) = fixture_host_with_bare_node(
        second_node_id,
        make_type_id("operation-fixture-node"),
        Some((attachment_type, b"second-before")),
    );
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh host recovers the composite Action Tick");
    assert!(recovered
        .engine()
        .installed_echo_operation_package(package_id)
        .is_some());
    assert_eq!(recovered.runtime().pending_witnessed_submission_count(), 0);
    for submission_id in [first_submission_id, second_submission_id] {
        assert!(matches!(
            recovered.echo_operation_action_outcome_v1(&submission_id),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ));
    }
    let state = recovered
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the recovered worldline exists")
        .state();
    assert_eq!(state.current_tick().as_u64(), 1);
    assert_eq!(
        state
            .store(&first_node.warp_id)
            .and_then(|store| store.node_attachment(&first_node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"first-after"),
        )))
    );
    assert_eq!(
        state
            .store(&second_node.warp_id)
            .and_then(|store| store.node_attachment(&second_node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            attachment_type,
            Bytes::from_static(b"second-after"),
        )))
    );
}

#[test]
fn scheduler_candidate_limit_leaves_excess_action_pending() {
    let candidate_count = ACTION_BATCH_CANDIDATE_LIMIT_V1 + 1;
    let (mut host, head_key, nodes) = fixture_host_with_independent_nodes(candidate_count);
    host.enable_in_memory_runtime_wal()
        .expect("the scheduler budget fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    let mut submissions = Vec::new();
    for (index, node) in nodes.into_iter().enumerate() {
        let replacement = format!("bounded-after-{index}");
        let invocation = action_invocation(
            &host,
            &installed,
            head_key,
            node,
            b"before",
            replacement.as_bytes(),
        );
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("the bounded invocation becomes one canonical Action");
        let ingress_id = envelope.ingress_id();
        let submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the bounded Action is durable")
            .submission_id;
        submissions.push((ingress_id, submission_id));
    }
    assert_eq!(
        host.runtime().pending_witnessed_submission_count(),
        candidate_count
    );

    let first_tick = host
        .tick_once()
        .expect("the first scheduler Tick respects its Action candidate limit");
    assert_eq!(first_tick.len(), 1);
    assert_eq!(
        first_tick[0].admitted_count,
        ACTION_BATCH_CANDIDATE_LIMIT_V1
    );
    assert_eq!(host.runtime().pending_witnessed_submission_count(), 1);
    assert_eq!(
        submissions
            .iter()
            .filter(|(_, submission_id)| {
                host.echo_operation_action_outcome_v1(submission_id)
                    .is_some()
            })
            .count(),
        ACTION_BATCH_CANDIDATE_LIMIT_V1
    );
    submissions.sort_unstable();
    assert!(submissions[..ACTION_BATCH_CANDIDATE_LIMIT_V1]
        .iter()
        .all(|(_, submission_id)| host
            .echo_operation_action_outcome_v1(submission_id)
            .is_some()));
    assert!(submissions[ACTION_BATCH_CANDIDATE_LIMIT_V1..]
        .iter()
        .all(|(_, submission_id)| host
            .echo_operation_action_outcome_v1(submission_id)
            .is_none()));

    let second_tick = host
        .tick_once()
        .expect("the excess Action remains available to a later scheduler Tick");
    assert_eq!(second_tick.len(), 1);
    assert_eq!(second_tick[0].admitted_count, 1);
    assert_eq!(host.runtime().pending_witnessed_submission_count(), 0);
    assert!(submissions.iter().all(|(_, submission_id)| host
        .echo_operation_action_outcome_v1(submission_id)
        .is_some()));
}

#[test]
fn accepted_executable_action_recovers_pending_before_scheduler_evaluation() {
    let wal_dir = TempWalDir::new();
    let submission_id;
    let package_id;

    {
        let (mut host, head_key, node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the pending-Action fixture WAL opens");
        let installed = install_fixture_operation(&mut host);
        package_id = installed.package_id();
        let invocation = action_invocation(
            &host,
            &installed,
            head_key,
            node,
            b"before",
            b"after-restart",
        );
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("the invocation becomes a canonical Action");
        submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("Action acceptance is durable before acknowledgement")
            .submission_id;
        assert!(matches!(
            host.runtime().observe_intent_outcome(&submission_id),
            warp_core::IntentOutcomeObservation::Pending {
                ticketed_ingress_id: None,
                ..
            }
        ));
        assert_eq!(host.runtime().pending_witnessed_submission_count(), 1);
        assert_eq!(
            host.runtime()
                .worldlines()
                .get(&head_key.worldline_id)
                .expect("the worldline remains available")
                .state()
                .current_tick()
                .as_u64(),
            0
        );
    }

    let (mut recovered, head_key, node) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the accepted pre-Tick Action recovers");
    assert!(recovered
        .engine()
        .installed_echo_operation_package(package_id)
        .is_some());
    assert!(matches!(
        recovered.runtime().observe_intent_outcome(&submission_id),
        warp_core::IntentOutcomeObservation::Pending {
            ticketed_ingress_id: None,
            ..
        }
    ));
    assert_eq!(recovered.runtime().pending_witnessed_submission_count(), 1);
    recovered.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let steps = recovered
        .tick_once()
        .expect("the scheduler admits and evaluates recovered pending work");
    assert_eq!(steps.len(), 1);
    assert!(matches!(
        recovered.echo_operation_action_outcome_v1(&submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    assert_eq!(recovered.runtime().pending_witnessed_submission_count(), 0);
    let state = recovered
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the recovered Tick advances the worldline")
        .state();
    assert_eq!(state.current_tick().as_u64(), 1);
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from_static(b"after-restart"),
        )))
    );
}

#[test]
fn wal_enabled_host_rejects_action_submission_without_durable_ack() {
    let (mut host, head_key, node) = fixture_host();
    host.enable_in_memory_runtime_wal()
        .expect("the non-durable submission fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let invocation = action_invocation(
        &host,
        &installed,
        head_key,
        node,
        b"before",
        b"must-not-run",
    );
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        invocation,
    )
    .expect("the invocation becomes an Action");
    let error = host
        .app()
        .submit_intent(envelope)
        .expect_err("a WAL-enabled Action must use the durable ACK boundary");
    assert!(matches!(
        error,
        RuntimeError::EchoOperationActionRequiresRuntimeWalAck
    ));

    assert_eq!(host.runtime().pending_witnessed_submission_count(), 0);
    let recovery = host
        .runtime_wal()
        .expect("the runtime WAL remains enabled")
        .recover_read_only()
        .expect("the WAL contains no dangling scheduler consequence");
    assert!(recovery.witnessed_submissions.is_empty());
    assert!(recovery.echo_operation_action_outcomes.is_empty());
}

#[cfg(feature = "host_test")]
#[test]
fn action_recovery_bounds_replay_work_and_retained_data_with_stale_bases() {
    for (create_count, retain_stale) in [(8_usize, false), (16, true)] {
        let wal_dir = TempWalDir::new();
        let mut stale_invocation = None;
        let mut created_nodes = Vec::new();
        let head_key;
        {
            let (mut host, head, root) = fixture_host();
            head_key = head;
            host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
                .expect("the growth fixture WAL opens");
            let installed = install_fixture_creation_operation(&mut host);
            host.install_echo_operation_action_admission_policy_v1(invocation_policy());
            for index in 0..create_count {
                let node = NodeKey {
                    warp_id: root.warp_id,
                    local_id: make_node_id(&format!("recovery-created-{index}")),
                };
                let basis = host
                    .echo_operation_evaluation_basis_v1(
                        head,
                        warp_core::echo_operation_anchored_node_absent_application_basis_v1(node),
                    )
                    .expect("the exact absent-node basis resolves");
                let invocation =
                    EchoOperationInvocation::anchored_node_attachment_create_if_absent(
                        installed.package_id(),
                        installed.operation_coordinate(),
                        basis,
                        digest("fixture-authority-grant"),
                        EchoOperationBudgetV1::new(16, 4_096, 4_096),
                        node,
                        b"created".to_vec(),
                    )
                    .to_canonical_bytes()
                    .expect("growth invocation encodes");
                let envelope = warp_core::echo_operation_action_envelope_v1(
                    IngressTarget::ExactHead { key: head },
                    invocation,
                )
                .expect("growth Action encodes");
                let id = host
                    .app()
                    .submit_intent_with_runtime_wal_ack(envelope)
                    .expect("growth Action is durable")
                    .submission_id;
                host.tick_once().expect("growth Action reaches its Tick");
                assert!(matches!(
                    host.echo_operation_action_outcome_v1(&id),
                    Some(EchoOperationActionOutcomeV1::Committed(_))
                ));
                created_nodes.push(node);
                if retain_stale && index == 1 {
                    let late_node = NodeKey {
                        warp_id: root.warp_id,
                        local_id: make_node_id("delayed-absent"),
                    };
                    let basis = host
                        .echo_operation_evaluation_basis_v1(
                            head,
                            warp_core::echo_operation_anchored_node_absent_application_basis_v1(
                                late_node,
                            ),
                        )
                        .expect("the delayed basis resolves");
                    stale_invocation = Some(
                        EchoOperationInvocation::anchored_node_attachment_create_if_absent(
                            installed.package_id(),
                            installed.operation_coordinate(),
                            basis,
                            digest("fixture-authority-grant"),
                            EchoOperationBudgetV1::new(16, 4_096, 4_096),
                            late_node,
                            b"late".to_vec(),
                        )
                        .to_canonical_bytes()
                        .expect("delayed invocation encodes"),
                    );
                }
            }
            if let Some(invocation) = stale_invocation {
                let envelope = warp_core::echo_operation_action_envelope_v1(
                    IngressTarget::ExactHead { key: head },
                    invocation,
                )
                .expect("delayed Action encodes");
                let id = host
                    .app()
                    .submit_intent_with_runtime_wal_ack(envelope)
                    .expect("delayed Action is durable")
                    .submission_id;
                host.tick_once()
                    .expect("delayed Action receives a decision");
                // The delayed node is still absent, so under dependency-scoped
                // validity (#837) the stale-based creation commits.
                assert!(matches!(
                    host.echo_operation_action_outcome_v1(&id),
                    Some(EchoOperationActionOutcomeV1::Committed(_))
                ));
            }
        }
        let (mut reopened, _, _) = fixture_host();
        reopened
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("fresh host recovers every honest decision");
        let recovery = reopened
            .runtime_wal()
            .expect("recovered WAL exists")
            .recover_read_only()
            .expect("recovered evidence is inspectable");
        let work = recovery
            .echo_operation_parent_state_work_for_test(reopened.runtime(), reopened.provenance())
            .expect("parent-state validation remains lawful");
        let ticks = create_count + usize::from(retain_stale);
        // Under dependency-scoped validity (#837) the stale-based creation
        // commits, so it adds one node and its bytes to the final state.
        let created = create_count + usize::from(retain_stale);
        assert!(
            work.replayed_patches <= 2 * ticks,
            "replay must not reapply every prefix: {work:?}"
        );
        assert!(
            work.peak_retained_states <= 2,
            "one worldline needs one cursor plus one transient simulation: {work:?}"
        );
        assert!(
            work.peak_retained_node_records <= 2 * (created + 1),
            "{work:?}"
        );
        assert!(work.peak_retained_tick_records <= 2 * ticks, "{work:?}");
        assert!(
            work.peak_retained_atom_bytes
                <= 2 * (b"before".len()
                    + create_count * b"created".len()
                    + usize::from(retain_stale) * b"late".len()),
            "{work:?}"
        );
        if !retain_stale {
            // The last composition retains its parent cursor and the larger child.
            assert_eq!(
                work.peak_retained_node_records,
                2 * create_count + 1,
                "{work:?}"
            );
            assert_eq!(
                work.peak_retained_tick_records,
                2 * create_count - 1,
                "{work:?}"
            );
            assert_eq!(
                work.peak_retained_atom_bytes,
                2 * b"before".len() + (2 * create_count - 1) * b"created".len(),
                "{work:?}"
            );
        }
        let state = reopened
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("recovered worldline exists")
            .state();
        for node in created_nodes {
            assert!(
                matches!(state.store(&node.warp_id).and_then(|store| store.node_attachment(&node.local_id)),
                Some(AttachmentValue::Atom(atom)) if atom.bytes.as_ref() == b"created")
            );
        }
    }
}

#[cfg(feature = "host_test")]
#[test]
fn scheduler_action_hot_path_uses_bounded_indexes() {
    let (mut host, head_key, node) = fixture_host();
    host.enable_in_memory_runtime_wal()
        .expect("the indexed scheduler fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let invocation = action_invocation(
        &host,
        &installed,
        head_key,
        node,
        b"before",
        b"indexed-after",
    );
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        invocation,
    )
    .expect("the invocation becomes an Action");
    host.app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the Action acceptance is durable");
    host.runtime_wal()
        .expect("the runtime WAL remains enabled")
        .reset_recover_read_only_call_count_for_test();
    host.runtime()
        .reset_receipt_correlation_full_scan_count_for_test();

    host.tick_once()
        .expect("the indexed Action reaches one scheduler Tick");

    assert_eq!(
        host.runtime_wal()
            .expect("the runtime WAL remains enabled")
            .recover_read_only_call_count_for_test(),
        0,
        "Action admission must not replay all committed WAL history"
    );
    assert_eq!(
        host.runtime()
            .receipt_correlation_full_scan_count_for_test(),
        0,
        "Tick persistence must consume newly committed correlations directly"
    );
}

#[test]
fn typed_action_obstruction_is_durable_and_contributes_no_mutation() {
    let wal_dir = TempWalDir::new();
    let submission_id;
    let state_root_before;

    {
        let (mut host, head_key, node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the obstruction fixture WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        state_root_before = host
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("the worldline exists")
            .state()
            .state_root();
        let application_basis = application_basis();
        let evaluation_basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis)
            .expect("Echo resolves the honest parent basis");
        let invocation = canonical_invocation(
            &installed,
            evaluation_basis,
            node,
            digest("intentionally-wrong-value-precondition"),
            b"must-not-appear".to_vec(),
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
        );
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("the obstructed invocation is still a canonical Action");
        submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the Action itself is durably accepted")
            .submission_id;
        let steps = host
            .tick_once()
            .expect("typed obstruction is a lawful scheduler decision");
        let host = TrustedRuntimeHost::from_parts(host.into_parts());
        let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
            host.echo_operation_action_outcome_v1(&submission_id)
        else {
            panic!("the Action retains its typed evaluator obstruction");
        };
        assert_eq!(
            obstruction.kind(),
            EchoOperationObstructionKindV1::PreconditionMismatch
        );
        let decision = obstruction
            .decision_coordinate()
            .expect("the terminal obstruction names its deciding Tick");
        assert_eq!(decision.writer_head(), head_key);
        assert_eq!(
            decision.worldline_tick_after(),
            steps[0].worldline_tick_after
        );
        assert_eq!(decision.commit_id(), steps[0].commit_hash);
        assert_eq!(decision.member_index(), 0);
        let state = host
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("the decided worldline exists")
            .state();
        assert_eq!(state.state_root(), state_root_before);
        assert_eq!(
            state
                .store(&node.warp_id)
                .and_then(|store| store.node_attachment(&node.local_id)),
            Some(&AttachmentValue::Atom(AtomPayload::new(
                make_type_id("operation-fixture-atom"),
                Bytes::from_static(b"before"),
            )))
        );
        assert!(state
            .tick_history()
            .last()
            .expect("the obstruction is represented by one decided Tick")
            .2
            .ops()
            .is_empty());

        #[cfg(feature = "host_test")]
        {
            let mut adversarial = host
                .runtime_wal()
                .expect("the obstruction fixture retains its WAL")
                .recover_read_only()
                .expect("the honest obstruction WAL recovers");
            adversarial.replace_echo_operation_action_obstruction_kind_for_test(
                submission_id,
                EchoOperationObstructionKindV1::BudgetExceeded,
            );
            assert!(matches!(
                adversarial.validate_echo_operation_parent_states_for_test(
                    host.runtime(),
                    host.provenance()
                ),
                Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch { .. })
            ));
            let mut forged_decision = host
                .runtime_wal()
                .expect("the obstruction fixture retains its WAL")
                .recover_read_only()
                .expect("the honest obstruction WAL recovers again");
            forged_decision
                .replace_echo_operation_action_decision_member_index_for_test(submission_id, 1);
            assert!(matches!(
                forged_decision.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
        }
    }

    let (mut recovered, head_key, node) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh host recovers the typed obstruction");
    let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
        recovered.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!("recovery restores the typed obstruction");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::PreconditionMismatch
    );
    let recovered_decision = obstruction
        .decision_coordinate()
        .expect("recovered obstruction retains its deciding Tick");
    assert_eq!(recovered_decision.writer_head(), head_key);
    assert_eq!(recovered_decision.member_index(), 0);
    let state = recovered
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the recovered worldline exists")
        .state();
    assert_eq!(state.state_root(), state_root_before);
    assert_eq!(
        state
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from_static(b"before"),
        )))
    );
}

#[test]
fn unavailable_action_package_does_not_poison_unrelated_scheduler_work() {
    let wal_dir = TempWalDir::new();
    let unavailable_submission_id;
    let valid_submission_id;
    let head_key;
    let node;

    {
        let (mut host, fixture_head, fixture_node) = fixture_host();
        head_key = fixture_head;
        node = fixture_node;
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the admission-obstruction fixture WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());

        let unavailable_package_bytes = operation_package_at(
            "echo.fixture.Unavailable.v1",
            make_type_id("operation-fixture-node"),
            make_type_id("operation-fixture-atom"),
        )
        .to_canonical_bytes()
        .expect("the unavailable package is canonical");
        let unavailable_package_id =
            warp_core::echo_operation_package_id_v1(&unavailable_package_bytes);
        let evaluation_basis = host
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .expect("Echo resolves the current exact parent basis");
        let unavailable_invocation =
            EchoOperationInvocation::anchored_node_attachment_compare_and_set(
                unavailable_package_id,
                "echo.fixture.Unavailable.v1",
                evaluation_basis,
                digest("fixture-authority-grant"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
                node,
                warp_core::echo_operation_atom_value_digest_v1(
                    make_type_id("operation-fixture-atom"),
                    b"before",
                ),
                b"must-not-appear".to_vec(),
            )
            .to_canonical_bytes()
            .expect("the unavailable-package invocation is canonical");
        unavailable_submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(
                warp_core::echo_operation_action_envelope_v1(
                    IngressTarget::ExactHead { key: head_key },
                    unavailable_invocation,
                )
                .expect("the unavailable-package invocation becomes an Action"),
            )
            .expect("the unavailable-package Action is durable before acknowledgement")
            .submission_id;

        let valid_invocation =
            action_invocation(&host, &installed, head_key, node, b"before", b"valid-after");
        valid_submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(
                warp_core::echo_operation_action_envelope_v1(
                    IngressTarget::ExactHead { key: head_key },
                    valid_invocation,
                )
                .expect("the valid invocation becomes an Action"),
            )
            .expect("the valid Action is durable before acknowledgement")
            .submission_id;

        let steps = host
            .tick_once()
            .expect("one unadmittable Action cannot abort unrelated scheduler work");
        assert_eq!(steps.len(), 1);
        assert!(matches!(
            host.echo_operation_action_outcome_v1(&valid_submission_id),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ));
        assert_eq!(
            host.echo_operation_action_admission_obstruction_v1(&unavailable_submission_id),
            Some(EchoOperationInvocationAdmissionErrorKind::OperationUnavailable)
        );
        assert!(host
            .echo_operation_action_outcome_v1(&unavailable_submission_id)
            .is_none());
        assert_eq!(host.runtime().pending_witnessed_submission_count(), 1);
        assert!(host
            .tick_once()
            .expect("quarantined admission work does not poison an idle pass")
            .is_empty());
    }

    let (mut recovered, recovered_head, recovered_node) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("fresh-host recovery restores the valid Tick and pending Action");
    recovered.install_echo_operation_action_admission_policy_v1(invocation_policy());
    assert!(matches!(
        recovered.echo_operation_action_outcome_v1(&valid_submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    let steps = recovered
        .tick_once()
        .expect("the recovered unavailable-package Action is quarantined");
    assert!(steps.is_empty());
    assert_eq!(
        recovered.echo_operation_action_admission_obstruction_v1(&unavailable_submission_id),
        Some(EchoOperationInvocationAdmissionErrorKind::OperationUnavailable)
    );
    assert!(recovered
        .tick_once()
        .expect("recovered quarantine remains idle without re-admission")
        .is_empty());
    assert_eq!(recovered.runtime().pending_witnessed_submission_count(), 1);
    assert_eq!(recovered_head, head_key);
    assert_eq!(recovered_node, node);
}

#[test]
fn run_until_idle_continues_after_admission_only_progress() {
    let (mut host, head_key, node) = fixture_host();
    host.enable_in_memory_runtime_wal()
        .expect("the bounded-admission fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    let valid_invocation =
        action_invocation(&host, &installed, head_key, node, b"before", b"valid-after");
    let valid_envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        valid_invocation,
    )
    .expect("the valid invocation becomes an Action");
    let valid_ingress_id = valid_envelope.ingress_id();

    let unavailable_package_bytes = operation_package_at(
        "echo.fixture.BoundedUnavailable.v1",
        make_type_id("operation-fixture-node"),
        make_type_id("operation-fixture-atom"),
    )
    .to_canonical_bytes()
    .expect("the unavailable package is canonical");
    let unavailable_package_id =
        warp_core::echo_operation_package_id_v1(&unavailable_package_bytes);
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("Echo resolves the current exact parent basis");
    let mut unavailable_envelopes = Vec::new();
    for ordinal in 0..4096_u32 {
        let unavailable_invocation =
            EchoOperationInvocation::anchored_node_attachment_compare_and_set(
                unavailable_package_id,
                "echo.fixture.BoundedUnavailable.v1",
                evaluation_basis,
                digest("fixture-authority-grant"),
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
                node,
                warp_core::echo_operation_atom_value_digest_v1(
                    make_type_id("operation-fixture-atom"),
                    b"before",
                ),
                format!("unavailable-{ordinal}").into_bytes(),
            )
            .to_canonical_bytes()
            .expect("the unavailable invocation is canonical");
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            unavailable_invocation,
        )
        .expect("the unavailable invocation becomes an Action");
        if envelope.ingress_id() < valid_ingress_id {
            unavailable_envelopes.push(envelope);
            if unavailable_envelopes.len() == ACTION_BATCH_CANDIDATE_LIMIT_V1 {
                break;
            }
        }
    }
    assert_eq!(
        unavailable_envelopes.len(),
        ACTION_BATCH_CANDIDATE_LIMIT_V1,
        "the deterministic fixture must fill the first bounded admission prefix"
    );
    for envelope in unavailable_envelopes {
        host.app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("each unavailable Action is durable");
    }
    let valid_submission_id = host
        .app()
        .submit_intent_with_runtime_wal_ack(valid_envelope)
        .expect("the later valid Action is durable")
        .submission_id;

    let report = host
        .run_until_idle(4)
        .expect("admission-only progress keeps the bounded drain alive");
    assert_eq!(report.committed_steps, 1);
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&valid_submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}

#[test]
fn action_outcome_attribution_ignores_application_controlled_scope_collisions() {
    let (mut host, head_key, node) = fixture_host();
    host.enable_in_memory_runtime_wal()
        .expect("the scope-collision fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    let valid_invocation =
        action_invocation(&host, &installed, head_key, node, b"before", b"after");
    let valid_envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        valid_invocation,
    )
    .expect("the valid invocation becomes an Action");
    let colliding_scope = NodeKey {
        warp_id: node.warp_id,
        local_id: warp_core::NodeId(valid_envelope.ingress_id()),
    };
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .expect("Echo resolves the current exact parent basis");
    let obstructed_invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        colliding_scope,
        warp_core::echo_operation_atom_value_digest_v1(
            make_type_id("operation-fixture-atom"),
            b"before",
        ),
        b"must-not-appear".to_vec(),
    )
    .to_canonical_bytes()
    .expect("the scope-collision invocation is canonical");
    let obstructed_envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        obstructed_invocation,
    )
    .expect("the scope-collision invocation becomes an Action");

    let valid_submission_id = host
        .app()
        .submit_intent_with_runtime_wal_ack(valid_envelope)
        .expect("the valid Action is durable")
        .submission_id;
    let obstructed_submission_id = host
        .app()
        .submit_intent_with_runtime_wal_ack(obstructed_envelope)
        .expect("the obstructed Action is durable")
        .submission_id;

    let steps = host
        .tick_once()
        .expect("scope values cannot change positional Action attribution");
    assert_eq!(steps.len(), 1);
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&valid_submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
        host.echo_operation_action_outcome_v1(&obstructed_submission_id)
    else {
        panic!("the colliding scope still receives its own typed obstruction");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::NodeMissing
    );
}

#[test]
fn identical_action_payloads_on_distinct_heads_keep_distinct_outcomes() {
    let (mut host, first_head, second_head, node) = fixture_host_with_two_worldlines();
    host.enable_in_memory_runtime_wal()
        .expect("the cross-head fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    let invocation = action_invocation(&host, &installed, first_head, node, b"before", b"after");
    let first_envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: first_head },
        invocation.clone(),
    )
    .expect("the first target accepts the canonical Action payload");
    let second_envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: second_head },
        invocation,
    )
    .expect("the second target accepts the same canonical Action payload");
    assert_eq!(first_envelope.ingress_id(), second_envelope.ingress_id());

    let first_submission_id = host
        .app()
        .submit_intent_with_runtime_wal_ack(first_envelope)
        .expect("the first target submission is durable")
        .submission_id;
    let second_submission_id = host
        .app()
        .submit_intent_with_runtime_wal_ack(second_envelope)
        .expect("the second target submission is durable")
        .submission_id;
    assert_ne!(first_submission_id, second_submission_id);

    let steps = host
        .tick_once()
        .expect("cross-head duplicate payloads retain distinct Action identities");
    assert_eq!(steps.len(), 2);
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&first_submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
        host.echo_operation_action_outcome_v1(&second_submission_id)
    else {
        panic!("the mismatched target retains its own typed basis obstruction");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::BasisChanged
    );
}

#[test]
fn cross_worldline_basis_obstruction_recovers_on_the_deciding_worldline() {
    let wal_dir = TempWalDir::new();
    let submission_id;

    {
        let (mut host, basis_head, target_head, node) = fixture_host_with_two_worldlines();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the cross-worldline obstruction WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());

        let invocation =
            action_invocation(&host, &installed, basis_head, node, b"before", b"after");
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: target_head },
            invocation,
        )
        .expect("the cross-worldline invocation becomes one Action");
        submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("the cross-worldline Action is durable")
            .submission_id;

        let steps = host
            .tick_once()
            .expect("the target worldline decides the basis obstruction");
        assert_eq!(steps.len(), 1);
        let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
            host.echo_operation_action_outcome_v1(&submission_id)
        else {
            panic!("the cross-worldline Action retains one typed obstruction");
        };
        assert_eq!(
            obstruction.kind(),
            EchoOperationObstructionKindV1::BasisChanged
        );
        assert_eq!(
            obstruction
                .decision_coordinate()
                .expect("the obstruction names its deciding Tick")
                .writer_head(),
            target_head
        );
    }

    let (mut recovered, _, recovered_target_head, _) = fixture_host_with_two_worldlines();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("fresh-host recovery resolves the target-worldline transition");
    let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
        recovered.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!("fresh-host recovery restores the cross-worldline obstruction");
    };
    assert_eq!(
        obstruction.kind(),
        EchoOperationObstructionKindV1::BasisChanged
    );
    assert_eq!(
        obstruction
            .decision_coordinate()
            .expect("the recovered obstruction names its deciding Tick")
            .writer_head(),
        recovered_target_head
    );
}

#[test]
fn recovery_separates_identical_commits_on_distinct_worldlines() {
    let (mut host, first_head, second_head, node) = fixture_host_with_two_worldlines();
    host.enable_in_memory_runtime_wal()
        .expect("the multi-worldline recovery fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    let mut submission_ids = Vec::new();
    for head_key in [first_head, second_head] {
        let invocation = action_invocation(&host, &installed, head_key, node, b"before", b"after");
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("the exact-head invocation becomes an Action");
        submission_ids.push(
            host.app()
                .submit_intent_with_runtime_wal_ack(envelope)
                .expect("the exact-head Action is durable")
                .submission_id,
        );
    }

    let steps = host
        .tick_once()
        .expect("both exact-head Actions commit in one scheduler pass");
    assert_eq!(steps.len(), 2);
    // The two ticks have identical state and patches. Before commit hash v3
    // their commit hashes were equal; v3 binds each receipt's attribution,
    // and the two submissions differ by worldline and head, so the commit
    // identities now differ too (#873). Recovery must still keep the two
    // worldlines' identical decisions apart.
    assert_ne!(steps[0].commit_hash, steps[1].commit_hash);

    let recovery = host
        .runtime_wal()
        .expect("the scheduler WAL remains enabled")
        .recover_read_only()
        .expect("identical decisions on distinct worldlines recover independently");
    for submission_id in submission_ids {
        assert!(recovery
            .echo_operation_action_outcomes
            .iter()
            .any(|(recovered, _, outcome)| {
                *recovered == submission_id
                    && matches!(outcome, EchoOperationActionOutcomeV1::Committed(_))
            }));
    }
}

#[test]
fn footprint_conflict_recovery_reconstructs_the_rejected_preparation() {
    let wal_dir = TempWalDir::new();
    let conflict_submission_id;

    {
        let (mut host, head_key, node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the footprint-conflict fixture WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());

        let mut submission_ids = Vec::new();
        for replacement in [b"after-a".as_slice(), b"after-b".as_slice()] {
            let invocation =
                action_invocation(&host, &installed, head_key, node, b"before", replacement);
            let envelope = warp_core::echo_operation_action_envelope_v1(
                IngressTarget::ExactHead { key: head_key },
                invocation,
            )
            .expect("the conflicting invocation becomes an Action");
            submission_ids.push(
                host.app()
                    .submit_intent_with_runtime_wal_ack(envelope)
                    .expect("the conflicting Action is durable")
                    .submission_id,
            );
        }

        let steps = host
            .tick_once()
            .expect("the scheduler lawfully classifies the footprint conflict");
        let host = TrustedRuntimeHost::from_parts(host.into_parts());
        assert_eq!(steps.len(), 1);
        conflict_submission_id = submission_ids
            .into_iter()
            .find(|submission_id| {
                matches!(
                    host.echo_operation_action_outcome_v1(submission_id),
                    Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(_))
                )
            })
            .expect("exactly one Action is rejected by the earlier applied footprint");
        let Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) =
            host.echo_operation_action_outcome_v1(&conflict_submission_id)
        else {
            panic!("the rejected Action retains typed conflict evidence");
        };
        let decision = conflict
            .decision_coordinate()
            .expect("the terminal conflict names its deciding Tick");
        assert_eq!(decision.writer_head(), head_key);
        assert_eq!(
            decision.worldline_tick_after(),
            steps[0].worldline_tick_after
        );
        assert_eq!(decision.commit_id(), steps[0].commit_hash);
        assert_eq!(decision.member_index(), 1);
        assert_eq!(conflict.blocked_by(), &[0]);

        #[cfg(feature = "host_test")]
        {
            let mut adversarial = host
                .runtime_wal()
                .expect("the conflict WAL remains enabled")
                .recover_read_only()
                .expect("the honest conflict batch recovers");
            adversarial.replace_echo_operation_action_conflict_preparation_for_test(
                conflict_submission_id,
                digest("forged-conflict-preparation"),
            );
            assert!(matches!(
                adversarial.validate_echo_operation_action_outcomes_for_test(),
                Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            ));
            let mut false_conflict = host
                .runtime_wal()
                .expect("the conflict WAL remains enabled")
                .recover_read_only()
                .expect("the honest conflict batch recovers again");
            false_conflict.replace_echo_operation_action_conflict_blockers_for_test(
                conflict_submission_id,
                Vec::new(),
            );
            assert!(matches!(
                false_conflict.validate_echo_operation_parent_states_for_test(
                    host.runtime(),
                    host.provenance()
                ),
                Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch { .. })
            ));
            // V3's other blocker rules (C016 "Required outcomes"): a blocker
            // list that does not strictly increase, a blocker that is not an
            // earlier member, and a blocker list unequal to the receipt's,
            // each refused.
            for blockers in [vec![0, 0], vec![1], vec![0, 2]] {
                let mut forged = host
                    .runtime_wal()
                    .expect("the conflict WAL remains enabled")
                    .recover_read_only()
                    .expect("the honest conflict batch recovers again");
                forged.replace_echo_operation_action_conflict_blockers_for_test(
                    conflict_submission_id,
                    blockers.clone(),
                );
                assert!(
                    forged
                        .validate_echo_operation_parent_states_for_test(
                            host.runtime(),
                            host.provenance()
                        )
                        .is_err(),
                    "V3 refuses the blockers {blockers:?}"
                );
            }

            // The reader-predicate gate for V3's recovery parts
            // (flyingrobots/echo#1372; C016 N4 rule 6), at the outcome
            // validator: the blocker order, the receipt's blockers and the
            // identity bindings. Each vector is refused there, and accepted
            // with only V3 removed: an empty blocker list, a list out of
            // order, a changed preparation identity and a changed invocation
            // identity. Parent-state
            // validation re-derives the conflict (the unit replay of
            // flyingrobots/echo#1289 and the preparation re-derivation), so
            // it still refuses each one with V3 removed; that overlap is
            // witnessed here, and the footprint recomputation is proved at
            // its helper (`conflict_blocker_predicate_is_proved_by_a_mutation`).
            let honest = || {
                host.runtime_wal()
                    .expect("the conflict WAL remains enabled")
                    .recover_read_only()
                    .expect("the honest conflict batch recovers")
            };
            let blockers = |replacement: Vec<u32>| {
                let mut recovery = honest();
                recovery.replace_echo_operation_action_conflict_blockers_for_test(
                    conflict_submission_id,
                    replacement,
                );
                recovery
            };
            let mut preparation = honest();
            preparation.replace_echo_operation_action_conflict_preparation_for_test(
                conflict_submission_id,
                digest("forged-conflict-preparation"),
            );
            let mut invocation = honest();
            invocation.replace_echo_operation_action_conflict_invocation_for_test(
                conflict_submission_id,
                digest("forged-conflict-invocation"),
            );
            for vector in [
                blockers(Vec::new()),
                blockers(vec![0, 0]),
                preparation,
                invocation,
            ] {
                use warp_core::{disable_reader_predicate_for_test, ReaderPredicateV1 as Pred};
                assert!(
                    matches!(
                        vector.validate_echo_operation_action_outcomes_for_test(),
                        Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
                    ),
                    "V3 refuses the vector"
                );
                let _off = disable_reader_predicate_for_test(Pred::V3);
                let accepted = vector.validate_echo_operation_action_outcomes_for_test();
                assert!(
                    accepted.is_ok(),
                    "V3 is the only outcome check that refuses the vector: {accepted:?}"
                );
                let replayed = vector.validate_echo_operation_parent_states_for_test(
                    host.runtime(),
                    host.provenance(),
                );
                assert!(
                    matches!(
                        replayed,
                        Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch { .. })
                    ),
                    "the re-derivation still refuses the vector: {replayed:?}"
                );
            }
        }
    }

    let (mut recovered, recovered_head, _) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("fresh-host recovery reconstructs the honest footprint conflict");
    let Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) =
        recovered.echo_operation_action_outcome_v1(&conflict_submission_id)
    else {
        panic!("fresh-host recovery restores the typed conflict");
    };
    assert_eq!(
        conflict
            .decision_coordinate()
            .expect("recovered conflict retains its deciding Tick")
            .writer_head(),
        recovered_head
    );
}

#[test]
fn dormant_head_actions_do_not_consume_runnable_head_admission_capacity() {
    let attachment_type = make_type_id("operation-fixture-atom");
    let (mut host, runnable_head, runnable_node, dormant_node) = fixture_host_with_bare_node(
        make_node_id("operation-fixture-dormant-node"),
        make_type_id("operation-fixture-node"),
        Some((attachment_type, b"dormant-before")),
    );
    let dormant_head = WriterHeadKey {
        worldline_id: runnable_head.worldline_id,
        head_id: make_head_id("operation-fixture-dormant-writer"),
    };
    let mut parts = host.into_parts();
    parts
        .runtime_mut()
        .register_writer_head(WriterHead::with_routing(
            dormant_head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            false,
        ))
        .expect("the dormant sibling head registers");
    host = TrustedRuntimeHost::from_parts(parts);
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());

    for ordinal in 0..ACTION_BATCH_CANDIDATE_LIMIT_V1 {
        let replacement = format!("dormant-after-{ordinal}");
        let invocation = action_invocation(
            &host,
            &installed,
            dormant_head,
            dormant_node,
            b"dormant-before",
            replacement.as_bytes(),
        );
        host.app()
            .submit_intent(
                warp_core::echo_operation_action_envelope_v1(
                    IngressTarget::ExactHead { key: dormant_head },
                    invocation,
                )
                .expect("the dormant invocation is one canonical Action"),
            )
            .expect("the dormant Action is accepted");
    }
    let mut parts = host.into_parts();
    parts
        .runtime_mut()
        .set_head_eligibility(dormant_head, HeadEligibility::Dormant)
        .expect("the sibling head becomes dormant before admission");
    host = TrustedRuntimeHost::from_parts(parts);
    assert!(host
        .tick_once()
        .expect("dormant Actions do not execute")
        .is_empty());

    let runnable_invocation = action_invocation(
        &host,
        &installed,
        runnable_head,
        runnable_node,
        b"before",
        b"runnable-after",
    );
    let runnable_submission_id = host
        .app()
        .submit_intent(
            warp_core::echo_operation_action_envelope_v1(
                IngressTarget::ExactHead { key: runnable_head },
                runnable_invocation,
            )
            .expect("the runnable invocation is one canonical Action"),
        )
        .expect("the runnable Action is accepted")
        .submission_id;

    let steps = host
        .tick_once()
        .expect("the runnable Action is not starved by the dormant head");
    assert_eq!(steps.len(), 1);
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&runnable_submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}

/// Two runnable heads on one worldline, each with an Action, in one pass.
fn two_head_actions(wal: Option<&TempWalDir>) -> (TrustedRuntimeHost, [warp_core::Hash; 2]) {
    let attachment_type = make_type_id("operation-fixture-atom");
    let (mut host, first_head, first_node, second_node) = fixture_host_with_bare_node(
        make_node_id("operation-fixture-sibling-node"),
        make_type_id("operation-fixture-node"),
        Some((attachment_type, b"sibling-before")),
    );
    let second_head = WriterHeadKey {
        worldline_id: first_head.worldline_id,
        head_id: make_head_id("operation-fixture-sibling-writer"),
    };
    let mut parts = host.into_parts();
    parts
        .runtime_mut()
        .register_writer_head(WriterHead::with_routing(
            second_head,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            false,
        ))
        .expect("the sibling head registers");
    host = TrustedRuntimeHost::from_parts(parts);
    if let Some(wal) = wal {
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal.path()))
            .expect("the filesystem WAL opens");
    }
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let mut submissions = [[0; 32]; 2];
    for (slot, (head, node, current, replacement)) in [
        (first_head, first_node, &b"before"[..], &b"first-after"[..]),
        (
            second_head,
            second_node,
            &b"sibling-before"[..],
            &b"second-after"[..],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let invocation = action_invocation(&host, &installed, head, node, current, replacement);
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head },
            invocation,
        )
        .expect("the invocation is one canonical Action");
        let mut app = host.app();
        submissions[slot] = if wal.is_some() {
            app.submit_intent_with_runtime_wal_ack(envelope)
                .expect("the Action acceptance is durable")
                .submission_id
        } else {
            app.submit_intent(envelope)
                .expect("the Action is accepted")
                .submission_id
        };
    }
    (host, submissions)
}

/// Ruling C004, S1 and Table 17b: heads that share a worldline settle in
/// sequence in one pass; the second unit is built on the first unit's
/// successor. A filesystem WAL refuses a pass that would write two Tick
/// transactions, and the log then holds none.
#[test]
fn two_heads_on_one_worldline_settle_in_sequence() {
    let (mut host, submissions) = two_head_actions(None);
    host.tick_once().expect("both heads settle in one pass");
    let receipts = submissions.map(|id| match host.echo_operation_action_outcome_v1(&id) {
        Some(EchoOperationActionOutcomeV1::Committed(receipt)) => receipt,
        other => panic!("each Action commits, got {other:?}"),
    });
    let (earlier, later) =
        if receipts[0].worldline_tick_after() < receipts[1].worldline_tick_after() {
            (&receipts[0], &receipts[1])
        } else {
            (&receipts[1], &receipts[0])
        };
    assert_eq!(
        later.worldline_tick_after().as_u64(),
        earlier.worldline_tick_after().as_u64() + 1,
        "the second unit is the next Tick of the worldline"
    );
    assert_eq!(
        later.state_root_before(),
        earlier.state_root_after(),
        "the second unit's basis is the first unit's successor"
    );
    assert_eq!(earlier.commit_global_tick(), later.commit_global_tick());
    let entry_for = |receipt: &warp_core::EchoOperationReceiptV1| {
        let tick = warp_core::WorldlineTick::from_raw(receipt.worldline_tick_after().as_u64() - 1);
        warp_core::ProvenanceStore::entry(
            host.provenance(),
            receipt.evaluation_basis().writer_head().worldline_id,
            tick,
        )
        .expect("each commit has its provenance entry")
    };
    let (earlier_entry, later_entry) = (entry_for(earlier), entry_for(later));
    assert_eq!(earlier_entry.expected.commit_hash, earlier.commit_id());
    assert_eq!(
        later_entry
            .parents
            .iter()
            .map(|parent| parent.commit_hash)
            .collect::<Vec<_>>(),
        [earlier.commit_id()],
        "the second unit names the first unit's commit as its parent"
    );

    let wal_dir = TempWalDir::new();
    let (mut host, _) = two_head_actions(Some(&wal_dir));
    let error = host
        .tick_once()
        .expect_err("a filesystem WAL refuses a pass with two Tick transactions");
    assert!(
        matches!(
            error,
            TrustedRuntimeHostError::Wal(
                TrustedRuntimeWalError::FilesystemAtomicBatchUnsupported {
                    transaction_count: 2,
                    ..
                }
            )
        ),
        "{error:?}"
    );
    // A fallible read of the log: recovery fails on an unreadable segment
    // rather than reporting an empty history.
    let recovery = host
        .runtime_wal()
        .expect("the WAL stays configured")
        .recover_read_only()
        .expect("the log recovers");
    assert!(
        recovery.provenance_entries.is_empty()
            && recovery.echo_operation_action_outcomes.is_empty(),
        "the log holds no Tick transaction"
    );
}

#[cfg(feature = "host_test")]
#[test]
fn scheduler_wal_failure_rolls_back_and_requeues_action() {
    let wal_dir = TempWalDir::new();
    let submission_id;
    let head_key;
    let node;

    {
        let (mut host, fixture_head, fixture_node) = fixture_host();
        head_key = fixture_head;
        node = fixture_node;
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the WAL-failure fixture opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        let invocation = action_invocation(
            &host,
            &installed,
            head_key,
            node,
            b"before",
            b"must-rollback",
        );
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("the invocation becomes one Action");
        submission_id = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("acceptance commits before the injected Tick failure")
            .submission_id;
        host.inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
            FilesystemWalFaultTarget::AppendFrame,
        ))
        .expect("the test injects one scheduler-WAL append failure");
        assert!(host.tick_once().is_err());
        assert!(host
            .echo_operation_action_outcome_v1(&submission_id)
            .is_none());
        assert!(matches!(
            host.runtime().observe_intent_outcome(&submission_id),
            warp_core::IntentOutcomeObservation::Pending {
                ticketed_ingress_id: None,
                ..
            }
        ));
        let state = host
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("the rolled-back worldline remains available")
            .state();
        assert_eq!(state.current_tick().as_u64(), 0);
        assert_eq!(
            state
                .store(&node.warp_id)
                .and_then(|store| store.node_attachment(&node.local_id)),
            Some(&AttachmentValue::Atom(AtomPayload::new(
                make_type_id("operation-fixture-atom"),
                Bytes::from_static(b"before"),
            )))
        );

        host.tick_once()
            .expect("the same host retries the still-pending Action");
        assert!(matches!(
            host.echo_operation_action_outcome_v1(&submission_id),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ));
        assert_eq!(
            host.runtime()
                .worldlines()
                .get(&head_key.worldline_id)
                .expect("the retried worldline remains available")
                .state()
                .store(&node.warp_id)
                .and_then(|store| store.node_attachment(&node.local_id)),
            Some(&AttachmentValue::Atom(AtomPayload::new(
                make_type_id("operation-fixture-atom"),
                Bytes::from_static(b"must-rollback"),
            )))
        );
    }

    let (mut recovered, _, _) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("recovery discards the failed Tick tail and restores the retry");
    assert!(matches!(
        recovered.runtime().observe_intent_outcome(&submission_id),
        warp_core::IntentOutcomeObservation::Decided { .. }
    ));
    assert!(matches!(
        recovered.echo_operation_action_outcome_v1(&submission_id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
}

#[cfg(feature = "host_test")]
#[test]
fn scheduler_tick_construction_failure_publishes_no_action_state_or_receipt() {
    let (mut host, head_key, node) = fixture_host();
    host.enable_in_memory_runtime_wal()
        .expect("the construction-failure fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let state_root_before = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the worldline exists")
        .state()
        .state_root();
    let invocation = action_invocation(
        &host,
        &installed,
        head_key,
        node,
        b"before",
        b"must-not-commit",
    );
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        invocation,
    )
    .expect("the invocation becomes one Action");
    let submission_id = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("acceptance is durable before Tick construction")
        .submission_id;
    host.inject_echo_operation_action_tick_construction_failure_for_test();

    let error = host
        .tick_once()
        .expect_err("the poisoned coordinate prevents Tick construction");
    assert!(
        matches!(
            &error,
            TrustedRuntimeHostError::Runtime(error)
                if matches!(
                    error.as_ref(),
                    RuntimeError::EchoOperationCommit(
                        EchoOperationCommitErrorV1::InjectedTickConstructionFailure
                    )
                )
        ),
        "unexpected construction error: {error:?}"
    );
    assert!(host
        .echo_operation_action_outcome_v1(&submission_id)
        .is_none());
    assert!(matches!(
        host.runtime().observe_intent_outcome(&submission_id),
        warp_core::IntentOutcomeObservation::Pending { .. }
    ));
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the failed Tick leaves the worldline available");
    assert_eq!(frontier.frontier_tick().as_u64(), 0);
    assert_eq!(frontier.state().state_root(), state_root_before);
    assert!(frontier.state().tick_history().is_empty());
    assert_eq!(
        frontier
            .state()
            .store(&node.warp_id)
            .and_then(|store| store.node_attachment(&node.local_id)),
        Some(&AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from_static(b"before"),
        )))
    );
    assert_eq!(
        host.runtime_wal()
            .expect("the WAL remains enabled")
            .commits()
            .iter()
            .map(|commit| commit.transaction_kind)
            .collect::<Vec<_>>(),
        vec![
            WalTransactionKind::ExecutableOperationInstallation,
            WalTransactionKind::SubmissionIntake,
        ]
    );
}

// =============================================================================
// Dependency-scoped Action validity (#837)
// =============================================================================

fn submit_action(
    host: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    invocation: Vec<u8>,
) -> warp_core::Hash {
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        invocation,
    )
    .expect("the invocation becomes one Action");
    host.app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the Action is durable")
        .submission_id
}

fn creation_action_invocation(
    host: &TrustedRuntimeHost,
    installed: &InstalledEchoOperation,
    head_key: WriterHeadKey,
    node: NodeKey,
    payload: &[u8],
) -> Vec<u8> {
    let evaluation_basis = host
        .echo_operation_evaluation_basis_v1(
            head_key,
            warp_core::echo_operation_anchored_node_absent_application_basis_v1(node),
        )
        .expect("Echo resolves the creation basis");
    EchoOperationInvocation::anchored_node_attachment_create_if_absent(
        installed.package_id(),
        installed.operation_coordinate(),
        evaluation_basis,
        digest("fixture-authority-grant"),
        EchoOperationBudgetV1::new(3, 64, 71),
        node,
        payload.to_vec(),
    )
    .to_canonical_bytes()
    .expect("the creation invocation is canonical")
}

fn outcome_is_committed(host: &TrustedRuntimeHost, id: &warp_core::Hash) -> bool {
    matches!(
        host.echo_operation_action_outcome_v1(id),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    )
}

fn outcome_is_basis_changed(host: &TrustedRuntimeHost, id: &warp_core::Hash) -> bool {
    matches!(
        host.echo_operation_action_outcome_v1(id),
        Some(EchoOperationActionOutcomeV1::Obstructed(obstruction))
            if obstruction.kind() == EchoOperationObstructionKindV1::BasisChanged
    )
}

#[test]
fn independent_actions_beyond_one_tick_all_commit_and_recover() {
    const ACTIONS: usize = 128;
    let wal_dir = TempWalDir::new();
    let submissions;
    {
        let (mut host, head_key, nodes) = fixture_host_with_independent_nodes(ACTIONS);
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        // Every Action is built against the same origin basis, before any of
        // them is decided.
        let invocations = nodes
            .iter()
            .map(|node| action_invocation(&host, &installed, head_key, *node, b"before", b"after"))
            .collect::<Vec<_>>();
        submissions = invocations
            .into_iter()
            .map(|invocation| submit_action(&mut host, head_key, invocation))
            .collect::<Vec<_>>();
        for _ in 0..ACTIONS.div_ceil(64) {
            host.tick_once().expect("the scheduler decides a batch");
        }
        assert!(
            submissions.iter().all(|id| outcome_is_committed(&host, id)),
            "Actions decided after the first Tick commit when their read is unchanged"
        );
    }
    let (mut recovered, _, _) = fixture_host_with_independent_nodes(ACTIONS);
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("recovery recomputes scoped validity and agrees");
    assert!(submissions
        .iter()
        .all(|id| outcome_is_committed(&recovered, id)));
}

/// Reads the whole receipt history of `head_key`'s worldline at `basis`, one
/// entry per page, and returns the submissions in page order.
fn paged_history_submissions(
    host: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    basis: u64,
    direction: warp_core::CausalReceiptHistoryDirection,
) -> Vec<warp_core::Hash> {
    let mut cursor = None;
    let mut submissions = Vec::new();
    loop {
        let page = host
            .app()
            .causal_receipt_history(warp_core::CausalReceiptHistoryRequest {
                worldline_id: head_key.worldline_id,
                basis_frontier_tick: warp_core::WorldlineTick::from_raw(basis),
                direction,
                page_size: 1,
                cursor,
            })
            .expect("the attributed history is readable");
        assert_eq!(
            page.completeness,
            warp_core::CausalReceiptHistoryCompleteness::Established,
            "every tick is attributed, so completeness is proven"
        );
        submissions.extend(page.entries.iter().map(|entry| entry.submission_id));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return submissions,
        }
    }
}

#[test]
fn an_action_tick_attributes_each_submission_and_the_attribution_recovers() {
    const ACTIONS: usize = 3;
    let wal_dir = TempWalDir::new();
    let (head_key, attribution, submissions) = {
        let (mut host, head_key, nodes) = fixture_host_with_independent_nodes(ACTIONS);
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        let invocations = nodes
            .iter()
            .map(|node| action_invocation(&host, &installed, head_key, *node, b"before", b"after"))
            .collect::<Vec<_>>();
        let mut submissions = invocations
            .into_iter()
            .map(|invocation| submit_action(&mut host, head_key, invocation))
            .collect::<Vec<_>>();
        host.tick_once()
            .expect("the scheduler decides the batch in one Tick");

        let receipt = warp_core::ProvenanceStore::entry(
            host.provenance(),
            head_key.worldline_id,
            warp_core::WorldlineTick::ZERO,
        )
        .expect("the Tick is retained")
        .tick_receipt
        .expect("a scheduler Tick retains its receipt");
        let attribution = receipt
            .attribution()
            .expect("a new Action Tick commits an attribution section")
            .to_vec();
        // One record per submission, in submission order.
        submissions.sort_unstable();
        assert_eq!(
            attribution
                .iter()
                .map(|record| record.submission_id)
                .collect::<Vec<_>>(),
            submissions
        );
        // Each Action's decision is exactly one receipt entry, and every entry
        // belongs to exactly one Action.
        let mut entries = attribution
            .iter()
            .map(|record| match &record.decision {
                warp_core::TickSubmissionDecision::ReceiptEntries(entries) => {
                    assert_eq!(entries.len(), 1, "an Action has one receipt entry");
                    entries[0]
                }
                warp_core::TickSubmissionDecision::NoMatchingRule => {
                    panic!("an Action is always decided by its own receipt entry")
                }
            })
            .collect::<Vec<_>>();
        entries.sort_unstable();
        assert_eq!(entries, vec![0, 1, 2]);
        assert_eq!(receipt.entries().len(), ACTIONS);

        // History pages resume inside the one tick, in both directions.
        assert_eq!(
            paged_history_submissions(
                &mut host,
                head_key,
                1,
                warp_core::CausalReceiptHistoryDirection::OldestFirst
            ),
            submissions
        );
        let mut newest_first = submissions.clone();
        newest_first.reverse();
        assert_eq!(
            paged_history_submissions(
                &mut host,
                head_key,
                1,
                warp_core::CausalReceiptHistoryDirection::NewestFirst
            ),
            newest_first
        );
        (head_key, attribution, submissions)
    };

    let (mut recovered, recovered_head, _) = fixture_host_with_independent_nodes(ACTIONS);
    assert_eq!(recovered_head, head_key);
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the attributed Tick recovers");
    let recovered_receipt = warp_core::ProvenanceStore::entry(
        recovered.provenance(),
        head_key.worldline_id,
        warp_core::WorldlineTick::ZERO,
    )
    .expect("the recovered Tick is retained")
    .tick_receipt
    .expect("the recovered Tick retains its receipt");
    assert_eq!(
        recovered_receipt.attribution(),
        Some(attribution.as_slice()),
        "recovery returns the attribution the Tick committed"
    );
    assert_eq!(
        paged_history_submissions(
            &mut recovered,
            head_key,
            1,
            warp_core::CausalReceiptHistoryDirection::OldestFirst
        ),
        submissions,
        "recovered history pages exactly as before restart"
    );
}

#[test]
fn an_action_whose_read_changed_is_obstructed_in_a_later_tick() {
    let (mut host, head_key, node) = fixture_host();
    host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
        .expect("the WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let first = action_invocation(&host, &installed, head_key, node, b"before", b"after");
    let stale = action_invocation(&host, &installed, head_key, node, b"before", b"other");

    let first = submit_action(&mut host, head_key, first);
    host.tick_once().expect("the first Action is decided");
    assert!(outcome_is_committed(&host, &first));

    let stale = submit_action(&mut host, head_key, stale);
    host.tick_once().expect("the stale Action is decided");
    assert!(
        outcome_is_basis_changed(&host, &stale),
        "the value it read changed, so it keeps the basis obstruction"
    );
}

#[test]
/// A value that changed and was restored cannot be corroborated at the origin
/// without replaying history, so the origin-built Action keeps the
/// whole-frontier rule (#837 review). Live and recovery agree on that.
fn a_restored_value_does_not_corroborate_its_origin_and_recovery_agrees() {
    let wal_dir = TempWalDir::new();
    let late;
    {
        let (mut host, head_key, node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        // Built at the origin, expecting `before`.
        let origin_built =
            action_invocation(&host, &installed, head_key, node, b"before", b"third");

        let change = action_invocation(&host, &installed, head_key, node, b"before", b"after");
        let change = submit_action(&mut host, head_key, change);
        host.tick_once().expect("the change is decided");
        assert!(outcome_is_committed(&host, &change));

        let restore = action_invocation(&host, &installed, head_key, node, b"after", b"before");
        let restore = submit_action(&mut host, head_key, restore);
        host.tick_once().expect("the restoration is decided");
        assert!(outcome_is_committed(&host, &restore));

        late = submit_action(&mut host, head_key, origin_built);
        host.tick_once()
            .expect("the origin-built Action is decided");
        assert!(
            outcome_is_basis_changed(&host, &late),
            "intervening writes to the target leave the origin uncorroborated"
        );
    }
    let (mut recovered, _, _) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("recovery recomputes scoped validity at the reconstructed parent");
    assert!(outcome_is_basis_changed(&recovered, &late));
}

#[test]
fn a_creation_whose_node_appeared_is_obstructed_in_a_later_tick() {
    let (mut host, head_key, _) = fixture_host();
    host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
        .expect("the WAL opens");
    let installed = install_fixture_creation_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let node = NodeKey {
        warp_id: make_warp_id("operation-fixture"),
        local_id: make_node_id("operation-fixture-scoped-created"),
    };
    let first = creation_action_invocation(&host, &installed, head_key, node, b"first");
    let second = creation_action_invocation(&host, &installed, head_key, node, b"second");

    let first = submit_action(&mut host, head_key, first);
    host.tick_once().expect("the first creation is decided");
    assert!(outcome_is_committed(&host, &first));

    let second = submit_action(&mut host, head_key, second);
    host.tick_once().expect("the second creation is decided");
    assert!(
        outcome_is_basis_changed(&host, &second),
        "the node is no longer absent, so the creation keeps the basis obstruction"
    );
}

#[test]
fn an_action_with_a_forged_origin_keeps_the_whole_frontier_rule() {
    let (mut host, head_key, nodes) = fixture_host_with_independent_nodes(2);
    host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
        .expect("the WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let honest = action_invocation(&host, &installed, head_key, nodes[1], b"before", b"after");
    // Same writer head and application basis, but a state root that the
    // worldline never held at that tick.
    let CanonicalValueV1::Map(mut basis) = decode_canonical_cbor_v1(
        &encode_canonical_cbor_v1(
            &decode_canonical_cbor_v1(&honest)
                .ok()
                .and_then(|value| match value {
                    CanonicalValueV1::Map(fields) => fields
                        .into_iter()
                        .find(|(key, _)| key == &CanonicalValueV1::Text("evaluation_basis".into()))
                        .map(|(_, value)| value),
                    _ => None,
                })
                .expect("the invocation carries its evaluation basis"),
        )
        .expect("the basis re-encodes"),
    )
    .expect("the basis decodes") else {
        panic!("the evaluation basis is a canonical map");
    };
    let state_root = basis
        .iter_mut()
        .find(|(key, _)| key == &CanonicalValueV1::Text("state_root".into()))
        .expect("the basis names its state root");
    state_root.1 = CanonicalValueV1::Bytes(digest("forged-origin").to_vec());
    let forged =
        replace_canonical_map_field(&honest, "evaluation_basis", CanonicalValueV1::Map(basis));

    let first = action_invocation(&host, &installed, head_key, nodes[0], b"before", b"after");
    let first = submit_action(&mut host, head_key, first);
    host.tick_once().expect("the first Action is decided");
    assert!(outcome_is_committed(&host, &first));

    let forged = submit_action(&mut host, head_key, forged);
    host.tick_once().expect("the forged Action is decided");
    assert!(
        outcome_is_basis_changed(&host, &forged),
        "an origin that history does not hold cannot earn scoped validity"
    );
}

// These exercise a runtime-selected frame, not an admitted effect profile.
fn effect_frame_limits() -> warp_core::edict_pure::EvaluationLimits {
    warp_core::edict_pure::EvaluationLimits {
        max_package_bytes: 32768,
        max_input_bytes: 1024,
        max_output_bytes: 1024,
        max_steps: 10000,
        max_allocated_bytes: 16777216,
    }
}

#[test]
fn effect_frame_binds_the_runtime_parent_before_reading() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("actual basis");
    let edge_type = make_type_id("effect-frame-range");
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[edge_type],
            0,
            EchoOperationBudgetV1::new(10000, 1024, 0),
            effect_frame_limits(),
        )
        .expect("exact runtime parent");
    assert_eq!(frame.evaluation_basis(), Some(basis));
    assert_eq!(
        frame
            .read_range(warp_core::OutgoingEdgeRange {
                source: node,
                edge_type
            })
            .expect("actual root range"),
        Some(vec![])
    );
    assert!(matches!(
        frame.readings().get(&warp_core::SlotId::Node(node)),
        Some(warp_core::SlotReading::Node(Some(_)))
    ));
    assert_eq!(frame.consumed(), EchoOperationBudgetV1::new(1, 64, 0));
    let package = hex::decode(
        include_str!("fixtures/edict-byte-concat/executable-operation-package.cbor.hex").trim(),
    )
    .expect("retained compiler package");
    let pin = hex::decode("ed480a332a9d5f84f7425e46ab0b08cca886c8a040e048145b88fba1e6e0415f")
        .expect("pin")
        .try_into()
        .expect("digest");
    let input = encode_canonical_cbor_v1(&CanonicalValueV1::Map(vec![
        (
            CanonicalValueV1::Text("firstFragment".into()),
            CanonicalValueV1::Bytes(b"a".to_vec()),
        ),
        (
            CanonicalValueV1::Text("secondFragment".into()),
            CanonicalValueV1::Bytes(b"b".to_vec()),
        ),
    ]))
    .expect("input");
    let expected = encode_canonical_cbor_v1(&CanonicalValueV1::Map(vec![(
        CanonicalValueV1::Text("bytes".into()),
        CanonicalValueV1::Bytes(b"ab".to_vec()),
    )]))
    .expect("independent output");
    assert_eq!(
        frame
            .evaluate_pure(&package, pin, &input)
            .expect("real compiler computation"),
        expected
    );
    assert_eq!(frame.evaluation_basis(), Some(basis));
    assert!(
        frame.consumed().steps() > 1,
        "read and computation share the meter"
    );
    assert_eq!(
        host.echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("unchanged basis"),
        basis
    );
}

fn effect_frame_host_after_round_trip(intermediate: &[u8]) -> (TrustedRuntimeHost, WriterHeadKey) {
    let (mut host, head, node) = fixture_host();
    host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
        .expect("WAL");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    for (before, after) in [
        (b"before".as_slice(), intermediate),
        (intermediate, b"before".as_slice()),
    ] {
        let invocation = action_invocation(&host, &installed, head, node, before, after);
        let id = submit_action(&mut host, head, invocation);
        host.tick_once().expect("decided runtime tick");
        assert!(outcome_is_committed(&host, &id));
    }
    (host, head)
}

#[test]
fn effect_frame_refuses_equal_reading_coordinates_from_another_commit_history() {
    let (first, head) = effect_frame_host_after_round_trip(b"first-intermediate");
    let (second, second_head) = effect_frame_host_after_round_trip(b"second-intermediate");
    assert_eq!(head, second_head);
    let expected = first
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("first basis");
    let actual = second
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("second basis");
    assert_eq!(expected.state_root(), actual.state_root());
    assert_eq!(expected.worldline_tick(), actual.worldline_tick());
    assert_eq!(expected.commit_global_tick(), actual.commit_global_tick());
    assert_ne!(expected.commit_id(), actual.commit_id());
    assert!(matches!(
        second.effect_evaluation_frame_v1(
            expected,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 1024, 0),
            effect_frame_limits()
        ),
        Err(TrustedRuntimeHostError::EffectFrameSetup(
            warp_core::edict_effects::EffectFrameSetupError::BasisMismatch
        ))
    ));
    let frame = second
        .effect_evaluation_frame_v1(
            actual,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 1024, 0),
            effect_frame_limits(),
        )
        .expect("current exact history succeeds");
    assert_eq!(frame.evaluation_basis(), Some(actual));
    assert_eq!(frame.consumed(), EchoOperationBudgetV1::new(0, 0, 0));
    assert!(frame.readings().is_empty());
}

#[test]
fn effect_frame_rejects_a_parent_for_an_unregistered_writer() {
    let (foreign, first, _, _) = fixture_host_with_two_worldlines();
    let basis = foreign
        .echo_operation_evaluation_basis_v1(first, application_basis())
        .expect("foreign registered writer");
    let (host, _, _) = fixture_host();
    assert!(matches!(host.effect_evaluation_frame_v1(
        basis, &[], 0, EchoOperationBudgetV1::new(10000, 1024, 0), effect_frame_limits()
    ), Err(TrustedRuntimeHostError::Runtime(error)) if matches!(*error, RuntimeError::UnknownHead(key) if key == first)));
}

#[test]
fn effect_frame_refuses_a_stale_parent_after_a_decided_tick() {
    let (mut host, head, node) = fixture_host();
    host.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
        .expect("WAL");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let stale = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("original parent");
    let invocation = action_invocation(&host, &installed, head, node, b"before", b"after");
    let id = submit_action(&mut host, head, invocation);
    host.tick_once().expect("decided tick");
    assert!(outcome_is_committed(&host, &id));
    assert!(matches!(
        host.effect_evaluation_frame_v1(
            stale,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 1024, 0),
            effect_frame_limits()
        ),
        Err(TrustedRuntimeHostError::EffectFrameSetup(
            warp_core::edict_effects::EffectFrameSetupError::BasisMismatch
        ))
    ));
}

#[test]
fn effect_frame_bound_parent_retains_the_resource_ceiling() {
    let (host, head, _) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("actual parent");
    assert!(matches!(
        host.effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(536_870_913, 1024, 0),
            effect_frame_limits()
        ),
        Err(TrustedRuntimeHostError::EffectFrameSetup(
            warp_core::edict_effects::EffectFrameSetupError::ResourceCeilingExceeded
        ))
    ));
    assert_eq!(
        host.echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("unchanged parent"),
        basis
    );
}

fn recorded_read_package() -> (Vec<u8>, [u8; 32]) {
    let raw = hex::decode(
        include_str!("fixtures/edict-node-read/single-executable-operation-package.hex").trim(),
    )
    .expect("retained compiler package");
    let pin = hex::decode("8daf204e17c3dfd695043d009f15222aea2b3063164f867b9b5a22003ad7e4ed")
        .expect("pin")
        .try_into()
        .expect("digest");
    (raw, pin)
}
fn recorded_read_input(node: NodeKey, expected: &[u8]) -> Vec<u8> {
    encode_canonical_cbor_v1(&CanonicalValueV1::Map(vec![
        (
            CanonicalValueV1::Text("address".into()),
            CanonicalValueV1::Map(vec![
                (
                    CanonicalValueV1::Text("warpId".into()),
                    CanonicalValueV1::Bytes(node.warp_id.0.to_vec()),
                ),
                (
                    CanonicalValueV1::Text("nodeId".into()),
                    CanonicalValueV1::Bytes(node.local_id.0.to_vec()),
                ),
                (
                    CanonicalValueV1::Text("typeId".into()),
                    CanonicalValueV1::Bytes(make_type_id("operation-fixture-atom").0.to_vec()),
                ),
            ]),
        ),
        (
            CanonicalValueV1::Text("expected".into()),
            CanonicalValueV1::Bytes(expected.to_vec()),
        ),
    ]))
    .expect("canonical input")
}
fn recorded_read_limits() -> warp_core::edict_read::ReadLimits {
    warp_core::edict_read::ReadLimits {
        evaluation: effect_frame_limits(),
        max_reads: 64,
        max_read_bytes: 1048576,
    }
}

#[test]
fn recorded_effect_frame_interprets_actual_atom_reads_and_retains_dependencies() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    let aperture = [node];
    let plain = warp_core::edict_read::ReadView::at(frontier, &aperture).expect("plain control");
    let (package, pin) = recorded_read_package();
    let input = recorded_read_input(node, b"before");
    let control =
        warp_core::edict_read::evaluate(&package, pin, &input, &plain, recorded_read_limits())
            .expect("standalone control");
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    let output = frame
        .evaluate_read(&package, pin, &input, &aperture, recorded_read_limits())
        .expect("interpreted read");
    assert_eq!(
        output,
        encode_canonical_cbor_v1(&CanonicalValueV1::Bytes(b"before".to_vec()))
            .expect("literal output")
    );
    assert_eq!(output, control.output);
    assert_eq!(frame.readings().len(), 2);
    assert!(matches!(
        frame.readings().get(&warp_core::SlotId::Node(node)),
        Some(warp_core::SlotReading::Node(Some(_)))
    ));
    let attachment = warp_core::AttachmentKey::node_alpha(node);
    assert_eq!(
        frame
            .readings()
            .get(&warp_core::SlotId::Attachment(attachment)),
        Some(&warp_core::SlotReading::Attachment(Some(
            AttachmentValue::Atom(AtomPayload::new(
                make_type_id("operation-fixture-atom"),
                Bytes::from_static(b"before")
            ))
        )))
    );
    assert!(frame.footprint().n_read.iter().any(|key| *key == node));
    assert!(frame
        .footprint()
        .a_read
        .iter()
        .any(|key| *key == attachment));
    assert_eq!(frame.consumed().read_bytes(), 134);
    assert_eq!(frame.consumed().steps(), control.steps + 2);
    assert_eq!(frame.allocated_bytes(), control.allocated_bytes + 262);
    assert_eq!(frame.evaluation_basis(), Some(basis));
}

/// Steps of the retained bounded-read package on an `n`-byte atom with an equal
/// expected value, through `edict_read::evaluate` and through the effect-frame
/// read; then the frame's steps after a following bounded-pure component whose
/// bytes equality compares two equal `m`-byte values.
fn bounded_read_steps_through_both_entry_paths(n: usize, m: usize) -> (u64, u64, u64) {
    let payload = vec![b'a'; n];
    let (host, head, nodes) = fixture_host_with_attachment(
        1,
        Some(AttachmentValue::Atom(AtomPayload::new(
            make_type_id("operation-fixture-atom"),
            Bytes::from(payload.clone()),
        ))),
    );
    let node = nodes[0];
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    let aperture = [node];
    let plain = warp_core::edict_read::ReadView::at(frontier, &aperture).expect("plain control");
    let (package, pin) = recorded_read_package();
    let input = recorded_read_input(node, &payload);
    let control =
        warp_core::edict_read::evaluate(&package, pin, &input, &plain, recorded_read_limits())
            .expect("standalone control");
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    frame
        .evaluate_read(&package, pin, &input, &aperture, recorded_read_limits())
        .expect("interpreted read");
    let read = frame.consumed().steps();
    let pure = hex::decode(
        include_str!("fixtures/edict-byte-equality/payload-executable-operation-package.cbor.hex")
            .trim(),
    )
    .expect("bounded-pure package");
    let pure_pin = hex::decode("4f850549859ef9eda931c10cd084415a7ecd4606c4e1d9a702660204d9e0d196")
        .expect("pin")
        .try_into()
        .expect("digest");
    let compared = vec![0xff; m];
    let pure_input = encode_canonical_cbor_v1(&CanonicalValueV1::Map(vec![
        (
            CanonicalValueV1::Text("basisPayload".into()),
            CanonicalValueV1::Bytes(compared.clone()),
        ),
        (
            CanonicalValueV1::Text("observedPayload".into()),
            CanonicalValueV1::Bytes(compared),
        ),
    ]))
    .expect("pure input");
    frame
        .evaluate_pure(&pure, pure_pin, &pure_input)
        .expect("bounded-pure component");
    (control.steps, read, frame.consumed().steps())
}

/// Ruling C011: both existing entry points apply the bounded-read kind's
/// meter, so neither charges a step per delivered or compared byte, and the
/// frame keeps its relation to the standalone control (frame = standalone + 2).
#[test]
fn bounded_read_meter_same_through_both_entry_paths() {
    let (standalone_empty, frame_empty, _) = bounded_read_steps_through_both_entry_paths(0, 0);
    let (standalone_full, frame_full, _) = bounded_read_steps_through_both_entry_paths(64, 0);
    assert_eq!(
        standalone_full, standalone_empty,
        "edict_read::evaluate: steps at n = 64 equal steps at n = 0"
    );
    assert_eq!(
        frame_full, frame_empty,
        "effect-frame read: steps at n = 64 equal steps at n = 0"
    );
    // Absolute anchor: the retained program's 67 steps under this kind's
    // meter, derived from its charge sites (`edict_read/meter_tests.rs`,
    // `SUCCESS_STEPS`); the type id here has the same 32-byte length.
    assert_eq!(standalone_empty, 67);
    assert_eq!(frame_empty, standalone_empty + 2);
    assert_eq!(frame_full, standalone_full + 2);
}

/// After a successful read component the frame's selection is the shared meter
/// again: a bounded-pure bytes equality in the next component charges one
/// step per compared byte (`edict_byte_equality_tests` pins that charge).
#[test]
fn read_meter_selection_restored_after_success_in_an_effect_frame() {
    let (_, read_short, after_short) = bounded_read_steps_through_both_entry_paths(5, 0);
    let (_, read_long, after_long) = bounded_read_steps_through_both_entry_paths(5, 64);
    assert_eq!(read_short, read_long, "the same read component");
    assert_eq!(
        (after_long - read_long) - (after_short - read_short),
        64,
        "the next component's equality of two 64-byte operands charges 64 steps"
    );
}

#[test]
fn recorded_effect_frame_retains_absence_and_stops_after_an_authored_obstruction() {
    let (host, head, root) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let missing = NodeKey {
        local_id: make_node_id("recorded-absent"),
        ..root
    };
    let (package, pin) = recorded_read_package();
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    assert!(matches!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(missing, b""),
            &[missing],
            recorded_read_limits()
        ),
        Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
            warp_core::edict_read::ReadError::Obstructed {
                cause: warp_core::edict_read::ReadObstruction::Missing,
                ..
            }
        ))
    ));
    assert_eq!(
        frame.readings().get(&warp_core::SlotId::Node(missing)),
        Some(&warp_core::SlotReading::Node(None))
    );
    assert_eq!(frame.readings().len(), 1);
    assert!(frame.footprint().n_read.iter().any(|key| *key == missing));
    let consumed = frame.consumed();
    assert_eq!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(root, b"before"),
            &[root],
            recorded_read_limits()
        ),
        Err(warp_core::edict_effects::EffectFrameError::Terminated)
    );
    assert_eq!(frame.consumed(), consumed);
}

#[test]
fn recorded_effect_frame_refuses_outside_aperture_without_graph_observations() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let (package, pin) = recorded_read_package();
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    assert_eq!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(node, b"before"),
            &[],
            recorded_read_limits()
        ),
        Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
            warp_core::edict_read::ReadError::OutsideAperture(node)
        ))
    );
    assert!(frame.readings().is_empty());
    assert_eq!(frame.consumed().read_bytes(), 0);
}

#[test]
fn recorded_effect_frame_keeps_the_resolved_prefix_on_read_budget_failure() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let (package, pin) = recorded_read_package();
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 64, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    assert_eq!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(node, b"before"),
            &[node],
            recorded_read_limits()
        ),
        Err(warp_core::edict_effects::EffectFrameError::Read(
            warp_core::edict_effects::EffectRangeReadError::BudgetExceeded
        ))
    );
    assert_eq!(frame.consumed().read_bytes(), 64);
    assert_eq!(frame.readings().len(), 1);
    assert!(matches!(
        frame.readings().get(&warp_core::SlotId::Node(node)),
        Some(warp_core::SlotReading::Node(Some(_)))
    ));
}

#[test]
fn recorded_effect_frame_cannot_reset_work_between_compiler_packages() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let (package, pin) = recorded_read_package();
    let input = recorded_read_input(node, b"before");
    let mut control = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("control");
    control
        .evaluate_read(&package, pin, &input, &[node], recorded_read_limits())
        .expect("control succeeds");
    let steps = control.consumed().steps();
    let limits = warp_core::edict_pure::EvaluationLimits {
        max_steps: 2 * steps - 1,
        ..effect_frame_limits()
    };
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(limits.max_steps, 4096, 0),
            limits,
        )
        .expect("bounded frame");
    frame
        .evaluate_read(&package, pin, &input, &[node], recorded_read_limits())
        .expect("first package fits");
    assert!(matches!(
        frame.evaluate_read(&package, pin, &input, &[node], recorded_read_limits()),
        Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
            warp_core::edict_read::ReadError::Evaluation(
                warp_core::edict_pure::EvaluationError::StepBudgetExceeded
            )
        ))
    ));
}

#[test]
fn recorded_effect_frame_keeps_atom_failures_and_their_resolved_slots() {
    use warp_core::edict_read::{ReadError, ReadObstruction};
    for (attachment, cause) in [
        (None, ReadObstruction::Missing),
        (
            Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id("wrong-atom-type"),
                Bytes::from_static(b"before"),
            ))),
            ReadObstruction::TypeMismatch,
        ),
        (
            Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id("operation-fixture-atom"),
                Bytes::from(vec![0; 1048577]),
            ))),
            ReadObstruction::AtomTooLarge,
        ),
    ] {
        let (host, head, nodes) = fixture_host_with_attachment(1, attachment.clone());
        let node = nodes[0];
        let basis = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("parent");
        let (package, pin) = recorded_read_package();
        let mut frame = host
            .effect_evaluation_frame_v1(
                basis,
                &[],
                0,
                EchoOperationBudgetV1::new(10000, 2097152, 0),
                effect_frame_limits(),
            )
            .expect("bound frame");
        assert_eq!(
            frame.evaluate_read(
                &package,
                pin,
                &recorded_read_input(node, b""),
                &[node],
                recorded_read_limits()
            ),
            Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
                ReadError::Obstructed {
                    coordinate: if cause == ReadObstruction::Missing {
                        "text.FactMissing"
                    } else {
                        "text.FactMalformed"
                    }
                    .into(),
                    cause,
                }
            ))
        );
        assert_eq!(frame.readings().len(), 2);
        assert_eq!(
            frame.readings().get(&warp_core::SlotId::Attachment(
                warp_core::AttachmentKey::node_alpha(node)
            )),
            Some(&warp_core::SlotReading::Attachment(attachment))
        );
    }
}

#[test]
fn recorded_effect_frame_keeps_actual_values_when_the_authored_guard_refuses() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let (package, pin) = recorded_read_package();
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    assert_eq!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(node, b"different"),
            &[node],
            recorded_read_limits()
        ),
        Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
            warp_core::edict_read::ReadError::Obstructed {
                coordinate: "text.BasisNotCanonical".into(),
                cause: warp_core::edict_read::ReadObstruction::Guard,
            }
        ))
    );
    assert_eq!(frame.readings().len(), 2);
    assert_eq!(
        frame.readings().get(&warp_core::SlotId::Attachment(
            warp_core::AttachmentKey::node_alpha(node)
        )),
        Some(&warp_core::SlotReading::Attachment(Some(
            AttachmentValue::Atom(AtomPayload::new(
                make_type_id("operation-fixture-atom"),
                Bytes::from_static(b"before")
            ))
        )))
    );
}

#[test]
fn recorded_effect_frame_cannot_widen_frame_decode_and_output_limits() {
    use warp_core::edict_pure::EvaluationError;
    for (limits, error, observations) in [
        (
            warp_core::edict_pure::EvaluationLimits {
                max_package_bytes: 1,
                ..effect_frame_limits()
            },
            EvaluationError::PackageTooLarge,
            0,
        ),
        (
            warp_core::edict_pure::EvaluationLimits {
                max_input_bytes: 1,
                ..effect_frame_limits()
            },
            EvaluationError::InputTooLarge,
            0,
        ),
        (
            warp_core::edict_pure::EvaluationLimits {
                max_output_bytes: 1,
                ..effect_frame_limits()
            },
            EvaluationError::OutputBudgetExceeded,
            2,
        ),
    ] {
        let (host, head, node) = fixture_host();
        let basis = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("parent");
        let (package, pin) = recorded_read_package();
        let mut frame = host
            .effect_evaluation_frame_v1(
                basis,
                &[],
                0,
                EchoOperationBudgetV1::new(10000, 4096, 0),
                limits,
            )
            .expect("bound frame");
        assert_eq!(
            frame.evaluate_read(
                &package,
                pin,
                &recorded_read_input(node, b"before"),
                &[node],
                recorded_read_limits()
            ),
            Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
                warp_core::edict_read::ReadError::Evaluation(error)
            ))
        );
        assert_eq!(frame.readings().len(), observations);
    }
}

#[test]
fn recorded_effect_frame_refuses_invalid_apertures_before_reading() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let (package, pin) = recorded_read_package();
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    assert_eq!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(node, b"before"),
            &[node, node],
            recorded_read_limits()
        ),
        Err(warp_core::edict_effects::EffectFrameError::BoundedRead(
            warp_core::edict_read::ReadError::InvalidAperture
        ))
    );
    assert!(frame.readings().is_empty());
    assert_eq!(frame.consumed(), EchoOperationBudgetV1::new(0, 0, 0));
}

// Typed-law witnesses use real runtime-owned frontiers and the retained compiler package.
fn effect_law_value(
    nodes: &[warp_core::TypeId],
    atoms: &[warp_core::TypeId],
    portals: &[warp_core::TypeId],
    max_reads: u64,
) -> CanonicalValueV1 {
    use CanonicalValueV1 as V;
    let mut fields = Vec::new();
    for (name, ids) in [
        ("read_node_types", nodes),
        ("write_node_types", &[][..]),
        ("atom_types", atoms),
        ("range_edge_types", &[][..]),
        ("write_edge_types", &[][..]),
        ("portal_owner_types", portals),
    ] {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        fields.push((
            V::Text(name.into()),
            V::Array(ids.iter().map(|id| V::Bytes(id.0.to_vec())).collect()),
        ));
    }
    for (name, count) in [
        ("max_reads", max_reads),
        ("max_writes", 0),
        ("max_range_edges", 0),
    ] {
        fields.push((V::Text(name.into()), V::Integer(i128::from(count))));
    }
    V::Map(fields)
}

fn typed_effect_frame(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    law: CanonicalValueV1,
) -> warp_core::edict_effects::EffectEvaluationFrame<'_> {
    let law = warp_core::edict_effects::EffectFootprintLaw::from_canonical_bytes(
        &encode_canonical_cbor_v1(&law).expect("law bytes"),
    )
    .expect("valid law");
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    host.effect_evaluation_frame_v1(
        basis,
        &[],
        65536,
        EchoOperationBudgetV1::new(100000, 16777216, 0),
        effect_frame_limits(),
    )
    .expect("bound frame")
    .with_footprint_law(law)
    .expect("unused law-bound frame")
}

#[test]
fn typed_effect_node_reads_authorize_actual_types_and_keep_named_absence_distinct() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError};
    let (host, head, root) = fixture_host();
    let actual = make_type_id("operation-fixture-node");
    let a = make_type_id("absent-a");
    let b = make_type_id("absent-b");
    let c = make_type_id("absent-c");
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[actual], &[], &[], 1));
    assert_eq!(
        frame.read_typed_node(root, a).expect("actual type wins"),
        Some(NodeRecord { ty: actual })
    );
    assert!(frame
        .authorized_reads()
        .contains(&(warp_core::SlotId::Node(root), actual)));
    let mut denied = typed_effect_frame(&host, head, effect_law_value(&[a], &[], &[], 1));
    assert_eq!(
        denied.read_typed_node(root, a),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert!(denied.readings().is_empty());
    assert_eq!(
        denied.read_typed_node(root, actual),
        Err(EffectFrameError::Terminated)
    );

    let mut zero = typed_effect_frame(&host, head, effect_law_value(&[actual], &[], &[], 0));
    assert_eq!(
        zero.read_typed_node(root, actual),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert!(zero.readings().is_empty());

    let absent = NodeKey {
        local_id: make_node_id("typed-missing"),
        ..root
    };
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[a, b, c], &[], &[], 2));
    for ty in [a, a, b] {
        assert_eq!(frame.read_typed_node(absent, ty), Ok(None));
    }
    assert_eq!(frame.authorized_reads().len(), 2);
    assert!(frame
        .authorized_reads()
        .contains(&(warp_core::SlotId::Node(absent), a)));
    assert!(frame
        .authorized_reads()
        .contains(&(warp_core::SlotId::Node(absent), b)));
    assert_eq!(
        frame.read_typed_node(absent, c),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert_eq!(frame.authorized_reads().len(), 2);
}

#[test]
fn typed_effect_compiled_reads_check_actual_atom_type_and_reject_untyped_bypass() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError, TypedNodeRead};
    let (host, head, root) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let atom_type = make_type_id("operation-fixture-atom");
    let aperture = [TypedNodeRead {
        node: root,
        absent_node_type: make_type_id("irrelevant-when-present"),
    }];
    let (package, pin) = recorded_read_package();
    let mut frame = typed_effect_frame(
        &host,
        head,
        effect_law_value(&[node_type], &[atom_type], &[], 2),
    );
    assert_eq!(
        frame
            .evaluate_typed_read(
                &package,
                pin,
                &recorded_read_input(root, b"before"),
                &aperture,
                recorded_read_limits()
            )
            .expect("compiled read"),
        encode_canonical_cbor_v1(&CanonicalValueV1::Bytes(b"before".to_vec()))
            .expect("typed-law fixture and independently encoded witness")
    );
    assert_eq!(frame.authorized_reads().len(), 2);
    let mut denied = typed_effect_frame(&host, head, effect_law_value(&[node_type], &[], &[], 2));
    assert_eq!(
        denied.evaluate_typed_read(
            &package,
            pin,
            &recorded_read_input(root, b"before"),
            &aperture,
            recorded_read_limits()
        ),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert_eq!(
        denied.readings().len(),
        1,
        "the unauthorized atom is never retained"
    );
    let mut frame = typed_effect_frame(
        &host,
        head,
        effect_law_value(&[node_type], &[atom_type], &[], 2),
    );
    assert_eq!(
        frame.evaluate_read(
            &package,
            pin,
            &recorded_read_input(root, b"before"),
            &[root],
            recorded_read_limits()
        ),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert!(frame.readings().is_empty());
    assert_eq!(frame.consumed(), EchoOperationBudgetV1::new(0, 0, 0));
}

#[test]
fn typed_effect_unreachable_warp_is_refused_before_target_resolution() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError};
    let (host, head, root) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[node_type], &[], &[], 4));
    assert_eq!(
        frame.read_typed_node(
            NodeKey {
                warp_id: make_warp_id("unregistered"),
                ..root
            },
            node_type
        ),
        Err(EffectFrameError::Read(
            EffectRangeReadError::UnreachableWarp
        ))
    );
    assert!(frame.readings().is_empty());
}

#[test]
fn typed_effect_law_refuses_noncanonical_sets_shapes_and_oversized_counts() {
    use warp_core::edict_effects::{EffectFootprintLaw, EffectLawError};
    use CanonicalValueV1 as V;
    let base = effect_law_value(&[], &[], &[], 0);
    let V::Map(fields) = base else { unreachable!() };
    // Each count above its effect-profile ceiling names that ceiling (#1023).
    for (name, invalid, refusal) in [
        ("max_reads", V::Integer(4097), EffectLawError::MaxReads),
        ("max_writes", V::Integer(257), EffectLawError::MaxWrites),
        (
            "max_range_edges",
            V::Integer(65537),
            EffectLawError::MaxRangeEdges,
        ),
        ("max_reads", V::Integer(-1), EffectLawError::InvalidLaw),
        (
            "read_node_types",
            V::Array(vec![V::Bytes(vec![2; 32]), V::Bytes(vec![1; 32])]),
            EffectLawError::InvalidLaw,
        ),
        (
            "atom_types",
            V::Array(vec![V::Bytes(vec![1; 32]), V::Bytes(vec![1; 32])]),
            EffectLawError::InvalidLaw,
        ),
        (
            "portal_owner_types",
            V::Array(vec![V::Bytes(vec![1; 31])]),
            EffectLawError::InvalidLaw,
        ),
    ] {
        let mut bad = fields.clone();
        bad.iter_mut()
            .find(|(key, _)| *key == V::Text(name.into()))
            .expect("typed-law fixture and independently encoded witness")
            .1 = invalid;
        assert_eq!(
            EffectFootprintLaw::from_canonical_bytes(
                &encode_canonical_cbor_v1(&V::Map(bad))
                    .expect("typed-law fixture and independently encoded witness")
            ),
            Err(refusal),
            "{name}"
        );
    }
    for (name, ceiling) in [
        ("max_reads", 4096),
        ("max_writes", 256),
        ("max_range_edges", 65536),
    ] {
        let mut at_ceiling = fields.clone();
        at_ceiling
            .iter_mut()
            .find(|(key, _)| *key == V::Text(name.into()))
            .expect("typed-law fixture")
            .1 = V::Integer(ceiling);
        assert!(
            EffectFootprintLaw::from_canonical_bytes(
                &encode_canonical_cbor_v1(&V::Map(at_ceiling)).expect("typed-law fixture")
            )
            .is_ok(),
            "{name} at its ceiling"
        );
    }
    let mut missing = fields.clone();
    missing.pop();
    assert_eq!(
        EffectFootprintLaw::from_canonical_bytes(
            &encode_canonical_cbor_v1(&V::Map(missing))
                .expect("typed-law fixture and independently encoded witness")
        ),
        Err(EffectLawError::InvalidLaw)
    );
    let mut extra = fields;
    extra.push((V::Text("extra".into()), V::Integer(0)));
    assert_eq!(
        EffectFootprintLaw::from_canonical_bytes(
            &encode_canonical_cbor_v1(&V::Map(extra))
                .expect("typed-law fixture and independently encoded witness")
        ),
        Err(EffectLawError::InvalidLaw)
    );
    assert_eq!(
        EffectFootprintLaw::from_canonical_bytes(&[0xbf, 0xff]),
        Err(EffectLawError::InvalidLaw)
    );
}

fn typed_portal_fixture(
    beta: bool,
    depth: usize,
) -> (TrustedRuntimeHost, WriterHeadKey, NodeKey, Vec<NodeKey>) {
    use warp_core::{
        AttachmentKey, EdgeRecord, PortalInit, TickCommitStatus, WarpOp, WarpTickPatchV1,
    };
    let (host, head, root) = fixture_host();
    let mut state = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("typed-law fixture and independently encoded witness")
        .state()
        .warp_state()
        .clone();
    let mut owner = root;
    let mut owners = Vec::new();
    for index in 0..depth {
        owners.push(owner);
        let child = NodeKey {
            warp_id: make_warp_id(&format!("typed-child-{index}")),
            local_id: make_node_id("child-root"),
        };
        let mut ops = Vec::new();
        let portal = if beta {
            let edge = warp_core::EdgeKey {
                warp_id: owner.warp_id,
                local_id: warp_core::make_edge_id("beta-portal-edge"),
            };
            state
                .store_mut(&owner.warp_id)
                .expect("typed-law fixture and independently encoded witness")
                .insert_edge(
                    owner.local_id,
                    EdgeRecord {
                        id: edge.local_id,
                        from: owner.local_id,
                        to: owner.local_id,
                        ty: make_type_id("beta-edge"),
                    },
                );
            AttachmentKey::edge_beta(edge)
        } else {
            AttachmentKey::node_alpha(owner)
        };
        ops.push(WarpOp::OpenPortal {
            key: portal,
            child_warp: child.warp_id,
            child_root: child.local_id,
            init: PortalInit::Empty {
                root_record: NodeRecord {
                    ty: make_type_id("operation-child-node"),
                },
            },
        });
        WarpTickPatchV1::new(0, [0; 32], TickCommitStatus::Committed, vec![], vec![], ops)
            .apply_to_state(&mut state)
            .expect("lawful portal");
        state
            .store_mut(&child.warp_id)
            .expect("typed-law fixture and independently encoded witness")
            .set_node_attachment(
                child.local_id,
                Some(AttachmentValue::Atom(AtomPayload::new(
                    make_type_id("operation-fixture-atom"),
                    Bytes::from_static(b"before"),
                ))),
            );
        owner = child;
    }
    let (host, head) =
        fixture_runtime_host(WorldlineState::new(state, root).expect("portal state"));
    (host, head, owner, owners)
}

#[test]
fn typed_effect_portal_chain_is_witnessed_root_first_and_reused_at_the_same_parent() {
    use warp_core::edict_effects::TypedNodeRead;
    use warp_core::{AttachmentKey, SlotId};
    let (host, head, target, owners) = typed_portal_fixture(false, 2);
    let child_type = make_type_id("operation-child-node");
    let law = effect_law_value(
        &[child_type],
        &[make_type_id("operation-fixture-atom")],
        &[make_type_id("operation-fixture-node"), child_type],
        6,
    );
    let mut frame = typed_effect_frame(&host, head, law);
    let (package, pin) = recorded_read_package();
    assert_eq!(
        frame
            .evaluate_typed_read(
                &package,
                pin,
                &recorded_read_input(target, b"before"),
                &[TypedNodeRead {
                    node: target,
                    absent_node_type: child_type
                }],
                recorded_read_limits()
            )
            .expect("descended compiled read"),
        encode_canonical_cbor_v1(&CanonicalValueV1::Bytes(b"before".to_vec()))
            .expect("typed-law fixture and independently encoded witness")
    );
    for owner in owners {
        assert!(frame.readings().contains_key(&SlotId::Node(owner)));
        assert_eq!(
            frame
                .readings()
                .get(&SlotId::Attachment(AttachmentKey::node_alpha(owner))),
            Some(&warp_core::SlotReading::Attachment(Some(
                AttachmentValue::Descend(if owner.warp_id == make_warp_id("operation-fixture") {
                    make_warp_id("typed-child-0")
                } else {
                    target.warp_id
                })
            )))
        );
    }
    assert_eq!(frame.authorized_reads().len(), 6);
    let before = frame.consumed();
    assert_eq!(
        frame.read_typed_node(target, child_type),
        Ok(Some(NodeRecord { ty: child_type }))
    );
    assert_eq!(
        frame.consumed().steps() - before.steps(),
        1,
        "validated immutable portals are reused"
    );
    assert_eq!(frame.consumed().read_bytes() - before.read_bytes(), 64);
}

#[test]
fn typed_effect_portal_permissions_precede_descended_data_and_beta_owner_reads() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError};
    let child_type = make_type_id("operation-child-node");
    for beta in [false, true] {
        let (host, head, target, _) = typed_portal_fixture(beta, 1);
        let portal_types = if beta {
            vec![make_type_id("operation-fixture-node")]
        } else {
            vec![]
        };
        let mut frame = typed_effect_frame(
            &host,
            head,
            effect_law_value(&[child_type], &[], &portal_types, 4),
        );
        assert_eq!(
            frame.read_typed_node(target, child_type),
            Err(EffectFrameError::Read(
                EffectRangeReadError::FootprintLawViolation
            ))
        );
        assert!(
            frame.readings().is_empty(),
            "neither the unauthorized owner nor the target is retained"
        );
    }
}

fn typed_range_frame(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    node_type: warp_core::TypeId,
    edge_type: warp_core::TypeId,
    max_edges: u64,
) -> warp_core::edict_effects::EffectEvaluationFrame<'_> {
    use CanonicalValueV1 as V;
    let V::Map(mut fields) = effect_law_value(&[node_type], &[], &[], 2) else {
        unreachable!()
    };
    for (name, value) in [
        (
            "range_edge_types",
            V::Array(vec![V::Bytes(edge_type.0.to_vec())]),
        ),
        ("max_range_edges", V::Integer(i128::from(max_edges))),
    ] {
        fields
            .iter_mut()
            .find(|(key, _)| *key == V::Text(name.into()))
            .expect("typed-law fixture and independently encoded witness")
            .1 = value;
    }
    let law = warp_core::edict_effects::EffectFootprintLaw::from_canonical_bytes(
        &encode_canonical_cbor_v1(&V::Map(fields))
            .expect("typed-law fixture and independently encoded witness"),
    )
    .expect("typed-law fixture and independently encoded witness");
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("typed-law fixture and independently encoded witness");
    host.effect_evaluation_frame_v1(
        basis,
        &[edge_type],
        65536,
        EchoOperationBudgetV1::new(100000, 16777216, 0),
        effect_frame_limits(),
    )
    .expect("typed-law fixture and independently encoded witness")
    .with_footprint_law(law)
    .expect("typed-law fixture and independently encoded witness")
}

#[test]
fn typed_effect_ranges_enforce_source_types_whole_bucket_limits_and_no_untyped_bypass() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError};
    use warp_core::{OutgoingEdgeRange, SlotId, TypeId};
    let (host, head, root) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let edge_type = make_type_id("typed-range");
    let range = OutgoingEdgeRange {
        source: root,
        edge_type,
    };
    let mut frame = typed_range_frame(&host, head, node_type, edge_type, 3);
    assert_eq!(
        frame.read_typed_range(range, make_type_id("unused-if-present")),
        Ok(Some(vec![]))
    );
    assert!(frame
        .authorized_reads()
        .contains(&(SlotId::OutgoingEdges(range), TypeId([0; 32]))));
    let mut denied = typed_range_frame(&host, head, make_type_id("wrong-owner-type"), edge_type, 3);
    assert_eq!(
        denied.read_typed_range(range, node_type),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert!(denied.readings().is_empty());
    let mut denied = typed_range_frame(&host, head, node_type, edge_type, 3);
    assert_eq!(
        denied.read_range(range),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert_eq!(denied.consumed(), EchoOperationBudgetV1::new(0, 0, 0));

    let mut state = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("typed-law fixture and independently encoded witness")
        .state()
        .warp_state()
        .clone();
    for (index, ty) in [
        edge_type,
        make_type_id("distractor"),
        make_type_id("distractor"),
    ]
    .into_iter()
    .enumerate()
    {
        state
            .store_mut(&root.warp_id)
            .expect("typed-law fixture and independently encoded witness")
            .insert_edge(
                root.local_id,
                warp_core::EdgeRecord {
                    id: warp_core::make_edge_id(&format!("typed-range-{index}")),
                    from: root.local_id,
                    to: root.local_id,
                    ty,
                },
            );
    }
    let (host, head) = fixture_runtime_host(
        WorldlineState::new(state, root)
            .expect("typed-law fixture and independently encoded witness"),
    );
    let mut frame = typed_range_frame(&host, head, node_type, edge_type, 1);
    assert_eq!(
        frame.read_typed_range(range, node_type),
        Err(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))
    );
    assert_eq!(
        frame.readings().len(),
        1,
        "the whole bucket refuses before any edge observation"
    );
    let mut frame = typed_range_frame(&host, head, node_type, edge_type, 3);
    assert_eq!(
        frame
            .read_typed_range(range, node_type)
            .expect("typed-law fixture and independently encoded witness")
            .expect("typed-law fixture and independently encoded witness")
            .len(),
        1
    );
    assert_eq!(
        frame.consumed(),
        EchoOperationBudgetV1::new(4, 256, 0),
        "nonmatching edges count"
    );
}

#[test]
fn typed_effect_atom_absence_uses_named_type_and_present_mismatch_uses_actual_type() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError, TypedNodeRead};
    use warp_core::edict_read::{ReadError, ReadObstruction};
    use warp_core::{AttachmentKey, SlotId};
    let node_type = make_type_id("operation-fixture-node");
    let atom_type = make_type_id("operation-fixture-atom");
    let (package, pin) = recorded_read_package();
    for allow in [true, false] {
        let (host, head, nodes) = fixture_host_with_attachment(1, None);
        let node = nodes[0];
        let atom_types = if allow { vec![atom_type] } else { vec![] };
        let mut frame = typed_effect_frame(
            &host,
            head,
            effect_law_value(&[node_type], &atom_types, &[], 2),
        );
        let error = frame.evaluate_typed_read(
            &package,
            pin,
            &recorded_read_input(node, b""),
            &[TypedNodeRead {
                node,
                absent_node_type: node_type,
            }],
            recorded_read_limits(),
        );
        if allow {
            assert!(matches!(
                error,
                Err(EffectFrameError::BoundedRead(ReadError::Obstructed {
                    cause: ReadObstruction::Missing,
                    ..
                }))
            ));
            assert!(frame.authorized_reads().contains(&(
                SlotId::Attachment(AttachmentKey::node_alpha(node)),
                atom_type
            )));
            assert_eq!(
                frame
                    .readings()
                    .get(&SlotId::Attachment(AttachmentKey::node_alpha(node))),
                Some(&warp_core::SlotReading::Attachment(None))
            );
        } else {
            assert_eq!(
                error,
                Err(EffectFrameError::Read(
                    EffectRangeReadError::FootprintLawViolation
                ))
            );
            assert_eq!(frame.readings().len(), 1);
        }
    }
    let (host, head, node) = fixture_host();
    let mut input = decode_canonical_cbor_v1(&recorded_read_input(node, b"before"))
        .expect("typed-law fixture and independently encoded witness");
    let CanonicalValueV1::Map(fields) = &mut input else {
        unreachable!()
    };
    let (_, CanonicalValueV1::Map(address)) = fields
        .iter_mut()
        .find(|(key, _)| *key == CanonicalValueV1::Text("address".into()))
        .expect("typed-law fixture and independently encoded witness")
    else {
        unreachable!()
    };
    address
        .iter_mut()
        .find(|(key, _)| *key == CanonicalValueV1::Text("typeId".into()))
        .expect("typed-law fixture and independently encoded witness")
        .1 = CanonicalValueV1::Bytes(make_type_id("unadmitted-requested-type").0.to_vec());
    let mut frame = typed_effect_frame(
        &host,
        head,
        effect_law_value(&[node_type], &[atom_type], &[], 2),
    );
    assert!(matches!(
        frame.evaluate_typed_read(
            &package,
            pin,
            &encode_canonical_cbor_v1(&input)
                .expect("typed-law fixture and independently encoded witness"),
            &[TypedNodeRead {
                node,
                absent_node_type: node_type
            }],
            recorded_read_limits()
        ),
        Err(EffectFrameError::BoundedRead(ReadError::Obstructed {
            cause: ReadObstruction::TypeMismatch,
            ..
        }))
    ));
    assert!(frame.authorized_reads().contains(&(
        SlotId::Attachment(AttachmentKey::node_alpha(node)),
        atom_type
    )));
}

#[test]
fn typed_effect_portal_authorization_does_not_grant_ordinary_node_read_permission() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError};
    let (host, head, target, owners) = typed_portal_fixture(false, 1);
    let parent_type = make_type_id("operation-fixture-node");
    let child_type = make_type_id("operation-child-node");
    let mut frame = typed_effect_frame(
        &host,
        head,
        effect_law_value(&[child_type], &[], &[parent_type], 3),
    );
    assert_eq!(
        frame.read_typed_node(target, child_type),
        Ok(Some(NodeRecord { ty: child_type }))
    );
    assert!(frame
        .authorized_reads()
        .contains(&(warp_core::SlotId::Node(owners[0]), parent_type)));
    assert_eq!(
        frame.read_typed_node(owners[0], parent_type),
        Err(EffectFrameError::Read(
            EffectRangeReadError::FootprintLawViolation
        )),
        "deduplication must not bypass the permission role"
    );
}

#[test]
fn typed_effect_portal_resolutions_keep_atomic_budget_and_storage_prefixes() {
    use warp_core::edict_effects::{EffectFootprintLaw, EffectFrameError, EffectRangeReadError};
    let (host, head, target, owners) = typed_portal_fixture(false, 1);
    let parent_type = make_type_id("operation-fixture-node");
    let child_type = make_type_id("operation-child-node");
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("typed-law fixture and independently encoded witness");
    for (steps, bytes, storage, want_steps, want_bytes, want_storage) in [
        (1, 1024, 16777216, 1, 64, 256),
        (10, 128, 16777216, 2, 128, 448),
        (10, 1024, 512, 2, 128, 448),
    ] {
        let law = EffectFootprintLaw::from_canonical_bytes(
            &encode_canonical_cbor_v1(&effect_law_value(&[child_type], &[], &[parent_type], 4))
                .expect("typed-law fixture and independently encoded witness"),
        )
        .expect("typed-law fixture and independently encoded witness");
        let mut frame = host
            .effect_evaluation_frame_v1(
                basis,
                &[],
                0,
                EchoOperationBudgetV1::new(steps, bytes, 0),
                warp_core::edict_pure::EvaluationLimits {
                    max_allocated_bytes: storage,
                    ..effect_frame_limits()
                },
            )
            .expect("typed-law fixture and independently encoded witness")
            .with_footprint_law(law)
            .expect("typed-law fixture and independently encoded witness");
        assert_eq!(
            frame.read_typed_node(target, child_type),
            Err(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))
        );
        assert_eq!(
            frame.consumed(),
            EchoOperationBudgetV1::new(want_steps, want_bytes, 0)
        );
        assert_eq!(frame.allocated_bytes(), want_storage);
        assert!(!frame
            .readings()
            .contains_key(&warp_core::SlotId::Node(target)));
        if want_steps == 2 {
            assert!(frame
                .readings()
                .contains_key(&warp_core::SlotId::Node(owners[0])));
        }
        assert_eq!(
            frame.read_typed_node(target, child_type),
            Err(EffectFrameError::Terminated)
        );
    }
}

#[test]
fn typed_effect_law_cannot_be_installed_after_work_or_on_an_unbound_frame() {
    use warp_core::edict_effects::{EffectFootprintLaw, EffectFrameSetupError};
    let (host, head, root) = fixture_host();
    let node_type = make_type_id("operation-fixture-node");
    let bytes = encode_canonical_cbor_v1(&effect_law_value(&[node_type], &[], &[], 1))
        .expect("typed-law fixture and independently encoded witness");
    let law = || {
        EffectFootprintLaw::from_canonical_bytes(&bytes)
            .expect("typed-law fixture and independently encoded witness")
    };
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[node_type], &[], &[], 1));
    frame
        .read_typed_node(root, node_type)
        .expect("typed-law fixture and independently encoded witness");
    assert!(matches!(
        frame.with_footprint_law(law()),
        Err(EffectFrameSetupError::InvalidLawBinding)
    ));
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("typed-law fixture and independently encoded witness");
    let reads = warp_core::edict_effects::EffectRangeReadSession::new(
        frontier,
        &[],
        0,
        EchoOperationBudgetV1::new(100, 1000, 0),
    );
    let frame = warp_core::edict_effects::EffectEvaluationFrame::new(reads, effect_frame_limits())
        .expect("typed-law fixture and independently encoded witness");
    assert!(matches!(
        frame.with_footprint_law(law()),
        Err(EffectFrameSetupError::InvalidLawBinding)
    ));
}

#[test]
fn typed_effect_direct_portal_atom_probe_requires_portal_owner_permission() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError, TypedNodeRead};
    use warp_core::edict_read::{ReadError, ReadObstruction};
    let (host, head, _, owners) = typed_portal_fixture(false, 1);
    let owner = owners[0];
    let ty = make_type_id("operation-fixture-node");
    let (package, pin) = recorded_read_package();
    for allow in [true, false] {
        let (nodes, portals) = if allow {
            (vec![], vec![ty])
        } else {
            (vec![ty], vec![])
        };
        let mut frame = typed_effect_frame(&host, head, effect_law_value(&nodes, &[], &portals, 2));
        let result = frame.evaluate_typed_read(
            &package,
            pin,
            &recorded_read_input(owner, b""),
            &[TypedNodeRead {
                node: owner,
                absent_node_type: ty,
            }],
            recorded_read_limits(),
        );
        if allow {
            assert!(matches!(
                result,
                Err(EffectFrameError::BoundedRead(ReadError::Obstructed {
                    cause: ReadObstruction::AtomRequired,
                    ..
                }))
            ));
            assert_eq!(frame.authorized_reads().len(), 2);
            assert!(frame.authorized_reads().contains(&(
                warp_core::SlotId::Attachment(warp_core::AttachmentKey::node_alpha(owner)),
                ty
            )));
        } else {
            assert_eq!(
                result,
                Err(EffectFrameError::Read(
                    EffectRangeReadError::FootprintLawViolation
                ))
            );
            assert!(frame.readings().is_empty());
        }
    }
}

#[test]
fn typed_effect_compiled_apertures_refuse_duplicate_and_unordered_declarations_before_work() {
    use warp_core::edict_effects::{EffectFrameError, TypedNodeRead};
    let (host, head, root) = fixture_host();
    let ty = make_type_id("operation-fixture-node");
    let node = TypedNodeRead {
        node: root,
        absent_node_type: ty,
    };
    let other = TypedNodeRead {
        node: NodeKey {
            local_id: make_node_id("another-declaration"),
            ..root
        },
        absent_node_type: ty,
    };
    let mut descending = vec![node, other];
    descending.sort_by_key(|declaration| std::cmp::Reverse(declaration.node));
    let (package, pin) = recorded_read_package();
    for aperture in [vec![node, node], descending, vec![node; 65537]] {
        let mut frame = typed_effect_frame(&host, head, effect_law_value(&[ty], &[], &[], 4));
        assert_eq!(
            frame.evaluate_typed_read(
                &package,
                pin,
                &recorded_read_input(root, b"before"),
                &aperture,
                recorded_read_limits()
            ),
            Err(EffectFrameError::BoundedRead(
                warp_core::edict_read::ReadError::InvalidAperture
            ))
        );
        assert_eq!(frame.consumed(), EchoOperationBudgetV1::new(0, 0, 0));
        assert!(frame.readings().is_empty());
    }
}

#[test]
fn typed_read_image_keeps_exact_node_bytes_digest_and_runtime_parent() {
    use warp_core::edict_effects::EffectReadSetView;
    let (host, head, node) = fixture_host();
    let ty = make_type_id("operation-fixture-node");
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[ty], &[], &[], 1));
    frame.read_typed_node(node, ty).expect("node resolution");
    let image = frame.into_read_set_image(4096).expect("bounded image");
    assert_eq!(image.evaluation_basis(), basis);
    assert_eq!(image.consumed(), EchoOperationBudgetV1::new(1, 64, 0));
    assert_eq!(
        image.allocated_bytes(),
        192,
        "export preserves evaluation accounting without refunding it"
    );
    let mut want = vec![0_u8; 216];
    want[0..8].copy_from_slice(&1_u64.to_le_bytes());
    want[16..48].copy_from_slice(&node.warp_id.0);
    want[48..80].copy_from_slice(&node.local_id.0);
    want[120..152].copy_from_slice(&ty.0);
    let digest = blake3::hash(&[b"echo.bridge.node-value.v1\0".as_slice(), &ty.0].concat());
    want[152..184].copy_from_slice(digest.as_bytes());
    assert_eq!(image.as_bytes(), want);
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical borrowed view");
    assert_eq!(view.rows().len(), 1);
    assert!(view.pairs().is_empty());
    assert_eq!(
        view.rows().as_ptr().cast::<u8>(),
        image.as_bytes()[8..].as_ptr(),
        "rows borrow the image"
    );
    let want_digest =
        blake3::hash(&[b"echo.bridge.read-set.v2\0".as_slice(), want.as_slice()].concat());
    assert_eq!(image.digest(), *want_digest.as_bytes());
    assert_eq!(view.digest(), image.digest());
}

#[test]
fn typed_read_image_retains_distinct_named_absence_and_refuses_legacy_export() {
    use warp_core::edict_effects::{EffectReadImageError, EffectReadSetView};
    let (host, head, root) = fixture_host();
    let a = make_type_id("image-absent-a");
    let b = make_type_id("image-absent-b");
    let node = NodeKey {
        local_id: make_node_id("image-absent"),
        ..root
    };
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[a, b], &[], &[], 2));
    for ty in [b, a, a] {
        assert_eq!(frame.read_typed_node(node, ty), Ok(None));
    }
    let image = frame.into_read_set_image(4096).expect("absence image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("absence view");
    let mut types = [a.0, b.0];
    types.sort_unstable();
    assert_eq!(view.rows().len(), 2);
    for (row, ty) in view.rows().iter().zip(types) {
        assert_eq!(row.outcome, 1);
        assert_eq!(row.read_type, ty);
        assert_eq!(row.subject, [0; 32]);
    }
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(100, 1000, 0),
            effect_frame_limits(),
        )
        .expect("untyped frame");
    assert!(matches!(
        frame.into_read_set_image(4096),
        Err(EffectReadImageError::MissingTypedParent)
    ));
    let frame = typed_effect_frame(&host, head, effect_law_value(&[], &[], &[], 0));
    assert!(matches!(
        frame.into_read_set_image(15),
        Err(EffectReadImageError::ExportLimitExceeded)
    ));
}

#[test]
fn typed_read_image_does_not_turn_a_reserved_unresolved_atom_into_an_observation() {
    use warp_core::edict_effects::{
        EffectFootprintLaw, EffectFrameError, EffectRangeReadError, EffectReadSetView,
        TypedNodeRead,
    };
    let (host, head, node) = fixture_host();
    let ty = make_type_id("operation-fixture-node");
    let atom = make_type_id("operation-fixture-atom");
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let law = EffectFootprintLaw::from_canonical_bytes(
        &encode_canonical_cbor_v1(&effect_law_value(&[ty], &[atom], &[], 2)).expect("law bytes"),
    )
    .expect("law");
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 128, 0),
            effect_frame_limits(),
        )
        .expect("frame")
        .with_footprint_law(law)
        .expect("typed frame");
    let (package, pin) = recorded_read_package();
    assert_eq!(
        frame.evaluate_typed_read(
            &package,
            pin,
            &recorded_read_input(node, b"before"),
            &[TypedNodeRead {
                node,
                absent_node_type: ty
            }],
            recorded_read_limits()
        ),
        Err(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))
    );
    assert_eq!(
        frame.authorized_reads().len(),
        2,
        "authorization can precede the failed payload charge"
    );
    let image = frame
        .into_read_set_image(4096)
        .expect("failed frame evidence");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("completed prefix");
    assert_eq!(view.rows().len(), 1);
    assert_eq!(view.rows()[0].slot.class, 0);
}

#[test]
fn typed_read_image_witnesses_atom_and_portal_subjects() {
    use warp_core::edict_effects::{EffectReadSetView, TypedNodeRead};
    let (host, head, node) = fixture_host();
    let ty = make_type_id("operation-fixture-node");
    let atom = make_type_id("operation-fixture-atom");
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[ty], &[atom], &[], 2));
    let (package, pin) = recorded_read_package();
    frame
        .evaluate_typed_read(
            &package,
            pin,
            &recorded_read_input(node, b"before"),
            &[TypedNodeRead {
                node,
                absent_node_type: ty,
            }],
            recorded_read_limits(),
        )
        .expect("compiled value");
    let image = frame.into_read_set_image(4096).expect("atom image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("atom view");
    let row = &view.rows()[1];
    assert_eq!(row.slot.class, 1);
    assert_eq!(row.outcome, 0);
    assert_eq!(row.read_type, atom.0);
    let expected = blake3::hash(
        &[
            b"echo.bridge.attachment-value.v1\0".as_slice(),
            &[0],
            &atom.0,
            &6_u64.to_le_bytes(),
            b"before",
        ]
        .concat(),
    );
    assert_eq!(row.subject, *expected.as_bytes());
    let (host, head, target, owners) = typed_portal_fixture(false, 1);
    let child_ty = make_type_id("operation-child-node");
    let mut frame = typed_effect_frame(&host, head, effect_law_value(&[child_ty], &[], &[ty], 3));
    frame
        .read_typed_node(target, child_ty)
        .expect("descended node");
    let image = frame.into_read_set_image(4096).expect("portal image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("portal view");
    assert_eq!(view.rows().len(), 3);
    let row = &view.rows()[2];
    assert_eq!(row.slot.class, 1);
    assert_eq!(row.slot.local_id, owners[0].local_id.0);
    assert_eq!(row.outcome, 3);
    assert_eq!(row.read_type, ty.0);
    let expected = blake3::hash(
        &[
            b"echo.bridge.attachment-value.v1\0".as_slice(),
            &[1],
            &target.warp_id.0,
        ]
        .concat(),
    );
    assert_eq!(row.subject, *expected.as_bytes());
}

#[test]
fn typed_read_image_packs_actual_matching_edges_and_distinguishes_absent_sources() {
    use warp_core::edict_effects::EffectReadSetView;
    let (host, head, root) = fixture_host();
    let ty = make_type_id("operation-fixture-node");
    let edge_ty = make_type_id("image-edge");
    let mut state = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("worldline")
        .state()
        .warp_state()
        .clone();
    for (id, edge_type) in [
        (2, edge_ty),
        (1, edge_ty),
        (3, make_type_id("nonmatching-image-edge")),
    ] {
        state
            .store_mut(&root.warp_id)
            .expect("source store")
            .insert_edge(
                root.local_id,
                warp_core::EdgeRecord {
                    id: warp_core::EdgeId([id; 32]),
                    from: root.local_id,
                    to: root.local_id,
                    ty: edge_type,
                },
            );
    }
    let (host, head) = fixture_runtime_host(WorldlineState::new(state, root).expect("range state"));
    let range = warp_core::OutgoingEdgeRange {
        source: root,
        edge_type: edge_ty,
    };
    let mut frame = typed_range_frame(&host, head, ty, edge_ty, 3);
    frame.read_typed_range(range, ty).expect("real range");
    let image = frame.into_read_set_image(4096).expect("real range image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("range view");
    assert_eq!(view.rows().len(), 2);
    assert_eq!(view.rows()[1].outcome, 2);
    assert_eq!(view.rows()[1].read_type, [0; 32]);
    assert_eq!(view.rows()[1].pairs.start(), 0);
    assert_eq!(view.rows()[1].pairs.len(), 2);
    assert_eq!(
        view.pairs()
            .iter()
            .map(|pair| (pair.edge_local_id, pair.target_local_id))
            .collect::<Vec<_>>(),
        vec![([1; 32], root.local_id.0), ([2; 32], root.local_id.0)]
    );
    assert_eq!(image.as_bytes().len(), 16 + 2 * 200 + 2 * 64);
    assert_eq!(image.consumed(), EchoOperationBudgetV1::new(4, 256, 0));
    assert_eq!(image.allocated_bytes(), 1152);
    let absent = NodeKey {
        local_id: make_node_id("absent-image-source"),
        ..root
    };
    let mut frame = typed_range_frame(&host, head, ty, edge_ty, 3);
    assert_eq!(
        frame.read_typed_range(
            warp_core::OutgoingEdgeRange {
                source: absent,
                edge_type: edge_ty
            },
            ty
        ),
        Ok(None)
    );
    let absent_image = frame.into_read_set_image(4096).expect("absent range image");
    let view = EffectReadSetView::parse(absent_image.as_bytes()).expect("absent range view");
    assert_eq!(view.rows()[0].outcome, 1);
    assert_eq!(view.rows()[1].outcome, 2);
    assert!(view.pairs().is_empty());
    assert_ne!(absent_image.digest(), image.digest());
}

/// M2: on an application-profile worldline, Actions commit the tagged
/// application root, the stale-basis exception still corroborates origins
/// (including the genesis boundary), and recovery agrees.
#[cfg(feature = "application_root_profile")]
#[test]
fn application_profile_actions_commit_and_recover() {
    use warp_core::application_root::{profile_tagged_state_root, CommitmentProfile};

    const ACTIONS: usize = 70;
    let profiled = |nodes: usize| {
        fixture_host_with_independent_nodes_and_state(nodes, |state| {
            state.with_commitment_profile(CommitmentProfile::ApplicationRadixV0)
        })
    };
    let wal_dir = TempWalDir::new();
    let submissions;
    let committed_root;
    {
        let (mut host, head_key, nodes) = profiled(ACTIONS);
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the WAL opens");
        let installed = install_fixture_operation(&mut host);
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        // Every Action is built at the genesis boundary; those decided after
        // the first tick need the scoped exception to commit.
        let invocations = nodes
            .iter()
            .map(|node| action_invocation(&host, &installed, head_key, *node, b"before", b"after"))
            .collect::<Vec<_>>();
        submissions = invocations
            .into_iter()
            .map(|invocation| submit_action(&mut host, head_key, invocation))
            .collect::<Vec<_>>();
        for _ in 0..ACTIONS.div_ceil(64) {
            host.tick_once().expect("the scheduler decides a batch");
        }
        assert!(submissions.iter().all(|id| outcome_is_committed(&host, id)));
        let state = host
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("the fixture worldline exists")
            .state();
        committed_root = state.state_root();
        assert_eq!(
            committed_root,
            profile_tagged_state_root(&state.application_root_rebuilt())
        );
    }
    let (mut recovered, head_key, _) = profiled(ACTIONS);
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("recovery recomputes validity under the profile and agrees");
    assert!(submissions
        .iter()
        .all(|id| outcome_is_committed(&recovered, id)));
    assert_eq!(
        recovered
            .runtime()
            .worldlines()
            .get(&head_key.worldline_id)
            .expect("the fixture worldline exists")
            .state()
            .state_root(),
        committed_root
    );
}

// ---------------------------------------------------------------------------
// Comparison-contract regressions (M0)
// ---------------------------------------------------------------------------

/// Every application record on the fixture worldline's root warp, in id order.
///
/// This is a test-only reference tuple for the application-reading comparison.
/// It is not a production digest and is deliberately independent of the v1
/// state root.
#[derive(Debug, PartialEq, Eq)]
struct ApplicationRecords {
    nodes: Vec<(warp_core::NodeId, NodeRecord)>,
    edges: Vec<(warp_core::NodeId, Vec<warp_core::EdgeRecord>)>,
    node_attachments: Vec<(warp_core::NodeId, AttachmentValue)>,
    edge_attachments: Vec<(warp_core::EdgeId, AttachmentValue)>,
}

fn application_records(host: &TrustedRuntimeHost, head_key: WriterHeadKey) -> ApplicationRecords {
    let state = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the fixture worldline exists")
        .state();
    let store = state
        .store(&state.root().warp_id)
        .expect("the fixture root warp has a store");
    let mut records = ApplicationRecords {
        nodes: store
            .iter_nodes()
            .map(|(id, record)| (*id, record.clone()))
            .collect(),
        edges: store
            .iter_edges()
            .map(|(id, edges)| (*id, edges.clone()))
            .collect(),
        node_attachments: store
            .iter_node_attachments()
            .map(|(id, value)| (*id, value.clone()))
            .collect(),
        edge_attachments: store
            .iter_edge_attachments()
            .map(|(id, value)| (*id, value.clone()))
            .collect(),
    };
    records.nodes.sort_by_key(|(id, _)| *id);
    records.edges.sort_by_key(|(id, _)| *id);
    records.node_attachments.sort_by_key(|(id, _)| *id);
    records.edge_attachments.sort_by_key(|(id, _)| *id);
    records
}

fn state_root_and_tick(
    host: &TrustedRuntimeHost,
    head_key: WriterHeadKey,
) -> (warp_core::Hash, u64) {
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the fixture worldline exists");
    (
        frontier.state().state_root(),
        frontier.frontier_tick().as_u64(),
    )
}

/// A host with two independent nodes and a second, non-default writer head on
/// the same worldline. The second head holds an accepted Action, dormant, while
/// the first head commits other work.
fn fixture_host_with_holding_head() -> (
    TrustedRuntimeHost,
    WriterHeadKey,
    WriterHeadKey,
    Vec<NodeKey>,
) {
    let (host, writer, nodes) = fixture_host_with_independent_nodes(2);
    let holder = WriterHeadKey {
        worldline_id: writer.worldline_id,
        head_id: make_head_id("operation-fixture-holding-writer"),
    };
    let mut parts = host.into_parts();
    parts
        .runtime_mut()
        .register_writer_head(WriterHead::with_routing(
            holder,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            false,
        ))
        .expect("the holding head registers");
    (TrustedRuntimeHost::from_parts(parts), writer, holder, nodes)
}

fn with_head_eligibility(
    host: TrustedRuntimeHost,
    head_key: WriterHeadKey,
    eligibility: HeadEligibility,
) -> TrustedRuntimeHost {
    let mut parts = host.into_parts();
    parts
        .runtime_mut()
        .set_head_eligibility(head_key, eligibility)
        .expect("the fixture head changes eligibility");
    TrustedRuntimeHost::from_parts(parts)
}

fn accept_action(
    host: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    invocation: Vec<u8>,
) -> warp_core::Hash {
    host.app()
        .submit_intent(
            warp_core::echo_operation_action_envelope_v1(
                IngressTarget::ExactHead { key: head_key },
                invocation,
            )
            .expect("the invocation is one canonical Action"),
        )
        .expect("the Action is accepted")
        .submission_id
}

#[derive(Clone, Copy)]
enum HeldInterval {
    /// No other work.
    Idle,
    /// The held Action's target is written and restored.
    TargetRestored,
    /// An unrelated node is written and restored: same tick count, no
    /// dependency interference.
    UnrelatedRestored,
}

struct HeldActionDecision {
    invocation: Vec<u8>,
    root_before: warp_core::Hash,
    tick_before: u64,
    records_before: ApplicationRecords,
    committed: bool,
    basis_changed: bool,
    root_after: warp_core::Hash,
}

/// Accepts one Action built at tick 0, holds it undecided through `interval`,
/// then lets the scheduler decide it.
fn decide_a_held_action(interval: HeldInterval) -> HeldActionDecision {
    let (mut host, writer, holder, nodes) = fixture_host_with_holding_head();
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let invocation = action_invocation(&host, &installed, holder, nodes[0], b"before", b"held");
    let held = accept_action(&mut host, holder, invocation.clone());
    host = with_head_eligibility(host, holder, HeadEligibility::Dormant);

    let written = match interval {
        HeldInterval::Idle => None,
        HeldInterval::TargetRestored => Some(nodes[0]),
        HeldInterval::UnrelatedRestored => Some(nodes[1]),
    };
    if let Some(node) = written {
        for (current, replacement) in [(&b"before"[..], &b"between"[..]), (b"between", b"before")] {
            let write = action_invocation(&host, &installed, writer, node, current, replacement);
            let write = accept_action(&mut host, writer, write);
            host.tick_once().expect("the intervening write is decided");
            assert!(outcome_is_committed(&host, &write));
        }
    }
    assert_eq!(
        host.echo_operation_action_outcome_v1(&held),
        None,
        "the held Action stays undecided through the interval"
    );
    assert_eq!(host.runtime().pending_witnessed_submission_count(), 1);

    let (root_before, tick_before) = state_root_and_tick(&host, writer);
    let records_before = application_records(&host, writer);
    host = with_head_eligibility(host, holder, HeadEligibility::Admitted);
    host.tick_once().expect("the held Action is decided");
    let (root_after, _) = state_root_and_tick(&host, writer);
    HeldActionDecision {
        invocation,
        root_before,
        tick_before,
        records_before,
        committed: outcome_is_committed(&host, &held),
        basis_changed: outcome_is_basis_changed(&host, &held),
        root_after,
    }
}

#[test]
/// Equal application readings, and equal v1 roots, do not decide whether an
/// accepted Action may still commit. Eligibility also reads the history
/// between the Action's origin and the deciding parent (#837). The unrelated
/// control reaches the same tick, so the obstruction comes from interference
/// with the Action's target, not from tick advancement.
fn equal_application_records_do_not_decide_a_held_actions_eligibility() {
    let idle = decide_a_held_action(HeldInterval::Idle);
    let target = decide_a_held_action(HeldInterval::TargetRestored);
    let unrelated = decide_a_held_action(HeldInterval::UnrelatedRestored);

    assert_eq!(idle.invocation, target.invocation, "one request");
    assert_eq!(idle.invocation, unrelated.invocation, "one request");
    assert_eq!(idle.records_before, target.records_before);
    assert_eq!(idle.records_before, unrelated.records_before);
    assert_eq!(idle.root_before, target.root_before);
    assert_eq!(idle.root_before, unrelated.root_before);
    assert_eq!(
        (idle.tick_before, target.tick_before, unrelated.tick_before),
        (0, 2, 2)
    );

    assert!(idle.committed && !idle.basis_changed);
    assert!(unrelated.committed && !unrelated.basis_changed);
    assert!(target.basis_changed && !target.committed);

    assert_eq!(idle.root_after, unrelated.root_after);
    assert_ne!(target.root_after, idle.root_after);
    assert_eq!(
        target.root_after, target.root_before,
        "an obstruction writes nothing"
    );
}

#[test]
fn recovery_index_binds_retained_sections_and_action_attribution_under_one_recipe() {
    let wal_dir = TempWalDir::new();
    let (mut host, head_key, nodes) = fixture_host_with_independent_nodes(2);
    host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    for node in nodes {
        let invocation = action_invocation(&host, &installed, head_key, node, b"before", b"after");
        submit_action(&mut host, head_key, invocation);
    }
    host.tick_once().expect("both Actions commit");
    let recovery = host
        .runtime_wal()
        .expect("WAL")
        .recover_read_only()
        .expect("recovery");
    let root = recovery.certificate.recovered_indexes_root;
    assert_eq!(recovery.recomputed_indexes_root().expect("index"), root);
    assert_eq!(recovery.installed_echo_operations.len(), 1);
    assert_eq!(recovery.echo_operation_action_outcomes.len(), 2);

    let mut missing_installation = recovery.clone();
    missing_installation.installed_echo_operations.clear();
    assert_ne!(
        missing_installation
            .recomputed_indexes_root()
            .expect("index"),
        root
    );
    let mut missing_outcomes = recovery.clone();
    missing_outcomes.echo_operation_action_outcomes.clear();
    assert_ne!(
        missing_outcomes.recomputed_indexes_root().expect("index"),
        root
    );
    let mut changed_submission = recovery.clone();
    changed_submission.echo_operation_action_outcomes[0].0[0] ^= 1;
    assert_ne!(
        changed_submission.recomputed_indexes_root().expect("index"),
        root
    );
    let mut changed_ingress = recovery.clone();
    changed_ingress.echo_operation_action_outcomes[0].1[0] ^= 1;
    assert_ne!(
        changed_ingress.recomputed_indexes_root().expect("index"),
        root
    );
    let mut changed_order = recovery.clone();
    changed_order.echo_operation_action_outcomes.swap(0, 1);
    assert_ne!(
        changed_order.recomputed_indexes_root().expect("index"),
        root
    );
    let EchoOperationActionOutcomeV1::Committed(receipt) =
        &recovery.echo_operation_action_outcomes[0].2
    else {
        panic!("the first Action committed");
    };
    let mut changed_receipts = recovery.clone();
    changed_receipts
        .echo_operation_receipts
        .push((**receipt).clone());
    assert_ne!(
        changed_receipts.recomputed_indexes_root().expect("index"),
        root
    );

    drop(host);
    let (mut fresh, _, _) = fixture_host_with_independent_nodes(2);
    fresh
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("fresh host restores the original decisions");
    let reopened = fresh
        .runtime_wal()
        .expect("reopened WAL")
        .recover_read_only()
        .expect("recovery");
    assert_eq!(reopened.certificate.recovered_indexes_root, root);
    assert_eq!(
        reopened.echo_operation_action_outcomes,
        recovery.echo_operation_action_outcomes
    );
}

#[path = "common/edict_effect_publication.rs"]
mod current_effect_publication_fixture;

fn install_effect_catalog_fixture(host: &mut TrustedRuntimeHost) -> InstalledEchoOperation {
    use current_effect_publication_fixture as publication;
    let bytes = publication::encoded(&publication::package(&publication::program()));
    let policy = EchoOperationAdmissionPolicy::exact(
        warp_core::echo_operation_package_id_v1(&bytes).as_hash(),
        "app.update@1",
        [8; 32],
        EchoOperationBudgetV1::new(1, 0, 0),
    );
    let token = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("effect policy");
    host.install_admitted_echo_operation_package(token)
        .expect("effect installation")
}

#[test]
fn shared_catalog_preserves_action_execution_and_recovery_in_both_program_installation_orders() {
    for effect_first in [false, true] {
        let wal_dir = TempWalDir::new();
        let (mut host, head_key, node) = fixture_host();
        host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("WAL");
        let (fixed, effect) = if effect_first {
            let effect = install_effect_catalog_fixture(&mut host);
            (install_fixture_operation(&mut host), effect)
        } else {
            let fixed = install_fixture_operation(&mut host);
            (fixed, install_effect_catalog_fixture(&mut host))
        };
        host.install_echo_operation_action_admission_policy_v1(invocation_policy());
        let invocation = action_invocation(&host, &fixed, head_key, node, b"before", b"after");
        let submission = submit_action(&mut host, head_key, invocation);
        host.tick_once()
            .expect("fixed Action commits with both program kinds installed");
        assert!(outcome_is_committed(&host, &submission));
        let outcome = host
            .echo_operation_action_outcome_v1(&submission)
            .expect("outcome")
            .clone();
        let recovery = host
            .runtime_wal()
            .expect("WAL")
            .recover_read_only()
            .expect("recovery");
        assert_eq!(recovery.installed_echo_operations.len(), 2);
        assert!(recovery.installed_echo_operations.contains(&fixed));
        assert!(recovery.installed_echo_operations.contains(&effect));
        let root = recovery.certificate.recovered_indexes_root;
        drop(host);
        let (mut fresh, _, _) = fixture_host();
        fresh
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("fresh recovery");
        assert_eq!(
            fresh.echo_operation_action_outcome_v1(&submission),
            Some(&outcome)
        );
        assert_eq!(
            fresh
                .engine()
                .installed_echo_operation_package(effect.package_id()),
            Some(&effect)
        );
        let recovered = fresh
            .runtime_wal()
            .expect("WAL")
            .recover_read_only()
            .expect("recovery");
        assert_eq!(recovered.certificate.recovered_indexes_root, root);
    }
}

#[test]
fn current_invocation_admits_effect_grants_without_an_invented_anchor() {
    use current_effect_publication_fixture as publication;
    use warp_core::EchoOperationInvocationAdmissionErrorKind as Refusal;
    use warp_core::{EchoOperationInvocation, EchoOperationInvocationAdmissionPolicy};
    let (mut host, head, _) = fixture_host();
    let installed = install_effect_catalog_fixture(&mut host);
    let input = publication::encoded(&CanonicalValueV1::Integer(42));
    let app_basis = EchoOperationApplicationBasisV1::new(
        publication::hash(
            b"echo:operation-profile:v1\0",
            b"echo.operation.basis.edict-effect/v1",
        ),
        publication::hash(b"echo:operation-edict-effect-basis:v1\0", &input),
    );
    let basis = host
        .echo_operation_evaluation_basis_v1(head, app_basis)
        .expect("actual parent");
    let basis_value = publication::map([
        (
            "worldline_id",
            CanonicalValueV1::Bytes(head.worldline_id.as_bytes().to_vec()),
        ),
        (
            "head_id",
            CanonicalValueV1::Bytes(head.head_id.as_bytes().to_vec()),
        ),
        (
            "worldline_tick",
            CanonicalValueV1::Integer(i128::from(basis.worldline_tick().as_u64())),
        ),
        ("commit_global_tick", CanonicalValueV1::Null),
        (
            "state_root",
            CanonicalValueV1::Bytes(basis.state_root().to_vec()),
        ),
        (
            "commit_id",
            CanonicalValueV1::Bytes(basis.commit_id().to_vec()),
        ),
        (
            "application_basis_schema_identity",
            CanonicalValueV1::Bytes(app_basis.schema_identity().to_vec()),
        ),
        (
            "application_basis_value_identity",
            CanonicalValueV1::Bytes(app_basis.value_identity().to_vec()),
        ),
    ]);
    let bytes = publication::encoded(&publication::map([
        ("schema", publication::text("echo.operation-invocation/v1")),
        ("kind", publication::text("edict-effect-program/v1")),
        (
            "package_id",
            CanonicalValueV1::Bytes(installed.package_identity().to_vec()),
        ),
        (
            "operation_coordinate",
            publication::text(installed.operation_coordinate()),
        ),
        ("authority_grant_identity", publication::id(9)),
        (
            "delegated_budget",
            publication::map([
                ("steps", CanonicalValueV1::Integer(1)),
                ("read_bytes", CanonicalValueV1::Integer(0)),
                ("write_bytes", CanonicalValueV1::Integer(0)),
            ]),
        ),
        ("evaluation_basis", basis_value),
        ("application_input_bytes", CanonicalValueV1::Bytes(input)),
    ]));
    let policy = EchoOperationInvocationAdmissionPolicy::new(
        [8; 32],
        [9; 32],
        EchoOperationBudgetV1::new(1, 0, 0),
    );
    let admitted = host
        .admit_echo_operation_invocation(&policy, &bytes)
        .expect("independent grant and exact parent");
    assert_eq!(admitted.invocation().anchor_node(), None);
    let decoded = EchoOperationInvocation::from_canonical_bytes(&bytes).expect("current codec");
    assert_eq!(decoded.to_canonical_bytes().expect("canonical"), bytes);
    let refused = host
        .admit_echo_operation_invocation(
            &EchoOperationInvocationAdmissionPolicy::new(
                [8; 32],
                [10; 32],
                EchoOperationBudgetV1::new(1, 0, 0),
            ),
            &bytes,
        )
        .expect_err("a claimed grant is not an owner admission");
    assert_eq!(
        refused.kind(),
        warp_core::EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch
    );
    for (profile, grant, budget, expected) in [
        (
            [7; 32],
            [9; 32],
            EchoOperationBudgetV1::new(1, 0, 0),
            Refusal::AuthorityProfileMismatch,
        ),
        (
            [8; 32],
            [9; 32],
            EchoOperationBudgetV1::new(0, 0, 0),
            Refusal::BudgetExceeded,
        ),
    ] {
        let rejected = host
            .admit_echo_operation_invocation(
                &EchoOperationInvocationAdmissionPolicy::new(profile, grant, budget),
                &bytes,
            )
            .expect_err("independent owner restriction");
        assert_eq!(rejected.kind(), expected);
    }
    for (key, value, expected) in [
        (
            "package_id",
            publication::id(77),
            Refusal::OperationUnavailable,
        ),
        (
            "operation_coordinate",
            publication::text("app.other@1"),
            Refusal::OperationCoordinateMismatch,
        ),
        (
            "application_input_bytes",
            CanonicalValueV1::Bytes(publication::encoded(&CanonicalValueV1::Integer(43))),
            Refusal::ApplicationInputMismatch,
        ),
        (
            "delegated_budget",
            publication::map([
                ("steps", CanonicalValueV1::Integer(2)),
                ("read_bytes", CanonicalValueV1::Integer(0)),
                ("write_bytes", CanonicalValueV1::Integer(0)),
            ]),
            Refusal::BudgetExceeded,
        ),
        (
            "delegated_budget",
            publication::map([
                ("steps", CanonicalValueV1::Integer(1)),
                ("read_bytes", CanonicalValueV1::Integer(1)),
                ("write_bytes", CanonicalValueV1::Integer(0)),
            ]),
            Refusal::BudgetExceeded,
        ),
        (
            "delegated_budget",
            publication::map([
                ("steps", CanonicalValueV1::Integer(1)),
                ("read_bytes", CanonicalValueV1::Integer(0)),
                ("write_bytes", CanonicalValueV1::Integer(1)),
            ]),
            Refusal::BudgetExceeded,
        ),
    ] {
        let mut altered = decode_canonical_cbor_v1(&bytes).expect("fixture map");
        publication::set(&mut altered, key, value);
        let rejected = host
            .admit_echo_operation_invocation(&policy, &publication::encoded(&altered))
            .expect_err("substitution refused");
        assert_eq!(rejected.kind(), expected, "{key}");
    }
    for key in [
        "state_root",
        "commit_id",
        "head_id",
        "application_basis_schema_identity",
    ] {
        let mut altered = decode_canonical_cbor_v1(&bytes).expect("fixture map");
        let CanonicalValueV1::Map(ref mut entries) = altered else {
            panic!("map")
        };
        let parent = &mut entries
            .iter_mut()
            .find(|(key, _)| key == &publication::text("evaluation_basis"))
            .expect("parent")
            .1;
        publication::set(parent, key, publication::id(99));
        assert!(
            host.admit_echo_operation_invocation(&policy, &publication::encoded(&altered))
                .is_err(),
            "forged {key}"
        );
    }
    match host.prepare_echo_operation_v1(admitted) {
        EchoOperationPreparationV1::Obstructed(obstruction) => assert_eq!(
            obstruction.kind(),
            EchoOperationObstructionKindV1::OperationUnavailable
        ),
        other @ (EchoOperationPreparationV1::Prepared(_)
        | EchoOperationPreparationV1::Void(_)
        | EchoOperationPreparationV1::Violated(_)
        | EchoOperationPreparationV1::BoundedRead(_)
        | EchoOperationPreparationV1::Effect(_)) => {
            panic!("grant admission must not manufacture an effect execution: {other:?}")
        }
    }
    assert_eq!(
        host.echo_operation_evaluation_basis_v1(head, app_basis)
            .expect("unchanged runtime parent"),
        basis
    );
}

#[allow(dead_code, clippy::unwrap_used)]
#[path = "support/edict_graph_read.rs"]
mod graph_read;

/// An untyped recording frame has no footprint law to act as a graph
/// aperture or to witness graph reads, so it refuses one before observing
/// any graph material. The package is
/// the synthetic edge-read fixture; the refusal is the frame's, not the
/// package decoder's, because the same package evaluates over a plain view.
#[test]
fn recorded_effect_frame_refuses_an_unwitnessed_graph_read_without_observing_it() {
    let (host, head, node) = fixture_host();
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    let (package, pin) = graph_read::package(&graph_read::edge_build(2));
    let input = encode_canonical_cbor_v1(&graph_read::record([(
        "read",
        graph_read::edge_request(node, "left"),
    )]))
    .expect("canonical input");
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    let aperture = [node];
    let edge_types = [make_type_id("left")];
    let plain = warp_core::edict_read::ReadView::at(frontier, &aperture)
        .expect("plain control")
        .with_graph_aperture(warp_core::edict_read::GraphReadAperture {
            edge_types: &edge_types,
            node_types: &[],
            max_edge_scans: 64,
        })
        .expect("graph aperture");
    let control =
        warp_core::edict_read::evaluate(&package, pin, &input, &plain, recorded_read_limits())
            .expect("the same package evaluates over a plain view");
    assert_eq!(control.reads, 1);
    let mut frame = host
        .effect_evaluation_frame_v1(
            basis,
            &[],
            0,
            EchoOperationBudgetV1::new(10000, 4096, 0),
            effect_frame_limits(),
        )
        .expect("bound frame");
    assert_eq!(
        frame.evaluate_read(&package, pin, &input, &aperture, recorded_read_limits()),
        Err(warp_core::edict_effects::EffectFrameError::Read(
            warp_core::edict_effects::EffectRangeReadError::FootprintLawViolation
        ))
    );
    assert!(frame.readings().is_empty());
    assert_eq!(frame.consumed().read_bytes(), 0);
}

/// Evaluation ceilings large enough for the closure result; the plain control
/// and the recording frame use the same ones.
fn graph_read_limits() -> warp_core::edict_read::ReadLimits {
    warp_core::edict_read::ReadLimits {
        evaluation: warp_core::edict_pure::EvaluationLimits {
            max_package_bytes: 65536,
            max_input_bytes: 4096,
            max_output_bytes: 65536,
            max_steps: 1_000_000,
            max_allocated_bytes: 16_777_216,
        },
        max_reads: 64,
        max_read_bytes: 1_048_576,
    }
}

/// A typed footprint law granting the graph-read fixture's node, atom and edge types.
fn graph_read_law(max_reads: u64) -> warp_core::edict_effects::EffectFootprintLaw {
    use CanonicalValueV1 as V;
    let ids = |names: &[&str]| {
        V::Array(
            graph_read::sorted(names)
                .iter()
                .map(|id| V::Bytes(id.0.to_vec()))
                .collect(),
        )
    };
    let law = V::Map(vec![
        (V::Text("read_node_types".into()), ids(&["branch", "leaf"])),
        (V::Text("write_node_types".into()), V::Array(vec![])),
        (V::Text("atom_types".into()), ids(&["text"])),
        (V::Text("range_edge_types".into()), ids(&["left", "right"])),
        (V::Text("write_edge_types".into()), V::Array(vec![])),
        (V::Text("portal_owner_types".into()), V::Array(vec![])),
        (
            V::Text("max_reads".into()),
            V::Integer(i128::from(max_reads)),
        ),
        (V::Text("max_writes".into()), V::Integer(0)),
        (V::Text("max_range_edges".into()), V::Integer(64)),
    ]);
    warp_core::edict_effects::EffectFootprintLaw::from_canonical_bytes(
        &encode_canonical_cbor_v1(&law).expect("law bytes"),
    )
    .expect("valid graph law")
}

fn typed_graph_frame(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
) -> warp_core::edict_effects::EffectEvaluationFrame<'_> {
    let basis = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("parent");
    host.effect_evaluation_frame_v1(
        basis,
        &graph_read::sorted(&["left", "right"]),
        64,
        EchoOperationBudgetV1::new(1_000_000, 16_777_216, 0),
        graph_read_limits().evaluation,
    )
    .expect("bound frame")
    .with_footprint_law(graph_read_law(64))
    .expect("unused law-bound frame")
}

/// A recording frame with its plain-view control output and its recorded output.
type RecordedClosure<'h> = (
    warp_core::edict_effects::EffectEvaluationFrame<'h>,
    Result<Vec<u8>, warp_core::edict_read::ReadError>,
    Result<Vec<u8>, warp_core::edict_effects::EffectFrameError>,
);

/// Evaluates the boundary-path closure through a typed recording frame and
/// returns the frame, the plain-view control output and the recorded output.
fn recorded_boundary_closure(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    root: NodeKey,
) -> RecordedClosure<'_> {
    let (package, pin) = graph_read::package(&graph_read::closure_build(7, 6, 5));
    let input = encode_canonical_cbor_v1(&graph_read::record([(
        "read",
        graph_read::closure_request(root, graph_read::boundary_guide(), 7, 2),
    )]))
    .expect("canonical input");
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    let aperture = [root];
    let (edge_types, node_types) = (
        graph_read::sorted(&["left", "right"]),
        graph_read::sorted(&["branch", "leaf"]),
    );
    let plain = warp_core::edict_read::ReadView::at(frontier, &aperture)
        .expect("plain control")
        .with_graph_aperture(warp_core::edict_read::GraphReadAperture {
            edge_types: &edge_types,
            node_types: &node_types,
            max_edge_scans: 64,
        })
        .expect("graph aperture");
    let control =
        warp_core::edict_read::evaluate(&package, pin, &input, &plain, graph_read_limits())
            .map(|result| result.output);
    let mut frame = typed_graph_frame(host, head);
    let recorded = frame.evaluate_typed_read(
        &package,
        pin,
        &input,
        &[warp_core::edict_effects::TypedNodeRead {
            node: root,
            absent_node_type: graph_read::kind("branch"),
        }],
        graph_read_limits(),
    );
    (frame, control, recorded)
}

/// Oracle, by hand from the fixture tree: the boundary guide materializes all
/// seven nodes, expands the occurrences of root, lower, upper, l1 and l4, and
/// reads each of those through both declared edge types. The decoy edge is
/// inspected but never retained as a pair.
#[test]
fn a_typed_recording_frame_witnesses_every_graph_observation_in_its_read_image() {
    use warp_core::edict_effects::EffectReadSetView;
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (frame, control, recorded) = recorded_boundary_closure(&host, head, root);
    let recorded = recorded.expect("recorded closure read");
    assert_eq!(
        Ok(recorded),
        control,
        "recording does not change the reading"
    );
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("graph read image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical image");
    let rows = view.rows();
    let count = |class: u8, outcome: u8| {
        rows.iter()
            .filter(|row| row.slot.class == class && row.outcome == outcome)
            .count()
    };
    assert_eq!(rows.len(), 24);
    assert_eq!(count(0, 0), 7, "seven present nodes");
    assert_eq!(count(1, 0), 7, "seven alpha atoms");
    assert_eq!(
        count(3, 2),
        10,
        "five expanded occurrences by two edge types"
    );
    let expanded = ["root", "lower", "upper", "l1", "l4"].map(graph_read::node);
    for row in rows.iter().filter(|row| row.slot.class == 3) {
        assert!(expanded.iter().any(|node| node.0 == row.slot.local_id));
        assert!(graph_read::sorted(&["left", "right"])
            .iter()
            .any(|ty| ty.0 == row.slot.edge_type));
    }
    let mut targets: Vec<_> = view
        .pairs()
        .iter()
        .map(|pair| pair.target_local_id)
        .collect();
    targets.sort_unstable();
    let mut want: Vec<_> = ["lower", "upper", "l1", "l2", "l3", "l4"]
        .iter()
        .map(|name| graph_read::node(name).0)
        .collect();
    want.sort_unstable();
    assert_eq!(targets, want, "matching edges only; the decoy is excluded");
    for row in rows.iter().filter(|row| row.slot.class == 1) {
        assert_eq!(row.read_type, graph_read::kind("text").0);
    }
}

/// Two observations of one present slot cannot both stand in a read image:
/// a substituted image carrying a second, different observation of a node
/// the graph read retained is refused as conflicting evidence.
#[test]
fn a_read_image_with_a_conflicting_second_observation_of_a_graph_node_is_refused() {
    use warp_core::edict_effects::{EffectReadImageError, EffectReadSetView};
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (frame, _, recorded) = recorded_boundary_closure(&host, head, root);
    recorded.expect("recorded closure read");
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("graph read image");
    let bytes = image.as_bytes();
    let rows = u64::from_le_bytes(bytes[..8].try_into().expect("row count"));
    let rows = usize::try_from(rows).expect("row count fits");
    let first = 8;
    let mut conflicting = bytes[first..first + 192].to_vec();
    // Same slot and type, different observed value.
    conflicting[152] ^= 0xff;
    let mut forged = Vec::with_capacity(bytes.len() + 192);
    forged.extend_from_slice(&u64::try_from(rows + 1).expect("count").to_le_bytes());
    forged.extend_from_slice(&bytes[first..first + 192]);
    forged.extend_from_slice(&conflicting);
    forged.extend_from_slice(&bytes[first + 192..]);
    let words: Vec<u64> = forged
        .chunks_exact(8)
        .map(|word| u64::from_ne_bytes(word.try_into().expect("eight bytes")))
        .collect();
    assert_eq!(
        EffectReadSetView::parse(bytemuck::cast_slice(&words)).map(|view| view.rows().len()),
        Err(EffectReadImageError::InvalidImage)
    );
    assert!(
        EffectReadSetView::parse(bytes).is_ok(),
        "the genuine image stands"
    );
}

/// A store that breaks the declared invariant keeps its own authored outcome
/// under a recording frame, and the frame witnesses the absence that decided
/// it, authorized under the type of the node whose edge named it.
#[test]
fn a_dangling_closure_edge_is_malformed_storage_and_its_absence_is_witnessed() {
    use warp_core::edict_effects::{EffectFrameError, EffectReadSetView};
    use warp_core::edict_read::{GraphReadObstruction, ReadError};
    let (state, root) =
        graph_read::tree_state(|store| graph_read::link(store, "lower", "left", "never-stored"));
    let (host, head) = fixture_runtime_host(state);
    let (frame, control, recorded) = recorded_boundary_closure(&host, head, root);
    let malformed = |error: &ReadError| {
        matches!(
            error,
            ReadError::GraphObstructed {
                cause: GraphReadObstruction::ClosureStorageMalformed,
                ..
            }
        )
    };
    assert!(
        matches!(&control, Err(error) if malformed(error)),
        "plain control: {control:?}"
    );
    assert!(
        matches!(&recorded, Err(EffectFrameError::BoundedRead(error)) if malformed(error)),
        "recorded: {recorded:?}"
    );
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("failed-frame prefix");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical prefix");
    let absent = view
        .rows()
        .iter()
        .find(|row| row.slot.class == 0 && row.slot.local_id == graph_read::node("never-stored").0)
        .expect("the dangling target's absence is witnessed");
    assert_eq!(absent.outcome, 1);
    assert_eq!(absent.read_type, graph_read::kind("branch").0);
}

/// An atom over the declared node-row bound is malformed storage under a
/// recording frame exactly as over a plain view, even when the atom is larger
/// than the frame's whole read budget: its payload is observed, not charged.
/// Exporting the image would hash that payload, so an export whose retained
/// atoms exceed the storage ceiling is refused instead of doing unbounded work.
#[test]
fn an_oversized_recorded_atom_is_malformed_storage_as_over_a_plain_view() {
    use warp_core::edict_effects::{EffectFrameError, EffectReadImageError};
    use warp_core::edict_read::{GraphReadObstruction, ReadError};
    let huge = vec![b'x'; 17 << 20];
    let (state, root) = graph_read::tree_state(|store| graph_read::put(store, "l2", "leaf", &huge));
    let (host, head) = fixture_runtime_host(state);
    let (frame, control, recorded) = recorded_boundary_closure(&host, head, root);
    let malformed = |error: &ReadError| {
        matches!(
            error,
            ReadError::GraphObstructed {
                cause: GraphReadObstruction::ClosureStorageMalformed,
                ..
            }
        )
    };
    assert!(
        matches!(&control, Err(error) if malformed(error)),
        "plain: {control:?}"
    );
    assert!(
        matches!(&recorded, Err(EffectFrameError::BoundedRead(error)) if malformed(error)),
        "recorded: {recorded:?}"
    );
    assert!(matches!(
        frame.into_read_set_image(1 << 20),
        Err(EffectReadImageError::ExportLimitExceeded)
    ));
}

/// An atom just over the node-row bound is still witnessed in the image.
#[test]
fn a_slightly_oversized_recorded_atom_is_witnessed_in_the_image() {
    use warp_core::edict_effects::EffectReadSetView;
    let (state, root) =
        graph_read::tree_state(|store| graph_read::put(store, "l2", "leaf", &[b'x'; 65]));
    let (host, head) = fixture_runtime_host(state);
    let (frame, _, recorded) = recorded_boundary_closure(&host, head, root);
    assert!(recorded.is_err(), "malformed storage: {recorded:?}");
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("failed-frame prefix");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical prefix");
    assert!(
        view.rows().iter().any(|row| row.slot.class == 1
            && row.slot.local_id == graph_read::node("l2").0
            && row.outcome == 0),
        "the oversized atom that decided the outcome is witnessed"
    );
}

/// A bucket over the remaining scan allowance is the authored scan bound
/// under a recording frame as over a plain view, and the source observation
/// that decided it is retained.
#[test]
fn a_recorded_scan_bound_matches_the_plain_view_and_retains_its_source() {
    use warp_core::edict_effects::{EffectFrameError, EffectReadSetView};
    use warp_core::edict_read::{GraphReadObstruction, ReadError};
    // Root's bucket grows to 65 edges, over both 64-edge allowances.
    let (state, root) = graph_read::tree_state(|store| {
        for index in 0..62 {
            graph_read::link(store, "root", "decoy", &format!("extra-{index}"));
        }
    });
    let (host, head) = fixture_runtime_host(state);
    let (frame, control, recorded) = recorded_boundary_closure(&host, head, root);
    let scan_bound = |error: &ReadError| {
        matches!(
            error,
            ReadError::GraphObstructed {
                cause: GraphReadObstruction::ClosureScanBoundExceeded,
                ..
            }
        )
    };
    assert!(
        matches!(&control, Err(error) if scan_bound(error)),
        "plain: {control:?}"
    );
    assert!(
        matches!(&recorded, Err(EffectFrameError::BoundedRead(error)) if scan_bound(error)),
        "recorded: {recorded:?}"
    );
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("failed-frame prefix");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical prefix");
    assert!(view.rows().iter().any(|row| row.slot.class == 0
        && row.slot.local_id == root.local_id.0
        && row.outcome == 0));
    assert!(
        view.pairs().is_empty(),
        "no edge of the over-allowance bucket is retained"
    );
}

/// The row of node `name` in a graph-read image.
fn node_row<'v>(
    view: &warp_core::edict_effects::EffectReadSetView<'v>,
    local_id: warp_core::NodeId,
) -> &'v warp_core::edict_effects::EffectReadRow {
    view.rows()
        .iter()
        .find(|row| row.slot.class == 0 && row.slot.local_id == local_id.0)
        .expect("the node's row")
}

/// Image bytes copied into an eight-byte-aligned buffer, for forged variants.
fn aligned_words(bytes: &[u8]) -> Vec<u64> {
    bytes
        .chunks_exact(8)
        .map(|word| u64::from_ne_bytes(word.try_into().expect("eight bytes")))
        .collect()
}

/// Byte offset of the bucket-length field in row `index` of a read image.
const fn bucket_len_offset(index: usize) -> usize {
    8 + index * 200 + 192
}

/// Oracle, by hand from the fixture tree: a bucket holds every edge leaving
/// its source, of any type. Root holds left, right and the decoy (3); lower
/// and upper hold two each; l1 and l4 hold none but were expanded, so their
/// empty buckets were observed; l2 and l3 were materialized, never expanded.
#[test]
fn a_graph_read_image_records_the_size_of_every_bucket_it_scanned() {
    use warp_core::edict_effects::EffectReadSetView;
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (frame, control, recorded) = recorded_boundary_closure(&host, head, root);
    let recorded = recorded.expect("recorded closure read");
    assert_eq!(
        Ok(recorded),
        control,
        "recording does not change the reading"
    );
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("graph read image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical image");
    let observed: Vec<_> = ["root", "lower", "upper", "l1", "l2", "l3", "l4"]
        .iter()
        .map(|name| {
            let row = node_row(&view, graph_read::node(name));
            (*name, row.bucket, row.bucket_len())
        })
        .collect();
    assert_eq!(
        observed,
        vec![
            ("root", 1, 3),
            ("lower", 1, 2),
            ("upper", 1, 2),
            ("l1", 1, 0),
            ("l2", 0, 0),
            ("l3", 0, 0),
            ("l4", 1, 0),
        ]
    );
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    assert_eq!(view.confirm_bucket_sizes(frontier.state()), Ok(()));
}

/// A typed outgoing-edge read records the whole bucket it scanned, not the
/// matching edges it returned: root's bucket is left, right and the decoy.
#[test]
fn a_typed_edge_read_image_records_its_whole_source_bucket() {
    use warp_core::edict_effects::{EffectReadSetView, TypedNodeRead};
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (package, pin) = graph_read::package(&graph_read::edge_build(2));
    let input = encode_canonical_cbor_v1(&graph_read::record([(
        "read",
        graph_read::edge_request(root, "left"),
    )]))
    .expect("canonical input");
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    let aperture = [root];
    let (edge_types, node_types) = (
        graph_read::sorted(&["left", "right"]),
        graph_read::sorted(&["branch", "leaf"]),
    );
    let plain = warp_core::edict_read::ReadView::at(frontier, &aperture)
        .expect("plain control")
        .with_graph_aperture(warp_core::edict_read::GraphReadAperture {
            edge_types: &edge_types,
            node_types: &node_types,
            max_edge_scans: 64,
        })
        .expect("graph aperture");
    let control =
        warp_core::edict_read::evaluate(&package, pin, &input, &plain, graph_read_limits())
            .expect("plain edge read");
    assert_eq!(
        control.edge_scans, 3,
        "the plain view scans the same bucket"
    );
    let mut frame = typed_graph_frame(&host, head);
    let recorded = frame
        .evaluate_typed_read(
            &package,
            pin,
            &input,
            &[TypedNodeRead {
                node: root,
                absent_node_type: graph_read::kind("branch"),
            }],
            graph_read_limits(),
        )
        .expect("recorded edge read");
    assert_eq!(recorded, control.output);
    let image = frame.into_read_set_image(1 << 20).expect("edge read image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical image");
    let row = node_row(&view, root.local_id);
    assert_eq!((row.bucket, row.bucket_len()), (1, 3));
    assert_eq!(view.pairs().len(), 1, "one matching edge is retained");
    assert_eq!(view.confirm_bucket_sizes(frontier.state()), Ok(()));
}

/// The bucket that decided an authored scan bound is witnessed with its
/// size, though none of its edges is inspected: root's 3 edges plus 62 extras.
#[test]
fn a_recorded_scan_bound_witnesses_the_bucket_size_that_decided_it() {
    use warp_core::edict_effects::{EffectFrameError, EffectReadSetView};
    use warp_core::edict_read::{GraphReadObstruction, ReadError};
    let (state, root) = graph_read::tree_state(|store| {
        for index in 0..62 {
            graph_read::link(store, "root", "decoy", &format!("extra-{index}"));
        }
    });
    let (host, head) = fixture_runtime_host(state);
    let (frame, control, recorded) = recorded_boundary_closure(&host, head, root);
    let scan_bound = |error: &ReadError| {
        matches!(
            error,
            ReadError::GraphObstructed {
                cause: GraphReadObstruction::ClosureScanBoundExceeded,
                ..
            }
        )
    };
    assert!(
        matches!(&control, Err(error) if scan_bound(error)),
        "plain: {control:?}"
    );
    assert!(
        matches!(&recorded, Err(EffectFrameError::BoundedRead(error)) if scan_bound(error)),
        "recorded: {recorded:?}"
    );
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("failed-frame prefix");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical prefix");
    let row = node_row(&view, root.local_id);
    assert_eq!((row.bucket, row.bucket_len()), (1, 65));
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    assert_eq!(view.confirm_bucket_sizes(frontier.state()), Ok(()));
}

/// Existing typed range reads record their source bucket too, both when the
/// scan completes (two matching edges and one nonmatching) and when the
/// bucket exceeds the law's range bound and the read is refused unscanned.
/// An absent source has no bucket to record.
#[test]
fn a_typed_range_read_image_records_its_whole_source_bucket() {
    use warp_core::edict_effects::{EffectFrameError, EffectRangeReadError, EffectReadSetView};
    let (host, head, root) = fixture_host();
    let ty = make_type_id("operation-fixture-node");
    let edge_ty = make_type_id("image-edge");
    let mut state = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("worldline")
        .state()
        .warp_state()
        .clone();
    for (id, edge_type) in [
        (2, edge_ty),
        (1, edge_ty),
        (3, make_type_id("nonmatching-image-edge")),
    ] {
        state
            .store_mut(&root.warp_id)
            .expect("source store")
            .insert_edge(
                root.local_id,
                warp_core::EdgeRecord {
                    id: warp_core::EdgeId([id; 32]),
                    from: root.local_id,
                    to: root.local_id,
                    ty: edge_type,
                },
            );
    }
    let (host, head) = fixture_runtime_host(WorldlineState::new(state, root).expect("range state"));
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    let range = warp_core::OutgoingEdgeRange {
        source: root,
        edge_type: edge_ty,
    };
    let mut frame = typed_range_frame(&host, head, ty, edge_ty, 3);
    frame.read_typed_range(range, ty).expect("real range");
    let image = frame.into_read_set_image(4096).expect("real range image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("range view");
    // Wire oracle: the source row's bucket tag at byte 105 and its
    // little-endian length at bytes 192..200 of the row.
    let row = &image.as_bytes()[8..208];
    assert_eq!(row[105], 1);
    assert_eq!(row[192..200], 3_u64.to_le_bytes());
    assert_eq!((view.rows()[0].bucket, view.rows()[0].bucket_len()), (1, 3));
    assert_eq!(view.confirm_bucket_sizes(frontier.state()), Ok(()));

    let mut frame = typed_range_frame(&host, head, ty, edge_ty, 2);
    assert_eq!(
        frame.read_typed_range(range, ty),
        Err(EffectFrameError::Read(EffectRangeReadError::BudgetExceeded))
    );
    let image = frame
        .into_read_set_image(4096)
        .expect("refused-range prefix");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("prefix view");
    assert_eq!(
        view.rows().len(),
        1,
        "the refused range itself is not retained"
    );
    assert_eq!((view.rows()[0].bucket, view.rows()[0].bucket_len()), (1, 3));
    assert_eq!(view.confirm_bucket_sizes(frontier.state()), Ok(()));

    let absent = NodeKey {
        local_id: make_node_id("absent-image-source"),
        ..root
    };
    let mut frame = typed_range_frame(&host, head, ty, edge_ty, 3);
    let absent_range = warp_core::OutgoingEdgeRange {
        source: absent,
        edge_type: edge_ty,
    };
    assert_eq!(frame.read_typed_range(absent_range, ty), Ok(None));
    let image = frame.into_read_set_image(4096).expect("absent range image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("absent range view");
    assert_eq!((view.rows()[0].bucket, view.rows()[0].bucket_len()), (0, 0));
    assert_eq!(view.confirm_bucket_sizes(frontier.state()), Ok(()));
}

/// A read image is evidence about one basis. A recorded bucket size one short
/// of, or one over, the bucket at that basis is refused as a bucket-size
/// mismatch, distinct from a malformed image; the exact size stands. The
/// genuine image is likewise refused at a basis whose bucket gained an edge.
#[test]
fn a_read_image_whose_recorded_bucket_size_differs_from_its_basis_is_refused() {
    use warp_core::edict_effects::{EffectReadImageError, EffectReadSetView};
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (frame, _, recorded) = recorded_boundary_closure(&host, head, root);
    recorded.expect("recorded closure read");
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("graph read image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical image");
    let index = view
        .rows()
        .iter()
        .position(|row| row.slot.class == 0 && row.slot.local_id == root.local_id.0)
        .expect("root row");
    let frontier = host
        .runtime()
        .worldlines()
        .get(&head.worldline_id)
        .expect("frontier");
    for (size, want) in [
        (3_u64, Ok(())),
        (2, Err(EffectReadImageError::BucketSizeMismatch)),
        (4, Err(EffectReadImageError::BucketSizeMismatch)),
    ] {
        let mut forged = image.as_bytes().to_vec();
        let at = bucket_len_offset(index);
        forged[at..at + 8].copy_from_slice(&size.to_le_bytes());
        let words = aligned_words(&forged);
        let forged = EffectReadSetView::parse(bytemuck::cast_slice(&words))
            .expect("a size at or above the retained pairs is structurally canonical");
        assert_eq!(
            forged.confirm_bucket_sizes(frontier.state()),
            want,
            "recorded root bucket of {size}"
        );
    }
    let (grown, _) = graph_read::tree_state(|store| graph_read::link(store, "root", "decoy", "l2"));
    assert_eq!(
        view.confirm_bucket_sizes(&grown),
        Err(EffectReadImageError::BucketSizeMismatch)
    );
    let (elsewhere, other, _) = fixture_host();
    let elsewhere = elsewhere
        .runtime()
        .worldlines()
        .get(&other.worldline_id)
        .expect("unrelated frontier");
    assert_eq!(
        view.confirm_bucket_sizes(elsewhere.state()),
        Err(EffectReadImageError::BucketSizeMismatch),
        "a basis without the source node has no bucket of that size"
    );
}

/// An image that contradicts itself is malformed before any basis is
/// consulted: a range cannot retain more pairs than its source bucket holds,
/// a present source a range was read from must carry its bucket size, and a
/// node whose bucket was not observed carries no size.
#[test]
fn a_read_image_whose_bucket_sizes_conflict_with_its_own_rows_is_malformed() {
    use warp_core::edict_effects::{EffectReadImageError, EffectReadSetView};
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (frame, _, recorded) = recorded_boundary_closure(&host, head, root);
    recorded.expect("recorded closure read");
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("graph read image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical image");
    let position = |name: &str| {
        view.rows()
            .iter()
            .position(|row| row.slot.class == 0 && row.slot.local_id == graph_read::node(name).0)
            .expect("node row")
    };
    let malformed = |edit: &dyn Fn(&mut [u8])| {
        let mut forged = image.as_bytes().to_vec();
        edit(&mut forged);
        let words = aligned_words(&forged);
        EffectReadSetView::parse(bytemuck::cast_slice(&words)).map(|view| view.rows().len())
    };
    let lower = position("lower");
    let l2 = position("l2");
    assert_eq!(
        malformed(&|bytes| {
            let at = bucket_len_offset(lower);
            bytes[at..at + 8].copy_from_slice(&0_u64.to_le_bytes());
        }),
        Err(EffectReadImageError::InvalidImage),
        "lower's left range retains one pair, more than an empty bucket holds"
    );
    assert_eq!(
        malformed(&|bytes| {
            let row = 8 + lower * 200;
            bytes[row + 105] = 0;
            bytes[row + 192..row + 200].fill(0);
        }),
        Err(EffectReadImageError::InvalidImage),
        "lower's ranges were read, so its bucket must be witnessed"
    );
    let root = position("root");
    assert_eq!(
        malformed(&|bytes| {
            let at = bucket_len_offset(root);
            bytes[at..at + 8].copy_from_slice(&1_u64.to_le_bytes());
        }),
        Err(EffectReadImageError::InvalidImage),
        "root's left and right ranges retain one pair each, two in one bucket"
    );
    assert_eq!(
        malformed(&|bytes| {
            let at = bucket_len_offset(l2);
            bytes[at..at + 8].copy_from_slice(&1_u64.to_le_bytes());
        }),
        Err(EffectReadImageError::InvalidImage),
        "l2's bucket was not observed, so it carries no size"
    );
    assert_eq!(
        malformed(&|bytes| bytes[8 + l2 * 200 + 105] = 2),
        Err(EffectReadImageError::InvalidImage),
        "the bucket tag is 0 or 1"
    );
}

/// An absent source is not an empty bucket. At a basis where l1 is gone but
/// every bucket keeps its size (its two inbound edges now dangle), the
/// witnessed empty bucket of l1 has no source to stand on and is refused.
#[test]
fn a_witnessed_empty_bucket_is_refused_at_a_basis_without_its_source() {
    use warp_core::edict_effects::{EffectReadImageError, EffectReadSetView};
    let (state, root) = graph_read::tree_state(|_| {});
    let (host, head) = fixture_runtime_host(state);
    let (frame, _, recorded) = recorded_boundary_closure(&host, head, root);
    recorded.expect("recorded closure read");
    let image = frame
        .into_read_set_image(1 << 20)
        .expect("graph read image");
    let view = EffectReadSetView::parse(image.as_bytes()).expect("canonical image");
    let l1 = node_row(&view, graph_read::node("l1"));
    assert_eq!((l1.bucket, l1.bucket_len()), (1, 0));
    let (without_l1, _) = graph_read::tree_state(|store| {
        assert!(store.delete_node_cascade(graph_read::node("l1")));
        graph_read::link(store, "lower", "left", "l1");
        graph_read::link(store, "root", "decoy", "l1");
    });
    assert_eq!(
        view.confirm_bucket_sizes(&without_l1),
        Err(EffectReadImageError::BucketSizeMismatch)
    );
}

/// Change detection: the canonical bytes of one committed fixed-operation
/// receipt. The expected length and SHA-256 were produced by this same test
/// on the unchanged base commit `de5c1e80` (flyingrobots/echo#1074,
/// acceptance "fixed-only golden receipts are byte-identical"), so a
/// receipt-only change fails here.
#[test]
fn fixed_operation_action_receipt_bytes_match_the_base_commit() {
    use sha2::{Digest as _, Sha256};
    let (mut host, head_key, node) = fixture_host();
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let invocation = action_invocation(&host, &installed, head_key, node, b"before", b"after");
    let submission_id = host
        .app()
        .submit_intent(
            warp_core::echo_operation_action_envelope_v1(
                IngressTarget::ExactHead { key: head_key },
                invocation,
            )
            .expect("the invocation becomes an Action"),
        )
        .expect("the Action is submitted")
        .submission_id;
    host.tick_once().expect("the Action commits");
    let Some(EchoOperationActionOutcomeV1::Committed(receipt)) =
        host.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!("the fixed Action commits");
    };
    let bytes = receipt.to_canonical_bytes().expect("the receipt encodes");
    let sha256 = Sha256::digest(&bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            use std::fmt::Write as _;
            write!(text, "{byte:02x}").expect("writing to a String cannot fail");
            text
        });
    assert_eq!(
        (bytes.len(), sha256.as_str()),
        (RECEIPT_LEN, RECEIPT_SHA256),
        "receipt bytes differ from the base commit's"
    );
}

const RECEIPT_LEN: usize = 2_470;
const RECEIPT_SHA256: &str = "cf2911fa686efe2a176bc5cf63fd5a84ee7bbad39052cb368c5b080254ac4bb5";

/// Ruling C015 Table 56e, the standalone-decoder column, at its three public
/// entry points: `edict_read::evaluate`, the effect frame's `evaluate_read`
/// and its `evaluate_typed_read`. One fault per row, each named by its row
/// number. Every refusal is the read decoder's `InvalidArtifact` (or, for a
/// read maximum out of range, its existing `UnsupportedProgram`), returned as
/// `ReadError::Evaluation` and wrapped by the frame as
/// `EffectFrameError::BoundedRead`. Each variant is re-pinned (closure
/// identities and the package digest), so no refusal is a pin mismatch.
mod standalone_bound {
    use super::*;
    use echo_edict_canonical::digest_canonical_value_bytes_v1 as digest;
    use warp_core::edict_effects::{EffectFrameError, TypedNodeRead};
    use warp_core::edict_pure::EvaluationError;
    use warp_core::edict_read::ReadError;

    /// C008 Table 54: `(5 + 1 × 1,048,576) + 2 + 1`.
    const RETAINED_U: i128 = 1_048_584;
    const PAIR_HEX: &str =
        include_str!("fixtures/ambyte-two-reads/same-atom-executable-operation-package.hex");

    type V = CanonicalValueV1;

    fn entry<'a>(value: &'a mut V, key: &str) -> &'a mut V {
        let V::Map(entries) = value else {
            panic!("map around {key}")
        };
        &mut entries
            .iter_mut()
            .find(|(name, _)| name == &V::Text(key.to_owned()))
            .unwrap_or_else(|| panic!("field {key}"))
            .1
    }

    fn set(value: &mut V, key: &str, to: Option<V>) {
        let V::Map(entries) = value else {
            panic!("map")
        };
        entries.retain(|(name, _)| name != &V::Text(key.to_owned()));
        if let Some(to) = to {
            entries.push((V::Text(key.to_owned()), to));
        }
    }

    fn bound(tariff: &str, units: i128) -> V {
        V::Map(vec![
            (V::Text("units".to_owned()), V::Integer(units)),
            (V::Text("tariff".to_owned()), V::Text(tariff.to_owned())),
        ])
    }

    fn supported(units: i128) -> V {
        bound("ambyte-tariff/2", units)
    }

    fn embedded(parent: &mut V, key: &str) -> V {
        let V::Bytes(bytes) = entry(parent, key).clone() else {
            panic!("{key} bytes")
        };
        decode_canonical_cbor_v1(&bytes).expect("embedded artifact")
    }

    #[derive(Clone, Default)]
    struct Variant {
        embedded: Option<V>,
        top_level: Option<V>,
        read_max: Option<i128>,
        graph: bool,
    }

    /// Rebuilds `base` with the fields, read maximum and configuration of
    /// `variant`, and returns the bytes and their pin.
    fn build(base: &[u8], variant: &Variant) -> (Vec<u8>, [u8; 32]) {
        let mut package = decode_canonical_cbor_v1(base).expect("package");
        let mut program = embedded(&mut package, "program");
        let mut core = embedded(&mut program, "core_artifact");
        let mut target = embedded(&mut program, "target_ir_artifact");
        let mut configuration = embedded(&mut program, "target_configuration_artifact");
        if let Some(max) = variant.read_max {
            let types = entry(&mut core, "types");
            *entry(entry(types, "jedit.text@1.FactBytes"), "max") = V::Integer(max);
        }
        let V::Map(intents) = entry(&mut target, "intents") else {
            panic!("intents")
        };
        for (_, intent) in intents.iter_mut() {
            set(intent, "semanticBound", variant.embedded.clone());
        }
        if variant.graph {
            set(
                &mut configuration,
                "graphReads",
                Some(V::Map(vec![
                    (V::Text("maxEdgeScans".to_owned()), V::Integer(1)),
                    (V::Text("maxClosureNodes".to_owned()), V::Integer(0)),
                    (V::Text("maxClosureDepth".to_owned()), V::Integer(0)),
                ])),
            );
            let label = b"echo.operation.footprint.typed-graph-read-aperture/v1";
            let mut hash = blake3::Hasher::new();
            hash.update(b"echo:operation-profile:v1\0");
            hash.update(&(label.len() as u64).to_le_bytes());
            hash.update(label);
            *entry(&mut package, "footprint_contract_identity") =
                V::Bytes(hash.finalize().as_bytes().to_vec());
        }
        let core_identity = digest("edict.core.module/v1", &core).expect("Core identity");
        let target_identity = digest("edict.target-ir.artifact/v1", &target).expect("target");
        for (key, value) in [
            ("core_artifact", &core),
            ("target_ir_artifact", &target),
            ("target_configuration_artifact", &configuration),
        ] {
            *entry(&mut program, key) = V::Bytes(encode_canonical_cbor_v1(value).expect("bytes"));
        }
        *entry(&mut package, "program") =
            V::Bytes(encode_canonical_cbor_v1(&program).expect("program"));
        let closure = entry(&mut package, "semantic_closure");
        *entry(closure, "core_identity") = V::Bytes(core_identity.to_vec());
        *entry(closure, "target_ir_identity") = V::Bytes(target_identity.to_vec());
        set(&mut package, "semantic_bound", variant.top_level.clone());
        let pin = digest("echo.operation-package/v1", &package).expect("pin");
        (encode_canonical_cbor_v1(&package).expect("package"), pin)
    }

    fn inside(variant: Variant) -> (Vec<u8>, [u8; 32]) {
        build(&recorded_read_package().0, &variant)
    }

    fn both(units: i128) -> Variant {
        Variant {
            embedded: Some(supported(units)),
            top_level: Some(supported(units)),
            ..Variant::default()
        }
    }

    /// The result at each of the three entry points, over the fixture host's
    /// root node, which stores the atom `before`.
    fn at_each_entry(package: &(Vec<u8>, [u8; 32])) -> [Result<Vec<u8>, EffectFrameError>; 3] {
        let (host, head, root) = fixture_host();
        let frontier = host
            .runtime()
            .worldlines()
            .get(&head.worldline_id)
            .expect("frontier");
        let input = recorded_read_input(root, b"before");
        let aperture = [root];
        let view = warp_core::edict_read::ReadView::at(frontier, &aperture).expect("view");
        let standalone = warp_core::edict_read::evaluate(
            &package.0,
            package.1,
            &input,
            &view,
            recorded_read_limits(),
        )
        .map(|result| result.output)
        .map_err(EffectFrameError::BoundedRead);
        let basis = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("parent");
        let mut frame = host
            .effect_evaluation_frame_v1(
                basis,
                &[],
                0,
                EchoOperationBudgetV1::new(10000, 4096, 0),
                effect_frame_limits(),
            )
            .expect("bound frame");
        let untyped = frame.evaluate_read(
            &package.0,
            package.1,
            &input,
            &aperture,
            recorded_read_limits(),
        );
        let mut typed_frame = typed_effect_frame(
            &host,
            head,
            effect_law_value(
                &[make_type_id("operation-fixture-node")],
                &[make_type_id("operation-fixture-atom")],
                &[],
                2,
            ),
        );
        let typed = typed_frame.evaluate_typed_read(
            &package.0,
            package.1,
            &input,
            &[TypedNodeRead {
                node: root,
                absent_node_type: make_type_id("irrelevant-when-present"),
            }],
            recorded_read_limits(),
        );
        [standalone, untyped, typed]
    }

    fn refused_as(package: &(Vec<u8>, [u8; 32]), error: EvaluationError) {
        for (entry_point, result) in at_each_entry(package).into_iter().enumerate() {
            assert_eq!(
                result,
                Err(EffectFrameError::BoundedRead(ReadError::Evaluation(
                    error.clone()
                ))),
                "entry point {entry_point}"
            );
        }
    }

    fn accepted(package: &(Vec<u8>, [u8; 32])) {
        let before = encode_canonical_cbor_v1(&CanonicalValueV1::Bytes(b"before".to_vec()))
            .expect("expected output");
        for (entry_point, result) in at_each_entry(package).into_iter().enumerate() {
            assert_eq!(result.as_ref(), Ok(&before), "entry point {entry_point}");
        }
    }

    /// Rows 1, 9 and 10: both fields present and well formed; the decoder
    /// neither prices nor compares (step 7), so wrong `units` is accepted.
    #[test]
    fn row_1_9_and_10_are_accepted_without_pricing() {
        accepted(&recorded_read_package());
        for units in [RETAINED_U - 1, RETAINED_U + 1] {
            accepted(&inside(Variant {
                embedded: Some(supported(units)),
                top_level: Some(supported(RETAINED_U)),
                ..Variant::default()
            }));
            accepted(&inside(Variant {
                embedded: Some(supported(RETAINED_U)),
                top_level: Some(supported(units)),
                ..Variant::default()
            }));
        }
    }

    /// Row 2 and rule 8: inside the domain without either field (step 7).
    #[test]
    fn row_2_inside_without_either_field_is_invalid() {
        refused_as(
            &inside(Variant::default()),
            EvaluationError::InvalidArtifact,
        );
    }

    /// Rows 3 and 4: a malformed field (step 3).
    #[test]
    fn row_3_and_4_malformed_fields_are_invalid() {
        for malformed in [V::Null, bound("", RETAINED_U), bound("ambyte-tariff/2", -1)] {
            refused_as(
                &inside(Variant {
                    embedded: Some(malformed.clone()),
                    top_level: Some(supported(RETAINED_U)),
                    ..Variant::default()
                }),
                EvaluationError::InvalidArtifact,
            );
            refused_as(
                &inside(Variant {
                    embedded: Some(supported(RETAINED_U)),
                    top_level: Some(malformed),
                    ..Variant::default()
                }),
                EvaluationError::InvalidArtifact,
            );
        }
    }

    /// Rows 5 and 6: exactly one field (step 3).
    #[test]
    fn row_5_and_6_one_field_absent_is_invalid() {
        for variant in [
            Variant {
                embedded: Some(supported(RETAINED_U)),
                ..Variant::default()
            },
            Variant {
                top_level: Some(supported(RETAINED_U)),
                ..Variant::default()
            },
        ] {
            refused_as(&inside(variant), EvaluationError::InvalidArtifact);
        }
    }

    /// Rows 7 and 8: a field naming another tariff (step 5).
    #[test]
    fn row_7_and_8_unsupported_tariffs_are_invalid() {
        let other = || bound("ambyte-oracle-tariff/1", RETAINED_U);
        for variant in [
            Variant {
                embedded: Some(other()),
                top_level: Some(supported(RETAINED_U)),
                ..Variant::default()
            },
            Variant {
                embedded: Some(supported(RETAINED_U)),
                top_level: Some(other()),
                ..Variant::default()
            },
        ] {
            refused_as(&inside(variant), EvaluationError::InvalidArtifact);
        }
    }

    fn pair(variant: &Variant) -> (Vec<u8>, [u8; 32]) {
        build(&hex::decode(PAIR_HEX.trim()).expect("pair"), variant)
    }

    /// Rows 12 and 13 (rules 6 and 7): the two-read same-atom program outside the domain
    /// decodes with neither field and is refused with both (step 6). The
    /// standalone shape query runs the same decoder.
    #[test]
    fn row_12_and_13_outside_the_domain() {
        let retained = pair(&Variant::default());
        assert!(warp_core::edict_read::retained_read_shape(&retained.0, retained.1).is_ok());
        refused_as(&pair(&both(RETAINED_U)), EvaluationError::InvalidArtifact);
    }

    /// Rows 14 to 16: a graph read decodes without either field and is
    /// refused with either, whatever its value (step 2).
    #[test]
    fn row_14_to_16_graph_reads() {
        let graph = inside(Variant {
            graph: true,
            ..Variant::default()
        });
        assert!(warp_core::edict_read::retained_read_shape(&graph.0, graph.1).is_ok());
        for value in [supported(RETAINED_U), V::Null] {
            for variant in [
                Variant {
                    embedded: Some(value.clone()),
                    graph: true,
                    ..Variant::default()
                },
                Variant {
                    top_level: Some(value.clone()),
                    graph: true,
                    ..Variant::default()
                },
            ] {
                refused_as(&inside(variant), EvaluationError::InvalidArtifact);
            }
        }
    }

    /// Rows 17 and 18: a read maximum of 0 or 67,108,865 is the decoder's
    /// existing validity refusal, `UnsupportedProgram` (step 4), with neither
    /// field or both.
    #[test]
    fn row_17_and_18_read_maximum_out_of_range() {
        for max in [0, 67_108_865] {
            for fields in [Variant::default(), both(RETAINED_U)] {
                let variant = Variant {
                    read_max: Some(max),
                    ..fields
                };
                refused_as(
                    &inside(variant.clone()),
                    EvaluationError::UnsupportedProgram,
                );
                refused_as(&pair(&variant), EvaluationError::UnsupportedProgram);
            }
        }
    }

    /// Row 19: a graph read whose read maximum is 0 or 67,108,865 passes
    /// step 2 (no field) and is refused by validity (step 4) with the
    /// decoder's existing `UnsupportedProgram`; the in-range control decodes
    /// (row 14).
    #[test]
    fn row_19_graph_read_maximum_out_of_range() {
        for max in [0, 67_108_865] {
            refused_as(
                &inside(Variant {
                    graph: true,
                    read_max: Some(max),
                    ..Variant::default()
                }),
                EvaluationError::UnsupportedProgram,
            );
        }
    }

    /// C015 rule 4 step 1 precedes steps 2 and 3: a wrong outer
    /// `package_kind` with a malformed top-level field gives the same
    /// envelope refusal as the kind fault alone.
    #[test]
    fn envelope_kind_fault_precedes_a_malformed_bound_field() {
        let with_kind = |top_level: V| {
            let (bytes, _) = inside(Variant {
                embedded: Some(supported(RETAINED_U)),
                top_level: Some(top_level),
                ..Variant::default()
            });
            let mut package = decode_canonical_cbor_v1(&bytes).expect("package");
            *entry(&mut package, "package_kind") =
                V::Text("compiler-produced-bounded-pure/v1".to_owned());
            let pin = digest("echo.operation-package/v1", &package).expect("pin");
            (encode_canonical_cbor_v1(&package).expect("bytes"), pin)
        };
        let control = at_each_entry(&with_kind(supported(RETAINED_U)));
        assert!(
            control.iter().all(|result| matches!(
                result,
                Err(EffectFrameError::BoundedRead(ReadError::Evaluation(error)))
                    if *error != EvaluationError::InvalidArtifact
            )),
            "{control:?}"
        );
        assert_eq!(at_each_entry(&with_kind(V::Null)), control);
    }

    /// C015 rule 4 step 1 is the whole envelope: an unknown outer key, or an
    /// invalid embedded program `kind`, with a malformed top-level field,
    /// gives the same refusal as the envelope fault alone.
    #[test]
    fn whole_envelope_precedes_a_malformed_bound_field() {
        let with = |top_level: V, unknown: bool| {
            let (bytes, _) = inside(Variant {
                embedded: Some(supported(RETAINED_U)),
                top_level: Some(top_level),
                ..Variant::default()
            });
            let mut package = decode_canonical_cbor_v1(&bytes).expect("package");
            if unknown {
                set(&mut package, "unknown_field", Some(V::Integer(0)));
            } else {
                let mut program = embedded(&mut package, "program");
                *entry(&mut program, "kind") =
                    V::Text("compiler-produced-bounded-pure/v1".to_owned());
                *entry(&mut package, "program") =
                    V::Bytes(encode_canonical_cbor_v1(&program).expect("program"));
            }
            let pin = digest("echo.operation-package/v1", &package).expect("pin");
            (encode_canonical_cbor_v1(&package).expect("bytes"), pin)
        };
        for unknown in [true, false] {
            let control = at_each_entry(&with(supported(RETAINED_U), unknown));
            assert!(control.iter().all(Result::is_err));
            assert_eq!(at_each_entry(&with(V::Null, unknown)), control, "{unknown}");
        }
    }
}

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/bounded_read_reopen.rs"]
mod bounded_read_reopen;

#[path = "executable_operation_pipeline/bounded_read_observation.rs"]
mod bounded_read_observation;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/bounded_read_abort.rs"]
mod bounded_read_abort;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/bounded_read_discover_grant.rs"]
mod bounded_read_discover_grant;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/bounded_read_attempt_faults.rs"]
mod bounded_read_attempt_faults;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/bounded_read_low_bound.rs"]
mod bounded_read_low_bound;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/bounded_read_old_parent.rs"]
mod bounded_read_old_parent;

#[path = "executable_operation_pipeline/committed_decision_coordinate.rs"]
mod committed_decision_coordinate;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/silent_scheduler.rs"]
mod silent_scheduler;

#[cfg(feature = "host_test")]
#[path = "executable_operation_pipeline/unfinished_pieces.rs"]
mod unfinished_pieces;

/// An occurrence does not exempt an Action from being one canonical
/// invocation. Both ways to wrap one refuse the same bytes the same way.
#[test]
fn an_occurrence_envelope_refuses_bytes_that_are_no_invocation() {
    let target = || IngressTarget::DefaultWriter {
        worldline_id: WorldlineId::from_bytes([1; 32]),
    };
    let plain = warp_core::echo_operation_action_envelope_v1(target(), vec![0xff])
        .expect_err("not an invocation");
    let occurred = warp_core::echo_operation_action_occurrence_envelope_v1(
        target(),
        vec![0xff],
        warp_core::IngressOccurrence::new([1; 32], [2; 32]),
    )
    .expect_err("not an invocation");
    assert_eq!(occurred.kind(), plain.kind());
}
