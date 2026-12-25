//! `routedroid connect`: put phones on the LAN and return once they are
//! there, leaving them connected. Made for scripts and agents: several
//! phones at once, safe to run again, one JSON array with `--json`.

mod begin;
mod report;
mod wait;

use std::time::Duration;

use anyhow::Result;
use clap::Args;
use routedroid_ipc::{Client, Request};

use super::options::Attach;
use crate::exit;
use crate::output::print_json;

#[derive(Debug, Args)]
pub struct ConnectArgs {
    /// The phones: serials or remembered names; by default the one attached.
    pub phones: Vec<String>,
    /// The phone, as a flag (also read from ANDROID_SERIAL).
    #[arg(long, short = 's', env = "ANDROID_SERIAL", hide_env_values = true)]
    pub serial: Option<String>,
    /// Every attached phone that can be used.
    #[arg(long, short = 'a', conflicts_with = "phones")]
    pub all: bool,
    #[command(flatten)]
    pub attach: Attach,
    /// How long to wait for the phones to be on the LAN. A phone that is not
    /// by then keeps trying; run `connect` again to go on waiting.
    #[arg(long, value_parser = routedroid_ipc::duration, default_value = "150s")]
    pub timeout: Duration,
}

pub async fn run(client: Client, args: ConnectArgs, json: bool) -> Result<i32> {
    // Subscribe first so no state change after a start is missed.
    client.call_ok(Request::Subscribe).await?;
    let (calls, mut events) = client.into_parts();
    let mut phones = begin::begin(&calls, &args).await?;
    wait::wait(&calls, &mut events, &mut phones, args.timeout, json).await?;
    if json {
        print_json(&phones)?;
    } else {
        phones.iter().for_each(report::Phone::print);
    }
    let failed = phones.iter().filter_map(|p| p.error.as_ref()).next();
    Ok(failed.map_or(exit::OK, |error| error.code))
}

#[cfg(test)]
mod tests;
