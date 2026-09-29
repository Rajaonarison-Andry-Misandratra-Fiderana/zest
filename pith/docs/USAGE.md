# pith — Usage

Complete reference for `pith`, the AST-aware code-search CLI.

> **Maintenance rule:** this file is the source of truth for how pith is used.
> Every change to a command, flag, output format, or exit code MUST be reflected
> here in the same commit. If it isn't documented here, it doesn't exist.

Version: 0.3 · Languages: C, C++, Rust, JavaScript, TypeScript/TSX, PHP, Python, Go, Java, Ruby, C# and Kotlin (detected per file)

pith is both a **search tool** (locate/extract without polluting context) and a
**deterministic substrate** an agent works through: `verify` proves its claims,
`apply` lands edits that can't drift and roll back on a failing check, `history`
gives change context. Everything is exact AST + git + compiler — no LLM, no guessing.

---

## 1. What pith is

pith answers **narrow, structural questions** about a codebase and returns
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
and initialisers. Resolves the written symbol through `*p`, `a[i]`, `a->b.c`. Accepts
either the **leaf** field name (`veilwin`) or the **full access path as typed**
(`G.veilwin`, `c->animation.action`) — whitespace-insensitive.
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

### `pith show <name>`  (alias `src`)
The **verbatim, line-numbered body** of a symbol — a function, struct, enum, typedef,
or macro. Kills the follow-up `Read` after a `defs`: pith already knows the bounds.
Prefers a real definition over a prototype. Long bodies are capped (announced).
```
pith show ws_active_slot
src/lemon.c:1598:
1598	static int ws_active_slot(Monitor *m) {
1599		return (int)get_tags_first_tag_num(m->tagset[m->seltags]);
1600	}
```

### `pith bundle "A B C"`
`show` several symbols in **one pass** — codegraph-style multi-symbol fetch without
N round-trips. Accepts a single quoted list or several arguments.
```
pith bundle "ws_active_slot ws_highest_occupied"
```

### `pith dispatch <fn>`
Every site where `fn` is used **as a value, not called**: assigned to a struct field
or listener (`.notify = fn`), passed as `&fn`, placed in an ops table, or handed to a
registration macro (`LISTEN(..., fn)`). This is the **indirect-dispatch wiring** that
both `grep` and a direct `callers` miss — in a callback-heavy Wayland codebase it's
where the real edge lives. Designated initializers are labelled with the field wired.
```
pith dispatch commitnotify
src/lifecycle/xdg.h:50: LISTEN(&…->events.commit, &c->commit, commitnotify);
```

### `pith path <from> <to>`
The **shortest direct-call chain** from one function to another, with the call site at
each hop. Answers "how does control get from A to B". Traverses resolvable direct
calls only — indirect dispatch is not followed (use `dispatch` to find those hops).
```
pith path buttonpress ws_collapse
buttonpress
  → keypress            (src/input/button.h:26)
  → …
  → ws_collapse         (src/lifecycle/client.h:316)
```
Exit 1 (message on stderr) when there is no direct-call path.

### `pith impact <fn>`
**Reverse reachability** — every function that transitively reaches `fn`, with its
hop-distance, plus whether any caller (or `fn`) is a test. The blast radius to check
before editing.
```
pith impact ws_collapse
impact of ws_collapse — 9 functions reach it (max depth 4); NO covering test found
  1  overview_collapse_if_empty   src/overview/taskview.h:1577
  1  unmapnotify                  src/lifecycle/client.h:69
  2  overview_resync              src/overview/taskview.h:1548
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
`kind` ∈ `def sig show dispatch write call caller ref grep`.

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
| "who calls F" (direct) | `pith callers F` |
| "who wires F as a callback" (indirect dispatch) | `pith dispatch F` |
| "how does control get from A to B" | `pith path A B` |
| "what breaks if I change F" / blast radius | `pith impact F` |
| "show me F's body" (instead of Read) | `pith show F` |
| "show me these N symbols at once" | `pith bundle "A B C"` |
| "where is X defined" / "its signature" | `pith defs X` / `pith sig X` |
| "fields of type T" | `pith members T` |
| "every reference to X" | `pith refs X` |
| free-text / non-symbol string | `pith grep P` |
| "does this symbol/claim/citation actually hold?" | `pith verify …` |
| "land this edit safely (compile-gated, rollback)" | `pith apply F --check …` |
| "is this bug new / who last touched F" | `pith history F` |

With `show`, `bundle`, `dispatch`, `path`, and `impact`, pith now covers the source-
extraction, blast-radius, and dynamic-dispatch questions that previously needed a
code-graph tool — deterministically, on exact AST, no semantic index.

Prefer **several narrow pith queries** over one broad file read: each is
deterministic, capped, and cheap. The machine filters; you pay only for signal.

---

## 8. Languages

pith picks the grammar from each file's extension, so a mixed repo just works.

| Language | Extensions |
|---|---|
| C / C++    | `.c .h .cc .cpp .cxx .hpp .hh .hxx` |
| JavaScript | `.js .jsx .mjs .cjs` |
| TypeScript | `.ts .mts .cts` · TSX `.tsx` |
| PHP        | `.php .phtml` |

What each command does across languages:
- **Solid everywhere:** `defs`, `refs`, `show`, `sig`, `callers`, `calls`, `writes`,
  `members`, `grep`, `dispatch`.
  - `defs` catches each language's definition shapes — C functions/structs/typedefs/
    macros; JS `function`/`const F = () =>`/`class`/method; TS also interfaces/types/
    enums; PHP functions/classes/traits/interfaces.
  - `writes` matches the leaf or the full path in every language: `g.field` (C),
    `obj.count` / `this.token` (JS/TS), `$this->last` (PHP).
  - `members` lists class/interface/struct/trait bodies.
  - `dispatch` finds callback wiring per language: C `.notify = F` / `LISTEN(…, F)`;
    JS `addEventListener('x', F)` / `onClick={F}`; PHP `$cb = F` / `call_user_func(F)`.
- **Best-effort in dynamic languages:** `path`/`impact` traverse the direct-call graph.
  Precise in C/PHP; in JS/TS, higher-order and dynamic dispatch mean some edges aren't
  resolvable — the result is direct calls only (never a guessed edge).

## 9. Substrate verbs (for agents)

Beyond search, pith gives an agent three deterministic verbs that ground, land, and
contextualise its work — no LLM in any of them. The loop:

```
find (locate) → verify (prove) → apply (land) → compiler (validate) → history (context)
```

### `pith brief <sym>`  — decide in one look
The whole decision-relevant picture of a symbol in **one call**: signature + doc,
what it calls, who calls it (with sites), blast radius, and test coverage. Replaces
the `sig` + `calls` + `callers` + `impact` round-trips an agent would otherwise chain —
so it stops analysing and decides. `--json` for a structured dossier.

```
pith brief ws_collapse
ws_collapse  (src/lemon.c:1657)
  sig     static void ws_collapse(Monitor *m)   — Enforce the incremental-workspace invariant…
  calls   arrange, printstatus, ws_active_slot, ws_delete, ws_highest_occupied, ws_slot_occupied
  callers(3) overview_collapse_if_empty (taskview.h:1596), unmapnotify (client.h:316), maxws_restore (…)
  impact  9 reach it (depth 4) · NO covering test
```

### `pith verify <check> …`
Prove-or-reject a factual claim against the code. Exit `0` CONFIRMED, `1` REFUTED,
`2` usage. Print (or `--json`) the verdict + evidence `path:line`.

| Check | Confirms |
|---|---|
| `verify exists <sym>` | the symbol is actually defined (catches a hallucinated symbol) |
| `verify calls <a> <b>` | `a` directly calls `b` |
| `verify writes <sym>` | the symbol is mutated somewhere |
| `verify cite <path:line> <text>` | that line really contains `<text>` (citation check) |

```
pith verify exists ws_collapse        → CONFIRMED  ws_collapse is defined  (src/lemon.c:1657)
pith verify exists ws_collapze_typo   → REFUTED   … no definition found — likely hallucinated   (exit 1)
pith verify cite tag_slide.h:67 plane_slide_hidden   → CONFIRMED  (c->plane_slide_hidden = false;)
```

### `pith apply <sym> --body-file F [--decl] [--path P] [--check "cmd"] [--dry-run]`
Replace the symbol's **body** (or the whole definition with `--decl`) with the text in
`F` (or piped on stdin). The edit range comes from the **AST**, not a line number or a
context match, so it can't drift. Formatting outside the body is byte-preserved.

- `--check "cmd"` runs `cmd` after the edit and **rolls back** if it exits non-zero —
  a failing compile/test never lands. The agent cannot leave a broken file.
- `--dry-run` prints the current vs proposed body and writes nothing.
- Refuses an unknown symbol; refuses an ambiguous one until `--path` narrows it.

```
pith apply add --body-file fix.txt --check "gcc -c m.c -o /dev/null"
→ applied + verified: body add at m.c:2 (check passed)
# on a failing check: "check FAILED → rolled back m.c (no change)" (exit 1)
```

### `pith dead` · `pith reachable <fn>`  — is it actually live?
Entry-point **reachability**, the transitive answer `callers` can't give: a function
with callers is still dead if all its callers are. Roots = `main`, every function used
as a **value** (callbacks / function pointers — so a `wl_listener.notify = f` stays
live), every test, plus any `--root <name>`.

- `pith reachable <fn>` → `REACHABLE` (exit 0) or `UNREACHABLE — source-level dead`
  (exit 1); exit 2 if not defined.
- `pith dead` → every unreachable function, `path:line: name` (`--count`, `--json`).

```
pith reachable parse_color   → UNREACHABLE — source-level dead (its only caller is itself dead)
pith dead --count            → 94
```

**Scope, honestly:** source-level only. It does NOT expand macros, evaluate `#ifdef` /
build features (a definition behind one is flagged with the condition), or model the linker — so it's a **candidate list, not a proof** (pair
with `ld --gc-sections`, which does the whole-program closure but false-positives on
inlined code that `pith reachable` then rescues). Callbacks are covered; anything
reached through a construct pith doesn't parse is not.

### `pith history <sym>`
The commits that changed the symbol's **own lines** (`git log -L`), so the agent knows
if a bug is new and who last touched it. Falls back to whole-file history if the range
isn't tracked line-precise.

```
pith history ws_collapse
history of ws_collapse (src/lemon.c:1657):
  9fd50bd  2026-07-22  fix(workspace): no duplicate window during last-close plane slide
  …
```

## 10. Limits

- `grep` is literal (no regex).
- **Searches under the current directory only.** pith walks `.` — run it from the
  repo root, not a subdir, or a sibling directory (e.g. `lemonctl/` while you're in
  `src/`) is out of scope and yields a silent-looking `0`. The no-match message names
  the root it searched (`… under /abs/path`) so a wrong-cwd `0` is diagnosable.
- Indexless: re-parses on each run, but fast — a **substring pre-gate** skips parsing
  any file that doesn't contain the queried name (a symbol query parses 2 files, not
  250), and files over 512 KB (generated/vendored: `vmlinux.h`, `vulkan_core.h`) are
  skipped with a stderr note. Typical: symbol query ~0.1 s, whole-repo graph
  (`path`/`impact`) ~0.4 s, `grep` ~20 ms. No staleness, no daemon — a deliberate trade.
- Piping to `head`/`grep` exits cleanly (SIGPIPE handled), never a broken-pipe error.
- **Parse cache** for the call graph (`path`/`impact`/`brief`): keyed by file CONTENT
  HASH under `$XDG_CACHE_HOME/pith`, so a repeat query on an unchanged repo skips
  parsing entirely (impact ~0.58 s cold → ~0.05 s warm). Never stale (changed bytes =
  new key), best-effort (a corrupt cache is ignored and re-parsed) — a pure speedup,
  never a correctness dependency. Delete the cache dir any time; it rebuilds.
- `grep` is a raw substring scan and matches string literals fine (reports of "0 on a
  literal" traced to cwd scope above, not literal handling — pinned by a regression test).
- `path`/`impact` traverse the **direct-call** graph. A call through a function pointer
  (`listener->notify()`) is not an edge — `dispatch` finds the wiring point instead, so
  the two together cover the callback hop. `impact`'s test-coverage flag is a heuristic
  (caller in a `test`-named file/function), not instrumented coverage.
- `writes` tracks value mutation, not aliasing (e.g. `&x` passed to a function that
  mutates through the pointer is not reported as a write).
