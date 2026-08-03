//! zest meta-commands: shell completions, `zest install` (drop an AI brief into the
//! project and wire it into the agent-instruction file), and `zest man`. All content is
//! baked into the binary — a single source of truth that travels with the tool.

use std::path::Path;

/// The AI brief `zest install` drops into a project — tight, imperative, mandatory.
pub const ZEST_MD: &str = r#"# Using zest in this project — MANDATORY

**zest is installed and is the REQUIRED first tool for every structural code question in
this repo.** Deterministic local CLI (C, C++, Rust, JS, TS/TSX, PHP) — exact AST + git,
no LLM, no index, sub-0.2s, real exit codes. One binary, three tools.

## Hard rule (not optional)

Before you run `grep`, `rg`, `find`, `sed`, or open a file to read code — **STOP**. If the
question is about code *structure*, zest answers it in ONE call. Reaching for
grep/find/Read first on a structural question is a defect in this project, not a style
choice. Same question → one zest call → act.

| About to… | Do this instead |
|---|---|
| grep a symbol to see what it is | `zest <symbol>` — full board: sig, callers, callees, blast radius, tested?, wiring, last change |
| grep `fn X(` / `X(` to find callers | `zest pith callers X` — names the caller, not raw lines |
| read a whole file for one function | `zest pith show X` — verbatim body, kills the Read |
| grep to check a name exists | `zest pith verify exists X` — exit 1 = no (catches typos grep's substring match hides) |
| assume "A calls B" | `zest pith verify calls A B` — exit 1 = REFUTED = you are wrong |
| eyeball a struct's / class's fields | `zest pith members X` — exact list |
| find dead / unreachable code | `zest pith dead` — **grep CANNOT compute this** |
| find callback / ops-table wiring | `zest pith dispatch X` — **grep CANNOT see this** |
| trace writers vs readers of a path | `zest pith writes X` / `zest pith trace X` |

## Non-negotiable

- **Never cite a fact you did not prove.** Run `zest pith verify …` before any structural
  claim. Exit 1 = REFUTED — fix the claim, never ship it.
- **Never Read a whole file for one symbol** → `zest pith show <sym>`.
- **Trust exit codes everywhere:** `0` found/healthy · `1` not-found/refuted/dead · `2` usage.
- **Edit safely:** `zest pith apply <sym> --body-file F --check "<build/test>"` — AST byte
  range (no line drift), auto-rollback if the check fails. Never leave a broken file.
- **Runtime, not code:** `zest rind why <service>` — 1-line verdict before editing blind.
- **Full cheat-sheet:** `zest guide`.

grep/find are a fallback for literal-text search only. For anything about how the code
fits together — callers, callees, reachability, wiring, membership, existence — **zest
first, always.**
"#;

/// The pointer block written into CLAUDE.md / AGENTS.md, fenced by markers so it can be
/// detected (idempotent) and updated in place.
const MARK_START: &str = "<!-- zest:start -->";
const MARK_END: &str = "<!-- zest:end -->";
fn pointer_block() -> String {
    format!(
        "{}\n## 🔴 Code navigation — zest is MANDATORY in this repo\nThis project ships [zest.md](zest.md). **Before any grep/find/Read on a structural code question, use `zest`** — it is the required first tool, not an option. Reaching for grep/find/Read first on a structural question is a defect here.\n- First look at any symbol → `zest <symbol>` (one-call board: sig, callers, callees, blast radius, tested?, wiring).\n- Locate / extract → `zest pith show|callers|callees|members|impact <sym>`.\n- **Never cite an unproven fact** → `zest pith verify exists|calls|writes …` (exit 1 = you are wrong).\n- Trust exit codes: 0 found · 1 not-found/refuted/dead · 2 usage.\n\ngrep/find are a fallback for literal-text search only. Full loop in [zest.md](zest.md).\n{}",
        MARK_START, MARK_END
    )
}

/// `zest install` — drop `zest.md` into the current directory and wire a pointer into the
/// project's agent-instruction file so any agent working here is steered to zest.
pub fn install() -> i32 {
    // 1. Write zest.md (overwrite: it's generated, always current).
    if let Err(e) = std::fs::write("zest.md", ZEST_MD) {
        eprintln!("zest install: cannot write zest.md: {}", e);
        return 1;
    }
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
                    println!("zest install: refreshed pointer in {}", path);
                    wired += 1;
                }
            }
            Ok(cur) => {
                let sep = if cur.ends_with('\n') { "\n" } else { "\n\n" };
                let new = format!("{}{}{}\n", cur, sep, block);
                if std::fs::write(path, new).is_ok() {
                    println!("zest install: added pointer to {}", path);
                    wired += 1;
                }
            }
            Err(_) => {
                // Create it fresh.
                let body = format!("# Agent instructions\n\n{}\n", block);
                if std::fs::write(path, body).is_ok() {
                    println!("zest install: created {} with a zest pointer", path);
                    wired += 1;
                }
            }
        }
    }

    println!("zest install: done — {} instruction file(s) wired. Agents here will use zest first.", wired);
    0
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
    local tools="magnus pith rind guide install completions man --help --version"
    local pith_cmds="brief show defs sig refs callers calls writes members bundle dispatch path impact grep symbols verify apply history cochange dead reachable"
    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$tools" -- "$cur") )
        return
    fi
    case "${COMP_WORDS[1]}" in
        pith) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "$pith_cmds" -- "$cur") ) ;;
        rind) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "why" -- "$cur") ) ;;
        completions) COMPREPLY=( $(compgen -W "bash zsh fish" -- "$cur") ) ;;
    esac
}
complete -F _zest zest
"#;

const ZSH: &str = r#"#compdef zest
# zest zsh completion.  Put in a dir on $fpath as _zest, or: eval "$(zest completions zsh)"
_zest() {
    local -a tools pith_cmds
    tools=(magnus pith rind guide install completions man)
    pith_cmds=(brief show defs sig refs callers calls writes members bundle dispatch path impact grep symbols verify apply history cochange dead reachable)
    if (( CURRENT == 2 )); then
        _describe -t tools 'zest tool or symbol' tools
        return
    fi
    case $words[2] in
        pith) (( CURRENT == 3 )) && _describe -t pith 'pith command' pith_cmds ;;
        rind) (( CURRENT == 3 )) && compadd why ;;
        completions) compadd bash zsh fish ;;
    esac
}
_zest "$@"
"#;

const FISH: &str = r#"# zest fish completion.  Save as ~/.config/fish/completions/zest.fish, or:
#   zest completions fish | source
complete -c zest -f
complete -c zest -n '__fish_use_subcommand' -a 'magnus pith rind guide install completions man' -d 'zest tool'
complete -c zest -n '__fish_seen_subcommand_from pith' -a 'brief show defs sig refs callers calls writes members bundle dispatch path impact grep symbols verify apply history cochange dead reachable' -d 'pith command'
complete -c zest -n '__fish_seen_subcommand_from rind' -a 'why' -d 'runtime state'
complete -c zest -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish' -d 'shell'
"#;
