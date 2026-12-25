//! Told by the kernel when links, IPv4 addresses, routes or forwarding
//! change. Only that something did: whoever listens looks for itself, so a
//! message lost to a full buffer costs nothing.

use std::io;

use netlink_sys::{Socket, SocketAddr, protocols::NETLINK_ROUTE};
use rustix::net::RecvFlags;
use tokio::io::unix::AsyncFd;

/// `RTNLGRP_LINK`, `_IPV4_IFADDR`, `_IPV4_ROUTE`, `_IPV4_NETCONF`.
const GROUPS: [u32; 4] = [1, 5, 7, 24];

pub struct Monitor(AsyncFd<Socket>);

impl Monitor {
    pub fn open() -> io::Result<Self> {
        let mut socket = Socket::new(NETLINK_ROUTE)?;
        socket.bind(&SocketAddr::new(0, 0))?;
        socket.set_non_blocking(true)?;
        for group in GROUPS {
            socket.add_membership(group)?;
        }
        // SAFETY: the `Socket` owns its descriptor, and nothing replaces or closes it while registered.
        Ok(Self(unsafe { AsyncFd::register(socket) }?))
    }

    /// Resolves once something has changed since the last call. Drop-safe.
    pub async fn changed(&self) -> io::Result<()> {
        let mut changed = false;
        loop {
            if changed {
                // Take what else is queued, without waiting for more.
                while receive(self.0.get_ref())? {}
                return Ok(());
            }
            let mut guard = self.0.readable().await?;
            changed = receive(guard.get_inner())?;
            if !changed {
                guard.clear_ready();
            }
        }
    }
}

/// Whether there was a message (or lost ones, `ENOBUFS`) to take.
fn receive(socket: &Socket) -> io::Result<bool> {
    let mut scratch = [0u8; 64];
    match rustix::net::recv(socket, &mut scratch, RecvFlags::empty()) {
        Ok(_) => Ok(true),
        Err(rustix::io::Errno::NOBUFS | rustix::io::Errno::INTR) => Ok(true),
        Err(rustix::io::Errno::AGAIN) => Ok(false),
        Err(e) => Err(e.into()),
    }
}
