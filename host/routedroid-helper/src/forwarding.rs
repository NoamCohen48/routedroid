//! Forwarding on the interfaces phones' traffic arrives on (the LAN, or a
//! NAT phone's ways out), the one thing sessions share. The first
//! session there notes what it was, later ones copy that note, and the last
//! one out puts it back, but only if it is still Routedroid's doing.

use anyhow::{Context, Result};
use routedroid_helper_ipc::{IfName, TUN_PREFIX};
use serde::{Deserialize, Serialize};

use crate::kernel::{Kernel, LinkKind};
use crate::policy::Uplinks;
use crate::records::{Claim, Record};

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
        let mut claims = others.iter().flat_map(Record::claims);
        if let Some((_, before)) = claims.find(|(name, _)| *name == lan_if) {
            return Ok(before.clone());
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

/// The links a NAT phone's replies may arrive on: those its interfaces
/// allow. Forwarding is per arriving interface, so each needs it.
pub fn present(kernel: &impl Kernel, uplinks: &Uplinks) -> Result<Vec<IfName>> {
    let links = kernel.links()?.into_iter();
    Ok(links
        .filter(|l| l.kind != LinkKind::Loopback && l.master.is_none())
        .filter(|l| !l.name.starts_with(TUN_PREFIX) && uplinks.allows(&l.name))
        .filter_map(|l| IfName::new(l.name).ok())
        .collect())
}

/// Note what forwarding was on every interface `held` does not have yet;
/// whether there was any.
pub fn claim(
    kernel: &impl Kernel,
    others: &[Record],
    held: &mut Vec<Claim>,
    uplinks: &Uplinks,
) -> Result<bool> {
    let mut claimed = false;
    for interface in present(kernel, uplinks)? {
        if held.iter().all(|c| c.interface != interface) {
            let before = Baseline::read(kernel, others, &interface)?;
            held.push(Claim { interface, before });
            claimed = true;
        }
    }
    Ok(claimed)
}

/// The claimed interfaces that forward because of Routedroid alone.
pub fn guarded(kernel: &impl Kernel, record: &Record) -> Result<Vec<IfName>> {
    let mut out = Vec::new();
    for (interface, before) in record.claims() {
        if before.is_ours(kernel)? {
            out.push(interface.clone());
        }
    }
    Ok(out)
}

pub fn turn_on(kernel: &impl Kernel, ifname: &IfName) -> Result<()> {
    if kernel.forwarding(ifname)?.as_deref() == Some(ON) {
        return Ok(());
    }
    kernel.set_forwarding(ifname, ON)
}

#[cfg(test)]
mod tests;
