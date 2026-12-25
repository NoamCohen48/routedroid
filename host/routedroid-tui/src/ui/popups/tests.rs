use ratatui::Terminal;
use ratatui::backend::TestBackend;
use routedroid_ipc::{ConnectionInfo, ConnectionState, DeviceInfo, InterfaceInfo};
use routedroid_ipc::{NetworkInfo, Traffic};

use crate::app::{App, Mode};
use crate::form::{Field, StartForm};
use crate::messages::Incoming;

fn screen(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| crate::ui::draw(frame, app)).unwrap();
    let rows: Vec<String> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(80)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect())
        .collect();
    rows.join("\n")
}

fn app(connection: Option<ConnectionState>) -> App {
    let mut app = App::new();
    app.apply(Incoming::Connected);
    app.apply(Incoming::Devices(vec![DeviceInfo {
        serial: "85e49002".into(),
        name: Some("pixel".into()),
        auto: false,
        state: "device".into(),
        model: Some("Pixel_8".into()),
        unusable_reason: None,
        connection,
    }]));
    app
}

fn form() -> StartForm {
    let lan = InterfaceInfo {
        name: "eno1".into(),
        up: true,
        addresses: vec![],
        default_route: true,
        phone_addresses: vec![],
        dhcp: true,
        nat: true,
        ineligible: None,
    };
    StartForm::new("85e49002".into(), &[lan])
}

#[test]
fn the_whole_form_fits_80x24_either_way() {
    for nat in [false, true] {
        let mut form = form();
        form.nat = nat;
        form.focused = Field::Nat;
        let mut app = app(None);
        app.mode = Mode::StartForm(Box::new(form));
        let screen = screen(&app);
        let way = match nat {
            true => ["> [x] NAT", "(none: NAT)", "a free private one"],
            false => ["> [ ] NAT", "‹ eno1 ›", "empty: DHCP"],
        };
        for want in way.into_iter().chain(["Enter to start", "network ADB"]) {
            assert!(screen.contains(want), "{want:?} missing:\n{screen}");
        }
    }
}

#[test]
fn a_nat_connection_says_so() {
    let mut app = app(Some(ConnectionState::Active));
    app.apply(Incoming::Connections(vec![ConnectionInfo {
        serial: "85e49002".into(),
        lan_if: None,
        nat: true,
        tun: "phone0".into(),
        name: Some("pixel".into()),
        mtu: 1400,
        state: ConnectionState::Active,
        started_at: 0,
        network: Some(NetworkInfo {
            phone_ip: "10.82.0.2".parse().unwrap(),
            nat: true,
            host_ip: "10.82.0.1".parse().unwrap(),
            lan_prefix: 24,
            dns: vec!["192.168.1.1".parse().unwrap()],
            lease: None,
        }),
        traffic: Traffic::default(),
    }]));
    let screen = screen(&app);
    assert!(screen.contains("link: NAT via phone0"), "{screen}");
}
