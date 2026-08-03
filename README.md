# 🚧 STILL IN TEST !!

<div align="center">

<img src="assets/zest-logo.jpg" alt="zest logo" width="220" />

# zest

**A tool not made for humans.** 🤖
*Your AI reads code so you don't have to.*

`C · C++ · Rust · JavaScript · TypeScript/TSX · PHP`

</div>

---

## In one sentence

zest is three tiny command-line tools that give an **AI coding assistant** fast, exact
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

## The three tools

| Tool | What it does | Think of it as |
|---|---|---|
| **pith** | Finds, extracts, and *proves* facts about code (definitions, callers, mutations, dead code, and more) | the workhorse |
| **rind** | Tells you if a service is up or down, and why, in one line | the runtime probe |
| **magnus** | Bundles everything into one "decision board" for a symbol + tells the AI what to do next | the boss |

Everything runs through one command:

```
zest <symbol>            # first look at anything — one decision board
zest pith <cmd> …        # find · extract · prove · edit
zest rind why <service>  # is it running?
zest guide               # the full cheat-sheet, built into the binary
```

## Benchmarks (honest — grep wins some of these)

We ran 11 real tasks on this very repo (27 files), pitting **an AI armed with the
standard Linux toolkit** (`ripgrep`, `grep`, `find`, `fd`, `sed`, `awk`, plus reading
files) against **an AI armed with zest**. No cherry-picking — the tasks where plain
`grep` wins are shown too.

| Task | AI + Linux toolkit | AI + zest |
|---|---|---|
| Find literal text ("DECIDE") | ✅ works, **faster** | ✅ works |
| Where is a function defined | ✅ works, **faster** | ✅ works |
| Who calls this function | 🟡 finds lines, not *who* (needs follow-up reads) | ✅ names the caller |
| What does this function call | 🟡 dumps the body, count by eye | ✅ exact list |
| Fields of a struct | 🟡 dumps the block, count by eye | ✅ exact list |
| Prove "A calls B" (yes/no) | 🟡 must *guess* from matches | ✅ yes/no + exit code |
| Find dead / unreachable code | ❌ impossible | ✅ computed |
| Does symbol `is_reachabl` exist? (typo) | ❌ substring-matches `is_reachable` → **misleads** | ✅ "no — did you mean is_reachable?" |
| Is a function used as a callback? | ❌ can't tell a call from wiring | ✅ finds the wiring |
| First look at a symbol | 🟡 reads one file (misses the other 4 definitions) | ✅ full board + homonym warning |

**Totals across the 11 tasks:**

| | AI + Linux toolkit | AI + zest |
|---|---|---|
| Raw tool speed (summed) | **~83 ms** 🏆 | ~1240 ms |
| Context pulled into the AI | ~8,100 tokens | **~1,790 tokens** 🏆 (−78%) |
| Correct, trustworthy answers | 2 clean · 6 partial · 3 failed | **11 clean · 0 failed** 🏆 |
| Round-trips to an answer | ~15 (+3 dead ends) | **11** 🏆 |

### What this actually means

- **Raw speed: the Linux tools win.** `ripgrep` is a highly optimized text matcher; zest
  parses real syntax trees, which costs more milliseconds. For plain text search, use
  `grep`/`rg` — zest doesn't try to beat them there.
- **Everything the AI cares about: zest wins.** An AI's real cost isn't tool
  milliseconds — it's the number of back-and-forth round-trips (each one is a slow AI
  step) and how much text gets stuffed into its limited memory. zest cuts context ~78%,
  needs fewer round-trips, and never leaves the AI to *guess*.
- **Three tasks plain grep simply can't do** (dead code, typo-detection, callback
  wiring) — and on the typo one it actively **misleads**.

**Caveats (so this stays honest):** the test repo is small (27 files) and mostly Rust, so
zest's fixed startup cost weighs relatively heavier here. The "round-trips" and AI-cost
figures are informed estimates, not a measurement of real AI inference time. On a much
larger repo, `ripgrep`'s raw-speed lead would likely grow — but the context and
reliability gaps hold.

## Install

```sh
git clone https://github.com/Rajaonarison-Andry-Misandratra-Fiderana/zest && cd zest
./install.sh
```

This builds everything and installs `zest` (plus `pith`, `rind`, `magnus`) into
`~/.local/bin`, along with a `man zest` page and shell completions (bash / zsh / fish).
Install elsewhere with `PREFIX=/usr/local ./install.sh`.

You need a **Rust toolchain** (`cargo`). Nothing else — no services, no index, no config.

```sh
zest guide          # the cheat-sheet
man zest            # the full manual
zest build_graph    # try it on any symbol
```

## Give it to your AI

Drop this into your AI assistant's instructions / system prompt:

> **zest is the code substrate. For any structural question, use `zest` before
> grep/find/read. `zest magnus <symbol>` first for a decision board; `zest pith …` to
> locate/extract/edit; `zest pith verify …` to prove a claim before citing it
> (exit 1 = you're wrong); `zest rind why <service>` for runtime state. Same question →
> one tool → act.**

Exit codes are the whole point — trust them everywhere:
**`0`** = found / healthy · **`1`** = nothing / refuted / dead · **`2`** = usage error.

## Languages

`C` · `C++` · `Rust` · `JavaScript` · `TypeScript / TSX` · `PHP`
