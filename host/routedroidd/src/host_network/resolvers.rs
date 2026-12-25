//! The host's own DNS servers, which a NAT phone is given: its traffic is the
//! host's, so it can ask what the host asks.

use std::net::Ipv4Addr;

use tracing::warn;

/// Where systemd-resolved lists the real servers behind its local stub,
/// then the file everything else writes.
const FILES: [&str; 2] = ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"];
/// As many as the control API accepts.
const MAX: usize = 4;
/// Given when the host names no server the phone could reach.
const PUBLIC: Ipv4Addr = Ipv4Addr::new(8, 8, 8, 8);

pub fn host_resolvers() -> Vec<Ipv4Addr> {
    let found = FILES
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| parse(&text))
        .find(|servers| !servers.is_empty());
    found.unwrap_or_else(|| {
        warn!(
            fallback = %PUBLIC,
            "the host names no DNS server a phone could reach; using a public one"
        );
        vec![PUBLIC]
    })
}

/// The IPv4 `nameserver`s that mean the same to the phone as to the host: a
/// loopback stub or a link-local address does not.
fn parse(text: &str) -> Vec<Ipv4Addr> {
    let mut servers = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() != Some("nameserver") {
            continue;
        }
        let Some(server) = words.next().and_then(|w| w.parse::<Ipv4Addr>().ok()) else {
            continue;
        };
        let local = server.is_loopback() || server.is_link_local() || server.is_unspecified();
        if !local && !servers.contains(&server) && servers.len() < MAX {
            servers.push(server);
        }
    }
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_servers_the_phone_can_reach() {
        let text = "# stub\nnameserver 127.0.0.53\nnameserver fe80::1\nsearch lan\n\
                    nameserver 192.168.1.1\nnameserver 9.9.9.9\nnameserver 192.168.1.1\n";
        let expected = [Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(9, 9, 9, 9)];
        assert_eq!(parse(text), expected);
    }

    #[test]
    fn no_more_than_the_phone_takes() {
        let text: String = (1..9).map(|n| format!("nameserver 10.0.0.{n}\n")).collect();
        assert_eq!(parse(&text).len(), MAX);
    }
}
