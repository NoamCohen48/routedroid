//! Which phones `connect` means, and a start for each one that has no
//! connection yet.

use anyhow::{Result, bail};
use routedroid_ipc::{
    Calls, ConnectionInfo, ConnectionState, DaemonError, DeviceInfo, Kind, Request, Response, via,
};

use super::ConnectArgs;
use super::report::Phone;
use crate::commands::answer;
use crate::commands::options::Options;
use crate::commands::phones::remember;
use crate::exit::Failure;

pub async fn begin(calls: &Calls, args: &ConnectArgs) -> Result<Vec<Phone>> {
    let targets = targets(calls, args).await?;
    if targets.len() > 1 {
        one_phone_only(args)?;
    }
    let mut phones: Vec<Phone> = Vec::new();
    for target in targets {
        let phone = match one(calls, args, target.clone()).await {
            Ok(phone) => phone,
            // With no phone named, there is no phone to report it under.
            Err(error) => match (target, error.downcast_ref::<DaemonError>()) {
                (Some(target), Some(_)) => {
                    let mut phone = Phone::new(target);
                    phone.error = Some(Failure::of(&error));
                    phone
                }
                _ => return Err(error),
            },
        };
        // The same phone by name and by serial is one phone.
        if !phones.iter().any(|p| p.serial == phone.serial) {
            phones.push(phone);
        }
    }
    Ok(phones)
}

/// The phones asked for; `None` leaves the choice (or the refusal) to the daemon.
async fn targets(calls: &Calls, args: &ConnectArgs) -> Result<Vec<Option<String>>> {
    if !args.phones.is_empty() {
        return Ok(args.phones.iter().cloned().map(Some).collect());
    }
    if let (false, Some(serial)) = (args.all, &args.serial) {
        return Ok(vec![Some(serial.clone())]);
    }
    let devices = answer!(
        calls.call_ok(Request::Devices).await?,
        Response::Devices { devices } => devices
    );
    let found = usable_or_connected(&devices, &status(calls).await?);
    match (args.all, found.as_slice()) {
        (true, []) => bail!(DaemonError {
            kind: Kind::Usage,
            message: "no phone ready to connect (see `routedroid devices`)".into(),
        }),
        (true, _) => Ok(found.into_iter().map(Some).collect()),
        (false, [one]) => Ok(vec![Some(one.clone())]),
        (false, _) => Ok(vec![None]),
    }
}

/// Connected phones (one reconnecting may be gone from adb), then the
/// attached ones that could be.
pub fn usable_or_connected(devices: &[DeviceInfo], connections: &[ConnectionInfo]) -> Vec<String> {
    let mut serials: Vec<String> = connections.iter().map(|c| c.serial.clone()).collect();
    for device in devices {
        let usable = device.state == "device" && device.unusable_reason.is_none();
        if usable && !serials.contains(&device.serial) {
            serials.push(device.serial.clone());
        }
    }
    serials
}

/// Options that name one address, name or interface cannot be given to many.
fn one_phone_only(args: &ConnectArgs) -> Result<()> {
    let attach = &args.attach;
    let given = [
        ("--phone-ip", attach.options.phone_ip.is_some()),
        ("--name", attach.name.is_some()),
        ("--tun", attach.tun.is_some()),
    ];
    if let Some((flag, _)) = given.iter().find(|(_, given)| *given) {
        bail!(DaemonError {
            kind: Kind::Usage,
            message: format!("{flag} takes one phone at a time"),
        });
    }
    Ok(())
}

async fn one(calls: &Calls, args: &ConnectArgs, target: Option<String>) -> Result<Phone> {
    let connections = status(calls).await?;
    let existing = target.as_ref().and_then(|key| {
        connections
            .iter()
            .find(|c| c.serial == *key || c.name.as_ref() == Some(key))
    });
    let phone = match existing {
        Some(info) => already(args, info)?,
        None => {
            let request = Request::Start(args.attach.request(target));
            let (serial, name, lan_if, nat, phone_ip, tun) = answer!(
                calls.call_ok(request).await?,
                Response::Started { serial, name, lan_if, nat, phone_ip, tun } =>
                    (serial, name, lan_if, nat, phone_ip, tun)
            );
            let mut phone = Phone::new(serial);
            (phone.name, phone.phone_ip) = (name, phone_ip);
            (phone.lan_if, phone.nat, phone.tun) = (lan_if, nat, Some(tun));
            phone
        }
    };
    let mut phone = phone;
    if args.attach.remembers() {
        let name = args.attach.name.clone();
        let options = &args.attach.options;
        let remembered = remember(calls, &phone.serial, name, Some(true), options).await?;
        phone.name = remembered.name;
    }
    Ok(phone)
}

/// A phone that has a connection: fine, unless it is not the one asked for.
pub fn already(args: &ConnectArgs, info: &ConnectionInfo) -> Result<Phone> {
    let refuse = |message: String| {
        Err(DaemonError {
            kind: Kind::Usage,
            message,
        }
        .into())
    };
    let serial = &info.serial;
    if info.state == ConnectionState::Stopping {
        return refuse(format!("{serial} is still disconnecting: try again"));
    }
    let options = &args.attach.options;
    if other_way(options, info) {
        return refuse(format!(
            "{serial} is already connected on {}: disconnect it first",
            via(info.lan_if.as_deref())
        ));
    }
    let held = info.network.as_ref().map(|n| n.phone_ip);
    if let (Some(wanted), Some(held)) = (options.phone_ip, held)
        && wanted != held
    {
        return refuse(format!(
            "{serial} is already connected as {held}: disconnect it first"
        ));
    }
    let mut phone = Phone::new(serial.clone());
    phone.update(info);
    phone.already_connected = true;
    Ok(phone)
}

/// Whether the options ask to reach the network otherwise than `info` does.
fn other_way(options: &Options, info: &ConnectionInfo) -> bool {
    match (&options.lan_if, options.nat) {
        (Some(lan_if), _) => info.lan_if.as_ref() != Some(lan_if),
        (None, true) => !info.nat,
        (None, false) => false,
    }
}

pub async fn status(calls: &Calls) -> Result<Vec<ConnectionInfo>> {
    Ok(answer!(
        calls.call_ok(Request::Status).await?,
        Response::Status { connections } => connections
    ))
}
