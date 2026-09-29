//! File discovery. Honours .gitignore (via the `ignore` crate — ripgrep's walker),
//! restricts to C/C++ translation units and headers, and optionally scopes the set
//! to files changed since a git ref.

use crate::lang::Lang;
use crate::model::Opts;
use ignore::WalkBuilder;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

/// Directories that are never a project's own source, whatever the language.
///
/// `.gitignore` normally handles these — but only inside a git repository, and an agent
/// is often dropped into a directory that is not one. Without this, a checkout with a
/// `.venv` alongside it walks twenty thousand third-party files and a one-second query
/// becomes a ten-minute one. Deliberately narrow: only names that are unambiguously
/// dependency or tool caches. `target/`, `build/`, `dist/` and `vendor/` are NOT here —
/// they hold real source often enough that skipping them by name would lose answers.
const NEVER_SOURCE: &[&str] = &[
    ".git", ".hg", ".svn", "node_modules", ".venv", "venv", "__pycache__", ".mypy_cache",
    ".pytest_cache", ".ruff_cache", ".tox", "site-packages", ".next", ".nuxt", ".svelte-kit",
    "bower_components", ".gradle", ".terraform", "Pods", ".cargo", ".rustup", ".stack-work",
    ".dart_tool", ".parcel-cache", ".turbo", ".yarn", ".pnpm-store", ".gems", "DerivedData",
];

/// A walker that ignores what no project owns.
///
/// `hidden(false)` keeps dotted source visible; `require_git(false)` is the fix that
/// matters — the `ignore` crate honours `.gitignore` only inside a repository by
/// default, so a project's own ignore file was being thrown away in exactly the
/// directories that needed it most.
fn walker(root: &std::path::Path) -> ignore::Walk {
    WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|d| {
            !d.file_name().to_str().map(|n| NEVER_SOURCE.contains(&n)).unwrap_or(false)
        })
        .build()
}

/// The directory every walk starts from: the git top-level, expressed RELATIVE to the
/// current one (`.` when they are the same, `../..` from two levels down).
///
/// Answering from the current directory was a silent wrong answer waiting to happen. Run
/// `pith callers foo` from `src/` and the callers in `tests/` are simply not there — not
/// reported as out of scope, just absent, which reads as "nothing calls this" and then as
/// "it is dead". A structural question is about the project, so the project is the scope.
///
/// Relative rather than absolute on purpose: every label a verb prints, and every path
/// `edit` writes to, stays usable from where the caller actually stands.
pub fn project_root() -> PathBuf {
    let out = match Command::new("git").args(["rev-parse", "--show-toplevel"]).output() {
        Ok(o) if o.status.success() => o,
        _ => return PathBuf::from("."),
    };
    let top = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim().to_string());
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(_) => return PathBuf::from("."),
    };
    // How many levels up the toplevel sits. `strip_prefix` the other way round: cwd is
    // always at or below it inside a repo.
    match cwd.strip_prefix(&top) {
        Ok(rel) => {
            let up = rel.components().count();
            if up == 0 {
                PathBuf::from(".")
            } else {
                PathBuf::from(vec![".."; up].join("/"))
            }
        }
        Err(_) => PathBuf::from("."),
    }
}

/// `project_root()`, unless `--here` asked for the current directory instead. The
/// deliberate scope-down: sometimes a subtree really is the question.
pub fn root(opts: &Opts) -> PathBuf {
    if opts.here {
        PathBuf::from(".")
    } else {
        project_root()
    }
}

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
    for dent in walker(root).flatten() {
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
    for dent in walker(root).flatten() {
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
    // Zero parsed files is not "no match" — it is "nothing was searched". Outside a git
    // repo `project_root()` falls back to `.`, so a run from a scratch directory answers
    // "no definition" for every symbol in the project, and that reads as a fact. Say what
    // was actually walked instead, or the false negative is credible.
    if out.is_empty() {
        let shown = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        eprintln!(
            "pith: 0 source files under {} — nothing was searched, so every answer is empty by construction (cd into the project, or drop --path/--since)",
            shown.display()
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Source files come back as (label, text, language); anything unsupported, anything
    /// in a dependency cache, and anything over the size cap is left out.
    #[test]
    fn collect_pairs_reads_supported_source_only() {
        let d = std::env::temp_dir().join("pith_walk_collect_pairs");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::create_dir_all(d.join("node_modules/dep")).unwrap();
        std::fs::write(d.join("src/a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(d.join("src/b.py"), "def b():\n    pass\n").unwrap();
        std::fs::write(d.join("notes.txt"), "not source\n").unwrap();
        std::fs::write(d.join("node_modules/dep/x.js"), "function x() {}\n").unwrap();
        std::fs::write(d.join("src/huge.c"), "/*".to_string() + &"x".repeat(MAX_FILE_BYTES) + "*/\n").unwrap();

        let mut got: Vec<(String, Lang)> = collect_pairs(&d, &Opts::default())
            .into_iter()
            .map(|(label, src, lang)| {
                assert!(!src.is_empty());
                (label.rsplit('/').next().unwrap().to_string(), lang)
            })
            .collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(got, vec![("a.rs".to_string(), Lang::Rust), ("b.py".to_string(), Lang::Py)]);

        let scoped = collect_pairs(&d, &Opts { path_glob: Some("b.py".into()), ..Opts::default() });
        assert_eq!(scoped.len(), 1, "--path narrows the walk");
        let _ = std::fs::remove_dir_all(&d);
    }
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
