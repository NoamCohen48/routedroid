//! How a phone reaches the network: joined to one LAN, or through NAT out of
//! the host's connections.

use routedroid_helper_ipc::{IfName, TUN_PREFIX, Uplink};

use crate::fault::{Fault, Kind, Result};

fn usage(message: impl std::fmt::Display) -> Fault {
    Fault::msg(Kind::Usage, message)
}

/// Check the two options a request or a remembered phone states the mode
/// with; `None` when it states neither.
pub fn parse(lan_if: Option<&str>, nat: bool) -> Result<Option<Uplink>> {
    match (lan_if, nat) {
        (Some(_), true) => Err(usage(
            "a phone either joins a LAN or goes through NAT: give one of lan_if and nat",
        )),
        (Some(lan_if), false) => {
            let interface = IfName::new(lan_if).map_err(|e| usage(format!("lan_if: {e}")))?;
            if interface.as_str().starts_with(TUN_PREFIX) {
                return Err(usage(format!(
                    "{interface} is a phone's TUN, not a network interface"
                )));
            }
            Ok(Some(Uplink::Lan { interface }))
        }
        (None, true) => Ok(Some(Uplink::Nat)),
        (None, false) => Ok(None),
    }
}

/// The mode as the control API states it: its `lan_if` and `nat`.
pub fn wire(link: &Uplink) -> (Option<String>, bool) {
    match link {
        Uplink::Lan { interface } => (Some(interface.to_string()), false),
        Uplink::Nat => (None, true),
    }
}
