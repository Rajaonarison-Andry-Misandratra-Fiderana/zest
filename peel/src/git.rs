//! The git plumbing peel needs, and nothing else.
//!
//! Every call is a single `git` invocation with an explicit format, parsed into a
//! struct — never scraped from porcelain output meant for humans. One process per
//! question keeps the whole tool in the tens of milliseconds on a normal repo.

use std::process::{Command, Stdio};

/// One commit, as peel talks about it.
#[derive(Clone, Debug)]
pub struct Commit {
    pub sha: String,
    pub short: String,
    pub date: String,   // YYYY-MM-DD
    pub age: String,    // "3 days ago"
    pub author: String,
    pub subject: String,
}

impl Commit {
    fn parse(line: &str) -> Option<Commit> {
        let mut it = line.split('\x1f');
        let sha = it.next()?.to_string();
        let short = it.next()?.to_string();
        let date = it.next()?.to_string();
        let age = it.next()?.to_string();
        let author = it.next()?.to_string();
        let subject = it.next().unwrap_or("").to_string();
        if sha.is_empty() {
            return None;
        }
        Some(Commit { sha, short, date, age, author, subject })
    }
}

/// `%H %h %ad %ar %an %s`, unit-separated so a subject with any punctuation in it
/// cannot break the parse.
const FMT: &str = "--format=%H%x1f%h%x1f%ad%x1f%ar%x1f%an%x1f%s";

pub fn run(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Run git and keep the exit status — for the commands where "it failed" is data.
pub fn run_status(args: &[&str]) -> (bool, String) {
    match Command::new("git").args(args).stderr(Stdio::null()).output() {
        Ok(o) => (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned()),
        Err(_) => (false, String::new()),
    }
}

/// Is this a git work tree at all? Everything else is meaningless without it.
pub fn in_repo() -> bool {
    run(&["rev-parse", "--is-inside-work-tree"]).map(|s| s.trim() == "true").unwrap_or(false)
}

/// Uncommitted changes present? Bisect checks commits out, so running one over a
/// dirty tree is how work gets lost. peel refuses instead.
pub fn is_dirty() -> bool {
    run(&["status", "--porcelain", "--untracked-files=no"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

pub fn head() -> String {
    run(&["rev-parse", "--short", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Current branch, or the detached-HEAD sha — what a bisect has to restore.
pub fn current_ref() -> String {
    let b = run(&["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
    if b.trim().is_empty() {
        run(&["rev-parse", "HEAD"]).unwrap_or_default().trim().to_string()
    } else {
        b.trim().to_string()
    }
}

pub fn show(sha: &str) -> Option<Commit> {
    let out = run(&["show", "-s", FMT, "--date=short", sha])?;
    Commit::parse(out.lines().next()?)
}

/// Commits touching an explicit LINE RANGE of a file (`git log -L`) — the whole
/// point of peel: file history is noise, a symbol's own lines are the signal.
pub fn log_range(file: &str, start: usize, end: usize, limit: usize) -> Vec<Commit> {
    let range = format!("{},{}:{}", start, end, file);
    let max = format!("--max-count={}", limit);
    run(&["log", "-s", "-L", &range, FMT, "--date=short", &max])
        .map(|o| o.lines().filter_map(Commit::parse).collect())
        .unwrap_or_default()
}

/// Unix timestamp of the last commit touching `path`, or None if git has never seen it.
/// A number rather than a `Commit` because the only question asked of it is "which is
/// newer", and dates as strings do not answer that.
pub fn last_commit_epoch(path: &str) -> Option<i64> {
    let out = run(&["log", "-1", "--format=%ct", "--", path])?;
    out.trim().parse().ok()
}

/// The last commit touching `path` — subject and date, for saying WHAT moved.
pub fn last_commit_of(path: &str) -> Option<Commit> {
    let out = run(&["log", "-1", FMT, "--date=short", "--", path])?;
    Commit::parse(out.lines().next()?)
}

/// The most recent commit whose diff mentions `needle` (`git log -S`), or None if the
/// string has never been in this history. Answers the one question that separates a
/// stale document from an invented one: was this ever true?
pub fn last_commit_mentioning(needle: &str) -> Option<Commit> {
    let pick = format!("-S{}", needle);
    let out = run(&["log", "-s", "--max-count=1", &pick, FMT, "--date=short"])?;
    Commit::parse(out.lines().next()?)
}

/// Commits touching a path (the fallback when the file has no line-precise history:
/// it was renamed, or the definition moved).
pub fn log_path(path: &str, limit: usize, since: Option<&str>) -> Vec<Commit> {
    let max = format!("--max-count={}", limit);
    let mut args: Vec<String> =
        vec!["log".into(), FMT.into(), "--date=short".into(), max];
    if let Some(s) = since {
        args.push(format!("{}..HEAD", s));
    }
    args.push("--".into());
    args.push(path.into());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run(&refs).map(|o| o.lines().filter_map(Commit::parse).collect()).unwrap_or_default()
}

/// Commits in `since..HEAD`, newest first.
pub fn log_since(since: &str, limit: usize) -> Vec<Commit> {
    let max = format!("--max-count={}", limit);
    let range = format!("{}..HEAD", since);
    run(&["log", FMT, "--date=short", &max, &range])
        .map(|o| o.lines().filter_map(Commit::parse).collect())
        .unwrap_or_default()
}

/// Files a commit touched, with its insertion/deletion counts.
pub fn files_of(sha: &str) -> Vec<(String, u32, u32)> {
    let out = match run(&["show", "--numstat", "--format=", sha]) {
        Some(o) => o,
        None => return Vec::new(),
    };
    out.lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            let add = it.next()?.parse().unwrap_or(0);
            let del = it.next()?.parse().unwrap_or(0);
            Some((it.next()?.to_string(), add, del))
        })
        .collect()
}

/// Did `sha` touch the given line range of `file`? Answered from the commit's own
/// patch, so a rename or a moved definition simply reads as "no".
pub fn touches_range(sha: &str, file: &str, start: usize, end: usize) -> bool {
    let out = match run(&["show", "--unified=0", "--format=", sha, "--", file]) {
        Some(o) => o,
        None => return false,
    };
    for line in out.lines() {
        if !line.starts_with("@@") {
            continue;
        }
        // @@ -a,b +c,d @@ — the POST-image span is what "the symbol's lines today" means.
        if let Some(plus) = line.split('+').nth(1) {
            let span = plus.split(' ').next().unwrap_or("");
            let mut it = span.split(',');
            let at: usize = it.next().unwrap_or("0").parse().unwrap_or(0);
            let n: usize = it.next().unwrap_or("1").parse().unwrap_or(1);
            let (lo, hi) = (at, at + n.max(1) - 1);
            if lo <= end && hi >= start {
                return true;
            }
        }
    }
    false
}

/// `git blame` over a line range, reduced to (sha, lines-owned).
pub fn blame_range(file: &str, start: usize, end: usize) -> Vec<(String, usize)> {
    let range = format!("{},{}", start, end);
    let out = match run(&["blame", "--line-porcelain", "-L", &range, "--", file]) {
        Some(o) => o,
        None => return Vec::new(),
    };
    let mut counts: Vec<(String, usize)> = Vec::new();
    for line in out.lines() {
        // A porcelain entry starts with "<sha> <orig-line> <final-line> [n]".
        let sha = match line.split(' ').next() {
            Some(s) if s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit()) => s,
            _ => continue,
        };
        match counts.iter_mut().find(|(s, _)| s == sha) {
            Some((_, n)) => *n += 1,
            None => counts.push((sha.to_string(), 1)),
        }
    }
    counts
}

/// The hunks of `sha` that fall inside a line range, as raw patch text — the actual
/// evidence, capped by the caller.
pub fn hunks_in_range(sha: &str, file: &str, start: usize, end: usize) -> Vec<String> {
    let out = match run(&["show", "--unified=3", "--format=", sha, "--", file]) {
        Some(o) => o,
        None => return Vec::new(),
    };
    let mut hunks = Vec::new();
    let mut cur: Option<(bool, String)> = None;
    for line in out.lines() {
        if line.starts_with("@@") {
            if let Some((keep, body)) = cur.take() {
                if keep {
                    hunks.push(body);
                }
            }
            let mut hit = false;
            if let Some(plus) = line.split('+').nth(1) {
                let span = plus.split(' ').next().unwrap_or("");
                let mut it = span.split(',');
                let at: usize = it.next().unwrap_or("0").parse().unwrap_or(0);
                let n: usize = it.next().unwrap_or("1").parse().unwrap_or(1);
                hit = at <= end && at + n.max(1) > start;
            }
            cur = Some((hit, format!("{}\n", line)));
        } else if let Some((_, body)) = cur.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some((keep, body)) = cur {
        if keep {
            hunks.push(body);
        }
    }
    hunks
}
