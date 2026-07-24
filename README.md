# pith

**AST-aware code search built for AI agents.** C-first, indexless, token-cheap.

`pith` answers narrow, structural questions about a C/C++ codebase and returns the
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

## Scope

v1 is C/C++ (`.c .h .cc .cpp .cxx .hpp .hh .hxx`) via tree-sitter-c, indexless
(re-parses on each run — ~0.5 s on a 250-file project, fully parallel). The output
contract and command set are language-agnostic; more grammars can be added behind
the same interface.
