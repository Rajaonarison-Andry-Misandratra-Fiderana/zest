<div align="center">

<img src="assets/zest-logo.jpg" alt="zest logo" width="220" />

# zest

**A deterministic code substrate for AI agents.**

*Spend tokens reasoning, not searching — and never ship an unproven claim.*

C · C++ · Rust · JavaScript · TypeScript/TSX · PHP  ·  no LLM · no index · sub-0.2s · real exit codes

</div>

---

## What is zest

zest is three small, fast CLIs that give an AI agent **ground truth about code** — the
exact AST, the call graph, git history, and runtime state — instead of leaving it to
grep, guess, and hallucinate.

One binary, one entry point, three tools that compose into a single decision loop:

```
zest <symbol>     ← FIRST LOOK shortcut  (identical to `zest magnus <symbol>`)
zest <tool> …
   ├─ magnus <symbol>   decision board: one mind-map + fact→action hints, then act
   ├─ pith   <cmd> …    locate · extract · prove · edit
   └─ rind   why <svc>  runtime state in one line (systemd / /proc)
zest guide        ← print the copy-paste agent brief (baked into the binary)
```

The three tools link in as libraries, so a `zest magnus` call is **one repo walk + one
cached call-graph** — no subprocess hops, no re-parsing the tree six times. Answers are
deterministic, backed by real exit codes, and cached by content hash (repeat queries
sub-0.1s).

## The problems it solves

An AI agent working in a codebase has three expensive failure modes. zest targets each:

| Agent failure mode | Without zest | With zest |
|---|---|---|
| **Searching burns round-trips** — grep → read matches → open files → still guessing | 2–3 tool calls + 100s of lines pulled into context per question | **1 call**, the distilled answer + an exit code |
| **Hallucination** — cites a symbol / call / mutation that isn't there | text matches the model must *interpret* (comments, strings, wrong scope) | `verify` proves or **refutes** it: exit 1 = you're wrong, correct it |
| **Blind edits** — leaves a file broken | edit and hope | `apply` is AST-located and **auto-rolls-back** if the build/test check fails |

Plus what grep structurally *cannot* do: transitive **dead-code** / reachability,
**callback wiring** (functions used as values), blast radius, and the **runtime** half
(is the service even up?).

## The three tools

| Tool | Role | Highlights |
|---|---|---|
| [**pith**](pith/) | AST search + substrate | `brief` · `show` · `calls`/`callees`/`callers` · `writes` · `dispatch` · `members` · `path`/`impact` · `dead`/`reachable` · `verify` · `apply` · `history`/`cochange` |
| [**rind**](rind/) | runtime probe | `rind why <service>` → up/dead + why, in one line |
| [**magnus**](magnus/) | decision board | aggregates pith + rind into a mind-map + fact→action DECIDE hints; warns on homonyms |

## Benchmarks

Measured on this repo (27 source files, 6 languages). The headline: **the shell
milliseconds are not the point — the agent round-trips are.** grep wins raw latency;
zest wins the metric that actually costs an agent time and correctness.

**Agent-level cost** (each tool call ≈ one LLM inference cycle, ~seconds):

| Question | grep / find / Read | zest |
|---|---|---|
| "Does A call B?" | grep → read matches → open file to confirm scope ≈ **3 round-trips**, 100+ lines | `verify calls A B` → **1 call**, exit code, 1 line |
| "Any dead code?" | **impossible** (no reachability) | `pith dead` → 1 call |
| "Callers via callback wiring?" | **missed** (grep is blind to value-use) | `pith dispatch` → found |
| Hallucination on structural claims | non-zero (model interprets raw text) | **~0** (deterministic + exit code) |

**Reliability** (measured this session): **71 automated tests green**, and a
known-answer harness across all 6 languages passed **41/41** on the core contract
(callers/calls/writes/members/dispatch/verify/path/impact) plus exit codes `0/1/2`
exact for pith, magnus, and rind.

**Speed** (warm, best-of-5):

| Operation | Time |
|---|---|
| focused pith verb (`callers`, `show`) | **~40 ms** |
| `verify exists` | ~145 ms |
| full `magnus` decision board (graph + sig + dispatch + git) | **< 0.4 s** |
| repeat query (content-hash cache hit) | sub-0.1 s |

## Install

```sh
git clone https://github.com/Rajaonarison-Andry-Misandratra-Fiderana/zest && cd zest
./install.sh
```

Builds the whole workspace (release) and installs into `~/.local/bin`:
`zest`, `pith`, `rind`, `magnus` — plus the `man zest` page and shell completions
(bash / zsh / fish). Override the location with `PREFIX=/usr/local ./install.sh`.

Requirements: a Rust toolchain (`cargo`). No runtime deps, no services, no index to build.

```sh
zest guide          # the copy-paste agent brief
man zest            # full manual
zest <symbol>       # first look at anything
```

## Give it to your agent

Drop this one-liner into any agent's system prompt / rules:

> **zest is the code substrate. For any structural question use `zest` before
> grep/find/Read. `zest magnus <symbol>` FIRST for a decision board; `zest pith …` to
> locate/extract/edit; `zest pith verify …` to prove any claim before citing it
> (exit 1 = you're wrong); `zest rind why <service>` for runtime state. Always invoke
> via `zest <tool>`, never the bare tool name. Same question → one tool → act.**

Exit codes everywhere: **`0`** hits / healthy · **`1`** no-match / refuted / dead ·
**`2`** usage error. Trust them.

## Why "zest"

The tools are citrus: **pith** (the core), **rind** (the peel). zest is what you extract
from them — the essential, nothing else. Which is the whole point: hand the agent the
grains, not the husk.
