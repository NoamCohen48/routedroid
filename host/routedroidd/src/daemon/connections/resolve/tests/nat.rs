use super::*;

fn natted() -> Phone {
    Phone {
        lan_if: None,
        nat: true,
        ..pixel()
    }
}

#[test]
fn a_phone_remembered_behind_nat_starts_that_way() {
    let mut world = World::new();
    world.phones = vec![natted()];
    let request = world.resolve(bare()).unwrap();
    assert!(request.nat);
    assert_eq!(request.lan_if, None);
    assert_eq!(request.phone_ip, Some(Ipv4Addr::new(10, 0, 0, 7)));
}

#[test]
fn either_mode_asked_for_replaces_the_remembered_one() {
    let mut world = World::new();
    let asked = StartRequest {
        nat: true,
        ..bare()
    };
    let request = world.resolve(asked).unwrap();
    assert_eq!((request.lan_if, request.nat), (None, true));
    assert_eq!(request.phone_ip, None, "the remembered address is a LAN's");

    world.phones = vec![natted()];
    let asked = StartRequest {
        lan_if: Some("lan0".into()),
        ..bare()
    };
    let request = world.resolve(asked).unwrap();
    assert_eq!(
        (request.lan_if.as_deref(), request.nat),
        (Some("lan0"), false)
    );
    assert_eq!(request.phone_ip, None, "the remembered address is NAT's");
}

#[test]
fn where_nat_is_allowed_the_refusal_offers_it() {
    let mut world = World::new();
    world.phones.clear();
    let mut out = link("wg0", Some("not in the helper policy"));
    out.nat = true;
    world.interfaces = Some(vec![out]);
    assert!(world.resolve(bare()).unwrap_err().ends_with("with --nat"));
}
