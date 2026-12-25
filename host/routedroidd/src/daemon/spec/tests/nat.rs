use routedroid_helper_ipc::Uplink;

use super::*;

#[test]
fn nat_takes_the_place_of_a_lan() {
    let natted = StartRequest {
        lan_if: None,
        nat: true,
        ..request()
    };
    let link = StartSpec::parse(natted).unwrap().link;
    assert_eq!(link, Uplink::Nat);
    assert_eq!(wire(&link), (None, true));
}

#[test]
fn a_phone_cannot_be_both() {
    let both = StartRequest {
        nat: true,
        ..request()
    };
    refused(both, "one of lan_if and nat");
}
