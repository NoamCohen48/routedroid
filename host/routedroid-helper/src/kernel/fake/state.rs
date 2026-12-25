//! The fake kernel's objects, and the one side effect that spans them:
//! removing a link takes its routes and sysctls with it.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

use routedroid_dhcp::Held;

use crate::kernel::{Address, Firewall, ForwardDrop, Link, LinkKind, NftTable, Proxy, Route, Rule};
use crate::op::{Leaf, SysctlKey};

#[derive(Default)]
pub struct State {
    pub links: BTreeMap<String, Link>,
    pub addresses: Vec<Address>,
    pub neighbours: Vec<(u32, Ipv4Addr)>,
    pub routes: Vec<Route>,
    pub rules: Vec<Rule>,
    pub proxies: Vec<Proxy>,
    pub tables: BTreeMap<String, (NftTable, Firewall)>,
    /// The tables whose guard is on.
    pub guarded: BTreeSet<String>,
    /// The host firewall's forward chains that drop by default.
    pub forward_drops: Vec<ForwardDrop>,
    /// Values of existing interfaces' keys; unset ones read as "0".
    pub sysctls: BTreeMap<SysctlKey, String>,
    pub forwards: bool,
    /// Reboots so far.
    pub boots: u32,
    /// Every lease RELEASEd, in order.
    pub released: Vec<Held>,
    /// Names of trait methods that fail until removed.
    pub failing: BTreeSet<&'static str>,
    next_index: u32,
    pub(super) next_handle: u64,
}

impl State {
    /// An Ethernet link, up, with carrier.
    pub fn add_link(&mut self, name: &str, alias: Option<&str>) -> u32 {
        self.next_index += 1;
        let link = Link {
            index: self.next_index,
            name: name.to_owned(),
            alias: alias.map(str::to_owned),
            kind: LinkKind::Ethernet,
            up: true,
            carrier: true,
            master: None,
        };
        self.links.insert(name.to_owned(), link);
        self.next_index
    }

    /// `sysctl net.ipv4.ip_forward=1`: every interface forwards.
    pub fn forward_everywhere(&mut self) {
        self.forwards = true;
        for name in self.links.keys() {
            let name = routedroid_helper_ipc::IfName::new(name).unwrap();
            let key = SysctlKey::new(name, Leaf::Forwarding);
            self.sysctls.insert(key, "1".into());
        }
    }

    pub(super) fn remove_link(&mut self, index: u32) {
        let Some(name) = self
            .links
            .iter()
            .find(|(_, l)| l.index == index)
            .map(|(n, _)| n.clone())
        else {
            return;
        };
        self.links.remove(&name);
        self.routes.retain(|r| r.oif != Some(index));
        self.proxies.retain(|p| p.index != index);
        self.sysctls.retain(|key, _| key.ifname.as_str() != name);
    }
}
