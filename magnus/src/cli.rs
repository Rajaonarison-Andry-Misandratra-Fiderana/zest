//! magnus CLI entry point, exposed as a library function so the unified `zest`
//! multiplexer can dispatch `zest magnus …` in-process, and the standalone `magnus`
//! binary is a one-line shim over it.

use crate::{gather, render, render_json};

const HELP: &str = r#"magnus — decision board for agents: one mind-map from pith + rind, with DECIDE hints.

USAGE
    magnus <name> [options]

WHAT IT DOES
    Aggregates, in one shot: pith brief (sig, calls, callers, blast radius, tests),
    pith history (last change), pith dispatch (callback wiring), and rind (runtime
    state). Then derives DECIDE hints — rules that connect those facts to the next
    action (fix runtime first / high-blast use apply --check / no test → verify /
    wired as callback → callers incomplete / recently changed → suspect that commit).
    The point: stop re-analysing, connect and decide in one read.

OPTIONS
    --no-runtime   skip the rind probe (code only)
    --json         emit the facts + DECIDE hints as one JSON object
    -h, --help     this text

EXAMPLE
    magnus ws_collapse
    magnus lemond          (a service → runtime state leads the board)
"#;

/// Run magnus with `args` (everything after the `magnus` program/subcommand name).
/// Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        return if args.is_empty() { 2 } else { 0 };
    }
    // Every tool answers the same way: a bug report that names no version is a bug
    // report nobody can reproduce.
    if args[0] == "-V" || args[0] == "--version" || args[0] == "version" {
        println!("magnus {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }

    let mut with_runtime = true;
    let mut json = false;
    let mut name = None;
    for a in args {
        match a.as_str() {
            "--no-runtime" => with_runtime = false,
            "--json" => json = true,
            "-h" | "--help" => {
                print!("{}", HELP);
                return 0;
            }
            other => {
                name.get_or_insert(other.to_string());
            }
        };
    }

    let name = match name {
        Some(n) => n,
        None => {
            eprintln!("magnus: need a name. See --help.");
            return 2;
        }
    };

    let facts = gather::gather(&name, with_runtime);
    if json {
        println!("{}", render_json(&facts));
    } else {
        print!("{}", render(&facts));
    }
    // exit 1 ONLY when the target is nowhere to be found by ANY source — no symbol, no
    // near-miss, no literal text, no runtime. (A real field / config-key / homonym is a
    // 0, not an accusation of hallucination.)
    let found = facts.exists_in_code() || facts.runtime_found || !facts.related.is_empty() || facts.grep_hits > 0;
    if found { 0 } else { 1 }
}
