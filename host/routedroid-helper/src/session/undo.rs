//! Undoing a session whose TUN is gone, from its record alone. Every step
//! acts only on what carries the session's tag, or protocol 82 and its
//! phone's address, and is content to find nothing, so it can run after a
//! crash at any point, and again.

use anyhow::{Context, Result};
use tracing::{info, warn};

use crate::env::Env;
use crate::kernel::{Kernel, ROUTE_PROTOCOL, table_name};
use crate::records::{Record, Records};

/// Stops at the first failure: taking the firewall away while something
/// before it is still in place would break deny-first. The record then
/// stays for the next sweep.
pub fn undo<K: Kernel>(env: &Env<K>, records: &Records, record: &Record) -> Result<()> {
    let kernel = &env.kernel;
    let session = record.session;
    let step = |name: &str, result: Result<()>| {
        result.with_context(|| format!("undo {name} of session {session}"))?;
        env.hook.at(&format!("undone:{name}"));
        anyhow::Ok(())
    };
    step("egress", kernel.delete_egress(record.phone_ip))?;
    step("proxy", delete_proxies(kernel, record))?;
    step("forwarding", restore_forwarding(kernel, records, record))?;
    step("firewall", delete_table(kernel, record))?;
    step("lease", release(kernel, record))?;
    records.remove(session)?;
    env.hook.at("undone:record");
    info!(%session, tun = %record.tun, phone = %record.phone_ip, "session undone");
    Ok(())
}

fn delete_proxies(kernel: &impl Kernel, record: &Record) -> Result<()> {
    for proxy in kernel.proxies()? {
        if proxy.addr == record.phone_ip && proxy.protocol == ROUTE_PROTOCOL {
            kernel.delete_proxy(proxy.index, proxy.addr)?;
        }
    }
    Ok(())
}

/// Another session on the same interface, even a dead one, restores it in
/// turn.
fn restore_forwarding(kernel: &impl Kernel, records: &Records, record: &Record) -> Result<()> {
    let others = records.readable()?;
    for (interface, before) in record.claims() {
        let shared = others
            .iter()
            .any(|r| r.session != record.session && r.claimed(interface));
        if !shared {
            before.restore(kernel, interface)?;
        }
    }
    Ok(())
}

fn delete_table(kernel: &impl Kernel, record: &Record) -> Result<()> {
    match kernel.nft_table(&table_name(&record.tun))? {
        Some(table) if table.comment == Some(record.session.tag()) => {
            kernel.delete_nft_table(table.handle)
        }
        _ => Ok(()),
    }
}

fn release(kernel: &impl Kernel, record: &Record) -> Result<()> {
    let Some(lease) = &record.lease else {
        return Ok(());
    };
    let Some(lan_if) = &record.lan_if else {
        return Ok(());
    };
    if kernel.link(lan_if)?.is_none() {
        warn!(%lan_if, address = %lease.address,
              "cannot RELEASE: the interface is gone; the lease will expire");
        return Ok(());
    }
    kernel.release_lease(lease)
}
