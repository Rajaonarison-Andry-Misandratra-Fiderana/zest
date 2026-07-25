//! rind CLI — `rind why <service|process>` returns a one-line runtime verdict.

use rind::{probe, render_json, render_text};
use std::process::exit;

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        exit(if args.is_empty() { 2 } else { 0 });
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
                exit(0);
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
            exit(2);
        }
    };

    let report = probe::gather(&name, lines);
    if json {
        println!("{}", render_json(&report));
    } else {
        println!("{}", render_text(&report, lines));
    }
    exit(report.state.exit_code());
}
