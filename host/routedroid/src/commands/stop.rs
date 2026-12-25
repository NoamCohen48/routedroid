//! `routedroid stop` (or `disconnect`): disconnect phones and wait for them
//! to be gone. The exit code says how their connections ended.

use anyhow::{Result, bail};
use clap::Args;
use routedroid_ipc::{
    Client, ConnectionInfo, DaemonError, Kind, Outcome, Request, Response, label,
};
use serde::Serialize;
use tokio::task::JoinSet;

use super::answer;
use crate::exit::{self, Failure};
use crate::output::print_json;

#[derive(Debug, Args)]
pub struct StopArgs {
    /// The phones: serials or remembered names; by default the one connected.
    pub phones: Vec<String>,
    /// The phone, as a flag.
    #[arg(long, short = 's', conflicts_with = "phones")]
    pub serial: Option<String>,
    /// Every connected phone.
    #[arg(long, short = 'a', conflicts_with_all = ["phones", "serial"])]
    pub all: bool,
}

/// How one phone's stop went: `result` and its fields, or `error`.
#[derive(Debug, Serialize)]
struct Stopped {
    serial: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(flatten)]
    outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Failure>,
}

impl Stopped {
    fn code(&self) -> i32 {
        match (&self.outcome, &self.error) {
            (_, Some(error)) => error.code,
            (Some(outcome), None) => exit::for_outcome(outcome),
            (None, None) => exit::OK,
        }
    }
}

pub async fn run(client: &Client, args: StopArgs, json: bool) -> Result<i32> {
    let connections = answer!(
        client.call_ok(Request::Status).await?,
        Response::Status { connections } => connections
    );
    let phones = targets(args, &connections)?;
    let mut stopping = JoinSet::new();
    for (index, phone) in phones.into_iter().enumerate() {
        let known = connections
            .iter()
            .find(|c| c.serial == phone || c.name.as_ref() == Some(&phone));
        let serial = known.map_or(phone, |c| c.serial.clone());
        let name = known.and_then(|c| c.name.clone());
        let calls = client.calls().clone();
        stopping.spawn(async move { (index, stop(calls, serial, name).await) });
    }
    let mut stopped = Vec::new();
    while let Some(done) = stopping.join_next().await {
        let (index, result) = done?;
        stopped.push((index, result?));
    }
    stopped.sort_by_key(|(index, _)| *index);
    let stopped: Vec<Stopped> = stopped.into_iter().map(|(_, s)| s).collect();
    if json {
        print_json(&stopped)?;
    } else if stopped.is_empty() {
        println!("nothing is connected");
    } else {
        for phone in &stopped {
            let label = label(&phone.serial, phone.name.as_deref());
            match (&phone.outcome, &phone.error) {
                (Some(outcome), _) => println!("{label}: {outcome}"),
                (None, Some(error)) => eprintln!("error: {}", error.message),
                (None, None) => {}
            }
        }
    }
    let failed = stopped.iter().map(Stopped::code).find(|c| *c != exit::OK);
    Ok(failed.unwrap_or(exit::OK))
}

async fn stop(
    calls: routedroid_ipc::Calls,
    serial: String,
    name: Option<String>,
) -> Result<Stopped> {
    let request = Request::Stop {
        serial: serial.clone(),
    };
    let (outcome, error) = match calls.call(request).await? {
        Response::Stopped { outcome, .. } => (Some(outcome), None),
        Response::Error { kind, message } => (None, Some(Failure::new(kind, message))),
        other => bail!("unexpected answer from routedroidd: {other:?}"),
    };
    Ok(Stopped {
        serial,
        name,
        outcome,
        error,
    })
}

/// The phones named, every connected one, or the only connected one.
fn targets(args: StopArgs, connections: &[ConnectionInfo]) -> Result<Vec<String>> {
    if args.all {
        return Ok(connections.iter().map(|c| c.serial.clone()).collect());
    }
    if let Some(serial) = args.serial {
        return Ok(vec![serial]);
    }
    if !args.phones.is_empty() {
        return Ok(args.phones);
    }
    match connections {
        [one] => Ok(vec![one.serial.clone()]),
        [] => bail!(usage("nothing is connected".into())),
        many => {
            let phones: Vec<String> = many
                .iter()
                .map(|c| label(&c.serial, c.name.as_deref()))
                .collect();
            bail!(usage(format!(
                "{} phones are connected ({}): say which, or --all",
                many.len(),
                phones.join(", ")
            )))
        }
    }
}

/// Exits 2, like the daemon's own refusals.
fn usage(message: String) -> DaemonError {
    DaemonError {
        kind: Kind::Usage,
        message,
    }
}
