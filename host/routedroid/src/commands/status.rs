//! `routedroid status`: the daemon's live device connections.

use anyhow::Result;
use routedroid_ipc::{Client, ConnectionInfo, Request, Response, via};

use super::answer;
use crate::output::{bytes, header, lease_left, now, print_json, print_table};

pub async fn run(client: &Client, phone: Option<String>, json: bool) -> Result<i32> {
    let mut connections = answer!(
        client.call_ok(Request::Status).await?,
        Response::Status { connections } => connections
    );
    if let Some(phone) = &phone {
        connections.retain(|c| c.serial == *phone || c.name.as_ref() == Some(phone));
    }
    if json {
        print_json(&connections)?;
    } else if connections.is_empty() {
        println!("no connections");
    } else {
        let names = [
            "SERIAL",
            "NAME",
            "PHONE_IP",
            "ADDRESS",
            "VIA",
            "TUN",
            "STATE",
            "TO_PHONE",
            "FROM_PHONE",
            "DROPPED",
        ];
        let mut rows = vec![header(&names)];
        let now = now();
        rows.extend(connections.iter().map(|c| row(c, now)));
        print_table(&rows);
    }
    Ok(0)
}

fn row(connection: &ConnectionInfo, now: u64) -> Vec<String> {
    let traffic = &connection.traffic;
    let network = connection.network.as_ref();
    let phone_ip = network.map(|n| n.phone_ip.to_string());
    // How the phone holds its address: leased (and for how long yet) or static.
    let address = network.map(|n| match &n.lease {
        Some(lease) => format!("leased, {}", lease_left(lease, now)),
        None => "static".into(),
    });
    vec![
        connection.serial.clone(),
        connection.name.clone().unwrap_or_else(|| "-".into()),
        phone_ip.unwrap_or_else(|| "-".into()),
        address.unwrap_or_else(|| "-".into()),
        via(connection.lan_if.as_deref()).into(),
        connection.tun.clone(),
        connection.state.to_string(),
        bytes(traffic.bytes_to_phone),
        bytes(traffic.bytes_from_phone),
        (traffic.dropped_malformed + traffic.dropped_congested).to_string(),
    ]
}
