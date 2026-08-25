//! grove — the zest tool that works at the scale of the WHOLE repo.
//!
//! magnus, pith and peel all answer at the scale of one symbol: what is it, who calls
//! it, when did it break. None of them answers the question an agent has in its first
//! thirty seconds in an unfamiliar repo — *what is this codebase* — so the agent falls
//! back to reading the README and grepping around, which is the exact loop zest exists
//! to kill, one altitude up.
//!
//! grove answers it, and then answers its twin: *is what we wrote about this code still
//! true*. Three verbs:
//!
//! `map` — one orientation board: shape, entry points, the module dependency graph
//! (cycles flagged), the load-bearing symbols, the heavy ones, what churns, what is
//! dead, and the one list that says what to DO — big, widely reached, and covered by no
//! test.
//!
//! `doc` — every fact needed to document one symbol: full signature, full doc block,
//! parameters, the state it writes and reads, its callees, real call sites verbatim as
//! usage examples, the tests that cover it, and the commit that last changed it.
//!
//! `doc <path/>` — the same dossier for a whole MODULE: what it exposes, what it leans
//! on, who leans on it, its busiest and riskiest parts, and which documents already
//! describe it.
//!
//! `api` — the public surface, ranked by how much of the tree reaches it and by whether
//! it carries a doc block: what to document, in the order worth documenting it.
//!
//! `stale` — which documents the code has moved on from, by comparing the commit that
//! last touched the prose with the commits that last touched the files it cites. A
//! ranking, not a verdict: old is not the same as wrong.
//!
//! `check` — the proof. Backticked symbols and `path:line` citations in a markdown file
//! are verified against the code; undocumented public API and doc blocks that name
//! parameters the signature no longer has are reported. Exit 1 = the docs lie.
//!
//! grove WRITES NOTHING and generates no prose. There is no model in here: it ranks,
//! compresses and proves, and the agent does the writing. Everything is derived from
//! pith's AST + call graph and peel's git plumbing, so the same question always gives
//! the same answer.
//!
//! Exit codes are the contract: 0 = answered / clean, 1 = nothing found / findings,
//! 2 = usage.

pub mod api;
pub mod check;
pub mod cli;
pub mod doc;
pub mod map;
pub mod moddoc;
pub mod project;
pub mod stale;

/// Repo-relative top-level component of a path — the "module" grove groups by.
/// `pith/src/query.rs` → `pith`. A file at the root is its own module.
pub fn module_of(path: &str) -> &str {
    match path.split_once('/') {
        Some((head, _)) => head,
        None => path,
    }
}

/// Cap a list for display, always announcing what was dropped — grove never truncates
/// silently, same contract as `pith`'s `… +N more`.
pub fn cap<T>(v: &[T], n: usize) -> (&[T], usize) {
    if v.len() > n {
        (&v[..n], v.len() - n)
    } else {
        (v, 0)
    }
}
