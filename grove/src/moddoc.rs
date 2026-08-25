//! `grove doc <path>` — the same dossier one altitude up: the facts needed to document a
//! MODULE, a directory, or a subsystem.
//!
//! Documenting one function is the easy half. The document a project actually lacks is
//! the one that says what a directory is FOR — what it exposes, what it leans on, who
//! leans on it, and which of its parts nothing covers. Assembling that by hand means a
//! dozen searches and a guess about the boundary, which is why nobody writes it twice.
//!
//! Everything here is derived, nothing is prose: the module's own size, its public
//! surface ranked by reach, the modules it calls into and the modules that call it, its
//! busiest internal symbols, the risky ones, the documents that already mention its
//! files, and when it last changed. The writing stays the agent's job.

use pith::model::Opts;
use pith::query;
use std::collections::{HashMap, HashSet};

use crate::{cap, module_of};

type Files = Vec<(String, String, pith::lang::Lang)>;

/// Does this argument name a directory or a path prefix rather than a symbol? That is
/// what decides which dossier the user asked for, and it is answered from the filesystem
/// and the file list — never from the shape of the string.
pub fn looks_like_path(arg: &str, pairs: &Files) -> bool {
    if std::path::Path::new(arg).is_dir() {
        return true;
    }
    let pre = arg.trim_end_matches('/');
    pairs.iter().any(|(p, _, _)| p == pre || p.starts_with(&format!("{}/", pre)))
}

pub fn run(pairs: &Files, target: &str, opts: &Opts) -> i32 {
    let pre = target.trim_end_matches('/').trim_start_matches("./").to_string();
    let inside: Vec<&(String, String, pith::lang::Lang)> = pairs
        .iter()
        .filter(|(p, _, _)| p == &pre || p.starts_with(&format!("{}/", pre)))
        .collect();
    if inside.is_empty() {
        eprintln!("grove doc: no source files under '{}' — `zest grove map` lists the modules this repo has", target);
        return 1;
    }

    let g = query::build_graph(pairs);
    let defs = query::find_all_defs(pairs);
    // The same edge filter the module graph uses. Without it a name-keyed graph reports
    // that this module depends on every crate that happens to define a `run`, and calls
    // `stdout` one of its busiest symbols.
    let attrib = crate::map::Attribution::build(pairs, &g, &defs);
    let mut homes: HashMap<&str, HashSet<&str>> = HashMap::new();
    for d in &defs {
        homes.entry(d.name.as_str()).or_default().insert(module_of(&d.path));
    }
    let docs = query::all_symbol_docs(pairs);
    let files: HashSet<&str> = inside.iter().map(|(p, _, _)| p.as_str()).collect();
    let lines: usize = inside.iter().map(|(_, s, _)| s.lines().count()).sum();

    // Symbols defined inside the target, and the subset that is public.
    let mine: Vec<&query::SymbolDoc> = docs
        .iter()
        .filter(|d| !d.is_proto && files.contains(d.path.as_str()))
        .collect();
    let mut exposed: Vec<(&query::SymbolDoc, usize)> = mine
        .iter()
        .filter(|d| d.exported)
        .map(|d| (*d, if attrib.has(&d.name) { g.callers(&d.name).len() } else { 0 }))
        .collect();
    exposed.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.name.cmp(&b.0.name)));
    exposed.dedup_by(|a, b| a.0.name == b.0.name);

    // Edges crossing the boundary, aggregated by the OTHER side's module.
    let mut out_edges: HashMap<&str, usize> = HashMap::new();
    let mut in_edges: HashMap<&str, usize> = HashMap::new();
    for (from, to, path, _line) in g.edges_all() {
        let _ = from;
        // Unattributable callee (mostly receiver-qualified, or a homonym defined in
        // several modules): counted nowhere rather than counted wrongly.
        if !attrib.has(to) || homes.get(to).map(|m| m.len() > 1).unwrap_or(true) {
            continue;
        }
        let caller_inside = files.contains(path);
        let callee_site = g.def_site(to).map(|(p, _)| p.as_str());
        let callee_inside = callee_site.map(|p| files.contains(p)).unwrap_or(false);
        match (caller_inside, callee_inside) {
            (true, false) => {
                if let Some(p) = callee_site {
                    *out_edges.entry(module_of(p)).or_insert(0) += 1;
                }
            }
            (false, true) => {
                *in_edges.entry(module_of(path)).or_insert(0) += 1;
            }
            _ => {}
        }
    }

    // Busiest and riskiest inside the boundary.
    let mut busiest: Vec<(&str, usize)> = mine
        .iter()
        .filter(|d| attrib.has(&d.name))
        .map(|d| (d.name.as_str(), g.callers(&d.name).len()))
        .filter(|(_, c)| *c > 0)
        .collect();
    busiest.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    busiest.dedup_by(|a, b| a.0 == b.0);

    let mut risky: Vec<(&str, usize, usize)> = defs
        .iter()
        .filter(|d| files.contains(d.path.as_str()))
        .filter(|d| !g.is_test(&d.name))
        .map(|d| {
            let (reach, covered) = g.impact(&d.name);
            (d.name.as_str(), d.lines, if covered { 0 } else { reach.len() })
        })
        .filter(|(_, l, uncovered_reach)| *l >= 25 && *uncovered_reach > 0)
        .collect();
    risky.sort_by(|a, b| (b.1 * b.2).cmp(&(a.1 * a.2)));
    risky.dedup_by(|a, b| a.0 == b.0);

    let mentions = docs_mentioning(&files);
    let history = if peel::git::in_repo() { peel::git::log_path(&pre, 3, None) } else { Vec::new() };
    let undocumented = exposed.iter().filter(|(d, _)| d.doc.is_none()).count();

    if opts.json {
        emit_json(&pre, inside.len(), lines, &exposed, &out_edges, &in_edges, &busiest, &risky, &mentions);
        return 0;
    }

    let budget = opts.budget.min(10);
    println!("╭─ GROVE DOC · {}/  ({} files · {} lines) ─────────────────", pre, inside.len(), lines);

    if exposed.is_empty() {
        println!("│ EXPOSES  nothing marked public — in this language every definition is reachable from outside");
    } else {
        println!("│ EXPOSES  {} public symbol(s), {} undocumented", exposed.len(), undocumented);
        let (shown, more) = cap(&exposed, budget);
        for (d, callers) in shown {
            let mark = if d.doc.is_some() { " " } else { "!" };
            println!("│        {} {}  ({}:{})  {} caller(s)", mark, d.name, d.path, d.line, callers);
        }
        if more > 0 {
            println!("│          … +{} more (`zest grove api {}`)", more, pre);
        }
    }

    println!("│ DEPENDS  {}", edge_line(&out_edges, "nothing outside this directory"));
    println!("│ USED BY  {}", edge_line(&in_edges, "nothing outside this directory — it is a leaf"));

    if !busiest.is_empty() {
        let (shown, more) = cap(&busiest, 8);
        let s: Vec<String> = shown.iter().map(|(n, c)| format!("{} ({})", n, c)).collect();
        println!("│ BUSIEST  {}{}", s.join(" · "), tail(more));
        println!("│          (n) = direct call sites anywhere in the repo");
    }

    if risky.is_empty() {
        println!("│ RISK     none — every big function here is covered by a test");
    } else {
        let (shown, more) = cap(&risky, 4);
        for (i, (n, l, reach)) in shown.iter().enumerate() {
            let label = if i == 0 { "RISK    " } else { "        " };
            println!("│ {} {}  {}L · {} reach it · NO covering test", label, n, l, reach);
        }
        if more > 0 {
            println!("│          … +{} more", more);
        }
    }

    if mentions.is_empty() {
        println!("│ DOCS     no markdown in this repo mentions these files — this dossier is the first");
    } else {
        let (shown, more) = cap(&mentions, 4);
        println!("│ DOCS     already described in: {}{}", shown.join(", "), tail(more));
    }

    for (i, c) in history.iter().enumerate() {
        let label = if i == 0 { "CHANGED " } else { "        " };
        println!("│ {} {}  {}  {}", label, c.short, c.date, c.subject);
    }

    println!("├─ WRITE IT ────────────────────────────────────────");
    for line in hints(&pre, &exposed, undocumented, &in_edges, &risky, &mentions) {
        println!("│ • {}", line);
    }
    println!("╰──────────────────────────────────────────────────");
    0
}

fn edge_line(edges: &HashMap<&str, usize>, empty: &str) -> String {
    if edges.is_empty() {
        return empty.to_string();
    }
    let mut v: Vec<(&&str, &usize)> = edges.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    v.iter().take(6).map(|(m, n)| format!("{}({})", m, n)).collect::<Vec<_>>().join(" · ")
}

/// Markdown files that already name one of these source files — the documents to extend
/// rather than duplicate.
fn docs_mentioning(files: &HashSet<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for md in crate::check::tracked_markdown() {
        if let Ok(src) = std::fs::read_to_string(&md) {
            if files.iter().any(|f| src.contains(*f)) {
                out.push(md);
            }
        }
    }
    out.sort();
    out
}

fn tail(more: usize) -> String {
    if more == 0 {
        String::new()
    } else {
        format!(" … +{} more", more)
    }
}

fn hints(
    module: &str,
    exposed: &[(&query::SymbolDoc, usize)],
    undocumented: usize,
    in_edges: &HashMap<&str, usize>,
    risky: &[(&str, usize, usize)],
    mentions: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some((d, callers)) = exposed.first() {
        out.push(format!(
            "open with what {} is FOR. Its most-used entry is `{}` ({} call sites) — if one sentence explains that, it explains the module.",
            module, d.name, callers
        ));
    }
    if !in_edges.is_empty() {
        let mut v: Vec<(&&str, &usize)> = in_edges.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        out.push(format!(
            "its contract is what `{}` expects of it — read those call sites before describing the boundary.",
            v[0].0
        ));
    }
    if undocumented > 0 {
        out.push(format!(
            "{} public symbol(s) here carry no doc block — `zest grove doc <symbol>` for each, and `zest grove api {}` for the list.",
            undocumented, module
        ));
    }
    if let Some((n, _, _)) = risky.first() {
        out.push(format!(
            "say what `{}` is trusted to do: it is long, widely reached and untested, so the prose is the only spec it has.",
            n
        ));
    }
    if let Some(m) = mentions.first() {
        out.push(format!("{} already describes these files — extend it instead of starting a rival document.", m));
    }
    out.push("when the text is written, prove it: `zest grove check <file.md>`.".to_string());
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_json(
    module: &str,
    files: usize,
    lines: usize,
    exposed: &[(&query::SymbolDoc, usize)],
    out_edges: &HashMap<&str, usize>,
    in_edges: &HashMap<&str, usize>,
    busiest: &[(&str, usize)],
    risky: &[(&str, usize, usize)],
    mentions: &[String],
) {
    let j = pith::output::jstr;
    let ex: Vec<String> = exposed
        .iter()
        .map(|(d, c)| {
            format!(
                r#"{{"symbol":{},"path":{},"line":{},"documented":{},"callers":{}}}"#,
                j(&d.name), j(&d.path), d.line, d.doc.is_some(), c
            )
        })
        .collect();
    let edges = |m: &HashMap<&str, usize>| -> String {
        let mut v: Vec<(&&str, &usize)> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        v.iter().map(|(k, n)| format!(r#"{{"module":{},"edges":{}}}"#, j(k), n)).collect::<Vec<_>>().join(",")
    };
    println!(
        r#"{{"module":{},"files":{},"lines":{},"exposes":[{}],"depends_on":[{}],"used_by":[{}],"busiest":[{}],"risk":[{}],"documented_in":[{}]}}"#,
        j(module),
        files,
        lines,
        ex.join(","),
        edges(out_edges),
        edges(in_edges),
        busiest.iter().map(|(n, c)| format!(r#"{{"symbol":{},"callers":{}}}"#, j(n), c)).collect::<Vec<_>>().join(","),
        risky.iter().map(|(n, l, r)| format!(r#"{{"symbol":{},"lines":{},"reach":{}}}"#, j(n), l, r)).collect::<Vec<_>>().join(","),
        mentions.iter().map(|m| j(m)).collect::<Vec<_>>().join(","),
    );
}

