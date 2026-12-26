// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Each synchronized replacement is one whole verified prefix.
use super::{digest, Error, Fence, Hash, Path};
use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
};

const MAGIC: &[u8] = b"EORLM001";
const MAX_BYTES: usize = 64 * 1024 * 1024;
const LOG: &str = "realm.wal";

pub(super) enum Command {
    Transfer(Fence),
    Propose {
        fence: Fence,
        attempt: Hash,
        at: usize,
        bytes: Vec<u8>,
    },
    Resolve {
        fence: Fence,
        outcome: Hash,
        bytes: Vec<u8>,
    },
}
fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], Error> {
    let (head, tail) = input.split_first_chunk().ok_or(Error::Evidence)?;
    *input = tail;
    Ok(*head)
}
impl Command {
    pub(super) fn into_bytes(self) -> Vec<u8> {
        match self {
            Self::Transfer(_) => Vec::new(),
            Self::Propose { bytes, .. } | Self::Resolve { bytes, .. } => bytes,
        }
    }
    pub(super) fn encode(&self) -> Result<Vec<u8>, Error> {
        let (tag, fence) = match self {
            Self::Transfer(fence) => (0, fence),
            Self::Propose { fence, .. } => (1, fence),
            Self::Resolve { fence, .. } => (2, fence),
        };
        let mut buf = vec![tag];
        buf.extend(fence.realm);
        buf.extend(fence.epoch.to_be_bytes());
        let bytes = match self {
            Self::Transfer(_) => return Ok(buf),
            Self::Propose {
                attempt, at, bytes, ..
            } => {
                buf.extend(attempt);
                buf.extend((*at as u64).to_be_bytes());
                bytes
            }
            Self::Resolve { outcome, bytes, .. } => {
                buf.extend(outcome);
                bytes
            }
        };
        buf.extend(
            u32::try_from(bytes.len())
                .map_err(|_| Error::Evidence)?
                .to_be_bytes(),
        );
        buf.extend(bytes);
        Ok(buf)
    }

    fn decode(input: &mut &[u8]) -> Result<Self, Error> {
        let [tag] = take(input)?;
        let fence = Fence {
            realm: take(input)?,
            epoch: u64::from_be_bytes(take(input)?),
        };
        if tag == 0 {
            return Ok(Self::Transfer(fence));
        }
        let key = take(input)?;
        let at = match tag {
            1 => Some(
                usize::try_from(u64::from_be_bytes(take(input)?)).map_err(|_| Error::Evidence)?,
            ),
            2 => None,
            _ => return Err(Error::Evidence),
        };
        let size = u32::from_be_bytes(take(input)?) as usize;
        let bytes = input.split_off(..size).ok_or(Error::Evidence)?.to_vec();
        Ok(match at {
            Some(at) => Self::Propose {
                fence,
                attempt: key,
                at,
                bytes,
            },
            None => Self::Resolve {
                fence,
                outcome: key,
                bytes,
            },
        })
    }
}
type Records = Vec<(Command, Hash)>;
pub(super) struct Wal {
    _lock: File,
    path: PathBuf,
    image: Vec<u8>,
    failed: bool,
}
impl Wal {
    pub(super) fn open(path: &Path, create: bool, genesis: Hash) -> Result<(Self, Records), Error> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create_new(create)
            .open(path.join("realm.lock"))?;
        lock.try_lock().map_err(std::io::Error::from)?;
        let mut wal = Self {
            _lock: lock,
            path: path.to_owned(),
            image: Vec::new(),
            failed: false,
        };
        let mut records = Vec::new();
        let log = path.join(LOG);
        if create {
            if log.try_exists()? {
                return Err(Error::Evidence);
            }
            wal.publish(MAGIC, genesis)?;
        } else {
            if log.metadata()?.len() > MAX_BYTES as u64 {
                return Err(Error::Evidence);
            }
            wal.image = fs::read(log)?;
            let end = wal.image.len().checked_sub(32).ok_or(Error::Evidence)?;
            let (prefix, seal) = wal.image.split_at(end);
            if digest(b"wal-image", &[prefix]) != seal {
                return Err(Error::Evidence);
            }
            wal.image.truncate(end);
            let mut input = wal
                .image
                .as_slice()
                .strip_prefix(MAGIC)
                .ok_or(Error::Evidence)?;
            if take::<32>(&mut input)? != genesis {
                return Err(Error::Evidence);
            }
            while !input.is_empty() {
                records.push((Command::decode(&mut input)?, take(&mut input)?));
            }
        }
        Ok((wal, records))
    }

    pub(super) fn check(&self) -> Result<(), Error> {
        if self.failed {
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    pub(super) fn publish(&mut self, record: &[u8], stamp: Hash) -> Result<(), Error> {
        self.check()?;
        if self.image.len() + record.len() + 2 * stamp.len() > MAX_BYTES {
            return Err(Error::Unavailable);
        }
        self.failed = true;
        self.image.extend(record);
        self.image.extend(stamp);
        let tmp = self.path.join("realm.next");
        let mut file = File::create(&tmp)?;
        file.write_all(&self.image)?;
        file.write_all(&digest(b"wal-image", &[&self.image]))?;
        file.sync_all()?;
        fs::rename(tmp, self.path.join(LOG))?;
        File::open(&self.path)?.sync_all()?;
        self.failed = false;
        Ok(())
    }
}
