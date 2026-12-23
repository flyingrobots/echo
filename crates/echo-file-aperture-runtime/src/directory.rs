// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The directory a durable aperture lives in.
//!
//! It holds the genesis record and the log. The record gets its final name
//! last, when the log beside it is on disk. So a directory with that name in
//! it was created completely, and one without it never gave out an aperture.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::genesis::FileGenesis;
use crate::OpenError;

/// The name of the genesis record in the aperture's directory.
pub const GENESIS_FILE: &str = "genesis";
/// The name of the genesis record while a creation is not finished.
pub const UNFINISHED_GENESIS_FILE: &str = "genesis.unfinished";
/// The name of the log's directory in the aperture's directory.
pub const LOG_DIRECTORY: &str = "log";

/// A creation that has started. [`Creation::finish`] makes it an aperture.
pub(crate) struct Creation<'a> {
    root: &'a Path,
}

impl<'a> Creation<'a> {
    /// Claims `root`, which has to be an empty directory, and stores
    /// `genesis` there under its unfinished name.
    pub(crate) fn start(root: &'a Path, genesis: &FileGenesis) -> Result<Self, OpenError> {
        if fs::read_dir(root)?.next().is_some() {
            return Err(OpenError::NotEmpty);
        }
        // Two creations can both find the directory empty. One gets the name.
        let mut record = match File::create_new(root.join(UNFINISHED_GENESIS_FILE)) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpenError::NotEmpty)
            }
            record => record?,
        };
        record.write_all(&genesis.encode())?;
        record.sync_all()?;
        fs::create_dir(root.join(LOG_DIRECTORY))?;
        sync_directory(root)?;
        Ok(Self { root })
    }

    pub(crate) fn log(&self) -> PathBuf {
        self.root.join(LOG_DIRECTORY)
    }

    /// Gives the record its final name. Called when the log is on disk.
    pub(crate) fn finish(self) -> Result<(), OpenError> {
        fs::rename(
            self.root.join(UNFINISHED_GENESIS_FILE),
            self.root.join(GENESIS_FILE),
        )?;
        sync_directory(self.root)?;
        Ok(())
    }
}

/// Reads the genesis stored in `root` and names the log beside it. Creates
/// nothing.
pub(crate) fn read(root: &Path) -> Result<(FileGenesis, PathBuf), OpenError> {
    let stored = match fs::read(root.join(GENESIS_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(if root.join(UNFINISHED_GENESIS_FILE).try_exists()? {
                OpenError::CreationUnfinished
            } else {
                OpenError::NotCreated
            });
        }
        stored => stored?,
    };
    let genesis = FileGenesis::decode(&stored)?;
    let log = root.join(LOG_DIRECTORY);
    if log.is_dir() {
        Ok((genesis, log))
    } else {
        Err(OpenError::LogMissing)
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}
