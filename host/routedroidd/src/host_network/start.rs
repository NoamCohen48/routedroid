//! Bringing the host side up: one `Start`, or the operator changing their
//! mind while the helper is still at it.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::bail;
use routedroid_helper_ipc::{DeviceId, ErrorCode, IfName, Reply, Request, SeqPacket, Uplink};
use tokio::sync::watch;
use tracing::{info, warn};

use super::HostNetwork;
use super::client::STOP_ACK_TIMEOUT;
use super::helper::{self, request};
use crate::fault::{Fault, FaultExt, Kind, Result};

/// The helper may spend up to 30 s on a lease, ARP probes included.
const START_TIMEOUT: Duration = Duration::from_secs(45);

/// What a connection wants of the host.
pub struct Wanted {
    pub link: Uplink,
    /// `None` leases one on a LAN, or takes one of the NAT subnet.
    pub phone_ip: Option<Ipv4Addr>,
    pub device: DeviceId,
    pub tun: IfName,
    /// Fail if `tun` is taken, rather than take another `phoneN`.
    pub exact_tun: bool,
    pub mtu: u32,
}

impl HostNetwork {
    /// Connect, agree on the IPC version and issue `Start`; the helper
    /// picks host address and prefix, and leases `phone_ip` if it is `None`.
    /// `None` if `stop` fired first: the helper has then undone what it had.
    pub async fn start(
        socket: &Path,
        wanted: Wanted,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<Option<Self>> {
        let conn = helper::connect(socket).await?;
        let start = Request::Start {
            link: wanted.link,
            phone_ip: wanted.phone_ip,
            device: wanted.device,
            tun: wanted.tun,
            exact_tun: wanted.exact_tun,
            mtu: wanted.mtu,
        };
        let reply = tokio::select! {
            reply = tokio::time::timeout(START_TIMEOUT, request(&conn, &start)) => reply,
            _ = stop.changed() => {
                give_up(&conn).await;
                return Ok(None);
            }
        };
        let reply = reply.map_err(|_| {
            Fault::msg(
                Kind::Helper,
                format!("helper did not answer Start within {START_TIMEOUT:?}"),
            )
        })?;
        started(conn, reply.fault(Kind::Helper)?).map(Some)
    }
}

fn started(conn: SeqPacket, reply: Reply) -> Result<HostNetwork> {
    match reply {
        Reply::Started {
            session,
            tun,
            phone_ip,
            host_ip,
            lan_prefix,
            lease,
        } => {
            info!(%session, %tun, %phone_ip, %host_ip, lan_prefix, leased = lease.is_some(), "helper session started");
            Ok(HostNetwork {
                conn: Arc::new(conn),
                control_rx: None,
                downlink: Arc::default(),
                ended: false,
                tun,
                phone_ip,
                host_ip,
                lan_prefix,
                lease,
                session,
            })
        }
        Reply::Error {
            code: ErrorCode::Refused,
            message,
        } => Err(Fault::msg(
            Kind::Helper,
            format!("the helper refused: {message}"),
        )),
        Reply::Error { message, .. } => Err(Fault::msg(
            Kind::Helper,
            format!("the helper could not start the session: {message}"),
        )),
        other => Err(helper::unexpected(&other)),
    }
}

/// Stop a session that may be anywhere between asked for and started. As
/// with `HostNetwork::stop`, a failure is logged: closing the connection
/// makes the helper undo everything too.
async fn give_up(conn: &SeqPacket) {
    let stop = async {
        let mut reply = request(conn, &Request::Stop).await?;
        // The start may have been answered just before it read the stop.
        if matches!(reply, Reply::Started { .. }) {
            reply = helper::next_reply(conn).await?;
        }
        match reply {
            Reply::Stopped => Ok(()),
            other => bail!("unexpected reply to Stop: {other:?}"),
        }
    };
    match tokio::time::timeout(STOP_ACK_TIMEOUT, stop).await {
        Ok(Ok(())) => info!("helper stopped while starting"),
        Ok(Err(e)) => warn!(error = %format!("{e:#}"), "helper did not acknowledge Stop"),
        Err(_) => warn!("helper did not acknowledge Stop within {STOP_ACK_TIMEOUT:?}"),
    }
}
