//! Waiting until every phone is on the LAN, has failed, or time is up.
//! What holds a phone up (a locked screen, the VPN dialog) is said on
//! stderr as it happens, so stdout stays the result.

use std::time::Duration;

use anyhow::{Result, bail};
use routedroid_ipc::{Calls, ConnectionState, Event, Events, Kind, Outcome};

use super::begin::status;
use super::report::Phone;

pub async fn wait(
    calls: &Calls,
    events: &mut Events,
    phones: &mut [Phone],
    timeout: Duration,
    json: bool,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    refresh(calls, phones, false).await?;
    while phones.iter().any(Phone::pending) {
        let Ok(event) = tokio::time::timeout_at(deadline, events.next()).await else {
            refresh(calls, phones, false).await?;
            time_out(phones, timeout);
            break;
        };
        let Some(event) = event? else {
            bail!("routedroidd closed the connection")
        };
        match event {
            Event::Connection { serial, state } => {
                let Some(phone) = phones
                    .iter_mut()
                    .find(|p| p.serial == serial && p.pending())
                else {
                    continue;
                };
                if !json && state != ConnectionState::Active {
                    eprintln!("{}: {state:#}", phone.label());
                }
                on_state(phone, state);
            }
            Event::Lagged { .. } => refresh(calls, phones, true).await?,
            Event::Shutdown => {
                for phone in phones.iter_mut().filter(|p| p.pending()) {
                    phone.fail(Kind::Internal, "routedroidd is shutting down");
                }
            }
            _ => {}
        }
    }
    // The address is known by now.
    refresh(calls, phones, false).await
}

pub fn on_state(phone: &mut Phone, state: ConnectionState) {
    match &state {
        ConnectionState::Active => phone.ok = true,
        ConnectionState::Ended { outcome } => match outcome {
            Outcome::Failed { kind, message } => phone.fail(*kind, message.clone()),
            Outcome::Clean { reason } => {
                phone.fail(Kind::Vpn, format!("the connection ended: {reason}"));
            }
        },
        _ => {}
    }
    phone.state = Some(state);
}

/// What the daemon says now. With `missed`, a phone it no longer lists has
/// ended without our hearing why.
async fn refresh(calls: &Calls, phones: &mut [Phone], missed: bool) -> Result<()> {
    let connections = status(calls).await?;
    for phone in phones.iter_mut().filter(|p| p.error.is_none()) {
        match connections.iter().find(|c| c.serial == phone.serial) {
            Some(info) => phone.update(info),
            None if missed && !phone.ok => phone.fail(
                Kind::Internal,
                "the connection ended while events were missed; its reason was lost",
            ),
            None => {}
        }
    }
    Ok(())
}

fn time_out(phones: &mut [Phone], timeout: Duration) {
    for phone in phones.iter_mut().filter(|p| p.pending()) {
        let state = phone
            .state
            .as_ref()
            .map_or_else(|| "starting".to_string(), ToString::to_string);
        let message = format!(
            "not on the LAN after {timeout:?} (still {state}); it keeps trying: run `connect` again to wait, or `disconnect {}`",
            phone.serial,
        );
        phone.fail(Kind::Timeout, message);
    }
}
