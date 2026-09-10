#!/usr/bin/env bash
# AI-agent bench: the same task done by an agent with zest vs with only Unix tools.
# Measures real round-trips, context tokens, cost and wall-clock via the Claude CLI's
# JSON usage block. Requires `claude` (Claude Code) + `jq` on PATH. Run from repo root.
#   bench/ai_bench.sh
# NB: this makes real, paid model calls (12 runs by default).
set -u
cd "$(dirname "$0")/.."
OUT="${OUT:-bench/out}"; mkdir -p "$OUT/airuns"
CSV="$OUT/ai_results.csv"
MODEL="${MODEL:-claude-opus-4-8}"
REPS="${REPS:-2}"
echo "task,arm,rep,num_turns,input_tokens,cache_read,output_tokens,total_ctx_tokens,cost_usd,duration_ms,result_snippet" > "$CSV"

ZEST_SYS="The CLIs magnus/pith/rind/peel/grove ('zest') are installed and on PATH — deterministic AST+git tools. PREFER them over grep/find/Read for any structural code question. 'zest <symbol>' = full board (sig, callers, callees, blast radius, tested?). 'zest pith callers|callees|show|impact|members <fn>', 'zest pith verify exists <sym>'. 'zest grove map' = the whole repo in one board (modules, dependencies, cycles, core symbols, and the big/widely-reached/untested list). 'zest grove doc <sym>' = the facts to document a symbol. 'zest grove check <file.md>' = which symbols a markdown file cites that do not exist. 'zest <file>:<line>' = which symbol owns that line. 'zest <file>' = that file's skeleton (every definition, span, signature) — run it instead of reading the file. 'zest pith ctx <sym>' = the body plus every helper's signature plus every caller, in ONE call. 'zest pith tests <sym>' = which tests reach it. One call answers most questions."
BASE_SYS="Use ONLY standard Unix tools (grep, find, sed, cat, wc) and file reading. The tools magnus/pith/rind/peel/grove/zest are OFF-LIMITS for this task."

declare -A TASKS=(
  [A]="In this repository, which function(s) contain call sites of the function named 'dispatch'? Give the containing function name(s) and the exact number of call sites."
  [B]="For the function 'build_graph' in this repo: is it covered by any test, and how many functions transitively reach it (its blast radius)? Give the number."
  [C]="Show the full body of the function 'find_symbols' and list the names of the functions it calls."
  # D and E are the repo-scale tasks grove exists for. They are where the gap should be
  # widest: neither has a single-command Unix answer, so the baseline arm has to read its
  # way to one — which is exactly the loop being measured.
  [D]="Describe the architecture of this repository: its modules, which module depends on which, and name the three functions most at risk (long, widely depended on, and covered by no test). Be specific."
  [E]="Read README.md and report every symbol it names in backticks that does NOT exist in this codebase. If there are none, say so."
  # F is the line-to-symbol bridge — the shape every panic, compiler error and diff hunk
  # arrives in. The baseline has to open the file and count braces to find the enclosing
  # definition; zest answers it as a single lookup.
  [F]="A crash report points at pith/src/query.rs line 800. Which function contains that line, what is its exact signature, and which functions does it call?"
)

run() { # task arm rep sys prompt
  local task="$1" arm="$2" rep="$3" sys="$4" prompt="$5"
  local f="$OUT/airuns/${task}_${arm}_${rep}.json"
  timeout 300 claude -p "$prompt Answer concisely with the specific facts." \
    --output-format json --safe-mode --model "$MODEL" --permission-mode bypassPermissions \
    --allowedTools Bash Read Grep Glob --append-system-prompt "$sys" > "$f" 2>/dev/null
  local it cr cc ot; it=$(jq -r '.usage.input_tokens//0' "$f"); cr=$(jq -r '.usage.cache_read_input_tokens//0' "$f")
  cc=$(jq -r '.usage.cache_creation_input_tokens//0' "$f"); ot=$(jq -r '.usage.output_tokens//0' "$f")
  local res; res=$(jq -r '.result//""' "$f" | tr '\n' ' ' | cut -c1-120 | tr ',' ';')
  echo "$task,$arm,$rep,$(jq -r '.num_turns//0' "$f"),$it,$cr,$ot,$((it+cr+cc+ot)),$(jq -r '.total_cost_usd//0' "$f"),$(jq -r '.duration_ms//0' "$f"),\"$res\"" >> "$CSV"
  printf '  T%s %-6s r%s: turns=%s ctx=%s\n' "$task" "$arm" "$rep" "$(jq -r '.num_turns//0' "$f")" "$((it+cr+cc+ot))"
}

for task in A B C; do
  echo "== TASK $task =="
  for rep in $(seq 1 "$REPS"); do
    run "$task" zest   "$rep" "$ZEST_SYS" "${TASKS[$task]}"
    run "$task" linux  "$rep" "$BASE_SYS" "${TASKS[$task]}"
  done
done
echo "CSV -> $CSV"
