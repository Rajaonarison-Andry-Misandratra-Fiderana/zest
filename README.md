# zest

**A deterministic code substrate for AI agents.** Three small tools that compose into
one decision loop — spend tokens reasoning, not searching, and never trust an unproven
claim.

```
magnus <symbol>   ← FIRST LOOK: one mind-map + DECIDE hints, then act
   ├─ pith        locate · extract · prove · edit  (C/C++, JS/TS/TSX, PHP)
   └─ rind        runtime state in one line (systemd / /proc)
```

## Members

| Tool | Role |
|---|---|
| [`pith`](pith/) | AST search + substrate: `brief`/`writes`/`calls`/`dispatch`/`show`/`path`/`impact`/`verify`/`apply`/`history` |
| [`rind`](rind/) | runtime probe: `rind why <service>` → up/dead + why, one line |
| [`magnus`](magnus/) | decision board: aggregates pith + rind into a mind-map + fact→action hints |

The loop, in full: [`pith/docs/WORKFLOW.md`](pith/docs/WORKFLOW.md).

## Build & install

```sh
./install.sh          # builds all three (release) → ~/.local/bin/{pith,rind,magnus}
```

Rust workspace, indexless, local, no LLM in any tool. Deterministic answers, exit codes,
content-hash parse cache (repeat queries sub-0.1s).

## Why "zest"

The tools are citrus: **pith** (the core), **rind** (the peel). zest is what you extract
from them — the essential, nothing else. Which is the whole point: hand the agent the
grains, not the husk.
