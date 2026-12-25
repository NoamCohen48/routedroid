use routedroid_helper_ipc::IfName;

use super::*;
use crate::policy::Uplinks;

fn name(n: &str) -> IfName {
    IfName::new(n).unwrap()
}

fn firewall(via: Via) -> Firewall {
    Firewall {
        tun: name("phone0"),
        via,
        phone_ip: "10.0.0.5".parse().unwrap(),
        host_ip: "10.0.0.2".parse().unwrap(),
        tag: "routedroid:00000000000000ab".into(),
    }
}

fn lan() -> Firewall {
    firewall(Via::Lan(name("eno1")))
}

#[test]
fn the_guard_is_replaced_as_a_whole() {
    let off = "flush chain inet routedroid_phone0 guard\n";
    assert_eq!(render_guard(&lan(), &[]), off);
    let on = render_guard(&lan(), &[name("eno1"), name("wg0")]);
    assert!(on.starts_with(off));
    assert!(on.contains(
        "guard meta nfproto ipv4 iifname \"eno1\" \
         oifname != \"phone*\" oifname != \"eno1\" counter drop\n"
    ));
    assert_eq!(on.lines().count(), 3);
}

#[test]
fn creates_a_tagged_table_that_mentions_only_the_session() {
    let rules = render(&lan());
    assert!(rules.starts_with(
        "create table inet routedroid_phone0 { comment \"routedroid:00000000000000ab\"; }\n"
    ));
    assert_eq!(rules.matches("10.0.0.5").count(), 6);
    assert!(rules.contains("iifname \"phone0\" ip saddr != 10.0.0.5 counter drop"));
    assert!(rules.contains("ip saddr 10.0.0.5 ip daddr 10.0.0.2 counter accept"));
    assert!(!rules.contains("masquerade"));
    let dhcp = rules
        .find("udp sport 67 udp dport 68 counter drop")
        .unwrap();
    let forward = rules
        .find("oifname \"phone0\" ip daddr 10.0.0.5 counter accept")
        .unwrap();
    assert!(
        dhcp < forward,
        "DHCP is dropped before forwarding is accepted"
    );
}

#[test]
fn a_nat_phone_leaves_only_through_its_interfaces() {
    let uplinks = Uplinks::Only(vec![name("eno1"), name("wg0")]);
    let rules = render(&firewall(Via::Nat(uplinks)));
    assert!(rules.contains("ip saddr 10.0.0.5 oifname { \"eno1\", \"wg0\" } counter accept"));
    assert!(rules.contains(
        "iifname { \"eno1\", \"wg0\" } oifname \"phone0\" ip daddr 10.0.0.5 \
         ct state established,related counter accept"
    ));
    assert!(rules.contains("ip saddr 10.0.0.5 oifname != \"phone*\" counter masquerade"));
    assert!(rules.contains("iifname \"phone0\" ip saddr 10.0.0.5 counter accept"));
}

#[test]
fn a_nat_phone_with_any_interface_is_not_limited_to_one() {
    let rules = render(&firewall(Via::Nat(Uplinks::Any)));
    assert!(rules.contains("iifname \"phone0\" ip saddr 10.0.0.5 counter accept"));
    let isolate = rules.find("oifname \"phone*\" counter drop").unwrap();
    let out = rules.find("masquerade").unwrap();
    assert!(isolate < out);
}
