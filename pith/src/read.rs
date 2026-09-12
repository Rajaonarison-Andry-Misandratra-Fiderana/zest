//! The read half of the contract: `read`, `outline`, `at`.
//!
//! Every other pith verb answers a question ABOUT code. These three hand the agent the
//! code itself, so a whole task can run without a generic file reader in the loop:
//!
//!   * `read <file>[:A-B]`  — line-numbered bytes, whole file or one range.
//!   * `outline <file|dir>` — the skeleton: every definition, its span, its signature.
//!   * `at <file>:<line>`   — the reverse lookup. A compiler error, a traceback frame
//!     and a diff hunk all name a LINE; every pith verb wants a SYMBOL. This is the
//!     bridge, and nothing else provided it.
//!
//! All three parse at most the files named, never the repo — a traceback with eight
//! frames costs eight small parses, not eight repo sweeps.

use crate::lang::Lang;
use crate::model::Opts;
use crate::query;
use crate::verbs::friendly;
use std::path::Path;

/// Split `path:A-B` / `path:A` / `path` into its parts. A trailing `:N` is a range only
/// when it parses as a number, so a Windows-ish or colon-bearing path is left alone.
fn split_spec(spec: &str) -> (String, Option<(usize, usize)>) {
    if let Some((p, tail)) = spec.rsplit_once(':') {
        let (a, b) = match tail.split_once('-') {
            Some((a, b)) => (a.parse::<usize>().ok(), b.parse::<usize>().ok()),
            None => (tail.parse::<usize>().ok(), tail.parse::<usize>().ok()),
        };
        if let (Some(a), Some(b)) = (a, b) {
            if !p.is_empty() {
                return (p.to_string(), Some((a.max(1), b.max(a))));
            }
        }
    }
    (spec.to_string(), None)
}

/// Max lines `read` emits without an explicit range — past this the file is a browsing
/// problem, not a reading one, and `outline` is the right first call.
const READ_CAP: usize = 800;

/// `read <file>[:A-B]` — the file's own bytes, line-numbered, whole or ranged.
pub fn run_read(specs: &[String], opts: &Opts) -> i32 {
    let mut worst = 0;
    for spec in specs {
        let (path, range) = split_spec(spec);
        let src = match std::fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                eprintln!("pith read: cannot read {}: {}", path, e);
                worst = worst.max(1);
                continue;
            }
        };
        // A NUL byte in the first block means this is not text; lossy-decoding it would
        // spray replacement characters into the caller's context and call it a file.
        if src.as_bytes().iter().take(8000).any(|b| *b == 0) {
            eprintln!("pith read: {} is a binary file, not source", path);
            worst = worst.max(1);
            continue;
        }
        let lines: Vec<&str> = src.lines().collect();
        let total = lines.len();
        let (from, to) = match range {
            Some((a, b)) => (a.min(total.max(1)), b.min(total)),
            None => (1, total.min(READ_CAP)),
        };
        if from > total {
            eprintln!("pith read: {} has {} line(s); {} is past the end", path, total, from);
            worst = worst.max(1);
            continue;
        }
        if opts.json {
            println!(
                r#"{{"path":{},"from":{},"to":{},"lines":{},"text":{}}}"#,
                jstr(&path),
                from,
                to,
                total,
                jstr(&lines[from - 1..to].join("\n"))
            );
        } else {
            println!("{}:{}-{}  ({} lines total)", path, from, to, total);
            for (i, l) in lines[from - 1..to].iter().enumerate() {
                println!("{}\t{}", from + i, l);
            }
            // Only an implicit truncation is worth announcing — an explicit range ended
            // where the caller asked it to.
            if to < total && range.is_none() {
                println!(
                    "… +{} more line(s) — `pith outline {}` for the map, or `pith read {}:{}-{}`",
                    total - to,
                    path,
                    path,
                    to + 1,
                    (to + READ_CAP).min(total)
                );
            }
        }
    }
    worst
}

fn jstr(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Source files under `p`: the file itself, or every supported file in the directory
/// tree (gitignore-honouring, same walk as everything else).
fn targets(p: &str, opts: &Opts) -> Vec<String> {
    let path = Path::new(p);
    if path.is_file() {
        return vec![p.to_string()];
    }
    crate::walk::collect(path, opts)
        .into_iter()
        .map(|q| q.strip_prefix("./").unwrap_or(&q).to_string_lossy().to_string())
        .collect()
}

/// `outline <file|dir>` — the skeleton of a file: every definition, its line span, its
/// signature, in source order. One line per definition, so a 2000-line file becomes 40
/// lines an agent can actually hold, and the next call is a `show` of the one that
/// matters instead of a blind read of the whole thing.
pub fn run_outline(paths: &[String], opts: &Opts) -> i32 {
    let mut files: Vec<String> = Vec::new();
    for p in paths {
        files.extend(targets(p, opts));
    }
    if files.is_empty() {
        eprintln!("pith outline: no source file at {}", paths.join(", "));
        return 1;
    }
    files.sort();
    files.dedup();
    let mut any = false;
    let mut budget = opts.budget.max(1) * files.len().clamp(1, 4);
    for f in &files {
        let lang = match Lang::from_path(Path::new(f)) {
            Some(l) => l,
            None => continue,
        };
        let src = match std::fs::read(f) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(_) => continue,
        };
        let defs = query::file_defs(&src, lang);
        if defs.is_empty() {
            continue;
        }
        any = true;
        if !opts.json {
            println!("{}  ({} lines, {} definitions)", f, src.lines().count(), defs.len());
        }
        for d in &defs {
            if budget == 0 {
                println!("… budget reached (raise --budget, or --more)");
                return 0;
            }
            budget -= 1;
            if opts.json {
                println!(
                    r#"{{"path":{},"name":{},"kind":"{}","line":{},"end":{},"sig":{},"doc":{}}}"#,
                    jstr(f),
                    jstr(&d.name),
                    friendly(&d.kind),
                    d.line,
                    d.end_line,
                    jstr(&d.sig),
                    d.doc.as_deref().map(jstr).unwrap_or_else(|| "null".into())
                );
            } else {
                let span = if d.end_line > d.line { format!("{}-{}", d.line, d.end_line) } else { format!("{}", d.line) };
                let kind = if d.exported { format!("pub {}", friendly(&d.kind)) } else { friendly(&d.kind).to_string() };
                println!("  {:>11}  {:<14} {}", span, kind, d.sig);
            }
        }
    }
    if !any {
        eprintln!("pith outline: no definitions found in {}", paths.join(", "));
        return 1;
    }
    0
}

/// `at <file>:<line> …` — which symbol owns this line?
///
/// The reverse of every other lookup, and the one an agent needs most often: a compiler
/// error, a panic frame, a profiler sample and a diff hunk all speak in `file:line`.
/// Takes several specs at once, so a whole traceback resolves in ONE call.
pub fn run_at(specs: &[String], opts: &Opts) -> i32 {
    // `-` means "the sites are in here somewhere": pipe a panic, a traceback or a
    // compiler log straight in and every frame that names a real file is resolved. An
    // agent has the text already; making it hand-extract the paths is the wasted step.
    let expanded: Vec<String> = if specs.iter().any(|s| s == "-") {
        let mut v: Vec<String> = specs.iter().filter(|s| *s != "-").cloned().collect();
        let mut buf = String::new();
        if std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf).is_ok() {
            v.extend(scrape_sites(&buf));
        }
        if v.is_empty() {
            eprintln!("pith at: nothing on stdin looked like a <file>:<line> in this tree");
            return 1;
        }
        v
    } else {
        specs.to_vec()
    };
    let specs = &expanded[..];
    let mut worst = 1;
    for spec in specs {
        let (path, range) = split_spec(spec);
        let line = match range {
            Some((a, _)) => a,
            None => {
                eprintln!("pith at: '{}' has no line — use <file>:<line> (`pith outline {}` for the whole file)", spec, path);
                worst = worst.max(2);
                continue;
            }
        };
        let lang = match Lang::from_path(Path::new(&path)) {
            Some(l) => l,
            None => {
                // No grammar for this file — but the caller still asked what is at that
                // line, and the lines themselves are an answer. Falling back beats a
                // usage error, because the site usually came from a log that mixed
                // parsed and unparsed files together.
                let k = if opts.context > 0 { opts.context } else { 3 };
                let from = line.saturating_sub(k).max(1);
                eprintln!("pith at: no grammar for {} — showing the lines instead", path);
                if run_read(&[format!("{}:{}-{}", path, from, line + k)], opts) == 0 {
                    worst = 0;
                }
                continue;
            }
        };
        let src = match std::fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                eprintln!("pith at: cannot read {}: {}", path, e);
                worst = worst.max(2);
                continue;
            }
        };
        let all = query::file_defs(&src, lang);
        // Every definition whose span covers the line, outermost first: an inner method
        // inside a class inside a namespace is three answers, and the chain is the
        // useful one — the innermost alone loses the container the agent must name.
        let mut chain: Vec<&query::FileDef> =
            all.iter().filter(|d| !d.is_proto && d.line <= line && line <= d.end_line).collect();
        chain.sort_by_key(|d| (d.line, std::cmp::Reverse(d.end_line)));
        let lines: Vec<&str> = src.lines().collect();
        let text = lines.get(line.saturating_sub(1)).copied().unwrap_or("");
        if opts.json {
            println!(
                r#"{{"path":{},"line":{},"text":{},"enclosing":[{}]}}"#,
                jstr(&path),
                line,
                jstr(text),
                chain
                    .iter()
                    .map(|d| format!(
                        r#"{{"name":{},"kind":"{}","from":{},"to":{},"sig":{}}}"#,
                        jstr(&d.name),
                        friendly(&d.kind),
                        d.line,
                        d.end_line,
                        jstr(&d.sig)
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            if !chain.is_empty() {
                worst = 0;
            }
            continue;
        }
        match chain.last() {
            None => {
                println!("{}:{}  — top level (no enclosing definition)", path, line);
                println!("  {}\t{}", line, text);
            }
            Some(inner) => {
                worst = 0;
                let owner: Vec<String> = chain.iter().map(|d| d.name.clone()).collect();
                println!(
                    "{}:{}  in  {}  ({}, lines {}-{})",
                    path,
                    line,
                    owner.join(" › "),
                    friendly(&inner.kind),
                    inner.line,
                    inner.end_line
                );
                println!("  sig  {}", inner.sig);
                if let Some(d) = &inner.doc {
                    println!("  doc  {}", d);
                }
            }
        }
        // A window around the line, so the answer carries the code, not just its name.
        if !opts.json {
            let k = if opts.context > 0 { opts.context } else { 3 };
            let from = line.saturating_sub(k).max(1);
            let to = (line + k).min(lines.len());
            for i in from..=to {
                println!("{}{}\t{}", if i == line { "→ " } else { "  " }, i, lines[i - 1]);
            }
            if let Some(inner) = chain.last() {
                println!("  next: pith brief {}   ·   pith show {}", inner.name, inner.name);
            }
        }
    }
    worst
}

/// Pull every `file:line` out of free text — a panic, a traceback, a compiler log.
///
/// Two shapes cover every toolchain that matters: `path:line` (C, Rust, Go, JS, most
/// linters) and Python's `File "path", line N`. A candidate only counts when the path
/// really exists here, so prose and version numbers cannot masquerade as frames.
/// Order is preserved and duplicates dropped, so a recursive stack reads once.
fn scrape_sites(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |p: &str, l: &str| {
        let site = format!("{}:{}", p, l);
        if Path::new(p).is_file() && !out.contains(&site) {
            out.push(site);
        }
    };
    for line in text.lines() {
        // Python: File "src/app.py", line 42, in handler
        if let Some(rest) = line.trim_start().strip_prefix("File \"") {
            if let Some((path, tail)) = rest.split_once('"') {
                if let Some(n) = tail.split_whitespace().skip_while(|w| *w != "line").nth(1) {
                    push(path, n.trim_end_matches(&[',', ':'][..]));
                    continue;
                }
            }
        }
        for tok in line.split(|c: char| c.is_whitespace() || "()[]{}<>\"'`,;".contains(c)) {
            let tok = tok.trim_end_matches(&['.', ':'][..]);
            // path:line or path:line:col — take the first number after the path.
            let mut it = tok.split(':');
            let path = match it.next() {
                Some(p) if !p.is_empty() => p,
                _ => continue,
            };
            if let Some(n) = it.next() {
                if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
                    push(path, n);
                }
            }
        }
    }
    out
}

/// `ctx <sym>` — everything needed to CHANGE this symbol, in one call.
///
/// The other read verbs each answer one question. Editing a function needs several at
/// once: its body, the signature of every helper it calls (so the new code calls them
/// correctly), and the shape of every caller (so the change does not break them). That
/// was five or six round-trips — `show`, then a `sig` per callee — and the model spent
/// them guessing which ones it would need.
///
/// Costs one graph build plus a parse of the handful of files the neighbours live in,
/// not a second sweep of the tree.
pub fn run_ctx(pairs: &[(String, String, Lang)], sym: &str, opts: &Opts) -> i32 {
    let g = query::build_graph(pairs);
    crate::verbs::note_homonyms(&g, sym, opts);
    let home = match g.def_site(sym) {
        Some((p, l)) => (p.clone(), *l),
        None => {
            eprintln!("pith ctx: no definition of '{}' — check the name with `pith symbols {}`", sym, sym);
            return 1;
        }
    };

    // Definitions of the files this symbol's neighbourhood lives in, parsed once each and
    // indexed by (path, line) — the coordinate the graph already speaks in.
    let mut want: Vec<String> = vec![home.0.clone()];
    let callees = g.callees_keyed(sym);
    let callers = g.callers(sym);
    for (k, _, _) in &callees {
        if let Some((p, _)) = g.def_site(k) {
            want.push(p.clone());
        }
    }
    for (n, _, _) in &callers {
        if let Some((p, _)) = g.def_site(n) {
            want.push(p.clone());
        }
    }
    want.sort();
    want.dedup();
    let mut at: std::collections::HashMap<(String, usize), query::FileDef> = std::collections::HashMap::new();
    for path in &want {
        let (src, lang) = match pairs.iter().find(|(p, _, _)| p == path) {
            Some((_, s, l)) => (s.as_str(), *l),
            None => continue,
        };
        for d in query::file_defs(src, lang) {
            at.insert((path.clone(), d.line), d);
        }
    }

    // `--json` is the whole contract for a tool driving pith rather than a person
    // reading it: one object with the body and both neighbour lists, no parsing of the
    // section headers above.
    if opts.json {
        let body = at
            .get(&home)
            .and_then(|d| {
                pairs.iter().find(|(p, _, _)| *p == home.0).map(|(_, src, _)| {
                    let lines: Vec<&str> = src.lines().collect();
                    lines[d.line - 1..d.end_line.min(lines.len())].join("\n")
                })
            })
            .unwrap_or_default();
        let one = |d: &query::FileDef, path: &str| {
            format!(
                r#"{{"name":{},"at":{},"sig":{},"doc":{}}}"#,
                jstr(&d.name),
                jstr(&format!("{}:{}", path, d.line)),
                jstr(&d.sig),
                d.doc.as_deref().map(jstr).unwrap_or_else(|| "null".into())
            )
        };
        let calls: Vec<String> = callees
            .iter()
            .filter_map(|(k, _, _)| g.def_site(k).map(|(p, l)| (p, l)))
            .filter_map(|(p, l)| at.get(&(p.clone(), *l)).map(|d| one(d, p)))
            .collect();
        let by: Vec<String> = callers
            .iter()
            .map(|(n, p, l)| {
                format!(r#"{{"name":{},"site":{}}}"#, jstr(n), jstr(&format!("{}:{}", p, l)))
            })
            .collect();
        let (reach, covered) = g.impact(sym);
        println!(
            r#"{{"symbol":{},"at":{},"body":{},"calls":[{}],"called_by":[{}],"reached_by":{},"tested":{}}}"#,
            jstr(sym),
            jstr(&format!("{}:{}", home.0, home.1)),
            jstr(&body),
            calls.join(","),
            by.join(","),
            reach.len(),
            covered
        );
        return 0;
    }

    if let Some(d) = at.get(&home) {
        println!("── {} ── {}:{}-{}", sym, home.0, d.line, d.end_line);
        if let Some((_, src, _)) = pairs.iter().find(|(p, _, _)| *p == home.0) {
            let lines: Vec<&str> = src.lines().collect();
            for i in d.line..=d.end_line.min(lines.len()) {
                println!("{}\t{}", i, lines[i - 1]);
            }
        }
    } else {
        println!("── {} ── {}:{}", sym, home.0, home.1);
    }

    // Only callees this project defines: a signature is the useful half, and `printf` has
    // none to give here. Nearest-by-path first, because resolution is by name — a helper
    // in the same module is a real call, a same-named method on a `Vec` two crates away
    // is a coincidence, and this ordering puts the coincidences last.
    let mut known: Vec<(usize, &query::FileDef, &str)> = callees
        .iter()
        .filter_map(|(k, _, _)| g.def_site(k).map(|(p, l)| (p, l)))
        .filter_map(|(p, l)| at.get(&(p.clone(), *l)).map(|d| (shared_prefix(p, &home.0), d, p.as_str())))
        .collect();
    known.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    known.dedup_by(|a, b| a.1.name == b.1.name && a.2 == b.2);
    if !known.is_empty() {
        println!("\n── calls ── {} of them defined here", known.len());
        for (_, d, path) in known.iter().take(opts.budget) {
            println!("  {}:{}  {}", path, d.line, d.sig);
            if let Some(doc) = &d.doc {
                println!("      {}", doc);
            }
        }
        if known.len() > opts.budget {
            println!("  … +{} more (raise --budget)", known.len() - opts.budget);
        }
    }

    // Types named in the signature that happen to live in the neighbourhood already
    // parsed. Free — no extra file is opened for it — so it is a bonus when the type is
    // nearby and silence when it is not, never a reason to sweep the tree again.
    if let Some(d) = at.get(&home) {
        let words: Vec<&str> = d.sig.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).collect();
        let mut types: Vec<(&String, &query::FileDef)> = at
            .iter()
            .filter(|((_, _), v)| v.name != sym && !matches!(friendly(&v.kind), "function" | "prototype"))
            .filter(|((_, _), v)| words.contains(&v.name.as_str()))
            .map(|((p, _), v)| (p, v))
            .collect();
        types.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        types.dedup_by(|a, b| a.1.name == b.1.name);
        if !types.is_empty() {
            println!("\n── types in the signature ──");
            for (p, t) in types.iter().take(opts.budget) {
                println!("  {}:{}  {}   (`pith members {}` for the fields)", p, t.line, t.sig, t.name);
            }
        }
    }

    if !callers.is_empty() {
        println!("\n── called by ── {}", callers.len());
        for (name, p, l) in callers.iter().take(opts.budget) {
            let sig = g
                .def_site(name)
                .and_then(|(dp, dl)| at.get(&(dp.clone(), *dl)))
                .map(|d| d.sig.as_str())
                .unwrap_or("");
            println!("  {}:{}  in {}   {}", p, l, name, sig);
        }
        if callers.len() > opts.budget {
            println!("  … +{} more (raise --budget)", callers.len() - opts.budget);
        }
    }

    let (reach, covered) = g.impact(sym);
    println!(
        "\n── blast ── {} function(s) reach it · {}",
        reach.len(),
        if covered { "covered by a test (`pith tests` names them)" } else { "NO covering test" }
    );
    0
}

/// Leading path components two files share — how close they sit in the tree.
fn shared_prefix(a: &str, b: &str) -> usize {
    a.split('/').zip(b.split('/')).take_while(|(x, y)| x == y).count()
}

/// `files [<substr>]` — every source file the walk actually sees, with its size.
///
/// Two jobs. It is the file-level index `outline` is too heavy to be for a large tree.
/// And it makes the walk's scope inspectable: when a query says "no match", the first
/// question is whether the file was ever looked at, and until now nothing could answer
/// that from inside the tool.
pub fn run_files(pairs: &[(String, String, Lang)], needle: Option<&str>, opts: &Opts) -> i32 {
    let mut rows: Vec<(&str, usize, &str)> = pairs
        .iter()
        .filter(|(p, _, _)| needle.map(|n| p.contains(n)).unwrap_or(true))
        .map(|(p, src, l)| (p.as_str(), src.lines().count(), lang_name(*l)))
        .collect();
    if rows.is_empty() {
        match needle {
            Some(n) => eprintln!("pith files: no source file under the project root has '{}' in its path ({} seen)", n, pairs.len()),
            None => eprintln!("pith files: the walk found no source file pith parses under the project root"),
        }
        return 1;
    }
    rows.sort();
    if opts.count {
        println!("{}", rows.len());
        return 0;
    }
    let total: usize = rows.iter().map(|(_, n, _)| n).sum();
    if !opts.json {
        println!("{} file(s), {} lines", rows.len(), total);
    }
    for (p, n, lang) in rows.iter().take(opts.budget) {
        if opts.json {
            println!(r#"{{"path":{},"lines":{},"lang":"{}"}}"#, jstr(p), n, lang);
        } else {
            println!("  {:>6}L  {:<12} {}", n, lang, p);
        }
    }
    if rows.len() > opts.budget {
        println!("… +{} more (raise --budget, or narrow with a substring)", rows.len() - opts.budget);
    }
    0
}

fn lang_name(l: Lang) -> &'static str {
    match l {
        Lang::C => "C",
        Lang::Cpp => "C++",
        Lang::Rust => "Rust",
        Lang::Js => "JavaScript",
        Lang::Ts => "TypeScript",
        Lang::Tsx => "TSX",
        Lang::Php => "PHP",
        Lang::Py => "Python",
        Lang::Go => "Go",
        Lang::Java => "Java",
        Lang::Ruby => "Ruby",
        Lang::Cs => "C#",
        Lang::Kt => "Kotlin",
    }
}
