//! `grove stale` — which documents the code has moved on from.
//!
//! `check` answers "is this sentence false". This answers the question that comes first
//! and is never asked: *which document should I even look at*. A doc is not wrong
//! because it is old; it is suspect because the code it describes changed AFTER it was
//! last written. That is a comparison of two dates git already knows, and nothing in a
//! normal toolchain makes it.
//!
//! For each markdown file: when was the document last touched, and when was the newest
//! commit to the files it cites? A doc whose subject moved last week and whose prose has
//! not moved since March is where documentation debt actually lives — and unlike a
//! REFUTED citation, it survives a rename, because renamed code still resolves.
//!
//! Deliberately not a failure: this exits 0 with findings. "Stale" is a ranking, not a
//! verdict — a stable file's doc can be years old and perfectly true.

use pith::model::Opts;
use pith::query::{self, Graph};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

type Files = Vec<(String, String, pith::lang::Lang)>;

const DAY: i64 = 86_400;

struct Report {
    doc: String,
    doc_epoch: i64,
    behind_days: i64,
    /// The cited files that moved after the doc did, newest first.
    movers: Vec<(String, String, String)>, // path, short sha, subject
    cited: usize,
}

pub fn run(pairs: &Files, args: &[String], opts: &Opts) -> i32 {
    if !peel::git::in_repo() {
        eprintln!("grove stale: not a git repository — staleness is a comparison of two commit dates, and there are none here");
        return 2;
    }
    let targets = if args.is_empty() { crate::check::tracked_markdown() } else { args.to_vec() };
    if targets.is_empty() {
        eprintln!("grove stale: no markdown files given and none tracked by git");
        return 2;
    }

    let g = query::build_graph(pairs);
    let known: HashSet<&str> = pairs.iter().map(|(p, _, _)| p.as_str()).collect();

    let mut reports: Vec<Report> = targets
        .par_iter()
        .filter_map(|doc| {
            let src = std::fs::read_to_string(doc).ok()?;
            let doc_epoch = peel::git::last_commit_epoch(doc)?;
            let cited = cited_files(&src, &g, &known);
            if cited.is_empty() {
                return None;
            }
            let mut movers: Vec<(String, String, String, i64)> = cited
                .iter()
                .filter_map(|f| {
                    let e = peel::git::last_commit_epoch(f)?;
                    if e <= doc_epoch {
                        return None;
                    }
                    let c = peel::git::last_commit_of(f)?;
                    Some((f.clone(), c.short, c.subject, e))
                })
                .collect();
            if movers.is_empty() {
                return None;
            }
            movers.sort_by(|a, b| b.3.cmp(&a.3));
            let newest = movers[0].3;
            Some(Report {
                doc: doc.clone(),
                doc_epoch,
                behind_days: (newest - doc_epoch) / DAY,
                movers: movers.into_iter().map(|(p, s, sub, _)| (p, s, sub)).collect(),
                cited: cited.len(),
            })
        })
        .collect();

    reports.sort_by(|a, b| b.behind_days.cmp(&a.behind_days).then(a.doc.cmp(&b.doc)));

    if opts.json {
        let j = pith::output::jstr;
        for r in &reports {
            let m: Vec<String> = r
                .movers
                .iter()
                .map(|(p, s, sub)| format!(r#"{{"file":{},"commit":{},"subject":{}}}"#, j(p), j(s), j(sub)))
                .collect();
            println!(
                r#"{{"doc":{},"behind_days":{},"cited_files":{},"moved":[{}]}}"#,
                j(&r.doc), r.behind_days, r.cited, m.join(",")
            );
        }
        println!(r#"{{"docs":{},"stale":{}}}"#, targets.len(), reports.len());
        return 0;
    }

    if reports.is_empty() {
        println!("CURRENT  every checked document is newer than the code it cites ({} file(s)).", targets.len());
        return 0;
    }

    println!("╭─ GROVE STALE · {} of {} document(s) behind their code ─────────", reports.len(), targets.len());
    for r in reports.iter().take(opts.budget.max(1)) {
        println!("│");
        println!(
            "│ {}  — {} days behind ({} cited file(s), doc last touched {})",
            r.doc,
            r.behind_days,
            r.cited,
            fmt_date(r.doc_epoch)
        );
        let (shown, more) = crate::cap(&r.movers, 3);
        for (path, sha, subject) in shown {
            println!("│     {} moved in {} \"{}\"", path, sha, subject);
        }
        if more > 0 {
            println!("│     … +{} more cited file(s) newer than the doc", more);
        }
    }
    println!("├─ DECIDE ──────────────────────────────────────────");
    if let Some(worst) = reports.first() {
        println!(
            "│ • re-read {} against {} — that file moved after the prose was last touched.",
            worst.doc,
            worst.movers.first().map(|m| m.0.as_str()).unwrap_or("its subject")
        );
    }
    println!("│ • `zest grove check <file.md>` then proves the sentences; stale ranks WHICH file to check.");
    println!("│ • old is not wrong: a stable file's doc can be years old and still true. This is a ranking, not a verdict.");
    println!("╰──────────────────────────────────────────────────");
    0
}

/// Source files a document actually points at: `path:line` citations, backticked repo
/// paths, markdown links into the tree, and the definition site of every symbol it names.
fn cited_files(src: &str, g: &Graph, known: &HashSet<&str>) -> Vec<String> {
    let mut out: HashSet<String> = HashSet::new();
    let mut seen_sym: HashMap<String, Option<String>> = HashMap::new();
    let mut in_fence = false;
    for line in src.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        for token in crate::check::backticked(line) {
            let head = token.split(':').next().unwrap_or("").trim();
            if known.contains(head) {
                out.insert(head.to_string());
                continue;
            }
            let name = token.trim_end_matches("()");
            if name.is_empty() || name.contains(char::is_whitespace) {
                continue;
            }
            let site = seen_sym
                .entry(name.to_string())
                .or_insert_with(|| g.def_site(name).map(|(p, _)| p.clone()));
            if let Some(p) = site {
                out.insert(p.clone());
            }
        }
        for (target, _) in crate::check::links(line) {
            let file = target.split('#').next().unwrap_or("");
            if known.contains(file) {
                out.insert(file.to_string());
            }
        }
    }
    let mut v: Vec<String> = out.into_iter().collect();
    v.sort();
    v
}

/// YYYY-MM-DD from a unix timestamp, without pulling in a date crate: the only calendar
/// arithmetic here is "which day was that", and it must not drift with the local zone.
fn fmt_date(epoch: i64) -> String {
    let days = epoch / DAY;
    let (mut y, mut d) = (1970i64, days);
    loop {
        let len = if leap(y) { 366 } else { 365 };
        if d < len {
            break;
        }
        d -= len;
        y += 1;
    }
    let months = [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 0usize;
    while m < 12 && d >= months[m] {
        d -= months[m];
        m += 1;
    }
    format!("{:04}-{:02}-{:02}", y, m + 1, d + 1)
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}
