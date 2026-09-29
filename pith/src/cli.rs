//! pith CLI entry point, exposed as a library function so the unified `zest`
//! multiplexer can dispatch `zest pith …` in-process, and the standalone `pith`
//! binary is a one-line shim over it. Returns a process exit code instead of
//! calling `exit()`, so the caller owns the process.

use crate::lang::Lang;
use crate::model::Opts;
use crate::query::Cmd;
use crate::{model, output, query, read, review, verbs, walk};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const HELP: &str = r#"pith — AST-aware code search for agents (indexless)

LANGUAGES
    C (.c .h), C++ (.cc .cpp .cxx .hpp .hh …), Rust (.rs),
    JavaScript (.js .jsx .mjs .cjs), TypeScript (.ts .tsx .mts),
    PHP (.php .phtml), Python (.py .pyi), Go (.go), Java (.java),
    Ruby (.rb .rake .gemspec), C# (.cs). Language picked per file.

USAGE
    pith <command> <name> [options]

COMMANDS
    defs   <name>        where a symbol is defined (fn, struct, enum, typedef, macro)
    sig    <name>        signature + doc-comment only — never the body
    refs   <name>        every reference to a symbol
    callers <fn>         call sites, each labelled with its enclosing function;
                         also folds in indirect reach (callback/ops-table wiring)
    calls  <fn>          call SITES of fn — where fn is invoked (use --arg to filter)
    callees <fn>         functions fn ITSELF calls (the complement of `calls`)
    writes <name>        assignments / ++ / -- / inits that mutate a var or field
    reads  <name>        references that are NOT mutations — who CONSUMES this state
    members <struct>     fields of a struct/union, one line each
    show   <name>        the verbatim, line-numbered body of a symbol (kills a Read)
    read   <file>[:A-B]  the file's own bytes, line-numbered — whole file or one range
    outline <file|dir>   the skeleton: every definition, its span, its signature
    files  [<substr>]    every source file the walk sees, with size and language — the
                         cheap index, and the way to check what is in scope at all
    at     <file>:<line> which symbol owns this line? (compiler error / traceback →
                         symbol; takes several sites at once, so a whole trace is 1 call.
                         `at -` scrapes the sites out of a panic/traceback on stdin)
    ctx    <sym>         EVERYTHING needed to change it, in one call: the body, the
                         signature+doc of every helper it calls, every caller, blast
    bundle "A B C"       show several symbols in one pass (codegraph-style bundle)
    dispatch <fn>        sites where fn is used as a VALUE (callback wiring, ops tables)
    path   <from> <to>   shortest direct-call chain from one function to another
    impact <fn>          every function that transitively reaches fn + test coverage
    grep   <pattern>     literal substring fallback, same output contract
                         (add --regex for alternation a|b|c, char classes, anchors)

  SUBSTRATE VERBS (deterministic ground-truth, for agents)
    brief  <sym>                 ONE-CALL dossier: sig+doc, calls, callers, blast radius
                                 + test coverage — decide in one look, not five queries
    expand <macro|expr>          resolve object-like #defines transitively + eval the
                                 integer math: `expand 'TH_BAR_H + TH_GAP*2'` → a number
    trace  <path-substr>         writers vs readers of a file path, across repos — the
                                 cross-process link a single-repo call graph can't see;
                                 add --root DIR (repeatable) for the other binary's repo
    symbols <substr>             every defined symbol whose name contains <substr>
                                 (fns, types, macros, struct fields, enum constants)
    verify exists <sym>          is the symbol defined? (catch a hallucinated symbol)
    verify calls <a> <b>         does a directly call b?
    verify writes <sym>          is the symbol ever mutated?
    verify cite <path:line> <s>  does that line really contain <s>? (citation check)
    apply  <sym> --body-file F   replace ONE symbol's body (AST-located), then --check
    edit   --plan F              land a WHOLE change atomically: body/decl/insert/
                                 delete/rename across any number of symbols and files,
                                 one --check, every file rolled back if it fails
    history <sym>                commits that changed the symbol's own lines (git -L)
    cochange <file|sym>          files that historically change WITH it (git coupling)
    changed [--since REF]        which SYMBOLS this change touches (default: uncommitted),
                                 each with its blast radius and test coverage
    tests  <sym>                 WHICH tests exercise the symbol — a name you can run,
                                 not just "covered: yes"
    big                          longest function bodies, ranked, each with its caller
                                 count — "what is long here, and who would it break"
    dead                         functions unreachable from main/exports/callbacks/tests (source-level)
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
    --regex, -E          grep: treat <pattern> as a regex (default is literal)
    --here               search from the CURRENT directory, not the project root
                         (default: the git top-level, so an answer from a subdirectory
                         is not silently missing the rest of the repo)
    --body-file F        apply: file with the replacement body (or pipe on stdin)
    --plan F             edit: file with the edit plan ("-" or omitted = stdin)
    --check "cmd"        apply/edit: run cmd after the edit; roll back on non-zero exit
    --dry-run            apply/edit: print the change, don't write
    --fmt                edit: format every touched file (rustfmt, gofmt, ruff/black,
                         prettier, clang-format when .clang-format exists) before --check
    --decl               apply: replace the whole definition, not just the body
    --root <name>        dead/reachable: extra entry-point root (repeatable)
    -h, --help           this text
    -V, --version        the version, so a bug report can name it

CONTRACT
    One verbatim source line per hit. Results ranked + clustered by file. Truncation
    is always announced, never silent. Exit 0 = hits, 1 = no match, 2 = usage error.

EDIT PLAN (for `edit`)
    One op per line; `#` comments and blank lines ignored. Ops that carry new source
    take a `<<<` … `>>>` block, so the code goes in verbatim — nothing to escape.
    Add `--path <substr>` to any op to disambiguate a name defined more than once.

        body   <sym>          replace the body, braces included — a block that
                              writes only the statements is wrapped for you
        decl   <sym>          replace the whole definition, signature included
        insert <sym>          splice new code in after that definition
        delete <sym>          remove the whole definition (its doc block goes with it)
        move   <sym> <path>   take the definition out of its file and put it at the end
                              of another (created if it does not exist) — the body comes
                              from the TREE, never retyped
        rename <old> <new>    rewrite every AST occurrence — strings and comments
                              are left alone, which is why this is not `sed`

    …and four ops addressed by PATH, not by symbol, so one transaction can also land the
    things an AST cannot name — a new module, an import line, a config file:

        create  <path>        write a NEW file (refuses to clobber an existing one)
        prepend <path>        splice at the top — where a `use` / `import` goes
        append  <path>        splice at the end
        lines   <path>:A-B    replace lines A..B verbatim (the escape hatch: a match
                              arm, a table entry, a YAML key — any file, parsed or not).
                              Add `--expect <text>` to anchor it: the edit is refused
                              unless line A still contains that text, which is what
                              stops a stale line number from landing somewhere else

    A rolled-back `create` deletes the file and the directories it had to make, so a
    failed plan leaves nothing behind at all.

    Every op is resolved to a byte range BEFORE anything is written: an unknown or
    ambiguous name aborts the plan with nothing touched. Every spliced file is then
    re-parsed, and a plan that would ADD a syntax error is refused with the tree still
    untouched — so an unbalanced brace never reaches disk, `--check` or no `--check`.
    Then all files are written, `--check` runs ONCE, and a failure restores every one.

        $ cat plan.txt
        body add
        <<<
        {
            return a + b;
        }
        >>>
        insert add
        <<<
        int sub(int a, int b) { return a - b; }
        >>>
        rename add plus
        delete dead_helper

        $ pith edit --plan plan.txt --check "make -s test"
        applied + verified: 5 edit(s) across 2 file(s) (check `make -s test` passed)

EXAMPLES
    pith at src/vm.rs:412               # the panic says :412 — which function is that?
    cargo test 2>&1 | pith at -         # every frame of the failure, named
    pith outline src/vm.rs              # 2000 lines → 40 definitions
    pith read src/vm.rs:400-460         # the bytes, no AST in the way
    pith changed --since main           # what did this branch touch, and is it tested?
    pith edit --plan plan.txt --check "cargo test"
    pith writes plane_slide_hidden
    pith calls wlr_scene_node_set_enabled --arg true
    pith sig resize
    pith callers ws_collapse
    pith refs isoverview --since HEAD~5 --json
"#;

/// Run pith with `args` (everything after the `pith` program/subcommand name).
/// Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    crate::restore_sigpipe();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", HELP);
        return if args.is_empty() { 2 } else { 0 };
    }
    if args[0] == "-V" || args[0] == "--version" || args[0] == "version" {
        println!("pith {}", env!("CARGO_PKG_VERSION"));
        return 0;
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
            "--regex" | "-E" => opts.regex = true,
            "--here" => opts.here = true,
            "-V" | "--version" => {
                println!("pith {}", env!("CARGO_PKG_VERSION"));
                return 0;
            }
            "--plan" => {
                i += 1;
                opts.plan = args.get(i).cloned();
            }
            "--body-file" => {
                i += 1;
                opts.body_file = args.get(i).cloned();
            }
            "--check" => {
                i += 1;
                opts.check = args.get(i).cloned();
            }
            "--dry-run" => opts.dry_run = true,
            "--fmt" => opts.fmt = true,
            "--decl" => opts.use_decl = true,
            "--root" => {
                i += 1;
                if let Some(r) = args.get(i) {
                    opts.roots.push(r.clone());
                }
            }
            "-h" | "--help" => {
                print!("{}", HELP);
                return 0;
            }
            _ => positional.push(a.clone()),
        }
        i += 1;
    }

    // Read verbs — they parse only the files named, never the repo. A traceback with
    // eight frames costs eight small parses, not eight repo-wide sweeps, which is what
    // makes `at` cheap enough to reach for on every compiler error.
    if matches!(cmd_name.as_str(), "read" | "cat" | "outline" | "skeleton" | "at" | "where") {
        if positional.is_empty() {
            eprintln!(
                "pith {}: {}",
                cmd_name,
                match cmd_name.as_str() {
                    "read" | "cat" => "needs a file:  pith read <file>[:A-B] …",
                    "outline" | "skeleton" => "needs a file or directory:  pith outline <file|dir> …",
                    _ => "needs a site:  pith at <file>:<line> …",
                }
            );
            return 2;
        }
        return match cmd_name.as_str() {
            "read" | "cat" => read::run_read(&positional, &opts),
            "outline" | "skeleton" => read::run_outline(&positional, &opts),
            _ => read::run_at(&positional, &opts),
        };
    }

    // Graph commands (transitive) take their own path: build the call graph once,
    // then traverse. Handled before the per-file hit commands.
    if cmd_name == "path" || cmd_name == "impact" || cmd_name == "callees" {
        return run_graph(&cmd_name, &positional, &opts);
    }

    // Substrate verbs — they operate on the whole file set + the AST engine.
    if matches!(cmd_name.as_str(), "verify" | "apply" | "edit" | "history" | "brief" | "dead" | "reachable" | "symbols" | "sym" | "cochange" | "coupled" | "expand" | "trace" | "big" | "long" | "changed" | "diff" | "tests" | "covers" | "ctx" | "context" | "files" | "ls") {
        let pairs = walk::collect_pairs(&walk::root(&opts), &opts);
        let code = match cmd_name.as_str() {
            "symbols" | "sym" => match positional.first() {
                Some(sub) => verbs::run_symbols(&pairs, sub, &opts),
                None => {
                    eprintln!("pith symbols <substr>");
                    2
                }
            },
            "ctx" | "context" => match positional.first() {
                Some(sym) => read::run_ctx(&pairs, sym, &opts),
                None => {
                    eprintln!("pith ctx <symbol>");
                    2
                }
            },
            "files" | "ls" => read::run_files(&pairs, positional.first().map(|s| s.as_str()), &opts),
            "changed" | "diff" => review::run_changed(&pairs, &opts),
            "tests" | "covers" => match positional.first() {
                Some(sym) => review::run_tests(&pairs, sym, &opts),
                None => {
                    eprintln!("pith tests <symbol>");
                    2
                }
            },
            "dead" => verbs::run_dead(&pairs, &opts),
            "big" | "long" => verbs::run_big(&pairs, &opts),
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
            "expand" => {
                if positional.is_empty() {
                    eprintln!("pith expand <macro|expr>   e.g. pith expand 'TH_BAR_H + TH_GAP*2'");
                    2
                } else {
                    verbs::run_expand(&pairs, &positional.join(" "), &opts)
                }
            }
            "trace" => {
                if positional.is_empty() {
                    eprintln!("pith trace <path-substr> [--root DIR …]   writers vs readers of a file path");
                    2
                } else {
                    // Cross-process: fold in each extra repo root so a cache file written in
                    // one binary and read in another is traced end to end.
                    let mut all = pairs.clone();
                    for r in &opts.roots {
                        // collect_pairs already labels each file with its root-relative path
                        // (e.g. ../shell/watch.c), so the two repos stay distinguishable.
                        all.extend(walk::collect_pairs(Path::new(r), &opts));
                    }
                    verbs::run_trace(&all, &positional[0], &opts)
                }
            }
            "verify" => verbs::run_verify(&pairs, &positional, &opts),
            "edit" => crate::edit::run_edit(&pairs, &opts),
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
            "cochange" | "coupled" => match positional.first() {
                Some(t) => verbs::run_cochange(&pairs, t, &opts),
                None => {
                    eprintln!("pith cochange <file|symbol>");
                    2
                }
            },
            _ => unreachable!(),
        };
        return code;
    }

    let name = match positional.first() {
        Some(n) => n.clone(),
        None => {
            eprintln!("pith: '{}' needs an argument. See --help.", cmd_name);
            return 2;
        }
    };

    // Keep the queried name for a no-match "did you mean" — only for symbol commands
    // (grep is a literal text search; bundle takes several names).
    let query_name = name.clone();
    let reads_mode = cmd_name == "reads" || cmd_name == "read";
    let suggestable = matches!(
        cmd_name.as_str(),
        "defs" | "def" | "sig" | "refs" | "ref" | "reads" | "read" | "callers" | "calls" | "call" | "writes" | "write" | "members" | "fields" | "show" | "src" | "dispatch"
    );
    let cmd = match cmd_name.as_str() {
        "defs" | "def" => Cmd::Defs(name),
        "sig" => Cmd::Sig(name),
        "refs" | "ref" => Cmd::Refs(name),
        // reads = refs − writes; handled after the file walk (two passes, one subtract).
        "reads" | "read" => Cmd::Refs(name),
        "callers" => Cmd::Callers(name),
        "calls" | "call" => Cmd::Calls(name),
        "writes" | "write" => Cmd::Writes(name),
        "members" | "fields" => Cmd::Members(name),
        // `show <file>` / `show <file>:A-B` — a path where a symbol was expected is not a
        // mistake, it is the other half of reading. Hand it to `read` instead of missing.
        "show" | "src" if Path::new(&name).is_file() => return read::run_read(&positional, &opts),
        "show" | "src" if split_is_file(&name) => return read::run_read(&positional, &opts),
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
            return 2;
        }
    };

    let root = walk::root(&opts);
    let files = walk::collect(&root, &opts);
    let n_files = files.len();

    // `reads` is `refs` minus `writes`: every place the symbol is CONSUMED. Two passes
    // over the same file set, subtracted by site. Asking "who reads this" is half of
    // understanding any piece of state, and `writes` alone only ever answered the other
    // half — so an agent had to diff the two lists by hand, or fall back to grep.
    if matches!(cmd, Cmd::Refs(_)) && reads_mode {
        let name = match &cmd {
            Cmd::Refs(n) => n.clone(),
            _ => unreachable!(),
        };
        let refs = match collect_hits(Cmd::Refs(name.clone()), &files, &opts) {
            Ok(h) => h,
            Err(c) => return c,
        };
        let writes = match collect_hits(Cmd::Writes(name.clone()), &files, &opts) {
            Ok(h) => h,
            Err(c) => return c,
        };
        let muted: std::collections::HashSet<(String, usize)> =
            writes.iter().map(|h| (h.path.clone(), h.line)).collect();
        let reads: Vec<model::Hit> =
            refs.into_iter().filter(|h| !muted.contains(&(h.path.clone(), h.line))).collect();
        if !opts.json && !opts.count {
            eprintln!("pith reads: references to '{}' that are not mutations ({} write site(s) excluded)", name, muted.len());
        }
        let code = output::emit(reads, &opts, n_files);
        if code == 1 {
            suggest_near_misses(&name, &opts);
        }
        return code;
    }

    let hits = match collect_hits(cmd, &files, &opts) {
        Ok(h) => h,
        Err(c) => return c,
    };

    let code = output::emit(hits, &opts, n_files);
    // On a clean miss, offer near-misses so a typo self-corrects instead of dead-ending.
    // Paid ONLY on failure (exit 1) — the success path stays untouched.
    if code == 1 && suggestable {
        suggest_near_misses(&query_name, &opts);
    }
    code
}

/// Run one command over the collected files and return its hits. Extracted so a verb
/// that needs TWO passes (`reads` = refs − writes) shares exactly the same search path
/// as a single-pass one — no second, subtly different copy to drift.
fn collect_hits(
    cmd: Cmd,
    files: &[std::path::PathBuf],
    opts: &model::Opts,
) -> Result<Vec<model::Hit>, i32> {
    // Compile the command's query ONCE, for the languages actually present. Each worker
    // thread reuses a parser per language (thread-local inside search_file).
    let present: Vec<Lang> = {
        let mut s: Vec<Lang> = files.iter().filter_map(|p| Lang::from_path(p)).collect();
        s.sort_by_key(|l| *l as u8);
        s.dedup();
        s
    };
    let mut prep = query::prepare_for(cmd, &present);
    if opts.regex {
        if let Err(e) = prep.with_regex() {
            eprintln!("pith grep: invalid regex: {}", e);
            return Err(2);
        }
    }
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
            query::search_file(&label, &src, lang, &prep, opts)
        })
        .collect();

    let n_skipped = skipped.load(Ordering::Relaxed);
    if n_skipped > 0 {
        eprintln!("pith: warning: {} file(s) unreadable, skipped", n_skipped);
    }
    Ok(hits)
}

/// After a 0-result symbol query, look for defined symbols whose name CONTAINS the query
/// (a typo is usually a prefix/substring of the real name) and print them to stderr as a
/// "did you mean". Best-effort: re-reads the tree, but only when a query already failed.
fn suggest_near_misses(name: &str, opts: &model::Opts) {
    let pairs = walk::collect_pairs(&walk::root(opts), opts);
    let mut names: Vec<String> = query::find_symbols(&pairs, name, false).into_iter().map(|s| s.name).collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return;
    }
    let shown: Vec<&str> = names.iter().take(6).map(|s| s.as_str()).collect();
    eprintln!(
        "pith: did you mean: {}{}  (`pith symbols {}` for all)",
        shown.join(", "),
        if names.len() > shown.len() { format!(", … +{}", names.len() - shown.len()) } else { String::new() },
        name
    );
}

/// `path A B` (call chain A→B) and `impact F` (who transitively reaches F). Both build
/// the whole-project direct-call graph once, then traverse it.
fn run_graph(cmd: &str, positional: &[String], opts: &model::Opts) -> i32 {
    // collect_pairs applies the size cap (skips generated/vendored monsters).
    let pairs = walk::collect_pairs(&walk::root(opts), opts);
    let g = query::build_graph(&pairs);
    for n in positional.iter().take(2) {
        verbs::note_homonyms(&g, n, opts);
    }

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
    } else if cmd == "callees" {
        // callees F — the functions F itself calls (the complement of `calls`, which
        // reports call SITES of F). Named to end the "calls = who F calls?" confusion.
        let f = match positional.first() {
            Some(f) => f,
            None => {
                eprintln!("pith: callees needs a function:  pith callees <fn>");
                return 2;
            }
        };
        let callees = g.callees(f);
        if callees.is_empty() {
            eprintln!("pith: {} calls nothing (leaf function, or only indirect dispatch — try `pith dispatch`)", f);
            return 1;
        }
        for (name, p, l) in callees.iter().take(opts.budget) {
            println!("{}:{}: {}", p, l, name);
        }
        if callees.len() > opts.budget {
            println!("… +{} more (raise --budget)", callees.len() - opts.budget);
        }
        0
    } else {
        // impact
        let f = match positional.first() {
            Some(f) => f,
            None => {
                eprintln!("pith: impact needs a function:  pith impact <fn>");
                return 2;
            }
        };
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
            println!("  {}  {:<28} {}", d, query::name_of(name), site);
        }
        if callers.len() > opts.budget {
            println!("… +{} more (raise --budget)", callers.len() - opts.budget);
        }
        0
    }
}

/// True when `spec` is `path:LINE` or `path:A-B` naming a real file — so `show` can tell
/// a ranged file read from a symbol name without guessing.
fn split_is_file(spec: &str) -> bool {
    match spec.rsplit_once(':') {
        Some((p, tail)) if !p.is_empty() => {
            let numeric = tail.split('-').all(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()));
            numeric && Path::new(p).is_file()
        }
        _ => false,
    }
}
