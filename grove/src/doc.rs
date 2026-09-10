//! `grove doc <symbol>` — every fact needed to document one symbol, and no prose.
//!
//! The division of labour is deliberate. Writing good documentation needs judgement, so
//! the agent does that. What the agent CANNOT do cheaply is establish the facts: what
//! the signature really is today, what the existing doc block actually says, which state
//! the function mutates versus merely reads, and — the expensive one — what real callers
//! pass it. Those are the sentences documentation gets wrong, and every one of them is
//! derivable from the AST and git.
//!
//! So this prints the dossier, verbatim and sourced, and stops. Nothing here is
//! generated text; every line can be traced back to a `path:line`.

use pith::model::Opts;
use pith::query::Cmd;
use pith::query::{self, Graph};

use crate::cap;

type Files = Vec<(String, String, pith::lang::Lang)>;

/// How many real call sites to show as usage. Enough to see the shape of the argument
/// list, few enough to stay a dossier and not a `refs` dump.
const USAGE_SITES: usize = 5;

pub fn run(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    // A directory (or a path prefix that matches files) asks the same question one
    // altitude up — what is this module FOR — and that dossier is a different set of
    // facts, so it has its own emitter.
    if crate::moddoc::looks_like_path(sym, pairs) {
        return crate::moddoc::run(pairs, sym, opts);
    }
    let docs = query::symbol_doc(pairs, sym);
    let g = query::build_graph(pairs);

    let def = docs.iter().find(|d| !d.is_proto).or_else(|| docs.first());
    if def.is_none() && g.def_site(sym).is_none() {
        eprintln!("grove doc: '{}' has no definition here — check the name with `zest pith symbols {}`", sym, sym);
        return 1;
    }

    let callers = g.callers(sym);
    let callees = g.callees(sym);
    let (reach, covered) = g.impact(sym);
    let writes = one_line_hits(pairs, Cmd::Writes(sym.to_string()), opts);
    let usage = call_sites(pairs, sym, opts);
    // `impact` returns node keys — ask about the key, print the plain name.
    let tests: Vec<String> =
        reach.iter().filter(|(n, _)| g.is_test(n)).map(|(n, _)| query::name_of(n).to_string()).collect();
    let last = last_commit(def.map(|d| d.path.as_str()), sym);

    if opts.json {
        emit_json(sym, def, &callers, &callees, &usage, &writes, &tests, reach.len(), covered, &last);
    } else {
        emit_text(sym, def, &g, &callers, &callees, &usage, &writes, &tests, reach.len(), covered, &last);
    }
    0
}

/// One verbatim source line per hit for a pith command, budget-capped. The same engine
/// `pith writes`/`pith calls` drive, called directly so the dossier and the standalone
/// verbs can never disagree.
fn one_line_hits(pairs: &Files, cmd: Cmd, opts: &Opts) -> Vec<(String, usize, String)> {
    let prep = query::prepare(cmd);
    let mut out = Vec::new();
    for (label, src, lang) in pairs {
        for h in query::search_file(label, src, *lang, &prep, opts) {
            out.push((h.path, h.line, h.text));
        }
    }
    out
}

/// Real call sites of `sym`, each as `path:line: <the line as written>`. These are the
/// usage examples — the only ones that are guaranteed to compile, because they are in
/// the tree.
fn call_sites(pairs: &Files, sym: &str, opts: &Opts) -> Vec<(String, usize, String)> {
    one_line_hits(pairs, Cmd::Calls(sym.to_string()), opts)
}

/// Subject + date of the commit that last touched the symbol's file — the intent behind
/// the code, which the code itself never states. Empty outside a git repo.
fn last_commit(path: Option<&str>, _sym: &str) -> Option<peel::git::Commit> {
    let path = path?;
    if !peel::git::in_repo() {
        return None;
    }
    peel::git::log_path(path, 1, None).into_iter().next()
}

#[allow(clippy::too_many_arguments)]
fn emit_text(
    sym: &str,
    def: Option<&query::SymbolDoc>,
    g: &Graph,
    callers: &[(String, String, usize)],
    callees: &[(String, String, usize)],
    usage: &[(String, usize, String)],
    writes: &[(String, usize, String)],
    tests: &[String],
    reach: usize,
    covered: bool,
    last: &Option<peel::git::Commit>,
) {
    let site = def
        .map(|d| format!("{}:{}", d.path, d.line))
        .or_else(|| g.def_site(sym).map(|(p, l)| format!("{}:{}", p, l)))
        .unwrap_or_default();
    println!("╭─ GROVE DOC · {}  ({}) ─────────────────", sym, site);

    if let Some(d) = def {
        println!("│ SIG      {}", d.sig);
        if d.params.is_empty() {
            println!("│ PARAMS   (none)");
        } else {
            println!("│ PARAMS   {}", d.params.join(", "));
        }
        match &d.doc {
            Some(doc) => {
                println!("│ DOC      (existing — rewrite or extend, don't duplicate)");
                for line in doc.lines() {
                    println!("│   {}", line);
                }
            }
            None => println!("│ DOC      NONE — this symbol is undocumented"),
        }
    }

    if callees.is_empty() {
        println!("│ CALLS    (nothing — a leaf)");
    } else {
        let (shown, more) = cap(callees, 15);
        let names: Vec<&str> = shown.iter().map(|(n, _, _)| n.as_str()).collect();
        println!("│ CALLS    {}{}", names.join(", "), tail(more));
    }

    if writes.is_empty() {
        println!("│ WRITES   (no mutation of a symbol by this name)");
    } else {
        let (shown, more) = cap(writes, 5);
        for (i, (p, l, t)) in shown.iter().enumerate() {
            let label = if i == 0 { "WRITES  " } else { "        " };
            println!("│ {} {}:{}: {}", label, p, l, t);
        }
        if more > 0 {
            println!("│          … +{} more", more);
        }
    }

    if usage.is_empty() {
        println!("│ USAGE    no call site in this tree — document it as API, not as an internal helper");
    } else {
        let (shown, more) = cap(usage, USAGE_SITES);
        for (i, (p, l, t)) in shown.iter().enumerate() {
            let label = if i == 0 { "USAGE   " } else { "        " };
            println!("│ {} {}:{}: {}", label, p, l, t);
        }
        if more > 0 {
            println!("│          … +{} more call sites", more);
        }
    }

    if callers.is_empty() {
        println!("│ CALLERS  (none direct)");
    } else {
        let (shown, more) = cap(callers, 8);
        let s: Vec<String> = shown.iter().map(|(n, p, l)| format!("{} ({}:{})", n, p, l)).collect();
        println!("│ CALLERS  {}{}", s.join(", "), tail(more));
    }

    println!(
        "│ BLAST    {} functions reach it · {}",
        reach,
        if covered { "covered by a test" } else { "NO covering test" }
    );
    if !tests.is_empty() {
        let (shown, more) = cap(tests, 5);
        println!("│ TESTS    {}{}", shown.join(", "), tail(more));
        println!("│          (these define the behaviour — document what they assert)");
    }
    if let Some(c) = last {
        println!("│ CHANGED  {}  {}  {}", c.short, c.date, c.subject);
    }

    println!("├─ WRITE IT ────────────────────────────────────────");
    for line in write_hints(def, usage, tests, covered, reach) {
        println!("│ • {}", line);
    }
    println!("╰──────────────────────────────────────────────────");
}

/// What to actually put in the doc, derived from what the dossier just showed. Hints,
/// not prose: each one points at a fact above and says what to do with it.
fn write_hints(
    def: Option<&query::SymbolDoc>,
    usage: &[(String, usize, String)],
    tests: &[String],
    covered: bool,
    reach: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    match def.and_then(|d| d.doc.as_ref()) {
        Some(_) => out.push("a doc block already exists — say what it does NOT: the invariant, the failure mode, why it is shaped this way.".to_string()),
        None => out.push("undocumented — open with one sentence on what it is FOR, not what it does line by line.".to_string()),
    }
    if let Some(d) = def {
        if !d.params.is_empty() {
            out.push(format!(
                "document every parameter or none: {} — `zest grove check` flags a doc that names a parameter the signature no longer has.",
                d.params.join(", ")
            ));
        }
    }
    if !usage.is_empty() {
        out.push("the USAGE lines above are real call sites — copy one as the example instead of inventing a snippet that has never compiled.".to_string());
    }
    if !tests.is_empty() {
        // Name the first and count the rest: the DECIDE block is an instruction, not a
        // second listing of the TESTS row above it.
        let more = if tests.len() > 1 { format!(" (+{} more)", tests.len() - 1) } else { String::new() };
        out.push(format!(
            "{}{} covers this — `zest pith show {}` and document what it asserts; that is the behavioural spec.",
            tests[0], more, tests[0]
        ));
    } else if !covered && reach > 0 {
        out.push("no covering test: whatever you write about this behaviour is unverified. Say what you checked, or add the test first.".to_string());
    }
    out.push("when the text is written, prove it: `zest grove check <file.md>` — exit 1 means a symbol you cited does not exist.".to_string());
    out
}

fn tail(more: usize) -> String {
    if more == 0 {
        String::new()
    } else {
        format!(" … +{} more", more)
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_json(
    sym: &str,
    def: Option<&query::SymbolDoc>,
    callers: &[(String, String, usize)],
    callees: &[(String, String, usize)],
    usage: &[(String, usize, String)],
    writes: &[(String, usize, String)],
    tests: &[String],
    reach: usize,
    covered: bool,
    last: &Option<peel::git::Commit>,
) {
    let j = pith::output::jstr;
    let sites = |v: &[(String, usize, String)], n: usize| -> String {
        v.iter()
            .take(n)
            .map(|(p, l, t)| format!(r#"{{"at":{},"line":{}}}"#, j(&format!("{}:{}", p, l)), j(t)))
            .collect::<Vec<_>>()
            .join(",")
    };
    let names = |v: &[(String, String, usize)]| -> String {
        v.iter()
            .map(|(n, p, l)| format!(r#"{{"name":{},"at":{}}}"#, j(n), j(&format!("{}:{}", p, l))))
            .collect::<Vec<_>>()
            .join(",")
    };
    println!(
        r#"{{"symbol":{},"site":{},"sig":{},"params":[{}],"doc":{},"calls":[{}],"callers":[{}],"usage":[{}],"writes":[{}],"tests":[{}],"reach":{},"tested":{},"last_commit":{}}}"#,
        j(sym),
        j(&def.map(|d| format!("{}:{}", d.path, d.line)).unwrap_or_default()),
        j(def.map(|d| d.sig.as_str()).unwrap_or("")),
        def.map(|d| d.params.iter().map(|p| j(p)).collect::<Vec<_>>().join(",")).unwrap_or_default(),
        def.and_then(|d| d.doc.as_deref()).map(j).unwrap_or_else(|| "null".to_string()),
        callees.iter().map(|(n, _, _)| j(n)).collect::<Vec<_>>().join(","),
        names(callers),
        sites(usage, USAGE_SITES),
        sites(writes, 5),
        tests.iter().map(|t| j(t)).collect::<Vec<_>>().join(","),
        reach,
        covered,
        last.as_ref()
            .map(|c| format!(r#"{{"sha":{},"date":{},"subject":{}}}"#, j(&c.short), j(&c.date), j(&c.subject)))
            .unwrap_or_else(|| "null".to_string()),
    );
}
