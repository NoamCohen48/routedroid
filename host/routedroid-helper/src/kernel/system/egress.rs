//! A phone's egress (see [`Egress`]): its table's routes, then its rule;
//! removed in the opposite order, each piece only if it is still there.

use std::net::Ipv4Addr;

use anyhow::{Context, Result};
use netlink_packet_core::{NLM_F_CREATE, NLM_F_EXCL};
use netlink_packet_route::route::{
    RouteAddress, RouteAttribute, RouteHeader, RouteMessage, RouteProtocol, RouteScope, RouteType,
};
use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};

use super::{netlink, route, rule};
use crate::kernel::{Egress, ROUTE_PROTOCOL, Route};

pub fn add(egress: &Egress, lan_index: u32) -> Result<()> {
    for message in routes(egress, lan_index) {
        add_route(egress, message)?;
    }
    rule::add(&Egress::rule(egress.phone_ip))
}

/// Whether anything was missing.
pub fn restore(egress: &Egress, lan_index: u32) -> Result<bool> {
    let mut restored = false;
    for message in routes(egress, lan_index) {
        restored |= netlink::unless_exists(add_route(egress, message))?;
    }
    restored |= netlink::unless_exists(rule::add(&Egress::rule(egress.phone_ip)))?;
    Ok(restored)
}

fn add_route(egress: &Egress, message: RouteMessage) -> Result<()> {
    netlink::change(
        RouteNetlinkMessage::NewRoute(message),
        NLM_F_CREATE | NLM_F_EXCL,
    )
    .with_context(|| format!("add a route to table {}", egress.table))
}

/// The subnet first: the gateway's route needs it to resolve.
fn routes(egress: &Egress, lan_index: u32) -> Vec<RouteMessage> {
    let subnet = message(egress, egress.lan_net, egress.prefix, |m| {
        m.header.scope = RouteScope::Link;
        m.attributes.push(RouteAttribute::Oif(lan_index));
    });
    let mut routes = vec![subnet];
    if let Some(gateway) = egress.gateway {
        routes.push(message(egress, Ipv4Addr::UNSPECIFIED, 0, |m| {
            m.attributes
                .push(RouteAttribute::Gateway(RouteAddress::Inet(gateway)));
            m.attributes.push(RouteAttribute::Oif(lan_index));
        }));
    }
    routes.push(message(egress, Ipv4Addr::UNSPECIFIED, 0, |m| {
        m.header.kind = RouteType::Unreachable;
        m.attributes.push(RouteAttribute::Priority(u32::MAX));
    }));
    routes
}

pub fn delete(phone_ip: Ipv4Addr) -> Result<()> {
    let table = u32::from(phone_ip);
    rule::delete(&Egress::rule(phone_ip))?;
    for owned in route::all()?
        .iter()
        .filter(|r| r.table == table && r.protocol == ROUTE_PROTOCOL)
    {
        let mut message = selector(owned);
        message.header.scope = RouteScope::NoWhere;
        message.header.kind = RouteType::Unspec;
        match netlink::change(RouteNetlinkMessage::DelRoute(message), 0) {
            Ok(()) => {}
            Err(e) if netlink::is_absent(&e) => {}
            Err(e) => {
                return Err(e).with_context(|| {
                    format!("delete {}/{} from table {table}", owned.dst, owned.prefix)
                });
            }
        }
    }
    Ok(())
}

/// The fields every route of the egress shares, plus `fill`'s.
fn message(
    egress: &Egress,
    dst: Ipv4Addr,
    prefix: u8,
    fill: impl FnOnce(&mut RouteMessage),
) -> RouteMessage {
    let mut message = selector(&Route {
        table: egress.table,
        dst,
        prefix,
        gateway: None,
        oif: None,
        protocol: ROUTE_PROTOCOL,
        metric: 0,
    });
    message.header.scope = RouteScope::Universe;
    message.header.kind = RouteType::Unicast;
    fill(&mut message);
    message
}

/// Table (as the attribute: it is past 255), protocol and destination.
fn selector(route: &Route) -> RouteMessage {
    let mut message = RouteMessage::default();
    message.header.address_family = AddressFamily::Inet;
    message.header.table = RouteHeader::RT_TABLE_UNSPEC;
    message.header.protocol = RouteProtocol::from(ROUTE_PROTOCOL);
    message.header.destination_prefix_length = route.prefix;
    message.attributes = vec![RouteAttribute::Table(route.table)];
    if route.prefix > 0 {
        message
            .attributes
            .push(RouteAttribute::Destination(RouteAddress::Inet(route.dst)));
    }
    message
}
