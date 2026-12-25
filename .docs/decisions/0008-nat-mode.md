# 0008 — NAT as a second mode

Status: accepted, 2026-12-25. Extends [0001](0001-feasibility-results.md), which keeps
version 1 to one LAN interface and says never to NAT silently.

## Problem

A phone on a LAN reaches that LAN only. Android gives it one source address, so it cannot
be on several LANs at once, and users want the PC's other connections too.

## Decision

- **A second mode, chosen per connection** (`--nat`), never a fallback: the phone gets a
  private address and the PC masquerades it. LAN mode stays the default and is unchanged.
- **Off until the root policy has `[nat]`**, which also bounds the interfaces.
- **The kernel's NAT**, not a userspace relay as gnirehtet has: any IP protocol works,
  ICMP included, and the daemon and app need no connection tracking. It costs what the
  helper already needs, `CAP_NET_ADMIN` and nftables.
- **The PC's routing picks the interface.** The policy only says which ones may be
  picked, and a connection cannot narrow that: the policy is the one place for it.
- **Forwarding is claimed per arriving interface**, each with its own baseline in the
  session's record, since replies are forwarded on the interface they arrive on. The guard
  chain covers every interface that forwards only because of Routedroid.

## Consequences

- Nothing outside the PC can reach a NAT phone.
- A session changes several interfaces' `forwarding`, and follows interfaces that appear.
- The phone app and the phone protocol are unchanged.
