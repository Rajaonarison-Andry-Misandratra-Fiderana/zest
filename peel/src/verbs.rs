//! The four verbs. Each one prints a verdict line first, evidence after.

use crate::git::{self, Commit};
use crate::{caller_files, json_escape, locate};

/// Shared knobs.
pub struct Opts {
    pub json: bool,
    pub limit: usize,
    pub since: Option<String>,
    pub good: Option<String>,
    pub bad: Option<String>,
    pub test: Option<String>,
    pub symbol: Option<String>,
    pub max_steps: usize,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            json: false,
            limit: 10,
            since: None,
            good: None,
            bad: None,
            test: None,
            symbol: None,
            max_steps: 12,
        }
    }
}

fn no_repo() -> i32 {
    eprintln!("peel: not a git work tree");
    2
}

// ── when ────────────────────────────────────────────────────────────────────

/// `when <symbol>` — the commits that changed THIS SYMBOL's lines, newest first,
/// with the age of the newest one as the verdict. The first question after "it
/// broke": is this code even new?
pub fn when(sym: &str, o: &Opts) -> i32 {
    if !git::in_repo() {
        return no_repo();
    }
    let Some(r) = locate(sym) else {
        eprintln!("peel when: no definition of '{}' found", sym);
        return 1;
    };
    let mut log = git::log_range(&r.path, r.start, r.end, o.limit);
    let mut precise = true;
    if log.is_empty() {
        // The definition moved or the file was renamed: line-precise history is
        // gone, whole-file history is still an answer — flagged as the weaker one.
        log = git::log_path(&r.path, o.limit, None);
        precise = false;
    }
    if log.is_empty() {
        eprintln!("peel when: no history for {} ({})", sym, r.path);
        return 1;
    }
    if o.json {
        println!(
            r#"{{"symbol":"{}","file":"{}","lines":[{},{}],"line_precise":{},"commits":[{}]}}"#,
            json_escape(sym),
            json_escape(&r.path),
            r.start,
            r.end,
            precise,
            log.iter().map(commit_json).collect::<Vec<_>>().join(",")
        );
        return 0;
    }
    let head = &log[0];
    println!(
        "{} ({}:{}-{}) last changed {} — {} {}",
        sym, r.path, r.start, r.end, head.age, head.short, head.subject
    );
    if !precise {
        println!("  (file history: the definition moved or was renamed, lines are not comparable)");
    }
    for c in &log {
        println!("  {}  {}  {:<12}  {}", c.short, c.date, trunc(&c.author, 12), c.subject);
    }
    0
}

// ── blame ───────────────────────────────────────────────────────────────────

/// `blame <symbol>` — who owns the symbol's lines TODAY, by commit, most lines
/// first. `when` says what happened to it; this says what is still standing.
pub fn blame(sym: &str, o: &Opts) -> i32 {
    if !git::in_repo() {
        return no_repo();
    }
    let Some(r) = locate(sym) else {
        eprintln!("peel blame: no definition of '{}' found", sym);
        return 1;
    };
    let mut counts = git::blame_range(&r.path, r.start, r.end);
    if counts.is_empty() {
        eprintln!("peel blame: no blame for {} ({}) — untracked?", sym, r.path);
        return 1;
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    let total: usize = counts.iter().map(|(_, n)| n).sum();
    let rows: Vec<(Commit, usize)> = counts
        .iter()
        .take(o.limit)
        .filter_map(|(sha, n)| git::show(sha).map(|c| (c, *n)))
        .collect();
    if rows.is_empty() {
        return 1;
    }
    if o.json {
        let items: Vec<String> = rows
            .iter()
            .map(|(c, n)| {
                format!(
                    r#"{{"commit":"{}","lines":{},"pct":{},"date":"{}","age":"{}","author":"{}","subject":"{}"}}"#,
                    c.short,
                    n,
                    n * 100 / total.max(1),
                    c.date,
                    json_escape(&c.age),
                    json_escape(&c.author),
                    json_escape(&c.subject)
                )
            })
            .collect();
        println!(
            r#"{{"symbol":"{}","file":"{}","lines":{},"owners":[{}]}}"#,
            json_escape(sym),
            json_escape(&r.path),
            total,
            items.join(",")
        );
        return 0;
    }
    let (top, n) = &rows[0];
    println!(
        "{} ({} lines) — {}% still from {} {} ({})",
        sym,
        total,
        n * 100 / total.max(1),
        top.short,
        top.age,
        trunc(&top.subject, 48)
    );
    for (c, n) in &rows {
        println!(
            "  {:>3}%  {}  {}  {:<12}  {}",
            n * 100 / total.max(1),
            c.short,
            c.date,
            trunc(&c.author, 12),
            c.subject
        );
    }
    0
}

// ── suspects ────────────────────────────────────────────────────────────────

struct Suspect {
    c: Commit,
    score: i32,
    why: Vec<String>,
}

/// `suspects <symbol>` — rank the recent commits by how likely they are to be the
/// cause, WITHOUT running anything. The cheap first pass: a commit that rewrote
/// the symbol's own lines yesterday outranks one that touched a caller's file last
/// month, and the ranking is the same information a bisect would take minutes to
/// confirm. Run `regress` when the top suspect has to be proven.
pub fn suspects(sym: &str, o: &Opts) -> i32 {
    if !git::in_repo() {
        return no_repo();
    }
    let Some(r) = locate(sym) else {
        eprintln!("peel suspects: no definition of '{}' found", sym);
        return 1;
    };
    let callers = caller_files(sym);
    let window = o.limit.max(20) * 3;
    let commits = match o.since.as_deref() {
        Some(s) => git::log_since(s, window),
        None => git::log_path(".", window, None),
    };
    let mut ranked: Vec<Suspect> = Vec::new();
    for (idx, c) in commits.iter().enumerate() {
        let files = git::files_of(&c.sha);
        if files.is_empty() {
            continue; // merge commit with no diff of its own
        }
        let mut score = 0;
        let mut why = Vec::new();
        let touched_file = files.iter().any(|(f, _, _)| *f == r.path);
        if touched_file {
            score += 20;
            why.push(format!("touches {}", short_path(&r.path)));
            if git::touches_range(&c.sha, &r.path, r.start, r.end) {
                score += 60;
                why.insert(0, format!("edits {}() itself", sym));
            }
        }
        let hit_callers: Vec<&String> =
            callers.iter().filter(|cf| files.iter().any(|(f, _, _)| f == *cf)).collect();
        if !hit_callers.is_empty() {
            score += 15;
            why.push(format!("touches {} caller file(s)", hit_callers.len()));
        }
        if score == 0 {
            continue; // unrelated commit: not a suspect, not noise in the list
        }
        // Recency: the newest commit in the window gets +12, decaying to 0.
        score += (12 - (idx as i32 * 12 / window.max(1) as i32)).max(0);
        // Size: a 2000-line commit is a worse lead than a 5-line one, not a better
        // one — it is harder to read, and it is usually a merge or a sweep.
        let churn: u32 = files.iter().map(|(_, a, d)| a + d).sum();
        if churn <= 40 {
            score += 8;
            why.push(format!("small ({} lines)", churn));
        } else if churn > 600 {
            score -= 8;
            why.push(format!("large ({} lines)", churn));
        }
        ranked.push(Suspect { c: c.clone(), score, why });
    }
    ranked.sort_by(|a, b| b.score.cmp(&a.score));
    ranked.truncate(o.limit);
    if ranked.is_empty() {
        if o.json {
            println!(r#"{{"symbol":"{}","suspects":[]}}"#, json_escape(sym));
        } else {
            println!("{}: no commit in the window touches it or its callers", sym);
        }
        return 1;
    }
    if o.json {
        let items: Vec<String> = ranked
            .iter()
            .map(|s| {
                format!(
                    r#"{{"commit":"{}","score":{},"date":"{}","age":"{}","author":"{}","subject":"{}","why":["{}"]}}"#,
                    s.c.short,
                    s.score,
                    s.c.date,
                    json_escape(&s.c.age),
                    json_escape(&s.c.author),
                    json_escape(&s.c.subject),
                    s.why.iter().map(|w| json_escape(w)).collect::<Vec<_>>().join("\",\"")
                )
            })
            .collect();
        println!(
            r#"{{"symbol":"{}","file":"{}","suspects":[{}]}}"#,
            json_escape(sym),
            json_escape(&r.path),
            items.join(",")
        );
        return 0;
    }
    let top = &ranked[0];
    println!(
        "{}: prime suspect {} ({}) — {}",
        sym,
        top.c.short,
        top.c.age,
        trunc(&top.c.subject, 56)
    );
    for s in &ranked {
        println!(
            "  {:>3}  {}  {}  {:<12}  {}",
            s.score,
            s.c.short,
            s.c.date,
            trunc(&s.c.author, 12),
            trunc(&s.c.subject, 44)
        );
        println!("        ┆ {}", s.why.join(", "));
    }
    println!("  → prove it: peel regress --test '<cmd that fails today>' --symbol {}", sym);
    0
}

// ── regress ─────────────────────────────────────────────────────────────────

fn run_test(cmd: &str) -> bool {
    std::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// `regress --test '<cmd>'` — the whole bisect, driverless.
///
/// The part that costs a human ten minutes is not the bisect, it is setting it up:
/// finding a commit where the thing still worked, remembering the good/bad
/// polarity, and getting back out of the bisect afterwards. So: the known-good
/// commit is found by walking back in powers of two until the test passes, the
/// bisect is run with `git bisect run`, the tree is always restored, and the
/// culprit is printed with the hunks it landed in the symbol.
pub fn regress(o: &Opts) -> i32 {
    if !git::in_repo() {
        return no_repo();
    }
    let Some(test) = o.test.clone() else {
        eprintln!("peel regress: --test '<command>' is required (exit 0 = good, non-zero = bad)");
        return 2;
    };
    if git::is_dirty() {
        eprintln!("peel regress: the work tree is dirty — a bisect checks commits out and would take your changes with it. Commit or stash first.");
        return 2;
    }
    let bad = o.bad.clone().unwrap_or_else(|| "HEAD".to_string());
    let restore = git::current_ref();

    // 0. The test must actually fail at `bad`, or the run proves nothing.
    if run_test(&test) {
        if o.json {
            println!(r#"{{"verdict":"passes","at":"{}"}}"#, json_escape(&git::head()));
        } else {
            println!("the test PASSES at {} — nothing to bisect", git::head());
        }
        return 1;
    }

    // 1. Known-good: given, or found by doubling back until the test passes.
    let good = match o.good.clone() {
        Some(g) => g,
        None => {
            // Every probe is resolved against the ORIGINAL head, and to a concrete sha
            // BEFORE the checkout. Both matter: once a probe is checked out, HEAD is
            // detached at it, so a later `HEAD~n` — or a re-resolution of the same
            // `HEAD~n` — counts back from the probe instead of from where the run
            // started. That silently recorded a known-good commit twice as far back as
            // the one actually tested, and bisected the wrong range.
            let base = git::head();
            let mut found = None;
            let mut step = 1usize;
            let mut deepest = 0usize;
            for _ in 0..o.max_steps {
                let rev = format!("{}~{}", base, step);
                let Some(sha) = git::run(&["rev-parse", "--verify", &rev]).map(|s| s.trim().to_string()) else {
                    break; // walked past the root commit
                };
                let (ok, _) = git::run_status(&["checkout", "--quiet", &sha]);
                if !ok {
                    break;
                }
                deepest = step;
                let passes = run_test(&test);
                if !o.json {
                    println!("  probe HEAD~{:<6} {}", step, if passes { "GOOD" } else { "bad" });
                }
                if passes {
                    found = Some(sha);
                    break;
                }
                step *= 2;
            }
            let _ = git::run_status(&["checkout", "--quiet", &restore]);
            match found {
                Some(g) => g,
                None => {
                    if o.json {
                        println!(r#"{{"verdict":"no-good-commit","probed":{}}}"#, deepest);
                    } else {
                        // Report how far it actually got, not how far it was allowed to:
                        // the walk stops early at the root commit, and claiming a depth
                        // that was never probed sends the caller after a wrong --good.
                        println!("no good commit as far back as HEAD~{} — the test never passed going back; widen with --max-steps or pass --good <rev>", deepest);
                    }
                    return 1;
                }
            }
        }
    };

    // 2. The bisect itself. `git bisect run` does the walking; peel only reads the
    //    verdict and always resets, including on a failed run.
    let _ = git::run_status(&["bisect", "start", &bad, &good]);
    let (_, out) = git::run_status(&["bisect", "run", "sh", "-c", &test]);
    // git quotes the term in newer versions ("is the first 'bad' commit") and did not in
    // older ones. Matching the sentence literally meant the culprit line was never
    // recognised on a modern git and every run reported "inconclusive" — so match the
    // parts, not the punctuation.
    let culprit = out
        .lines()
        .find(|l| l.contains("is the first") && l.contains("bad") && l.contains("commit"))
        .and_then(|l| l.split_whitespace().next())
        .filter(|s| s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|s| s.to_string());
    let _ = git::run_status(&["bisect", "reset"]);
    let _ = git::run_status(&["checkout", "--quiet", &restore]);

    let Some(sha) = culprit else {
        if o.json {
            println!(r#"{{"verdict":"inconclusive"}}"#);
        } else {
            println!("bisect inconclusive — the test is probably flaky, or it fails for a reason older than --good");
        }
        return 1;
    };
    let Some(c) = git::show(&sha) else { return 1 };
    let files = git::files_of(&c.sha);
    let churn: u32 = files.iter().map(|(_, a, d)| a + d).sum();

    // 3. Evidence: when the caller named a symbol, show the hunks that landed
    //    inside it — the first thing to read, not the whole commit.
    let mut hunks: Vec<String> = Vec::new();
    if let Some(sym) = o.symbol.as_deref() {
        if let Some(r) = locate(sym) {
            hunks = git::hunks_in_range(&c.sha, &r.path, r.start, r.end);
        }
    }
    if o.json {
        println!(
            r#"{{"verdict":"found","commit":"{}","sha":"{}","date":"{}","age":"{}","author":"{}","subject":"{}","files":{},"churn":{},"hunks":[{}]}}"#,
            c.short,
            c.sha,
            c.date,
            json_escape(&c.age),
            json_escape(&c.author),
            json_escape(&c.subject),
            files.len(),
            churn,
            hunks.iter().map(|h| format!("\"{}\"", json_escape(h))).collect::<Vec<_>>().join(",")
        );
        return 0;
    }
    println!(
        "REGRESSION {} — {} ({}), {} by {}",
        c.short, c.subject, c.date, c.age, c.author
    );
    println!("  {} file(s), {} lines changed", files.len(), churn);
    for (f, a, d) in files.iter().take(8) {
        println!("    +{:<4} -{:<4} {}", a, d, f);
    }
    for h in hunks.iter().take(3) {
        println!("  ┆");
        for l in h.lines().take(24) {
            println!("  ┆ {}", l);
        }
    }
    println!("  show it: git show {}", c.short);
    0
}

// ── helpers ─────────────────────────────────────────────────────────────────

fn commit_json(c: &Commit) -> String {
    format!(
        r#"{{"commit":"{}","date":"{}","age":"{}","author":"{}","subject":"{}"}}"#,
        c.short,
        c.date,
        json_escape(&c.age),
        json_escape(&c.author),
        json_escape(&c.subject)
    )
}

fn short_path(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n.saturating_sub(1)).collect::<String>() + "…"
    }
}
