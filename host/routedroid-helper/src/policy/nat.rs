//! `[nat]`: whether phones may sit behind this computer, out of which
//! interfaces, and in which private subnet.

use anyhow::{Result, ensure};
use routedroid_helper_ipc::IfName;
use serde::Deserialize;

use super::Cidr;

const ANY: &str = "*";
const DEFAULT_SUBNET: &str = "10.82.0.0/24";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nat {
    interfaces: Vec<String>,
    #[serde(default = "default_subnet")]
    subnet: Cidr,
}

fn default_subnet() -> Cidr {
    DEFAULT_SUBNET.parse().expect("a valid block")
}

/// The interfaces a NAT phone's traffic may leave through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Uplinks {
    Any,
    Only(Vec<IfName>),
}

impl Uplinks {
    pub fn allows(&self, name: &str) -> bool {
        match self {
            Uplinks::Any => true,
            Uplinks::Only(names) => names.iter().any(|n| n.as_str() == name),
        }
    }
}

impl Nat {
    pub fn subnet(&self) -> Cidr {
        self.subnet
    }

    pub fn allows(&self, name: &str) -> bool {
        self.interfaces.iter().any(|i| i == ANY || i == name)
    }

    pub fn uplinks(&self) -> Result<Uplinks> {
        if self.interfaces.iter().any(|i| i == ANY) {
            return Ok(Uplinks::Any);
        }
        let names = self.interfaces.iter().map(IfName::new);
        Ok(Uplinks::Only(names.collect::<Result<_, _>>()?))
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(!self.interfaces.is_empty(), "[nat] allows no interface");
        for name in self.interfaces.iter().filter(|i| *i != ANY) {
            IfName::new(name)?;
        }
        ensure!(
            (16..=30).contains(&self.subnet.prefix()),
            "[nat] subnet {} must be between /16 and /30",
            self.subnet
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
