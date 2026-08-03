# Agent instructions

<!-- zest:start -->
## 🔴 Code navigation — zest is MANDATORY in this repo
This project ships [zest.md](zest.md). **Before any grep/find/Read on a structural code question, use `zest`** — it is the required first tool, not an option. Reaching for grep/find/Read first on a structural question is a defect here.
- First look at any symbol → `zest <symbol>` (one-call board: sig, callers, callees, blast radius, tested?, wiring).
- Locate / extract → `zest pith show|callers|callees|members|impact <sym>`.
- **Never cite an unproven fact** → `zest pith verify exists|calls|writes …` (exit 1 = you are wrong).
- Trust exit codes: 0 found · 1 not-found/refuted/dead · 2 usage.

grep/find are a fallback for literal-text search only. Full loop in [zest.md](zest.md).
<!-- zest:end -->
