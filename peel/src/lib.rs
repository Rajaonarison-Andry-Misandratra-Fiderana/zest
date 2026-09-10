//! peel — the regression finder of the zest set.
//!
//! magnus decides, pith locates in the code, rind looks at the running process.
//! peel looks at TIME: when did this stop working, and which commit did it.
//!
//! It is git, read the way an agent needs it:
//!   * at the SYMBOL level, not the file level — a file's history is noise, the
//!     lines of the function you are chasing are the signal;
//!   * ranked, not dumped — `suspects` scores the recent commits against the
//!     symbol and its callers so the first line is usually the answer;
//!   * driverless — `regress` finds its own known-good commit and runs the whole
//!     bisect itself, then prints the culprit and the hunks that landed in the
//!     symbol, so nothing has to be typed while a bisect is half-finished.
//!
//! Every verb prints a one-line verdict first and the evidence after it, and every
//! verb has `--json`. Exit codes are the contract: 0 found, 1 not found / clean,
//! 2 usage or a refusal (dirty tree, not a repo).

pub mod cli;
pub mod git;
pub mod verbs;

/// Where a symbol lives right now: the ground truth every verb starts from.
#[derive(Clone, Debug)]
pub struct SymRange {
    pub name: String,
    pub path: String,
    pub start: usize,
    pub end: usize,
}

/// Locate a symbol's definition with pith, so peel and pith can never disagree
/// about what "the symbol's lines" means.
pub fn locate(sym: &str) -> Option<SymRange> {
    let opts = pith::model::Opts::default();
    let pairs = pith::walk::collect_pairs(&pith::walk::project_root(), &opts);
    let locs = pith::query::locate_symbol(&pairs, sym);
    let loc = locs.iter().find(|d| !d.is_proto).or_else(|| locs.first())?;
    Some(SymRange {
        name: sym.to_string(),
        path: loc.path.clone(),
        start: loc.start_line,
        end: loc.end_line,
    })
}

/// The files that define the symbol's callers — the second place a regression in
/// `sym` can come from (the call site changed, not the callee).
pub fn caller_files(sym: &str) -> Vec<String> {
    let opts = pith::model::Opts::default();
    let pairs = pith::walk::collect_pairs(&pith::walk::project_root(), &opts);
    let g = pith::query::build_graph(&pairs);
    let mut files: Vec<String> = g.callers(sym).into_iter().map(|(_, p, _)| p).collect();
    files.sort();
    files.dedup();
    files
}

pub fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}
