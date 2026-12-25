//! A NAT phone's addresses: the host's is the subnet's first, the phone's
//! any other that is free. The subnet must be nobody else's: an address of
//! this host, or a route as narrow as it, would be shadowed by the phones.

use std::net::Ipv4Addr;

use anyhow::{Context, Result, ensure};

use super::Facts;
use crate::kernel::{MAIN_TABLE, ROUTE_PROTOCOL, Route};
use crate::policy::{Cidr, mask};

fn host_of(subnet: Cidr) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(subnet.network()) + 1)
}

/// The host's address and the phone's.
pub fn addresses(
    subnet: Cidr,
    wanted: Option<Ipv4Addr>,
    facts: &Facts,
) -> Result<(Ipv4Addr, Ipv4Addr)> {
    let host = host_of(subnet);
    let clash = |addr: Ipv4Addr| subnet.contains(addr) && addr != host;
    if let Some(held) = facts.addresses.iter().find(|a| clash(a.addr)) {
        anyhow::bail!(
            "the NAT subnet {subnet} holds this host's {}: set another `subnet` under [nat]",
            held.addr
        );
    }
    let overlaps = |r: &&Route| {
        r.table == MAIN_TABLE
            && r.protocol != ROUTE_PROTOCOL
            && r.prefix >= subnet.prefix()
            && subnet.contains(r.dst)
    };
    if let Some(route) = facts.routes.iter().find(overlaps) {
        anyhow::bail!(
            "the NAT subnet {subnet} is in use (route to {}/{}): set another `subnet` under [nat]",
            route.dst,
            route.prefix
        );
    }
    let phone = match wanted {
        None => free(subnet, &facts.routes, &[])?,
        Some(ip) => {
            let part = u32::from(ip) & !mask(subnet.prefix());
            ensure!(
                subnet.contains(ip) && ip != host && part != 0 && part != !mask(subnet.prefix()),
                "{ip} is not a phone address of the NAT subnet {subnet}"
            );
            ensure!(!routed(&facts.routes, ip), "{ip} already has a host route");
            ip
        }
    };
    Ok((host, phone))
}

fn routed(routes: &[Route], ip: Ipv4Addr) -> bool {
    routes
        .iter()
        .any(|r| r.prefix == 32 && r.dst == ip && r.table == MAIN_TABLE)
}

/// The lowest address after the host's that no phone has.
pub fn free(subnet: Cidr, routes: &[Route], used: &[Ipv4Addr]) -> Result<Ipv4Addr> {
    let network = u32::from(subnet.network());
    let broadcast = network | !mask(subnet.prefix());
    (network + 2..broadcast)
        .map(Ipv4Addr::from)
        .find(|ip| !used.contains(ip) && !routed(routes, *ip))
        .with_context(|| format!("no address is left in the NAT subnet {subnet}"))
}
