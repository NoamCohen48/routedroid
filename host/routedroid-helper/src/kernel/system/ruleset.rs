//! The session firewall as one `nft -f` transaction. `create
//! table` fails if the table exists, so a leftover is never merged into;
//! the comment carries the owner tag. Deny-first: only phone<->LAN
//! forwarding and phone<->host traffic for exactly one address pass. DHCP
//! is the helper's business, never the phone's: a renewal ACK unicast to the
//! phone's address must not be forwarded to it, and the phone may neither
//! serve nor ask for leases.
//!
//! The `guard` chain starts empty. It is filled while the LAN interface
//! forwards only because of Routedroid: everything the LAN sends through
//! this host is then dropped unless it goes to a phone. Traffic from the LAN
//! back to the LAN is a bridge's own (with `br_netfilter`), not a way in.
//!
//! A NAT phone's table differs only in what it forwards: out of its allowed
//! interfaces, replies back, and a masquerade.

use routedroid_helper_ipc::{IfName, TUN_PREFIX};

use crate::kernel::{Firewall, Via, table_name};

mod nat;

pub fn render(fw: &Firewall) -> String {
    let Firewall {
        tun,
        via,
        phone_ip,
        host_ip,
        tag,
    } = fw;
    let table = table_name(tun);
    // A NAT phone talks to this computer at whichever of its addresses.
    let (to_host, forward, masquerade) = match via {
        Via::Lan(lan_if) => (
            format!(" ip daddr {host_ip}"),
            lan_forward(fw, lan_if),
            String::new(),
        ),
        Via::Nat(uplinks) => (
            String::new(),
            nat::forward(fw, uplinks),
            nat::masquerade(*phone_ip),
        ),
    };
    format!(
        r#"create table inet {table} {{ comment "{tag}"; }}
table inet {table} {{
    chain raw_prerouting {{
        type filter hook prerouting priority -300; policy accept;
        iifname "{tun}" ip saddr != {phone_ip} counter drop
    }}
    chain input {{
        type filter hook input priority -10; policy accept;
        iifname "{tun}" ip saddr {phone_ip}{to_host} counter accept
        iifname "{tun}" counter drop
    }}
    chain forward {{
        type filter hook forward priority -10; policy accept;
{forward}        iifname "{tun}" counter drop
        oifname "{tun}" counter drop
    }}
    chain guard {{
        type filter hook forward priority -11; policy accept;
    }}
    chain postrouting {{
        type filter hook postrouting priority -10; policy accept;
        oifname "{tun}" ip daddr != {phone_ip} counter drop
    }}
    chain output {{
        type filter hook output priority -10; policy accept;
        oifname "{tun}" ip daddr {phone_ip} counter accept
        oifname "{tun}" meta nfproto ipv4 counter drop
    }}
{masquerade}}}
"#
    )
}

fn lan_forward(fw: &Firewall, lan_if: &IfName) -> String {
    let Firewall { tun, phone_ip, .. } = fw;
    format!(
        r#"        iifname "{lan_if}" oifname "{tun}" udp sport 67 udp dport 68 counter drop
        iifname "{tun}" udp sport 67 counter drop
        iifname "{tun}" udp dport 67 counter drop
        iifname "{tun}" oifname "{lan_if}" ip saddr {phone_ip} counter accept
        iifname "{lan_if}" oifname "{tun}" ip daddr {phone_ip} counter accept
"#
    )
}

pub fn render_guard(fw: &Firewall, guarded: &[IfName]) -> String {
    let table = table_name(&fw.tun);
    let mut script = format!("flush chain inet {table} guard\n");
    for name in guarded {
        script += &format!(
            "add rule inet {table} guard meta nfproto ipv4 iifname \"{name}\" \
             oifname != \"{TUN_PREFIX}*\" oifname != \"{name}\" counter drop\n"
        );
    }
    script
}

#[cfg(test)]
mod tests;
