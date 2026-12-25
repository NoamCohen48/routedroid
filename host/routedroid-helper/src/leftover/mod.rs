//! What dead sessions left behind. A session lives exactly as long as its
//! TUN, which the kernel removes with its helper; anything that names a
//! session without one is a leftover: its record or, should that be lost,
//! an object carrying its tag, or protocol 82 where only phones are routed.
//!
//! Every search holds the [`Records`] lock, so a session starting or
//! stopping meanwhile is never mistaken for a dead one.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use anyhow::{Result, bail};
use routedroid_helper_ipc::Finding;
use tracing::{info, warn};

use crate::env::Env;
use crate::kernel::{EGRESS_PRIORITY, Kernel, Link, MAIN_TABLE, Proxy, ROUTE_PROTOCOL, Route};
use crate::records::{Record, Records};
use crate::session;
use crate::session_id::SessionId;

#[derive(Debug)]
pub enum Leftover {
    Session(Record),
    /// A record that cannot say what to undo.
    Unreadable {
        path: PathBuf,
        error: String,
    },
    Table {
        name: String,
        handle: u64,
        session: SessionId,
    },
    /// The rule and table of an address no session has.
    Egress(Ipv4Addr),
    Proxy(Proxy),
}

pub fn find<K: Kernel>(env: &Env<K>, records: &Records) -> Result<Vec<Leftover>> {
    let kernel = &env.kernel;
    let routes = kernel.routes()?;
    let (mut known, mut phones) = live(&kernel.links()?, &routes);
    let mut out = Vec::new();
    for (path, record) in records.all()? {
        match record {
            Ok(record) => {
                phones.insert(record.phone_ip);
                if known.insert(record.session) {
                    out.push(Leftover::Session(record));
                }
            }
            Err(e) => out.push(Leftover::Unreadable {
                path,
                error: format!("{e:#}"),
            }),
        }
    }
    for (name, table) in kernel.nft_tables()? {
        let session = table.comment.as_deref().and_then(SessionId::from_tag);
        if let Some(session) = session.filter(|id| !known.contains(id)) {
            out.push(Leftover::Table {
                name,
                handle: table.handle,
                session,
            });
        }
    }
    let rules = kernel.rules()?;
    let ruled = rules
        .iter()
        .filter(|r| r.protocol == ROUTE_PROTOCOL && r.priority == EGRESS_PRIORITY)
        .filter_map(|r| r.src.map(|(ip, _)| ip));
    let routed = routes
        .iter()
        .filter(|r| r.protocol == ROUTE_PROTOCOL && r.table != MAIN_TABLE)
        .map(|r| Ipv4Addr::from(r.table));
    let egresses: BTreeSet<_> = ruled
        .chain(routed)
        .filter(|ip| !phones.contains(ip))
        .collect();
    out.extend(egresses.into_iter().map(Leftover::Egress));
    let proxies = kernel.proxies()?.into_iter();
    out.extend(
        proxies
            .filter(|p| p.protocol == ROUTE_PROTOCOL && !phones.contains(&p.addr))
            .map(Leftover::Proxy),
    );
    Ok(out)
}

/// The sessions with a TUN, and the phones routed to it.
fn live(links: &[Link], routes: &[Route]) -> (BTreeSet<SessionId>, BTreeSet<Ipv4Addr>) {
    let (mut sessions, mut phones) = (BTreeSet::new(), BTreeSet::new());
    for link in links {
        if let Some(id) = link.alias.as_deref().and_then(SessionId::from_tag) {
            sessions.insert(id);
            phones.extend(routes.iter().filter_map(|r| {
                (r.oif == Some(link.index) && r.protocol == ROUTE_PROTOCOL && r.prefix == 32)
                    .then_some(r.dst)
            }));
        }
    }
    (sessions, phones)
}

/// Remove every leftover: what was done, and what is still wrong. Each
/// succeeds or fails on its own.
pub fn sweep<K: Kernel>(env: &Env<K>, records: &Records) -> Result<(Vec<String>, Vec<Finding>)> {
    let (mut done, mut remaining) = (Vec::new(), Vec::new());
    for leftover in find(env, records)? {
        let mut finding = leftover.finding();
        match leftover.remove(env, records) {
            Ok(()) => {
                info!(subject = finding.subject, "leftover removed");
                done.append(&mut finding.repair);
            }
            Err(e) => {
                warn!(subject = finding.subject, error = %format!("{e:#}"), "leftover not removed");
                if !finding.repair.is_empty() {
                    finding.problem = format!("{}; removing it failed: {e:#}", finding.problem);
                }
                remaining.push(finding);
            }
        }
    }
    Ok((done, remaining))
}

impl Leftover {
    /// `repair` names what [`Leftover::remove`] does.
    pub fn finding(&self) -> Finding {
        let ended = |session| format!("session {session} is over");
        let (subject, problem, repair) = match self {
            Leftover::Session(r) => (
                format!("session {}", r.session),
                format!("ended without undoing {} for {}", r.tun, r.phone_ip),
                Some(match &r.lan_if {
                    Some(lan_if) => format!(
                        "undo the firewall, routes, proxy ARP and forwarding of {} on {lan_if}{}",
                        r.phone_ip,
                        if r.lease.is_some() {
                            ", and release its lease"
                        } else {
                            ""
                        }
                    ),
                    None => format!(
                        "undo the firewall and forwarding of NAT phone {}",
                        r.phone_ip
                    ),
                }),
            ),
            Leftover::Unreadable { path, error } => (
                format!("record {}", path.display()),
                format!("unreadable: {error}; inspect and remove it by hand"),
                None,
            ),
            Leftover::Table { name, session, .. } => (
                format!("nft table inet {name}"),
                ended(session),
                Some(format!("delete table inet {name}")),
            ),
            Leftover::Egress(ip) => (
                format!("egress of {ip}"),
                "its rule or routing table outlived every session".into(),
                Some(format!(
                    "delete rule from {ip} and table {}",
                    u32::from(*ip)
                )),
            ),
            Leftover::Proxy(proxy) => (
                format!("proxy ARP for {}", proxy.addr),
                "the entry outlived every session".into(),
                Some(format!("delete proxy ARP entry {}", proxy.addr)),
            ),
        };
        Finding {
            subject,
            problem,
            warning: false,
            repair: repair.into_iter().collect(),
        }
    }

    fn remove<K: Kernel>(&self, env: &Env<K>, records: &Records) -> Result<()> {
        match self {
            Leftover::Session(record) => session::undo(env, records, record),
            Leftover::Unreadable { error, .. } => bail!("{error}"),
            Leftover::Table { handle, .. } => env.kernel.delete_nft_table(*handle),
            Leftover::Egress(ip) => env.kernel.delete_egress(*ip),
            Leftover::Proxy(proxy) => env.kernel.delete_proxy(proxy.index, proxy.addr),
        }
    }
}

#[cfg(test)]
mod tests;
