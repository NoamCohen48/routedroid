# Architecture

What Routedroid is built from and why it is built that way. The wire protocol between the PC
and the phone is in [`protocol/version-1.md`](../protocol/version-1.md); how each choice was
made is in [`decisions/`](decisions/).

## The idea

An unrooted Android phone becomes a host with its own IPv4 address on a LAN the PC is
connected to. Raw IP packets travel over adb; Linux routes them. There is no socket proxy and
no Ethernet bridge, and no NAT unless a connection asks for NAT mode
([0008](decisions/0008-nat-mode.md)).

```text
LAN host ── LAN ── eno1 (proxy ARP) ── phone0 (TUN) ── adb ── VpnService ── apps on the phone
```

One phone has one address on one LAN, the one the operator picks. Android's `VpnService`
installs routes without a preferred source, so a phone with two addresses would always speak
from the first ([0001](decisions/0001-feasibility-results.md)).

## The parts

| Part | Runs as | Owns |
|---|---|---|
| `routedroid`, `routedroid-tui` | the user | nothing: they ask the daemon |
| `routedroidd` | the user (`systemctl --user`) | adb, the connections, the protocol session with the app |
| `routedroid-helper` | root, one process per connection | the TUN, every network change, the DHCP lease |
| the app | the phone | the VPN |

- **Clients ↔ daemon**: JSON lines over a Unix socket only the user can open
  (`routedroid-ipc`). A connection outlives the client that asked for it
  ([0003](decisions/0003-daemon-split.md)).
- **Daemon ↔ helper**: one `SOCK_SEQPACKET` connection per phone, carrying typed requests and
  whole packets (`routedroid-helper-ipc`). When it closes, the helper undoes the session.
- **Daemon ↔ app**: frames over TCP through `adb reverse` (`routedroid-proto`,
  `android/protocol`), after both sides proved they know a one-time secret written to the
  phone over adb.

A **device connection** is a phone being on the LAN; a **session** is one protocol
conversation with the app, or one helper process's set of network changes
([0005](decisions/0005-connections-not-sessions.md)). An unplugged phone ends its protocol
session but not its connection: the helper's session, with the address and lease, is held for
`--reconnect-wait`.

## The helper

The helper is the only part with privileges, so it takes orders it can check: a LAN
interface, a TUN name, a device id, an MTU, and an address or none. It derives everything else
itself. `/etc/routedroid/helper.toml` says which interfaces and addresses are allowed, and is
checked before anything is changed or sent.

A session is applied in this order, so that nothing passes before the firewall exists and
nothing is attracted before it can be delivered:

1. the lease, if no address was asked for, and an ARP probe of the address;
2. a TUN, whose `ifalias` is the session's tag, `routedroid:<id>`;
3. the nftables table `inet routedroid_<tun>`, whose comment is the same tag;
4. `forwarding` on the TUN and the LAN interface;
5. a proxy ARP entry for the phone's address (protocol 82);
6. the phone's egress: a rule and a table of its own (protocol 82);
7. a `/32` route to the phone through the TUN.

### Undo

**A session lives exactly as long as its TUN.** The TUN is not persistent: when the helper
process ends, however it ends, the kernel removes the TUN and its routes. Whatever else
carries the tag of a session with no TUN is a leftover, and can be removed by looking at the
kernel alone.

Three things cannot be read back from the kernel: which address and LAN a session served, what
the LAN's `forwarding` was before, and the lease to give back. The helper writes them to
`/run/routedroid/sessions/<id>.json` before it changes anything. `/run` is a tmpfs, so the
records vanish with the kernel state they describe
([0007](decisions/0007-tags-not-a-journal.md)).

Starting, ending and sweeping all happen under one file lock in that directory, shared by all
helper processes. The same undo runs in every case:

- on `Stop`, or when the daemon's connection closes;
- in `ExecStopPost=routedroid-helper cleanup`, after any exit of the helper, SIGKILL included;
- before each new session starts;
- in `routedroid doctor --repair`.

Undo touches only objects with a Routedroid tag, or with protocol 82 and a phone's address.

### Routing

Linux gets `PHONE/32 dev phone0 src HOST_IP`. The phone's address is never added to the LAN
interface, so the PC does not treat it as its own.

The phone's traffic never uses the PC's main routing table. A rule, `from PHONE lookup TABLE`
at priority 1082, sends it to a table numbered as the phone's address, which holds the LAN's
subnet, the LAN's gateway (the lease's router, else the interface's own default route) and an
`unreachable` default. It leaves through its LAN or not at all, whatever VPN or uplink the PC
uses.

### ARP

One proxy ARP entry per phone (`ip neigh add proxy`). The `proxy_arp` sysctl would answer for
every address the PC routes elsewhere, which with two interfaces on one LAN is the whole LAN.

### Firewall

Each table's chains have policy accept and match only their own TUN, with one exception, the
guard. The phone may send only from its address, only to its LAN interface and to the PC's
address there. DHCP between the phone and the LAN is dropped: the lease is the helper's
business. Phones cannot reach each other through the PC.

Forwarding is a property of an interface, so turning it on for a phone would let the LAN use
the PC as a router. The **guard** chain drops what the LAN sends through the PC to anything
but a phone, for as long as Routedroid is the only reason the interface forwards.

An accept here cannot override a drop in the host's own firewall. `routedroid doctor` finds
such chains and prints the command for each.

### Changes underneath

The kernel drops proxy ARP entries when a cable is pulled and routes when their source
address goes. The helper listens for such changes and restores what is missing. It ends the
session, with the reason, if the PC gets another address on the LAN for more than 10 s, the
interface goes down, or another station claims the phone's address.

### NAT mode

The phone's address is private, and the PC's main routing table carries its traffic. There is
no lease, proxy ARP or routing table of its own; the session adds an address to the TUN
(the PC's end), `forwarding` on every allowed interface, and masquerading in its table. The
watcher claims interfaces that appear. The record holds one `forwarding` baseline per
interface.

## DHCP

`routedroid-dhcp` is one more DHCP client on the LAN interface, with the interface's MAC
address and a client identifier of its own, `routedroid:<device>:<mac>`, where `<device>` is a
hash of the adb serial. It uses a raw `AF_PACKET` socket, and the lease is never configured on
the PC.

| Operation | Sent to | IPv4 source → destination | `ciaddr` | Options |
|---|---|---|---|---|
| DISCOVER | broadcast | `0.0.0.0 → 255.255.255.255` | 0 | 61, broadcast flag |
| REQUEST, selecting | broadcast | `0.0.0.0 → 255.255.255.255` | 0 | 50, 54 |
| REQUEST, init-reboot | broadcast | `0.0.0.0 → 255.255.255.255` | 0 | 50, no 54 |
| REQUEST, renewing | server or next hop | `LEASE → SERVER` | lease | no 50, no 54 |
| REQUEST, rebinding | broadcast | `LEASE → 255.255.255.255` | lease | no 50, no 54 |
| DECLINE | broadcast | `0.0.0.0 → 255.255.255.255` | 0 | 50, 54 |
| RELEASE | server or next hop | `LEASE → SERVER` | lease | 54 |

A reply counts only if its transaction id, hardware address, client identifier and server
match. An offered address is probed with ARP before use (RFC 5227) and declined if someone has
it. A stop during any of this is answered at once, and an address already granted is released.

## The daemon

Three components, none of which knows the whole
([0006](decisions/0006-components-not-a-daemon-object.md)): `AttachedDevices` (what adb
reports), `DeviceConnections` (the phones on the LAN), and `EventBus`.

A connection goes: install the app if needed, start the helper's session, make the
`adb reverse` mapping, write the secret to the app, launch it, authenticate, configure the
VPN, relay. A failure or a stop at any point undoes what was done.

Each phone's TUN is `phoneN`. A daemon knows only its own user's phones, so the helper takes
the next free name if another user has the one asked for, unless the user named it.

Queues are bounded in both directions. At the helper a full queue drops the packet, as a
router's would, so TCP inside the tunnel backs off. A packet always passes unchanged, and
one whose IPv4 header does not match its length is dropped.

## The phone

The app accepts a session only if its launch names the secret that adb's shell user wrote to
`BootstrapProvider`, and only from a peer that proves it knows that secret. It holds the
address as a `/32`, a default route, and the DNS servers it was given. It does not call
`allowBypass()`: an app that could leave the VPN would not be on the LAN.

## Trust

- The daemon treats the phone's bytes as hostile: lengths, states and packets are checked.
- The helper treats the daemon as an ordinary local user: group `routedroid` admits it, the
  policy bounds it. The socket counts connections per user, so one user cannot take every slot.
- The helper's unit runs with `CAP_NET_ADMIN` and `CAP_NET_RAW` only, a read-only filesystem
  and a syscall filter.
- Listeners bind to loopback. Network adb serials are refused unless allowed explicitly.

## Limits

IPv4 only; no broadcast or multicast discovery; not for networks that tie one address to one
MAC (strict DHCP snooping, some 802.1X). Not hidden: the phone shows that a VPN is active.
