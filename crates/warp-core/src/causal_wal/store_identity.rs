// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The name of a filesystem log, in a file beside its ledger.
//!
//! Nothing else in a log says which one it is: two stores with the same inputs
//! hold the same bytes. The host supplies the name, because Echo has neither a
//! clock nor a random source here. It is written once and never changed.

use std::fmt;
use std::io;
use std::path::Path;

use super::log_directory::LogDirectory;
use super::{Hash, WalStoreError};
use crate::{StorageObservation, StorageObservationFailure};

pub(super) const FILE: &str = "store-identity.ecwal";
pub(super) const TEMPORARY: &str = ".store-identity.ecwal.tmp";
const MAGIC: &[u8; 8] = b"ECWSID01";
const DOMAIN: &[u8] = b"echo:causal_wal:store_identity:v1\0";

/// Sixteen bytes that name one filesystem log. The host that supplies them
/// gives them to no other one.
///
/// A copy of a log has the same name, and so has a restored backup.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WalStoreIdentity([u8; 16]);

impl WalStoreIdentity {
    /// Wraps the bytes that name a log.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes that name the log.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for WalStoreIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

impl fmt::Debug for WalStoreIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WalStoreIdentity({self})")
    }
}

/// Reads the name of `log`.
pub(super) fn read(log: &LogDirectory) -> StorageObservation<WalStoreIdentity> {
    match log.read(Path::new(FILE)) {
        Ok(bytes) => decode(&bytes).map_or_else(
            || {
                let why = "the file with the name of the log is damaged, or a later Echo wrote it";
                let why = StorageObservationFailure::NotUnderstood(why.to_owned());
                StorageObservation::Indeterminate(why)
            },
            StorageObservation::Present,
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => absent_if_not_listed(log),
        Err(error) => not_read(&error),
    }
}

/// A link that leads nowhere is not found either, and is there.
fn absent_if_not_listed(log: &LogDirectory) -> StorageObservation<WalStoreIdentity> {
    match log.entries(Path::new("")) {
        Ok(entries) if entries.iter().any(|entry| entry == Path::new(FILE)) => {
            not_read(&io::Error::other("the name is listed and leads to no file"))
        }
        Ok(_) => StorageObservation::Absent,
        Err(error) => not_read(&error),
    }
}

fn not_read<T>(error: &io::Error) -> StorageObservation<T> {
    StorageObservation::Indeterminate(StorageObservationFailure::NotRead(error.to_string()))
}

fn decode(bytes: &[u8]) -> Option<WalStoreIdentity> {
    let identity = bytes.get(MAGIC.len()..MAGIC.len() + 16)?;
    let identity = WalStoreIdentity(identity.try_into().ok()?);
    (bytes == file_bytes(identity)).then_some(identity)
}

/// The name that was `found`. Refuses a log whose name is not established, or
/// is another one than the host `expects`. A log without a name has no other.
pub(crate) fn established(
    found: StorageObservation<WalStoreIdentity>,
    expects: Option<WalStoreIdentity>,
) -> Result<Option<WalStoreIdentity>, WalStoreError> {
    let found = match found {
        StorageObservation::Present(found) => found,
        StorageObservation::Absent => return Ok(None),
        StorageObservation::Indeterminate(why) => {
            return Err(WalStoreError::StoreIdentityNotEstablished(why))
        }
    };
    match expects {
        Some(expected) if expected != found => {
            Err(WalStoreError::StoreIdentityMismatch { expected, found })
        }
        _ => Ok(Some(found)),
    }
}

pub(super) fn file_bytes(identity: WalStoreIdentity) -> Vec<u8> {
    [&MAGIC[..], &identity.0, &digest(identity)].concat()
}

fn digest(identity: WalStoreIdentity) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN);
    hasher.update(&identity.0);
    hasher.finalize().into()
}
