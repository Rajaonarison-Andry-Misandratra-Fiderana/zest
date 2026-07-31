# Using zest in this project

**zest is installed. Reach for it BEFORE grep / find / Read for any structural code
question.** It is a deterministic local CLI (C, C++, Rust, JS, TS/TSX, PHP) — exact AST
+ git, no LLM, no index, sub-0.2s, real exit codes. One binary, three tools.

## Rule: same question → ONE tool

- **FIRST LOOK on any symbol or bug → `zest <symbol>`** (identical to `zest magnus
  <symbol>`). ONE call is the whole decision board: signature + doc, callees, callers,
  blast radius, tested?, callback wiring, last change, runtime state — plus **DECIDE
  hints** that turn each fact into the next action. Read the board, decide, act.
- **Locate / extract → `zest pith <cmd>`**: `brief` (one-call dossier) · `show <sym>`
  (verbatim body — kills a Read) · `calls` (call SITES of fn) · `callees` (what fn
  itself calls) · `callers` · `writes` · `dispatch`
  (callback wiring grep misses) · `members` · `path A B` · `impact` · `sig` · `refs` ·
  `cochange` (files that historically change together — coupling git shows, code can't).
- **Prove before you cite → `zest pith verify exists|calls|writes|cite …`.**
  Exit 1 = REFUTED = you are wrong. Fix the claim; never ship an unproven one.
- **Edit safely → `zest pith apply <sym> --body-file F --check "<build/test>"`.**
  The byte range comes from the AST (no line drift); the edit auto-rolls-back if the
  check fails — so you never leave a broken file.
- **Runtime, not code → `zest rind why <service>`.** If a service is FAILED, fix the
  process first; don't edit code blind.

## Do / Don't

- Don't grep to check a symbol exists → `zest pith verify exists <sym>`.
- Don't Read a whole file for one function → `zest pith show <sym>`.
- Don't claim "A calls B" unproven → `zest pith verify calls A B`.
- Trust exit codes: **0** found · **1** not-found / refuted / dead · **2** usage.
- Full brief any time: `zest guide`.
