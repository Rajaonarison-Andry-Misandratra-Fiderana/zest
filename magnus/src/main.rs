//! magnus CLI — `magnus <name>` prints the decision board for a symbol (or service):
//! the aggregated facts from pith + rind, plus the DECIDE hints that turn facts into
//! the next move. One read, then act.

use magnus::{gather, render, render_json};
use std::process::exit;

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

REQUIRES
    `pith` and `rind` on PATH.

EXAMPLE
    magnus ws_collapse
    magnus lemond          (a service → runtime state leads the board)
"#;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        exit(if args.is_empty() { 2 } else { 0 });
    }

    let mut with_runtime = true;
    let mut json = false;
    let mut name = None;
    for a in &args {
        match a.as_str() {
            "--no-runtime" => with_runtime = false,
            "--json" => json = true,
            "-h" | "--help" => {
                print!("{}", HELP);
                exit(0);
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
            exit(2);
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
    exit(if found { 0 } else { 1 });
}
