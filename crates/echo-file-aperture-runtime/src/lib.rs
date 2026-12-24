// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The file-aperture contract over Echo's trusted runtime.
//!
//! [`RuntimeFileAperture`] holds the content of a fixed set of file sites in
//! one worldline, and owns everything behind it: the runtime host, its Ticks
//! and its log. A caller sees the types of `echo-file-aperture` and of this
//! crate, and none of `warp-core`.
//!
//! The runtime decides whether a site was written since the read a proposal
//! names, and its policy decides authority. This crate compares neither itself.
//!
//! It passes the contract's shared cases, except those about authority to
//! read. What is not here yet is listed in the crate's README.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;

mod aperture;
mod directory;
mod disk;
mod genesis;
mod names;
mod runtime;
mod sessions;

pub use aperture::RuntimeFileAperture;
pub use directory::{GENESIS_FILE, LOG_DIRECTORY, UNFINISHED_GENESIS_FILE};
pub use genesis::{FileGenesis, FileGenesisError, FileGenesisId, GenesisFile};
pub use sessions::{LiveSessionState, SessionsUnavailable};

use std::io;

/// The most content one site can hold, in bytes.
///
/// It is part of the operation the log holds. An aperture created under
/// another limit does not open: its log is answered as a mismatch.
pub const MAX_CONTENT_BYTES: usize = 1024 * 1024;

/// Why a file aperture was not created or opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// A directory to create in holds something already. Nothing changed.
    #[error("the directory is not empty, so no file aperture is created in it")]
    NotEmpty,
    /// The directory holds no file aperture. Nothing was created.
    #[error("the directory holds no file aperture; create one first")]
    NotCreated,
    /// A creation stopped before it finished, or is still running. The
    /// directory holds no save.
    #[error("the creation of a file aperture in this directory has not finished; if no process is running it, create one in another, empty directory")]
    CreationUnfinished,
    /// The record of what the files first held cannot be used.
    #[error("the genesis record cannot be used: {0}")]
    Genesis(#[from] FileGenesisError),
    /// There is a genesis record and no log. Every save that was accepted
    /// would be missing.
    #[error("the log of this file aperture is missing")]
    LogMissing,
    /// The log was not written for this genesis by this version, or its start
    /// is gone, or it has the name of another store.
    #[error("the log does not match the genesis record beside it, or lost its start")]
    LogMismatch,
    /// Another live aperture owns the log.
    #[error("another process has this file aperture open (WriterEpochLeaseUnavailable)")]
    InUse,
    /// The directory could not be read or written.
    #[error("the directory of the file aperture failed: {0}")]
    Io(#[from] io::Error),
    /// The runtime refused the log, or could not use it.
    #[error("the runtime did not open the log: {detail}")]
    Runtime {
        /// What the runtime reported.
        detail: String,
    },
}
