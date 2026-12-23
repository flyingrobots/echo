// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The names this crate gives to what the runtime and the contract hold.
//!
//! Each is a digest under a domain of its own. Every part of an input has a
//! fixed length, so no two inputs share a digest's preimage. A log holds
//! names made here, so a changed name makes an existing log unreadable.

use echo_file_aperture::{
    CausalSiteId, FileCapabilityRef, FileContentDigest, FileContentProposal, FileContentRevision,
    FileOperationId, FileReadingCoordinate, FileSiteId,
};
use warp_core::Hash;

use crate::genesis::FileGenesisId;

/// The digest of `parts` under `domain`.
fn named(domain: &str, parts: &[&[u8]]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-aperture-runtime.");
    hasher.update(domain.as_bytes());
    hasher.update(b".v1\0");
    for part in parts {
        hasher.update(part);
    }
    *hasher.finalize().as_bytes()
}

/// A fixed name with nothing behind it.
pub(crate) fn fixed(domain: &str) -> Hash {
    named(domain, &[])
}

/// A name that belongs to one genesis.
pub(crate) fn of_genesis(domain: &str, genesis: FileGenesisId) -> Hash {
    named(domain, &[genesis.as_bytes()])
}

/// The label of the node that holds `causal_site`'s content.
pub(crate) fn node_label(causal_site: CausalSiteId) -> String {
    let hex = blake3::Hash::from_bytes(*causal_site.as_bytes()).to_hex();
    format!("echo.file-aperture-runtime.causal-site:{hex}")
}

/// The label of the node that stands for a host file site with no binding.
/// No such node is ever written.
pub(crate) fn unbound_label(site: FileSiteId) -> String {
    let hex = blake3::Hash::from_bytes(*site.as_bytes()).to_hex();
    format!("echo.file-aperture-runtime.unbound-site:{hex}")
}

/// What the runtime is given for `capability`. The runtime writes it to its
/// log and prints it in receipts, and a capability can be enough to act
/// under. So the runtime never sees the capability.
pub(crate) fn authority_grant(capability: FileCapabilityRef) -> Hash {
    named("authority-grant", &[capability.as_bytes()])
}

/// The occurrence key of an operation: its session and its number. The
/// authority is part of the session, and each authority counts its sessions
/// from zero.
pub(crate) fn operation_key(operation: FileOperationId) -> Hash {
    let session = operation.session();
    named(
        "operation",
        &[
            session.authority().as_bytes(),
            session.incarnation().as_bytes(),
            &session.ordinal().to_le_bytes(),
            &operation.number().get().to_le_bytes(),
        ],
    )
}

/// An operation's input: every field of the request but its identity and its
/// acknowledgement.
pub(crate) fn request_digest(proposal: &FileContentProposal) -> Hash {
    named(
        "request",
        &[
            &proposal.contract_version.as_u32().to_le_bytes(),
            &authority_grant(proposal.capability),
            proposal.site_id.as_bytes(),
            proposal.basis.as_bytes(),
            FileContentDigest::for_bytes(&proposal.bytes).as_bytes(),
        ],
    )
}

/// A point in the worldline: the tick, the commit and the state root there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Point {
    pub(crate) tick: u64,
    pub(crate) commit: Hash,
    pub(crate) state_root: Hash,
}

impl Point {
    /// The contract's name for this point.
    pub(crate) fn coordinate(&self) -> FileReadingCoordinate {
        FileReadingCoordinate::from_bytes(named(
            "coordinate",
            &[&self.tick.to_le_bytes(), &self.commit, &self.state_root],
        ))
    }
}

/// The content `causal_site` holds after `commit` wrote it. One commit can
/// write several sites, so the site is part of the name.
pub(crate) fn revision(causal_site: CausalSiteId, commit: &Hash) -> FileContentRevision {
    FileContentRevision::from_bytes(named("revision", &[causal_site.as_bytes(), commit]))
}
