use std::sync::Arc;

use super::*;
use crate::kernel::fake::Fake;
use crate::session::Session;
use crate::test_util::Lab;

fn start(lab: &Lab, id: u64) -> Session<Fake> {
    let plan = lab.plan(id, &format!("phone{id}"), &format!("10.0.0.{}", id + 10));
    Session::start(Arc::clone(&lab.env), plan.unwrap()).unwrap()
}

fn value(lab: &Lab) -> Option<String> {
    lab.kernel.forwarding(&lan()).unwrap()
}

fn lan() -> IfName {
    IfName::new("lan0").unwrap()
}

#[test]
fn the_last_session_out_restores_it() {
    let lab = Lab::new();
    let (a, b) = (start(&lab, 1), start(&lab, 2));
    assert_eq!(value(&lab).as_deref(), Some(ON));
    a.stop().unwrap();
    assert_eq!(value(&lab).as_deref(), Some(ON), "b still needs it");
    b.stop().unwrap();
    assert_eq!(value(&lab).as_deref(), Some("0"));
}

#[test]
fn a_value_someone_else_set_is_left_alone() {
    let lab = Lab::new();
    let session = start(&lab, 1);
    lab.kernel.set_forwarding(&lan(), "2").unwrap();
    session.stop().unwrap();
    assert_eq!(value(&lab).as_deref(), Some("2"));
}

/// Docker starting mid-session: forwarding is the host's now, for a second
/// session that joins afterwards too.
#[test]
fn forwarding_turned_on_for_the_whole_host_is_not_undone() {
    let lab = Lab::new();
    let a = start(&lab, 1);
    lab.kernel.lock().forward_everywhere();
    let b = start(&lab, 2);
    a.stop().unwrap();
    b.stop().unwrap();
    assert_eq!(value(&lab).as_deref(), Some(ON));
}

/// The host forwarded all along, but not from this interface.
#[test]
fn an_interface_excluded_from_the_hosts_forwarding_is_excluded_again() {
    let lab = Lab::new();
    lab.kernel.lock().forward_everywhere();
    lab.kernel.set_forwarding(&lan(), "0").unwrap();
    let session = start(&lab, 1);
    assert_eq!(value(&lab).as_deref(), Some(ON));
    session.stop().unwrap();
    assert_eq!(value(&lab).as_deref(), Some("0"));
}
