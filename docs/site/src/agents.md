# Scripts and coding agents

`connect` and `disconnect` are made to be run by something that reads the result: a script,
or a coding agent such as Claude Code or Codex.

```sh
routedroid --json connect pixel          # returns once the phone is on the LAN
routedroid --json connect pixel a52      # several phones
routedroid --json connect --all          # every usable phone
routedroid --json status pixel           # one connection; [] if there is none
routedroid --json disconnect --all       # or name the phones
```

A connection belongs to the daemon, so it stays up after `connect` returns. `connect` is
safe to repeat: a phone already connected counts as success. If it is not connected the way
you asked (another `--lan-if`, `--nat` or `--phone-ip`), that is an error.

## The skill

A skill is a short instruction file that an agent reads when the task calls for it. This one
tells it how to connect and disconnect phones, what each failure means, and when to ask you
to unlock a phone or accept the VPN dialog.

```sh
routedroid skill install              # for the agents found in your home directory
routedroid skill install --project    # into this project's .claude/ and .agents/
routedroid skill uninstall
routedroid skill show                 # print it, for any other agent
```

| `--agent` | Written to | Read by |
|---|---|---|
| `claude` | `~/.claude/skills/routedroid/` (or under `$CLAUDE_CONFIG_DIR`) | Claude Code |
| `agents` | `~/.agents/skills/routedroid/` | Codex, opencode and others |

`--dir DIR` writes into any other skills directory. The skill is part of the `routedroid`
binary, so run `skill install` again after an upgrade. A `SKILL.md` that Routedroid did not
write is left alone unless you pass `--force`. The installed file is replaced on reinstall,
so keep your own notes elsewhere.

## What connect prints

With `--json`, one array with an object per phone:

```json
[
  {
    "serial": "R58M",
    "name": "pixel",
    "ok": true,
    "already_connected": false,
    "state": "active",
    "phone_ip": "192.168.1.50",
    "lan_if": "eno1",
    "tun": "phone0"
  }
]
```

A phone that did not make it has `"ok": false` and an `error` with `kind` and `message`. The
exit code is the [code](exit-codes.md) of the first failed phone. What holds a phone up (a
locked screen, the VPN dialog) is written to stderr while waiting; with `--json`, stderr
stays quiet and the last state is in the result.

`--timeout` (150 s by default) bounds the wait. A phone still on its way then fails with
`timeout`, but keeps trying: run `connect` again to go on waiting, or `disconnect` it.

`disconnect` (the same command as `stop`) prints an array too: `serial`, `name`, and then
`result` (`clean` or `failed`) with its `reason` or `message`, or `error` when there was
nothing to disconnect.

## When the command itself fails

With `--json`, a failure is one JSON line on stderr:

```json
{"error":{"kind":"daemon_unreachable","message":"cannot reach routedroidd at ...","hint":"start the daemon with `systemctl --user start routedroid`"}}
```
