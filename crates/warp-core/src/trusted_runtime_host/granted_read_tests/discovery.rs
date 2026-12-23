// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Discovery under a grant: who is told whether a node is there, what
//! everybody else can observe, and what a creation can be made on.

use super::*;
use crate::{
    echo_operation_anchored_node_absent_application_basis_v1, EchoOperationEvaluationBasisV1,
};

const NOTHING: &[EchoBoundedReadCapabilityV1] = &[];
const DISCOVER: &[EchoBoundedReadCapabilityV1] = &[EchoBoundedReadCapabilityV1::Discover];
const BOTH: &[EchoBoundedReadCapabilityV1] = &[
    EchoBoundedReadCapabilityV1::Discover,
    EchoBoundedReadCapabilityV1::ReadAtoms,
];
const COMBINATIONS: [&[EchoBoundedReadCapabilityV1]; 4] = [NOTHING, DISCOVER, READ, BOTH];

fn present() -> GrantedNodePresence {
    GrantedNodePresence::Present {
        node_type: make_type_id("node"),
    }
}

/// A host whose grant holds `capabilities` for what [`listing`] lists.
fn holding(capabilities: &[EchoBoundedReadCapabilityV1]) -> (TrustedRuntimeHost, Hash) {
    let mut host = host();
    let grant = install(&mut host, grant(capabilities, listing()));
    (host, grant)
}

/// All a caller can observe of a denied discovery.
fn withheld(answer: Result<GrantedNodeDiscovery, GrantedDiscoveryError>) -> (String, String) {
    let error = answer.expect_err("the discovery is denied");
    assert!(matches!(error, GrantedDiscoveryError::Denied), "{error:?}");
    assert!(error.source().is_none());
    (format!("{error:?}"), error.to_string())
}

fn root_hashes(host: &TrustedRuntimeHost) -> usize {
    let frontier = host.runtime().worldlines().get(&head().worldline_id);
    frontier
        .unwrap()
        .state()
        .state_root_computation_count_for_test()
}

#[test]
fn a_grant_without_capabilities_reads_nothing_and_discovers_nothing() {
    let (host, grant) = holding(NOTHING);
    for label in ["file", "bare", "over", "absent", "unlisted", "never"] {
        withheld(host.discover_node_under_grant(&grant, head(), node(label)));
        denial(host.read_atom_under_grant(&grant, head(), node(label)));
    }
}

#[test]
fn discover_alone_tells_presence_and_absence_and_gives_no_content() {
    let (host, grant) = holding(DISCOVER);
    let there = host
        .discover_node_under_grant(&grant, head(), node("file"))
        .unwrap();
    assert_eq!(there.presence, present());
    assert_eq!(there.authority_grant_identity, grant);

    let absent = host
        .discover_node_under_grant(&grant, head(), node("absent"))
        .unwrap();
    let creation_basis = host
        .echo_operation_evaluation_basis_v1(
            head(),
            echo_operation_anchored_node_absent_application_basis_v1(node("absent")),
        )
        .unwrap();
    assert_eq!(
        absent.presence,
        GrantedNodePresence::Absent { creation_basis }
    );
    assert_eq!(absent.authority_grant_identity, grant);

    for label in ["file", "absent", "over", "bare"] {
        denial(host.read_atom_under_grant(&grant, head(), node(label)));
    }
}

/// Discovery is no way around the authority to read: nodes that differ only
/// in what they hold get one answer.
#[test]
fn a_present_node_is_told_without_a_trace_of_what_it_holds() {
    let (host, grant) = holding(DISCOVER);
    let mut answers = Vec::new();
    for label in ["file", "bare", "portal", "full", "over"] {
        let answer = host
            .discover_node_under_grant(&grant, head(), node(label))
            .unwrap();
        answers.push((label, format!("{answer:?}"), answer));
    }
    for (label, printed, answer) in &answers {
        assert_eq!(answer, &answers[0].2, "{label}");
        assert_eq!(printed, &answers[0].1, "{label}");
    }
}

#[test]
fn read_atoms_alone_reads_content_and_tells_of_no_absence() {
    let (host, grant) = holding(READ);
    host.read_atom_under_grant(&grant, head(), node("file"))
        .unwrap();
    let unlisted = denial(host.read_atom_under_grant(&grant, head(), node("unlisted")));
    let absent = denial(host.read_atom_under_grant(&grant, head(), node("absent")));
    assert_eq!(absent, unlisted);
    let discovered = withheld(host.discover_node_under_grant(&grant, head(), node("file")));
    let not_there = withheld(host.discover_node_under_grant(&grant, head(), node("absent")));
    assert_eq!(discovered, not_there);
}

/// The read of an absent node stays the denial it was. The absence is told
/// by the discovery.
#[test]
fn both_labels_give_what_each_gives() {
    let (host, grant) = holding(BOTH);
    let (reading, read_grant) = holding(READ);
    let mut read = host
        .read_atom_under_grant(&grant, head(), node("file"))
        .unwrap();
    assert_eq!(read.authority_grant_identity, grant);
    read.authority_grant_identity = read_grant;
    let alone = reading
        .read_atom_under_grant(&read_grant, head(), node("file"))
        .unwrap();
    assert_eq!(read, alone, "the second label changes nothing in a read");
    denial(host.read_atom_under_grant(&grant, head(), node("absent")));

    let (discovering, discover_grant) = holding(DISCOVER);
    for label in ["file", "absent"] {
        let both = host
            .discover_node_under_grant(&grant, head(), node(label))
            .unwrap();
        let alone = discovering
            .discover_node_under_grant(&discover_grant, head(), node(label))
            .unwrap();
        assert_eq!(both.presence, alone.presence, "{label}");
    }
}

/// Neither the labels, nor whether the node is there, nor whether the runtime
/// could have answered at all can be told from a denial. No state is looked
/// at for one, so none is looked at longer for a node that is there.
#[test]
fn outside_the_grant_there_is_one_denial_under_every_combination() {
    let mut discoveries = Vec::new();
    let mut reads = Vec::new();
    for capabilities in COMBINATIONS {
        let (host, listed) = holding(capabilities);
        let before = (resolutions(&host), root_hashes(&host));
        let mut ask = |grant: &Hash, head, label: &str| {
            let asked = format!("{capabilities:?} {label}");
            let discovery = host.discover_node_under_grant(grant, head, node(label));
            discoveries.push((asked.clone(), withheld(discovery)));
            let read = host.read_atom_under_grant(grant, head, node(label));
            reads.push((asked, denial(read)));
        };
        for head in [head(), unknown_head()] {
            for label in ["unlisted", "never"] {
                ask(&listed, head, label);
            }
            for label in ["file", "absent", "unlisted", "never"] {
                ask(&[8; 32], head, label);
            }
        }
        assert_eq!((resolutions(&host), root_hashes(&host)), before);
    }
    for (asked, answer) in &discoveries {
        assert_eq!(answer, &discoveries[0].1, "discovering {asked}");
    }
    for (asked, answer) in &reads {
        assert_eq!(answer, &reads[0].1, "reading {asked}");
    }
}

/// Inside the grant too, a caller without `Discover` cannot tell the two
/// apart, and cannot tell that the grant covers the node.
#[test]
fn without_discover_a_covered_node_gets_the_denial_of_one_that_is_not_covered() {
    for capabilities in [NOTHING, READ] {
        let (host, grant) = holding(capabilities);
        let before = (resolutions(&host), root_hashes(&host));
        let outside = withheld(host.discover_node_under_grant(&grant, head(), node("unlisted")));
        for head in [head(), unknown_head()] {
            for label in ["file", "absent", "orphan"] {
                let answer = host.discover_node_under_grant(&grant, head, node(label));
                assert_eq!(withheld(answer), outside, "{capabilities:?} {label}");
            }
        }
        assert_eq!((resolutions(&host), root_hashes(&host)), before);
    }
}

#[test]
fn a_whole_worldline_grant_discovers_on_that_worldline_and_no_other() {
    let whole = |worldline_id| EchoBoundedReadAuthorizationV1::WholeWorldline { worldline_id };
    let mut host = host();
    let here = install(&mut host, grant(DISCOVER, whole(head().worldline_id)));
    for (label, is_there) in [("unlisted", true), ("never", false)] {
        let found = host
            .discover_node_under_grant(&here, head(), node(label))
            .unwrap();
        assert_eq!(found.presence == present(), is_there, "{label}");
    }
    let elsewhere = WorldlineId::from_bytes([2; 32]);
    let elsewhere = install(&mut host, grant(DISCOVER, whole(elsewhere)));
    withheld(host.discover_node_under_grant(&elsewhere, head(), node("unlisted")));
    withheld(host.discover_node_under_grant(&elsewhere, head(), node("never")));
    // The grant that was replaced gives nothing any more.
    withheld(host.discover_node_under_grant(&here, head(), node("unlisted")));
}

/// The same work is done for a node that is there and for one that is not,
/// and a failure of the runtime does not depend on it.
#[test]
fn an_authorized_discovery_costs_and_fails_the_same_for_present_and_absent() {
    let (host, grant) = holding(DISCOVER);
    let mut failures = Vec::new();
    for label in ["file", "absent", "over", "orphan"] {
        let before = (resolutions(&host), root_hashes(&host));
        host.discover_node_under_grant(&grant, head(), node(label))
            .unwrap();
        let after = (resolutions(&host), root_hashes(&host));
        assert_eq!(after, (before.0 + 1, before.1 + 1), "{label}");

        let error = host
            .discover_node_under_grant(&grant, unknown_head(), node(label))
            .unwrap_err();
        assert!(
            matches!(&error, GrantedDiscoveryError::Runtime(error)
                if matches!(**error, RuntimeError::UnknownHead(_))),
            "{error:?}"
        );
        let source = error.source().expect("what failed").to_string();
        failures.push((format!("{error:?}"), error.to_string(), source));
    }
    assert!(failures.iter().all(|failure| failure == &failures[0]));
}

impl Operating {
    fn discover(&self, head: WriterHeadKey, node: NodeKey) -> GrantedNodePresence {
        self.host
            .discover_node_under_grant(&self.grant, head, node)
            .unwrap()
            .presence
    }

    fn absence(&self, head: WriterHeadKey, node: NodeKey) -> EchoOperationEvaluationBasisV1 {
        match self.discover(head, node) {
            GrantedNodePresence::Absent { creation_basis } => creation_basis,
            found @ GrantedNodePresence::Present { .. } => panic!("{found:?}"),
        }
    }

    fn submit_creation(
        &mut self,
        node: NodeKey,
        basis: EchoOperationEvaluationBasisV1,
        bytes: &[u8],
    ) -> Hash {
        let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
            self.creation.package_id(),
            self.creation.operation_coordinate(),
            basis,
            self.grant,
            operation_budget(),
            node,
            bytes.to_vec(),
        )
        .to_canonical_bytes()
        .unwrap();
        self.submit_invocation(head(), invocation)
    }

    /// Creates `node` on `basis`, settled by one Tick. `None` when it
    /// committed.
    fn create(
        &mut self,
        node: NodeKey,
        basis: EchoOperationEvaluationBasisV1,
        bytes: &[u8],
    ) -> Option<EchoOperationObstructionKindV1> {
        let submission = self.submit_creation(node, basis, bytes);
        self.settled(submission)
    }
}

fn discovering_host() -> Operating {
    let mut operating = operating_host(TrustedRuntimeWalConfig::in_memory());
    operating.present(BOTH);
    operating
}

/// In the root warp and in a child warp: a creation commits on the basis of
/// the absence, and the next one on that basis is refused.
#[test]
fn a_creation_is_accepted_on_an_absence_and_refused_once_the_node_was_created() {
    for key in [node("new"), in_child("new")] {
        let mut operating = discovering_host();
        let basis = operating.absence(head(), key);
        assert_eq!(operating.create(key, basis, b"first"), None);
        assert_eq!(operating.discover(head(), key), present());
        assert_eq!(&operating.read(head(), key).atom.bytes[..], b"first");

        assert_eq!(
            operating.create(key, basis, b"second"),
            Some(EchoOperationObstructionKindV1::BasisChanged)
        );
        assert_eq!(&operating.read(head(), key).atom.bytes[..], b"first");
    }
}

/// `Discover` alone is enough to name the basis.
#[test]
fn a_creation_is_accepted_on_an_absence_told_under_discover_alone() {
    let mut operating = operating_host(TrustedRuntimeWalConfig::in_memory());
    operating.present(DISCOVER);
    let basis = operating.absence(head(), node("new"));
    assert_eq!(operating.create(node("new"), basis, b"first"), None);
}

/// Of two creations on one absence in one Tick, one commits.
#[test]
fn two_creations_on_one_absence_do_not_both_commit() {
    let mut operating = discovering_host();
    let basis = operating.absence(head(), node("new"));
    let rivals =
        [b"first", b"other"].map(|bytes| operating.submit_creation(node("new"), basis, bytes));
    operating.host.tick_once().unwrap();
    let committed = |submission: &Hash| {
        matches!(
            operating.host.echo_operation_action_outcome_v1(submission),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        )
    };
    assert_eq!(rivals.iter().filter(|rival| committed(rival)).count(), 1);
}

/// As for the basis of a read: a commit elsewhere leaves it valid for a node
/// of the root warp and ends it for one of a child warp.
#[test]
fn an_absence_survives_another_commit_in_the_root_warp_only() {
    let changed = Some(EchoOperationObstructionKindV1::BasisChanged);
    for (key, after_another_commit) in [(node("new"), None), (in_child("new"), changed)] {
        let mut operating = discovering_host();
        let basis = operating.absence(head(), key);
        operating.write_another_node();
        assert_eq!(operating.create(key, basis, b"late"), after_another_commit);
    }
}

#[test]
fn an_absence_is_refused_under_another_writer_head_than_it_was_read_under() {
    let mut operating = discovering_host();
    let basis = operating.absence(other_head(), node("new"));
    assert_eq!(
        operating.create(node("new"), basis, b"first"),
        Some(EchoOperationObstructionKindV1::BasisChanged)
    );
}

/// An attachment without its node is no node. The basis does not claim that
/// nothing is there. So a creation is refused for what is there, also after
/// another commit, when a basis that claimed it would be reported as changed
/// although nothing about the node did.
#[test]
fn an_attachment_without_its_node_is_an_absent_node_that_cannot_be_created() {
    for another_commit in [false, true] {
        let mut operating = discovering_host();
        let basis = operating.absence(head(), node("orphan"));
        if another_commit {
            operating.write_another_node();
        }
        assert_eq!(
            operating.create(node("orphan"), basis, b"first"),
            Some(EchoOperationObstructionKindV1::PreconditionMismatch)
        );
    }
}

#[test]
fn a_node_of_a_warp_that_does_not_exist_is_absent_and_cannot_be_created() {
    let mut operating = discovering_host();
    let key = NodeKey {
        warp_id: make_warp_id("no warp"),
        ..node("new")
    };
    let basis = operating.absence(head(), key);
    let submission = operating.submit_creation(key, basis, b"first");
    let settled = operating.settled(submission);
    assert_eq!(
        settled,
        Some(EchoOperationObstructionKindV1::FootprintViolation)
    );
    operating.absence(head(), key);
}
