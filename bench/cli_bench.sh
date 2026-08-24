#!/usr/bin/env bash
# Raw-CLI bench: zest vs standard Linux tools on the same question.
# Measures wall-clock (median of $RUNS) + output size (chars -> approx tokens = chars/4).
# Run from the repo root:  bench/cli_bench.sh
set -u
cd "$(dirname "$0")/.."
RUNS="${RUNS:-7}"
# Bench the binary in THIS tree, not whatever `zest` happens to be on PATH. A stale
# install silently measured the wrong build — and, because an unknown first word falls
# through to magnus, every `zest grove …` line returned the same magnus board and the
# numbers looked plausible. Override with ZEST=... to bench an installed copy on purpose.
ZEST="${ZEST:-./target/release/zest}"
if [ ! -x "$ZEST" ]; then
  echo "cli_bench: $ZEST not found — run 'cargo build --release --workspace' first (or set ZEST=\$(command -v zest))." >&2
  exit 2
fi
if ! "$ZEST" grove --help >/dev/null 2>&1; then
  echo "cli_bench: $ZEST predates 'grove' — rebuild it." >&2
  exit 2
fi
OUT="${OUT:-bench/out}"; mkdir -p "$OUT"
CSV="$OUT/cli_results.csv"
echo "task,tool,cmd,median_ms,out_chars,approx_tokens" > "$CSV"

bench() { # task tool -- cmd...
  local task="$1" tool="$2"; shift 2
  local -a times=(); local last
  for _ in $(seq 1 "$RUNS"); do
    local t0 t1; t0=$(date +%s%N); last=$("$@" 2>&1); t1=$(date +%s%N)
    times+=( $(( (t1 - t0) / 1000000 )) )
  done
  local median chars tokens
  median=$(printf '%s\n' "${times[@]}" | sort -n | awk '{a[NR]=$1} END{print a[int((NR+1)/2)]}')
  chars=$(printf '%s' "$last" | wc -c); tokens=$(( chars / 4 ))
  echo "$task,$tool,\"${*//\"/}\",$median,$chars,$tokens" >> "$CSV"
  printf '  %-6s %5sms  %6s chars  ~%5s tok  | %s\n' "$tool" "$median" "$chars" "$tokens" "$*"
}

echo "== find callers of dispatch =="
bench "callers dispatch" zest  "$ZEST" pith callers dispatch
bench "callers dispatch" linux grep -rn "dispatch" pith/src pith/tests

echo "== show body of find_symbols =="
bench "show find_symbols" zest  "$ZEST" pith show find_symbols
bench "show find_symbols" linux cat pith/src/query.rs   # honest baseline: agent reads whole file

echo "== verify a symbol exists =="
bench "verify build_graph" zest  "$ZEST" pith verify exists build_graph
bench "verify build_graph" linux grep -rn "fn build_graph" pith/src

echo "== orient in an unfamiliar repo =="
bench "orient" zest  "$ZEST" grove map
# Honest baseline: the cheapest thing an agent can do to see the shape of a tree.
bench "orient" linux find . -name '*.rs' -not -path './target/*'

echo "== gather the facts to document a symbol =="
bench "doc build_graph" zest  "$ZEST" grove doc build_graph
bench "doc build_graph" linux cat pith/src/query.rs

echo "== do the docs still match the code? =="
bench "check docs" zest  "$ZEST" grove check README.md USAGE.md
# There is no Unix baseline for this one: grep cannot tell a symbol that exists from a
# symbol that used to. Left out rather than faked.

# ── budget gate ─────────────────────────────────────────────────────────────
# grove's whole premise is that a repo-scale answer still costs less context than the
# grep loop it replaces. If a board grows past its budget the premise is gone, so this
# is a hard failure, not a note.
gate() { # task max_tokens
  local task="$1" max="$2"
  local got; got=$(awk -F, -v t="$task" '$1==t && $2=="zest" {print $6}' "$CSV")
  if [ -z "$got" ]; then echo "GATE ?? $task: no measurement"; return 1; fi
  if [ "$got" -gt "$max" ]; then
    echo "GATE ✗ $task: ~$got tok exceeds the $max tok budget"
    return 1
  fi
  printf 'GATE ✓ %-18s ~%s tok (budget %s)\n' "$task" "$got" "$max"
}

echo
gate "orient" 1500 && gate "doc build_graph" 900 && gate "check docs" 400
gate_status=$?

echo; echo "CSV -> $CSV"
exit $gate_status
