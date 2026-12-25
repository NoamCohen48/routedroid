use std::fs;
use std::sync::Arc;

use crate::doctor::{check, cleanup};
use crate::kernel::fake::Fake;
use crate::session::Session;
use crate::test_util::{Lab, held};

fn start(lab: &Lab, id: u64, tun: &str, phone_ip: &str) -> Session<Fake> {
    Session::start(Arc::clone(&lab.env), lab.plan(id, tun, phone_ip).unwrap()).unwrap()
}

#[test]
fn a_crashed_session_is_undone_and_its_names_freed() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    start(&lab, 1, "phone0", "10.0.0.5").crash();
    assert!(check(&lab.env).is_err());
    cleanup(&lab.env).unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
    check(&lab.env).unwrap();
    start(&lab, 2, "phone0", "10.0.0.5").stop().unwrap();
}

#[test]
fn a_crash_leaves_other_sessions_alone() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    start(&lab, 1, "phone0", "10.0.0.5").crash();
    let live = start(&lab, 2, "phone1", "10.0.0.6");
    cleanup(&lab.env).unwrap();
    {
        let state = lab.kernel.lock();
        let tables: Vec<_> = state.tables.keys().cloned().collect();
        assert_eq!(tables, ["routedroid_phone1"]);
        assert!(state.links.contains_key("phone1"));
        assert_eq!(state.forwarding["lan0"], "1", "the live one needs it");
    }
    check(&lab.env).unwrap();
    live.stop().unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
}

#[test]
fn a_failing_undo_is_retried_by_the_next_cleanup() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    start(&lab, 1, "phone0", "10.0.0.5").crash();
    lab.kernel.lock().failing.insert("delete_nft_table");
    let error = cleanup(&lab.env).unwrap_err().to_string();
    assert!(error.contains("delete_nft_table"), "{error}");
    assert_eq!(lab.recorded(), 1);
    lab.kernel.lock().failing.clear();
    cleanup(&lab.env).unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
}

#[test]
fn one_unreadable_record_does_not_block_the_others() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    start(&lab, 1, "phone0", "10.0.0.5").crash();
    fs::write(lab.env.state_dir.join("00000000000000ff.json"), "not json").unwrap();
    assert!(cleanup(&lab.env).is_err(), "it is reported");
    assert_eq!(lab.kernel.snapshot(), baseline, "the other one is undone");
    assert_eq!(lab.recorded(), 1);
}

#[test]
fn a_crashed_sessions_lease_is_released() {
    let lab = Lab::new();
    let plan = lab.leased_plan(1, "phone0", "10.0.0.144").unwrap();
    Session::start(Arc::clone(&lab.env), plan).unwrap().crash();
    cleanup(&lab.env).unwrap();
    assert_eq!(lab.kernel.lock().released, [held("10.0.0.144")]);
}

/// Two crashed at once: the last one undone restores forwarding.
#[test]
fn several_dead_sessions_restore_the_baseline_together() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    let (a, b) = (
        start(&lab, 1, "phone0", "10.0.0.5"),
        start(&lab, 2, "phone1", "10.0.0.6"),
    );
    a.crash();
    b.crash();
    cleanup(&lab.env).unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
}

/// A helper from before records, still running across an upgrade: its TUN
/// says that it lives.
#[test]
fn a_live_session_without_a_record_is_left_alone() {
    let lab = Lab::new();
    let session = start(&lab, 1, "phone0", "10.0.0.5");
    lab.forget();
    let before = lab.kernel.snapshot();
    cleanup(&lab.env).unwrap();
    assert_eq!(lab.kernel.snapshot(), before);
    session.crash();
    assert!(check(&lab.env).is_err());
}
