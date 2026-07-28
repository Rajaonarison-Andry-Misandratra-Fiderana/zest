//! pith — token-cheap, AST-aware code search for AI agents.
//!
//! Design goal: let an agent ask many narrow, deterministic questions and get back
//! the minimum verifiable answer (one verbatim `path:line` per hit, hard-capped),
//! instead of one rich blob it must read and filter. The machine does the filtering;
//! the agent pays only for signal.

use pith::lang::Lang;
use pith::model::Opts;
use pith::query::Cmd;
use pith::{model, output, query, verbs, walk};
use rayon::prelude::*;
use std::path::Path;
use std::process::exit;
use std::sync::atomic::{AtomicUsize, Ordering};

const HELP: &str = r#"pith — AST-aware code search for agents (indexless)

LANGUAGES
    C/C++ (.c .h .cc .cpp .hpp …), JavaScript (.js .jsx .mjs .cjs),
    TypeScript (.ts .tsx .mts), PHP (.php .phtml). Language picked per file.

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
    show   <name>        the verbatim, line-numbered body of a symbol (kills a Read)
    bundle "A B C"       show several symbols in one pass (codegraph-style bundle)
    dispatch <fn>        sites where fn is used as a VALUE (callback wiring, ops tables)
    path   <from> <to>   shortest direct-call chain from one function to another
    impact <fn>          every function that transitively reaches fn + test coverage
    grep   <pattern>     literal substring fallback, same output contract

  SUBSTRATE VERBS (deterministic ground-truth, for agents)
    brief  <sym>                 ONE-CALL dossier: sig+doc, calls, callers, blast radius
                                 + test coverage — decide in one look, not five queries
    symbols <substr>             every defined symbol whose name contains <substr>
                                 (fns, types, macros, struct fields, enum constants)
    verify exists <sym>          is the symbol defined? (catch a hallucinated symbol)
    verify calls <a> <b>         does a directly call b?
    verify writes <sym>          is the symbol ever mutated?
    verify cite <path:line> <s>  does that line really contain <s>? (citation check)
    apply  <sym> --body-file F   replace the symbol's body (AST-located), then --check
    history <sym>                commits that changed the symbol's own lines (git -L)
    dead                         functions unreachable from main/callbacks/tests (source-level)
    reachable <fn>               is fn reachable from an entry point? (exit 1 if dead)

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
    --body-file F        apply: file with the replacement body (or pipe on stdin)
    --check "cmd"        apply: run cmd after the edit; roll back on non-zero exit
    --dry-run            apply: print the change, don't write
    --decl               apply: replace the whole definition, not just the body
    --root <name>        dead/reachable: extra entry-point root (repeatable)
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
    // Restore default SIGPIPE so `pith … | head` (or any early-closing pipe) exits
    // quietly like a normal Unix tool instead of panicking on a broken-pipe write.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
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
            "--body-file" => {
                i += 1;
                opts.body_file = args.get(i).cloned();
            }
            "--check" => {
                i += 1;
                opts.check = args.get(i).cloned();
            }
            "--dry-run" => opts.dry_run = true,
            "--decl" => opts.use_decl = true,
            "--root" => {
                i += 1;
                if let Some(r) = args.get(i) {
                    opts.roots.push(r.clone());
                }
            }
            "-h" | "--help" => {
                print!("{}", HELP);
                exit(0);
            }
            _ => positional.push(a.clone()),
        }
        i += 1;
    }

    // Graph commands (transitive) take their own path: build the call graph once,
    // then traverse. Handled before the per-file hit commands.
    if cmd_name == "path" || cmd_name == "impact" {
        exit(run_graph(&cmd_name, &positional, &opts));
    }

    // Substrate verbs — they operate on the whole file set + the AST engine.
    if matches!(cmd_name.as_str(), "verify" | "apply" | "history" | "brief" | "dead" | "reachable" | "symbols" | "sym") {
        let pairs = walk::collect_pairs(Path::new("."), &opts);
        let code = match cmd_name.as_str() {
            "symbols" | "sym" => match positional.first() {
                Some(sub) => verbs::run_symbols(&pairs, sub, &opts),
                None => {
                    eprintln!("pith symbols <substr>");
                    2
                }
            },
            "dead" => verbs::run_dead(&pairs, &opts),
            "reachable" => match positional.first() {
                Some(sym) => verbs::run_reachable(&pairs, sym, &opts),
                None => {
                    eprintln!("pith reachable <function>");
                    2
                }
            },
            "brief" => match positional.first() {
                Some(sym) => verbs::run_brief(&pairs, sym, &opts),
                None => {
                    eprintln!("pith brief <symbol>");
                    2
                }
            },
            "verify" => verbs::run_verify(&pairs, &positional, &opts),
            "apply" => match positional.first() {
                Some(sym) => verbs::run_apply(&pairs, sym, &opts),
                None => {
                    eprintln!("pith apply <symbol> --body-file F [--decl] [--path P] [--check \"cmd\"] [--dry-run]");
                    2
                }
            },
            "history" => match positional.first() {
                Some(sym) => verbs::run_history(&pairs, sym, &opts),
                None => {
                    eprintln!("pith history <symbol>");
                    2
                }
            },
            _ => unreachable!(),
        };
        exit(code);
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
        "show" | "src" => Cmd::Show(name),
        "dispatch" => Cmd::Dispatch(name),
        "grep" => Cmd::Grep(name),
        // bundle: one quoted "A B C" or several args → show each in a single pass.
        "bundle" => {
            let mut names: Vec<String> =
                positional.iter().flat_map(|s| s.split_whitespace().map(String::from)).collect();
            if names.is_empty() {
                names.push(name);
            }
            Cmd::Bundle(names)
        }
        "path" | "impact" => {
            // graph commands are handled separately below
            unreachable!()
        }
        other => {
            eprintln!("pith: unknown command '{}'. See --help.", other);
            exit(2);
        }
    };

    let root = Path::new(".");
    let files = walk::collect(root, &opts);
    let n_files = files.len();

    // Compile the command's query ONCE, for the languages actually present. Each worker
    // thread reuses a parser per language (thread-local inside search_file).
    let present: Vec<Lang> = {
        let mut s: Vec<Lang> = files.iter().filter_map(|p| Lang::from_path(p)).collect();
        s.sort_by_key(|l| *l as u8);
        s.dedup();
        s
    };
    let prep = query::prepare_for(cmd, &present);
    let skipped = AtomicUsize::new(0);
    let hits: Vec<model::Hit> = files
        .par_iter()
        .flat_map(|p| {
            // Read as bytes + lossy-decode so a non-UTF-8 file is still searched
            // instead of silently dropped. Only a real IO error skips a file — and
            // that is counted + reported, so a "0 hits" result is trustworthy.
            let lang = match Lang::from_path(p) {
                Some(l) => l,
                None => return Vec::new(),
            };
            let bytes = match std::fs::read(p) {
                Ok(b) => b,
                Err(_) => {
                    skipped.fetch_add(1, Ordering::Relaxed);
                    return Vec::new();
                }
            };
            // Skip generated/vendored monsters (see walk::MAX_FILE_BYTES).
            if bytes.len() > walk::MAX_FILE_BYTES {
                return Vec::new();
            }
            let src = String::from_utf8_lossy(&bytes);
            let label = p.strip_prefix("./").unwrap_or(p).to_string_lossy().to_string();
            query::search_file(&label, &src, lang, &prep, &opts)
        })
        .collect();

    let n_skipped = skipped.load(Ordering::Relaxed);
    if n_skipped > 0 {
        eprintln!("pith: warning: {} file(s) unreadable, skipped", n_skipped);
    }

    exit(output::emit(hits, &opts, n_files));
}

/// `path A B` (call chain A→B) and `impact F` (who transitively reaches F). Both build
/// the whole-project direct-call graph once, then traverse it.
fn run_graph(cmd: &str, positional: &[String], opts: &model::Opts) -> i32 {
    // collect_pairs applies the size cap (skips generated/vendored monsters).
    let pairs = walk::collect_pairs(Path::new("."), opts);
    let g = query::build_graph(&pairs);

    if cmd == "path" {
        if positional.len() < 2 {
            eprintln!("pith: path needs two symbols:  pith path <from> <to>");
            return 2;
        }
        let (a, b) = (&positional[0], &positional[1]);
        match g.path(a, b) {
            Some(chain) => {
                for (i, (name, site)) in chain.iter().enumerate() {
                    match site {
                        None => println!("{}", name),
                        Some((f, l)) => println!("  → {:<28} ({}:{})", name, f, l),
                    }
                    let _ = i;
                }
                0
            }
            None => {
                eprintln!("pith: no direct-call path {} → {} (indirect dispatch not traversed; try `pith dispatch`)", a, b);
                1
            }
        }
    } else {
        // impact
        let f = &positional[0];
        let (callers, covered) = g.impact(f);
        if callers.is_empty() {
            eprintln!("pith: no callers reach {} (uncalled, or only via indirect dispatch)", f);
            return 1;
        }
        let maxd = callers.iter().map(|(_, d)| *d).max().unwrap_or(0);
        let cov = if covered { "covered by a test" } else { "NO covering test found" };
        println!("impact of {} — {} functions reach it (max depth {}); {}", f, callers.len(), maxd, cov);
        for (name, d) in callers.iter().take(opts.budget) {
            let site = g
                .def_site(name)
                .map(|(p, l)| format!("{}:{}", p, l))
                .unwrap_or_default();
            println!("  {}  {:<28} {}", d, name, site);
        }
        if callers.len() > opts.budget {
            println!("… +{} more (raise --budget)", callers.len() - opts.budget);
        }
        0
    }
}
