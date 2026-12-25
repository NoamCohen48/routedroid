//! The controller while its session is being prepared, which takes as long
//! as the LAN's DHCP server and ARP do: it may stop or leave meanwhile.

use routedroid_helper_ipc::{Datagram, ErrorCode, MAX_DATAGRAM, Reply, Request, SeqPacket};
use tokio::sync::watch;

use super::relay::Ended;

pub struct Controller<'a> {
    pub conn: &'a SeqPacket,
    pub shutdown: watch::Receiver<bool>,
}

impl Controller<'_> {
    /// `work`'s result, unless the controller stops or leaves (or the helper
    /// is told to) before it is there; `work` is then dropped.
    pub async fn unless_gone<T>(&mut self, work: impl Future<Output = T>) -> Result<T, Ended> {
        tokio::select! {
            ended = self.gone() => Err(ended),
            result = work => Ok(result),
        }
    }

    async fn gone(&mut self) -> Ended {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        loop {
            let received = tokio::select! {
                () = crate::serve::stopped(&mut self.shutdown) => return Ended::Shutdown,
                received = self.conn.recv(&mut buf) => received,
            };
            let reply = match received.map(|d| d.map(Datagram::<Request>::decode)) {
                Ok(None) => return Ended::Disconnected,
                Ok(Some(Ok(Datagram::Control(Request::Stop)))) => return Ended::Stop,
                Ok(Some(Ok(Datagram::Control(Request::Ping)))) => Reply::Pong,
                Ok(Some(Ok(Datagram::Packet(_)))) => continue,
                Ok(Some(Ok(Datagram::Control(_)))) => {
                    super::error(ErrorCode::OutOfState, "a session is starting")
                }
                Ok(Some(Err(e))) => super::error(ErrorCode::BadRequest, e.to_string()),
                Err(e) => return Ended::Failed(format!("receive from controller: {e}")),
            };
            if let Err(e) = self.conn.send_control(&reply).await {
                return Ended::Failed(format!("send to controller: {e}"));
            }
        }
    }
}
