// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The directory a durable aperture lives in.
//!
//! It holds the genesis record, with the name of the store, and the log. The record gets its final name
//! last, when the log beside it is on disk. So a directory with that name in
//! it was created completely. Opening makes that name durable before it gives
//! out an aperture, so a directory without it holds no save.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use echo_file_aperture::FileApertureIncarnation;

use crate::disk::Disk;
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
    disk: &'a Disk,
    root: &'a Path,
}

impl<'a> Creation<'a> {
    /// Claims `root`, which has to be an empty directory, and stores
    /// `genesis` there under its unfinished name.
    pub(crate) fn start(
        disk: &'a Disk,
        root: &'a Path,
        genesis: &FileGenesis,
        store: FileApertureIncarnation,
    ) -> Result<Self, OpenError> {
        if fs::read_dir(root)?.next().is_some() {
            return Err(OpenError::NotEmpty);
        }
        Self::claim(disk, root, genesis, store)
    }

    /// [`Creation::start`] after it found `root` empty.
    fn claim(
        disk: &'a Disk,
        root: &'a Path,
        genesis: &FileGenesis,
        store: FileApertureIncarnation,
    ) -> Result<Self, OpenError> {
        // Two creations can both find the directory empty. The log's
        // directory keeps its name from here on, so one of them gets it,
        // also when the other has finished in between.
        match fs::create_dir(root.join(LOG_DIRECTORY)) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpenError::NotEmpty)
            }
            claimed => claimed?,
        }
        let mut record = File::create_new(root.join(UNFINISHED_GENESIS_FILE))?;
        record.write_all(&genesis.encode(store))?;
        (disk.sync)(&record)?;
        disk.sync_directory(root)?;
        Ok(Self { disk, root })
    }

    pub(crate) fn log(&self) -> PathBuf {
        self.root.join(LOG_DIRECTORY)
    }

    /// Gives the record its final name. Refused while the log holds nothing.
    pub(crate) fn finish(self) -> Result<(), OpenError> {
        if fs::read_dir(self.log())?.next().is_none() {
            return Err(OpenError::LogMissing);
        }
        fs::rename(
            self.root.join(UNFINISHED_GENESIS_FILE),
            self.root.join(GENESIS_FILE),
        )?;
        self.disk.sync_directory(self.root)?;
        Ok(())
    }
}

/// Reads the genesis and the name of the store in `root`, and names the log
/// beside them. Creates nothing.
pub(crate) fn read(
    disk: &Disk,
    root: &Path,
) -> Result<(FileGenesis, FileApertureIncarnation, PathBuf), OpenError> {
    let stored = match fs::read(root.join(GENESIS_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A creation makes both and syncs them together, so a power loss
            // can leave either one.
            let started = root.join(LOG_DIRECTORY).try_exists()?
                || root.join(UNFINISHED_GENESIS_FILE).try_exists()?;
            return Err(if started {
                OpenError::CreationUnfinished
            } else {
                OpenError::NotCreated
            });
        }
        stored => stored?,
    };
    let (genesis, store) = FileGenesis::decode(&stored)?;
    // The creation can have stopped between the rename and its sync. A save
    // must not depend on a name that a power loss can undo.
    disk.sync_directory(root)?;
    let log = root.join(LOG_DIRECTORY);
    if log.is_dir() {
        Ok((genesis, store, log))
    } else {
        Err(OpenError::LogMissing)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use echo_file_aperture::FileBindingScope;

    use super::*;

    fn empty_directory(label: &str) -> PathBuf {
        let root = std::env::temp_dir();
        (0..1_000_000)
            .map(|ordinal| {
                root.join(format!(
                    "echo-file-aperture-runtime-{label}-{}-{ordinal}",
                    std::process::id()
                ))
            })
            .find(|path| match fs::create_dir(path) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
                Err(error) => panic!("{error}"),
            })
            .unwrap()
    }

    const STORE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);

    fn no_files() -> FileGenesis {
        FileGenesis::new(FileBindingScope::from_bytes([0x5C; 32]), Vec::new()).unwrap()
    }

    /// Both creators found the directory empty, and the other one finished
    /// before this one went on.
    #[test]
    fn a_late_creator_leaves_nothing_in_the_directory_of_another() {
        let root = empty_directory("late");
        let disk = Disk::default();
        fs::create_dir(root.join(LOG_DIRECTORY)).unwrap();
        fs::write(root.join(GENESIS_FILE), b"finished").unwrap();
        let late = Creation::claim(&disk, &root, &no_files(), STORE).map(drop);
        assert!(matches!(late, Err(OpenError::NotEmpty)), "{late:?}");
        assert!(!root.join(UNFINISHED_GENESIS_FILE).exists());
    }

    #[test]
    fn a_creation_does_not_finish_before_its_log_exists() {
        let root = empty_directory("early");
        let disk = Disk::default();
        let creation = Creation::start(&disk, &root, &no_files(), STORE).unwrap();
        let early = creation.finish();
        assert!(matches!(early, Err(OpenError::LogMissing)), "{early:?}");
        assert!(!root.join(GENESIS_FILE).exists());
    }
}
