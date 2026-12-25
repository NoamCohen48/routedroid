//! `connect` and `stop` against a scripted daemon on a real socket.

use std::path::PathBuf;

use clap::Parser;
use routedroid_ipc::{Client, ConnectionInfo, ConnectionState, Request, Response, Traffic};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

use super::begin::{already, usable_or_connected};
use super::*;
use crate::commands::stop::{self, StopArgs};
use crate::exit;

#[derive(Parser)]
struct Connect {
    #[command(flatten)]
    args: ConnectArgs,
}

#[derive(Parser)]
struct Stop {
    #[command(flatten)]
    args: StopArgs,
}

fn info(serial: &str, state: ConnectionState) -> ConnectionInfo {
    ConnectionInfo {
        serial: serial.into(),
        name: None,
        lan_if: Some("lan0".into()),
        nat: false,
        tun: "phone0".into(),
        mtu: 1400,
        state,
        started_at: 0,
        network: None,
        traffic: Traffic::default(),
    }
}

#[derive(Clone, Copy)]
struct Script {
    /// Phones connected (and active) before the command.
    connected: &'static [&'static str],
    /// The events that follow a start of each serial, as JSON state objects.
    after_start: &'static str,
}

/// A daemon that knows just enough; returns its socket.
fn daemon(name: &str, script: Script) -> PathBuf {
    let path = std::env::temp_dir().join(format!("rd-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let socket = path.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        // One client each, so the file can go as soon as it is in.
        let _ = std::fs::remove_file(&socket);
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();
        let mut live: Vec<ConnectionInfo> = script
            .connected
            .iter()
            .map(|s| info(s, ConnectionState::Active))
            .collect();
        while let Ok(Some(line)) = lines.next_line().await {
            let message: routedroid_ipc::ClientMessage = serde_json::from_str(&line).unwrap();
            let mut events = Vec::new();
            let response = match message.request {
                Request::Version => Response::Version {
                    daemon: "test".into(),
                    api: routedroid_ipc::API_VERSION,
                },
                Request::Subscribe => Response::Subscribed,
                Request::Status => Response::Status {
                    connections: live.clone(),
                },
                Request::Start(start) => {
                    let serial = start.serial.unwrap();
                    let state: ConnectionState = serde_json::from_str(script.after_start).unwrap();
                    live.push(info(&serial, state.clone()));
                    events.push(serde_json::json!({
                        "msg": "event", "event": "connection", "serial": serial, "state": state,
                    }));
                    Response::Started {
                        serial,
                        name: None,
                        lan_if: Some("lan0".into()),
                        nat: false,
                        phone_ip: None,
                        tun: "phone0".into(),
                    }
                }
                Request::Stop { serial } if live.iter().any(|c| c.serial == serial) => {
                    Response::Stopped {
                        serial,
                        outcome: serde_json::from_str(r#"{"result":"clean","reason":"stopped"}"#)
                            .unwrap(),
                    }
                }
                Request::Stop { serial } => Response::Error {
                    kind: routedroid_ipc::Kind::Usage,
                    message: format!("{serial} is not connected"),
                },
                other => panic!("unexpected {other:?}"),
            };
            let answer = routedroid_ipc::ServerMessage::Response {
                id: message.id,
                response,
            };
            let mut out = serde_json::to_string(&answer).unwrap() + "\n";
            for event in events {
                out += &format!("{event}\n");
            }
            write.write_all(out.as_bytes()).await.unwrap();
        }
    });
    path
}

async fn connect(name: &str, script: Script, argv: &[&str]) -> i32 {
    let client = Client::connect(&daemon(name, script)).await.unwrap();
    let argv = ["connect"].iter().chain(argv);
    let args = Connect::try_parse_from(argv).unwrap().args;
    run(client, args, true).await.unwrap()
}

const ACTIVE: Script = Script {
    connected: &["OLD"],
    after_start: r#"{"state":"active"}"#,
};

#[tokio::test]
async fn several_phones_connected_or_not_all_succeed() {
    assert_eq!(
        connect("several", ACTIVE, &["A", "B", "OLD"]).await,
        exit::OK
    );
}

#[tokio::test]
async fn a_connection_that_fails_gives_its_kinds_code() {
    let script = Script {
        connected: &[],
        after_start: r#"{"state":"ended","outcome":{"result":"failed","kind":"vpn","message":"declined"}}"#,
    };
    assert_eq!(connect("fails", script, &["A"]).await, 14);
}

#[tokio::test]
async fn a_phone_still_waiting_at_the_timeout_exits_16() {
    let script = Script {
        connected: &[],
        after_start: r#"{"state":"handshaking","screen":"locked"}"#,
    };
    assert_eq!(
        connect("slow", script, &["A", "--timeout", "100ms"]).await,
        16
    );
}

#[tokio::test]
async fn stopping_reports_every_phone_and_fails_on_one_not_connected() {
    let stop = async |name, argv: &[&str]| {
        let client = Client::connect(&daemon(name, ACTIVE)).await.unwrap();
        let argv = ["stop"].iter().chain(argv);
        let args = Stop::try_parse_from(argv).unwrap().args;
        stop::run(&client, args, true).await.unwrap()
    };
    assert_eq!(stop("stop-all", &["--all"]).await, exit::OK);
    assert_eq!(stop("stop-only", &[]).await, exit::OK);
    assert_eq!(stop("stop-some", &["OLD", "NOPE"]).await, 2);
}

#[test]
fn an_existing_connection_must_be_the_one_asked_for() {
    let parse = |argv: &[&str]| {
        let argv = ["connect"].iter().chain(argv);
        Connect::try_parse_from(argv).unwrap().args
    };
    let held = info("A", ConnectionState::Active);
    let phone = already(&parse(&["A"]), &held).unwrap();
    assert!(phone.ok && phone.already_connected);
    assert!(already(&parse(&["A", "--lan-if", "eth9"]), &held).is_err());
    let stopping = info("A", ConnectionState::Stopping);
    assert!(already(&parse(&["A"]), &stopping).is_err());
}

#[test]
fn all_means_the_connected_and_the_usable() {
    let device = |serial: &str, state: &str| routedroid_ipc::DeviceInfo {
        serial: serial.into(),
        name: None,
        auto: false,
        state: state.into(),
        model: None,
        unusable_reason: (state != "device").then(|| "unauthorized".into()),
        connection: None,
    };
    let devices = [device("A", "device"), device("B", "unauthorized")];
    let held = [info("GONE", ConnectionState::Active)];
    assert_eq!(usable_or_connected(&devices, &held), ["GONE", "A"]);
}
