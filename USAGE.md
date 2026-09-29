# zest — agent usage brief

> **Copy this whole file into the system prompt / rules of any AI agent that will
> work in a codebase.** It tells the agent how to use the zest tools and — the point —
> to reach for them _before_ grep/find/Read for anything structural.

---

## Rule 0 — always go through `zest`

There is **one** command: `zest`. Every tool is a subcommand.

```
zest <symbol>              FIRST LOOK shortcut — identical to `zest magnus <symbol>`
zest grove  map            NEW REPO — what IS this codebase, one ranked board
zest grove  doc <symbol>   the facts to document it · check proves what you wrote
zest grove  api|stale      what is public and undocumented · which docs went behind
zest magnus <symbol>       FIRST LOOK — one decision board (facts + what to do)
zest pith   <cmd> …        locate · extract · prove · edit  (11 languages, see below)
zest rind   why <service>  runtime state (systemd / /proc) in one line
zest peel   <cmd> <symbol> WHEN it broke — which commit, over git, at symbol level
zest guide                 print this brief (baked into the binary — no file to fetch)
```

If the first word isn't a known tool it's taken as a symbol, so **`zest <symbol>` is
the shortest FIRST LOOK** — just name what you're chasing. Never call `magnus`, `pith`,
`rind`, `peel` or `grove` bare — always go through `zest`. One entry point, one thing to allow-list.

These are deterministic local CLIs: exact AST + git + compiler, no LLM, no index,
sub-0.2s, real exit codes. Use them **before** grep/find/Read for any structural
question. Spend tokens reasoning, not searching — and never cite an unproven claim.

---

## Rule 1 — the boundary (what zest owns, what grep still owns)

zest is not a general search engine. It owns **structure** in the languages it parses:
C, C++, Rust, JavaScript, TypeScript/TSX, PHP, Python, Go, Java, Ruby, C#, Kotlin. Inside that
domain — reachability, callback wiring, callers, mutation versus read, blast radius,
symbol-level history, docs proved against code — a text tool is the wrong answer, and
`zest.md` (or `zest install`) has the question-by-question table. Outside it, a zest
call is a wasted round-trip.

**Use grep/rg/find instead — a zest call here buys nothing:**

* files zest does not parse: shell, YAML/TOML/JSON, Markdown prose, HTML/CSS, SQL,
  Dockerfiles, `.env`, logs — and any language outside the eleven;
* finding files by name or glob;
* non-identifier text: a log message, a comment phrase, a URL, a config key. Already
  sweeping source? `zest pith grep -E '<regex>'` keeps the output contract and the
  budget; otherwise plain `rg` is right;
* reading a file you are about to rewrite whole.

**The scope is the PROJECT, not the directory you happen to be in.** Every walk starts
at the git top-level, so `zest pith callers foo` run from `src/` still finds the callers
in `tests/`. Paths come back relative to where you stand, so they stay usable as typed.
`--here` scopes back down to the current directory when the subtree really is the
question.

**Three things that make a zest answer wrong if you ignore them:**

* **Homonyms are separate functions, and the graph keeps them apart** — it is keyed per
  definition site, and each call resolves by what its call site says — the module path
  (`pith::cli::run`), the type (`Graph::new`), the import or `#include` that brought the
  name in — then by the nearest definition by path, so `run` in six crates is six symbols rather than one merged blast radius. What is left for you: a
  query for a bare ambiguous name answers as the UNION of them, and says so
  (`'run' is defined 18 times … narrow with --path`). Take the hint.
  `zest pith defs <name>` lists the namesakes.
* **`dead` is source-level** (reachable from main/exports/callbacks/tests), build conditions
  (`#[cfg]`, `#if`, `//go:build`) are flagged with the definition, not evaluated, and it
  is not linker-aware. Confirm with `--gc-sections` before deleting.
* **"No match" is an answer** (exit 1), not a failure — do not re-ask grep hoping for a
  different one. `peel regress` also refuses a dirty tree (exit 2): commit or stash.

---

## The loop (do this, in order)

0. **NEW REPO — `zest grove map`.** Before reading a README or listing a tree: one
   board with the shape, the module dependency graph (cycles flagged), the
   load-bearing symbols, what churns, what is dead, and **RISK** — the functions that
   are big AND widely reached AND covered by no test. Skip this step only if you
   already know the codebase.
1. **YOU HAVE A LINE, NOT A NAME — `zest <file>:<line>`.** A compiler error, a panic
   frame, a profiler sample and a diff hunk all speak in `file:line`; every other verb
   speaks in symbols. This is the bridge: it names the definition that owns the line,
   with the enclosing chain and a window of code. Pipe the whole failure in and get
   every frame at once: `cargo test 2>&1 | zest pith at -`. And `zest <file>` (no line)
   is the file's skeleton — every definition, its span, its signature — which is what to
   run instead of reading two thousand lines.
2. **FIRST LOOK — `zest magnus <symbol>`.** ONE call = a mind-map (signature + doc,
   callees, callers, blast radius, tested?, last commit, callback wiring, runtime
   state) **plus DECIDE hints** that turn each fact into the next action. Read the
   board, decide, act — stop over-analysing.
3. **Locate / understand / extract — `zest pith …`** (below). One narrow question →
   one tool → the minimum verifiable answer.
4. **Prove before you cite — `zest pith verify …`.** Exit 1 = REFUTED = you are wrong.
   Fix your claim; do not ship it.
5. **About to change it — `zest pith ctx <symbol>`.** The body, the signature and doc
   of every helper it calls, the types its own signature names, every caller, and the
   blast radius — in one call, because editing a function needs all of that at once and
   guessing which parts you will need costs five round-trips.
6. **Write the change — `zest pith edit --plan F --check '<cmd>'`.** One plan, every op
   the change needs, across as many files as it takes. Resolved to AST byte ranges
   *before* anything is written, so a wrong name aborts with the tree untouched; every
   spliced file is re-parsed, so a plan that would add a syntax error is refused the same
   way; then it all lands at once, the check runs once, and every file is restored if it
   fails. Ops come in two families — **by symbol** (`body`, `decl`, `insert`, `delete`,
   `move <sym> <path>`, `rename`) and **by path** (`create`, `prepend`, `append`,
   `lines <path>:A-B`) — so a change that needs a new module, an import line or a config
   key lands inside the same transaction instead of beside it. `lines` works on any file,
   parsed or not; a rolled-back `create` deletes the file and the directories it had to
   make. `zest pith apply <sym> --body-file F` is the one-body shortcut, and a one-line
   plan can go straight in: `echo 'rename old new' | zest pith edit --plan -`. Never
   `sed -i`, never a line-numbered patch.
7. **REVIEW YOUR OWN CHANGE — `zest pith changed`.** git reports line hunks; this
   reports the SYMBOLS they land in, each with how many functions reach it and whether
   any test does. `zest pith tests <sym>` then names the covering tests — something you
   can actually run — instead of a yes/no.
8. **Runtime, not code — `zest rind why <service>`.** If magnus flags a service FAILED,
   fix the _process_ first; don't edit code blind.
9. **Writing docs — `zest grove doc <symbol>`, then `zest grove check <file.md>`.**
   `doc` gathers the facts (full signature, the whole doc block, parameters, what it
   writes and reads, REAL call sites as usage examples, covering tests, last commit)
   and generates no prose — you write that. `check` then proves it: every backticked
   symbol must exist, every `path:line` must resolve. **Exit 1 = your documentation
   lies.** Run it before shipping any `.md`.
10. **It USED to work — `zest peel suspects <symbol>`.** A regression is a time
   question, not a code question. peel ranks the recent commits against the symbol
   and its callers in seconds, and `zest peel regress --test '<cmd>'` proves the
   winner by bisecting — driverless, it finds its own known-good commit.

Rule: same question → ONE tool. `grove` for the repo scale, `magnus` to decide, `pith`
to act/prove, `rind` for the runtime half, `peel` for the "since when" half.

---

## `zest grove` — the whole repo, and the docs written about it

```
zest grove map                    # what IS this codebase — one ranked board
zest grove map --json             # same, machine-readable
zest grove map --budget 3         # fewer rows per section
zest grove doc <symbol>           # every fact needed to document it (no prose generated)
zest grove doc  <path/>           # the same dossier for a whole module/directory
zest grove api  [path|name]       # the public surface, ranked — what to document first
zest grove stale [file.md …]      # which docs the code moved on from (git dates)
zest grove check <file.md> …      # prove the docs against the code — exit 1 = they lie
zest grove check --history …      # missing names: deleted (which commit?) vs never true
zest grove check --strict …       # also list names that exist but define nothing
zest grove check                  # every markdown file git tracks
zest grove check --api            # also: exported symbols with no doc block
```

**`map`** — `SHAPE` (files, lines, languages, biggest modules) · `ENTRY` (entry points,
exported surface, tests, callback-wired) · `MODULES` (the module dependency graph, with
cycles flagged) · `CORE` (the load-bearing symbols, by how much of the codebase reaches
them) · `HEAVY` (longest definitions) · `CHURN` (most-changed files) · `RISK` (big AND
widely reached AND **no covering test**) · `DEAD` · then `DECIDE` hints.

`MODULES` may report edges it could not attribute, and says how many. That is not a bug:
a call to a homonym defined outside the caller's module counts only when its call site
settled which one it means (a module path, a type, an import); a bare `x.run()` needs
types to tell the candidates apart. The board states the gap
instead of guessing — `zest pith defs <name>` shows the homonyms.

**`doc`** gathers, it does not write. Full signature, the WHOLE existing doc block,
parameters, the state it writes and reads, callees, **real call sites verbatim** (use one
as the example — it is the only snippet guaranteed to compile), the tests that cover it,
and the commit that last changed it.

**`check`** is `pith verify` for prose. It skips fenced code blocks, and only checks
tokens that look like identifiers (an underscore, a `()`, or lowerCamelCase in a repo
that uses it) — so `grep`, `zest` and `JavaScript` in ordinary prose are never reported.
A typo gets a near-miss: *did you mean `build_graph`?*

---

## `zest magnus` — the decision board (start here)

```
zest magnus <symbol>          # symbol → code board (sig, calls, callers, blast, tests, history)
zest magnus <service>         # a service name → runtime state leads the board
zest magnus <sym> --no-runtime   # skip the rind probe (code only)
zest magnus <sym> --json         # facts + DECIDE hints as one JSON object
```

Exit 1 only when the name is found **nowhere** (no symbol, near-miss, text, or
service) → likely hallucinated; verify before citing. A real field/config-key/homonym
is exit 0, not an accusation.

---

## `zest pith` — locate · extract · prove · edit

Every command takes an exact identifier `<name>` except `grep`, which takes a pattern
(literal by default, a real regex with `--regex` / `-E`).

**Read — the bytes, the map, and the line→symbol bridge**

```
zest pith at      <file>:<line>  WHICH SYMBOL owns this line: the enclosing chain, its
                                 span, its signature, its doc, and a window of code.
                                 Takes several sites, so a whole traceback is one call.
zest pith at      -              scrape the sites out of a panic / traceback / compiler
                                 log on stdin — `cargo test 2>&1 | zest pith at -`
zest pith outline <file|dir>     the skeleton: every definition, its line span, its
                                 signature. Run this instead of reading the file.
zest pith files   [<substr>]     every source file the walk sees, with size and language
                                 — the cheap index, and the way to check what is in
                                 scope at all when a query says "no match"
zest pith read    <file>[:A-B]   the file's own bytes, line-numbered, whole or ranged.
                                 `show <file>:A-B` falls through to it too.
```

`zest <file>:<line>` and `zest <file>` are the same two calls without the verb — paste a
frame straight in.

**Locate / extract**

```
zest pith ctx     <sym>          EVERYTHING needed to CHANGE it: the body, plus the
                                 signature and doc of every helper it calls, plus every
                                 caller, plus the blast radius. The five round-trips
                                 (`show`, then a `sig` per callee) collapsed into one.
zest pith brief   <sym>          ONE-CALL dossier: sig+doc, calls, callers, blast, tests
zest pith defs    <name>         where a symbol is defined
zest pith sig     <name>         signature + doc-comment only (never the body)
zest pith show    <name>         verbatim, line-numbered body (kills a Read)
zest pith bundle  "A B C"        show several symbols in one pass
zest pith refs    <name>         every reference to a symbol
zest pith members <struct>       fields of a struct/union, one per line
zest pith symbols <substr>       every defined symbol whose name contains <substr>
zest pith expand  <macro|expr>   resolve #defines transitively AND evaluate the integer
                                 math: `expand 'TH_BAR_H + TH_GAP*2'` → a number
```

**Trace flow**

```
zest pith calls    <fn> [--arg Y]   call SITES of fn — where fn is invoked (--arg filters)
zest pith callees  <fn>             functions fn ITSELF calls (complement of `calls`)
zest pith callers  <fn>             call sites, each labelled with its enclosing fn
zest pith writes   <name> [--values]   mutations of a var/field (--values = distinct RHS)
zest pith reads    <name>           references that are NOT mutations — who CONSUMES it
                                    (writes + reads together = the full story of a piece
                                    of state; writes alone only ever told half)
zest pith dispatch <fn>             where fn is used as a VALUE (callback wiring grep misses)
zest pith path     <from> <to>      shortest direct-call chain
zest pith impact   <fn>             every fn that transitively reaches fn + test coverage
zest pith dead                      functions unreachable from entry points / tests
zest pith big                       longest definitions, ranked, each with its caller
                                    count — "what is long here, and who would it break".
                                    The AST's own extent, so it is exact where a
                                    brace-counting script is a guess.
zest pith trace    <path-substr>    writers vs readers of a FILE PATH, across repos
                                    (--root DIR, repeatable) — the cross-process link a
                                    single-repo call graph cannot see
zest pith reachable <fn>            is fn reachable from an entry point? (exit 1 = dead)
zest pith changed [--since REF]     which SYMBOLS this change touches (default: everything
                                    uncommitted), each with its blast radius and whether a
                                    test covers it. git speaks in line hunks; this speaks
                                    in symbols, which is the unit you can act on.
zest pith tests    <fn>             WHICH tests reach it — names you can pass to the test
                                    runner, not a yes/no. Exit 1 = genuinely untested.
zest pith grep     <pattern>        literal substring fallback, same output contract.
                                    `--regex` / `-E` enables alternation, char classes
                                    and anchors — so an AUDIT sweep is one zest call:
                                    `zest pith grep -E 'popen\(|system\(|_sync\(' --path src/`
```

**Prove (catch hallucinations before they ship)**

```
zest pith verify exists <sym>            is the symbol defined?
zest pith verify calls  <a> <b>          does a directly call b?
zest pith verify writes <sym>            is the symbol ever mutated?
zest pith verify cite   <path:line> <s>  does that line really contain <s>?
```

Exit 0 = CONFIRMED, exit 1 = REFUTED (you're wrong — correct it, don't cite).

**Write the change — `edit` (never leave a broken file, never leave half a change)**

`apply` lands one body in one file. A real change is rarely that: it rewrites two
functions, adds a third, drops a helper and renames a symbol — and half of that, left on
disk because the last step failed, is worse than none. `edit` takes the whole plan.

```
zest pith edit --plan F --check "<build/test cmd>"   # land it all, or land none of it
zest pith edit --plan F --dry-run                    # list every resolved edit, write nothing
zest pith edit --plan -                              # read the plan from stdin
zest pith apply <sym> --body-file F --check "<cmd>"  # the one-body shortcut, same engine
zest pith apply <sym> --body-file F --decl           # replace whole definition
```

The plan is one op per line; `#` comments and blank lines are ignored. Ops that carry
new source take a `<<< … >>>` block, so **code goes in verbatim — there is nothing to
escape**, which is exactly where a JSON patch format goes wrong. Any op takes
`--path <substr>` to disambiguate a name that is defined more than once.

Ops come in two families. **By symbol**, resolved through the AST:

```
body   <sym>          replace the body, braces included     (block)
decl   <sym>          replace the whole definition          (block)
insert <sym>          splice new code in after it           (block)
delete <sym>          remove the whole definition — its doc block goes with it
move   <sym> <path>   take the definition out of its file and put it at the end of
                      another, creating it if it does not exist. The body comes from
                      the TREE, never retyped into the plan: a move that passes through
                      the plan is a rewrite.
rename <old> <new>    rewrite every AST occurrence of the symbol
```

**By path**, for everything an AST cannot name — a new module, an import line, a match
arm, a table entry, a YAML key:

```
create  <path>        write a NEW file                      (block)
prepend <path>        splice at the top — where a `use` / `import` goes   (block)
append  <path>        splice at the end                     (block)
lines   <path>:A-B    replace lines A..B verbatim           (block)
```

Add `--expect <text>` to a `lines` op and the edit is refused unless line A still
contains that text. A line number goes stale the moment anything above it moves, and
for a file no grammar parses the syntax gate cannot tell where the patch landed — so
this is the anchor that turns a silent mis-write into an error:

```
pith edit: docs/zest.1:130 does not contain `0. NEW REPO` — it is `.nf`.
           The range has drifted; re-read before patching (nothing written)
```

`lines` is the escape hatch and works on **any** file, parsed or not, so a config change
lands inside the same transaction as the code that needs it. A rolled-back `create`
deletes the file *and* the directories it had to make, so a failed plan leaves nothing
behind at all.

`rename` is the one to reach for instead of `sed -i`: the spans come from the parse
tree, so the same word inside a string literal, a comment, or a longer identifier is
left alone — and a rename onto a name that already exists is refused, not silently
merged. Scope a name defined more than once with `--path`.

```
$ cat plan.txt
# fix the bug, add the sibling it needs, retire the helper, rename
body add
<<<
{
    return a + b;
}
>>>
insert add
<<<
int sub(int a, int b) { return a - b; }
>>>
rename add plus
delete dead_helper

$ zest pith edit --plan plan.txt --check "make -s test"
applied + verified: 6 edit(s) across 2 file(s) (check `make -s test` passed)
```

Every spliced file is re-parsed before anything is written, and a plan that would ADD a
syntax error is refused with the tree untouched — an unbalanced brace never reaches disk,
`--check` or no `--check`. (A file that was already unparseable does not block an edit;
only making it worse does.)

Exit `0` = landed and verified · `1` = the check failed, **every file restored** ·
`2` = the plan did not resolve (unknown, ambiguous, overlapping, or would not parse),
nothing written.
A rename site that falls inside a body this same plan replaces is dropped, not
refused — the new text is authoritative. The whole plan costs one parse, so a
twenty-op change is as fast as a one-op change.

**History & coupling**

```
zest pith cochange <file|sym>    files that historically change WITH it (git coupling —
                                 "if I touch this, what else usually moves?")
zest pith history <sym>          commits that changed the symbol's own lines (git -L)
```

**Useful flags:** `--json` (JSONL out) · `--count` (just the number) · `--budget N` /
`--more` (cap / lift result cap) · `--context K` (lines around each hit) ·
`--since <ref>` (only files changed since a git ref) · `--path <substr>` (restrict paths).

**Exit codes:** `0` hits · `1` no match · `2` usage error.

---

## `zest peel` — WHEN did it break (regression finder)

```
zest peel suspects <symbol>          rank recent commits by blame-worthiness (NO test run)
zest peel suspects <sym> --since v2  only commits after a rev/date
zest peel when     <symbol>          commits that changed THIS symbol's lines, newest first
zest peel blame    <symbol>          who owns its lines today, most lines first
zest peel regress --test '<cmd>' --symbol <sym>    bisect it, driverless
```

Reach for it the moment the report contains "it used to work", "since the update",
"after yesterday's commit" — or when magnus says the symbol changed recently.

* `suspects` is the cheap first pass: seconds, no build, no test. A commit that
  rewrote the symbol's own lines outranks one that touched a caller's file; huge
  commits are demoted, small recent ones promoted. Read the top line first.
* `regress` is the proof. Give it a command whose exit code is the bug (`0` = good,
  non-zero = bad). It finds a known-good commit by doubling back (HEAD~1, ~2, ~4 …),
  runs `git bisect run`, **always restores the tree**, then prints the culprit and
  the hunks that commit landed *inside your symbol*.
* It refuses to run on a dirty work tree (exit 2) — a bisect checks commits out and
  would take uncommitted work with it. Commit or stash, then re-run.

Exit codes: `0` found · `1` nothing found / the test already passes / inconclusive ·
`2` usage, not a repo, or refused. `--json` on every verb.

---

## `zest rind` — runtime state in one line

```
zest rind why <service>          up/dead + why: state, reason, pid, exit, restarts, since
zest rind why <service> --json   one JSON object
zest rind why <service> --lines N   N recent journal error lines (default 5)
```

Exit codes: `0` healthy · `1` failed/inactive · `2` not found.

---

## Copy-paste one-liner (drop into any agent's rules)

> **zest is the code substrate. Every structural question about code goes to `zest`
> before grep/find/Read, in one call: `zest grove map` for a new repo, `zest <symbol>`
> for a decision board, `zest pith …` to locate/extract, `zest pith edit --plan F --check
> '<cmd>'` to WRITE the change (atomic, AST-located, rolled back as one), `zest pith verify …` to
> prove a claim before citing it (exit 1 = you're wrong), `zest grove check <file.md>`
> before shipping a doc, `zest rind why <service>` for runtime, `zest peel suspects
> <sym>` when it used to work. Text that is not code structure stays with grep/find.
> Same question → one tool → act.**
