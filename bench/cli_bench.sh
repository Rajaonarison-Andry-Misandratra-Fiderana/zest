#!/usr/bin/env bash
# Raw-CLI bench: zest vs standard Linux tools on the same question.
# Measures wall-clock (median of $RUNS) + output size (chars -> approx tokens = chars/4).
# Run from the repo root:  bench/cli_bench.sh
set -u
cd "$(dirname "$0")/.."
RUNS="${RUNS:-7}"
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
bench "callers dispatch" zest  zest pith callers dispatch
bench "callers dispatch" linux grep -rn "dispatch" pith/src pith/tests

echo "== show body of find_symbols =="
bench "show find_symbols" zest  zest pith show find_symbols
bench "show find_symbols" linux cat pith/src/query.rs   # honest baseline: agent reads whole file

echo "== verify a symbol exists =="
bench "verify build_graph" zest  zest pith verify exists build_graph
bench "verify build_graph" linux grep -rn "fn build_graph" pith/src

echo; echo "CSV -> $CSV"
