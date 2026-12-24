// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The directory of a filesystem log, held open.
//!
//! A path names whatever is there at the moment it is used. After a change of
//! the working directory, a retargeted symbolic link or a renamed directory
//! that can be another log than the one whose lock is held. So the root is
//! resolved once, and every later path is relative to the open directory.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use cap_fs_ext::{DirExt, MetadataExt};
#[cfg(not(target_arch = "wasm32"))]
use cap_std::{
    ambient_authority,
    fs::{Dir, Metadata, OpenOptions},
};

/// An open log directory. Its paths are relative to it, and one that leads out
/// of it, also through a symbolic link, is an error.
#[derive(Debug)]
pub(super) struct LogDirectory {
    #[cfg(not(target_arch = "wasm32"))]
    dir: Dir,
    #[cfg(target_arch = "wasm32")]
    unsupported: std::convert::Infallible,
}

/// What an entry of a directory is itself. A link is not what it leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryKind {
    File,
    Directory,
    /// A link, or something that is neither.
    Other,
}

/// Answers `None` where the error says that there is no such entry.
fn if_present<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl LogDirectory {
    /// Opens the directory at `root`, or answers `None` if there is none.
    pub(super) fn open(root: &Path) -> io::Result<Option<Self>> {
        // An empty path is the working directory everywhere else in a join.
        let root = if root.as_os_str().is_empty() {
            Path::new(".")
        } else {
            root
        };
        let dir = if_present(Dir::open_ambient_dir(root, ambient_authority()))?;
        Ok(dir.map(|dir| Self { dir }))
    }

    pub(super) fn exists(&self, path: &Path) -> io::Result<bool> {
        Ok(if_present(self.dir.metadata(path))?.is_some())
    }

    /// What the entry at `path` is, if there is one. No link is followed.
    pub(super) fn entry_kind(&self, path: &Path) -> io::Result<Option<EntryKind>> {
        let found = if_present(self.dir.symlink_metadata(path))?;
        Ok(found.map(|found| {
            if found.is_dir() {
                EntryKind::Directory
            } else if found.is_file() {
                EntryKind::File
            } else {
                EntryKind::Other
            }
        }))
    }

    /// Whether a file can be renamed between this directory and `directory` in
    /// it. That is not so if `directory` is a mount of its own. Changes
    /// nothing.
    pub(super) fn is_one_file_system_with(&self, directory: &Path) -> io::Result<bool> {
        let Some(found) = if_present(self.dir.metadata(directory))? else {
            return Ok(true);
        };
        if found.dev() != self.dir.dir_metadata()?.dev() {
            return Ok(false);
        }
        // Two mounts of one file system have one device number. Linux tells
        // them apart in a rename, before it looks for the entry. No entry has
        // a name of this length, so there is nothing to rename.
        let no_entry = "x".repeat(300);
        let renamed = self
            .dir
            .rename(&no_entry, &self.dir, directory.join(&no_entry));
        Ok(!renamed.is_err_and(|error| error.kind() == io::ErrorKind::CrossesDevices))
    }

    pub(super) fn length(&self, path: &Path) -> io::Result<u64> {
        Ok(self.dir.metadata(path)?.len())
    }

    pub(super) fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.dir.read(path)
    }

    /// The paths of the entries in `directory`, the log directory itself when
    /// it is empty. There are none in a directory that is missing.
    pub(super) fn entries(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        let Some(entries) = if_present(self.dir.read_dir(or_itself(directory)))? else {
            return Ok(Vec::new());
        };
        entries
            .map(|entry| Ok(directory.join(entry?.file_name())))
            .collect()
    }

    /// Opens a file that is there to append to it.
    pub(super) fn append(&self, path: &Path) -> io::Result<File> {
        self.open_with(path, OpenOptions::new().append(true))
    }

    /// Creates a file, or empties the one that is there.
    pub(super) fn create_or_replace(&self, path: &Path) -> io::Result<File> {
        self.open_with(
            path,
            OpenOptions::new().write(true).create(true).truncate(true),
        )
    }

    /// Creates a file, and refuses if there is one.
    pub(super) fn create_new(&self, path: &Path) -> io::Result<File> {
        self.open_with(path, OpenOptions::new().write(true).create_new(true))
    }

    /// Opens a file to lock it, and creates it if there is none.
    pub(super) fn open_lock(&self, path: &Path) -> io::Result<File> {
        self.open_with(path, OpenOptions::new().read(true).write(true).create(true))
    }

    /// Whether `path` still leads to the open `file`.
    pub(super) fn leads_to(&self, path: &Path, file: &File) -> io::Result<bool> {
        let Some(found) = if_present(self.dir.metadata(path))? else {
            return Ok(false);
        };
        let held = Metadata::from_file(file)?;
        Ok((found.dev(), found.ino()) == (held.dev(), held.ino()))
    }

    /// Whether the open `directory` still is the entry at `path`.
    pub(super) fn leads_to_directory(&self, path: &Path, directory: &Self) -> io::Result<bool> {
        let Some(found) = if_present(self.dir.symlink_metadata(path))? else {
            return Ok(false);
        };
        let held = directory.dir.dir_metadata()?;
        Ok((found.dev(), found.ino()) == (held.dev(), held.ino()))
    }

    /// Opens a directory in this one, and refuses a link to one. It stays open
    /// under any other name, and after it was removed.
    pub(super) fn open_directory(&self, path: &Path) -> io::Result<Self> {
        Ok(Self {
            dir: self.dir.open_dir_nofollow(path)?,
        })
    }

    /// Creates a directory, and refuses if there is one.
    pub(super) fn create_new_directory(&self, path: &Path) -> io::Result<()> {
        self.dir.create_dir(path)
    }

    pub(super) fn create_directory(&self, path: &Path) -> io::Result<()> {
        self.dir.create_dir_all(path)
    }

    /// Renames `from` in this directory to `to` in `directory`.
    pub(super) fn rename_to(&self, from: &Path, directory: &Self, to: &Path) -> io::Result<()> {
        self.dir.rename(from, &directory.dir, to)
    }

    pub(super) fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.dir.remove_file(path)
    }

    /// Removes an empty directory.
    pub(super) fn remove_directory(&self, path: &Path) -> io::Result<()> {
        self.dir.remove_dir(path)
    }

    /// Syncs `directory`, the log directory itself when it is empty.
    ///
    /// The handle in `dir` can be one that only names the directory, which
    /// Linux does not sync. So the directory is opened for reading here.
    pub(super) fn sync(&self, directory: &Path) -> io::Result<()> {
        self.open_with(or_itself(directory), OpenOptions::new().read(true))?
            .sync_all()
    }

    fn open_with(&self, path: &Path, options: &OpenOptions) -> io::Result<File> {
        Ok(self.dir.open_with(path, options)?.into_std())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn or_itself(directory: &Path) -> &Path {
    if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    }
}

/// There is no filesystem log in a browser, so there is no such directory.
#[cfg(target_arch = "wasm32")]
impl LogDirectory {
    pub(super) fn open(_root: &Path) -> io::Result<Option<Self>> {
        if_present(Err(io::ErrorKind::Unsupported.into()))
    }
    pub(super) fn exists(&self, _path: &Path) -> io::Result<bool> {
        match self.unsupported {}
    }
    pub(super) fn entry_kind(&self, _path: &Path) -> io::Result<Option<EntryKind>> {
        match self.unsupported {}
    }
    pub(super) fn is_one_file_system_with(&self, _directory: &Path) -> io::Result<bool> {
        match self.unsupported {}
    }
    pub(super) fn remove_directory(&self, _path: &Path) -> io::Result<()> {
        match self.unsupported {}
    }
    pub(super) fn length(&self, _path: &Path) -> io::Result<u64> {
        match self.unsupported {}
    }
    pub(super) fn read(&self, _path: &Path) -> io::Result<Vec<u8>> {
        match self.unsupported {}
    }
    pub(super) fn entries(&self, _directory: &Path) -> io::Result<Vec<PathBuf>> {
        match self.unsupported {}
    }
    pub(super) fn append(&self, _path: &Path) -> io::Result<File> {
        match self.unsupported {}
    }
    pub(super) fn create_or_replace(&self, _path: &Path) -> io::Result<File> {
        match self.unsupported {}
    }
    pub(super) fn create_new(&self, _path: &Path) -> io::Result<File> {
        match self.unsupported {}
    }
    pub(super) fn open_lock(&self, _path: &Path) -> io::Result<File> {
        match self.unsupported {}
    }
    pub(super) fn leads_to(&self, _path: &Path, _file: &File) -> io::Result<bool> {
        match self.unsupported {}
    }
    pub(super) fn create_directory(&self, _path: &Path) -> io::Result<()> {
        match self.unsupported {}
    }
    pub(super) fn leads_to_directory(&self, _path: &Path, _directory: &Self) -> io::Result<bool> {
        match self.unsupported {}
    }
    pub(super) fn open_directory(&self, _path: &Path) -> io::Result<Self> {
        match self.unsupported {}
    }
    pub(super) fn create_new_directory(&self, _path: &Path) -> io::Result<()> {
        match self.unsupported {}
    }
    pub(super) fn rename_to(&self, _from: &Path, _directory: &Self, _to: &Path) -> io::Result<()> {
        match self.unsupported {}
    }
    pub(super) fn remove_file(&self, _path: &Path) -> io::Result<()> {
        match self.unsupported {}
    }
    pub(super) fn sync(&self, _directory: &Path) -> io::Result<()> {
        match self.unsupported {}
    }
}
