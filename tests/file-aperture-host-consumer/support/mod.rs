// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The binding both test modules exercise.
//!
//! It keeps several causal sites as typed atoms in one worldline, and
//! declares one binding for each file: its host file site to the causal site
//! that holds its content. A projection returns the bytes with a basis
//! token, and retains the evaluation basis Echo named at that read. A
//! proposal is Echo's fixed `AnchoredNodeAttachmentCompareAndSet` Action
//! submitted on that retained basis, so the runtime decides whether the site
//! was written since the read. The binding compares nothing itself.
//!
//! A basis token is derived from the causal site, the coordinate of the read
//! (tick, commit and state root) and the content digest. A second read at
//! the same coordinate therefore reissues the same token, and a read at a
//! later coordinate issues a different one for the same unchanged bytes.
//!
//! A submission is one occurrence, in the runtime's terms: its key is a
//! digest of the proposal's operation ID, and its applied digest one of the
//! rest of the request. So two operations are two submissions whatever bytes
//! they propose, and the runtime's log is where a retry finds the decision
//! it first got. The binding keeps no record of operations itself.
//!
//! It does not know sessions. It issues none, holds no window and reads no
//! acknowledgement. The runtime drops no submission, so an operation the log
//! does not hold was never submitted.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingFailure,
    FileBindingScope, FileCapabilityRef, FileCommitId, FileContentDecision, FileContentDigest,
    FileContentIntentReceipt, FileContentProjection, FileContentProposal, FileContentRevision,
    FileContractVersion, FileEvidence, FileEvidenceGap, FileEvidenceRef, FileObstructionReason,
    FileOperationId, FileOpticAperture, FileOpticLaw, FileProposalError, FileReadingCoordinate,
    FileReadingKey, FileRuntimeEvidence, FileSessionAuthority, FileSessionId, FileSessionLimits,
    FileSettlementTick, FileSiteBinding, FileSiteId, FileSiteIdentityPosture, FileStateRoot,
    FileSubmissionId, HostFileIdentity, HostFileSnapshot, InMemoryFileAperture,
};
use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_action_occurrence_envelope_v1,
    echo_operation_anchored_node_application_basis_v1, echo_operation_atom_value_digest_v1,
    echo_operation_package_id_v1, echo_operation_target_profile_identity_v1, make_edge_id,
    make_head_id, make_node_id, make_type_id, make_warp_id, AtomPayload, AttachmentValue,
    EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionPolicy, EchoOperationBudgetV1,
    EchoOperationEvaluationBasisV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy,
    EchoOperationObstructionKindV1, EchoOperationProgram, EchoOperationSemanticClosure,
    EchoOperationTerminalPostureV1, EdgeRecord, EngineBuilder, ExecutableOperationPackage,
    GrantedAtomRead, GrantedAtomReadError, GrantedDiscoveryError, GrantedNodeDiscovery, GraphStore,
    Hash, InboxPolicy, IngressEnvelope, IngressOccurrence, IngressPayload, IngressTarget,
    InstalledEchoOperation, NodeId, NodeKey, NodeRecord, PlaybackMode, TrustedRuntimeHost,
    TrustedRuntimeWalConfig, TypeId, WorldlineId, WorldlineRuntime, WorldlineState, WriterHead,
    WriterHeadKey,
};

const WARP: &str = "echo.file-host.warp";
const ROOT: &str = "echo.file-host.root";
const ROOT_TYPE: &str = "echo.file-host.directory";
const ENTRY_TYPE: &str = "echo.file-host.entry";
const FILE_TYPE: &str = "echo.file-host.file";
const CONTENT_TYPE: &str = "echo.file-host.content";
const WORLDLINE: &str = "echo.file-host.worldline";
const HEAD: &str = "echo.file-host.writer";
const COORDINATE: &str = "echo.file-host.ReplaceContent.v1";
const OBSTRUCTION: &str = "echo.file-host.Obstruction/v1";
const AUTHORITY_PROFILE: &str = "echo.file-host.authority-profile";
const CAPABILITY: &str = "echo.file-host.capability";
const AUTHORITY_GRANT_DOMAIN: &[u8] = b"echo.file-host.authority-grant.v0";
const BASIS_DOMAIN: &[u8] = b"echo.file-host.basis.v0";
const OPERATION_DOMAIN: &[u8] = b"echo.file-host.operation.v0";
const REQUEST_DOMAIN: &[u8] = b"echo.file-host.request.v0";
const STEPS: u64 = 16;

/// The largest content one site holds: well above the 64 KiB input ceiling
/// of an authored effect package.
const MAX_FILE_BYTES: usize = 1024 * 1024;

fn digest(label: &str) -> Hash {
    *blake3::hash(label.as_bytes()).as_bytes()
}

/// The authority grant the binding names to Echo for `capability`: a digest
/// of the capability's bytes under this binding's domain.
///
/// Echo treats an authority grant as an identity. It writes the grant to its
/// log and prints it in the receipts it retains. A capability reference can
/// be enough to act under, so Echo is given this digest and never the
/// capability.
pub(crate) fn authority_grant(capability: FileCapabilityRef) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(AUTHORITY_GRANT_DOMAIN);
    hasher.update(capability.as_bytes());
    *hasher.finalize().as_bytes()
}

/// The occurrence key of an operation: a digest of its session and number.
fn operation_key(operation: FileOperationId) -> Hash {
    let session = operation.session();
    let mut hasher = blake3::Hasher::new();
    hasher.update(OPERATION_DOMAIN);
    hasher.update(session.incarnation().as_bytes());
    hasher.update(&session.ordinal().to_le_bytes());
    hasher.update(&operation.number().get().to_le_bytes());
    *hasher.finalize().as_bytes()
}

/// A digest of an operation's input: every field of the request but the
/// operation ID and the acknowledgement. Every part has a fixed length. Echo
/// logs it, so it holds [`authority_grant`] of the capability.
fn request_digest(proposal: &FileContentProposal) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(REQUEST_DOMAIN);
    hasher.update(&proposal.contract_version.as_u32().to_le_bytes());
    hasher.update(&authority_grant(proposal.capability));
    hasher.update(proposal.site_id.as_bytes());
    hasher.update(proposal.basis.as_bytes());
    hasher.update(FileContentDigest::for_bytes(&proposal.bytes).as_bytes());
    *hasher.finalize().as_bytes()
}

fn budget() -> EchoOperationBudgetV1 {
    let bytes = (MAX_FILE_BYTES as u64) * 4;
    EchoOperationBudgetV1::new(STEPS, bytes, bytes)
}

fn content_type() -> TypeId {
    make_type_id(CONTENT_TYPE)
}

/// The site a mount would name for `path`: platform-stable, as a mount that
/// assigns its own inodes can promise.
pub(crate) fn site(path: &str) -> FileSiteId {
    FileSiteId::from_platform_identity(format!("echo.file-host.mount:{path}").as_bytes())
        .expect("a non-empty platform identity")
}

/// The scope this mount declares its bindings in.
pub(crate) fn scope() -> FileBindingScope {
    FileBindingScope::from_bytes(digest("echo.file-host.mount"))
}

/// The node Echo holds one file's content on. It is named by a number the
/// mount gives it, and by nothing the host knows: not the path, and not the
/// host file site. Only the binding the mount declares joins a host file
/// site to the causal site held here.
fn file_node(number: usize) -> NodeKey {
    NodeKey {
        warp_id: make_warp_id(WARP),
        local_id: make_node_id(&format!("echo.file-host.file-node:{number}")),
    }
}

/// The contract's name for the causal site Echo holds as `node`.
fn causal_site(node: NodeKey) -> CausalSiteId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-host.causal-site.v0");
    hasher.update(&node.warp_id.0);
    hasher.update(&node.local_id.0);
    CausalSiteId::from_bytes(*hasher.finalize().as_bytes())
}

/// A point in the worldline: the tick, the commit and the state root there.
#[derive(Clone, Copy, Debug)]
struct Point {
    tick: u64,
    commit: Hash,
    state_root: Hash,
}

impl Point {
    fn of_read(basis: &EchoOperationEvaluationBasisV1) -> Self {
        Self {
            tick: basis.worldline_tick().as_u64(),
            commit: basis.commit_id(),
            state_root: basis.state_root(),
        }
    }

    /// The point a commit left the worldline at.
    fn after(evidence: &Evidence) -> Self {
        Self {
            tick: evidence.tick_after,
            commit: evidence.commit_id,
            state_root: evidence.state_root_after,
        }
    }
}

/// The contract's name for the worldline coordinate at `point`.
fn coordinate(point: Point) -> FileReadingCoordinate {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-host.coordinate.v0");
    hasher.update(&point.tick.to_le_bytes());
    hasher.update(&point.commit);
    hasher.update(&point.state_root);
    FileReadingCoordinate::from_bytes(*hasher.finalize().as_bytes())
}

/// The reading of `causal_site` through `site` at `point`, where it held
/// `bytes`. Its basis token is derived from exactly these.
fn reading_at(
    site: FileSiteId,
    causal_site: CausalSiteId,
    point: Point,
    bytes: Vec<u8>,
) -> FileContentProjection {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BASIS_DOMAIN);
    hasher.update(causal_site.as_bytes());
    hasher.update(&point.tick.to_le_bytes());
    hasher.update(&point.commit);
    hasher.update(&point.state_root);
    hasher.update(&echo_operation_atom_value_digest_v1(content_type(), &bytes));
    FileContentProjection {
        site_id: site,
        // A mount assigns its own inodes, so every host file site it names
        // is platform-stable.
        site_identity_posture: FileSiteIdentityPosture::PlatformStable,
        reading: FileReadingKey {
            causal_site,
            coordinate: coordinate(point),
            law: FileOpticLaw::CONTENT,
            aperture: FileOpticAperture::WHOLE_SITE,
        },
        basis: FileBasisToken::from_bytes(*hasher.finalize().as_bytes()),
        content_digest: FileContentDigest::for_bytes(&bytes),
        byte_len: bytes.len() as u64,
        bytes,
    }
}

/// The contract's name for the content a causal site holds after `commit`
/// wrote it. One commit can write several sites, so the site is part of it.
fn revision(causal_site: CausalSiteId, commit: &Hash) -> FileContentRevision {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-host.revision.v0");
    hasher.update(causal_site.as_bytes());
    hasher.update(commit);
    FileContentRevision::from_bytes(*hasher.finalize().as_bytes())
}

/// What the mount declares and holds: the binding for each host file site,
/// and the node each causal site's content is held on. A host file site
/// reaches a node only through its binding's causal site.
#[derive(Clone, Debug, Default)]
struct Mount {
    bindings: BTreeMap<FileSiteId, FileSiteBinding>,
    nodes: BTreeMap<CausalSiteId, NodeKey>,
}

fn package() -> ExecutableOperationPackage {
    ExecutableOperationPackage::new(
        COORDINATE,
        OBSTRUCTION,
        EchoOperationSemanticClosure::new(
            digest("echo.file-host.source"),
            digest("echo.file-host.meaning"),
            digest("echo.file-host.core"),
            digest("echo.file-host.target-ir"),
            "echo.file-host.GraphSchema.v1",
            digest("echo.file-host.graph-schema"),
            "echo.file-host.Lawpack.v1",
            digest("echo.file-host.lawpack"),
        ),
        echo_operation_target_profile_identity_v1(),
        digest(AUTHORITY_PROFILE),
        budget(),
        EchoOperationProgram::anchored_node_attachment_compare_and_set(
            make_type_id(FILE_TYPE),
            content_type(),
            MAX_FILE_BYTES as u64,
        ),
    )
}

/// The genesis graph: a directory node with one entry edge to each file
/// node, and each file's bytes as that node's typed atom. Beside it, the
/// binding the mount declares for each file: its host file site to the
/// causal site held on its node.
fn genesis(files: &[(&str, &[u8])]) -> (GraphStore, NodeId, Mount) {
    let root = make_node_id(ROOT);
    let mut store = GraphStore::new(make_warp_id(WARP));
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id(ROOT_TYPE),
        },
    );
    let mut mount = Mount::default();
    for (number, (path, bytes)) in files.iter().enumerate() {
        let site = site(path);
        let node = file_node(number);
        store.insert_node(
            node.local_id,
            NodeRecord {
                ty: make_type_id(FILE_TYPE),
            },
        );
        store.set_node_attachment(
            node.local_id,
            Some(AttachmentValue::Atom(AtomPayload::new(
                content_type(),
                bytes.to_vec().into(),
            ))),
        );
        store.insert_edge(
            root,
            EdgeRecord {
                id: make_edge_id(&format!("echo.file-host.entry:{path}")),
                from: root,
                to: node.local_id,
                ty: make_type_id(ENTRY_TYPE),
            },
        );
        let binding = FileSiteBinding {
            scope: scope(),
            host_site: site,
            causal_site: causal_site(node),
        };
        mount.bindings.insert(site, binding);
        mount.nodes.insert(binding.causal_site, node);
    }
    (store, root, mount)
}

/// What the runtime retained about one read: the causal site that was read,
/// the basis Echo named and the digest of the atom it then held.
#[derive(Clone, Copy, Debug)]
struct Origin {
    causal_site: CausalSiteId,
    basis: EchoOperationEvaluationBasisV1,
    atom_digest: Hash,
}

/// The receipt facts that bind a committed proposal to Echo's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Evidence {
    pub(crate) submission: Hash,
    pub(crate) commit_id: Hash,
    pub(crate) state_root_before: Hash,
    pub(crate) state_root_after: Hash,
    pub(crate) origin_tick: u64,
    pub(crate) tick_after: u64,
}

/// What Echo retained for one submission, reduced to what these tests
/// compare. It is the runtime's own report, kept beside the contract's
/// decision so a test can show which of the two decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Retained {
    Committed(Evidence),
    Obstructed(EchoOperationObstructionKindV1),
    /// Another Action in the same Tick wrote the same site. Which of two
    /// rivals commits does not depend on which was submitted first, and a
    /// test here shows that much. The rule itself is in `warp-core`, in
    /// `head_inbox.rs` and `echo_operation/settlement/selection.rs`: a
    /// Tick's Actions are settled in the order of their ingress IDs, each a
    /// hash of its envelope, and the first in that order to claim a
    /// footprint keeps it.
    RejectedFootprintConflict,
    /// Echo's admission policy refused the Action in the pass of a Tick,
    /// before evaluating it. Echo retains the refusal and no outcome.
    RefusedAtAdmission(EchoOperationInvocationAdmissionErrorKind),
}

/// A refusal: the contract's reason, and what the runtime retained for it.
/// The second part is `None` when this binding submitted nothing.
pub(crate) type Refusal = (FileObstructionReason, Option<Retained>);

/// The runtime found the site written since the read the basis names.
pub(crate) const BASIS_CHANGED: Option<Refusal> = Some((
    FileObstructionReason::StaleBasis,
    Some(Retained::Obstructed(
        EchoOperationObstructionKindV1::BasisChanged,
    )),
));

/// The token names no read of this site that this host retained, so nothing
/// was submitted.
pub(crate) const UNKNOWN_BASIS: Option<Refusal> = Some((FileObstructionReason::UnknownBasis, None));

/// Another Action in the same Tick wrote the same site.
pub(crate) const FOOTPRINT_CONFLICT: Option<Refusal> = Some((
    FileObstructionReason::FootprintConflict,
    Some(Retained::RejectedFootprintConflict),
));

/// The mount holds no such site, so nothing was submitted.
pub(crate) const UNRESOLVED_SITE: Option<Refusal> =
    Some((FileObstructionReason::UnresolvedSite, None));

/// The runtime's admission policy did not grant the capability the request
/// named.
pub(crate) const POLICY_DENIED: Option<Refusal> = Some((
    FileObstructionReason::PolicyDenied,
    Some(Retained::RefusedAtAdmission(
        EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch,
    )),
));

/// One proposal's answer: the receipt in the contract's types, and what the
/// runtime retained behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) receipt: FileContentIntentReceipt,
    /// `None` when this binding submitted nothing.
    pub(crate) retained: Option<Retained>,
}

impl Answer {
    /// The refusal, when the proposal was obstructed.
    pub(crate) fn refusal(&self) -> Option<Refusal> {
        self.receipt
            .decision
            .obstruction()
            .map(|reason| (reason, self.retained))
    }

    /// The runtime's commit facts, when the proposal committed.
    pub(crate) fn evidence(&self) -> Option<Evidence> {
        match self.retained {
            Some(Retained::Committed(evidence)) => Some(evidence),
            _ => None,
        }
    }
}

/// Causal sites held as typed atoms in one worldline of a trusted runtime,
/// each reached through the binding the mount declared for one host file
/// site.
pub(crate) struct RuntimeFileAperture {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: InstalledEchoOperation,
    mount: Mount,
    origins: BTreeMap<FileBasisToken, Origin>,
}

impl RuntimeFileAperture {
    /// Builds the genesis worldline holding `files`, opens the WAL (in
    /// memory, or on `wal`), and installs the replace-content operation.
    pub(crate) fn try_open(files: &[(&str, &[u8])], wal: Option<&Path>) -> Result<Self, String> {
        let (store, root, mount) = genesis(files);
        let head = WriterHeadKey {
            worldline_id: WorldlineId::from_bytes(digest(WORLDLINE)),
            head_id: make_head_id(HEAD),
        };
        let mut runtime = WorldlineRuntime::new();
        runtime
            .register_worldline(
                head.worldline_id,
                WorldlineState::from_root_store(store.clone(), root).expect("worldline state"),
            )
            .expect("worldline");
        runtime
            .register_writer_head(WriterHead::with_routing(
                head,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .expect("writer head");
        let engine = EngineBuilder::new(store, root).build();
        let mut host = TrustedRuntimeHost::new(runtime, engine).expect("host");
        let config = wal.map_or_else(
            TrustedRuntimeWalConfig::in_memory,
            TrustedRuntimeWalConfig::filesystem,
        );
        host.enable_runtime_wal(config)
            .map_err(|error| format!("{error:?}"))?;
        let bytes = package().to_canonical_bytes().expect("package bytes");
        let policy = EchoOperationAdmissionPolicy::exact(
            echo_operation_package_id_v1(&bytes).as_hash(),
            COORDINATE,
            digest(AUTHORITY_PROFILE),
            budget(),
        );
        let admitted = host
            .admit_echo_operation_package(&policy, bytes)
            .expect("package admission");
        let installed = host
            .install_admitted_echo_operation_package(admitted)
            .expect("package installation");
        host.install_echo_operation_action_admission_policy_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                digest(AUTHORITY_PROFILE),
                authority_grant(granted()),
                budget(),
            ),
        );
        Ok(Self {
            host,
            head,
            installed,
            mount,
            origins: BTreeMap::new(),
        })
    }

    pub(crate) fn open(files: &[(&str, &[u8])], wal: Option<&Path>) -> Self {
        Self::try_open(files, wal).expect("the host opens")
    }

    fn atom(&self, node: NodeKey) -> Vec<u8> {
        let state = self
            .host
            .runtime()
            .worldlines()
            .get(&self.head.worldline_id)
            .expect("worldline")
            .state();
        match state
            .store(&node.warp_id)
            .expect("root store")
            .node_attachment(&node.local_id)
        {
            Some(AttachmentValue::Atom(atom)) if atom.type_id == content_type() => {
                atom.bytes.to_vec()
            }
            other => panic!("a content atom, got {other:?}"),
        }
    }

    /// The causal site the mount's binding resolves `site` to, when it
    /// declared one.
    pub(crate) fn resolve(&self, site: FileSiteId) -> Result<CausalSiteId, FileBindingFailure> {
        self.mount
            .bindings
            .get(&site)
            .map(|binding| binding.causal_site)
            .ok_or(FileBindingFailure::Missing)
    }

    /// The node the causal site `site` resolves to is held on. A host file
    /// site reaches a node this way and no other.
    fn node(&self, site: FileSiteId) -> Result<(CausalSiteId, NodeKey), FileBindingFailure> {
        let causal_site = self.resolve(site)?;
        let node = self
            .mount
            .nodes
            .get(&causal_site)
            .ok_or(FileBindingFailure::Invalid)?;
        Ok((causal_site, *node))
    }

    /// The contract's `projection`: the bytes Echo holds for the causal site
    /// `site` is bound to, with a basis token naming that causal site and
    /// the coordinate of this read. The reading names its causal site, that
    /// coordinate, and the contract's one optic law and aperture. The read's
    /// evaluation basis is retained under the token.
    pub(crate) fn projection(
        &mut self,
        site: FileSiteId,
    ) -> Result<FileContentProjection, FileApertureError> {
        let (causal_site, node) =
            self.node(site)
                .map_err(|failure| FileApertureError::UnresolvedFileSite {
                    site_id: site,
                    failure,
                })?;
        let bytes = self.atom(node);
        let basis = self
            .host
            .echo_operation_evaluation_basis_v1(
                self.head,
                echo_operation_anchored_node_application_basis_v1(node, content_type(), &bytes),
            )
            .expect("evaluation basis");
        let atom_digest = echo_operation_atom_value_digest_v1(content_type(), &bytes);
        let projection = reading_at(site, causal_site, Point::of_read(&basis), bytes);
        self.origins.insert(
            projection.basis,
            Origin {
                causal_site,
                basis,
                atom_digest,
            },
        );
        Ok(projection)
    }

    /// The worldline tick a fresh read of `site` is taken at. It reads `site`,
    /// so it issues (or reissues) that site's token for the current
    /// coordinate.
    pub(crate) fn tick_now(&mut self, site: FileSiteId) -> u64 {
        let basis = self.projection(site).expect("projection").basis;
        self.read_coordinate(basis).worldline_tick().as_u64()
    }

    /// The evaluation basis Echo named at the read `token` was issued for.
    pub(crate) fn read_coordinate(&self, token: FileBasisToken) -> EchoOperationEvaluationBasisV1 {
        self.origins[&token].basis
    }

    /// The node `path` is held on. A path the mount holds no file for gets a
    /// node that does not exist.
    fn node_at(&self, path: &str) -> NodeKey {
        self.node(site(path)).map_or_else(
            |_| NodeKey {
                warp_id: make_warp_id(WARP),
                local_id: make_node_id(&format!("echo.file-host.no-file:{path}")),
            },
            |(_, node)| node,
        )
    }

    /// Replaces the host's policy by one that admits a read grant for
    /// `paths` alone, and returns the grant's identity.
    pub(crate) fn install_read_grant(
        &mut self,
        capabilities: &[EchoBoundedReadCapabilityV1],
        paths: &[&str],
    ) -> Hash {
        let mut nodes: Vec<NodeKey> = paths.iter().map(|path| self.node_at(path)).collect();
        nodes.sort_by_key(|node| (node.warp_id, node.local_id));
        let grant = EchoBoundedReadGrantV1::new(
            capabilities.to_vec(),
            vec![EchoBoundedReadAuthorizationV1::Nodes {
                worldline_id: self.head.worldline_id,
                nodes,
            }],
        )
        .expect("a grant");
        let identity = grant.identity();
        let policy = EchoOperationInvocationAdmissionPolicy::new(
            digest(AUTHORITY_PROFILE),
            identity,
            budget(),
        );
        self.host
            .install_bounded_read_admission_v1(policy, grant)
            .expect("the policy names the grant");
        identity
    }

    /// Whether the host's policy admits `grant`.
    pub(crate) fn admits(&self, grant: &Hash) -> bool {
        self.host.admits_authority_grant(grant)
    }

    /// The runtime's own read of the node `path` is held on, under `grant`.
    pub(crate) fn read_under(
        &self,
        grant: &Hash,
        path: &str,
    ) -> Result<GrantedAtomRead, GrantedAtomReadError> {
        self.host
            .read_atom_under_grant(grant, self.head, self.node_at(path))
    }

    /// Whether the node `path` is held on is there, asked under `grant`.
    pub(crate) fn discover_under(
        &self,
        grant: &Hash,
        path: &str,
    ) -> Result<GrantedNodeDiscovery, GrantedDiscoveryError> {
        self.host
            .discover_node_under_grant(grant, self.head, self.node_at(path))
    }

    /// Submits the replacement of what `read` found at `path`, on its basis
    /// and under its grant.
    pub(crate) fn submit_on(&mut self, read: &GrantedAtomRead, path: &str, bytes: &[u8]) -> Hash {
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.installed.package_id(),
            self.installed.operation_coordinate(),
            read.evaluation_basis,
            read.authority_grant_identity,
            budget(),
            self.node_at(path),
            echo_operation_atom_value_digest_v1(read.atom.type_id, &read.atom.bytes),
            bytes.to_vec(),
        )
        .to_canonical_bytes()
        .expect("invocation bytes");
        let target = IngressTarget::ExactHead { key: self.head };
        let envelope =
            echo_operation_action_envelope_v1(target, invocation).expect("action envelope");
        self.host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("durable submission")
            .submission_id
    }

    /// As [`Self::submit_on`], settled by one Tick.
    pub(crate) fn replace_on(
        &mut self,
        read: &GrantedAtomRead,
        path: &str,
        bytes: &[u8],
    ) -> Retained {
        let submission = self.submit_on(read, path, bytes);
        self.tick();
        self.outcome(&submission)
    }

    /// The runtime, its history and every frame of its log, as Echo prints
    /// them.
    pub(crate) fn everything_held(&self) -> String {
        let log = self.host.runtime_wal().expect("a log");
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}",
            self.host.runtime(),
            self.host.provenance(),
            log.commits(),
            log.frames()
        )
    }

    /// Runs one Tick over whatever has been submitted.
    pub(crate) fn tick(&mut self) {
        self.host.tick_once().expect("the Tick runs");
    }

    /// Submits `proposal` as one compare-and-set Action on the basis its
    /// token retained, under the capability the proposal carries. Echo is
    /// given [`authority_grant`] of that capability as the invocation's
    /// authority grant. Echo acknowledges after the acceptance is in the
    /// WAL, and applies its admission policy in the pass of the next Tick.
    pub(crate) fn submit(&mut self, proposal: &FileContentProposal) -> Option<Hash> {
        let (causal_site, node) = self.node(proposal.site_id).ok()?;
        let origin = self
            .origins
            .get(&proposal.basis)
            .copied()
            .filter(|origin| origin.causal_site == causal_site)?;
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.installed.package_id(),
            self.installed.operation_coordinate(),
            origin.basis,
            authority_grant(proposal.capability),
            budget(),
            node,
            origin.atom_digest,
            proposal.bytes.clone(),
        )
        .to_canonical_bytes()
        .expect("invocation bytes");
        let envelope = echo_operation_action_occurrence_envelope_v1(
            IngressTarget::ExactHead { key: self.head },
            invocation,
            IngressOccurrence::new(
                operation_key(proposal.operation_id),
                request_digest(proposal),
            ),
        )
        .expect("action envelope");
        Some(
            self.host
                .app()
                .submit_intent_with_runtime_wal_ack(envelope)
                .expect("durable submission")
                .submission_id,
        )
    }

    /// The submission Echo's log holds for the proposal's operation, or
    /// `None` when it was never submitted. The host opens no log that lacks
    /// the request of a submission it holds, so the lookup is complete.
    ///
    /// # Errors
    ///
    /// Returns [`FileProposalError::MalformedRequest`] when the operation was
    /// submitted with other input.
    fn recorded(&self, proposal: &FileContentProposal) -> Result<Option<Hash>, FileProposalError> {
        let runtime = self.host.runtime();
        let Some(submission) = runtime
            .occurrence_submission(self.head.worldline_id, operation_key(proposal.operation_id))
            .expect("the log holds the request of every submission")
        else {
            return Ok(None);
        };
        let input = runtime
            .witnessed_submission_envelope(&submission)
            .and_then(IngressEnvelope::occurrence)
            .expect("the occurrence that names the submission")
            .applied_digest();
        if input == request_digest(proposal) {
            Ok(Some(submission))
        } else {
            Err(FileProposalError::MalformedRequest(
                FileApertureError::OperationIdReused {
                    operation_id: proposal.operation_id,
                },
            ))
        }
    }

    /// The refusal Echo retained for `submission` when its admission policy
    /// refused it. `None` before the Tick whose pass applies the policy, and
    /// for a submission the policy admitted.
    pub(crate) fn admission_refusal(
        &self,
        submission: &Hash,
    ) -> Option<EchoOperationInvocationAdmissionErrorKind> {
        self.host
            .echo_operation_action_admission_obstruction_v1(submission)
    }

    /// The canonical bytes of the invocation in the envelope Echo witnessed
    /// for `submission`, as the runtime returns them. `None` when the
    /// runtime holds no envelope for it.
    pub(crate) fn retained_invocation(&self, submission: &Hash) -> Option<Vec<u8>> {
        let envelope = self
            .host
            .runtime()
            .witnessed_submission_envelope(submission)?;
        let IngressPayload::LocalIntent { intent_bytes, .. } = envelope.payload();
        Some(intent_bytes.clone())
    }

    /// Everything Echo retained as the outcome of `submission`, as Echo
    /// prints it.
    pub(crate) fn retained_text(&self, submission: &Hash) -> String {
        format!(
            "{:?}",
            self.host.echo_operation_action_outcome_v1(submission)
        )
    }

    /// What Echo retained for `submission`, read after the Tick that settled
    /// it.
    ///
    /// # Panics
    ///
    /// Panics when Echo retained neither a refusal nor an outcome, or
    /// retained an outcome no test here produces. The contract reports the
    /// first as an error. This witness does not claim that mapping, because
    /// nothing here exercises it. Panics too when Echo retained an outcome
    /// beside a refusal at admission: a refused Action is never evaluated.
    pub(crate) fn outcome(&self, submission: &Hash) -> Retained {
        if let Some(kind) = self.admission_refusal(submission) {
            assert!(
                self.host
                    .echo_operation_action_outcome_v1(submission)
                    .is_none(),
                "Echo evaluated an Action its admission policy refused"
            );
            return Retained::RefusedAtAdmission(kind);
        }
        match self.host.echo_operation_action_outcome_v1(submission) {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                assert_eq!(
                    receipt.terminal_posture(),
                    EchoOperationTerminalPostureV1::Committed
                );
                Retained::Committed(Evidence {
                    submission: *submission,
                    commit_id: receipt.commit_id(),
                    state_root_before: receipt.state_root_before(),
                    state_root_after: receipt.state_root_after(),
                    origin_tick: receipt.evaluation_basis().worldline_tick().as_u64(),
                    tick_after: receipt.worldline_tick_after().as_u64(),
                })
            }
            Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) => {
                Retained::Obstructed(obstruction.kind())
            }
            Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(_)) => {
                Retained::RejectedFootprintConflict
            }
            Some(other) => panic!("an outcome this witness does not map: {other:?}"),
            None => panic!("no outcome was retained for a submission that had its Tick"),
        }
    }

    /// What a receipt says the runtime retained for `submission`, read after
    /// the Tick that settled it. Each identifier is one Echo reported. One
    /// that Echo did not report says so.
    fn runtime_evidence(&self, submission: &Hash) -> FileRuntimeEvidence {
        let not_reported = FileRuntimeEvidence {
            submission: FileEvidence::Available(FileSubmissionId::from_bytes(*submission)),
            ..FileRuntimeEvidence::unavailable(FileEvidenceGap::NotReported)
        };
        if self.admission_refusal(submission).is_some() {
            // Echo refused the Action before evaluating it, so no Tick
            // settled it. With a log, Echo keeps a durable record of the
            // refusal. The host is given the kind of the refusal and no
            // name for that record, so the reference is not reported.
            return FileRuntimeEvidence {
                submission: not_reported.submission,
                reference: not_reported.reference,
                ..FileRuntimeEvidence::unavailable(FileEvidenceGap::Refused)
            };
        }
        let decided = match self.host.echo_operation_action_outcome_v1(submission) {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                let root = |root| FileEvidence::Available(FileStateRoot::from_bytes(root));
                let tick = receipt.worldline_tick_after().as_u64();
                return FileRuntimeEvidence {
                    reference: FileEvidence::Available(FileEvidenceRef::from_bytes(
                        receipt.digest(),
                    )),
                    submission: not_reported.submission,
                    commit: FileEvidence::Available(FileCommitId::from_bytes(receipt.commit_id())),
                    state_root_before: root(receipt.state_root_before()),
                    state_root_after: root(receipt.state_root_after()),
                    tick: FileEvidence::Available(FileSettlementTick::from_u64(tick)),
                };
            }
            Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) => {
                obstruction.decision_coordinate()
            }
            Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) => {
                conflict.decision_coordinate()
            }
            _ => None,
        };
        // Echo records a refusal it evaluated in the Tick that decided it.
        // The record names that Tick's receipt and commit, and not its state
        // roots.
        decided.map_or(not_reported, |at| FileRuntimeEvidence {
            reference: FileEvidence::Available(FileEvidenceRef::from_bytes(
                at.tick_receipt_digest(),
            )),
            commit: FileEvidence::Available(FileCommitId::from_bytes(at.commit_id())),
            tick: FileEvidence::Available(FileSettlementTick::from_u64(
                at.worldline_tick_after().as_u64(),
            )),
            ..not_reported
        })
    }

    /// The contract's `propose_content`: submits `proposal`, runs one Tick,
    /// and answers in the contract's decision type, with what the runtime
    /// retained beside it.
    ///
    /// An operation the log holds is answered with what Echo retained for
    /// it, whatever this host knows of its token. Its site must still be one
    /// the mount holds.
    ///
    /// For any other, the binding decides two things without the runtime,
    /// and submits nothing for either: a site the mount does not hold is
    /// unresolved, and a token it retained no read under is unknown. It
    /// answers both before the runtime sees the request's capability, and
    /// keeps no record of either answer. Everything else is the
    /// runtime's decision, translated: a changed basis or a failed
    /// precondition is a stale basis, a footprint rejection is a footprint
    /// conflict, and an authority grant the admission policy did not admit
    /// is a policy denial.
    ///
    /// The Tick is one scheduler pass. It applies the admission policy to
    /// this submission, and it settles every other submission still pending
    /// on the host. A request refused at admission is not evaluated and does
    /// not advance the worldline.
    ///
    /// # Panics
    ///
    /// Panics on an obstruction kind, or a refusal at admission, that no
    /// test here produces. Mapping every kind belongs to the Echo-owned
    /// binding, not to this witness. Panics too when the proposal got no
    /// decision, which [`RuntimeFileAperture::try_propose_content`] reports
    /// as an error.
    pub(crate) fn propose_content(&mut self, proposal: &FileContentProposal) -> Answer {
        self.try_propose_content(proposal)
            .unwrap_or_else(|error| panic!("a decision, got {error}"))
    }

    /// [`RuntimeFileAperture::propose_content`], for a proposal that may get
    /// no decision.
    ///
    /// The contract version is read before anything else in the proposal.
    /// This binding supports the current one and no other. The operation ID
    /// is read next. That makes four things the binding answers itself: a
    /// version, a reused ID, a site and a token.
    ///
    /// # Errors
    ///
    /// Returns [`FileProposalError::MalformedRequest`] when the proposal
    /// names a contract version this binding does not support, or an
    /// operation that was submitted with other input. Nothing is submitted
    /// for it.
    pub(crate) fn try_propose_content(
        &mut self,
        proposal: &FileContentProposal,
    ) -> Result<Answer, FileProposalError> {
        if proposal.contract_version != FileContractVersion::CURRENT {
            return Err(FileProposalError::MalformedRequest(
                FileApertureError::UnsupportedContractVersion {
                    version: proposal.contract_version,
                },
            ));
        }
        let recorded = self.recorded(proposal)?;
        Ok(self.decide(proposal, recorded))
    }

    /// Answers `proposal`. `recorded` is its submission when the log already
    /// holds one.
    fn decide(&mut self, proposal: &FileContentProposal, recorded: Option<Hash>) -> Answer {
        let site_id = proposal.site_id;
        let answer = |decision, settled_revision, runtime, retained| Answer {
            receipt: FileContentIntentReceipt {
                operation_id: proposal.operation_id,
                site_id,
                previous_basis: proposal.basis,
                input_digest: FileContentDigest::for_bytes(&proposal.bytes),
                decision,
                // The binding knows the coordinate the basis was read at.
                // Echo does not tell it which commit last wrote the site
                // before that read, so it has no name for that revision.
                prior_revision: FileEvidence::Unavailable(FileEvidenceGap::NotReported),
                settled_revision,
                runtime,
            },
            retained,
        };
        let refused = FileEvidence::Unavailable(FileEvidenceGap::Refused);
        let unsubmitted = FileRuntimeEvidence::unavailable(FileEvidenceGap::NotSubmitted);
        let obstructed = |reason| FileContentDecision::Obstructed { reason };

        if self.node(site_id).is_err() {
            let decision = obstructed(FileObstructionReason::UnresolvedSite);
            return answer(decision, refused, unsubmitted, None);
        }
        let Some(submission) = recorded.or_else(|| self.submit(proposal)) else {
            let decision = obstructed(FileObstructionReason::UnknownBasis);
            return answer(decision, refused, unsubmitted, None);
        };
        self.tick();
        let retained = self.outcome(&submission);
        let runtime = self.runtime_evidence(&submission);
        let unchanged_since = self.unchanged_since(&submission, proposal);
        let settled_revision = match (retained, self.resolve(site_id)) {
            // Nothing wrote the site, so its revision is the prior one,
            // which Echo does not name.
            (Retained::Committed(_), _) if unchanged_since.is_some() => {
                FileEvidence::Unavailable(FileEvidenceGap::NotReported)
            }
            (Retained::Committed(evidence), Ok(causal_site)) => {
                FileEvidence::Available(revision(causal_site, &evidence.commit_id))
            }
            _ => refused,
        };
        let decision = match retained {
            Retained::RefusedAtAdmission(
                EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch,
            ) => obstructed(FileObstructionReason::PolicyDenied),
            Retained::RefusedAtAdmission(kind) => {
                panic!("a refusal at admission this witness maps no contract reason to: {kind:?}")
            }
            Retained::Committed(evidence) => {
                // A read made now retains the origin of the token of a
                // commit when the site is still where the commit left it.
                // The decision does not use that read: on a retry the site
                // may hold what another writer saved since. An unchanged
                // save has the token of its writer's own read. A token this
                // host retained no read under is unknown to it, and a save
                // on it is refused.
                //
                // The operation has one input, so the commit wrote the bytes
                // proposed here, or found them there.
                let now = self.projection(site_id).expect("projection");
                let causal_site = now.reading.causal_site;
                let bytes = proposal.bytes.clone();
                match unchanged_since {
                    Some(read) => FileContentDecision::Unchanged {
                        projection: reading_at(site_id, causal_site, read, bytes),
                    },
                    None => FileContentDecision::Committed {
                        projection: reading_at(
                            site_id,
                            causal_site,
                            Point::after(&evidence),
                            bytes,
                        ),
                    },
                }
            }
            Retained::Obstructed(
                EchoOperationObstructionKindV1::BasisChanged
                | EchoOperationObstructionKindV1::PreconditionMismatch,
            ) => obstructed(FileObstructionReason::StaleBasis),
            Retained::RejectedFootprintConflict => {
                obstructed(FileObstructionReason::FootprintConflict)
            }
            Retained::Obstructed(kind) => {
                panic!("an obstruction this witness maps no contract reason to: {kind:?}")
            }
        };
        answer(decision, settled_revision, runtime, Some(retained))
    }

    /// The point the proposal's basis was read at, when the read found the
    /// bytes it proposes. A commit of such a proposal wrote nothing: the
    /// runtime validated that the site was not written since that read. Both
    /// are in the request Echo retained, so this needs no read of this host.
    fn unchanged_since(&self, submission: &Hash, proposal: &FileContentProposal) -> Option<Point> {
        let request = self.retained_invocation(submission).expect("a request");
        let request = EchoOperationInvocation::from_canonical_bytes(&request).expect("it decodes");
        let read = request.evaluation_basis();
        let of_these_bytes = echo_operation_anchored_node_application_basis_v1(
            request.anchor_node().expect("an anchored operation"),
            content_type(),
            &proposal.bytes,
        );
        (read.application_basis() == of_these_bytes).then(|| Point::of_read(&read))
    }

    pub(crate) fn committed(
        &mut self,
        site: FileSiteId,
        basis: FileBasisToken,
        bytes: &[u8],
    ) -> Evidence {
        let answer = self.propose_content(&proposal(site, basis, bytes));
        answer
            .evidence()
            .unwrap_or_else(|| panic!("a commit, got {answer:?}"))
    }

    pub(crate) fn bytes(&mut self, site: FileSiteId) -> Vec<u8> {
        self.projection(site).expect("projection").bytes
    }
}

/// The session these tests number their operations in. The runtime binding
/// does not know sessions: it neither issues this one nor asks who did.
const SESSION: FileSessionId = FileSessionId::from_parts(
    FileSessionAuthority::UNBOUND,
    FileApertureIncarnation::from_bytes([0x1A; 16]),
    0,
);

/// An in-memory reference in [`scope`] with [`SESSION`] open. The tests of
/// one process share one sequence of operation numbers, so each reference
/// sees numbers far apart, and its window is as wide as it can be.
pub(crate) fn new_reference() -> InMemoryFileAperture {
    let limits = FileSessionLimits {
        window: NonZeroU64::MAX,
        ..FileSessionLimits::DEFAULT
    };
    let mut reference =
        InMemoryFileAperture::with_session_limits(scope(), SESSION.incarnation(), limits);
    assert_eq!(reference.open_session(), Ok(SESSION));
    reference.confirm_session(SESSION).expect("a session");
    reference
}

/// Issues an operation ID no other proposal in this test process has.
///
/// The in-memory reference and the runtime binding both recognize a retry by
/// this ID.
fn next_operation_id() -> FileOperationId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    FileOperationId::new(SESSION, NonZeroU64::new(number).expect("a number"))
}

/// Operation `number` of a second session, for a test that names the same
/// operation in more than one mount.
pub(crate) fn rival_operation(number: u64) -> FileOperationId {
    let session =
        FileSessionId::from_parts(FileSessionAuthority::UNBOUND, SESSION.incarnation(), 1);
    FileOperationId::new(session, NonZeroU64::new(number).expect("a number"))
}

/// The capability every proposal here is made under. The host's admission
/// policy is installed with [`authority_grant`] of it.
fn granted() -> FileCapabilityRef {
    FileCapabilityRef::from_bytes(digest(CAPABILITY))
}

/// A capability the host's admission policy was not installed with.
pub(crate) fn ungranted() -> FileCapabilityRef {
    FileCapabilityRef::from_bytes([0x5E; 32])
}

/// A proposal under an operation ID of its own and the granted capability.
/// Two calls with equal arguments are two operations.
pub(crate) fn proposal(
    site: FileSiteId,
    basis: FileBasisToken,
    bytes: &[u8],
) -> FileContentProposal {
    FileContentProposal::new(next_operation_id(), granted(), site, basis, bytes)
        .expect("a proposal")
}

/// A fresh, uniquely named WAL directory under the test target directory.
/// Nothing removes it; `cargo clean` does.
pub(crate) fn wal_dir(label: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    for ordinal in 0_u64.. {
        let path = root.join(format!(
            "file-host-wal-{label}-{}-{ordinal}",
            std::process::id()
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => panic!("the WAL directory is creatable: {error}"),
        }
    }
    unreachable!("some ordinal is free")
}

/// Whether any file under the WAL directory `dir` contains `needle`.
pub(crate) fn log_holds(dir: &Path, needle: &[u8]) -> bool {
    let entries = std::fs::read_dir(dir).expect("the WAL directory is readable");
    entries.into_iter().any(|entry| {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            return log_holds(&path, needle);
        }
        let bytes = std::fs::read(&path).expect("a WAL file is readable");
        bytes.windows(needle.len()).any(|window| window == needle)
    })
}

pub(crate) const README: &str = "/README.md";
pub(crate) const MAIN: &str = "/src/main.rs";
pub(crate) const NOTES: &str = "/notes.txt";

/// The bytes every mount and the reference start `README` with.
pub(crate) const README_AT_GENESIS: &[u8] = b"# warp drive\n";

/// A three-file mount on an in-memory log.
pub(crate) fn mount() -> RuntimeFileAperture {
    RuntimeFileAperture::open(
        &[
            (README, README_AT_GENESIS),
            (MAIN, b"fn main() {}\n"),
            (NOTES, b"notes\n"),
        ],
        None,
    )
}

/// The in-memory reference holding `README` with the same site id, bound in
/// the mount's scope to the causal site [`mount`] binds it to: the one held
/// on the node of its first file.
pub(crate) fn reference() -> (InMemoryFileAperture, FileSiteId, FileBasisToken) {
    let mut reference = new_reference();
    let identity = HostFileIdentity::new(
        README,
        Some(format!("echo.file-host.mount:{README}").into_bytes()),
    )
    .expect("identity");
    reference
        .declare_binding(FileSiteBinding {
            scope: scope(),
            host_site: identity.site_id().expect("a host file site"),
            causal_site: causal_site(file_node(0)),
        })
        .expect("a binding in the reference's own scope");
    let imported = reference
        .observe(HostFileSnapshot::new(identity, README_AT_GENESIS.to_vec()).expect("snapshot"))
        .expect("observation");
    assert_eq!(imported.site_id, site(README), "both name the same site");
    (reference, imported.site_id, imported.projection.basis)
}
