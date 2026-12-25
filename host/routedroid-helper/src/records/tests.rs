use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::kernel::Kernel;
use crate::test_util::{Lab, held};

fn record(id: u64) -> Record {
    let lab = Lab::new();
    let lan_if = IfName::new("lan0").unwrap();
    assert!(lab.kernel.link(&lan_if).unwrap().is_some());
    Record {
        session: SessionId::from_raw(id),
        tun: IfName::new("phone0").unwrap(),
        phone_ip: "10.0.0.5".parse().unwrap(),
        lan_forwarding: Some(Baseline::read(&lab.kernel, &[], &lan_if).unwrap()),
        lan_if: Some(lan_if),
        uplinks: Vec::new(),
        lease: Some(held("10.0.0.5")),
    }
}

#[test]
fn a_record_reads_back_and_is_private() {
    let lab = Lab::new();
    let dir = &lab.env.state_dir;
    let records = Records::lock(dir).unwrap();
    records.write(&record(1)).unwrap();
    assert_eq!(records.readable().unwrap(), [record(1)]);
    assert!(records.contains(SessionId::from_raw(1)));
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(dir), 0o700);
    assert_eq!(mode(&dir.join("0000000000000001.json")), 0o600);
    records.remove(SessionId::from_raw(1)).unwrap();
    assert!(records.all().unwrap().is_empty());
}

#[test]
fn one_unreadable_record_does_not_hide_the_others() {
    let lab = Lab::new();
    let records = Records::lock(&lab.env.state_dir).unwrap();
    records.write(&record(2)).unwrap();
    fs::write(lab.env.state_dir.join("0000000000000001.json"), "not json").unwrap();
    fs::write(lab.env.state_dir.join("0000000000000003.tmp"), "{").unwrap();
    let all = records.all().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].1.is_err() && all[1].1.is_ok());
}

#[test]
fn the_lock_is_exclusive_and_goes_with_its_holder() {
    let lab = Lab::new();
    let held = Records::lock(&lab.env.state_dir).unwrap();
    let probe = File::open(lab.env.state_dir.join(".lock")).unwrap();
    let try_lock = || rustix::fs::flock(&probe, FlockOperation::NonBlockingLockExclusive);
    assert!(try_lock().is_err());
    drop(held);
    try_lock().unwrap();
}
