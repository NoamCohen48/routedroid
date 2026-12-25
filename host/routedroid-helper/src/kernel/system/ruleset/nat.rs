//! What a NAT phone may forward: anything from its address out of its
//! allowed interfaces, and only replies back in.

use std::net::Ipv4Addr;

use routedroid_helper_ipc::TUN_PREFIX;

use crate::kernel::Firewall;
use crate::policy::Uplinks;

/// `oifname { "a", "b" } `, or nothing for any interface.
fn matching(key: &str, uplinks: &Uplinks) -> String {
    let Uplinks::Only(names) = uplinks else {
        return String::new();
    };
    let names: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    format!("{key} {{ {} }} ", names.join(", "))
}

pub fn forward(fw: &Firewall, uplinks: &Uplinks) -> String {
    let Firewall { tun, phone_ip, .. } = fw;
    let (out, back) = (matching("oifname", uplinks), matching("iifname", uplinks));
    // Phones do not reach each other. The MSS is clamped to the way out,
    // which for a VPN is smaller than the phone's MTU.
    format!(
        r#"        iifname "{tun}" udp sport 67 counter drop
        iifname "{tun}" udp dport 67 counter drop
        iifname "{tun}" oifname "{TUN_PREFIX}*" counter drop
        iifname "{tun}" tcp flags syn tcp option maxseg size set rt mtu
        iifname "{tun}" ip saddr {phone_ip} {out}counter accept
        {back}oifname "{tun}" ip daddr {phone_ip} ct state established,related counter accept
"#
    )
}

pub fn masquerade(phone_ip: Ipv4Addr) -> String {
    format!(
        r#"    chain srcnat {{
        type nat hook postrouting priority srcnat; policy accept;
        ip saddr {phone_ip} oifname != "{TUN_PREFIX}*" counter masquerade
    }}
"#
    )
}
