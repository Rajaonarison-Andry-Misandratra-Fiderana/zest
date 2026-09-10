//! Tests for the multiplexer itself: dispatch, the bare-symbol shortcut, and the meta
//! commands.
//!
//! Each tool has its own tests; what those cannot catch is a tool that is never reached.
//! A dropped arm in the `match`, a name missing from the completion scripts, or an
//! `install` that stops wiring one of the agent-instruction files all leave every
//! tool-level test green while the product is broken. That is what this file covers.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_zest")
}

const FIXTURE: &str = "int helper(int a) { return a + 1; }\nint main(void) { return helper(1); }\n";

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zest_cli_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("m.c"), FIXTURE).unwrap();
    d
}

fn run(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin()).current_dir(dir).args(args).output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

/// Every tool must be reachable through `zest`. A tool that builds and tests fine is
/// still broken for users if its arm is missing from the dispatch match.
#[test]
fn every_tool_dispatches() {
    let d = workdir("dispatch");
    for (tool, args) in [
        ("pith", vec!["pith", "defs", "helper"]),
        ("magnus", vec!["magnus", "helper"]),
        ("peel", vec!["peel", "--help"]),
        ("rind", vec!["rind", "--help"]),
        ("grove", vec!["grove", "--help"]),
    ] {
        let out = run(&d, &args);
        let code = out.status.code().unwrap_or(-1);
        assert!((0..=2).contains(&code), "{} did not dispatch (exit {}): {}", tool, code, String::from_utf8_lossy(&out.stderr));
        assert!(
            !String::from_utf8_lossy(&out.stderr).contains("unknown"),
            "{} fell through to the magnus fallback",
            tool
        );
    }
}

/// `zest <symbol>` is the shortest FIRST LOOK — an unknown first word is a symbol, not
/// an error.
#[test]
fn a_bare_symbol_routes_to_magnus() {
    let d = workdir("shortcut");
    let out = run(&d, &["helper"]);
    assert!(out.status.success(), "bare symbol exited {:?}", out.status);
    assert!(stdout(&out).contains("MAGNUS"), "bare symbol did not reach the board:\n{}", stdout(&out));
}

#[test]
fn help_version_and_guide_are_self_contained() {
    let d = workdir("meta");
    // No arguments is a usage error; explicit help is not.
    assert_eq!(run(&d, &[]).status.code(), Some(2));
    assert_eq!(run(&d, &["--help"]).status.code(), Some(0));

    let v = run(&d, &["--version"]);
    assert!(v.status.success() && stdout(&v).starts_with("zest "), "version: {}", stdout(&v));

    // The brief is baked into the binary — an agent in any repo must get it with no
    // file to fetch.
    let g = run(&d, &["guide"]);
    assert!(g.status.success());
    let brief = stdout(&g);
    for tool in ["grove", "magnus", "pith", "rind", "peel"] {
        assert!(brief.contains(tool), "`zest guide` never mentions {}", tool);
    }
}

/// The help text and the completion scripts are separate strings from the dispatch
/// match, so they drift silently. Every tool must appear in all three shells.
#[test]
fn help_and_completions_list_every_tool() {
    let d = workdir("completions");
    let help = stdout(&run(&d, &["--help"]));
    for tool in ["grove", "magnus", "pith", "rind", "peel"] {
        assert!(help.contains(tool), "{} missing from the help text", tool);
    }
    for shell in ["bash", "zsh", "fish"] {
        let out = run(&d, &["completions", shell]);
        assert!(out.status.success(), "completions {} exited {:?}", shell, out.status);
        let s = stdout(&out);
        for tool in ["grove", "magnus", "pith", "rind", "peel"] {
            assert!(s.contains(tool), "{} missing from the {} completions", tool, shell);
        }
        // grove's own subcommands must complete too.
        assert!(s.contains("map") && s.contains("check"), "grove subcommands missing from {} completions", shell);
    }
    assert_eq!(run(&d, &["completions"]).status.code(), Some(2), "a missing shell name must exit 2");
    assert_eq!(run(&d, &["completions", "nonsense"]).status.code(), Some(2));
}

// ── install ─────────────────────────────────────────────────────────────────

#[test]
fn install_creates_the_brief_and_wires_an_instruction_file() {
    let d = workdir("install");
    let out = run(&d, &["install"]);
    assert!(out.status.success(), "install exited {:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));

    let brief = fs::read_to_string(d.join("zest.md")).expect("zest.md was not written");
    // The brief has to name every tool, or an agent reading it will not know they exist.
    for tool in ["grove", "magnus", "pith", "rind", "peel"] {
        assert!(brief.contains(tool), "zest.md never mentions {}", tool);
    }
    assert!(brief.contains("MANDATORY"), "the brief lost its imperative framing");

    // With no instruction file present, AGENTS.md is the cross-tool default.
    let agents = fs::read_to_string(d.join("AGENTS.md")).expect("AGENTS.md was not created");
    assert!(agents.contains("<!-- zest:start -->") && agents.contains("<!-- zest:end -->"), "pointer block not fenced");
}

/// The brief only changes behaviour if it draws BOTH halves of the line: what zest owns,
/// and what still belongs to grep. Half a rule is how an agent learns to distrust it.
#[test]
fn the_brief_states_the_whole_boundary() {
    let d = workdir("install_boundary");
    assert!(run(&d, &["install"]).status.success());
    let brief = fs::read_to_string(d.join("zest.md")).unwrap();

    // Every grove verb, or a whole tool's surface is invisible to the reader.
    for verb in ["map", "doc", "api", "stale", "check"] {
        assert!(brief.contains(&format!("grove {}", verb)), "the brief never shows `grove {}`", verb);
    }
    // The other half: where a zest call is the wrong call.
    assert!(brief.contains("grep/rg/find are correct"), "the brief never says where grep is right");
}

#[test]
fn install_updates_every_existing_instruction_file_in_place() {
    let d = workdir("install_wire");
    fs::create_dir_all(d.join(".github")).unwrap();
    fs::write(d.join("CLAUDE.md"), "# My rules\n\nKeep this line.\n").unwrap();
    fs::write(d.join(".github/copilot-instructions.md"), "# Copilot\n").unwrap();

    assert!(run(&d, &["install"]).status.success());
    let claude = fs::read_to_string(d.join("CLAUDE.md")).unwrap();
    assert!(claude.contains("Keep this line."), "install destroyed existing instructions");
    assert!(claude.contains("<!-- zest:start -->"), "CLAUDE.md was not wired");
    assert!(
        fs::read_to_string(d.join(".github/copilot-instructions.md")).unwrap().contains("<!-- zest:start -->"),
        "copilot instructions were not wired"
    );
}

/// Re-running must refresh the block, never stack copies of it.
#[test]
fn install_is_idempotent() {
    let d = workdir("install_idem");
    fs::write(d.join("CLAUDE.md"), "# Rules\n").unwrap();
    assert!(run(&d, &["install"]).status.success());
    let once = fs::read_to_string(d.join("CLAUDE.md")).unwrap();
    assert!(run(&d, &["install"]).status.success());
    let twice = fs::read_to_string(d.join("CLAUDE.md")).unwrap();

    assert_eq!(once, twice, "a second install changed the file");
    assert_eq!(twice.matches("<!-- zest:start -->").count(), 1, "the pointer block was duplicated");
}

/// The generated brief is disposable, so it is git-ignored — but a file the project
/// deliberately tracks (CLAUDE.md usually is) must never be.
#[test]
fn install_git_ignores_only_what_it_generates() {
    let d = workdir("install_ignore");
    for a in [&["init", "-q"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"]] {
        Command::new("git").current_dir(&d).args(a).output().unwrap();
    }
    fs::write(d.join("CLAUDE.md"), "# Rules\n").unwrap();
    Command::new("git").current_dir(&d).args(["add", "CLAUDE.md"]).output().unwrap();
    Command::new("git").current_dir(&d).args(["commit", "-qm", "i"]).output().unwrap();
    // Already ignored, written the anchored way — the same rule, and must not be re-added.
    fs::write(d.join(".gitignore"), "/zest.md\n").unwrap();

    assert!(run(&d, &["install"]).status.success());
    let ignore = fs::read_to_string(d.join(".gitignore")).unwrap_or_default();
    assert!(ignore.contains("zest.md"), ".gitignore did not pick up the generated brief:\n{}", ignore);
    assert_eq!(
        ignore.lines().filter(|l| l.trim().trim_start_matches('/') == "zest.md").count(),
        1,
        "an anchored rule was duplicated:\n{}",
        ignore
    );
    assert!(!ignore.contains("CLAUDE.md"), "a tracked instruction file was git-ignored:\n{}", ignore);
}

/// A path is not a symbol. `zest <file>:<line>` and `zest <file>` must reach the read
/// verbs directly — an agent holding a panic frame should not have to know which tool
/// owns it.
#[test]
fn a_path_routes_to_the_read_verbs() {
    let d = std::env::temp_dir().join("zest_path_routing");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("m.rs"), "fn top() {}\n\nfn owner() {\n    top();\n}\n").unwrap();

    let out = Command::new(bin()).current_dir(&d).arg("m.rs:4").output().unwrap();
    let t = String::from_utf8_lossy(&out.stdout);
    assert!(t.contains("in  owner"), "file:line went to `pith at`: {}", t);

    let out = Command::new(bin()).current_dir(&d).arg("m.rs").output().unwrap();
    let t = String::from_utf8_lossy(&out.stdout);
    assert!(t.contains("2 definitions"), "a bare file went to `pith outline`: {}", t);

    // A plain word is still a symbol lookup, not a path.
    let out = Command::new(bin()).current_dir(&d).arg("owner").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("MAGNUS"), "a name still goes to magnus");
}

/// Every tool answers `--version`. A bug report that names no version is a bug report
/// nobody can reproduce, and four of the five used to read the flag as a symbol name.
#[test]
fn every_tool_states_its_version() {
    for tool in ["magnus", "pith", "rind", "peel", "grove"] {
        for flag in ["--version", "-V", "version"] {
            let out = Command::new(bin()).args([tool, flag]).output().unwrap();
            let t = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "{} {} exited {:?}", tool, flag, out.status.code());
            assert!(t.starts_with(tool), "{} {} said {:?}", tool, flag, t);
        }
    }
}

/// Piping a board into `head` is how anyone reads the top of one. Rust ignores SIGPIPE,
/// so the print macros panicked on the closed pipe: `zest grove map | head` exited 101
/// with a backtrace instead of stopping quietly.
#[test]
fn a_closed_pipe_is_not_a_crash() {
    for cmd in ["grove map", "grove api", "pith files", "pith symbols run"] {
        let out = Command::new("sh")
            .arg("-c")
            .arg(format!("{} {} | head -2", bin(), cmd))
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("panicked"), "`{}` panicked on a closed pipe: {}", cmd, err);
        assert!(!err.contains("Broken pipe"), "`{}` complained about the pipe: {}", cmd, err);
    }
}
