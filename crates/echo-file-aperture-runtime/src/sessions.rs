// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The sessions of the one authority an aperture is bound to.
//!
//! The log records whom a session was issued to, that it was confirmed and
//! that it was closed. What is kept here is only what a restart may lose: how
//! far each session was acknowledged. The log holds every operation, so one
//! that is acknowledged and sent again is still not decided again.

use std::collections::BTreeMap;

use echo_file_aperture::{
    FileApertureIncarnation, FileCapabilityRef, FileSessionAuthority, FileSessionError,
    FileSessionId, FileSessionLimits,
};

use crate::runtime::{Failure, Runtime, SessionState};

/// How a session that is not closed stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveSessionState {
    /// Nobody confirmed it. Nothing was decided in it, and it gives way when
    /// its authority needs the room.
    Unconfirmed,
    /// Its issuer confirmed it. Only closing it ends it.
    Confirmed,
}

/// The log cannot say how sessions stand. If that lasts, the aperture has to be
/// opened again.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the record of sessions cannot be read: {detail}")]
pub struct SessionsUnavailable {
    /// What the runtime reported.
    pub detail: String,
}

/// How a session of the caller's own authority stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Another store issued it, or this one did in another life. Nothing is
    /// known here of what was decided in it.
    Elsewhere,
    /// This store never issued it.
    NeverIssued,
    /// This store did.
    Here(SessionState),
}

#[derive(Debug)]
pub(crate) struct Sessions {
    /// Which store this is.
    incarnation: FileApertureIncarnation,
    authority: FileSessionAuthority,
    limits: FileSessionLimits,
    /// By ordinal, the number up to which the caller is finished. One that is
    /// not here acknowledged nothing since the aperture was opened.
    acknowledged: BTreeMap<u64, u64>,
}

impl Sessions {
    pub(crate) fn new(
        incarnation: FileApertureIncarnation,
        granted: FileCapabilityRef,
        limits: FileSessionLimits,
    ) -> Self {
        Self {
            incarnation,
            authority: FileSessionAuthority::for_capability(granted),
            limits,
            acknowledged: BTreeMap::new(),
        }
    }

    /// Whether `session` names the authority of this aperture. It is asked
    /// before anything else of a session is looked at.
    pub(crate) fn owns(&self, session: FileSessionId) -> bool {
        session.authority() == self.authority
    }

    pub(crate) fn open(&self, runtime: &mut Runtime) -> Result<FileSessionId, FileSessionError> {
        let owner = *self.authority.as_bytes();
        let live = runtime
            .live_sessions(owner)
            .map_err(|_| FileSessionError::NotRecorded)?;
        let limit = self.limits.sessions;
        let waiting: Vec<_> = live
            .iter()
            .filter(|(_, state)| *state == SessionState::Issued)
            .map(|(ordinal, _)| *ordinal)
            .collect();
        if live.len() - waiting.len() >= limit.get() {
            return Err(FileSessionError::NoRoom { limit });
        }
        let mut waiting = waiting.into_iter();
        // The host can have lowered the limit since they were opened.
        let too_many = (live.len() + 1).saturating_sub(limit.get());
        for ordinal in waiting.by_ref().take(too_many) {
            runtime.close_session(owner, ordinal)?;
        }
        let issued = match (runtime.issue_session(owner), waiting.next()) {
            // Everybody's sessions together fill the log. One of this
            // authority gives way, and never one of another.
            (Err(FileSessionError::NoRoom { .. }), Some(oldest)) => {
                runtime.close_session(owner, oldest)?;
                runtime.issue_session(owner)
            }
            (issued, _) => issued,
        };
        issued.map(|ordinal| self.named(ordinal))
    }

    /// The sessions of this authority that are not closed, the oldest first.
    pub(crate) fn live(
        &self,
        runtime: &Runtime,
    ) -> Result<Vec<(FileSessionId, LiveSessionState)>, SessionsUnavailable> {
        let live = runtime
            .live_sessions(*self.authority.as_bytes())
            .map_err(|detail| SessionsUnavailable { detail })?;
        Ok(live
            .into_iter()
            .map(|(ordinal, state)| {
                let state = match state {
                    SessionState::Confirmed => LiveSessionState::Confirmed,
                    _ => LiveSessionState::Unconfirmed,
                };
                (self.named(ordinal), state)
            })
            .collect())
    }

    fn named(&self, ordinal: u64) -> FileSessionId {
        FileSessionId::from_parts(self.authority, self.incarnation, ordinal)
    }

    pub(crate) fn confirm(
        &self,
        runtime: &mut Runtime,
        session: FileSessionId,
    ) -> Result<(), FileSessionError> {
        if !self.owns(session) {
            return Err(FileSessionError::Denied);
        }
        match self.standing(runtime, session) {
            Err(_) => Err(FileSessionError::NotRecorded),
            Ok(Standing::Here(SessionState::Confirmed)) => Ok(()),
            Ok(Standing::Here(SessionState::Issued)) => {
                runtime.confirm_session(*self.authority.as_bytes(), session.ordinal())
            }
            Ok(_) => Err(FileSessionError::NotLive { session }),
        }
    }

    pub(crate) fn close(
        &mut self,
        runtime: &mut Runtime,
        session: FileSessionId,
    ) -> Result<(), FileSessionError> {
        if !self.owns(session) {
            return Err(FileSessionError::Denied);
        }
        match self.standing(runtime, session) {
            Err(_) => Err(FileSessionError::NotRecorded),
            Ok(Standing::Here(SessionState::Issued | SessionState::Confirmed)) => {
                // A closed session decides nothing, so what the log already
                // took in it is decided first.
                runtime
                    .settle_undecided()
                    .map_err(|_| FileSessionError::NotRecorded)?;
                runtime.close_session(*self.authority.as_bytes(), session.ordinal())?;
                self.acknowledged.remove(&session.ordinal());
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }

    /// How `session`, which this aperture's authority owns, stands. The
    /// owner that is looked up is always this aperture's own, so an identity
    /// somebody made up reaches no session of another.
    pub(crate) fn standing(
        &self,
        runtime: &Runtime,
        session: FileSessionId,
    ) -> Result<Standing, Failure> {
        if session.incarnation() != self.incarnation {
            return Ok(Standing::Elsewhere);
        }
        let state = runtime.session_state(*self.authority.as_bytes(), session.ordinal())?;
        Ok(state.map_or(Standing::NeverIssued, Standing::Here))
    }

    /// The number up to which the caller of `session` is finished.
    pub(crate) fn acknowledged(&self, session: FileSessionId) -> u64 {
        let known = self.acknowledged.get(&session.ordinal());
        known.copied().unwrap_or(0)
    }

    /// Takes an acknowledgement, and returns the last number the session has
    /// room for. An older acknowledgement takes nothing back.
    pub(crate) fn acknowledge(&mut self, session: FileSessionId, through: u64) -> u64 {
        let through = self.acknowledged(session).max(through);
        self.acknowledged.insert(session.ordinal(), through);
        through.saturating_add(self.limits.window.get())
    }
}
