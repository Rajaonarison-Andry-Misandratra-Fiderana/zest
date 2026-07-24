//! pith — token-cheap, AST-aware code search for AI agents.
//!
//! Design goal: let an agent ask many narrow, deterministic questions and get back
//! the minimum verifiable answer (one verbatim `path:line` per hit, hard-capped),
//! instead of one rich blob it must read and filter. The machine does the filtering;
//! the agent pays only for signal.

use pith::model::Opts;
use pith::query::Cmd;
use pith::{model, output, query, walk};
use rayon::prelude::*;
use std::path::Path;
use std::process::exit;
use std::sync::atomic::{AtomicUsize, Ordering};

const HELP: &str = r#"pith — AST-aware code search for agents (C-first, indexless)

USAGE
    pith <command> <name> [options]

COMMANDS
    defs   <name>        where a symbol is defined (fn, struct, enum, typedef, macro)
    sig    <name>        signature + doc-comment only — never the body
    refs   <name>        every reference to a symbol
    callers <fn>         call sites, each labelled with its enclosing function
    calls  <fn>          call sites (use --arg to filter by an argument)
    writes <name>        assignments / ++ / -- / inits that mutate a var or field
    members <struct>     fields of a struct/union, one line each
    grep   <pattern>     literal substring fallback, same output contract

OPTIONS
    --budget N           max hits emitted (default 60); overflow shown as "+N more"
    --more               lift the budget (10000) for an exhaustive sweep
    --context K          K lines of context around each hit (default 0 = one line)
    --arg <substr>       calls: only sites whose arguments contain <substr>
    --values             writes: distinct RHS lines with counts ("what is it set to")
    --count              print only the number of hits
    --since <ref>        only files changed since a git ref (review/verify scope)
    --path <substr>      restrict to paths containing <substr>
    --json               JSONL output (one object per line, trailing {"more":N})
    -h, --help           this text

CONTRACT
    One verbatim source line per hit. Results ranked + clustered by file. Truncation
    is always announced, never silent. Exit 0 = hits, 1 = no match, 2 = usage error.

EXAMPLES
    pith writes plane_slide_hidden
    pith calls wlr_scene_node_set_enabled --arg true
    pith sig resize
    pith callers ws_collapse
    pith refs isoverview --since HEAD~5 --json
"#;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        exit(if args.is_empty() { 2 } else { 0 });
    }

    let mut opts = Opts::default();
    let cmd_name = args[0].clone();
    let mut positional: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--budget" => {
                i += 1;
                opts.budget = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(opts.budget);
            }
            "--more" => opts.budget = 10_000,
            "--context" | "-C" => {
                i += 1;
                opts.context = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            "--arg" => {
                i += 1;
                opts.arg = args.get(i).cloned();
            }
            "--values" => opts.values = true,
            "--count" => opts.count = true,
            "--since" => {
                i += 1;
                opts.since = args.get(i).cloned();
            }
            "--path" => {
                i += 1;
                opts.path_glob = args.get(i).cloned();
            }
            "--json" => opts.json = true,
            "-h" | "--help" => {
                print!("{}", HELP);
                exit(0);
            }
            _ => positional.push(a.clone()),
        }
        i += 1;
    }

    let name = match positional.first() {
        Some(n) => n.clone(),
        None => {
            eprintln!("pith: '{}' needs an argument. See --help.", cmd_name);
            exit(2);
        }
    };

    let cmd = match cmd_name.as_str() {
        "defs" | "def" => Cmd::Defs(name),
        "sig" => Cmd::Sig(name),
        "refs" | "ref" => Cmd::Refs(name),
        "callers" => Cmd::Callers(name),
        "calls" | "call" => Cmd::Calls(name),
        "writes" | "write" => Cmd::Writes(name),
        "members" | "fields" => Cmd::Members(name),
        "grep" => Cmd::Grep(name),
        other => {
            eprintln!("pith: unknown command '{}'. See --help.", other);
            exit(2);
        }
    };

    let root = Path::new(".");
    let files = walk::collect(root, &opts);
    let n_files = files.len();

    // Compile the command's query ONCE, then parse + search every file in parallel.
    // Each worker thread reuses a single parser (thread-local inside search_file).
    let prep = query::prepare(cmd);
    let skipped = AtomicUsize::new(0);
    let hits: Vec<model::Hit> = files
        .par_iter()
        .flat_map(|p| {
            // Read as bytes + lossy-decode so a non-UTF-8 file is still searched
            // instead of silently dropped. Only a real IO error skips a file — and
            // that is counted + reported, so a "0 hits" result is trustworthy.
            let bytes = match std::fs::read(p) {
                Ok(b) => b,
                Err(_) => {
                    skipped.fetch_add(1, Ordering::Relaxed);
                    return Vec::new();
                }
            };
            let src = String::from_utf8_lossy(&bytes);
            let label = p.strip_prefix("./").unwrap_or(p).to_string_lossy().to_string();
            query::search_file(&label, &src, &prep, &opts)
        })
        .collect();

    let n_skipped = skipped.load(Ordering::Relaxed);
    if n_skipped > 0 {
        eprintln!("pith: warning: {} file(s) unreadable, skipped", n_skipped);
    }

    exit(output::emit(hits, &opts, n_files));
}
