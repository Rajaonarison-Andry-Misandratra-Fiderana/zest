//! `grove api` — the public surface of this codebase, grouped by module.
//!
//! Documentation starts with a decision nobody writes down: *what is worth documenting*.
//! `check --api` answers the negative half (which public symbols have no doc block);
//! this answers the whole question — here is what this code exposes, module by module,
//! with the signature, whether it is documented, and how much of the tree depends on it.
//!
//! Two facts make the list ranked rather than alphabetical, because a surface of 300
//! names is a wall unless something says where to start:
//!   * REACH — how many functions reach it. A widely-reached exported symbol is load
//!     bearing whether or not anyone meant it to be API.
//!   * documented — the gap between "exposed" and "explained", which is the actual
//!     backlog.
//!
//! What counts as exported is the language's own rule, not a guess: `pub` in Rust,
//! `export` in JS/TS, a capital letter in Go, `public` in Java and C#, and the absence
//! of a leading underscore in Python and Ruby. C, C++ and PHP have no marker — external
//! linkage is their default — so there the surface is reported as "every definition",
//! which is the honest answer rather than a fabricated one.

use pith::model::Opts;
use pith::query;

use crate::{cap, module_of};

type Files = Vec<(String, String, pith::lang::Lang)>;

struct Entry {
    name: String,
    path: String,
    line: usize,
    sig: String,
    documented: bool,
    /// Functions that reach it — transitive when the name is unique in the tree, direct
    /// callers when it is not. A homonym's transitive reach is the union of every
    /// namesake's, which is a number about the name, not about this symbol.
    reach: usize,
    unique: bool,
}

pub fn run(pairs: &Files, args: &[String], opts: &Opts) -> i32 {
    let filter = args.first().cloned();
    let g = query::build_graph(pairs);
    let docs = query::all_symbol_docs(pairs);
    // Same edge filter the module graph uses: a call written `x.is_empty()` resolves to
    // OUR `is_empty` by name alone, so an unfiltered reach count says a trivial accessor
    // is the most depended-on thing in the repo. Attribution drops the names whose call
    // sites are mostly receiver-qualified, and the count is reported as direct callers
    // for those instead of as a confident lie.
    let defs = query::find_all_defs(pairs);
    let attrib = crate::map::Attribution::build(pairs, &g, &defs);
    // Per-SITE visibility, not the graph's name-keyed set: two modules can each define
    // `run`, one public and one private, and only the definition knows which it is.
    let any_marked = docs.iter().any(|d| d.exported);
    // How many definitions share each name — a homonym's transitive reach is the union
    // of every namesake's, so the number is only meaningful when the name is unique.
    let mut homonyms: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for d in &docs {
        if !d.is_proto {
            *homonyms.entry(d.name.as_str()).or_insert(0) += 1;
        }
    }

    // Candidates first, reach second. Transitive reach is a reverse BFS per symbol, so
    // computing it inline made the pass quadratic in the size of the public surface —
    // fine for the hundred-odd exports of a normal repo, minutes for a workspace that
    // marks everything `pub`. Past the cap, the cheap exact number is reported instead
    // of an expensive one, and the header says which is being shown.
    const EXACT_REACH_MAX: usize = 400;
    let mut entries: Vec<Entry> = Vec::new();
    for d in &docs {
        if d.is_proto || !d.exported {
            continue;
        }
        if let Some(f) = &filter {
            if !d.path.contains(f.as_str()) && !d.name.contains(f.as_str()) {
                continue;
            }
        }
        // Rust `mod x;` and the like are declarations of a namespace, not API entries.
        let flat = d.sig.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.starts_with("mod ") || flat.starts_with("pub mod ") || flat.starts_with("namespace ") {
            continue;
        }
        let unique = homonyms.get(d.name.as_str()).copied().unwrap_or(1) == 1 && attrib.has(&d.name);
        entries.push(Entry {
            name: d.name.clone(),
            path: d.path.clone(),
            line: d.line,
            sig: d.sig.clone(),
            documented: d.doc.is_some(),
            reach: 0,
            unique,
        });
    }
    let transitive = entries.len() <= EXACT_REACH_MAX;
    for e in entries.iter_mut() {
        e.reach = if e.unique && transitive { g.impact(&e.name).0.len() } else { g.callers(&e.name).len() };
        e.unique = e.unique && transitive;
    }
    // Deduplicate: a header + implementation pair is one API entry, not two.
    entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.path.cmp(&b.path)));
    entries.dedup_by(|a, b| a.name == b.name);

    if entries.is_empty() {
        if !any_marked {
            eprintln!("grove api: nothing here marks a public surface — in this language every definition has external linkage, so `zest grove map` (ENTRY) is the closer question");
        } else {
            eprintln!("grove api: no exported symbol matches '{}'", filter.unwrap_or_default());
        }
        return 1;
    }

    // Ranked inside each module: most reached first, then undocumented before
    // documented — the reading order and the writing order at once.
    entries.sort_by(|a, b| {
        module_of(&a.path)
            .cmp(module_of(&b.path))
            .then(b.reach.cmp(&a.reach))
            .then(a.documented.cmp(&b.documented))
            .then(a.name.cmp(&b.name))
    });

    if opts.json {
        emit_json(&entries);
        return 0;
    }
    emit_text(&entries, opts.budget);
    0
}

fn emit_text(entries: &[Entry], budget: usize) {
    let total = entries.len();
    let undoc = entries.iter().filter(|e| !e.documented).count();
    println!("╭─ GROVE API · {} exported · {} undocumented ─────────────────", total, undoc);

    let mut current = "";
    let mut shown = 0usize;
    for e in entries {
        let m = module_of(&e.path);
        if m != current {
            current = m;
            let n = entries.iter().filter(|x| module_of(&x.path) == m).count();
            println!("│");
            println!("│ {}  ({} exported)", m, n);
        }
        if shown >= budget {
            continue;
        }
        shown += 1;
        let mark = if e.documented { " " } else { "!" };
        println!("│ {} {}  ({}:{})", mark, e.name, e.path, e.line);
        println!("│     {}", trim(&e.sig, 110));
        if e.reach > 0 {
            let how = if e.unique { "reach it" } else { "direct callers (name is not unique here)" };
            println!("│     {} {}{}", e.reach, how, if e.documented { "" } else { " · NO doc block" });
        } else if !e.documented {
            println!("│     NO doc block");
        }
    }
    let (_, more) = cap(entries, budget);
    if more > 0 {
        println!("│ … +{} more (raise with --budget, narrow with `grove api <path-or-name>`)", more);
    }
    println!("├─ DECIDE ──────────────────────────────────────────");
    if undoc == 0 {
        println!("│ • every exported symbol here carries a doc block — check the prose is still TRUE with `zest grove check`.");
    } else {
        let worst = entries.iter().filter(|e| !e.documented).max_by_key(|e| e.reach);
        if let Some(w) = worst {
            println!(
                "│ • start with {} — exported, {} functions reach it, and it has no doc block. `zest grove doc {}` gathers the facts.",
                w.name, w.reach, w.name
            );
        }
        println!("│ • `zest grove check --api` fails the build on exactly these, so the gap can be a CI gate rather than a habit.");
    }
    println!("╰──────────────────────────────────────────────────");
}

fn trim(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > n {
        format!("{}…", flat.chars().take(n).collect::<String>())
    } else {
        flat
    }
}

fn emit_json(entries: &[Entry]) {
    let j = pith::output::jstr;
    for e in entries {
        println!(
            r#"{{"symbol":{},"module":{},"path":{},"line":{},"sig":{},"documented":{},"reach":{}}}"#,
            j(&e.name),
            j(module_of(&e.path)),
            j(&e.path),
            e.line,
            j(&e.sig),
            e.documented,
            e.reach
        );
    }
    println!(
        r#"{{"exported":{},"undocumented":{}}}"#,
        entries.len(),
        entries.iter().filter(|e| !e.documented).count()
    );
}

