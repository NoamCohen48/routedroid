---
name: routedroid
description: Put Android phones on the PC's LAN over USB, and take them off, with the `routedroid` command. Use to connect or disconnect a phone, get its LAN IP (to reach a server on the phone, or let LAN machines reach it), check connections, or work out why one fails.
---
<!-- installed by `routedroid skill install`; reinstalling replaces this file -->

# Routedroid

`routedroid` gives each USB-attached Android phone its own IPv4 address on the PC's LAN.
A connection belongs to the daemon, so it stays up after your command returns. Always pass
`--json`.

## Connect, use, disconnect

```sh
routedroid --json devices                 # what adb sees: serial, name, model, unusable_reason, connection
routedroid --json connect SERIAL          # returns once the phone is on the LAN; prints phone_ip
routedroid --json connect A B             # several phones
routedroid --json connect --all           # every usable phone
routedroid --json status                  # live connections: state, address, traffic
routedroid --json status SERIAL           # one of them; [] if not connected
routedroid --json disconnect SERIAL       # or several, or --all
```

- A phone is a serial or a remembered name. With exactly one attached you may leave it out,
  but name it when other people or agents share this PC, and disconnect only phones you
  connected: never `--all` in that case.
- `connect` is safe to repeat: a connected phone returns `"ok": true` with
  `"already_connected": true`.
- `connect` and `disconnect` print an array, one object per phone. `connect`: `serial`,
  `ok`, `state`, `phone_ip`, `lan_if` (or `nat`), `error`. `disconnect`: `serial`, then `result`
  (`clean` or `failed`), or `error` if there was nothing to disconnect.
- Do not use `start` without `--detach`: it blocks until the connection ends.

## When it needs a person

`connect` waits up to 150 s (`--timeout 60s` changes it). While it waits, stderr says what
holds it up. If the phone is locked, or shows the VPN permission dialog (first connection
only), **ask the user** to unlock it and accept, then run the same `connect` again. Do not
tap through the dialog yourself unless the user asked you to.

## Options

```sh
routedroid connect SERIAL --lan-if eno1                 # when the policy allows several LANs
routedroid connect SERIAL --phone-ip 192.168.1.201      # a chosen address instead of DHCP
routedroid connect SERIAL --nat                         # share all the PC's connections instead
routedroid connect SERIAL --name pixel --remember       # name it; auto-connect when plugged in
routedroid --json phones                                # remembered phones
routedroid forget pixel
routedroid --json interfaces                            # which LANs phones may join, and why not
```

With `--nat` the phone reaches what the PC reaches, but nothing can reach the phone: do not
use it to get at a server on the phone. The policy must allow it (`sudo routedroid setup
--nat`).

A serial like `127.0.0.1:15561` or `192.168.1.7:5555` is adb over the network (some emulator
pools, wireless debugging). It is refused unless you pass `--allow-network-adb`, which is
untested: the phone's VPN may cut adb itself. Prefer a USB phone.

## Failures

Each failed phone has `error.kind` and `error.message`; a failed command prints
`{"error": {...}}` on stderr. The message says what to do.

| Exit | Kind | Usual fix |
|---|---|---|
| 2 | `usage` | bad argument, unknown phone, or the policy forbids it |
| 3 | `daemon_unreachable` | `systemctl --user start routedroid` |
| 4 | `daemon_incompatible` | `systemctl --user restart routedroid` after an upgrade |
| 10 | `adb` | phone unplugged or unauthorized |
| 14 | `vpn` | VPN permission declined or stopped on the phone |
| 15 | `helper` | run `routedroid doctor` |
| 16 | `timeout` | unlock the phone, then `connect` again |

`routedroid --json doctor` checks everything. `doctor --repair` and `sudo routedroid setup`
change the PC (setup needs the user's sudo password): ask the user first.

`routedroid COMMAND --help` lists every option.
