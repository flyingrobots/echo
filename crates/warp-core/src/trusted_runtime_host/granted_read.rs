// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A read of one node's atom under the grant the host installed.
//!
//! It answers from the frontier, for a host that needs the bytes and the
//! basis a later compare-and-set is made on. It is not the bounded read of
//! `compiler-produced-bounded-read/v1`: that one evaluates an authored
//! program as an Action, so a Tick settles it, the log records it, and its
//! observation is charged and retained. This read runs no program, records
//! nothing and retains nothing. The two share the grant and its aperture
//! check, so they cannot disagree on which nodes a grant covers.

use thiserror::Error;

use super::TrustedRuntimeHost;
use crate::coordinator::resolve_echo_operation_frontier_basis_v1;
use crate::{
    echo_operation_anchored_node_application_basis_v1, AtomPayload, AttachmentValue,
    EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1, EchoOperationEvaluationBasisV1, Hash,
    NodeKey, RuntimeError, WriterHeadKey,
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
    /// The basis of the read. A compare-and-set of this node is accepted on
    /// it for as long as nothing has written the node since.
    pub evaluation_basis: EchoOperationEvaluationBasisV1,
    /// The identity of the grant the read was made under.
    pub authority_grant_identity: Hash,
}

/// Why a read under a grant returned no atom.
#[derive(Debug, Error)]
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
    /// it says nothing of the node.
    #[error("the runtime could not resolve the basis of the read: {0}")]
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
    /// It hashes the state to name the basis, so its cost grows with the
    /// state. A denial for lack of authority does not, so the time an answer
    /// takes can differ where the answers do not.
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
        let covered = self
            .admitted_read_grant(authority_grant_identity)
            .is_some_and(|grant| {
                grant.holds(EchoBoundedReadCapabilityV1::ReadAtoms)
                    && grant.authorizes_aperture(&writer_head.worldline_id, &[node])
            });
        if !covered {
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
        let store = self
            .runtime
            .worldlines()
            .get(&writer_head.worldline_id)?
            .state()
            .store(&node.warp_id)?;
        store.node(&node.local_id)?;
        match store.node_attachment(&node.local_id)? {
            AttachmentValue::Atom(atom) => Some(atom),
            AttachmentValue::Descend(_) => None,
        }
    }
}
