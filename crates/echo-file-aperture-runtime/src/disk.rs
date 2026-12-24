// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! How the files of an aperture reach the disk. A test puts one that fails
//! in the place of any sync, of the genesis record, the directory or the log.

use std::fs::File;
use std::io;
use std::path::Path;

use warp_core::TrustedRuntimeWalConfig;

/// Syncs a file or a directory.
type Sync = dyn Fn(&File) -> io::Result<()>;

pub(crate) struct Disk {
    pub(crate) sync: Box<Sync>,
    /// Names the log in a directory.
    pub(crate) log: Box<dyn Fn(&Path) -> TrustedRuntimeWalConfig>,
}

impl Default for Disk {
    fn default() -> Self {
        Self {
            sync: Box::new(File::sync_all),
            log: Box::new(|path| TrustedRuntimeWalConfig::filesystem(path)),
        }
    }
}

impl Disk {
    pub(crate) fn sync_directory(&self, path: &Path) -> io::Result<()> {
        (self.sync)(&File::open(path)?)
    }
}
