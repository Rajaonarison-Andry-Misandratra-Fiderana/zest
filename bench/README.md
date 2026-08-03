# Benchmark harness

The two scripts that produced the numbers in the top-level [README](../README.md#benchmarks-real-reproducible--grep-still-wins-raw-speed). Both run against zest's own source (the `pith` crate), so anyone can reproduce them.

| Script | Measures | Needs |
|---|---|---|
| [`cli_bench.sh`](cli_bench.sh) | raw CLI: wall-clock (median of 7) + output size (≈ tokens) for zest vs grep/cat on the same question | just `zest` built + on PATH |
| [`ai_bench.sh`](ai_bench.sh) | a real AI agent doing the same task with zest vs with only Unix tools — round-trips, context tokens, cost, wall-clock | `claude` (Claude Code) + `jq`; **makes real paid model calls** |

```sh
# from the repo root, after ./install.sh
bench/cli_bench.sh                 # cheap, deterministic
bench/ai_bench.sh                  # 12 headless claude runs (real $)
REPS=3 MODEL=claude-opus-4-8 bench/ai_bench.sh   # tunable
```

Results land in `bench/out/` (git-ignored). Both arms of the AI bench are given the
**same prompts** — only the system prompt (which toolkit to use) differs — and both are
checked to produce the correct answer, so the comparison is tools, not luck.
