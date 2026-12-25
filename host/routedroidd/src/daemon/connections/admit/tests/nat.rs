use super::*;

#[test]
fn nat_needs_an_interface_the_policy_lets_it_out_of() {
    let mut links = host();
    let why = nat_refusal(&links).unwrap();
    assert!(why.contains("`sudo routedroid setup --nat`"), "{why}");
    links[0].nat = true;
    assert_eq!(nat_refusal(&links), None);
}
