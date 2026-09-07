# magnus

**A decision board for AI agents.** magnus doesn't search or probe — it orchestrates
[pith](../pith) (static code truth) and [rind](../rind) (runtime truth), joins their
facts into one mind-map, and derives **DECIDE hints**: rules that connect the facts to
the next action. One read, then act — instead of chaining ten queries and re-deriving.

Zero external dependencies. pith is linked in as a library and the rind probe runs on
its own thread, so there is no subprocess hop and the wall time is the slowest single
probe, not the sum.

## Why

An agent spends most of its time *analysing* — re-deriving what a symbol does, who
calls it, whether it's tested, whether the bug is even in the code. magnus does that
join once and hands back the conclusion **plus what to do about it**:

```
magnus ctx_bar_keyboard
╭─ MAGNUS · ctx_bar_keyboard ────────────────────────────
│ CODE     gtk-shell/src/context.c:19
│          static void ctx_bar_keyboard(GtkWidget *w, gboolean on)
│          ↳ The bar layer surface runs keyboard-mode NONE … flip to EXCLUSIVE …
│ CALLS    gtk_layer_set_keyboard_mode, gtk_widget_get_root, …
│ CALLERS  weather_dblclick (context.c:365), wx_pop_closed (context.c:374)
│ BLAST    2 reach it (depth 1) · ⚠ NO test
│ CHANGED  7c5e643  2026-07-25  fix(shell): city popover types …
├─ DECIDE ───────────────────────────────────────────────
│ • NO test covers it — prove your change with `pith verify` …
│ • last change: 7c5e643 … — if this is a regression, suspect that commit first.
╰─────────────────────────────────────────────────────────
```

## Install

```sh
git clone <this> magnus && cd magnus && ./install.sh   # → ~/.local/bin/magnus
```

Needs Rust, and **`pith` + `rind` on PATH**.

## Use

```
magnus <name> [--no-runtime]
```

It gathers, in parallel: `pith brief` (sig/doc, calls, callers, blast radius, tests),
`pith history` (last change), `pith dispatch` (callback wiring), `rind why` (runtime
state) — then prints the board + hints. Exit `1` if the name is nowhere (likely
hallucinated), else `0`.

## The DECIDE rules

The hints are the point — deterministic fact→action rules:

| When | Hint |
|---|---|
| not in code **and** not in runtime | ⚠ likely hallucinated — verify before citing |
| unreachable from any entry point | ⚠ source-level dead — is this code even live? |
| runtime FAILED / INACTIVE | bug may be runtime, not code — fix the process first |
| blast radius ≥ 8 | high risk — edit via `pith apply --check`, re-check callers |
| no test coverage | prove the change with `pith verify`, add a regression test |
| wired as a callback (dispatch > 0) | `pith callers` is incomplete — check `pith dispatch` |
| recently changed | if it's a regression, suspect that commit first |

Deterministic, no LLM. The board is what the agent reads to connect *what's wrong*,
*how to fix it*, and *decide* — fast.
