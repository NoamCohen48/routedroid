# routedroid-helper

The privileged side of Routedroid. `routedroidd` is its only controller. What it sets up for a
phone, in which order and why, is in [the architecture](../../.docs/architecture.md); this page
is about the program.

## How it runs

- **One process per phone.** The socket unit is `Accept=yes`, so every connection gets its own
  `routedroid-helper@<n>.service`, and one crash never touches another phone's session.
- **Typed requests** over a Unix `SOCK_SEQPACKET` socket: `Start`, `Stop`, `Ping`,
  `Interfaces`, `Inspect`, `Repair`. Once a session is up, whole IPv4 packets travel over the
  same connection. `Stop` is answered at any time, also while the helper is still leasing.
- **Admission first.** Anyone may connect; the helper reads the peer's uid and closes the
  connection of anyone but root and the members of group `routedroid`, before it reads a
  request or touches anything.
- **Policy next.** `/etc/routedroid/helper.toml` (root-owned, not writable by others) names the
  LAN interfaces, the phone addresses allowed there, and whether phones may lease one. Anything
  else is `Refused` before a change is made or a packet sent. So are gateways, the host's own
  addresses, known neighbours, routed addresses, and an address that answers ARP.
- **When the controller goes away**, the helper undoes the session and exits.

## Undo

The TUN goes with the process. Everything else carries the session's tag
(`routedroid:<id>`), or route protocol 82 and the phone's address. What the kernel cannot say
(the address and LAN, the LAN's `forwarding` before, the lease) is in
`/run/routedroid/sessions/<id>.json`, written before the first change.

| Command | What it does |
|---|---|
| `routedroid-helper cleanup` | undo every dead session; systemd runs it after every exit (`ExecStopPost`) |
| `routedroid-helper check` | exit 1 while something is left of a dead session |
| `routedroid-helper doctor [--repair]` | the same as `routedroid doctor` shows, as root |

Each new session sweeps dead ones first. A live session is never touched, nor is an object
without Routedroid's tag, whatever its name.

`forwarding` on the LAN interface is put back when the last session there ends, unless
`ip_forward` was turned on meanwhile. Someone setting that one interface to 1 while it already
is 1 cannot be noticed.

## Run

```sh
cargo build --release                               # in host/
sudo host/install.sh                                # binaries, units, group, deny-all policy
sudo routedroid setup                               # your group, your LAN interface, your daemon
sudo host/install.sh --uninstall
```

## Test rigs

In `integration-tests/helper/`; none needs root. They use a stand-in controller and a crash
hook that exist only with `--features testing` and are never installed.

```sh
cargo build --release -p routedroid-helper --features testing
integration-tests/helper/kill-matrix.sh userns
```

| Rig | What it checks |
|---|---|
| `kill-matrix.sh` | SIGKILL of the helper after every step of a session's start and end, and of the client: cleanup returns the kernel to where it was. `sudo kill-matrix.sh systemd LAN_IF PHONE_IP` does the same with the installed units |
| `multi-session.sh` | two phones on one LAN, phones kept apart, names and addresses in use, another user's phones, one session's death, a lost record |
| `host-changes.sh` | ARP and forwarding for nobody but the phone, Docker starting meanwhile, addresses and cables that come and go |
| `nat-session.sh` | NAT: out of two interfaces and not a third, one that comes up later, two phones, the LAN kept out |
| `dhcp-session.sh` | against dnsmasq: lease, renewal, release, conflicts, refusals, a stop while leasing, egress through the LAN's router, the interface vanishing. `RENEW=0` skips a 70 s wait |
