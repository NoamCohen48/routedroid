//! What a `Start` will do, decided before anything is touched: the request
//! is checked against the operator's policy and the kernel's current state,
//! and every refusal happens here, with a reason, not halfway through.

use std::net::Ipv4Addr;

use anyhow::{Context, Result, bail, ensure};
use routedroid_dhcp::Held;
use routedroid_helper_ipc::{IfName, Uplink};

use crate::kernel::{Egress, Firewall, Kernel, Via};
use crate::policy::{Cidr, Policy, Uplinks};
use crate::records::Record;
use crate::session_id::SessionId;
use crate::survey::unsuitable;

mod address;
mod egress;
mod facts;
mod nat;

pub use address::exclusions;
pub use facts::Facts;

pub use routedroid_helper_ipc::MTU_RANGE;
pub use routedroid_helper_ipc::TUN_PREFIX;

/// The controller's `Start`, already type-checked by the IPC layer, with
/// a LAN phone's address settled: the requested one, or the leased one with
/// its lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub link: Uplink,
    /// `None` only behind NAT: the plan takes a free one.
    pub phone_ip: Option<Ipv4Addr>,
    /// Must be the TUN's name if `exact_tun`, else only the first choice.
    pub tun: IfName,
    pub exact_tun: bool,
    pub mtu: u32,
    pub lease: Option<Held>,
    /// The lease's router: the phone's gateway, if it is on the LAN.
    pub router: Option<Ipv4Addr>,
}

/// How the phone reaches the network, as decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    Lan {
        lan_if: IfName,
        egress: Egress,
    },
    /// The host routes and masquerades its traffic; `subnet` is where its
    /// private address is from.
    Nat {
        uplinks: Uplinks,
        subnet: Cidr,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    session: SessionId,
    request: Request,
    phone_ip: Ipv4Addr,
    host_ip: Ipv4Addr,
    prefix: u8,
    path: Path,
}

impl Plan {
    pub fn build(
        session: SessionId,
        request: Request,
        policy: &Policy,
        facts: &Facts,
    ) -> Result<Self> {
        let Request {
            tun,
            exact_tun,
            mtu,
            ..
        } = &request;
        ensure!(
            tun.as_str().starts_with(TUN_PREFIX),
            "TUN name must start with {TUN_PREFIX:?}"
        );
        ensure!(
            MTU_RANGE.contains(mtu),
            "MTU {mtu} is outside {MTU_RANGE:?}"
        );
        ensure!(!exact_tun || !facts.tun_exists, "{tun} already exists");
        match &request.link {
            Uplink::Lan { interface } => {
                let lan_if = interface.clone();
                Self::lan(session, request, lan_if, policy, facts)
            }
            Uplink::Nat => {
                let nat = policy.nat().context(NAT_NOT_ALLOWED)?;
                let uplinks = nat.uplinks()?;
                let subnet = nat.subnet();
                let (host_ip, phone_ip) = nat::addresses(subnet, request.phone_ip, facts)?;
                Ok(Self {
                    session,
                    phone_ip,
                    host_ip,
                    prefix: subnet.prefix(),
                    path: Path::Nat { uplinks, subnet },
                    request,
                })
            }
        }
    }

    fn lan(
        session: SessionId,
        request: Request,
        lan_if: IfName,
        policy: &Policy,
        facts: &Facts,
    ) -> Result<Self> {
        let phone_ip = request.phone_ip.context("a LAN phone needs its address")?;
        ensure!(request.tun != lan_if, "TUN and LAN interface are the same");
        match &request.lease {
            None => policy.check(&lan_if, phone_ip)?,
            Some(held) => {
                ensure!(
                    held.address == phone_ip && held.iface == lan_if.as_str(),
                    "the lease is for {} on {}, not {phone_ip} on {lan_if}",
                    held.address,
                    held.iface
                );
                policy.check_leased(&lan_if, phone_ip)?;
            }
        }
        let Some(lan) = &facts.lan else {
            bail!("{lan_if} does not exist")
        };
        if let Some(reason) = unsuitable(lan, &[]) {
            bail!("{lan_if} cannot carry phones: {reason}");
        }
        let host = address::check(phone_ip, &lan_if, lan.index, facts)?;
        let egress = egress::plan(phone_ip, request.router, lan.index, &host, facts)?;
        Ok(Self {
            session,
            phone_ip,
            host_ip: host.addr,
            prefix: host.prefix,
            path: Path::Lan { lan_if, egress },
            request,
        })
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn phone_ip(&self) -> Ipv4Addr {
        self.phone_ip
    }

    pub fn host_ip(&self) -> Ipv4Addr {
        self.host_ip
    }

    /// The LAN's prefix length, or the NAT subnet's.
    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// The phone's gateway on the LAN; `None` confines it to the LAN, and
    /// says nothing about a NAT phone.
    pub fn gateway(&self) -> Option<Ipv4Addr> {
        match &self.path {
            Path::Lan { egress, .. } => egress.gateway,
            Path::Nat { .. } => None,
        }
    }

    /// What must be settled under the lock, against the other sessions: a
    /// TUN name that need not be kept gives way to the first free `phoneN`
    /// (several users' daemons, each knowing only its own phones, all ask
    /// for `phone0`), and a NAT address nobody asked for to a free one.
    pub fn settle(&mut self, kernel: &impl Kernel, others: &[Record]) -> Result<()> {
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
        if let Path::Nat { subnet, .. } = &self.path
            && self.request.phone_ip.is_none()
        {
            let used: Vec<Ipv4Addr> = others.iter().map(|other| other.phone_ip).collect();
            let routes = kernel.routes()?;
            self.phone_ip = nat::free(*subnet, &routes, &used)?;
        }
        Ok(())
    }

    pub fn firewall(&self) -> Firewall {
        Firewall {
            tun: self.request.tun.clone(),
            via: match &self.path {
                Path::Lan { lan_if, .. } => Via::Lan(lan_if.clone()),
                Path::Nat { uplinks, .. } => Via::Nat(uplinks.clone()),
            },
            phone_ip: self.phone_ip,
            host_ip: self.host_ip,
            tag: self.session.tag(),
        }
    }
}

const NAT_NOT_ALLOWED: &str = "the policy does not allow NAT phones (no [nat] in it; \
                               `sudo routedroid setup --nat` adds one)";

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
