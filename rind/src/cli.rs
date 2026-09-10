//! rind CLI entry point, exposed as a library function so the unified `zest`
//! multiplexer can dispatch `zest rind …` in-process, and the standalone `rind`
//! binary is a one-line shim over it.

use crate::{probe, render_json, render_text};

const HELP: &str = r#"rind — runtime probe for agents: why is a service/process dead or misbehaving?

USAGE
    rind why <name> [options]
    rind <name>              (shorthand for `why`)

WHAT IT DOES
    Resolves <name> against systemd (if present) then against running processes
    (/proc), and prints ONE deterministic verdict line — state + reason + key facts
    (pid, exit code, restarts, since) — plus a few recent journal error lines when the
    unit isn't healthy. No 500-line log dump, no LLM.

OPTIONS
    --lines N     recent journal error lines to show (default 5)
    --json        one JSON object instead of the text verdict
    -h, --help    this text

EXIT CODES
    0  running / healthy
    1  failed or inactive (a problem)
    2  not found (no such unit or process)

EXAMPLES
    rind why lemond            → lemond: FAILED — start limit hit (exit 1)  [restarts=5 …]
    rind why pipewire --json
    rind lemon-shell
"#;

/// Run rind with `args` (everything after the `rind` program/subcommand name).
/// Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        return if args.is_empty() { 2 } else { 0 };
    }
    // Every tool answers the same way: a bug report that names no version is a bug
    // report nobody can reproduce.
    if args[0] == "-V" || args[0] == "--version" || args[0] == "version" {
        println!("rind {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }

    let mut json = false;
    let mut lines = 5usize;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--lines" => {
                i += 1;
                lines = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(lines);
            }
            "-h" | "--help" => {
                print!("{}", HELP);
                return 0;
            }
            // `why` is the only verb; accept it or a bare name.
            "why" => {}
            other => positional.push(other.to_string()),
        }
        i += 1;
    }

    let name = match positional.first() {
        Some(n) => n.clone(),
        None => {
            eprintln!("rind: need a name. See --help.");
            return 2;
        }
    };

    let report = probe::gather(&name, lines);
    if json {
        println!("{}", render_json(&report));
    } else {
        println!("{}", render_text(&report, lines));
    }
    report.state.exit_code()
}
