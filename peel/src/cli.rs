//! peel CLI entry point, exposed as a library function so the `zest` multiplexer
//! dispatches `zest peel …` in-process; the standalone `peel` binary is a shim.

use crate::verbs::{self, Opts};

const HELP: &str = r#"peel — regression finder for agents: WHICH commit broke it, and WHEN

USAGE
    peel when     <symbol>              when was this symbol last changed, and by what
    peel blame    <symbol>              who owns its lines today, most lines first
    peel suspects <symbol> [--since R]  rank recent commits by blame-worthiness (no test run)
    peel regress  --test '<cmd>' […]    find the first bad commit, driverless

WHAT IT DOES
    git, read at the SYMBOL level. A file's history is noise; the lines of the
    function you are chasing are the signal. `suspects` ranks without running
    anything (seconds); `regress` proves it by bisecting, finds its own known-good
    commit by doubling back, always restores the tree, and prints the hunks the
    culprit landed inside the symbol.

OPTIONS
    --json           machine output (one object)
    --limit N        rows to print (default 10)
    --since <rev>    suspects: only consider commits after this rev/date
    --good <rev>     regress: known-good commit (default: found automatically)
    --bad  <rev>     regress: known-bad commit (default HEAD)
    --test '<cmd>'   regress: exit 0 = good, non-zero = bad. REQUIRED.
    --symbol <sym>   regress: show the culprit's hunks that land in this symbol
    --max-steps N    regress: how far to double back looking for good (default 12)
    -h, --help       this text

EXIT CODES
    0  found (a commit, an owner, a suspect)
    1  nothing found / the test already passes / inconclusive bisect
    2  usage, not a git repo, or refused (dirty tree)

EXAMPLES
    peel when clip_popup_open
    peel suspects clip_popup_open --since v1.2
    peel regress --test 'ninja -C build && ./build/tests --filter clip' --symbol clip_popup_open
    peel blame dt_task_toggle --json
"#;

/// Run peel with `args` (everything after the program/subcommand name).
pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        return if args.is_empty() { 2 } else { 0 };
    }
    // Every tool answers the same way: a bug report that names no version is a bug
    // report nobody can reproduce.
    if args[0] == "-V" || args[0] == "--version" || args[0] == "version" {
        println!("peel {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let mut o = Opts::default();
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = |i: &mut usize| -> Option<String> {
            *i += 1;
            args.get(*i).cloned()
        };
        match a {
            "--json" => o.json = true,
            "-h" | "--help" => {
                print!("{}", HELP);
                return 0;
            }
            "--limit" | "-n" => o.limit = next(&mut i).and_then(|v| v.parse().ok()).unwrap_or(o.limit),
            "--since" => o.since = next(&mut i),
            "--good" => o.good = next(&mut i),
            "--bad" => o.bad = next(&mut i),
            "--test" => o.test = next(&mut i),
            "--symbol" | "--sym" => o.symbol = next(&mut i),
            "--max-steps" => {
                o.max_steps = next(&mut i).and_then(|v| v.parse().ok()).unwrap_or(o.max_steps)
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }

    let (verb, rest): (&str, &[String]) = match positional.split_first() {
        Some((v, r)) => (v.as_str(), r),
        None => {
            print!("{}", HELP);
            return 2;
        }
    };
    let arg = rest.first().map(|s| s.as_str());
    match verb {
        "when" | "changed" => match arg {
            Some(s) => verbs::when(s, &o),
            None => usage("peel when <symbol>"),
        },
        "blame" | "owns" => match arg {
            Some(s) => verbs::blame(s, &o),
            None => usage("peel blame <symbol>"),
        },
        "suspects" | "suspect" | "rank" => match arg {
            Some(s) => verbs::suspects(s, &o),
            None => usage("peel suspects <symbol> [--since <rev>]"),
        },
        "regress" | "bisect" | "find" => {
            // `peel regress <symbol> --test …` is the same as passing --symbol.
            if o.symbol.is_none() {
                o.symbol = arg.map(|s| s.to_string());
            }
            verbs::regress(&o)
        }
        // A bare symbol is the common case: rank its suspects.
        other => verbs::suspects(other, &o),
    }
}

fn usage(msg: &str) -> i32 {
    eprintln!("{}", msg);
    2
}
