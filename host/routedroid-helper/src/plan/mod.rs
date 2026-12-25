//! What a `Start` will do, decided before anything is touched: the request
//! is checked against the operator's policy and the kernel's current state,
//! and every refusal happens here, with a reason, not halfway through.

use std::net::Ipv4Addr;

use anyhow::{Result, bail, ensure};
use routedroid_dhcp::Held;
use routedroid_helper_ipc::IfName;

use crate::kernel::{Egress, Firewall, Kernel};
use crate::policy::Policy;
use crate::records::Record;
use crate::session_id::SessionId;
use crate::survey::unsuitable;

mod address;
mod egress;
mod facts;

pub use address::exclusions;
pub use facts::Facts;

pub use routedroid_helper_ipc::MTU_RANGE;
pub use routedroid_helper_ipc::TUN_PREFIX;

/// The controller's `Start`, already type-checked by the IPC layer, with
/// the phone's address settled: the requested one, or the leased one with
/// its lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub lan_if: IfName,
    pub phone_ip: Ipv4Addr,
    /// Must be the TUN's name if `exact_tun`, else only the first choice.
    pub tun: IfName,
    pub exact_tun: bool,
    pub mtu: u32,
    pub lease: Option<Held>,
    /// The lease's router: the phone's gateway, if it is on the LAN.
    pub router: Option<Ipv4Addr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    session: SessionId,
    request: Request,
    host_ip: Ipv4Addr,
    lan_prefix: u8,
    egress: Egress,
}

impl Plan {
    pub fn build(
        session: SessionId,
        request: Request,
        policy: &Policy,
        facts: &Facts,
    ) -> Result<Self> {
        let Request {
            lan_if,
            phone_ip,
            tun,
            exact_tun,
            mtu,
            lease,
            router,
        } = &request;
        let phone_ip = *phone_ip;
        ensure!(
            tun.as_str().starts_with(TUN_PREFIX),
            "TUN name must start with {TUN_PREFIX:?}"
        );
        ensure!(tun != lan_if, "TUN and LAN interface are the same");
        ensure!(
            MTU_RANGE.contains(mtu),
            "MTU {mtu} is outside {MTU_RANGE:?}"
        );
        match lease {
            None => policy.check(lan_if, phone_ip)?,
            Some(held) => {
                ensure!(
                    held.address == phone_ip && held.iface == lan_if.as_str(),
                    "the lease is for {} on {}, not {phone_ip} on {lan_if}",
                    held.address,
                    held.iface
                );
                policy.check_leased(lan_if, phone_ip)?;
            }
        }
        let Some(lan) = &facts.lan else {
            bail!("{lan_if} does not exist")
        };
        if let Some(reason) = unsuitable(lan, &[]) {
            bail!("{lan_if} cannot carry phones: {reason}");
        }
        ensure!(!exact_tun || !facts.tun_exists, "{tun} already exists");
        let host = address::check(phone_ip, lan_if, lan.index, facts)?;
        let egress = egress::plan(phone_ip, *router, lan.index, &host, facts)?;

        Ok(Self {
            session,
            host_ip: host.addr,
            lan_prefix: host.prefix,
            egress,
            request,
        })
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn host_ip(&self) -> Ipv4Addr {
        self.host_ip
    }

    pub fn lan_prefix(&self) -> u8 {
        self.lan_prefix
    }

    /// The phone's gateway on the LAN; `None` confines it to the LAN.
    pub fn gateway(&self) -> Option<Ipv4Addr> {
        self.egress.gateway
    }

    pub fn egress(&self) -> &Egress {
        &self.egress
    }

    /// Take the first free `phoneN` instead if the TUN's name is taken and
    /// need not be kept. Right under the lock: several users' daemons, each
    /// knowing only its own phones, all ask for `phone0`.
    pub fn settle_tun(&mut self, kernel: &impl Kernel, others: &[Record]) -> Result<()> {
        let links = kernel.links()?;
        let taken = |name: &IfName| {
            links.iter().any(|link| link.name == name.as_str())
                || others.iter().any(|other| other.tun == *name)
        };
        if !self.request.exact_tun && taken(&self.request.tun) {
            self.request.tun = (0..)
                .filter_map(|n| IfName::new(format!("{TUN_PREFIX}{n}")).ok())
                .find(|name| !taken(name))
                .expect("a free phoneN");
        }
        Ok(())
    }

    pub fn firewall(&self) -> Firewall {
        let Request {
            lan_if,
            phone_ip,
            tun,
            ..
        } = self.request.clone();
        Firewall {
            tun,
            lan_if,
            phone_ip,
            host_ip: self.host_ip,
            tag: self.session.tag(),
        }
    }
}

#[cfg(test)]
impl Plan {
    /// Ask for `tun`, or whatever is free.
    pub fn prefer_tun(&mut self, tun: &str) {
        self.request.tun = IfName::new(tun).unwrap();
        self.request.exact_tun = false;
    }
}

#[cfg(test)]
mod tests;
