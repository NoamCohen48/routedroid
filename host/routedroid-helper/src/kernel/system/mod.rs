//! The production [`Kernel`]: rtnetlink for links, addresses, neighbours,
//! routes and rules; the `nft` binary for the firewall; `/proc/sys` for sysctls.

use std::net::Ipv4Addr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use routedroid_dhcp::Held;
use routedroid_helper_ipc::IfName;

use super::{
    Address, Egress, Firewall, ForwardDrop, HostRoute, Kernel, Link, NftTable, Proxy, Route, Rule,
};

mod chains;
mod command;
mod egress;
mod forwarding;
mod link;
mod monitor;
mod neighbourhood;
mod netlink;
mod nft;
mod proxy;
mod route;
mod rule;
mod ruleset;
mod tun;

pub use monitor::Monitor;
pub use tun::{AsyncTun, Device};

pub struct System {
    nft: PathBuf,
}

impl System {
    pub fn new() -> Result<Self> {
        Ok(Self {
            nft: command::locate(nft::CANDIDATES).context("find nft")?,
        })
    }
}

impl Kernel for System {
    type Tun = Device;

    fn link(&self, name: &IfName) -> Result<Option<Link>> {
        link::find(name)
    }

    fn links(&self) -> Result<Vec<Link>> {
        link::all()
    }

    fn addresses(&self) -> Result<Vec<Address>> {
        neighbourhood::addresses()
    }

    fn neighbours(&self, index: u32) -> Result<Vec<Ipv4Addr>> {
        neighbourhood::neighbours(index)
    }

    fn routes(&self) -> Result<Vec<Route>> {
        route::all()
    }

    fn rules(&self) -> Result<Vec<Rule>> {
        rule::all()
    }

    fn create_tun(&self, name: &IfName, alias: &str, mtu: u32) -> Result<Device> {
        let device = Device::create(name)?;
        // The fd keeps the name ours, so this lookup cannot find someone else's link.
        let index = link::find(name)?
            .with_context(|| format!("TUN {name} vanished after creation"))?
            .index;
        link::configure(index, alias, mtu)?;
        Ok(device)
    }

    fn add_address(&self, index: u32, addr: Ipv4Addr) -> Result<()> {
        link::add_address(index, addr)
    }

    fn add_route(&self, route: &HostRoute) -> Result<()> {
        route::add(route)
    }

    fn add_egress(&self, egress: &Egress, lan_index: u32) -> Result<()> {
        egress::add(egress, lan_index)
    }

    fn restore_egress(&self, egress: &Egress, lan_index: u32) -> Result<bool> {
        egress::restore(egress, lan_index)
    }

    fn proxies(&self) -> Result<Vec<Proxy>> {
        proxy::all()
    }

    fn add_proxy(&self, index: u32, addr: Ipv4Addr) -> Result<()> {
        proxy::add(index, addr)
    }

    fn delete_proxy(&self, index: u32, addr: Ipv4Addr) -> Result<()> {
        proxy::delete(index, addr)
    }

    fn delete_egress(&self, phone_ip: Ipv4Addr) -> Result<()> {
        egress::delete(phone_ip)
    }

    fn create_firewall(&self, firewall: &Firewall) -> Result<()> {
        nft::create(&self.nft, firewall)
    }

    fn set_guard(&self, firewall: &Firewall, guarded: &[IfName]) -> Result<()> {
        nft::set_guard(&self.nft, firewall, guarded)
    }

    fn nft_table(&self, name: &str) -> Result<Option<NftTable>> {
        nft::find(&self.nft, name)
    }

    fn nft_tables(&self) -> Result<Vec<(String, NftTable)>> {
        nft::all(&self.nft)
    }

    fn forward_drops(&self) -> Result<Vec<ForwardDrop>> {
        chains::forward_drops(&self.nft)
    }

    fn delete_nft_table(&self, handle: u64) -> Result<()> {
        nft::delete(&self.nft, handle)
    }

    fn release_lease(&self, lease: &Held) -> Result<()> {
        routedroid_dhcp::release_now(lease)
    }

    fn forwarding(&self, ifname: &IfName) -> Result<Option<String>> {
        forwarding::read(ifname)
    }

    fn set_forwarding(&self, ifname: &IfName, value: &str) -> Result<()> {
        forwarding::write(ifname, value)
    }

    fn forwards(&self) -> Result<bool> {
        forwarding::host()
    }
}
