//! What each session changed that its tags cannot tell: which phone and LAN
//! it serves, what the LAN's forwarding was before, and the lease to give
//! back. One small file per session in a directory only root can read.
//!
//! The directory is on a tmpfs (`/run`): nothing recorded here outlives the
//! kernel state it describes, so nothing is synced to disk or compared across boots.
//!
//! [`Records`] is also the lock under which every session starts, ends and
//! is swept, across all helper processes. The kernel drops it with its
//! holder, so whoever holds it next finds each session either whole or dead.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::net::Ipv4Addr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use routedroid_dhcp::Held;
use routedroid_helper_ipc::IfName;
use rustix::fs::FlockOperation;
use serde::{Deserialize, Serialize};

use crate::forwarding::Baseline;
use crate::session_id::SessionId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub session: SessionId,
    pub tun: IfName,
    pub phone_ip: Ipv4Addr,
    /// The LAN and its forwarding before; `None` for a NAT phone.
    pub lan_if: Option<IfName>,
    pub lan_forwarding: Option<Baseline>,
    /// The interfaces a NAT phone's session turned forwarding on for. New
    /// ones are added as they appear.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uplinks: Vec<Claim>,
    pub lease: Option<Held>,
}

/// An interface whose forwarding a session uses, and how it was before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub interface: IfName,
    pub before: Baseline,
}

impl Record {
    /// Every interface whose forwarding this session holds.
    pub fn claims(&self) -> impl Iterator<Item = (&IfName, &Baseline)> {
        let lan = self.lan_if.as_ref().zip(self.lan_forwarding.as_ref());
        let uplinks = self.uplinks.iter().map(|c| (&c.interface, &c.before));
        lan.into_iter().chain(uplinks)
    }

    pub fn claimed(&self, interface: &IfName) -> bool {
        self.claims().any(|(name, _)| name == interface)
    }
}

/// The locked directory. Locking blocks: holders keep it for a moment.
pub struct Records {
    dir: PathBuf,
    lock: File,
}

impl Records {
    pub fn lock(dir: &Path) -> Result<Self> {
        // Only the leaf is private: its parent also holds the public socket.
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("create {}", dir.display()))?;
        let path = dir.join(".lock");
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("open {}", path.display()))?;
        rustix::fs::flock(&lock, FlockOperation::LockExclusive)
            .with_context(|| format!("lock {}", path.display()))?;
        Ok(Self {
            dir: dir.to_owned(),
            lock,
        })
    }

    /// Every record, each with its own outcome, so that one unreadable file
    /// never hides the others.
    pub fn all(&self) -> Result<Vec<(PathBuf, Result<Record>)>> {
        let entries =
            fs::read_dir(&self.dir).with_context(|| format!("read {}", self.dir.display()))?;
        let mut paths = entries
            .map(|entry| Ok(entry?.path()))
            .collect::<io::Result<Vec<_>>>()?;
        paths.retain(|path| path.extension().is_some_and(|e| e == "json"));
        paths.sort();
        Ok(paths
            .into_iter()
            .map(|path| (path.clone(), read(&path)))
            .collect())
    }

    pub fn readable(&self) -> Result<Vec<Record>> {
        Ok(self
            .all()?
            .into_iter()
            .filter_map(|(_, r)| r.ok())
            .collect())
    }

    /// Whole or not at all: a crash halfway leaves only a `.tmp`,
    /// which nothing reads.
    pub fn write(&self, record: &Record) -> Result<()> {
        let path = self.path(record.session);
        let tmp = path.with_extension("tmp");
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .with_context(|| format!("open {}", tmp.display()))?;
        serde_json::to_writer(&mut file, record)
            .with_context(|| format!("write {}", tmp.display()))?;
        fs::rename(&tmp, &path).with_context(|| format!("rename {}", tmp.display()))
    }

    pub fn get(&self, session: SessionId) -> Result<Record> {
        read(&self.path(session))
    }

    pub fn contains(&self, session: SessionId) -> bool {
        self.path(session).exists()
    }

    pub fn remove(&self, session: SessionId) -> Result<()> {
        let path = self.path(session);
        fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))
    }

    fn path(&self, session: SessionId) -> PathBuf {
        self.dir.join(format!("{session}.json"))
    }
}

impl Drop for Records {
    /// Explicitly: a child between fork and exec shares the open file, and
    /// closing ours alone would leave the lock with it for that moment.
    fn drop(&mut self) {
        let _ = rustix::fs::flock(&self.lock, FlockOperation::Unlock);
    }
}

fn read(path: &Path) -> Result<Record> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
}

#[cfg(test)]
mod tests;
