//! Proxy ARP entries over rtnetlink (`ip neigh add proxy ADDR dev LAN`).
//! Unlike the `proxy_arp` sysctl, which answers for every address the host
//! would route elsewhere, an entry answers for one. The kernel drops an
//! interface's entries when it goes down or loses its carrier.

use std::net::Ipv4Addr;

use anyhow::{Context, Result, ensure};
use netlink_packet_core::NLM_F_CREATE;
use netlink_packet_route::neighbour::{
    NeighbourAddress, NeighbourAttribute, NeighbourFlags, NeighbourMessage, NeighbourState,
};
use netlink_packet_route::route::RouteProtocol;
use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};

use super::netlink;
use crate::kernel::{Proxy, ROUTE_PROTOCOL};

pub fn all() -> Result<Vec<Proxy>> {
    let request = RouteNetlinkMessage::GetNeighbour(header(0));
    let replies = netlink::dump(request).context("dump proxy ARP entries")?;
    Ok(replies.iter().filter_map(parse).collect())
}

fn parse(reply: &RouteNetlinkMessage) -> Option<Proxy> {
    let RouteNetlinkMessage::NewNeighbour(message) = reply else {
        return None;
    };
    let mut protocol = 0;
    let mut addr = None;
    for attribute in &message.attributes {
        match attribute {
            NeighbourAttribute::Destination(NeighbourAddress::Inet(dst)) => addr = Some(*dst),
            NeighbourAttribute::Protocol(p) => protocol = (*p).into(),
            _ => {}
        }
    }
    Some(Proxy {
        index: message.header.ifindex,
        addr: addr?,
        protocol,
    })
}

/// The kernel takes an existing entry over in silence, so look first.
pub fn add(index: u32, addr: Ipv4Addr) -> Result<()> {
    let taken = all()?.iter().any(|p| p.index == index && p.addr == addr);
    ensure!(!taken, "a proxy ARP entry for {addr} already exists");
    let mut message = entry(index, addr);
    let protocol = RouteProtocol::from(ROUTE_PROTOCOL);
    message
        .attributes
        .push(NeighbourAttribute::Protocol(protocol));
    netlink::change(RouteNetlinkMessage::NewNeighbour(message), NLM_F_CREATE)
        .with_context(|| format!("add proxy ARP for {addr} on #{index}"))
}

pub fn delete(index: u32, addr: Ipv4Addr) -> Result<()> {
    let ours = Proxy {
        index,
        addr,
        protocol: ROUTE_PROTOCOL,
    };
    if !all()?.contains(&ours) {
        return Ok(());
    }
    match netlink::change(RouteNetlinkMessage::DelNeighbour(entry(index, addr)), 0) {
        Err(e) if !netlink::is_absent(&e) => {
            Err(e).with_context(|| format!("delete proxy ARP for {addr} on #{index}"))
        }
        _ => Ok(()),
    }
}

fn entry(index: u32, addr: Ipv4Addr) -> NeighbourMessage {
    let mut message = header(index);
    message.header.state = NeighbourState::Permanent;
    message.attributes = vec![NeighbourAttribute::Destination(NeighbourAddress::Inet(
        addr,
    ))];
    message
}

fn header(index: u32) -> NeighbourMessage {
    let mut message = NeighbourMessage::default();
    message.header.family = AddressFamily::Inet;
    message.header.ifindex = index;
    message.header.flags = NeighbourFlags::Proxy;
    message
}
