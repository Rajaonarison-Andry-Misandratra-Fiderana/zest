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
C, C++, Rust, JavaScript, TypeScript/TSX, PHP, Python, Go, Java, Ruby, C#. Inside that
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

**Three things that make a zest answer wrong if you ignore them:**

* **Resolution is by NAME.** Homonyms merge — a repo-wide `run` or `main` reports every
  namesake's callers as one set. `zest pith defs <name>` lists the namesakes,
  `--path <substr>` scopes the sweep. On a common name, scope first.
* **`dead` is source-level** (reachable from main/exports/callbacks/tests), not `#ifdef`-
  or linker-aware. Confirm with `--gc-sections` before deleting.
* **"No match" is an answer** (exit 1), not a failure — do not re-ask grep hoping for a
  different one. `peel regress` also refuses a dirty tree (exit 2): commit or stash.

---

## The loop (do this, in order)

0. **NEW REPO — `zest grove map`.** Before reading a README or listing a tree: one
   board with the shape, the module dependency graph (cycles flagged), the
   load-bearing symbols, what churns, what is dead, and **RISK** — the functions that
   are big AND widely reached AND covered by no test. Skip this step only if you
   already know the codebase.
1. **FIRST LOOK — `zest magnus <symbol>`.** ONE call = a mind-map (signature + doc,
   callees, callers, blast radius, tested?, last commit, callback wiring, runtime
   state) **plus DECIDE hints** that turn each fact into the next action. Read the
   board, decide, act — stop over-analysing.
2. **Locate / understand / extract — `zest pith …`** (below). One narrow question →
   one tool → the minimum verifiable answer.
3. **Prove before you cite — `zest pith verify …`.** Exit 1 = REFUTED = you are wrong.
   Fix your claim; do not ship it.
4. **Write the change — `zest pith edit --plan F --check '<cmd>'`.** One plan, every op
   the change needs (rewrite a body, replace a definition, insert a new function, delete
   a dead one, rename a symbol repo-wide), across as many files as it takes. Resolved to
   AST byte ranges *before* anything is written, so a wrong name aborts with the tree
   untouched; then it all lands at once, the check runs once, and every file is restored
   if it fails. `zest pith apply <sym> --body-file F` is the one-body shortcut. Never
   `sed -i`, never a line-numbered patch.
5. **Runtime, not code — `zest rind why <service>`.** If magnus flags a service FAILED,
   fix the _process_ first; don't edit code blind.
6. **Writing docs — `zest grove doc <symbol>`, then `zest grove check <file.md>`.**
   `doc` gathers the facts (full signature, the whole doc block, parameters, what it
   writes and reads, REAL call sites as usage examples, covering tests, last commit)
   and generates no prose — you write that. `check` then proves it: every backticked
   symbol must exist, every `path:line` must resolve. **Exit 1 = your documentation
   lies.** Run it before shipping any `.md`.
7. **It USED to work — `zest peel suspects <symbol>`.** A regression is a time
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
the call graph resolves by NAME, so when a callee is a homonym defined outside the
caller's module, nothing but types could tell the two apart. The board states the gap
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

**Locate / extract**

```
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

```
body   <sym>          replace the body                      (block)
decl   <sym>          replace the whole definition          (block)
insert <sym>          splice new code in after it           (block)
delete <sym>          remove the whole definition
rename <old> <new>    rewrite every AST occurrence of the symbol
```

`rename` is the one to reach for instead of `sed -i`: the spans come from the parse
tree, so the same word inside a string literal, a comment, or a longer identifier is
left alone — and a rename onto a name that already exists is refused, not silently
merged. Resolution is still by NAME, so scope a common one with `--path`.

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

Exit `0` = landed and verified · `1` = the check failed, **every file restored** ·
`2` = the plan did not resolve (unknown, ambiguous or overlapping), nothing written.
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
