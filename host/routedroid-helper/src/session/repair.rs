//! The host network moves under a session: an address is renewed, a cable
//! replugged, forwarding taken over. The kernel then drops routes and proxy
//! ARP entries that depended on it. [`repair`] puts back exactly what the
//! journal already records, so undo needs to know nothing new.

use anyhow::Result;
use tracing::info;

use super::step::owned_link;
use crate::env::Env;
use crate::kernel::{HostRoute, Kernel};
use crate::plan::Plan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Good,
    /// The LAN interface has no address; it may get its old one back.
    Waiting,
    /// The session is built on an address the host has given up for another.
    Moved(String),
}

/// Idempotent. `guard` is what the firewall's guard was last set to.
pub fn repair<K: Kernel>(env: &Env<K>, plan: &Plan, guard: &mut Option<bool>) -> Result<Health> {
    let kernel = &env.kernel;
    let request = plan.request();
    let (lan_if, phone_ip) = (&request.lan_if, request.phone_ip);
    let wanted = env.claims.forwarding_is_ours(kernel, lan_if)?;
    if *guard != Some(wanted) {
        kernel.set_guard(&plan.firewall(), wanted)?;
        *guard = Some(wanted);
        info!(%lan_if, on = wanted, "LAN forwarding guard");
    }

    // The keeper's socket reports an interface that went away.
    let Some(lan) = kernel.link(lan_if)?.filter(|lan| lan.up) else {
        return Ok(Health::Waiting);
    };
    if kernel.restore_egress(plan.egress(), lan.index)? {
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
    if let Some(tun) = owned_link(kernel, &request.tun, plan.session())? {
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
    Ok(Health::Good)
}

#[cfg(test)]
mod tests;
