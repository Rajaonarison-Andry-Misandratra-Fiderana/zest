//! grove CLI entry point, exposed as a library function so the `zest` multiplexer
//! dispatches `zest grove …` in-process; the standalone `grove` binary is a shim.

use pith::model::Opts;

const HELP: &str = r#"grove — the whole-repo tool: orient, document, prove the docs

USAGE
    grove map                    what IS this codebase — one ranked board
    grove doc   <symbol|path/>   every fact needed to document one symbol — or a
                                 whole module, when given a directory
    grove api   [path|name]      the public surface, ranked — what to document first
    grove stale [file.md …]      which docs the code moved on from (git dates, exit 0)
    grove check [file.md …]      do the docs still match the code? exit 1 = they lie

WHAT IT DOES
    magnus/pith/peel answer about ONE symbol. grove answers about the repo, and
    about the prose written around it. It generates nothing — no model, no
    invented text: it ranks, compresses and proves, and you do the writing.

    map    shape · the PROJECT (toolchains, and the build/test/run commands they
           declare) · entry points · module dependency graph (cycles flagged) · the
           load-bearing symbols · the heavy ones · what churns · what is dead ·
           and RISK: big AND widely reached AND covered by no test.
    doc    full signature, the WHOLE existing doc block, parameters, the state it
           writes and reads, callees, real call sites verbatim as usage examples,
           the tests that cover it, and the commit that last changed it.
    check  every backticked symbol in a markdown file must exist; every
           `path:line` citation must resolve; a doc block that names a parameter
           the signature no longer has has drifted.

OPTIONS
    --json           machine output
    --budget N       rows per section (default 60; sections cap well below it)
    --path <substr>  restrict the scan to paths containing this substring
    --since <rev>    only consider files changed since this git ref
    --api            check: also report exported symbols with no doc block
    --strict         check: also report backticked names that exist in the repo but
                     have no definition (config keys, build targets, flags)
    --history        check: ask git whether each missing name USED to exist — stale
                     prose (with the commit that removed it) vs never true
    -h, --help       this text

EXIT CODES
    0  answered / the docs check out
    1  nothing found / the docs lie
    2  usage

EXAMPLES
    grove map                          ← first thing to run in an unfamiliar repo
    grove map --json
    grove doc build_graph              ← gather the facts, then write the doc
    grove check README.md docs/*.md    ← prove what you wrote
    grove check --api                  ← what is public and undocumented
"#;

/// Run grove with `args` (everything after the tool name).
pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        return if args.is_empty() { 2 } else { 0 };
    }
    // Every tool answers the same way: a bug report that names no version is a bug
    // report nobody can reproduce.
    if args[0] == "-V" || args[0] == "--version" || args[0] == "version" {
        println!("grove {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }

    let mut opts = Opts::default();
    let mut api = false;
    let mut strict = false;
    let mut history = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--json" => opts.json = true,
            "--api" => api = true,
            "--strict" => strict = true,
            "--history" => history = true,
            "--budget" => {
                i += 1;
                opts.budget = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(opts.budget);
            }
            "--path" => {
                i += 1;
                opts.path_glob = args.get(i).cloned();
            }
            "--since" => {
                i += 1;
                opts.since = args.get(i).cloned();
            }
            "-h" | "--help" => {
                print!("{}", HELP);
                return 0;
            }
            _ => positional.push(a.to_string()),
        }
        i += 1;
    }

    let verb = match positional.first() {
        Some(v) => v.clone(),
        None => {
            eprintln!("grove: nothing to do — `grove map`, `grove doc <symbol>`, or `grove check [file.md …]`");
            return 2;
        }
    };
    let rest = &positional[1..];

    // One walk for every verb. `check` needs the code too — that is the whole point of
    // it: the markdown is checked AGAINST this file set.
    let pairs = pith::walk::collect_pairs(&pith::walk::project_root(), &opts);

    match verb.as_str() {
        "map" | "board" | "overview" => crate::map::run(&pairs, &opts),
        "doc" | "dossier" => match rest.first() {
            Some(sym) => crate::doc::run(&pairs, sym, &opts),
            None => {
                eprintln!("grove doc <symbol>  — name the symbol to document");
                2
            }
        },
        "stale" | "rot" => crate::stale::run(&pairs, rest, &opts),
        "api" | "surface" => crate::api::run(&pairs, rest, &opts),
        "check" | "verify" | "lint" => crate::check::run(&pairs, rest, &opts, api, strict, history),
        other => {
            eprintln!("grove: unknown command '{}' (map | doc | api | check | stale)", other);
            2
        }
    }
}
