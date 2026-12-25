//! The options a connection is made with, shared by `start` and `remember`.
//! Left out, an option is not sent: the daemon fills it in from what is
//! remembered for the phone, else its own default.

use std::net::Ipv4Addr;
use std::time::Duration;

use clap::Args;
use routedroid_ipc::{DnsChoice, Phone, StartRequest};

#[derive(Debug, Args)]
pub struct Options {
    /// LAN interface the phone joins (see `routedroid interfaces`); by
    /// default the remembered one, else the one the policy allows.
    #[arg(long)]
    pub lan_if: Option<String>,
    /// Instead of joining a LAN, share this computer's connections through
    /// NAT, out of any interface the policy allows.
    #[arg(long, conflicts_with = "lan_if")]
    pub nat: bool,
    /// Address the phone gets: on the LAN, leased by DHCP when left out; with
    /// NAT, a free one of the NAT subnet.
    #[arg(long)]
    pub phone_ip: Option<Ipv4Addr>,
    /// Packet MTU offered to the phone.
    #[arg(long)]
    pub mtu: Option<u32>,
    /// DNS server for the phone (repeatable); by default the lease's servers,
    /// else the LAN's gateway; with NAT, this computer's servers.
    #[arg(long = "dns", conflicts_with = "no_dns")]
    pub dns: Vec<Ipv4Addr>,
    /// Give the phone no DNS server at all.
    #[arg(long)]
    pub no_dns: bool,
    /// How long an unplugged phone keeps its address and connection while
    /// it comes back, e.g. `5m`; `0` ends the connection at once.
    #[arg(long, value_parser = routedroid_ipc::duration)]
    pub reconnect_wait: Option<Duration>,
}

impl Options {
    pub fn dns(&self) -> Option<DnsChoice> {
        match (self.no_dns, self.dns.as_slice()) {
            (true, _) => Some(DnsChoice::None),
            (false, []) => None,
            (false, servers) => Some(DnsChoice::Servers(servers.to_vec())),
        }
    }

    pub fn reconnect_secs(&self) -> Option<u64> {
        self.reconnect_wait.map(whole_secs)
    }

    /// `phone` with every option given here in place of its own.
    pub fn onto(&self, mut phone: Phone) -> Phone {
        // Choosing one way drops the other, and the address that went with it.
        if let Some(lan_if) = &self.lan_if {
            if std::mem::take(&mut phone.nat) {
                phone.phone_ip = None;
            }
            phone.lan_if = Some(lan_if.clone());
        } else if self.nat {
            if !std::mem::replace(&mut phone.nat, true) {
                phone.phone_ip = None;
            }
            phone.lan_if = None;
        }
        phone.phone_ip = self.phone_ip.or(phone.phone_ip);
        phone.mtu = self.mtu.or(phone.mtu);
        phone.dns = self.dns().or(phone.dns);
        phone.reconnect_secs = self.reconnect_secs().or(phone.reconnect_secs);
        phone
    }
}

/// What `start` and `connect` share: everything about a new connection but
/// which phone, and what to do once it is accepted.
#[derive(Debug, Args)]
pub struct Attach {
    #[command(flatten)]
    pub options: Options,
    /// TUN interface name (phoneN); the daemon picks a free one by default.
    #[arg(long)]
    pub tun: Option<String>,
    /// How long the app has to connect after launch, e.g. `90s` or `2m`.
    #[arg(long, value_parser = routedroid_ipc::duration)]
    pub connect_timeout: Option<Duration>,
    /// Start over a network ADB serial (host:port or mDNS). Untested: once
    /// the phone's traffic goes through the PC, ADB over the network may cut out.
    #[arg(long)]
    pub allow_network_adb: bool,
    /// Remember this phone and these options, and connect it whenever it is
    /// plugged in (`routedroid forget` undoes it).
    #[arg(long)]
    pub remember: bool,
    /// Call the phone NAME from now on (remembers it, as --remember does).
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,
}

impl Attach {
    pub fn request(&self, serial: Option<String>) -> StartRequest {
        StartRequest {
            serial,
            lan_if: self.options.lan_if.clone(),
            nat: self.options.nat,
            phone_ip: self.options.phone_ip,
            tun: self.tun.clone(),
            mtu: self.options.mtu,
            dns: self.options.dns(),
            connect_timeout_secs: self.connect_timeout.map(whole_secs),
            reconnect_secs: self.options.reconnect_secs(),
            allow_network_adb: self.allow_network_adb,
        }
    }

    pub fn remembers(&self) -> bool {
        self.remember || self.name.is_some()
    }
}

/// Rounded up: a sub-second wait still means "a moment", not "none".
pub fn whole_secs(wait: Duration) -> u64 {
    wait.as_secs() + u64::from(wait.subsec_nanos() > 0)
}

#[cfg(test)]
mod tests;
