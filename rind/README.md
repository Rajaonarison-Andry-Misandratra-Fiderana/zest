# rind

**A runtime probe for AI agents.** Where [pith](../pith) answers *"where is the code"*,
rind answers *"what is it actually doing right now"* — as one deterministic line, not
500 lines of logs.

Local, zero dependencies (just `std` + `systemctl`/`journalctl`/`/proc`), no LLM. The
runtime half of a debugging loop: static tools tell you where the code is; rind tells
you whether it's up and, if not, why.

## Why

> An agent kept "fixing" a dead daemon by editing code. The cause was never in the
> code: the service was in `start-limit-hit` after 5 crashes. `systemctl status` had
> the answer buried in a screen of output. rind gives it in one line:
>
> ```
> rind why lemond
> lemond: FAILED — start limit hit (exit 1)  [restarts=5 since=…]
>   ┆ selfcheck: analog read failed
> ```

## Install

```sh
git clone <this> rind && cd rind && ./install.sh      # → ~/.local/bin/rind
```

Needs a Rust toolchain. Works with or without systemd (falls back to a `/proc` process
scan), so it's fine on systemd-less setups.

## Use

```
rind why <name>        is this service/process up? if not, why?
rind <name>            shorthand for `why`
```

| Option | Meaning |
|---|---|
| `--lines N` | recent journal error lines to show (default 5) |
| `--json` | one JSON object instead of the text verdict |
| `-h`, `--help` | help |

It resolves `<name>` against **systemd** first (via `systemctl show`, machine-readable),
then against **running processes** by executable name (`/proc`). The verdict carries the
state, the crisp reason (`start-limit-hit`, `exit-code`, `oom-kill`, `timeout`…), and
the key facts (pid, exit code, restarts, since) — plus a few recent journal errors when
the unit isn't healthy.

## Contract

- **One verdict line**, then at most a few capped error lines. Never a log dump.
- **Deterministic:** facts from `systemctl show` / `/proc` / `journalctl`, rendered by
  a rule — no guessing.
- **Exit codes:** `0` running/healthy · `1` failed or inactive · `2` not found. So an
  agent can gate on the state without parsing text.

```
rind why dbus            → dbus: RUNNING — active (running)  [pid=471 since=…]        (exit 0)
rind why lemond          → lemond: FAILED — start limit hit (exit 1)  [restarts=5 …]  (exit 1)
rind why nope            → nope: NOT-FOUND — no such systemd unit or running process  (exit 2)
```

## Scope

MVP: `why`. It reads state; it does not start/stop/restart anything (read-only by
design). The pure parser (`systemctl show` → verdict) is unit-tested without a live
system; the gathering is a thin, deterministic shell-out.
