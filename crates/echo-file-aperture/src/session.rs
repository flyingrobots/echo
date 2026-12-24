// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Operation identity, and the sessions operations are numbered in.
//!
//! An aperture keeps what it decided for a bounded number of operations. It
//! still has to tell an operation it has forgotten from one it has never
//! seen, because the first must not be decided again. So an operation is a
//! number in a session that the aperture opened, and its issuer says which
//! numbers it is finished with. A number the issuer is not finished with is
//! never forgotten, and one with no record above that point is therefore
//! new.

use std::collections::BTreeMap;
use std::fmt;
use std::num::{NonZeroU64, NonZeroUsize};

use crate::FileCapabilityRef;

/// Number of bytes in the digest of an authority.
const AUTHORITY_LEN: usize = 32;
/// Number of bytes in an aperture incarnation.
const INCARNATION_LEN: usize = 16;

/// Which life of an aperture issued a session.
///
/// A session identity is never issued twice, across restarts too. An aperture
/// with no storage cannot remember which ones an earlier life of it issued,
/// so whoever builds it says which life this is, in sixteen bytes that no
/// other aperture is ever built with. For an aperture with storage these name
/// the storage. They are given once, when it is created, and every life on it
/// has them.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileApertureIncarnation([u8; INCARNATION_LEN]);

impl FileApertureIncarnation {
    /// Wraps the sixteen bytes that name one life of an aperture.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; INCARNATION_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the incarnation was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; INCARNATION_LEN] {
        &self.0
    }
}

impl fmt::Display for FileApertureIncarnation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for FileApertureIncarnation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileApertureIncarnation({self})")
    }
}

/// The authority a session was opened under, as its identity names it.
///
/// It is a digest and never the capability, because an identity is printed
/// and written down where a capability must not be. It proves nothing: an
/// aperture compares it with the authority its caller has.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileSessionAuthority([u8; AUTHORITY_LEN]);

impl FileSessionAuthority {
    /// What an aperture that is bound to no authority writes here.
    pub const UNBOUND: Self = Self([0; AUTHORITY_LEN]);

    /// The name of the authority `capability` gives.
    #[must_use]
    pub fn for_capability(capability: FileCapabilityRef) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"echo.file-aperture.session-authority.v1\0");
        hasher.update(capability.as_bytes());
        Self(*hasher.finalize().as_bytes())
    }

    /// Rebuilds a name that was written down.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; AUTHORITY_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes of the name.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; AUTHORITY_LEN] {
        &self.0
    }
}

impl fmt::Display for FileSessionAuthority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        crate::write_hex(f, &self.0)
    }
}

impl fmt::Debug for FileSessionAuthority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileSessionAuthority({self})")
    }
}

/// A session: the sequence one issuer numbers its operations in.
///
/// An aperture issues it and never issues it again. It is a mechanism of
/// this protocol and nothing else. It belongs to the authority it was opened
/// under and names it, and it confers none: a request names its authority in
/// its [`FileCapabilityRef`]. It is not a worldline, a writer or a basis.
///
/// The two parts that say where it is from are apart because a caller acts
/// on the difference. A session of another authority is denied, and nothing
/// else is said. One of the caller's own from another life of the aperture
/// is one whose operations have an unknown outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileSessionId {
    authority: FileSessionAuthority,
    incarnation: FileApertureIncarnation,
    ordinal: u64,
}

impl FileSessionId {
    /// Rebuilds a session identity that an aperture issued, such as one its
    /// issuer wrote down. Building one opens nothing.
    #[must_use]
    pub const fn from_parts(
        authority: FileSessionAuthority,
        incarnation: FileApertureIncarnation,
        ordinal: u64,
    ) -> Self {
        Self {
            authority,
            incarnation,
            ordinal,
        }
    }

    /// The authority it was opened under.
    #[must_use]
    pub const fn authority(&self) -> FileSessionAuthority {
        self.authority
    }

    /// The life of the aperture that issued it.
    #[must_use]
    pub const fn incarnation(&self) -> FileApertureIncarnation {
        self.incarnation
    }

    /// Which session it is, counted from zero. One aperture counts the
    /// sessions of all authorities together and another those of each.
    #[must_use]
    pub const fn ordinal(&self) -> u64 {
        self.ordinal
    }
}

impl fmt::Display for FileSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}/{}",
            self.authority, self.incarnation, self.ordinal
        )
    }
}

/// Identity of one logical content operation: a session and a number in it.
///
/// The caller numbers its operations, because only the caller knows whether
/// two requests are one save sent twice or two saves. It counts from one and
/// uses each number for one input, which is every field of the request but
/// this one and the acknowledgement. It sends the same number again only to
/// retry that input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileOperationId {
    session: FileSessionId,
    number: NonZeroU64,
}

impl FileOperationId {
    /// Names operation `number` of `session`.
    #[must_use]
    pub const fn new(session: FileSessionId, number: NonZeroU64) -> Self {
        Self { session, number }
    }

    /// The session the operation is numbered in.
    #[must_use]
    pub const fn session(&self) -> FileSessionId {
        self.session
    }

    /// Its number in that session.
    #[must_use]
    pub const fn number(&self) -> NonZeroU64 {
        self.number
    }
}

impl fmt::Display for FileOperationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.session, self.number)
    }
}

/// How much an aperture keeps so that it can recognise an operation.
///
/// It keeps at most `sessions` × `window` decisions, one acknowledgement for
/// each live session, and one counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSessionLimits {
    /// How many sessions can be live at once.
    pub sessions: NonZeroUsize,
    /// How far past its last acknowledged number a session can be used.
    pub window: NonZeroU64,
}

impl FileSessionLimits {
    /// Sixteen sessions of sixty-four operations each.
    pub const DEFAULT: Self = Self {
        sessions: NonZeroUsize::MIN.saturating_add(15),
        window: NonZeroU64::MIN.saturating_add(63),
    };
}

impl Default for FileSessionLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a session was not opened, confirmed or closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileSessionError {
    /// The session was opened under another authority than the caller has.
    /// Nothing was changed.
    ///
    /// It is one value with nothing in it. It says nothing of whether the
    /// session is live or was ever issued.
    #[error("the request was denied")]
    Denied,
    /// Every session is held by an issuer that confirmed it. None is taken
    /// away to make room. One has to be closed first.
    #[error("all {limit} file-aperture sessions are in use")]
    NoRoom {
        /// How many sessions the aperture holds.
        limit: NonZeroUsize,
    },
    /// The session is not live. One that was never confirmed gave way to
    /// another, and nothing was decided in it.
    #[error("file-aperture session {session} is not live")]
    NotLive {
        /// The session that was named.
        session: FileSessionId,
    },
    /// The aperture has issued every session identity it has.
    #[error("the file aperture has no session identity left to issue")]
    Exhausted,
    /// An aperture with storage could not record the change durably. It may
    /// or may not have been made. Confirming or closing again is safe. A
    /// session that was being opened is left unconfirmed, so it gives way.
    #[error("the file aperture could not record a change to its sessions")]
    NotRecorded,
}

/// What an aperture can say of an operation before it decides anything.
#[derive(Debug)]
pub(crate) enum Standing<'a, R> {
    /// It was decided, and this is what was recorded.
    Decided(&'a R),
    /// It was never decided.
    New,
    /// It may have been decided, and nothing is recorded of it.
    Forgotten,
    /// It was never decided, and it is past the last number, `last`, that
    /// the session has room for.
    PastTheWindow { last: u64 },
    /// Its session was never confirmed, so nothing was decided in it.
    Unconfirmed,
    /// This aperture has not issued its session.
    NeverIssued,
}

/// Why an acknowledgement cannot be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UndecidedAcknowledged {
    /// The first number it covers that was never decided.
    pub(crate) number: NonZeroU64,
}

#[derive(Debug)]
struct Session<R> {
    authority: FileSessionAuthority,
    confirmed: bool,
    /// The issuer is finished with every number up to this one. It never
    /// moves back.
    acknowledged: u64,
    /// The decisions above `acknowledged`.
    records: BTreeMap<u64, R>,
}

/// The sessions of one aperture, and what was decided in them.
#[derive(Debug)]
pub(crate) struct Sessions<R> {
    incarnation: FileApertureIncarnation,
    limits: FileSessionLimits,
    /// Every lower ordinal was issued.
    next: u64,
    live: BTreeMap<u64, Session<R>>,
}

impl<R> Sessions<R> {
    pub(crate) const fn new(
        incarnation: FileApertureIncarnation,
        limits: FileSessionLimits,
    ) -> Self {
        Self {
            incarnation,
            limits,
            next: 0,
            live: BTreeMap::new(),
        }
    }

    pub(crate) fn open(
        &mut self,
        authority: FileSessionAuthority,
    ) -> Result<FileSessionId, FileSessionError> {
        let ordinal = self.next;
        let next = ordinal.checked_add(1).ok_or(FileSessionError::Exhausted)?;
        if self.live.len() >= self.limits.sessions.get() {
            let waiting = self.live.iter().find(|(_, session)| !session.confirmed);
            let oldest = waiting.map(|(ordinal, _)| *ordinal);
            let gives_way = oldest.ok_or(FileSessionError::NoRoom {
                limit: self.limits.sessions,
            })?;
            self.live.remove(&gives_way);
        }
        self.next = next;
        self.live.insert(
            ordinal,
            Session {
                authority,
                confirmed: false,
                acknowledged: 0,
                records: BTreeMap::new(),
            },
        );
        Ok(FileSessionId::from_parts(
            authority,
            self.incarnation,
            ordinal,
        ))
    }

    pub(crate) fn confirm(&mut self, id: FileSessionId) -> Result<(), FileSessionError> {
        let session = self
            .live_mut(id)
            .ok_or(FileSessionError::NotLive { session: id })?;
        session.confirmed = true;
        Ok(())
    }

    pub(crate) fn close(&mut self, id: FileSessionId) {
        if self.live(id).is_some() {
            self.live.remove(&id.ordinal);
        }
    }

    fn live(&self, id: FileSessionId) -> Option<&Session<R>> {
        self.live.get(&id.ordinal).filter(|session| {
            id.incarnation == self.incarnation && id.authority == session.authority
        })
    }

    fn live_mut(&mut self, id: FileSessionId) -> Option<&mut Session<R>> {
        self.live.get_mut(&id.ordinal).filter(|session| {
            id.incarnation == self.incarnation && id.authority == session.authority
        })
    }

    /// What is known of `id` once its issuer is finished with every number
    /// up to `acknowledged`.
    pub(crate) fn standing(&self, id: FileOperationId, acknowledged: u64) -> Standing<'_, R> {
        let Some(session) = self.live(id.session) else {
            // Another life of the aperture may have decided it.
            let never =
                id.session.incarnation == self.incarnation && id.session.ordinal >= self.next;
            return if never {
                Standing::NeverIssued
            } else {
                Standing::Forgotten
            };
        };
        if !session.confirmed {
            return Standing::Unconfirmed;
        }
        let number = id.number.get();
        let acknowledged = session.acknowledged.max(acknowledged);
        let last = acknowledged.saturating_add(self.limits.window.get());
        if number <= acknowledged {
            Standing::Forgotten
        } else if let Some(record) = session.records.get(&number) {
            Standing::Decided(record)
        } else if number > last {
            Standing::PastTheWindow { last }
        } else {
            Standing::New
        }
    }

    /// Whether every number up to `through` was decided, which an issuer
    /// that is finished with them knows.
    pub(crate) fn check_acknowledgement(
        &self,
        id: FileSessionId,
        through: u64,
    ) -> Result<(), UndecidedAcknowledged> {
        let Some(session) = self.live(id) else {
            return Ok(());
        };
        // It ends at the first number without a record, so it takes no more
        // steps than there are records.
        let mut next = NonZeroU64::MIN.saturating_add(session.acknowledged);
        while next.get() <= through {
            if !session.records.contains_key(&next.get()) {
                return Err(UndecidedAcknowledged { number: next });
            }
            next = next.saturating_add(1);
        }
        Ok(())
    }

    /// Forgets every decision up to `through`. A number that was already
    /// acknowledged stays so.
    pub(crate) fn acknowledge(&mut self, id: FileSessionId, through: u64) {
        let Some(session) = self.live_mut(id) else {
            return;
        };
        session.acknowledged = session.acknowledged.max(through);
        let acknowledged = session.acknowledged;
        session.records.retain(|number, _| *number > acknowledged);
    }

    /// Records what was decided for an operation that was new.
    pub(crate) fn record(&mut self, id: FileOperationId, record: R) {
        if let Some(session) = self.live_mut(id.session) {
            session.records.insert(id.number.get(), record);
        }
    }

    /// How many decisions are recorded.
    pub(crate) fn recorded(&self) -> usize {
        self.live
            .values()
            .map(|session| session.records.len())
            .sum()
    }
}
