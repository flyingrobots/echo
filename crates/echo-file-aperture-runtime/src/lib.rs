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
//! names. This crate compares nothing itself.
//!
//! What is not here yet is listed in the crate's README: sessions, authority
//! for reads, and the `FileAperture` trait.

mod aperture;
mod directory;
mod genesis;
mod names;
mod runtime;

pub use aperture::RuntimeFileAperture;
pub use directory::{GENESIS_FILE, LOG_DIRECTORY, UNFINISHED_GENESIS_FILE};
pub use genesis::{FileGenesis, FileGenesisError, FileGenesisId, GenesisFile};

use std::io;

/// The most content one site can hold, in bytes.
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
    /// A creation stopped before it finished. It never gave out an aperture,
    /// so the directory holds no save.
    #[error("the creation of a file aperture in this directory did not finish; create one in an empty directory")]
    CreationUnfinished,
    /// The record of what the files first held cannot be used.
    #[error("the genesis record cannot be used: {0}")]
    Genesis(#[from] FileGenesisError),
    /// There is a genesis record and no log. Every save that was accepted
    /// would be missing.
    #[error("the log of this file aperture is missing")]
    LogMissing,
    /// The log was not written for this genesis.
    #[error("the log does not belong to the genesis record beside it")]
    LogOfAnotherGenesis,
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
