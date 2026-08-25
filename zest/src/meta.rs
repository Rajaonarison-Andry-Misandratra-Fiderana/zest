//! zest meta-commands: shell completions, `zest install` (drop an AI brief into the
//! project and wire it into the agent-instruction file), and `zest man`. All content is
//! baked into the binary — a single source of truth that travels with the tool.

use std::path::Path;

/// The AI brief `zest install` drops into a project — tight, imperative, mandatory.
pub const ZEST_MD: &str = r#"# Using zest in this project — MANDATORY

**zest is installed here and is the REQUIRED first tool for every structural code
question.** One binary, five tools, deterministic: exact AST + git, **no LLM, no index,
no network**, sub-second, real exit codes. Languages: C, C++, Rust, JavaScript,
TypeScript/TSX, PHP, Python, Go, Java, Ruby, C#.

## Hard rule (not optional)

Before you run `grep`, `rg`, `find`, `sed`, or open a file to read code — **STOP**. If the
question is about code *structure*, zest answers it in ONE call. Reaching for
grep/find/Read first on a structural question is a defect in this project, not a style
choice. Same question → one zest call → act.

## The five tools

| Tool | Answers | Reach for it when |
|---|---|---|
| **grove** | the WHOLE repo, and the docs written about it | you don't know this codebase yet, or you are writing/checking documentation |
| **magnus** | one symbol, everything at once, + what to do next | first look at any symbol — `zest <symbol>` is the shortcut |
| **pith** | one precise structural question, proved | you need one fact: callers, callees, body, membership, existence |
| **peel** | *when* it broke and *which commit* did it | "it used to work" |
| **rind** | is the service running, and why not | the bug may be runtime, not code |

## About to… → do this instead

| About to… | Do this instead |
|---|---|
| open a repo you don't know | `zest grove map` — shape, module graph + cycles, load-bearing symbols, churn, dead code, and **RISK** (big AND widely reached AND untested). Do NOT read the README first |
| write or update documentation | `zest grove doc <sym>` — signature, the whole doc block, params, what it writes/reads, **real call sites as usage examples**, covering tests, last commit. It gathers facts; you write the prose |
| ship a `.md` you just wrote | `zest grove check <file.md>` — exit 1 = you cited a symbol that does not exist |
| grep a symbol to see what it is | `zest <symbol>` — full board: sig, callers, callees, blast radius, tested?, wiring, last change |
| grep `fn X(` / `X(` to find callers | `zest pith callers X` — names the caller, not raw lines |
| read a whole file for one function | `zest pith show X` — verbatim body, kills the Read |
| grep to check a name exists | `zest pith verify exists X` — exit 1 = no (catches typos grep's substring match hides) |
| assume "A calls B" | `zest pith verify calls A B` — exit 1 = REFUTED = you are wrong |
| eyeball a struct's / class's fields | `zest pith members X` — exact list |
| find dead / unreachable code | `zest pith dead` — **grep CANNOT compute this** |
| find callback / ops-table wiring | `zest pith dispatch X` — **grep CANNOT see this** |
| ask who WRITES vs who READS state | `zest pith writes X` / `zest pith reads X` |
| trace writers vs readers of a file path | `zest pith trace X` — crosses process boundaries |
| ask "what is long / where is the complexity" | `zest pith big` — ranked by AST extent, with caller counts. **Do not hand-roll an awk brace counter** |
| resolve a `#define` chain / constant math | `zest pith expand 'A + B*2'` — transitive, then evaluated |
| sweep for a PATTERN, not a symbol | `zest pith grep -E 'popen\(|system\('` — `--regex` is supported |
| wonder when something broke | `zest peel suspects X` — ranked commits, seconds, no build |
| edit a function | `zest pith apply X --body-file F --check '<build/test>'` — AST byte range, auto-rollback |
| wonder if a service is up | `zest rind why <service>` — one line: state, exit code, restarts, logs |

## Full command reference

```
zest <symbol>                     FIRST LOOK — the decision board (= zest magnus <symbol>)

zest grove map                    what IS this codebase, one ranked board
zest grove doc <symbol>           every fact needed to document it (generates no prose)
zest grove doc  <path/>           the same dossier for a whole module/directory
zest grove api  [path|name]       the public surface, ranked — what to document first
zest grove stale [file.md …]      which docs the code moved on from (git dates)
zest grove check [file.md …]      prove the docs against the code — exit 1 = they lie
      … --api                     also: exported symbols with no doc block

zest pith defs|sig|show <sym>     definition site · signature+doc · verbatim body
zest pith callers|calls|callees <sym>     who calls it · its call sites · what it calls
zest pith refs|reads|writes <sym>         all references · consumers · mutators
zest pith members <type>          fields / properties of a struct, class or enum
zest pith dispatch <sym>          callback / ops-table wiring (invisible to grep)
zest pith symbols <substr>        every defined symbol matching a substring
zest pith big | dead | reachable <sym>    complexity · unreachable code · is it reached
zest pith path <a> <b> | impact <sym>     call chain · blast radius
zest pith grep -E '<regex>'       pattern sweep with a real regex
zest pith expand '<macro expr>'   resolve #define chains, then evaluate
zest pith trace <path>            writers vs readers of a FILE, across processes
zest pith history|cochange <sym>  its commits · files that change with it
zest pith bundle 'A B C'          several symbols in one pass
zest pith verify exists|calls|writes|cite …      PROVE it — exit 1 = REFUTED
zest pith apply <sym> --body-file F --check '<cmd>'   safe edit, auto-rollback

zest peel when|blame|suspects <sym>       history of its lines · owners · ranked culprits
zest peel regress --test '<cmd>' --symbol <sym>   driverless bisect, prints the hunks

zest rind why <service>           runtime state in one deterministic line

zest guide                        the full cheat-sheet, baked into the binary
```

Every command takes `--json`. Most take `--budget N` (rows) and `--path <substr>`.

## Non-negotiable

- **Never cite a fact you did not prove.** Run `zest pith verify …` before any structural
  claim. Exit 1 = REFUTED — fix the claim, never ship it.
- **Never ship prose you did not prove.** After writing any `.md`, run
  `zest grove check <file.md>`. Exit 1 means you cited a symbol that does not exist or a
  `path:line` that does not resolve. It is `pith verify` for documentation.
- **Never Read a whole file for one symbol** → `zest pith show <sym>`.
- **Trust exit codes everywhere:** `0` found/healthy/clean · `1` not-found/refuted/dead ·
  `2` usage error.
- **Edit safely:** `zest pith apply <sym> --body-file F --check "<build/test>"` — AST byte
  range (no line drift), auto-rollback if the check fails. Never leave a broken file.
- **Runtime, not code:** `zest rind why <service>` — 1-line verdict before editing blind.
- **"It used to work":** `zest peel suspects <sym>` ranks the commits that could have
  broken it (seconds, no build); `zest peel regress --test '<cmd>' --symbol <sym>`
  proves it by bisecting on its own and prints the culprit's hunks.
- **A tool that says nothing found is an ANSWER**, not a failure. Do not fall back to grep
  to get a different one.

grep/find are a fallback for literal-text search only. For anything about how the code
fits together — callers, callees, reachability, wiring, membership, existence — **zest
first, always.**
"#;

/// The pointer block written into CLAUDE.md / AGENTS.md, fenced by markers so it can be
/// detected (idempotent) and updated in place.
const MARK_START: &str = "<!-- zest:start -->";
const MARK_END: &str = "<!-- zest:end -->";
/// The block written into CLAUDE.md / AGENTS.md. This one is read at the start of EVERY
/// session, so it pays its context cost every time: it names all five tools and the one
/// command each, and defers the rest to `zest.md` and `zest guide`.
fn pointer_block() -> String {
    format!(
        "{}\n\
## 🔴 Code navigation — zest is MANDATORY in this repo\n\
This project ships [zest.md](zest.md). **Before any grep/find/Read on a structural code question, use `zest`.** It is the required first tool, not an option — deterministic AST + git, no LLM, no index, real exit codes (C, C++, Rust, JS, TS/TSX, PHP, Python, Go, Java, Ruby, C#). Reaching for grep/find/Read first on a structural question is a defect here.\n\
\n\
| Question | Command |\n\
|---|---|\n\
| what IS this codebase? | `zest grove map` — shape, module graph + cycles, core symbols, churn, dead code, RISK |\n\
| what is this symbol? | `zest <symbol>` — one board: sig, callers, callees, blast radius, tested?, wiring |\n\
| one precise fact | `zest pith show\\|callers\\|callees\\|members\\|writes\\|dead\\|dispatch\\|impact <sym>` |\n\
| is my claim true? | `zest pith verify exists\\|calls\\|writes …` — **exit 1 = you are wrong** |\n\
| documenting something | `zest grove doc <sym>` for the facts, then `zest grove check <file.md>` to prove the prose |\n\
| when did it break? | `zest peel suspects <sym>`, then `zest peel regress --test '<cmd>'` |\n\
| is the service up? | `zest rind why <service>` |\n\
| editing a function | `zest pith apply <sym> --body-file F --check '<build/test>'` — auto-rollback |\n\
\n\
Exit codes are the contract: **0** found/clean · **1** not-found/refuted/dead · **2** usage. Never cite a structural fact you have not proved, and never ship a `.md` that `zest grove check` rejects. Full loop: [zest.md](zest.md) or `zest guide`.\n\
{}",
        MARK_START, MARK_END
    )
}

/// `zest install` — drop `zest.md` into the current directory and wire a pointer into the
/// project's agent-instruction file so any agent working here is steered to zest.
pub fn install() -> i32 {
    // Generated artifacts we drop into the repo — collected so we can git-ignore them
    // (they are regenerated by `zest install`, never hand-edited).
    let mut generated: Vec<String> = Vec::new();

    // 1. Write zest.md (overwrite: it's generated, always current).
    if let Err(e) = std::fs::write("zest.md", ZEST_MD) {
        eprintln!("zest install: cannot write zest.md: {}", e);
        return 1;
    }
    generated.push("zest.md".to_string());
    println!("zest install: wrote zest.md");

    // 2. Wire a pointer into an agent-instruction file. Update every one that already
    //    exists; if none does, create AGENTS.md (the cross-tool convention).
    let candidates = [
        "CLAUDE.md",
        "AGENTS.md",
        "GEMINI.md",
        ".cursorrules",
        ".clinerules",
        ".windsurfrules",
        ".github/copilot-instructions.md",
    ];
    let existing: Vec<&str> = candidates.iter().copied().filter(|p| Path::new(p).exists()).collect();
    let block = pointer_block();

    let mut wired = 0;
    let targets: Vec<&str> = if existing.is_empty() { vec!["AGENTS.md"] } else { existing };
    for path in targets {
        match std::fs::read_to_string(path) {
            Ok(cur) if cur.contains(MARK_START) => {
                // Already wired — replace the block in place so the text stays current.
                if let (Some(s), Some(e)) = (cur.find(MARK_START), cur.find(MARK_END)) {
                    let new = format!("{}{}{}", &cur[..s], block, &cur[e + MARK_END.len()..]);
                    let _ = std::fs::write(path, new);
                    generated.push(path.to_string());
                    println!("zest install: refreshed pointer in {}", path);
                    wired += 1;
                }
            }
            Ok(cur) => {
                let sep = if cur.ends_with('\n') { "\n" } else { "\n\n" };
                let new = format!("{}{}{}\n", cur, sep, block);
                if std::fs::write(path, new).is_ok() {
                    generated.push(path.to_string());
                    println!("zest install: added pointer to {}", path);
                    wired += 1;
                }
            }
            Err(_) => {
                // Create it fresh — a generated file, so git-ignore it too.
                let body = format!("# Agent instructions\n\n{}\n", block);
                if std::fs::write(path, body).is_ok() {
                    generated.push(path.to_string());
                    println!("zest install: created {} with a zest pointer", path);
                    wired += 1;
                }
            }
        }
    }

    // 3. Ensure the generated files are git-ignored (only touched if this is a git repo).
    ignore_generated(&generated);

    println!("zest install: done — {} instruction file(s) wired. Agents here will use zest first.", wired);
    0
}

/// Add each generated artifact to `.gitignore` (create it if absent), skipping any line
/// already present. No-op outside a git repo. Idempotent.
///
/// A file git ALREADY TRACKS is never added. Ignoring a tracked path does nothing to git
/// but reads as "this is disposable", and CLAUDE.md / AGENTS.md are usually checked in on
/// purpose — they are the team's instructions to their agents, not a local scratch file.
/// Silently listing them as ignored was actively misleading about what belongs in the
/// repo.
fn is_tracked(path: &str) -> bool {
    std::process::Command::new("git")
        .args(["ls-files", "--error-unmatch", path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false)
}

fn ignore_generated(entries: &[String]) {
    if !Path::new(".git").exists() {
        return; // Not a git repo — nothing to ignore.
    }
    let cur = std::fs::read_to_string(".gitignore").unwrap_or_default();
    let present: std::collections::HashSet<&str> =
        cur.lines().map(|l| l.trim()).collect();
    let missing: Vec<&str> = entries
        .iter()
        .map(|s| s.as_str())
        .filter(|e| !present.contains(e) && !is_tracked(e))
        .collect();
    if missing.is_empty() {
        return;
    }
    let existed = !cur.is_empty();
    let mut out = cur;
    if existed && !out.ends_with('\n') {
        out.push('\n');
    }
    if !existed {
        out.push_str("# zest-generated files\n");
    }
    for e in &missing {
        out.push_str(e);
        out.push('\n');
    }
    if std::fs::write(".gitignore", out).is_ok() {
        println!("zest install: git-ignored {}", missing.join(", "));
    }
}

/// `zest completions <shell>` — print a completion script for bash / zsh / fish.
pub fn completions(shell: Option<&str>) -> i32 {
    match shell {
        Some("bash") => {
            print!("{}", BASH);
            0
        }
        Some("zsh") => {
            print!("{}", ZSH);
            0
        }
        Some("fish") => {
            print!("{}", FISH);
            0
        }
        _ => {
            eprintln!("zest completions <bash|zsh|fish>");
            2
        }
    }
}

/// `zest man` — show the manual page (installed by install.sh); if `man` or the page is
/// missing, fall back to the baked-in agent brief.
pub fn man() -> i32 {
    let ok = std::process::Command::new("man").arg("zest").status().map(|s| s.success()).unwrap_or(false);
    if ok {
        0
    } else {
        eprintln!("zest: man page not found (run ./install.sh, or `zest guide` for the brief).");
        1
    }
}

// ── completion scripts (first word = tool or symbol; pith has subcommands) ────

const BASH: &str = r#"# zest bash completion.  Source this file, or: eval "$(zest completions bash)"
_zest() {
    local cur prev
    cur="${COMP_WORDS[COMP_CWORD]}"
    local tools="grove magnus pith rind peel guide install completions man --help --version"
    local pith_cmds="brief show defs sig refs reads callers calls callees writes members bundle dispatch path impact grep symbols expand trace big verify apply history cochange dead reachable"
    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$tools" -- "$cur") )
        return
    fi
    case "${COMP_WORDS[1]}" in
        pith) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "$pith_cmds" -- "$cur") ) ;;
        rind) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "why" -- "$cur") ) ;;
        peel) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "suspects when blame regress" -- "$cur") ) ;;
        grove) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "map doc check" -- "$cur") ) ;;
        completions) COMPREPLY=( $(compgen -W "bash zsh fish" -- "$cur") ) ;;
    esac
}
complete -F _zest zest
"#;

const ZSH: &str = r#"#compdef zest
# zest zsh completion.  Put in a dir on $fpath as _zest, or: eval "$(zest completions zsh)"
_zest() {
    local -a tools pith_cmds
    tools=(grove magnus pith rind peel guide install completions man)
    pith_cmds=(brief show defs sig refs reads callers calls callees writes members bundle dispatch path impact grep symbols expand trace big verify apply history cochange dead reachable)
    if (( CURRENT == 2 )); then
        _describe -t tools 'zest tool or symbol' tools
        return
    fi
    case $words[2] in
        pith) (( CURRENT == 3 )) && _describe -t pith 'pith command' pith_cmds ;;
        rind) (( CURRENT == 3 )) && compadd why ;;
        peel) (( CURRENT == 3 )) && compadd suspects when blame regress ;;
        grove) (( CURRENT == 3 )) && compadd map doc check ;;
        completions) compadd bash zsh fish ;;
    esac
}
_zest "$@"
"#;

const FISH: &str = r#"# zest fish completion.  Save as ~/.config/fish/completions/zest.fish, or:
#   zest completions fish | source
complete -c zest -f
complete -c zest -n '__fish_use_subcommand' -a 'grove magnus pith rind peel guide install completions man' -d 'zest tool'
complete -c zest -n '__fish_seen_subcommand_from pith' -a 'brief show defs sig refs reads callers calls callees writes members bundle dispatch path impact grep symbols expand trace big verify apply history cochange dead reachable' -d 'pith command'
complete -c zest -n '__fish_seen_subcommand_from rind' -a 'why' -d 'runtime state'
complete -c zest -n '__fish_seen_subcommand_from peel' -a 'suspects when blame regress' -d 'regression finder'
complete -c zest -n '__fish_seen_subcommand_from grove' -a 'map doc check' -d 'whole-repo tool'
complete -c zest -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish' -d 'shell'
"#;
