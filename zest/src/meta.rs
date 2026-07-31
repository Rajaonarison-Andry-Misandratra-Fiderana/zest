//! zest meta-commands: shell completions, `zest install` (drop an AI brief into the
//! project and wire it into the agent-instruction file), and `zest man`. All content is
//! baked into the binary — a single source of truth that travels with the tool.

use std::path::Path;

/// The AI brief `zest install` drops into a project — tight, imperative, intuitive.
pub const ZEST_MD: &str = r#"# Using zest in this project

**zest is installed. Reach for it BEFORE grep / find / Read for any structural code
question.** It is a deterministic local CLI (C, C++, Rust, JS, TS/TSX, PHP) — exact AST
+ git, no LLM, no index, sub-0.2s, real exit codes. One binary, three tools.

## Rule: same question → ONE tool

- **FIRST LOOK on any symbol or bug → `zest <symbol>`** (identical to `zest magnus
  <symbol>`). ONE call is the whole decision board: signature + doc, callees, callers,
  blast radius, tested?, callback wiring, last change, runtime state — plus **DECIDE
  hints** that turn each fact into the next action. Read the board, decide, act.
- **Locate / extract → `zest pith <cmd>`**: `brief` (one-call dossier) · `show <sym>`
  (verbatim body — kills a Read) · `calls` · `callers` · `writes` · `dispatch`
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
"#;

/// The pointer block written into CLAUDE.md / AGENTS.md, fenced by markers so it can be
/// detected (idempotent) and updated in place.
const MARK_START: &str = "<!-- zest:start -->";
const MARK_END: &str = "<!-- zest:end -->";
fn pointer_block() -> String {
    format!(
        "{}\n**Code navigation — use `zest` first.** This project ships [zest.md](zest.md): before grep/find/Read for any structural question, use zest. FIRST LOOK on any symbol: `zest <symbol>`. Prove claims: `zest pith verify …`. See zest.md for the loop.\n{}",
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
    let candidates = ["CLAUDE.md", "AGENTS.md", ".cursorrules", ".github/copilot-instructions.md"];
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
