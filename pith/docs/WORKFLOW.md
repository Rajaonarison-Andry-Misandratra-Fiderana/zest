# The agent workflow — magnus · pith · rind

The decision loop at the centre of zest: spend tokens **reasoning**, not **searching**,
and never trust an unproven claim. Two more tools sit around it — `grove` for the whole
repo and its documentation, `peel` for *when* something broke. All five run through the
one `zest` command; `zest guide` is the current, complete brief, including the line
where zest stops and `grep` is the right tool again.

```
        ┌─────────────────────────────────────────────────────────────┐
        │  magnus <symbol>   ← FIRST LOOK: one board, then decide       │
        └───────────────┬─────────────────────────────────────────────┘
                        │ aggregates, in parallel:
      ┌─────────────────┼──────────────────┬─────────────────────┐
      ▼                 ▼                  ▼                     ▼
 pith brief        pith history       pith dispatch          rind why
 (sig, calls,      (last change)      (callback wiring)      (runtime state)
  callers, blast,
  test coverage)
                        │
                        ▼
              DECIDE hints (fact → action)
```

## The loop

1. **Orient — `magnus <symbol>`.** One read: what the symbol is, what it calls, who
   calls it, blast radius, whether it's tested, when it last changed, whether it's a
   callback, and — if it's a service — its runtime state. The **DECIDE** hints turn
   those facts into the next move. Stop analysing here; act.

2. **Locate / understand — `pith`.** Follow the hints:
   - `pith show F` — the body (kills a Read). `pith writes X` — who mutates state.
   - `pith calls F --arg Y` — call sites by argument. `pith dispatch F` — callback wiring
     the direct `callers` misses.
   - `pith path A B` / `pith impact F` — flow and blast radius (cached → fast).

3. **Prove — `pith verify`.** Before citing a symbol/call/claim: `verify exists|calls|
   writes|cite`. Exit 1 = REFUTED = you're wrong; fix it, don't cite. Catch the
   hallucination before it ships.

4. **Land — `pith apply F --body-file … --check "<build/test>"`.** Edit by AST-located
   byte range (no line drift), and roll back automatically if the check fails. A broken
   edit never lands.

5. **Runtime — `rind why <service>`.** If magnus flagged the process FAILED/INACTIVE,
   the bug may not be in the code at all. Fix the process first.

## The one rule

Deterministic tools, binary answers. When a tool says something, it's exact; when it
finds nothing, it says so (exit 1). Reach for magnus to decide, pith to act, rind for
the runtime half — and never trust a claim `pith verify` hasn't confirmed.
