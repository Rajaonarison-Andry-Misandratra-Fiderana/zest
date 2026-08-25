//! File discovery. Honours .gitignore (via the `ignore` crate — ripgrep's walker),
//! restricts to C/C++ translation units and headers, and optionally scopes the set
//! to files changed since a git ref.

use crate::lang::Lang;
use crate::model::Opts;
use ignore::WalkBuilder;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

fn is_supported(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| Lang::EXTS.contains(&e))
        .unwrap_or(false)
}

/// Collect every C/C++ file under `root`, filtered by the run options.
pub fn collect(root: &std::path::Path, opts: &Opts) -> Vec<PathBuf> {
    let since_set = opts.since.as_ref().and_then(|r| changed_since(root, r));

    let mut out = Vec::new();
    for dent in WalkBuilder::new(root).hidden(false).build().flatten() {
        let p = dent.path();
        if !p.is_file() || !is_supported(p) {
            continue;
        }
        if let Some(glob) = &opts.path_glob {
            if !p.to_string_lossy().contains(glob.as_str()) {
                continue;
            }
        }
        if let Some(set) = &since_set {
            let key = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
            if !set.contains(&key) {
                continue;
            }
        }
        out.push(p.to_path_buf());
    }
    out
}

/// Every non-ignored file under `root`, whatever its type — the walk grove needs for
/// evidence that a name exists at all (config, build files, scripts), which the
/// source-only walk above deliberately excludes. Honours .gitignore exactly the same
/// way, so a vendored blob or a build directory is never harvested.
pub fn collect_any(root: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dent in WalkBuilder::new(root).hidden(false).build().flatten() {
        let p = dent.path();
        if p.is_file() {
            out.push(p.to_path_buf());
        }
    }
    out
}

/// Files above this size are skipped: hand-written source is rarely this big, but
/// generated/vendored headers (vmlinux.h, BPF skeletons, vulkan_core.h) are — and a
/// multi-MB file blows tree-sitter parse time while never being a meaningful query
/// target. A single 3 MB file dominates even a parallel walk, so the cap is what keeps
/// the graph fast.
pub const MAX_FILE_BYTES: usize = 512 * 1024;

/// Collect every source file as `(label, source, lang)`, lossy-decoded, size-capped.
/// The input the graph + verbs (verify/apply/history) operate on.
pub fn collect_pairs(root: &std::path::Path, opts: &Opts) -> Vec<(String, String, Lang)> {
    let mut skipped = 0usize;
    let out: Vec<_> = collect(root, opts)
        .iter()
        .filter_map(|p| {
            let lang = Lang::from_path(p)?;
            let bytes = std::fs::read(p).ok()?;
            if bytes.len() > MAX_FILE_BYTES {
                skipped += 1;
                return None;
            }
            let label = p.strip_prefix("./").unwrap_or(p).to_string_lossy().to_string();
            Some((label, String::from_utf8_lossy(&bytes).into_owned(), lang))
        })
        .collect();
    if skipped > 0 {
        eprintln!("pith: {} large file(s) skipped (>{} KB, likely generated/vendored)", skipped, MAX_FILE_BYTES / 1024);
    }
    out
}

/// Absolute paths of files changed since `gitref` (staged, unstaged, and committed
/// diff vs the ref). Returns None if git is unavailable or the ref is unknown, so
/// the caller falls back to a full walk rather than silently searching nothing.
fn changed_since(root: &std::path::Path, gitref: &str) -> Option<HashSet<PathBuf>> {
    let top = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !top.status.success() {
        return None;
    }
    let repo_root = PathBuf::from(String::from_utf8_lossy(&top.stdout).trim().to_string());

    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--name-only", gitref])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut set = HashSet::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.is_empty() {
            continue;
        }
        let abs = repo_root.join(line);
        set.insert(abs.canonicalize().unwrap_or(abs));
    }
    Some(set)
}
