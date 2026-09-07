//! zest — one command over the five agent tools.
//!
//! `zest <tool> [args…]` dispatches in-process to `magnus`, `pith`, `rind`, `peel` or
//! `grove`, so a single binary on PATH covers the whole loop:
//!
//!     zest grove map           ← NEW REPO: what IS this codebase, one board
//!     zest magnus <symbol>     ← FIRST LOOK: decision board (pith + rind)
//!     zest pith <cmd> …        locate · extract · prove · edit
//!     zest rind why <service>  runtime state in one line
//!     zest peel suspects <sym> WHEN it broke + which commit did it
//!     zest grove doc <sym>     facts to document it · `grove check` proves the prose
//!
//! Everything after the tool name is forwarded verbatim to that tool's own CLI, so
//! `zest pith brief foo --json` behaves exactly like the standalone `pith brief foo
//! --json`. All five tools are linked in as libraries, so there is one binary and no
//! subprocess hop between them.
//!
//! First-word ergonomics: if the first argument isn't a known tool (`magnus`/`pith`/
//! `rind`/`peel`/`grove`/`guide`), it's taken as a symbol and routed to magnus — so `zest ws_collapse`
//! is the FIRST LOOK, the shortest possible thing to type.

mod meta;

use std::process::exit;

const HELP: &str = r#"zest — one command over the five agent tools (grove · magnus · pith · rind · peel)

USAGE
    zest <tool> [args…]
    zest <tool> --help        help for a specific tool

TOOLS
    <symbol>                  SHORTCUT: `zest <symbol>` == `zest magnus <symbol>`.
                              The FIRST LOOK — just name the thing you're chasing.
    grove  <cmd>              the WHOLE REPO, not one symbol: map · doc · api · stale ·
                              check. `grove map` in an unfamiliar repo · `grove doc
                              <sym|path/>` gathers the facts to document it · `grove api`
                              ranks the public surface · `grove stale` says which docs
                              the code moved on from · `grove check <f.md>` proves the
                              prose (exit 1 = the docs lie).
    magnus <symbol>           decision board — one mind-map (pith + rind) + DECIDE
                              hints. Read the board, decide, act.
    pith   <cmd> <name>       locate · extract · prove · edit (11 languages, `zest pith -h`)
                              brief · writes · calls · callers · dispatch · show ·
                              path · impact · verify · apply · history · grep · …
    rind   why <service>      runtime state (systemd / /proc) in one deterministic line
    peel   <cmd> <symbol>     WHEN did it break — regression finder over git, read at
                              the symbol level: when · blame · suspects · regress
    guide                     print the copy-paste agent brief (how to drive zest)
    install                   drop zest.md into this project + wire it into CLAUDE.md /
                              AGENTS.md, so any agent here uses zest first
    completions <shell>       print a completion script (bash · zsh · fish)
    man                       show the manual page

OPTIONS
    -h, --help, version       this text / the zest version

EXAMPLES
    zest grove map            ← landing in a repo you don't know
    zest ws_collapse          ← the shortcut: straight to the board
    zest magnus ws_collapse
    zest grove doc resize     ← then write the doc, then `zest grove check <f.md>`
    zest grove api            ← what is public and still undocumented
    zest pith brief resize
    zest pith verify calls a b
    zest rind why lemond
    zest peel suspects clip_popup_open     ← who probably broke it (no test run)
    zest peel regress --test './run-tests' --symbol clip_popup_open
    zest install              ← teach this project's agents to use zest
"#;

/// The agent usage brief, baked into the binary so it travels with the tool: an agent
/// dropped into any repo runs `zest guide` and learns the whole loop, no docs to fetch.
const GUIDE: &str = include_str!("../../USAGE.md");

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw[0] == "-h" || raw[0] == "--help" || raw[0] == "help" {
        print!("{}", HELP);
        exit(if raw.is_empty() { 2 } else { 0 });
    }
    if raw[0] == "--version" || raw[0] == "version" || raw[0] == "-V" {
        println!("zest {}", env!("CARGO_PKG_VERSION"));
        exit(0);
    }
    if raw[0] == "guide" || raw[0] == "onboard" || raw[0] == "brief-me" {
        print!("{}", GUIDE);
        exit(0);
    }

    let tool = raw[0].as_str();
    let rest = &raw[1..];
    let code = match tool {
        "magnus" => magnus::cli::run(rest),
        "pith" => pith::cli::run(rest),
        "rind" => rind::cli::run(rest),
        "peel" => peel::cli::run(rest),
        "grove" => grove::cli::run(rest),
        "install" => meta::install(),
        "completions" | "completion" => meta::completions(rest.first().map(|s| s.as_str())),
        "man" => meta::man(),
        // Not a known tool → treat the whole invocation as a magnus symbol lookup, so
        // `zest <symbol>` is the one-word FIRST LOOK. (`zest pith …` etc. still dispatch.)
        _ => magnus::cli::run(&raw),
    };
    exit(code);
}
