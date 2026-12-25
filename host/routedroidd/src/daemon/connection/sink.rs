//! Where a connection's task says how it is doing: the handle's watches,
//! for status, and the event bus, for subscribers. Owned by the task.

use routedroid_helper_ipc::IfName;
use routedroid_ipc::{ConnectionState, Event, NetworkInfo, Screen};
use tokio::sync::watch;

use crate::daemon::events::EventBus;

pub struct StateSink {
    pub serial: String,
    events: EventBus,
    state: watch::Sender<ConnectionState>,
    network: watch::Sender<Option<NetworkInfo>>,
    tun: watch::Sender<IfName>,
}

type Watches = (
    watch::Receiver<ConnectionState>,
    watch::Receiver<Option<NetworkInfo>>,
    watch::Receiver<IfName>,
);

impl StateSink {
    pub fn new(serial: String, tun: IfName, events: EventBus) -> (Self, Watches) {
        let (state, state_rx) = watch::channel(ConnectionState::Starting);
        let (network, network_rx) = watch::channel(None);
        let (tun, tun_rx) = watch::channel(tun);
        let sink = Self {
            serial,
            events,
            state,
            network,
            tun,
        };
        sink.publish_state(ConnectionState::Starting);
        (sink, (state_rx, network_rx, tun_rx))
    }

    pub fn set(&self, state: ConnectionState) {
        tracing::info!(serial = %self.serial, %state, "connection state");
        let _ = self.state.send(state.clone());
        self.publish_state(state);
    }

    /// The phone's screen, while the connection waits on the phone; in any
    /// other state it is ignored, so a late reading never undoes a step.
    pub fn set_screen(&self, screen: Option<Screen>) {
        let mut changed = None;
        self.state.send_if_modified(|state| match state {
            ConnectionState::WaitingForApp { screen: now }
            | ConnectionState::Handshaking { screen: now }
                if *now != screen =>
            {
                *now = screen;
                changed = Some(state.clone());
                true
            }
            _ => false,
        });
        if let Some(state) = changed {
            tracing::info!(serial = %self.serial, %state, "connection state");
            self.publish_state(state);
        }
    }

    /// The TUN the helper made, which need not be the one asked for.
    pub fn set_tun(&self, tun: IfName) {
        let _ = self.tun.send(tun);
    }

    pub fn set_network(&self, network: NetworkInfo) {
        let _ = self.network.send(Some(network.clone()));
        let serial = self.serial.clone();
        self.events.publish(Event::Network { serial, network });
    }

    fn publish_state(&self, state: ConnectionState) {
        let serial = self.serial.clone();
        self.events.publish(Event::Connection { serial, state });
    }
}
