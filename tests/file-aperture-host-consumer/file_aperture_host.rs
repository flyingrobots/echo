// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Binds the file-aperture contract to a trusted runtime, as a consumer.
//!
//! `echo-file-aperture` states a contract (a file site, a basis token, a
//! content proposal, a stale-basis refusal) and ships an in-memory reference
//! that nothing else in Echo calls. This package asks whether a real runtime
//! can stand behind the same contract with `trusted_runtime` alone, and where
//! the two differ (echo#719's fourth question, echo#447).
//!
//! The binding here keeps several file sites as typed atoms in one worldline.
//! A projection returns the bytes with a basis token, and remembers the
//! evaluation basis Echo named at that read. A proposal is Echo's fixed
//! `AnchoredNodeAttachmentCompareAndSet` Action submitted on that remembered
//! basis, so the runtime decides whether the site moved since the read. The
//! binding compares nothing itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use echo_file_aperture::{
    ContentAdmissionPosture, FileApertureError, FileBasisToken, FileContentDigest,
    FileContentIntentReceipt, FileContentProjection, FileContentProposal, FileSiteId,
    FileSiteIdentityPosture, HostFileIdentity, HostFileSnapshot, InMemoryFileAperture,
};
use warp_core::{
    echo_operation_action_envelope_v1, echo_operation_anchored_node_application_basis_v1,
    echo_operation_atom_value_digest_v1, echo_operation_package_id_v1,
    echo_operation_target_profile_identity_v1, make_edge_id, make_head_id, make_node_id,
    make_type_id, make_warp_id, AtomPayload, AttachmentValue, EchoOperationActionOutcomeV1,
    EchoOperationAdmissionPolicy, EchoOperationBudgetV1, EchoOperationEvaluationBasisV1,
    EchoOperationInvocation, EchoOperationInvocationAdmissionPolicy,
    EchoOperationObstructionKindV1, EchoOperationProgram, EchoOperationSemanticClosure,
    EchoOperationTerminalPostureV1, EdgeRecord, EngineBuilder, ExecutableOperationPackage,
    GraphStore, Hash, InboxPolicy, IngressTarget, InstalledEchoOperation, NodeId, NodeKey,
    NodeRecord, PlaybackMode, TrustedRuntimeHost, TrustedRuntimeWalConfig, TypeId, WorldlineId,
    WorldlineRuntime, WorldlineState, WriterHead, WriterHeadKey,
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
const AUTHORITY_GRANT: &str = "echo.file-host.authority-grant";
const BASIS_DOMAIN: &[u8] = b"echo.file-host.basis.v0";
const STEPS: u64 = 16;

/// The largest content one site holds: well above the 64 KiB input ceiling
/// of an authored effect package.
const MAX_FILE_BYTES: usize = 1024 * 1024;

fn digest(label: &str) -> Hash {
    *blake3::hash(label.as_bytes()).as_bytes()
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
fn site(path: &str) -> FileSiteId {
    FileSiteId::from_platform_identity(format!("echo.file-host.mount:{path}").as_bytes())
        .expect("a non-empty platform identity")
}

/// The causal focus a site is bound to. The binding is a stated derivation,
/// not an identity: a site id stays host-aperture evidence.
fn focus(site: FileSiteId) -> NodeKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-host.focus.v0");
    hasher.update(site.as_bytes());
    NodeKey {
        warp_id: make_warp_id(WARP),
        local_id: NodeId(*hasher.finalize().as_bytes()),
    }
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
/// node, and each file's bytes as that node's typed atom.
fn genesis(files: &[(&str, &[u8])]) -> (GraphStore, NodeId, BTreeMap<FileSiteId, NodeKey>) {
    let root = make_node_id(ROOT);
    let mut store = GraphStore::new(make_warp_id(WARP));
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id(ROOT_TYPE),
        },
    );
    let mut sites = BTreeMap::new();
    for (path, bytes) in files {
        let site = site(path);
        let node = focus(site);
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
        sites.insert(site, node);
    }
    (store, root, sites)
}

/// What the runtime retained about one read: the basis Echo named and the
/// digest of the atom it then held.
#[derive(Clone, Copy, Debug)]
struct Origin {
    site: FileSiteId,
    basis: EchoOperationEvaluationBasisV1,
    atom_digest: Hash,
}

/// The receipt facts that bind a committed proposal to Echo's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Evidence {
    submission: Hash,
    commit_id: Hash,
    state_root_before: Hash,
    state_root_after: Hash,
    origin_tick: u64,
    tick_after: u64,
}

/// What Echo decided for one proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Decided {
    Committed(Evidence),
    Obstructed(EchoOperationObstructionKindV1),
    /// An earlier Action in the same Tick wrote the same site.
    RejectedFootprintConflict,
    /// The basis token names no read of this site that this host retained.
    UnknownBasis,
    /// Echo refused the Action before any Tick, or reported another outcome.
    Other(String),
}

/// File sites held as typed atoms in one worldline of a trusted runtime.
struct RuntimeFileAperture {
    host: TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: InstalledEchoOperation,
    sites: BTreeMap<FileSiteId, NodeKey>,
    origins: BTreeMap<FileBasisToken, Origin>,
}

impl RuntimeFileAperture {
    /// Builds the genesis worldline holding `files`, opens the WAL (in
    /// memory, or on `wal`), and installs the replace-content operation.
    fn try_open(files: &[(&str, &[u8])], wal: Option<&Path>) -> Result<Self, String> {
        let (store, root, sites) = genesis(files);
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
                digest(AUTHORITY_GRANT),
                budget(),
            ),
        );
        Ok(Self {
            host,
            head,
            installed,
            sites,
            origins: BTreeMap::new(),
        })
    }

    fn open(files: &[(&str, &[u8])], wal: Option<&Path>) -> Self {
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

    /// The contract's `projection`: the bytes Echo holds for `site`, with a
    /// basis token naming this read. The read's evaluation basis is retained
    /// under the token.
    fn projection(&mut self, site: FileSiteId) -> Result<FileContentProjection, FileApertureError> {
        let node = *self
            .sites
            .get(&site)
            .ok_or(FileApertureError::UnknownFileSite { site_id: site })?;
        let bytes = self.atom(node);
        let basis = self
            .host
            .echo_operation_evaluation_basis_v1(
                self.head,
                echo_operation_anchored_node_application_basis_v1(node, content_type(), &bytes),
            )
            .expect("evaluation basis");
        let atom_digest = echo_operation_atom_value_digest_v1(content_type(), &bytes);
        let mut hasher = blake3::Hasher::new();
        hasher.update(BASIS_DOMAIN);
        hasher.update(site.as_bytes());
        hasher.update(&basis.worldline_tick().as_u64().to_le_bytes());
        hasher.update(&basis.commit_id());
        hasher.update(&basis.state_root());
        hasher.update(&atom_digest);
        let token = FileBasisToken::from_bytes(*hasher.finalize().as_bytes());
        self.origins.insert(
            token,
            Origin {
                site,
                basis,
                atom_digest,
            },
        );
        Ok(FileContentProjection {
            site_id: site,
            site_identity_posture: FileSiteIdentityPosture::PlatformStable,
            basis: token,
            content_digest: FileContentDigest::for_bytes(&bytes),
            byte_len: bytes.len() as u64,
            bytes,
        })
    }

    /// The worldline tick a fresh read of `site` is taken at.
    fn tick_now(&mut self, site: FileSiteId) -> u64 {
        let basis = self.projection(site).expect("projection").basis;
        self.origins[&basis].basis.worldline_tick().as_u64()
    }

    /// Submits `proposal` as one compare-and-set Action on the basis its
    /// token retained. Echo acknowledges after the acceptance is in the WAL.
    fn submit(&mut self, proposal: &FileContentProposal) -> Option<Hash> {
        let origin = self
            .origins
            .get(&proposal.basis)
            .copied()
            .filter(|origin| origin.site == proposal.site_id)?;
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            self.installed.package_id(),
            self.installed.operation_coordinate(),
            origin.basis,
            digest(AUTHORITY_GRANT),
            budget(),
            self.sites[&proposal.site_id],
            origin.atom_digest,
            proposal.bytes.clone(),
        )
        .to_canonical_bytes()
        .expect("invocation bytes");
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: self.head },
            invocation,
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

    /// Echo's retained outcome for `submission`.
    fn outcome(&self, submission: &Hash) -> Decided {
        if let Some(kind) = self
            .host
            .echo_operation_action_admission_obstruction_v1(submission)
        {
            return Decided::Other(format!("refused before the Tick: {kind:?}"));
        }
        match self.host.echo_operation_action_outcome_v1(submission) {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                assert_eq!(
                    receipt.terminal_posture(),
                    EchoOperationTerminalPostureV1::Committed
                );
                Decided::Committed(Evidence {
                    submission: *submission,
                    commit_id: receipt.commit_id(),
                    state_root_before: receipt.state_root_before(),
                    state_root_after: receipt.state_root_after(),
                    origin_tick: receipt.evaluation_basis().worldline_tick().as_u64(),
                    tick_after: receipt.worldline_tick_after().as_u64(),
                })
            }
            Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) => {
                Decided::Obstructed(obstruction.kind())
            }
            Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(_)) => {
                Decided::RejectedFootprintConflict
            }
            Some(other) => Decided::Other(format!("{other:?}")),
            None => Decided::Other("no outcome".to_owned()),
        }
    }

    /// Submits `proposal`, runs one Tick, and reports what Echo decided.
    fn decide(&mut self, proposal: &FileContentProposal) -> Decided {
        let Some(submission) = self.submit(proposal) else {
            return Decided::UnknownBasis;
        };
        self.host.tick_once().expect("the Tick runs");
        self.outcome(&submission)
    }

    /// The contract's `propose_content`, in the contract's own types. Echo's
    /// stale spellings all become `StaleBasis`, naming the held basis and the
    /// current one.
    fn propose_content(
        &mut self,
        proposal: &FileContentProposal,
    ) -> Result<(FileContentIntentReceipt, Evidence), FileApertureError> {
        let site_id = proposal.site_id;
        let previous_basis = proposal.basis;
        if !self.sites.contains_key(&site_id) {
            return Err(FileApertureError::UnknownFileSite { site_id });
        }
        match self.decide(proposal) {
            Decided::Committed(evidence) => Ok((
                FileContentIntentReceipt {
                    site_id,
                    posture: ContentAdmissionPosture::AdmittedChange,
                    previous_basis,
                    projection: self.projection(site_id)?,
                },
                evidence,
            )),
            Decided::UnknownBasis
            | Decided::RejectedFootprintConflict
            | Decided::Obstructed(
                EchoOperationObstructionKindV1::BasisChanged
                | EchoOperationObstructionKindV1::PreconditionMismatch,
            ) => Err(FileApertureError::StaleBasis {
                site_id,
                expected: self.projection(site_id)?.basis,
                actual: previous_basis,
            }),
            other => panic!("neither committed nor stale: {other:?}"),
        }
    }

    fn committed(&mut self, site: FileSiteId, basis: FileBasisToken, bytes: &[u8]) -> Evidence {
        match self.decide(&proposal(site, basis, bytes)) {
            Decided::Committed(evidence) => evidence,
            other => panic!("a commit, got {other:?}"),
        }
    }

    fn bytes(&mut self, site: FileSiteId) -> Vec<u8> {
        self.projection(site).expect("projection").bytes
    }
}

fn proposal(site: FileSiteId, basis: FileBasisToken, bytes: &[u8]) -> FileContentProposal {
    FileContentProposal::new(site, basis, bytes).expect("a proposal")
}

/// A fresh, uniquely named WAL directory under the test target directory.
/// Nothing removes it; `cargo clean` does.
fn wal_dir(label: &str) -> PathBuf {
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

const README: &str = "/README.md";
const MAIN: &str = "/src/main.rs";
const NOTES: &str = "/notes.txt";

fn mount() -> RuntimeFileAperture {
    RuntimeFileAperture::open(
        &[
            (README, b"# warp drive\n"),
            (MAIN, b"fn main() {}\n"),
            (NOTES, b"notes\n"),
        ],
        None,
    )
}

/// The in-memory reference holding `README` with the same site id.
fn reference() -> (InMemoryFileAperture, FileSiteId, FileBasisToken) {
    let mut reference = InMemoryFileAperture::default();
    let identity = HostFileIdentity::new(
        README,
        Some(format!("echo.file-host.mount:{README}").into_bytes()),
    )
    .expect("identity");
    let imported = reference
        .observe(HostFileSnapshot::new(identity, b"# warp drive\n".to_vec()).expect("snapshot"))
        .expect("observation");
    assert_eq!(imported.site_id, site(README), "both name the same site");
    (reference, imported.site_id, imported.projection.basis)
}

/// A save proposed on the basis its writer read commits through one real
/// Tick. The receipt names the commit, and the next read of the same
/// worldline returns the saved bytes at that commit.
#[test]
fn a_save_on_the_basis_it_read_commits_and_names_its_commit() {
    let mut aperture = mount();
    let readme = site(README);
    let before = aperture.projection(readme).expect("projection");
    assert_eq!(before.bytes, b"# warp drive\n");

    let (receipt, evidence) = aperture
        .propose_content(&proposal(readme, before.basis, b"# WARP DRIVE\n"))
        .expect("admitted");

    assert_eq!(receipt.posture, ContentAdmissionPosture::AdmittedChange);
    assert_eq!(receipt.previous_basis, before.basis);
    assert_eq!(receipt.projection.bytes, b"# WARP DRIVE\n");
    assert_ne!(receipt.projection.basis, before.basis);
    assert_ne!(evidence.state_root_after, evidence.state_root_before);

    // The read that follows is of the worldline the write committed to.
    let after = aperture.origins[&receipt.projection.basis].basis;
    assert_eq!(after.commit_id(), evidence.commit_id);
    assert_eq!(after.state_root(), evidence.state_root_after);
    assert_eq!(after.worldline_tick().as_u64(), evidence.tick_after);
}

/// Two writers read the same bytes. The second to save is refused by the
/// runtime, the site keeps the first writer's bytes, and the refusal names
/// both the basis held and the current one.
#[test]
fn a_save_on_a_basis_the_site_left_is_refused_and_nothing_changes() {
    let mut aperture = mount();
    let readme = site(README);
    let first = aperture.projection(readme).expect("projection");
    let second = aperture.projection(readme).expect("projection");

    aperture.committed(readme, first.basis, b"first\n");

    let late = proposal(readme, second.basis, b"second\n");
    assert_eq!(
        aperture.decide(&late),
        Decided::Obstructed(EchoOperationObstructionKindV1::BasisChanged),
        "the runtime, not this binding, decides the basis is stale"
    );
    let current = aperture.projection(readme).expect("projection");
    assert_eq!(current.bytes, b"first\n");
    assert_eq!(
        aperture.propose_content(&late).map(|(receipt, _)| receipt),
        Err(FileApertureError::StaleBasis {
            site_id: readme,
            expected: current.basis,
            actual: second.basis,
        })
    );
    assert_eq!(aperture.bytes(readme), b"first\n");
}

/// A site that changed and came back to the same bytes still refuses the
/// basis read before the change. Content equality is not basis validity, and
/// no comparison in this binding supplies the refusal.
#[test]
fn a_site_that_returned_to_the_same_bytes_still_refuses_the_older_basis() {
    let mut aperture = mount();
    let notes = site(NOTES);
    let original = aperture.projection(notes).expect("projection");

    aperture.committed(notes, original.basis, b"changed\n");
    let changed = aperture.projection(notes).expect("projection");
    aperture.committed(notes, changed.basis, b"notes\n");
    let restored = aperture.projection(notes).expect("projection");
    assert_eq!(restored.bytes, original.bytes);
    assert_eq!(restored.content_digest, original.content_digest);
    assert_ne!(restored.basis, original.basis);

    assert_eq!(
        aperture.decide(&proposal(notes, original.basis, b"late\n")),
        Decided::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
    assert_eq!(aperture.bytes(notes), b"notes\n");
}

/// A commit to one site does not make a basis for another site stale. The
/// reads here are taken at genesis and after history exists.
#[test]
fn a_save_commits_across_another_sites_commit() {
    let mut aperture = mount();
    let (readme, main, notes) = (site(README), site(MAIN), site(NOTES));

    // Both bases are read at genesis.
    let readme_at_genesis = aperture.projection(readme).expect("projection");
    let main_at_genesis = aperture.projection(main).expect("projection");
    let main_saved = aperture.committed(main, main_at_genesis.basis, b"fn main() { run() }\n");
    let across = aperture.committed(readme, readme_at_genesis.basis, b"# one\n");
    assert_eq!((main_saved.origin_tick, main_saved.tick_after), (0, 1));
    assert_eq!(
        (across.origin_tick, across.tick_after),
        (0, 2),
        "the receipt keeps the origin the bytes were read at"
    );

    // Both bases are read after two commits.
    let readme_later = aperture.projection(readme).expect("projection");
    let notes_later = aperture.projection(notes).expect("projection");
    aperture.committed(notes, notes_later.basis, b"more notes\n");
    let later = aperture.committed(readme, readme_later.basis, b"# two\n");
    assert_eq!((later.origin_tick, later.tick_after), (2, 4));

    assert_eq!(aperture.bytes(readme), b"# two\n");
    assert_eq!(aperture.bytes(main), b"fn main() { run() }\n");
    assert_eq!(aperture.bytes(notes), b"more notes\n");
}

/// A refusal is itself recorded history: it takes a Tick. It writes no site,
/// so it leaves every basis valid, on its own site and on others.
#[test]
fn a_refusal_takes_a_tick_and_moves_no_basis() {
    let mut aperture = mount();
    let (readme, notes) = (site(README), site(NOTES));
    let loser = aperture.projection(readme).expect("projection");
    let winner = aperture.projection(readme).expect("projection");
    aperture.committed(readme, winner.basis, b"won\n");

    let same_site = aperture.projection(readme).expect("projection");
    let other_site = aperture.projection(notes).expect("projection");
    let before = aperture.tick_now(readme);
    assert_eq!(
        aperture.decide(&proposal(readme, loser.basis, b"lost\n")),
        Decided::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
    assert_eq!(aperture.tick_now(readme), before + 1);

    aperture.committed(readme, same_site.basis, b"next\n");
    aperture.committed(notes, other_site.basis, b"more notes\n");
}

/// Saves to different sites submitted before one Tick commit together, in
/// one commit. A second save to the same site in that Tick is rejected as a
/// footprint conflict: a third way Echo says another writer was first.
#[test]
fn saves_to_two_sites_share_one_commit_and_a_same_site_rival_is_rejected() {
    let mut aperture = mount();
    let (readme, main) = (site(README), site(MAIN));
    let readme_read = aperture.projection(readme).expect("projection");
    let main_read = aperture.projection(main).expect("projection");

    let first = aperture
        .submit(&proposal(readme, readme_read.basis, b"first\n"))
        .expect("submitted");
    let other = aperture
        .submit(&proposal(main, main_read.basis, b"fn main() { run() }\n"))
        .expect("submitted");
    let rival = aperture
        .submit(&proposal(readme, readme_read.basis, b"rival\n"))
        .expect("submitted");
    aperture.host.tick_once().expect("the Tick runs");

    let (Decided::Committed(first), Decided::Committed(other)) =
        (aperture.outcome(&first), aperture.outcome(&other))
    else {
        panic!("both sites commit");
    };
    assert_eq!(
        first.commit_id, other.commit_id,
        "one commit holds both saves"
    );
    assert_eq!((first.tick_after, other.tick_after), (1, 1));
    assert_eq!(aperture.outcome(&rival), Decided::RejectedFootprintConflict);
    assert_eq!(aperture.bytes(readme), b"first\n");
    assert_eq!(aperture.bytes(main), b"fn main() { run() }\n");
}

/// A token this host never issued, or issued for another site, is refused
/// without a submission.
#[test]
fn a_basis_the_host_never_issued_is_refused_without_a_submission() {
    let mut aperture = mount();
    let (readme, main) = (site(README), site(MAIN));
    let main_basis = aperture.projection(main).expect("projection").basis;

    let forged = proposal(readme, FileBasisToken::from_bytes([7; 32]), b"x");
    assert_eq!(aperture.decide(&forged), Decided::UnknownBasis);
    let crossed = proposal(readme, main_basis, b"x");
    assert_eq!(aperture.decide(&crossed), Decided::UnknownBasis);
    assert_eq!(aperture.tick_now(readme), 0, "nothing was submitted");
    assert_eq!(aperture.bytes(readme), b"# warp drive\n");
}

/// Content above the 64 KiB input ceiling of an authored effect package
/// commits under the fixed operation.
#[test]
fn content_larger_than_the_authored_input_ceiling_commits() {
    let mut aperture = mount();
    let main = site(MAIN);
    let before = aperture.projection(main).expect("projection");
    let large: Vec<u8> = (0..300 * 1024_u32)
        .map(|index| u8::try_from(index % 251).expect("below 251"))
        .collect();

    aperture.committed(main, before.basis, &large);

    let after = aperture.projection(main).expect("projection");
    assert_eq!(after.byte_len, 300 * 1024);
    assert_eq!(after.content_digest, FileContentDigest::for_bytes(&large));
}

/// A fresh host on the same filesystem WAL holds the saved bytes, still
/// reports the outcome of the save, and keeps saving.
#[test]
fn a_fresh_host_on_the_same_wal_holds_the_saved_bytes_and_keeps_saving() {
    let dir = wal_dir("reopen");
    let files: [(&str, &[u8]); 2] = [(README, b"# warp drive\n"), (NOTES, b"notes\n")];
    let readme = site(README);

    let saved = {
        let mut aperture = RuntimeFileAperture::open(&files, Some(&dir));
        let before = aperture.projection(readme).expect("projection");
        aperture.committed(readme, before.basis, b"# saved before the restart\n")
    };

    let mut fresh = RuntimeFileAperture::open(&files, Some(&dir));
    assert_eq!(fresh.outcome(&saved.submission), Decided::Committed(saved));
    let recovered = fresh.projection(readme).expect("projection");
    assert_eq!(recovered.bytes, b"# saved before the restart\n");
    let recovered_at = fresh.origins[&recovered.basis].basis;
    assert_eq!(recovered_at.commit_id(), saved.commit_id);
    assert_eq!(recovered_at.state_root(), saved.state_root_after);

    let next = fresh.committed(readme, recovered.basis, b"# saved after the restart\n");
    assert_eq!(next.state_root_before, saved.state_root_after);
    assert_eq!(fresh.bytes(readme), b"# saved after the restart\n");
}

/// One live host owns a WAL directory. A second cannot open it, so two
/// processes share a worldline through its owner, never by opening the log
/// twice.
#[test]
fn a_second_live_host_cannot_open_the_same_wal() {
    let dir = wal_dir("lease");
    let files: [(&str, &[u8]); 1] = [(README, b"# warp drive\n")];
    let _owner = RuntimeFileAperture::open(&files, Some(&dir));

    let Err(refusal) = RuntimeFileAperture::try_open(&files, Some(&dir)).map(|second| second.head)
    else {
        panic!("a second live host opened the log");
    };
    assert!(
        refusal.contains("WriterEpochLeaseUnavailable"),
        "refused for the writer lease: {refusal}"
    );
}

/// The in-memory reference and the runtime binding give the same contract
/// answers for a fresh save and a stale one.
#[test]
fn the_reference_and_the_runtime_agree_on_a_fresh_and_a_stale_save() {
    let (mut reference, readme, reference_basis) = reference();
    let mut runtime = mount();
    let runtime_basis = runtime.projection(readme).expect("projection").basis;

    // A fresh save is admitted by both.
    let reference_receipt = reference
        .propose_content(proposal(readme, reference_basis, b"fresh\n"))
        .expect("admitted");
    let (runtime_receipt, _) = runtime
        .propose_content(&proposal(readme, runtime_basis, b"fresh\n"))
        .expect("admitted");
    assert_eq!(reference_receipt.posture, runtime_receipt.posture);
    assert_eq!(
        reference_receipt.projection.bytes,
        runtime_receipt.projection.bytes
    );
    assert_eq!(
        reference_receipt.projection.content_digest,
        runtime_receipt.projection.content_digest
    );

    // The basis each handed out first is now stale for both.
    assert_eq!(
        reference.propose_content(proposal(readme, reference_basis, b"stale\n")),
        Err(FileApertureError::StaleBasis {
            site_id: readme,
            expected: reference_receipt.projection.basis,
            actual: reference_basis,
        })
    );
    let runtime_refusal = runtime
        .propose_content(&proposal(readme, runtime_basis, b"stale\n"))
        .map(|(receipt, _)| receipt);
    assert!(matches!(
        runtime_refusal,
        Err(FileApertureError::StaleBasis { site_id, actual, .. })
            if site_id == readme && actual == runtime_basis
    ));
    assert_eq!(
        reference.projection(readme).expect("projection").bytes,
        b"fresh\n"
    );
    assert_eq!(runtime.bytes(readme), b"fresh\n");
}

/// The two differ on a proposal that changes nothing. The reference answers
/// `Unchanged` and keeps the basis. Echo commits it as a Tick whose state
/// root does not move, and counts it as a write: another reader's basis from
/// before it is then stale.
#[test]
fn the_reference_and_the_runtime_differ_on_a_proposal_that_changes_nothing() {
    let (mut reference, readme, reference_basis) = reference();
    let unchanged = reference
        .propose_content(proposal(readme, reference_basis, b"# warp drive\n"))
        .expect("admitted");
    assert_eq!(unchanged.posture, ContentAdmissionPosture::Unchanged);
    assert_eq!(unchanged.projection.basis, reference_basis);
    reference
        .propose_content(proposal(readme, reference_basis, b"edited\n"))
        .expect("the reference still accepts the basis");

    let mut runtime = mount();
    let writer = runtime.projection(readme).expect("projection");
    let another_reader = runtime.projection(readme).expect("projection");
    let evidence = runtime.committed(readme, writer.basis, b"# warp drive\n");
    assert_eq!(evidence.state_root_after, evidence.state_root_before);
    assert_eq!(evidence.tick_after, 1, "a Tick was committed all the same");
    assert_eq!(
        runtime.decide(&proposal(readme, another_reader.basis, b"edited\n")),
        Decided::Obstructed(EchoOperationObstructionKindV1::BasisChanged)
    );
}
