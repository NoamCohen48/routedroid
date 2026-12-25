//! What `connect` says about one phone.

use std::net::Ipv4Addr;

use routedroid_ipc::{ConnectionInfo, ConnectionState, Kind, label};
use serde::Serialize;

use crate::exit::Failure;
use crate::output::network_line;

#[derive(Debug, Serialize)]
pub struct Phone {
    pub serial: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// On the network.
    pub ok: bool,
    /// It was connected (or connecting) before this command.
    pub already_connected: bool,
    /// `state` and its fields, as far as it got.
    #[serde(flatten)]
    pub state: Option<ConnectionState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_ip: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lan_if: Option<String>,
    /// Behind NAT, on no LAN.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub nat: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tun: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
    #[serde(skip)]
    pub network: Option<String>,
}

impl Phone {
    pub fn new(serial: String) -> Self {
        Self {
            serial,
            name: None,
            ok: false,
            already_connected: false,
            state: None,
            phone_ip: None,
            lan_if: None,
            nat: false,
            tun: None,
            error: None,
            network: None,
        }
    }

    /// Still on its way: neither on the LAN nor failed.
    pub fn pending(&self) -> bool {
        !self.ok && self.error.is_none()
    }

    pub fn label(&self) -> String {
        label(&self.serial, self.name.as_deref())
    }

    pub fn fail(&mut self, kind: Kind, message: impl Into<String>) {
        self.error = Some(Failure::new(kind, message));
    }

    /// Take over what the daemon says about its connection.
    pub fn update(&mut self, info: &ConnectionInfo) {
        self.name = info.name.clone().or(self.name.take());
        self.lan_if.clone_from(&info.lan_if);
        self.nat = info.nat;
        self.tun = Some(info.tun.clone());
        self.state = Some(info.state.clone());
        self.phone_ip = info.network.as_ref().map(|n| n.phone_ip);
        self.network = info.network.as_ref().map(network_line);
        self.ok = info.state == ConnectionState::Active;
    }

    pub fn print(&self) {
        let label = self.label();
        match &self.error {
            Some(error) => eprintln!("error: {label}: {}", error.message),
            None => {
                let network = self.network.as_deref().unwrap_or("active");
                let again = if self.already_connected {
                    " (was already connected)"
                } else {
                    ""
                };
                println!("{label}: {network}{again}");
            }
        }
    }
}
