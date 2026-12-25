mod nat;

use super::*;
use crate::doctor::cleanup;
use crate::kernel::fake::Fake;
use crate::test_util::Lab;

fn start(lab: &Lab, id: u64, tun: &str, phone_ip: &str) -> Result<Session<Fake>> {
    Session::start(Arc::clone(&lab.env), lab.plan(id, tun, phone_ip)?)
}

#[test]
fn start_applies_tagged_state_and_stop_restores_the_baseline() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    let session = start(&lab, 1, "phone0", "10.0.0.5").unwrap();
    {
        let state = lab.kernel.lock();
        let tun = &state.links["phone0"];
        assert_eq!(tun.alias.as_deref(), Some("routedroid:0000000000000001"));
        assert_eq!(
            state.tables["routedroid_phone0"].0.comment.as_deref(),
            Some("routedroid:0000000000000001")
        );
        assert!(
            state
                .routes
                .iter()
                .any(|r| r.dst.to_string() == "10.0.0.5" && r.oif == Some(tun.index))
        );
        assert_eq!(state.forwarding["lan0"], "1");
        let answered: Vec<_> = state.proxies.iter().map(|p| p.addr.to_string()).collect();
        assert_eq!(answered, ["10.0.0.5"], "and for no other address");
        assert_eq!(state.forwarding["phone0"], "1");
        // The phone's own table: its subnet, then the unreachable default.
        let table = u32::from(std::net::Ipv4Addr::new(10, 0, 0, 5));
        assert!(state.rules.iter().any(|r| r.table == table));
        let mine: Vec<_> = state.routes.iter().filter(|r| r.table == table).collect();
        assert_eq!(mine.len(), 2, "{mine:?}");
    }
    assert_eq!(lab.recorded(), 1);
    assert!(session.tun().is_some());

    session.stop().unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
    assert!(lab.recorded() == 0);
}

#[test]
fn a_failure_at_any_step_rolls_everything_back() {
    for failing in [
        "create_tun",
        "create_firewall",
        "set_guard",
        "set_forwarding",
        "add_proxy",
        "add_egress",
        "add_route",
    ] {
        let lab = Lab::new();
        let baseline = lab.kernel.snapshot();
        lab.kernel.lock().failing.insert(failing);
        let error = start(&lab, 1, "phone0", "10.0.0.5").err().unwrap();
        assert!(
            format!("{error:#}").contains(failing),
            "{failing}: {error:#}"
        );
        assert_eq!(lab.kernel.snapshot(), baseline, "{failing}");
        assert!(
            lab.recorded() == 0,
            "{failing}: rollback succeeded, so nothing is on record"
        );
    }
}

#[test]
fn a_failed_rollback_keeps_the_record() {
    let lab = Lab::new();
    {
        let mut state = lab.kernel.lock();
        state.failing.insert("add_route");
        state.failing.insert("delete_nft_table");
    }
    let error = start(&lab, 1, "phone0", "10.0.0.5").err().unwrap();
    assert!(
        format!("{error:#}").contains("rollback failed too"),
        "{error:#}"
    );
    assert_eq!(lab.recorded(), 1);
    // Undo stopped at the firewall; the table stays, and so does the record.
    assert!(lab.kernel.lock().tables.contains_key("routedroid_phone0"));
}

#[test]
fn dropping_a_session_undoes_it() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    drop(start(&lab, 1, "phone0", "10.0.0.5").unwrap());
    assert_eq!(lab.kernel.snapshot(), baseline);
    assert!(lab.recorded() == 0);
}

/// What one crash left can neither block the next session nor leak into it.
#[test]
fn a_start_sweeps_dead_sessions_first() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    start(&lab, 1, "phone0", "10.0.0.5").unwrap().crash();
    start(&lab, 2, "phone0", "10.0.0.5")
        .unwrap()
        .stop()
        .unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
}

#[test]
fn what_cannot_be_swept_keeps_its_names() {
    let lab = Lab::new();
    start(&lab, 1, "phone0", "10.0.0.5").unwrap().crash();
    lab.kernel.lock().failing.insert("delete_nft_table");
    for (tun, ip) in [("phone0", "10.0.0.6"), ("phone1", "10.0.0.5")] {
        let error = format!("{:#}", start(&lab, 2, tun, ip).err().unwrap());
        assert!(
            error.contains("held by session 0000000000000001"),
            "{error}"
        );
    }
}

/// Two users' daemons each ask for `phone0`.
#[test]
fn a_taken_name_is_replaced_unless_it_was_asked_for() {
    let lab = Lab::new();
    let any = |id, ip: &str| {
        let mut plan = lab.plan(id, "phone9", ip).unwrap();
        plan.prefer_tun("phone0");
        Session::start(Arc::clone(&lab.env), plan)
    };
    let a = any(1, "10.0.0.5").unwrap();
    let b = any(2, "10.0.0.6").unwrap();
    let names = [&a, &b].map(|s| s.plan().request().tun.to_string());
    assert_eq!(names, ["phone0", "phone1"]);
    let error = start(&lab, 3, "phone1", "10.0.0.7").err().unwrap();
    assert_eq!(error.to_string(), "phone1 already exists");
}

/// `ip link del phone0`, a sweep, and the address given to another phone,
/// all before the session's own stop.
#[test]
fn a_session_swept_from_under_its_owner_ends_quietly() {
    let lab = Lab::new();
    let session = start(&lab, 1, "phone0", "10.0.0.5").unwrap();
    let tun = lab.kernel.lock().links["phone0"].index;
    lab.kernel.lock().remove_link(tun);
    let _next = start(&lab, 2, "phone0", "10.0.0.5").unwrap();
    let before = lab.kernel.snapshot();
    session.stop().unwrap();
    assert_eq!(lab.kernel.snapshot(), before);
}

#[test]
fn foreign_objects_with_our_names_are_never_touched() {
    let lab = Lab::new();
    let foreign = crate::kernel::Firewall {
        tun: routedroid_helper_ipc::IfName::new("phone0").unwrap(),
        via: crate::kernel::Via::Lan(routedroid_helper_ipc::IfName::new("lan0").unwrap()),
        phone_ip: "10.0.0.99".parse().unwrap(),
        host_ip: "10.0.0.2".parse().unwrap(),
        tag: "someone-else".into(),
    };
    lab.kernel.create_firewall(&foreign).unwrap();
    let baseline = lab.kernel.snapshot();
    let error = start(&lab, 1, "phone0", "10.0.0.5").err().unwrap();
    assert!(
        format!("{error:#}").contains("EEXIST"),
        "never merged into: {error:#}"
    );
    assert_eq!(
        lab.kernel.snapshot(),
        baseline,
        "and never deleted by the rollback"
    );
}

#[test]
fn a_held_lease_is_released_last() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    let session = Session::start(
        Arc::clone(&lab.env),
        lab.leased_plan(1, "phone0", "10.0.0.144").unwrap(),
    )
    .unwrap();
    assert!(lab.kernel.lock().released.is_empty());
    lab.kernel.lock().failing.insert("release_lease");
    let kept = Session::stop(session).unwrap_err();
    assert!(format!("{kept:#}").contains("release_lease"), "{kept:#}");
    assert_eq!(
        lab.kernel.snapshot(),
        baseline,
        "everything else is undone first"
    );
    assert_eq!(lab.recorded(), 1, "the lease keeps the record");
    lab.kernel.lock().failing.clear();
    cleanup(&lab.env).unwrap();
    assert_eq!(
        lab.kernel.lock().released,
        [crate::test_util::held("10.0.0.144")]
    );
    assert!(lab.recorded() == 0);
}

#[test]
fn a_vanished_lan_interface_still_lets_the_session_stop() {
    let lab = Lab::new();
    let session = Session::start(
        Arc::clone(&lab.env),
        lab.leased_plan(1, "phone0", "10.0.0.144").unwrap(),
    )
    .unwrap();
    let lan = lab.kernel.lock().links["lan0"].index;
    lab.kernel.lock().remove_link(lan);
    Session::stop(session).unwrap();
    assert!(lab.recorded() == 0);
    assert!(lab.kernel.lock().released.is_empty(), "no RELEASE to send");
    assert!(lab.kernel.lock().rules.is_empty(), "the egress went too");
}

/// Someone else already answers for the address on this host: refused, and
/// their entry survives the rollback.
#[test]
fn a_foreign_proxy_entry_is_never_taken_over() {
    let lab = Lab::new();
    let foreign = crate::kernel::Proxy {
        index: lab.kernel.lock().links["lan0"].index,
        addr: "10.0.0.5".parse().unwrap(),
        protocol: 0,
    };
    lab.kernel.lock().proxies.push(foreign);
    let baseline = lab.kernel.snapshot();
    assert!(start(&lab, 1, "phone0", "10.0.0.5").is_err());
    assert_eq!(lab.kernel.snapshot(), baseline);
}
