//! Everything the helper asks of the kernel, as one trait: the production
//! [`System`] speaks rtnetlink, `nft` and `/proc/sys`; tests use `Fake`.
//! The trait is mechanism only. Which object belongs to which session, and
//! what to refuse, is decided by the callers (`plan`, `session`, `leftover`).
//!
//! Every query returns `Result`: "cannot tell" is an error, never "absent".

use std::net::Ipv4Addr;

use anyhow::Result;
use routedroid_dhcp::Held;
use routedroid_helper_ipc::IfName;

use crate::policy::Uplinks;

mod forward_drop;
mod system;

#[cfg(test)]
pub mod fake;

pub use system::{AsyncTun, Monitor, System};

pub use forward_drop::{ForwardDrop, HostFirewall};

/// Routedroid's rtnetlink route protocol number (`proto 82` in `ip route`),
/// outside the values iproute2 names in `rt_protos`.
pub const ROUTE_PROTOCOL: u8 = 82;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub index: u32,
    pub name: String,
    pub alias: Option<String>,
    pub kind: LinkKind,
    /// Administratively up (`IFF_UP`).
    pub up: bool,
    /// The lower layer is up (`IFF_LOWER_UP`): a cable, an association.
    pub carrier: bool,
    /// The bridge or bond this link is a port of.
    pub master: Option<u32>,
}

/// What a link is, as far as carrying a phone goes: proxy ARP needs a link
/// that speaks ARP, which TUN/TAP devices and loopback do not usefully.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Loopback,
    Ethernet,
    TunTap,
    /// Any other link layer (WireGuard, PPP, CAN, ...).
    Other,
}

/// One IPv4 address the host owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    pub index: u32,
    pub addr: Ipv4Addr,
    pub prefix: u8,
}

/// One IPv4 route, from any table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    pub table: u32,
    pub dst: Ipv4Addr,
    pub prefix: u8,
    pub gateway: Option<Ipv4Addr>,
    pub oif: Option<u32>,
    pub protocol: u8,
    /// The route's priority (`metric`): of two routes alike, the lower wins.
    pub metric: u32,
}

/// The kernel's main routing table (`RT_TABLE_MAIN`).
pub const MAIN_TABLE: u32 = 254;

/// One IPv4 policy-routing rule (`ip rule`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub priority: u32,
    pub table: u32,
    /// `from src/src_len`; `None` matches every source.
    pub src: Option<(Ipv4Addr, u8)>,
    pub protocol: u8,
}

/// Where a phone's own traffic is routed: rule `from phone_ip/32 lookup
/// table` at [`EGRESS_PRIORITY`], and in `table` only the LAN (its subnet
/// and, if known, its gateway) over an `unreachable` default at the highest
/// metric, so nothing the phone sends follows another interface's route,
/// not even once the LAN's own routes are gone. Rule and routes carry
/// [`ROUTE_PROTOCOL`]; undo removes exactly those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Egress {
    pub phone_ip: Ipv4Addr,
    pub table: u32,
    pub lan_net: Ipv4Addr,
    pub prefix: u8,
    pub gateway: Option<Ipv4Addr>,
}

/// Ahead of `main` (32766) and of the rules VPN clients install in the
/// thousands, behind `local` (0), so the host's own addresses stay local.
pub const EGRESS_PRIORITY: u32 = 1082;

impl Egress {
    /// The rule that sends `phone_ip`'s traffic to its table, which is the
    /// address as a number.
    pub fn rule(phone_ip: Ipv4Addr) -> Rule {
        Rule {
            priority: EGRESS_PRIORITY,
            table: u32::from(phone_ip),
            src: Some((phone_ip, 32)),
            protocol: ROUTE_PROTOCOL,
        }
    }
}

/// The session's `/32` towards the phone. Installed with [`ROUTE_PROTOCOL`];
/// it goes with the TUN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostRoute {
    pub dst: Ipv4Addr,
    pub oif: u32,
    pub src: Ipv4Addr,
}

impl HostRoute {
    pub fn matches(&self, route: &Route) -> bool {
        route.dst == self.dst
            && route.prefix == 32
            && route.oif == Some(self.oif)
            && route.protocol == ROUTE_PROTOCOL
    }
}

/// One IPv4 proxy ARP entry (`ip neigh show proxy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proxy {
    pub index: u32,
    pub addr: Ipv4Addr,
    /// [`ROUTE_PROTOCOL`] on Routedroid's own.
    pub protocol: u8,
}

/// How a session's phone reaches the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Via {
    /// On the LAN of this interface.
    Lan(IfName),
    /// Behind this host, masqueraded out of these.
    Nat(Uplinks),
}

/// What the session firewall is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firewall {
    pub tun: IfName,
    pub via: Via,
    pub phone_ip: Ipv4Addr,
    pub host_ip: Ipv4Addr,
    /// Written as the table's comment: the owner tag.
    pub tag: String,
}

/// Per-session table, so sessions on one LAN interface never share rules.
pub fn table_name(tun: &IfName) -> String {
    format!("routedroid_{tun}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NftTable {
    /// Unique for the network namespace's lifetime, unlike the name.
    pub handle: u64,
    pub comment: Option<String>,
}

pub trait Kernel: Send + Sync + 'static {
    /// Owns the TUN: the interface exists while this value does.
    type Tun: Send + 'static;

    fn link(&self, name: &IfName) -> Result<Option<Link>>;
    fn links(&self) -> Result<Vec<Link>>;
    fn addresses(&self) -> Result<Vec<Address>>;
    /// Addresses the kernel currently believes are on-link neighbours of `index`.
    fn neighbours(&self, index: u32) -> Result<Vec<Ipv4Addr>>;
    fn routes(&self) -> Result<Vec<Route>>;
    fn rules(&self) -> Result<Vec<Rule>>;

    /// A new TUN (fails if the name exists), alias-tagged, with `mtu`, up.
    fn create_tun(&self, name: &IfName, alias: &str, mtu: u32) -> Result<Self::Tun>;

    /// Give the TUN at `index` the host's address, as a /32; it goes with
    /// the TUN.
    fn add_address(&self, index: u32, addr: Ipv4Addr) -> Result<()>;

    /// Fails if any route for the destination already exists (no replace).
    fn add_route(&self, route: &HostRoute) -> Result<()>;

    /// The table's routes (via `lan_index`), then the rule; fails if the
    /// rule or any of the routes exists.
    fn add_egress(&self, egress: &Egress, lan_index: u32) -> Result<()>;
    /// Remove `phone_ip`'s rule and table, as far as they are Routedroid's;
    /// absent ones are fine.
    fn delete_egress(&self, phone_ip: Ipv4Addr) -> Result<()>;

    /// Add whatever part of the egress is missing, replacing nothing;
    /// whether anything was.
    fn restore_egress(&self, egress: &Egress, lan_index: u32) -> Result<bool>;

    fn proxies(&self) -> Result<Vec<Proxy>>;
    /// Answer ARP for `addr` on `index`; fails if an entry exists.
    fn add_proxy(&self, index: u32, addr: Ipv4Addr) -> Result<()>;
    /// Remove Routedroid's own entry; an absent one is fine.
    fn delete_proxy(&self, index: u32, addr: Ipv4Addr) -> Result<()>;

    /// Create `inet routedroid_<tun>` atomically, its guard off; fails if
    /// the table exists.
    fn create_firewall(&self, firewall: &Firewall) -> Result<()>;
    /// What arrives on these interfaces reaches only phones through this
    /// host: forwarding that Routedroid turned on opens no other way.
    /// Replaces the list; empty turns the guard off.
    fn set_guard(&self, firewall: &Firewall, guarded: &[IfName]) -> Result<()>;
    fn nft_table(&self, name: &str) -> Result<Option<NftTable>>;
    /// Every `inet` table, by name.
    fn nft_tables(&self) -> Result<Vec<(String, NftTable)>>;
    /// The host's own IPv4 forward-hook chains with policy drop whose
    /// table does not already let `phone*` through both ways.
    fn forward_drops(&self) -> Result<Vec<ForwardDrop>>;
    fn delete_nft_table(&self, handle: u64) -> Result<()>;

    /// RELEASE a DHCP lease from its record. Fire and forget: the server
    /// sends no reply, and one that never hears it lets the lease expire.
    fn release_lease(&self, lease: &Held) -> Result<()>;

    /// The interface's own IPv4 `forwarding`; `None` when it does not exist
    /// (any more).
    fn forwarding(&self, ifname: &IfName) -> Result<Option<String>>;
    fn set_forwarding(&self, ifname: &IfName, value: &str) -> Result<()>;
    /// Whether the host as a whole forwards IPv4 (`net.ipv4.ip_forward`).
    fn forwards(&self) -> Result<bool>;
}
