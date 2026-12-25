//! Settling the phone's address before anything is applied: leased from
//! the LAN's DHCP server, or the requested one. Either way it must pass the
//! plan's checks and an RFC 5227 ARP probe, and the DHCP client that probed
//! it stays to hold it for the session (see `keeper`).
//!
//! A NAT phone needs none of that: its address is private to this host.
//!
//! The policy is checked before any packet is sent, and a lease that turns
//! out unusable is given back at once.

use std::net::Ipv4Addr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use routedroid_dhcp::{ArpMode, Bound, Client, PROBE};
use routedroid_helper_ipc::{DeviceId, ErrorCode, IfName, Uplink};
use tokio::task::spawn_blocking;

use super::controller::Controller;
use super::lease::{give_back, lease};
use super::relay::Ended;
use crate::env::Env;
use crate::kernel::System;
use crate::plan::{Facts, Plan, Request, exclusions};
use crate::policy::Policy;
use crate::session_id::SessionId;

/// The controller's `Start`, as received.
#[derive(Debug)]
pub struct Start {
    pub link: Uplink,
    pub phone_ip: Option<Ipv4Addr>,
    pub device: DeviceId,
    pub tun: IfName,
    pub exact_tun: bool,
    pub mtu: u32,
}

/// Why a `Start` ends before the session.
pub enum Unsettled {
    /// The reply's code, and the reason.
    Refused(ErrorCode, anyhow::Error),
    /// The controller no longer wants it.
    Gone(Ended),
}

fn refused(reason: anyhow::Error) -> Unsettled {
    Unsettled::Refused(ErrorCode::Refused, reason)
}

/// The plan, and on a LAN the client that holds its address (and lease, if
/// any).
pub struct Settled {
    pub plan: Plan,
    pub client: Option<Client>,
    pub bound: Option<Bound>,
}

pub async fn settle(
    env: &Arc<Env<System>>,
    start: Start,
    controller: &mut Controller<'_>,
) -> Result<Settled, Unsettled> {
    let Start {
        link,
        phone_ip,
        device,
        tun,
        exact_tun,
        mtu,
    } = start;
    let request = Request {
        link,
        phone_ip,
        tun,
        exact_tun,
        mtu,
        lease: None,
        router: None,
    };
    match &request.link {
        Uplink::Lan { interface } => {
            let lan_if = interface.clone();
            lan(env, request, lan_if, device, controller).await
        }
        Uplink::Nat => {
            let (policy, facts) = read(env, None, &request.tun).await.map_err(refused)?;
            let plan = SessionId::random().and_then(|id| Plan::build(id, request, &policy, &facts));
            Ok(Settled {
                plan: plan.map_err(refused)?,
                client: None,
                bound: None,
            })
        }
    }
}

async fn lan(
    env: &Arc<Env<System>>,
    mut request: Request,
    lan_if: IfName,
    device: DeviceId,
    controller: &mut Controller<'_>,
) -> Result<Settled, Unsettled> {
    let (phone_ip, tun, exact_tun) = (request.phone_ip, request.tun.clone(), request.exact_tun);
    let (policy, facts) = read(env, Some(&lan_if), &tun).await.map_err(refused)?;
    match phone_ip {
        Some(ip) => policy.check(&lan_if, ip),
        None => policy.check_dhcp(&lan_if),
    }
    .map_err(refused)?;
    if facts.lan.is_none() {
        return Err(refused(anyhow!("{lan_if} does not exist")));
    }
    // Before a lease is asked for: `Plan::build` would only refuse it after.
    if exact_tun && facts.tun_exists {
        return Err(refused(anyhow!("{tun} already exists")));
    }
    let mut client = Client::open(lan_if.as_str(), device.bytes(), ArpMode::Kernel)
        .map_err(|e| Unsettled::Refused(ErrorCode::StartFailed, e))?;
    let (bound, facts) = match phone_ip {
        Some(_) => (None, facts),
        None => {
            client.exclude(exclusions(&facts));
            let bound = lease(&mut client, &lan_if, controller).await?;
            // Read again: the kernel may have changed during the lease.
            match read(env, Some(&lan_if), &tun).await {
                Ok((_, facts)) => (Some(bound), facts),
                Err(e) => {
                    give_back(&mut client, Some(&bound)).await;
                    return Err(refused(e));
                }
            }
        }
    };
    request.phone_ip = phone_ip.or(bound.as_ref().map(|b| b.lease.address));
    request.lease = bound.as_ref().map(|b| b.lease.held());
    request.router = bound.as_ref().and_then(|b| b.lease.router);
    let plan = SessionId::random().and_then(|id| Plan::build(id, request, &policy, &facts));
    let plan = match plan {
        Ok(plan) => plan,
        Err(e) => {
            give_back(&mut client, bound.as_ref()).await;
            return Err(refused(e));
        }
    };
    if bound.is_none() {
        controller
            .unless_gone(probe(&mut client, &plan, &lan_if))
            .await
            .map_err(Unsettled::Gone)??;
    }
    Ok(Settled {
        plan,
        client: Some(client),
        bound,
    })
}

/// The policy and the kernel's state, both read fresh.
async fn read(
    env: &Arc<Env<System>>,
    lan_if: Option<&IfName>,
    tun: &IfName,
) -> Result<(Policy, Facts)> {
    let (env, lan_if, tun) = (Arc::clone(env), lan_if.cloned(), tun.clone());
    spawn_blocking(move || {
        let policy = Policy::load(&env.policy)?;
        Ok((policy, Facts::gather(&env.kernel, lan_if.as_ref(), &tun)?))
    })
    .await
    .context("reading the policy and the kernel panicked")?
}

/// A requested address must not answer ARP: someone else has it.
async fn probe(client: &mut Client, plan: &Plan, lan_if: &IfName) -> Result<(), Unsettled> {
    let ip = plan.phone_ip();
    match client.link().probe(ip, PROBE).await {
        Ok(None) => Ok(()),
        Ok(Some(mac)) => Err(refused(anyhow!(
            "{ip} is in use on {}: {} answers ARP for it",
            lan_if,
            routedroid_dhcp::packet::fmt_mac(&mac)
        ))),
        Err(e) => Err(Unsettled::Refused(
            ErrorCode::StartFailed,
            e.context("ARP probe"),
        )),
    }
}
