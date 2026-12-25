//! `routedroid start`: ask the daemon to connect a phone and, unless
//! detached, follow it until it ends. Every default (which phone, which LAN,
//! MTU, timeout, TUN name, DNS) is the daemon's: an option left out is
//! simply not sent.

pub mod first_time;
mod follow;

use anyhow::Result;
use clap::Args;
use routedroid_ipc::{Client, Request, Response, StartRequest, label, via};

use super::answer;
use super::options::Attach;
use super::phones::remember;
use crate::output::print_json_line;

#[derive(Debug, Args)]
pub struct StartArgs {
    /// The phone: a serial or remembered name (see `routedroid devices`);
    /// by default the one attached.
    pub phone: Option<String>,
    /// The phone, as a flag (also read from ANDROID_SERIAL).
    #[arg(long, short = 's', env = "ANDROID_SERIAL", hide_env_values = true)]
    pub serial: Option<String>,
    #[command(flatten)]
    pub attach: Attach,
    /// Return as soon as the daemon has accepted the request instead of following it.
    #[arg(long)]
    pub detach: bool,
}

impl StartArgs {
    fn request(&self) -> StartRequest {
        self.attach
            .request(self.phone.clone().or_else(|| self.serial.clone()))
    }
}

pub async fn run(client: Client, args: StartArgs, json: bool) -> Result<i32> {
    // Ctrl-C is ours from before the request: one that lands while the
    // daemon is still answering must stop the connection, not orphan it.
    let interrupts = follow::interrupts();
    // Subscribe first so no state change between `started` and our first read is missed.
    client.call_ok(Request::Subscribe).await?;
    let response = client.call_ok(Request::Start(args.request())).await?;
    let (serial, name, lan_if, nat, phone_ip, tun) = answer!(&response,
        Response::Started { serial, name, lan_if, nat, phone_ip, tun } =>
            (serial.clone(), name.clone(), lan_if.clone(), *nat, *phone_ip, tun.clone()));
    if json {
        print_json_line(&response)?;
    } else {
        let address = match phone_ip {
            Some(ip) => format!("as {ip}"),
            None if nat => "taking a private address".into(),
            None => "leasing an address by DHCP".into(),
        };
        let phone = label(&serial, name.as_deref());
        // One we were not told to use may still give way to another user's.
        let tun = match &args.attach.tun {
            Some(_) => format!(" (TUN {tun})"),
            None => String::new(),
        };
        let through = via(lan_if.as_deref());
        let on = if nat { "with" } else { "on" };
        println!("started {phone} {on} {through}, {address}{tun}");
    }
    if args.attach.remembers() {
        let phone = remember(
            client.calls(),
            &serial,
            args.attach.name.clone(),
            Some(true),
            &args.attach.options,
        )
        .await?;
        if !json {
            println!(
                "remembered {}: it connects whenever it is plugged in",
                phone.label()
            );
        }
    }
    if args.detach {
        return Ok(0);
    }
    follow::Follow::new(client, serial, json)
        .run(interrupts)
        .await
}

#[cfg(test)]
mod tests;
