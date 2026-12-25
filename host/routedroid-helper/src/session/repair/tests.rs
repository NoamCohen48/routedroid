use std::sync::Arc;

use super::*;
use crate::kernel::Address;
use crate::kernel::fake::Fake;
use crate::session::Session;
use crate::test_util::Lab;

fn start(lab: &Lab) -> Session<Fake> {
    let plan = lab.plan(1, "phone0", "10.0.0.5").unwrap();
    Session::start(Arc::clone(&lab.env), plan).unwrap()
}

fn look(lab: &Lab, session: &Session<Fake>, watched: &mut Watched) -> Health {
    repair(&lab.env, session.plan(), watched).unwrap()
}

fn check(lab: &Lab, session: &Session<Fake>) -> Health {
    look(lab, session, &mut Watched::new(session.record().clone()))
}

#[test]
fn a_healthy_session_is_left_as_it_is() {
    let lab = Lab::new();
    let session = start(&lab);
    let before = lab.kernel.snapshot();
    assert_eq!(check(&lab, &session), Health::Good);
    assert_eq!(lab.kernel.snapshot(), before);
}

/// `ip addr del` and `add`, or a cable replugged.
#[test]
fn everything_the_kernel_dropped_comes_back_and_stop_still_undoes_it() {
    let lab = Lab::new();
    let baseline = lab.kernel.snapshot();
    let session = start(&lab);
    let sorted = |lab: &Lab| {
        let s = lab.kernel.lock();
        let mut all: Vec<_> = s.routes.iter().map(|r| format!("{r:?}")).collect();
        all.extend(s.rules.iter().map(|r| format!("{r:?}")));
        all.extend(s.proxies.iter().map(|p| format!("{p:?}")));
        all.sort();
        all
    };
    let before = sorted(&lab);
    {
        let mut state = lab.kernel.lock();
        state.routes.retain(|r| r.oif.is_none());
        state.rules.clear();
        state.proxies.clear();
    }
    assert_eq!(check(&lab, &session), Health::Good);
    assert_eq!(sorted(&lab), before);
    session.stop().unwrap();
    assert_eq!(lab.kernel.snapshot(), baseline);
}

#[test]
fn a_lost_address_is_waited_for_and_another_one_is_a_move() {
    let lab = Lab::new();
    let session = start(&lab);
    let old = lab.kernel.lock().addresses.remove(0);
    lab.kernel.lock().routes.retain(|r| r.prefix != 32);
    assert_eq!(check(&lab, &session), Health::Waiting);
    lab.kernel.lock().addresses.push(Address {
        addr: "10.0.0.77".parse().unwrap(),
        ..old
    });
    let Health::Moved(why) = check(&lab, &session) else {
        panic!("not a move")
    };
    assert_eq!(
        why,
        "this computer's address on lan0 changed from 10.0.0.2 to 10.0.0.77"
    );
    // Both at once, as DHCP clients do while they switch.
    lab.kernel.lock().addresses.push(old);
    assert_eq!(check(&lab, &session), Health::Good);
}

#[test]
fn the_guard_follows_who_turned_forwarding_on() {
    let lab = Lab::new();
    let session = start(&lab);
    let guarded = || lab.kernel.lock().guarded.contains("routedroid_phone0");
    assert!(guarded(), "from the start");
    lab.kernel.lock().forward_everywhere();
    let mut watched = Watched::new(session.record().clone());
    look(&lab, &session, &mut watched);
    assert!(!guarded() && watched.guard == Some(Vec::new()));
}

#[test]
fn a_host_that_forwards_already_is_never_guarded() {
    let lab = Lab::new();
    lab.kernel.lock().forward_everywhere();
    let _session = start(&lab);
    assert!(lab.kernel.lock().guarded.is_empty());
}

/// The second phone sees "1", but it is the first one's doing.
#[test]
fn a_second_session_is_guarded_too() {
    let lab = Lab::new();
    let _first = start(&lab);
    let plan = lab.plan(2, "phone1", "10.0.0.6").unwrap();
    let _second = Session::start(Arc::clone(&lab.env), plan).unwrap();
    assert_eq!(lab.kernel.lock().guarded.len(), 2);
}
