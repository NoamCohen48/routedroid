use routedroid_helper_ipc::IfName;

use super::*;
use crate::policy::Policy;

fn names(list: &[&str]) -> Vec<IfName> {
    list.iter().map(|n| IfName::new(*n).unwrap()).collect()
}

#[test]
fn absent_means_no_nat() {
    let policy: Policy = "".parse().unwrap();
    assert!(policy.nat().is_none());
}

#[test]
fn a_star_allows_any_interface() {
    let policy: Policy = "[nat]\ninterfaces = [\"*\"]\n".parse().unwrap();
    let nat = policy.nat().unwrap();
    assert_eq!(nat.subnet().to_string(), DEFAULT_SUBNET);
    assert_eq!(nat.uplinks().unwrap(), Uplinks::Any);
}

#[test]
fn a_list_allows_only_its_interfaces() {
    let policy: Policy = "[nat]\ninterfaces = [\"eno1\", \"wg0\"]\n".parse().unwrap();
    let nat = policy.nat().unwrap();
    let uplinks = nat.uplinks().unwrap();
    assert_eq!(uplinks, Uplinks::Only(names(&["eno1", "wg0"])));
    assert!(uplinks.allows("wg0") && !uplinks.allows("eth9"));
}

#[test]
fn bad_sections_are_refused() {
    for text in [
        "[nat]\ninterfaces = []\n",
        "[nat]\ninterfaces = [\"a b\"]\n",
        "[nat]\ninterfaces = [\"*\"]\nsubnet = \"10.0.0.0/8\"\n",
        "[nat]\ninterfaces = [\"*\"]\nsubnet = \"10.0.0.1/24\"\n",
    ] {
        assert!(text.parse::<Policy>().is_err(), "{text}");
    }
}
