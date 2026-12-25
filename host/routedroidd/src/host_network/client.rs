use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use routedroid_helper_ipc::{IfName, Lease, Reply, Request, SeqPacket};
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::helper::request;
use super::relay::Downlink;

pub(super) const STOP_ACK_TIMEOUT: Duration = Duration::from_secs(10);

/// The host side of the data path, held for the session by the privileged
/// helper process: the TUN device, the phone's /32 route, proxy ARP, the
/// session firewall and, without a requested address, the phone's DHCP
/// lease. Created by `start`, torn down by `stop`.
pub struct HostNetwork {
    pub(super) conn: Arc<SeqPacket>,
    /// Control replies seen by the receive task (it owns the socket once
    /// `listen()` ran, so `stop()` must read the ack from here).
    pub(super) control_rx: Option<mpsc::Receiver<Reply>>,
    /// Where packets from the TUN go: the current protocol session's
    /// downlink, or nowhere between sessions.
    pub(super) downlink: Arc<Mutex<Downlink>>,
    /// The helper ended the session itself: there is nothing left to stop.
    pub(super) ended: bool,
    pub tun: IfName,
    /// The requested address, or the leased one.
    pub phone_ip: Ipv4Addr,
    pub host_ip: Ipv4Addr,
    pub lan_prefix: u8,
    pub lease: Option<Lease>,
    pub session: String,
}

impl HostNetwork {
    /// The helper said it ended the session (and undid it), so `stop` has
    /// nothing to ask for.
    pub fn ended_by_helper(&mut self) {
        self.ended = true;
    }

    /// Ask the helper to undo everything. Errors are logged, not fatal: the
    /// helper's own `ExecStopPost` cleanup is the backstop.
    pub async fn stop(mut self) {
        if self.ended {
            return;
        }
        let reply = async {
            match self.control_rx.take() {
                Some(mut rx) => {
                    self.conn
                        .send_control(&Request::Stop)
                        .await
                        .context("send Stop")?;
                    rx.recv().await.context("helper closed the connection")
                }
                None => request(&self.conn, &Request::Stop).await,
            }
        };
        match tokio::time::timeout(STOP_ACK_TIMEOUT, reply).await {
            Ok(Ok(Reply::Stopped)) => info!("helper session stopped"),
            Ok(Ok(other)) => warn!(?other, "unexpected reply to Stop"),
            Ok(Err(e)) => warn!(error = %format!("{e:#}"), "helper did not acknowledge Stop"),
            Err(_) => warn!("helper did not acknowledge Stop within {STOP_ACK_TIMEOUT:?}"),
        }
    }
}
