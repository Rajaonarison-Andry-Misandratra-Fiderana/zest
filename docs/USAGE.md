# pith — Usage

Complete reference for `pith`, the AST-aware code-search CLI.

> **Maintenance rule:** this file is the source of truth for how pith is used.
> Every change to a command, flag, output format, or exit code MUST be reflected
> here in the same commit. If it isn't documented here, it doesn't exist.

Version: 0.1 · Language scope: C/C++ (`.c .h .cc .cpp .cxx .hpp .hh .hxx`)

---

## 1. What pith is

pith answers **narrow, structural questions** about a C/C++ codebase and returns
the **minimum verifiable answer**: one verbatim `path:line` per hit, hard-capped.
It runs on your machine (no LLM in the loop), does the filtering itself, and hands
back only signal.

Reach for pith when the question is structural — *"who writes this field?"*,
*"every call to X with argument Y"*, *"this function's signature"*. Reach for plain
grep only for free-text; reach for a code-graph tool only to trace flow around a
known symbol.

---

## 2. Install

```sh
cd pith && ./install.sh          # builds release, installs to ~/.local/bin/pith
PREFIX=/usr/local ./install.sh   # or install elsewhere
```

Requires `cargo`. No runtime deps, no index, no daemon. Run `pith --help` to verify.

---

## 3. Commands

Every command takes a `<name>` (an exact identifier) except `grep` (a substring).

### `pith defs <name>`
Where a symbol is **defined**: functions (definitions *and* prototypes), structs,
unions, enums, typedefs, and macros. The real definition ranks above a prototype.
```
pith defs ws_collapse
src/lemon.c:1657: static void ws_collapse(Monitor *m) {
src/lemon.c:1523: static void ws_collapse(Monitor *m);
```

### `pith sig <name>`
The **signature only** — declaration up to the opening `{`, plus an adjacent
doc-comment. Never the body. Ideal when you need a function's shape, not 120 lines.
```
pith sig resize
src/animation/client.h:1841: void resize(Client *c, struct wlr_box geo, int32_t interact)  [/* Apply a new geometry… */]
```

### `pith refs <name>`
Every **reference** to an identifier — exact match, no substring noise (`foo` never
matches `foobar`). Clustered by file.
```
pith refs isoverview --count
102
```

### `pith callers <fn>`
Every **call site** of `fn`, each labelled with the function it sits inside.
```
pith callers ws_collapse
src/lifecycle/client.h:316: ws_collapse(home);   [in unmapnotify()]
```

### `pith calls <fn>`
Call sites of `fn`, optionally filtered by an **argument substring** with `--arg`.
The workhorse for "who does X with Y".
```
pith calls wlr_scene_node_set_enabled --arg VISIBLEON
src/overview/taskview.h:1217: wlr_scene_node_set_enabled(&c->scene->node, hide ? false : VISIBLEON(c, m));
```

### `pith writes <name>`
Every **mutation** of a variable or struct field: `=`, compound `+=` etc., `++`/`--`,
and initialisers. Resolves the written symbol through `*p`, `a[i]`, `a->b.c`.
```
pith writes plane_slide_hidden
src/animation/tag_slide.h:67: c->plane_slide_hidden = false;
```
With `--values`, collapse to the **distinct right-hand sides** with counts — a fast
"what is this ever set to?" (an enum of assignments):
```
pith writes action --values --path animation
  4×  c->animation.action = MOVE;   (src/animation/client.h:1625)
  2×  c->animation.action = OPEN;   (src/animation/client.h:1930)
  2×  c->animation.action = TAG;    (src/animation/client.h:1924)
```

### `pith members <struct>`
The **fields** of a struct or union, one line each — learn a type's shape without
reading the whole definition.
```
pith members Client --budget 12
src/lemon.c:385: Monitor *mon;
…
```

### `pith grep <pattern>`
Literal substring fallback with the same output contract. No AST parse (fast), no
regex (exact, predictable). Use when the target isn't a symbol.

---

## 4. Options

| Flag | Applies to | Meaning |
|---|---|---|
| `--budget N` | all | Max hits emitted (default **60**). Overflow shown as `… +N more`, never silent. |
| `--more` | all | Lift the budget to 10000 for an exhaustive sweep. |
| `--context K` / `-C K` | all | Print K lines around each hit (default 0 = one dense line). |
| `--arg <substr>` | `calls` | Keep only call sites whose argument list contains `<substr>`. |
| `--values` | `writes` | Show distinct RHS lines with counts instead of every site. |
| `--count` | all | Print only the number of hits. |
| `--since <ref>` | all | Restrict to files changed since a git ref (review/verify scope). |
| `--path <substr>` | all | Restrict to file paths containing `<substr>`. |
| `--json` | all | JSONL output: one object per line, trailing `{"more":N}` if truncated. |
| `-h`, `--help` | — | Help text. |

Flags come **after** the command and name: `pith refs isoverview --count`, not
`pith --count refs isoverview`.

---

## 5. Output contract

- **One verbatim source line per hit** — byte-for-byte from disk, safe to trust and
  to `Edit` from. Long lines are capped with `…`.
- **Ranked + clustered by file:** busiest files first; within a file, definitions
  before prototypes, then by line.
- **Truncation is always announced** (`… +N more`) — never silent. What you didn't
  see, you were told about.
- **Dedup:** at most one hit per `path:line`.
- **No silent skips:** files are read as bytes and lossy-decoded, so a non-UTF-8 file
  is still searched. Only a genuine IO error skips a file, and that prints
  `pith: warning: N file(s) unreadable, skipped` to stderr — so a `0` result means
  "searched, not found", never "wasn't searched".

### Text format
```
<path>:<line>: <source line>[  [extra]]
```
`extra` is the enclosing function for `callers`, or the doc-comment for `sig`.

### JSON format (`--json`)
```json
{"path":"src/x.c","line":42,"col":3,"kind":"call","text":"foo(bar);","extra":"in baz()"}
{"more":17}
```
`kind` ∈ `def sig ref call caller write grep`.

### Exit codes
| Code | Meaning |
|---|---|
| `0` | at least one hit |
| `1` | no match (message on stderr) — a search that finds nothing *fails*, so a caller can't hallucinate a result |
| `2` | usage error (unknown command, missing argument) |

---

## 6. Recipes

```sh
# Who re-enables a scene node? (the bug that motivated pith)
pith calls wlr_scene_node_set_enabled --arg true

# Every place a flag is toggled
pith writes plane_slide_hidden

# What values does a field ever take?
pith writes action --values --path animation

# A function's shape, cheaply
pith sig arrange

# Who calls it, and from where
pith callers overview_collapse_if_empty

# Scope a review to just-changed files, machine-readable
pith refs isoverview --since HEAD~5 --json

# A struct's fields
pith members Monitor
```

---

## 7. For agents — when to use what

| Question | Tool |
|---|---|
| "who writes / assigns X", "all mutations of a field" | `pith writes X` |
| "every call to F with argument A" | `pith calls F --arg A` |
| "who calls F" | `pith callers F` |
| "where is X defined" / "its signature" | `pith defs X` / `pith sig X` |
| "fields of type T" | `pith members T` |
| "every reference to X" | `pith refs X` |
| free-text / non-symbol string | `pith grep P` |
| trace control flow around a known symbol | a code-graph tool |
| free-text across non-C files | ripgrep |

Prefer **several narrow pith queries** over one broad file read: each is
deterministic, capped, and cheap. The machine filters; you pay only for signal.

---

## 8. Limits (v1)

- C/C++ only (tree-sitter-c). Other grammars can be added behind the same interface.
- `grep` is literal (no regex).
- **Searches under the current directory only.** pith walks `.` — run it from the
  repo root, not a subdir, or a sibling directory (e.g. `lemonctl/` while you're in
  `src/`) is out of scope and yields a silent-looking `0`. The no-match message names
  the root it searched (`… under /abs/path`) so a wrong-cwd `0` is diagnosable.
- Indexless: re-parses on each run (~0.39 s on a 251-file tree, fully parallel;
  `grep` ~17 ms as it skips parsing). No staleness, no daemon — a deliberate trade.
- `grep` is a raw substring scan and matches string literals fine (reports of "0 on a
  literal" traced to cwd scope above, not literal handling — pinned by a regression test).
- `writes` tracks value mutation, not aliasing (e.g. `&x` passed to a function that
  mutates through the pointer is not reported as a write).
