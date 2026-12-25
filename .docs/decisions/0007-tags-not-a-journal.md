# 0007 — Kernel tags and one small record, not a journal

Status: accepted, 2026-12-25. Replaces the write-ahead journal of
[0001](0001-feasibility-results.md) and the reference-counted sysctl claims of
[0004](0004-multi-session-helper.md).

## Problem

Every change the helper made was written to a journal in `/var/lib/routedroid` and synced to
disk, before and after, and undone by replaying it. Shared sysctls had claim files with
holders and boot ids. A crash could fall between any two of those writes, so each needed its
own recovery and its own kill tests.

But the kernel already knew nearly all of it. A TUN goes with its process, and the nftables
table, the rule, the routes and the proxy ARP entry all say whose they are. The journal was a
second copy of that state, and most of the code was there to keep the two copies agreeing.

## Decision

- **The TUN is the session's life.** A tagged object whose session has no TUN is a leftover.
- **One record per session** holds only what the kernel cannot say: the address and LAN, the
  LAN's `forwarding` before Routedroid, and the lease. It is written once, before the first
  change, and removed after the last undo.
- **On `/run`**: neither the records nor the kernel state survive a reboot, so there is nothing
  to sync and no boot to compare.
- **One lock** for all helper processes around start, end and sweep. No session is ever seen
  half made by another.
- **A second session on the same LAN copies the first one's baseline**; whoever leaves last
  restores it. That replaces the holder lists.
- **A sweep before every session**, not before the caller is admitted: a user outside the
  group cannot make the helper do anything.

## Consequences

- The kill matrix kills the helper after each step instead of at three points around it.
- If a record is lost, `forwarding` stays on for that interface, and the lease runs out by
  itself. Everything else is still found by its tag.
- After a power loss there is nothing to clean up. A lease not released expires.
- An upgrade ignores old journals. A session running through the upgrade ends normally with
  its old helper; if that helper is killed, its tagged objects are swept, but its lease and its
  `forwarding` are not.

## Not done: handing the TUN to the daemon

Passing the TUN's file descriptor to the daemon would remove one hop per packet. Measured in a
network namespace with the test client, the helper relays 50,000 echo requests and their
replies in 0.4 s: about 250,000 packets a second, or 4 µs each. That is about 2.8 Gbit/s of
1400-byte packets, several times what adb carries over USB. In exchange, the daemon could hold
the TUN open after the helper died, and a session would no longer end with its helper, which
is what this decision rests on. The relay stays.
