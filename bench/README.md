# Benchmark harness

The two scripts that produced the numbers in the top-level [README](../README.md#benchmarks-real-reproducible--grep-still-wins-raw-speed). Both run against zest's own source (the `pith` crate), so anyone can reproduce them.

| Script | Measures | Needs |
|---|---|---|
| [`cli_bench.sh`](cli_bench.sh) | raw CLI: wall-clock (median of 7) + output size (≈ tokens) for zest vs grep/cat on the same question, plus a **budget gate** on grove's boards | `cargo build --release --workspace` |
| [`ai_bench.sh`](ai_bench.sh) | a real AI agent doing the same task with zest vs with only Unix tools — round-trips, context tokens, cost, wall-clock | `claude` (Claude Code) + `jq`; **makes real paid model calls** |

`cli_bench.sh` benches `./target/release/zest`, **not** whatever `zest` is on PATH — a
stale install used to be measured silently, and because an unknown first word falls
through to magnus, every `zest grove …` line returned the same magnus board and the
numbers still looked plausible. Set `ZEST=$(command -v zest)` to bench an installed copy
on purpose.

It exits non-zero if a grove board grows past its token budget (`map` 1500, `doc` 900,
`check` 400). That budget is the premise of the tool: a repo-scale answer has to cost
less context than the grep loop it replaces, so an overrun is a failure, not a note.

```sh
# from the repo root
cargo build --release --workspace
bench/cli_bench.sh                 # cheap, deterministic
bench/ai_bench.sh                  # 12 headless claude runs (real $)
REPS=3 MODEL=claude-opus-4-8 bench/ai_bench.sh   # tunable
```

Results land in `bench/out/` (git-ignored). Both arms of the AI bench are given the
**same prompts** — only the system prompt (which toolkit to use) differs — and both are
checked to produce the correct answer, so the comparison is tools, not luck.

Tasks **D** and **E** are the repo-scale ones grove exists for — "describe this
architecture and name the three riskiest functions", and "which symbols does the README
name that do not exist". Neither has a single-command Unix answer, so the baseline arm
has to read its way to one; that is the loop being measured. They make real paid model
calls like the rest of `ai_bench.sh`, and the numbers published in the top-level README
predate them.
