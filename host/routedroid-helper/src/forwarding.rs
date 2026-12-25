//! Forwarding on the LAN interface, the one thing sessions share. The first
//! session there notes what it was, later ones copy that note, and the last
//! one out puts it back, but only if it is still Routedroid's doing.

use anyhow::{Context, Result};
use routedroid_helper_ipc::IfName;
use serde::{Deserialize, Serialize};

use crate::kernel::Kernel;
use crate::records::Record;

/// The only value Routedroid ever turns forwarding to.
pub const ON: &str = "1";

/// How forwarding was before Routedroid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    /// The LAN interface's own setting.
    value: String,
    /// Whether the host as a whole forwarded.
    host: bool,
}

impl Baseline {
    /// `others` are the sessions there already are.
    pub fn read(kernel: &impl Kernel, others: &[Record], lan_if: &IfName) -> Result<Self> {
        if let Some(other) = others.iter().find(|r| r.lan_if == *lan_if) {
            return Ok(other.lan_forwarding.clone());
        }
        Ok(Self {
            value: kernel
                .forwarding(lan_if)?
                .with_context(|| format!("{lan_if} does not exist"))?,
            host: kernel.forwards()?,
        })
    }

    /// Whether the interface forwards because of Routedroid alone, so that
    /// nobody else is served by it. The value cannot tell: when something
    /// turns on forwarding for the whole host (Docker, libvirt, an
    /// administrator), every interface reads "1" too, and from then on needs
    /// it. One interface's own setting changed from "1" to "1" leaves no
    /// trace, and still counts as Routedroid's.
    pub fn is_ours(&self, kernel: &impl Kernel) -> Result<bool> {
        let taken_over = !self.host && kernel.forwards()?;
        Ok(self.value != ON && !taken_over)
    }

    pub fn restore(&self, kernel: &impl Kernel, lan_if: &IfName) -> Result<()> {
        // Otherwise the interface is gone, or the value someone else's.
        if kernel.forwarding(lan_if)?.as_deref() == Some(ON) && self.is_ours(kernel)? {
            kernel.set_forwarding(lan_if, &self.value)?;
        }
        Ok(())
    }
}

pub fn turn_on(kernel: &impl Kernel, ifname: &IfName) -> Result<()> {
    if kernel.forwarding(ifname)?.as_deref() == Some(ON) {
        return Ok(());
    }
    kernel.set_forwarding(ifname, ON)
}

#[cfg(test)]
mod tests;
