//! Which connection changes are worth a desktop notification, and in what
//! words: the phone on the LAN (or behind NAT), gone, waiting to be unlocked, and ended
//! other than by the user's own stop. Each once, not on every repeat.

use std::collections::HashMap;
use std::net::Ipv4Addr;

use routedroid_ipc::{ConnectionState, EndReason, Event, Outcome, Screen};

#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    pub serial: String,
    pub summary: String,
    pub body: String,
    pub urgent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    OnLan,
    Away,
    Unlock,
}

#[derive(Debug, Default)]
pub struct Notices {
    /// Each phone's address, and whether it is behind NAT.
    addresses: HashMap<String, (Ipv4Addr, bool)>,
    last: HashMap<String, Moment>,
}

impl Notices {
    /// `phone`: what the user calls the phone with that serial.
    pub fn on(&mut self, event: &Event, phone: impl Fn(&str) -> String) -> Option<Notice> {
        let (serial, state) = match event {
            Event::Network { serial, network } => {
                let held = (network.phone_ip, network.nat);
                self.addresses.insert(serial.clone(), held);
                return None;
            }
            Event::Connection { serial, state } => (serial, state),
            _ => return None,
        };
        let phone = phone(serial);
        let (moment, summary, body, urgent) = match state {
            ConnectionState::Active => {
                let back = self.last.get(serial) == Some(&Moment::Away);
                let held = self.addresses.get(serial);
                let place = match held {
                    Some((_, true)) => "behind NAT",
                    _ => "on the LAN",
                };
                let summary = match back {
                    true => format!("{phone} is back {place}"),
                    false => format!("{phone} is {place}"),
                };
                let body = held.map(|(ip, _)| format!("Its address is {ip}."));
                (Moment::OnLan, summary, body.unwrap_or_default(), false)
            }
            ConnectionState::Reconnecting { wait_secs } => (
                Moment::Away,
                format!("{phone} went away"),
                format!(
                    "Its address is held for up to {} while it comes back.",
                    duration(*wait_secs)
                ),
                false,
            ),
            ConnectionState::WaitingForApp {
                screen: Some(screen),
            }
            | ConnectionState::Handshaking {
                screen: Some(screen),
            } => {
                let body = match screen {
                    Screen::Off => "Its screen is off: wake it and unlock it to connect.",
                    Screen::Locked => "It is locked: unlock it to connect.",
                };
                (
                    Moment::Unlock,
                    format!("Unlock {phone}"),
                    body.into(),
                    false,
                )
            }
            ConnectionState::Ended { outcome } => return self.ended(serial, &phone, outcome),
            _ => return None,
        };
        if self.last.insert(serial.clone(), moment) == Some(moment) {
            return None;
        }
        Some(Notice {
            serial: serial.clone(),
            summary,
            body,
            urgent,
        })
    }

    fn ended(&mut self, serial: &str, phone: &str, outcome: &Outcome) -> Option<Notice> {
        let nat = self.addresses.remove(serial).is_some_and(|(_, nat)| nat);
        self.last.remove(serial);
        let (body, urgent) = match outcome {
            Outcome::Failed { message, .. } => (message.clone(), true),
            Outcome::Clean {
                reason: EndReason::Stopped | EndReason::StoppedEarly,
            } => return None,
            Outcome::Clean { reason } => (sentence(&reason.to_string()), false),
        };
        Some(Notice {
            serial: serial.into(),
            summary: match nat {
                true => format!("{phone} is disconnected"),
                false => format!("{phone} is off the LAN"),
            },
            body,
            urgent,
        })
    }
}

/// "stopped on the phone" → "Stopped on the phone."
fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    let first = chars.next().map(|c| c.to_uppercase().collect::<String>());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

fn duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        _ if secs.is_multiple_of(60) => format!("{} min", secs / 60),
        _ => format!("{} min {} s", secs / 60, secs % 60),
    }
}

#[cfg(test)]
mod tests;
