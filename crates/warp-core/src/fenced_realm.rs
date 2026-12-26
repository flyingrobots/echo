// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Single-writer, whole-worldline serialization for verified effect sequences.
//! A private host replays accepted Actions. Only the realm WAL publishes them.

use crate::{
    AdmittedExecutableOperationPackage, EchoOperationInvocationAdmissionPolicy, Hash,
    TrustedRuntimeHost, WorldlineState, WriterHeadKey,
};
use std::{collections::BTreeMap, path::Path};
mod execution;
mod wal;
use wal::{Command, Wal};

/// A failed request never supplies an application disposition.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reopen the directory to determine the last durable prefix.
    #[error("realm storage unavailable: {0}")]
    Storage(#[from] std::io::Error),
    /// The caller does not hold the current realm and epoch.
    #[error("realm or epoch changed")]
    Fenced,
    /// A retained identity, program, invocation or parent did not verify.
    #[error("missing or inconsistent realm evidence")]
    Evidence,
    /// A terminal slot or pending claim already exists, or an outcome is absent.
    #[error("attempt unavailable")]
    Unavailable,
    /// The verified program did not commit.
    #[error("effect tick refused")]
    Refused,
}

/// Trusted, immutable inputs required for both creation and recovery.
pub struct Genesis {
    /// Authority identity in the host's trusted directory namespace.
    pub realm: Hash,
    /// Only writable head.
    pub head: WriterHeadKey,
    /// Complete initial graph and commitment profile. Prior history is ignored.
    pub state: WorldlineState,
    /// Admission policy for both roles.
    pub admission: EchoOperationInvocationAdmissionPolicy,
    /// Admitted five-stage sequence.
    pub candidate: AdmittedExecutableOperationPackage,
    /// Independently admitted terminal resolver.
    pub resolver: AdmittedExecutableOperationPackage,
}

fn digest(domain: &[u8], fields: &[&[u8]]) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(b"echo:fenced-realm:v1\0");
    h.update(domain);
    for field in fields {
        h.update(&(field.len() as u64).to_be_bytes());
        h.update(field);
    }
    h.finalize().into()
}

/// Authority coordinate of an incoming request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fence {
    /// Trusted authority identity.
    pub realm: Hash,
    /// Monotonically increasing ownership generation.
    pub epoch: u64,
}
impl Fence {
    /// Required event anchor for this attempt under this authority.
    #[must_use]
    pub fn anchor(self, attempt: Hash) -> Hash {
        digest(
            b"attempt",
            &[&self.realm, &self.epoch.to_be_bytes(), &attempt],
        )
    }
}

/// A private, pre-evaluated proposal. Only its issuing history can settle it.
pub struct Candidate {
    command: Command,
    identity: Hash,
}
impl Candidate {
    /// Digest including the parent, verified release and resulting evidence.
    #[must_use]
    pub fn identity(&self) -> Hash {
        self.identity
    }
}

/// A serialized read-set change. The attempt remains unresolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// Logical attempt.
    pub attempt: Hash,
    /// Exact rejected proposal.
    pub candidate: Hash,
    /// Authority at rejection.
    pub fence: Fence,
    /// One-based realm order including transfers.
    pub order: u64,
    /// Full expected parent and aggregate footprint digest.
    pub read_set: Hash,
    /// Expected full evaluation basis.
    pub expected: Hash,
    /// Current basis with the same application input.
    pub current: Hash,
    /// Identity consumed by the resolver.
    pub outcome: Hash,
}

/// One filled terminal slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal {
    /// Logical attempt.
    pub attempt: Hash,
    /// Serialization coordinate.
    pub order: u64,
    /// Committed program observation digest.
    pub observation: Hash,
    /// Commitment to the executed proposal and decision.
    pub identity: Hash,
}

/// Result of a serialization request.
#[derive(Debug)]
pub enum Decision {
    /// The candidate committed.
    Terminal(Terminal),
    /// The basis changed.
    Pending(Box<Conflict>),
}

struct Tick {
    host: TrustedRuntimeHost,
    expected: Hash,
    current: Hash,
    identity: Hash,
    read_set: Hash,
    observation: Hash,
}

enum Plan {
    Publish(Box<Tick>, Terminal),
    Reject(Box<Conflict>),
    Transfer(Fence),
}

/// Owner of the only publication log. Hold one live handle per directory.
pub struct Realm {
    wal: Wal,
    genesis: Genesis,
    fence: Fence,
    host: TrustedRuntimeHost,
    actions: Vec<Vec<u8>>,
    conflicts: BTreeMap<Hash, (Conflict, Vec<u8>)>,
    terminals: BTreeMap<Hash, Terminal>,
    order: u64,
    prefix: Hash,
}
impl Realm {
    /// Create in a trusted directory. Never reinitializes a prior realm.
    /// # Errors
    /// Refuses an existing owner or log, unavailable storage or invalid pins.
    pub fn create(path: &Path, g: Genesis) -> Result<Self, Error> {
        Self::open(path, g, true)
    }
    /// Verify and replay the entire retained prefix before returning.
    /// # Errors
    /// Refuses missing evidence, substituted genesis, a busy directory or invalid replay.
    pub fn recover(path: &Path, g: Genesis) -> Result<Self, Error> {
        Self::open(path, g, false)
    }

    fn open(path: &Path, mut g: Genesis, create: bool) -> Result<Self, Error> {
        // Only this WAL can supply history, transaction counters or ingress
        // deduplication. Normalize before both the identity and the first host.
        let initial = WorldlineState::new(g.state.warp_state().clone(), *g.state.root())
            .map_err(|_| Error::Evidence)?;
        #[cfg(feature = "application_root_profile")]
        let initial = initial.with_commitment_profile(g.state.commitment_profile());
        g.state = initial;
        let host = g.host()?;
        let prefix = g.identity();
        let (wal, records) = Wal::open(path, create, prefix)?;
        let mut realm = Self {
            wal,
            host,
            fence: Fence {
                realm: g.realm,
                epoch: 0,
            },
            genesis: g,
            actions: Vec::new(),
            conflicts: BTreeMap::new(),
            terminals: BTreeMap::new(),
            order: 0,
            prefix,
        };
        for (cmd, stamp) in records {
            realm.apply(cmd, Some(stamp), None)?;
        }
        Ok(realm)
    }

    /// Current authority coordinate.
    #[must_use]
    pub fn fence(&self) -> Fence {
        self.fence
    }
    /// Read-only access to the committed host.
    #[must_use]
    pub fn host(&self) -> &TrustedRuntimeHost {
        &self.host
    }
    /// Number of committed Ticks, excluding transfers and conflicts.
    #[must_use]
    pub fn position(&self) -> usize {
        self.actions.len()
    }
    /// The unique terminal slot for an attempt.
    #[must_use]
    pub fn terminal(&self, attempt: Hash) -> Option<&Terminal> {
        self.terminals.get(&attempt)
    }
    /// Retained rejection, including after consumption.
    #[must_use]
    pub fn conflict(&self, outcome: Hash) -> Option<&Conflict> {
        self.conflicts.get(&outcome).map(|(c, _)| c)
    }
    /// Redeliver unconsumed outcomes in serialization order.
    pub fn pending(&self) -> impl Iterator<Item = &Conflict> {
        let mut open: Vec<_> = self
            .conflicts
            .values()
            .map(|(c, _)| c)
            .filter(|c| !self.terminals.contains_key(&c.attempt))
            .collect();
        open.sort_by_key(|c| c.order);
        open.into_iter()
    }

    /// Evaluate privately at the exact current parent.
    /// # Errors
    /// Requires a fresh attempt, the current fence and a verified sequence invocation.
    pub fn prepare(&self, fence: Fence, attempt: Hash, bytes: Vec<u8>) -> Result<Candidate, Error> {
        let cmd = Command::Propose {
            fence,
            attempt,
            at: self.position(),
            bytes,
        };
        let tick = self.proposal(&cmd)?;
        Ok(Candidate {
            command: cmd,
            identity: tick.identity,
        })
    }

    /// Revalidate against the serialized parent and durably order the decision.
    /// # Errors
    /// Refuses a fenced, duplicate or substituted candidate or failed storage.
    pub fn settle(&mut self, candidate: Candidate) -> Result<Decision, Error> {
        match self.apply(candidate.command, None, Some(candidate.identity))? {
            Plan::Publish(_, t) => Ok(Decision::Terminal(t)),
            Plan::Reject(c) => Ok(Decision::Pending(c)),
            Plan::Transfer(_) => Err(Error::Evidence),
        }
    }

    /// Consume the rejection and publish the verified resolver in one operation.
    /// The resolver receives the original event with its anchor replaced by the outcome.
    /// # Errors
    /// Refuses missing evidence, stale authority, replay, substitution and failed execution.
    pub fn resolve(
        &mut self,
        fence: Fence,
        outcome: Hash,
        bytes: Vec<u8>,
    ) -> Result<Terminal, Error> {
        match self.apply(
            Command::Resolve {
                fence,
                outcome,
                bytes,
            },
            None,
            None,
        )? {
            Plan::Publish(_, t) => Ok(t),
            _ => Err(Error::Evidence),
        }
    }
    /// Persist the next generation without resetting any attempt slots.
    /// # Errors
    /// Refuses stale authority, epoch exhaustion or storage failure.
    pub fn transfer(&mut self, fence: Fence) -> Result<Fence, Error> {
        self.apply(Command::Transfer(fence), None, None)?;
        Ok(self.fence)
    }
}
