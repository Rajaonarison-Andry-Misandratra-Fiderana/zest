# pith

**A deterministic code substrate for AI agents.** Multi-language, indexless, token-cheap.

pith is two things behind one binary:
- a **search tool** that locates and extracts exactly what's relevant, so an agent's
  context stays clean (it reasons better on signal, not noise);
- a **ground-truth substrate** the agent works *through* — `verify` proves its claims,
  `apply` lands edits that can't drift and roll back on a failing check, `history`
  gives change context. No LLM in any of it; exact AST + git + compiler.

Supports **C, C++, Rust, JavaScript, TypeScript/TSX, PHP, Python, Go, Java, Ruby, C# and Kotlin** — language picked per file, so a mixed
repo just works. It is one of the five tools behind the `zest` command; run
`zest guide` for the whole loop and for where zest stops and `grep` starts.

```
find (locate) → verify (prove) → apply (land) → compiler (validate) → history (context)
```

`pith` answers narrow, structural questions about a codebase and returns the
**minimum verifiable answer** — one verbatim `path:line` per hit, hard-capped — so an
agent pays only for signal instead of reading and filtering a wall of source.

It exists because the two tools an agent usually reaches for both fail in opposite
ways: `grep` has no AST (can't ask "who *writes* this field", floods on common
tokens), and rich code-graph tools dump whole functions (burn the context budget).
`pith` does the filtering on your machine and hands back grains, not the husk.

## Why

> Real case: a Wayland compositor bug where windows re-appeared after an overview
> redirect. The question was *"who re-enables a window's scene node?"*. A grep +
> read loop cost ~40k tokens over a dozen files. The answer was one command:
>
> ```
> pith calls wlr_scene_node_set_enabled --arg VISIBLEON
> ```
>
> Three lines back. The culprit was the third.

## Install

```sh
git clone <this> pith && cd pith && ./install.sh      # → ~/.local/bin/pith
```

Needs a Rust toolchain (`cargo`). No runtime deps, no index, no daemon.

**Full reference: [`docs/USAGE.md`](docs/USAGE.md)** — every command, flag, the output
contract, exit codes, recipes, and an agent decision table. Kept in sync with the code.

## Commands

| Command | Answers |
|---|---|
| `pith defs <name>`    | where a symbol is defined (fn, struct, enum, typedef, macro) |
| `pith sig <name>`     | signature + doc-comment **only** — never the body |
| `pith refs <name>`    | every reference (exact identifier, no substring noise) |
| `pith callers <fn>`   | call sites, each labelled with its enclosing function |
| `pith calls <fn>`     | call sites; `--arg <substr>` filters by an argument |
| `pith writes <name>`  | assignments / `++` / `--` / inits that mutate a var or field |
| `pith members <struct>` | fields of a struct/union, one line each |
| `pith show <name>`    | verbatim line-numbered body of a symbol (kills a follow-up Read) |
| `pith bundle "A B C"` | show several symbols in one pass |
| `pith dispatch <fn>`  | where fn is wired as a callback / value (indirect dispatch) |
| `pith path <a> <b>`   | shortest direct-call chain from a to b |
| `pith impact <fn>`    | every function that transitively reaches fn + test coverage |
| `pith grep <pattern>` | literal substring fallback, same output contract |

### Substrate verbs (deterministic, for agents)

| Command | Does |
|---|---|
| `pith brief <sym>` | **one-call dossier** — sig+doc, calls, callers, blast radius, test coverage. Decide in one look, not five queries |
| `pith verify exists <sym>` | is the symbol really defined? (catch a hallucinated symbol) — exit 1 if not |
| `pith verify calls <a> <b>` | does `a` directly call `b`? |
| `pith verify writes <sym>` | is the symbol ever mutated? |
| `pith verify cite <path:line> <text>` | does that line really contain `<text>`? |
| `pith apply <sym> --body-file F --check "cmd"` | replace the symbol's body (AST-located); run `cmd`, **roll back on failure** |
| `pith history <sym>` | commits that changed the symbol's own lines (`git log -L`) |

`verify` exits `0` CONFIRMED / `1` REFUTED — an agent's claim is checked against the
code, not trusted. `apply` never edits by line number or context match (no drift) and a
failing compile/test never lands — the agent can't leave a broken file.

## Options

```
--budget N     max hits (default 60); overflow shown as "+N more", never silent
--more         lift the budget for an exhaustive sweep
--context K    K lines around each hit (default 0 = one dense line)
--arg <s>      calls: only sites whose arguments contain <s>
--values       writes: distinct RHS lines with counts ("what is it ever set to")
--count        print only the number of hits
--since <ref>  only files changed since a git ref (review / verify scope)
--path <s>     restrict to paths containing <s>
--json         JSONL (one object per line, trailing {"more":N})
```

## The output contract

- **One verbatim source line per hit.** Byte-for-byte from disk — safe to trust, safe to `Edit` from.
- **Ranked + clustered by file.** Definitions before prototypes; busiest files first.
- **Hard budget.** Truncation is always announced (`+N more`), never silent.
- **Exit codes:** `0` = hits, `1` = no match, `2` = usage error. A search that finds
  nothing *says so and fails* — an agent can't hallucinate a result.

## Recipes

```sh
pith writes plane_slide_hidden                 # every mutation of a flag
pith writes action --values --path animation   # enum: MOVE / OPEN / TAG / CLOSE + counts
pith sig resize                                # the shape, not 120 lines of body
pith callers ws_collapse                       # who calls it, and from where
pith calls set_enabled --arg true              # every enable, ignore the disables
pith refs isoverview --since HEAD~5 --json     # scoped, machine-readable
```

## Languages

| Language | Extensions | Notes |
|---|---|---|
| C / C++    | `.c .h .cc .cpp .cxx .hpp .hh .hxx` | full |
| JavaScript | `.js .jsx .mjs .cjs` | arrow-fn defs, class members, event-handler `dispatch` |
| TypeScript | `.ts .tsx .mts .cts` | interfaces, types, enums |
| PHP        | `.php .phtml` | `$this->x` writes, `$cb = fn` dispatch |

Language detected per file, so a mixed repo works. `defs/refs/show/sig/callers/calls/
writes/members/dispatch` are solid everywhere; `path`/`impact` traverse the
**direct-call** graph — precise in C/PHP, best-effort in dynamic JS/TS (labelled).
Indexless: re-parses each run (~0.6 s on a 250-file project, fully parallel). Adding a
language = one query pack behind the same `Lang` interface, no engine change.
