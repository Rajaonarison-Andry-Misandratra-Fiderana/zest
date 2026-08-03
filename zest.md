# Using zest in this project — MANDATORY

**zest is installed and is the REQUIRED first tool for every structural code question in
this repo.** Deterministic local CLI (C, C++, Rust, JS, TS/TSX, PHP) — exact AST + git,
no LLM, no index, sub-0.2s, real exit codes. One binary, three tools.

## Hard rule (not optional)

Before you run `grep`, `rg`, `find`, `sed`, or open a file to read code — **STOP**. If the
question is about code *structure*, zest answers it in ONE call. Reaching for
grep/find/Read first on a structural question is a defect in this project, not a style
choice. Same question → one zest call → act.

| About to… | Do this instead |
|---|---|
| grep a symbol to see what it is | `zest <symbol>` — full board: sig, callers, callees, blast radius, tested?, wiring, last change |
| grep `fn X(` / `X(` to find callers | `zest pith callers X` — names the caller, not raw lines |
| read a whole file for one function | `zest pith show X` — verbatim body, kills the Read |
| grep to check a name exists | `zest pith verify exists X` — exit 1 = no (catches typos grep's substring match hides) |
| assume "A calls B" | `zest pith verify calls A B` — exit 1 = REFUTED = you are wrong |
| eyeball a struct's / class's fields | `zest pith members X` — exact list |
| find dead / unreachable code | `zest pith dead` — **grep CANNOT compute this** |
| find callback / ops-table wiring | `zest pith dispatch X` — **grep CANNOT see this** |
| trace writers vs readers of a path | `zest pith writes X` / `zest pith trace X` |

## Non-negotiable

- **Never cite a fact you did not prove.** Run `zest pith verify …` before any structural
  claim. Exit 1 = REFUTED — fix the claim, never ship it.
- **Never Read a whole file for one symbol** → `zest pith show <sym>`.
- **Trust exit codes everywhere:** `0` found/healthy · `1` not-found/refuted/dead · `2` usage.
- **Edit safely:** `zest pith apply <sym> --body-file F --check "<build/test>"` — AST byte
  range (no line drift), auto-rollback if the check fails. Never leave a broken file.
- **Runtime, not code:** `zest rind why <service>` — 1-line verdict before editing blind.
- **Full cheat-sheet:** `zest guide`.

grep/find are a fallback for literal-text search only. For anything about how the code
fits together — callers, callees, reachability, wiring, membership, existence — **zest
first, always.**
