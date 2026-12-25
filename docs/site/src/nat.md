# NAT mode

A phone connects in one of two ways:

| | LAN mode (the default) | NAT mode (`--nat`) |
|---|---|---|
| The phone's address | its own, on one LAN | private, in a subnet only the PC knows |
| It reaches | that LAN, and beyond through its router | whatever the PC reaches: every LAN, the Internet, a VPN |
| Other machines reach it | yes | no |
| The LAN sees | the phone | the PC |
| Needs from the network | proxy ARP and one more address | nothing |

Use LAN mode to make the phone a host others can reach. Use NAT mode to give the phone the
PC's connections, several at once, or where a network won't accept a second address.

## Allow it

NAT is off until root allows it:

```sh
sudo routedroid setup --nat
```

That allows it out of any interface. To allow only some, list them in
`/etc/routedroid/helper.toml`; running setup again keeps the list:

```toml
[nat]
interfaces = ["*"]              # or names: ["eno1", "wg0"]
subnet = "10.82.0.0/24"         # the default; /16 to /30
```

A policy may allow LANs, NAT, or both.

## Connect

```sh
routedroid start --nat
routedroid remember pixel --nat      # from now on
```

`--nat` and `--lan-if` exclude each other. In the TUI, tick NAT in the connect form.

## Addresses, DNS and routing

The PC takes the first address of the subnet, and each phone a free one after it.
`--phone-ip` asks for a particular one. A subnet that overlaps one of the PC's own networks
or routes is refused: set another in the policy.

The phone is given the PC's DNS servers (from `/run/systemd/resolve/resolv.conf`, else
`/etc/resolv.conf`; a stub on `127.x` cannot be given away), or `8.8.8.8` if there are
none. `--dns` overrides it. Per-domain (split) DNS does not carry over.

**Which interface a packet leaves through is the PC's own routing**, as for the PC's own
traffic: a VPN that is the PC's default route is the phone's too. An interface outside the
list is not used, even if the route points there: that traffic is dropped. An interface
that appears during a connection, such as a VPN coming up, is picked up.

## What it changes

Each phone gets a TUN, a `/32` route and an nftables table that masquerades its traffic
and lets only replies back. Forwarding is turned on for every allowed interface, and what
those interfaces send through the PC to anything but a phone is dropped, unless something
else (Docker, say) already had forwarding on. All of it is undone when the connection ends.

A NAT phone can reach the PC itself, on any of its addresses except loopback. It cannot
reach other phones.

A firewall that drops forwarded traffic needs the same [opening](firewalls.md) as in LAN
mode.
