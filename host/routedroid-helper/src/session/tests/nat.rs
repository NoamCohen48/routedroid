//! NAT phones: a private address on the TUN, forwarding wherever replies
//! may arrive, and nothing on any LAN.

use std::sync::Arc;

use crate::kernel::fake::Fake;
use crate::session::{Health, Session, Watched, repair};
use crate::test_util::Lab;

fn start(lab: &Lab, id: u64) -> Session<Fake> {
    let plan = lab.nat_plan(id, "\"*\"").unwrap();
    Session::start(Arc::clone(&lab.env), plan).unwrap()
}

fn forwarding(lab: &Lab, name: &str) -> Option<String> {
    lab.kernel.lock().forwarding.get(name).cloned()
}

#[test]
fn a_nat_phone_touches_no_lan_and_stop_restores_everything() {
    let lab = Lab::new();
    lab.kernel.lock().add_link("wg0", None);
    let baseline = lab.kernel.snapshot();
    let addresses = lab.kernel.lock().addresses.clone();
    let session = start(&lab, 1);
    {
        let state = lab.kernel.lock();
        let tun = state.links["phone0"].index;
        assert!(state.proxies.is_empty() && state.rules.is_empty());
        let host = state.addresses.iter().find(|a| a.index == tun).unwrap();
        assert_eq!(host.addr.to_string(), "10.82.0.1");
        assert_eq!(state.routes.len(), 1);
        assert_eq!(state.routes[0].dst.to_string(), "10.82.0.2");
        assert_eq!(state.guarded.len(), 1);
    }
    for name in ["lan0", "wg0", "phone0"] {
        assert_eq!(forwarding(&lab, name).as_deref(), Some("1"), "{name}");
    }
    session.stop().unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
    assert_eq!(lab.kernel.lock().addresses, addresses);
    assert_eq!(lab.recorded(), 0);
}

#[test]
fn each_phone_gets_an_address_of_its_own_and_the_last_one_restores() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    let first = start(&lab, 1);
    let second = start(&lab, 2);
    assert_eq!(second.plan().phone_ip().to_string(), "10.82.0.3");
    assert_eq!(second.plan().request().tun.as_str(), "phone1");
    first.stop().unwrap();
    assert_eq!(forwarding(&lab, "lan0").as_deref(), Some("1"));
    second.stop().unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
}

/// A VPN that comes up after the phone connected.
#[test]
fn a_new_interface_is_claimed_and_given_back() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    let session = start(&lab, 1);
    let mut watched = Watched::new(session.record().clone());
    let wg = lab.kernel.lock().add_link("wg0", None);
    assert_eq!(
        repair(&lab.env, session.plan(), &mut watched).unwrap(),
        Health::Good
    );
    assert_eq!(forwarding(&lab, "wg0").as_deref(), Some("1"));
    assert_eq!(watched.guard.as_ref().unwrap().len(), 2);
    session.stop().unwrap();
    assert_eq!(forwarding(&lab, "wg0").as_deref(), Some("0"));
    lab.kernel.lock().remove_link(wg);
    assert_eq!(lab.kernel.snapshot(), baseline);
}

#[test]
fn a_dead_nat_session_is_swept() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    start(&lab, 1).crash();
    crate::doctor::cleanup(&lab.env).unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
    assert_eq!(lab.recorded(), 0);
}

#[test]
fn nat_needs_the_policys_word_and_a_free_subnet() {
    let lab = Lab::new();
    let refused = lab.nat_plan(1, "\"*\"").and_then(|_| {
        lab.kernel.lock().addresses[0].addr = "10.82.0.7".parse().unwrap();
        lab.nat_plan(2, "\"*\"")
    });
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("set another `subnet`"), "{why}");
}
