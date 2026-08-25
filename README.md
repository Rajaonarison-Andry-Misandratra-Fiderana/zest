<div align="center">

<img src="assets/zest-logo.jpg" alt="zest logo" width="220" />

# zest

**A tool not made for humans.** 🤖
*Your AI reads code so you don't have to.*

`C · C++ · Rust · JavaScript · TypeScript/TSX · PHP · Python · Go · Java · Ruby · C#`

</div>

---

## In one sentence

zest is five tiny command-line tools that give an **AI coding assistant** fast, exact
answers about your code — so it stops guessing with `grep` and stops making things up.

No AI inside zest itself. No database to build. Just your code, an exit code, and an
answer in milliseconds.

## Why it exists

When an AI assistant works in your codebase, it usually leans on `grep` and reading whole
files. That has three problems:

1. **It's slow going.** One question ("who calls this function?") turns into: search →
   read the results → open three files → still not sure. Every step is a round-trip.
2. **It makes things up.** `grep` returns text. The AI has to *interpret* that text, and
   it guesses wrong — cites a function that doesn't exist, or a call that isn't there.
3. **Some questions grep just can't answer.** "Is this code ever reached?" "Is this
   function wired up as a callback?" Plain text search is blind to these.

zest fixes all three: **one command → one exact answer → an exit code you can trust.**

## The five tools

| Tool | What it does | Think of it as |
|---|---|---|
| **pith** | Finds, extracts, and *proves* facts about code (definitions, callers, mutations, dead code, and more) | the workhorse |
| **rind** | Tells you if a service is up or down, and why, in one line | the runtime probe |
| **peel** | Says *when* it broke and *which commit* did it — git read at the symbol level, plus a driverless bisect | the regression finder |
| **magnus** | Bundles everything into one "decision board" for a symbol + tells the AI what to do next | the boss |
| **grove** | Answers about the WHOLE repo, not one symbol: what is this codebase, the facts needed to document a symbol, and whether the docs still match the code | the cartographer |

Everything runs through one command:

```
zest grove map           # landing in a repo you don't know — one board
zest <symbol>            # first look at anything — one decision board
zest pith <cmd> …        # find · extract · prove · edit
zest rind why <service>  # is it running?
zest peel suspects <sym> # it used to work — which commit broke it?
zest grove api           # the public surface, ranked — what to document first
zest grove stale         # which docs the code moved on from
zest grove check *.md    # do the docs still match the code? exit 1 = they lie
zest guide               # the full cheat-sheet, built into the binary
```

### The documentation loop

`map` to orient · `api` to see what is exposed and undocumented · `doc <symbol>` or
`doc <directory/>` to gather the facts for one symbol or a whole module · write the prose
yourself · `check` to prove it · `stale` to find, later, which document the code has
since moved past. Every step is derived from the
AST and git, and every step exits with a code, so any of them can be a CI gate.

```
$ zest grove stale
╭─ GROVE STALE · 3 of 8 document(s) behind their code ─────────
│ docs/dock-design.md  — 49 days behind (12 cited file(s), doc last touched 2026-07-07)
│     src/lemon.c moved in c9fd8d5 "fix(shell): the compositor decides the bar is gone"
```

### Two things only grove can do

**Orient in one call.** `zest grove map` prints the shape of the repo, the module
dependency graph with cycles flagged, the load-bearing symbols, what churns, what is
dead — and **RISK**: the functions that are long *and* widely reached *and* covered by no
test. Each of those three facts is available separately; their intersection is the list
that says what to do first, and no amount of grepping assembles it.

**Make documentation testable.** Prose about code rots silently: a symbol gets renamed
and every file that named it is now lying, forever. No compiler reads your README.
`zest grove check README.md` verifies every backticked symbol, every `path:line`
citation, every relative link and every `#anchor` against the tree, and **exits 1 when
the docs lie** — so docs can be checked in CI next to the tests.

```
$ zest grove check README.md
REFUTED  README.md:75  [no-such-symbol]  build_grph
         → no definition found — did you mean build_graph?
```

It is tuned so the findings are worth reading. A name with no definition but a real
occurrence elsewhere in the repo — a config key, a build target, a CLI flag — is not a
lie and is not reported (`--strict` lists them anyway). Neither is an underscore
shorthand for a family of names, a fenced code block, a shell brace expansion, or a path
whose first segment is not a directory of this repo. A journal or CHANGELOG may name the
code it deleted; its links are still checked. A file can opt out entirely with
`<!-- grove-check: off -->`.

And with `--history`, a missing name is looked up in git: prose that names deleted code
is told which commit removed it, which is a different problem from prose that was never
true.

```
$ zest grove check --history docs/design.md
REFUTED  docs/design.md:173  [gone]  src/bar/bar.h
         → it existed — last seen around 65b6085 2026-07-22 "refactor(config): purge dead
           bar/dock config (native chrome removed)" (5 weeks ago). The code moved on; the
           prose did not.
```

## Benchmarks (real, reproducible — grep still wins raw speed)

The metric that matters isn't tool milliseconds — it's **how much work the AI does to
reach a trustworthy answer**: how many agentic round-trips (each one a slow, paid model
step) and how much text gets stuffed into its context window. So we measured a real AI
agent doing real tasks, twice: once told to use only the standard Unix toolkit, once told
to use zest.

### How it was benched

- **Repo under test:** zest's own source — the `pith` crate, real Rust (~4,300 LOC).
- **The two arms, identical except the tools:**
  - *Linux* — the agent may use `grep`, `rg`, `find`, `sed`, `cat` and file reads; zest is
    off-limits.
  - *zest* — the agent is told to prefer `magnus`/`pith` first.
- **The runner:** headless `claude -p --output-format json --safe-mode`, model Opus 4.8,
  permissions bypassed, **same prompts** in both arms — only the system prompt (which
  toolkit to use) differs. 3 tasks × 2 repetitions per arm = 12 runs. Metrics come
  straight from the JSON `usage` block: the turn count, total context tokens
  (input + cache + output), wall-clock, cost. **Both arms produced the correct answer on
  every task** — zest never traded accuracy for tokens.
- **The 3 tasks** (each a normal thing an agent is asked mid-session):
  - **A** — which function(s) contain the call sites of `dispatch`?
  - **B** — is `build_graph` tested, and what's its blast radius (how many reach it)?
  - **C** — show the body of `find_symbols` and list what it calls.

### Result — AI agent, per task (avg of 2 runs)

| Task | Arm | Round-trips | Context tokens | Wall-clock | Cost |
|---|---|---:|---:|---:|---:|
| A callers | Linux | 4.5 | 109k | 28 s | $0.19 |
| A callers | **zest** | **2** | **40k** | **10 s** | **$0.15** |
| B blast radius | Linux | 11 | 210k | 89 s | $0.43 |
| B blast radius | **zest** | **2** | **41k** | **8 s** | **$0.07** |
| C show body | Linux | 3 | 64k | 27 s | $0.14 |
| C show body | **zest** | **2** | **42k** | **19 s** | **$0.10** |
| **Total** | Linux | **18** | **383k** | **144 s** | **$0.75** |
| **Total** | **zest** | **6** | **123k** | **37 s** | **$0.31** |

zest across the three tasks: **3× fewer round-trips, 3.1× less context, ~4× faster,
2.4× cheaper** — same correct answers. The gap widens with task difficulty: task B (blast
radius, which grep can't compute directly) cost the Linux agent **11 round-trips and 210k
tokens** grepping-and-reading its way there; zest answered in 2.

### Result — raw CLI (median of 7 runs; output tokens ≈ chars ÷ 4)

The other half: what a single command costs and returns.

| Question | zest | Linux | |
|---|---|---|---|
| find callers of `dispatch` | 54 tok / 108 ms | 697 tok / 9 ms (`grep -rn`) | **zest 13× leaner output** |
| show body of `find_symbols` | 775 tok / 103 ms | 11,187 tok / 7 ms (`cat` the file) | **zest 14× leaner** |
| gather the facts to document a function | 748 tok / 705 ms | 15,688 tok / 5 ms (`cat` the file) | **zest 21× leaner** |
| orient in an unfamiliar repo | 677 tok / 418 ms | 207 tok / 55 ms (`find -name '*.rs'`) | tie on size — but `find` names files, not architecture |
| verify a symbol exists | 14 tok / 267 ms | 21 tok / 8 ms (`grep`) | tie |

### What this actually means

- **Raw speed: the Linux tools win, and that's fine.** `grep`/`rg` are optimized byte
  scanners (7–25 ms); zest parses real syntax trees (~0.1 s). But ~100 ms is noise next to
  one model step measured in *seconds* — so raw ms barely moves the AI's real cost.
- **Everything the AI actually pays for: zest wins.** Fewer round-trips, a fraction of the
  context, lower dollar cost — because one exact answer replaces a grep-read-grep loop.
- **Some questions grep simply can't answer** (blast radius, dead code, callback wiring).
  There the Linux agent either burns many turns approximating it, or can't.

**Honest caveats:** the repo is small (~4.3k LOC) and mostly Rust, so zest's fixed
startup weighs relatively heavier here and the sample is 2 reps/task (some cost variance).
On a larger repo grep's raw-ms lead grows — but the round-trip and context gaps, which are
what the AI is billed for, only widen. The full harness is in
[`bench/`](bench/) — rerun it yourself: `bench/cli_bench.sh` and `bench/ai_bench.sh`.

## Install

### Prerequisites

zest builds from source. On a fresh Linux you need three things — the C compiler is the
easily-missed one (zest is Rust, but the tree-sitter grammars it parses with are C, so the
build needs a C compiler):

| Need | Why | Debian / Ubuntu | Fedora | Arch |
|---|---|---|---|---|
| **Rust toolchain** (`cargo`) | builds everything | [rustup.rs](https://rustup.rs) | [rustup.rs](https://rustup.rs) | `pacman -S rust` |
| **C compiler** (`cc`/`gcc`) | compiles the tree-sitter grammars | `apt install build-essential` | `dnf install gcc` | `pacman -S gcc` |
| **git** | clone + pith's history/blame/cochange features | `apt install git` | `dnf install git` | `pacman -S git` |

Already present on any normal distro (no action needed, just noted):

- **systemd** (`systemctl` / `journalctl`) — used by `rind` for service state. Without it
  `rind` still works in degraded mode (scans `/proc` for the process); `pith`/`magnus` are
  unaffected.
- `sh` (for `pith apply --check`), `man-db` (optional, for `man zest`).
- A network connection at build time — `cargo` fetches the crates.

Fresh Ubuntu, zero to operational:

```sh
sudo apt update && sudo apt install -y build-essential git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh && . "$HOME/.cargo/env"
```

### Build & install

```sh
git clone https://github.com/Rajaonarison-Andry-Misandratra-Fiderana/zest && cd zest
./install.sh
```

This builds everything and installs `zest` (plus `pith`, `rind`, `magnus`, `peel`) into
`~/.local/bin`, along with a `man zest` page and shell completions (bash / zsh / fish).
Install elsewhere with `PREFIX=/usr/local ./install.sh`. No database, no daemon, no config.

```sh
zest guide          # the cheat-sheet
man zest            # the full manual
zest build_graph    # try it on any symbol
```

> **Windows:** no native support yet — use **WSL** (`./install.sh` just works there), or
> build manually with `cargo build --release --workspace` and copy the `.exe`s onto your
> PATH. Note `rind`'s service probe is Linux-only, and `peel` needs the repo to be a
> git work tree (it degrades to "not a git work tree", exit 2, anywhere else).

## Force your AI to use it

zest only pays off if the AI reaches for it *first*. One command wires that in:

```sh
cd your-project && zest install
```

`zest install` is idempotent and does two things:

1. Drops **`zest.md`** into the project — a mandatory, imperative brief (a
   "about-to-grep → do this instead" table) that steers any agent to zest for every
   structural question.
2. Wires a fenced pointer block into **every agent-instruction file it finds** —
   `CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, `.cursorrules`, `.clinerules`,
   `.windsurfrules`, and `copilot-instructions.md` under `.github/` (creating
   `AGENTS.md` if none exist). Re-run it any time to refresh the text in place.

So whichever assistant opens the repo — Claude, Cursor, Copilot, Gemini, Cline,
Windsurf — it is told, in its own instruction file, to use zest before grep/find/read.

Prefer to paste it yourself? The core rule:

> **zest is the code substrate. For any structural question, use `zest` before
> grep/find/read. `zest <symbol>` first for a decision board; `zest pith …` to
> locate/extract/edit; `zest pith verify …` to prove a claim before citing it
> (exit 1 = you're wrong); `zest rind why <service>` for runtime state; `zest peel
> suspects <sym>` when something used to work; `zest grove map` when you don't know the
> repo yet, and `zest grove check <file.md>` before shipping any documentation. Same
> question → one tool → act.**

Exit codes are the whole point — trust them everywhere:
**`0`** = found / healthy · **`1`** = nothing / refuted / dead · **`2`** = usage error.

## Languages

`C` · `C++` · `Rust` · `JavaScript` · `TypeScript / TSX` · `PHP` · `Python` · `Go` · `Java` · `Ruby` · `C#`
