<div align="center">

<img src="assets/zest-logo.jpg" alt="zest logo" width="220" />

# zest

**Code search built for AI assistants, not for people.**

`C · C++ · Rust · JavaScript · TypeScript/TSX · PHP · Python · Go · Java · Ruby · C# · Kotlin`

</div>

---

## What it is

Five small command-line tools that answer exact questions about your code, fast
enough that an AI assistant can ask one instead of guessing.

There is no AI inside zest. No index to build, no daemon, no config. You run a
command, you get an answer and an exit code, and it took milliseconds.

## The problem it solves

An AI assistant dropped into your codebase reaches for `grep` and starts reading
whole files. Three things go wrong.

It takes forever. "Who calls this function?" becomes search, read the hits, open
three files, still unsure. Each step is a round-trip to the model, and each
round-trip is slow and billed.

It invents things. `grep` returns text, and the assistant has to interpret that
text. Sometimes it interprets it into a function that doesn't exist.

And some questions text search cannot answer at all. Is this code ever reached?
Is this function wired up as a callback somewhere? Which function owns line 412,
the one the panic just named? No amount of grepping gets there.

zest answers each of those with one command and an exit code you can act on.

## The five tools

| Tool | What it does |
|---|---|
| **pith** | The workhorse. Reads code (a file's skeleton, a line range, the symbol that owns `file:412`), finds and proves facts about it — definitions, callers, mutations, dead code — and writes the change back, atomically, through the same AST. |
| **rind** | The runtime probe. Is this service up, and if not, why — in one line. |
| **peel** | The regression finder. When it broke and which commit did it, read at the symbol level, plus a driverless bisect. |
| **magnus** | The boss. Bundles the rest into one decision board for a symbol, and says what to do next. |
| **grove** | The cartographer. Answers about the whole repo rather than one symbol, including whether the docs still match the code. |

Each is strong at exactly one thing, and the split is the point: `grove` answers
about the repo, `magnus` about a symbol, `pith` about a single fact, `peel`
about time, `rind` about the running process.

All of them run through one command:

```
zest grove map           # landing in a repo you don't know — one board
zest <symbol>            # first look at anything — one decision board
zest pith <cmd> …        # find · extract · prove
zest pith edit --plan F  # write the change — atomic, AST-located, rolled back as one
zest rind why <service>  # is it running?
zest peel suspects <sym> # it used to work — which commit broke it?
zest grove api           # the public surface, ranked — what to document first
zest grove stale         # which docs the code moved on from
zest grove check *.md    # do the docs still match the code? exit 1 = they lie
zest guide               # the full cheat-sheet, built into the binary
```

Exit codes carry the answer, so you can trust them in scripts and in CI:
`0` found or healthy, `1` nothing or refuted or dead, `2` usage error.

## Where it doesn't help

zest is not a general search engine, and pretending otherwise is how a tool
loses an assistant's trust. It parses eleven languages; it knows nothing about
your shell scripts, YAML, Dockerfiles, SQL, logs or Markdown prose, and it can't
find a file by name. For those, `grep`, `rg` and `find` are not a fallback —
they're the right tool, and they're faster.

Two limits inside its own domain are worth knowing before you trust an answer.
The call graph resolves by *name*, so homonyms merge: ask about a repo-wide
`run` and you get every namesake's callers in one set — `zest pith defs run`
lists them, `--path` scopes the sweep. And `dead` is source-level, computed from
entry points, exports, callbacks and tests; a definition behind `#[cfg(…)]`, `#if`/`#ifdef` or `//go:build` is flagged with
its condition rather than evaluated, and it is not linker-aware.

What's left is the part text search genuinely cannot do: reachability, callback
wiring, blast radius with test coverage, mutation versus read, exact AST
extents, symbol-level history, and prose proved against code.

## Documentation you can test

Prose about code rots quietly. Rename a symbol and every document that mentioned
it is now lying, permanently, because no compiler reads your README.

`zest grove check README.md` reads every backticked symbol, every `path:line`
citation, every relative link and every anchor, checks them against the actual
tree, and exits 1 when the document lies. That makes documentation a CI gate
next to the tests — which is exactly what this repo does to its own README.

```
$ zest grove check README.md
REFUTED  README.md:75  [no-such-symbol]  build_grph
         → no definition found — did you mean build_graph?
```

It is tuned to keep the findings worth reading. A name with no definition but a
real occurrence elsewhere in the repo — a config key, a build target, a CLI flag
— is not a lie and is not reported, though `--strict` will list it anyway. Nor
is an underscore shorthand for a family of names, a fenced code block, a shell
brace expansion, or a path whose first segment isn't a directory of this repo. A
CHANGELOG may name the code it deleted; its links are still checked. Any file
can opt out with `<!-- grove-check: off -->`.

With `--history`, a missing name gets looked up in git, so prose naming deleted
code is told which commit removed it. That is a different problem from prose
that was never true, and it deserves a different message.

```
$ zest grove check --history docs/design.md
REFUTED  docs/design.md:173  [gone]  src/bar/bar.h
         → it existed — last seen around 65b6085 2026-07-22 "refactor(config): purge dead
           bar/dock config (native chrome removed)" (5 weeks ago). The code moved on; the
           prose did not.
```

The loop around it: `map` to orient, `api` to see what's exposed and
undocumented, `doc` to gather the facts for a symbol or a whole module, write
the prose yourself, `check` to prove it, and `stale` later to find which
document the code has moved past.

```
$ zest grove stale
╭─ GROVE STALE · 3 of 8 document(s) behind their code ─────────
│ docs/dock-design.md  — 49 days behind (12 cited file(s), doc last touched 2026-07-07)
│     src/lemon.c moved in c9fd8d5 "fix(shell): the compositor decides the bar is gone"
```

## A whole task without leaving zest

A bug report is a line number, and a fix is a diff. Both ends used to fall outside
the tool: every verb spoke in symbols, so a stack frame had no way in, and `edit`
was symbol-addressed, so a change that needed a new file could not be landed whole.
Both ends are inside now.

```
$ cargo test 2>&1 | zest pith at -            # every frame of the failure, named
src/vm.rs:412  in  Vm › step  (function, lines 380-455)
  sig  fn step(&mut self, budget: u32) -> Result<Halt, Trap>
→ 412	            self.stack.pop().ok_or(Trap::Underflow)?

$ zest src/vm.rs                              # the file's skeleton, not its 2000 lines
$ zest pith read src/vm.rs:380-455            # the bytes, when you want the bytes
```

Then the change lands as one transaction. Ops address code **by symbol** through the
AST — `body`, `decl`, `insert`, `delete`, `move`, `rename` — and **by path** for
everything an AST cannot name — `create`, `prepend`, `append`, `lines <path>:A-B`.
New source goes in a `<<< … >>>` block, verbatim, with nothing to escape.

```
$ cat plan.txt
create src/trap.rs
<<<
pub enum Trap { Underflow, Overflow }
>>>
prepend src/vm.rs
<<<
use crate::trap::Trap;
>>>
body step
<<<
{ /* the fix */ }
>>>
move old_helper src/legacy.rs

$ zest pith edit --plan plan.txt --check "cargo test"
applied + verified: 4 edit(s) across 3 file(s) (check `cargo test` passed)
```

Every op is resolved to a byte range *before* anything is written, so a wrong name
aborts with the tree untouched. Then it all lands, the check runs once, and a failure
restores every file — including deleting a `create`d file and the directories it had
to make. Nothing partial ever survives. Add `--fmt` and every touched file goes
through its formatter (rustfmt, gofmt, ruff/black, prettier, or clang-format when the
project has a `.clang-format`) before the check, so plan text needs no hand-indenting.

Afterwards, review your own work at the level you can act on:

```
$ zest pith changed
changed since HEAD — 3 file(s), 4 symbol(s) touched
  step        src/vm.rs:380-455   17 reach it · covered by a test
  Trap        src/trap.rs:1-1      3 reach it · NO covering test
```

## Orienting in one call

`zest grove map` prints the shape of a repo: the module dependency graph with
cycles flagged, the load-bearing symbols, what churns, what's dead, and the
functions that are long *and* widely reached *and* covered by no test. Each of
those facts is available on its own. Their intersection is the list that tells
you what to fix first, and nothing assembles it by grepping.

## What it costs at scale

Indexless means every call pays for the walk, so the question is what that costs
when the tree is big. Measured on a synthetic 3,001-file Rust tree of 24,000
functions, best of three, warm:

| Call | Time |
|---|---|
| `pith at <file>:<line>` · `pith outline <file>` | 10 ms |
| `pith files` | 31 ms |
| `pith dead` | 172 ms |
| `pith impact <sym>` · `pith ctx <sym>` | ~230 ms |
| `pith big` | 487 ms |
| `grove map` | 544 ms |
| `grove api` | 699 ms |

The two single-file verbs are flat: `at` and `outline` parse only the file they
were given, so a traceback with eight frames costs eight small parses rather than
eight sweeps. Everything else is a whole-tree pass, kept honest by a content-hash
parse cache that can never go stale — identical bytes, identical extraction.
## Benchmarks

grep wins on raw speed. That turns out not to be the number that matters.

What an AI assistant actually costs you is round-trips (each one a slow, paid
model step) and context (how much text gets stuffed into the window). So the
benchmark measures a real agent doing real tasks twice: once restricted to the
standard Unix toolkit, once told to prefer zest.

**Setup.** The repo under test is zest's own `pith` crate — about 4,300 lines of
real Rust. The runner is headless `claude -p --output-format json --safe-mode`
on Opus 4.8, same prompts in both arms, with only the system prompt differing.
Three tasks, two repetitions each, twelve runs total. Numbers come straight out
of the JSON `usage` block. Both arms got the right answer every time, so nothing
here is accuracy traded for tokens.

The tasks: which functions contain the call sites of `dispatch`; is
`build_graph` tested and what is its blast radius; show the body of
`find_symbols` and list what it calls.

| Task | Arm | Round-trips | Context | Wall-clock | Cost |
|---|---|---:|---:|---:|---:|
| callers | Linux | 4.5 | 109k | 28 s | $0.19 |
| callers | zest | **2** | **40k** | **10 s** | **$0.15** |
| blast radius | Linux | 11 | 210k | 89 s | $0.43 |
| blast radius | zest | **2** | **41k** | **8 s** | **$0.07** |
| show body | Linux | 3 | 64k | 27 s | $0.14 |
| show body | zest | **2** | **42k** | **19 s** | **$0.10** |
| **total** | Linux | 18 | 383k | 144 s | $0.75 |
| **total** | zest | **6** | **123k** | **37 s** | **$0.31** |

Three times fewer round-trips, three times less context, roughly four times
faster, and under half the cost. The gap tracks difficulty: blast radius, the
one question grep can't compute directly, cost the Unix agent 11 round-trips and
210k tokens of grepping and reading. zest answered it in 2.

On the raw CLI, median of 7 runs, output tokens estimated as characters ÷ 4:

| Question | zest | Unix tools | |
|---|---|---|---|
| find callers of `dispatch` | 54 tok / 108 ms | 697 tok / 9 ms (`grep -rn`) | 13× leaner |
| show body of `find_symbols` | 775 tok / 103 ms | 11,187 tok / 7 ms (`cat`) | 14× leaner |
| gather facts to document a function | 748 tok / 705 ms | 15,688 tok / 5 ms (`cat`) | 21× leaner |
| orient in an unfamiliar repo | 677 tok / 418 ms | 207 tok / 55 ms (`find`) | tie on size, but `find` names files, not architecture |
| verify a symbol exists | 14 tok / 267 ms | 21 tok / 8 ms (`grep`) | tie |

So: `grep` and `rg` are optimized byte scanners and finish in 7–25 ms, while
zest parses real syntax trees and takes about 0.1 s. That difference is noise
next to a model step measured in seconds, which is why it doesn't show up in the
column that counts.

**Caveats, honestly.** The test repo is small and mostly Rust, so zest's fixed
startup cost weighs heavier here than it would elsewhere, and two repetitions
per task leaves real cost variance. On a bigger repo grep's raw-millisecond lead
grows — but so do the round-trip and context gaps, and those are the ones you're
billed for. The whole harness is in [`bench/`](bench/) if you want to rerun it.

## Install

zest builds from source. On a fresh Linux you need three things. The C compiler
is the one people miss: zest is Rust, but the tree-sitter grammars it parses
with are C.

| Need | Why | Debian / Ubuntu | Fedora | Arch |
|---|---|---|---|---|
| Rust toolchain (`cargo`) | builds everything | [rustup.rs](https://rustup.rs) | [rustup.rs](https://rustup.rs) | `pacman -S rust` |
| C compiler (`cc`/`gcc`) | compiles the grammars | `apt install build-essential` | `dnf install gcc` | `pacman -S gcc` |
| git | clone, plus history and blame features | `apt install git` | `dnf install git` | `pacman -S git` |

Already on any normal distro, listed only so nothing surprises you: systemd,
which `rind` reads for service state (without it `rind` falls back to scanning
`/proc`, and the other tools don't care); `sh`, for `pith edit`/`apply --check`;
`man-db` if you want `man zest`. Cargo fetches crates, so the build needs
network.

From nothing to working, on Ubuntu:

```sh
sudo apt update && sudo apt install -y build-essential git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh && . "$HOME/.cargo/env"
git clone https://github.com/Rajaonarison-Andry-Misandratra-Fiderana/zest && cd zest
./install.sh
```

That builds the workspace and installs `zest` — plus `pith`, `rind`, `magnus`,
`peel` and `grove` — into `~/.local/bin`, with a man page and completions for bash, zsh
and fish. Use `PREFIX=/usr/local ./install.sh` to put it somewhere else.

```sh
zest guide          # the cheat-sheet
man zest            # the full manual
zest build_graph    # try it on any symbol
```

There's no native Windows support yet. WSL works as-is; otherwise build with
`cargo build --release --workspace` and copy the executables onto your PATH,
keeping in mind that `rind`'s service probe is Linux-only and `peel` needs a git
work tree.

## Getting your assistant to actually use it

zest only pays off if the assistant reaches for it before grep. One command
wires that in:

```sh
cd your-project && zest install
```

It's idempotent, and it does two things. It writes a `zest.md` brief at the repo
root — an imperative "about to grep? do this instead" table — and keeps it out of
every commit through `.git/info/exclude`, so it never gets pushed and the ignore
rule is not a change to commit either. Then it adds a short pointer to `zest.md` in
the instruction file of each agent the project actually uses, detected in order:
the project's own files (`.claude/` → `CLAUDE.md`, `.gemini/` → `GEMINI.md`,
`AGENTS.md`, `.cursor/`, `.codex/`, `copilot-instructions.md` under `.github/`,
`.windsurfrules`, `.clinerules`), else the agents this machine has run
(`~/.claude`, `~/.gemini`, `~/.codex`, …), else `AGENTS.md`. `zest install --for
claude,codex` names them outright. Re-run it whenever you want the text refreshed
in place.

So whichever assistant opens the repo — Claude, Cursor, Copilot, Gemini, Cline,
Windsurf — its own instruction file tells it to use zest first.

Or skip the shell entirely: `zest mcp` serves zest as an MCP tool over stdio, one
tool taking the same argument vector as the CLI, exit code included.

```sh
claude mcp add zest -- zest mcp
```

If you'd rather paste the rule yourself:

> zest is the code substrate. For any structural question — callers, callees,
> reachability, callback wiring, membership, blast radius, when it changed — use
> `zest` before grep/find/read, in one call. `zest <symbol>` first for a
> decision board; `zest pith …` to locate or extract, and `zest pith edit --plan F --check
> '<cmd>'` to write the change; `zest pith verify …`
> to prove a claim before citing it (exit 1 means you're wrong); `zest rind why
> <service>` for runtime state; `zest peel suspects <sym>` when something used
> to work; `zest grove map` when you don't know the repo yet; and `zest grove
> check <file.md>` before shipping documentation. Text that isn't code structure
> — shell, YAML, prose, logs, finding files by name — stays with grep and find.
> A bare ambiguous name answers as the union, so scope common names with `--path`. Same question, one
> tool, then act.

## Privacy

zest makes no network connections. Not for telemetry, not for update checks, not
for anything — the dependency tree contains no HTTP client, so it cannot, and
you can confirm that from `Cargo.lock` rather than taking my word for it. It
reads your code, writes a parse cache under `XDG_CACHE_HOME`, and prints to your
terminal. Nothing leaves the machine.

## License

MIT. See [LICENSE](LICENSE).
