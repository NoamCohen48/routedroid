//! Links over rtnetlink: look up by name, list, configure.

use std::net::{IpAddr, Ipv4Addr};

use anyhow::{Context, Result};
use netlink_packet_core::{NLM_F_CREATE, NLM_F_EXCL};
use netlink_packet_route::address::{AddressAttribute, AddressMessage};
use netlink_packet_route::link::{
    InfoKind, LinkAttribute, LinkFlags, LinkInfo, LinkLayerType, LinkMessage,
};
use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};
use routedroid_helper_ipc::IfName;

use super::netlink;
use crate::kernel::{Link, LinkKind};

pub fn find(name: &IfName) -> Result<Option<Link>> {
    let mut request = LinkMessage::default();
    request
        .attributes
        .push(LinkAttribute::IfName(name.as_str().to_owned()));
    match netlink::get(RouteNetlinkMessage::GetLink(request)) {
        Ok(RouteNetlinkMessage::NewLink(reply)) => Ok(Some(parse(reply))),
        Ok(other) => anyhow::bail!("unexpected reply to RTM_GETLINK: {other:?}"),
        Err(e) if netlink::is_absent(&e) => Ok(None),
        Err(e) => Err(e).with_context(|| format!("look up link {name}")),
    }
}

pub fn all() -> Result<Vec<Link>> {
    let replies = netlink::dump(RouteNetlinkMessage::GetLink(LinkMessage::default()))
        .context("dump links")?;
    Ok(replies
        .into_iter()
        .filter_map(|reply| match reply {
            RouteNetlinkMessage::NewLink(message) => Some(parse(message)),
            _ => None,
        })
        .collect())
}

fn parse(message: LinkMessage) -> Link {
    let header = &message.header;
    let mut link = Link {
        index: header.index,
        name: String::new(),
        alias: None,
        kind: match header.link_layer_type {
            LinkLayerType::Loopback => LinkKind::Loopback,
            LinkLayerType::Ether => LinkKind::Ethernet,
            LinkLayerType::None => LinkKind::TunTap,
            _ => LinkKind::Other,
        },
        up: header.flags.contains(LinkFlags::Up),
        carrier: header.flags.contains(LinkFlags::LowerUp),
        master: None,
    };
    for attribute in message.attributes {
        match attribute {
            LinkAttribute::IfName(name) => link.name = name,
            LinkAttribute::IfAlias(alias) => link.alias = Some(alias),
            LinkAttribute::Controller(index) => link.master = Some(index),
            // A TAP is Ethernet at the link layer; only its kind tells.
            LinkAttribute::LinkInfo(infos)
                if infos
                    .iter()
                    .any(|info| matches!(info, LinkInfo::Kind(InfoKind::Tun))) =>
            {
                link.kind = LinkKind::TunTap;
            }
            _ => {}
        }
    }
    link
}

/// Set the alias and MTU and bring the link up, in one request.
pub fn configure(index: u32, alias: &str, mtu: u32) -> Result<()> {
    let mut request = LinkMessage::default();
    request.header.index = index;
    request.header.flags = LinkFlags::Up;
    request.header.change_mask = LinkFlags::Up;
    request
        .attributes
        .push(LinkAttribute::IfAlias(alias.to_owned()));
    request.attributes.push(LinkAttribute::Mtu(mtu));
    netlink::change(RouteNetlinkMessage::SetLink(request), 0)
        .with_context(|| format!("configure link #{index}"))
}

pub fn add_address(index: u32, addr: Ipv4Addr) -> Result<()> {
    let mut request = AddressMessage::default();
    request.header.family = AddressFamily::Inet;
    request.header.prefix_len = 32;
    request.header.index = index;
    request.attributes = vec![
        AddressAttribute::Local(IpAddr::V4(addr)),
        AddressAttribute::Address(IpAddr::V4(addr)),
    ];
    netlink::change(
        RouteNetlinkMessage::NewAddress(request),
        NLM_F_CREATE | NLM_F_EXCL,
    )
    .with_context(|| format!("add {addr}/32 to link #{index}"))
}
