//! The deterministic verbs that turn pith from a search tool into an agent substrate:
//! `verify` (prove-or-reject a claim against ground truth), `apply` (land a
//! symbol-located edit + compile/rollback), `history` (who/when changed a symbol).
//! All share the same AST engine; none involves an LLM.

use crate::lang::Lang;
use crate::model::Opts;
use crate::query::{self, Cmd};
use std::io::Read;
use std::process::Command;

type Files = [(String, String, Lang)];

fn ok(json: bool, verdict: &str, claim: &str, evidence: &str) -> i32 {
    if json {
        println!(
            r#"{{"verdict":"{}","claim":"{}","evidence":"{}"}}"#,
            verdict,
            claim.replace('"', "'"),
            evidence.replace('"', "'")
        );
    } else {
        println!("{}  {}{}", verdict, claim, if evidence.is_empty() { String::new() } else { format!("  ({})", evidence) });
    }
    match verdict {
        "CONFIRMED" => 0,
        "REFUTED" => 1,
        _ => 0, // UNVERIFIABLE is not a failure
    }
}

// ── verify ──────────────────────────────────────────────────────────────────

/// `verify <exists|calls|writes|cite> …` — check a factual claim the model made
/// against the code itself. Exit 0 CONFIRMED, 1 REFUTED, 2 usage.
pub fn run_verify(pairs: &Files, args: &[String], opts: &Opts) -> i32 {
    let sub = match args.first() {
        Some(s) => s.as_str(),
        None => {
            eprintln!("pith verify <exists|calls|writes|cite> …");
            return 2;
        }
    };
    let rest = &args[1..];
    match sub {
        "exists" | "exist" | "symbol" => {
            let sym = match rest.first() {
                Some(s) => s,
                None => return usage("verify exists <symbol>"),
            };
            let locs = query::locate_symbol(pairs, sym);
            if let Some(l) = locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
                let ev = format!("{}:{}", l.path, l.start_line);
                return ok(opts.json, "CONFIRMED", &format!("{} is defined", sym), &ev);
            }
            // Backstop: `locate_symbol` is function/type-scoped. Before calling a symbol
            // hallucinated, check the BROAD index — a struct field / enum constant /
            // macro / property is a real symbol too, just not a callable definition.
            let syms = query::find_symbols(pairs, sym, true);
            if let Some(s) = syms.first() {
                let ev = format!("{}:{} ({})", s.path, s.line, friendly(&s.kind));
                ok(opts.json, "CONFIRMED", &format!("{} is defined", sym), &ev)
            } else {
                ok(opts.json, "REFUTED", &format!("{} is defined", sym), "no definition found — likely hallucinated")
            }
        }
        "calls" | "call" => {
            let (a, b) = match (rest.first(), rest.get(1)) {
                (Some(a), Some(b)) => (a, b),
                _ => return usage("verify calls <caller> <callee>"),
            };
            match query::verify_call(pairs, a, b) {
                Some((p, l)) => ok(opts.json, "CONFIRMED", &format!("{} calls {}", a, b), &format!("{}:{}", p, l)),
                None => ok(opts.json, "REFUTED", &format!("{} calls {}", a, b), "no direct call found"),
            }
        }
        "writes" | "write" => {
            let sym = match rest.first() {
                Some(s) => s,
                None => return usage("verify writes <symbol>"),
            };
            let prep = query::prepare(Cmd::Writes(sym.clone()));
            let mut ev = String::new();
            for (label, src, lang) in pairs {
                let hits = query::search_file(label, src, *lang, &prep, opts);
                if let Some(h) = hits.first() {
                    ev = format!("{}:{}", h.path, h.line);
                    break;
                }
            }
            if ev.is_empty() {
                ok(opts.json, "REFUTED", &format!("{} is mutated", sym), "no write found")
            } else {
                ok(opts.json, "CONFIRMED", &format!("{} is mutated", sym), &ev)
            }
        }
        // cite <path:line> <substring…> — does that line really contain the text?
        "cite" => {
            let loc = match rest.first() {
                Some(s) => s,
                None => return usage("verify cite <path:line> <substring>"),
            };
            let want = rest[1..].join(" ");
            let (path, line) = match loc.rsplit_once(':').and_then(|(p, l)| l.parse::<usize>().ok().map(|n| (p, n))) {
                Some(v) => v,
                None => return usage("verify cite <path:line> <substring>"),
            };
            let content = match std::fs::read_to_string(path) {
                Ok(c) => c,
                Err(_) => return ok(opts.json, "REFUTED", &format!("{} contains \"{}\"", loc, want), "file unreadable"),
            };
            match content.lines().nth(line.saturating_sub(1)) {
                Some(l) if l.contains(&want) => ok(opts.json, "CONFIRMED", &format!("{} contains \"{}\"", loc, want), l.trim()),
                Some(l) => ok(opts.json, "REFUTED", &format!("{} contains \"{}\"", loc, want), &format!("line is: {}", l.trim())),
                None => ok(opts.json, "REFUTED", &format!("{} contains \"{}\"", loc, want), "line out of range"),
            }
        }
        other => {
            eprintln!("pith verify: unknown check '{}' (exists|calls|writes|cite)", other);
            2
        }
    }
}

fn usage(msg: &str) -> i32 {
    eprintln!("pith {}", msg);
    2
}

/// Map a raw AST capture name to an agent-facing kind word.
pub fn friendly(kind: &str) -> &str {
    match kind {
        "fn" => "function",
        "proto" => "prototype",
        "struct" | "union" | "enum" | "class" | "interface" | "trait" | "agg" => "type",
        "namespace" | "module" | "mod" => "namespace",
        "typedef" | "td" => "typedef",
        "macro" => "macro",
        "field" => "field",
        "enumconst" => "enum-const",
        "const" => "const",
        _ => "symbol",
    }
}

// ── symbols ───────────────────────────────────────────────────────────────────

/// `symbols <substr>` — every DEFINED symbol whose name contains the substring, with
/// its kind and site. The "did you mean" surface: when an exact name misses, this shows
/// the real neighbours (fields, macros, enum constants included) instead of a dead end.
pub fn run_symbols(pairs: &Files, needle: &str, opts: &Opts) -> i32 {
    let hits = query::find_symbols(pairs, needle, false);
    if opts.count {
        println!("{}", hits.len());
        return if hits.is_empty() { 1 } else { 0 };
    }
    if hits.is_empty() {
        eprintln!("pith symbols: no defined symbol name contains '{}'", needle);
        return 1;
    }
    let shown = hits.len().min(opts.budget);
    for h in hits.iter().take(shown) {
        if opts.json {
            println!(r#"{{"name":"{}","kind":"{}","at":"{}:{}"}}"#, h.name, friendly(&h.kind), h.path, h.line);
        } else {
            println!("{}\t{}\t{}:{}", h.name, friendly(&h.kind), h.path, h.line);
        }
    }
    if hits.len() > shown {
        println!("… +{} more (raise --budget)", hits.len() - shown);
    }
    0
}

// ── apply ───────────────────────────────────────────────────────────────────

/// `apply <symbol> --body-file F [--decl] [--path P] [--check "cmd"] [--dry-run]`
/// Replace the located symbol's body (or whole definition with --decl) with new text,
/// then optionally run a check command and roll back on failure. The AI never edits by
/// line number or context match — the byte range comes from the AST.
pub fn run_apply(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    let mut locs: Vec<_> = query::locate_symbol(pairs, sym).into_iter().filter(|d| !d.is_proto).collect();
    if let Some(pf) = &opts.path_glob {
        locs.retain(|d| d.path.contains(pf.as_str()));
    }
    if locs.is_empty() {
        eprintln!("pith apply: no definition of '{}' found (refusing — nothing to edit)", sym);
        return 1;
    }
    if locs.len() > 1 {
        eprintln!("pith apply: '{}' is ambiguous ({} definitions) — narrow with --path:", sym, locs.len());
        for d in &locs {
            eprintln!("  {}:{}", d.path, d.start_line);
        }
        return 2;
    }
    let loc = &locs[0];
    let span = if opts.use_decl {
        (loc.start_byte, loc.end_byte)
    } else {
        match loc.body {
            Some(b) => b,
            None => {
                eprintln!("pith apply: '{}' has no body — use --decl to replace the whole definition", sym);
                return 2;
            }
        }
    };

    // New text: from --body-file, or stdin.
    let newtext = match &opts.body_file {
        Some(f) => match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("pith apply: cannot read {}: {}", f, e);
                return 2;
            }
        },
        None => {
            let mut s = String::new();
            if std::io::stdin().read_to_string(&mut s).is_err() || s.is_empty() {
                eprintln!("pith apply: no new body given (use --body-file F or pipe it on stdin)");
                return 2;
            }
            s
        }
    };
    let newtext = newtext.trim_end_matches('\n');

    let orig = match std::fs::read_to_string(&loc.path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pith apply: cannot read {}: {}", loc.path, e);
            return 2;
        }
    };
    if span.1 > orig.len() || !orig.is_char_boundary(span.0) || !orig.is_char_boundary(span.1) {
        eprintln!("pith apply: stale index for {} (file changed since parse) — re-run", loc.path);
        return 2;
    }
    let spliced = format!("{}{}{}", &orig[..span.0], newtext, &orig[span.1..]);

    if opts.dry_run {
        println!("# dry-run: {} {} at {}:{}", if opts.use_decl { "definition" } else { "body" }, sym, loc.path, loc.start_line);
        println!("--- current ---\n{}", &orig[span.0..span.1]);
        println!("--- proposed ---\n{}", newtext);
        return 0;
    }

    if let Err(e) = std::fs::write(&loc.path, &spliced) {
        eprintln!("pith apply: write failed: {}", e);
        return 2;
    }

    if let Some(cmd) = &opts.check {
        let status = Command::new("sh").arg("-c").arg(cmd).status();
        let good = matches!(status, Ok(s) if s.success());
        if !good {
            // roll back — the edit did not pass the check, so it never lands.
            let _ = std::fs::write(&loc.path, &orig);
            eprintln!("pith apply: check `{}` FAILED → rolled back {} (no change)", cmd, loc.path);
            return 1;
        }
        println!("applied + verified: {} {} at {}:{} (check `{}` passed)", if opts.use_decl { "definition" } else { "body" }, sym, loc.path, loc.start_line, cmd);
        return 0;
    }
    println!("applied: {} {} at {}:{} (no check requested)", if opts.use_decl { "definition" } else { "body" }, sym, loc.path, loc.start_line);
    0
}

// ── brief ───────────────────────────────────────────────────────────────────

/// `brief <sym>` — the whole decision-relevant picture of a symbol in ONE call:
/// signature + doc, what it calls, who calls it (with sites), blast radius + test
/// coverage. Replaces the sig+calls+callers+impact round-trips an agent would
/// otherwise chain — so it decides in one look instead of five.
pub fn run_brief(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    // Signature + doc, reusing the sig engine (gated + fast).
    let sig_prep = query::prepare(Cmd::Sig(sym.to_string()));
    let mut sig_hit: Option<pith_hit> = None;
    for (label, src, lang) in pairs {
        for h in query::search_file(label, src, *lang, &sig_prep, opts) {
            if h.rank == 0 {
                sig_hit = Some((h.path.clone(), h.line, h.text.clone(), h.extra.clone()));
                break;
            }
            sig_hit.get_or_insert((h.path.clone(), h.line, h.text.clone(), h.extra.clone()));
        }
        if sig_hit.as_ref().map(|s| s.3.is_some()).unwrap_or(false) {
            break;
        }
    }

    let g = query::build_graph(pairs);
    let callees = g.callees(sym);
    let callers = g.callers(sym);
    let (impact, covered) = g.impact(sym);

    if sig_hit.is_none() && callers.is_empty() && callees.is_empty() && g.def_site(sym).is_none() {
        eprintln!("pith brief: '{}' not found (no definition, no calls)", sym);
        return 1;
    }

    if opts.json {
        let list = |v: &[(String, String, usize)]| -> String {
            v.iter().map(|(n, p, l)| format!(r#"{{"name":"{}","at":"{}:{}"}}"#, n, p, l)).collect::<Vec<_>>().join(",")
        };
        let (sp, sl, st) = sig_hit.as_ref().map(|s| (s.0.clone(), s.1, s.2.clone())).unwrap_or_default();
        println!(
            r#"{{"symbol":"{}","site":"{}:{}","sig":"{}","calls":[{}],"callers":[{}],"impact":{},"depth":{},"tested":{}}}"#,
            sym, sp, sl, st.replace('"', "'"),
            callees.iter().map(|(n, _, _)| format!("\"{}\"", n)).collect::<Vec<_>>().join(","),
            list(&callers),
            impact.len(), impact.iter().map(|(_, d)| *d).max().unwrap_or(0), covered,
        );
        return 0;
    }

    // text: dense dossier
    let head = sig_hit.as_ref().map(|s| format!("{}:{}", s.0, s.1)).or_else(|| g.def_site(sym).map(|(p, l)| format!("{}:{}", p, l))).unwrap_or_default();
    println!("{}  ({})", sym, head);
    if let Some((_, _, text, doc)) = &sig_hit {
        println!("  sig     {}{}", text, doc.as_ref().map(|d| format!("   — {}", d)).unwrap_or_default());
    }
    if !callees.is_empty() {
        let names: Vec<&str> = callees.iter().map(|(n, _, _)| n.as_str()).collect();
        println!("  calls   {}", cap_join(&names, 20));
    }
    if callers.is_empty() {
        println!("  callers (none direct)");
    } else {
        let shown: Vec<String> = callers.iter().take(12).map(|(n, p, l)| format!("{} ({}:{})", n, p, l)).collect();
        println!("  callers({}) {}", callers.len(), shown.join(", "));
        if callers.len() > 12 {
            println!("          … +{} more", callers.len() - 12);
        }
    }
    println!(
        "  impact  {} reach it (depth {}) · {}",
        impact.len(),
        impact.iter().map(|(_, d)| *d).max().unwrap_or(0),
        if covered { "covered by a test" } else { "NO covering test" }
    );
    0
}

type pith_hit = (String, usize, String, Option<String>);

fn cap_join(names: &[&str], n: usize) -> String {
    if names.len() > n {
        format!("{}, … +{} more", names[..n].join(", "), names.len() - n)
    } else {
        names.join(", ")
    }
}

// ── dead / reachable (entry-point reachability) ─────────────────────────────

/// `dead` — functions defined but NOT reachable from any entry point (main, a callback
/// wired as a value, a test, or a `--root`). The transitive, entry-aware answer
/// `callers` can't give: a function with callers is still dead if all its callers are.
/// Source-level only — does NOT see `#ifdef`/build features or the linker; a candidate
/// list to pair with `--gc-sections`, not a proof.
pub fn run_dead(pairs: &Files, opts: &Opts) -> i32 {
    let g = query::build_graph(pairs);
    let (dead, reachable_n) = g.dead(&opts.roots);
    if opts.count {
        println!("{}", dead.len());
        return 0;
    }
    eprintln!(
        "pith dead: source-level unreachable from main/exports/callbacks/tests{} — {} reachable, {} dead. NOT #ifdef/linker-aware (pair with --gc-sections).",
        if opts.roots.is_empty() { String::new() } else { format!("/{}", opts.roots.join("/")) },
        reachable_n,
        dead.len()
    );
    if dead.is_empty() {
        println!("(none)");
        return 0;
    }
    let shown = dead.len().min(opts.budget);
    for (name, p, l) in dead.iter().take(shown) {
        if opts.json {
            println!(r#"{{"symbol":"{}","site":"{}:{}"}}"#, name, p, l);
        } else {
            println!("{}:{}: {}", p, l, name);
        }
    }
    if dead.len() > shown {
        println!("… +{} more (raise --budget)", dead.len() - shown);
    }
    0
}

/// `reachable <fn>` — is the function reachable from an entry point? Exit 0 reachable,
/// 1 unreachable (source-level dead), 2 not defined.
pub fn run_reachable(pairs: &Files, name: &str, opts: &Opts) -> i32 {
    let g = query::build_graph(pairs);
    if g.def_site(name).is_none() {
        eprintln!("pith reachable: '{}' is not defined", name);
        return 2;
    }
    if g.is_reachable(name, &opts.roots) {
        let why = if g.is_root(name) { " (itself a root: main/export/callback/test)" } else { "" };
        println!("REACHABLE  {} — reached from an entry point{}", name, why);
        0
    } else {
        println!("UNREACHABLE  {} — source-level dead: no path from main/exports/callbacks/tests", name);
        1
    }
}

// ── cochange (git co-change coupling) ───────────────────────────────────────

/// `cochange <file|symbol>` — files that historically change in the SAME commits as the
/// target, ranked by how often. Pure `git log` analysis: deterministic, explainable
/// ("18/42 commits"), no learned weights. Answers "if I touch this, what else usually
/// moves?" — the coupling that `callers`/`impact` (static) can't see (config, docs,
/// tests, sibling modules edited together by habit).
pub fn run_cochange(pairs: &Files, name: &str, opts: &Opts) -> i32 {
    // Resolve the target to a repo file: an explicit path, else the symbol's def site.
    let file = if std::path::Path::new(name).is_file() {
        name.to_string()
    } else {
        let locs = query::locate_symbol(pairs, name);
        match locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
            Some(l) => l.path.clone(),
            None => {
                eprintln!("pith cochange: '{}' is neither a file nor a defined symbol", name);
                return 1;
            }
        }
    };

    // Commits that touched the target (bounded — recent coupling is the signal).
    const MAX_COMMITS: usize = 500;
    let shas: Vec<String> = match Command::new("git")
        .args(["log", "--format=%H", &format!("--max-count={}", MAX_COMMITS), "--", &file])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().map(|s| s.to_string()).collect(),
        _ => {
            eprintln!("pith cochange: no git history for {} (untracked or not a repo)", file);
            return 1;
        }
    };
    let total = shas.len();
    if total == 0 {
        eprintln!("pith cochange: no commits touch {}", file);
        return 1;
    }

    // For those commits, tally every OTHER file that changed alongside the target.
    let mut args: Vec<&str> = vec!["show", "--name-only", "--format=C:%H"];
    args.extend(shas.iter().map(|s| s.as_str()));
    let out = match Command::new("git").args(&args).output() {
        Ok(o) if o.status.success() => o.stdout,
        _ => {
            eprintln!("pith cochange: git show failed");
            return 1;
        }
    };
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in String::from_utf8_lossy(&out).lines() {
        if line.is_empty() || line.starts_with("C:") {
            continue; // commit boundary / blank
        }
        if line == file {
            continue; // the target itself
        }
        *counts.entry(line.to_string()).or_insert(0) += 1;
    }

    if opts.count {
        println!("{}", counts.len());
        return 0;
    }

    // Rank: most-coupled first, then by path for determinism.
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    if ranked.is_empty() {
        eprintln!("pith cochange: {} only ever changed alone ({} commit(s))", file, total);
        return 0;
    }
    eprintln!("pith cochange: {} — {} commit(s) analysed; files that move with it:", file, total);
    let shown = ranked.len().min(opts.budget);
    for (path, n) in ranked.iter().take(shown) {
        let pct = n * 100 / total;
        if opts.json {
            println!(r#"{{"file":"{}","cochanges":{},"of":{},"pct":{}}}"#, path, n, total, pct);
        } else {
            println!("  {}/{}  {:>3}%  {}", n, total, pct, path);
        }
    }
    if ranked.len() > shown {
        println!("… +{} more (raise --budget)", ranked.len() - shown);
    }
    0
}

/// Top-N files most-coupled to `file`, as `path (pct%)` strings — for the magnus board.
/// Same git-derived signal as `run_cochange`, trimmed to a one-line summary.
pub fn coupled_files(file: &str, top: usize) -> Vec<String> {
    let shas: Vec<String> = match Command::new("git")
        .args(["log", "--format=%H", "--max-count=500", "--", file])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().map(|s| s.to_string()).collect(),
        _ => return Vec::new(),
    };
    let total = shas.len();
    if total == 0 {
        return Vec::new();
    }
    let mut args: Vec<&str> = vec!["show", "--name-only", "--format=C:%H"];
    args.extend(shas.iter().map(|s| s.as_str()));
    let out = match Command::new("git").args(&args).output() {
        Ok(o) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in String::from_utf8_lossy(&out).lines() {
        if line.is_empty() || line.starts_with("C:") || line == file {
            continue;
        }
        *counts.entry(line.to_string()).or_insert(0) += 1;
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked
        .into_iter()
        .take(top)
        .map(|(p, n)| {
            let short = p.rsplit('/').next().unwrap_or(&p).to_string();
            format!("{} ({}%)", short, n * 100 / total)
        })
        .collect()
}

// ── history ─────────────────────────────────────────────────────────────────

/// `history <symbol>` — the commits that changed the symbol's own lines (git log -L),
/// so an agent knows if a bug is new and who last touched it. Fuses with `impact`.
pub fn run_history(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    let locs = query::locate_symbol(pairs, sym);
    let loc = match locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
        Some(l) => l,
        None => {
            eprintln!("pith history: no definition of '{}' found", sym);
            return 1;
        }
    };
    let range = format!("{},{}:{}", loc.start_line, loc.end_line, loc.path);
    let out = Command::new("git")
        .args(["log", "-s", "-L", &range, "--format=%h|%ad|%s", "--date=short", &format!("--max-count={}", opts.budget)])
        .output();
    let printed = match out {
        Ok(o) if o.status.success() && !o.stdout.is_empty() => {
            println!("history of {} ({}:{}):", sym, loc.path, loc.start_line);
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let mut it = line.splitn(3, '|');
                let (h, d, s) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
                if opts.json {
                    println!(r#"{{"commit":"{}","date":"{}","subject":"{}"}}"#, h, d, s.replace('"', "'"));
                } else {
                    println!("  {}  {}  {}", h, d, s);
                }
            }
            true
        }
        _ => false,
    };
    if !printed {
        // Fallback: whole-file history (line-precise -L unavailable, e.g. untracked).
        let out = Command::new("git")
            .args(["log", "--oneline", &format!("--max-count={}", opts.budget), "--", &loc.path])
            .output();
        match out {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                println!("history of {} (file {}, line-precise unavailable):", sym, loc.path);
                print!("{}", String::from_utf8_lossy(&o.stdout));
            }
            _ => {
                eprintln!("pith history: no git history for {} (untracked or not a repo)", loc.path);
                return 1;
            }
        }
    }
    0
}
