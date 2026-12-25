//! The host network moves under a session: an address is renewed, a cable
//! replugged, a VPN comes up, forwarding is taken over. The kernel then
//! drops routes and proxy ARP entries that depended on it. [`repair`] puts
//! back exactly what the session made, and claims a NAT phone's new ways out
//! in its record, so undo needs to know nothing else.

use std::net::Ipv4Addr;

use anyhow::Result;
use routedroid_helper_ipc::IfName;
use tracing::info;

use crate::env::Env;
use crate::forwarding;
use crate::kernel::{Egress, HostRoute, Kernel, Link};
use crate::plan::{Path, Plan};
use crate::policy::Uplinks;
use crate::records::{Record, Records};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Good,
    /// The LAN interface has no address; it may get its old one back.
    Waiting,
    /// The session is built on an address the host has given up for another.
    Moved(String),
}

/// What the watcher remembers between looks.
#[derive(Debug, Clone)]
pub struct Watched {
    pub record: Record,
    /// What the firewall's guard was last set to.
    pub guard: Option<Vec<IfName>>,
}

impl Watched {
    pub fn new(record: Record) -> Self {
        Self {
            record,
            guard: None,
        }
    }
}

/// Idempotent.
pub fn repair<K: Kernel>(env: &Env<K>, plan: &Plan, watched: &mut Watched) -> Result<Health> {
    let kernel = &env.kernel;
    if let Path::Nat { uplinks, .. } = plan.path() {
        follow(env, uplinks, &mut watched.record)?;
    }
    let wanted = forwarding::guarded(kernel, &watched.record)?;
    if watched.guard.as_ref() != Some(&wanted) {
        kernel.set_guard(&plan.firewall(), &wanted)?;
        info!(on = ?wanted, "forwarding guard");
        watched.guard = Some(wanted);
    }
    match plan.path() {
        Path::Lan { lan_if, egress } => lan(kernel, plan, lan_if, egress),
        Path::Nat { .. } => {
            route(kernel, plan, plan.phone_ip())?;
            Ok(Health::Good)
        }
    }
}

/// Claim the ways out that appeared, and keep them all forwarding: a
/// recreated interface starts over.
fn follow<K: Kernel>(env: &Env<K>, uplinks: &Uplinks, record: &mut Record) -> Result<()> {
    let kernel = &env.kernel;
    let present = forwarding::present(kernel, uplinks)?;
    if present.iter().any(|name| !record.claimed(name)) {
        let records = Records::lock(&env.state_dir)?;
        // Otherwise it is being undone: nothing may be claimed any more.
        if !records.contains(record.session) {
            return Ok(());
        }
        let mut others = records.readable()?;
        others.retain(|r| r.session != record.session);
        let mut next = record.clone();
        forwarding::claim(kernel, &others, &mut next.uplinks, uplinks)?;
        records.write(&next)?;
        *record = next;
    }
    for name in present {
        forwarding::turn_on(kernel, &name)?;
    }
    Ok(())
}

fn lan(kernel: &impl Kernel, plan: &Plan, lan_if: &IfName, egress: &Egress) -> Result<Health> {
    let phone_ip = plan.phone_ip();
    // The keeper's socket reports an interface that went away.
    let Some(lan) = kernel.link(lan_if)?.filter(|lan| lan.up) else {
        return Ok(Health::Waiting);
    };
    if kernel.restore_egress(egress, lan.index)? {
        info!(phone = %phone_ip, "egress restored");
    }
    let mut proxies = kernel.proxies()?.into_iter();
    if !proxies.any(|p| p.index == lan.index && p.addr == phone_ip) {
        kernel.add_proxy(lan.index, phone_ip)?;
        info!(phone = %phone_ip, "proxy ARP restored");
    }

    let mut held = kernel.addresses()?;
    held.retain(|a| a.index == lan.index);
    if !held.iter().any(|a| a.addr == plan.host_ip()) {
        return Ok(match held.first() {
            None => Health::Waiting,
            Some(now) => Health::Moved(format!(
                "this computer's address on {lan_if} changed from {} to {}",
                plan.host_ip(),
                now.addr
            )),
        });
    }
    route(kernel, plan, phone_ip)?;
    Ok(Health::Good)
}

fn route(kernel: &impl Kernel, plan: &Plan, phone_ip: Ipv4Addr) -> Result<()> {
    let ours = |link: &Link| link.alias == Some(plan.session().tag());
    if let Some(tun) = kernel.link(&plan.request().tun)?.filter(ours) {
        let route = HostRoute {
            dst: phone_ip,
            oif: tun.index,
            src: plan.host_ip(),
        };
        if !kernel.routes()?.iter().any(|r| route.matches(r)) {
            kernel.add_route(&route)?;
            info!(phone = %phone_ip, "route restored");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
