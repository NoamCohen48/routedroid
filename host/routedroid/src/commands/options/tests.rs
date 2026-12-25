use std::net::Ipv4Addr;

use clap::Parser;
use routedroid_ipc::Phone;

use super::*;

#[derive(Parser)]
struct Line {
    #[command(flatten)]
    options: Options,
}

fn options(args: &[&str]) -> Result<Options, clap::Error> {
    Line::try_parse_from([&["x"], args].concat()).map(|line| line.options)
}

#[test]
fn nat_and_a_lan_exclude_each_other() {
    assert!(!options(&[]).unwrap().nat);
    assert!(options(&["--nat"]).unwrap().nat);
    assert!(options(&["--nat", "--lan-if", "eno1"]).is_err());
}

#[test]
fn choosing_the_other_way_forgets_the_old_one_and_its_address() {
    let lan = Phone {
        lan_if: Some("eno1".into()),
        phone_ip: Some(Ipv4Addr::new(192, 168, 1, 201)),
        ..Phone::default()
    };
    let natted = options(&["--nat"]).unwrap().onto(lan.clone());
    assert_eq!(
        (natted.lan_if, natted.nat, natted.phone_ip),
        (None, true, None)
    );

    let held = Phone {
        nat: true,
        phone_ip: Some(Ipv4Addr::new(10, 82, 0, 9)),
        ..Phone::default()
    };
    let kept = options(&["--nat"]).unwrap().onto(held.clone());
    assert_eq!(kept.phone_ip, held.phone_ip);
    let back = options(&["--lan-if", "eno1"]).unwrap().onto(held);
    assert_eq!(
        (back.lan_if.as_deref(), back.nat, back.phone_ip),
        (Some("eno1"), false, None)
    );
}
