// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Reads of one node under the grant the host installed: its atom, and
//! whether it is there.
//!
//! Each is an authority of its own. `ReadAtoms` gives the atom and tells of no
//! absence. `Discover` tells presence or absence and gives no content.
//!
//! They answer from the frontier, for a host that needs the answer and the
//! basis a later operation is made on. Neither is the bounded read of
//! `compiler-produced-bounded-read/v1`: that one evaluates an authored
//! program as an Action, so a Tick settles it, the log records it, and its
//! observation is charged and retained. These reads run no program, record
//! nothing and retain nothing. All three share the grant and its aperture
//! check, so they cannot disagree on which nodes a grant covers.

use thiserror::Error;

use super::TrustedRuntimeHost;
use crate::coordinator::resolve_echo_operation_frontier_basis_v1;
use crate::{
    echo_operation_anchored_node_application_basis_v1,
    echo_operation_anchored_node_creation_application_basis_v1, AtomPayload, AttachmentValue,
    EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1, EchoOperationAnchoredNodeOccupancyV1,
    EchoOperationEvaluationBasisV1, GraphStore, Hash, NodeKey, RuntimeError, TypeId, WriterHeadKey,
};

/// The longest atom [`TrustedRuntimeHost::read_atom_under_grant`] returns, in
/// bytes. A longer one is refused whole and never cut.
pub const MAX_GRANTED_ATOM_READ_BYTES: usize = 1024 * 1024;

/// One node's atom, and the evidence of the read that found it.
///
/// The atom and the basis are of one state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantedAtomRead {
    /// The atom the node held: its type and its bytes.
    pub atom: AtomPayload,
    /// The basis of the read, for a compare-and-set of this node.
    ///
    /// The runtime takes it as current for an Action submitted to the writer
    /// head it was read under, and to no other, in two cases:
    ///
    /// - The worldline has not advanced since the read. A Tick that commits
    ///   advances it, also when all it records is an obstruction.
    /// - The worldline has advanced, the node is in its root warp, and history
    ///   shows that no Tick since the read wrote the node or its atom. A Tick
    ///   that created, replaced or deleted a whole warp instance, or whose
    ///   patch is not retained, leaves that unknown. The Action's read budget
    ///   has to cover reading the atom again, with 64 bytes on top of its
    ///   length. With less, the basis does not hold after an advance.
    ///
    /// Otherwise the Action is obstructed with `BasisChanged`. So for a node
    /// of a child warp every advance ends the basis, also one that wrote only
    /// other nodes.
    ///
    /// A current basis is not an accepted operation. The operation still
    /// checks the grant, its node type, its atom type, its size limit and its
    /// budget, and this read checks none of them for it. It returns an atom of
    /// any type, which an operation for another type refuses. A rival that
    /// writes the node in the same Tick can also be the one that commits.
    pub evaluation_basis: EchoOperationEvaluationBasisV1,
    /// The identity of the grant the read was made under.
    pub authority_grant_identity: Hash,
}

/// Why a read under a grant returned no atom.
///
/// It never says that a node does not exist, whatever else the grant holds.
/// [`TrustedRuntimeHost::discover_node_under_grant`] says that, to a caller
/// whose grant holds [`EchoBoundedReadCapabilityV1::Discover`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum GrantedAtomReadError {
    /// The grant does not give the caller an atom at this node.
    ///
    /// This is one answer for every reason, and it carries none: the policy
    /// does not admit the grant, the grant does not cover the node or lacks
    /// `ReadAtoms`, the node does not exist, or it holds no atom.
    #[error("the read is denied")]
    Denied,
    /// The grant covers the node, and its atom is longer than the limit.
    #[error("the atom is longer than the {limit} bytes a read returns")]
    TooLarge {
        /// [`MAX_GRANTED_ATOM_READ_BYTES`].
        limit: usize,
    },
    /// The runtime could not name the basis of a read. This is no denial, and
    /// it says nothing of the node. The source says what failed.
    #[error("the runtime could not resolve the basis of the read")]
    Runtime(#[source] Box<RuntimeError>),
}

/// Whether one node is there, and the evidence of the read that found out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantedNodeDiscovery {
    /// Whether the node is there.
    pub presence: GrantedNodePresence,
    /// The identity of the grant the read was made under.
    pub authority_grant_identity: Hash,
}

/// Whether a node is there, at the frontier a discovery was made at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantedNodePresence {
    /// The node is there.
    ///
    /// This says nothing of its content: not whether it holds an atom, nor of
    /// which type or length. It carries no evaluation basis for that reason,
    /// because the basis of a compare-and-set is a digest over the atom, by
    /// which a caller could check a guess.
    Present {
        /// The type of the node. It is not the type of its atom.
        node_type: TypeId,
    },
    /// No node is there.
    Absent {
        /// The basis of the absence, for a create-if-absent of this node.
        ///
        /// The runtime takes it as current for an Action submitted to the
        /// writer head it was read under, and to no other, for as long as it
        /// would take the basis of a [`GrantedAtomRead`]: until the worldline
        /// advances, and after that for a node of the root warp as long as
        /// history shows that nothing wrote it. Once the node was created the
        /// Action is obstructed with `BasisChanged`.
        ///
        /// A creation can still be refused on a current basis. Two reasons are
        /// in the state. An attachment without its node is no node, so the
        /// node is absent, and the basis names that occupancy: a creation is
        /// obstructed with `PreconditionMismatch`. And a node of a warp that
        /// does not exist is absent, and a creation of it is obstructed with
        /// `FootprintViolation`.
        ///
        /// A host MUST NOT pass it on to a caller, nor print it where one can
        /// read it. It shows more than the absence, by its accessors and in
        /// its `Debug` output, which this type's own includes:
        ///
        /// - The commit ID and the state root are digests over content the
        ///   grant does not cover. Equal states give an equal basis, and other
        ///   bytes in one uncovered node can give another. So a caller could
        ///   check a guess of that content, which is what a present node gets
        ///   no basis for.
        /// - The worldline tick shows how often the worldline advanced, and
        ///   the global tick of the last commit shows activity of the whole
        ///   host, on other worldlines too.
        ///
        /// A host keeps the basis, and gives its caller a token from which
        /// none of this can be read or checked.
        creation_basis: EchoOperationEvaluationBasisV1,
    },
}

/// Why a discovery under a grant did not say whether the node is there.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum GrantedDiscoveryError {
    /// The caller may not learn whether the node is there.
    ///
    /// This is one answer for every reason, and it carries none: the policy
    /// does not admit the grant, the grant does not cover the node, or it
    /// lacks `Discover`. It is the same for a node that is there and for one
    /// that is not.
    #[error("the read is denied")]
    Denied,
    /// The runtime could not name the basis of a read. This is no denial, and
    /// it says nothing of the node. The source says what failed.
    #[error("the runtime could not resolve the basis of the read")]
    Runtime(#[source] Box<RuntimeError>),
}

impl TrustedRuntimeHost {
    /// Whether the installed admission policy admits the grant named by
    /// `authority_grant_identity`. Without a policy it admits none.
    ///
    /// The answer depends on the policy and on nothing else the host holds.
    /// It is the comparison admission makes of an invocation's grant, so a
    /// host can ask it before it looks at what a request names. Admitting a
    /// grant is not covering a node: a grant for reads still has to list it.
    #[must_use]
    pub fn admits_authority_grant(&self, authority_grant_identity: &Hash) -> bool {
        self.echo_operation_action_admission_policy
            .is_some_and(|policy| policy.authority_grant_identity() == *authority_grant_identity)
    }

    /// Reads the atom `node` holds at the frontier of `writer_head`'s
    /// worldline, under the grant the caller presents.
    ///
    /// The caller presents a grant as an invocation does, by its identity.
    /// What it covers is read from the grant installed with
    /// [`Self::install_bounded_read_admission_v1`]. The read is authorized
    /// when the policy admits the identity, that grant is installed, it holds
    /// [`EchoBoundedReadCapabilityV1::ReadAtoms`], and it covers `node` on the
    /// worldline. This is decided before the runtime's state is looked at.
    ///
    /// The read runs no Tick, writes nothing to the log and moves nothing.
    ///
    /// It answers from the state this host has applied, and does not ask
    /// whether the log is usable. So it still answers after the log failed,
    /// and what it answers is no evidence of how a failed Tick was settled.
    /// When the sync of a commit marker fails, the host takes the Tick back
    /// and reads the old bytes, and the next host to open the log can find the
    /// commit there and read the new ones.
    ///
    /// Naming the basis needs the state root. A state that retains the root of
    /// its last commit gives it without hashing. One that does not, as at
    /// genesis, is hashed as far as the root reaches by every authorized read,
    /// also by one that ends in [`GrantedAtomReadError::Denied`] or
    /// [`GrantedAtomReadError::TooLarge`]. A denial for lack of authority
    /// never hashes it, so the time an answer takes can differ where the
    /// answers do not.
    ///
    /// # Errors
    ///
    /// [`GrantedAtomReadError::Denied`] when the read is not authorized, and
    /// equally when an authorized node does not exist or holds no atom.
    /// [`GrantedAtomReadError::TooLarge`] for an atom above
    /// [`MAX_GRANTED_ATOM_READ_BYTES`]. [`GrantedAtomReadError::Runtime`] when
    /// the runtime cannot name the basis, for example for a writer head it
    /// does not hold. An authorized read gets that answer whether or not the
    /// node exists.
    pub fn read_atom_under_grant(
        &self,
        authority_grant_identity: &Hash,
        writer_head: WriterHeadKey,
        node: NodeKey,
    ) -> Result<GrantedAtomRead, GrantedAtomReadError> {
        let capability = EchoBoundedReadCapabilityV1::ReadAtoms;
        if !self.grant_gives(authority_grant_identity, capability, writer_head, node) {
            return Err(GrantedAtomReadError::Denied);
        }
        // Before the node is looked at, so a failure does not depend on it.
        let frontier =
            resolve_echo_operation_frontier_basis_v1(&self.runtime, &self.provenance, writer_head)
                .map_err(|error| GrantedAtomReadError::Runtime(Box::new(error)))?;
        let atom = self
            .atom_at_frontier(writer_head, node)
            .ok_or(GrantedAtomReadError::Denied)?;
        if atom.bytes.len() > MAX_GRANTED_ATOM_READ_BYTES {
            return Err(GrantedAtomReadError::TooLarge {
                limit: MAX_GRANTED_ATOM_READ_BYTES,
            });
        }
        Ok(GrantedAtomRead {
            evaluation_basis: frontier.evaluation_basis(
                echo_operation_anchored_node_application_basis_v1(node, atom.type_id, &atom.bytes),
            ),
            atom: atom.clone(),
            authority_grant_identity: *authority_grant_identity,
        })
    }

    /// Says whether `node` is there at the frontier of `writer_head`'s
    /// worldline, under the grant the caller presents.
    ///
    /// The grant is presented and checked as for
    /// [`Self::read_atom_under_grant`], and it has to hold
    /// [`EchoBoundedReadCapabilityV1::Discover`]. `ReadAtoms` does not stand
    /// in for it. This is decided before the runtime's state is looked at.
    ///
    /// The other notes there hold here too: the read runs no Tick, writes
    /// nothing and moves nothing, it answers from the state this host has
    /// applied, and naming the basis can take a hash of the state. That is
    /// done for a node that is there as for one that is not.
    ///
    /// # Errors
    ///
    /// [`GrantedDiscoveryError::Denied`] when the read is not authorized.
    /// [`GrantedDiscoveryError::Runtime`] when the runtime cannot name the
    /// basis, for example for a writer head it does not hold. An authorized
    /// read gets that answer whether or not the node is there.
    pub fn discover_node_under_grant(
        &self,
        authority_grant_identity: &Hash,
        writer_head: WriterHeadKey,
        node: NodeKey,
    ) -> Result<GrantedNodeDiscovery, GrantedDiscoveryError> {
        let capability = EchoBoundedReadCapabilityV1::Discover;
        if !self.grant_gives(authority_grant_identity, capability, writer_head, node) {
            return Err(GrantedDiscoveryError::Denied);
        }
        // Before the node is looked at, so neither a failure nor the work
        // done depends on it.
        let frontier =
            resolve_echo_operation_frontier_basis_v1(&self.runtime, &self.provenance, writer_head)
                .map_err(|error| GrantedDiscoveryError::Runtime(Box::new(error)))?;
        let store = self.store_at_frontier(writer_head, node);
        let presence = if let Some(record) = store.and_then(|store| store.node(&node.local_id)) {
            GrantedNodePresence::Present {
                node_type: record.ty,
            }
        } else {
            let orphaned =
                store.is_some_and(|store| store.node_attachment(&node.local_id).is_some());
            let occupancy = if orphaned {
                EchoOperationAnchoredNodeOccupancyV1::AttachmentOnly
            } else {
                EchoOperationAnchoredNodeOccupancyV1::Absent
            };
            GrantedNodePresence::Absent {
                creation_basis: frontier.evaluation_basis(
                    echo_operation_anchored_node_creation_application_basis_v1(node, occupancy),
                ),
            }
        };
        Ok(GrantedNodeDiscovery {
            presence,
            authority_grant_identity: *authority_grant_identity,
        })
    }

    /// Whether the policy admits the grant `identity` names, and that grant
    /// is installed, holds `capability` and covers `node` on the worldline of
    /// `writer_head`. It looks at no state.
    fn grant_gives(
        &self,
        identity: &Hash,
        capability: EchoBoundedReadCapabilityV1,
        writer_head: WriterHeadKey,
        node: NodeKey,
    ) -> bool {
        self.admitted_read_grant(identity).is_some_and(|grant| {
            grant.holds(capability) && grant.authorizes_aperture(&writer_head.worldline_id, &[node])
        })
    }

    /// The installed read grant, when the policy admits `identity`. The host
    /// never holds a grant that disagrees with its policy (ruling C009), so
    /// the one it holds is the one `identity` names.
    fn admitted_read_grant(&self, identity: &Hash) -> Option<&EchoBoundedReadGrantV1> {
        self.admits_authority_grant(identity)
            .then_some(self.echo_operation_bounded_read_grant.as_ref())?
    }

    /// The atom of a node that exists. An attachment without its node is
    /// none, as the compare-and-set admits none.
    fn atom_at_frontier(&self, writer_head: WriterHeadKey, node: NodeKey) -> Option<&AtomPayload> {
        let store = self.store_at_frontier(writer_head, node)?;
        store.node(&node.local_id)?;
        match store.node_attachment(&node.local_id)? {
            AttachmentValue::Atom(atom) => Some(atom),
            AttachmentValue::Descend(_) => None,
        }
    }

    /// The store of `node`'s warp. `None` when there is no such warp.
    fn store_at_frontier(&self, writer_head: WriterHeadKey, node: NodeKey) -> Option<&GraphStore> {
        self.runtime
            .worldlines()
            .get(&writer_head.worldline_id)?
            .state()
            .store(&node.warp_id)
    }
}
