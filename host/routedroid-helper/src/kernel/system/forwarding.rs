//! IPv4 forwarding through `/proc/sys`: per interface, the only sysctl the
//! helper ever writes, and for the host as a whole. `all` and `default`
//! cannot be named ([`IfName`] refuses them), and a VLAN like `eth0.100` is
//! a literal directory: only sysctl(8)'s dotted syntax swaps `.` and `/`.

use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use routedroid_helper_ipc::IfName;

fn path(ifname: &IfName) -> PathBuf {
    PathBuf::from(format!("/proc/sys/net/ipv4/conf/{ifname}/forwarding"))
}

pub fn read(ifname: &IfName) -> Result<Option<String>> {
    match std::fs::read_to_string(path(ifname)) {
        Ok(value) => Ok(Some(value.trim().to_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {ifname}'s forwarding")),
    }
}

/// Only small non-negative integers: everything the kernel accepts here.
pub fn write(ifname: &IfName, value: &str) -> Result<()> {
    let number = (1..=3).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
    ensure!(
        number,
        "refusing to write {value:?} to {ifname}'s forwarding"
    );
    std::fs::write(path(ifname), value).with_context(|| format!("set {ifname}'s forwarding"))
}

/// `net.ipv4.ip_forward`: writing it writes every interface's `forwarding`.
pub fn host() -> Result<bool> {
    let path = "/proc/sys/net/ipv4/ip_forward";
    let value = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    Ok(value.trim() != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlan_names_stay_literal() {
        assert_eq!(
            path(&IfName::new("eth0.100").unwrap()),
            PathBuf::from("/proc/sys/net/ipv4/conf/eth0.100/forwarding")
        );
    }

    #[test]
    fn values_are_validated_before_any_write() {
        let nosuch = IfName::new("nosuch0").unwrap();
        for bad in ["", "-1", "1\n", "1 ", "9999", "x"] {
            let err = write(&nosuch, bad).unwrap_err();
            assert!(err.to_string().starts_with("refusing"), "{bad:?}: {err}");
        }
    }

    #[test]
    fn a_missing_interface_reads_as_none() {
        assert_eq!(read(&IfName::new("nosuch0").unwrap()).unwrap(), None);
    }
}
