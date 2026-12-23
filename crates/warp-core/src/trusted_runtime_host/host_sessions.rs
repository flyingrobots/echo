// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Sessions a trusted host issues, and the log's record of them.
//!
//! A session is an identity the host hands to one of its callers, so that the
//! caller can number its requests in it. The log records whom one was issued
//! to, and that it was issued, confirmed and closed, and nothing else about it. It is not graph state, no
//! worldline moves when one changes, and naming one confers no authority.
//!
//! Each change is one entry in the log's record of retained operation
//! contexts, in a transaction of its own that is synced before the call
//! returns. The rules for a change are in [`HostSessions::apply`], and both a
//! live host and recovery go through it, so a log a host wrote is one the
//! next host accepts.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use echo_edict_canonical::CanonicalValueV1 as V;
use thiserror::Error;

use super::observed_context::SCHEMA;
use super::{
    RuntimeWalActivationGap, TrustedRuntimeHost, TrustedRuntimeWal, TrustedRuntimeWalError,
};
use crate::Hash;

/// How many sessions of one log can be live at once.
///
/// A session is live from its issue until it is closed. A closed one takes no
/// place among them. The bound is one for all owners together, and one owner
/// can take all of it: the log keeps no share for another. A host that has
/// more than one owner limits each itself. It does not bound the size of the
/// log: each change adds to the log and its indexes for good.
pub const MAX_LIVE_HOST_SESSIONS: usize = 1024;

/// The kind of the log entry that holds one change to one session.
pub(super) const ENTRY_KIND: &str = "session";

/// A session identity, issued once in the whole life of a log.
///
/// It is whom the session was issued to, and how many the log had issued to
/// that owner before. A log cannot tell itself from another log or from a
/// restored copy of itself, so a host that has more than one adds a name of
/// its own.
///
/// The owner is thirty-two bytes the host chooses, such as a digest of the
/// authority its caller acts under. The log keeps them as they are and
/// compares them, and reads nothing into them. They are readable in the log,
/// so a secret does not belong there.
///
/// Naming a session proves nothing. A host that keeps one owner out of
/// another's sessions builds the identity from the owner it knows its caller
/// to be, and never from one the caller states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostSessionId {
    owner: Hash,
    ordinal: u64,
}

impl HostSessionId {
    /// Rebuilds an identity that was written down. This issues nothing.
    #[must_use]
    pub const fn from_parts(owner: Hash, ordinal: u64) -> Self {
        Self { owner, ordinal }
    }

    /// Reads an identity as an entry spells it, and no other spelling. The
    /// error says what is wrong with it.
    pub(super) fn from_entry(text: &str) -> Result<Self, &'static str> {
        // An earlier Echo could write the number alone.
        if text.starts_with('/') || text.parse::<u64>().is_ok() {
            return Err("session entry names no owner");
        }
        Self::from_text(text)
            .filter(|session| session.to_string() == text)
            .ok_or("invalid session identity")
    }

    fn from_text(text: &str) -> Option<Self> {
        let (owner, ordinal) = text.split_once('/')?;
        Some(Self {
            owner: *blake3::Hash::from_hex(owner).ok()?.as_bytes(),
            ordinal: ordinal.parse().ok()?,
        })
    }

    /// Whom it was issued to.
    #[must_use]
    pub const fn owner(self) -> Hash {
        self.owner
    }

    /// How many sessions the log had issued to its owner before this one.
    #[must_use]
    pub const fn ordinal(self) -> u64 {
        self.ordinal
    }
}

impl fmt::Display for HostSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let owner = blake3::Hash::from_bytes(self.owner);
        write!(f, "{}/{}", owner.to_hex(), self.ordinal)
    }
}

/// What the log says of a session it issued.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostSessionState {
    /// It was issued. Its caller may never have heard of it.
    Issued,
    /// Its caller has it.
    Confirmed,
    /// It has ended, and stays so.
    Closed,
}

impl HostSessionState {
    const fn name(self) -> &'static str {
        match self {
            Self::Issued => "issued",
            Self::Confirmed => "confirmed",
            Self::Closed => "closed",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        [Self::Issued, Self::Confirmed, Self::Closed]
            .into_iter()
            .find(|state| state.name() == name)
    }
}

/// Why a session could not be issued, confirmed, closed or read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum HostSessionError {
    /// The host has no log to record a session in.
    #[error("the host has no runtime log to record sessions in")]
    NoLog,
    /// The log never issued this session.
    #[error("host session {session} was never issued")]
    NeverIssued {
        /// The session that was named.
        session: HostSessionId,
    },
    /// The session is closed, so it cannot be confirmed.
    #[error("host session {session} is closed")]
    Closed {
        /// The session that was named.
        session: HostSessionId,
    },
    /// As many sessions are live as the log can hold. None was closed to make
    /// room, and nothing was recorded.
    #[error("all {limit} host sessions are live")]
    NoRoom {
        /// How many can be live.
        limit: usize,
    },
    /// The log has issued every identity there is for this owner.
    #[error("the log has no session identity left to issue to this owner")]
    Exhausted,
    /// The change was not recorded. The host read its log again after the
    /// failure and the change is not in it, so no later host finds it. The
    /// call can be made again.
    #[error("the change to host sessions was not recorded: {reason}")]
    NotRecorded {
        /// What failed.
        #[source]
        reason: Box<TrustedRuntimeWalError>,
    },
    /// The change may be recorded. The next host to open the log finds the
    /// session either changed or as it was. This host cannot tell which, and
    /// after a failed sync it refuses every further call until the log is
    /// opened again.
    #[error("the change to host sessions may be recorded: {reason}")]
    MayBeRecorded {
        /// What failed.
        #[source]
        reason: Box<TrustedRuntimeWalError>,
    },
    /// The log cannot be used, so this host cannot say how any session
    /// stands. This call recorded nothing. That says nothing of an earlier
    /// call that ended in [`Self::MayBeRecorded`].
    #[error("the record of host sessions cannot be used: {reason}")]
    Unavailable {
        /// What failed.
        #[source]
        reason: Box<TrustedRuntimeWalError>,
    },
}

/// A change that contradicts what the log already holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub(super) enum Contradiction {
    #[error("session {0} was issued out of order")]
    OutOfOrder(HostSessionId),
    #[error("session {0} was confirmed and does not wait for it")]
    NotWaiting(HostSessionId),
    #[error("session {0} was closed and is not live")]
    NotLive(HostSessionId),
    #[error("session {0} was issued with no room for it")]
    NoRoom(HostSessionId),
    #[error("session {0} is the last number, which is never issued")]
    Exhausted(HostSessionId),
}

/// A session that is not closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Live {
    confirmed: bool,
    /// How many sessions the log had issued before it, to any owner.
    place: u64,
}

impl Live {
    const fn state(self) -> HostSessionState {
        if self.confirmed {
            HostSessionState::Confirmed
        } else {
            HostSessionState::Issued
        }
    }
}

/// Every session of one log. A closed one takes no place in `live`: it is an
/// identity below its owner's number in `next` that is not there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct HostSessions {
    /// For each owner that was ever issued one, the number its next session
    /// gets. Every lower one was issued.
    next: BTreeMap<Hash, u64>,
    /// How many the log issued, to all owners together.
    issued: u64,
    live: BTreeMap<HostSessionId, Live>,
}

impl HostSessions {
    /// A log that issued to `owner`, and closed, every session it could.
    #[cfg(test)]
    pub(super) fn all_issued_for_test(owner: Hash) -> Self {
        Self {
            next: BTreeMap::from([(owner, u64::MAX)]),
            issued: u64::MAX,
            live: BTreeMap::new(),
        }
    }

    /// The number the next session of `owner` gets.
    fn next_of(&self, owner: Hash) -> u64 {
        self.next.get(&owner).copied().unwrap_or(0)
    }

    pub(super) fn state(&self, session: HostSessionId) -> Option<HostSessionState> {
        match self.live.get(&session) {
            Some(live) => Some(live.state()),
            None => {
                (session.ordinal < self.next_of(session.owner)).then_some(HostSessionState::Closed)
            }
        }
    }

    /// Moves `session` to `to`, or changes nothing.
    pub(super) fn apply(
        &mut self,
        session: HostSessionId,
        to: HostSessionState,
    ) -> Result<(), Contradiction> {
        match to {
            HostSessionState::Issued => {
                let next = self.after_issuing(session)?;
                self.next.insert(session.owner, next);
                let live = Live {
                    confirmed: false,
                    place: self.issued,
                };
                self.live.insert(session, live);
                self.issued = self.issued.saturating_add(1);
            }
            HostSessionState::Confirmed => match self.live.get_mut(&session) {
                Some(live) if !live.confirmed => live.confirmed = true,
                _ => return Err(Contradiction::NotWaiting(session)),
            },
            HostSessionState::Closed => {
                self.live
                    .remove(&session)
                    .ok_or(Contradiction::NotLive(session))?;
            }
        }
        Ok(())
    }

    /// The number its owner's next session gets when `session` is issued, if it
    /// can be.
    fn after_issuing(&self, session: HostSessionId) -> Result<u64, Contradiction> {
        if session.ordinal != self.next_of(session.owner) {
            return Err(Contradiction::OutOfOrder(session));
        }
        if self.live.len() >= MAX_LIVE_HOST_SESSIONS {
            return Err(Contradiction::NoRoom(session));
        }
        session
            .ordinal
            .checked_add(1)
            .ok_or(Contradiction::Exhausted(session))
    }

    /// The identity the next session of `owner` gets, if one can be issued.
    pub(super) fn next_to_issue(&self, owner: Hash) -> Result<HostSessionId, HostSessionError> {
        let session = HostSessionId::from_parts(owner, self.next_of(owner));
        match self.after_issuing(session) {
            Ok(_) => Ok(session),
            Err(Contradiction::NoRoom(_)) => Err(HostSessionError::NoRoom {
                limit: MAX_LIVE_HOST_SESSIONS,
            }),
            Err(_) => Err(HostSessionError::Exhausted),
        }
    }
}

/// The log entry that says `session` is now in `state`.
fn entry(session: HostSessionId, state: HostSessionState) -> Vec<V> {
    vec![
        V::Text(SCHEMA.to_owned()),
        V::Text(ENTRY_KIND.to_owned()),
        V::Text(session.to_string()),
        V::Text(state.name().to_owned()),
    ]
}

/// Why a log cannot replace the one in use: it would let the host issue an
/// identity again, or forget how a session stands.
const SESSIONS_NOT_HELD: TrustedRuntimeWalError =
    TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
        gap: RuntimeWalActivationGap::HostSessions,
    };

fn unavailable(reason: TrustedRuntimeWalError) -> HostSessionError {
    HostSessionError::Unavailable {
        reason: Box::new(reason),
    }
}

impl TrustedRuntimeWal {
    /// The sessions as the log durably holds them.
    fn host_sessions(&self) -> Result<Cow<'_, HostSessions>, HostSessionError> {
        // After a failed sync the log can hold an entry that is readable and
        // not durable, so it is not read.
        if self.storage_failed || self.store.commit_sync_failed() {
            return Err(unavailable(TrustedRuntimeWalError::StorageFailed));
        }
        match self.operation_contexts() {
            Ok(Cow::Borrowed(contexts)) => Ok(Cow::Borrowed(&contexts.sessions)),
            Ok(Cow::Owned(contexts)) => Ok(Cow::Owned(contexts.sessions)),
            Err(error) => Err(unavailable(error.into())),
        }
    }

    /// Refuses a log that does not hold exactly the sessions in `issued`.
    pub(super) fn ensure_holds_host_sessions(
        &self,
        issued: &HostSessions,
    ) -> Result<(), TrustedRuntimeWalError> {
        match self.host_sessions() {
            Ok(held) if *held == *issued => Ok(()),
            _ => Err(SESSIONS_NOT_HELD),
        }
    }

    /// Records that `session` is now in `state`, and returns once that is
    /// durable. The caller checked that the change is a lawful one.
    fn record_host_session(
        &mut self,
        session: HostSessionId,
        state: HostSessionState,
    ) -> Result<(), HostSessionError> {
        // Settle an earlier uncertain append first. It fails here before
        // this change is written, and so is not about this change.
        self.reconcile_operation_contexts().map_err(unavailable)?;
        let Err(reason) = self.append_operation_context(entry(session, state)) else {
            return Ok(());
        };
        let reason = Box::new(reason);
        // The host reads its log again. It refuses to after a failed sync,
        // when what it would read is not known to be durable.
        if self.refresh_cursor_from_store_for_writer().is_err() {
            return Err(HostSessionError::MayBeRecorded { reason });
        }
        match self.host_sessions() {
            Ok(sessions) if sessions.state(session) == Some(state) => Ok(()),
            Ok(_) => Err(HostSessionError::NotRecorded { reason }),
            Err(_) => Err(HostSessionError::MayBeRecorded { reason }),
        }
    }
}

impl TrustedRuntimeHost {
    /// The sessions another log has to hold before it can replace the one in
    /// use, or `None` when none was issued. Refused when the log in use cannot
    /// say.
    pub(super) fn issued_host_sessions(
        &self,
    ) -> Result<Option<HostSessions>, TrustedRuntimeWalError> {
        let Some(log) = &self.runtime_wal else {
            return Ok(None);
        };
        let sessions = log.host_sessions().map_err(|_| SESSIONS_NOT_HELD)?;
        Ok((!sessions.next.is_empty()).then(|| sessions.into_owned()))
    }

    fn host_session_log(&self) -> Result<&TrustedRuntimeWal, HostSessionError> {
        self.runtime_wal.as_ref().ok_or(HostSessionError::NoLog)
    }

    fn host_session_log_mut(&mut self) -> Result<&mut TrustedRuntimeWal, HostSessionError> {
        self.runtime_wal.as_mut().ok_or(HostSessionError::NoLog)
    }

    /// Issues a session to `owner`, and returns its identity once the log durably holds
    /// that it was issued. So no later host on this log issues it again, also
    /// when this one stops before it hands the identity on.
    ///
    /// [`HostSessionId`] says what an owner is. The log keeps one number for
    /// each owner it ever issued a session to, for good.
    ///
    /// No session is closed to make room. That is the host's to decide:
    /// [`Self::live_host_sessions`] says which were never confirmed.
    ///
    /// # Errors
    ///
    /// [`HostSessionError::NoRoom`] when [`MAX_LIVE_HOST_SESSIONS`] are live,
    /// [`HostSessionError::Exhausted`] when no identity is left, and the
    /// errors about the log. A session whose issue may be recorded is never
    /// named by the error. A later host finds it issued and not confirmed, or
    /// does not find it.
    pub fn issue_host_session(&mut self, owner: Hash) -> Result<HostSessionId, HostSessionError> {
        let log = self.host_session_log_mut()?;
        let session = log.host_sessions()?.next_to_issue(owner)?;
        log.record_host_session(session, HostSessionState::Issued)?;
        Ok(session)
    }

    /// Records that the caller a session was issued to has it. Confirming a
    /// confirmed session records nothing.
    ///
    /// # Errors
    ///
    /// [`HostSessionError::Closed`], [`HostSessionError::NeverIssued`], and
    /// the errors about the log.
    pub fn confirm_host_session(&mut self, session: HostSessionId) -> Result<(), HostSessionError> {
        let log = self.host_session_log_mut()?;
        match log.host_sessions()?.state(session) {
            Some(HostSessionState::Issued) => {
                log.record_host_session(session, HostSessionState::Confirmed)
            }
            Some(HostSessionState::Confirmed) => Ok(()),
            Some(HostSessionState::Closed) => Err(HostSessionError::Closed { session }),
            None => Err(HostSessionError::NeverIssued { session }),
        }
    }

    /// Ends a session, confirmed or not, and returns once that is durable.
    /// Closing a closed session records nothing.
    ///
    /// # Errors
    ///
    /// [`HostSessionError::NeverIssued`], and the errors about the log.
    pub fn close_host_session(&mut self, session: HostSessionId) -> Result<(), HostSessionError> {
        let log = self.host_session_log_mut()?;
        match log.host_sessions()?.state(session) {
            Some(HostSessionState::Issued | HostSessionState::Confirmed) => {
                log.record_host_session(session, HostSessionState::Closed)
            }
            Some(HostSessionState::Closed) => Ok(()),
            None => Err(HostSessionError::NeverIssued { session }),
        }
    }

    /// How a session stands, or `None` when this log never issued it.
    ///
    /// The answer comes from memory, except after a failed append of any
    /// writer of the log. Then every call reads the whole log, until the next
    /// write settles where it ends.
    ///
    /// # Errors
    ///
    /// [`HostSessionError::NoLog`] and [`HostSessionError::Unavailable`].
    pub fn host_session_state(
        &self,
        session: HostSessionId,
    ) -> Result<Option<HostSessionState>, HostSessionError> {
        Ok(self.host_session_log()?.host_sessions()?.state(session))
    }

    /// The sessions of every owner that are not closed, with how each stands,
    /// in the order the log issued them. A restart keeps that order. There
    /// are at most [`MAX_LIVE_HOST_SESSIONS`]. It reads the whole log when
    /// [`Self::host_session_state`] does.
    ///
    /// # Errors
    ///
    /// [`HostSessionError::NoLog`] and [`HostSessionError::Unavailable`].
    pub fn live_host_sessions(
        &self,
    ) -> Result<Vec<(HostSessionId, HostSessionState)>, HostSessionError> {
        let sessions = self.host_session_log()?.host_sessions()?;
        let mut live: Vec<_> = sessions.live.iter().collect();
        live.sort_unstable_by_key(|(_, live)| live.place);
        Ok(live
            .into_iter()
            .map(|(session, live)| (*session, live.state()))
            .collect())
    }
}
